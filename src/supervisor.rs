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
//! - the authority gets a cleared environment with fresh paths; the production
//!   fallback preserves the user environment/config/home/themes/session
//!   services while replacing `XDG_RUNTIME_DIR` and stripping stale compositor
//!   variables (`WAYLAND_*`, `HYPRLAND_*`, `PIKES_*`, `DISPLAY`).
//!
//! Honest scope: contract/lab supervisor only; no login manager/PAM/seat
//! lifecycle, no host changes and no real Hyprland execution in this lab.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use rustix::process::{kill_process_group, Pid, Signal};

use crate::core::session_supervisor::{
    AuthReason, AuthoritativeLockState, CompletionReason, SessionSupervisor, SupervisorDecision,
    SupervisorPhase,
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

fn usage() -> String {
    "usage: pikes session-supervisor --runtime-root DIR [--receipt PATH] \
     [--freshly-authenticated-startup] [--authority PATH] [--authority-arg ARG]... \
     [--fallback PATH] [--fallback-arg ARG]... [--fallback-ready-file NAME] \
     [--probe-interval-ms N] [--probe-timeout-ms N] [--fallback-start-timeout-ms N] \
     [--authorized-terminate-unresponsive-ms N]"
        .to_string()
}

struct Config {
    runtime_root: PathBuf,
    receipt_path: PathBuf,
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
}

fn take_value(args: &[String], i: &mut usize, flag: &str) -> Result<String, String> {
    *i += 1;
    args.get(*i)
        .cloned()
        .ok_or_else(|| format!("missing value for {flag}"))
}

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

fn validate_program_path(flag: &str, path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() || !path.is_absolute() {
        return Err(format!("{flag} must be an absolute path"));
    }
    Ok(())
}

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
        let receipt_path =
            receipt_path.unwrap_or_else(|| runtime_root.join("supervisor-receipt.txt"));
        if !receipt_path.is_absolute() {
            return Err("--receipt must be an absolute path".to_string());
        }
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

fn create_private_dir(path: &Path) -> Result<(), String> {
    fs::DirBuilder::new()
        .mode(0o700)
        .create(path)
        .map_err(|e| format!("create fresh dir {}: {e}", path.display()))
}

/// Fresh private runtime dir/log; `isolated_home` creates a private authority
/// home, otherwise the user's HOME is preserved for the production fallback.
fn create_session(root: &Path, label: &str, isolated_home: bool) -> Result<FreshSession, String> {
    let run_dir = root.join(label);
    let log_path = root.join(format!("{label}.log"));
    create_private_dir(&run_dir)?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&log_path)
        .map_err(|e| format!("create fresh log {}: {e}", log_path.display()))?;
    let home_dir = if isolated_home {
        let home = root.join(format!("home-{label}"));
        create_private_dir(&home)?;
        for sub in ["config", "cache", "data", "tmp"] {
            create_private_dir(&home.join(sub))?;
        }
        home
    } else {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_dir())
            .unwrap_or_else(|| run_dir.clone())
    };
    Ok(FreshSession {
        run_dir,
        home_dir,
        log_path,
    })
}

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

/// Stale compositor/session variables removed from the production fallback.
fn is_stale_compositor_env(key: &str) -> bool {
    matches!(
        key,
        "WAYLAND_DISPLAY"
            | "WAYLAND_SOCKET"
            | "DISPLAY"
            | "XAUTHORITY"
            | "XDG_RUNTIME_DIR"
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

fn spawn_child(
    program: &Path,
    args: &[String],
    session: &FreshSession,
    production_fallback: bool,
) -> Result<Child, String> {
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&session.log_path)
        .map_err(|e| format!("open log: {e}"))?;
    let mut cmd = Command::new(program);
    cmd.env_clear();
    if production_fallback {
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
        cmd.env("XDG_RUNTIME_DIR", &session.run_dir);
    } else {
        cmd.env("PATH", "/usr/bin:/bin");
        cmd.env("HOME", &session.home_dir);
        cmd.env("XDG_RUNTIME_DIR", &session.run_dir);
        cmd.env("XDG_CONFIG_HOME", session.home_dir.join("config"));
        cmd.env("XDG_CACHE_HOME", session.home_dir.join("cache"));
        cmd.env("XDG_DATA_HOME", session.home_dir.join("data"));
        cmd.env("TMPDIR", session.home_dir.join("tmp"));
        cmd.env("LANG", "C");
        cmd.env("LC_ALL", "C");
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

fn probe_status(run_dir: &Path, timeout_ms: u64) -> Result<AuthoritativeLockState, String> {
    let mut stream =
        UnixStream::connect(run_dir.join("ctl.sock")).map_err(|e| format!("connect ctl: {e}"))?;
    let timeout = Duration::from_millis(timeout_ms.max(1));
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|e| format!("set read timeout: {e}"))?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(|e| format!("set write timeout: {e}"))?;
    stream
        .write_all(b"status\n")
        .map_err(|e| format!("write status: {e}"))?;
    stream
        .shutdown(Shutdown::Write)
        .map_err(|e| format!("shutdown status: {e}"))?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) if buf.len().saturating_add(n) <= MAX_PROBE_BYTES => {
                buf.extend_from_slice(&chunk[..n])
            }
            Ok(_) => return Err("status response exceeds bound".to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("read status: {e}")),
        }
    }
    let text = String::from_utf8_lossy(&buf);
    if !text.starts_with("ok\n") || !text.trim_end().ends_with("end") {
        return Err("malformed status response".to_string());
    }
    let lock_state = text
        .lines()
        .find_map(|line| line.strip_prefix("lock_phase="))
        .map(AuthoritativeLockState::from_label);
    match lock_state {
        Some(AuthoritativeLockState::Unknown) => Err("unknown lock_phase".to_string()),
        Some(state) => Ok(state),
        None => Err("missing lock_phase".to_string()),
    }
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
    started_at_ms: u64,
    next_probe_ms: u64,
    status_observed: bool,
    fallback_healthy: bool,
    reaped: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Retirement {
    proven: bool,
    survivors: u32,
}

impl Retirement {
    fn proven() -> Self {
        Self {
            proven: true,
            survivors: 0,
        }
    }
    fn unproven(survivors: u32) -> Self {
        Self {
            proven: false,
            survivors,
        }
    }
}

/// Count live (non-zombie) processes in the process group. Bounded `/proc`
/// snapshot; never signals anything.
fn process_group_members(pgid: u32) -> u32 {
    let Ok(entries) = fs::read_dir("/proc") else {
        return 0;
    };
    let mut count = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if !name.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(stat) = fs::read_to_string(format!("/proc/{name}/stat")) else {
            continue;
        };
        let Some((_, rest)) = stat.rsplit_once(')') else {
            continue;
        };
        let mut fields = rest.split_whitespace();
        let state = fields.next();
        let _ = fields.next();
        let pgrp = fields.next().and_then(|v| v.parse::<u32>().ok());
        if !matches!(state, Some("Z") | Some("X")) && pgrp == Some(pgid) {
            count += 1;
        }
    }
    count
}

fn reap_if_exited(managed: &mut Managed) {
    if !managed.reaped && matches!(managed.child.try_wait(), Ok(Some(_))) {
        managed.reaped = true;
    }
}

/// Bounded retirement proof: direct child reaped and no live process remains
/// in its process group (covers child/grandchild workers).
fn prove_retirement(managed: &mut Managed, timeout_ms: u64) -> Retirement {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms.max(1));
    loop {
        if !managed.reaped {
            match managed.child.try_wait() {
                Ok(Some(_)) => managed.reaped = true,
                Ok(None) => {}
                Err(_) => return Retirement::unproven(process_group_members(managed.pgid).max(1)),
            }
        }
        let members = process_group_members(managed.pgid);
        if managed.reaped && members == 0 {
            return Retirement::proven();
        }
        if Instant::now() >= deadline {
            return Retirement::unproven(members.max(u32::from(!managed.reaped)));
        }
        thread::sleep(Duration::from_millis(5));
    }
}

/// Explicitly authorized process-group termination (terminal teardown or the
/// configured hung-termination path): bounded TERM then KILL, then proof.
fn terminate_managed_authorized(managed: &mut Managed, timeout_ms: u64) -> Retirement {
    let Some(pgid) = Pid::from_raw(managed.pgid as i32) else {
        return Retirement::unproven(1);
    };
    if !managed.reaped || process_group_members(managed.pgid) > 0 {
        let _ = kill_process_group(pgid, Signal::TERM);
        let grace_deadline = Instant::now() + Duration::from_millis((timeout_ms / 2).clamp(5, 200));
        loop {
            reap_if_exited(managed);
            if managed.reaped && process_group_members(managed.pgid) == 0 {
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

fn proof_label(r: Option<Retirement>, none: &'static str) -> &'static str {
    match r {
        Some(r) if r.proven => "proven",
        Some(_) => "unproven",
        None => none,
    }
}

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
         health={}\n\
         session_begun={}\n\
         freshly_authenticated_startup={}\n\
         fallback_configured={}\n\
         fallback_attempts={}\n\
         fallback_used={}\n\
         fallback_healthy={}\n\
         last_lock_state={}\n\
         last_auth_reason={auth_reason}\n\
         reauthentication_required={}\n\
         probe_interval_ms={}\n\
         retirement_check={}\n\
         retirement_survivors={}\n\
         cleanup_retirement={}\n\
         cleanup_survivors={}\n\
         last_authority_runtime_dir={}\n\
         fallback_runtime_dir={}\n\
         transitions={}\n\
         receipt_entries={}\n\
         now_ms={now_ms}\n",
        sup.phase.label(),
        sup.health.label(),
        u8::from(sup.session_begun),
        u8::from(sup.freshly_authenticated_startup),
        u8::from(sup.fallback_configured),
        sup.fallback_attempts,
        u8::from(sup.fallback_attempts > 0),
        u8::from(sup.fallback_healthy),
        sup.last_lock_state.label(),
        u8::from(sup.last_auth_reason == Some(AuthReason::ReauthenticationRequired)),
        config.probe_interval_ms,
        proof_label(paths.retirement_check, "not_required"),
        paths.retirement_check.map(|r| r.survivors).unwrap_or(0),
        proof_label(paths.cleanup, "none"),
        paths.cleanup.map(|r| r.survivors).unwrap_or(0),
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
    let dir = config
        .receipt_path
        .parent()
        .ok_or_else(|| "receipt path has no parent".to_string())?;
    let tmp = dir.join(format!(
        ".{}.tmp",
        config
            .receipt_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("receipt")
    ));
    fs::write(&tmp, text).map_err(|e| format!("write receipt tmp: {e}"))?;
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("receipt permissions: {e}"))?;
    fs::rename(&tmp, &config.receipt_path).map_err(|e| format!("publish receipt: {e}"))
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

fn spawn_managed(
    config: &Config,
    paths: &mut TrackedPaths,
    kind: ManagedKind,
    attempt: u32,
    now_ms: u64,
) -> Result<Managed, String> {
    let (label, program, args, isolated) = match kind {
        ManagedKind::Authority => (
            format!("authority-{attempt}"),
            &config.authority_program,
            &config.authority_args,
            true,
        ),
        ManagedKind::Fallback => (
            format!("fallback-{attempt}"),
            config
                .fallback_program
                .as_ref()
                .ok_or_else(|| "fallback not configured".to_string())?,
            &config.fallback_args,
            false,
        ),
    };
    let session = create_session(&config.runtime_root, &label, isolated)?;
    let child = spawn_child(program, args, &session, !isolated)?;
    let pgid = child.id();
    write_pid_file(&config.runtime_root, &label, pgid);
    match kind {
        ManagedKind::Authority => paths.authority_dir = Some(session.run_dir.clone()),
        ManagedKind::Fallback => paths.fallback_dir = Some(session.run_dir.clone()),
    }
    Ok(Managed {
        child,
        pgid,
        kind,
        session,
        started_at_ms: now_ms,
        next_probe_ms: now_ms,
        status_observed: false,
        fallback_healthy: false,
        reaped: false,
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
                let now = elapsed_ms(start);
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
            if now < m.next_probe_ms {
                return None;
            }
            m.next_probe_ms = now.saturating_add(config.probe_interval_ms);
            match probe_status(&m.session.run_dir, config.probe_timeout_ms) {
                Ok(lock_state) => {
                    m.status_observed = true;
                    let decision = sup.on_authority_status(lock_state, elapsed_ms(start));
                    if decision != SupervisorDecision::Continue {
                        return Some(decision);
                    }
                }
                Err(_) => {
                    if m.status_observed
                        || now >= m.started_at_ms.saturating_add(AUTHORITY_START_TIMEOUT_MS)
                    {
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
        paths.cleanup = Some(if !m.reaped || process_group_members(m.pgid) > 0 {
            terminate_managed_authorized(m, RETIREMENT_TIMEOUT_MS)
        } else {
            Retirement::proven()
        });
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
    Ok(code)
}

pub fn run_cli(args: &[String]) -> Result<u8, String> {
    let config = Config::parse(args)?;
    match fs::DirBuilder::new()
        .mode(0o700)
        .create(&config.runtime_root)
    {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            if !config.runtime_root.is_dir() {
                return Err("--runtime-root exists and is not a directory".to_string());
            }
            fs::set_permissions(&config.runtime_root, fs::Permissions::from_mode(0o700))
                .map_err(|e| format!("runtime root permissions: {e}"))?;
        }
        Err(e) => return Err(format!("create runtime root: {e}")),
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
                            &config.runtime_root,
                            &format!("authority spawn failed: {e}"),
                        );
                        decision = sup.on_authority_terminated(false, elapsed_ms(start));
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
                        record_io_error(
                            &config.runtime_root,
                            &format!("fallback spawn failed: {e}"),
                        );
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
