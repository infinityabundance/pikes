//! `pikes lock-client` fixture process for the bounded M1.4 lock court.
//!
//! Non-default, feature-gated (`lock-fixture`) test helper: a real Wayland
//! client using the pinned `wayland-client` dependency. It requests an
//! `ext_session_lock_v1`, creates/acks/commits one lock surface for the single
//! advertised output, records lock/lock-surface/seat events to optional proof
//! files, and performs `unlock_and_destroy` when `<unlock-file>` contains
//! `unlock` when `<unlock-file>` contains
//! `unlock`. It never reconnects and never imports authority internals.
//!
//! Test-only takeover mode (`--takeover --ctl-socket PATH --auth-file PATH`)
//! performs the authority's documented authenticated-takeover handshake: it
//! requests a one-shot challenge on the private control socket, checks a local
//! test credential file (fixture-only local authentication; the authority never
//! handles credentials) and sends `lock-takeover-authorize NONCE` before
//! requesting a new lock. Without a valid credential file it never authorizes
//! and only proves the authority rejects the unauthenticated request.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use pikes::core::theme::{parse_hex_rgb, rgb_to_xrgb_bytes};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::fs::{ftruncate, memfd_create, MemfdFlags};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_output, wl_pointer, wl_registry,
    wl_seat, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, QueueHandle, WEnum};
use wayland_protocols::ext::session_lock::v1::client::{
    ext_session_lock_manager_v1, ext_session_lock_surface_v1, ext_session_lock_v1,
};

struct LockClientState {
    status_path: Option<PathBuf>,
    input_proof: Option<PathBuf>,
    configures: Vec<(u32, u32, u32)>,
    locked: u32,
    finished: u32,
    synced: bool,
    keys: Vec<(u32, u32)>,
    buttons: Vec<(u32, u32)>,
}

impl LockClientState {
    fn new(status_path: Option<PathBuf>, input_proof: Option<PathBuf>) -> Self {
        Self {
            status_path,
            input_proof,
            configures: Vec::new(),
            locked: 0,
            finished: 0,
            synced: false,
            keys: Vec::new(),
            buttons: Vec::new(),
        }
    }

    fn record_status(&self, line: &str) {
        if let Some(path) = &self.status_path {
            append_line(path, line);
        }
    }

    fn record_input(&self, line: &str) {
        if let Some(path) = &self.input_proof {
            append_line(path, line);
        }
    }
}

fn append_line(path: &Path, line: &str) {
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{line}");
        let _ = file.flush();
    }
}

impl Dispatch<ext_session_lock_v1::ExtSessionLockV1, ()> for LockClientState {
    fn event(
        state: &mut Self,
        _proxy: &ext_session_lock_v1::ExtSessionLockV1,
        event: ext_session_lock_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            ext_session_lock_v1::Event::Locked => {
                state.locked = state.locked.saturating_add(1);
                state.record_status("locked");
            }
            ext_session_lock_v1::Event::Finished => {
                state.finished = state.finished.saturating_add(1);
                state.record_status("finished");
            }
            _ => {}
        }
    }
}

impl Dispatch<ext_session_lock_surface_v1::ExtSessionLockSurfaceV1, ()> for LockClientState {
    fn event(
        state: &mut Self,
        _proxy: &ext_session_lock_surface_v1::ExtSessionLockSurfaceV1,
        event: ext_session_lock_surface_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let ext_session_lock_surface_v1::Event::Configure {
            serial,
            width,
            height,
        } = event
        {
            state.configures.push((serial, width, height));
            state.record_status(&format!("configure {serial} {width} {height}"));
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for LockClientState {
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

impl Dispatch<wl_keyboard::WlKeyboard, ()> for LockClientState {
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
            wl_keyboard::Event::Enter { keys, .. } => {
                let mut decoded = Vec::new();
                for chunk in keys.as_chunks::<4>().0 {
                    decoded.push(u32::from_ne_bytes(*chunk));
                }
                let list = decoded
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(",");
                state.record_input(&format!("keyboard-enter keys={list}"));
            }
            wl_keyboard::Event::Leave { .. } => state.record_input("keyboard-leave"),
            wl_keyboard::Event::Key {
                key,
                state: key_state,
                ..
            } => {
                let value = match key_state {
                    WEnum::Value(wl_keyboard::KeyState::Released) => 0,
                    WEnum::Value(wl_keyboard::KeyState::Pressed) => 1,
                    WEnum::Value(_) => 2,
                    WEnum::Unknown(value) => value,
                };
                state.keys.push((key, value));
                state.record_input(&format!("key {key} {value}"));
            }
            wl_keyboard::Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => state.record_input(&format!(
                "modifiers {mods_depressed} {mods_latched} {mods_locked} {group}"
            )),
            _ => {}
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for LockClientState {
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
            } => state.record_input(&format!("pointer-enter {surface_x} {surface_y}")),
            wl_pointer::Event::Leave { .. } => state.record_input("pointer-leave"),
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => state.record_input(&format!("pointer-motion {surface_x} {surface_y}")),
            wl_pointer::Event::Button {
                button,
                state: button_state,
                ..
            } => {
                let value = match button_state {
                    WEnum::Value(wl_pointer::ButtonState::Released) => 0,
                    WEnum::Value(wl_pointer::ButtonState::Pressed) => 1,
                    WEnum::Value(_) => 2,
                    WEnum::Unknown(value) => value,
                };
                state.buttons.push((button, value));
                state.record_input(&format!("button {button} {value}"));
            }
            wl_pointer::Event::Axis { axis, value, .. } => {
                let axis = match axis {
                    WEnum::Value(wl_pointer::Axis::VerticalScroll) => 0,
                    WEnum::Value(wl_pointer::Axis::HorizontalScroll) => 1,
                    WEnum::Value(_) => 2,
                    WEnum::Unknown(value) => value,
                };
                state.record_input(&format!("axis {axis} {value}"));
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for LockClientState {
    fn event(
        state: &mut Self,
        _proxy: &wl_callback::WlCallback,
        event: wl_callback::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            state.synced = true;
        }
    }
}

delegate_noop!(LockClientState: ignore wl_compositor::WlCompositor);
delegate_noop!(LockClientState: ignore wl_surface::WlSurface);
delegate_noop!(LockClientState: ignore wl_shm::WlShm);
delegate_noop!(LockClientState: ignore wl_shm_pool::WlShmPool);
delegate_noop!(LockClientState: ignore wl_buffer::WlBuffer);
delegate_noop!(LockClientState: ignore wl_output::WlOutput);
delegate_noop!(LockClientState: ignore ext_session_lock_manager_v1::ExtSessionLockManagerV1);

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for LockClientState {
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

fn pump_dispatch(
    conn: &Connection,
    queue: &mut EventQueue<LockClientState>,
    state: &mut LockClientState,
) -> Result<(), String> {
    queue
        .dispatch_pending(state)
        .map_err(|e| format!("dispatch: {e:?}"))?;
    if let Some(guard) = queue.prepare_read() {
        let fd = guard.connection_fd();
        let ts = Timespec {
            tv_sec: 0,
            tv_nsec: 5_000_000,
        };
        let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
        let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
        if ready {
            match guard.read() {
                Ok(_) => {}
                Err(wayland_client::backend::WaylandError::Io(e))
                    if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(format!("read: {e:?}")),
            }
        } else {
            drop(guard);
        }
    }
    let _ = conn.flush();
    Ok(())
}

fn ctl_exchange(path: &Path, command: &str) -> Result<String, String> {
    let mut stream =
        UnixStream::connect(path).map_err(|e| format!("ctl connect {}: {e}", path.display()))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    stream
        .write_all(command.as_bytes())
        .map_err(|e| format!("ctl write: {e}"))?;
    stream
        .write_all(b"\n")
        .map_err(|e| format!("ctl write newline: {e}"))?;
    stream
        .shutdown(Shutdown::Write)
        .map_err(|e| format!("ctl shutdown: {e}"))?;
    let mut out = String::new();
    stream
        .read_to_string(&mut out)
        .map_err(|e| format!("ctl read: {e}"))?;
    Ok(out)
}

fn wait_until<F: FnMut(&LockClientState) -> bool>(
    conn: &Connection,
    queue: &mut EventQueue<LockClientState>,
    state: &mut LockClientState,
    timeout: Duration,
    what: &str,
    mut pred: F,
) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    loop {
        pump_dispatch(conn, queue, state)?;
        if pred(state) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!("timeout waiting for {what}"));
        }
    }
}

pub fn run_lock_client(args: &[String]) -> Result<(), String> {
    let mut socket: Option<PathBuf> = None;
    let mut color_hex: Option<String> = None;
    let mut width = 320u32;
    let mut height = 240u32;
    let mut status_path: Option<PathBuf> = None;
    let mut input_proof: Option<PathBuf> = None;
    let mut unlock_file: Option<PathBuf> = None;
    let mut ctl_socket: Option<PathBuf> = None;
    let mut takeover = false;
    let mut auth_file: Option<PathBuf> = None;
    let mut i = 0usize;
    while i < args.len() {
        let flag = args[i].as_str();
        let mut value = |name: &str| -> Result<String, String> {
            i += 1;
            args.get(i)
                .cloned()
                .ok_or_else(|| format!("missing value for {name}"))
        };
        match flag {
            "--socket" => socket = Some(PathBuf::from(value("--socket")?)),
            "--color" => color_hex = Some(value("--color")?),
            "--width" => {
                width = value("--width")?
                    .parse()
                    .map_err(|_| "invalid --width".to_string())?
            }
            "--height" => {
                height = value("--height")?
                    .parse()
                    .map_err(|_| "invalid --height".to_string())?
            }
            "--status" => status_path = Some(PathBuf::from(value("--status")?)),
            "--input-proof" => input_proof = Some(PathBuf::from(value("--input-proof")?)),
            "--unlock-file" => unlock_file = Some(PathBuf::from(value("--unlock-file")?)),
            "--ctl-socket" => ctl_socket = Some(PathBuf::from(value("--ctl-socket")?)),
            "--auth-file" => auth_file = Some(PathBuf::from(value("--auth-file")?)),
            "--takeover" => takeover = true,
            other => return Err(format!("unknown lock-client argument: {other}")),
        }
        i += 1;
    }
    let socket = socket.ok_or_else(|| "--socket required".to_string())?;
    let color_hex = color_hex.ok_or_else(|| "--color #RRGGBB required".to_string())?;
    let rgb = parse_hex_rgb(&color_hex).ok_or_else(|| "invalid --color".to_string())?;
    let color = rgb_to_xrgb_bytes(rgb);
    if width == 0
        || height == 0
        || width > pikes::core::MAX_SURFACE_DIM
        || height > pikes::core::MAX_SURFACE_DIM
    {
        return Err("invalid lock surface dimensions".to_string());
    }
    let stream = std::os::unix::net::UnixStream::connect(&socket)
        .map_err(|e| format!("connect {}: {e}", socket.display()))?;
    let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
    let (globals, mut event_queue) =
        registry_queue_init::<LockClientState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
    let qh = event_queue.handle();
    let compositor: wl_compositor::WlCompositor = globals
        .bind(&qh, 4..=4, ())
        .map_err(|e| format!("bind compositor: {e:?}"))?;
    let shm: wl_shm::WlShm = globals
        .bind(&qh, 1..=1, ())
        .map_err(|e| format!("bind shm: {e:?}"))?;
    let output: wl_output::WlOutput = globals
        .bind(&qh, 1..=4, ())
        .map_err(|e| format!("bind output: {e:?}"))?;
    let lock_manager: ext_session_lock_manager_v1::ExtSessionLockManagerV1 = globals
        .bind(&qh, 1..=1, ())
        .map_err(|e| format!("bind lock manager: {e:?}"))?;
    let seat: wl_seat::WlSeat = globals
        .bind(&qh, 5..=5, ())
        .map_err(|e| format!("bind seat: {e:?}"))?;
    let _keyboard = seat.get_keyboard(&qh, ());
    let _pointer = seat.get_pointer(&qh, ());
    let surface = compositor.create_surface(&qh, ());
    let bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|p| p.checked_mul(4))
        .ok_or_else(|| "surface byte size overflow".to_string())?;
    let fd = memfd_create(
        "pikes-lock-fixture-client",
        MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
    )
    .map_err(|e| format!("memfd: {e}"))?;
    ftruncate(&fd, bytes as u64).map_err(|e| format!("ftruncate: {e}"))?;
    let file = File::from(fd);
    let mut pixels = vec![0u8; bytes];
    for chunk in pixels.as_chunks_mut::<4>().0 {
        chunk.copy_from_slice(&color);
    }
    file.write_all_at(&pixels, 0)
        .map_err(|e| format!("write solid: {e}"))?;
    let pool = shm.create_pool(file.as_fd(), bytes as i32, &qh, ());
    let buffer = pool.create_buffer(
        0,
        width as i32,
        height as i32,
        (width * 4) as i32,
        wl_shm::Format::Xrgb8888,
        &qh,
        (),
    );

    let mut state = LockClientState::new(status_path.clone(), input_proof);
    if takeover {
        let ctl = ctl_socket
            .as_ref()
            .ok_or_else(|| "--ctl-socket required with --takeover".to_string())?;
        let response = ctl_exchange(ctl, "lock-takeover-challenge")?;
        let nonce = response
            .lines()
            .find_map(|line| {
                let trimmed = line.trim();
                let start = trimmed.find("nonce=")? + "nonce=".len();
                trimmed[start..]
                    .split_whitespace()
                    .next()
                    .and_then(|value| value.parse::<u64>().ok())
            })
            .ok_or_else(|| format!("takeover challenge failed: {response}"))?;
        state.record_status(&format!("takeover-challenge {nonce}"));
        let authorized = auth_file.as_ref().is_some_and(|path| {
            fs::read_to_string(path)
                .map(|text| text.lines().any(|line| line.trim() == "allow-takeover"))
                .unwrap_or(false)
        });
        if authorized {
            let response = ctl_exchange(ctl, &format!("lock-takeover-authorize {nonce}"))?;
            if !response.starts_with("ok") {
                state.record_status("auth-rejected");
                return Err(format!("takeover authorize failed: {response}"));
            }
            state.record_status("auth-ok");
        } else {
            state.record_status("auth-denied");
        }
    }
    let lock = lock_manager.lock(&qh, ());
    state.record_status("requested");
    conn.flush().map_err(|e| format!("flush: {e:?}"))?;
    // A denied lock request receives `finished` immediately; an accepted one
    // receives nothing until get_lock_surface. Wait briefly for a rejection so
    // the fixture never sends get_lock_surface on an already-finished lock.
    let reject_deadline = Instant::now() + Duration::from_millis(100);
    while state.finished == 0 && Instant::now() < reject_deadline {
        pump_dispatch(&conn, &mut event_queue, &mut state)?;
    }
    if state.finished > 0 {
        state.record_status("rejected");
        conn.flush().map_err(|e| format!("flush rejected: {e:?}"))?;
        return Ok(());
    }
    let lock_surface = lock.get_lock_surface(&surface, &output, &qh, ());
    conn.flush().map_err(|e| format!("flush: {e:?}"))?;

    wait_until(
        &conn,
        &mut event_queue,
        &mut state,
        Duration::from_secs(10),
        "lock surface configure or finished",
        |s| !s.configures.is_empty() || s.finished > 0,
    )?;
    if state.finished > 0 {
        state.record_status("rejected");
        conn.flush().map_err(|e| format!("flush rejected: {e:?}"))?;
        return Ok(());
    }
    let (serial, _, _) = state.configures.last().copied().expect("configure");
    lock_surface.ack_configure(serial);
    surface.attach(Some(&buffer), 0, 0);
    surface.damage(0, 0, width as i32, height as i32);
    surface.commit();
    state.record_status(&format!("acked {serial}"));
    state.record_status("committed");
    conn.flush().map_err(|e| format!("flush: {e:?}"))?;
    wait_until(
        &conn,
        &mut event_queue,
        &mut state,
        Duration::from_secs(10),
        "locked event",
        |s| s.locked > 0,
    )?;

    loop {
        pump_dispatch(&conn, &mut event_queue, &mut state)?;
        if let Some(path) = &unlock_file {
            if fs::read_to_string(path).is_ok_and(|text| text.contains("unlock")) {
                lock.unlock_and_destroy();
                let _sync = conn.display().sync(&qh, ());
                state.record_status("unlock-requested");
                conn.flush().map_err(|e| format!("flush unlock: {e:?}"))?;
                wait_until(
                    &conn,
                    &mut event_queue,
                    &mut state,
                    Duration::from_secs(5),
                    "unlock roundtrip sync",
                    |s| s.synced,
                )?;
                state.record_status("unlocked");
                return Ok(());
            }
        }
    }
}
