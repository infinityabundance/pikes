//! Focused authority protocol tests for the first real terminal application
//! court. These run in the default bounded test suite and do not require foot:
//! - minimal `wl_data_device_manager` v3 object graph presence (foot refuses to
//!   start without this global; selection/DnD data transfer is not implemented),
//! - expanded static basic-US XKB keymap text (self-contained, validated by
//!   the pinned `xkbcli`/libxkbcommon in the lab image),
//! - non-toplevel surface commits are not presented as top-level scene layers.

mod common;

use std::fs::{self, File};
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use common::{
    expected_empty_output, expected_output, expected_solid_scene, fixture_pixels, solid_pixels,
    wait_until, FixtureClient, SessionProc, SolidLayer, FIXTURE_HEIGHT, FIXTURE_STRIDE,
    FIXTURE_WIDTH,
};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_data_device, wl_data_device_manager, wl_data_source,
    wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

const T: Duration = Duration::from_secs(10);

#[derive(Default)]
struct ProbeState {
    released: u32,
    callbacks: u32,
    configure_count: u32,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for ProbeState {
    fn event(
        _state: &mut Self,
        _registry: &wl_registry::WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_buffer::WlBuffer, ()> for ProbeState {
    fn event(
        state: &mut Self,
        _buffer: &wl_buffer::WlBuffer,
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

impl Dispatch<wl_callback::WlCallback, ()> for ProbeState {
    fn event(
        state: &mut Self,
        _callback: &wl_callback::WlCallback,
        event: wl_callback::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_callback::Event::Done { .. }) {
            state.callbacks = state.callbacks.saturating_add(1);
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for ProbeState {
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

impl Dispatch<xdg_surface::XdgSurface, ()> for ProbeState {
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
            state.configure_count = state.configure_count.saturating_add(1);
        }
    }
}

delegate_noop!(ProbeState: ignore wl_compositor::WlCompositor);
delegate_noop!(ProbeState: ignore wl_surface::WlSurface);
delegate_noop!(ProbeState: ignore wl_shm::WlShm);
delegate_noop!(ProbeState: ignore wl_shm_pool::WlShmPool);
delegate_noop!(ProbeState: ignore wl_seat::WlSeat);
delegate_noop!(ProbeState: ignore wl_data_device_manager::WlDataDeviceManager);
delegate_noop!(ProbeState: ignore wl_data_device::WlDataDevice);
delegate_noop!(ProbeState: ignore wl_data_source::WlDataSource);
delegate_noop!(ProbeState: ignore xdg_toplevel::XdgToplevel);

#[test]
fn data_device_manager_global_and_compositor_versions_match_app_minimums() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);

    let stream =
        std::os::unix::net::UnixStream::connect(&sess.socket_path).expect("connect wayland socket");
    let conn = Connection::from_socket(stream).expect("wayland connection");
    let (globals, mut queue) =
        registry_queue_init::<ProbeState>(&conn).expect("registry queue init");
    let qh = queue.handle();
    let mut state = ProbeState::default();

    // Pin the minimum versions foot requires before it initializes a terminal:
    // wl_compositor >= 4, wl_seat >= 5, xdg_wm_base >= 1, wl_shm >= 1 and the
    // minimal wl_data_device_manager v3 object graph.
    let _compositor: wl_compositor::WlCompositor = globals
        .bind(&qh, 4..=4, ())
        .expect("server must advertise wl_compositor >= 4 for a real terminal");
    let _shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ()).expect("bind wl_shm");
    let _wm_base: xdg_wm_base::XdgWmBase = globals.bind(&qh, 1..=1, ()).expect("bind xdg_wm_base");
    let seat: wl_seat::WlSeat = globals
        .bind(&qh, 5..=5, ())
        .expect("server must advertise wl_seat >= 5 for a real terminal");

    let manager: wl_data_device_manager::WlDataDeviceManager = globals
        .bind(&qh, 3..=3, ())
        .expect("server must advertise minimal wl_data_device_manager v3");
    let source = manager.create_data_source(&qh, ());
    let device = manager.get_data_device(&seat, &qh, ());
    source.offer("text/plain;charset=utf-8".to_string());
    device.set_selection(Some(&source), 1);
    conn.flush().expect("flush data device requests");
    queue.roundtrip(&mut state).expect("roundtrip data device");
    // Selection transfer is intentionally not implemented; the object graph
    // must accept the requests without protocol errors and allow clean
    // destruction so a real client (foot) can initialize.
    assert!(device.is_alive());
    assert!(source.is_alive());
    device.set_selection(None, 2);
    source.destroy();
    device.release();
    conn.flush().expect("flush data device cleanup");
    queue.roundtrip(&mut state).expect("roundtrip cleanup");
    assert!(conn.protocol_error().is_none());
    let status = sess.status();
    assert_eq!(status["accepted_connections"], "1");
    assert_eq!(status["active_connections"], "1");
    assert_eq!(status["rejected_commits"], "0");
    sess.quit();
}

#[test]
fn expanded_keymap_is_self_contained_basic_us_and_compiles_with_xkbcli() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client =
        FixtureClient::connect_with_seat(&sess.socket_path, 5).expect("connect with seat");
    client.wait_seat_capabilities(T).expect("seat capabilities");
    client.wait_keymap_count(1, T).expect("keymap event");
    let keymap = &client.keymaps()[0];
    assert_eq!(keymap.format, 1, "XKB_V1 keymap format");
    assert_eq!(keymap.bytes.last(), Some(&0), "keymap is NUL terminated");
    let text = std::str::from_utf8(&keymap.bytes[..keymap.bytes.len() - 1])
        .expect("keymap text is utf8")
        .to_string();

    assert!(
        !text.contains("include "),
        "keymap must be self-contained and not load the system XKB database"
    );
    for needed in [
        "xkb_keymap {",
        "xkb_types \"pikes\"",
        "xkb_symbols \"pikes\"",
        "<AE01> = 10;",
        "<AE10> = 19;",
        "<BKSP> = 22;",
        "<TAB> = 23;",
        "<RTRN> = 36;",
        "<AC01> = 38;",
        "<AB02> = 53;",
        "<AB04> = 55;",
        "<SPCE> = 65;",
        "<LFSH> = 50;",
        "<RTSH> = 62;",
        "<DELE> = 119;",
        "<HOME> = 110;",
        "<FK05> = 71;",
        "<NMLK> = 77;",
        "<PRSC> = 107;",
        "<LWIN> = 133;",
        "modifier_map Shift { <LFSH>, <RTSH> };",
        "modifier_map Mod4 { <LWIN>, <RWIN> };",
        "key <AC01> { type[Group1] = \"TWO_LEVEL\", [ a, A ] };",
        "key <AB02> { type[Group1] = \"TWO_LEVEL\", [ x, X ] };",
        "key <AB03> { type[Group1] = \"TWO_LEVEL\", [ c, C ] };",
        "key <AB04> { type[Group1] = \"TWO_LEVEL\", [ v, V ] };",
        "key <AC03> { type[Group1] = \"TWO_LEVEL\", [ d, D ] };",
        "key <RTRN> { type[Group1] = \"ONE_LEVEL\", [ Return ] };",
        "key <BKSP> { type[Group1] = \"ONE_LEVEL\", [ BackSpace ] };",
    ] {
        assert!(text.contains(needed), "expanded keymap missing {needed:?}");
    }
    for ch in 'a'..='z' {
        let upper = ch.to_ascii_uppercase();
        let pair = format!("[ {ch}, {upper} ]");
        assert!(text.contains(&pair), "keymap missing letter pair {pair}");
    }
    for (pair, line) in [
        ("[ 1, exclam ]", "key <AE01>"),
        ("[ 2, at ]", "key <AE02>"),
        ("[ 3, numbersign ]", "key <AE03>"),
        ("[ 4, dollar ]", "key <AE04>"),
        ("[ 5, percent ]", "key <AE05>"),
        ("[ 6, asciicircum ]", "key <AE06>"),
        ("[ 7, ampersand ]", "key <AE07>"),
        ("[ 8, asterisk ]", "key <AE08>"),
        ("[ 9, parenleft ]", "key <AE09>"),
        ("[ 0, parenright ]", "key <AE10>"),
    ] {
        assert!(text.contains(pair), "keymap missing digit pair {pair}");
        assert!(text.contains(line), "keymap missing digit key line {line}");
    }

    // Validate with the pinned xkbcli/libxkbcommon in the lab image.
    let keymap_path: PathBuf = sess.runtime_dir.join("keymap.xkb");
    fs::write(&keymap_path, &text).expect("write keymap for xkbcli");
    let output = Command::new("xkbcli")
        .arg("compile-keymap")
        .arg("--keymap")
        .arg(&keymap_path)
        .output()
        .expect("run xkbcli compile-keymap");
    assert!(
        output.status.success(),
        "xkbcli compile-keymap failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stdout.len() > 1000,
        "compiled keymap output unexpectedly small: {} bytes",
        output.stdout.len()
    );
    sess.quit();
}

#[test]
fn non_toplevel_surface_commit_is_not_presented_as_scene_layer() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);

    let stream =
        std::os::unix::net::UnixStream::connect(&sess.socket_path).expect("connect wayland socket");
    let conn = Connection::from_socket(stream).expect("wayland connection");
    let (globals, mut queue) =
        registry_queue_init::<ProbeState>(&conn).expect("registry queue init");
    let qh = queue.handle();
    let mut state = ProbeState::default();
    let compositor: wl_compositor::WlCompositor = globals.bind(&qh, 4..=4, ()).expect("bind comp");
    let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ()).expect("bind shm");
    let wm_base: xdg_wm_base::XdgWmBase = globals.bind(&qh, 1..=1, ()).expect("bind wm_base");

    let size = FIXTURE_STRIDE * FIXTURE_HEIGHT;
    let fd = rustix::fs::memfd_create(
        "pikes-role-test",
        rustix::fs::MemfdFlags::CLOEXEC | rustix::fs::MemfdFlags::ALLOW_SEALING,
    )
    .expect("memfd");
    rustix::fs::ftruncate(&fd, size as u64).expect("ftruncate");
    let file = File::from(fd);
    let pixels = fixture_pixels(3, FIXTURE_WIDTH, FIXTURE_HEIGHT);
    file.write_all_at(&pixels, 0).expect("write pixels");
    let pool = shm.create_pool(file.as_fd(), size as i32, &qh, ());
    let buffer = pool.create_buffer(
        0,
        FIXTURE_WIDTH as i32,
        FIXTURE_HEIGHT as i32,
        FIXTURE_STRIDE as i32,
        wl_shm::Format::Xrgb8888,
        &qh,
        (),
    );

    // A roleless surface commit must not enter the top-level scene: the buffer
    // is released and callbacks complete, with no snapshot/commit recorded.
    let roleless = compositor.create_surface(&qh, ());
    roleless.attach(Some(&buffer), 0, 0);
    roleless.damage(0, 0, FIXTURE_WIDTH as i32, FIXTURE_HEIGHT as i32);
    let _cb = roleless.frame(&qh, ());
    roleless.commit();
    conn.flush().expect("flush roleless commit");
    queue.roundtrip(&mut state).expect("roundtrip roleless");
    assert_eq!(state.released, 1, "roleless buffer must be released");
    assert_eq!(state.callbacks, 1, "roleless callback must complete");
    let status = sess.status();
    assert_eq!(status["commits"], "0");
    assert_eq!(status["snapshots"], "0");
    assert_eq!(status["rejected_commits"], "0");
    let (_, frame) = sess.read_output().expect("initial restore frame");
    assert_eq!(frame, expected_empty_output());
    roleless.destroy();

    // A real xdg_toplevel surface on the same connection still maps/presents.
    let surface = compositor.create_surface(&qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg_surface.get_toplevel(&qh, ());
    toplevel.set_title("pikes-role-test".to_string());
    toplevel.set_app_id("pikes.role.test".to_string());
    surface.commit();
    conn.flush().expect("flush initial toplevel commit");
    queue.roundtrip(&mut state).expect("roundtrip configure");
    assert_eq!(state.configure_count, 1, "initial configure delivered");

    surface.attach(Some(&buffer), 0, 0);
    surface.damage(0, 0, FIXTURE_WIDTH as i32, FIXTURE_HEIGHT as i32);
    let _cb2 = surface.frame(&qh, ());
    surface.commit();
    conn.flush().expect("flush toplevel frame");
    sess.wait_output(1, 3, T);
    let status = sess.status();
    assert_eq!(status["commits"], "1");
    assert_eq!(status["snapshots"], "1");
    assert_eq!(status["rejected_commits"], "0");
    wait_until(
        || {
            sess.read_output()
                .is_some_and(|(_, p)| p == expected_output(3))
        },
        T,
        "toplevel frame presented",
    )
    .expect("toplevel frame output");
    // Drain pending release/callback events if any.
    queue.roundtrip(&mut state).expect("final roundtrip");
    assert!(state.released >= 2);
    assert!(state.callbacks >= 2);
    sess.quit();
}

// ---------------------------------------------------------------------------
// Raw xdg-shell configure/ack state-machine fixture (never auto-acks).
// ---------------------------------------------------------------------------

#[derive(Default)]
struct RawXdgState {
    configure_serials: Vec<u32>,
    released: u32,
    callbacks: u32,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for RawXdgState {
    fn event(
        _state: &mut Self,
        _registry: &wl_registry::WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_buffer::WlBuffer, ()> for RawXdgState {
    fn event(
        state: &mut Self,
        _buffer: &wl_buffer::WlBuffer,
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

impl Dispatch<wl_callback::WlCallback, ()> for RawXdgState {
    fn event(
        state: &mut Self,
        _callback: &wl_callback::WlCallback,
        event: wl_callback::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_callback::Event::Done { .. }) {
            state.callbacks = state.callbacks.saturating_add(1);
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for RawXdgState {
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

impl Dispatch<xdg_surface::XdgSurface, ()> for RawXdgState {
    fn event(
        state: &mut Self,
        _xdg_surface: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        // Deliberately do not ack: tests drive ack_configure explicitly.
        if let xdg_surface::Event::Configure { serial } = event {
            state.configure_serials.push(serial);
        }
    }
}

delegate_noop!(RawXdgState: ignore wl_compositor::WlCompositor);
delegate_noop!(RawXdgState: ignore xdg_toplevel::XdgToplevel);
delegate_noop!(RawXdgState: ignore wl_surface::WlSurface);
delegate_noop!(RawXdgState: ignore wl_shm::WlShm);
delegate_noop!(RawXdgState: ignore wl_shm_pool::WlShmPool);

struct RawXdgClient {
    conn: Connection,
    queue: EventQueue<RawXdgState>,
    state: RawXdgState,
    qh: QueueHandle<RawXdgState>,
    compositor: wl_compositor::WlCompositor,
    wm_base: xdg_wm_base::XdgWmBase,
    shm: wl_shm::WlShm,
    buffers: Vec<(File, wl_shm_pool::WlShmPool, wl_buffer::WlBuffer)>,
}

impl RawXdgClient {
    fn connect(socket_path: &std::path::Path) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, queue) =
            registry_queue_init::<RawXdgState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let qh = queue.handle();
        let compositor: wl_compositor::WlCompositor = globals
            .bind(&qh, 4..=4, ())
            .map_err(|e| format!("bind compositor: {e:?}"))?;
        let shm: wl_shm::WlShm = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind shm: {e:?}"))?;
        let wm_base: xdg_wm_base::XdgWmBase = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind wm_base: {e:?}"))?;
        Ok(Self {
            conn,
            queue,
            state: RawXdgState::default(),
            qh,
            compositor,
            wm_base,
            shm,
            buffers: Vec::new(),
        })
    }

    fn pump_until<F: FnMut(&RawXdgState) -> bool>(
        &mut self,
        mut pred: F,
        timeout: Duration,
        what: &str,
    ) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        loop {
            self.queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            if pred(&self.state) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!("timeout waiting for {what}"));
            }
            let Some(guard) = self.queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: 5_000_000,
            };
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
    }

    fn pump_for(&mut self, duration: Duration) {
        let _ = self.pump_until(|_| false, duration, "pump");
    }

    fn create_toplevel(
        &mut self,
    ) -> Result<
        (
            wl_surface::WlSurface,
            xdg_surface::XdgSurface,
            xdg_toplevel::XdgToplevel,
            u32,
        ),
        String,
    > {
        let before = self.state.configure_serials.len();
        let surface = self.compositor.create_surface(&self.qh, ());
        let xdg_surface = self.wm_base.get_xdg_surface(&surface, &self.qh, ());
        let toplevel = xdg_surface.get_toplevel(&self.qh, ());
        toplevel.set_title("pikes-raw-xdg".to_string());
        toplevel.set_app_id("pikes.raw.xdg".to_string());
        surface.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        self.pump_until(
            |s| s.configure_serials.len() > before,
            Duration::from_secs(5),
            "initial xdg configure",
        )?;
        let serial = *self
            .state
            .configure_serials
            .last()
            .expect("configure serial recorded");
        Ok((surface, xdg_surface, toplevel, serial))
    }

    fn ack(&mut self, xdg_surface: &xdg_surface::XdgSurface, serial: u32) -> Result<(), String> {
        xdg_surface.ack_configure(serial);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn unmap(&mut self, surface: &wl_surface::WlSurface) -> Result<(), String> {
        surface.attach(None, 0, 0);
        surface.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn commit_empty(&mut self, surface: &wl_surface::WlSurface) -> Result<(), String> {
        surface.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn commit_buffer(
        &mut self,
        surface: &wl_surface::WlSurface,
        color: [u8; 4],
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        let pixels = solid_pixels(color, width, height);
        let size = pixels.len();
        let fd = rustix::fs::memfd_create(
            "pikes-raw-xdg-shm",
            rustix::fs::MemfdFlags::CLOEXEC | rustix::fs::MemfdFlags::ALLOW_SEALING,
        )
        .map_err(|e| format!("memfd: {e}"))?;
        rustix::fs::ftruncate(&fd, size as u64).map_err(|e| format!("ftruncate: {e}"))?;
        let file = File::from(fd);
        file.write_all_at(&pixels, 0)
            .map_err(|e| format!("write pixels: {e}"))?;
        let pool = self
            .shm
            .create_pool(file.as_fd(), size as i32, &self.qh, ());
        let buffer = pool.create_buffer(
            0,
            width as i32,
            height as i32,
            (width * 4) as i32,
            wl_shm::Format::Xrgb8888,
            &self.qh,
            (),
        );
        surface.attach(Some(&buffer), 0, 0);
        surface.damage(0, 0, width as i32, height as i32);
        let _callback = surface.frame(&self.qh, ());
        surface.commit();
        self.buffers.push((file, pool, buffer));
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn wait_protocol_error(&mut self, timeout: Duration) -> Option<(u32, String)> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(err) = self.conn.protocol_error() {
                return Some((err.code, err.object_interface.clone()));
            }
            let _ = self.queue.dispatch_pending(&mut self.state);
            if let Some(err) = self.conn.protocol_error() {
                return Some((err.code, err.object_interface.clone()));
            }
            if Instant::now() >= deadline {
                return None;
            }
            let Some(guard) = self.queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(
                fd,
                PollFlags::IN | PollFlags::HUP | PollFlags::ERR,
            )];
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: 5_000_000,
            };
            let ready = matches!(poll(&mut pfds, Some(&ts)), Ok(n) if n > 0);
            if ready {
                let _ = guard.read();
            } else {
                drop(guard);
            }
        }
    }
}

const COL_X: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_Y: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];

fn solid_full_output(color: [u8; 4], src_w: u32, src_h: u32) -> Vec<u8> {
    expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w,
        src_h,
        color,
    }])
}

#[test]
fn unacked_initial_buffer_commit_raises_unconfigured_buffer() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut raw = RawXdgClient::connect(&sess.socket_path).expect("raw connect");
    let (surface, _xdg, _toplevel, _serial) = raw.create_toplevel().expect("toplevel");
    // The initial configure was delivered but deliberately not acknowledged.
    raw.commit_buffer(&surface, COL_X, 160, 120)
        .expect("commit buffer request");
    let error = raw
        .wait_protocol_error(T)
        .expect("server must reject unacked initial buffer commit");
    assert_eq!(error.0, 3, "xdg_surface.unconfigured_buffer code");
    assert_eq!(error.1, "xdg_surface");
    let status = sess.status();
    assert_eq!(status["commits"], "0");
    assert_eq!(status["snapshots"], "0");
    assert_eq!(status["rejected_commits"], "0");
    // Authority stays healthy for other clients.
    let mut good = FixtureClient::connect(&sess.socket_path).expect("good client");
    good.begin_frame(2).expect("good frame");
    wait_until(
        || {
            sess.read_output()
                .is_some_and(|(_, pixels)| pixels == expected_output(2))
        },
        T,
        "good client frame after rejected client",
    )
    .expect("good client presented");
    sess.quit();
}

#[test]
fn ack_then_commit_accepted_and_invalid_serial_acks_rejected() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut raw = RawXdgClient::connect(&sess.socket_path).expect("raw connect");
    let (surface, xdg_surface, _toplevel, s1) = raw.create_toplevel().expect("toplevel");
    raw.ack(&xdg_surface, s1).expect("ack initial");
    raw.commit_buffer(&surface, COL_X, 160, 120)
        .expect("commit after ack");
    let expected_x = solid_full_output(COL_X, 160, 120);
    sess.wait_output_raw(1, &expected_x, T, "ack-then-commit presented");
    let status = sess.status();
    assert_eq!(status["commits"], "1");
    assert_eq!(status["snapshots"], "1");
    assert_eq!(status["rejected_commits"], "0");

    // Mapping/tiling sends a second configure (tile size/active). It is left
    // unacked while another buffer commit is made: later configures do not
    // invalidate an unrelated buffer commit from an already-configured surface.
    raw.pump_until(
        |s| s.configure_serials.len() >= 2,
        T,
        "tiled configure after map",
    )
    .expect("second configure");
    let s2 = *raw.state.configure_serials.last().unwrap();
    assert!(s2 > s1, "configure serials must increase: {s1} then {s2}");
    raw.commit_buffer(&surface, COL_Y, 160, 120)
        .expect("commit with pending configure");
    let expected_y = solid_full_output(COL_Y, 160, 120);
    sess.wait_output_raw(
        1,
        &expected_y,
        T,
        "unacked-second-configure commit presented",
    );
    raw.pump_for(Duration::from_millis(30));
    assert!(
        raw.conn.protocol_error().is_none(),
        "valid commit raised error"
    );
    assert_eq!(raw.state.released, 2, "both client buffers released");
    assert!(raw.state.callbacks >= 1, "frame callback delivered");
    assert_eq!(sess.status()["rejected_commits"], "0");
    // The pending configure can still be acknowledged after that commit.
    raw.ack(&xdg_surface, s2).expect("ack second configure");
    raw.pump_for(Duration::from_millis(30));
    assert!(raw.conn.protocol_error().is_none());

    // Duplicate ack of an already-consumed serial is invalid_serial (4).
    raw.ack(&xdg_surface, s2).expect("duplicate ack request");
    let error = raw
        .wait_protocol_error(T)
        .expect("duplicate ack must raise invalid_serial");
    assert_eq!(error.0, 4, "xdg_surface.invalid_serial code");
    assert_eq!(error.1, "xdg_surface");

    // Never-sent serial on a fresh surface is invalid_serial.
    let mut raw2 = RawXdgClient::connect(&sess.socket_path).expect("raw2 connect");
    let (_s2, xdg2, _t2, s1b) = raw2.create_toplevel().expect("toplevel2");
    raw2.ack(&xdg2, s1b + 1000).expect("never-sent ack");
    let error = raw2
        .wait_protocol_error(T)
        .expect("never-sent ack must raise invalid_serial");
    assert_eq!(error.0, 4);
    assert_eq!(error.1, "xdg_surface");

    // Acking serial 0 before any configure was sent is invalid_serial.
    let mut raw3 = RawXdgClient::connect(&sess.socket_path).expect("raw3 connect");
    let surface3 = raw3.compositor.create_surface(&raw3.qh, ());
    let xdg3 = raw3.wm_base.get_xdg_surface(&surface3, &raw3.qh, ());
    let _toplevel3 = xdg3.get_toplevel(&raw3.qh, ());
    raw3.ack(&xdg3, 0).expect("ack zero request");
    let error = raw3
        .wait_protocol_error(T)
        .expect("ack 0 must raise invalid_serial");
    assert_eq!(error.0, 4);
    assert_eq!(error.1, "xdg_surface");
    sess.quit();
}

#[test]
fn multiple_configures_allow_older_ack_and_consume_prior_serials() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut raw = RawXdgClient::connect(&sess.socket_path).expect("raw connect");
    let (surface, xdg_surface, _toplevel, s1) = raw.create_toplevel().expect("toplevel");
    raw.ack(&xdg_surface, s1).expect("ack s1");
    raw.commit_buffer(&surface, COL_X, 160, 120)
        .expect("commit map");
    let expected_x = solid_full_output(COL_X, 160, 120);
    sess.wait_output_raw(1, &expected_x, T, "mapped");
    raw.pump_until(|s| s.configure_serials.len() >= 2, T, "tiled configure s2")
        .expect("s2 delivered");
    let s2 = *raw.state.configure_serials.last().unwrap();
    // A second client mapping causes a re-tile configure on the first client.
    let mut second = common::WmFixtureClient::connect(&sess.socket_path, false).expect("second");
    second
        .commit_solid(COL_Y, 160, 120, T)
        .expect("second commit");
    raw.pump_until(|s| s.configure_serials.len() >= 3, T, "tiled configure s3")
        .expect("s3 delivered");
    let s3 = *raw.state.configure_serials.last().unwrap();
    assert!(s1 < s2 && s2 < s3, "serials must increase: {s1},{s2},{s3}");
    // Acking an older pending configure (s2) is valid and leaves s3 pending;
    // acking the latest s3 then consumes both.
    raw.ack(&xdg_surface, s2).expect("ack older s2");
    raw.pump_for(Duration::from_millis(30));
    assert!(
        raw.conn.protocol_error().is_none(),
        "acking an older still-pending configure must be valid"
    );
    raw.ack(&xdg_surface, s3).expect("ack latest s3");
    raw.pump_for(Duration::from_millis(30));
    assert!(raw.conn.protocol_error().is_none());
    // The consumed older serial can no longer be acked.
    raw.ack(&xdg_surface, s2).expect("stale ack request");
    let error = raw
        .wait_protocol_error(T)
        .expect("stale ack must raise invalid_serial");
    assert_eq!(error.0, 4);
    assert_eq!(error.1, "xdg_surface");
    sess.quit();
}

#[test]
fn surface_destroyed_before_ack_is_cleaned_without_error() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut raw = RawXdgClient::connect(&sess.socket_path).expect("raw connect");
    let (surface, xdg_surface, toplevel, _serial) = raw.create_toplevel().expect("toplevel");
    // Destroy the role object, then xdg_surface and wl_surface without ever
    // acknowledging the delivered initial configure.
    toplevel.destroy();
    xdg_surface.destroy();
    surface.destroy();
    raw.conn.flush().expect("flush destroy");
    raw.pump_for(Duration::from_millis(40));
    assert!(
        raw.conn.protocol_error().is_none(),
        "destroy before ack must not raise a protocol error"
    );
    let status = sess.status();
    assert_eq!(status["commits"], "0");
    assert_eq!(status["snapshots"], "0");
    // The same connection can create a fresh role surface and complete the
    // configure/ack/commit sequence normally.
    let (surface2, xdg2, _t2, s2) = raw.create_toplevel().expect("fresh toplevel");
    raw.ack(&xdg2, s2).expect("ack fresh");
    raw.commit_buffer(&surface2, COL_X, 160, 120)
        .expect("commit fresh");
    wait_until(
        || {
            sess.read_output()
                .is_some_and(|(_, pixels)| pixels == solid_full_output(COL_X, 160, 120))
        },
        T,
        "fresh surface presented",
    )
    .expect("fresh surface output");
    assert!(raw.conn.protocol_error().is_none());
    assert_eq!(sess.status()["rejected_commits"], "0");
    sess.quit();
}

#[test]
fn unmap_keeps_xdg_identity_and_remap_requires_initial_configure_ack() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut raw = RawXdgClient::connect(&sess.socket_path).expect("raw connect");
    let (surface, xdg_surface, toplevel, s1) = raw.create_toplevel().expect("toplevel");
    raw.ack(&xdg_surface, s1).expect("ack initial");
    raw.commit_buffer(&surface, COL_X, 160, 120)
        .expect("commit initial map");
    wait_until(
        || {
            sess.read_output()
                .is_some_and(|(_, p)| p == solid_full_output(COL_X, 160, 120))
        },
        T,
        "initial mapped frame",
    )
    .expect("initial mapped output");

    // Unmap via a null buffer commit. Presentation is removed and snapshots
    // are released, while all protocol objects remain alive.
    raw.unmap(&surface).expect("unmap request");
    wait_until(
        || {
            sess.read_output()
                .is_some_and(|(_, p)| p == expected_empty_output())
        },
        T,
        "unmapped background",
    )
    .expect("unmapped output");
    let st = sess.wait_status(|s| s["snapshots"] == "0", T, "unmap snapshot release");
    assert_eq!(st["accepted_connections"], "1");
    assert_eq!(st["active_connections"], "1");
    assert!(surface.is_alive() && xdg_surface.is_alive() && toplevel.is_alive());

    // Normative remap: commit without a buffer again, wait for a fresh
    // configure serial, acknowledge it, then attach a buffer.
    let before = raw.state.configure_serials.len();
    raw.commit_empty(&surface).expect("remap initial commit");
    raw.pump_until(
        |s| s.configure_serials.len() > before,
        T,
        "remap initial configure",
    )
    .expect("remap configure delivered");
    let s2 = *raw.state.configure_serials.last().unwrap();
    assert!(
        s2 > s1,
        "configure serials stay monotonic across unmap: {s1} then {s2}"
    );
    raw.ack(&xdg_surface, s2).expect("ack remap configure");
    raw.commit_buffer(&surface, COL_Y, 160, 120)
        .expect("commit remap buffer");
    wait_until(
        || {
            sess.read_output()
                .is_some_and(|(_, p)| p == solid_full_output(COL_Y, 160, 120))
        },
        T,
        "remapped frame",
    )
    .expect("remapped output");
    let st = sess.status();
    assert_eq!(st["accepted_connections"], "1");
    assert_eq!(st["active_connections"], "1");
    assert_eq!(st["commits"], "2");
    assert_eq!(st["rejected_commits"], "0");
    assert_eq!(st["stale_rejected"], "0");
    assert_eq!(st["duplicates_ignored"], "0");

    // Destroying the reused objects after the remap cleans up fully and a new
    // role surface on the same connection still works.
    toplevel.destroy();
    xdg_surface.destroy();
    surface.destroy();
    raw.conn.flush().expect("flush destroy after remap");
    raw.pump_for(Duration::from_millis(30));
    assert!(raw.conn.protocol_error().is_none());
    let st = sess.wait_status(
        |s| s["snapshots"] == "0" && s["active_connections"] == "1",
        T,
        "destroy after remap cleanup",
    );
    assert_eq!(st["accepted_connections"], "1");
    let (surface2, xdg2, _t2, s3) = raw.create_toplevel().expect("fresh toplevel");
    raw.ack(&xdg2, s3).expect("ack fresh");
    raw.commit_buffer(&surface2, COL_X, 160, 120)
        .expect("commit fresh");
    wait_until(
        || {
            sess.read_output()
                .is_some_and(|(_, p)| p == solid_full_output(COL_X, 160, 120))
        },
        T,
        "fresh surface after destroy",
    )
    .expect("fresh output");
    assert!(raw.conn.protocol_error().is_none());
    sess.quit();
}

#[test]
fn remap_buffer_commit_before_new_ack_raises_unconfigured_buffer() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut raw = RawXdgClient::connect(&sess.socket_path).expect("raw connect");
    let (surface, xdg_surface, _toplevel, s1) = raw.create_toplevel().expect("toplevel");
    raw.ack(&xdg_surface, s1).expect("ack initial");
    raw.commit_buffer(&surface, COL_X, 160, 120).expect("map");
    wait_until(
        || {
            sess.read_output()
                .is_some_and(|(_, p)| p == solid_full_output(COL_X, 160, 120))
        },
        T,
        "mapped",
    )
    .expect("mapped output");
    raw.unmap(&surface).expect("unmap");
    wait_until(
        || {
            sess.read_output()
                .is_some_and(|(_, p)| p == expected_empty_output())
        },
        T,
        "unmapped",
    )
    .expect("unmapped output");
    let before = raw.state.configure_serials.len();
    raw.commit_empty(&surface).expect("remap initial commit");
    raw.pump_until(|s| s.configure_serials.len() > before, T, "remap configure")
        .expect("remap configure");
    // Attaching a buffer before acknowledging the new initial configure must
    // fail with xdg_surface.unconfigured_buffer (code 3).
    raw.commit_buffer(&surface, COL_Y, 160, 120)
        .expect("unacked remap commit request");
    let error = raw
        .wait_protocol_error(T)
        .expect("remap buffer before ack must error");
    assert_eq!(error.0, 3, "xdg_surface.unconfigured_buffer code");
    assert_eq!(error.1, "xdg_surface");
    assert_eq!(sess.status()["accepted_connections"], "1");
    sess.quit();
}

#[test]
fn unmap_preserves_consumed_ack_serial_watermark() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut raw = RawXdgClient::connect(&sess.socket_path).expect("raw connect");
    let (surface, xdg_surface, _toplevel, s1) = raw.create_toplevel().expect("toplevel");
    raw.ack(&xdg_surface, s1).expect("ack initial");
    raw.commit_buffer(&surface, COL_X, 160, 120).expect("map");
    wait_until(
        || {
            sess.read_output()
                .is_some_and(|(_, p)| p == solid_full_output(COL_X, 160, 120))
        },
        T,
        "mapped",
    )
    .expect("mapped output");
    raw.unmap(&surface).expect("unmap");
    wait_until(
        || {
            sess.read_output()
                .is_some_and(|(_, p)| p == expected_empty_output())
        },
        T,
        "unmapped",
    )
    .expect("unmapped output");
    // The pre-unmap serial was already consumed by the earlier ack; the
    // watermark survives unmap, so re-acking it is still invalid_serial (4).
    raw.ack(&xdg_surface, s1).expect("duplicate pre-unmap ack");
    let error = raw
        .wait_protocol_error(T)
        .expect("re-acking consumed pre-unmap serial must error");
    assert_eq!(error.0, 4, "xdg_surface.invalid_serial code");
    assert_eq!(error.1, "xdg_surface");
    sess.quit();
}
