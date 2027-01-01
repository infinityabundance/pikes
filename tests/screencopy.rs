//! Default-suite tests for bounded real `zwlr_screencopy_manager_v1`
//! (v1..=v3) authority support: global version, output and output-region
//! capture into real client wl_shm buffers through the replaceable software
//! worker, exact background/region pixels, buffer validation protocol errors,
//! `copy_with_damage` conservative damage, manager/frame destroy lifecycle,
//! client disconnect cleanup, concurrent frames, bounded frame limits,
//! fail-closed session lock and worker unavailable recovery.
//!
//! Honest scope notes:
//! - `overlay_cursor != 0` fails closed with `failed` (no cursor compositing
//!   exists in Pikes).
//! - `linux_dmabuf` is never advertised/sent; only wl_shm Xrgb8888 works.
//! - `copy_with_damage` is immediate and conservative (one full-frame damage
//!   event), never blocking for future damage.
//! - A foreign wl_buffer resource cannot be expressed across two Wayland client
//!   connections without fabricating an object id, and a client-destroyed
//!   wl_buffer proxy is inert client-side after destroy and cannot be serialized
//!   into a copy request. Same-owner validation is exercised by the
//!   invalid/mismatched buffer attribute wire cases; server-side resource loss is
//!   covered by the authority's `is_alive` check. A dead wl_output proxy is
//!   likewise client-side inert after release and cannot be sent deterministically
//!   in this harness, so it is covered by the code contract rather than a wire
//!   test.

mod common;

use std::collections::BTreeMap;
use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::time::{Duration, Instant};

use common::{
    expected_empty_output, expected_solid_scene, make_memfd, parse_layer_layout, wait_until,
    FixtureLayer, LayerFixtureClient, LockFixtureClient, SessionProc, SolidLayer,
};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::process::Signal;
use rustix::time::{clock_gettime, ClockId};
use wayland_client::globals::{registry_queue_init, GlobalList, GlobalListContents};
use wayland_client::protocol::{wl_buffer, wl_output, wl_registry, wl_shm, wl_shm_pool};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, QueueHandle, WEnum};
use wayland_protocols_wlr::screencopy::v1::client::zwlr_screencopy_frame_v1::{
    self, ZwlrScreencopyFrameV1,
};
use wayland_protocols_wlr::screencopy::v1::client::zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1;

const T: Duration = Duration::from_secs(10);
const OUT_W: u32 = 320;
const OUT_H: u32 = 240;

const COL_TOP: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_TOP2: [u8; 4] = [0x71, 0x82, 0x93, 0xFF];
const COL_OVERLAY: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
const ANCHOR_TOP_LEFT: u32 = 1 | 4;
const ANCHOR_BOTTOM_RIGHT: u32 = 2 | 8;

fn monotonic_ns() -> u128 {
    let ts = clock_gettime(ClockId::Monotonic);
    (ts.tv_sec as u128) * 1_000_000_000 + (ts.tv_nsec as u128)
}

#[derive(Default, Debug)]
struct FrameEvents {
    buffers: Vec<(WEnum<wl_shm::Format>, u32, u32, u32)>,
    buffer_done: u32,
    linux_dmabuf: u32,
    damages: Vec<(u32, u32, u32, u32)>,
    flags: Vec<u32>,
    ready: Vec<(u32, u32, u32)>,
    failed: u32,
    order: Vec<&'static str>,
}

#[derive(Default)]
struct ScState {
    frames: BTreeMap<usize, FrameEvents>,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for ScState {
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

impl Dispatch<ZwlrScreencopyFrameV1, usize> for ScState {
    fn event(
        state: &mut Self,
        _proxy: &ZwlrScreencopyFrameV1,
        event: zwlr_screencopy_frame_v1::Event,
        data: &usize,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let frame = state.frames.entry(*data).or_default();
        match event {
            zwlr_screencopy_frame_v1::Event::Buffer {
                format,
                width,
                height,
                stride,
            } => {
                frame.order.push("buffer");
                frame.buffers.push((format, width, height, stride));
            }
            zwlr_screencopy_frame_v1::Event::BufferDone => {
                frame.order.push("buffer_done");
                frame.buffer_done += 1;
            }
            zwlr_screencopy_frame_v1::Event::LinuxDmabuf { .. } => {
                frame.order.push("linux_dmabuf");
                frame.linux_dmabuf += 1;
            }
            zwlr_screencopy_frame_v1::Event::Flags { flags } => {
                frame.order.push("flags");
                let bits = match flags {
                    WEnum::Value(value) => value.bits(),
                    WEnum::Unknown(raw) => raw,
                };
                frame.flags.push(bits);
            }
            zwlr_screencopy_frame_v1::Event::Damage {
                x,
                y,
                width,
                height,
            } => {
                frame.order.push("damage");
                frame.damages.push((x, y, width, height));
            }
            zwlr_screencopy_frame_v1::Event::Ready {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
            } => {
                frame.order.push("ready");
                frame.ready.push((tv_sec_hi, tv_sec_lo, tv_nsec));
            }
            zwlr_screencopy_frame_v1::Event::Failed => {
                frame.order.push("failed");
                frame.failed += 1;
            }
            _ => frame.order.push("other"),
        }
    }
}

delegate_noop!(ScState: ignore wl_shm::WlShm);
delegate_noop!(ScState: ignore wl_shm_pool::WlShmPool);
delegate_noop!(ScState: ignore wl_buffer::WlBuffer);
delegate_noop!(ScState: ignore wl_output::WlOutput);
delegate_noop!(ScState: ignore ZwlrScreencopyManagerV1);

struct ScBuffer {
    file: File,
    buffer: wl_buffer::WlBuffer,
    _pool: wl_shm_pool::WlShmPool,
}

struct ScClient {
    conn: Connection,
    queue: EventQueue<ScState>,
    state: ScState,
    qh: QueueHandle<ScState>,
    globals: GlobalList,
    shm: wl_shm::WlShm,
    output: wl_output::WlOutput,
    managers: Vec<ZwlrScreencopyManagerV1>,
    frames: Vec<ZwlrScreencopyFrameV1>,
}

impl ScClient {
    fn connect(socket_path: &std::path::Path) -> Result<Self, String> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path)
            .map_err(|e| format!("connect: {e}"))?;
        let conn = Connection::from_socket(stream).map_err(|e| format!("from_socket: {e:?}"))?;
        let (globals, queue) =
            registry_queue_init::<ScState>(&conn).map_err(|e| format!("globals: {e:?}"))?;
        let qh = queue.handle();
        let shm: wl_shm::WlShm = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("bind shm: {e:?}"))?;
        let output: wl_output::WlOutput = globals
            .bind(&qh, 1..=4, ())
            .map_err(|e| format!("bind wl_output: {e:?}"))?;
        conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok(Self {
            conn,
            queue,
            state: ScState::default(),
            qh,
            globals,
            shm,
            output,
            managers: Vec::new(),
            frames: Vec::new(),
        })
    }

    fn advertised_global_version(&self, interface: &str) -> Option<u32> {
        self.globals.contents().with_list(|list| {
            list.iter()
                .find(|global| global.interface == interface)
                .map(|global| global.version)
        })
    }

    fn bind_manager(&mut self, version: u32) -> Result<usize, String> {
        let manager: ZwlrScreencopyManagerV1 = self
            .globals
            .bind(&self.qh, 1..=version, ())
            .map_err(|e| format!("bind screencopy manager v{version}: {e:?}"))?;
        self.managers.push(manager);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok(self.managers.len() - 1)
    }

    fn destroy_manager(&mut self, index: usize) -> Result<(), String> {
        if let Some(manager) = self.managers.get(index) {
            manager.destroy();
        }
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn capture_output(&mut self, manager: usize, overlay_cursor: i32, label: usize) -> usize {
        let manager = self.managers[manager].clone();
        let frame = manager.capture_output(overlay_cursor, &self.output, &self.qh, label);
        self.frames.push(frame);
        let _ = self.conn.flush();
        label
    }

    #[allow(clippy::too_many_arguments)]
    fn capture_region(
        &mut self,
        manager: usize,
        overlay_cursor: i32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        label: usize,
    ) -> usize {
        let manager = self.managers[manager].clone();
        let frame = manager.capture_output_region(
            overlay_cursor,
            &self.output,
            x,
            y,
            width,
            height,
            &self.qh,
            label,
        );
        self.frames.push(frame);
        let _ = self.conn.flush();
        label
    }

    fn create_buffer(
        &mut self,
        width: u32,
        height: u32,
        stride: u32,
        format: wl_shm::Format,
    ) -> Result<ScBuffer, String> {
        self.create_buffer_with_offset(width, height, stride, format, 0)
    }

    fn create_buffer_with_offset(
        &mut self,
        width: u32,
        height: u32,
        stride: u32,
        format: wl_shm::Format,
        offset: i32,
    ) -> Result<ScBuffer, String> {
        let size = (offset.max(0) as u64)
            .checked_add(u64::from(stride).saturating_mul(u64::from(height)))
            .ok_or_else(|| "buffer size overflow".to_string())?;
        let file = make_memfd("pikes-screencopy-client", size);
        let pool = self
            .shm
            .create_pool(file.as_fd(), size as i32, &self.qh, ());
        let buffer = pool.create_buffer(
            offset,
            width as i32,
            height as i32,
            stride as i32,
            format,
            &self.qh,
            (),
        );
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))?;
        Ok(ScBuffer {
            file,
            buffer,
            _pool: pool,
        })
    }

    fn copy(&self, frame: &ZwlrScreencopyFrameV1, buffer: &ScBuffer) -> Result<(), String> {
        frame.copy(&buffer.buffer);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn copy_with_damage(
        &self,
        frame: &ZwlrScreencopyFrameV1,
        buffer: &ScBuffer,
    ) -> Result<(), String> {
        frame.copy_with_damage(&buffer.buffer);
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn frame(&self, index: usize) -> &ZwlrScreencopyFrameV1 {
        &self.frames[index]
    }

    fn destroy_frame(&mut self, index: usize) -> Result<(), String> {
        if let Some(frame) = self.frames.get(index) {
            frame.destroy();
        }
        self.conn.flush().map_err(|e| format!("flush: {e:?}"))
    }

    fn frame_events(&self, label: usize) -> &FrameEvents {
        self.state
            .frames
            .get(&label)
            .expect("frame events recorded")
    }

    fn wait_until<F>(
        &mut self,
        timeout: Duration,
        what: &str,
        mut condition: F,
    ) -> Result<(), String>
    where
        F: FnMut(&ScState) -> bool,
    {
        let deadline = Instant::now() + timeout;
        loop {
            self.queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| format!("dispatch: {e:?}"))?;
            if condition(&self.state) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!("timeout waiting for {what}"));
            }
            let ms = deadline
                .saturating_duration_since(Instant::now())
                .as_millis()
                .min(10) as i64;
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: ms.max(1) * 1_000_000,
            };
            let Some(guard) = self.queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut pfds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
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

    fn wait_buffer_event(&mut self, label: usize, version: u32) -> Result<(), String> {
        self.wait_until(T, "screencopy buffer event", |s| {
            s.frames.get(&label).is_some_and(|frame| {
                if frame.failed > 0 {
                    return true;
                }
                !frame.buffers.is_empty() && (version < 3 || frame.buffer_done > 0)
            })
        })
    }

    fn wait_done(&mut self, label: usize) -> Result<(), String> {
        self.wait_until(T, "screencopy ready/failed", |s| {
            s.frames
                .get(&label)
                .is_some_and(|frame| !frame.ready.is_empty() || frame.failed > 0)
        })
    }

    fn sync(&mut self) -> Result<(), String> {
        self.queue
            .roundtrip(&mut self.state)
            .map(|_| ())
            .map_err(|e| format!("roundtrip: {e:?}"))
    }

    fn protocol_error_detail(&self) -> Option<(u32, String)> {
        self.conn.protocol_error().map(|e| (e.code, e.message))
    }

    fn wait_protocol_error(&mut self, timeout: Duration) -> Option<(u32, String)> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(err) = self.protocol_error_detail() {
                return Some(err);
            }
            let _ = self.queue.dispatch_pending(&mut self.state);
            if let Some(err) = self.protocol_error_detail() {
                return Some(err);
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

fn read_pixels(buffer: &ScBuffer, width: u32, height: u32) -> Vec<u8> {
    let mut out = vec![0u8; (width as usize) * (height as usize) * 4];
    buffer
        .file
        .read_exact_at(&mut out, 0)
        .expect("read client shm pixels");
    out
}

fn crop(expected: &[u8], x: u32, y: u32, width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((width as usize) * (height as usize) * 4);
    for row in y..y + height {
        let start = ((row * OUT_W + x) * 4) as usize;
        let end = start + (width * 4) as usize;
        out.extend_from_slice(&expected[start..end]);
    }
    out
}

fn start_session() -> SessionProc {
    let sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    sess
}

fn map_layer(
    sess: &SessionProc,
    layer: FixtureLayer,
    anchor: u32,
    width: u32,
    height: u32,
    color: [u8; 4],
) -> LayerFixtureClient {
    let mut client =
        LayerFixtureClient::connect(&sess.socket_path, layer, "screencopy-test", false)
            .expect("connect layer fixture");
    client.set_anchor(anchor);
    client.set_size(width, height);
    client.set_exclusive_zone(0);
    client.set_keyboard_interactivity(0);
    client.handshake(T).expect("layer handshake");
    client
        .commit_solid(color, width, height, T)
        .expect("layer solid frame");
    client
}

struct Scene {
    expected: Vec<u8>,
    clients: Vec<LayerFixtureClient>,
}

impl Scene {
    /// Change the top layer content and leave the commit pending in the
    /// presentation worker (used with a recv-paused worker to hold a capture).
    fn commit_new_top(&mut self) -> Vec<u8> {
        self.clients[0]
            .begin_solid(COL_TOP2, 160, 120)
            .expect("trigger commit");
        expected_solid_scene(&[
            SolidLayer {
                x: 0,
                y: 0,
                tile_w: 160,
                tile_h: 120,
                src_w: 160,
                src_h: 120,
                color: COL_TOP2,
            },
            SolidLayer {
                x: 240,
                y: 180,
                tile_w: 80,
                tile_h: 60,
                src_w: 80,
                src_h: 60,
                color: COL_OVERLAY,
            },
        ])
    }
}

impl std::ops::Deref for Scene {
    type Target = Vec<u8>;

    fn deref(&self) -> &Vec<u8> {
        &self.expected
    }
}

impl PartialEq<Scene> for Vec<u8> {
    fn eq(&self, other: &Scene) -> bool {
        self == &other.expected
    }
}

impl std::fmt::Debug for Scene {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scene")
            .field("bytes", &self.expected.len())
            .finish()
    }
}

fn two_layer_scene(sess: &SessionProc) -> Scene {
    let top = map_layer(sess, FixtureLayer::Top, ANCHOR_TOP_LEFT, 160, 120, COL_TOP);
    let overlay = map_layer(
        sess,
        FixtureLayer::Overlay,
        ANCHOR_BOTTOM_RIGHT,
        80,
        60,
        COL_OVERLAY,
    );
    wait_until(
        || {
            parse_layer_layout(&sess.status())
                .is_ok_and(|layout| layout.len() == 2 && layout.iter().all(|entry| entry.mapped))
        },
        T,
        "two layer scene mapped",
    )
    .expect("layer scene mapped");
    let expected = expected_solid_scene(&[
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 160,
            tile_h: 120,
            src_w: 160,
            src_h: 120,
            color: COL_TOP,
        },
        SolidLayer {
            x: 240,
            y: 180,
            tile_w: 80,
            tile_h: 60,
            src_w: 80,
            src_h: 60,
            color: COL_OVERLAY,
        },
    ]);
    sess.wait_output_raw(1, &expected, T, "two layer scene output");
    Scene {
        expected,
        clients: vec![top, overlay],
    }
}

fn assert_xrgb_buffer(frame: &FrameEvents, width: u32, height: u32, version: u32) {
    assert_eq!(frame.failed, 0, "no failed event expected");
    assert_eq!(frame.linux_dmabuf, 0, "linux_dmabuf must never be sent");
    assert_eq!(frame.buffers.len(), 1, "one shm buffer event");
    let (format, w, h, stride) = frame.buffers[0].clone();
    assert!(
        matches!(format, WEnum::Value(wl_shm::Format::Xrgb8888)),
        "format={format:?}"
    );
    assert_eq!((w, h, stride), (width, height, width * 4));
    assert_eq!(frame.buffer_done, u32::from(version >= 3));
    if version >= 3 {
        assert_eq!(frame.order[0], "buffer");
        assert_eq!(frame.order[1], "buffer_done");
    }
}

#[test]
fn screencopy_advertises_v3_and_full_capture_matches_output_with_background() {
    let mut sess = start_session();
    // Empty scene: the captured output must be the presented background
    // (software::BACKGROUND), never transparent black.
    let background = expected_empty_output();
    sess.wait_output_raw(1, &background, T, "initial background output");

    let mut client = ScClient::connect(&sess.socket_path).expect("connect screencopy client");
    assert_eq!(
        client.advertised_global_version("zwlr_screencopy_manager_v1"),
        Some(3),
        "screencopy manager must be advertised at version 3"
    );
    let manager = client.bind_manager(3).expect("bind v3 manager");
    let label = client.capture_output(manager, 0, 0);
    client
        .wait_buffer_event(label, 3)
        .expect("buffer event and buffer_done");
    assert_xrgb_buffer(client.frame_events(label), OUT_W, OUT_H, 3);

    let buffer = client
        .create_buffer(OUT_W, OUT_H, OUT_W * 4, wl_shm::Format::Xrgb8888)
        .expect("shm buffer");
    let frame = client.frame(0).clone();
    let before = monotonic_ns();
    client.copy(&frame, &buffer).expect("copy");
    client.wait_done(label).expect("ready");
    let after = monotonic_ns();
    let events = client.frame_events(label);
    assert_eq!(events.failed, 0);
    assert_eq!(events.flags, vec![0], "upright output never y-inverted");
    assert_eq!(events.ready.len(), 1);
    let (hi, lo, nsec) = events.ready[0];
    assert!(nsec < 1_000_000_000, "tv_nsec={nsec}");
    let ready_ns = ((u128::from(hi) << 32) | u128::from(lo)) * 1_000_000_000 + u128::from(nsec);
    assert!(
        ready_ns >= before && ready_ns <= after,
        "ready timestamp must be a CLOCK_MONOTONIC sample in the copy window: {ready_ns} not in {before}..={after}"
    );
    assert_eq!(
        read_pixels(&buffer, OUT_W, OUT_H),
        background,
        "empty output capture must equal presented background"
    );
    assert_ne!(
        &background[..4],
        &[0, 0, 0, 0],
        "background fixture must not be transparent black"
    );
    client.sync().expect("sync after capture");
    client.destroy_frame(0).expect("destroy frame");
    sess.quit();
}

#[test]
fn screencopy_full_capture_matches_mapped_scene_pixels() {
    let mut sess = start_session();
    let expected = two_layer_scene(&sess);
    let mut client = ScClient::connect(&sess.socket_path).expect("connect screencopy client");
    let manager = client.bind_manager(3).expect("bind v3 manager");
    let label = client.capture_output(manager, 0, 0);
    client.wait_buffer_event(label, 3).expect("buffer event");
    assert_xrgb_buffer(client.frame_events(label), OUT_W, OUT_H, 3);
    let buffer = client
        .create_buffer(OUT_W, OUT_H, OUT_W * 4, wl_shm::Format::Xrgb8888)
        .expect("shm buffer");
    let frame = client.frame(0).clone();
    client.copy(&frame, &buffer).expect("copy");
    client.wait_done(label).expect("ready");
    assert_eq!(client.frame_events(label).ready.len(), 1);
    assert_eq!(read_pixels(&buffer, OUT_W, OUT_H), expected);
    client.sync().expect("sync");
    sess.quit();
}

#[test]
fn screencopy_v1_v2_events_and_copy_with_damage_conservative_damage() {
    let mut sess = start_session();
    let expected = two_layer_scene(&sess);

    // v1: buffer event only, no buffer_done (since 3).
    let mut v1 = ScClient::connect(&sess.socket_path).expect("connect v1 client");
    let manager1 = v1.bind_manager(1).expect("bind v1 manager");
    let label = v1.capture_output(manager1, 0, 0);
    v1.wait_buffer_event(label, 1).expect("v1 buffer event");
    assert_xrgb_buffer(v1.frame_events(label), OUT_W, OUT_H, 1);
    assert_eq!(v1.frame_events(label).buffer_done, 0);
    let buffer = v1
        .create_buffer(OUT_W, OUT_H, OUT_W * 4, wl_shm::Format::Xrgb8888)
        .expect("v1 buffer");
    let frame = v1.frame(0).clone();
    v1.copy(&frame, &buffer).expect("v1 copy");
    v1.wait_done(label).expect("v1 ready");
    assert_eq!(read_pixels(&buffer, OUT_W, OUT_H), expected);
    v1.sync().expect("v1 sync");

    // v2: still no buffer_done, copy_with_damage (since 2) is immediate and
    // conservative: full-frame damage(0,0,w,h) before flags/ready.
    let mut v2 = ScClient::connect(&sess.socket_path).expect("connect v2 client");
    let manager2 = v2.bind_manager(2).expect("bind v2 manager");
    let label = v2.capture_output(manager2, 0, 0);
    v2.wait_buffer_event(label, 2).expect("v2 buffer event");
    assert_xrgb_buffer(v2.frame_events(label), OUT_W, OUT_H, 2);
    assert_eq!(v2.frame_events(label).buffer_done, 0);
    let buffer = v2
        .create_buffer(OUT_W, OUT_H, OUT_W * 4, wl_shm::Format::Xrgb8888)
        .expect("v2 buffer");
    let frame = v2.frame(0).clone();
    v2.copy_with_damage(&frame, &buffer)
        .expect("v2 copy_with_damage");
    v2.wait_done(label).expect("v2 ready");
    let events = v2.frame_events(label);
    assert_eq!(events.failed, 0);
    assert_eq!(events.damages, vec![(0, 0, OUT_W, OUT_H)]);
    let damage_pos = events.order.iter().position(|e| *e == "damage").unwrap();
    let flags_pos = events.order.iter().position(|e| *e == "flags").unwrap();
    let ready_pos = events.order.iter().position(|e| *e == "ready").unwrap();
    assert!(damage_pos < ready_pos && flags_pos < ready_pos);
    assert_eq!(read_pixels(&buffer, OUT_W, OUT_H), expected);
    v2.sync().expect("v2 sync");
    sess.quit();
}

#[test]
fn screencopy_region_offsets_clipping_and_invalid_regions() {
    let mut sess = start_session();
    let expected = two_layer_scene(&sess);
    let mut client = ScClient::connect(&sess.socket_path).expect("connect client");
    let manager = client.bind_manager(3).expect("bind v3 manager");

    // Interior region crossing the top layer's right/bottom edges, the
    // overlay layer's corner and uncovered background.
    let label = client.capture_region(manager, 0, 120, 100, 200, 120, 0);
    client.wait_buffer_event(label, 3).expect("region buffer");
    assert_xrgb_buffer(client.frame_events(label), 200, 120, 3);
    let buffer = client
        .create_buffer(200, 120, 200 * 4, wl_shm::Format::Xrgb8888)
        .expect("region buffer");
    let frame = client.frame(0).clone();
    client.copy(&frame, &buffer).expect("copy region");
    client.wait_done(label).expect("region ready");
    assert_eq!(
        read_pixels(&buffer, 200, 120),
        crop(&expected, 120, 100, 200, 120)
    );

    // Region clipped at top/left output edges.
    let label = client.capture_region(manager, 0, -20, -10, 100, 80, 1);
    client.wait_buffer_event(label, 3).expect("clip buffer");
    assert_xrgb_buffer(client.frame_events(label), 80, 70, 3);
    let buffer = client
        .create_buffer(80, 70, 80 * 4, wl_shm::Format::Xrgb8888)
        .expect("clip buffer");
    let frame = client.frame(1).clone();
    client.copy(&frame, &buffer).expect("copy clip");
    client.wait_done(label).expect("clip ready");
    assert_eq!(read_pixels(&buffer, 80, 70), crop(&expected, 0, 0, 80, 70));

    // Region extending past right/bottom output edges.
    let label = client.capture_region(manager, 0, 260, 200, 200, 200, 2);
    client.wait_buffer_event(label, 3).expect("edge buffer");
    assert_xrgb_buffer(client.frame_events(label), 60, 40, 3);
    let buffer = client
        .create_buffer(60, 40, 60 * 4, wl_shm::Format::Xrgb8888)
        .expect("edge buffer");
    let frame = client.frame(2).clone();
    client.copy(&frame, &buffer).expect("copy edge");
    client.wait_done(label).expect("edge ready");
    assert_eq!(
        read_pixels(&buffer, 60, 40),
        crop(&expected, 260, 200, 60, 40)
    );

    // Fully outside/zero/negative regions fail with no buffer events.
    let cases = [
        (400, 0, 10, 10),
        (0, 300, 10, 10),
        (0, 0, 0, 10),
        (0, 0, 10, 0),
        (0, 0, -5, 10),
        (0, 0, 10, -5),
        (-400, -400, 10, 10),
    ];
    for (index, (x, y, width, height)) in cases.into_iter().enumerate() {
        let label = 10 + index;
        let _ = client.capture_region(manager, 0, x, y, width, height, label);
        client.wait_done(label).expect("failed region");
        let events = client.frame_events(label);
        assert_eq!(events.failed, 1, "case {x},{y} {width}x{height}");
        assert_eq!(events.ready.len(), 0);
        assert_eq!(events.buffers.len(), 0, "failed must send no buffer events");
    }
    client.sync().expect("sync");
    sess.quit();
}

#[test]
fn screencopy_overlay_cursor_fails_closed_and_zero_works() {
    let mut sess = start_session();
    let expected = two_layer_scene(&sess);
    let mut client = ScClient::connect(&sess.socket_path).expect("connect client");
    let manager = client.bind_manager(3).expect("bind v3 manager");
    let label = client.capture_output(manager, 1, 0);
    client.wait_done(label).expect("overlay cursor failed");
    let events = client.frame_events(label);
    assert_eq!(events.failed, 1);
    assert_eq!(events.ready.len(), 0);
    assert_eq!(events.buffers.len(), 0);

    let label = client.capture_output(manager, 0, 1);
    client
        .wait_buffer_event(label, 3)
        .expect("cursor zero buffer");
    let buffer = client
        .create_buffer(OUT_W, OUT_H, OUT_W * 4, wl_shm::Format::Xrgb8888)
        .expect("buffer");
    let frame = client.frame(1).clone();
    client.copy(&frame, &buffer).expect("copy");
    client.wait_done(label).expect("ready");
    assert_eq!(read_pixels(&buffer, OUT_W, OUT_H), expected);
    client.sync().expect("sync");
    sess.quit();
}

#[test]
fn screencopy_invalid_buffers_and_reused_frame_protocol_errors() {
    let mut sess = start_session();
    let _expected = two_layer_scene(&sess);

    // Wrong dimensions -> frame.invalid_buffer (1).
    {
        let mut client = ScClient::connect(&sess.socket_path).expect("connect client");
        let manager = client.bind_manager(3).expect("bind manager");
        let label = client.capture_output(manager, 0, 0);
        client.wait_buffer_event(label, 3).expect("buffer event");
        let buffer = client
            .create_buffer(OUT_W - 1, OUT_H, (OUT_W - 1) * 4, wl_shm::Format::Xrgb8888)
            .expect("wrong dim buffer");
        let frame = client.frame(0).clone();
        client.copy(&frame, &buffer).expect("copy wrong dims");
        let (code, message) = client.wait_protocol_error(T).expect("invalid_buffer error");
        assert_eq!(code, 1, "invalid_buffer: message={message}");
        assert_eq!(client.frame_events(label).ready.len(), 0);
    }
    // Wrong stride -> invalid_buffer (1).
    {
        let mut client = ScClient::connect(&sess.socket_path).expect("connect client");
        let manager = client.bind_manager(3).expect("bind manager");
        let label = client.capture_output(manager, 0, 0);
        client.wait_buffer_event(label, 3).expect("buffer event");
        let buffer = client
            .create_buffer(OUT_W, OUT_H, OUT_W * 4 + 4, wl_shm::Format::Xrgb8888)
            .expect("wrong stride buffer");
        let frame = client.frame(0).clone();
        client.copy(&frame, &buffer).expect("copy wrong stride");
        let (code, message) = client.wait_protocol_error(T).expect("invalid_buffer error");
        assert_eq!(code, 1, "invalid_buffer: message={message}");
    }
    // Wrong format -> invalid_buffer (1).
    {
        let mut client = ScClient::connect(&sess.socket_path).expect("connect client");
        let manager = client.bind_manager(3).expect("bind manager");
        let label = client.capture_output(manager, 0, 0);
        client.wait_buffer_event(label, 3).expect("buffer event");
        let buffer = client
            .create_buffer(OUT_W, OUT_H, OUT_W * 4, wl_shm::Format::Argb8888)
            .expect("argb buffer");
        let frame = client.frame(0).clone();
        client.copy(&frame, &buffer).expect("copy argb");
        let (code, message) = client.wait_protocol_error(T).expect("invalid_buffer error");
        assert_eq!(code, 1, "invalid_buffer: message={message}");
    }
    // Destroyed buffer -> invalid_buffer (1). A wl_buffer destroyed by the
    // client is client-side inert and cannot be serialized into a copy
    // request; the authority's is_alive check covers server-side loss. The
    // wire-visible invalid buffer attributes above cover the protocol error.
    // Second copy on the same frame -> already_used (0).
    {
        let mut client = ScClient::connect(&sess.socket_path).expect("connect client");
        let manager = client.bind_manager(3).expect("bind manager");
        let label = client.capture_output(manager, 0, 0);
        client.wait_buffer_event(label, 3).expect("buffer event");
        let buffer = client
            .create_buffer(OUT_W, OUT_H, OUT_W * 4, wl_shm::Format::Xrgb8888)
            .expect("buffer");
        let frame = client.frame(0).clone();
        client.copy(&frame, &buffer).expect("first copy");
        client.wait_done(label).expect("ready");
        client.copy(&frame, &buffer).expect("second copy");
        let (code, message) = client.wait_protocol_error(T).expect("already_used error");
        assert_eq!(code, 0, "already_used: message={message}");
    }
    sess.quit();
}

#[test]
fn screencopy_manager_destroy_keeps_frame_valid_and_destroy_cleanup() {
    let mut sess = start_session();
    let expected = two_layer_scene(&sess);
    let mut client = ScClient::connect(&sess.socket_path).expect("connect client");
    let manager = client.bind_manager(3).expect("bind manager");
    let label = client.capture_output(manager, 0, 0);
    client.wait_buffer_event(label, 3).expect("buffer event");
    client.destroy_manager(manager).expect("destroy manager");
    client.sync().expect("sync manager destroy");
    assert!(client.protocol_error_detail().is_none());
    let buffer = client
        .create_buffer(OUT_W, OUT_H, OUT_W * 4, wl_shm::Format::Xrgb8888)
        .expect("buffer");
    let frame = client.frame(0).clone();
    client
        .copy(&frame, &buffer)
        .expect("copy after manager destroy");
    client.wait_done(label).expect("ready");
    assert_eq!(read_pixels(&buffer, OUT_W, OUT_H), expected);

    // Frame destroy before copy cleanly cancels tracking (no error, no ready).
    let manager = client.bind_manager(3).expect("bind manager 2");
    let label = client.capture_output(manager, 0, 1);
    client.wait_buffer_event(label, 3).expect("buffer event 2");
    client.destroy_frame(1).expect("destroy frame before copy");
    client.sync().expect("sync frame destroy");
    assert!(client.protocol_error_detail().is_none());
    assert_eq!(client.frame_events(label).ready.len(), 0);
    assert_eq!(client.frame_events(label).failed, 0);

    // Frame destroy after ready is a valid no-op.
    client.destroy_frame(0).expect("destroy frame after ready");
    client.sync().expect("sync after ready destroy");
    assert!(client.protocol_error_detail().is_none());

    // A later capture on the same connection still completes.
    let label = client.capture_output(manager, 0, 2);
    client.wait_buffer_event(label, 3).expect("buffer event 3");
    let buffer = client
        .create_buffer(OUT_W, OUT_H, OUT_W * 4, wl_shm::Format::Xrgb8888)
        .expect("buffer 3");
    let frame = client.frame(2).clone();
    client.copy(&frame, &buffer).expect("copy 3");
    client.wait_done(label).expect("ready 3");
    assert_eq!(read_pixels(&buffer, OUT_W, OUT_H), expected);
    sess.quit();
}

#[test]
fn screencopy_concurrent_frames_disconnect_cleanup_and_frame_limit() {
    let mut sess = start_session();
    let expected = two_layer_scene(&sess);
    let mut client = ScClient::connect(&sess.socket_path).expect("connect client");
    let manager = client.bind_manager(3).expect("bind manager");

    // Two concurrent frames on the same connection complete independently.
    let label_a = client.capture_output(manager, 0, 0);
    let label_b = client.capture_output(manager, 0, 1);
    client
        .wait_buffer_event(label_a, 3)
        .expect("frame a buffer");
    client
        .wait_buffer_event(label_b, 3)
        .expect("frame b buffer");
    let buffer_a = client
        .create_buffer(OUT_W, OUT_H, OUT_W * 4, wl_shm::Format::Xrgb8888)
        .expect("buffer a");
    let buffer_b = client
        .create_buffer(OUT_W, OUT_H, OUT_W * 4, wl_shm::Format::Xrgb8888)
        .expect("buffer b");
    let frame_a = client.frame(0).clone();
    let frame_b = client.frame(1).clone();
    client.copy(&frame_a, &buffer_a).expect("copy a");
    client.copy(&frame_b, &buffer_b).expect("copy b");
    client.wait_done(label_a).expect("ready a");
    client.wait_done(label_b).expect("ready b");
    assert_eq!(read_pixels(&buffer_a, OUT_W, OUT_H), expected);
    assert_eq!(read_pixels(&buffer_b, OUT_W, OUT_H), expected);

    // Per-connection frame cap (16 active): both earlier frames completed and
    // were removed from the awaiting set. Create 16 awaiting frames; a 17th
    // capture must fail honestly.
    let mut labels = Vec::new();
    for index in 0..16 {
        labels.push(client.capture_output(manager, 0, 10 + index));
    }
    for (index, label) in labels.iter().enumerate() {
        client.wait_buffer_event(*label, 3).unwrap_or_else(|e| {
            panic!(
                "frame {index} label {label}: {e}; protocol_error={:?}; events={:?}",
                client.protocol_error_detail(),
                client.state.frames.get(label)
            )
        });
    }
    let overflow_label = 100;
    let _ = client.capture_output(manager, 0, overflow_label);
    client.wait_done(overflow_label).expect("overflow failed");
    let events = client.frame_events(overflow_label);
    assert_eq!(events.failed, 1);
    assert_eq!(events.buffers.len(), 0);

    // A disconnected client with pending/created frames is cleaned up without
    // affecting the authority or a new client.
    let mut gone = ScClient::connect(&sess.socket_path).expect("connect gone client");
    let gone_manager = gone.bind_manager(3).expect("bind gone manager");
    let gone_label = gone.capture_output(gone_manager, 0, 0);
    gone.wait_buffer_event(gone_label, 3).expect("gone buffer");
    let gone_buffer = gone
        .create_buffer(OUT_W, OUT_H, OUT_W * 4, wl_shm::Format::Xrgb8888)
        .expect("gone buffer");
    let gone_frame = gone.frame(0).clone();
    gone.copy(&gone_frame, &gone_buffer).expect("gone copy");
    drop(gone);
    wait_until(
        || sess.status().get("phase").is_some_and(|v| v == "running"),
        T,
        "authority healthy after screencopy client disconnect",
    )
    .expect("authority healthy");

    let mut fresh = ScClient::connect(&sess.socket_path).expect("connect fresh client");
    let fresh_manager = fresh.bind_manager(3).expect("bind fresh manager");
    let label = fresh.capture_output(fresh_manager, 0, 0);
    fresh.wait_buffer_event(label, 3).expect("fresh buffer");
    let buffer = fresh
        .create_buffer(OUT_W, OUT_H, OUT_W * 4, wl_shm::Format::Xrgb8888)
        .expect("fresh buffer");
    let frame = fresh.frame(0).clone();
    fresh.copy(&frame, &buffer).expect("fresh copy");
    fresh.wait_done(label).expect("fresh ready");
    assert_eq!(read_pixels(&buffer, OUT_W, OUT_H), expected);
    sess.quit();
}

#[test]
fn screencopy_lock_fail_closed_at_request_and_worker_unavailable_recovery() {
    let mut sess = start_session();
    let expected = two_layer_scene(&sess);
    let mut client = ScClient::connect(&sess.socket_path).expect("connect client");
    let manager = client.bind_manager(3).expect("bind manager");

    // Worker unavailable (paused before ready in a recovering epoch): capture
    // fails closed with `failed` and no buffer events.
    sess.arm_fault("before_ready_pause");
    sess.kill_worker(Signal::KILL);
    sess.wait_status(
        |s| s.get("phase").is_some_and(|v| v == "recovering"),
        T,
        "worker recovering",
    );
    let label = client.capture_output(manager, 0, 0);
    client.wait_done(label).expect("unavailable failed");
    let events = client.frame_events(label);
    assert_eq!(events.failed, 1);
    assert_eq!(events.buffers.len(), 0);
    sess.release_fault();
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
        },
        T,
        "worker recovered",
    );
    sess.wait_output_raw(1, &expected, T, "scene after worker recovery");

    let label = client.capture_output(manager, 0, 1);
    client
        .wait_buffer_event(label, 3)
        .expect("recovered buffer");
    let buffer = client
        .create_buffer(OUT_W, OUT_H, OUT_W * 4, wl_shm::Format::Xrgb8888)
        .expect("recovered buffer");
    let frame = client.frame(1).clone();
    client.copy(&frame, &buffer).expect("recovered copy");
    client.wait_done(label).expect("recovered ready");
    assert_eq!(read_pixels(&buffer, OUT_W, OUT_H), expected);

    // Session lock engagement fails closed: no buffer events, `failed` only.
    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, false).expect("connect lock client");
    lock.request_lock().expect("request lock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "engaging"),
        T,
        "lock engaging",
    );
    let label = client.capture_output(manager, 0, 2);
    client.wait_done(label).expect("locked failed");
    let events = client.frame_events(label);
    assert_eq!(events.failed, 1);
    assert_eq!(events.buffers.len(), 0);
    assert_eq!(events.ready.len(), 0);

    lock.get_lock_surface().expect("get lock surface");
    let configure = lock.wait_lock_configure(T).expect("lock configure");
    lock.ack_configure(configure.serial).expect("ack lock");
    lock.commit_lock_solid([0x12, 0x34, 0x56, 0xFF], 320, 240, T)
        .expect("commit lock surface");
    lock.wait_locked(T).expect("locked event");
    let label = client.capture_output(manager, 0, 3);
    client.wait_done(label).expect("locked phase failed");
    assert_eq!(client.frame_events(label).failed, 1);
    assert_eq!(client.frame_events(label).buffers.len(), 0);

    // After unlock a fresh capture succeeds and matches the restored scene.
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "unlocked")
                && s.get("locked").is_some_and(|v| v == "0")
        },
        T,
        "unlocked",
    );
    sess.wait_output_raw(1, &expected, T, "scene after unlock");
    let label = client.capture_output(manager, 0, 4);
    client.wait_buffer_event(label, 3).expect("unlocked buffer");
    let buffer = client
        .create_buffer(OUT_W, OUT_H, OUT_W * 4, wl_shm::Format::Xrgb8888)
        .expect("unlocked buffer");
    let frame = client.frame(4).clone();
    client.copy(&frame, &buffer).expect("unlocked copy");
    client.wait_done(label).expect("unlocked ready");
    assert_eq!(read_pixels(&buffer, OUT_W, OUT_H), expected);
    sess.quit();
}

fn hold_worker_at_recv(sess: &SessionProc) {
    let epoch_before = sess.epoch();
    sess.arm_fault("recv_pause");
    sess.kill_worker(Signal::KILL);
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > epoch_before)
                && s.get("restoring").is_some_and(|v| v == "0")
        },
        T,
        "replacement worker paused at recv boundary",
    );
}

#[test]
fn screencopy_pending_capture_fails_closed_on_lock_engagement() {
    let mut sess = start_session();
    let mut scene = two_layer_scene(&sess);
    let mut client = ScClient::connect(&sess.socket_path).expect("connect client");
    let manager = client.bind_manager(3).expect("bind manager");

    hold_worker_at_recv(&sess);
    let _expected_new = scene.commit_new_top();
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "recv_pause marker");

    // Copy into the paused worker: the capture stays pending because the
    // worker has not read the capture message.
    let label = client.capture_output(manager, 0, 0);
    client
        .wait_buffer_event(label, 3)
        .expect("pending buffer event");
    let buffer = client
        .create_buffer(OUT_W, OUT_H, OUT_W * 4, wl_shm::Format::Xrgb8888)
        .expect("pending buffer");
    let frame = client.frame(0).clone();
    client.copy(&frame, &buffer).expect("pending copy");
    client.sync().expect("sync pending copy");
    assert_eq!(client.frame_events(label).ready.len(), 0);
    assert_eq!(client.frame_events(label).failed, 0);

    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, false).expect("connect lock client");
    lock.request_lock().expect("request lock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "engaging"),
        T,
        "lock engaging",
    );
    client
        .wait_done(label)
        .expect("pending capture failed on lock engagement");
    let events = client.frame_events(label);
    assert_eq!(events.failed, 1);
    assert_eq!(events.ready.len(), 0);
    sess.kill_worker(Signal::KILL);
    sess.quit();
}

#[test]
fn screencopy_pending_capture_fails_on_worker_failure_then_recovers() {
    let mut sess = start_session();
    let mut scene = two_layer_scene(&sess);
    let mut client = ScClient::connect(&sess.socket_path).expect("connect client");
    let manager = client.bind_manager(3).expect("bind manager");

    hold_worker_at_recv(&sess);
    let epoch_paused = sess.epoch();
    let expected_new = scene.commit_new_top();
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "recv_pause marker");

    let label = client.capture_output(manager, 0, 0);
    client
        .wait_buffer_event(label, 3)
        .expect("pending buffer event");
    let buffer = client
        .create_buffer(OUT_W, OUT_H, OUT_W * 4, wl_shm::Format::Xrgb8888)
        .expect("pending buffer");
    let frame = client.frame(0).clone();
    client.copy(&frame, &buffer).expect("pending copy");
    client.sync().expect("sync pending copy");
    assert_eq!(client.frame_events(label).ready.len(), 0);

    // Kill the paused worker while the capture is pending: the authority must
    // fail the frame and ignore the stale completion after recovery.
    sess.kill_worker(Signal::KILL);
    client
        .wait_done(label)
        .expect("pending capture failed on worker failure");
    let events = client.frame_events(label);
    assert_eq!(events.failed, 1);
    assert_eq!(events.ready.len(), 0);

    sess.wait_epoch_running(epoch_paused + 1, T);
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        T,
        "recovered worker quiet",
    );
    sess.wait_output_raw(1, &expected_new, T, "updated scene after recovery");

    let label = client.capture_output(manager, 0, 1);
    client
        .wait_buffer_event(label, 3)
        .expect("recovered buffer event");
    let buffer = client
        .create_buffer(OUT_W, OUT_H, OUT_W * 4, wl_shm::Format::Xrgb8888)
        .expect("recovered buffer");
    let frame = client.frame(1).clone();
    client.copy(&frame, &buffer).expect("recovered copy");
    client.wait_done(label).expect("recovered ready");
    assert_eq!(read_pixels(&buffer, OUT_W, OUT_H), expected_new);
    sess.quit();
}
