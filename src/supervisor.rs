//! Separate bounded session-supervisor process (`pikes session-supervisor` /
//! argv0 alias `pikes-session`).
//!
//! Deliberately separate from the authority and never on the frame/input path.
//! It owns no Wayland objects, snapshots or client connections. It launches a
//! single fresh authority in a private runtime directory, monitors process
//! exit/readiness/status over the existing control socket, and executes the
//! pure policy in `pikes::core::session_supervisor` (D60, contracts §30):
//!
//! - missed/error probes update health only and preserve the session;
//! - authority termination after a Pikes session has begun fails closed with
//!   `outcome=auth_required` / `auth_reason=reauthentication_required` (exit 3);
//! - one startup fallback is allowed only with the explicit
//!   `--freshly-authenticated-startup` proof, before any session has begun,
//!   and after process-group retirement is proven;
//! - children run in their own process group; retirement uses `try_wait` plus
//!   bounded `/proc` process-group inspection. Process-group termination is
//!   only the explicitly authorized terminal teardown or
//!   `--authorized-terminate-unresponsive-ms` path;
//! - production environment policy (default, D70/D74/D79) is role-specific:
//!   the user's real session `XDG_RUNTIME_DIR`, HOME, config/home/themes,
//!   D-Bus and PipeWire are preserved unchanged for both roles and stale
//!   compositor variables (`WAYLAND_*`, `HYPRLAND_*`, `PIKES_*`, `DISPLAY`/
//!   `XAUTHORITY`, stale desktop/token vars) are stripped. Only the Pikes
//!   authority/session-children role receives an absolute
//!   `WAYLAND_DISPLAY=<runtime-dir>/wayland-0` pointing at its private Pikes
//!   socket; the fallback compositor role receives no `WAYLAND_DISPLAY` (a
//!   newly launched native Hyprland session must not inherit a nonexistent
//!   parent compositor) and starts as a native session with the user's
//!   `XDG_RUNTIME_DIR` preserved and its own fresh private `{runtime-dir}`.
//!   Pikes' internal runtime namespace is a unique, atomically created 0700
//!   per-launch directory under `--runtime-root` holding logs, pid files,
//!   gate, receipts and per-generation child runtime subdirs. Retired launch
//!   directories are pruned with a bounded keep-last-N policy only when a
//!   proven-retirement marker exists (never active/unproven/unrelated dirs).
//!   `--isolated-test-env` selects the cleared environment + private
//!   home/runtime fixture only for bounded lab courts.
//!
//! Honest scope: contract/lab supervisor only; no login manager/PAM/seat
//! lifecycle and no host changes. Real Hyprland fallback-role execution occurs
//! only in the separate pinned QEMU TCG compatibility guest through a guest
//! wrapper (D79); this process itself stays Hyprland-unaware. A caller-provided
//! `--freshly-authenticated-startup` flag is a trusted-context assertion, not a
//! production authentication mechanism.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use rustix::process::{geteuid, kill_process_group, Pid, Signal};

use crate::core::reject_if;
use crate::core::session_supervisor::{
    AdmissionState, AuthReason, AuthoritativeLockState, CompletionReason, ObservedAdmission,
    SessionSupervisor, SupervisorDecision, SupervisorPhase,
};

pub const EXIT_OK: u8 = 0;
pub const EXIT_AUTH_REQUIRED: u8 = 3;

const MAX_CMD_ARGS: usize = 16;
const MAX_ARG_LEN: usize = 512;
const MAX_EXPANDED_ARG_LEN: usize = 1024;
const MAX_PROBE_BYTES: usize = 64 * 1024;
const MIN_TIMEOUT_MS: u64 = 100;
const MAX_TIMEOUT_MS: u64 = 60_000;
const MIN_PROBE_INTERVAL_MS: u64 = 10;
const MAX_PROBE_INTERVAL_MS: u64 = 5_000;
const MIN_PROBE_TIMEOUT_MS: u64 = 20;
const MAX_PROBE_TIMEOUT_MS: u64 = 5_000;
const AUTHORITY_START_TIMEOUT_MS: u64 = 10_000;
const PROBE_INTERVAL_MS: u64 = 200;
const PROBE_TIMEOUT_MS: u64 = 1_000;
const FALLBACK_START_TIMEOUT_MS: u64 = 10_000;
const FALLBACK_HEALTH_GRACE_MS: u64 = 500;
const RETIREMENT_TIMEOUT_MS: u64 = 500;
const MIN_UNRESPONSIVE_TERMINATE_MS: u64 = 100;
const MAX_UNRESPONSIVE_TERMINATE_MS: u64 = 600_000;
/// Private deterministic startup admission gate (contracts §30, D64).
const ADMISSION_GATE_DIR_ENV: &str = "PIKES_ADMISSION_GATE_DIR";
const ADMISSION_MARKER_PRE: &str = "pre_admission";
const ADMISSION_MARKER_ADMIT: &str = "admit";
const ADMISSION_MARKER_ADMITTED: &str = "admitted";
const MAX_ADMISSION_MARKER_BYTES: u64 = 64;
const PROC_ROOT: &str = "/proc";
/// Bounded retention for retired per-launch namespaces (D79): keep at most
/// this many retired launch directories (including the current launch once it
/// retires); prune only directories with a proven-retirement marker.
const RETIRED_KEEP: usize = 8;
const RETIRED_SCAN_LIMIT: usize = 512;
const RETIRED_PRUNE_LIMIT: usize = 32;
const RETIRED_REMOVE_BUDGET: usize = 2048;
const RETIRED_MARKER: &str = "supervisor-retired.txt";
const RETIRED_MARKER_CONTENT: &str = "retirement=proven\n";
const CLIENT_LISTENER_ARTIFACTS: [&str; 3] = ["wayland-0", "wayland-0-lock", "input.sock"];

fn usage() -> String {
    "usage: pikes session-supervisor --runtime-root DIR [--receipt PATH] \
     [--freshly-authenticated-startup] [--authority PATH] [--authority-arg ARG]... \
     [--fallback PATH] [--fallback-arg ARG]... [--fallback-ready-file NAME] \
     [--probe-interval-ms N] [--probe-timeout-ms N] [--fallback-start-timeout-ms N] \
     [--authorized-terminate-unresponsive-ms N] [--isolated-test-env]"
        .to_string()
}

struct Config {
    runtime_root: PathBuf,
    launch_dir: PathBuf,
    receipt_path: Option<PathBuf>,
    freshly_authenticated_startup: bool,
    authority_program: PathBuf,
    authority_args: Vec<String>,
    fallback_program: Option<PathBuf>,
    fallback_args: Vec<String>,
    fallback_ready_file: Option<String>,
    probe_interval_ms: u64,
    probe_timeout_ms: u64,
    fallback_start_timeout_ms: u64,
    unresponsive_terminate_after_ms: Option<u64>,
    isolated_test_env: bool,
}

#[inline(never)]
fn take_value(args: &[String], i: &mut usize, flag: &str) -> Result<String, String> {
    *i += 1;
    args.get(*i)
        .cloned()
        .ok_or_else(|| format!("missing value for {flag}"))
}

#[inline(never)]
fn push_bounded_arg(list: &mut Vec<String>, raw: String, flag: &str) -> Result<(), String> {
    if list.len() >= MAX_CMD_ARGS {
        return Err(format!("too many {flag} entries (max {MAX_CMD_ARGS})"));
    }
    if raw.len() > MAX_ARG_LEN {
        return Err(format!("{flag} entry too long (max {MAX_ARG_LEN} bytes)"));
    }
    list.push(raw);
    Ok(())
}

#[inline(never)]
fn validate_program_path(flag: &str, path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() || !path.is_absolute() {
        return Err(format!("{flag} must be an absolute path"));
    }
    Ok(())
}

#[inline(never)]
fn validate_ready_file(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.len() > 128
        || name == "."
        || name == ".."
        || name.contains('/')
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-')
    {
        return Err("invalid --fallback-ready-file (relative NAME only)".to_string());
    }
    Ok(())
}

impl Config {
    fn parse(args: &[String]) -> Result<Self, String> {
        let current_exe =
            std::env::current_exe().map_err(|e| format!("resolve current executable: {e}"))?;
        let (mut runtime_root, mut receipt_path): (Option<PathBuf>, Option<PathBuf>) = (None, None);
        let (mut authority_program, mut fallback_program): (Option<PathBuf>, Option<PathBuf>) =
            (None, None);
        let (mut authority_args, mut fallback_args) = (Vec::new(), Vec::new());
        let (mut fallback_ready_file, mut freshly_authenticated_startup) = (None, false);
        let mut probe_interval_ms = PROBE_INTERVAL_MS;
        let mut probe_timeout_ms = PROBE_TIMEOUT_MS;
        let mut fallback_start_timeout_ms = FALLBACK_START_TIMEOUT_MS;
        let mut unresponsive_terminate_after_ms = None;
        let mut isolated_test_env = false;
        let mut i = 0;
        macro_rules! ms {
            ($flag:literal, $min:expr, $max:expr) => {{
                let raw = take_value(args, &mut i, $flag)?;
                let value: u64 = raw.parse().map_err(|_| format!("invalid {}", $flag))?;
                if !($min..=$max).contains(&value) {
                    return Err(format!("{} out of bounds [{}, {}]", $flag, $min, $max));
                }
                value
            }};
        }
        while i < args.len() {
            match args[i].as_str() {
                "--runtime-root" => {
                    runtime_root = Some(PathBuf::from(take_value(args, &mut i, "--runtime-root")?))
                }
                "--receipt" => {
                    receipt_path = Some(PathBuf::from(take_value(args, &mut i, "--receipt")?))
                }
                "--freshly-authenticated-startup" => freshly_authenticated_startup = true,
                "--authority" => {
                    authority_program =
                        Some(PathBuf::from(take_value(args, &mut i, "--authority")?))
                }
                "--authority-arg" => {
                    let raw = take_value(args, &mut i, "--authority-arg")?;
                    push_bounded_arg(&mut authority_args, raw, "--authority-arg")?;
                }
                "--fallback" => {
                    fallback_program = Some(PathBuf::from(take_value(args, &mut i, "--fallback")?))
                }
                "--fallback-arg" => {
                    let raw = take_value(args, &mut i, "--fallback-arg")?;
                    push_bounded_arg(&mut fallback_args, raw, "--fallback-arg")?;
                }
                "--fallback-ready-file" => {
                    let name = take_value(args, &mut i, "--fallback-ready-file")?;
                    validate_ready_file(&name)?;
                    fallback_ready_file = Some(name);
                }
                "--probe-interval-ms" => {
                    probe_interval_ms = ms!(
                        "--probe-interval-ms",
                        MIN_PROBE_INTERVAL_MS,
                        MAX_PROBE_INTERVAL_MS
                    )
                }
                "--probe-timeout-ms" => {
                    probe_timeout_ms = ms!(
                        "--probe-timeout-ms",
                        MIN_PROBE_TIMEOUT_MS,
                        MAX_PROBE_TIMEOUT_MS
                    )
                }
                "--fallback-start-timeout-ms" => {
                    fallback_start_timeout_ms = ms!(
                        "--fallback-start-timeout-ms",
                        MIN_TIMEOUT_MS,
                        MAX_TIMEOUT_MS
                    )
                }
                "--authorized-terminate-unresponsive-ms" => {
                    unresponsive_terminate_after_ms = Some(ms!(
                        "--authorized-terminate-unresponsive-ms",
                        MIN_UNRESPONSIVE_TERMINATE_MS,
                        MAX_UNRESPONSIVE_TERMINATE_MS
                    ))
                }
                "--isolated-test-env" => isolated_test_env = true,
                other => {
                    return Err(format!(
                        "unknown session-supervisor argument: {other}\n{}",
                        usage()
                    ))
                }
            }
            i += 1;
        }
        let runtime_root = runtime_root.ok_or_else(|| "--runtime-root required".to_string())?;
        if !runtime_root.is_absolute() {
            return Err("--runtime-root must be an absolute path".to_string());
        }
        let receipt_path = match receipt_path {
            Some(path) => {
                reject_if(!path.is_absolute(), "--receipt must be an absolute path")?;
                Some(path)
            }
            None => None,
        };
        let authority_program = authority_program.unwrap_or_else(|| current_exe.clone());
        validate_program_path("--authority", &authority_program)?;
        if authority_args.is_empty() && authority_program == current_exe {
            authority_args = ["session", "--runtime-dir", "{runtime-dir}"]
                .iter()
                .map(|s| s.to_string())
                .collect();
        }
        if let Some(program) = fallback_program.as_ref() {
            validate_program_path("--fallback", program)?;
        } else if !fallback_args.is_empty() {
            return Err("--fallback-arg requires --fallback".to_string());
        }
        Ok(Self {
            runtime_root,
            launch_dir: PathBuf::new(),
            receipt_path,
            freshly_authenticated_startup,
            authority_program,
            authority_args,
            fallback_program,
            fallback_args,
            fallback_ready_file,
            probe_interval_ms,
            probe_timeout_ms,
            fallback_start_timeout_ms,
            unresponsive_terminate_after_ms,
            isolated_test_env,
        })
    }

    fn tick_ms(&self) -> u64 {
        (self.probe_interval_ms / 4).clamp(5, 25)
    }
}

struct FreshSession {
    run_dir: PathBuf,
    home_dir: PathBuf,
    log_path: PathBuf,
}

fn prepare_private_dir(path: &Path, allow_existing: bool) -> Result<(), String> {
    match fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => Ok(()),
        Err(e) if allow_existing && e.kind() == std::io::ErrorKind::AlreadyExists => {
            let meta = fs::symlink_metadata(path)
                .map_err(|e| format!("stat runtime root {}: {e}", path.display()))?;
            if !meta.file_type().is_dir() || meta.file_type().is_symlink() {
                return Err(format!(
                    "runtime root {} is not a private directory",
                    path.display()
                ));
            }
            fs::set_permissions(path, fs::Permissions::from_mode(0o700))
                .map_err(|e| format!("runtime root permissions {}: {e}", path.display()))
        }
        Err(e) => Err(format!("create private dir {}: {e}", path.display())),
    }
}

static NEXT_LAUNCH_DIR: AtomicU64 = AtomicU64::new(0);

fn launch_nonce() -> u64 {
    let mut buf = [0u8; 8];
    if let Ok(mut file) = fs::File::open("/dev/urandom") {
        if file.read_exact(&mut buf).is_ok() {
            return u64::from_le_bytes(buf);
        }
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64)
        ^ (u64::from(std::process::id()) << 32)
}

/// Atomically create a unique private 0700 per-launch namespace under the
/// Pikes-owned runtime root (logs, receipt, pids, gate, child runtime dirs).
/// Repeated/concurrent launches and stale entries cannot collide; sibling or
/// unrelated directories are never deleted or reused.
fn create_launch_dir(root: &Path) -> Result<PathBuf, String> {
    for attempt in 0..32u32 {
        let token =
            (launch_nonce() ^ u64::from(attempt) ^ NEXT_LAUNCH_DIR.fetch_add(1, Ordering::Relaxed))
                & 0xffff_ffff_ffff;
        let dir = root.join(format!("l-{token:012x}"));
        match fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("create per-launch runtime dir: {e}")),
        }
    }
    Err("could not create unique per-launch runtime directory".to_string())
}

/// Create a unique private 0700 runtime namespace for an automatically
/// started `pikes session` under the user runtime directory's `pikes` root.
/// Reuses the supervisor's atomic per-launch namespace machinery; only creates
/// one new immediate child and never reuses or deletes existing entries. The
/// user runtime directory and Pikes root must already be real private (0700)
/// directories owned by the current user (the Pikes root is created 0700 when
/// absent, without following symlinks).
pub fn create_auto_session_runtime_dir(xdg_runtime_dir: &Path) -> Result<PathBuf, String> {
    let owner = geteuid().as_raw();
    let private_owner_dir = |path: &Path| -> Result<(), String> {
        let meta =
            fs::symlink_metadata(path).map_err(|e| format!("stat {}: {e}", path.display()))?;
        if meta.file_type().is_symlink()
            || !meta.is_dir()
            || meta.uid() != owner
            || meta.mode() & 0o077 != 0
        {
            return Err(format!(
                "{} must be a private (0700) directory owned by the current user",
                path.display()
            ));
        }
        Ok(())
    };
    private_owner_dir(xdg_runtime_dir)?;
    let root = xdg_runtime_dir.join("pikes");
    match fs::DirBuilder::new().mode(0o700).create(&root) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(format!("create {}: {e}", root.display())),
    }
    private_owner_dir(&root)?;
    create_launch_dir(&root)
}

/// Fresh private generation runtime dir/log inside the unique per-launch
/// namespace. Production policy (D70/D74) preserves the user's HOME and
/// XDG_RUNTIME_DIR for the child environment; the private runtime dir is
/// passed to the child explicitly via `{runtime-dir}`. `--isolated-test-env`
/// additionally creates a private fixture home under the launch dir.
fn create_session(
    launch_dir: &Path,
    label: &str,
    isolated_test_env: bool,
) -> Result<FreshSession, String> {
    let log_path = launch_dir.join(format!("{label}.log"));
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&log_path)
        .map_err(|e| format!("create fresh log {}: {e}", log_path.display()))?;
    let run_dir = launch_dir.join(label);
    prepare_private_dir(&run_dir, false)?;
    let home_dir = if isolated_test_env {
        let home = launch_dir.join(format!("home-{label}"));
        prepare_private_dir(&home, false)?;
        for sub in ["config", "cache", "data", "tmp"] {
            prepare_private_dir(&home.join(sub), false)?;
        }
        home
    } else {
        for name in ["XDG_RUNTIME_DIR", "HOME"] {
            let valid = std::env::var_os(name)
                .map(PathBuf::from)
                .is_some_and(|path| path.is_absolute() && path.is_dir());
            if !valid {
                return Err(format!(
                    "production environment policy requires an existing absolute {name}"
                ));
            }
        }
        PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
    };
    Ok(FreshSession {
        run_dir,
        home_dir,
        log_path,
    })
}

#[inline(never)]
fn expand_arg(raw: &str, session: &FreshSession) -> Result<String, String> {
    let expanded = raw
        .replace("{runtime-dir}", &session.run_dir.to_string_lossy())
        .replace("{home-dir}", &session.home_dir.to_string_lossy());
    if expanded.len() > MAX_EXPANDED_ARG_LEN {
        return Err(format!(
            "expanded argument too long (max {MAX_EXPANDED_ARG_LEN} bytes)"
        ));
    }
    Ok(expanded)
}

/// Role-specific child environment policy (D79). Only the Pikes authority /
/// session-children role points `WAYLAND_DISPLAY` at its private Pikes socket;
/// the fallback compositor role starts as a native session and must not
/// inherit any parent-compositor variable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EnvRole {
    Authority,
    Fallback,
}

impl EnvRole {
    fn wayland_display(self, session: &FreshSession, isolated_test_env: bool) -> Option<PathBuf> {
        match self {
            Self::Authority if !isolated_test_env => Some(session.run_dir.join("wayland-0")),
            Self::Authority | Self::Fallback => None,
        }
    }
}

/// Stale compositor/session variables removed from the child environment.
/// `XDG_RUNTIME_DIR` is deliberately preserved (the user's real session
/// runtime dir). Stale `WAYLAND_DISPLAY`/`WAYLAND_*`/`HYPRLAND_*` and other
/// parent-compositor variables are stripped for BOTH roles; only the authority
/// role receives a fresh absolute `WAYLAND_DISPLAY` into its private namespace.
fn is_stale_compositor_env(key: &str) -> bool {
    matches!(
        key,
        "WAYLAND_DISPLAY"
            | "WAYLAND_SOCKET"
            | "DISPLAY"
            | "XAUTHORITY"
            | "XDG_CURRENT_DESKTOP"
            | "XDG_SESSION_DESKTOP"
            | "SWAYSOCK"
            | "I3SOCK"
            | "DESKTOP_STARTUP_ID"
            | "XDG_ACTIVATION_TOKEN"
    ) || key.starts_with("WAYLAND_")
        || key.starts_with("HYPRLAND_")
        || key.starts_with("PIKES_")
}

fn apply_env_policy(
    cmd: &mut Command,
    session: &FreshSession,
    isolated_test_env: bool,
    wayland_display: Option<&Path>,
) {
    cmd.env_clear();
    if isolated_test_env {
        cmd.env("PATH", "/usr/bin:/bin");
        cmd.env("HOME", &session.home_dir);
        cmd.env("XDG_RUNTIME_DIR", &session.run_dir);
        cmd.env("XDG_CONFIG_HOME", session.home_dir.join("config"));
        cmd.env("XDG_CACHE_HOME", session.home_dir.join("cache"));
        cmd.env("XDG_DATA_HOME", session.home_dir.join("data"));
        cmd.env("TMPDIR", session.home_dir.join("tmp"));
        cmd.env("LANG", "C");
        cmd.env("LC_ALL", "C");
        return;
    }
    let mut has_path = false;
    for (key, value) in std::env::vars_os() {
        let key_text = key.to_string_lossy();
        if is_stale_compositor_env(&key_text) {
            continue;
        }
        has_path |= key_text == "PATH";
        cmd.env(&key, &value);
    }
    if !has_path {
        cmd.env("PATH", "/usr/bin:/bin");
    }
    cmd.env("HOME", &session.home_dir);
    if let Some(display) = wayland_display {
        cmd.env("WAYLAND_DISPLAY", display);
    }
}

fn spawn_child(
    program: &Path,
    args: &[String],
    session: &FreshSession,
    isolated_test_env: bool,
    wayland_display: Option<&Path>,
    admission_gate_dir: Option<&Path>,
) -> Result<Child, String> {
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&session.log_path)
        .map_err(|e| format!("open log: {e}"))?;
    let mut cmd = Command::new(program);
    apply_env_policy(&mut cmd, session, isolated_test_env, wayland_display);
    if let Some(dir) = admission_gate_dir {
        cmd.env(ADMISSION_GATE_DIR_ENV, dir);
    }
    cmd.current_dir(&session.home_dir);
    for arg in args {
        cmd.arg(expand_arg(arg, session)?);
    }
    cmd.stdin(Stdio::null());
    cmd.stdout(Stdio::from(
        log.try_clone().map_err(|e| format!("clone log: {e}"))?,
    ));
    cmd.stderr(Stdio::from(log));
    // Own process group: retirement proof covers all descendants.
    cmd.process_group(0);
    cmd.spawn()
        .map_err(|e| format!("spawn {}: {e}", program.display()))
}

struct StatusObservation {
    lock_state: AuthoritativeLockState,
    admission: ObservedAdmission,
}

/// Distinguish an unavailable control endpoint (authority still starting,
/// stopped or stalled) from a malformed/contradictory response. A malformed
/// response makes admission state ambiguous and permanently blocks fallback.
enum ProbeFailure {
    Unavailable,
    Malformed,
}

fn probe_status(run_dir: &Path, timeout_ms: u64) -> Result<StatusObservation, ProbeFailure> {
    let mut stream =
        UnixStream::connect(run_dir.join("ctl.sock")).map_err(|_| ProbeFailure::Unavailable)?;
    let timeout = Duration::from_millis(timeout_ms.max(1));
    if stream.set_read_timeout(Some(timeout)).is_err()
        || stream.set_write_timeout(Some(timeout)).is_err()
    {
        return Err(ProbeFailure::Unavailable);
    }
    if stream.write_all(b"status\n").is_err() || stream.shutdown(Shutdown::Write).is_err() {
        return Err(ProbeFailure::Unavailable);
    }
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) if buf.len().saturating_add(n) <= MAX_PROBE_BYTES => {
                buf.extend_from_slice(&chunk[..n])
            }
            Ok(_) => return Err(ProbeFailure::Malformed),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(ProbeFailure::Unavailable),
        }
    }
    // An empty response is an unavailable/stalled control endpoint (health
    // observation only), not a malformed admission/status record.
    reject_if(buf.is_empty(), ProbeFailure::Unavailable)?;
    let text = String::from_utf8_lossy(&buf);
    if !text.starts_with("ok\n") || !text.trim_end().ends_with("end") {
        return Err(ProbeFailure::Malformed);
    }
    let lock_state = text
        .lines()
        .find_map(|line| line.strip_prefix("lock_phase="))
        .map(AuthoritativeLockState::from_label);
    let lock_state = match lock_state {
        Some(AuthoritativeLockState::Unknown) => return Err(ProbeFailure::Malformed),
        Some(state) => state,
        None => return Err(ProbeFailure::Malformed),
    };
    let admission = match text
        .lines()
        .find_map(|line| line.strip_prefix("admission="))
    {
        Some("pre_admission") => ObservedAdmission::PreAdmission,
        Some("admitted") => ObservedAdmission::Admitted,
        _ => return Err(ProbeFailure::Malformed),
    };
    Ok(StatusObservation {
        lock_state,
        admission,
    })
}

#[derive(Clone, Copy)]
enum ManagedKind {
    Authority,
    Fallback,
}

struct Managed {
    child: Child,
    pgid: u32,
    kind: ManagedKind,
    session: FreshSession,
    gate_dir: Option<PathBuf>,
    gate_admit_sent: bool,
    started_at_ms: u64,
    next_probe_ms: u64,
    status_observed: bool,
    fallback_healthy: bool,
    reaped: bool,
    exit_clean: Option<bool>,
}

#[derive(Clone, Copy, Debug, Default)]
struct Retirement {
    proven: bool,
    survivors: u32,
    proc_unknown: bool,
}

impl Retirement {
    const fn proven() -> Self {
        Self {
            proven: true,
            survivors: 0,
            proc_unknown: false,
        }
    }
    const fn unproven(survivors: u32) -> Self {
        Self {
            proven: false,
            survivors,
            proc_unknown: false,
        }
    }
    const fn unknown() -> Self {
        Self {
            proven: false,
            survivors: 0,
            proc_unknown: true,
        }
    }
}

/// Result of a bounded process-group scan. Any unreadable, unparseable or
/// uncertain `/proc` state fails closed as `Unknown` rather than counting zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PgidScan {
    Zero,
    Members(u32),
    Unknown,
}

/// Scan live (non-zombie) processes in the process group using an injectable
/// proc root (production `/proc`). Only definitively vanished entries
/// (`NotFound` on the stat read) are tolerated; permission/I/O errors and
/// unparseable stat records return `Unknown` (fail closed).
fn process_group_members_in(proc_root: &Path, pgid: u32) -> PgidScan {
    let entries = match fs::read_dir(proc_root) {
        Ok(entries) => entries,
        Err(_) => return PgidScan::Unknown,
    };
    let mut count = 0u32;
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => return PgidScan::Unknown,
        };
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !name.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let stat_path = proc_root.join(name).join("stat");
        let stat = match fs::read_to_string(&stat_path) {
            Ok(stat) => stat,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return PgidScan::Unknown,
        };
        let Some((_, rest)) = stat.rsplit_once(')') else {
            return PgidScan::Unknown;
        };
        let mut fields = rest.split_whitespace();
        let Some(state) = fields.next() else {
            return PgidScan::Unknown;
        };
        if fields.next().is_none() {
            return PgidScan::Unknown;
        }
        let Some(pgrp) = fields.next().and_then(|v| v.parse::<u32>().ok()) else {
            return PgidScan::Unknown;
        };
        if matches!(state, "Z" | "X") {
            continue;
        }
        if pgrp == pgid {
            count = count.saturating_add(1);
        }
    }
    if count == 0 {
        PgidScan::Zero
    } else {
        PgidScan::Members(count)
    }
}

fn group_member_count(proc_root: &Path, pgid: u32) -> Option<u32> {
    match process_group_members_in(proc_root, pgid) {
        PgidScan::Zero => Some(0),
        PgidScan::Members(n) => Some(n),
        PgidScan::Unknown => None,
    }
}

fn reap_if_exited(managed: &mut Managed) {
    if !managed.reaped && matches!(managed.child.try_wait(), Ok(Some(_))) {
        managed.reaped = true;
    }
}

/// Bounded retirement proof: direct child reaped and no live process remains
/// in its process group (covers child/grandchild workers). Any `/proc`
/// uncertainty fails closed as unproven.
fn prove_retirement_in(managed: &mut Managed, timeout_ms: u64, proc_root: &Path) -> Retirement {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms.max(1));
    let mut last_members: u32;
    loop {
        if !managed.reaped {
            match managed.child.try_wait() {
                Ok(Some(_)) => managed.reaped = true,
                Ok(None) => {}
                Err(_) => return Retirement::unknown(),
            }
        }
        match process_group_members_in(proc_root, managed.pgid) {
            PgidScan::Unknown => return Retirement::unknown(),
            PgidScan::Zero if managed.reaped => return Retirement::proven(),
            PgidScan::Zero => last_members = 0,
            PgidScan::Members(n) => last_members = n,
        }
        if Instant::now() >= deadline {
            return Retirement::unproven(last_members.max(u32::from(!managed.reaped)).max(1));
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn prove_retirement(managed: &mut Managed, timeout_ms: u64) -> Retirement {
    prove_retirement_in(managed, timeout_ms, Path::new(PROC_ROOT))
}

/// Explicitly authorized process-group termination (terminal teardown or the
/// configured hung-termination path): bounded TERM then KILL, then proof.
fn terminate_managed_authorized(managed: &mut Managed, timeout_ms: u64) -> Retirement {
    let proc_root = Path::new(PROC_ROOT);
    let Some(pgid) = Pid::from_raw(managed.pgid as i32) else {
        return Retirement::unproven(1);
    };
    if !managed.reaped || group_member_count(proc_root, managed.pgid) != Some(0) {
        let _ = kill_process_group(pgid, Signal::TERM);
        let grace_deadline = Instant::now() + Duration::from_millis((timeout_ms / 2).clamp(5, 200));
        loop {
            reap_if_exited(managed);
            if managed.reaped && group_member_count(proc_root, managed.pgid) == Some(0) {
                return Retirement::proven();
            }
            if Instant::now() >= grace_deadline {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        let _ = kill_process_group(pgid, Signal::KILL);
    }
    prove_retirement(managed, timeout_ms)
}

#[derive(Default)]
struct TrackedPaths {
    authority_dir: Option<PathBuf>,
    fallback_dir: Option<PathBuf>,
    retirement_check: Option<Retirement>,
    cleanup: Option<Retirement>,
}

fn elapsed_ms(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}

#[inline(never)]
fn proof_label(r: Option<Retirement>, none: &'static str) -> &'static str {
    match r {
        Some(r) if r.proven => "proven",
        Some(_) => "unproven",
        None => none,
    }
}

#[inline(never)]
fn receipt_text(
    sup: &SessionSupervisor,
    config: &Config,
    paths: &TrackedPaths,
    outcome: &str,
    exit_code: &str,
    now_ms: u64,
) -> String {
    let dir_or_dash = |p: Option<&PathBuf>| {
        p.map(|p| p.display().to_string())
            .unwrap_or_else(|| "-".to_string())
    };
    let auth_reason = sup.last_auth_reason.map(AuthReason::label).unwrap_or("-");
    let mut out = format!(
        "receipt_version=1\n\
         outcome={outcome}\n\
         exit_code={exit_code}\n\
         phase={}\n\
         admission={}\n\
         health={}\n\
         session_begun={}\n\
         freshly_authenticated_startup={}\n\
         fallback_configured={}\n\
         fallback_attempts={}\n\
         fallback_used={}\n\
         fallback_healthy={}\n\
         startup_fallback_proof={}\n\
         last_lock_state={}\n\
         last_auth_reason={auth_reason}\n\
         reauthentication_required={}\n\
         probe_interval_ms={}\n\
         retirement_check={}\n\
         retirement_survivors={}\n\
         retirement_proc_unknown={}\n\
         cleanup_retirement={}\n\
         cleanup_survivors={}\n\
         cleanup_proc_unknown={}\n\
         env_policy={}\n\
         launch_dir={}\n\
         last_authority_runtime_dir={}\n\
         fallback_runtime_dir={}\n\
         transitions={}\n\
         receipt_entries={}\n\
         now_ms={now_ms}\n",
        sup.phase.label(),
        sup.admission.label(),
        sup.health.label(),
        u8::from(sup.session_begun),
        u8::from(sup.freshly_authenticated_startup),
        u8::from(sup.fallback_configured),
        sup.fallback_attempts,
        u8::from(sup.fallback_attempts > 0),
        u8::from(sup.fallback_healthy),
        sup.fallback_proof.label(),
        sup.last_lock_state.label(),
        u8::from(sup.last_auth_reason == Some(AuthReason::ReauthenticationRequired)),
        config.probe_interval_ms,
        proof_label(paths.retirement_check, "not_required"),
        paths.retirement_check.map(|r| r.survivors).unwrap_or(0),
        u8::from(paths.retirement_check.is_some_and(|r| r.proc_unknown)),
        proof_label(paths.cleanup, "none"),
        paths.cleanup.map(|r| r.survivors).unwrap_or(0),
        u8::from(paths.cleanup.is_some_and(|r| r.proc_unknown)),
        if config.isolated_test_env {
            "isolated_test_fixture"
        } else {
            "production"
        },
        config.launch_dir.display(),
        dir_or_dash(paths.authority_dir.as_ref()),
        dir_or_dash(paths.fallback_dir.as_ref()),
        sup.transitions,
        sup.receipt_len,
    );
    for (index, rec) in sup.receipt[..sup.receipt_len].iter().enumerate() {
        out.push_str(&format!(
            "transition_{index}=kind={} attempt={} health={} lock_state={} auth_reason={} completion={} now_ms={}\n",
            rec.kind.label(),
            rec.attempt,
            rec.health.label(),
            rec.lock_state.label(),
            rec.auth_reason.map(AuthReason::label).unwrap_or("-"),
            rec.completion.map(CompletionReason::label).unwrap_or("-"),
            rec.now_ms
        ));
    }
    out
}

fn write_receipt(
    sup: &SessionSupervisor,
    config: &Config,
    paths: &TrackedPaths,
    outcome: &str,
    exit_code: &str,
    now_ms: u64,
) -> Result<(), String> {
    let text = receipt_text(sup, config, paths, outcome, exit_code, now_ms);
    let receipt_path = config
        .receipt_path
        .as_deref()
        .ok_or_else(|| "receipt path not resolved".to_string())?;
    let dir = receipt_path
        .parent()
        .ok_or_else(|| "receipt path has no parent".to_string())?;
    let name = receipt_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("receipt");
    let tmp = dir.join(format!(".{name}.tmp"));
    fs::write(&tmp, text).map_err(|e| format!("write receipt tmp: {e}"))?;
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("receipt permissions: {e}"))?;
    fs::rename(&tmp, receipt_path).map_err(|e| format!("publish receipt: {e}"))
}

fn launch_dir_name_ok(name: &str) -> bool {
    name.len() == 14
        && name.starts_with("l-")
        && name[2..]
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Proven-retirement marker written only after the terminal receipt and a
/// fail-closed process-group cleanup proof (no managed process or proven
/// retirement). A launch directory without this exact marker is never pruned.
fn write_retired_marker(launch_dir: &Path) -> Result<(), String> {
    let tmp = launch_dir.join(format!(".{RETIRED_MARKER}.tmp-{}", std::process::id()));
    fs::write(&tmp, RETIRED_MARKER_CONTENT)
        .map_err(|e| format!("write retired marker tmp: {e}"))?;
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("retired marker permissions: {e}"))?;
    fs::rename(&tmp, launch_dir.join(RETIRED_MARKER))
        .map_err(|e| format!("publish retired marker: {e}"))
}

fn retired_candidate_mtime(path: &Path, euid: u32) -> Option<SystemTime> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_dir() || meta.file_type().is_symlink() {
        return None;
    }
    if meta.uid() != euid || meta.permissions().mode() & 0o077 != 0 {
        return None;
    }
    let marker = path.join(RETIRED_MARKER);
    let marker_meta = fs::symlink_metadata(&marker).ok()?;
    if !marker_meta.file_type().is_file()
        || marker_meta.file_type().is_symlink()
        || marker_meta.uid() != euid
        || marker_meta.len() > 64
    {
        return None;
    }
    let content = fs::read_to_string(&marker).ok()?;
    if content != RETIRED_MARKER_CONTENT {
        return None;
    }
    marker_meta.modified().ok()
}

/// Bounded, symlink-safe removal of a proven-retired launch directory. Never
/// follows symlinks (unlinks them), bounded depth/entry/removal budget, and
/// fail-closed on any metadata/read error (leaving the remainder untouched).
fn remove_tree_no_follow(path: &Path, depth: u32, budget: &mut usize) -> Result<(), ()> {
    reject_if(depth > 8 || *budget == 0, ())?;
    *budget -= 1;
    let meta = fs::symlink_metadata(path).map_err(|_| ())?;
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return fs::remove_file(path).map_err(|_| ());
    }
    let mut children = Vec::new();
    for entry in fs::read_dir(path).map_err(|_| ())? {
        let entry = entry.map_err(|_| ())?;
        children.push(entry.path());
        reject_if(children.len() > 256 || *budget == 0, ())?;
    }
    for child in children {
        remove_tree_no_follow(&child, depth + 1, budget)?;
    }
    fs::remove_dir(path).map_err(|_| ())
}

/// Prune only proven-retired launch directories under the Pikes-owned runtime
/// root, keeping at most `keep` of them newest-first by marker mtime. Active,
/// pending-retirement/unproven, wrong-owner/mode, symlinked, non-`l-<12hex>`
/// and unrelated entries are ignored and never deleted. A root/entry read
/// error stops pruning (fail closed); repeated/concurrent runs tolerate
/// vanished candidates and never delete the current launch.
fn prune_retired_launch_dirs(root: &Path, current: &Path, keep: usize) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let euid = rustix::process::geteuid().as_raw();
    let mut candidates: Vec<(SystemTime, PathBuf)> = Vec::new();
    for (index, entry) in entries.enumerate() {
        if index >= RETIRED_SCAN_LIMIT {
            break;
        }
        let Ok(entry) = entry else {
            return;
        };
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !launch_dir_name_ok(&name) {
            continue;
        }
        let path = entry.path();
        if path == current {
            continue;
        }
        if let Some(modified) = retired_candidate_mtime(&path, euid) {
            candidates.push((modified, path));
        }
    }
    crate::core::sort::sort_by(&mut candidates, |a, b| {
        b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)).is_lt()
    });
    if candidates.len() <= keep {
        return;
    }
    let mut removed = 0usize;
    let mut budget = RETIRED_REMOVE_BUDGET;
    for (_, path) in candidates.into_iter().skip(keep) {
        if removed >= RETIRED_PRUNE_LIMIT || budget == 0 {
            break;
        }
        if remove_tree_no_follow(&path, 0, &mut budget).is_ok() {
            removed += 1;
        }
    }
}

fn write_pid_file(root: &Path, label: &str, pid: u32) {
    let _ = fs::write(root.join(format!("{label}.pid")), format!("pid={pid}\n"));
}

fn record_io_error(root: &Path, message: &str) {
    if let Ok(mut file) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join("supervisor-errors.log"))
    {
        let _ = writeln!(file, "{message}");
    }
}

fn write_gate_marker(dir: &Path, name: &str, content: &str) -> Result<(), String> {
    let tmp = dir.join(format!(".{name}.tmp-{}", std::process::id()));
    fs::write(&tmp, content).map_err(|e| format!("write gate marker {name}: {e}"))?;
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("gate marker permissions {name}: {e}"))?;
    fs::rename(&tmp, dir.join(name)).map_err(|e| format!("publish gate marker {name}: {e}"))
}

fn read_gate_marker(dir: &Path, name: &str, expected: &str) -> Result<bool, String> {
    let path = dir.join(name);
    match fs::symlink_metadata(&path) {
        Ok(meta) => {
            if !meta.file_type().is_file() {
                return Err(format!("gate marker {name} is not a regular file"));
            }
            if meta.len() > MAX_ADMISSION_MARKER_BYTES {
                return Err(format!("gate marker {name} exceeds bound"));
            }
            let content = match fs::read_to_string(&path) {
                Ok(content) => content,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
                Err(e) => return Err(format!("read gate marker {name}: {e}")),
            };
            if content.trim() != expected {
                return Err(format!("malformed gate marker {name}"));
            }
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("stat gate marker {name}: {e}")),
    }
}

fn release_authority_gate(m: &mut Managed, sup: &mut SessionSupervisor, now_ms: u64) {
    if m.gate_admit_sent || sup.admission != AdmissionState::PreAdmission {
        return;
    }
    // The pre-admission contract includes a live private control socket. A
    // process that only published a marker (for example a dying early-exit
    // fixture without a control endpoint) must never race the supervisor into
    // releasing admission; this keeps pre-admission early exits deterministic
    // without changing the gate marker handshake or releasing after exit.
    let ctl = m.session.run_dir.join("ctl.sock");
    if !fs::symlink_metadata(&ctl).is_ok_and(|meta| meta.file_type().is_socket()) {
        return;
    }
    // Re-check child exit immediately before releasing so a dying authority is
    // never released post hoc; the caller classifies the observed exit.
    if let Ok(Some(status)) = m.child.try_wait() {
        m.reaped = true;
        m.exit_clean = Some(status.success());
        return;
    }
    let Some(dir) = m.gate_dir.clone() else {
        return;
    };
    match write_gate_marker(&dir, ADMISSION_MARKER_ADMIT, "admit\n") {
        Ok(()) => {
            m.gate_admit_sent = true;
            sup.on_admission_release_sent(now_ms);
        }
        Err(_) => {
            sup.on_admission_ambiguous(now_ms);
        }
    }
}

/// Observe private gate markers. `allow_release` is false when the child exit
/// has already been observed so a dying authority is never released post hoc.
fn observe_authority_gate(
    m: &mut Managed,
    sup: &mut SessionSupervisor,
    now_ms: u64,
    allow_release: bool,
) {
    let Some(dir) = m.gate_dir.clone() else {
        return;
    };
    match fs::symlink_metadata(&dir) {
        Ok(meta) if meta.file_type().is_dir() => {}
        _ => {
            sup.on_admission_ambiguous(now_ms);
            return;
        }
    }
    match read_gate_marker(&dir, ADMISSION_MARKER_PRE, "pre_admission") {
        Ok(true) => {
            sup.on_admission_pre_admission(now_ms);
        }
        Ok(false) => {}
        Err(_) => {
            sup.on_admission_ambiguous(now_ms);
        }
    }
    // An `admit` release token that the supervisor did not write is
    // contradictory pre-admission evidence; malformed/unreadable is ambiguous.
    match read_gate_marker(&dir, ADMISSION_MARKER_ADMIT, "admit") {
        Ok(true) => {
            if !m.gate_admit_sent {
                sup.on_admission_ambiguous(now_ms);
            }
        }
        Ok(false) => {}
        Err(_) => {
            sup.on_admission_ambiguous(now_ms);
        }
    }
    if allow_release {
        release_authority_gate(m, sup, now_ms);
    }
    match read_gate_marker(&dir, ADMISSION_MARKER_ADMITTED, "admitted") {
        Ok(true) => {
            sup.on_admission_admitted(now_ms);
        }
        Ok(false) => {}
        Err(_) => {
            sup.on_admission_ambiguous(now_ms);
        }
    }
}

/// Positive pre-admission fallback proof (D79): before permitting an early
/// exit fallback the supervisor independently confirms that admission was
/// never released and that the authority honored the admission contract:
/// the private gate holds only the exact `pre_admission` marker (no
/// `admit`/`admitted` markers), no release token was sent, no session began,
/// and no client-facing listener artifact exists in the authority runtime dir.
/// Any contradiction or I/O uncertainty fails closed as ambiguous.
fn verify_pre_admission_unreleased(m: &Managed, sup: &mut SessionSupervisor, now_ms: u64) {
    if sup.admission != AdmissionState::PreAdmission {
        return;
    }
    if sup.session_begun || m.gate_admit_sent {
        sup.on_admission_ambiguous(now_ms);
        return;
    }
    let Some(dir) = m.gate_dir.as_ref() else {
        sup.on_admission_ambiguous(now_ms);
        return;
    };
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.file_type().is_dir() && !meta.file_type().is_symlink() => {}
        _ => {
            sup.on_admission_ambiguous(now_ms);
            return;
        }
    }
    let pre = read_gate_marker(dir, ADMISSION_MARKER_PRE, "pre_admission");
    let admit = read_gate_marker(dir, ADMISSION_MARKER_ADMIT, "admit");
    let admitted = read_gate_marker(dir, ADMISSION_MARKER_ADMITTED, "admitted");
    if !(matches!(pre, Ok(true)) && matches!(admit, Ok(false)) && matches!(admitted, Ok(false))) {
        sup.on_admission_ambiguous(now_ms);
        return;
    }
    for name in CLIENT_LISTENER_ARTIFACTS {
        match fs::symlink_metadata(m.session.run_dir.join(name)) {
            Ok(_) => {
                sup.on_admission_ambiguous(now_ms);
                return;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => {
                sup.on_admission_ambiguous(now_ms);
                return;
            }
        }
    }
}

fn spawn_managed(
    config: &Config,
    paths: &mut TrackedPaths,
    kind: ManagedKind,
    attempt: u32,
    now_ms: u64,
) -> Result<Managed, String> {
    let (label, program, args) = match kind {
        ManagedKind::Authority => (
            format!("authority-{attempt}"),
            &config.authority_program,
            &config.authority_args,
        ),
        ManagedKind::Fallback => (
            format!("fallback-{attempt}"),
            config
                .fallback_program
                .as_ref()
                .ok_or_else(|| "fallback not configured".to_string())?,
            &config.fallback_args,
        ),
    };
    let session = create_session(&config.launch_dir, &label, config.isolated_test_env)?;
    let gate_dir = match kind {
        ManagedKind::Authority => {
            let dir = session.run_dir.join("gate");
            prepare_private_dir(&dir, false)?;
            Some(dir)
        }
        ManagedKind::Fallback => None,
    };
    // The child's Wayland socket lives in this generation's private runtime
    // dir and is exposed as absolute WAYLAND_DISPLAY while the user's
    // XDG_RUNTIME_DIR stays inherited. Isolated fixture keeps cleared layout.
    let role = match kind {
        ManagedKind::Authority => EnvRole::Authority,
        ManagedKind::Fallback => EnvRole::Fallback,
    };
    let wayland_display = role.wayland_display(&session, config.isolated_test_env);
    let child = spawn_child(
        program,
        args,
        &session,
        config.isolated_test_env,
        wayland_display.as_deref(),
        gate_dir.as_deref(),
    )?;
    let pgid = child.id();
    write_pid_file(&config.launch_dir, &label, pgid);
    match kind {
        ManagedKind::Authority => paths.authority_dir = Some(session.run_dir.clone()),
        ManagedKind::Fallback => paths.fallback_dir = Some(session.run_dir.clone()),
    }
    Ok(Managed {
        child,
        pgid,
        kind,
        session,
        gate_dir,
        gate_admit_sent: false,
        started_at_ms: now_ms,
        // Delay the first status probe by one full interval; admission is
        // proven deterministically via the gate, never by probe timing.
        next_probe_ms: now_ms.saturating_add(config.probe_interval_ms),
        status_observed: false,
        fallback_healthy: false,
        reaped: false,
        exit_clean: None,
    })
}

fn poll_managed(
    managed: &mut Option<Managed>,
    config: &Config,
    sup: &mut SessionSupervisor,
    start: Instant,
) -> Option<SupervisorDecision> {
    let m = managed.as_mut()?;
    if !m.reaped {
        match m.child.try_wait() {
            Ok(Some(status)) => {
                m.reaped = true;
                let clean = status.success();
                m.exit_clean = Some(clean);
                let now = elapsed_ms(start);
                if matches!(m.kind, ManagedKind::Authority) {
                    // Drain gate markers already written before classifying the
                    // death, but never release admission post hoc. A definite
                    // pre-admission fallback additionally requires positive proof
                    // that no release/client listener existed.
                    observe_authority_gate(m, sup, now, false);
                    verify_pre_admission_unreleased(m, sup, now);
                }
                return Some(match m.kind {
                    ManagedKind::Authority => sup.on_authority_terminated(clean, now),
                    ManagedKind::Fallback => {
                        if clean && m.fallback_healthy {
                            sup.on_fallback_clean_exit(now)
                        } else {
                            sup.on_fallback_failure(now)
                        }
                    }
                });
            }
            Ok(None) => {}
            Err(_) => return None,
        }
    }
    let now = elapsed_ms(start);
    match m.kind {
        ManagedKind::Authority => {
            observe_authority_gate(m, sup, now, true);
            if m.reaped {
                // Child exited while observing/releasing the gate: classify the
                // death now without any post-hoc release.
                observe_authority_gate(m, sup, now, false);
                verify_pre_admission_unreleased(m, sup, now);
                let clean = m.exit_clean.unwrap_or(false);
                return Some(sup.on_authority_terminated(clean, now));
            }
            if now < m.next_probe_ms {
                return None;
            }
            m.next_probe_ms = now.saturating_add(config.probe_interval_ms);
            let timeout_ready = m.status_observed
                || now >= m.started_at_ms.saturating_add(AUTHORITY_START_TIMEOUT_MS);
            match probe_status(&m.session.run_dir, config.probe_timeout_ms) {
                Ok(obs) => {
                    m.status_observed = true;
                    let decision =
                        sup.on_authority_status(obs.lock_state, obs.admission, elapsed_ms(start));
                    if decision != SupervisorDecision::Continue {
                        return Some(decision);
                    }
                    if sup.admission == AdmissionState::PreAdmission {
                        release_authority_gate(m, sup, elapsed_ms(start));
                    }
                }
                Err(failure) => {
                    if matches!(failure, ProbeFailure::Malformed) {
                        sup.on_admission_ambiguous(elapsed_ms(start));
                    }
                    if timeout_ready {
                        let decision = sup.on_probe_miss(elapsed_ms(start));
                        if decision != SupervisorDecision::Continue {
                            return Some(decision);
                        }
                    }
                }
            }
        }
        ManagedKind::Fallback => {
            if !m.fallback_healthy {
                let elapsed = now.saturating_sub(m.started_at_ms);
                let ready = match config.fallback_ready_file.as_deref() {
                    Some(name) => m.session.run_dir.join(name).is_file(),
                    None => elapsed >= FALLBACK_HEALTH_GRACE_MS,
                };
                if ready {
                    m.fallback_healthy = true;
                    let decision = sup.on_fallback_healthy(elapsed_ms(start));
                    if decision != SupervisorDecision::Continue {
                        return Some(decision);
                    }
                } else if elapsed >= config.fallback_start_timeout_ms {
                    return Some(sup.on_fallback_failure(elapsed_ms(start)));
                }
            }
        }
    }
    None
}

/// Terminal teardown is an explicitly authorized termination path: stop any
/// running managed process group and record bounded retirement proof.
fn finalize_managed(managed: &mut Option<Managed>, paths: &mut TrackedPaths) {
    if let Some(m) = managed.as_mut() {
        paths.cleanup = Some(
            if !m.reaped || group_member_count(Path::new(PROC_ROOT), m.pgid) != Some(0) {
                terminate_managed_authorized(m, RETIREMENT_TIMEOUT_MS)
            } else {
                Retirement::proven()
            },
        );
    }
    *managed = None;
}

fn finish(
    sup: &SessionSupervisor,
    config: &Config,
    paths: &TrackedPaths,
    outcome: &str,
    code: u8,
    now_ms: u64,
) -> Result<u8, String> {
    write_receipt(sup, config, paths, outcome, &code.to_string(), now_ms)?;
    // Mark this launch directory retired only when there is positive proof
    // that no managed process (or survivor) remains. Spawn-failed/no-child
    // launches have no managed process; any unproven cleanup stays unmarked
    // and is therefore never pruned.
    let retired_ok = paths
        .cleanup
        .is_none_or(|r| r.proven && !r.proc_unknown && r.survivors == 0);
    if retired_ok {
        if let Err(e) = write_retired_marker(&config.launch_dir) {
            record_io_error(
                &config.launch_dir,
                &format!("write retired marker failed: {e}"),
            );
        }
        prune_retired_launch_dirs(
            &config.runtime_root,
            &config.launch_dir,
            RETIRED_KEEP.saturating_sub(1),
        );
    }
    Ok(code)
}

pub fn run_cli(args: &[String]) -> Result<u8, String> {
    let mut config = Config::parse(args)?;
    prepare_private_dir(&config.runtime_root, true)?;
    config.launch_dir = create_launch_dir(&config.runtime_root)?;
    prune_retired_launch_dirs(
        &config.runtime_root,
        &config.launch_dir,
        RETIRED_KEEP.saturating_sub(1),
    );
    if config.receipt_path.is_none() {
        config.receipt_path = Some(config.launch_dir.join("supervisor-receipt.txt"));
    }
    let start = Instant::now();
    let mut sup = SessionSupervisor::new(
        config.freshly_authenticated_startup,
        config.fallback_program.is_some(),
    )
    .with_unresponsive_termination(config.unresponsive_terminate_after_ms);
    let mut paths = TrackedPaths::default();
    let mut managed: Option<Managed> = None;
    let mut last_written: Option<(SupervisorPhase, u64)> = None;
    let mut decision = sup.start(0);
    'outer: loop {
        match decision {
            SupervisorDecision::Continue => {}
            SupervisorDecision::StartAuthority { attempt } => {
                match spawn_managed(
                    &config,
                    &mut paths,
                    ManagedKind::Authority,
                    attempt,
                    elapsed_ms(start),
                ) {
                    Ok(child) => {
                        managed = Some(child);
                        decision = SupervisorDecision::Continue;
                    }
                    Err(e) => {
                        record_io_error(
                            &config.launch_dir,
                            &format!("authority spawn failed: {e}"),
                        );
                        decision = sup.on_authority_spawn_failed(elapsed_ms(start));
                        continue 'outer;
                    }
                }
            }
            SupervisorDecision::VerifyRetirement => {
                let result = match managed.as_mut() {
                    Some(m) => prove_retirement(m, RETIREMENT_TIMEOUT_MS),
                    None => Retirement::proven(),
                };
                paths.retirement_check = Some(result);
                let now = elapsed_ms(start);
                decision = if result.proven {
                    sup.on_retirement_proven(now)
                } else {
                    sup.on_retirement_unproven(now)
                };
                continue 'outer;
            }
            SupervisorDecision::StartFallback { attempt } => {
                match spawn_managed(
                    &config,
                    &mut paths,
                    ManagedKind::Fallback,
                    attempt,
                    elapsed_ms(start),
                ) {
                    Ok(child) => {
                        managed = Some(child);
                        decision = SupervisorDecision::Continue;
                    }
                    Err(e) => {
                        record_io_error(&config.launch_dir, &format!("fallback spawn failed: {e}"));
                        decision = sup.on_fallback_failure(elapsed_ms(start));
                        continue 'outer;
                    }
                }
            }
            SupervisorDecision::TerminateUnresponsiveAuthorized => {
                let now = elapsed_ms(start);
                if let Some(m) = managed.as_mut() {
                    paths.cleanup = Some(terminate_managed_authorized(m, RETIREMENT_TIMEOUT_MS));
                }
                managed = None;
                decision = sup.on_authorized_termination(now);
                continue 'outer;
            }
            SupervisorDecision::AuthRequired { .. } => {
                let now = elapsed_ms(start);
                finalize_managed(&mut managed, &mut paths);
                return finish(
                    &sup,
                    &config,
                    &paths,
                    "auth_required",
                    EXIT_AUTH_REQUIRED,
                    now,
                );
            }
            SupervisorDecision::Complete { .. } => {
                let now = elapsed_ms(start);
                finalize_managed(&mut managed, &mut paths);
                let outcome = sup
                    .last_completion
                    .map(CompletionReason::label)
                    .unwrap_or("complete");
                return finish(&sup, &config, &paths, outcome, EXIT_OK, now);
            }
        }
        let signature = (sup.phase, sup.transitions);
        if last_written != Some(signature) {
            write_receipt(
                &sup,
                &config,
                &paths,
                "running",
                "pending",
                elapsed_ms(start),
            )?;
            last_written = Some(signature);
        }
        if let Some(next) = poll_managed(&mut managed, &config, &mut sup, start) {
            decision = next;
            continue 'outer;
        }
        thread::sleep(Duration::from_millis(config.tick_ms()));
    }
}

/// Bounded receipt parser used by contracts/tests (not on any authority path).
pub fn parse_receipt(text: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for line in text.lines() {
        if let Some((key, value)) = line.split_once('=') {
            map.entry(key.to_string())
                .or_insert_with(|| value.to_string());
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_FAKE_PROC: AtomicU64 = AtomicU64::new(1);

    fn fake_proc_root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "pikes-fake-proc-{}-{}-{}",
            std::process::id(),
            name,
            NEXT_FAKE_PROC.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&dir)
            .expect("create fake proc root");
        dir
    }

    fn write_proc_entry(root: &Path, pid: &str, stat: Option<&str>) {
        let entry = root.join(pid);
        fs::create_dir_all(&entry).expect("create fake pid dir");
        if let Some(stat) = stat {
            fs::write(entry.join("stat"), stat).expect("write fake stat");
        }
    }

    fn fake_stat(pid: u32, state: &str, pgrp: u32) -> String {
        format!("{pid} (pikes-test) {state} 1 {pgrp} 1 0 0")
    }

    fn managed_for_test(proc_root: &Path, pgid: u32) -> Managed {
        let child = Command::new("/bin/sh")
            .arg("-c")
            .arg("exit 0")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn test child");
        let session = FreshSession {
            run_dir: proc_root.to_path_buf(),
            home_dir: proc_root.to_path_buf(),
            log_path: proc_root.join("log"),
        };
        Managed {
            child,
            pgid,
            kind: ManagedKind::Authority,
            session,
            gate_dir: None,
            gate_admit_sent: false,
            started_at_ms: 0,
            next_probe_ms: 0,
            status_observed: false,
            fallback_healthy: false,
            reaped: false,
            exit_clean: None,
        }
    }

    #[test]
    fn unreadable_or_missing_proc_root_fails_closed_unknown() {
        let base = fake_proc_root("missing-parent");
        let missing = base.join("does-not-exist");
        assert_eq!(process_group_members_in(&missing, 42), PgidScan::Unknown);
        assert_eq!(group_member_count(&missing, 42), None);
        let file = base.join("regular-file");
        fs::write(&file, "not a procfs").expect("write regular file");
        assert_eq!(process_group_members_in(&file, 42), PgidScan::Unknown);
        let mut managed = managed_for_test(&base, 42);
        let result = prove_retirement_in(&mut managed, 20, &missing);
        assert!(!result.proven);
        assert!(result.proc_unknown);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn unreadable_or_unparseable_member_stat_fails_closed_unknown() {
        let root = fake_proc_root("unreadable");
        write_proc_entry(&root, "100", Some(&fake_stat(100, "S", 42)));
        // A directory where stat is expected produces a non-NotFound I/O error.
        fs::create_dir_all(root.join("101").join("stat")).expect("stat dir error fixture");
        assert_eq!(process_group_members_in(&root, 42), PgidScan::Unknown);
        let _ = fs::remove_dir_all(&root);

        let root = fake_proc_root("unparseable");
        write_proc_entry(&root, "100", Some("garbage without parens"));
        assert_eq!(process_group_members_in(&root, 42), PgidScan::Unknown);
        let root2 = fake_proc_root("unparseable-pgrp");
        write_proc_entry(&root2, "100", Some("100 (pikes) S 1 not-a-pgrp 1"));
        assert_eq!(process_group_members_in(&root2, 42), PgidScan::Unknown);
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&root2);
    }

    #[test]
    fn unrelated_pgid_members_and_zombies_are_excluded() {
        let root = fake_proc_root("counts");
        write_proc_entry(&root, "100", Some(&fake_stat(100, "S", 99)));
        write_proc_entry(&root, "101", Some(&fake_stat(101, "S", 42)));
        write_proc_entry(&root, "102", Some(&fake_stat(102, "Z", 42)));
        write_proc_entry(&root, "103", Some(&fake_stat(103, "X", 42)));
        write_proc_entry(&root, "104", Some(&fake_stat(104, "R", 42)));
        write_proc_entry(&root, "self", Some(&fake_stat(1, "S", 42)));
        assert_eq!(process_group_members_in(&root, 42), PgidScan::Members(2));
        assert_eq!(process_group_members_in(&root, 99), PgidScan::Members(1));
        assert_eq!(process_group_members_in(&root, 7), PgidScan::Zero);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn vanished_proc_entry_is_tolerated_but_errors_are_not() {
        let root = fake_proc_root("vanished");
        // Entry observed in the directory listing whose stat vanished before
        // read: NotFound is tolerated like a process that exited mid-scan.
        write_proc_entry(&root, "200", None);
        assert_eq!(process_group_members_in(&root, 42), PgidScan::Zero);
        write_proc_entry(&root, "201", Some(&fake_stat(201, "S", 42)));
        assert_eq!(process_group_members_in(&root, 42), PgidScan::Members(1));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn zero_live_members_and_reaped_child_is_proven() {
        let root = fake_proc_root("proven");
        let mut managed = managed_for_test(&root, 42);
        // The real child may or may not be reaped yet; prove_retirement_in
        // reaps it via try_wait and then requires a known-zero process group.
        let result = prove_retirement_in(&mut managed, 500, &root);
        assert!(result.proven, "empty fake proc + reaped child must prove");
        assert!(!result.proc_unknown);
        assert_eq!(result.survivors, 0);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn live_member_in_pgid_blocks_retirement_proof() {
        let root = fake_proc_root("survivor");
        write_proc_entry(&root, "300", Some(&fake_stat(300, "S", 42)));
        let mut managed = managed_for_test(&root, 42);
        let result = prove_retirement_in(&mut managed, 30, &root);
        assert!(!result.proven);
        assert!(!result.proc_unknown);
        assert_eq!(result.survivors, 1);
        let _ = fs::remove_dir_all(&root);
    }
}
