//! Bounded authority support for `wp_fractional_scale_manager_v1` (v1,
//! staging fractional-scale) and its per-surface `wp_fractional_scale_v1`.
//!
//! The manager global is advertised at version 1. `get_fractional_scale`
//! validates that the `wl_surface` is live, owned by the requesting connection
//! and tracked by the authority (`client_surface_key`, the same validation
//! used by the other per-surface authority protocols). A live surface may hold
//! at most one live `wp_fractional_scale_v1`: a second creation posts the
//! protocol-defined `fractional_scale_exists` (0) error on the *manager*
//! resource, leaves the existing object attached and makes the new object
//! inert. The protocol defines no error for a dead, foreign or untracked
//! surface, so such a creation leaves the new object inert (it receives no
//! `preferred_scale` event) without a protocol error.
//!
//! Semantics:
//! - `preferred_scale` is sent on the newly created object when it was
//!   attached to a live surface. Pikes has no output scale state: the fixed
//!   headless output advertises `wl_output` scale `Integer(1)` and authority
//!   scaling is fixed at 1.0, so the preferred fractional scale is always
//!   `120` (1.0 expressed as the protocol's 120ths numerator). Because the
//!   output scale can never change in this bounded implementation, no later
//!   `preferred_scale` update exists; a client therefore receives exactly one
//!   `preferred_scale(120)` per created object.
//! - `wp_fractional_scale_v1.destroy` removes the association; the surface can
//!   then create a new object. Manager `destroy` is a valid no-op: existing
//!   objects remain valid and rebinding works.
//! - Destroying the associated `wl_surface` releases the association; the
//!   per-surface object has no requests other than `destroy`, which becomes a
//!   silent no-op. Client disconnect drops that connection's records silently;
//!   other connections are unaffected. Unmapping the surface (NULL buffer
//!   commit) preserves the association, so the state survives re-map.
//! - Bounds: at most `MAX_SURFACE_OBJECT_RECORDS` (32) records session-wide and
//!   `MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION` (8) per connection. An over-limit
//!   creation leaves the new object inert.
//! - Honest limitation: the fractional-scale protocol is an advertisement
//!   protocol. Pikes reports 1.0 (120) truthfully and implements no fractional
//!   output scale, no fractional buffer scaling and no DMA-BUF import; clients
//!   that use `wp_viewport` together with `wp_fractional_scale_v1` get the
//!   bounded viewport crop/scale semantics documented in `viewporter.rs`.
//!   Association state is authority-owned, has no worker involvement, survives
//!   presentation-worker replacement and needs no session-lock special case.

use smithay::reexports::wayland_server::{DataInit, Dispatch, GlobalDispatch, New, Resource};
use wayland_protocols::wp::fractional_scale::v1::server::wp_fractional_scale_manager_v1::{
    self, WpFractionalScaleManagerV1,
};
use wayland_protocols::wp::fractional_scale::v1::server::wp_fractional_scale_v1::{
    self, WpFractionalScaleV1,
};

use super::*;

pub(super) const FRACTIONAL_SCALE_VERSION: u32 = 1;
/// Preferred scale numerator with denominator 120 for the fixed output scale
/// 1.0 (`wl_output` scale `Integer(1)`).
pub(super) const PREFERRED_SCALE_120THS: u32 = 120;

#[derive(Default)]
pub(crate) struct FractionalScaleState {
    pub(super) records: SurfaceObjectTable<()>,
}

authority_global!(WpFractionalScaleManagerV1, FRACTIONAL_SCALE_VERSION);
connection_global_dispatch!(WpFractionalScaleManagerV1);

dispatch_request!(
    WpFractionalScaleManagerV1,
    wp_fractional_scale_manager_v1::Request,
    super::ConnectionData,
    |state, client, manager, request, data, _dh, data_init| {
        let wp_fractional_scale_manager_v1::Request::GetFractionalScale { id, surface } = request
        else {
            return;
        };
        let object = init_connection_data!(data_init, id, data.connection);
        if !object.is_alive() {
            return;
        }
        let Some(key) = state.client_surface_key(&surface, client, data.connection) else {
            return;
        };
        match state
            .fractional_scale
            .records
            .attach(data.connection, key, object.id())
        {
            SurfaceAttach::Duplicate => {
                if manager.is_alive() {
                    manager.post_error(
                        wp_fractional_scale_manager_v1::Error::FractionalScaleExists,
                        "wl_surface already has a fractional scale object",
                    );
                }
            }
            SurfaceAttach::Attached => {
                if object.is_alive() {
                    object.preferred_scale(PREFERRED_SCALE_120THS);
                }
            }
            SurfaceAttach::Inert => {}
        }
    }
);

dispatch_request_destroyed!(
    WpFractionalScaleV1,
    wp_fractional_scale_v1::Request,
    super::ConnectionData,
    |state, _client, object, _request, data, _dh, _data_init| {
        state
            .fractional_scale
            .records
            .forget_object(data.connection, &object.id());
    },
    |state, _client_id, object, data| {
        state
            .fractional_scale
            .records
            .forget_object(data.connection, &object.id());
    }
);

#[cfg(test)]
mod tests {
    use super::super::protocol::{
        MAX_SURFACE_OBJECT_RECORDS, MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION,
    };
    use super::*;
    use smithay::reexports::wayland_server::backend::ObjectId;

    const CONN: ConnectionId = ConnectionId(1);

    fn key(connection: u64, surface: u64) -> SurfaceKey {
        SurfaceKey {
            connection: ConnectionId(connection),
            surface,
        }
    }

    #[test]
    fn preferred_scale_is_one_in_120ths() {
        assert_eq!(PREFERRED_SCALE_120THS, 120);
        assert_eq!(FRACTIONAL_SCALE_VERSION, 1);
    }

    #[test]
    fn attach_duplicate_destroy_and_surface_cleanup() {
        let id = ObjectId::null();
        let mut state = FractionalScaleState::default();
        assert_eq!(
            state.records.attach(CONN, key(1, 1), id.clone()),
            SurfaceAttach::Attached
        );
        assert_eq!(state.records.entries.len(), 1);
        assert_eq!(
            state.records.attach(CONN, key(1, 1), id.clone()),
            SurfaceAttach::Duplicate
        );
        // Another surface (other connection, distinct object id) is independent.
        let other_conn = ConnectionId(2);
        assert_eq!(
            state.records.attach(other_conn, key(2, 2), id.clone()),
            SurfaceAttach::Attached
        );
        // Destroy removes only that object association; recreation works.
        state.records.forget_object(CONN, &id);
        assert_eq!(state.records.entries.len(), 1);
        assert_eq!(
            state.records.attach(CONN, key(1, 1), id.clone()),
            SurfaceAttach::Attached
        );
        // Surface destruction removes the association; the destroyed-surface
        // tombstone stays bounded by the still-live protocol object and is
        // dropped when that object is destroyed.
        state.records.forget_surface(key(1, 1));
        assert_eq!(state.records.entries.len(), 2);
        assert!(state.records.live_index(key(1, 1)).is_none());
        state.records.forget_object(CONN, &id);
        assert_eq!(state.records.entries.len(), 1);
        state.records.forget_object(other_conn, &id);
        assert!(state.records.entries.is_empty());
    }

    #[test]
    fn bounds_and_connection_cleanup() {
        let id = ObjectId::null();
        let mut state = FractionalScaleState::default();
        for surface in 1..=MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION as u64 {
            assert_eq!(
                state.records.attach(CONN, key(1, surface), id.clone()),
                SurfaceAttach::Attached
            );
        }
        assert_eq!(
            state.records.attach(CONN, key(1, 99), id.clone()),
            SurfaceAttach::Inert
        );
        assert_eq!(
            state.records.entries.len(),
            MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION
        );
        for connection in 2..=4u64 {
            for surface in 1..=MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION as u64 {
                assert_eq!(
                    state.records.attach(
                        ConnectionId(connection),
                        key(connection, surface),
                        id.clone()
                    ),
                    SurfaceAttach::Attached
                );
            }
        }
        assert_eq!(state.records.entries.len(), MAX_SURFACE_OBJECT_RECORDS);
        assert_eq!(
            state.records.attach(ConnectionId(5), key(5, 1), id.clone()),
            SurfaceAttach::Inert
        );
        state.records.forget_connection(CONN);
        assert_eq!(
            state.records.entries.len(),
            MAX_SURFACE_OBJECT_RECORDS - MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION
        );
        assert_eq!(
            state.records.attach(CONN, key(1, 1), id.clone()),
            SurfaceAttach::Attached
        );
    }
}
