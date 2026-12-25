//! Guest-only deterministic VKMS writeback pending-job failure-boundary fixture.
//!
//! Compiled only with the non-default `drm-session-court` feature and executed
//! inside the disposable QEMU TCG guest. This fixture does not use the session
//! authority or the Wayland oracle: it isolates the known VKMS writeback
//! limitation (a client killed/closed while a VKMS writeback composer job is
//! pending can oops `vkms_composer_worker` and wedge writeback out-fences for
//! that boot) with a separate coordinator, owning actor, optional resource
//! keeper and fresh replacement probe processes.
//!
//! The coordinator holds no DRM descriptor or master. Each case runs in a
//! fresh guest boot from the host script so a wedged writeback state cannot
//! contaminate another point. All results are synthetic virtual-kernel evidence
//! (VKMS in QEMU TCG); no physical GPU, seat/logind, lock or R2/R3 claim is
//! made. Observed kernel oopses are recorded as evidence, not hidden.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use super::drm_court::{recv_msg, sanitize, send_msg, BufProvider, TestBuf};
use super::drm_probe::{
    add_fb, add_fb2_handle, build_modeset_request, create_dumb, destroy_dumb, drop_master,
    fill_pattern, find_plan, fourcc, gem_close, get_fb2, get_version, io_err, open_path, poll_fd,
    prime_fd_to_handle, request_vblank_event, resources, rmfb, set_client_cap, set_master,
    wait_event, Dumb, EventPayload, Mapping, ModesetPlan, DRM_CLIENT_CAP_ATOMIC,
    DRM_CLIENT_CAP_UNIVERSAL_PLANES, DRM_CLIENT_CAP_WRITEBACK_CONNECTORS, DRM_EVENT_FLIP_COMPLETE,
    DRM_EVENT_VBLANK, DRM_FORMAT_XRGB8888, DRM_MODE_ATOMIC_ALLOW_MODESET, DRM_MODE_ATOMIC_NONBLOCK,
    DRM_MODE_PAGE_FLIP_EVENT,
};
use super::drm_session_court::{accept_fd, seqpacket_bind, seqpacket_connect};

const PREFIX: &str = "PIKES-DRM-WB-CRASH";
const WAIT_EVENT_MS: i32 = 2000;
const FENCE_WAIT_MS: i32 = 2000;
const PROBE_WB_WAIT_MS: i32 = 1500;
const DRAIN_WAIT_MS: i32 = 3000;
const ACTOR_POINT_TIMEOUT: Duration = Duration::from_secs(15);
const PROBE_TIMEOUT: Duration = Duration::from_secs(16);
const KEEPER_WAIT: Duration = Duration::from_secs(10);
const KEEPER_RELEASE_WAIT: Duration = Duration::from_secs(3);
const KILL_WAIT: Duration = Duration::from_secs(5);
const KLOG_MAX_BYTES: usize = 1024 * 1024;
const EXCERPT_MAX_LINES: usize = 48;
const MAX_CASE_SECONDS: u64 = 120;

fn emit(key: &str, value: &str) {
    // The per-case result line carries ~40 fields; keep it untruncated so the
    // host summary never loses trailing evidence fields.
    println!("{PREFIX}: {key}={}", sanitize(value, 2400));
    let _ = io::stdout().flush();
}

fn actor_emit(text: &str) {
    println!("ACTOR {}", sanitize(text, 1200));
    let _ = io::stdout().flush();
}

fn probe_emit(text: &str) {
    println!("PROBE {}", sanitize(text, 1600));
    let _ = io::stdout().flush();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Point {
    Immediate,
    AfterFlip,
    AtVblank,
    PendingJob,
}

impl Point {
    fn name(self) -> &'static str {
        match self {
            Point::Immediate => "immediate",
            Point::AfterFlip => "after_flip",
            Point::AtVblank => "at_vblank",
            Point::PendingJob => "pending_job",
        }
    }

    fn parse(value: &str) -> Result<Self, String> {
        Ok(match value {
            "immediate" => Point::Immediate,
            "after_flip" => Point::AfterFlip,
            "at_vblank" => Point::AtVblank,
            "pending_job" => Point::PendingJob,
            other => return Err(format!("invalid point: {other}")),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Sigkill,
    CloseFd,
    DropMasterClose,
    DisableWbSigkill,
    DrainClose,
}

impl Action {
    fn name(self) -> &'static str {
        match self {
            Action::Sigkill => "sigkill",
            Action::CloseFd => "close_fd",
            Action::DropMasterClose => "drop_master_close",
            Action::DisableWbSigkill => "disable_wb_sigkill",
            Action::DrainClose => "drain_close",
        }
    }

    fn parse(value: &str) -> Result<Self, String> {
        Ok(match value {
            "sigkill" => Action::Sigkill,
            "close_fd" => Action::CloseFd,
            "drop_master_close" => Action::DropMasterClose,
            "disable_wb_sigkill" => Action::DisableWbSigkill,
            "drain_close" => Action::DrainClose,
            other => return Err(format!("invalid action: {other}")),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FbOwner {
    Actor,
    Keeper,
}

impl FbOwner {
    fn name(self) -> &'static str {
        match self {
            FbOwner::Actor => "actor",
            FbOwner::Keeper => "keeper",
        }
    }

    fn parse(value: &str) -> Result<Self, String> {
        Ok(match value {
            "actor" => FbOwner::Actor,
            "keeper" => FbOwner::Keeper,
            other => return Err(format!("invalid owner: {other}")),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WbOwner {
    Actor,
    Keeper,
    None,
}

impl WbOwner {
    fn name(self) -> &'static str {
        match self {
            WbOwner::Actor => "actor",
            WbOwner::Keeper => "keeper",
            WbOwner::None => "none",
        }
    }

    fn parse(value: &str) -> Result<Self, String> {
        Ok(match value {
            "actor" => WbOwner::Actor,
            "keeper" => WbOwner::Keeper,
            "none" => WbOwner::None,
            other => return Err(format!("invalid wb_owner: {other}")),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    DmaHeap,
    Dumb,
}

impl TargetKind {
    fn name(self) -> &'static str {
        match self {
            TargetKind::DmaHeap => "dma_heap",
            TargetKind::Dumb => "dumb",
        }
    }

    fn parse(value: &str) -> Result<Self, String> {
        Ok(match value {
            "dma_heap" => TargetKind::DmaHeap,
            "dumb" => TargetKind::Dumb,
            other => return Err(format!("invalid wb_target: {other}")),
        })
    }
}

#[derive(Clone, Debug)]
pub struct WbCrashConfig {
    pub case_id: String,
    pub point: Point,
    pub action: Action,
    pub source_owner: FbOwner,
    pub wb_owner: WbOwner,
    pub wb_target: TargetKind,
    pub holder_fd: bool,
    pub expect_healthy: bool,
    pub max_seconds: u64,
}

impl WbCrashConfig {
    fn validate(&self) -> Result<(), String> {
        if self.case_id.is_empty() || self.case_id.len() > 64 {
            return Err("case_id empty or too long".to_string());
        }
        if self.max_seconds == 0 || self.max_seconds > MAX_CASE_SECONDS {
            return Err(format!(
                "max_seconds out of bounds (1..={MAX_CASE_SECONDS}): {}",
                self.max_seconds
            ));
        }
        if matches!(self.action, Action::DisableWbSigkill | Action::DrainClose)
            && self.wb_owner == WbOwner::None
        {
            return Err(format!(
                "action {} requires a writeback capture commit",
                self.action.name()
            ));
        }
        if self.wb_owner == WbOwner::None && self.point != Point::Immediate {
            return Err("scanout-only control supports point=immediate only".to_string());
        }
        if self.holder_fd && self.wb_owner != WbOwner::Actor {
            return Err("holder_fd requires wb_owner=actor".to_string());
        }
        if self.expect_healthy && self.wb_owner == WbOwner::None {
            return Err("expect_healthy requires a writeback capture commit".to_string());
        }
        Ok(())
    }
}

pub fn parse_staged_config(text: &str) -> Result<Option<WbCrashConfig>, String> {
    let mut mode = String::new();
    let mut fields: BTreeMap<String, String> = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            return Err(format!("malformed wb-crash config line: {line}"));
        };
        match k.trim() {
            "mode" => mode = v.trim().to_string(),
            other => {
                fields.insert(other.to_string(), v.trim().to_string());
            }
        }
    }
    if mode != "wb-crash" {
        return Ok(None);
    }
    let cfg = WbCrashConfig {
        case_id: fields.remove("case").unwrap_or_else(|| "case".to_string()),
        point: Point::parse(
            fields
                .get("point")
                .map(|s| s.as_str())
                .unwrap_or("immediate"),
        )?,
        action: Action::parse(
            fields
                .get("action")
                .map(|s| s.as_str())
                .unwrap_or("sigkill"),
        )?,
        source_owner: FbOwner::parse(
            fields
                .get("source_owner")
                .map(|s| s.as_str())
                .unwrap_or("actor"),
        )?,
        wb_owner: WbOwner::parse(
            fields
                .get("wb_owner")
                .map(|s| s.as_str())
                .unwrap_or("actor"),
        )?,
        wb_target: TargetKind::parse(
            fields
                .get("wb_target")
                .map(|s| s.as_str())
                .unwrap_or("dma_heap"),
        )?,
        holder_fd: match fields.get("holder_fd").map(|s| s.as_str()).unwrap_or("0") {
            "0" => false,
            "1" => true,
            other => return Err(format!("invalid holder_fd: {other}")),
        },
        expect_healthy: match fields
            .get("expect_healthy")
            .map(|s| s.as_str())
            .unwrap_or("0")
        {
            "0" => false,
            "1" => true,
            other => return Err(format!("invalid expect_healthy: {other}")),
        },
        max_seconds: fields
            .get("max_seconds")
            .map(|v| v.parse::<u64>())
            .transpose()
            .map_err(|_| "invalid max_seconds".to_string())?
            .unwrap_or(60),
    };
    cfg.validate()?;
    Ok(Some(cfg))
}

fn parse_flags(args: &[String]) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        let Some(key) = arg.strip_prefix("--") else {
            return Err(format!("unexpected positional argument: {arg}"));
        };
        let value = args
            .get(i + 1)
            .ok_or_else(|| format!("missing value for --{key}"))?;
        out.insert(key.to_string(), value.clone());
        i += 2;
    }
    Ok(out)
}

fn flag<'a>(flags: &'a BTreeMap<String, String>, key: &str) -> Option<&'a str> {
    flags.get(key).map(|s| s.as_str())
}

pub fn run_wb_crash_cli(args: &[String]) -> Result<(), String> {
    let flags = parse_flags(args)?;
    let cfg = WbCrashConfig {
        case_id: flag(&flags, "case-id").unwrap_or("cli").to_string(),
        point: Point::parse(flag(&flags, "point").unwrap_or("immediate"))?,
        action: Action::parse(flag(&flags, "action").unwrap_or("sigkill"))?,
        source_owner: FbOwner::parse(flag(&flags, "source-owner").unwrap_or("actor"))?,
        wb_owner: WbOwner::parse(flag(&flags, "wb-owner").unwrap_or("actor"))?,
        wb_target: TargetKind::parse(flag(&flags, "wb-target").unwrap_or("dma_heap"))?,
        holder_fd: match flag(&flags, "holder-fd").unwrap_or("0") {
            "0" => false,
            "1" => true,
            other => return Err(format!("invalid holder-fd: {other}")),
        },
        expect_healthy: match flag(&flags, "expect-healthy").unwrap_or("0") {
            "0" => false,
            "1" => true,
            other => return Err(format!("invalid expect-healthy: {other}")),
        },
        max_seconds: flag(&flags, "max-seconds")
            .map(|v| v.parse::<u64>())
            .transpose()
            .map_err(|_| "invalid max-seconds".to_string())?
            .unwrap_or(60),
    };
    cfg.validate()?;
    run_case(cfg)
}

// ---------------------------------------------------------------------------
// Field parsing, bounded subprocess readers, klog/oops analysis
// ---------------------------------------------------------------------------

fn parse_fields(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for tok in text.split_whitespace() {
        if let Some((k, v)) = tok.split_once('=') {
            out.insert(k.to_string(), v.to_string());
        }
    }
    out
}

fn merge_line_fields(lines: &[String], prefix: &str, target: &mut BTreeMap<String, String>) {
    for line in lines {
        if line.starts_with(prefix) {
            for (k, v) in parse_fields(line) {
                target.insert(k, v);
            }
        }
    }
}

fn summarize_lines(lines: &[String]) -> String {
    let joined = lines.join(" | ");
    sanitize(&joined, 500)
}

struct LineProc {
    child: Child,
    rx: Receiver<String>,
    lines: Vec<String>,
    name: &'static str,
}

impl LineProc {
    fn spawn(mut cmd: Command, name: &'static str) -> Result<Self, String> {
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("spawn {name}: {}", io_err(&e)))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| format!("spawn {name}: no stdout pipe"))?;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            rx,
            lines: Vec::new(),
            name,
        })
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }

    fn drain(&mut self) -> bool {
        let mut saw_any = false;
        while let Ok(line) = self.rx.try_recv() {
            self.lines.push(line);
            saw_any = true;
        }
        saw_any
    }

    fn wait_line(
        &mut self,
        deadline: Instant,
        mut pred: impl FnMut(&str) -> bool,
    ) -> Result<String, String> {
        loop {
            loop {
                match self.rx.try_recv() {
                    Ok(line) => {
                        let matched = pred(&line);
                        self.lines.push(line.clone());
                        if matched {
                            return Ok(line);
                        }
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => break,
                }
            }
            if let Ok(Some(status)) = self.child.try_wait() {
                std::thread::sleep(Duration::from_millis(5));
                while let Ok(line) = self.rx.try_recv() {
                    let matched = pred(&line);
                    self.lines.push(line);
                    if matched {
                        return Ok(self.lines.last().cloned().unwrap_or_default());
                    }
                }
                return Err(format!(
                    "{} exited early ({status}); lines=[{}]",
                    self.name,
                    summarize_lines(&self.lines)
                ));
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "timeout waiting for {} output; lines=[{}]",
                    self.name,
                    summarize_lines(&self.lines)
                ));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn wait_exit(&mut self, deadline: Instant) -> Result<ExitStatus, String> {
        loop {
            self.drain();
            match self.child.try_wait() {
                Ok(Some(status)) => {
                    std::thread::sleep(Duration::from_millis(5));
                    self.drain();
                    return Ok(status);
                }
                Ok(None) => {}
                Err(e) => return Err(format!("{} try_wait: {}", self.name, io_err(&e))),
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "timeout waiting for {} exit; lines=[{}]",
                    self.name,
                    summarize_lines(&self.lines)
                ));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn sigkill(&mut self) {
        let _ = self.child.kill();
    }

    fn kill_and_reap(&mut self) {
        let _ = self.child.kill();
        let deadline = Instant::now() + Duration::from_secs(1);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = self.child.try_wait() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn wait_path(path: &Path, timeout: Duration, what: &str) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    loop {
        if path.exists() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!("timeout waiting for {what} at {}", path.display()));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn self_drm_fds() -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir("/proc/self/fd") {
        for entry in entries.flatten() {
            if let Ok(target) = fs::read_link(entry.path()) {
                let s = target.to_string_lossy();
                if s.contains("/dev/dri/") {
                    out.push(s.into_owned());
                }
            }
        }
    }
    out
}

fn read_tainted() -> String {
    fs::read_to_string("/proc/sys/kernel/tainted")
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "unavailable".to_string())
}

fn tainted_int(text: &str) -> u64 {
    text.trim().parse::<u64>().unwrap_or(0)
}

fn tainted_die(text: &str) -> bool {
    (tainted_int(text) >> 7) & 1 == 1
}

fn set_console_loglevel() -> String {
    let path = "/proc/sys/kernel/printk";
    let before = fs::read_to_string(path).unwrap_or_default();
    let before = before.trim().to_string();
    let write_ok = fs::write(path, "7 4 1 7\n").is_ok();
    let after = fs::read_to_string(path).unwrap_or_default();
    let after = after.trim().to_string();
    format!(
        "write_ok={write_ok} before=[{}] after=[{}]",
        sanitize(&before, 40),
        sanitize(&after, 40)
    )
}

fn read_klog() -> (String, String) {
    let size = unsafe { libc::syscall(libc::SYS_syslog, 10 as libc::c_long, 0, 0) };
    let cap = if size > 0 {
        (size as usize).clamp(64 * 1024, KLOG_MAX_BYTES)
    } else {
        KLOG_MAX_BYTES
    };
    let mut buf = vec![0u8; cap];
    let n = unsafe {
        libc::syscall(
            libc::SYS_syslog,
            3 as libc::c_long,
            buf.as_mut_ptr(),
            cap as libc::c_long,
        )
    };
    if n > 0 {
        buf.truncate(n as usize);
        return (
            String::from_utf8_lossy(&buf).into_owned(),
            "syslog_read_all".into(),
        );
    }
    let err = io::Error::last_os_error();
    // Fallback: nonblocking /dev/kmsg record stream (bounded).
    let mut text = String::new();
    let cpath = std::ffi::CString::new("/dev/kmsg").unwrap_or_default();
    let fd = unsafe { libc::open(cpath.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK) };
    if fd >= 0 {
        let mut rec = [0u8; 4096];
        let mut total = 0usize;
        let mut records = 0usize;
        loop {
            let r = unsafe { libc::read(fd, rec.as_mut_ptr().cast(), rec.len()) };
            if r <= 0 || total >= KLOG_MAX_BYTES || records >= 8192 {
                break;
            }
            let r = r as usize;
            total += r;
            records += 1;
            text.push_str(&String::from_utf8_lossy(&rec[..r]));
        }
        unsafe {
            libc::close(fd);
        }
    }
    (
        text,
        format!("syslog_err={} dev_kmsg_fallback=yes", io_err(&err)),
    )
}

#[derive(Clone, Debug, Default)]
struct KlogSummary {
    markers: usize,
    warnings: usize,
    panic: bool,
    vkms_worker: bool,
    compose: bool,
    rip: String,
    functions: Vec<String>,
    excerpt: Vec<String>,
    warning_line: String,
}

fn is_fault_marker(line: &str) -> bool {
    [
        "Oops:",
        "BUG: unable to handle",
        "general protection fault",
        "Unable to handle kernel",
        "kernel BUG at",
        "Kernel panic",
        "UBSAN:",
        "KASAN:",
        "KASAN:",
    ]
    .iter()
    .any(|m| line.contains(m))
}

fn summarize_klog(text: &str) -> KlogSummary {
    let mut out = KlogSummary::default();
    let lines: Vec<&str> = text.lines().collect();
    let mut first_marker: Option<usize> = None;
    let function_tokens = [
        "vkms_composer_worker",
        "compose_active_planes",
        "vkms_wb_atomic_commit",
        "vkms_set_composer",
        "drm_writeback_signal_completion",
        "drm_fb_release",
        "drm_framebuffer_remove",
        "atomic_remove_fb",
        "drm_atomic_commit",
        "queue_work_on",
    ];
    for (idx, line) in lines.iter().enumerate() {
        if is_fault_marker(line) {
            out.markers += 1;
            if first_marker.is_none() {
                first_marker = Some(idx);
            }
        }
        if line.contains("WARNING:") {
            out.warnings += 1;
            if out.warning_line.is_empty() {
                out.warning_line = sanitize(line, 220);
            }
        }
        if line.contains("Kernel panic") {
            out.panic = true;
        }
        if line.contains("vkms_composer_worker") {
            out.vkms_worker = true;
        }
        if line.contains("compose_active_planes") {
            out.compose = true;
        }
        if out.rip.is_empty() && line.contains("RIP:") {
            out.rip = sanitize(line.trim(), 220);
        }
        for tok in function_tokens {
            if line.contains(tok) && !out.functions.iter().any(|f| f.as_str() == tok) {
                out.functions.push(tok.to_string());
            }
        }
    }
    if let Some(start_idx) = first_marker {
        let start = start_idx.saturating_sub(2);
        for (count, line) in lines.iter().skip(start).enumerate() {
            if count >= EXCERPT_MAX_LINES {
                out.excerpt.push("...excerpt_truncated".to_string());
                break;
            }
            out.excerpt.push(sanitize(line.trim_end(), 240));
            if line.contains("end trace") {
                break;
            }
        }
    }
    out
}

#[cfg(test)]
fn oops_function(summary: &KlogSummary) -> &'static str {
    if summary.vkms_worker {
        "vkms_composer_worker"
    } else if summary.compose {
        "compose_active_planes"
    } else if summary.panic {
        "kernel_panic"
    } else if summary.markers > 0 {
        "other_kernel_oops"
    } else {
        "none"
    }
}

// ---------------------------------------------------------------------------
// VKMS discovery / setup helpers shared by actor, keeper and probe
// ---------------------------------------------------------------------------

struct VkmsPlan {
    node: String,
    plan: ModesetPlan,
    width: u32,
    height: u32,
    pitch: u32,
    mode_blob: u32,
    out_fence_prop: u32,
    wb_connector: Option<u32>,
    wb_crtc_id_prop: Option<u32>,
    wb_fb_prop: Option<u32>,
    wb_fence_prop: Option<u32>,
}

fn open_vkms() -> Result<(String, OwnedFd), String> {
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
                if driver == "vkms" {
                    return Ok((name.clone(), fd));
                }
            }
            Err(e) => listing.push(format!("{name}=version_err({})", io_err(&e))),
        }
    }
    Err(format!(
        "no vkms card node in /dev/dri (scan=[{}])",
        listing.join(",")
    ))
}

fn resolve_plan(fd: RawFd, node: &str, want_master: bool) -> Result<VkmsPlan, String> {
    if want_master {
        set_master(fd).map_err(|e| format!("SET_MASTER on {node}: {}", io_err(&e)))?;
    }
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
    let res = resources(fd).map_err(|e| format!("GETRESOURCES: {}", io_err(&e)))?;
    let plan = find_plan(fd, &res)?;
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
    let mode_blob = plan
        .mode_blob(fd)
        .map_err(|e| format!("mode blob: {}", io_err(&e)))?;
    let (wb_connector, wb_crtc_id_prop, wb_fb_prop, wb_fence_prop) = match plan.writeback.as_ref() {
        Some(wb) => (
            Some(wb.connector_id),
            Some(wb.crtc_id_prop),
            Some(wb.fb_prop),
            wb.fence_prop,
        ),
        None => (None, None, None, None),
    };
    Ok(VkmsPlan {
        node: node.to_string(),
        plan,
        width,
        height,
        pitch,
        mode_blob,
        out_fence_prop,
        wb_connector,
        wb_crtc_id_prop,
        wb_fb_prop,
        wb_fence_prop,
    })
}

struct OwnedDumbFb {
    dumb: Dumb,
    _map: Mapping,
    fb: u32,
}

fn create_dumb_fb(
    fd: RawFd,
    width: u32,
    height: u32,
    frame: u32,
    fill: bool,
) -> Result<OwnedDumbFb, String> {
    let dumb =
        create_dumb(fd, width, height).map_err(|e| format!("CREATE_DUMB: {}", io_err(&e)))?;
    let mut map = Mapping::new(fd, dumb.map_offset, dumb.size)
        .map_err(|e| format!("map dumb: {}", io_err(&e)))?;
    if fill && !fill_pattern(map.bytes_mut(), width, height, frame) {
        return Err("fill_pattern failed".to_string());
    }
    let (fb, _method) =
        add_fb(fd, &dumb, width, height).map_err(|e| format!("ADDFB: {}", io_err(&e)))?;
    let fb2 = get_fb2(fd, fb).map_err(|e| format!("GETFB2 {}: {}", fb, io_err(&e)))?;
    if fb2.width != width || fb2.height != height || fb2.pixel_format != DRM_FORMAT_XRGB8888 {
        let _ = rmfb(fd, fb);
        let _ = destroy_dumb(fd, dumb.handle);
        return Err(format!(
            "fb {} metadata mismatch {}x{} {}",
            fb,
            fb2.width,
            fb2.height,
            fourcc(fb2.pixel_format)
        ));
    }
    Ok(OwnedDumbFb {
        dumb,
        _map: map,
        fb,
    })
}

struct DmaHeapWbFb {
    _target: TestBuf,
    handle: u32,
    fb: u32,
}

fn create_dmaheap_wb_fb(
    fd: RawFd,
    width: u32,
    height: u32,
    pitch: u32,
) -> Result<DmaHeapWbFb, String> {
    let target = TestBuf::new(1, BufProvider::DmaHeapSystem, width, height, 0)
        .map_err(|e| format!("dma_heap target: {e}"))?;
    let dmabuf_fd = target.dmabuf.as_raw_fd();
    let handle = prime_fd_to_handle(fd, dmabuf_fd)
        .map_err(|e| format!("PRIME_FD_TO_HANDLE: {}", io_err(&e)))?;
    let fb = match add_fb2_handle(fd, handle, width, height, pitch, DRM_FORMAT_XRGB8888) {
        Ok(fb) => fb,
        Err(e) => {
            let _ = gem_close(fd, handle);
            return Err(format!("ADDFB2 wb target: {}", io_err(&e)));
        }
    };
    let fb2 = match get_fb2(fd, fb) {
        Ok(v) => v,
        Err(e) => {
            let _ = rmfb(fd, fb);
            let _ = gem_close(fd, handle);
            return Err(format!("GETFB2 wb target: {}", io_err(&e)));
        }
    };
    if fb2.width != width || fb2.height != height || fb2.pixel_format != DRM_FORMAT_XRGB8888 {
        let _ = rmfb(fd, fb);
        let _ = gem_close(fd, handle);
        return Err("writeback fb metadata mismatch".to_string());
    }
    Ok(DmaHeapWbFb {
        _target: target,
        handle,
        fb,
    })
}

fn request_vblank_event_retry(fd: RawFd, token: u64) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_millis(500);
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
            Some(_) => continue,
        }
    }
}

fn poll_signaled(fd: RawFd, timeout_ms: i32) -> bool {
    poll_fd(fd, libc::POLLIN, timeout_ms)
        .map(|r| r & libc::POLLIN != 0)
        .unwrap_or(false)
}

fn signed_fence(fence: &Option<OwnedFd>, timeout_ms: i32) -> &'static str {
    match fence {
        Some(fd) => {
            if poll_signaled(fd.as_raw_fd(), timeout_ms) {
                "yes"
            } else {
                "no"
            }
        }
        None => "none",
    }
}

fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    fs::write(&tmp, text).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| format!("rename {}: {e}", path.display()))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Actor: owning DRM client process that sets up the modeset and fails at the
// selected pending-writeback point.
// ---------------------------------------------------------------------------

pub fn run_actor_cli(args: &[String]) -> Result<(), String> {
    let flags = parse_flags(args)?;
    let point = Point::parse(flag(&flags, "point").unwrap_or("immediate"))?;
    let action = Action::parse(flag(&flags, "action").unwrap_or("sigkill"))?;
    let source_owner = FbOwner::parse(flag(&flags, "source-owner").unwrap_or("actor"))?;
    let wb_owner = WbOwner::parse(flag(&flags, "wb-owner").unwrap_or("actor"))?;
    let wb_target = TargetKind::parse(flag(&flags, "wb-target").unwrap_or("dma_heap"))?;
    let holder_fd = flag(&flags, "holder-fd").unwrap_or("0") == "1";
    let need_keeper = flag(&flags, "need-keeper").unwrap_or("0") == "1";
    let keeper_ready = flag(&flags, "keeper-ready").map(PathBuf::from);
    run_actor(
        point,
        action,
        source_owner,
        wb_owner,
        wb_target,
        holder_fd,
        need_keeper,
        keeper_ready,
    )
}

#[allow(clippy::too_many_arguments)]
fn run_actor(
    point: Point,
    action: Action,
    source_owner: FbOwner,
    wb_owner: WbOwner,
    wb_target: TargetKind,
    holder_fd: bool,
    need_keeper: bool,
    keeper_ready: Option<PathBuf>,
) -> Result<(), String> {
    let (node, drm_fd) = open_vkms()?;
    let fd = drm_fd.as_raw_fd();
    let vk = resolve_plan(fd, &node, true)?;
    let width = vk.width;
    let height = vk.height;
    let pitch = vk.pitch;
    actor_emit(&format!(
        "stage=master_ready pid={} node={} width={width} height={height} pitch={pitch} master=acquired",
        std::process::id(),
        vk.node
    ));

    let mut keeper_fields: BTreeMap<String, String> = BTreeMap::new();
    if need_keeper {
        let ready_path = keeper_ready
            .as_ref()
            .ok_or_else(|| "need-keeper without keeper-ready path".to_string())?;
        wait_path(ready_path, KEEPER_WAIT, "keeper ready")?;
        let text = fs::read_to_string(ready_path).map_err(|e| format!("read keeper ready: {e}"))?;
        keeper_fields = parse_fields(text.trim());
        if keeper_fields.get("ok").map(|s| s.as_str()) != Some("1") {
            return Err(format!(
                "keeper setup failed: {}",
                sanitize(
                    keeper_fields
                        .get("error")
                        .map(|s| s.as_str())
                        .unwrap_or("unknown"),
                    200
                )
            ));
        }
        let kw = keeper_fields
            .get("width")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0);
        let kh = keeper_fields
            .get("height")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0);
        if kw != width || kh != height {
            return Err(format!(
                "keeper geometry {kw}x{kh} != plan {width}x{height}"
            ));
        }
    }

    let source_dumb: Option<OwnedDumbFb> = match source_owner {
        FbOwner::Actor => Some(create_dumb_fb(fd, width, height, 1, true)?),
        FbOwner::Keeper => None,
    };
    let source_fb: u32 = match source_owner {
        FbOwner::Actor => source_dumb.as_ref().map(|fb| fb.fb).unwrap_or(0),
        FbOwner::Keeper => keeper_fields
            .get("source_fb")
            .and_then(|v| v.parse::<u32>().ok())
            .filter(|v| *v != 0)
            .ok_or_else(|| "keeper_owns_source missing source_fb".to_string())?,
    };

    let mut wb_dumb: Option<Dumb> = None;
    let mut wb_map: Option<Mapping> = None;
    let mut wb_dma: Option<DmaHeapWbFb> = None;
    let mut wb_holder_fd: Option<OwnedFd> = None;
    let wb_fb: u32 = match wb_owner {
        WbOwner::None => 0,
        WbOwner::Keeper => keeper_fields
            .get("wb_fb")
            .and_then(|v| v.parse::<u32>().ok())
            .filter(|v| *v != 0)
            .ok_or_else(|| "keeper_owns_wb missing wb_fb".to_string())?,
        WbOwner::Actor => match wb_target {
            TargetKind::DmaHeap => {
                if holder_fd {
                    let sock = keeper_fields
                        .get("target_sock")
                        .ok_or_else(|| "holder keeper missing target_sock".to_string())?;
                    let conn = seqpacket_connect(Path::new(sock))?;
                    send_msg(conn.as_raw_fd(), "TARGET", &[])
                        .map_err(|e| format!("target request: {}", io_err(&e)))?;
                    let (msg, mut fds) = recv_msg(conn.as_raw_fd(), 2000)?;
                    if !msg.starts_with("TARGET_OK ") {
                        return Err(format!("keeper target reply: {}", sanitize(&msg, 120)));
                    }
                    if fds.len() != 1 {
                        return Err(format!("keeper target expected 1 fd, got {}", fds.len()));
                    }
                    let target_fd = fds.remove(0);
                    let handle = prime_fd_to_handle(fd, target_fd.as_raw_fd())
                        .map_err(|e| format!("PRIME_FD_TO_HANDLE(holder): {}", io_err(&e)))?;
                    let fb =
                        match add_fb2_handle(fd, handle, width, height, pitch, DRM_FORMAT_XRGB8888)
                        {
                            Ok(fb) => fb,
                            Err(e) => {
                                let _ = gem_close(fd, handle);
                                return Err(format!("ADDFB2 wb target: {}", io_err(&e)));
                            }
                        };
                    let fb2 =
                        get_fb2(fd, fb).map_err(|e| format!("GETFB2 wb target: {}", io_err(&e)))?;
                    if fb2.width != width || fb2.height != height {
                        return Err("holder writeback fb metadata mismatch".to_string());
                    }
                    wb_holder_fd = Some(target_fd);
                    fb
                } else {
                    let owned = create_dmaheap_wb_fb(fd, width, height, pitch)?;
                    let fb = owned.fb;
                    wb_dma = Some(owned);
                    fb
                }
            }
            TargetKind::Dumb => {
                let dumb = create_dumb(fd, width, height)
                    .map_err(|e| format!("CREATE_DUMB wb: {}", io_err(&e)))?;
                let mut map = Mapping::new(fd, dumb.map_offset, dumb.size)
                    .map_err(|e| format!("map wb dumb: {}", io_err(&e)))?;
                let _ = fill_pattern(map.bytes_mut(), width, height, 0);
                let (fb, _method) = add_fb(fd, &dumb, width, height)
                    .map_err(|e| format!("ADDFB wb dumb: {}", io_err(&e)))?;
                let fb2 = get_fb2(fd, fb).map_err(|e| format!("GETFB2 wb dumb: {}", io_err(&e)))?;
                if fb2.width != width || fb2.height != height {
                    return Err("dumb writeback fb metadata mismatch".to_string());
                }
                wb_dumb = Some(dumb);
                wb_map = Some(map);
                fb
            }
        },
    };
    // Keep every owner object (dumb handle/mapping, dma-buf target, holder fd)
    // alive until this actor process dies or returns; referenced here so the
    // compiler treats the ownership bindings as used.
    let _keepalive = (&source_dumb, &wb_dumb, &wb_map, &wb_dma, &wb_holder_fd);
    actor_emit(&format!(
        "stage=setup_done source_owner={} source_fb={source_fb} wb_owner={} wb_fb={wb_fb} wb_target={} holder_fd={}",
        source_owner.name(),
        wb_owner.name(),
        wb_target.name(),
        u8::from(holder_fd)
    ));

    let have_wb = wb_owner != WbOwner::None;
    if have_wb
        && (vk.wb_connector.is_none()
            || vk.wb_crtc_id_prop.is_none()
            || vk.wb_fb_prop.is_none()
            || vk.wb_fence_prop.is_none())
    {
        return Err("VKMS writeback connector properties unavailable".to_string());
    }

    let token: u64 = 0x00C0_FFEE_0000_0001;
    let mut crtc_fence: i32 = -1;
    let mut wb_fence: i32 = -1;
    let commit_start = Instant::now();
    let commit_res = {
        let extra_crtc = [(vk.out_fence_prop, (&mut crtc_fence as *mut i32) as u64)];
        let mut req = build_modeset_request(&vk.plan, source_fb, vk.mode_blob, &extra_crtc, &[]);
        if have_wb {
            let wb_props = vec![
                (vk.wb_crtc_id_prop.unwrap(), vk.plan.crtc_id as u64),
                (vk.wb_fb_prop.unwrap(), wb_fb as u64),
                (
                    vk.wb_fence_prop.unwrap(),
                    (&mut wb_fence as *mut i32) as u64,
                ),
            ];
            req.add(vk.wb_connector.unwrap(), wb_props);
        }
        req.user_data = token;
        req.commit(
            fd,
            DRM_MODE_PAGE_FLIP_EVENT | DRM_MODE_ATOMIC_NONBLOCK | DRM_MODE_ATOMIC_ALLOW_MODESET,
        )
    };
    if let Err(e) = commit_res {
        actor_emit(&format!(
            "stage=commit_rejected err={}",
            sanitize(&io_err(&e), 180).replace(' ', "_")
        ));
        return Err(format!("atomic commit: {}", io_err(&e)));
    }
    // SAFETY: the kernel wrote fresh owned out-fence descriptors into the
    // stack slots whose addresses were passed via OUT_FENCE_PTR and
    // WRITEBACK_OUT_FENCE_PTR.
    let crtc_fence_fd = if crtc_fence >= 0 {
        Some(unsafe { OwnedFd::from_raw_fd(crtc_fence) })
    } else {
        None
    };
    let wb_fence_fd = if wb_fence >= 0 {
        Some(unsafe { OwnedFd::from_raw_fd(wb_fence) })
    } else {
        None
    };
    actor_emit(&format!(
        "stage=commit_accepted token={token:#x} crtc_fence_fd={crtc_fence} wb_fence_fd={wb_fence}"
    ));

    let mut flip_ok = "na".to_string();
    let mut vblank_ok = "na".to_string();
    match point {
        Point::Immediate => {}
        Point::AfterFlip | Point::AtVblank | Point::PendingJob => {
            match wait_matching_event(fd, DRM_EVENT_FLIP_COMPLETE, token, WAIT_EVENT_MS) {
                Ok(Some(_)) => flip_ok = "yes".to_string(),
                Ok(None) => flip_ok = "no".to_string(),
                Err(e) => {
                    flip_ok = format!("err:{}", sanitize(&e, 60).replace(' ', "_"));
                }
            }
            if point == Point::AtVblank {
                let vblank_token = token ^ 0x5a5a_5a5a_5a5a_5a5a;
                match request_vblank_event_retry(fd, vblank_token) {
                    Ok(()) => {
                        match wait_matching_event(fd, DRM_EVENT_VBLANK, vblank_token, WAIT_EVENT_MS)
                        {
                            Ok(Some(_)) => vblank_ok = "yes".to_string(),
                            Ok(None) => vblank_ok = "no".to_string(),
                            Err(e) => {
                                vblank_ok = format!("err:{}", sanitize(&e, 60).replace(' ', "_"));
                            }
                        }
                    }
                    Err(e) => {
                        vblank_ok = format!("err:{}", sanitize(&e, 60).replace(' ', "_"));
                    }
                }
            }
        }
    }

    let since_commit_us = commit_start.elapsed().as_micros() as u64;
    let wb_signaled_pre = signed_fence(&wb_fence_fd, 0);
    let crtc_signaled_pre = signed_fence(&crtc_fence_fd, 0);
    let pending_confirmed =
        if wb_signaled_pre == "no" && (point == Point::Immediate || flip_ok == "yes") {
            "yes"
        } else {
            "no"
        };
    actor_emit(&format!(
        "stage=at_point point={} flip_ok={flip_ok} vblank_ok={vblank_ok} wb_fence_signaled={wb_signaled_pre} crtc_fence_signaled={crtc_signaled_pre} wb_fence_present={} pending_confirmed={pending_confirmed} since_commit_us={since_commit_us}",
        point.name(),
        u8::from(wb_fence_fd.is_some())
    ));

    match action {
        Action::Sigkill => {
            actor_emit("stage=awaiting_kill");
            let deadline = Instant::now() + Duration::from_secs(20);
            while Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err("actor was not killed by coordinator".to_string())
        }
        Action::CloseFd => {
            actor_emit("stage=teardown action=close_fd");
            drop(drm_fd);
            actor_emit("stage=teardown_done action=close_fd");
            std::process::exit(0);
        }
        Action::DropMasterClose => {
            let dm = drop_master(fd);
            actor_emit(&format!(
                "stage=drop_master result={}",
                match dm {
                    Ok(()) => "ok".to_string(),
                    Err(e) => format!("err:{}", io_err(&e).replace(' ', "_")),
                }
            ));
            actor_emit("stage=teardown action=drop_master_close");
            drop(drm_fd);
            actor_emit("stage=teardown_done action=drop_master_close");
            std::process::exit(0);
        }
        Action::DisableWbSigkill => {
            let mut req = build_modeset_request(&vk.plan, source_fb, vk.mode_blob, &[], &[]);
            req.add(
                vk.wb_connector.unwrap(),
                vec![
                    (vk.wb_crtc_id_prop.unwrap(), 0),
                    (vk.wb_fb_prop.unwrap(), 0),
                ],
            );
            let res = req.commit(fd, DRM_MODE_ATOMIC_ALLOW_MODESET);
            actor_emit(&format!(
                "stage=disable_wb result={}",
                match res {
                    Ok(()) => "ok".to_string(),
                    Err(e) => format!("err:{}", io_err(&e).replace(' ', "_")),
                }
            ));
            actor_emit("stage=awaiting_kill");
            let deadline = Instant::now() + Duration::from_secs(20);
            while Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err("actor was not killed by coordinator".to_string())
        }
        Action::DrainClose => {
            let started = Instant::now();
            let signaled = match wb_fence_fd.as_ref() {
                Some(f) => poll_signaled(f.as_raw_fd(), DRAIN_WAIT_MS),
                None => false,
            };
            actor_emit(&format!(
                "stage=drain_done drained={} drain_ms={}",
                if signaled { "yes" } else { "no" },
                started.elapsed().as_millis()
            ));
            actor_emit("stage=teardown action=drain_close");
            drop(drm_fd);
            actor_emit("stage=teardown_done action=drain_close");
            std::process::exit(0);
        }
    }
}

// ---------------------------------------------------------------------------
// Keeper: optional independent resource holder
// ---------------------------------------------------------------------------

pub fn run_keeper_cli(args: &[String]) -> Result<(), String> {
    let flags = parse_flags(args)?;
    let ready = PathBuf::from(flag(&flags, "ready").ok_or_else(|| "--ready required".to_string())?);
    let release =
        PathBuf::from(flag(&flags, "release").ok_or_else(|| "--release required".to_string())?);
    let sock = flag(&flags, "sock").map(PathBuf::from);
    let owns_source = flag(&flags, "owns-source").unwrap_or("0") == "1";
    let owns_wb = flag(&flags, "owns-wb").unwrap_or("0") == "1";
    let provide_target = flag(&flags, "provide-target").unwrap_or("0") == "1";
    let want_width: u32 = flag(&flags, "width")
        .unwrap_or("0")
        .parse()
        .map_err(|_| "invalid width".to_string())?;
    let want_height: u32 = flag(&flags, "height")
        .unwrap_or("0")
        .parse()
        .map_err(|_| "invalid height".to_string())?;
    let result = run_keeper(
        &ready,
        &release,
        sock.as_deref(),
        owns_source,
        owns_wb,
        provide_target,
        want_width,
        want_height,
    );
    if let Err(e) = &result {
        let _ = write_atomic(
            &ready,
            &format!("ok=0 error={}\n", sanitize(e, 200).replace(' ', "_")),
        );
    }
    result
}

#[allow(clippy::too_many_arguments)]
fn run_keeper(
    ready: &Path,
    release: &Path,
    sock: Option<&Path>,
    owns_source: bool,
    owns_wb: bool,
    provide_target: bool,
    want_width: u32,
    want_height: u32,
) -> Result<(), String> {
    let (node, drm_fd) = open_vkms()?;
    let fd = drm_fd.as_raw_fd();
    let vk = resolve_plan(fd, &node, false)?;
    if want_width != 0 && want_width != vk.width {
        return Err(format!("keeper width {} != plan {}", want_width, vk.width));
    }
    if want_height != 0 && want_height != vk.height {
        return Err(format!(
            "keeper height {} != plan {}",
            want_height, vk.height
        ));
    }
    let width = vk.width;
    let height = vk.height;

    let source = if owns_source {
        Some(create_dumb_fb(fd, width, height, 1, true)?)
    } else {
        None
    };
    let target = if owns_wb || provide_target {
        Some(
            TestBuf::new(1, BufProvider::DmaHeapSystem, width, height, 0)
                .map_err(|e| format!("keeper dma_heap target: {e}"))?,
        )
    } else {
        None
    };
    let wb_fb = if owns_wb {
        let target = target.as_ref().expect("target allocated");
        let handle = prime_fd_to_handle(fd, target.dmabuf.as_raw_fd())
            .map_err(|e| format!("keeper PRIME_FD_TO_HANDLE: {}", io_err(&e)))?;
        let fb = match add_fb2_handle(fd, handle, width, height, vk.pitch, DRM_FORMAT_XRGB8888) {
            Ok(fb) => fb,
            Err(e) => {
                let _ = gem_close(fd, handle);
                return Err(format!("keeper ADDFB2 wb: {}", io_err(&e)));
            }
        };
        let fb2 = get_fb2(fd, fb).map_err(|e| format!("keeper GETFB2 wb: {}", io_err(&e)))?;
        if fb2.width != width || fb2.height != height {
            return Err("keeper wb fb metadata mismatch".to_string());
        }
        Some((handle, fb))
    } else {
        None
    };
    let listener = if provide_target {
        let sock = sock.ok_or_else(|| "provide_target without --sock".to_string())?;
        Some(seqpacket_bind(sock)?)
    } else {
        None
    };

    let ready_text = format!(
        "ok=1 pid={} node={} width={width} height={height} source_fb={} wb_fb={} target_sock={} drm_fd_open=yes master=no\n",
        std::process::id(),
        vk.node,
        source.as_ref().map(|s| s.fb).unwrap_or(0),
        wb_fb.as_ref().map(|(_, fb)| *fb).unwrap_or(0),
        sock.map(|p| p.display().to_string()).unwrap_or_default(),
    );
    write_atomic(ready, &ready_text)?;

    let deadline = Instant::now() + Duration::from_secs(60);
    let mut connections = 0usize;
    loop {
        if release.exists() {
            break;
        }
        if Instant::now() >= deadline {
            return Err("keeper release timeout".to_string());
        }
        if let (Some(listener), Some(target)) = (listener.as_ref(), target.as_ref()) {
            if connections < 4 {
                if let Some(conn) = accept_fd(listener.as_raw_fd(), 10)? {
                    connections += 1;
                    if let Ok((msg, _fds)) = recv_msg(conn.as_raw_fd(), 2000) {
                        if msg.starts_with("TARGET") {
                            let reply = format!(
                                "TARGET_OK width={width} height={height} pid={}",
                                std::process::id()
                            );
                            let _ =
                                send_msg(conn.as_raw_fd(), &reply, &[target.dmabuf.as_raw_fd()]);
                        }
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    // Graceful exit: drops DRM fd and owned framebuffers. The coordinator only
    // releases the keeper after the replacement probe has completed.
    Ok(())
}

// ---------------------------------------------------------------------------
// Probe: fresh replacement process that checks scanout, writeback and whether
// writeback recovers on a later attempt.
// ---------------------------------------------------------------------------

pub fn run_probe_cli(args: &[String]) -> Result<(), String> {
    let _flags = parse_flags(args)?;
    run_probe()
}

fn run_probe() -> Result<(), String> {
    let result = probe_inner();
    match result {
        Ok(fields) => {
            probe_emit(&fields);
            Ok(())
        }
        Err(e) => {
            probe_emit(&format!(
                "PROBE_RESULT scanout_ok=no writeback_ok=no probe_error={}",
                sanitize(&e, 220).replace(' ', "_")
            ));
            Ok(())
        }
    }
}

fn probe_inner() -> Result<String, String> {
    let (node, drm_fd) = open_vkms()?;
    let fd = drm_fd.as_raw_fd();
    let vk = resolve_plan(fd, &node, true)?;
    let width = vk.width;
    let height = vk.height;
    let pitch = vk.pitch;
    if vk.wb_connector.is_none()
        || vk.wb_crtc_id_prop.is_none()
        || vk.wb_fb_prop.is_none()
        || vk.wb_fence_prop.is_none()
    {
        return Err("VKMS writeback connector properties unavailable".to_string());
    }
    let source = create_dumb_fb(fd, width, height, 1, true)?;

    // Scanout-only phase.
    let scanout_token: u64 = 0xABCD_0000_0000_0001;
    let mut crtc_fence: i32 = -1;
    let scanout_commit = {
        let extra_crtc = [(vk.out_fence_prop, (&mut crtc_fence as *mut i32) as u64)];
        let mut req = build_modeset_request(&vk.plan, source.fb, vk.mode_blob, &extra_crtc, &[]);
        req.user_data = scanout_token;
        req.commit(
            fd,
            DRM_MODE_PAGE_FLIP_EVENT | DRM_MODE_ATOMIC_NONBLOCK | DRM_MODE_ATOMIC_ALLOW_MODESET,
        )
    };
    let scanout_commit_ok = scanout_commit.is_ok();
    let mut scanout_flip = false;
    let mut scanout_vblank = false;
    let mut scanout_crtc_fence = false;
    if scanout_commit_ok {
        if let Ok(Some(_)) =
            wait_matching_event(fd, DRM_EVENT_FLIP_COMPLETE, scanout_token, WAIT_EVENT_MS)
        {
            scanout_flip = true;
            let vblank_token = scanout_token ^ 0x5a5a_5a5a_5a5a_5a5a;
            if request_vblank_event_retry(fd, vblank_token).is_ok() {
                if let Ok(Some(_)) =
                    wait_matching_event(fd, DRM_EVENT_VBLANK, vblank_token, WAIT_EVENT_MS)
                {
                    scanout_vblank = true;
                }
            }
        }
        if crtc_fence >= 0 {
            // SAFETY: kernel wrote a fresh owned out-fence descriptor.
            let ofd = unsafe { OwnedFd::from_raw_fd(crtc_fence) };
            scanout_crtc_fence = poll_signaled(ofd.as_raw_fd(), FENCE_WAIT_MS);
            drop(ofd);
        }
    } else if crtc_fence >= 0 {
        // SAFETY: kernel wrote a fresh owned out-fence descriptor even though
        // the caller treats the commit as failed.
        unsafe {
            libc::close(crtc_fence);
        }
    }
    let scanout_ok = scanout_commit_ok && scanout_flip && scanout_vblank && scanout_crtc_fence;
    probe_emit(&format!(
        "scanout commit={} flip={} vblank={} crtc_fence={} scanout_ok={}",
        yesno(scanout_commit_ok),
        yesno(scanout_flip),
        yesno(scanout_vblank),
        yesno(scanout_crtc_fence),
        yesno(scanout_ok)
    ));

    // Capture phase: up to two bounded attempts on fresh writeback targets.
    let mut first = BTreeMap::new();
    let mut second = BTreeMap::new();
    let mut first_target: Option<DmaHeapWbFb> = None;
    for attempt in 1..=2u32 {
        let token: u64 = 0xABCD_0001_0000_0000 | (attempt as u64);
        let target = match create_dmaheap_wb_fb(fd, width, height, pitch) {
            Ok(t) => Some(t),
            Err(e) => {
                let mut map = BTreeMap::new();
                map.insert("commit".to_string(), "no".to_string());
                map.insert("error".to_string(), sanitize(&e, 120).replace(' ', "_"));
                if attempt == 1 {
                    first = map;
                } else {
                    second = map;
                }
                continue;
            }
        };
        let wb_fb_val = target.as_ref().map(|t| t.fb).unwrap_or(0);
        let mut crtc_fence: i32 = -1;
        let mut wb_fence: i32 = -1;
        let commit_res = {
            let extra_crtc = [(vk.out_fence_prop, (&mut crtc_fence as *mut i32) as u64)];
            let mut req =
                build_modeset_request(&vk.plan, source.fb, vk.mode_blob, &extra_crtc, &[]);
            req.add(
                vk.wb_connector.unwrap(),
                vec![
                    (vk.wb_crtc_id_prop.unwrap(), vk.plan.crtc_id as u64),
                    (vk.wb_fb_prop.unwrap(), wb_fb_val as u64),
                    (
                        vk.wb_fence_prop.unwrap(),
                        (&mut wb_fence as *mut i32) as u64,
                    ),
                ],
            );
            req.user_data = token;
            req.commit(
                fd,
                DRM_MODE_PAGE_FLIP_EVENT | DRM_MODE_ATOMIC_NONBLOCK | DRM_MODE_ATOMIC_ALLOW_MODESET,
            )
        };
        let mut map = BTreeMap::new();
        map.insert("fb".to_string(), wb_fb_val.to_string());
        let commit_ok = commit_res.is_ok();
        map.insert("commit".to_string(), yesno(commit_ok).to_string());
        if let Err(e) = &commit_res {
            map.insert(
                "error".to_string(),
                sanitize(&io_err(e), 120).replace(' ', "_"),
            );
        }
        let mut flip = false;
        let mut vblank = false;
        let mut crtc_fence_ok = false;
        let mut wb_fence_ok = false;
        let mut wb_wait_ms = 0u128;
        if commit_ok {
            if let Ok(Some(_)) =
                wait_matching_event(fd, DRM_EVENT_FLIP_COMPLETE, token, WAIT_EVENT_MS)
            {
                flip = true;
                let vblank_token = token ^ 0x5a5a_5a5a_5a5a_5a5a;
                if request_vblank_event_retry(fd, vblank_token).is_ok() {
                    if let Ok(Some(_)) =
                        wait_matching_event(fd, DRM_EVENT_VBLANK, vblank_token, WAIT_EVENT_MS)
                    {
                        vblank = true;
                    }
                }
            }
            if crtc_fence >= 0 {
                // SAFETY: kernel wrote a fresh owned out-fence descriptor.
                let ofd = unsafe { OwnedFd::from_raw_fd(crtc_fence) };
                crtc_fence_ok = poll_signaled(ofd.as_raw_fd(), FENCE_WAIT_MS);
                drop(ofd);
            }
            if wb_fence >= 0 {
                // SAFETY: kernel wrote a fresh owned writeback fence descriptor.
                let ofd = unsafe { OwnedFd::from_raw_fd(wb_fence) };
                let started = Instant::now();
                wb_fence_ok = poll_signaled(ofd.as_raw_fd(), PROBE_WB_WAIT_MS);
                wb_wait_ms = started.elapsed().as_millis();
                drop(ofd);
            }
        } else {
            for fd_raw in [crtc_fence, wb_fence] {
                if fd_raw >= 0 {
                    // SAFETY: descriptor returned by the failed commit ioctl.
                    unsafe {
                        libc::close(fd_raw);
                    }
                }
            }
        }
        map.insert("flip".to_string(), yesno(flip).to_string());
        map.insert("vblank".to_string(), yesno(vblank).to_string());
        map.insert("crtc_fence".to_string(), yesno(crtc_fence_ok).to_string());
        map.insert("wb_fence".to_string(), yesno(wb_fence_ok).to_string());
        map.insert("wb_wait_ms".to_string(), wb_wait_ms.to_string());
        let mut exact_ok = false;
        let mut exact_checked = 0usize;
        let mut exact_error = String::new();
        if commit_ok && flip && vblank && crtc_fence_ok && wb_fence_ok {
            if let Some(t) = target.as_ref() {
                match t._target.verify_frame(1) {
                    Ok(checked) => {
                        exact_ok = true;
                        exact_checked = checked;
                    }
                    Err(e) => {
                        exact_error = sanitize(&e, 160).replace(' ', "_");
                    }
                }
            }
        }
        map.insert("exact".to_string(), yesno(exact_ok).to_string());
        map.insert("checked".to_string(), exact_checked.to_string());
        if !exact_error.is_empty() {
            map.insert("exact_error".to_string(), exact_error);
        }
        let ok = commit_ok && flip && vblank && crtc_fence_ok && wb_fence_ok;
        map.insert("ok".to_string(), yesno(ok).to_string());
        if attempt == 1 {
            if ok {
                first_target = target;
            }
            first = map;
            if ok {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        } else {
            second = map;
        }
    }
    let first_ok = first.get("ok").map(|s| s.as_str()) == Some("yes");
    let second_ok = second.get("ok").map(|s| s.as_str()) == Some("yes");
    let first_exact = first.get("exact").map(|s| s.as_str()) == Some("yes");
    let second_exact = second.get("exact").map(|s| s.as_str()) == Some("yes");
    let writeback_ok = first_ok || second_ok;
    let writeback_exact = (first_ok && first_exact) || (second_ok && second_exact);
    let writeback_checked = if first_ok && first_exact {
        first.get("checked").cloned().unwrap_or_default()
    } else if second_ok && second_exact {
        second.get("checked").cloned().unwrap_or_default()
    } else {
        "0".to_string()
    };
    let recovered_later = if first_ok {
        "na"
    } else if second_ok {
        "yes"
    } else {
        "no"
    };

    // Clean up only on a healthy first capture: no pending writeback job is
    // left behind, so teardown cannot itself enter the failure boundary.
    let mut cleanup = "skipped".to_string();
    if first_ok {
        let mut cleanup_ok = true;
        let mut req = build_modeset_request(&vk.plan, source.fb, vk.mode_blob, &[], &[]);
        req.add(
            vk.wb_connector.unwrap(),
            vec![
                (vk.wb_crtc_id_prop.unwrap(), 0),
                (vk.wb_fb_prop.unwrap(), 0),
            ],
        );
        if req.commit(fd, DRM_MODE_ATOMIC_ALLOW_MODESET).is_err() {
            cleanup_ok = false;
        }
        if let Some(target) = first_target.as_ref() {
            if rmfb(fd, target.fb).is_err() {
                cleanup_ok = false;
            }
            if gem_close(fd, target.handle).is_err() {
                cleanup_ok = false;
            }
        }
        if rmfb(fd, source.fb).is_err() {
            cleanup_ok = false;
        }
        if destroy_dumb(fd, source.dumb.handle).is_err() {
            cleanup_ok = false;
        }
        cleanup = if cleanup_ok {
            "ok".to_string()
        } else {
            "partial".to_string()
        };
    }
    let mut fields = BTreeMap::new();
    fields.insert("scanout_ok".to_string(), yesno(scanout_ok).to_string());
    fields.insert(
        "scanout_commit".to_string(),
        yesno(scanout_commit_ok).to_string(),
    );
    fields.insert("scanout_flip".to_string(), yesno(scanout_flip).to_string());
    fields.insert(
        "scanout_vblank".to_string(),
        yesno(scanout_vblank).to_string(),
    );
    fields.insert(
        "scanout_crtc_fence".to_string(),
        yesno(scanout_crtc_fence).to_string(),
    );
    for (k, v) in &first {
        fields.insert(format!("capture1_{k}"), v.clone());
    }
    for (k, v) in &second {
        fields.insert(format!("capture2_{k}"), v.clone());
    }
    fields.insert("writeback_ok".to_string(), yesno(writeback_ok).to_string());
    fields.insert(
        "writeback_exact".to_string(),
        yesno(writeback_exact).to_string(),
    );
    fields.insert("writeback_checked".to_string(), writeback_checked);
    fields.insert(
        "capture_retry".to_string(),
        yesno(!second.is_empty()).to_string(),
    );
    fields.insert(
        "writeback_recovered_later".to_string(),
        recovered_later.to_string(),
    );
    fields.insert("cleanup".to_string(), cleanup);
    let mut out = String::from("PROBE_RESULT");
    for (k, v) in fields {
        out.push_str(&format!(" {k}={v}"));
    }
    Ok(out)
}

fn yesno(v: bool) -> &'static str {
    if v {
        "yes"
    } else {
        "no"
    }
}

// ---------------------------------------------------------------------------
// Coordinator: one case per guest boot
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn run_case_coordinator(cfg: &WbCrashConfig) -> Result<(), String> {
    let case_start = Instant::now();
    let deadline = case_start + Duration::from_secs(cfg.max_seconds);
    let drm_fds = self_drm_fds();
    if !drm_fds.is_empty() {
        return Err(format!(
            "coordinator unexpectedly holds DRM descriptors: {}",
            drm_fds.join(",")
        ));
    }
    emit(
        "case_start",
        &format!(
            "case={} point={} action={} source_owner={} wb_owner={} wb_target={} holder_fd={} expect_healthy={} max_seconds={} coordinator_drm_fds=none scope=synthetic-guest-vkms not-physical-gpu not-R2 not-R3",
            cfg.case_id,
            cfg.point.name(),
            cfg.action.name(),
            cfg.source_owner.name(),
            cfg.wb_owner.name(),
            cfg.wb_target.name(),
            u8::from(cfg.holder_fd),
            u8::from(cfg.expect_healthy),
            cfg.max_seconds
        ),
    );
    let loglevel = set_console_loglevel();
    let tainted_before = read_tainted();
    let (klog_before_text, klog_before_mode) = read_klog();
    let before = summarize_klog(&klog_before_text);
    emit(
        "baseline",
        &format!(
            "tainted={} tainted_die={} fault_markers={} warnings={} klog_bytes={} klog_mode=[{}] console_loglevel=[{}]",
            sanitize(&tainted_before, 20),
            u8::from(tainted_die(&tainted_before)),
            before.markers,
            before.warnings,
            klog_before_text.len(),
            sanitize(&klog_before_mode, 140),
            sanitize(&loglevel, 100)
        ),
    );

    let run_dir = std::env::temp_dir().join(format!(
        "pikes-wb-crash-{}-{}",
        std::process::id(),
        cfg.case_id
    ));
    let _ = fs::remove_dir_all(&run_dir);
    fs::create_dir_all(&run_dir).map_err(|e| format!("create run dir: {e}"))?;
    let keeper_ready = run_dir.join("keeper-ready");
    let keeper_release = run_dir.join("keeper-release");
    let holder_sock = run_dir.join("keeper-target.sock");
    let _ = fs::remove_file(&keeper_ready);
    let _ = fs::remove_file(&keeper_release);
    let need_keeper =
        cfg.source_owner == FbOwner::Keeper || cfg.wb_owner == WbOwner::Keeper || cfg.holder_fd;
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;

    let mut actor_cmd = Command::new(&exe);
    actor_cmd
        .arg("drm-wb-actor")
        .arg("--point")
        .arg(cfg.point.name())
        .arg("--action")
        .arg(cfg.action.name())
        .arg("--source-owner")
        .arg(cfg.source_owner.name())
        .arg("--wb-owner")
        .arg(cfg.wb_owner.name())
        .arg("--wb-target")
        .arg(cfg.wb_target.name())
        .arg("--holder-fd")
        .arg(u8::from(cfg.holder_fd).to_string())
        .arg("--need-keeper")
        .arg(u8::from(need_keeper).to_string())
        .arg("--keeper-ready")
        .arg(&keeper_ready)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    let mut actor = LineProc::spawn(actor_cmd, "actor")?;
    let actor_pid = actor.pid();
    emit(
        "actor_spawn",
        &format!(
            "case={} actor_pid={actor_pid} keeper_needed={}",
            cfg.case_id,
            u8::from(need_keeper)
        ),
    );

    // Wait for the actor to acquire master (so any keeper opens as non-master).
    let master_line = actor.wait_line(deadline, |l| l.contains("stage=master_ready"))?;
    let master_fields = parse_fields(&master_line);
    let width = master_fields
        .get("width")
        .cloned()
        .unwrap_or_else(|| "0".to_string());
    let height = master_fields
        .get("height")
        .cloned()
        .unwrap_or_else(|| "0".to_string());

    let mut keeper: Option<LineProc> = None;
    if need_keeper {
        let mut keeper_cmd = Command::new(&exe);
        keeper_cmd
            .arg("drm-wb-keeper")
            .arg("--ready")
            .arg(&keeper_ready)
            .arg("--release")
            .arg(&keeper_release)
            .arg("--sock")
            .arg(&holder_sock)
            .arg("--owns-source")
            .arg(u8::from(cfg.source_owner == FbOwner::Keeper).to_string())
            .arg("--owns-wb")
            .arg(u8::from(cfg.wb_owner == WbOwner::Keeper && !cfg.holder_fd).to_string())
            .arg("--provide-target")
            .arg(u8::from(cfg.holder_fd).to_string())
            .arg("--width")
            .arg(&width)
            .arg("--height")
            .arg(&height)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        let kp = LineProc::spawn(keeper_cmd, "keeper")?;
        let keeper_pid = kp.pid();
        keeper = Some(kp);
        emit(
            "keeper_spawn",
            &format!(
                "case={} keeper_pid={keeper_pid} owns_source={} owns_wb={} provide_target={} holder_fd=yes",
                cfg.case_id,
                u8::from(cfg.source_owner == FbOwner::Keeper),
                u8::from(cfg.wb_owner == WbOwner::Keeper && !cfg.holder_fd),
                u8::from(cfg.holder_fd)
            ),
        );
        match wait_path(
            &keeper_ready,
            KEEPER_WAIT.min(deadline.saturating_duration_since(Instant::now())),
            "keeper ready",
        ) {
            Ok(()) => {}
            Err(e) => {
                actor.kill_and_reap();
                if let Some(k) = keeper.as_mut() {
                    k.kill_and_reap();
                }
                emit(
                    "case_result",
                    &format!(
                        "case={} verdict=FAIL reason=keeper_setup_timeout detail={}",
                        cfg.case_id,
                        sanitize(&e, 160).replace(' ', "_")
                    ),
                );
                return Err(format!("case {} keeper ready: {e}", cfg.case_id));
            }
        }
    }

    // Wait for the actor to reach the selected failure point.
    let point_deadline = deadline.min(Instant::now() + ACTOR_POINT_TIMEOUT);
    let at_point_line = match actor.wait_line(point_deadline, |l| l.contains("stage=at_point")) {
        Ok(line) => line,
        Err(e) => {
            actor.kill_and_reap();
            if let Some(k) = keeper.as_mut() {
                let _ = fs::write(&keeper_release, "release\n");
                k.kill_and_reap();
            }
            emit(
                "case_result",
                &format!(
                    "case={} verdict=FAIL reason=actor_did_not_reach_point detail={}",
                    cfg.case_id,
                    sanitize(&e, 300).replace(' ', "_")
                ),
            );
            let _ = fs::remove_dir_all(&run_dir);
            return Err(format!("case {} actor point: {e}", cfg.case_id));
        }
    };
    let at_point_fields = parse_fields(&at_point_line);
    emit(
        "actor_point",
        &format!(
            "case={} actor_pid={actor_pid} point={} flip_ok={} vblank_ok={} wb_fence_signaled_before_fail={} crtc_fence_signaled_before_fail={} wb_fence_present={} pending_confirmed={} since_commit_us={}",
            cfg.case_id,
            cfg.point.name(),
            at_point_fields.get("flip_ok").map(|s| s.as_str()).unwrap_or("na"),
            at_point_fields.get("vblank_ok").map(|s| s.as_str()).unwrap_or("na"),
            at_point_fields.get("wb_fence_signaled").map(|s| s.as_str()).unwrap_or("na"),
            at_point_fields.get("crtc_fence_signaled").map(|s| s.as_str()).unwrap_or("na"),
            at_point_fields.get("wb_fence_present").map(|s| s.as_str()).unwrap_or("0"),
            at_point_fields.get("pending_confirmed").map(|s| s.as_str()).unwrap_or("no"),
            at_point_fields.get("since_commit_us").map(|s| s.as_str()).unwrap_or("0"),
        ),
    );

    let sigkill_actions = matches!(cfg.action, Action::Sigkill | Action::DisableWbSigkill);
    let actor_status: ExitStatus = if sigkill_actions {
        let kill_deadline = deadline.min(Instant::now() + ACTOR_POINT_TIMEOUT);
        if let Err(e) = actor.wait_line(kill_deadline, |l| l.contains("stage=awaiting_kill")) {
            actor.kill_and_reap();
            if let Some(k) = keeper.as_mut() {
                let _ = fs::write(&keeper_release, "release\n");
                k.kill_and_reap();
            }
            emit(
                "case_result",
                &format!(
                    "case={} verdict=FAIL reason=actor_did_not_reach_kill_point detail={}",
                    cfg.case_id,
                    sanitize(&e, 300).replace(' ', "_")
                ),
            );
            let _ = fs::remove_dir_all(&run_dir);
            return Err(format!("case {} actor kill point: {e}", cfg.case_id));
        }
        actor.sigkill();
        match actor.wait_exit(Instant::now() + KILL_WAIT) {
            Ok(st) => st,
            Err(e) => {
                actor.kill_and_reap();
                if let Some(k) = keeper.as_mut() {
                    let _ = fs::write(&keeper_release, "release\n");
                    k.kill_and_reap();
                }
                emit(
                    "case_result",
                    &format!(
                        "case={} verdict=FAIL reason=actor_reap_timeout detail={}",
                        cfg.case_id,
                        sanitize(&e, 300).replace(' ', "_")
                    ),
                );
                let _ = fs::remove_dir_all(&run_dir);
                return Err(format!("case {} actor reap: {e}", cfg.case_id));
            }
        }
    } else {
        match actor.wait_exit(deadline.min(Instant::now() + ACTOR_POINT_TIMEOUT)) {
            Ok(st) => st,
            Err(e) => {
                actor.kill_and_reap();
                if let Some(k) = keeper.as_mut() {
                    let _ = fs::write(&keeper_release, "release\n");
                    k.kill_and_reap();
                }
                emit(
                    "case_result",
                    &format!(
                        "case={} verdict=FAIL reason=actor_exit_timeout detail={}",
                        cfg.case_id,
                        sanitize(&e, 300).replace(' ', "_")
                    ),
                );
                let _ = fs::remove_dir_all(&run_dir);
                return Err(format!("case {} actor exit: {e}", cfg.case_id));
            }
        }
    };
    let mut actor_fields = BTreeMap::new();
    merge_line_fields(&actor.lines, "ACTOR ", &mut actor_fields);
    let actor_exit = if let Some(sig) = actor_status.signal() {
        format!("signal:{sig}")
    } else {
        format!("code:{}", actor_status.code().unwrap_or(-1))
    };
    let actor_ok = if sigkill_actions {
        actor_status.signal() == Some(libc::SIGKILL)
    } else {
        actor_status.code() == Some(0)
    };
    if !actor_ok {
        if let Some(k) = keeper.as_mut() {
            let _ = fs::write(&keeper_release, "release\n");
            k.kill_and_reap();
        }
        let reason = format!(
            "actor_exit_unexpected ({actor_exit}) lines=[{}]",
            summarize_lines(&actor.lines)
        );
        emit(
            "case_result",
            &format!(
                "case={} verdict=FAIL reason=actor_exit_unexpected actor_exit={actor_exit} detail={}",
                cfg.case_id,
                sanitize(&reason, 300).replace(' ', "_")
            ),
        );
        let _ = fs::remove_dir_all(&run_dir);
        return Err(format!("case {}: {reason}", cfg.case_id));
    }
    // Give deferred DRM file cleanup / workqueue traces a bounded moment to run.
    std::thread::sleep(Duration::from_millis(100));

    let tainted_post_actor = read_tainted();
    let (klog_post_actor_text, _) = read_klog();
    let post_actor = summarize_klog(&klog_post_actor_text);
    let actor_oops = post_actor.markers > before.markers;
    emit(
        "post_actor",
        &format!(
            "case={} actor_exit={actor_exit} oops_observed={} vkms_composer_worker={} tainted={} tainted_die={} fault_markers_delta={} warnings_delta={} disable_wb={} drain={}",
            cfg.case_id,
            yesno(actor_oops),
            u8::from(post_actor.vkms_worker),
            sanitize(&tainted_post_actor, 20),
            u8::from(tainted_die(&tainted_post_actor)),
            post_actor.markers.saturating_sub(before.markers),
            post_actor.warnings.saturating_sub(before.warnings),
            actor_fields.get("result").map(|s| s.as_str()).unwrap_or("na"),
            actor_fields.get("drained").map(|s| s.as_str()).unwrap_or("na"),
        ),
    );

    // Replacement probe process.
    let mut probe_cmd = Command::new(&exe);
    probe_cmd
        .arg("drm-wb-probe")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    let probe_deadline = deadline.min(Instant::now() + PROBE_TIMEOUT);
    let mut probe_unresponsive = false;
    let mut probe_result_fields: BTreeMap<String, String> = BTreeMap::new();
    let mut probe_exit = "not_run".to_string();
    let mut probe_spawn_error: Option<String> = None;
    let mut probe_missing: Option<String> = None;
    match LineProc::spawn(probe_cmd, "probe") {
        Ok(mut probe) => match probe.wait_line(probe_deadline, |l| l.contains("PROBE_RESULT")) {
            Ok(line) => {
                probe_result_fields = parse_fields(&line);
                if let Ok(st) = probe.wait_exit(Instant::now() + Duration::from_secs(2)) {
                    probe_exit = exit_label(&st);
                } else {
                    probe.kill_and_reap();
                    probe_exit = "reaped".to_string();
                }
            }
            Err(e) => {
                let exited = probe.child.try_wait().ok().flatten();
                if exited.is_none() {
                    probe_unresponsive = true;
                    probe.kill_and_reap();
                    probe_exit = "timeout_killed".to_string();
                } else {
                    probe_exit = exited
                        .map(|s| exit_label(&s))
                        .unwrap_or_else(|| "unknown".to_string());
                    // The probe process died without emitting PROBE_RESULT (for
                    // example the kernel faulted its task). That is an observed
                    // outcome of the experiment, not a harness failure.
                    probe_missing = Some(format!(
                        "probe_no_result: {}; lines=[{}]",
                        sanitize(&e, 160),
                        summarize_lines(&probe.lines)
                    ));
                }
            }
        },
        Err(e) => probe_spawn_error = Some(format!("probe_spawn_failed: {e}")),
    }
    emit(
        "case_probe",
        &format!(
            "case={} probe_exit={probe_exit} probe_unresponsive={} probe_error={} {}",
            cfg.case_id,
            u8::from(probe_unresponsive),
            probe_spawn_error
                .as_deref()
                .or(probe_missing.as_deref())
                .map(|e| sanitize(e, 220).replace(' ', "_"))
                .unwrap_or_else(|| "none".to_string()),
            probe_result_fields
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join(" ")
        ),
    );

    // Release the keeper after the probe so held resources stay alive across
    // the actor death and the replacement probe.
    let keeper_exit = if let Some(k) = keeper.as_mut() {
        let _ = fs::write(&keeper_release, "release\n");
        match k.wait_exit(Instant::now() + KEEPER_RELEASE_WAIT) {
            Ok(st) => exit_label(&st),
            Err(e) => {
                k.kill_and_reap();
                format!("timeout_killed({})", sanitize(&e, 80))
            }
        }
    } else {
        "none".to_string()
    };
    std::thread::sleep(Duration::from_millis(50));

    let tainted_after = read_tainted();
    let (klog_after_text, _) = read_klog();
    let after = summarize_klog(&klog_after_text);
    let new_markers = after.markers.saturating_sub(before.markers);
    let oops_observed =
        new_markers > 0 || (tainted_die(&tainted_after) && !tainted_die(&tainted_before));
    let new_vkms_worker = after.vkms_worker && !before.vkms_worker;
    let new_compose = after.compose && !before.compose;
    let panic_observed = after.panic && !before.panic;
    let function = if new_vkms_worker {
        "vkms_composer_worker"
    } else if new_compose {
        "compose_active_planes"
    } else if panic_observed {
        "kernel_panic"
    } else if new_markers > 0 {
        "other_kernel_oops"
    } else {
        "none"
    };
    let new_warnings = after.warnings.saturating_sub(before.warnings);
    emit(
        "oops_evidence",
        &format!(
            "case={} oops_observed={} oops_function={function} vkms_composer_worker={} kernel_panic={} tainted_before={} tainted_after={} tainted_die_after={} fault_markers_before={} fault_markers_after={} fault_markers_delta={new_markers} warnings_delta={new_warnings} rip=[{}] functions=[{}]",
            cfg.case_id,
            yesno(oops_observed),
            u8::from(after.vkms_worker),
            u8::from(panic_observed),
            sanitize(&tainted_before, 20),
            sanitize(&tainted_after, 20),
            u8::from(tainted_die(&tainted_after)),
            before.markers,
            after.markers,
            sanitize(&after.rip, 200),
            after.functions.join(",")
        ),
    );
    if oops_observed {
        for line in &after.excerpt {
            emit("oops_excerpt", line);
        }
        if !after.warning_line.is_empty() && new_warnings == 0 {
            emit("warn_excerpt", &after.warning_line);
        }
    }

    let scanout_ok = probe_result_fields
        .get("scanout_ok")
        .map(|v| v == "yes")
        .unwrap_or(false);
    let writeback_ok = probe_result_fields
        .get("writeback_ok")
        .map(|v| v == "yes")
        .unwrap_or(false);
    if let Some(err) = probe_spawn_error.as_ref() {
        if let Some(k) = keeper.as_mut() {
            k.kill_and_reap();
        }
        emit(
            "case_result",
            &format!(
                "case={} verdict=FAIL reason={}",
                cfg.case_id,
                sanitize(err, 300).replace(' ', "_")
            ),
        );
        let _ = fs::remove_dir_all(&run_dir);
        return Err(format!("case {} probe spawn failed: {err}", cfg.case_id));
    }

    let writeback_exact = probe_result_fields
        .get("writeback_exact")
        .map(|v| v == "yes")
        .unwrap_or(false);
    let writeback_checked = probe_result_fields
        .get("writeback_checked")
        .cloned()
        .unwrap_or_else(|| "0".to_string());
    let actor_pending_confirmed = at_point_fields
        .get("pending_confirmed")
        .cloned()
        .unwrap_or_else(|| "no".to_string());
    let taint_die_new = tainted_die(&tainted_after) && !tainted_die(&tainted_before);
    if cfg.expect_healthy {
        let mut violations: Vec<String> = Vec::new();
        if !scanout_ok {
            violations.push("scanout_not_ok".to_string());
        }
        if !writeback_ok {
            violations.push("writeback_wedged_or_failed".to_string());
        }
        if !writeback_exact {
            violations.push("writeback_not_exact".to_string());
        }
        if oops_observed || panic_observed || new_warnings > 0 || taint_die_new {
            violations.push(format!(
                "kernel_fault oops={} panic={} warnings_delta={} taint_die_new={}",
                yesno(oops_observed),
                yesno(panic_observed),
                new_warnings,
                yesno(taint_die_new)
            ));
        }
        let pending_required = matches!(
            cfg.point,
            Point::Immediate | Point::AfterFlip | Point::PendingJob
        );
        if pending_required && actor_pending_confirmed != "yes" {
            violations.push(format!(
                "writeback_not_pending_at_kill pending_confirmed={actor_pending_confirmed} wb_fence={}",
                at_point_fields
                    .get("wb_fence_signaled")
                    .map(|s| s.as_str())
                    .unwrap_or("na")
            ));
        }
        if !violations.is_empty() {
            let detail = violations.join("+").replace(' ', "_");
            emit(
                "case_result",
                &format!(
                    "case={} verdict=FAIL reason=keeper_expected_healthy_violated detail={} point={} action={} source_owner={} wb_owner={} wb_target={} holder_fd={} expect_healthy=1 actor_exit={actor_exit} actor_pending_confirmed={actor_pending_confirmed} scanout_ok={} writeback_ok={} writeback_exact={} writeback_checked={writeback_checked} oops_observed={} oops_function={function} vkms_composer_worker={} kernel_panic={} warnings_delta={new_warnings} tainted_before={} tainted_after={}",
                    cfg.case_id,
                    sanitize(&detail, 360),
                    cfg.point.name(),
                    cfg.action.name(),
                    cfg.source_owner.name(),
                    cfg.wb_owner.name(),
                    cfg.wb_target.name(),
                    u8::from(cfg.holder_fd),
                    yesno(scanout_ok),
                    yesno(writeback_ok),
                    yesno(writeback_exact),
                    yesno(oops_observed),
                    u8::from(new_vkms_worker),
                    u8::from(panic_observed),
                    sanitize(&tainted_before, 20),
                    sanitize(&tainted_after, 20),
                ),
            );
            let _ = fs::remove_dir_all(&run_dir);
            return Err(format!(
                "case {} expected healthy but observed: {detail}",
                cfg.case_id
            ));
        }
    }

    let mut fields: BTreeMap<String, String> = BTreeMap::new();
    let f = &mut fields;
    f.insert("case".into(), cfg.case_id.clone());
    f.insert("point".into(), cfg.point.name().into());
    f.insert("action".into(), cfg.action.name().into());
    f.insert("source_owner".into(), cfg.source_owner.name().into());
    f.insert("wb_owner".into(), cfg.wb_owner.name().into());
    f.insert("wb_target".into(), cfg.wb_target.name().into());
    f.insert("holder_fd".into(), u8::from(cfg.holder_fd).to_string());
    f.insert(
        "expect_healthy".into(),
        u8::from(cfg.expect_healthy).to_string(),
    );
    f.insert(
        "actor_pending_confirmed".into(),
        actor_pending_confirmed.clone(),
    );
    f.insert("writeback_exact".into(), yesno(writeback_exact).into());
    f.insert("writeback_checked".into(), writeback_checked.clone());
    f.insert("actor_exit".into(), actor_exit);
    f.insert("keeper_exit".into(), keeper_exit);
    for key in [
        "flip_ok",
        "vblank_ok",
        "wb_fence_signaled",
        "crtc_fence_signaled",
        "wb_fence_present",
        "since_commit_us",
        "result",
        "drained",
        "drain_ms",
    ] {
        if let Some(v) = at_point_fields.get(key).or_else(|| actor_fields.get(key)) {
            f.insert(key.into(), v.clone());
        }
    }
    f.insert("oops_observed".into(), yesno(oops_observed).into());
    f.insert("oops_function".into(), function.into());
    f.insert(
        "vkms_composer_worker".into(),
        u8::from(new_vkms_worker).to_string(),
    );
    f.insert("kernel_panic".into(), u8::from(panic_observed).to_string());
    f.insert("oops_fault_markers".into(), new_markers.to_string());
    f.insert("warnings_delta".into(), new_warnings.to_string());
    f.insert(
        "probe_unresponsive".into(),
        u8::from(probe_unresponsive).to_string(),
    );
    f.insert("scanout_ok".into(), yesno(scanout_ok).into());
    f.insert("writeback_ok".into(), yesno(writeback_ok).into());
    f.insert(
        "probe_reported".into(),
        yesno(!probe_result_fields.is_empty()).into(),
    );
    if let Some(missing) = probe_missing.as_ref() {
        f.insert(
            "probe_missing".into(),
            sanitize(missing, 320).replace(' ', "_"),
        );
    }
    for (k, v) in &probe_result_fields {
        f.insert(k.clone(), v.clone());
    }
    let case_ms = case_start.elapsed().as_millis() as u64;
    f.insert("case_ms".into(), case_ms.to_string());

    let result_value = format!(
        "case={} verdict=PASS point={} action={} source_owner={} wb_owner={} wb_target={} holder_fd={} expect_healthy={} actor_exit={} actor_pending_confirmed={actor_pending_confirmed} actor_wb_fence_pre_fail={} actor_crtc_fence_pre_fail={} actor_flip_ok={} actor_vblank_ok={} actor_disable_wb={} actor_drain={} actor_drain_ms={} keeper_exit={} oops_observed={} oops_function={} vkms_composer_worker={} kernel_panic={} oops_fault_markers={} warnings_delta={} tainted_before={} tainted_after={} scanout_ok={} writeback_ok={} writeback_exact={} writeback_checked={writeback_checked} capture1_ok={} capture2_ok={} writeback_recovered_later={} probe_unresponsive={} probe_reported={} probe_exit={} probe_missing={} case_ms={} scope=synthetic-guest-vkms observed-not-hidden not-physical-gpu not-R2 not-R3",
        cfg.case_id,
        cfg.point.name(),
        cfg.action.name(),
        cfg.source_owner.name(),
        cfg.wb_owner.name(),
        cfg.wb_target.name(),
        u8::from(cfg.holder_fd),
        u8::from(cfg.expect_healthy),
        f.get("actor_exit").map(|s| s.as_str()).unwrap_or("?"),
        f.get("wb_fence_signaled").map(|s| s.as_str()).unwrap_or("na"),
        f.get("crtc_fence_signaled").map(|s| s.as_str()).unwrap_or("na"),
        f.get("flip_ok").map(|s| s.as_str()).unwrap_or("na"),
        f.get("vblank_ok").map(|s| s.as_str()).unwrap_or("na"),
        f.get("result").map(|s| s.as_str()).unwrap_or("na"),
        f.get("drained").map(|s| s.as_str()).unwrap_or("na"),
        f.get("drain_ms").map(|s| s.as_str()).unwrap_or("na"),
        f.get("keeper_exit").map(|s| s.as_str()).unwrap_or("none"),
        yesno(oops_observed),
        function,
        u8::from(new_vkms_worker),
        u8::from(panic_observed),
        new_markers,
        new_warnings,
        sanitize(&tainted_before, 20),
        sanitize(&tainted_after, 20),
        yesno(scanout_ok),
        yesno(writeback_ok),
        yesno(writeback_exact),
        f.get("capture1_ok").map(|s| s.as_str()).unwrap_or("na"),
        f.get("capture2_ok").map(|s| s.as_str()).unwrap_or("na"),
        f.get("writeback_recovered_later").map(|s| s.as_str()).unwrap_or("na"),
        u8::from(probe_unresponsive),
        yesno(!probe_result_fields.is_empty()),
        probe_exit,
        f.get("probe_missing").map(|s| s.as_str()).unwrap_or("none"),
        case_ms,
    );
    emit("case_result", &result_value);
    let _ = fs::remove_dir_all(&run_dir);
    Ok(())
}

fn exit_label(status: &ExitStatus) -> String {
    if let Some(sig) = status.signal() {
        format!("signal:{sig}")
    } else {
        format!("code:{}", status.code().unwrap_or(-1))
    }
}

/// Run one staged writeback-crash case selected by `mode=wb-crash`.
pub fn run_case(cfg: WbCrashConfig) -> Result<(), String> {
    match run_case_coordinator(&cfg) {
        Ok(()) => {
            emit(
                "result",
                &format!(
                    "PASS case={} point={} action={} scope=synthetic/guest-vkms/writeback-crash-boundary not-physical-GPU not-R2 not-R3",
                    cfg.case_id,
                    cfg.point.name(),
                    cfg.action.name()
                ),
            );
            Ok(())
        }
        Err(e) => {
            emit(
                "result",
                &format!(
                    "FAIL case={} reason={}",
                    cfg.case_id,
                    sanitize(&e, 400).replace(' ', "_")
                ),
            );
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wb_crash_staged_config_and_rejects_unknowns() {
        let cfg = parse_staged_config(
            "mode=wb-crash\ncase=capture_immediate_sigkill\npoint=immediate\naction=sigkill\nsource_owner=actor\nwb_owner=actor\nwb_target=dma_heap\nholder_fd=0\nmax_seconds=60\n",
        )
        .expect("parse")
        .expect("selected");
        assert_eq!(cfg.case_id, "capture_immediate_sigkill");
        assert_eq!(cfg.point, Point::Immediate);
        assert_eq!(cfg.action, Action::Sigkill);
        assert_eq!(cfg.wb_target, TargetKind::DmaHeap);
        assert!(!cfg.holder_fd);
        assert!(parse_staged_config("mode=session-court\nseed=1\n")
            .expect("parse")
            .is_none());
        assert!(parse_staged_config("mode=wb-crash\npoint=bogus\n").is_err());
        assert!(
            parse_staged_config("mode=wb-crash\naction=disable_wb_sigkill\nwb_owner=none\n")
                .is_err()
        );
        assert!(parse_staged_config("mode=wb-crash\nmax_seconds=0\n").is_err());
        let keeper = parse_staged_config(
            "mode=wb-crash\ncase=keeper_source_pending_job_sigkill\npoint=pending_job\naction=sigkill\nsource_owner=keeper\nwb_owner=actor\nwb_target=dma_heap\nholder_fd=0\nexpect_healthy=1\nmax_seconds=60\n",
        )
        .expect("parse")
        .expect("selected");
        assert_eq!(keeper.point, Point::PendingJob);
        assert_eq!(keeper.source_owner, FbOwner::Keeper);
        assert!(keeper.expect_healthy);
        assert!(parse_staged_config("mode=wb-crash\nexpect_healthy=2\n").is_err());
        assert!(parse_staged_config("mode=wb-crash\nexpect_healthy=1\nwb_owner=none\n").is_err());
    }

    #[test]
    fn parses_and_classifies_klog_fault_lines() {
        let text = "[ 1.0] BUG: unable to handle page fault for address: ffff0000\n\
[ 1.1] Oops: 0000 [#1] PREEMPT SMP\n\
[ 1.1] RIP: 0010:vkms_composer_worker+0x168/0x250 [vkms]\n\
[ 1.1] Call Trace:\n\
[ 1.1]  vkms_composer_worker+0x168/0x250 [vkms]\n\
[ 1.1] ---[ end trace 0000000000000000 ]---\n";
        let s = summarize_klog(text);
        assert_eq!(s.markers, 2);
        assert!(s.vkms_worker);
        assert_eq!(oops_function(&s), "vkms_composer_worker");
        assert!(!s.panic);
        assert_eq!(s.excerpt.len(), 6);
        assert_eq!(
            oops_function(&summarize_klog("[ 2.0] Kernel panic - not syncing: foo\n")),
            "kernel_panic"
        );
        assert_eq!(oops_function(&summarize_klog("quiet boot\n")), "none");
    }
}
