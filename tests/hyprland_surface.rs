//! Default-suite tests for bounded real `hyprland_surface_v1` (v2) authority
//! support: global advertisement at v2, manager destroy/rebind, duplicate
//! `already_constructed`, exact ARGB pixel blending for 0.0/0.5/1.0 and
//! combined alpha-modifier + hyprland opacity, out-of-range errors, state-only
//! re-presentation without a new snapshot, double-buffered destroy revert and
//! recreation, dead-surface `no_surface` and disconnect cleanup, 32/8 bounds,
//! layer-shell, visible-region hint copy semantics/no pixel change, worker
//! SIGKILL recovery, lock retention/application on unlock and WM windows.

mod common;

mod generated {
    #![allow(dead_code, non_camel_case_types, unused_unsafe, unused_variables)]
    #![allow(non_upper_case_globals, non_snake_case, unused_imports)]
    #![allow(missing_docs, clippy::all)]

    pub mod client {
        use wayland_client;
        use wayland_client::protocol::*;

        pub mod __interfaces {
            use wayland_client::backend as wayland_backend;
            use wayland_client::protocol::__interfaces::*;

            wayland_scanner::generate_interfaces!("protocols/hyprland/hyprland-surface-v1.xml");
        }
        use self::__interfaces::*;

        wayland_scanner::generate_client_code!("protocols/hyprland/hyprland-surface-v1.xml");
    }
}

use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::time::{Duration, Instant};

use common::{expected_empty_output, make_memfd, solid_pixels, LockFixtureClient, SessionProc};
use generated::client::hyprland_surface_manager_v1::HyprlandSurfaceManagerV1;
use generated::client::hyprland_surface_v1::HyprlandSurfaceV1;
use pikes::backend::software::BACKGROUND;
use pikes::core::{OUTPUT_HEIGHT, OUTPUT_WIDTH};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::process::Signal;
use wayland_client::globals::{registry_queue_init, GlobalList, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_region, wl_registry, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, QueueHandle};
use wayland_protocols::wp::alpha_modifier::v1::client::wp_alpha_modifier_surface_v1::WpAlphaModifierSurfaceV1;
use wayland_protocols::wp::alpha_modifier::v1::client::wp_alpha_modifier_v1::WpAlphaModifierV1;
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

const T: Duration = Duration::from_secs(10);
const MANAGER: &str = "hyprland_surface_manager_v1";
const SURFACE_OBJECT: &str = "hyprland_surface_v1";
const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_B: [u8; 4] = [0x60, 0x50, 0x40, 0xFF];
const COL_L: [u8; 4] = [0x40, 0x80, 0xC0, 0xFF];
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];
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

fn scale_opacity(base: u16, factor: u32) -> u16 {
    let max = u64::from(u32::MAX);
    let value = (u64::from(base) * u64::from(factor) + max / 2) / max;
    value.min(1000) as u16
}

fn hypr_factor(units: u64) -> u32 {
    ((units * u64::from(u32::MAX) + 128) / 256) as u32
}

fn combined_opacity(alpha_factor: u32, units: u64) -> u16 {
    scale_opacity(scale_opacity(1000, alpha_factor), hypr_factor(units))
}

fn blend_channel(src: u8, dst: u8, opacity: u16) -> u8 {
    let m = u32::from(opacity);
    ((u32::from(src) * m + u32::from(dst) * (1000 - m) + 500) / 1000) as u8
}

fn blend_pixel(src: [u8; 4], dst: [u8; 4], opacity: u16) -> [u8; 4] {
    let a = u64::from(src[3]);
    let m = u64::from(opacity);
    let a_scaled = a * m;
    if a_scaled == 0 {
        return dst;
    }
    if src[3] == 255 && opacity == 1000 {
        return [src[0], src[1], src[2], 0xFF];
    }
    let keep = 255_000 - a_scaled;
    let mut out = [0u8; 4];
    for c in 0..3 {
        let src_num = u64::from(src[c]) * m * 255;
        let dst_num = u64::from(dst[c]) * keep;
        out[c] = ((src_num + dst_num + 127_500) / 255_000).min(255) as u8;
    }
    out[3] = 0xFF;
    out
}

fn expected_argb_scene(x: i32, y: i32, w: u32, h: u32, color: [u8; 4], opacity: u16) -> Vec<u8> {
    let mut out = expected_empty_output();
    let blended = blend_pixel(color, BACKGROUND, opacity);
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
struct HState {
    configured: bool,
    layer_configured: bool,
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

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, ()> for HState {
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

delegate_noop!(HState: ignore wl_compositor::WlCompositor);
delegate_noop!(HState: ignore wl_surface::WlSurface);
delegate_noop!(HState: ignore wl_region::WlRegion);
delegate_noop!(HState: ignore wl_shm::WlShm);
delegate_noop!(HState: ignore wl_shm_pool::WlShmPool);
delegate_noop!(HState: ignore wl_buffer::WlBuffer);
delegate_noop!(HState: ignore zwlr_layer_shell_v1::ZwlrLayerShellV1);
delegate_noop!(HState: ignore HyprlandSurfaceManagerV1);
delegate_noop!(HState: ignore HyprlandSurfaceV1);
delegate_noop!(HState: ignore WpAlphaModifierV1);
delegate_noop!(HState: ignore WpAlphaModifierSurfaceV1);

#[allow(dead_code)] // xdg_surface/toplevel keep the protocol objects alive
struct Toplevel {
    surface: wl_surface::WlSurface,
    xdg_surface: xdg_surface::XdgSurface,
    toplevel: xdg_toplevel::XdgToplevel,
}

struct HClient {
    conn: Connection,
    queue: EventQueue<HState>,
    state: HState,
    qh: QueueHandle<HState>,
    globals: GlobalList,
    compositor: wl_compositor::WlCompositor,
    wm_base: xdg_wm_base::XdgWmBase,
    layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1,
    pool: wl_shm_pool::WlShmPool,
    file: File,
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
        let layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = globals
            .bind(&qh, 1..=4, ())
            .map_err(|e| format!("bind layer shell: {e:?}"))?;
        let size = u64::from(OUTPUT_WIDTH) * u64::from(OUTPUT_HEIGHT) * 4;
        let file = make_memfd("pikes-hypr-surface-client-shm", size);
        let pool = shm.create_pool(file.as_fd(), size as i32, &qh, ());
        Ok(Self {
            conn,
            queue,
            state: HState::default(),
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

    fn bind_manager(&mut self) -> Result<HyprlandSurfaceManagerV1, String> {
        let manager: HyprlandSurfaceManagerV1 = self
            .globals
            .bind(&self.qh, 2..=2, ())
            .map_err(|e| format!("bind hyprland surface manager: {e:?}"))?;
        self.flush()?;
        Ok(manager)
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

    fn create_object(
        &mut self,
        manager: &HyprlandSurfaceManagerV1,
        surface: &wl_surface::WlSurface,
    ) -> HyprlandSurfaceV1 {
        let object = manager.get_hyprland_surface(surface, &self.qh, ());
        let _ = self.flush();
        object
    }

    fn create_region(&mut self, rects: &[(i32, i32, i32, i32)]) -> wl_region::WlRegion {
        let region = self.compositor.create_region(&self.qh, ());
        for &(x, y, w, h) in rects {
            region.add(x, y, w, h);
        }
        let _ = self.flush();
        region
    }

    fn create_toplevel(&mut self) -> Result<Toplevel, String> {
        let surface = self.create_surface();
        let xdg_surface = self.wm_base.get_xdg_surface(&surface, &self.qh, ());
        let toplevel = xdg_surface.get_toplevel(&self.qh, ());
        toplevel.set_title("pikes-hyprland-surface-fixture".to_string());
        toplevel.set_app_id("pikes.hyprland_surface.fixture".to_string());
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
            "pikes-hyprland-surface-layer".to_string(),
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

    fn map_solid(
        &mut self,
        surface: &wl_surface::WlSurface,
        color: [u8; 4],
        width: u32,
        height: u32,
        argb: bool,
    ) -> Result<u64, String> {
        let pixels = solid_pixels(color, width, height);
        self.file
            .write_all_at(&pixels, 0)
            .map_err(|e| format!("write solid: {e}"))?;
        let format = if argb {
            wl_shm::Format::Argb8888
        } else {
            wl_shm::Format::Xrgb8888
        };
        let buffer = self.pool.create_buffer(
            0,
            width as i32,
            height as i32,
            (width * 4) as i32,
            format,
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

    fn commit_empty(&mut self, surface: &wl_surface::WlSurface) -> Result<u64, String> {
        let label = self.next_frame;
        self.next_frame += 1;
        let _ = surface.frame(&self.qh, label);
        surface.commit();
        self.flush()?;
        Ok(label)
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
    client: &mut HClient,
    code: u32,
    interface: &str,
    what: &str,
) -> (u32, String, String) {
    let (actual_code, actual_interface, message) = client
        .wait_protocol_error(T)
        .unwrap_or_else(|| panic!("{what}: expected protocol error"));
    assert_eq!(actual_code, code, "{what}: error code ({message})");
    assert_eq!(actual_interface, interface, "{what}: error interface");
    assert!(!message.is_empty(), "{what}: error must carry a message");
    (actual_code, actual_interface, message)
}

fn map_toplevel(client: &mut HClient, color: [u8; 4], width: u32, height: u32) -> (Toplevel, u64) {
    let main = client.create_toplevel().expect("create toplevel");
    let label = client
        .map_solid(&main.surface, color, width, height, true)
        .expect("map solid");
    client
        .pump_until(T, "map callback", |s| s.callbacks.contains(&label))
        .expect("map frame");
    (main, label)
}

#[test]
fn hyprland_surface_global_v2_manager_destroy_noop_and_rebind() {
    let mut sess = start_session();
    let mut c = HClient::connect(&sess.socket_path).expect("connect client");
    assert_eq!(c.advertised_global_version(MANAGER), Some(2));
    assert_eq!(c.advertised_global_version(SURFACE_OBJECT), None);
    let manager = c.bind_manager().expect("bind manager");
    let surface = c.create_surface();
    let object = c.create_object(&manager, &surface);
    object.set_opacity(0.5);
    surface.commit();
    c.flush().expect("flush commit");
    c.pump(Duration::from_millis(40)).expect("pump");
    assert!(c.protocol_error_full().is_none(), "set_opacity accepted");

    manager.destroy();
    c.flush().expect("flush manager destroy");
    c.pump(Duration::from_millis(40))
        .expect("pump manager destroy");
    assert!(
        c.protocol_error_full().is_none(),
        "manager destroy no error"
    );
    object.set_opacity(1.0);
    surface.commit();
    c.flush().expect("flush object after manager destroy");
    c.pump(Duration::from_millis(40)).expect("pump");
    assert!(
        c.protocol_error_full().is_none(),
        "object must survive manager destroy"
    );

    let manager2 = c.bind_manager().expect("rebind manager");
    let surface2 = c.create_surface();
    let object2 = c.create_object(&manager2, &surface2);
    object2.set_opacity(0.25);
    surface2.commit();
    c.flush().expect("flush rebound");
    c.pump(Duration::from_millis(40)).expect("pump rebound");
    assert!(
        c.protocol_error_full().is_none(),
        "rebind and new object must succeed"
    );
    object.destroy();
    object2.destroy();
    manager2.destroy();
    c.flush().expect("flush destroys");
    sess.quit();
}

#[test]
fn hyprland_surface_duplicate_raises_already_constructed() {
    let mut sess = start_session();
    let mut c = HClient::connect(&sess.socket_path).expect("connect client");
    let manager = c.bind_manager().expect("bind manager");
    let surface = c.create_surface();
    let object = c.create_object(&manager, &surface);
    object.set_opacity(0.5);
    surface.commit();
    c.flush().expect("flush setup");
    c.pump(Duration::from_millis(40)).expect("pump setup");
    assert!(c.protocol_error_full().is_none(), "first object accepted");

    // One live object per wl_surface across managers: a second creation posts
    // already_constructed (0) on the manager resource.
    let _duplicate = manager.get_hyprland_surface(&surface, &c.qh, ());
    c.flush().expect("flush duplicate");
    let _ = assert_protocol_error(&mut c, 0, MANAGER, "duplicate get_hyprland_surface");
    drop(c);
    wait_active_connections_below(&sess, active_connections(&sess) + 1, "duplicate client");

    // After object destroy a new object can be created for the same surface.
    let mut d = HClient::connect(&sess.socket_path).expect("connect d");
    let manager_d = d.bind_manager().expect("bind manager d");
    let surface_d = d.create_surface();
    let object_d = d.create_object(&manager_d, &surface_d);
    d.flush().expect("flush d");
    d.pump(Duration::from_millis(20)).expect("pump d");
    assert!(d.protocol_error_full().is_none(), "first d accepted");
    object_d.destroy();
    d.flush().expect("flush d destroy");
    d.pump(Duration::from_millis(20)).expect("pump d destroy");
    let object_d2 = d.create_object(&manager_d, &surface_d);
    object_d2.set_opacity(0.5);
    surface_d.commit();
    d.flush().expect("flush d recreate");
    d.pump(Duration::from_millis(40)).expect("pump d recreate");
    assert!(
        d.protocol_error_full().is_none(),
        "recreation after destroy accepted"
    );
    assert_eq!(
        sess.status().get("phase").map(String::as_str),
        Some("running")
    );
    object_d2.destroy();
    manager_d.destroy();
    d.flush().expect("flush d final");
    sess.quit();
}

#[test]
fn hyprland_surface_opacity_zero_mid_max_exact_argb_pixels() {
    let mut sess = start_session();
    let mut c = HClient::connect(&sess.socket_path).expect("connect client");
    let (main, _) = map_toplevel(&mut c, COL_A, WIN_W, WIN_H);
    let opaque = expected_argb_scene(0, 0, WIN_W, WIN_H, COL_A, 1000);
    sess.wait_output_raw(1, &opaque, T, "initial opaque ARGB window");
    assert_eq!(
        pixel_at(&sess.read_output().expect("output").1, 10, 10),
        COL_A
    );

    let manager = c.bind_manager().expect("bind manager");
    let object = c.create_object(&manager, &main.surface);

    // Default 1.0 is pixel-identical, including a state-only commit.
    object.set_opacity(1.0);
    let _ = c.commit_empty(&main.surface).expect("max commit");
    c.pump(Duration::from_millis(20)).expect("pump max");
    let (_, pixels) = sess.wait_output_raw(1, &opaque, T, "1.0 reproduces baseline");
    assert_eq!(pixel_at(&pixels, 10, 10), COL_A);

    // 0.0 is fully transparent over the output background.
    object.set_opacity(0.0);
    let _ = c.commit_empty(&main.surface).expect("zero commit");
    sess.wait_output_raw(1, &expected_empty_output(), T, "zero opacity background");
    let (_, pixels) = sess.read_output().expect("output");
    assert_eq!(pixel_at(&pixels, 10, 10), BACKGROUND);

    // 0.5 -> factor 0x80000000 -> layer opacity 500, exact blend.
    object.set_opacity(0.5);
    let _ = c.commit_empty(&main.surface).expect("mid commit");
    let mid = scale_opacity(1000, hypr_factor(128));
    assert_eq!(mid, 500);
    let expected_mid = expected_argb_scene(0, 0, WIN_W, WIN_H, COL_A, mid);
    let (_, pixels) = sess.wait_output_raw(1, &expected_mid, T, "mid opacity blend");
    assert_eq!(
        pixel_at(&pixels, 10, 10),
        [
            blend_channel(COL_A[0], BACKGROUND[0], 500),
            blend_channel(COL_A[1], BACKGROUND[1], 500),
            blend_channel(COL_A[2], BACKGROUND[2], 500),
            0xFF,
        ]
    );

    // 1.0 restores exact opaque pixels.
    object.set_opacity(1.0);
    let _ = c.commit_empty(&main.surface).expect("max restore commit");
    let (_, pixels) = sess.wait_output_raw(1, &opaque, T, "1.0 restores opaque");
    assert_eq!(pixel_at(&pixels, 10, 10), COL_A);
    assert!(
        c.protocol_error_full().is_none(),
        "opacity requests accepted"
    );
    object.destroy();
    manager.destroy();
    c.flush().expect("flush");
    sess.quit();
}

#[test]
fn hyprland_surface_combined_alpha_modifier_opacity_exact_pixels() {
    let mut sess = start_session();
    let mut c = HClient::connect(&sess.socket_path).expect("connect client");
    let (main, _) = map_toplevel(&mut c, COL_A, WIN_W, WIN_H);
    let opaque = expected_argb_scene(0, 0, WIN_W, WIN_H, COL_A, 1000);
    sess.wait_output_raw(1, &opaque, T, "opaque baseline");

    let hypr_manager = c.bind_manager().expect("bind hypr manager");
    let hypr = c.create_object(&hypr_manager, &main.surface);
    let alpha_manager = c.bind_alpha_manager().expect("bind alpha manager");
    let alpha = alpha_manager.get_surface(&main.surface, &c.qh, ());
    c.flush().expect("flush alpha");

    // alpha 0.5 then hyprland 0.5 => scale(scale(1000, 0.5), 0.5) = 250.
    alpha.set_multiplier(0x8000_0000);
    hypr.set_opacity(0.5);
    let _ = c.commit_empty(&main.surface).expect("combined commit");
    let opacity = combined_opacity(0x8000_0000, 128);
    assert_eq!(opacity, 250);
    let expected = expected_argb_scene(0, 0, WIN_W, WIN_H, COL_A, opacity);
    let (_, pixels) = sess.wait_output_raw(1, &expected, T, "combined 0.5/0.5");
    assert_eq!(
        pixel_at(&pixels, 10, 10),
        [
            blend_channel(COL_A[0], BACKGROUND[0], 250),
            blend_channel(COL_A[1], BACKGROUND[1], 250),
            blend_channel(COL_A[2], BACKGROUND[2], 250),
            0xFF,
        ]
    );

    // alpha 1.0 + hyprland 0.5 => 500; alpha 0.5 + hyprland 1.0 => 500.
    alpha.set_multiplier(u32::MAX);
    let _ = c.commit_empty(&main.surface).expect("alpha max commit");
    let expected = expected_argb_scene(0, 0, WIN_W, WIN_H, COL_A, 500);
    sess.wait_output_raw(1, &expected, T, "hypr 0.5 only");
    hypr.set_opacity(1.0);
    alpha.set_multiplier(0x8000_0000);
    let _ = c.commit_empty(&main.surface).expect("hypr max commit");
    sess.wait_output_raw(1, &expected, T, "alpha 0.5 only");
    assert!(c.protocol_error_full().is_none(), "combined accepted");
    alpha.destroy();
    alpha_manager.destroy();
    hypr.destroy();
    hypr_manager.destroy();
    c.flush().expect("flush");
    sess.quit();
}

#[test]
fn hyprland_surface_out_of_range_posts_error_and_preserves_committed() {
    let mut sess = start_session();
    let mut healthy = HClient::connect(&sess.socket_path).expect("connect healthy");
    let (healthy_main, _) = map_toplevel(&mut healthy, COL_A, WIN_W, WIN_H);
    let healthy_manager = healthy.bind_manager().expect("bind healthy manager");
    let healthy_object = healthy.create_object(&healthy_manager, &healthy_main.surface);
    healthy_object.set_opacity(0.5);
    let _ = healthy
        .commit_empty(&healthy_main.surface)
        .expect("healthy commit");
    let mid = expected_argb_scene(0, 0, WIN_W, WIN_H, COL_A, 500);
    sess.wait_output_raw(1, &mid, T, "healthy committed 0.5");

    // Negative opacity posts out_of_range (1) on the surface object.
    let mut negative = HClient::connect(&sess.socket_path).expect("connect negative");
    let neg_manager = negative.bind_manager().expect("bind negative manager");
    let neg_surface = negative.create_surface();
    let neg_object = negative.create_object(&neg_manager, &neg_surface);
    neg_object.set_opacity(-0.5);
    negative.flush().expect("flush negative");
    let _ = assert_protocol_error(&mut negative, 1, SURFACE_OBJECT, "negative opacity");
    drop(negative);
    wait_active_connections_below(
        &sess,
        active_connections(&sess) + 1,
        "negative client cleanup",
    );

    // Above 1.0 posts out_of_range (1) too.
    let mut high = HClient::connect(&sess.socket_path).expect("connect high");
    let high_manager = high.bind_manager().expect("bind high manager");
    let high_surface = high.create_surface();
    let high_object = high.create_object(&high_manager, &high_surface);
    high_object.set_opacity(1.5);
    high.flush().expect("flush high");
    let _ = assert_protocol_error(&mut high, 1, SURFACE_OBJECT, "opacity above 1.0");
    drop(high);

    // The healthy client's committed 0.5 value and output stay unchanged.
    let (_, pixels) = sess.wait_output_raw(1, &mid, T, "healthy preserved");
    assert_eq!(
        pixel_at(&pixels, 10, 10),
        [
            blend_channel(COL_A[0], BACKGROUND[0], 500),
            blend_channel(COL_A[1], BACKGROUND[1], 500),
            blend_channel(COL_A[2], BACKGROUND[2], 500),
            0xFF,
        ]
    );
    assert!(healthy.protocol_error_full().is_none());
    healthy_object.destroy();
    healthy_manager.destroy();
    healthy.flush().expect("flush healthy");
    sess.quit();
}

#[test]
fn hyprland_surface_state_only_commit_represents_without_snapshot() {
    let mut sess = start_session();
    let mut c = HClient::connect(&sess.socket_path).expect("connect client");
    let (main, _) = map_toplevel(&mut c, COL_A, WIN_W, WIN_H);
    sess.wait_output_raw(
        1,
        &expected_argb_scene(0, 0, WIN_W, WIN_H, COL_A, 1000),
        T,
        "initial opaque",
    );
    let before_copies = sess.val_u64("snapshot_full_copies");

    let manager = c.bind_manager().expect("bind manager");
    let object = c.create_object(&manager, &main.surface);
    object.set_opacity(0.5);
    let frame = c
        .commit_empty(&main.surface)
        .expect("state-only opacity commit");
    c.pump_until(T, "state-only callback", |s| s.callbacks.contains(&frame))
        .expect("state-only frame callback completes");
    assert!(c.protocol_error_full().is_none(), "state-only accepted");
    let expected = expected_argb_scene(0, 0, WIN_W, WIN_H, COL_A, 500);
    let (_, pixels) = sess.wait_output_raw(1, &expected, T, "state-only blend update");
    assert_eq!(pixel_at(&pixels, 10, 10)[3], 0xFF);
    assert_eq!(
        sess.val_u64("snapshot_full_copies"),
        before_copies,
        "state-only opacity commit must not create a new snapshot or full copy"
    );
    object.destroy();
    manager.destroy();
    c.flush().expect("flush");
    sess.quit();
}

#[test]
fn hyprland_surface_destroy_reverts_on_commit_and_recreation() {
    let mut sess = start_session();
    let mut c = HClient::connect(&sess.socket_path).expect("connect client");
    let (main, _) = map_toplevel(&mut c, COL_A, WIN_W, WIN_H);
    let opaque = expected_argb_scene(0, 0, WIN_W, WIN_H, COL_A, 1000);
    sess.wait_output_raw(1, &opaque, T, "opaque window");

    let manager = c.bind_manager().expect("bind manager");
    let object = c.create_object(&manager, &main.surface);
    object.set_opacity(0.0);
    let _ = c.commit_empty(&main.surface).expect("zero commit");
    sess.wait_output_raw(1, &expected_empty_output(), T, "zero transparent");
    assert_eq!(
        pixel_at(&sess.read_output().expect("output").1, 10, 10),
        BACKGROUND
    );

    // Destroy is double-buffered: pending revert to 1.0 applies on next commit.
    object.destroy();
    c.flush().expect("flush destroy");
    c.pump(Duration::from_millis(40)).expect("pump destroy");
    assert!(c.protocol_error_full().is_none(), "object destroy accepted");
    let (_, pixels) = sess.read_output().expect("output");
    assert_eq!(
        pixel_at(&pixels, 10, 10),
        BACKGROUND,
        "destroy revert stays pending until surface commit"
    );
    let _ = c.commit_empty(&main.surface).expect("revert commit");
    sess.wait_output_raw(1, &opaque, T, "destroy revert opaque");

    // Recreation after destroy works and its opacity applies.
    let object2 = c.create_object(&manager, &main.surface);
    object2.set_opacity(0.5);
    let _ = c.commit_empty(&main.surface).expect("recreated commit");
    sess.wait_output_raw(
        1,
        &expected_argb_scene(0, 0, WIN_W, WIN_H, COL_A, 500),
        T,
        "recreated object blend",
    );
    assert!(c.protocol_error_full().is_none(), "recreation accepted");
    object2.destroy();
    manager.destroy();
    c.flush().expect("flush");
    sess.quit();
}

#[test]
fn hyprland_surface_surface_destroy_no_surface_repeat_and_silent_destroy() {
    let mut sess = start_session();
    let baseline = active_connections(&sess);

    // set_opacity on a live object after surface destruction -> no_surface (0).
    let mut dead = HClient::connect(&sess.socket_path).expect("connect dead");
    let manager = dead.bind_manager().expect("bind manager");
    let surface = dead.create_surface();
    let object = dead.create_object(&manager, &surface);
    object.set_opacity(0.5);
    surface.commit();
    dead.flush().expect("flush dead setup");
    dead.pump(Duration::from_millis(40)).expect("pump setup");
    assert!(dead.protocol_error_full().is_none(), "setup accepted");
    surface.destroy();
    dead.flush().expect("flush surface destroy");
    dead.pump(Duration::from_millis(40))
        .expect("pump surface destroy");
    object.set_opacity(0.25);
    dead.flush().expect("flush dead opacity");
    let _ = assert_protocol_error(
        &mut dead,
        0,
        SURFACE_OBJECT,
        "set_opacity after surface death",
    );
    drop(dead);
    wait_active_connections_below(&sess, baseline + 1, "dead client cleanup");

    // set_visible_region (v2) on another tombstone also reports no_surface (0).
    let mut dead2 = HClient::connect(&sess.socket_path).expect("connect dead2");
    let manager2 = dead2.bind_manager().expect("bind manager2");
    let surface2 = dead2.create_surface();
    let object2 = dead2.create_object(&manager2, &surface2);
    object2.set_opacity(0.5);
    surface2.commit();
    dead2.flush().expect("flush dead2 setup");
    dead2.pump(Duration::from_millis(40)).expect("pump setup2");
    surface2.destroy();
    dead2.flush().expect("flush surface2 destroy");
    dead2
        .pump(Duration::from_millis(40))
        .expect("pump surface2 destroy");
    object2.set_visible_region(None);
    dead2.flush().expect("flush dead2 region");
    let _ = assert_protocol_error(
        &mut dead2,
        0,
        SURFACE_OBJECT,
        "set_visible_region after surface death",
    );
    drop(dead2);

    // destroy after surface death is the protocol's silent cleanup path.
    let mut dead3 = HClient::connect(&sess.socket_path).expect("connect dead3");
    let manager3 = dead3.bind_manager().expect("bind manager3");
    let surface3 = dead3.create_surface();
    let object3 = dead3.create_object(&manager3, &surface3);
    object3.set_opacity(0.5);
    surface3.commit();
    dead3.flush().expect("flush dead3 setup");
    dead3.pump(Duration::from_millis(40)).expect("pump setup3");
    surface3.destroy();
    dead3.flush().expect("flush surface3 destroy");
    dead3
        .pump(Duration::from_millis(40))
        .expect("pump surface3 destroy");
    object3.destroy();
    dead3.flush().expect("flush object3 destroy");
    dead3
        .pump(Duration::from_millis(40))
        .expect("pump surface3 destroy");
    assert!(
        dead3.protocol_error_full().is_none(),
        "destroy after surface death is silent cleanup"
    );
    drop(dead3);
    assert_eq!(
        sess.status().get("phase").map(String::as_str),
        Some("running")
    );
    sess.quit();
}

#[test]
fn hyprland_surface_disconnect_cleanup_leaves_other_client_healthy() {
    let mut sess = start_session();
    let mut healthy = HClient::connect(&sess.socket_path).expect("connect healthy");
    let healthy_surface = healthy.create_surface();
    let healthy_manager = healthy.bind_manager().expect("bind healthy manager");
    let healthy_object = healthy.create_object(&healthy_manager, &healthy_surface);
    healthy_object.set_opacity(0.5);
    healthy_surface.commit();
    healthy.flush().expect("flush healthy");

    let baseline = active_connections(&sess);
    let mut gone = HClient::connect(&sess.socket_path).expect("connect gone");
    let gone_manager = gone.bind_manager().expect("bind gone manager");
    let gone_surface = gone.create_surface();
    let _gone_object = gone.create_object(&gone_manager, &gone_surface);
    let with_gone = active_connections(&sess);
    assert!(with_gone >= baseline + 1);
    drop(gone);
    wait_active_connections_below(&sess, with_gone, "gone client disconnect cleanup");

    healthy_object.set_opacity(0.25);
    healthy_surface.commit();
    healthy.flush().expect("flush healthy after teardown");
    healthy
        .pump(Duration::from_millis(40))
        .expect("pump healthy");
    assert!(
        healthy.protocol_error_full().is_none(),
        "healthy client unaffected by disconnect cleanup"
    );
    assert_eq!(
        sess.status().get("phase").map(String::as_str),
        Some("running")
    );
    healthy_object.destroy();
    healthy_manager.destroy();
    healthy.flush().expect("flush healthy final");
    sess.quit();
}

#[test]
fn hyprland_surface_bounds_per_connection_and_session_inert() {
    let mut sess = start_session();
    let mut a = HClient::connect(&sess.socket_path).expect("connect client a");
    let manager_a = a.bind_manager().expect("bind manager a");
    let mut surfaces_a = Vec::new();
    let mut objects_a = Vec::new();
    for _ in 0..8 {
        let surface = a.create_surface();
        let object = a.create_object(&manager_a, &surface);
        surfaces_a.push(surface);
        objects_a.push(object);
    }
    let ninth = a.create_surface();
    let _inert = a.create_object(&manager_a, &ninth);
    let _inert2 = a.create_object(&manager_a, &ninth);
    _inert.set_opacity(0.5);
    ninth.commit();
    a.flush().expect("flush bounds a");
    a.pump(Duration::from_millis(40)).expect("pump bounds a");
    assert!(
        a.protocol_error_full().is_none(),
        "over-limit creation is inert without duplicate error"
    );
    objects_a[0].set_opacity(0.5);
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
        let mut client = HClient::connect(&sess.socket_path).expect("connect filler");
        let manager = client.bind_manager().expect("bind filler manager");
        let mut surfaces = Vec::new();
        let mut objects = Vec::new();
        for _ in 0..8 {
            let surface = client.create_surface();
            let object = client.create_object(&manager, &surface);
            surfaces.push(surface);
            objects.push(object);
        }
        client.flush().expect("flush filler");
        clients.push(client);
        extras.push((manager, surfaces, objects));
    }
    let mut e = HClient::connect(&sess.socket_path).expect("connect over-session");
    let manager_e = e.bind_manager().expect("bind manager e");
    let surface_e = e.create_surface();
    let inert_e = e.create_object(&manager_e, &surface_e);
    let _inert_e2 = e.create_object(&manager_e, &surface_e);
    inert_e.set_opacity(0.5);
    surface_e.commit();
    e.flush().expect("flush e");
    e.pump(Duration::from_millis(40)).expect("pump e");
    assert!(
        e.protocol_error_full().is_none(),
        "session-wide over-limit creation is inert"
    );
    objects_a[1].set_opacity(0.25);
    surfaces_a[1].commit();
    a.flush().expect("flush existing at session cap");
    a.pump(Duration::from_millis(40))
        .expect("pump existing at session cap");
    assert!(
        a.protocol_error_full().is_none(),
        "existing object remains usable at session-wide bound"
    );
    assert_eq!(
        sess.status().get("phase").map(String::as_str),
        Some("running")
    );
    for (manager, _, objects) in &extras {
        for object in objects.iter() {
            object.destroy();
        }
        let _ = manager;
    }
    drop(clients);
    sess.quit();
}

#[test]
fn hyprland_surface_layer_shell_blends_and_state_only_update() {
    let mut sess = start_session();
    let mut c = HClient::connect(&sess.socket_path).expect("connect client");
    let manager = c.bind_manager().expect("bind manager");
    let (layer_surface, _layer_role) = c.create_layer(64, 32).expect("create layer");
    let label = c
        .map_solid(&layer_surface, COL_L, 64, 32, true)
        .expect("map layer solid");
    c.pump_until(T, "layer callback", |s| s.callbacks.contains(&label))
        .expect("layer frame");
    let opaque = expected_argb_scene(0, 0, 64, 32, COL_L, 1000);
    sess.wait_output_raw(1, &opaque, T, "opaque layer");

    let layer_object = c.create_object(&manager, &layer_surface);
    layer_object.set_opacity(0.5);
    let _ = c
        .commit_empty(&layer_surface)
        .expect("layer opacity commit");
    sess.wait_output_raw(
        1,
        &expected_argb_scene(0, 0, 64, 32, COL_L, 500),
        T,
        "layer mid blend",
    );
    assert!(c.protocol_error_full().is_none(), "layer opacity accepted");

    layer_object.set_opacity(0.75);
    let _ = c
        .commit_empty(&layer_surface)
        .expect("layer state-only opacity update");
    let opacity = scale_opacity(1000, hypr_factor(192));
    sess.wait_output_raw(
        1,
        &expected_argb_scene(0, 0, 64, 32, COL_L, opacity),
        T,
        "layer 0.75 blend",
    );
    layer_object.destroy();
    manager.destroy();
    c.flush().expect("flush");
    sess.quit();
}

#[test]
fn hyprland_surface_visible_region_some_null_copy_semantics_no_pixel_change() {
    let mut sess = start_session();
    let mut c = HClient::connect(&sess.socket_path).expect("connect client");
    let (main, _) = map_toplevel(&mut c, COL_A, WIN_W, WIN_H);
    let opaque = expected_argb_scene(0, 0, WIN_W, WIN_H, COL_A, 1000);
    sess.wait_output_raw(1, &opaque, T, "initial opaque");

    let manager = c.bind_manager().expect("bind manager");
    let object = c.create_object(&manager, &main.surface);

    // Copy semantics: destroy the wl_region immediately after the request.
    let region = c.create_region(&[(10, 10, 20, 20)]);
    object.set_visible_region(Some(&region));
    region.destroy();
    c.flush().expect("flush visible region");
    let _ = c.commit_empty(&main.surface).expect("region commit");
    c.pump(Duration::from_millis(40)).expect("pump region");
    assert!(
        c.protocol_error_full().is_none(),
        "visible region accepted after immediate destroy"
    );
    // The hint does not alter rendered pixels (drawing more is protocol-valid).
    let (_, _pixels) = sess.wait_output_raw(1, &opaque, T, "visible region keeps pixels");

    // Setting opacity still blends the whole surface, not only the hint region.
    object.set_opacity(0.5);
    let _ = c.commit_empty(&main.surface).expect("opacity with hint");
    let expected_mid = expected_argb_scene(0, 0, WIN_W, WIN_H, COL_A, 500);
    let (_, pixels) = sess.wait_output_raw(1, &expected_mid, T, "hint does not clip blend");
    assert_eq!(
        pixel_at(&pixels, 10, 10),
        [
            blend_channel(COL_A[0], BACKGROUND[0], 500),
            blend_channel(COL_A[1], BACKGROUND[1], 500),
            blend_channel(COL_A[2], BACKGROUND[2], 500),
            0xFF,
        ]
    );
    assert_eq!(
        pixel_at(&pixels, 150, 110),
        pixel_at(&pixels, 10, 10),
        "pixels outside the hint region still render"
    );

    // NULL clears the hint; over-limit region is accepted bounded without panic.
    object.set_visible_region(None);
    let _ = c.commit_empty(&main.surface).expect("clear region commit");
    let many: Vec<(i32, i32, i32, i32)> = (0..70).map(|i| (i, 0, 1, 1)).collect();
    let big = c.create_region(&many);
    object.set_visible_region(Some(&big));
    big.destroy();
    let _ = c
        .commit_empty(&main.surface)
        .expect("overflow region commit");
    c.pump(Duration::from_millis(40)).expect("pump null region");
    assert!(
        c.protocol_error_full().is_none(),
        "NULL and over-limit visible regions accepted"
    );
    object.destroy();
    manager.destroy();
    c.flush().expect("flush destroys");
    sess.quit();
}

#[test]
fn hyprland_surface_worker_sigkill_preserves_opacity() {
    let mut sess = start_session();
    let mut c = HClient::connect(&sess.socket_path).expect("connect client");
    let (main, _) = map_toplevel(&mut c, COL_A, WIN_W, WIN_H);
    let manager = c.bind_manager().expect("bind manager");
    let object = c.create_object(&manager, &main.surface);
    object.set_opacity(0.5);
    let _ = c.commit_empty(&main.surface).expect("opacity commit");
    let mid = expected_argb_scene(0, 0, WIN_W, WIN_H, COL_A, 500);
    sess.wait_output_raw(1, &mid, T, "initial mid opacity");

    let epoch = sess.epoch();
    let accepted_before = sess
        .status()
        .get("accepted_connections")
        .and_then(|v| v.parse::<u64>().ok())
        .expect("accepted_connections");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch + 1, T);
    sess.wait_output_raw(epoch + 1, &mid, T, "recovered mid opacity");
    assert_eq!(
        sess.status()
            .get("accepted_connections")
            .and_then(|v| v.parse::<u64>().ok()),
        Some(accepted_before),
        "worker replacement must not reconnect the surface client"
    );
    assert!(
        c.protocol_error_full().is_none(),
        "client remains connected"
    );
    object.destroy();
    manager.destroy();
    c.flush().expect("flush");
    sess.quit();
}

#[test]
fn hyprland_surface_locked_commit_hidden_retained_and_opacity_on_unlock() {
    let mut sess = start_session();
    let mut c = HClient::connect(&sess.socket_path).expect("connect client");
    let (main, _) = map_toplevel(&mut c, COL_A, WIN_W, WIN_H);
    let manager = c.bind_manager().expect("bind manager");
    let object = c.create_object(&manager, &main.surface);
    object.set_opacity(0.5);
    let _ = c.commit_empty(&main.surface).expect("initial opacity");
    sess.wait_output_raw(
        1,
        &expected_argb_scene(0, 0, WIN_W, WIN_H, COL_A, 500),
        T,
        "before lock",
    );

    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock client");
    lock.lock_and_commit(LOCK_COL, OUTPUT_WIDTH, OUTPUT_HEIGHT, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "locked"),
        T,
        "locked phase",
    );
    let lock_scene = expected_rect_scene(0, 0, OUTPUT_WIDTH, OUTPUT_HEIGHT, LOCK_COL, 1000);
    let (_, _pixels) = sess.wait_output_raw(1, &lock_scene, T, "lock scene visible");

    // Hidden client commit while locked retains new content/opacity but the
    // secure lock scene stays presented.
    object.set_opacity(0.25);
    let label = c
        .map_solid(&main.surface, COL_B, WIN_W, WIN_H, true)
        .expect("locked map B");
    c.pump_until(T, "locked commit callback", |s| {
        s.callbacks.contains(&label)
    })
    .expect("locked commit frame");
    sess.wait_output_raw(1, &lock_scene, T, "lock scene retained after hidden commit");
    let (_, pixels) = sess.read_output().expect("locked output");
    assert_eq!(pixel_at(&pixels, 10, 10), LOCK_COL);
    assert!(
        c.protocol_error_full().is_none(),
        "hidden locked commit accepted"
    );

    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked phase",
    );
    let expected = expected_argb_scene(0, 0, WIN_W, WIN_H, COL_B, 250);
    sess.wait_output_raw(1, &expected, T, "post-unlock opacity applied");
    object.destroy();
    manager.destroy();
    c.flush().expect("flush");
    sess.quit();
}

#[test]
fn hyprland_surface_wm_window_applies_opacity_exact_pixels() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut c = HClient::connect(&sess.socket_path).expect("connect client");
    let main = c.create_toplevel().expect("create toplevel");
    let label = c
        .map_solid(&main.surface, COL_A, OUTPUT_WIDTH, OUTPUT_HEIGHT, true)
        .expect("map WM solid");
    c.pump_until(T, "WM map callback", |s| s.callbacks.contains(&label))
        .expect("WM map frame");
    let opaque = expected_argb_scene(0, 0, OUTPUT_WIDTH, OUTPUT_HEIGHT, COL_A, 1000);
    sess.wait_output_raw(1, &opaque, T, "WM opaque window");

    let manager = c.bind_manager().expect("bind manager");
    let object = c.create_object(&manager, &main.surface);
    object.set_opacity(0.5);
    let _ = c.commit_empty(&main.surface).expect("WM opacity commit");
    let expected_mid = expected_argb_scene(0, 0, OUTPUT_WIDTH, OUTPUT_HEIGHT, COL_A, 500);
    sess.wait_output_raw(1, &expected_mid, T, "WM window mid opacity");
    assert!(c.protocol_error_full().is_none(), "WM opacity accepted");
    object.destroy();
    manager.destroy();
    c.flush().expect("flush");
    sess.quit();
}
