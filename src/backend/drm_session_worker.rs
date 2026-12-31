//! Guest-only presentation worker for the integrated session court.
//!
//! Compiled only with the non-default `drm-session-court` feature. The worker
//! plugs into the existing production authority/worker IPC (`WorkerOptions`,
//! `Hello`/`Present`/`Remove`/`Ready`/`Presented` over the authority-created
//! `SOCK_SEQPACKET` pair, sealed snapshot descriptors on the `copy`
//! transport) and presents the committed scene on the guest VKMS device with
//! real atomic KMS commits, page-flip/vblank events and CRTC + writeback
//! out-fences.
//!
//! Framebuffer retirement is gated on flip + vblank + signaled out-fence
//! evidence; the direct DRM ioctl path captures the atomic `OUT_FENCE_PTR` and
//! `WRITEBACK_OUT_FENCE_PTR` descriptors that pinned Smithay 0.7.1 does not
//! expose (`D31`). A worker death owns its DRM fd; SIGKILL closes it and the
//! replacement worker allocates fresh framebuffers and never reuses old-epoch
//! storage. All evidence is synthetic/virtual-kernel (VKMS in QEMU TCG).

use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::drm_court::{dmabuf_sync, kv_get, recv_msg, send_msg};
use super::drm_probe::{
    add_fb, add_fb2_handle, build_modeset_request, create_dumb, crtc_get_sequence, destroy_blob,
    destroy_dumb, find_plan, fourcc, gem_close, get_fb2, get_version, io_err, open_path, poll_fd,
    prime_fd_to_handle, request_vblank_event, resources, rmfb, set_client_cap, set_master,
    wait_event, EventPayload, Mapping, ModesetPlan, DMA_BUF_SYNC_WRITE, DRM_CLIENT_CAP_ATOMIC,
    DRM_CLIENT_CAP_UNIVERSAL_PLANES, DRM_CLIENT_CAP_WRITEBACK_CONNECTORS, DRM_EVENT_FLIP_COMPLETE,
    DRM_EVENT_VBLANK, DRM_FORMAT_XRGB8888, DRM_MODE_ATOMIC_ALLOW_MODESET, DRM_MODE_ATOMIC_NONBLOCK,
    DRM_MODE_PAGE_FLIP_EVENT,
};
use super::drm_session_court::{seqpacket_connect, PREFIX};
use super::drm_session_keeper::{KeeperPool, KEEPER_ENV};
use super::software::compose_views_into;
use super::worker::{
    load_pixels, report_presentation_with_fault, worker_send, FaultPoint, FaultState,
    ImportedLayer, WorkerOptions,
};
#[cfg(feature = "lab-hooks")]
use crate::backend::worker::FAULT_EXIT_START;
use crate::core::MAX_LAYERS;
use crate::ipc::{recv_message_into, IpcError, Message};

const ORACLE_ENV: &str = "PIKES_DRM_SESSION_ORACLE_SOCK";
const BOUNDARY_ENV: &str = "PIKES_DRM_SESSION_BOUNDARY";
const EVIDENCE_ENV: &str = "PIKES_DRM_SESSION_EVIDENCE";
const FAULT_ENV: &str = "PIKES_DRM_SESSION_FAULT";
const WAIT_MS: i32 = 2000;
const FENCE_WAIT_MS: i32 = 1200;
const BOUNDARY_WAIT: Duration = Duration::from_secs(20);
/// A replacement worker can race the dead epoch's deferred DRM file cleanup
/// (which clears the previous framebuffer from KMS state after the old master
/// fd is released). Retrying the whole atomic commit/flip/vblank/fence sequence
/// a bounded number of times clears that transient without releasing any
/// framebuffer while a flip or fence may still be pending.
const MAX_PRESENT_ATTEMPTS: u32 = 3;
const PRESENT_RETRY_DELAY: Duration = Duration::from_millis(50);
const VBLANK_RETRY_WINDOW: Duration = Duration::from_millis(500);

fn guard_discard(fd: RawFd, fb: u32, dumb_handle: u32) {
    if fb != 0 {
        let _ = rmfb(fd, fb);
    }
    if dumb_handle != 0 {
        let _ = destroy_dumb(fd, dumb_handle);
    }
}

struct EvidenceLog {
    file: Option<File>,
}

impl EvidenceLog {
    fn open() -> Self {
        let path = env::var_os(EVIDENCE_ENV).map(PathBuf::from);
        let file = path.and_then(|p| OpenOptions::new().create(true).append(true).open(p).ok());
        Self { file }
    }

    fn line(&mut self, text: String) {
        let text = text.trim_end().to_string();
        if let Some(file) = self.file.as_mut() {
            let mut record = text.clone();
            record.push('\n');
            let _ = file.write_all(record.as_bytes());
            let _ = file.flush();
        }
        eprintln!("{PREFIX}-WORKER: {text}");
        let _ = io::stderr().flush();
    }
}

struct BoundaryControl {
    path: Option<PathBuf>,
}

impl BoundaryControl {
    fn from_env() -> Self {
        Self {
            path: env::var_os(BOUNDARY_ENV).map(PathBuf::from),
        }
    }

    fn armed_stage(&self) -> Option<String> {
        let path = self.path.as_ref()?;
        let text = fs::read_to_string(path).ok()?;
        let stage = text.trim().to_string();
        if stage.is_empty() {
            None
        } else {
            Some(stage)
        }
    }

    fn trigger(
        &self,
        stage: &str,
        epoch: u64,
        seq: u64,
        extra: Option<&str>,
    ) -> Result<(), String> {
        let Some(path) = self.path.as_ref() else {
            return Ok(());
        };
        // Consume the arm before pausing so a replacement worker never replays
        // the same boundary after the coordinator kills this process.
        let _ = fs::remove_file(path);
        let mut hit = path.as_os_str().to_os_string();
        hit.push(".hit");
        let mut rel = path.as_os_str().to_os_string();
        rel.push(".release");
        let hit_path = PathBuf::from(hit);
        let rel_path = PathBuf::from(rel);
        let mut tmp_os = hit_path.as_os_str().to_os_string();
        tmp_os.push(".tmp");
        let tmp_path = PathBuf::from(tmp_os);
        // Publish the hit marker atomically so the coordinator never observes
        // an existing-but-empty marker before the fields are written.
        let extra_field = extra.map(|e| format!(" {e}")).unwrap_or_default();
        fs::write(
            &tmp_path,
            format!(
                "stage={stage} epoch={epoch} seq={seq} pid={}{extra_field}\n",
                std::process::id()
            ),
        )
        .map_err(|e| format!("write boundary hit tmp: {e}"))?;
        fs::rename(&tmp_path, &hit_path).map_err(|e| format!("publish boundary hit: {e}"))?;
        let deadline = Instant::now() + BOUNDARY_WAIT;
        while !rel_path.exists() {
            if Instant::now() >= deadline {
                let _ = fs::remove_file(&hit_path);
                return Err(format!("boundary {stage} release timeout"));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let _ = fs::remove_file(&rel_path);
        let _ = fs::remove_file(&hit_path);
        Ok(())
    }
}

struct VkmsState {
    fd: OwnedFd,
    node: String,
    plan: ModesetPlan,
    mode_blob: u32,
    width: u32,
    height: u32,
    pitch: u32,
    out_fence_prop: u32,
    wb_connector: u32,
    wb_crtc_id_prop: u32,
    wb_fb_prop: u32,
    wb_fence_prop: u32,
    wb_handle: u32,
    wb_fb: u32,
    baseline_fbs: usize,
}

struct FrameHandle {
    fb: u32,
    dumb_handle: u32,
}

struct CommitEvidence {
    flip: EventPayload,
    vblank: EventPayload,
    crtc_seq: u64,
    crtc_seq_ns: i64,
}

enum AttemptError {
    /// The atomic commit ioctl itself was rejected; the new framebuffer was
    /// never installed and can be discarded safely on failure.
    BeforeCommit(String),
    /// The commit was accepted; a framebuffer or fence may still be pending in
    /// the kernel, so it must not be released or reused by the worker and a
    /// second attempt must not reuse it until retirement is proven.
    AfterCommit(String),
}

impl AttemptError {
    fn message(&self) -> &str {
        match self {
            AttemptError::BeforeCommit(m) | AttemptError::AfterCommit(m) => m,
        }
    }
}

/// Pure classification of a failed present attempt. `BeforeCommit` errors may
/// be retried within the bounded attempt budget; `AfterCommit` uncertainty is
/// always fatal for the epoch so no pending resource is ever reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AttemptDisposition {
    Retry,
    ExhaustedBeforeCommit,
    FatalAfterCommit,
}

fn attempt_disposition(
    err: &AttemptError,
    attempt_index: u32,
    max_attempts: u32,
) -> AttemptDisposition {
    match err {
        AttemptError::BeforeCommit(_) => {
            if attempt_index.saturating_add(1) < max_attempts {
                AttemptDisposition::Retry
            } else {
                AttemptDisposition::ExhaustedBeforeCommit
            }
        }
        AttemptError::AfterCommit(_) => AttemptDisposition::FatalAfterCommit,
    }
}

/// Proof required before a framebuffer can be recorded as retired. Only the
/// exact `ENOENT` errno proves absence; any other error leaves the resource
/// unproven and must fail the epoch without retirement evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RetirementProof {
    Retired,
    StillPresent,
    CheckFailed(i32),
}

fn classify_retirement(result: Result<(), i32>) -> RetirementProof {
    match result {
        Ok(()) => RetirementProof::StillPresent,
        Err(errno) if errno == libc::ENOENT => RetirementProof::Retired,
        Err(errno) => RetirementProof::CheckFailed(errno),
    }
}

fn evidence_token(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        if out.len() >= 160 {
            out.push_str("...");
            break;
        }
        if ch.is_whitespace() || ch.is_control() {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    if out.is_empty() {
        out.push('-');
    }
    out
}

/// Guest-test-only deterministic fault injection (feature-gated with the rest
/// of this module). A spec is read once per worker epoch from the file named by
/// `PIKES_DRM_SESSION_FAULT`; it has no production effect when the file is
/// absent or empty and never touches host state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FaultKind {
    BeforeCommitError,
    MissingCrtcFence,
    MissingWbFence,
    DelayedFlip,
    DelayedVblank,
    FenceNotSignaled,
    FenceWaitError,
    VblankIoctlError,
    CrtcSeqError,
    RetireGetfb2Error,
    RetireStillPresent,
}

impl FaultKind {
    fn name(self) -> &'static str {
        match self {
            FaultKind::BeforeCommitError => "before_commit_error",
            FaultKind::MissingCrtcFence => "missing_crtc_fence",
            FaultKind::MissingWbFence => "missing_wb_fence",
            FaultKind::DelayedFlip => "delayed_flip",
            FaultKind::DelayedVblank => "delayed_vblank",
            FaultKind::FenceNotSignaled => "fence_not_signaled",
            FaultKind::FenceWaitError => "fence_wait_error",
            FaultKind::VblankIoctlError => "vblank_ioctl_error",
            FaultKind::CrtcSeqError => "crtc_seq_error",
            FaultKind::RetireGetfb2Error => "retire_getfb2_error",
            FaultKind::RetireStillPresent => "retire_still_present",
        }
    }

    fn parse(value: &str) -> Result<Self, String> {
        Ok(match value {
            "before_commit_error" => FaultKind::BeforeCommitError,
            "missing_crtc_fence" => FaultKind::MissingCrtcFence,
            "missing_wb_fence" => FaultKind::MissingWbFence,
            "delayed_flip" => FaultKind::DelayedFlip,
            "delayed_vblank" => FaultKind::DelayedVblank,
            "fence_not_signaled" => FaultKind::FenceNotSignaled,
            "fence_wait_error" => FaultKind::FenceWaitError,
            "vblank_ioctl_error" => FaultKind::VblankIoctlError,
            "crtc_seq_error" => FaultKind::CrtcSeqError,
            "retire_getfb2_error" => FaultKind::RetireGetfb2Error,
            "retire_still_present" => FaultKind::RetireStillPresent,
            other => return Err(format!("unknown fault kind: {other}")),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FaultSpec {
    kind: Option<FaultKind>,
    epoch: Option<u64>,
    frame_seq: Option<u64>,
    phase: Option<bool>,
    attempts: u32,
    hits: u32,
    fired: bool,
}

impl Default for FaultSpec {
    fn default() -> Self {
        Self {
            kind: None,
            epoch: None,
            frame_seq: None,
            phase: None,
            attempts: 1,
            hits: 0,
            fired: false,
        }
    }
}

impl FaultSpec {
    fn load() -> Result<Self, String> {
        let Some(path) = env::var_os(FAULT_ENV).map(PathBuf::from) else {
            return Ok(Self::default());
        };
        let Ok(text) = fs::read_to_string(&path) else {
            return Ok(Self::default());
        };
        let text = text.trim();
        if text.is_empty() {
            return Ok(Self::default());
        }
        Self::parse(text)
    }

    fn parse(text: &str) -> Result<Self, String> {
        let mut spec = Self::default();
        for tok in text.split_whitespace() {
            let Some((key, value)) = tok.split_once('=') else {
                return Err(format!("malformed fault token: {tok}"));
            };
            match key {
                "kind" | "fault" => spec.kind = Some(FaultKind::parse(value)?),
                "epoch" => {
                    spec.epoch = Some(
                        value
                            .parse()
                            .map_err(|_| format!("invalid fault epoch: {value}"))?,
                    )
                }
                "frame_seq" => {
                    spec.frame_seq = Some(
                        value
                            .parse()
                            .map_err(|_| format!("invalid fault frame_seq: {value}"))?,
                    )
                }
                "phase" => {
                    spec.phase = Some(match value {
                        "scanout" => false,
                        "capture" => true,
                        _ => return Err(format!("invalid fault phase: {value}")),
                    })
                }
                "attempts" => {
                    let n: u32 = value
                        .parse()
                        .map_err(|_| format!("invalid fault attempts: {value}"))?;
                    if n == 0 || n > MAX_PRESENT_ATTEMPTS {
                        return Err(format!("fault attempts out of bounds: {n}"));
                    }
                    spec.attempts = n;
                }
                other => return Err(format!("unknown fault key: {other}")),
            }
        }
        if spec.kind.is_none() {
            return Err("fault spec missing kind".to_string());
        }
        Ok(spec)
    }

    fn matches(&self, epoch: u64, frame_seq: u64) -> Option<FaultKind> {
        let kind = self.kind?;
        if self.epoch.is_some_and(|want| want != epoch) {
            return None;
        }
        if self.frame_seq.is_some_and(|want| want != frame_seq) {
            return None;
        }
        Some(kind)
    }

    fn phase_matches(&self, writeback: bool) -> bool {
        self.phase.map(|p| p == writeback).unwrap_or(true)
    }

    /// Injection hook for the atomic commit ioctl error path. Fails the first
    /// `attempts` attempts of the matching phase; the caller's bounded retry
    /// loop decides whether another attempt is allowed.
    fn before_commit_error(
        &mut self,
        epoch: u64,
        frame_seq: u64,
        attempt_index: u32,
        writeback: bool,
    ) -> bool {
        if self.matches(epoch, frame_seq) != Some(FaultKind::BeforeCommitError)
            || !self.phase_matches(writeback)
            || attempt_index + 1 > self.attempts
        {
            return false;
        }
        self.hits = self.hits.saturating_add(1);
        true
    }

    fn take_fault(
        &mut self,
        kind: FaultKind,
        epoch: u64,
        frame_seq: u64,
        attempt_index: u32,
        writeback: bool,
    ) -> bool {
        if self.fired || attempt_index != 0 {
            return false;
        }
        if self.matches(epoch, frame_seq) != Some(kind) || !self.phase_matches(writeback) {
            return false;
        }
        self.fired = true;
        self.hits = self.hits.saturating_add(1);
        true
    }

    fn take_retire_fault(&mut self, kind: FaultKind, epoch: u64, frame_seq: u64) -> bool {
        if self.fired || self.matches(epoch, frame_seq) != Some(kind) {
            return false;
        }
        self.fired = true;
        self.hits = self.hits.saturating_add(1);
        true
    }

    fn hit_summary(&self) -> String {
        match self.kind {
            Some(kind) if self.hits > 0 => {
                format!("hit={} hits={}", kind.name(), self.hits)
            }
            _ => "hit=none hits=0".to_string(),
        }
    }
}

/// Wait for a DRM event matching `(ty, user_data)`, ignoring/discarding stale
/// events. When `drop_matching` is set (delayed-completion fault injection) the
/// matching event is consumed but not delivered, so the bounded wait times out
/// through the real timeout path.
fn wait_matching_event(
    fd: RawFd,
    want_ty: u32,
    want_user_data: u64,
    timeout_ms: i32,
    drop_matching: bool,
) -> Result<Option<EventPayload>, String> {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms.max(0) as u64);
    loop {
        let now = Instant::now();
        if now >= deadline {
            return Ok(None);
        }
        let remaining_ms = deadline
            .saturating_duration_since(now)
            .as_millis()
            .min(i32::MAX as u128) as i32;
        match wait_event(fd, remaining_ms.max(1))? {
            None => return Ok(None),
            Some(ev) if ev.ty == want_ty && ev.user_data == want_user_data => {
                if drop_matching {
                    continue;
                }
                return Ok(Some(ev));
            }
            // Event for an earlier attempt's token; keep waiting.
            Some(_) => continue,
        }
    }
}

/// Request a vblank event, retrying briefly on EINVAL while the CRTC's vblank
/// enable state settles after a replacement modeset.
fn request_vblank_retry(fd: RawFd, token: u64, inject_error: bool) -> Result<(), String> {
    if inject_error {
        return Err(format!(
            "WAIT_VBLANK: injected {}",
            io_err(&io::Error::from_raw_os_error(libc::EIO))
        ));
    }
    let deadline = Instant::now() + VBLANK_RETRY_WINDOW;
    loop {
        match request_vblank_event(fd, token) {
            Ok(()) => return Ok(()),
            Err(e) if e.raw_os_error() == Some(libc::EINVAL) && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => return Err(format!("WAIT_VBLANK: {}", io_err(&e))),
        }
    }
}

/// Best-effort bounded drain of an accepted commit's real completion events.
/// Used only by the synthetic missing-writeback-fence injection so a VKMS
/// writeback job is never left pending when the injected-fault epoch exits
/// (the documented VKMS composer limitation), while the result is still
/// classified as AfterCommit uncertainty with no retirement evidence.
fn drain_fences_only(crtc_fence: RawFd, wb_fence: RawFd) {
    let _ = poll_fd(crtc_fence, libc::POLLIN, FENCE_WAIT_MS);
    if wb_fence >= 0 {
        let _ = poll_fd(wb_fence, libc::POLLIN, FENCE_WAIT_MS);
    }
}

fn drain_accepted_commit(fd: RawFd, token: u64, crtc_fence: RawFd, wb_fence: RawFd) {
    let _ = wait_matching_event(fd, DRM_EVENT_FLIP_COMPLETE, token, WAIT_MS, false);
    let vblank_token = token ^ 0x5a5a_5a5a_5a5a_5a5a;
    if request_vblank_retry(fd, vblank_token, false).is_ok() {
        let _ = wait_matching_event(fd, DRM_EVENT_VBLANK, vblank_token, WAIT_MS, false);
    }
    drain_fences_only(crtc_fence, wb_fence);
}

/// Bounded wait on a fence that is deliberately never signaled (test-only
/// delayed-completion injection). Returns Ok(false) after the real poll timeout.
fn wait_unsignaled_fence(timeout_ms: i32) -> io::Result<bool> {
    let mut fds = [0i32; 2];
    // SAFETY: `fds` is a valid two-element array for pipe2 to fill.
    let rc = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    let read_fd = fds[0];
    let write_fd = fds[1];
    let result = poll_fd(read_fd, libc::POLLIN, timeout_ms).map(|r| r & libc::POLLIN != 0);
    // SAFETY: both descriptors are owned by this function and no longer used.
    unsafe {
        libc::close(read_fd);
        libc::close(write_fd);
    }
    result
}

struct GuestWorker {
    epoch: u64,
    ipc: OwnedFd,
    _output: File,
    trace_path: Option<PathBuf>,
    trace_buf: String,
    layers: Vec<ImportedLayer>,
    import_mapped: bool,
    recv_buf: Vec<u8>,
    send_buf: Vec<u8>,
    frame_seq: u64,
    started: Instant,
    fault: FaultState,
    boundary: BoundaryControl,
    evidence: EvidenceLog,
    drm: VkmsState,
    drm_fault: FaultSpec,
    current: Option<FrameHandle>,
    live_source_fbs: u32,
    keeper_source: Option<KeeperPool>,
    abandon_drm_cleanup: bool,
}

impl Drop for GuestWorker {
    fn drop(&mut self) {
        self.flush_trace();
        if self.abandon_drm_cleanup {
            // A pending flip/fence or unproven retirement may still reference
            // this epoch's framebuffers: do not issue explicit RMFB/GEM_CLOSE
            // from userspace. Closing the owned DRM fd below hands cleanup to
            // the kernel under the owner-death-no-reuse rule, and no receipt
            // claims retirement.
            return;
        }
        let fd = self.drm.fd.as_raw_fd();
        if self.keeper_source.is_none() {
            if let Some(prev) = self.current.take() {
                let _ = rmfb(fd, prev.fb);
                let _ = destroy_dumb(fd, prev.dumb_handle);
            }
        } else {
            // Keeper-owned source framebuffers are never removed by the worker
            // (owner-death-no-reuse is replaced by keeper lifetime for this
            // guest-only synthetic VKMS workaround).
            let _ = self.current.take();
        }
        if self.drm.wb_fb != 0 {
            let _ = rmfb(fd, self.drm.wb_fb);
            self.drm.wb_fb = 0;
        }
        if self.drm.wb_handle != 0 {
            let _ = gem_close(fd, self.drm.wb_handle);
            self.drm.wb_handle = 0;
        }
        if self.drm.mode_blob != 0 {
            let _ = destroy_blob(fd, self.drm.mode_blob);
            self.drm.mode_blob = 0;
        }
    }
}

fn setup_vkms() -> Result<VkmsState, String> {
    let mut names: Vec<String> = Vec::new();
    if let Ok(entries) = fs::read_dir("/dev/dri") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("card") {
                names.push(name);
            }
        }
    }
    names.sort();
    let mut chosen: Option<(String, OwnedFd, String)> = None;
    let mut listing = Vec::new();
    for name in &names {
        let path = Path::new("/dev/dri").join(name);
        let Ok(fd) = open_path(&path, libc::O_RDWR) else {
            listing.push(format!("{name}=open_err"));
            continue;
        };
        match get_version(fd.as_raw_fd()) {
            Ok((driver, _date, _desc)) => {
                listing.push(format!("{name}={driver}"));
                if chosen.is_none() && driver == "vkms" {
                    chosen = Some((name.clone(), fd, driver));
                }
            }
            Err(e) => listing.push(format!("{name}=version_err({})", io_err(&e))),
        }
    }
    let Some((node, fd, _driver)) = chosen else {
        return Err(format!(
            "no vkms card node in /dev/dri (scan=[{}])",
            listing.join(",")
        ));
    };
    let raw = fd.as_raw_fd();
    // A killed previous epoch's DRM master release can still be completing when
    // the replacement worker starts (D38 dead-epoch KMS cleanup race). Retry a
    // bounded number of EBUSY attempts in the guest fixture before failing the
    // epoch; this never reuses any framebuffer or previous-epoch resource.
    let mut master_attempts = 0u32;
    loop {
        match set_master(raw) {
            Ok(()) => break,
            Err(e) if e.raw_os_error() == Some(libc::EBUSY) && master_attempts < 40 => {
                master_attempts += 1;
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => {
                return Err(format!("SET_MASTER on {node}: {}", io_err(&e)));
            }
        }
    }
    for cap in [
        DRM_CLIENT_CAP_UNIVERSAL_PLANES,
        DRM_CLIENT_CAP_ATOMIC,
        DRM_CLIENT_CAP_WRITEBACK_CONNECTORS,
    ] {
        if let Err(e) = set_client_cap(raw, cap, 1) {
            if cap != DRM_CLIENT_CAP_WRITEBACK_CONNECTORS {
                return Err(format!("SET_CLIENT_CAP {cap}: {}", io_err(&e)));
            }
        }
    }
    let res = resources(raw).map_err(|e| format!("GETRESOURCES: {}", io_err(&e)))?;
    let baseline_fbs = res.fbs.len();
    let plan = find_plan(raw, &res)?;
    let width = plan.width();
    let height = plan.height();
    let pitch = width
        .checked_mul(4)
        .ok_or_else(|| "pitch overflow".to_string())?;
    let out_fence_prop = plan
        .crtc_props
        .find("OUT_FENCE_PTR")
        .map(|p| p.id)
        .ok_or_else(|| "VKMS CRTC has no OUT_FENCE_PTR property".to_string())?;
    let wb = plan
        .writeback
        .as_ref()
        .ok_or_else(|| "VKMS writeback connector missing".to_string())?;
    let wb_fence_prop = wb
        .fence_prop
        .ok_or_else(|| "VKMS writeback connector has no WRITEBACK_OUT_FENCE_PTR".to_string())?;
    let wb_connector = wb.connector_id;
    let wb_crtc_id_prop = wb.crtc_id_prop;
    let wb_fb_prop = wb.fb_prop;
    let mode_blob = plan
        .mode_blob(raw)
        .map_err(|e| format!("mode blob: {}", io_err(&e)))?;
    Ok(VkmsState {
        fd,
        node,
        plan,
        mode_blob,
        width,
        height,
        pitch,
        out_fence_prop,
        wb_connector,
        wb_crtc_id_prop,
        wb_fb_prop,
        wb_fence_prop,
        wb_handle: 0,
        wb_fb: 0,
        baseline_fbs,
    })
}

/// Connect to the independent oracle process and receive its writeback target
/// dma-buf descriptor. The oracle clears its own target to a sentinel before
/// returning the descriptor, so any expected pixels later observed by the
/// oracle must have been written after this worker epoch started.
fn oracle_handshake(epoch: u64) -> Result<(OwnedFd, u32, u32, String), String> {
    let sock = env::var_os(ORACLE_ENV)
        .ok_or_else(|| format!("{ORACLE_ENV} is not set (guest session court only)"))?;
    let conn = seqpacket_connect(Path::new(&sock))?;
    send_msg(
        conn.as_raw_fd(),
        &format!("WORKER epoch={epoch} pid={}", std::process::id()),
        &[],
    )
    .map_err(|e| format!("oracle worker hello: {}", io_err(&e)))?;
    let (msg, mut fds) = recv_msg(conn.as_raw_fd(), WAIT_MS)?;
    if !msg.starts_with("WB_OK ") {
        return Err(format!("oracle handshake failed: {msg}"));
    }
    let width = kv_get(&msg, "width")
        .ok_or_else(|| "oracle WB_OK missing width".to_string())?
        .parse::<u32>()
        .map_err(|_| "oracle WB_OK bad width".to_string())?;
    let height = kv_get(&msg, "height")
        .ok_or_else(|| "oracle WB_OK missing height".to_string())?
        .parse::<u32>()
        .map_err(|_| "oracle WB_OK bad height".to_string())?;
    if fds.len() != 1 {
        return Err(format!(
            "oracle WB_OK expected 1 descriptor, got {}",
            fds.len()
        ));
    }
    Ok((fds.remove(0), width, height, msg))
}

fn fence_pending_state(fence: &Option<OwnedFd>) -> &'static str {
    match fence {
        Some(f) => match poll_fd(f.as_raw_fd(), libc::POLLIN, 0) {
            Ok(r) if r & libc::POLLIN != 0 => "signaled",
            _ => "pending",
        },
        None => "none",
    }
}

impl GuestWorker {
    /// Buffered per-worker epoch trace. Kept in memory during the hot path and
    /// flushed once on exit so it never perturbs presentation timing; only a
    /// failed court run emits it.
    fn trace(&mut self, msg: &str) {
        if self.trace_path.is_some() {
            self.trace_buf
                .push_str(&format!("epoch{} {msg}\n", self.epoch));
        }
    }

    fn flush_trace(&mut self) {
        let Some(path) = self.trace_path.as_ref() else {
            return;
        };
        if self.trace_buf.is_empty() {
            return;
        }
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = file.write_all(self.trace_buf.as_bytes());
            let _ = file.flush();
        }
        self.trace_buf.clear();
    }

    fn send(&mut self, msg: &Message, fds: &[BorrowedFd<'_>]) -> Result<(), String> {
        worker_send(self.ipc.as_fd(), msg, fds, &mut self.send_buf)
    }

    fn boundary_hit(&mut self, stage: &str, seq: u64) -> Result<(), String> {
        self.boundary_hit_with(stage, seq, None)
    }

    fn boundary_hit_with(
        &mut self,
        stage: &str,
        seq: u64,
        extra: Option<&str>,
    ) -> Result<(), String> {
        if self.boundary.armed_stage().as_deref() != Some(stage) {
            return Ok(());
        }
        let extra_field = extra.map(|e| format!(" {e}")).unwrap_or_default();
        self.evidence.line(format!(
            "kind=boundary stage={stage} epoch={} seq={seq} pid={}{extra_field}",
            self.epoch,
            std::process::id()
        ));
        self.boundary.trigger(stage, self.epoch, seq, extra)
    }

    /// Emit a retirement-rejected receipt and mark the epoch fatal without
    /// recording any retirement evidence. The caller must let process exit
    /// return the DRM fd to the kernel under the owner-death-no-reuse rule.
    fn reject_retirement(
        &mut self,
        seq: u64,
        fb: u32,
        retired_fb: u32,
        getfb2_result: &str,
        detail: String,
    ) -> String {
        let fault = self.drm_fault.hit_summary();
        self.evidence.line(format!(
            "kind=retire_rejected epoch={} seq={seq} frame_seq={} fb={fb} retired_fb={retired_fb} verdict=rejected getfb2_result={} detail={} evidence=rejected fatal_epoch=yes {fault}",
            self.epoch,
            self.frame_seq,
            evidence_token(getfb2_result),
            evidence_token(&detail),
        ));
        self.abandon_drm_cleanup = true;
        detail
    }

    /// Compose the committed scene directly into a fresh VKMS dumb buffer,
    /// submit a real atomic commit with CRTC + writeback out-fences, wait for
    /// flip/vblank/fence evidence, then retire the previous framebuffer and
    /// report `Presented` over the production worker IPC.
    fn present_scene(&mut self, seq: u64, restore: bool) -> Result<bool, String> {
        self.trace(&format!("present_begin seq={seq} restore={restore}"));
        let fd = self.drm.fd.as_raw_fd();
        let width = self.drm.width;
        let height = self.drm.height;
        let pitch = self.drm.pitch;
        let frame_len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|p| p.checked_mul(4))
            .ok_or_else(|| "frame size overflow".to_string())?;
        let next_seq = self
            .frame_seq
            .checked_add(1)
            .ok_or_else(|| "frame sequence exhausted".to_string())?;
        let (fb, dumb_handle) = if self.keeper_source.is_some() {
            let epoch = self.epoch;
            let slot_idx;
            {
                let pool = self.keeper_source.as_mut().expect("keeper source present");
                let pool_len = pool.slot_count();
                let pair_count = (pool_len / 2).max(1);
                let pair = ((epoch as usize) % pair_count) * 2;
                slot_idx = (pair + ((next_seq as usize - 1) % 2)) % pool_len;
                let mut views = Vec::with_capacity(self.layers.len());
                for layer in &self.layers {
                    let pixels = layer
                        .pixels
                        .as_slice(None)
                        .ok_or_else(|| "imported snapshot pixels unavailable".to_string())?;
                    views.push(super::software::LayerView {
                        meta: layer.meta,
                        pixels,
                    });
                }
                let (map, _slot_fb) = pool.map_for_slot(slot_idx);
                let bytes = map.bytes_mut();
                if bytes.len() < frame_len {
                    return Err("keeper source slot buffer short".to_string());
                }
                if !compose_views_into(&mut bytes[..frame_len], width, height, &views) {
                    return Err("composition buffer geometry mismatch".to_string());
                }
                let slot = &pool.slots[slot_idx];
                dmabuf_sync(slot.fd(), DMA_BUF_SYNC_WRITE)
                    .map_err(|e| format!("keeper source sync write: {}", io_err(&e)))?;
            }
            let fb = self
                .keeper_source
                .as_ref()
                .expect("keeper source present")
                .slots[slot_idx]
                .fb;
            self.trace(&format!(
                "present_keeper_source seq={seq} epoch={epoch} slot={slot_idx} fb={fb}"
            ));
            (fb, 0u32)
        } else {
            let dumb = create_dumb(fd, width, height)
                .map_err(|e| format!("CREATE_DUMB: {}", io_err(&e)))?;
            if dumb.pitch != pitch {
                let _ = destroy_dumb(fd, dumb.handle);
                return Err(format!("dumb pitch {} != expected {pitch}", dumb.pitch));
            }
            let mut map = match Mapping::new(fd, dumb.map_offset, dumb.size) {
                Ok(map) => map,
                Err(e) => {
                    let _ = destroy_dumb(fd, dumb.handle);
                    return Err(format!("map dumb: {}", io_err(&e)));
                }
            };
            {
                let mut views = Vec::with_capacity(self.layers.len());
                for layer in &self.layers {
                    let pixels = layer
                        .pixels
                        .as_slice(None)
                        .ok_or_else(|| "imported snapshot pixels unavailable".to_string())?;
                    views.push(super::software::LayerView {
                        meta: layer.meta,
                        pixels,
                    });
                }
                let bytes = map.bytes_mut();
                if bytes.len() < frame_len
                    || !compose_views_into(&mut bytes[..frame_len], width, height, &views)
                {
                    drop(map);
                    let _ = destroy_dumb(fd, dumb.handle);
                    return Err("composition buffer geometry mismatch".to_string());
                }
            }
            let (fb, _method) = match add_fb(fd, &dumb, width, height) {
                Ok(v) => v,
                Err(e) => {
                    drop(map);
                    let _ = destroy_dumb(fd, dumb.handle);
                    return Err(format!("ADDFB: {}", io_err(&e)));
                }
            };
            let fb2 = match get_fb2(fd, fb) {
                Ok(v) => v,
                Err(e) => {
                    drop(map);
                    guard_discard(fd, fb, dumb.handle);
                    return Err(format!("GETFB2: {}", io_err(&e)));
                }
            };
            if fb2.width != width || fb2.height != height || fb2.pixel_format != DRM_FORMAT_XRGB8888
            {
                drop(map);
                guard_discard(fd, fb, dumb.handle);
                return Err(format!(
                    "new fb metadata mismatch {}x{} {}",
                    fb2.width,
                    fb2.height,
                    fourcc(fb2.pixel_format)
                ));
            }
            drop(map);
            self.frame_seq = next_seq;
            (fb, dumb.handle)
        };
        if self.keeper_source.is_some() {
            self.frame_seq = next_seq;
        }
        let mut committed: Option<CommitEvidence> = None;
        let mut used_attempt = 0u32;
        let mut before_commit_retries = 0u32;
        let mut last_err = String::new();
        for attempt in 0..MAX_PRESENT_ATTEMPTS {
            let base = ((self.epoch & 0xFFFF) << 48)
                | ((self.frame_seq & 0x3FFF_FFFF) << 18)
                | ((attempt as u64) << 2);
            self.trace(&format!(
                "present_attempt seq={seq} attempt={} fb={fb} token={base:#x}",
                attempt + 1
            ));
            // Phase 1: scanout-only atomic commit. The `submit` kill boundary
            // lands here so a killed epoch never leaves an in-flight VKMS
            // writeback composer job referencing this process's framebuffer.
            let outcome: Result<CommitEvidence, (&str, AttemptError)> =
                match self.commit_phase(fd, fb, base, seq, attempt, false, true) {
                    Ok(ev) => {
                        self.trace(&format!(
                            "present_scanout_ok seq={seq} attempt={} flip_seq={} vblank_seq={}",
                            attempt + 1,
                            ev.flip.sequence,
                            ev.vblank.sequence
                        ));
                        // Phase 2: re-commit the same scanned-out framebuffer with
                        // the writeback connector and capture the real kernel
                        // writeback job. Retirement is gated on this commit's flip,
                        // vblank, CRTC out-fence and writeback out-fence.
                        match self.commit_phase(fd, fb, base | 1, seq, attempt, true, false) {
                            Ok(evidence) => Ok(evidence),
                            Err(e) => Err(("capture", e)),
                        }
                    }
                    Err(e) => Err(("scanout", e)),
                };
            match outcome {
                Ok(evidence) => {
                    committed = Some(evidence);
                    used_attempt = attempt + 1;
                    break;
                }
                Err((phase_name, err)) => {
                    let disposition = attempt_disposition(&err, attempt, MAX_PRESENT_ATTEMPTS);
                    let message = err.message().to_string();
                    self.trace(&format!(
                        "attempt_err phase={phase_name} disposition={disposition:?} {message}"
                    ));
                    match disposition {
                        AttemptDisposition::FatalAfterCommit => {
                            let fault = self.drm_fault.hit_summary();
                            self.evidence.line(format!(
                                "kind=uncertain epoch={} seq={seq} frame_seq={} attempt={} phase={phase_name} fb={fb} dumb_handle={} class=after_commit quarantined_fb={fb} reused_pending=0 retire_evidence=none fatal_epoch=yes before_commit_retries={before_commit_retries} after_commit_uncertain=1 {fault} reason={}",
                                self.epoch,
                                self.frame_seq,
                                attempt + 1,
                                dumb_handle,
                                evidence_token(&message),
                            ));
                            // No retry, no retirement, no reuse of the pending
                            // framebuffer: the authority replaces the epoch.
                            self.abandon_drm_cleanup = true;
                            return Err(format!(
                                "present uncertain after commit (epoch={} seq={seq} phase={phase_name}): {message}",
                                self.epoch
                            ));
                        }
                        AttemptDisposition::Retry | AttemptDisposition::ExhaustedBeforeCommit => {
                            before_commit_retries = before_commit_retries.saturating_add(1);
                            let fault = self.drm_fault.hit_summary();
                            self.evidence.line(format!(
                                "kind=retry epoch={} seq={seq} frame_seq={} attempt={} phase={phase_name} class=before_commit before_commit_retries={before_commit_retries} reused_pending=0 {fault} reason={}",
                                self.epoch,
                                self.frame_seq,
                                attempt + 1,
                                evidence_token(&message),
                            ));
                            last_err = message;
                            if disposition == AttemptDisposition::ExhaustedBeforeCommit {
                                let fault = self.drm_fault.hit_summary();
                                self.evidence.line(format!(
                                    "kind=retry_exhausted epoch={} seq={seq} frame_seq={} fb={fb} dumb_handle={} attempts={MAX_PRESENT_ATTEMPTS} before_commit_retries={before_commit_retries} reused_pending=0 retire_evidence=none fatal_epoch=yes {fault} reason={}",
                                    self.epoch,
                                    self.frame_seq,
                                    dumb_handle,
                                    evidence_token(&last_err),
                                ));
                                self.abandon_drm_cleanup = true;
                                return Err(format!(
                                    "present failed after {MAX_PRESENT_ATTEMPTS} before-commit attempts: {last_err}"
                                ));
                            }
                        }
                    }
                }
            }
            if attempt + 1 < MAX_PRESENT_ATTEMPTS {
                std::thread::sleep(PRESENT_RETRY_DELAY);
            }
        }
        let Some(CommitEvidence {
            flip,
            vblank,
            crtc_seq,
            crtc_seq_ns,
        }) = committed
        else {
            // No accepted commit evidence; never RMFB/release the framebuffer
            // here while a flip or fence might still be pending. Process exit
            // lets the kernel own cleanup of this epoch's DRM file.
            self.abandon_drm_cleanup = true;
            return Err(format!(
                "present failed without commit evidence: {last_err}"
            ));
        };

        let owner_field = if self.keeper_source.is_some() {
            " source_fb_owner=keeper"
        } else {
            ""
        };
        self.trace(&format!(
            "present_prep seq={seq} fb={fb} attempts={used_attempt}"
        ));
        self.evidence.line(format!(
            "kind=prep epoch={} seq={seq} frame_seq={} fb={fb} attempts={used_attempt} flip_event=FLIP_COMPLETE flip_seq={} vblank=VBLANK vblank_seq={} crtc_seq={crtc_seq} crtc_seq_ns={crtc_seq_ns} out_fence=signaled wb_fence=signaled gate=flip+vblank+out_fence{owner_field}",
            self.epoch, self.frame_seq, flip.sequence, vblank.sequence
        ));
        self.boundary_hit("after_flip", seq)?;

        let mut retired_fb = 0u32;
        let mut getfb2_after = "na";
        if self.keeper_source.is_some() {
            let _ = self.current.take();
            self.current = Some(FrameHandle { fb, dumb_handle });
            let live_fbs = self
                .keeper_source
                .as_ref()
                .map(|p| p.slot_count() as u32)
                .unwrap_or(0)
                + 1; // keeper-owned source pool + persistent writeback fb
            self.trace(&format!("present_keeper_retain seq={seq} fb={fb}"));
            self.evidence.line(format!(
                "kind=retire epoch={} seq={seq} frame_seq={} fb={fb} retired_fb=0 getfb2_after_rmfb=na gate=flip+vblank+out_fence gate_ok=yes live_fbs={live_fbs} source_fb_owner=keeper keeper_fb_retained=yes reused_pending=0",
                self.epoch, self.frame_seq
            ));
        } else {
            if let Some(prev) = self.current.take() {
                if prev.fb != fb {
                    if let Err(e) = rmfb(fd, prev.fb) {
                        let detail = format!("RMFB prev {}: {}", prev.fb, io_err(&e));
                        let detail = self.reject_retirement(seq, fb, prev.fb, "na", detail);
                        return Err(detail);
                    }
                    let retire_error_injected = self.drm_fault.take_retire_fault(
                        FaultKind::RetireGetfb2Error,
                        self.epoch,
                        self.frame_seq,
                    );
                    let still_present_injected = !retire_error_injected
                        && self.drm_fault.take_retire_fault(
                            FaultKind::RetireStillPresent,
                            self.epoch,
                            self.frame_seq,
                        );
                    let proof_result: Result<(), i32> = if retire_error_injected {
                        Err(libc::EIO)
                    } else if still_present_injected {
                        Ok(())
                    } else {
                        match get_fb2(fd, prev.fb) {
                            Ok(_) => Ok(()),
                            Err(e) => Err(e.raw_os_error().unwrap_or(-1)),
                        }
                    };
                    match classify_retirement(proof_result) {
                        RetirementProof::Retired => {}
                        RetirementProof::StillPresent => {
                            let detail = format!("prev fb {} still present after RMFB", prev.fb);
                            let detail =
                                self.reject_retirement(seq, fb, prev.fb, "present", detail);
                            return Err(detail);
                        }
                        RetirementProof::CheckFailed(errno) => {
                            let detail = format!(
                                "retirement check for prev fb {} failed: {} (requires ENOENT)",
                                prev.fb,
                                io_err(&io::Error::from_raw_os_error(errno))
                            );
                            let getfb2_result = format!("err(errno={errno})");
                            let detail =
                                self.reject_retirement(seq, fb, prev.fb, &getfb2_result, detail);
                            return Err(detail);
                        }
                    }
                    if let Err(e) = destroy_dumb(fd, prev.dumb_handle) {
                        let detail =
                            format!("DESTROY_DUMB prev {}: {}", prev.dumb_handle, io_err(&e));
                        let detail = self.reject_retirement(seq, fb, prev.fb, "ENOENT", detail);
                        return Err(detail);
                    }
                    self.live_source_fbs = self.live_source_fbs.saturating_sub(1);
                    retired_fb = prev.fb;
                    getfb2_after = "ENOENT";
                }
            }
            self.current = Some(FrameHandle { fb, dumb_handle });
            self.live_source_fbs = self.live_source_fbs.saturating_add(1);
            let live_fbs = self.live_source_fbs.saturating_add(1); // + persistent writeback fb
            self.trace(&format!("present_retire seq={seq} fb={fb}"));
            self.evidence.line(format!(
            "kind=retire epoch={} seq={seq} frame_seq={} fb={fb} retired_fb={retired_fb} getfb2_after_rmfb={getfb2_after} gate=flip+vblank+out_fence gate_ok=yes live_fbs={live_fbs} reused_pending=0",
            self.epoch, self.frame_seq
        ));
        }
        self.boundary_hit("retiring", seq)?;

        if restore {
            self.fault.hit(FaultPoint::RestoreCompletion, self.epoch)?;
        }
        let outcome = report_presentation_with_fault(
            self.ipc.as_fd(),
            &mut self.send_buf,
            &mut self.fault,
            self.epoch,
            seq,
            self.frame_seq,
            self.started,
            crate::ipc::PresentedStats::full(),
        )?;
        self.trace(&format!("present_ack seq={seq} fb={fb}"));
        self.evidence.line(format!(
            "kind=ack epoch={} seq={seq} frame_seq={} fb={fb} callback=presented",
            self.epoch, self.frame_seq
        ));
        Ok(outcome.is_some())
    }

    /// Submit one atomic commit phase and collect flip/vblank/fence evidence.
    /// Scanout phases request only the CRTC out-fence; capture phases also
    /// attach the persistent writeback framebuffer and its out-fence. The
    /// caller owns bounded retry semantics.
    #[allow(clippy::too_many_arguments)]
    fn commit_phase(
        &mut self,
        fd: RawFd,
        fb: u32,
        token: u64,
        seq: u64,
        attempt: u32,
        writeback: bool,
        submit_boundary: bool,
    ) -> Result<CommitEvidence, AttemptError> {
        let phase = if writeback { "capture" } else { "scanout" };
        let mut crtc_fence: i32 = -1;
        let mut wb_fence: i32 = -1;
        let req = {
            let extra_crtc = [(
                self.drm.out_fence_prop,
                (&mut crtc_fence as *mut i32) as u64,
            )];
            let mut req =
                build_modeset_request(&self.drm.plan, fb, self.drm.mode_blob, &extra_crtc, &[]);
            if writeback {
                let wb_props = vec![
                    (self.drm.wb_crtc_id_prop, self.drm.plan.crtc_id as u64),
                    (self.drm.wb_fb_prop, self.drm.wb_fb as u64),
                    (self.drm.wb_fence_prop, (&mut wb_fence as *mut i32) as u64),
                ];
                req.add(self.drm.wb_connector, wb_props);
            }
            req.user_data = token;
            req
        };
        self.trace(&format!(
            "present_committing phase={phase} seq={seq} fb={fb}"
        ));
        let commit_flags =
            DRM_MODE_PAGE_FLIP_EVENT | DRM_MODE_ATOMIC_NONBLOCK | DRM_MODE_ATOMIC_ALLOW_MODESET;
        if self
            .drm_fault
            .before_commit_error(self.epoch, self.frame_seq, attempt, writeback)
        {
            // Deterministic guest fault injection for the atomic commit ioctl
            // error path (classified BeforeCommit: no commit was accepted).
            return Err(AttemptError::BeforeCommit(format!(
                "atomic commit ({phase}): injected {}",
                io_err(&io::Error::from_raw_os_error(libc::EIO))
            )));
        }
        if let Err(e) = req.commit(fd, commit_flags) {
            return Err(AttemptError::BeforeCommit(format!(
                "atomic commit ({phase}): {}",
                io_err(&e)
            )));
        }
        let crtc_fence_injected_missing = self.drm_fault.take_fault(
            FaultKind::MissingCrtcFence,
            self.epoch,
            self.frame_seq,
            attempt,
            writeback,
        );
        let wb_fence_injected_missing = writeback
            && self.drm_fault.take_fault(
                FaultKind::MissingWbFence,
                self.epoch,
                self.frame_seq,
                attempt,
                writeback,
            );
        // SAFETY: the kernel wrote a fresh owned out-fence descriptor into the
        // stack slot whose address was passed via OUT_FENCE_PTR. Injected
        // missing-fence faults release any returned descriptor and take the
        // absent-descriptor path.
        let crtc_fence_fd = if crtc_fence_injected_missing {
            if crtc_fence >= 0 {
                // SAFETY: descriptor returned by this commit ioctl, not owned elsewhere.
                unsafe {
                    libc::close(crtc_fence);
                }
            }
            None
        } else if crtc_fence >= 0 {
            Some(unsafe { OwnedFd::from_raw_fd(crtc_fence) })
        } else {
            None
        };
        // SAFETY: the kernel wrote a fresh owned writeback out-fence fd.
        let mut quiesce_wb_fd: RawFd = -1;
        let wb_fence_fd = if wb_fence_injected_missing {
            if wb_fence >= 0 {
                // Retain the real descriptor only for a bounded completion
                // drain before the injected epoch exits (VKMS mitigation).
                quiesce_wb_fd = wb_fence;
            }
            None
        } else if writeback && wb_fence >= 0 {
            Some(unsafe { OwnedFd::from_raw_fd(wb_fence) })
        } else {
            None
        };
        let Some(crtc_fence_fd) = crtc_fence_fd else {
            return Err(AttemptError::AfterCommit(format!(
                "missing CRTC out-fence descriptor ({phase}) crtc={crtc_fence} injected={crtc_fence_injected_missing}"
            )));
        };
        if writeback && wb_fence_fd.is_none() {
            if quiesce_wb_fd >= 0 {
                drain_accepted_commit(fd, token, crtc_fence_fd.as_raw_fd(), quiesce_wb_fd);
                // SAFETY: descriptor returned by this commit ioctl, not owned elsewhere.
                unsafe {
                    libc::close(quiesce_wb_fd);
                }
            }
            return Err(AttemptError::AfterCommit(format!(
                "missing writeback out-fence descriptor ({phase}) wb={wb_fence} injected={wb_fence_injected_missing}"
            )));
        }

        if submit_boundary {
            self.boundary_hit("submit", seq)
                .map_err(AttemptError::AfterCommit)?;
        }
        if writeback {
            let wb_state = fence_pending_state(&wb_fence_fd);
            self.boundary_hit_with("capture_submit", seq, Some(&format!("wb_fence={wb_state}")))
                .map_err(AttemptError::AfterCommit)?;
        }
        self.trace(&format!(
            "present_committed phase={phase} seq={seq} crtc_fence={crtc_fence} wb_fence={wb_fence}"
        ));
        self.trace(&format!("present_flip_wait phase={phase} seq={seq}"));

        let drop_flip = self.drm_fault.take_fault(
            FaultKind::DelayedFlip,
            self.epoch,
            self.frame_seq,
            attempt,
            writeback,
        );
        let flip = match wait_matching_event(fd, DRM_EVENT_FLIP_COMPLETE, token, WAIT_MS, drop_flip)
        {
            Ok(Some(ev)) => ev,
            Ok(None) => {
                return Err(AttemptError::AfterCommit(format!(
                    "timeout waiting for FLIP_COMPLETE ({phase})"
                )))
            }
            Err(e) => {
                return Err(AttemptError::AfterCommit(format!(
                    "wait flip event ({phase}): {e}"
                )))
            }
        };
        self.trace(&format!(
            "present_flip_ok phase={phase} seq={seq} seq_no={}",
            flip.sequence
        ));
        if writeback {
            let wb_state = fence_pending_state(&wb_fence_fd);
            self.boundary_hit_with(
                "capture_after_flip",
                seq,
                Some(&format!("wb_fence={wb_state}")),
            )
            .map_err(AttemptError::AfterCommit)?;
        }
        let vblank_token = token ^ 0x5a5a_5a5a_5a5a_5a5a;
        let inject_vblank_error = self.drm_fault.take_fault(
            FaultKind::VblankIoctlError,
            self.epoch,
            self.frame_seq,
            attempt,
            writeback,
        );
        if let Err(e) = request_vblank_retry(fd, vblank_token, inject_vblank_error) {
            return Err(AttemptError::AfterCommit(format!("{e} ({phase})")));
        }
        let drop_vblank = self.drm_fault.take_fault(
            FaultKind::DelayedVblank,
            self.epoch,
            self.frame_seq,
            attempt,
            writeback,
        );
        let vblank =
            match wait_matching_event(fd, DRM_EVENT_VBLANK, vblank_token, WAIT_MS, drop_vblank) {
                Ok(Some(ev)) => ev,
                Ok(None) => {
                    return Err(AttemptError::AfterCommit(format!(
                        "timeout waiting for VBLANK ({phase})"
                    )))
                }
                Err(e) => {
                    return Err(AttemptError::AfterCommit(format!(
                        "wait vblank event ({phase}): {e}"
                    )))
                }
            };
        self.trace(&format!(
            "present_vblank_ok phase={phase} seq={seq} seq_no={}",
            vblank.sequence
        ));
        if writeback {
            let wb_state = fence_pending_state(&wb_fence_fd);
            self.boundary_hit_with(
                "capture_at_vblank",
                seq,
                Some(&format!("wb_fence={wb_state}")),
            )
            .map_err(AttemptError::AfterCommit)?;
        }
        let inject_fence_error = self.drm_fault.take_fault(
            FaultKind::FenceWaitError,
            self.epoch,
            self.frame_seq,
            attempt,
            writeback,
        );
        let inject_fence_not_signaled = !inject_fence_error
            && self.drm_fault.take_fault(
                FaultKind::FenceNotSignaled,
                self.epoch,
                self.frame_seq,
                attempt,
                writeback,
            );
        let crtc_signaled = if inject_fence_error {
            return Err(AttemptError::AfterCommit(format!(
                "out-fence wait ({phase}): injected {}",
                io_err(&io::Error::from_raw_os_error(libc::EIO))
            )));
        } else if inject_fence_not_signaled {
            match wait_unsignaled_fence(FENCE_WAIT_MS) {
                Ok(signaled) => signaled,
                Err(e) => {
                    return Err(AttemptError::AfterCommit(format!(
                        "out-fence wait ({phase}): {}",
                        io_err(&e)
                    )))
                }
            }
        } else {
            match poll_fd(crtc_fence_fd.as_raw_fd(), libc::POLLIN, FENCE_WAIT_MS) {
                Ok(r) => r & libc::POLLIN != 0,
                Err(e) => {
                    return Err(AttemptError::AfterCommit(format!(
                        "out-fence poll ({phase}): {}",
                        io_err(&e)
                    )))
                }
            }
        };
        let wb_signaled = match wb_fence_fd.as_ref() {
            Some(fd) => match poll_fd(fd.as_raw_fd(), libc::POLLIN, FENCE_WAIT_MS) {
                Ok(r) => r & libc::POLLIN != 0,
                Err(e) => {
                    return Err(AttemptError::AfterCommit(format!(
                        "writeback out-fence poll ({phase}): {}",
                        io_err(&e)
                    )))
                }
            },
            None => true,
        };
        self.trace(&format!(
            "present_fences phase={phase} seq={seq} crtc={crtc_signaled} wb={wb_signaled}"
        ));
        if !crtc_signaled || !wb_signaled {
            if writeback && inject_fence_not_signaled {
                // Keep the synthetic capture path from leaving a pending VKMS
                // writeback job at epoch exit (documented kernel limitation).
                let crtc_raw = crtc_fence_fd.as_raw_fd();
                let wb_raw = wb_fence_fd.as_ref().map(|f| f.as_raw_fd()).unwrap_or(-1);
                drain_fences_only(crtc_raw, wb_raw);
            }
            return Err(AttemptError::AfterCommit(format!(
                "out-fence not signaled ({phase}) crtc={crtc_signaled} wb={wb_signaled}"
            )));
        }
        let inject_crtc_seq_error = self.drm_fault.take_fault(
            FaultKind::CrtcSeqError,
            self.epoch,
            self.frame_seq,
            attempt,
            writeback,
        );
        let (active, crtc_seq, crtc_seq_ns) = if inject_crtc_seq_error {
            return Err(AttemptError::AfterCommit(format!(
                "CRTC_GET_SEQUENCE ({phase}): injected {}",
                io_err(&io::Error::from_raw_os_error(libc::EIO))
            )));
        } else {
            match crtc_get_sequence(fd, self.drm.plan.crtc_id) {
                Ok(v) => v,
                Err(e) => {
                    return Err(AttemptError::AfterCommit(format!(
                        "CRTC_GET_SEQUENCE ({phase}): {}",
                        io_err(&e)
                    )))
                }
            }
        };
        if active == 0 {
            return Err(AttemptError::AfterCommit(format!(
                "CRTC reported inactive after commit ({phase})"
            )));
        }
        drop(crtc_fence_fd);
        drop(wb_fence_fd);
        Ok(CommitEvidence {
            flip,
            vblank,
            crtc_seq,
            crtc_seq_ns,
        })
    }

    fn handle_hello(
        &mut self,
        seq: u64,
        metas: Vec<crate::ipc::LayerMeta>,
        fds: Vec<OwnedFd>,
    ) -> Result<bool, String> {
        self.trace(&format!("hello_entry seq={seq} layers={}", metas.len()));
        if fds.len() != metas.len() {
            return Err("hello fd count mismatch".to_string());
        }
        let mut next: Vec<ImportedLayer> = Vec::with_capacity(metas.len());
        for (meta, fd) in metas.into_iter().zip(fds) {
            if next.iter().any(|layer| layer.meta.surface == meta.surface) {
                return Err("duplicate hello surface".to_string());
            }
            if next.len() >= MAX_LAYERS {
                return Err("layer limit exceeded in worker".to_string());
            }
            let pixels = load_pixels(&meta, fd, self.import_mapped, None)?;
            next.push(ImportedLayer { meta, pixels });
        }
        self.layers = next;
        self.present_scene(seq, true)
    }

    fn handle_present(
        &mut self,
        seq: u64,
        meta: crate::ipc::LayerMeta,
        fds: Vec<OwnedFd>,
    ) -> Result<bool, String> {
        self.fault.hit(FaultPoint::Recv, self.epoch)?;
        if fds.len() != 1 {
            return Err("present fd count mismatch".to_string());
        }
        let Some(fd) = fds.into_iter().next() else {
            return Err("present missing fd".to_string());
        };
        let old_index = self
            .layers
            .iter()
            .position(|layer| layer.meta.surface == meta.surface);
        if old_index.is_none() && self.layers.len() >= MAX_LAYERS {
            return Err("layer limit exceeded in worker".to_string());
        }
        let old_layer = old_index.map(|index| self.layers.remove(index));
        let pixels = if old_layer.as_ref().is_some_and(|layer| {
            layer.meta.snapshot == meta.snapshot
                && layer.meta.generation == meta.generation
                && layer.meta.width == meta.width
                && layer.meta.height == meta.height
                && layer.meta.format == meta.format
        }) {
            drop(fd);
            old_layer.expect("reuse requires old layer").pixels
        } else {
            load_pixels(&meta, fd, self.import_mapped, None)?
        };
        let stack = meta.stack as usize;
        if stack > self.layers.len() {
            return Err("present stack index out of range".to_string());
        }
        self.layers.insert(stack, ImportedLayer { meta, pixels });
        self.fault.hit(FaultPoint::AfterImport, self.epoch)?;
        self.present_scene(seq, false)
    }

    fn handle_remove(
        &mut self,
        seq: u64,
        surface: crate::core::SurfaceKey,
    ) -> Result<bool, String> {
        if let Some(index) = self
            .layers
            .iter()
            .position(|layer| layer.meta.surface == surface)
        {
            self.layers.remove(index);
        }
        self.present_scene(seq, false)
    }

    fn run_loop(&mut self) -> Result<(), String> {
        loop {
            self.trace("recv_wait");
            let (msg, fds) = match recv_message_into(self.ipc.as_fd(), false, &mut self.recv_buf) {
                Ok(Some(v)) => {
                    self.trace(&format!("recv kind={} fds={}", v.0.kind(), v.1.len()));
                    v
                }
                Ok(None) => continue,
                Err(IpcError::Closed) => {
                    self.trace("ipc_closed");
                    return Ok(());
                }
                Err(e) => return Err(format!("ipc receive failed: {e}")),
            };
            let exit = match msg {
                Message::Hello { epoch, seq, layers } => {
                    if epoch != self.epoch {
                        return Err("hello epoch mismatch".to_string());
                    }
                    self.handle_hello(seq, layers, fds)?
                }
                Message::Present {
                    epoch, seq, layer, ..
                } => {
                    if epoch != self.epoch {
                        return Err("present epoch mismatch".to_string());
                    }
                    self.handle_present(seq, layer, fds)?
                }
                Message::HelloArena { .. } | Message::PresentArena { .. } => {
                    return Err("arena transport is unsupported by the guest worker".to_string());
                }
                Message::Scene { .. } | Message::SceneArena { .. } => {
                    return Err(
                        "scene transactions are unsupported by the guest worker".to_string()
                    );
                }
                Message::Remove {
                    epoch,
                    seq,
                    surface,
                    generation: _,
                } => {
                    if epoch != self.epoch {
                        return Err("remove epoch mismatch".to_string());
                    }
                    if !fds.is_empty() {
                        return Err("remove carried descriptors".to_string());
                    }
                    self.handle_remove(seq, surface)?
                }
                Message::Capture {
                    epoch, capture_id, ..
                }
                | Message::CaptureArena {
                    epoch, capture_id, ..
                } => {
                    drop(fds);
                    if epoch == self.epoch {
                        self.send(
                            &Message::CaptureFailed {
                                epoch: self.epoch,
                                capture_id,
                                code: 3,
                            },
                            &[],
                        )?;
                    }
                    false
                }
                Message::Shutdown { epoch } => {
                    if epoch == self.epoch {
                        return Ok(());
                    }
                    false
                }
                Message::Ready { .. }
                | Message::Presented { .. }
                | Message::Error { .. }
                | Message::Captured { .. }
                | Message::CaptureFailed { .. } => {
                    return Err("authority sent worker-only message".to_string());
                }
            };
            if exit {
                return Ok(());
            }
        }
    }
}

/// Run the guest presentation worker until authority shutdown, disconnect or
/// error. Reuses the production worker argument surface and IPC semantics.
pub fn run_guest_worker(opts: WorkerOptions) -> Result<(), String> {
    let fault = FaultState::new(opts.fault.clone(), opts.fault_marker.clone())?;
    #[cfg(feature = "lab-hooks")]
    if opts.fault.as_deref() == Some(FAULT_EXIT_START) {
        return Ok(());
    }
    if opts.arena_fd.is_some() {
        return Err("guest worker supports the copy snapshot transport only".to_string());
    }
    // The authority owns these inherited descriptors; ownership transfers to
    // this worker process exactly once.
    // SAFETY: valid inherited descriptor passed for this epoch only.
    let ipc = unsafe { OwnedFd::from_raw_fd(opts.ipc_fd) };
    // SAFETY: valid authority-created epoch output descriptor.
    let output = File::from(unsafe { OwnedFd::from_raw_fd(opts.output_fd) });

    let drm_fault = FaultSpec::load()?;
    let mut drm = setup_vkms()?;
    let fd = drm.fd.as_raw_fd();
    let (wb_fd, oracle_w, oracle_h, _wb_msg) = oracle_handshake(opts.epoch)?;
    if oracle_w != drm.width || oracle_h != drm.height {
        return Err(format!(
            "oracle geometry {}x{} != VKMS {}x{}",
            oracle_w, oracle_h, drm.width, drm.height
        ));
    }
    let wb_handle = prime_fd_to_handle(fd, wb_fd.as_raw_fd())
        .map_err(|e| format!("PRIME import writeback target: {}", io_err(&e)))?;
    let wb_fb = add_fb2_handle(
        fd,
        wb_handle,
        drm.width,
        drm.height,
        drm.pitch,
        DRM_FORMAT_XRGB8888,
    )
    .map_err(|e| {
        let _ = gem_close(fd, wb_handle);
        format!("ADDFB2 writeback target: {}", io_err(&e))
    })?;
    let wb_fb2 =
        get_fb2(fd, wb_fb).map_err(|e| format!("GETFB2 writeback target: {}", io_err(&e)))?;
    if wb_fb2.width != drm.width
        || wb_fb2.height != drm.height
        || wb_fb2.pixel_format != DRM_FORMAT_XRGB8888
    {
        let _ = rmfb(fd, wb_fb);
        let _ = gem_close(fd, wb_handle);
        return Err("writeback fb metadata mismatch".to_string());
    }
    drop(wb_fd);
    drm.wb_handle = wb_handle;
    drm.wb_fb = wb_fb;
    let keeper_source = match env::var_os(KEEPER_ENV) {
        Some(sock) => Some(KeeperPool::connect(
            Path::new(&sock),
            opts.epoch,
            fd,
            drm.width,
            drm.height,
            drm.pitch,
        )?),
        None => None,
    };

    let trace_path = env::var_os(EVIDENCE_ENV).map(|p| {
        let mut s = p;
        s.push(".trace");
        PathBuf::from(s)
    });
    let mut worker = GuestWorker {
        epoch: opts.epoch,
        ipc,
        _output: output,
        trace_path,
        trace_buf: String::new(),
        layers: Vec::new(),
        import_mapped: opts.import_mapped,
        recv_buf: Vec::new(),
        send_buf: Vec::new(),
        frame_seq: 0,
        started: Instant::now(),
        fault,
        boundary: BoundaryControl::from_env(),
        evidence: EvidenceLog::open(),
        drm,
        drm_fault,
        current: None,
        live_source_fbs: 0,
        keeper_source,
        abandon_drm_cleanup: false,
    };
    worker.trace("start_done");
    let (fd_count, rss_kib) = super::drm_court::proc_metrics(None);
    let keeper_field = match worker.keeper_source.as_ref() {
        Some(pool) => format!(
            " source_fb_owner=keeper keeper_pool_slots={} keeper_fb_pool={}",
            pool.slot_count(),
            pool.fb_csv()
        ),
        None => String::new(),
    };
    worker.evidence.line(format!(
        "kind=start epoch={} worker_pid={} presenter=guest master=acquired baseline_fbs={} node={} driver=vkms width={} height={} pitch={} connector={} crtc={} plane={} out_fence_prop_ok=yes wb_fence_prop_ok=yes oracle_handshake=ok oracle_geometry={}x{} fd_count={fd_count} rss_kib={rss_kib}{keeper_field}",
        worker.epoch,
        std::process::id(),
        worker.drm.baseline_fbs,
        worker.drm.node,
        worker.drm.width,
        worker.drm.height,
        worker.drm.pitch,
        worker.drm.plan.connector_id,
        worker.drm.plan.crtc_id,
        worker.drm.plan.plane_id,
        worker.drm.width,
        worker.drm.height,
    ));
    worker.fault.hit(FaultPoint::BeforeReady, worker.epoch)?;
    worker.trace("ready_sending");
    worker.send(
        &Message::Ready {
            epoch: worker.epoch,
        },
        &[],
    )?;
    worker.trace("ready_sent");
    let result = worker.run_loop();
    match &result {
        Ok(()) => worker.trace("run_loop_ok"),
        Err(e) => worker.trace(&format!(
            "run_loop_err {}",
            super::drm_court::sanitize(e, 160)
        )),
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attempt_disposition_separates_before_and_after_commit() {
        let before = AttemptError::BeforeCommit("rejected".to_string());
        assert_eq!(
            attempt_disposition(&before, 0, 3),
            AttemptDisposition::Retry
        );
        assert_eq!(
            attempt_disposition(&before, 1, 3),
            AttemptDisposition::Retry
        );
        assert_eq!(
            attempt_disposition(&before, 2, 3),
            AttemptDisposition::ExhaustedBeforeCommit
        );
        assert_eq!(
            attempt_disposition(&before, 0, 1),
            AttemptDisposition::ExhaustedBeforeCommit
        );
        let after = AttemptError::AfterCommit("uncertain".to_string());
        assert_eq!(
            attempt_disposition(&after, 0, 3),
            AttemptDisposition::FatalAfterCommit
        );
        assert_eq!(
            attempt_disposition(&after, 1, 3),
            AttemptDisposition::FatalAfterCommit
        );
        assert_eq!(before.message(), "rejected");
        assert_eq!(after.message(), "uncertain");
    }

    #[test]
    fn retirement_requires_exact_enoent() {
        assert_eq!(
            classify_retirement(Err(libc::ENOENT)),
            RetirementProof::Retired
        );
        assert_eq!(classify_retirement(Ok(())), RetirementProof::StillPresent);
        assert_eq!(
            classify_retirement(Err(libc::EIO)),
            RetirementProof::CheckFailed(libc::EIO)
        );
        assert_eq!(
            classify_retirement(Err(libc::EPERM)),
            RetirementProof::CheckFailed(libc::EPERM)
        );
        assert_eq!(
            classify_retirement(Err(-1)),
            RetirementProof::CheckFailed(-1)
        );
        assert_ne!(
            classify_retirement(Err(libc::EIO)),
            RetirementProof::Retired
        );
    }

    #[test]
    fn fault_spec_parses_matches_and_counts_hits() {
        let empty = FaultSpec::default();
        assert_eq!(empty.matches(1, 1), None);

        let mut spec = FaultSpec::parse(
            "kind=before_commit_error epoch=7 frame_seq=2 attempts=2 phase=scanout",
        )
        .expect("parse");
        assert_eq!(spec.matches(7, 2), Some(FaultKind::BeforeCommitError));
        assert_eq!(spec.matches(8, 2), None);
        assert_eq!(spec.matches(7, 3), None);
        assert!(spec.before_commit_error(7, 2, 0, false));
        assert!(!spec.before_commit_error(7, 2, 0, true));
        assert!(spec.before_commit_error(7, 2, 1, false));
        assert!(!spec.before_commit_error(7, 2, 2, false));
        assert_eq!(spec.hits, 2);
        assert_eq!(spec.hit_summary(), "hit=before_commit_error hits=2");

        let mut single = FaultSpec::parse("kind=delayed_flip epoch=3 frame_seq=2").expect("parse");
        assert!(single.take_fault(FaultKind::DelayedFlip, 3, 2, 0, false));
        assert!(!single.take_fault(FaultKind::DelayedFlip, 3, 2, 0, false));
        assert_eq!(single.hits, 1);
        let mut retire =
            FaultSpec::parse("kind=retire_getfb2_error epoch=4 frame_seq=2").expect("parse");
        assert!(retire.take_retire_fault(FaultKind::RetireGetfb2Error, 4, 2));
        assert!(!retire.take_retire_fault(FaultKind::RetireGetfb2Error, 4, 2));
        assert_eq!(retire.hits, 1);

        assert!(FaultSpec::parse("kind=bogus epoch=1").is_err());
        assert!(FaultSpec::parse("epoch=1").is_err());
        assert!(FaultSpec::parse("kind=delayed_flip attempts=9").is_err());
        assert!(FaultSpec::parse("kind=delayed_flip phase=other").is_err());
        assert!(FaultSpec::parse("malformed").is_err());
    }
}
