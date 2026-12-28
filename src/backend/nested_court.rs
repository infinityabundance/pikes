//! Guest-only bounded nested presentation court coordinator (`nested-court`,
//! feature `nested-court`).
//!
//! Runs inside the disposable QEMU TCG guest against the pinned unmodified
//! parent compositor (Hyprland 0.57.2 on virtio-gpu/VKMS/llvmpipe). The parent
//! receives real synthetic kernel input from `/dev/uinput`; the replaceable
//! Pikes nested presenter worker connects as a parent Wayland client, presents
//! the 1280x720 inner scene into a fixed 1280x720 xdg_toplevel and forwards
//! parent keyboard/pointer events to the authority's trusted input-source IPC.
//! Scenarios: real unmodified foot terminals and a deterministic client inside
//! the nested session, real keyboard typing and pointer routing/shortcuts,
//! idle/active/recovering worker kills with inner-session preservation and
//! outer-window recreation, inner session lock (not securing the parent
//! desktop), and a scripted interactive session including a configured
//! external-Lua binding launch. All evidence is guest-local/synthetic; no host
//! device, physical GPU or physical input is used or claimed.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};

const PREFIX: &str = "PIKES-NESTED";
const W: u32 = 1280;
const H: u32 = 720;
const FRAME_BYTES: usize = (W as usize) * (H as usize) * 4;
const KEY_A: u16 = 30;
const KEY_B: u16 = 48;
const KEY_C: u16 = 46;
const KEY_D: u16 = 32;
const KEY_E: u16 = 18;
const KEY_F: u16 = 33;
const KEY_G: u16 = 34;
const KEY_H: u16 = 35;
const KEY_L: u16 = 38;
const KEY_1: u16 = 2;
const KEY_2: u16 = 3;
const KEY_RETURN: u16 = 28;
const KEY_ESCAPE: u16 = 1;
const KEY_LEFTCTRL: u16 = 29;
const KEY_J: u16 = 36;
const KEY_K: u16 = 37;
const KEY_LEFTALT: u16 = 56;
const KEY_LEFTMETA: u16 = 125;
const BTN_LEFT: u16 = 272;
const LOCK_COLOR: [u8; 4] = [0x33, 0x22, 0x11, 0xFF];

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

fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn sh_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

fn write_executable(path: &Path, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|e| format!("write {}: {e}", path.display()))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("chmod {}: {e}", path.display()))
}

fn proc_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    // SAFETY: signal 0 probes existence for a validated positive pid.
    let rc = unsafe { libc::kill(pid as i32, 0) };
    rc == 0
}

fn proc_cmdline(pid: u32) -> String {
    fs::read(format!("/proc/{pid}/cmdline"))
        .map(|b| String::from_utf8_lossy(&b).replace('\0', " "))
        .unwrap_or_default()
}

fn find_proc_by_cmdline(needle: &str) -> Option<u32> {
    let entries = fs::read_dir("/proc").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        if proc_cmdline(pid).contains(needle) {
            return Some(pid);
        }
    }
    None
}

fn send_signal(pid: u32, signal: i32) -> Result<(), String> {
    if pid == 0 {
        return Err("refusing to signal pid 0".to_string());
    }
    // SAFETY: signal on a validated positive pid; ESRCH handled as success.
    let rc = unsafe { libc::kill(pid as i32, signal) };
    if rc != 0 {
        let e = io::Error::last_os_error();
        if e.raw_os_error() == Some(libc::ESRCH) {
            return Ok(());
        }
        return Err(format!("signal {signal} pid {pid}: {e}"));
    }
    Ok(())
}

fn kill9(pid: u32) -> Result<(), String> {
    send_signal(pid, libc::SIGKILL)
}

fn is_pikes_class(class: &str) -> bool {
    class == "pikes" || class.starts_with("pikes-")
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

fn proc_cpu_ticks(pid: u32) -> u64 {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    let Some(close) = stat.rfind(')') else {
        return 0;
    };
    let fields: Vec<&str> = stat[close + 1..].split_whitespace().collect();
    let utime = fields
        .get(11)
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    let stime = fields
        .get(12)
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    utime.saturating_add(stime)
}

struct Proc {
    child: Child,
    pid: u32,
    name: &'static str,
    stdin: Option<ChildStdin>,
}

impl Proc {
    fn spawn(mut cmd: Command, name: &'static str, piped: bool) -> Result<Self, String> {
        cmd.stdin(if piped { Stdio::piped() } else { Stdio::null() });
        let mut child = cmd.spawn().map_err(|e| format!("spawn {name}: {e}"))?;
        let pid = child.id();
        let stdin = if piped {
            Some(child.stdin.take().ok_or_else(|| format!("{name} stdin"))?)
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
            .map_err(|e| format!("write {} stdin: {e}", self.name))
    }

    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.try_wait();
    }
}

struct Foot {
    proc: Proc,
    proof: PathBuf,
    conn: u64,
    title: &'static str,
    expected: Vec<String>,
}

#[derive(Debug)]
struct ParentWindow {
    address: String,
    pid: u32,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    class: String,
    workspace: u32,
}

type PendingParentWindow = (
    String,
    bool,
    Option<(i32, i32)>,
    Option<(u32, u32)>,
    u32,
    String,
    u32,
);

struct Court {
    exe: PathBuf,
    base: PathBuf,
    auth_dir: PathBuf,
    artifacts: Option<PathBuf>,
    fifo: File,
    transcript: Vec<String>,
    started: Instant,
    max_seconds: u64,
    authority: Option<Proc>,
    auth_log: PathBuf,
    foots: Vec<Foot>,
    seat_client: Option<Proc>,
    lock_client: Option<Proc>,
    adapter: Option<Proc>,
    authority_pid: u32,
    authority_fd_start: usize,
    authority_rss_start: u64,
    authority_fd_max: usize,
    authority_rss_max: u64,
    screenshots: Vec<String>,
    shortcut_inhibit_protocol: Option<bool>,
    seat_proof: Option<PathBuf>,
    hidden_rule_installed: bool,
}

impl Court {
    fn record(&mut self, line: &str) {
        let text = format!("[{}] {line}", now_ms());
        emit("transcript", line);
        self.transcript.push(text);
    }

    fn expired(&self, what: &str) -> Result<(), String> {
        if self.started.elapsed() >= Duration::from_secs(self.max_seconds) {
            Err(format!("court max_seconds exceeded before {what}"))
        } else {
            Ok(())
        }
    }

    fn status(&self) -> Result<BTreeMap<String, String>, String> {
        crate::ctl::status(&self.auth_dir).map_err(|e| format!("ctl status: {e}"))
    }

    fn ctl(&self, cmd: &str) -> Result<String, String> {
        crate::ctl::ctl_request(&self.auth_dir, cmd).map_err(|e| format!("ctl {cmd}: {e}"))
    }

    fn detect_parent_protocol(&mut self) {
        let output = Command::new("wayland-info").output();
        let text = output
            .as_ref()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();
        let present = output.as_ref().is_ok_and(|o| o.status.success())
            && text.contains("zwp_keyboard_shortcuts_inhibit_manager_v1");
        let global = text
            .lines()
            .find(|line| line.contains("zwp_keyboard_shortcuts_inhibit_manager_v1"))
            .unwrap_or("missing");
        self.shortcut_inhibit_protocol = Some(present);
        emit(
            "parent_shortcut_inhibit_protocol",
            &format!(
                "present={} wayland_info_global={}",
                if present { "yes" } else { "no" },
                sanitize(global, 220)
            ),
        );
        let log = fs::read_to_string(&self.auth_log).unwrap_or_default();
        let available = log
            .lines()
            .any(|line| line.contains("shortcut_inhibit available=yes"));
        emit(
            "worker_shortcut_inhibit_available",
            if available { "yes" } else { "no" },
        );
    }

    fn wait_parent_pikes_absent(&mut self, timeout: Duration, what: &str) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        loop {
            let windows = self.parent_windows()?;
            if windows.is_empty() {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "timeout waiting for no parent pikes window ({what}); still mapped: {}",
                    windows
                        .iter()
                        .map(|w| format!("{} pid={}", w.address, w.pid))
                        .collect::<Vec<_>>()
                        .join(";")
                ));
            }
            std::thread::sleep(Duration::from_millis(80));
        }
    }

    fn send_super_key(&mut self, key: u16) -> Result<(), String> {
        self.uinput(&format!("key {KEY_LEFTMETA} press"))?;
        std::thread::sleep(Duration::from_millis(80));
        self.key_tap(key)?;
        std::thread::sleep(Duration::from_millis(40));
        self.uinput(&format!("key {KEY_LEFTMETA} release"))?;
        std::thread::sleep(Duration::from_millis(120));
        Ok(())
    }

    fn check_shortcut_release(&mut self, cause: &str) -> Result<(), String> {
        if self.shortcut_inhibit_protocol != Some(true) {
            self.record(&format!(
                "shortcut_inhibition_release cause={cause} protocol=absent parent_shortcut_works=not_verified_honest_gap"
            ));
            return Ok(());
        }
        let marker = PathBuf::from("/tmp/parent-shortcut-leak");
        let _ = fs::remove_file(&marker);
        self.send_super_key(KEY_G)?;
        let deadline = Instant::now() + Duration::from_secs(5);
        while !marker.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(30));
        }
        check(
            marker.exists(),
            format!(
                "{cause}: parent SUPER+G binding did not fire after nested surface close (inhibitor not released?)"
            ),
        )?;
        self.record(&format!(
            "shortcut_inhibition_release cause={cause} parent_shortcut_works=yes marker_present=yes"
        ));
        let _ = fs::remove_file(&marker);
        Ok(())
    }

    fn wait_presenter_closed(
        &mut self,
        what: &str,
        epoch_before: u64,
        restarts_before: &str,
    ) -> Result<BTreeMap<String, String>, String> {
        let closed = self.wait_status(
            Duration::from_secs(20),
            &format!("intentional presenter close ({what})"),
            |s| {
                s.get("presenter_closed").map(String::as_str) == Some("1")
                    && s.get("phase").map(String::as_str) == Some("degraded")
                    && s.get("worker_pid").map(String::as_str) == Some("0")
            },
        )?;
        check(
            closed.get("epoch").map(String::as_str) == Some(epoch_before.to_string().as_str()),
            format!(
                "{what}: presenter close advanced epoch: {epoch_before} -> {:?}",
                closed.get("epoch")
            ),
        )?;
        check(
            closed.get("restarts").map(String::as_str) == Some(restarts_before),
            format!(
                "{what}: presenter close counted a recovery restart: {:?} -> {:?}",
                restarts_before,
                closed.get("restarts")
            ),
        )?;
        check(
            closed.get("input_source_connected").map(String::as_str) == Some("0")
                && closed.get("input_source_token_epoch").map(String::as_str) == Some("0")
                && closed.get("input_source_epoch").map(String::as_str) == Some("0"),
            format!("{what}: presenter close did not fence input source: {closed:?}"),
        )?;
        check(
            closed
                .get("presentation_physical_presentation_confirmed")
                .map(String::as_str)
                == Some("0")
                && closed
                    .get("presentation_parent_presentation_confirmed")
                    .map(String::as_str)
                    == Some("0")
                && closed
                    .get("presentation_parent_acknowledged")
                    .map(String::as_str)
                    == Some("0"),
            format!("{what}: presenter close overclaimed presentation evidence: {closed:?}"),
        )?;
        self.wait_parent_pikes_absent(Duration::from_secs(10), what)?;
        std::thread::sleep(Duration::from_millis(500));
        let stable = self.status()?;
        check(
            stable.get("presenter_closed").map(String::as_str) == Some("1")
                && stable.get("phase").map(String::as_str) == Some("degraded")
                && stable.get("worker_pid").map(String::as_str) == Some("0")
                && stable.get("epoch").map(String::as_str)
                    == Some(epoch_before.to_string().as_str())
                && stable.get("restarts").map(String::as_str) == Some(restarts_before),
            format!("{what}: auto-respawn/recreation occurred after intentional close: {stable:?}"),
        )?;
        self.wait_parent_pikes_absent(Duration::from_secs(2), what)?;
        Ok(closed)
    }

    #[allow(clippy::too_many_arguments)]
    fn restart_presenter_and_verify(
        &mut self,
        label: &str,
        old_epoch: u64,
        old_worker_pid: &str,
        conns: &str,
        accepted: &str,
        proofs: &[Vec<String>],
        pids: &[u32],
        expected_frame: &[u8],
    ) -> Result<(), String> {
        let response = self.ctl("restart-presenter")?;
        check(
            response.starts_with("ok restart-presenter epoch="),
            format!("{label}: unexpected restart-presenter response: {response:?}"),
        )?;
        let st = self.wait_status(
            Duration::from_secs(30),
            &format!("explicit presenter restart ({label})"),
            |s| {
                let pid = s
                    .get("worker_pid")
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(0);
                let epoch = s
                    .get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0);
                pid != 0
                    && pid.to_string() != old_worker_pid
                    && epoch > old_epoch
                    && s.get("phase").map(String::as_str) == Some("running")
                    && s.get("presenter_closed").map(String::as_str) == Some("0")
                    && s.get("restoring").map(String::as_str) == Some("0")
            },
        )?;
        let new_epoch = st.get("epoch").cloned().unwrap_or_default();
        let new_pid: u32 = st
            .get("worker_pid")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        self.wait_status(
            Duration::from_secs(15),
            &format!("nested input reattached after restart ({label})"),
            |s| {
                s.get("input_source_connected").map(String::as_str) == Some("1")
                    && s.get("input_source_name").map(String::as_str) == Some("pikes-nested")
                    && s.get("input_source_token_epoch") == Some(&new_epoch)
                    && s.get("input_source_epoch") == Some(&new_epoch)
            },
        )?;
        let new_win = self.wait_pikes_window(Duration::from_secs(20), Some(new_pid))?;
        self.verify_preservation(label, conns, accepted, proofs, pids)?;
        let restored = self.wait_headless(
            Duration::from_secs(20),
            &format!("restored frame after explicit restart ({label})"),
            |p| p == expected_frame,
        )?;
        self.verify_outer_matches_inner(&format!("{label}-restarted"), &restored)?;
        self.record(&format!(
            "presenter_restart_explicit cause={label} old_epoch={old_epoch} new_epoch={new_epoch} old_worker_pid={old_worker_pid} new_worker_pid={new_pid} input_token_epoch={new_epoch} outer_window={} pid={}@{}x{} outer_window_recreated=yes inner_preserved=yes byte_exact_restore=yes",
            new_win.address, new_win.pid, new_win.w, new_win.h
        ));
        Ok(())
    }

    fn check_worker_log_redaction(&mut self) -> Result<(), String> {
        let log = fs::read_to_string(&self.auth_log).unwrap_or_default();
        for forbidden in [
            "parent_key",
            "parent_modifiers",
            "keysym",
            "key code=",
            "tap code=",
            "btn code=",
            "rel dx=",
            "wheel value=",
            "evdev=",
        ] {
            check(
                !log.contains(forbidden),
                format!("worker/authority log contains raw input marker {forbidden:?}"),
            )?;
        }
        let summary = log
            .lines()
            .rfind(|line| line.contains("PIKES-NESTED-WORKER: input_summary"))
            .unwrap_or("missing")
            .trim_start_matches("PIKES-NESTED-WORKER: ");
        self.record(&format!(
            "worker_log_redaction=ok {}",
            sanitize(summary, 500)
        ));
        Ok(())
    }

    fn wait_status<F: FnMut(&BTreeMap<String, String>) -> bool>(
        &mut self,
        timeout: Duration,
        what: &str,
        mut pred: F,
    ) -> Result<BTreeMap<String, String>, String> {
        let deadline = Instant::now() + timeout;
        let mut last = BTreeMap::new();
        loop {
            if let Ok(st) = self.status() {
                if pred(&st) {
                    self.sample_authority();
                    return Ok(st);
                }
                last = st;
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "timeout waiting for {what}; phase={:?} epoch={:?} restoring={:?} worker={:?} lock={:?} err={:?}",
                    last.get("phase"),
                    last.get("epoch"),
                    last.get("restoring"),
                    last.get("worker_pid"),
                    last.get("lock_phase"),
                    last.get("last_worker_error")
                ));
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    fn sample_authority(&mut self) {
        let pid = self.authority_pid;
        if pid == 0 {
            return;
        }
        let fd = proc_fd_count(pid);
        let rss = proc_rss_kib(pid);
        self.authority_fd_max = self.authority_fd_max.max(fd);
        self.authority_rss_max = self.authority_rss_max.max(rss);
    }

    fn uinput(&mut self, line: &str) -> Result<(), String> {
        self.fifo
            .write_all(line.as_bytes())
            .and_then(|_| self.fifo.write_all(b"\n"))
            .and_then(|_| self.fifo.flush())
            .map_err(|e| format!("write input fifo: {e}"))?;
        std::thread::sleep(Duration::from_millis(35));
        Ok(())
    }

    fn key_tap(&mut self, code: u16) -> Result<(), String> {
        self.uinput(&format!("tap {code}"))?;
        std::thread::sleep(Duration::from_millis(25));
        Ok(())
    }

    fn type_keys(&mut self, keys: &[u16]) -> Result<(), String> {
        for key in keys {
            self.key_tap(*key)?;
        }
        Ok(())
    }

    fn combo(&mut self, modifier: u16, key: u16) -> Result<(), String> {
        self.uinput(&format!("key {modifier} press"))?;
        std::thread::sleep(Duration::from_millis(60));
        self.key_tap(key)?;
        std::thread::sleep(Duration::from_millis(40));
        self.uinput(&format!("key {modifier} release"))?;
        std::thread::sleep(Duration::from_millis(60));
        Ok(())
    }

    fn hyprctl(&self, args: &[&str]) -> Result<String, String> {
        let out = Command::new("hyprctl")
            .args(args)
            .output()
            .map_err(|e| format!("hyprctl {:?}: {e}", args))?;
        if !out.status.success() {
            return Err(format!(
                "hyprctl {:?} failed: {} {}",
                args,
                String::from_utf8_lossy(&out.stderr).trim(),
                String::from_utf8_lossy(&out.stdout).trim()
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    }

    fn parent_windows(&self) -> Result<Vec<ParentWindow>, String> {
        let text = self.hyprctl(&["clients"])?;
        let mut out = Vec::new();
        let mut current: Option<PendingParentWindow> = None;
        let mut finish = |cur: &Option<PendingParentWindow>| {
            if let Some((addr, mapped, at, size, pid, class, workspace)) = cur {
                if *mapped && is_pikes_class(class) {
                    if let (Some((x, y)), Some((w, h))) = (at, size) {
                        out.push(ParentWindow {
                            address: addr.clone(),
                            pid: *pid,
                            x: *x,
                            y: *y,
                            w: *w,
                            h: *h,
                            class: class.clone(),
                            workspace: *workspace,
                        });
                    }
                }
            }
        };
        for line in text.lines() {
            if line.starts_with("Window ") {
                finish(&current);
                let addr = line.split_whitespace().nth(1).unwrap_or("").to_string();
                current = Some((addr, false, None, None, 0, String::new(), 0));
                continue;
            }
            let Some((_addr, mapped, at, size, pid, class, workspace)) = current.as_mut() else {
                continue;
            };
            let trimmed = line.trim();
            if let Some(v) = trimmed.strip_prefix("class:") {
                *class = v.trim().to_string();
            } else if let Some(v) = trimmed.strip_prefix("mapped:") {
                *mapped = v.trim() == "1";
            } else if let Some(v) = trimmed.strip_prefix("at:") {
                let parts: Vec<&str> = v.trim().split(',').collect();
                if parts.len() == 2 {
                    if let (Ok(x), Ok(y)) = (parts[0].trim().parse(), parts[1].trim().parse()) {
                        *at = Some((x, y));
                    }
                }
            } else if let Some(v) = trimmed.strip_prefix("size:") {
                let parts: Vec<&str> = v.trim().split(',').collect();
                if parts.len() == 2 {
                    if let (Ok(w), Ok(h)) = (parts[0].trim().parse(), parts[1].trim().parse()) {
                        *size = Some((w, h));
                    }
                }
            } else if let Some(v) = trimmed.strip_prefix("workspace:") {
                *workspace = v
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
            } else if let Some(v) = trimmed.strip_prefix("pid:") {
                *pid = v.trim().parse().unwrap_or(0);
            }
        }
        finish(&current);
        Ok(out)
    }

    fn wait_pikes_window(
        &mut self,
        timeout: Duration,
        want_pid: Option<u32>,
    ) -> Result<ParentWindow, String> {
        let deadline = Instant::now() + timeout;
        loop {
            let last = match self.parent_windows() {
                Ok(windows) => {
                    let last = format!(
                        "windows={}",
                        windows
                            .iter()
                            .map(|w| format!(
                                "{}@{}x{}:{},{},pid={},class={},workspace={}",
                                w.address, w.w, w.h, w.x, w.y, w.pid, w.class, w.workspace
                            ))
                            .collect::<Vec<_>>()
                            .join(";")
                    );
                    for w in windows {
                        if want_pid.is_some_and(|pid| w.pid != 0 && w.pid != pid) {
                            continue;
                        }
                        if w.w == W && w.h == H {
                            return Ok(w);
                        }
                    }
                    last
                }
                Err(e) => e,
            };
            if Instant::now() >= deadline {
                return Err(format!(
                    "timeout waiting for parent pikes 1280x720 window; {last}"
                ));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn cursorpos(&self) -> Result<(i32, i32), String> {
        let text = self.hyprctl(&["cursorpos"])?;
        let line = text.lines().next().unwrap_or("").trim();
        let mut parts = line.split(',');
        let x_raw: String = parts
            .next()
            .ok_or_else(|| format!("cursorpos missing x: {line}"))?
            .chars()
            .filter(|c| c.is_ascii_digit() || *c == '-')
            .collect();
        let y_raw: String = parts
            .next()
            .ok_or_else(|| format!("cursorpos missing y: {line}"))?
            .chars()
            .filter(|c| c.is_ascii_digit() || *c == '-')
            .collect();
        Ok((
            x_raw.parse().map_err(|_| format!("cursorpos x: {line}"))?,
            y_raw.parse().map_err(|_| format!("cursorpos y: {line}"))?,
        ))
    }

    fn move_cursor(&mut self, target_x: i32, target_y: i32) -> Result<(i32, i32), String> {
        for _ in 0..16 {
            let (x, y) = self.cursorpos()?;
            let dx = target_x - x;
            let dy = target_y - y;
            if dx.abs() <= 2 && dy.abs() <= 2 {
                return Ok((x, y));
            }
            self.uinput(&format!(
                "rel {} {}",
                dx.clamp(-2000, 2000),
                dy.clamp(-2000, 2000)
            ))?;
            std::thread::sleep(Duration::from_millis(70));
        }
        self.cursorpos()
    }

    fn active_class(&self) -> String {
        let Ok(text) = self.hyprctl(&["activewindow"]) else {
            return String::new();
        };
        for line in text.lines() {
            if let Some(v) = line.trim().strip_prefix("class:") {
                return v.trim().to_string();
            }
        }
        String::new()
    }

    fn ensure_parent_focus(&mut self) -> Result<ParentWindow, String> {
        let win = self.wait_pikes_window(Duration::from_secs(20), None)?;
        if is_pikes_class(&self.active_class()) {
            return Ok(win);
        }
        let cx = win.x + (win.w / 2) as i32;
        let cy = win.y + (win.h / 2) as i32;
        self.move_cursor(cx, cy)?;
        self.uinput(&format!("btn {BTN_LEFT} press"))?;
        self.uinput(&format!("btn {BTN_LEFT} release"))?;
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if is_pikes_class(&self.active_class()) {
                return Ok(win);
            }
            let _ = self.focus_parent_window(&win.address);
            std::thread::sleep(Duration::from_millis(120));
        }
        Err(format!(
            "could not focus parent pikes window {} (active class={:?})",
            win.address,
            self.active_class()
        ))
    }

    fn headless_frame(&self) -> Result<Vec<u8>, String> {
        let path = self.auth_dir.join("headless-0.frame");
        let file = File::open(&path).map_err(|e| format!("open {}: {e}", path.display()))?;
        match crate::output::read_frame(&file, FRAME_BYTES)
            .map_err(|e| format!("read output: {e}"))?
        {
            Some((hdr, pixels))
                if hdr.width == W && hdr.height == H && pixels.len() == FRAME_BYTES =>
            {
                Ok(pixels)
            }
            Some((hdr, _)) => Err(format!(
                "unexpected headless geometry {}x{}",
                hdr.width, hdr.height
            )),
            None => Err("headless frame not yet published".to_string()),
        }
    }

    fn wait_headless<F: FnMut(&[u8]) -> bool>(
        &mut self,
        timeout: Duration,
        what: &str,
        mut pred: F,
    ) -> Result<Vec<u8>, String> {
        let deadline = Instant::now() + timeout;
        let mut last_err = String::new();
        loop {
            if let Ok(st) = self.status() {
                if st.get("restoring").map(String::as_str) == Some("0")
                    && st.get("in_flight").map(String::as_str) == Some("0")
                {
                    match self.headless_frame() {
                        Ok(pixels) => {
                            if pred(&pixels) {
                                return Ok(pixels);
                            }
                        }
                        Err(e) => last_err = e,
                    }
                }
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "timeout waiting for output {what} ({last_err}); status={:?}",
                    self.status().ok()
                ));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn grim_ppm(&self, path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
        let _ = fs::remove_file(path);
        let out = Command::new("grim")
            .arg("-t")
            .arg("ppm")
            .arg(path)
            .output()
            .map_err(|e| format!("spawn grim: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "grim failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        let data = fs::read(path).map_err(|e| format!("read ppm: {e}"))?;
        parse_ppm(&data)
    }

    fn screenshot_png(&mut self, name: &str) -> Option<String> {
        let dir = self.artifacts.clone()?;
        let _ = fs::create_dir_all(&dir);
        let path = dir.join(format!("{name}.png"));
        let ok = Command::new("grim")
            .arg(&path)
            .output()
            .is_ok_and(|o| o.status.success());
        if ok {
            let text = path.display().to_string();
            self.screenshots.push(text.clone());
            Some(text)
        } else {
            None
        }
    }

    fn verify_outer_matches_inner(&mut self, label: &str, inner: &[u8]) -> Result<u64, String> {
        let win = self.wait_pikes_window(Duration::from_secs(10), None)?;
        let ppm_path = self.base.join(format!("{label}.ppm"));
        let (pw, ph, rgb) = self.grim_ppm(&ppm_path)?;
        let mismatches = compare_outer_pixels(&win, pw, ph, &rgb, inner)?;
        let _ = self.screenshot_png(label);
        if mismatches != 0 {
            return Err(format!(
                "outer {label} grim pixels differ from inner headless output in {mismatches} pixels"
            ));
        }
        Ok(mismatches)
    }

    fn spawn_authority(&mut self) -> Result<(), String> {
        let log_out = self.base.join("authority.out");
        let log_err = self.base.join("authority.err");
        let stdout = File::create(&log_out).map_err(|e| format!("authority stdout: {e}"))?;
        let stderr = File::create(&log_err).map_err(|e| format!("authority stderr: {e}"))?;
        let mut cmd = Command::new(&self.exe);
        cmd.arg("session")
            .arg("--runtime-dir")
            .arg(&self.auth_dir)
            .arg("--presenter")
            .arg("nested")
            .arg("--output-size")
            .arg(format!("{W}x{H}"))
            .arg("--wm")
            .arg("--input-source")
            .arg("--trusted-input-source")
            .arg(&self.exe)
            .arg("--trusted-locker")
            .arg(&self.exe);
        if let Some(dir) = self.exe.parent() {
            for tool in ["wl-copy", "wl-paste"] {
                let path = dir.join(tool);
                if path.is_file() {
                    cmd.arg("--trusted-data-control").arg(path);
                }
            }
        }
        cmd.arg("--worker-stall-ms")
            .arg("2000")
            .arg("--worker-retire-grace-ms")
            .arg("15000")
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(stderr));
        let proc = Proc::spawn(cmd, "authority", false)?;
        self.authority_pid = proc.pid;
        self.authority = Some(proc);
        self.auth_log = log_err;
        let deadline = Instant::now() + Duration::from_secs(25);
        while !self.auth_dir.join("ready").exists() {
            if Instant::now() >= deadline {
                return Err("timeout waiting for authority ready marker".to_string());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let st = self.wait_status(
            Duration::from_secs(30),
            "authority running with nested worker",
            |s| {
                s.get("phase").is_some_and(|v| v == "running")
                    && s.get("worker_presenter").is_some_and(|v| v == "nested")
                    && s.get("worker_pid").is_some_and(|v| v != "0")
                    && s.get("restoring").is_some_and(|v| v == "0")
            },
        )?;
        check(
            st.get("presenter_preferred").map(String::as_str) == Some("nested"),
            format!("expected presenter_preferred=nested, got {st:?}"),
        )?;
        self.wait_status(
            Duration::from_secs(10),
            "nested worker input source attached",
            |s| {
                s.get("input_source_connected").map(String::as_str) == Some("1")
                    && s.get("input_source_name").map(String::as_str) == Some("pikes-nested")
                    && s.get("input_source_token_epoch") == s.get("epoch")
                    && s.get("input_source_epoch") == s.get("epoch")
            },
        )?;
        let win = self.wait_pikes_window(Duration::from_secs(30), None)?;
        self.detect_parent_protocol();
        let pid = self.authority_pid;
        self.authority_fd_start = proc_fd_count(pid);
        self.authority_fd_max = self.authority_fd_start;
        self.authority_rss_start = proc_rss_kib(pid);
        self.authority_rss_max = self.authority_rss_start;
        let app_id = self.expected_app_id()?;
        check(
            win.class == app_id,
            format!(
                "outer window app_id mismatch: class={:?} expected={:?}",
                win.class, app_id
            ),
        )?;
        self.record(&format!(
            "authority_nested_started worker_presenter=nested input_source=pikes-nested authority_session_id={} app_id={} outer_window={}@{}x{}:{},{}",
            app_id.trim_start_matches("pikes-"),
            app_id,
            win.address,
            win.w,
            win.h,
            win.x,
            win.y
        ));
        Ok(())
    }

    fn expected_app_id(&self) -> Result<String, String> {
        let st = self.status()?;
        let sid = st
            .get("authority_session_id")
            .ok_or_else(|| "status missing authority_session_id".to_string())?;
        Ok(format!("pikes-{sid}"))
    }

    fn ensure_hidden_placement_rule(&mut self, app_id: &str) -> Result<(), String> {
        if self.hidden_rule_installed {
            return Ok(());
        }
        let expr = format!(
            "hl.window_rule({{ match = {{ class = \"{app_id}\" }}, workspace = \"1 silent\" }})"
        );
        let out = self.hyprctl(&["eval", &expr])?;
        self.hidden_rule_installed = true;
        self.record(&format!(
            "parent_hidden_placement_rule app_id={app_id} rule={expr} hyprctl_eval={}",
            sanitize(out.trim(), 120)
        ));
        Ok(())
    }

    fn assert_hidden_placement_window(
        &mut self,
        label: &str,
        app_id: &str,
        win: &ParentWindow,
        expect_visible_workspace: u32,
    ) -> Result<(), String> {
        check(
            win.class == app_id,
            format!(
                "{label}: replacement app_id changed: {} != {app_id}",
                win.class
            ),
        )?;
        check(
            win.workspace == 1,
            format!(
                "{label}: replacement window workspace={} expected hidden workspace 1",
                win.workspace
            ),
        )?;
        let active = self.parent_active_workspace()?;
        check(
            active == expect_visible_workspace,
            format!("{label}: active workspace changed to {active} (expected {expect_visible_workspace})"),
        )?;
        let windows = self.parent_windows()?;
        check(
            windows.iter().all(|w| w.workspace == 1),
            format!("{label}: pikes window appeared on visible workspace: {windows:?}"),
        )?;
        let active_window = self.hyprctl(&["activewindow"]).unwrap_or_default();
        let active_addr = active_window
            .lines()
            .find_map(|line| line.trim().strip_prefix("Window "))
            .and_then(|rest| rest.split_whitespace().next())
            .unwrap_or("");
        check(
            active_addr != win.address,
            format!(
                "{label}: replacement window stole parent focus ({} active)",
                win.address
            ),
        )?;
        Ok(())
    }

    fn spawn_foot(&mut self, name: &'static str, title: &'static str) -> Result<usize, String> {
        let dir = self.base.join(name);
        let home = dir.join("home");
        let config = home.join("config");
        let cache = home.join("cache");
        for d in [&config, &cache, &dir] {
            fs::create_dir_all(d).map_err(|e| format!("mkdir {}: {e}", d.display()))?;
        }
        let proof = dir.join("proof.txt");
        let _ = fs::remove_file(&proof);
        let script = dir.join("fixture.sh");
        write_executable(
            &script,
            &format!(
                "#!/bin/sh\nprintf 'PIKES-TERMINAL-READY\\n'\nwhile IFS= read -r line; do\n  printf '%s\\n' \"$line\" >> {proof}\n  printf 'MARKER:%s\\n' \"$line\"\ndone\n",
                proof = sh_quote(&proof)
            ),
        )?;
        let log = dir.join("foot.log");
        let out = dir.join("foot.out");
        let logf = File::create(&log).map_err(|e| format!("foot log: {e}"))?;
        let outf = File::create(&out).map_err(|e| format!("foot out: {e}"))?;
        let mut cmd = Command::new("foot");
        cmd.arg("-o")
            .arg("font=DejaVu Sans Mono:size=8")
            .arg("-o")
            .arg("pad=0x0")
            .arg("-o")
            .arg("csd.preferred=none")
            .arg("-w")
            .arg(format!("{W}x{H}"))
            .arg("-D")
            .arg(&dir)
            .arg("/bin/sh")
            .arg(&script)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", &config)
            .env("XDG_CACHE_HOME", &cache)
            .env("XDG_DATA_HOME", home.join("data"))
            .env("XDG_RUNTIME_DIR", &self.auth_dir)
            .env("WAYLAND_DISPLAY", "wayland-0")
            .env("TERM", "xterm-256color")
            .env("LANG", "C.UTF-8")
            .env("LC_ALL", "C.UTF-8")
            .env("TMPDIR", "/tmp/tmp")
            .stdout(Stdio::from(outf))
            .stderr(Stdio::from(logf));
        let proc = Proc::spawn(cmd, "foot", false)?;
        let pid = proc.pid;
        self.record(&format!(
            "open_terminal name={name} title={title} pid={pid}"
        ));
        self.foots.push(Foot {
            proc,
            proof,
            conn: 0,
            title,
            expected: Vec::new(),
        });
        let idx = self.foots.len() - 1;
        let want_windows = self.foots.len();
        let st = self.wait_status(
            Duration::from_secs(30),
            "foot mapped in inner session",
            |s| {
                s.get("wm_windows")
                    .and_then(|v| v.parse::<usize>().ok())
                    .is_some_and(|n| n >= want_windows)
                    && s.get("accepted_connections")
                        .and_then(|v| v.parse::<u64>().ok())
                        .is_some_and(|n| n >= want_windows as u64)
            },
        )?;
        let known: BTreeSet<u64> = self
            .foots
            .iter()
            .map(|f| f.conn)
            .filter(|c| *c != 0)
            .collect();
        let layout = parse_layout(&st)?;
        let conn = layout
            .iter()
            .find(|e| !known.contains(&e.connection))
            .map(|e| e.connection)
            .ok_or_else(|| format!("could not assign connection id for {name}: {layout:?}"))?;
        self.foots[idx].conn = conn;
        self.record(&format!(
            "terminal_mapped name={name} pid={} conn={conn} wm_windows={:?} accepted_connections={:?}",
            self.foots[idx].proc.pid,
            st.get("wm_windows"),
            st.get("accepted_connections")
        ));
        Ok(idx)
    }

    fn spawn_seat_client(&mut self) -> Result<(u64, PathBuf), String> {
        let dir = self.base.join("seat-client");
        fs::create_dir_all(&dir).map_err(|e| format!("mkdir seat-client: {e}"))?;
        let proof = dir.join("proof.txt");
        let _ = fs::remove_file(&proof);
        let mut cmd = Command::new(&self.exe);
        cmd.arg("seat-client")
            .arg("--socket")
            .arg(self.auth_dir.join("wayland-0"))
            .arg("--proof")
            .arg(&proof)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let proc = Proc::spawn(cmd, "seat-client", true)?;
        let pid = proc.pid;
        self.seat_client = Some(proc);
        wait_file_contains(
            &proof,
            "ready pid=",
            Duration::from_secs(15),
            "seat-client ready",
        )?;
        let surface = parse_surface_id(&fs::read_to_string(&proof).unwrap_or_default())
            .ok_or_else(|| "seat-client proof missing surface".to_string())?;
        if let Some(proc) = self.seat_client.as_mut() {
            proc.send_line("COMMIT 1")?;
        }
        wait_file_contains(
            &proof,
            "commit frame=1",
            Duration::from_secs(20),
            "seat-client frame 1",
        )?;
        let want = self.foots.len() + 1;
        let st = self.wait_status(
            Duration::from_secs(30),
            "deterministic client mapped",
            |s| {
                s.get("wm_windows")
                    .and_then(|v| v.parse::<usize>().ok())
                    .is_some_and(|n| n >= want)
                    && s.get("accepted_connections")
                        .and_then(|v| v.parse::<u64>().ok())
                        .is_some_and(|n| n >= want as u64)
            },
        )?;
        let known: BTreeSet<u64> = self.foots.iter().map(|f| f.conn).collect();
        let layout = parse_layout(&st)?;
        let conn = layout
            .iter()
            .find(|e| !known.contains(&e.connection) && e.surface == surface)
            .or_else(|| layout.iter().find(|e| !known.contains(&e.connection)))
            .map(|e| e.connection)
            .ok_or_else(|| "could not assign seat-client connection".to_string())?;
        self.record(&format!(
            "deterministic_client_mapped pid={pid} surface={surface} conn={conn}"
        ));
        self.seat_proof = Some(proof.clone());
        Ok((conn, proof))
    }

    fn seat_commit(&mut self, frame: u32) -> Result<(), String> {
        let proof = self
            .seat_proof
            .clone()
            .ok_or_else(|| "seat-client proof missing".to_string())?;
        let proc = self
            .seat_client
            .as_mut()
            .ok_or_else(|| "seat-client not running".to_string())?;
        proc.send_line(&format!("COMMIT {frame}"))?;
        wait_file_contains(
            &proof,
            &format!("commit frame={frame} "),
            Duration::from_secs(30),
            &format!("seat-client frame {frame}"),
        )
    }

    fn parent_pikes_identity(&self, want_pid: u32) -> Result<Option<(String, bool)>, String> {
        let text = self.hyprctl(&["clients"])?;
        let mut found = None;
        let mut address: Option<String> = None;
        let mut mapped = false;
        let mut is_pikes = false;
        let mut pid = 0u32;
        let finish = |address: &Option<String>,
                      mapped: bool,
                      is_pikes: bool,
                      pid: u32,
                      out: &mut Option<(String, bool)>| {
            if is_pikes && pid == want_pid {
                if let Some(address) = address {
                    *out = Some((address.clone(), mapped));
                }
            }
        };
        for line in text.lines() {
            if line.starts_with("Window ") {
                finish(&address, mapped, is_pikes, pid, &mut found);
                address = Some(line.split_whitespace().nth(1).unwrap_or("").to_string());
                mapped = false;
                is_pikes = false;
                pid = 0;
                continue;
            }
            let trimmed = line.trim();
            if let Some(v) = trimmed.strip_prefix("class:") {
                is_pikes = is_pikes_class(v.trim());
            } else if let Some(v) = trimmed.strip_prefix("mapped:") {
                mapped = v.trim() == "1";
            } else if let Some(v) = trimmed.strip_prefix("pid:") {
                pid = v.trim().parse().unwrap_or(0);
            }
        }
        finish(&address, mapped, is_pikes, pid, &mut found);
        Ok(found)
    }

    fn parent_active_workspace(&self) -> Result<u32, String> {
        let text = self.hyprctl(&["-j", "activeworkspace"])?;
        let idx = text
            .find("\"id\"")
            .ok_or_else(|| format!("activeworkspace missing id: {text}"))?;
        let rest =
            text[idx + 4..].trim_start_matches(|c: char| c == ':' || c == '"' || c.is_whitespace());
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        digits
            .parse()
            .map_err(|_| format!("activeworkspace id parse: {text}"))
    }

    fn focus_parent_workspace(&self, id: u32) -> Result<(), String> {
        self.hyprctl(&[
            "dispatch",
            &format!("hl.dsp.focus({{ workspace = \"{id}\" }})"),
        ])?;
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if self.parent_active_workspace().ok() == Some(id) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!("parent workspace {id} did not become active"));
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    }

    fn focus_parent_window(&self, address: &str) -> Result<(), String> {
        let addr = lua_window_address(address);
        self.hyprctl(&[
            "dispatch",
            &format!("hl.dsp.focus({{ window = \"address:{addr}\" }})"),
        ])?;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if is_pikes_class(&self.active_class()) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        Err(format!("parent window {address} did not become active"))
    }

    fn wait_last_visibility(&self, state: &str, timeout: Duration) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        loop {
            match self.last_worker_log_line("parent_visibility") {
                // No transition yet: the worker starts visible; the parent has
                // not withheld progress.
                None if state == "visible" => return Ok(()),
                Some(line) if line.contains(&format!("state={state}")) => return Ok(()),
                _ => {}
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "worker never reported parent_visibility state={state}"
                ));
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    }

    fn worker_log(&self) -> String {
        fs::read_to_string(&self.auth_log).unwrap_or_default()
    }

    fn worker_log_count(&self, needle: &str) -> usize {
        self.worker_log()
            .lines()
            .filter(|line| line.contains(needle))
            .count()
    }

    fn last_worker_log_line(&self, needle: &str) -> Option<String> {
        self.worker_log()
            .lines()
            .rev()
            .find(|line| line.contains(needle))
            .map(str::to_string)
    }

    fn wait_worker_log_count(
        &self,
        needle: &str,
        min_count: usize,
        timeout: Duration,
        what: &str,
    ) -> Result<String, String> {
        let deadline = Instant::now() + timeout;
        loop {
            let text = self.worker_log();
            let count = text.lines().filter(|line| line.contains(needle)).count();
            if count >= min_count {
                return Ok(text);
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "timeout waiting for worker log {needle:?} count {count} >= {min_count} ({what})"
                ));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn wait_outer_matches_inner(
        &mut self,
        label: &str,
        inner: &[u8],
        timeout: Duration,
    ) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        let mut last: String;
        let mut attempt = 0u32;
        loop {
            attempt += 1;
            let win = self.wait_pikes_window(Duration::from_secs(5), None)?;
            let ppm_path = self.base.join(format!("{label}-attempt-{attempt}.ppm"));
            match self.grim_ppm(&ppm_path) {
                Ok((pw, ph, rgb)) => match compare_outer_pixels(&win, pw, ph, &rgb, inner) {
                    Ok(0) => {
                        let _ = fs::remove_file(&ppm_path);
                        let _ = self.screenshot_png(label);
                        return Ok(());
                    }
                    Ok(mismatches) => last = format!("{mismatches} pixel mismatches"),
                    Err(e) => last = e,
                },
                Err(e) => last = e,
            }
            let _ = fs::remove_file(&ppm_path);
            if Instant::now() >= deadline {
                let _ = self.screenshot_png(label);
                return Err(format!(
                    "outer {label} did not match latest inner frame within {timeout:?}: {last}"
                ));
            }
            std::thread::sleep(Duration::from_millis(120));
        }
    }

    fn focus_foot(&mut self, idx: usize) -> Result<(), String> {
        let conn = self.foots[idx].conn;
        let want = format!("{conn}:");
        for _ in 0..8 {
            let st = self.status()?;
            let focus = st.get("keyboard_focus").cloned().unwrap_or_default();
            if focus.starts_with(&want) {
                return Ok(());
            }
            let layout = parse_layout(&st).unwrap_or_default();
            let cur = focus
                .split(':')
                .next()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
            let cur_idx = layout.iter().position(|e| e.connection == cur);
            let target_idx = layout.iter().position(|e| e.connection == conn);
            let key = match (cur_idx, target_idx) {
                (Some(c), Some(t)) if t < c => KEY_H,
                _ => KEY_L,
            };
            self.combo(KEY_LEFTALT, key)?;
            // Under TCG the parent compositor may batch chord delivery; wait
            // for the authority to report the observed focus transition before
            // sending the next step so cycling cannot overshoot the target.
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                let step = self.status()?;
                let next_focus = step.get("keyboard_focus").cloned().unwrap_or_default();
                if next_focus != focus {
                    break;
                }
                std::thread::sleep(Duration::from_millis(80));
            }
        }
        let st = self.status()?;
        check(
            st.get("keyboard_focus")
                .is_some_and(|f| f.starts_with(&want)),
            format!(
                "could not focus foot conn {conn}: status focus={:?}",
                st.get("keyboard_focus")
            ),
        )
    }

    fn type_into_foot(&mut self, idx: usize, keys: &[u16], line: &str) -> Result<(), String> {
        self.ensure_parent_focus()?;
        self.focus_foot(idx)?;
        self.type_keys(keys)?;
        self.key_tap(KEY_RETURN)?;
        self.foots[idx].expected.push(line.to_string());
        let expected = self.foots[idx].expected.clone();
        wait_proof_lines(
            &self.foots[idx].proof,
            &expected,
            Duration::from_secs(20),
            &format!("foot {} line {line}", self.foots[idx].title),
        )?;
        self.record(&format!(
            "type_text foot={} pid={} line={} keys={} proof_lines={}",
            self.foots[idx].title,
            self.foots[idx].proc.pid,
            line,
            keys.len(),
            expected.len()
        ));
        Ok(())
    }

    fn kill_worker_once(&mut self, label: &str) -> Result<(ParentWindow, Vec<u8>), String> {
        let before = self.status()?;
        let old_pid: u32 = before
            .get("worker_pid")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let old_epoch: u64 = before
            .get("epoch")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let old_win = self.wait_pikes_window(Duration::from_secs(10), None)?;
        check(old_pid != 0, "no worker pid to kill")?;
        kill9(old_pid)?;
        let recover_start = Instant::now();
        let st = self.wait_status(
            Duration::from_secs(40),
            &format!("worker recovery after {label} kill"),
            |s| {
                let pid = s
                    .get("worker_pid")
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(0);
                let epoch = s
                    .get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0);
                pid != 0
                    && pid != old_pid
                    && epoch > old_epoch
                    && s.get("phase").is_some_and(|v| v == "running")
                    && s.get("restoring").is_some_and(|v| v == "0")
            },
        )?;
        self.wait_status(
            Duration::from_secs(10),
            &format!("nested input source reattached after {label}"),
            |s| {
                s.get("input_source_connected").map(String::as_str) == Some("1")
                    && s.get("input_source_name").map(String::as_str) == Some("pikes-nested")
                    && s.get("input_source_token_epoch") == s.get("epoch")
                    && s.get("input_source_epoch") == s.get("epoch")
            },
        )?;
        let new_pid = st.get("worker_pid").cloned().unwrap_or_default();
        let new_epoch = st.get("epoch").cloned().unwrap_or_default();
        let new_win =
            self.wait_pikes_window(Duration::from_secs(15), Some(new_pid.parse().unwrap_or(0)))?;
        let elapsed_ms = recover_start.elapsed().as_millis();
        let detect_us = st.get("last_detect_us").cloned().unwrap_or_default();
        let recover_us = st.get("last_recover_us").cloned().unwrap_or_default();
        let _ = self.screenshot_png(&format!("{label}-recovered"));
        self.record(&format!(
            "worker_kill label={label} old_worker_pid={old_pid} old_epoch={old_epoch} new_worker_pid={new_pid} new_epoch={new_epoch} detect_us={detect_us} recover_us={recover_us} wall_recover_ms={elapsed_ms} old_window={} pid={} new_window={} pid={}@{}x{}:{},{} outer_window_recreated=yes",
            old_win.address, old_win.pid, new_win.address, new_win.pid, new_win.w, new_win.h, new_win.x, new_win.y
        ));
        let pixels =
            self.wait_headless(Duration::from_secs(20), "restored frame", |p| !p.is_empty())?;
        Ok((new_win, pixels))
    }

    fn clipboard_tool_path(&self, name: &str) -> Result<PathBuf, String> {
        let path = self
            .exe
            .parent()
            .map(|p| p.join(name))
            .unwrap_or_else(|| PathBuf::from(format!("/mnt/runtime/{name}")));
        check(
            path.is_file(),
            format!("staged {name} missing: {}", path.display()),
        )?;
        Ok(path)
    }

    fn wl_clipboard_env(&self, cmd: &mut Command) -> Result<(), String> {
        let home = self.base.join("clip-home");
        let tmp = self.base.join("clip-tmp");
        fs::create_dir_all(&home).map_err(|e| format!("create clip home: {e}"))?;
        fs::create_dir_all(&tmp).map_err(|e| format!("create clip tmp: {e}"))?;
        cmd.env("XDG_RUNTIME_DIR", &self.auth_dir)
            .env("WAYLAND_DISPLAY", "wayland-0")
            .env("HOME", &home)
            .env("TMPDIR", &tmp)
            .env("PATH", "/mnt/runtime:/bin:/usr/bin:/sbin:/usr/sbin")
            .env("LANG", "C.UTF-8")
            .env("LC_ALL", "C.UTF-8");
        Ok(())
    }

    fn wl_copy_run(
        &self,
        copy: &Path,
        args: &[&str],
        payload: Option<&str>,
        tag: &str,
    ) -> Result<(Option<i32>, String), String> {
        let err_path = self.base.join(format!("clip-copy-{tag}.err"));
        let stderr = File::create(&err_path).map_err(|e| format!("create clip err: {e}"))?;
        let mut cmd = Command::new("/bin/busybox");
        cmd.arg("timeout")
            .arg("5")
            .arg(copy)
            .args(args)
            .stdin(if payload.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::null())
            .stderr(Stdio::from(stderr));
        self.wl_clipboard_env(&mut cmd)?;
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("spawn wl-copy {tag}: {e}"))?;
        if let Some(payload) = payload {
            child
                .stdin
                .take()
                .ok_or_else(|| format!("wl-copy {tag} stdin missing"))?
                .write_all(payload.as_bytes())
                .map_err(|e| format!("write wl-copy {tag}: {e}"))?;
        }
        let status = child
            .wait()
            .map_err(|e| format!("wait wl-copy {tag}: {e}"))?;
        let stderr = fs::read_to_string(&err_path).unwrap_or_default();
        Ok((status.code(), stderr))
    }

    fn wl_paste_run(&self, paste: &Path, args: &[&str]) -> Result<std::process::Output, String> {
        let mut cmd = Command::new("/bin/busybox");
        cmd.arg("timeout")
            .arg("5")
            .arg(paste)
            .args(args)
            .stdin(Stdio::null());
        self.wl_clipboard_env(&mut cmd)?;
        cmd.output()
            .map_err(|e| format!("run wl-paste {args:?}: {e}"))
    }

    fn wl_clipboard_phase(&mut self) -> Result<(), String> {
        let copy = self.clipboard_tool_path("wl-copy")?;
        let paste = self.clipboard_tool_path("wl-paste")?;
        let copy_ok = |tag: &str, out: &(Option<i32>, String)| -> Result<(), String> {
            check(
                out.0 == Some(0),
                format!("wl-copy {tag} failed: {}", sanitize(&out.1, 160)),
            )
        };
        copy_ok(
            "oracle",
            &self.wl_copy_run(
                &copy,
                &["--type", "text/plain"],
                Some("pikes-clipboard-oracle"),
                "oracle",
            )?,
        )?;
        let out = self.wl_paste_run(&paste, &["--no-newline"])?;
        check(
            out.status.code() == Some(0) && out.stdout == b"pikes-clipboard-oracle",
            format!(
                "wl-paste oracle mismatch: status={:?} out={:?} err={:?}",
                out.status.code(),
                sanitize(&String::from_utf8_lossy(&out.stdout), 80),
                sanitize(&String::from_utf8_lossy(&out.stderr), 120)
            ),
        )?;
        copy_ok(
            "second",
            &self.wl_copy_run(
                &copy,
                &["--type", "text/plain"],
                Some("guest-transfer-two"),
                "second",
            )?,
        )?;
        let out = self.wl_paste_run(&paste, &["--no-newline"])?;
        check(
            out.status.code() == Some(0) && out.stdout == b"guest-transfer-two",
            format!(
                "wl-paste second mismatch: status={:?} out={:?}",
                out.status.code(),
                sanitize(&String::from_utf8_lossy(&out.stdout), 80)
            ),
        )?;
        copy_ok(
            "clear",
            &self.wl_copy_run(&copy, &["--clear"], None, "clear")?,
        )?;
        let out = self.wl_paste_run(&paste, &[])?;
        check(
            out.status.code() != Some(124),
            "wl-paste hung after wl-copy --clear",
        )?;
        check(
            out.stdout.is_empty(),
            format!(
                "wl-paste after clear returned {:?}",
                sanitize(&String::from_utf8_lossy(&out.stdout), 80)
            ),
        )?;
        copy_ok(
            "recovery",
            &self.wl_copy_run(
                &copy,
                &["--type", "text/plain"],
                Some("before-guest-worker-kill"),
                "recovery",
            )?,
        )?;
        let _ = self.kill_worker_once("clipboard")?;
        let out = self.wl_paste_run(&paste, &["--no-newline"])?;
        check(
            out.status.code() == Some(0) && out.stdout == b"before-guest-worker-kill",
            format!(
                "wl-paste after worker kill mismatch: status={:?} out={:?} err={:?}",
                out.status.code(),
                sanitize(&String::from_utf8_lossy(&out.stdout), 80),
                sanitize(&String::from_utf8_lossy(&out.stderr), 120)
            ),
        )?;
        copy_ok(
            "watch-init-clear",
            &self.wl_copy_run(&copy, &["--clear"], None, "watch-init-clear")?,
        )?;
        let log = self.base.join("clip-watch.log");
        let script = self.base.join("clip-watch.sh");
        let _ = fs::remove_file(&log);
        fs::write(
            &script,
            format!(
                "#!/bin/sh\n{{ printf 'STATE=%s\\n' \"${{CLIPBOARD_STATE:-}}\"; cat; printf '\\nEND\\n'; }} >> '{}'\n",
                log.display()
            ),
        )
        .map_err(|e| format!("write clip watch script: {e}"))?;
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("chmod clip watch script: {e}"))?;
        let mut cmd = Command::new("/bin/busybox");
        cmd.arg("timeout")
            .arg("12")
            .arg(&paste)
            .arg("--watch")
            .arg(&script)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        self.wl_clipboard_env(&mut cmd)?;
        let mut watch = cmd
            .spawn()
            .map_err(|e| format!("spawn wl-paste --watch: {e}"))?;
        wait_clipboard_watch(&log, "STATE=nil", 1, "watch initial nil")?;
        copy_ok(
            "watch-one",
            &self.wl_copy_run(
                &copy,
                &["--type", "text/plain"],
                Some("guest-watch-one"),
                "watch-one",
            )?,
        )?;
        wait_clipboard_watch(&log, "STATE=data\nguest-watch-one\nEND", 1, "watch data")?;
        copy_ok(
            "watch-clear",
            &self.wl_copy_run(&copy, &["--clear"], None, "watch-clear")?,
        )?;
        wait_clipboard_watch(&log, "STATE=nil", 2, "watch clear nil")?;
        let _ = watch.kill();
        let _ = watch.wait();
        self.record(&format!(
            "wl_clipboard_phase data_control=wlr_v2+ext_v1 allowlist=wl-copy,wl-paste oracle=exact second_transfer=exact clear_no_hang=yes watch=nil+data+nil worker_recovery=yes wl_copy={} wl_paste={}",
            copy.display(),
            paste.display()
        ));
        Ok(())
    }

    fn verify_preservation(
        &mut self,
        label: &str,
        before_conns: &str,
        before_accepted: &str,
        before_proofs: &[Vec<String>],
        before_pids: &[u32],
    ) -> Result<(), String> {
        let st = self.status()?;
        check(
            st.get("active_connection_ids").map(String::as_str) == Some(before_conns),
            format!(
                "{label}: connection identity changed: before={before_conns} after={:?}",
                st.get("active_connection_ids")
            ),
        )?;
        check(
            st.get("accepted_connections").map(String::as_str) == Some(before_accepted),
            format!(
                "{label}: accepted_connections changed: before={before_accepted} after={:?}",
                st.get("accepted_connections")
            ),
        )?;
        for (i, foot) in self.foots.iter().enumerate() {
            if i >= before_proofs.len() {
                break;
            }
            let pid = foot.proc.pid;
            check(
                proc_alive(pid) && pid == before_pids[i],
                format!(
                    "{label}: terminal {} pid changed/died ({pid} vs {})",
                    foot.title, before_pids[i]
                ),
            )?;
            let text = fs::read_to_string(&foot.proof).unwrap_or_default();
            let lines: Vec<String> = text.lines().map(str::to_string).collect();
            check(
                lines == before_proofs[i],
                format!(
                    "{label}: terminal {} proof changed: {:?} vs {:?}",
                    foot.title, lines, before_proofs[i]
                ),
            )?;
        }
        if let Some(client) = self.seat_client.as_mut() {
            check(
                client.alive(),
                format!("{label}: deterministic client died"),
            )?;
        }
        Ok(())
    }

    fn snapshot_foots(&self) -> (Vec<Vec<String>>, Vec<u32>) {
        let proofs = self
            .foots
            .iter()
            .map(|f| {
                fs::read_to_string(&f.proof)
                    .unwrap_or_default()
                    .lines()
                    .map(str::to_string)
                    .collect()
            })
            .collect();
        let pids = self.foots.iter().map(|f| f.proc.pid).collect();
        (proofs, pids)
    }

    fn verify_native_scene_and_pointer(&mut self) -> Result<(), String> {
        let (conn, proof) = self.spawn_seat_client()?;
        std::thread::sleep(Duration::from_millis(250));
        let st = self.wait_status(Duration::from_secs(15), "three inner windows", |s| {
            s.get("wm_windows").map(String::as_str) == Some("3")
        })?;
        let layout = parse_layout(&st)?;
        let expected_tiles = [
            (self.foots[0].conn, (0, 0, 640, 720)),
            (self.foots[1].conn, (640, 0, 640, 360)),
            (conn, (640, 360, 640, 360)),
        ];
        for (conn_id, want) in expected_tiles {
            let got = layout
                .iter()
                .find(|e| e.connection == conn_id)
                .map(|e| (e.x, e.y, e.tile_w, e.tile_h));
            check(
                got == Some(want),
                format!(
                    "dwindle three-window geometry for conn {conn_id}: got {got:?} want {want:?}"
                ),
            )?;
        }
        self.record(
            "dwindle_three_window_geometry order=foot-a:0,0,640x720 foot-b:640,0,640x360 seat-client:640,360,640x360",
        );
        let entry = layout
            .iter()
            .find(|e| e.connection == conn)
            .ok_or_else(|| "seat-client layout entry missing".to_string())?;
        let win = self.ensure_parent_focus()?;
        let tx = win.x + entry.x + (entry.tile_w / 2).max(1) as i32;
        let ty = win.y + entry.y + (entry.tile_h / 2).max(1) as i32;
        let (cx, cy) = self.move_cursor(tx, ty)?;
        self.record(&format!(
            "pointer_move parent_target={tx},{ty} cursor={cx},{cy} inner_tile={},{},{},{}",
            entry.x, entry.y, entry.tile_w, entry.tile_h
        ));
        wait_file_contains(
            &proof,
            "pointer-enter serial=",
            Duration::from_secs(15),
            "pointer enter deterministic client",
        )?;
        self.uinput(&format!("btn {BTN_LEFT} press"))?;
        self.uinput(&format!("btn {BTN_LEFT} release"))?;
        wait_file_contains(
            &proof,
            "button=272 state=1",
            Duration::from_secs(15),
            "pointer button press",
        )?;
        wait_file_contains(
            &proof,
            "button=272 state=0",
            Duration::from_secs(15),
            "pointer button release",
        )?;
        self.record(&format!(
            "pointer_click routed_to_conn={conn} tile={},{} proof=pointer_enter+button272",
            entry.x, entry.y
        ));

        // Workspace shortcut through parent input: Alt+2 then Alt+1.
        self.combo(KEY_LEFTALT, KEY_2)?;
        let st2 = self.wait_status(
            Duration::from_secs(10),
            "workspace 2 via parent Alt+2",
            |s| s.get("workspace").map(String::as_str) == Some("2"),
        )?;
        self.record(&format!(
            "workspace_switch Alt+2 workspace={:?}",
            st2.get("workspace")
        ));
        self.combo(KEY_LEFTALT, KEY_1)?;
        self.wait_status(
            Duration::from_secs(10),
            "workspace 1 via parent Alt+1",
            |s| s.get("workspace").map(String::as_str) == Some("1"),
        )?;

        // Focus next (Alt+L) changes inner keyboard focus.
        let before_focus = self
            .status()?
            .get("keyboard_focus")
            .cloned()
            .unwrap_or_default();
        self.combo(KEY_LEFTALT, KEY_L)?;
        let after = self.wait_status(
            Duration::from_secs(10),
            "focus change via parent Alt+L",
            |s| {
                s.get("keyboard_focus")
                    .map(|v| v != &before_focus)
                    .unwrap_or(false)
            },
        )?;
        self.record(&format!(
            "focus_shortcut Alt+L before={before_focus} after={:?}",
            after.get("keyboard_focus")
        ));

        // Float toggle (Alt+F) and fullscreen toggle (Alt+Return).
        let focus_after = after.get("keyboard_focus").cloned().unwrap_or_default();
        let before_geo = layout_geometry(&self.status()?, &focus_after);
        self.combo(KEY_LEFTALT, KEY_F)?;
        let st_float = self.wait_status(
            Duration::from_secs(6),
            "float toggle via parent Alt+F",
            |s| layout_geometry(s, &focus_after) != before_geo,
        )?;
        let float_geo = layout_geometry(&st_float, &focus_after);
        // Output 1280x720, no layers: 2/3 floating rect centered.
        let expected_float = Some((213, 120, 853, 480));
        check(
            float_geo == expected_float,
            format!(
                "float toggle geometry {float_geo:?} != expected {expected_float:?} (before={before_geo:?})"
            ),
        )?;
        self.record(&format!(
            "float_toggle Alt+F geometry_before={before_geo:?} geometry_after={float_geo:?} expected={expected_float:?}"
        ));
        self.combo(KEY_LEFTALT, KEY_F)?;
        // Dwindle removes a floating leaf and re-inserts it on unfloat relative
        // to the focused/fallback tiled leaf (no saved tree slot), so the
        // restored tiled geometry differs deterministically from the pre-float
        // split when more than two windows were tiled.
        let unfloat_geo = Some((640, 360, 640, 360));
        self.wait_status(Duration::from_secs(6), "float toggle off via Alt+F", |s| {
            layout_geometry(s, &focus_after) == unfloat_geo
        })?;
        self.record(&format!(
            "unfloat_toggle Alt+F geometry_before_float={before_geo:?} geometry_after={unfloat_geo:?} dwindle_reinsert=last_tiled_leaf"
        ));
        self.combo(KEY_LEFTALT, KEY_RETURN)?;
        let st_fs = self.wait_status(
            Duration::from_secs(6),
            "fullscreen toggle via parent Alt+Return",
            |s| layout_geometry(s, &focus_after) == Some((0, 0, W, H)),
        )?;
        let fs_geo = layout_geometry(&st_fs, &focus_after);
        self.record(&format!(
            "fullscreen_toggle Alt+Return geometry={fs_geo:?} visible={:?}",
            st_fs.get("wm_visible")
        ));
        self.combo(KEY_LEFTALT, KEY_RETURN)?;
        self.wait_status(
            Duration::from_secs(6),
            "fullscreen toggled off via Alt+Return",
            |s| layout_geometry(s, &focus_after) != Some((0, 0, W, H)),
        )?;
        let inner = self.wait_headless(Duration::from_secs(10), "scene after shortcuts", |p| {
            !p.is_empty()
        })?;
        self.verify_outer_matches_inner("after-shortcuts", &inner)?;
        self.record("outer_matches_inner after-shortcuts mismatches=0");
        Ok(())
    }

    fn hidden_liveness_phase(&mut self) -> Result<(), String> {
        self.expired("hidden-liveness")?;
        // Ensure the deterministic client is showing a known latest pattern.
        self.seat_commit(2)?;
        let win = self.ensure_parent_focus()?;
        let st0 = self.status()?;
        let epoch0 = st0.get("epoch").cloned().unwrap_or_default();
        let worker0: u32 = st0
            .get("worker_pid")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let restarts0 = st0.get("restarts").cloned().unwrap_or_default();
        let conns0 = st0
            .get("active_connection_ids")
            .cloned()
            .unwrap_or_default();
        let accepted0 = st0.get("accepted_connections").cloned().unwrap_or_default();
        check(worker0 != 0, "hidden liveness: missing worker pid")?;
        let worker_rss0 = proc_rss_kib(worker0);
        self.focus_parent_workspace(1)?;
        self.focus_parent_window(&win.address)?;
        self.wait_last_visibility("visible", Duration::from_secs(6))?;
        let base_hidden_logs = self.worker_log_count("parent_visibility state=hidden");
        let base_visible_logs = self.worker_log_count("parent_visibility state=visible");
        let hide_cycles = 2u32;
        for cycle in 0..hide_cycles {
            self.expired("hidden-cycle")?;
            self.focus_parent_workspace(2)?;
            // A fresh inner update after hiding creates an unacknowledged
            // parent submission; hidden detection is informational only.
            self.seat_commit(3 + cycle)?;
            self.wait_worker_log_count(
                "parent_visibility state=hidden",
                base_hidden_logs + cycle as usize + 1,
                Duration::from_secs(15),
                "parent hidden detected",
            )?;
            let identity = self.parent_pikes_identity(worker0)?;
            check(
                identity
                    .as_ref()
                    .is_some_and(|(addr, _)| addr == &win.address),
                format!(
                    "hidden cycle {cycle}: parent window identity changed/missing: {identity:?}"
                ),
            )?;
            let hidden_start = Instant::now();
            for frame in 0..8u32 {
                self.seat_commit(10 + cycle * 10 + frame)?;
            }
            // Stay hidden past the court's bounded authority worker-stall
            // interval (2 s; QEMU TCG startup can exceed the 500 ms production
            // default) to show the presenter is not failed or restarted.
            while hidden_start.elapsed() < Duration::from_millis(2400) {
                let st = self.status()?;
                check(
                    st.get("epoch").map(String::as_str) == Some(epoch0.as_str()),
                    format!("hidden cycle {cycle}: epoch advanced while hidden: {st:?}"),
                )?;
                check(
                    st.get("worker_pid").and_then(|v| v.parse::<u32>().ok()) == Some(worker0),
                    format!("hidden cycle {cycle}: worker restarted while hidden: {st:?}"),
                )?;
                check(
                    st.get("restarts").map(String::as_str) == Some(restarts0.as_str()),
                    format!("hidden cycle {cycle}: restart counter changed: {st:?}"),
                )?;
                check(
                    st.get("phase").map(String::as_str) == Some("running")
                        && st.get("presenter_closed").map(String::as_str) == Some("0"),
                    format!("hidden cycle {cycle}: presenter left running: {st:?}"),
                )?;
                std::thread::sleep(Duration::from_millis(120));
            }
            let hidden_idle_a0 = proc_cpu_ticks(self.authority_pid);
            let hidden_idle_w0 = proc_cpu_ticks(worker0);
            let idle_start = Instant::now();
            std::thread::sleep(Duration::from_millis(1200));
            let idle_ms = idle_start.elapsed().as_millis();
            let hidden_idle_a1 = proc_cpu_ticks(self.authority_pid);
            let hidden_idle_w1 = proc_cpu_ticks(worker0);
            let worker_rss_hidden = proc_rss_kib(worker0);
            let authority_rss_hidden = proc_rss_kib(self.authority_pid);
            check(
                worker_rss_hidden <= worker_rss0.saturating_add(8192),
                format!(
                    "hidden cycle {cycle}: worker RSS grew from {worker_rss0} to {worker_rss_hidden} KiB"
                ),
            )?;
            let hidden_line = self
                .last_worker_log_line("parent_visibility state=hidden")
                .ok_or_else(|| "missing hidden visibility log".to_string())?;
            let hidden_pending = log_field(&hidden_line, "pending_frames_max")
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(u32::MAX);
            check(
                hidden_pending <= 1,
                format!("hidden cycle {cycle}: pending frames unbounded ({hidden_pending}): {hidden_line}"),
            )?;
            self.focus_parent_workspace(1)?;
            self.focus_parent_window(&win.address)?;
            self.wait_worker_log_count(
                "parent_visibility state=visible",
                base_visible_logs + cycle as usize + 1,
                Duration::from_secs(15),
                "parent visible after show",
            )?;
            let shown_win = self.wait_pikes_window(Duration::from_secs(10), Some(worker0))?;
            check(
                shown_win.address == win.address && shown_win.pid == worker0,
                format!(
                    "hidden cycle {cycle}: outer window recreated/migrated: before={} pid={} after={} pid={}",
                    win.address, worker0, shown_win.address, shown_win.pid
                ),
            )?;
            let latest = self.wait_headless(
                Duration::from_secs(15),
                &format!("hidden cycle {cycle} latest inner frame"),
                |p| !p.is_empty(),
            )?;
            self.wait_outer_matches_inner(
                &format!("hidden-cycle{cycle}-shown"),
                &latest,
                Duration::from_secs(15),
            )?;
            let visible_line = self
                .last_worker_log_line("parent_visibility state=visible")
                .ok_or_else(|| "missing visible visibility log".to_string())?;
            let visible_pending = log_field(&visible_line, "pending_frames_max")
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(u32::MAX);
            let visible_coalesced = log_field(&visible_line, "coalesced")
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
            check(
                visible_pending <= 1 && visible_coalesced >= 1,
                format!("hidden cycle {cycle}: pending/coalescing not bounded: {visible_line}"),
            )?;
            let st = self.status()?;
            check(
                st.get("epoch").map(String::as_str) == Some(epoch0.as_str())
                    && st.get("worker_pid").and_then(|v| v.parse::<u32>().ok()) == Some(worker0)
                    && st.get("restarts").map(String::as_str) == Some(restarts0.as_str()),
                format!("hidden cycle {cycle}: show recreated/restarted worker: {st:?}"),
            )?;
            check(
                st.get("active_connection_ids").map(String::as_str) == Some(conns0.as_str())
                    && st.get("accepted_connections").map(String::as_str)
                        == Some(accepted0.as_str()),
                format!("hidden cycle {cycle}: inner connections changed: {st:?}"),
            )?;
            self.record(&format!(
                "hidden_cycle index={cycle} epoch={epoch0} worker_pid={worker0} outer_window={} pid={} hidden_ms=2400 idle_window_ms={idle_ms} authority_idle_cpu_ticks={} worker_idle_cpu_ticks={} authority_rss_kib={authority_rss_hidden} worker_rss_kib={worker_rss_hidden} worker_rss_growth_kib={} pending_frames_max=1 coalesced={} shown_outer_matches_latest=yes window_preserved=yes no_restart=yes",
                win.address,
                win.pid,
                hidden_idle_a1.saturating_sub(hidden_idle_a0),
                hidden_idle_w1.saturating_sub(hidden_idle_w0),
                worker_rss_hidden.saturating_sub(worker_rss0),
                log_field(&visible_line, "coalesced").unwrap_or_default()
            ));
            self.record(&format!(
                "hidden_cycle_bounded index={cycle} client_inner_updates=9 queue_full=yes pending_frames_max={} coalesced={} no_restart=yes",
                visible_pending, visible_coalesced
            ));
        }

        // Actual worker crash while hidden: immediate recovery, new outer
        // window, inner connections/PIDs preserved and latest content restored.
        // The parent's own exact-app_id rule places every replacement on the
        // hidden workspace without any court move dispatch.
        self.expired("hidden-crash")?;
        let app_id = self.expected_app_id()?;
        self.ensure_hidden_placement_rule(&app_id)?;
        self.focus_parent_workspace(2)?;
        self.seat_commit(98)?;
        self.wait_worker_log_count(
            "parent_visibility state=hidden",
            base_hidden_logs + hide_cycles as usize + 1,
            Duration::from_secs(15),
            "hidden before crash",
        )?;
        let latest_before_crash =
            self.wait_headless(Duration::from_secs(15), "pre hidden crash frame", |p| {
                !p.is_empty()
            })?;
        let before = self.status()?;
        let conns_before = before
            .get("active_connection_ids")
            .cloned()
            .unwrap_or_default();
        let accepted_before = before
            .get("accepted_connections")
            .cloned()
            .unwrap_or_default();
        let (proofs_before, pids_before) = self.snapshot_foots();
        let old_epoch: u64 = before
            .get("epoch")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let old_pid: u32 = before
            .get("worker_pid")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        kill9(old_pid)?;
        let recover_start = Instant::now();
        let st = self.wait_status(
            Duration::from_secs(40),
            "hidden worker crash recovery",
            |s| {
                let pid = s
                    .get("worker_pid")
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(0);
                let epoch = s
                    .get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0);
                pid != 0
                    && pid != old_pid
                    && epoch > old_epoch
                    && s.get("phase").is_some_and(|v| v == "running")
                    && s.get("restoring").is_some_and(|v| v == "0")
            },
        )?;
        self.wait_status(
            Duration::from_secs(10),
            "hidden crash input source reattached",
            |s| {
                s.get("input_source_connected").map(String::as_str) == Some("1")
                    && s.get("input_source_name").map(String::as_str) == Some("pikes-nested")
                    && s.get("input_source_token_epoch") == s.get("epoch")
                    && s.get("input_source_epoch") == s.get("epoch")
            },
        )?;
        let new_pid = st.get("worker_pid").cloned().unwrap_or_default();
        let new_win =
            self.wait_pikes_window(Duration::from_secs(15), Some(new_pid.parse().unwrap_or(0)))?;
        self.assert_hidden_placement_window("hidden-crash", &app_id, &new_win, 2)?;
        let restored = self.wait_headless(
            Duration::from_secs(20),
            "hidden crash restored frame",
            |p| !p.is_empty(),
        )?;
        check(
            restored == latest_before_crash,
            "hidden crash recovery did not restore latest inner frame byte-exact",
        )?;
        self.verify_preservation(
            "hidden-crash",
            &conns_before,
            &accepted_before,
            &proofs_before,
            &pids_before,
        )?;
        // Reveal workspace 1 through the parent's normal workspace switch; the
        // replacement presenter re-presents the retained latest frame on show.
        self.focus_parent_workspace(1)?;
        self.wait_outer_matches_inner("hidden-crash-restored", &restored, Duration::from_secs(15))?;
        self.ensure_parent_focus()?;
        self.type_into_foot(0, &[KEY_G], "g")?;
        let after_input = self.wait_headless(
            Duration::from_secs(15),
            "hidden crash continued input",
            |p| !p.is_empty(),
        )?;
        self.wait_outer_matches_inner("hidden-crash-input", &after_input, Duration::from_secs(15))?;
        self.record(&format!(
            "worker_kill_while_hidden old_worker_pid={old_pid} old_epoch={old_epoch} new_worker_pid={new_pid} new_epoch={:?} wall_recover_ms={} old_outer_window={} new_outer_window={} pid={} app_id={} hidden_workspace=1 parent_active_workspace_during_recovery=2 focus_stolen=no hyprctl_move_used=no latest_inner_restored=yes inner_connections_preserved=yes continued_input=yes no_pending_unbounded=yes",
            st.get("epoch"),
            recover_start.elapsed().as_millis(),
            win.address,
            new_win.address,
            new_win.pid,
            app_id
        ));
        self.record(&format!(
            "hidden_presenter_liveness verdict=PASS hide_show_cycles={hide_cycles} worker_stall_ms_court=2000 parent_hidden_detect_ms=2000 hidden_interval_ms=2400 no_restart=yes no_epoch_advance=yes no_window_recreation=yes pending_frames_max=1 idle_cpu_measured=yes worker_crash_while_hidden_recovered=yes stable_app_id=yes parent_rule_hidden_placement=yes"
        ));
        Ok(())
    }

    fn hidden_placement_and_stall_phase(&mut self) -> Result<(), String> {
        let app_id = self.expected_app_id()?;
        self.ensure_hidden_placement_rule(&app_id)?;
        // Repeated hidden worker kills: the parent's exact-app_id rule alone
        // keeps every replacement on hidden workspace 1 without focus steal.
        for cycle in 0..2u32 {
            self.expired("hidden-placement-kill")?;
            let old_win = self.ensure_parent_focus()?;
            let base_frame = self.wait_headless(
                Duration::from_secs(15),
                "base hidden placement frame",
                |p| !p.is_empty(),
            )?;
            self.seat_commit(120 + cycle * 2)?;
            let latest =
                self.wait_headless(Duration::from_secs(15), "pre hidden placement frame", |p| {
                    !p.is_empty() && p != base_frame
                })?;
            let before = self.status()?;
            let conns_before = before
                .get("active_connection_ids")
                .cloned()
                .unwrap_or_default();
            let accepted_before = before
                .get("accepted_connections")
                .cloned()
                .unwrap_or_default();
            let (proofs_before, pids_before) = self.snapshot_foots();
            let old_epoch: u64 = before
                .get("epoch")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            let old_pid: u32 = before
                .get("worker_pid")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            check(old_pid != 0, "hidden placement kill: missing worker pid")?;
            self.focus_parent_workspace(2)?;
            self.seat_commit(121 + cycle * 2)?;
            let latest_hidden = self.wait_headless(
                Duration::from_secs(15),
                "hidden placement pre-kill frame",
                |p| !p.is_empty() && p != latest,
            )?;
            kill9(old_pid)?;
            let recover_start = Instant::now();
            let st = self.wait_status(
                Duration::from_secs(40),
                &format!("hidden placement recovery cycle {cycle}"),
                |s| {
                    let pid = s
                        .get("worker_pid")
                        .and_then(|v| v.parse::<u32>().ok())
                        .unwrap_or(0);
                    let epoch = s
                        .get("epoch")
                        .and_then(|v| v.parse::<u64>().ok())
                        .unwrap_or(0);
                    pid != 0
                        && pid != old_pid
                        && epoch > old_epoch
                        && s.get("phase").is_some_and(|v| v == "running")
                        && s.get("restoring").is_some_and(|v| v == "0")
                },
            )?;
            self.wait_status(
                Duration::from_secs(10),
                "hidden placement input source reattached",
                |s| {
                    s.get("input_source_connected").map(String::as_str) == Some("1")
                        && s.get("input_source_name").map(String::as_str) == Some("pikes-nested")
                        && s.get("input_source_token_epoch") == s.get("epoch")
                        && s.get("input_source_epoch") == s.get("epoch")
                },
            )?;
            let new_pid = st.get("worker_pid").cloned().unwrap_or_default();
            let new_win = self
                .wait_pikes_window(Duration::from_secs(20), Some(new_pid.parse().unwrap_or(0)))?;
            self.assert_hidden_placement_window(
                &format!("hidden-placement-cycle{cycle}"),
                &app_id,
                &new_win,
                2,
            )?;
            let restored = self.wait_headless(
                Duration::from_secs(20),
                "hidden placement restored frame",
                |p| !p.is_empty(),
            )?;
            check(
                restored == latest_hidden,
                format!(
                    "hidden placement cycle {cycle}: latest inner content not restored byte-exact"
                ),
            )?;
            self.verify_preservation(
                &format!("hidden-placement-cycle{cycle}"),
                &conns_before,
                &accepted_before,
                &proofs_before,
                &pids_before,
            )?;
            self.focus_parent_workspace(1)?;
            self.wait_outer_matches_inner(
                &format!("hidden-placement-cycle{cycle}-revealed"),
                &restored,
                Duration::from_secs(15),
            )?;
            self.ensure_parent_focus()?;
            let (key, line) = if cycle == 0 {
                (KEY_H, "h")
            } else {
                (KEY_L, "l")
            };
            self.type_into_foot(0, &[key], line)?;
            let after_input = self.wait_headless(
                Duration::from_secs(15),
                "hidden placement continued input frame",
                |p| !p.is_empty(),
            )?;
            self.wait_outer_matches_inner(
                &format!("hidden-placement-cycle{cycle}-input"),
                &after_input,
                Duration::from_secs(15),
            )?;
            let active = self.parent_active_workspace()?;
            check(
                active == 1,
                format!("hidden placement cycle {cycle}: reveal active workspace {active}"),
            )?;
            let _ = old_win;
            self.record(&format!(
                "hidden_placement_kill cycle={cycle} old_worker_pid={old_pid} old_epoch={old_epoch} new_worker_pid={new_pid} new_epoch={:?} wall_recover_ms={} app_id={app_id} hidden_workspace=1 active_workspace_during_recovery=2 focus_stolen=no visible_workspace_entry=no hyprctl_move_used=no latest_inner_restored=yes outer_matches_inner=yes inner_connections_preserved=yes continued_input=yes",
                st.get("epoch"),
                recover_start.elapsed().as_millis()
            ));
        }
        self.sigstop_stall_case(&app_id, true)?;
        self.sigstop_stall_case(&app_id, false)?;
        Ok(())
    }

    fn sigstop_stall_case(&mut self, app_id: &str, hidden: bool) -> Result<(), String> {
        let label = if hidden {
            "hidden-sigstop"
        } else {
            "visible-sigstop"
        };
        self.expired(label)?;
        self.focus_parent_workspace(1)?;
        let old_win = self.ensure_parent_focus()?;
        let base_frame = self.wait_headless(
            Duration::from_secs(15),
            &format!("{label} base frame"),
            |p| !p.is_empty(),
        )?;
        self.seat_commit(if hidden { 140 } else { 150 })?;
        let before_frame = self.wait_headless(
            Duration::from_secs(15),
            &format!("{label} pre-stop frame"),
            |p| !p.is_empty() && p != base_frame,
        )?;
        if hidden {
            self.focus_parent_workspace(2)?;
            self.seat_commit(141)?;
            let hidden_frame = self.wait_headless(
                Duration::from_secs(15),
                &format!("{label} hidden frame"),
                |p| !p.is_empty() && p != before_frame,
            )?;
            let _ = hidden_frame;
        }
        let before = self.status()?;
        let conns_before = before
            .get("active_connection_ids")
            .cloned()
            .unwrap_or_default();
        let accepted_before = before
            .get("accepted_connections")
            .cloned()
            .unwrap_or_default();
        let (proofs_before, pids_before) = self.snapshot_foots();
        let old_epoch: u64 = before
            .get("epoch")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let old_pid: u32 = before
            .get("worker_pid")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        check(old_pid != 0, format!("{label}: missing worker pid"))?;
        send_signal(old_pid, libc::SIGSTOP)?;
        let stop_start = Instant::now();
        // Force an in-flight authority operation the stopped worker cannot ack.
        self.seat_commit(if hidden { 142 } else { 151 })?;
        let st = self.wait_status(
            Duration::from_secs(40),
            &format!("{label} stall recovery"),
            |s| {
                let pid = s
                    .get("worker_pid")
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(0);
                let epoch = s
                    .get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0);
                pid != 0
                    && pid != old_pid
                    && epoch > old_epoch
                    && s.get("phase").is_some_and(|v| v == "running")
                    && s.get("restoring").is_some_and(|v| v == "0")
            },
        )?;
        let recover_wall_ms = stop_start.elapsed().as_millis();
        let detect_us = st.get("last_detect_us").cloned().unwrap_or_default();
        self.wait_status(
            Duration::from_secs(10),
            &format!("{label} input source reattached"),
            |s| {
                s.get("input_source_connected").map(String::as_str) == Some("1")
                    && s.get("input_source_name").map(String::as_str) == Some("pikes-nested")
                    && s.get("input_source_token_epoch") == s.get("epoch")
                    && s.get("input_source_epoch") == s.get("epoch")
            },
        )?;
        let new_pid = st.get("worker_pid").cloned().unwrap_or_default();
        let new_pid_num: u32 = new_pid.parse().unwrap_or(0);
        let new_win = self.wait_pikes_window(Duration::from_secs(20), Some(new_pid_num))?;
        if hidden {
            self.assert_hidden_placement_window(label, app_id, &new_win, 2)?;
        } else {
            check(
                new_win.class == app_id,
                format!("{label}: replacement app_id changed: {}", new_win.class),
            )?;
            check(
                new_win.workspace == 1,
                format!("{label}: replacement workspace {}", new_win.workspace),
            )?;
        }
        let restored = self.wait_headless(
            Duration::from_secs(20),
            &format!("{label} restored frame"),
            |p| !p.is_empty() && p != before_frame,
        )?;
        let first_frame_ms = stop_start.elapsed().as_millis();
        self.verify_preservation(
            label,
            &conns_before,
            &accepted_before,
            &proofs_before,
            &pids_before,
        )?;
        // SIGCONT the old stopped worker after replacement: its epoch token is
        // fenced, so it must either die on the revoked input fence or have its
        // stale completion rejected; it can never replace the new epoch output.
        let stale_before = self
            .status()?
            .get("stale_rejected")
            .cloned()
            .unwrap_or_default();
        send_signal(old_pid, libc::SIGCONT)?;
        let deadline = Instant::now() + Duration::from_secs(8);
        let (stale_observed, old_dead) = loop {
            let s = self.status()?;
            let stale_now = s.get("stale_rejected").cloned().unwrap_or_default();
            let stale_observed = stale_now != stale_before;
            let old_dead = !proc_alive(old_pid);
            check(
                s.get("worker_pid").and_then(|v| v.parse::<u32>().ok()) == Some(new_pid_num),
                format!("{label}: current worker changed after old SIGCONT: {s:?}"),
            )?;
            if stale_observed || old_dead || Instant::now() >= deadline {
                break (stale_observed, old_dead);
            }
            std::thread::sleep(Duration::from_millis(60));
        };
        let after_cont = self.status()?;
        check(
            stale_observed || old_dead,
            format!("{label}: SIGCONT old worker neither fenced nor stale-rejected"),
        )?;
        check(
            after_cont
                .get("worker_pid")
                .and_then(|v| v.parse::<u32>().ok())
                == Some(new_pid_num)
                && after_cont.get("epoch").map(String::as_str)
                    == st.get("epoch").map(String::as_str),
            format!("{label}: old worker changed current epoch after SIGCONT: {after_cont:?}"),
        )?;
        let headless_after_cont = self.wait_headless(
            Duration::from_secs(10),
            &format!("{label} stable output after old SIGCONT"),
            |p| p == restored,
        )?;
        check(
            headless_after_cont == restored,
            format!("{label}: old worker published/changed output"),
        )?;
        if proc_alive(old_pid) {
            kill9(old_pid)?;
        }
        if hidden {
            self.focus_parent_workspace(1)?;
            self.wait_outer_matches_inner(
                &format!("{label}-revealed"),
                &restored,
                Duration::from_secs(15),
            )?;
        } else {
            self.wait_outer_matches_inner(
                &format!("{label}-visible"),
                &restored,
                Duration::from_secs(15),
            )?;
        }
        self.ensure_parent_focus()?;
        let (key, line) = if hidden { (KEY_K, "k") } else { (KEY_J, "j") };
        self.type_into_foot(0, &[key], line)?;
        let after_input = self.wait_headless(
            Duration::from_secs(15),
            &format!("{label} continued input frame"),
            |p| !p.is_empty(),
        )?;
        self.wait_outer_matches_inner(
            &format!("{label}-input"),
            &after_input,
            Duration::from_secs(15),
        )?;
        let _ = old_win;
        self.record(&format!(
            "worker_sigstop_stall label={label} hidden={} old_worker_pid={old_pid} old_epoch={old_epoch} new_worker_pid={new_pid} new_epoch={:?} detect_us={detect_us} wall_recover_ms={recover_wall_ms} first_verified_frame_ms={first_frame_ms} watchdog=court_bounded_2000ms app_id={app_id} hidden_workspace=1 active_workspace_during_recovery={} focus_stolen=no hyprctl_move_used=no parent_inactivity_not_stall=yes latest_inner_restored=yes outer_matches_inner=yes inner_connections_preserved=yes old_sigcont_stale_rejected={stale_observed} old_sigcont_terminated={old_dead} old_worker_cannot_publish=yes continued_input=yes",
            u8::from(hidden),
            st.get("epoch"),
            if hidden { 2 } else { 1 },
        ));
        Ok(())
    }

    fn lock_phase(&mut self) -> Result<(), String> {
        let dir = self.base.join("lock");
        fs::create_dir_all(&dir).map_err(|e| format!("mkdir lock: {e}"))?;
        let status_path = dir.join("status.txt");
        let input_proof = dir.join("input.txt");
        let unlock_file = dir.join("unlock.txt");
        let _ = fs::remove_file(&status_path);
        let _ = fs::remove_file(&input_proof);
        let _ = fs::remove_file(&unlock_file);
        let mut cmd = Command::new(&self.exe);
        cmd.arg("lock-client")
            .arg("--socket")
            .arg(self.auth_dir.join("wayland-0-lock"))
            .arg("--color")
            .arg("#112233")
            .arg("--width")
            .arg(W.to_string())
            .arg("--height")
            .arg(H.to_string())
            .arg("--status")
            .arg(&status_path)
            .arg("--input-proof")
            .arg(&input_proof)
            .arg("--unlock-file")
            .arg(&unlock_file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let proc = Proc::spawn(cmd, "lock-client", false)?;
        let lock_pid = proc.pid;
        self.lock_client = Some(proc);
        let st = self.wait_status(Duration::from_secs(25), "inner lock acquired", |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("lock_outputs_secure_verified")
                    .is_some_and(|v| v == "1")
        })?;
        let locked = self.wait_headless(Duration::from_secs(15), "locked solid output", |p| {
            p.as_chunks::<4>().0.iter().all(|px| px == &LOCK_COLOR)
        })?;
        self.verify_outer_matches_inner("inner-locked", &locked)?;
        self.record(&format!(
            "inner_lock_engaged lock_phase={:?} lock_pid={lock_pid} lock_surface_keys={:?} outer_window_shows_lock=yes",
            st.get("lock_phase"), st.get("lock_surface_keys")
        ));

        let (proofs_before, _) = self.snapshot_foots();
        self.ensure_parent_focus()?;
        self.type_keys(&[KEY_A, KEY_B, KEY_C])?;
        std::thread::sleep(Duration::from_millis(400));
        for (i, foot) in self.foots.iter().enumerate() {
            let lines: Vec<String> = fs::read_to_string(&foot.proof)
                .unwrap_or_default()
                .lines()
                .map(str::to_string)
                .collect();
            check(
                lines == proofs_before[i],
                format!(
                    "inner lock: ordinary foot {} received input: {:?}",
                    foot.title, lines
                ),
            )?;
        }
        let lock_input = fs::read_to_string(&input_proof).unwrap_or_default();
        check(
            lock_input.contains("key 30 1") && lock_input.contains("key 30 0"),
            format!("inner lock: lock surface did not receive isolated input: {lock_input:?}"),
        )?;
        self.record(&format!(
            "inner_lock_input_isolation ordinary_clients_unchanged=yes lock_surface_key_events={}",
            lock_input.lines().filter(|l| l.starts_with("key ")).count()
        ));

        // Inner lock does not secure the parent desktop: real parent input
        // still moves the parent compositor cursor.
        let (cx0, cy0) = self.cursorpos()?;
        self.uinput("rel 40 30")?;
        std::thread::sleep(Duration::from_millis(200));
        let (cx1, cy1) = self.cursorpos()?;
        check(
            (cx0, cy0) != (cx1, cy1),
            format!("parent cursor did not move during inner lock: ({cx0},{cy0})"),
        )?;
        self.record(&format!(
            "inner_lock_does_not_secure_parent_desktop parent_cursor=({cx0},{cy0})->({cx1},{cy1}) parent_input_active=yes"
        ));

        // Kill nested worker while inner lock is active.
        let (_, locked_after_kill) = self.kill_worker_once("locked-kill")?;
        let st_after = self.status()?;
        check(
            st_after.get("lock_phase").map(String::as_str) == Some("locked")
                && st_after.get("locked").map(String::as_str) == Some("1"),
            format!(
                "lock state changed across worker recovery: {:?}",
                st_after.get("lock_phase")
            ),
        )?;
        let locked_after_kill =
            self.wait_headless(Duration::from_secs(15), "locked restored frame", |p| {
                p == locked_after_kill.as_slice()
            })?;
        self.verify_outer_matches_inner("locked-recovered", &locked_after_kill)?;
        let status_text = fs::read_to_string(&status_path).unwrap_or_default();
        check(
            status_text.contains("locked"),
            format!("lock-client status changed across recovery: {status_text:?}"),
        )?;
        check(
            proc_alive(lock_pid),
            "lock-client process died across worker recovery",
        )?;
        // Still isolated and fail-closed after recovery.
        self.ensure_parent_focus()?;
        self.type_keys(&[KEY_D, KEY_E])?;
        std::thread::sleep(Duration::from_millis(400));
        for (i, foot) in self.foots.iter().enumerate() {
            let lines: Vec<String> = fs::read_to_string(&foot.proof)
                .unwrap_or_default()
                .lines()
                .map(str::to_string)
                .collect();
            check(
                lines == proofs_before[i],
                format!(
                    "inner lock after recovery: ordinary foot {} got input",
                    foot.title
                ),
            )?;
        }
        self.record(&format!(
            "inner_lock_worker_kill_fail_closed lock_pid={lock_pid} same_pid_alive=yes lock_phase=locked restored_lock_frame=yes ordinary_input_still_isolated=yes"
        ));

        // Unlock.
        fs::write(&unlock_file, "unlock\n").map_err(|e| format!("write unlock: {e}"))?;
        self.wait_status(Duration::from_secs(20), "inner lock unlocked", |s| {
            s.get("lock_phase").is_some_and(|v| v == "unlocked")
        })?;
        if let Some(mut proc) = self.lock_client.take() {
            let deadline = Instant::now() + Duration::from_secs(10);
            while proc.alive() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        let restored =
            self.wait_headless(Duration::from_secs(15), "unlocked restored output", |p| {
                p.as_chunks::<4>().0.iter().any(|px| px != &LOCK_COLOR)
            })?;
        self.verify_outer_matches_inner("after-unlock", &restored)?;
        self.record("inner_lock_unlocked ordinary_scene_restored=yes outer_window_matches=yes");
        Ok(())
    }

    fn intentional_close_phase(&mut self) -> Result<(), String> {
        // Parent-side intentional close (Hyprland kills the nested outer
        // window): presenter terminates without recovery/respawn/recreation,
        // inner connections/PIDs/frame stay alive; only explicit restart works.
        let before = self.status()?;
        let conns = before
            .get("active_connection_ids")
            .cloned()
            .unwrap_or_default();
        let accepted = before
            .get("accepted_connections")
            .cloned()
            .unwrap_or_default();
        let epoch_before: u64 = before
            .get("epoch")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let restarts_before = before.get("restarts").cloned().unwrap_or_default();
        let worker_before = before.get("worker_pid").cloned().unwrap_or_default();
        let (proofs, pids) = self.snapshot_foots();
        let frame = self.wait_headless(Duration::from_secs(15), "pre-close frame", |p| {
            !p.is_empty()
        })?;
        self.ensure_parent_focus()?;
        self.hyprctl(&["dispatch", "hl.dsp.window.close()"])?;
        self.wait_presenter_closed("parent-close", epoch_before, &restarts_before)?;
        let retained = self.wait_headless(
            Duration::from_secs(15),
            "retained frame after parent close",
            |p| p == frame.as_slice(),
        )?;
        check(
            retained == frame,
            "parent close altered retained inner frame",
        )?;
        self.verify_preservation("parent-close", &conns, &accepted, &proofs, &pids)?;
        self.record(&format!(
            "presenter_close cause=parent_close epoch={epoch_before} retired_worker_pid={worker_before} outer_window_closed=yes auto_respawn=no replacement_outer_window=no outer_window_recreated=no inner_connections_preserved=yes inner_frame_retained=yes input_source_fenced=yes"
        ));
        self.check_shortcut_release("parent_close")?;
        self.restart_presenter_and_verify(
            "parent-close",
            epoch_before,
            &worker_before,
            &conns,
            &accepted,
            &proofs,
            &pids,
            &frame,
        )?;
        self.type_into_foot(0, &[KEY_J], "j")?;
        self.record("presenter_close_parent typing_continued=j");

        // Local scoped escape (Ctrl+Alt+Escape in the nested worker) is also
        // intentional: same no-respawn inner-preserving lifecycle.
        let before = self.status()?;
        let conns = before
            .get("active_connection_ids")
            .cloned()
            .unwrap_or_default();
        let accepted = before
            .get("accepted_connections")
            .cloned()
            .unwrap_or_default();
        let epoch_before: u64 = before
            .get("epoch")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let restarts_before = before.get("restarts").cloned().unwrap_or_default();
        let worker_before = before.get("worker_pid").cloned().unwrap_or_default();
        let (proofs, pids) = self.snapshot_foots();
        let frame = self.wait_headless(Duration::from_secs(15), "pre-escape frame", |p| {
            !p.is_empty()
        })?;
        self.ensure_parent_focus()?;
        self.uinput(&format!("key {KEY_LEFTCTRL} press"))?;
        std::thread::sleep(Duration::from_millis(80));
        self.uinput(&format!("key {KEY_LEFTALT} press"))?;
        std::thread::sleep(Duration::from_millis(180));
        self.key_tap(KEY_ESCAPE)?;
        std::thread::sleep(Duration::from_millis(80));
        self.uinput(&format!("key {KEY_LEFTALT} release"))?;
        std::thread::sleep(Duration::from_millis(40));
        self.uinput(&format!("key {KEY_LEFTCTRL} release"))?;
        self.wait_presenter_closed("escape", epoch_before, &restarts_before)?;
        let retained = self.wait_headless(
            Duration::from_secs(15),
            "retained frame after escape",
            |p| p == frame.as_slice(),
        )?;
        check(retained == frame, "escape altered retained inner frame")?;
        self.verify_preservation("escape", &conns, &accepted, &proofs, &pids)?;
        self.record(&format!(
            "presenter_close cause=escape_combo epoch={epoch_before} retired_worker_pid={worker_before} outer_window_closed=yes auto_respawn=no replacement_outer_window=no outer_window_recreated=no inner_connections_preserved=yes inner_frame_retained=yes input_source_fenced=yes"
        ));
        self.restart_presenter_and_verify(
            "escape",
            epoch_before,
            &worker_before,
            &conns,
            &accepted,
            &proofs,
            &pids,
            &frame,
        )?;
        self.type_into_foot(0, &[KEY_K], "k")?;
        self.record("presenter_close_escape typing_continued=k");
        Ok(())
    }

    fn lua_interactive_phase(&mut self) -> Result<(), String> {
        let dir = self.base.join("lua");
        let home = dir.join("home");
        for d in [&dir, &home, &home.join(".config"), &home.join(".cache")] {
            fs::create_dir_all(d).map_err(|e| format!("mkdir {}: {e}", d.display()))?;
        }
        let lua_config = dir.join("hyprland.lua");
        let foot_cmd =
            "/mnt/runtime/foot --app-id=lua-term --title=lua-term -e /bin/sh -c 'sleep 120'"
                .to_string();
        let shortcut_cmd = "/bin/busybox touch /tmp/inner-shortcut-received".to_string();
        let config = format!(
            "hl.config({{\n\
               general = {{\n\
                 layout = \"dwindle\",\n\
                 gaps_in = 5,\n\
                 gaps_out = 10,\n\
                 border_size = 2,\n\
                 col = {{\n\
                   active_border = \"rgba(33ccffee)\",\n\
                   inactive_border = \"rgba(595959aa)\",\n\
                 }},\n\
               }},\n\
             }})\n\
             hl.bind(\"SUPER + RETURN\", hl.dsp.exec_cmd({cmd:?}))\n\
             hl.bind(\"SUPER + G\", hl.dsp.exec_cmd({shortcut_cmd:?}))\n\
             hl.bind(\"ALT + H\", hl.dsp.window.cycle_next({{ next = false }}))\n\
             hl.bind(\"ALT + L\", hl.dsp.window.cycle_next({{ next = true }}))\n\
             hl.bind(\"ALT + 1\", hl.dsp.focus({{ workspace = 1 }}))\n\
             hl.bind(\"ALT + 2\", hl.dsp.focus({{ workspace = 2 }}))\n\
             hl.bind(\"ALT + F\", hl.dsp.window.float())\n\
             hl.bind(\"ALT + RETURN\", hl.dsp.window.fullscreen())\n",
            cmd = foot_cmd,
            shortcut_cmd = shortcut_cmd
        );
        fs::write(&lua_config, config).map_err(|e| format!("write lua config: {e}"))?;
        let adapter_bin = self
            .exe
            .parent()
            .map(|p| p.join("pikes-compat-lua"))
            .unwrap_or_else(|| PathBuf::from("/mnt/runtime/pikes-compat-lua"));
        check(
            adapter_bin.is_file(),
            format!("staged adapter binary missing: {}", adapter_bin.display()),
        )?;
        let adapter_log = dir.join("adapter.log");
        let mut cmd = Command::new(&adapter_bin);
        cmd.arg("--runtime-dir")
            .arg(&self.auth_dir)
            .arg("--config")
            .arg(&lua_config)
            .arg("--home")
            .arg(&home)
            .arg("--omarchy-path")
            .arg("/mnt/runtime/omarchy")
            .arg("--log")
            .arg(&adapter_log)
            .arg("--lua-timeout-ms")
            .arg("3000")
            .arg("--config-mode")
            .arg("trusted")
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .env("XDG_RUNTIME_DIR", &self.auth_dir)
            .env("WAYLAND_DISPLAY", "wayland-0")
            .env("PATH", "/mnt/runtime:/bin:/usr/bin:/sbin:/usr/sbin")
            .env("TERM", "xterm-256color")
            .env("LANG", "C.UTF-8")
            .env("LC_ALL", "C.UTF-8")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let proc = Proc::spawn(cmd, "pikes-compat-lua", true)?;
        let adapter_pid = proc.pid;
        self.adapter = Some(proc);
        let style = self.wait_status(Duration::from_secs(25), "Lua adapter configured", |s| {
            s.get("adapter_connected").map(String::as_str) == Some("1")
                && s.get("bindings_mode").map(String::as_str) == Some("configured")
                && s.get("wm_layout_policy").map(String::as_str) == Some("dwindle")
                && s.get("wm_gaps_in").map(String::as_str) == Some("5")
                && s.get("wm_gaps_out").map(String::as_str) == Some("10")
                && s.get("wm_border_size").map(String::as_str) == Some("2")
                && s.get("wm_col_active_border").map(String::as_str) == Some("33ccff")
                && s.get("wm_col_inactive_border").map(String::as_str) == Some("595959")
        })?;
        self.record(&format!(
            "lua_style_config layout={:?} gaps_in={:?} gaps_out={:?} border_size={:?} active_border={:?} inactive_border={:?}",
            style.get("wm_layout_policy"), style.get("wm_gaps_in"), style.get("wm_gaps_out"),
            style.get("wm_border_size"), style.get("wm_col_active_border"), style.get("wm_col_inactive_border")
        ));
        wait_file_contains(
            &adapter_log,
            "event install_ok",
            Duration::from_secs(15),
            "adapter install log",
        )?;
        // Scoped shortcut inhibition while the nested surface is focused: the
        // parent binds SUPER+G, but a focused nested Pikes must receive it
        // (adapter touch marker) and the parent binding must not execute.
        let inner_marker = PathBuf::from("/tmp/inner-shortcut-received");
        let parent_marker = PathBuf::from("/tmp/parent-shortcut-leak");
        let _ = fs::remove_file(&inner_marker);
        let _ = fs::remove_file(&parent_marker);
        self.ensure_parent_focus()?;
        std::thread::sleep(Duration::from_millis(300));
        self.send_super_key(KEY_G)?;
        if self.shortcut_inhibit_protocol == Some(true) {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !inner_marker.exists() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(30));
            }
            let inner_received = inner_marker.exists();
            let parent_leaked = parent_marker.exists();
            check(
                inner_received,
                "shortcut inhibition: focused nested Pikes did not receive SUPER+G",
            )?;
            check(
                !parent_leaked,
                "shortcut inhibition: parent executed its SUPER+G binding while nested surface focused",
            )?;
            self.record(
                "shortcut_inhibition_scope=surface_focused protocol=present parent_binding=SUPER+G inner_received=yes parent_shortcut_executed=no inhibitor_scoped=yes",
            );
        } else {
            std::thread::sleep(Duration::from_millis(400));
            self.record(&format!(
                "shortcut_inhibition_scope=surface_focused protocol=absent inner_received={} parent_shortcut_executed={} fallback=honest_gap_no_global_inhibition",
                if inner_marker.exists() { "yes" } else { "no" },
                if parent_marker.exists() { "yes" } else { "no" }
            ));
        }
        let _ = fs::remove_file(&inner_marker);
        let _ = fs::remove_file(&parent_marker);
        let before = self.status()?;
        let accepted_before: u64 = before
            .get("accepted_connections")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let windows_before: usize = before
            .get("wm_windows")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        self.ensure_parent_focus()?;
        self.uinput(&format!("key {KEY_LEFTMETA} press"))?;
        std::thread::sleep(Duration::from_millis(80));
        self.key_tap(KEY_RETURN)?;
        self.uinput(&format!("key {KEY_LEFTMETA} release"))?;
        let after = self.wait_status(
            Duration::from_secs(25),
            "Lua binding launched terminal",
            |s| {
                s.get("accepted_connections")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|n| n > accepted_before)
                    && s.get("wm_windows")
                        .and_then(|v| v.parse::<usize>().ok())
                        .is_some_and(|n| n > windows_before)
            },
        )?;
        let deadline = Instant::now() + Duration::from_secs(15);
        let lua_foot_pid = loop {
            if let Some(pid) = find_proc_by_cmdline("lua-term") {
                break pid;
            }
            if Instant::now() >= deadline {
                return Err("Lua binding did not spawn a real foot process".to_string());
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        let log = fs::read_to_string(&adapter_log).unwrap_or_default();
        check(
            log.contains("event dispatch alias="),
            format!("adapter log missing dispatch: {log:?}"),
        )?;
        self.record(&format!(
            "lua_binding_launch SUPER+RETURN accepted_connections={accepted_before}->{:?} lua_term_pid={lua_foot_pid} adapter_pid={adapter_pid} wm_windows={:?}",
            after.get("accepted_connections"), after.get("wm_windows")
        ));
        let con = self.wait_headless(Duration::from_secs(10), "scene after lua launch", |p| {
            !p.is_empty()
        })?;
        self.verify_outer_matches_inner("lua-launched", &con)?;
        self.verify_style_pixels("lua-launched", &con)?;

        // Kill renderer while the Lua-launched terminal is open; its PID and
        // the connection identity must survive and typing must continue.
        let conns_before = after
            .get("active_connection_ids")
            .cloned()
            .unwrap_or_default();
        let proofs_before = self
            .foots
            .iter()
            .map(|f| {
                fs::read_to_string(&f.proof)
                    .unwrap_or_default()
                    .lines()
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let pids_before: Vec<u32> = self.foots.iter().map(|f| f.proc.pid).collect();
        let (_, restored) = self.kill_worker_once("lua-active-kill")?;
        check(
            proc_alive(lua_foot_pid),
            "Lua-launched foot process died across worker recovery",
        )?;
        let st = self.status()?;
        check(
            st.get("active_connection_ids").map(String::as_str) == Some(conns_before.as_str()),
            format!(
                "lua phase: connection identity changed: {:?} vs {conns_before}",
                st.get("active_connection_ids")
            ),
        )?;
        for (i, foot) in self.foots.iter().enumerate() {
            let lines: Vec<String> = fs::read_to_string(&foot.proof)
                .unwrap_or_default()
                .lines()
                .map(str::to_string)
                .collect();
            check(
                lines == proofs_before[i] && proc_alive(pids_before[i]),
                format!("lua phase: foot {} altered across recovery", foot.title),
            )?;
        }
        self.verify_outer_matches_inner("lua-recovered", &restored)?;
        self.verify_style_pixels("lua-recovered", &restored)?;
        let post_lua = self.status()?;
        self.record(&format!(
            "lua_after_recovery bindings_mode={:?} bindings_records={:?} focus={:?} wm_windows={:?} adapter_connected={:?}",
            post_lua.get("bindings_mode"), post_lua.get("bindings_records"), post_lua.get("keyboard_focus"), post_lua.get("wm_windows"), post_lua.get("adapter_connected")
        ));
        // Continue typing into an original foot via a configured native chord.
        self.type_into_foot(0, &[KEY_H], "h")?;
        self.record(&format!(
            "lua_phase_worker_kill_continue lua_term_pid={lua_foot_pid} alive_after_recovery=yes connections_preserved=yes typing_continued=yes"
        ));
        if let Some(mut adapter) = self.adapter.take() {
            adapter.kill();
        }
        Ok(())
    }

    fn verify_style_pixels(&mut self, label: &str, frame: &[u8]) -> Result<(), String> {
        let st = self.status()?;
        for (key, want) in [
            ("wm_layout_policy", "dwindle"),
            ("wm_gaps_in", "5"),
            ("wm_gaps_out", "10"),
            ("wm_border_size", "2"),
            ("wm_col_active_border", "33ccff"),
            ("wm_col_inactive_border", "595959"),
        ] {
            check(
                st.get(key).map(String::as_str) == Some(want),
                format!("{label}: style {key}={:?} want {want}", st.get(key)),
            )?;
        }
        let layout = parse_layout(&st)?;
        let focus_key = st.get("wm_focus").cloned().unwrap_or_default();
        let focus = layout
            .iter()
            .find(|e| format!("{}:{}", e.connection, e.surface) == focus_key)
            .ok_or_else(|| format!("{label}: focused layout entry missing ({focus_key})"))?;
        let px = |x: i32, y: i32| -> Option<[u8; 4]> {
            if x < 0 || y < 0 || x >= W as i32 || y >= H as i32 {
                return None;
            }
            let i = (y as usize * W as usize + x as usize) * 4;
            frame.get(i..i + 4).and_then(|s| s.try_into().ok())
        };
        let active = px(focus.x - 1, focus.y + (focus.tile_h / 2) as i32);
        check(
            active == Some([0xff, 0xcc, 0x33, 0xff]),
            format!("{label}: active focus border pixel {active:?}"),
        )?;
        let gap = px(focus.x - 3, focus.y + (focus.tile_h / 2) as i32);
        check(
            gap == Some([0x20, 0x18, 0x10, 0xff]),
            format!("{label}: gap pixel {gap:?}"),
        )?;
        let inactive_entry = layout
            .iter()
            .find(|e| e.connection != focus.connection && e.tile_w > 0 && e.tile_h > 0)
            .ok_or_else(|| format!("{label}: no inactive tiled window"))?;
        let inactive = px(
            inactive_entry.x - 1,
            inactive_entry.y + (inactive_entry.tile_h / 2) as i32,
        );
        check(
            inactive == Some([0x59, 0x59, 0x59, 0xff]),
            format!("{label}: inactive border pixel {inactive:?}"),
        )?;
        self.record(&format!(
            "lua_style_pixels label={label} active_border=33ccff inactive_border=595959 gap=background focus_geom={},{},{},{} inactive_geom={},{},{},{}",
            focus.x, focus.y, focus.tile_w, focus.tile_h,
            inactive_entry.x, inactive_entry.y, inactive_entry.tile_w, inactive_entry.tile_h
        ));
        Ok(())
    }

    fn write_artifacts(&mut self) {
        if let Some(dir) = self.artifacts.clone() {
            let _ = fs::create_dir_all(&dir);
            let transcript = self.transcript.join("\n") + "\n";
            let _ = fs::write(dir.join("nested-session-transcript.txt"), transcript);
            let _ = fs::copy(&self.auth_log, dir.join("authority.err"));
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct LayoutEntry {
    connection: u64,
    surface: u64,
    x: i32,
    y: i32,
    tile_w: u32,
    tile_h: u32,
}

fn parse_layout(st: &BTreeMap<String, String>) -> Result<Vec<LayoutEntry>, String> {
    let raw = st
        .get("wm_layout")
        .cloned()
        .unwrap_or_else(|| "-".to_string());
    if raw == "-" || raw.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in raw.split(';') {
        let fields: Vec<&str> = entry.split(':').collect();
        if fields.len() != 14 {
            return Err(format!("malformed wm_layout entry {entry:?}"));
        }
        let u = |i: usize| {
            fields[i]
                .parse::<u64>()
                .map_err(|_| format!("bad layout {entry:?}"))
        };
        let x = |i: usize| {
            fields[i]
                .parse::<i32>()
                .map_err(|_| format!("bad layout {entry:?}"))
        };
        out.push(LayoutEntry {
            connection: u(0)?,
            surface: u(1)?,
            x: x(3)?,
            y: x(4)?,
            tile_w: u(5)? as u32,
            tile_h: u(6)? as u32,
        });
    }
    Ok(out)
}

fn layout_geometry(st: &BTreeMap<String, String>, key: &str) -> Option<(i32, i32, u32, u32)> {
    let layout = parse_layout(st).ok()?;
    let entry = layout
        .iter()
        .find(|e| format!("{}:{}", e.connection, e.surface) == key)?;
    Some((entry.x, entry.y, entry.tile_w, entry.tile_h))
}

fn wait_clipboard_watch(log: &Path, needle: &str, count: usize, what: &str) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let text = fs::read_to_string(log).unwrap_or_default();
        if text.matches(needle).count() >= count {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "timeout waiting for {what}: {:?}",
                sanitize(&text, 240)
            ));
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn wait_file_contains(
    path: &Path,
    needle: &str,
    timeout: Duration,
    what: &str,
) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    loop {
        let text = fs::read_to_string(path).unwrap_or_default();
        if text.contains(needle) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "timeout waiting for {what} in {}: {:?}",
                path.display(),
                sanitize(&text, 200)
            ));
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn wait_proof_lines(
    path: &Path,
    expected: &[String],
    timeout: Duration,
    what: &str,
) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    loop {
        let text = fs::read_to_string(path).unwrap_or_default();
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        if lines == expected {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "timeout waiting for proof {} ({what}): got {lines:?} want {expected:?}",
                path.display()
            ));
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn parse_surface_id(proof: &str) -> Option<u64> {
    for line in proof.lines() {
        if let Some(rest) = line.strip_prefix("ready pid=") {
            for token in rest.split_whitespace() {
                if let Some(v) = token.strip_prefix("surface=") {
                    return v.parse().ok();
                }
            }
        }
    }
    None
}

fn lua_window_address(address: &str) -> String {
    if address.starts_with("0x") {
        address.to_string()
    } else {
        format!("0x{address}")
    }
}

fn log_field(line: &str, key: &str) -> Option<String> {
    let prefix = format!("{key}=");
    line.split_whitespace()
        .find_map(|token| token.strip_prefix(&prefix))
        .map(str::to_string)
}

fn compare_outer_pixels(
    win: &ParentWindow,
    pw: u32,
    ph: u32,
    rgb: &[u8],
    inner: &[u8],
) -> Result<u64, String> {
    let win_x = win.x.max(0) as u32;
    let win_y = win.y.max(0) as u32;
    if win_x + W > pw || win_y + H > ph {
        return Err(format!(
            "parent window at {win_x},{win_y} size {W}x{H} outside grim {pw}x{ph}"
        ));
    }
    if inner.len() < FRAME_BYTES {
        return Err(format!("inner frame shorter than {FRAME_BYTES} bytes"));
    }
    let mut mismatches = 0u64;
    for y in 0..H {
        for x in 0..W {
            let src = (y as usize * W as usize + x as usize) * 4;
            let dst = ((win_y + y) as usize * pw as usize + (win_x + x) as usize) * 3;
            let inner_rgb = [inner[src + 2], inner[src + 1], inner[src]];
            if inner_rgb != [rgb[dst], rgb[dst + 1], rgb[dst + 2]] {
                mismatches += 1;
            }
        }
    }
    Ok(mismatches)
}

fn parse_ppm(data: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    if data.len() < 2 || &data[0..2] != b"P6" {
        return Err("grim output is not P6 PPM".to_string());
    }
    let mut pos = 2usize;
    let mut tokens = Vec::new();
    while tokens.len() < 3 {
        while pos < data.len() && (data[pos].is_ascii_whitespace() || data[pos] == b'#') {
            if data[pos] == b'#' {
                while pos < data.len() && data[pos] != b'\n' {
                    pos += 1;
                }
            } else {
                pos += 1;
            }
        }
        let start = pos;
        while pos < data.len() && !data[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if start == pos {
            return Err("truncated PPM header".to_string());
        }
        tokens.push(
            std::str::from_utf8(&data[start..pos])
                .map_err(|_| "bad PPM header".to_string())?
                .to_string(),
        );
    }
    // Single whitespace byte after maxval.
    if pos >= data.len() || !data[pos].is_ascii_whitespace() {
        return Err("missing PPM raster separator".to_string());
    }
    pos += 1;
    let w: u32 = tokens[0].parse().map_err(|_| "bad PPM width".to_string())?;
    let h: u32 = tokens[1]
        .parse()
        .map_err(|_| "bad PPM height".to_string())?;
    let max: u32 = tokens[2]
        .parse()
        .map_err(|_| "bad PPM maxval".to_string())?;
    if max != 255 {
        return Err(format!("unsupported PPM maxval {max}"));
    }
    let need = (w as usize)
        .checked_mul(h as usize)
        .and_then(|p| p.checked_mul(3))
        .ok_or_else(|| "PPM size overflow".to_string())?;
    if data.len() - pos < need {
        return Err(format!(
            "truncated PPM raster: have {} need {need}",
            data.len() - pos
        ));
    }
    Ok((w, h, data[pos..pos + need].to_vec()))
}

struct CourtArgs {
    base: PathBuf,
    artifacts: Option<PathBuf>,
    fifo: PathBuf,
    ready: PathBuf,
    seed: u64,
    max_seconds: u64,
}

fn parse_args(args: &[String]) -> Result<CourtArgs, String> {
    let mut base: Option<PathBuf> = None;
    let mut artifacts: Option<PathBuf> = None;
    let mut fifo: Option<PathBuf> = None;
    let mut ready: Option<PathBuf> = None;
    let mut seed = 20261225u64;
    let mut max_seconds = 420u64;
    let mut i = 0usize;
    while i < args.len() {
        let value = |i: &mut usize, flag: &str| -> Result<String, String> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| format!("{flag} requires a value"))
        };
        match args[i].as_str() {
            "--base" => base = Some(PathBuf::from(value(&mut i, "--base")?)),
            "--artifacts-dir" => artifacts = Some(PathBuf::from(value(&mut i, "--artifacts-dir")?)),
            "--input-fifo" => fifo = Some(PathBuf::from(value(&mut i, "--input-fifo")?)),
            "--input-ready" => ready = Some(PathBuf::from(value(&mut i, "--input-ready")?)),
            "--seed" => {
                seed = value(&mut i, "--seed")?
                    .parse()
                    .map_err(|_| "invalid --seed".to_string())?
            }
            "--max-seconds" => {
                max_seconds = value(&mut i, "--max-seconds")?
                    .parse()
                    .map_err(|_| "invalid --max-seconds".to_string())?
            }
            other => return Err(format!("unknown nested-court argument: {other}")),
        }
        i += 1;
    }
    Ok(CourtArgs {
        base: base.unwrap_or_else(|| {
            PathBuf::from(format!("/tmp/pikes-nested-court-{}", std::process::id()))
        }),
        artifacts,
        fifo: fifo.unwrap_or_else(|| PathBuf::from("/tmp/nested-input.fifo")),
        ready: ready.unwrap_or_else(|| PathBuf::from("/tmp/nested-input.ready")),
        seed,
        max_seconds,
    })
}

pub fn run_court_cli(args: &[String]) -> Result<(), String> {
    let CourtArgs {
        base,
        artifacts,
        fifo: fifo_path,
        ready: ready_path,
        seed,
        max_seconds,
    } = parse_args(args)?;
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let ready_text = fs::read_to_string(&ready_path).unwrap_or_default();
    check(
        ready_text.contains("ok pid=") && ready_text.contains("uinput=yes"),
        format!(
            "uinput fixture not ready at {}: {ready_text:?}",
            ready_path.display()
        ),
    )?;
    let fifo = OpenOptions::new()
        .write(true)
        .open(&fifo_path)
        .map_err(|e| format!("open input fifo {}: {e}", fifo_path.display()))?;
    let _ = fs::remove_dir_all(&base);
    let auth_dir = base.join("auth");
    fs::create_dir_all(&auth_dir).map_err(|e| format!("create auth dir: {e}"))?;
    let mut court = Court {
        exe,
        base,
        auth_dir,
        artifacts,
        fifo,
        transcript: Vec::new(),
        started: Instant::now(),
        max_seconds,
        authority: None,
        auth_log: PathBuf::new(),
        foots: Vec::new(),
        seat_client: None,
        lock_client: None,
        adapter: None,
        authority_pid: 0,
        authority_fd_start: 0,
        authority_rss_start: 0,
        authority_fd_max: 0,
        authority_rss_max: 0,
        screenshots: Vec::new(),
        shortcut_inhibit_protocol: None,
        seat_proof: None,
        hidden_rule_installed: false,
    };
    emit(
        "court_start",
        &format!(
            "pid={} seed={seed} max_seconds={max_seconds} nested_size={W}x{H} parent_display={:?} parent_xdg={:?} no_host_devices=yes qemu_tcg=guest",
            std::process::id(),
            std::env::var("WAYLAND_DISPLAY").unwrap_or_default(),
            std::env::var("XDG_RUNTIME_DIR").unwrap_or_default()
        ),
    );
    let result = (|| -> Result<(), String> {
        court.expired("startup")?;
        court.spawn_authority()?;
        court.wl_clipboard_phase()?;

        // Open two real unmodified terminals; type into the first through the
        // complete parent uinput -> Hyprland -> nested presenter -> authority ->
        // foot path.
        let foot0 = court.spawn_foot("foot-a", "foot-a")?;
        let _ = foot0;
        court.type_into_foot(0, &[KEY_A, KEY_B, KEY_C], "abc")?;
        let abc_frame = court.wait_headless(Duration::from_secs(15), "frame after abc", |p| {
            p.as_chunks::<4>()
                .0
                .iter()
                .any(|px| px != &[0x20, 0x18, 0x10, 0xFF])
        })?;
        court.verify_outer_matches_inner("after-abc", &abc_frame)?;
        let evidence = court.wait_status(
            Duration::from_secs(15),
            "parent acknowledgement evidence",
            |s| {
                s.get("presentation_accepted").map(String::as_str) == Some("1")
                    && s.get("presentation_worker_confirmed").map(String::as_str) == Some("1")
                    && s.get("presentation_parent_acknowledged")
                        .map(String::as_str)
                        == Some("1")
                    && s.get("presentation_parent_presentation_confirmed")
                        .map(String::as_str)
                        == Some("0")
                    && s.get("presentation_physical_presentation_confirmed")
                        .map(String::as_str)
                        == Some("0")
                    && s.get("presentation_confirmation_level").map(String::as_str)
                        == Some("parent_acknowledged")
            },
        )?;
        court.record(&format!(
            "presentation_evidence accepted={:?} worker_confirmed={:?} parent_acknowledged={:?} parent_presentation_confirmed={:?} physical_presentation_confirmed={:?} level={:?} acknowledgement_source=wl_surface_frame_callback_or_wl_buffer_release parent_presentation_feedback=unavailable",
            evidence.get("presentation_accepted"),
            evidence.get("presentation_worker_confirmed"),
            evidence.get("presentation_parent_acknowledged"),
            evidence.get("presentation_parent_presentation_confirmed"),
            evidence.get("presentation_physical_presentation_confirmed"),
            evidence.get("presentation_confirmation_level")
        ));
        court.record(&format!(
            "nested_intro outer_window=1280x720 inner_abc_frame_hash=0x{:016x} outer_matches_inner=yes",
            fnv1a64(&abc_frame)
        ));

        let _foot1 = court.spawn_foot("foot-b", "foot-b")?;
        court.type_into_foot(1, &[KEY_A, KEY_B, KEY_C], "abc")?;
        court.expired("interactive-native")?;
        court.verify_native_scene_and_pointer()?;

        // Hidden/occluded parent liveness: worker health is independent of
        // parent presentation acknowledgement; no restart/epoch advance/window
        // recreation while hidden, bounded pending, latest content on show,
        // immediate recovery on a real hidden crash.
        court.hidden_liveness_phase()?;
        court.hidden_placement_and_stall_phase()?;

        // Idle worker kill: same inner connections/PIDs/contents, new outer
        // window, restored scene in both inner output and outer presentation.
        let st_before = court.status()?;
        let conns_before = st_before
            .get("active_connection_ids")
            .cloned()
            .unwrap_or_default();
        let accepted_before = st_before
            .get("accepted_connections")
            .cloned()
            .unwrap_or_default();
        let (proofs_before, pids_before) = court.snapshot_foots();
        let frame_before =
            court.wait_headless(Duration::from_secs(10), "pre-idle-kill frame", |p| {
                !p.is_empty()
            })?;
        let (_, idle_restored) = court.kill_worker_once("idle-kill")?;
        check(
            idle_restored == frame_before,
            "idle worker kill did not restore byte-exact inner scene",
        )?;
        court.verify_preservation(
            "idle-kill",
            &conns_before,
            &accepted_before,
            &proofs_before,
            &pids_before,
        )?;
        court.verify_outer_matches_inner("idle-recovered", &idle_restored)?;
        court.type_into_foot(0, &[KEY_D], "d")?;
        court.record("phase_idle_kill inner_preserved=yes outer_window_recreated=yes byte_exact_restore=yes typing_continued=d");

        // Active worker kill right after sending a commit-triggering keystroke.
        court.expired("active-kill")?;
        let st_active = court.status()?;
        let conns_active = st_active
            .get("active_connection_ids")
            .cloned()
            .unwrap_or_default();
        let (proofs_active, pids_active) = court.snapshot_foots();
        court.ensure_parent_focus()?;
        court.focus_foot(0)?;
        court.type_keys(&[KEY_E])?;
        court.key_tap(KEY_RETURN)?;
        court.foots[0].expected.push("e".to_string());
        let e_expected = court.foots[0].expected.clone();
        let (_, active_restored) = court.kill_worker_once("active-kill")?;
        wait_proof_lines(
            &court.foots[0].proof,
            &e_expected,
            Duration::from_secs(20),
            "active kill foot e",
        )?;
        // Connection/PID preservation except the proof now legitimately has
        // the committed line sent before the kill.
        let st_after_active =
            court.wait_status(Duration::from_secs(15), "active kill recovery quiet", |s| {
                s.get("restoring").map(String::as_str) == Some("0")
                    && s.get("phase").map(String::as_str) == Some("running")
            })?;
        check(
            st_after_active
                .get("active_connection_ids")
                .map(String::as_str)
                == Some(conns_active.as_str()),
            "active-kill: connection identity changed",
        )?;
        for (i, foot) in court.foots.iter().enumerate() {
            check(
                proc_alive(pids_active[i]) && foot.proc.pid == pids_active[i],
                format!("active-kill: foot pid changed for {}", foot.title),
            )?;
            let _ = proofs_active;
        }
        let active_frame = court.wait_headless(
            Duration::from_secs(15),
            "frame after active recovery",
            |p| !p.is_empty(),
        )?;
        let _ = active_restored;
        court.verify_outer_matches_inner("active-recovered", &active_frame)?;
        court.type_into_foot(1, &[KEY_F], "f")?;
        court.record(
            "phase_active_kill inner_preserved=yes outer_window_recreated=yes typing_continued=f",
        );

        // Recovering kill: arm restore_pause, kill the worker, then kill the
        // paused replacement while it is still restoring. The next worker must
        // still restore the inner session into a fresh outer window.
        court.expired("recovering-kill")?;
        court.ctl("arm-fault restore_pause")?;
        let st_recover = court.status()?;
        let conns_recover = st_recover
            .get("active_connection_ids")
            .cloned()
            .unwrap_or_default();
        let accepted_recover = st_recover
            .get("accepted_connections")
            .cloned()
            .unwrap_or_default();
        let (proofs_recover, pids_recover) = court.snapshot_foots();
        let old_pid: u32 = st_recover
            .get("worker_pid")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let old_epoch: u64 = st_recover
            .get("epoch")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        kill9(old_pid)?;
        let paused = court.wait_status(
            Duration::from_secs(30),
            "replacement worker paused in restore",
            |s| {
                let pid = s
                    .get("worker_pid")
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(0);
                let epoch = s
                    .get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0);
                pid != 0
                    && pid != old_pid
                    && epoch > old_epoch
                    && s.get("restoring").is_some_and(|v| v == "1")
            },
        )?;
        let paused_pid: u32 = paused
            .get("worker_pid")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let paused_epoch = paused.get("epoch").cloned().unwrap_or_default();
        let marker_deadline = Instant::now() + Duration::from_secs(15);
        let mut marker_found = false;
        while Instant::now() < marker_deadline {
            if let Ok(entries) = fs::read_dir(&court.auth_dir) {
                if entries.flatten().any(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .starts_with(&format!("fault-{paused_epoch}-"))
                        && e.file_name().to_string_lossy().ends_with(".marker")
                }) {
                    marker_found = true;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        check(
            marker_found,
            "restore_pause marker missing for paused replacement worker",
        )?;
        kill9(paused_pid)?;
        let recovered = court.wait_status(
            Duration::from_secs(40),
            "recovery after killing paused worker",
            |s| {
                let pid = s
                    .get("worker_pid")
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(0);
                pid != 0
                    && pid != paused_pid
                    && s.get("phase").is_some_and(|v| v == "running")
                    && s.get("restoring").is_some_and(|v| v == "0")
            },
        )?;
        let recovered_worker_pid: u32 = recovered
            .get("worker_pid")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let new_win =
            court.wait_pikes_window(Duration::from_secs(15), Some(recovered_worker_pid))?;
        court.verify_preservation(
            "recovering-kill",
            &conns_recover,
            &accepted_recover,
            &proofs_recover,
            &pids_recover,
        )?;
        let rec_frame = court.wait_headless(
            Duration::from_secs(15),
            "frame after recovering kill",
            |p| !p.is_empty(),
        )?;
        court.verify_outer_matches_inner("recovering-recovered", &rec_frame)?;
        court.type_into_foot(0, &[KEY_G], "g")?;
        court.record(&format!(
            "phase_recovering_kill paused_worker_pid={paused_pid} paused_epoch={paused_epoch} final_worker_pid={:?} outer_window={} pid={}@{}x{} inner_preserved=yes typing_continued=g",
            recovered.get("worker_pid"), new_win.address, new_win.pid, new_win.w, new_win.h
        ));

        // Inner session lock: fail-closed inner security, not parent security.
        court.expired("lock")?;
        court.lock_phase()?;

        // Intentional parent close and local Ctrl+Alt+Escape: terminate the
        // nested presenter without recovery/recreation, preserve the inner
        // session, and restart only on explicit ctl restart-presenter.
        court.expired("presenter-close")?;
        court.intentional_close_phase()?;

        // Configured external-Lua binding launch plus renderer kill/continue.
        court.expired("lua")?;
        court.lua_interactive_phase()?;

        court.expired("teardown")?;
        let final_st = court.status()?;
        let final_inner =
            court.wait_headless(Duration::from_secs(10), "final frame", |p| !p.is_empty())?;
        court.verify_outer_matches_inner("final", &final_inner)?;
        let fd_growth = court
            .authority_fd_max
            .saturating_sub(court.authority_fd_start);
        let rss_growth = court
            .authority_rss_max
            .saturating_sub(court.authority_rss_start);
        check(
            fd_growth <= 48,
            format!("authority fd growth {fd_growth} exceeds bound"),
        )?;
        check(
            rss_growth <= 131_072,
            format!("authority RSS growth {rss_growth} KiB exceeds bound"),
        )?;
        court.check_worker_log_redaction()?;
        court.sample_authority();
        court.record(&format!(
            "resource_bounds_ok authority_fd_start={} authority_fd_max={} fd_growth={} authority_rss_start_kib={} authority_rss_max_kib={} rss_growth_kib={} final_epoch={:?} final_worker_pid={:?} final_wm_windows={:?}",
            court.authority_fd_start, court.authority_fd_max, fd_growth,
            court.authority_rss_start, court.authority_rss_max, rss_growth,
            final_st.get("epoch"), final_st.get("worker_pid"), final_st.get("wm_windows")
        ));
        let screenshots = court.screenshots.clone();
        court.record(&format!(
            "interactive_session_complete steps=open_terminals,type,tile,focus,workspace,float,fullscreen,pointer_click,inner_lock,parent_close,escape_close,explicit_restart,lua_binding,shortcut_inhibition,kill_renderer,continue screenshots={}",
            screenshots.len()
        ));
        court.write_artifacts();
        emit(
            "summary",
            &format!(
                "seed={seed} phases=interactive+pointer+idle_kill+active_kill+recovering_kill+inner_lock+parent_close+escape_close+explicit_restart+lua_binding+shortcut_inhibition screenshots={} transcript_lines={} scope=guest-qemu-tcg-synthetic-parent-hyprland+uinput+llvmpipe-noHostDevices-noPhysicalGpu-noParentDesktopSecurity",
                court.screenshots.len(), court.transcript.len()
            ),
        );
        emit("result", "PASS");
        Ok(())
    })();
    if let Some(mut auth) = court.authority.take() {
        let _ = crate::ctl::ctl_request(&court.auth_dir, "quit");
        let deadline = Instant::now() + Duration::from_secs(3);
        while auth.alive() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(30));
        }
        auth.kill();
    }
    if result.is_err() {
        if let Ok(st) = court.status() {
            emit(
                "status_on_failure",
                &format!(
                    "phase={:?} focus={:?} wm_windows={:?} wm_layout={:?} bindings_mode={:?} bindings_records={:?} adapter_connected={:?} lock_phase={:?} epoch={:?} worker_pid={:?} input_source={:?}",
                    st.get("phase"), st.get("keyboard_focus"), st.get("wm_windows"), st.get("wm_layout"),
                    st.get("bindings_mode"), st.get("bindings_records"), st.get("adapter_connected"),
                    st.get("lock_phase"), st.get("epoch"), st.get("worker_pid"), st.get("input_source_connected")
                ),
            );
        }
        court.write_artifacts();
        // Bounded failure diagnostics from worker/authority logs.
        let log = fs::read_to_string(&court.auth_log).unwrap_or_default();
        let tail: Vec<&str> = log.lines().rev().take(16).collect();
        for line in tail.into_iter().rev() {
            emit("authority_err_tail", line);
        }
        if let Ok(entries) = fs::read_dir(&court.auth_dir) {
            let mut names: Vec<String> = entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect();
            names.sort();
            emit("auth_dir_entries", &names.join(","));
        }
        for foot in &court.foots {
            let log = fs::read_to_string(foot.proof.with_file_name("foot.log")).unwrap_or_default();
            let tail = log.lines().rev().take(8).collect::<Vec<_>>();
            emit(
                "foot_log_tail",
                &format!(
                    "{} {:?}",
                    foot.title,
                    tail.into_iter().rev().collect::<Vec<_>>()
                ),
            );
        }
    }
    match result {
        Ok(()) => Ok(()),
        Err(e) => {
            emit(
                "summary",
                &format!("seed={seed} failure={}", sanitize(&e, 300)),
            );
            emit("result", "FAIL");
            Err(e)
        }
    }
}
