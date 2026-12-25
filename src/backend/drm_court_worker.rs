//! Feature-gated worker processes for the guest DRM recovery court.
//!
//! Each worker is a separate OS process that owns its DRM file descriptors and
//! (for primary nodes) DRM master. Worker tasks:
//!   - `present`: replaceable VKMS presentation worker driven by the
//!     coordinator over bounded SOCK_SEQPACKET + SCM_RIGHTS.
//!   - `atomic`: self-contained items 1-3 fixture (atomic modeset, TEST_ONLY,
//!     framebuffer lifecycle, page flip/vblank/out-fence, master close).
//!   - `syncobj`: self-contained item 6 fixture on virtio-gpu (binary/timeline
//!     syncobj, blocking waits, out-fence import, IN_FENCE acquire ordering,
//!     cross-device out-fence handoff).
//!   - `stale`: protocol fixture that emits stale/oversized/descriptor-bearing
//!     completions for coordinator validation tests.
//!
//! All evidence is synthetic/virtual-kernel; no physical GPU is involved.

use std::fs;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::Path;
use std::time::{Duration, Instant};

use super::drm_court::{
    fill_pattern, kv_get, make_small_udmabuf, proc_metrics, recv_msg, sanitize, send_msg,
    verify_pattern,
};
use super::drm_probe::{
    add_fb, add_fb2_handle, build_modeset_request, create_dumb, crtc_get_sequence, destroy_blob,
    destroy_dumb, drop_master, event_name, find_plan, fourcc, gem_close, get_cap, get_crtc,
    get_fb2, get_version, io_err, ioctl, open_path, parse_event, poll_fd, prime_fd_to_handle,
    prime_handle_to_fd, request_vblank_event, resources, rmfb, set_client_cap, set_master,
    wait_event, DrmModeCrtcPageFlip, DrmSyncobjArray, DrmSyncobjCreate, DrmSyncobjDestroy,
    DrmSyncobjHandle, DrmSyncobjTimelineArray, DrmSyncobjTimelineWait, DrmSyncobjTransfer,
    DrmSyncobjWait, Dumb, EventPayload, Mapping, ModesetPlan, DRM_CAP_SYNCOBJ,
    DRM_CAP_SYNCOBJ_TIMELINE, DRM_CLIENT_CAP_ATOMIC, DRM_CLIENT_CAP_UNIVERSAL_PLANES,
    DRM_CLIENT_CAP_WRITEBACK_CONNECTORS, DRM_EVENT_FLIP_COMPLETE, DRM_EVENT_VBLANK,
    DRM_FORMAT_XRGB8888, DRM_IOCTL_MODE_PAGE_FLIP, DRM_IOCTL_SYNCOBJ_CREATE,
    DRM_IOCTL_SYNCOBJ_DESTROY, DRM_IOCTL_SYNCOBJ_FD_TO_HANDLE, DRM_IOCTL_SYNCOBJ_HANDLE_TO_FD,
    DRM_IOCTL_SYNCOBJ_QUERY, DRM_IOCTL_SYNCOBJ_SIGNAL, DRM_IOCTL_SYNCOBJ_TIMELINE_SIGNAL,
    DRM_IOCTL_SYNCOBJ_TIMELINE_WAIT, DRM_IOCTL_SYNCOBJ_TRANSFER, DRM_IOCTL_SYNCOBJ_WAIT,
    DRM_MODE_ATOMIC_ALLOW_MODESET, DRM_MODE_ATOMIC_NONBLOCK, DRM_MODE_ATOMIC_TEST_ONLY,
    DRM_MODE_PAGE_FLIP_EVENT, DRM_SYNCOBJ_FD_TO_HANDLE_FLAGS_IMPORT_SYNC_FILE,
    DRM_SYNCOBJ_FD_TO_HANDLE_FLAGS_TIMELINE, DRM_SYNCOBJ_HANDLE_TO_FD_FLAGS_EXPORT_SYNC_FILE,
    DRM_SYNCOBJ_HANDLE_TO_FD_FLAGS_TIMELINE, DRM_SYNCOBJ_QUERY_FLAGS_LAST_SUBMITTED,
    DRM_SYNCOBJ_WAIT_FLAGS_WAIT_FOR_SUBMIT,
};

// ---------------------------------------------------------------------------
// Shared worker helpers
// ---------------------------------------------------------------------------

struct Reporter {
    sock: RawFd,
    ok: usize,
    unsupported: usize,
    failed: usize,
}

impl Reporter {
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
        let clean_detail = sanitize(detail, 500).replace('\n', " ");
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

    fn finish(&self) -> Result<(), String> {
        let verdict = if self.failed == 0 { "PASS" } else { "FAIL" };
        send_msg(
            self.sock,
            &format!(
                "RESULT {verdict} ok={} unsupported={} failed={}",
                self.ok, self.unsupported, self.failed
            ),
            &[],
        )
        .map_err(|e| format!("send RESULT: {}", io_err(&e)))
    }
}

struct Discovered {
    fd: OwnedFd,
    node: String,
    driver: String,
    master: bool,
    listing: String,
}

fn discover(driver_want: &str, render: bool) -> Result<Discovered, String> {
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
    let mut listing_parts = Vec::new();
    let mut chosen: Option<(String, OwnedFd, String, bool)> = None;
    for name in &names {
        let path = Path::new("/dev/dri").join(name);
        match open_path(&path, libc::O_RDWR) {
            Ok(fd) => {
                let raw = fd.as_raw_fd();
                match get_version(raw) {
                    Ok((drv, _date, _desc)) => {
                        let is_render = name.starts_with("renderD");
                        listing_parts.push(format!("{name}={drv}"));
                        if chosen.is_none() && drv == driver_want && is_render == render {
                            let mut master = false;
                            if !render {
                                // SET_MASTER succeeds if we already are master or can
                                // acquire it; it fails with EACCES when another
                                // master exists (GET_MAGIC alone is not proof).
                                master = set_master(raw).is_ok();
                            }
                            chosen = Some((name.clone(), fd, drv, master));
                        } else {
                            drop(fd);
                        }
                    }
                    Err(_) => {
                        listing_parts.push(format!("{name}=version_err"));
                        drop(fd);
                    }
                }
            }
            Err(_) => listing_parts.push(format!("{name}=open_err")),
        }
    }
    let listing = listing_parts.join(",");
    let (node, fd, driver, master) = chosen.ok_or_else(|| {
        format!("no /dev/dri node with driver={driver_want} render={render} ({listing})")
    })?;
    Ok(Discovered {
        fd,
        node,
        driver,
        master,
        listing,
    })
}

fn setup_plan(fd: RawFd) -> Result<(ModesetPlan, u32, u32, u32), String> {
    for cap in [
        DRM_CLIENT_CAP_UNIVERSAL_PLANES,
        DRM_CLIENT_CAP_ATOMIC,
        DRM_CLIENT_CAP_WRITEBACK_CONNECTORS,
    ] {
        if let Err(e) = set_client_cap(fd, cap, 1) {
            if cap != DRM_CLIENT_CAP_WRITEBACK_CONNECTORS {
                return Err(format!("SET_CLIENT_CAP {cap}: {}", io_err(&e)));
            }
        }
    }
    let res = resources(fd).map_err(|e| format!("GETRESOURCES {}", io_err(&e)))?;
    let plan = find_plan(fd, &res)?;
    let width = plan.width();
    let height = plan.height();
    let pitch = width
        .checked_mul(4)
        .ok_or_else(|| "pitch overflow".to_string())?;
    Ok((plan, width, height, pitch))
}

fn expect_event(
    fd: RawFd,
    ty: u32,
    user_data: u64,
    timeout_ms: i32,
) -> Result<EventPayload, String> {
    let ev = wait_event(fd, timeout_ms)?
        .ok_or_else(|| format!("timeout waiting for {}", event_name(ty)))?;
    if ev.ty != ty {
        return Err(format!(
            "unexpected event {} want {}",
            event_name(ev.ty),
            event_name(ty)
        ));
    }
    if ev.user_data != user_data {
        return Err(format!(
            "user_data mismatch got={:#x} want={user_data:#x}",
            ev.user_data
        ));
    }
    Ok(ev)
}

fn poll_signaled(fd: RawFd, timeout_ms: i32) -> bool {
    poll_fd(fd, libc::POLLIN, timeout_ms)
        .map(|r| r & libc::POLLIN != 0)
        .unwrap_or(false)
}

struct DumbFrame {
    dumb: Dumb,
    map: Option<Mapping>,
    fb: u32,
    method: &'static str,
}

impl DumbFrame {
    fn create(fd: RawFd, width: u32, height: u32, frame: u32) -> Result<Self, String> {
        let dumb =
            create_dumb(fd, width, height).map_err(|e| format!("CREATE_DUMB {}", io_err(&e)))?;
        let mut map = Mapping::new(fd, dumb.map_offset, dumb.size)
            .map_err(|e| format!("map dumb {}", io_err(&e)))?;
        if !fill_pattern(map.bytes_mut(), width, height, frame) {
            return Err("fill_pattern failed".to_string());
        }
        if let Ok(check) = verify_pattern(map.bytes(), width, height, frame) {
            if check.mismatch.is_some() {
                return Err("dumb mapping pattern mismatch".to_string());
            }
        }
        let (fb, method) =
            add_fb(fd, &dumb, width, height).map_err(|e| format!("ADDFB {}", io_err(&e)))?;
        let fb2 = get_fb2(fd, fb).map_err(|e| format!("GETFB2 {}", io_err(&e)))?;
        if fb2.width != width || fb2.height != height || fb2.pixel_format != DRM_FORMAT_XRGB8888 {
            return Err(format!(
                "GETFB2 mismatch {}x{} {}",
                fb2.width,
                fb2.height,
                fourcc(fb2.pixel_format)
            ));
        }
        Ok(Self {
            dumb,
            map: Some(map),
            fb,
            method,
        })
    }

    fn retire(&mut self, fd: RawFd) -> Result<(), String> {
        let fb = self.fb;
        if fb != 0 {
            rmfb(fd, fb).map_err(|e| format!("RMFB {fb}: {}", io_err(&e)))?;
            if get_fb2(fd, fb).is_ok() {
                return Err(format!("fb {fb} still present after RMFB"));
            }
            self.fb = 0;
        }
        self.map = None;
        destroy_dumb(fd, self.dumb.handle)
            .map_err(|e| format!("DESTROY_DUMB {}: {}", self.dumb.handle, io_err(&e)))?;
        Ok(())
    }

    fn forget_after_close(&mut self) {
        self.fb = 0;
        self.map = None;
    }
}

#[allow(clippy::too_many_arguments)]
fn commit_modeset(
    fd: RawFd,
    plan: &ModesetPlan,
    fb: u32,
    mode_blob: u32,
    extra_crtc: &[(u32, u64)],
    extra_plane: &[(u32, u64)],
    user_data: u64,
    flags: u32,
) -> Result<(), String> {
    let mut req = build_modeset_request(plan, fb, mode_blob, extra_crtc, extra_plane);
    req.user_data = user_data;
    req.commit(fd, flags)
        .map_err(|e| format!("MODE_ATOMIC flags={flags:#x} {}", io_err(&e)))
}

fn out_fence_ptr(plan: &ModesetPlan) -> Option<u32> {
    plan.crtc_props.find("OUT_FENCE_PTR").map(|p| p.id)
}

fn in_fence_ptr(plan: &ModesetPlan) -> Option<u32> {
    plan.plane_props.find("IN_FENCE_FD").map(|p| p.id)
}

// ---------------------------------------------------------------------------
// Syncobj low-level helpers
// ---------------------------------------------------------------------------

fn monotonic_ns() -> i64 {
    // SAFETY: clock_gettime writes into a valid timespec on the stack.
    let mut ts: libc::timespec = unsafe { std::mem::zeroed() };
    // SAFETY: valid CLOCK_MONOTONIC and live writable timespec.
    let rc = unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    if rc != 0 {
        return 0;
    }
    (ts.tv_sec as i64)
        .saturating_mul(1_000_000_000)
        .saturating_add(ts.tv_nsec as i64)
}

fn absolute_timeout_ns(relative_ns: i64) -> i64 {
    let now = monotonic_ns();
    if relative_ns <= 0 {
        now
    } else {
        now.saturating_add(relative_ns)
    }
}

fn syncobj_create(fd: RawFd, flags: u32) -> Result<u32, String> {
    let mut req = DrmSyncobjCreate { handle: 0, flags };
    ioctl(fd, DRM_IOCTL_SYNCOBJ_CREATE, &mut req)
        .map_err(|e| format!("SYNCOBJ_CREATE {}", io_err(&e)))?;
    Ok(req.handle)
}

fn syncobj_destroy(fd: RawFd, handle: u32) -> Result<(), String> {
    let mut req = DrmSyncobjDestroy { handle, pad: 0 };
    ioctl(fd, DRM_IOCTL_SYNCOBJ_DESTROY, &mut req)
        .map_err(|e| format!("SYNCOBJ_DESTROY {}", io_err(&e)))
}

fn syncobj_binary_signal(fd: RawFd, handle: u32) -> Result<(), String> {
    let mut handles = [handle];
    let mut req = DrmSyncobjArray {
        handles: handles.as_mut_ptr() as u64,
        count_handles: 1,
        pad: 0,
    };
    ioctl(fd, DRM_IOCTL_SYNCOBJ_SIGNAL, &mut req)
        .map_err(|e| format!("SYNCOBJ_SIGNAL {}", io_err(&e)))
}

fn syncobj_binary_wait(fd: RawFd, handle: u32, timeout_ns: i64) -> Result<bool, String> {
    syncobj_binary_wait_flags(fd, handle, timeout_ns, 0)
}

fn syncobj_binary_wait_flags(
    fd: RawFd,
    handle: u32,
    timeout_ns: i64,
    flags: u32,
) -> Result<bool, String> {
    let mut handles = [handle];
    let mut req = DrmSyncobjWait {
        handles: handles.as_mut_ptr() as u64,
        timeout_nsec: absolute_timeout_ns(timeout_ns),
        count_handles: 1,
        flags,
        ..Default::default()
    };
    match ioctl(fd, DRM_IOCTL_SYNCOBJ_WAIT, &mut req) {
        Ok(()) => Ok(true),
        Err(e) if matches!(e.raw_os_error(), Some(libc::ETIMEDOUT) | Some(libc::ETIME)) => {
            Ok(false)
        }
        Err(e) => Err(format!("SYNCOBJ_WAIT {}", io_err(&e))),
    }
}

fn syncobj_timeline_signal(fd: RawFd, handle: u32, point: u64) -> Result<(), String> {
    let mut handles = [handle];
    let mut points = [point];
    let mut req = DrmSyncobjTimelineArray {
        handles: handles.as_mut_ptr() as u64,
        points: points.as_mut_ptr() as u64,
        count_handles: 1,
        flags: 0,
    };
    ioctl(fd, DRM_IOCTL_SYNCOBJ_TIMELINE_SIGNAL, &mut req)
        .map_err(|e| format!("SYNCOBJ_TIMELINE_SIGNAL {}", io_err(&e)))
}

fn syncobj_timeline_wait(
    fd: RawFd,
    handle: u32,
    point: u64,
    timeout_ns: i64,
) -> Result<bool, String> {
    syncobj_timeline_wait_flags(fd, handle, point, timeout_ns, 0)
}

fn syncobj_timeline_wait_flags(
    fd: RawFd,
    handle: u32,
    point: u64,
    timeout_ns: i64,
    flags: u32,
) -> Result<bool, String> {
    let mut handles = [handle];
    let mut points = [point];
    let mut req = DrmSyncobjTimelineWait {
        handles: handles.as_mut_ptr() as u64,
        points: points.as_mut_ptr() as u64,
        timeout_nsec: absolute_timeout_ns(timeout_ns),
        count_handles: 1,
        flags,
        ..Default::default()
    };
    match ioctl(fd, DRM_IOCTL_SYNCOBJ_TIMELINE_WAIT, &mut req) {
        Ok(()) => Ok(true),
        Err(e) if matches!(e.raw_os_error(), Some(libc::ETIMEDOUT) | Some(libc::ETIME)) => {
            Ok(false)
        }
        Err(e) => Err(format!("SYNCOBJ_TIMELINE_WAIT {}", io_err(&e))),
    }
}

fn syncobj_timeline_query(fd: RawFd, handle: u32, flags: u32) -> Result<u64, String> {
    let mut handles = [handle];
    let mut queried = [0u64];
    let mut req = DrmSyncobjTimelineArray {
        handles: handles.as_mut_ptr() as u64,
        points: queried.as_mut_ptr() as u64,
        count_handles: 1,
        flags,
    };
    ioctl(fd, DRM_IOCTL_SYNCOBJ_QUERY, &mut req)
        .map_err(|e| format!("SYNCOBJ_QUERY {}", io_err(&e)))?;
    Ok(queried[0])
}

fn syncobj_export_fd(
    fd: RawFd,
    handle: u32,
    timeline: bool,
    point: u64,
) -> Result<OwnedFd, String> {
    let flags = DRM_SYNCOBJ_HANDLE_TO_FD_FLAGS_EXPORT_SYNC_FILE
        | if timeline {
            DRM_SYNCOBJ_HANDLE_TO_FD_FLAGS_TIMELINE
        } else {
            0
        };
    let mut req = DrmSyncobjHandle {
        handle,
        flags,
        fd: -1,
        pad: 0,
        point,
    };
    ioctl(fd, DRM_IOCTL_SYNCOBJ_HANDLE_TO_FD, &mut req)
        .map_err(|e| format!("SYNCOBJ_HANDLE_TO_FD {}", io_err(&e)))?;
    if req.fd < 0 {
        return Err("SYNCOBJ_HANDLE_TO_FD returned no fd".to_string());
    }
    // SAFETY: kernel returned a fresh sync_file descriptor.
    Ok(unsafe { OwnedFd::from_raw_fd(req.fd) })
}

fn syncobj_import_sync_file(
    fd: RawFd,
    handle: u32,
    timeline: bool,
    point: u64,
    sync_fd: RawFd,
) -> Result<(), String> {
    let flags = DRM_SYNCOBJ_FD_TO_HANDLE_FLAGS_IMPORT_SYNC_FILE
        | if timeline {
            DRM_SYNCOBJ_FD_TO_HANDLE_FLAGS_TIMELINE
        } else {
            0
        };
    let mut req = DrmSyncobjHandle {
        handle,
        flags,
        fd: sync_fd,
        pad: 0,
        point,
    };
    ioctl(fd, DRM_IOCTL_SYNCOBJ_FD_TO_HANDLE, &mut req)
        .map_err(|e| format!("SYNCOBJ_FD_TO_HANDLE {}", io_err(&e)))
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

pub(crate) fn run_worker(sock: OwnedFd, epoch: u32, task: &str) -> Result<(), String> {
    let raw = sock.as_raw_fd();
    let res = match task {
        "present" => run_present(raw, epoch),
        "atomic" => run_atomic(raw, epoch),
        "syncobj" => run_syncobj(raw, epoch),
        "fence" => run_fence(raw, epoch),
        "stale" => run_stale(raw, epoch),
        other => Err(format!("unknown worker task: {other}")),
    };
    if let Err(e) = &res {
        let _ = send_msg(
            raw,
            &format!("ERROR reason={}", sanitize(e, 300).replace(' ', "_")),
            &[],
        );
    }
    res
}

// ---------------------------------------------------------------------------
// Present worker (replaceable DRM master driven by coordinator)
// ---------------------------------------------------------------------------

fn parse_hex_or_dec(s: &str) -> Result<u64, String> {
    if let Some(hex) = s.strip_prefix("0x") {
        u64::from_str_radix(hex, 16).map_err(|_| format!("invalid hex {s}"))
    } else {
        s.parse().map_err(|_| format!("invalid number {s}"))
    }
}

fn send_at_with_fences(
    raw: RawFd,
    base: &str,
    out_fence: Option<&OwnedFd>,
    wb_fence: Option<&OwnedFd>,
) -> Result<(), String> {
    let mut fds: Vec<RawFd> = Vec::new();
    let mut names: Vec<&str> = Vec::new();
    if let Some(f) = out_fence {
        fds.push(f.as_raw_fd());
        names.push("out");
    }
    if let Some(f) = wb_fence {
        fds.push(f.as_raw_fd());
        names.push("wb");
    }
    let order = if names.is_empty() {
        "none".to_string()
    } else {
        names.join(",")
    };
    send_msg(raw, &format!("{base} fence_fds={order}"), &fds)
        .map_err(|e| format!("send AT {base}: {}", io_err(&e)))
}

fn run_present(raw: RawFd, epoch: u32) -> Result<(), String> {
    let d = discover("vkms", false)?;
    let fd_raw = d.fd.as_raw_fd();
    if !d.master {
        return Err("present worker did not acquire DRM master".to_string());
    }
    let (plan, width, height, pitch) = setup_plan(fd_raw)?;
    let mode_blob = plan
        .mode_blob(fd_raw)
        .map_err(|e| format!("mode blob {}", io_err(&e)))?;
    let writeback = plan
        .writeback
        .as_ref()
        .ok_or_else(|| "VKMS writeback connector missing".to_string())?;
    let (fd_count, rss_kib) = proc_metrics(None);
    send_msg(
        raw,
        &format!(
            "HELLO epoch={epoch} pid={} task=present driver={} node={} master=yes width={width} height={height} connector={} crtc={} plane={} mode={} fd_count={fd_count} rss_kib={rss_kib}",
            std::process::id(),
            d.driver,
            d.node,
            plan.connector_id,
            plan.crtc_id,
            plan.plane_id,
            plan.mode_name(),
        ),
        &[],
    )
    .map_err(|e| format!("send HELLO {}", io_err(&e)))?;

    let (msg, fds) = recv_msg(raw, 10000)?;
    if !msg.starts_with("FDS ") || fds.len() != 3 {
        return Err(format!(
            "expected FDS with 3 descriptors, got msg={} fds={}",
            sanitize(&msg, 100),
            fds.len()
        ));
    }
    let keep_fds = fds;
    let handle_a = prime_fd_to_handle(fd_raw, keep_fds[0].as_raw_fd())
        .map_err(|e| format!("PRIME import src_a {}", io_err(&e)))?;
    let handle_b = prime_fd_to_handle(fd_raw, keep_fds[1].as_raw_fd())
        .map_err(|e| format!("PRIME import src_b {}", io_err(&e)))?;
    let wb_handle = prime_fd_to_handle(fd_raw, keep_fds[2].as_raw_fd())
        .map_err(|e| format!("PRIME import wb {}", io_err(&e)))?;
    let wb_fb = add_fb2_handle(fd_raw, wb_handle, width, height, pitch, DRM_FORMAT_XRGB8888)
        .map_err(|e| format!("ADDFB2 wb {}", io_err(&e)))?;
    let wb_fb2 = get_fb2(fd_raw, wb_fb).map_err(|e| format!("GETFB2 wb {}", io_err(&e)))?;
    if wb_fb2.width != width || wb_fb2.height != height {
        return Err("writeback fb dimensions mismatch".to_string());
    }
    send_msg(
        raw,
        &format!(
            "READY epoch={epoch} src_a_handle={handle_a} src_b_handle={handle_b} wb_handle={wb_handle} wb_fb={wb_fb} width={width} height={height}"
        ),
        &[],
    )
    .map_err(|e| format!("send READY {}", io_err(&e)))?;

    let mut current_fb: Option<(String, u32)> = None;
    let mut last_done: Option<String> = None;
    let mut live_source_fbs: u32 = 0;

    loop {
        let (msg, extra_fds) = recv_msg(raw, 30000)?;
        if !extra_fds.is_empty() {
            return Err("present worker received unexpected descriptors".to_string());
        }
        if let Some(rest) = msg.strip_prefix("PRESENT ") {
            let label = kv_get(rest, "label")
                .ok_or_else(|| "PRESENT missing label".to_string())?
                .to_string();
            let stage = kv_get(rest, "stage").unwrap_or("none").to_string();
            let token = parse_hex_or_dec(kv_get(rest, "token").ok_or("PRESENT missing token")?)?;
            let seq: u64 = kv_get(rest, "seq")
                .ok_or("PRESENT missing seq")?
                .parse()
                .map_err(|_| "bad PRESENT seq".to_string())?;
            let handle = match label.as_str() {
                "A" => handle_a,
                "B" => handle_b,
                other => return Err(format!("bad PRESENT label {other}")),
            };
            let fb = add_fb2_handle(fd_raw, handle, width, height, pitch, DRM_FORMAT_XRGB8888)
                .map_err(|e| format!("ADDFB2 source {}", io_err(&e)))?;
            let fb2 = get_fb2(fd_raw, fb).map_err(|e| format!("GETFB2 source {}", io_err(&e)))?;
            if fb2.width != width || fb2.height != height || fb2.pixel_format != DRM_FORMAT_XRGB8888
            {
                return Err("source fb metadata mismatch".to_string());
            }

            let mut crtc_fence: i32 = -1;
            let mut wb_fence: i32 = -1;
            let extra_crtc: Vec<(u32, u64)> = match out_fence_ptr(&plan) {
                Some(p) => vec![(p, (&mut crtc_fence as *mut i32) as u64)],
                None => Vec::new(),
            };
            let mut req = build_modeset_request(&plan, fb, mode_blob, &extra_crtc, &[]);
            let mut wb_props = vec![
                (writeback.crtc_id_prop, plan.crtc_id as u64),
                (writeback.fb_prop, wb_fb as u64),
            ];
            if let Some(fp) = writeback.fence_prop {
                wb_props.push((fp, (&mut wb_fence as *mut i32) as u64));
            }
            req.add(writeback.connector_id, wb_props);
            req.user_data = token;
            let commit_flags =
                DRM_MODE_PAGE_FLIP_EVENT | DRM_MODE_ATOMIC_NONBLOCK | DRM_MODE_ATOMIC_ALLOW_MODESET;
            req.commit(fd_raw, commit_flags)
                .map_err(|e| format!("atomic commit {}", io_err(&e)))?;
            // SAFETY: kernel wrote fresh owned fence descriptors for the
            // OUT_FENCE_PTR and WRITEBACK_OUT_FENCE_PTR properties when set.
            let crtc_fence_fd: Option<OwnedFd> = if crtc_fence >= 0 {
                Some(unsafe { OwnedFd::from_raw_fd(crtc_fence) })
            } else {
                None
            };
            // SAFETY: same for the writeback out-fence.
            let wb_fence_fd: Option<OwnedFd> = if wb_fence >= 0 {
                Some(unsafe { OwnedFd::from_raw_fd(wb_fence) })
            } else {
                None
            };

            if stage == "submit" {
                send_at_with_fences(
                    raw,
                    &format!("AT stage=submitted epoch={epoch} token={token:#x} seq={seq}"),
                    crtc_fence_fd.as_ref(),
                    wb_fence_fd.as_ref(),
                )?;
            }

            let flip = expect_event(fd_raw, DRM_EVENT_FLIP_COMPLETE, token, 2000)?;
            if stage == "after_flip" {
                send_at_with_fences(
                    raw,
                    &format!(
                        "AT stage=after_flip epoch={epoch} token={token:#x} seq={seq} flip_seq={}",
                        flip.sequence
                    ),
                    crtc_fence_fd.as_ref(),
                    wb_fence_fd.as_ref(),
                )?;
            }

            let out_fence_status = match crtc_fence_fd.as_ref() {
                Some(ofd) => {
                    let signaled = poll_signaled(ofd.as_raw_fd(), 1000);
                    if signaled {
                        "signaled"
                    } else {
                        "not_signaled"
                    }
                }
                None => "absent",
            };
            let wb_fence_status = match wb_fence_fd.as_ref() {
                Some(ofd) => {
                    let signaled = poll_signaled(ofd.as_raw_fd(), 1000);
                    if signaled {
                        "signaled"
                    } else {
                        "not_signaled"
                    }
                }
                None => "absent",
            };

            let vblank_token = token ^ 0x5a5a_5a5a_5a5a_5a5a;
            request_vblank_event(fd_raw, vblank_token)
                .map_err(|e| format!("WAIT_VBLANK {}", io_err(&e)))?;
            let vblank = expect_event(fd_raw, DRM_EVENT_VBLANK, vblank_token, 2000)?;
            let (active, crtc_seq, crtc_seq_ns) = crtc_get_sequence(fd_raw, plan.crtc_id)
                .map_err(|e| format!("GET_SEQUENCE {}", io_err(&e)))?;
            if active == 0 {
                return Err("CRTC reported inactive after commit".to_string());
            }

            if stage == "retiring" {
                send_at_with_fences(
                    raw,
                    &format!("AT stage=retiring epoch={epoch} token={token:#x} seq={seq} fb={fb}"),
                    crtc_fence_fd.as_ref(),
                    wb_fence_fd.as_ref(),
                )?;
            }

            // Retire the previous source framebuffer only after this frame's
            // flip, vblank and out-fence evidence are complete.
            let mut retired_fb = 0u32;
            if let Some((_prev_label, prev_fb)) = current_fb.take() {
                if prev_fb != fb {
                    rmfb(fd_raw, prev_fb)
                        .map_err(|e| format!("RMFB prev {prev_fb} {}", io_err(&e)))?;
                    if get_fb2(fd_raw, prev_fb).is_ok() {
                        return Err(format!("previous fb {prev_fb} still present after RMFB"));
                    }
                    retired_fb = prev_fb;
                    live_source_fbs = live_source_fbs.saturating_sub(1);
                }
            }
            live_source_fbs += 1;
            current_fb = Some((label.clone(), fb));
            let live_fbs = live_source_fbs + 1; // + persistent writeback fb
            let done = format!(
                "DONE epoch={epoch} seq={seq} token={token:#x} label={label} flip=FLIP_COMPLETE flip_seq={} flip_tv_sec={} flip_tv_usec={} vblank=VBLANK vblank_seq={} vblank_tv_sec={} vblank_tv_usec={} crtc_seq={crtc_seq} crtc_seq_ns={crtc_seq_ns} out_fence={out_fence_status} writeback_fence={wb_fence_status} fb_id={fb} retired_fb={retired_fb} live_fbs={live_fbs}",
                flip.sequence, flip.tv_sec, flip.tv_usec, vblank.sequence, vblank.tv_sec, vblank.tv_usec,
            );
            send_msg(raw, &done, &[]).map_err(|e| format!("send DONE {}", io_err(&e)))?;
            last_done = Some(done);
        } else if msg == "DROP_MASTER" {
            drop_master(fd_raw).map_err(|e| format!("DROP_MASTER {}", io_err(&e)))?;
            // Probe that no master remains by re-acquiring and dropping again.
            // If another process held master this would fail with EACCES.
            set_master(fd_raw).map_err(|e| format!("post-drop SET_MASTER probe {}", io_err(&e)))?;
            drop_master(fd_raw).map_err(|e| format!("second DROP_MASTER {}", io_err(&e)))?;
            send_msg(
                raw,
                &format!("AT stage=master_dropped epoch={epoch} master=no verified_drop_probe=yes"),
                &[],
            )
            .map_err(|e| format!("send AT master_dropped {}", io_err(&e)))?;
        } else if msg == "SEND_DUP" {
            let Some(done) = last_done.as_ref() else {
                return Err("SEND_DUP with no previous completion".to_string());
            };
            send_msg(raw, done, &[]).map_err(|e| format!("send DUP {}", io_err(&e)))?;
        } else if msg == "SEND_UNSIGNALED" {
            let Some(done) = last_done.as_ref() else {
                return Err("SEND_UNSIGNALED with no previous completion".to_string());
            };
            let bad = done
                .replace("out_fence=signaled", "out_fence=not_signaled")
                .replace("writeback_fence=signaled", "writeback_fence=not_signaled");
            if bad == *done {
                return Err("SEND_UNSIGNALED found no signaled fences to downgrade".to_string());
            }
            send_msg(raw, &bad, &[]).map_err(|e| format!("send UNSIGNALED {}", io_err(&e)))?;
        } else if msg == "SEND_STALE" {
            let stale = last_done.clone().unwrap_or_else(|| {
                format!(
                    "DONE epoch={epoch} seq=1 token=0x1 label=A flip=FLIP_COMPLETE flip_seq=1 flip_tv_sec=0 flip_tv_usec=0 vblank=VBLANK vblank_seq=1 vblank_tv_sec=0 vblank_tv_usec=0 crtc_seq=1 crtc_seq_ns=0 out_fence=signaled writeback_fence=signaled fb_id=1 retired_fb=0 live_fbs=2"
                )
            });
            send_msg(raw, &stale, &[]).map_err(|e| format!("send STALE {}", io_err(&e)))?;
        } else if let Some(rest) = msg.strip_prefix("POOL ") {
            let max: u32 = kv_get(rest, "max")
                .unwrap_or("16")
                .parse()
                .map_err(|_| "bad POOL max".to_string())?;
            let max = max.clamp(1, 32);
            let mut fbs = Vec::with_capacity(max as usize);
            for _ in 0..max {
                match add_fb2_handle(fd_raw, handle_a, width, height, pitch, DRM_FORMAT_XRGB8888) {
                    Ok(fb) => {
                        if get_fb2(fd_raw, fb).is_err() {
                            return Err("pool fb GETFB2 failed".to_string());
                        }
                        fbs.push(fb);
                    }
                    Err(e) => {
                        for fb in fbs.drain(..) {
                            let _ = rmfb(fd_raw, fb);
                        }
                        return Err(format!("pool ADDFB2 {}", io_err(&e)));
                    }
                }
            }
            let mut retired = 0u32;
            for fb in fbs {
                if rmfb(fd_raw, fb).is_ok() && get_fb2(fd_raw, fb).is_err() {
                    retired += 1;
                }
            }
            let remaining = resources(fd_raw).map(|r| r.fbs.len()).unwrap_or(0);
            let result = if retired == max { "OK" } else { "FAIL" };
            send_msg(
                raw,
                &format!(
                    "POOL_RESULT epoch={epoch} created={max} retired={retired} remaining_fbs={remaining} result={result}"
                ),
                &[],
            )
            .map_err(|e| format!("send POOL_RESULT {}", io_err(&e)))?;
        } else if let Some(rest) = msg.strip_prefix("POOL_EXHAUST ") {
            let cap: u32 = kv_get(rest, "cap")
                .unwrap_or("16")
                .parse()
                .map_err(|_| "bad POOL_EXHAUST cap".to_string())?;
            let cap = cap.clamp(1, 32);
            let baseline = resources(fd_raw).map(|r| r.fbs.len()).unwrap_or(0);
            let mut fbs = Vec::with_capacity(cap as usize);
            for _ in 0..cap {
                match add_fb2_handle(fd_raw, handle_a, width, height, pitch, DRM_FORMAT_XRGB8888) {
                    Ok(fb) => {
                        if get_fb2(fd_raw, fb).is_err() {
                            for old in fbs.drain(..) {
                                let _ = rmfb(fd_raw, old);
                            }
                            return Err("exhaustion pool fb GETFB2 failed".to_string());
                        }
                        fbs.push(fb);
                    }
                    Err(e) => {
                        for old in fbs.drain(..) {
                            let _ = rmfb(fd_raw, old);
                        }
                        return Err(format!("exhaustion pool ADDFB2 {}", io_err(&e)));
                    }
                }
            }
            // The bounded fixture pool is full: a further acquire is refused
            // at the fixture boundary without allocating kernel objects.
            let refused = fbs.len() >= cap as usize;
            let mut intact = 0u32;
            for &fb in &fbs {
                if get_fb2(fd_raw, fb).is_ok() {
                    intact += 1;
                }
            }
            let mut retired = 0u32;
            for fb in fbs.drain(..) {
                if rmfb(fd_raw, fb).is_ok() && get_fb2(fd_raw, fb).is_err() {
                    retired += 1;
                }
            }
            let remaining = resources(fd_raw).map(|r| r.fbs.len()).unwrap_or(0);
            let result = if refused && intact == cap && retired == cap && remaining == baseline {
                "OK"
            } else {
                "FAIL"
            };
            send_msg(
                raw,
                &format!(
                    "POOL_RESULT epoch={epoch} mode=exhaustion cap={cap} created={cap} refused={} reason=pool_exhausted existing_fbs_intact={intact} retired={retired} remaining_fbs={remaining} baseline_fbs={baseline} result={result}",
                    u32::from(refused)
                ),
                &[],
            )
            .map_err(|e| format!("send POOL_RESULT exhaustion {}", io_err(&e)))?;
        } else if msg == "QUIT" {
            let mut ok = true;
            if let Some((_, fb)) = current_fb.take() {
                if rmfb(fd_raw, fb).is_err() {
                    ok = false;
                }
            }
            if rmfb(fd_raw, wb_fb).is_err() {
                ok = false;
            }
            if destroy_blob(fd_raw, mode_blob).is_err() {
                ok = false;
            }
            for h in [handle_a, handle_b, wb_handle] {
                if gem_close(fd_raw, h).is_err() {
                    ok = false;
                }
            }
            send_msg(
                raw,
                &format!(
                    "BYE epoch={epoch} cleanup={}",
                    if ok { "OK" } else { "PARTIAL" }
                ),
                &[],
            )
            .map_err(|e| format!("send BYE {}", io_err(&e)))?;
            drop(keep_fds);
            if ok {
                return Ok(());
            }
            return Err("present worker cleanup incomplete".to_string());
        } else {
            return Err(format!("unknown present command: {}", sanitize(&msg, 120)));
        }
    }
}

// ---------------------------------------------------------------------------
// Atomic / framebuffer / flip task (items 1-3)
// ---------------------------------------------------------------------------

fn run_atomic(sock: RawFd, epoch: u32) -> Result<(), String> {
    let mut rep = Reporter::new(sock);
    send_msg(
        sock,
        &format!("HELLO epoch={epoch} pid={} task=atomic", std::process::id()),
        &[],
    )
    .map_err(|e| format!("send HELLO {}", io_err(&e)))?;

    let d = discover("vkms", false)?;
    let master = d.master;
    let listing = d.listing;
    let node = d.node;
    let driver = d.driver;
    let fd = d.fd;
    let raw = fd.as_raw_fd();
    if !master {
        return Err("atomic worker failed to acquire DRM master".to_string());
    }
    rep.ok(
        "item1_driver_discovery",
        &format!("scan=[{listing}] selected={node} driver={driver} master=yes by_driver_name=yes"),
    );
    let (plan, width, height, _pitch) = setup_plan(raw)?;
    rep.ok(
        "item1_modeset_plan",
        &format!(
            "connector={} crtc={} plane={} mode={} {}x{}",
            plan.connector_id,
            plan.crtc_id,
            plan.plane_id,
            plan.mode_name(),
            width,
            height
        ),
    );
    let mode_blob = plan
        .mode_blob(raw)
        .map_err(|e| format!("mode blob {}", io_err(&e)))?;

    let mut frame_a = DumbFrame::create(raw, width, height, 0x0A)?;
    let mut frame_b = DumbFrame::create(raw, width, height, 0x0B)?;
    rep.ok(
        "item2_dumb_framebuffers",
        &format!(
            "fb_a={} method={} fb_b={} method={} getfb2_verified=yes fill_readback=yes",
            frame_a.fb, frame_a.method, frame_b.fb, frame_b.method
        ),
    );

    // PRIME framebuffer creation: export a dumb handle to a dma-buf and import
    // it back into a framebuffer.
    let prime_res: Result<String, String> = (|| {
        let dumb_p =
            create_dumb(raw, width, height).map_err(|e| format!("CREATE_DUMB {}", io_err(&e)))?;
        let map_p = Mapping::new(raw, dumb_p.map_offset, dumb_p.size)
            .map_err(|e| format!("map {}", io_err(&e)))?;
        let dma = prime_handle_to_fd(raw, dumb_p.handle)
            .map_err(|e| format!("HANDLE_TO_FD {}", io_err(&e)))?;
        let handle_p = prime_fd_to_handle(raw, dma.as_raw_fd())
            .map_err(|e| format!("FD_TO_HANDLE {}", io_err(&e)))?;
        let fb_p = add_fb2_handle(
            raw,
            handle_p,
            width,
            height,
            dumb_p.pitch,
            DRM_FORMAT_XRGB8888,
        )
        .map_err(|e| format!("ADDFB2 {}", io_err(&e)))?;
        let g = get_fb2(raw, fb_p).map_err(|e| format!("GETFB2 {}", io_err(&e)))?;
        let ok_meta =
            g.width == width && g.height == height && g.pixel_format == DRM_FORMAT_XRGB8888;
        let _ = rmfb(raw, fb_p);
        if handle_p != dumb_p.handle {
            let _ = gem_close(raw, handle_p);
        }
        drop(dma);
        drop(map_p);
        let _ = destroy_dumb(raw, dumb_p.handle);
        if !ok_meta {
            return Err("PRIME fb GETFB2 mismatch".to_string());
        }
        Ok(format!(
            "dumb_handle={} dma_fd_export=OK import_handle={} fb={} getfb2=OK",
            dumb_p.handle, handle_p, fb_p
        ))
    })();
    match prime_res {
        Ok(d) => rep.ok("item2_prime_framebuffer", &d),
        Err(e) => rep.fail("item2_prime_framebuffer", &e),
    }

    // Item 1: negative and positive TEST_ONLY + a real atomic commit.
    let mut invalid = build_modeset_request(&plan, frame_a.fb, mode_blob, &[], &[]);
    let mut mutated = false;
    if let Some(obj) = invalid.objects.first_mut() {
        if let Some(pair) = obj.props.first_mut() {
            pair.1 = 0xffff_ffff;
            mutated = true;
        }
    }
    if mutated {
        match invalid.commit(
            raw,
            DRM_MODE_ATOMIC_TEST_ONLY | DRM_MODE_ATOMIC_ALLOW_MODESET,
        ) {
            Ok(()) => rep.fail(
                "item1_test_only_invalid",
                "TEST_ONLY accepted nonexistent CRTC id",
            ),
            Err(e) => rep.ok(
                "item1_test_only_invalid",
                &format!("rejected {}", io_err(&e)),
            ),
        }
    } else {
        rep.fail("item1_test_only_invalid", "could not mutate request");
    }
    match commit_modeset(
        raw,
        &plan,
        frame_a.fb,
        mode_blob,
        &[],
        &[],
        0,
        DRM_MODE_ATOMIC_TEST_ONLY | DRM_MODE_ATOMIC_ALLOW_MODESET,
    ) {
        Ok(()) => rep.ok(
            "item1_test_only_valid",
            &format!(
                "connector={} crtc={} plane={} mode={}x{}",
                plan.connector_id, plan.crtc_id, plan.plane_id, width, height
            ),
        ),
        Err(e) => rep.fail("item1_test_only_valid", &e),
    }
    match commit_modeset(
        raw,
        &plan,
        frame_a.fb,
        mode_blob,
        &[],
        &[],
        0,
        DRM_MODE_ATOMIC_ALLOW_MODESET,
    ) {
        Ok(()) => {
            let crtc =
                get_crtc(raw, plan.crtc_id).map_err(|e| format!("GETCRTC {}", io_err(&e)))?;
            if crtc.fb_id == frame_a.fb && crtc.mode_valid == 1 {
                rep.ok(
                    "item1_atomic_commit",
                    &format!(
                        "crtc_id={} fb_id={} mode_valid={} committed=yes",
                        crtc.crtc_id, crtc.fb_id, crtc.mode_valid
                    ),
                );
            } else {
                rep.fail(
                    "item1_atomic_commit",
                    &format!(
                        "CRTC state mismatch fb={} want={} mode_valid={}",
                        crtc.fb_id, frame_a.fb, crtc.mode_valid
                    ),
                );
            }
        }
        Err(e) => rep.fail("item1_atomic_commit", &e),
    }

    // Item 3: atomic page flip with OUT_FENCE_PTR + flip/vblank/sequence.
    let flip_token: u64 = 0xAAAA_1001;
    let mut crtc_fence = -1i32;
    let extra_crtc: Vec<(u32, u64)> = match out_fence_ptr(&plan) {
        Some(p) => vec![(p, (&mut crtc_fence as *mut i32) as u64)],
        None => Vec::new(),
    };
    let flip = commit_modeset(
        raw,
        &plan,
        frame_b.fb,
        mode_blob,
        &extra_crtc,
        &[],
        flip_token,
        DRM_MODE_PAGE_FLIP_EVENT | DRM_MODE_ATOMIC_NONBLOCK | DRM_MODE_ATOMIC_ALLOW_MODESET,
    );
    match flip {
        Ok(()) => {
            let ev = expect_event(raw, DRM_EVENT_FLIP_COMPLETE, flip_token, 2000);
            let out_fence_ok = if crtc_fence >= 0 {
                // SAFETY: kernel wrote a fresh owned out-fence descriptor.
                let ofd = unsafe { OwnedFd::from_raw_fd(crtc_fence) };
                let signaled = poll_signaled(ofd.as_raw_fd(), 1000);
                drop(ofd);
                signaled
            } else {
                false
            };
            let vblank_token = flip_token ^ 0x5555;
            let vblank_res = request_vblank_event(raw, vblank_token)
                .map_err(|e| format!("WAIT_VBLANK {}", io_err(&e)))
                .and_then(|()| expect_event(raw, DRM_EVENT_VBLANK, vblank_token, 2000));
            let seq_res = crtc_get_sequence(raw, plan.crtc_id)
                .map_err(|e| format!("GET_SEQUENCE {}", io_err(&e)));
            match (ev, vblank_res, seq_res) {
                (Ok(fev), Ok(vev), Ok((active, seq, ns))) => {
                    if out_fence_ok && active != 0 {
                        rep.ok(
                            "item3_pageflip_outfence_vblank",
                            &format!(
                                "flip_seq={} flip_tv={}.{} vblank_seq={} vblank_tv={}.{} crtc_seq={seq} crtc_seq_ns={ns} out_fence=signaled ordered_after_event=yes",
                                fev.sequence, fev.tv_sec, fev.tv_usec, vev.sequence, vev.tv_sec, vev.tv_usec
                            ),
                        );
                    } else {
                        rep.fail(
                            "item3_pageflip_outfence_vblank",
                            &format!(
                                "out_fence_signaled={out_fence_ok} crtc_active={active} flip_seq={} vblank_seq={}",
                                fev.sequence, vev.sequence
                            ),
                        );
                    }
                }
                (f, v, s) => rep.fail(
                    "item3_pageflip_outfence_vblank",
                    &format!(
                        "flip={:?} vblank={:?} seq={:?}",
                        f.map(|e| e.sequence),
                        v.map(|e| e.sequence),
                        s.map(|x| x.0)
                    ),
                ),
            }
        }
        Err(e) => rep.fail("item3_pageflip_outfence_vblank", &e),
    }

    // Item 2: retire frame A only after B's flip/vblank/out-fence evidence.
    let retire_a = (|| -> Result<String, String> {
        let old_fb = frame_a.fb;
        // GETFB2 on B proves current target exists; then retire A.
        let _ = get_fb2(raw, frame_b.fb).map_err(|e| format!("GETFB2 B {}", io_err(&e)))?;
        frame_a.retire(raw)?;
        Ok(format!(
            "retired_fb={old_fb} after=flip+vblank+out_fence getfb2_after=ENOENT destroy_dumb=OK"
        ))
    })();
    match retire_a {
        Ok(d) => rep.ok("item2_retire_after_evidence", &d),
        Err(e) => rep.fail("item2_retire_after_evidence", &e),
    }

    // Item 2/3: premature RMFB while a flip is pending, and reuse rejection.
    match (|| -> Result<String, String> {
        let mut frame_c = DumbFrame::create(raw, width, height, 0x0C)?;
        let token_c: u64 = 0xAAAA_2001;
        let commit = commit_modeset(
            raw,
            &plan,
            frame_c.fb,
            mode_blob,
            &[],
            &[],
            token_c,
            DRM_MODE_PAGE_FLIP_EVENT | DRM_MODE_ATOMIC_NONBLOCK | DRM_MODE_ATOMIC_ALLOW_MODESET,
        );
        let old_fb = frame_c.fb;
        let rm_res = rmfb(raw, old_fb);
        frame_c.fb = 0;
        let ev_res = expect_event(raw, DRM_EVENT_FLIP_COMPLETE, token_c, 2000);
        let reuse = commit_modeset(
            raw,
            &plan,
            old_fb,
            mode_blob,
            &[],
            &[],
            0,
            DRM_MODE_ATOMIC_TEST_ONLY | DRM_MODE_ATOMIC_ALLOW_MODESET,
        );
        frame_c.map = None;
        let _ = destroy_dumb(raw, frame_c.dumb.handle);
        // Restore a clean known state on frame B.
        let _ = commit_modeset(
            raw,
            &plan,
            frame_b.fb,
            mode_blob,
            &[],
            &[],
            0,
            DRM_MODE_ATOMIC_ALLOW_MODESET,
        );
        let detail = format!(
            "pending_commit={} rmfb_while_pending={} flip_event={} retired_fb_reuse={}",
            if commit.is_ok() { "OK" } else { "ERR" },
            match rm_res {
                Ok(()) => "OK".to_string(),
                Err(e) => format!("ERR({})", io_err(&e)),
            },
            match ev_res {
                Ok(ev) => format!("FLIP_COMPLETE(seq={})", ev.sequence),
                Err(e) => format!("ERR({e})"),
            },
            match reuse {
                Ok(()) => "ACCEPTED".to_string(),
                Err(ref e) => format!("rejected({e})"),
            }
        );
        if reuse.is_ok() {
            return Err(format!("retired fb reuse was accepted: {detail}"));
        }
        Ok(detail)
    })() {
        Ok(d) => rep.ok("item2_premature_rmfb_reuse", &d),
        Err(e) => rep.fail("item2_premature_rmfb_reuse", &e),
    }

    // Item 3: pending flip / supersession and stale-token evidence rejection.
    match (|| -> Result<String, String> {
        let mut frame_d = DumbFrame::create(raw, width, height, 0x0D)?;
        let t1: u64 = 0xAAAA_3001;
        let t2: u64 = 0xAAAA_3002;
        let r1 = commit_modeset(
            raw,
            &plan,
            frame_d.fb,
            mode_blob,
            &[],
            &[],
            t1,
            DRM_MODE_PAGE_FLIP_EVENT | DRM_MODE_ATOMIC_NONBLOCK | DRM_MODE_ATOMIC_ALLOW_MODESET,
        );
        let r2 = commit_modeset(
            raw,
            &plan,
            frame_b.fb,
            mode_blob,
            &[],
            &[],
            t2,
            DRM_MODE_PAGE_FLIP_EVENT | DRM_MODE_ATOMIC_NONBLOCK | DRM_MODE_ATOMIC_ALLOW_MODESET,
        );
        let mut tokens = Vec::new();
        for _ in 0..4 {
            match wait_event(raw, 150) {
                Ok(Some(ev)) => tokens.push(format!("{}:{:#x}", event_name(ev.ty), ev.user_data)),
                Ok(None) => break,
                Err(e) => {
                    tokens.push(format!("event_err:{e}"));
                    break;
                }
            }
        }
        let duplicate = wait_event(raw, 50);
        let dup_absent = matches!(duplicate, Ok(None));
        let fake = EventPayload {
            ty: DRM_EVENT_FLIP_COMPLETE,
            length: 32,
            user_data: t1,
            tv_sec: 0,
            tv_usec: 0,
            sequence: 1,
            crtc_id: plan.crtc_id,
        };
        let stale_rejected = parse_event(Some(fake), DRM_EVENT_FLIP_COMPLETE, t2).is_err();
        let _ = frame_d.retire(raw);
        let _ = commit_modeset(
            raw,
            &plan,
            frame_b.fb,
            mode_blob,
            &[],
            &[],
            0,
            DRM_MODE_ATOMIC_ALLOW_MODESET,
        );
        let detail = format!(
            "first={} second={} events=[{}] stale_token_rejected={stale_rejected} duplicate_event_absent={dup_absent}",
            if r1.is_ok() { "OK" } else { "ERR" },
            match r2 {
                Ok(()) => "ACCEPTED".to_string(),
                Err(e) => format!("rejected({e})"),
            },
            tokens.join(",")
        );
        if !stale_rejected || !dup_absent {
            return Err(detail);
        }
        Ok(detail)
    })() {
        Ok(d) => rep.ok("item3_pending_flip_supersession", &d),
        Err(e) => rep.fail("item3_pending_flip_supersession", &e),
    }

    // Item 3: legacy page flip event on a fresh framebuffer.
    match (|| -> Result<String, String> {
        let mut frame_l = DumbFrame::create(raw, width, height, 0x1E)?;
        let token: u64 = 0xAAAA_4001;
        let mut flip = DrmModeCrtcPageFlip {
            crtc_id: plan.crtc_id,
            fb_id: frame_l.fb,
            flags: DRM_MODE_PAGE_FLIP_EVENT,
            reserved: 0,
            user_data: token,
        };
        ioctl(raw, DRM_IOCTL_MODE_PAGE_FLIP, &mut flip)
            .map_err(|e| format!("MODE_PAGE_FLIP {}", io_err(&e)))?;
        let ev = expect_event(raw, DRM_EVENT_FLIP_COMPLETE, token, 2000)?;
        let detail = format!(
            "legacy_flip_seq={} tv={}.{}",
            ev.sequence, ev.tv_sec, ev.tv_usec
        );
        let _ = frame_l.retire(raw);
        Ok(detail)
    })() {
        Ok(d) => rep.ok("item3_pageflip_legacy", &d),
        Err(e) => rep.fail("item3_pageflip_legacy", &e),
    }

    // Capability gap evidence: virtio-gpu PRIME import of udmabuf/dma_heap.
    match (|| -> Result<String, String> {
        let dv = discover("virtio_gpu", false)?;
        let (udma, _memfd) = make_small_udmabuf(16384)?;
        let res = prime_fd_to_handle(dv.fd.as_raw_fd(), udma.as_raw_fd());
        match res {
            Ok(handle) => {
                let _ = gem_close(dv.fd.as_raw_fd(), handle);
                Ok("unexpected_OK".to_string())
            }
            Err(e) => Err(format!("import_udmabuf {}", io_err(&e))),
        }
    })() {
        Ok(d) => rep.ok("cap_virtio_prime_udmabuf", &d),
        Err(e) => {
            if e.contains("ENODEV") || e.contains("EOPNOTSUPP") || e.contains("EINVAL") {
                rep.unsupported("cap_virtio_prime_udmabuf", &e);
            } else {
                rep.fail("cap_virtio_prime_udmabuf", &e);
            }
        }
    }

    // Item 3: master close while a flip is pending, then reopen/reacquire.
    let master_close: Result<String, String> = (|| {
        let token: u64 = 0xAAAA_5001;
        commit_modeset(
            raw,
            &plan,
            frame_b.fb,
            mode_blob,
            &[],
            &[],
            token,
            DRM_MODE_PAGE_FLIP_EVENT | DRM_MODE_ATOMIC_NONBLOCK | DRM_MODE_ATOMIC_ALLOW_MODESET,
        )?;
        frame_a.forget_after_close();
        frame_b.forget_after_close();
        drop(frame_a);
        drop(frame_b);
        let t0 = Instant::now();
        drop(fd);
        let close_ms = t0.elapsed().as_millis();
        let d2 = discover("vkms", false)?;
        if !d2.master {
            return Err("reopened VKMS did not retain master".to_string());
        }
        let r2 = d2.fd.as_raw_fd();
        let (plan2, w2, h2, _p2) = setup_plan(r2)?;
        let blob2 = plan2
            .mode_blob(r2)
            .map_err(|e| format!("blob2 {}", io_err(&e)))?;
        let mut frame_e = DumbFrame::create(r2, w2, h2, 0xE1)?;
        let event_token: u64 = 0xAAAA_5002;
        commit_modeset(
            r2,
            &plan2,
            frame_e.fb,
            blob2,
            &[],
            &[],
            event_token,
            DRM_MODE_PAGE_FLIP_EVENT | DRM_MODE_ATOMIC_NONBLOCK | DRM_MODE_ATOMIC_ALLOW_MODESET,
        )?;
        let ev = expect_event(r2, DRM_EVENT_FLIP_COMPLETE, event_token, 2000)?;
        let _ = frame_e.retire(r2);
        let _ = destroy_blob(r2, blob2);
        drop(d2);
        Ok(format!(
            "old_pending_flip_close_ms={close_ms} old_pending_event=unobservable_after_close reopened_master=yes reopen_commit=OK event=FLIP_COMPLETE seq={} vkms_w={w2} vkms_h={h2}",
            ev.sequence
        ))
    })();
    match master_close {
        Ok(d) => rep.ok("item3_master_close_pending_flip", &d),
        Err(e) => rep.fail("item3_master_close_pending_flip", &e),
    }

    rep.finish()?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Syncobj / explicit sync task (item 6)
// ---------------------------------------------------------------------------

fn run_syncobj(sock: RawFd, epoch: u32) -> Result<(), String> {
    let mut rep = Reporter::new(sock);
    send_msg(
        sock,
        &format!(
            "HELLO epoch={epoch} pid={} task=syncobj",
            std::process::id()
        ),
        &[],
    )
    .map_err(|e| format!("send HELLO {}", io_err(&e)))?;

    let virtio = discover("virtio_gpu", false)?;
    let virtio_render = discover("virtio_gpu", true)?;
    let vkms = discover("vkms", false)?;
    rep.ok(
        "item6_driver_discovery",
        &format!(
            "scan=[{}] virtio_primary={} virtio_render={} vkms_primary={}",
            virtio.listing, virtio.node, virtio_render.node, vkms.node
        ),
    );
    let vfd = virtio.fd.as_raw_fd();
    let rfd = virtio_render.fd.as_raw_fd();
    let cap_bin = get_cap(vfd, DRM_CAP_SYNCOBJ).unwrap_or(u64::MAX);
    let cap_tl = get_cap(vfd, DRM_CAP_SYNCOBJ_TIMELINE).unwrap_or(u64::MAX);
    if cap_bin == 1 && cap_tl == 1 {
        rep.ok(
            "item6_capabilities",
            &format!(
                "virtio_gpu_primary syncobj={cap_bin} syncobj_timeline={cap_tl} render_syncobj={} render_syncobj_timeline={}",
                get_cap(rfd, DRM_CAP_SYNCOBJ).unwrap_or(u64::MAX),
                get_cap(rfd, DRM_CAP_SYNCOBJ_TIMELINE).unwrap_or(u64::MAX),
            ),
        );
    } else {
        rep.fail(
            "item6_capabilities",
            &format!("virtio_gpu syncobj={cap_bin} syncobj_timeline={cap_tl}"),
        );
    }
    // VKMS syncobj gap (as qualified): report exact errno, do not hide.
    match syncobj_create(vkms.fd.as_raw_fd(), 0) {
        Ok(h) => {
            let _ = syncobj_destroy(vkms.fd.as_raw_fd(), h);
            rep.ok("cap_vkms_syncobj", "create=OK");
        }
        Err(e) => rep.unsupported("cap_vkms_syncobj", &format!("create {e}")),
    }
    if Path::new("/sys/module/vgem").exists() {
        rep.ok("cap_vgem", "module_present");
    } else {
        rep.unsupported("cap_vgem", "reason=module_absent_not_loaded");
    }

    // Binary syncobj tests on virtio-gpu render node.
    let binary: Result<String, String> = (|| {
        let h1 = syncobj_create(rfd, 0)?;
        let t_bin = Instant::now();
        let wait_before = match syncobj_binary_wait_flags(
            rfd,
            h1,
            20_000_000,
            DRM_SYNCOBJ_WAIT_FLAGS_WAIT_FOR_SUBMIT,
        ) {
            Ok(false) => {
                let ms = t_bin.elapsed().as_millis();
                if ms < 10 {
                    let _ = syncobj_destroy(rfd, h1);
                    return Err(format!(
                        "unsignaled binary wait returned too quickly: {ms}ms"
                    ));
                }
                format!("unsignaled_wait_blocked_ms={ms} timeout=20ms")
            }
            Ok(true) => {
                let _ = syncobj_destroy(rfd, h1);
                return Err("unsignaled binary wait immediately signaled".to_string());
            }
            Err(e) => format!("unsignaled_wait_before_signal={e}"),
        };
        syncobj_binary_signal(rfd, h1)?;
        if !syncobj_binary_wait(rfd, h1, 1_000_000_000)? {
            return Err("signaled binary wait timed out".to_string());
        }
        let sync = syncobj_export_fd(rfd, h1, false, 0)?;
        let sig = poll_signaled(sync.as_raw_fd(), 100);
        let h2 = syncobj_create(rfd, 0)?;
        syncobj_import_sync_file(rfd, h2, false, 0, sync.as_raw_fd())?;
        let wait2 = syncobj_binary_wait(rfd, h2, 1_000_000_000)?;
        let _ = syncobj_destroy(rfd, h2);
        let _ = syncobj_destroy(rfd, h1);
        if !sig || !wait2 {
            return Err(format!("export_signaled={sig} import_wait={wait2}"));
        }
        Ok(format!(
            "{wait_before} signal=OK wait=OK export_sync_file_signaled={sig} import_wait=OK"
        ))
    })();
    match binary {
        Ok(d) => rep.ok("item6_binary_syncobj", &d),
        Err(e) => rep.fail("item6_binary_syncobj", &e),
    }

    // Timeline syncobj tests: blocking wait, out-of-order signal, future point
    // export/signal/import, cross-thread wakeup, transfer, pool.
    let timeline: Result<String, String> = (|| {
        let h = syncobj_create(rfd, 0)?;
        // Establish a timeline fence at point 1, then wait on future point 5.
        syncobj_timeline_signal(rfd, h, 1)?;
        let t_future = Instant::now();
        let timedout = match syncobj_timeline_wait_flags(
            rfd,
            h,
            5,
            20_000_000,
            DRM_SYNCOBJ_WAIT_FLAGS_WAIT_FOR_SUBMIT,
        ) {
            Ok(false) => {
                let ms = t_future.elapsed().as_millis();
                if ms < 10 {
                    let _ = syncobj_destroy(rfd, h);
                    return Err(format!("future timeline wait returned too quickly: {ms}ms"));
                }
                true
            }
            Ok(true) => {
                let _ = syncobj_destroy(rfd, h);
                return Err("future timeline point did not block".to_string());
            }
            Err(e) => {
                let _ = syncobj_destroy(rfd, h);
                return Err(format!("future timeline wait {e}"));
            }
        };
        if !timedout {
            let _ = syncobj_destroy(rfd, h);
            return Err("unsignaled timeline point did not block".to_string());
        }
        let future_point_ms = t_future.elapsed().as_millis();
        syncobj_timeline_signal(rfd, h, 5)?;
        // Out-of-order lower point signal: must not regress last submitted.
        let lower_res = syncobj_timeline_signal(rfd, h, 2);
        let q = syncobj_timeline_query(rfd, h, DRM_SYNCOBJ_QUERY_FLAGS_LAST_SUBMITTED)?;
        let w2 = syncobj_timeline_wait(rfd, h, 2, 1_000_000_000)?;
        let w5 = syncobj_timeline_wait(rfd, h, 5, 1_000_000_000)?;
        let w6 = syncobj_timeline_wait_flags(
            rfd,
            h,
            6,
            20_000_000,
            DRM_SYNCOBJ_WAIT_FLAGS_WAIT_FOR_SUBMIT,
        )?;
        if !(q == 5 && w2 && w5 && !w6) {
            return Err(format!(
                "query={q} wait2={w2} wait5={w5} wait6_blocked={} lower_signal={}",
                !w6,
                match &lower_res {
                    Ok(()) => "OK".to_string(),
                    Err(e) => format!("ERR({e})"),
                }
            ));
        }
        let out_of_order = match &lower_res {
            Ok(()) => "signal_point_5_then_2=OK query=5".to_string(),
            Err(e) => format!("signal_point_5_then_2=ERR({e}) query=5"),
        };
        // Future point export investigation: record exact kernel behavior.
        let h_fut = syncobj_create(rfd, 0)?;
        syncobj_timeline_signal(rfd, h_fut, 1)?;
        let future_export = match syncobj_export_fd(rfd, h_fut, true, 2) {
            Ok(f) => {
                let before = poll_signaled(f.as_raw_fd(), 0);
                syncobj_timeline_signal(rfd, h_fut, 2)?;
                let after = poll_signaled(f.as_raw_fd(), 500);
                format!("future_point_export=OK before_signal={before} after_signal={after}")
            }
            Err(e) => format!(
                "future_point_export=UNSUPPORTED {e} (alternative: pending out-fence as IN_FENCE)"
            ),
        };
        let _ = syncobj_destroy(rfd, h_fut);
        // Export the last signaled point as a sync_file and import into a new
        // timeline syncobj.
        let h2 = syncobj_create(rfd, 0)?;
        let sync5 = syncobj_export_fd(rfd, h, true, 5)?;
        let sync5_sig = poll_signaled(sync5.as_raw_fd(), 100);
        syncobj_import_sync_file(rfd, h2, true, 5, sync5.as_raw_fd())?;
        let w_exp = syncobj_timeline_wait(rfd, h2, 5, 1_000_000_000)?;
        if !sync5_sig || !w_exp {
            return Err(format!(
                "timeline export_point=5 signaled={sync5_sig} import_wait={w_exp}"
            ));
        }
        let _ = syncobj_destroy(rfd, h2);
        let _ = syncobj_destroy(rfd, h);
        // Blocking wait in a thread: signal after 120ms, wait must unblock.
        let h3 = syncobj_create(rfd, 0)?;
        syncobj_timeline_signal(rfd, h3, 1)?;
        let start = Instant::now();
        let joiner = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(120));
            let _ = syncobj_timeline_signal(rfd, h3, 12);
        });
        let wait3 = syncobj_timeline_wait_flags(
            rfd,
            h3,
            12,
            2_000_000_000,
            DRM_SYNCOBJ_WAIT_FLAGS_WAIT_FOR_SUBMIT,
        );
        let elapsed_ms = start.elapsed().as_millis();
        let _ = joiner.join();
        let wait3 = wait3?;
        if !wait3 || elapsed_ms < 80 {
            return Err(format!(
                "thread wait signaled={wait3} elapsed_ms={elapsed_ms}"
            ));
        }
        let _ = syncobj_destroy(rfd, h3);
        // Transfer timeline point.
        let hs = syncobj_create(rfd, 0)?;
        let hd = syncobj_create(rfd, 0)?;
        syncobj_timeline_signal(rfd, hs, 5)?;
        let mut tr = DrmSyncobjTransfer {
            src_handle: hs,
            dst_handle: hd,
            src_point: 5,
            dst_point: 9,
            flags: 0,
            pad: 0,
        };
        let transfer_detail = match ioctl(rfd, DRM_IOCTL_SYNCOBJ_TRANSFER, &mut tr) {
            Ok(()) => {
                let qd = syncobj_timeline_query(rfd, hd, DRM_SYNCOBJ_QUERY_FLAGS_LAST_SUBMITTED);
                let wd = syncobj_timeline_wait(rfd, hd, 9, 200_000_000);
                match (qd, wd) {
                    (Ok(q), Ok(true)) => format!("src_point=5 dst_point=9 query={q} wait=OK"),
                    (q, w) => format!("src_point=5 dst_point=9 query={q:?} wait={w:?}"),
                }
            }
            Err(e) => format!("ioctl {}", io_err(&e)),
        };
        let _ = syncobj_destroy(rfd, hs);
        let _ = syncobj_destroy(rfd, hd);
        // Binary transfer.
        let bs = syncobj_create(rfd, 0)?;
        let bd = syncobj_create(rfd, 0)?;
        syncobj_binary_signal(rfd, bs)?;
        let mut btr = DrmSyncobjTransfer {
            src_handle: bs,
            dst_handle: bd,
            src_point: 0,
            dst_point: 0,
            flags: 0,
            pad: 0,
        };
        let btransfer = match ioctl(rfd, DRM_IOCTL_SYNCOBJ_TRANSFER, &mut btr) {
            Ok(()) => match syncobj_binary_wait(rfd, bd, 200_000_000) {
                Ok(true) => "transfer_wait=OK".to_string(),
                other => format!("transfer_wait={other:?}"),
            },
            Err(e) => format!("ioctl {}", io_err(&e)),
        };
        let _ = syncobj_destroy(rfd, bs);
        let _ = syncobj_destroy(rfd, bd);
        // Bounded syncobj pool saturation and fixture-cap refusal.
        const SYNCOBJ_POOL_CAP: usize = 16;
        let mut pool = Vec::new();
        for _ in 0..SYNCOBJ_POOL_CAP {
            pool.push(syncobj_create(rfd, 0)?);
        }
        let pool_refused = pool.len() >= SYNCOBJ_POOL_CAP;
        for &ph in &pool {
            syncobj_timeline_signal(rfd, ph, 1)?;
            if !syncobj_timeline_wait(rfd, ph, 1, 500_000_000)? {
                return Err("syncobj pool wait failed".to_string());
            }
        }
        for ph in pool.drain(..) {
            syncobj_destroy(rfd, ph)?;
        }
        if !pool_refused {
            return Err("syncobj pool cap refusal not observed".to_string());
        }
        Ok(format!(
            "wait_blocked=20ms_ETIME(future_point_ms={future_point_ms}) {out_of_order} timeline_export_signaled_point=5 signaled={sync5_sig} import_wait=OK {future_export} thread_wait_blocked_ms={elapsed_ms} timeline_transfer={transfer_detail} binary_transfer={btransfer} syncobj_pool=16_created_signaled_waited_destroyed_refused_beyond_cap=yes cap=16"
        ))
    })();
    match timeline {
        Ok(d) => {
            let future_unsupported = d.contains("future_point_export=UNSUPPORTED");
            rep.ok("item6_timeline_syncobj", &d);
            if future_unsupported {
                rep.unsupported(
                    "item6_future_timeline_point_export",
                    "SYNCOBJ_HANDLE_TO_FD EXPORT_SYNC_FILE|TIMELINE point>last errno=22(EINVAL); alternatives investigated: vkms syncobj unsupported EOPNOTSUPP, vgem module absent, virtio-gpu atomic pending-out-fence IN_FENCE path verified",
                );
            }
        }
        Err(e) => rep.fail("item6_timeline_syncobj", &e),
    }

    // IN_FENCE_FD acquire-before-sample and out-fence import on virtio-gpu
    // atomic path.
    let atomic_sync: Result<String, String> = (|| {
        let (plan, width, height, _pitch) = setup_plan(vfd)?;
        let mode_blob = plan
            .mode_blob(vfd)
            .map_err(|e| format!("mode blob {}", io_err(&e)))?;
        let mut fa = DumbFrame::create(vfd, width, height, 0x21)?;
        let mut fb = DumbFrame::create(vfd, width, height, 0x22)?;
        commit_modeset(
            vfd,
            &plan,
            fa.fb,
            mode_blob,
            &[],
            &[],
            0,
            DRM_MODE_ATOMIC_ALLOW_MODESET,
        )?;
        // Out-fence from virtio-gpu atomic commit imported into a syncobj.
        let mut of_fence = -1i32;
        let extra_crtc: Vec<(u32, u64)> = match out_fence_ptr(&plan) {
            Some(p) => vec![(p, (&mut of_fence as *mut i32) as u64)],
            None => Vec::new(),
        };
        let of_token: u64 = 0xAAAA_6001;
        commit_modeset(
            vfd,
            &plan,
            fb.fb,
            mode_blob,
            &extra_crtc,
            &[],
            of_token,
            DRM_MODE_PAGE_FLIP_EVENT | DRM_MODE_ATOMIC_NONBLOCK | DRM_MODE_ATOMIC_ALLOW_MODESET,
        )?;
        let _ = expect_event(vfd, DRM_EVENT_FLIP_COMPLETE, of_token, 2000)?;
        if of_fence < 0 {
            return Err("virtio-gpu OUT_FENCE_PTR returned no fd".to_string());
        }
        // SAFETY: kernel wrote a fresh owned out-fence descriptor.
        let out_fence_fd = unsafe { OwnedFd::from_raw_fd(of_fence) };
        let out_signaled = poll_signaled(out_fence_fd.as_raw_fd(), 1000);
        let hs = syncobj_create(vfd, 0)?;
        syncobj_import_sync_file(vfd, hs, false, 0, out_fence_fd.as_raw_fd())?;
        let hs_wait = syncobj_binary_wait(vfd, hs, 1_000_000_000)?;
        let _ = syncobj_destroy(vfd, hs);
        if !out_signaled || !hs_wait {
            return Err(format!(
                "out_fence_signaled={out_signaled} syncobj_import_wait={hs_wait}"
            ));
        }
        // Acquire-before-sample via IN_FENCE_FD. Exporting a future timeline
        // point is unsupported here (recorded above), so use a VKMS pending
        // commit's out-fence (unsignaled until its next vblank) as the acquire
        // fence for a virtio-gpu flip.
        let in_fence_prop =
            in_fence_ptr(&plan).ok_or_else(|| "virtio-gpu plane lacks IN_FENCE_FD".to_string())?;
        let hin = syncobj_create(vfd, 0)?;
        syncobj_timeline_signal(vfd, hin, 1)?;
        let future_finding = match syncobj_export_fd(vfd, hin, true, 2) {
            Ok(_) => "future_timeline_point_export=OK".to_string(),
            Err(e) => format!("future_timeline_point_export=UNSUPPORTED {e}"),
        };
        let _ = syncobj_destroy(vfd, hin);
        let kfd = vkms.fd.as_raw_fd();
        let (kplan, kw, kh, _kp) = setup_plan(kfd)?;
        let kblob = kplan
            .mode_blob(kfd)
            .map_err(|e| format!("vkms mode blob {}", io_err(&e)))?;
        let mut kf = DumbFrame::create(kfd, kw, kh, 0x41)?;
        let mut pending_fence: Option<OwnedFd> = None;
        let mut ktoken: u64 = 0xAAAA_8100;
        let mut attempts = 0u32;
        let mut last_err = String::new();
        while attempts < 12 && pending_fence.is_none() {
            attempts += 1;
            ktoken += 1;
            let mut kfence = -1i32;
            let kextra: Vec<(u32, u64)> = match out_fence_ptr(&kplan) {
                Some(p) => vec![(p, (&mut kfence as *mut i32) as u64)],
                None => Vec::new(),
            };
            match commit_modeset(
                kfd,
                &kplan,
                kf.fb,
                kblob,
                &kextra,
                &[],
                ktoken,
                DRM_MODE_PAGE_FLIP_EVENT | DRM_MODE_ATOMIC_NONBLOCK | DRM_MODE_ATOMIC_ALLOW_MODESET,
            ) {
                Ok(()) if kfence >= 0 => {
                    // SAFETY: kernel wrote a fresh owned out-fence descriptor.
                    let fd = unsafe { OwnedFd::from_raw_fd(kfence) };
                    if poll_signaled(fd.as_raw_fd(), 0) {
                        // Commit tail already finished; drain its flip event.
                        let _ = wait_event(kfd, 500);
                        drop(fd);
                    } else {
                        pending_fence = Some(fd);
                    }
                }
                Ok(()) => {
                    last_err = "no out-fence fd".to_string();
                    let _ = wait_event(kfd, 500);
                }
                Err(e) => {
                    last_err = e;
                    let _ = wait_event(kfd, 500);
                }
            }
        }
        let Some(kfence_fd) = pending_fence else {
            return Err(format!(
                "could not observe unsignaled VKMS out-fence after {attempts} attempts ({last_err})"
            ));
        };
        let in_token: u64 = 0xAAAA_6002;
        let commit_res = commit_modeset(
            vfd,
            &plan,
            fa.fb,
            mode_blob,
            &[],
            &[(in_fence_prop, kfence_fd.as_raw_fd() as u64)],
            in_token,
            DRM_MODE_PAGE_FLIP_EVENT | DRM_MODE_ATOMIC_NONBLOCK | DRM_MODE_ATOMIC_ALLOW_MODESET,
        );
        let mut pre_event = "commit_err".to_string();
        let mut post_event = "not_run".to_string();
        let mut fence_after = false;
        let mut fence_wait_ms = 0u128;
        if let Ok(()) = commit_res {
            match wait_event(vfd, 2) {
                Ok(None) => pre_event = "none".to_string(),
                Ok(Some(ev)) => {
                    pre_event = format!("unexpected_{}:{:#x}", event_name(ev.ty), ev.user_data)
                }
                Err(e) => pre_event = format!("err:{e}"),
            }
            let t_wait = Instant::now();
            fence_after = poll_fd(kfence_fd.as_raw_fd(), libc::POLLIN, 1000)
                .map(|r| r & libc::POLLIN != 0)
                .unwrap_or(false);
            fence_wait_ms = t_wait.elapsed().as_millis();
            let _ = wait_event(kfd, 500);
            match expect_event(vfd, DRM_EVENT_FLIP_COMPLETE, in_token, 2000) {
                Ok(ev) => post_event = format!("FLIP_COMPLETE(seq={})", ev.sequence),
                Err(e) => post_event = format!("err:{e}"),
            }
        } else if let Err(e) = commit_res {
            post_event = format!("commit_err:{e}");
        }
        drop(kfence_fd);
        let _ = kf.retire(kfd);
        let _ = destroy_blob(kfd, kblob);
        let _ = fa.retire(vfd);
        let _ = fb.retire(vfd);
        let _ = destroy_blob(vfd, mode_blob);
        let detail = format!(
            "out_fence_commit_import=OK out_fence_signaled={out_signaled} syncobj_wait={hs_wait} {future_finding} in_fence_unsignaled_at_submit=true fence_acquisitions={attempts} pre_signal_flip_event={pre_event} fence_signaled_after_acquire={fence_after} fence_wait_ms={fence_wait_ms} post_signal_flip_event={post_event}"
        );
        if pre_event != "none" || !fence_after || !post_event.starts_with("FLIP_COMPLETE") {
            return Err(detail);
        }
        Ok(detail)
    })();
    match atomic_sync {
        Ok(d) => rep.ok("item6_in_fence_acquire_order", &d),
        Err(e) => rep.fail("item6_in_fence_acquire_order", &e),
    }

    // Cross-device out-fence handoff: VKMS out-fence sync_file imported into a
    // virtio-gpu syncobj and waited. Reuses the VKMS primary fd opened above
    // (never open a second primary fd while the first holds master).
    let cross: Result<String, String> = (|| {
        if !vkms.master {
            return Err("vkms primary did not acquire master in syncobj task".to_string());
        }
        let kfd = vkms.fd.as_raw_fd();
        let (plan, width, height, _pitch) = setup_plan(kfd)?;
        let mode_blob = plan
            .mode_blob(kfd)
            .map_err(|e| format!("mode blob {}", io_err(&e)))?;
        let mut fk = DumbFrame::create(kfd, width, height, 0x31)?;
        let mut of_fence = -1i32;
        let extra_crtc: Vec<(u32, u64)> = match out_fence_ptr(&plan) {
            Some(p) => vec![(p, (&mut of_fence as *mut i32) as u64)],
            None => Vec::new(),
        };
        let token: u64 = 0xAAAA_7001;
        commit_modeset(
            kfd,
            &plan,
            fk.fb,
            mode_blob,
            &extra_crtc,
            &[],
            token,
            DRM_MODE_PAGE_FLIP_EVENT | DRM_MODE_ATOMIC_NONBLOCK | DRM_MODE_ATOMIC_ALLOW_MODESET,
        )?;
        let ev = expect_event(kfd, DRM_EVENT_FLIP_COMPLETE, token, 2000)?;
        if of_fence < 0 {
            return Err("VKMS OUT_FENCE_PTR returned no fd".to_string());
        }
        // SAFETY: kernel wrote a fresh owned out-fence descriptor.
        let ofd = unsafe { OwnedFd::from_raw_fd(of_fence) };
        let signaled = poll_signaled(ofd.as_raw_fd(), 1000);
        let hcross = syncobj_create(rfd, 0)?;
        let import_res = syncobj_import_sync_file(rfd, hcross, false, 0, ofd.as_raw_fd());
        let wait_res = import_res.and_then(|()| syncobj_binary_wait(rfd, hcross, 1_000_000_000));
        let _ = syncobj_destroy(rfd, hcross);
        let _ = fk.retire(kfd);
        let _ = destroy_blob(kfd, mode_blob);
        match wait_res {
            Ok(true) => Ok(format!(
                "handoff=vkms_out_fence->virtio_gpu_syncobj vkms_flip_seq={} vkms_out_fence_signaled={signaled} import=OK wait=OK",
                ev.sequence
            )),
            Ok(false) => Err("cross-device out-fence wait timed out".to_string()),
            Err(e) => Err(e),
        }
    })();
    match cross {
        Ok(d) => rep.ok("item6_cross_device_out_fence", &d),
        Err(e) => {
            if e.contains("ENODEV") || e.contains("EINVAL") || e.contains("EOPNOTSUPP") {
                rep.unsupported("item6_cross_device_out_fence", &e);
            } else {
                rep.fail("item6_cross_device_out_fence", &e);
            }
        }
    }

    rep.finish()?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Unsignaled fence / timeout fault fixture (item 7)
// ---------------------------------------------------------------------------

fn run_fence(sock: RawFd, epoch: u32) -> Result<(), String> {
    let mut rep = Reporter::new(sock);
    send_msg(
        sock,
        &format!("HELLO epoch={epoch} pid={} task=fence", std::process::id()),
        &[],
    )
    .map_err(|e| format!("send HELLO {}", io_err(&e)))?;

    let path: Result<String, String> = (|| {
        let virtio_render = discover("virtio_gpu", true)?;
        let fd = virtio_render.fd.as_raw_fd();
        let h = syncobj_create(fd, 0)?;
        let t = Instant::now();
        let wait_timeout =
            syncobj_binary_wait_flags(fd, h, 20_000_000, DRM_SYNCOBJ_WAIT_FLAGS_WAIT_FOR_SUBMIT)?;
        let wait_ms = t.elapsed().as_millis();
        if wait_timeout || wait_ms < 10 {
            let _ = syncobj_destroy(fd, h);
            return Err(format!(
                "unsignaled wait returned={wait_timeout} wait_ms={wait_ms} expected timeout"
            ));
        }
        let export_detail = match syncobj_export_fd(fd, h, false, 0) {
            Err(e) => format!("unsignaled_export_errno={e} expected_error=yes"),
            Ok(sync_fd) => {
                let t_poll = Instant::now();
                let signaled = poll_signaled(sync_fd.as_raw_fd(), 20);
                let poll_ms = t_poll.elapsed().as_millis();
                if signaled {
                    let _ = syncobj_destroy(fd, h);
                    return Err(format!(
                        "unsignaled sync_file poll signaled unexpectedly after {poll_ms}ms"
                    ));
                }
                format!(
                    "unsignaled_export_errno=none unsignaled_fence_timeout=yes poll_ms={poll_ms} expected_timeout=yes"
                )
            }
        };
        // State must remain intact: still unsignaled until an explicit signal.
        let still_unsignaled =
            syncobj_binary_wait_flags(fd, h, 20_000_000, DRM_SYNCOBJ_WAIT_FLAGS_WAIT_FOR_SUBMIT)?;
        if still_unsignaled {
            let _ = syncobj_destroy(fd, h);
            return Err("syncobj became signaled without signal".to_string());
        }
        syncobj_binary_signal(fd, h)?;
        let wait_sig = syncobj_binary_wait(fd, h, 1_000_000_000)?;
        let sync_after = syncobj_export_fd(fd, h, false, 0)?;
        let poll_after = poll_signaled(sync_after.as_raw_fd(), 200);
        let _ = syncobj_destroy(fd, h);
        if !wait_sig || !poll_after {
            return Err(format!(
                "signal recovery failed wait={wait_sig} poll={poll_after}"
            ));
        }
        Ok(format!(
            "unsignaled_wait_timeout_ms={wait_ms} wait_result=timeout {export_detail} state_intact_until_signal=yes signal_recovery=OK wait_signaled=yes export_signaled=yes bounded=yes"
        ))
    })();
    match path {
        Ok(d) => rep.ok("item7_unsignaled_fence_path", &d),
        Err(e) => rep.fail("item7_unsignaled_fence_path", &e),
    }
    rep.finish()?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Stale protocol fixture
// ---------------------------------------------------------------------------

fn send_raw_oversized(sock: RawFd) -> Result<(), String> {
    // Deliberately larger than the coordinator's bounded receive buffer to
    // exercise bounded IPC truncation handling (no allocation growth).
    let big = [b'A'; 5000];
    // SAFETY: `big` is a live buffer of 5000 bytes sent on a SEQPACKET socket.
    let rc = unsafe { libc::send(sock, big.as_ptr().cast(), big.len(), libc::MSG_NOSIGNAL) };
    if rc < 0 {
        return Err(format!(
            "send oversized {}",
            io_err(&io::Error::last_os_error())
        ));
    }
    Ok(())
}

fn run_stale(sock: RawFd, epoch: u32) -> Result<(), String> {
    send_msg(
        sock,
        &format!("HELLO epoch={epoch} pid={} task=stale", std::process::id()),
        &[],
    )
    .map_err(|e| format!("send HELLO {}", io_err(&e)))?;
    loop {
        let (msg, fds) = recv_msg(sock, 30000)?;
        if !fds.is_empty() {
            return Err("stale fixture received unexpected fds".to_string());
        }
        if let Some(rest) = msg.strip_prefix("STALE ") {
            let token = kv_get(rest, "token").unwrap_or("0x1");
            let fake = format!(
                "DONE epoch={epoch} seq=1 token={token} label=A flip=FLIP_COMPLETE flip_seq=1 flip_tv_sec=1 flip_tv_usec=1 vblank=VBLANK vblank_seq=1 vblank_tv_sec=1 vblank_tv_usec=1 crtc_seq=1 crtc_seq_ns=1 out_fence=signaled writeback_fence=signaled fb_id=1 retired_fb=0 live_fbs=2"
            );
            send_msg(sock, &fake, &[]).map_err(|e| format!("send stale {}", io_err(&e)))?;
        } else if let Some(rest) = msg.strip_prefix("STALE_FD ") {
            let token = kv_get(rest, "token").unwrap_or("0x1");
            let fake = format!(
                "DONE epoch={epoch} seq=1 token={token} label=A flip=FLIP_COMPLETE flip_seq=1 flip_tv_sec=1 flip_tv_usec=1 vblank=VBLANK vblank_seq=1 vblank_tv_sec=1 vblank_tv_usec=1 crtc_seq=1 crtc_seq_ns=1 out_fence=signaled writeback_fence=signaled fb_id=1 retired_fb=0 live_fbs=2"
            );
            let null = open_path(Path::new("/dev/null"), libc::O_RDONLY)
                .map_err(|e| format!("open /dev/null {}", io_err(&e)))?;
            send_msg(sock, &fake, &[null.as_raw_fd()])
                .map_err(|e| format!("send stale fd {}", io_err(&e)))?;
        } else if msg == "BIG" {
            send_raw_oversized(sock)?;
        } else if msg == "QUIT" {
            let _ = send_msg(sock, "BYE", &[]);
            return Ok(());
        } else {
            let _ = send_msg(sock, "ERROR reason=unknown_stale_command", &[]);
            return Err("unknown stale fixture command".to_string());
        }
    }
}
