//! Separate bounded session-supervisor process (`pikes session-supervisor` /
//! argv0 alias `pikes-session`).
//!
//! This process is deliberately separate from the session authority and is
//! never part of the frame or input path. It owns no Wayland protocol objects,
//! shared-memory snapshots or client connections. It launches a fresh authority
//! in a private runtime directory, monitors process exit/readiness/status
//! through the existing private control socket, and executes the pure
//! deterministic policy in `pikes::core::session_supervisor`:
//!
//! - fresh-session fallback command (for example a configured session launch
//!   hook) only after a confirmed-unlocked authority became unrecoverable;
//! - fail-closed trusted-authentication handoff (exit code 3 + explicit
//!   receipt, no fallback launch) for locked/engaging/lost or unknown/uncertain
//!   sessions;
//! - bounded single rollback to a fresh Pikes authority if the fallback fails
//!   to start or fails its bounded health contract.
//!
//! Isolation: every child is spawned with `env_clear()` plus a small explicit
//! allowlist of fresh paths (`HOME`, `XDG_RUNTIME_DIR`, XDG base dirs,
//! `TMPDIR`, `PATH`, `LANG`/`LC_ALL`, fresh `WAYLAND_DISPLAY=wayland-0`) and a
//! private working directory. No parent environment entry (host `WAYLAND_*`,
//! session bus, Hyprland/session sockets, Pikes runtime/state variables), open
//! descriptor or authority connection is passed. Configured commands are
//! executed directly with bounded argument lists; no shell evaluation is
//! performed by the supervisor.
//!
//! Honest scope: this is a bounded lab/contract supervisor. It does not modify
//! login configuration, PAM, seats, DRM/GPU or host state, and it does not
//! execute a real Hyprland session in the bounded lab (see D56/evidence).

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::core::session_supervisor::{
    AuthReason, AuthoritativeLockState, AuthorityRole, CompletionReason, FailureKind,
    SessionSupervisor, SupervisorDecision, SupervisorPhase, AUTHORITY_PROBE_INTERVAL_MS,
    AUTHORITY_PROBE_TIMEOUT_MS, AUTHORITY_START_TIMEOUT_MS, FALLBACK_HEALTH_GRACE_MS,
    FALLBACK_START_TIMEOUT_MS,
};

/// Clean completion (healthy authority clean exit, fallback clean exit or
/// rollback clean exit).
pub const EXIT_OK: u8 = 0;
/// Fail-closed trusted-authentication handoff (locked/uncertain or both
/// fallback and rollback failed). No session or fallback is launched.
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
const MAX_GRACE_MS: u64 = 30_000;

fn usage() -> String {
    "usage: pikes session-supervisor --runtime-root DIR [--receipt PATH] \
     [--authority PATH] [--authority-arg ARG]... [--fallback PATH] [--fallback-arg ARG]... \
     [--fallback-ready-file NAME] [--rollback PATH] [--rollback-arg ARG]... \
     [--authority-start-timeout-ms N] [--probe-interval-ms N] [--probe-timeout-ms N] \
     [--fallback-start-timeout-ms N] [--fallback-health-grace-ms N]"
        .to_string()
}

struct Config {
    runtime_root: PathBuf,
    receipt_path: PathBuf,
    authority_program: PathBuf,
    authority_args: Vec<String>,
    fallback_program: Option<PathBuf>,
    fallback_args: Vec<String>,
    fallback_ready_file: Option<String>,
    rollback_program: PathBuf,
    rollback_args: Vec<String>,
    authority_start_timeout_ms: u64,
    probe_interval_ms: u64,
    probe_timeout_ms: u64,
    fallback_start_timeout_ms: u64,
    fallback_health_grace_ms: u64,
}

fn take_value(args: &[String], i: &mut usize, flag: &str) -> Result<String, String> {
    *i += 1;
    args.get(*i)
        .cloned()
        .ok_or_else(|| format!("missing value for {flag}"))
}

fn parse_ms(flag: &str, raw: &str, min: u64, max: u64, default: u64) -> Result<u64, String> {
    let value = raw.parse::<u64>().map_err(|_| format!("invalid {flag}"))?;
    if value < min || value > max {
        return Err(format!(
            "{flag} out of bounds [{min}, {max}] (default {default})"
        ));
    }
    Ok(value)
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
        let mut runtime_root: Option<PathBuf> = None;
        let mut receipt_path: Option<PathBuf> = None;
        let mut authority_program: Option<PathBuf> = None;
        let mut authority_args = Vec::new();
        let mut fallback_program: Option<PathBuf> = None;
        let mut fallback_args = Vec::new();
        let mut fallback_ready_file: Option<String> = None;
        let mut rollback_program: Option<PathBuf> = None;
        let mut rollback_args = Vec::new();
        let mut authority_start_timeout_ms = AUTHORITY_START_TIMEOUT_MS;
        let mut probe_interval_ms = AUTHORITY_PROBE_INTERVAL_MS;
        let mut probe_timeout_ms = AUTHORITY_PROBE_TIMEOUT_MS;
        let mut fallback_start_timeout_ms = FALLBACK_START_TIMEOUT_MS;
        let mut fallback_health_grace_ms = FALLBACK_HEALTH_GRACE_MS;
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--runtime-root" => {
                    runtime_root = Some(PathBuf::from(take_value(args, &mut i, "--runtime-root")?))
                }
                "--receipt" => {
                    receipt_path = Some(PathBuf::from(take_value(args, &mut i, "--receipt")?))
                }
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
                "--rollback" => {
                    rollback_program = Some(PathBuf::from(take_value(args, &mut i, "--rollback")?))
                }
                "--rollback-arg" => {
                    let raw = take_value(args, &mut i, "--rollback-arg")?;
                    push_bounded_arg(&mut rollback_args, raw, "--rollback-arg")?;
                }
                "--authority-start-timeout-ms" => {
                    authority_start_timeout_ms = parse_ms(
                        "--authority-start-timeout-ms",
                        &take_value(args, &mut i, "--authority-start-timeout-ms")?,
                        MIN_TIMEOUT_MS,
                        MAX_TIMEOUT_MS,
                        AUTHORITY_START_TIMEOUT_MS,
                    )?
                }
                "--probe-interval-ms" => {
                    probe_interval_ms = parse_ms(
                        "--probe-interval-ms",
                        &take_value(args, &mut i, "--probe-interval-ms")?,
                        MIN_PROBE_INTERVAL_MS,
                        MAX_PROBE_INTERVAL_MS,
                        AUTHORITY_PROBE_INTERVAL_MS,
                    )?
                }
                "--probe-timeout-ms" => {
                    probe_timeout_ms = parse_ms(
                        "--probe-timeout-ms",
                        &take_value(args, &mut i, "--probe-timeout-ms")?,
                        MIN_PROBE_TIMEOUT_MS,
                        MAX_PROBE_TIMEOUT_MS,
                        AUTHORITY_PROBE_TIMEOUT_MS,
                    )?
                }
                "--fallback-start-timeout-ms" => {
                    fallback_start_timeout_ms = parse_ms(
                        "--fallback-start-timeout-ms",
                        &take_value(args, &mut i, "--fallback-start-timeout-ms")?,
                        MIN_TIMEOUT_MS,
                        MAX_TIMEOUT_MS,
                        FALLBACK_START_TIMEOUT_MS,
                    )?
                }
                "--fallback-health-grace-ms" => {
                    fallback_health_grace_ms = parse_ms(
                        "--fallback-health-grace-ms",
                        &take_value(args, &mut i, "--fallback-health-grace-ms")?,
                        0,
                        MAX_GRACE_MS,
                        FALLBACK_HEALTH_GRACE_MS,
                    )?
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
            authority_args = vec![
                "session".to_string(),
                "--runtime-dir".to_string(),
                "{runtime-dir}".to_string(),
            ];
        }
        if let Some(program) = fallback_program.as_ref() {
            validate_program_path("--fallback", program)?;
        } else if !fallback_args.is_empty() {
            return Err("--fallback-arg requires --fallback".to_string());
        }
        let rollback_program = rollback_program.unwrap_or_else(|| current_exe.clone());
        validate_program_path("--rollback", &rollback_program)?;
        if rollback_args.is_empty() && rollback_program == current_exe {
            rollback_args = vec![
                "session".to_string(),
                "--runtime-dir".to_string(),
                "{runtime-dir}".to_string(),
            ];
        }
        Ok(Self {
            runtime_root,
            receipt_path,
            authority_program,
            authority_args,
            fallback_program,
            fallback_args,
            fallback_ready_file,
            rollback_program,
            rollback_args,
            authority_start_timeout_ms,
            probe_interval_ms,
            probe_timeout_ms,
            fallback_start_timeout_ms,
            fallback_health_grace_ms,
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

fn create_fresh_session(root: &Path, label: &str) -> Result<FreshSession, String> {
    let run_dir = root.join(label);
    let home_dir = root.join(format!("home-{label}"));
    let log_path = root.join(format!("{label}.log"));
    create_private_dir(&run_dir)?;
    create_private_dir(&home_dir)?;
    for sub in ["config", "cache", "data", "tmp"] {
        create_private_dir(&home_dir.join(sub))?;
    }
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&log_path)
        .map_err(|e| format!("create fresh log {}: {e}", log_path.display()))?;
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

fn spawn_session(program: &Path, args: &[String], session: &FreshSession) -> Result<Child, String> {
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&session.log_path)
        .map_err(|e| format!("open log: {e}"))?;
    let mut cmd = Command::new(program);
    cmd.env_clear();
    cmd.current_dir(&session.home_dir);
    cmd.env("PATH", "/usr/bin:/bin");
    cmd.env("HOME", &session.home_dir);
    cmd.env("XDG_RUNTIME_DIR", &session.run_dir);
    cmd.env("XDG_CONFIG_HOME", session.home_dir.join("config"));
    cmd.env("XDG_CACHE_HOME", session.home_dir.join("cache"));
    cmd.env("XDG_DATA_HOME", session.home_dir.join("data"));
    cmd.env("TMPDIR", session.home_dir.join("tmp"));
    cmd.env("LANG", "C");
    cmd.env("LC_ALL", "C");
    cmd.env("WAYLAND_DISPLAY", "wayland-0");
    for arg in args {
        cmd.arg(expand_arg(arg, session)?);
    }
    cmd.stdin(Stdio::null());
    cmd.stdout(Stdio::from(
        log.try_clone().map_err(|e| format!("clone log: {e}"))?,
    ));
    cmd.stderr(Stdio::from(log));
    cmd.spawn()
        .map_err(|e| format!("spawn {}: {e}", program.display()))
}

struct ProbeObservation {
    lock_state: AuthoritativeLockState,
}

fn probe_status(run_dir: &Path, timeout_ms: u64) -> Result<ProbeObservation, String> {
    let path = run_dir.join("ctl.sock");
    let mut stream = UnixStream::connect(&path).map_err(|e| format!("connect ctl: {e}"))?;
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
            Ok(n) => {
                if buf.len().saturating_add(n) > MAX_PROBE_BYTES {
                    return Err("status response exceeds bound".to_string());
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("read status: {e}")),
        }
    }
    let text = String::from_utf8_lossy(&buf);
    if !text.starts_with("ok\n") || !text.trim_end().ends_with("end") {
        return Err("malformed status response".to_string());
    }
    let mut lock_state: Option<AuthoritativeLockState> = None;
    for line in text.lines() {
        if let Some(value) = line.strip_prefix("lock_phase=") {
            lock_state = Some(AuthoritativeLockState::from_label(value));
        }
    }
    Ok(ProbeObservation {
        lock_state: lock_state.unwrap_or(AuthoritativeLockState::Unknown),
    })
}

enum ManagedKind {
    Authority,
    Fallback,
}

struct Managed {
    child: Child,
    kind: ManagedKind,
    session: FreshSession,
    started_at_ms: u64,
    next_probe_ms: u64,
    status_observed: bool,
    fallback_healthy: bool,
}

fn terminate_and_reap(child: &mut Child) {
    let _ = child.kill();
    let deadline = Instant::now() + Duration::from_millis(500);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(2)),
            _ => break,
        }
    }
}

fn stop_managed(managed: &mut Option<Managed>) {
    if let Some(mut m) = managed.take() {
        terminate_and_reap(&mut m.child);
    }
}

#[derive(Default)]
struct TrackedPaths {
    last_authority_dir: Option<PathBuf>,
    rollback_dir: Option<PathBuf>,
    fallback_dir: Option<PathBuf>,
}

fn elapsed_ms(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn receipt_text(
    sup: &SessionSupervisor,
    config: &Config,
    paths: &TrackedPaths,
    outcome: &str,
    exit_code: &str,
    now_ms: u64,
) -> String {
    let mut out = String::new();
    out.push_str("receipt_version=1\n");
    out.push_str(&format!("outcome={outcome}\n"));
    out.push_str(&format!("exit_code={exit_code}\n"));
    out.push_str(&format!("phase={}\n", sup.phase().label()));
    out.push_str(&format!(
        "authority_role={}\n",
        sup.authority_role().label()
    ));
    out.push_str(&format!(
        "authority_attempts={}\n",
        sup.authority_attempts()
    ));
    out.push_str(&format!("rollback_attempts={}\n", sup.rollback_attempts()));
    out.push_str(&format!(
        "fallback_configured={}\n",
        u8::from(sup.fallback_configured())
    ));
    out.push_str(&format!("fallback_attempts={}\n", sup.fallback_attempts()));
    out.push_str(&format!(
        "fallback_used={}\n",
        u8::from(sup.fallback_used())
    ));
    out.push_str(&format!(
        "fallback_healthy={}\n",
        u8::from(sup.fallback_healthy())
    ));
    out.push_str(&format!(
        "rollback_used={}\n",
        u8::from(sup.rollback_used())
    ));
    out.push_str(&format!(
        "last_lock_state={}\n",
        sup.last_lock_state().label()
    ));
    out.push_str(&format!(
        "failures_in_window={}\n",
        sup.failures_in_window(now_ms)
    ));
    out.push_str(&format!(
        "max_authority_failures={}\n",
        sup.max_authority_failures()
    ));
    out.push_str(&format!("failure_window_ms={}\n", sup.failure_window_ms()));
    out.push_str(&format!(
        "unlocked_freshness_ms={}\n",
        sup.unlocked_freshness_ms()
    ));
    out.push_str(&format!("probe_interval_ms={}\n", config.probe_interval_ms));
    out.push_str(&format!(
        "last_authority_runtime_dir={}\n",
        paths
            .last_authority_dir
            .as_deref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "-".to_string())
    ));
    out.push_str(&format!(
        "rollback_runtime_dir={}\n",
        paths
            .rollback_dir
            .as_deref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "-".to_string())
    ));
    out.push_str(&format!(
        "fallback_runtime_dir={}\n",
        paths
            .fallback_dir
            .as_deref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "-".to_string())
    ));
    out.push_str(&format!("transitions={}\n", sup.transitions()));
    out.push_str(&format!("receipt_entries={}\n", sup.receipt_len()));
    for (index, rec) in sup.receipt_entries().iter().enumerate() {
        out.push_str(&format!(
            "transition_{index}=kind={} attempt={} failures={} lock_state={} failure={} auth_reason={} completion={} now_ms={}\n",
            rec.kind.label(),
            rec.attempt,
            rec.failures_in_window,
            rec.lock_state.label(),
            rec.failure.map(FailureKind::label).unwrap_or("-"),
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
    let path = root.join("supervisor-errors.log");
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{message}");
    }
}

fn spawn_authority(
    config: &Config,
    paths: &mut TrackedPaths,
    role: AuthorityRole,
    attempt: u32,
    now_ms: u64,
) -> Result<Managed, String> {
    let label = match role {
        AuthorityRole::Primary => format!("authority-{attempt}"),
        AuthorityRole::Rollback => format!("rollback-{attempt}"),
    };
    let session = create_fresh_session(&config.runtime_root, &label)?;
    let (program, args) = match role {
        AuthorityRole::Primary => (&config.authority_program, &config.authority_args),
        AuthorityRole::Rollback => (&config.rollback_program, &config.rollback_args),
    };
    let child = spawn_session(program, args, &session)?;
    write_pid_file(&config.runtime_root, &label, child.id());
    match role {
        AuthorityRole::Primary => paths.last_authority_dir = Some(session.run_dir.clone()),
        AuthorityRole::Rollback => paths.rollback_dir = Some(session.run_dir.clone()),
    }
    Ok(Managed {
        child,
        kind: ManagedKind::Authority,
        session,
        started_at_ms: now_ms,
        next_probe_ms: now_ms,
        status_observed: false,
        fallback_healthy: false,
    })
}

fn spawn_fallback(
    config: &Config,
    paths: &mut TrackedPaths,
    attempt: u32,
    now_ms: u64,
) -> Result<Managed, String> {
    let program = config
        .fallback_program
        .as_ref()
        .ok_or_else(|| "fallback not configured".to_string())?;
    let label = format!("fallback-{attempt}");
    let session = create_fresh_session(&config.runtime_root, &label)?;
    let child = spawn_session(program, &config.fallback_args, &session)?;
    write_pid_file(&config.runtime_root, &label, child.id());
    paths.fallback_dir = Some(session.run_dir.clone());
    Ok(Managed {
        child,
        kind: ManagedKind::Fallback,
        session,
        started_at_ms: now_ms,
        next_probe_ms: now_ms,
        status_observed: false,
        fallback_healthy: false,
    })
}

fn poll_managed(
    managed: &mut Option<Managed>,
    config: &Config,
    sup: &mut SessionSupervisor,
    start: Instant,
) -> Option<SupervisorDecision> {
    let mut m = managed.take()?;
    let now = elapsed_ms(start);
    match m.child.try_wait() {
        Ok(Some(status)) => {
            let now = elapsed_ms(start);
            let clean = status.success();
            return Some(match m.kind {
                ManagedKind::Authority => {
                    if clean {
                        sup.on_authority_clean_exit(now)
                    } else {
                        sup.on_authority_failure(FailureKind::Exit, now)
                    }
                }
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
        Err(_) => {
            terminate_and_reap(&mut m.child);
            let now = elapsed_ms(start);
            return Some(match m.kind {
                ManagedKind::Authority => sup.on_authority_failure(FailureKind::Exit, now),
                ManagedKind::Fallback => sup.on_fallback_failure(now),
            });
        }
    }
    match m.kind {
        ManagedKind::Authority => {
            if !m.status_observed
                && now
                    >= m.started_at_ms
                        .saturating_add(config.authority_start_timeout_ms)
            {
                terminate_and_reap(&mut m.child);
                let now = elapsed_ms(start);
                return Some(sup.on_authority_failure(FailureKind::StartupTimeout, now));
            }
            if now >= m.next_probe_ms {
                m.next_probe_ms = now.saturating_add(config.probe_interval_ms);
                match probe_status(&m.session.run_dir, config.probe_timeout_ms) {
                    Ok(observation) => {
                        let now = elapsed_ms(start);
                        m.next_probe_ms = now.saturating_add(config.probe_interval_ms);
                        m.status_observed = true;
                        let decision = sup.on_authority_status(observation.lock_state, now);
                        if decision != SupervisorDecision::Continue {
                            terminate_and_reap(&mut m.child);
                            return Some(decision);
                        }
                    }
                    Err(_) if m.status_observed => {
                        terminate_and_reap(&mut m.child);
                        let now = elapsed_ms(start);
                        return Some(sup.on_authority_failure(FailureKind::ProbeFailed, now));
                    }
                    Err(_) => {
                        // Startup handshake not ready yet: retry bounded by the
                        // startup timeout; a timeout is a startup failure.
                    }
                }
            }
        }
        ManagedKind::Fallback => {
            if !m.fallback_healthy {
                let elapsed = now.saturating_sub(m.started_at_ms);
                let ready = match config.fallback_ready_file.as_deref() {
                    Some(name) => m.session.run_dir.join(name).is_file(),
                    None => elapsed >= config.fallback_health_grace_ms,
                };
                if ready {
                    let now = elapsed_ms(start);
                    let decision = sup.on_fallback_healthy(now);
                    m.fallback_healthy = true;
                    if decision != SupervisorDecision::Continue {
                        terminate_and_reap(&mut m.child);
                        return Some(decision);
                    }
                } else if elapsed >= config.fallback_start_timeout_ms {
                    terminate_and_reap(&mut m.child);
                    let now = elapsed_ms(start);
                    return Some(sup.on_fallback_timeout(now));
                }
            }
        }
    }
    *managed = Some(m);
    None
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
    let mut sup = SessionSupervisor::new(config.fallback_program.is_some());
    let mut paths = TrackedPaths::default();
    let mut managed: Option<Managed> = None;
    let mut last_written: Option<(SupervisorPhase, u64)> = None;
    let mut decision = sup.start(elapsed_ms(start));
    'outer: loop {
        match decision {
            SupervisorDecision::Continue => {}
            SupervisorDecision::StartAuthority { attempt, role } => {
                stop_managed(&mut managed);
                let now = elapsed_ms(start);
                match spawn_authority(&config, &mut paths, role, attempt, now) {
                    Ok(child) => {
                        managed = Some(child);
                        decision = SupervisorDecision::Continue;
                    }
                    Err(e) => {
                        record_io_error(
                            &config.runtime_root,
                            &format!("authority spawn failed: {e}"),
                        );
                        decision = sup.on_authority_failure(FailureKind::StartupFailed, now);
                        continue 'outer;
                    }
                }
            }
            SupervisorDecision::StartFallback { attempt } => {
                stop_managed(&mut managed);
                let now = elapsed_ms(start);
                match spawn_fallback(&config, &mut paths, attempt, now) {
                    Ok(child) => {
                        managed = Some(child);
                        decision = SupervisorDecision::Continue;
                    }
                    Err(e) => {
                        record_io_error(
                            &config.runtime_root,
                            &format!("fallback spawn failed: {e}"),
                        );
                        decision = sup.on_fallback_failure(now);
                        continue 'outer;
                    }
                }
            }
            SupervisorDecision::AuthRequired { .. } => {
                stop_managed(&mut managed);
                let now = elapsed_ms(start);
                write_receipt(
                    &sup,
                    &config,
                    &paths,
                    "auth_required",
                    &EXIT_AUTH_REQUIRED.to_string(),
                    now,
                )?;
                return Ok(EXIT_AUTH_REQUIRED);
            }
            SupervisorDecision::Complete { .. } => {
                stop_managed(&mut managed);
                let now = elapsed_ms(start);
                let outcome = sup
                    .last_completion()
                    .map(CompletionReason::label)
                    .unwrap_or("complete");
                write_receipt(&sup, &config, &paths, outcome, &EXIT_OK.to_string(), now)?;
                return Ok(EXIT_OK);
            }
        }
        let signature = (sup.phase(), sup.transitions());
        if last_written != Some(signature) {
            let now = elapsed_ms(start);
            write_receipt(&sup, &config, &paths, "running", "pending", now)?;
            last_written = Some(signature);
        }
        if let Some(next) = poll_managed(&mut managed, &config, &mut sup, start) {
            decision = next;
            continue 'outer;
        }
        thread::sleep(Duration::from_millis(config.tick_ms()));
    }
}

/// Small bounded status-of-receipt parser used by contracts/tests (the
/// supervisor itself writes the receipt; this helper is not used on any
/// authority path).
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
