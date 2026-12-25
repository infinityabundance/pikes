//! Real Wayland SHM client fixture for the integrated guest session court.
//!
//! Compiled only with the non-default `drm-session-court` feature. This is a
//! separate process from the authority and workers: it connects over the guest
//! Wayland socket with `wayland-client`, binds compositor/xdg_wm_base/shm/seat,
//! creates an xdg_toplevel, commits deterministic XRGB8888 frames, waits for
//! frame callbacks and wl_buffer release events legally, overwrites its
//! released SHM backing without committing, and never reconnects. It is driven
//! by line commands on stdin from the court coordinator and reports bounded
//! `key=value` lines on stdout.

use std::fs::File;
use std::io::{self, BufRead, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use rustix::event::{poll, PollFd, PollFlags, Timespec};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_registry, wl_seat, wl_shm, wl_shm_pool,
    wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

const CLIENT_WIDTH: u32 = 160;
const CLIENT_HEIGHT: u32 = 120;
const CLIENT_STRIDE: u32 = CLIENT_WIDTH * 4;
const CLIENT_PIXEL_BYTES: usize = (CLIENT_WIDTH * CLIENT_HEIGHT * 4) as usize;

/// Client fixture pixel formula. The oracle keeps an independent copy of this
/// documented formula; the worker never computes or receives expected pixels.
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

#[derive(Default)]
struct ClientState {
    configured: bool,
    configure_count: u32,
    released: u64,
    callbacks_done: Vec<u64>,
    seat_capabilities: Option<u32>,
    seat_name: Option<String>,
    keymap_count: u32,
    keyboard_enters: u32,
    keyboard_leaves: u32,
    keyboard_enter_surfaces: Vec<u32>,
    key_events: Vec<(u32, u32)>,
    modifier_events: u32,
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
        xdg_surface: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            xdg_surface.ack_configure(serial);
            state.configured = true;
            state.configure_count = state.configure_count.saturating_add(1);
        }
    }
}

delegate_noop!(ClientState: ignore wl_compositor::WlCompositor);
delegate_noop!(ClientState: ignore wl_surface::WlSurface);
delegate_noop!(ClientState: ignore wl_shm::WlShm);
delegate_noop!(ClientState: ignore wl_shm_pool::WlShmPool);
delegate_noop!(ClientState: ignore xdg_toplevel::XdgToplevel);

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
                state.seat_capabilities = Some(match capabilities {
                    WEnum::Value(v) => v.bits(),
                    WEnum::Unknown(v) => v,
                });
            }
            wl_seat::Event::Name { name } => state.seat_name = Some(name),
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
                state.keymap_count = state.keymap_count.saturating_add(1);
                drop(fd);
            }
            wl_keyboard::Event::Enter {
                serial,
                surface,
                keys,
            } => {
                let _ = (serial, keys);
                state.keyboard_enters = state.keyboard_enters.saturating_add(1);
                state
                    .keyboard_enter_surfaces
                    .push(surface.id().protocol_id());
            }
            wl_keyboard::Event::Leave { .. } => {
                state.keyboard_leaves = state.keyboard_leaves.saturating_add(1);
            }
            wl_keyboard::Event::Key {
                serial,
                time,
                key,
                state: key_state,
            } => {
                let _ = (serial, time);
                let value = match key_state {
                    WEnum::Value(wl_keyboard::KeyState::Pressed) => 1,
                    WEnum::Value(wl_keyboard::KeyState::Released) => 0,
                    WEnum::Value(_) => 2,
                    WEnum::Unknown(v) => v,
                };
                state.key_events.push((key, value));
            }
            wl_keyboard::Event::Modifiers { .. } => {
                state.modifier_events = state.modifier_events.saturating_add(1);
            }
            wl_keyboard::Event::RepeatInfo { .. } => {}
            _ => {}
        }
    }
}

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
                "timeout waiting for {what}; configured={} released={} callbacks={} keys={}",
                state.configured,
                state.released,
                state.callbacks_done.len(),
                state.key_events.len()
            ));
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        let ms = remaining.as_millis().min(10) as i64;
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

struct GuestClient {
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

impl GuestClient {
    fn connect(socket_path: &Path) -> Result<Self, String> {
        let stream = UnixStream::connect(socket_path)
            .map_err(|e| format!("connect {}: {e}", socket_path.display()))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, mut event_queue) =
            registry_queue_init::<ClientState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let qh = event_queue.handle();
        let mut state = ClientState::default();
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

        let surface = compositor.create_surface(&qh, ());
        let surface_protocol_id = surface.id().protocol_id();
        let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        toplevel.set_title("pikes-session-fixture".to_string());
        toplevel.set_app_id("pikes.session.fixture".to_string());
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
            "pikes-session-client-shm",
            rustix::fs::MemfdFlags::CLOEXEC | rustix::fs::MemfdFlags::ALLOW_SEALING,
        )
        .map_err(|e| format!("memfd: {e}"))?;
        let size = CLIENT_PIXEL_BYTES;
        rustix::fs::ftruncate(&fd, size as u64).map_err(|e| format!("ftruncate: {e}"))?;
        let file = File::from(fd);
        let pool = shm.create_pool(file.as_fd(), size as i32, &qh, ());
        let buffer = pool.create_buffer(
            0,
            CLIENT_WIDTH as i32,
            CLIENT_HEIGHT as i32,
            CLIENT_STRIDE as i32,
            wl_shm::Format::Xrgb8888,
            &qh,
            (),
        );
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
        // The buffer is released; overwrite the client backing store without
        // committing. The authority's sealed snapshot must preserve the
        // committed pixels across worker replacement.
        let junk = frame ^ 0x00FF_FF00;
        self.write_pattern(junk)?;
        println!(
            "OVERWRITTEN frame={frame} released={} junk={junk} keys={} last_key={} enters={} leaves={} surface={}",
            self.state.released,
            self.state.key_events.len(),
            self.state.key_events.last().map(|k| k.0).unwrap_or(0),
            self.state.keyboard_enters,
            self.state.keyboard_leaves,
            self.surface_protocol_id,
        );
        let _ = io::stdout().flush();
        pump_until(
            &mut self.event_queue,
            &mut self.state,
            |s| s.callbacks_done.contains(&cb_seq),
            Duration::from_secs(45),
            "frame callback",
        )?;
        let cb_count = self
            .state
            .callbacks_done
            .iter()
            .filter(|&&s| s == cb_seq)
            .count();
        if cb_count != 1 {
            return Err(format!("callback {cb_seq} delivered {cb_count} times"));
        }
        let last_key_state = self.state.key_events.last().map(|k| k.1).unwrap_or(0);
        let enter_surface = self
            .state
            .keyboard_enter_surfaces
            .last()
            .copied()
            .unwrap_or(0);
        println!(
            "DONE frame={frame} callback={cb_seq} callbacks={} released={} keys={} last_key={} last_state={} enter_surface={enter_surface} enters={} leaves={} surface={} pid={} alive=yes",
            self.state.callbacks_done.len(),
            self.state.released,
            self.state.key_events.len(),
            self.state.key_events.last().map(|k| k.0).unwrap_or(0),
            last_key_state,
            self.state.keyboard_enters,
            self.state.keyboard_leaves,
            self.surface_protocol_id,
            std::process::id(),
        );
        let _ = io::stdout().flush();
        Ok(())
    }

    fn wait_key(&mut self, expected: usize, timeout_ms: u64) -> Result<(), String> {
        pump_until(
            &mut self.event_queue,
            &mut self.state,
            |s| s.key_events.len() >= expected,
            Duration::from_millis(timeout_ms),
            "synthetic key delivery",
        )?;
        let last = self.state.key_events.last().copied().unwrap_or((0, 0));
        println!(
            "KEYS count={} last_key={} last_state={} enter_surface={} enters={} leaves={} surface={} pid={}",
            self.state.key_events.len(),
            last.0,
            last.1,
            self.state
                .keyboard_enter_surfaces
                .last()
                .copied()
                .unwrap_or(0),
            self.state.keyboard_enters,
            self.state.keyboard_leaves,
            self.surface_protocol_id,
            std::process::id(),
        );
        let _ = io::stdout().flush();
        Ok(())
    }
}

fn sanitize_token(value: &str) -> String {
    value
        .chars()
        .map(|c| if c.is_whitespace() { '_' } else { c })
        .take(240)
        .collect()
}

fn run_client(socket: &Path) -> Result<(), String> {
    let mut client = GuestClient::connect(socket)?;
    println!(
        "READY pid={} surface={} seat_keyboard={} keymap={} enters={} leaves={} configure={}",
        std::process::id(),
        client.surface_protocol_id,
        u8::from(
            client
                .state
                .seat_capabilities
                .map(|c| c & 2 != 0)
                .unwrap_or(false)
        ),
        client.state.keymap_count,
        client.state.keyboard_enters,
        client.state.keyboard_leaves,
        client.state.configure_count,
    );
    let _ = io::stdout().flush();
    let stdin = io::stdin();
    let mut reader = io::BufReader::new(stdin.lock());
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader
            .read_line(&mut line)
            .map_err(|e| format!("read command: {e}"))?;
        if n == 0 {
            return Ok(());
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        match parts.as_slice() {
            ["COMMIT", frame] => {
                let frame: u32 = frame
                    .parse()
                    .map_err(|_| format!("invalid COMMIT frame: {frame}"))?;
                client.commit_frame(frame)?;
            }
            ["WAITKEY", expected, timeout_ms] => {
                let expected: usize = expected
                    .parse()
                    .map_err(|_| format!("invalid WAITKEY count: {expected}"))?;
                let timeout_ms: u64 = timeout_ms
                    .parse()
                    .map_err(|_| format!("invalid WAITKEY timeout: {timeout_ms}"))?;
                client.wait_key(expected, timeout_ms.min(60_000))?;
            }
            ["QUIT"] => {
                let _ = client.conn.flush();
                println!("BYE pid={}", std::process::id());
                let _ = io::stdout().flush();
                return Ok(());
            }
            _ => return Err(format!("unknown client command: {}", sanitize_token(&line))),
        }
    }
}

pub fn run_client_cli(args: &[String]) -> Result<(), String> {
    let mut socket: Option<std::path::PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--socket" => {
                i += 1;
                socket = Some(std::path::PathBuf::from(
                    args.get(i)
                        .ok_or_else(|| "--socket requires a value".to_string())?,
                ));
            }
            other => return Err(format!("unknown drm-session-client argument: {other}")),
        }
        i += 1;
    }
    let socket = socket.ok_or_else(|| "--socket required".to_string())?;
    match run_client(&socket) {
        Ok(()) => Ok(()),
        Err(e) => {
            println!("ERR reason={}", sanitize_token(&e));
            let _ = io::stdout().flush();
            Err(e)
        }
    }
}
