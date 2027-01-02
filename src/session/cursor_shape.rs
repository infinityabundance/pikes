//! Bounded authority support for `wp_cursor_shape_manager_v1` (v2, staging
//! cursor-shape protocol).
//!
//! The manager global is advertised at version 2. `get_pointer` creates a
//! `wp_cursor_shape_device_v1` bound to a live `wl_pointer` object owned by the
//! requesting connection and tracked by the authority in
//! `SessionState.pointers`. A dead, foreign or untracked pointer leaves the new
//! device inert without a protocol error (the protocol defines no error for an
//! invalid pointer association). `get_tablet_tool_v2` always creates an inert
//! device because Pikes advertises no tablet protocol and tracks no tablet
//! tools.
//!
//! `set_shape` validates the shape enum first: shapes 1..=36 are valid (values
//! 35 `dnd_ask` and 36 `all_resize` are v2 shapes), while 0 and values >= 37
//! post the protocol-defined `invalid_shape` (code 1) error on the
//! `wp_cursor_shape_device_v1` resource. This matches the pinned Hyprland
//! 0.57.2 `src/protocols/CursorShape.cpp` reference, which posts
//! `invalid_shape` for shape 0 or >= 37. For a valid shape, the device's
//! associated live pointer record (matching connection and pointer id) and its
//! latest `wl_pointer.enter` serial must match (`enter_serial != 0 &&
//! enter_serial == serial`, the same gate as `wl_pointer.set_cursor`);
//! stale/unsolicited serials and devices whose pointer is no longer tracked are
//! ignored silently per protocol.
//!
//! Bounds: at most `MAX_CURSOR_SHAPE_DEVICES` (32) tracked devices per session
//! and `MAX_CURSOR_SHAPE_DEVICES_PER_CONNECTION` (8) per connection. A request
//! beyond capacity leaves the new device inert instead of accumulating state.
//! Manager `destroy` is a no-op: existing devices remain valid. Device
//! `destroy`, resource destruction and client disconnect remove tracking.
//!
//! Honest limitation: Pikes does not render a cursor image on the headless
//! software output. This module implements protocol negotiation, shape
//! validation, pointer/serial gating and bounded device lifetime only; it
//! deliberately does not fake a visual effect. Cursor image rendering remains
//! unimplemented, matching the existing `wl_pointer.set_cursor` handling
//! documented in `docs/contracts.md`.

use crate::RetainCompact;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_pointer::WlPointer;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
};
use wayland_protocols::wp::cursor_shape::v1::server::wp_cursor_shape_device_v1::{
    self, WpCursorShapeDeviceV1,
};
use wayland_protocols::wp::cursor_shape::v1::server::wp_cursor_shape_manager_v1::{
    self, WpCursorShapeManagerV1,
};

use super::{connection_capacity_allowed, resource_alive_for_client, SessionState};
use crate::core::ConnectionId;

pub(super) const CURSOR_SHAPE_MANAGER_VERSION: u32 = 2;
const MAX_CURSOR_SHAPE_DEVICES: usize = 32;
const MAX_CURSOR_SHAPE_DEVICES_PER_CONNECTION: usize = 8;

#[derive(Default)]
pub(crate) struct CursorShapeState {
    pub(super) devices: Vec<CursorShapeDeviceRecord>,
}

pub(super) struct CursorShapeDeviceRecord {
    id: ObjectId,
    connection: ConnectionId,
    pointer_id: ObjectId,
}

connection_owned!(CursorShapeDeviceRecord);

authority_global!(WpCursorShapeManagerV1, CURSOR_SHAPE_MANAGER_VERSION);
connection_global_dispatch!(WpCursorShapeManagerV1);

dispatch_request!(
    WpCursorShapeManagerV1,
    wp_cursor_shape_manager_v1::Request,
    super::ConnectionData,
    |state, client, _manager, request, data, _dh, data_init| {
        match request {
            wp_cursor_shape_manager_v1::Request::GetPointer {
                cursor_shape_device,
                pointer,
            } => {
                let device = init_connection_data!(data_init, cursor_shape_device, data.connection);
                state.cursor_shape_get_pointer(device, &pointer, client, data.connection);
            }
            wp_cursor_shape_manager_v1::Request::GetTabletToolV2 {
                cursor_shape_device,
                ..
            } => {
                // Pikes advertises no tablet protocol, so no tablet tool object
                // can exist; initialize the device inert per protocol.
                let _device =
                    init_connection_data!(data_init, cursor_shape_device, data.connection);
            }
            wp_cursor_shape_manager_v1::Request::Destroy => {}
            _ => {}
        }
    }
);

dispatch_request_destroyed!(
    WpCursorShapeDeviceV1,
    wp_cursor_shape_device_v1::Request,
    super::ConnectionData,
    |state, _client, device, request, data, _dh, _data_init| {
        match request {
            wp_cursor_shape_device_v1::Request::SetShape { serial, shape } => {
                let valid = matches!(shape, WEnum::Value(value)
                    if (1..=36).contains(&u32::from(value)));
                if !valid {
                    if device.is_alive() {
                        device.post_error(
                            wp_cursor_shape_device_v1::Error::InvalidShape,
                            "invalid cursor shape",
                        );
                    }
                    return;
                }
                let Some(pointer_id) = state
                    .cursor_shape
                    .devices
                    .iter()
                    .find(|record| record.connection == data.connection && record.id == device.id())
                    .map(|record| record.pointer_id.clone())
                else {
                    return;
                };
                if !state.pointers.iter().any(|record| {
                    record.connection == data.connection
                        && record.id == pointer_id
                        && record.enter_serial != 0
                        && record.enter_serial == serial
                }) {
                    return;
                }
                // Accepted: shape validation and the enter-serial gate are
                // complete. Pikes does not render a cursor image (same honest
                // limitation as wl_pointer.set_cursor); no state changes.
            }
            wp_cursor_shape_device_v1::Request::Destroy => {
                state.cursor_shape_removed(&device.id(), data.connection);
            }
            _ => {}
        }
    },
    |state, _client_id, device, data| {
        state.cursor_shape_removed(&device.id(), data.connection);
    }
);

impl SessionState {
    fn cursor_shape_get_pointer(
        &mut self,
        device: WpCursorShapeDeviceV1,
        pointer: &WlPointer,
        client: &Client,
        connection: ConnectionId,
    ) {
        if !device.is_alive()
            || !resource_alive_for_client(pointer, client)
            || !self
                .pointers
                .iter()
                .any(|record| record.id == pointer.id() && record.connection == connection)
            || !connection_capacity_allowed(
                self.cursor_shape.devices.iter(),
                connection,
                MAX_CURSOR_SHAPE_DEVICES,
                MAX_CURSOR_SHAPE_DEVICES_PER_CONNECTION,
            )
        {
            return;
        }
        self.cursor_shape.devices.push(CursorShapeDeviceRecord {
            id: device.id(),
            connection,
            pointer_id: pointer.id(),
        });
    }

    fn cursor_shape_removed(&mut self, device_id: &ObjectId, connection: ConnectionId) {
        self.cursor_shape
            .devices
            .retain_compact(|record| !(record.connection == connection && record.id == *device_id));
    }
}
