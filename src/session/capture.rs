//! Authorized per-window capture: stable target resolution, hierarchy
//! selection, bounds/authorization/lock checks, replaceable-worker
//! materialization over the existing IPC/snapshot machinery, out-of-band image
//! descriptor delivery and freshness/generation metadata.
//!
//! The authority never composes, encodes, logs or journals pixels. It selects
//! the target window's own committed hierarchy layers (toplevel, attached
//! popups/subsurfaces in window-local content coordinates clipped to the
//! window geometry, excluding borders/gaps, unrelated windows, panels and lock
//! surfaces), validates metadata/file size/hash on completion, and forwards the
//! worker-written image descriptor to the authorized controller over the
//! private control socket (`SCM_RIGHTS`). GPU-backed/guest workers report
//! capture unavailable honestly instead of fabricating pixels.

use super::*;
use crate::core::control::{
    ControlErrorCode, SchemaBuilder, CAPTURE_SCHEMA, CONTROL_PROTOCOL, CONTROL_PROTOCOL_VERSION,
    ERROR_SCHEMA,
};
use crate::core::journal::CaptureOutcome;
use crate::core::{
    capture_geometry_fits, capture_payload_bytes, capture_pending_budget_allows,
    MAX_CAPTURE_FILE_BYTES, MAX_PENDING_CAPTURES,
};
use crate::ipc::{ArenaLayer, Message};
use rustix::fs::{memfd_create, MemfdFlags};
use rustix::io::Errno;
use rustix::net::{sendmsg, SendAncillaryBuffer, SendAncillaryMessage, SendFlags};
use std::fs::File;
use std::io::IoSlice;
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::FileExt;

pub(crate) const CONTROLLER_CAP_CAPTURE: u8 = 1;
pub(crate) const CONTROLLER_CAP_INPUT: u8 = 2;
pub(super) const MAX_TRUSTED_CONTROLLERS: usize = 8;
pub(super) const CAPTURE_TIMEOUT: Duration = Duration::from_secs(2);
const CAPTURE_FORMAT: &str = "ppm_p6";
const CAPTURE_HASH_ALGORITHM: &str = "fnv1a64";
const CAPTURE_FRESHNESS_FRESH: &str = "fresh_worker";
const CAPTURE_FRESHNESS_UNAVAILABLE: &str = "unavailable";
const CAPTURE_HEADER_MAX: usize = 32;

pub(super) struct PendingCapture {
    window_id: u64,
    width: u32,
    height: u32,
    origin_x: i32,
    origin_y: i32,
    layers: u32,
    content_generation: u64,
    geometry_generation: u64,
    hierarchy_generation: u64,
    worker_epoch: u64,
    output_fd: OwnedFd,
    started: Instant,
}

pub(super) struct CaptureStartError {
    pub code: ControlErrorCode,
    pub expected_hierarchy_generation: Option<u64>,
    pub current_hierarchy_generation: Option<u64>,
}

impl CaptureStartError {
    fn code(code: ControlErrorCode) -> Self {
        Self {
            code,
            expected_hierarchy_generation: None,
            current_hierarchy_generation: None,
        }
    }

    fn stale_hierarchy(expected: u64, current: u64) -> Self {
        Self {
            code: ControlErrorCode::StaleHierarchyGeneration,
            expected_hierarchy_generation: Some(expected),
            current_hierarchy_generation: Some(current),
        }
    }
}

pub(super) struct CaptureDone {
    pub response: String,
    pub fd: Option<OwnedFd>,
    /// Window/dimensions of a validated capture whose success journal record is
    /// withheld until the result is actually released to the controller. Lock
    /// engagement scrubs this so no stale success is recorded or delivered.
    pub pending_journal: Option<(u64, u32, u32)>,
}

/// Validate, bound and canonicalize configured trusted agents/controllers.
/// Capability bits are a closed bounded set (`capture`, `input`); an empty
/// capability mask is rejected fail-closed.
pub(super) fn validate_and_canonicalize_controllers(
    controllers: &mut [(PathBuf, u8)],
) -> Result<(), String> {
    if controllers.len() > MAX_TRUSTED_CONTROLLERS {
        return Err(format!(
            "too many --trusted-controller/--trusted-agent-capture entries: {} > {}",
            controllers.len(),
            MAX_TRUSTED_CONTROLLERS
        ));
    }
    for (path, capabilities) in controllers.iter_mut() {
        if *capabilities == 0
            || *capabilities & !(CONTROLLER_CAP_CAPTURE | CONTROLLER_CAP_INPUT) != 0
        {
            return Err("invalid trusted controller capability mask".to_string());
        }
        if let Ok(canonical) = std::fs::canonicalize(&*path) {
            *path = canonical;
        }
    }
    Ok(())
}

pub(super) fn controller_matches(
    controllers: &[(PathBuf, u8)],
    required: u8,
    pid: i32,
    uid: u32,
) -> bool {
    let allowlist: Vec<PathBuf> = controllers
        .iter()
        .filter(|(_, capabilities)| capabilities & required != 0)
        .map(|(path, _)| path.clone())
        .collect();
    trust::peer_matches_trusted_executable(&allowlist, pid, uid)
}

/// Saturating aggregate metadata bytes for pending capture requests.
fn pending_capture_payload_bytes(dimensions: impl Iterator<Item = (u32, u32)>) -> usize {
    dimensions.fold(0usize, |total, (width, height)| {
        total.saturating_add(capture_payload_bytes(width, height).unwrap_or(usize::MAX))
    })
}

/// Deterministic opaque content-version fingerprint over the captured
/// hierarchy's ordered surface identities, per-surface content generations and
/// snapshot ids. Changes only when captured content or hierarchy membership
/// changes, independent of layout/geometry placement changes.
pub(super) fn capture_content_generation(layers: &[Layer]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for layer in layers {
        for part in [
            layer.surface.connection.0,
            layer.surface.surface,
            layer.generation,
            layer.snapshot.0,
        ] {
            for byte in part.to_le_bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
    }
    hash.max(1)
}

pub(super) fn validate_capture_file(
    file: &File,
    width: u32,
    height: u32,
    byte_len: u64,
    reported_hash: u64,
) -> bool {
    if !capture_geometry_fits(width, height) {
        return false;
    }
    let header = format!("P6\n{width} {height}\n255\n");
    let Some(payload) = capture_payload_bytes(width, height) else {
        return false;
    };
    let Some(expected_len) = header.len().checked_add(payload) else {
        return false;
    };
    if u64::try_from(expected_len).ok() != Some(byte_len)
        || byte_len > MAX_CAPTURE_FILE_BYTES as u64
    {
        return false;
    }
    let Ok(metadata) = file.metadata() else {
        return false;
    };
    if metadata.len() != byte_len {
        return false;
    }
    let mut header_buf = [0u8; CAPTURE_HEADER_MAX];
    if file.read_at(&mut header_buf[..header.len()], 0).ok() != Some(header.len())
        || &header_buf[..header.len()] != header.as_bytes()
    {
        return false;
    }
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut buf = [0u8; 16 * 1024];
    let mut offset = 0u64;
    while offset < byte_len {
        let want = usize::try_from((byte_len - offset).min(buf.len() as u64)).unwrap_or(0);
        let Ok(read) = file.read_at(&mut buf[..want], offset) else {
            return false;
        };
        if read == 0 {
            return false;
        }
        for byte in &buf[..read] {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        offset = offset.saturating_add(read as u64);
    }
    hash == reported_hash
}

impl SessionState {
    pub(super) fn peer_is_capture_controller(&self, pid: i32, uid: u32) -> bool {
        controller_matches(
            &self.config.trusted_controllers,
            CONTROLLER_CAP_CAPTURE,
            pid,
            uid,
        )
    }

    fn capture_common_fields(
        &self,
        b: &mut SchemaBuilder,
        ok: bool,
        error: Option<ControlErrorCode>,
    ) {
        b.bool("ok", ok);
        b.label("protocol", CONTROL_PROTOCOL);
        b.u64("protocol_version", u64::from(CONTROL_PROTOCOL_VERSION));
        b.label("op", "capture");
        if let Some(code) = error {
            b.label("error", code.code());
        }
        b.label("authority_session_id", &self.authority_session_id);
        b.u64("authority_state_generation", self.state_generation);
        b.u64("layout_generation", self.layout_generation);
        b.u64("presentation_seq", self.core.presented_seq);
    }

    pub(super) fn capture_error_json(
        &self,
        code: ControlErrorCode,
        freshness: Option<&str>,
        expected_hierarchy_generation: Option<u64>,
        current_hierarchy_generation: Option<u64>,
    ) -> String {
        let mut b = SchemaBuilder::new(&ERROR_SCHEMA);
        self.capture_common_fields(&mut b, false, Some(code));
        if let Some(expected) = expected_hierarchy_generation {
            b.u64("expected_hierarchy_generation", expected);
        }
        if let Some(current) = current_hierarchy_generation {
            b.u64("current_hierarchy_generation", current);
        }
        if let Some(freshness) = freshness {
            b.label("freshness", freshness);
        }
        b.finish().unwrap_or_else(|_| {
            format!(
                "{{\"ok\":false,\"protocol\":\"{CONTROL_PROTOCOL}\",\"protocol_version\":{CONTROL_PROTOCOL_VERSION},\"op\":\"capture\",\"error\":\"internal_error\",\"authority_session_id\":\"{}\",\"authority_state_generation\":\"{}\",\"layout_generation\":\"{}\",\"presentation_seq\":\"{}\"}}",
                self.authority_session_id,
                self.state_generation,
                self.layout_generation,
                self.core.presented_seq
            )
        })
    }

    fn capture_success_json(
        &self,
        pending: &PendingCapture,
        capture_id: u64,
        hash: u64,
        byte_len: u64,
    ) -> String {
        let mut b = SchemaBuilder::new(&CAPTURE_SCHEMA);
        self.capture_common_fields(&mut b, true, None);
        b.u64("window_id", pending.window_id);
        b.u64("width", u64::from(pending.width));
        b.u64("height", u64::from(pending.height));
        b.i64("origin_x", i64::from(pending.origin_x));
        b.i64("origin_y", i64::from(pending.origin_y));
        b.u64("hierarchy_generation", pending.hierarchy_generation);
        b.label("format", CAPTURE_FORMAT);
        b.label("hash_algorithm", CAPTURE_HASH_ALGORITHM);
        b.label("image_hash", &format!("{hash:016x}"));
        b.u64("image_bytes", byte_len);
        b.u64("capture_seq", capture_id);
        b.u64("content_generation", pending.content_generation);
        b.u64("geometry_generation", pending.geometry_generation);
        b.u64("worker_epoch", pending.worker_epoch);
        b.label("freshness", CAPTURE_FRESHNESS_FRESH);
        b.label("materializer", "presentation_worker");
        b.u64("layers", u64::from(pending.layers));
        b.label("fd_mode", "scm_rights");
        b.finish().unwrap_or_else(|_| {
            self.capture_error_json(ControlErrorCode::InternalError, None, None, None)
        })
    }

    pub(super) fn capture_journal(
        &mut self,
        outcome: CaptureOutcome,
        window_id: u64,
        width: u32,
        height: u32,
    ) {
        self.record_journal(JournalEvent::Capture {
            outcome,
            window_id,
            width,
            height,
        });
    }

    fn capture_fail(&mut self, pending: PendingCapture, outcome: CaptureOutcome) -> CaptureDone {
        self.capture_journal(outcome, pending.window_id, pending.width, pending.height);
        CaptureDone {
            response: self.capture_error_json(
                ControlErrorCode::CaptureUnavailable,
                Some(CAPTURE_FRESHNESS_UNAVAILABLE),
                None,
                None,
            ),
            fd: None,
            pending_journal: None,
        }
    }

    pub(super) fn send_capture_request(
        &mut self,
        capture_id: u64,
        width: u32,
        height: u32,
        background: u32,
        layers: &[Layer],
        output_fd: &OwnedFd,
    ) -> bool {
        let epoch = self.core.epoch.0;
        let Ok(send_fd) = output_fd.try_clone() else {
            return false;
        };
        if self.worker.ipc.is_none() {
            return false;
        }
        if self.config.snapshot_transport == SnapshotTransport::Arena {
            let mut metas = Vec::with_capacity(layers.len());
            let mut snapshots = Vec::with_capacity(layers.len());
            let mut offsets = Vec::with_capacity(layers.len());
            for (index, layer) in layers.iter().enumerate() {
                let Some((offset, _alloc_len, len)) =
                    self.snapshots.get(&layer.snapshot).and_then(|e| e.arena())
                else {
                    return false;
                };
                metas.push(ArenaLayer {
                    meta: layer_meta_of(layer, index as u32),
                    offset: offset as u64,
                    len: len as u64,
                });
                snapshots.push(layer.snapshot);
                offsets.push(offset as u64);
            }
            let message = Message::CaptureArena {
                epoch,
                capture_id,
                width,
                height,
                background,
                layers: metas,
            };
            let effect = WorkerStateEffect::CaptureArena {
                capture_id,
                snapshots,
                offsets,
            };
            let fds = vec![send_fd];
            if !self.worker_outbound.is_empty() {
                return self.enqueue_worker_message(message, fds, effect);
            }
            let borrowed = [fds[0].as_fd()];
            match send_borrowed(
                self.worker.ipc.as_ref(),
                &mut self.worker_send_buf,
                &message,
                &borrowed,
            ) {
                Ok(()) => {
                    self.complete_direct_send(&message, &effect);
                    true
                }
                Err(IpcError::WouldBlock) => self.enqueue_worker_message(message, fds, effect),
                Err(_) => false,
            }
        } else {
            let mut metas = Vec::with_capacity(layers.len());
            let mut files = Vec::with_capacity(layers.len());
            for (index, layer) in layers.iter().enumerate() {
                let Some(file) = self.snapshots.get(&layer.snapshot).and_then(|e| e.file()) else {
                    return false;
                };
                metas.push(layer_meta_of(layer, index as u32));
                files.push(file);
            }
            let message = Message::Capture {
                epoch,
                capture_id,
                width,
                height,
                background,
                layers: metas,
            };
            let build_owned = |files: &[&File], send_fd: &OwnedFd| -> Option<Vec<OwnedFd>> {
                let mut owned = Vec::with_capacity(files.len() + 1);
                for file in files {
                    owned.push(OwnedFd::from(file.try_clone().ok()?));
                }
                owned.push(send_fd.try_clone().ok()?);
                Some(owned)
            };
            if !self.worker_outbound.is_empty() {
                let Some(owned) = build_owned(&files, &send_fd) else {
                    return false;
                };
                return self.enqueue_worker_message(message, owned, WorkerStateEffect::None);
            }
            let mut borrowed: Vec<BorrowedFd<'_>> = files.iter().map(|f| f.as_fd()).collect();
            borrowed.push(send_fd.as_fd());
            match send_borrowed(
                self.worker.ipc.as_ref(),
                &mut self.worker_send_buf,
                &message,
                &borrowed,
            ) {
                Ok(()) => {
                    self.note_worker_send(&message);
                    true
                }
                Err(IpcError::WouldBlock) => {
                    let Some(owned) = build_owned(&files, &send_fd) else {
                        return false;
                    };
                    self.enqueue_worker_message(message, owned, WorkerStateEffect::None)
                }
                Err(_) => false,
            }
        }
    }

    pub(super) fn capture_start(
        &mut self,
        window_id: u64,
        expected_layout_generation: Option<u64>,
        expected_hierarchy_generation: Option<u64>,
        expected_session_id: Option<&str>,
        peer: Option<ControlPeer>,
    ) -> Result<u64, CaptureStartError> {
        let reject = |state: &mut SessionState, code: ControlErrorCode| {
            let outcome = if code == ControlErrorCode::CaptureUnavailable {
                CaptureOutcome::Unavailable
            } else {
                CaptureOutcome::Rejected
            };
            state.capture_journal(outcome, window_id, 0, 0);
            CaptureStartError::code(code)
        };
        if !peer.is_some_and(|peer| peer.capture) {
            return Err(reject(self, ControlErrorCode::Unauthorized));
        }
        if self.session_locked() {
            return Err(reject(self, ControlErrorCode::Locked));
        }
        if self.pending_target.is_some() {
            return Err(reject(self, ControlErrorCode::Busy));
        }
        if let Some(expected) = expected_session_id {
            if expected != self.authority_session_id {
                return Err(reject(self, ControlErrorCode::StaleSession));
            }
        }
        if let Some(expected) = expected_layout_generation {
            if expected != self.layout_generation {
                return Err(reject(self, ControlErrorCode::StaleLayoutGeneration));
            }
        }
        let Some(key) = self.resolve_window_id(window_id) else {
            return Err(reject(self, ControlErrorCode::UnknownWindow));
        };
        if !self.hierarchy.is_toplevel(key) {
            return Err(reject(self, ControlErrorCode::InvalidTarget));
        }
        if !self.core.scene.contains_key(&key) {
            return Err(reject(self, ControlErrorCode::WindowGone));
        }
        // Pinned no_screen_share window rule: never hand this window's pixels
        // to the native capture path; fail explicitly through the existing
        // bounded CaptureUnavailable result before any worker request or fd.
        if self.wm.window_no_screen_share(key) {
            return Err(reject(self, ControlErrorCode::CaptureUnavailable));
        }
        let Some(hierarchy) = self.capture_hierarchy_layers(key) else {
            return Err(reject(self, ControlErrorCode::WindowGone));
        };
        if let Some(expected) = expected_hierarchy_generation {
            if expected != hierarchy.hierarchy_generation {
                let outcome = CaptureOutcome::Rejected;
                self.capture_journal(outcome, window_id, 0, 0);
                return Err(CaptureStartError::stale_hierarchy(
                    expected,
                    hierarchy.hierarchy_generation,
                ));
            }
        }
        let layers = hierarchy.layers;
        let width = hierarchy.width;
        let height = hierarchy.height;
        let content_generation = capture_content_generation(&layers);
        if !capture_geometry_fits(width, height) {
            return Err(reject(self, ControlErrorCode::CaptureTooLarge));
        }
        let presenter_supported = matches!(
            self.presenter.current(),
            PresenterMode::Software | PresenterMode::Nested
        );
        if self.config.in_process_presenter
            || !presenter_supported
            || self.core.phase != WorkerPhase::Running
            || self.worker.ipc.is_none()
        {
            return Err(reject(self, ControlErrorCode::CaptureUnavailable));
        }
        let pending_bytes = pending_capture_payload_bytes(
            self.capture_pending
                .values()
                .map(|pending| (pending.width, pending.height)),
        );
        if self.capture_pending.len() >= MAX_PENDING_CAPTURES
            || !capture_pending_budget_allows(pending_bytes, width, height)
        {
            return Err(reject(self, ControlErrorCode::Busy));
        }
        let capture_id = self.next_capture_seq.max(1);
        self.next_capture_seq = capture_id.saturating_add(1);
        let output_fd = match memfd_create(
            "pikes-capture",
            MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
        ) {
            Ok(fd) => fd,
            Err(_) => {
                return Err(reject(self, ControlErrorCode::CaptureUnavailable));
            }
        };
        if !self.send_capture_request(capture_id, width, height, 0xff00_0000, &layers, &output_fd) {
            self.worker.shadow.remove_capture(capture_id);
            self.flush_arena_retire();
            self.capture_journal(CaptureOutcome::Unavailable, window_id, width, height);
            return Err(CaptureStartError::code(
                ControlErrorCode::CaptureUnavailable,
            ));
        }
        let pending = PendingCapture {
            window_id,
            width,
            height,
            origin_x: hierarchy.origin_x,
            origin_y: hierarchy.origin_y,
            layers: layers.len() as u32,
            content_generation,
            geometry_generation: self.layout_generation,
            hierarchy_generation: hierarchy.hierarchy_generation,
            worker_epoch: self.core.epoch.0,
            output_fd,
            started: Instant::now(),
        };
        self.capture_pending.insert(capture_id, pending);
        self.capture_journal(CaptureOutcome::Requested, window_id, width, height);
        Ok(capture_id)
    }

    fn take_capture_pending(&mut self, epoch: u64, capture_id: u64) -> Option<PendingCapture> {
        if epoch != self.core.epoch.0 {
            return None;
        }
        let pending = self.capture_pending.remove(&capture_id)?;
        self.worker.shadow.remove_capture(capture_id);
        self.flush_arena_retire();
        Some(pending)
    }

    pub(super) fn capture_finish_success(
        &mut self,
        epoch: u64,
        capture_id: u64,
        width: u32,
        height: u32,
        byte_len: u64,
        hash: u64,
    ) {
        let Some(pending) = self.take_capture_pending(epoch, capture_id) else {
            return;
        };
        if self.session_locked() {
            let done = self.capture_fail(pending, CaptureOutcome::Unavailable);
            self.capture_done.insert(capture_id, done);
            return;
        }
        let valid = pending.width == width
            && pending.height == height
            && pending
                .output_fd
                .try_clone()
                .map(File::from)
                .ok()
                .is_some_and(|file| validate_capture_file(&file, width, height, byte_len, hash));
        if !valid {
            let done = self.capture_fail(pending, CaptureOutcome::Unavailable);
            self.capture_done.insert(capture_id, done);
            return;
        }
        let response = self.capture_success_json(&pending, capture_id, hash, byte_len);
        let window_id = pending.window_id;
        let output_fd = pending.output_fd;
        self.capture_done.insert(
            capture_id,
            CaptureDone {
                response,
                fd: Some(output_fd),
                pending_journal: Some((window_id, width, height)),
            },
        );
    }

    pub(super) fn capture_finish_failed(&mut self, epoch: u64, capture_id: u64, _code: u32) {
        let Some(pending) = self.take_capture_pending(epoch, capture_id) else {
            return;
        };
        let done = self.capture_fail(pending, CaptureOutcome::Unavailable);
        self.capture_done.insert(capture_id, done);
    }

    /// Fail every pending capture with explicit unavailable freshness (worker
    /// failure/replacement, stall timeout or renderer unavailability). No
    /// pixels are fabricated and retained snapshot state is left untouched.
    pub(super) fn capture_fail_pending(&mut self) {
        let pending: Vec<(u64, PendingCapture)> = std::mem::take(&mut self.capture_pending)
            .into_iter()
            .collect();
        if pending.is_empty() {
            self.screencopy_fail_all();
            return;
        }
        for (capture_id, capture) in pending {
            self.worker.shadow.remove_capture(capture_id);
            let done = self.capture_fail(capture, CaptureOutcome::Unavailable);
            self.capture_done.insert(capture_id, done);
        }
        self.screencopy_fail_all();
        self.flush_arena_retire();
    }

    /// Lock engagement fail-closed transition: in addition to failing pending
    /// work, withdraw every completed capture whose result has not yet been
    /// released. Once lock engagement takes effect, no capture result admitted
    /// before it may be delivered, including an already-materialized success
    /// response or prepared descriptor. Such results become explicit
    /// `capture_unavailable` (freshness `unavailable`) without pixels and the
    /// withheld success is never journaled.
    pub(super) fn capture_fail_on_lock(&mut self) {
        self.capture_fail_pending();
        let locked_response = self.capture_error_json(
            ControlErrorCode::CaptureUnavailable,
            Some(CAPTURE_FRESHNESS_UNAVAILABLE),
            None,
            None,
        );
        let done = std::mem::take(&mut self.capture_done);
        let mut kept = BTreeMap::new();
        let mut scrubbed = Vec::new();
        for (capture_id, mut entry) in done {
            if entry.fd.is_some() || entry.pending_journal.is_some() {
                if let Some(meta) = entry.pending_journal.take() {
                    scrubbed.push(meta);
                }
                entry.fd = None;
                entry.response = locked_response.clone();
            }
            kept.insert(capture_id, entry);
        }
        self.capture_done = kept;
        let mut scrubbed_conns = Vec::new();
        for conn in &mut self.control_pending {
            if conn.responded && conn.response_fd.is_some() && !conn.fd_sent {
                conn.response_fd = None;
                conn.response = locked_response.as_bytes().to_vec();
                conn.response_offset = 0;
                if let Some(meta) = conn.capture_pending_journal.take() {
                    scrubbed_conns.push(meta);
                }
            }
        }
        for (window_id, width, height) in scrubbed.into_iter().chain(scrubbed_conns) {
            self.capture_journal(CaptureOutcome::Unavailable, window_id, width, height);
        }
    }

    /// Move a finished capture result onto its waiting control connection.
    /// Lock state is re-checked at delivery so no success/descriptor can be
    /// released after lock engagement, even without a prior scrub.
    pub(super) fn deliver_capture_result(&mut self, conn: &mut ControlConnection, capture_id: u64) {
        let Some(mut done) = self.capture_done.remove(&capture_id) else {
            return;
        };
        conn.capture = None;
        let locked = self.session_locked();
        if locked && (done.fd.is_some() || done.pending_journal.is_some()) {
            if let Some((window_id, width, height)) = done.pending_journal.take() {
                self.capture_journal(CaptureOutcome::Unavailable, window_id, width, height);
            }
            done.fd = None;
            done.response = self.capture_error_json(
                ControlErrorCode::CaptureUnavailable,
                Some(CAPTURE_FRESHNESS_UNAVAILABLE),
                None,
                None,
            );
        }
        conn.response_fd = done.fd;
        conn.capture_pending_journal = done.pending_journal;
        conn.response = if done.response.len() > super::MAX_CONTROL_RESPONSE_BYTES {
            conn.response_fd = None;
            conn.capture_pending_journal = None;
            b"err response too large\n".to_vec()
        } else {
            done.response.into_bytes()
        };
        conn.responded = true;
    }

    /// Emit the withheld success journal record only once the response and its
    /// descriptor were actually released (or record unavailable on failure).
    pub(super) fn finish_capture_delivery_journal(&mut self, conn: &mut ControlConnection) {
        if let Some((window_id, width, height)) = conn.capture_pending_journal.take() {
            let outcome = if conn.fd_sent {
                CaptureOutcome::FreshWorker
            } else {
                CaptureOutcome::Unavailable
            };
            self.capture_journal(outcome, window_id, width, height);
        }
    }

    pub(super) fn capture_expire(&mut self, now: Instant) {
        let expired: Vec<u64> = self
            .capture_pending
            .iter()
            .filter(|(_, pending)| now.duration_since(pending.started) >= CAPTURE_TIMEOUT)
            .map(|(id, _)| *id)
            .collect();
        for capture_id in expired {
            if let Some(pending) = self.capture_pending.remove(&capture_id) {
                self.worker.shadow.remove_capture(capture_id);
                let done = self.capture_fail(pending, CaptureOutcome::Unavailable);
                self.capture_done.insert(capture_id, done);
            }
        }
        self.screencopy_expire(now);
        self.flush_arena_retire();
    }

    pub(super) fn capture_abort(&mut self, capture_id: u64) {
        self.capture_done.remove(&capture_id);
        if self.capture_pending.remove(&capture_id).is_some() {
            self.worker.shadow.remove_capture(capture_id);
            self.flush_arena_retire();
        }
    }

    pub(super) fn capture_drain_transport(&mut self) {
        self.capture_pending.clear();
        self.capture_done.clear();
        self.screencopy_drain_transport();
    }
}

/// Write a bounded control response, attaching an optional capture image
/// descriptor once via `SCM_RIGHTS` on the first successful send. Returns true
/// when the connection is done (full response written or write error).
pub(super) fn write_control_response(
    conn: &mut ControlConnection,
    write_budget: &mut usize,
    now: Instant,
) -> bool {
    loop {
        if conn.response_offset >= conn.response.len() {
            conn.response_fd = None;
            return true;
        }
        if *write_budget == 0 {
            return false;
        }
        let end = (conn.response_offset + *write_budget).min(conn.response.len());
        if !conn.fd_sent {
            if let Some(fd) = conn.response_fd.as_ref() {
                let iov = [IoSlice::new(&conn.response[conn.response_offset..end])];
                let mut cmsg_space =
                    [MaybeUninit::<u8>::uninit(); rustix::cmsg_space!(ScmRights(1))];
                let mut ctrl = SendAncillaryBuffer::new(&mut cmsg_space);
                let fds = [fd.as_fd()];
                if !ctrl.push(SendAncillaryMessage::ScmRights(&fds)) {
                    conn.response_fd = None;
                    return true;
                }
                match sendmsg(
                    conn.stream.as_fd(),
                    &iov,
                    &mut ctrl,
                    SendFlags::DONTWAIT | SendFlags::NOSIGNAL,
                ) {
                    Ok(0) => {
                        conn.response_fd = None;
                        return true;
                    }
                    Ok(n) => {
                        conn.response_offset += n;
                        *write_budget -= n;
                        conn.fd_sent = true;
                        conn.note_progress(now);
                    }
                    Err(Errno::INTR) => continue,
                    Err(Errno::AGAIN) => return false,
                    Err(_) => {
                        conn.response_fd = None;
                        return true;
                    }
                }
                continue;
            }
        }
        match conn.stream.write(&conn.response[conn.response_offset..end]) {
            Ok(0) => {
                conn.response_fd = None;
                return true;
            }
            Ok(n) => {
                conn.response_offset += n;
                *write_budget -= n;
                conn.note_progress(now);
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return false,
            Err(_) => {
                conn.response_fd = None;
                return true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_capture_payload_bytes_sums_and_saturates() {
        assert_eq!(pending_capture_payload_bytes(std::iter::empty()), 0);
        assert_eq!(
            pending_capture_payload_bytes([(1920, 1080)].into_iter()),
            1920 * 1080 * 3
        );
        assert_eq!(
            pending_capture_payload_bytes([(5120, 2880), (5120, 2880)].into_iter()),
            capture_payload_bytes(5120, 2880).unwrap() * 2
        );
        assert_eq!(
            pending_capture_payload_bytes([(u32::MAX, u32::MAX)].into_iter()),
            usize::MAX
        );
        assert_eq!(
            pending_capture_payload_bytes([(1920, 1080), (u32::MAX, u32::MAX)].into_iter()),
            usize::MAX
        );
    }

    fn recv_control_response_with_fds(stream: &UnixStream) -> (String, usize) {
        use rustix::net::{recvmsg, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags};
        use std::io::IoSliceMut;
        use std::mem::MaybeUninit;
        let mut out = String::new();
        let mut fds = 0usize;
        let mut buf = [0u8; 2048];
        loop {
            let mut cmsg_space = [MaybeUninit::<u8>::uninit(); rustix::cmsg_space!(ScmRights(4))];
            let mut ctrl = RecvAncillaryBuffer::new(&mut cmsg_space);
            let mut iov = [IoSliceMut::new(&mut buf)];
            let result = match recvmsg(stream.as_fd(), &mut iov, &mut ctrl, RecvFlags::CMSG_CLOEXEC)
            {
                Ok(result) => result,
                Err(rustix::io::Errno::INTR) => continue,
                Err(e) => panic!("test recvmsg: {e}"),
            };
            for ancillary in ctrl.drain() {
                if let RecvAncillaryMessage::ScmRights(iter) = ancillary {
                    fds += iter.count();
                }
            }
            if result.bytes == 0 {
                break;
            }
            out.push_str(&String::from_utf8_lossy(&buf[..result.bytes]));
        }
        (out, fds)
    }

    fn unit_control_pair(now: Instant) -> (ControlConnection, UnixStream) {
        let (server, peer) = UnixStream::pair().expect("control pair");
        server.set_nonblocking(true).expect("nonblocking control");
        (ControlConnection::new(server, None, now), peer)
    }

    fn capture_journal_unavailable(state: &SessionState, window_id: u64) -> bool {
        state.journal.iter().any(|record| {
            record.kind == crate::core::journal::JournalKind::Capture
                && record.a == crate::core::journal::CaptureOutcome::Unavailable as u64
                && record.b == window_id
        })
    }

    #[test]
    fn lock_transition_withdraws_completed_capture_before_delivery() {
        let (mut state, display, runtime_dir) = crate::session::tests::test_session_arena();
        let now = Instant::now();
        let (mut conn, peer) = unit_control_pair(now);
        let fd = memfd_create("pikes-test-capture", MemfdFlags::CLOEXEC).expect("memfd");
        state.capture_done.insert(
            42,
            CaptureDone {
                response: "{\"ok\":true,\"op\":\"capture\",\"freshness\":\"fresh_worker\"}"
                    .to_string(),
                fd: Some(fd),
                pending_journal: Some((7, 80, 60)),
            },
        );
        conn.capture = Some(42);
        state.control_pending.push(conn);
        state.lock_phase = SessionLockPhase::Engaging;

        // Deterministic ordering: the worker completed a capture successfully,
        // then lock engagement took effect before the control response was
        // serviced. The completed result must be withdrawn without pixels.
        state.capture_fail_on_lock();
        let scrubbed = state.capture_done.get(&42).expect("scrubbed entry");
        assert!(scrubbed.fd.is_none(), "no descriptor may survive lock");
        assert!(scrubbed.pending_journal.is_none());
        assert!(scrubbed.response.contains("\"capture_unavailable\""));
        assert!(scrubbed.response.contains("\"freshness\":\"unavailable\""));
        assert!(!scrubbed.response.contains("fresh_worker"));
        assert!(capture_journal_unavailable(&state, 7));

        // Withdrawing is permanent: even if the lock is released before the
        // pending control connection is serviced, the pre-lock result must not
        // resurrect as a success.
        state.lock_phase = SessionLockPhase::Unlocked;
        state.service_control(now);
        let (text, fds) = recv_control_response_with_fds(&peer);
        assert_eq!(fds, 0, "locked capture must not release a descriptor");
        assert!(text.contains("\"error\":\"capture_unavailable\""), "{text}");
        assert!(text.contains("\"freshness\":\"unavailable\""), "{text}");
        assert!(!text.contains("image_hash"));
        assert!(state.capture_done.is_empty());
        assert!(state.control_pending.is_empty());

        drop(state);
        drop(peer);
        drop(display);
        let _ = std::fs::remove_dir_all(&runtime_dir);
    }

    #[test]
    fn lock_transition_scrubs_prepared_capture_response_before_fd_send() {
        let (mut state, display, runtime_dir) = crate::session::tests::test_session_arena();
        let now = Instant::now();
        let (mut conn, peer) = unit_control_pair(now);
        let fd = memfd_create("pikes-test-capture-prepared", MemfdFlags::CLOEXEC).expect("memfd");
        conn.response = b"{\"ok\":true,\"op\":\"capture\",\"freshness\":\"fresh_worker\"}".to_vec();
        conn.response_fd = Some(fd);
        conn.capture_pending_journal = Some((9, 40, 30));
        conn.responded = true;
        state.control_pending.push(conn);
        state.lock_phase = SessionLockPhase::Engaging;

        // The response was prepared while unlocked but its descriptor was not
        // yet sent (write-budget/deferred ordering). Lock engagement must
        // replace it with an error before any descriptor transfer.
        state.capture_fail_on_lock();
        let prepared = &state.control_pending[0];
        assert!(prepared.response_fd.is_none());
        assert!(prepared.capture_pending_journal.is_none());
        assert!(prepared.response.starts_with(b"{\"ok\":false"));
        assert_eq!(prepared.response_offset, 0);
        assert!(capture_journal_unavailable(&state, 9));

        state.service_control(now);
        let (text, fds) = recv_control_response_with_fds(&peer);
        assert_eq!(fds, 0, "no descriptor after lock");
        assert!(text.contains("\"error\":\"capture_unavailable\""), "{text}");
        assert!(!text.contains("fresh_worker"));
        assert!(state.control_pending.is_empty());

        drop(state);
        drop(peer);
        drop(display);
        let _ = std::fs::remove_dir_all(&runtime_dir);
    }

    #[test]
    fn locked_service_control_refuses_capture_done_without_prior_scrub() {
        let (mut state, display, runtime_dir) = crate::session::tests::test_session_arena();
        let now = Instant::now();
        let (mut conn, peer) = unit_control_pair(now);
        let fd = memfd_create("pikes-test-capture-late", MemfdFlags::CLOEXEC).expect("memfd");
        state.capture_done.insert(
            43,
            CaptureDone {
                response: "{\"ok\":true,\"op\":\"capture\",\"freshness\":\"fresh_worker\"}"
                    .to_string(),
                fd: Some(fd),
                pending_journal: Some((11, 64, 32)),
            },
        );
        conn.capture = Some(43);
        state.control_pending.push(conn);
        state.lock_phase = SessionLockPhase::Locked;

        // Defense in depth: even if a success somehow survived to delivery,
        // service_control re-checks lock state and refuses the descriptor.
        state.service_control(now);
        let (text, fds) = recv_control_response_with_fds(&peer);
        assert_eq!(fds, 0, "locked delivery must not attach a descriptor");
        assert!(text.contains("\"error\":\"capture_unavailable\""), "{text}");
        assert!(text.contains("\"freshness\":\"unavailable\""), "{text}");
        assert!(!text.contains("fresh_worker"));
        assert!(capture_journal_unavailable(&state, 11));
        assert!(state.capture_done.is_empty());
        assert!(state.control_pending.is_empty());

        drop(state);
        drop(peer);
        drop(display);
        let _ = std::fs::remove_dir_all(&runtime_dir);
    }
}
