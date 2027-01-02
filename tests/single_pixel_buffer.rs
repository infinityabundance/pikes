//! Default-suite tests for bounded real `wp_single_pixel_buffer_manager_v1`
//! (v1, staging single-pixel-buffer) authority support.
//!
//! Scope: global advertisement at version 1; `create_u32_rgba_buffer` snapshots
//! a 1x1 solid pixel (4 authority-owned bytes) rather than materializing the
//! destination surface; viewport destination scaling through the existing
//! nearest-neighbour composer; opaque XRGB and premultiplied semi-transparent
//! ARGB blending over the background with pixel-exact predictions; manager
//! destroy no-op with existing buffers still usable and rebinding working;
//! toplevel without a viewport exposing the true 1x1 snapshot size and
//! replacing a retained mutable SHM snapshot without incremental patching.
//!
//! Honest scope notes: only the software-headless compositor path is exercised.
//! No accelerated renderer, DMA-BUF or physical presentation is claimed.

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
    wl_buffer, wl_compositor, wl_registry, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, QueueHandle};
use wayland_protocols::wp::single_pixel_buffer::v1::client::wp_single_pixel_buffer_manager_v1::WpSinglePixelBufferManagerV1;
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

const T: Duration = Duration::from_secs(10);
const SINGLE_MANAGER: &str = "wp_single_pixel_buffer_manager_v1";
const VIEWPORTER: &str = "wp_viewporter";

fn start_session() -> SessionProc {
    let sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    sess
}

fn pixel_at(pixels: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y as usize) * OUTPUT_WIDTH as usize + x as usize) * 4;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
}

fn expected_rect_scene(x: i32, y: i32, w: u32, h: u32, color: [u8; 4]) -> Vec<u8> {
    let mut out = expected_empty_output();
    for oy in y..y.saturating_add(h as i32) {
        if oy < 0 || oy >= OUTPUT_HEIGHT as i32 {
            continue;
        }
        for ox in x..x.saturating_add(w as i32) {
            if ox < 0 || ox >= OUTPUT_WIDTH as i32 {
                continue;
            }
            let i = ((oy as usize) * OUTPUT_WIDTH as usize + ox as usize) * 4;
            out[i..i + 4].copy_from_slice(&[color[0], color[1], color[2], 0xFF]);
        }
    }
    out
}

/// Renderer premultiplied ARGB blend over an opaque destination with layer
/// opacity 1000, matching `src/backend/software.rs` `blend_pixel`.
fn blend_over(src: u8, dst: u8, alpha: u8) -> u8 {
    let a_scaled = u64::from(alpha) * 1000;
    let dest_keep = 255_000 - a_scaled;
    let src_num = u64::from(src) * 1000 * 255;
    let dst_num = u64::from(dst) * dest_keep;
    ((src_num + dst_num + 127_500) / 255_000).min(255) as u8
}

fn blended_pixel(src: [u8; 4]) -> [u8; 4] {
    [
        blend_over(src[0], BACKGROUND[0], src[3]),
        blend_over(src[1], BACKGROUND[1], src[3]),
        blend_over(src[2], BACKGROUND[2], src[3]),
        0xFF,
    ]
}

#[derive(Default)]
struct SState {
    configured: bool,
    layer_configured: bool,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for SState {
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

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for SState {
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

impl Dispatch<xdg_surface::XdgSurface, ()> for SState {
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

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for SState {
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

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, ()> for SState {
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

delegate_noop!(SState: ignore wl_compositor::WlCompositor);
delegate_noop!(SState: ignore wl_surface::WlSurface);
delegate_noop!(SState: ignore wl_shm::WlShm);
delegate_noop!(SState: ignore wl_shm_pool::WlShmPool);
delegate_noop!(SState: ignore wl_buffer::WlBuffer);
delegate_noop!(SState: ignore WpViewporter);
delegate_noop!(SState: ignore WpViewport);
delegate_noop!(SState: ignore WpSinglePixelBufferManagerV1);
delegate_noop!(SState: ignore zwlr_layer_shell_v1::ZwlrLayerShellV1);

#[allow(dead_code)] // role objects keep the protocol objects alive
struct Toplevel {
    surface: wl_surface::WlSurface,
    xdg_surface: xdg_surface::XdgSurface,
    toplevel: xdg_toplevel::XdgToplevel,
}

#[allow(dead_code)] // the layer-surface role keeps the surface mapped
struct LayerSurface {
    surface: wl_surface::WlSurface,
    layer_surface: zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
}

struct SClient {
    conn: Connection,
    queue: EventQueue<SState>,
    state: SState,
    qh: QueueHandle<SState>,
    globals: GlobalList,
    compositor: wl_compositor::WlCompositor,
    wm_base: xdg_wm_base::XdgWmBase,
    layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1,
    pool: wl_shm_pool::WlShmPool,
    file: File,
}

impl SClient {
    fn connect(socket_path: &Path) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, queue) =
            registry_queue_init::<SState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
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
        let file = make_memfd("pikes-single-pixel-client-shm", size);
        let pool = shm.create_pool(file.as_fd(), size as i32, &qh, ());
        Ok(Self {
            conn,
            queue,
            state: SState::default(),
            qh,
            globals,
            compositor,
            wm_base,
            layer_shell,
            pool,
            file,
        })
    }

    fn advertised_global_version(&self, interface: &str) -> Option<u32> {
        self.globals.contents().with_list(|list| {
            list.iter()
                .find(|global| global.interface == interface)
                .map(|global| global.version)
        })
    }

    fn bind_single_pixel(&mut self) -> Result<WpSinglePixelBufferManagerV1, String> {
        let manager: WpSinglePixelBufferManagerV1 = self
            .globals
            .bind(&self.qh, 1..=1, ())
            .map_err(|e| format!("bind single pixel buffer: {e:?}"))?;
        self.flush()?;
        Ok(manager)
    }

    fn bind_viewporter(&mut self) -> Result<WpViewporter, String> {
        let manager: WpViewporter = self
            .globals
            .bind(&self.qh, 1..=1, ())
            .map_err(|e| format!("bind viewporter: {e:?}"))?;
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
        toplevel.set_title("pikes-single-pixel-fixture".to_string());
        toplevel.set_app_id("pikes.single_pixel.fixture".to_string());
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

    fn create_layer(&mut self, width: u32, height: u32) -> Result<LayerSurface, String> {
        let surface = self.create_surface();
        let layer_surface = self.layer_shell.get_layer_surface(
            &surface,
            None,
            zwlr_layer_shell_v1::Layer::Top,
            "pikes-single-pixel-layer".to_string(),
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
        Ok(LayerSurface {
            surface,
            layer_surface,
        })
    }

    fn create_viewport(
        &mut self,
        manager: &WpViewporter,
        surface: &wl_surface::WlSurface,
    ) -> WpViewport {
        let object = manager.get_viewport(surface, &self.qh, ());
        let _ = self.flush();
        object
    }

    fn create_single_pixel(
        &mut self,
        manager: &WpSinglePixelBufferManagerV1,
        r: u32,
        g: u32,
        b: u32,
        a: u32,
    ) -> wl_buffer::WlBuffer {
        manager.create_u32_rgba_buffer(r, g, b, a, &self.qh, ())
    }

    fn map_shm(
        &mut self,
        surface: &wl_surface::WlSurface,
        pixels: &[u8],
        width: u32,
        height: u32,
    ) -> Result<wl_buffer::WlBuffer, String> {
        self.file
            .write_all_at(pixels, 0)
            .map_err(|e| format!("write shm: {e}"))?;
        let buffer = self.pool.create_buffer(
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
        surface.commit();
        self.flush()?;
        Ok(buffer)
    }

    fn attach_commit(
        &mut self,
        surface: &wl_surface::WlSurface,
        buffer: &wl_buffer::WlBuffer,
        damage_w: u32,
        damage_h: u32,
    ) -> Result<(), String> {
        surface.attach(Some(buffer), 0, 0);
        surface.damage(0, 0, damage_w as i32, damage_h as i32);
        surface.commit();
        self.flush()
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

    fn pump_until<F: FnMut(&SState) -> bool>(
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
}

#[test]
fn single_pixel_buffer_scales_via_viewport_and_copies_only_one_pixel() {
    let mut sess = start_session();
    let mut c = SClient::connect(&sess.socket_path).expect("connect client");
    assert_eq!(
        c.advertised_global_version(SINGLE_MANAGER),
        Some(1),
        "single-pixel buffer manager must be advertised at version 1"
    );
    assert_eq!(
        c.advertised_global_version(VIEWPORTER),
        Some(1),
        "viewporter must be advertised at version 1"
    );

    let layer = c.create_layer(96, 64).expect("create layer");
    let surface = &layer.surface;
    let viewporter = c.bind_viewporter().expect("bind viewporter");
    let viewport = c.create_viewport(&viewporter, surface);
    viewport.set_destination(96, 64);
    let manager = c.bind_single_pixel().expect("bind single pixel manager");

    // Opaque values chosen so each 8-bit channel is exact: R=0x40 G=0x80
    // B=0xC0 A=0xFF; little-endian snapshot bytes are [B, G, R, A].
    let opaque = [0xC0, 0x80, 0x40, 0xFF];
    let buffer =
        c.create_single_pixel(&manager, 0x4040_4040, 0x8080_8080, 0xC0C0_C0C0, 0xFFFF_FFFF);
    let bytes_before = sess.val_u64("snapshot_bytes_copied");
    let copies_before = sess.val_u64("snapshot_full_copies");
    c.attach_commit(surface, &buffer, 96, 64)
        .expect("commit opaque single pixel");
    let expected_opaque = expected_rect_scene(0, 0, 96, 64, opaque);
    let (_, pixels) = sess.wait_output_raw(1, &expected_opaque, T, "opaque viewport output");
    assert_eq!(pixel_at(&pixels, 0, 0), opaque);
    assert_eq!(pixel_at(&pixels, 95, 63), opaque);
    assert_eq!(pixel_at(&pixels, 96, 0), BACKGROUND);
    assert_eq!(pixel_at(&pixels, 0, 64), BACKGROUND);
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - bytes_before,
        4,
        "single-pixel snapshot copies exactly four bytes"
    );
    assert_eq!(
        sess.val_u64("snapshot_full_copies") - copies_before,
        1,
        "one 1x1 snapshot, never a full-surface materialization"
    );
    assert!(
        c.protocol_error_full().is_none(),
        "opaque single-pixel commit accepted"
    );

    // Manager destroy is a valid no-op: existing buffer objects remain usable.
    manager.destroy();
    c.flush().expect("flush manager destroy");
    c.pump(Duration::from_millis(40))
        .expect("pump manager destroy");
    assert!(
        c.protocol_error_full().is_none(),
        "manager destroy raises no error"
    );

    // Rebinding a fresh manager and creating a premultiplied semi-transparent
    // buffer works: R=0x20 G=0x10 B=0x08 A=0x80.
    let manager2 = c.bind_single_pixel().expect("rebind manager");
    let semi_raw = [0x08, 0x10, 0x20, 0x80];
    let semi = c.create_single_pixel(
        &manager2,
        0x2020_2020,
        0x1010_1010,
        0x0808_0808,
        0x8080_8080,
    );
    let blended = blended_pixel(semi_raw);
    let bytes_before = sess.val_u64("snapshot_bytes_copied");
    let copies_before = sess.val_u64("snapshot_full_copies");
    c.attach_commit(surface, &semi, 96, 64)
        .expect("commit semi-transparent single pixel");
    let expected_blend = expected_rect_scene(0, 0, 96, 64, blended);
    let (_, pixels) = sess.wait_output_raw(1, &expected_blend, T, "blended viewport output");
    assert_eq!(pixel_at(&pixels, 10, 10), blended);
    assert_eq!(pixel_at(&pixels, 10, 10)[3], 0xFF, "output alpha is opaque");
    assert_eq!(pixel_at(&pixels, 96, 0), BACKGROUND);
    assert_eq!(sess.val_u64("snapshot_bytes_copied") - bytes_before, 4);
    assert_eq!(sess.val_u64("snapshot_full_copies") - copies_before, 1);
    assert!(
        c.protocol_error_full().is_none(),
        "semi-transparent single-pixel commit accepted"
    );

    // The buffer created before manager destroy still commits and renders.
    let bytes_before = sess.val_u64("snapshot_bytes_copied");
    let copies_before = sess.val_u64("snapshot_full_copies");
    c.attach_commit(surface, &buffer, 96, 64)
        .expect("recommit pre-destroy buffer");
    let (_, pixels) = sess.wait_output_raw(
        1,
        &expected_opaque,
        T,
        "pre-destroy buffer still usable after manager destroy",
    );
    assert_eq!(pixel_at(&pixels, 0, 0), opaque);
    assert_eq!(sess.val_u64("snapshot_bytes_copied") - bytes_before, 4);
    assert_eq!(sess.val_u64("snapshot_full_copies") - copies_before, 1);
    assert!(c.protocol_error_full().is_none());

    buffer.destroy();
    semi.destroy();
    viewport.destroy();
    manager2.destroy();
    viewporter.destroy();
    c.flush().expect("flush destroys");
    sess.quit();
}

#[test]
fn single_pixel_buffer_toplevel_without_viewport_is_one_pixel_and_replaces_shm_snapshot() {
    let mut sess = start_session();
    let mut c = SClient::connect(&sess.socket_path).expect("connect client");
    assert_eq!(c.advertised_global_version(SINGLE_MANAGER), Some(1));
    let main = c.create_toplevel().expect("create toplevel");
    let surface = &main.surface;
    let manager = c.bind_single_pixel().expect("bind single pixel manager");

    // Baseline SHM 40x30 solid snapshot (4800 copied bytes).
    let col_a = [0x11, 0x22, 0x33, 0xFF];
    let _shm_buffer = c
        .map_shm(surface, &solid_pixels(col_a, 40, 30), 40, 30)
        .expect("map shm baseline");
    let expected_a = expected_rect_scene(0, 0, 40, 30, col_a);
    sess.wait_output_raw(1, &expected_a, T, "shm baseline output");

    // Attaching a single-pixel buffer replaces the mutable SHM snapshot with a
    // fresh 1x1 4-byte snapshot: the incremental SHM patch path is skipped.
    let col_c = [0x10, 0x20, 0x30, 0xFF];
    let single =
        c.create_single_pixel(&manager, 0x3030_3030, 0x2020_2020, 0x1010_1010, 0xFFFF_FFFF);
    let bytes_before = sess.val_u64("snapshot_bytes_copied");
    let copies_before = sess.val_u64("snapshot_full_copies");
    c.attach_commit(surface, &single, 1, 1)
        .expect("commit single pixel without viewport");
    let mut expected_c = expected_empty_output();
    expected_c[0..4].copy_from_slice(&col_c);
    let (_, pixels) = sess.wait_output_raw(1, &expected_c, T, "1x1 toplevel output");
    assert_eq!(pixel_at(&pixels, 0, 0), col_c);
    assert_eq!(pixel_at(&pixels, 1, 0), BACKGROUND);
    assert_eq!(pixel_at(&pixels, 0, 1), BACKGROUND);
    assert_eq!(pixel_at(&pixels, 39, 29), BACKGROUND);
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - bytes_before,
        4,
        "fallback creates a fresh 4-byte snapshot, no incremental SHM copy"
    );
    assert_eq!(
        sess.val_u64("snapshot_full_copies") - copies_before,
        1,
        "single-pixel fallback is one full snapshot"
    );
    assert!(
        c.protocol_error_full().is_none(),
        "single-pixel toplevel commit accepted"
    );
    single.destroy();
    manager.destroy();
    c.flush().expect("flush destroys");
    sess.quit();
}
