//! Guest-only bounded nested agent-desktop comparison coordinator
//! (`nested-bench`, feature `nested-court`).
//!
//! Runs inside the disposable QEMU TCG guest against the same pinned parent
//! Hyprland 0.57.2 session that drives the nested presenter court. It first
//! probes whether an unmodified pinned `/usr/bin/Hyprland` can run as a second
//! nested desktop inside the parent (Omarchy agent-desktop style private-bus
//! minimal Lua config), then measures a nested Pikes desktop (authority +
//! replaceable nested presenter worker) against a nested Hyprland desktop
//! sequentially in the same parent/uinput/llvmpipe environment. One real
//! unmodified `foot` terminal inside each candidate runs the same proof-marker
//! script.
//!
//! All evidence is guest-local and synthetic: QEMU TCG + llvmpipe, no host
//! device, physical GPU/DRM, physical input or native-hardware performance is
//! used or claimed. If the nested Hyprland reference cannot start in the TCG
//! guest the exact bounded logs/reason are recorded and the nested Pikes
//! baseline still runs; comparison numbers are NOT RUN in that case.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::core::control::{
    parse_json, validate_response_envelope, ControlCommand, InputAction, InspectTarget, JsonValue,
};

const PREFIX: &str = "PIKES-NESTED-BENCH";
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
const KEY_I: u16 = 23;
const KEY_J: u16 = 36;
const KEY_K: u16 = 37;
const KEY_L: u16 = 38;
const KEY_RETURN: u16 = 28;
const IDLE_INTERVAL_MS: u64 = 2000;
const HIDDEN_DWELL_MS: u64 = 2400;
const SETTLE_MS: u64 = 500;
const MAX_TREE_PIDS: usize = 64;
const NESTED_RUN: &str = "/tmp/nested-run";
const NON_CLAIMS: &str = "QEMU_TCG_llvmpipe_guest_synthetic_only_not_native_performance;repeated_paired_trials_same_single_guest_not_hardware;one_unmodified_foot_inner_workload_no_browser_chromium_not_staged;no_physical_GPU_DRM_scanout_input_seat_login;no_Omarchy_shell_or_adapter_in_either_candidate;no_model_token_or_would_be_screenshot_metrics;parent_Hyprland_0.57.2_pinned_reference;Hyprland_inner_input_api_and_recovery_differences_labeled_not_apples_to_apples";
const DEFAULT_TRIALS: u64 = 10;
const MAX_TRIALS: u64 = 64;
const STATS_METHOD: &str = "median=average_of_middle_two_for_even_n;p95=nearest_rank_ceil_0.95n;sd=population_divisor_n;primary_ratio=ratio_of_medians;paired_ratio=per_trial_ratio_when_hyprland_gt_0_median_min_max;zero_denominator=NOT_RUN_denominator_zero";
const TRIAL_CORE_KEYS: &[&str] = &[
    "pikes_startup_total_ms",
    "hyprland_startup_total_ms",
    "pikes_startup_outer_ms",
    "hyprland_startup_outer_ms",
    "pikes_startup_peak_rss_kib",
    "pikes_startup_peak_pss_kib",
    "hyprland_startup_peak_rss_kib",
    "hyprland_startup_peak_pss_kib",
    "pikes_visible_total_rss_kib",
    "hyprland_visible_total_rss_kib",
    "pikes_visible_total_pss_kib",
    "hyprland_visible_total_pss_kib",
    "pikes_visible_compositor_rss_kib",
    "hyprland_visible_compositor_rss_kib",
    "pikes_visible_compositor_pss_kib",
    "hyprland_visible_compositor_pss_kib",
    "pikes_visible_idle_cpu_ms",
    "hyprland_visible_idle_cpu_ms",
    "pikes_visible_uinput_task_ms",
    "hyprland_visible_uinput_task_ms",
    "pikes_visible_uinput_task_ok",
    "pikes_visible_control_task_ok",
    "pikes_hidden_total_rss_kib",
    "hyprland_hidden_total_rss_kib",
    "pikes_hidden_total_pss_kib",
    "hyprland_hidden_total_pss_kib",
    "pikes_hidden_compositor_rss_kib",
    "hyprland_hidden_compositor_rss_kib",
    "pikes_hidden_compositor_pss_kib",
    "hyprland_hidden_compositor_pss_kib",
    "pikes_hidden_idle_cpu_ms",
    "hyprland_hidden_idle_cpu_ms",
    "pikes_hidden_task_ok",
    "pikes_hidden_task_ms",
    "hyprland_hidden_task",
    "pikes_hidden_stable",
    "pikes_wrong_target_rejected",
    "pikes_recovery_status",
    "pikes_recovery_latest_inner_restored_byte_exact",
    "pikes_recovery_inner_connection_preserved",
    "pikes_recovery_hidden_placement_preserved",
    "hyprland_hidden_focus_unchanged",
    "hyprland_hidden_focus_stolen",
    "hyprland_recovery",
];
const COMPARISON_METRICS: &[(&str, &str, &str, &str)] = &[
    (
        "startup_total",
        "pikes_startup_total_ms",
        "hyprland_startup_total_ms",
        "lower_ms",
    ),
    (
        "startup_outer",
        "pikes_startup_outer_ms",
        "hyprland_startup_outer_ms",
        "lower_ms",
    ),
    (
        "visible_startup_peak_pss",
        "pikes_startup_peak_pss_kib",
        "hyprland_startup_peak_pss_kib",
        "lower_kib",
    ),
    (
        "visible_total_rss",
        "pikes_visible_total_rss_kib",
        "hyprland_visible_total_rss_kib",
        "lower_kib",
    ),
    (
        "visible_total_pss",
        "pikes_visible_total_pss_kib",
        "hyprland_visible_total_pss_kib",
        "lower_kib",
    ),
    (
        "visible_compositor_rss",
        "pikes_visible_compositor_rss_kib",
        "hyprland_visible_compositor_rss_kib",
        "lower_kib",
    ),
    (
        "visible_compositor_pss",
        "pikes_visible_compositor_pss_kib",
        "hyprland_visible_compositor_pss_kib",
        "lower_kib",
    ),
    (
        "visible_idle_cpu_ms",
        "pikes_visible_idle_cpu_ms",
        "hyprland_visible_idle_cpu_ms",
        "lower_ms",
    ),
    (
        "visible_uinput_task_ms",
        "pikes_visible_uinput_task_ms",
        "hyprland_visible_uinput_task_ms",
        "lower_ms",
    ),
    (
        "hidden_total_rss",
        "pikes_hidden_total_rss_kib",
        "hyprland_hidden_total_rss_kib",
        "lower_kib",
    ),
    (
        "hidden_total_pss",
        "pikes_hidden_total_pss_kib",
        "hyprland_hidden_total_pss_kib",
        "lower_kib",
    ),
    (
        "hidden_compositor_rss",
        "pikes_hidden_compositor_rss_kib",
        "hyprland_hidden_compositor_rss_kib",
        "lower_kib",
    ),
    (
        "hidden_compositor_pss",
        "pikes_hidden_compositor_pss_kib",
        "hyprland_hidden_compositor_pss_kib",
        "lower_kib",
    ),
    (
        "hidden_idle_cpu_ms",
        "pikes_hidden_idle_cpu_ms",
        "hyprland_hidden_idle_cpu_ms",
        "lower_ms",
    ),
];
const CAPABILITY_CHECKS: &[(&str, &str)] = &[
    ("pikes_visible_uinput_task_ok", "yes"),
    ("pikes_visible_control_task_ok", "yes"),
    ("pikes_hidden_task_ok", "yes"),
    ("pikes_hidden_stable", "yes"),
    ("pikes_hidden_task_parent_focus_unchanged", "yes"),
    ("pikes_wrong_target_rejected", "yes"),
    ("pikes_wrong_target_wrong_window_delivery", "no"),
    ("pikes_wrong_target_proof_unchanged", "yes"),
    ("pikes_recovery_status", "PASS"),
    ("pikes_recovery_latest_inner_restored_byte_exact", "yes"),
    ("pikes_recovery_inner_connection_preserved", "yes"),
    ("pikes_recovery_no_client_reconnect", "yes"),
    ("pikes_recovery_hidden_placement_preserved", "yes"),
    ("hyprland_visible_uinput_task_ok", "yes"),
    ("hyprland_hidden_focus_unchanged", "yes"),
    ("hyprland_hidden_focus_stolen", "no"),
    ("hyprland_hidden_task_parent_focus_unchanged", "yes"),
    ("hyprland_hidden_alive", "yes"),
    ("hyprland_hidden_foot_alive", "yes"),
    ("hyprland_hidden_rule_installed", "yes"),
    ("hyprland_recovery_outer_window_gone", "yes"),
    ("hyprland_recovery_inner_session_lost", "yes"),
];

fn emit(key: &str, value: &str) {
    println!("{PREFIX}: {key}={}", sanitize(value, 900));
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

#[derive(Clone, Debug)]
struct StatSet {
    n: usize,
    min: f64,
    max: f64,
    mean: f64,
    median: f64,
    p95: f64,
    sd: f64,
}

fn compute_stats(values: &[f64]) -> Option<StatSet> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = sorted.len();
    let sum: f64 = sorted.iter().sum();
    let mean = sum / n as f64;
    let variance = sorted
        .iter()
        .map(|v| {
            let d = v - mean;
            d * d
        })
        .sum::<f64>()
        / n as f64;
    let median = if n % 2 == 1 {
        sorted[n / 2]
    } else {
        (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0
    };
    let rank = (95usize.saturating_mul(n)).div_ceil(100).max(1);
    let p95 = sorted[rank.min(n) - 1];
    Some(StatSet {
        n,
        min: sorted[0],
        max: sorted[n - 1],
        mean,
        median,
        p95,
        sd: variance.sqrt(),
    })
}

fn fmt_num(value: f64) -> String {
    if !value.is_finite() {
        return "NOT_RUN".to_string();
    }
    let rounded = value.round();
    if (value - rounded).abs() < 0.0005 {
        if rounded == 0.0 {
            "0".to_string()
        } else {
            format!("{rounded:.0}")
        }
    } else {
        format!("{value:.3}")
    }
}

#[derive(Clone, Debug)]
struct TrialRecord {
    index: usize,
    order: String,
    reference_status: String,
    pikes_status: String,
    pikes_error: String,
    metrics: BTreeMap<String, String>,
}

fn trial_u64(record: &TrialRecord, key: &str) -> Option<u64> {
    record
        .metrics
        .get(key)
        .and_then(|v| v.trim().parse::<u64>().ok())
}

fn sh_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn lua_quote(value: &str) -> String {
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            _ if c.is_control() => out.push(' '),
            other => out.push(other),
        }
    }
    out.push('"');
    out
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

fn send_signal(pid: u32, signal: i32) {
    if pid == 0 || pid == std::process::id() {
        return;
    }
    // SAFETY: signal on a validated positive pid different from this process.
    let _ = unsafe { libc::kill(pid as i32, signal) };
}

fn kill9(pid: u32) -> Result<(), String> {
    if pid == 0 {
        return Err("refusing to signal pid 0".to_string());
    }
    // SAFETY: signal on a validated positive pid.
    let rc = unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    if rc != 0 {
        let e = io::Error::last_os_error();
        if e.raw_os_error() == Some(libc::ESRCH) {
            return Ok(());
        }
        return Err(format!("kill -9 pid {pid}: {e}"));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Bounded /proc tree and memory/CPU sampling
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct ProcEntry {
    pid: u32,
    ppid: u32,
    ticks: u64,
    rss_kib: u64,
    pss_kib: u64,
    cmdline: String,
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

fn proc_pss_kib(pid: u32) -> u64 {
    let rollup = fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).unwrap_or_default();
    for line in rollup.lines() {
        if let Some(rest) = line.strip_prefix("Pss:") {
            if let Some(value) = rest.split_whitespace().next() {
                if let Ok(kb) = value.parse::<u64>() {
                    return kb;
                }
            }
        }
    }
    0
}

fn proc_cmdline(pid: u32) -> String {
    fs::read(format!("/proc/{pid}/cmdline"))
        .map(|b| String::from_utf8_lossy(&b).replace('\0', " "))
        .unwrap_or_default()
}

fn scan_procs() -> Vec<ProcEntry> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return out;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        let Some(close) = stat.rfind(')') else {
            continue;
        };
        let fields: Vec<&str> = stat[close + 1..].split_whitespace().collect();
        let Some(ppid) = fields.get(1).and_then(|v| v.parse::<u32>().ok()) else {
            continue;
        };
        let utime = fields
            .get(11)
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        let stime = fields
            .get(12)
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        out.push(ProcEntry {
            pid,
            ppid,
            ticks: utime.saturating_add(stime),
            rss_kib: proc_rss_kib(pid),
            pss_kib: proc_pss_kib(pid),
            cmdline: proc_cmdline(pid),
        });
        if out.len() >= 512 {
            break;
        }
    }
    out.sort_by_key(|p| p.pid);
    out
}

fn collect_tree_pids(procs: &[ProcEntry], roots: &[u32]) -> Vec<u32> {
    let mut seen = BTreeSet::new();
    let mut queue: Vec<u32> = roots.iter().copied().filter(|p| *p != 0).collect();
    let self_pid = std::process::id();
    while let Some(pid) = queue.pop() {
        if pid == self_pid || !seen.insert(pid) || seen.len() >= MAX_TREE_PIDS {
            continue;
        }
        for entry in procs {
            if entry.ppid == pid && !seen.contains(&entry.pid) {
                queue.push(entry.pid);
            }
        }
    }
    seen.into_iter().collect()
}

fn find_foot_pid(needle: &str) -> Option<u32> {
    let self_pid = std::process::id();
    for entry in scan_procs() {
        if entry.pid == self_pid || !entry.cmdline.contains(needle) {
            continue;
        }
        let first = entry.cmdline.split_whitespace().next().unwrap_or("");
        if first.ends_with("/foot") || first == "foot" {
            return Some(entry.pid);
        }
    }
    None
}

fn scan_ppids() -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return out;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        let Some(close) = stat.rfind(')') else {
            continue;
        };
        let fields: Vec<&str> = stat[close + 1..].split_whitespace().collect();
        if let Some(ppid) = fields.get(1).and_then(|v| v.parse::<u32>().ok()) {
            out.push((pid, ppid));
        }
        if out.len() >= 512 {
            break;
        }
    }
    out
}

fn kill_tree(root: u32) {
    if root == 0 || root == std::process::id() {
        return;
    }
    let ppids = scan_ppids();
    let self_pid = std::process::id();
    let mut seen = BTreeSet::new();
    let mut queue = vec![root];
    while let Some(pid) = queue.pop() {
        if pid == self_pid || !seen.insert(pid) || seen.len() >= MAX_TREE_PIDS {
            continue;
        }
        for (child, ppid) in &ppids {
            if *ppid == pid && !seen.contains(child) {
                queue.push(*child);
            }
        }
    }
    for pid in seen.iter().rev() {
        send_signal(*pid, libc::SIGKILL);
    }
    send_signal(root, libc::SIGKILL);
}

#[derive(Clone, Debug, Default)]
struct TreeSample {
    pids: Vec<u32>,
    rss_kib: u64,
    pss_kib: u64,
    ticks: u64,
}

fn tree_sample(roots: &[u32]) -> TreeSample {
    let procs = scan_procs();
    let pids = collect_tree_pids(&procs, roots);
    let mut out = TreeSample {
        pids: pids.clone(),
        ..TreeSample::default()
    };
    for pid in pids {
        if let Some(entry) = procs.iter().find(|p| p.pid == pid) {
            out.rss_kib = out.rss_kib.saturating_add(entry.rss_kib);
            out.pss_kib = out.pss_kib.saturating_add(entry.pss_kib);
            out.ticks = out.ticks.saturating_add(entry.ticks);
        }
    }
    out
}

fn tree_sample_excluding(roots: &[u32], exclude: &[u32]) -> TreeSample {
    let procs = scan_procs();
    let pids = collect_tree_pids(&procs, roots);
    let excluded: BTreeSet<u32> = collect_tree_pids(&procs, exclude).into_iter().collect();
    let kept: Vec<u32> = pids.into_iter().filter(|p| !excluded.contains(p)).collect();
    let mut out = TreeSample {
        pids: kept.clone(),
        ..TreeSample::default()
    };
    for pid in kept {
        if let Some(entry) = procs.iter().find(|p| p.pid == pid) {
            out.rss_kib = out.rss_kib.saturating_add(entry.rss_kib);
            out.pss_kib = out.pss_kib.saturating_add(entry.pss_kib);
            out.ticks = out.ticks.saturating_add(entry.ticks);
        }
    }
    out
}

fn pid_list(pids: &[u32]) -> String {
    pids.iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

// ---------------------------------------------------------------------------
// Process wrapper with drop cleanup
// ---------------------------------------------------------------------------

struct Proc {
    child: Child,
    pid: u32,
}

impl Proc {
    fn spawn(mut cmd: Command, name: &str) -> Result<Self, String> {
        cmd.stdin(Stdio::null());
        let child = cmd.spawn().map_err(|e| format!("spawn {name}: {e}"))?;
        let pid = child.id();
        Ok(Self { child, pid })
    }

    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn kill(&mut self) {
        kill_tree(self.pid);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        kill_tree(self.pid);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// ---------------------------------------------------------------------------
// Parent Hyprland client/workspace helpers (JSON)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct ParentWindowInfo {
    address: String,
    class: String,
    initial_class: String,
    title: String,
    pid: u32,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    workspace: u32,
    mapped: bool,
}

#[derive(Clone, Debug)]
struct ActiveWindow {
    address: String,
    class: String,
    title: String,
    pid: u32,
}

fn j_u64(value: &JsonValue, name: &str) -> u64 {
    value
        .field(name)
        .and_then(|v| v.as_u64().or_else(|| v.as_i64().map(|n| n.max(0) as u64)))
        .unwrap_or(0)
}

fn j_str<'a>(value: &'a JsonValue, name: &str) -> &'a str {
    value.field(name).and_then(JsonValue::as_str).unwrap_or("")
}

fn j_bool(value: &JsonValue, name: &str) -> bool {
    value
        .field(name)
        .and_then(JsonValue::as_bool)
        .unwrap_or(false)
}

fn j_pair(value: &JsonValue, name: &str) -> (i64, i64) {
    let Some(arr) = value.field(name).and_then(JsonValue::as_array) else {
        return (0, 0);
    };
    let first = arr
        .first()
        .and_then(|v| v.as_i64().or_else(|| v.as_u64().map(|n| n as i64)))
        .unwrap_or(0);
    let second = arr
        .get(1)
        .and_then(|v| v.as_i64().or_else(|| v.as_u64().map(|n| n as i64)))
        .unwrap_or(0);
    (first, second)
}

fn lua_window_address(address: &str) -> String {
    if address.starts_with("0x") {
        address.to_string()
    } else {
        format!("0x{address}")
    }
}

fn norm_address(address: &str) -> String {
    address.trim().trim_start_matches("0x").to_ascii_lowercase()
}

fn format_new_parent_clients(clients: &[ParentWindowInfo], baseline: &BTreeSet<String>) -> String {
    let mut parts = Vec::new();
    for w in clients {
        if baseline.contains(&norm_address(&w.address)) {
            continue;
        }
        parts.push(format!(
            "address={} class={:?} initial_class={:?} title={:?} pid={} geometry={}x{}@{},{} workspace={} mapped={}",
            w.address,
            w.class,
            w.initial_class,
            w.title,
            w.pid,
            w.w,
            w.h,
            w.x,
            w.y,
            w.workspace,
            w.mapped
        ));
        if parts.len() >= 4 {
            break;
        }
    }
    if parts.is_empty() {
        "none".to_string()
    } else {
        parts.join("; ")
    }
}

struct FootFixture {
    dir: PathBuf,
    proof: PathBuf,
    ready: PathBuf,
    script: PathBuf,
    home: PathBuf,
    config: PathBuf,
    cache: PathBuf,
    app_id: String,
    title: String,
}

impl FootFixture {
    fn create(base: &Path, name: &str, app_id: &str, title: &str) -> Result<Self, String> {
        let dir = base.join(name);
        let home = dir.join("home");
        let config = home.join("config");
        let cache = home.join("cache");
        for d in [&config, &cache, &dir] {
            fs::create_dir_all(d).map_err(|e| format!("mkdir {}: {e}", d.display()))?;
        }
        let proof = dir.join("proof.txt");
        let ready = dir.join("ready.txt");
        let _ = fs::remove_file(&proof);
        let _ = fs::remove_file(&ready);
        let script = dir.join("fixture.sh");
        write_executable(
            &script,
            &format!(
                "#!/bin/sh\nprintf 'ready\\n' > {ready}\nprintf 'PIKES-TERMINAL-READY\\n'\nwhile IFS= read -r line; do\n  printf '%s\\n' \"$line\" >> {proof}\n  printf 'MARKER:%s\\n' \"$line\"\ndone\n",
                ready = sh_quote(&ready.display().to_string()),
                proof = sh_quote(&proof.display().to_string())
            ),
        )?;
        Ok(Self {
            dir,
            proof,
            ready,
            script,
            home,
            config,
            cache,
            app_id: app_id.to_string(),
            title: title.to_string(),
        })
    }
}

fn wait_file_contains(
    path: &Path,
    needle: &str,
    timeout: Duration,
    what: &str,
) -> Result<String, String> {
    let deadline = Instant::now() + timeout;
    loop {
        let text = fs::read_to_string(path).unwrap_or_default();
        if text.contains(needle) {
            return Ok(text);
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "timeout waiting for {what} ({needle:?} in {}): got {:?}",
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
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn read_headless_frame(auth_dir: &Path) -> Result<Vec<u8>, String> {
    let path = auth_dir.join("headless-0.frame");
    let file = File::open(&path).map_err(|e| format!("open {}: {e}", path.display()))?;
    match crate::output::read_frame(&file, FRAME_BYTES).map_err(|e| format!("read output: {e}"))? {
        Some((hdr, pixels)) if hdr.width == W && hdr.height == H && pixels.len() == FRAME_BYTES => {
            Ok(pixels)
        }
        Some((hdr, _)) => Err(format!(
            "unexpected headless geometry {}x{}",
            hdr.width, hdr.height
        )),
        None => Err("headless frame not yet published".to_string()),
    }
}

fn wait_headless_quiet(auth_dir: &Path, timeout: Duration) -> Result<Vec<u8>, String> {
    let deadline = Instant::now() + timeout;
    let mut last: Option<Vec<u8>> = None;
    loop {
        let quiet = Bench::pikes_status(auth_dir)
            .map(|s| {
                s.get("phase").map(String::as_str) == Some("running")
                    && s.get("restoring").map(String::as_str) == Some("0")
                    && s.get("in_flight").map(String::as_str) == Some("0")
                    && s.get("pending_callbacks").map(String::as_str) == Some("0")
                    && s.get("wm_tx_pending").map(String::as_str) == Some("0")
            })
            .unwrap_or(false);
        if quiet {
            if let Ok(frame) = read_headless_frame(auth_dir) {
                if last.as_ref().is_some_and(|prev| prev == &frame) {
                    return Ok(frame);
                }
                last = Some(frame);
            } else {
                last = None;
            }
        } else {
            last = None;
        }
        if Instant::now() >= deadline {
            return Err("timeout waiting for quiet stable headless frame".to_string());
        }
        std::thread::sleep(Duration::from_millis(120));
    }
}

fn frame_difference(a: &[u8], b: &[u8]) -> String {
    if a.len() != b.len() {
        return format!("len_a={} len_b={}", a.len(), b.len());
    }
    let diffs = a.iter().zip(b.iter()).filter(|(x, y)| x != y).count();
    let first = a
        .iter()
        .zip(b.iter())
        .position(|(x, y)| x != y)
        .map(|i| i.to_string())
        .unwrap_or_else(|| "none".to_string());
    format!("diff_bytes={diffs} first_diff={first}")
}

fn log_tail(path: &Path, lines: usize) -> Vec<String> {
    let text = fs::read_to_string(path).unwrap_or_default();
    let mut out: Vec<String> = text
        .lines()
        .rev()
        .take(lines)
        .map(|l| sanitize(l, 320))
        .collect();
    out.reverse();
    out
}

fn summarize_wayland_debug(path: &Path) -> String {
    let text = fs::read_to_string(path).unwrap_or_default();
    let keys = [
        "wl_surface#",
        "xdg_surface#",
        "xdg_toplevel#",
        "zwp_linux_buffer_params_v1#",
        "wl_buffer#",
        "wl_display#",
        "error",
    ];
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.contains("->") && !trimmed.contains("<-") {
            continue;
        }
        if !keys.iter().any(|k| trimmed.contains(k)) {
            continue;
        }
        let clean = sanitize(trimmed, 220);
        if out.last().map(|l| l == &clean).unwrap_or(false) {
            continue;
        }
        out.push(clean);
        if out.len() >= 24 {
            break;
        }
    }
    out.join(" | ")
}

fn summarize_backend_log(path: &Path) -> String {
    let text = fs::read_to_string(path).unwrap_or_default();
    let keys = [
        "Starting the Wayland backend",
        "Connected to a wayland compositor",
        "opened node",
        "Created a GBM allocator",
        "configure toplevel",
        "GBM: Failed to allocate a GBM buffer",
        "Couldn't allocate a gbm buffer",
        "Wayland backend cannot start",
        "Cannot open backend",
        "DRM Dumb:",
        "Cannot create a GBM Allocator",
        "CBackend::create",
        "KMS: DRM_IOCTL_MODE_CREATE_DUMB failed",
        "reopenDRMNode",
        "Swapchain: Reconfigured",
        "GBM: Allocated a new buffer",
        "pending state",
        "focus changed",
    ];
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        let body = if trimmed.starts_with("AQSHIM[") {
            trimmed
                .find("] ")
                .map(|i| &trimmed[i + 2..])
                .unwrap_or(trimmed)
        } else {
            trimmed
        };
        if body.is_empty() || body.starts_with("AQSHIM ") {
            continue;
        }
        if keys.iter().any(|k| body.contains(k)) {
            let clean = sanitize(body, 180);
            if !out.iter().any(|o| o == &clean) && out.len() < 10 {
                out.push(clean);
            }
        }
    }
    out.join(" | ")
}

fn copy_bounded(src: &Path, dst: &Path, max_bytes: usize) {
    let Ok(data) = fs::read(src) else {
        return;
    };
    let take = data.len().min(max_bytes);
    let _ = fs::write(dst, &data[..take]);
}

// ---------------------------------------------------------------------------
// Guest DRM layout/probe helpers for private-namespace device binding
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct DrmCardInfo {
    name: String,
    dev: String,
    driver: String,
    renders: Vec<String>,
}

#[derive(Clone, Debug)]
struct DrmLayout {
    cards: Vec<DrmCardInfo>,
    renders: Vec<(String, String)>,
}

fn discover_drm_layout() -> DrmLayout {
    let mut card_names = Vec::new();
    let mut render_names = Vec::new();
    if let Ok(entries) = fs::read_dir("/sys/class/drm") {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with("renderD") {
                render_names.push(name);
            } else if let Some(rest) = name.strip_prefix("card") {
                if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
                    card_names.push(name);
                }
            }
        }
    }
    card_names.sort();
    render_names.sort();
    let device_of = |name: &str| -> String {
        fs::canonicalize(format!("/sys/class/drm/{name}/device"))
            .map(|p| p.display().to_string())
            .unwrap_or_default()
    };
    let mut cards: Vec<DrmCardInfo> = card_names
        .iter()
        .map(|name| {
            let driver = fs::read_link(format!("/sys/class/drm/{name}/device/driver"))
                .ok()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                .unwrap_or_else(|| "unknown".to_string());
            DrmCardInfo {
                name: name.clone(),
                dev: format!("/dev/dri/{name}"),
                driver,
                renders: Vec::new(),
            }
        })
        .collect();
    let mut renders = Vec::new();
    for r in &render_names {
        let rdev = device_of(r);
        let mut owner = cards
            .iter()
            .position(|c| !rdev.is_empty() && device_of(&c.name) == rdev);
        if owner.is_none() {
            let target = fs::read_link(format!("/sys/class/drm/{r}/device"))
                .ok()
                .map(|p| p.display().to_string());
            if let Some(target) = target {
                owner = cards.iter().position(|c| {
                    fs::read_link(format!("/sys/class/drm/{}/device", c.name))
                        .ok()
                        .map(|p| p.display().to_string())
                        == Some(target.clone())
                });
            }
        }
        if let Some(idx) = owner {
            cards[idx].renders.push(r.clone());
            renders.push((r.clone(), cards[idx].name.clone()));
        } else {
            renders.push((r.clone(), String::new()));
        }
    }
    DrmLayout { cards, renders }
}

impl DrmLayout {
    fn describe(&self) -> String {
        let mut parts: Vec<String> = self
            .cards
            .iter()
            .map(|c| {
                let renders = if c.renders.is_empty() {
                    "none".to_string()
                } else {
                    c.renders.join("+")
                };
                format!(
                    "{}:driver={}:renders={}:dev={}",
                    c.name, c.driver, renders, c.dev
                )
            })
            .collect();
        if parts.is_empty() {
            parts.push("none".to_string());
        }
        parts.join(";")
    }

    fn owner_card(&self) -> Option<&DrmCardInfo> {
        let owner = self
            .renders
            .iter()
            .find_map(|(_, o)| (!o.is_empty()).then_some(o.as_str()));
        owner
            .and_then(|o| self.cards.iter().find(|c| c.name == o))
            .or_else(|| self.cards.iter().find(|c| !c.renders.is_empty()))
    }

    fn free_card(&self) -> Option<&DrmCardInfo> {
        self.cards
            .iter()
            .find(|c| c.driver == "vkms")
            .or_else(|| self.cards.iter().find(|c| c.renders.is_empty()))
    }

    fn render_devs(&self) -> Vec<String> {
        if self.renders.is_empty() {
            vec!["/dev/dri/renderD128".to_string()]
        } else {
            self.renders
                .iter()
                .map(|(r, _)| format!("/dev/dri/{r}"))
                .collect()
        }
    }

    fn all_card_names(&self) -> Vec<String> {
        let mut names: BTreeSet<String> = (0..8).map(|n| format!("/dev/dri/card{n}")).collect();
        for c in &self.cards {
            names.insert(c.dev.clone());
        }
        names.into_iter().collect()
    }
}

#[repr(C)]
struct DrmModeCreateDumb {
    height: u32,
    width: u32,
    bpp: u32,
    flags: u32,
    handle: u32,
    pitch: u32,
    size: u64,
}

const DRM_IOCTL_MODE_CREATE_DUMB: libc::c_ulong = 0xc020_64b2;

fn errno_name(e: &io::Error) -> String {
    match e.raw_os_error() {
        Some(libc::EACCES) => "EACCES".to_string(),
        Some(libc::EPERM) => "EPERM".to_string(),
        Some(libc::ENOENT) => "ENOENT".to_string(),
        Some(libc::EBUSY) => "EBUSY".to_string(),
        Some(libc::EINVAL) => "EINVAL".to_string(),
        Some(libc::ENOTTY) => "ENOTTY".to_string(),
        Some(libc::ENODEV) => "ENODEV".to_string(),
        Some(libc::ENOSYS) => "ENOSYS".to_string(),
        Some(libc::EOPNOTSUPP) => "EOPNOTSUPP".to_string(),
        Some(libc::EIO) => "EIO".to_string(),
        Some(other) => format!("errno{other}"),
        None => "errno?".to_string(),
    }
}

/// Opens a DRM node, probes `DRM_IOCTL_MODE_CREATE_DUMB` with the bench
/// geometry, then closes it again. The open/close are sequential so a free
/// primary node is not left held (master ownership is released on close).
fn probe_dumb_node(path: &str) -> (bool, String) {
    let Ok(c_path) = std::ffi::CString::new(path) else {
        return (false, "bad_path".to_string());
    };
    // SAFETY: open with constant flags on a validated path; fd closed below.
    let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
    if fd < 0 {
        let e = io::Error::last_os_error();
        return (
            false,
            format!(
                "open_err={}({})",
                errno_name(&e),
                e.raw_os_error().unwrap_or(-1)
            ),
        );
    }
    let mut args = DrmModeCreateDumb {
        height: H,
        width: W,
        bpp: 32,
        flags: 0,
        handle: 0,
        pitch: 0,
        size: 0,
    };
    // SAFETY: ioctl request/struct match the Linux DRM create-dumb ABI.
    let rc = unsafe { libc::ioctl(fd, DRM_IOCTL_MODE_CREATE_DUMB, &mut args) };
    let detail = if rc == 0 {
        format!(
            "dumb=ok(handle={},pitch={},size={})",
            args.handle, args.pitch, args.size
        )
    } else {
        let e = io::Error::last_os_error();
        format!(
            "dumb=err:{}({})",
            errno_name(&e),
            e.raw_os_error().unwrap_or(-1)
        )
    };
    // SAFETY: fd was opened above and is owned here.
    unsafe { libc::close(fd) };
    (rc == 0, detail)
}

// ---------------------------------------------------------------------------
// Coordinator
// ---------------------------------------------------------------------------

struct BenchArgs {
    base: PathBuf,
    artifacts: Option<PathBuf>,
    fifo: PathBuf,
    ready: PathBuf,
    seed: u64,
    max_seconds: u64,
    trials: u64,
}

fn parse_args(args: &[String]) -> Result<BenchArgs, String> {
    let mut base: Option<PathBuf> = None;
    let mut artifacts: Option<PathBuf> = None;
    let mut fifo: Option<PathBuf> = None;
    let mut ready: Option<PathBuf> = None;
    let mut seed = 20261225u64;
    let mut max_seconds = 600u64;
    let mut trials = DEFAULT_TRIALS;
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
            "--trials" => {
                trials = value(&mut i, "--trials")?
                    .parse()
                    .map_err(|_| "invalid --trials".to_string())?
            }
            other => return Err(format!("unknown nested-bench argument: {other}")),
        }
        i += 1;
    }
    if !(1..=MAX_TRIALS).contains(&trials) {
        return Err(format!(
            "--trials must be in 1..={MAX_TRIALS}, got {trials}"
        ));
    }
    Ok(BenchArgs {
        base: base.unwrap_or_else(|| {
            PathBuf::from(format!("/tmp/pikes-nested-bench-{}", std::process::id()))
        }),
        artifacts,
        fifo: fifo.unwrap_or_else(|| PathBuf::from("/tmp/nested-input.fifo")),
        ready: ready.unwrap_or_else(|| PathBuf::from("/tmp/nested-input.ready")),
        seed,
        max_seconds,
        trials,
    })
}

struct Bench {
    exe: PathBuf,
    runtime: PathBuf,
    base: PathBuf,
    trial_base: PathBuf,
    artifacts: Option<PathBuf>,
    fifo: File,
    started: Instant,
    max_seconds: u64,
    seed: u64,
    trials: u64,
    metrics: BTreeMap<String, String>,
    clk_tck: u64,
    parent_wl: String,
}

impl Bench {
    fn tool(&self, name: &str) -> PathBuf {
        let candidate = self.runtime.join(name);
        if candidate.is_file() {
            candidate
        } else {
            PathBuf::from(name)
        }
    }

    fn set(&mut self, key: &str, value: impl Into<String>) {
        self.metrics.insert(key.to_string(), value.into());
    }

    fn expired(&self, what: &str) -> Result<(), String> {
        if self.started.elapsed() >= Duration::from_secs(self.max_seconds) {
            Err(format!("bench max_seconds exceeded before {what}"))
        } else {
            Ok(())
        }
    }

    fn begin_trial(&mut self, index: usize, total: u64) -> Result<(), String> {
        let trial_no = index + 1;
        let dir = self.base.join(format!("trial-{trial_no:02}"));
        if dir.exists() {
            let _ = fs::remove_dir_all(&dir);
        }
        fs::create_dir_all(&dir)
            .map_err(|e| format!("create trial base {}: {e}", dir.display()))?;
        // Fresh per-trial runtime/socket state and logs; no stale markers or
        // proof files from a prior trial are reused.
        let _ = fs::remove_dir_all(NESTED_RUN);
        let _ = fs::remove_file("/tmp/hypr-nested.log");
        self.trial_base = dir;
        let _ = self.parent_focus_workspace(1);
        emit(
            "trial_start",
            &format!(
                "trial={trial_no}/{total} trial_base={:?} fresh_state=yes",
                self.trial_base
            ),
        );
        Ok(())
    }

    fn settle_parent_clean(&mut self, what: &str) {
        let _ = self.parent_focus_workspace(1);
        let deadline = Instant::now() + Duration::from_secs(6);
        loop {
            let any_mapped = self
                .parent_clients()
                .map(|clients| clients.iter().any(|w| w.mapped))
                .unwrap_or(false);
            if !any_mapped {
                break;
            }
            if Instant::now() >= deadline {
                emit(
                    "cleanup",
                    &format!(
                        "context={} leftover_parent_mapped_windows=yes wait_ms=6000",
                        sanitize(what, 160)
                    ),
                );
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = self.parent_focus_workspace(1);
    }

    // ---- parent Hyprland helpers ----

    fn parent_hyprctl(&self, args: &[&str]) -> Result<String, String> {
        let out = Command::new(self.tool("hyprctl"))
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

    fn parent_clients(&self) -> Result<Vec<ParentWindowInfo>, String> {
        let text = self.parent_hyprctl(&["-j", "clients"])?;
        let value = parse_json(&text, 512 * 1024)?;
        let arr = value
            .as_array()
            .ok_or_else(|| format!("clients JSON not array: {}", sanitize(&text, 160)))?;
        let mut out = Vec::new();
        for item in arr {
            let (x, y) = j_pair(item, "at");
            let (w, h) = j_pair(item, "size");
            let ws = item.field("workspace").map(|v| j_u64(v, "id")).unwrap_or(0) as u32;
            out.push(ParentWindowInfo {
                address: j_str(item, "address").to_string(),
                class: j_str(item, "class").to_string(),
                initial_class: j_str(item, "initialClass").to_string(),
                title: j_str(item, "title").to_string(),
                pid: j_u64(item, "pid") as u32,
                x: x as i32,
                y: y as i32,
                w: w.max(0) as u32,
                h: h.max(0) as u32,
                workspace: ws,
                mapped: j_bool(item, "mapped"),
            });
        }
        Ok(out)
    }

    fn parent_active_workspace(&self) -> Result<u32, String> {
        let text = self.parent_hyprctl(&["-j", "activeworkspace"])?;
        let value = parse_json(&text, 64 * 1024)?;
        Ok(j_u64(&value, "id") as u32)
    }

    fn parent_active_window(&self) -> Option<ActiveWindow> {
        let text = self.parent_hyprctl(&["-j", "activewindow"]).ok()?;
        let value = parse_json(&text, 64 * 1024).ok()?;
        let address = j_str(&value, "address").to_string();
        if address.is_empty() {
            return None;
        }
        Some(ActiveWindow {
            address,
            class: j_str(&value, "class").to_string(),
            title: j_str(&value, "title").to_string(),
            pid: j_u64(&value, "pid") as u32,
        })
    }

    fn parent_dispatch(&self, expr: &str) -> Result<String, String> {
        self.parent_hyprctl(&["dispatch", expr])
    }

    fn parent_focus_workspace(&self, id: u32) -> Result<(), String> {
        self.parent_dispatch(&format!("hl.dsp.focus({{ workspace = \"{id}\" }})"))?;
        let deadline = Instant::now() + Duration::from_secs(6);
        loop {
            if self.parent_active_workspace().ok() == Some(id) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!("parent workspace {id} did not become active"));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn parent_focus_window(&self, win: &ParentWindowInfo) -> Result<(), String> {
        let addr = lua_window_address(&win.address);
        let expr = format!("hl.dsp.focus({{ window = \"address:{addr}\" }})");
        let _ = self.parent_dispatch(&expr)?;
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            if let Some(active) = self.parent_active_window() {
                if norm_address(&active.address) == norm_address(&win.address) {
                    return Ok(());
                }
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "parent window {} did not become active (active={:?})",
                    win.address,
                    self.parent_active_window()
                ));
            }
            std::thread::sleep(Duration::from_millis(60));
        }
    }

    fn install_parent_hidden_rule(&mut self, class: &str) -> Result<String, String> {
        let expr = format!(
            "hl.window_rule({{ match = {{ class = \"{class}\" }}, workspace = \"1 silent\" }})"
        );
        let out = self.parent_hyprctl(&["eval", &expr])?;
        Ok(format!(
            "class={class} rule={} response={}",
            sanitize(&expr, 160),
            sanitize(out.trim(), 120)
        ))
    }

    fn sample_peak(&self, roots: &[u32], peak_rss: &mut u64, peak_pss: &mut u64) -> TreeSample {
        let sample = tree_sample(roots);
        *peak_rss = (*peak_rss).max(sample.rss_kib);
        *peak_pss = (*peak_pss).max(sample.pss_kib);
        sample
    }

    fn measure_idle(&self, roots: &[u32], interval_ms: u64) -> (u64, u64, u64, u64) {
        let start_ticks = tree_sample(roots).ticks;
        let start = Instant::now();
        std::thread::sleep(Duration::from_millis(interval_ms));
        let elapsed_ms = start.elapsed().as_millis() as u64;
        let end_ticks = tree_sample(roots).ticks;
        let delta = end_ticks.saturating_sub(start_ticks);
        let cpu_ms = delta.saturating_mul(1000) / self.clk_tck.max(1);
        let pct_x100 = cpu_ms
            .saturating_mul(10000)
            .checked_div(elapsed_ms)
            .unwrap_or(0);
        (elapsed_ms, delta, cpu_ms, pct_x100)
    }

    fn send_uinput_taps(&mut self, keys: &[u16]) -> Result<(), String> {
        let mut payload = String::new();
        for key in keys {
            payload.push_str(&format!("tap {key}\n"));
        }
        self.fifo
            .write_all(payload.as_bytes())
            .and_then(|_| self.fifo.flush())
            .map_err(|e| format!("write input fifo taps: {e}"))
    }

    // ---- nested Hyprland instance helpers ----

    fn nested_hyprctl(&self, sig: &str, args: &[&str]) -> Result<String, String> {
        let out = Command::new(self.tool("hyprctl"))
            .args(args)
            .env("HYPRLAND_INSTANCE_SIGNATURE", sig)
            .env("XDG_RUNTIME_DIR", NESTED_RUN)
            .output()
            .map_err(|e| format!("nested hyprctl {:?}: {e}", args))?;
        if !out.status.success() {
            return Err(format!(
                "nested hyprctl {:?} failed: {} {}",
                args,
                String::from_utf8_lossy(&out.stderr).trim(),
                String::from_utf8_lossy(&out.stdout).trim()
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    }

    fn nested_hypr_sig_exists(&self, sig: &str) -> bool {
        fs::read_dir(format!("{NESTED_RUN}/hypr"))
            .map(|entries| {
                entries
                    .flatten()
                    .any(|e| e.file_name().to_string_lossy() == sig)
            })
            .unwrap_or(false)
    }

    fn nested_active_window(&self, sig: &str) -> Option<ActiveWindow> {
        let text = self.nested_hyprctl(sig, &["-j", "activewindow"]).ok()?;
        let value = parse_json(&text, 64 * 1024).ok()?;
        let address = j_str(&value, "address").to_string();
        if address.is_empty() {
            return None;
        }
        Some(ActiveWindow {
            address,
            class: j_str(&value, "class").to_string(),
            title: j_str(&value, "title").to_string(),
            pid: j_u64(&value, "pid") as u32,
        })
    }

    fn nested_clients_has(&self, sig: &str, needle: &str) -> bool {
        let Ok(text) = self.nested_hyprctl(sig, &["-j", "clients"]) else {
            return false;
        };
        text.contains(needle)
    }

    // ---- Pikes authority control helpers ----

    fn pikes_status(auth_dir: &Path) -> Result<BTreeMap<String, String>, String> {
        crate::ctl::status(auth_dir).map_err(|e| format!("ctl status: {e}"))
    }

    fn pikes_ctl(auth_dir: &Path, cmd: &str) -> Result<String, String> {
        crate::ctl::ctl_request(auth_dir, cmd).map_err(|e| format!("ctl {cmd}: {e}"))
    }

    fn pikes_control(auth_dir: &Path, command: &ControlCommand) -> Result<JsonValue, String> {
        let request = command.render_request_json();
        let raw = crate::ctl::control_request(auth_dir, &request)
            .map_err(|e| format!("control {}: {e}", command.op_label()))?;
        validate_response_envelope(raw.trim())
            .map_err(|e| format!("invalid control response: {e}: {}", sanitize(&raw, 160)))
    }

    fn pikes_inspect_workspace(auth_dir: &Path) -> Result<JsonValue, String> {
        Self::pikes_control(
            auth_dir,
            &ControlCommand::Inspect {
                target: InspectTarget::Workspace,
            },
        )
    }

    fn pikes_input_key(
        auth_dir: &Path,
        window_id: u64,
        session: &str,
        keycode: u32,
    ) -> Result<JsonValue, String> {
        Self::pikes_control(
            auth_dir,
            &ControlCommand::Input {
                window_id,
                expected_layout_generation: None,
                expected_hierarchy_generation: None,
                expected_session_id: session.to_string(),
                action: InputAction::Key {
                    keycode,
                    modifiers: 0,
                },
            },
        )
    }

    fn pikes_type_via_control(
        auth_dir: &Path,
        window_id: u64,
        session: &str,
        keys: &[u16],
    ) -> Result<(u128, u64, Vec<JsonValue>), String> {
        let start = Instant::now();
        let mut events = 0u64;
        let mut replies = Vec::new();
        for key in keys {
            let reply = Self::pikes_input_key(auth_dir, window_id, session, u32::from(*key))?;
            let ok = reply
                .field("ok")
                .and_then(JsonValue::as_bool)
                .unwrap_or(false);
            if !ok {
                return Err(format!(
                    "control input key {key} failed: {}",
                    sanitize(&format!("{reply:?}"), 240)
                ));
            }
            let dispatched = reply
                .field("dispatched_events")
                .and_then(JsonValue::as_u64)
                .unwrap_or(0);
            events = events.saturating_add(dispatched);
            replies.push(reply);
        }
        Ok((start.elapsed().as_millis(), events, replies))
    }

    fn wait_pikes_status<F: FnMut(&BTreeMap<String, String>) -> bool>(
        auth_dir: &Path,
        timeout: Duration,
        what: &str,
        mut pred: F,
    ) -> Result<BTreeMap<String, String>, String> {
        let deadline = Instant::now() + timeout;
        loop {
            match Self::pikes_status(auth_dir) {
                Ok(st) => {
                    if pred(&st) {
                        return Ok(st);
                    }
                    if Instant::now() >= deadline {
                        return Err(format!(
                            "timeout waiting for {what}: phase={:?} epoch={:?} worker={:?} restoring={:?}",
                            st.get("phase"),
                            st.get("epoch"),
                            st.get("worker_pid"),
                            st.get("restoring")
                        ));
                    }
                }
                Err(e) => {
                    if Instant::now() >= deadline {
                        return Err(format!("timeout waiting for {what}: {e}"));
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    }

    fn write_receipt(
        &self,
        status: &str,
        reason: &str,
        result_json: &str,
        trial_records: &[TrialRecord],
    ) {
        let dir = self.artifacts.clone().unwrap_or_else(|| self.base.clone());
        let _ = fs::create_dir_all(&dir);
        let mut body = String::new();
        body.push_str("{\n");
        body.push_str("  \"schema\": \"nested-bench/1\",\n");
        body.push_str(&format!("  \"status\": \"{}\",\n", json_escape(status)));
        body.push_str(&format!("  \"reason\": \"{}\",\n", json_escape(reason)));
        body.push_str(&format!("  \"seed\": {},\n", self.seed));
        body.push_str(&format!(
            "  \"wall_ms\": {},\n",
            self.started.elapsed().as_millis()
        ));
        body.push_str(&format!(
            "  \"non_claims\": \"{}\",\n",
            json_escape(NON_CLAIMS)
        ));
        body.push_str("  \"metrics\": {\n");
        let mut first = true;
        for (key, value) in &self.metrics {
            if !first {
                body.push_str(",\n");
            }
            first = false;
            body.push_str(&format!(
                "    \"{}\": {}",
                json_escape(key),
                json_scalar(value)
            ));
        }
        body.push_str("\n  },\n");
        body.push_str("  \"trial_records\": [\n");
        for (idx, record) in trial_records.iter().enumerate() {
            if idx > 0 {
                body.push_str(",\n");
            }
            body.push_str("    {\n");
            body.push_str(&format!("      \"trial\": {},\n", record.index));
            body.push_str(&format!(
                "      \"order\": \"{}\",\n",
                json_escape(&record.order)
            ));
            body.push_str(&format!(
                "      \"reference_status\": \"{}\",\n",
                json_escape(&record.reference_status)
            ));
            body.push_str(&format!(
                "      \"pikes_status\": \"{}\",\n",
                json_escape(&record.pikes_status)
            ));
            body.push_str(&format!(
                "      \"pikes_error\": \"{}\",\n",
                json_escape(&sanitize(&record.pikes_error, 500))
            ));
            let ref_reason = record
                .metrics
                .get("reference_reason")
                .map(|v| sanitize(v, 500))
                .unwrap_or_default();
            body.push_str(&format!(
                "      \"reference_reason\": \"{}\",\n",
                json_escape(&ref_reason)
            ));
            body.push_str("      \"metrics\": {\n");
            let mut mfirst = true;
            for key in TRIAL_CORE_KEYS {
                let Some(value) = record.metrics.get(*key) else {
                    continue;
                };
                if !mfirst {
                    body.push_str(",\n");
                }
                mfirst = false;
                body.push_str(&format!(
                    "        \"{}\": {}",
                    json_escape(key),
                    json_scalar(value)
                ));
            }
            body.push_str("\n      }\n    }");
        }
        if !trial_records.is_empty() {
            body.push('\n');
        }
        body.push_str("  ],\n");
        body.push_str(&format!("  \"result\": {result_json}\n"));
        body.push_str("}\n");
        let _ = fs::write(dir.join("nested-bench-receipt.json"), body);

        // Bounded per-trial TSV with the same core metrics as the receipt's
        // compact trial records.
        let mut tsv = String::from("trial\torder\treference_status\tpikes_status\tpikes_error");
        for key in TRIAL_CORE_KEYS {
            tsv.push('\t');
            tsv.push_str(key);
        }
        tsv.push('\n');
        for record in trial_records {
            tsv.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}",
                record.index,
                sanitize(&record.order, 40),
                sanitize(&record.reference_status, 40),
                sanitize(&record.pikes_status, 40),
                sanitize(&record.pikes_error, 160)
            ));
            for key in TRIAL_CORE_KEYS {
                tsv.push('\t');
                tsv.push_str(&sanitize(
                    record.metrics.get(*key).map(String::as_str).unwrap_or(""),
                    160,
                ));
            }
            tsv.push('\n');
        }
        let _ = fs::write(dir.join("nested-bench-trials.tsv"), tsv);

        if let Some(artifacts) = &self.artifacts {
            let _ = fs::create_dir_all(artifacts);
            for attempt in 1..=8 {
                let src = self.base.join(format!("hypr-nested-attempt-{attempt}.log"));
                if src.is_file() {
                    copy_bounded(
                        &src,
                        &artifacts.join(format!("hypr-nested-attempt-{attempt}.log")),
                        32 * 1024,
                    );
                }
            }
            for trial in 1..=self.trials {
                let trial_dir = self.base.join(format!("trial-{trial:02}"));
                for attempt in 1..=8 {
                    let src = trial_dir.join(format!("hypr-nested-attempt-{attempt}.log"));
                    if src.is_file() {
                        copy_bounded(
                            &src,
                            &artifacts.join(format!(
                                "trial-{trial:02}-hypr-nested-attempt-{attempt}.log"
                            )),
                            32 * 1024,
                        );
                    }
                }
            }
            copy_bounded(
                &PathBuf::from("/tmp/hypr-nested.log"),
                &artifacts.join("hypr-nested.log"),
                32 * 1024,
            );
            copy_bounded(
                &PathBuf::from("/tmp/hypr-run.log"),
                &artifacts.join("parent-hyprland.log"),
                32 * 1024,
            );
        }
    }
}

fn json_escape(value: &str) -> String {
    let mut out = String::new();
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn json_scalar(value: &str) -> String {
    if value == "yes" || value == "true" {
        return "true".to_string();
    }
    if value == "no" || value == "false" {
        return "false".to_string();
    }
    if !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_digit() || c == '.' || c == '-' || c == '+')
        && value.parse::<f64>().is_ok()
    {
        return value.to_string();
    }
    format!("\"{}\"", json_escape(value))
}

// ---------------------------------------------------------------------------
// Nested Hyprland reference candidate
// ---------------------------------------------------------------------------

struct RefCandidate {
    root: Proc,
    root_pid: u32,
    hypr_pid: u32,
    sig: String,
    outer: ParentWindowInfo,
    foot: FootFixture,
    foot_pid: u32,
    fallback_foot: Option<Proc>,
    dbus_mode: String,
    env_variant: String,
    peak_rss: u64,
    peak_pss: u64,
    startup_sig_ms: u128,
    startup_outer_ms: u128,
    startup_foot_ms: u128,
}

impl RefCandidate {
    fn roots(&self) -> Vec<u32> {
        let mut roots = vec![self.root_pid];
        if self.foot_pid != 0 {
            roots.push(self.foot_pid);
        }
        roots
    }

    fn cleanup(&mut self) {
        kill_tree(self.root_pid);
        if self.foot_pid != 0 {
            kill_tree(self.foot_pid);
        }
        if let Some(mut f) = self.fallback_foot.take() {
            f.kill();
        }
        self.root.kill();
    }
}

impl Drop for RefCandidate {
    fn drop(&mut self) {
        kill_tree(self.root_pid);
        if self.foot_pid != 0 {
            kill_tree(self.foot_pid);
        }
    }
}

enum RefLaunchError {
    Unavailable(String),
    Failed(String),
}

fn ref_unavail(msg: impl Into<String>) -> RefLaunchError {
    RefLaunchError::Unavailable(msg.into())
}

fn ref_failed(msg: impl Into<String>) -> RefLaunchError {
    RefLaunchError::Failed(msg.into())
}

impl Bench {
    fn write_nested_hypr_config(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
        }
        let cfg = "hl.config({\n  misc = {\n    disable_hyprland_logo = true,\n    disable_splash_rendering = true,\n  },\n  animations = { enabled = false },\n  general = { border_size = 0, gaps_in = 0, gaps_out = 0 },\n  decoration = { rounding = 0 },\n  cursor = { invisible = true },\n  debug = { enable_stdout_logs = true },\n})\nhl.monitor({ output = \"\", mode = \"preferred\", position = \"auto\", scale = 1, bitdepth = 8 })\n";
        fs::write(path, cfg).map_err(|e| format!("write {}: {e}", path.display()))?;
        Ok(())
    }

    fn probe_egl_dmabuf(&mut self) {
        let bin = self.runtime.join("egldmabuf-probe");
        if !bin.is_file() {
            self.set("hyprland_egl_dmabuf_probe", "NOT_RUN_missing_probe_binary");
            emit(
                "reference_egl_dmabuf_probe",
                "status=NOT_RUN_missing_probe_binary",
            );
            return;
        }
        let layout = discover_drm_layout();
        let owner = layout
            .owner_card()
            .map(|c| c.dev.clone())
            .unwrap_or_else(|| "/dev/dri/card1".to_string());
        let free = layout
            .free_card()
            .map(|c| c.dev.clone())
            .unwrap_or_else(|| "/dev/dri/card0".to_string());
        let render = layout
            .render_devs()
            .first()
            .cloned()
            .unwrap_or_else(|| "/dev/dri/renderD128".to_string());
        let combos = [
            (owner.clone(), render.clone()),
            (owner.clone(), owner.clone()),
            (free.clone(), render.clone()),
        ];
        let mut parts = Vec::new();
        for (alloc, egl) in combos {
            let out = Command::new(&bin)
                .env("PROBE_ALLOC_NODE", &alloc)
                .env("PROBE_EGL_NODE", &egl)
                .env("GALLIUM_DRIVER", "llvmpipe")
                .env("LIBGL_DRIVERS_PATH", self.runtime.join("dri"))
                .env(
                    "__EGL_VENDOR_LIBRARY_FILENAMES",
                    self.runtime.join("glvnd/50_mesa.json"),
                )
                .env("MESA_LOADER_DRIVER_OVERRIDE", "kms_swrast")
                .env("LIBGL_DEBUG", "verbose")
                .env("XDG_RUNTIME_DIR", NESTED_RUN)
                .env("WAYLAND_DISPLAY", "parent-wayland")
                .output();
            match out {
                Ok(o) => {
                    let body = String::from_utf8_lossy(&o.stdout)
                        .lines()
                        .map(|l| sanitize(l.trim(), 120))
                        .collect::<Vec<_>>()
                        .join(" | ");
                    let err_text = String::from_utf8_lossy(&o.stderr);
                    let err_tail: Vec<&str> = err_text.lines().rev().take(2).collect();
                    let err_tail = err_tail.into_iter().rev().collect::<Vec<_>>().join(" | ");
                    let line = format!(
                        "alloc={alloc} egl={egl} rc={} out={} err={}",
                        o.status.code().unwrap_or(-1),
                        body,
                        sanitize(&err_tail, 120)
                    );
                    emit("reference_egl_dmabuf_probe", &line);
                    parts.push(line);
                }
                Err(e) => {
                    let line = format!("alloc={alloc} egl={egl} spawn_err={e}");
                    emit("reference_egl_dmabuf_probe", &line);
                    parts.push(line);
                }
            }
        }
        let summary = parts.join(" ;; ");
        self.set("hyprland_egl_dmabuf_probe", sanitize(&summary, 2000));
    }

    fn spawn_nested_hyprland(
        &self,
        variant: &str,
        mount_mode: &str,
        dbus_mode: &str,
        cfg: &Path,
        log_path: &Path,
        diagnostic: bool,
    ) -> Result<Proc, String> {
        let hypr_home = self.trial_base.join("hypr-home");
        let _ = fs::create_dir_all(hypr_home.join(".config"));
        let _ = fs::create_dir_all(hypr_home.join(".cache"));
        let empty_file = self.trial_base.join("empty-dev-file");
        let _ = fs::write(&empty_file, b"");
        let layout = discover_drm_layout();
        let stdout = File::create(log_path).map_err(|e| format!("nested log: {e}"))?;
        let stderr = OpenOptions::new()
            .append(true)
            .open(log_path)
            .map_err(|e| format!("nested log append: {e}"))?;
        let mut cmd = if dbus_mode == "dbus-run-session" {
            let script = self.runtime.join("dbus-run-session");
            let is_elf = fs::read(&script)
                .map(|b| b.starts_with(b"\x7fELF"))
                .unwrap_or(false);
            let mut c = if is_elf {
                Command::new(&script)
            } else {
                let mut x = Command::new("/bin/sh");
                x.arg(&script);
                x
            };
            c.arg("--").arg(self.runtime.join("Hyprland"));
            c
        } else {
            Command::new(self.runtime.join("Hyprland"))
        };
        cmd.arg("--i-am-really-stupid").arg("-c").arg(cfg);
        cmd.env_remove("AQ_DRM_DEVICES")
            .env_remove("HYPRLAND_INSTANCE_SIGNATURE")
            .env_remove("DISPLAY")
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .env("WAYLAND_DISPLAY", "parent-wayland")
            .env("XDG_RUNTIME_DIR", NESTED_RUN)
            .env("HOME", &hypr_home)
            .env("XDG_CONFIG_HOME", hypr_home.join(".config"))
            .env("XDG_CACHE_HOME", hypr_home.join(".cache"))
            .env("HYPRLAND_NO_CRASHREPORTER", "1")
            .env("HYPRLAND_NO_SD_NOTIFY", "1")
            .env("HYPRLAND_NO_SD_VARS", "1")
            .env("HYPRLAND_NO_RT", "1")
            .env("GALLIUM_DRIVER", "llvmpipe")
            .env("LIBGL_DRIVERS_PATH", self.runtime.join("dri"))
            .env(
                "__EGL_VENDOR_LIBRARY_FILENAMES",
                self.runtime.join("glvnd/50_mesa.json"),
            )
            .env("AQ_NO_MODIFIERS", "1")
            .env("LIBGL_DEBUG", "verbose")
            .env("EGL_LOG_LEVEL", "debug")
            .env("HYPRLAND_TRACE", "1")
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(stderr));
        if diagnostic {
            // Guest-only diagnostic pass after normal reference attempts fail:
            // force the Aquamarine logger to emit the suppressed backend error
            // into the attempt log. Never used for timing/memory measurement.
            cmd.env("LD_PRELOAD", self.runtime.join("aqlogshim.so"));
            cmd.env("WAYLAND_DEBUG", "1");
        }
        if mount_mode != "none" {
            // The guest parent Hyprland holds the DRM master on virtio-gpu.
            // Run the nested child in a private mount namespace (parent mount
            // namespace untouched) so Aquamarine selects its Wayland backend
            // instead of attempting KMS on the parent's device. Depending on
            // the bounded mount variant, /dev/dri/renderD* may be bound to the
            // owning primary card or to a free card (vkms) before all card
            // nodes are hidden, so the Wayland backend opens a node where
            // software GBM dumb allocation can succeed.
            let empty_c = std::ffi::CString::new(empty_file.display().to_string())
                .map_err(|_| "empty dev path contains NUL".to_string())?;
            let mut bind_sources: Vec<(String, String)> = Vec::new();
            let mut hide_names: Vec<String> = layout.all_card_names();
            let mut swap_tmpfs = false;
            let mut mknod_entries: Vec<(std::ffi::CString, libc::dev_t)> = Vec::new();
            match mount_mode {
                "hide_cards" => {}
                "hide_all_dri" => {
                    hide_names.extend(layout.render_devs());
                }
                "bind_owner" => {
                    let Some(card) = layout.owner_card() else {
                        return Err("bind_owner: no owner DRM card found".to_string());
                    };
                    for r in layout.render_devs() {
                        bind_sources.push((card.dev.clone(), r));
                    }
                }
                "bind_free" => {
                    let Some(card) = layout.free_card() else {
                        return Err("bind_free: no free (non-render) DRM card found".to_string());
                    };
                    for r in layout.render_devs() {
                        bind_sources.push((card.dev.clone(), r));
                    }
                }
                "swap_nodes" => {
                    // libdrm drmGetDeviceFromDevId matches the parent dmabuf
                    // feedback dev_t against a node's st_rdev and then
                    // Aquamarine opens the drmDevice render-node path if one
                    // exists. A private tmpfs /dev/dri lets us keep the
                    // feedback dev_t present on a card-named node (primary
                    // slot) while the renderD-named node carries the primary
                    // card dev_t (so opening it yields a primary DRM fd where
                    // software GBM dumb allocation succeeds). All visible
                    // nodes still resolve to the same physical DRM device so
                    // libdrm folds them into one drmDevice.
                    let Some(card) = layout.owner_card() else {
                        return Err("swap_nodes: no owner DRM card found".to_string());
                    };
                    let Some((render_name, _)) =
                        layout.renders.iter().find(|(_, owner)| owner == &card.name)
                    else {
                        return Err("swap_nodes: owner card has no render node".to_string());
                    };
                    let card_path = PathBuf::from(&card.dev);
                    let render_path = PathBuf::from(format!("/dev/dri/{render_name}"));
                    let card_meta = fs::metadata(&card_path)
                        .map_err(|e| format!("stat {}: {e}", card_path.display()))?;
                    let render_meta = fs::metadata(&render_path)
                        .map_err(|e| format!("stat {}: {e}", render_path.display()))?;
                    let card_rdev = card_meta.rdev();
                    let render_rdev = render_meta.rdev();
                    let card_name = card_path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .ok_or_else(|| "owner card path has no file name".to_string())?;
                    let primary_path = std::ffi::CString::new(format!("/dev/dri/{card_name}"))
                        .map_err(|_| "primary swap path contains NUL".to_string())?;
                    let render_path_c = std::ffi::CString::new(format!("/dev/dri/{render_name}"))
                        .map_err(|_| "render swap path contains NUL".to_string())?;
                    mknod_entries.push((primary_path, render_rdev));
                    mknod_entries.push((render_path_c, card_rdev));
                    swap_tmpfs = true;
                }
                other => return Err(format!("unknown nested mount mode: {other}")),
            }
            let mut bind_pairs: Vec<(std::ffi::CString, std::ffi::CString)> = Vec::new();
            for (src, dst) in bind_sources {
                if !Path::new(&src).exists() || !Path::new(&dst).exists() {
                    return Err(format!("bind {src} -> {dst}: device node missing"));
                }
                let Some(src_c) = std::ffi::CString::new(src.clone()).ok() else {
                    return Err("bind source contains NUL".to_string());
                };
                let Some(dst_c) = std::ffi::CString::new(dst.clone()).ok() else {
                    return Err("bind destination contains NUL".to_string());
                };
                bind_pairs.push((src_c, dst_c));
            }
            let mut hide_paths: Vec<std::ffi::CString> = Vec::new();
            if !swap_tmpfs {
                for name in hide_names {
                    if let Ok(c) = std::ffi::CString::new(name) {
                        hide_paths.push(c);
                    }
                }
            }
            if bind_pairs.is_empty() && hide_paths.is_empty() && !swap_tmpfs {
                return Err(format!("mount mode {mount_mode} produced no mounts"));
            }
            let root_c = std::ffi::CString::new("/").unwrap();
            let dri_c = std::ffi::CString::new("/dev/dri").unwrap();
            let tmpfs_c = std::ffi::CString::new("tmpfs").unwrap();
            let tmpfs_opts = std::ffi::CString::new("mode=0755").unwrap();
            // SAFETY: pre_exec runs in the freshly forked child before exec;
            // only raw syscalls/vtable-free Vec iteration are used.
            unsafe {
                cmd.pre_exec(move || {
                    if libc::unshare(libc::CLONE_NEWNS) != 0 {
                        return Err(io::Error::last_os_error());
                    }
                    let _ = libc::mount(
                        std::ptr::null(),
                        root_c.as_ptr(),
                        std::ptr::null(),
                        libc::MS_REC | libc::MS_PRIVATE,
                        std::ptr::null(),
                    );
                    if swap_tmpfs {
                        if libc::mount(
                            tmpfs_c.as_ptr(),
                            dri_c.as_ptr(),
                            tmpfs_c.as_ptr(),
                            0,
                            tmpfs_opts.as_ptr() as *const libc::c_void,
                        ) != 0
                        {
                            return Err(io::Error::last_os_error());
                        }
                        for (path, dev) in &mknod_entries {
                            if libc::mknod(
                                path.as_ptr(),
                                libc::S_IFCHR | 0o666,
                                *dev as libc::dev_t,
                            ) != 0
                            {
                                return Err(io::Error::last_os_error());
                            }
                        }
                        return Ok(());
                    }
                    let mut bound = 0usize;
                    for (src, dst) in &bind_pairs {
                        if libc::mount(
                            src.as_ptr(),
                            dst.as_ptr(),
                            std::ptr::null(),
                            libc::MS_BIND,
                            std::ptr::null(),
                        ) == 0
                        {
                            bound += 1;
                        }
                    }
                    let mut hidden = 0usize;
                    for dst in &hide_paths {
                        if libc::mount(
                            empty_c.as_ptr(),
                            dst.as_ptr(),
                            std::ptr::null(),
                            libc::MS_BIND,
                            std::ptr::null(),
                        ) == 0
                        {
                            hidden += 1;
                        }
                    }
                    if !bind_pairs.is_empty() && bound != bind_pairs.len() {
                        return Err(io::Error::from_raw_os_error(libc::ENOENT));
                    }
                    if bind_pairs.is_empty() && hidden == 0 {
                        return Err(io::Error::from_raw_os_error(libc::ENOENT));
                    }
                    Ok(())
                });
            }
        }
        match variant {
            "wayland_llvmpipe" => {
                cmd.env("XDG_BACKEND", "wayland")
                    .env("LIBGL_ALWAYS_SOFTWARE", "1")
                    .env("AQ_NO_KMS_REQUIR", "1")
                    .env_remove("MESA_LOADER_DRIVER_OVERRIDE");
            }
            "wayland_gbm_swrast" => {
                cmd.env("XDG_BACKEND", "wayland")
                    .env("GBM_BACKEND", "swrast")
                    .env("LIBGL_ALWAYS_SOFTWARE", "1")
                    .env("AQ_NO_KMS_REQUIR", "1")
                    .env_remove("MESA_LOADER_DRIVER_OVERRIDE");
            }
            "wayland_gbm_swrast_override" => {
                cmd.env("XDG_BACKEND", "wayland")
                    .env("GBM_BACKEND", "swrast")
                    .env("LIBGL_ALWAYS_SOFTWARE", "1")
                    .env("MESA_LOADER_DRIVER_OVERRIDE", "swrast");
            }
            "wayland_gbm_swrast_llvm" => {
                cmd.env("XDG_BACKEND", "wayland")
                    .env("GBM_BACKEND", "swrast")
                    .env("LIBGL_ALWAYS_SOFTWARE", "1")
                    .env("MESA_LOADER_DRIVER_OVERRIDE", "llvmpipe");
            }
            "wayland_swrast" => {
                cmd.env("XDG_BACKEND", "wayland")
                    .env("LIBGL_ALWAYS_SOFTWARE", "1")
                    .env("MESA_LOADER_DRIVER_OVERRIDE", "swrast");
            }
            "wayland_gbm_dri_swrast" => {
                cmd.env("XDG_BACKEND", "wayland")
                    .env("GBM_BACKEND", "dri")
                    .env("LIBGL_ALWAYS_SOFTWARE", "1")
                    .env("MESA_LOADER_DRIVER_OVERRIDE", "swrast");
            }
            "wayland_gbm_always_sw" => {
                cmd.env("XDG_BACKEND", "wayland")
                    .env("GBM_ALWAYS_SOFTWARE", "1")
                    .env("LIBGL_ALWAYS_SOFTWARE", "1")
                    .env("MESA_LOADER_DRIVER_OVERRIDE", "swrast");
            }
            "wayland_gbm_kms_sw" => {
                cmd.env("XDG_BACKEND", "wayland")
                    .env("GBM_ALWAYS_SOFTWARE", "1")
                    .env("LIBGL_ALWAYS_SOFTWARE", "1")
                    .env("MESA_LOADER_DRIVER_OVERRIDE", "kms_swrast")
                    .env("GALLIUM_DRIVER", "llvmpipe");
            }
            "wayland_llvmpipe_override" => {
                cmd.env("XDG_BACKEND", "wayland")
                    .env("LIBGL_ALWAYS_SOFTWARE", "1")
                    .env("MESA_LOADER_DRIVER_OVERRIDE", "llvmpipe");
            }
            "wayland_default" => {
                cmd.env("XDG_BACKEND", "wayland")
                    .env("GBM_BACKEND", "swrast")
                    .env("LIBGL_ALWAYS_SOFTWARE", "1");
            }
            _ => {
                cmd.env("LIBGL_ALWAYS_SOFTWARE", "1")
                    .env_remove("MESA_LOADER_DRIVER_OVERRIDE");
            }
        }
        Proc::spawn(cmd, "nested-hyprland")
    }

    fn find_new_nested_sig(&self, existing: &BTreeSet<String>) -> Option<String> {
        let entries = fs::read_dir(format!("{NESTED_RUN}/hypr")).ok()?;
        let mut names: Vec<String> = entries
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|name| !existing.contains(name))
            .collect();
        names.sort();
        for sig in names {
            if self.nested_hypr_sig_exists(&sig) {
                if let Ok(text) = self.nested_hyprctl(&sig, &["-j", "version"]) {
                    if text.contains("Hyprland") || text.contains("tag") || text.contains("branch")
                    {
                        return Some(sig);
                    }
                }
            }
        }
        None
    }

    fn find_new_wayland_socket(&self, existing: &BTreeSet<String>) -> Option<String> {
        let entries = fs::read_dir(NESTED_RUN).ok()?;
        let mut names: Vec<String> = entries
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|name| {
                name.starts_with("wayland-") && !name.ends_with(".lock") && !existing.contains(name)
            })
            .collect();
        names.sort();
        names.pop()
    }

    fn find_hypr_pid(&self, root_pid: u32) -> u32 {
        let procs = scan_procs();
        let pids = collect_tree_pids(&procs, &[root_pid]);
        for pid in pids {
            if let Some(entry) = procs.iter().find(|p| p.pid == pid) {
                if entry.cmdline.contains("Hyprland") {
                    return pid;
                }
            }
        }
        0
    }

    fn launch_reference(&mut self) -> Result<RefCandidate, RefLaunchError> {
        let parent_wl = self.parent_wl.clone();
        if parent_wl.is_empty() {
            return Err(ref_unavail("parent WAYLAND_DISPLAY missing"));
        }
        let hypr_bin = self.runtime.join("Hyprland");
        if !hypr_bin.is_file() {
            return Err(ref_unavail(format!(
                "nested Hyprland binary missing at {}",
                hypr_bin.display()
            )));
        }
        let _ = fs::remove_dir_all(NESTED_RUN);
        let _ = fs::remove_file("/tmp/hypr-nested.log");
        fs::create_dir_all(format!("{NESTED_RUN}/hypr"))
            .map_err(|e| ref_unavail(format!("create {NESTED_RUN}: {e}")))?;
        let _ = fs::set_permissions(NESTED_RUN, fs::Permissions::from_mode(0o700));
        let parent_socket = PathBuf::from("/tmp/run").join(&self.parent_wl);
        let _ = fs::remove_file(format!("{NESTED_RUN}/parent-wayland"));
        let _ = std::os::unix::fs::symlink(&parent_socket, format!("{NESTED_RUN}/parent-wayland"));
        let probe_tool = self.tool("wayland-info");
        for (label, wl) in [
            ("abs", parent_socket.display().to_string()),
            ("rel_symlink", "parent-wayland".to_string()),
        ] {
            let out = Command::new(&probe_tool)
                .env("XDG_RUNTIME_DIR", NESTED_RUN)
                .env("WAYLAND_DISPLAY", &wl)
                .output();
            let (ok, summary) = match out {
                Ok(o) => {
                    let text = String::from_utf8_lossy(&o.stdout).to_string();
                    let globals = text.matches("interface:").count();
                    let mut iface_names: Vec<String> = text
                        .lines()
                        .filter_map(|l| {
                            let idx = l.find("interface:")?;
                            let rest = l[idx + "interface:".len()..].trim_start();
                            let rest = rest.strip_prefix('\'')?;
                            let end = rest.find('\'')?;
                            Some(rest[..end].to_string())
                        })
                        .collect();
                    iface_names.sort();
                    iface_names.dedup();
                    let has = |name: &str| {
                        if iface_names.iter().any(|n| n == name) {
                            "yes"
                        } else {
                            "no"
                        }
                    };
                    let proto = format!(
                        "wl_compositor={} wl_shm={} xdg_wm_base={} zwp_linux_dmabuf_v1={} wl_seat={} wl_output={}",
                        has("wl_compositor"),
                        has("wl_shm"),
                        has("xdg_wm_base"),
                        has("zwp_linux_dmabuf_v1"),
                        has("wl_seat"),
                        has("wl_output"),
                    );
                    (
                        o.status.success(),
                        format!(
                            "globals={globals} {proto} err={}",
                            sanitize(String::from_utf8_lossy(&o.stderr).trim(), 160)
                        ),
                    )
                }
                Err(e) => (false, format!("spawn_error={e}")),
            };
            emit(
                "reference_wayland_client_probe",
                &format!(
                    "mode={label} wayland_display={wl} ok={} {summary}",
                    if ok { "yes" } else { "no" }
                ),
            );
            self.set(
                &format!("hyprland_parent_wl_probe_{label}_ok"),
                if ok { "yes" } else { "no" },
            );
        }
        let egl_wayland_bin = self.runtime.join("eglway-probe");
        if egl_wayland_bin.is_file() {
            for (label, override_driver, always_sw) in [
                ("default", None, false),
                ("swrast", Some("swrast"), false),
                ("kms_swrast", Some("kms_swrast"), false),
                ("llvmpipe_always", None, true),
                ("swrast_always", Some("swrast"), true),
            ] {
                let mut cmd = Command::new(&egl_wayland_bin);
                cmd.env("XDG_RUNTIME_DIR", NESTED_RUN)
                    .env("WAYLAND_DISPLAY", "parent-wayland")
                    .env("GALLIUM_DRIVER", "llvmpipe")
                    .env("LIBGL_DRIVERS_PATH", self.runtime.join("dri"))
                    .env(
                        "__EGL_VENDOR_LIBRARY_FILENAMES",
                        self.runtime.join("glvnd/50_mesa.json"),
                    )
                    .env("LIBGL_DEBUG", "verbose");
                match override_driver {
                    Some(d) => {
                        cmd.env("MESA_LOADER_DRIVER_OVERRIDE", d);
                    }
                    None => {
                        cmd.env_remove("MESA_LOADER_DRIVER_OVERRIDE");
                    }
                }
                if always_sw {
                    cmd.env("LIBGL_ALWAYS_SOFTWARE", "1");
                }
                let out = cmd.output();
                let (ok, detail) = match out {
                    Ok(o) => {
                        let out_text = String::from_utf8_lossy(&o.stdout).trim().to_string();
                        let err_text = String::from_utf8_lossy(&o.stderr).trim().to_string();
                        let err_tail: Vec<&str> = err_text.lines().rev().take(4).collect();
                        let err_tail = err_tail.into_iter().rev().collect::<Vec<_>>().join(" | ");
                        (
                            o.status.success(),
                            format!(
                                "out={} err={}",
                                sanitize(&out_text, 260),
                                sanitize(&err_tail, 320)
                            ),
                        )
                    }
                    Err(e) => (false, format!("spawn_error={e}")),
                };
                emit(
                    "reference_egl_wayland_probe",
                    &format!(
                        "variant={label} ok={} {detail}",
                        if ok { "yes" } else { "no" }
                    ),
                );
            }
        }
        let cfg = self.trial_base.join("hypr/desktop.lua");
        self.write_nested_hypr_config(&cfg).map_err(ref_unavail)?;
        let existing_sigs: BTreeSet<String> = fs::read_dir(format!("{NESTED_RUN}/hypr"))
            .ok()
            .map(|entries| {
                entries
                    .flatten()
                    .map(|e| e.file_name().to_string_lossy().to_string())
                    .collect()
            })
            .unwrap_or_default();
        let existing_wl: BTreeSet<String> = fs::read_dir(NESTED_RUN)
            .ok()
            .map(|entries| {
                entries
                    .flatten()
                    .map(|e| e.file_name().to_string_lossy().to_string())
                    .filter(|n| n.starts_with("wayland-") && !n.ends_with(".lock"))
                    .collect()
            })
            .unwrap_or_default();
        let dbus_available = self.runtime.join("dbus-run-session").is_file();
        self.set(
            "hyprland_dbus_run_session_staged",
            if dbus_available { "yes" } else { "no" },
        );
        // Record the guest DRM topology and probe CREATE_DUMB open/close on
        // each node (sequential open/close leaves no device held). This
        // decides which bounded private-namespace bind-mount variant to try.
        let layout = discover_drm_layout();
        let layout_desc = layout.describe();
        self.set("hyprland_drm_layout", sanitize(&layout_desc, 400));
        emit("reference_drm_layout", &layout_desc);
        let mut probe_paths: Vec<String> = Vec::new();
        if let Some(c) = layout.free_card() {
            probe_paths.push(c.dev.clone());
        }
        if let Some(c) = layout.owner_card() {
            probe_paths.push(c.dev.clone());
        }
        for c in &layout.cards {
            if !probe_paths.contains(&c.dev) {
                probe_paths.push(c.dev.clone());
            }
        }
        for r in layout.render_devs() {
            if !probe_paths.contains(&r) {
                probe_paths.push(r);
            }
        }
        let mut probe_ok: BTreeMap<String, bool> = BTreeMap::new();
        let mut probe_parts = Vec::new();
        for path in &probe_paths {
            if !Path::new(path).exists() {
                probe_parts.push(format!("{path}:missing"));
                continue;
            }
            let (ok, detail) = probe_dumb_node(path);
            probe_ok.insert(path.clone(), ok);
            probe_parts.push(format!("{path}:{detail}"));
        }
        let probe_desc = probe_parts.join(";");
        self.set("hyprland_drm_dumb_probe", sanitize(&probe_desc, 700));
        emit(
            "reference_drm_dumb_probe",
            &format!("create_dumb_1280x720_bpp32={}", sanitize(&probe_desc, 400)),
        );
        self.probe_egl_dmabuf();
        let owner_dev = layout.owner_card().map(|c| c.dev.clone());
        let free_dev = layout.free_card().map(|c| c.dev.clone());
        let owner_ok = owner_dev
            .as_deref()
            .and_then(|p| probe_ok.get(p))
            .copied()
            .unwrap_or(false);
        let free_ok = free_dev
            .as_deref()
            .and_then(|p| probe_ok.get(p))
            .copied()
            .unwrap_or(false);
        let has_owner = owner_dev.is_some();
        let has_free = free_dev.is_some();
        let owner_has_render = layout.owner_card().is_some_and(|c| {
            c.renders
                .iter()
                .any(|r| layout.render_devs().iter().any(|d| d.ends_with(r)))
        });
        let (primary_mount, secondary_mount): (&str, &str) = if has_owner && owner_has_render {
            // Primary card probe succeeded and libdrm requires the feedback
            // dev_t (render node) to remain visible; swap device numbers under
            // a private tmpfs /dev/dri so Aquamarine opens the primary node.
            ("swap_nodes", "hide_all_dri")
        } else if has_free {
            ("bind_free", "hide_all_dri")
        } else {
            ("hide_cards", "hide_all_dri")
        };
        self.set("hyprland_mount_primary", primary_mount);
        self.set("hyprland_mount_secondary", secondary_mount);
        emit(
            "reference_mount_plan",
            &format!(
                "owner_dev={:?} owner_dumb_ok={} free_dev={:?} free_dumb_ok={} primary={} secondary={}",
                owner_dev, owner_ok, free_dev, free_ok, primary_mount, secondary_mount
            ),
        );
        let variants: Vec<(&str, &str, &str, u64, bool)> = if dbus_available {
            vec![
                (
                    "dbus-run-session",
                    "wayland_gbm_always_sw",
                    primary_mount,
                    30,
                    false,
                ),
                ("direct", "wayland_gbm_always_sw", primary_mount, 20, false),
                ("direct", "wayland_gbm_always_sw", primary_mount, 15, true),
                ("direct", "wayland_gbm_always_sw", primary_mount, 15, false),
            ]
        } else {
            vec![
                ("direct", "wayland_gbm_always_sw", primary_mount, 25, false),
                ("direct", "wayland_gbm_always_sw", primary_mount, 15, true),
                ("direct", "wayland_gbm_always_sw", primary_mount, 15, false),
            ]
        };
        let mut attempt = 0usize;
        let mut last_reason = String::new();
        for (dbus_mode, env_variant, mount_mode, timeout_s, diagnostic) in variants {
            attempt += 1;
            self.expired("reference launch").map_err(ref_failed)?;
            let log_path = PathBuf::from("/tmp/hypr-nested.log");
            let _ = fs::remove_file(&log_path);
            let baseline: BTreeSet<String> = self
                .parent_clients()
                .unwrap_or_default()
                .into_iter()
                .map(|w| norm_address(&w.address))
                .collect();
            let mut proc = match self.spawn_nested_hyprland(
                env_variant,
                mount_mode,
                dbus_mode,
                &cfg,
                &log_path,
                diagnostic,
            ) {
                Ok(p) => p,
                Err(e) => {
                    last_reason =
                        format!("attempt {attempt} ({dbus_mode}/{env_variant}/{mount_mode}): {e}");
                    emit("reference_attempt", &last_reason);
                    continue;
                }
            };
            let root_pid = proc.pid;
            let t_spawn = Instant::now();
            let deadline = t_spawn + Duration::from_secs(timeout_s);
            let mut sig: Option<String> = None;
            let mut hypr_pid = 0u32;
            let mut exited = false;
            while Instant::now() < deadline {
                if !proc.alive() {
                    exited = true;
                    break;
                }
                if hypr_pid == 0 {
                    hypr_pid = self.find_hypr_pid(root_pid);
                }
                if let Some(found) = self.find_new_nested_sig(&existing_sigs) {
                    sig = Some(found);
                    break;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            if let Some(sig) = sig {
                let startup_sig_ms = t_spawn.elapsed().as_millis();
                if hypr_pid == 0 {
                    hypr_pid = self.find_hypr_pid(root_pid);
                }
                emit(
                    "reference_launch",
                    &format!(
                        "attempt={attempt} dbus_mode={dbus_mode} env_variant={env_variant} mount_mode={mount_mode} nested_sig={sig} hypr_pid={hypr_pid} root_pid={root_pid} startup_sig_ms={startup_sig_ms} log=/tmp/hypr-nested.log"
                    ),
                );
                // Wait for the outer nested Hyprland window in the parent.
                let mut peak_rss = 0u64;
                let mut peak_pss = 0u64;
                let outer_wait_ms = if diagnostic { 10000 } else { 15000 };
                let outer_deadline = Instant::now() + Duration::from_millis(outer_wait_ms);
                let mut outer: Option<ParentWindowInfo> = None;
                while Instant::now() < outer_deadline {
                    let roots = vec![root_pid];
                    self.sample_peak(&roots, &mut peak_rss, &mut peak_pss);
                    if let Ok(clients) = self.parent_clients() {
                        if let Some(found) = clients.into_iter().find(|w| {
                            w.mapped
                                && w.w > 0
                                && w.h > 0
                                && !baseline.contains(&norm_address(&w.address))
                        }) {
                            outer = Some(found);
                            break;
                        }
                    }
                    if !proc.alive() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(150));
                }
                let Some(outer) = outer else {
                    let summary = summarize_backend_log(&log_path);
                    let summary = if summary.is_empty() {
                        format!("log_tail={}", log_tail(&log_path, 8).join(" | "))
                    } else {
                        format!("backend_summary={summary}")
                    };
                    if diagnostic {
                        let wl = summarize_wayland_debug(&log_path);
                        if !wl.is_empty() {
                            emit("reference_wayland_debug", &wl);
                        }
                    }
                    let new_clients = self
                        .parent_clients()
                        .map(|clients| format_new_parent_clients(&clients, &baseline))
                        .unwrap_or_else(|e| format!("err={e}"));
                    let parent_ws = self.parent_active_workspace().unwrap_or(0);
                    emit(
                        "reference_attempt_clients",
                        &format!(
                            "attempt={attempt} parent_active_workspace={parent_ws} new_clients={new_clients}"
                        ),
                    );
                    kill_tree(root_pid);
                    proc.kill();
                    let _ = fs::copy(
                        &log_path,
                        self.trial_base
                            .join(format!("hypr-nested-attempt-{attempt}.log")),
                    );
                    last_reason = format!(
                        "attempt {attempt} ({dbus_mode}/{env_variant}/{mount_mode}, diagnostic={diagnostic}): nested Hyprland started (sig={sig}) but no outer parent window mapped; parent_clients={new_clients}; {summary}"
                    );
                    emit("reference_attempt", &last_reason);
                    continue;
                };
                if diagnostic {
                    // Diagnostic pass exists only to capture backend logs.
                    let summary = summarize_backend_log(&log_path);
                    kill_tree(root_pid);
                    proc.kill();
                    let _ = fs::copy(
                        &log_path,
                        self.trial_base
                            .join(format!("hypr-nested-attempt-{attempt}.log")),
                    );
                    last_reason = format!(
                        "attempt {attempt} ({dbus_mode}/{env_variant}/{mount_mode}, diagnostic=true): diagnostic launch mapped an outer window but is not used for measurement; backend_summary={summary}"
                    );
                    emit("reference_attempt", &last_reason);
                    continue;
                }
                let startup_outer_ms = t_spawn.elapsed().as_millis();
                let nested_wayland = match self.find_new_wayland_socket(&existing_wl) {
                    Some(sock) => sock,
                    None => {
                        let tail = log_tail(&log_path, 8).join(" | ");
                        kill_tree(root_pid);
                        proc.kill();
                        last_reason = format!(
                            "attempt {attempt} ({dbus_mode}/{env_variant}/{mount_mode}): nested Hyprland started but no new nested wayland socket found; log_tail={tail}"
                        );
                        emit("reference_attempt", &last_reason);
                        continue;
                    }
                };
                // Launch real unmodified foot inside nested Hyprland via hyprctl
                // dispatch exec (Omarchy-style exec path).
                let foot =
                    FootFixture::create(&self.trial_base, "hypr-foot", "bench-foot", "bench-foot")
                        .map_err(ref_failed)?;
                let cmd_str = format!(
                    "env XDG_RUNTIME_DIR={nrun} WAYLAND_DISPLAY={wl} HOME={home} XDG_CONFIG_HOME={config} XDG_CACHE_HOME={cache} TERM=xterm-256color LANG=C.UTF-8 LC_ALL=C.UTF-8 TMPDIR=/tmp/tmp {foot} --app-id {app} --title {title} -o {font} -o pad=0x0 -o csd.preferred=none -w 1280x720 -D {dir} /bin/sh {script}",
                    nrun = sh_quote(NESTED_RUN),
                    wl = sh_quote(&nested_wayland),
                    home = sh_quote(&foot.home.display().to_string()),
                    config = sh_quote(&foot.config.display().to_string()),
                    cache = sh_quote(&foot.cache.display().to_string()),
                    foot = sh_quote(&self.runtime.join("foot").display().to_string()),
                    app = sh_quote(&foot.app_id),
                    title = sh_quote(&foot.title),
                    font = sh_quote("font=DejaVu Sans Mono:size=8"),
                    dir = sh_quote(&foot.dir.display().to_string()),
                    script = sh_quote(&foot.script.display().to_string()),
                );
                let dispatch = format!("hl.dsp.exec_cmd({})", lua_quote(&cmd_str));
                let mut foot_launch_method = "hyprctl_dispatch_exec_cmd";
                let dispatch_res = self.nested_hyprctl(&sig, &["dispatch", &dispatch]);
                let mut dispatch_note = match &dispatch_res {
                    Ok(out) => sanitize(out.trim(), 120),
                    Err(e) => sanitize(e, 200),
                };
                let mut fallback_foot: Option<Proc> = None;
                if dispatch_res.is_err() {
                    // Bounded fallback: spawn foot directly with the nested
                    // socket as its Wayland display (method difference recorded).
                    foot_launch_method = "direct_spawn_fallback";
                    let mut cmd = Command::new(self.runtime.join("foot"));
                    cmd.arg("--app-id")
                        .arg(&foot.app_id)
                        .arg("--title")
                        .arg(&foot.title)
                        .arg("-o")
                        .arg("font=DejaVu Sans Mono:size=8")
                        .arg("-o")
                        .arg("pad=0x0")
                        .arg("-o")
                        .arg("csd.preferred=none")
                        .arg("-w")
                        .arg("1280x720")
                        .arg("-D")
                        .arg(&foot.dir)
                        .arg("/bin/sh")
                        .arg(&foot.script)
                        .env("XDG_RUNTIME_DIR", NESTED_RUN)
                        .env("WAYLAND_DISPLAY", &nested_wayland)
                        .env("HOME", &foot.home)
                        .env("XDG_CONFIG_HOME", &foot.config)
                        .env("XDG_CACHE_HOME", &foot.cache)
                        .env("TERM", "xterm-256color")
                        .env("LANG", "C.UTF-8")
                        .env("LC_ALL", "C.UTF-8")
                        .env("TMPDIR", "/tmp/tmp");
                    if let Ok(logf) = File::create(foot.dir.join("foot.log")) {
                        let errf = OpenOptions::new()
                            .append(true)
                            .open(foot.dir.join("foot.log"))
                            .unwrap_or_else(|_| File::open("/dev/null").unwrap());
                        cmd.stdout(Stdio::from(logf)).stderr(Stdio::from(errf));
                    }
                    if let Ok(p) = Proc::spawn(cmd, "hypr-foot") {
                        fallback_foot = Some(p);
                    }
                }
                let foot_deadline = Instant::now() + Duration::from_secs(30);
                let mut foot_pid = 0u32;
                let mut foot_ready = false;
                while Instant::now() < foot_deadline {
                    let roots = vec![root_pid];
                    self.sample_peak(&roots, &mut peak_rss, &mut peak_pss);
                    if foot_pid == 0 {
                        if let Some(found) = find_foot_pid(&foot.dir.display().to_string()) {
                            foot_pid = found;
                        }
                    }
                    if foot.ready.exists()
                        && (self.nested_clients_has(&sig, "bench-foot")
                            || foot_pid != 0 && proc_alive(foot_pid))
                    {
                        foot_ready = true;
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(150));
                }
                if !foot_ready {
                    let tail = log_tail(&log_path, 8).join(" | ");
                    let foot_log = log_tail(&foot.dir.join("foot.log"), 6).join(" | ");
                    kill_tree(root_pid);
                    if foot_pid != 0 {
                        kill_tree(foot_pid);
                    }
                    if let Some(mut f) = fallback_foot.take() {
                        f.kill();
                    }
                    proc.kill();
                    let _ = fs::copy(
                        &log_path,
                        self.trial_base
                            .join(format!("hypr-nested-attempt-{attempt}.log")),
                    );
                    last_reason = format!(
                        "attempt {attempt} ({dbus_mode}/{env_variant}/{mount_mode}): nested Hyprland started and outer window mapped but inner foot did not become ready (method={foot_launch_method} dispatch={dispatch_note}); hypr_log_tail={tail}; foot_log_tail={foot_log}"
                    );
                    emit("reference_attempt", &last_reason);
                    continue;
                }
                let startup_foot_ms = t_spawn.elapsed().as_millis();
                self.set(
                    "hyprland_version_banner",
                    self.nested_hyprctl(&sig, &["-j", "version"])
                        .unwrap_or_default()
                        .trim()
                        .to_string(),
                );
                self.set("hyprland_dbus_mode", dbus_mode);
                self.set("hyprland_env_variant", env_variant);
                self.set("hyprland_mount_variant", mount_mode);
                self.set("hyprland_attempts", attempt.to_string());
                self.set("hyprland_root_pid", root_pid.to_string());
                self.set("hyprland_pid", hypr_pid.to_string());
                self.set("hyprland_sig", sig.clone());
                self.set("hyprland_nested_wayland_socket", nested_wayland.clone());
                self.set("hyprland_outer_address", outer.address.clone());
                self.set("hyprland_outer_class", outer.class.clone());
                self.set("hyprland_outer_initial_class", outer.initial_class.clone());
                self.set("hyprland_outer_title", outer.title.clone());
                self.set("hyprland_outer_pid", outer.pid.to_string());
                self.set(
                    "hyprland_outer_geometry",
                    format!("{}x{}@{},{}", outer.w, outer.h, outer.x, outer.y),
                );
                self.set("hyprland_foot_pid", foot_pid.to_string());
                self.set("hyprland_foot_launch_method", foot_launch_method);
                self.set(
                    "hyprland_foot_dispatch_response",
                    sanitize(&dispatch_note, 200),
                );
                dispatch_note.clear();
                self.set("hyprland_startup_sig_ready_ms", startup_sig_ms.to_string());
                self.set("hyprland_startup_outer_ms", startup_outer_ms.to_string());
                self.set(
                    "hyprland_startup_foot_ready_ms",
                    startup_foot_ms.to_string(),
                );
                self.set("hyprland_startup_total_ms", startup_foot_ms.to_string());
                emit(
                    "hyprland_startup",
                    &format!(
                        "dbus_mode={dbus_mode} env_variant={env_variant} mount_mode={mount_mode} attempt={attempt} hypr_pid={hypr_pid} root_pid={root_pid} sig={sig} outer_class={:?} outer_title={:?} outer_pid={} outer_geometry={}x{}@{},{} foot_pid={foot_pid} foot_launch_method={foot_launch_method} sig_ready_ms={startup_sig_ms} outer_ms={startup_outer_ms} foot_ready_ms={startup_foot_ms} total_ms={startup_foot_ms}",
                        outer.class,
                        outer.title,
                        outer.pid,
                        outer.w,
                        outer.h,
                        outer.x,
                        outer.y,
                    ),
                );
                let _ = fs::copy(
                    &log_path,
                    self.trial_base
                        .join(format!("hypr-nested-attempt-{attempt}.log")),
                );
                return Ok(RefCandidate {
                    root: proc,
                    root_pid,
                    hypr_pid,
                    sig,
                    outer,
                    foot,
                    foot_pid,
                    fallback_foot,
                    dbus_mode: dbus_mode.to_string(),
                    env_variant: env_variant.to_string(),
                    peak_rss,
                    peak_pss,
                    startup_sig_ms,
                    startup_outer_ms,
                    startup_foot_ms,
                });
            }
            // Attempt failed before a nested instance signature appeared.
            let exited_note = if exited { "process exited" } else { "timeout" };
            let tail = log_tail(&log_path, 12).join(" | ");
            let alive_hypr = if hypr_pid != 0 && proc_alive(hypr_pid) {
                "yes"
            } else {
                "no"
            };
            kill_tree(root_pid);
            proc.kill();
            let _ = fs::copy(
                &log_path,
                self.trial_base
                    .join(format!("hypr-nested-attempt-{attempt}.log")),
            );
            last_reason = format!(
                "attempt {attempt} ({dbus_mode}/{env_variant}/{mount_mode}, {timeout_s}s): nested Hyprland did not expose a usable instance socket ({exited_note}; hypr_pid={hypr_pid} alive={alive_hypr}); log_tail={tail}"
            );
            emit("reference_attempt", &last_reason);
        }
        Err(ref_unavail(format!(
            "nested Hyprland 0.57.2 could not start inside the QEMU TCG guest after {attempt} bounded attempts: {last_reason}"
        )))
    }

    fn reference_phase(&mut self) {
        if let Err(e) = self.expired("reference") {
            self.set("reference_status", "FAIL");
            self.set("reference_reason", sanitize(&e, 500));
            emit(
                "reference_result",
                &format!("status=FAIL reason={}", sanitize(&e, 300)),
            );
            return;
        }
        emit(
            "reference_probe_start",
            "candidate=unmodified_pinned_Hyprland_0.57.2 nested_in_parent_Hyprland minimal_lua_config private_bus_if_staged scale=1 bitdepth=8 animations_off",
        );
        let mut cand = match self.launch_reference() {
            Ok(c) => c,
            Err(RefLaunchError::Unavailable(reason)) => {
                self.set("reference_status", "SKIP");
                self.set("reference_reason", sanitize(&reason, 900));
                let summary = summarize_backend_log(Path::new("/tmp/hypr-nested.log"));
                self.set("reference_backend_summary", sanitize(&summary, 1100));
                emit(
                    "reference_result",
                    &format!("status=SKIP reason={}", sanitize(&reason, 700)),
                );
                emit(
                    "reference_log",
                    &format!("hypr_nested_backend_summary={}", sanitize(&summary, 900)),
                );
                return;
            }
            Err(RefLaunchError::Failed(reason)) => {
                self.set("reference_status", "FAIL");
                self.set("reference_reason", sanitize(&reason, 700));
                emit(
                    "reference_result",
                    &format!("status=FAIL reason={}", sanitize(&reason, 600)),
                );
                return;
            }
        };
        let res = self.measure_reference(&mut cand);
        cand.cleanup();
        let dead_deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < dead_deadline {
            let root_alive = proc_alive(cand.root_pid);
            let hypr_alive = proc_alive(cand.hypr_pid);
            let foot_alive = cand.foot_pid != 0 && proc_alive(cand.foot_pid);
            if !root_alive && !hypr_alive && !foot_alive {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = fs::remove_dir_all(NESTED_RUN);
        std::thread::sleep(Duration::from_millis(300));
        match res {
            Ok(()) => {
                self.set("reference_status", "PASS");
                self.set("reference_reason", "nested Hyprland 0.57.2 desktop launched and measured in the same parent Hyprland + uinput + llvmpipe QEMU TCG guest");
                emit(
                    "reference_result",
                    &format!(
                        "status=PASS hypr_pid={} outer_class={:?} foot_pid={} dbus_mode={} env_variant={} startup_sig_ms={} startup_outer_ms={} startup_foot_ms={} startup_total_ms={}",
                        cand.hypr_pid,
                        cand.outer.class,
                        cand.foot_pid,
                        cand.dbus_mode,
                        cand.env_variant,
                        cand.startup_sig_ms,
                        cand.startup_outer_ms,
                        cand.startup_foot_ms,
                        cand.startup_foot_ms
                    ),
                );
            }
            Err(e) => {
                self.set("reference_status", "FAIL");
                self.set("reference_reason", sanitize(&e, 700));
                emit(
                    "reference_result",
                    &format!("status=FAIL reason={}", sanitize(&e, 600)),
                );
            }
        }
    }

    fn measure_reference(&mut self, cand: &mut RefCandidate) -> Result<(), String> {
        // Settle visible: parent active workspace 1 with outer window focused.
        self.parent_focus_workspace(1)?;
        self.parent_focus_window(&cand.outer)?;
        let ws_visible = self.parent_active_workspace()?;
        let active_visible = self.parent_active_window();
        emit(
            "hyprland_visible_parent",
            &format!(
                "active_workspace={ws_visible} active_window={:?} outer_workspace={} focus_steal_expected_for_visible_setup=yes",
                active_visible.as_ref().map(|w| (w.address.clone(), w.class.clone())),
                cand.outer.workspace
            ),
        );
        // Ensure inner foot is focused inside nested Hyprland.
        let mut inner_focus = self.nested_active_window(&cand.sig);
        if !inner_focus
            .as_ref()
            .is_some_and(|w| w.class.contains("bench-foot") || w.title.contains("bench-foot"))
        {
            let _ = self.nested_hyprctl(
                &cand.sig,
                &[
                    "dispatch",
                    "hl.dsp.focus({ window = \"class:bench-foot\" })",
                ],
            );
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                inner_focus = self.nested_active_window(&cand.sig);
                if inner_focus.as_ref().is_some_and(|w| {
                    w.class.contains("bench-foot") || w.title.contains("bench-foot")
                }) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        let inner_focus = self.nested_active_window(&cand.sig);
        emit(
            "hyprland_inner_focus",
            &format!(
                "active_inner={:?}",
                inner_focus
                    .as_ref()
                    .map(|w| (w.address.clone(), w.class.clone(), w.pid))
            ),
        );
        check(
            inner_focus
                .as_ref()
                .is_some_and(|w| w.class.contains("bench-foot") || w.title.contains("bench-foot")),
            format!(
                "nested Hyprland inner foot did not gain focus (active={:?})",
                inner_focus
                    .as_ref()
                    .map(|w| (w.class.clone(), w.title.clone()))
            ),
        )?;
        std::thread::sleep(Duration::from_millis(SETTLE_MS));

        // ---- Visible settled memory: compositor (Hyprland + private bus) vs
        // total including inner foot.
        let roots = cand.roots();
        let all = tree_sample(&roots);
        let foot_roots = if cand.foot_pid != 0 {
            vec![cand.foot_pid]
        } else {
            Vec::new()
        };
        let comp = if foot_roots.is_empty() {
            all.clone()
        } else {
            tree_sample_excluding(&roots, &foot_roots)
        };
        let foot = if foot_roots.is_empty() {
            TreeSample::default()
        } else {
            tree_sample(&foot_roots)
        };
        self.set(
            "hyprland_visible_compositor_rss_kib",
            comp.rss_kib.to_string(),
        );
        self.set(
            "hyprland_visible_compositor_pss_kib",
            comp.pss_kib.to_string(),
        );
        self.set(
            "hyprland_visible_compositor_pid_count",
            comp.pids.len().to_string(),
        );
        self.set("hyprland_visible_compositor_pids", pid_list(&comp.pids));
        self.set("hyprland_visible_foot_rss_kib", foot.rss_kib.to_string());
        self.set("hyprland_visible_foot_pss_kib", foot.pss_kib.to_string());
        self.set("hyprland_visible_total_rss_kib", all.rss_kib.to_string());
        self.set("hyprland_visible_total_pss_kib", all.pss_kib.to_string());
        self.set(
            "hyprland_visible_total_pid_count",
            all.pids.len().to_string(),
        );
        self.set("hyprland_visible_total_pids", pid_list(&all.pids));
        self.set("hyprland_startup_peak_rss_kib", cand.peak_rss.to_string());
        self.set("hyprland_startup_peak_pss_kib", cand.peak_pss.to_string());
        emit(
            "hyprland_memory",
            &format!(
                "state=visible scope=guest_tcg_synthetic compositor_rss_kib={} compositor_pss_kib={} compositor_pids=[{}] foot_rss_kib={} foot_pss_kib={} total_rss_kib={} total_pss_kib={} total_pids=[{}] startup_peak_rss_kib={} startup_peak_pss_kib={} services_note=private_dbus_daemon_included_in_compositor_tree",
                comp.rss_kib, comp.pss_kib, pid_list(&comp.pids), foot.rss_kib, foot.pss_kib,
                all.rss_kib, all.pss_kib, pid_list(&all.pids), cand.peak_rss, cand.peak_pss
            ),
        );

        // ---- Visible idle CPU over fixed guest interval.
        let (elapsed, ticks, cpu_ms, pct_x100) = self.measure_idle(&roots, IDLE_INTERVAL_MS);
        self.set("hyprland_visible_idle_window_ms", elapsed.to_string());
        self.set("hyprland_visible_idle_cpu_ticks", ticks.to_string());
        self.set("hyprland_visible_idle_cpu_ms", cpu_ms.to_string());
        self.set("hyprland_visible_idle_cpu_pct_x100", pct_x100.to_string());
        emit(
            "hyprland_idle_cpu",
            &format!(
                "state=visible window_ms={elapsed} ticks={ticks} clk_tck={} cpu_ms={cpu_ms} cpu_pct_x100={pct_x100} roots=[{}]",
                self.clk_tck,
                pid_list(&roots)
            ),
        );

        // ---- Visible task via identical uinput parent physical-like path.
        let mut foot_lines: Vec<String> = Vec::new();
        let uinput_start = Instant::now();
        self.send_uinput_taps(&[KEY_A, KEY_B, KEY_C, KEY_RETURN])?;
        foot_lines.push("abc".to_string());
        wait_proof_lines(
            &cand.foot.proof,
            &foot_lines,
            Duration::from_secs(20),
            "hyprland visible uinput",
        )?;
        let hypr_uinput_ms = uinput_start.elapsed().as_millis();
        self.set(
            "hyprland_visible_uinput_task_ms",
            hypr_uinput_ms.to_string(),
        );
        self.set("hyprland_visible_uinput_task_ok", "yes");
        self.set(
            "hyprland_visible_uinput_method",
            "same_parent_uinput_kernel_evdev_path",
        );
        emit(
            "hyprland_task",
            &format!(
                "visible_uinput_method=parent_uinput_kernel_evdev_via_parent_Hyprland_into_focused_nested_Hyprland_and_foot marker=abc keys=4 completion_ms={hypr_uinput_ms} proof_ok=yes"
            ),
        );

        // ---- Hidden placement + idle + operation.
        let rule = self.install_parent_hidden_rule(&cand.outer.class)?;
        self.set("hyprland_hidden_rule_install", rule.clone());
        self.parent_focus_workspace(2)?;
        let hidden_ws = self.parent_active_workspace()?;
        let hidden_active = self.parent_active_window();
        let clients_hidden = self.parent_clients()?;
        let outer_now = clients_hidden
            .iter()
            .find(|w| norm_address(&w.address) == norm_address(&cand.outer.address))
            .cloned();
        let outer_workspace_hidden = outer_now.as_ref().map(|w| w.workspace).unwrap_or(0);
        let focus_stolen = hidden_active
            .as_ref()
            .is_some_and(|a| norm_address(&a.address) == norm_address(&cand.outer.address));
        check(
            outer_workspace_hidden == 1,
            format!("hyprland hidden: outer window workspace={outer_workspace_hidden} expected 1"),
        )?;
        check(
            hidden_ws == 2,
            format!("hyprland hidden: parent active workspace={hidden_ws} expected 2"),
        )?;
        check(
            !focus_stolen,
            "hyprland hidden: parent focus stolen by hidden outer window",
        )?;
        let hidden_dwell_start = Instant::now();
        std::thread::sleep(Duration::from_millis(HIDDEN_DWELL_MS));
        let _ = hidden_dwell_start;
        let hidden_alive = proc_alive(cand.hypr_pid) || cand.root.alive();
        let foot_alive_hidden = cand.foot_pid == 0 || proc_alive(cand.foot_pid);
        let hidden_ws_after = self.parent_active_workspace()?;
        let hidden_active_after = self.parent_active_window();
        let focus_unchanged = match (&hidden_active, &hidden_active_after) {
            (None, None) => true,
            (Some(a), Some(b)) => norm_address(&a.address) == norm_address(&b.address),
            _ => false,
        };
        // Hidden settled memory + idle CPU (same fixed interval).
        let hidden_all = tree_sample(&roots);
        let hidden_comp = if foot_roots.is_empty() {
            hidden_all.clone()
        } else {
            tree_sample_excluding(&roots, &foot_roots)
        };
        let hid_foot = if foot_roots.is_empty() {
            TreeSample::default()
        } else {
            tree_sample(&foot_roots)
        };
        self.set(
            "hyprland_hidden_compositor_rss_kib",
            hidden_comp.rss_kib.to_string(),
        );
        self.set(
            "hyprland_hidden_compositor_pss_kib",
            hidden_comp.pss_kib.to_string(),
        );
        self.set("hyprland_hidden_foot_rss_kib", hid_foot.rss_kib.to_string());
        self.set("hyprland_hidden_foot_pss_kib", hid_foot.pss_kib.to_string());
        self.set(
            "hyprland_hidden_total_rss_kib",
            hidden_all.rss_kib.to_string(),
        );
        self.set(
            "hyprland_hidden_total_pss_kib",
            hidden_all.pss_kib.to_string(),
        );
        self.set("hyprland_hidden_total_pids", pid_list(&hidden_all.pids));
        let (h_elapsed, h_ticks, h_cpu_ms, h_pct_x100) =
            self.measure_idle(&roots, IDLE_INTERVAL_MS);
        self.set("hyprland_hidden_idle_window_ms", h_elapsed.to_string());
        self.set("hyprland_hidden_idle_cpu_ticks", h_ticks.to_string());
        self.set("hyprland_hidden_idle_cpu_ms", h_cpu_ms.to_string());
        self.set("hyprland_hidden_idle_cpu_pct_x100", h_pct_x100.to_string());
        self.set(
            "hyprland_hidden_window_workspace",
            outer_workspace_hidden.to_string(),
        );
        self.set(
            "hyprland_hidden_parent_active_workspace",
            hidden_ws.to_string(),
        );
        self.set(
            "hyprland_hidden_parent_active_workspace_after",
            hidden_ws_after.to_string(),
        );
        self.set(
            "hyprland_hidden_focus_stolen",
            if focus_stolen { "yes" } else { "no" },
        );
        self.set(
            "hyprland_hidden_focus_unchanged",
            if focus_unchanged { "yes" } else { "no" },
        );
        self.set(
            "hyprland_hidden_alive",
            if hidden_alive { "yes" } else { "no" },
        );
        self.set(
            "hyprland_hidden_foot_alive",
            if foot_alive_hidden { "yes" } else { "no" },
        );
        self.set("hyprland_hidden_rule_installed", "yes");
        emit(
            "hyprland_memory",
            &format!(
                "state=hidden scope=guest_tcg_synthetic compositor_rss_kib={} compositor_pss_kib={} foot_rss_kib={} foot_pss_kib={} total_rss_kib={} total_pss_kib={} total_pids=[{}] dwell_ms={} alive={} foot_alive={}",
                hidden_comp.rss_kib, hidden_comp.pss_kib, hid_foot.rss_kib, hid_foot.pss_kib,
                hidden_all.rss_kib, hidden_all.pss_kib, pid_list(&hidden_all.pids), HIDDEN_DWELL_MS,
                if hidden_alive { "yes" } else { "no" },
                if foot_alive_hidden { "yes" } else { "no" }
            ),
        );
        emit(
            "hyprland_hidden",
            &format!(
                "outer_class={:?} outer_workspace={} parent_active_workspace={} parent_active_workspace_after={} focus_stolen={} focus_unchanged={} rule_install={}",
                cand.outer.class,
                outer_workspace_hidden,
                hidden_ws,
                hidden_ws_after,
                if focus_stolen { "yes" } else { "no" },
                if focus_unchanged { "yes" } else { "no" },
                sanitize(&rule, 160)
            ),
        );
        emit(
            "hyprland_idle_cpu",
            &format!(
                "state=hidden window_ms={h_elapsed} ticks={h_ticks} clk_tck={} cpu_ms={h_cpu_ms} cpu_pct_x100={h_pct_x100} roots=[{}]",
                self.clk_tck,
                pid_list(&roots)
            ),
        );

        // Hidden task attempt: pinned Hyprland 0.57.2 has no target-bound
        // control input for a focused window on a hidden workspace. Probe the
        // documented Lua dispatch namespace with a bounded no-op attempt and
        // record the exact response; do not claim hidden task support.
        let probe_expr = "hl.dsp.send_key_state({ key = \"a\", state = \"pressed\" })";
        let probe_res = self.nested_hyprctl(&cand.sig, &["dispatch", probe_expr]);
        let hidden_task_probe = match &probe_res {
            Ok(out) => format!("response={}", sanitize(out.trim(), 160)),
            Err(e) => format!("error={}", sanitize(e, 220)),
        };
        self.set("hyprland_hidden_task", "NOT_RUN");
        self.set(
            "hyprland_hidden_task_reason",
            "pinned_Hyprland_0.57.2_has_no_target_bound_control_input_API_for_hidden_workspace_window;hidden_workspace_has_no_focused_window_and_outer_hidden_window_is_not_active",
        );
        self.set("hyprland_hidden_dispatch_probe", hidden_task_probe.clone());
        let hidden_ws_final = self.parent_active_workspace()?;
        let hidden_active_final = self.parent_active_window();
        let hidden_focus_final = match (&hidden_active, &hidden_active_final) {
            (None, None) => true,
            (Some(a), Some(b)) => norm_address(&a.address) == norm_address(&b.address),
            _ => false,
        };
        check(
            hidden_ws_final == 2,
            format!(
                "hyprland hidden task probe changed parent active workspace to {hidden_ws_final}"
            ),
        )?;
        self.set(
            "hyprland_hidden_task_parent_focus_unchanged",
            if hidden_focus_final { "yes" } else { "no" },
        );
        emit(
            "hyprland_hidden_task",
            &format!(
                "status=NOT_RUN reason=no_target_bound_control_input_for_hidden_window dispatch_probe={} parent_active_workspace_after={} parent_focus_unchanged={}",
                sanitize(&hidden_task_probe, 260),
                hidden_ws_final,
                if hidden_focus_final { "yes" } else { "no" }
            ),
        );

        // ---- Recovery comparison: Hyprland has no replaceable presentation
        // worker; killing the nested compositor loses the inner session.
        let foot_alive_before = cand.foot_pid == 0 || proc_alive(cand.foot_pid);
        let proof_before = fs::read_to_string(&cand.foot.proof).unwrap_or_default();
        let outer_before = cand.outer.address.clone();
        kill_tree(cand.root_pid);
        if cand.foot_pid != 0 {
            kill_tree(cand.foot_pid);
        }
        std::thread::sleep(Duration::from_millis(700));
        let hypr_alive_after = proc_alive(cand.hypr_pid) || proc_alive(cand.root_pid);
        let foot_alive_after = cand.foot_pid == 0 || proc_alive(cand.foot_pid);
        let outer_gone = self
            .parent_clients()
            .map(|clients| {
                !clients
                    .iter()
                    .any(|w| norm_address(&w.address) == norm_address(&outer_before))
            })
            .unwrap_or(false);
        let proof_after = fs::read_to_string(&cand.foot.proof).unwrap_or_default();
        self.set("hyprland_recovery", "not_applicable");
        self.set(
            "hyprland_recovery_reason",
            "Hyprland_nested_compositor_has_no_replaceable_presentation_worker_killing_process_loses_inner_session_and_clients",
        );
        self.set(
            "hyprland_recovery_hyprland_alive_after_kill",
            if hypr_alive_after { "yes" } else { "no" },
        );
        self.set(
            "hyprland_recovery_inner_foot_alive_before_kill",
            if foot_alive_before { "yes" } else { "no" },
        );
        self.set(
            "hyprland_recovery_inner_foot_alive_after_kill",
            if foot_alive_after { "yes" } else { "no" },
        );
        self.set(
            "hyprland_recovery_outer_window_gone",
            if outer_gone { "yes" } else { "no" },
        );
        self.set(
            "hyprland_recovery_inner_session_lost",
            if foot_alive_after || proof_after != proof_before {
                "no"
            } else {
                "yes"
            },
        );
        emit(
            "hyprland_recovery",
            &format!(
                "status=not_applicable hyprland_alive_after_kill={} inner_foot_alive_before_kill={} inner_foot_alive_after_kill={} outer_window_gone={} inner_session_lost={} proof_unchanged={} note=killing_nested_Hyprland_is_not_equivalent_to_pikes_worker_recovery_architectural_capability_not_timing_race",
                if hypr_alive_after { "yes" } else { "no" },
                if foot_alive_before { "yes" } else { "no" },
                if foot_alive_after { "yes" } else { "no" },
                if outer_gone { "yes" } else { "no" },
                if foot_alive_after || proof_after != proof_before { "no" } else { "yes" },
                if proof_after == proof_before { "yes" } else { "no" }
            ),
        );
        // Restore parent visible workspace for the next candidate.
        let _ = self.parent_focus_workspace(1);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Nested Pikes candidate
// ---------------------------------------------------------------------------

struct PikesCandidate {
    authority: Proc,
    auth_dir: PathBuf,
    auth_log: PathBuf,
    foot_a: Option<Proc>,
    foot_b: Option<Proc>,
    foot_a_pid: u32,
    foot_b_pid: u32,
    foot_a_fx: FootFixture,
}

impl PikesCandidate {
    fn cleanup(&mut self) {
        let _ = Bench::pikes_ctl(&self.auth_dir, "quit");
        let deadline = Instant::now() + Duration::from_secs(3);
        while self.authority.alive() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(40));
        }
        kill_tree(self.authority.pid);
        self.authority.kill();
        if let Some(mut f) = self.foot_a.take() {
            kill_tree(f.pid);
            f.kill();
        }
        if let Some(mut f) = self.foot_b.take() {
            kill_tree(f.pid);
            f.kill();
        }
    }
}

impl Drop for PikesCandidate {
    fn drop(&mut self) {
        kill_tree(self.authority.pid);
        if self.foot_a_pid != 0 {
            kill_tree(self.foot_a_pid);
        }
        if self.foot_b_pid != 0 {
            kill_tree(self.foot_b_pid);
        }
    }
}

impl Bench {
    fn spawn_pikes_authority(&mut self) -> Result<(Proc, PathBuf, PathBuf), String> {
        let dir = self.trial_base.join("pikes");
        let auth_dir = dir.join("auth");
        fs::create_dir_all(&auth_dir).map_err(|e| format!("mkdir pikes auth: {e}"))?;
        let log_out = dir.join("authority.out");
        let log_err = dir.join("authority.err");
        let stdout = File::create(&log_out).map_err(|e| format!("authority stdout: {e}"))?;
        let stderr = File::create(&log_err).map_err(|e| format!("authority stderr: {e}"))?;
        let exe_str = self.exe.display().to_string();
        let mut cmd = Command::new(&self.exe);
        cmd.arg("session")
            .arg("--runtime-dir")
            .arg(&auth_dir)
            .arg("--presenter")
            .arg("nested")
            .arg("--output-size")
            .arg(format!("{W}x{H}"))
            .arg("--wm")
            .arg("--input-source")
            .arg("--trusted-input-source")
            .arg(&self.exe)
            .arg("--trusted-locker")
            .arg(&self.exe)
            .arg("--trusted-controller")
            .arg(format!("{exe_str},capture,input"))
            .arg("--worker-stall-ms")
            .arg("2000")
            .arg("--worker-retire-grace-ms")
            .arg("15000")
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(stderr));
        let proc = Proc::spawn(cmd, "pikes-authority")?;
        Ok((proc, auth_dir, log_err))
    }

    fn spawn_pikes_foot(&self, auth_dir: &Path, fx: &FootFixture) -> Result<Proc, String> {
        let log = File::create(fx.dir.join("foot.log")).map_err(|e| format!("foot log: {e}"))?;
        let out = File::create(fx.dir.join("foot.out")).map_err(|e| format!("foot out: {e}"))?;
        let mut cmd = Command::new(self.tool("foot"));
        cmd.arg("--app-id")
            .arg(&fx.app_id)
            .arg("--title")
            .arg(&fx.title)
            .arg("-o")
            .arg("font=DejaVu Sans Mono:size=8")
            .arg("-o")
            .arg("pad=0x0")
            .arg("-o")
            .arg("csd.preferred=none")
            .arg("-w")
            .arg("1280x720")
            .arg("-D")
            .arg(&fx.dir)
            .arg("/bin/sh")
            .arg(&fx.script)
            .env("HOME", &fx.home)
            .env("XDG_CONFIG_HOME", &fx.config)
            .env("XDG_CACHE_HOME", &fx.cache)
            .env("XDG_DATA_HOME", fx.home.join("data"))
            .env("XDG_RUNTIME_DIR", auth_dir)
            .env("WAYLAND_DISPLAY", "wayland-0")
            .env("TERM", "xterm-256color")
            .env("LANG", "C.UTF-8")
            .env("LC_ALL", "C.UTF-8")
            .env("TMPDIR", "/tmp/tmp")
            .stdout(Stdio::from(out))
            .stderr(Stdio::from(log));
        Proc::spawn(cmd, "pikes-foot")
    }

    #[allow(clippy::too_many_arguments)]
    fn wait_pikes_foot_mapped(
        &mut self,
        auth_dir: &Path,
        app_id: &str,
        want_windows: usize,
        timeout: Duration,
        what: &str,
        roots: &[u32],
        peak_rss: &mut u64,
        peak_pss: &mut u64,
    ) -> Result<u64, String> {
        let deadline = Instant::now() + timeout;
        loop {
            self.sample_peak(roots, peak_rss, peak_pss);
            if let Ok(ws) = Self::pikes_inspect_workspace(auth_dir) {
                let windows = ws
                    .field("windows")
                    .and_then(JsonValue::as_array)
                    .unwrap_or(&[]);
                if let Some(found) = windows.iter().find(|w| {
                    w.field("app_id").and_then(JsonValue::as_str) == Some(app_id)
                        && w.field("window_id")
                            .and_then(JsonValue::as_u64)
                            .is_some_and(|id| id != 0)
                }) {
                    let id = found
                        .field("window_id")
                        .and_then(JsonValue::as_u64)
                        .unwrap_or(0);
                    let count = ws
                        .field("windows_total")
                        .and_then(JsonValue::as_u64)
                        .unwrap_or(0) as usize;
                    if count >= want_windows {
                        return Ok(id);
                    }
                }
            }
            if Instant::now() >= deadline {
                return Err(format!("timeout waiting for {what}"));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn wait_outer_pikes_window(
        &mut self,
        app_id: &str,
        timeout: Duration,
        roots: &[u32],
        peak_rss: &mut u64,
        peak_pss: &mut u64,
    ) -> Result<ParentWindowInfo, String> {
        let deadline = Instant::now() + timeout;
        loop {
            self.sample_peak(roots, peak_rss, peak_pss);
            if let Ok(clients) = self.parent_clients() {
                if let Some(found) = clients
                    .into_iter()
                    .find(|w| w.mapped && w.class == app_id && w.w == W && w.h == H)
                {
                    return Ok(found);
                }
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "timeout waiting for parent Pikes outer window class={app_id} {W}x{H}"
                ));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn pikes_setup(&mut self) -> Result<PikesCandidate, String> {
        self.expired("pikes setup")?;
        self.parent_focus_workspace(1)?;
        let t0 = Instant::now();
        let (authority, auth_dir, auth_log) = self.spawn_pikes_authority()?;
        let authority_pid = authority.pid;
        let ready_deadline = Instant::now() + Duration::from_secs(25);
        while !auth_dir.join("ready").exists() {
            if Instant::now() >= ready_deadline {
                return Err("timeout waiting for Pikes authority ready marker".to_string());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let mut peak_rss = 0u64;
        let mut peak_pss = 0u64;
        let st = Self::wait_pikes_status(
            &auth_dir,
            Duration::from_secs(35),
            "Pikes authority running with nested worker",
            |s| {
                s.get("phase").is_some_and(|v| v == "running")
                    && s.get("worker_presenter").is_some_and(|v| v == "nested")
                    && s.get("worker_pid").is_some_and(|v| v != "0")
                    && s.get("restoring").is_some_and(|v| v == "0")
            },
        )?;
        let authority_ready_ms = t0.elapsed().as_millis();
        self.sample_peak(&[authority_pid], &mut peak_rss, &mut peak_pss);
        let sid = st
            .get("authority_session_id")
            .cloned()
            .ok_or_else(|| "status missing authority_session_id".to_string())?;
        let app_id = format!("pikes-{sid}");
        self.set("pikes_authority_session_id", sid.clone());
        self.set("pikes_app_id", app_id.clone());
        self.set("pikes_authority_pid", authority_pid.to_string());
        self.set(
            "pikes_worker_pid_initial",
            st.get("worker_pid").cloned().unwrap_or_default(),
        );
        self.set("pikes_worker_stall_ms_court", "2000");
        self.set("pikes_worker_retire_grace_ms_court", "15000");
        let outer = self.wait_outer_pikes_window(
            &app_id,
            Duration::from_secs(35),
            &[authority_pid],
            &mut peak_rss,
            &mut peak_pss,
        )?;
        let outer_ms = t0.elapsed().as_millis();
        let outer_pid = outer.pid;
        // Spawn real unmodified foot inside the inner Pikes session.
        let foot_a_fx =
            FootFixture::create(&self.trial_base, "pikes-foot-a", "bench-foot", "bench-foot")?;
        let foot_a = self.spawn_pikes_foot(&auth_dir, &foot_a_fx)?;
        let foot_a_pid = foot_a.pid;
        let roots = vec![authority_pid, foot_a_pid];
        let _ = self.wait_pikes_foot_mapped(
            &auth_dir,
            "bench-foot",
            1,
            Duration::from_secs(35),
            "Pikes inner foot mapped",
            &roots,
            &mut peak_rss,
            &mut peak_pss,
        )?;
        wait_file_contains(
            &foot_a_fx.ready,
            "ready",
            Duration::from_secs(20),
            "Pikes inner foot ready",
        )?;
        let total_ms = t0.elapsed().as_millis();
        // Wait for status accepted/mapped counts and focus on the first window.
        Self::wait_pikes_status(
            &auth_dir,
            Duration::from_secs(20),
            "Pikes inner foot status mapped/focused",
            |s| {
                s.get("wm_windows")
                    .and_then(|v| v.parse::<usize>().ok())
                    .is_some_and(|n| n >= 1)
                    && s.get("accepted_connections")
                        .and_then(|v| v.parse::<u64>().ok())
                        .is_some_and(|n| n >= 1)
            },
        )?;
        // Ensure the authority reports keyboard focus on the foot window.
        let focus_deadline = Instant::now() + Duration::from_secs(8);
        let mut foot_focused = false;
        while Instant::now() < focus_deadline {
            if let Ok(ws) = Self::pikes_inspect_workspace(&auth_dir) {
                let focused = ws
                    .field("windows")
                    .and_then(JsonValue::as_array)
                    .unwrap_or(&[])
                    .iter()
                    .any(|w| {
                        w.field("app_id").and_then(JsonValue::as_str) == Some("bench-foot")
                            && w.field("focused").and_then(JsonValue::as_bool) == Some(true)
                    });
                if focused {
                    foot_focused = true;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if !foot_focused {
            return Err("Pikes inner foot did not gain authority keyboard focus".to_string());
        }
        let roots_settle = vec![authority_pid, foot_a_pid];
        self.sample_peak(&roots_settle, &mut peak_rss, &mut peak_pss);
        self.set(
            "pikes_startup_authority_ready_ms",
            authority_ready_ms.to_string(),
        );
        self.set("pikes_startup_outer_ms", outer_ms.to_string());
        let foot_ms = total_ms.saturating_sub(outer_ms);
        self.set("pikes_startup_foot_ready_ms", foot_ms.to_string());
        self.set("pikes_startup_total_ms", total_ms.to_string());
        self.set("pikes_startup_peak_rss_kib", peak_rss.to_string());
        self.set("pikes_startup_peak_pss_kib", peak_pss.to_string());
        self.set("pikes_outer_address_initial", outer.address.clone());
        self.set("pikes_outer_pid_initial", outer_pid.to_string());
        self.set(
            "pikes_outer_geometry_initial",
            format!("{}x{}@{},{}", outer.w, outer.h, outer.x, outer.y),
        );
        emit(
            "pikes_startup",
            &format!(
                "authority_pid={authority_pid} worker_pid={:?} session_id={sid} app_id={app_id} outer_window={} pid={} geometry={}x{}@{},{} foot_pid={foot_a_pid} authority_ready_ms={authority_ready_ms} outer_ready_ms={outer_ms} foot_ready_ms={foot_ms} total_ms={total_ms} startup_peak_rss_kib={peak_rss} startup_peak_pss_kib={peak_pss}",
                self.metrics.get("pikes_worker_pid_initial"),
                outer.address,
                outer.pid,
                outer.w,
                outer.h,
                outer.x,
                outer.y
            ),
        );
        Ok(PikesCandidate {
            authority,
            auth_dir,
            auth_log,
            foot_a: Some(foot_a),
            foot_b: None,
            foot_a_pid,
            foot_b_pid: 0,
            foot_a_fx,
        })
    }

    fn pikes_find_window_id(auth_dir: &Path, app_id: &str) -> Result<(u64, bool), String> {
        let ws = Self::pikes_inspect_workspace(auth_dir)?;
        let windows = ws
            .field("windows")
            .and_then(JsonValue::as_array)
            .unwrap_or(&[]);
        let entry = windows
            .iter()
            .find(|w| w.field("app_id").and_then(JsonValue::as_str) == Some(app_id))
            .ok_or_else(|| format!("window app_id {app_id} missing from inspect workspace"))?;
        let id = entry
            .field("window_id")
            .and_then(JsonValue::as_u64)
            .ok_or_else(|| format!("window_id missing for {app_id}"))?;
        let focused = entry
            .field("focused")
            .and_then(JsonValue::as_bool)
            .unwrap_or(false);
        Ok((id, focused))
    }

    fn pikes_focused_window(auth_dir: &Path) -> Result<(String, u64), String> {
        let ws = Self::pikes_inspect_workspace(auth_dir)?;
        let windows = ws
            .field("windows")
            .and_then(JsonValue::as_array)
            .unwrap_or(&[]);
        for w in windows {
            if w.field("focused").and_then(JsonValue::as_bool) == Some(true) {
                let app = w
                    .field("app_id")
                    .and_then(JsonValue::as_str)
                    .unwrap_or("")
                    .to_string();
                let id = w
                    .field("window_id")
                    .and_then(JsonValue::as_u64)
                    .unwrap_or(0);
                return Ok((app, id));
            }
        }
        Err("no focused inner window in inspect workspace".to_string())
    }

    fn pikes_phase(&mut self) -> Result<(), String> {
        let mut st = self.pikes_setup()?;
        let res = self.pikes_run(&mut st);
        let authority_pid = st.authority.pid;
        let foot_a_pid = st.foot_a_pid;
        let foot_b_pid = st.foot_b_pid;
        st.cleanup();
        let dead_deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < dead_deadline {
            let any_alive = proc_alive(authority_pid)
                || proc_alive(foot_a_pid)
                || (foot_b_pid != 0 && proc_alive(foot_b_pid));
            if !any_alive {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        // Wait for the outer window to disappear from the parent.
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if self
                .parent_clients()
                .map(|c| c.iter().all(|w| !w.class.starts_with("pikes-")))
                .unwrap_or(true)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(80));
        }
        let _ = self.parent_focus_workspace(1);
        res
    }

    fn pikes_run(&mut self, st: &mut PikesCandidate) -> Result<(), String> {
        let auth_dir = st.auth_dir.clone();
        let authority_pid = st.authority.pid;
        let foot_a_pid = st.foot_a_pid;
        let app_id = self
            .metrics
            .get("pikes_app_id")
            .cloned()
            .ok_or_else(|| "missing pikes_app_id metric".to_string())?;
        let session = self
            .metrics
            .get("pikes_authority_session_id")
            .cloned()
            .ok_or_else(|| "missing pikes_authority_session_id metric".to_string())?;
        let roots = vec![authority_pid, foot_a_pid];
        let mut peak_rss = 0u64;
        let mut peak_pss = 0u64;
        let outer = self.wait_outer_pikes_window(
            &app_id,
            Duration::from_secs(10),
            &roots,
            &mut peak_rss,
            &mut peak_pss,
        )?;
        // Visible setup: parent workspace 1 focused on the outer Pikes window.
        self.parent_focus_workspace(1)?;
        self.parent_focus_window(&outer)?;
        let parent_active = self.parent_active_window();
        emit(
            "pikes_visible_parent",
            &format!(
                "active_workspace={} active_window={:?} outer_workspace={}",
                self.parent_active_workspace()?,
                parent_active
                    .as_ref()
                    .map(|w| (w.address.clone(), w.class.clone())),
                outer.workspace
            ),
        );
        std::thread::sleep(Duration::from_millis(SETTLE_MS));

        // ---- Visible settled memory.
        let comp = tree_sample(&[authority_pid]);
        let foot = tree_sample(&[foot_a_pid]);
        let total = tree_sample(&roots);
        self.set("pikes_visible_compositor_rss_kib", comp.rss_kib.to_string());
        self.set("pikes_visible_compositor_pss_kib", comp.pss_kib.to_string());
        self.set(
            "pikes_visible_compositor_pid_count",
            comp.pids.len().to_string(),
        );
        self.set("pikes_visible_compositor_pids", pid_list(&comp.pids));
        self.set("pikes_visible_foot_rss_kib", foot.rss_kib.to_string());
        self.set("pikes_visible_foot_pss_kib", foot.pss_kib.to_string());
        self.set("pikes_visible_total_rss_kib", total.rss_kib.to_string());
        self.set("pikes_visible_total_pss_kib", total.pss_kib.to_string());
        self.set(
            "pikes_visible_total_pid_count",
            total.pids.len().to_string(),
        );
        self.set("pikes_visible_total_pids", pid_list(&total.pids));
        emit(
            "pikes_memory",
            &format!(
                "state=visible scope=guest_tcg_synthetic compositor_rss_kib={} compositor_pss_kib={} compositor_pids=[{}] foot_rss_kib={} foot_pss_kib={} total_rss_kib={} total_pss_kib={} total_pids=[{}] process_model=authority_plus_replaceable_nested_presenter_worker_plus_foot_child_of_coordinator",
                comp.rss_kib,
                comp.pss_kib,
                pid_list(&comp.pids),
                foot.rss_kib,
                foot.pss_kib,
                total.rss_kib,
                total.pss_kib,
                pid_list(&total.pids)
            ),
        );

        // ---- Visible idle CPU (same fixed interval, same root set).
        let (elapsed, ticks, cpu_ms, pct_x100) = self.measure_idle(&roots, IDLE_INTERVAL_MS);
        self.set("pikes_visible_idle_window_ms", elapsed.to_string());
        self.set("pikes_visible_idle_cpu_ticks", ticks.to_string());
        self.set("pikes_visible_idle_cpu_ms", cpu_ms.to_string());
        self.set("pikes_visible_idle_cpu_pct_x100", pct_x100.to_string());
        emit(
            "pikes_idle_cpu",
            &format!(
                "state=visible window_ms={elapsed} ticks={ticks} clk_tck={} cpu_ms={cpu_ms} cpu_pct_x100={pct_x100} roots=[{}]",
                self.clk_tck,
                pid_list(&roots)
            ),
        );

        if self.tool("foot").is_file() && st.foot_a.is_none() {
            return Err("Pikes foot A missing".to_string());
        }

        // ---- Visible task via identical parent uinput kernel path.
        let mut expected_a: Vec<String> = Vec::new();
        let uinput_start = Instant::now();
        self.send_uinput_taps(&[KEY_A, KEY_B, KEY_C, KEY_RETURN])?;
        expected_a.push("abc".to_string());
        wait_proof_lines(
            &st.foot_a_fx.proof,
            &expected_a,
            Duration::from_secs(20),
            "Pikes visible uinput",
        )?;
        let pikes_uinput_ms = uinput_start.elapsed().as_millis();
        self.set("pikes_visible_uinput_task_ms", pikes_uinput_ms.to_string());
        self.set("pikes_visible_uinput_task_ok", "yes");
        self.set(
            "pikes_visible_uinput_method",
            "same_parent_uinput_kernel_evdev_via_parent_Hyprland_and_nested_presenter_forwarder",
        );
        emit(
            "pikes_task",
            &format!(
                "visible_uinput_method=parent_uinput_kernel_evdev_via_parent_Hyprland_nested_presenter_authority_into_focused_foot marker=abc keys=4 completion_ms={pikes_uinput_ms} proof_ok=yes"
            ),
        );

        // ---- Visible internal target-bound control input workflow.
        let (window_a, focused_a) = Self::pikes_find_window_id(&auth_dir, "bench-foot")?;
        check(
            focused_a,
            "Pikes bench-foot not focused before control input",
        )?;
        if self.tool("foot").is_file() && st.foot_a.is_none() {
            return Err("Pikes foot A missing".to_string());
        }
        let control_start = Instant::now();
        let (_, events, replies) = Self::pikes_type_via_control(
            &auth_dir,
            window_a,
            &session,
            &[KEY_D, KEY_E, KEY_F, KEY_RETURN],
        )?;
        expected_a.push("def".to_string());
        wait_proof_lines(
            &st.foot_a_fx.proof,
            &expected_a,
            Duration::from_secs(20),
            "Pikes visible control input",
        )?;
        let pikes_control_ms = control_start.elapsed().as_millis();
        self.set(
            "pikes_visible_control_task_ms",
            pikes_control_ms.to_string(),
        );
        self.set("pikes_visible_control_task_ok", "yes");
        self.set(
            "pikes_visible_control_dispatched_events",
            events.to_string(),
        );
        self.set(
            "pikes_visible_control_method",
            "authority_control_protocol_v5_authorized_target_bound_input",
        );
        self.set("pikes_visible_control_replies", replies.len().to_string());
        emit(
            "pikes_task",
            &format!(
                "visible_control_method=authority_control_protocol_v5_target_bound_input window_id={window_a} session={session} marker=def requests={} dispatched_events={events} completion_ms={pikes_control_ms} proof_ok=yes",
                replies.len()
            ),
        );

        // ---- Hidden placement/operation for Pikes (same single-inner-foot
        // workload as the Hyprland reference).
        let mut focused_id = window_a;
        let mut focused_proof = st.foot_a_fx.proof.clone();
        let mut expected_focused = expected_a.clone();
        let rule_info = self.install_parent_hidden_rule(&app_id)?;
        self.set("pikes_hidden_rule_install", rule_info.clone());
        let active_ws_before_hide = self.parent_active_workspace()?;
        let active_before_hide = self.parent_active_window();
        self.parent_focus_workspace(2)?;
        let hidden_ws = self.parent_active_workspace()?;
        let hidden_active = self.parent_active_window();
        let outer_hidden = self
            .parent_clients()?
            .into_iter()
            .find(|w| norm_address(&w.address) == norm_address(&outer.address));
        let outer_ws = outer_hidden.as_ref().map(|w| w.workspace).unwrap_or(0);
        let focus_stolen = hidden_active
            .as_ref()
            .is_some_and(|a| norm_address(&a.address) == norm_address(&outer.address));
        check(
            outer_ws == 1,
            format!("Pikes hidden: outer window workspace={outer_ws} expected 1"),
        )?;
        check(
            hidden_ws == 2,
            format!("Pikes hidden: parent active workspace={hidden_ws} expected 2"),
        )?;
        check(!focus_stolen, "Pikes hidden: parent focus stolen")?;
        self.set("pikes_hidden_window_workspace", outer_ws.to_string());
        self.set(
            "pikes_hidden_parent_active_workspace_before_switch",
            active_ws_before_hide.to_string(),
        );
        self.set(
            "pikes_hidden_parent_active_workspace",
            hidden_ws.to_string(),
        );
        self.set(
            "pikes_hidden_parent_active_window_before_switch",
            active_before_hide
                .as_ref()
                .map(|w| w.class.clone())
                .unwrap_or_else(|| "none".to_string()),
        );
        self.set(
            "pikes_hidden_focus_stolen",
            if focus_stolen { "yes" } else { "no" },
        );

        // Hidden task via target-bound control input (works without worker or
        // parent presentation) and hidden liveness check.
        let hidden_epoch_before = Self::pikes_status(&auth_dir)?
            .get("epoch")
            .cloned()
            .unwrap_or_default();
        let hidden_worker_before = Self::pikes_status(&auth_dir)?
            .get("worker_pid")
            .cloned()
            .unwrap_or_default();
        let hidden_restarts_before = Self::pikes_status(&auth_dir)?
            .get("restarts")
            .cloned()
            .unwrap_or_default();
        let log_text_before = fs::read_to_string(&st.auth_log).unwrap_or_default();
        let hidden_log_count_before = log_text_before
            .lines()
            .filter(|l| l.contains("parent_visibility state=hidden"))
            .count();
        let hidden_task_start = Instant::now();
        let (_, hidden_events, _) = Self::pikes_type_via_control(
            &auth_dir,
            focused_id,
            &session,
            &[KEY_G, KEY_H, KEY_I, KEY_RETURN],
        )?;
        expected_focused.push("ghi".to_string());
        wait_proof_lines(
            &focused_proof,
            &expected_focused,
            Duration::from_secs(20),
            "Pikes hidden control input",
        )?;
        let hidden_task_ms = hidden_task_start.elapsed().as_millis();
        let hidden_ws_after_task = self.parent_active_workspace()?;
        let hidden_active_after_task = self.parent_active_window();
        let hidden_task_focus_unchanged = match (&hidden_active, &hidden_active_after_task) {
            (None, None) => true,
            (Some(a), Some(b)) => norm_address(&a.address) == norm_address(&b.address),
            _ => false,
        };
        check(
            hidden_ws_after_task == 2,
            format!("Pikes hidden task changed parent active workspace to {hidden_ws_after_task}"),
        )?;
        check(
            hidden_task_focus_unchanged,
            "Pikes hidden task stole parent focus",
        )?;
        self.set("pikes_hidden_task_ms", hidden_task_ms.to_string());
        self.set("pikes_hidden_task_ok", "yes");
        self.set(
            "pikes_hidden_task_dispatched_events",
            hidden_events.to_string(),
        );
        self.set(
            "pikes_hidden_task_parent_workspace_after",
            hidden_ws_after_task.to_string(),
        );
        self.set(
            "pikes_hidden_task_parent_focus_unchanged",
            if hidden_task_focus_unchanged {
                "yes"
            } else {
                "no"
            },
        );
        emit(
            "pikes_hidden",
            &format!(
                "outer_app_id={app_id} outer_workspace={outer_ws} parent_active_workspace={hidden_ws} parent_active_workspace_after_task={hidden_ws_after_task} focus_stolen={} task_method=authority_control_protocol_v5_target_bound_input marker=ghi requests=4 dispatched_events={hidden_events} task_ms={hidden_task_ms} parent_focus_unchanged={} rule_install={}",
                if focus_stolen { "yes" } else { "no" },
                if hidden_task_focus_unchanged { "yes" } else { "no" },
                sanitize(&rule_info, 160)
            ),
        );

        // Hidden dwell past the court worker-stall interval (2000 ms) with
        // status/epoch checks and hidden visibility log observation.
        let dwell_start = Instant::now();
        let mut epoch_stable = true;
        let mut worker_stable = true;
        let mut restarts_stable = true;
        let mut phase_running = true;
        while dwell_start.elapsed() < Duration::from_millis(HIDDEN_DWELL_MS) {
            let s = Self::pikes_status(&auth_dir)?;
            if s.get("epoch").map(String::as_str) != Some(hidden_epoch_before.as_str()) {
                epoch_stable = false;
            }
            if s.get("worker_pid").map(String::as_str) != Some(hidden_worker_before.as_str()) {
                worker_stable = false;
            }
            if s.get("restarts").map(String::as_str) != Some(hidden_restarts_before.as_str()) {
                restarts_stable = false;
            }
            if s.get("phase").map(String::as_str) != Some("running")
                || s.get("presenter_closed").map(String::as_str) != Some("0")
            {
                phase_running = false;
            }
            std::thread::sleep(Duration::from_millis(120));
        }
        // Wait bounded for the informational hidden-parent visibility log.
        let log_deadline = Instant::now() + Duration::from_secs(3);
        let mut hidden_log_count = hidden_log_count_before;
        while Instant::now() < log_deadline {
            let text = fs::read_to_string(&st.auth_log).unwrap_or_default();
            let count = text
                .lines()
                .filter(|l| l.contains("parent_visibility state=hidden"))
                .count();
            hidden_log_count = hidden_log_count.max(count);
            if count > hidden_log_count_before {
                break;
            }
            std::thread::sleep(Duration::from_millis(120));
        }
        check(
            epoch_stable && worker_stable && restarts_stable && phase_running,
            format!(
                "Pikes hidden liveness failed: epoch_stable={epoch_stable} worker_stable={worker_stable} restarts_stable={restarts_stable} phase_running={phase_running}"
            ),
        )?;
        let hidden_dwell_ms = dwell_start.elapsed().as_millis();
        self.set("pikes_hidden_dwell_ms", hidden_dwell_ms.to_string());
        self.set("pikes_hidden_epoch_before", hidden_epoch_before.clone());
        self.set(
            "pikes_hidden_epoch_after",
            Self::pikes_status(&auth_dir)?
                .get("epoch")
                .cloned()
                .unwrap_or_default(),
        );
        self.set(
            "pikes_hidden_worker_pid_before",
            hidden_worker_before.clone(),
        );
        self.set(
            "pikes_hidden_worker_pid_after",
            Self::pikes_status(&auth_dir)?
                .get("worker_pid")
                .cloned()
                .unwrap_or_default(),
        );
        self.set("pikes_hidden_worker_restarted", "no");
        self.set("pikes_hidden_epoch_advanced", "no");
        self.set(
            "pikes_hidden_parent_visibility_hidden_log_delta",
            hidden_log_count
                .saturating_sub(hidden_log_count_before)
                .to_string(),
        );
        self.set("pikes_hidden_stable", "yes");

        // Hidden settled memory + idle CPU over the same fixed interval
        // (same one inner foot workload as the Hyprland reference).
        let hidden_comp = tree_sample(&[authority_pid]);
        let hidden_foot_total = tree_sample(&[foot_a_pid]);
        let hidden_total = tree_sample(&roots);
        self.set(
            "pikes_hidden_compositor_rss_kib",
            hidden_comp.rss_kib.to_string(),
        );
        self.set(
            "pikes_hidden_compositor_pss_kib",
            hidden_comp.pss_kib.to_string(),
        );
        self.set(
            "pikes_hidden_foot_rss_kib",
            hidden_foot_total.rss_kib.to_string(),
        );
        self.set(
            "pikes_hidden_foot_pss_kib",
            hidden_foot_total.pss_kib.to_string(),
        );
        self.set(
            "pikes_hidden_total_rss_kib",
            hidden_total.rss_kib.to_string(),
        );
        self.set(
            "pikes_hidden_total_pss_kib",
            hidden_total.pss_kib.to_string(),
        );
        self.set("pikes_hidden_total_pids", pid_list(&hidden_total.pids));
        let (h_elapsed, h_ticks, h_cpu_ms, h_pct_x100) =
            self.measure_idle(&roots, IDLE_INTERVAL_MS);
        self.set("pikes_hidden_idle_window_ms", h_elapsed.to_string());
        self.set("pikes_hidden_idle_cpu_ticks", h_ticks.to_string());
        self.set("pikes_hidden_idle_cpu_ms", h_cpu_ms.to_string());
        self.set("pikes_hidden_idle_cpu_pct_x100", h_pct_x100.to_string());
        emit(
            "pikes_memory",
            &format!(
                "state=hidden scope=guest_tcg_synthetic compositor_rss_kib={} compositor_pss_kib={} foot_rss_kib={} foot_pss_kib={} total_rss_kib={} total_pss_kib={} total_pids=[{}] dwell_ms={hidden_dwell_ms} stable=yes hidden_visibility_log_delta={} note=same_one_inner_foot_workload_as_reference_visible_and_hidden",
                hidden_comp.rss_kib,
                hidden_comp.pss_kib,
                hidden_foot_total.rss_kib,
                hidden_foot_total.pss_kib,
                hidden_total.rss_kib,
                hidden_total.pss_kib,
                pid_list(&hidden_total.pids),
                hidden_log_count.saturating_sub(hidden_log_count_before)
            ),
        );
        emit(
            "pikes_idle_cpu",
            &format!(
                "state=hidden window_ms={h_elapsed} ticks={h_ticks} clk_tck={} cpu_ms={h_cpu_ms} cpu_pct_x100={h_pct_x100} roots=[{}]",
                self.clk_tck,
                pid_list(&roots)
            ),
        );

        // ---- Second inner window for wrong-target isolation (after all
        // one-foot memory/CPU measurements so both candidates share the same
        // worker workload window).
        let foot_b_fx = FootFixture::create(
            &self.trial_base,
            "pikes-foot-b",
            "bench-other",
            "bench-other",
        )?;
        let foot_b = self.spawn_pikes_foot(&auth_dir, &foot_b_fx)?;
        let foot_b_pid = foot_b.pid;
        st.foot_b_pid = foot_b_pid;
        let roots2 = vec![authority_pid, foot_a_pid, foot_b_pid];
        let mut peak_b_rss = 0u64;
        let mut peak_b_pss = 0u64;
        self.wait_pikes_foot_mapped(
            &auth_dir,
            "bench-other",
            2,
            Duration::from_secs(30),
            "Pikes second inner window mapped",
            &roots2,
            &mut peak_b_rss,
            &mut peak_b_pss,
        )?;
        wait_file_contains(
            &foot_b_fx.ready,
            "ready",
            Duration::from_secs(20),
            "Pikes second foot ready",
        )?;
        st.foot_b = Some(foot_b);
        // Wait for a deterministic focused window after the second map.
        let focus_deadline = Instant::now() + Duration::from_secs(8);
        let mut focused = Self::pikes_focused_window(&auth_dir);
        while Instant::now() < focus_deadline {
            if matches!(&focused, Ok((app, _)) if app == "bench-foot" || app == "bench-other") {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
            focused = Self::pikes_focused_window(&auth_dir);
        }
        let (focused_app, new_focused_id) = focused?;
        focused_id = new_focused_id;
        focused_proof = if focused_app == "bench-other" {
            foot_b_fx.proof.clone()
        } else {
            st.foot_a_fx.proof.clone()
        };
        expected_focused = fs::read_to_string(&focused_proof)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect();
        let (other_app, other_id) = if focused_app == "bench-foot" {
            (
                "bench-other",
                Self::pikes_find_window_id(&auth_dir, "bench-other")?.0,
            )
        } else {
            ("bench-foot", window_a)
        };
        let other_proof = if other_app == "bench-other" {
            foot_b_fx.proof.clone()
        } else {
            st.foot_a_fx.proof.clone()
        };
        let other_before = fs::read_to_string(&other_proof).unwrap_or_default();
        let focused_before = fs::read_to_string(&focused_proof).unwrap_or_default();
        let wrong_reply = Self::pikes_input_key(&auth_dir, other_id, &session, u32::from(KEY_A))?;
        let wrong_ok = wrong_reply
            .field("ok")
            .and_then(JsonValue::as_bool)
            .unwrap_or(true);
        let wrong_err = wrong_reply
            .field("error")
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .to_string();
        std::thread::sleep(Duration::from_millis(200));
        let other_after = fs::read_to_string(&other_proof).unwrap_or_default();
        let focused_after = fs::read_to_string(&focused_proof).unwrap_or_default();
        check(
            !wrong_ok && wrong_err == "not_focused",
            format!(
                "wrong-target control input expected not_focused rejection: ok={wrong_ok} error={wrong_err}"
            ),
        )?;
        check(
            other_after == other_before && focused_after == focused_before,
            format!(
                "wrong-target control input changed proof files: other_changed={} focused_changed={}",
                other_after != other_before,
                focused_after != focused_before
            ),
        )?;
        self.set("pikes_wrong_target_target_app", other_app);
        self.set("pikes_wrong_target_focused_app", focused_app.clone());
        self.set("pikes_wrong_target_result", "not_focused_rejected");
        self.set("pikes_wrong_target_rejected", "yes");
        self.set("pikes_wrong_target_wrong_window_delivery", "no");
        self.set("pikes_wrong_target_proof_unchanged", "yes");
        emit(
            "pikes_wrong_target",
            &format!(
                "method=authority_control_protocol_v5_target_bound_input focused_app={focused_app} target_app={other_app} focused_window_id={focused_id} target_window_id={other_id} response_ok=no error={wrong_err} proof_other_unchanged=yes proof_focused_unchanged=yes wrong_window_delivery=no capability_note=Hyprland_0.57.2_lacks_equivalent_target_bound_control_input_not_a_numeric_race"
            ),
        );

        // ---- Hidden presentation-worker recovery with inner session, PID and
        // placement preservation and continued target-bound task.
        self.expired("pikes recovery")?;
        let st_before = Self::pikes_status(&auth_dir)?;
        let old_epoch = st_before
            .get("epoch")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        let old_worker_pid = st_before
            .get("worker_pid")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0);
        check(old_worker_pid != 0, "missing worker pid before recovery")?;
        let conns_before = st_before
            .get("active_connection_ids")
            .cloned()
            .unwrap_or_default();
        let accepted_before = st_before
            .get("accepted_connections")
            .cloned()
            .unwrap_or_default();
        let foot_a_alive_before = proc_alive(foot_a_pid);
        let foot_b_alive_before = proc_alive(foot_b_pid);
        let latest_before = wait_headless_quiet(&auth_dir, Duration::from_secs(15))?;
        self.set("pikes_recovery_pre_kill_frame_quiet", "yes");
        let old_outer_address = outer.address.clone();
        let old_outer_pid = outer.pid;
        let kill_start = Instant::now();
        kill9(old_worker_pid)?;
        let st_new = Self::wait_pikes_status(
            &auth_dir,
            Duration::from_secs(40),
            "Pikes worker recovery after hidden kill",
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
                    && pid != old_worker_pid
                    && epoch > old_epoch
                    && s.get("phase").is_some_and(|v| v == "running")
                    && s.get("restoring").is_some_and(|v| v == "0")
            },
        )?;
        let recover_wall_ms = kill_start.elapsed().as_millis();
        let new_worker_pid = st_new
            .get("worker_pid")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0);
        let new_epoch = st_new
            .get("epoch")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        let detect_us = st_new.get("last_detect_us").cloned().unwrap_or_default();
        let recover_us = st_new.get("last_recover_us").cloned().unwrap_or_default();
        let detect_ms = detect_us.parse::<u128>().map(|us| us / 1000).unwrap_or(0);
        // Wait for input source reattach.
        Self::wait_pikes_status(
            &auth_dir,
            Duration::from_secs(10),
            "Pikes input source reattached after hidden kill",
            |s| {
                s.get("input_source_connected").map(String::as_str) == Some("1")
                    && s.get("input_source_name").map(String::as_str) == Some("pikes-nested")
                    && s.get("input_source_token_epoch") == s.get("epoch")
                    && s.get("input_source_epoch") == s.get("epoch")
            },
        )?;
        // Wait for the replacement outer window (same stable app_id, hidden
        // workspace 1) in the parent.
        let win_deadline = Instant::now() + Duration::from_secs(20);
        let mut new_outer: Option<ParentWindowInfo> = None;
        while Instant::now() < win_deadline {
            if let Ok(clients) = self.parent_clients() {
                if let Some(found) = clients.into_iter().find(|w| {
                    w.mapped && w.class == app_id && w.pid == new_worker_pid && w.w == W && w.h == H
                }) {
                    new_outer = Some(found);
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let new_outer = new_outer.ok_or_else(|| {
            format!("replacement Pikes outer window pid={new_worker_pid} class={app_id} not mapped")
        })?;
        let outer_window_ms = kill_start.elapsed().as_millis();
        let active_ws_recovery = self.parent_active_workspace()?;
        let active_win_recovery = self.parent_active_window();
        let recovery_focus_stolen = active_win_recovery
            .as_ref()
            .is_some_and(|a| norm_address(&a.address) == norm_address(&new_outer.address));
        // Wait for restored headless frame byte-exact match.
        let frame_deadline = Instant::now() + Duration::from_secs(20);
        let mut restored = false;
        while Instant::now() < frame_deadline {
            if let Ok(frame) = read_headless_frame(&auth_dir) {
                if frame == latest_before {
                    restored = true;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        let restored_frame_ms = kill_start.elapsed().as_millis();
        if !restored {
            let restored_actual = read_headless_frame(&auth_dir).unwrap_or_default();
            return Err(format!(
                "Pikes hidden recovery did not restore latest inner frame byte-exact ({})",
                frame_difference(&latest_before, &restored_actual)
            ));
        }
        check(
            new_outer.workspace == 1,
            format!(
                "Pikes replacement window workspace={} expected hidden workspace 1",
                new_outer.workspace
            ),
        )?;
        check(
            active_ws_recovery == 2,
            format!(
                "Pikes hidden recovery changed parent active workspace to {active_ws_recovery}"
            ),
        )?;
        check(
            !recovery_focus_stolen,
            "Pikes replacement hidden window stole parent focus",
        )?;
        let st_after = Self::pikes_status(&auth_dir)?;
        let conns_after = st_after
            .get("active_connection_ids")
            .cloned()
            .unwrap_or_default();
        let accepted_after = st_after
            .get("accepted_connections")
            .cloned()
            .unwrap_or_default();
        let foot_a_alive_after = proc_alive(foot_a_pid);
        let foot_b_alive_after = proc_alive(foot_b_pid);
        check(
            conns_after == conns_before && accepted_after == accepted_before,
            format!(
                "Pikes recovery changed inner connections/accepted: conns {conns_before:?}->{conns_after:?} accepted {accepted_before:?}->{accepted_after:?}"
            ),
        )?;
        check(
            foot_a_alive_before && foot_b_alive_before && foot_a_alive_after && foot_b_alive_after,
            "Pikes recovery lost an inner foot process",
        )?;
        // Continue an inner task while still hidden after recovery.
        let resume_start = Instant::now();
        let (_, resume_events, _) = Self::pikes_type_via_control(
            &auth_dir,
            focused_id,
            &session,
            &[KEY_J, KEY_K, KEY_L, KEY_RETURN],
        )?;
        expected_focused.push("jkl".to_string());
        wait_proof_lines(
            &focused_proof,
            &expected_focused,
            Duration::from_secs(20),
            "Pikes hidden recovery resumed control input",
        )?;
        let resume_task_ms = resume_start.elapsed().as_millis();
        let active_ws_after_resume = self.parent_active_workspace()?;
        let active_win_after_resume = self.parent_active_window();
        let resume_focus_unchanged = match (&active_win_recovery, &active_win_after_resume) {
            (None, None) => true,
            (Some(a), Some(b)) => norm_address(&a.address) == norm_address(&b.address),
            _ => false,
        };
        check(
            active_ws_after_resume == 2,
            format!(
                "Pikes resumed hidden task changed active workspace to {active_ws_after_resume}"
            ),
        )?;
        self.set("pikes_recovery_status", "PASS");
        self.set("pikes_recovery_old_worker_pid", old_worker_pid.to_string());
        self.set("pikes_recovery_new_worker_pid", new_worker_pid.to_string());
        self.set("pikes_recovery_old_epoch", old_epoch.to_string());
        self.set("pikes_recovery_new_epoch", new_epoch.to_string());
        self.set(
            "pikes_recovery_detect_ms_from_status_us",
            detect_ms.to_string(),
        );
        self.set("pikes_recovery_detect_us_from_status", detect_us);
        self.set("pikes_recovery_recover_us_from_status", recover_us.clone());
        self.set(
            "pikes_recovery_wall_recover_ms",
            recover_wall_ms.to_string(),
        );
        self.set(
            "pikes_recovery_outer_window_ms",
            outer_window_ms.to_string(),
        );
        self.set(
            "pikes_recovery_restored_frame_ms",
            restored_frame_ms.to_string(),
        );
        self.set("pikes_recovery_resume_task_ms", resume_task_ms.to_string());
        self.set(
            "pikes_recovery_resume_dispatched_events",
            resume_events.to_string(),
        );
        let outer_recreated = new_outer.pid != old_outer_pid
            || norm_address(&new_outer.address) != norm_address(&old_outer_address);
        let outer_recreated_s = if outer_recreated { "yes" } else { "no" };
        self.set("pikes_recovery_outer_window_recreated", outer_recreated_s);
        self.set(
            "pikes_recovery_outer_window_new_address",
            new_outer.address.clone(),
        );
        self.set(
            "pikes_recovery_outer_window_new_pid",
            new_outer.pid.to_string(),
        );
        self.set("pikes_recovery_inner_foot_pid_preserved", "yes");
        self.set(
            "pikes_recovery_inner_foot_pids",
            format!("{foot_a_pid},{foot_b_pid}"),
        );
        self.set("pikes_recovery_inner_connection_preserved", "yes");
        self.set("pikes_recovery_no_client_reconnect", "yes");
        self.set("pikes_recovery_active_connection_ids", conns_before.clone());
        self.set(
            "pikes_recovery_accepted_connections",
            accepted_before.clone(),
        );
        self.set(
            "pikes_recovery_hidden_placement_preserved",
            if new_outer.workspace == 1 && active_ws_recovery == 2 {
                "yes"
            } else {
                "no"
            },
        );
        self.set(
            "pikes_recovery_parent_focus_stolen",
            if recovery_focus_stolen { "yes" } else { "no" },
        );
        self.set("pikes_recovery_typing_continued", "yes");
        self.set("pikes_recovery_typing_continued_marker", "jkl");
        self.set("pikes_recovery_latest_inner_restored_byte_exact", "yes");
        self.set(
            "pikes_recovery_resume_parent_workspace_after",
            active_ws_after_resume.to_string(),
        );
        self.set(
            "pikes_recovery_resume_parent_focus_unchanged",
            if resume_focus_unchanged { "yes" } else { "no" },
        );
        emit(
            "pikes_recovery",
            &format!(
                "status=PASS detection_ms_from_status={detect_ms} detect_us_from_status={} recover_us_from_status={recover_us} wall_recover_ms={recover_wall_ms} outer_window_recreated={outer_recreated_s} outer_window_ms={outer_window_ms} restored_frame_ms={restored_frame_ms} latest_inner_restored_byte_exact=yes inner_foot_pids={foot_a_pid},{foot_b_pid} inner_foot_pid_preserved=yes inner_connection_preserved=yes no_client_reconnect=yes hidden_placement_preserved=yes outer_workspace={} parent_active_workspace={active_ws_recovery} parent_focus_stolen={} resume_task_ms={resume_task_ms} typing_continued=jkl resume_events={resume_events} old_worker_pid={old_worker_pid} new_worker_pid={new_worker_pid} old_epoch={old_epoch} new_epoch={new_epoch} old_outer_window={old_outer_address} new_outer_window={} pid={} note=detection_reported_separately_from_restored_frame_and_resumed_task;not_a_fair_timing_race_against_Hyprland_process_without_replaceable_worker",
                st_new.get("last_detect_us").cloned().unwrap_or_default(),
                new_outer.workspace,
                if recovery_focus_stolen { "yes" } else { "no" },
                new_outer.address,
                new_outer.pid
            ),
        );
        Ok(())
    }

    fn emit_trial_record(record: &TrialRecord) {
        let m = |k: &str| record.metrics.get(k).map(String::as_str).unwrap_or("NA");
        emit(
            "trial",
            &format!(
                "index={} order={} reference_status={} pikes_status={} pikes_startup_total_ms={} hyprland_startup_total_ms={} pikes_startup_outer_ms={} hyprland_startup_outer_ms={} pikes_visible_total_pss_kib={} hyprland_visible_total_pss_kib={} pikes_visible_compositor_pss_kib={} hyprland_visible_compositor_pss_kib={} pikes_visible_total_rss_kib={} hyprland_visible_total_rss_kib={} pikes_hidden_total_pss_kib={} hyprland_hidden_total_pss_kib={} pikes_hidden_compositor_pss_kib={} hyprland_hidden_compositor_pss_kib={} pikes_visible_idle_cpu_ms={} hyprland_visible_idle_cpu_ms={} pikes_hidden_idle_cpu_ms={} hyprland_hidden_idle_cpu_ms={} pikes_visible_uinput_task_ms={} hyprland_visible_uinput_task_ms={} pikes_hidden_task_ok={} hyprland_hidden_task={} pikes_recovery_status={} hyprland_recovery={} pikes_error={}",
                record.index,
                record.order,
                record.reference_status,
                record.pikes_status,
                m("pikes_startup_total_ms"),
                m("hyprland_startup_total_ms"),
                m("pikes_startup_outer_ms"),
                m("hyprland_startup_outer_ms"),
                m("pikes_visible_total_pss_kib"),
                m("hyprland_visible_total_pss_kib"),
                m("pikes_visible_compositor_pss_kib"),
                m("hyprland_visible_compositor_pss_kib"),
                m("pikes_visible_total_rss_kib"),
                m("hyprland_visible_total_rss_kib"),
                m("pikes_hidden_total_pss_kib"),
                m("hyprland_hidden_total_pss_kib"),
                m("pikes_hidden_compositor_pss_kib"),
                m("hyprland_hidden_compositor_pss_kib"),
                m("pikes_visible_idle_cpu_ms"),
                m("hyprland_visible_idle_cpu_ms"),
                m("pikes_hidden_idle_cpu_ms"),
                m("hyprland_hidden_idle_cpu_ms"),
                m("pikes_visible_uinput_task_ms"),
                m("hyprland_visible_uinput_task_ms"),
                m("pikes_hidden_task_ok"),
                m("hyprland_hidden_task"),
                m("pikes_recovery_status"),
                m("hyprland_recovery"),
                sanitize(&record.pikes_error, 120)
            ),
        );
    }

    fn set_stat_metrics(&mut self, prefix: &str, s: &StatSet) {
        self.set(&format!("{prefix}_n"), s.n.to_string());
        self.set(&format!("{prefix}_median"), fmt_num(s.median));
        self.set(&format!("{prefix}_mean"), fmt_num(s.mean));
        self.set(&format!("{prefix}_p95"), fmt_num(s.p95));
        self.set(&format!("{prefix}_min"), fmt_num(s.min));
        self.set(&format!("{prefix}_max"), fmt_num(s.max));
        self.set(&format!("{prefix}_sd"), fmt_num(s.sd));
    }

    fn set_capability_counts_and_notes(&mut self, records: &[TrialRecord]) {
        let denom = records.len();
        self.set("capability_denominator", denom.to_string());
        for (key, expected) in CAPABILITY_CHECKS {
            let count = records
                .iter()
                .filter(|r| r.metrics.get(*key).map(String::as_str) == Some(*expected))
                .count();
            let value = format!("{count}/{denom}");
            self.set(&format!("capability_{key}"), value.clone());
            emit(
                "capability_count",
                &format!("key={key} expected={expected} count={value}"),
            );
        }
        let capability_wins = "hidden_target_bound_task_supported_by_pikes_authority_control_v5_vs_Hyprland_NOT_RUN;wrong_target_isolation_not_focused_rejection_and_no_wrong_window_delivery_supported_vs_Hyprland_lacks_equivalent_API;replaceable_presentation_worker_recovery_preserving_inner_session_and_PIDs_supported_vs_Hyprland_compositor_kill_loses_inner_session";
        let capability_losses = "Hyprland_nested_reference_includes_full_desktop_compositor_stack_while_Pikes_candidate_is_minimal_core_only_no_Omarchy_shell_or_adapter_in_either;Hyprland_launches_via_private_dbus_run_session_which_is_included_in_its_compositor_memory_and_startup;nested_Hyprland_reference_inner_foot_launch_uses_hyprctl_dispatch_chunk_overhead_while_Pikes_spawns_foot_directly";
        self.set("comparison_capability_wins", capability_wins);
        self.set("comparison_capability_losses", capability_losses);
        emit("comparison_capability", &format!("wins={capability_wins}"));
        emit(
            "comparison_capability",
            &format!("losses={capability_losses}"),
        );
    }

    fn compute_comparison(&mut self, records: &[TrialRecord], trials: u64) {
        let requested = trials as usize;
        let executed = records.len();
        let ref_pass = records
            .iter()
            .filter(|r| r.reference_status == "PASS")
            .count();
        let pikes_pass = records.iter().filter(|r| r.pikes_status == "PASS").count();
        let paired_count = records
            .iter()
            .filter(|r| r.reference_status == "PASS" && r.pikes_status == "PASS")
            .count();
        self.set("trials_requested", requested.to_string());
        self.set("trials_completed", executed.to_string());
        self.set("trials_reference_pass", ref_pass.to_string());
        self.set("trials_pikes_pass", pikes_pass.to_string());
        self.set("trials_paired_complete", paired_count.to_string());
        self.set("comparison_stats_method", STATS_METHOD);
        self.set_capability_counts_and_notes(records);
        let pikes_failed = records.iter().any(|r| r.pikes_status != "PASS");
        if executed != requested
            || ref_pass != requested
            || pikes_pass != requested
            || paired_count != requested
        {
            let status = if pikes_failed {
                "NOT_RUN_PIKES_FAILED"
            } else {
                "NOT_RUN_INCOMPLETE_PAIRS"
            };
            let reason = format!(
                "trials_requested={requested} trials_completed={executed} trials_reference_pass={ref_pass} trials_pikes_pass={pikes_pass} trials_paired_complete={paired_count}; no aggregate ratios or numeric wins/losses computed"
            );
            self.set("comparison_status", status);
            self.set("comparison_reason", sanitize(&reason, 500));
            self.set("comparison_ratios", "none_incomplete_pairs");
            self.set("comparison_wins_numeric", "none_incomplete_pairs_no_claims");
            self.set(
                "comparison_losses_numeric",
                "none_incomplete_pairs_no_claims",
            );
            emit(
                "comparison",
                &format!(
                    "status={status} scope=SAME_QEMU_TCG_GUEST_REPEATED_ALTERNATING_TRIALS trials_requested={requested} trials_completed={executed} trials_reference_pass={ref_pass} trials_pikes_pass={pikes_pass} trials_paired_complete={paired_count} reason=no_aggregate_ratio_or_win_loss_claims;see_trial_lines_and_tsv"
                ),
            );
            return;
        }

        let mut ratios = Vec::new();
        let mut wins = Vec::new();
        let mut losses = Vec::new();
        for (label, pk, hk, kind) in COMPARISON_METRICS {
            let mut pv = Vec::with_capacity(paired_count);
            let mut hv = Vec::with_capacity(paired_count);
            let mut missing = false;
            for rec in records {
                if rec.reference_status != "PASS" || rec.pikes_status != "PASS" {
                    continue;
                }
                match (trial_u64(rec, pk), trial_u64(rec, hk)) {
                    (Some(p), Some(h)) => {
                        pv.push(p as f64);
                        hv.push(h as f64);
                    }
                    _ => {
                        missing = true;
                        break;
                    }
                }
            }
            if missing || pv.len() != paired_count {
                self.set(
                    &format!("aggregate_{label}"),
                    "NOT_RUN_missing_metric_values",
                );
                ratios.push(format!("{label}=NOT_RUN"));
                emit(
                    "aggregate",
                    &format!(
                        "metric={label} kind={kind} n={} status=NOT_RUN_missing_metric_values",
                        pv.len()
                    ),
                );
                continue;
            }
            let (Some(ps), Some(hs)) = (compute_stats(&pv), compute_stats(&hv)) else {
                self.set(&format!("aggregate_{label}"), "NOT_RUN_no_samples");
                ratios.push(format!("{label}=NOT_RUN"));
                emit(
                    "aggregate",
                    &format!("metric={label} kind={kind} n=0 status=NOT_RUN_no_samples"),
                );
                continue;
            };
            let deltas: Vec<f64> = pv.iter().zip(hv.iter()).map(|(p, h)| p - h).collect();
            let ds = compute_stats(&deltas);
            let mut ratio_vals = Vec::new();
            let mut zero_denom = 0usize;
            for (p, h) in pv.iter().zip(hv.iter()) {
                if *h > 0.0 {
                    ratio_vals.push(*p / *h);
                } else {
                    zero_denom += 1;
                }
            }
            let rs = compute_stats(&ratio_vals);
            self.set_stat_metrics(&format!("aggregate_{label}_pikes"), &ps);
            self.set_stat_metrics(&format!("aggregate_{label}_hyprland"), &hs);
            let (dm, dmean, dmin, dmax) = match &ds {
                Some(s) => (
                    fmt_num(s.median),
                    fmt_num(s.mean),
                    fmt_num(s.min),
                    fmt_num(s.max),
                ),
                None => (
                    "NOT_RUN".to_string(),
                    "NOT_RUN".to_string(),
                    "NOT_RUN".to_string(),
                    "NOT_RUN".to_string(),
                ),
            };
            self.set(&format!("aggregate_{label}_delta_n"), ps.n.to_string());
            self.set(&format!("aggregate_{label}_delta_median"), dm.clone());
            self.set(&format!("aggregate_{label}_delta_mean"), dmean.clone());
            self.set(&format!("aggregate_{label}_delta_min"), dmin.clone());
            self.set(&format!("aggregate_{label}_delta_max"), dmax.clone());
            self.set(&format!("delta_pikes_minus_hyprland_{label}"), dm.clone());
            let (pr_n, pr_med, pr_min, pr_max) = match &rs {
                Some(r) => (
                    r.n,
                    format!("{:.3}", r.median),
                    format!("{:.3}", r.min),
                    format!("{:.3}", r.max),
                ),
                None => (
                    0,
                    "NOT_RUN_denominator_zero".to_string(),
                    "NOT_RUN_denominator_zero".to_string(),
                    "NOT_RUN_denominator_zero".to_string(),
                ),
            };
            self.set(
                &format!("aggregate_{label}_ratio_paired_n"),
                pr_n.to_string(),
            );
            self.set(
                &format!("aggregate_{label}_ratio_paired_median"),
                pr_med.clone(),
            );
            self.set(
                &format!("aggregate_{label}_ratio_paired_min"),
                pr_min.clone(),
            );
            self.set(
                &format!("aggregate_{label}_ratio_paired_max"),
                pr_max.clone(),
            );
            self.set(
                &format!("aggregate_{label}_ratio_zero_denom_trials"),
                zero_denom.to_string(),
            );
            let median_ratio = if hs.median > 0.0 {
                Some(ps.median / hs.median)
            } else {
                None
            };
            let ratio_of_medians_s = match median_ratio {
                Some(r) => format!("{r:.3}"),
                None => "NOT_RUN_denominator_zero".to_string(),
            };
            self.set(
                &format!("aggregate_{label}_ratio_of_medians"),
                ratio_of_medians_s.clone(),
            );
            if hs.median == 0.0 {
                self.set(
                    &format!("ratio_pikes_hyprland_{label}"),
                    "NOT_RUN_denominator_zero",
                );
                if ps.median > 0.0 {
                    losses.push(format!(
                        "{label}(pikes_median:{}>hyprland_median:0,ratio_undefined_denominator_zero)",
                        fmt_num(ps.median)
                    ));
                }
            } else {
                self.set(
                    &format!("ratio_pikes_hyprland_{label}"),
                    ratio_of_medians_s.clone(),
                );
                if let Some(r) = median_ratio {
                    if ps.median < hs.median {
                        wins.push(format!("{label}({r:.3}x)"));
                    } else if ps.median > hs.median {
                        losses.push(format!("{label}({r:.3}x)"));
                    }
                }
            }
            ratios.push(format!(
                "{label}=pikes_median:{} hyprland_median:{} ratio_of_medians:{} {kind}",
                fmt_num(ps.median),
                fmt_num(hs.median),
                ratio_of_medians_s
            ));
            emit(
                "aggregate",
                &format!(
                    "metric={label} kind={kind} n={} pikes_median={} pikes_mean={} pikes_p95={} pikes_min={} pikes_max={} pikes_sd={} hyprland_median={} hyprland_mean={} hyprland_p95={} hyprland_min={} hyprland_max={} hyprland_sd={} delta_median={dm} delta_mean={dmean} delta_min={dmin} delta_max={dmax} ratio_of_medians={ratio_of_medians_s} paired_ratio_n={pr_n} paired_ratio_median={pr_med} paired_ratio_min={pr_min} paired_ratio_max={pr_max} zero_denom_trials={zero_denom}",
                    ps.n,
                    fmt_num(ps.median),
                    fmt_num(ps.mean),
                    fmt_num(ps.p95),
                    fmt_num(ps.min),
                    fmt_num(ps.max),
                    fmt_num(ps.sd),
                    fmt_num(hs.median),
                    fmt_num(hs.mean),
                    fmt_num(hs.p95),
                    fmt_num(hs.min),
                    fmt_num(hs.max),
                    fmt_num(hs.sd),
                ),
            );
        }
        let wins_s = if wins.is_empty() {
            "none".to_string()
        } else {
            wins.join(";")
        };
        let losses_s = if losses.is_empty() {
            "none".to_string()
        } else {
            losses.join(";")
        };
        self.set("comparison_status", "COMPARED_QEMU_TCG_SYNTHETIC");
        self.set("comparison_ratios", ratios.join(";"));
        self.set("comparison_wins_numeric", wins_s.clone());
        self.set("comparison_losses_numeric", losses_s.clone());
        emit(
            "comparison",
            &format!(
                "status=COMPARED_QEMU_TCG_SYNTHETIC scope=SAME_QEMU_TCG_GUEST_SAME_PARENT_HYPRLAND_0.57.2_SAME_UINPUT_LLVMPIPE_ONE_INNER_FOOT_REPEATED_ALTERNATING_TRIALS trials_requested={requested} trials_paired_complete={paired_count} order=alternating stats=median_primary_p95_nearest_rank_sd_population ratio=ratio_of_medians note=ratios_are_pikes_over_hyprland_synthetic_guest_numbers_not_native_performance numeric_wins={wins_s} numeric_losses={losses_s}"
            ),
        );
    }
}

// ---------------------------------------------------------------------------
// CLI entry point
// ---------------------------------------------------------------------------

pub fn run_bench_cli(args: &[String]) -> Result<(), String> {
    let BenchArgs {
        base,
        artifacts,
        fifo: fifo_path,
        ready: ready_path,
        seed,
        max_seconds,
        trials,
    } = parse_args(args)?;
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let runtime = exe
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("/mnt/runtime"));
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
    fs::create_dir_all(&base).map_err(|e| format!("create base {}: {e}", base.display()))?;
    let parent_wl = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
    check(
        !parent_wl.is_empty(),
        "parent WAYLAND_DISPLAY missing in guest environment",
    )?;
    let clk_tck = {
        // SAFETY: sysconf with a constant valid name returns a positive scalar.
        let value = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
        if value > 0 {
            value as u64
        } else {
            100
        }
    };
    let trial_base = base.clone();
    let mut bench = Bench {
        exe,
        runtime,
        base,
        trial_base,
        artifacts,
        fifo,
        started: Instant::now(),
        max_seconds,
        seed,
        trials,
        metrics: BTreeMap::new(),
        clk_tck,
        parent_wl,
    };
    let dev_dri = fs::read_dir("/dev/dri")
        .map(|entries| {
            let mut names: Vec<String> = entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect();
            names.sort();
            names.join(",")
        })
        .unwrap_or_default();
    bench.set("guest_dev_dri_entries", dev_dri);
    bench.set("seed", seed.to_string());
    bench.set("max_seconds", max_seconds.to_string());
    bench.set("clk_tck", clk_tck.to_string());
    bench.set("scope", "guest_qemu_tcg_llvmpipe_synthetic_only");
    bench.set("non_claims", NON_CLAIMS);
    bench.set("pikes_adapter_included", "no");
    bench.set("omarchy_shell_included", "no");
    bench.set(
        "workload",
        "one_real_unmodified_foot_terminal_per_candidate_same_marker_script_1280x720_parent",
    );
    bench.set(
        "nested_browser",
        "NOT_RUN_unavailable_in_compat_guest_layer",
    );
    bench.set("trials", trials.to_string());
    bench.set("trials_requested", trials.to_string());
    emit(
        "bench_start",
        &format!(
            "pid={} seed={seed} max_seconds={max_seconds} trials={trials} parent_display={:?} runtime={:?} artifacts={:?} scope=guest_qemu_tcg_llvmpipe_synthetic_only no_host_devices=yes no_physical_gpu=yes",
            std::process::id(),
            bench.parent_wl,
            bench.runtime,
            bench.artifacts
        ),
    );

    let globals = bench.metrics.clone();
    let mut records: Vec<TrialRecord> = Vec::new();
    let mut suite_fail: Option<String> = None;

    for idx in 0..(trials as usize) {
        let trial_no = idx + 1;
        let reference_first = idx % 2 == 0;
        let order = if reference_first {
            "reference_first"
        } else {
            "pikes_first"
        };
        if let Err(e) = bench.expired(&format!("trial {trial_no}/{trials} start")) {
            suite_fail = Some(format!(
                "suite max_seconds exhausted before trial {trial_no}/{trials}: {e}; completed_trials={}",
                records.len()
            ));
            break;
        }
        bench.metrics = globals.clone();
        if let Err(e) = bench.begin_trial(idx, trials) {
            suite_fail = Some(format!(
                "trial {trial_no}/{trials} setup failed: {e}; completed_trials={}",
                records.len()
            ));
            break;
        }
        let mut reference_timeout: Option<String> = None;
        let pikes_res: Result<(), String> = if reference_first {
            bench.reference_phase();
            bench.settle_parent_clean(&format!("trial {trial_no} after reference"));
            let res = match bench.expired(&format!("trial {trial_no}/{trials} pikes phase")) {
                Ok(()) => bench.pikes_phase(),
                Err(e) => Err(e),
            };
            bench.settle_parent_clean(&format!("trial {trial_no} after pikes"));
            res
        } else {
            let res = match bench.expired(&format!("trial {trial_no}/{trials} pikes phase")) {
                Ok(()) => bench.pikes_phase(),
                Err(e) => Err(e),
            };
            if res.is_ok() {
                bench.settle_parent_clean(&format!("trial {trial_no} after pikes"));
                match bench.expired(&format!("trial {trial_no}/{trials} reference phase")) {
                    Ok(()) => {
                        bench.reference_phase();
                        if bench
                            .metrics
                            .get("reference_reason")
                            .is_some_and(|r| r.contains("max_seconds exceeded"))
                        {
                            reference_timeout = Some(
                                "bench max_seconds exceeded during reference phase".to_string(),
                            );
                        }
                    }
                    Err(e) => {
                        bench.set("reference_status", "FAIL");
                        bench.set(
                            "reference_reason",
                            sanitize(&format!("not started: {e}"), 500),
                        );
                        reference_timeout = Some(e);
                    }
                }
                bench.settle_parent_clean(&format!("trial {trial_no} after reference"));
            } else {
                bench.settle_parent_clean(&format!("trial {trial_no} after failed pikes"));
            }
            res
        };
        let pikes_status = if pikes_res.is_ok() { "PASS" } else { "FAIL" };
        let pikes_error = pikes_res
            .as_ref()
            .err()
            .map(|e| sanitize(e, 500))
            .unwrap_or_default();
        let trial_metrics: BTreeMap<String, String> = bench
            .metrics
            .iter()
            .filter(|(k, v)| globals.get(*k) != Some(*v))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let reference_status = bench
            .metrics
            .get("reference_status")
            .cloned()
            .unwrap_or_else(|| "NOT_RUN".to_string());
        let record = TrialRecord {
            index: trial_no,
            order: order.to_string(),
            reference_status,
            pikes_status: pikes_status.to_string(),
            pikes_error,
            metrics: trial_metrics,
        };
        Bench::emit_trial_record(&record);
        records.push(record);
        bench.metrics = globals.clone();
        if let Err(e) = pikes_res {
            suite_fail = Some(format!(
                "trial {trial_no}/{trials} nested Pikes candidate failed: {e}; completed_trials={}",
                records.len()
            ));
            break;
        }
        if let Some(e) = reference_timeout {
            suite_fail = Some(format!(
                "suite max_seconds exhausted during trial {trial_no}/{trials} reference phase: {e}; completed_trials={}",
                records.len()
            ));
            break;
        }
    }

    bench.metrics = globals.clone();
    let executed = records.len();
    let ref_pass = records
        .iter()
        .filter(|r| r.reference_status == "PASS")
        .count();
    let pikes_pass = records.iter().filter(|r| r.pikes_status == "PASS").count();
    let paired = records
        .iter()
        .filter(|r| r.reference_status == "PASS" && r.pikes_status == "PASS")
        .count();
    let suite_ref_status = if executed == trials as usize && ref_pass == trials as usize {
        "PASS"
    } else if executed == 0 {
        "NOT_RUN"
    } else {
        "INCOMPLETE"
    };
    bench.set("reference_status", suite_ref_status);
    bench.set(
        "reference_last_status",
        records
            .last()
            .map(|r| r.reference_status.clone())
            .unwrap_or_else(|| "NOT_RUN".to_string()),
    );
    bench.compute_comparison(&records, trials);
    let comparison_status = bench
        .metrics
        .get("comparison_status")
        .cloned()
        .unwrap_or_else(|| "NOT_RUN".to_string());
    let status = if suite_fail.is_some() { "FAIL" } else { "PASS" };
    let reason = if let Some(err) = &suite_fail {
        format!("nested bench failed: {err}; comparison_status={comparison_status}")
    } else {
        format!(
            "repeated alternating paired nested trials completed: trials_requested={trials} trials_completed={executed} trials_reference_pass={ref_pass} trials_pikes_pass={pikes_pass} trials_paired_complete={paired}; reference_status={suite_ref_status} comparison_status={comparison_status}"
        )
    };
    bench.set("status", status);
    bench.set("reason", sanitize(&reason, 500));
    let pikes_label = if executed > 0 && pikes_pass == executed {
        "PASS"
    } else {
        "FAIL"
    };
    let result_json = format!(
        "{{\"suite_status\":\"{status}\",\"pikes\":\"{pikes_label}\",\"trials_requested\":{trials},\"trials_completed\":{executed},\"trials_reference_pass\":{ref_pass},\"trials_pikes_pass\":{pikes_pass},\"trials_paired_complete\":{paired},\"reference_status\":\"{suite_ref_status}\",\"comparison_status\":\"{comparison_status}\"}}"
    );
    bench.write_receipt(status, &reason, &result_json, &records);
    let counts = format!(
        "trials_requested={trials} trials_completed={executed} trials_reference_pass={ref_pass} trials_pikes_pass={pikes_pass} trials_paired_complete={paired} reference_status={suite_ref_status} comparison_status={comparison_status}"
    );
    if status == "PASS" {
        emit(
            "summary",
            &format!(
                "seed={seed} status=PASS pikes_result={pikes_label} {counts} scope=guest_qemu_tcg_llvmpipe_synthetic_only non_claims={NON_CLAIMS}"
            ),
        );
        emit("result", "PASS");
        Ok(())
    } else {
        emit(
            "summary",
            &format!(
                "seed={seed} status=FAIL pikes_result={pikes_label} {counts} reason={}",
                sanitize(&reason, 300)
            ),
        );
        emit("result", "FAIL");
        Err(suite_fail.unwrap_or_else(|| reason.clone()))
    }
}
