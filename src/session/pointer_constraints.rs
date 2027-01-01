//! Bounded authority support for `zwp_pointer_constraints_v1` (v1, unstable
//! pointer-constraints protocol).
//!
//! The manager global is advertised at version 1 for the session's single
//! synthetic seat. `lock_pointer`/`confine_pointer` validate that the
//! requesting connection owns a live `wl_pointer` (tracked in the authority's
//! pointer records) and a live `wl_surface` (tracked in `surface_keys` /
//! `surfaces`); an invalid, foreign or untracked object leaves the new
//! constraint resource inert with a working `destroy` and posts no misleading
//! error. Region rectangles are copied from the `wl_region` at request/set_region
//! time with the same bounded add/subtract representation used for committed
//! input regions; an unrepresentable/overflowed region is rejected at creation
//! and fails closed (empty) on `set_region`.
//!
//! Activation: a constraint is active only while the session is unlocked, the
//! pointer focus is the constrained surface itself, and the output-space
//! pointer position lies inside the intersection of the explicit region (when
//! non-null) and the surface's committed input region (or the whole surface
//! when neither is set). `locked`/`confined` is sent exactly once on activation
//! and `unlocked`/`unconfined` exactly once on compositor deactivation (focus
//! loss, surface unmap/destroy, pointer release, session lock, or a committed
//! region change that excludes the pointer). `oneshot` constraints become
//! defunct after deactivation and never reactivate; a defunct oneshot object
//! stays tracked for destroy/cleanup but no longer blocks a new constraint on
//! the same surface (`already_constrained` covers live requested/active
//! constraints; persistent and not-yet-activated requests block). `persistent`
//! constraints may reactivate and emit the activation event again.
//! `set_region` and `set_cursor_position_hint` are double-buffered: their
//! pending state is applied on the next `wl_surface.commit` of the constrained
//! surface and activation is re-evaluated at that commit. Hints are validated
//! as finite fixed-point values within the synthetic pointer coordinate bound
//! and stored, but Pikes never warps the cursor on unlock (the protocol only
//! allows a compositor to warp); invalid/NaN/out-of-range hints are ignored.
//!
//! Input: while a lock is active, synthetic/raw pointer moves do not move the
//! authority `InputState` pointer and emit no `wl_pointer.motion`; raw relative
//! deltas are still delivered through the existing `zwp_relative_pointer_v1`
//! path, and button/axis events are unaffected. While a confine is active, the
//! raw unclipped delta is still delivered to relative pointers, while the
//! pointer position is clamped to the constraint region intersection before
//! normal `move_pointer` processing, so `wl_pointer.motion` reports the clamped
//! surface-local position. Relative tracking uses a raw absolute coordinate
//! initialized to the pointer position when a constraint becomes active; on
//! deactivation it is cleared (Pikes does not warp on unlock). Compositor
//! cursor warps are ignored while locked and clamped while confined (they are
//! not relative motion).
//!
//! Surface removal: unmapping keeps the record (deactivated; persistent may
//! reactivate if the surface remaps) while destroying the `wl_surface` sends a
//! deactivation event if active and then removes the record. Constraint
//! `destroy` deactivates silently (no event is required by the protocol) and
//! removes tracking; client disconnect removes all records for the connection.
//! Manager destroy is a valid no-op. Bounds: at most
//! `MAX_POINTER_CONSTRAINTS` (32) session-wide and 8 per connection; overflow
//! leaves the new object inert. Constraint state is authority-owned and
//! survives presentation-worker replacement. Confinement clamping uses the
//! positive rectangle intersections of the effective region and falls back to
//! the current (already allowed) pointer position if a requested point lies in
//! a subtracted hole with no nearer allowed candidate; the pointer therefore
//! never leaves the allowed region.

use smithay::reexports::wayland_server::backend::{ClientId, ObjectId};
use smithay::reexports::wayland_server::protocol::{
    wl_pointer::WlPointer, wl_region::WlRegion, wl_surface::WlSurface,
};
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
};
use smithay::wayland::compositor::{get_region_attributes, RectangleKind};
use wayland_protocols::wp::pointer_constraints::zv1::server::zwp_confined_pointer_v1::{
    self, ZwpConfinedPointerV1,
};
use wayland_protocols::wp::pointer_constraints::zv1::server::zwp_locked_pointer_v1::{
    self, ZwpLockedPointerV1,
};
use wayland_protocols::wp::pointer_constraints::zv1::server::zwp_pointer_constraints_v1::{
    self, Lifetime, ZwpPointerConstraintsV1,
};

use super::SessionState;
use crate::core::input::{
    InputRect, InputRegionOp, InputRegionRect, SurfaceInputRegion, MAX_POINTER_COORD,
};
use crate::core::{ConnectionId, SurfaceKey};

pub(super) const POINTER_CONSTRAINTS_VERSION: u32 = 1;
const MAX_POINTER_CONSTRAINTS: usize = 32;
const MAX_POINTER_CONSTRAINTS_PER_CONNECTION: usize = 8;

#[derive(Default)]
pub(crate) struct PointerConstraintsState {
    records: Vec<ConstraintRecord>,
    /// Raw absolute input position tracked while a constraint is active.
    raw: Option<(i32, i32)>,
}

impl PointerConstraintsState {
    pub(super) fn count(&self) -> usize {
        self.records.len()
    }

    pub(super) fn active_count(&self) -> usize {
        self.records.iter().filter(|record| record.active).count()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ConstraintKind {
    Lock,
    Confine,
}

#[derive(Clone)]
enum ConstraintResource {
    Locked(ZwpLockedPointerV1),
    Confined(ZwpConfinedPointerV1),
}

impl ConstraintResource {
    fn id(&self) -> ObjectId {
        match self {
            Self::Locked(resource) => resource.id(),
            Self::Confined(resource) => resource.id(),
        }
    }

    fn is_alive(&self) -> bool {
        match self {
            Self::Locked(resource) => resource.is_alive(),
            Self::Confined(resource) => resource.is_alive(),
        }
    }
}

struct ConstraintRecord {
    resource: ConstraintResource,
    connection: ConnectionId,
    pointer_id: ObjectId,
    surface: SurfaceKey,
    kind: ConstraintKind,
    persistent: bool,
    /// Applied explicit region; `None` uses the surface's committed input region.
    region: Option<SurfaceInputRegion>,
    /// Double-buffered `set_region` change applied on the next surface commit.
    pending_region: Option<Option<SurfaceInputRegion>>,
    /// Double-buffered cursor hint applied on commit (stored, never warped).
    hint: Option<(i32, i32)>,
    pending_hint: Option<(i32, i32)>,
    active: bool,
    defunct: bool,
}

pub struct PointerConstraintsManagerData {
    connection: ConnectionId,
}

pub struct PointerConstraintData {
    connection: ConnectionId,
}

debug_data!(
    PointerConstraintsManagerData => "PointerConstraintsManagerData",
    PointerConstraintData => "PointerConstraintData",
);

pub(super) fn create_global(dh: &DisplayHandle) {
    let _ = dh.create_global::<SessionState, ZwpPointerConstraintsV1, ()>(
        POINTER_CONSTRAINTS_VERSION,
        (),
    );
}

connection_global_dispatch!(ZwpPointerConstraintsV1, PointerConstraintsManagerData);

impl Dispatch<ZwpPointerConstraintsV1, PointerConstraintsManagerData, SessionState>
    for SessionState
{
    fn request(
        state: &mut SessionState,
        client: &Client,
        manager: &ZwpPointerConstraintsV1,
        request: zwp_pointer_constraints_v1::Request,
        data: &PointerConstraintsManagerData,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            zwp_pointer_constraints_v1::Request::Destroy => {}
            zwp_pointer_constraints_v1::Request::LockPointer {
                id,
                surface,
                pointer,
                region,
                lifetime,
            } => {
                let resource = data_init.init(
                    id,
                    PointerConstraintData {
                        connection: data.connection,
                    },
                );
                state.register_pointer_constraint(
                    client,
                    manager,
                    &surface,
                    &pointer,
                    region.as_ref(),
                    lifetime,
                    data.connection,
                    ConstraintKind::Lock,
                    ConstraintResource::Locked(resource),
                );
            }
            zwp_pointer_constraints_v1::Request::ConfinePointer {
                id,
                surface,
                pointer,
                region,
                lifetime,
            } => {
                let resource = data_init.init(
                    id,
                    PointerConstraintData {
                        connection: data.connection,
                    },
                );
                state.register_pointer_constraint(
                    client,
                    manager,
                    &surface,
                    &pointer,
                    region.as_ref(),
                    lifetime,
                    data.connection,
                    ConstraintKind::Confine,
                    ConstraintResource::Confined(resource),
                );
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwpLockedPointerV1, PointerConstraintData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        client: &Client,
        locked: &ZwpLockedPointerV1,
        request: zwp_locked_pointer_v1::Request,
        data: &PointerConstraintData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            zwp_locked_pointer_v1::Request::Destroy => {
                state.pointer_constraint_removed(&locked.id(), data.connection);
            }
            zwp_locked_pointer_v1::Request::SetCursorPositionHint {
                surface_x,
                surface_y,
            } => {
                state.pointer_constraint_set_hint(
                    &locked.id(),
                    data.connection,
                    surface_x,
                    surface_y,
                );
            }
            zwp_locked_pointer_v1::Request::SetRegion { region } => {
                state.pointer_constraint_set_region(
                    &locked.id(),
                    data.connection,
                    region.as_ref(),
                    client,
                );
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: ClientId,
        resource: &ZwpLockedPointerV1,
        data: &PointerConstraintData,
    ) {
        state.pointer_constraint_removed(&resource.id(), data.connection);
    }
}

impl Dispatch<ZwpConfinedPointerV1, PointerConstraintData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        client: &Client,
        confined: &ZwpConfinedPointerV1,
        request: zwp_confined_pointer_v1::Request,
        data: &PointerConstraintData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            zwp_confined_pointer_v1::Request::Destroy => {
                state.pointer_constraint_removed(&confined.id(), data.connection);
            }
            zwp_confined_pointer_v1::Request::SetRegion { region } => {
                state.pointer_constraint_set_region(
                    &confined.id(),
                    data.connection,
                    region.as_ref(),
                    client,
                );
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: ClientId,
        resource: &ZwpConfinedPointerV1,
        data: &PointerConstraintData,
    ) {
        state.pointer_constraint_removed(&resource.id(), data.connection);
    }
}

fn constraint_region_from_wl(region: &WlRegion, client: &Client) -> Option<SurfaceInputRegion> {
    if !region.is_alive()
        || !region
            .client()
            .is_some_and(|owner| owner.id() == client.id())
    {
        return None;
    }
    let attributes = get_region_attributes(region);
    let region =
        SurfaceInputRegion::from_rects(attributes.rects.into_iter().filter_map(|(kind, rect)| {
            let op = match kind {
                RectangleKind::Add => InputRegionOp::Add,
                RectangleKind::Subtract => InputRegionOp::Subtract,
            };
            InputRegionRect::new(op, rect.loc.x, rect.loc.y, rect.size.w, rect.size.h)
        }));
    (!region.is_overflow()).then_some(region)
}

fn send_constraint_event(resource: &ConstraintResource, kind: ConstraintKind, active: bool) {
    if !resource.is_alive() {
        return;
    }
    match (resource, kind, active) {
        (ConstraintResource::Locked(resource), ConstraintKind::Lock, true) => resource.locked(),
        (ConstraintResource::Locked(resource), ConstraintKind::Lock, false) => resource.unlocked(),
        (ConstraintResource::Confined(resource), ConstraintKind::Confine, true) => {
            resource.confined()
        }
        (ConstraintResource::Confined(resource), ConstraintKind::Confine, false) => {
            resource.unconfined()
        }
        _ => {}
    }
}

fn clamp_local_to_region(
    rect: InputRect,
    explicit: &Option<SurfaceInputRegion>,
    surface_region: &Option<SurfaceInputRegion>,
    requested: (i32, i32),
    fallback: (i32, i32),
) -> (i32, i32) {
    let x0 = i64::from(rect.origin_x);
    let y0 = i64::from(rect.origin_y);
    let x1 = x0 + i64::from(rect.width);
    let y1 = y0 + i64::from(rect.height);
    let allowed = |lx: i64, ly: i64| -> bool {
        if lx < x0 || lx >= x1 || ly < y0 || ly >= y1 {
            return false;
        }
        let lx = lx.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        let ly = ly.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        let surface_ok = surface_region
            .as_ref()
            .is_none_or(|region| region.contains_local(lx, ly));
        let explicit_ok = explicit
            .as_ref()
            .is_none_or(|region| region.contains_local(lx, ly));
        surface_ok && explicit_ok
    };
    let rx = i64::from(requested.0);
    let ry = i64::from(requested.1);
    if allowed(rx, ry) {
        return requested;
    }
    let mut best: Option<(i64, i64, i128)> = None;
    let consider_rect =
        |ax: i64, ay: i64, aw: i64, ah: i64, best: &mut Option<(i64, i64, i128)>| {
            let rx0 = ax.max(x0);
            let ry0 = ay.max(y0);
            let rx1 = (ax + aw).min(x1);
            let ry1 = (ay + ah).min(y1);
            if rx1 <= rx0 || ry1 <= ry0 {
                return;
            }
            let cx = rx.clamp(rx0, rx1 - 1);
            let cy = ry.clamp(ry0, ry1 - 1);
            if !allowed(cx, cy) {
                return;
            }
            let dx = cx - rx;
            let dy = cy - ry;
            let distance = i128::from(dx) * i128::from(dx) + i128::from(dy) * i128::from(dy);
            if best.is_none_or(|(_, _, best_distance)| distance < best_distance) {
                *best = Some((cx, cy, distance));
            }
        };
    let add_rects = |region: &SurfaceInputRegion| -> Vec<InputRegionRect> {
        region
            .rects()
            .iter()
            .filter(|rect| matches!(rect.op, InputRegionOp::Add))
            .copied()
            .collect()
    };
    match (explicit, surface_region) {
        (Some(explicit), Some(surface)) => {
            for a in add_rects(explicit) {
                for b in add_rects(surface) {
                    let ax = i64::from(a.x).max(i64::from(b.x));
                    let ay = i64::from(a.y).max(i64::from(b.y));
                    let aw = (i64::from(a.x) + i64::from(a.width))
                        .min(i64::from(b.x) + i64::from(b.width))
                        - ax;
                    let ah = (i64::from(a.y) + i64::from(a.height))
                        .min(i64::from(b.y) + i64::from(b.height))
                        - ay;
                    consider_rect(ax, ay, aw, ah, &mut best);
                }
            }
        }
        (Some(explicit), None) => {
            for a in add_rects(explicit) {
                consider_rect(
                    i64::from(a.x),
                    i64::from(a.y),
                    i64::from(a.width),
                    i64::from(a.height),
                    &mut best,
                );
            }
        }
        (None, Some(surface)) => {
            for a in add_rects(surface) {
                consider_rect(
                    i64::from(a.x),
                    i64::from(a.y),
                    i64::from(a.width),
                    i64::from(a.height),
                    &mut best,
                );
            }
        }
        (None, None) => consider_rect(x0, y0, x1 - x0, y1 - y0, &mut best),
    }
    let clamp_i32 = |value: i64| value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    if let Some((cx, cy, _)) = best {
        return (clamp_i32(cx), clamp_i32(cy));
    }
    if allowed(i64::from(fallback.0), i64::from(fallback.1)) {
        return fallback;
    }
    requested
}

impl SessionState {
    #[allow(clippy::too_many_arguments)]
    fn register_pointer_constraint(
        &mut self,
        client: &Client,
        manager: &ZwpPointerConstraintsV1,
        surface: &WlSurface,
        pointer: &WlPointer,
        region: Option<&WlRegion>,
        lifetime: WEnum<Lifetime>,
        connection: ConnectionId,
        kind: ConstraintKind,
        resource: ConstraintResource,
    ) {
        if !resource.is_alive() || !pointer.is_alive() {
            return;
        }
        if !pointer
            .client()
            .is_some_and(|owner| owner.id() == client.id())
        {
            return;
        }
        if !self.pointers.iter().any(|record| {
            record.id == pointer.id()
                && record.connection == connection
                && record.pointer.is_alive()
        }) {
            return;
        }
        let Some(surface_key) = self.client_surface_key(surface, client, connection) else {
            return;
        };
        let persistent = match lifetime {
            WEnum::Value(Lifetime::Oneshot) => false,
            WEnum::Value(Lifetime::Persistent) => true,
            _ => return,
        };
        let explicit_region = match region {
            Some(region) => match constraint_region_from_wl(region, client) {
                Some(region) => Some(region),
                None => return,
            },
            None => None,
        };
        self.sync_pointer_constraints();
        if self.pointer_constraints.records.iter().any(|record| {
            record.surface == surface_key && !record.defunct && record.resource.is_alive()
        }) {
            manager.post_error(
                zwp_pointer_constraints_v1::Error::AlreadyConstrained,
                "pointer constraint already requested on this surface",
            );
            return;
        }
        let total = self.pointer_constraints.records.len();
        let per_connection = self
            .pointer_constraints
            .records
            .iter()
            .filter(|record| record.connection == connection)
            .count();
        if total >= MAX_POINTER_CONSTRAINTS
            || per_connection >= MAX_POINTER_CONSTRAINTS_PER_CONNECTION
        {
            return;
        }
        self.pointer_constraints.records.push(ConstraintRecord {
            resource,
            connection,
            pointer_id: pointer.id(),
            surface: surface_key,
            kind,
            persistent,
            region: explicit_region,
            pending_region: None,
            hint: None,
            pending_hint: None,
            active: false,
            defunct: false,
        });
        self.sync_pointer_constraints();
    }

    fn pointer_constraint_removed(&mut self, constraint_id: &ObjectId, connection: ConnectionId) {
        let Some(index) = self.pointer_constraints.records.iter().position(|record| {
            record.connection == connection && record.resource.id() == *constraint_id
        }) else {
            return;
        };
        let record = self.pointer_constraints.records.remove(index);
        if record.active {
            self.pointer_constraints.raw = None;
            self.sync_pointer_constraints();
        }
    }

    fn pointer_constraint_set_region(
        &mut self,
        constraint_id: &ObjectId,
        connection: ConnectionId,
        region: Option<&WlRegion>,
        client: &Client,
    ) {
        let Some(record) = self.pointer_constraints.records.iter_mut().find(|record| {
            record.connection == connection && record.resource.id() == *constraint_id
        }) else {
            return;
        };
        record.pending_region = Some(match region {
            Some(region) => Some(
                constraint_region_from_wl(region, client).unwrap_or_else(SurfaceInputRegion::empty),
            ),
            None => None,
        });
    }

    fn pointer_constraint_set_hint(
        &mut self,
        constraint_id: &ObjectId,
        connection: ConnectionId,
        surface_x: f64,
        surface_y: f64,
    ) {
        let bound = f64::from(MAX_POINTER_COORD);
        if !surface_x.is_finite()
            || !surface_y.is_finite()
            || surface_x.abs() > bound
            || surface_y.abs() > bound
        {
            return;
        }
        let hint = (surface_x as i32, surface_y as i32);
        if let Some(record) = self.pointer_constraints.records.iter_mut().find(|record| {
            record.connection == connection && record.resource.id() == *constraint_id
        }) {
            record.pending_hint = Some(hint);
        }
    }

    pub(super) fn apply_pointer_constraint_commit(&mut self, key: SurfaceKey) {
        if self.pointer_constraints.records.is_empty() {
            return;
        }
        let mut region_changed = false;
        for record in &mut self.pointer_constraints.records {
            if record.surface != key {
                continue;
            }
            if let Some(region) = record.pending_region.take() {
                record.region = region;
                region_changed = true;
            }
            if let Some(hint) = record.pending_hint.take() {
                record.hint = Some(hint);
            }
        }
        if region_changed {
            self.sync_pointer_constraints();
        }
    }

    pub(super) fn forget_pointer_constraints_surface(&mut self, key: SurfaceKey) {
        if self.pointer_constraints.records.is_empty() {
            return;
        }
        let mut index = 0;
        let mut changed = false;
        while index < self.pointer_constraints.records.len() {
            if self.pointer_constraints.records[index].surface != key {
                index += 1;
                continue;
            }
            let record = self.pointer_constraints.records.remove(index);
            if record.active {
                send_constraint_event(&record.resource, record.kind, false);
                self.pointer_constraints.raw = None;
            }
            changed = true;
        }
        if changed {
            self.sync_pointer_constraints();
        }
    }

    pub(super) fn forget_pointer_constraints_connection(&mut self, connection: ConnectionId) {
        if self.pointer_constraints.records.is_empty() {
            return;
        }
        self.pointer_constraints
            .records
            .retain(|record| record.connection != connection);
        self.pointer_constraints.raw = None;
        self.sync_pointer_constraints();
    }

    fn constraint_contains(&self, record: &ConstraintRecord, position: (i32, i32)) -> bool {
        let Some(rect) = self.input.surface_rect(record.surface) else {
            return false;
        };
        if !rect.contains(position.0, position.1) {
            return false;
        }
        let (local_x, local_y) = rect.to_surface_local(position.0, position.1);
        if let Some(surface_region) = self.committed_input_region(record.surface) {
            if !surface_region.contains_local(local_x, local_y) {
                return false;
            }
        }
        if let Some(region) = &record.region {
            if !region.contains_local(local_x, local_y) {
                return false;
            }
        }
        true
    }

    /// Reconcile constraint activation with focus, lock state, pointer liveness
    /// and regions; emits at most one activation/deactivation per transition.
    pub(super) fn sync_pointer_constraints(&mut self) {
        if self.pointer_constraints.records.is_empty() {
            self.pointer_constraints.raw = None;
            return;
        }
        let locked = self.input_or_session_locked();
        let focus = if locked {
            None
        } else {
            self.input.pointer_focus()
        };
        let pointer_pos = self.input.pointer_position();
        for index in 0..self.pointer_constraints.records.len() {
            let resource = self.pointer_constraints.records[index].resource.clone();
            let kind = self.pointer_constraints.records[index].kind;
            let resource_alive = resource.is_alive();
            let pointer_alive = {
                let record = &self.pointer_constraints.records[index];
                self.pointers.iter().any(|pointer| {
                    pointer.id == record.pointer_id
                        && pointer.connection == record.connection
                        && pointer.pointer.is_alive()
                })
            };
            let should_active = {
                let record = &self.pointer_constraints.records[index];
                resource_alive
                    && pointer_alive
                    && !record.defunct
                    && focus == Some(record.surface)
                    && self.constraint_contains(record, pointer_pos)
            };
            let active = self.pointer_constraints.records[index].active;
            let persistent = self.pointer_constraints.records[index].persistent;
            if !resource_alive || !pointer_alive {
                self.pointer_constraints.records[index].defunct = true;
            }
            if should_active == active {
                continue;
            }
            if should_active {
                self.pointer_constraints.records[index].active = true;
                self.pointer_constraints.records[index].defunct = false;
                if self.pointer_constraints.raw.is_none() {
                    self.pointer_constraints.raw = Some(pointer_pos);
                }
                send_constraint_event(&resource, kind, true);
            } else {
                self.pointer_constraints.records[index].active = false;
                if !persistent || !pointer_alive || !resource_alive {
                    self.pointer_constraints.records[index].defunct = true;
                }
                self.pointer_constraints.raw = None;
                send_constraint_event(&resource, kind, false);
            }
        }
        let any_active = self
            .pointer_constraints
            .records
            .iter()
            .any(|record| record.active);
        if !any_active {
            self.pointer_constraints.raw = None;
        } else if self.pointer_constraints.raw.is_none() {
            self.pointer_constraints.raw = Some(pointer_pos);
        }
    }

    pub(super) fn pointer_lock_active(&self) -> bool {
        self.pointer_constraints.records.iter().any(|record| {
            record.active && record.kind == ConstraintKind::Lock && record.resource.is_alive()
        })
    }

    /// Active confine target surface and explicit region, cloned for clamping.
    pub(super) fn active_pointer_confine(
        &self,
    ) -> Option<(SurfaceKey, Option<SurfaceInputRegion>)> {
        self.pointer_constraints
            .records
            .iter()
            .find(|record| {
                record.active
                    && record.kind == ConstraintKind::Confine
                    && record.resource.is_alive()
            })
            .map(|record| (record.surface, record.region.clone()))
    }

    pub(super) fn clamp_confined_pointer(
        &self,
        surface: SurfaceKey,
        explicit: &Option<SurfaceInputRegion>,
        x: i32,
        y: i32,
    ) -> (i32, i32) {
        let Some(rect) = self.input.surface_rect(surface) else {
            return (x, y);
        };
        let surface_region = self.committed_input_region(surface);
        let current = self.input.pointer_position();
        let requested = rect.to_surface_local(x, y);
        let fallback = rect.to_surface_local(current.0, current.1);
        let (local_x, local_y) =
            clamp_local_to_region(rect, explicit, &surface_region, requested, fallback);
        rect.to_output(local_x, local_y)
    }

    pub(super) fn pointer_constraint_raw(&self) -> Option<(i32, i32)> {
        self.pointer_constraints.raw
    }

    pub(super) fn set_pointer_constraint_raw(&mut self, raw: Option<(i32, i32)>) {
        self.pointer_constraints.raw = raw;
    }
}
