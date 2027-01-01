//! Bounded authority support for `zwlr_screencopy_manager_v1` (v1..=v3).
//!
//! The manager global is advertised at version 3 to every client connected to
//! Pikes, matching the standard Wayland screenshot workflow used by the pinned
//! Omarchy ecosystem. Unlike authorized per-window control capture, this
//! standard protocol is not gated by the trusted-controller allowlist; the
//! session lock state is fail-closed instead. While the session is locked (or
//! lock is engaging/lost) every capture request fails with `failed` and no
//! buffer events; pending captures fail on lock engagement, worker failure or
//! replacement, client disconnect, frame destroy and timeout.
//!
//! Semantics and honest limitations:
//! - `overlay_cursor != 0` fails closed (`failed`, no buffer events) because
//!   Pikes has no cursor rendering/compositing; returning frame pixels without
//!   the requested cursor would be silently wrong. No pinned consumer requiring
//!   cursor overlay is established.
//! - `linux_dmabuf` is never advertised or sent; only `wl_shm` Xrgb8888 buffers
//!   are supported. Frame version is the manager bind version: v1/v2 receive
//!   `buffer` and v3 additionally receives `buffer_done` after it.
//! - `copy_with_damage` is a valid immediate, non-blocking copy: it reports one
//!   conservative full-frame `damage(0, 0, width, height)` event before the
//!   `flags`/`ready` sequence instead of waiting for future damage.
//! - Output capture uses the session's single live `wl_output` bound by the
//!   requesting connection; region capture clips `x/y/width/height` to the
//!   output logical extents and fails if the clipped region is empty. The
//!   authority composes or scales nothing: it forwards the current visible
//!   scene to the replaceable presentation worker through the existing
//!   authority-owned capture IPC path and only transports worker-produced RGB
//!   into the client's validated Xrgb8888 shm buffer. `copy` completion writes
//!   bytes under the Smithay shm closure bounds contract using volatile writes.
//! - The `ready` timestamp is the capture completion time sampled from
//!   `CLOCK_MONOTONIC` (seconds split hi/lo, `tv_nsec < 1_000_000_000`), the
//!   same timebase Wayland presentation events use; it is never a fabricated
//!   wall-clock epoch.
//! - Bounds: at most `MAX_SCREENCOPY_FRAMES` (32) active awaiting/pending
//!   frames session-wide and 16 per connection, and at most
//!   `MAX_SCREENCOPY_PENDING` (16) worker captures in flight. Over-limit,
//!   unavailable-worker and over-geometry requests fail honestly with
//!   `failed` and allocate no unbounded state. Frame `destroy` cancels a
//!   pending capture; its worker completion is ignored and the bounded pending
//!   entry is retained only until completion/failure/timeout so arena snapshot
//!   pins are never released early. Manager `destroy` is a valid no-op and
//!   existing frames stay valid. Screencopy state is authority-owned and
//!   survives presentation-worker replacement.

use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt;
use std::time::Instant;

use smithay::reexports::wayland_protocols_wlr::screencopy::v1::server::zwlr_screencopy_frame_v1::{
    self as screencopy_frame, ZwlrScreencopyFrameV1,
};
use smithay::reexports::wayland_protocols_wlr::screencopy::v1::server::zwlr_screencopy_manager_v1::{
    self as screencopy_manager, ZwlrScreencopyManagerV1,
};
use smithay::reexports::wayland_server::backend::{ClientId, ObjectId};
use smithay::reexports::wayland_server::protocol::{wl_buffer, wl_output, wl_shm};
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::wayland::shm::{with_buffer_contents, with_buffer_contents_mut, BufferData};

use super::{capture, ConnectionId, PresenterMode, SessionLockPhase, SessionState, WorkerPhase};
use crate::core::{capture_geometry_fits, capture_payload_bytes, Layer};

pub(super) const SCREENCOPY_MANAGER_VERSION: u32 = 3;
const MAX_SCREENCOPY_FRAMES: usize = 32;
const MAX_SCREENCOPY_FRAMES_PER_CONNECTION: usize = 16;
const MAX_SCREENCOPY_PENDING: usize = 16;

struct FrameRecord {
    id: ObjectId,
    connection: ConnectionId,
    width: u32,
    height: u32,
    rx: i32,
    ry: i32,
}

struct PendingScreencopy {
    connection: ConnectionId,
    frame: Option<ZwlrScreencopyFrameV1>,
    frame_id: ObjectId,
    width: u32,
    height: u32,
    buffer: wl_buffer::WlBuffer,
    copy_with_damage: bool,
    output_fd: OwnedFd,
    worker_epoch: u64,
    started: Instant,
    canceled: bool,
}

#[derive(Default)]
pub(crate) struct ScreencopyState {
    frames: Vec<FrameRecord>,
    pending: std::collections::BTreeMap<u64, PendingScreencopy>,
}

pub struct ScreencopyManagerData {
    connection: ConnectionId,
}

pub struct ScreencopyFrameData {
    connection: ConnectionId,
}

debug_data!(
    ScreencopyManagerData => "ScreencopyManagerData",
    ScreencopyFrameData => "ScreencopyFrameData",
);

pub(super) fn create_global(dh: &DisplayHandle) {
    let _ = dh
        .create_global::<SessionState, ZwlrScreencopyManagerV1, ()>(SCREENCOPY_MANAGER_VERSION, ());
}

connection_global_dispatch!(ZwlrScreencopyManagerV1, ScreencopyManagerData);

impl Dispatch<ZwlrScreencopyManagerV1, ScreencopyManagerData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        client: &Client,
        manager: &ZwlrScreencopyManagerV1,
        request: screencopy_manager::Request,
        data: &ScreencopyManagerData,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        let (frame, overlay_cursor, output, region) = match request {
            screencopy_manager::Request::Destroy => return,
            screencopy_manager::Request::CaptureOutput {
                frame,
                overlay_cursor,
                output,
            } => (frame, overlay_cursor, output, None),
            screencopy_manager::Request::CaptureOutputRegion {
                frame,
                overlay_cursor,
                output,
                x,
                y,
                width,
                height,
            } => (frame, overlay_cursor, output, Some((x, y, width, height))),
            _ => return,
        };
        state.screencopy_capture(
            frame,
            client,
            data.connection,
            manager.version(),
            overlay_cursor,
            &output,
            region,
            data_init,
        );
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, ScreencopyFrameData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        client: &Client,
        frame: &ZwlrScreencopyFrameV1,
        request: screencopy_frame::Request,
        data: &ScreencopyFrameData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            screencopy_frame::Request::Destroy => {
                state.screencopy_frame_gone(&frame.id(), data.connection);
            }
            screencopy_frame::Request::Copy { buffer } => {
                state.screencopy_copy(frame, &buffer, client, data.connection, false);
            }
            screencopy_frame::Request::CopyWithDamage { buffer } => {
                state.screencopy_copy(frame, &buffer, client, data.connection, true);
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: ClientId,
        resource: &ZwlrScreencopyFrameV1,
        data: &ScreencopyFrameData,
    ) {
        state.screencopy_frame_gone(&resource.id(), data.connection);
    }
}

/// `ready` timestamp in the `CLOCK_MONOTONIC` timebase shared with
/// `wp_presentation` and wlroots screencopy implementations.
fn screencopy_timestamp() -> (u32, u32, u32) {
    let ts = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    let secs = u64::try_from(ts.tv_sec).unwrap_or(0);
    let nsec = u32::try_from(ts.tv_nsec)
        .ok()
        .filter(|n| *n < 1_000_000_000)
        .unwrap_or(0);
    ((secs >> 32) as u32, secs as u32, nsec)
}

fn screencopy_shm_matches(
    data: BufferData,
    len: usize,
    width: u32,
    height: u32,
    stride: u32,
) -> bool {
    if data.format != wl_shm::Format::Xrgb8888
        || data.width != width as i32
        || data.height != height as i32
        || data.stride != stride as i32
        || data.offset < 0
        || data.stride <= 0
    {
        return false;
    }
    let stride_usize = data.stride as usize;
    let Some(total) = stride_usize.checked_mul(height as usize) else {
        return false;
    };
    (data.offset as usize)
        .checked_add(total)
        .is_some_and(|end| end <= len)
}

fn screencopy_buffer_matches(
    buffer: &wl_buffer::WlBuffer,
    client: &Client,
    width: u32,
    height: u32,
    stride: u32,
) -> bool {
    buffer.is_alive()
        && buffer
            .client()
            .is_some_and(|owner| owner.id() == client.id())
        && with_buffer_contents(buffer, |_ptr, len, data| {
            screencopy_shm_matches(data, len, width, height, stride)
        })
        .unwrap_or(false)
}

fn write_screencopy_pixels(
    file: &std::fs::File,
    buffer: &wl_buffer::WlBuffer,
    width: u32,
    height: u32,
    stride: u32,
) -> bool {
    if !capture_geometry_fits(width, height) {
        return false;
    }
    let Some(payload) = capture_payload_bytes(width, height) else {
        return false;
    };
    let header_len = format!("P6\n{width} {height}\n255\n").len();
    let mut rgb = vec![0u8; payload];
    if file.read_exact_at(&mut rgb, header_len as u64).is_err() {
        return false;
    }
    let (width_usize, height_usize) = (width as usize, height as usize);
    with_buffer_contents_mut(buffer, |ptr, len, data| {
        if !screencopy_shm_matches(data, len, width, height, stride) {
            return false;
        }
        let offset = data.offset as usize;
        let stride_usize = data.stride as usize;
        for y in 0..height_usize {
            let src_row = y * width_usize * 3;
            let dest_row = offset + y * stride_usize;
            // SAFETY: Smithay's shm closure grants `ptr` valid for `len` bytes
            // for this call; `screencopy_shm_matches` verified
            // `offset + stride * height <= len` and the file payload length is
            // bounded by `capture_payload_bytes`; volatile byte writes never
            // form a Rust reference into client memory.
            unsafe {
                let dst = ptr.add(dest_row);
                for x in 0..width_usize {
                    let src = src_row + x * 3;
                    let dest = x * 4;
                    dst.add(dest).write_volatile(rgb[src + 2]);
                    dst.add(dest + 1).write_volatile(rgb[src + 1]);
                    dst.add(dest + 2).write_volatile(rgb[src]);
                    dst.add(dest + 3).write_volatile(0xff);
                }
            }
        }
        true
    })
    .unwrap_or(false)
}

impl SessionState {
    fn screencopy_worker_ready(&self) -> bool {
        matches!(
            self.presenter.current(),
            PresenterMode::Software | PresenterMode::Nested
        ) && !self.config.in_process_presenter
            && self.core.phase == WorkerPhase::Running
            && self.worker.ipc.is_some()
    }

    fn screencopy_unlocked(&self) -> bool {
        !self.input_or_session_locked() && self.lock_phase == SessionLockPhase::Unlocked
    }

    fn screencopy_output_valid(&self, output: &wl_output::WlOutput, client: &Client) -> bool {
        output.is_alive()
            && output
                .client()
                .is_some_and(|owner| owner.id() == client.id())
            && self
                .output
                .client_outputs(client)
                .any(|bound| bound.is_alive() && bound.id() == output.id())
    }

    fn screencopy_region(
        &self,
        region: Option<(i32, i32, i32, i32)>,
    ) -> Option<(i32, i32, u32, u32)> {
        let (out_w, out_h) = (
            i64::from(self.output_width()),
            i64::from(self.output_height()),
        );
        let (x, y, width, height) = region.unwrap_or((
            0,
            0,
            self.output_width() as i32,
            self.output_height() as i32,
        ));
        if out_w <= 0 || out_h <= 0 || width <= 0 || height <= 0 {
            return None;
        }
        let (x0, y0) = (i64::from(x), i64::from(y));
        let cx0 = x0.max(0);
        let cy0 = y0.max(0);
        let cx1 = (x0 + i64::from(width)).min(out_w);
        let cy1 = (y0 + i64::from(height)).min(out_h);
        if cx1 <= cx0 || cy1 <= cy0 {
            return None;
        }
        let rw = u32::try_from(cx1 - cx0).ok()?;
        let rh = u32::try_from(cy1 - cy0).ok()?;
        if !capture_geometry_fits(rw, rh) {
            return None;
        }
        Some((i32::try_from(cx0).ok()?, i32::try_from(cy0).ok()?, rw, rh))
    }

    fn screencopy_layers(&self, rx: i32, ry: i32) -> Option<Vec<Layer>> {
        let empty = std::collections::BTreeSet::new();
        let mut layers = self.visible_layers_for(&self.wm, &self.layer_stack, &[], &empty);
        if rx == 0 && ry == 0 {
            return Some(layers);
        }
        for layer in &mut layers {
            layer.x = layer.x.checked_sub(rx)?;
            layer.y = layer.y.checked_sub(ry)?;
            if !layer.clip.is_none() {
                layer.clip.x = layer.clip.x.checked_sub(rx)?;
                layer.clip.y = layer.clip.y.checked_sub(ry)?;
            }
        }
        Some(layers)
    }

    fn screencopy_capacity_allowed(&self, connection: ConnectionId) -> bool {
        let frames = self.screencopy.frames.iter();
        let pending = self.screencopy.pending.values();
        let mine = frames.filter(|f| f.connection == connection).count()
            + pending.filter(|p| p.connection == connection).count();
        let total = self.screencopy.frames.len() + self.screencopy.pending.len();
        total < MAX_SCREENCOPY_FRAMES && mine < MAX_SCREENCOPY_FRAMES_PER_CONNECTION
    }

    #[allow(clippy::too_many_arguments)]
    fn screencopy_capture(
        &mut self,
        frame: New<ZwlrScreencopyFrameV1>,
        client: &Client,
        connection: ConnectionId,
        version: u32,
        overlay_cursor: i32,
        output: &wl_output::WlOutput,
        region: Option<(i32, i32, i32, i32)>,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        let frame = data_init.init(frame, ScreencopyFrameData { connection });
        if !frame.is_alive() {
            return;
        }
        if overlay_cursor != 0
            || !self.screencopy_unlocked()
            || !self.screencopy_output_valid(output, client)
            || !self.screencopy_worker_ready()
            || !self.screencopy_capacity_allowed(connection)
        {
            frame.failed();
            return;
        }
        let Some((rx, ry, width, height)) = self.screencopy_region(region) else {
            frame.failed();
            return;
        };
        let Some(stride) = width.checked_mul(4) else {
            frame.failed();
            return;
        };
        frame.buffer(wl_shm::Format::Xrgb8888, width, height, stride);
        if version >= 3 {
            frame.buffer_done();
        }
        self.screencopy.frames.push(FrameRecord {
            id: frame.id(),
            connection,
            width,
            height,
            rx,
            ry,
        });
    }

    fn screencopy_abort_frame(&mut self, index: usize, frame: &ZwlrScreencopyFrameV1) {
        self.screencopy.frames.swap_remove(index);
        if frame.is_alive() {
            frame.failed();
        }
    }

    fn screencopy_copy(
        &mut self,
        frame: &ZwlrScreencopyFrameV1,
        buffer: &wl_buffer::WlBuffer,
        client: &Client,
        connection: ConnectionId,
        copy_with_damage: bool,
    ) {
        let Some(index) = self
            .screencopy
            .frames
            .iter()
            .position(|record| record.id == frame.id() && record.connection == connection)
        else {
            frame.post_error(
                screencopy_frame::Error::AlreadyUsed,
                "screencopy frame already used",
            );
            return;
        };
        let record = &self.screencopy.frames[index];
        let (width, height, rx, ry) = (record.width, record.height, record.rx, record.ry);
        let Some(stride) = width.checked_mul(4) else {
            self.screencopy_abort_frame(index, frame);
            return;
        };
        if !screencopy_buffer_matches(buffer, client, width, height, stride) {
            frame.post_error(
                screencopy_frame::Error::InvalidBuffer,
                "invalid screencopy buffer",
            );
            return;
        }
        if self.screencopy.pending.len() >= MAX_SCREENCOPY_PENDING
            || !self.screencopy_unlocked()
            || !self.screencopy_worker_ready()
        {
            self.screencopy_abort_frame(index, frame);
            return;
        }
        let Some(layers) = self.screencopy_layers(rx, ry) else {
            self.screencopy_abort_frame(index, frame);
            return;
        };
        let capture_id = self.next_capture_seq.max(1);
        self.next_capture_seq = capture_id.saturating_add(1);
        let output_fd = match rustix::fs::memfd_create(
            "pikes-screencopy",
            rustix::fs::MemfdFlags::CLOEXEC | rustix::fs::MemfdFlags::ALLOW_SEALING,
        ) {
            Ok(fd) => fd,
            Err(_) => {
                self.screencopy_abort_frame(index, frame);
                return;
            }
        };
        let background = u32::from_le_bytes(self.config.background);
        if !self.send_capture_request(capture_id, width, height, background, &layers, &output_fd) {
            self.worker.shadow.remove_capture(capture_id);
            self.flush_arena_retire();
            self.screencopy_abort_frame(index, frame);
            return;
        }
        self.screencopy.frames.swap_remove(index);
        self.screencopy.pending.insert(
            capture_id,
            PendingScreencopy {
                connection,
                frame: Some(frame.clone()),
                frame_id: frame.id(),
                width,
                height,
                buffer: buffer.clone(),
                copy_with_damage,
                output_fd,
                worker_epoch: self.core.epoch.0,
                started: Instant::now(),
                canceled: false,
            },
        );
    }

    fn screencopy_frame_gone(&mut self, frame_id: &ObjectId, connection: ConnectionId) {
        self.screencopy
            .frames
            .retain(|record| !(record.connection == connection && record.id == *frame_id));
        for pending in self.screencopy.pending.values_mut() {
            if pending.connection == connection && pending.frame_id == *frame_id {
                pending.canceled = true;
                pending.frame = None;
            }
        }
    }

    fn take_screencopy_pending(
        &mut self,
        epoch: u64,
        capture_id: u64,
    ) -> Option<PendingScreencopy> {
        if epoch != self.core.epoch.0
            || self
                .screencopy
                .pending
                .get(&capture_id)
                .is_none_or(|pending| pending.worker_epoch != epoch)
        {
            return None;
        }
        let pending = self.screencopy.pending.remove(&capture_id)?;
        self.worker.shadow.remove_capture(capture_id);
        self.flush_arena_retire();
        Some(pending)
    }

    pub(super) fn screencopy_finish_success(
        &mut self,
        epoch: u64,
        capture_id: u64,
        width: u32,
        height: u32,
        byte_len: u64,
        hash: u64,
    ) {
        let Some(pending) = self.take_screencopy_pending(epoch, capture_id) else {
            return;
        };
        let Some(stride) = width.checked_mul(4) else {
            return;
        };
        let file = std::fs::File::from(pending.output_fd);
        let success = self.screencopy_unlocked()
            && !pending.canceled
            && pending.width == width
            && pending.height == height
            && capture::validate_capture_file(&file, width, height, byte_len, hash)
            && write_screencopy_pixels(&file, &pending.buffer, width, height, stride);
        let Some(frame) = pending
            .frame
            .filter(|frame| !pending.canceled && frame.is_alive())
        else {
            return;
        };
        if !success {
            frame.failed();
            return;
        }
        if pending.copy_with_damage && frame.version() >= 2 {
            frame.damage(0, 0, width, height);
        }
        frame.flags(screencopy_frame::Flags::empty());
        let (sec_hi, sec_lo, nsec) = screencopy_timestamp();
        frame.ready(sec_hi, sec_lo, nsec);
    }

    pub(super) fn screencopy_finish_failed(&mut self, epoch: u64, capture_id: u64, _code: u32) {
        if let Some(pending) = self.take_screencopy_pending(epoch, capture_id) {
            self.screencopy_send_failed(pending);
        }
    }

    fn screencopy_send_failed(&self, pending: PendingScreencopy) {
        if let Some(frame) = pending
            .frame
            .filter(|frame| !pending.canceled && frame.is_alive())
        {
            frame.failed();
        }
    }

    fn screencopy_drop_pending(&mut self, capture_id: u64, pending: PendingScreencopy) {
        self.worker.shadow.remove_capture(capture_id);
        self.screencopy_send_failed(pending);
    }

    /// Fail and drop every pending screencopy capture (worker failure or lock
    /// engagement). Canceled frames (destroyed/disconnected) emit no events.
    pub(super) fn screencopy_fail_all(&mut self) {
        let pending: Vec<(u64, PendingScreencopy)> = std::mem::take(&mut self.screencopy.pending)
            .into_iter()
            .collect();
        if pending.is_empty() {
            return;
        }
        for (capture_id, pending) in pending {
            self.screencopy_drop_pending(capture_id, pending);
        }
        self.flush_arena_retire();
    }

    pub(super) fn screencopy_expire(&mut self, now: Instant) {
        let expired: Vec<u64> = self
            .screencopy
            .pending
            .iter()
            .filter(|(_, pending)| now.duration_since(pending.started) >= capture::CAPTURE_TIMEOUT)
            .map(|(id, _)| *id)
            .collect();
        if expired.is_empty() {
            return;
        }
        for capture_id in expired {
            if let Some(pending) = self.screencopy.pending.remove(&capture_id) {
                self.screencopy_drop_pending(capture_id, pending);
            }
        }
        self.flush_arena_retire();
    }

    pub(super) fn screencopy_next_deadline(&self) -> Option<Instant> {
        self.screencopy
            .pending
            .values()
            .map(|pending| pending.started + capture::CAPTURE_TIMEOUT)
            .min()
    }

    pub(super) fn has_pending_screencopy(&self) -> bool {
        !self.screencopy.pending.is_empty()
    }

    pub(super) fn forget_screencopy_connection(&mut self, connection: ConnectionId) {
        self.screencopy
            .frames
            .retain(|record| record.connection != connection);
        for pending in self.screencopy.pending.values_mut() {
            if pending.connection == connection {
                pending.canceled = true;
                pending.frame = None;
            }
        }
    }

    pub(super) fn screencopy_drain_transport(&mut self) {
        self.screencopy.frames.clear();
        self.screencopy.pending.clear();
    }
}
