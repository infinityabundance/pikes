//! Integrated guest session court coordinator (`drm-session-court`).
//!
//! Compiled only with the non-default `drm-session-court` feature and executed
//! inside the disposable QEMU TCG guest. The joined path is:
//!
//!   real Wayland client process -> persistent production Pikes authority ->
//!   authority-spawned replaceable guest presentation worker (production
//!   worker IPC/supervision, copy snapshot transport) -> VKMS atomic scanout ->
//!   independent writeback oracle process.
//!
//! The coordinator holds no DRM descriptor or master. It spawns the production
//! authority, a separate real Wayland client fixture and a separate oracle
//! process, drives seeded recoveries across presentation boundaries, injects
//! deterministic faults through the authority control socket and kills the
//! real worker with SIGKILL, then verifies restored and new frames through the
//! oracle's kernel-written pages. All evidence is synthetic/virtual-kernel
//! (VKMS in QEMU TCG); no physical GPU, seat/logind, lock or R2/R3 claim is
//! made.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use super::drm_court::{recv_msg, sanitize, send_msg};
use super::drm_probe::{io_err, poll_fd};
use crate::ctl;

pub(crate) const PREFIX: &str = "PIKES-DRM-SESSION";
const FAULT_ENV: &str = "PIKES_DRM_SESSION_FAULT";
pub const DEFAULT_SEED: u64 = 20261225;
pub const DEFAULT_COUNT: u32 = 16;
pub const DEFAULT_MAX_SECONDS: u64 = 180;
const MAX_COUNT: u32 = 256;
const MAX_MAX_SECONDS: u64 = 300;

pub(crate) const COURT_WIDTH: u32 = 640;
pub(crate) const COURT_HEIGHT: u32 = 480;
const CLIENT_WIDTH: u32 = 160;
const CLIENT_HEIGHT: u32 = 120;
const STAGES: [&str; 5] = ["idle", "submit", "after_flip", "retiring", "handoff"];
const KEEPER_STAGES: [&str; 3] = ["capture_submit", "capture_after_flip", "capture_at_vblank"];
const FAULT_SCHEDULE: [&str; 3] = [
    "before_completion_duplicate",
    "before_completion_stale_epoch",
    "before_completion_stale_seq",
];
const AUTHORITY_STALL_MS: u64 = 30_000;
const MAX_AUTHORITY_FD_GROWTH: usize = 48;
const MAX_AUTHORITY_RSS_GROWTH_KIB: i64 = 131_072;

#[derive(Clone, Copy, Debug)]
pub struct CourtConfig {
    pub seed: u64,
    pub count: u32,
    pub max_seconds: u64,
    pub fault_matrix: bool,
    pub keeper_pending: bool,
}

impl Default for CourtConfig {
    fn default() -> Self {
        Self {
            seed: DEFAULT_SEED,
            count: DEFAULT_COUNT,
            max_seconds: DEFAULT_MAX_SECONDS,
            fault_matrix: false,
            keeper_pending: false,
        }
    }
}

fn stage_for(cfg: CourtConfig, cycle: u32) -> &'static str {
    if cfg.keeper_pending {
        KEEPER_STAGES[((cfg.seed.wrapping_add(cycle as u64)) % KEEPER_STAGES.len() as u64) as usize]
    } else {
        STAGES[((cfg.seed.wrapping_add(cycle as u64)) % STAGES.len() as u64) as usize]
    }
}

fn emit(key: &str, value: &str) {
    println!("{PREFIX}: {key}={}", sanitize(value, 900));
    let _ = io::stdout().flush();
}

// ---------------------------------------------------------------------------
// Bounded SOCK_SEQPACKET listener/connect helpers for the oracle endpoint
// ---------------------------------------------------------------------------

fn sockaddr_un(path: &Path) -> Result<libc::sockaddr_un, String> {
    use std::os::unix::ffi::OsStrExt;
    let bytes = path.as_os_str().as_bytes();
    if bytes.is_empty() || bytes.len() >= 108 {
        return Err(format!(
            "unix socket path out of bounds: {}",
            path.display()
        ));
    }
    // SAFETY: sockaddr_un is a plain C struct; zero is a valid initial state.
    let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
    for (i, b) in bytes.iter().enumerate() {
        addr.sun_path[i] = *b as libc::c_char;
    }
    Ok(addr)
}

pub(crate) fn seqpacket_bind(path: &Path) -> Result<OwnedFd, String> {
    let _ = fs::remove_file(path);
    let addr = sockaddr_un(path)?;
    let len = std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t;
    // SAFETY: socket() returns a fresh descriptor or -1.
    let fd = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, 0) };
    if fd < 0 {
        return Err(format!(
            "oracle socket: {}",
            io_err(&io::Error::last_os_error())
        ));
    }
    // SAFETY: fd is a fresh owned descriptor.
    let owned = unsafe { OwnedFd::from_raw_fd(fd) };
    // SAFETY: addr is a valid sockaddr_un for len bytes; path is NUL terminated.
    let rc = unsafe {
        libc::bind(
            owned.as_raw_fd(),
            (&addr as *const libc::sockaddr_un).cast::<libc::sockaddr>(),
            len,
        )
    };
    if rc != 0 {
        return Err(format!(
            "bind {}: {}",
            path.display(),
            io_err(&io::Error::last_os_error())
        ));
    }
    // SAFETY: valid listening socket descriptor.
    let rc = unsafe { libc::listen(owned.as_raw_fd(), 8) };
    if rc != 0 {
        return Err(format!(
            "listen {}: {}",
            path.display(),
            io_err(&io::Error::last_os_error())
        ));
    }
    Ok(owned)
}

pub(crate) fn seqpacket_connect(path: &Path) -> Result<OwnedFd, String> {
    let addr = sockaddr_un(path)?;
    let len = std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t;
    // SAFETY: socket() returns a fresh descriptor or -1.
    let fd = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, 0) };
    if fd < 0 {
        return Err(format!(
            "connect socket: {}",
            io_err(&io::Error::last_os_error())
        ));
    }
    // SAFETY: fd is a fresh owned descriptor.
    let owned = unsafe { OwnedFd::from_raw_fd(fd) };
    // SAFETY: addr is a valid sockaddr_un for len bytes.
    let rc = unsafe {
        libc::connect(
            owned.as_raw_fd(),
            (&addr as *const libc::sockaddr_un).cast::<libc::sockaddr>(),
            len,
        )
    };
    if rc != 0 {
        return Err(format!(
            "connect {}: {}",
            path.display(),
            io_err(&io::Error::last_os_error())
        ));
    }
    Ok(owned)
}

pub(crate) fn accept_fd(listener: i32, timeout_ms: i32) -> Result<Option<OwnedFd>, String> {
    let revents = poll_fd(listener, libc::POLLIN, timeout_ms)
        .map_err(|e| format!("poll oracle listener: {}", io_err(&e)))?;
    if revents == 0 {
        return Ok(None);
    }
    // SAFETY: accept4 returns a fresh CLOEXEC descriptor or -1.
    let fd = unsafe {
        libc::accept4(
            listener,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            libc::SOCK_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(format!(
            "accept oracle: {}",
            io_err(&io::Error::last_os_error())
        ));
    }
    // SAFETY: fresh descriptor returned by accept4.
    Ok(Some(unsafe { OwnedFd::from_raw_fd(fd) }))
}

// ---------------------------------------------------------------------------
// Parsing helpers and configuration
// ---------------------------------------------------------------------------

fn parse_kv_line(line: &str) -> (String, BTreeMap<String, String>) {
    let mut toks = line.split_whitespace();
    let tag = toks.next().unwrap_or("").to_string();
    let mut kv = BTreeMap::new();
    for tok in toks {
        if let Some((k, v)) = tok.split_once('=') {
            kv.insert(k.to_string(), v.to_string());
        }
    }
    (tag, kv)
}

fn parse_evidence_line(line: &str) -> BTreeMap<String, String> {
    let mut kv = BTreeMap::new();
    for tok in line.split_whitespace() {
        if let Some((k, v)) = tok.split_once('=') {
            kv.insert(k.to_string(), v.to_string());
        }
    }
    kv
}

fn kv_u64(kv: &BTreeMap<String, String>, key: &str) -> Result<u64, String> {
    kv.get(key)
        .ok_or_else(|| format!("missing field {key}"))?
        .parse::<u64>()
        .map_err(|_| format!("invalid numeric field {key}"))
}

fn kv_u32(kv: &BTreeMap<String, String>, key: &str) -> Result<u32, String> {
    kv_u64(kv, key).and_then(|v| u32::try_from(v).map_err(|_| format!("field {key} out of range")))
}

fn kv_str<'a>(kv: &'a BTreeMap<String, String>, key: &str) -> Result<&'a str, String> {
    kv.get(key)
        .map(|s| s.as_str())
        .ok_or_else(|| format!("missing field {key}"))
}

fn parse_staged_config(text: &str) -> Result<Option<CourtConfig>, String> {
    let mut mode = "both".to_string();
    let mut cfg = CourtConfig::default();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            return Err(format!("malformed court-config line: {line}"));
        };
        match k.trim() {
            "mode" => mode = v.trim().to_string(),
            "seed" => {
                cfg.seed = v
                    .trim()
                    .parse()
                    .map_err(|_| format!("invalid court seed: {v}"))?
            }
            "count" => {
                cfg.count = v
                    .trim()
                    .parse()
                    .map_err(|_| format!("invalid court count: {v}"))?
            }
            "max_seconds" => {
                cfg.max_seconds = v
                    .trim()
                    .parse()
                    .map_err(|_| format!("invalid court max_seconds: {v}"))?
            }
            "fault_matrix" => {
                cfg.fault_matrix = match v.trim() {
                    "1" | "true" | "yes" => true,
                    "0" | "false" | "no" => false,
                    other => return Err(format!("invalid court fault_matrix: {other}")),
                }
            }
            "keeper_pending" => {
                cfg.keeper_pending = match v.trim() {
                    "1" | "true" | "yes" => true,
                    "0" | "false" | "no" => false,
                    other => return Err(format!("invalid court keeper_pending: {other}")),
                }
            }
            other => return Err(format!("unknown court-config key: {other}")),
        }
    }
    if mode != "session-court" {
        return Ok(None);
    }
    validate_cfg(cfg)?;
    Ok(Some(cfg))
}

fn validate_cfg(cfg: CourtConfig) -> Result<(), String> {
    if cfg.count == 0 || cfg.count > MAX_COUNT {
        return Err(format!(
            "session court count out of bounds (1..={MAX_COUNT}): {}",
            cfg.count
        ));
    }
    if cfg.max_seconds == 0 || cfg.max_seconds > MAX_MAX_SECONDS {
        return Err(format!(
            "session court max_seconds out of bounds (1..={MAX_MAX_SECONDS}): {}",
            cfg.max_seconds
        ));
    }
    if cfg.fault_matrix && cfg.keeper_pending {
        return Err("fault_matrix and keeper_pending are mutually exclusive".to_string());
    }
    Ok(())
}

pub fn run_staged_if_selected(path: &Path) -> Result<bool, String> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(format!("read {}: {}", path.display(), io_err(&e))),
    };
    if let Some(wb_cfg) = super::drm_wb_crash::parse_staged_config(&text)? {
        super::drm_wb_crash::run_case(wb_cfg)?;
        return Ok(true);
    }
    let Some(cfg) = parse_staged_config(&text)? else {
        return Ok(false);
    };
    run_court(cfg)?;
    Ok(true)
}

fn parse_cli_args(args: &[String]) -> Result<CourtConfig, String> {
    let mut cfg = CourtConfig::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--seed" => {
                i += 1;
                cfg.seed = args
                    .get(i)
                    .ok_or_else(|| "--seed requires a value".to_string())?
                    .parse()
                    .map_err(|_| "invalid --seed".to_string())?;
            }
            "--count" => {
                i += 1;
                cfg.count = args
                    .get(i)
                    .ok_or_else(|| "--count requires a value".to_string())?
                    .parse()
                    .map_err(|_| "invalid --count".to_string())?;
            }
            "--max-seconds" => {
                i += 1;
                cfg.max_seconds = args
                    .get(i)
                    .ok_or_else(|| "--max-seconds requires a value".to_string())?
                    .parse()
                    .map_err(|_| "invalid --max-seconds".to_string())?;
            }
            "--fault-matrix" => cfg.fault_matrix = true,
            "--keeper-pending" => cfg.keeper_pending = true,
            other => return Err(format!("unknown drm-session-court argument: {other}")),
        }
        i += 1;
    }
    validate_cfg(cfg)?;
    Ok(cfg)
}

pub fn run_court_cli(args: &[String]) -> Result<(), String> {
    let cfg = parse_cli_args(args)?;
    run_court(cfg)
}

// ---------------------------------------------------------------------------
// Processes, metrics, authority control
// ---------------------------------------------------------------------------

struct ChildProc {
    child: Child,
    name: &'static str,
}

impl ChildProc {
    fn spawn(mut cmd: Command, name: &'static str) -> Result<Self, String> {
        let child = cmd
            .spawn()
            .map_err(|e| format!("spawn {name}: {}", io_err(&e)))?;
        Ok(Self { child, name })
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }

    fn check_alive(&mut self) -> Result<(), String> {
        match self.child.try_wait() {
            Ok(None) => Ok(()),
            Ok(Some(status)) => Err(format!("{} exited early: {status}", self.name)),
            Err(e) => Err(format!("{} try_wait: {}", self.name, io_err(&e))),
        }
    }

    fn terminate(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for ChildProc {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct ClientProc {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<String>,
    pid: u32,
    surface: u32,
    last_keys: usize,
    commits: u64,
}

impl ClientProc {
    fn spawn(socket: &Path) -> Result<Self, String> {
        let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
        let mut cmd = Command::new(exe);
        cmd.arg("drm-session-client")
            .arg("--socket")
            .arg(socket)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("spawn client: {}", io_err(&e)))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "client stdin unavailable".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "client stdout unavailable".to_string())?;
        let (tx, rx) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            use std::io::BufRead;
            let reader = io::BufReader::new(stdout);
            for line in reader.lines() {
                match line {
                    Ok(l) => {
                        if tx.send(l).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });
        let pid = child.id();
        let mut proc = Self {
            child,
            stdin,
            rx,
            pid,
            surface: 0,
            last_keys: 0,
            commits: 0,
        };
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let line = proc
                .recv_line(deadline.saturating_duration_since(Instant::now()), "READY")
                .inspect_err(|_| {
                    let _ = proc.child.kill();
                })?;
            let (tag, kv) = parse_kv_line(&line);
            if tag == "ERR" {
                let _ = proc.child.kill();
                return Err(format!("client READY error: {line}"));
            }
            if tag != "READY" {
                continue;
            }
            let reported_pid = kv_u32(&kv, "pid")?;
            if reported_pid != pid {
                let _ = proc.child.kill();
                return Err(format!(
                    "client READY pid {reported_pid} != spawned pid {pid}"
                ));
            }
            let surface = kv_u32(&kv, "surface")?;
            if surface == 0 {
                let _ = proc.child.kill();
                return Err("client READY reported zero surface".to_string());
            }
            if kv.get("seat_keyboard").map(|v| v.as_str()) != Some("1") {
                let _ = proc.child.kill();
                return Err("client did not observe keyboard seat capability".to_string());
            }
            if kv_u64(&kv, "keymap")? == 0 {
                let _ = proc.child.kill();
                return Err("client did not receive a keymap".to_string());
            }
            proc.surface = surface;
            proc.last_keys = kv_u64(&kv, "keys").unwrap_or(0) as usize;
            emit(
                "client_ready",
                &format!(
                    "pid={} surface={surface} seat_keyboard=1 keymap={} configure={}",
                    proc.pid,
                    kv.get("keymap").map(|s| s.as_str()).unwrap_or("0"),
                    kv.get("configure").map(|s| s.as_str()).unwrap_or("0")
                ),
            );
            return Ok(proc);
        }
    }

    fn send_cmd(&mut self, cmd: &str) -> Result<(), String> {
        writeln!(self.stdin, "{cmd}").map_err(|e| format!("client stdin: {}", io_err(&e)))?;
        self.stdin
            .flush()
            .map_err(|e| format!("client stdin flush: {}", io_err(&e)))
    }

    fn recv_line(&self, timeout: Duration, what: &str) -> Result<String, String> {
        if timeout.is_zero() {
            return Err(format!("timeout waiting for client {what}"));
        }
        self.rx
            .recv_timeout(timeout)
            .map_err(|e| format!("client {what}: {e}"))
    }

    fn try_recv_line(&self) -> Result<Option<String>, String> {
        match self.rx.try_recv() {
            Ok(line) => Ok(Some(line)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err("client stdout closed".to_string()),
        }
    }

    fn check_alive(&mut self) -> Result<(), String> {
        match self.child.try_wait() {
            Ok(None) => Ok(()),
            Ok(Some(status)) => Err(format!("client exited early: {status}")),
            Err(e) => Err(format!("client try_wait: {}", io_err(&e))),
        }
    }

    fn expect_tag(
        &mut self,
        tag: &str,
        timeout: Duration,
    ) -> Result<BTreeMap<String, String>, String> {
        let deadline = Instant::now() + timeout;
        let remaining = deadline.saturating_duration_since(Instant::now());
        let line = self.recv_line(remaining, tag)?;
        let (got, kv) = parse_kv_line(&line);
        if got == "ERR" {
            return Err(format!(
                "client error while waiting {tag}: {}",
                kv.get("reason").cloned().unwrap_or(line)
            ));
        }
        if got == tag {
            return Ok(kv);
        }
        Err(format!(
            "unexpected client line while waiting {tag}: {line}"
        ))
    }
}

impl Drop for ClientProc {
    fn drop(&mut self) {
        let _ = writeln!(self.stdin, "QUIT");
        let _ = self.stdin.flush();
        let deadline = Instant::now() + Duration::from_millis(500);
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(2))
                }
                _ => {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    break;
                }
            }
        }
    }
}

fn proc_fd_count(pid: u32) -> usize {
    fs::read_dir(format!("/proc/{pid}/fd"))
        .map(|rd| rd.count())
        .unwrap_or(0)
}

fn proc_rss_kib(pid: u32) -> u64 {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            return rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
        }
    }
    0
}

fn proc_exists(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

fn proc_cmdline(pid: u32) -> String {
    fs::read(format!("/proc/{pid}/cmdline"))
        .map(|b| {
            String::from_utf8_lossy(&b)
                .replace('\0', " ")
                .trim()
                .to_string()
        })
        .unwrap_or_default()
}

fn exit_label(status: &std::process::ExitStatus) -> String {
    if let Some(sig) = status.signal() {
        format!("signal:{sig}")
    } else {
        format!("code:{}", status.code().unwrap_or(-1))
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct KernelHealth {
    tainted: u64,
    markers: usize,
    warnings: usize,
    vkms_worker: bool,
    panic: bool,
}

const KHEALTH_KLOG_MAX: usize = 512 * 1024;

fn read_kernel_health() -> KernelHealth {
    let tainted = fs::read_to_string("/proc/sys/kernel/tainted")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0);
    // SAFETY: SYSLOG_ACTION_SIZE_BUFFER takes no pointer arguments.
    let size = unsafe { libc::syscall(libc::SYS_syslog, 10 as libc::c_long, 0, 0) };
    let cap = if size > 0 {
        (size as usize).clamp(64 * 1024, KHEALTH_KLOG_MAX)
    } else {
        KHEALTH_KLOG_MAX
    };
    let mut buf = vec![0u8; cap];
    // SAFETY: SYSLOG_ACTION_READ_ALL writes at most cap bytes into the live
    // writable buffer and returns the byte count or < 0.
    let n = unsafe {
        libc::syscall(
            libc::SYS_syslog,
            3 as libc::c_long,
            buf.as_mut_ptr(),
            cap as libc::c_long,
        )
    };
    let text = if n > 0 {
        String::from_utf8_lossy(&buf[..(n as usize).min(cap)]).into_owned()
    } else {
        String::new()
    };
    let markers_list = [
        "Oops:",
        "BUG: unable to handle",
        "general protection fault",
        "Unable to handle kernel",
        "kernel BUG at",
        "Kernel panic",
        "UBSAN:",
        "KASAN:",
    ];
    let mut h = KernelHealth {
        tainted,
        ..KernelHealth::default()
    };
    for line in text.lines() {
        if markers_list.iter().any(|m| line.contains(m)) {
            h.markers += 1;
        }
        if line.contains("WARNING:") {
            h.warnings += 1;
        }
        if line.contains("vkms_composer_worker") {
            h.vkms_worker = true;
        }
        if line.contains("Kernel panic") {
            h.panic = true;
        }
    }
    h
}

fn kill_pid(pid: u32) -> Result<(), String> {
    if pid == 0 {
        return Err("refusing to kill pid 0".to_string());
    }
    // SAFETY: kill(2) on a validated positive pid; ESRCH means already gone.
    let rc = unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    if rc != 0 {
        let e = io::Error::last_os_error();
        if e.raw_os_error() == Some(libc::ESRCH) {
            return Ok(());
        }
        return Err(format!("SIGKILL pid {pid}: {}", io_err(&e)));
    }
    Ok(())
}

fn ctl_status(dir: &Path) -> Result<BTreeMap<String, String>, String> {
    ctl::status(dir).map_err(|e| format!("ctl status: {e}"))
}

fn ctl_cmd(dir: &Path, cmd: &str) -> Result<String, String> {
    ctl::ctl_request(dir, cmd).map_err(|e| format!("ctl {cmd}: {e}"))
}

fn wait_status<F: FnMut(&BTreeMap<String, String>) -> bool>(
    dir: &Path,
    mut pred: F,
    timeout: Duration,
    what: &str,
) -> Result<BTreeMap<String, String>, String> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Ok(st) = ctl_status(dir) {
            if pred(&st) {
                return Ok(st);
            }
        }
        if Instant::now() >= deadline {
            let detail = match ctl_status(dir) {
                Ok(st) => format!(
                    "phase={:?} epoch={:?} worker_pid={:?} restoring={:?} in_flight={:?} last_error={:?}",
                    st.get("phase"),
                    st.get("epoch"),
                    st.get("worker_pid"),
                    st.get("restoring"),
                    st.get("in_flight"),
                    st.get("last_worker_error")
                ),
                Err(e) => e,
            };
            return Err(format!("timeout waiting for {what}; last {detail}"));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn wait_file(path: &Path, timeout: Duration, what: &str) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    while !path.exists() {
        if Instant::now() >= deadline {
            return Err(format!("timeout waiting for {what} at {}", path.display()));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Worker evidence file reading and gate/retirement validation
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct EvidenceCounts {
    starts: usize,
    boundaries: usize,
    preps: usize,
    retires: usize,
    acks: usize,
}

impl EvidenceCounts {
    fn covers(&self, expected: &EvidenceCounts) -> bool {
        self.starts >= expected.starts
            && self.boundaries >= expected.boundaries
            && self.preps >= expected.preps
            && self.retires >= expected.retires
            && self.acks >= expected.acks
    }
}

fn count_evidence(recs: &[BTreeMap<String, String>]) -> EvidenceCounts {
    let mut c = EvidenceCounts::default();
    for rec in recs {
        match rec.get("kind").map(|s| s.as_str()) {
            Some("start") => c.starts += 1,
            Some("boundary") => c.boundaries += 1,
            Some("prep") => c.preps += 1,
            Some("retire") => c.retires += 1,
            Some("ack") => c.acks += 1,
            _ => {}
        }
    }
    c
}

fn read_new_evidence(path: &Path, offset: u64) -> Result<(Vec<String>, u64), String> {
    let Ok(mut file) = File::open(path) else {
        return Ok((Vec::new(), offset));
    };
    let len = file
        .metadata()
        .map_err(|e| format!("evidence metadata: {}", io_err(&e)))?
        .len();
    if len <= offset {
        return Ok((Vec::new(), offset));
    }
    file.seek(SeekFrom::Start(offset))
        .map_err(|e| format!("evidence seek: {}", io_err(&e)))?;
    let mut buf = Vec::new();
    file.take(len - offset)
        .read_to_end(&mut buf)
        .map_err(|e| format!("evidence read: {}", io_err(&e)))?;
    let text = String::from_utf8_lossy(&buf);
    let Some(last_nl) = text.rfind('\n') else {
        return Ok((Vec::new(), offset));
    };
    let complete = &text[..=last_nl];
    let lines: Vec<String> = complete.lines().map(|s| s.to_string()).collect();
    let new_offset = offset + complete.len() as u64;
    Ok((lines, new_offset))
}

fn collect_evidence(
    path: &Path,
    offset: &mut u64,
    expected: EvidenceCounts,
    timeout: Duration,
) -> Result<Vec<BTreeMap<String, String>>, String> {
    let deadline = Instant::now() + timeout;
    loop {
        let (lines, new_offset) = read_new_evidence(path, *offset)?;
        let recs: Vec<BTreeMap<String, String>> =
            lines.iter().map(|l| parse_evidence_line(l)).collect();
        let counts = count_evidence(&recs);
        if counts.covers(&expected) {
            *offset = new_offset;
            return Ok(recs);
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "timeout waiting for worker evidence expected={expected:?} got={counts:?}"
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyState {
    Prep { fb: u32 },
    Retire { fb: u32 },
    Ack { fb: u32 },
    KilledNone,
    KilledAfterPrep,
    KilledAfterRetire,
}

#[derive(Default)]
struct EvidenceTracker {
    last_fb_by_epoch: BTreeMap<u64, u32>,
    started_epochs: BTreeSet<u64>,
    max_baseline_fbs: usize,
    baseline_samples: Vec<usize>,
    total_preps: u64,
    total_retires: u64,
    total_acks: u64,
    total_boundaries: u64,
    retried_preps: u64,
    keeper_pool_slots: Option<usize>,
    keeper_fb_pool: Option<BTreeSet<u32>>,
}

#[allow(clippy::too_many_arguments)]
fn validate_evidence_batch(
    tracker: &mut EvidenceTracker,
    recs: &[BTreeMap<String, String>],
    expected: EvidenceCounts,
    boundary_stage: Option<&str>,
    old_epoch: u64,
    old_pid: u32,
    keeper_source: bool,
) -> Result<(), String> {
    let mut states: BTreeMap<(u64, u64), KeyState> = BTreeMap::new();
    let mut counts = EvidenceCounts::default();
    for rec in recs {
        let kind = kv_str(rec, "kind")?;
        match kind {
            "start" => {
                counts.starts += 1;
                let epoch = kv_u64(rec, "epoch")?;
                if !tracker.started_epochs.insert(epoch) {
                    return Err(format!("duplicate worker epoch start {epoch}"));
                }
                if kv_str(rec, "master")? != "acquired" {
                    return Err(format!(
                        "worker epoch {epoch} did not report master=acquired"
                    ));
                }
                if kv_str(rec, "presenter")? != "guest" {
                    return Err(format!("worker epoch {epoch} presenter mismatch"));
                }
                if kv_str(rec, "oracle_handshake")? != "ok" {
                    return Err(format!("worker epoch {epoch} oracle handshake mismatch"));
                }
                let baseline = kv_u64(rec, "baseline_fbs")? as usize;
                tracker.baseline_samples.push(baseline);
                tracker.max_baseline_fbs = tracker.max_baseline_fbs.max(baseline);
                if baseline > 8 {
                    return Err(format!(
                        "worker epoch {epoch} baseline_fbs={baseline} exceeds bound"
                    ));
                }
                kv_u32(rec, "worker_pid")?;
                if keeper_source {
                    if kv_str(rec, "source_fb_owner")? != "keeper" {
                        return Err(format!(
                            "worker epoch {epoch} missing source_fb_owner=keeper"
                        ));
                    }
                    let slots = kv_u64(rec, "keeper_pool_slots")? as usize;
                    if !(2..=8).contains(&slots) {
                        return Err(format!(
                            "worker epoch {epoch} keeper_pool_slots={slots} out of bounds"
                        ));
                    }
                    let ids_csv = kv_str(rec, "keeper_fb_pool")?;
                    let mut ids = BTreeSet::new();
                    for tok in ids_csv.split(',') {
                        let id = tok
                            .parse::<u32>()
                            .map_err(|_| format!("worker epoch {epoch} bad keeper fb id: {tok}"))?;
                        if id == 0 || !ids.insert(id) {
                            return Err(format!(
                                "worker epoch {epoch} invalid/duplicate keeper fb id {id}"
                            ));
                        }
                    }
                    if ids.len() != slots {
                        return Err(format!(
                            "worker epoch {epoch} keeper_fb_pool size {} != slots {slots}",
                            ids.len()
                        ));
                    }
                    match tracker.keeper_pool_slots {
                        Some(prev) if prev != slots => {
                            return Err(format!("keeper pool slots changed {prev} -> {slots}"))
                        }
                        _ => tracker.keeper_pool_slots = Some(slots),
                    }
                    match tracker.keeper_fb_pool.as_ref() {
                        Some(prev) if *prev != ids => {
                            return Err(format!(
                                "keeper fb pool changed epoch={epoch} got={ids:?} want={prev:?}"
                            ))
                        }
                        Some(_) => {}
                        None => tracker.keeper_fb_pool = Some(ids),
                    }
                } else if rec.get("source_fb_owner").map(|s| s.as_str()) == Some("keeper") {
                    return Err(format!(
                        "worker epoch {epoch} unexpectedly used keeper source fb without keeper mode"
                    ));
                }
            }
            "prep" => {
                counts.preps += 1;
                let epoch = kv_u64(rec, "epoch")?;
                let seq = kv_u64(rec, "seq")?;
                let fb = kv_u32(rec, "fb")?;
                if fb == 0 {
                    return Err("prep has zero fb".to_string());
                }
                if kv_str(rec, "flip_event")? != "FLIP_COMPLETE"
                    || kv_str(rec, "vblank")? != "VBLANK"
                    || kv_str(rec, "out_fence")? != "signaled"
                    || kv_str(rec, "wb_fence")? != "signaled"
                    || kv_str(rec, "gate")? != "flip+vblank+out_fence"
                {
                    return Err(format!(
                        "prep epoch={epoch} seq={seq} lacks flip+vblank+out_fence evidence"
                    ));
                }
                let attempts = kv_u64(rec, "attempts")?;
                if !(1..=3).contains(&attempts) {
                    return Err(format!(
                        "prep epoch={epoch} seq={seq} attempts={attempts} outside bound 1..=3"
                    ));
                }
                if attempts > 1 {
                    tracker.retried_preps = tracker.retried_preps.saturating_add(1);
                }
                let key = (epoch, seq);
                if states.contains_key(&key) {
                    return Err(format!("duplicate prep for epoch={epoch} seq={seq}"));
                }
                states.insert(key, KeyState::Prep { fb });
            }
            "retire" => {
                counts.retires += 1;
                let epoch = kv_u64(rec, "epoch")?;
                let seq = kv_u64(rec, "seq")?;
                let fb = kv_u32(rec, "fb")?;
                let retired_fb = kv_u32(rec, "retired_fb")?;
                let key = (epoch, seq);
                let Some(KeyState::Prep { fb: prep_fb }) = states.get(&key).copied() else {
                    return Err(format!(
                        "retire without prep or after kill for epoch={epoch} seq={seq}"
                    ));
                };
                if prep_fb != fb {
                    return Err(format!(
                        "retire fb={fb} does not match prep fb={prep_fb} for epoch={epoch} seq={seq}"
                    ));
                }
                if kv_str(rec, "gate")? != "flip+vblank+out_fence"
                    || kv_str(rec, "gate_ok")? != "yes"
                    || kv_str(rec, "reused_pending")? != "0"
                {
                    return Err(format!(
                        "retire epoch={epoch} seq={seq} violated evidence gate or bounds"
                    ));
                }
                let max_live = if keeper_source {
                    tracker.keeper_pool_slots.unwrap_or(4) as u64 + 1
                } else {
                    2
                };
                if kv_u64(rec, "live_fbs")? > max_live {
                    return Err(format!(
                        "retire epoch={epoch} seq={seq} live_fbs exceeds bound {max_live}"
                    ));
                }
                if keeper_source {
                    if retired_fb != 0 {
                        return Err(format!(
                            "keeper retire epoch={epoch} seq={seq} claimed retired_fb={retired_fb}"
                        ));
                    }
                    if kv_str(rec, "getfb2_after_rmfb")? != "na" {
                        return Err("keeper retire reported a GETFB2 result".to_string());
                    }
                    if kv_str(rec, "source_fb_owner")? != "keeper"
                        || kv_str(rec, "keeper_fb_retained")? != "yes"
                    {
                        return Err(format!(
                            "keeper retire epoch={epoch} seq={seq} missing keeper retention fields"
                        ));
                    }
                    let Some(pool) = tracker.keeper_fb_pool.as_ref() else {
                        return Err("keeper retire before keeper pool recorded".to_string());
                    };
                    if !pool.contains(&fb) {
                        return Err(format!(
                            "keeper retire fb={fb} not in keeper pool epoch={epoch} seq={seq}"
                        ));
                    }
                    tracker.last_fb_by_epoch.insert(epoch, fb);
                    states.insert(key, KeyState::Retire { fb });
                    continue;
                }
                if retired_fb > 0 {
                    if kv_str(rec, "getfb2_after_rmfb")? != "ENOENT" {
                        return Err(format!(
                            "retired fb {retired_fb} not absent after RMFB (epoch={epoch} seq={seq})"
                        ));
                    }
                    if tracker.last_fb_by_epoch.get(&epoch) != Some(&retired_fb) {
                        return Err(format!(
                            "retire epoch={epoch} seq={seq} retired_fb={retired_fb} != previous fb {:?}",
                            tracker.last_fb_by_epoch.get(&epoch)
                        ));
                    }
                    if retired_fb == fb {
                        return Err("retired fb equals new fb".to_string());
                    }
                } else {
                    if kv_str(rec, "getfb2_after_rmfb")? != "na" {
                        return Err("retire retired_fb=0 reported a GETFB2 result".to_string());
                    }
                    if tracker.last_fb_by_epoch.contains_key(&epoch) {
                        return Err(format!(
                            "retire epoch={epoch} seq={seq} reported no previous fb while one existed"
                        ));
                    }
                }
                tracker.last_fb_by_epoch.insert(epoch, fb);
                states.insert(key, KeyState::Retire { fb });
            }
            "ack" => {
                counts.acks += 1;
                let epoch = kv_u64(rec, "epoch")?;
                let seq = kv_u64(rec, "seq")?;
                let fb = kv_u32(rec, "fb")?;
                let key = (epoch, seq);
                let Some(KeyState::Retire { fb: retired_new_fb }) = states.get(&key).copied()
                else {
                    return Err(format!(
                        "ack without retire or after kill for epoch={epoch} seq={seq}"
                    ));
                };
                if retired_new_fb != fb || kv_str(rec, "callback")? != "presented" {
                    return Err(format!("ack fb mismatch for epoch={epoch} seq={seq}"));
                }
                states.insert(key, KeyState::Ack { fb });
            }
            "boundary" => {
                counts.boundaries += 1;
                let stage = kv_str(rec, "stage")?;
                let epoch = kv_u64(rec, "epoch")?;
                let seq = kv_u64(rec, "seq")?;
                let pid = kv_u32(rec, "pid")?;
                let Some(want) = boundary_stage else {
                    return Err(format!("unexpected boundary line stage={stage}"));
                };
                if stage != want {
                    return Err(format!("boundary stage={stage} want={want}"));
                }
                if epoch != old_epoch || pid != old_pid {
                    return Err(format!(
                        "boundary epoch/pid mismatch got epoch={epoch} pid={pid} want epoch={old_epoch} pid={old_pid}"
                    ));
                }
                let key = (epoch, seq);
                let state = states.get(&key).copied();
                let killed = match stage {
                    "submit" => {
                        if state.is_some() {
                            return Err("submit boundary after prep/retire/ack".to_string());
                        }
                        KeyState::KilledNone
                    }
                    "capture_submit" | "capture_after_flip" | "capture_at_vblank" => {
                        if state.is_some() {
                            return Err(format!("{stage} boundary after prep/retire/ack"));
                        }
                        KeyState::KilledNone
                    }
                    "after_flip" => match state {
                        Some(KeyState::Prep { .. }) => KeyState::KilledAfterPrep,
                        _ => {
                            return Err(
                                "after_flip boundary without prior prep evidence".to_string()
                            )
                        }
                    },
                    "retiring" => match state {
                        Some(KeyState::Retire { .. }) => KeyState::KilledAfterRetire,
                        _ => {
                            return Err(
                                "retiring boundary without prior prep+retire evidence".to_string()
                            )
                        }
                    },
                    other => return Err(format!("unknown boundary stage: {other}")),
                };
                states.insert(key, killed);
            }
            "retry" => {
                let epoch = kv_u64(rec, "epoch")?;
                let seq = kv_u64(rec, "seq")?;
                let phase = kv_str(rec, "phase")?;
                if phase != "scanout" && phase != "capture" {
                    return Err(format!("retry epoch={epoch} seq={seq} bad phase={phase}"));
                }
                if kv_str(rec, "class")? != "before_commit"
                    || kv_str(rec, "reused_pending")? != "0"
                    || kv_u64(rec, "before_commit_retries")? == 0
                {
                    return Err(format!(
                        "retry epoch={epoch} seq={seq} violated before-commit ownership receipt"
                    ));
                }
            }
            "retry_exhausted" | "uncertain" | "retire_rejected" => {
                return Err(format!(
                    "worker reported fatal fault receipt kind={kind} epoch={} seq={} in a campaign expecting success",
                    kv_u64(rec, "epoch")?,
                    kv_u64(rec, "seq")?
                ));
            }
            other => return Err(format!("unknown worker evidence kind: {other}")),
        }
    }
    if counts != expected {
        return Err(format!(
            "worker evidence counts mismatch got={counts:?} expected={expected:?}"
        ));
    }
    for ((epoch, seq), state) in &states {
        match state {
            KeyState::Ack { .. }
            | KeyState::KilledNone
            | KeyState::KilledAfterPrep
            | KeyState::KilledAfterRetire => {}
            KeyState::Prep { .. } | KeyState::Retire { .. } => {
                return Err(format!(
                    "unterminated worker operation epoch={epoch} seq={seq} state={state:?}"
                ));
            }
        }
    }
    tracker.total_preps += counts.preps as u64;
    tracker.total_retires += counts.retires as u64;
    tracker.total_acks += counts.acks as u64;
    tracker.total_boundaries += counts.boundaries as u64;
    Ok(())
}

fn expected_cycle_evidence(stage: &str) -> EvidenceCounts {
    match stage {
        "submit" | "capture_submit" | "capture_after_flip" | "capture_at_vblank" => {
            EvidenceCounts {
                starts: 1,
                boundaries: 1,
                preps: 2,
                retires: 2,
                acks: 2,
            }
        }
        "after_flip" => EvidenceCounts {
            starts: 1,
            boundaries: 1,
            preps: 3,
            retires: 2,
            acks: 2,
        },
        "retiring" => EvidenceCounts {
            starts: 1,
            boundaries: 1,
            preps: 3,
            retires: 3,
            acks: 2,
        },
        "handoff" => EvidenceCounts {
            starts: 2,
            boundaries: 0,
            preps: 3,
            retires: 3,
            acks: 3,
        },
        _ => EvidenceCounts {
            starts: 1,
            boundaries: 0,
            preps: 3,
            retires: 3,
            acks: 3,
        },
    }
}

// ---------------------------------------------------------------------------
// Harness: authority + oracle + client processes
// ---------------------------------------------------------------------------

struct Harness {
    dir: PathBuf,
    wayland_socket: PathBuf,
    oracle_socket: PathBuf,
    boundary_path: PathBuf,
    evidence_path: PathBuf,
    fault_path: PathBuf,
    keeper_socket: PathBuf,
    keeper_ready: PathBuf,
    keeper_release: PathBuf,
    keeper_status: PathBuf,
    keeper: Option<ChildProc>,
    keeper_pid: u32,
    keeper_mode: bool,
    keeper_exit: String,
    keeper_hits: BTreeMap<String, u32>,
    keeper_stage_pending: BTreeMap<String, u32>,
    keeper_wb_pending_hits: u32,
    keeper_wb_signaled_hits: u32,
    oracle: Option<ChildProc>,
    authority: Option<ChildProc>,
    client: Option<ClientProc>,
    oracle_pid: u32,
    authority_pid: u32,
    evidence_offset: u64,
    tracker: EvidenceTracker,
    accepted_base: u64,
    conn_ids: String,
    focus_key: Option<String>,
    client_pid: u32,
    client_surface: u32,
    authority_fd_start: usize,
    authority_rss_start: u64,
    authority_fd_warmup: Option<usize>,
    authority_rss_warmup: Option<u64>,
    authority_fd_end: usize,
    authority_rss_end: u64,
    authority_fd_max: usize,
    authority_rss_max: u64,
    worker_fd_max: usize,
    worker_rss_max: u64,
    client_fd_max: usize,
    client_rss_max: u64,
    oracle_fd_max: usize,
    oracle_rss_max: u64,
    expected_stale: u64,
    expected_duplicates: u64,
    coverage: BTreeMap<String, u32>,
    fault_cycles: BTreeMap<String, u32>,
    completed: bool,
}

impl Harness {
    fn new() -> Result<Self, String> {
        let base = std::env::temp_dir();
        let dir = base.join(format!("pikes-drm-session-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).map_err(|e| format!("create runtime dir: {}", io_err(&e)))?;
        let wayland_socket = dir.join("wayland-0");
        let oracle_socket = dir.join("oracle.sock");
        let boundary_path = dir.join("worker-boundary");
        let evidence_path = dir.join("worker-evidence.log");
        let fault_path = dir.join("worker-fault.conf");
        let keeper_socket = dir.join("keeper.sock");
        let keeper_ready = dir.join("keeper-ready");
        let keeper_release = dir.join("keeper-release");
        let keeper_status = dir.join("keeper-status");
        Ok(Self {
            dir,
            wayland_socket,
            oracle_socket,
            boundary_path,
            evidence_path,
            fault_path,
            keeper_socket,
            keeper_ready,
            keeper_release,
            keeper_status,
            keeper: None,
            keeper_pid: 0,
            keeper_mode: false,
            keeper_exit: "none".to_string(),
            keeper_hits: BTreeMap::new(),
            keeper_stage_pending: BTreeMap::new(),
            keeper_wb_pending_hits: 0,
            keeper_wb_signaled_hits: 0,
            oracle: None,
            authority: None,
            client: None,
            oracle_pid: 0,
            authority_pid: 0,
            evidence_offset: 0,
            tracker: EvidenceTracker::default(),
            accepted_base: 0,
            conn_ids: String::new(),
            focus_key: None,
            client_pid: 0,
            client_surface: 0,
            authority_fd_start: 0,
            authority_rss_start: 0,
            authority_fd_warmup: None,
            authority_rss_warmup: None,
            authority_fd_end: 0,
            authority_rss_end: 0,
            authority_fd_max: 0,
            authority_rss_max: 0,
            worker_fd_max: 0,
            worker_rss_max: 0,
            client_fd_max: 0,
            client_rss_max: 0,
            oracle_fd_max: 0,
            oracle_rss_max: 0,
            expected_stale: 0,
            expected_duplicates: 0,
            coverage: BTreeMap::new(),
            fault_cycles: BTreeMap::new(),
            completed: false,
        })
    }

    fn start(&mut self, keeper_mode: bool) -> Result<(), String> {
        self.keeper_mode = keeper_mode;
        let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
        let oracle_ready = {
            let mut s = self.oracle_socket.as_os_str().to_os_string();
            s.push(".ready");
            PathBuf::from(s)
        };
        let _ = fs::remove_file(&oracle_ready);
        let mut oracle_cmd = Command::new(&exe);
        oracle_cmd
            .arg("drm-session-oracle")
            .arg("--socket")
            .arg(&self.oracle_socket)
            .arg("--width")
            .arg(COURT_WIDTH.to_string())
            .arg("--height")
            .arg(COURT_HEIGHT.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit());
        let oracle = ChildProc::spawn(oracle_cmd, "oracle")?;
        self.oracle_pid = oracle.pid();
        self.oracle = Some(oracle);
        wait_file(&oracle_ready, Duration::from_secs(10), "oracle ready")?;
        let ready = fs::read_to_string(&oracle_ready).unwrap_or_default();
        emit(
            "oracle_started",
            &format!(
                "pid={} ready=[{}] buffer=dma_heap_system independent_process=yes",
                self.oracle_pid,
                ready.trim()
            ),
        );

        if keeper_mode {
            let _ = fs::remove_file(&self.keeper_ready);
            let _ = fs::remove_file(&self.keeper_release);
            let _ = fs::remove_file(&self.keeper_status);
            let mut kcmd = Command::new(&exe);
            kcmd.arg("drm-session-keeper")
                .arg("--socket")
                .arg(&self.keeper_socket)
                .arg("--ready")
                .arg(&self.keeper_ready)
                .arg("--release")
                .arg(&self.keeper_release)
                .arg("--status")
                .arg(&self.keeper_status)
                .arg("--width")
                .arg(COURT_WIDTH.to_string())
                .arg("--height")
                .arg(COURT_HEIGHT.to_string())
                .arg("--slots")
                .arg(super::drm_session_keeper::KEEPER_SLOTS.to_string())
                .stdin(Stdio::null())
                .stdout(Stdio::inherit())
                .stderr(Stdio::inherit());
            let keeper = ChildProc::spawn(kcmd, "keeper")?;
            self.keeper_pid = keeper.pid();
            self.keeper = Some(keeper);
            wait_file(&self.keeper_ready, Duration::from_secs(10), "keeper ready")?;
            let ready = fs::read_to_string(&self.keeper_ready).unwrap_or_default();
            let ready_kv = parse_evidence_line(ready.trim());
            if ready_kv.get("ok").map(|s| s.as_str()) != Some("1") {
                return Err(format!(
                    "keeper ready failed: {}",
                    sanitize(ready.trim(), 200)
                ));
            }
            emit(
                "keeper_started",
                &format!(
                    "pid={} ready=[{}] role=guest-only-source-fb-keeper master=no authority_state=none presentation_decisions=none",
                    self.keeper_pid,
                    ready.trim()
                ),
            );
        }

        let _ = fs::write(&self.fault_path, "");
        let mut auth_cmd = Command::new(&exe);
        auth_cmd
            .arg("session")
            .arg("--runtime-dir")
            .arg(&self.dir)
            .arg("--socket")
            .arg("wayland-0")
            .arg("--presenter")
            .arg("guest")
            .arg("--snapshot-transport")
            .arg("copy")
            .arg("--worker-stall-ms")
            .arg(AUTHORITY_STALL_MS.to_string())
            .arg("--worker-retire-grace-ms")
            .arg("3000")
            .env("PIKES_DRM_SESSION_ORACLE_SOCK", &self.oracle_socket)
            .env("PIKES_DRM_SESSION_BOUNDARY", &self.boundary_path)
            .env("PIKES_DRM_SESSION_EVIDENCE", &self.evidence_path)
            .env(FAULT_ENV, &self.fault_path)
            .stdin(Stdio::null());
        if keeper_mode {
            auth_cmd.env(super::drm_session_keeper::KEEPER_ENV, &self.keeper_socket);
        }
        auth_cmd.stdout(Stdio::null()).stderr(Stdio::inherit());
        let authority = ChildProc::spawn(auth_cmd, "authority")?;
        self.authority_pid = authority.pid();
        self.authority = Some(authority);
        wait_file(
            &self.dir.join("ready"),
            Duration::from_secs(15),
            "authority ready",
        )?;
        let st = wait_status(
            &self.dir,
            |s| {
                s.get("phase").map(|v| v == "running").unwrap_or(false)
                    && s.get("epoch").map(|v| v == "1").unwrap_or(false)
                    && s.get("worker_pid")
                        .and_then(|v| v.parse::<u32>().ok())
                        .unwrap_or(0)
                        > 0
                    && s.get("restoring").map(|v| v == "0").unwrap_or(false)
            },
            Duration::from_secs(30),
            "initial authority running with guest worker",
        )?;
        if st.get("worker_presenter").map(|v| v.as_str()) != Some("guest")
            || st.get("presenter").map(|v| v.as_str()) != Some("worker")
        {
            return Err(format!(
                "unexpected presenter selection: worker_presenter={:?} presenter={:?}",
                st.get("worker_presenter"),
                st.get("presenter")
            ));
        }
        let worker_pid = kv_u64(&st, "worker_pid")? as u32;
        let worker_cmd = proc_cmdline(worker_pid);
        let authority_cmd = proc_cmdline(self.authority_pid);
        if !worker_cmd.contains("worker")
            || !worker_cmd.contains("--presenter guest")
            || !worker_cmd.contains("--ipc-fd")
            || !worker_cmd.contains("--output-fd")
            || !worker_cmd.contains("--import-transport copy")
        {
            return Err(format!(
                "authority-spawned worker cmdline unexpected: {}",
                sanitize(&worker_cmd, 240)
            ));
        }
        if !authority_cmd.contains("session")
            || !authority_cmd.contains("--presenter guest")
            || !authority_cmd.contains("--snapshot-transport copy")
        {
            return Err(format!(
                "authority cmdline unexpected: {}",
                sanitize(&authority_cmd, 240)
            ));
        }
        emit(
            "authority_spawn",
            &format!(
                "authority_pid={} worker_pid={worker_pid} mode=production_spawn_worker worker_cmd=[{}] authority_cmd=[{}]",
                self.authority_pid,
                sanitize(&worker_cmd, 180),
                sanitize(&authority_cmd, 180)
            ),
        );

        // Baseline worker evidence (start + initial Hello/background frame).
        let baseline_expected = EvidenceCounts {
            starts: 1,
            boundaries: 0,
            preps: 1,
            retires: 1,
            acks: 1,
        };
        let mut ev_offset = 0u64;
        let baseline = collect_evidence(
            &self.evidence_path,
            &mut ev_offset,
            baseline_expected,
            Duration::from_secs(15),
        )?;
        validate_evidence_batch(
            &mut self.tracker,
            &baseline,
            baseline_expected,
            None,
            0,
            0,
            self.keeper_mode,
        )?;
        self.evidence_offset = ev_offset;

        self.authority_fd_start = proc_fd_count(self.authority_pid);
        self.authority_rss_start = proc_rss_kib(self.authority_pid);
        self.authority_fd_max = self.authority_fd_start;
        self.authority_rss_max = self.authority_rss_start;
        self.oracle_fd_max = proc_fd_count(self.oracle_pid);
        self.oracle_rss_max = proc_rss_kib(self.oracle_pid);

        let client = ClientProc::spawn(&self.wayland_socket)?;
        self.client_pid = client.pid;
        self.client_surface = client.surface;
        self.client = Some(client);
        let st = ctl_status(&self.dir)?;
        if st.get("accepted_connections").map(|v| v.as_str()) != Some("1")
            || st.get("active_connections").map(|v| v.as_str()) != Some("1")
            || st.get("active_connection_ids").map(|v| v.as_str()) != Some("1")
        {
            return Err(format!(
                "unexpected connection state after client ready: accepted={:?} active={:?} ids={:?}",
                st.get("accepted_connections"),
                st.get("active_connections"),
                st.get("active_connection_ids")
            ));
        }
        if st
            .get("seat_keyboard_objects")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0)
            == 0
        {
            return Err("authority did not register a seat keyboard object".to_string());
        }
        self.accepted_base = 1;
        self.conn_ids = "1".to_string();
        Ok(())
    }

    fn sample_metrics(&mut self) {
        let afd = proc_fd_count(self.authority_pid);
        let arss = proc_rss_kib(self.authority_pid);
        self.authority_fd_max = self.authority_fd_max.max(afd);
        self.authority_rss_max = self.authority_rss_max.max(arss);
        if let Ok(st) = ctl_status(&self.dir) {
            if let Some(wp) = st
                .get("worker_pid")
                .and_then(|v| v.parse::<u32>().ok())
                .filter(|v| *v > 0)
            {
                let wfd = proc_fd_count(wp);
                let wrss = proc_rss_kib(wp);
                if wfd > 0 {
                    self.worker_fd_max = self.worker_fd_max.max(wfd);
                }
                if wrss > 0 {
                    self.worker_rss_max = self.worker_rss_max.max(wrss);
                }
            }
        }
        let cfd = proc_fd_count(self.client_pid);
        let crss = proc_rss_kib(self.client_pid);
        self.client_fd_max = self.client_fd_max.max(cfd);
        self.client_rss_max = self.client_rss_max.max(crss);
        let ofd = proc_fd_count(self.oracle_pid);
        let orss = proc_rss_kib(self.oracle_pid);
        self.oracle_fd_max = self.oracle_fd_max.max(ofd);
        self.oracle_rss_max = self.oracle_rss_max.max(orss);
    }

    fn capture_warmup(&mut self) {
        if self.authority_fd_warmup.is_none() {
            self.authority_fd_warmup = Some(proc_fd_count(self.authority_pid));
            self.authority_rss_warmup = Some(proc_rss_kib(self.authority_pid));
        }
    }

    fn check_keeper_alive(&mut self) -> Result<(), String> {
        let Some(keeper) = self.keeper.as_mut() else {
            return Err("keeper mode without keeper process".to_string());
        };
        keeper
            .check_alive()
            .map_err(|e| format!("keeper process failed: {e}"))
    }

    fn keeper_status_kv(&self) -> BTreeMap<String, String> {
        let text = fs::read_to_string(&self.keeper_status).unwrap_or_default();
        parse_evidence_line(text.trim())
    }

    fn check_authority_identity(
        &self,
        st: &BTreeMap<String, String>,
        expect_focus: bool,
    ) -> Result<(), String> {
        let accepted = kv_u64(st, "accepted_connections")?;
        if accepted != self.accepted_base {
            return Err(format!(
                "authority accepted_connections={accepted} want={} (replacement connection?)",
                self.accepted_base
            ));
        }
        if st.get("active_connections").map(|s| s.as_str()) != Some("1") {
            return Err(format!(
                "authority active_connections={:?} want=1",
                st.get("active_connections")
            ));
        }
        let ids = st
            .get("active_connection_ids")
            .map(|s| s.as_str())
            .unwrap_or("");
        if ids != self.conn_ids {
            return Err(format!(
                "authority active_connection_ids={ids} want={}",
                self.conn_ids
            ));
        }
        let snapshots = kv_u64(st, "snapshots")?;
        if snapshots > 1 {
            return Err(format!("authority snapshots={snapshots} > 1"));
        }
        if expect_focus {
            let Some(want_focus) = self.focus_key.as_deref() else {
                return Err("focus key not established".to_string());
            };
            let got = st.get("keyboard_focus").map(|s| s.as_str()).unwrap_or("");
            if got != want_focus {
                return Err(format!(
                    "keyboard_focus={got} want={want_focus} (surface/focus not preserved)"
                ));
            }
        }
        Ok(())
    }

    fn check_authority_invariants(
        &self,
        st: &BTreeMap<String, String>,
        epoch: u64,
        focus: bool,
    ) -> Result<(), String> {
        let require = |key: &str, want: &str| -> Result<(), String> {
            let got = st.get(key).map(|s| s.as_str()).unwrap_or("<missing>");
            if got != want {
                return Err(format!("authority {key}={got} want={want}"));
            }
            Ok(())
        };
        require("phase", "running")?;
        require("presenter", "worker")?;
        require("worker_presenter", "guest")?;
        require("restoring", "0")?;
        require("in_flight", "0")?;
        require("pending_callbacks", "0")?;
        require("retired_workers", "0")?;
        let got_epoch = kv_u64(st, "epoch")?;
        if got_epoch != epoch {
            return Err(format!("authority epoch={got_epoch} want={epoch}"));
        }
        let accepted = kv_u64(st, "accepted_connections")?;
        if accepted != self.accepted_base {
            return Err(format!(
                "authority accepted_connections={accepted} want={} (replacement connection?)",
                self.accepted_base
            ));
        }
        require("active_connections", "1")?;
        let ids = st
            .get("active_connection_ids")
            .map(|s| s.as_str())
            .unwrap_or("");
        if ids != self.conn_ids {
            return Err(format!(
                "authority active_connection_ids={ids} want={}",
                self.conn_ids
            ));
        }
        let snapshots = kv_u64(st, "snapshots")?;
        if snapshots > 1 {
            return Err(format!("authority snapshots={snapshots} > 1"));
        }
        if focus {
            let Some(want_focus) = self.focus_key.as_deref() else {
                return Err("focus key not established".to_string());
            };
            let got = st.get("keyboard_focus").map(|s| s.as_str()).unwrap_or("");
            if got != want_focus {
                return Err(format!(
                    "keyboard_focus={got} want={want_focus} (surface/focus not preserved)"
                ));
            }
        }
        Ok(())
    }

    fn quit_all(&mut self) {
        if let Some(mut client) = self.client.take() {
            let _ = client.send_cmd("QUIT");
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                match client.child.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) if Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(5))
                    }
                    _ => {
                        let _ = client.child.kill();
                        let _ = client.child.wait();
                        break;
                    }
                }
            }
        }
        if self.authority.is_some() {
            let _ = ctl_cmd(&self.dir, "quit");
            if let Some(mut auth) = self.authority.take() {
                let deadline = Instant::now() + Duration::from_secs(3);
                loop {
                    match auth.child.try_wait() {
                        Ok(Some(_)) => break,
                        Ok(None) if Instant::now() < deadline => {
                            std::thread::sleep(Duration::from_millis(5))
                        }
                        _ => {
                            auth.terminate();
                            break;
                        }
                    }
                }
            }
        }
        if let Some(mut keeper) = self.keeper.take() {
            let _ = fs::write(&self.keeper_release, "release\n");
            let deadline = Instant::now() + Duration::from_secs(4);
            loop {
                match keeper.child.try_wait() {
                    Ok(Some(st)) => {
                        self.keeper_exit = exit_label(&st);
                        break;
                    }
                    Ok(None) if Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(5))
                    }
                    _ => {
                        keeper.terminate();
                        self.keeper_exit = "forced_kill".to_string();
                        break;
                    }
                }
            }
            emit(
                "keeper_shutdown",
                &format!(
                    "pid={} exit={} deterministic_release=yes",
                    self.keeper_pid, self.keeper_exit
                ),
            );
        }
        if let Some(mut oracle) = self.oracle.take() {
            if let Ok(conn) = seqpacket_connect(&self.oracle_socket) {
                let _ = send_msg(conn.as_raw_fd(), "QUIT", &[]);
                let _ = recv_msg(conn.as_raw_fd(), 2000);
            }
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                match oracle.child.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) if Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(5))
                    }
                    _ => {
                        oracle.terminate();
                        break;
                    }
                }
            }
        }
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        if !self.completed && self.authority.is_some() {
            if let Ok(st) = ctl_status(&self.dir) {
                emit(
                    "failure_status",
                    &format!(
                        "phase={:?} epoch={:?} worker_pid={:?} restoring={:?} in_flight={:?} pending_callbacks={:?} last_worker_error={:?}",
                        st.get("phase"),
                        st.get("epoch"),
                        st.get("worker_pid"),
                        st.get("restoring"),
                        st.get("in_flight"),
                        st.get("pending_callbacks"),
                        st.get("last_worker_error")
                    ),
                );
            }
            if let Ok(journal) = ctl_cmd(&self.dir, "journal") {
                for line in journal.lines().take(120) {
                    emit("failure_journal", line);
                }
            }
            let mut trace_path = self.evidence_path.as_os_str().to_os_string();
            trace_path.push(".trace");
            if let Ok(trace) = fs::read_to_string(PathBuf::from(trace_path)) {
                let lines: Vec<&str> = trace.lines().collect();
                let start = lines.len().saturating_sub(80);
                for line in &lines[start..] {
                    emit("failure_trace", line);
                }
            }
            let mut kbuf = vec![0u8; 32 * 1024];
            // SAFETY: SYSLOG_ACTION_READ_ALL writes at most kbuf.len() bytes
            // into the live writable buffer; returns the byte count or < 0.
            let n = unsafe {
                libc::syscall(libc::SYS_syslog, 3i32, kbuf.as_mut_ptr(), kbuf.len() as i32)
            };
            if n > 0 {
                let text = String::from_utf8_lossy(&kbuf[..(n as usize).min(kbuf.len())]);
                let lines: Vec<&str> = text.lines().collect();
                let start = lines.len().saturating_sub(120);
                for line in &lines[start..] {
                    emit("failure_kmsg", line);
                }
            }
        }
        self.quit_all();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

// ---------------------------------------------------------------------------
// Client/oracle/worker-recovery helpers
// ---------------------------------------------------------------------------

fn check_client_event(
    kv: &BTreeMap<String, String>,
    expected_frame: u32,
    expected_commit: u64,
    surface: u32,
    pid: u32,
    tag: &str,
) -> Result<usize, String> {
    let frame = kv_u32(kv, "frame")?;
    if frame != expected_frame {
        return Err(format!("{tag} frame={frame} want={expected_frame}"));
    }
    let got_surface = kv_u32(kv, "surface")?;
    if got_surface != surface {
        return Err(format!("{tag} surface={got_surface} want={surface}"));
    }
    if tag == "DONE" {
        let got_pid = kv_u32(kv, "pid")?;
        if got_pid != pid {
            return Err(format!("{tag} pid={got_pid} want={pid}"));
        }
        if kv_str(kv, "alive")? != "yes" {
            return Err("client DONE did not report alive=yes".to_string());
        }
        let callbacks = kv_u64(kv, "callbacks")?;
        let released = kv_u64(kv, "released")?;
        if callbacks != expected_commit || released != expected_commit {
            return Err(format!(
                "client DONE callbacks={callbacks} released={released} want={expected_commit}"
            ));
        }
    } else {
        let released = kv_u64(kv, "released")?;
        if released != expected_commit {
            return Err(format!(
                "client OVERWRITTEN released={released} want={expected_commit}"
            ));
        }
    }
    Ok(kv_u64(kv, "keys")? as usize)
}

type ClientEvents = (BTreeMap<String, String>, BTreeMap<String, String>);

fn client_commit_normal(
    client: &mut ClientProc,
    frame: u32,
    surface: u32,
    pid: u32,
    strict_focus: bool,
) -> Result<ClientEvents, String> {
    client.commits += 1;
    let expected_commit = client.commits;
    client.send_cmd(&format!("COMMIT {frame}"))?;
    let overwritten = client.expect_tag("OVERWRITTEN", Duration::from_secs(30))?;
    let keys = check_client_event(
        &overwritten,
        frame,
        expected_commit,
        surface,
        pid,
        "OVERWRITTEN",
    )?;
    let done = client.expect_tag("DONE", Duration::from_secs(45))?;
    let keys2 = check_client_event(&done, frame, expected_commit, surface, pid, "DONE")?;
    let leaves = kv_u64(&done, "leaves")?;
    let enters = kv_u64(&done, "enters")?;
    let enter_surface = kv_u32(&done, "enter_surface")?;
    if enters == 0 {
        return Err("client never received keyboard enter/focus".to_string());
    }
    if enter_surface != surface {
        return Err(format!(
            "keyboard enter surface={enter_surface} != client surface={surface}"
        ));
    }
    if strict_focus && leaves != 0 {
        return Err(format!(
            "unexpected keyboard leave during single-client phase: {leaves}"
        ));
    }
    client.last_keys = keys2.max(keys);
    Ok((overwritten, done))
}

fn oracle_verify(harness: &Harness, frame: u32) -> Result<String, String> {
    let conn = seqpacket_connect(&harness.oracle_socket)?;
    send_msg(
        conn.as_raw_fd(),
        &format!("VERIFY frame={frame} timeout_ms=20000"),
        &[],
    )
    .map_err(|e| format!("oracle verify send: {}", io_err(&e)))?;
    let (reply, fds) = recv_msg(conn.as_raw_fd(), 25_000)?;
    if !fds.is_empty() {
        return Err(format!(
            "oracle VERIFY reply carried {} descriptors",
            fds.len()
        ));
    }
    if !reply.starts_with("VERIFY_OK ") {
        return Err(format!("oracle verification failed: {reply}"));
    }
    let kv = parse_evidence_line(&reply);
    if kv_u32(&kv, "frame")? != frame {
        return Err(format!("oracle VERIFY_OK frame mismatch: {reply}"));
    }
    let checked = kv_u64(&kv, "checked")?;
    let want = u64::from(COURT_WIDTH) * u64::from(COURT_HEIGHT);
    if checked != want {
        return Err(format!(
            "oracle checked={checked} pixels want={want} full frame"
        ));
    }
    Ok(reply)
}

fn client_synthetic_key_check(harness: &mut Harness, frame: Option<u32>) -> Result<usize, String> {
    let ru = ctl_cmd(&harness.dir, "synthetic-key 30 pressed")?;
    if !ru.starts_with("ok") {
        return Err(format!("synthetic-key pressed rejected: {ru}"));
    }
    let rd = ctl_cmd(&harness.dir, "synthetic-key 30 released")?;
    if !rd.starts_with("ok") {
        return Err(format!("synthetic-key released rejected: {rd}"));
    }
    let client = harness
        .client
        .as_mut()
        .ok_or_else(|| "missing main client".to_string())?;
    let expected = client.last_keys + 2;
    client.send_cmd(&format!("WAITKEY {expected} 10000"))?;
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let line = client.recv_line(remaining, "KEYS")?;
        let (tag, kv) = parse_kv_line(&line);
        if tag == "ERR" {
            return Err(format!("client WAITKEY error: {line}"));
        }
        if tag != "KEYS" {
            continue;
        }
        let count = kv_u64(&kv, "count")? as usize;
        if count < expected {
            return Err(format!("key delivery count={count} < expected={expected}"));
        }
        if kv_u32(&kv, "last_key")? != 30 {
            return Err(format!("unexpected delivered key: {line}"));
        }
        if kv_u32(&kv, "surface")? != harness.client_surface {
            return Err("KEYS surface identity changed".to_string());
        }
        let _ = frame;
        client.last_keys = count;
        return Ok(count);
    }
}

enum RecoveryMode {
    None,
    Handoff,
    ReleaseCompletionFault,
}

struct RecoveryInfo {
    epoch: u64,
    worker_pid: u32,
    status: BTreeMap<String, String>,
    fault_released: bool,
    handoff_kills: u32,
}

fn wait_recovery(
    harness: &mut Harness,
    old_epoch: u64,
    old_pid: u32,
    mode: RecoveryMode,
    timeout: Duration,
) -> Result<RecoveryInfo, String> {
    let min_epoch = match mode {
        RecoveryMode::Handoff => old_epoch + 2,
        _ => old_epoch + 1,
    };
    let deadline = Instant::now() + timeout;
    let mut handled_marker: Option<String> = None;
    let mut fault_released = false;
    let mut handoff_kills = 0u32;
    let mut killed_pids = vec![old_pid];
    loop {
        if let Some(auth) = harness.authority.as_mut() {
            auth.check_alive()?;
        }
        let st = ctl_status(&harness.dir)?;
        let marker = st
            .get("fault_marker")
            .map(|s| s.as_str())
            .unwrap_or("-")
            .to_string();
        let marker_exists = marker != "-" && Path::new(&marker).exists();
        if marker_exists && handled_marker.as_deref() != Some(marker.as_str()) {
            match mode {
                RecoveryMode::Handoff => {
                    let wp = kv_u32(&st, "worker_pid")?;
                    if wp != old_pid && wp > 0 {
                        let marker_text = fs::read_to_string(&marker).unwrap_or_default();
                        // The worker creates then writes the marker; wait until
                        // the payload is visible rather than racing the write.
                        if marker_text.contains("point=BeforeReady") {
                            kill_pid(wp)?;
                            killed_pids.push(wp);
                            handoff_kills += 1;
                            handled_marker = Some(marker.clone());
                        }
                    }
                }
                RecoveryMode::ReleaseCompletionFault => {
                    let r = ctl_cmd(&harness.dir, "release-fault")?;
                    if !r.starts_with("ok") {
                        return Err(format!("release-fault rejected: {r}"));
                    }
                    fault_released = true;
                    handled_marker = Some(marker.clone());
                }
                RecoveryMode::None => {
                    handled_marker = Some(marker.clone());
                }
            }
        }
        let epoch = st
            .get("epoch")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        let worker_pid = st
            .get("worker_pid")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0);
        let ready = st.get("phase").map(|v| v.as_str()) == Some("running")
            && epoch >= min_epoch
            && worker_pid != 0
            && worker_pid != old_pid
            && st.get("restoring").map(|v| v.as_str()) == Some("0")
            && st.get("in_flight").map(|v| v.as_str()) == Some("0")
            && st.get("pending_callbacks").map(|v| v.as_str()) == Some("0");
        if ready && killed_pids.iter().all(|p| !proc_exists(*p)) {
            return Ok(RecoveryInfo {
                epoch,
                worker_pid,
                status: st,
                fault_released,
                handoff_kills,
            });
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "timeout waiting for recovery old_epoch={old_epoch} old_pid={old_pid} last phase={:?} epoch={:?} pid={:?} restoring={:?} in_flight={:?} pending={:?} err={:?}",
                st.get("phase"),
                st.get("epoch"),
                st.get("worker_pid"),
                st.get("restoring"),
                st.get("in_flight"),
                st.get("pending_callbacks"),
                st.get("last_worker_error")
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[derive(Default)]
struct TimingStats {
    values: Vec<u64>,
}

impl TimingStats {
    fn push(&mut self, v: u64) {
        self.values.push(v);
    }

    fn summary(&self) -> String {
        if self.values.is_empty() {
            return "n=0".to_string();
        }
        let mut v = self.values.clone();
        v.sort_unstable();
        let sum: u64 = v.iter().sum();
        let avg = sum / v.len() as u64;
        format!(
            "n={} min={} avg={} max={}",
            v.len(),
            v.first().copied().unwrap_or(0),
            avg,
            v.last().copied().unwrap_or(0)
        )
    }
}

struct CycleData {
    frames: u32,
    a_observed: u32,
    restored_a: u32,
    b_verified: u32,
    kill_to_restored_ms: u64,
    b_commit_to_verified_ms: u64,
    cycle_ms: u64,
    detect_us: u64,
    recover_us: u64,
    old_pid: u32,
    new_pid: u32,
    old_epoch: u64,
    new_epoch: u64,
    fault: Option<String>,
    fault_released: bool,
    handoff_kills: u32,
    boundary_seq: Option<u64>,
}

fn run_cycle(
    harness: &mut Harness,
    cycle: u32,
    cfg: CourtConfig,
    completion_fault: Option<&str>,
) -> Result<CycleData, String> {
    let cycle_start = Instant::now();
    let frame_a = ((cfg.seed & 0xffff) as u32)
        .wrapping_add(0x1000)
        .wrapping_add(cycle.wrapping_mul(2))
        .wrapping_add(1);
    let frame_b = frame_a.wrapping_add(1);
    let stage = stage_for(cfg, cycle);
    let st0 = wait_status(
        &harness.dir,
        |s| {
            s.get("phase").map(|v| v == "running").unwrap_or(false)
                && s.get("in_flight").map(|v| v == "0").unwrap_or(false)
                && s.get("pending_callbacks")
                    .map(|v| v == "0")
                    .unwrap_or(false)
                && s.get("restoring").map(|v| v == "0").unwrap_or(false)
        },
        Duration::from_secs(15),
        &format!("cycle {cycle} start idle"),
    )?;
    let old_epoch = kv_u64(&st0, "epoch")?;
    let old_pid = kv_u32(&st0, "worker_pid")?;
    if harness.focus_key.is_some() {
        harness.check_authority_invariants(&st0, old_epoch, true)?;
    }

    let boundary_stage = matches!(
        stage,
        "submit"
            | "after_flip"
            | "retiring"
            | "capture_submit"
            | "capture_after_flip"
            | "capture_at_vblank"
    );
    if boundary_stage {
        fs::write(&harness.boundary_path, stage)
            .map_err(|e| format!("arm worker boundary {stage}: {e}"))?;
    }
    let mut armed_fault: Option<String> = None;
    if let Some(fault_name) = completion_fault {
        let r = ctl_cmd(&harness.dir, &format!("arm-fault {fault_name}"))?;
        if !r.starts_with("ok") {
            return Err(format!("arm-fault {fault_name} rejected: {r}"));
        }
        armed_fault = Some(fault_name.to_string());
        match fault_name {
            // The authority classifies an old-epoch completion as stale and an
            // unknown current-epoch sequence (including stale_seq injection) as
            // an ignored duplicate, matching the existing courts' counters.
            "before_completion_duplicate" | "before_completion_stale_seq" => {
                harness.expected_duplicates += 1
            }
            "before_completion_stale_epoch" => harness.expected_stale += 1,
            other => return Err(format!("unknown completion fault {other}")),
        }
    }
    if stage == "handoff" {
        let r = ctl_cmd(&harness.dir, "arm-fault before_ready_pause")?;
        if !r.starts_with("ok") {
            return Err(format!("arm-fault before_ready_pause rejected: {r}"));
        }
    }

    let surface = harness.client_surface;
    let client_pid = harness.client_pid;
    let mut boundary_seq: Option<u64> = None;
    let mut boundary_wb_fence: Option<String> = None;
    let t_kill: Instant;
    let mut recovery_mode: RecoveryMode = RecoveryMode::None;

    if boundary_stage {
        let client = harness
            .client
            .as_mut()
            .ok_or_else(|| "missing client".to_string())?;
        client.commits += 1;
        let expected_commit = client.commits;
        client.send_cmd(&format!("COMMIT {frame_a}"))?;
        let hit_path = {
            let mut s = harness.boundary_path.as_os_str().to_os_string();
            s.push(".hit");
            PathBuf::from(s)
        };
        let mut overwritten: Option<BTreeMap<String, String>> = None;
        let mut overwritten_keys = 0usize;
        let mut hit_text: Option<String> = None;
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if hit_text.is_none() && hit_path.exists() {
                let text =
                    fs::read_to_string(&hit_path).map_err(|e| format!("read boundary hit: {e}"))?;
                if text.contains("stage=") {
                    hit_text = Some(text);
                }
            }
            if overwritten.is_none() {
                while let Some(line) = client.try_recv_line()? {
                    let (tag, kv) = parse_kv_line(&line);
                    match tag.as_str() {
                        "OVERWRITTEN" => {
                            overwritten_keys = check_client_event(
                                &kv,
                                frame_a,
                                expected_commit,
                                surface,
                                client_pid,
                                "OVERWRITTEN",
                            )?;
                            overwritten = Some(kv);
                        }
                        "ERR" => {
                            return Err(format!(
                                "client error before boundary kill: {}",
                                kv.get("reason").cloned().unwrap_or(line)
                            ))
                        }
                        "DONE" => {
                            return Err(format!(
                            "cycle {cycle}: frame callback completed before {stage} boundary kill"
                        ))
                        }
                        _ => {}
                    }
                }
            }
            if hit_text.is_some() && overwritten.is_some() {
                break;
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "cycle {cycle}: timeout waiting for boundary {stage} hit+overwrite (hit={} overwritten={})",
                    hit_text.is_some(),
                    overwritten.is_some()
                ));
            }
            client.check_alive()?;
            std::thread::sleep(Duration::from_millis(5));
        }
        let hit_text = hit_text.unwrap_or_default();
        let hit_kv = parse_evidence_line(&hit_text);
        if kv_str(&hit_kv, "stage")? != stage {
            return Err(format!("boundary hit stage mismatch: {hit_text}"));
        }
        if kv_u64(&hit_kv, "epoch")? != old_epoch {
            return Err(format!("boundary hit epoch mismatch: {hit_text}"));
        }
        if kv_u32(&hit_kv, "pid")? != old_pid {
            return Err(format!("boundary hit pid mismatch: {hit_text}"));
        }
        boundary_seq = Some(kv_u64(&hit_kv, "seq")?);
        if cfg.keeper_pending {
            let wb_state = kv_str(&hit_kv, "wb_fence")
                .map(|s| s.to_string())
                .map_err(|_| format!("capture boundary hit missing wb_fence: {hit_text}"))?;
            if wb_state != "pending" && wb_state != "signaled" {
                return Err(format!(
                    "capture boundary hit invalid wb_fence={wb_state}: {hit_text}"
                ));
            }
            *harness.keeper_hits.entry(stage.to_string()).or_insert(0) += 1;
            if wb_state == "pending" {
                harness.keeper_wb_pending_hits = harness.keeper_wb_pending_hits.saturating_add(1);
                *harness
                    .keeper_stage_pending
                    .entry(stage.to_string())
                    .or_insert(0) += 1;
            } else {
                harness.keeper_wb_signaled_hits = harness.keeper_wb_signaled_hits.saturating_add(1);
            }
            boundary_wb_fence = Some(wb_state);
        }
        let st_pre = ctl_status(&harness.dir)?;
        harness.check_authority_identity(&st_pre, false)?;
        let focus = st_pre
            .get("keyboard_focus")
            .cloned()
            .unwrap_or_else(|| "-".to_string());
        if focus == "-" {
            return Err("keyboard focus not established after first commit".to_string());
        }
        if let Some(existing) = &harness.focus_key {
            if existing != &focus {
                return Err(format!(
                    "keyboard_focus changed before kill: {focus} != {existing}"
                ));
            }
        } else {
            harness.focus_key = Some(focus);
        }
        let _ = overwritten;

        t_kill = Instant::now();
        kill_pid(old_pid)?;
        let _ = fs::remove_file(&hit_path);
        let _ = fs::remove_file(&harness.boundary_path);
        recovery_mode = if armed_fault.is_some() {
            RecoveryMode::ReleaseCompletionFault
        } else {
            RecoveryMode::None
        };
        let rec = wait_recovery(
            harness,
            old_epoch,
            old_pid,
            recovery_mode,
            Duration::from_secs(30),
        )?;
        if rec.epoch != old_epoch + 1 {
            return Err(format!(
                "cycle {cycle}: expected epoch {} got {} after {stage} kill",
                old_epoch + 1,
                rec.epoch
            ));
        }
        let client = harness.client.as_mut().unwrap();
        let done = client.expect_tag("DONE", Duration::from_secs(45))?;
        let done_keys =
            check_client_event(&done, frame_a, expected_commit, surface, client_pid, "DONE")?;
        let enters = kv_u64(&done, "enters")?;
        let leaves = kv_u64(&done, "leaves")?;
        if enters == 0 || leaves != 0 || kv_u32(&done, "enter_surface")? != surface {
            return Err(format!(
                "client focus state wrong after {stage} recovery: enters={enters} leaves={leaves} line={done:?}"
            ));
        }
        harness.client.as_mut().unwrap().last_keys = done_keys.max(overwritten_keys);

        // The restored A must be freshly written by the replacement epoch (the
        // oracle cleared its target on the new worker handshake).
        oracle_verify(harness, frame_a)?;
        let kill_to_restored_ms = t_kill.elapsed().as_millis() as u64;
        let st_after = ctl_status(&harness.dir)?;
        harness.check_authority_invariants(&st_after, rec.epoch, true)?;
        if cfg.keeper_pending {
            harness.check_keeper_alive()?;
            emit(
                "keeper_pending_kill",
                &format!(
                    "cycle={cycle} stage={stage} old_epoch={old_epoch} new_epoch={} old_pid={old_pid} new_pid={} wb_fence_at_kill={} keeper_pid={} keeper_alive=yes replacement_master=acquired restored_A=exact oracle=exact writeback_healthy=yes",
                    rec.epoch,
                    rec.worker_pid,
                    boundary_wb_fence.as_deref().unwrap_or("unknown"),
                    harness.keeper_pid
                ),
            );
        }
        let detect_us = kv_u64(&rec.status, "last_detect_us").unwrap_or(0);
        let recover_us = kv_u64(&rec.status, "last_recover_us").unwrap_or(0);
        emit(
            "cycle_recovery",
            &format!(
                "cycle={cycle} stage={stage} old_epoch={old_epoch} new_epoch={} old_pid={old_pid} new_pid={} boundary_seq={} kill_to_restored_ms={kill_to_restored_ms} detect_us={detect_us} recover_us={recover_us} restored=A oracle=exact",
                rec.epoch, rec.worker_pid, boundary_seq.unwrap_or(0)
            ),
        );

        // Commit B over the original connection.
        let b_start = Instant::now();
        {
            let client = harness.client.as_mut().unwrap();
            client_commit_normal(client, frame_b, surface, client_pid, true)?;
        }
        let b_commit_to_verified_ms = b_start.elapsed().as_millis() as u64;
        oracle_verify(harness, frame_b)?;
        let _ = client_synthetic_key_check(harness, Some(frame_a))?;
        let st_end = ctl_status(&harness.dir)?;
        harness.check_authority_invariants(&st_end, rec.epoch, true)?;
        if kv_u64(&st_end, "stale_rejected")? != harness.expected_stale
            || kv_u64(&st_end, "duplicates_ignored")? != harness.expected_duplicates
        {
            return Err(format!(
                "cycle {cycle}: stale/duplicate counters stale={} dup={} expected={}/{}",
                kv_u64(&st_end, "stale_rejected")?,
                kv_u64(&st_end, "duplicates_ignored")?,
                harness.expected_stale,
                harness.expected_duplicates
            ));
        }
        let expected_ev = expected_cycle_evidence(stage);
        let recs = collect_evidence(
            &harness.evidence_path,
            &mut harness.evidence_offset,
            expected_ev,
            Duration::from_secs(10),
        )?;
        validate_evidence_batch(
            &mut harness.tracker,
            &recs,
            expected_ev,
            Some(stage),
            old_epoch,
            old_pid,
            harness.keeper_mode,
        )?;
        return Ok(CycleData {
            frames: 2,
            a_observed: 0,
            restored_a: 1,
            b_verified: 1,
            kill_to_restored_ms,
            b_commit_to_verified_ms,
            cycle_ms: cycle_start.elapsed().as_millis() as u64,
            detect_us,
            recover_us,
            old_pid,
            new_pid: rec.worker_pid,
            old_epoch,
            new_epoch: rec.epoch,
            fault: armed_fault,
            fault_released: rec.fault_released,
            handoff_kills: rec.handoff_kills,
            boundary_seq,
        });
    }

    // Idle / handoff: commit A completely first, observe A, then kill.
    {
        let client = harness.client.as_mut().unwrap();
        client_commit_normal(client, frame_a, surface, client_pid, true)?;
    }
    let st_pre = ctl_status(&harness.dir)?;
    harness.check_authority_identity(&st_pre, false)?;
    let focus = st_pre
        .get("keyboard_focus")
        .cloned()
        .unwrap_or_else(|| "-".to_string());
    if focus == "-" {
        return Err("keyboard focus not established after first commit".to_string());
    }
    if let Some(existing) = &harness.focus_key {
        if existing != &focus {
            return Err(format!(
                "keyboard_focus changed before kill: {focus} != {existing}"
            ));
        }
    } else {
        harness.focus_key = Some(focus);
    }
    oracle_verify(harness, frame_a)?;

    t_kill = Instant::now();
    if stage == "handoff" {
        recovery_mode = RecoveryMode::Handoff;
    } else if armed_fault.is_some() {
        recovery_mode = RecoveryMode::ReleaseCompletionFault;
    }
    kill_pid(old_pid)?;
    let rec = wait_recovery(
        harness,
        old_epoch,
        old_pid,
        recovery_mode,
        Duration::from_secs(30),
    )?;
    let expected_epoch = if stage == "handoff" {
        old_epoch + 2
    } else {
        old_epoch + 1
    };
    if rec.epoch != expected_epoch {
        return Err(format!(
            "cycle {cycle}: expected epoch {expected_epoch} got {} after {stage} kill",
            rec.epoch
        ));
    }
    if stage == "handoff" && rec.handoff_kills != 1 {
        return Err(format!(
            "cycle {cycle}: handoff expected 1 replacement kill, got {}",
            rec.handoff_kills
        ));
    }
    // Restored A must be freshly written after the replacement worker cleared
    // the oracle target on handshake.
    oracle_verify(harness, frame_a)?;
    let kill_to_restored_ms = t_kill.elapsed().as_millis() as u64;
    let st_after = ctl_status(&harness.dir)?;
    harness.check_authority_invariants(&st_after, rec.epoch, true)?;
    let detect_us = kv_u64(&rec.status, "last_detect_us").unwrap_or(0);
    let recover_us = kv_u64(&rec.status, "last_recover_us").unwrap_or(0);
    emit(
        "cycle_recovery",
        &format!(
            "cycle={cycle} stage={stage} old_epoch={old_epoch} new_epoch={} old_pid={old_pid} new_pid={} boundary_seq=0 kill_to_restored_ms={kill_to_restored_ms} detect_us={detect_us} recover_us={recover_us} restored=A oracle=exact handoff_kills={}",
            rec.epoch, rec.worker_pid, rec.handoff_kills
        ),
    );
    // Synthetic key delivery to the original focus after recovery.
    let _ = client_synthetic_key_check(harness, Some(frame_a))?;
    let st_after = ctl_status(&harness.dir)?;
    harness.check_authority_invariants(&st_after, rec.epoch, true)?;

    let b_start = Instant::now();
    {
        let client = harness.client.as_mut().unwrap();
        client_commit_normal(client, frame_b, surface, client_pid, true)?;
    }
    let b_commit_to_verified_ms = b_start.elapsed().as_millis() as u64;
    oracle_verify(harness, frame_b)?;
    let st_end = ctl_status(&harness.dir)?;
    harness.check_authority_invariants(&st_end, rec.epoch, true)?;
    if kv_u64(&st_end, "stale_rejected")? != harness.expected_stale
        || kv_u64(&st_end, "duplicates_ignored")? != harness.expected_duplicates
    {
        return Err(format!(
            "cycle {cycle}: stale/duplicate counters stale={} dup={} expected={}/{}",
            kv_u64(&st_end, "stale_rejected")?,
            kv_u64(&st_end, "duplicates_ignored")?,
            harness.expected_stale,
            harness.expected_duplicates
        ));
    }
    let expected_ev = expected_cycle_evidence(stage);
    let recs = collect_evidence(
        &harness.evidence_path,
        &mut harness.evidence_offset,
        expected_ev,
        Duration::from_secs(10),
    )?;
    validate_evidence_batch(
        &mut harness.tracker,
        &recs,
        expected_ev,
        None,
        old_epoch,
        old_pid,
        harness.keeper_mode,
    )?;
    Ok(CycleData {
        frames: 3,
        a_observed: 1,
        restored_a: 1,
        b_verified: 1,
        kill_to_restored_ms,
        b_commit_to_verified_ms,
        cycle_ms: cycle_start.elapsed().as_millis() as u64,
        detect_us,
        recover_us,
        old_pid,
        new_pid: rec.worker_pid,
        old_epoch,
        new_epoch: rec.epoch,
        fault: armed_fault,
        fault_released: rec.fault_released,
        handoff_kills: rec.handoff_kills,
        boundary_seq,
    })
}

// ---------------------------------------------------------------------------
// Extra phase: second real client disconnects during recovery
// ---------------------------------------------------------------------------

fn run_disconnect_phase(harness: &mut Harness, last_frame: u32) -> Result<(u32, u64), String> {
    let st = ctl_status(&harness.dir)?;
    let epoch = kv_u64(&st, "epoch")?;
    let worker_pid = kv_u32(&st, "worker_pid")?;
    let base = 0x1000u32.wrapping_add((harness.tracker.total_acks as u32) & 0xFFFF);
    let frame_c = base.wrapping_add(0x7000);
    let frame_d = frame_c.wrapping_add(1);
    let mut client2 = ClientProc::spawn(&harness.wayland_socket)?;
    let conn2 = {
        let st2 = ctl_status(&harness.dir)?;
        if kv_u64(&st2, "accepted_connections")? != harness.accepted_base + 1
            || kv_u64(&st2, "active_connections")? != 2
        {
            return Err(format!(
                "second client connection state unexpected: accepted={:?} active={:?} ids={:?}",
                st2.get("accepted_connections"),
                st2.get("active_connections"),
                st2.get("active_connection_ids")
            ));
        }
        let ids = st2
            .get("active_connection_ids")
            .cloned()
            .unwrap_or_default();
        let parts: Vec<&str> = ids.split(',').collect();
        if parts.len() != 2 || !parts.contains(&harness.conn_ids.as_str()) {
            return Err(format!(
                "active connection ids unexpected after second client: {ids}"
            ));
        }
        parts
            .iter()
            .find(|p| **p != harness.conn_ids)
            .map(|s| s.to_string())
            .ok_or_else(|| "could not identify second connection id".to_string())?
    };
    emit(
        "disconnect_phase_start",
        &format!(
            "second_client_pid={} second_conn={conn2} surface={} first_conn={}",
            client2.pid, client2.surface, harness.conn_ids
        ),
    );
    let c2_surface = client2.surface;
    let c2_pid = client2.pid;
    let (ov_c, done_c) = client_commit_normal(&mut client2, frame_c, c2_surface, c2_pid, true)?;
    let _ = (ov_c, done_c);
    oracle_verify(harness, frame_c)?;
    let st_focus2 = ctl_status(&harness.dir)?;
    let focus2 = st_focus2
        .get("keyboard_focus")
        .cloned()
        .unwrap_or_else(|| "-".to_string());
    if !focus2.starts_with(&format!("{conn2}:")) {
        return Err(format!(
            "focus did not move to second client: focus={focus2} second_conn={conn2}"
        ));
    }
    emit(
        "disconnect_phase_second_focus",
        &format!("focus={focus2} frame={frame_c:#x} oracle=exact"),
    );

    // Arm a before-ready pause for the replacement so the second client can
    // disconnect deterministically while the authority is recovering.
    let r = ctl_cmd(&harness.dir, "arm-fault before_ready_pause")?;
    if !r.starts_with("ok") {
        return Err(format!("arm-fault before_ready_pause rejected: {r}"));
    }
    kill_pid(worker_pid)?;
    // Wait for the paused replacement marker.
    let deadline = Instant::now() + Duration::from_secs(15);
    let replacement_pid = loop {
        let s = ctl_status(&harness.dir)?;
        let marker = s.get("fault_marker").map(|v| v.as_str()).unwrap_or("-");
        if marker != "-" && Path::new(marker).exists() {
            let wp = kv_u32(&s, "worker_pid")?;
            let text = fs::read_to_string(marker).unwrap_or_default();
            if wp != 0 && wp != worker_pid && text.contains("BeforeReady") {
                break wp;
            }
        }
        if Instant::now() >= deadline {
            return Err("timeout waiting for paused replacement in disconnect phase".to_string());
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    // Second client disconnects while recovery is paused.
    client2.send_cmd("QUIT")?;
    let quit_deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match client2.child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < quit_deadline => {
                std::thread::sleep(Duration::from_millis(5))
            }
            _ => {
                let _ = client2.child.kill();
                let _ = client2.child.wait();
                break;
            }
        }
    }
    drop(client2);
    // Authority must observe the disconnect while the replacement is paused:
    // scene falls back to client1's last frame and focus returns to client1.
    let st_after_disconnect = wait_status(
        &harness.dir,
        |s| {
            s.get("active_connections").map(|v| v.as_str()) == Some("1")
                && s.get("active_connection_ids")
                    .map(|v| v.as_str() == harness.conn_ids.as_str())
                    .unwrap_or(false)
                && s.get("keyboard_focus")
                    .map(|v| Some(v.as_str()) == harness.focus_key.as_deref())
                    .unwrap_or(false)
        },
        Duration::from_secs(15),
        "second client disconnect observed during paused recovery",
    )?;
    if kv_u64(&st_after_disconnect, "accepted_connections")? != harness.accepted_base + 1 {
        return Err("unexpected accepted connection count during disconnect phase".to_string());
    }
    harness.accepted_base += 1;
    emit(
        "disconnect_during_recovery",
        &format!(
            "second_conn={conn2} replacement_pid={replacement_pid} paused=BeforeReady active_connections=1 focus=first_client accepted_total={} no_first_client_reconnect=yes",
            harness.accepted_base
        ),
    );
    // Release the paused replacement; it must restore client1's scene.
    let r = ctl_cmd(&harness.dir, "release-fault")?;
    if !r.starts_with("ok") {
        return Err(format!("release-fault rejected: {r}"));
    }
    let rec = wait_status(
        &harness.dir,
        |s| {
            s.get("phase").map(|v| v == "running").unwrap_or(false)
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0)
                    > epoch
                && s.get("in_flight").map(|v| v.as_str()) == Some("0")
                && s.get("pending_callbacks").map(|v| v.as_str()) == Some("0")
        },
        Duration::from_secs(30),
        "recovery after second client disconnect",
    )?;
    let new_epoch = kv_u64(&rec, "epoch")?;
    harness.check_authority_invariants(&rec, new_epoch, true)?;
    // The restored worker must show client1's last campaign frame (not the
    // disconnected second client's frame) after the authority removed the
    // second surface while the replacement was paused. Verify it through the
    // oracle before client1 commits frame_d.
    oracle_verify(harness, last_frame)?;
    emit(
        "disconnect_phase_restored",
        &format!(
            "restored_client1_frame={last_frame:#x} oracle=exact new_epoch={new_epoch} second_client_surface_removed=yes"
        ),
    );
    let st_post = ctl_status(&harness.dir)?;
    harness.check_authority_invariants(&st_post, new_epoch, true)?;
    // Verify client1 continues to receive input and commits frame_d.
    let _ = client_synthetic_key_check(harness, None)?;
    let (ov_d, done_d) = {
        let client = harness.client.as_mut().unwrap();
        client_commit_normal(
            client,
            frame_d,
            harness.client_surface,
            harness.client_pid,
            false,
        )?
    };
    let _ = ov_d;
    let enters = kv_u64(&done_d, "enters")?;
    let leaves = kv_u64(&done_d, "leaves")?;
    if enters < 2 || leaves < 1 {
        return Err(format!(
            "first client did not observe focus leave/return across second client: enters={enters} leaves={leaves}"
        ));
    }
    oracle_verify(harness, frame_d)?;
    // Worker evidence for this phase: old worker presented C (1), the paused
    // replacement started once (epoch+1) and after release restored client1's
    // last frame, then client1 presented D: 1 new start, 3 preps/retires/acks.
    let expected = EvidenceCounts {
        starts: 1,
        boundaries: 0,
        preps: 3,
        retires: 3,
        acks: 3,
    };
    let recs = collect_evidence(
        &harness.evidence_path,
        &mut harness.evidence_offset,
        expected,
        Duration::from_secs(10),
    )?;
    validate_evidence_batch(
        &mut harness.tracker,
        &recs,
        expected,
        None,
        epoch,
        worker_pid,
        harness.keeper_mode,
    )?;
    emit(
        "disconnect_phase_done",
        &format!(
            "new_epoch={new_epoch} second_disconnected=yes restored_client1_frame={last_frame:#x} oracle=exact client1_frame_d={frame_d:#x} oracle=exact focus_restored=yes"
        ),
    );
    Ok((frame_d, new_epoch))
}

// ---------------------------------------------------------------------------
// Deterministic worker fault matrix (guest-test-only injection hooks)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
enum FaultExpect {
    Retry {
        phase: &'static str,
        attempts: u64,
        retries: usize,
    },
    Exhausted {
        retries: usize,
    },
    AfterCommit {
        phase: &'static str,
    },
    RetireGetfb2Error,
    RetireStillPresent,
}

struct FaultCase {
    name: &'static str,
    spec: &'static str,
    expect: FaultExpect,
}

const FAULT_CASES: &[FaultCase] = &[
    FaultCase {
        name: "before_commit_retry_scanout",
        spec: "kind=before_commit_error frame_seq=2 attempts=1 phase=scanout",
        expect: FaultExpect::Retry {
            phase: "scanout",
            attempts: 2,
            retries: 1,
        },
    },
    FaultCase {
        name: "before_commit_retry_capture",
        spec: "kind=before_commit_error frame_seq=2 attempts=1 phase=capture",
        expect: FaultExpect::Retry {
            phase: "capture",
            attempts: 2,
            retries: 1,
        },
    },
    FaultCase {
        name: "before_commit_exhausted",
        spec: "kind=before_commit_error frame_seq=2 attempts=3 phase=scanout",
        expect: FaultExpect::Exhausted { retries: 3 },
    },
    FaultCase {
        name: "missing_crtc_fence",
        spec: "kind=missing_crtc_fence frame_seq=2 phase=scanout",
        expect: FaultExpect::AfterCommit { phase: "scanout" },
    },
    FaultCase {
        name: "missing_wb_fence",
        spec: "kind=missing_wb_fence frame_seq=2 phase=capture",
        expect: FaultExpect::AfterCommit { phase: "capture" },
    },
    FaultCase {
        name: "delayed_flip",
        spec: "kind=delayed_flip frame_seq=2 phase=scanout",
        expect: FaultExpect::AfterCommit { phase: "scanout" },
    },
    FaultCase {
        name: "delayed_vblank",
        spec: "kind=delayed_vblank frame_seq=2 phase=scanout",
        expect: FaultExpect::AfterCommit { phase: "scanout" },
    },
    FaultCase {
        name: "fence_not_signaled",
        spec: "kind=fence_not_signaled frame_seq=2 phase=scanout",
        expect: FaultExpect::AfterCommit { phase: "scanout" },
    },
    FaultCase {
        name: "fence_wait_error",
        spec: "kind=fence_wait_error frame_seq=2 phase=scanout",
        expect: FaultExpect::AfterCommit { phase: "scanout" },
    },
    FaultCase {
        name: "vblank_ioctl_error",
        spec: "kind=vblank_ioctl_error frame_seq=2 phase=scanout",
        expect: FaultExpect::AfterCommit { phase: "scanout" },
    },
    FaultCase {
        name: "crtc_seq_error",
        spec: "kind=crtc_seq_error frame_seq=2 phase=scanout",
        expect: FaultExpect::AfterCommit { phase: "scanout" },
    },
    FaultCase {
        name: "retire_getfb2_error",
        spec: "kind=retire_getfb2_error frame_seq=2",
        expect: FaultExpect::RetireGetfb2Error,
    },
    FaultCase {
        name: "retire_still_present",
        spec: "kind=retire_still_present frame_seq=2",
        expect: FaultExpect::RetireStillPresent,
    },
];

fn read_evidence_records(path: &Path) -> Result<Vec<BTreeMap<String, String>>, String> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("read worker evidence: {}", io_err(&e))),
    };
    Ok(text.lines().map(parse_evidence_line).collect())
}

fn filter_evidence<'a>(
    recs: &'a [BTreeMap<String, String>],
    epoch: u64,
    kind: &str,
    frame_seq: Option<u64>,
) -> Vec<&'a BTreeMap<String, String>> {
    recs.iter()
        .filter(|rec| {
            rec.get("kind").map(|s| s.as_str()) == Some(kind)
                && rec.get("epoch").and_then(|v| v.parse::<u64>().ok()) == Some(epoch)
                && match frame_seq {
                    Some(seq) => {
                        rec.get("frame_seq").and_then(|v| v.parse::<u64>().ok()) == Some(seq)
                    }
                    None => true,
                }
        })
        .collect()
}

fn wait_evidence_records(
    path: &Path,
    timeout: Duration,
    predicate: impl Fn(&[BTreeMap<String, String>]) -> bool,
) -> Result<Vec<BTreeMap<String, String>>, String> {
    let deadline = Instant::now() + timeout;
    loop {
        let recs = read_evidence_records(path)?;
        if predicate(&recs) {
            return Ok(recs);
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "timeout waiting for fault-matrix evidence ({} records)",
                recs.len()
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn require_fault_field(
    rec: &BTreeMap<String, String>,
    key: &str,
    want: &str,
    case: &str,
) -> Result<(), String> {
    let got = kv_str(rec, key)?;
    if got != want {
        return Err(format!("fault case {case}: field {key}={got} want={want}"));
    }
    Ok(())
}

fn require_hit(rec: &BTreeMap<String, String>, case: &str) -> Result<(), String> {
    if kv_str(rec, "hit")? == "none" || kv_u64(rec, "hits")? == 0 {
        return Err(format!(
            "fault case {case}: injection hit counter was not recorded (>0 required)"
        ));
    }
    Ok(())
}

fn run_fault_matrix(harness: &mut Harness, cfg: CourtConfig) -> Result<(), String> {
    let matrix_start = Instant::now();
    let surface = harness.client_surface;
    let client_pid = harness.client_pid;

    let mut last_frame = ((cfg.seed & 0xffff) as u32).wrapping_add(0x4000);
    {
        let client = harness
            .client
            .as_mut()
            .ok_or_else(|| "missing main client".to_string())?;
        client_commit_normal(client, last_frame, surface, client_pid, true)?;
    }
    let st_warm = ctl_status(&harness.dir)?;
    harness.check_authority_identity(&st_warm, false)?;
    let focus = st_warm.get("keyboard_focus").cloned().unwrap_or_default();
    if focus.is_empty() || focus == "-" {
        return Err("fault matrix: keyboard focus not established".to_string());
    }
    harness.focus_key = Some(focus);
    oracle_verify(harness, last_frame)?;
    harness.capture_warmup();
    let base_stale = kv_u64(&st_warm, "stale_rejected")?;
    let base_dups = kv_u64(&st_warm, "duplicates_ignored")?;

    let mut executed = 0u32;
    let mut retry_receipts = 0u64;
    let mut uncertain_receipts = 0u64;
    let mut exhausted_receipts = 0u64;
    let mut retire_rejected_receipts = 0u64;
    let mut fatal_epochs = 0u64;
    let mut replacement_epochs = 0u64;
    let mut per_case_times: Vec<(&'static str, u64)> = Vec::new();

    for (idx, case) in FAULT_CASES.iter().enumerate() {
        let case_start = Instant::now();
        if matrix_start.elapsed() > Duration::from_secs(cfg.max_seconds) {
            return Err(format!(
                "fault matrix duration cap reached after {idx} cases: elapsed={}s max_seconds={}",
                matrix_start.elapsed().as_secs(),
                cfg.max_seconds
            ));
        }
        let st = wait_status(
            &harness.dir,
            |s| {
                s.get("phase").map(|v| v == "running").unwrap_or(false)
                    && s.get("in_flight").map(|v| v == "0").unwrap_or(false)
                    && s.get("pending_callbacks")
                        .map(|v| v == "0")
                        .unwrap_or(false)
                    && s.get("restoring").map(|v| v == "0").unwrap_or(false)
            },
            Duration::from_secs(15),
            &format!("fault case {} start idle", case.name),
        )?;
        let old_epoch = kv_u64(&st, "epoch")?;
        let old_pid = kv_u32(&st, "worker_pid")?;
        harness.check_authority_invariants(&st, old_epoch, true)?;
        let fault_epoch = old_epoch + 1;
        let spec = format!("epoch={fault_epoch} {}\n", case.spec);
        fs::write(&harness.fault_path, spec.as_bytes())
            .map_err(|e| format!("write fault spec {}: {e}", case.name))?;
        kill_pid(old_pid)?;
        let rec = wait_recovery(
            harness,
            old_epoch,
            old_pid,
            RecoveryMode::None,
            Duration::from_secs(30),
        )?;
        if rec.epoch != fault_epoch {
            return Err(format!(
                "fault case {}: expected worker epoch {fault_epoch}, got {}",
                case.name, rec.epoch
            ));
        }
        let fault_pid = rec.worker_pid;
        oracle_verify(harness, last_frame)?;
        let st_restored = ctl_status(&harness.dir)?;
        harness.check_authority_invariants(&st_restored, fault_epoch, true)?;

        let frame_t = last_frame.wrapping_add(1);
        {
            let client = harness
                .client
                .as_mut()
                .ok_or_else(|| "missing main client".to_string())?;
            client_commit_normal(client, frame_t, surface, client_pid, true)?;
        }

        let fatal = !matches!(case.expect, FaultExpect::Retry { .. });
        let expected_epoch = if fatal { fault_epoch + 1 } else { fault_epoch };
        let recs = wait_evidence_records(
            &harness.evidence_path,
            Duration::from_secs(10),
            |recs| match case.expect {
                FaultExpect::Retry { .. } => {
                    !filter_evidence(recs, fault_epoch, "ack", Some(2)).is_empty()
                }
                FaultExpect::Exhausted { .. } => {
                    !filter_evidence(recs, fault_epoch, "retry_exhausted", Some(2)).is_empty()
                        && !filter_evidence(recs, expected_epoch, "ack", Some(1)).is_empty()
                }
                FaultExpect::AfterCommit { .. } => {
                    !filter_evidence(recs, fault_epoch, "uncertain", Some(2)).is_empty()
                        && !filter_evidence(recs, expected_epoch, "ack", Some(1)).is_empty()
                }
                FaultExpect::RetireGetfb2Error | FaultExpect::RetireStillPresent => {
                    !filter_evidence(recs, fault_epoch, "retire_rejected", Some(2)).is_empty()
                        && !filter_evidence(recs, expected_epoch, "ack", Some(1)).is_empty()
                }
            },
        )?;

        let st_after = wait_status(
            &harness.dir,
            |s| {
                let pid = s
                    .get("worker_pid")
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(0);
                let pid_ok = if fatal {
                    pid != 0 && pid != fault_pid
                } else {
                    pid == fault_pid
                };
                s.get("phase").map(|v| v == "running").unwrap_or(false)
                    && s.get("restoring").map(|v| v == "0").unwrap_or(false)
                    && s.get("in_flight").map(|v| v == "0").unwrap_or(false)
                    && s.get("pending_callbacks")
                        .map(|v| v == "0")
                        .unwrap_or(false)
                    && s.get("epoch").and_then(|v| v.parse::<u64>().ok()) == Some(expected_epoch)
                    && pid_ok
            },
            Duration::from_secs(20),
            &format!("fault case {} settled state", case.name),
        )?;
        harness.check_authority_invariants(&st_after, expected_epoch, true)?;
        let after_pid = kv_u32(&st_after, "worker_pid")?;
        if fatal {
            if after_pid == fault_pid {
                return Err(format!(
                    "fault case {}: worker epoch was not replaced after fatal fault",
                    case.name
                ));
            }
            replacement_epochs += 1;
        } else if after_pid != fault_pid {
            return Err(format!(
                "fault case {}: soft retry unexpectedly replaced worker",
                case.name
            ));
        }
        oracle_verify(harness, frame_t)?;

        if filter_evidence(&recs, fault_epoch, "start", None).len() != 1 {
            return Err(format!(
                "fault case {}: faulted epoch missing single start receipt",
                case.name
            ));
        }
        if filter_evidence(&recs, fault_epoch, "prep", Some(1)).len() != 1 {
            return Err(format!(
                "fault case {}: replacement epoch did not restore the pre-fault frame",
                case.name
            ));
        }
        let case_ms = case_start.elapsed().as_millis() as u64;
        match case.expect {
            FaultExpect::Retry {
                phase,
                attempts,
                retries,
            } => {
                let prep = filter_evidence(&recs, fault_epoch, "prep", Some(2));
                if prep.len() != 1 {
                    return Err(format!(
                        "fault case {}: expected one prep for retried frame",
                        case.name
                    ));
                }
                let got_attempts = kv_u64(prep[0], "attempts")?;
                if got_attempts != attempts {
                    return Err(format!(
                        "fault case {}: prep attempts={got_attempts} want={attempts}",
                        case.name
                    ));
                }
                let retry = filter_evidence(&recs, fault_epoch, "retry", Some(2));
                if retry.len() != retries {
                    return Err(format!(
                        "fault case {}: retry receipts={} want={retries}",
                        case.name,
                        retry.len()
                    ));
                }
                for r in &retry {
                    require_fault_field(r, "class", "before_commit", case.name)?;
                    require_fault_field(r, "phase", phase, case.name)?;
                    require_fault_field(r, "reused_pending", "0", case.name)?;
                    if kv_u64(r, "before_commit_retries")? == 0 {
                        return Err(format!(
                            "fault case {}: retry receipt lacks before_commit_retries",
                            case.name
                        ));
                    }
                    require_hit(r, case.name)?;
                }
                if filter_evidence(&recs, fault_epoch, "retire", Some(2)).len() != 1
                    || filter_evidence(&recs, fault_epoch, "ack", Some(2)).len() != 1
                {
                    return Err(format!(
                        "fault case {}: retried frame missing retire/ack evidence",
                        case.name
                    ));
                }
                for kind in ["uncertain", "retry_exhausted", "retire_rejected"] {
                    if !filter_evidence(&recs, fault_epoch, kind, Some(2)).is_empty() {
                        return Err(format!(
                            "fault case {}: unexpected {kind} receipt for retried frame",
                            case.name
                        ));
                    }
                }
                retry_receipts += retry.len() as u64;
                emit(
                    "fault_case",
                    &format!(
                        "case={} idx={idx} outcome=soft_retry phase={phase} attempts={got_attempts} retry_receipts={} before_commit_bounded=yes reused_pending=0 no_fake_evidence=yes oracle=exact epoch={fault_epoch} worker_replaced=no case_ms={case_ms}",
                        case.name,
                        retry.len()
                    ),
                );
            }
            FaultExpect::Exhausted { retries } => {
                let retry = filter_evidence(&recs, fault_epoch, "retry", Some(2));
                if retry.len() != retries {
                    return Err(format!(
                        "fault case {}: retry receipts={} want={retries}",
                        case.name,
                        retry.len()
                    ));
                }
                for r in &retry {
                    require_fault_field(r, "class", "before_commit", case.name)?;
                    require_fault_field(r, "reused_pending", "0", case.name)?;
                    if kv_u64(r, "before_commit_retries")? == 0 {
                        return Err(format!(
                            "fault case {}: retry receipt lacks before_commit_retries",
                            case.name
                        ));
                    }
                }
                if kv_u64(retry.last().unwrap(), "before_commit_retries")? != retries as u64 {
                    return Err(format!(
                        "fault case {}: bounded retry count mismatch",
                        case.name
                    ));
                }
                let ex = filter_evidence(&recs, fault_epoch, "retry_exhausted", Some(2));
                if ex.len() != 1 {
                    return Err(format!(
                        "fault case {}: expected one retry_exhausted receipt",
                        case.name
                    ));
                }
                require_fault_field(ex[0], "reused_pending", "0", case.name)?;
                require_fault_field(ex[0], "retire_evidence", "none", case.name)?;
                require_fault_field(ex[0], "fatal_epoch", "yes", case.name)?;
                require_hit(ex[0], case.name)?;
                for kind in ["prep", "retire", "ack"] {
                    if !filter_evidence(&recs, fault_epoch, kind, Some(2)).is_empty() {
                        return Err(format!(
                            "fault case {}: fake {kind} evidence after exhausted before-commit failure",
                            case.name
                        ));
                    }
                }
                if !filter_evidence(&recs, fault_epoch, "uncertain", Some(2)).is_empty() {
                    return Err(format!(
                        "fault case {}: before-commit exhaustion misclassified as after-commit",
                        case.name
                    ));
                }
                retry_receipts += retry.len() as u64;
                exhausted_receipts += 1;
                fatal_epochs += 1;
                emit(
                    "fault_case",
                    &format!(
                        "case={} idx={idx} outcome=before_commit_exhausted retry_receipts={} attempts={retries} fatal_epoch=yes reused_pending=0 no_fake_evidence=yes oracle=exact epoch={fault_epoch} replacement_epoch={expected_epoch} case_ms={case_ms}",
                        case.name,
                        retry.len()
                    ),
                );
            }
            FaultExpect::AfterCommit { phase } => {
                let unc = filter_evidence(&recs, fault_epoch, "uncertain", Some(2));
                if unc.len() != 1 {
                    return Err(format!(
                        "fault case {}: expected one after-commit uncertain receipt",
                        case.name
                    ));
                }
                let u = unc[0];
                require_fault_field(u, "class", "after_commit", case.name)?;
                require_fault_field(u, "phase", phase, case.name)?;
                require_fault_field(u, "reused_pending", "0", case.name)?;
                require_fault_field(u, "retire_evidence", "none", case.name)?;
                require_fault_field(u, "fatal_epoch", "yes", case.name)?;
                if kv_u64(u, "after_commit_uncertain")? != 1 {
                    return Err(format!(
                        "fault case {}: after_commit_uncertain counter not 1",
                        case.name
                    ));
                }
                let fb = kv_u32(u, "fb")?;
                if fb == 0 || kv_u32(u, "quarantined_fb")? != fb {
                    return Err(format!(
                        "fault case {}: uncertain fb not recorded as quarantined",
                        case.name
                    ));
                }
                require_hit(u, case.name)?;
                if !filter_evidence(&recs, fault_epoch, "retry", Some(2)).is_empty() {
                    return Err(format!(
                        "fault case {}: after-commit uncertainty was blindly retried",
                        case.name
                    ));
                }
                for kind in ["prep", "retire", "ack"] {
                    if !filter_evidence(&recs, fault_epoch, kind, Some(2)).is_empty() {
                        return Err(format!(
                            "fault case {}: fake {kind} evidence after after-commit uncertainty",
                            case.name
                        ));
                    }
                }
                uncertain_receipts += 1;
                fatal_epochs += 1;
                emit(
                    "fault_case",
                    &format!(
                        "case={} idx={idx} outcome=after_commit_uncertain phase={phase} fb={fb} quarantined=yes reused_pending=0 no_retry=yes no_fake_evidence=yes oracle=exact epoch={fault_epoch} replacement_epoch={expected_epoch} case_ms={case_ms}",
                        case.name
                    ),
                );
            }
            FaultExpect::RetireGetfb2Error | FaultExpect::RetireStillPresent => {
                if filter_evidence(&recs, fault_epoch, "prep", Some(2)).len() != 1 {
                    return Err(format!(
                        "fault case {}: expected legitimate prep before retirement check",
                        case.name
                    ));
                }
                let rej = filter_evidence(&recs, fault_epoch, "retire_rejected", Some(2));
                if rej.len() != 1 {
                    return Err(format!(
                        "fault case {}: expected one retire_rejected receipt",
                        case.name
                    ));
                }
                let r = rej[0];
                require_fault_field(r, "verdict", "rejected", case.name)?;
                require_fault_field(r, "evidence", "rejected", case.name)?;
                require_fault_field(r, "fatal_epoch", "yes", case.name)?;
                require_hit(r, case.name)?;
                let (want_result, want_detail) = match case.expect {
                    FaultExpect::RetireGetfb2Error => {
                        (format!("err(errno={})", libc::EIO), "requires_ENOENT")
                    }
                    _ => ("present".to_string(), "still_present"),
                };
                if kv_str(r, "getfb2_result")? != want_result {
                    return Err(format!(
                        "fault case {}: getfb2_result={} want={want_result}",
                        case.name,
                        kv_str(r, "getfb2_result")?
                    ));
                }
                if !kv_str(r, "detail")?.contains(want_detail) {
                    return Err(format!(
                        "fault case {}: retirement rejection detail missing {want_detail}",
                        case.name
                    ));
                }
                for kind in ["retire", "ack"] {
                    if !filter_evidence(&recs, fault_epoch, kind, Some(2)).is_empty() {
                        return Err(format!(
                            "fault case {}: fake {kind} evidence after rejected retirement",
                            case.name
                        ));
                    }
                }
                retire_rejected_receipts += 1;
                fatal_epochs += 1;
                emit(
                    "fault_case",
                    &format!(
                        "case={} idx={idx} outcome=retire_rejected getfb2_result={} no_retirement_evidence=yes fatal_epoch=yes oracle=exact epoch={fault_epoch} replacement_epoch={expected_epoch} case_ms={case_ms}",
                        case.name, want_result
                    ),
                );
            }
        }

        // Clear the spec and prove the surviving/replacement epoch presents a
        // distinct frame normally with exact oracle pixels and no further
        // replacement.
        fs::write(&harness.fault_path, b"")
            .map_err(|e| format!("clear fault spec {}: {e}", case.name))?;
        let frame_t2 = frame_t.wrapping_add(1);
        {
            let client = harness
                .client
                .as_mut()
                .ok_or_else(|| "missing main client".to_string())?;
            client_commit_normal(client, frame_t2, surface, client_pid, true)?;
        }
        let st_t2 = wait_status(
            &harness.dir,
            |s| {
                let pid = s
                    .get("worker_pid")
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(0);
                let pid_ok = if fatal {
                    pid != 0 && pid != fault_pid
                } else {
                    pid == fault_pid
                };
                s.get("phase").map(|v| v == "running").unwrap_or(false)
                    && s.get("restoring").map(|v| v == "0").unwrap_or(false)
                    && s.get("in_flight").map(|v| v == "0").unwrap_or(false)
                    && s.get("pending_callbacks")
                        .map(|v| v == "0")
                        .unwrap_or(false)
                    && s.get("epoch").and_then(|v| v.parse::<u64>().ok()) == Some(expected_epoch)
                    && pid_ok
            },
            Duration::from_secs(15),
            &format!("fault case {} follow-up settled state", case.name),
        )?;
        harness.check_authority_invariants(&st_t2, expected_epoch, true)?;
        let t2_pid = kv_u32(&st_t2, "worker_pid")?;
        if fatal && t2_pid == fault_pid {
            return Err(format!(
                "fault case {}: replacement worker identity not established",
                case.name
            ));
        }
        if !fatal && t2_pid != fault_pid {
            return Err(format!(
                "fault case {}: worker replaced during soft recovery",
                case.name
            ));
        }
        oracle_verify(harness, frame_t2)?;
        let t2_seq = if fatal { 2u64 } else { 3u64 };
        let recs2 =
            wait_evidence_records(&harness.evidence_path, Duration::from_secs(10), |recs| {
                !filter_evidence(recs, expected_epoch, "ack", Some(t2_seq)).is_empty()
            })?;
        if filter_evidence(&recs2, expected_epoch, "prep", Some(t2_seq)).len() != 1 {
            return Err(format!(
                "fault case {}: follow-up frame missing prep evidence",
                case.name
            ));
        }
        let st_case_end = ctl_status(&harness.dir)?;
        if kv_u64(&st_case_end, "stale_rejected")? != base_stale
            || kv_u64(&st_case_end, "duplicates_ignored")? != base_dups
        {
            return Err(format!(
                "fault case {}: stale/duplicate acceptance changed stale={} dup={} want={base_stale}/{base_dups}",
                case.name,
                kv_u64(&st_case_end, "stale_rejected")?,
                kv_u64(&st_case_end, "duplicates_ignored")?
            ));
        }
        last_frame = frame_t2;
        executed += 1;
        per_case_times.push((case.name, case_start.elapsed().as_millis() as u64));
    }

    let st_final = ctl_status(&harness.dir)?;
    let final_epoch = kv_u64(&st_final, "epoch")?;
    harness.check_authority_invariants(&st_final, final_epoch, true)?;
    if kv_u64(&st_final, "stale_rejected")? != base_stale
        || kv_u64(&st_final, "duplicates_ignored")? != base_dups
    {
        return Err("fault matrix: final stale/duplicate counters changed".to_string());
    }
    harness.sample_metrics();
    harness.authority_fd_end = proc_fd_count(harness.authority_pid);
    harness.authority_rss_end = proc_rss_kib(harness.authority_pid);
    harness.authority_fd_max = harness.authority_fd_max.max(harness.authority_fd_end);
    harness.authority_rss_max = harness.authority_rss_max.max(harness.authority_rss_end);
    let fd_warm = harness
        .authority_fd_warmup
        .unwrap_or(harness.authority_fd_start);
    let rss_warm = harness
        .authority_rss_warmup
        .unwrap_or(harness.authority_rss_start);
    let fd_growth = harness.authority_fd_end.saturating_sub(fd_warm);
    let rss_growth = harness.authority_rss_end as i64 - rss_warm as i64;
    if fd_growth > MAX_AUTHORITY_FD_GROWTH {
        return Err(format!(
            "fault matrix authority post-warmup FD growth {fd_growth} exceeds bound {MAX_AUTHORITY_FD_GROWTH}"
        ));
    }
    if rss_growth > MAX_AUTHORITY_RSS_GROWTH_KIB {
        return Err(format!(
            "fault matrix authority post-warmup RSS growth {rss_growth} KiB exceeds bound {MAX_AUTHORITY_RSS_GROWTH_KIB} KiB"
        ));
    }
    let journal_resp = ctl_cmd(&harness.dir, "journal")?;
    if !journal_resp.starts_with("ok\n") || !journal_resp.ends_with("end\n") {
        return Err("fault matrix bounded journal response shape unexpected".to_string());
    }
    if journal_resp.len() > 32 * 1024 {
        return Err(format!(
            "fault matrix journal response {} bytes exceeds 32 KiB bound",
            journal_resp.len()
        ));
    }
    let journal_lines = journal_resp.lines().count();
    let journal_has_failed = journal_resp.contains("kind=worker_failed");
    let journal_has_restored = journal_resp.contains("kind=restoration_completed");
    let total_ms = matrix_start.elapsed().as_millis() as u64;
    emit(
        "fault_matrix_summary",
        &format!(
            "seed={} count={} max_seconds={} cases={} executed={} before_commit_retries={retry_receipts} after_commit_uncertain={uncertain_receipts} before_commit_exhausted={exhausted_receipts} retire_rejected={retire_rejected_receipts} fatal_epochs={fatal_epochs} authority_replacements={replacement_epochs} quarantined_no_reuse={uncertain_receipts} reused_pending=0 fake_retirement_evidence=0 fake_prep_or_ack_after_failure=0 oracle=exact_full_frame_640x480_XRGB8888 stale_rejected={base_stale} duplicates_ignored={base_dups} journal_lines={journal_lines} journal_has_worker_failed={journal_has_failed} journal_has_restoration_completed={journal_has_restored} scope=guest-synthetic-virtual-kernel-vkms-writeback no-physical-gpu not-R2 not-R3",
            cfg.seed, cfg.count, cfg.max_seconds, FAULT_CASES.len(), executed
        ),
    );
    emit(
        "fault_matrix_timings_tcg",
        &format!(
            "label=guest_qemu_tcg_not_native total_ms={total_ms} cases={executed} per_case_ms[{}]",
            per_case_times
                .iter()
                .map(|(name, ms)| format!("{name}:{ms}"))
                .collect::<Vec<_>>()
                .join(",")
        ),
    );
    emit(
        "metrics",
        &format!(
            "authority_fd_start={} warmup={:?} end={} growth={} max={} rss_start_kib={} rss_warmup_kib={:?} rss_end_kib={} rss_growth_kib={} rss_max_kib={} worker_fd_max={} worker_rss_max_kib={} client_fd_max={} client_rss_max_kib={} oracle_fd_max={} oracle_rss_max_kib={} bounds=fd_growth<={MAX_AUTHORITY_FD_GROWTH},rss_growth_kib<={MAX_AUTHORITY_RSS_GROWTH_KIB}",
            harness.authority_fd_start,
            harness.authority_fd_warmup,
            harness.authority_fd_end,
            fd_growth,
            harness.authority_fd_max,
            harness.authority_rss_start,
            harness.authority_rss_warmup,
            harness.authority_rss_end,
            rss_growth,
            harness.authority_rss_max,
            harness.worker_fd_max,
            harness.worker_rss_max,
            harness.client_fd_max,
            harness.client_rss_max,
            harness.oracle_fd_max,
            harness.oracle_rss_max,
        ),
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Top-level court run
// ---------------------------------------------------------------------------

fn run_court_inner(cfg: CourtConfig) -> Result<(), String> {
    let court_start = Instant::now();
    let mut harness = Harness::new()?;
    harness.start(cfg.keeper_pending)?;
    let initial_drm = {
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
    };
    if !initial_drm.is_empty() {
        return Err(format!(
            "coordinator unexpectedly holds DRM descriptors: {}",
            initial_drm.join(",")
        ));
    }
    emit(
        "coordinator_drm_fds",
        "none coordinator holds no DRM descriptor or master (workers own VKMS)",
    );
    let keeper_health_before =
        if cfg.keeper_pending {
            let h = read_kernel_health();
            emit(
                "keeper_kernel_baseline",
                &format!(
                "tainted={} fault_markers={} warnings={} vkms_composer_worker={} kernel_panic={}",
                h.tainted, h.markers, h.warnings, u8::from(h.vkms_worker), u8::from(h.panic)
            ),
            );
            Some(h)
        } else {
            None
        };

    if cfg.fault_matrix {
        run_fault_matrix(&mut harness, cfg)?;
        harness.completed = true;
        return Ok(());
    }

    let mut timings_kill_restored = TimingStats::default();
    let mut timings_kill_b = TimingStats::default();
    let mut timings_detect = TimingStats::default();
    let mut timings_recover = TimingStats::default();
    let mut timings_cycle = TimingStats::default();
    let mut total_frames = 0u32;
    let mut total_a_observed = 0u32;
    let mut total_restored_a = 0u32;
    let mut total_b = 0u32;
    let mut total_handoff_kills = 0u32;
    let mut total_fault_released = 0u32;
    let mut last_frame: u32 = 0;
    let mut next_fault_idx = 0usize;

    for cycle in 0..cfg.count {
        if court_start.elapsed() > Duration::from_secs(cfg.max_seconds) {
            return Err(format!(
                "court duration cap reached: elapsed={}s max_seconds={} completed={cycle}/{}",
                court_start.elapsed().as_secs(),
                cfg.max_seconds,
                cfg.count
            ));
        }
        let stage = stage_for(cfg, cycle);
        let completion_fault = if stage != "handoff" && next_fault_idx < FAULT_SCHEDULE.len() {
            let f = FAULT_SCHEDULE[next_fault_idx];
            next_fault_idx += 1;
            Some(f)
        } else {
            None
        };
        let data = run_cycle(&mut harness, cycle, cfg, completion_fault)
            .map_err(|e| format!("cycle {cycle} stage={stage} failed: {e}"))?;
        *harness.coverage.entry(stage.to_string()).or_insert(0) += 1;
        if let Some(f) = &data.fault {
            *harness.fault_cycles.entry(f.clone()).or_insert(0) += 1;
            if data.fault_released {
                total_fault_released += 1;
            } else {
                return Err(format!(
                    "cycle {cycle}: injected completion fault {f} was not released/observed"
                ));
            }
        }
        total_frames += data.frames;
        total_a_observed += data.a_observed;
        total_restored_a += data.restored_a;
        total_b += data.b_verified;
        total_handoff_kills += data.handoff_kills;
        timings_kill_restored.push(data.kill_to_restored_ms);
        timings_kill_b.push(data.b_commit_to_verified_ms);
        timings_detect.push(data.detect_us);
        timings_recover.push(data.recover_us);
        timings_cycle.push(data.cycle_ms);
        let frame_a = ((cfg.seed & 0xffff) as u32)
            .wrapping_add(0x1000)
            .wrapping_add(cycle.wrapping_mul(2))
            .wrapping_add(1);
        let frame_b = frame_a.wrapping_add(1);
        last_frame = frame_b;
        harness.sample_metrics();
        if cfg.keeper_pending {
            harness.check_keeper_alive()?;
            let kst = harness.keeper_status_kv();
            emit(
                "keeper_liveness",
                &format!(
                    "cycle={cycle} keeper_pid={} keeper_alive=yes handshakes={} last_epoch={} last_worker_pid={} writeback_health=exact-oracle restored_A=exact B=exact",
                    harness.keeper_pid,
                    kst.get("handshakes").map(|s| s.as_str()).unwrap_or("?"),
                    kst.get("last_epoch").map(|s| s.as_str()).unwrap_or("?"),
                    kst.get("last_worker_pid").map(|s| s.as_str()).unwrap_or("?"),
                ),
            );
        }
        if cycle == 1 || (cfg.count == 1 && cycle == 0) {
            harness.capture_warmup();
        }
        let oracle_scope = if data.a_observed > 0 {
            "exact(A,restoredA,B)"
        } else {
            "exact(restoredA,B)"
        };
        emit(
            "cycle",
            &format!(
                "cycle={cycle} stage={stage} old_epoch={} new_epoch={} old_pid={} new_pid={} frames={} A_observed={} A={frame_a:#x} restored_A={frame_a:#x} B={frame_b:#x} oracle={oracle_scope} boundary_seq={} fault={} fault_released={} handoff_kills={} detect_us={} recover_us={} kill_to_restored_ms={} b_commit_to_verified_ms={} cycle_ms={}",
                data.old_epoch,
                data.new_epoch,
                data.old_pid,
                data.new_pid,
                data.frames,
                data.a_observed,
                data.boundary_seq.unwrap_or(0),
                data.fault.as_deref().unwrap_or("-"),
                u8::from(data.fault_released),
                data.handoff_kills,
                data.detect_us,
                data.recover_us,
                data.kill_to_restored_ms,
                data.b_commit_to_verified_ms,
                data.cycle_ms,
            ),
        );
    }

    // Extra phase: second real client disconnect during paused recovery.
    let st_before_extra = ctl_status(&harness.dir)?;
    let epoch_before_extra = kv_u64(&st_before_extra, "epoch")?;
    let (_frame_d, extra_epoch) = run_disconnect_phase(&mut harness, last_frame)?;
    if extra_epoch <= epoch_before_extra {
        return Err("disconnect phase did not advance epoch".to_string());
    }
    let st_final = ctl_status(&harness.dir)?;
    harness.check_authority_invariants(&st_final, extra_epoch, true)?;
    if kv_u64(&st_final, "accepted_connections")? != harness.accepted_base {
        return Err(format!(
            "final accepted_connections={} want={}",
            kv_u64(&st_final, "accepted_connections")?,
            harness.accepted_base
        ));
    }
    harness.sample_metrics();
    harness.authority_fd_end = proc_fd_count(harness.authority_pid);
    harness.authority_rss_end = proc_rss_kib(harness.authority_pid);
    harness.authority_fd_max = harness.authority_fd_max.max(harness.authority_fd_end);
    harness.authority_rss_max = harness.authority_rss_max.max(harness.authority_rss_end);
    let fd_warm = harness
        .authority_fd_warmup
        .unwrap_or(harness.authority_fd_start);
    let rss_warm = harness
        .authority_rss_warmup
        .unwrap_or(harness.authority_rss_start);
    let fd_growth = harness.authority_fd_end.saturating_sub(fd_warm);
    let rss_growth = harness.authority_rss_end as i64 - rss_warm as i64;
    if fd_growth > MAX_AUTHORITY_FD_GROWTH {
        return Err(format!(
            "authority post-warmup FD growth {fd_growth} exceeds bound {MAX_AUTHORITY_FD_GROWTH}"
        ));
    }
    if rss_growth > MAX_AUTHORITY_RSS_GROWTH_KIB {
        return Err(format!(
            "authority post-warmup RSS growth {rss_growth} KiB exceeds bound {MAX_AUTHORITY_RSS_GROWTH_KIB} KiB"
        ));
    }
    let journal_resp = ctl_cmd(&harness.dir, "journal")?;
    if !journal_resp.starts_with("ok\n") || !journal_resp.ends_with("end\n") {
        return Err("bounded journal response shape unexpected".to_string());
    }
    if journal_resp.len() > 32 * 1024 {
        return Err(format!(
            "journal response {} bytes exceeds 32 KiB bound",
            journal_resp.len()
        ));
    }
    let journal_lines = journal_resp.lines().count();
    let journal_has_failed = journal_resp.contains("kind=worker_failed");
    let journal_has_restored = journal_resp.contains("kind=restoration_completed");
    let final_snapshots = kv_u64(&st_final, "snapshots")?;
    let final_retired = kv_u64(&st_final, "retired_workers")?;
    let final_stale = kv_u64(&st_final, "stale_rejected")?;
    let final_dups = kv_u64(&st_final, "duplicates_ignored")?;
    let final_focus = st_final.get("keyboard_focus").cloned().unwrap_or_default();
    let final_active = st_final
        .get("active_connection_ids")
        .cloned()
        .unwrap_or_default();
    let client_main_commits = harness.client.as_ref().map(|c| c.commits).unwrap_or(0);
    if cfg.keeper_pending {
        harness.check_keeper_alive()?;
        let kst = harness.keeper_status_kv();
        let handshakes = kst
            .get("handshakes")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        let started = harness.tracker.started_epochs.len() as u64;
        if handshakes != started {
            return Err(format!(
                "keeper handshakes={handshakes} != worker epochs started={started}"
            ));
        }
        for stage in KEEPER_STAGES {
            let hits = harness.keeper_hits.get(stage).copied().unwrap_or(0);
            if hits == 0 {
                return Err(format!(
                    "keeper pending-writeback stage {stage} had zero kill hits"
                ));
            }
        }
        if harness.keeper_wb_pending_hits == 0 {
            return Err("no capture kill hit observed a pending writeback fence".to_string());
        }
        for stage in ["capture_submit", "capture_after_flip"] {
            let pending = harness
                .keeper_stage_pending
                .get(stage)
                .copied()
                .unwrap_or(0);
            if pending == 0 {
                return Err(format!(
                    "stage {stage} never killed with a pending writeback out-fence"
                ));
            }
        }
        let h_after = read_kernel_health();
        let h_before = keeper_health_before.unwrap_or_default();
        let oops_delta = h_after.markers.saturating_sub(h_before.markers);
        let warn_delta = h_after.warnings.saturating_sub(h_before.warnings);
        let vkms_new = h_after.vkms_worker && !h_before.vkms_worker;
        let panic_new = h_after.panic && !h_before.panic;
        let taint_die_before = (h_before.tainted >> 7) & 1;
        let taint_die_after = (h_after.tainted >> 7) & 1;
        emit(
            "keeper_kernel_health",
            &format!(
                "tainted_before={} tainted_after={} fault_markers_before={} fault_markers_after={} fault_markers_delta={oops_delta} warnings_before={} warnings_after={} warnings_delta={warn_delta} vkms_composer_worker_new={} kernel_panic_new={} tainted_die_before={taint_die_before} tainted_die_after={taint_die_after}",
                h_before.tainted,
                h_after.tainted,
                h_before.markers,
                h_after.markers,
                h_before.warnings,
                h_after.warnings,
                u8::from(vkms_new),
                u8::from(panic_new),
            ),
        );
        if oops_delta > 0
            || warn_delta > 0
            || vkms_new
            || panic_new
            || taint_die_after > taint_die_before
        {
            return Err(format!(
                "keeper run observed kernel fault evidence: oops_delta={oops_delta} warn_delta={warn_delta} vkms_new={vkms_new} panic_new={panic_new} taint_die={taint_die_before}->{taint_die_after}"
            ));
        }
        let hits_str = KEEPER_STAGES
            .iter()
            .map(|s| format!("{s}:{}", harness.keeper_hits.get(*s).copied().unwrap_or(0)))
            .collect::<Vec<_>>()
            .join(",");
        let pending_str = KEEPER_STAGES
            .iter()
            .map(|s| {
                format!(
                    "{s}:{}",
                    harness.keeper_stage_pending.get(*s).copied().unwrap_or(0)
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        emit(
            "keeper_pending_summary",
            &format!(
                "seed={} count={} stages=[{hits_str}] pending_hits=[{pending_str}] total_hits={} wb_pending_hits={} wb_signaled_hits={} keeper_pid={} keeper_alive=yes keeper_slots={} keeper_fb_pool=[{}] keeper_handshakes={handshakes} worker_epochs_started={started} replacement_master=acquired restored_A=exact B=exact oracle=exact_full_frame_640x480_XRGB8888 writeback_healthy=yes no_reconnect=yes stale_rejected={} duplicates_ignored={} kernel_oops=0 kernel_warnings=0 kernel_taint_delta=0 scope=guest-only-source-fb-keeper-workaround synthetic-guest-vkms not-physical-gpu not-kernel-fix not-R2 not-R3",
                cfg.seed,
                cfg.count,
                harness.keeper_hits.values().sum::<u32>(),
                harness.keeper_wb_pending_hits,
                harness.keeper_wb_signaled_hits,
                harness.keeper_pid,
                kst.get("slots").map(|s| s.as_str()).unwrap_or("?"),
                kst.get("fb_ids").map(|s| s.as_str()).unwrap_or("?"),
                final_stale,
                final_dups,
            ),
        );
    }
    harness.quit_all();
    if cfg.keeper_pending {
        if harness.keeper_exit != "code:0" {
            return Err(format!(
                "keeper teardown was not clean: exit={}",
                harness.keeper_exit
            ));
        }
        emit(
            "keeper_teardown",
            &format!(
                "pid={} exit={} process_gone={} deterministic_release=yes",
                harness.keeper_pid,
                harness.keeper_exit,
                if proc_exists(harness.keeper_pid) {
                    "no"
                } else {
                    "yes"
                }
            ),
        );
    }
    let keeper_summary_extra = if cfg.keeper_pending {
        " keeper_source_fb=keeper keeper_pending=1"
    } else {
        ""
    };

    emit(
        "summary",
        &format!(
            "seed={} count={} max_seconds={} recoveries={} verified_frames={} A_observed={} restored_A_verified={} B_verified={} boundaries=[{}] handoff_kills={} completion_faults=[{}] fault_released={} oracle=exact_full_frame_640x480_XRGB8888 worker_evidence_starts={} preps={} retires={} acks={} boundaries={} max_baseline_fbs={} baseline_samples={:?} stale_rejected={} duplicates_ignored={} final_snapshots={} final_retired_workers={} final_active_connections={} final_active_ids={} final_keyboard_focus={} accepted_total={} disconnect_phase=second-client-disconnected-during-paused-recovery focus_returned_to_client1=yes stale_before_final={} duplicate_before_final={} journal_lines={} journal_has_worker_failed={} journal_has_restoration_completed={} coordinator_drm_fds=none{keeper_summary_extra}",
            cfg.seed,
            cfg.count,
            cfg.max_seconds,
            cfg.count,
            total_frames,
            total_a_observed,
            total_restored_a,
            total_b,
            harness
                .coverage
                .iter()
                .map(|(k, v)| format!("{k}:{v}"))
                .collect::<Vec<_>>()
                .join(","),
            total_handoff_kills,
            harness
                .fault_cycles
                .iter()
                .map(|(k, v)| format!("{k}:{v}"))
                .collect::<Vec<_>>()
                .join(","),
            total_fault_released,
            harness.tracker.started_epochs.len(),
            harness.tracker.total_preps,
            harness.tracker.total_retires,
            harness.tracker.total_acks,
            harness.tracker.total_boundaries,
            harness.tracker.max_baseline_fbs,
            harness.tracker.baseline_samples,
            final_stale,
            final_dups,
            final_snapshots,
            final_retired,
            1,
            final_active,
            final_focus,
            harness.accepted_base,
            harness.expected_stale,
            harness.expected_duplicates,
            journal_lines,
            journal_has_failed,
            journal_has_restored,
        ),
    );
    emit(
        "retries",
        &format!(
            "present_attempts_gt1={} max_present_attempts=3 retry_reason=dead-epoch-kms-cleanup-race fence_retirement_gate_unchanged=yes reused_pending=0",
            harness.tracker.retried_preps
        ),
    );
    emit(
        "timings_tcg",
        &format!(
            "label=guest_qemu_tcg_not_native kill_to_restored_verified_ms[{}] b_commit_to_verified_ms[{}] authority_detect_us[{}] authority_recover_us[{}] cycle_ms[{}]",
            timings_kill_restored.summary(),
            timings_kill_b.summary(),
            timings_detect.summary(),
            timings_recover.summary(),
            timings_cycle.summary(),
        ),
    );
    emit(
        "metrics",
        &format!(
            "authority_fd_start={} warmup={:?} end={} growth={} max={} rss_start_kib={} rss_warmup_kib={:?} rss_end_kib={} rss_growth_kib={} rss_max_kib={} worker_fd_max={} worker_rss_max_kib={} client_fd_max={} client_rss_max_kib={} oracle_fd_max={} oracle_rss_max_kib={} client_main_commits={client_main_commits} second_client_commits=1 bounds=fd_growth<={MAX_AUTHORITY_FD_GROWTH},rss_growth_kib<={MAX_AUTHORITY_RSS_GROWTH_KIB}",
            harness.authority_fd_start,
            harness.authority_fd_warmup,
            harness.authority_fd_end,
            fd_growth,
            harness.authority_fd_max,
            harness.authority_rss_start,
            harness.authority_rss_warmup,
            harness.authority_rss_end,
            rss_growth,
            harness.authority_rss_max,
            harness.worker_fd_max,
            harness.worker_rss_max,
            harness.client_fd_max,
            harness.client_rss_max,
            harness.oracle_fd_max,
            harness.oracle_rss_max,
        ),
    );
    harness.completed = true;
    Ok(())
}

pub fn run_court(cfg: CourtConfig) -> Result<(), String> {
    emit(
        "court_start",
        &format!(
            "seed={} count={} max_seconds={} scope=guest-synthetic-virtual-kernel-vkms-writeback no-physical-gpu not-R3 client=real-wayland-authority-worker-oracle",
            cfg.seed, cfg.count, cfg.max_seconds
        ),
    );
    if cfg.keeper_pending {
        emit(
            "keeper_pending_start",
            &format!(
                "seed={} count={} source_fb_owner=keeper keeper_role=guest-only-workaround cases={} scope=synthetic-guest-vkms not-physical-gpu not-kernel-fix not-R2 not-R3",
                cfg.seed,
                cfg.count,
                KEEPER_STAGES.join(",")
            ),
        );
    }
    match run_court_inner(cfg) {
        Ok(()) => {
            if cfg.fault_matrix {
                emit(
                    "result",
                    &format!(
                        "PASS seed={} count={} mode=fault-matrix scope=synthetic/guest-vkms/writeback-oracle-640x480 not-physical-GPU not-R2 not-R3",
                        cfg.seed, cfg.count
                    ),
                )
            } else if cfg.keeper_pending {
                emit(
                    "result",
                    &format!(
                        "PASS seed={} count={} mode=keeper-pending scope=synthetic/guest-vkms/writeback-oracle-640x480 guest-only-source-fb-keeper not-physical-GPU not-kernel-fix not-R2 not-R3",
                        cfg.seed, cfg.count
                    ),
                )
            } else {
                emit(
                    "result",
                    &format!(
                        "PASS seed={} count={} scope=synthetic/guest-vkms/writeback-oracle-640x480 not-physical-GPU not-R2 not-R3",
                        cfg.seed, cfg.count
                    ),
                );
            }
            Ok(())
        }
        Err(e) => {
            let clean = sanitize(&e, 500).replace(' ', "_").replace('\n', " ");
            emit("result", &format!("FAIL reason={clean}"));
            Err(e)
        }
    }
}

// Keep the fixture geometry constants referenced for contract clarity.
const _: (u32, u32) = (CLIENT_WIDTH, CLIENT_HEIGHT);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_keeper_pending_mode_and_rejects_conflicts() {
        let cfg = parse_staged_config(
            "mode=session-court\nseed=7\ncount=3\nmax_seconds=30\nkeeper_pending=1\n",
        )
        .expect("parse")
        .expect("selected");
        assert!(cfg.keeper_pending);
        assert!(!cfg.fault_matrix);
        assert_eq!(stage_for(cfg, 0), KEEPER_STAGES[7 % KEEPER_STAGES.len()]);
        assert!(
            parse_staged_config("mode=session-court\nfault_matrix=1\nkeeper_pending=1\n").is_err()
        );
        let default_cfg = CourtConfig::default();
        assert!(!default_cfg.keeper_pending);
        assert_eq!(stage_for(default_cfg, 0), STAGES[0]);
    }

    #[test]
    fn keeper_cycle_evidence_matches_submit_boundary_shape() {
        let submit = expected_cycle_evidence("submit");
        for stage in KEEPER_STAGES {
            let got = expected_cycle_evidence(stage);
            assert_eq!(got.starts, submit.starts);
            assert_eq!(got.boundaries, submit.boundaries);
            assert_eq!(got.preps, submit.preps);
            assert_eq!(got.retires, submit.retires);
            assert_eq!(got.acks, submit.acks);
        }
    }
}
