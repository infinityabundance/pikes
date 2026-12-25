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

use std::collections::BTreeMap;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::drm_court::{kv_get, recv_msg, send_msg};
use super::drm_probe::{
    add_fb, add_fb2_handle, build_modeset_request, create_dumb, crtc_get_sequence, destroy_blob,
    destroy_dumb, find_plan, fourcc, gem_close, get_fb2, get_version, io_err, open_path, poll_fd,
    prime_fd_to_handle, request_vblank_event, resources, rmfb, set_client_cap, set_master,
    wait_event, EventPayload, Mapping, ModesetPlan, DRM_CLIENT_CAP_ATOMIC,
    DRM_CLIENT_CAP_UNIVERSAL_PLANES, DRM_CLIENT_CAP_WRITEBACK_CONNECTORS, DRM_EVENT_FLIP_COMPLETE,
    DRM_EVENT_VBLANK, DRM_FORMAT_XRGB8888, DRM_MODE_ATOMIC_ALLOW_MODESET, DRM_MODE_ATOMIC_NONBLOCK,
    DRM_MODE_PAGE_FLIP_EVENT,
};
use super::drm_session_court::{seqpacket_connect, PREFIX};
use super::software::compose_views_into;
use super::worker::{
    load_pixels, report_presentation_with_fault, worker_send, FaultPoint, FaultState,
    ImportedLayer, WorkerOptions, FAULT_EXIT_START,
};
use crate::core::MAX_LAYERS;
use crate::ipc::{recv_message_into, IpcError, Message};

const ORACLE_ENV: &str = "PIKES_DRM_SESSION_ORACLE_SOCK";
const BOUNDARY_ENV: &str = "PIKES_DRM_SESSION_BOUNDARY";
const EVIDENCE_ENV: &str = "PIKES_DRM_SESSION_EVIDENCE";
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

    fn trigger(&self, stage: &str, epoch: u64, seq: u64) -> Result<(), String> {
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
        fs::write(
            &tmp_path,
            format!(
                "stage={stage} epoch={epoch} seq={seq} pid={}\n",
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
    /// never installed and can be discarded safely.
    BeforeCommit(String),
    /// The commit was accepted; a framebuffer or fence may still be pending in
    /// the kernel, so it must not be released by the worker.
    AfterCommit(String),
}

/// Wait for a DRM event matching `(ty, user_data)`, ignoring stale events left
/// from a previous failed presentation attempt within the same epoch.
fn wait_matching_event(
    fd: RawFd,
    want_ty: u32,
    want_user_data: u64,
    timeout_ms: i32,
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
            Some(ev) if ev.ty == want_ty && ev.user_data == want_user_data => return Ok(Some(ev)),
            // Event for an earlier attempt's token; keep waiting.
            Some(_) => continue,
        }
    }
}

/// Request a vblank event, retrying briefly on EINVAL while the CRTC's vblank
/// enable state settles after a replacement modeset.
fn request_vblank_retry(fd: RawFd, token: u64) -> Result<(), String> {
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

struct GuestWorker {
    epoch: u64,
    ipc: OwnedFd,
    _output: File,
    trace_path: Option<PathBuf>,
    trace_buf: String,
    layers: BTreeMap<crate::core::SurfaceKey, ImportedLayer>,
    import_mapped: bool,
    recv_buf: Vec<u8>,
    send_buf: Vec<u8>,
    frame_seq: u64,
    started: Instant,
    fault: FaultState,
    boundary: BoundaryControl,
    evidence: EvidenceLog,
    drm: VkmsState,
    current: Option<FrameHandle>,
    live_source_fbs: u32,
}

impl Drop for GuestWorker {
    fn drop(&mut self) {
        self.flush_trace();
        let fd = self.drm.fd.as_raw_fd();
        if let Some(prev) = self.current.take() {
            let _ = rmfb(fd, prev.fb);
            let _ = destroy_dumb(fd, prev.dumb_handle);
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
    set_master(raw).map_err(|e| format!("SET_MASTER on {node}: {}", io_err(&e)))?;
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
        if self.boundary.armed_stage().as_deref() != Some(stage) {
            return Ok(());
        }
        self.evidence.line(format!(
            "kind=boundary stage={stage} epoch={} seq={seq} pid={}",
            self.epoch,
            std::process::id()
        ));
        self.boundary.trigger(stage, self.epoch, seq)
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
        let dumb =
            create_dumb(fd, width, height).map_err(|e| format!("CREATE_DUMB: {}", io_err(&e)))?;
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
            for layer in self.layers.values() {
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
        if fb2.width != width || fb2.height != height || fb2.pixel_format != DRM_FORMAT_XRGB8888 {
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

        self.frame_seq = self
            .frame_seq
            .checked_add(1)
            .ok_or_else(|| "frame sequence exhausted".to_string())?;
        let mut committed: Option<CommitEvidence> = None;
        let mut used_attempt = 0u32;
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
            let mut phase_err: Option<(&str, String)> = None;
            match self.commit_phase(fd, fb, base, seq, false, true) {
                Ok(ev) => self.trace(&format!(
                    "present_scanout_ok seq={seq} attempt={} flip_seq={} vblank_seq={}",
                    attempt + 1,
                    ev.flip.sequence,
                    ev.vblank.sequence
                )),
                Err(AttemptError::BeforeCommit(e)) => phase_err = Some(("scanout_before", e)),
                Err(AttemptError::AfterCommit(e)) => phase_err = Some(("scanout_after", e)),
            }
            if phase_err.is_none() {
                // Phase 2: re-commit the same scanned-out framebuffer with the
                // writeback connector and capture the real kernel writeback
                // job. Retirement is gated on this commit's flip, vblank, CRTC
                // out-fence and writeback out-fence.
                match self.commit_phase(fd, fb, base | 1, seq, true, false) {
                    Ok(evidence) => {
                        committed = Some(evidence);
                        used_attempt = attempt + 1;
                        break;
                    }
                    Err(AttemptError::BeforeCommit(e)) => phase_err = Some(("capture_before", e)),
                    Err(AttemptError::AfterCommit(e)) => phase_err = Some(("capture_after", e)),
                }
            }
            if let Some((kind, e)) = phase_err {
                self.trace(&format!("attempt_err_{kind} {e}"));
                last_err = e;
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
            // A failed attempt may have committed `fb`; never RMFB/release it
            // here while a flip or fence might still be pending. Process exit
            // lets the kernel own cleanup of this epoch's DRM file.
            return Err(format!(
                "present failed after {MAX_PRESENT_ATTEMPTS} attempts: {last_err}"
            ));
        };

        self.trace(&format!(
            "present_prep seq={seq} fb={fb} attempts={used_attempt}"
        ));
        self.evidence.line(format!(
            "kind=prep epoch={} seq={seq} frame_seq={} fb={fb} attempts={used_attempt} flip_event=FLIP_COMPLETE flip_seq={} vblank=VBLANK vblank_seq={} crtc_seq={crtc_seq} crtc_seq_ns={crtc_seq_ns} out_fence=signaled wb_fence=signaled gate=flip+vblank+out_fence",
            self.epoch, self.frame_seq, flip.sequence, vblank.sequence
        ));
        self.boundary_hit("after_flip", seq)?;

        let mut retired_fb = 0u32;
        let mut getfb2_after = "na";
        if let Some(prev) = self.current.take() {
            if prev.fb != fb {
                if let Err(e) = rmfb(fd, prev.fb) {
                    return Err(format!("RMFB prev {}: {}", prev.fb, io_err(&e)));
                }
                if get_fb2(fd, prev.fb).is_ok() {
                    return Err(format!("prev fb {} still present after RMFB", prev.fb));
                }
                if let Err(e) = destroy_dumb(fd, prev.dumb_handle) {
                    return Err(format!(
                        "DESTROY_DUMB prev {}: {}",
                        prev.dumb_handle,
                        io_err(&e)
                    ));
                }
                self.live_source_fbs = self.live_source_fbs.saturating_sub(1);
                retired_fb = prev.fb;
                getfb2_after = "ENOENT";
            }
        }
        self.current = Some(FrameHandle {
            fb,
            dumb_handle: dumb.handle,
        });
        self.live_source_fbs = self.live_source_fbs.saturating_add(1);
        let live_fbs = self.live_source_fbs.saturating_add(1); // + persistent writeback fb
        self.trace(&format!("present_retire seq={seq} fb={fb}"));
        self.evidence.line(format!(
            "kind=retire epoch={} seq={seq} frame_seq={} fb={fb} retired_fb={retired_fb} getfb2_after_rmfb={getfb2_after} gate=flip+vblank+out_fence gate_ok=yes live_fbs={live_fbs} reused_pending=0",
            self.epoch, self.frame_seq
        ));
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
    fn commit_phase(
        &mut self,
        fd: RawFd,
        fb: u32,
        token: u64,
        seq: u64,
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
        if let Err(e) = req.commit(fd, commit_flags) {
            return Err(AttemptError::BeforeCommit(format!(
                "atomic commit ({phase}): {}",
                io_err(&e)
            )));
        }
        // SAFETY: the kernel wrote a fresh owned out-fence descriptor into the
        // stack slot whose address was passed via OUT_FENCE_PTR.
        let crtc_fence_fd = if crtc_fence >= 0 {
            Some(unsafe { OwnedFd::from_raw_fd(crtc_fence) })
        } else {
            None
        };
        // SAFETY: the kernel wrote a fresh owned writeback out-fence fd.
        let wb_fence_fd = if writeback && wb_fence >= 0 {
            Some(unsafe { OwnedFd::from_raw_fd(wb_fence) })
        } else {
            None
        };
        let Some(crtc_fence_fd) = crtc_fence_fd else {
            return Err(AttemptError::AfterCommit(format!(
                "missing CRTC out-fence descriptor ({phase}) crtc={crtc_fence}"
            )));
        };
        if writeback && wb_fence_fd.is_none() {
            return Err(AttemptError::AfterCommit(format!(
                "missing writeback out-fence descriptor ({phase}) wb={wb_fence}"
            )));
        }

        if submit_boundary {
            self.boundary_hit("submit", seq)
                .map_err(AttemptError::AfterCommit)?;
        }
        self.trace(&format!(
            "present_committed phase={phase} seq={seq} crtc_fence={crtc_fence} wb_fence={wb_fence}"
        ));
        self.trace(&format!("present_flip_wait phase={phase} seq={seq}"));

        let flip = match wait_matching_event(fd, DRM_EVENT_FLIP_COMPLETE, token, WAIT_MS) {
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
        let vblank_token = token ^ 0x5a5a_5a5a_5a5a_5a5a;
        if let Err(e) = request_vblank_retry(fd, vblank_token) {
            return Err(AttemptError::AfterCommit(format!("{e} ({phase})")));
        }
        let vblank = match wait_matching_event(fd, DRM_EVENT_VBLANK, vblank_token, WAIT_MS) {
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
        let crtc_signaled = poll_fd(crtc_fence_fd.as_raw_fd(), libc::POLLIN, FENCE_WAIT_MS)
            .map(|r| r & libc::POLLIN != 0)
            .unwrap_or(false);
        let wb_signaled = match wb_fence_fd.as_ref() {
            Some(fd) => poll_fd(fd.as_raw_fd(), libc::POLLIN, FENCE_WAIT_MS)
                .map(|r| r & libc::POLLIN != 0)
                .unwrap_or(false),
            None => true,
        };
        self.trace(&format!(
            "present_fences phase={phase} seq={seq} crtc={crtc_signaled} wb={wb_signaled}"
        ));
        if !crtc_signaled || !wb_signaled {
            return Err(AttemptError::AfterCommit(format!(
                "out-fence not signaled ({phase}) crtc={crtc_signaled} wb={wb_signaled}"
            )));
        }
        let (active, crtc_seq, crtc_seq_ns) = match crtc_get_sequence(fd, self.drm.plan.crtc_id) {
            Ok(v) => v,
            Err(e) => {
                return Err(AttemptError::AfterCommit(format!(
                    "CRTC_GET_SEQUENCE ({phase}): {}",
                    io_err(&e)
                )))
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
        let mut next = BTreeMap::new();
        for (meta, fd) in metas.into_iter().zip(fds) {
            if !next.contains_key(&meta.surface) && next.len() >= MAX_LAYERS {
                return Err("layer limit exceeded in worker".to_string());
            }
            let pixels = load_pixels(&meta, fd, self.import_mapped, None)?;
            next.insert(meta.surface, ImportedLayer { meta, pixels });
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
        if !self.layers.contains_key(&meta.surface) && self.layers.len() >= MAX_LAYERS {
            return Err("layer limit exceeded in worker".to_string());
        }
        let pixels = load_pixels(&meta, fd, self.import_mapped, None)?;
        self.layers
            .insert(meta.surface, ImportedLayer { meta, pixels });
        self.fault.hit(FaultPoint::AfterImport, self.epoch)?;
        self.present_scene(seq, false)
    }

    fn handle_remove(
        &mut self,
        seq: u64,
        surface: crate::core::SurfaceKey,
    ) -> Result<bool, String> {
        self.layers.remove(&surface);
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
                Message::Present { epoch, seq, layer } => {
                    if epoch != self.epoch {
                        return Err("present epoch mismatch".to_string());
                    }
                    self.handle_present(seq, layer, fds)?
                }
                Message::HelloArena { .. } | Message::PresentArena { .. } => {
                    return Err("arena transport is unsupported by the guest worker".to_string());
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
                Message::Shutdown { epoch } => {
                    if epoch == self.epoch {
                        return Ok(());
                    }
                    false
                }
                Message::Ready { .. } | Message::Presented { .. } | Message::Error { .. } => {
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
        layers: BTreeMap::new(),
        import_mapped: opts.import_mapped,
        recv_buf: Vec::new(),
        send_buf: Vec::new(),
        frame_seq: 0,
        started: Instant::now(),
        fault,
        boundary: BoundaryControl::from_env(),
        evidence: EvidenceLog::open(),
        drm,
        current: None,
        live_source_fbs: 0,
    };
    worker.trace("start_done");
    let (fd_count, rss_kib) = super::drm_court::proc_metrics(None);
    worker.evidence.line(format!(
        "kind=start epoch={} worker_pid={} presenter=guest master=acquired baseline_fbs={} node={} driver=vkms width={} height={} pitch={} connector={} crtc={} plane={} out_fence_prop_ok=yes wb_fence_prop_ok=yes oracle_handshake=ok oracle_geometry={}x{} fd_count={fd_count} rss_kib={rss_kib}",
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
