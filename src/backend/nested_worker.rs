//! Replaceable nested presentation backend (`worker --presenter nested`).
//!
//! Compiled only with the non-default `nested-presenter` feature. The worker
//! process connects as a regular Wayland client to a parent compositor
//! (`WAYLAND_DISPLAY` inherited from the session environment), creates a fixed
//! 1280x720 `xdg_toplevel` titled `pikes`, and presents the authority-committed
//! scene by submitting the shared software worker's composed XRGB8888 frames
//! through double-buffered `wl_shm` buffers. A dedicated parent Wayland event
//! queue thread receives parent keyboard/pointer protocol events and forwards
//! them as normalized lines to the authority's trusted private input-source IPC
//! (`input.sock`); the authority remains the sole owner of focus, serials,
//! scene state, epochs, lock state and client connections. No parent Wayland
//! logic or graphics framework enters the authority. Worker replacement may
//! recreate the outer parent window (new parent client identity/PID); the
//! inner authority session, application connections, PIDs and committed
//! contents are preserved.
//!
//! Trust and lifecycle notes:
//! - Input ownership is fenced per worker epoch by a single-use random token
//!   passed at spawn and presented in the input handshake; the authority
//!   revokes it on retirement/epoch advance. The trust boundary is
//!   same-executable identity + current-epoch token, not a same-uid sandbox.
//! - Production logs carry only aggregate counts/outcomes. No keycodes,
//!   keysyms, modifier masks or pointer coordinates are logged.
//! - Parent close (or the local Ctrl+Alt+Escape escape) is an intentional
//!   presenter termination reported to the authority without recovery/recreate;
//!   temporary parent WouldBlock/backpressure is retried bounded, not fatal.
//! - The shortcut inhibitor is scoped to this nested surface while focused and
//!   released on focus loss, close or shutdown; parent inhibit policy is
//!   respected (active/inactive), and no inhibitor is requested when the
//!   parent lacks the protocol or denies it.
//! - `wl_surface.frame` callbacks / `wl_buffer.release` supply optional
//!   parent-side acknowledgement for a submitted frame (parent_acknowledged at
//!   most); no wp_presentation feedback is bound, so parent presentation
//!   confirmation is unavailable and physical scanout is never claimed.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rustix::event::{poll, PollFd, PollFlags, Timespec};
use wayland_client::backend::WaylandError;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm,
    wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
use wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::client::{
    zwp_keyboard_shortcuts_inhibit_manager_v1::ZwpKeyboardShortcutsInhibitManagerV1,
    zwp_keyboard_shortcuts_inhibitor_v1::{self, ZwpKeyboardShortcutsInhibitorV1},
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

use crate::backend::worker::{run_worker_with_presenter, FramePresenter, WorkerOptions};
use crate::core::OutputGeometry;
use crate::output::{for_each_damage_row, OutputDamage, SlotTracker};

pub const NESTED_WIDTH: u32 = 1280;
pub const NESTED_HEIGHT: u32 = 720;
const FRAME_BYTES: usize = (NESTED_WIDTH as usize) * (NESTED_HEIGHT as usize) * 4;
/// Parent Hyprland 0.57.2 delivers wl_keyboard key events as Linux evdev
/// keycodes (observed pinned guest probe); the authority's normalized input
/// protocol also uses Linux input keycodes directly.
const KEYCODE_OFFSET: u32 = 0;
const MAX_PARENT_KEYMAP_BYTES: usize = 256 * 1024;
const KEYMAP_CHUNK_BYTES: usize = 900;
const MAX_INPUT_BUFFER: usize = 600 * 1024;
const SEAT_CAPABILITY_POINTER: u32 = 1;
const SEAT_CAPABILITY_KEYBOARD: u32 = 2;
const MOD_CONTROL: u32 = 1 << 2;
const MOD_ALT: u32 = 1 << 3;
const KEY_ESCAPE: u32 = 1;

fn ctrl_alt_from_modifiers(mods_depressed: u32) -> bool {
    mods_depressed & (MOD_CONTROL | MOD_ALT) == (MOD_CONTROL | MOD_ALT)
}

fn is_escape_combo(ctrl_alt: bool, evdev: u32) -> bool {
    ctrl_alt && evdev == KEY_ESCAPE
}

/// Stable per-authority-session app_id shared across worker epochs so parent
/// compositor rules can place every replacement window consistently.
fn nested_app_id(raw: Option<&str>) -> String {
    let sid: String = raw
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .take(16)
        .collect();
    if sid.is_empty() {
        "pikes".to_string()
    } else {
        format!("pikes-{sid}")
    }
}
const MAX_OUTSTANDING_CALLBACKS: usize = 2;
/// No parent `wl_surface.frame` callback progress for this interval marks the
/// presenter invisible/occluded. Informational only: never a failure or
/// recovery trigger; a hidden presenter keeps the latest frame pending bounded.
/// Buffer release alone is not presentation progress (a hidden surface's
/// buffer can be released while its frame callback is withheld until shown).
const PARENT_HIDDEN_DETECT: Duration = Duration::from_millis(2000);

fn worker_note(text: &str) {
    eprintln!("PIKES-NESTED-WORKER: {text}");
}

/// Pure informational hidden/visible transition: no frame-callback progress
/// for the latest submitted frame for `PARENT_HIDDEN_DETECT` marks the parent
/// invisible; any later parent callback marks it visible again. This is never a
/// failure or recovery signal.
fn visibility_transition(
    invisible: bool,
    last_submit_seq: u64,
    confirmed_seq: u64,
    elapsed: Option<Duration>,
) -> Option<bool> {
    let acknowledged = confirmed_seq >= last_submit_seq;
    let hidden = !invisible
        && last_submit_seq > 0
        && !acknowledged
        && elapsed.is_some_and(|elapsed| elapsed >= PARENT_HIDDEN_DETECT);
    match (invisible && acknowledged, hidden) {
        (true, _) => Some(false),
        (false, true) => Some(true),
        _ => None,
    }
}

/// Bounded nonblocking line writer to the authority's private input.sock.
struct InputForwarder {
    stream: UnixStream,
    out: Vec<u8>,
    failed: Option<String>,
    last_x: i32,
    last_y: i32,
}

impl InputForwarder {
    fn connect(socket: &Path, epoch: u64, token: Option<&str>) -> Result<Self, String> {
        let deadline = Instant::now() + Duration::from_secs(5);
        let stream = loop {
            match UnixStream::connect(socket) {
                Ok(stream) => break stream,
                Err(e) => {
                    if Instant::now() >= deadline {
                        return Err(format!("connect {}: {e}", socket.display()));
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        };
        stream
            .set_nonblocking(true)
            .map_err(|e| format!("input source nonblocking: {e}"))?;
        let mut forwarder = Self {
            stream,
            out: Vec::with_capacity(256),
            failed: None,
            last_x: -1,
            last_y: -1,
        };
        let hello = match token {
            Some(token) => {
                format!("hello caps=keyboard,pointer name=pikes-nested epoch={epoch} token={token}")
            }
            None => "hello caps=keyboard,pointer name=pikes-nested".to_string(),
        };
        forwarder.queue(&hello);
        forwarder.flush()?;
        Ok(forwarder)
    }

    fn queue(&mut self, line: &str) {
        if self.failed.is_some() {
            return;
        }
        if self.out.len() + line.len() + 1 > MAX_INPUT_BUFFER {
            self.failed = Some("input source outbound bound exceeded".to_string());
            return;
        }
        self.out.extend_from_slice(line.as_bytes());
        self.out.push(b'\n');
        let _ = self.flush();
    }

    /// Forward a bounded parent keymap as explicit offset-tagged hex chunks
    /// to the authority's trusted input-source keymap descriptor protocol.
    /// Each call starts with offset 0 so interrupted transfers are discarded.
    fn queue_keymap(&mut self, text: &[u8]) -> bool {
        if text.is_empty() || text.len() > MAX_PARENT_KEYMAP_BYTES {
            return false;
        }
        const HEX: &[u8; 16] = b"0123456789abcdef";
        for (index, chunk) in text.chunks(KEYMAP_CHUNK_BYTES).enumerate() {
            let mut line = String::with_capacity(32 + chunk.len() * 2);
            line.push_str("keymap ");
            line.push_str(&text.len().to_string());
            line.push(' ');
            line.push_str(&(index * KEYMAP_CHUNK_BYTES).to_string());
            line.push(' ');
            for byte in chunk {
                line.push(HEX[(byte >> 4) as usize] as char);
                line.push(HEX[(byte & 15) as usize] as char);
            }
            self.queue(&line);
            if self.failed.is_some() {
                return false;
            }
        }
        true
    }

    fn flush(&mut self) -> Result<(), String> {
        while !self.out.is_empty() {
            match self.stream.write(&self.out) {
                Ok(0) => {
                    self.failed = Some("input source closed".to_string());
                    return Err("input source closed".to_string());
                }
                Ok(n) => {
                    self.out.drain(..n);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    let msg = format!("input source write: {e}");
                    self.failed = Some(msg.clone());
                    return Err(msg);
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SeatCaps {
    keyboard: bool,
    pointer: bool,
}

fn parse_seat_caps(bits: u32) -> SeatCaps {
    SeatCaps {
        keyboard: bits & SEAT_CAPABILITY_KEYBOARD != 0,
        pointer: bits & SEAT_CAPABILITY_POINTER != 0,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SeatTransition {
    changed: bool,
    create_keyboard: bool,
    create_pointer: bool,
    release_keyboard: bool,
    release_pointer: bool,
}

/// Pure seat-capability lifecycle transition: add hotplug creates the missing
/// capability object; removal destroys it and releases all held input state for
/// that capability through the authority bridge/D34 path.
fn seat_transition(prev: SeatCaps, next: SeatCaps) -> SeatTransition {
    SeatTransition {
        changed: prev != next,
        create_keyboard: !prev.keyboard && next.keyboard,
        create_pointer: !prev.pointer && next.pointer,
        release_keyboard: prev.keyboard && !next.keyboard,
        release_pointer: prev.pointer && !next.pointer,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InhibitAction {
    None,
    Create,
    Release,
}

/// Pure shortcut-inhibitor lifecycle model. The inhibitor object is requested
/// only while the nested surface has keyboard focus and the seat advertises a
/// keyboard; parent active/inactive policy only changes whether shortcuts are
/// effectively inhibited, never creates global/unconditional inhibition.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct InhibitModel {
    available: bool,
    focused: bool,
    keyboard: bool,
    requested: bool,
    active: bool,
}

impl InhibitModel {
    fn sync(&mut self, available: bool, focused: bool, keyboard: bool) -> InhibitAction {
        self.available = available;
        self.focused = focused;
        self.keyboard = keyboard;
        let want = available && focused && keyboard;
        if want && !self.requested {
            self.requested = true;
            self.active = false;
            InhibitAction::Create
        } else if !want && self.requested {
            self.requested = false;
            self.active = false;
            InhibitAction::Release
        } else if !want {
            self.active = false;
            InhibitAction::None
        } else {
            InhibitAction::None
        }
    }

    fn on_active(&mut self) -> bool {
        if self.requested && !self.active {
            self.active = true;
            true
        } else {
            false
        }
    }

    fn on_inactive(&mut self) -> bool {
        if self.requested && self.active {
            self.active = false;
            true
        } else {
            false
        }
    }

    fn release(&mut self) {
        self.requested = false;
        self.active = false;
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct InputCounts {
    key_events: u64,
    modifier_events: u64,
    motion_events: u64,
    button_events: u64,
    axis_events: u64,
    released_events: u64,
    dropped_events: u64,
    keymap_events: u64,
    inhibitor_active_events: u64,
    inhibitor_inactive_events: u64,
    inhibitor_releases: u64,
    seat_capability_changes: u64,
}

/// Input-only parent Wayland queue state (separate queue thread).
struct InputState {
    input: InputForwarder,
    surface: wl_surface::WlSurface,
    seat: wl_seat::WlSeat,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    manager: Option<ZwpKeyboardShortcutsInhibitManagerV1>,
    inhibitor: Option<ZwpKeyboardShortcutsInhibitorV1>,
    inhibit_model: InhibitModel,
    caps_keyboard: bool,
    caps_pointer: bool,
    focused: bool,
    keys_held: BTreeSet<u32>,
    buttons_held: BTreeSet<u32>,
    modifiers_active: bool,
    ctrl_alt_mods: bool,
    escape_key_down: bool,
    escaped: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    counts: InputCounts,
    error: Option<String>,
}

impl InputState {
    fn queue(&mut self, line: &str) {
        self.input.queue(line);
    }

    fn flush(&mut self) -> Result<(), String> {
        if let Err(e) = self.input.flush() {
            self.error = Some(e.clone());
            return Err(e);
        }
        if let Some(err) = self.input.failed.take() {
            self.error = Some(err.clone());
            return Err(err);
        }
        Ok(())
    }

    fn release_keyboard(&mut self) {
        let keys: Vec<u32> = self.keys_held.iter().copied().collect();
        let had_modifiers = self.modifiers_active;
        for key in keys {
            self.queue(&format!("key {key} released"));
            self.counts.released_events = self.counts.released_events.saturating_add(1);
        }
        self.keys_held.clear();
        if had_modifiers || self.modifiers_active {
            self.queue("modifiers 0 0 0 0");
            self.modifiers_active = false;
        }
        self.ctrl_alt_mods = false;
        self.escape_key_down = false;
    }

    fn release_buttons(&mut self) {
        let buttons: Vec<u32> = self.buttons_held.iter().copied().collect();
        for button in buttons {
            self.queue(&format!("pointer-button {button} released"));
            self.counts.released_events = self.counts.released_events.saturating_add(1);
        }
        self.buttons_held.clear();
    }

    fn release_inhibitor(&mut self) {
        if let Some(inhibitor) = self.inhibitor.take() {
            inhibitor.destroy();
            self.counts.inhibitor_releases = self.counts.inhibitor_releases.saturating_add(1);
            worker_note("shortcut_inhibitor state=released");
        }
        self.inhibit_model.release();
    }

    fn sync_inhibitor(&mut self, qh: &QueueHandle<Self>) {
        let available = self.manager.is_some();
        let action = self
            .inhibit_model
            .sync(available, self.focused, self.caps_keyboard);
        match action {
            InhibitAction::Create => {
                if let Some(manager) = self.manager.clone() {
                    let inhibitor = manager.inhibit_shortcuts(&self.surface, &self.seat, qh, ());
                    self.inhibitor = Some(inhibitor);
                    self.inhibit_model.requested = true;
                    worker_note("shortcut_inhibitor state=requested");
                }
            }
            InhibitAction::Release => self.release_inhibitor(),
            InhibitAction::None => {}
        }
    }

    fn apply_capabilities(&mut self, seat: &wl_seat::WlSeat, qh: &QueueHandle<Self>, bits: u32) {
        let prev = SeatCaps {
            keyboard: self.caps_keyboard,
            pointer: self.caps_pointer,
        };
        let next = parse_seat_caps(bits);
        let transition = seat_transition(prev, next);
        if transition.changed {
            self.counts.seat_capability_changes =
                self.counts.seat_capability_changes.saturating_add(1);
        }
        if transition.create_keyboard && self.keyboard.is_none() {
            self.keyboard = Some(seat.get_keyboard(qh, ()));
        }
        if transition.release_keyboard {
            if let Some(keyboard) = self.keyboard.take() {
                if keyboard.version() >= 3 {
                    keyboard.release();
                }
            }
            self.release_keyboard();
            self.focused = false;
        }
        self.caps_keyboard = next.keyboard;
        if transition.create_pointer && self.pointer.is_none() {
            self.pointer = Some(seat.get_pointer(qh, ()));
        }
        if transition.release_pointer {
            if let Some(pointer) = self.pointer.take() {
                if pointer.version() >= 3 {
                    pointer.release();
                }
            }
            self.release_buttons();
        }
        self.caps_pointer = next.pointer;
        self.sync_inhibitor(qh);
    }

    fn shutdown(&mut self, conn: &Connection) {
        self.release_keyboard();
        self.release_buttons();
        self.release_inhibitor();
        if let Some(keyboard) = self.keyboard.take() {
            if keyboard.version() >= 3 {
                keyboard.release();
            }
        }
        if let Some(pointer) = self.pointer.take() {
            if pointer.version() >= 3 {
                pointer.release();
            }
        }
        if self.seat.version() >= 5 {
            self.seat.release();
        }
        let _ = self.flush();
        let _ = conn.flush();
        let c = self.counts;
        worker_note(&format!(
            "input_summary key_events={} modifier_events={} motion_events={} button_events={} axis_events={} keymap_events={} released={} dropped={} inhibitor_active_events={} inhibitor_inactive_events={} inhibitor_releases={} seat_capability_changes={}",
            c.key_events, c.modifier_events, c.motion_events, c.button_events, c.axis_events,
            c.keymap_events, c.released_events, c.dropped_events, c.inhibitor_active_events,
            c.inhibitor_inactive_events, c.inhibitor_releases, c.seat_capability_changes
        ));
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for InputState {
    fn event(
        state: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _data: &(),
        _conn: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_seat::Event::Capabilities { capabilities } => {
                let bits = match capabilities {
                    WEnum::Value(value) => value.bits(),
                    WEnum::Unknown(value) => value,
                };
                state.apply_capabilities(seat, qh, bits);
            }
            wl_seat::Event::Name { .. } => {}
            _ => {}
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for InputState {
    fn event(
        state: &mut Self,
        keyboard: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _data: &(),
        _conn: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if state
            .keyboard
            .as_ref()
            .is_some_and(|active| active.id() != keyboard.id())
        {
            return;
        }
        match event {
            wl_keyboard::Event::Keymap { format, fd, size } => {
                if !matches!(format, WEnum::Value(wl_keyboard::KeymapFormat::XkbV1)) {
                    drop(fd);
                    return;
                }
                let file = File::from(fd);
                let Ok(size) = usize::try_from(size) else {
                    state.counts.dropped_events = state.counts.dropped_events.saturating_add(1);
                    return;
                };
                if size == 0
                    || size > MAX_PARENT_KEYMAP_BYTES
                    || !file.metadata().is_ok_and(|meta| meta.is_file())
                {
                    state.counts.dropped_events = state.counts.dropped_events.saturating_add(1);
                    return;
                }
                let mut text = vec![0u8; size];
                if file.read_exact_at(&mut text, 0).is_err() {
                    state.counts.dropped_events = state.counts.dropped_events.saturating_add(1);
                    return;
                }
                while text.last() == Some(&0) {
                    text.pop();
                }
                if state.input.queue_keymap(&text) {
                    state.counts.keymap_events = state.counts.keymap_events.saturating_add(1);
                } else {
                    state.counts.dropped_events = state.counts.dropped_events.saturating_add(1);
                }
            }
            wl_keyboard::Event::Enter { surface, .. } => {
                let ours = surface.id() == state.surface.id();
                state.focused = ours;
                if !ours {
                    state.release_keyboard();
                }
                state.sync_inhibitor(qh);
            }
            wl_keyboard::Event::Leave { .. } => {
                state.focused = false;
                state.release_keyboard();
                state.sync_inhibitor(qh);
            }
            wl_keyboard::Event::Key {
                key,
                state: key_state,
                ..
            } => {
                let raw = match key_state {
                    WEnum::Value(wl_keyboard::KeyState::Pressed) => 1,
                    WEnum::Value(wl_keyboard::KeyState::Released) => 0,
                    _ => return,
                };
                let evdev = key.saturating_sub(KEYCODE_OFFSET);
                if evdev == 0 || evdev > 0x3ff {
                    state.counts.dropped_events = state.counts.dropped_events.saturating_add(1);
                    return;
                }
                if is_escape_combo(state.ctrl_alt_mods, evdev) && raw == 1 {
                    state.escape_key_down = true;
                    state.counts.dropped_events = state.counts.dropped_events.saturating_add(1);
                    state.escaped.store(true, Ordering::Relaxed);
                    return;
                }
                if evdev == KEY_ESCAPE && raw == 0 && state.escape_key_down {
                    state.escape_key_down = false;
                    return;
                }
                state.counts.key_events = state.counts.key_events.saturating_add(1);
                if raw == 1 {
                    state.keys_held.insert(evdev);
                    state.queue(&format!("key {evdev} pressed"));
                } else {
                    state.keys_held.remove(&evdev);
                    state.queue(&format!("key {evdev} released"));
                }
            }
            wl_keyboard::Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => {
                state.counts.modifier_events = state.counts.modifier_events.saturating_add(1);
                state.modifiers_active =
                    mods_depressed != 0 || mods_latched != 0 || mods_locked != 0 || group != 0;
                state.ctrl_alt_mods = ctrl_alt_from_modifiers(mods_depressed);
                state.queue(&format!(
                    "modifiers {mods_depressed} {mods_latched} {mods_locked} {group}"
                ));
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for InputState {
    fn event(
        state: &mut Self,
        pointer: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if state
            .pointer
            .as_ref()
            .is_some_and(|active| active.id() != pointer.id())
        {
            return;
        }
        match event {
            wl_pointer::Event::Enter {
                surface_x,
                surface_y,
                ..
            } => {
                state.counts.motion_events = state.counts.motion_events.saturating_add(1);
                send_pointer_position(state, surface_x, surface_y);
            }
            wl_pointer::Event::Leave { .. } => {
                state.release_buttons();
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => {
                state.counts.motion_events = state.counts.motion_events.saturating_add(1);
                send_pointer_position(state, surface_x, surface_y);
            }
            wl_pointer::Event::Button {
                button,
                state: button_state,
                ..
            } => {
                let raw = match button_state {
                    WEnum::Value(wl_pointer::ButtonState::Pressed) => 1,
                    WEnum::Value(wl_pointer::ButtonState::Released) => 0,
                    _ => return,
                };
                state.counts.button_events = state.counts.button_events.saturating_add(1);
                if raw == 1 {
                    state.buttons_held.insert(button);
                    state.queue(&format!("pointer-button {button} pressed"));
                } else {
                    state.buttons_held.remove(&button);
                    state.queue(&format!("pointer-button {button} released"));
                }
            }
            wl_pointer::Event::Axis { axis, value, .. } => {
                if !value.is_finite() || value.abs() > 4096.0 {
                    state.counts.dropped_events = state.counts.dropped_events.saturating_add(1);
                    return;
                }
                let axis_index = match axis {
                    WEnum::Value(wl_pointer::Axis::VerticalScroll) => 0,
                    WEnum::Value(wl_pointer::Axis::HorizontalScroll) => 1,
                    _ => return,
                };
                state.counts.axis_events = state.counts.axis_events.saturating_add(1);
                state.queue(&format!("pointer-axis {axis_index} {value:.3}"));
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwpKeyboardShortcutsInhibitorV1, ()> for InputState {
    fn event(
        state: &mut Self,
        _inhibitor: &ZwpKeyboardShortcutsInhibitorV1,
        event: zwp_keyboard_shortcuts_inhibitor_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            zwp_keyboard_shortcuts_inhibitor_v1::Event::Active
                if state.inhibit_model.on_active() =>
            {
                state.counts.inhibitor_active_events =
                    state.counts.inhibitor_active_events.saturating_add(1);
                worker_note("shortcut_inhibitor state=active");
            }
            zwp_keyboard_shortcuts_inhibitor_v1::Event::Inactive
                if state.inhibit_model.on_inactive() =>
            {
                state.counts.inhibitor_inactive_events =
                    state.counts.inhibitor_inactive_events.saturating_add(1);
                worker_note("shortcut_inhibitor state=inactive");
            }
            _ => {}
        }
    }
}

delegate_noop!(InputState: ignore ZwpKeyboardShortcutsInhibitManagerV1);

fn send_pointer_position(state: &mut InputState, surface_x: f64, surface_y: f64) {
    if !surface_x.is_finite() || !surface_y.is_finite() {
        return;
    }
    let x = (surface_x.round() as i64).clamp(0, i64::from(NESTED_WIDTH - 1)) as i32;
    let y = (surface_y.round() as i64).clamp(0, i64::from(NESTED_HEIGHT - 1)) as i32;
    if state.input.last_x == x && state.input.last_y == y {
        return;
    }
    state.input.last_x = x;
    state.input.last_y = y;
    state.queue(&format!("pointer-move {x} {y}"));
}

fn run_input_thread(
    conn: Connection,
    mut queue: EventQueue<InputState>,
    mut state: InputState,
    failed: Arc<AtomicBool>,
) {
    let error = loop {
        if state.stop.load(Ordering::Relaxed) {
            break None;
        }
        if let Err(e) = queue.dispatch_pending(&mut state) {
            break Some(format!("{e:?}"));
        }
        if state.flush().is_err() {
            break Some("input forwarder failed".to_string());
        }
        if let Some(err) = state.error.take() {
            break Some(err);
        }
        if state.stop.load(Ordering::Relaxed) {
            break None;
        }
        if let Err(e) = conn.flush() {
            if !is_would_block(&e) {
                break Some(format!("parent input flush: {e:?}"));
            }
        }
        if let Some(guard) = queue.prepare_read() {
            let fd = guard.connection_fd();
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: 50_000_000,
            };
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            match poll(&mut pfds, Some(&ts)) {
                Ok(n) if n > 0 => match guard.read() {
                    Ok(_) => {}
                    Err(WaylandError::Io(e)) if e.kind() == io::ErrorKind::WouldBlock => {}
                    Err(e) => break Some(format!("parent input read: {e:?}")),
                },
                Ok(_) => drop(guard),
                Err(_) => break Some("parent input poll failed".to_string()),
            }
        }
    };
    state.shutdown(&conn);
    if let Some(err) = error {
        worker_note(&format!("input_error={err}"));
        failed.store(true, Ordering::Relaxed);
    }
}

struct ParentState {
    configured: bool,
    configure_count: u32,
    configure_serial: Option<u32>,
    closed: bool,
    buffer_busy: [bool; 2],
    buffer_seq: [u64; 2],
    released: u64,
    confirmed_seq: u64,
    callback_seq: u64,
    callbacks: Vec<wl_callback::WlCallback>,
}

impl ParentState {
    fn new() -> Self {
        Self {
            configured: false,
            configure_count: 0,
            configure_serial: None,
            closed: false,
            buffer_busy: [false; 2],
            buffer_seq: [0; 2],
            released: 0,
            confirmed_seq: 0,
            callback_seq: 0,
            callbacks: Vec::new(),
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for ParentState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_registry::WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_buffer::WlBuffer, usize> for ParentState {
    fn event(
        state: &mut Self,
        _proxy: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        data: &usize,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_buffer::Event::Release) && *data < 2 {
            state.buffer_busy[*data] = false;
            state.released = state.released.saturating_add(1);
            let seq = state.buffer_seq[*data];
            if seq > 0 {
                state.confirmed_seq = state.confirmed_seq.max(seq);
            }
        }
    }
}

impl Dispatch<wl_callback::WlCallback, u64> for ParentState {
    fn event(
        state: &mut Self,
        callback: &wl_callback::WlCallback,
        event: wl_callback::Event,
        data: &u64,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_callback::Event::Done { .. }) {
            state.confirmed_seq = state.confirmed_seq.max(*data);
            state.callback_seq = state.callback_seq.max(*data);
            state.callbacks.retain(|entry| entry.id() != callback.id());
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for ParentState {
    fn event(
        _state: &mut Self,
        wm_base: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm_base.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for ParentState {
    fn event(
        state: &mut Self,
        surface: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            surface.ack_configure(serial);
            state.configured = true;
            state.configure_serial = Some(serial);
            state.configure_count = state.configure_count.saturating_add(1);
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for ParentState {
    fn event(
        state: &mut Self,
        _toplevel: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            xdg_toplevel::Event::Close => {
                state.closed = true;
                worker_note("parent_close");
            }
            // The nested window is fixed 1280x720; parent configure proposals
            // are acknowledged but never resized at runtime.
            xdg_toplevel::Event::Configure { .. } => {}
            _ => {}
        }
    }
}

delegate_noop!(ParentState: ignore wl_compositor::WlCompositor);
delegate_noop!(ParentState: ignore wl_surface::WlSurface);
delegate_noop!(ParentState: ignore wl_shm::WlShm);
delegate_noop!(ParentState: ignore wl_shm_pool::WlShmPool);

fn is_would_block(error: &WaylandError) -> bool {
    matches!(error, WaylandError::Io(io) if io.kind() == io::ErrorKind::WouldBlock)
}

fn classify_flush(result: Result<(), WaylandError>) -> Result<bool, String> {
    match result {
        Ok(()) => Ok(false),
        Err(error) if is_would_block(&error) => Ok(true),
        Err(error) => Err(format!("parent flush: {error:?}")),
    }
}

struct NestedPresenter {
    conn: Connection,
    event_queue: EventQueue<ParentState>,
    qh: QueueHandle<ParentState>,
    _compositor: wl_compositor::WlCompositor,
    _wm_base: xdg_wm_base::XdgWmBase,
    _shm: wl_shm::WlShm,
    surface: wl_surface::WlSurface,
    _xdg_surface: xdg_surface::XdgSurface,
    _toplevel: xdg_toplevel::XdgToplevel,
    file: File,
    _pool: wl_shm_pool::WlShmPool,
    buffers: [wl_buffer::WlBuffer; 2],
    state: ParentState,
    input_failed: Arc<AtomicBool>,
    input_stop: Arc<AtomicBool>,
    input_escaped: Arc<AtomicBool>,
    input_thread: Option<JoinHandle<()>>,
    presents: u64,
    last_parent_acknowledged: bool,
    close_reason: Option<&'static str>,
    flush_blocked: bool,
    /// Bounded one-frame latest pending presentation (coalesces obsolete frames).
    pending_pixels: Vec<u8>,
    pending_seq: Option<u64>,
    /// Independent content validity and catch-up damage per parent SHM buffer.
    slots: SlotTracker,
    last_submit_seq: u64,
    last_submit_at: Option<Instant>,
    parent_invisible: bool,
    coalesced_frames: u64,
    pending_frames_max: u32,
}

impl NestedPresenter {
    fn connect(
        input_socket: Option<&Path>,
        input_token: Option<&str>,
        epoch: u64,
    ) -> Result<Self, String> {
        let input = match input_socket {
            Some(path) => Some(InputForwarder::connect(path, epoch, input_token)?),
            None => None,
        };
        let conn = Connection::connect_to_env()
            .map_err(|e| format!("connect parent Wayland compositor: {e}"))?;
        let (globals, event_queue) = registry_queue_init::<ParentState>(&conn)
            .map_err(|e| format!("parent globals: {e:?}"))?;
        let qh = event_queue.handle();
        let compositor: wl_compositor::WlCompositor = globals
            .bind(&qh, 1..=4, ())
            .map_err(|e| format!("bind parent wl_compositor: {e:?}"))?;
        let shm: wl_shm::WlShm = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind parent wl_shm: {e:?}"))?;
        let wm_base: xdg_wm_base::XdgWmBase = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind parent xdg_wm_base: {e:?}"))?;
        let surface = compositor.create_surface(&qh, ());
        let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        toplevel.set_title("pikes".to_string());
        toplevel.set_app_id(nested_app_id(
            std::env::var("PIKES_SESSION_ID").ok().as_deref(),
        ));
        toplevel.set_min_size(NESTED_WIDTH as i32, NESTED_HEIGHT as i32);
        toplevel.set_max_size(NESTED_WIDTH as i32, NESTED_HEIGHT as i32);
        surface.commit();
        let _ = classify_flush(conn.flush())?;
        let fd = rustix::fs::memfd_create(
            "pikes-nested-shm",
            rustix::fs::MemfdFlags::CLOEXEC | rustix::fs::MemfdFlags::ALLOW_SEALING,
        )
        .map_err(|e| format!("nested shm memfd: {e}"))?;
        rustix::fs::ftruncate(&fd, (FRAME_BYTES * 2) as u64)
            .map_err(|e| format!("nested shm truncate: {e}"))?;
        let file = File::from(fd);
        let pool = shm.create_pool(file.as_fd(), (FRAME_BYTES * 2) as i32, &qh, ());
        let buffer0 = pool.create_buffer(
            0,
            NESTED_WIDTH as i32,
            NESTED_HEIGHT as i32,
            (NESTED_WIDTH * 4) as i32,
            wl_shm::Format::Xrgb8888,
            &qh,
            0usize,
        );
        let buffer1 = pool.create_buffer(
            FRAME_BYTES as i32,
            NESTED_WIDTH as i32,
            NESTED_HEIGHT as i32,
            (NESTED_WIDTH * 4) as i32,
            wl_shm::Format::Xrgb8888,
            &qh,
            1usize,
        );
        let input_failed = Arc::new(AtomicBool::new(false));
        let input_stop = Arc::new(AtomicBool::new(false));
        let input_escaped = Arc::new(AtomicBool::new(false));
        let mut input_thread = None;
        if let Some(forwarder) = input {
            // Dedicated input event queue thread so composition never stalls
            // parent keyboard/pointer forwarding to the authority.
            let input_queue = conn.new_event_queue::<InputState>();
            let qh_input = input_queue.handle();
            let seat: wl_seat::WlSeat = globals
                .bind(&qh_input, 1..=5, ())
                .map_err(|e| format!("bind input wl_seat: {e:?}"))?;
            let manager: Option<ZwpKeyboardShortcutsInhibitManagerV1> =
                globals.bind(&qh_input, 1..=1, ()).ok();
            worker_note(&format!(
                "shortcut_inhibit available={}",
                if manager.is_some() { "yes" } else { "no" }
            ));
            let state = InputState {
                input: forwarder,
                surface: surface.clone(),
                seat,
                keyboard: None,
                pointer: None,
                manager,
                inhibitor: None,
                inhibit_model: InhibitModel::default(),
                caps_keyboard: false,
                caps_pointer: false,
                focused: false,
                keys_held: BTreeSet::new(),
                buttons_held: BTreeSet::new(),
                modifiers_active: false,
                ctrl_alt_mods: false,
                escape_key_down: false,
                escaped: input_escaped.clone(),
                stop: input_stop.clone(),
                counts: InputCounts::default(),
                error: None,
            };
            let thread_conn = conn.clone();
            let failed = input_failed.clone();
            input_thread = Some(
                std::thread::Builder::new()
                    .name("pikes-nested-input".to_string())
                    .spawn(move || run_input_thread(thread_conn, input_queue, state, failed))
                    .map_err(|e| format!("spawn input thread: {e}"))?,
            );
        }
        let state = ParentState::new();
        let mut presenter = Self {
            conn,
            event_queue,
            qh,
            _compositor: compositor,
            _wm_base: wm_base,
            _shm: shm,
            surface,
            _xdg_surface: xdg_surface,
            _toplevel: toplevel,
            file,
            _pool: pool,
            buffers: [buffer0, buffer1],
            state,
            input_failed,
            input_stop,
            input_escaped,
            input_thread,
            presents: 0,
            last_parent_acknowledged: false,
            close_reason: None,
            flush_blocked: false,
            pending_pixels: Vec::new(),
            pending_seq: None,
            slots: SlotTracker::new(0),
            last_submit_seq: 0,
            last_submit_at: None,
            parent_invisible: false,
            coalesced_frames: 0,
            pending_frames_max: 0,
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        while !presenter.state.configured {
            if Instant::now() >= deadline {
                return Err("timeout waiting for parent nested window configure".to_string());
            }
            presenter.pump_once(10)?;
        }
        worker_note(&format!(
            "window_ready width={NESTED_WIDTH} height={NESTED_HEIGHT} pid={}",
            std::process::id()
        ));
        Ok(presenter)
    }

    fn stop_input(&mut self) {
        self.input_stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.input_thread.take() {
            let _ = handle.join();
        }
    }

    fn check_close(&mut self) -> Result<(), String> {
        if self.input_escaped.load(Ordering::Relaxed) && self.close_reason.is_none() {
            self.close_reason = Some("escape");
            worker_note("intentional_close reason=escape");
        }
        if self.state.closed && self.close_reason.is_none() {
            self.close_reason = Some("parent_close");
        }
        if let Some(reason) = self.close_reason {
            self.stop_input();
            return Err(format!("nested presenter closed ({reason})"));
        }
        Ok(())
    }

    fn flush_once(&mut self) -> Result<bool, String> {
        let pending = classify_flush(self.conn.flush())?;
        self.flush_blocked = pending;
        Ok(pending)
    }

    fn pump_once(&mut self, timeout_ms: i32) -> Result<(), String> {
        if self.input_failed.load(Ordering::Relaxed) {
            return Err("nested input forwarder failed".to_string());
        }
        self.check_close()?;
        self.event_queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| format!("parent dispatch: {e:?}"))?;
        if let Some(guard) = self.event_queue.prepare_read() {
            let fd = guard.connection_fd();
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: i64::from(timeout_ms.max(0)) * 1_000_000,
            };
            let mut flags = PollFlags::IN;
            if self.flush_blocked {
                flags |= PollFlags::OUT;
            }
            let mut pfds = [PollFd::from_borrowed_fd(fd, flags)];
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                let revents = pfds[0].revents();
                if revents.intersects(PollFlags::IN | PollFlags::HUP | PollFlags::ERR) {
                    match guard.read() {
                        Ok(_) => {}
                        Err(WaylandError::Io(e)) if e.kind() == io::ErrorKind::WouldBlock => {}
                        Err(e) => return Err(format!("parent read: {e:?}")),
                    }
                } else {
                    drop(guard);
                }
            } else {
                drop(guard);
            }
        }
        self.event_queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| format!("parent dispatch: {e:?}"))?;
        let _pending = self.flush_once()?;
        self.update_parent_visibility();
        self.try_submit_pending()?;
        self.check_close()?;
        Ok(())
    }

    fn free_buffer(&self) -> Option<usize> {
        (0..2).find(|&i| !self.state.buffer_busy[i])
    }

    fn update_parent_visibility(&mut self) {
        if self.state.confirmed_seq > 0 {
            self.last_parent_acknowledged = true;
        }
        let elapsed = self.last_submit_at.map(|at| at.elapsed());
        // Visibility follows presentation callbacks, not buffer release: a
        // compositor may release a hidden surface's buffer while withholding
        // the frame callback until it is actually shown again.
        if let Some(hidden) = visibility_transition(
            self.parent_invisible,
            self.last_submit_seq,
            self.state.callback_seq,
            elapsed,
        ) {
            self.parent_invisible = hidden;
            worker_note(&format!(
                "parent_visibility state={} presents={} released={} coalesced={} pending_frames_max={} ack={}",
                if hidden { "hidden" } else { "visible" }, self.presents, self.state.released,
                self.coalesced_frames, self.pending_frames_max,
                if self.last_parent_acknowledged { "yes" } else { "no" }
            ));
        }
    }

    fn submit_frame(&mut self, frame_seq: u64, index: usize, pixels: &[u8]) -> Result<(), String> {
        if pixels.len() != FRAME_BYTES {
            return Err(format!(
                "nested frame size mismatch: {} != {FRAME_BYTES}",
                pixels.len()
            ));
        }
        let plan = self
            .slots
            .plan_slot(index as u8, NESTED_WIDTH, NESTED_HEIGHT);
        let base = (index * FRAME_BYTES) as u64;
        if plan.full {
            self.file
                .write_all_at(pixels, base)
                .map_err(|e| format!("nested shm write: {e}"))?;
        } else {
            for_each_damage_row(
                &plan.damage,
                pixels,
                NESTED_WIDTH,
                NESTED_HEIGHT,
                |offset, rows| {
                    let target = base
                        .checked_add(u64::try_from(offset).map_err(|_| {
                            io::Error::new(
                                io::ErrorKind::InvalidInput,
                                "nested shm offset overflow",
                            )
                        })?)
                        .ok_or_else(|| {
                            io::Error::new(
                                io::ErrorKind::InvalidInput,
                                "nested shm offset overflow",
                            )
                        })?;
                    self.file.write_all_at(rows, target)
                },
            )
            .map_err(|e| format!("nested shm partial write: {e}"))?;
        }
        let callback = self.surface.frame(&self.qh, frame_seq);
        self.state.callbacks.push(callback);
        self.surface.attach(Some(&self.buffers[index]), 0, 0);
        // Report the conservative superset of the surface change since the
        // previous commit; full plans carry the full surface rectangle.
        for rect in plan.damage.rects() {
            self.surface.damage(
                rect.x as i32,
                rect.y as i32,
                rect.width as i32,
                rect.height as i32,
            );
        }
        self.surface.commit();
        self.slots.commit(&plan);
        self.state.buffer_busy[index] = true;
        self.state.buffer_seq[index] = frame_seq;
        self.last_submit_seq = frame_seq;
        self.last_submit_at = Some(Instant::now());
        self.presents = self.presents.saturating_add(1);
        // Nonblocking flush: WouldBlock is parent backpressure, not failure.
        let _ = self.flush_once()?;
        if self.presents <= 3 || self.presents.is_multiple_of(50) {
            worker_note(&format!(
                "presented count={} buffer={index} released={} ack={} hidden={} coalesced={} pending={}",
                self.presents, self.state.released, u8::from(self.last_parent_acknowledged),
                u8::from(self.parent_invisible), self.coalesced_frames, self.pending_frames_max
            ));
        }
        Ok(())
    }

    fn try_submit_pending(&mut self) -> Result<(), String> {
        let Some(seq) = self.pending_seq else {
            return Ok(());
        };
        let Some(index) = (!self.parent_invisible
            && !self.flush_blocked
            && self.state.callbacks.len() < MAX_OUTSTANDING_CALLBACKS)
            .then(|| self.free_buffer())
            .flatten()
        else {
            return Ok(());
        };
        let pixels = std::mem::take(&mut self.pending_pixels);
        self.pending_seq = None;
        let result = self.submit_frame(seq, index, &pixels);
        self.pending_pixels = pixels;
        result
    }

    fn queue_latest(&mut self, frame_seq: u64, pixels: &[u8]) {
        if self.pending_seq.replace(frame_seq).is_some() {
            self.coalesced_frames = self.coalesced_frames.saturating_add(1);
        } else {
            self.pending_frames_max = self.pending_frames_max.max(1);
        }
        self.pending_pixels.clear();
        self.pending_pixels.extend_from_slice(pixels);
    }

    fn present(
        &mut self,
        frame_seq: u64,
        pixels: &[u8],
        damage: Option<OutputDamage>,
    ) -> Result<(), String> {
        if pixels.len() != FRAME_BYTES {
            return Err(format!(
                "nested frame size mismatch: {} != {FRAME_BYTES}",
                pixels.len()
            ));
        }
        // Pump first so an older queued frame is submitted with the damage
        // history that existed before this newer frame arrived.
        self.pump_once(0)?;
        self.slots
            .record_damage(NESTED_WIDTH, NESTED_HEIGHT, damage);
        if self.pending_seq.is_none()
            && !self.parent_invisible
            && !self.flush_blocked
            && self.state.callbacks.len() < MAX_OUTSTANDING_CALLBACKS
        {
            if let Some(index) = self.free_buffer() {
                return self.submit_frame(frame_seq, index, pixels);
            }
        }
        self.queue_latest(frame_seq, pixels);
        self.try_submit_pending()
    }
}

impl Drop for NestedPresenter {
    fn drop(&mut self) {
        self.stop_input();
    }
}

impl FramePresenter for NestedPresenter {
    fn present_frame(
        &mut self,
        width: u32,
        height: u32,
        frame_seq: u64,
        pixels: &[u8],
    ) -> Result<(), String> {
        if width != NESTED_WIDTH || height != NESTED_HEIGHT {
            return Err("nested presenter geometry must remain 1280x720".to_string());
        }
        self.present(frame_seq, pixels, None)
    }

    fn present_frame_damage(
        &mut self,
        width: u32,
        height: u32,
        frame_seq: u64,
        pixels: &[u8],
        damage: Option<OutputDamage>,
    ) -> Result<(), String> {
        if width != NESTED_WIDTH || height != NESTED_HEIGHT {
            return Err("nested presenter geometry must remain 1280x720".to_string());
        }
        self.present(frame_seq, pixels, damage)
    }

    fn pump(&mut self) -> Result<(), String> {
        self.pump_once(0)
    }

    fn close_reason(&self) -> Option<&'static str> {
        self.close_reason
    }

    fn take_parent_acknowledgement(&mut self) -> bool {
        self.last_parent_acknowledged
    }
}

pub fn run_nested_worker(
    options: WorkerOptions,
    input_socket: Option<PathBuf>,
    input_token: Option<String>,
) -> Result<(), String> {
    OutputGeometry::new(options.width, options.height)?;
    if options.width != NESTED_WIDTH || options.height != NESTED_HEIGHT {
        return Err(format!(
            "nested presenter requires fixed 1280x720 output (got {}x{})",
            options.width, options.height
        ));
    }
    if crate::core::output_frame_bytes(NESTED_WIDTH, NESTED_HEIGHT) != Some(FRAME_BYTES)
        || !crate::core::output_frame_fits(NESTED_WIDTH, NESTED_HEIGHT)
    {
        return Err("nested frame bytes exceed output frame bounds".to_string());
    }
    let presenter = NestedPresenter::connect(
        input_socket.as_deref(),
        input_token.as_deref(),
        options.epoch,
    )?;
    worker_note(&format!(
        "start epoch={} pid={} input_source={}",
        options.epoch,
        std::process::id(),
        if input_socket.is_some() { "yes" } else { "no" }
    ));
    run_worker_with_presenter(options, Some(Box::new(presenter)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;

    #[test]
    fn nested_buffer_damage_history_handles_free_buffer_order_and_coalescing() {
        const W: u32 = 8;
        const H: u32 = 6;
        let apply = |buffer: &mut [u8], plan: &crate::output::SlotPlan, pixels: &[u8]| {
            if plan.full {
                buffer.copy_from_slice(pixels);
            } else {
                for_each_damage_row(&plan.damage, pixels, W, H, |offset, row| {
                    buffer[offset..offset + row.len()].copy_from_slice(row);
                    Ok(())
                })
                .unwrap();
            }
        };
        let mut tracker = SlotTracker::new(0);
        let mut buffers = [
            vec![0u8; (W * H * 4) as usize],
            vec![0u8; (W * H * 4) as usize],
        ];
        let mut current = vec![0u8; (W * H * 4) as usize];
        for x in 0..W {
            let i = (x * 4) as usize;
            current[i..i + 4].copy_from_slice(&[1, 1, 1, 0xFF]);
        }
        tracker.record_damage(W, H, None);
        let p = tracker.plan_slot(1, W, H);
        assert!(p.full);
        apply(&mut buffers[1], &p, &current);
        tracker.commit(&p);

        for x in 0..W {
            let i = (x * 4) as usize;
            current[i..i + 4].copy_from_slice(&[2, 2, 2, 0xFF]);
        }
        tracker.record_damage(W, H, OutputDamage::single(0, 0, W, 1));
        let p = tracker.plan_slot(0, W, H);
        assert!(p.full, "unknown buffer must be written fully");
        apply(&mut buffers[0], &p, &current);
        tracker.commit(&p);

        // Two coalesced frames are recorded before either buffer is free.
        for (row, value) in [(2u32, 3u8), (4u32, 4)] {
            for x in 0..W {
                let i = (((row * W) + x) * 4) as usize;
                current[i..i + 4].copy_from_slice(&[value, value, value, 0xFF]);
            }
            tracker.record_damage(W, H, OutputDamage::single(0, row, W, 1));
        }
        for index in [1usize, 0] {
            let plan = tracker.plan_slot(index as u8, W, H);
            assert!(!plan.full, "buffer {index} must catch up incrementally");
            apply(&mut buffers[index], &plan, &current);
            assert_eq!(buffers[index], current);
            tracker.commit(&plan);
        }
        assert_eq!(tracker.valid_count(), 2);
    }

    #[test]
    fn hidden_parent_is_informational_and_never_a_failure_signal() {
        let short = Some(PARENT_HIDDEN_DETECT / 2);
        let long = Some(PARENT_HIDDEN_DETECT + Duration::from_millis(1));
        assert_eq!(visibility_transition(false, 0, 0, long), None);
        assert_eq!(visibility_transition(false, 5, 5, long), None);
        assert_eq!(visibility_transition(false, 5, 4, short), None);
        assert_eq!(visibility_transition(false, 5, 4, long), Some(true));
        // Repeated polls while hidden and unacknowledged do not re-trigger.
        assert_eq!(visibility_transition(true, 5, 4, long), None);
        // A delayed parent callback/buffer release returns it to visible.
        assert_eq!(visibility_transition(true, 5, 5, short), Some(false));
        assert_eq!(visibility_transition(true, 6, 5, long), None);
    }

    #[test]
    fn seat_caps_parse_and_inhibitor_lifecycle() {
        assert_eq!(
            parse_seat_caps(SEAT_CAPABILITY_KEYBOARD | SEAT_CAPABILITY_POINTER),
            SeatCaps {
                keyboard: true,
                pointer: true
            }
        );
        let mut model = InhibitModel::default();
        assert_eq!(model.sync(true, false, true), InhibitAction::None);
        assert_eq!(model.sync(true, true, true), InhibitAction::Create);
        assert!(model.requested && !model.active);
        assert!(model.on_active());
        assert!(model.active);
        // Parent inactive policy: operate without inhibition while focused.
        assert!(model.on_inactive());
        assert!(!model.active && model.requested);
        assert!(model.on_active());
        // Focus loss releases the scoped inhibitor.
        assert_eq!(model.sync(true, false, true), InhibitAction::Release);
        assert!(!model.requested && !model.active);
        assert!(!model.on_inactive());
        // Capability loss also releases; unavailable parent never requests.
        assert_eq!(model.sync(true, true, true), InhibitAction::Create);
        assert_eq!(model.sync(true, true, false), InhibitAction::Release);
        assert_eq!(model.sync(false, true, true), InhibitAction::None);
        assert!(!model.requested);
        // Recovery/new worker model requests again when focused.
        let mut recovered = InhibitModel::default();
        assert_eq!(recovered.sync(true, true, true), InhibitAction::Create);
        assert!(recovered.requested);
        assert_eq!(recovered.sync(true, false, true), InhibitAction::Release);
        assert_eq!(recovered.sync(true, true, true), InhibitAction::Create);
    }

    #[test]
    fn seat_capability_add_remove_lifecycle_releases_and_recreates() {
        let none = SeatCaps {
            keyboard: false,
            pointer: false,
        };
        let both = SeatCaps {
            keyboard: true,
            pointer: true,
        };
        let keyboard_only = SeatCaps {
            keyboard: true,
            pointer: false,
        };
        let added = seat_transition(none, both);
        assert!(added.changed && added.create_keyboard && added.create_pointer);
        assert!(!added.release_keyboard && !added.release_pointer);
        let dup = seat_transition(both, both);
        assert!(!dup.changed && !dup.create_keyboard && !dup.release_keyboard);
        let pointer_removed = seat_transition(both, keyboard_only);
        assert!(pointer_removed.changed && pointer_removed.release_pointer);
        assert!(!pointer_removed.release_keyboard && !pointer_removed.create_pointer);
        let removed = seat_transition(both, none);
        assert!(removed.changed && removed.release_keyboard && removed.release_pointer);
        let readded = seat_transition(keyboard_only, both);
        assert!(readded.changed && readded.create_pointer && !readded.create_keyboard);
    }

    #[test]
    fn stable_session_app_id_is_bounded_and_epoch_independent() {
        let a = nested_app_id(Some("0123456789abcdef"));
        assert_eq!(a, "pikes-0123456789abcdef");
        assert_eq!(a, nested_app_id(Some("0123456789abcdefjunk")));
        assert_eq!(nested_app_id(Some("zz")), "pikes");
        assert_eq!(nested_app_id(None), "pikes");
        assert!(nested_app_id(Some(&"a".repeat(64))).len() <= 22);
    }

    #[test]
    fn scoped_escape_combo_helpers_match_ctrl_alt_escape_only() {
        assert!(ctrl_alt_from_modifiers(MOD_CONTROL | MOD_ALT));
        assert!(ctrl_alt_from_modifiers(0b1111));
        assert!(!ctrl_alt_from_modifiers(MOD_ALT));
        assert!(!ctrl_alt_from_modifiers(MOD_CONTROL));
        assert!(!ctrl_alt_from_modifiers(0));
        assert!(is_escape_combo(true, KEY_ESCAPE));
        assert!(!is_escape_combo(true, 30));
        assert!(!is_escape_combo(false, KEY_ESCAPE));
    }

    #[test]
    fn would_block_flush_is_pending_and_recovers_when_writable() {
        for (label, result) in [
            ("ok", Ok(())),
            (
                "wouldblock",
                Err(WaylandError::Io(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "full",
                ))),
            ),
            (
                "other",
                Err(WaylandError::Io(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "closed",
                ))),
            ),
        ] {
            match label {
                "ok" => assert!(!classify_flush(result).unwrap()),
                "wouldblock" => assert!(classify_flush(result).unwrap()),
                _ => assert!(classify_flush(result).is_err()),
            }
        }
        // Real nonblocking full-pipe EWOULDBLOCK: fill a socketpair until
        // writable readiness is absent, drain the peer, then recover.
        let (mut send, mut recv) = UnixStream::pair().expect("socketpair");
        send.set_nonblocking(true).expect("send nonblocking");
        let chunk = [7u8; 4096];
        loop {
            match send.write(&chunk) {
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => panic!("unexpected fill write: {e}"),
            }
        }
        let mut pfds = [PollFd::new(&send, PollFlags::OUT)];
        assert_eq!(
            poll(
                &mut pfds,
                Some(&Timespec {
                    tv_sec: 0,
                    tv_nsec: 0
                })
            )
            .unwrap(),
            0
        );
        let mut buf = [0u8; 4096];
        recv.set_nonblocking(true).expect("recv nonblocking");
        while let Ok(n) = recv.read(&mut buf) {
            if n == 0 {
                break;
            }
        }
        let mut pfds = [PollFd::new(&send, PollFlags::OUT)];
        assert!(
            poll(
                &mut pfds,
                Some(&Timespec {
                    tv_sec: 0,
                    tv_nsec: 0
                })
            )
            .unwrap()
                > 0,
            "drained peer should make sender writable again"
        );
        assert!(send.write(&chunk).is_ok());
    }
}
