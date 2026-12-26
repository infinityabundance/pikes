//! Deterministic guest Wayland client fixture for the guest seat court
//! (`seat-client`, feature `seat-court`).
//!
//! Compiled only with the non-default `seat-court` feature and executed as a
//! separate process inside the disposable QEMU TCG guest. It binds
//! compositor/xdg_wm_base/shm/wl_seat v5, creates an xdg_toplevel, commits
//! deterministic SHM frames with frame callbacks/buffer release, and records
//! every keyboard/modifier/pointer protocol event (including serials) into a
//! proof file. It never reconnects and pumps Wayland events continuously so
//! input delivered while the coordinator is not issuing commands is observed
//! and proved.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rustix::event::{poll, PollFd, PollFlags, Timespec};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm,
    wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

const CLIENT_WIDTH: u32 = 160;
const CLIENT_HEIGHT: u32 = 120;
const CLIENT_STRIDE: u32 = CLIENT_WIDTH * 4;
const CLIENT_PIXEL_BYTES: usize = (CLIENT_WIDTH * CLIENT_HEIGHT * 4) as usize;

fn client_pattern(frame: u32, width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let b = x.wrapping_add(frame.wrapping_mul(7)) as u8;
            let g = y.wrapping_add(frame.wrapping_mul(13)) as u8;
            let r = frame.wrapping_mul(29).wrapping_add(17) as u8;
            out.extend_from_slice(&[b, g, r, 0xff]);
        }
    }
    out
}

struct ProofLog {
    file: Option<File>,
}

impl ProofLog {
    fn open(path: Option<&Path>) -> Result<Self, String> {
        let file = match path {
            Some(path) => Some(
                OpenOptions::new()
                    .create(true)
                    .truncate(true)
                    .write(true)
                    .open(path)
                    .map_err(|e| format!("open proof {}: {e}", path.display()))?,
            ),
            None => None,
        };
        Ok(Self { file })
    }

    fn record(&mut self, line: &str) {
        if let Some(file) = self.file.as_mut() {
            let _ = file.write_all(line.as_bytes());
            let _ = file.write_all(b"\n");
            let _ = file.flush();
        }
    }
}

struct ClientState {
    proof: ProofLog,
    configured: bool,
    configure_count: u32,
    released: u64,
    callbacks_done: Vec<u64>,
    seat_capabilities: Option<u32>,
    keymap_count: u32,
    keyboard_enters: u32,
    keyboard_leaves: u32,
    key_events: Vec<(u32, u32)>,
    pointer_enters: u32,
    pointer_leaves: u32,
    pointer_motions: u32,
    pointer_buttons: Vec<(u32, u32)>,
    pointer_axes: u32,
    pointer_frames: u32,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for ClientState {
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

impl Dispatch<wl_buffer::WlBuffer, ()> for ClientState {
    fn event(
        state: &mut Self,
        _proxy: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_buffer::Event::Release) {
            state.released = state.released.saturating_add(1);
        }
    }
}

impl Dispatch<wl_callback::WlCallback, u64> for ClientState {
    fn event(
        state: &mut Self,
        _proxy: &wl_callback::WlCallback,
        _event: wl_callback::Event,
        data: &u64,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        state.callbacks_done.push(*data);
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for ClientState {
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

impl Dispatch<xdg_surface::XdgSurface, ()> for ClientState {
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
            state.configure_count = state.configure_count.saturating_add(1);
            state.proof.record(&format!("configure serial={serial}"));
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for ClientState {
    fn event(
        state: &mut Self,
        _seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_seat::Event::Capabilities { capabilities } => {
                let bits = match capabilities {
                    WEnum::Value(v) => v.bits(),
                    WEnum::Unknown(v) => v,
                };
                state.seat_capabilities = Some(bits);
                state
                    .proof
                    .record(&format!("seat-capabilities bits={bits}"));
            }
            wl_seat::Event::Name { name } => {
                state.proof.record(&format!("seat-name name={name}"));
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for ClientState {
    fn event(
        state: &mut Self,
        _keyboard: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Keymap { format, fd, size } => {
                let _ = (format, size);
                drop(fd);
                state.keymap_count = state.keymap_count.saturating_add(1);
                state
                    .proof
                    .record(&format!("keymap count={}", state.keymap_count));
            }
            wl_keyboard::Event::Enter {
                serial,
                surface,
                keys,
            } => {
                let decoded: Vec<String> = keys
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|chunk| u32::from_ne_bytes(*chunk).to_string())
                    .collect();
                state.keyboard_enters = state.keyboard_enters.saturating_add(1);
                state.proof.record(&format!(
                    "keyboard-enter serial={serial} surface={} keys={}",
                    surface.id().protocol_id(),
                    decoded.join(",")
                ));
            }
            wl_keyboard::Event::Leave { serial, surface } => {
                state.keyboard_leaves = state.keyboard_leaves.saturating_add(1);
                state.proof.record(&format!(
                    "keyboard-leave serial={serial} surface={}",
                    surface.id().protocol_id()
                ));
            }
            wl_keyboard::Event::Key {
                serial,
                time,
                key,
                state: key_state,
            } => {
                let value = match key_state {
                    WEnum::Value(wl_keyboard::KeyState::Pressed) => 1,
                    WEnum::Value(wl_keyboard::KeyState::Released) => 0,
                    WEnum::Unknown(v) => v,
                    WEnum::Value(_) => 2,
                };
                state.key_events.push((key, value));
                state.proof.record(&format!(
                    "key serial={serial} time={time} key={key} state={value}"
                ));
            }
            wl_keyboard::Event::Modifiers {
                serial,
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
            } => {
                state.proof.record(&format!(
                    "modifiers serial={serial} depressed={mods_depressed} latched={mods_latched} locked={mods_locked} group={group}"
                ));
            }
            wl_keyboard::Event::RepeatInfo { rate, delay } => {
                state
                    .proof
                    .record(&format!("repeat-info rate={rate} delay={delay}"));
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for ClientState {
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
                serial,
                surface,
                surface_x,
                surface_y,
            } => {
                state.pointer_enters = state.pointer_enters.saturating_add(1);
                state.proof.record(&format!(
                    "pointer-enter serial={serial} surface={} x={surface_x:.1} y={surface_y:.1}",
                    surface.id().protocol_id()
                ));
            }
            wl_pointer::Event::Leave { serial, surface } => {
                state.pointer_leaves = state.pointer_leaves.saturating_add(1);
                state.proof.record(&format!(
                    "pointer-leave serial={serial} surface={}",
                    surface.id().protocol_id()
                ));
            }
            wl_pointer::Event::Motion {
                time,
                surface_x,
                surface_y,
            } => {
                state.pointer_motions = state.pointer_motions.saturating_add(1);
                state.proof.record(&format!(
                    "pointer-motion time={time} x={surface_x:.1} y={surface_y:.1}"
                ));
            }
            wl_pointer::Event::Button {
                serial,
                time,
                button,
                state: button_state,
            } => {
                let value = match button_state {
                    WEnum::Value(wl_pointer::ButtonState::Pressed) => 1,
                    WEnum::Value(wl_pointer::ButtonState::Released) => 0,
                    WEnum::Unknown(v) => v,
                    WEnum::Value(_) => 2,
                };
                state.pointer_buttons.push((button, value));
                state.proof.record(&format!(
                    "pointer-button serial={serial} time={time} button={button} state={value}"
                ));
            }
            wl_pointer::Event::Axis { time, axis, value } => {
                state.pointer_axes = state.pointer_axes.saturating_add(1);
                let axis_value = match axis {
                    WEnum::Value(wl_pointer::Axis::VerticalScroll) => 0,
                    WEnum::Value(wl_pointer::Axis::HorizontalScroll) => 1,
                    WEnum::Unknown(v) => v,
                    WEnum::Value(_) => 2,
                };
                state.proof.record(&format!(
                    "pointer-axis time={time} axis={axis_value} value={value:.3}"
                ));
            }
            wl_pointer::Event::Frame => {
                state.pointer_frames = state.pointer_frames.saturating_add(1);
                state.proof.record("pointer-frame");
            }
            _ => {}
        }
    }
}

delegate_noop!(ClientState: ignore wl_compositor::WlCompositor);
delegate_noop!(ClientState: ignore wl_surface::WlSurface);
delegate_noop!(ClientState: ignore wl_shm::WlShm);
delegate_noop!(ClientState: ignore wl_shm_pool::WlShmPool);
delegate_noop!(ClientState: ignore xdg_toplevel::XdgToplevel);

fn pump_until<F: FnMut(&ClientState) -> bool>(
    event_queue: &mut EventQueue<ClientState>,
    state: &mut ClientState,
    mut pred: F,
    timeout: Duration,
    what: &str,
) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    loop {
        event_queue
            .dispatch_pending(state)
            .map_err(|e| format!("dispatch: {e:?}"))?;
        if pred(state) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "timeout waiting for {what}; configured={} released={} callbacks={} keys={} enters={}",
                state.configured,
                state.released,
                state.callbacks_done.len(),
                state.key_events.len(),
                state.keyboard_enters
            ));
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        let ms = remaining.as_millis().min(5) as i64;
        let ts = Timespec {
            tv_sec: 0,
            tv_nsec: ms.max(1) * 1_000_000,
        };
        let Some(guard) = event_queue.prepare_read() else {
            continue;
        };
        let fd = guard.connection_fd();
        let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
        let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
        if ready {
            match guard.read() {
                Ok(_) => {}
                Err(wayland_client::backend::WaylandError::Io(e))
                    if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(format!("read: {e:?}")),
            }
        } else {
            drop(guard);
        }
    }
}

struct SeatClient {
    conn: Connection,
    event_queue: EventQueue<ClientState>,
    state: ClientState,
    qh: QueueHandle<ClientState>,
    _compositor: wl_compositor::WlCompositor,
    _wm_base: xdg_wm_base::XdgWmBase,
    _shm: wl_shm::WlShm,
    file: File,
    surface: wl_surface::WlSurface,
    surface_protocol_id: u32,
    _xdg_surface: xdg_surface::XdgSurface,
    _toplevel: xdg_toplevel::XdgToplevel,
    buffer: wl_buffer::WlBuffer,
    _pool: wl_shm_pool::WlShmPool,
    next_callback: u64,
    commits: u64,
}

impl SeatClient {
    fn connect(socket_path: &Path, proof: Option<&Path>) -> Result<Self, String> {
        let stream = UnixStream::connect(socket_path)
            .map_err(|e| format!("connect {}: {e}", socket_path.display()))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, mut event_queue) =
            registry_queue_init::<ClientState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let qh = event_queue.handle();
        let mut state = ClientState {
            proof: ProofLog::open(proof)?,
            configured: false,
            configure_count: 0,
            released: 0,
            callbacks_done: Vec::new(),
            seat_capabilities: None,
            keymap_count: 0,
            keyboard_enters: 0,
            keyboard_leaves: 0,
            key_events: Vec::new(),
            pointer_enters: 0,
            pointer_leaves: 0,
            pointer_motions: 0,
            pointer_buttons: Vec::new(),
            pointer_axes: 0,
            pointer_frames: 0,
        };
        let compositor: wl_compositor::WlCompositor = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind compositor: {e:?}"))?;
        let shm: wl_shm::WlShm = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind shm: {e:?}"))?;
        let wm_base: xdg_wm_base::XdgWmBase = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind xdg_wm_base: {e:?}"))?;
        let seat: wl_seat::WlSeat = globals
            .bind(&qh, 1..=5, ())
            .map_err(|e| format!("bind wl_seat: {e:?}"))?;
        let _keyboard = seat.get_keyboard(&qh, ());
        let _pointer = seat.get_pointer(&qh, ());
        let surface = compositor.create_surface(&qh, ());
        let surface_protocol_id = surface.id().protocol_id();
        let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        toplevel.set_title("pikes-seat-fixture".to_string());
        toplevel.set_app_id("pikes.seat.fixture".to_string());
        surface.commit();
        conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        pump_until(
            &mut event_queue,
            &mut state,
            |s| s.configure_count > 0 && s.seat_capabilities.is_some() && s.keymap_count > 0,
            Duration::from_secs(10),
            "initial configure/seat",
        )?;
        let fd = rustix::fs::memfd_create(
            "pikes-seat-client-shm",
            rustix::fs::MemfdFlags::CLOEXEC | rustix::fs::MemfdFlags::ALLOW_SEALING,
        )
        .map_err(|e| format!("memfd: {e}"))?;
        rustix::fs::ftruncate(&fd, CLIENT_PIXEL_BYTES as u64)
            .map_err(|e| format!("ftruncate: {e}"))?;
        let file = File::from(fd);
        let pool = shm.create_pool(file.as_fd(), CLIENT_PIXEL_BYTES as i32, &qh, ());
        let buffer = pool.create_buffer(
            0,
            CLIENT_WIDTH as i32,
            CLIENT_HEIGHT as i32,
            CLIENT_STRIDE as i32,
            wl_shm::Format::Xrgb8888,
            &qh,
            (),
        );
        state.proof.record(&format!(
            "ready pid={} surface={} seat_caps={} keymap={}",
            std::process::id(),
            surface_protocol_id,
            state.seat_capabilities.unwrap_or(0),
            state.keymap_count
        ));
        Ok(Self {
            conn,
            event_queue,
            state,
            qh,
            _compositor: compositor,
            _wm_base: wm_base,
            _shm: shm,
            file,
            surface,
            surface_protocol_id,
            _xdg_surface: xdg_surface,
            _toplevel: toplevel,
            buffer,
            _pool: pool,
            next_callback: 1,
            commits: 0,
        })
    }

    fn write_pattern(&self, frame: u32) -> Result<(), String> {
        let pixels = client_pattern(frame, CLIENT_WIDTH, CLIENT_HEIGHT);
        self.file
            .write_all_at(&pixels, 0)
            .map_err(|e| format!("write frame: {e}"))
    }

    fn commit_frame(&mut self, frame: u32) -> Result<(), String> {
        self.write_pattern(frame)?;
        self.surface.attach(Some(&self.buffer), 0, 0);
        self.surface
            .damage(0, 0, CLIENT_WIDTH as i32, CLIENT_HEIGHT as i32);
        let cb_seq = self.next_callback;
        self.next_callback = self.next_callback.saturating_add(1);
        let _callback = self.surface.frame(&self.qh, cb_seq);
        self.surface.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        self.commits = self.commits.saturating_add(1);
        let expected_release = self.commits;
        pump_until(
            &mut self.event_queue,
            &mut self.state,
            |s| s.released >= expected_release,
            Duration::from_secs(30),
            "buffer release",
        )?;
        // Overwrite released backing memory without committing so recovery
        // proves the authority-owned snapshot is what is restored.
        let junk = frame ^ 0x00FF_FF00;
        self.write_pattern(junk)?;
        pump_until(
            &mut self.event_queue,
            &mut self.state,
            |s| s.callbacks_done.contains(&cb_seq),
            Duration::from_secs(45),
            "frame callback",
        )?;
        let count = || {
            self.state
                .callbacks_done
                .iter()
                .filter(|&&s| s == cb_seq)
                .count()
        };
        if count() != 1 {
            return Err(format!("callback {cb_seq} delivered twice"));
        }
        self.state.proof.record(&format!(
            "commit frame={frame} callback={cb_seq} released={} keys={} buttons={} enters={} leaves={} pointer_enters={} pointer_motions={}",
            self.state.released,
            self.state.key_events.len(),
            self.state.pointer_buttons.len(),
            self.state.keyboard_enters,
            self.state.keyboard_leaves,
            self.state.pointer_enters,
            self.state.pointer_motions
        ));
        println!(
            "DONE frame={frame} callback={cb_seq} surface={} pid={} keys={} buttons={} keyboard_enters={} pointer_enters={} pointer_motions={}",
            self.surface_protocol_id,
            std::process::id(),
            self.state.key_events.len(),
            self.state.pointer_buttons.len(),
            self.state.keyboard_enters,
            self.state.pointer_enters,
            self.state.pointer_motions
        );
        let _ = io::stdout().flush();
        Ok(())
    }

    fn pump_once(&mut self, timeout_ms: i32) -> Result<(), String> {
        self.event_queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| format!("dispatch: {e:?}"))?;
        let mut wayland_fd = -1i32;
        if let Some(guard) = self.event_queue.prepare_read() {
            wayland_fd = guard.connection_fd().as_raw_fd();
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: i64::from(timeout_ms.max(1)) * 1_000_000,
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            match poll(&mut pfds, Some(&ts)) {
                Ok(n) if n > 0 => match guard.read() {
                    Ok(_) => {}
                    Err(wayland_client::backend::WaylandError::Io(e))
                        if e.kind() == io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("read: {e:?}")),
                },
                _ => drop(guard),
            }
        }
        let _ = wayland_fd;
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        self.event_queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| format!("dispatch: {e:?}"))?;
        Ok(())
    }
}

fn parse_commands_line(line: &str) -> Result<Vec<String>, String> {
    let tokens: Vec<String> = line.split_whitespace().map(str::to_string).collect();
    if tokens.is_empty() {
        return Ok(tokens);
    }
    match tokens[0].as_str() {
        "COMMIT" if tokens.len() == 2 => {
            tokens[1]
                .parse::<u32>()
                .map_err(|_| format!("invalid COMMIT frame: {}", tokens[1]))?;
            Ok(tokens)
        }
        "QUIT" if tokens.len() == 1 => Ok(tokens),
        other => Err(format!("unknown seat-client command: {other}")),
    }
}

fn run_client(socket: &Path, proof: Option<&Path>) -> Result<(), String> {
    let mut client = SeatClient::connect(socket, proof)?;
    println!(
        "READY pid={} surface={} seat_caps={} keymap={}",
        std::process::id(),
        client.surface_protocol_id,
        client.state.seat_capabilities.unwrap_or(0),
        client.state.keymap_count
    );
    let _ = io::stdout().flush();
    // Nonblocking stdin line accumulator polled together with Wayland events.
    // SAFETY: fd 0 is the process stdin descriptor; we only poll/read it here.
    unsafe {
        let flags = libc::fcntl(0, libc::F_GETFL);
        if flags >= 0 {
            let _ = libc::fcntl(0, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
    }
    let mut stdin_buf: Vec<u8> = Vec::new();
    loop {
        client.pump_once(10)?;
        let mut buf = [0u8; 128];
        // SAFETY: buf is a valid writable buffer for read(0, ...).
        let n = unsafe { libc::read(0, buf.as_mut_ptr().cast::<libc::c_void>(), buf.len()) };
        if n > 0 {
            for &b in &buf[..n as usize] {
                if b == b'\n' {
                    let line = String::from_utf8_lossy(&stdin_buf).to_string();
                    stdin_buf.clear();
                    let tokens = parse_commands_line(&line)?;
                    match tokens.as_slice() {
                        [cmd, frame] if cmd == "COMMIT" => {
                            let frame: u32 = frame
                                .parse()
                                .map_err(|_| "invalid COMMIT frame".to_string())?;
                            client.commit_frame(frame)?;
                        }
                        [cmd] if cmd == "QUIT" => {
                            let _ = client.conn.flush();
                            client.state.proof.record("quit");
                            println!("BYE pid={}", std::process::id());
                            let _ = io::stdout().flush();
                            return Ok(());
                        }
                        _ => {}
                    }
                } else if stdin_buf.len() < 256 {
                    stdin_buf.push(b);
                } else {
                    return Err("seat-client stdin line too long".to_string());
                }
            }
        } else if n == 0 {
            // stdin EOF: keep serving until killed/quit? Exit cleanly.
            client.state.proof.record("stdin-eof");
            return Ok(());
        }
        if n < 0 {
            let e = io::Error::last_os_error();
            if e.kind() != io::ErrorKind::WouldBlock && e.kind() != io::ErrorKind::Interrupted {
                return Err(format!("stdin read: {e}"));
            }
        }
    }
}

pub fn run_client_cli(args: &[String]) -> Result<(), String> {
    let mut socket: Option<PathBuf> = None;
    let mut proof: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--socket" => {
                i += 1;
                socket = Some(PathBuf::from(
                    args.get(i)
                        .ok_or_else(|| "--socket requires a value".to_string())?,
                ));
            }
            "--proof" => {
                i += 1;
                proof = Some(PathBuf::from(
                    args.get(i)
                        .ok_or_else(|| "--proof requires a value".to_string())?,
                ));
            }
            other => return Err(format!("unknown seat-client argument: {other}")),
        }
        i += 1;
    }
    let socket = socket.ok_or_else(|| "--socket required".to_string())?;
    // Touch the proof path existence check helper to keep diagnostics bounded.
    if let Some(path) = &proof {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
    }
    run_client(&socket, proof.as_deref())
}
