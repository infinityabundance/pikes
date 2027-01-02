//! Bounded authority support for `wp_content_type_manager_v1` (v1) and
//! `wp_tearing_control_manager_v1` (v1, staging per-surface hint protocols).
//!
//! Both managers are advertised at version 1. Each exposes only `destroy` and
//! one per-surface constructor (`get_surface_content_type` /
//! `get_tearing_control`). Creation validates that the `wl_surface` is live
//! and owned by the requesting connection (the same validation used by other
//! surface-bound authority protocol modules). A valid surface may hold at most
//! one live object per protocol; a second creation raises the protocol-defined
//! error on the *manager* resource (`already_constructed` (0) for content type,
//! `tearing_control_exists` (0) for tearing control) and leaves the existing
//! object attached and the new object inert. The protocol defines no error for
//! a dead, foreign or untracked surface, so such a creation initializes the new
//! object inert without a protocol error.
//!
//! Semantics:
//! - `wp_content_type_v1.set_content_type` accepts only `none` (0), `photo`
//!   (1), `video` (2) and `game` (3). Unknown values are ignored without a
//!   protocol error and do not alter pending state. The value is double
//!   buffered: `set_content_type` stores it as pending and it becomes the
//!   committed surface content type on the associated surface's next
//!   `wl_surface.commit` (applied at the authority's single client surface
//!   commit point, independent of any surface role, so bufferless and
//!   role-less commits apply it too). `destroy` removes the association and is
//!   equivalent to setting the content type to `none` including double
//!   buffering semantics: pending becomes `none` and is applied on the next
//!   commit; a new content type object may then be created for that surface.
//! - `wp_tearing_control_v1.set_presentation_hint` accepts only `vsync` (0)
//!   and `async` (1). Unknown values are ignored without a protocol error and
//!   do not alter pending state. The hint is double buffered and applied on the
//!   associated surface's next `wl_surface.commit`. `destroy` removes the
//!   association and reverts the hint to `vsync` applied on the next commit,
//!   allowing a new tearing control object for that surface afterwards.
//! - Manager `destroy` is a valid no-op for both protocols; existing per-surface
//!   objects remain valid and rebinding works.
//! - Destroying the associated `wl_surface` releases the committed hint state;
//!   the per-surface objects are untracked tombstones (neither interface has
//!   server events or further request semantics) and are dropped with client
//!   disconnect or object destruction. Client disconnect drops that
//!   connection's records silently; other connections are unaffected.
//! - Bounds: for each protocol at most `MAX_SURFACE_OBJECT_RECORDS` (32) surface
//!   hint records session-wide and `MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION`
//!   (8) per connection, covering live associations, pending-revert state and
//!   destroyed-surface tombstones (bounded by the live client objects that own
//!   them). A creation beyond capacity leaves the new object inert without
//!   accumulating state. Records holding only a pending revert to the default
//!   are removed as soon as the commit applies the default or when `destroy`
//!   would not change anything.
//! - These are honest hint protocols. Pikes has no direct scanout or
//!   content-type-aware presentation path and never performs asynchronous page
//!   flips/tearing: committed hints are tracked with exact lifecycle/error
//!   semantics but honestly do not change rendering or output timing. The
//!   tearing-control protocol explicitly allows the compositor to dynamically
//!   ignore the hint. Both protocols have no input or visual effect, so no
//!   special session-lock behaviour is required; creation may succeed while
//!   locked. Hint state is authority-owned and survives presentation-worker
//!   replacement (it has no worker involvement at all).

use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
};
use wayland_protocols::wp::content_type::v1::server::wp_content_type_manager_v1::{
    self, WpContentTypeManagerV1,
};
use wayland_protocols::wp::content_type::v1::server::wp_content_type_v1::{self, WpContentTypeV1};
use wayland_protocols::wp::tearing_control::v1::server::wp_tearing_control_manager_v1::{
    self, WpTearingControlManagerV1,
};
use wayland_protocols::wp::tearing_control::v1::server::wp_tearing_control_v1::{
    self, WpTearingControlV1,
};

use super::{
    ConnectionId, SessionState, SurfaceAttach, SurfaceKey, SurfaceLookup, SurfaceObjectTable,
};

#[derive(Clone, Copy)]
enum HintKind {
    Content = 0,
    Tearing = 1,
}

#[derive(Default)]
pub(crate) struct SurfaceHintsState {
    pub(super) tables: [SurfaceObjectTable<u32>; 2],
}

impl SurfaceHintsState {
    fn table(&mut self, kind: HintKind) -> &mut SurfaceObjectTable<u32> {
        &mut self.tables[kind as usize]
    }

    fn attach(
        &mut self,
        kind: HintKind,
        connection: ConnectionId,
        surface: SurfaceKey,
        id: ObjectId,
    ) -> SurfaceAttach {
        self.table(kind).attach(connection, surface, id)
    }

    fn set(&mut self, kind: HintKind, id: &ObjectId, connection: ConnectionId, value: u32) {
        if let SurfaceLookup::Live(index) = self.table(kind).locate(connection, id) {
            self.table(kind).entries[index].pending = value;
        }
    }

    fn destroy(&mut self, kind: HintKind, id: &ObjectId, connection: ConnectionId) {
        if let SurfaceLookup::Live(index) = self.table(kind).locate(connection, id) {
            self.table(kind).detach(index);
        }
    }

    pub(super) fn apply_commit(&mut self, surface: SurfaceKey) {
        for table in &mut self.tables {
            if let Some(index) = table.live_index(surface) {
                table.entries[index].committed = table.entries[index].pending;
                table.trim(index);
            }
        }
    }

    pub(super) fn forget_surface(&mut self, surface: SurfaceKey) {
        for table in &mut self.tables {
            table.forget_surface(surface);
        }
    }

    pub(super) fn forget_connection(&mut self, connection: ConnectionId) {
        for table in &mut self.tables {
            table.forget_connection(connection);
        }
    }
}

connection_global_dispatch!(WpContentTypeManagerV1);
connection_global_dispatch!(WpTearingControlManagerV1);

pub(super) fn create_globals(dh: &DisplayHandle) {
    authority_global_expr!(dh, WpContentTypeManagerV1, 1);
    authority_global_expr!(dh, WpTearingControlManagerV1, 1);
}

macro_rules! hint_manager_dispatch {
    ($manager:ty, $module:ident, $get:ident, $kind:expr, $error:expr, $message:expr $(,)?) => {
        dispatch_request!(
            $manager,
            $module::Request,
            super::ConnectionData,
            |state, client, manager, request, data, _dh, data_init| {
                let (id, surface) = match request {
                    $module::Request::Destroy => return,
                    $module::Request::$get { id, surface } => (id, surface),
                    _ => return,
                };
                let object = init_connection_data!(data_init, id, data.connection);
                if !object.is_alive() {
                    return;
                }
                let Some(key) = state.client_surface_key(&surface, client, data.connection) else {
                    return;
                };
                if state
                    .surface_hints
                    .attach($kind, data.connection, key, object.id())
                    == SurfaceAttach::Duplicate
                {
                    manager.post_error($error, $message);
                }
            }
        );
    };
}

macro_rules! hint_object_dispatch {
    ($object:ty, $module:ident, $set:ident, $arg:ident, $kind:expr $(,)?) => {
        dispatch_request_destroyed!(
            $object,
            $module::Request,
            super::ConnectionData,
            |state, _client, object, request, data, _dh, _data_init| {
                match request {
                    $module::Request::Destroy => {
                        state
                            .surface_hints
                            .destroy($kind, &object.id(), data.connection);
                    }
                    $module::Request::$set { $arg } => {
                        let value = match $arg {
                            WEnum::Value(value) => Some(value.into()),
                            WEnum::Unknown(_) => None,
                        };
                        if let Some(value) = value {
                            state
                                .surface_hints
                                .set($kind, &object.id(), data.connection, value);
                        }
                    }
                    _ => {}
                }
            },
            |state, _client_id, object, data| {
                state
                    .surface_hints
                    .destroy($kind, &object.id(), data.connection);
            }
        );
    };
}

hint_manager_dispatch!(
    WpContentTypeManagerV1,
    wp_content_type_manager_v1,
    GetSurfaceContentType,
    HintKind::Content,
    wp_content_type_manager_v1::Error::AlreadyConstructed,
    "wl_surface already has a content type object",
);

hint_manager_dispatch!(
    WpTearingControlManagerV1,
    wp_tearing_control_manager_v1,
    GetTearingControl,
    HintKind::Tearing,
    wp_tearing_control_manager_v1::Error::TearingControlExists,
    "wl_surface already has a tearing control object",
);

hint_object_dispatch!(
    WpContentTypeV1,
    wp_content_type_v1,
    SetContentType,
    content_type,
    HintKind::Content,
);

hint_object_dispatch!(
    WpTearingControlV1,
    wp_tearing_control_v1,
    SetPresentationHint,
    hint,
    HintKind::Tearing,
);

#[cfg(test)]
mod tests {
    use super::super::protocol::{
        MAX_SURFACE_OBJECT_RECORDS, MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION,
    };
    use super::*;

    const CONN: ConnectionId = ConnectionId(1);

    fn key(surface: u64) -> SurfaceKey {
        SurfaceKey {
            connection: CONN,
            surface,
        }
    }

    #[test]
    fn hint_state_double_buffering_destroy_and_duplicate() {
        let id = ObjectId::null();
        let surface = key(1);
        let mut state = SurfaceHintsState::default();
        assert_eq!(
            state.attach(HintKind::Content, CONN, surface, id.clone()),
            SurfaceAttach::Attached
        );
        assert_eq!(
            state.attach(HintKind::Content, CONN, surface, id.clone()),
            SurfaceAttach::Duplicate
        );
        // The other protocol on the same surface is an independent association.
        assert_eq!(
            state.attach(HintKind::Tearing, CONN, surface, id.clone()),
            SurfaceAttach::Attached
        );
        state.set(HintKind::Content, &id, CONN, 2);
        let entry = &state.tables[0].entries[0];
        assert_eq!((entry.committed, entry.pending), (0, 2));
        state.apply_commit(surface);
        let entry = &state.tables[0].entries[0];
        assert_eq!((entry.committed, entry.pending), (2, 2));
        // Destroy removes association and schedules a default pending value.
        state.destroy(HintKind::Content, &id, CONN);
        let entry = &state.tables[0].entries[0];
        assert!(entry.object.is_none());
        assert_eq!((entry.committed, entry.pending), (2, 0));
        // A new object may be attached before that revert commits.
        assert_eq!(
            state.attach(HintKind::Content, CONN, surface, id.clone()),
            SurfaceAttach::Attached
        );
        state.apply_commit(surface);
        let entry = &state.tables[0].entries[0];
        assert_eq!((entry.committed, entry.pending), (0, 0));
    }

    #[test]
    fn hint_state_pending_revert_record_is_dropped_after_commit() {
        let id = ObjectId::null();
        let surface = key(2);
        let mut state = SurfaceHintsState::default();
        assert_eq!(
            state.attach(HintKind::Tearing, CONN, surface, id.clone()),
            SurfaceAttach::Attached
        );
        state.set(HintKind::Tearing, &id, CONN, 1);
        state.apply_commit(surface);
        state.destroy(HintKind::Tearing, &id, CONN);
        assert_eq!(state.tables[1].entries.len(), 1);
        state.apply_commit(surface);
        assert!(state.tables[1].entries.is_empty());
    }

    #[test]
    fn hint_state_session_wide_bound() {
        let id = ObjectId::null();
        let mut state = SurfaceHintsState::default();
        for conn in 1..=4u64 {
            for surface in 1..=MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION as u64 {
                let key = SurfaceKey {
                    connection: ConnectionId(conn),
                    surface,
                };
                assert_eq!(
                    state.attach(HintKind::Content, ConnectionId(conn), key, id.clone()),
                    SurfaceAttach::Attached
                );
            }
        }
        assert_eq!(state.tables[0].entries.len(), MAX_SURFACE_OBJECT_RECORDS);
        let extra = SurfaceKey {
            connection: ConnectionId(5),
            surface: 1,
        };
        assert_eq!(
            state.attach(HintKind::Content, ConnectionId(5), extra, id.clone()),
            SurfaceAttach::Inert
        );
    }

    #[test]
    fn hint_state_bounds_and_surface_cleanup() {
        let id = ObjectId::null();
        let mut state = SurfaceHintsState::default();
        for surface in 1..=MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION as u64 {
            assert_eq!(
                state.attach(HintKind::Content, CONN, key(surface), id.clone()),
                SurfaceAttach::Attached
            );
        }
        assert_eq!(
            state.attach(HintKind::Content, CONN, key(99), id.clone()),
            SurfaceAttach::Inert
        );
        state.forget_surface(key(1));
        assert_eq!(
            state.attach(HintKind::Content, CONN, key(100), id.clone()),
            SurfaceAttach::Inert,
            "destroyed-surface tombstones stay bounded by live objects"
        );
        state.forget_connection(CONN);
        assert!(state.tables[0].entries.is_empty());
        assert!(state.tables[1].entries.is_empty());
    }
}
