//! Wayland protocol handler wiring for the session authority.
//!
//! Smithay provides wl_compositor/wl_surface, wl_shm and wl_output semantics.
//! The minimal xdg-shell subset (xdg_wm_base v1, xdg_surface, xdg_toplevel)
//! is implemented directly with wayland-protocols. The M1 headless seat
//! (`wl_seat` v5 with keyboard and pointer only) is implemented directly with
//! wayland-server types; input focus, serials and event delivery are owned by
//! the session authority and survive presentation-worker replacement.

use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;

use rustix::fs::{fcntl_add_seals, ftruncate, memfd_create, MemfdFlags, SealFlags};
use smithay::output::Output;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::{
    wl_buffer, wl_keyboard, wl_output, wl_pointer, wl_seat, wl_surface, wl_touch,
};
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    give_role, CompositorClientState, CompositorHandler, CompositorState,
};
use smithay::wayland::output::OutputHandler;
use smithay::wayland::shm::{ShmHandler, ShmState};
use wayland_protocols::xdg::shell::server::xdg_positioner::{self, XdgPositioner};
use wayland_protocols::xdg::shell::server::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel;
use wayland_protocols::xdg::shell::server::xdg_wm_base::{self, XdgWmBase};

use super::{PikesClientData, SessionState, XdgSurfaceRecord};
use crate::core::input::{InputDelta, InputRect, InputResult, InputState, Modifiers};
use crate::core::journal::{JournalEvent, SeatEventKind};
use crate::core::{ConnectionId, Layer, SurfaceKey};

/// Advertised `wl_seat` version. Version 5 covers `wl_seat.name` (v2),
/// `wl_seat.release` (v5), `wl_keyboard.release` (v3), `wl_keyboard.repeat_info`
/// (v4), `wl_pointer.release` (v3) and `wl_pointer.frame` (v5). Touch is
/// deliberately not advertised; there is no `wl_touch` capability.
pub(super) const SEAT_VERSION: u32 = 5;

/// Synthetic single-seat identifier, not backed by a physical device.
const SEAT_NAME: &str = "pikes-seat0";
const SEAT_REPEAT_RATE: i32 = 25;
const SEAT_REPEAT_DELAY: i32 = 600;
/// Bound on tracked keyboard/pointer protocol objects per client connection.
const MAX_SEAT_OBJECTS_PER_CONNECTION: usize = 16;

/// Minimal self-contained XKB keymap text. It intentionally covers only a small
/// fixed evdev key subset (`ESC`, `1..3`, `a`, `b`, `space`) and does not load
/// any system XKB layout database. It is sent as `XKB_V1` (NUL terminated) over
/// a sealed memfd. No client-side XKB library is linked by Pikes.
const MINIMAL_KEYMAP_TEXT: &str = "\
xkb_keymap {
xkb_keycodes \"pikes\" {
    minimum = 8;
    maximum = 255;
    <ESC> = 9;
    <AE01> = 10;
    <AE02> = 11;
    <AE03> = 12;
    <AB01> = 38;
    <AB02> = 56;
    <SPCE> = 65;
};
xkb_types \"pikes\" {
    type \"ONE_LEVEL\" {
        modifiers = None;
        map[None] = Level1;
        level_name[Level1] = \"Any\";
    };
    type \"TWO_LEVEL\" {
        modifiers = Shift;
        map[Shift] = Level2;
        level_name[Level1] = \"Base\";
        level_name[Level2] = \"Shift\";
    };
};
xkb_compatibility \"pikes\" {
    interpret Any + Any {
        action = NoAction();
    };
};
xkb_symbols \"pikes\" {
    key <ESC> { type[Group1] = \"ONE_LEVEL\", [ Escape ] };
    key <AE01> { type[Group1] = \"TWO_LEVEL\", [ 1, exclam ] };
    key <AE02> { type[Group1] = \"TWO_LEVEL\", [ 2, at ] };
    key <AE03> { type[Group1] = \"TWO_LEVEL\", [ 3, numbersign ] };
    key <AB01> { type[Group1] = \"TWO_LEVEL\", [ a, A ] };
    key <AB02> { type[Group1] = \"TWO_LEVEL\", [ b, B ] };
    key <SPCE> { type[Group1] = \"ONE_LEVEL\", [ space ] };
};
};
";

/// Authority-owned keyboard protocol object metadata.
pub(crate) struct KeyboardRecord {
    pub id: ObjectId,
    pub connection: ConnectionId,
    pub keyboard: wl_keyboard::WlKeyboard,
}

/// Authority-owned pointer protocol object metadata. `enter_serial` is the
/// latest `wl_pointer.enter` serial sent to this object (0 when unfocused) and
/// gates `wl_pointer.set_cursor` as required by the protocol.
pub(crate) struct PointerRecord {
    pub id: ObjectId,
    pub connection: ConnectionId,
    pub pointer: wl_pointer::WlPointer,
    pub enter_serial: u32,
}

pub struct SeatData {
    connection: ConnectionId,
}

pub struct KeyboardData;

pub struct PointerData;

impl std::fmt::Debug for SeatData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SeatData(conn={})", self.connection.0)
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
        let seat = data_init.init(resource, SeatData { connection });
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

impl Dispatch<wl_seat::WlSeat, SeatData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        seat: &wl_seat::WlSeat,
        request: wl_seat::Request,
        data: &SeatData,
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
                    pointer: pointer.clone(),
                    enter_serial: 0,
                });
                state.record_journal(JournalEvent::SeatLifecycle {
                    event: SeatEventKind::PointerGet,
                    count: state.pointers.len() as u32,
                });
                state.sync_new_pointer(&pointer, data.connection);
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
                    keyboard: keyboard.clone(),
                });
                state.record_journal(JournalEvent::SeatLifecycle {
                    event: SeatEventKind::KeyboardGet,
                    count: state.keyboards.len() as u32,
                });
                state.sync_new_keyboard(&keyboard, data.connection);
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
        _resource: &wl_seat::WlSeat,
        _data: &SeatData,
    ) {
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

impl SessionState {
    fn live_surface(&self, key: SurfaceKey) -> Option<wl_surface::WlSurface> {
        let surface = self.surfaces.get(&key)?.clone();
        surface.is_alive().then_some(surface)
    }

    fn keys_array(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.input.keys_down().len() * 4);
        for key in self.input.keys_down() {
            bytes.extend_from_slice(&key.to_ne_bytes());
        }
        bytes
    }

    fn keyboard_targets(&self, connection: ConnectionId) -> Vec<wl_keyboard::WlKeyboard> {
        self.keyboards
            .iter()
            .filter(|record| record.connection == connection)
            .map(|record| record.keyboard.clone())
            .collect()
    }

    fn pointer_targets(&self, connection: ConnectionId) -> Vec<(ObjectId, wl_pointer::WlPointer)> {
        self.pointers
            .iter()
            .filter(|record| record.connection == connection)
            .map(|record| (record.id.clone(), record.pointer.clone()))
            .collect()
    }

    fn send_keymap(&mut self, keyboard: &wl_keyboard::WlKeyboard) {
        match keymap_memfd() {
            Ok((file, size)) => {
                keyboard.keymap(wl_keyboard::KeymapFormat::XkbV1, file.as_fd(), size);
            }
            Err(e) => self.set_last_error(format!("keymap memfd: {e}")),
        }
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

    fn sync_new_keyboard(&mut self, keyboard: &wl_keyboard::WlKeyboard, connection: ConnectionId) {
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
        let keys = self.keys_array();
        keyboard.enter(serial, &surface, keys);
        self.send_keyboard_modifiers(keyboard);
    }

    fn sync_new_pointer(&mut self, pointer: &wl_pointer::WlPointer, connection: ConnectionId) {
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
        let any_change = delta.keyboard_changed() || delta.pointer_changed();
        let focus_changed = delta.keyboard_leave.is_some()
            || delta.keyboard_enter.is_some()
            || delta.pointer_leave.is_some()
            || delta.pointer_enter.is_some();
        if any_change {
            self.bump_state_generation();
        }
        if let Some(old) = delta.keyboard_leave {
            let targets = self.keyboard_targets(old.connection);
            if let Some(surface) = self.live_surface(old) {
                for keyboard in targets {
                    let serial = self.input.next_serial();
                    keyboard.leave(serial, &surface);
                }
            }
        }
        if let Some(new) = delta.keyboard_enter {
            let targets = self.keyboard_targets(new.connection);
            if let Some(surface) = self.live_surface(new) {
                for keyboard in targets {
                    let serial = self.input.next_serial();
                    let keys = self.keys_array();
                    keyboard.enter(serial, &surface, keys);
                    self.send_keyboard_modifiers(&keyboard);
                }
            }
        }
        if let Some(old) = delta.pointer_leave {
            let targets = self.pointer_targets(old.connection);
            let surface = self.live_surface(old);
            let mut sent_leave = false;
            for (_, pointer) in &targets {
                if let Some(surface) = &surface {
                    let serial = self.input.next_serial();
                    pointer.leave(serial, surface);
                    sent_leave = true;
                }
            }
            if sent_leave {
                for (_, pointer) in &targets {
                    if pointer.version() >= 5 {
                        pointer.frame();
                    }
                }
            }
            for (id, _) in &targets {
                if let Some(record) = self.pointers.iter_mut().find(|record| &record.id == id) {
                    record.enter_serial = 0;
                }
            }
        }
        if let Some(new) = delta.pointer_enter {
            let targets = self.pointer_targets(new.connection);
            if let Some(surface) = self.live_surface(new) {
                if let Some((x, y)) = self.input.pointer_local(new) {
                    for (id, pointer) in &targets {
                        let serial = self.input.next_serial();
                        pointer.enter(serial, &surface, f64::from(x), f64::from(y));
                        if let Some(record) =
                            self.pointers.iter_mut().find(|record| &record.id == id)
                        {
                            record.enter_serial = serial;
                        }
                        if pointer.version() >= 5 {
                            pointer.frame();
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
                        for (_, pointer) in &targets {
                            pointer.motion(time, f64::from(x), f64::from(y));
                            if pointer.version() >= 5 {
                                pointer.frame();
                            }
                        }
                    }
                }
            }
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
        let rect = InputRect::new(layer.x, layer.y, layer.width, layer.height);
        match self.input.map_toplevel(key, rect) {
            Ok(delta) => self.apply_input_delta(delta),
            Err(err) => self.set_last_error(format!("input map rejected: {err}")),
        }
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
        let result = if pressed {
            self.input.press_key(keycode)
        } else {
            self.input.release_key(keycode)
        }
        .map_err(|err| err.to_string())?;
        if matches!(result, InputResult::Applied | InputResult::NoFocus) {
            self.bump_state_generation();
            if let Some(focus) = self.input.keyboard_focus() {
                let time = self.now_ms();
                let targets = self.keyboard_targets(focus.connection);
                for keyboard in targets {
                    let serial = self.input.next_serial();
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
        for keyboard in targets {
            self.send_keyboard_modifiers(&keyboard);
        }
        InputResult::Applied
    }

    pub(super) fn synthetic_pointer_move(&mut self, x: i32, y: i32) -> Result<(), String> {
        let delta = self
            .input
            .move_pointer(x, y)
            .map_err(|err| err.to_string())?;
        self.apply_input_delta(delta);
        Ok(())
    }

    pub(super) fn synthetic_pointer_button(
        &mut self,
        button: u32,
        pressed: bool,
    ) -> Result<InputResult, String> {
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
                for (_, pointer) in targets {
                    let serial = self.input.next_serial();
                    let state = if pressed {
                        wl_pointer::ButtonState::Pressed
                    } else {
                        wl_pointer::ButtonState::Released
                    };
                    pointer.button(serial, time, button, state);
                    if pointer.version() >= 5 {
                        pointer.frame();
                    }
                }
            }
        }
        Ok(result)
    }

    pub(super) fn synthetic_pointer_axis(
        &mut self,
        axis: u32,
        value: f64,
    ) -> Result<InputResult, String> {
        InputState::validate_axis(axis, value).map_err(|err| err.to_string())?;
        let Some(focus) = self.input.pointer_focus() else {
            return Ok(InputResult::NoFocus);
        };
        let time = self.now_ms();
        let targets = self.pointer_targets(focus.connection);
        for (_, pointer) in targets {
            let wl_axis = if axis == crate::core::input::AXIS_HORIZONTAL {
                wl_pointer::Axis::HorizontalScroll
            } else {
                wl_pointer::Axis::VerticalScroll
            };
            pointer.axis(time, wl_axis, value);
            if pointer.version() >= 5 {
                pointer.frame();
            }
        }
        Ok(InputResult::Applied)
    }
}

/// Create a sealed memfd containing the NUL-terminated static XKB keymap.
fn keymap_memfd() -> std::io::Result<(File, u32)> {
    let mut bytes = Vec::with_capacity(MINIMAL_KEYMAP_TEXT.len() + 1);
    bytes.extend_from_slice(MINIMAL_KEYMAP_TEXT.as_bytes());
    bytes.push(0);
    let size =
        u32::try_from(bytes.len()).map_err(|_| std::io::Error::other("keymap exceeds u32 size"))?;
    let fd = memfd_create(
        "pikes-keymap",
        MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
    )
    .map_err(|err| std::io::Error::other(format!("keymap memfd: {err}")))?;
    ftruncate(&fd, u64::from(size))
        .map_err(|err| std::io::Error::other(format!("keymap truncate: {err}")))?;
    let file = File::from(fd);
    file.write_all_at(&bytes, 0)
        .map_err(|err| std::io::Error::other(format!("keymap write: {err}")))?;
    fcntl_add_seals(
        &file,
        SealFlags::SHRINK | SealFlags::GROW | SealFlags::WRITE | SealFlags::SEAL,
    )
    .map_err(|err| std::io::Error::other(format!("keymap seal: {err}")))?;
    Ok((file, size))
}

/*
 * Minimal xdg-shell v1 subset.
 */

pub struct XdgWmBaseData;

pub struct XdgSurfaceData {
    pub wl_surface: wl_surface::WlSurface,
    pub wm_base: XdgWmBase,
}

pub struct XdgToplevelData {
    pub wl_surface: wl_surface::WlSurface,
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
        _state: &mut SessionState,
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
                data_init.init(id, ());
            }
            xdg_wm_base::Request::GetXdgSurface { id, surface } => {
                data_init.init(
                    id,
                    XdgSurfaceData {
                        wl_surface: surface,
                        wm_base: wm_base.clone(),
                    },
                );
            }
            xdg_wm_base::Request::Pong { serial: _ } => {}
            _ => {}
        }
    }
}

impl Dispatch<XdgPositioner, (), SessionState> for SessionState {
    fn request(
        _state: &mut SessionState,
        _client: &Client,
        _positioner: &XdgPositioner,
        _request: xdg_positioner::Request,
        _data: &(),
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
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
        match request {
            xdg_surface::Request::Destroy => {
                if state.xdg_records.remove(&data.wl_surface.id()).is_some() {
                    xdg_surface.post_error(
                        xdg_surface::Error::DefunctRoleObject,
                        "xdg_surface destroyed before its toplevel role",
                    );
                }
            }
            xdg_surface::Request::GetToplevel { id } => {
                if give_role(&data.wl_surface, "xdg_toplevel").is_err() {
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
                state.xdg_records.insert(
                    data.wl_surface.id(),
                    XdgSurfaceRecord {
                        xdg_surface: xdg_surface.clone(),
                        toplevel,
                        initial_configure_sent: false,
                        serial: 0,
                        acked_serial: None,
                    },
                );
            }
            xdg_surface::Request::GetPopup { .. } => {
                // Popups are outside the M0 slice; reject explicitly rather
                // than pretending to configure an unsupported surface.
                data.wm_base.post_error(
                    xdg_wm_base::Error::InvalidSurfaceState,
                    "popups unsupported in M0",
                );
            }
            xdg_surface::Request::SetWindowGeometry { .. } => {}
            xdg_surface::Request::AckConfigure { serial } => {
                if let Some(record) = state.xdg_records.get_mut(&data.wl_surface.id()) {
                    if serial == record.serial {
                        record.acked_serial = Some(serial);
                    }
                }
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: smithay::reexports::wayland_server::backend::ClientId,
        _resource: &XdgSurface,
        data: &XdgSurfaceData,
    ) {
        state.xdg_records.remove(&data.wl_surface.id());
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
        // Title, app_id, window menu, move/resize and state requests are
        // accepted but not acted on in M0. Destruction removes the record and
        // drops any input focus/geometry association for that surface.
        if matches!(
            request,
            wayland_protocols::xdg::shell::server::xdg_toplevel::Request::Destroy
        ) {
            state.xdg_records.remove(&data.wl_surface.id());
            if let Some(key) = state.surface_keys.get(&data.wl_surface.id()).copied() {
                state.input_remove_toplevel(key);
            }
        }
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

smithay::delegate_compositor!(SessionState);
smithay::delegate_shm!(SessionState);
smithay::delegate_output!(SessionState);
