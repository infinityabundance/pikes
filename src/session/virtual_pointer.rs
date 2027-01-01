//! Bounded authority support for `zwlr_virtual_pointer_manager_v1` (v1..=v2).
//!
//! The manager global is advertised at version 2 alongside the other authority
//! globals. `create_virtual_pointer` (v1, or v2) and
//! `create_virtual_pointer_with_output` (v2) create `zwlr_virtual_pointer_v1`
//! objects whose requests are applied immediately through the existing
//! authority synthetic pointer pipeline (`synthetic_pointer_move`,
//! `synthetic_pointer_button`, `synthetic_pointer_axis`): full WM pointer
//! interaction, pointer constraints, relative-pointer emission and pointer
//! focus come from that one implementation; no parallel input model or event
//! buffer exists.
//!
//! Semantics and honest limitations:
//! - `motion` adds the fixed-point delta (converted to integer pixels by
//!   truncation toward zero, matching `wl_fixed_to_int`) to the current
//!   authority pointer position and clamps the result into the valid output
//!   position range `[0, min(output_dimension - 1, MAX_POINTER_COORD)]`, so a
//!   hostile client can never request an invalid coordinate.
//! - `motion_absolute` maps `x`/`y` by `floor(value * dimension / extent)`
//!   (exact integer arithmetic) and clamps into the same valid output range;
//!   `x_extent == 0` or `y_extent == 0` is ignored without division.
//! - `button` accepts `wl_pointer.button_state` released (0) or pressed (1);
//!   any other value is ignored. Press/release, implicit grabs, click focus and
//!   popup dismissal are exactly the existing synthetic button path.
//! - `axis` accepts only `wl_pointer.axis` vertical (0) or horizontal (1);
//!   any other value raises the protocol-defined `invalid_axis` (error 0) on
//!   the virtual pointer resource. The fixed value is converted to `f64` and
//!   applied through the existing synthetic axis path (its bounded validation
//!   errors are ignored and never panic).
//! - `axis_source` accepts only source values 0..=3; any other value raises
//!   `invalid_axis_source` (error 1). Pikes' `wl_pointer` path emits only
//!   `axis` + `frame`, so no `axis_source`, `axis_stop` or `axis_discrete`
//!   `wl_pointer` events are fabricated: `axis_source`, `axis_stop` and
//!   `axis_discrete` validate their enum arguments and otherwise accept the
//!   request as a no-op. `frame` is accepted and applies nothing because each
//!   request is applied immediately instead of being batched (the existing
//!   synthetic path emits its own `wl_pointer.frame` per applied event).
//! - Seat/output validation: `None` is valid. A live `wl_seat` bound on the
//!   requesting connection is valid; a dead, foreign or unbound seat leaves
//!   the new pointer inert. A v2 `wl_output` must be a live output bound by
//!   the requesting connection (same rule as screencopy); Pikes has a single
//!   output so an output-bound pointer maps absolute coordinates into that same
//!   output space. Dead, foreign or unbound outputs leave the object inert.
//!   The protocol defines no seat/output mismatch error code, so none is
//!   posted.
//! - Bounds: at most `MAX_VIRTUAL_POINTERS` (32) live virtual pointers per
//!   session and 8 per connection. A creation beyond capacity leaves the new
//!   object inert (its `destroy` still works) without accumulating state.
//! - Lock fail-closed: while the session is locked/locking/lost or input is
//!   locked, motion, absolute motion, button and axis requests are ignored
//!   with no pointer state change, no synthetic delivery to lock surfaces or
//!   clients and no WM command. Creation still succeeds (the pointer is inert
//!   while locked). Protocol enum validation for axis/axis_source still
//!   rejects invalid values.
//! - `destroy` removes tracking for that pointer; client disconnect removes
//!   all of the connection's virtual pointers; manager `destroy` is a valid
//!   no-op and existing pointers stay usable. Virtual pointer state is
//!   authority-owned and survives presentation-worker replacement.

use smithay::reexports::wayland_protocols_wlr::virtual_pointer::v1::server::zwlr_virtual_pointer_manager_v1::{
    self, ZwlrVirtualPointerManagerV1,
};
use smithay::reexports::wayland_protocols_wlr::virtual_pointer::v1::server::zwlr_virtual_pointer_v1::{
    self, ZwlrVirtualPointerV1,
};
use smithay::reexports::wayland_server::backend::{ClientId, ObjectId};
use smithay::reexports::wayland_server::protocol::{wl_output, wl_pointer, wl_seat};
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
};

use super::{connection_capacity_allowed, retain_other_connections, SessionState};
use crate::core::input::{AXIS_HORIZONTAL, AXIS_VERTICAL, MAX_POINTER_COORD};
use crate::core::ConnectionId;

pub(super) const VIRTUAL_POINTER_MANAGER_VERSION: u32 = 2;
const MAX_VIRTUAL_POINTERS: usize = 32;
const MAX_VIRTUAL_POINTERS_PER_CONNECTION: usize = 8;

#[derive(Default)]
pub(crate) struct VirtualPointerState {
    pointers: Vec<VirtualPointerRecord>,
}

struct VirtualPointerRecord {
    resource: ZwlrVirtualPointerV1,
    connection: ConnectionId,
}

connection_owned!(VirtualPointerRecord);

pub struct VirtualPointerManagerData {
    connection: ConnectionId,
}

pub struct VirtualPointerData {
    connection: ConnectionId,
}

debug_data!(
    VirtualPointerManagerData => "VirtualPointerManagerData",
    VirtualPointerData => "VirtualPointerData",
);

authority_global!(ZwlrVirtualPointerManagerV1, VIRTUAL_POINTER_MANAGER_VERSION);

connection_global_dispatch!(ZwlrVirtualPointerManagerV1, VirtualPointerManagerData);

fn pointer_max_coordinate(dimension: u32) -> i32 {
    dimension.saturating_sub(1).min(MAX_POINTER_COORD as u32) as i32
}

fn pointer_axis_index(axis: WEnum<wl_pointer::Axis>) -> Option<u32> {
    match axis {
        WEnum::Value(wl_pointer::Axis::VerticalScroll) => Some(AXIS_VERTICAL),
        WEnum::Value(wl_pointer::Axis::HorizontalScroll) => Some(AXIS_HORIZONTAL),
        _ => None,
    }
}

fn pointer_axis_source_valid(source: WEnum<wl_pointer::AxisSource>) -> bool {
    matches!(
        source,
        WEnum::Value(
            wl_pointer::AxisSource::Wheel
                | wl_pointer::AxisSource::Finger
                | wl_pointer::AxisSource::Continuous
                | wl_pointer::AxisSource::WheelTilt
        )
    )
}

fn pointer_absolute_coordinate(value: u32, extent: u32, dimension: u32) -> Option<i32> {
    if extent == 0 {
        return None;
    }
    let scaled = u64::from(value).saturating_mul(u64::from(dimension)) / u64::from(extent);
    Some(scaled.min(pointer_max_coordinate(dimension) as u64) as i32)
}

impl Dispatch<ZwlrVirtualPointerManagerV1, VirtualPointerManagerData, SessionState>
    for SessionState
{
    fn request(
        state: &mut SessionState,
        client: &Client,
        _manager: &ZwlrVirtualPointerManagerV1,
        request: zwlr_virtual_pointer_manager_v1::Request,
        data: &VirtualPointerManagerData,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            zwlr_virtual_pointer_manager_v1::Request::Destroy => {}
            zwlr_virtual_pointer_manager_v1::Request::CreateVirtualPointer { seat, id } => {
                state.virtual_pointer_create(
                    client,
                    data.connection,
                    seat.as_ref(),
                    None,
                    id,
                    data_init,
                );
            }
            zwlr_virtual_pointer_manager_v1::Request::CreateVirtualPointerWithOutput {
                seat,
                output,
                id,
            } => {
                state.virtual_pointer_create(
                    client,
                    data.connection,
                    seat.as_ref(),
                    output.as_ref(),
                    id,
                    data_init,
                );
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwlrVirtualPointerV1, VirtualPointerData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        pointer: &ZwlrVirtualPointerV1,
        request: zwlr_virtual_pointer_v1::Request,
        data: &VirtualPointerData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        let live = state.virtual_pointer_live(&pointer.id(), data.connection);
        match request {
            zwlr_virtual_pointer_v1::Request::Destroy => {
                state.virtual_pointer_removed(&pointer.id(), data.connection);
            }
            zwlr_virtual_pointer_v1::Request::Motion { dx, dy, .. } if live => {
                state.virtual_pointer_motion(dx, dy);
            }
            zwlr_virtual_pointer_v1::Request::MotionAbsolute {
                x,
                y,
                x_extent,
                y_extent,
                ..
            } if live => state.virtual_pointer_motion_absolute(x, y, x_extent, y_extent),
            zwlr_virtual_pointer_v1::Request::Button {
                button,
                state: button_state,
                ..
            } if live => state.virtual_pointer_button(button, button_state),
            zwlr_virtual_pointer_v1::Request::Axis { axis, value, .. } if live => {
                state.virtual_pointer_axis(pointer, axis, value);
            }
            zwlr_virtual_pointer_v1::Request::Frame => {}
            zwlr_virtual_pointer_v1::Request::AxisSource { axis_source }
                if live && !pointer_axis_source_valid(axis_source) && pointer.is_alive() =>
            {
                pointer.post_error(
                    zwlr_virtual_pointer_v1::Error::InvalidAxisSource,
                    "invalid axis source",
                );
            }
            zwlr_virtual_pointer_v1::Request::AxisStop { axis, .. }
            | zwlr_virtual_pointer_v1::Request::AxisDiscrete { axis, .. }
                if live && pointer_axis_index(axis).is_none() && pointer.is_alive() =>
            {
                pointer.post_error(zwlr_virtual_pointer_v1::Error::InvalidAxis, "invalid axis");
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: ClientId,
        resource: &ZwlrVirtualPointerV1,
        data: &VirtualPointerData,
    ) {
        state.virtual_pointer_removed(&resource.id(), data.connection);
    }
}

impl SessionState {
    #[allow(clippy::too_many_arguments)]
    fn virtual_pointer_create(
        &mut self,
        client: &Client,
        connection: ConnectionId,
        seat: Option<&wl_seat::WlSeat>,
        output: Option<&wl_output::WlOutput>,
        id: New<ZwlrVirtualPointerV1>,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        let pointer = data_init.init(id, VirtualPointerData { connection });
        if !pointer.is_alive() {
            return;
        }
        if seat.is_some_and(|seat| !self.seat_valid_for_connection(seat, connection)) {
            return;
        }
        if output.is_some_and(|output| !self.output_valid(output, client)) {
            return;
        }
        if !connection_capacity_allowed(
            self.virtual_pointer.pointers.iter(),
            connection,
            MAX_VIRTUAL_POINTERS,
            MAX_VIRTUAL_POINTERS_PER_CONNECTION,
        ) {
            return;
        }
        self.virtual_pointer.pointers.push(VirtualPointerRecord {
            resource: pointer,
            connection,
        });
    }

    fn virtual_pointer_live(&self, pointer_id: &ObjectId, connection: ConnectionId) -> bool {
        self.virtual_pointer.pointers.iter().any(|record| {
            record.connection == connection
                && record.resource.id() == *pointer_id
                && record.resource.is_alive()
        })
    }

    fn virtual_pointer_removed(&mut self, pointer_id: &ObjectId, connection: ConnectionId) {
        self.virtual_pointer.pointers.retain(|record| {
            !(record.connection == connection && record.resource.id() == *pointer_id)
        });
    }

    pub(super) fn forget_virtual_pointer_connection(&mut self, connection: ConnectionId) {
        retain_other_connections(&mut self.virtual_pointer.pointers, connection);
    }

    fn virtual_pointer_motion(&mut self, dx: f64, dy: f64) {
        if self.input_or_session_locked() {
            return;
        }
        let (x, y) = self.input.pointer_position();
        let clamp = |current: i32, delta: f64, max: i32| {
            (i64::from(current) + i64::from(delta as i32)).clamp(0, i64::from(max)) as i32
        };
        let target_x = clamp(x, dx, pointer_max_coordinate(self.output_width()));
        let target_y = clamp(y, dy, pointer_max_coordinate(self.output_height()));
        let _ = self.synthetic_pointer_move(target_x, target_y);
    }

    fn virtual_pointer_motion_absolute(&mut self, x: u32, y: u32, x_extent: u32, y_extent: u32) {
        if self.input_or_session_locked() {
            return;
        }
        let Some(target_x) = pointer_absolute_coordinate(x, x_extent, self.output_width()) else {
            return;
        };
        let Some(target_y) = pointer_absolute_coordinate(y, y_extent, self.output_height()) else {
            return;
        };
        let _ = self.synthetic_pointer_move(target_x, target_y);
    }

    fn virtual_pointer_button(
        &mut self,
        button: u32,
        button_state: WEnum<wl_pointer::ButtonState>,
    ) {
        let pressed = match button_state {
            WEnum::Value(wl_pointer::ButtonState::Pressed) => true,
            WEnum::Value(wl_pointer::ButtonState::Released) => false,
            _ => return,
        };
        if self.input_or_session_locked() {
            return;
        }
        let _ = self.synthetic_pointer_button(button, pressed);
    }

    fn virtual_pointer_axis(
        &mut self,
        pointer: &ZwlrVirtualPointerV1,
        axis: WEnum<wl_pointer::Axis>,
        value: f64,
    ) {
        let Some(axis) = pointer_axis_index(axis) else {
            if pointer.is_alive() {
                pointer.post_error(zwlr_virtual_pointer_v1::Error::InvalidAxis, "invalid axis");
            }
            return;
        };
        if self.input_or_session_locked() {
            return;
        }
        let _ = self.synthetic_pointer_axis(axis, value);
    }
}
