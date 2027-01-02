//! Default-suite tests for bounded real `wp_alpha_modifier_v1` (v1) authority
//! support: global advertisement/bind, manager destroy no-op and rebind,
//! duplicate `get_surface` `already_constructed` on the manager, default opaque
//! pixels, multiplier blending over the background (including XRGB alpha of
//! one), state-only alpha commits without a new snapshot copy, destroy
//! double-buffered revert and recreation, dead-surface `no_surface` errors and
//! cleanup, bounds, layer-shell composition and hidden-surface storage.
//!
//! The exact combined layer opacity uses the documented round-half-up formula
//! `(base * factor + u32::MAX/2) / u32::MAX` clamped to `0..=1000`; the
//! renderer already blends `Layer.opacity` for XRGB layers as
//! `((src * m + dst * (1000 - m) + 500) / 1000)` per channel with output alpha
//! `0xFF`.

mod common;

use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::time::{Duration, Instant};

use common::{expected_empty_output, make_memfd, solid_pixels, SessionProc};
use pikes::backend::software::BACKGROUND;
use pikes::core::{OUTPUT_HEIGHT, OUTPUT_WIDTH};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use wayland_client::globals::{registry_queue_init, GlobalList, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_registry, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, QueueHandle};
use wayland_protocols::wp::alpha_modifier::v1::client::wp_alpha_modifier_surface_v1::WpAlphaModifierSurfaceV1;
use wayland_protocols::wp::alpha_modifier::v1::client::wp_alpha_modifier_v1::WpAlphaModifierV1;
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

const T: Duration = Duration::from_secs(10);
const MANAGER: &str = "wp_alpha_modifier_v1";
const SURFACE_OBJECT: &str = "wp_alpha_modifier_surface_v1";
const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_L: [u8; 4] = [0x40, 0x80, 0xC0, 0xFF];
const WIN_W: u32 = 160;
const WIN_H: u32 = 120;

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

/// Documented combined layer opacity in thousandths.
fn combined_opacity(base: u16, factor: u32) -> u16 {
    let max = u64::from(u32::MAX);
    let value = (u64::from(base) * u64::from(factor) + max / 2) / max;
    value.min(1000) as u16
}

fn blend_channel(src: u8, dst: u8, opacity: u16) -> u8 {
    let m = u32::from(opacity);
    ((u32::from(src) * m + u32::from(dst) * (1000 - m) + 500) / 1000) as u8
}

fn expected_rect_scene(x: i32, y: i32, w: u32, h: u32, color: [u8; 4], opacity: u16) -> Vec<u8> {
    let mut out = expected_empty_output();
    let blended = [
        blend_channel(color[0], BACKGROUND[0], opacity),
        blend_channel(color[1], BACKGROUND[1], opacity),
        blend_channel(color[2], BACKGROUND[2], opacity),
        0xFF,
    ];
    for oy in y..y.saturating_add(h as i32) {
        if oy < 0 || oy >= OUTPUT_HEIGHT as i32 {
            continue;
        }
        for ox in x..x.saturating_add(w as i32) {
            if ox < 0 || ox >= OUTPUT_WIDTH as i32 {
                continue;
            }
            let i = ((oy as usize) * OUTPUT_WIDTH as usize + ox as usize) * 4;
            out[i..i + 4].copy_from_slice(&blended);
        }
    }
    out
}

fn pixel_at(pixels: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y as usize) * OUTPUT_WIDTH as usize + x as usize) * 4;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
}

#[derive(Default)]
struct AState {
    configured: bool,
    callbacks: Vec<u64>,
    layer_configured: bool,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for AState {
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

impl Dispatch<wl_callback::WlCallback, u64> for AState {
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

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for AState {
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

impl Dispatch<xdg_surface::XdgSurface, ()> for AState {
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

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for AState {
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

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, ()> for AState {
    fn event(
        state: &mut Self,
        layer_surface: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let zwlr_layer_surface_v1::Event::Configure { serial, .. } = event {
            layer_surface.ack_configure(serial);
            state.layer_configured = true;
        }
    }
}

delegate_noop!(AState: ignore wl_compositor::WlCompositor);
delegate_noop!(AState: ignore wl_surface::WlSurface);
delegate_noop!(AState: ignore wl_shm::WlShm);
delegate_noop!(AState: ignore wl_shm_pool::WlShmPool);
delegate_noop!(AState: ignore wl_buffer::WlBuffer);
delegate_noop!(AState: ignore WpAlphaModifierV1);
delegate_noop!(AState: ignore WpAlphaModifierSurfaceV1);
delegate_noop!(AState: ignore zwlr_layer_shell_v1::ZwlrLayerShellV1);

#[allow(dead_code)] // xdg_surface/toplevel keep the protocol objects alive
struct Toplevel {
    surface: wl_surface::WlSurface,
    xdg_surface: xdg_surface::XdgSurface,
    toplevel: xdg_toplevel::XdgToplevel,
}

struct AClient {
    conn: Connection,
    queue: EventQueue<AState>,
    state: AState,
    qh: QueueHandle<AState>,
    globals: GlobalList,
    compositor: wl_compositor::WlCompositor,
    wm_base: xdg_wm_base::XdgWmBase,
    layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1,
    pool: wl_shm_pool::WlShmPool,
    file: File,
    buffers: Vec<wl_buffer::WlBuffer>,
    next_frame: u64,
}

impl AClient {
    fn connect(socket_path: &Path) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, queue) =
            registry_queue_init::<AState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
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
        let layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = globals
            .bind(&qh, 1..=4, ())
            .map_err(|e| format!("bind layer shell: {e:?}"))?;
        let size = u64::from(OUTPUT_WIDTH) * u64::from(OUTPUT_HEIGHT) * 4;
        let file = make_memfd("pikes-alpha-client-shm", size);
        let pool = shm.create_pool(file.as_fd(), size as i32, &qh, ());
        Ok(Self {
            conn,
            queue,
            state: AState::default(),
            qh,
            globals,
            compositor,
            wm_base,
            layer_shell,
            pool,
            file,
            buffers: Vec::new(),
            next_frame: 0,
        })
    }

    fn advertised_global_version(&self, interface: &str) -> Option<u32> {
        self.globals.contents().with_list(|list| {
            list.iter()
                .find(|global| global.interface == interface)
                .map(|global| global.version)
        })
    }

    fn bind_alpha_manager(&mut self) -> Result<WpAlphaModifierV1, String> {
        let manager: WpAlphaModifierV1 = self
            .globals
            .bind(&self.qh, 1..=1, ())
            .map_err(|e| format!("bind alpha modifier: {e:?}"))?;
        self.flush()?;
        Ok(manager)
    }

    fn create_surface(&mut self) -> wl_surface::WlSurface {
        self.compositor.create_surface(&self.qh, ())
    }

    fn create_toplevel(&mut self) -> Result<Toplevel, String> {
        let surface = self.create_surface();
        let xdg_surface = self.wm_base.get_xdg_surface(&surface, &self.qh, ());
        let toplevel = xdg_surface.get_toplevel(&self.qh, ());
        toplevel.set_title("pikes-alpha-fixture".to_string());
        toplevel.set_app_id("pikes.alpha_modifier.fixture".to_string());
        self.flush()?;
        surface.commit();
        self.flush()?;
        self.pump_until(T, "toplevel configure", |s| s.configured)?;
        Ok(Toplevel {
            surface,
            xdg_surface,
            toplevel,
        })
    }

    fn create_layer(
        &mut self,
        width: u32,
        height: u32,
    ) -> Result<
        (
            wl_surface::WlSurface,
            zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
        ),
        String,
    > {
        let surface = self.create_surface();
        let layer_surface = self.layer_shell.get_layer_surface(
            &surface,
            None,
            zwlr_layer_shell_v1::Layer::Top,
            "pikes-alpha-layer".to_string(),
            &self.qh,
            (),
        );
        layer_surface
            .set_anchor(zwlr_layer_surface_v1::Anchor::Top | zwlr_layer_surface_v1::Anchor::Left);
        layer_surface.set_size(width, height);
        layer_surface.set_exclusive_zone(0);
        layer_surface
            .set_keyboard_interactivity(zwlr_layer_surface_v1::KeyboardInteractivity::None);
        self.state.layer_configured = false;
        surface.commit();
        self.flush()?;
        self.pump_until(T, "layer configure", |s| s.layer_configured)?;
        Ok((surface, layer_surface))
    }

    fn create_alpha(
        &mut self,
        manager: &WpAlphaModifierV1,
        surface: &wl_surface::WlSurface,
    ) -> WpAlphaModifierSurfaceV1 {
        let object = manager.get_surface(surface, &self.qh, ());
        let _ = self.flush();
        object
    }

    fn map_solid(
        &mut self,
        surface: &wl_surface::WlSurface,
        color: [u8; 4],
        alpha_byte: u8,
        width: u32,
        height: u32,
    ) -> Result<u64, String> {
        let mut pixels = solid_pixels(color, width, height);
        if alpha_byte != 0xFF {
            for chunk in pixels.as_chunks_mut::<4>().0 {
                chunk[3] = alpha_byte;
            }
        }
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

    fn commit_empty(&mut self, surface: &wl_surface::WlSurface) -> Result<Option<u64>, String> {
        let label = self.next_frame;
        self.next_frame += 1;
        let _ = surface.frame(&self.qh, label);
        surface.commit();
        self.flush()?;
        Ok(Some(label))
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

    fn pump_until<F: FnMut(&AState) -> bool>(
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

fn assert_error(
    client: &mut AClient,
    expected_interface: &str,
    what: &str,
) -> (u32, String, String) {
    let (code, interface, message) = client
        .wait_protocol_error(T)
        .unwrap_or_else(|| panic!("{what}: expected protocol error"));
    assert_eq!(code, 0, "{what}: error code ({message})");
    assert_eq!(interface, expected_interface, "{what}: error interface");
    assert!(!message.is_empty(), "{what}: error must carry a message");
    (code, interface, message)
}

#[test]
fn alpha_modifier_global_v1_manager_destroy_noop_and_rebind() {
    let mut sess = start_session();
    let mut a = AClient::connect(&sess.socket_path).expect("connect client a");
    assert_eq!(a.advertised_global_version(MANAGER), Some(1));
    let manager = a.bind_alpha_manager().expect("bind alpha manager");
    let surface = a.create_surface();
    let object = a.create_alpha(&manager, &surface);
    object.set_multiplier(0x8000_0000);
    surface.commit();
    a.flush().expect("flush commit");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "alpha set/commit must not raise a protocol error"
    );

    // Manager destroy is a valid no-op: existing object stays usable.
    manager.destroy();
    a.flush().expect("flush manager destroy");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "manager destroy no error"
    );
    object.set_multiplier(u32::MAX);
    surface.commit();
    a.flush().expect("flush object after manager destroy");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "object must survive manager destroy"
    );

    // Rebinding works and creates new objects normally.
    let manager2 = a.bind_alpha_manager().expect("rebind alpha manager");
    let surface2 = a.create_surface();
    let object2 = a.create_alpha(&manager2, &surface2);
    object2.set_multiplier(0x4000_0000);
    surface2.commit();
    a.flush().expect("flush rebound");
    a.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        a.protocol_error_full().is_none(),
        "rebind and new alpha object must succeed"
    );
    object.destroy();
    object2.destroy();
    manager2.destroy();
    a.flush().expect("flush destroys");
    sess.quit();
}

#[test]
fn alpha_modifier_default_keeps_opaque_pixels() {
    let mut sess = start_session();
    let mut a = AClient::connect(&sess.socket_path).expect("connect client");
    let main = a.create_toplevel().expect("create toplevel");
    let label = a
        .map_solid(&main.surface, COL_A, 0xFF, WIN_W, WIN_H)
        .expect("map solid");
    a.pump_until(T, "map callback", |s| s.callbacks.contains(&label))
        .expect("map frame");
    let expected = expected_rect_scene(0, 0, WIN_W, WIN_H, COL_A, 1000);
    sess.wait_output_raw(1, &expected, T, "opaque default window");

    // Default multiplier UINT32_MAX with an alpha object attached and a
    // state-only commit is pixel-identical to the current behaviour.
    let manager = a.bind_alpha_manager().expect("bind manager");
    let object = a.create_alpha(&manager, &main.surface);
    object.set_multiplier(u32::MAX);
    let _ = a.commit_empty(&main.surface).expect("state-only commit");
    a.pump(Duration::from_millis(20)).expect("pump");
    assert!(a.protocol_error_full().is_none(), "default alpha accepted");
    let (_, pixels) = sess.wait_output_raw(1, &expected, T, "default multiplier output");
    assert_eq!(pixel_at(&pixels, 10, 10), COL_A);
    object.destroy();
    manager.destroy();
    a.flush().expect("flush");
    sess.quit();
}

#[test]
fn alpha_modifier_multiplier_blends_zero_mid_max_and_xrgb_alpha_one() {
    let mut sess = start_session();
    let mut a = AClient::connect(&sess.socket_path).expect("connect client");
    let main = a.create_toplevel().expect("create toplevel");
    let label = a
        .map_solid(&main.surface, COL_A, 0xFF, WIN_W, WIN_H)
        .expect("map solid");
    a.pump_until(T, "map callback", |s| s.callbacks.contains(&label))
        .expect("map frame");
    let opaque = expected_rect_scene(0, 0, WIN_W, WIN_H, COL_A, 1000);
    sess.wait_output_raw(1, &opaque, T, "initial opaque window");

    let manager = a.bind_alpha_manager().expect("bind manager");
    let object = a.create_alpha(&manager, &main.surface);

    // Zero factor is fully transparent over the output background.
    object.set_multiplier(0);
    let _ = a.commit_empty(&main.surface).expect("zero commit");
    sess.wait_output_raw(1, &expected_empty_output(), T, "zero alpha background");
    let (_, pixels) = sess.read_output().expect("output");
    assert_eq!(pixel_at(&pixels, 10, 10), BACKGROUND);

    // Mid factor 0x80000000 -> combined opacity 500 over the background.
    object.set_multiplier(0x8000_0000);
    let _ = a.commit_empty(&main.surface).expect("mid commit");
    let mid = combined_opacity(1000, 0x8000_0000);
    assert_eq!(mid, 500);
    let expected_mid = expected_rect_scene(0, 0, WIN_W, WIN_H, COL_A, mid);
    let (_, pixels) = sess.wait_output_raw(1, &expected_mid, T, "mid alpha blend");
    assert_eq!(
        pixel_at(&pixels, 10, 10),
        [
            blend_channel(COL_A[0], BACKGROUND[0], 500),
            blend_channel(COL_A[1], BACKGROUND[1], 500),
            blend_channel(COL_A[2], BACKGROUND[2], 500),
            0xFF,
        ]
    );

    // XRGB buffer with alpha byte zero still honours the multiplier as an
    // alpha-of-one factor (the renderer forces output alpha 0xFF).
    let alpha0_label = a
        .map_solid(&main.surface, COL_A, 0x00, WIN_W, WIN_H)
        .expect("map xrgb alpha0");
    a.pump_until(T, "xrgb callback", |s| s.callbacks.contains(&alpha0_label))
        .expect("xrgb frame");
    sess.wait_output_raw(1, &expected_mid, T, "xrgb alpha-of-one mid blend");

    // UINT32_MAX restores exact opaque pixels.
    object.set_multiplier(u32::MAX);
    let _ = a.commit_empty(&main.surface).expect("max commit");
    let (_, pixels) = sess.wait_output_raw(1, &opaque, T, "max alpha restores opaque");
    assert_eq!(pixel_at(&pixels, 10, 10), COL_A);
    object.destroy();
    manager.destroy();
    a.flush().expect("flush");
    sess.quit();
}

#[test]
fn alpha_modifier_state_only_commit_updates_output_without_new_snapshot() {
    let mut sess = start_session();
    let mut a = AClient::connect(&sess.socket_path).expect("connect client");
    let main = a.create_toplevel().expect("create toplevel");
    let label = a
        .map_solid(&main.surface, COL_A, 0xFF, WIN_W, WIN_H)
        .expect("map solid");
    a.pump_until(T, "map callback", |s| s.callbacks.contains(&label))
        .expect("map frame");
    sess.wait_output_raw(
        1,
        &expected_rect_scene(0, 0, WIN_W, WIN_H, COL_A, 1000),
        T,
        "initial opaque",
    );
    let before_copies = sess.val_u64("snapshot_full_copies");

    let manager = a.bind_alpha_manager().expect("bind manager");
    let object = a.create_alpha(&manager, &main.surface);
    object.set_multiplier(0x8000_0000);
    let frame = a
        .commit_empty(&main.surface)
        .expect("state-only alpha commit")
        .expect("frame label");
    a.pump_until(T, "state-only callback", |s| s.callbacks.contains(&frame))
        .expect("state-only frame callback completes");
    assert!(
        a.protocol_error_full().is_none(),
        "state-only alpha commit accepted"
    );
    let expected = expected_rect_scene(0, 0, WIN_W, WIN_H, COL_A, 500);
    let (_, pixels) = sess.wait_output_raw(1, &expected, T, "state-only blend update");
    assert_eq!(pixel_at(&pixels, 10, 10)[3], 0xFF);
    assert_eq!(
        sess.val_u64("snapshot_full_copies"),
        before_copies,
        "state-only alpha commit must not create a new snapshot or full copy"
    );
    object.destroy();
    manager.destroy();
    a.flush().expect("flush");
    sess.quit();
}

#[test]
fn alpha_modifier_destroy_reverts_opaque_on_next_commit_and_allows_recreation() {
    let mut sess = start_session();
    let mut a = AClient::connect(&sess.socket_path).expect("connect client");
    let main = a.create_toplevel().expect("create toplevel");
    let label = a
        .map_solid(&main.surface, COL_A, 0xFF, WIN_W, WIN_H)
        .expect("map solid");
    a.pump_until(T, "map callback", |s| s.callbacks.contains(&label))
        .expect("map frame");
    let opaque = expected_rect_scene(0, 0, WIN_W, WIN_H, COL_A, 1000);
    sess.wait_output_raw(1, &opaque, T, "opaque window");

    let manager = a.bind_alpha_manager().expect("bind manager");
    let object = a.create_alpha(&manager, &main.surface);
    object.set_multiplier(0);
    let _ = a.commit_empty(&main.surface).expect("zero commit");
    sess.wait_output_raw(1, &expected_empty_output(), T, "zero transparent");
    assert_eq!(
        pixel_at(&sess.read_output().expect("output").1, 10, 10),
        BACKGROUND
    );

    // Destroy is double-buffered: pending revert to opaque applies on the next
    // wl_surface.commit, not before.
    object.destroy();
    a.flush().expect("flush destroy");
    a.pump(Duration::from_millis(40)).expect("pump destroy");
    assert!(a.protocol_error_full().is_none(), "object destroy accepted");
    let (_, pixels) = sess.read_output().expect("output");
    assert_eq!(
        pixel_at(&pixels, 10, 10),
        BACKGROUND,
        "destroy revert must stay pending until the surface commit"
    );

    let _ = a.commit_empty(&main.surface).expect("revert commit");
    sess.wait_output_raw(1, &opaque, T, "destroy revert opaque");
    assert!(a.protocol_error_full().is_none(), "revert commit accepted");

    // Recreation after destroy works and its multiplier applies.
    let object2 = a.create_alpha(&manager, &main.surface);
    object2.set_multiplier(0x8000_0000);
    let _ = a.commit_empty(&main.surface).expect("recreated commit");
    sess.wait_output_raw(
        1,
        &expected_rect_scene(0, 0, WIN_W, WIN_H, COL_A, 500),
        T,
        "recreated object blend",
    );
    assert!(a.protocol_error_full().is_none(), "recreation accepted");
    object2.destroy();
    manager.destroy();
    a.flush().expect("flush");
    sess.quit();
}

#[test]
fn alpha_modifier_duplicate_get_surface_raises_already_constructed() {
    let mut sess = start_session();
    let mut a = AClient::connect(&sess.socket_path).expect("connect client a");
    let main = a.create_toplevel().expect("create toplevel a");
    let manager_a = a.bind_alpha_manager().expect("bind manager a");
    let object_a = a.create_alpha(&manager_a, &main.surface);
    object_a.set_multiplier(0x8000_0000);
    let _ = a.commit_empty(&main.surface).expect("commit a");

    // Duplicate get_surface on another connection for its own live surface
    // raises already_constructed (0) on the manager resource.
    let mut b = AClient::connect(&sess.socket_path).expect("connect client b");
    let surface_b = b.create_surface();
    let manager_b = b.bind_alpha_manager().expect("bind manager b");
    let _first = b.create_alpha(&manager_b, &surface_b);
    b.pump(Duration::from_millis(20)).expect("pump b");
    assert!(b.protocol_error_full().is_none(), "first object accepted");
    let _duplicate = manager_b.get_surface(&surface_b, &b.qh, ());
    b.flush().expect("flush duplicate");
    let _ = assert_error(&mut b, MANAGER, "duplicate get_surface");
    drop(b);
    wait_active_connections_below(&sess, active_connections(&sess) + 1, "duplicate client");

    // Unrelated client a and its existing object stay healthy.
    object_a.set_multiplier(0x4000_0000);
    let _ = a
        .commit_empty(&main.surface)
        .expect("commit a after duplicate");
    a.pump(Duration::from_millis(40)).expect("pump a");
    assert!(a.protocol_error_full().is_none(), "client a unaffected");

    // After object destroy a new object can be created for the same surface.
    object_a.destroy();
    a.flush().expect("flush destroy a");
    let object_a2 = a.create_alpha(&manager_a, &main.surface);
    object_a2.set_multiplier(0x2000_0000);
    let _ = a.commit_empty(&main.surface).expect("commit a2");
    a.pump(Duration::from_millis(40)).expect("pump a2");
    assert!(a.protocol_error_full().is_none(), "recreation accepted");
    assert_eq!(
        sess.status().get("phase").map(String::as_str),
        Some("running")
    );
    object_a2.destroy();
    manager_a.destroy();
    a.flush().expect("flush");
    sess.quit();
}

#[test]
fn alpha_modifier_surface_destroy_raises_no_surface_and_teardown_cleanup() {
    let mut sess = start_session();
    let mut healthy = AClient::connect(&sess.socket_path).expect("connect healthy client");
    let healthy_surface = healthy.create_surface();
    let healthy_manager = healthy.bind_alpha_manager().expect("bind healthy manager");
    let healthy_object = healthy.create_alpha(&healthy_manager, &healthy_surface);
    healthy_object.set_multiplier(0x8000_0000);
    healthy_surface.commit();
    healthy.flush().expect("flush healthy");

    // set_multiplier after the associated wl_surface is destroyed raises
    // no_surface (0) on the alpha-modifier surface resource.
    let baseline = active_connections(&sess);
    let mut dead = AClient::connect(&sess.socket_path).expect("connect dead client");
    let manager = dead.bind_alpha_manager().expect("bind manager");
    let surface = dead.create_surface();
    let object = dead.create_alpha(&manager, &surface);
    object.set_multiplier(0x8000_0000);
    surface.commit();
    dead.flush().expect("flush dead setup");
    dead.pump(Duration::from_millis(40)).expect("pump setup");
    assert!(dead.protocol_error_full().is_none(), "setup accepted");
    surface.destroy();
    dead.flush().expect("flush surface destroy");
    dead.pump(Duration::from_millis(40))
        .expect("pump surface destroy");
    object.set_multiplier(1);
    dead.flush().expect("flush dead request");
    let _ = assert_error(
        &mut dead,
        SURFACE_OBJECT,
        "set_multiplier after surface death",
    );
    drop(dead);
    wait_active_connections_below(&sess, baseline + 1, "dead client cleanup");

    // destroy after surface death is the protocol's silent cleanup path.
    let mut dead2 = AClient::connect(&sess.socket_path).expect("connect dead2 client");
    let manager2 = dead2.bind_alpha_manager().expect("bind manager2");
    let surface2 = dead2.create_surface();
    let object2 = dead2.create_alpha(&manager2, &surface2);
    object2.set_multiplier(7);
    surface2.commit();
    dead2.flush().expect("flush dead2 setup");
    dead2.pump(Duration::from_millis(40)).expect("pump setup");
    surface2.destroy();
    dead2.flush().expect("flush surface2 destroy");
    dead2
        .pump(Duration::from_millis(40))
        .expect("pump surface2 destroy");
    object2.destroy();
    dead2.flush().expect("flush object2 destroy");
    dead2
        .pump(Duration::from_millis(40))
        .expect("pump object2 destroy");
    assert!(
        dead2.protocol_error_full().is_none(),
        "destroy after surface death is silent cleanup"
    );
    drop(dead2);

    // Disconnect cleanup drops records silently and leaves others healthy.
    let baseline = active_connections(&sess);
    let mut gone = AClient::connect(&sess.socket_path).expect("connect gone client");
    let gone_manager = gone.bind_alpha_manager().expect("bind gone manager");
    let gone_surface = gone.create_surface();
    let _gone_object = gone.create_alpha(&gone_manager, &gone_surface);
    let with_gone = active_connections(&sess);
    assert!(with_gone >= baseline + 1);
    drop(gone);
    wait_active_connections_below(&sess, with_gone, "gone client disconnect cleanup");
    healthy_object.set_multiplier(0x4000_0000);
    healthy_surface.commit();
    healthy.flush().expect("flush healthy after teardown");
    healthy
        .pump(Duration::from_millis(40))
        .expect("pump healthy");
    assert!(
        healthy.protocol_error_full().is_none(),
        "healthy client unaffected by teardown cleanup"
    );
    assert_eq!(
        sess.status().get("phase").map(String::as_str),
        Some("running")
    );
    healthy_object.destroy();
    healthy_manager.destroy();
    healthy.flush().expect("flush");
    sess.quit();
}

#[test]
fn alpha_modifier_bounds_per_connection_and_session() {
    let mut sess = start_session();
    let mut a = AClient::connect(&sess.socket_path).expect("connect client a");
    let manager_a = a.bind_alpha_manager().expect("bind manager a");
    let mut surfaces_a = Vec::new();
    let mut objects_a = Vec::new();
    surfaces_a.push(a.create_surface());
    objects_a.push(a.create_alpha(&manager_a, surfaces_a.last().unwrap()));
    for _ in 0..7 {
        let surface = a.create_surface();
        objects_a.push(a.create_alpha(&manager_a, &surface));
        surfaces_a.push(surface);
    }
    let ninth = a.create_surface();
    let _inert = a.create_alpha(&manager_a, &ninth);
    let _inert2 = a.create_alpha(&manager_a, &ninth);
    a.flush().expect("flush bounds a");
    a.pump(Duration::from_millis(40)).expect("pump a");
    assert!(
        a.protocol_error_full().is_none(),
        "over-limit creation is inert without a duplicate error"
    );
    objects_a[0].set_multiplier(0x8000_0000);
    surfaces_a[0].commit();
    a.flush().expect("flush existing");
    a.pump(Duration::from_millis(40)).expect("pump existing");
    assert!(
        a.protocol_error_full().is_none(),
        "existing object remains usable at the per-connection bound"
    );

    // Fill the session-wide cap with three more connections (4 * 8 = 32).
    let mut clients = Vec::new();
    let mut extras = Vec::new();
    for _ in 0..3 {
        let mut client = AClient::connect(&sess.socket_path).expect("connect filler");
        let manager = client.bind_alpha_manager().expect("bind filler manager");
        let mut surfaces = Vec::new();
        let mut objects = Vec::new();
        for _ in 0..8 {
            let surface = client.create_surface();
            objects.push(client.create_alpha(&manager, &surface));
            surfaces.push(surface);
        }
        client.flush().expect("flush filler");
        clients.push(client);
        extras.push((manager, surfaces, objects));
    }
    let mut e = AClient::connect(&sess.socket_path).expect("connect over-session");
    let manager_e = e.bind_alpha_manager().expect("bind manager e");
    let surface_e = e.create_surface();
    let _inert_e = e.create_alpha(&manager_e, &surface_e);
    let _inert_e2 = e.create_alpha(&manager_e, &surface_e);
    e.flush().expect("flush e");
    e.pump(Duration::from_millis(40)).expect("pump e");
    assert!(
        e.protocol_error_full().is_none(),
        "session-wide over-limit creation is inert"
    );
    objects_a[1].set_multiplier(0x2000_0000);
    surfaces_a[1].commit();
    a.flush().expect("flush existing at session cap");
    a.pump(Duration::from_millis(40))
        .expect("pump existing at session cap");
    assert!(
        a.protocol_error_full().is_none(),
        "existing object remains usable at the session-wide bound"
    );
    assert_eq!(
        sess.status().get("phase").map(String::as_str),
        Some("running")
    );
    for (manager, _, objects) in &mut extras {
        for object in objects.iter() {
            let _ = object;
        }
        let _ = manager;
    }
    drop(clients);
    sess.quit();
}

#[test]
fn alpha_modifier_layer_shell_blends_and_unmapped_stores_factor() {
    let mut sess = start_session();
    let mut a = AClient::connect(&sess.socket_path).expect("connect client");
    let manager = a.bind_alpha_manager().expect("bind manager");
    let (layer_surface, _layer_role) = a.create_layer(64, 32).expect("create layer");
    let label = a
        .map_solid(&layer_surface, COL_L, 0xFF, 64, 32)
        .expect("map layer solid");
    a.pump_until(T, "layer callback", |s| s.callbacks.contains(&label))
        .expect("layer frame");
    let opaque = expected_rect_scene(0, 0, 64, 32, COL_L, 1000);
    sess.wait_output_raw(1, &opaque, T, "opaque layer");

    let layer_object = a.create_alpha(&manager, &layer_surface);
    layer_object.set_multiplier(0x8000_0000);
    let _ = a.commit_empty(&layer_surface).expect("layer alpha commit");
    sess.wait_output_raw(
        1,
        &expected_rect_scene(0, 0, 64, 32, COL_L, 500),
        T,
        "layer mid blend",
    );
    assert!(a.protocol_error_full().is_none(), "layer alpha accepted");

    // Unmap the layer, then verify an unmapped surface stores a committed
    // factor for its later visible presentation.
    layer_surface.attach(None, 0, 0);
    layer_surface.commit();
    a.flush().expect("flush layer unmap");
    sess.wait_output_raw(1, &expected_empty_output(), T, "layer unmapped");
    let main = a.create_toplevel().expect("create toplevel");
    let object = a.create_alpha(&manager, &main.surface);
    object.set_multiplier(0x8000_0000);
    let _ = a
        .commit_empty(&main.surface)
        .expect("unmapped alpha commit");
    a.pump(Duration::from_millis(20)).expect("pump unmapped");
    assert!(a.protocol_error_full().is_none(), "unmapped alpha stored");
    let label = a
        .map_solid(&main.surface, COL_A, 0xFF, WIN_W, WIN_H)
        .expect("map toplevel solid");
    a.pump_until(T, "toplevel callback", |s| s.callbacks.contains(&label))
        .expect("toplevel frame");
    let expected = expected_rect_scene(0, 0, WIN_W, WIN_H, COL_A, 500);
    sess.wait_output_raw(1, &expected, T, "stored factor on map");
    object.destroy();
    layer_object.destroy();
    manager.destroy();
    a.flush().expect("flush");
    sess.quit();
}
