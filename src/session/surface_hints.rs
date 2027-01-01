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
//! - Destroying the associated `wl_surface` makes the per-surface objects
//!   inert (they are untracked; neither interface has server events) and
//!   releases the surface association and state, so surface object id reuse
//!   cannot inherit stale hints. Client disconnect drops that connection's
//!   records silently; other connections are unaffected.
//! - Bounds: for each protocol at most `MAX_SURFACE_HINT_RECORDS` (32) surface
//!   hint records session-wide and `MAX_SURFACE_HINT_RECORDS_PER_CONNECTION`
//!   (8) per connection, covering live associations and pending-revert state.
//!   A creation beyond capacity leaves the new object inert without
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

use smithay::reexports::wayland_server::backend::{ClientId, ObjectId};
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

use super::{connection_capacity_allowed, retain_other_connections, ConnectionOwned, SessionState};
use crate::core::{ConnectionId, SurfaceKey};

const MAX_SURFACE_HINT_RECORDS: usize = 32;
const MAX_SURFACE_HINT_RECORDS_PER_CONNECTION: usize = 8;

#[derive(Clone, Copy)]
enum HintKind {
    Content = 0,
    Tearing = 1,
}

/// One protocol hint's double-buffered value. Default zero is `none` for
/// content type and `vsync` for tearing control.
#[derive(Clone, Copy, Default)]
struct HintSlot {
    committed: u32,
    pending: u32,
}

impl HintSlot {
    fn set_pending(&mut self, value: u32) {
        self.pending = value;
    }

    fn reset_pending(&mut self) {
        self.pending = 0;
    }

    fn commit(&mut self) {
        self.committed = self.pending;
    }

    fn is_default(&self) -> bool {
        self.committed == 0 && self.pending == 0
    }
}

#[derive(Clone)]
struct HintEntry {
    id: Option<ObjectId>,
    slot: HintSlot,
}

impl HintEntry {
    fn new(id: ObjectId) -> Self {
        Self {
            id: Some(id),
            slot: HintSlot::default(),
        }
    }
}

struct HintRecord {
    connection: ConnectionId,
    surface: SurfaceKey,
    entries: [Option<HintEntry>; 2],
}

impl ConnectionOwned for HintRecord {
    fn connection(&self) -> ConnectionId {
        self.connection
    }
}

enum HintAttach {
    Attached,
    Duplicate,
    Inert,
}

#[derive(Default)]
pub(crate) struct SurfaceHintsState {
    records: Vec<HintRecord>,
}

impl SurfaceHintsState {
    #[inline(never)]
    fn capacity_allowed(&self, kind: HintKind, connection: ConnectionId) -> bool {
        connection_capacity_allowed(
            self.records
                .iter()
                .filter(|record| record.entries[kind as usize].is_some()),
            connection,
            MAX_SURFACE_HINT_RECORDS,
            MAX_SURFACE_HINT_RECORDS_PER_CONNECTION,
        )
    }

    #[inline(never)]
    fn attach(
        &mut self,
        kind: HintKind,
        connection: ConnectionId,
        surface: SurfaceKey,
        id: ObjectId,
    ) -> HintAttach {
        if let Some(index) = self
            .records
            .iter()
            .position(|record| record.surface == surface)
        {
            if self.records[index].entries[kind as usize].is_some() {
                let entry = &mut self.records[index].entries[kind as usize];
                if entry.as_ref().is_some_and(|entry| entry.id.is_some()) {
                    return HintAttach::Duplicate;
                }
                if let Some(entry) = entry {
                    entry.id = Some(id);
                }
                return HintAttach::Attached;
            }
            if !self.capacity_allowed(kind, connection) {
                return HintAttach::Inert;
            }
            self.records[index].entries[kind as usize] = Some(HintEntry::new(id));
            return HintAttach::Attached;
        }
        if !self.capacity_allowed(kind, connection) {
            return HintAttach::Inert;
        }
        let mut record = HintRecord {
            connection,
            surface,
            entries: [None, None],
        };
        record.entries[kind as usize] = Some(HintEntry::new(id));
        self.records.push(record);
        HintAttach::Attached
    }

    #[inline(never)]
    fn set(&mut self, kind: HintKind, id: &ObjectId, connection: ConnectionId, value: u32) {
        let Some(record) = self.records.iter_mut().find(|record| {
            record.connection == connection
                && record.entries[kind as usize]
                    .as_ref()
                    .is_some_and(|entry| entry.id.as_ref() == Some(id))
        }) else {
            return;
        };
        if let Some(entry) = &mut record.entries[kind as usize] {
            entry.slot.set_pending(value);
        }
    }

    #[inline(never)]
    fn destroy(&mut self, kind: HintKind, id: &ObjectId, connection: ConnectionId) {
        let Some(index) = self.records.iter().position(|record| {
            record.connection == connection
                && record.entries[kind as usize]
                    .as_ref()
                    .is_some_and(|entry| entry.id.as_ref() == Some(id))
        }) else {
            return;
        };
        let record = &mut self.records[index];
        if let Some(entry) = &mut record.entries[kind as usize] {
            entry.id = None;
            entry.slot.reset_pending();
            if entry.slot.is_default() {
                record.entries[kind as usize] = None;
            }
        }
        if record.entries.iter().all(Option::is_none) {
            self.records.remove(index);
        }
    }

    #[inline(never)]
    fn apply_commit(&mut self, surface: SurfaceKey) {
        let Some(index) = self
            .records
            .iter()
            .position(|record| record.surface == surface)
        else {
            return;
        };
        let record = &mut self.records[index];
        for kind in [HintKind::Content, HintKind::Tearing] {
            if let Some(entry) = &mut record.entries[kind as usize] {
                entry.slot.commit();
                if entry.id.is_none() && entry.slot.is_default() {
                    record.entries[kind as usize] = None;
                }
            }
        }
        if record.entries.iter().all(Option::is_none) {
            self.records.remove(index);
        }
    }

    #[inline(never)]
    fn forget_surface(&mut self, surface: SurfaceKey) {
        self.records.retain(|record| record.surface != surface);
    }

    #[inline(never)]
    fn forget_connection(&mut self, connection: ConnectionId) {
        retain_other_connections(&mut self.records, connection);
    }
}

pub struct SurfaceHintData {
    connection: ConnectionId,
}

debug_data!(SurfaceHintData => "SurfaceHintData");

connection_global_dispatch!(WpContentTypeManagerV1, SurfaceHintData);
connection_global_dispatch!(WpTearingControlManagerV1, SurfaceHintData);

pub(super) fn create_globals(dh: &DisplayHandle) {
    let _ = dh.create_global::<SessionState, WpContentTypeManagerV1, ()>(1, ());
    let _ = dh.create_global::<SessionState, WpTearingControlManagerV1, ()>(1, ());
}

fn hint_value<T: Into<u32>>(value: WEnum<T>) -> Option<u32> {
    match value {
        WEnum::Value(value) => Some(value.into()),
        WEnum::Unknown(_) => None,
    }
}

macro_rules! hint_manager_dispatch {
    ($manager:ty, $module:ident, $get:ident, $kind:expr, $error:expr, $message:expr $(,)?) => {
        impl Dispatch<$manager, SurfaceHintData, SessionState> for SessionState {
            fn request(
                state: &mut SessionState,
                client: &Client,
                manager: &$manager,
                request: $module::Request,
                data: &SurfaceHintData,
                _dh: &DisplayHandle,
                data_init: &mut DataInit<'_, SessionState>,
            ) {
                let (id, surface) = match request {
                    $module::Request::Destroy => return,
                    $module::Request::$get { id, surface } => (id, surface),
                    _ => return,
                };
                let object = data_init.init(
                    id,
                    SurfaceHintData {
                        connection: data.connection,
                    },
                );
                if !object.is_alive() {
                    return;
                }
                let Some(key) = state.client_surface_key(&surface, client, data.connection) else {
                    return;
                };
                let object_id = object.id();
                match state
                    .surface_hints
                    .attach($kind, data.connection, key, object_id)
                {
                    HintAttach::Duplicate => manager.post_error($error, $message),
                    HintAttach::Attached | HintAttach::Inert => {}
                }
            }
        }
    };
}

macro_rules! hint_object_dispatch {
    ($object:ty, $module:ident, $set:ident, $arg:ident, $kind:expr $(,)?) => {
        impl Dispatch<$object, SurfaceHintData, SessionState> for SessionState {
            fn request(
                state: &mut SessionState,
                _client: &Client,
                object: &$object,
                request: $module::Request,
                data: &SurfaceHintData,
                _dh: &DisplayHandle,
                _data_init: &mut DataInit<'_, SessionState>,
            ) {
                match request {
                    $module::Request::Destroy => {
                        state
                            .surface_hints
                            .destroy($kind, &object.id(), data.connection);
                    }
                    $module::Request::$set { $arg } => {
                        if let Some(value) = hint_value($arg) {
                            state
                                .surface_hints
                                .set($kind, &object.id(), data.connection, value);
                        }
                    }
                    _ => {}
                }
            }

            fn destroyed(
                state: &mut SessionState,
                _client_id: ClientId,
                object: &$object,
                data: &SurfaceHintData,
            ) {
                state
                    .surface_hints
                    .destroy($kind, &object.id(), data.connection);
            }
        }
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

impl SessionState {
    pub(super) fn apply_surface_hints_commit(&mut self, key: SurfaceKey) {
        self.surface_hints.apply_commit(key);
    }

    pub(super) fn forget_surface_hints_surface(&mut self, key: SurfaceKey) {
        self.surface_hints.forget_surface(key);
    }

    pub(super) fn forget_surface_hints_connection(&mut self, connection: ConnectionId) {
        self.surface_hints.forget_connection(connection);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONN: ConnectionId = ConnectionId(1);

    fn key(surface: u64) -> SurfaceKey {
        SurfaceKey {
            connection: CONN,
            surface,
        }
    }

    #[test]
    fn hint_slot_double_buffers() {
        let mut slot = HintSlot::default();
        slot.set_pending(2);
        assert_eq!((slot.committed, slot.pending), (0, 2));
        slot.commit();
        assert_eq!((slot.committed, slot.pending), (2, 2));
        slot.set_pending(3);
        assert_eq!((slot.committed, slot.pending), (2, 3));
        slot.commit();
        assert_eq!((slot.committed, slot.pending), (3, 3));
        slot.reset_pending();
        assert_eq!((slot.committed, slot.pending), (3, 0));
        slot.commit();
        assert_eq!((slot.committed, slot.pending), (0, 0));
        assert!(slot.is_default());
    }

    #[test]
    fn hint_state_double_buffering_destroy_and_duplicate() {
        let id = ObjectId::null();
        let surface = key(1);
        let mut state = SurfaceHintsState::default();
        assert!(matches!(
            state.attach(HintKind::Content, CONN, surface, id.clone()),
            HintAttach::Attached
        ));
        assert!(matches!(
            state.attach(HintKind::Content, CONN, surface, id.clone()),
            HintAttach::Duplicate
        ));
        // The other protocol on the same surface is an independent association.
        assert!(matches!(
            state.attach(HintKind::Tearing, CONN, surface, id.clone()),
            HintAttach::Attached
        ));
        state.set(HintKind::Content, &id, CONN, 2);
        let entry = state.records[0].entries[0].as_ref().expect("content entry");
        assert_eq!((entry.slot.committed, entry.slot.pending), (0, 2));
        state.apply_commit(surface);
        let entry = state.records[0].entries[0].as_ref().expect("content entry");
        assert_eq!((entry.slot.committed, entry.slot.pending), (2, 2));
        // Destroy removes association and schedules a default pending value.
        state.destroy(HintKind::Content, &id, CONN);
        let entry = state.records[0].entries[0].as_ref().expect("revert entry");
        assert!(entry.id.is_none());
        assert_eq!((entry.slot.committed, entry.slot.pending), (2, 0));
        // A new object may be attached before that revert commits.
        assert!(matches!(
            state.attach(HintKind::Content, CONN, surface, id.clone()),
            HintAttach::Attached
        ));
        state.apply_commit(surface);
        let entry = state.records[0].entries[0].as_ref().expect("content entry");
        assert_eq!((entry.slot.committed, entry.slot.pending), (0, 0));
    }

    #[test]
    fn hint_state_pending_revert_record_is_dropped_after_commit() {
        let id = ObjectId::null();
        let surface = key(2);
        let mut state = SurfaceHintsState::default();
        state.attach(HintKind::Tearing, CONN, surface, id.clone());
        state.set(HintKind::Tearing, &id, CONN, 1);
        state.apply_commit(surface);
        state.destroy(HintKind::Tearing, &id, CONN);
        assert_eq!(state.records.len(), 1);
        state.apply_commit(surface);
        assert!(state.records.is_empty());
    }

    #[test]
    fn hint_state_session_wide_bound() {
        let id = ObjectId::null();
        let mut state = SurfaceHintsState::default();
        for conn in 1..=4u64 {
            for surface in 1..=MAX_SURFACE_HINT_RECORDS_PER_CONNECTION as u64 {
                let key = SurfaceKey {
                    connection: ConnectionId(conn),
                    surface,
                };
                assert!(matches!(
                    state.attach(HintKind::Content, ConnectionId(conn), key, id.clone()),
                    HintAttach::Attached
                ));
            }
        }
        assert_eq!(state.records.len(), MAX_SURFACE_HINT_RECORDS);
        let extra = SurfaceKey {
            connection: ConnectionId(5),
            surface: 1,
        };
        assert!(matches!(
            state.attach(HintKind::Content, ConnectionId(5), extra, id.clone()),
            HintAttach::Inert
        ));
    }

    #[test]
    fn hint_state_bounds_and_surface_cleanup() {
        let id = ObjectId::null();
        let mut state = SurfaceHintsState::default();
        for surface in 1..=MAX_SURFACE_HINT_RECORDS_PER_CONNECTION as u64 {
            assert!(matches!(
                state.attach(HintKind::Content, CONN, key(surface), id.clone()),
                HintAttach::Attached
            ));
        }
        assert!(matches!(
            state.attach(HintKind::Content, CONN, key(99), id.clone()),
            HintAttach::Inert
        ));
        state.forget_surface(key(1));
        assert!(matches!(
            state.attach(HintKind::Content, CONN, key(99), id.clone()),
            HintAttach::Attached
        ));
        state.forget_connection(CONN);
        assert!(state.records.is_empty());
    }
}
