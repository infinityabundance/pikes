//! Guest-only M2(c) Smithay DRM stack seam experiment.
//!
//! Compiled only with the non-default `drm-smithay-seam` feature (which
//! requires `accelerated-seam` and the guest `drm-court` helpers). It runs
//! inside the synthetic QEMU TCG guest kernel; no physical GPU, real scanout,
//! seat/logind/libseat or R2/R3 recovery is claimed.
//!
//! The experiment answers whether Smithay 0.7.1's public DRM stack
//! (`DrmDeviceFd`/`DrmDevice`, `GbmDevice`, `EGLDisplay`/`GlesRenderer`,
//! `DrmCompositor`/`DrmSurface`) can be instantiated and driven from a
//! replaceable guest-side presentation worker process on the guest's virtual
//! drivers (VKMS `card0`, virtio-gpu `card1`/`renderD128`). The coordinator
//! process holds no DRM file descriptors; replaceable worker processes own the
//! DRM master, GBM/EGL renderer and Smithay compositor. An independent
//! coordinator-owned `dma_heap/system` target imported into VKMS as the
//! writeback framebuffer is the full-frame XRGB8888 pixel oracle.
//!
//! Receipts use the bounded `PIKES-DRM-SMITH: key=value` one-line form.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use rustix::fs::OFlags;
use smithay::backend::allocator::dmabuf::{AsDmabuf, Dmabuf, DmabufFlags};
use smithay::backend::allocator::gbm::{GbmAllocator, GbmBuffer, GbmBufferFlags, GbmDevice};
use smithay::backend::allocator::{Buffer as AllocBuffer, Format, Fourcc, Modifier};
use smithay::backend::drm::compositor::{DrmCompositor, FrameFlags};
use smithay::backend::drm::exporter::{ExportBuffer, ExportFramebuffer};
use smithay::backend::drm::{DrmDevice, DrmDeviceFd, DrmDeviceNotifier, DrmEvent, Framebuffer};
use smithay::backend::egl::context::{EGLContext, GlAttributes, PixelFormatRequirements};
use smithay::backend::egl::display::EGLDisplay;
use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement, UnderlyingStorage};
use smithay::backend::renderer::gles::{GlesError, GlesFrame, GlesRenderer, GlesTexture};
use smithay::backend::renderer::utils::{CommitCounter, DamageSet, OpaqueRegions};
use smithay::backend::renderer::{
    Bind, Color32F, Frame, ImportDma, ImportMem, Renderer, TextureFilter,
};
use smithay::backend::session::{AsErrno, Session};
use smithay::output::OutputModeSource;
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::drm::control::{
    connector, crtc, framebuffer, from_u32, Device as ControlDevice, Mode,
};
use smithay::reexports::drm::{Device as BasicDevice, DriverCapability};
use smithay::utils::{
    Buffer as BufferCoord, DeviceFd, Physical, Rectangle, Scale, Size, Transform,
};

use super::drm_court::{
    kv_get, proc_metrics, recv_msg, sanitize, send_msg, BufProvider, TestBuf, MSG_MAX,
};
use super::drm_probe::{
    add_fb2_handle, build_modeset_request, fill_pattern, find_plan, gem_close, get_crtc,
    get_version, io_err, parse_event, poll_fd, prime_fd_to_handle, resources, set_client_cap,
    wait_event, AtomicRequest, ModesetPlan, DRM_CLIENT_CAP_WRITEBACK_CONNECTORS,
    DRM_EVENT_FLIP_COMPLETE, DRM_FORMAT_XRGB8888, DRM_MODE_ATOMIC_ALLOW_MODESET,
    DRM_MODE_ATOMIC_NONBLOCK, DRM_MODE_PAGE_FLIP_EVENT,
};

pub(crate) const PREFIX: &str = "PIKES-DRM-SMITH";
const FRAME_A: u32 = 0x51A7;
const FRAME_B: u32 = FRAME_A + 1;
const WAIT_MSG_MS: i32 = 60_000;
const WAIT_VBLANK_MS: u64 = 5_000;
const WAIT_FENCE_MS: i32 = 5_000;

// ---------------------------------------------------------------------------
// Bounded receipt output
// ---------------------------------------------------------------------------

pub(crate) fn emit(key: &str, value: &str) {
    let clean = sanitize(value, 900);
    println!("{PREFIX}: {key}={clean}");
    let _ = io::stdout().flush();
}

struct Receipt {
    ok: usize,
    unsupported: usize,
    failed: Vec<String>,
}

impl Receipt {
    fn new() -> Self {
        Self {
            ok: 0,
            unsupported: 0,
            failed: Vec::new(),
        }
    }

    fn ok(&mut self, key: &str, detail: &str) {
        self.ok += 1;
        emit(key, &format!("OK {detail}"));
    }

    fn unsupported(&mut self, key: &str, detail: &str) {
        self.unsupported += 1;
        emit(key, &format!("UNSUPPORTED {detail}"));
    }

    fn fail(&mut self, key: &str, detail: &str) {
        self.failed.push(format!("{key}: {detail}"));
        emit(key, &format!("FAIL {detail}"));
    }

    fn record(&mut self, key: &str, kind: &str, detail: &str) {
        match kind {
            "OK" => self.ok(key, detail),
            "UNSUPPORTED" => self.unsupported(key, detail),
            "FAIL" => self.fail(key, detail),
            other => emit(key, &format!("UNKNOWN_KIND={other} {detail}")),
        }
    }
}

// ---------------------------------------------------------------------------
// Smallest honest guest-only Session implementation (direct DRM ioctls)
// ---------------------------------------------------------------------------
//
// Production uses Smithay's `LibSeatSession`: seatd/logind grants the
// unprivileged process device access and DRM master for the active seat, and
// the session notifier delivers PauseSession/ActivateSession on VT switches so
// the compositor can pause/reset devices. This guest fixture runs as uid 0 in
// a disposable VM with no seat manager, system bus or VT switch handling. It
// opens the DRM node directly with the requested flags and reports itself
// active; `change_vt` is unsupported. DRM master is acquired by Smithay's
// `DrmDeviceFd`/`Device::acquire_master_lock` ioctl path, not by libseat.

#[derive(Debug)]
pub struct GuestSession {
    active: bool,
}

#[derive(Debug)]
pub struct GuestSessionError(io::Error);

impl fmt::Display for GuestSessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "guest session: {}", self.0)
    }
}

impl std::error::Error for GuestSessionError {}

impl AsErrno for GuestSessionError {
    fn as_errno(&self) -> Option<i32> {
        self.0.raw_os_error()
    }
}

impl GuestSession {
    fn new() -> Self {
        Self { active: true }
    }
}

impl Session for GuestSession {
    type Error = GuestSessionError;

    fn open(&mut self, path: &Path, flags: OFlags) -> Result<OwnedFd, Self::Error> {
        rustix::fs::open(path, flags, rustix::fs::Mode::empty())
            .map_err(|e| GuestSessionError(io::Error::from_raw_os_error(e.raw_os_error())))
    }

    fn close(&mut self, fd: OwnedFd) -> Result<(), Self::Error> {
        drop(fd);
        Ok(())
    }

    fn change_vt(&mut self, _vt: i32) -> Result<(), Self::Error> {
        Err(GuestSessionError(io::Error::new(
            io::ErrorKind::Unsupported,
            "change_vt unsupported in guest-only session",
        )))
    }

    fn is_active(&self) -> bool {
        self.active
    }

    fn seat(&self) -> String {
        "seat0".to_string()
    }
}

// ---------------------------------------------------------------------------
// DRM node scan
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct NodeInfo {
    name: String,
    path: PathBuf,
    driver: String,
    is_render: bool,
}

// The immutable guest initramfs has no Mesa runtime directories; the host
// stages the runtime modules on the read-only 9p share under /mnt/runtime/lib.
// Create guest-ramfs symlinks matching Mesa/libgbm/glvnd compiled-in paths so
// no immutable guest image change is needed. This writes only inside the
// disposable guest VM.
fn setup_guest_runtime_links() -> String {
    fn ensure_symlink(target: &str, link: &str) {
        let lp = Path::new(link);
        if lp.symlink_metadata().is_ok() {
            return;
        }
        if let Some(parent) = lp.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = std::os::unix::fs::symlink(target, lp);
    }
    ensure_symlink("/mnt/runtime/lib/dri", "/usr/lib/dri");
    ensure_symlink("/mnt/runtime/lib/gbm", "/usr/lib/gbm");
    ensure_symlink(
        "/mnt/runtime/lib/glvnd/egl_vendor.d",
        "/usr/share/glvnd/egl_vendor.d",
    );
    ensure_symlink(
        "/mnt/runtime/lib/glvnd/egl_vendor.d",
        "/etc/glvnd/egl_vendor.d",
    );
    let mut out = Vec::new();
    for (link, target) in [
        ("/usr/lib/dri", "/mnt/runtime/lib/dri"),
        ("/usr/lib/gbm", "/mnt/runtime/lib/gbm"),
        (
            "/usr/share/glvnd/egl_vendor.d",
            "/mnt/runtime/lib/glvnd/egl_vendor.d",
        ),
    ] {
        match fs::read_link(link) {
            Ok(p) if p == Path::new(target) => out.push(format!("{link}->{target}:yes")),
            Ok(p) => out.push(format!("{link}->{}:unexpected", p.display())),
            Err(e) => out.push(format!("{link}:err({e})")),
        }
    }
    out.join(",")
}

fn scan_nodes(session: &mut GuestSession) -> (Vec<NodeInfo>, String) {
    let mut names: Vec<String> = Vec::new();
    if let Ok(entries) = fs::read_dir("/dev/dri") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("card") || name.starts_with("renderD") {
                names.push(name);
            }
        }
    }
    names.sort();
    let mut nodes = Vec::new();
    let mut listing = Vec::new();
    for name in names {
        let path = Path::new("/dev/dri").join(&name);
        let is_render = name.starts_with("renderD");
        match session.open(&path, OFlags::RDWR | OFlags::CLOEXEC) {
            Ok(fd) => match get_version(fd.as_raw_fd()) {
                Ok((driver, _date, _desc)) => {
                    listing.push(format!("{name}={driver}"));
                    nodes.push(NodeInfo {
                        name,
                        path,
                        driver,
                        is_render,
                    });
                }
                Err(e) => listing.push(format!("{name}=version_err({})", io_err(&e))),
            },
            Err(e) => listing.push(format!("{name}=open_err({e})")),
        }
    }
    (nodes, listing.join(","))
}

// ---------------------------------------------------------------------------
// Coordinator-owned pixel oracle + import fixtures
// ---------------------------------------------------------------------------

#[derive(Default)]
struct CoordinatorState {
    wb: Option<TestBuf>,
    foreign: Option<TestBuf>,
    dims: Option<(u32, u32)>,
    hellos: BTreeMap<u32, String>,
    frames: BTreeMap<u32, String>,
}

impl CoordinatorState {
    fn ensure_targets(&mut self, width: u32, height: u32) -> Result<(), String> {
        if self.wb.is_none() {
            let wb = TestBuf::new(1, BufProvider::DmaHeapSystem, width, height, 0)
                .map_err(|e| format!("create writeback oracle target: {e}"))?;
            let foreign = TestBuf::new(2, BufProvider::DmaHeapSystem, width, height, FRAME_A)
                .map_err(|e| format!("create foreign dmabuf fixture: {e}"))?;
            self.wb = Some(wb);
            self.foreign = Some(foreign);
            self.dims = Some((width, height));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Coordinator worker process management
// ---------------------------------------------------------------------------

struct WorkerProc {
    child: Child,
    sock: OwnedFd,
}

impl WorkerProc {
    fn pid(&self) -> u32 {
        self.child.id()
    }

    fn send(&self, msg: &str, fds: &[RawFd]) -> Result<(), String> {
        send_msg(self.sock.as_raw_fd(), msg, fds).map_err(|e| format!("send: {}", io_err(&e)))
    }

    fn recv(&self, timeout_ms: i32) -> Result<(String, Vec<OwnedFd>), String> {
        recv_msg(self.sock.as_raw_fd(), timeout_ms)
    }

    fn kill_and_detect(&mut self) -> Result<(u64, bool), String> {
        let t0 = Instant::now();
        let kill_res = self.child.kill();
        let wait_res = self.child.wait();
        let detect_ns = t0.elapsed().as_nanos() as u64;
        let status = wait_res.map_err(|e| format!("waitpid: {}", io_err(&e)))?;
        let killed_by_sigkill = {
            use std::os::unix::process::ExitStatusExt;
            status.signal() == Some(libc::SIGKILL)
        };
        match kill_res {
            Ok(()) => Ok((detect_ns, killed_by_sigkill)),
            Err(e) if e.raw_os_error() == Some(libc::ESRCH) => Ok((detect_ns, killed_by_sigkill)),
            Err(e) => Err(format!("kill: {}", io_err(&e))),
        }
    }

    fn wait_clean(&mut self, timeout_ms: u64) -> Result<(bool, Option<i32>, Option<i32>), String> {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) => {
                    use std::os::unix::process::ExitStatusExt;
                    return Ok((true, status.code(), status.signal()));
                }
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = self.child.kill();
                        let _ = self.child.wait();
                        return Ok((false, None, None));
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(e) => return Err(format!("try_wait: {}", io_err(&e))),
            }
        }
    }
}

impl Drop for WorkerProc {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn make_socketpair() -> Result<(OwnedFd, OwnedFd), String> {
    let mut fds = [0i32; 2];
    // SAFETY: fds points to a writable array of two descriptors.
    let rc = unsafe {
        libc::socketpair(
            libc::AF_UNIX,
            libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC,
            0,
            fds.as_mut_ptr(),
        )
    };
    if rc != 0 {
        return Err(format!(
            "socketpair {}",
            io_err(&io::Error::last_os_error())
        ));
    }
    // SAFETY: socketpair returned two fresh CLOEXEC descriptors.
    let a = unsafe { OwnedFd::from_raw_fd(fds[0]) };
    // SAFETY: same.
    let b = unsafe { OwnedFd::from_raw_fd(fds[1]) };
    Ok((a, b))
}

fn spawn_seam_worker(epoch: u32, frame: u32) -> Result<WorkerProc, String> {
    let exe = std::env::current_exe().map_err(|e| format!("current_exe {}", io_err(&e)))?;
    let (parent, child_end) = make_socketpair()?;
    let child_raw = child_end.as_raw_fd();
    let parent_raw = parent.as_raw_fd();
    let mut cmd = Command::new(&exe);
    cmd.arg("drm-smithay-seam-worker")
        .arg("--sock-fd")
        .arg(child_raw.to_string())
        .arg("--epoch")
        .arg(epoch.to_string())
        .arg("--frame")
        .arg(frame.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit());
    // SAFETY: in the forked child before exec we clear CLOEXEC on the socket
    // end passed to the worker and close the coordinator end.
    unsafe {
        cmd.pre_exec(move || {
            let flags = libc::fcntl(child_raw, libc::F_GETFD);
            if flags < 0 {
                return Err(io::Error::last_os_error());
            }
            if libc::fcntl(child_raw, libc::F_SETFD, flags & !libc::FD_CLOEXEC) < 0 {
                return Err(io::Error::last_os_error());
            }
            libc::close(parent_raw);
            Ok(())
        });
    }
    let child = cmd
        .spawn()
        .map_err(|e| format!("spawn seam worker epoch={epoch}: {}", io_err(&e)))?;
    drop(child_end);
    Ok(WorkerProc {
        child,
        sock: parent,
    })
}

fn scan_self_drm_fds() -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir("/proc/self/fd") {
        for entry in entries.flatten() {
            let path = entry.path();
            if let Ok(target) = fs::read_link(&path) {
                let s = target.to_string_lossy();
                if s.contains("/dev/dri/") {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "?".to_string());
                    out.push(format!("fd{name}->{s}"));
                }
            }
        }
    }
    out.sort();
    out
}

enum EpochOutcome {
    Frame,
    Negative(String),
}

fn drive_epoch(
    worker: &mut WorkerProc,
    epoch: u32,
    label: &str,
    _frame: u32,
    state: &mut CoordinatorState,
    receipt: &mut Receipt,
) -> Result<EpochOutcome, String> {
    loop {
        let (msg, fds) = worker.recv(WAIT_MSG_MS)?;
        if !fds.is_empty() {
            return Err(format!("epoch {epoch} sent unexpected descriptors"));
        }
        if let Some(rest) = msg.strip_prefix("HELLO ") {
            let width: u32 = kv_get(rest, "width")
                .ok_or("HELLO missing width")?
                .parse()
                .map_err(|_| "HELLO bad width")?;
            let height: u32 = kv_get(rest, "height")
                .ok_or("HELLO missing height")?
                .parse()
                .map_err(|_| "HELLO bad height")?;
            state.dims = Some((width, height));
            state.hellos.insert(epoch, rest.to_string());
            receipt.ok(
                "step_a_open_device",
                &format!(
                    "epoch={epoch} pid={} master={} atomic={} node={} driver={} mode={} connector={} crtc={} width={width} height={height}",
                    worker.pid(),
                    kv_get(rest, "master").unwrap_or("?"),
                    kv_get(rest, "atomic").unwrap_or("?"),
                    kv_get(rest, "node").unwrap_or("?"),
                    kv_get(rest, "driver").unwrap_or("?"),
                    kv_get(rest, "mode").unwrap_or("?"),
                    kv_get(rest, "connector").unwrap_or("?"),
                    kv_get(rest, "crtc").unwrap_or("?"),
                ),
            );
            continue;
        }
        if let Some(rest) = msg.strip_prefix("REPORT ") {
            let mut parts = rest.splitn(3, ' ');
            let key = parts.next().ok_or("REPORT missing key")?;
            let kind = parts.next().ok_or("REPORT missing kind")?;
            let detail = parts.next().unwrap_or("");
            receipt.record(key, kind, detail);
            continue;
        }
        if msg.starts_with("WB_REQUEST") {
            let (width, height) = state.dims.ok_or("WB_REQUEST before HELLO")?;
            state.ensure_targets(width, height)?;
            let wb = state.wb.as_ref().ok_or("missing writeback target")?;
            let foreign = state.foreign.as_ref().ok_or("missing foreign fixture")?;
            worker.send("FDS", &[wb.fd(), foreign.fd()])?;
            receipt.ok(
                "oracle_targets",
                &format!(
                    "epoch={epoch} passed=2 via=SCM_RIGHTS wb={}:size={} foreign={}:size={}",
                    wb.provider.name(),
                    wb.len,
                    foreign.provider.name(),
                    foreign.len
                ),
            );
            continue;
        }
        if let Some(rest) = msg.strip_prefix("FRAME ") {
            if rest.is_empty() {
                return Err("empty FRAME message".to_string());
            }
            state.frames.insert(epoch, rest.to_string());
            let _ = label;
            return Ok(EpochOutcome::Frame);
        }
        if let Some(rest) = msg.strip_prefix("RESULT ") {
            if rest.starts_with("NEGATIVE") {
                return Ok(EpochOutcome::Negative(rest.to_string()));
            }
            if rest.starts_with("PASS") {
                continue;
            }
            return Err(format!("worker result: {rest}"));
        }
        if let Some(rest) = msg.strip_prefix("ERROR ") {
            return Err(format!("worker error: {rest}"));
        }
        return Err(format!(
            "unexpected worker message: {}",
            sanitize(&msg, 160)
        ));
    }
}

fn verify_oracle(
    state: &CoordinatorState,
    receipt: &mut Receipt,
    label: &str,
    frame: u32,
) -> Result<(), String> {
    let wb = state.wb.as_ref().ok_or("missing writeback oracle target")?;
    match wb.verify_frame(frame) {
        Ok(pixels) => {
            receipt.ok(
                "step_c_writeback_oracle",
                &format!(
                    "label={label} frame={frame:#x} exact=yes pixels={pixels} format=XRGB8888"
                ),
            );
            Ok(())
        }
        Err(e) => {
            receipt.fail(
                "step_c_writeback_oracle",
                &format!("label={label} frame={frame:#x} {e}"),
            );
            Err(e)
        }
    }
}

fn emit_frame_receipts(receipt: &mut Receipt, label: &str, rest: &str) {
    receipt.ok(
        "step_c_render_commit",
        &format!(
            "label={label} needs_sync={} flip_event={} vblank_seq={} vblank_time={} crtc_fb_from_getcrtc={} event_api=DrmDeviceNotifier(VBlank) out_fence_api=none",
            kv_get(rest, "needs_sync").unwrap_or("?"),
            kv_get(rest, "flip_event").unwrap_or("?"),
            kv_get(rest, "vblank_seq").unwrap_or("?"),
            kv_get(rest, "vblank_time").unwrap_or("?"),
            kv_get(rest, "crtc_fb").unwrap_or("?"),
        ),
    );
    receipt.ok(
        "step_d_out_fence",
        &format!(
            "label={label} smithay_out_fence=none drm_event_api=vblank_only needs_sync={} syncobj_cap={} writeback_out_fence={}",
            kv_get(rest, "needs_sync").unwrap_or("?"),
            kv_get(rest, "syncobj_cap").unwrap_or("?"),
            kv_get(rest, "wb_fence").unwrap_or("?"),
        ),
    );
    receipt.ok(
        "step_d_dmabuf_lifetime",
        &format!(
            "label={label} local_gbm_dmabuf_import={} foreign_dma_heap_import={} local_detail={} foreign_detail={}",
            kv_get(rest, "dmabuf_local").unwrap_or("?"),
            kv_get(rest, "dmabuf_foreign").unwrap_or("?"),
            kv_get(rest, "dmabuf_local_detail").unwrap_or("-"),
            kv_get(rest, "dmabuf_foreign_detail").unwrap_or("-"),
        ),
    );
}

fn run_seam_coordinator() -> Result<(), String> {
    let start = Instant::now();
    let mut receipt = Receipt::new();
    let coordinator_pid = std::process::id();
    emit(
        "summary",
        &format!(
            "scope=guest-synthetic-virtual-kernel-vkms+virtio-gpu smithay=0.7.1 feature=drm-smithay-seam coordinator_pid={coordinator_pid} no-physical-gpu not-R3"
        ),
    );
    let self_drm = scan_self_drm_fds();
    if self_drm.is_empty() {
        receipt.ok(
            "coordinator_drm_fds",
            "none (coordinator holds no DRM fd/master)",
        );
    } else {
        receipt.fail(
            "coordinator_drm_fds",
            &format!("unexpected DRM descriptors: {}", self_drm.join(",")),
        );
    }

    let mut state = CoordinatorState::default();
    let mut worker1 = spawn_seam_worker(1, FRAME_A)?;
    let pid1 = worker1.pid();
    let outcome1 = drive_epoch(&mut worker1, 1, "A", FRAME_A, &mut state, &mut receipt)?;
    match outcome1 {
        EpochOutcome::Negative(rest) => {
            receipt.unsupported("step_b_renderer", &rest);
            let (clean, code, sig) = worker1.wait_clean(5_000)?;
            if !clean || code != Some(0) {
                return Err(format!(
                    "negative worker exit unclean clean={clean} code={code:?} signal={sig:?}"
                ));
            }
            emit(
                "result",
                &format!(
                    "NEGATIVE reason=renderer_unavailable ok={} unsupported={} failed={} wall_ms={} scope=guest-synthetic-virtual-kernel-vkms+virtio-gpu no-physical-gpu not-R3",
                    receipt.ok,
                    receipt.unsupported,
                    receipt.failed.len(),
                    start.elapsed().as_millis()
                ),
            );
            return Ok(());
        }
        EpochOutcome::Frame => {}
    }
    let frame1 = state
        .frames
        .get(&1)
        .cloned()
        .ok_or("missing epoch 1 frame message")?;
    emit_frame_receipts(&mut receipt, "A", &frame1);
    verify_oracle(&state, &mut receipt, "A", FRAME_A)?;

    let (detect_ns, killed) = worker1.kill_and_detect()?;
    if killed {
        receipt.ok(
            "step_d_worker_kill",
            &format!("epoch=1 pid={pid1} sigkill=yes detect_ns={detect_ns} after=commit+oracle"),
        );
    } else {
        receipt.fail(
            "step_d_worker_kill",
            &format!("epoch=1 pid={pid1} not classified SIGKILL"),
        );
    }

    let mut worker2 = spawn_seam_worker(2, FRAME_B)?;
    let pid2 = worker2.pid();
    let outcome2 = drive_epoch(&mut worker2, 2, "B", FRAME_B, &mut state, &mut receipt)?;
    match outcome2 {
        EpochOutcome::Negative(rest) => {
            receipt.fail(
                "step_d_replacement",
                &format!("epoch=2 renderer unavailable after epoch=1 success: {rest}"),
            );
            return Err("replacement worker lost renderer".to_string());
        }
        EpochOutcome::Frame => {}
    }
    let frame2 = state
        .frames
        .get(&2)
        .cloned()
        .ok_or("missing epoch 2 frame message")?;
    emit_frame_receipts(&mut receipt, "B", &frame2);
    verify_oracle(&state, &mut receipt, "B", FRAME_B)?;

    let hello2 = state
        .hellos
        .get(&2)
        .cloned()
        .ok_or("missing epoch 2 hello")?;
    let master2 = kv_get(&hello2, "master").unwrap_or("?");
    if master2 == "yes" {
        receipt.ok(
            "step_d_master_reacquire",
            &format!(
                "epoch=2 pid={pid2} master=yes frame_b_verified=yes old_pid={pid1} old_sigkill=yes"
            ),
        );
    } else {
        receipt.fail(
            "step_d_master_reacquire",
            &format!("epoch=2 pid={pid2} master={master2}"),
        );
    }

    // The coordinator-owned foreign dma-buf is untouched by worker 1/2 and
    // remains valid across the worker kill and replacement epochs.
    if let Some(foreign) = state.foreign.as_ref() {
        match foreign.verify_frame(FRAME_A) {
            Ok(_) => receipt.ok(
                "step_d_dmabuf_epoch_survival",
                &format!(
                    "coordinator_owned_dma_buf_survived_worker_kill=yes exact=yes epoch1_import={} epoch2_import={}",
                    kv_get(&frame1, "dmabuf_foreign").unwrap_or("?"),
                    kv_get(&frame2, "dmabuf_foreign").unwrap_or("?"),
                ),
            ),
            Err(e) => receipt.fail(
                "step_d_dmabuf_epoch_survival",
                &format!("coordinator-owned dma-buf changed across epochs: {e}"),
            ),
        }
    }

    worker2.send("QUIT", &[])?;
    let (clean, code, sig) = worker2.wait_clean(5_000)?;
    if clean && code == Some(0) {
        receipt.ok(
            "worker_exit",
            &format!("epoch=2 pid={pid2} clean=yes code=0"),
        );
    } else {
        receipt.fail(
            "worker_exit",
            &format!("epoch=2 pid={pid2} clean={clean} code={code:?} signal={sig:?}"),
        );
    }

    receipt.ok(
        "step_d_process_constraints",
        &format!(
            "renderer_constructed_in_worker=yes coordinator_pid={coordinator_pid} worker1_pid={pid1} worker2_pid={pid2} coordinator_drm_fds=none compile_assertions=local(GlesRenderer=!Send/DrmDeviceFd=Send+Sync/DrmDevice=Send+Sync_empirical)+accelerated-seam(LibSeatSession=!Send)"
        ),
    );

    let verdict = if receipt.failed.is_empty() {
        "PASS"
    } else {
        "FAIL"
    };
    emit(
        "summary",
        &format!(
            "ok={} unsupported={} failed={} wall_ms={} scope=guest-synthetic-virtual-kernel-vkms+virtio-gpu no-physical-gpu not-R3",
            receipt.ok,
            receipt.unsupported,
            receipt.failed.len(),
            start.elapsed().as_millis()
        ),
    );
    if !receipt.failed.is_empty() {
        emit("failures", &receipt.failed.join("; "));
    }
    emit("result", verdict);
    if verdict == "PASS" {
        Ok(())
    } else {
        Err(format!("{} seam checks failed", receipt.failed.len()))
    }
}

// ---------------------------------------------------------------------------
// Worker receipts
// ---------------------------------------------------------------------------

struct SeamReporter {
    sock: RawFd,
    ok: usize,
    unsupported: usize,
    failed: usize,
}

impl SeamReporter {
    fn new(sock: RawFd) -> Self {
        Self {
            sock,
            ok: 0,
            unsupported: 0,
            failed: 0,
        }
    }

    fn send(&self, key: &str, kind: &str, detail: &str) {
        let clean_key = sanitize(key, 120).replace(' ', "_");
        let clean_detail = sanitize(detail, 520).replace(' ', "_").replace('\n', " ");
        let _ = send_msg(
            self.sock,
            &format!("REPORT {clean_key} {kind} {clean_detail}"),
            &[],
        );
    }

    fn ok(&mut self, key: &str, detail: &str) {
        self.ok += 1;
        self.send(key, "OK", detail);
    }

    fn unsupported(&mut self, key: &str, detail: &str) {
        self.unsupported += 1;
        self.send(key, "UNSUPPORTED", detail);
    }

    fn fail(&mut self, key: &str, detail: &str) {
        self.failed += 1;
        self.send(key, "FAIL", detail);
    }

    fn result(&self, verdict: &str, detail: &str) -> Result<(), String> {
        send_msg(
            self.sock,
            &format!(
                "RESULT {verdict} ok={} unsupported={} failed={} {detail}",
                self.ok, self.unsupported, self.failed
            ),
            &[],
        )
        .map_err(|e| format!("send RESULT: {}", io_err(&e)))
    }
}

// ---------------------------------------------------------------------------
// Worker: DRM/KMS side (VKMS, Smithay DrmDevice/DrmSurface)
// ---------------------------------------------------------------------------

struct KmsControl {
    drm_fd: DrmDeviceFd,
    device: DrmDevice,
    notifier: Option<DrmDeviceNotifier>,
    connector: connector::Handle,
    crtc: crtc::Handle,
    mode: Mode,
    width: u32,
    height: u32,
    vkms_node: String,
    plan: ModesetPlan,
    mode_blob: u32,
    wb_handle: u32,
    wb_fb: u32,
}

fn pick_plan(device: &DrmDevice) -> Result<(connector::Handle, crtc::Handle, Mode), String> {
    let res = device
        .resource_handles()
        .map_err(|e| format!("resource_handles {}", io_err(&e)))?;
    let mut chosen: Option<(connector::Handle, crtc::Handle, Mode)> = None;
    for &conn in res.connectors() {
        let info = device
            .get_connector(conn, false)
            .map_err(|e| format!("get_connector {}: {}", u32::from(conn), io_err(&e)))?;
        if info.interface() == connector::Interface::Writeback
            || info.state() != connector::State::Connected
            || info.modes().is_empty()
        {
            continue;
        }
        let mode = info
            .modes()
            .iter()
            .filter(|m| {
                let (w, h) = m.size();
                w > 0 && h > 0 && w <= 1024 && h <= 768
            })
            .min_by_key(|m| {
                let (w, h) = m.size();
                u32::from(w) * u32::from(h)
            })
            .or_else(|| {
                info.modes()
                    .iter()
                    .filter(|m| {
                        let (w, h) = m.size();
                        w > 0 && h > 0
                    })
                    .min_by_key(|m| {
                        let (w, h) = m.size();
                        u32::from(w) * u32::from(h)
                    })
            })
            .copied()
            .ok_or_else(|| "connected connector has no positive mode".to_string())?;
        let crtc = info
            .current_encoder()
            .and_then(|enc| device.get_encoder(enc).ok())
            .and_then(|enc| enc.crtc())
            .or_else(|| res.crtcs().first().copied())
            .ok_or_else(|| "no CRTC available".to_string())?;
        chosen = Some((conn, crtc, mode));
        break;
    }
    chosen.ok_or_else(|| "no connected non-writeback connector with modes".to_string())
}

fn worker_step_a(
    session: &mut GuestSession,
    nodes: &[NodeInfo],
    epoch: u32,
    reporter: &mut SeamReporter,
) -> Result<KmsControl, String> {
    let listing = nodes
        .iter()
        .map(|n| format!("{}={}", n.name, n.driver))
        .collect::<Vec<_>>()
        .join(",");
    reporter.ok(
        "step_a_node_scan",
        &format!("listing=[{listing}] mode_selection=vkms_primary"),
    );
    let vkms = nodes
        .iter()
        .find(|n| n.driver == "vkms" && !n.is_render)
        .cloned()
        .ok_or_else(|| format!("no vkms primary node in [{listing}]"))?;
    let owned = session
        .open(&vkms.path, OFlags::RDWR | OFlags::CLOEXEC)
        .map_err(|e| format!("guest session open {}: {e}", vkms.path.display()))?;
    let drm_fd = DrmDeviceFd::new(DeviceFd::from(owned));
    let master_res = BasicDevice::acquire_master_lock(&drm_fd);
    match &master_res {
        Ok(()) => reporter.ok(
            "step_a_drm_master",
            &format!(
                "node={} driver={} session=guest_direct_ioctl acquire_master_lock=OK (libseat/logind absent in disposable guest; production libseat grants device+master via seatd/logind and delivers Pause/Activate events; GuestSession opens directly and reports active)",
                vkms.name, vkms.driver
            ),
        ),
        Err(e) => reporter.fail(
            "step_a_drm_master",
            &format!(
                "node={} driver={} acquire_master_lock={}",
                vkms.name,
                vkms.driver,
                io_err(e)
            ),
        ),
    }
    master_res.map_err(|e| format!("acquire DRM master on {}: {}", vkms.name, io_err(&e)))?;

    let (device, notifier) =
        DrmDevice::new(drm_fd.clone(), true).map_err(|e| format!("DrmDevice::new(VKMS): {e}"))?;
    let is_atomic = device.is_atomic();
    let (connector_h, crtc_h, mode) = pick_plan(&device)?;
    let (mw, mh) = mode.size();
    let width = u32::from(mw);
    let height = u32::from(mh);
    reporter.ok(
        "step_a_drm_device",
        &format!(
            "node={} driver=vkms DrmDeviceDrmDeviceFd=OK atomic={is_atomic} DrmDeviceNotifier=pending_calloop connector={} crtc={} mode={}x{} name={}",
            vkms.name,
            u32::from(connector_h),
            u32::from(crtc_h),
            width,
            height,
            mode.name().to_string_lossy()
        ),
    );

    let raw = drm_fd.as_raw_fd();
    let wb_cap = set_client_cap(raw, DRM_CLIENT_CAP_WRITEBACK_CONNECTORS, 1);
    match &wb_cap {
        Ok(()) => reporter.ok(
            "step_a_writeback_cap",
            "DRM_CLIENT_CAP_WRITEBACK_CONNECTORS=OK (raw oracle helper on shared DRM fd)",
        ),
        Err(e) => reporter.fail(
            "step_a_writeback_cap",
            &format!("DRM_CLIENT_CAP_WRITEBACK_CONNECTORS {}", io_err(e)),
        ),
    }
    wb_cap.map_err(|e| format!("enable writeback connectors: {}", io_err(&e)))?;

    let raw_res = resources(raw).map_err(|e| format!("GETRESOURCES {}", io_err(&e)))?;
    let plan = find_plan(raw, &raw_res).map_err(|e| format!("raw find_plan: {e}"))?;
    if plan.crtc_id != u32::from(crtc_h) || plan.connector_id != u32::from(connector_h) {
        return Err(format!(
            "raw oracle plan mismatch: smithay crtc={} connector={} vs raw crtc={} connector={}",
            u32::from(crtc_h),
            u32::from(connector_h),
            plan.crtc_id,
            plan.connector_id
        ));
    }
    let wb = plan
        .writeback
        .as_ref()
        .ok_or_else(|| "VKMS writeback connector missing in raw plan".to_string())?;
    reporter.ok(
        "step_a_writeback_plan",
        &format!(
            "writeback_connector={} crtc={} prop_fence={} formats={} raw_plane={}",
            wb.connector_id,
            plan.crtc_id,
            wb.fence_prop.is_some(),
            wb.formats,
            plan.plane_id
        ),
    );
    let mode_blob = plan
        .mode_blob(raw)
        .map_err(|e| format!("create raw mode blob {}", io_err(&e)))?;

    reporter.ok(
        "step_a_surface_inputs",
        &format!(
            "DrmDevice::create_surface inputs crtc={} connector={} mode={}x{} master=yes",
            u32::from(crtc_h),
            u32::from(connector_h),
            width,
            height
        ),
    );
    let _ = epoch;
    Ok(KmsControl {
        drm_fd,
        device,
        notifier: Some(notifier),
        connector: connector_h,
        crtc: crtc_h,
        mode,
        width,
        height,
        vkms_node: vkms.name,
        plan,
        mode_blob,
        wb_handle: 0,
        wb_fb: 0,
    })
}

// ---------------------------------------------------------------------------
// Worker: renderer side (GBM/EGL on guest render/primary node)
// ---------------------------------------------------------------------------

struct RendererBundle {
    gbm: GbmDevice<DrmDeviceFd>,
    renderer: GlesRenderer,
    node: String,
    driver: String,
    backend: String,
    display: String,
    alloc_flags: GbmBufferFlags,
    alloc_detail: String,
    _fd: DrmDeviceFd,
}

fn build_renderer(
    session: &mut GuestSession,
    nodes: &[NodeInfo],
    reporter: &mut SeamReporter,
) -> Result<Option<RendererBundle>, String> {
    let mut order: Vec<&NodeInfo> = Vec::new();
    order.extend(
        nodes
            .iter()
            .filter(|n| n.driver == "virtio_gpu" && n.is_render),
    );
    order.extend(
        nodes
            .iter()
            .filter(|n| n.driver == "virtio_gpu" && !n.is_render),
    );
    order.extend(nodes.iter().filter(|n| n.driver == "vkms" && !n.is_render));
    if order.is_empty() {
        reporter.unsupported("step_b_renderer", "no candidate /dev/dri nodes found");
        return Ok(None);
    }

    let mut failures: Vec<String> = Vec::new();
    for node in order {
        let t0 = Instant::now();
        let attempt = (|| -> Result<RendererBundle, String> {
            let owned = session
                .open(&node.path, OFlags::RDWR | OFlags::CLOEXEC)
                .map_err(|e| format!("session_open {}", e))?;
            let drm_fd = DrmDeviceFd::new(DeviceFd::from(owned));
            let gbm = GbmDevice::new(drm_fd.clone()).map_err(|e| {
                format!(
                    "GbmDevice::new(GbmDevice<DrmDeviceFd>) {} path={} driver={}",
                    io_err(&e),
                    node.path.display(),
                    node.driver
                )
            })?;
            let backend = gbm.backend_name().to_string();
            // SAFETY: `EGLDisplay::new` has the same lifetime caveat as
            // `eglGetPlatformDisplay`; this worker process is the only EGL
            // user and owns the display through the context/renderer.
            let display = unsafe { EGLDisplay::new(gbm.clone()) }.map_err(|e| {
                format!(
                    "EGLDisplay::new(GbmDevice) smithay=EGLDisplay::new error={e} path={} driver={}",
                    node.path.display(),
                    node.driver
                )
            })?;
            let egl_version = display.get_egl_version();
            let extensions = display.extensions().to_vec();
            let has_import = extensions
                .iter()
                .any(|x| x == "EGL_EXT_image_dma_buf_import");
            let has_export = extensions
                .iter()
                .any(|x| x == "EGL_MESA_image_dma_buf_export");
            let display_summary = format!(
                "egl={:?} extensions={} dma_import={} dma_export={}",
                egl_version,
                extensions.len(),
                has_import,
                has_export
            );
            let context = match EGLContext::new(&display) {
                Ok(ctx) => ctx,
                Err(configless_err) => {
                    let attributes = GlAttributes {
                        version: (3, 0),
                        profile: None,
                        debug: false,
                        vsync: false,
                    };
                    let requirements = PixelFormatRequirements {
                        hardware_accelerated: None,
                        color_bits: Some(24),
                        float_color_buffer: false,
                        alpha_bits: Some(8),
                        depth_bits: None,
                        stencil_bits: None,
                        multisampling: Some(0),
                    };
                    EGLContext::new_with_config(&display, attributes, requirements).map_err(|e| {
                        format!(
                            "EGLContext::new configless={configless_err} config={e} path={} driver={}",
                            node.path.display(),
                            node.driver
                        )
                    })?
                }
            };
            // SAFETY: `GlesRenderer::new` requires the context not be current
            // on another thread; this worker owns the context exclusively.
            let mut renderer = unsafe { GlesRenderer::new(context) }.map_err(|e| {
                format!(
                    "GlesRenderer::new error={e} path={} driver={}",
                    node.path.display(),
                    node.driver
                )
            })?;
            renderer
                .downscale_filter(TextureFilter::Nearest)
                .map_err(|e| format!("downscale_filter {e}"))?;
            renderer
                .upscale_filter(TextureFilter::Nearest)
                .map_err(|e| format!("upscale_filter {e}"))?;

            // Probe GBM buffer allocation on this node. A render node may
            // reject scanout allocations with EACCES; a rendering-only buffer
            // can still be exported as a dma-buf and PRIME-imported into KMS.
            let mut chosen_flags = None;
            let mut alloc_parts = Vec::new();
            for (label, flags) in [
                (
                    "scanout+rendering",
                    GbmBufferFlags::SCANOUT | GbmBufferFlags::RENDERING,
                ),
                ("rendering_only", GbmBufferFlags::RENDERING),
            ] {
                match gbm.create_buffer_object::<()>(64, 64, Fourcc::Xrgb8888, flags) {
                    Ok(_bo) => {
                        alloc_parts.push(format!("{label}=OK"));
                        chosen_flags = Some(flags);
                        break;
                    }
                    Err(e) => alloc_parts.push(format!("{label}={}", io_err(&e))),
                }
            }
            let alloc_detail = alloc_parts.join(",");
            let Some(alloc_flags) = chosen_flags else {
                return Err(format!(
                    "GbmDevice buffer allocation failed on {} driver={}: {alloc_detail}",
                    node.path.display(),
                    node.driver
                ));
            };
            Ok(RendererBundle {
                gbm,
                renderer,
                node: node.path.display().to_string(),
                driver: node.driver.clone(),
                backend,
                display: display_summary,
                alloc_flags,
                alloc_detail,
                _fd: drm_fd,
            })
        })();
        let ms = t0.elapsed().as_millis();
        match attempt {
            Ok(bundle) => {
                reporter.ok(
                    &format!("step_b_attempt[{}]", node.name),
                    &format!(
                        "driver={} path={} backend={} display=[{}] gbm_alloc=[{}] ms={ms}",
                        bundle.driver,
                        bundle.node,
                        bundle.backend,
                        bundle.display,
                        bundle.alloc_detail
                    ),
                );
                reporter.ok(
                    "step_b_renderer",
                    &format!(
                        "GbmDevice+EGLDisplay+GlesRenderer=OK node={} driver={} backend={} display=[{}] renderer_filters=Nearest gbm_alloc=[{}]",
                        bundle.node,
                        bundle.driver,
                        bundle.backend,
                        bundle.display,
                        bundle.alloc_detail
                    ),
                );
                return Ok(Some(bundle));
            }
            Err(e) => {
                failures.push(format!("{}:{}:{}", node.name, node.driver, e));
                reporter.unsupported(
                    &format!("step_b_attempt[{}]", node.name),
                    &format!(
                        "driver={} path={} ms={ms} {e}",
                        node.driver,
                        node.path.display()
                    ),
                );
            }
        }
    }
    reporter.unsupported(
        "step_b_renderer",
        &format!(
            "GbmDevice+EGLDisplay+GlesRenderer+GBM allocation unavailable on all candidates; failures=[{}]",
            failures.join(" | ")
        ),
    );
    Ok(None)
}

// ---------------------------------------------------------------------------
// Custom cross-driver framebuffer exporter (Smithay ExportFramebuffer)
// ---------------------------------------------------------------------------
//
// Smithay's stock GbmFramebufferExporter imports via a GbmDevice for the same
// node as the allocator; the guest path uses a virtio-gpu render-node GBM
// allocator with a VKMS KMS device. This exporter imports each exported GBM
// dma-buf into the target KMS DrmDeviceFd with PRIME_FD_TO_HANDLE + ADDFB2
// (the cross-driver virtio_gpu -> vkms PRIME path observed by drm-court). The
// frames themselves are rendered and submitted by Smithay's DrmCompositor.

#[derive(Debug)]
struct SeamExportError(String);

impl fmt::Display for SeamExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SeamExportError {}

#[derive(Debug)]
struct SeamFramebuffer {
    fb: framebuffer::Handle,
    format: Format,
    drm: DrmDeviceFd,
}

impl AsRef<framebuffer::Handle> for SeamFramebuffer {
    fn as_ref(&self) -> &framebuffer::Handle {
        &self.fb
    }
}

impl Framebuffer for SeamFramebuffer {
    fn format(&self) -> Format {
        self.format
    }
}

impl Drop for SeamFramebuffer {
    fn drop(&mut self) {
        let _ = super::drm_probe::rmfb(self.drm.as_raw_fd(), u32::from(self.fb));
    }
}

#[derive(Debug, Clone, Copy)]
struct SeamExporter;

impl ExportFramebuffer<GbmBuffer> for SeamExporter {
    type Framebuffer = SeamFramebuffer;
    type Error = SeamExportError;

    fn add_framebuffer(
        &self,
        drm: &DrmDeviceFd,
        buffer: ExportBuffer<'_, GbmBuffer>,
        _use_opaque: bool,
    ) -> Result<Option<Self::Framebuffer>, Self::Error> {
        let ExportBuffer::Allocator(gbm_buffer) = buffer else {
            return Ok(None);
        };
        let dmabuf = gbm_buffer
            .export()
            .map_err(|e| SeamExportError(format!("GbmBuffer::export: {e}")))?;
        let width = dmabuf.width();
        let height = dmabuf.height();
        let format = dmabuf.format();
        let plane0 = dmabuf
            .handles()
            .next()
            .ok_or_else(|| SeamExportError("dmabuf has no planes".to_string()))?;
        let stride = dmabuf.strides().next().unwrap_or(width * 4);
        let raw = drm.as_raw_fd();
        let handle = prime_fd_to_handle(raw, plane0.as_raw_fd())
            .map_err(|e| SeamExportError(format!("PRIME_FD_TO_HANDLE {}", io_err(&e))))?;
        let fb_id = match add_fb2_handle(raw, handle, width, height, stride, format.code as u32) {
            Ok(id) => id,
            Err(e) => {
                let _ = gem_close(raw, handle);
                return Err(SeamExportError(format!("ADDFB2 {}", io_err(&e))));
            }
        };
        let _ = gem_close(raw, handle);
        let fb = from_u32::<framebuffer::Handle>(fb_id)
            .ok_or_else(|| SeamExportError("ADDFB2 returned zero framebuffer id".to_string()))?;
        Ok(Some(SeamFramebuffer {
            fb,
            format,
            drm: drm.clone(),
        }))
    }

    fn can_add_framebuffer(&self, buffer: &ExportBuffer<'_, GbmBuffer>) -> bool {
        matches!(buffer, ExportBuffer::Allocator(_))
    }
}

// ---------------------------------------------------------------------------
// Custom render element (full-output memory texture)
// ---------------------------------------------------------------------------

struct SeamElement {
    id: Id,
    commit: CommitCounter,
    src: Rectangle<f64, BufferCoord>,
    geometry: Rectangle<i32, Physical>,
    texture: GlesTexture,
}

impl SeamElement {
    fn new(texture: GlesTexture, width: u32, height: u32) -> Self {
        let src_size: Size<i32, BufferCoord> = Size::from((width as i32, height as i32));
        let geometry =
            Rectangle::from_size(Size::<i32, Physical>::from((width as i32, height as i32)));
        Self {
            id: Id::new(),
            commit: CommitCounter::default(),
            src: Rectangle::from_size(src_size).to_f64(),
            geometry,
            texture,
        }
    }
}

impl Element for SeamElement {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, BufferCoord> {
        self.src
    }

    fn transform(&self) -> Transform {
        Transform::Normal
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.geometry
    }

    fn damage_since(
        &self,
        _scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        if commit == Some(self.commit) {
            DamageSet::default()
        } else {
            DamageSet::from_slice(&[self.geometry])
        }
    }

    fn opaque_regions(&self, _scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        OpaqueRegions::from_slice(&[self.geometry])
    }

    fn kind(&self) -> Kind {
        Kind::Unspecified
    }
}

impl RenderElement<GlesRenderer> for SeamElement {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, BufferCoord>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), GlesError> {
        <GlesFrame<'_, '_> as Frame>::render_texture_from_to(
            frame,
            &self.texture,
            src,
            dst,
            damage,
            opaque_regions,
            Transform::Normal,
            1.0,
        )
    }

    fn underlying_storage(&self, _renderer: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        None
    }
}

// ---------------------------------------------------------------------------
// Worker: DMA-BUF import probes through the Smithay renderer
// ---------------------------------------------------------------------------

fn probe_dmabuf_imports(
    bundle: &mut RendererBundle,
    foreign_fd: &OwnedFd,
    width: u32,
    height: u32,
) -> (String, String, String, String) {
    // Same-device GBM buffer -> export dma-buf -> Smithay ImportDma::import_dmabuf.
    let local = (|| -> Result<(), String> {
        let bo = bundle
            .gbm
            .create_buffer_object::<()>(width, height, Fourcc::Xrgb8888, bundle.alloc_flags)
            .map_err(|e| format!("gbm.create_buffer_object {}", io_err(&e)))?;
        let gbm_buf = GbmBuffer::from_bo(bo, false);
        let dmabuf = gbm_buf
            .export()
            .map_err(|e| format!("GbmBuffer::export {e}"))?;
        let _texture = bundle
            .renderer
            .import_dmabuf(&dmabuf, None)
            .map_err(|e| format!("ImportDma::import_dmabuf {e}"))?;
        Ok(())
    })();
    let (local_status, local_detail) = match local {
        Ok(()) => (
            "OK".to_string(),
            "same_device_gbm_dmabuf_imported".to_string(),
        ),
        Err(e) => ("UNSUPPORTED".to_string(), e),
    };

    // Coordinator-owned dma_heap/system dma-buf -> Smithay ImportDma (the
    // coordinator keeps the buffer alive across worker epochs).
    let foreign = (|| -> Result<(), String> {
        let fd = foreign_fd
            .try_clone()
            .map_err(|e| format!("dup foreign fd {}", io_err(&e)))?;
        let mut builder = Dmabuf::builder(
            Size::from((width as i32, height as i32)),
            Fourcc::Xrgb8888,
            Modifier::Linear,
            DmabufFlags::empty(),
        );
        if !builder.add_plane(fd, 0, 0, width * 4) {
            return Err("DmabufBuilder::add_plane rejected plane 0".to_string());
        }
        let dmabuf = builder.build().ok_or("DmabufBuilder produced no buffer")?;
        let _texture = bundle
            .renderer
            .import_dmabuf(&dmabuf, None)
            .map_err(|e| format!("ImportDma::import_dmabuf {e}"))?;
        Ok(())
    })();
    let (foreign_status, foreign_detail) = match foreign {
        Ok(()) => ("OK".to_string(), "dma_heap_dmabuf_imported".to_string()),
        Err(e) => ("UNSUPPORTED".to_string(), e),
    };
    (local_status, local_detail, foreign_status, foreign_detail)
}

// ---------------------------------------------------------------------------
// Worker: Smithay composition + VKMS writeback oracle capture
// ---------------------------------------------------------------------------

#[derive(Default, Debug)]
struct VblankState {
    events: usize,
    errors: usize,
    last_crtc: Option<u32>,
    last_seq: u32,
    last_time: Option<String>,
    error: Option<String>,
}

fn wait_vblank(
    event_loop: &mut EventLoop<'static, VblankState>,
    state: &mut VblankState,
    timeout: Duration,
) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    loop {
        if state.events > 0 || state.errors > 0 {
            return Ok(());
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(format!(
                "timeout waiting for DrmDeviceNotifier vblank event after {} ms",
                timeout.as_millis()
            ));
        }
        let remain = deadline - now;
        let step = remain.min(Duration::from_millis(100));
        event_loop
            .dispatch(Some(step), state)
            .map_err(|e| format!("calloop dispatch: {e:?}"))?;
    }
}

#[allow(clippy::too_many_arguments)]
fn worker_step_c_and_frame(
    sock: RawFd,
    epoch: u32,
    frame: u32,
    reporter: &mut SeamReporter,
    control: &mut KmsControl,
    bundle: &mut RendererBundle,
    wb_fd: OwnedFd,
    foreign_fd: OwnedFd,
) -> Result<(), String> {
    let width = control.width;
    let height = control.height;
    let vkms_raw = control.drm_fd.as_raw_fd();
    let t_c = Instant::now();

    // Import the coordinator-owned writeback target into the VKMS KMS device
    // (raw oracle helper; the rendered pixels still come from Smithay's commit).
    let wb_handle = prime_fd_to_handle(vkms_raw, wb_fd.as_raw_fd())
        .map_err(|e| format!("PRIME import writeback target {}", io_err(&e)))?;
    let wb_fb = add_fb2_handle(
        vkms_raw,
        wb_handle,
        width,
        height,
        width * 4,
        DRM_FORMAT_XRGB8888,
    )
    .map_err(|e| {
        let _ = gem_close(vkms_raw, wb_handle);
        format!("ADDFB2 writeback target {}", io_err(&e))
    })?;
    control.wb_handle = wb_handle;
    control.wb_fb = wb_fb;

    let driver_syncobj =
        BasicDevice::get_driver_capability(&control.drm_fd, DriverCapability::SyncObj)
            .map(|v| v.to_string())
            .unwrap_or_else(|e| format!("err({})", io_err(&e)));

    // DMA-BUF import/lifetime probes through the Smithay renderer.
    let (local_status, local_detail, foreign_status, foreign_detail) =
        probe_dmabuf_imports(bundle, &foreign_fd, width, height);
    reporter.ok(
        "step_c_dmabuf_import",
        &format!(
            "local_gbm_dmabuf={local_status} local_detail=[{local_detail}] foreign_dma_heap={foreign_status} foreign_detail=[{foreign_detail}] foreign_owner=coordinator_survives_worker_epochs"
        ),
    );

    let surface = control
        .device
        .create_surface(control.crtc, control.mode, &[control.connector])
        .map_err(|e| format!("DrmDevice::create_surface {}", e))?;
    let surface_crtc = u32::from(surface.crtc());
    reporter.ok(
        "step_c_drm_surface",
        &format!(
            "DrmSurface=OK crtc={surface_crtc} connector={} atomic={} commit_pending={} is_legacy={}",
            u32::from(control.connector),
            control.device.is_atomic(),
            surface.commit_pending(),
            surface.is_legacy()
        ),
    );

    let renderer_formats_src = if let Some(formats) =
        <GlesRenderer as Bind<Dmabuf>>::supported_formats(&bundle.renderer)
    {
        let v: Vec<Format> = formats.iter().copied().collect();
        if v.is_empty() {
            let fallback: Vec<Format> = bundle.renderer.dmabuf_formats().into_iter().collect();
            (fallback, "dmabuf_formats_fallback")
        } else {
            (v, "Bind<Dmabuf>::supported_formats")
        }
    } else {
        let fallback: Vec<Format> = bundle.renderer.dmabuf_formats().into_iter().collect();
        (fallback, "dmabuf_formats_fallback")
    };
    let (renderer_formats, renderer_formats_src) = renderer_formats_src;
    let renderer_formats_len = renderer_formats.len();

    let allocator = GbmAllocator::new(bundle.gbm.clone(), bundle.alloc_flags);
    let mode_source = OutputModeSource::Static {
        size: Size::from((width as i32, height as i32)),
        scale: Scale::from(1.0),
        transform: Transform::Normal,
    };
    let mut compositor: DrmCompositor<GbmAllocator<DrmDeviceFd>, SeamExporter, u64, DrmDeviceFd> =
        DrmCompositor::new(
            mode_source,
            surface,
            None,
            allocator,
            SeamExporter,
            [Fourcc::Xrgb8888],
            renderer_formats,
            control.device.cursor_size(),
            None,
        )
        .map_err(|e| format!("DrmCompositor::new {}", e))?;
    reporter.ok(
        "step_c_compositor",
        &format!(
            "DrmCompositor::new=OK allocator=GbmAllocator<DrmDeviceFd> gbm_alloc_flags={:?} exporter=SeamExporter(PRIME_FD_TO_HANDLE+ADDFB2 on VKMS) color_formats=[Xrgb8888] renderer_formats={} renderer_formats_src={renderer_formats_src} cursor_gbm=None",
            bundle.alloc_flags,
            renderer_formats_len
        ),
    );

    let mut pixels = vec![0u8; (width as usize) * (height as usize) * 4];
    if !fill_pattern(&mut pixels, width, height, frame) {
        return Err("fill_pattern failed for seam element".to_string());
    }
    let texture = bundle
        .renderer
        .import_memory(
            &pixels,
            Fourcc::Xrgb8888,
            Size::from((width as i32, height as i32)),
            false,
        )
        .map_err(|e| format!("ImportMem::import_memory {}", e))?;
    let element = SeamElement::new(texture, width, height);

    let notifier = control
        .notifier
        .take()
        .ok_or("missing DrmDeviceNotifier for vblank")?;
    let mut event_loop: EventLoop<'static, VblankState> =
        EventLoop::try_new().map_err(|e| format!("EventLoop::try_new {e:?}"))?;
    event_loop
        .handle()
        .insert_source(
            notifier,
            |event, meta, state: &mut VblankState| match event {
                DrmEvent::VBlank(crtc) => {
                    state.events += 1;
                    state.last_crtc = Some(u32::from(crtc));
                    if let Some(meta) = meta {
                        state.last_seq = meta.sequence;
                        state.last_time = Some(format!("{:?}", meta.time));
                    }
                }
                DrmEvent::Error(e) => {
                    state.errors += 1;
                    state.error = Some(format!("{e}"));
                }
            },
        )
        .map_err(|e| format!("insert DrmDeviceNotifier: {e:?}"))?;

    let elements = [element];
    let frame_result = compositor
        .render_frame::<GlesRenderer, SeamElement>(
            &mut bundle.renderer,
            &elements,
            Color32F::TRANSPARENT,
            FrameFlags::DEFAULT,
        )
        .map_err(|e| format!("DrmCompositor::render_frame {}", e))?;
    let is_empty = frame_result.is_empty;
    let needs_sync = frame_result.needs_sync();
    drop(frame_result);
    drop(elements);
    if is_empty {
        return Err("DrmCompositor::render_frame returned empty frame".to_string());
    }
    compositor
        .queue_frame(0x534D_0000_0000_0000 | u64::from(epoch))
        .map_err(|e| format!("DrmCompositor::queue_frame {}", e))?;
    let mut vb = VblankState::default();
    wait_vblank(
        &mut event_loop,
        &mut vb,
        Duration::from_millis(WAIT_VBLANK_MS),
    )?;
    if let Some(err) = vb.error.as_ref() {
        return Err(format!("DrmDeviceNotifier error: {err}"));
    }
    let submitted = compositor
        .frame_submitted()
        .map_err(|e| format!("DrmCompositor::frame_submitted {}", e))?;
    if submitted.is_none() {
        return Err("DrmCompositor::frame_submitted returned None".to_string());
    }
    drop(event_loop);

    reporter.ok(
        "step_c_smithay_commit",
        &format!(
            "DrmCompositor render_frame+queue_frame+frame_submitted=OK frame={frame:#x} is_empty=false needs_sync={needs_sync} vblank_events={} vblank_crtc={} vblank_seq={} vblank_time={} compositor_api=DrmDeviceNotifier(VBlank) no_out_fence_api",
            vb.events,
            vb.last_crtc.unwrap_or(0),
            vb.last_seq,
            vb.last_time.as_deref().unwrap_or("-"),
        ),
    );

    // VKMS writeback capture of the CRTC composition produced by Smithay's
    // commit. The current primary fb/mode come from the kernel (GETCRTC), not
    // from a raw frame of our making.
    let cur_crtc =
        get_crtc(vkms_raw, control.plan.crtc_id).map_err(|e| format!("GETCRTC {}", io_err(&e)))?;
    let crtc_fb = cur_crtc.fb_id;
    let wb_plan = control
        .plan
        .writeback
        .as_ref()
        .ok_or("missing writeback plan")?;
    let mut wb_fence: i32 = -1;
    let mut wb_props = vec![
        (wb_plan.crtc_id_prop, control.plan.crtc_id as u64),
        (wb_plan.fb_prop, wb_fb as u64),
    ];
    if let Some(fp) = wb_plan.fence_prop {
        wb_props.push((fp, (&mut wb_fence as *mut i32) as u64));
    }
    let token = 0x534D_0000_0000_1000 | u64::from(epoch);
    let flip_event = if crtc_fb != 0 {
        let mut req = build_modeset_request(&control.plan, crtc_fb, control.mode_blob, &[], &[]);
        req.add(wb_plan.connector_id, wb_props);
        req.user_data = token;
        let flags =
            DRM_MODE_PAGE_FLIP_EVENT | DRM_MODE_ATOMIC_NONBLOCK | DRM_MODE_ATOMIC_ALLOW_MODESET;
        req.commit(vkms_raw, flags)
            .map_err(|e| format!("writeback capture MODE_ATOMIC {}", io_err(&e)))?;
        let ev = wait_event(vkms_raw, WAIT_FENCE_MS)?;
        match parse_event(ev, DRM_EVENT_FLIP_COMPLETE, token) {
            Ok(detail) => format!("FLIP_COMPLETE({detail})"),
            Err(e) => return Err(format!("writeback capture flip event: {e}")),
        }
    } else {
        let mut req = AtomicRequest::new();
        req.add(wb_plan.connector_id, wb_props);
        req.user_data = token;
        req.commit(vkms_raw, 0)
            .map_err(|e| format!("writeback minimal capture MODE_ATOMIC {}", io_err(&e)))?;
        "minimal_commit_no_crtc_fb".to_string()
    };

    let wb_fence_status = if wb_fence >= 0 {
        // SAFETY: kernel wrote a fresh owned writeback out-fence descriptor.
        let ofd = unsafe { OwnedFd::from_raw_fd(wb_fence) };
        let revents = poll_fd(ofd.as_raw_fd(), libc::POLLIN, WAIT_FENCE_MS)
            .map_err(|e| format!("poll writeback fence {}", io_err(&e)))?;
        if revents & libc::POLLIN != 0 {
            "signaled".to_string()
        } else {
            "not_signaled".to_string()
        }
    } else {
        "absent".to_string()
    };

    let detail = format!(
        "FRAME epoch={epoch} frame={frame:#x} label={label} needs_sync={needs_sync} flip_event={} vblank_seq={} vblank_time={} crtc_fb={crtc_fb} wb_fence={wb_fence_status} syncobj_cap={driver_syncobj} dmabuf_local={local_status} dmabuf_local_detail={} dmabuf_foreign={foreign_status} dmabuf_foreign_detail={} c_apply_ms={}",
        flip_event.replace(' ', "_"),
        vb.last_seq,
        vb.last_time.as_deref().unwrap_or("-").replace(' ', "_"),
        sanitize(&local_detail, 120).replace(' ', "_"),
        sanitize(&foreign_detail, 120).replace(' ', "_"),
        t_c.elapsed().as_millis(),
        label = if epoch % 2 == 1 { "A" } else { "B" },
    );
    reporter.ok(
        "step_c_writeback_capture",
        &format!(
            "writeback_connector={} crtc_fb={crtc_fb} flip_event={flip_event} wb_fence={wb_fence_status} oracle=coordinator_readback",
            wb_plan.connector_id,
        ),
    );
    send_msg(sock, &detail, &[]).map_err(|e| format!("send FRAME: {}", io_err(&e)))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Worker entry point
// ---------------------------------------------------------------------------

fn run_seam_worker(sock: OwnedFd, epoch: u32, frame: u32) -> Result<(), String> {
    let raw = sock.as_raw_fd();
    let mut reporter = SeamReporter::new(raw);
    let runtime_links = setup_guest_runtime_links();
    reporter.ok(
        "step_a_guest_runtime",
        &format!("guest_ramfs_symlinks=[{runtime_links}] host_staging=/mnt/runtime/lib (no immutable guest image change)"),
    );
    let mut session = GuestSession::new();
    let (nodes, listing) = scan_nodes(&mut session);
    let res = (|| -> Result<(), String> {
        let mut control = worker_step_a(&mut session, &nodes, epoch, &mut reporter)?;
        let (fd_count, rss_kib) = proc_metrics(None);
        send_msg(
            raw,
            &format!(
                "HELLO epoch={epoch} pid={} width={} height={} master=yes atomic={} node={} driver=vkms mode={}x{} connector={} crtc={} fd_count={fd_count} rss_kib={rss_kib} scan=[{listing}]",
                std::process::id(),
                control.width,
                control.height,
                control.device.is_atomic(),
                control.vkms_node,
                control.width,
                control.height,
                u32::from(control.connector),
                u32::from(control.crtc),
            ),
            &[],
        )
        .map_err(|e| format!("send HELLO: {}", io_err(&e)))?;

        let bundle = build_renderer(&mut session, &nodes, &mut reporter)?;
        let Some(mut bundle) = bundle else {
            reporter.result("NEGATIVE", "reason=renderer_unavailable")?;
            return Ok(());
        };

        send_msg(raw, &format!("WB_REQUEST epoch={epoch}"), &[])
            .map_err(|e| format!("send WB_REQUEST: {}", io_err(&e)))?;
        let (msg, fds) = recv_msg(raw, WAIT_MSG_MS)?;
        if msg != "FDS" || fds.len() != 2 {
            return Err(format!(
                "expected FDS with 2 descriptors, got msg={} fds={}",
                sanitize(&msg, 80),
                fds.len()
            ));
        }
        let mut fds_iter = fds.into_iter();
        let wb_fd = fds_iter.next().ok_or("missing writeback fd")?;
        let foreign_fd = fds_iter.next().ok_or("missing foreign fd")?;
        reporter.ok(
            "step_b_buffers_received",
            &format!("fds=2 via=SCM_RIGHTS wb_fd=1 foreign_fd=1 epoch={epoch}"),
        );

        worker_step_c_and_frame(
            raw,
            epoch,
            frame,
            &mut reporter,
            &mut control,
            &mut bundle,
            wb_fd,
            foreign_fd,
        )?;

        let (msg, extra) = recv_msg(raw, WAIT_MSG_MS)?;
        if !extra.is_empty() || msg != "QUIT" {
            return Err(format!(
                "expected QUIT after FRAME, got msg={} fds={}",
                sanitize(&msg, 80),
                extra.len()
            ));
        }
        reporter.result("PASS", &format!("epoch={epoch} frame={frame:#x}"))?;
        Ok(())
    })();
    match res {
        Ok(()) => Ok(()),
        Err(e) => {
            let clean = sanitize(&e, 300).replace(' ', "_").replace('\n', " ");
            let _ = send_msg(raw, &format!("ERROR reason={clean}"), &[]);
            Err(e)
        }
    }
}

// ---------------------------------------------------------------------------
// CLI + staged-config dispatch
// ---------------------------------------------------------------------------

pub fn run_seam_cli(args: &[String]) -> Result<(), String> {
    if let Some(extra) = args.first() {
        return Err(format!("unknown drm-smithay-seam argument: {extra}"));
    }
    run_seam_coordinator()
}

pub fn run_staged_if_selected(path: &Path) -> Result<bool, String> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(format!("read {}: {}", path.display(), io_err(&e))),
    };
    let mut selected = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            if k.trim() == "mode" && v.trim() == "smith-seam" {
                selected = true;
            }
        }
    }
    if !selected {
        return Ok(false);
    }
    run_seam_coordinator()?;
    Ok(true)
}

pub fn run_worker_cli(args: &[String]) -> Result<(), String> {
    let mut sock_fd: Option<i32> = None;
    let mut epoch: Option<u32> = None;
    let mut frame: Option<u32> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--sock-fd" => {
                i += 1;
                sock_fd = Some(
                    args.get(i)
                        .ok_or_else(|| "--sock-fd requires a value".to_string())?
                        .parse()
                        .map_err(|_| "invalid --sock-fd".to_string())?,
                );
            }
            "--epoch" => {
                i += 1;
                epoch = Some(
                    args.get(i)
                        .ok_or_else(|| "--epoch requires a value".to_string())?
                        .parse()
                        .map_err(|_| "invalid --epoch".to_string())?,
                );
            }
            "--frame" => {
                i += 1;
                let raw = args
                    .get(i)
                    .ok_or_else(|| "--frame requires a value".to_string())?;
                frame = Some(parse_u32(raw)?);
            }
            other => return Err(format!("unknown drm-smithay-seam-worker argument: {other}")),
        }
        i += 1;
    }
    let sock_fd = sock_fd.ok_or_else(|| "--sock-fd required".to_string())?;
    let epoch = epoch.ok_or_else(|| "--epoch required".to_string())?;
    let frame = frame.unwrap_or(FRAME_A);
    // SAFETY: the parent passed this descriptor with CLOEXEC cleared and it is
    // owned solely by this worker process.
    let sock = unsafe { OwnedFd::from_raw_fd(sock_fd) };
    run_seam_worker(sock, epoch, frame)
}

fn parse_u32(raw: &str) -> Result<u32, String> {
    if let Some(hex) = raw.strip_prefix("0x") {
        u32::from_str_radix(hex, 16).map_err(|_| format!("invalid hex u32: {raw}"))
    } else {
        raw.parse().map_err(|_| format!("invalid u32: {raw}"))
    }
}

macro_rules! assert_impl {
    ($ty:ty: $($tr:path),+ $(,)?) => {
        const _: fn() = || {
            fn assert_bound<T: ?Sized $(+ $tr)+>() {}
            assert_bound::<$ty>();
        };
    };
}

macro_rules! assert_not_impl {
    ($ty:ty: $tr:path $(,)?) => {
        const _: fn() = || {
            trait AmbiguousIfImpl<A> {
                fn some_item() {}
            }
            impl<T: ?Sized> AmbiguousIfImpl<()> for T {}
            struct Marker;
            impl<T: ?Sized + $tr> AmbiguousIfImpl<Marker> for T {}
            let _ = Marker;
            let _ = <$ty as AmbiguousIfImpl<_>>::some_item;
        };
    };
}

// Observed Send/thread constraints against pinned Smithay 0.7.1; enforced at
// compile time so a dependency update forces re-audit instead of silently
// invalidating the worker-process placement.
assert_impl!(DrmDeviceFd: Send, Sync);
assert_impl!(DrmDevice: Send, Sync);
assert_not_impl!(GlesRenderer: Send);
assert_not_impl!(GlesRenderer: Sync);

// Keep the guest worker frame selection explicit: coordinator labels odd/even
// epochs A/B and always uses FRAME_A/FRAME_B constants.
const _: [u32; 2] = [FRAME_A, FRAME_B];
const _: usize = MSG_MAX;
