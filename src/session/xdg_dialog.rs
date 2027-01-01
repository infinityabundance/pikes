//! Bounded authority support for `xdg_wm_dialog_v1` (v1, staging
//! xdg-dialog protocol).
//!
//! The manager global is advertised at version 1 alongside the other authority
//! globals. `get_xdg_dialog` creates an `xdg_dialog_v1` object for a live
//! `xdg_toplevel` owned by the requesting connection and tracked by the
//! authority's existing xdg-surface state (`toplevel_map`, `xdg_records`,
//! `surface_keys`, `surfaces`). A dead, foreign or untracked toplevel leaves
//! the newly created dialog object inert without a protocol error because the
//! protocol defines no mismatch error and the Wayland transport already
//! rejects malformed object references. A second dialog for the same live
//! `xdg_toplevel` posts the protocol-defined `already_used` (0) error on the
//! manager resource, leaves the existing dialog attached and makes the new
//! object inert; duplicate detection is per `xdg_toplevel` object and a
//! destroyed dialog allows creating a new one.
//!
//! Semantics:
//! - `set_modal` and `unset_modal` set the authority-owned modal hint
//!   immediately (not double-buffered, matching the protocol and pinned
//!   Hyprland `XDGDialog.cpp`).
//! - `destroy` removes the dialog association and its modal state, allowing a
//!   new dialog for the same toplevel.
//! - Manager `destroy` is a valid no-op: existing dialog objects remain valid
//!   and rebinding works.
//! - Destroying the `xdg_toplevel` (or tearing down its xdg_surface/wl_surface
//!   role) makes the dialog inert and removes the record, so object id reuse
//!   cannot inherit a stale association. Client disconnect silently drops that
//!   connection's records; other connections are unaffected.
//! - Bounds: at most 32 live dialog objects session-wide and 8 per connection.
//!   A creation beyond capacity leaves the new object inert without
//!   accumulating state.
//! - The modal hint is tracked with exact lifecycle/error semantics only.
//!   Pikes has no input-event filtering policy for modal dialogs (the protocol
//!   explicitly permits delivering all events unfiltered) and its adapter
//!   `modal=` window-rule matching is not integrated, so the hint has no
//!   observable input, rendering or rule effect. Hyprland's parent toplevel
//!   window-rule property marking is not reproduced. Dialog state has no
//!   worker involvement, survives presentation-worker replacement and needs no
//!   special session-lock handling.

use crate::RetainCompact;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use wayland_protocols::xdg::dialog::v1::server::xdg_dialog_v1::{self, XdgDialogV1};
use wayland_protocols::xdg::dialog::v1::server::xdg_wm_dialog_v1::{self, XdgWmDialogV1};
use wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel;

use super::{
    connection_capacity_allowed, resource_alive_for_client, retain_other_connections, SessionState,
};
use crate::core::ConnectionId;

pub(super) const XDG_WM_DIALOG_VERSION: u32 = 1;
const MAX_DIALOGS: usize = 32;
const MAX_DIALOGS_PER_CONNECTION: usize = 8;

#[derive(Default)]
pub(crate) struct XdgDialogState {
    records: Vec<DialogRecord>,
}

struct DialogRecord {
    connection: ConnectionId,
    toplevel: ObjectId,
    dialog: ObjectId,
    #[allow(dead_code)]
    modal: bool,
}

connection_owned!(DialogRecord);

impl XdgDialogState {
    /// Attach a dialog to `toplevel`; returns true when the toplevel already
    /// has a live dialog (duplicate). Over-limit creation attaches nothing.
    fn attach(&mut self, connection: ConnectionId, toplevel: ObjectId, dialog: ObjectId) -> bool {
        if self.records.iter().any(|r| r.toplevel == toplevel) {
            return true;
        }
        if connection_capacity_allowed(
            self.records.iter(),
            connection,
            MAX_DIALOGS,
            MAX_DIALOGS_PER_CONNECTION,
        ) {
            self.records.push(DialogRecord {
                connection,
                toplevel,
                dialog,
                modal: false,
            });
        }
        false
    }

    fn set_modal(&mut self, dialog: &ObjectId, connection: ConnectionId, modal: bool) {
        if let Some(record) = self
            .records
            .iter_mut()
            .find(|record| record.connection == connection && record.dialog == *dialog)
        {
            record.modal = modal;
        }
    }

    fn destroy_dialog(&mut self, dialog: &ObjectId, connection: ConnectionId) {
        self.records.retain_compact(|record| {
            !(record.connection == connection && record.dialog == *dialog)
        });
    }

    pub(super) fn forget_toplevel(&mut self, toplevel: &ObjectId) {
        self.records
            .retain_compact(|record| record.toplevel != *toplevel);
    }

    pub(super) fn forget_connection(&mut self, connection: ConnectionId) {
        retain_other_connections(&mut self.records, connection);
    }
}

authority_global!(XdgWmDialogV1, XDG_WM_DIALOG_VERSION);

connection_global_dispatch!(XdgWmDialogV1);

dispatch_request!(
    XdgWmDialogV1,
    xdg_wm_dialog_v1::Request,
    super::ConnectionData,
    |state, client, manager, request, data, _dh, data_init| {
        let xdg_wm_dialog_v1::Request::GetXdgDialog { id, toplevel } = request else {
            return;
        };
        let dialog = init_connection_data!(data_init, id, data.connection);
        if !state.xdg_dialog_toplevel_tracked(&toplevel, client, data.connection) {
            return;
        }
        if state
            .xdg_dialog
            .attach(data.connection, toplevel.id(), dialog.id())
            && manager.is_alive()
        {
            manager.post_error(
                xdg_wm_dialog_v1::Error::AlreadyUsed,
                "xdg_toplevel already used to create a dialog",
            );
        }
    }
);

dispatch_request_destroyed!(
    XdgDialogV1,
    xdg_dialog_v1::Request,
    super::ConnectionData,
    |state, _client, dialog, request, data, _dh, _data_init| {
        let id = dialog.id();
        let conn = data.connection;
        match request {
            xdg_dialog_v1::Request::SetModal => state.xdg_dialog.set_modal(&id, conn, true),
            xdg_dialog_v1::Request::UnsetModal => state.xdg_dialog.set_modal(&id, conn, false),
            xdg_dialog_v1::Request::Destroy => state.xdg_dialog.destroy_dialog(&id, conn),
            _ => {}
        }
    },
    |state, _client_id, resource, data| {
        state
            .xdg_dialog
            .destroy_dialog(&resource.id(), data.connection);
    }
);

impl SessionState {
    fn xdg_dialog_toplevel_tracked(
        &self,
        toplevel: &XdgToplevel,
        client: &Client,
        connection: ConnectionId,
    ) -> bool {
        let Some(data) = toplevel.data::<super::wayland::XdgToplevelData>() else {
            return false;
        };
        resource_alive_for_client(toplevel, client)
            && self
                .client_surface_key(&data.wl_surface, client, connection)
                .is_some()
            && self
                .toplevel_map
                .get(&toplevel.id())
                .is_some_and(|sid| *sid == data.wl_surface.id())
            && self
                .xdg_records
                .get(&data.wl_surface.id())
                .is_some_and(|record| {
                    record
                        .toplevel
                        .as_ref()
                        .is_some_and(|stored| stored.is_alive() && stored.id() == toplevel.id())
                })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONN: ConnectionId = ConnectionId(1);

    #[test]
    fn dialog_state_set_unset_modal_and_destroy_recreate() {
        let toplevel = ObjectId::null();
        let dialog = ObjectId::null();
        let mut state = XdgDialogState::default();
        assert!(!state.attach(CONN, toplevel.clone(), dialog.clone()));
        assert!(!state.records[0].modal);
        state.set_modal(&dialog, CONN, true);
        assert!(state.records[0].modal);
        state.set_modal(&dialog, CONN, false);
        assert!(!state.records[0].modal);
        assert!(connection_capacity_allowed(
            state.records.iter(),
            CONN,
            MAX_DIALOGS,
            MAX_DIALOGS_PER_CONNECTION
        ));

        // Duplicate creation for the same live toplevel is rejected.
        assert!(state.attach(CONN, toplevel.clone(), dialog.clone()));
        // Destroy removes the association and allows recreation.
        state.destroy_dialog(&dialog, CONN);
        assert!(state.records.is_empty());
        assert!(!state.attach(CONN, toplevel.clone(), dialog.clone()));
        state.set_modal(&dialog, CONN, true);
        assert!(state.records[0].modal);
        state.forget_toplevel(&toplevel);
        assert!(state.records.is_empty());
    }

    #[test]
    fn dialog_state_bounds_and_connection_cleanup() {
        let mut state = XdgDialogState::default();
        let push = |state: &mut XdgDialogState, connection: u64, count: usize| {
            for _ in 0..count {
                state.records.push(DialogRecord {
                    connection: ConnectionId(connection),
                    toplevel: ObjectId::null(),
                    dialog: ObjectId::null(),
                    modal: false,
                });
            }
        };
        push(&mut state, 1, MAX_DIALOGS_PER_CONNECTION);
        assert!(!connection_capacity_allowed(
            state.records.iter(),
            CONN,
            MAX_DIALOGS,
            MAX_DIALOGS_PER_CONNECTION
        ));
        assert!(connection_capacity_allowed(
            state.records.iter(),
            ConnectionId(2),
            MAX_DIALOGS,
            MAX_DIALOGS_PER_CONNECTION
        ));
        push(&mut state, 2, MAX_DIALOGS_PER_CONNECTION);
        push(&mut state, 3, MAX_DIALOGS_PER_CONNECTION);
        push(&mut state, 4, MAX_DIALOGS_PER_CONNECTION);
        assert_eq!(state.records.len(), MAX_DIALOGS);
        assert!(!connection_capacity_allowed(
            state.records.iter(),
            ConnectionId(5),
            MAX_DIALOGS,
            MAX_DIALOGS_PER_CONNECTION
        ));
        state.forget_connection(CONN);
        assert_eq!(
            state.records.len(),
            MAX_DIALOGS - MAX_DIALOGS_PER_CONNECTION
        );
        assert!(connection_capacity_allowed(
            state.records.iter(),
            CONN,
            MAX_DIALOGS,
            MAX_DIALOGS_PER_CONNECTION
        ));
        assert!(connection_capacity_allowed(
            state.records.iter(),
            ConnectionId(5),
            MAX_DIALOGS,
            MAX_DIALOGS_PER_CONNECTION
        ));
        state.forget_connection(ConnectionId(2));
        assert!(!state
            .records
            .iter()
            .any(|record| record.connection == ConnectionId(2)));
    }
}
