//! Default-suite tests for bounded real `wp_cursor_shape_manager_v1` (v2,
//! staging cursor-shape) authority support.
//!
//! Scope: global advertisement at version 2; `get_pointer` binding to the
//! connection's live `wl_pointer`; `set_shape` validation (1..=36 valid,
//! including v2 shapes 35/36, `invalid_shape` code 1 for 0 and >= 37 matching
//! pinned Hyprland 0.57.2 `src/protocols/CursorShape.cpp`); silent ignore of
//! unsolicited/stale serials and pre-enter requests; manager destroy no-op with
//! existing devices still usable; rebinding and a second device on the same
//! pointer; and protocol-error disconnect cleanup.
//!
//! Honest limitation: Pikes does not render a cursor image (same limitation as
//! the existing `wl_pointer.set_cursor` handling documented in
//! `docs/contracts.md`). These tests assert protocol negotiation, validation,
//! serial gating and lifecycle only; they do not assert any cursor pixels.

mod common;

use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::time::{Duration, Instant};

use common::{make_memfd, solid_pixels, SessionProc};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use wayland_client::globals::{registry_queue_init, GlobalList, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool,
    wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, QueueHandle, WEnum};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{
    self, Shape, WpCursorShapeDeviceV1,
};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_manager_v1::WpCursorShapeManagerV1;
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

const T: Duration = Duration::from_secs(10);
const MANAGER: &str = "wp_cursor_shape_manager_v1";
const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];

fn start_session() -> SessionProc {
    let sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    sess
}

fn active_connections(sess: &SessionProc) -> usize {
    sess.status()["active_connections"]
        .parse()
        .expect("active_connections")
}

fn wait_active_connections_below(sess: &SessionProc, baseline: usize, what: &str) {
    sess.wait_status(
        |s| {
            s.get("active_connections")
                .and_then(|v| v.parse::<usize>().ok())
                .is_some_and(|count| count < baseline)
        },
        T,
        what,
    );
}

fn ctl_ok(sess: &SessionProc, command: &str) -> String {
    let response = sess.ctl(command);
    assert!(
        response.starts_with("ok"),
        "ctl {command:?} failed: {response}"
    );
    response
}

#[derive(Default)]
struct CState {
    configured: bool,
    pointer_enters: Vec<u32>,
    callbacks: Vec<u64>,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for CState {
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

impl Dispatch<wl_callback::WlCallback, u64> for CState {
    fn event(
        state: &mut Self,
        _proxy: &wl_callback::WlCallback,
        _event: wl_callback::Event,
        label: &u64,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        state.callbacks.push(*label);
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for CState {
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

impl Dispatch<xdg_surface::XdgSurface, ()> for CState {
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
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for CState {
    fn event(
        _state: &mut Self,
        _toplevel: &xdg_toplevel::XdgToplevel,
        _event: xdg_toplevel::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for CState {
    fn event(
        state: &mut Self,
        _pointer: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wl_pointer::Event::Enter { serial, .. } = event {
            state.pointer_enters.push(serial);
        }
    }
}

delegate_noop!(CState: ignore wl_compositor::WlCompositor);
delegate_noop!(CState: ignore wl_surface::WlSurface);
delegate_noop!(CState: ignore wl_shm::WlShm);
delegate_noop!(CState: ignore wl_shm_pool::WlShmPool);
delegate_noop!(CState: ignore wl_buffer::WlBuffer);
delegate_noop!(CState: ignore wl_seat::WlSeat);
delegate_noop!(CState: ignore WpCursorShapeManagerV1);
delegate_noop!(CState: ignore WpCursorShapeDeviceV1);

struct CClient {
    conn: Connection,
    queue: EventQueue<CState>,
    state: CState,
    qh: QueueHandle<CState>,
    globals: GlobalList,
    _compositor: wl_compositor::WlCompositor,
    _wm_base: xdg_wm_base::XdgWmBase,
    _shm: wl_shm::WlShm,
    _pool: wl_shm_pool::WlShmPool,
    _file: File,
    _seat: wl_seat::WlSeat,
    pointer: wl_pointer::WlPointer,
    surface: wl_surface::WlSurface,
    _xdg_surface: xdg_surface::XdgSurface,
    _toplevel: xdg_toplevel::XdgToplevel,
    buffers: Vec<wl_buffer::WlBuffer>,
    next_frame: u64,
}

impl CClient {
    fn connect(socket_path: &Path) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, queue) =
            registry_queue_init::<CState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let qh = queue.handle();
        let compositor: wl_compositor::WlCompositor = globals
            .bind(&qh, 4..=4, ())
            .map_err(|e| format!("bind compositor: {e:?}"))?;
        let shm: wl_shm::WlShm = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind shm: {e:?}"))?;
        let wm_base: xdg_wm_base::XdgWmBase = globals
            .bind(&qh, 1..=2, ())
            .map_err(|e| format!("bind xdg_wm_base: {e:?}"))?;
        let seat: wl_seat::WlSeat = globals
            .bind(&qh, 5..=5, ())
            .map_err(|e| format!("bind wl_seat: {e:?}"))?;
        let pointer = seat.get_pointer(&qh, ());
        let surface = compositor.create_surface(&qh, ());
        let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        toplevel.set_title("pikes-cursor-shape-fixture".to_string());
        toplevel.set_app_id("pikes.cursor_shape.fixture".to_string());
        let size = 160u64 * 120 * 4;
        let file = make_memfd("pikes-cursor-shape-client-shm", size);
        let pool = shm.create_pool(file.as_fd(), size as i32, &qh, ());
        conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        surface.commit();
        conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        let mut client = Self {
            conn,
            queue,
            state: CState::default(),
            qh,
            globals,
            _compositor: compositor,
            _wm_base: wm_base,
            _shm: shm,
            _pool: pool,
            _file: file,
            _seat: seat,
            pointer,
            surface,
            _xdg_surface: xdg_surface,
            _toplevel: toplevel,
            buffers: Vec::new(),
            next_frame: 0,
        };
        client
            .pump_until(T, "initial configure", |s| s.configured)
            .map_err(|e| format!("initial configure: {e}"))?;
        Ok(client)
    }

    fn advertised_global_version(&self, interface: &str) -> Option<u32> {
        self.globals.contents().with_list(|list| {
            list.iter()
                .find(|global| global.interface == interface)
                .map(|global| global.version)
        })
    }

    fn bind_cursor_manager(&mut self) -> Result<WpCursorShapeManagerV1, String> {
        let manager: WpCursorShapeManagerV1 = self
            .globals
            .bind(&self.qh, 2..=2, ())
            .map_err(|e| format!("bind cursor shape manager: {e:?}"))?;
        self.flush()?;
        Ok(manager)
    }

    fn get_pointer_device(&mut self, manager: &WpCursorShapeManagerV1) -> WpCursorShapeDeviceV1 {
        let device = manager.get_pointer(&self.pointer, &self.qh, ());
        let _ = self.flush();
        device
    }

    fn set_shape(
        &mut self,
        device: &WpCursorShapeDeviceV1,
        serial: u32,
        shape: Shape,
    ) -> Result<(), String> {
        device.set_shape(serial, shape);
        self.flush()
    }

    fn map_solid(&mut self, color: [u8; 4], width: u32, height: u32) -> Result<(), String> {
        self._file
            .write_all_at(&solid_pixels(color, width, height), 0)
            .map_err(|e| format!("write shm: {e}"))?;
        let buffer = self._pool.create_buffer(
            0,
            width as i32,
            height as i32,
            (width * 4) as i32,
            wl_shm::Format::Xrgb8888,
            &self.qh,
            (),
        );
        let label = self.next_frame;
        self.next_frame += 1;
        let _callback = self.surface.frame(&self.qh, label);
        self.surface.attach(Some(&buffer), 0, 0);
        self.surface.damage(0, 0, width as i32, height as i32);
        self.surface.commit();
        self.buffers.push(buffer);
        self.flush()?;
        self.pump_until(T, "map frame callback", |s| s.callbacks.contains(&label))
    }

    fn wait_pointer_enter_serial(
        &mut self,
        count: usize,
        timeout: Duration,
    ) -> Result<u32, String> {
        self.pump_until(timeout, "pointer enter", |s| {
            s.pointer_enters.len() >= count
        })?;
        self.state
            .pointer_enters
            .last()
            .copied()
            .ok_or_else(|| "missing pointer enter serial".to_string())
    }

    fn flush(&mut self) -> Result<(), String> {
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn pump_step(&mut self, timeout: Duration) -> Result<bool, String> {
        let _ = self.queue.dispatch_pending(&mut self.state);
        if self.conn.protocol_error().is_some() {
            return Ok(false);
        }
        let Some(guard) = self.queue.prepare_read() else {
            return Ok(false);
        };
        let fd = guard.connection_fd();
        let mut pfds = [PollFd::from_borrowed_fd(
            fd,
            PollFlags::IN | PollFlags::HUP | PollFlags::ERR,
        )];
        let ts = Timespec {
            tv_sec: timeout.as_secs() as i64,
            tv_nsec: timeout.subsec_nanos() as i64,
        };
        let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
        if ready {
            let _ = guard.read();
        } else {
            drop(guard);
        }
        let _ = self.queue.dispatch_pending(&mut self.state);
        Ok(ready)
    }

    fn pump(&mut self, timeout: Duration) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if self.conn.protocol_error().is_some() {
                break;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            self.pump_step(remaining.min(Duration::from_millis(5)))?;
        }
        Ok(())
    }

    fn pump_until<F: FnMut(&CState) -> bool>(
        &mut self,
        timeout: Duration,
        what: &str,
        mut pred: F,
    ) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        loop {
            if pred(&self.state) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!("timeout waiting for {what}"));
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            self.pump_step(remaining.min(Duration::from_millis(5)))?;
        }
    }

    fn protocol_error_full(&self) -> Option<(u32, String, String)> {
        self.conn
            .protocol_error()
            .map(|error| (error.code, error.object_interface, error.message))
    }

    fn wait_protocol_error(&mut self, timeout: Duration) -> Option<(u32, String, String)> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(error) = self.protocol_error_full() {
                return Some(error);
            }
            if Instant::now() >= deadline {
                return None;
            }
            let _ = self.pump_step(Duration::from_millis(5));
        }
    }
}

#[test]
fn cursor_shape_global_v2_validates_serial_and_lifecycle() {
    let mut sess = start_session();
    let baseline = active_connections(&sess);
    let mut a = CClient::connect(&sess.socket_path).expect("connect client");
    assert_eq!(
        a.advertised_global_version(MANAGER),
        Some(2),
        "cursor shape manager must be advertised at version 2"
    );
    let manager = a.bind_cursor_manager().expect("bind manager");
    let device = a.get_pointer_device(&manager);

    // Before any pointer enter, an unsolicited serial is ignored silently.
    a.set_shape(&device, 0, Shape::Default)
        .expect("pre-enter set_shape");
    a.pump(Duration::from_millis(40)).expect("pump pre-enter");
    assert!(
        a.protocol_error_full().is_none(),
        "unsolicited serial must not raise a protocol error"
    );

    a.map_solid(COL_A, 160, 120).expect("map solid window");
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    let serial = a.wait_pointer_enter_serial(1, T).expect("pointer enter");
    assert_ne!(serial, 0, "pointer enter serial must be nonzero");
    a.set_shape(&device, serial, Shape::Pointer)
        .expect("valid set_shape");
    a.pump(Duration::from_millis(40)).expect("pump valid");
    assert!(
        a.protocol_error_full().is_none(),
        "matching enter serial is accepted"
    );

    // Stale serial is ignored per protocol.
    let stale = if serial == u32::MAX { 1 } else { serial + 1 };
    a.set_shape(&device, stale, Shape::Text)
        .expect("stale set_shape");
    a.pump(Duration::from_millis(40)).expect("pump stale");
    assert!(
        a.protocol_error_full().is_none(),
        "stale serial must be ignored without an error"
    );

    // Manager destroy is a valid no-op: existing devices remain valid.
    manager.destroy();
    a.flush().expect("flush manager destroy");
    a.pump(Duration::from_millis(40))
        .expect("pump manager destroy");
    assert!(
        a.protocol_error_full().is_none(),
        "manager destroy no error"
    );
    a.set_shape(&device, serial, Shape::Pointer)
        .expect("set_shape after manager destroy");
    a.pump(Duration::from_millis(40))
        .expect("pump after manager destroy");
    assert!(
        a.protocol_error_full().is_none(),
        "existing device survives manager destroy"
    );

    // Rebinding works and a second device for the same pointer accepts a v2
    // shape (36 = all_resize).
    let manager2 = a.bind_cursor_manager().expect("rebind manager");
    let device2 = a.get_pointer_device(&manager2);
    a.set_shape(&device2, serial, Shape::AllResize)
        .expect("v2 shape 36 set_shape");
    a.pump(Duration::from_millis(40)).expect("pump shape 36");
    assert!(
        a.protocol_error_full().is_none(),
        "rebound manager and v2 shape 36 accepted"
    );

    assert_eq!(
        active_connections(&sess),
        baseline + 1,
        "connection remains active after lifecycle requests"
    );
    let status = sess.status();
    assert!(status.contains_key("epoch"), "status still responds");
    drop(a);
    wait_active_connections_below(&sess, baseline + 1, "lifecycle client cleanup");
    sess.quit();
}

#[test]
fn cursor_shape_invalid_shape_raises_protocol_error() {
    let mut sess = start_session();
    let baseline = active_connections(&sess);

    // Shape 0 is invalid: invalid_shape (code 1) on wp_cursor_shape_device_v1.
    let mut zero = CClient::connect(&sess.socket_path).expect("connect zero");
    assert_eq!(zero.advertised_global_version(MANAGER), Some(2));
    let manager0 = zero.bind_cursor_manager().expect("bind manager0");
    let device0 = zero.get_pointer_device(&manager0);
    zero.conn
        .send_request(
            &device0,
            wp_cursor_shape_device_v1::Request::SetShape {
                serial: 0,
                shape: WEnum::Unknown(0),
            },
            None,
        )
        .expect("send raw shape 0");
    zero.flush().expect("flush shape 0");
    let (code, interface, message) = zero.wait_protocol_error(T).expect("invalid_shape for 0");
    assert_eq!(code, 1, "invalid_shape error code: {message}");
    assert_eq!(interface, "wp_cursor_shape_device_v1");
    assert!(!message.is_empty(), "protocol error carries a message");
    drop(zero);
    wait_active_connections_below(&sess, baseline + 1, "shape 0 client cleanup");

    // Shape 37 is above the v2 maximum and also raises invalid_shape.
    let mut high = CClient::connect(&sess.socket_path).expect("connect high");
    let manager1 = high.bind_cursor_manager().expect("bind manager1");
    let device1 = high.get_pointer_device(&manager1);
    high.conn
        .send_request(
            &device1,
            wp_cursor_shape_device_v1::Request::SetShape {
                serial: 0,
                shape: WEnum::Unknown(37),
            },
            None,
        )
        .expect("send raw shape 37");
    high.flush().expect("flush shape 37");
    let (code, interface, message) = high.wait_protocol_error(T).expect("invalid_shape for 37");
    assert_eq!(code, 1, "invalid_shape error code: {message}");
    assert_eq!(interface, "wp_cursor_shape_device_v1");
    assert!(!message.is_empty(), "protocol error carries a message");
    drop(high);
    wait_active_connections_below(&sess, baseline + 1, "shape 37 client cleanup");

    // Valid v2 shape 36 (all_resize) with the matching enter serial is accepted.
    let mut valid = CClient::connect(&sess.socket_path).expect("connect valid");
    let manager2 = valid.bind_cursor_manager().expect("bind manager2");
    let device2 = valid.get_pointer_device(&manager2);
    valid.map_solid(COL_A, 160, 120).expect("map solid");
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    let serial = valid
        .wait_pointer_enter_serial(1, T)
        .expect("pointer enter");
    valid
        .set_shape(&device2, serial, Shape::AllResize)
        .expect("set v2 shape 36");
    valid
        .pump(Duration::from_millis(40))
        .expect("pump shape 36");
    assert!(
        valid.protocol_error_full().is_none(),
        "valid v2 shape 36 accepted"
    );
    drop(valid);
    wait_active_connections_below(&sess, baseline + 1, "valid shape client cleanup");
    assert_eq!(
        active_connections(&sess),
        baseline,
        "authority remains healthy after protocol errors"
    );
    sess.quit();
}
