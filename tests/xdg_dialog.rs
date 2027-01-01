//! Default-suite tests for bounded real `xdg_wm_dialog_v1` (v1) authority
//! support: global advertisement/bind, manager destroy no-op and rebind, modal
//! set/unset, dialog destroy and recreation, `already_used` duplicate error on
//! the manager, toplevel destroy/disconnect cleanup, bounds, client
//! independence, invalid object-id transport rejection and unchanged mapped
//! presentation with a dialog attached.
//!
//! Honest scope notes:
//! - The modal hint is authority-owned state with no input-event filtering or
//!   adapter `modal=` rule matching and no visual effect; the wire tests can
//!   only observe acceptance/lifecycle/errors, while module unit tests in
//!   `src/session/xdg_dialog.rs` cover the stored modal boolean and bounds.
//! - A cross-connection or dead `xdg_toplevel` reference cannot be expressed
//!   by a well-formed Wayland message: object ids are per connection and the
//!   server transport rejects unknown/mistyped object arguments before the
//!   manager handler. The inert branch is therefore covered by the wire-level
//!   transport rejection test below plus the server-side contract.
//! - A Wayland protocol error terminates the offending client connection, so
//!   the duplicate test verifies the error code/resource on the duplicate
//!   client and that an unrelated client with its own dialog remains healthy
//!   (the transport does not allow inspecting the closed client's dialog).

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
use wayland_protocols::xdg::dialog::v1::client::xdg_dialog_v1::XdgDialogV1;
use wayland_protocols::xdg::dialog::v1::client::xdg_wm_dialog_v1::XdgWmDialogV1;
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

const T: Duration = Duration::from_secs(10);
const DIALOG_MANAGER: &str = "xdg_wm_dialog_v1";
const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];

#[derive(Default)]
struct DState {
    configured: bool,
    callbacks: Vec<u64>,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for DState {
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

impl Dispatch<wl_callback::WlCallback, u64> for DState {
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

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for DState {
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

impl Dispatch<xdg_surface::XdgSurface, ()> for DState {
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

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for DState {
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

delegate_noop!(DState: ignore wl_compositor::WlCompositor);
delegate_noop!(DState: ignore wl_surface::WlSurface);
delegate_noop!(DState: ignore wl_shm::WlShm);
delegate_noop!(DState: ignore wl_shm_pool::WlShmPool);
delegate_noop!(DState: ignore wl_buffer::WlBuffer);
delegate_noop!(DState: ignore XdgWmDialogV1);
delegate_noop!(DState: ignore XdgDialogV1);

struct Toplevel {
    surface: wl_surface::WlSurface,
    xdg_surface: xdg_surface::XdgSurface,
    toplevel: xdg_toplevel::XdgToplevel,
}

struct DClient {
    conn: Connection,
    queue: EventQueue<DState>,
    state: DState,
    qh: QueueHandle<DState>,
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

impl DClient {
    fn connect(socket_path: &Path) -> Result<Self, String> {
        let stream = UnixStream::connect(socket_path).map_err(|e| format!("connect: {e}"))?;
        let raw_socket = stream.try_clone().map_err(|e| format!("clone: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, queue) =
            registry_queue_init::<DState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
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
        let file = make_memfd("pikes-xdg-dialog-client-shm", size);
        let pool = shm.create_pool(file.as_fd(), size as i32, &qh, ());
        let mut client = Self {
            conn,
            queue,
            state: DState::default(),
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

    fn bind_dialog_manager(&mut self) -> Result<XdgWmDialogV1, String> {
        let manager: XdgWmDialogV1 = self
            .globals
            .bind(&self.qh, 1..=1, ())
            .map_err(|e| format!("bind xdg_wm_dialog_v1: {e:?}"))?;
        self.flush()?;
        Ok(manager)
    }

    fn create_toplevel(&mut self) -> Result<Toplevel, String> {
        let surface = self.compositor.create_surface(&self.qh, ());
        let xdg_surface = self.wm_base.get_xdg_surface(&surface, &self.qh, ());
        let toplevel = xdg_surface.get_toplevel(&self.qh, ());
        toplevel.set_title("pikes-xdg-dialog-fixture".to_string());
        toplevel.set_app_id("pikes.xdg_dialog.fixture".to_string());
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

    fn take_main(&mut self) -> Toplevel {
        self.main.take().expect("main toplevel")
    }

    fn destroy_toplevel(&mut self, toplevel: Toplevel) -> Result<(), String> {
        toplevel.toplevel.destroy();
        toplevel.xdg_surface.destroy();
        toplevel.surface.destroy();
        self.flush()
    }

    fn create_dialog(
        &mut self,
        manager: &XdgWmDialogV1,
        toplevel: &xdg_toplevel::XdgToplevel,
    ) -> Result<XdgDialogV1, String> {
        let dialog = manager.get_xdg_dialog(toplevel, &self.qh, ());
        self.flush()?;
        Ok(dialog)
    }

    fn create_dialog_for_main(&mut self, manager: &XdgWmDialogV1) -> XdgDialogV1 {
        let toplevel = self.main_toplevel().clone();
        self.create_dialog(manager, &toplevel)
            .expect("create xdg_dialog_v1 for main toplevel")
    }

    fn manager_protocol_id(&self, manager: &XdgWmDialogV1) -> u32 {
        manager.id().protocol_id()
    }

    /// Send a raw `get_xdg_dialog` naming an arbitrary toplevel protocol id
    /// the typed client API cannot express on this connection.
    fn send_raw_get_xdg_dialog(
        &mut self,
        manager: &XdgWmDialogV1,
        toplevel_id: u32,
        new_id: u32,
    ) -> Result<(), String> {
        let manager_id = self.manager_protocol_id(manager);
        self.flush()?;
        let mut message = Vec::with_capacity(16);
        message.extend_from_slice(&manager_id.to_ne_bytes());
        message.extend_from_slice(&((16u32 << 16) | 1u32).to_ne_bytes());
        message.extend_from_slice(&new_id.to_ne_bytes());
        message.extend_from_slice(&toplevel_id.to_ne_bytes());
        (&self.raw_socket)
            .write_all(&message)
            .map_err(|e| format!("write raw get_xdg_dialog: {e}"))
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
        let surface = self.main.as_ref().expect("main toplevel").surface.clone();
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

    fn pump_until<F: FnMut(&DState) -> bool>(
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
            panic!(
                "timeout waiting for output pixel {color:?}: {what}; last={:?}",
                sess.read_output()
                    .map(|(h, p)| (h.seq, p.get(0..4).map(|s| s.to_vec())))
            );
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn create_dialog_for_toplevel(
    client: &mut DClient,
    manager: &XdgWmDialogV1,
    toplevel: &xdg_toplevel::XdgToplevel,
) -> XdgDialogV1 {
    client
        .create_dialog(manager, toplevel)
        .expect("create xdg_dialog_v1")
}

#[test]
fn xdg_dialog_global_v1_manager_destroy_noop_and_rebind() {
    let mut sess = start_session();
    let mut a = DClient::connect(&sess.socket_path).expect("connect client a");
    assert_eq!(a.advertised_global_version(DIALOG_MANAGER), Some(1));
    let manager = a.bind_dialog_manager().expect("bind dialog manager");
    let dialog = a.create_dialog_for_main(&manager);
    dialog.set_modal();
    a.flush().expect("flush set modal");
    dialog.unset_modal();
    a.flush().expect("flush unset modal");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "modal set/unset must not raise a protocol error"
    );

    // Manager destroy is a valid no-op: existing dialog objects stay usable.
    manager.destroy();
    a.flush().expect("flush manager destroy");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "manager destroy must not raise a protocol error"
    );
    dialog.set_modal();
    a.flush().expect("flush dialog after manager destroy");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "dialog object must survive manager destroy"
    );

    // Rebinding works and a new dialog can be created for another toplevel.
    let manager2 = a.bind_dialog_manager().expect("rebind dialog manager");
    let second = a.create_toplevel().expect("second toplevel");
    let dialog2 = create_dialog_for_toplevel(&mut a, &manager2, &second.toplevel);
    dialog2.set_modal();
    a.flush().expect("flush dialog2");
    dialog2.unset_modal();
    a.flush().expect("flush dialog2 unset");
    dialog.destroy();
    dialog2.destroy();
    manager2.destroy();
    a.flush().expect("flush final destroys");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "rebinding and dialog creation after manager destroy must succeed"
    );
    drop(second);
    sess.quit();
}

#[test]
fn xdg_dialog_modal_requests_destroy_and_recreate() {
    let mut sess = start_session();
    let mut a = DClient::connect(&sess.socket_path).expect("connect client");
    let manager = a.bind_dialog_manager().expect("bind manager");
    let dialog = a.create_dialog_for_main(&manager);
    for modal in [true, false, true] {
        if modal {
            dialog.set_modal();
        } else {
            dialog.unset_modal();
        }
        a.flush().expect("flush modal request");
    }
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "repeated modal set/unset must be accepted"
    );

    // Destroying the dialog drops its association, allowing recreation for
    // the same live toplevel without already_used.
    dialog.destroy();
    a.flush().expect("flush dialog destroy");
    let dialog2 = a.create_dialog_for_main(&manager);
    dialog2.set_modal();
    a.flush().expect("flush dialog2 set modal");
    dialog2.unset_modal();
    a.flush().expect("flush dialog2 unset modal");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "dialog recreation after destroy must be accepted"
    );
    dialog2.destroy();
    manager.destroy();
    a.flush().expect("flush final destroys");
    sess.quit();
}

#[test]
fn xdg_dialog_duplicate_toplevel_raises_already_used_on_manager() {
    let mut sess = start_session();
    let mut a = DClient::connect(&sess.socket_path).expect("connect client a");
    let manager_a = a.bind_dialog_manager().expect("bind manager a");
    let dialog_a = a.create_dialog_for_main(&manager_a);
    dialog_a.set_modal();
    a.flush().expect("flush dialog a");
    a.pump(Duration::from_millis(40)).expect("pump a");
    assert!(a.protocol_error_full().is_none(), "client a healthy");

    let baseline = active_connections(&sess);
    let mut b = DClient::connect(&sess.socket_path).expect("connect client b");
    let manager_b = b.bind_dialog_manager().expect("bind manager b");
    let _first = b.create_dialog_for_main(&manager_b);
    a.pump(Duration::from_millis(10)).expect("pump a");
    assert!(
        b.protocol_error_full().is_none(),
        "first dialog for a toplevel is accepted"
    );
    let _duplicate = b.create_dialog_for_main(&manager_b);
    let (code, interface, message) = b
        .wait_protocol_error(T)
        .expect("duplicate dialog must raise a protocol error");
    assert_eq!(code, 0, "already_used error code: {message}");
    assert_eq!(
        interface, DIALOG_MANAGER,
        "error must be posted on the manager resource"
    );
    assert!(
        !message.is_empty(),
        "already_used error must carry a message"
    );

    // The duplicate client's protocol error closes only that connection.
    // Another client's existing dialog remains attached and usable.
    drop(b);
    wait_active_connections_below(&sess, baseline + 1, "duplicate client cleanup");
    dialog_a.unset_modal();
    a.flush().expect("flush dialog a unset");
    dialog_a.set_modal();
    a.flush().expect("flush dialog a set");
    a.pump(Duration::from_millis(40)).expect("pump a");
    assert!(
        a.protocol_error_full().is_none(),
        "unrelated client dialog must remain usable after duplicate error"
    );
    assert_eq!(
        sess.status().get("phase").map(String::as_str),
        Some("running"),
        "authority remains healthy after duplicate error"
    );
    sess.quit();
}

#[test]
fn xdg_dialog_toplevel_destroy_disconnect_and_reuse_cleanup() {
    let mut sess = start_session();
    let mut a = DClient::connect(&sess.socket_path).expect("connect client a");
    let manager = a.bind_dialog_manager().expect("bind manager");
    let old_dialog = a.create_dialog_for_main(&manager);
    old_dialog.set_modal();
    a.flush().expect("flush old dialog");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(a.protocol_error_full().is_none(), "dialog attached");

    // Destroying the xdg_toplevel makes the dialog inert and removes the
    // association. A new surface/toplevel created afterward does not inherit
    // a stale association (creating a dialog must not raise already_used).
    let main = a.take_main();
    a.destroy_toplevel(main).expect("destroy main toplevel");
    let replacement = a.create_toplevel().expect("replacement toplevel");
    let new_dialog = create_dialog_for_toplevel(&mut a, &manager, &replacement.toplevel);
    new_dialog.set_modal();
    a.flush().expect("flush replacement dialog");
    // Stale dialog requests after toplevel destroy are inert, not errors and
    // do not affect the new association.
    old_dialog.unset_modal();
    old_dialog.set_modal();
    old_dialog.destroy();
    a.flush().expect("flush stale dialog requests");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "toplevel destroy cleanup must not raise a protocol error"
    );
    new_dialog.unset_modal();
    a.flush().expect("flush replacement unset");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "replacement dialog remains usable after stale dialog requests"
    );

    // Disconnect cleanup drops the connection's records silently.
    let baseline = active_connections(&sess);
    let mut b = DClient::connect(&sess.socket_path).expect("connect client b");
    let manager_b = b.bind_dialog_manager().expect("bind manager b");
    let _dialog_b = b.create_dialog_for_main(&manager_b);
    wait_active_connections_at_least(&sess, baseline + 1, "client b accepted");
    let with_b = active_connections(&sess);
    drop(b);
    wait_active_connections_below(&sess, with_b, "client b disconnect cleanup");

    // Other clients remain unaffected after the disconnect.
    let mut c = DClient::connect(&sess.socket_path).expect("connect client c");
    let manager_c = c.bind_dialog_manager().expect("bind manager c");
    let dialog_c = c.create_dialog_for_main(&manager_c);
    dialog_c.set_modal();
    c.flush().expect("flush dialog c");
    new_dialog.set_modal();
    a.flush().expect("flush dialog a after disconnect");
    a.pump(Duration::from_millis(40)).expect("pump a");
    c.pump(Duration::from_millis(40)).expect("pump c");
    assert!(a.protocol_error_full().is_none(), "client a unaffected");
    assert!(c.protocol_error_full().is_none(), "client c unaffected");
    drop(replacement);
    sess.quit();
}

#[test]
fn xdg_dialog_bounds_per_connection_and_session() {
    let mut sess = start_session();
    let mut a = DClient::connect(&sess.socket_path).expect("connect client a");
    let manager_a = a.bind_dialog_manager().expect("bind manager a");
    let mut toplevels_a = Vec::new();
    let mut dialogs_a = Vec::new();
    let main_dialog = a.create_dialog_for_main(&manager_a);
    dialogs_a.push(main_dialog);
    for _ in 0..7 {
        let toplevel = a.create_toplevel().expect("a toplevel");
        let dialog = create_dialog_for_toplevel(&mut a, &manager_a, &toplevel.toplevel);
        dialogs_a.push(dialog);
        toplevels_a.push(toplevel);
    }
    // Ninth dialog on this connection is over the per-connection cap: inert,
    // and a second over-limit creation is not a duplicate error.
    let ninth = a.create_toplevel().expect("ninth toplevel");
    let _first_inert = create_dialog_for_toplevel(&mut a, &manager_a, &ninth.toplevel);
    let _second_inert = create_dialog_for_toplevel(&mut a, &manager_a, &ninth.toplevel);
    a.pump(Duration::from_millis(40)).expect("pump a");
    assert!(
        a.protocol_error_full().is_none(),
        "over-limit dialog creation must leave the new object inert"
    );
    for dialog in &dialogs_a {
        dialog.set_modal();
        a.flush().expect("flush existing dialog");
        dialog.unset_modal();
        a.flush().expect("flush existing dialog");
    }
    a.pump(Duration::from_millis(40)).expect("pump a");
    assert!(
        a.protocol_error_full().is_none(),
        "existing dialogs remain usable at the per-connection bound"
    );

    // Fill the session-wide bound with three more connections (8 each = 32).
    let mut others = Vec::new();
    for _ in 0..3 {
        let mut client = DClient::connect(&sess.socket_path).expect("connect session client");
        let manager = client.bind_dialog_manager().expect("bind session manager");
        let mut toplevels = Vec::new();
        let mut dialogs = Vec::new();
        dialogs.push(client.create_dialog_for_main(&manager));
        for _ in 0..7 {
            let toplevel = client.create_toplevel().expect("session toplevel");
            let dialog = create_dialog_for_toplevel(&mut client, &manager, &toplevel.toplevel);
            dialogs.push(dialog);
            toplevels.push(toplevel);
        }
        others.push((client, toplevels, dialogs));
    }
    // A fifth connection's creation is over the session-wide cap: inert with
    // no protocol error and no crash.
    let mut over = DClient::connect(&sess.socket_path).expect("connect over-session client");
    let manager_over = over.bind_dialog_manager().expect("bind over manager");
    let _over_one = over.create_dialog_for_main(&manager_over);
    let _over_two = over.create_dialog_for_main(&manager_over);
    over.pump(Duration::from_millis(40)).expect("pump over");
    assert!(
        over.protocol_error_full().is_none(),
        "over-session-limit creation must leave the new object inert"
    );
    dialogs_a[0].set_modal();
    a.flush().expect("flush existing dialog at session bound");
    a.pump(Duration::from_millis(40)).expect("pump a");
    assert!(
        a.protocol_error_full().is_none(),
        "existing dialogs remain usable at the session bound"
    );
    assert_eq!(
        sess.status().get("phase").map(String::as_str),
        Some("running")
    );
    drop(over);
    drop(others);
    drop(toplevels_a);
    drop(ninth);
    sess.quit();
}

#[test]
fn xdg_dialog_two_clients_are_independent_and_foreign_toplevel_rejected() {
    let mut sess = start_session();
    let mut a = DClient::connect(&sess.socket_path).expect("connect client a");
    let mut b = DClient::connect(&sess.socket_path).expect("connect client b");
    let manager_a = a.bind_dialog_manager().expect("bind manager a");
    let manager_b = b.bind_dialog_manager().expect("bind manager b");
    let dialog_a = a.create_dialog_for_main(&manager_a);
    let dialog_b = b.create_dialog_for_main(&manager_b);
    dialog_a.set_modal();
    dialog_b.set_modal();
    a.flush().expect("flush a");
    b.flush().expect("flush b");
    a.pump(Duration::from_millis(40)).expect("pump a");
    b.pump(Duration::from_millis(40)).expect("pump b");
    assert!(a.protocol_error_full().is_none(), "client a healthy");
    assert!(b.protocol_error_full().is_none(), "client b healthy");

    // Destroying/recreating A's dialog does not disturb B's dialog.
    dialog_a.destroy();
    a.flush().expect("flush a destroy");
    let dialog_a2 = a.create_dialog_for_main(&manager_a);
    dialog_a2.set_modal();
    a.flush().expect("flush a2");
    dialog_b.unset_modal();
    b.flush().expect("flush b unset");
    dialog_b.set_modal();
    b.flush().expect("flush b set");
    a.pump(Duration::from_millis(40)).expect("pump a");
    b.pump(Duration::from_millis(40)).expect("pump b");
    assert!(a.protocol_error_full().is_none(), "client a independent");
    assert!(b.protocol_error_full().is_none(), "client b independent");

    // A foreign or unknown toplevel object cannot be expressed by a
    // well-formed message on a different connection: object ids are
    // per-connection and the transport rejects the raw request before the
    // manager handler, without crashing or affecting other clients.
    let baseline = active_connections(&sess);
    let mut bad = DClient::connect(&sess.socket_path).expect("connect bad client");
    let manager_bad = bad.bind_dialog_manager().expect("bind bad manager");
    bad.pump(Duration::from_millis(20)).expect("pump bad");
    let new_id = bad.manager_protocol_id(&manager_bad) + 1;
    bad.send_raw_get_xdg_dialog(&manager_bad, 0x00ff_0000, new_id)
        .expect("raw invalid toplevel request");
    assert!(
        bad.wait_protocol_error(T).is_some(),
        "invalid toplevel object id must be rejected by the transport"
    );
    drop(bad);
    wait_active_connections_below(&sess, baseline + 1, "bad client cleanup");
    dialog_a2.unset_modal();
    a.flush().expect("flush a2 unset");
    dialog_b.unset_modal();
    b.flush().expect("flush b unset");
    a.pump(Duration::from_millis(40)).expect("pump a");
    b.pump(Duration::from_millis(40)).expect("pump b");
    assert!(
        a.protocol_error_full().is_none(),
        "client a after rejection"
    );
    assert!(
        b.protocol_error_full().is_none(),
        "client b after rejection"
    );
    assert_eq!(
        sess.status().get("phase").map(String::as_str),
        Some("running")
    );
    sess.quit();
}

#[test]
fn xdg_dialog_does_not_change_mapped_presentation() {
    let mut sess = start_session();
    let mut a = DClient::connect(&sess.socket_path).expect("connect client");
    let seq_a = wait_output_pixel(&sess, COL_A, 0, "initial mapped frame pixel");
    let manager = a.bind_dialog_manager().expect("bind manager");
    let dialog = a.create_dialog_for_main(&manager);
    dialog.set_modal();
    a.flush().expect("flush dialog modal");

    // A mapped window commit with a dialog attached still presents normally.
    let label = a
        .commit_main_solid(COL_B, 160, 120)
        .expect("commit mapped window B");
    a.wait_callback(label).expect("frame callback B");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "mapped commit with dialog attached must not raise a protocol error"
    );
    let seq_b = wait_output_pixel(&sess, COL_B, seq_a, "mapped frame B pixel");
    assert!(seq_b > seq_a, "output commit sequence advanced");
    assert_eq!(
        sess.status().get("phase").map(String::as_str),
        Some("running"),
        "presentation worker remains healthy"
    );
    dialog.unset_modal();
    dialog.destroy();
    manager.destroy();
    a.flush().expect("flush final destroy");
    sess.quit();
}
