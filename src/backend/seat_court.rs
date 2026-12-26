//! Guest-local seat/input court coordinator (`seat-court`, feature `seat-court`).
//!
//! Compiled only with the non-default `seat-court` feature and executed inside
//! the disposable QEMU TCG guest selected by a staged `mode=seat-court`
//! `court-config`. It runs the unmodified production authority with a
//! replaceable software worker, deterministic Wayland SHM client fixtures, the
//! guest-local seat broker (virtual uinput devices -> real kernel evdev) and
//! the lock fixture process. All evidence is guest-local synthetic input on
//! virtual devices; no host device, seatd/logind/libseat/VT switching, DRM
//! master mediation or physical GPU/input is used or claimed.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};

use crate::core::OUTPUT_HEIGHT;
use crate::core::OUTPUT_WIDTH;

const PREFIX: &str = "PIKES-SEAT-COURT";
pub const DEFAULT_SEED: u64 = 20261225;
pub const DEFAULT_COUNT: u32 = 2;
pub const DEFAULT_MAX_SECONDS: u64 = 200;
const MAX_COUNT: u32 = 8;
const MAX_MAX_SECONDS: u64 = 300;
const CLIENT_WIDTH: u32 = 160;
const CLIENT_HEIGHT: u32 = 120;
// XRGB8888 byte order (B, G, R, 0xff) for lock colors #123456 / #654321.
const LOCK_COLOR: [u8; 4] = [0x56, 0x34, 0x12, 0xFF];
const LOCK_COLOR2: [u8; 4] = [0x21, 0x43, 0x65, 0xFF];
const KEY_A: u16 = 30;
const KEY_B: u16 = 48;
const KEY_C: u16 = 49;
const KEY_LEFTSHIFT: u16 = 42;
const BTN_LEFT: u16 = 272;

#[derive(Clone, Copy, Debug)]
pub struct CourtConfig {
    pub seed: u64,
    pub count: u32,
    pub max_seconds: u64,
}

impl Default for CourtConfig {
    fn default() -> Self {
        Self {
            seed: DEFAULT_SEED,
            count: DEFAULT_COUNT,
            max_seconds: DEFAULT_MAX_SECONDS,
        }
    }
}

fn emit(key: &str, value: &str) {
    println!("{PREFIX}: {key}={}", sanitize(value, 700));
    let _ = io::stdout().flush();
}

fn sanitize(value: &str, max: usize) -> String {
    value
        .chars()
        .map(|c| if c.is_control() { '_' } else { c })
        .take(max)
        .collect()
}

fn check(cond: bool, msg: impl Into<String>) -> Result<(), String> {
    if cond {
        Ok(())
    } else {
        Err(msg.into())
    }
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
            other => return Err(format!("unknown court-config key: {other}")),
        }
    }
    if mode != "seat-court" {
        return Ok(None);
    }
    validate_cfg(cfg)?;
    Ok(Some(cfg))
}

fn validate_cfg(cfg: CourtConfig) -> Result<(), String> {
    if cfg.count == 0 || cfg.count > MAX_COUNT {
        return Err(format!(
            "seat court count out of bounds (1..={MAX_COUNT}): {}",
            cfg.count
        ));
    }
    if cfg.max_seconds == 0 || cfg.max_seconds > MAX_MAX_SECONDS {
        return Err(format!(
            "seat court max_seconds out of bounds (1..={MAX_MAX_SECONDS}): {}",
            cfg.max_seconds
        ));
    }
    Ok(())
}

pub fn run_staged_if_selected(path: &Path) -> Result<bool, String> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(format!("read {}: {e}", path.display())),
    };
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
            other => return Err(format!("unknown seat-court argument: {other}")),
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
// Small process/file/status helpers (guest coordinator; blocking is fine here)
// ---------------------------------------------------------------------------

struct ProcHandle {
    child: Child,
    pid: u32,
    name: &'static str,
    stdin: Option<ChildStdin>,
}

impl ProcHandle {
    fn spawn(mut cmd: Command, name: &'static str, piped_stdin: bool) -> Result<Self, String> {
        cmd.stdin(if piped_stdin {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
        let mut child = cmd.spawn().map_err(|e| format!("spawn {name}: {e}"))?;
        let pid = child.id();
        let stdin = if piped_stdin {
            Some(
                child
                    .stdin
                    .take()
                    .ok_or_else(|| format!("spawn {name}: missing piped stdin"))?,
            )
        } else {
            None
        };
        Ok(Self {
            child,
            pid,
            name,
            stdin,
        })
    }

    fn send_line(&mut self, line: &str) -> Result<(), String> {
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| format!("{} has no stdin", self.name))?;
        stdin
            .write_all(line.as_bytes())
            .and_then(|_| stdin.write_all(b"\n"))
            .and_then(|_| stdin.flush())
            .map_err(|e| format!("write {} stdin {line:?}: {e}", self.name))
    }

    fn wait_exit(&mut self, timeout: Duration, what: &str) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => return Ok(()),
                Ok(None) => {}
                Err(e) => return Err(format!("try_wait {} {what}: {e}", self.name)),
            }
            if Instant::now() >= deadline {
                return Err(format!("timeout waiting for {} exit ({what})", self.name));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for ProcHandle {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.try_wait();
    }
}

fn kill_pid(pid: u32) -> Result<(), String> {
    if pid == 0 {
        return Err("refusing to kill pid 0".to_string());
    }
    // SAFETY: kill(2) on a validated positive pid; ESRCH is handled below.
    let rc = unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    if rc != 0 {
        let e = io::Error::last_os_error();
        if e.raw_os_error() == Some(libc::ESRCH) {
            return Ok(());
        }
        return Err(format!("SIGKILL pid {pid}: {e}"));
    }
    Ok(())
}

fn proc_fd_count(pid: u32) -> usize {
    fs::read_dir(format!("/proc/{pid}/fd"))
        .map(|entries| entries.count())
        .unwrap_or(0)
}

fn proc_rss_kib(pid: u32) -> u64 {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            if let Some(value) = rest.split_whitespace().next() {
                if let Ok(kb) = value.parse::<u64>() {
                    return kb;
                }
            }
        }
    }
    0
}

fn wait_file(path: &Path, timeout: Duration, what: &str) -> Result<String, String> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Ok(text) = fs::read_to_string(path) {
            if !text.is_empty() {
                return Ok(text);
            }
        }
        if Instant::now() >= deadline {
            return Err(format!("timeout waiting for {} ({what})", path.display()));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn ctl_status(dir: &Path) -> Result<BTreeMap<String, String>, String> {
    crate::ctl::status(dir).map_err(|e| format!("ctl status {}: {e}", dir.display()))
}

fn wait_status<F: FnMut(&BTreeMap<String, String>) -> bool>(
    dir: &Path,
    mut pred: F,
    timeout: Duration,
    what: &str,
) -> Result<BTreeMap<String, String>, String> {
    let deadline = Instant::now() + timeout;
    let mut last: BTreeMap<String, String> = BTreeMap::new();
    loop {
        if let Ok(st) = ctl_status(dir) {
            if pred(&st) {
                return Ok(st);
            }
            last = st;
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "timeout waiting for {what}; last phase={:?} epoch={:?} lock={:?} source={:?} err={:?}",
                last.get("phase"),
                last.get("epoch"),
                last.get("lock_phase"),
                last.get("input_source_connected"),
                last.get("last_worker_error")
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn ctl_cmd(dir: &Path, command: &str) -> Result<String, String> {
    crate::ctl::ctl_request(dir, command).map_err(|e| format!("ctl {command}: {e}"))
}

fn status_u64(st: &BTreeMap<String, String>, key: &str) -> u64 {
    st.get(key).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0)
}

fn proof_text(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

fn proof_contains(path: &Path, needle: &str) -> bool {
    proof_text(path).contains(needle)
}

fn wait_proof_contains(
    path: &Path,
    needle: &str,
    timeout: Duration,
    what: &str,
) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    loop {
        if proof_contains(path, needle) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "timeout waiting for proof {:?} in {} ({what}); proof={}",
                needle,
                path.display(),
                sanitize(&proof_text(path), 400)
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn wait_proof_all(
    path: &Path,
    needles: &[&str],
    timeout: Duration,
    what: &str,
) -> Result<(), String> {
    for needle in needles {
        wait_proof_contains(path, needle, timeout, what)?;
    }
    Ok(())
}

fn count_substr(text: &str, needle: &str) -> usize {
    text.matches(needle).count()
}

fn proof_count(path: &Path, needle: &str) -> usize {
    proof_text(path).matches(needle).count()
}

fn wait_proof_bump(
    path: &Path,
    needle: &str,
    before: usize,
    timeout: Duration,
    what: &str,
) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    loop {
        if proof_count(path, needle) > before {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "timeout waiting for proof bump {:?} ({} -> {}) in {} ({what}); proof={}",
                needle,
                before,
                proof_count(path, needle),
                path.display(),
                sanitize(&proof_text(path), 400)
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn proof_lines_with<'a>(text: &'a str, prefix: &str) -> Vec<&'a str> {
    text.lines()
        .filter(|line| line.starts_with(prefix))
        .collect()
}

fn field_value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    for token in line.split_whitespace() {
        if let Some(value) = token.strip_prefix(key) {
            return Some(value);
        }
    }
    None
}

fn line_field(line: &str, key: &str) -> Option<String> {
    let prefix = format!("{key}=");
    field_value(line, &prefix).map(str::to_string)
}

fn check_serials_increasing(lines: &[&str], what: &str) -> Result<(), String> {
    let mut prev = 0u64;
    for line in lines {
        if let Some(serial) = line_field(line, "serial") {
            let value: u64 = serial
                .parse()
                .map_err(|_| format!("{what}: bad serial {serial:?} in {line}"))?;
            if value == 0 || value <= prev {
                return Err(format!(
                    "{what}: serial not strictly increasing: {value} after {prev} in {line}"
                ));
            }
            prev = value;
        }
    }
    Ok(())
}

fn parse_surface(proof: &str) -> Option<u32> {
    proof
        .lines()
        .find(|line| line.starts_with("ready "))
        .and_then(|line| line_field(line, "surface"))
        .and_then(|v| v.parse().ok())
}

fn background_pixel() -> [u8; 4] {
    crate::backend::software::BACKGROUND
}

fn expected_overlap(frame: u32) -> Vec<u8> {
    let mut out = vec![0u8; (OUTPUT_WIDTH * OUTPUT_HEIGHT * 4) as usize];
    for chunk in out.as_chunks_mut::<4>().0 {
        chunk.copy_from_slice(&background_pixel());
    }
    for y in 0..CLIENT_HEIGHT {
        for x in 0..CLIENT_WIDTH {
            let b = x.wrapping_add(frame.wrapping_mul(7)) as u8;
            let g = y.wrapping_add(frame.wrapping_mul(13)) as u8;
            let r = frame.wrapping_mul(29).wrapping_add(17) as u8;
            let i = ((y * OUTPUT_WIDTH + x) * 4) as usize;
            out[i..i + 4].copy_from_slice(&[b, g, r, 0xFF]);
        }
    }
    out
}

fn expected_solid(color: [u8; 4]) -> Vec<u8> {
    let mut out = vec![0u8; (OUTPUT_WIDTH * OUTPUT_HEIGHT * 4) as usize];
    for chunk in out.as_chunks_mut::<4>().0 {
        chunk[0] = color[0];
        chunk[1] = color[1];
        chunk[2] = color[2];
        chunk[3] = 0xFF;
    }
    out
}

fn read_output(dir: &Path) -> Result<Vec<u8>, String> {
    let path = dir.join("headless-0.frame");
    let file = File::open(&path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let max_pixels = (OUTPUT_WIDTH * OUTPUT_HEIGHT * 4) as usize;
    let frame = crate::output::read_frame(&file, max_pixels)
        .map_err(|e| format!("read_frame {}: {e}", path.display()))?
        .ok_or_else(|| format!("output {} not yet valid", path.display()))?;
    Ok(frame.1)
}

fn wait_output_exact(
    dir: &Path,
    expected: &[u8],
    timeout: Duration,
    what: &str,
) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    let mut last_diff = String::new();
    loop {
        if let Ok(pixels) = read_output(dir) {
            if pixels == expected {
                return Ok(());
            }
            if last_diff.is_empty() {
                let first = pixels
                    .iter()
                    .zip(expected.iter())
                    .enumerate()
                    .find(|(_, (a, b))| a != b)
                    .map(|(i, (a, b))| (i / 4, *a, *b));
                last_diff = format!(
                    "len={}/{} first_diff={:?}",
                    pixels.len(),
                    expected.len(),
                    first
                );
            }
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "timeout waiting for exact output ({what}); {last_diff}"
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn authority_status_running(st: &BTreeMap<String, String>) -> bool {
    st.get("phase").is_some_and(|v| v == "running")
        && st.get("epoch").is_some_and(|v| v == "1")
        && status_u64(st, "worker_pid") > 0
        && st.get("restoring").is_some_and(|v| v == "0")
}

struct Authority {
    proc: ProcHandle,
    runtime_dir: PathBuf,
    fd_start: usize,
    rss_start: u64,
    fd_max: usize,
    rss_max: u64,
}

impl Authority {
    fn spawn(
        exe: &Path,
        runtime_dir: &Path,
        wm: bool,
        trusted_locker: Option<&Path>,
    ) -> Result<Self, String> {
        fs::create_dir_all(runtime_dir).map_err(|e| format!("create runtime dir: {e}"))?;
        let _ = fs::remove_dir_all(runtime_dir);
        fs::create_dir_all(runtime_dir).map_err(|e| format!("create runtime dir: {e}"))?;
        let mut cmd = Command::new(exe);
        cmd.arg("session")
            .arg("--runtime-dir")
            .arg(runtime_dir)
            .arg("--presenter")
            .arg("software")
            .arg("--worker-stall-ms")
            .arg("30000")
            .arg("--worker-retire-grace-ms")
            .arg("3000")
            .arg("--input-source")
            .arg("--trusted-input-source")
            .arg(exe);
        if wm {
            cmd.arg("--wm");
        }
        if let Some(locker) = trusted_locker {
            cmd.arg("--trusted-locker").arg(locker);
        }
        let proc = ProcHandle::spawn(cmd, "authority", false)?;
        wait_file(
            &runtime_dir.join("ready"),
            Duration::from_secs(20),
            "authority ready marker",
        )?;
        let st = wait_status(
            runtime_dir,
            authority_status_running,
            Duration::from_secs(30),
            "authority running with software worker",
        )?;
        if st.get("input_source_enabled").map(String::as_str) != Some("1") {
            return Err(format!("input-source not enabled in status: {st:?}"));
        }
        let pid = proc.pid;
        Ok(Self {
            proc,
            runtime_dir: runtime_dir.to_path_buf(),
            fd_start: proc_fd_count(pid),
            rss_start: proc_rss_kib(pid),
            fd_max: proc_fd_count(pid),
            rss_max: proc_rss_kib(pid),
        })
    }

    fn status(&self) -> Result<BTreeMap<String, String>, String> {
        ctl_status(&self.runtime_dir)
    }

    fn sample(&mut self) {
        let pid = self.proc.pid;
        let fd = proc_fd_count(pid);
        let rss = proc_rss_kib(pid);
        self.fd_max = self.fd_max.max(fd);
        self.rss_max = self.rss_max.max(rss);
    }

    fn worker_pid(&self) -> Result<u32, String> {
        let st = self.status()?;
        status_u64(&st, "worker_pid")
            .try_into()
            .map_err(|_| "worker pid out of range".to_string())
    }

    fn wait_worker_recovered(
        &mut self,
        old_pid: u32,
        what: &str,
    ) -> Result<BTreeMap<String, String>, String> {
        let st = wait_status(
            &self.runtime_dir,
            |s| {
                let pid = status_u64(s, "worker_pid");
                pid != 0
                    && pid != u64::from(old_pid)
                    && s.get("phase").is_some_and(|v| v == "running")
                    && s.get("restoring").is_some_and(|v| v == "0")
            },
            Duration::from_secs(30),
            what,
        )?;
        self.sample();
        Ok(st)
    }

    fn quit(&mut self) {
        let _ = ctl_cmd(&self.runtime_dir, "quit");
        if self
            .proc
            .wait_exit(Duration::from_secs(3), "authority quit")
            .is_err()
        {
            self.proc.kill();
        }
    }
}

struct ClientProc {
    proc: ProcHandle,
    proof: PathBuf,
    surface: u32,
}

fn spawn_client(exe: &Path, socket: &Path, proof: &Path) -> Result<ClientProc, String> {
    let _ = fs::remove_file(proof);
    let mut cmd = Command::new(exe);
    cmd.arg("seat-client")
        .arg("--socket")
        .arg(socket)
        .arg("--proof")
        .arg(proof);
    let proc = ProcHandle::spawn(cmd, "client", true)?;
    wait_proof_contains(proof, "ready pid=", Duration::from_secs(15), "client ready")?;
    let text = proof_text(proof);
    let surface = parse_surface(&text).ok_or_else(|| "client proof missing surface".to_string())?;
    Ok(ClientProc {
        proc,
        proof: proof.to_path_buf(),
        surface,
    })
}

fn commit_client(client: &mut ClientProc, frame: u32) -> Result<(), String> {
    client.proc.send_line(&format!("COMMIT {frame}"))?;
    wait_proof_contains(
        &client.proof,
        &format!("commit frame={frame} "),
        Duration::from_secs(45),
        "client commit frame",
    )?;
    Ok(())
}

fn quit_client(client: &mut ClientProc) {
    let _ = client.proc.send_line("QUIT");
    if client
        .proc
        .wait_exit(Duration::from_secs(2), "client quit")
        .is_err()
    {
        client.proc.kill();
    }
}

struct BrokerProc {
    proc: ProcHandle,
    stats: PathBuf,
}

fn spawn_broker(exe: &Path, runtime_dir: &Path, name: &str) -> Result<BrokerProc, String> {
    let ready = runtime_dir.join(format!("{name}.ready"));
    let stats = runtime_dir.join(format!("{name}.stats"));
    let _ = fs::remove_file(&ready);
    let _ = fs::remove_file(&stats);
    let mut cmd = Command::new(exe);
    cmd.arg("seat-broker")
        .arg("--input-socket")
        .arg(runtime_dir.join("input.sock"))
        .arg("--name")
        .arg(name)
        .arg("--width")
        .arg(OUTPUT_WIDTH.to_string())
        .arg("--height")
        .arg(OUTPUT_HEIGHT.to_string())
        .arg("--ready")
        .arg(&ready)
        .arg("--stats")
        .arg(&stats);
    let proc = ProcHandle::spawn(cmd, "broker", true)?;
    let ready_text = wait_file(&ready, Duration::from_secs(15), "broker ready")?;
    if !ready_text.contains("ok pid=") || !ready_text.contains("uinput=yes") {
        return Err(format!(
            "unexpected broker ready: {}",
            sanitize(&ready_text, 200)
        ));
    }
    Ok(BrokerProc { proc, stats })
}

fn broker_stats_text(broker: &BrokerProc) -> String {
    fs::read_to_string(&broker.stats)
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn sync_broker_stats(broker: &mut BrokerProc, timeout: Duration) -> Result<(), String> {
    broker.proc.send_line("stats")?;
    let deadline = Instant::now() + timeout;
    loop {
        if !broker_stats_text(broker).is_empty() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err("timeout waiting for broker stats file".to_string());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn check_resource_bounds(auth: &Authority, what: &str) -> Result<(), String> {
    let fd_growth = auth.fd_max.saturating_sub(auth.fd_start);
    let rss_growth = auth.rss_max.saturating_sub(auth.rss_start);
    check(
        fd_growth <= 48,
        format!("{what}: authority fd growth {fd_growth} exceeds bound"),
    )?;
    check(
        rss_growth <= 131_072,
        format!("{what}: authority RSS growth {rss_growth} KiB exceeds bound"),
    )?;
    Ok(())
}

fn wait_proof_and_stats(
    proof: &Path,
    needle: &str,
    stats: &Path,
    timeout: Duration,
    what: &str,
) -> Result<(), String> {
    wait_proof_contains(proof, needle, timeout, what)?;
    // The stats file is refreshed after each forwarded batch; wait briefly for
    // it to reflect kernel evdev activity without making it a hard ordering gate.
    let deadline = Instant::now() + timeout;
    loop {
        let text = fs::read_to_string(stats).unwrap_or_default();
        if let Some(value) = field_value(text.trim(), "forwarded=") {
            if value.parse::<u64>().unwrap_or(0) > 0 {
                return Ok(());
            }
        }
        if Instant::now() >= deadline {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn spawn_lock_client(
    exe: &Path,
    runtime_dir: &Path,
    tag: &str,
    color: &str,
) -> Result<(ProcHandle, PathBuf, PathBuf, PathBuf), String> {
    let status = runtime_dir.join(format!("{tag}-status.txt"));
    let proof = runtime_dir.join(format!("{tag}-proof.txt"));
    let unlock = runtime_dir.join(format!("{tag}-unlock.txt"));
    let _ = fs::remove_file(&status);
    let _ = fs::remove_file(&proof);
    let _ = fs::remove_file(&unlock);
    let mut cmd = Command::new(exe);
    cmd.arg("lock-client")
        .arg("--socket")
        .arg(runtime_dir.join("wayland-0-lock"))
        .arg("--color")
        .arg(color)
        .arg("--width")
        .arg(OUTPUT_WIDTH.to_string())
        .arg("--height")
        .arg(OUTPUT_HEIGHT.to_string())
        .arg("--status")
        .arg(&status)
        .arg("--input-proof")
        .arg(&proof)
        .arg("--unlock-file")
        .arg(&unlock);
    let proc = ProcHandle::spawn(cmd, "lock-client", false)?;
    Ok((proc, status, proof, unlock))
}

fn wait_lock_phase(
    dir: &Path,
    phase: &str,
    timeout: Duration,
    what: &str,
) -> Result<BTreeMap<String, String>, String> {
    wait_status(
        dir,
        |s| s.get("lock_phase").is_some_and(|v| v == phase),
        timeout,
        what,
    )
}

fn wait_client_ready_connected(dir: &Path) -> Result<BTreeMap<String, String>, String> {
    wait_status(
        dir,
        |s| s.get("input_source_connected").is_some_and(|v| v == "1"),
        Duration::from_secs(15),
        "input source connected",
    )
}

fn verify_proof_serials(proof: &Path, what: &str) -> Result<(), String> {
    let text = proof_text(proof);
    let keys = proof_lines_with(&text, "key serial=");
    check_serials_increasing(&keys, &format!("{what} key"))?;
    let modifiers = proof_lines_with(&text, "modifiers serial=");
    check_serials_increasing(&modifiers, &format!("{what} modifiers"))?;
    let enters = proof_lines_with(&text, "pointer-enter serial=");
    check_serials_increasing(&enters, &format!("{what} pointer-enter"))?;
    let buttons = proof_lines_with(&text, "pointer-button serial=");
    check_serials_increasing(&buttons, &format!("{what} pointer-button"))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Court phases
// ---------------------------------------------------------------------------

fn phase_overlap_input_and_recovery(
    exe: &Path,
    base: &Path,
    cfg: CourtConfig,
) -> Result<(), String> {
    let dir = base.join("p1");
    let mut auth = Authority::spawn(exe, &dir, false, Some(exe))?;
    emit(
        "phase1_start",
        &format!("unmanaged_overlap runtime={}", dir.display()),
    );
    let socket = dir.join("wayland-0");
    let mut client_a = spawn_client(exe, &socket, &dir.join("proof-a.txt"))?;
    commit_client(&mut client_a, 1)?;
    let mut client_b = spawn_client(exe, &socket, &dir.join("proof-b.txt"))?;
    commit_client(&mut client_b, 2)?;
    wait_output_exact(
        &dir,
        &expected_overlap(2),
        Duration::from_secs(15),
        "overlapping scene topmost B frame 2",
    )?;
    let st = auth.status()?;
    check(
        st.get("keyboard_focus")
            .is_some_and(|v| v.starts_with("2:")),
        format!(
            "keyboard focus should be topmost B (connection 2): {:?}",
            st.get("keyboard_focus")
        ),
    )?;

    let mut broker = spawn_broker(exe, &dir, "guest-seat0")?;
    let st = wait_client_ready_connected(&dir)?;
    check(
        st.get("input_source_caps").map(String::as_str) == Some("keyboard,pointer"),
        "caps announcement",
    )?;
    check(
        st.get("input_source_name").map(String::as_str) == Some("guest-seat0"),
        "source name",
    )?;

    // Keyboard: Shift press/modifiers, A press/release, Shift release.
    broker
        .proc
        .send_line(&format!("key {KEY_LEFTSHIFT} pressed"))?;
    wait_proof_contains(
        &client_b.proof,
        "depressed=1",
        Duration::from_secs(10),
        "shift modifiers",
    )?;
    broker.proc.send_line(&format!("key {KEY_A} pressed"))?;
    wait_proof_contains(
        &client_b.proof,
        "key=30 state=1",
        Duration::from_secs(10),
        "key A press",
    )?;
    broker.proc.send_line(&format!("key {KEY_A} released"))?;
    wait_proof_contains(
        &client_b.proof,
        "key=30 state=0",
        Duration::from_secs(10),
        "key A release",
    )?;
    broker
        .proc
        .send_line(&format!("key {KEY_LEFTSHIFT} released"))?;
    wait_proof_contains(
        &client_b.proof,
        "depressed=0",
        Duration::from_secs(10),
        "shift clear",
    )?;
    wait_proof_and_stats(
        &client_b.proof,
        "key=30 state=1",
        &broker.stats,
        Duration::from_secs(10),
        "broker stats forwarding",
    )?;
    let proof_a = proof_text(&client_a.proof);
    check(
        !proof_a.contains("key serial=") && !proof_a.contains("pointer-enter"),
        "ordinary A must not receive input while overlapping B is topmost",
    )?;

    // Pointer motion/buttons/axis hit topmost overlapping B, leave outside,
    // re-enter per stacking order.
    broker.proc.send_line("rel 40 40")?;
    wait_proof_contains(
        &client_b.proof,
        "pointer-enter serial=",
        Duration::from_secs(10),
        "pointer enter B",
    )?;
    wait_proof_contains(
        &client_b.proof,
        "x=40.0 y=40.0",
        Duration::from_secs(10),
        "pointer enter coords",
    )?;
    broker.proc.send_line("rel 25 20")?;
    wait_proof_contains(
        &client_b.proof,
        "pointer-motion time=",
        Duration::from_secs(10),
        "pointer motion B",
    )?;
    wait_proof_contains(
        &client_b.proof,
        "x=65.0 y=60.0",
        Duration::from_secs(10),
        "pointer motion coords",
    )?;
    broker.proc.send_line(&format!("btn {BTN_LEFT} pressed"))?;
    wait_proof_contains(
        &client_b.proof,
        "button=272 state=1",
        Duration::from_secs(10),
        "button press",
    )?;
    broker.proc.send_line(&format!("btn {BTN_LEFT} released"))?;
    wait_proof_contains(
        &client_b.proof,
        "button=272 state=0",
        Duration::from_secs(10),
        "button release",
    )?;
    broker.proc.send_line("wheel 1")?;
    wait_proof_contains(
        &client_b.proof,
        "axis=0 value=15.000",
        Duration::from_secs(10),
        "vertical axis",
    )?;
    broker.proc.send_line("hwheel -1")?;
    wait_proof_contains(
        &client_b.proof,
        "axis=1 value=-15.000",
        Duration::from_secs(10),
        "horizontal axis",
    )?;
    broker.proc.send_line("rel 200 200")?;
    wait_proof_contains(
        &client_b.proof,
        "pointer-leave serial=",
        Duration::from_secs(10),
        "pointer leave outside",
    )?;
    let before_reenter = proof_count(&client_b.proof, "pointer-enter serial=");
    broker.proc.send_line("rel -225 -199")?;
    wait_proof_bump(
        &client_b.proof,
        "pointer-enter serial=",
        before_reenter,
        Duration::from_secs(10),
        "pointer re-enters topmost B",
    )?;
    let proof_a = proof_text(&client_a.proof);
    check(
        !proof_a.contains("pointer-enter"),
        "ordinary A never gets pointer focus",
    )?;
    let st = auth.status()?;
    check(
        status_u64(&st, "input_source_rejected") == 0,
        "no source rejections",
    )?;
    check(
        status_u64(&st, "input_source_events") >= 14,
        "input source events counted",
    )?;
    verify_proof_serials(&client_b.proof, "phase1 client B")?;

    // Seeded worker recovery cycles while virtual input is active.
    let accepted_before = st.get("accepted_connections").cloned().unwrap_or_default();
    let active_before = st.get("active_connection_ids").cloned().unwrap_or_default();
    let mut before_pid = auth.worker_pid()?;
    for cycle in 0..cfg.count {
        let frame = 3 + cycle;
        let old_pid = before_pid;
        let before_press = proof_count(&client_b.proof, "key=48 state=1");
        broker.proc.send_line(&format!("key {KEY_B} pressed"))?;
        wait_proof_bump(
            &client_b.proof,
            "key=48 state=1",
            before_press,
            Duration::from_secs(10),
            "held key before kill",
        )?;
        let held = auth.status()?;
        check(
            status_u64(&held, "keys_down") >= 1,
            "held key physical state",
        )?;
        kill_pid(before_pid)?;
        let st = auth.wait_worker_recovered(before_pid, "worker recovered during active input")?;
        check(
            st.get("input_source_connected").map(String::as_str) == Some("1"),
            format!("broker connection must survive worker kill cycle {cycle}"),
        )?;
        check(
            st.get("accepted_connections").cloned().unwrap_or_default() == accepted_before,
            "client connections unchanged across worker kill",
        )?;
        check(
            st.get("active_connection_ids").cloned().unwrap_or_default() == active_before,
            "active connection ids unchanged across worker kill",
        )?;
        wait_output_exact(
            &dir,
            &expected_overlap(2 + cycle),
            Duration::from_secs(20),
            "restored frame after worker kill",
        )?;
        before_pid = status_u64(&st, "worker_pid") as u32;
        let before_release = proof_count(&client_b.proof, "key=48 state=0");
        broker.proc.send_line(&format!("key {KEY_B} released"))?;
        wait_proof_bump(
            &client_b.proof,
            "key=48 state=0",
            before_release,
            Duration::from_secs(10),
            "held release after recovery",
        )?;
        let before_c_press = proof_count(&client_b.proof, "key=49 state=1");
        let before_c_release = proof_count(&client_b.proof, "key=49 state=0");
        broker.proc.send_line(&format!("key {KEY_C} pressed"))?;
        broker.proc.send_line(&format!("key {KEY_C} released"))?;
        wait_proof_bump(
            &client_b.proof,
            "key=49 state=1",
            before_c_press,
            Duration::from_secs(10),
            "post-recovery key press",
        )?;
        wait_proof_bump(
            &client_b.proof,
            "key=49 state=0",
            before_c_release,
            Duration::from_secs(10),
            "post-recovery key release",
        )?;
        commit_client(&mut client_b, frame)?;
        wait_output_exact(
            &dir,
            &expected_overlap(frame),
            Duration::from_secs(20),
            "new frame committed after recovery",
        )?;
        emit(
            "phase1_cycle",
            &format!(
                "cycle={cycle} frame={frame} old_worker_pid={old_pid} restored=exact input_ok=yes"
            ),
        );
    }

    // Broker disconnect/restart with held input: state cleared, no phantom
    // held key, new source reconnects on the same client/authority connections.
    let before_broker_loss_press = proof_count(&client_b.proof, "key=30 state=1");
    broker.proc.send_line(&format!("key {KEY_A} pressed"))?;
    wait_proof_bump(
        &client_b.proof,
        "key=30 state=1",
        before_broker_loss_press,
        Duration::from_secs(10),
        "held key press before broker kill",
    )?;
    let before_broker_loss_release = proof_count(&client_b.proof, "key=30 state=0");
    let held = wait_status(
        &dir,
        |s| status_u64(s, "keys_down") >= 1,
        Duration::from_secs(10),
        "held key before broker kill",
    )?;
    check(status_u64(&held, "keys_down") >= 1, "held key recorded")?;
    let broker_pid = broker.proc.pid;
    kill_pid(broker_pid)?;
    let st = wait_status(
        &dir,
        |s| {
            s.get("input_source_connected").is_some_and(|v| v == "0")
                && status_u64(s, "keys_down") == 0
        },
        Duration::from_secs(10),
        "broker disconnect clears held state",
    )?;
    check(
        st.get("accepted_connections").cloned().unwrap_or_default() == accepted_before,
        "client connections unchanged across broker loss",
    )?;
    wait_proof_bump(
        &client_b.proof,
        "key=30 state=0",
        before_broker_loss_release,
        Duration::from_secs(10),
        "held key released on broker loss",
    )?;
    let stats = broker_stats_text(&broker);
    emit("phase1_broker_stats", &stats);
    drop(broker);
    let mut broker2 = spawn_broker(exe, &dir, "guest-seat0-restart")?;
    wait_client_ready_connected(&dir)?;
    let before_restart_press = proof_count(&client_b.proof, "key=30 state=1");
    let before_restart_release = proof_count(&client_b.proof, "key=30 state=0");
    broker2.proc.send_line(&format!("key {KEY_A} pressed"))?;
    broker2.proc.send_line(&format!("key {KEY_A} released"))?;
    wait_proof_bump(
        &client_b.proof,
        "key=30 state=1",
        before_restart_press,
        Duration::from_secs(10),
        "restarted broker key press",
    )?;
    wait_proof_bump(
        &client_b.proof,
        "key=30 state=0",
        before_restart_release,
        Duration::from_secs(10),
        "restarted broker key release",
    )?;
    let st = auth.status()?;
    check(
        st.get("input_source_connected").map(String::as_str) == Some("1"),
        "restarted broker connected",
    )?;
    check(
        status_u64(&st, "input_source_disconnects") >= 1,
        "broker disconnect counted",
    )?;
    emit(
        "phase1_broker_restart",
        &format!(
            "disconnects={} accepted={} broker_stats={}",
            status_u64(&st, "input_source_disconnects"),
            status_u64(&st, "input_source_accepted"),
            sanitize(&broker_stats_text(&broker2), 240)
        ),
    );
    sync_broker_stats(&mut broker2, Duration::from_secs(5))?;
    let stats2 = broker_stats_text(&broker2);
    let forwarded: u64 = field_value(&stats2, "forwarded=")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let evdev_events: u64 = field_value(&stats2, "evdev_events=")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    check(
        evdev_events > 0 && forwarded > 0,
        "restarted broker kernel evdev path proof",
    )?;
    emit(
        "phase1_summary",
        &format!(
            "clients=2 overlap_topmost=B keyboard=ok pointer=ok axis=ok worker_cycles={} broker_restart=ok evdev_events={evdev_events} forwarded={forwarded}",
            cfg.count
        ),
    );

    check_resource_bounds(&auth, "phase1")?;
    let broker_fds = proc_fd_count(broker2.proc.pid);
    let client_fds = proc_fd_count(client_b.proc.pid);
    check(
        broker_fds <= 64,
        format!("broker fd count {broker_fds} out of bound"),
    )?;
    check(
        client_fds <= 64,
        format!("client fd count {client_fds} out of bound"),
    )?;
    drop(broker2);
    quit_client(&mut client_a);
    quit_client(&mut client_b);
    let stats_final = auth.status().map(|st| {
        format!(
            "fd_start={} fd_max={} rss_start_kib={} rss_max_kib={} broker_fds={} client_fds={} input_events={} rejected={}",
            auth.fd_start,
            auth.fd_max,
            auth.rss_start,
            auth.rss_max,
            broker_fds,
            client_fds,
            status_u64(&st, "input_source_events"),
            status_u64(&st, "input_source_rejected")
        )
    })?;
    auth.quit();
    emit("phase1_resources", &stats_final);
    emit("phase1_done", "ok=1");
    Ok(())
}

fn phase_wm_tiled_pointer(exe: &Path, base: &Path, _cfg: CourtConfig) -> Result<(), String> {
    let dir = base.join("p2");
    let mut auth = Authority::spawn(exe, &dir, true, Some(exe))?;
    emit(
        "phase2_start",
        &format!("wm_tiling runtime={}", dir.display()),
    );
    let socket = dir.join("wayland-0");
    let mut client_a = spawn_client(exe, &socket, &dir.join("proof-a.txt"))?;
    commit_client(&mut client_a, 1)?;
    let mut client_b = spawn_client(exe, &socket, &dir.join("proof-b.txt"))?;
    commit_client(&mut client_b, 2)?;
    let st = auth.status()?;
    check(
        st.get("wm_enabled").map(String::as_str) == Some("1"),
        "wm enabled",
    )?;
    check(status_u64(&st, "wm_windows") == 2, "two tiled windows")?;
    let layout = st.get("wm_layout").cloned().unwrap_or_default();
    let mut tiles: BTreeMap<u32, (i32, i32)> = BTreeMap::new();
    for entry in layout.split(';') {
        let fields: Vec<&str> = entry.split(':').collect();
        if fields.len() >= 7 {
            let connection: u32 = fields[0].parse().unwrap_or(0);
            let x: i32 = fields[3].parse().unwrap_or(0);
            let y: i32 = fields[4].parse().unwrap_or(0);
            tiles.insert(connection, (x, y));
        }
    }
    let tile_a = tiles
        .get(&1)
        .copied()
        .ok_or_else(|| "missing tile geometry for client A (connection 1)".to_string())?;
    let tile_b = tiles
        .get(&2)
        .copied()
        .ok_or_else(|| "missing tile geometry for client B (connection 2)".to_string())?;
    check(tile_a != tile_b, "clients must occupy distinct tiles")?;
    emit(
        "phase2_tiles",
        &format!(
            "a_conn=1 a_surface={} a_xy={},{} b_conn=2 b_surface={} b_xy={},{}",
            client_a.surface, tile_a.0, tile_a.1, client_b.surface, tile_b.0, tile_b.1
        ),
    );

    let mut broker = spawn_broker(exe, &dir, "wm-seat")?;
    wait_client_ready_connected(&dir)?;
    let target_a = (tile_a.0 + 40, tile_a.1 + 40);
    let target_b = (tile_b.0 + 40, tile_b.1 + 40);
    broker
        .proc
        .send_line(&format!("rel {} {}", target_a.0, target_a.1))?;
    wait_proof_all(
        &client_a.proof,
        &[
            "pointer-enter serial=",
            &format!("surface={} x=40.0 y=40.0", client_a.surface),
        ],
        Duration::from_secs(10),
        "pointer hits tiled A",
    )
    .map_err(|e| {
        format!(
            "{e}; proof_a={}",
            sanitize(&proof_text(&client_a.proof), 300)
        )
    })?;
    broker.proc.send_line(&format!(
        "rel {} {}",
        target_b.0 - target_a.0,
        target_b.1 - target_a.1
    ))?;
    wait_proof_contains(
        &client_b.proof,
        "pointer-enter serial=",
        Duration::from_secs(10),
        "pointer enters tiled B",
    )?;
    wait_proof_contains(
        &client_b.proof,
        "x=40.0 y=40.0",
        Duration::from_secs(10),
        "tiled B local coords",
    )?;
    wait_proof_contains(
        &client_a.proof,
        "pointer-leave serial=",
        Duration::from_secs(10),
        "tiled A leaves",
    )?;
    broker.proc.send_line(&format!("btn {BTN_LEFT} pressed"))?;
    broker.proc.send_line(&format!("btn {BTN_LEFT} released"))?;
    wait_proof_contains(
        &client_b.proof,
        "button=272 state=1",
        Duration::from_secs(10),
        "tiled B button press",
    )?;
    wait_proof_contains(
        &client_b.proof,
        "button=272 state=0",
        Duration::from_secs(10),
        "tiled B button release",
    )?;
    check(
        !proof_text(&client_a.proof).contains("pointer-button"),
        "pointer button leaked to non-hit tiled A",
    )?;
    // Keyboard goes to the WM-focused visible window only.
    let st = auth.status()?;
    let focused = st.get("keyboard_focus").cloned().unwrap_or_default();
    check(
        focused.starts_with("1:") || focused.starts_with("2:"),
        format!("unexpected WM keyboard focus: {focused:?}"),
    )?;
    broker.proc.send_line(&format!("key {KEY_A} pressed"))?;
    broker.proc.send_line(&format!("key {KEY_A} released"))?;
    let (focused_proof, other_proof) = if focused.starts_with("1:") {
        (&client_a.proof, &client_b.proof)
    } else {
        (&client_b.proof, &client_a.proof)
    };
    wait_proof_contains(
        focused_proof,
        "key=30 state=1",
        Duration::from_secs(10),
        "wm focused key",
    )?;
    wait_proof_contains(
        focused_proof,
        "key=30 state=0",
        Duration::from_secs(10),
        "wm focused release",
    )?;
    let other = proof_text(other_proof);
    check(
        !other.contains("key serial="),
        "non-focused tiled client must not receive keys",
    )?;
    verify_proof_serials(&client_a.proof, "phase2 client A")?;
    verify_proof_serials(&client_b.proof, "phase2 client B")?;
    let stats = broker_stats_text(&broker);
    emit(
        "phase2_summary",
        &format!(
            "tiled=2 pointer_hit=per_tile keyboard_focus_only=yes serials_increasing=yes broker_stats={}",
            sanitize(&stats, 260)
        ),
    );
    check_resource_bounds(&auth, "phase2")?;
    let broker_fds = proc_fd_count(broker.proc.pid);
    check(
        broker_fds <= 64,
        format!("phase2 broker fd count {broker_fds} out of bound"),
    )?;
    drop(broker);
    quit_client(&mut client_a);
    quit_client(&mut client_b);
    let metrics = format!(
        "fd_start={} fd_max={} rss_start_kib={} rss_max_kib={} broker_fds={}",
        auth.fd_start, auth.fd_max, auth.rss_start, auth.rss_max, broker_fds
    );
    auth.quit();
    emit("phase2_resources", &metrics);
    emit("phase2_done", "ok=1");
    Ok(())
}

fn phase_lock_isolation_recovery_and_loss(
    exe: &Path,
    base: &Path,
    _cfg: CourtConfig,
) -> Result<(), String> {
    let dir = base.join("p3");
    let mut auth = Authority::spawn(exe, &dir, false, Some(exe))?;
    emit(
        "phase3_start",
        &format!("lock_isolation runtime={}", dir.display()),
    );
    let socket = dir.join("wayland-0");
    let mut ordinary = spawn_client(exe, &socket, &dir.join("proof-ordinary.txt"))?;
    commit_client(&mut ordinary, 5)?;
    wait_output_exact(
        &dir,
        &expected_overlap(5),
        Duration::from_secs(15),
        "ordinary frame 5",
    )?;
    let mut broker = spawn_broker(exe, &dir, "lock-seat")?;
    wait_client_ready_connected(&dir)?;
    broker.proc.send_line(&format!("key {KEY_A} pressed"))?;
    broker.proc.send_line(&format!("key {KEY_A} released"))?;
    wait_proof_contains(
        &ordinary.proof,
        "key=30 state=1",
        Duration::from_secs(10),
        "ordinary pre-lock key",
    )?;
    wait_proof_contains(
        &ordinary.proof,
        "key=30 state=0",
        Duration::from_secs(10),
        "ordinary pre-lock release",
    )?;

    let exe_canonical = fs::canonicalize(exe).unwrap_or_else(|_| exe.to_path_buf());
    emit(
        "phase3_trusted_locker",
        &format!(
            "exe={} canonical={}",
            exe.display(),
            exe_canonical.display()
        ),
    );
    let (mut lock, _lock_status, lock_proof, lock_unlock) =
        spawn_lock_client(exe, &dir, "lock1", "#123456")?;
    let st = wait_lock_phase(&dir, "locked", Duration::from_secs(20), "lock engaged")?;
    check(
        st.get("locked").map(String::as_str) == Some("1"),
        "locked status",
    )?;
    wait_output_exact(
        &dir,
        &expected_solid(LOCK_COLOR),
        Duration::from_secs(15),
        "lock content exact",
    )?;
    // Capture ordinary baseline after lock engagement (leave events only).
    let ordinary_baseline = proof_text(&ordinary.proof);
    let ordinary_bitmap = count_substr(&ordinary_baseline, "key serial=");
    let ordinary_pointer = count_substr(&ordinary_baseline, "pointer-enter serial=");
    let ordinary_buttons = count_substr(&ordinary_baseline, "pointer-button serial=");
    let ordinary_motions = count_substr(&ordinary_baseline, "pointer-motion time=");

    // Virtual input reaches ONLY the lock client.
    broker
        .proc
        .send_line(&format!("key {KEY_LEFTSHIFT} pressed"))?;
    broker.proc.send_line(&format!("key {KEY_A} pressed"))?;
    broker.proc.send_line(&format!("key {KEY_A} released"))?;
    broker
        .proc
        .send_line(&format!("key {KEY_LEFTSHIFT} released"))?;
    broker.proc.send_line(&format!("key {KEY_B} pressed"))?;
    broker.proc.send_line(&format!("key {KEY_B} released"))?;
    broker.proc.send_line("rel 40 40")?;
    broker.proc.send_line(&format!("btn {BTN_LEFT} pressed"))?;
    broker.proc.send_line(&format!("btn {BTN_LEFT} released"))?;
    broker.proc.send_line("wheel 1")?;
    wait_proof_all(
        &lock_proof,
        &[
            "key 30 1",
            "key 30 0",
            "key 48 1",
            "key 48 0",
            "pointer-enter ",
            "button 272 1",
            "button 272 0",
            "axis 0 ",
            "modifiers 1 ",
        ],
        Duration::from_secs(15),
        "lock client receives virtual input",
    )?;
    let st = auth.status()?;
    let lock_keys = st.get("lock_surface_keys").cloned().unwrap_or_default();
    check(
        st.get("keyboard_focus").map(String::as_str) == Some(lock_keys.as_str()),
        format!(
            "keyboard focus must be lock surface: {:?} vs {lock_keys}",
            st.get("keyboard_focus")
        ),
    )?;
    let proof_ordinary = proof_text(&ordinary.proof);
    check(
        count_substr(&proof_ordinary, "key serial=") == ordinary_bitmap
            && count_substr(&proof_ordinary, "pointer-enter serial=") == ordinary_pointer
            && count_substr(&proof_ordinary, "pointer-button serial=") == ordinary_buttons
            && count_substr(&proof_ordinary, "pointer-motion time=") == ordinary_motions,
        "ordinary client must receive no input while locked",
    )?;
    let lock_events_before = status_u64(&st, "input_source_events");
    check(lock_events_before >= 10, "lock input source events counted")?;

    // Broker kill/restart while locked: held key released, lock stays locked,
    // output unchanged, new source delivers input again.
    broker.proc.send_line(&format!("key {KEY_C} pressed"))?;
    wait_proof_contains(
        &lock_proof,
        "key 49 1",
        Duration::from_secs(10),
        "lock held key",
    )?;
    let broker_pid = broker.proc.pid;
    kill_pid(broker_pid)?;
    let st = wait_status(
        &dir,
        |s| {
            s.get("input_source_connected").is_some_and(|v| v == "0")
                && status_u64(s, "keys_down") == 0
        },
        Duration::from_secs(10),
        "broker kill while locked clears held key",
    )?;
    check(
        st.get("lock_phase").map(String::as_str) == Some("locked"),
        "broker loss must not unlock",
    )?;
    check(
        st.get("locked").map(String::as_str) == Some("1"),
        "broker loss keeps locked",
    )?;
    wait_proof_contains(
        &lock_proof,
        "key 49 0",
        Duration::from_secs(10),
        "lock held key release on broker loss",
    )?;
    wait_output_exact(
        &dir,
        &expected_solid(LOCK_COLOR),
        Duration::from_secs(10),
        "lock output unchanged after broker loss",
    )?;
    let stats = broker_stats_text(&broker);
    drop(broker);
    let mut broker2 = spawn_broker(exe, &dir, "lock-seat-restart")?;
    wait_client_ready_connected(&dir)?;
    let before_restart_b = proof_count(&lock_proof, "key 48 1");
    let before_restart_b_release = proof_count(&lock_proof, "key 48 0");
    broker2.proc.send_line(&format!("key {KEY_B} pressed"))?;
    broker2.proc.send_line(&format!("key {KEY_B} released"))?;
    broker2.proc.send_line("rel 60 60")?;
    wait_proof_bump(
        &lock_proof,
        "key 48 1",
        before_restart_b,
        Duration::from_secs(10),
        "restarted broker lock key",
    )?;
    wait_proof_bump(
        &lock_proof,
        "key 48 0",
        before_restart_b_release,
        Duration::from_secs(10),
        "restarted broker lock key release",
    )?;
    wait_proof_contains(
        &lock_proof,
        "pointer-motion ",
        Duration::from_secs(10),
        "restarted broker lock pointer",
    )?;
    let st = auth.status()?;
    check(
        st.get("lock_phase").map(String::as_str) == Some("locked"),
        "restart keeps locked",
    )?;

    // Worker kill while locked with virtual input active: lock retained,
    // restored lock pixels exact, connections unchanged, input continues.
    let accepted_before = st.get("accepted_connections").cloned().unwrap_or_default();
    let active_before = st.get("active_connection_ids").cloned().unwrap_or_default();
    let old_pid = auth.worker_pid()?;
    kill_pid(old_pid)?;
    let st = auth.wait_worker_recovered(old_pid, "worker recovered while locked")?;
    check(
        st.get("lock_phase").map(String::as_str) == Some("locked"),
        "worker kill keeps locked",
    )?;
    check(
        st.get("input_source_connected").map(String::as_str) == Some("1"),
        "broker survives worker kill",
    )?;
    check(
        st.get("accepted_connections").cloned().unwrap_or_default() == accepted_before,
        "connections unchanged across locked worker kill",
    )?;
    check(
        st.get("active_connection_ids").cloned().unwrap_or_default() == active_before,
        "active ids unchanged across locked worker kill",
    )?;
    wait_output_exact(
        &dir,
        &expected_solid(LOCK_COLOR),
        Duration::from_secs(20),
        "lock pixels restored after worker kill",
    )?;
    let before_postkill_c = proof_count(&lock_proof, "key 49 1");
    let before_postkill_c_release = proof_count(&lock_proof, "key 49 0");
    broker2.proc.send_line(&format!("key {KEY_C} pressed"))?;
    broker2.proc.send_line(&format!("key {KEY_C} released"))?;
    wait_proof_bump(
        &lock_proof,
        "key 49 1",
        before_postkill_c,
        Duration::from_secs(10),
        "post-kill lock key press",
    )?;
    wait_proof_bump(
        &lock_proof,
        "key 49 0",
        before_postkill_c_release,
        Duration::from_secs(10),
        "post-kill lock key release",
    )?;
    let proof_ordinary = proof_text(&ordinary.proof);
    check(
        count_substr(&proof_ordinary, "key serial=") == ordinary_bitmap,
        "ordinary still isolated after locked worker recovery",
    )?;

    // Clean unlock restores ordinary content and input routing.
    fs::write(&lock_unlock, b"unlock\n").map_err(|e| format!("write unlock file: {e}"))?;
    lock.wait_exit(Duration::from_secs(10), "lock client unlock exit")?;
    wait_lock_phase(&dir, "unlocked", Duration::from_secs(10), "unlocked")?;
    wait_output_exact(
        &dir,
        &expected_overlap(5),
        Duration::from_secs(15),
        "ordinary restored after unlock",
    )?;
    let keys_before = count_substr(&proof_text(&ordinary.proof), "key serial=");
    broker2.proc.send_line(&format!("key {KEY_A} pressed"))?;
    broker2.proc.send_line(&format!("key {KEY_A} released"))?;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let text = proof_text(&ordinary.proof);
        if count_substr(&text, "key serial=") >= keys_before + 2 {
            break;
        }
        if Instant::now() >= deadline {
            return Err("ordinary client did not receive input after unlock".to_string());
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    // Re-lock, then SIGKILL the lock client: permanent fail-closed loss, no
    // ordinary content/unlock, retained lock pixels across worker kill, and
    // virtual input cannot address ordinary clients.
    let (mut lock2, _lock2_status, lock2_proof, _lock2_unlock) =
        spawn_lock_client(exe, &dir, "lock2", "#654321")?;
    let st = wait_lock_phase(
        &dir,
        "locked",
        Duration::from_secs(20),
        "second lock engaged",
    )?;
    check(
        st.get("locked").map(String::as_str) == Some("1"),
        "second lock locked",
    )?;
    wait_output_exact(
        &dir,
        &expected_solid(LOCK_COLOR2),
        Duration::from_secs(15),
        "second lock content exact",
    )?;
    let ordinary_before_loss = proof_text(&ordinary.proof);
    let ordinary_keys_before_loss = count_substr(&ordinary_before_loss, "key serial=");
    let ordinary_enter_before_loss = count_substr(&ordinary_before_loss, "pointer-enter serial=");
    broker2.proc.send_line(&format!("key {KEY_B} pressed"))?;
    broker2.proc.send_line(&format!("key {KEY_B} released"))?;
    wait_proof_contains(
        &lock2_proof,
        "key 48 1",
        Duration::from_secs(10),
        "lock2 input",
    )?;
    kill_pid(lock2.pid)?;
    let _ = lock2.wait_exit(Duration::from_secs(2), "lock2 killed");
    let st = wait_lock_phase(
        &dir,
        "lost",
        Duration::from_secs(15),
        "lock lost after SIGKILL",
    )?;
    check(
        st.get("locked").map(String::as_str) == Some("1"),
        "lost stays locked",
    )?;
    wait_output_exact(
        &dir,
        &expected_solid(LOCK_COLOR2),
        Duration::from_secs(15),
        "retained lock content on loss",
    )?;
    let events_before = status_u64(&st, "input_source_events");
    broker2.proc.send_line(&format!("key {KEY_A} pressed"))?;
    broker2.proc.send_line(&format!("key {KEY_A} released"))?;
    broker2.proc.send_line("rel 40 40")?;
    let st = wait_status(
        &dir,
        |s| status_u64(s, "input_source_events") >= events_before + 3,
        Duration::from_secs(10),
        "lost lock input events processed",
    )?;
    check(
        st.get("lock_phase").map(String::as_str) == Some("lost"),
        "stays lost",
    )?;
    check(
        st.get("keyboard_focus").map(String::as_str) == Some("-"),
        "lost has no keyboard focus",
    )?;
    let proof_ordinary = proof_text(&ordinary.proof);
    check(
        count_substr(&proof_ordinary, "key serial=") == ordinary_keys_before_loss
            && count_substr(&proof_ordinary, "pointer-enter serial=") == ordinary_enter_before_loss,
        "lost lock input must reach no ordinary client",
    )?;
    let lost_pid = auth.worker_pid()?;
    kill_pid(lost_pid)?;
    let st = auth.wait_worker_recovered(lost_pid, "worker recovered while lost")?;
    check(
        st.get("lock_phase").map(String::as_str) == Some("lost"),
        "lost survives worker kill",
    )?;
    check(
        st.get("locked").map(String::as_str) == Some("1"),
        "lost stays locked across worker kill",
    )?;
    wait_output_exact(
        &dir,
        &expected_solid(LOCK_COLOR2),
        Duration::from_secs(20),
        "lost retained lock content after worker kill",
    )?;
    broker2.proc.send_line(&format!("key {KEY_C} pressed"))?;
    broker2.proc.send_line(&format!("key {KEY_C} released"))?;
    let proof_ordinary = proof_text(&ordinary.proof);
    check(
        count_substr(&proof_ordinary, "key serial=") == ordinary_keys_before_loss,
        "ordinary remains isolated in lost lock",
    )?;
    verify_proof_serials(&lock_proof, "phase3 lock client")?;
    sync_broker_stats(&mut broker2, Duration::from_secs(5))?;
    let stats2 = broker_stats_text(&broker2);
    emit(
        "phase3_summary",
        &format!(
            "lock_only_input=yes ordinary_isolated=yes broker_restart=yes locked_worker_recovery=yes unlock_restore=yes lock_client_sigkill_lost=yes lost_worker_recovery=yes broker1_stats={} broker2_stats={}",
            sanitize(&stats, 220),
            sanitize(&stats2, 220)
        ),
    );
    // Clean teardown of surviving children.
    check_resource_bounds(&auth, "phase3")?;
    let broker_fds = proc_fd_count(broker2.proc.pid);
    let client_fds = proc_fd_count(ordinary.proc.pid);
    check(
        broker_fds <= 64,
        format!("phase3 broker fd count {broker_fds} out of bound"),
    )?;
    check(
        client_fds <= 64,
        format!("phase3 client fd count {client_fds} out of bound"),
    )?;
    drop(broker2);
    quit_client(&mut ordinary);
    let metrics = format!(
        "fd_start={} fd_max={} rss_start_kib={} rss_max_kib={} broker_fds={} client_fds={}",
        auth.fd_start, auth.fd_max, auth.rss_start, auth.rss_max, broker_fds, client_fds
    );
    auth.quit();
    emit("phase3_resources", &metrics);
    emit("phase3_done", "ok=1");
    Ok(())
}

fn run_court(cfg: CourtConfig) -> Result<(), String> {
    let started = Instant::now();
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let base = std::path::PathBuf::from(format!("/tmp/pikes-seat-court-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).map_err(|e| format!("create court dir: {e}"))?;
    emit(
        "court_start",
        &format!(
            "pid={} seed={} count={} max_seconds={} mode=guest-seat-uinput-evdev virtual_device_only=yes no_host_input=yes",
            std::process::id(),
            cfg.seed,
            cfg.count,
            cfg.max_seconds
        ),
    );
    let result = (|| -> Result<(), String> {
        let expired = |what: &str| -> Result<(), String> {
            if started.elapsed() >= Duration::from_secs(cfg.max_seconds) {
                Err(format!("court max_seconds exceeded before {what}"))
            } else {
                Ok(())
            }
        };
        phase_overlap_input_and_recovery(&exe, &base, cfg)?;
        expired("phase2")?;
        phase_wm_tiled_pointer(&exe, &base, cfg)?;
        expired("phase3")?;
        phase_lock_isolation_recovery_and_loss(&exe, &base, cfg)?;
        expired("teardown")?;
        Ok(())
    })();
    let duration_ms = started.elapsed().as_millis();
    // Best-effort cleanup of any surviving fixture processes in the runtime dirs.
    let _ = fs::remove_dir_all(&base);
    match result {
        Ok(()) => {
            emit(
                "summary",
                &format!(
                    "seed={} count={} phases=3 overlap=ok wm_tiling=ok lock_isolation=ok recovery=ok broker_restart=ok teardown=ok duration_ms={duration_ms} scope=guest-local-virtual-uinput-evdev-noHostInput-noSeatdLogindLibseat-noVT-noPhysicalGpu",
                    cfg.seed, cfg.count
                ),
            );
            emit("result", "PASS");
            Ok(())
        }
        Err(e) => {
            emit(
                "summary",
                &format!(
                    "seed={} count={} duration_ms={duration_ms} failure={}",
                    cfg.seed,
                    cfg.count,
                    sanitize(&e, 300)
                ),
            );
            emit("result", "FAIL");
            Err(e)
        }
    }
}
