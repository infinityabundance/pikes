//! Default-suite tests for bounded real `wp_viewporter` (v1) and
//! `wp_fractional_scale_manager_v1` (v1) authority support: global
//! advertisement/bind, manager destroy no-op and rebind, viewport source
//! cropping, destination-only scaling and combined crop/scale with
//! pixel-exact nearest-neighbour predictions, double-buffered commit, destroy
//! revert, deferred `bad_value`/`bad_size`/`out_of_buffer`/`no_surface` error
//! paths, duplicate `viewport_exists`, surface destroy and disconnect cleanup,
//! re-map survival, per-connection bounds, layer-shell placement,
//! fractional-scale `preferred_scale(120)` delivery/destroy/duplicate/cleanup
//! and preservation of unmodified attach/commit/frame-callback ordering.
//!
//! The exact composed mapping (documented in `docs/contracts.md` §146) is
//! nearest-neighbour with floor rounding:
//! `src_x + ((dest_x - layer_x) * src_width) / tile_width` (and the same for
//! rows), with the viewport destination clamped to the placed layer tile and
//! the viewport destination size used as the unmanaged surface size.

mod common;

use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::time::{Duration, Instant};

use common::{expected_empty_output, make_memfd, SessionProc};
use pikes::backend::software::BACKGROUND;
use pikes::core::{OUTPUT_HEIGHT, OUTPUT_WIDTH};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use wayland_client::globals::{registry_queue_init, GlobalList, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_registry, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, QueueHandle};
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::WpFractionalScaleV1;
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

const T: Duration = Duration::from_secs(10);
const VIEWPORTER: &str = "wp_viewporter";
const VIEWPORT: &str = "wp_viewport";
const FRACTIONAL_MANAGER: &str = "wp_fractional_scale_manager_v1";
const BUF_W: u32 = 80;
const BUF_H: u32 = 60;
const PREFERRED_SCALE: u32 = 120;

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

fn pixel_at(pixels: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y as usize) * OUTPUT_WIDTH as usize + x as usize) * 4;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
}

/// Unique deterministic XRGB8888 pattern: every pixel encodes its coordinates.
fn pattern_pixels(width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            out.extend_from_slice(&[x as u8, y as u8, (x as u8) ^ (y as u8), 0xFF]);
        }
    }
    out
}

fn pattern_pixel(pixels: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * width + x) * 4) as usize;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
}

/// Independent prediction of the composed output for an unmanaged toplevel
/// placed at (0, 0): the source rectangle `(sx, sy, sw, sh)` of the pattern is
/// mapped onto the `dest_w x dest_h` destination with floor nearest-neighbour
/// sampling `sx + (dx * sw) / dest_w`.
fn expected_scaled(
    pattern: &[u8],
    buf_w: u32,
    src: (u32, u32, u32, u32),
    dest: (u32, u32),
) -> Vec<u8> {
    let (sx, sy, sw, sh) = src;
    let (dest_w, dest_h) = dest;
    let mut out = expected_empty_output();
    for dy in 0..dest_h.min(OUTPUT_HEIGHT) {
        for dx in 0..dest_w.min(OUTPUT_WIDTH) {
            let px = sx + (dx * sw) / dest_w;
            let py = sy + (dy * sh) / dest_h;
            let color = pattern_pixel(pattern, buf_w, px, py);
            let i = ((dy as usize) * OUTPUT_WIDTH as usize + dx as usize) * 4;
            out[i..i + 4].copy_from_slice(&color);
        }
    }
    out
}

#[derive(Default)]
struct VState {
    configured: bool,
    configure_count: u64,
    callbacks: Vec<u64>,
    layer_configured: bool,
    layer_configure_count: u64,
    /// `(label, scale)` pairs received from `wp_fractional_scale_v1`.
    preferred_scales: Vec<(u64, u32)>,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for VState {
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

impl Dispatch<wl_callback::WlCallback, u64> for VState {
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

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for VState {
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

impl Dispatch<xdg_surface::XdgSurface, ()> for VState {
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
            state.configure_count += 1;
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for VState {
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

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, ()> for VState {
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
            state.layer_configure_count += 1;
        }
    }
}

impl Dispatch<WpFractionalScaleV1, u64> for VState {
    fn event(
        state: &mut Self,
        _proxy: &WpFractionalScaleV1,
        event: wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::Event,
        label: &u64,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::Event::PreferredScale { scale } =
            event
        {
            state.preferred_scales.push((*label, scale));
        }
    }
}

delegate_noop!(VState: ignore wl_compositor::WlCompositor);
delegate_noop!(VState: ignore wl_surface::WlSurface);
delegate_noop!(VState: ignore wl_shm::WlShm);
delegate_noop!(VState: ignore wl_shm_pool::WlShmPool);
delegate_noop!(VState: ignore wl_buffer::WlBuffer);
delegate_noop!(VState: ignore WpViewporter);
delegate_noop!(VState: ignore WpViewport);
delegate_noop!(VState: ignore WpFractionalScaleManagerV1);
delegate_noop!(VState: ignore zwlr_layer_shell_v1::ZwlrLayerShellV1);

#[allow(dead_code)] // xdg_surface/toplevel keep the protocol objects alive
struct Toplevel {
    surface: wl_surface::WlSurface,
    xdg_surface: xdg_surface::XdgSurface,
    toplevel: xdg_toplevel::XdgToplevel,
}

struct VClient {
    conn: Connection,
    queue: EventQueue<VState>,
    state: VState,
    qh: QueueHandle<VState>,
    globals: GlobalList,
    compositor: wl_compositor::WlCompositor,
    wm_base: xdg_wm_base::XdgWmBase,
    layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1,
    pool: wl_shm_pool::WlShmPool,
    file: File,
    buffers: Vec<wl_buffer::WlBuffer>,
    next_frame: u64,
    next_scale: u64,
}

impl VClient {
    fn connect(socket_path: &Path) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, queue) =
            registry_queue_init::<VState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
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
        let file = make_memfd("pikes-viewporter-client-shm", size);
        let pool = shm.create_pool(file.as_fd(), size as i32, &qh, ());
        Ok(Self {
            conn,
            queue,
            state: VState::default(),
            qh,
            globals,
            compositor,
            wm_base,
            layer_shell,
            pool,
            file,
            buffers: Vec::new(),
            next_frame: 0,
            next_scale: 100,
        })
    }

    fn advertised_global_version(&self, interface: &str) -> Option<u32> {
        self.globals.contents().with_list(|list| {
            list.iter()
                .find(|global| global.interface == interface)
                .map(|global| global.version)
        })
    }

    fn bind_viewporter(&mut self) -> Result<WpViewporter, String> {
        let manager: WpViewporter = self
            .globals
            .bind(&self.qh, 1..=1, ())
            .map_err(|e| format!("bind viewporter: {e:?}"))?;
        self.flush()?;
        Ok(manager)
    }

    fn bind_fractional(&mut self) -> Result<WpFractionalScaleManagerV1, String> {
        let manager: WpFractionalScaleManagerV1 = self
            .globals
            .bind(&self.qh, 1..=1, ())
            .map_err(|e| format!("bind fractional scale: {e:?}"))?;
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
        toplevel.set_title("pikes-viewporter-fixture".to_string());
        toplevel.set_app_id("pikes.viewporter.fixture".to_string());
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
            "pikes-viewporter-layer".to_string(),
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

    fn create_viewport(
        &mut self,
        manager: &WpViewporter,
        surface: &wl_surface::WlSurface,
    ) -> WpViewport {
        let object = manager.get_viewport(surface, &self.qh, ());
        let _ = self.flush();
        object
    }

    fn create_fractional(
        &mut self,
        manager: &WpFractionalScaleManagerV1,
        surface: &wl_surface::WlSurface,
    ) -> (WpFractionalScaleV1, u64) {
        let label = self.next_scale;
        self.next_scale += 1;
        let object = manager.get_fractional_scale(surface, &self.qh, label);
        let _ = self.flush();
        (object, label)
    }

    fn map_pattern(
        &mut self,
        surface: &wl_surface::WlSurface,
        pixels: &[u8],
        width: u32,
        height: u32,
    ) -> Result<u64, String> {
        self.file
            .write_all_at(pixels, 0)
            .map_err(|e| format!("write pattern: {e}"))?;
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

    fn attach_only(
        &mut self,
        surface: &wl_surface::WlSurface,
        pixels: &[u8],
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        self.file
            .write_all_at(pixels, 0)
            .map_err(|e| format!("write pattern: {e}"))?;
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
        surface.attach(Some(&buffer), 0, 0);
        surface.damage(0, 0, width as i32, height as i32);
        self.flush()
    }

    fn unmap(&mut self, surface: &wl_surface::WlSurface) -> Result<(), String> {
        surface.attach(None, 0, 0);
        surface.commit();
        self.flush()
    }

    /// Complete the authority's post-unmap configure cycle for an ordinary
    /// xdg toplevel before a re-map buffer commit is accepted.
    fn remap_configure(&mut self, surface: &wl_surface::WlSurface) -> Result<(), String> {
        let before = self.state.configure_count;
        surface.commit();
        self.flush()?;
        self.pump_until(T, "remap configure", |s| s.configure_count > before)
    }

    /// Complete the authority's post-unmap layer-surface configure cycle:
    /// the layer state resets on null-buffer unmap, so the client re-states
    /// anchors/size and waits for the fresh configure before re-mapping.
    fn remap_layer_configure(
        &mut self,
        surface: &wl_surface::WlSurface,
        layer_surface: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        layer_surface
            .set_anchor(zwlr_layer_surface_v1::Anchor::Top | zwlr_layer_surface_v1::Anchor::Left);
        layer_surface.set_size(width, height);
        layer_surface.set_exclusive_zone(0);
        layer_surface
            .set_keyboard_interactivity(zwlr_layer_surface_v1::KeyboardInteractivity::None);
        let before = self.state.layer_configure_count;
        surface.commit();
        self.flush()?;
        self.pump_until(T, "layer remap configure", |s| {
            s.layer_configure_count > before
        })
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

    fn pump_until<F: FnMut(&VState) -> bool>(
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

fn assert_protocol_error(
    client: &mut VClient,
    expected_code: u32,
    expected_interface: &str,
    what: &str,
) -> (u32, String, String) {
    let (code, interface, message) = client
        .wait_protocol_error(T)
        .unwrap_or_else(|| panic!("{what}: expected protocol error"));
    assert_eq!(
        code, expected_code,
        "{what}: error code ({message}) on {interface}"
    );
    assert_eq!(interface, expected_interface, "{what}: error interface");
    assert!(!message.is_empty(), "{what}: error must carry a message");
    (code, interface, message)
}

#[test]
fn viewporter_global_v1_manager_destroy_noop_and_rebind() {
    let mut sess = start_session();
    let mut c = VClient::connect(&sess.socket_path).expect("connect client");
    assert_eq!(c.advertised_global_version(VIEWPORTER), Some(1));
    assert_eq!(c.advertised_global_version(FRACTIONAL_MANAGER), Some(1));
    let manager = c.bind_viewporter().expect("bind viewporter");
    let surface = c.create_surface();
    let viewport = c.create_viewport(&manager, &surface);
    viewport.set_destination(40, 30);
    surface.commit();
    c.flush().expect("flush");
    c.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        c.protocol_error_full().is_none(),
        "viewport set/commit accepted"
    );

    // Manager destroy is a no-op for existing viewports.
    manager.destroy();
    c.flush().expect("flush manager destroy");
    c.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        c.protocol_error_full().is_none(),
        "manager destroy no error"
    );
    viewport.set_destination(20, 10);
    surface.commit();
    c.flush().expect("flush after manager destroy");
    c.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        c.protocol_error_full().is_none(),
        "existing viewport survives manager destroy"
    );

    // Rebinding the manager and creating a fresh viewport works.
    let manager2 = c.bind_viewporter().expect("rebind viewporter");
    let surface2 = c.create_surface();
    let viewport2 = c.create_viewport(&manager2, &surface2);
    viewport2.set_destination(8, 8);
    surface2.commit();
    c.flush().expect("flush rebound");
    c.pump(Duration::from_millis(40)).expect("pump");
    assert!(c.protocol_error_full().is_none(), "rebound manager works");
    viewport.destroy();
    viewport2.destroy();
    manager2.destroy();
    c.flush().expect("flush destroys");
    sess.quit();
}

#[test]
fn viewporter_source_only_crop_is_pixel_exact() {
    let mut sess = start_session();
    let mut c = VClient::connect(&sess.socket_path).expect("connect client");
    let main = c.create_toplevel().expect("create toplevel");
    let pattern = pattern_pixels(BUF_W, BUF_H);
    let manager = c.bind_viewporter().expect("bind viewporter");
    let viewport = c.create_viewport(&manager, &main.surface);
    // Crop (8, 6, 40, 30) with no destination: surface size becomes 40x30.
    viewport.set_source(8.0, 6.0, 40.0, 30.0);
    let label = c
        .map_pattern(&main.surface, &pattern, BUF_W, BUF_H)
        .expect("map pattern");
    c.pump_until(T, "crop map callback", |s| s.callbacks.contains(&label))
        .expect("map frame");
    assert!(c.protocol_error_full().is_none(), "crop commit accepted");
    let expected = expected_scaled(&pattern, BUF_W, (8, 6, 40, 30), (40, 30));
    let (_, pixels) = sess.wait_output_raw(1, &expected, T, "source crop output");
    assert_eq!(
        pixel_at(&pixels, 0, 0),
        pattern_pixel(&pattern, BUF_W, 8, 6)
    );
    assert_eq!(
        pixel_at(&pixels, 39, 29),
        pattern_pixel(&pattern, BUF_W, 47, 35)
    );
    // Outside the 40x30 surface rectangle stays background.
    assert_eq!(pixel_at(&pixels, 40, 0), BACKGROUND);
    assert_eq!(pixel_at(&pixels, 0, 30), BACKGROUND);
    viewport.destroy();
    manager.destroy();
    c.flush().expect("flush");
    sess.quit();
}

#[test]
fn viewporter_destination_only_downscale_and_scale_up_are_pixel_exact() {
    let mut sess = start_session();
    let mut c = VClient::connect(&sess.socket_path).expect("connect client");
    let main = c.create_toplevel().expect("create toplevel");
    let pattern = pattern_pixels(BUF_W, BUF_H);
    let manager = c.bind_viewporter().expect("bind viewporter");
    let viewport = c.create_viewport(&manager, &main.surface);
    viewport.set_destination(40, 30);
    let label = c
        .map_pattern(&main.surface, &pattern, BUF_W, BUF_H)
        .expect("map pattern");
    c.pump_until(T, "downscale map callback", |s| {
        s.callbacks.contains(&label)
    })
    .expect("map frame");
    assert!(c.protocol_error_full().is_none(), "downscale accepted");
    // 2x downscale: dest (dx, dy) samples buffer (2*dx, 2*dy).
    let expected = expected_scaled(&pattern, BUF_W, (0, 0, BUF_W, BUF_H), (40, 30));
    let (_, pixels) = sess.wait_output_raw(1, &expected, T, "downscale output");
    assert_eq!(
        pixel_at(&pixels, 0, 0),
        pattern_pixel(&pattern, BUF_W, 0, 0)
    );
    assert_eq!(
        pixel_at(&pixels, 39, 29),
        pattern_pixel(&pattern, BUF_W, 78, 58)
    );
    assert_eq!(pixel_at(&pixels, 40, 0), BACKGROUND);

    // State-only commit with a larger destination scales the retained
    // snapshot up (nearest neighbour, floor sampling).
    viewport.set_destination(160, 120);
    let frame = c
        .commit_empty(&main.surface)
        .expect("state-only scale commit")
        .expect("frame label");
    c.pump_until(T, "upscale state callback", |s| {
        s.callbacks.contains(&frame)
    })
    .expect("state-only callback");
    assert!(c.protocol_error_full().is_none(), "upscale accepted");
    let expected_up = expected_scaled(&pattern, BUF_W, (0, 0, BUF_W, BUF_H), (160, 120));
    let (_, pixels) = sess.wait_output_raw(1, &expected_up, T, "upscale output");
    assert_eq!(
        pixel_at(&pixels, 1, 1),
        pattern_pixel(&pattern, BUF_W, 0, 0),
        "dest (1,1) -> floor(1*80/160)=0"
    );
    assert_eq!(
        pixel_at(&pixels, 2, 2),
        pattern_pixel(&pattern, BUF_W, 1, 1),
        "dest (2,2) -> floor(2*80/160)=1"
    );
    assert_eq!(
        pixel_at(&pixels, 159, 119),
        pattern_pixel(&pattern, BUF_W, 79, 59)
    );
    viewport.destroy();
    manager.destroy();
    c.flush().expect("flush");
    sess.quit();
}

#[test]
fn viewporter_combined_crop_and_scale_is_pixel_exact() {
    let mut sess = start_session();
    let mut c = VClient::connect(&sess.socket_path).expect("connect client");
    let main = c.create_toplevel().expect("create toplevel");
    let pattern = pattern_pixels(BUF_W, BUF_H);
    let manager = c.bind_viewporter().expect("bind viewporter");
    let viewport = c.create_viewport(&manager, &main.surface);
    // Crop (4, 2, 40, 30) then scale into 20x30 (2x horizontal downscale).
    viewport.set_source(4.0, 2.0, 40.0, 30.0);
    viewport.set_destination(20, 30);
    let label = c
        .map_pattern(&main.surface, &pattern, BUF_W, BUF_H)
        .expect("map pattern");
    c.pump_until(T, "crop+scale callback", |s| s.callbacks.contains(&label))
        .expect("map frame");
    assert!(c.protocol_error_full().is_none(), "crop+scale accepted");
    let expected = expected_scaled(&pattern, BUF_W, (4, 2, 40, 30), (20, 30));
    let (_, pixels) = sess.wait_output_raw(1, &expected, T, "crop+scale output");
    assert_eq!(
        pixel_at(&pixels, 0, 0),
        pattern_pixel(&pattern, BUF_W, 4, 2)
    );
    assert_eq!(
        pixel_at(&pixels, 1, 0),
        pattern_pixel(&pattern, BUF_W, 6, 2)
    );
    assert_eq!(
        pixel_at(&pixels, 19, 29),
        pattern_pixel(&pattern, BUF_W, 4 + (19 * 40) / 20, 2 + 29)
    );

    // Fractional source rectangles are floored to whole buffer pixels when a
    // destination size is declared: 4.5 -> 4, 40.5 -> 40.
    viewport.set_source(4.5, 2.0, 40.5, 30.0);
    let frame = c
        .commit_empty(&main.surface)
        .expect("fractional source commit")
        .expect("frame label");
    c.pump_until(T, "fractional callback", |s| s.callbacks.contains(&frame))
        .expect("fractional frame");
    assert!(
        c.protocol_error_full().is_none(),
        "fractional source with destination accepted"
    );
    let expected_floor = expected_scaled(&pattern, BUF_W, (4, 2, 40, 30), (20, 30));
    sess.wait_output_raw(1, &expected_floor, T, "quantised source output");
    viewport.destroy();
    manager.destroy();
    c.flush().expect("flush");
    sess.quit();
}

#[test]
fn viewporter_double_buffered_destroy_revert_and_recreation() {
    let mut sess = start_session();
    let mut c = VClient::connect(&sess.socket_path).expect("connect client");
    let main = c.create_toplevel().expect("create toplevel");
    let pattern = pattern_pixels(BUF_W, BUF_H);
    let unscaled = expected_scaled(&pattern, BUF_W, (0, 0, BUF_W, BUF_H), (BUF_W, BUF_H));
    let cropped = expected_scaled(&pattern, BUF_W, (8, 6, 40, 30), (40, 30));
    let scaled = expected_scaled(&pattern, BUF_W, (8, 6, 40, 30), (20, 15));
    let manager = c.bind_viewporter().expect("bind viewporter");
    let viewport = c.create_viewport(&manager, &main.surface);
    viewport.set_source(8.0, 6.0, 40.0, 30.0);
    let label = c
        .map_pattern(&main.surface, &pattern, BUF_W, BUF_H)
        .expect("map pattern");
    c.pump_until(T, "crop callback", |s| s.callbacks.contains(&label))
        .expect("crop frame");
    sess.wait_output_raw(1, &cropped, T, "cropped baseline");

    // Pending destination is not visible until the surface commit.
    viewport.set_destination(20, 15);
    c.flush().expect("flush pending destination");
    c.pump(Duration::from_millis(40)).expect("pump pending");
    let (_, pixels) = sess.read_output().expect("output");
    assert_eq!(
        pixels, cropped,
        "pending destination must not apply before commit"
    );
    let frame = c
        .commit_empty(&main.surface)
        .expect("destination commit")
        .expect("frame label");
    c.pump_until(T, "destination callback", |s| s.callbacks.contains(&frame))
        .expect("destination frame");
    sess.wait_output_raw(1, &scaled, T, "double-buffered destination");

    // Destroy is a double-buffered reset applied on the next commit.
    viewport.destroy();
    c.flush().expect("flush viewport destroy");
    c.pump(Duration::from_millis(40)).expect("pump destroy");
    assert!(c.protocol_error_full().is_none(), "destroy accepted");
    let (_, pixels) = sess.read_output().expect("output");
    assert_eq!(
        pixels, scaled,
        "destroy reset must stay pending until the surface commit"
    );
    let _ = c.commit_empty(&main.surface).expect("revert commit");
    sess.wait_output_raw(1, &unscaled, T, "destroy reverts to unscaled");
    assert!(c.protocol_error_full().is_none(), "revert commit accepted");

    // Recreation after destroy works and scales again.
    let viewport2 = c.create_viewport(&manager, &main.surface);
    viewport2.set_source(8.0, 6.0, 40.0, 30.0);
    viewport2.set_destination(20, 15);
    let _ = c.commit_empty(&main.surface).expect("recreated commit");
    sess.wait_output_raw(1, &scaled, T, "recreated viewport scales");
    assert!(c.protocol_error_full().is_none(), "recreation accepted");
    viewport2.destroy();
    manager.destroy();
    c.flush().expect("flush");
    sess.quit();
}

#[test]
fn viewporter_bad_value_requests_raise_immediate_errors() {
    let mut sess = start_session();
    let baseline = active_connections(&sess);
    let cases: Vec<(&str, Box<dyn Fn(&WpViewport)>)> = vec![
        (
            "negative source origin",
            Box::new(|v: &WpViewport| v.set_source(-0.5, 0.0, 4.0, 4.0)),
        ),
        (
            "zero source width",
            Box::new(|v: &WpViewport| v.set_source(0.0, 0.0, 0.0, 4.0)),
        ),
        (
            "negative source height",
            Box::new(|v: &WpViewport| v.set_source(0.0, 0.0, 4.0, -1.0)),
        ),
        (
            "over-limit source width",
            Box::new(|v: &WpViewport| v.set_source(0.0, 0.0, 9000.0, 4.0)),
        ),
        (
            "zero destination width",
            Box::new(|v: &WpViewport| v.set_destination(0, 4)),
        ),
        (
            "negative destination height",
            Box::new(|v: &WpViewport| v.set_destination(4, -3)),
        ),
        (
            "over-limit destination",
            Box::new(|v: &WpViewport| v.set_destination(9000, 4)),
        ),
    ];
    for (what, request) in &cases {
        let mut c = VClient::connect(&sess.socket_path).expect("connect client");
        let manager = c.bind_viewporter().expect("bind viewporter");
        let surface = c.create_surface();
        let viewport = c.create_viewport(&manager, &surface);
        request(&viewport);
        c.flush().expect("flush bad request");
        assert_protocol_error(&mut c, 0, VIEWPORT, what);
        drop(c);
        wait_active_connections_below(&sess, baseline + 1, what);
    }
    assert_eq!(
        sess.status().get("phase").map(String::as_str),
        Some("running")
    );
    sess.quit();
}

#[test]
fn viewporter_commit_bad_size_and_out_of_buffer_errors() {
    let mut sess = start_session();
    let baseline = active_connections(&sess);

    // Non-integral source width without a destination size: bad_size (1).
    let mut c = VClient::connect(&sess.socket_path).expect("connect bad_size client");
    let manager = c.bind_viewporter().expect("bind viewporter");
    let surface = c.create_surface();
    let viewport = c.create_viewport(&manager, &surface);
    viewport.set_source(0.0, 0.0, 4.5, 4.0);
    surface.commit();
    c.flush().expect("flush bad_size commit");
    assert_protocol_error(
        &mut c,
        1,
        VIEWPORT,
        "non-integral source without destination",
    );
    drop(c);
    wait_active_connections_below(&sess, baseline + 1, "bad_size client cleanup");

    // Source rectangle extending outside the committed buffer: out_of_buffer (2).
    let mut c = VClient::connect(&sess.socket_path).expect("connect out_of_buffer client");
    let manager = c.bind_viewporter().expect("bind viewporter");
    let surface = c.create_surface();
    let viewport = c.create_viewport(&manager, &surface);
    viewport.set_source(10.0, 0.0, 40.0, 30.0);
    let pattern = pattern_pixels(40, 30);
    c.attach_only(&surface, &pattern, 40, 30)
        .expect("attach buffer");
    surface.commit();
    c.flush().expect("flush out_of_buffer commit");
    assert_protocol_error(&mut c, 2, VIEWPORT, "source outside buffer");
    drop(c);
    wait_active_connections_below(&sess, baseline + 1, "out_of_buffer client cleanup");
    assert_eq!(
        sess.status().get("phase").map(String::as_str),
        Some("running")
    );
    sess.quit();
}

#[test]
fn viewporter_duplicate_get_viewport_raises_viewport_exists() {
    let mut sess = start_session();
    let mut a = VClient::connect(&sess.socket_path).expect("connect a");
    let mut b = VClient::connect(&sess.socket_path).expect("connect b");
    let manager_a = a.bind_viewporter().expect("bind a");
    let surface_a = a.create_surface();
    let viewport_a = a.create_viewport(&manager_a, &surface_a);
    viewport_a.set_destination(16, 12);
    surface_a.commit();
    a.flush().expect("flush a");

    // Duplicate creation on another connection raises viewport_exists (0) on
    // the manager resource.
    let manager_b = b.bind_viewporter().expect("bind b");
    let surface_b = b.create_surface();
    let _first = b.create_viewport(&manager_b, &surface_b);
    b.pump(Duration::from_millis(40)).expect("pump b first");
    assert!(b.protocol_error_full().is_none(), "first viewport accepted");
    let _duplicate = manager_b.get_viewport(&surface_b, &b.qh, ());
    b.flush().expect("flush duplicate");
    assert_protocol_error(&mut b, 0, VIEWPORTER, "duplicate get_viewport");
    drop(b);
    wait_active_connections_below(&sess, active_connections(&sess) + 1, "duplicate client");

    // Unrelated client a stays healthy.
    viewport_a.set_destination(8, 8);
    surface_a.commit();
    a.flush().expect("flush a after duplicate");
    a.pump(Duration::from_millis(40)).expect("pump a");
    assert!(a.protocol_error_full().is_none(), "client a unaffected");

    // Destroying allows a new viewport on the same surface.
    viewport_a.destroy();
    a.flush().expect("flush destroy a");
    let viewport_a2 = a.create_viewport(&manager_a, &surface_a);
    viewport_a2.set_destination(4, 4);
    surface_a.commit();
    a.flush().expect("flush a2");
    a.pump(Duration::from_millis(40)).expect("pump a2");
    assert!(a.protocol_error_full().is_none(), "recreation accepted");
    assert_eq!(
        sess.status().get("phase").map(String::as_str),
        Some("running")
    );
    viewport_a2.destroy();
    manager_a.destroy();
    a.flush().expect("flush");
    sess.quit();
}

#[test]
fn viewporter_surface_destroy_no_surface_and_disconnect_cleanup() {
    let mut sess = start_session();
    let mut healthy = VClient::connect(&sess.socket_path).expect("connect healthy");
    let healthy_surface = healthy.create_surface();
    let healthy_manager = healthy.bind_viewporter().expect("bind healthy");
    let healthy_viewport = healthy.create_viewport(&healthy_manager, &healthy_surface);
    healthy_viewport.set_destination(16, 12);
    healthy_surface.commit();
    healthy.flush().expect("flush healthy");

    // A request after the associated wl_surface is destroyed raises
    // no_surface (3) on the wp_viewport resource.
    let baseline = active_connections(&sess);
    let mut dead = VClient::connect(&sess.socket_path).expect("connect dead");
    let manager = dead.bind_viewporter().expect("bind dead manager");
    let surface = dead.create_surface();
    let viewport = dead.create_viewport(&manager, &surface);
    viewport.set_destination(8, 6);
    surface.commit();
    dead.flush().expect("flush dead setup");
    dead.pump(Duration::from_millis(40)).expect("pump setup");
    assert!(dead.protocol_error_full().is_none(), "setup accepted");
    surface.destroy();
    dead.flush().expect("flush surface destroy");
    dead.pump(Duration::from_millis(40)).expect("pump destroy");
    viewport.set_destination(4, 4);
    dead.flush().expect("flush dead request");
    assert_protocol_error(
        &mut dead,
        3,
        VIEWPORT,
        "set_destination after surface death",
    );
    drop(dead);
    wait_active_connections_below(&sess, baseline + 1, "dead client cleanup");

    // Disconnect cleanup drops records silently; healthy client unaffected.
    let baseline = active_connections(&sess);
    let mut gone = VClient::connect(&sess.socket_path).expect("connect gone");
    let gone_manager = gone.bind_viewporter().expect("bind gone manager");
    let gone_surface = gone.create_surface();
    let _gone_viewport = gone.create_viewport(&gone_manager, &gone_surface);
    let with_gone = active_connections(&sess);
    assert!(with_gone >= baseline + 1);
    drop(gone);
    wait_active_connections_below(&sess, with_gone, "gone disconnect cleanup");
    healthy_viewport.set_destination(8, 6);
    healthy_surface.commit();
    healthy.flush().expect("flush healthy after teardown");
    healthy
        .pump(Duration::from_millis(40))
        .expect("pump healthy");
    assert!(
        healthy.protocol_error_full().is_none(),
        "healthy client unaffected by teardown"
    );
    healthy_viewport.destroy();
    healthy_manager.destroy();
    healthy.flush().expect("flush");
    sess.quit();
}

#[test]
fn viewporter_state_survives_unmap_and_remap() {
    let mut sess = start_session();
    let mut c = VClient::connect(&sess.socket_path).expect("connect client");
    let main = c.create_toplevel().expect("create toplevel");
    let pattern = pattern_pixels(BUF_W, BUF_H);
    let scaled = expected_scaled(&pattern, BUF_W, (0, 0, BUF_W, BUF_H), (40, 30));
    let manager = c.bind_viewporter().expect("bind viewporter");
    let viewport = c.create_viewport(&manager, &main.surface);
    viewport.set_destination(40, 30);
    let label = c
        .map_pattern(&main.surface, &pattern, BUF_W, BUF_H)
        .expect("map pattern");
    c.pump_until(T, "map callback", |s| s.callbacks.contains(&label))
        .expect("map frame");
    sess.wait_output_raw(1, &scaled, T, "scaled before unmap");

    // NULL buffer commit unmaps without clearing viewport state.
    c.unmap(&main.surface).expect("unmap commit");
    c.pump(Duration::from_millis(40)).expect("pump unmap");
    sess.wait_output_raw(1, &expected_empty_output(), T, "unmapped output");
    assert!(c.protocol_error_full().is_none(), "unmap accepted");
    // Pikes requires a fresh xdg configure cycle after unmap before re-map.
    c.remap_configure(&main.surface)
        .expect("toplevel remap configure");
    assert!(
        c.protocol_error_full().is_none(),
        "remap configure accepted"
    );

    let label = c
        .map_pattern(&main.surface, &pattern, BUF_W, BUF_H)
        .expect("remap pattern");
    c.pump_until(T, "remap callback", |s| s.callbacks.contains(&label))
        .expect("remap frame");
    assert!(c.protocol_error_full().is_none(), "remap accepted");
    sess.wait_output_raw(1, &scaled, T, "viewport state survives remap");
    viewport.destroy();
    manager.destroy();
    c.flush().expect("flush");
    sess.quit();
}

#[test]
fn viewporter_layer_shell_destination_scales_to_layer_origin() {
    let mut sess = start_session();
    let mut c = VClient::connect(&sess.socket_path).expect("connect client");
    let pattern = pattern_pixels(BUF_W, BUF_H);
    let (surface, _layer_surface) = c.create_layer(80, 60).expect("create layer");
    let manager = c.bind_viewporter().expect("bind viewporter");
    let viewport = c.create_viewport(&manager, &surface);
    viewport.set_destination(40, 30);
    let label = c
        .map_pattern(&surface, &pattern, BUF_W, BUF_H)
        .expect("map pattern");
    c.pump_until(T, "layer map callback", |s| s.callbacks.contains(&label))
        .expect("layer map frame");
    assert!(c.protocol_error_full().is_none(), "layer commit accepted");
    let expected = expected_scaled(&pattern, BUF_W, (0, 0, BUF_W, BUF_H), (40, 30));
    let (_, pixels) = sess.wait_output_raw(1, &expected, T, "layer scaled output");
    assert_eq!(
        pixel_at(&pixels, 39, 29),
        pattern_pixel(&pattern, BUF_W, 78, 58)
    );
    assert_eq!(pixel_at(&pixels, 40, 30), BACKGROUND);
    viewport.destroy();
    manager.destroy();
    c.flush().expect("flush");
    sess.quit();
}

#[test]
fn viewporter_bounds_per_connection_leave_extra_objects_inert() {
    let mut sess = start_session();
    let mut c = VClient::connect(&sess.socket_path).expect("connect client");
    let manager = c.bind_viewporter().expect("bind viewporter");
    let mut surfaces = Vec::new();
    let mut viewports = Vec::new();
    for _ in 0..8 {
        let surface = c.create_surface();
        viewports.push(c.create_viewport(&manager, &surface));
        surfaces.push(surface);
    }
    c.flush().expect("flush bounds");
    c.pump(Duration::from_millis(40)).expect("pump bounds");
    assert!(c.protocol_error_full().is_none(), "eight records accepted");

    // Ninth surface creation is inert without a protocol error; its requests
    // have no effect and no state is accumulated.
    let extra = c.create_surface();
    let inert = c.create_viewport(&manager, &extra);
    inert.set_destination(8, 8);
    inert.set_source(0.0, 0.0, 4.0, 4.0);
    extra.commit();
    c.flush().expect("flush inert");
    c.pump(Duration::from_millis(40)).expect("pump inert");
    assert!(
        c.protocol_error_full().is_none(),
        "over-limit creation is inert without a duplicate error"
    );
    for viewport in &viewports {
        viewport.destroy();
    }
    manager.destroy();
    c.flush().expect("flush destroys");
    sess.quit();
}

#[test]
fn fractional_scale_preferred_scale_120_destroy_recreate_and_duplicate() {
    let mut sess = start_session();
    let mut a = VClient::connect(&sess.socket_path).expect("connect a");
    assert_eq!(a.advertised_global_version(FRACTIONAL_MANAGER), Some(1));
    let main = a.create_toplevel().expect("create toplevel");
    let manager = a.bind_fractional().expect("bind fractional");
    let (_object, label) = a.create_fractional(&manager, &main.surface);
    a.pump_until(T, "preferred_scale", |s| {
        s.preferred_scales.contains(&(label, PREFERRED_SCALE))
    })
    .expect("preferred_scale(120) on create");
    assert_eq!(a.state.preferred_scales, vec![(label, 120)]);
    assert!(
        a.protocol_error_full().is_none(),
        "fractional scale accepted"
    );

    // Duplicate creation raises fractional_scale_exists (0) on the manager.
    let duplicate = manager.get_fractional_scale(&main.surface, &a.qh, 500);
    let _ = duplicate;
    a.flush().expect("flush duplicate");
    assert_protocol_error(
        &mut a,
        0,
        FRACTIONAL_MANAGER,
        "duplicate get_fractional_scale",
    );
    drop(a);
    wait_active_connections_below(&sess, active_connections(&sess) + 1, "duplicate client");

    // Destroy then recreate receives preferred_scale(120) again; manager
    // destroy is a no-op.
    let mut b = VClient::connect(&sess.socket_path).expect("connect b");
    let manager_b = b.bind_fractional().expect("bind b");
    let surface_b = b.create_surface();
    let (object_b, label_b) = b.create_fractional(&manager_b, &surface_b);
    b.pump_until(T, "preferred_scale b", |s| {
        s.preferred_scales.contains(&(label_b, PREFERRED_SCALE))
    })
    .expect("preferred_scale b");
    object_b.destroy();
    b.flush().expect("flush destroy b");
    b.pump(Duration::from_millis(40)).expect("pump destroy");
    let (_object_b2, label_b2) = b.create_fractional(&manager_b, &surface_b);
    b.pump_until(T, "preferred_scale b2", |s| {
        s.preferred_scales.contains(&(label_b2, PREFERRED_SCALE))
    })
    .expect("preferred_scale after recreate");
    manager_b.destroy();
    b.flush().expect("flush manager destroy");
    b.pump(Duration::from_millis(40))
        .expect("pump manager destroy");
    assert!(b.protocol_error_full().is_none(), "manager destroy no-op");
    b.flush().expect("flush");
    sess.quit();
}

#[test]
fn fractional_scale_layer_remap_cleanup_and_viewport_combination() {
    let mut sess = start_session();
    let mut c = VClient::connect(&sess.socket_path).expect("connect client");
    let pattern = pattern_pixels(BUF_W, BUF_H);
    let (surface, _layer_surface) = c.create_layer(80, 60).expect("create layer");
    let manager = c.bind_fractional().expect("bind fractional");
    let (fractional, label) = c.create_fractional(&manager, &surface);
    c.pump_until(T, "layer preferred_scale", |s| {
        s.preferred_scales.contains(&(label, PREFERRED_SCALE))
    })
    .expect("layer preferred_scale(120)");

    // Combined fractional-scale + viewport 2x downscale path (the HiDPI
    // pattern the protocol is designed for): buffer 80x60 at 2x, destination
    // 40x30 at scale 1.0 (120).
    let viewporter = c.bind_viewporter().expect("bind viewporter");
    let viewport = c.create_viewport(&viewporter, &surface);
    viewport.set_destination(40, 30);
    let map_label = c
        .map_pattern(&surface, &pattern, BUF_W, BUF_H)
        .expect("map pattern");
    c.pump_until(T, "combined map callback", |s| {
        s.callbacks.contains(&map_label)
    })
    .expect("combined map frame");
    assert!(
        c.protocol_error_full().is_none(),
        "combined fractional+viewport accepted"
    );
    let expected = expected_scaled(&pattern, BUF_W, (0, 0, BUF_W, BUF_H), (40, 30));
    sess.wait_output_raw(1, &expected, T, "fractional+viewport output");

    // Re-map preserves the fractional-scale association (no duplicate error)
    // and the destination still applies. The unmap resets layer-surface state,
    // so the client re-states anchors/size and waits for a fresh configure.
    c.unmap(&surface).expect("unmap");
    c.pump(Duration::from_millis(40)).expect("pump unmap");
    sess.wait_output_raw(1, &expected_empty_output(), T, "unmapped");
    c.remap_layer_configure(&surface, &_layer_surface, 80, 60)
        .expect("layer remap configure");
    assert!(
        c.protocol_error_full().is_none(),
        "layer remap configure accepted"
    );
    let map_label = c
        .map_pattern(&surface, &pattern, BUF_W, BUF_H)
        .expect("remap pattern");
    c.pump_until(T, "remap callback", |s| s.callbacks.contains(&map_label))
        .expect("remap frame");
    assert!(c.protocol_error_full().is_none(), "remap accepted");
    sess.wait_output_raw(1, &expected, T, "remap output");

    // Surface destroy removes the association; the object destroy is silent.
    let baseline = active_connections(&sess);
    surface.destroy();
    c.flush().expect("flush surface destroy");
    c.pump(Duration::from_millis(40)).expect("pump destroy");
    fractional.destroy();
    viewport.destroy();
    manager.destroy();
    c.flush().expect("flush cleanups");
    c.pump(Duration::from_millis(40)).expect("pump cleanups");
    assert!(
        c.protocol_error_full().is_none(),
        "destroy after surface teardown is silent"
    );

    // Disconnect cleanup of a fractional association leaves the session up.
    let mut gone = VClient::connect(&sess.socket_path).expect("connect gone");
    let gone_manager = gone.bind_fractional().expect("bind gone");
    let gone_surface = gone.create_surface();
    let _gone_object = gone.create_fractional(&gone_manager, &gone_surface);
    let with_gone = active_connections(&sess);
    assert!(with_gone >= baseline + 1);
    drop(gone);
    wait_active_connections_below(&sess, with_gone, "fractional disconnect cleanup");
    assert_eq!(
        sess.status().get("phase").map(String::as_str),
        Some("running")
    );
    sess.quit();
}

#[test]
fn viewporter_defaults_preserve_attach_commit_and_callback_ordering() {
    let mut sess = start_session();
    let mut c = VClient::connect(&sess.socket_path).expect("connect client");
    let main = c.create_toplevel().expect("create toplevel");
    let pattern = pattern_pixels(BUF_W, BUF_H);
    let full = expected_scaled(&pattern, BUF_W, (0, 0, BUF_W, BUF_H), (BUF_W, BUF_H));

    // Baseline: first commit maps and completes its frame callback exactly
    // once; the committed scene is the full 1:1 pattern.
    let label = c
        .map_pattern(&main.surface, &pattern, BUF_W, BUF_H)
        .expect("map pattern");
    c.pump_until(T, "baseline callback", |s| s.callbacks.contains(&label))
        .expect("baseline frame");
    sess.wait_output_raw(1, &full, T, "baseline full pattern");
    assert_eq!(
        c.state.callbacks.iter().filter(|l| **l == label).count(),
        1,
        "frame callback completes exactly once per commit"
    );

    // Attaching a new buffer without committing changes nothing (attach and
    // commit remain distinct), and the metadata update lands only on commit.
    let pattern2 = [0x5Au8, 0x33, 0x7C, 0xFF].repeat((BUF_W * BUF_H) as usize);
    c.attach_only(&main.surface, &pattern2, BUF_W, BUF_H)
        .expect("attach only");
    c.pump(Duration::from_millis(40)).expect("pump attach only");
    let (_, pixels) = sess.read_output().expect("output");
    assert_eq!(pixels, full, "attach without commit must not update output");
    let label = c.next_frame;
    c.next_frame += 1;
    let _ = main.surface.frame(&c.qh, label);
    main.surface.commit();
    c.flush().expect("flush commit");
    c.pump_until(T, "second commit callback", |s| {
        s.callbacks.contains(&label)
    })
    .expect("second commit frame");
    let solid = expected_scaled(&pattern2, BUF_W, (0, 0, BUF_W, BUF_H), (BUF_W, BUF_H));
    sess.wait_output_raw(1, &solid, T, "second buffer after commit");

    // A viewport with default source and destination leaves composition
    // unchanged (1:1 full buffer) and a state-only commit completes its frame
    // callback without changing pixels.
    let manager = c.bind_viewporter().expect("bind viewporter");
    let viewport = c.create_viewport(&manager, &main.surface);
    let frame = c
        .commit_empty(&main.surface)
        .expect("default viewport state commit")
        .expect("frame label");
    c.pump_until(T, "default viewport callback", |s| {
        s.callbacks.contains(&frame)
    })
    .expect("default viewport frame");
    assert!(
        c.protocol_error_full().is_none(),
        "default viewport accepted"
    );
    let (_, pixels) = sess.read_output().expect("output");
    assert_eq!(
        pixels, solid,
        "default viewport state must not alter composition"
    );
    viewport.destroy();
    manager.destroy();
    c.flush().expect("flush");
    sess.quit();
}
