//! Bounded authority support for `xdg_toplevel_tag_manager_v1` (v1) and
//! `xdg_system_bell_v1` (v1, staging utility protocols).
//!
//! Both manager globals are advertised at version 1. Each manager is a
//! protocol-level object: `xdg_toplevel_tag_manager_v1` creates no
//! per-toplevel object, and `xdg_system_bell_v1` holds no authority state.
//! Manager `destroy` is a valid no-op; existing behaviour and rebinding work.
//!
//! `xdg_toplevel_tag_manager_v1`:
//! - `set_toplevel_tag` and `set_toplevel_description` validate that the
//!   `xdg_toplevel` is live, owned by the requesting connection and tracked by
//!   the existing xdg state (the same validation used by `xdg_wm_dialog_v1`).
//!   The protocol defines no mismatch error, so an invalid, dead, foreign or
//!   untracked toplevel request is ignored without a protocol error.
//! - Tag and description are stored per toplevel as bounded control-free
//!   labels (`bounded_label`, at most `MAX_TAG_BYTES` = 128 bytes each).
//!   Repeated requests replace only their own field (setting a tag never
//!   disturbs the description and vice versa). An empty string clears that
//!   field; a record with both fields empty is removed.
//! - Bounds: at most `MAX_TAG_RECORDS` (64) tag records session-wide and
//!   `MAX_TAG_RECORDS_PER_CONNECTION` (16) per connection. An over-limit set
//!   for a new toplevel is ignored; updates to an already recorded toplevel
//!   remain allowed.
//! - Cleanup: destroying the `xdg_toplevel` (or tearing down its
//!   xdg_surface/wl_surface role) removes that toplevel's record; client
//!   disconnect silently drops its records. State is authority-owned and
//!   worker-independent with no lock special case.
//! - Honest limitation: tag and description metadata is stored only. It is
//!   not surfaced in window rules, title/app_id fields, status counters or IPC
//!   and has no observable window-management effect (pinned Omarchy has no
//!   observed tag consumer).
//!
//! `xdg_system_bell_v1`:
//! - `ring` validates that the optional associated `wl_surface` is a live
//!   same-connection surface when provided; an invalid surface is ignored
//!   without a protocol error and stores nothing.
//! - Honest limitation: Pikes has no audible or visual bell service, and the
//!   protocol explicitly permits the compositor to do nothing (including
//!   nothing). `ring` is accepted as a no-op with no audible/visual output, no
//!   state, no counters and no journal entry.

use crate::RetainCompact;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};

use wayland_protocols::xdg::system_bell::v1::server::xdg_system_bell_v1::{self, XdgSystemBellV1};
use wayland_protocols::xdg::toplevel_tag::v1::server::xdg_toplevel_tag_manager_v1::{
    self, XdgToplevelTagManagerV1,
};

use super::{bounded_label, connection_capacity_allowed, SessionState};
use crate::core::ConnectionId;

pub(super) const TAG_MANAGER_VERSION: u32 = 1;
pub(super) const BELL_VERSION: u32 = 1;
const MAX_TAG_RECORDS: usize = 64;
const MAX_TAG_RECORDS_PER_CONNECTION: usize = 16;
const MAX_TAG_BYTES: usize = 128;

#[derive(Default)]
pub(crate) struct ToplevelTagState {
    pub(super) records: Vec<TagRecord>,
}

pub(super) struct TagRecord {
    connection: ConnectionId,
    toplevel: ObjectId,
    labels: [String; 2],
}

connection_owned!(TagRecord);

impl ToplevelTagState {
    fn set(&mut self, connection: ConnectionId, toplevel: ObjectId, index: usize, value: &str) {
        let value = bounded_label(value, MAX_TAG_BYTES);
        if let Some(record) = self
            .records
            .iter_mut()
            .find(|record| record.connection == connection && record.toplevel == toplevel)
        {
            record.labels[index] = value;
        } else if !value.is_empty()
            && connection_capacity_allowed(
                self.records.iter(),
                connection,
                MAX_TAG_RECORDS,
                MAX_TAG_RECORDS_PER_CONNECTION,
            )
        {
            let mut labels = [String::new(), String::new()];
            labels[index] = value;
            self.records.push(TagRecord {
                connection,
                toplevel: toplevel.clone(),
                labels,
            });
        }
        self.records.retain_compact(|record| {
            !(record.connection == connection
                && record.toplevel == toplevel
                && record.labels.iter().all(String::is_empty))
        });
    }
}

connection_global_dispatch!(XdgToplevelTagManagerV1);
connection_global_dispatch!(XdgSystemBellV1);

pub(super) fn create_globals(dh: &DisplayHandle) {
    authority_global_expr!(dh, XdgToplevelTagManagerV1, TAG_MANAGER_VERSION);
    authority_global_expr!(dh, XdgSystemBellV1, BELL_VERSION);
}

dispatch_request!(
    XdgToplevelTagManagerV1,
    xdg_toplevel_tag_manager_v1::Request,
    super::ConnectionData,
    |state, client, _manager, request, data, _dh, _data_init| {
        let (toplevel, index, value) = match request {
            xdg_toplevel_tag_manager_v1::Request::SetToplevelTag { toplevel, tag } => {
                (toplevel, 0, tag)
            }
            xdg_toplevel_tag_manager_v1::Request::SetToplevelDescription {
                toplevel,
                description,
            } => (toplevel, 1, description),
            xdg_toplevel_tag_manager_v1::Request::Destroy => return,
            _ => return,
        };
        if state.xdg_toplevel_tracked(&toplevel, client, data.connection) {
            state
                .toplevel_tags
                .set(data.connection, toplevel.id(), index, &value);
        }
    }
);

dispatch_request!(
    XdgSystemBellV1,
    xdg_system_bell_v1::Request,
    super::ConnectionData,
    |state, client, _bell, request, data, _dh, _data_init| {
        if let xdg_system_bell_v1::Request::Ring { surface } = request {
            if let Some(surface) = surface {
                let _ = state.client_surface_key(&surface, client, data.connection);
            }
        }
    }
);

impl SessionState {
    pub(super) fn forget_xdg_toplevel(&mut self, toplevel: &ObjectId) {
        self.xdg_dialog
            .records
            .retain_compact(|r| r.toplevel != *toplevel);
        self.toplevel_tags
            .records
            .retain_compact(|r| r.toplevel != *toplevel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONN: ConnectionId = ConnectionId(1);

    #[test]
    fn tag_state_sets_replaces_clears_and_keeps_fields_independent() {
        let toplevel = ObjectId::null();
        let mut state = ToplevelTagState::default();
        state.set(CONN, toplevel.clone(), 0, "main");
        assert_eq!(state.records.len(), 1);
        assert_eq!(state.records[0].labels[0], "main");
        assert!(state.records[0].labels[1].is_empty());
        state.set(CONN, toplevel.clone(), 1, "Primary window");
        assert_eq!(state.records[0].labels[0], "main");
        assert_eq!(state.records[0].labels[1], "Primary window");
        state.set(CONN, toplevel.clone(), 0, "replaced");
        assert_eq!(state.records[0].labels[0], "replaced");
        assert_eq!(state.records[0].labels[1], "Primary window");
        assert_eq!(state.records[0].labels[0], "replaced");
        state.set(CONN, toplevel.clone(), 0, "");
        assert_eq!(state.records[0].labels[0], "");
        assert_eq!(state.records[0].labels[1], "Primary window");
        state.set(CONN, toplevel.clone(), 1, "");
        assert!(state.records.is_empty());
    }

    #[test]
    fn tag_state_bounds_and_existing_updates_at_cap() {
        let mut state = ToplevelTagState::default();
        for connection in 1..=4u64 {
            for _ in 0..MAX_TAG_RECORDS_PER_CONNECTION {
                state.records.push(TagRecord {
                    connection: ConnectionId(connection),
                    toplevel: ObjectId::null(),
                    labels: ["tag".to_string(), String::new()],
                });
            }
        }
        assert_eq!(state.records.len(), MAX_TAG_RECORDS);
        assert!(!connection_capacity_allowed(
            state.records.iter(),
            CONN,
            MAX_TAG_RECORDS,
            MAX_TAG_RECORDS_PER_CONNECTION
        ));
        let before = state.records.len();
        state.set(ConnectionId(5), ObjectId::null(), 0, "ignored");
        assert_eq!(state.records.len(), before);
        state.set(CONN, ObjectId::null(), 0, "updated");
        assert!(state
            .records
            .iter()
            .any(|record| record.connection == CONN && record.labels[0] == "updated"));
        state.set(CONN, ObjectId::null(), 0, "");
        assert_eq!(state.records.len(), MAX_TAG_RECORDS - 1);
    }

    #[test]
    fn tag_state_bounds_label_bytes_and_cleanup() {
        let mut state = ToplevelTagState::default();
        let toplevel = ObjectId::null();
        let long = "a".repeat(MAX_TAG_BYTES + 32);
        state.set(CONN, toplevel.clone(), 0, &long);
        assert_eq!(state.records[0].labels[0].len(), MAX_TAG_BYTES);
        assert_eq!(
            state.records[0].labels[0],
            bounded_label(&long, MAX_TAG_BYTES)
        );
        state
            .records
            .retain_compact(|record| record.toplevel != toplevel);
        assert!(state.records.is_empty());
        state.records.push(TagRecord {
            connection: ConnectionId(2),
            toplevel: ObjectId::null(),
            labels: [String::new(), "desc".to_string()],
        });
        state.set(CONN, ObjectId::null(), 0, "other");
        assert_eq!(state.records.len(), 2);
        state
            .records
            .retain_compact(|record| record.connection != ConnectionId(2));
        assert_eq!(state.records.len(), 1);
        state
            .records
            .retain_compact(|record| record.connection != CONN);
        assert!(state.records.is_empty());
    }
}
