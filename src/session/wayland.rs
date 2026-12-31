//! Wayland protocol handler wiring for the session authority.
//!
//! Smithay provides wl_compositor/wl_surface, wl_shm and wl_output semantics.
//! The minimal xdg-shell subset (xdg_wm_base v1, xdg_surface, xdg_toplevel)
//! is implemented directly with wayland-protocols. The M1 headless seat
//! (`wl_seat` v5 with keyboard and pointer only) is implemented directly with
//! wayland-server types; input focus, serials and event delivery are owned by
//! the session authority and survive presentation-worker replacement.

use std::os::fd::AsFd;
use std::time::{Duration, Instant};

use smithay::output::Output;
use smithay::reexports::wayland_protocols_wlr::layer_shell::v1::server::zwlr_layer_shell_v1::{
    self, ZwlrLayerShellV1,
};
use smithay::reexports::wayland_protocols_wlr::layer_shell::v1::server::zwlr_layer_surface_v1::{
    self, ZwlrLayerSurfaceV1,
};
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_output, wl_pointer, wl_region, wl_seat,
    wl_subcompositor, wl_subsurface, wl_surface, wl_touch,
};
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    get_parent, get_region_attributes, get_role, give_role, with_states, BufferAssignment,
    CompositorClientState, CompositorHandler, CompositorState, RegionUserData, SubsurfaceUserData,
    SurfaceAttributes, SurfaceUserData,
};
use smithay::wayland::output::OutputHandler;
use smithay::wayland::shm::{ShmHandler, ShmState};
use wayland_protocols::ext::session_lock::v1::server::ext_session_lock_manager_v1::ExtSessionLockManagerV1;
use wayland_protocols::ext::session_lock::v1::server::ext_session_lock_surface_v1::{
    self, ExtSessionLockSurfaceV1,
};
use wayland_protocols::ext::session_lock::v1::server::ext_session_lock_v1::{
    self, ExtSessionLockV1,
};
use wayland_protocols::xdg::decoration::zv1::server::zxdg_decoration_manager_v1::{
    self, ZxdgDecorationManagerV1,
};
use wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::{
    self, ZxdgToplevelDecorationV1,
};
use wayland_protocols::xdg::shell::server::xdg_popup::{self, XdgPopup};
use wayland_protocols::xdg::shell::server::xdg_positioner::{self, XdgPositioner};
use wayland_protocols::xdg::shell::server::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel;
use wayland_protocols::xdg::shell::server::xdg_wm_base::{self, XdgWmBase};

use super::{
    bounded_label, selection, DecorationRecord, LayerSurfaceRecord, LockRequestDecision,
    PikesClientData, SessionLockPhase, SessionState, XdgRoleKind, XdgSurfaceRecord,
    MAX_APP_ID_BYTES, MAX_TITLE_BYTES,
};
use crate::core::input::{
    InputDelta, InputResult, InputState, Modifiers, SerialProvenance, MAX_INPUT_REGION_RECTS,
};
use crate::core::journal::{JournalEvent, SeatEventKind};
use crate::core::layer::{
    Anchor, KeyboardInteractivity, LayerKind, LayerState, Margins, MAX_EXCLUSIVE_ZONE,
    MAX_LAYER_SURFACES, MAX_MARGIN, MAX_NAMESPACE_LEN,
};
use crate::core::surface::WindowGeometry;
use crate::core::surface::{
    valid_adjustment, valid_anchor, valid_gravity, Positioner, ADJUST_NONE, ANCHOR_NONE,
    GRAVITY_NONE,
};
use crate::core::wm::{match_keybinding, WmCommand};
use crate::core::{ConnectionId, Layer, SurfaceKey, MAX_SURFACE_DIM};

/// Advertised `wl_seat` version. Version 5 covers `wl_seat.name` (v2),
/// `wl_seat.release` (v5), `wl_keyboard.release` (v3), `wl_keyboard.repeat_info`
/// (v4), `wl_pointer.release` (v3) and `wl_pointer.frame` (v5). Touch is
/// deliberately not advertised; there is no `wl_touch` capability.
pub(super) const SEAT_VERSION: u32 = 5;

/// Advertised `zwlr_layer_shell_v1` version. Version 4 covers background /
/// bottom / top / overlay layers, `set_layer` (since 2), `destroy` (since 3)
/// and `on_demand` keyboard interactivity (since 4). Version 5
/// (`set_exclusive_edge`) is intentionally not advertised.
pub(super) const LAYER_SHELL_VERSION: u32 = 4;
/// Advertised `zxdg_decoration_manager_v1` version. Pikes negotiates
/// compositor-owned (server-side) decorations matching the pinned Hyprland
/// `XDGDecoration` policy (`SERVER_SIDE` for every toplevel); the compositor
/// draws only the existing border ring (no titlebar/toolkit).
pub(super) const DECORATION_VERSION: u32 = 1;
pub(super) const DECORATION_MODE_SERVER_SIDE: u32 = 2;

/// Synthetic single-seat identifier, not backed by a physical device.
const SEAT_NAME: &str = "pikes-seat0";
/// Pinned Omarchy `default/hypr/input.lua` stock values:
/// `repeat_rate = 40`, `repeat_delay = 250`. Application key repeat is
/// delivered to clients via `wl_keyboard.repeat_info`; the same constants
/// derive the authority scheduler for repeating compositor bindings.
pub(super) const SEAT_REPEAT_RATE: i32 = 40;
pub(super) const SEAT_REPEAT_DELAY: i32 = 250;
/// Bound on tracked keyboard/pointer protocol objects per client connection.
const MAX_SEAT_OBJECTS_PER_CONNECTION: usize = 16;

/// Authority-owned keyboard protocol object metadata.
pub(crate) struct KeyboardRecord {
    pub id: ObjectId,
    pub connection: ConnectionId,
    pub seat_id: ObjectId,
    pub keyboard: wl_keyboard::WlKeyboard,
}

/// Authority-owned pointer protocol object metadata. `enter_serial` is the
/// latest `wl_pointer.enter` serial sent to this object (0 when unfocused) and
/// gates `wl_pointer.set_cursor` as required by the protocol.
pub(crate) struct PointerRecord {
    pub id: ObjectId,
    pub connection: ConnectionId,
    pub seat_id: ObjectId,
    pub pointer: wl_pointer::WlPointer,
    pub enter_serial: u32,
}

pub struct SeatBinding {
    connection: ConnectionId,
}

pub struct KeyboardData;

pub struct PointerData;

impl std::fmt::Debug for SeatBinding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SeatBinding(conn={})", self.connection.0)
    }
}

impl std::fmt::Debug for KeyboardData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KeyboardData")
    }
}

impl std::fmt::Debug for PointerData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PointerData")
    }
}

pub(super) fn create_seat_global(dh: &DisplayHandle) {
    let _ = dh.create_global::<SessionState, wl_seat::WlSeat, ()>(SEAT_VERSION, ());
}

pub(super) fn create_data_device_manager_global(dh: &DisplayHandle) {
    let _ = dh.create_global::<
        SessionState,
        smithay::reexports::wayland_server::protocol::wl_data_device_manager::WlDataDeviceManager,
        (),
    >(selection::DATA_DEVICE_MANAGER_VERSION, ());
}

pub(super) fn create_primary_selection_global(dh: &DisplayHandle) {
    let _ = dh.create_global::<
        SessionState,
        wayland_protocols::wp::primary_selection::zv1::server::zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1,
        (),
    >(selection::PRIMARY_SELECTION_VERSION, ());
}

/// Privileged data-control globals are advertised only when a non-empty
/// `--trusted-data-control` executable allowlist is configured; bind still
/// re-checks peer identity and keeps unauthorized managers inert.
pub(super) fn create_data_control_globals(dh: &DisplayHandle) {
    let _ = dh.create_global::<
        SessionState,
        smithay::reexports::wayland_protocols_wlr::data_control::v1::server::zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
        (),
    >(selection::WLR_DATA_CONTROL_VERSION, ());
    let _ = dh.create_global::<
        SessionState,
        wayland_protocols::ext::data_control::v1::server::ext_data_control_manager_v1::ExtDataControlManagerV1,
        (),
    >(selection::EXT_DATA_CONTROL_VERSION, ());
}

pub(super) fn create_layer_shell_global(dh: &DisplayHandle) {
    let _ = dh.create_global::<SessionState, ZwlrLayerShellV1, ()>(LAYER_SHELL_VERSION, ());
}

pub(super) fn create_decoration_global(dh: &DisplayHandle) {
    let _ = dh.create_global::<SessionState, ZxdgDecorationManagerV1, ()>(DECORATION_VERSION, ());
}

impl CompositorHandler for SessionState {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        match client.get_data::<PikesClientData>() {
            Some(data) => &data.compositor_state,
            None => unreachable!("every accepted client carries PikesClientData"),
        }
    }

    fn new_surface(&mut self, surface: &wl_surface::WlSurface) {
        let Some(client) = surface.client() else {
            return;
        };
        let Some(data) = client.get_data::<PikesClientData>() else {
            return;
        };
        let connection = data.connection;
        let surface_number = self.next_surface_id;
        self.next_surface_id = self.next_surface_id.saturating_add(1);
        let key = SurfaceKey {
            connection,
            surface: surface_number,
        };
        self.surface_keys.insert(surface.id(), key);
        self.surfaces.insert(key, surface.clone());
    }

    fn new_subsurface(&mut self, surface: &wl_surface::WlSurface, parent: &wl_surface::WlSurface) {
        let (Some(child_key), Some(parent_key)) = (
            self.surface_keys.get(&surface.id()).copied(),
            self.surface_keys.get(&parent.id()).copied(),
        ) else {
            return;
        };
        if let Err(err) = self.hierarchy_register_subsurface(child_key, parent_key) {
            self.set_last_error(format!("subsurface registration rejected: {err}"));
        }
    }

    fn commit(&mut self, surface: &wl_surface::WlSurface) {
        self.on_commit(surface);
    }

    fn destroyed(&mut self, surface: &wl_surface::WlSurface) {
        if let Some(key) = self.surface_keys.get(&surface.id()).copied() {
            self.remove_surface_key(key);
        }
    }
}

impl ShmHandler for SessionState {
    fn shm_state(&self) -> &ShmState {
        &self.shm_state
    }
}

impl BufferHandler for SessionState {
    fn buffer_destroyed(&mut self, _buffer: &wl_buffer::WlBuffer) {}
}

impl OutputHandler for SessionState {
    fn output_bound(&mut self, _output: Output, _wl_output: wl_output::WlOutput) {}
}

/*
 * Minimal wl_seat v5 subset: keyboard and pointer capabilities only.
 */

impl GlobalDispatch<wl_seat::WlSeat, (), SessionState> for SessionState {
    fn bind(
        state: &mut SessionState,
        _dh: &DisplayHandle,
        client: &Client,
        resource: New<wl_seat::WlSeat>,
        _global_data: &(),
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        let connection = client
            .get_data::<PikesClientData>()
            .map(|data| data.connection)
            .unwrap_or(ConnectionId(0));
        let seat = data_init.init(resource, SeatBinding { connection });
        let token = state.input.allocate_seat_token();
        state.seat_bindings.push((seat.id(), connection, token));
        state.seat_objects = state.seat_objects.saturating_add(1);
        state.record_journal(JournalEvent::SeatLifecycle {
            event: SeatEventKind::Bind,
            count: state.seat_objects,
        });
        if seat.version() >= 2 {
            seat.name(SEAT_NAME.to_string());
        }
        seat.capabilities(wl_seat::Capability::Pointer | wl_seat::Capability::Keyboard);
    }
}

impl Dispatch<wl_seat::WlSeat, SeatBinding, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        seat: &wl_seat::WlSeat,
        request: wl_seat::Request,
        data: &SeatBinding,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            wl_seat::Request::GetPointer { id } => {
                let pointer = data_init.init(id, PointerData);
                let count = state
                    .pointers
                    .iter()
                    .filter(|record| record.connection == data.connection)
                    .count();
                if count >= MAX_SEAT_OBJECTS_PER_CONNECTION {
                    state.record_journal(JournalEvent::SeatLifecycle {
                        event: SeatEventKind::LimitRejected,
                        count: count.min(u32::MAX as usize) as u32,
                    });
                    seat.post_error(
                        wl_seat::Error::MissingCapability,
                        "seat pointer object limit reached",
                    );
                    return;
                }
                let id = pointer.id();
                state.pointers.push(PointerRecord {
                    id,
                    connection: data.connection,
                    seat_id: seat.id(),
                    pointer: pointer.clone(),
                    enter_serial: 0,
                });
                state.record_journal(JournalEvent::SeatLifecycle {
                    event: SeatEventKind::PointerGet,
                    count: state.pointers.len() as u32,
                });
                state.sync_new_pointer(&pointer, data.connection, seat.id());
            }
            wl_seat::Request::GetKeyboard { id } => {
                let keyboard = data_init.init(id, KeyboardData);
                let count = state
                    .keyboards
                    .iter()
                    .filter(|record| record.connection == data.connection)
                    .count();
                if count >= MAX_SEAT_OBJECTS_PER_CONNECTION {
                    state.record_journal(JournalEvent::SeatLifecycle {
                        event: SeatEventKind::LimitRejected,
                        count: count.min(u32::MAX as usize) as u32,
                    });
                    seat.post_error(
                        wl_seat::Error::MissingCapability,
                        "seat keyboard object limit reached",
                    );
                    return;
                }
                let id = keyboard.id();
                state.keyboards.push(KeyboardRecord {
                    id,
                    connection: data.connection,
                    seat_id: seat.id(),
                    keyboard: keyboard.clone(),
                });
                state.record_journal(JournalEvent::SeatLifecycle {
                    event: SeatEventKind::KeyboardGet,
                    count: state.keyboards.len() as u32,
                });
                state.sync_new_keyboard(&keyboard, data.connection, seat.id());
            }
            wl_seat::Request::GetTouch { id } => {
                // Touch is intentionally not advertised. Initializing the new
                // object avoids leaving an uninitialized server object, then
                // the protocol error terminates the offending connection.
                let _touch = data_init.init(id, ());
                state.record_journal(JournalEvent::SeatLifecycle {
                    event: SeatEventKind::TouchRejected,
                    count: state.seat_objects,
                });
                seat.post_error(
                    wl_seat::Error::MissingCapability,
                    "wl_touch is not supported by the synthetic headless seat",
                );
            }
            wl_seat::Request::Release => {}
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        resource: &wl_seat::WlSeat,
        _data: &SeatBinding,
    ) {
        let seat_id = resource.id();
        if let Some(pos) = state
            .seat_bindings
            .iter()
            .position(|(id, _, _)| *id == seat_id)
        {
            let (_, _, token) = state.seat_bindings.remove(pos);
            state.input.clear_serial_grants_for_seat(token);
        }
        state.seat_objects = state.seat_objects.saturating_sub(1);
        state.record_journal(JournalEvent::SeatLifecycle {
            event: SeatEventKind::Release,
            count: state.seat_objects,
        });
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, KeyboardData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        keyboard: &wl_keyboard::WlKeyboard,
        request: wl_keyboard::Request,
        _data: &KeyboardData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        if matches!(request, wl_keyboard::Request::Release) {
            let id = keyboard.id();
            state.keyboards.retain(|record| record.id != id);
            state.record_journal(JournalEvent::SeatLifecycle {
                event: SeatEventKind::KeyboardRelease,
                count: state.keyboards.len() as u32,
            });
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        resource: &wl_keyboard::WlKeyboard,
        _data: &KeyboardData,
    ) {
        let id = resource.id();
        state.keyboards.retain(|record| record.id != id);
        state.record_journal(JournalEvent::SeatLifecycle {
            event: SeatEventKind::KeyboardRelease,
            count: state.keyboards.len() as u32,
        });
    }
}

impl Dispatch<wl_pointer::WlPointer, PointerData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        pointer: &wl_pointer::WlPointer,
        request: wl_pointer::Request,
        _data: &PointerData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            wl_pointer::Request::SetCursor {
                serial, surface, ..
            } => {
                let id = pointer.id();
                let Some(record) = state.pointers.iter().find(|record| record.id == id) else {
                    return;
                };
                if record.enter_serial == 0 || record.enter_serial != serial {
                    // Stale or unsolicited serial: ignore per protocol.
                    return;
                }
                if let Some(surface) = surface {
                    if give_role(&surface, "cursor").is_err() {
                        pointer.post_error(
                            wl_pointer::Error::Role,
                            "cursor surface already has another role",
                        );
                    }
                }
            }
            wl_pointer::Request::Release => {
                let id = pointer.id();
                state.pointers.retain(|record| record.id != id);
                state.record_journal(JournalEvent::SeatLifecycle {
                    event: SeatEventKind::PointerRelease,
                    count: state.pointers.len() as u32,
                });
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        resource: &wl_pointer::WlPointer,
        _data: &PointerData,
    ) {
        let id = resource.id();
        state.pointers.retain(|record| record.id != id);
        state.record_journal(JournalEvent::SeatLifecycle {
            event: SeatEventKind::PointerRelease,
            count: state.pointers.len() as u32,
        });
    }
}

impl Dispatch<wl_touch::WlTouch, (), SessionState> for SessionState {
    fn request(
        _state: &mut SessionState,
        _client: &Client,
        _touch: &wl_touch::WlTouch,
        _request: wl_touch::Request,
        _data: &(),
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
    }
}

enum KeySerialGrant {
    PopupPair,
    ClipboardOnly,
}

impl SessionState {
    fn live_surface(&self, key: SurfaceKey) -> Option<wl_surface::WlSurface> {
        let surface = self.surfaces.get(&key)?.clone();
        surface.is_alive().then_some(surface)
    }

    pub(super) fn note_serial(
        &mut self,
        serial: u32,
        surface: SurfaceKey,
        seat: ObjectId,
        provenance: SerialProvenance,
    ) {
        let Some(token) = self
            .seat_bindings
            .iter()
            .find(|(id, _, _)| *id == seat)
            .map(|(_, _, token)| *token)
        else {
            return;
        };
        self.input.grant_serial(serial, surface, token, provenance);
    }

    /// Record a delivered keyboard key serial with keycode/pressed context so
    /// the matching press/release action pair shares one popup-grab grant.
    pub(super) fn note_key_serial(
        &mut self,
        serial: u32,
        surface: SurfaceKey,
        seat: ObjectId,
        keycode: u32,
        pressed: bool,
    ) {
        let Some(token) = self
            .seat_bindings
            .iter()
            .find(|(id, _, _)| *id == seat)
            .map(|(_, _, token)| *token)
        else {
            return;
        };
        self.input
            .grant_key_serial(serial, surface, token, keycode, pressed);
    }

    fn keys_array(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.input.keys_down().len() * 4);
        for key in self.input.keys_down() {
            // WM-consumed shortcut keys never leak to clients, including via
            // the physical keys-down array carried by wl_keyboard.enter.
            if self.config.wm_enabled
                && !self.input.lock_active()
                && self.wm.consumed_keys().contains(key)
            {
                continue;
            }
            bytes.extend_from_slice(&key.to_ne_bytes());
        }
        bytes
    }

    fn keyboard_targets(
        &self,
        connection: ConnectionId,
    ) -> Vec<(ObjectId, ObjectId, wl_keyboard::WlKeyboard)> {
        self.keyboards
            .iter()
            .filter(|record| record.connection == connection)
            .map(|record| {
                (
                    record.id.clone(),
                    record.seat_id.clone(),
                    record.keyboard.clone(),
                )
            })
            .collect()
    }

    fn pointer_targets(
        &self,
        connection: ConnectionId,
    ) -> Vec<(ObjectId, ObjectId, wl_pointer::WlPointer)> {
        self.pointers
            .iter()
            .filter(|record| record.connection == connection)
            .map(|record| {
                (
                    record.id.clone(),
                    record.seat_id.clone(),
                    record.pointer.clone(),
                )
            })
            .collect()
    }

    fn post_keymap(
        keyboard: &wl_keyboard::WlKeyboard,
        descriptor: &super::keymap::KeymapDescriptor,
    ) -> Result<(), String> {
        let size = descriptor.size();
        let file = descriptor
            .fresh_fd()
            .map_err(|e| format!("keymap descriptor open: {e}"))?;
        keyboard.keymap(wl_keyboard::KeymapFormat::XkbV1, file.as_fd(), size);
        Ok(())
    }

    fn send_keymap_descriptor(
        &mut self,
        keyboard: &wl_keyboard::WlKeyboard,
        descriptor: &super::keymap::KeymapDescriptor,
    ) -> bool {
        match Self::post_keymap(keyboard, descriptor) {
            Ok(()) => true,
            Err(error) => {
                self.set_last_error(error);
                false
            }
        }
    }

    fn send_keymap(&mut self, keyboard: &wl_keyboard::WlKeyboard) -> bool {
        let result = match self.keymap.descriptor() {
            Some(descriptor) => Self::post_keymap(keyboard, descriptor),
            None => Err("keymap descriptor unavailable".to_string()),
        };
        match result {
            Ok(()) => true,
            Err(error) => {
                self.set_last_error(error);
                false
            }
        }
    }

    /// Stock `input:numlock_by_default=true`: set the active keymap's NumLock
    /// real-modifier bit in the locked modifier state. Explicit input-source
    /// `modifiers` updates own the full state afterwards until the next keymap
    /// install re-applies this default; other modifier fields are preserved.
    pub(super) fn apply_default_numlock(&mut self) {
        let mask = self.keymap.num_lock_mask();
        let mut modifiers = self.input.modifiers();
        if mask != 0 && modifiers.locked | mask != modifiers.locked {
            modifiers.locked |= mask;
            self.input.set_modifiers(modifiers);
            self.bump_state_generation();
        }
    }

    /// Re-send the retained keymap descriptor and current modifiers to every
    /// live keyboard after an atomic keymap replacement.
    pub(super) fn sync_keymap_all(&mut self) {
        self.apply_default_numlock();
        let targets: Vec<wl_keyboard::WlKeyboard> = self
            .keyboards
            .iter()
            .map(|record| record.keyboard.clone())
            .collect();
        for keyboard in targets {
            self.send_keymap(&keyboard);
            self.send_keyboard_modifiers(&keyboard);
        }
        self.bump_state_generation();
    }

    fn send_keyboard_modifiers(&mut self, keyboard: &wl_keyboard::WlKeyboard) {
        let modifiers = self.input.modifiers();
        let serial = self.input.next_serial();
        keyboard.modifiers(
            serial,
            modifiers.depressed,
            modifiers.latched,
            modifiers.locked,
            modifiers.group,
        );
    }

    fn sync_new_keyboard(
        &mut self,
        keyboard: &wl_keyboard::WlKeyboard,
        connection: ConnectionId,
        seat: ObjectId,
    ) {
        self.send_keymap(keyboard);
        if keyboard.version() >= 4 {
            keyboard.repeat_info(SEAT_REPEAT_RATE, SEAT_REPEAT_DELAY);
        }
        let Some(focus) = self.input.keyboard_focus() else {
            return;
        };
        if focus.connection != connection {
            return;
        }
        let Some(surface) = self.live_surface(focus) else {
            return;
        };
        let serial = self.input.next_serial();
        self.note_serial(serial, focus, seat, SerialProvenance::FocusEnterClipboard);
        let keys = self.keys_array();
        keyboard.enter(serial, &surface, keys);
        self.send_keyboard_modifiers(keyboard);
    }

    fn sync_new_pointer(
        &mut self,
        pointer: &wl_pointer::WlPointer,
        connection: ConnectionId,
        seat: ObjectId,
    ) {
        let Some(focus) = self.input.pointer_focus() else {
            return;
        };
        if focus.connection != connection {
            return;
        }
        let Some(surface) = self.live_surface(focus) else {
            return;
        };
        let Some((x, y)) = self.input.pointer_local(focus) else {
            return;
        };
        let serial = self.input.next_serial();
        self.note_serial(serial, focus, seat, SerialProvenance::FocusEnter);
        pointer.enter(serial, &surface, f64::from(x), f64::from(y));
        let id = pointer.id();
        if let Some(record) = self.pointers.iter_mut().find(|record| record.id == id) {
            record.enter_serial = serial;
        }
        if pointer.version() >= 5 {
            pointer.frame();
        }
    }

    /// Emit protocol leave/enter/motion events for a pure input-state delta.
    pub(super) fn apply_input_delta(&mut self, delta: InputDelta) {
        let _ = self.apply_input_delta_for(delta, None);
    }

    /// Emit protocol events for a pure input-state delta and return the number
    /// of input protocol event calls enqueued to `target` (or all connections
    /// when `None`). Frame events are batching markers and are not counted.
    pub(super) fn apply_input_delta_for(
        &mut self,
        delta: InputDelta,
        target: Option<ConnectionId>,
    ) -> u64 {
        let mut count = 0u64;
        let any_change = delta.keyboard_changed() || delta.pointer_changed();
        let focus_changed = delta.keyboard_leave.is_some()
            || delta.keyboard_enter.is_some()
            || delta.pointer_leave.is_some()
            || delta.pointer_enter.is_some();
        if any_change {
            self.bump_state_generation();
        }
        if delta.keyboard_changed() {
            self.input.clear_focus_enter_clipboard_grants();
        }
        if let Some(old) = delta.keyboard_leave {
            let targets = self.keyboard_targets(old.connection);
            if let Some(surface) = self.live_surface(old) {
                for (_, _, keyboard) in targets {
                    let serial = self.input.next_serial();
                    keyboard.leave(serial, &surface);
                    if target.is_none_or(|conn| conn == old.connection) {
                        count = count.saturating_add(1);
                    }
                }
            }
        }
        if let Some(new) = delta.keyboard_enter {
            let targets = self.keyboard_targets(new.connection);
            if let Some(surface) = self.live_surface(new) {
                for (_, seat, keyboard) in targets {
                    let serial = self.input.next_serial();
                    self.note_serial(serial, new, seat, SerialProvenance::FocusEnterClipboard);
                    let keys = self.keys_array();
                    keyboard.enter(serial, &surface, keys);
                    self.send_keyboard_modifiers(&keyboard);
                    if target.is_none_or(|conn| conn == new.connection) {
                        count = count.saturating_add(2);
                    }
                }
            }
        }
        if let Some(old) = delta.pointer_leave {
            let targets = self.pointer_targets(old.connection);
            let surface = self.live_surface(old);
            let mut sent_leave = false;
            for (_, _, pointer) in &targets {
                if let Some(surface) = &surface {
                    let serial = self.input.next_serial();
                    pointer.leave(serial, surface);
                    sent_leave = true;
                    if target.is_none_or(|conn| conn == old.connection) {
                        count = count.saturating_add(1);
                    }
                }
            }
            if sent_leave {
                for (_, _, pointer) in &targets {
                    if pointer.version() >= 5 {
                        pointer.frame();
                    }
                }
            }
            for (id, _, _) in &targets {
                if let Some(record) = self.pointers.iter_mut().find(|record| &record.id == id) {
                    record.enter_serial = 0;
                }
            }
        }
        if let Some(new) = delta.pointer_enter {
            let targets = self.pointer_targets(new.connection);
            if let Some(surface) = self.live_surface(new) {
                if let Some((x, y)) = self.input.pointer_local(new) {
                    for (id, seat, pointer) in &targets {
                        let serial = self.input.next_serial();
                        self.note_serial(serial, new, seat.clone(), SerialProvenance::FocusEnter);
                        pointer.enter(serial, &surface, f64::from(x), f64::from(y));
                        if let Some(record) =
                            self.pointers.iter_mut().find(|record| &record.id == id)
                        {
                            record.enter_serial = serial;
                        }
                        if pointer.version() >= 5 {
                            pointer.frame();
                        }
                        if target.is_none_or(|conn| conn == new.connection) {
                            count = count.saturating_add(1);
                        }
                    }
                }
            }
        }
        if delta.pointer_motion {
            if let Some(focus) = self.input.pointer_focus() {
                let time = self.now_ms();
                let targets = self.pointer_targets(focus.connection);
                if self.live_surface(focus).is_some() {
                    if let Some((x, y)) = self.input.pointer_local(focus) {
                        for (_, _, pointer) in &targets {
                            pointer.motion(time, f64::from(x), f64::from(y));
                            if pointer.version() >= 5 {
                                pointer.frame();
                            }
                            if target.is_none_or(|conn| conn == focus.connection) {
                                count = count.saturating_add(1);
                            }
                        }
                    }
                }
            }
        }
        if delta.keyboard_changed() {
            self.refresh_selection_offers();
        }
        if focus_changed {
            let mut mask = 0u8;
            if delta.keyboard_leave.is_some() || delta.keyboard_enter.is_some() {
                mask |= 1;
            }
            if delta.pointer_leave.is_some() || delta.pointer_enter.is_some() {
                mask |= 2;
            }
            let keyboard_connection = self
                .input
                .keyboard_focus()
                .map(|key| key.connection.0)
                .unwrap_or(0);
            let pointer_connection = self
                .input
                .pointer_focus()
                .map(|key| key.connection.0)
                .unwrap_or(0);
            self.record_journal(JournalEvent::InputFocusChanged {
                mask,
                keyboard_connection,
                pointer_connection,
            });
        }
        count
    }

    fn sync_hierarchy_pointer_input_for(&mut self, target: Option<ConnectionId>) -> u64 {
        let (regions, grab) = self.hierarchy_pointer_regions();
        let keyboard_grab = self.hierarchy.topmost_mapped_grabbing_popup();
        let delta = self
            .input
            .sync_hierarchy_surfaces(regions, grab, keyboard_grab);
        self.apply_input_delta_for(delta, target)
    }

    pub(super) fn connection_has_pointer(&self, connection: ConnectionId) -> bool {
        self.pointers
            .iter()
            .any(|record| record.connection == connection)
    }

    pub(super) fn connection_has_keyboard(&self, connection: ConnectionId) -> bool {
        self.keyboards
            .iter()
            .any(|record| record.connection == connection)
    }

    pub(super) fn update_input_after_commit(
        &mut self,
        surface: &wl_surface::WlSurface,
        key: SurfaceKey,
        layer: &Layer,
    ) {
        if !self.xdg_records.contains_key(&surface.id()) {
            return;
        }
        let placed = self.core.scene.get(&key).copied().unwrap_or(*layer);
        let rect = super::surface::layer_input_mapping(&placed);
        let region = self.committed_input_region(key);
        match self.input.map_toplevel(key, rect, region) {
            Ok(delta) => self.apply_input_delta(delta),
            Err(err) => self.set_last_error(format!("input map rejected: {err}")),
        }
    }

    /// Refresh pointer routing after a simple-toplevel commit when its
    /// committed `wl_surface` input region changed.
    pub(super) fn refresh_toplevel_input_region(&mut self, key: SurfaceKey) {
        let region = self.committed_input_region(key);
        let delta = self.input.set_toplevel_input_region(key, region);
        self.apply_input_delta(delta);
    }

    pub(super) fn input_remove_toplevel(&mut self, key: SurfaceKey) {
        let delta = self.input.remove_toplevel(key);
        self.apply_input_delta(delta);
    }

    /// Drop all seat resources and mapped focusables owned by a disconnected
    /// connection, then reconcile focus for the remaining clients.
    pub(super) fn forget_client_input(&mut self, connection: ConnectionId) {
        self.keyboards
            .retain(|record| record.connection != connection);
        self.pointers
            .retain(|record| record.connection != connection);
        self.input.clear_serial_grants_for_connection(connection);
        self.seat_bindings
            .retain(|(_, owner, _)| *owner != connection);
        if self.config.wm_enabled {
            // WM mode reconciles visible geometry/focus per removed surface in
            // remove_surface_key; hidden windows are not in the interactive set.
            return;
        }
        let keys: Vec<SurfaceKey> = self
            .input
            .toplevel_surfaces()
            .into_iter()
            .filter(|key| key.connection == connection)
            .collect();
        if keys.is_empty() {
            return;
        }
        let delta = self.input.remove_toplevels(keys);
        self.apply_input_delta(delta);
    }

    pub(super) fn synthetic_key(
        &mut self,
        keycode: u32,
        pressed: bool,
    ) -> Result<InputResult, String> {
        if pressed
            && keycode == 1
            && !self.input.lock_active()
            && self.hierarchy.topmost_grabbing_popup().is_some()
        {
            self.dismiss_grabbing_popups();
            self.bump_state_generation();
            return Ok(InputResult::Consumed);
        }
        if self.config.wm_enabled && !self.input.lock_active() {
            let result = if pressed {
                self.input.press_key(keycode)
            } else {
                self.input.release_key(keycode)
            }
            .map_err(|err| err.to_string())?;
            if !matches!(result, InputResult::Applied | InputResult::NoFocus) {
                return Ok(result);
            }
            self.bump_state_generation();
            if pressed {
                if !self.input.keyboard_focus_is_layer() {
                    let depressed = self
                        .keymap
                        .canonical_modifiers(self.input.modifiers().depressed);
                    if self.adapter.bindings_active() {
                        // A validated configured table REPLACES the defaults
                        // entirely: only configured chords are consumed and an
                        // unbound chord passes through to the focused client.
                        if self.adapter_match_and_dispatch(keycode, depressed) {
                            return Ok(InputResult::Consumed);
                        }
                    } else if let Some(command) = match_keybinding(keycode, depressed) {
                        self.wm.consume_key(keycode);
                        self.wm_handle_command(command);
                        return Ok(InputResult::Consumed);
                    }
                }
            } else {
                self.adapter.stop_repeat(keycode);
                let global_release = self.release_global_shortcut_for_key(keycode);
                if self.wm.release_consumed(keycode) || global_release {
                    return Ok(InputResult::Consumed);
                }
            }
            if let Some(focus) = self.input.keyboard_focus() {
                let time = self.now_ms();
                let targets = self.keyboard_targets(focus.connection);
                for (_, seat, keyboard) in targets {
                    let serial = self.input.next_serial();
                    self.note_key_serial(serial, focus, seat, keycode, pressed);
                    let state = if pressed {
                        wl_keyboard::KeyState::Pressed
                    } else {
                        wl_keyboard::KeyState::Released
                    };
                    keyboard.key(serial, time, keycode, state);
                }
            }
            return Ok(result);
        }
        let result = if pressed {
            self.input.press_key(keycode)
        } else {
            self.input.release_key(keycode)
        }
        .map_err(|err| err.to_string())?;
        if matches!(result, InputResult::Applied | InputResult::NoFocus) {
            self.bump_state_generation();
            if self.config.wm_enabled && self.input.lock_active() {
                if pressed {
                    let depressed = self
                        .keymap
                        .canonical_modifiers(self.input.modifiers().depressed);
                    if self.adapter_match_and_dispatch_locked(keycode, depressed) {
                        return Ok(InputResult::Consumed);
                    }
                } else {
                    self.adapter.stop_repeat(keycode);
                    let global_release = self.release_global_shortcut_for_key(keycode);
                    if self.wm.release_consumed(keycode) || global_release {
                        return Ok(InputResult::Consumed);
                    }
                }
            }
            if let Some(focus) = self.input.keyboard_focus() {
                let time = self.now_ms();
                let targets = self.keyboard_targets(focus.connection);
                for (_, seat, keyboard) in targets {
                    let serial = self.input.next_serial();
                    self.note_key_serial(serial, focus, seat, keycode, pressed);
                    let state = if pressed {
                        wl_keyboard::KeyState::Pressed
                    } else {
                        wl_keyboard::KeyState::Released
                    };
                    keyboard.key(serial, time, keycode, state);
                }
            }
        }
        Ok(result)
    }

    pub(super) fn synthetic_modifiers(
        &mut self,
        depressed: u32,
        latched: u32,
        locked: u32,
        group: u32,
    ) -> InputResult {
        self.input.set_modifiers(Modifiers {
            depressed,
            latched,
            locked,
            group,
        });
        self.bump_state_generation();
        let Some(focus) = self.input.keyboard_focus() else {
            return InputResult::NoFocus;
        };
        let targets = self.keyboard_targets(focus.connection);
        for (_, _, keyboard) in targets {
            self.send_keyboard_modifiers(&keyboard);
        }
        InputResult::Applied
    }

    fn pointer_move_internal(
        &mut self,
        x: i32,
        y: i32,
        target: Option<ConnectionId>,
    ) -> Result<u64, String> {
        let before = self.input.pointer_position();
        let delta = self
            .input
            .move_pointer(x, y)
            .map_err(|err| err.to_string())?;
        if self.input.pointer_position() != before {
            self.bump_state_generation();
        }
        let mut count = self.apply_input_delta_for(delta, target);
        count = count.saturating_add(self.sync_hierarchy_pointer_input_for(target));
        if target.is_none() {
            self.pointer_interaction_motion(x, y);
            self.follow_pointer_focus();
        }
        Ok(count)
    }

    /// Ordinary WM window root under the pointer, if any (layers, layer
    /// popups, hidden workspace windows and non-WM surfaces yield `None`).
    fn pointer_wm_window(&self) -> Option<SurfaceKey> {
        let target = self.input.pointer_focus()?;
        let root = self.hierarchy.root_of(target).unwrap_or(target);
        (self.wm.contains(root) && self.wm.is_visible(root)).then_some(root)
    }

    /// Stock `input:follow_mouse=1` hover focus: pointer motion into a
    /// different ordinary window moves authoritative WM focus through the one
    /// existing atomic focus transition. Never steals from exclusive/on-demand
    /// layers, active grabs, held buttons/drags or a locked session.
    fn follow_pointer_focus(&mut self) {
        if !self.config.wm_enabled
            || self.input.lock_active()
            || self.core.lock_active()
            || self.lock_phase != SessionLockPhase::Unlocked
            || !self.input.buttons_down().is_empty()
            || self.input.focus_grab_active()
            || self.input.keyboard_focus_is_layer()
            || self.hierarchy.topmost_grabbing_popup().is_some()
        {
            return;
        }
        let Some(root) = self.pointer_wm_window() else {
            return;
        };
        // Pinned Hyprland input manager: a hovered window carrying
        // no_follow_mouse is not given keyboard focus by pointer motion.
        // Explicit click focus and focus commands remain available.
        if self.wm.window_no_follow_mouse(root) {
            return;
        }
        if self.wm.focused() != Some(root) {
            self.wm_handle_command(WmCommand::FocusWindow(root));
        }
    }

    /// Click focus for real pointer input: focus the clicked ordinary window
    /// through the existing atomic WM focus command; layer click-focus and
    /// restore behaviour still runs afterwards in `click_focus`.
    fn click_pointer_focus(&mut self) {
        if !self.config.wm_enabled
            || self.input.lock_active()
            || self.core.lock_active()
            || self.lock_phase != SessionLockPhase::Unlocked
        {
            return;
        }
        let Some(root) = self.pointer_wm_window() else {
            return;
        };
        if self.wm.focused() != Some(root) {
            self.wm_handle_command(WmCommand::FocusWindow(root));
        }
    }

    pub(super) fn synthetic_pointer_move(&mut self, x: i32, y: i32) -> Result<(), String> {
        self.pointer_move_internal(x, y, None).map(|_| ())
    }

    /// Target-bound pointer move for the authorized input primitive. Returns
    /// the number of input protocol events enqueued to `connection`.
    pub(super) fn agent_pointer_move(
        &mut self,
        x: i32,
        y: i32,
        connection: ConnectionId,
    ) -> Result<u64, String> {
        self.pointer_move_internal(x, y, Some(connection))
    }

    fn pointer_button_internal(
        &mut self,
        button: u32,
        pressed: bool,
        target: Option<ConnectionId>,
    ) -> Result<(InputResult, u64), String> {
        let mut count = 0u64;
        if target.is_none() && !pressed && self.input.take_consumed_pointer_button(button) {
            let _ = self
                .input
                .release_button(button)
                .map_err(|err| err.to_string())?;
            self.pointer_interaction_end_button(button);
            self.bump_state_generation();
            let events = self.reconcile_pointer_after_release();
            return Ok((InputResult::Consumed, events));
        }
        if target.is_none() && !pressed {
            self.pointer_interaction_end_button(button);
        }
        if pressed && !self.input.lock_active() {
            // An active Hyprland focus grab owns outside-whitelist clicks:
            // clear it, emit `cleared`, bundle the focus delta and consume the
            // press before xdg layer-popup dismissal/click-to-focus so the
            // outside click cannot activate underlying surfaces. Inside a
            // whitelisted surface the normal popup/click_focus path below runs.
            if self.input.focus_grab_active() {
                let inside_whitelist = self
                    .input
                    .pointer_focus()
                    .is_some_and(|target| self.input.focus_grab_whitelist_contains(target));
                if !inside_whitelist {
                    let (was_active, events) = self.clear_active_focus_grab_for(target);
                    if was_active {
                        return Ok((InputResult::Consumed, events));
                    }
                }
            }
            let mut dismissed = false;
            while let Some(grab_key) = self.hierarchy.topmost_grabbing_popup() {
                let (px, py) = self.input.pointer_position();
                let inside = self.core.scene.get(&grab_key).is_some_and(|layer| {
                    let rect = super::surface::layer_input_mapping(layer);
                    rect.contains(px, py)
                });
                if inside {
                    break;
                }
                self.dismiss_popup(grab_key);
                dismissed = true;
            }
            if dismissed {
                self.bump_state_generation();
                return Ok((InputResult::Consumed, 0));
            }
            if target.is_none() && self.pointer_wm_button_press(button) {
                return Ok((InputResult::Consumed, 0));
            }
            if target.is_none() {
                self.click_pointer_focus();
            }
            let delta = self.input.click_focus();
            count = count.saturating_add(self.apply_input_delta_for(delta, target));
        }
        let result = if pressed {
            self.input.press_button(button)
        } else {
            self.input.release_button(button)
        }
        .map_err(|err| err.to_string())?;
        if matches!(result, InputResult::Applied | InputResult::NoFocus) {
            self.bump_state_generation();
            if let Some(focus) = self.input.pointer_focus() {
                let time = self.now_ms();
                let targets = self.pointer_targets(focus.connection);
                for (_, seat, pointer) in targets {
                    let serial = self.input.next_serial();
                    self.note_serial(
                        serial,
                        focus,
                        seat,
                        if pressed {
                            SerialProvenance::PointerButtonPress
                        } else {
                            SerialProvenance::Notification
                        },
                    );
                    let state = if pressed {
                        wl_pointer::ButtonState::Pressed
                    } else {
                        wl_pointer::ButtonState::Released
                    };
                    pointer.button(serial, time, button, state);
                    if pointer.version() >= 5 {
                        pointer.frame();
                    }
                    if target.is_none_or(|conn| conn == focus.connection) {
                        count = count.saturating_add(1);
                    }
                }
            }
        }
        if !pressed && target.is_none() {
            count = count.saturating_add(self.reconcile_pointer_after_release());
        }
        Ok((result, count))
    }

    fn reconcile_pointer_after_release(&mut self) -> u64 {
        if !self.input.buttons_down().is_empty() {
            return 0;
        }
        let (x, y) = self.input.pointer_position();
        let delta = self.input.move_pointer(x, y).ok();
        let count = delta.map_or(0, |d| self.apply_input_delta_for(d, None));
        self.follow_pointer_focus();
        count
    }

    pub(super) fn synthetic_pointer_button(
        &mut self,
        button: u32,
        pressed: bool,
    ) -> Result<InputResult, String> {
        self.pointer_button_internal(button, pressed, None)
            .map(|(result, _)| result)
    }

    /// Target-bound pointer button for the authorized input primitive. Returns
    /// the input result (including popup-dismissal `Consumed`) and the number of
    /// input protocol events enqueued to `connection`.
    pub(super) fn agent_pointer_button(
        &mut self,
        button: u32,
        pressed: bool,
        connection: ConnectionId,
    ) -> Result<(InputResult, u64), String> {
        self.pointer_button_internal(button, pressed, Some(connection))
    }

    fn pointer_axis_internal(
        &mut self,
        axis: u32,
        value: f64,
        target: Option<ConnectionId>,
    ) -> Result<(InputResult, u64), String> {
        InputState::validate_axis(axis, value).map_err(|err| err.to_string())?;
        if target.is_none() && axis == crate::core::input::AXIS_VERTICAL && value != 0.0 {
            let keycode = if value > 0.0 {
                crate::core::bindings::KEYCODE_MOUSE_DOWN
            } else {
                crate::core::bindings::KEYCODE_MOUSE_UP
            };
            if self.adapter_match_axis_and_dispatch(keycode) {
                return Ok((InputResult::Consumed, 0));
            }
        }
        let Some(focus) = self.input.pointer_focus() else {
            return Ok((InputResult::NoFocus, 0));
        };
        let mut count = 0u64;
        let time = self.now_ms();
        let targets = self.pointer_targets(focus.connection);
        for (_, _, pointer) in targets {
            let wl_axis = if axis == crate::core::input::AXIS_HORIZONTAL {
                wl_pointer::Axis::HorizontalScroll
            } else {
                wl_pointer::Axis::VerticalScroll
            };
            pointer.axis(time, wl_axis, value);
            if pointer.version() >= 5 {
                pointer.frame();
            }
            if target.is_none_or(|conn| conn == focus.connection) {
                count = count.saturating_add(1);
            }
        }
        Ok((InputResult::Applied, count))
    }

    pub(super) fn synthetic_pointer_axis(
        &mut self,
        axis: u32,
        value: f64,
    ) -> Result<InputResult, String> {
        self.pointer_axis_internal(axis, value, None)
            .map(|(result, _)| result)
    }

    /// Target-bound pointer axis for the authorized input primitive. Returns
    /// the input result and the number of axis events enqueued to `connection`.
    pub(super) fn agent_pointer_axis(
        &mut self,
        axis: u32,
        value: f64,
        connection: ConnectionId,
    ) -> Result<(InputResult, u64), String> {
        self.pointer_axis_internal(axis, value, Some(connection))
    }

    fn send_keyboard_modifiers_values(
        &mut self,
        keyboard: &wl_keyboard::WlKeyboard,
        modifiers: Modifiers,
    ) {
        let serial = self.input.next_serial();
        keyboard.modifiers(
            serial,
            modifiers.depressed,
            modifiers.latched,
            modifiers.locked,
            modifiers.group,
        );
    }

    fn temporary_modifiers(&self, depressed: u32) -> Modifiers {
        let restore = self.input.modifiers();
        Modifiers {
            depressed,
            latched: restore.latched,
            locked: restore.locked,
            group: restore.group,
        }
    }

    fn send_modifiers_to_targets(
        &mut self,
        targets: &[(ObjectId, ObjectId, wl_keyboard::WlKeyboard)],
        modifiers: Modifiers,
    ) -> u64 {
        let mut count = 0u64;
        for (_, _, keyboard) in targets {
            self.send_keyboard_modifiers_values(keyboard, modifiers);
            count = count.saturating_add(1);
        }
        count
    }

    fn send_key_to_targets(
        &mut self,
        targets: &[(ObjectId, ObjectId, wl_keyboard::WlKeyboard)],
        focus: SurfaceKey,
        keycode: u32,
        pressed: bool,
        time: u32,
        grant: KeySerialGrant,
    ) -> u64 {
        let mut count = 0u64;
        for (_, seat, keyboard) in targets {
            let serial = self.input.next_serial();
            match grant {
                KeySerialGrant::PopupPair => {
                    self.note_key_serial(serial, focus, seat.clone(), keycode, pressed)
                }
                KeySerialGrant::ClipboardOnly => self.note_serial(
                    serial,
                    focus,
                    seat.clone(),
                    SerialProvenance::KeyboardKeyRelease,
                ),
            }
            let state = if pressed {
                wl_keyboard::KeyState::Pressed
            } else {
                wl_keyboard::KeyState::Released
            };
            keyboard.key(serial, time, keycode, state);
            count = count.saturating_add(1);
        }
        count
    }

    /// Atomic authorized target-bound key tap: temporarily apply `depressed`
    /// modifiers to the focused client's keyboards, send press+release directly
    /// (bypassing WM shortcut interpretation and popup Escape dismissal), and
    /// always restore and send the authority's physical modifiers. Returns the
    /// number of keyboard protocol events enqueued (temporary modifiers + key
    /// press/release + restored modifiers).
    pub(super) fn agent_key_tap(
        &mut self,
        focus: SurfaceKey,
        keycode: u32,
        depressed: u32,
    ) -> Result<u64, String> {
        let targets = self.keyboard_targets(focus.connection);
        if targets.is_empty() {
            return Err("no keyboard target".to_string());
        }
        let restore = self.input.modifiers();
        let temporary = self.temporary_modifiers(depressed);
        let mut count = self.send_modifiers_to_targets(&targets, temporary);
        let press = self.input.press_key(keycode);
        let press_ok = matches!(press, Ok(InputResult::Applied) | Ok(InputResult::NoFocus));
        if press_ok {
            self.bump_state_generation();
            let time = self.now_ms();
            count = count.saturating_add(self.send_key_to_targets(
                &targets,
                focus,
                keycode,
                true,
                time,
                KeySerialGrant::PopupPair,
            ));
            let release = self.input.release_key(keycode);
            if matches!(release, Ok(InputResult::Applied) | Ok(InputResult::NoFocus)) {
                self.bump_state_generation();
                count = count.saturating_add(self.send_key_to_targets(
                    &targets,
                    focus,
                    keycode,
                    false,
                    time,
                    KeySerialGrant::PopupPair,
                ));
            }
        }
        count = count.saturating_add(self.send_modifiers_to_targets(&targets, restore));
        match press {
            Ok(InputResult::Applied) | Ok(InputResult::NoFocus) => Ok(count),
            Ok(InputResult::Duplicate) => Err("key already down".to_string()),
            Ok(InputResult::Limit) => Err("key state limit reached".to_string()),
            Ok(InputResult::Consumed) => Err("key consumed".to_string()),
            Ok(InputResult::Ignored) => Err("key not down".to_string()),
            Err(err) => Err(err.to_string()),
        }
    }

    fn adapter_key_focus_target(&self) -> Option<SurfaceKey> {
        if !self.config.wm_enabled
            || self.core.lock_active()
            || self.lock_phase != SessionLockPhase::Unlocked
            || self.input.lock_active()
        {
            return None;
        }
        let focus = self.input.keyboard_focus()?;
        if self.live_surface(focus).is_none() || self.keyboard_targets(focus.connection).is_empty()
        {
            return None;
        }
        let valid = (self.hierarchy.is_toplevel(focus) && self.core.scene.contains_key(&focus))
            || (self.hierarchy.is_layer(focus) && self.layer_stack.is_mapped(focus));
        valid.then_some(focus)
    }

    pub(super) fn handle_adapter_key_request(
        &mut self,
        request: super::adapter_ipc::AdapterKeyRequest,
        now: Instant,
    ) {
        if request.down {
            if self
                .adapter_key_held
                .iter()
                .any(|h| h.token == request.token)
                || self.adapter_key_held.len() >= super::adapter_ipc::MAX_ADAPTER_KEYS_HELD
                || self
                    .adapter_key_held
                    .iter()
                    .any(|h| h.keycode == request.keycode)
            {
                self.adapter.note_key_rejected();
                return;
            }
            let Some(focus) = self.adapter_key_focus_target() else {
                self.adapter.note_key_rejected();
                return;
            };
            let targets = self.keyboard_targets(focus.connection);
            if targets.is_empty() {
                self.adapter.note_key_rejected();
                return;
            }
            let temporary = self.temporary_modifiers(request.mods);
            self.send_modifiers_to_targets(&targets, temporary);
            let time = self.now_ms();
            self.send_key_to_targets(
                &targets,
                focus,
                request.keycode,
                true,
                time,
                KeySerialGrant::ClipboardOnly,
            );
            self.bump_state_generation();
            self.adapter_key_held
                .push(super::adapter_ipc::HeldAdapterKey {
                    token: request.token,
                    mods: request.mods,
                    keycode: request.keycode,
                    target: focus,
                    deadline: now
                        + Duration::from_millis(super::adapter_ipc::ADAPTER_KEY_DEADLINE_MS),
                });
            return;
        }
        let Some(index) = self
            .adapter_key_held
            .iter()
            .position(|h| h.token == request.token)
        else {
            self.adapter.note_key_rejected();
            return;
        };
        if self.adapter_key_held[index].keycode != request.keycode
            || self.adapter_key_held[index].mods != request.mods
        {
            self.adapter.note_key_rejected();
            return;
        }
        let entry = self.adapter_key_held.remove(index);
        self.release_adapter_key_entry(entry);
    }

    fn release_adapter_key_entry(&mut self, entry: super::adapter_ipc::HeldAdapterKey) {
        let targets = self.keyboard_targets(entry.target.connection);
        if targets.is_empty() {
            return;
        }
        let time = self.now_ms();
        self.send_key_to_targets(
            &targets,
            entry.target,
            entry.keycode,
            false,
            time,
            KeySerialGrant::ClipboardOnly,
        );
        let restore = self.input.modifiers();
        self.send_modifiers_to_targets(&targets, restore);
        self.bump_state_generation();
    }

    pub(super) fn release_all_adapter_keys(&mut self) {
        let held = std::mem::take(&mut self.adapter_key_held);
        for entry in held {
            self.release_adapter_key_entry(entry);
        }
    }

    pub(super) fn process_adapter_keys(&mut self, now: Instant) {
        let locked = !self.config.wm_enabled
            || self.core.lock_active()
            || self.lock_phase != SessionLockPhase::Unlocked
            || self.input.lock_active();
        let current_focus = if locked {
            None
        } else {
            self.adapter_key_focus_target()
        };
        let mut release_indices = Vec::new();
        for (index, entry) in self.adapter_key_held.iter().enumerate() {
            let focused = current_focus == Some(entry.target);
            let target_alive = self.live_surface(entry.target).is_some();
            if locked || !focused || !target_alive || now >= entry.deadline {
                release_indices.push(index);
            }
        }
        for index in release_indices.into_iter().rev() {
            let entry = self.adapter_key_held.remove(index);
            self.release_adapter_key_entry(entry);
        }
    }

    pub(super) fn adapter_key_next_deadline(&self) -> Option<Instant> {
        self.adapter_key_held
            .iter()
            .map(|entry| entry.deadline)
            .min()
    }

    /// Atomic authorized layout-independent text transaction scoped to the
    /// focused ordinary client connection: send each bounded ONE_LEVEL phase
    /// keymap and deterministic zero modifier state, deliver every resolved
    /// press+release, then restore the authority's active keymap descriptor and
    /// the real physical modifier state to those same keyboards. Authority
    /// InputState modifiers/keys_down are never mutated; restoration is
    /// best-effort if a protocol send fails partway. Returns dispatched events.
    pub(super) fn agent_text_inject(
        &mut self,
        focus: SurfaceKey,
        plan: &super::keymap::TextKeymapPlan,
    ) -> Result<u64, String> {
        if plan.events().is_empty() || plan.descriptors().is_empty() {
            return Err("empty text sequence".to_string());
        }
        if self.keymap.descriptor().is_none() {
            return Err("keymap descriptor unavailable".to_string());
        }
        let targets = self.keyboard_targets(focus.connection);
        if targets.is_empty() {
            return Err("no keyboard target".to_string());
        }
        let restore = self.input.modifiers();
        let zero = Modifiers {
            depressed: 0,
            latched: 0,
            locked: 0,
            group: 0,
        };
        let mut count = 0u64;
        let mut failed: Option<String> = None;
        let mut current_phase: Option<u8> = None;
        for &(phase, keycode) in plan.events() {
            if current_phase != Some(phase) {
                let Some(descriptor) = plan.descriptors().get(usize::from(phase)) else {
                    failed = Some("text phase missing".to_string());
                    break;
                };
                for (_, _, keyboard) in &targets {
                    if !self.send_keymap_descriptor(keyboard, descriptor) {
                        failed = Some("temporary keymap send failed".to_string());
                        break;
                    }
                    count = count.saturating_add(1);
                    self.send_keyboard_modifiers_values(keyboard, zero);
                    count = count.saturating_add(1);
                }
                if failed.is_some() {
                    break;
                }
                current_phase = Some(phase);
            }
            let time = self.now_ms();
            for (_, _, keyboard) in &targets {
                let serial = self.input.next_serial();
                keyboard.key(serial, time, keycode, wl_keyboard::KeyState::Pressed);
                count = count.saturating_add(1);
            }
            for (_, _, keyboard) in &targets {
                let serial = self.input.next_serial();
                keyboard.key(serial, time, keycode, wl_keyboard::KeyState::Released);
                count = count.saturating_add(1);
            }
        }
        let mut restored = true;
        for (_, _, keyboard) in &targets {
            if self.send_keymap(keyboard) {
                count = count.saturating_add(1);
            } else {
                restored = false;
            }
            self.send_keyboard_modifiers_values(keyboard, restore);
            count = count.saturating_add(1);
        }
        if let Some(error) = failed {
            return Err(error);
        }
        if !restored {
            return Err("keymap restore failed".to_string());
        }
        Ok(count)
    }
}

/*
 * Minimal xdg-shell v3 subset: toplevels, popups, positioners and window
 * geometry. Subsurfaces and decoration negotiation are implemented below.
 */

pub struct XdgWmBaseData;

pub struct XdgSurfaceData {
    pub wl_surface: wl_surface::WlSurface,
    pub wm_base: XdgWmBase,
}

pub struct XdgToplevelData {
    pub wl_surface: wl_surface::WlSurface,
}

pub struct XdgPopupData {
    pub wl_surface: wl_surface::WlSurface,
}

pub struct DecorationManagerData;

pub struct ToplevelDecorationData {
    pub wl_surface: Option<wl_surface::WlSurface>,
}

impl GlobalDispatch<XdgWmBase, (), SessionState> for SessionState {
    fn bind(
        _state: &mut SessionState,
        _dh: &DisplayHandle,
        _client: &Client,
        resource: New<XdgWmBase>,
        _global_data: &(),
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        data_init.init(resource, XdgWmBaseData);
    }
}

impl Dispatch<XdgWmBase, XdgWmBaseData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        wm_base: &XdgWmBase,
        request: xdg_wm_base::Request,
        _data: &XdgWmBaseData,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            xdg_wm_base::Request::Destroy => {}
            xdg_wm_base::Request::CreatePositioner { id } => {
                let positioner = data_init.init(id, ());
                state
                    .positioners
                    .insert(positioner.id(), Positioner::default());
            }
            xdg_wm_base::Request::GetXdgSurface { id, surface } => {
                if get_role(&surface).is_some()
                    || state
                        .xdg_surface_map
                        .values()
                        .any(|surface_id| *surface_id == surface.id())
                {
                    wm_base.post_error(xdg_wm_base::Error::Role, "surface already has a role");
                    return;
                }
                let xdg_surface = data_init.init(
                    id,
                    XdgSurfaceData {
                        wl_surface: surface.clone(),
                        wm_base: wm_base.clone(),
                    },
                );
                state.xdg_surface_map.insert(xdg_surface.id(), surface.id());
            }
            xdg_wm_base::Request::Pong { serial: _ } => {}
            _ => {}
        }
    }
}

impl Dispatch<XdgPositioner, (), SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        positioner: &XdgPositioner,
        request: xdg_positioner::Request,
        _data: &(),
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        if matches!(request, xdg_positioner::Request::Destroy) {
            state.positioners.remove(&positioner.id());
            return;
        }
        let Some(record) = state.positioners.get_mut(&positioner.id()) else {
            return;
        };
        match request {
            xdg_positioner::Request::SetSize { width, height } => {
                if width <= 0 || height <= 0 {
                    positioner.post_error(
                        xdg_positioner::Error::InvalidInput,
                        "positioner size must be positive",
                    );
                    return;
                }
                record.width = width;
                record.height = height;
            }
            xdg_positioner::Request::SetAnchorRect {
                x,
                y,
                width,
                height,
            } => {
                if width < 0 || height < 0 {
                    positioner.post_error(
                        xdg_positioner::Error::InvalidInput,
                        "anchor rect size must be nonnegative",
                    );
                    return;
                }
                record.anchor_x = x;
                record.anchor_y = y;
                record.anchor_width = width;
                record.anchor_height = height;
            }
            xdg_positioner::Request::SetAnchor { anchor } => match anchor {
                WEnum::Value(value) if valid_anchor(value as u32) => record.anchor = value as u32,
                _ => {
                    positioner.post_error(xdg_positioner::Error::InvalidInput, "invalid anchor");
                    record.anchor = ANCHOR_NONE;
                }
            },
            xdg_positioner::Request::SetGravity { gravity } => match gravity {
                WEnum::Value(value) if valid_gravity(value as u32) => record.gravity = value as u32,
                _ => {
                    positioner.post_error(xdg_positioner::Error::InvalidInput, "invalid gravity");
                    record.gravity = GRAVITY_NONE;
                }
            },
            xdg_positioner::Request::SetConstraintAdjustment {
                constraint_adjustment,
            } => match constraint_adjustment {
                WEnum::Value(value) if valid_adjustment(value.bits()) => {
                    record.adjustment = value.bits()
                }
                _ => {
                    positioner.post_error(
                        xdg_positioner::Error::InvalidInput,
                        "invalid constraint adjustment",
                    );
                    record.adjustment = ADJUST_NONE;
                }
            },
            xdg_positioner::Request::SetOffset { x, y } => {
                record.offset_x = x;
                record.offset_y = y;
            }
            xdg_positioner::Request::SetReactive => record.reactive = true,
            xdg_positioner::Request::SetParentSize {
                parent_width,
                parent_height,
            } => record.parent_size = Some((parent_width, parent_height)),
            xdg_positioner::Request::SetParentConfigure { serial } => {
                record.parent_configure = Some(serial)
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        resource: &XdgPositioner,
        _data: &(),
    ) {
        state.positioners.remove(&resource.id());
    }
}

impl Dispatch<XdgSurface, XdgSurfaceData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        xdg_surface: &XdgSurface,
        request: xdg_surface::Request,
        data: &XdgSurfaceData,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        let surface_id = data.wl_surface.id();
        match request {
            xdg_surface::Request::Destroy => {
                if state.xdg_records.remove(&surface_id).is_some() {
                    xdg_surface.post_error(
                        xdg_surface::Error::DefunctRoleObject,
                        "xdg_surface destroyed before its role",
                    );
                }
                state.xdg_surface_map.remove(&xdg_surface.id());
                state.on_xdg_surface_gone(&surface_id);
            }
            xdg_surface::Request::GetToplevel { id } => {
                if state.xdg_records.contains_key(&surface_id)
                    || give_role(&data.wl_surface, "xdg_toplevel").is_err()
                {
                    data.wm_base
                        .post_error(xdg_wm_base::Error::Role, "surface already has a role");
                    return;
                }
                let toplevel = data_init.init(
                    id,
                    XdgToplevelData {
                        wl_surface: data.wl_surface.clone(),
                    },
                );
                let Some(key) = state.surface_keys.get(&surface_id).copied() else {
                    return;
                };
                state.hierarchy_register_toplevel(key);
                state.toplevel_map.insert(toplevel.id(), surface_id.clone());
                state.xdg_records.insert(
                    surface_id,
                    XdgSurfaceRecord {
                        xdg_surface: xdg_surface.clone(),
                        wm_base: data.wm_base.clone(),
                        role_kind: XdgRoleKind::Toplevel,
                        toplevel: Some(toplevel),
                        popup: None,
                        pending_geometry: None,
                        committed_geometry: None,
                        initial_configure_sent: false,
                        serial: 0,
                        acked_serial: None,
                        configured: false,
                        configured_size: None,
                        configured_active: false,
                        configured_fullscreen: 0,
                        configured_tiled: false,
                        pending_mode: 0,
                        wm_base_version: data.wm_base.version(),
                        title: String::new(),
                        app_id: String::new(),
                    },
                );
            }
            xdg_surface::Request::GetPopup {
                id,
                parent,
                positioner,
            } => {
                if state.xdg_records.contains_key(&surface_id)
                    || give_role(&data.wl_surface, "xdg_popup").is_err()
                {
                    data.wm_base
                        .post_error(xdg_wm_base::Error::Role, "surface already has a role");
                    return;
                }
                let parent_key = match parent {
                    Some(parent) => {
                        let Some(parent_surface_id) =
                            state.xdg_surface_map.get(&parent.id()).cloned()
                        else {
                            data.wm_base.post_error(
                                xdg_wm_base::Error::InvalidPopupParent,
                                "popup parent is not a live xdg_surface",
                            );
                            return;
                        };
                        let Some(parent_key) = state.surface_keys.get(&parent_surface_id).copied()
                        else {
                            data.wm_base.post_error(
                                xdg_wm_base::Error::InvalidPopupParent,
                                "popup parent has no surface",
                            );
                            return;
                        };
                        Some(parent_key)
                    }
                    None => None,
                };
                let Some(positioner_state) = state.positioners.get(&positioner.id()).cloned()
                else {
                    data.wm_base
                        .post_error(xdg_wm_base::Error::InvalidPositioner, "invalid positioner");
                    return;
                };
                if !positioner_state.complete() {
                    data.wm_base.post_error(
                        xdg_wm_base::Error::InvalidPositioner,
                        "incomplete positioner",
                    );
                    return;
                }
                let Some(key) = state.surface_keys.get(&surface_id).copied() else {
                    return;
                };
                let registered = match parent_key {
                    Some(parent_key) => {
                        state.hierarchy_register_popup(key, parent_key, positioner_state)
                    }
                    None => state.hierarchy_register_unparented_popup(key, positioner_state),
                };
                if let Err(reason) = registered {
                    let error = if reason.contains("parent") {
                        xdg_wm_base::Error::InvalidPopupParent
                    } else {
                        xdg_wm_base::Error::InvalidSurfaceState
                    };
                    data.wm_base.post_error(error, reason);
                    return;
                }
                let popup = data_init.init(
                    id,
                    XdgPopupData {
                        wl_surface: data.wl_surface.clone(),
                    },
                );
                state.xdg_records.insert(
                    surface_id,
                    XdgSurfaceRecord {
                        xdg_surface: xdg_surface.clone(),
                        wm_base: data.wm_base.clone(),
                        role_kind: XdgRoleKind::Popup,
                        toplevel: None,
                        popup: Some(popup),
                        pending_geometry: None,
                        committed_geometry: None,
                        initial_configure_sent: false,
                        serial: 0,
                        acked_serial: None,
                        configured: false,
                        configured_size: None,
                        configured_active: false,
                        configured_fullscreen: 0,
                        configured_tiled: false,
                        pending_mode: 0,
                        wm_base_version: data.wm_base.version(),
                        title: String::new(),
                        app_id: String::new(),
                    },
                );
                state.bump_state_generation();
            }
            xdg_surface::Request::SetWindowGeometry {
                x,
                y,
                width,
                height,
            } => {
                if let Some(record) = state.xdg_records.get_mut(&surface_id) {
                    if width <= 0 || height <= 0 {
                        xdg_surface.post_error(
                            xdg_surface::Error::InvalidSize,
                            "window geometry width/height must be positive",
                        );
                        return;
                    }
                    record.pending_geometry = Some(WindowGeometry {
                        x,
                        y,
                        width: width as u32,
                        height: height as u32,
                    });
                } else {
                    xdg_surface.post_error(
                        xdg_surface::Error::NotConstructed,
                        "xdg_surface must have a role",
                    );
                }
            }
            xdg_surface::Request::AckConfigure { serial } => {
                let Some(record) = state.xdg_records.get_mut(&surface_id) else {
                    xdg_surface.post_error(
                        xdg_surface::Error::NotConstructed,
                        "xdg_surface must have a role",
                    );
                    return;
                };
                let valid = serial != 0
                    && serial <= record.serial
                    && record.acked_serial.is_none_or(|acked| serial > acked);
                if valid {
                    record.acked_serial = Some(serial);
                    record.configured = true;
                    let is_popup = record.role_kind == XdgRoleKind::Popup;
                    if is_popup {
                        state.handle_popup_ack_configure(&surface_id, serial);
                    }
                } else {
                    xdg_surface.post_error(
                        xdg_surface::Error::InvalidSerial,
                        "invalid configure serial",
                    );
                }
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        resource: &XdgSurface,
        data: &XdgSurfaceData,
    ) {
        let surface_id = data.wl_surface.id();
        state.xdg_surface_map.remove(&resource.id());
        state.xdg_records.remove(&surface_id);
        state.on_xdg_surface_gone(&surface_id);
    }
}

impl Dispatch<XdgToplevel, XdgToplevelData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        _toplevel: &XdgToplevel,
        request: wayland_protocols::xdg::shell::server::xdg_toplevel::Request,
        data: &XdgToplevelData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        // Title and app_id are stored as bounded, control-free labels for the
        // native Omarchy adapter (display only; never executed). Window menu,
        // move/resize and state requests remain accepted but not acted on.
        match request {
            wayland_protocols::xdg::shell::server::xdg_toplevel::Request::SetTitle { title } => {
                let label = bounded_label(&title, MAX_TITLE_BYTES);
                if let Some(record) = state.xdg_records.get_mut(&data.wl_surface.id()) {
                    if record.title != label {
                        record.title = label;
                        state.bump_state_generation();
                    }
                }
            }
            wayland_protocols::xdg::shell::server::xdg_toplevel::Request::SetAppId { app_id } => {
                let label = bounded_label(&app_id, MAX_APP_ID_BYTES);
                if let Some(record) = state.xdg_records.get_mut(&data.wl_surface.id()) {
                    if record.app_id != label {
                        record.app_id = label;
                        state.bump_state_generation();
                    }
                }
            }
            wayland_protocols::xdg::shell::server::xdg_toplevel::Request::SetFullscreen {
                ..
            } => {
                if let Some(key) = state.surface_keys.get(&data.wl_surface.id()).copied() {
                    state.wm_client_set_fullscreen(key, true);
                }
            }
            wayland_protocols::xdg::shell::server::xdg_toplevel::Request::UnsetFullscreen => {
                if let Some(key) = state.surface_keys.get(&data.wl_surface.id()).copied() {
                    state.wm_client_set_fullscreen(key, false);
                }
            }
            wayland_protocols::xdg::shell::server::xdg_toplevel::Request::SetMaximized => {
                if let Some(key) = state.surface_keys.get(&data.wl_surface.id()).copied() {
                    state.wm_client_set_maximized(key, true);
                }
            }
            wayland_protocols::xdg::shell::server::xdg_toplevel::Request::UnsetMaximized => {
                if let Some(key) = state.surface_keys.get(&data.wl_surface.id()).copied() {
                    state.wm_client_set_maximized(key, false);
                }
            }
            wayland_protocols::xdg::shell::server::xdg_toplevel::Request::Destroy => {
                let surface_id = data.wl_surface.id();
                state.xdg_records.remove(&surface_id);
                state.toplevel_map.remove(&_toplevel.id());
                if let Some(decoration) = state.decoration_records.remove(&surface_id) {
                    decoration.decoration.post_error(
                        zxdg_toplevel_decoration_v1::Error::Orphaned,
                        "xdg_toplevel destroyed before its decoration",
                    );
                }
                if let Some(key) = state.surface_keys.get(&surface_id).copied() {
                    state.on_xdg_toplevel_destroy(key);
                }
                state.on_xdg_surface_gone(&surface_id);
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        resource: &XdgToplevel,
        data: &XdgToplevelData,
    ) {
        state.toplevel_map.remove(&resource.id());
        let surface_id = data.wl_surface.id();
        if state.xdg_records.remove(&surface_id).is_some() {
            if let Some(key) = state.surface_keys.get(&surface_id).copied() {
                state.on_xdg_toplevel_destroy(key);
            }
            state.on_xdg_surface_gone(&surface_id);
        }
    }
}

impl Dispatch<XdgPopup, XdgPopupData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        popup_resource: &XdgPopup,
        request: xdg_popup::Request,
        data: &XdgPopupData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        let surface_id = data.wl_surface.id();
        let Some(key) = state.surface_keys.get(&surface_id).copied() else {
            return;
        };
        let Some(wm_base) = state
            .xdg_records
            .get(&surface_id)
            .map(|record| record.wm_base.clone())
        else {
            return;
        };
        match request {
            xdg_popup::Request::Destroy => {
                if !state.popup_is_topmost(key) {
                    wm_base.post_error(
                        xdg_wm_base::Error::NotTheTopmostPopup,
                        "popup destroyed out of order",
                    );
                    return;
                }
                let _ = state.destroy_popup_cleanup(key);
                state.xdg_records.remove(&surface_id);
            }
            xdg_popup::Request::Grab { seat, serial } => {
                if let Err((code, message)) = state.handle_popup_grab(key, seat.id(), serial) {
                    popup_resource.post_error(code, message);
                }
            }
            xdg_popup::Request::Reposition { positioner, token } => {
                if popup_resource.version() < 3 {
                    return;
                }
                let Some(positioner_state) = state.positioners.get(&positioner.id()).cloned()
                else {
                    wm_base.post_error(xdg_wm_base::Error::InvalidPositioner, "invalid positioner");
                    return;
                };
                if !positioner_state.complete() {
                    wm_base.post_error(
                        xdg_wm_base::Error::InvalidPositioner,
                        "incomplete positioner",
                    );
                    return;
                }
                if let Err((error, message)) =
                    state.handle_popup_reposition(key, positioner_state, token)
                {
                    wm_base.post_error(error, message);
                }
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        _resource: &XdgPopup,
        data: &XdgPopupData,
    ) {
        let surface_id = data.wl_surface.id();
        if let Some(record) = state.xdg_records.get_mut(&surface_id) {
            record.popup = None;
        }
    }
}

impl std::fmt::Debug for XdgPopupData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("XdgPopupData")
    }
}

impl std::fmt::Debug for DecorationManagerData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DecorationManagerData")
    }
}

impl std::fmt::Debug for ToplevelDecorationData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ToplevelDecorationData")
    }
}

impl std::fmt::Debug for XdgWmBaseData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("XdgWmBaseData")
    }
}

impl std::fmt::Debug for XdgSurfaceData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("XdgSurfaceData")
    }
}

impl std::fmt::Debug for XdgToplevelData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("XdgToplevelData")
    }
}

impl GlobalDispatch<ZxdgDecorationManagerV1, (), SessionState> for SessionState {
    fn bind(
        _state: &mut SessionState,
        _dh: &DisplayHandle,
        _client: &Client,
        resource: New<ZxdgDecorationManagerV1>,
        _global_data: &(),
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        data_init.init(resource, DecorationManagerData);
    }
}

impl SessionState {
    fn send_decoration_mode(&mut self, surface_id: &ObjectId, mode: u32) {
        let Some(record) = self.decoration_records.get_mut(surface_id) else {
            return;
        };
        if record.last_sent_mode == Some(mode) {
            return;
        }
        record.last_sent_mode = Some(mode);
        let decoration = record.decoration.clone();
        decoration.configure(if mode == 2 {
            zxdg_toplevel_decoration_v1::Mode::ServerSide
        } else {
            zxdg_toplevel_decoration_v1::Mode::ClientSide
        });
    }

    pub(super) fn bump_xdg_configure_serial(&mut self, surface_id: &ObjectId) {
        let Some(record) = self.xdg_records.get_mut(surface_id) else {
            return;
        };
        record.serial = record.serial.wrapping_add(1);
        if record.serial == 0 {
            record.serial = 1;
        }
        record.xdg_surface.configure(record.serial);
    }
}

impl Dispatch<ZxdgDecorationManagerV1, DecorationManagerData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        _manager: &ZxdgDecorationManagerV1,
        request: zxdg_decoration_manager_v1::Request,
        _data: &DecorationManagerData,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            zxdg_decoration_manager_v1::Request::Destroy => {}
            zxdg_decoration_manager_v1::Request::GetToplevelDecoration { id, toplevel } => {
                let wl_surface = toplevel
                    .data::<XdgToplevelData>()
                    .map(|data| data.wl_surface.clone());
                let decoration = data_init.init(
                    id,
                    ToplevelDecorationData {
                        wl_surface: wl_surface.clone(),
                    },
                );
                let Some(surface) = wl_surface else {
                    return;
                };
                let surface_id = surface.id();
                if state.decoration_records.contains_key(&surface_id) {
                    decoration.post_error(
                        zxdg_toplevel_decoration_v1::Error::AlreadyConstructed,
                        "toplevel already has a decoration",
                    );
                    return;
                }
                let has_buffer = with_states(&surface, |states| {
                    let mut cache = states.cached_state.get::<SurfaceAttributes>();
                    matches!(cache.pending().buffer, Some(BufferAssignment::NewBuffer(_)))
                        || matches!(cache.current().buffer, Some(BufferAssignment::NewBuffer(_)))
                });
                let mapped = state
                    .surface_keys
                    .get(&surface_id)
                    .is_some_and(|key| state.core.scene.contains_key(key));
                if has_buffer || mapped {
                    decoration.post_error(
                        zxdg_toplevel_decoration_v1::Error::UnconfiguredBuffer,
                        "toplevel already has a buffer",
                    );
                    return;
                }
                state.decoration_records.insert(
                    surface_id.clone(),
                    DecorationRecord {
                        decoration,
                        last_sent_mode: None,
                        requested_mode: None,
                    },
                );
                state.send_decoration_mode(&surface_id, DECORATION_MODE_SERVER_SIDE);
                state.bump_state_generation();
            }
            _ => {}
        }
    }
}

impl Dispatch<ZxdgToplevelDecorationV1, ToplevelDecorationData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        decoration: &ZxdgToplevelDecorationV1,
        request: zxdg_toplevel_decoration_v1::Request,
        data: &ToplevelDecorationData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        let Some(surface_id) = data.wl_surface.as_ref().map(|surface| surface.id()) else {
            return;
        };
        match request {
            zxdg_toplevel_decoration_v1::Request::Destroy => {
                state.decoration_records.remove(&surface_id);
            }
            zxdg_toplevel_decoration_v1::Request::SetMode { mode } => {
                let mode_value = match mode {
                    WEnum::Value(zxdg_toplevel_decoration_v1::Mode::ClientSide) => 1u32,
                    WEnum::Value(zxdg_toplevel_decoration_v1::Mode::ServerSide) => 2u32,
                    WEnum::Value(_) | WEnum::Unknown(_) => {
                        decoration.post_error(
                            zxdg_toplevel_decoration_v1::Error::InvalidMode,
                            "invalid decoration mode",
                        );
                        return;
                    }
                };
                if let Some(record) = state.decoration_records.get_mut(&surface_id) {
                    record.requested_mode = Some(mode_value);
                }
                // Match the pinned Hyprland policy: compositor-owned
                // decoration is always the effective mode (border ring only,
                // no titlebar); respond deterministically to set_mode.
                state.send_decoration_mode(&surface_id, DECORATION_MODE_SERVER_SIDE);
                if state
                    .xdg_records
                    .get(&surface_id)
                    .is_some_and(|record| record.initial_configure_sent)
                {
                    state.bump_xdg_configure_serial(&surface_id);
                }
            }
            zxdg_toplevel_decoration_v1::Request::UnsetMode => {
                if let Some(record) = state.decoration_records.get_mut(&surface_id) {
                    record.requested_mode = None;
                }
                state.send_decoration_mode(&surface_id, DECORATION_MODE_SERVER_SIDE);
                if state
                    .xdg_records
                    .get(&surface_id)
                    .is_some_and(|record| record.initial_configure_sent)
                {
                    state.bump_xdg_configure_serial(&surface_id);
                }
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        _resource: &ZxdgToplevelDecorationV1,
        data: &ToplevelDecorationData,
    ) {
        if let Some(surface_id) = data.wl_surface.as_ref().map(|surface| surface.id()) {
            state.decoration_records.remove(&surface_id);
        }
    }
}

/*
 * Minimal zwlr_layer_shell_v1 v4 subset (get_popup with a parent-NULL
 * xdg_popup; no exclusive-edge v5).
 */

pub struct LayerShellData;

pub struct LayerSurfaceData {
    pub wl_surface: wl_surface::WlSurface,
    pub shell: ZwlrLayerShellV1,
}

impl std::fmt::Debug for LayerShellData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LayerShellData")
    }
}

impl std::fmt::Debug for LayerSurfaceData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LayerSurfaceData")
    }
}

impl GlobalDispatch<ZwlrLayerShellV1, (), SessionState> for SessionState {
    fn bind(
        _state: &mut SessionState,
        _dh: &DisplayHandle,
        _client: &Client,
        resource: New<ZwlrLayerShellV1>,
        _global_data: &(),
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        data_init.init(resource, LayerShellData);
    }
}

fn layer_from_wenum(value: WEnum<zwlr_layer_shell_v1::Layer>) -> Option<LayerKind> {
    match value {
        WEnum::Value(zwlr_layer_shell_v1::Layer::Background) => Some(LayerKind::Background),
        WEnum::Value(zwlr_layer_shell_v1::Layer::Bottom) => Some(LayerKind::Bottom),
        WEnum::Value(zwlr_layer_shell_v1::Layer::Top) => Some(LayerKind::Top),
        WEnum::Value(zwlr_layer_shell_v1::Layer::Overlay) => Some(LayerKind::Overlay),
        WEnum::Value(_) | WEnum::Unknown(_) => None,
    }
}

impl Dispatch<ZwlrLayerShellV1, LayerShellData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        shell: &ZwlrLayerShellV1,
        request: zwlr_layer_shell_v1::Request,
        _data: &LayerShellData,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            zwlr_layer_shell_v1::Request::GetLayerSurface {
                id,
                surface,
                output: _,
                layer,
                namespace,
            } => {
                let Some(kind) = layer_from_wenum(layer) else {
                    shell.post_error(zwlr_layer_shell_v1::Error::InvalidLayer, "invalid layer");
                    return;
                };
                let has_buffer = with_states(&surface, |states| {
                    let mut cache = states.cached_state.get::<SurfaceAttributes>();
                    matches!(
                        cache.pending().buffer,
                        Some(smithay::wayland::compositor::BufferAssignment::NewBuffer(_))
                    ) || matches!(
                        cache.current().buffer,
                        Some(smithay::wayland::compositor::BufferAssignment::NewBuffer(_))
                    )
                });
                let committed = state
                    .surface_keys
                    .get(&surface.id())
                    .is_some_and(|key| state.committed_surfaces.contains(key));
                if has_buffer || committed {
                    shell.post_error(
                        zwlr_layer_shell_v1::Error::AlreadyConstructed,
                        "wl_surface already has a buffer attached or committed",
                    );
                    return;
                }
                if get_role(&surface).is_some()
                    || give_role(&surface, "zwlr_layer_surface_v1").is_err()
                {
                    shell.post_error(
                        zwlr_layer_shell_v1::Error::Role,
                        "surface already has a role",
                    );
                    return;
                }
                let layer_surface = data_init.init(
                    id,
                    LayerSurfaceData {
                        wl_surface: surface.clone(),
                        shell: shell.clone(),
                    },
                );
                if namespace.len() > MAX_NAMESPACE_LEN {
                    layer_surface.post_error(
                        zwlr_layer_surface_v1::Error::InvalidSurfaceState,
                        "layer surface namespace too long",
                    );
                    return;
                }
                if state.layer_records.len() >= MAX_LAYER_SURFACES {
                    layer_surface.post_error(
                        zwlr_layer_surface_v1::Error::InvalidSurfaceState,
                        "layer surface limit reached",
                    );
                    return;
                }
                let Some(key) = state.surface_keys.get(&surface.id()).copied() else {
                    return;
                };
                let initial = LayerState {
                    layer: kind,
                    ..LayerState::default()
                };
                if state.layer_stack.insert(key, &namespace, initial).is_err() {
                    layer_surface.post_error(
                        zwlr_layer_surface_v1::Error::InvalidSurfaceState,
                        "layer surface limit reached",
                    );
                    return;
                }
                state.layer_records.insert(
                    surface.id(),
                    LayerSurfaceRecord {
                        layer_surface,
                        initial_layer: kind,
                        pending: initial,
                        applied: initial,
                        serial: 0,
                        acked_serial: None,
                        initial_configure_sent: false,
                        configured: false,
                        configured_size: None,
                        mapped: false,
                    },
                );
                state.bump_state_generation();
            }
            zwlr_layer_shell_v1::Request::Destroy => {}
            _ => {}
        }
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, LayerSurfaceData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        layer_surface: &ZwlrLayerSurfaceV1,
        request: zwlr_layer_surface_v1::Request,
        data: &LayerSurfaceData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        let surface_id = data.wl_surface.id();
        match request {
            zwlr_layer_surface_v1::Request::SetSize { width, height } => {
                if width > MAX_SURFACE_DIM || height > MAX_SURFACE_DIM {
                    layer_surface.post_error(
                        zwlr_layer_surface_v1::Error::InvalidSize,
                        "requested size over limit",
                    );
                    return;
                }
                if let Some(record) = state.layer_records.get_mut(&surface_id) {
                    record.pending.width = width;
                    record.pending.height = height;
                }
            }
            zwlr_layer_surface_v1::Request::SetAnchor { anchor } => {
                let parsed = match anchor {
                    WEnum::Value(anchor) => Anchor::from_bits(anchor.bits()),
                    WEnum::Unknown(value) => Anchor::from_bits(value),
                };
                match parsed {
                    Some(anchor) => {
                        if let Some(record) = state.layer_records.get_mut(&surface_id) {
                            record.pending.anchor = anchor;
                        }
                    }
                    None => {
                        layer_surface.post_error(
                            zwlr_layer_surface_v1::Error::InvalidAnchor,
                            "invalid anchor bitfield",
                        );
                    }
                }
            }
            zwlr_layer_surface_v1::Request::SetExclusiveZone { zone } => {
                if !(-1..=MAX_EXCLUSIVE_ZONE).contains(&zone) {
                    layer_surface.post_error(
                        zwlr_layer_surface_v1::Error::InvalidSize,
                        "exclusive zone out of range",
                    );
                    return;
                }
                if let Some(record) = state.layer_records.get_mut(&surface_id) {
                    record.pending.exclusive_zone = zone;
                }
            }
            zwlr_layer_surface_v1::Request::SetMargin {
                top,
                right,
                bottom,
                left,
            } => {
                for margin in [top, right, bottom, left] {
                    if !(-MAX_MARGIN..=MAX_MARGIN).contains(&margin) {
                        layer_surface.post_error(
                            zwlr_layer_surface_v1::Error::InvalidSize,
                            "margin out of range",
                        );
                        return;
                    }
                }
                if let Some(record) = state.layer_records.get_mut(&surface_id) {
                    record.pending.margin = Margins {
                        top,
                        right,
                        bottom,
                        left,
                    };
                }
            }
            zwlr_layer_surface_v1::Request::SetKeyboardInteractivity {
                keyboard_interactivity,
            } => {
                let parsed = match keyboard_interactivity {
                    WEnum::Value(zwlr_layer_surface_v1::KeyboardInteractivity::None) => {
                        Some(KeyboardInteractivity::None)
                    }
                    WEnum::Value(zwlr_layer_surface_v1::KeyboardInteractivity::Exclusive) => {
                        Some(KeyboardInteractivity::Exclusive)
                    }
                    WEnum::Value(zwlr_layer_surface_v1::KeyboardInteractivity::OnDemand)
                        if layer_surface.version() >= 4 =>
                    {
                        Some(KeyboardInteractivity::OnDemand)
                    }
                    WEnum::Value(_) | WEnum::Unknown(_) => None,
                };
                match parsed {
                    Some(parsed) => {
                        if let Some(record) = state.layer_records.get_mut(&surface_id) {
                            record.pending.keyboard_interactivity = parsed;
                        }
                    }
                    None => {
                        layer_surface.post_error(
                            zwlr_layer_surface_v1::Error::InvalidKeyboardInteractivity,
                            "invalid keyboard interactivity",
                        );
                    }
                }
            }
            zwlr_layer_surface_v1::Request::SetLayer { layer } => {
                let Some(parsed) = layer_from_wenum(layer) else {
                    data.shell
                        .post_error(zwlr_layer_shell_v1::Error::InvalidLayer, "invalid layer");
                    return;
                };
                if let Some(record) = state.layer_records.get_mut(&surface_id) {
                    record.pending.layer = parsed;
                }
            }
            zwlr_layer_surface_v1::Request::GetPopup { popup } => {
                let Some(layer_key) = state.surface_keys.get(&surface_id).copied() else {
                    layer_surface.post_error(
                        zwlr_layer_surface_v1::Error::InvalidSurfaceState,
                        "layer surface is not registered",
                    );
                    return;
                };
                if !state.layer_records.contains_key(&surface_id) {
                    layer_surface.post_error(
                        zwlr_layer_surface_v1::Error::InvalidSurfaceState,
                        "layer surface is not live",
                    );
                    return;
                }
                let Some(popup_surface_id) = popup
                    .data::<XdgPopupData>()
                    .map(|data| data.wl_surface.id())
                else {
                    layer_surface.post_error(
                        zwlr_layer_surface_v1::Error::InvalidSurfaceState,
                        "popup resource is not live",
                    );
                    return;
                };
                let Some(popup_key) = state.surface_keys.get(&popup_surface_id).copied() else {
                    layer_surface.post_error(
                        zwlr_layer_surface_v1::Error::InvalidSurfaceState,
                        "popup surface is not registered",
                    );
                    return;
                };
                let Some(popup_record) = state.xdg_records.get(&popup_surface_id) else {
                    layer_surface.post_error(
                        zwlr_layer_surface_v1::Error::InvalidSurfaceState,
                        "popup xdg_surface is not live",
                    );
                    return;
                };
                if popup_record.role_kind != XdgRoleKind::Popup
                    || popup_record.popup.as_ref().map(|p| p.id()) != Some(popup.id())
                {
                    layer_surface.post_error(
                        zwlr_layer_surface_v1::Error::InvalidSurfaceState,
                        "not a live xdg_popup for this surface",
                    );
                    return;
                }
                if popup_key.connection != layer_key.connection || popup_key == layer_key {
                    layer_surface.post_error(
                        zwlr_layer_surface_v1::Error::InvalidSurfaceState,
                        "popup belongs to another client",
                    );
                    return;
                }
                if popup_record.initial_configure_sent
                    || popup_record.configured
                    || state.committed_surfaces.contains(&popup_key)
                {
                    layer_surface.post_error(
                        zwlr_layer_surface_v1::Error::InvalidSurfaceState,
                        "popup was already committed",
                    );
                    return;
                }
                let Some(node) = state.hierarchy.nodes.get(&popup_key) else {
                    layer_surface.post_error(
                        zwlr_layer_surface_v1::Error::InvalidSurfaceState,
                        "popup hierarchy node is not live",
                    );
                    return;
                };
                let super::surface::NodeRole::Popup(popup_state) = &node.role else {
                    layer_surface.post_error(
                        zwlr_layer_surface_v1::Error::InvalidSurfaceState,
                        "surface is not an xdg_popup",
                    );
                    return;
                };
                if node.parent.is_some() {
                    layer_surface.post_error(
                        zwlr_layer_surface_v1::Error::InvalidSurfaceState,
                        "popup already has a parent",
                    );
                    return;
                }
                if popup_state.dismissed || node.mapped {
                    layer_surface.post_error(
                        zwlr_layer_surface_v1::Error::InvalidSurfaceState,
                        "popup cannot be attached",
                    );
                    return;
                }
                if let Err(reason) = state.ensure_layer_hierarchy_root(layer_key) {
                    layer_surface
                        .post_error(zwlr_layer_surface_v1::Error::InvalidSurfaceState, reason);
                    return;
                }
                if let Err(reason) = state.hierarchy.attach_popup_parent(popup_key, layer_key) {
                    layer_surface
                        .post_error(zwlr_layer_surface_v1::Error::InvalidSurfaceState, reason);
                    return;
                }
                state.bump_state_generation();
            }
            zwlr_layer_surface_v1::Request::AckConfigure { serial } => {
                let Some(record) = state.layer_records.get_mut(&surface_id) else {
                    return;
                };
                let valid = serial != 0
                    && record.initial_configure_sent
                    && serial <= record.serial
                    && record.acked_serial.is_none_or(|acked| serial > acked);
                if valid {
                    record.acked_serial = Some(serial);
                    record.configured = true;
                } else {
                    if let Some(record) = state.layer_records.get(&surface_id) {
                        record.layer_surface.post_error(
                            zwlr_layer_surface_v1::Error::InvalidSurfaceState,
                            "invalid configure serial",
                        );
                    }
                }
            }
            zwlr_layer_surface_v1::Request::Destroy => {
                state.remove_layer_record_by_surface_id(&surface_id);
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        _resource: &ZwlrLayerSurfaceV1,
        data: &LayerSurfaceData,
    ) {
        state.remove_layer_record_by_surface_id(&data.wl_surface.id());
    }
}

/*
 * Minimal ext-session-lock-v1 (version 1) implementation. All lock state is
 * authority-owned; see docs/contracts.md §25.
 */

pub struct SessionLockManagerData;

pub struct SessionLockObjectData {
    pub connection: ConnectionId,
    pub rejected: bool,
}

pub struct SessionLockSurfaceData {
    pub wl_surface: wl_surface::WlSurface,
    pub connection: ConnectionId,
    pub output: u32,
}

impl std::fmt::Debug for SessionLockManagerData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SessionLockManagerData")
    }
}

impl std::fmt::Debug for SessionLockObjectData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "SessionLockObjectData(conn={}, rejected={})",
            self.connection.0, self.rejected
        )
    }
}

impl std::fmt::Debug for SessionLockSurfaceData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "SessionLockSurfaceData(conn={}, output={})",
            self.connection.0, self.output
        )
    }
}

pub(super) fn create_session_lock_global(dh: &DisplayHandle) {
    let _ = dh.create_global::<SessionState, ExtSessionLockManagerV1, ()>(1, ());
}

impl GlobalDispatch<ExtSessionLockManagerV1, (), SessionState> for SessionState {
    fn bind(
        _state: &mut SessionState,
        _dh: &DisplayHandle,
        _client: &Client,
        resource: New<ExtSessionLockManagerV1>,
        _global_data: &(),
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        data_init.init(resource, SessionLockManagerData);
    }
}

impl Dispatch<ExtSessionLockManagerV1, SessionLockManagerData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        client: &Client,
        _manager: &ExtSessionLockManagerV1,
        request: wayland_protocols::ext::session_lock::v1::server::ext_session_lock_manager_v1::Request,
        _data: &SessionLockManagerData,
        dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            wayland_protocols::ext::session_lock::v1::server::ext_session_lock_manager_v1::Request::Destroy => {}
            wayland_protocols::ext::session_lock::v1::server::ext_session_lock_manager_v1::Request::Lock { id } => {
                let (connection, channel_trusted) = client
                    .get_data::<PikesClientData>()
                    .map(|data| (data.connection, data.trusted_locker_channel))
                    .unwrap_or((ConnectionId(0), false));
                let (pid, uid) = match client.get_credentials(dh) {
                    Ok(cred) => (cred.pid, cred.uid),
                    Err(_) => (0, u32::MAX),
                };
                let decision =
                    state.lock_request_decision(channel_trusted, pid, uid, connection);
                match decision {
                    LockRequestDecision::AcceptNew => {
                        let lock = data_init.init(
                            id,
                            SessionLockObjectData {
                                connection,
                                rejected: false,
                            },
                        );
                        state.begin_session_lock(&lock, connection);
                    }
                    LockRequestDecision::AcceptTakeover => {
                        let lock = data_init.init(
                            id,
                            SessionLockObjectData {
                                connection,
                                rejected: false,
                            },
                        );
                        state.begin_takeover_lock(&lock, connection);
                    }
                    decision => {
                        let lock = data_init.init(
                            id,
                            SessionLockObjectData {
                                connection,
                                rejected: true,
                            },
                        );
                        lock.finished();
                        state.reject_lock_request(connection, decision);
                    }
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtSessionLockV1, SessionLockObjectData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        lock: &ExtSessionLockV1,
        request: wayland_protocols::ext::session_lock::v1::server::ext_session_lock_v1::Request,
        data: &SessionLockObjectData,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            wayland_protocols::ext::session_lock::v1::server::ext_session_lock_v1::Request::Destroy => {
                if !data.rejected {
                    if let Some((code, message)) =
                        state.request_lock_destroy(&lock.id(), data.connection)
                    {
                        lock.post_error(code, message);
                    }
                }
            }
            wayland_protocols::ext::session_lock::v1::server::ext_session_lock_v1::Request::GetLockSurface {
                id,
                surface,
                output,
            } => {
                if data.rejected || !state.lock_owner_object_is(&lock.id()) {
                    lock.post_error(
                        ext_session_lock_v1::Error::InvalidUnlock,
                        "session lock is not active",
                    );
                    return;
                }
                if !output.is_alive() {
                    lock.post_error(
                        ext_session_lock_v1::Error::InvalidDestroy,
                        "unknown or dead wl_output",
                    );
                    return;
                }
                let has_buffer = with_states(&surface, |states| {
                    let mut cache = states.cached_state.get::<SurfaceAttributes>();
                    matches!(
                        cache.pending().buffer,
                        Some(smithay::wayland::compositor::BufferAssignment::NewBuffer(_))
                    ) || matches!(
                        cache.current().buffer,
                        Some(smithay::wayland::compositor::BufferAssignment::NewBuffer(_))
                    )
                });
                let committed = state
                    .surface_keys
                    .get(&surface.id())
                    .is_some_and(|key| state.committed_surfaces.contains(key));
                if has_buffer || committed {
                    lock.post_error(
                        ext_session_lock_v1::Error::AlreadyConstructed,
                        "wl_surface already has a buffer attached or committed",
                    );
                    return;
                }
                if get_role(&surface).is_some()
                    || give_role(&surface, "ext_session_lock_surface_v1").is_err()
                {
                    lock.post_error(
                        ext_session_lock_v1::Error::Role,
                        "wl_surface already has a role",
                    );
                    return;
                }
                let Some(slot) = crate::core::lock::output_slot_for_index(0) else {
                    lock.post_error(
                        ext_session_lock_v1::Error::InvalidDestroy,
                        "no output slot",
                    );
                    return;
                };
                if state.lock_outputs_contains(slot) {
                    lock.post_error(
                        ext_session_lock_v1::Error::DuplicateOutput,
                        "output already has a lock surface",
                    );
                    return;
                }
                if state.lock_surface_limit_reached() {
                    lock.post_error(
                        ext_session_lock_v1::Error::InvalidUnlock,
                        "lock surface limit reached",
                    );
                    return;
                }
                let lock_surface = data_init.init(
                    id,
                    SessionLockSurfaceData {
                        wl_surface: surface.clone(),
                        connection: data.connection,
                        output: slot,
                    },
                );
                if let Err(message) =
                    state.register_lock_surface(lock_surface.clone(), surface, data.connection, slot)
                {
                    lock_surface.post_error(
                        ext_session_lock_surface_v1::Error::CommitBeforeFirstAck,
                        &message,
                    );
                    lock.post_error(ext_session_lock_v1::Error::InvalidUnlock, &message);
                }
            }
            wayland_protocols::ext::session_lock::v1::server::ext_session_lock_v1::Request::UnlockAndDestroy => {
                if let Err((code, message)) =
                    state.unlock_session_lock(&lock.id(), data.connection)
                {
                    lock.post_error(code, message);
                }
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        resource: &ExtSessionLockV1,
        data: &SessionLockObjectData,
    ) {
        if !data.rejected {
            state.lock_object_destroyed(&resource.id(), data.connection);
        }
    }
}

impl Dispatch<ExtSessionLockSurfaceV1, SessionLockSurfaceData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        _lock_surface: &ExtSessionLockSurfaceV1,
        request: wayland_protocols::ext::session_lock::v1::server::ext_session_lock_surface_v1::Request,
        data: &SessionLockSurfaceData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        let surface_id = data.wl_surface.id();
        match request {
            wayland_protocols::ext::session_lock::v1::server::ext_session_lock_surface_v1::Request::Destroy => {
                state.drop_lock_surface_by_surface_id(&surface_id, false);
            }
            wayland_protocols::ext::session_lock::v1::server::ext_session_lock_surface_v1::Request::AckConfigure { serial } => {
                match state.lock_surface_ack_configure(&surface_id, serial) {
                    Ok(()) => {}
                    Err(_) => state.lock_surface_protocol_error(
                        &surface_id,
                        ext_session_lock_surface_v1::Error::InvalidSerial,
                        "invalid configure serial",
                    ),
                }
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        _resource: &ExtSessionLockSurfaceV1,
        data: &SessionLockSurfaceData,
    ) {
        state.lock_surface_destroyed(&data.wl_surface.id());
    }
}

impl SessionState {
    fn subsurface_reorder(
        &mut self,
        subsurface: &wl_subsurface::WlSubsurface,
        data: &SubsurfaceUserData,
        sibling: &wl_surface::WlSurface,
        above: bool,
    ) {
        let Some(child_key) = self.surface_keys.get(&data.surface().id()).copied() else {
            return;
        };
        let Some(parent_surface) = get_parent(data.surface()) else {
            return;
        };
        let Some(parent_key) = self.surface_keys.get(&parent_surface.id()).copied() else {
            return;
        };
        let Some(sibling_key) = self.surface_keys.get(&sibling.id()).copied() else {
            subsurface.post_error(
                wl_subsurface::Error::BadSurface,
                "provided surface is not a sibling or parent",
            );
            return;
        };
        if let Err(reason) =
            self.hierarchy
                .reorder_subsurface(child_key, sibling_key, parent_key, above)
        {
            subsurface.post_error(wl_subsurface::Error::BadSurface, reason);
        }
    }
}

impl Dispatch<wl_subcompositor::WlSubcompositor, (), SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        client: &Client,
        subcompositor: &wl_subcompositor::WlSubcompositor,
        request: wl_subcompositor::Request,
        data: &(),
        dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        if let wl_subcompositor::Request::GetSubsurface {
            surface, parent, ..
        } = &request
        {
            if surface.id() == parent.id() {
                subcompositor.post_error(
                    wl_subcompositor::Error::BadParent,
                    "subsurface parent equals child",
                );
                return;
            }
            let mut ancestor = Some(parent.clone());
            while let Some(current) = ancestor {
                if current.id() == surface.id() {
                    subcompositor.post_error(
                        wl_subcompositor::Error::BadParent,
                        "subsurface parent is a descendant",
                    );
                    return;
                }
                ancestor = get_parent(&current);
            }
            if let Some(parent_key) = state.surface_keys.get(&parent.id()).copied() {
                let limit_hit = match state.hierarchy.nodes.get(&parent_key) {
                    Some(node) => {
                        node.sub_children.len() >= crate::session::surface::MAX_HIERARCHY_CHILDREN
                            || state.hierarchy.nodes.len()
                                >= crate::session::surface::MAX_HIERARCHY_NODES
                    }
                    None => {
                        state.hierarchy.nodes.len() + state.hierarchy.pending_len()
                            >= crate::session::surface::MAX_HIERARCHY_NODES
                    }
                };
                if limit_hit {
                    subcompositor.post_error(
                        wl_subcompositor::Error::BadSurface,
                        "subsurface hierarchy limit reached",
                    );
                    return;
                }
            }
        }
        <CompositorState as Dispatch<wl_subcompositor::WlSubcompositor, (), SessionState>>::request(
            state,
            client,
            subcompositor,
            request,
            data,
            dh,
            data_init,
        );
    }
}

impl Dispatch<wl_subsurface::WlSubsurface, SubsurfaceUserData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        client: &Client,
        subsurface: &wl_subsurface::WlSubsurface,
        request: wl_subsurface::Request,
        data: &SubsurfaceUserData,
        dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            wl_subsurface::Request::PlaceAbove { sibling } => {
                state.subsurface_reorder(subsurface, data, &sibling, true);
            }
            wl_subsurface::Request::PlaceBelow { sibling } => {
                state.subsurface_reorder(subsurface, data, &sibling, false);
            }
            other => {
                <CompositorState as Dispatch<
                    wl_subsurface::WlSubsurface,
                    SubsurfaceUserData,
                    SessionState,
                >>::request(state, client, subsurface, other, data, dh, data_init);
            }
        }
    }

    fn destroyed(
        state: &mut SessionState,
        client_id: smithay::reexports::wayland_server::backend::ClientId,
        resource: &wl_subsurface::WlSubsurface,
        data: &SubsurfaceUserData,
    ) {
        <CompositorState as Dispatch<
            wl_subsurface::WlSubsurface,
            SubsurfaceUserData,
            SessionState,
        >>::destroyed(state, client_id, resource, data);
        if let Some(key) = state.surface_keys.get(&data.surface().id()).copied() {
            state.on_subsurface_gone(key);
        }
    }
}

impl Dispatch<wl_region::WlRegion, RegionUserData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        client: &Client,
        region: &wl_region::WlRegion,
        request: wl_region::Request,
        data: &RegionUserData,
        dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        match &request {
            wl_region::Request::Add { width, height, .. }
            | wl_region::Request::Subtract { width, height, .. } => {
                if *width <= 0 || *height <= 0 {
                    return;
                }
                let stored = get_region_attributes(region).rects.len();
                if stored > MAX_INPUT_REGION_RECTS {
                    return;
                }
                if stored == MAX_INPUT_REGION_RECTS {
                    state.set_last_error("input region overflow: fail-closed");
                }
            }
            _ => {}
        }
        <CompositorState as Dispatch<wl_region::WlRegion, RegionUserData, SessionState>>::request(
            state, client, region, request, data, dh, data_init,
        );
    }
}

smithay::reexports::wayland_server::delegate_global_dispatch!(SessionState: [wl_compositor::WlCompositor: ()] => CompositorState);
smithay::reexports::wayland_server::delegate_dispatch!(SessionState: [wl_compositor::WlCompositor: ()] => CompositorState);
smithay::reexports::wayland_server::delegate_dispatch!(SessionState: [wl_surface::WlSurface: SurfaceUserData] => CompositorState);
smithay::reexports::wayland_server::delegate_dispatch!(SessionState: [wl_callback::WlCallback: ()] => CompositorState);
smithay::reexports::wayland_server::delegate_global_dispatch!(SessionState: [wl_subcompositor::WlSubcompositor: ()] => CompositorState);
smithay::delegate_shm!(SessionState);
smithay::delegate_output!(SessionState);
