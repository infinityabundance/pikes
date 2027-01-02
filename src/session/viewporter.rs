//! Bounded authority support for `wp_viewporter` (v1, stable viewporter).
//!
//! The manager global is advertised at version 1. `get_viewport` validates
//! that the `wl_surface` is live, owned by the requesting connection and
//! tracked by the authority (`client_surface_key`). A live surface may hold at
//! most one live `wp_viewport`: a second creation posts the protocol-defined
//! `viewport_exists` (0) error on the *manager* resource, leaves the existing
//! object attached and makes the new object inert. The protocol defines no
//! error for a dead, foreign or untracked surface, so such a creation leaves
//! the new object inert without a protocol error.
//!
//! Semantics:
//! - `set_source` stores the source rectangle in 24.8 fixed point (`-1.0` on
//!   all four arguments unsets it back to the full buffer). Any other
//!   combination with negative x/y or non-positive width/height, or an
//!   argument whose value exceeds `MAX_SURFACE_DIM` (8192, the largest
//!   possible surface buffer), posts the protocol-defined `bad_value` (0)
//!   error on the `wp_viewport` resource immediately and leaves pending state
//!   unchanged.
//! - `set_destination` stores the destination size (`-1,-1` unsets it). A
//!   non-positive width or height, or one larger than `MAX_SURFACE_DIM`,
//!   posts `bad_value` on the `wp_viewport` resource immediately and leaves
//!   pending state unchanged (the protocol XML assigns `bad_value` to a
//!   non-positive destination; `bad_size` is reserved for a non-integral
//!   source rectangle applied without a destination).
//! - Both are double-buffered: request values become the committed viewport
//!   state at the associated surface's next `wl_surface.commit` (applied at
//!   the authority's single client surface commit point next to the sibling
//!   surface-hint commit hooks, independent of surface role).
//! - At commit, a pending source rectangle applied without a destination size
//!   must have integral width and height (`bad_size` (1) otherwise), and a
//!   pending source rectangle extending outside the surface's non-NULL buffer
//!   posts `out_of_buffer` (2) (a NULL buffer never raises `out_of_buffer`).
//!   Either commit-time error is posted on the `wp_viewport` resource and
//!   reverts pending state to the last committed value.
//! - `destroy` removes the association and is equivalent to unsetting both
//!   source and destination with the same double-buffered semantics: pending
//!   becomes the default and applies at the next commit, so a still-visible
//!   surface keeps its committed crop/scale until that commit. A new viewport
//!   may then be created for the surface. Manager `destroy` is a valid no-op:
//!   existing viewports remain valid and rebinding works.
//! - Destroying the associated `wl_surface` releases the live association and
//!   committed state; any later request (including `destroy`) on the still
//!   live object reports the protocol-defined `no_surface` (3) outcome (only
//!   `wp_viewport.destroy` is accepted silently as cleanup). Client disconnect
//!   and resource teardown silently drop records; other connections are
//!   unaffected. Unmapping the surface (NULL buffer commit) preserves the
//!   association and committed state, so re-map keeps it.
//! - Bounds: at most `MAX_SURFACE_OBJECT_RECORDS` (32) records session-wide and
//!   `MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION` (8) per connection (including
//!   pending revert and destroyed-surface tombstone records, which are bounded
//!   by the live client objects that own them). An over-limit creation leaves
//!   the new object inert.
//!
//! Visible effect and honest limitations:
//! - Viewport state is authority-owned and survives presentation-worker
//!   replacement. At commit the authority resolves the committed source
//!   rectangle (24.8 fixed) and destination size against the committed buffer
//!   and places the result in the ordinary layer metadata: `(src_x, src_y)`
//!   buffer source origin, `(src_width, src_height)` source span in buffer
//!   pixels and the layer destination tile. The replaceable software composer
//!   then maps destination pixel `(d_x, d_y)` (relative to the layer origin)
//!   to buffer pixel
//!   `src_x + floor(d_x * src_width / tile_width)`,
//!   `src_y + floor(d_y * src_height / tile_height)`
//!   (non-negative integer division, i.e. nearest-neighbour with floor
//!   sampling). A destination size equal to the source span therefore
//!   reproduces the buffer 1:1, a smaller destination is a deterministic
//!   nearest-neighbour downscale and a larger destination an upscale. No
//!   filtering, fractional interpolation or DMA-BUF import is implemented.
//! - Fixed-point quantisation: the resolved source origin and span are
//!   floored to whole buffer pixels (`fixed / 256`). With an unset
//!   destination a non-integral source width/height is rejected with
//!   `bad_size` at commit as required, so quantisation only applies to
//!   fractional source rectangles that declare a destination size.
//! - Pikes ignores `wl_surface.set_buffer_scale` for composition (existing
//!   bounded behaviour), so viewport source coordinates are interpreted in
//!   buffer pixels (the protocol's buffer scale 1 order). Output scale is
//!   fixed at 1.0 (`wl_output` scale `Integer(1)`), so the destination size
//!   is the surface's logical size at 1:1 in the output.
//! - A viewport destination smaller than the box the compositor placed the
//!   surface in (layer-shell assigned size, WM tile or explicit xdg window
//!   geometry) clamps the drawn destination to the placed box: the source
//!   rectangle is scaled to the placed rectangle and clipped by its normal
//!   layer clip. The WM does not feed the viewport destination into window
//!   layout, configure sizes or hit-testing; a viewport-using WM client is
//!   expected to size its buffer to the configured tile times its scale.
//! - Subsurfaces and popups honour committed viewport state through the same
//!   placed-layer path; direct scanout, overlays and GL-worker resampling are
//!   not implemented (the software composer is the reference path).

use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::{DataInit, Dispatch, GlobalDispatch, New, Resource};
use wayland_protocols::wp::viewporter::server::wp_viewport::{self, WpViewport};
use wayland_protocols::wp::viewporter::server::wp_viewporter::{self, WpViewporter};

use super::*;
use crate::core::MAX_SURFACE_DIM;

pub(super) const VIEWPORTER_VERSION: u32 = 1;
/// 24.8 fixed point: one surface coordinate unit.
const FIXED_ONE: i32 = 256;
/// Largest accepted coordinate in surface units: the largest surface buffer.
const FIXED_LIMIT_UNITS: f64 = MAX_SURFACE_DIM as f64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ViewportState {
    /// Source rectangle `(x, y, width, height)` in 24.8 fixed surface units.
    source: Option<[i32; 4]>,
    /// Destination size in surface-local coordinates.
    destination: Option<(u32, u32)>,
}

/// Resolved viewport geometry for one committed buffer: source origin and
/// span in buffer pixels plus the destination (surface-local) size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ViewportGeometry {
    pub src_x: i32,
    pub src_y: i32,
    pub src_w: u32,
    pub src_h: u32,
    pub dest_w: u32,
    pub dest_h: u32,
}

impl ViewportState {
    /// Resolve the committed state against a committed buffer size. Returns
    /// `None` when neither source nor destination is set (legacy 1:1 layer).
    pub(super) fn resolve(self, buffer: (u32, u32)) -> Option<ViewportGeometry> {
        if self.source.is_none() && self.destination.is_none() {
            return None;
        }
        let (bw, bh) = (buffer.0.max(1), buffer.1.max(1));
        let (src_x, src_y, src_w, src_h) = match self.source {
            Some([x, y, w, h]) => (
                (x / FIXED_ONE).max(0),
                (y / FIXED_ONE).max(0),
                ((w / FIXED_ONE) as u32).clamp(1, bw),
                ((h / FIXED_ONE) as u32).clamp(1, bh),
            ),
            None => (0, 0, bw, bh),
        };
        let (dest_w, dest_h) = self.destination.unwrap_or((src_w, src_h));
        Some(ViewportGeometry {
            src_x,
            src_y,
            src_w,
            src_h,
            dest_w,
            dest_h,
        })
    }
}

#[derive(Default)]
pub(crate) struct ViewporterState {
    pub(super) records: SurfaceObjectTable<ViewportState>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ViewportOutcome {
    Ok,
    Inert,
    DeadSurface,
    BadValue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ViewportCommitError {
    BadSize,
    OutOfBuffer,
}

impl ViewporterState {
    fn locate_live(
        &mut self,
        connection: ConnectionId,
        object: &ObjectId,
    ) -> Result<usize, ViewportOutcome> {
        match self.records.locate(connection, object) {
            SurfaceLookup::Live(index) => Ok(index),
            SurfaceLookup::DeadSurface => Err(ViewportOutcome::DeadSurface),
            SurfaceLookup::Missing => Err(ViewportOutcome::Inert),
        }
    }

    fn set_source(
        &mut self,
        connection: ConnectionId,
        object: &ObjectId,
        fixed: [f64; 4],
    ) -> ViewportOutcome {
        let index = match self.locate_live(connection, object) {
            Ok(index) => index,
            Err(outcome) => return outcome,
        };
        if fixed == [-1.0; 4] {
            self.records.entries[index].pending.source = None;
            return ViewportOutcome::Ok;
        }
        let valid = fixed
            .iter()
            .all(|value| *value >= 0.0 && *value <= FIXED_LIMIT_UNITS)
            && fixed[2] > 0.0
            && fixed[3] > 0.0;
        if !valid {
            return ViewportOutcome::BadValue;
        }
        self.records.entries[index].pending.source =
            Some(fixed.map(|value| (value * f64::from(FIXED_ONE)) as i32));
        ViewportOutcome::Ok
    }

    fn set_destination(
        &mut self,
        connection: ConnectionId,
        object: &ObjectId,
        destination: (i32, i32),
    ) -> ViewportOutcome {
        let index = match self.locate_live(connection, object) {
            Ok(index) => index,
            Err(outcome) => return outcome,
        };
        if destination == (-1, -1) {
            self.records.entries[index].pending.destination = None;
            return ViewportOutcome::Ok;
        }
        let (width, height) = destination;
        let limit = MAX_SURFACE_DIM as i32;
        if width <= 0 || height <= 0 || width > limit || height > limit {
            return ViewportOutcome::BadValue;
        }
        self.records.entries[index].pending.destination = Some((width as u32, height as u32));
        ViewportOutcome::Ok
    }

    fn destroy(&mut self, connection: ConnectionId, object: &ObjectId) {
        match self.records.locate(connection, object) {
            SurfaceLookup::Live(index) => self.records.detach(index),
            SurfaceLookup::DeadSurface => self.records.forget_object(connection, object),
            SurfaceLookup::Missing => {}
        }
    }

    /// Validate pending state at surface commit. `buffer` is the committed
    /// non-NULL buffer size (source bounds are checked against it).
    fn validate_commit(
        state: ViewportState,
        buffer: Option<(u32, u32)>,
    ) -> Option<ViewportCommitError> {
        let Some([x, y, w, h]) = state.source else {
            return None;
        };
        if state.destination.is_none() && (w % FIXED_ONE != 0 || h % FIXED_ONE != 0) {
            return Some(ViewportCommitError::BadSize);
        }
        if let Some((bw, bh)) = buffer {
            let (x, y, w, h) = (i64::from(x), i64::from(y), i64::from(w), i64::from(h));
            let limit_w = i64::from(bw) * i64::from(FIXED_ONE);
            let limit_h = i64::from(bh) * i64::from(FIXED_ONE);
            if x + w > limit_w || y + h > limit_h {
                return Some(ViewportCommitError::OutOfBuffer);
            }
        }
        None
    }

    /// Apply pending viewport state at the surface commit. Invalid pending
    /// state posts the protocol error on the object resource and reverts to
    /// the committed value. Returns true when the committed state changed.
    pub(super) fn apply_commit(
        &mut self,
        surface: SurfaceKey,
        buffer: Option<(u32, u32)>,
        dh: &DisplayHandle,
    ) -> bool {
        let Some(index) = self.records.live_index(surface) else {
            return false;
        };
        let pending = self.records.entries[index].pending;
        if let Some(error) = Self::validate_commit(pending, buffer) {
            let (code, message) = match error {
                ViewportCommitError::BadSize => (
                    wp_viewport::Error::BadSize,
                    "source rectangle width/height is not integral without a destination size",
                ),
                ViewportCommitError::OutOfBuffer => (
                    wp_viewport::Error::OutOfBuffer,
                    "source rectangle extends outside the surface buffer",
                ),
            };
            let object = self.records.entries[index].object.clone();
            if let Some(object) = object
                .and_then(|id| WpViewport::from_id(dh, id).ok())
                .filter(Resource::is_alive)
            {
                object.post_error(code, message);
            }
            let committed = self.records.entries[index].committed;
            self.records.entries[index].pending = committed;
            return false;
        }
        let entry = &mut self.records.entries[index];
        let changed = entry.committed != pending;
        entry.committed = pending;
        self.records.trim(index);
        changed
    }
}

authority_global!(WpViewporter, VIEWPORTER_VERSION);
connection_global_dispatch!(WpViewporter);

dispatch_request!(
    WpViewporter,
    wp_viewporter::Request,
    super::ConnectionData,
    |state, client, manager, request, data, _dh, data_init| {
        let wp_viewporter::Request::GetViewport { id, surface } = request else {
            return;
        };
        let object = init_connection_data!(data_init, id, data.connection);
        if !object.is_alive() {
            return;
        }
        let Some(key) = state.client_surface_key(&surface, client, data.connection) else {
            return;
        };
        if state
            .viewporter
            .records
            .attach(data.connection, key, object.id())
            == SurfaceAttach::Duplicate
            && manager.is_alive()
        {
            manager.post_error(
                wp_viewporter::Error::ViewportExists,
                "wl_surface already has a viewport object",
            );
        }
    }
);

dispatch_request_destroyed!(
    WpViewport,
    wp_viewport::Request,
    super::ConnectionData,
    |state, _client, object, request, data, _dh, _data_init| {
        let id = object.id();
        let outcome = match request {
            wp_viewport::Request::SetSource {
                x,
                y,
                width,
                height,
            } => state
                .viewporter
                .set_source(data.connection, &id, [x, y, width, height]),
            wp_viewport::Request::SetDestination { width, height } => state
                .viewporter
                .set_destination(data.connection, &id, (width, height)),
            wp_viewport::Request::Destroy => {
                state.viewporter.destroy(data.connection, &id);
                return;
            }
            _ => return,
        };
        if !object.is_alive() {
            return;
        }
        match outcome {
            ViewportOutcome::BadValue => object.post_error(
                wp_viewport::Error::BadValue,
                "invalid viewport source or destination",
            ),
            ViewportOutcome::DeadSurface => {
                object.post_error(wp_viewport::Error::NoSurface, "wl_surface was destroyed")
            }
            ViewportOutcome::Ok | ViewportOutcome::Inert => {}
        }
    },
    |state, _client_id, object, data| {
        state
            .viewporter
            .records
            .forget_object(data.connection, &object.id());
    }
);

impl SessionState {
    /// Committed viewport geometry for a surface and committed buffer size.
    pub(super) fn viewport_geometry(
        &self,
        key: SurfaceKey,
        buffer: (u32, u32),
    ) -> Option<ViewportGeometry> {
        self.viewporter.records.committed(key).resolve(buffer)
    }

    /// Surface-local size of a committed buffer: the viewport destination size
    /// when a viewport is committed, otherwise the buffer size.
    pub(super) fn surface_size(&self, key: SurfaceKey, buffer: (u32, u32)) -> (u32, u32) {
        self.viewport_geometry(key, buffer)
            .map_or(buffer, |geometry| (geometry.dest_w, geometry.dest_h))
    }

    /// Apply committed viewport state to a placed layer: the viewport source
    /// origin/span replaces window geometry as the rendered source and the
    /// destination tile is clamped to the viewport destination size.
    pub(super) fn apply_viewport_layer(&self, layer: &mut Layer) {
        let Some(geometry) = self.viewport_geometry(layer.surface, (layer.width, layer.height))
        else {
            layer.src_width = 0;
            layer.src_height = 0;
            return;
        };
        layer.src_x = geometry.src_x;
        layer.src_y = geometry.src_y;
        layer.src_width = geometry.src_w;
        layer.src_height = geometry.src_h;
        layer.tile_width = layer.tile_width.min(geometry.dest_w);
        layer.tile_height = layer.tile_height.min(geometry.dest_h);
    }
}

#[cfg(test)]
mod tests {
    use super::super::protocol::{
        SurfaceObject, MAX_SURFACE_OBJECT_RECORDS, MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION,
    };
    use super::*;
    use smithay::reexports::wayland_server::Display;

    const CONN: ConnectionId = ConnectionId(1);
    const FIXED_128: i32 = 128;

    fn key(surface: u64) -> SurfaceKey {
        SurfaceKey {
            connection: CONN,
            surface,
        }
    }

    fn state_with(records: Vec<(ConnectionId, SurfaceKey, ObjectId)>) -> ViewporterState {
        let mut state = ViewporterState::default();
        for (connection, surface, object) in records {
            state.records.entries.push(SurfaceObject {
                connection,
                surface,
                object: Some(object),
                surface_live: true,
                pending: ViewportState::default(),
                committed: ViewportState::default(),
            });
        }
        state
    }

    fn source(x: f64, y: f64, w: f64, h: f64) -> [f64; 4] {
        [x, y, w, h]
    }

    fn display_handle() -> (Display<()>, DisplayHandle) {
        let display: Display<()> = Display::new().expect("test display");
        let dh = display.handle();
        (display, dh)
    }

    #[test]
    fn resolve_defaults_crop_and_scale_are_exact() {
        let state = ViewportState::default();
        assert!(state.resolve((100, 50)).is_none());
        // Destination only: source is the full buffer, scaled to destination.
        let state = ViewportState {
            destination: Some((50, 25)),
            ..ViewportState::default()
        };
        assert_eq!(
            state.resolve((100, 50)),
            Some(ViewportGeometry {
                src_x: 0,
                src_y: 0,
                src_w: 100,
                src_h: 50,
                dest_w: 50,
                dest_h: 25,
            })
        );
        // Source only: destination defaults to the source size (crop).
        let state = ViewportState {
            source: Some([
                10 * FIXED_ONE,
                4 * FIXED_ONE,
                30 * FIXED_ONE,
                20 * FIXED_ONE,
            ]),
            ..ViewportState::default()
        };
        assert_eq!(
            state.resolve((100, 50)),
            Some(ViewportGeometry {
                src_x: 10,
                src_y: 4,
                src_w: 30,
                src_h: 20,
                dest_w: 30,
                dest_h: 20,
            })
        );
        // Both: crop and upscale with fractional source quantised by floor.
        let state = ViewportState {
            source: Some([
                2 * FIXED_ONE + FIXED_128,
                FIXED_ONE,
                20 * FIXED_ONE + FIXED_128,
                10 * FIXED_ONE,
            ]),
            destination: Some((246, 33)),
        };
        assert_eq!(
            state.resolve((100, 50)),
            Some(ViewportGeometry {
                src_x: 2,
                src_y: 1,
                src_w: 20,
                src_h: 10,
                dest_w: 246,
                dest_h: 33,
            })
        );
    }

    #[test]
    fn commit_validation_bad_size_out_of_buffer_and_null_buffer() {
        let fractional = ViewportState {
            source: Some([0, 0, FIXED_128, FIXED_ONE]),
            destination: None,
        };
        assert_eq!(
            ViewporterState::validate_commit(fractional, Some((10, 10))),
            Some(ViewportCommitError::BadSize)
        );
        assert_eq!(
            ViewporterState::validate_commit(fractional, None),
            Some(ViewportCommitError::BadSize)
        );
        let integral = ViewportState {
            source: Some([0, 0, 10 * FIXED_ONE, 10 * FIXED_ONE]),
            destination: None,
        };
        assert_eq!(
            ViewporterState::validate_commit(integral, Some((10, 10))),
            None
        );
        assert_eq!(
            ViewporterState::validate_commit(integral, Some((10, 9))),
            Some(ViewportCommitError::OutOfBuffer)
        );
        let shifted = ViewportState {
            source: Some([FIXED_ONE, 0, 10 * FIXED_ONE, 10 * FIXED_ONE]),
            destination: None,
        };
        assert_eq!(
            ViewporterState::validate_commit(shifted, Some((10, 10))),
            Some(ViewportCommitError::OutOfBuffer)
        );
        // A NULL buffer never raises out_of_buffer.
        assert_eq!(ViewporterState::validate_commit(integral, None), None);
        // A fractional source with a destination size is valid.
        let scaled = ViewportState {
            source: Some([0, 0, FIXED_128, FIXED_ONE]),
            destination: Some((4, 4)),
        };
        assert_eq!(ViewporterState::validate_commit(scaled, Some((4, 4))), None);
    }

    #[test]
    fn state_double_buffers_destroy_reverts_and_cleans_up() {
        let surface = key(1);
        let object = ObjectId::null();
        let other_conn = ConnectionId(2);
        let other_surface = SurfaceKey {
            connection: other_conn,
            surface: 2,
        };
        let (_display, dh) = display_handle();
        // Pending state is invisible until the surface commit.
        let mut state = state_with(vec![(CONN, surface, object.clone())]);
        assert_eq!(
            state.set_destination(CONN, &object, (40, 20)),
            ViewportOutcome::Ok
        );
        assert_eq!(state.records.committed(surface), ViewportState::default());
        assert!(state.apply_commit(surface, Some((80, 40)), &dh));
        assert_eq!(state.records.committed(surface).destination, Some((40, 20)));
        // Re-applying the same pending value is not a change.
        assert!(!state.apply_commit(surface, Some((80, 40)), &dh));
        // Destroy is a double-buffered revert applied on the next commit.
        state.destroy(CONN, &object);
        assert_eq!(state.records.committed(surface).destination, Some((40, 20)));
        assert!(state.apply_commit(surface, Some((80, 40)), &dh));
        assert_eq!(state.records.committed(surface), ViewportState::default());
        assert!(state.records.entries.is_empty());
        // Invalid pending state reverts to committed at commit.
        let mut state = state_with(vec![(CONN, surface, object.clone())]);
        assert_eq!(
            state.set_source(CONN, &object, source(0.0, 0.0, 4.5, 4.0)),
            ViewportOutcome::Ok
        );
        assert!(!state.apply_commit(surface, Some((8, 8)), &dh));
        assert_eq!(state.records.committed(surface), ViewportState::default());
        assert_eq!(state.records.entries[0].pending, ViewportState::default());
        // Out-of-buffer pending state reverts as well.
        assert_eq!(
            state.set_source(CONN, &object, source(2.0, 0.0, 8.0, 4.0)),
            ViewportOutcome::Ok
        );
        assert!(!state.apply_commit(surface, Some((8, 8)), &dh));
        assert_eq!(state.records.entries[0].pending, ViewportState::default());
        // Surface destruction makes later requests report the dead surface.
        let mut state = state_with(vec![(CONN, surface, object.clone())]);
        state.records.forget_surface(surface);
        assert_eq!(state.records.committed(surface), ViewportState::default());
        assert_eq!(
            state.set_destination(CONN, &object, (4, 4)),
            ViewportOutcome::DeadSurface
        );
        // The dead-surface tombstone remains until the object is destroyed, so
        // every later request still reports the dead surface.
        assert_eq!(state.records.entries.len(), 1);
        assert_eq!(
            state.set_destination(CONN, &object, (4, 4)),
            ViewportOutcome::DeadSurface
        );
        assert_eq!(state.records.entries.len(), 1);
        // Destroy on a dead surface removes the tombstone silently.
        let mut state = state_with(vec![(CONN, surface, object.clone())]);
        state.records.forget_surface(surface);
        state.destroy(CONN, &object);
        assert!(state.records.entries.is_empty());
        // Untracked objects are inert and disconnect cleanup is bounded.
        let mut state = state_with(vec![
            (CONN, surface, object.clone()),
            (other_conn, other_surface, object.clone()),
        ]);
        assert_eq!(
            ViewporterState::default().set_destination(CONN, &object, (4, 4)),
            ViewportOutcome::Inert
        );
        state.records.forget_connection(CONN);
        assert_eq!(state.records.entries.len(), 1);
        assert_eq!(
            state.records.committed(other_surface),
            ViewportState::default()
        );
    }

    #[test]
    fn request_validation_bounds_and_capacity() {
        let surface = key(1);
        let object = ObjectId::null();
        let mut state = state_with(vec![(CONN, surface, object.clone())]);
        for fixed in [
            source(-1.0, 0.0, 1.0, 1.0),
            source(0.0, -1.0, 1.0, 1.0),
            source(0.0, 0.0, 0.0, 1.0),
            source(0.0, 0.0, 1.0, -2.0),
            source(0.0, 0.0, 9000.0, 1.0),
            source(9000.0, 0.0, 1.0, 1.0),
        ] {
            assert_eq!(
                state.set_source(CONN, &object, fixed),
                ViewportOutcome::BadValue
            );
        }
        for destination in [(0, 1), (1, 0), (-2, 4), (4, -2), (9000, 4), (4, 9000)] {
            assert_eq!(
                state.set_destination(CONN, &object, destination),
                ViewportOutcome::BadValue
            );
        }
        // Rejected requests never alter pending state.
        assert_eq!(state.records.entries[0].pending, ViewportState::default());
        // Explicit unset returns to defaults and is accepted.
        assert_eq!(
            state.set_source(CONN, &object, source(-1.0, -1.0, -1.0, -1.0)),
            ViewportOutcome::Ok
        );
        assert_eq!(
            state.set_destination(CONN, &object, (-1, -1)),
            ViewportOutcome::Ok
        );
        assert_eq!(state.records.entries[0].pending, ViewportState::default());
        // Per-connection and session-wide bounds match the shared capacity rule.
        let mut state = ViewporterState::default();
        for surface in 0..MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION as u64 {
            assert_eq!(
                state.records.attach(CONN, key(surface), object.clone()),
                SurfaceAttach::Attached
            );
        }
        assert_eq!(
            state.records.attach(CONN, key(99), object.clone()),
            SurfaceAttach::Inert
        );
        for connection in 2..=4u64 {
            for surface in 0..MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION as u64 {
                let key = SurfaceKey {
                    connection: ConnectionId(connection),
                    surface,
                };
                assert_eq!(
                    state
                        .records
                        .attach(ConnectionId(connection), key, object.clone()),
                    SurfaceAttach::Attached
                );
            }
        }
        assert_eq!(state.records.entries.len(), MAX_SURFACE_OBJECT_RECORDS);
        let fifth = SurfaceKey {
            connection: ConnectionId(5),
            surface: 1,
        };
        assert_eq!(
            state.records.attach(ConnectionId(5), fifth, object.clone()),
            SurfaceAttach::Inert
        );
        state.records.forget_connection(CONN);
        assert_eq!(
            state.records.entries.len(),
            MAX_SURFACE_OBJECT_RECORDS - MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION
        );
    }
}
