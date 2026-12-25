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
use std::time::Duration;

use common::{
    expected_empty_output, expected_output, fixture_pixels, wait_until, FixtureClient, SessionProc,
    FIXTURE_HEIGHT, FIXTURE_STRIDE, FIXTURE_WIDTH,
};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_data_device, wl_data_device_manager, wl_data_source,
    wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, Proxy, QueueHandle};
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
        "<AB02> = 54;",
        "<AB04> = 56;",
        "<SPCE> = 65;",
        "<LFSH> = 50;",
        "<RTSH> = 62;",
        "modifier_map Shift { <LFSH>, <RTSH> };",
        "key <AC01> { type[Group1] = \"TWO_LEVEL\", [ a, A ] };",
        "key <AB02> { type[Group1] = \"TWO_LEVEL\", [ c, C ] };",
        "key <AB04> { type[Group1] = \"TWO_LEVEL\", [ b, B ] };",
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
