//! Default-suite tests for bounded real `wp_presentation` (v1,
//! presentation-time) authority support.
//!
//! Honest scope notes:
//! - `refresh`, `seq_hi`/`seq_lo` and `flags` are always zero: Pikes has no
//!   vblank/refresh-counter/hardware-scanout model and makes no vsync,
//!   hardware-clock, hardware-completion or zero-copy claim.
//! - `sync_output` events come from the client's bound `wl_output` instances
//!   snapshotted when feedback is requested; only instances still alive at
//!   completion receive `sync_output`.
//! - Presenting feedback is delivered only from the worker's real
//!   presentation-ack evidence (`CompleteCallbacks`). Commits rejected/retained
//!   while locked, hidden-workspace commits, destroyed surfaces and over-limit
//!   feedback objects receive `discarded`; disconnect removes state silently.

mod common;

use std::collections::BTreeMap;
use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::time::{Duration, Instant};

use common::{make_memfd, solid_pixels, LockFixtureClient, SessionProc};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::process::Signal;
use rustix::time::{clock_gettime, ClockId};
use wayland_client::globals::{registry_queue_init, GlobalList, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_output, wl_registry, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
use wayland_protocols::wp::presentation_time::client::wp_presentation::{self, WpPresentation};
use wayland_protocols::wp::presentation_time::client::wp_presentation_feedback::{
    self, WpPresentationFeedback,
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

const T: Duration = Duration::from_secs(10);
const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
const COL_LOCK: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];

fn monotonic_ns() -> u128 {
    let ts = clock_gettime(ClockId::Monotonic);
    (ts.tv_sec as u128) * 1_000_000_000 + (ts.tv_nsec as u128)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Presented {
    tv_sec_hi: u32,
    tv_sec_lo: u32,
    tv_nsec: u32,
    refresh: u32,
    seq_hi: u32,
    seq_lo: u32,
    flags: u32,
}

impl Presented {
    fn nanos(&self) -> u128 {
        let secs = (u128::from(self.tv_sec_hi) << 32) | u128::from(self.tv_sec_lo);
        secs * 1_000_000_000 + u128::from(self.tv_nsec)
    }
}

#[derive(Clone, Default, Debug)]
struct FbEvents {
    sync_outputs: Vec<u32>,
    presented: Vec<Presented>,
    discarded: u32,
    order: Vec<&'static str>,
}

#[derive(Default)]
struct PState {
    configured: bool,
    clock_ids: Vec<u32>,
    feedbacks: BTreeMap<u32, FbEvents>,
    callbacks: Vec<u64>,
    released: u64,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for PState {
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

impl Dispatch<wl_buffer::WlBuffer, ()> for PState {
    fn event(
        state: &mut Self,
        _proxy: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_buffer::Event::Release) {
            state.released += 1;
        }
    }
}

impl Dispatch<wl_callback::WlCallback, u64> for PState {
    fn event(
        state: &mut Self,
        _proxy: &wl_callback::WlCallback,
        _event: wl_callback::Event,
        data: &u64,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        state.callbacks.push(*data);
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for PState {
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

impl Dispatch<xdg_surface::XdgSurface, ()> for PState {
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

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for PState {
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

impl Dispatch<WpPresentation, ()> for PState {
    fn event(
        state: &mut Self,
        _presentation: &WpPresentation,
        event: wp_presentation::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wp_presentation::Event::ClockId { clk_id } = event {
            state.clock_ids.push(clk_id);
        }
    }
}

impl Dispatch<WpPresentationFeedback, u32> for PState {
    fn event(
        state: &mut Self,
        _feedback: &WpPresentationFeedback,
        event: wp_presentation_feedback::Event,
        label: &u32,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let fb = state.feedbacks.entry(*label).or_default();
        match event {
            wp_presentation_feedback::Event::SyncOutput { output } => {
                fb.order.push("sync_output");
                fb.sync_outputs.push(output.id().protocol_id());
            }
            wp_presentation_feedback::Event::Presented {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
                refresh,
                seq_hi,
                seq_lo,
                flags,
            } => {
                fb.order.push("presented");
                let flags = match flags {
                    WEnum::Value(value) => value.bits(),
                    WEnum::Unknown(raw) => raw,
                };
                fb.presented.push(Presented {
                    tv_sec_hi,
                    tv_sec_lo,
                    tv_nsec,
                    refresh,
                    seq_hi,
                    seq_lo,
                    flags,
                });
            }
            wp_presentation_feedback::Event::Discarded => {
                fb.order.push("discarded");
                fb.discarded += 1;
            }
            _ => fb.order.push("other"),
        }
    }
}

delegate_noop!(PState: ignore wl_compositor::WlCompositor);
delegate_noop!(PState: ignore wl_shm::WlShm);
delegate_noop!(PState: ignore wl_shm_pool::WlShmPool);
delegate_noop!(PState: ignore wl_surface::WlSurface);
delegate_noop!(PState: ignore wl_output::WlOutput);

struct PClient {
    conn: Connection,
    queue: EventQueue<PState>,
    state: PState,
    qh: QueueHandle<PState>,
    globals: GlobalList,
    compositor: wl_compositor::WlCompositor,
    shm: wl_shm::WlShm,
    file: File,
    pool: wl_shm_pool::WlShmPool,
    surface: wl_surface::WlSurface,
    xdg_surface: xdg_surface::XdgSurface,
    toplevel: xdg_toplevel::XdgToplevel,
    buffers: Vec<wl_buffer::WlBuffer>,
    managers: Vec<WpPresentation>,
    feedback_proxies: Vec<WpPresentationFeedback>,
    outputs: Vec<wl_output::WlOutput>,
    next_frame: u64,
}

impl PClient {
    fn connect(socket_path: &Path, with_output: bool) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, queue) =
            registry_queue_init::<PState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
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
        toplevel.set_title("pikes-presentation-fixture".to_string());
        toplevel.set_app_id("pikes.presentation.fixture".to_string());
        surface.commit();
        let width = pikes::core::OUTPUT_WIDTH;
        let height = pikes::core::OUTPUT_HEIGHT;
        let size = u64::from(width) * u64::from(height) * 4;
        let file = make_memfd("pikes-presentation-client-shm", size);
        let pool = shm.create_pool(file.as_fd(), size as i32, &qh, ());
        let mut client = Self {
            conn,
            queue,
            state: PState::default(),
            qh,
            globals,
            compositor,
            shm,
            file,
            pool,
            surface,
            xdg_surface,
            toplevel,
            buffers: Vec::new(),
            managers: Vec::new(),
            feedback_proxies: Vec::new(),
            outputs: Vec::new(),
            next_frame: 0,
        };
        client.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        client.pump_until(T, "initial xdg configure", |s| s.configured)?;
        if with_output {
            client.bind_output()?;
        }
        Ok(client)
    }

    fn advertised_global_version(&self, interface: &str) -> Option<u32> {
        self.globals.contents().with_list(|list| {
            list.iter()
                .find(|global| global.interface == interface)
                .map(|global| global.version)
        })
    }

    fn bind_output(&mut self) -> Result<u32, String> {
        let output: wl_output::WlOutput = self
            .globals
            .bind(&self.qh, 1..=4, ())
            .map_err(|e| format!("bind wl_output: {e:?}"))?;
        let id = output.id().protocol_id();
        self.outputs.push(output);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok(id)
    }

    fn output_ids(&self) -> Vec<u32> {
        self.outputs
            .iter()
            .map(|output| output.id().protocol_id())
            .collect()
    }

    fn bind_presentation(&mut self, version: u32) -> Result<usize, String> {
        let manager: WpPresentation = self
            .globals
            .bind(&self.qh, 1..=version, ())
            .map_err(|e| format!("bind wp_presentation v{version}: {e:?}"))?;
        self.managers.push(manager);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok(self.managers.len() - 1)
    }

    fn destroy_presentation(&mut self, index: usize) -> Result<(), String> {
        let manager = self.managers.remove(index);
        manager.destroy();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn request_feedback(
        &mut self,
        manager: usize,
        surface: &wl_surface::WlSurface,
        label: u32,
    ) -> Result<(), String> {
        let manager = self
            .managers
            .get(manager)
            .cloned()
            .ok_or_else(|| format!("presentation manager {manager} missing"))?;
        let feedback = manager.feedback(surface, &self.qh, label);
        self.feedback_proxies.push(feedback);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn request_feedback_main(&mut self, manager: usize, label: u32) -> Result<(), String> {
        let surface = self.surface.clone();
        self.request_feedback(manager, &surface, label)
    }

    fn create_surface(&mut self) -> wl_surface::WlSurface {
        self.compositor.create_surface(&self.qh, ())
    }

    fn write_solid(&self, color: [u8; 4], width: u32, height: u32) -> Result<(), String> {
        let pixels = solid_pixels(color, width, height);
        self.file
            .write_all_at(&pixels, 0)
            .map_err(|e| format!("write solid: {e}"))
    }

    /// Attach and commit a fresh solid buffer on the main surface, optionally
    /// with a frame callback.
    fn commit_solid(
        &mut self,
        color: [u8; 4],
        width: u32,
        height: u32,
        with_callback: bool,
    ) -> Result<Option<u64>, String> {
        self.write_solid(color, width, height)?;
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
        let callback = if with_callback {
            let label = self.next_frame;
            self.next_frame += 1;
            let _ = self.surface.frame(&self.qh, label);
            Some(label)
        } else {
            None
        };
        self.surface.attach(Some(&buffer), 0, 0);
        self.surface.damage(0, 0, width as i32, height as i32);
        self.surface.commit();
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok(callback)
    }

    fn map_solid(&mut self, color: [u8; 4], width: u32, height: u32) -> Result<(), String> {
        let _ = self.commit_solid(color, width, height, true)?;
        Ok(())
    }

    fn feedback(&self, label: u32) -> FbEvents {
        self.state
            .feedbacks
            .get(&label)
            .cloned()
            .unwrap_or_default()
    }

    fn pump_step(&mut self, timeout: Duration) -> Result<bool, String> {
        self.queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| format!("dispatch: {e:?}"))?;
        let Some(guard) = self.queue.prepare_read() else {
            return Ok(false);
        };
        let fd = guard.connection_fd();
        let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
        let ts = Timespec {
            tv_sec: timeout.as_secs() as i64,
            tv_nsec: timeout.subsec_nanos() as i64,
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
        self.queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| format!("dispatch: {e:?}"))?;
        Ok(ready)
    }

    fn pump(&mut self, timeout: Duration) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let step = remaining.min(Duration::from_millis(5));
            self.pump_step(step)?;
        }
        Ok(())
    }

    fn pump_until<F: FnMut(&PState) -> bool>(
        &mut self,
        timeout: Duration,
        what: &str,
        mut pred: F,
    ) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        loop {
            if self.queue.dispatch_pending(&mut self.state).is_err() {
                break;
            }
            if pred(&self.state) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "timeout waiting for {what}; feedbacks={:?} clock_ids={:?}",
                    self.state.feedbacks, self.state.clock_ids
                ));
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            self.pump_step(remaining.min(Duration::from_millis(5)))?;
        }
        Err(format!("dispatch error while waiting for {what}"))
    }

    fn wait_feedback(
        &mut self,
        label: u32,
        timeout: Duration,
        what: &str,
    ) -> Result<FbEvents, String> {
        self.pump_until(timeout, what, |s| {
            s.feedbacks
                .get(&label)
                .is_some_and(|fb| !fb.presented.is_empty() || fb.discarded > 0)
        })?;
        Ok(self.feedback(label))
    }

    fn wait_feedback_count(
        &mut self,
        label: u32,
        presented: usize,
        discarded: u32,
        timeout: Duration,
        what: &str,
    ) -> Result<(), String> {
        self.pump_until(timeout, what, |s| {
            s.feedbacks
                .get(&label)
                .is_some_and(|fb| fb.presented.len() >= presented && fb.discarded >= discarded)
        })
    }

    fn wait_clock_id(&mut self, count: usize, timeout: Duration) -> Result<(), String> {
        self.pump_until(timeout, "clock_id", |s| s.clock_ids.len() >= count)
    }

    fn wait_callback(&mut self, label: u64, timeout: Duration) -> Result<(), String> {
        self.pump_until(timeout, "frame callback", |s| s.callbacks.contains(&label))
    }

    fn protocol_error_detail(&self) -> Option<(u32, String)> {
        self.conn.protocol_error().map(|e| (e.code, e.message))
    }
}

fn start_session() -> SessionProc {
    let sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    sess
}

fn start_wm() -> SessionProc {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    sess
}

#[test]
fn presentation_global_binds_v1_clock_id_destroy_and_rebind() {
    let mut sess = start_session();
    let mut a = PClient::connect(&sess.socket_path, true).expect("connect client");
    assert_eq!(
        a.advertised_global_version("wp_presentation"),
        Some(1),
        "wp_presentation must be advertised at version 1"
    );
    let m = a.bind_presentation(1).expect("bind v1 presentation");
    a.wait_clock_id(1, T).expect("clock_id event");
    assert_eq!(a.state.clock_ids[0], 1, "CLOCK_MONOTONIC clock id");

    // Manager destroy is a valid no-op and existing feedback objects remain
    // valid: request feedback, destroy the manager, then commit.
    a.request_feedback_main(m, 0)
        .expect("feedback before destroy");
    a.destroy_presentation(m)
        .expect("destroy presentation manager");
    a.map_solid(COL_A, 160, 120).expect("map window");
    let fb = a
        .wait_feedback(0, T, "presented after manager destroy")
        .expect("feedback event");
    assert_eq!(fb.presented.len(), 1, "feedback survives manager destroy");
    assert_eq!(fb.discarded, 0);
    a.pump(Duration::from_millis(40)).expect("pump");
    assert_eq!(a.feedback(0).presented.len(), 1, "no duplicate presented");
    assert!(
        a.protocol_error_detail().is_none(),
        "manager destroy must not raise a protocol error"
    );

    // Rebinding works and sends clock_id again on the new bind.
    let m2 = a.bind_presentation(1).expect("rebind presentation");
    a.wait_clock_id(2, T).expect("clock_id on rebind");
    assert_eq!(a.state.clock_ids, vec![1, 1]);
    a.request_feedback_main(m2, 1)
        .expect("feedback after rebind");
    a.commit_solid(COL_B, 160, 120, false)
        .expect("commit second frame");
    let fb = a
        .wait_feedback(1, T, "presented after rebind")
        .expect("feedback event");
    assert_eq!(fb.presented.len(), 1);
    assert_eq!(fb.discarded, 0);
    assert!(a.protocol_error_detail().is_none(), "no protocol error");
    sess.quit();
}

#[test]
fn presentation_basic_presented_sync_output_and_monotonic_timestamp() {
    let mut sess = start_session();
    let mut a = PClient::connect(&sess.socket_path, true).expect("connect client");
    let output_id = a.output_ids()[0];
    let m = a.bind_presentation(1).expect("bind presentation");
    a.wait_clock_id(1, T).expect("clock_id");

    // Establish the mapped window first so the next buffer commit is a normal
    // accepted content update.
    a.request_feedback_main(m, 0).expect("initial feedback");
    a.map_solid(COL_A, 160, 120).expect("map window");
    let first = a.wait_feedback(0, T, "initial presented").expect("initial");
    assert_eq!(first.presented.len(), 1);
    assert_eq!(first.discarded, 0);

    a.request_feedback_main(m, 1).expect("request feedback");
    let before = monotonic_ns();
    a.commit_solid(COL_B, 160, 120, false)
        .expect("commit frame");
    let fb = a.wait_feedback(1, T, "presented").expect("feedback");
    let after = monotonic_ns();
    assert_eq!(fb.discarded, 0, "no discarded event");
    assert_eq!(fb.presented.len(), 1, "exactly one presented event");
    assert_eq!(
        fb.sync_outputs,
        vec![output_id],
        "sync_output for the bound output"
    );
    assert_eq!(
        fb.order,
        vec!["sync_output", "presented"],
        "sync_output precedes presented"
    );
    let p = &fb.presented[0];
    assert_eq!(p.refresh, 0, "no refresh model");
    assert_eq!((p.seq_hi, p.seq_lo), (0, 0), "no vblank counter");
    assert_eq!(p.flags, 0, "no vsync/hw/zero-copy flags");
    assert!(p.tv_nsec < 1_000_000_000, "valid nsec");
    let stamp = p.nanos();
    assert!(
        stamp >= before && stamp <= after,
        "presentation timestamp {stamp} must lie inside the CLOCK_MONOTONIC window [{before}, {after}]"
    );
    a.pump(Duration::from_millis(40)).expect("pump");
    assert_eq!(a.feedback(1).presented.len(), 1, "exactly once");
    assert!(a.protocol_error_detail().is_none(), "no protocol error");
    sess.quit();
}

#[test]
fn presentation_multiple_feedback_objects_same_commit_share_presented() {
    let mut sess = start_session();
    let mut a = PClient::connect(&sess.socket_path, true).expect("connect client");
    let m = a.bind_presentation(1).expect("bind presentation");
    a.request_feedback_main(m, 0).expect("initial feedback");
    a.map_solid(COL_A, 160, 120).expect("map window");
    a.wait_feedback(0, T, "initial presented").expect("initial");

    a.request_feedback_main(m, 1).expect("feedback 1");
    a.request_feedback_main(m, 2).expect("feedback 2");
    a.request_feedback_main(m, 3).expect("feedback 3");
    a.commit_solid(COL_B, 160, 120, false)
        .expect("commit frame");
    let one = a.wait_feedback(1, T, "fb1").expect("fb1");
    let two = a.wait_feedback(2, T, "fb2").expect("fb2");
    let three = a.wait_feedback(3, T, "fb3").expect("fb3");
    for fb in [&one, &two, &three] {
        assert_eq!(fb.presented.len(), 1);
        assert_eq!(fb.discarded, 0);
    }
    assert_eq!(one.presented[0], two.presented[0], "same presented values");
    assert_eq!(
        two.presented[0], three.presented[0],
        "same presented values"
    );
    sess.quit();
}

#[test]
fn presentation_output_snapshot_no_output_and_multiple_bound_instances() {
    let mut sess = start_session();
    // No bound output: no sync_output, presented still delivered.
    let mut no_output = PClient::connect(&sess.socket_path, false).expect("connect no output");
    let m0 = no_output.bind_presentation(1).expect("bind");
    no_output.request_feedback_main(m0, 0).expect("feedback");
    no_output.map_solid(COL_A, 160, 120).expect("map window");
    let fb = no_output
        .wait_feedback(0, T, "presented without output")
        .expect("feedback");
    assert_eq!(fb.presented.len(), 1);
    assert!(
        fb.sync_outputs.is_empty(),
        "no sync_output without bound output"
    );
    assert_eq!(fb.order, vec!["presented"]);
    drop(no_output);

    // Two bound output instances receive sync_output each.
    let mut client = PClient::connect(&sess.socket_path, true).expect("connect multi output");
    let first_id = client.output_ids()[0];
    let second_id = client.bind_output().expect("second output bind");
    assert_ne!(first_id, second_id);
    let m = client.bind_presentation(1).expect("bind");
    client.request_feedback_main(m, 0).expect("feedback 0");
    client.map_solid(COL_B, 160, 120).expect("map window");
    client.wait_feedback(0, T, "map presented").expect("map");
    client.request_feedback_main(m, 1).expect("feedback 1");
    client.commit_solid(COL_A, 160, 120, false).expect("commit");
    let fb = client
        .wait_feedback(1, T, "multi output presented")
        .expect("feedback");
    assert_eq!(fb.presented.len(), 1);
    assert_eq!(
        fb.sync_outputs.len(),
        2,
        "sync_output per live bound output instance"
    );
    let mut got = fb.sync_outputs.clone();
    got.sort_unstable();
    let mut want = vec![first_id, second_id];
    want.sort_unstable();
    assert_eq!(got, want);
    assert_eq!(fb.order, vec!["sync_output", "sync_output", "presented"]);
    sess.quit();
}

#[test]
fn presentation_feedback_without_frame_callback_and_with_callbacks() {
    let mut sess = start_session();
    let mut a = PClient::connect(&sess.socket_path, true).expect("connect client");
    let m = a.bind_presentation(1).expect("bind");
    a.request_feedback_main(m, 0).expect("feedback 0");
    a.map_solid(COL_A, 160, 120).expect("map window");
    a.wait_feedback(0, T, "map presented").expect("map");

    // Feedback without a wl_callback frame callback still yields exactly one
    // presented event (callback_pending includes pending feedback).
    a.request_feedback_main(m, 1).expect("feedback 1");
    a.commit_solid(COL_B, 160, 120, false)
        .expect("commit without callback");
    let fb = a
        .wait_feedback(1, T, "feedback-only presented")
        .expect("feedback");
    assert_eq!(fb.presented.len(), 1);
    assert_eq!(fb.discarded, 0);
    a.pump(Duration::from_millis(40)).expect("pump");
    assert_eq!(a.feedback(1).presented.len(), 1, "exactly once");

    // Frame callbacks and feedback on the same commit both complete.
    a.request_feedback_main(m, 2).expect("feedback 2");
    let callback = a
        .commit_solid(COL_A, 160, 120, true)
        .expect("commit with callback")
        .expect("callback label");
    a.wait_callback(callback, T).expect("frame callback");
    let fb = a
        .wait_feedback(2, T, "callback+feedback presented")
        .expect("feedback");
    assert_eq!(fb.presented.len(), 1);
    assert_eq!(fb.discarded, 0);
    assert!(a.protocol_error_detail().is_none(), "no protocol error");
    sess.quit();
}

#[test]
fn presentation_locked_ordinary_commit_is_discarded() {
    let mut sess = start_session();
    let mut a = PClient::connect(&sess.socket_path, true).expect("connect client");
    let m = a.bind_presentation(1).expect("bind");
    a.request_feedback_main(m, 0).expect("initial feedback");
    a.map_solid(COL_A, 160, 120).expect("map window");
    a.wait_feedback(0, T, "initial presented").expect("initial");

    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("connect lock client");
    lock.lock_and_commit(COL_LOCK, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "locked"),
        T,
        "locked phase",
    );

    a.request_feedback_main(m, 1).expect("locked feedback");
    a.commit_solid(COL_B, 160, 120, true)
        .expect("commit while locked");
    let fb = a.wait_feedback(1, T, "locked discarded").expect("feedback");
    assert_eq!(fb.presented.len(), 0, "no presented claim while locked");
    assert_eq!(fb.discarded, 1, "locked commit feedback discarded");
    a.pump(Duration::from_millis(60)).expect("pump");
    assert_eq!(a.feedback(1).presented.len(), 0);
    assert_eq!(a.feedback(1).discarded, 1);
    assert!(a.protocol_error_detail().is_none(), "no protocol error");

    // After unlock the same connection presents feedback normally.
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked phase",
    );
    a.pump(Duration::from_millis(20)).expect("pump unlocked");
    a.request_feedback_main(m, 2).expect("post-unlock feedback");
    a.commit_solid(COL_A, 160, 120, false)
        .expect("post-unlock commit");
    let fb = a
        .wait_feedback(2, T, "post-unlock presented")
        .expect("feedback");
    assert_eq!(fb.presented.len(), 1);
    assert_eq!(fb.discarded, 0);
    sess.quit();
}

#[test]
fn presentation_hidden_wm_window_commit_is_discarded() {
    let mut sess = start_wm();
    let mut a = PClient::connect(&sess.socket_path, true).expect("connect client");
    let m = a.bind_presentation(1).expect("bind");
    a.request_feedback_main(m, 0).expect("initial feedback");
    a.map_solid(COL_A, 160, 120).expect("map window");
    a.wait_feedback(0, T, "visible presented").expect("visible");
    sess.wait_status(
        |s| s.get("wm_focus").is_some_and(|v| v != "-"),
        T,
        "wm window focused",
    );

    // Switch to empty workspace 2: the window is now on a hidden workspace.
    let response = sess.ctl("omarchy-workspace 2");
    assert!(response.starts_with("ok"), "switch workspace: {response}");
    sess.wait_status(
        |s| s.get("workspace").is_some_and(|v| v == "2"),
        T,
        "workspace 2",
    );

    a.request_feedback_main(m, 1).expect("hidden feedback");
    a.commit_solid(COL_B, 160, 120, false)
        .expect("hidden commit");
    let fb = a.wait_feedback(1, T, "hidden discarded").expect("feedback");
    assert_eq!(fb.presented.len(), 0, "hidden commit never presented");
    assert_eq!(fb.discarded, 1, "hidden commit feedback discarded");
    a.pump(Duration::from_millis(60)).expect("pump");
    assert_eq!(a.feedback(1).presented.len(), 0);
    assert_eq!(a.feedback(1).discarded, 1);
    assert!(a.protocol_error_detail().is_none(), "no protocol error");
    sess.quit();
}

#[test]
fn presentation_surface_destroy_discards_and_disconnect_is_silent() {
    let mut sess = start_session();
    let mut a = PClient::connect(&sess.socket_path, true).expect("connect a");
    let m = a.bind_presentation(1).expect("bind");
    a.request_feedback_main(m, 0).expect("map feedback");
    a.map_solid(COL_A, 160, 120).expect("map window");
    a.wait_feedback(0, T, "map presented").expect("map");

    // Surface destroyed before commit: pending feedback receives discarded.
    let temp = a.create_surface();
    a.request_feedback(m, &temp, 1).expect("temp feedback");
    temp.destroy();
    a.conn.flush().expect("flush surface destroy");
    let fb = a
        .wait_feedback(1, T, "destroy discarded")
        .expect("feedback");
    assert_eq!(fb.presented.len(), 0);
    assert_eq!(fb.discarded, 1, "destroyed surface feedback discarded");

    // Connection disconnect with pending feedback: no crash/leak, other client
    // remains healthy.
    let mut gone = PClient::connect(&sess.socket_path, true).expect("connect gone");
    let mg = gone.bind_presentation(1).expect("bind gone");
    gone.request_feedback_main(mg, 0)
        .expect("pending gone feedback");
    drop(gone);
    common::wait_until(
        || sess.status().get("phase").is_some_and(|v| v == "running"),
        T,
        "authority healthy after disconnect",
    )
    .expect("authority healthy");

    a.request_feedback_main(m, 2)
        .expect("post-disconnect feedback");
    a.commit_solid(COL_B, 160, 120, false)
        .expect("post-disconnect commit");
    let fb = a
        .wait_feedback(2, T, "post-disconnect presented")
        .expect("feedback");
    assert_eq!(fb.presented.len(), 1);
    assert_eq!(fb.discarded, 0);
    assert!(a.protocol_error_detail().is_none(), "no protocol error");
    sess.quit();
}

#[test]
fn presentation_feedback_bounds_discard_excess_and_existing_still_works() {
    let mut sess = start_session();
    let mut a = PClient::connect(&sess.socket_path, true).expect("connect client");
    let m = a.bind_presentation(1).expect("bind");
    a.request_feedback_main(m, 100).expect("map feedback");
    a.map_solid(COL_A, 160, 120).expect("map window");
    a.wait_feedback(100, T, "map presented").expect("map");

    // Per-connection cap is 16 live feedback objects: 17 pending requests on
    // one surface leave the 17th immediately discarded.
    for label in 0..16u32 {
        a.request_feedback_main(m, label)
            .expect("feedback within cap");
    }
    a.request_feedback_main(m, 16).expect("feedback over cap");
    a.pump(Duration::from_millis(60))
        .expect("pump over-cap discard");
    let overflow = a.feedback(16);
    assert_eq!(
        overflow.discarded, 1,
        "over-cap feedback immediately discarded"
    );
    assert_eq!(overflow.presented.len(), 0);
    for label in 0..16u32 {
        assert_eq!(
            a.feedback(label).discarded,
            0,
            "within-cap feedback {label} remains pending"
        );
    }

    a.commit_solid(COL_B, 160, 120, false).expect("commit");
    for label in 0..16u32 {
        let fb = a
            .wait_feedback(label, T, "bounded presented")
            .expect("bounded feedback");
        assert_eq!(fb.presented.len(), 1, "bounded feedback {label} presented");
        assert_eq!(fb.discarded, 0);
    }
    assert!(a.protocol_error_detail().is_none(), "no protocol error");
    sess.quit();
}

#[test]
fn presentation_survives_worker_replacement_and_completes_on_restore_ack() {
    let mut sess = start_session();
    let mut a = PClient::connect(&sess.socket_path, true).expect("connect client");
    let m = a.bind_presentation(1).expect("bind");
    a.request_feedback_main(m, 0).expect("map feedback");
    a.map_solid(COL_A, 160, 120).expect("map window");
    a.wait_feedback(0, T, "initial presented").expect("initial");

    // Replace the worker with one paused before its presentation completion.
    sess.arm_fault("before_completion_pause");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(2, T);
    a.pump(Duration::from_millis(40))
        .expect("pump after replacement");

    // Commit with feedback: the worker reaches the presentation boundary and
    // pauses before reporting completion.
    a.request_feedback_main(m, 1).expect("feedback 1");
    a.commit_solid(COL_B, 160, 120, false).expect("commit");
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "before_completion_pause marker");
    a.pump(Duration::from_millis(60)).expect("pump before kill");
    let pending = a.feedback(1);
    assert_eq!(pending.presented.len(), 0, "not presented before ack");
    assert_eq!(pending.discarded, 0, "not discarded while in flight");

    // Kill the paused worker with the feedback pending: the replacement
    // restores the committed scene; the restoration Hello ack covers the
    // commit and delivers presented exactly once (never a stale duplicate).
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(3, T);
    let fb = a
        .wait_feedback(1, T, "restoration presented")
        .expect("restoration feedback");
    assert_eq!(fb.presented.len(), 1, "presented once at restore ack");
    assert_eq!(fb.discarded, 0, "in-flight commit not discarded");
    a.pump(Duration::from_millis(80))
        .expect("pump post-restore");
    let after = a.feedback(1);
    assert_eq!(after.presented.len(), 1, "no duplicate presented");
    assert_eq!(after.discarded, 0, "no stale discarded");
    assert!(
        sess.status().get("stale_rejected").is_some(),
        "status remains readable"
    );

    // Subsequent commit on the original connection presents normally.
    a.request_feedback_main(m, 2).expect("feedback 2");
    a.commit_solid(COL_A, 160, 120, false).expect("commit 2");
    let fb = a
        .wait_feedback(2, T, "post-recovery presented")
        .expect("feedback");
    assert_eq!(fb.presented.len(), 1);
    assert_eq!(fb.discarded, 0);
    assert!(a.protocol_error_detail().is_none(), "no protocol error");
    sess.quit();
}
