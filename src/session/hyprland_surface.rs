//! Bounded authority support for `hyprland_surface_v1` (v2).
//!
//! The pinned XML (`protocols/hyprland/hyprland-surface-v1.xml`, upstream
//! `hyprwm/hyprland-protocols` commit
//! `5758ab13d65e37a6a1ef085d2f56842dfa254235`) declares both
//! `hyprland_surface_manager_v1` and `hyprland_surface_v1` at version 2. The
//! manager global is advertised at version 2 so clients can bind
//! `hyprland_surface_v1` v2 and use `set_visible_region` (since v2).
//!
//! `get_hyprland_surface` validates a live `wl_surface` owned by the requesting
//! connection and tracked by the authority (`client_surface_key`, the same
//! validation as alpha-modifier/viewporter/fractional-scale). A live surface
//! holds at most one live `hyprland_surface_v1` across all managers: a
//! duplicate creation posts `already_constructed` (0) on the manager, leaves
//! the existing association attached and makes the new object inert. Invalid,
//! foreign or dead surfaces leave the new object inert without a protocol error
//! (the XML defines none). Bounds are shared with the sibling per-surface
//! protocols: at most `MAX_SURFACE_OBJECT_RECORDS` (32) records session-wide
//! and `MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION` (8) per connection; an
//! over-limit creation leaves the new object inert. Manager `destroy` is a
//! valid no-op keeping existing objects valid.
//!
//! Semantics:
//! - `set_opacity(opacity fixed)` accepts only the inclusive range
//!   `0.0..=1.0` (24.8 fixed units `0..=256`); negative, `> 1.0`, infinite and
//!   NaN values post `out_of_range` (1) on the `hyprland_surface_v1` object
//!   immediately and leave pending state unchanged. A valid value converts to
//!   the existing alpha-modifier multiplier domain with
//!   `factor = (units * u32::MAX + 128) / 256` (units 0 -> 0, 256 ->
//!   `u32::MAX`). The factor is double-buffered and becomes committed at the
//!   associated surface's next `wl_surface.commit`, independent of surface
//!   role. The default `u32::MAX` reproduces the previous opacity exactly.
//! - Combined layer opacity applies the two factors in one documented order:
//!   `scale_opacity(scale_opacity(base, alpha_factor), hypr_factor)` where
//!   `scale_opacity(base, factor) = (base * factor + u32::MAX/2) / u32::MAX`
//!   clamped to `0..=1000`. All existing layer construction paths use the
//!   shared `alpha_layer_opacity` helper, so ordinary xdg toplevels, WM
//!   windows, layer-shell layers and lock surfaces inherit both multipliers.
//! - `destroy` removes the association and resets both properties to defaults
//!   at the next commit (double-buffered like alpha-modifier/viewport), after
//!   which a new object may be created. Destroying the associated `wl_surface`
//!   drops live state; non-destroy requests on a still-live object report
//!   `no_surface` (0) while the tombstone stays until object destroy, and
//!   `destroy` is silent cleanup. Client disconnect and surface teardown clean
//!   up silently.
//! - `set_visible_region(region, since v2)` is an optimization hint. The
//!   authority copies the bounded region at request time (immediately, so the
//!   client may destroy the `wl_region` right afterwards; NULL clears) using
//!   the existing `wl_region` capture and `MAX_INPUT_REGION_RECTS` (64) bound,
//!   and stores only bounded pending/committed metadata (positive rectangle
//!   count and overflow flag). Foreign/dead regions leave pending unchanged.
//!   The hint is applied at the next commit but does **not** clip, damage or
//!   otherwise change rendering correctness in this increment; drawing more
//!   than the hint is protocol-valid.
//! - State-only commits whose committed opacity changed re-present an already
//!   mapped visible surface through the existing `alpha_state_present` path
//!   (no new snapshot or full-frame copy). Hidden/locked surfaces store the
//!   committed factor for their next presentation; lock scenes and secure
//!   blanking are unchanged. State is authority-owned and survives
//!   presentation-worker replacement.

scanned_protocol_module!("protocols/hyprland/hyprland-surface-v1.xml", [], []);

use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_region::WlRegion;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, GlobalDispatch, New, Resource,
};
use smithay::wayland::compositor::{get_region_attributes, RectangleKind};

use self::generated::server::hyprland_surface_manager_v1::{self, HyprlandSurfaceManagerV1};
use self::generated::server::hyprland_surface_v1::{self, HyprlandSurfaceV1};
use super::*;
use crate::core::input::{
    InputRegionOp, InputRegionRect, SurfaceInputRegion, MAX_INPUT_REGION_RECTS,
};

pub(super) const HYPRLAND_SURFACE_VERSION: u32 = 2;

/// Double-buffered per-surface properties owned by the protocol. The visible
/// region is stored as bounded metadata (positive rectangle count and
/// overflow flag) copied from the client `wl_region` with copy semantics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct HyprlandSurfaceProps {
    pub(super) opacity_factor: u32,
    pub(super) visible_rects: u16,
    pub(super) visible_overflow: bool,
}

impl Default for HyprlandSurfaceProps {
    fn default() -> Self {
        Self {
            opacity_factor: u32::MAX,
            visible_rects: 0,
            visible_overflow: false,
        }
    }
}

#[derive(Default)]
pub(crate) struct HyprlandSurfaceState {
    pub(super) records: SurfaceObjectTable<HyprlandSurfaceProps>,
}

/// Convert a decoded 24.8 fixed opacity (`0.0..=1.0`) to the alpha-modifier
/// `u32` factor domain: `(units * u32::MAX + 128) / 256`, where `units` is the
/// rounded 24.8 fixed value `0..=256`. Returns `None` for non-finite,
/// negative or above-1.0 values.
pub(super) fn opacity_factor_from_fixed(value: f64) -> Option<u32> {
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        return None;
    }
    let units = (value * 256.0).round() as u64;
    Some((((units * u64::from(u32::MAX)) + 128) / 256) as u32)
}

/// Copy one bounded `wl_region` into hint metadata. `None` (NULL region)
/// clears the hint; a dead/foreign region returns `None` so the caller leaves
/// pending state unchanged. Non-positive rectangles are skipped and more than
/// `MAX_INPUT_REGION_RECTS` (64) positive rectangles set the overflow flag.
fn visible_region_hint(region: Option<&WlRegion>, client: &Client) -> Option<(u16, bool)> {
    let Some(region) = region else {
        return Some((0, false));
    };
    if !resource_alive_for_client(region, client) {
        return None;
    }
    let captured =
        SurfaceInputRegion::from_rects(get_region_attributes(region).rects.into_iter().filter_map(
            |(kind, rect)| {
                let op = match kind {
                    RectangleKind::Add => InputRegionOp::Add,
                    RectangleKind::Subtract => InputRegionOp::Subtract,
                };
                InputRegionRect::new(op, rect.loc.x, rect.loc.y, rect.size.w, rect.size.h)
            },
        ));
    Some((
        captured.rects().len().min(MAX_INPUT_REGION_RECTS) as u16,
        captured.overflow,
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SurfaceObjectOutcome {
    Ok,
    Inert,
    DeadSurface,
    OutOfRange,
}

impl HyprlandSurfaceState {
    pub(super) fn apply_commit(&mut self, surface: SurfaceKey) -> bool {
        let Some(index) = self.records.live_index(surface) else {
            return false;
        };
        let entry = &mut self.records.entries[index];
        let opacity_changed = entry.committed.opacity_factor != entry.pending.opacity_factor;
        entry.committed = entry.pending;
        self.records.trim(index);
        opacity_changed
    }

    fn locate_live(
        &mut self,
        connection: ConnectionId,
        object: &ObjectId,
    ) -> Result<usize, SurfaceObjectOutcome> {
        match self.records.locate(connection, object) {
            SurfaceLookup::Live(index) => Ok(index),
            SurfaceLookup::DeadSurface => Err(SurfaceObjectOutcome::DeadSurface),
            SurfaceLookup::Missing => Err(SurfaceObjectOutcome::Inert),
        }
    }

    fn set_opacity(
        &mut self,
        connection: ConnectionId,
        object: &ObjectId,
        opacity: f64,
    ) -> SurfaceObjectOutcome {
        let index = match self.locate_live(connection, object) {
            Ok(index) => index,
            Err(outcome) => return outcome,
        };
        let Some(factor) = opacity_factor_from_fixed(opacity) else {
            return SurfaceObjectOutcome::OutOfRange;
        };
        self.records.entries[index].pending.opacity_factor = factor;
        SurfaceObjectOutcome::Ok
    }

    fn set_visible_region(
        &mut self,
        connection: ConnectionId,
        object: &ObjectId,
        region: Option<&WlRegion>,
        client: &Client,
    ) -> SurfaceObjectOutcome {
        let index = match self.locate_live(connection, object) {
            Ok(index) => index,
            Err(outcome) => return outcome,
        };
        let Some((rects, overflow)) = visible_region_hint(region, client) else {
            return SurfaceObjectOutcome::Inert;
        };
        let entry = &mut self.records.entries[index];
        entry.pending.visible_rects = rects;
        entry.pending.visible_overflow = overflow;
        SurfaceObjectOutcome::Ok
    }

    fn destroy(&mut self, connection: ConnectionId, object: &ObjectId) {
        match self.records.locate(connection, object) {
            SurfaceLookup::Live(index) => self.records.detach(index),
            SurfaceLookup::DeadSurface => self.records.forget_object(connection, object),
            SurfaceLookup::Missing => {}
        }
    }
}

authority_global!(HyprlandSurfaceManagerV1, HYPRLAND_SURFACE_VERSION);
connection_global_dispatch!(HyprlandSurfaceManagerV1);

surface_object_manager_dispatch!(
    HyprlandSurfaceManagerV1,
    hyprland_surface_manager_v1,
    GetHyprlandSurface,
    hyprland_surface,
    hyprland_surface_manager_v1::Error::AlreadyConstructed,
    "wl_surface already has a hyprland surface object",
    |_object| {}
);

dispatch_request_destroyed!(
    HyprlandSurfaceV1,
    hyprland_surface_v1::Request,
    super::ConnectionData,
    |state, client, object, request, data, _dh, _data_init| {
        let id = object.id();
        let outcome = match &request {
            hyprland_surface_v1::Request::SetOpacity { opacity } => state
                .hyprland_surface
                .set_opacity(data.connection, &id, *opacity),
            hyprland_surface_v1::Request::SetVisibleRegion { region } => state
                .hyprland_surface
                .set_visible_region(data.connection, &id, region.as_ref(), client),
            hyprland_surface_v1::Request::Destroy => {
                state.hyprland_surface.destroy(data.connection, &id);
                return;
            }
        };
        if !object.is_alive() {
            return;
        }
        match outcome {
            SurfaceObjectOutcome::DeadSurface => object.post_error(
                hyprland_surface_v1::Error::NoSurface,
                "wl_surface was destroyed",
            ),
            SurfaceObjectOutcome::OutOfRange => object.post_error(
                hyprland_surface_v1::Error::OutOfRange,
                "opacity must be within 0.0 - 1.0 inclusive",
            ),
            SurfaceObjectOutcome::Ok | SurfaceObjectOutcome::Inert => {}
        }
    },
    |state, _client_id, object, data| {
        state
            .hyprland_surface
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

    #[test]
    fn opacity_factor_formula_range_and_rounding() {
        assert_eq!(opacity_factor_from_fixed(0.0), Some(0));
        assert_eq!(opacity_factor_from_fixed(1.0), Some(u32::MAX));
        assert_eq!(opacity_factor_from_fixed(0.5), Some(0x8000_0000));
        assert_eq!(opacity_factor_from_fixed(1.0 / 256.0), Some(16_777_216));
        // 255/256 -> ((255 * u32::MAX + 128) / 256)
        assert_eq!(
            opacity_factor_from_fixed(255.0 / 256.0),
            Some((((255u64 * u64::from(u32::MAX)) + 128) / 256) as u32)
        );
        assert_eq!(opacity_factor_from_fixed(-0.5), None);
        assert_eq!(opacity_factor_from_fixed(1.0 + 1.0 / 256.0), None);
        assert_eq!(opacity_factor_from_fixed(f64::NAN), None);
        assert_eq!(opacity_factor_from_fixed(f64::INFINITY), None);
        assert_eq!(opacity_factor_from_fixed(f64::NEG_INFINITY), None);
    }

    #[test]
    fn state_double_buffers_destroy_reverts_and_reconnects() {
        let surface = SurfaceKey {
            connection: ConnectionId(1),
            surface: 1,
        };
        let object = ObjectId::null();
        let mut state = HyprlandSurfaceState::default();
        assert_eq!(state.records.committed(surface).opacity_factor, u32::MAX);
        assert_eq!(
            state
                .records
                .attach(ConnectionId(1), surface, object.clone()),
            SurfaceAttach::Attached
        );
        assert_eq!(
            state
                .records
                .attach(ConnectionId(1), surface, ObjectId::null()),
            SurfaceAttach::Duplicate
        );
        assert_eq!(
            state.set_opacity(ConnectionId(1), &object, 0.5),
            SurfaceObjectOutcome::Ok
        );
        assert_eq!(state.records.committed(surface).opacity_factor, u32::MAX);
        assert!(state.apply_commit(surface));
        assert_eq!(state.records.committed(surface).opacity_factor, 0x8000_0000);
        // Out-of-range leaves pending unchanged.
        assert_eq!(
            state.set_opacity(ConnectionId(1), &object, -0.25),
            SurfaceObjectOutcome::OutOfRange
        );
        assert_eq!(state.records.entries[0].pending.opacity_factor, 0x8000_0000);
        // destroy is a double-buffered revert to default.
        state.destroy(ConnectionId(1), &object);
        assert_eq!(state.records.committed(surface).opacity_factor, 0x8000_0000);
        assert!(state.apply_commit(surface));
        assert_eq!(state.records.committed(surface).opacity_factor, u32::MAX);
        assert!(state.records.entries.is_empty());
        // Recreation works.
        assert_eq!(
            state
                .records
                .attach(ConnectionId(1), surface, object.clone()),
            SurfaceAttach::Attached
        );
        assert_eq!(
            state.set_opacity(ConnectionId(1), &object, 0.25),
            SurfaceObjectOutcome::Ok
        );
        assert!(state.apply_commit(surface));
        assert_eq!(
            state.records.committed(surface).opacity_factor,
            opacity_factor_from_fixed(0.25).unwrap()
        );
        // Surface destruction leaves a dead-surface tombstone.
        state.records.forget_surface(surface);
        assert_eq!(
            state.set_opacity(ConnectionId(1), &object, 0.5),
            SurfaceObjectOutcome::DeadSurface
        );
        assert_eq!(
            state.locate_live(ConnectionId(1), &object),
            Err(SurfaceObjectOutcome::DeadSurface)
        );
        assert_eq!(state.records.entries.len(), 1);
        state.destroy(ConnectionId(1), &object);
        assert!(state.records.entries.is_empty());
    }

    fn hint_from_rects(rects: &[(RectangleKind, (i32, i32, i32, i32))]) -> (u16, bool) {
        let captured = SurfaceInputRegion::from_rects(rects.iter().copied().filter_map(
            |(kind, (x, y, w, h))| {
                let op = match kind {
                    RectangleKind::Add => InputRegionOp::Add,
                    RectangleKind::Subtract => InputRegionOp::Subtract,
                };
                InputRegionRect::new(op, x, y, w, h)
            },
        ));
        (
            captured.rects().len().min(MAX_INPUT_REGION_RECTS) as u16,
            captured.overflow,
        )
    }

    #[test]
    fn visible_region_hint_is_bounded_and_overflow_flagged() {
        assert_eq!(hint_from_rects(&[]), (0, false));
        assert_eq!(
            hint_from_rects(&[
                (RectangleKind::Add, (0, 0, 1, 1)),
                (RectangleKind::Subtract, (1, 1, 2, 2)),
            ]),
            (2, false)
        );
        let many: Vec<_> = (0..MAX_INPUT_REGION_RECTS + 1)
            .map(|i| (RectangleKind::Add, (i as i32, 0, 1, 1)))
            .collect();
        assert!(hint_from_rects(&many).1);
        assert_eq!(
            hint_from_rects(&[
                (RectangleKind::Add, (0, 0, 0, 1)),
                (RectangleKind::Add, (0, 0, 1, 1)),
            ]),
            (1, false)
        );
    }

    #[test]
    fn state_bounds_are_per_connection_and_session_wide() {
        let mut state = HyprlandSurfaceState::default();
        for surface in 0..MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION {
            let key = SurfaceKey {
                connection: ConnectionId(1),
                surface: surface as u64,
            };
            assert_eq!(
                state.records.attach(ConnectionId(1), key, ObjectId::null()),
                SurfaceAttach::Attached
            );
        }
        assert_eq!(
            state.records.attach(
                ConnectionId(1),
                SurfaceKey {
                    connection: ConnectionId(1),
                    surface: 99
                },
                ObjectId::null()
            ),
            SurfaceAttach::Inert
        );
        for connection in 2..=4u64 {
            for surface in 0..MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION {
                let key = SurfaceKey {
                    connection: ConnectionId(connection),
                    surface: surface as u64,
                };
                assert_eq!(
                    state
                        .records
                        .attach(ConnectionId(connection), key, ObjectId::null()),
                    SurfaceAttach::Attached
                );
            }
        }
        assert_eq!(state.records.entries.len(), MAX_SURFACE_OBJECT_RECORDS);
        assert_eq!(
            state.records.attach(
                ConnectionId(5),
                SurfaceKey {
                    connection: ConnectionId(5),
                    surface: 1
                },
                ObjectId::null()
            ),
            SurfaceAttach::Inert
        );
        state.records.forget_connection(ConnectionId(1));
        assert_eq!(
            state.records.entries.len(),
            MAX_SURFACE_OBJECT_RECORDS - MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION
        );
    }
}
