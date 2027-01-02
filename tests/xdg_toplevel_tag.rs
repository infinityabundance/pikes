//! Default-suite tests for bounded real `xdg_toplevel_tag_manager_v1` (v1) and
//! `xdg_system_bell_v1` (v1) authority support: global advertisement/bind,
//! manager destroy no-op and rebind, tag/description set/replace/clear,
//! unchanged mapped presentation, invalid object-id handling, toplevel destroy
//! and disconnect cleanup, many-toplevel bounds, two-client independence and
//! accepted no-op system bell ringing.
//!
//! Honest scope notes:
//! - Tag/description metadata is stored only and is not exposed through window
//!   rules, title/app_id fields, status counters or IPC, so wire tests can only
//!   observe acceptance and lifecycle while module unit tests in
//!   `src/session/xdg_toplevel_tag.rs` cover stored values and bounds.
//! - Pikes has no audible or visual bell service; `ring` is an accepted no-op
//!   with no observable output.
//! - A cross-connection or dead object reference cannot be expressed by a
//!   well-formed Wayland message: object ids are per connection and the server
//!   transport rejects unknown/mistyped object arguments before the handler.
//!   The raw invalid-id tests verify that rejection on the offending client and
//!   that unrelated clients remain healthy.

mod common;

use std::fs::File;
use std::io::Write;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use common::{make_memfd, solid_pixels, SessionProc};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use wayland_client::globals::{registry_queue_init, GlobalList, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_registry, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};
use wayland_protocols::xdg::system_bell::v1::client::xdg_system_bell_v1::XdgSystemBellV1;
use wayland_protocols::xdg::toplevel_tag::v1::client::xdg_toplevel_tag_manager_v1::XdgToplevelTagManagerV1;

const T: Duration = Duration::from_secs(10);
const TAG_MANAGER: &str = "xdg_toplevel_tag_manager_v1";
const BELL: &str = "xdg_system_bell_v1";
const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];

#[derive(Default)]
struct TState {
    configured: bool,
    callbacks: Vec<u64>,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for TState {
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

impl Dispatch<wl_callback::WlCallback, u64> for TState {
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

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for TState {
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

impl Dispatch<xdg_surface::XdgSurface, ()> for TState {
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

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for TState {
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

delegate_noop!(TState: ignore wl_compositor::WlCompositor);
delegate_noop!(TState: ignore wl_surface::WlSurface);
delegate_noop!(TState: ignore wl_shm::WlShm);
delegate_noop!(TState: ignore wl_shm_pool::WlShmPool);
delegate_noop!(TState: ignore wl_buffer::WlBuffer);
delegate_noop!(TState: ignore XdgToplevelTagManagerV1);
delegate_noop!(TState: ignore XdgSystemBellV1);

struct Toplevel {
    surface: wl_surface::WlSurface,
    xdg_surface: xdg_surface::XdgSurface,
    toplevel: xdg_toplevel::XdgToplevel,
}

struct TClient {
    conn: Connection,
    queue: EventQueue<TState>,
    state: TState,
    qh: QueueHandle<TState>,
    globals: GlobalList,
    compositor: wl_compositor::WlCompositor,
    wm_base: xdg_wm_base::XdgWmBase,
    pool: wl_shm_pool::WlShmPool,
    file: File,
    buffers: Vec<wl_buffer::WlBuffer>,
    next_frame: u64,
    raw_socket: UnixStream,
    main: Option<Toplevel>,
}

impl TClient {
    fn connect(socket_path: &Path) -> Result<Self, String> {
        let stream = UnixStream::connect(socket_path).map_err(|e| format!("connect: {e}"))?;
        let raw_socket = stream.try_clone().map_err(|e| format!("clone: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, queue) =
            registry_queue_init::<TState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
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
        let width = pikes::core::OUTPUT_WIDTH;
        let height = pikes::core::OUTPUT_HEIGHT;
        let size = u64::from(width) * u64::from(height) * 4;
        let file = make_memfd("pikes-xdg-staging-client-shm", size);
        let pool = shm.create_pool(file.as_fd(), size as i32, &qh, ());
        let mut client = Self {
            conn,
            queue,
            state: TState::default(),
            qh,
            globals,
            compositor,
            wm_base,
            pool,
            file,
            buffers: Vec::new(),
            next_frame: 0,
            raw_socket,
            main: None,
        };
        let main = client.create_toplevel()?;
        client.commit_surface(&main.surface)?;
        client.pump_until(T, "initial xdg configure", |s| s.configured)?;
        let label = client.commit_solid_on(&main.surface, COL_A, 160, 120)?;
        client.wait_callback(label)?;
        client.main = Some(main);
        Ok(client)
    }

    fn advertised_global_version(&self, interface: &str) -> Option<u32> {
        self.globals.contents().with_list(|list| {
            list.iter()
                .find(|global| global.interface == interface)
                .map(|global| global.version)
        })
    }

    fn bind_tag_manager(&mut self) -> Result<XdgToplevelTagManagerV1, String> {
        let manager: XdgToplevelTagManagerV1 = self
            .globals
            .bind(&self.qh, 1..=1, ())
            .map_err(|e| format!("bind xdg_toplevel_tag_manager_v1: {e:?}"))?;
        self.flush()?;
        Ok(manager)
    }

    fn bind_bell(&mut self) -> Result<XdgSystemBellV1, String> {
        let bell: XdgSystemBellV1 = self
            .globals
            .bind(&self.qh, 1..=1, ())
            .map_err(|e| format!("bind xdg_system_bell_v1: {e:?}"))?;
        self.flush()?;
        Ok(bell)
    }

    fn create_toplevel(&mut self) -> Result<Toplevel, String> {
        let surface = self.compositor.create_surface(&self.qh, ());
        let xdg_surface = self.wm_base.get_xdg_surface(&surface, &self.qh, ());
        let toplevel = xdg_surface.get_toplevel(&self.qh, ());
        toplevel.set_title("pikes-xdg-staging-fixture".to_string());
        toplevel.set_app_id("pikes.xdg_staging.fixture".to_string());
        self.flush()?;
        Ok(Toplevel {
            surface,
            xdg_surface,
            toplevel,
        })
    }

    fn main_toplevel(&self) -> &xdg_toplevel::XdgToplevel {
        &self.main.as_ref().expect("main toplevel").toplevel
    }

    fn main_surface(&self) -> &wl_surface::WlSurface {
        &self.main.as_ref().expect("main toplevel").surface
    }

    fn take_main(&mut self) -> Toplevel {
        self.main.take().expect("main toplevel")
    }

    fn destroy_toplevel(&mut self, toplevel: Toplevel) -> Result<(), String> {
        toplevel.toplevel.destroy();
        toplevel.xdg_surface.destroy();
        toplevel.surface.destroy();
        self.flush()
    }

    fn set_tag(
        &self,
        manager: &XdgToplevelTagManagerV1,
        toplevel: &xdg_toplevel::XdgToplevel,
        tag: &str,
    ) {
        manager.set_toplevel_tag(toplevel, tag.to_string());
    }

    fn set_description(
        &self,
        manager: &XdgToplevelTagManagerV1,
        toplevel: &xdg_toplevel::XdgToplevel,
        description: &str,
    ) {
        manager.set_toplevel_description(toplevel, description.to_string());
    }

    fn ring(&self, bell: &XdgSystemBellV1, surface: Option<&wl_surface::WlSurface>) {
        bell.ring(surface);
    }

    fn protocol_id(proxy: &impl Proxy) -> u32 {
        proxy.id().protocol_id()
    }

    fn send_raw(&mut self, object_id: u32, opcode: u32, args: &[u32]) -> Result<(), String> {
        self.flush()?;
        let size = 8 + args.len() * 4;
        let mut message = Vec::with_capacity(size);
        message.extend_from_slice(&object_id.to_ne_bytes());
        message.extend_from_slice(&(((size as u32) << 16) | opcode).to_ne_bytes());
        for arg in args {
            message.extend_from_slice(&arg.to_ne_bytes());
        }
        (&self.raw_socket)
            .write_all(&message)
            .map_err(|e| format!("write raw message: {e}"))
    }

    fn flush(&mut self) -> Result<(), String> {
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn commit_surface(&mut self, surface: &wl_surface::WlSurface) -> Result<(), String> {
        surface.commit();
        self.flush()
    }

    fn commit_solid_on(
        &mut self,
        surface: &wl_surface::WlSurface,
        color: [u8; 4],
        width: u32,
        height: u32,
    ) -> Result<u64, String> {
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
        let _ = surface.frame(&self.qh, label);
        surface.attach(Some(&buffer), 0, 0);
        surface.damage(0, 0, width as i32, height as i32);
        surface.commit();
        self.flush()?;
        Ok(label)
    }

    fn commit_main_solid(
        &mut self,
        color: [u8; 4],
        width: u32,
        height: u32,
    ) -> Result<u64, String> {
        let surface = self.main_surface().clone();
        self.commit_solid_on(&surface, color, width, height)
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

    fn pump_until<F: FnMut(&TState) -> bool>(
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

fn wait_output_pixel(sess: &SessionProc, color: [u8; 4], previous_seq: u64, what: &str) -> u64 {
    let deadline = Instant::now() + T;
    loop {
        if let Some((header, pixels)) = sess.read_output() {
            if header.seq > previous_seq && pixels.len() >= 4 {
                let expected = [color[0], color[1], color[2], 0xFF];
                if pixels[0..4] == expected {
                    return header.seq;
                }
            }
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for output pixel {color:?}: {what}");
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn xdg_toplevel_tag_globals_v1_manager_destroy_and_rebind() {
    let mut sess = start_session();
    let mut a = TClient::connect(&sess.socket_path).expect("connect client");
    assert_eq!(a.advertised_global_version(TAG_MANAGER), Some(1));
    assert_eq!(a.advertised_global_version(BELL), Some(1));
    let manager = a.bind_tag_manager().expect("bind tag manager");
    let bell = a.bind_bell().expect("bind bell");
    let main = a.main_toplevel().clone();

    a.set_tag(&manager, &main, "main window");
    a.set_description(&manager, &main, "Main window");
    a.ring(&bell, None);
    a.ring(&bell, Some(a.main_surface()));
    a.flush().expect("flush requests");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "tag/description and bell requests must be accepted"
    );

    manager.destroy();
    bell.destroy();
    a.flush().expect("flush manager destroys");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "manager destroy must be a valid no-op"
    );

    let manager2 = a.bind_tag_manager().expect("rebind tag manager");
    let bell2 = a.bind_bell().expect("rebind bell");
    a.set_tag(&manager2, &main, "rebound");
    a.set_description(&manager2, &main, "");
    a.ring(&bell2, None);
    a.ring(&bell2, Some(a.main_surface()));
    a.flush().expect("flush rebound requests");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "rebinding after manager destroy must succeed"
    );
    manager2.destroy();
    bell2.destroy();
    a.flush().expect("flush final destroys");
    sess.quit();
}

#[test]
fn xdg_toplevel_tag_set_replace_clear_keeps_presentation() {
    let mut sess = start_session();
    let mut a = TClient::connect(&sess.socket_path).expect("connect client");
    let seq_a = wait_output_pixel(&sess, COL_A, 0, "initial mapped frame");
    let manager = a.bind_tag_manager().expect("bind manager");
    let main = a.main_toplevel().clone();

    a.set_tag(&manager, &main, "main");
    a.set_description(&manager, &main, "Primary window");
    a.flush().expect("flush first set");
    a.set_tag(&manager, &main, "settings");
    a.flush().expect("flush tag replace");
    a.set_description(&manager, &main, "Settings dialog");
    a.flush().expect("flush description replace");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "repeated tag/description sets must be accepted"
    );

    let label = a
        .commit_main_solid(COL_B, 160, 120)
        .expect("commit mapped window B");
    a.wait_callback(label).expect("frame callback B");
    a.pump(Duration::from_millis(20)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "mapped commit with tags attached must not raise a protocol error"
    );
    let seq_b = wait_output_pixel(&sess, COL_B, seq_a, "mapped frame B");
    assert!(seq_b > seq_a, "output commit sequence advanced");

    a.set_tag(&manager, &main, "");
    a.set_description(&manager, &main, "");
    a.set_tag(&manager, &main, "");
    a.flush().expect("flush clears");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "clearing tags and descriptions must be accepted"
    );
    assert_eq!(
        sess.status().get("phase").map(String::as_str),
        Some("running")
    );
    manager.destroy();
    a.flush().expect("flush manager destroy");
    sess.quit();
}

#[test]
fn xdg_toplevel_tag_invalid_toplevel_rejected_other_client_healthy() {
    let mut sess = start_session();
    let mut a = TClient::connect(&sess.socket_path).expect("connect client a");
    let mut b = TClient::connect(&sess.socket_path).expect("connect client b");
    let manager_a = a.bind_tag_manager().expect("bind manager a");
    let manager_b = b.bind_tag_manager().expect("bind manager b");
    let main_a = a.main_toplevel().clone();
    let main_b = b.main_toplevel().clone();
    a.set_tag(&manager_a, &main_a, "a");
    b.set_tag(&manager_b, &main_b, "b");
    a.flush().expect("flush a");
    b.flush().expect("flush b");
    a.pump(Duration::from_millis(20)).expect("pump a");
    b.pump(Duration::from_millis(20)).expect("pump b");
    assert!(a.protocol_error_full().is_none(), "client a healthy");
    assert!(b.protocol_error_full().is_none(), "client b healthy");

    let baseline = active_connections(&sess);
    let mut bad = TClient::connect(&sess.socket_path).expect("connect bad client");
    let manager_bad = bad.bind_tag_manager().expect("bind bad manager");
    bad.pump(Duration::from_millis(20)).expect("pump bad");
    let manager_id = TClient::protocol_id(&manager_bad);
    // set_toplevel_tag (opcode 1) with an unknown toplevel object id and an
    // empty wire string (length 1 + NUL/padding). The transport rejects the
    // unknown object argument before the manager handler runs.
    bad.send_raw(manager_id, 1, &[0x00ff_0000, 1, 0])
        .expect("raw invalid toplevel request");
    assert!(
        bad.wait_protocol_error(T).is_some(),
        "invalid toplevel object id must be rejected by the transport"
    );
    drop(bad);
    wait_active_connections_below(&sess, baseline + 1, "bad client cleanup");

    a.set_description(&manager_a, &main_a, "still healthy");
    b.set_tag(&manager_b, &main_b, "still healthy");
    a.flush().expect("flush a after rejection");
    b.flush().expect("flush b after rejection");
    a.pump(Duration::from_millis(30)).expect("pump a");
    b.pump(Duration::from_millis(30)).expect("pump b");
    assert!(a.protocol_error_full().is_none(), "client a unaffected");
    assert!(b.protocol_error_full().is_none(), "client b unaffected");
    assert_eq!(
        sess.status().get("phase").map(String::as_str),
        Some("running")
    );
    sess.quit();
}

#[test]
fn xdg_toplevel_tag_toplevel_destroy_disconnect_and_reuse() {
    let mut sess = start_session();
    let mut a = TClient::connect(&sess.socket_path).expect("connect client a");
    let manager = a.bind_tag_manager().expect("bind manager");
    let main = a.main_toplevel().clone();
    a.set_tag(&manager, &main, "old");
    a.set_description(&manager, &main, "Old window");
    a.flush().expect("flush old tag");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(a.protocol_error_full().is_none(), "old tag accepted");

    let main = a.take_main();
    a.destroy_toplevel(main).expect("destroy main toplevel");
    let replacement = a.create_toplevel().expect("replacement toplevel");
    a.set_tag(&manager, &replacement.toplevel, "new");
    a.set_description(&manager, &replacement.toplevel, "New window");
    a.flush().expect("flush new tag");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "toplevel destroy cleanup must not raise a protocol error"
    );

    let baseline = active_connections(&sess);
    let mut b = TClient::connect(&sess.socket_path).expect("connect client b");
    let manager_b = b.bind_tag_manager().expect("bind manager b");
    let main_b = b.main_toplevel().clone();
    b.set_tag(&manager_b, &main_b, "b");
    wait_active_connections_at_least(&sess, baseline + 1, "client b accepted");
    let with_b = active_connections(&sess);
    drop(b);
    wait_active_connections_below(&sess, with_b, "client b disconnect cleanup");

    let mut c = TClient::connect(&sess.socket_path).expect("connect client c");
    let manager_c = c.bind_tag_manager().expect("bind manager c");
    let main_c = c.main_toplevel().clone();
    c.set_tag(&manager_c, &main_c, "c");
    a.set_tag(&manager, &replacement.toplevel, "still usable");
    a.flush().expect("flush a after disconnect");
    c.flush().expect("flush c");
    a.pump(Duration::from_millis(30)).expect("pump a");
    c.pump(Duration::from_millis(30)).expect("pump c");
    assert!(a.protocol_error_full().is_none(), "client a unaffected");
    assert!(c.protocol_error_full().is_none(), "client c healthy");
    drop(replacement);
    sess.quit();
}

#[test]
fn xdg_toplevel_tag_many_toplevels_over_cap_still_healthy() {
    let mut sess = start_session();
    let mut a = TClient::connect(&sess.socket_path).expect("connect client a");
    let manager = a.bind_tag_manager().expect("bind manager");
    let main = a.main_toplevel().clone();
    a.set_tag(&manager, &main, "main");
    let mut toplevels = Vec::new();
    for index in 0..18 {
        let toplevel = a.create_toplevel().expect("extra toplevel");
        a.set_tag(&manager, &toplevel.toplevel, &format!("tag-{index}"));
        a.set_description(&manager, &toplevel.toplevel, &format!("desc-{index}"));
        toplevels.push(toplevel);
    }
    // Updates to existing records remain accepted beyond the per-connection
    // cap; over-limit new toplevel records are silently ignored.
    a.set_tag(&manager, &main, "main-updated");
    a.flush().expect("flush many toplevel tags");
    a.pump(Duration::from_millis(60)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "over-cap toplevel tag requests must not raise a protocol error"
    );
    assert_eq!(
        sess.status().get("phase").map(String::as_str),
        Some("running")
    );
    drop(toplevels);
    sess.quit();
}

#[test]
fn xdg_system_bell_ring_variants_and_lifecycle() {
    let mut sess = start_session();
    let mut a = TClient::connect(&sess.socket_path).expect("connect client a");
    assert_eq!(a.advertised_global_version(BELL), Some(1));
    let bell = a.bind_bell().expect("bind bell");
    a.ring(&bell, None);
    a.flush().expect("flush bell ring none");
    a.ring(&bell, Some(a.main_surface()));
    a.flush().expect("flush bell ring surface");
    for _ in 0..3 {
        a.ring(&bell, None);
        a.ring(&bell, Some(a.main_surface()));
    }
    a.flush().expect("flush repeated rings");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "repeated bell rings must be accepted"
    );

    bell.destroy();
    a.flush().expect("flush bell destroy");
    a.pump(Duration::from_millis(20)).expect("pump");
    let bell2 = a.bind_bell().expect("rebind bell");
    a.ring(&bell2, None);
    a.ring(&bell2, Some(a.main_surface()));
    a.flush().expect("flush rings after rebind");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "bell requests after manager destroy/rebind must succeed"
    );

    let mut b = TClient::connect(&sess.socket_path).expect("connect client b");
    let bell_b = b.bind_bell().expect("bind bell b");
    b.ring(&bell_b, None);
    b.ring(&bell_b, Some(b.main_surface()));
    b.flush().expect("flush b bell");
    b.pump(Duration::from_millis(40)).expect("pump b");
    assert!(b.protocol_error_full().is_none(), "client b bell healthy");

    let baseline = active_connections(&sess);
    drop(b);
    wait_active_connections_below(&sess, baseline, "bell client disconnect");
    a.ring(&bell2, Some(a.main_surface()));
    a.flush().expect("flush a bell after disconnect");
    a.pump(Duration::from_millis(30)).expect("pump a");
    assert!(
        a.protocol_error_full().is_none(),
        "client a remains healthy after peer disconnect"
    );
    bell2.destroy();
    a.flush().expect("flush final destroy");
    sess.quit();
}

#[test]
fn xdg_system_bell_invalid_surface_rejected_other_client_healthy() {
    let mut sess = start_session();
    let mut a = TClient::connect(&sess.socket_path).expect("connect client a");
    let bell_a = a.bind_bell().expect("bind bell a");
    a.ring(&bell_a, Some(a.main_surface()));
    a.flush().expect("flush a bell");
    a.pump(Duration::from_millis(20)).expect("pump a");
    assert!(a.protocol_error_full().is_none(), "client a healthy");

    let baseline = active_connections(&sess);
    let mut bad = TClient::connect(&sess.socket_path).expect("connect bad client");
    let bell_bad = bad.bind_bell().expect("bind bad bell");
    bad.pump(Duration::from_millis(20)).expect("pump bad");
    let bell_id = TClient::protocol_id(&bell_bad);
    // ring (opcode 1) with an unknown surface object id; the transport
    // rejects the invalid object argument before the bell handler.
    bad.send_raw(bell_id, 1, &[0x00ff_0000])
        .expect("raw invalid bell ring");
    assert!(
        bad.wait_protocol_error(T).is_some(),
        "invalid bell surface object id must be rejected by the transport"
    );
    drop(bad);
    wait_active_connections_below(&sess, baseline + 1, "bad bell client cleanup");

    a.ring(&bell_a, None);
    a.ring(&bell_a, Some(a.main_surface()));
    a.flush().expect("flush a bell after rejection");
    a.pump(Duration::from_millis(30)).expect("pump a");
    assert!(
        a.protocol_error_full().is_none(),
        "client a bell remains healthy after rejection"
    );
    assert_eq!(
        sess.status().get("phase").map(String::as_str),
        Some("running")
    );
    sess.quit();
}
