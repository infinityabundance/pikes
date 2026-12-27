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

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustix::event::{poll, PollFd, PollFlags, Timespec};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool,
    wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, QueueHandle, WEnum};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

use crate::backend::worker::{run_worker_with_presenter, FramePresenter, WorkerOptions};
use crate::core::OutputGeometry;

pub const NESTED_WIDTH: u32 = 1280;
pub const NESTED_HEIGHT: u32 = 720;
const FRAME_BYTES: usize = (NESTED_WIDTH as usize) * (NESTED_HEIGHT as usize) * 4;
/// Parent Hyprland 0.57.2 delivers wl_keyboard key events as Linux evdev
/// keycodes (observed pinned guest probe); the authority's normalized input
/// protocol also uses Linux input keycodes directly.
const KEYCODE_OFFSET: u32 = 0;
const MAX_INPUT_BUFFER: usize = 8192;
const PARENT_KEY_LOG_LIMIT: u64 = 48;

fn worker_note(text: &str) {
    eprintln!("PIKES-NESTED-WORKER: {text}");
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
    fn connect(socket: &Path) -> Result<Self, String> {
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
        forwarder.queue("hello caps=keyboard,pointer name=pikes-nested");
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

/// Input-only parent Wayland queue state (separate queue thread).
struct InputState {
    input: InputForwarder,
    _seat: wl_seat::WlSeat,
    _keyboard: wl_keyboard::WlKeyboard,
    _pointer: wl_pointer::WlPointer,
    keys_held: BTreeSet<u32>,
    buttons_held: BTreeSet<u32>,
    key_events: u64,
    modifier_events: u64,
    started: Instant,
    motion_events: u64,
    button_events: u64,
    axis_events: u64,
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
        if !self.keys_held.is_empty() {
            let keys: Vec<u32> = self.keys_held.iter().copied().collect();
            for key in keys {
                self.queue(&format!("key {key} released"));
            }
            self.keys_held.clear();
            self.queue("modifiers 0 0 0 0");
        }
    }

    fn release_buttons(&mut self) {
        if !self.buttons_held.is_empty() {
            let buttons: Vec<u32> = self.buttons_held.iter().copied().collect();
            for button in buttons {
                self.queue(&format!("pointer-button {button} released"));
            }
            self.buttons_held.clear();
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for InputState {
    fn event(
        _state: &mut Self,
        _seat: &wl_seat::WlSeat,
        _event: wl_seat::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for InputState {
    fn event(
        state: &mut Self,
        _keyboard: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Keymap { fd, .. } => {
                drop(fd);
            }
            wl_keyboard::Event::Leave { .. } => {
                state.release_keyboard();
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
                    return;
                }
                if state.key_events < PARENT_KEY_LOG_LIMIT {
                    worker_note(&format!(
                        "parent_key raw={key} evdev={evdev} state={raw} t_ms={}",
                        state.started.elapsed().as_millis()
                    ));
                }
                state.key_events = state.key_events.saturating_add(1);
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
                if state.modifier_events < 12 {
                    worker_note(&format!(
                        "parent_modifiers depressed={mods_depressed} latched={mods_latched} locked={mods_locked} group={group} t_ms={}",
                        state.started.elapsed().as_millis()
                    ));
                }
                state.modifier_events = state.modifier_events.saturating_add(1);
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
        _pointer: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter {
                surface_x,
                surface_y,
                ..
            } => {
                state.motion_events = state.motion_events.saturating_add(1);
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
                state.motion_events = state.motion_events.saturating_add(1);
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
                state.button_events = state.button_events.saturating_add(1);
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
                    return;
                }
                let axis_index = match axis {
                    WEnum::Value(wl_pointer::Axis::VerticalScroll) => 0,
                    WEnum::Value(wl_pointer::Axis::HorizontalScroll) => 1,
                    _ => return,
                };
                state.axis_events = state.axis_events.saturating_add(1);
                state.queue(&format!("pointer-axis {axis_index} {value:.3}"));
            }
            _ => {}
        }
    }
}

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

fn input_thread(
    conn: Connection,
    mut queue: EventQueue<InputState>,
    mut state: InputState,
    failed: Arc<AtomicBool>,
) {
    loop {
        if let Err(e) = queue.dispatch_pending(&mut state) {
            worker_note(&format!("input_dispatch_error={e:?}"));
            failed.store(true, Ordering::Relaxed);
            return;
        }
        if state.flush().is_err() {
            failed.store(true, Ordering::Relaxed);
            return;
        }
        if let Some(err) = state.error.take() {
            worker_note(&format!("input_error={err}"));
            failed.store(true, Ordering::Relaxed);
            return;
        }
        if conn.flush().is_err() {
            failed.store(true, Ordering::Relaxed);
            return;
        }
        if let Some(guard) = queue.prepare_read() {
            let fd = guard.connection_fd();
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: 200_000_000,
            };
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            match poll(&mut pfds, Some(&ts)) {
                Ok(n) if n > 0 => match guard.read() {
                    Ok(_) => {}
                    Err(wayland_client::backend::WaylandError::Io(e))
                        if e.kind() == io::ErrorKind::WouldBlock => {}
                    Err(e) => {
                        worker_note(&format!("input_read_error={e:?}"));
                        failed.store(true, Ordering::Relaxed);
                        return;
                    }
                },
                Ok(_) => drop(guard),
                Err(_) => {
                    failed.store(true, Ordering::Relaxed);
                    return;
                }
            }
        }
    }
}

struct ParentState {
    configured: bool,
    configure_count: u32,
    configure_serial: Option<u32>,
    closed: bool,
    buffer_busy: [bool; 2],
    released: u64,
}

impl ParentState {
    fn new() -> Self {
        Self {
            configured: false,
            configure_count: 0,
            configure_serial: None,
            closed: false,
            buffer_busy: [false; 2],
            released: 0,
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

struct NestedPresenter {
    conn: Connection,
    event_queue: EventQueue<ParentState>,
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
    presents: u64,
}

impl NestedPresenter {
    fn connect(input_socket: Option<&Path>) -> Result<Self, String> {
        let input = match input_socket {
            Some(path) => Some(InputForwarder::connect(path)?),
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
        let input_failed = Arc::new(AtomicBool::new(false));
        if let Some(forwarder) = input {
            // Dedicated input event queue thread so composition never stalls
            // parent keyboard/pointer forwarding to the authority.
            let input_queue = conn.new_event_queue::<InputState>();
            let qh_input = input_queue.handle();
            let input_seat: wl_seat::WlSeat = globals
                .bind(&qh_input, 1..=5, ())
                .map_err(|e| format!("bind input wl_seat: {e:?}"))?;
            let input_keyboard = input_seat.get_keyboard(&qh_input, ());
            let input_pointer = input_seat.get_pointer(&qh_input, ());
            let state = InputState {
                input: forwarder,
                _seat: input_seat,
                _keyboard: input_keyboard,
                _pointer: input_pointer,
                keys_held: BTreeSet::new(),
                buttons_held: BTreeSet::new(),
                key_events: 0,
                modifier_events: 0,
                started: Instant::now(),
                motion_events: 0,
                button_events: 0,
                axis_events: 0,
                error: None,
            };
            let thread_conn = conn.clone();
            let failed = input_failed.clone();
            let _ = std::thread::Builder::new()
                .name("pikes-nested-input".to_string())
                .spawn(move || input_thread(thread_conn, input_queue, state, failed))
                .map_err(|e| format!("spawn input thread: {e}"))?;
        };
        let state = ParentState::new();
        let surface = compositor.create_surface(&qh, ());
        let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        toplevel.set_title("pikes".to_string());
        toplevel.set_app_id("pikes".to_string());
        toplevel.set_min_size(NESTED_WIDTH as i32, NESTED_HEIGHT as i32);
        toplevel.set_max_size(NESTED_WIDTH as i32, NESTED_HEIGHT as i32);
        surface.commit();
        conn.flush()
            .map_err(|e| format!("flush parent requests: {e:?}"))?;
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
        let mut presenter = Self {
            conn,
            event_queue,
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
            presents: 0,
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

    fn pump_once(&mut self, timeout_ms: i32) -> Result<(), String> {
        if self.input_failed.load(Ordering::Relaxed) {
            return Err("nested input forwarder failed".to_string());
        }
        self.event_queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| format!("parent dispatch: {e:?}"))?;
        if let Some(guard) = self.event_queue.prepare_read() {
            let fd = guard.connection_fd();
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: i64::from(timeout_ms.max(0)) * 1_000_000,
            };
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                match guard.read() {
                    Ok(_) => {}
                    Err(wayland_client::backend::WaylandError::Io(e))
                        if e.kind() == io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("parent read: {e:?}")),
                }
            } else {
                drop(guard);
            }
        }
        self.event_queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| format!("parent dispatch: {e:?}"))?;
        self.conn
            .flush()
            .map_err(|e| format!("parent flush: {e:?}"))?;
        if self.state.closed {
            return Err("parent closed nested window".to_string());
        }
        Ok(())
    }

    fn present(&mut self, pixels: &[u8]) -> Result<(), String> {
        if pixels.len() != FRAME_BYTES {
            return Err(format!(
                "nested frame size mismatch: {} != {FRAME_BYTES}",
                pixels.len()
            ));
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        let index = loop {
            if !self.state.buffer_busy[0] {
                break 0usize;
            }
            if !self.state.buffer_busy[1] {
                break 1usize;
            }
            if Instant::now() >= deadline {
                return Err("timeout waiting for parent wl_shm buffer release".to_string());
            }
            self.pump_once(5)?;
        };
        self.file
            .write_all_at(pixels, (index * FRAME_BYTES) as u64)
            .map_err(|e| format!("nested shm write: {e}"))?;
        self.surface.attach(Some(&self.buffers[index]), 0, 0);
        self.surface
            .damage(0, 0, NESTED_WIDTH as i32, NESTED_HEIGHT as i32);
        self.surface.commit();
        self.conn
            .flush()
            .map_err(|e| format!("nested commit flush: {e:?}"))?;
        self.state.buffer_busy[index] = true;
        self.presents = self.presents.saturating_add(1);
        if self.presents <= 3 || self.presents.is_multiple_of(50) {
            worker_note(&format!(
                "presented count={} buffer={index} released={}",
                self.presents, self.state.released
            ));
        }
        Ok(())
    }
}

impl FramePresenter for NestedPresenter {
    fn present_frame(
        &mut self,
        width: u32,
        height: u32,
        _frame_seq: u64,
        pixels: &[u8],
    ) -> Result<(), String> {
        if width != NESTED_WIDTH || height != NESTED_HEIGHT {
            return Err("nested presenter geometry must remain 1280x720".to_string());
        }
        self.present(pixels)
    }

    fn pump(&mut self) -> Result<(), String> {
        self.pump_once(0)
    }
}

pub fn run_nested_worker(
    options: WorkerOptions,
    input_socket: Option<PathBuf>,
) -> Result<(), String> {
    OutputGeometry::new(options.width, options.height)?;
    if options.width != NESTED_WIDTH || options.height != NESTED_HEIGHT {
        return Err(format!(
            "nested presenter requires fixed 1280x720 output (got {}x{})",
            options.width, options.height
        ));
    }
    let presenter = NestedPresenter::connect(input_socket.as_deref())?;
    worker_note(&format!(
        "start epoch={} pid={} input_source={}",
        options.epoch,
        std::process::id(),
        if input_socket.is_some() { "yes" } else { "no" }
    ));
    run_worker_with_presenter(options, Some(Box::new(presenter)))
}
