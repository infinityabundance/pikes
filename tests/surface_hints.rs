//! Default-suite tests for bounded real `wp_content_type_manager_v1` (v1) and
//! `wp_tearing_control_manager_v1` (v1) authority support.
//!
//! Honest scope notes:
//! - Pikes has no direct scanout or content-type-aware presentation path and
//!   never performs asynchronous page flips/tearing. Both hints are tracked
//!   with exact protocol lifecycle/error semantics but do not change rendering;
//!   these tests assert wire protocol behaviour, lifecycle/error handling and
//!   that ordinary commits (including mapped windows and role-less surfaces)
//!   continue to succeed.
//! - Double-buffered pending/committed state transitions are exercised by the
//!   module unit tests in `src/session/surface_hints.rs`, because the protocols
//!   expose no server-to-client events or state query.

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
    wl_buffer, wl_callback, wl_compositor, wl_registry, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, QueueHandle, WEnum};
use wayland_protocols::wp::content_type::v1::client::wp_content_type_manager_v1::WpContentTypeManagerV1;
use wayland_protocols::wp::content_type::v1::client::wp_content_type_v1::{
    self, Type as ContentType, WpContentTypeV1,
};
use wayland_protocols::wp::tearing_control::v1::client::wp_tearing_control_manager_v1::WpTearingControlManagerV1;
use wayland_protocols::wp::tearing_control::v1::client::wp_tearing_control_v1::{
    self, PresentationHint, WpTearingControlV1,
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

const T: Duration = Duration::from_secs(10);
const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
const CONTENT_MANAGER: &str = "wp_content_type_manager_v1";
const TEARING_MANAGER: &str = "wp_tearing_control_manager_v1";

#[derive(Default)]
struct HState {
    configured: bool,
    callbacks: Vec<u64>,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for HState {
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

impl Dispatch<wl_callback::WlCallback, u64> for HState {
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

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for HState {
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

impl Dispatch<xdg_surface::XdgSurface, ()> for HState {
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

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for HState {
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

delegate_noop!(HState: ignore wl_compositor::WlCompositor);
delegate_noop!(HState: ignore wl_surface::WlSurface);
delegate_noop!(HState: ignore wl_shm::WlShm);
delegate_noop!(HState: ignore wl_shm_pool::WlShmPool);
delegate_noop!(HState: ignore wl_buffer::WlBuffer);
delegate_noop!(HState: ignore WpContentTypeManagerV1);
delegate_noop!(HState: ignore WpContentTypeV1);
delegate_noop!(HState: ignore WpTearingControlManagerV1);
delegate_noop!(HState: ignore WpTearingControlV1);

struct HClient {
    conn: Connection,
    queue: EventQueue<HState>,
    state: HState,
    qh: QueueHandle<HState>,
    globals: GlobalList,
    compositor: wl_compositor::WlCompositor,
    file: File,
    pool: wl_shm_pool::WlShmPool,
    surface: wl_surface::WlSurface,
    _xdg_surface: xdg_surface::XdgSurface,
    _toplevel: xdg_toplevel::XdgToplevel,
    buffers: Vec<wl_buffer::WlBuffer>,
    next_frame: u64,
}

impl HClient {
    fn connect(socket_path: &Path) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, queue) =
            registry_queue_init::<HState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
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
        let surface = compositor.create_surface(&qh, ());
        let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        toplevel.set_title("pikes-surface-hints-fixture".to_string());
        toplevel.set_app_id("pikes.surface_hints.fixture".to_string());
        surface.commit();
        let width = pikes::core::OUTPUT_WIDTH;
        let height = pikes::core::OUTPUT_HEIGHT;
        let size = u64::from(width) * u64::from(height) * 4;
        let file = make_memfd("pikes-surface-hints-client-shm", size);
        let pool = shm.create_pool(file.as_fd(), size as i32, &qh, ());
        let mut client = Self {
            conn,
            queue,
            state: HState::default(),
            qh,
            globals,
            compositor,
            file,
            pool,
            surface,
            _xdg_surface: xdg_surface,
            _toplevel: toplevel,
            buffers: Vec::new(),
            next_frame: 0,
        };
        client.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        client.pump_until(T, "initial xdg configure", |s| s.configured)?;
        Ok(client)
    }

    fn advertised_global_version(&self, interface: &str) -> Option<u32> {
        self.globals.contents().with_list(|list| {
            list.iter()
                .find(|global| global.interface == interface)
                .map(|global| global.version)
        })
    }

    fn bind_content_manager(&mut self, max_version: u32) -> Result<WpContentTypeManagerV1, String> {
        let manager: WpContentTypeManagerV1 = self
            .globals
            .bind(&self.qh, 1..=max_version, ())
            .map_err(|e| format!("bind content type manager: {e:?}"))?;
        self.flush()?;
        Ok(manager)
    }

    fn bind_tearing_manager(
        &mut self,
        max_version: u32,
    ) -> Result<WpTearingControlManagerV1, String> {
        let manager: WpTearingControlManagerV1 =
            self.globals
                .bind(&self.qh, 1..=max_version, ())
                .map_err(|e| format!("bind tearing control manager: {e:?}"))?;
        self.flush()?;
        Ok(manager)
    }

    fn create_surface(&self) -> wl_surface::WlSurface {
        self.compositor.create_surface(&self.qh, ())
    }

    fn content_type(
        &mut self,
        manager: &WpContentTypeManagerV1,
        surface: &wl_surface::WlSurface,
    ) -> Result<WpContentTypeV1, String> {
        let object = manager.get_surface_content_type(surface, &self.qh, ());
        self.flush()?;
        Ok(object)
    }

    fn tearing_control(
        &mut self,
        manager: &WpTearingControlManagerV1,
        surface: &wl_surface::WlSurface,
    ) -> Result<WpTearingControlV1, String> {
        let object = manager.get_tearing_control(surface, &self.qh, ());
        self.flush()?;
        Ok(object)
    }

    fn set_content_type(
        &mut self,
        object: &WpContentTypeV1,
        value: ContentType,
    ) -> Result<(), String> {
        object.set_content_type(value);
        self.flush()
    }

    fn set_content_type_unknown(
        &mut self,
        object: &WpContentTypeV1,
        raw: u32,
    ) -> Result<(), String> {
        self.conn
            .send_request(
                object,
                wp_content_type_v1::Request::SetContentType {
                    content_type: WEnum::Unknown(raw),
                },
                None,
            )
            .map_err(|e| format!("raw content type: {e:?}"))?;
        self.flush()
    }

    fn set_presentation_hint(
        &mut self,
        object: &WpTearingControlV1,
        hint: PresentationHint,
    ) -> Result<(), String> {
        object.set_presentation_hint(hint);
        self.flush()
    }

    fn set_presentation_hint_unknown(
        &mut self,
        object: &WpTearingControlV1,
        raw: u32,
    ) -> Result<(), String> {
        self.conn
            .send_request(
                object,
                wp_tearing_control_v1::Request::SetPresentationHint {
                    hint: WEnum::Unknown(raw),
                },
                None,
            )
            .map_err(|e| format!("raw presentation hint: {e:?}"))?;
        self.flush()
    }

    fn destroy_content_type(&mut self, object: WpContentTypeV1) -> Result<(), String> {
        object.destroy();
        self.flush()
    }

    fn destroy_tearing_control(&mut self, object: WpTearingControlV1) -> Result<(), String> {
        object.destroy();
        self.flush()
    }

    fn commit(&mut self, surface: &wl_surface::WlSurface) -> Result<(), String> {
        surface.commit();
        self.flush()
    }

    fn destroy_surface(&mut self, surface: &wl_surface::WlSurface) -> Result<(), String> {
        surface.destroy();
        self.flush()
    }

    fn destroy_content_manager(&mut self, manager: WpContentTypeManagerV1) -> Result<(), String> {
        manager.destroy();
        self.flush()
    }

    fn destroy_tearing_manager(
        &mut self,
        manager: WpTearingControlManagerV1,
    ) -> Result<(), String> {
        manager.destroy();
        self.flush()
    }

    fn flush(&mut self) -> Result<(), String> {
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn commit_solid(&mut self, color: [u8; 4], width: u32, height: u32) -> Result<u64, String> {
        let pixels = solid_pixels(color, width, height);
        self.file
            .write_all_at(&pixels, 0)
            .map_err(|e| format!("write solid: {e}"))?;
        let buffer = self.pool.create_buffer(
            0,
            width as i32,
            height as i32,
            (width * 4) as i32,
            wl_shm::Format::Xrgb8888,
            &self.qh,
            (),
        );
        self.buffers.push(buffer.clone());
        let label = self.next_frame;
        self.next_frame += 1;
        let _ = self.surface.frame(&self.qh, label);
        self.surface.attach(Some(&buffer), 0, 0);
        self.surface.damage(0, 0, width as i32, height as i32);
        self.surface.commit();
        self.flush()?;
        Ok(label)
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

    fn pump_until<F: FnMut(&HState) -> bool>(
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

    fn wait_callback(&mut self, label: u64) -> Result<(), String> {
        self.pump_until(T, "frame callback", |s| s.callbacks.contains(&label))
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

fn wait_active_connections_at_least(sess: &SessionProc, target: usize, what: &str) {
    sess.wait_status(
        |s| {
            s.get("active_connections")
                .and_then(|v| v.parse::<usize>().ok())
                .is_some_and(|count| count >= target)
        },
        T,
        what,
    );
}

fn wait_output_seq_above(sess: &SessionProc, previous: u64, what: &str) -> u64 {
    let deadline = Instant::now() + T;
    loop {
        if let Some((header, _pixels)) = sess.read_output() {
            if header.seq > previous {
                return header.seq;
            }
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for output commit: {what}");
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn surface_hints_globals_v1_bind_manager_destroy_noop_and_rebind() {
    let mut sess = start_session();
    let mut a = HClient::connect(&sess.socket_path).expect("connect client");
    assert_eq!(a.advertised_global_version(CONTENT_MANAGER), Some(1));
    assert_eq!(a.advertised_global_version(TEARING_MANAGER), Some(1));
    let cm = a.bind_content_manager(1).expect("bind content manager");
    let tm = a.bind_tearing_manager(1).expect("bind tearing manager");
    let surface = a.create_surface();
    let content = a.content_type(&cm, &surface).expect("create content type");
    let tearing = a
        .tearing_control(&tm, &surface)
        .expect("create tearing control");

    for content_type in [
        ContentType::None,
        ContentType::Photo,
        ContentType::Video,
        ContentType::Game,
    ] {
        a.set_content_type(&content, content_type)
            .expect("set content type");
        a.set_presentation_hint(&tearing, PresentationHint::Async)
            .expect("set async hint");
        a.commit(&surface).expect("commit surface");
        a.set_presentation_hint(&tearing, PresentationHint::Vsync)
            .expect("set vsync hint");
        a.commit(&surface).expect("commit surface");
    }
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "hint set/commit must not raise a protocol error"
    );

    // Manager destroy is a valid no-op: existing per-surface objects stay usable.
    a.destroy_content_manager(cm)
        .expect("destroy content manager");
    a.destroy_tearing_manager(tm)
        .expect("destroy tearing manager");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "manager destroy must not raise a protocol error"
    );
    a.set_content_type(&content, ContentType::Photo)
        .expect("content object survives manager destroy");
    a.set_presentation_hint(&tearing, PresentationHint::Async)
        .expect("tearing object survives manager destroy");
    a.commit(&surface).expect("commit after manager destroy");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(a.protocol_error_full().is_none(), "no protocol error");

    // Rebinding works and new objects are created normally.
    let cm2 = a.bind_content_manager(1).expect("rebind content manager");
    let tm2 = a.bind_tearing_manager(1).expect("rebind tearing manager");
    let surface2 = a.create_surface();
    let content2 = a
        .content_type(&cm2, &surface2)
        .expect("create content type after rebind");
    let tearing2 = a
        .tearing_control(&tm2, &surface2)
        .expect("create tearing control after rebind");
    a.set_content_type(&content2, ContentType::Game)
        .expect("set content type after rebind");
    a.set_presentation_hint(&tearing2, PresentationHint::Async)
        .expect("set hint after rebind");
    a.commit(&surface2).expect("commit after rebind");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(a.protocol_error_full().is_none(), "no protocol error");
    a.destroy_content_manager(cm2)
        .expect("destroy rebound content manager");
    a.destroy_tearing_manager(tm2)
        .expect("destroy rebound tearing manager");
    sess.quit();
}

#[test]
fn content_type_values_duplicate_destroy_surface_and_disconnect() {
    let mut sess = start_session();
    let mut a = HClient::connect(&sess.socket_path).expect("connect client");
    let cm = a.bind_content_manager(1).expect("bind content manager");
    let surface = a.create_surface();
    let content = a.content_type(&cm, &surface).expect("create content type");
    for content_type in [
        ContentType::None,
        ContentType::Photo,
        ContentType::Video,
        ContentType::Game,
    ] {
        a.set_content_type(&content, content_type)
            .expect("set content type");
        a.commit(&surface).expect("commit");
    }
    // Unknown enum values are ignored without a protocol error.
    a.set_content_type_unknown(&content, 7)
        .expect("raw unknown content type");
    a.set_content_type(&content, ContentType::Photo)
        .expect("set photo");
    a.set_content_type_unknown(&content, 99)
        .expect("raw unknown content type after valid");
    a.commit(&surface).expect("commit");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "unknown content type values must not raise a protocol error"
    );

    // Destroy allows a new content type object for the same surface.
    a.destroy_content_type(content)
        .expect("destroy content type");
    a.commit(&surface).expect("commit revert");
    let content2 = a
        .content_type(&cm, &surface)
        .expect("recreate content type after destroy");
    a.set_content_type(&content2, ContentType::Game)
        .expect("set game");
    a.commit(&surface).expect("commit game");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "content type may be recreated after destroy"
    );

    // Destroying the surface makes the object inert and releases association.
    a.destroy_surface(&surface).expect("destroy surface");
    a.set_content_type(&content2, ContentType::Photo)
        .expect("inert content type request");
    let surface2 = a.create_surface();
    let content3 = a
        .content_type(&cm, &surface2)
        .expect("create content type on new surface");
    a.set_content_type(&content3, ContentType::Video)
        .expect("set video");
    a.commit(&surface2).expect("commit new surface");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "surface destroy must make the old object inert without error"
    );

    // Duplicate creation raises already_constructed (0) on the manager.
    let before_b = active_connections(&sess);
    let mut b = HClient::connect(&sess.socket_path).expect("connect duplicate client");
    let cm_b = b.bind_content_manager(1).expect("bind manager b");
    let surface_b = b.create_surface();
    let first = b
        .content_type(&cm_b, &surface_b)
        .expect("first content type");
    b.set_content_type(&first, ContentType::Photo)
        .expect("set photo b");
    b.commit(&surface_b).expect("commit b");
    let _second = b
        .content_type(&cm_b, &surface_b)
        .expect("duplicate request");
    let (code, interface, message) = b
        .wait_protocol_error(T)
        .expect("duplicate content type must raise a protocol error");
    assert_eq!(code, 0, "already_constructed error code: {message}");
    assert_eq!(
        interface, CONTENT_MANAGER,
        "error must be posted on the manager resource"
    );
    drop(b);
    wait_active_connections_below(&sess, before_b + 1, "duplicate client cleanup");

    // Disconnect cleanup leaves the authority healthy for other clients.
    let baseline = active_connections(&sess);
    let mut c = HClient::connect(&sess.socket_path).expect("connect disconnect client");
    let cm_c = c.bind_content_manager(1).expect("bind manager c");
    let surface_c = c.create_surface();
    let content_c = c.content_type(&cm_c, &surface_c).expect("content type c");
    c.set_content_type(&content_c, ContentType::Photo)
        .expect("set photo c");
    c.commit(&surface_c).expect("commit c");
    wait_active_connections_at_least(&sess, baseline + 1, "disconnect client accepted");
    let with_c = active_connections(&sess);
    drop(c);
    wait_active_connections_below(&sess, with_c, "disconnect cleanup");
    let mut d = HClient::connect(&sess.socket_path).expect("connect after disconnect");
    let cm_d = d.bind_content_manager(1).expect("bind manager d");
    let surface_d = d.create_surface();
    let content_d = d
        .content_type(&cm_d, &surface_d)
        .expect("content type after disconnect");
    d.set_content_type(&content_d, ContentType::Photo)
        .expect("set photo d");
    d.commit(&surface_d).expect("commit d");
    d.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        d.protocol_error_full().is_none(),
        "disconnect cleanup must not affect other connections"
    );
    sess.quit();
}

#[test]
fn content_type_is_bounded_per_connection() {
    let mut sess = start_session();
    let mut a = HClient::connect(&sess.socket_path).expect("connect client");
    let cm = a.bind_content_manager(1).expect("bind content manager");
    let mut surfaces = Vec::new();
    let mut objects = Vec::new();
    for _ in 0..8 {
        let surface = a.create_surface();
        let object = a.content_type(&cm, &surface).expect("create content type");
        a.set_content_type(&object, ContentType::Video)
            .expect("set video");
        a.commit(&surface).expect("commit");
        surfaces.push(surface);
        objects.push(object);
    }
    // Ninth surface is over the per-connection bound: the new object is inert,
    // so a second inert creation on the same surface is not a duplicate error.
    let ninth = a.create_surface();
    let _first_inert = a.content_type(&cm, &ninth).expect("ninth creation");
    let _second_inert = a
        .content_type(&cm, &ninth)
        .expect("second over-limit creation");
    a.commit(&ninth).expect("commit ninth");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "over-limit creation must leave the new object inert"
    );
    // Existing objects still work.
    for (surface, object) in surfaces.iter().zip(objects.iter()) {
        a.set_content_type(object, ContentType::Photo)
            .expect("set photo existing");
        a.commit(surface).expect("commit existing");
    }
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "existing content type objects remain usable at the bound"
    );
    sess.quit();
}

#[test]
fn tearing_control_values_duplicate_destroy_surface_and_disconnect() {
    let mut sess = start_session();
    let mut a = HClient::connect(&sess.socket_path).expect("connect client");
    let tm = a.bind_tearing_manager(1).expect("bind tearing manager");
    let surface = a.create_surface();
    let tearing = a
        .tearing_control(&tm, &surface)
        .expect("create tearing control");
    for hint in [PresentationHint::Vsync, PresentationHint::Async] {
        a.set_presentation_hint(&tearing, hint).expect("set hint");
        a.commit(&surface).expect("commit");
    }
    a.set_presentation_hint_unknown(&tearing, 7)
        .expect("raw unknown hint");
    a.set_presentation_hint(&tearing, PresentationHint::Async)
        .expect("set async");
    a.set_presentation_hint_unknown(&tearing, 99)
        .expect("raw unknown hint after valid");
    a.commit(&surface).expect("commit");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "unknown presentation hints must not raise a protocol error"
    );

    // Destroy allows a new tearing control object for the same surface.
    a.destroy_tearing_control(tearing)
        .expect("destroy tearing control");
    a.commit(&surface).expect("commit revert");
    let tearing2 = a
        .tearing_control(&tm, &surface)
        .expect("recreate tearing control after destroy");
    a.set_presentation_hint(&tearing2, PresentationHint::Async)
        .expect("set async");
    a.commit(&surface).expect("commit");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "tearing control may be recreated after destroy"
    );

    // Destroying the surface makes the object inert.
    a.destroy_surface(&surface).expect("destroy surface");
    a.set_presentation_hint(&tearing2, PresentationHint::Async)
        .expect("inert tearing request");
    let surface2 = a.create_surface();
    let tearing3 = a
        .tearing_control(&tm, &surface2)
        .expect("create tearing control on new surface");
    a.set_presentation_hint(&tearing3, PresentationHint::Async)
        .expect("set async");
    a.commit(&surface2).expect("commit new surface");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "surface destroy must make the old tearing object inert"
    );

    // Duplicate creation raises tearing_control_exists (0) on the manager.
    let before_b = active_connections(&sess);
    let mut b = HClient::connect(&sess.socket_path).expect("connect duplicate client");
    let tm_b = b.bind_tearing_manager(1).expect("bind tearing manager b");
    let surface_b = b.create_surface();
    let first = b
        .tearing_control(&tm_b, &surface_b)
        .expect("first tearing control");
    b.set_presentation_hint(&first, PresentationHint::Async)
        .expect("set async b");
    b.commit(&surface_b).expect("commit b");
    let _second = b
        .tearing_control(&tm_b, &surface_b)
        .expect("duplicate tearing request");
    let (code, interface, message) = b
        .wait_protocol_error(T)
        .expect("duplicate tearing control must raise a protocol error");
    assert_eq!(code, 0, "tearing_control_exists error code: {message}");
    assert_eq!(
        interface, TEARING_MANAGER,
        "error must be posted on the tearing manager resource"
    );
    drop(b);
    wait_active_connections_below(&sess, before_b + 1, "duplicate client cleanup");

    // Disconnect cleanup leaves the authority healthy.
    let baseline = active_connections(&sess);
    let mut c = HClient::connect(&sess.socket_path).expect("connect disconnect client");
    let tm_c = c.bind_tearing_manager(1).expect("bind tearing manager c");
    let surface_c = c.create_surface();
    let tearing_c = c
        .tearing_control(&tm_c, &surface_c)
        .expect("tearing control c");
    c.set_presentation_hint(&tearing_c, PresentationHint::Async)
        .expect("set async c");
    c.commit(&surface_c).expect("commit c");
    wait_active_connections_at_least(&sess, baseline + 1, "disconnect client accepted");
    let with_c = active_connections(&sess);
    drop(c);
    wait_active_connections_below(&sess, with_c, "disconnect cleanup");
    let mut d = HClient::connect(&sess.socket_path).expect("connect after disconnect");
    let tm_d = d.bind_tearing_manager(1).expect("bind tearing manager d");
    let surface_d = d.create_surface();
    let tearing_d = d
        .tearing_control(&tm_d, &surface_d)
        .expect("tearing control after disconnect");
    d.set_presentation_hint(&tearing_d, PresentationHint::Async)
        .expect("set async d");
    d.commit(&surface_d).expect("commit d");
    d.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        d.protocol_error_full().is_none(),
        "disconnect cleanup must not affect other connections"
    );
    sess.quit();
}

#[test]
fn tearing_control_is_bounded_per_connection() {
    let mut sess = start_session();
    let mut a = HClient::connect(&sess.socket_path).expect("connect client");
    let tm = a.bind_tearing_manager(1).expect("bind tearing manager");
    let mut surfaces = Vec::new();
    let mut objects = Vec::new();
    for _ in 0..8 {
        let surface = a.create_surface();
        let object = a
            .tearing_control(&tm, &surface)
            .expect("create tearing control");
        a.set_presentation_hint(&object, PresentationHint::Async)
            .expect("set async");
        a.commit(&surface).expect("commit");
        surfaces.push(surface);
        objects.push(object);
    }
    let ninth = a.create_surface();
    let _first_inert = a.tearing_control(&tm, &ninth).expect("ninth creation");
    let _second_inert = a
        .tearing_control(&tm, &ninth)
        .expect("second over-limit creation");
    a.commit(&ninth).expect("commit ninth");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "over-limit tearing creation must leave the new object inert"
    );
    for (surface, object) in surfaces.iter().zip(objects.iter()) {
        a.set_presentation_hint(object, PresentationHint::Vsync)
            .expect("set vsync existing");
        a.commit(surface).expect("commit existing");
    }
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "existing tearing objects remain usable at the bound"
    );
    sess.quit();
}

#[test]
fn surface_hints_two_clients_and_second_surface_are_independent() {
    let mut sess = start_session();
    let mut a = HClient::connect(&sess.socket_path).expect("connect client a");
    let mut b = HClient::connect(&sess.socket_path).expect("connect client b");
    let cm_a = a.bind_content_manager(1).expect("bind manager a");
    let tm_a = a.bind_tearing_manager(1).expect("bind tearing manager a");
    let cm_b = b.bind_content_manager(1).expect("bind manager b");
    let tm_b = b.bind_tearing_manager(1).expect("bind tearing manager b");
    let surface_a = a.create_surface();
    let content_a = a.content_type(&cm_a, &surface_a).expect("content a");
    let tearing_a = a.tearing_control(&tm_a, &surface_a).expect("tearing a");
    a.set_content_type(&content_a, ContentType::Photo)
        .expect("set photo a");
    a.set_presentation_hint(&tearing_a, PresentationHint::Async)
        .expect("set async a");
    a.commit(&surface_a).expect("commit a");
    let surface_b1 = b.create_surface();
    let surface_b2 = b.create_surface();
    let content_b1 = b.content_type(&cm_b, &surface_b1).expect("content b1");
    let content_b2 = b.content_type(&cm_b, &surface_b2).expect("content b2");
    let tearing_b1 = b.tearing_control(&tm_b, &surface_b1).expect("tearing b1");
    let tearing_b2 = b.tearing_control(&tm_b, &surface_b2).expect("tearing b2");
    b.set_content_type(&content_b1, ContentType::Video)
        .expect("set video b1");
    b.set_content_type(&content_b2, ContentType::Game)
        .expect("set game b2");
    b.set_presentation_hint(&tearing_b1, PresentationHint::Async)
        .expect("set async b1");
    b.set_presentation_hint(&tearing_b2, PresentationHint::Vsync)
        .expect("set vsync b2");
    b.commit(&surface_b1).expect("commit b1");
    b.commit(&surface_b2).expect("commit b2");
    a.pump(Duration::from_millis(40)).expect("pump a");
    b.pump(Duration::from_millis(40)).expect("pump b");
    assert!(a.protocol_error_full().is_none(), "client a healthy");
    assert!(b.protocol_error_full().is_none(), "client b healthy");

    // Second surface in client b is independent: destroying its objects does
    // not disturb the first surface, and rebuilding them works immediately.
    b.destroy_content_type(content_b2)
        .expect("destroy content b2");
    b.destroy_tearing_control(tearing_b2)
        .expect("destroy tearing b2");
    b.commit(&surface_b2).expect("commit b2 revert");
    b.set_content_type(&content_b1, ContentType::Photo)
        .expect("b1 still works");
    b.set_presentation_hint(&tearing_b1, PresentationHint::Async)
        .expect("t1 still works");
    b.commit(&surface_b1).expect("commit b1");
    let content_b3 = b
        .content_type(&cm_b, &surface_b2)
        .expect("recreate content b2");
    let tearing_b3 = b
        .tearing_control(&tm_b, &surface_b2)
        .expect("recreate tearing b2");
    b.set_content_type(&content_b3, ContentType::Video)
        .expect("set video b3");
    b.set_presentation_hint(&tearing_b3, PresentationHint::Async)
        .expect("set async b3");
    b.commit(&surface_b2).expect("commit b2");
    b.pump(Duration::from_millis(40)).expect("pump b");
    assert!(b.protocol_error_full().is_none(), "client b unaffected");

    // Client a's duplicate error closes only client a's connection.
    let _duplicate = a
        .content_type(&cm_a, &surface_a)
        .expect("duplicate content on a");
    let (code, interface, message) = a
        .wait_protocol_error(T)
        .expect("duplicate content on a must error");
    assert_eq!(code, 0, "error code: {message}");
    assert_eq!(interface, CONTENT_MANAGER);
    drop(a);
    b.set_content_type(&content_b3, ContentType::Game)
        .expect("b continues after a error");
    b.set_presentation_hint(&tearing_b3, PresentationHint::Vsync)
        .expect("b tearing continues after a error");
    b.commit(&surface_b2).expect("commit b2 after a error");
    b.pump(Duration::from_millis(40)).expect("pump b");
    assert!(
        b.protocol_error_full().is_none(),
        "client b must be unaffected by client a's protocol error"
    );
    sess.quit();
}

#[test]
fn surface_hints_commit_on_mapped_window_and_roleless_surface() {
    let mut sess = start_session();
    let mut a = HClient::connect(&sess.socket_path).expect("connect client");
    let cm = a.bind_content_manager(1).expect("bind content manager");
    let tm = a.bind_tearing_manager(1).expect("bind tearing manager");
    let main_surface = a.surface.clone();
    let main_content = a
        .content_type(&cm, &main_surface)
        .expect("content on mapped surface");
    let main_tearing = a
        .tearing_control(&tm, &main_surface)
        .expect("tearing on mapped surface");
    a.set_content_type(&main_content, ContentType::Photo)
        .expect("set photo");
    a.set_presentation_hint(&main_tearing, PresentationHint::Async)
        .expect("set async");
    let label = a
        .commit_solid(COL_A, 160, 120)
        .expect("commit mapped window A");
    a.wait_callback(label).expect("frame callback A");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(a.protocol_error_full().is_none(), "mapped commit A healthy");
    let seq_a = wait_output_seq_above(&sess, 0, "mapped frame A");

    a.set_content_type(&main_content, ContentType::Game)
        .expect("set game");
    a.set_presentation_hint(&main_tearing, PresentationHint::Vsync)
        .expect("set vsync");
    let label = a
        .commit_solid(COL_B, 160, 120)
        .expect("commit mapped window B");
    a.wait_callback(label).expect("frame callback B");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(a.protocol_error_full().is_none(), "mapped commit B healthy");
    let seq_b = wait_output_seq_above(&sess, seq_a, "mapped frame B");
    assert!(seq_b > seq_a, "output commit sequence advanced");
    assert_eq!(
        sess.status().get("phase").map(String::as_str),
        Some("running"),
        "presentation worker remains healthy"
    );

    // A surface without any role still applies hint state on commit without
    // error or crash.
    let roleless = a.create_surface();
    let content = a
        .content_type(&cm, &roleless)
        .expect("content on roleless surface");
    let tearing = a
        .tearing_control(&tm, &roleless)
        .expect("tearing on roleless surface");
    a.set_content_type(&content, ContentType::Video)
        .expect("set video roleless");
    a.set_presentation_hint(&tearing, PresentationHint::Async)
        .expect("set async roleless");
    a.commit(&roleless).expect("roleless commit");
    a.set_content_type(&content, ContentType::None)
        .expect("set none roleless");
    a.set_presentation_hint(&tearing, PresentationHint::Vsync)
        .expect("set vsync roleless");
    a.commit(&roleless).expect("roleless commit 2");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "role-less commits must apply hints without a protocol error"
    );
    sess.quit();
}
