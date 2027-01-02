//! Bounded whole-deployment Performance Atlas baseline court (D217).
//!
//! Runs inside the bounded Docker laboratory through `./lab/run perf-baseline`.
//! The default-suite tests in this file cover only the pure `/proc` parsers,
//! timing aggregator, pixel-traffic calculation and key=value summary formatter
//! from `tests/common/perf.rs`. The `#[ignore]` court starts a real bounded
//! software-headless 320x240 session with the real pinned Omarchy config
//! through the external Lua adapter, the external Hyprland IPC adapter, a real
//! GTK3 client and a real foot terminal, verifies configuration/geometry/frame/
//! input/reload/capture oracles first, then measures the complete deployment
//! process tree (per-process PSS/RSS/USS/shared/private), bounded idle CPU and
//! context switches, startup/window/frame/input/reload/capture/agent latency
//! distributions and the partial-damage vs full-frame pixel-traffic baseline.
//!
//! Pikes-only baseline: `claim=pikes_only`, `backend=software-headless`; no
//! paired Hyprland reference (BLOCKED: no authorized pinned reference image)
//! and no physical display / input-to-photon claim.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, DirBuilder, File};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::capture::{
    array_field, bool_field, capture_raw, capture_request_json, fnv1a64, parse_ppm_p6, str_field,
    u64_field,
};
use common::perf::{self, SmapsRollup, TimingStats};
use common::{
    expected_empty_output, parse_wm_layout, setup_omarchy_stubs, SessionProc, WmFixtureClient,
    WmLayoutEntry,
};
use pikes::core::control::{
    validate_response_envelope, ControlAction, ControlCommand, InputAction, InspectTarget,
    JsonValue,
};
use pikes::output::OutputHeader;
use rustix::process::{kill_process, Pid, Signal};

const T: Duration = Duration::from_secs(10);
const APP_T: Duration = Duration::from_secs(20);
const LOG_T: Duration = Duration::from_secs(10);
const STEP_BOUND: Duration = Duration::from_secs(20);

const OMARCHY_PATH: &str = "/usr/share/omarchy";
const PINNED_CONFIG: &str = "/usr/share/omarchy/config/hypr";
const PINNED_TERM_LIST: &str =
    "/usr/share/omarchy/default/xdg-terminal-exec/hyprland-xdg-terminals.list";
const GTK_APP_ID: &str = "pikes-gtk-fixture";
const FIXTURE_APP_ID: &str = "pikes.perf.baseline";
const GTK_APP_SRC: &str = include_str!("fixtures/gtk_app.c");
const TERMINAL_KEYS_SRC: &str = include_str!("fixtures/terminal_keys.c");
const HYPR_SIGNATURE: &str = "pikes-perf-baseline";

const OUTPUT_WIDTH: u32 = 320;
const OUTPUT_HEIGHT: u32 = 240;
const FULL_FRAME_PIXELS: u64 = (OUTPUT_WIDTH as u64) * (OUTPUT_HEIGHT as u64);
const OUTPUT_FILE_BYTES: u64 = FULL_FRAME_PIXELS * 4 * 2 + perf::OUTPUT_HEADER_BYTES;

const FIXTURE_W: u32 = 40;
const FIXTURE_H: u32 = 30;
// Partial-damage client update: 20x15 = 300 px inside the 40x30 fixture.
const PARTIAL_X: u32 = 5;
const PARTIAL_Y: u32 = 4;
const PARTIAL_W: u32 = 20;
const PARTIAL_H: u32 = 15;
const PARTIAL_PIXELS: u64 = (PARTIAL_W as u64) * (PARTIAL_H as u64);
const KEYCODE_X: u32 = 45;
const KEYCODE_A: u32 = 30;
const BTN_LEFT: u32 = 272;

const IDLE_WINDOW_MS: u64 = 1000;
const MEMORY_SAMPLES: usize = 3;
const MEMORY_SAMPLE_INTERVAL_MS: u64 = 10;
const FRAME_SAMPLES: usize = 20;
const INPUT_SAMPLES: usize = 12;
const AGENT_INPUT_SAMPLES: usize = 6;
const CAPTURE_SAMPLES: usize = 5;
const RELOAD_SAMPLES: usize = 3;

const AUTHORITY_IDLE_CPU_NS_BUDGET: u64 = 10_000_000;
const AUTHORITY_IDLE_CTXT_BUDGET: u64 = 20;
const WORKER_IDLE_CPU_NS_BUDGET: u64 = 10_000_000;
const WORKER_IDLE_CTXT_BUDGET: u64 = 20;
const LUA_IDLE_CPU_NS_BUDGET: u64 = 3_000_000;
const LUA_IDLE_CTXT_BUDGET: u64 = 35;
const HYPR_IDLE_CPU_NS_BUDGET: u64 = 5_000_000;
const HYPR_IDLE_CTXT_BUDGET: u64 = 20;
const ADAPTER_WORKER_TOTAL_IDLE_CPU_NS_BUDGET: u64 = 10_000_000;
const ADAPTER_WORKER_TOTAL_IDLE_CTXT_BUDGET: u64 = 75;

fn bounded(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.len() <= 1200 {
        return trimmed.to_string();
    }
    let start = trimmed.len() - 1200;
    let start = (start..trimmed.len())
        .find(|&i| trimmed.is_char_boundary(i))
        .unwrap_or(trimmed.len());
    format!("…{}", &trimmed[start..])
}

fn sh_quote(path: &Path) -> String {
    let s = path.to_string_lossy();
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn write_executable(path: &Path, text: &str) {
    fs::write(path, text).expect("write executable fixture");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod fixture");
}

fn copy_tree(src: &Path, dst: &Path) -> usize {
    fs::create_dir_all(dst).expect("create fixture config dir");
    let mut count = 0usize;
    for entry in fs::read_dir(src).expect("read pinned config dir") {
        let entry = entry.expect("pinned config entry");
        let path = entry.path();
        let target = dst.join(entry.file_name());
        if path.is_dir() {
            count += copy_tree(&path, &target);
        } else {
            fs::copy(&path, &target).expect("copy pinned config file");
            assert_eq!(
                fs::read(&path).expect("read pinned source"),
                fs::read(&target).expect("read copied config"),
                "copied config must be byte-identical to pinned source: {path:?}"
            );
            count += 1;
        }
    }
    count
}

fn foot_version() -> String {
    let output = Command::new("foot")
        .arg("--version")
        .output()
        .expect("run foot --version");
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    text.lines()
        .find_map(|line| line.split_once("foot version:"))
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .unwrap_or("unknown")
        .to_string()
}

fn pkg_version(package: &str) -> String {
    let output = Command::new("pkg-config")
        .arg("--modversion")
        .arg(package)
        .output()
        .unwrap_or_else(|e| panic!("run pkg-config --modversion {package}: {e}"));
    assert!(
        output.status.success(),
        "pkg-config --modversion {package} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("+")
}

fn pkg_args(package: &str, mode: &str) -> Vec<String> {
    let mut args = vec![mode.to_string()];
    args.extend(package.split_whitespace().map(str::to_string));
    let output = Command::new("pkg-config")
        .args(&args)
        .output()
        .unwrap_or_else(|e| panic!("run pkg-config {mode} {package}: {e}"));
    assert!(
        output.status.success(),
        "pkg-config {mode} {package} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .map(str::to_string)
        .collect()
}

fn compiler(name: &str) -> String {
    let sbin = format!("/usr/sbin/{name}");
    if Path::new(&sbin).exists() {
        sbin
    } else {
        name.to_string()
    }
}

fn compile_fixture(
    dir: &Path,
    source_name: &str,
    source: &str,
    binary_name: &str,
    compiler_name: &str,
    package: Option<&str>,
    extra_flags: &[&str],
) -> PathBuf {
    fs::create_dir_all(dir).expect("create fixture build dir");
    let source_path = dir.join(source_name);
    fs::write(&source_path, source).expect("write fixture source");
    let binary_path = dir.join(binary_name);
    let mut args = vec![
        "-O2".to_string(),
        "-Wall".to_string(),
        "-Wextra".to_string(),
    ];
    args.extend(extra_flags.iter().map(|flag| flag.to_string()));
    args.push("-o".to_string());
    args.push(binary_path.to_string_lossy().into_owned());
    args.push(source_path.to_string_lossy().into_owned());
    if let Some(package) = package {
        args.extend(pkg_args(package, "--cflags"));
        args.extend(pkg_args(package, "--libs"));
    }
    let output = Command::new(compiler(compiler_name))
        .args(&args)
        .env("TMPDIR", dir)
        .output()
        .unwrap_or_else(|e| panic!("spawn {compiler_name}: {e}"));
    assert!(
        output.status.success(),
        "{compiler_name} fixture compile failed for {package:?}:\nargs={args:?}\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let mode = fs::metadata(&binary_path)
        .expect("fixture binary metadata")
        .permissions()
        .mode();
    assert!(
        mode & 0o111 != 0,
        "fixture binary not executable: mode={mode:o}"
    );
    binary_path
}

fn lua_version_string() -> String {
    let output = Command::new("lua")
        .arg("-v")
        .output()
        .expect("run lua -v (pinned lab image must include Lua 5.5.1)");
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    text.lines()
        .find(|line| line.contains("Lua"))
        .unwrap_or("Lua version: unknown")
        .trim()
        .to_string()
}

// ---------------------------------------------------------------------------
// Process tree helpers and bounded fixture process ownership.
// ---------------------------------------------------------------------------

fn proc_alive(pid: u32) -> bool {
    let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    let state = stat
        .rfind(") ")
        .and_then(|idx| stat[idx + 2..].chars().next());
    matches!(state, Some(c) if c != 'Z')
}

fn proc_children(pid: u32) -> Vec<u32> {
    let path = format!("/proc/{pid}/task/{pid}/children");
    fs::read_to_string(path)
        .unwrap_or_default()
        .split_whitespace()
        .filter_map(|s| s.parse::<u32>().ok())
        .collect()
}

fn all_descendants(root: u32) -> Vec<u32> {
    let mut seen = std::collections::BTreeSet::new();
    let mut found = Vec::new();
    let mut frontier = vec![root];
    for _ in 0..16 {
        let mut next = Vec::new();
        for pid in frontier {
            for child in proc_children(pid) {
                if seen.insert(child) {
                    found.push(child);
                    next.push(child);
                }
            }
        }
        if next.is_empty() {
            break;
        }
        frontier = next;
    }
    found
}

fn read_proc_records() -> Vec<perf::ProcessRecord> {
    let Ok(entries) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut pids: Vec<u32> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().to_string_lossy().parse::<u32>().ok())
        .collect();
    pids.sort_unstable();
    let mut records = Vec::new();
    for pid in pids {
        let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
            continue;
        };
        let state = stat
            .rfind(')')
            .and_then(|idx| stat[idx + 1..].split_whitespace().next())
            .and_then(|field| field.chars().next());
        if state == Some('Z') {
            continue;
        }
        let Some(ppid) = perf::parse_proc_stat_ppid(&stat) else {
            continue;
        };
        let Ok(raw) = fs::read(format!("/proc/{pid}/cmdline")) else {
            continue;
        };
        let cmdline = perf::decode_cmdline(&raw);
        if cmdline.is_empty() {
            continue;
        }
        records.push(perf::ProcessRecord { pid, ppid, cmdline });
    }
    records
}

fn discover_deployment(roots: &perf::DeploymentRoots) -> Vec<perf::ClassifiedProcess> {
    let records = read_proc_records();
    perf::classify_deployment_processes(&records, roots).unwrap_or_else(|error| {
        panic!("classify deployment processes: {error}; records={records:?}")
    })
}

fn role_pids_in(discovered: &[perf::ClassifiedProcess], role: &str) -> Vec<u32> {
    discovered
        .iter()
        .filter(|process| process.role == role)
        .map(|process| process.pid)
        .collect()
}

fn wait_proc_gone(pid: u32, timeout: Duration) -> Result<(), String> {
    if pid == 0 {
        return Ok(());
    }
    let deadline = Instant::now() + timeout;
    loop {
        if !Path::new(&format!("/proc/{pid}")).exists() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!("process {pid} still present"));
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn terminate_child_tree(child: &mut Child, pid: u32, reaped: &mut bool) {
    if *reaped {
        return;
    }
    let descendants = all_descendants(pid);
    if matches!(child.try_wait(), Ok(None)) {
        let _ = child.kill();
    }
    let _ = child.wait();
    *reaped = true;
    for dpid in &descendants {
        if proc_alive(*dpid) {
            if let Some(pid) = Pid::from_raw(*dpid as i32) {
                let _ = kill_process(pid, Signal::KILL);
            }
        }
    }
    for dpid in &descendants {
        let _ = wait_proc_gone(*dpid, STEP_BOUND);
    }
    let _ = wait_proc_gone(pid, STEP_BOUND);
}

struct AppProc {
    child: Child,
    pid: u32,
    log_path: PathBuf,
    out_path: PathBuf,
    err_path: PathBuf,
    reaped: bool,
}

impl AppProc {
    fn alive(&mut self) -> bool {
        !self.reaped && matches!(self.child.try_wait(), Ok(None))
    }

    fn assert_alive(&mut self, context: &str) {
        assert!(
            self.alive(),
            "process {} exited during {context}; log={:?} err={:?} out={:?}",
            self.pid,
            bounded(&fs::read_to_string(&self.log_path).unwrap_or_default()),
            bounded(&fs::read_to_string(&self.err_path).unwrap_or_default()),
            bounded(&fs::read_to_string(&self.out_path).unwrap_or_default())
        );
    }

    fn terminate(&mut self) {
        terminate_child_tree(&mut self.child, self.pid, &mut self.reaped);
    }
}

impl Drop for AppProc {
    fn drop(&mut self) {
        if !self.reaped {
            terminate_child_tree(&mut self.child, self.pid, &mut self.reaped);
        }
    }
}

fn spawn_gtk_app(sess: &SessionProc, binary: &Path, name: &str) -> AppProc {
    let runtime = &sess.runtime_dir;
    let home = runtime.join(format!("{name}-home"));
    let config = home.join("config");
    let cache = home.join("cache");
    let data = home.join("data");
    fs::create_dir_all(&config).expect("create app config dir");
    fs::create_dir_all(&cache).expect("create app cache dir");
    fs::create_dir_all(&data).expect("create app data dir");
    let log_path = runtime.join(format!("{name}.log"));
    let out_path = runtime.join(format!("{name}.out"));
    let err_path = runtime.join(format!("{name}.err"));
    let out_file = File::create(&out_path).expect("create app stdout");
    let err_file = File::create(&err_path).expect("create app stderr");
    let wayland_display = sess
        .socket_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("wayland-0")
        .to_string();
    let mut cmd = Command::new(binary);
    cmd.arg("--log").arg(&log_path);
    cmd.env_clear()
        .env(
            "PATH",
            "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        )
        .env("HOME", &home)
        .env("XDG_RUNTIME_DIR", runtime)
        .env("XDG_CONFIG_HOME", &config)
        .env("XDG_CACHE_HOME", &cache)
        .env("XDG_DATA_HOME", &data)
        .env("WAYLAND_DISPLAY", &wayland_display)
        .env("LANG", "C.UTF-8")
        .env("LC_ALL", "C.UTF-8")
        .env("TMPDIR", "/tmp")
        .env("XDG_SESSION_TYPE", "wayland")
        .env("GDK_BACKEND", "wayland")
        .env("GDK_GL", "disable")
        .env("GDK_SCALE", "1")
        .env("NO_AT_BRIDGE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::from(out_file))
        .stderr(Stdio::from(err_file));
    let child = cmd
        .spawn()
        .unwrap_or_else(|e| panic!("spawn fixture {}: {e}", binary.display()));
    let pid = child.id();
    AppProc {
        child,
        pid,
        log_path,
        out_path,
        err_path,
        reaped: false,
    }
}

struct TermProc {
    child: Child,
    pid: u32,
    proof: PathBuf,
    log_path: PathBuf,
    reaped: bool,
}

impl TermProc {
    fn alive(&mut self) -> bool {
        !self.reaped && matches!(self.child.try_wait(), Ok(None))
    }

    fn assert_alive(&mut self, context: &str) {
        assert!(
            self.alive(),
            "terminal process {} exited during {context}; log={:?}",
            self.pid,
            bounded(&fs::read_to_string(&self.log_path).unwrap_or_default())
        );
    }

    fn terminate(&mut self) {
        terminate_child_tree(&mut self.child, self.pid, &mut self.reaped);
    }
}

impl Drop for TermProc {
    fn drop(&mut self) {
        if !self.reaped {
            terminate_child_tree(&mut self.child, self.pid, &mut self.reaped);
        }
    }
}

fn spawn_foot_terminal(sess: &SessionProc, binary: &Path, name: &str) -> TermProc {
    let runtime = &sess.runtime_dir;
    let term_dir = runtime.join(name);
    let home = term_dir.join("home");
    let config = home.join("config");
    let cache = home.join("cache");
    fs::create_dir_all(&config).expect("create terminal config dir");
    fs::create_dir_all(&cache).expect("create terminal cache dir");
    let proof = term_dir.join("proof.txt");
    let log_path = term_dir.join("foot.log");
    let out_path = term_dir.join("foot.out");
    let wayland_display = sess
        .socket_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("wayland-0")
        .to_string();
    let out_file = File::create(&out_path).expect("create terminal stdout");
    let log_file = File::create(&log_path).expect("create terminal stderr");
    let mut cmd = Command::new("foot");
    cmd.arg("-o")
        .arg("font=DejaVu Sans Mono:size=8")
        .arg("-o")
        .arg("pad=0x0")
        .arg("-o")
        .arg("csd.preferred=none")
        .arg("-w")
        .arg("320x240")
        .arg("-D")
        .arg(runtime)
        .arg(binary)
        .arg("--log")
        .arg(&proof);
    cmd.env_clear()
        .env(
            "PATH",
            "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        )
        .env("HOME", &home)
        .env("XDG_RUNTIME_DIR", runtime)
        .env("XDG_CONFIG_HOME", &config)
        .env("XDG_CACHE_HOME", &cache)
        .env("XDG_DATA_HOME", home.join("data"))
        .env("WAYLAND_DISPLAY", &wayland_display)
        .env("LANG", "C.UTF-8")
        .env("LC_ALL", "C.UTF-8")
        .env("TMPDIR", "/tmp")
        .stdin(Stdio::null())
        .stdout(Stdio::from(out_file))
        .stderr(Stdio::from(log_file));
    let child = cmd.spawn().expect("spawn unmodified foot terminal");
    let pid = child.id();
    TermProc {
        child,
        pid,
        proof,
        log_path,
        reaped: false,
    }
}

fn wait_terminal_ready(term: &mut TermProc, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        let text = fs::read_to_string(&term.proof).unwrap_or_default();
        if text.lines().any(|line| line == "READY") {
            return;
        }
        term.assert_alive("terminal fixture ready");
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for terminal fixture READY; proof={:?}",
                bounded(&text)
            );
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn wait_log_line(app: &mut AppProc, line: &str, timeout: Duration) -> usize {
    let deadline = Instant::now() + timeout;
    loop {
        let text = fs::read_to_string(&app.log_path).unwrap_or_default();
        let count = text.lines().filter(|candidate| *candidate == line).count();
        if count > 0 {
            return count;
        }
        if !app.alive() {
            panic!(
                "app {} exited waiting for log line {line:?}; log={:?}",
                app.pid,
                bounded(&text)
            );
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for app log line {line:?}; log={:?}",
                bounded(&text)
            );
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

// ---------------------------------------------------------------------------
// Real pinned Omarchy config + external Lua and Hyprland adapter fixtures.
// ---------------------------------------------------------------------------

struct InputBroker {
    stream: UnixStream,
}

impl InputBroker {
    fn connect(sess: &SessionProc) -> Self {
        let stream = UnixStream::connect(sess.input_socket_path()).expect("connect input.sock");
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        Self { stream }
    }

    fn send(&mut self, line: &str) {
        self.stream
            .write_all(line.as_bytes())
            .and_then(|_| self.stream.write_all(b"\n"))
            .and_then(|_| self.stream.flush())
            .unwrap_or_else(|e| panic!("send input source line {line:?}: {e}"));
    }

    fn hello(&mut self, name: &str) {
        self.send(&format!("hello caps=keyboard,pointer name={name}"));
    }

    fn modifiers(&mut self, depressed: u32, latched: u32, locked: u32, group: u32) {
        self.send(&format!("modifiers {depressed} {latched} {locked} {group}"));
    }

    fn key(&mut self, code: u32, pressed: bool) {
        self.send(&format!(
            "key {code} {}",
            if pressed { "pressed" } else { "released" }
        ));
    }

    fn tap(&mut self, code: u32) {
        self.key(code, true);
        self.key(code, false);
    }

    fn pointer_click(&mut self, x: i32, y: i32) {
        self.send(&format!("pointer-move {x} {y}"));
        self.send(&format!("pointer-button {BTN_LEFT} pressed"));
        self.send(&format!("pointer-button {BTN_LEFT} released"));
    }
}

fn wait_quiet(sess: &SessionProc, what: &str) -> BTreeMap<String, String> {
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
                && s.get("wm_tx_pending").is_none_or(|v| v == "0")
        },
        T,
        what,
    )
}

fn wait_source_connected(sess: &SessionProc) {
    sess.wait_status(
        |s| s.get("input_source_connected").is_some_and(|v| v == "1"),
        T,
        "input source connected",
    );
}

fn inspect_workspace(sess: &SessionProc) -> JsonValue {
    sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Workspace,
    })
}

fn find_window(sess: &SessionProc, app_id: &str) -> Option<JsonValue> {
    let workspace = inspect_workspace(sess);
    array_field(&workspace, "windows")
        .iter()
        .find(|window| window.field("app_id").and_then(JsonValue::as_str) == Some(app_id))
        .cloned()
}

fn wait_window(sess: &SessionProc, app_id: &str, timeout: Duration) -> JsonValue {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(entry) = find_window(sess, app_id) {
            return entry;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for window {app_id}: {:?}",
                inspect_workspace(sess)
            );
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn session_and_layout(sess: &SessionProc) -> (String, u64) {
    let workspace = inspect_workspace(sess);
    (
        str_field(&workspace, "authority_session_id").to_string(),
        u64_field(&workspace, "layout_generation"),
    )
}

fn apply_action(
    sess: &SessionProc,
    action: ControlAction,
    layout_generation: u64,
    session_id: &str,
) -> JsonValue {
    let response = sess.control_cmd(&ControlCommand::Apply {
        action,
        expected_layout_generation: layout_generation,
        expected_session_id: session_id.to_string(),
    });
    assert!(
        bool_field(&response, "ok"),
        "apply action failed: {response:?}"
    );
    response
}

fn focus_app(sess: &SessionProc, app_id: &str) -> String {
    let workspace = inspect_workspace(sess);
    let entry = array_field(&workspace, "windows")
        .iter()
        .find(|window| window.field("app_id").and_then(JsonValue::as_str) == Some(app_id))
        .cloned()
        .unwrap_or_else(|| panic!("window {app_id} missing while focusing"));
    let window_id = u64_field(&entry, "window_id");
    let key = str_field(&entry, "key").to_string();
    let entry_workspace = u64_field(&entry, "workspace");
    let current_workspace = u64_field(&workspace, "workspace");
    let focus = workspace
        .field("focus")
        .and_then(JsonValue::as_str)
        .unwrap_or("-");
    let visible = bool_field(&entry, "visible");
    if focus != key || entry_workspace != current_workspace || !visible {
        let session = str_field(&workspace, "authority_session_id").to_string();
        let layout = u64_field(&workspace, "layout_generation");
        apply_action(
            sess,
            ControlAction::FocusWindow { window_id },
            layout,
            &session,
        );
        wait_quiet(sess, "focus app window");
    }
    key
}

fn visible_window_origin(sess: &SessionProc, key: &str) -> (i32, i32) {
    let status = sess.status();
    let layout = parse_wm_layout(&status).expect("parse wm_layout");
    let entry = layout
        .iter()
        .find(|entry| entry.key() == key && entry.visible)
        .unwrap_or_else(|| panic!("visible window {key} missing from wm_layout"));
    (entry.x, entry.y)
}

struct LuaFixture {
    config: PathBuf,
    shell: PathBuf,
    bin_dir: PathBuf,
    omarchy_path: PathBuf,
    stub_log: PathBuf,
}

fn setup_lua_fixture(sess: &SessionProc) -> LuaFixture {
    let base = sess.runtime_dir.join("perf-lua-fixture");
    let home = base.join("home");
    let bin_dir = home.join("bin");
    for dir in [
        home.join(".config"),
        home.join(".local/state"),
        home.join(".local/share"),
        home.join(".cache"),
        bin_dir.clone(),
    ] {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)
            .expect("create fixture dir");
    }
    let config_dir = home.join(".config/hypr");
    let copied = copy_tree(Path::new(PINNED_CONFIG), &config_dir);
    assert!(copied > 0, "pinned Omarchy config copy empty");
    fs::copy(PINNED_TERM_LIST, home.join(".config/xdg-terminals.list"))
        .expect("copy pinned terminal preference list");
    write_executable(
        &bin_dir.join("uwsm-app"),
        "#!/bin/sh\n\
         while [ $# -gt 0 ]; do\n\
           case \"$1\" in\n\
             -p) shift 2 ;;\n\
             --) shift; break ;;\n\
             -*) shift ;;\n\
             *) break ;;\n\
           esac\n\
         done\n\
         exec \"$@\"\n",
    );
    let proof = base.join("proof.txt");
    let shell = home.join("fixture-shell");
    write_executable(
        &shell,
        &format!(
            "#!/bin/sh\n\
             printf 'READY\\n' >> {proof}\n\
             while IFS= read -r line; do\n\
               printf 'LINE:%s\\n' \"$line\" >> {proof}\n\
               printf 'MARKER:%s\\n' \"$line\"\n\
             done\n",
            proof = sh_quote(&proof)
        ),
    );
    let stubs = setup_omarchy_stubs(&base);
    let home = bin_dir.parent().expect("perf fixture home");
    common::configure_session_env(sess, home, &bin_dir, &stubs.root, &shell);
    LuaFixture {
        config: config_dir.join("hyprland.lua"),
        shell,
        bin_dir,
        omarchy_path: stubs.root,
        stub_log: stubs.record,
    }
}

fn wait_startup_stubs(fx: &LuaFixture) {
    let deadline = Instant::now() + STEP_BOUND;
    loop {
        let log = fs::read_to_string(&fx.stub_log).unwrap_or_default();
        if log.contains("CMD:omarchy-hook post-boot")
            && log.contains("CMD:systemctl --user start omarchy-browser-prewarm.service")
            && log.contains("CMD:omarchy-launch-shell")
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for pinned autostart stubs; log={:?}",
            bounded(&log)
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let log = fs::read_to_string(&fx.stub_log).unwrap_or_default();
    for needle in [
        "CMD:dbus-update-activation-environment --systemd --all",
        "CMD:omarchy-launch-shell",
        "CMD:omarchy-provision-first-run",
        "CMD:omarchy-provision-next-boot",
        "CMD:sleep 2",
        "CMD:systemctl --user start omarchy-browser-prewarm.service",
        "CMD:omarchy-powerprofiles-init",
        "CMD:omarchy-hyprland-software-rendering",
        "CMD:omarchy-hyprland-monitor-watch",
        "CMD:omarchy-drive-automount",
        "CMD:omarchy-hook post-boot",
    ] {
        assert!(log.contains(needle), "missing startup stub {needle}: {log}");
    }
    assert_eq!(
        log.matches("CMD:omarchy-launch-shell").count(),
        1,
        "autostart must launch the shell stub once"
    );
}

struct LuaAdapterProc {
    child: Child,
    pid: u32,
    stdin: Option<std::process::ChildStdin>,
    log_path: PathBuf,
    err_path: PathBuf,
    reaped: bool,
}

impl LuaAdapterProc {
    fn spawn(
        sess: &SessionProc,
        fx: &LuaFixture,
        log: &Path,
        lua_timeout_ms: u64,
        config_mode: &str,
    ) -> Self {
        let out = log.with_extension("stdout");
        let err = log.with_extension("stderr");
        let out_file = File::create(&out).expect("create Lua adapter stdout");
        let err_file = File::create(&err).expect("create Lua adapter stderr");
        let display = sess
            .socket_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("wayland-0")
            .to_string();
        let path = format!(
            "{}:{}/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
            fx.bin_dir.display(),
            fx.omarchy_path.display()
        );
        let home = fx.bin_dir.parent().expect("lua fixture home dir");
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_pikes-compat-lua"));
        cmd.arg("--runtime-dir")
            .arg(&sess.runtime_dir)
            .arg("--config")
            .arg(&fx.config)
            .arg("--home")
            .arg(home)
            .arg("--omarchy-path")
            .arg(&fx.omarchy_path)
            .arg("--log")
            .arg(log)
            .arg("--lua-timeout-ms")
            .arg(lua_timeout_ms.to_string())
            .arg("--config-mode")
            .arg(config_mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::from(out_file))
            .stderr(Stdio::from(err_file));
        cmd.env_clear()
            .env("PATH", path)
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_STATE_HOME", home.join(".local/state"))
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("XDG_RUNTIME_DIR", &sess.runtime_dir)
            .env("WAYLAND_DISPLAY", display)
            .env("XDG_CURRENT_DESKTOP", "Hyprland")
            .env("OMARCHY_PATH", &fx.omarchy_path)
            .env("SHELL", &fx.shell)
            .env("LANG", "C.UTF-8")
            .env("LC_ALL", "C.UTF-8")
            .env("TMPDIR", "/tmp");
        let mut child = cmd.spawn().expect("spawn pikes-compat-lua");
        let pid = child.id();
        let stdin = child.stdin.take();
        Self {
            child,
            pid,
            stdin,
            log_path: log.to_path_buf(),
            err_path: err,
            reaped: false,
        }
    }

    fn send_line(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().expect("adapter stdin open");
        stdin
            .write_all(line.as_bytes())
            .and_then(|_| stdin.write_all(b"\n"))
            .and_then(|_| stdin.flush())
            .expect("write adapter control");
    }

    fn log_text(&self) -> String {
        fs::read_to_string(&self.log_path).unwrap_or_default()
    }

    fn stderr_text(&self) -> String {
        fs::read_to_string(&self.err_path).unwrap_or_default()
    }

    fn alive(&mut self) -> bool {
        !self.reaped && matches!(self.child.try_wait(), Ok(None))
    }

    fn terminate(&mut self) {
        terminate_child_tree(&mut self.child, self.pid, &mut self.reaped);
    }
}

impl Drop for LuaAdapterProc {
    fn drop(&mut self) {
        if !self.reaped {
            terminate_child_tree(&mut self.child, self.pid, &mut self.reaped);
        }
    }
}

fn wait_log_contains(log: &Path, needle: &str, timeout: Duration, what: &str) {
    let deadline = Instant::now() + timeout;
    loop {
        let text = fs::read_to_string(log).unwrap_or_default();
        if text.lines().any(|line| line.contains(needle)) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{what}: timeout waiting for {needle:?}; log={:?}",
            bounded(&text)
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn wait_lua_configured(
    sess: &SessionProc,
    adapter: &mut LuaAdapterProc,
    expected: (u64, usize, usize, usize, usize),
    what: &str,
) {
    let (generation, records, native, aliases, globals) = expected;
    let deadline = Instant::now() + STEP_BOUND;
    loop {
        if !adapter.alive() {
            panic!(
                "pikes-compat-lua exited before configured ({what}); log={:?} stderr={:?}",
                bounded(&adapter.log_text()),
                bounded(&adapter.stderr_text())
            );
        }
        let status = sess.status();
        let ok = status.get("adapter_connected").map(String::as_str) == Some("1")
            && status.get("adapter_installs_ok").map(String::as_str) == Some("1")
            && status.get("adapter_installs_rejected").map(String::as_str) == Some("0")
            && status.get("bindings_installed").map(String::as_str) == Some("1")
            && status.get("bindings_mode").map(String::as_str) == Some("configured")
            && status.get("bindings_defaults_active").map(String::as_str) == Some("0")
            && status
                .get("bindings_generation")
                .and_then(|v| v.parse::<u64>().ok())
                == Some(generation)
            && status
                .get("bindings_records")
                .and_then(|v| v.parse::<usize>().ok())
                == Some(records)
            && status
                .get("bindings_native")
                .and_then(|v| v.parse::<usize>().ok())
                == Some(native)
            && status
                .get("bindings_aliases")
                .and_then(|v| v.parse::<usize>().ok())
                == Some(aliases)
            && status
                .get("bindings_globals")
                .and_then(|v| v.parse::<usize>().ok())
                == Some(globals)
            && status.get("bindings_rejected").map(String::as_str) == Some("0");
        if ok {
            return;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for configured Lua adapter ({what}); status={:?}; log={:?}",
                bounded(&format!("{status:?}")),
                bounded(&adapter.log_text())
            );
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

struct HyprAdapterProc {
    child: Child,
    pid: u32,
    request_socket: PathBuf,
    reaped: bool,
}

impl HyprAdapterProc {
    fn spawn(sess: &SessionProc, signature: &str) -> Self {
        let runtime = &sess.runtime_dir;
        let log_path = runtime.join("compat-hypr.log");
        let err_path = runtime.join("compat-hypr.err");
        let err_file = File::create(&err_path).expect("create compat-hypr stderr");
        let child = Command::new(env!("CARGO_BIN_EXE_pikes-compat-hypr"))
            .env("XDG_RUNTIME_DIR", runtime)
            .arg("--runtime-dir")
            .arg(runtime)
            .arg("--signature")
            .arg(signature)
            .arg("--log")
            .arg(&log_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(err_file))
            .spawn()
            .expect("spawn pikes-compat-hypr");
        let pid = child.id();
        let socket_dir = runtime.join("hypr").join(signature);
        let request_socket = socket_dir.join(".socket.sock");
        let event_socket = socket_dir.join(".socket2.sock");
        let deadline = Instant::now() + T;
        loop {
            if request_socket.exists()
                && event_socket.exists()
                && UnixStream::connect(&event_socket).is_ok()
                && try_raw_request(&request_socket, b"j/status").as_deref()
                    == Ok("{\"configProvider\":\"lua\",\"backend\":\"error\"}")
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "timeout waiting for compat-hypr sockets under {}",
                socket_dir.display()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        Self {
            child,
            pid,
            request_socket,
            reaped: false,
        }
    }

    fn request(&self, request: &str) -> String {
        raw_request(&self.request_socket, request.as_bytes())
    }

    fn alive(&mut self) -> bool {
        !self.reaped && matches!(self.child.try_wait(), Ok(None))
    }

    fn terminate(&mut self) {
        terminate_child_tree(&mut self.child, self.pid, &mut self.reaped);
    }
}

impl Drop for HyprAdapterProc {
    fn drop(&mut self) {
        if !self.reaped {
            terminate_child_tree(&mut self.child, self.pid, &mut self.reaped);
        }
    }
}

fn try_raw_request(path: &Path, bytes: &[u8]) -> Result<String, String> {
    let mut stream = UnixStream::connect(path).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    stream.write_all(bytes).map_err(|e| e.to_string())?;
    let _ = stream.flush();
    let mut out = Vec::new();
    std::io::Read::read_to_end(&mut stream, &mut out).map_err(|e| e.to_string())?;
    String::from_utf8(out).map_err(|e| e.to_string())
}

fn raw_request(path: &Path, bytes: &[u8]) -> String {
    try_raw_request(path, bytes)
        .unwrap_or_else(|e| panic!("request to {} failed: {e}", path.display()))
}

// ---------------------------------------------------------------------------
// /proc measurement and process-identity verification.
// ---------------------------------------------------------------------------

fn proc_stat(pid: u32) -> String {
    fs::read_to_string(format!("/proc/{pid}/stat"))
        .unwrap_or_else(|e| panic!("read /proc/{pid}/stat: {e}"))
}

fn proc_cmdline(pid: u32) -> Vec<u8> {
    fs::read(format!("/proc/{pid}/cmdline"))
        .unwrap_or_else(|e| panic!("read /proc/{pid}/cmdline: {e}"))
}

fn verify_role_pid(role: &str, pid: u32, expected_ppid: Option<u32>, needles: &[&str]) {
    assert!(pid > 0, "role {role} pid must be positive");
    let stat = proc_stat(pid);
    let state = stat
        .rfind(')')
        .and_then(|idx| stat[idx + 1..].split_whitespace().next());
    assert_ne!(state, Some("Z"), "role {role} pid {pid} is a zombie");
    if let Some(expected) = expected_ppid {
        assert_eq!(
            perf::parse_proc_stat_ppid(&stat),
            Some(expected),
            "role {role} pid {pid} parent mismatch"
        );
    }
    let raw = proc_cmdline(pid);
    let args = perf::decode_cmdline(&raw);
    assert!(!args.is_empty(), "role {role} pid {pid} has empty cmdline");
    for needle in needles {
        assert!(
            args.iter().any(|arg| arg.contains(needle)),
            "role {role} pid {pid} cmdline missing {needle:?}: {args:?}"
        );
    }
}

fn arg_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|pair| pair[0] == flag)
        .map(|pair| pair[1].as_str())
}

fn find_foot_pty(foot_pid: u32, term_bin: &Path, timeout: Duration) -> u32 {
    let needle = term_bin.to_string_lossy().to_string();
    let deadline = Instant::now() + timeout;
    loop {
        for pid in all_descendants(foot_pid) {
            let Ok(raw) = fs::read(format!("/proc/{pid}/cmdline")) else {
                continue;
            };
            if perf::cmdline_args_contain(&raw, &needle)
                && perf::parse_proc_stat_ppid(&proc_stat(pid)) == Some(foot_pid)
            {
                return pid;
            }
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for foot PTY child containing {needle:?}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn try_read_smaps(pid: u32) -> Option<SmapsRollup> {
    let path = format!("/proc/{pid}/smaps_rollup");
    let text = fs::read_to_string(&path).ok()?;
    perf::parse_smaps_rollup(&text).ok()
}

#[derive(Clone, Debug, Default)]
struct DynamicMemoryRole {
    pids: BTreeSet<u32>,
    max: SmapsRollup,
}

struct DynamicMemoryResult {
    roles: BTreeMap<&'static str, DynamicMemoryRole>,
    last_classified: Vec<perf::ClassifiedProcess>,
    union_pids: BTreeSet<u32>,
    presence_samples: BTreeMap<&'static str, usize>,
    missing_reads: BTreeMap<&'static str, usize>,
    cgroup_current_max: u64,
    sample_role_totals: Vec<BTreeMap<&'static str, SmapsRollup>>,
    single_pass_best: Option<(usize, perf::BoundaryTotals)>,
}

/// Discover and sample every live process belonging to the deployment roots
/// on each sample. Descendants (worker, Lua interpreter, helper children, foot
/// PTY child) are attributed by role; unrelated processes are excluded by the
/// pure classifier. Per-role maxima are the per-field maximum over samples of
/// the sum of all live processes in that role at that sample; summing them into
/// boundaries yields a conservative aggregate, never a simultaneous peak. One
/// single-pass sample's boundary totals are recorded alongside it.
fn sample_dynamic_memory(roots: &perf::DeploymentRoots) -> DynamicMemoryResult {
    let mut result = DynamicMemoryResult {
        roles: BTreeMap::new(),
        last_classified: Vec::new(),
        union_pids: BTreeSet::new(),
        presence_samples: BTreeMap::new(),
        missing_reads: BTreeMap::new(),
        cgroup_current_max: 0,
        sample_role_totals: Vec::new(),
        single_pass_best: None,
    };
    for sample in 0..MEMORY_SAMPLES {
        let classified = discover_deployment(roots);
        let mut roles_this_sample: BTreeSet<&'static str> = BTreeSet::new();
        let mut sample_rollups: BTreeMap<&'static str, Vec<SmapsRollup>> = BTreeMap::new();
        let missing_before: usize = result.missing_reads.values().sum();
        for process in &classified {
            result.union_pids.insert(process.pid);
            result
                .roles
                .entry(process.role)
                .or_default()
                .pids
                .insert(process.pid);
            roles_this_sample.insert(process.role);
            match try_read_smaps(process.pid) {
                Some(rollup) => sample_rollups.entry(process.role).or_default().push(rollup),
                None => {
                    *result.missing_reads.entry(process.role).or_default() += 1;
                }
            }
        }
        for role in roles_this_sample {
            *result.presence_samples.entry(role).or_default() += 1;
        }
        let mut sample_role_totals: BTreeMap<&'static str, SmapsRollup> = BTreeMap::new();
        for (role, rollups) in sample_rollups {
            let total = perf::total_smaps(&rollups);
            let max = &mut result.roles.entry(role).or_default().max;
            max.pss_kib = max.pss_kib.max(total.pss_kib);
            max.rss_kib = max.rss_kib.max(total.rss_kib);
            max.uss_kib = max.uss_kib.max(total.uss_kib);
            max.shared_kib = max.shared_kib.max(total.shared_kib);
            max.private_kib = max.private_kib.max(total.private_kib);
            sample_role_totals.insert(role, total);
        }
        let missing_after: usize = result.missing_reads.values().sum();
        if missing_after == missing_before {
            let boundaries = perf::boundary_totals(&sample_role_totals);
            let workload_pss = boundaries.compositor_and_application_workload.pss_kib;
            let replace = result.single_pass_best.as_ref().is_none_or(|(_, best)| {
                workload_pss > best.compositor_and_application_workload.pss_kib
            });
            if replace {
                result.single_pass_best = Some((sample, boundaries));
            }
        }
        result.sample_role_totals.push(sample_role_totals);
        result.cgroup_current_max = result.cgroup_current_max.max(read_cgroup_memory().current);
        if sample + 1 < MEMORY_SAMPLES {
            std::thread::sleep(Duration::from_millis(MEMORY_SAMPLE_INTERVAL_MS));
        }
        result.last_classified = classified;
    }
    let maxima = perf::conservative_role_maxima(&result.sample_role_totals);
    for (role, max) in maxima {
        if let Some(entry) = result.roles.get_mut(role) {
            entry.max = max;
        }
    }
    result
}

fn proc_idle_cpu_ns(pid: u32) -> (u64, &'static str) {
    if let Ok(entries) = fs::read_dir(format!("/proc/{pid}/task")) {
        let mut total = 0u64;
        let mut seen = 0usize;
        for entry in entries.flatten() {
            if let Ok(text) = fs::read_to_string(entry.path().join("schedstat")) {
                if let Some(ns) = perf::parse_schedstat_runtime_ns(&text) {
                    total = total.saturating_add(ns);
                    seen += 1;
                }
            }
        }
        if seen > 0 {
            return (total, "task_schedstat_ns");
        }
    }
    let ticks = perf::parse_proc_stat_cpu_ticks(&proc_stat(pid)).unwrap_or(0);
    (ticks.saturating_mul(10_000_000), "proc_stat_ticks_10ms")
}

fn proc_idle_ctxt_switches(pid: u32) -> (u64, u64) {
    let mut voluntary = 0u64;
    let mut nonvoluntary = 0u64;
    let mut seen = 0usize;
    if let Ok(entries) = fs::read_dir(format!("/proc/{pid}/task")) {
        for entry in entries.flatten() {
            if let Ok(text) = fs::read_to_string(entry.path().join("status")) {
                let (v, n) = perf::parse_ctxt_switches(&text);
                voluntary = voluntary.saturating_add(v);
                nonvoluntary = nonvoluntary.saturating_add(n);
                seen += 1;
            }
        }
    }
    if seen == 0 {
        if let Ok(text) = fs::read_to_string(format!("/proc/{pid}/status")) {
            return perf::parse_ctxt_switches(&text);
        }
    }
    (voluntary, nonvoluntary)
}

#[derive(Clone, Debug)]
struct IdleProcessSample {
    pid: u32,
    role: &'static str,
    cpu_ns: u64,
    cpu_source: &'static str,
    voluntary: u64,
    nonvoluntary: u64,
}

fn discover_idle_snapshot(roots: &perf::DeploymentRoots) -> Vec<IdleProcessSample> {
    discover_deployment(roots)
        .into_iter()
        .map(|process| {
            let (cpu_ns, cpu_source) = proc_idle_cpu_ns(process.pid);
            let (voluntary, nonvoluntary) = proc_idle_ctxt_switches(process.pid);
            IdleProcessSample {
                pid: process.pid,
                role: process.role,
                cpu_ns,
                cpu_source,
                voluntary,
                nonvoluntary,
            }
        })
        .collect()
}

#[derive(Clone, Debug, Default)]
struct RoleIdleDelta {
    pids: BTreeSet<u32>,
    cpu_ns: u64,
    voluntary: u64,
    nonvoluntary: u64,
    ctxt_switches: u64,
    cpu_sources: BTreeSet<&'static str>,
}

impl RoleIdleDelta {
    fn cpu_source_label(&self) -> &'static str {
        if self.cpu_sources.len() == 1 {
            self.cpu_sources.iter().next().copied().unwrap_or("none")
        } else if self.cpu_sources.is_empty() {
            "none"
        } else {
            "mixed"
        }
    }
}

fn compute_idle_deltas(
    before: &[IdleProcessSample],
    after: &[IdleProcessSample],
) -> (
    BTreeMap<&'static str, RoleIdleDelta>,
    Vec<String>,
    Vec<String>,
) {
    let before_map: BTreeMap<u32, &IdleProcessSample> =
        before.iter().map(|sample| (sample.pid, sample)).collect();
    let after_map: BTreeMap<u32, &IdleProcessSample> =
        after.iter().map(|sample| (sample.pid, sample)).collect();
    let mut roles: BTreeMap<&'static str, RoleIdleDelta> = BTreeMap::new();
    let mut appeared = Vec::new();
    let mut exited = Vec::new();
    for sample in after {
        let Some(prior) = before_map.get(&sample.pid) else {
            appeared.push(format!("{}:{}", sample.role, sample.pid));
            continue;
        };
        assert_eq!(
            prior.role, sample.role,
            "idle window role changed for pid {}",
            sample.pid
        );
        let voluntary = sample.voluntary.saturating_sub(prior.voluntary);
        let nonvoluntary = sample.nonvoluntary.saturating_sub(prior.nonvoluntary);
        let entry = roles.entry(sample.role).or_default();
        entry.pids.insert(sample.pid);
        entry.cpu_ns = entry
            .cpu_ns
            .saturating_add(sample.cpu_ns.saturating_sub(prior.cpu_ns));
        entry.voluntary = entry.voluntary.saturating_add(voluntary);
        entry.nonvoluntary = entry.nonvoluntary.saturating_add(nonvoluntary);
        entry.ctxt_switches = entry
            .ctxt_switches
            .saturating_add(voluntary.saturating_add(nonvoluntary));
        entry.cpu_sources.insert(sample.cpu_source);
    }
    for sample in before {
        if !after_map.contains_key(&sample.pid) {
            exited.push(format!("{}:{}", sample.role, sample.pid));
        }
    }
    (roles, appeared, exited)
}

struct CgroupMemory {
    current: u64,
    peak: u64,
    max: String,
    oom: u64,
    oom_kill: u64,
    pids_current: u64,
    pids_peak: u64,
}

fn read_cgroup_memory() -> CgroupMemory {
    let read = |name: &str| {
        fs::read_to_string(format!("/sys/fs/cgroup/{name}"))
            .unwrap_or_else(|e| panic!("read /sys/fs/cgroup/{name}: {e}"))
    };
    let read_opt = |name: &str| -> Option<u64> {
        fs::read_to_string(format!("/sys/fs/cgroup/{name}"))
            .ok()
            .and_then(|text| text.trim().parse::<u64>().ok())
    };
    let current = read("memory.current")
        .trim()
        .parse::<u64>()
        .expect("memory.current numeric");
    let peak = read("memory.peak")
        .trim()
        .parse::<u64>()
        .expect("memory.peak numeric");
    let max = read("memory.max").trim().to_string();
    let events = read("memory.events");
    let map: BTreeMap<&str, u64> = events
        .lines()
        .filter_map(|line| line.split_once(' '))
        .filter_map(|(key, value)| {
            value
                .trim()
                .parse::<u64>()
                .ok()
                .map(|value| (key.trim(), value))
        })
        .collect();
    CgroupMemory {
        current,
        peak,
        max,
        oom: map.get("oom").copied().unwrap_or(0),
        oom_kill: map.get("oom_kill").copied().unwrap_or(0),
        pids_current: read_opt("pids.current").unwrap_or(0),
        pids_peak: read_opt("pids.peak").unwrap_or(0),
    }
}

fn status_u64(status: &BTreeMap<String, String>, key: &str) -> u64 {
    status
        .get(key)
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or_else(|| {
            panic!(
                "missing numeric status {key}: {}",
                bounded(&format!("{status:?}"))
            )
        })
}

// ---------------------------------------------------------------------------
// Output/frame oracles.
// ---------------------------------------------------------------------------

fn output_frame(sess: &SessionProc) -> Option<(OutputHeader, Vec<u8>)> {
    sess.read_output()
}

fn wait_output_predicate<F: FnMut(&OutputHeader, &[u8]) -> bool>(
    sess: &SessionProc,
    timeout: Duration,
    mut pred: F,
    what: &str,
) -> (OutputHeader, Vec<u8>) {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some((header, pixels)) = output_frame(sess) {
            if header.epoch >= 1 && pred(&header, &pixels) {
                return (header, pixels);
            }
        }
        if Instant::now() >= deadline {
            let got = output_frame(sess).map(|(header, _)| header);
            panic!("timeout waiting for output frame ({what}); last header {got:?}");
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn rect_matches(pixels: &[u8], x: i32, y: i32, w: u32, h: u32, color: [u8; 4]) -> bool {
    if x < 0 || y < 0 || w == 0 || h == 0 {
        return false;
    }
    let x0 = x as u32;
    let y0 = y as u32;
    if x0 + w > OUTPUT_WIDTH || y0 + h > OUTPUT_HEIGHT {
        return false;
    }
    let pixel = [color[0], color[1], color[2], 0xFF];
    for oy in y0..y0 + h {
        for ox in x0..x0 + w {
            let index = ((oy as usize) * OUTPUT_WIDTH as usize + ox as usize) * 4;
            if pixels.get(index..index + 4) != Some(pixel.as_slice()) {
                return false;
            }
        }
    }
    true
}

fn rect_matches_with_patch(
    pixels: &[u8],
    rect: (i32, i32, u32, u32),
    patch: (i32, i32, u32, u32),
    base_color: [u8; 4],
    patch_color: [u8; 4],
) -> bool {
    if !rect_matches(pixels, patch.0, patch.1, patch.2, patch.3, patch_color) {
        return false;
    }
    let (x, y, w, h) = rect;
    if x < 0 || y < 0 || w == 0 || h == 0 {
        return false;
    }
    let base = [base_color[0], base_color[1], base_color[2], 0xFF];
    for oy in y..y + (h as i32) {
        for ox in x..x + (w as i32) {
            let in_patch = ox >= patch.0
                && ox < patch.0 + patch.2 as i32
                && oy >= patch.1
                && oy < patch.1 + patch.3 as i32;
            let index = ((oy as usize) * OUTPUT_WIDTH as usize + ox as usize) * 4;
            let expected = if in_patch {
                [patch_color[0], patch_color[1], patch_color[2], 0xFF]
            } else {
                base
            };
            if pixels.get(index..index + 4) != Some(expected.as_slice()) {
                return false;
            }
        }
    }
    true
}

fn wait_rect_color(
    sess: &SessionProc,
    min_seq: u64,
    rect: (i32, i32, u32, u32),
    color: [u8; 4],
    worker_pid: u32,
    what: &str,
) -> OutputHeader {
    let (x, y, w, h) = rect;
    let (header, _) = wait_output_predicate(
        sess,
        T,
        |header, pixels| {
            header.width == OUTPUT_WIDTH
                && header.height == OUTPUT_HEIGHT
                && header.pid == worker_pid
                && header.seq > min_seq
                && rect_matches(pixels, x, y, w, h, color)
        },
        what,
    );
    header
}

fn wait_quiet_output(sess: &SessionProc, what: &str) -> BTreeMap<String, String> {
    wait_quiet(sess, what)
}

/// Wait until authority/worker/adapter queues are idle and all observable
/// scene/worker/output counters are unchanged for a bounded settle interval.
/// This prevents pending Lua rule/callback work from polluting a measured
/// status delta without hiding any failure.
type SettleKey = (u64, u64, u64, u64, u64, u64, u64, u64, u64, u64, u64, u64);

fn wait_measurement_settle(
    sess: &SessionProc,
    quiet_ms: u64,
    what: &str,
) -> BTreeMap<String, String> {
    let deadline = Instant::now() + T;
    let mut last: Option<SettleKey> = None;
    let mut stable_since = Instant::now();
    loop {
        let status = sess.status();
        let quiet = status.get("phase").is_some_and(|v| v == "running")
            && status.get("restoring").is_some_and(|v| v == "0")
            && status.get("in_flight").is_some_and(|v| v == "0")
            && status.get("pending_callbacks").is_some_and(|v| v == "0")
            && status.get("wm_tx_pending").is_none_or(|v| v == "0")
            && status
                .get("adapter_policy_pending")
                .is_none_or(|v| v == "0")
            && status
                .get("adapter_policy_eval_pending")
                .is_none_or(|v| v == "0")
            && status
                .get("adapter_reload_pending")
                .is_none_or(|v| v == "0")
            && status.get("scene_pending").is_none_or(|v| v == "0")
            && status
                .get("pending_scene_callbacks")
                .is_none_or(|v| v == "0")
            && status.get("outbound_queued").is_none_or(|v| v == "0")
            && status.get("scene_generation") == status.get("scene_acked_generation");
        let key = (
            status
                .get("worker_damage_recomposes")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
            status
                .get("worker_full_recomposes")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
            status
                .get("worker_skipped_composes")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
            status
                .get("worker_composed_pixels")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
            status
                .get("worker_reused_layers")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
            status
                .get("snapshot_bytes_copied")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
            status
                .get("scene_generation")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
            status
                .get("worker_output_pixel_bytes")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
            status
                .get("worker_output_write_bytes")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
            status
                .get("worker_output_partial_writes")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
            status
                .get("worker_output_full_writes")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
            sess.read_output()
                .map(|(header, _)| header.seq)
                .unwrap_or(0),
        );
        if quiet && last == Some(key) {
            if stable_since.elapsed() >= Duration::from_millis(quiet_ms) {
                return status;
            }
        } else {
            last = Some(key);
            stable_since = Instant::now();
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout settling {what}; status={:?}",
                bounded(&format!("{status:?}"))
            );
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn layout_entry(layout: &[WmLayoutEntry], key: &str) -> WmLayoutEntry {
    layout
        .iter()
        .find(|entry| entry.key() == key)
        .unwrap_or_else(|| panic!("layout entry {key} missing"))
        .clone()
}

fn verify_layout_oracle(sess: &SessionProc, expected_keys: &[(&str, &str)], what: &str) -> String {
    let status = wait_quiet_output(sess, what);
    let layout = parse_wm_layout(&status).expect("parse wm_layout");
    let mut rects: Vec<(String, i32, i32, u32, u32)> = Vec::new();
    let mut summary = Vec::new();
    for (app_id, key) in expected_keys {
        let entry = layout_entry(&layout, key);
        assert!(
            entry.visible,
            "{what}: window {app_id} key {key} not visible"
        );
        assert!(
            entry.tile_w > 0 && entry.tile_h > 0,
            "{what}: window {app_id} key {key} has zero tile geometry: {entry:?}"
        );
        assert!(
            entry.x >= 0 && entry.y >= 0,
            "{what}: window {app_id} key {key} origin negative: {entry:?}"
        );
        assert!(
            entry.x + entry.tile_w as i32 <= OUTPUT_WIDTH as i32
                && entry.y + entry.tile_h as i32 <= OUTPUT_HEIGHT as i32,
            "{what}: window {app_id} key {key} outside 320x240: {entry:?}"
        );
        summary.push(format!(
            "{app_id}=x{},y{} {}x{} key={}",
            entry.x, entry.y, entry.tile_w, entry.tile_h, key
        ));
        rects.push((
            app_id.to_string(),
            entry.x,
            entry.y,
            entry.tile_w,
            entry.tile_h,
        ));
    }
    for (i, a) in rects.iter().enumerate() {
        for b in rects.iter().skip(i + 1) {
            let overlap = a.1 < b.1 + b.3 as i32
                && b.1 < a.1 + a.3 as i32
                && a.2 < b.2 + b.4 as i32
                && b.2 < a.2 + a.4 as i32;
            assert!(
                !overlap,
                "{what}: visible tiled windows {} and {} overlap: {} vs {}",
                a.0,
                b.0,
                summary[i],
                summary[i + 1]
            );
        }
    }
    summary.join(";")
}

fn verify_hypr_client(
    hypr: &HyprAdapterProc,
    pid: u32,
    class: &str,
    window_id: u64,
    layout: &WmLayoutEntry,
    what: &str,
) {
    let clients_json = hypr.request("j/clients");
    let clients = pikes::core::control::parse_json(clients_json.trim_end(), 64 * 1024)
        .unwrap_or_else(|e| panic!("parse hypr j/clients ({what}): {e}: {clients_json}"));
    let entries = clients
        .as_array()
        .unwrap_or_else(|| panic!("hypr j/clients not array ({what}): {clients_json}"));
    let address = format!("0x{window_id:x}");
    let entry = entries
        .iter()
        .find(|entry| entry.field("pid").and_then(JsonValue::as_u64) == Some(u64::from(pid)))
        .unwrap_or_else(|| panic!("hypr j/clients missing pid {pid} ({what}): {clients_json}"));
    assert_eq!(
        str_field(entry, "address"),
        address,
        "hypr client address ({what})"
    );
    assert_eq!(
        str_field(entry, "class"),
        class,
        "hypr client class ({what})"
    );
    let size = array_field(entry, "size");
    assert_eq!(size.len(), 2, "hypr client size array ({what})");
    assert_eq!(
        size[0].as_u64().unwrap_or(0) as u32,
        layout.tile_w,
        "hypr client width ({what})"
    );
    assert_eq!(
        size[1].as_u64().unwrap_or(0) as u32,
        layout.tile_h,
        "hypr client height ({what})"
    );
}

fn stub_command_count(path: &Path) -> usize {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|line| line.starts_with("CMD:"))
        .count()
}

// ---------------------------------------------------------------------------
// Default-suite pure-helper tests.
// ---------------------------------------------------------------------------

#[test]
fn smaps_rollup_parser_computes_pss_rss_uss_shared_private() {
    let sample = "\
55a1c000-7ffd0000 ---p 00000000 00:00 0                          [rollup]
Rss:                 1200 kB
Pss:                  800 kB
Pss_Anon:            100 kB
Shared_Clean:         100 kB
Shared_Dirty:         200 kB
Private_Clean:         50 kB
Private_Dirty:        750 kB
Swap:                  16 kB
";
    let rollup = perf::parse_smaps_rollup(sample).expect("parse smaps_rollup");
    assert_eq!(rollup.rss_kib, 1200);
    assert_eq!(rollup.pss_kib, 800);
    assert_eq!(rollup.shared_kib, 300);
    assert_eq!(rollup.private_kib, 800);
    assert_eq!(rollup.uss_kib, 800);

    let total = perf::total_smaps(&[rollup, rollup]);
    assert_eq!(total.pss_kib, 1600);
    assert_eq!(total.rss_kib, 2400);
    assert_eq!(total.uss_kib, 1600);
    assert_eq!(total.shared_kib, 600);
    assert_eq!(total.private_kib, 1600);

    assert!(perf::parse_smaps_rollup("Rss: 10 kB\nPss: 5 kB\n").is_err());
    assert!(perf::parse_smaps_rollup(
        "Rss: 10 kB\nPss: nope kB\nShared_Clean: 0 kB\nShared_Dirty: 0 kB\nPrivate_Clean: 0 kB\nPrivate_Dirty: 0 kB\n"
    )
    .is_err());
}

#[test]
fn proc_parsers_handle_comm_parentheses_cmdline_stat_and_ctxt() {
    let stat = "4321 (pikes ) worker) S 1234 4321 4321 0 -1 4194560 100 0 0 0 17 5 0 0 20 0 4 0 99 123456 789012 0 0 0 0 0 0 0 0 0 0 0 0 17 0 0 0 0 0 0 0 0 0 0 0 0 0 0\n";
    assert_eq!(perf::parse_proc_stat_ppid(stat), Some(1234));
    assert_eq!(perf::parse_proc_stat_cpu_ticks(stat), Some(22));

    let cmdline = b"/usr/bin/pikes\0session\0--runtime-dir\0/lab/run/pikes-test-1\0";
    let args = perf::decode_cmdline(cmdline);
    assert_eq!(
        args,
        vec![
            "/usr/bin/pikes",
            "session",
            "--runtime-dir",
            "/lab/run/pikes-test-1"
        ]
    );
    assert!(perf::cmdline_args_contain(cmdline, "/lab/run/pikes-test-1"));
    assert!(!perf::cmdline_args_contain(cmdline, "/lab/run/other"));

    assert_eq!(
        perf::parse_schedstat_runtime_ns("123456 78 9\n"),
        Some(123456)
    );
    let status = "Name:\tpikes\nvoluntary_ctxt_switches:\t7\nnonvoluntary_ctxt_switches:\t3\n";
    assert_eq!(perf::parse_ctxt_switches(status), (7, 3));
}

#[test]
fn timing_summary_reports_nearest_rank_median_p95_p99_worst() {
    let ns = [10_000u64, 20_000, 30_000, 40_000, 50_000];
    let stats = perf::summarize_ns(&ns);
    assert_eq!(stats.samples, 5);
    assert!((stats.median_us - 30.0).abs() < 1e-9);
    assert!((stats.p95_us - 50.0).abs() < 1e-9);
    assert!((stats.p99_us - 50.0).abs() < 1e-9);
    assert!((stats.worst_us - 50.0).abs() < 1e-9);

    let hundred: Vec<u64> = (1..=100).map(|value| value * 1000).collect();
    let stats = perf::summarize_ns(&hundred);
    assert_eq!(stats.samples, 100);
    assert!((stats.median_us - 50.0).abs() < 1e-9);
    assert!((stats.p95_us - 95.0).abs() < 1e-9);
    assert!((stats.p99_us - 99.0).abs() < 1e-9);
    assert!((stats.worst_us - 100.0).abs() < 1e-9);

    let empty = perf::summarize_ns(&[]);
    assert_eq!(empty, TimingStats::default());
    let fields = perf::timing_fields("demo", stats);
    let keys: Vec<&str> = fields.iter().map(|(key, _)| key.as_str()).collect();
    assert_eq!(
        keys,
        vec![
            "timing_demo_samples",
            "timing_demo_median_us",
            "timing_demo_p95_us",
            "timing_demo_p99_us",
            "timing_demo_worst_us"
        ]
    );
    assert_eq!(fields[0].1, "100");
}

#[test]
fn pixel_traffic_baseline_reports_damage_vs_full_frame() {
    let baseline = perf::pixel_traffic_baseline(1200, 1200, 4800, OUTPUT_WIDTH, OUTPUT_HEIGHT)
        .expect("baseline");
    assert_eq!(baseline.client_damage_pixels, 1200);
    assert_eq!(baseline.client_damage_bytes, 4800);
    assert_eq!(baseline.damage_pixels, 1200);
    assert_eq!(baseline.damage_bytes, 4800);
    assert_eq!(baseline.snapshot_bytes_copied, 4800);
    assert_eq!(baseline.full_frame_pixels, 76_800);
    assert_eq!(baseline.full_frame_pixel_bytes, 307_200);
    assert_eq!(baseline.full_frame_write_bytes, 307_264);
    assert!((perf::pixel_traffic_ratio(&baseline) - 64.0).abs() < 1e-9);
    assert!((perf::composition_amplification(&baseline) - 1.0).abs() < 1e-9);
    let amplified = perf::pixel_traffic_baseline(300, 1200, 4800, OUTPUT_WIDTH, OUTPUT_HEIGHT)
        .expect("amplified");
    assert!((perf::composition_amplification(&amplified) - 4.0).abs() < 1e-9);
    let zero = perf::pixel_traffic_baseline(0, 0, 0, OUTPUT_WIDTH, OUTPUT_HEIGHT).expect("zero");
    assert_eq!(perf::pixel_traffic_ratio(&zero), 0.0);
    assert_eq!(perf::composition_amplification(&zero), 0.0);
    assert!(perf::pixel_traffic_baseline(1, 1, 0, u32::MAX, u32::MAX).is_err());
}

#[test]
fn summary_formatter_rejects_invalid_keys_and_newlines() {
    assert_eq!(
        perf::key_value_line("claim", "pikes_only").expect("line"),
        "claim=pikes_only\n"
    );
    assert!(perf::key_value_line("", "x").is_err());
    assert!(perf::key_value_line("bad key", "x").is_err());
    assert!(perf::key_value_line("bad=key", "x").is_err());
    assert!(perf::key_value_line("key", "line1\nline2").is_err());
    let rendered = perf::render_summary(&[
        ("claim".to_string(), "pikes_only".to_string()),
        ("samples".to_string(), "3".to_string()),
    ])
    .expect("render");
    assert_eq!(rendered, "claim=pikes_only\nsamples=3\n");
}

// ---------------------------------------------------------------------------
// Bounded whole-deployment Performance Atlas baseline court.
// ---------------------------------------------------------------------------

#[ignore = "run via ./lab/run perf-baseline (bounded whole-deployment Performance Atlas baseline court)"]
#[test]
fn whole_deployment_performance_baseline_court() {
    let started = Instant::now();
    let test_pid = std::process::id();
    let run_id = std::env::var("PIKES_RUN_ID").unwrap_or_else(|_| "unknown".to_string());
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let gtk_version = pkg_version("gtk+-3.0");
    let foot_version = foot_version();
    let lua_version = lua_version_string();
    let test_exe =
        fs::canonicalize(std::env::current_exe().expect("test exe")).expect("canonical test exe");
    let controller_specs = vec![format!("{},input", test_exe.display())];
    let capture_controllers = vec![test_exe.clone()];
    let data_control_allowlist: Vec<PathBuf> = Vec::new();

    let cgroup_before = read_cgroup_memory();

    // --- 1. Real bounded deployment startup/readiness ----------------------
    let deployment_started = Instant::now();
    let t_session = Instant::now();
    let mut sess = SessionProc::launch_with_input_source_wm_controllers_capture_and_data_control(
        1000,
        3000,
        &controller_specs,
        &capture_controllers,
        &data_control_allowlist,
    );
    sess.wait_epoch_running(1, T);
    let authority_startup_ns = t_session.elapsed().as_nanos() as u64;
    let runtime_str = sess.runtime_dir.to_string_lossy().to_string();

    let t_hypr = Instant::now();
    let mut hypr = HyprAdapterProc::spawn(&sess, HYPR_SIGNATURE);
    let hypr_startup_ns = t_hypr.elapsed().as_nanos() as u64;
    assert_eq!(
        hypr.request("j/status"),
        "{\"configProvider\":\"lua\",\"backend\":\"error\"}"
    );
    let monitors_json = hypr.request("j/monitors");
    assert!(
        monitors_json.contains("\"width\":320") && monitors_json.contains("\"height\":240"),
        "hypr j/monitors geometry: {monitors_json}"
    );

    let lua_fx = setup_lua_fixture(&sess);
    let lua_log = sess.runtime_dir.join("perf-lua.log");
    let t_lua = Instant::now();
    let mut lua = LuaAdapterProc::spawn(&sess, &lua_fx, &lua_log, 3000, "trusted");
    wait_lua_configured(
        &sess,
        &mut lua,
        (1, 232, 86, 95, 51),
        "pinned Omarchy Lua config for performance baseline",
    );
    wait_log_contains(&lua_log, "event ready", STEP_BOUND, "Lua adapter ready");
    let lua_startup_ns = t_lua.elapsed().as_nanos() as u64;
    let install_line =
        "event install_ok reload=0 gen=1 records=232 native=86 aliases=95 skipped=20 duplicate_shadows=0 globals=51";
    wait_log_contains(&lua_log, install_line, STEP_BOUND, "pinned install summary");
    assert_eq!(
        lua.log_text()
            .lines()
            .filter(|line| line.contains(install_line))
            .count(),
        1,
        "pinned install summary must appear once"
    );
    wait_startup_stubs(&lua_fx);
    let stub_count_initial = stub_command_count(&lua_fx.stub_log);
    assert!(
        stub_count_initial >= 14,
        "expected pinned autostart stub commands"
    );
    let deployment_ready_ns = deployment_started.elapsed().as_nanos() as u64;

    let mut broker = InputBroker::connect(&sess);
    broker.hello("perf-baseline-broker");
    broker.modifiers(0, 0, 0, 0);
    wait_source_connected(&sess);

    // Compile real client fixtures once (bounded by APP_T).
    let fixture_dir = sess.runtime_dir.join("perf-fixtures");
    let gtk_bin = compile_fixture(
        &fixture_dir,
        "gtk_app.c",
        GTK_APP_SRC,
        "pikes-gtk-fixture",
        "gcc",
        Some("gtk+-3.0"),
        &[],
    );
    let terminal_bin = compile_fixture(
        &fixture_dir,
        "terminal_keys.c",
        TERMINAL_KEYS_SRC,
        "terminal_keys",
        "gcc",
        None,
        &[],
    );

    // --- 2. Real GTK3 client: map/first-frame/geometry oracles ------------
    let t_gtk = Instant::now();
    let mut gtk = spawn_gtk_app(&sess, &gtk_bin, "gtk");
    wait_log_line(&mut gtk, "ready", APP_T);
    let gtk_entry_json = wait_window(&sess, GTK_APP_ID, APP_T);
    let gtk_key = str_field(&gtk_entry_json, "key").to_string();
    let gtk_window_id = u64_field(&gtk_entry_json, "window_id");
    let gtk_map_ns = t_gtk.elapsed().as_nanos() as u64;
    let empty = expected_empty_output();
    let (gtk_frame_header, gtk_frame_pixels) = wait_output_predicate(
        &sess,
        T,
        |header, pixels| {
            header.epoch >= 1
                && header.width == OUTPUT_WIDTH
                && header.height == OUTPUT_HEIGHT
                && pixels != empty
        },
        "real GTK3 first frame",
    );
    let gtk_first_frame_ns = t_gtk.elapsed().as_nanos() as u64;
    let worker_pid = sess.worker_pid();
    assert!(worker_pid > 0, "worker pid");
    assert_eq!(
        gtk_frame_header.pid, worker_pid,
        "output header pid must be the presentation worker"
    );
    assert_eq!(gtk_frame_header.width, OUTPUT_WIDTH);
    assert_eq!(gtk_frame_header.height, OUTPUT_HEIGHT);
    assert_eq!(
        gtk_frame_pixels.len(),
        (OUTPUT_WIDTH * OUTPUT_HEIGHT * 4) as usize
    );
    verify_layout_oracle(&sess, &[(GTK_APP_ID, gtk_key.as_str())], "GTK geometry");
    {
        let status = wait_quiet_output(&sess, "GTK layout");
        let layout = parse_wm_layout(&status).expect("parse wm_layout");
        let entry = layout_entry(&layout, &gtk_key);
        verify_hypr_client(
            &hypr,
            gtk.pid,
            GTK_APP_ID,
            gtk_window_id,
            &entry,
            "GTK client",
        );
    }

    // --- 3. Real foot client: map/first-frame/geometry oracles ------------
    let seq_before_foot = output_frame(&sess)
        .map(|(header, _)| header.seq)
        .unwrap_or(0);
    let t_foot = Instant::now();
    let mut foot = spawn_foot_terminal(&sess, &terminal_bin, "foot");
    wait_terminal_ready(&mut foot, APP_T);
    let foot_entry_json = wait_window(&sess, "foot", APP_T);
    let foot_key = str_field(&foot_entry_json, "key").to_string();
    let foot_window_id = u64_field(&foot_entry_json, "window_id");
    let foot_map_ns = t_foot.elapsed().as_nanos() as u64;
    wait_output_predicate(
        &sess,
        T,
        |header, _| {
            header.epoch >= 1
                && header.width == OUTPUT_WIDTH
                && header.height == OUTPUT_HEIGHT
                && header.seq > seq_before_foot
        },
        "real foot first frame",
    );
    let foot_first_frame_ns = t_foot.elapsed().as_nanos() as u64;
    let gtk_foot_layout = verify_layout_oracle(
        &sess,
        &[(GTK_APP_ID, gtk_key.as_str()), ("foot", foot_key.as_str())],
        "GTK+foot geometry",
    );
    {
        let status = wait_quiet_output(&sess, "foot layout");
        let layout = parse_wm_layout(&status).expect("parse wm_layout");
        let entry = layout_entry(&layout, &foot_key);
        verify_hypr_client(
            &hypr,
            foot.pid,
            "foot",
            foot_window_id,
            &entry,
            "foot client",
        );
    }

    // --- 4. Deterministic client: frame + partial-damage pixel-traffic ----
    let mut fixture =
        WmFixtureClient::connect(&sess.socket_path, true).expect("perf fixture client");
    fixture.set_title("pikes-perf-baseline");
    fixture.set_app_id(FIXTURE_APP_ID);
    let fixture_color_a = [0x20, 0x40, 0x60, 0xFF];
    let fixture_color_b = [0x90, 0x30, 0x50, 0xFF];
    let seq_before_fixture = output_frame(&sess)
        .map(|(header, _)| header.seq)
        .unwrap_or(0);
    fixture
        .commit_solid(fixture_color_a, FIXTURE_W, FIXTURE_H, T)
        .expect("initial deterministic fixture commit");
    let fixture_entry_json = wait_window(&sess, FIXTURE_APP_ID, APP_T);
    let fixture_key = str_field(&fixture_entry_json, "key").to_string();
    let fixture_window_id = u64_field(&fixture_entry_json, "window_id");
    let gtk_fixture_foot_layout = verify_layout_oracle(
        &sess,
        &[
            (GTK_APP_ID, gtk_key.as_str()),
            ("foot", foot_key.as_str()),
            (FIXTURE_APP_ID, fixture_key.as_str()),
        ],
        "GTK+foot+fixture geometry",
    );
    let status = wait_quiet_output(&sess, "fixture layout");
    let layout = parse_wm_layout(&status).expect("parse wm_layout");
    let fixture_layout = layout_entry(&layout, &fixture_key);
    let fixture_rect = (
        fixture_layout.x,
        fixture_layout.y,
        FIXTURE_W.min(fixture_layout.tile_w),
        FIXTURE_H.min(fixture_layout.tile_h),
    );
    assert!(
        fixture_rect.2 > 0 && fixture_rect.3 > 0,
        "fixture content rect invalid: {fixture_layout:?}"
    );
    let fixture_initial_header = wait_rect_color(
        &sess,
        seq_before_fixture,
        fixture_rect,
        fixture_color_a,
        worker_pid,
        "fixture initial solid frame oracle",
    );
    verify_hypr_client(
        &hypr,
        test_pid,
        FIXTURE_APP_ID,
        fixture_window_id,
        &fixture_layout,
        "fixture client",
    );

    let partial_abs = (
        fixture_rect.0 + PARTIAL_X as i32,
        fixture_rect.1 + PARTIAL_Y as i32,
        PARTIAL_W,
        PARTIAL_H,
    );
    assert!(
        partial_abs.0 >= fixture_rect.0
            && partial_abs.1 >= fixture_rect.1
            && partial_abs.0 + PARTIAL_W as i32 <= fixture_rect.0 + fixture_rect.2 as i32
            && partial_abs.1 + PARTIAL_H as i32 <= fixture_rect.1 + fixture_rect.3 as i32,
        "partial damage rect outside fixture content: {partial_abs:?} in {fixture_rect:?}"
    );
    // Warm up the same 20x15 region until the last composed/published frame is
    // a quiet same-region damage update. This absorbs any one-off fixture-map
    // layout/border activation frame so the measured update is steady-state
    // (the inactive slot's pending catch-up history is then exactly 20x15).
    let warmup_colors = [
        [0x33, 0x66, 0x99, 0xFF],
        [0x44, 0x77, 0xAA, 0xFF],
        [0x55, 0x88, 0xBB, 0xFF],
        [0x66, 0x99, 0xCC, 0xFF],
    ];
    let mut before_traffic = BTreeMap::new();
    for warmup_color in warmup_colors {
        let seq_before_warmup = output_frame(&sess)
            .map(|(header, _)| header.seq)
            .unwrap_or(0);
        fixture
            .commit_solid_region(
                warmup_color,
                FIXTURE_W,
                FIXTURE_H,
                (PARTIAL_X, PARTIAL_Y, PARTIAL_W, PARTIAL_H),
                T,
            )
            .expect("partial-damage warmup fixture update");
        let _ = wait_output_predicate(
            &sess,
            T,
            |header, pixels| {
                header.width == OUTPUT_WIDTH
                    && header.height == OUTPUT_HEIGHT
                    && header.pid == worker_pid
                    && header.seq > seq_before_warmup
                    && rect_matches_with_patch(
                        pixels,
                        fixture_rect,
                        partial_abs,
                        fixture_color_a,
                        warmup_color,
                    )
            },
            "fixture partial-damage warmup oracle",
        );
        let settled = wait_measurement_settle(&sess, 250, "pre-traffic settle");
        let quiet_same_region =
            status_u64(&settled, "worker_last_composed_pixels") == PARTIAL_PIXELS;
        before_traffic = settled;
        if quiet_same_region {
            break;
        }
    }
    assert_eq!(
        status_u64(&before_traffic, "worker_last_composed_pixels"),
        PARTIAL_PIXELS,
        "warmup must settle on a quiet same-region partial update"
    );
    let before_composed = status_u64(&before_traffic, "worker_composed_pixels");
    let before_damage = status_u64(&before_traffic, "worker_damage_recomposes");
    let before_full = status_u64(&before_traffic, "worker_full_recomposes");
    let before_skipped = status_u64(&before_traffic, "worker_skipped_composes");
    let before_reused = status_u64(&before_traffic, "worker_reused_layers");
    let before_snapshot = status_u64(&before_traffic, "snapshot_bytes_copied");
    let before_incremental = status_u64(&before_traffic, "snapshot_incremental_updates");
    let before_full_copies = status_u64(&before_traffic, "snapshot_full_copies");
    assert!(
        before_full_copies >= 1,
        "initial fixture commit must retain a full snapshot before steady partial updates"
    );
    let before_output_pixel_bytes = status_u64(&before_traffic, "worker_output_pixel_bytes");
    let before_output_write_bytes = status_u64(&before_traffic, "worker_output_write_bytes");
    let before_output_partial = status_u64(&before_traffic, "worker_output_partial_writes");
    let before_output_full = status_u64(&before_traffic, "worker_output_full_writes");
    assert!(
        before_output_full >= 2,
        "first two publications (and any full-compose transitions) must write full slots: {}",
        before_output_full
    );
    assert_eq!(
        status_u64(&before_traffic, "worker_last_output_slots_valid"),
        2,
        "both alternating output slots must be initialized before the steady update"
    );
    let seq_before_update = output_frame(&sess)
        .map(|(header, _)| header.seq)
        .unwrap_or(0);
    fixture
        .commit_solid_region(
            fixture_color_b,
            FIXTURE_W,
            FIXTURE_H,
            (PARTIAL_X, PARTIAL_Y, PARTIAL_W, PARTIAL_H),
            T,
        )
        .expect("partial-damage deterministic fixture update");
    let (traffic_header, traffic_pixels) = wait_output_predicate(
        &sess,
        T,
        |header, pixels| {
            header.width == OUTPUT_WIDTH
                && header.height == OUTPUT_HEIGHT
                && header.pid == worker_pid
                && header.seq > seq_before_update
                && rect_matches_with_patch(
                    pixels,
                    fixture_rect,
                    partial_abs,
                    fixture_color_a,
                    fixture_color_b,
                )
        },
        "fixture partial-damage frame oracle",
    );
    assert!(
        traffic_pixels.len() == (OUTPUT_WIDTH * OUTPUT_HEIGHT * 4) as usize,
        "partial-damage oracle frame size"
    );
    let after_traffic = wait_measurement_settle(&sess, 100, "post-traffic settle");
    let damage_pixels =
        status_u64(&after_traffic, "worker_composed_pixels").saturating_sub(before_composed);
    let damage_recomposes =
        status_u64(&after_traffic, "worker_damage_recomposes").saturating_sub(before_damage);
    let full_recomposes =
        status_u64(&after_traffic, "worker_full_recomposes").saturating_sub(before_full);
    let skipped_composes =
        status_u64(&after_traffic, "worker_skipped_composes").saturating_sub(before_skipped);
    let reused_layers =
        status_u64(&after_traffic, "worker_reused_layers").saturating_sub(before_reused);
    let snapshot_bytes_copied =
        status_u64(&after_traffic, "snapshot_bytes_copied").saturating_sub(before_snapshot);
    let snapshot_incremental_updates = status_u64(&after_traffic, "snapshot_incremental_updates")
        .saturating_sub(before_incremental);
    let snapshot_full_copies =
        status_u64(&after_traffic, "snapshot_full_copies").saturating_sub(before_full_copies);
    let output_pixel_bytes = status_u64(&after_traffic, "worker_output_pixel_bytes")
        .saturating_sub(before_output_pixel_bytes);
    let output_write_bytes = status_u64(&after_traffic, "worker_output_write_bytes")
        .saturating_sub(before_output_write_bytes);
    let output_partial_writes = status_u64(&after_traffic, "worker_output_partial_writes")
        .saturating_sub(before_output_partial);
    let output_full_writes =
        status_u64(&after_traffic, "worker_output_full_writes").saturating_sub(before_output_full);
    let output_slots_valid = status_u64(&after_traffic, "worker_last_output_slots_valid");
    assert_eq!(
        output_partial_writes, 1,
        "steady partial update must publish one partial output write (before={before_traffic:?} after={after_traffic:?})"
    );
    assert_eq!(
        output_full_writes, 0,
        "steady partial update must not publish a full output frame"
    );
    assert_eq!(
        output_pixel_bytes,
        PARTIAL_PIXELS * 4,
        "steady partial output pixel bytes must equal the damaged region"
    );
    assert_eq!(
        output_write_bytes,
        output_pixel_bytes + perf::OUTPUT_HEADER_BYTES,
        "output write bytes must be the damaged pixel bytes plus the header"
    );
    assert_eq!(output_slots_valid, 2);
    assert_eq!(
        damage_recomposes, 1,
        "partial update must take one damage recompose path (before={before_traffic:?} after={after_traffic:?})"
    );
    assert_eq!(full_recomposes, 0, "partial update must not full recompose");
    assert_eq!(skipped_composes, 0, "partial update must not be skipped");
    assert!(reused_layers >= 1, "unchanged layers must be reused");
    assert_eq!(
        damage_pixels, PARTIAL_PIXELS,
        "composed damage must match client-damaged pixels (no composition amplification): {damage_pixels} px"
    );
    assert!(
        damage_pixels > 0 && damage_pixels < FULL_FRAME_PIXELS,
        "partial damage must cover less than the full frame: {damage_pixels} px"
    );
    assert_eq!(
        snapshot_bytes_copied,
        PARTIAL_PIXELS * 4,
        "steady 20x15 partial update must copy only damaged snapshot rows (300 px / 1,200 B), not the full 4,800 B snapshot: before={before_traffic:?} after={after_traffic:?}"
    );
    assert_eq!(
        snapshot_incremental_updates, 1,
        "steady partial update must take exactly one incremental retained-snapshot update"
    );
    assert_eq!(
        snapshot_full_copies, 0,
        "steady partial update must not allocate a full snapshot"
    );
    assert_eq!(
        traffic_header.pid, worker_pid,
        "pixel-traffic frame must be published by the worker"
    );
    let output_file_len = fs::metadata(&sess.output_path)
        .expect("output file metadata")
        .len();
    assert_eq!(
        output_file_len, OUTPUT_FILE_BYTES,
        "headless output file must hold two full 320x240 slots plus header"
    );
    let pixel_traffic = perf::pixel_traffic_baseline(
        PARTIAL_PIXELS,
        damage_pixels,
        snapshot_bytes_copied,
        OUTPUT_WIDTH,
        OUTPUT_HEIGHT,
    )
    .expect("pixel traffic baseline");
    let pixel_ratio = perf::pixel_traffic_ratio(&pixel_traffic);
    let composition_amplification = perf::composition_amplification(&pixel_traffic);
    let publication_ratio = pixel_traffic.full_frame_write_bytes as f64 / output_write_bytes as f64;

    // --- 5. Process tree verification + memory + idle baseline ------------
    let pty_pid = find_foot_pty(foot.pid, &terminal_bin, T);
    let authority_pid = sess.pid;
    let worker_pid_now = sess.worker_pid();
    assert_eq!(worker_pid_now, worker_pid, "worker pid changed");
    let worker_epoch = sess.epoch();
    let lua_pid = lua.pid;
    let hypr_pid = hypr.pid;
    let gtk_pid = gtk.pid;
    let foot_pid = foot.pid;
    let gtk_bin_str = gtk_bin.to_string_lossy().to_string();
    let gtk_log_str = gtk.log_path.to_string_lossy().to_string();
    let term_bin_str = terminal_bin.to_string_lossy().to_string();
    let foot_proof_str = foot.proof.to_string_lossy().to_string();
    let lua_config_str = lua_fx.config.to_string_lossy().to_string();
    let lua_home_str = lua_fx
        .bin_dir
        .parent()
        .expect("lua home")
        .to_string_lossy()
        .to_string();
    let authority_args = perf::decode_cmdline(&proc_cmdline(authority_pid));
    let worker_args = perf::decode_cmdline(&proc_cmdline(worker_pid));
    let worker_epoch_arg = worker_epoch.to_string();
    assert_eq!(
        arg_value(&worker_args, "--epoch"),
        Some(worker_epoch_arg.as_str()),
        "worker epoch argument must match authority status"
    );
    let output_size_arg = format!("{OUTPUT_WIDTH}x{OUTPUT_HEIGHT}");
    assert!(
        authority_args.iter().any(|arg| arg == "session"),
        "authority argv must be `pikes session`"
    );
    verify_role_pid(
        "authority",
        authority_pid,
        Some(test_pid),
        &["session", runtime_str.as_str()],
    );
    verify_role_pid(
        "worker",
        worker_pid,
        Some(authority_pid),
        &["worker", output_size_arg.as_str()],
    );
    verify_role_pid(
        "lua_adapter",
        lua_pid,
        Some(test_pid),
        &[
            "pikes-compat-lua",
            runtime_str.as_str(),
            lua_config_str.as_str(),
            lua_home_str.as_str(),
        ],
    );
    verify_role_pid(
        "hypr_adapter",
        hypr_pid,
        Some(test_pid),
        &["pikes-compat-hypr", runtime_str.as_str(), HYPR_SIGNATURE],
    );
    verify_role_pid(
        "client_gtk",
        gtk_pid,
        Some(test_pid),
        &[gtk_bin_str.as_str(), gtk_log_str.as_str()],
    );
    verify_role_pid(
        "client_foot",
        foot_pid,
        Some(test_pid),
        &["foot", runtime_str.as_str(), term_bin_str.as_str()],
    );
    verify_role_pid(
        "client_foot_pty",
        pty_pid,
        Some(foot_pid),
        &[term_bin_str.as_str(), foot_proof_str.as_str()],
    );

    let roots = perf::DeploymentRoots {
        authority: authority_pid,
        lua_adapter: lua_pid,
        hypr_adapter: hypr_pid,
        client_gtk: gtk_pid,
        client_foot: foot_pid,
    };
    let initial_discovery = discover_deployment(&roots);
    assert_eq!(
        role_pids_in(&initial_discovery, perf::ROLE_AUTHORITY),
        vec![authority_pid]
    );
    assert_eq!(
        role_pids_in(&initial_discovery, perf::ROLE_WORKER),
        vec![worker_pid]
    );
    assert_eq!(
        role_pids_in(&initial_discovery, perf::ROLE_LUA_ADAPTER),
        vec![lua_pid]
    );
    assert_eq!(
        role_pids_in(&initial_discovery, perf::ROLE_HYPR_ADAPTER),
        vec![hypr_pid]
    );
    assert_eq!(
        role_pids_in(&initial_discovery, perf::ROLE_CLIENT_GTK),
        vec![gtk_pid]
    );
    assert_eq!(
        role_pids_in(&initial_discovery, perf::ROLE_CLIENT_FOOT),
        vec![foot_pid]
    );
    assert_eq!(
        role_pids_in(&initial_discovery, perf::ROLE_CLIENT_FOOT_PTY),
        vec![pty_pid],
        "foot PTY child must be the discovered child of foot"
    );
    let lua_interpreter_pids = role_pids_in(&initial_discovery, perf::ROLE_LUA_INTERPRETER);
    assert_eq!(
        lua_interpreter_pids.len(),
        1,
        "persistent Lua interpreter child of pikes-compat-lua must be discovered: {initial_discovery:?}; records={:?}",
        read_proc_records()
    );
    let lua_interpreter_pid = lua_interpreter_pids[0];
    verify_role_pid(
        "lua_interpreter",
        lua_interpreter_pid,
        Some(lua_pid),
        &["hl_shim.lua", "--serve"],
    );
    let mut deployment_pids: BTreeSet<u32> = initial_discovery.iter().map(|p| p.pid).collect();

    // Let the deployment settle without touching the authority, then sample
    // memory and idle CPU/context switches only through /proc.
    wait_measurement_settle(&sess, 200, "pre-idle settle");
    std::thread::sleep(Duration::from_millis(200));
    let memory_result = sample_dynamic_memory(&roots);
    deployment_pids.extend(memory_result.union_pids.iter().copied());
    let last_discovery = &memory_result.last_classified;
    for (role, pid) in [
        (perf::ROLE_AUTHORITY, authority_pid),
        (perf::ROLE_WORKER, worker_pid),
        (perf::ROLE_LUA_ADAPTER, lua_pid),
        (perf::ROLE_LUA_INTERPRETER, lua_interpreter_pid),
        (perf::ROLE_HYPR_ADAPTER, hypr_pid),
        (perf::ROLE_CLIENT_GTK, gtk_pid),
        (perf::ROLE_CLIENT_FOOT, foot_pid),
        (perf::ROLE_CLIENT_FOOT_PTY, pty_pid),
    ] {
        assert!(
            last_discovery
                .iter()
                .any(|process| process.role == role && process.pid == pid),
            "persistent role {role} pid {pid} missing after memory window: {last_discovery:?}"
        );
        assert_eq!(
            memory_result.missing_reads.get(role).copied().unwrap_or(0),
            0,
            "memory sampling missed persistent role {role} pid {pid}"
        );
    }
    let lua_interpreter_present_samples = memory_result
        .presence_samples
        .get(perf::ROLE_LUA_INTERPRETER)
        .copied()
        .unwrap_or(0);
    assert!(
        lua_interpreter_present_samples >= 1,
        "Lua interpreter process was not discoverable in any memory sample"
    );
    let role_totals: BTreeMap<&'static str, SmapsRollup> = memory_result
        .roles
        .iter()
        .map(|(&role, entry)| (role, entry.max))
        .collect();
    let role_pids_map: BTreeMap<&'static str, Vec<u32>> = memory_result
        .roles
        .iter()
        .map(|(&role, entry)| (role, entry.pids.iter().copied().collect()))
        .collect();
    let boundary_totals = perf::boundary_totals(&role_totals);
    let conservative_total = boundary_totals.compositor_and_application_workload;
    let single_pass = memory_result.single_pass_best;
    let last_authority_processes = last_discovery
        .iter()
        .filter(|process| process.boundary == perf::DeploymentBoundary::Authority)
        .count();
    let last_compositor_processes = last_discovery
        .iter()
        .filter(|process| {
            process.boundary != perf::DeploymentBoundary::CompositorAndApplicationWorkload
        })
        .count();
    let last_workload_processes = last_discovery.len();
    let pid_set = last_discovery
        .iter()
        .map(|process| format!("{}:{}", process.role, process.pid))
        .collect::<Vec<_>>()
        .join(",");
    let role_verification_label = |role: &str| -> &'static str {
        match role {
            perf::ROLE_AUTHORITY => "session-cmdline+runtime",
            perf::ROLE_WORKER => "status-worker-pid+parent+epoch",
            perf::ROLE_LUA_ADAPTER => "runtime+config-cmdline",
            perf::ROLE_LUA_INTERPRETER => "parent-lua_adapter+hl-shim-cmdline",
            perf::ROLE_HYPR_ADAPTER => "runtime+signature-cmdline",
            perf::ROLE_CLIENT_GTK => "fixture-binary+log-cmdline",
            perf::ROLE_CLIENT_FOOT => "foot-runtime-cmdline",
            perf::ROLE_CLIENT_FOOT_PTY => "foot-parent+fixture-cmdline",
            _ => "dynamic-descendant-role-attribution",
        }
    };
    let roles_seen: BTreeSet<&'static str> =
        last_discovery.iter().map(|process| process.role).collect();
    let role_verification = roles_seen
        .iter()
        .map(|role| format!("{role}:{}", role_verification_label(role)))
        .collect::<Vec<_>>()
        .join(",");

    let idle_before = discover_idle_snapshot(&roots);
    let idle_started = Instant::now();
    std::thread::sleep(Duration::from_millis(IDLE_WINDOW_MS));
    let idle_wall_ms = idle_started.elapsed().as_millis() as u64;
    let idle_after = discover_idle_snapshot(&roots);
    for sample in idle_before.iter().chain(idle_after.iter()) {
        deployment_pids.insert(sample.pid);
    }
    for (role, pid) in [
        (perf::ROLE_AUTHORITY, authority_pid),
        (perf::ROLE_WORKER, worker_pid),
        (perf::ROLE_LUA_ADAPTER, lua_pid),
        (perf::ROLE_LUA_INTERPRETER, lua_interpreter_pid),
        (perf::ROLE_HYPR_ADAPTER, hypr_pid),
        (perf::ROLE_CLIENT_GTK, gtk_pid),
        (perf::ROLE_CLIENT_FOOT, foot_pid),
        (perf::ROLE_CLIENT_FOOT_PTY, pty_pid),
    ] {
        assert!(
            idle_before
                .iter()
                .any(|sample| sample.role == role && sample.pid == pid),
            "persistent role {role} pid {pid} missing before idle window"
        );
        assert!(
            idle_after
                .iter()
                .any(|sample| sample.role == role && sample.pid == pid),
            "persistent role {role} pid {pid} missing after idle window"
        );
    }
    let (idle_roles, idle_appeared, idle_exited) = compute_idle_deltas(&idle_before, &idle_after);
    let idle_role = |role: &str| -> RoleIdleDelta {
        idle_roles
            .get(role)
            .cloned()
            .unwrap_or_else(|| panic!("missing idle role {role}"))
    };
    let authority_idle = idle_role(perf::ROLE_AUTHORITY);
    let worker_idle = idle_role(perf::ROLE_WORKER);
    let lua_idle = idle_role(perf::ROLE_LUA_ADAPTER);
    let lua_interpreter_idle = idle_role(perf::ROLE_LUA_INTERPRETER);
    let hypr_idle = idle_role(perf::ROLE_HYPR_ADAPTER);
    let sum_idle = |predicate: &dyn Fn(&str) -> bool| -> (u64, u64) {
        idle_roles.iter().filter(|(role, _)| predicate(role)).fold(
            (0u64, 0u64),
            |(cpu, ctxt), (_, delta)| {
                (
                    cpu.saturating_add(delta.cpu_ns),
                    ctxt.saturating_add(delta.ctxt_switches),
                )
            },
        )
    };
    let (authority_idle_cpu_ns, authority_idle_ctxt) =
        sum_idle(&|role| perf::boundary_for_role(role) == perf::DeploymentBoundary::Authority);
    let (pikes_idle_cpu_ns, pikes_idle_ctxt) = sum_idle(&|role| {
        perf::boundary_for_role(role) != perf::DeploymentBoundary::CompositorAndApplicationWorkload
    });
    let (workload_idle_cpu_ns, workload_idle_ctxt) = sum_idle(&|_| true);
    assert!(
        authority_idle.cpu_ns <= AUTHORITY_IDLE_CPU_NS_BUDGET
            && authority_idle.ctxt_switches <= AUTHORITY_IDLE_CTXT_BUDGET,
        "authority idle regression: cpu={} ns ctxt={}",
        authority_idle.cpu_ns,
        authority_idle.ctxt_switches
    );
    assert!(
        worker_idle.cpu_ns <= WORKER_IDLE_CPU_NS_BUDGET
            && worker_idle.ctxt_switches <= WORKER_IDLE_CTXT_BUDGET,
        "worker idle regression: cpu={} ns ctxt={}",
        worker_idle.cpu_ns,
        worker_idle.ctxt_switches
    );
    assert!(
        lua_idle.cpu_ns <= LUA_IDLE_CPU_NS_BUDGET && lua_idle.ctxt_switches <= LUA_IDLE_CTXT_BUDGET,
        "Lua adapter idle regression: cpu={} ns ctxt={}",
        lua_idle.cpu_ns,
        lua_idle.ctxt_switches
    );
    assert!(
        hypr_idle.cpu_ns <= HYPR_IDLE_CPU_NS_BUDGET
            && hypr_idle.ctxt_switches <= HYPR_IDLE_CTXT_BUDGET,
        "Hypr adapter idle regression: cpu={} ns ctxt={}",
        hypr_idle.cpu_ns,
        hypr_idle.ctxt_switches
    );
    assert!(
        pikes_idle_cpu_ns <= ADAPTER_WORKER_TOTAL_IDLE_CPU_NS_BUDGET
            && pikes_idle_ctxt <= ADAPTER_WORKER_TOTAL_IDLE_CTXT_BUDGET,
        "complete compositor (authority+adapters+interpreter+worker) idle regression: cpu={pikes_idle_cpu_ns} ns ctxt={pikes_idle_ctxt}"
    );

    // --- 6. Frame composition/presentation timing (deterministic fixture) --
    let mut frame_samples_ns = Vec::with_capacity(FRAME_SAMPLES);
    for i in 0..FRAME_SAMPLES {
        let color = [
            ((i as u64 * 13 + 31) % 220) as u8 + 8,
            ((i as u64 * 7 + 19) % 220) as u8 + 8,
            ((i as u64 * 5 + 11) % 220) as u8 + 8,
            0xFF,
        ];
        let seq_before = output_frame(&sess)
            .map(|(header, _)| header.seq)
            .unwrap_or(0);
        let start = Instant::now();
        fixture
            .commit_solid(color, FIXTURE_W, FIXTURE_H, T)
            .expect("measured deterministic fixture commit");
        wait_rect_color(
            &sess,
            seq_before,
            fixture_rect,
            color,
            worker_pid,
            &format!("frame timing sample {i}"),
        );
        frame_samples_ns.push(start.elapsed().as_nanos() as u64);
    }
    wait_quiet_output(&sess, "post-frame timing quiet");

    // --- 7. Real GTK3 input oracle ----------------------------------------
    let gtk_focus_key = focus_app(&sess, GTK_APP_ID);
    wait_quiet_output(&sess, "GTK focused before click");
    let (gtk_x, gtk_y) = visible_window_origin(&sess, &gtk_focus_key);
    broker.pointer_click(gtk_x + 120, gtk_y + 36);
    sess.wait_status(
        |s| {
            s.get("pointer_focus")
                .is_some_and(|value| value == &gtk_focus_key)
        },
        T,
        "GTK pointer focus",
    );
    broker.tap(KEYCODE_A);
    wait_log_contains(&gtk.log_path, "entry=a", LOG_T, "real GTK entry=a oracle");
    gtk.assert_alive("GTK input oracle");
    let input_oracle_summary = format!("gtk_entry=a keycode={KEYCODE_A} focused=true");

    // --- 8. Input dispatch timing: broker, ctl synthetic, agent input -----
    let fixture_key = focus_app(&sess, FIXTURE_APP_ID);
    sess.wait_status(
        |s| {
            s.get("keyboard_focus")
                .is_some_and(|value| value == &fixture_key)
        },
        T,
        "fixture keyboard focus",
    );
    fixture
        .wait_keyboard_enter_count(1, T)
        .expect("fixture keyboard enter");

    let mut broker_samples_ns = Vec::with_capacity(INPUT_SAMPLES);
    for _ in 0..INPUT_SAMPLES / 2 {
        for pressed in [true, false] {
            let before = fixture.key_count();
            let start = Instant::now();
            broker.key(KEYCODE_X, pressed);
            fixture
                .wait_key_count(before + 1, T)
                .unwrap_or_else(|e| panic!("broker key delivery: {e}"));
            broker_samples_ns.push(start.elapsed().as_nanos() as u64);
        }
    }

    let mut ctl_samples_ns = Vec::with_capacity(INPUT_SAMPLES);
    for _ in 0..INPUT_SAMPLES / 2 {
        for action in ["pressed", "released"] {
            let before = fixture.key_count();
            let start = Instant::now();
            let response = sess.ctl(&format!("synthetic-key {KEYCODE_X} {action}"));
            assert!(
                response.starts_with("ok"),
                "synthetic-key {action}: {response:?}"
            );
            fixture
                .wait_key_count(before + 1, T)
                .unwrap_or_else(|e| panic!("ctl synthetic key delivery: {e}"));
            ctl_samples_ns.push(start.elapsed().as_nanos() as u64);
        }
    }

    let (agent_session, agent_layout) = session_and_layout(&sess);
    let mut agent_samples_ns = Vec::with_capacity(AGENT_INPUT_SAMPLES);
    for i in 0..AGENT_INPUT_SAMPLES {
        let before = fixture.key_count();
        let command = ControlCommand::Input {
            window_id: fixture_window_id,
            expected_layout_generation: Some(agent_layout),
            expected_hierarchy_generation: None,
            expected_session_id: agent_session.clone(),
            action: InputAction::Key {
                keycode: KEYCODE_A,
                modifiers: 0,
            },
        };
        let start = Instant::now();
        let raw = sess.control(&command.render_request_json());
        let value = validate_response_envelope(raw.trim())
            .unwrap_or_else(|e| panic!("agent input response {raw:?}: {e}"));
        assert!(bool_field(&value, "ok"), "agent input failed: {value:?}");
        assert_eq!(str_field(&value, "input_action"), "key");
        assert!(u64_field(&value, "dispatched_events") > 0);
        fixture
            .wait_key_count(before + 2, T)
            .unwrap_or_else(|e| panic!("agent input delivery sample {i}: {e}"));
        agent_samples_ns.push(start.elapsed().as_nanos() as u64);
    }
    assert_eq!(sess.status()["modifiers_active"], "0");
    assert_eq!(sess.status()["keys_down"], "0");

    // --- 9. Capture latency (real GTK window, real worker materializer) ----
    let mut capture_samples_ns = Vec::with_capacity(CAPTURE_SAMPLES);
    let mut capture_layers = 0u64;
    let mut capture_width = 0u64;
    let mut capture_height = 0u64;
    for i in 0..CAPTURE_SAMPLES {
        let request = capture_request_json(gtk_window_id, None, None);
        let start = Instant::now();
        let reply = capture_raw(&sess.runtime_dir, &request);
        capture_samples_ns.push(start.elapsed().as_nanos() as u64);
        assert!(
            bool_field(&reply.value, "ok"),
            "capture failed: {:?}",
            reply.raw
        );
        assert_eq!(str_field(&reply.value, "freshness"), "fresh_worker");
        assert_eq!(
            str_field(&reply.value, "materializer"),
            "presentation_worker"
        );
        assert_eq!(str_field(&reply.value, "format"), "ppm_p6");
        assert_eq!(str_field(&reply.value, "hash_algorithm"), "fnv1a64");
        assert_eq!(str_field(&reply.value, "fd_mode"), "scm_rights");
        assert_eq!(u64_field(&reply.value, "worker_epoch"), sess.epoch());
        let image = reply.image.as_ref().expect("capture image descriptor");
        let (width, height, rgb) = parse_ppm_p6(image).expect("parse capture PPM P6");
        assert!(width > 0 && height > 0, "capture dimensions sample {i}");
        assert_eq!(rgb.len(), (width * height * 3) as usize);
        assert_eq!(u64_field(&reply.value, "width"), u64::from(width));
        assert_eq!(u64_field(&reply.value, "height"), u64::from(height));
        assert_eq!(u64_field(&reply.value, "image_bytes"), image.len() as u64);
        assert_eq!(
            str_field(&reply.value, "image_hash"),
            format!("{:016x}", fnv1a64(image))
        );
        assert!(
            !reply.raw.contains("P6\n"),
            "capture pixels must not be embedded in JSON"
        );
        capture_layers = u64_field(&reply.value, "layers");
        capture_width = u64::from(width);
        capture_height = u64::from(height);
    }
    assert!(capture_layers >= 1, "capture layers");

    // --- 10. Real bounded configuration reload latency ---------------------
    let stub_count_before_reload = stub_command_count(&lua_fx.stub_log);
    let mut reload_samples_ns = Vec::with_capacity(RELOAD_SAMPLES);
    let mut reload_generations: Vec<u64> = Vec::with_capacity(RELOAD_SAMPLES);
    for i in 0..RELOAD_SAMPLES {
        let before = sess.status();
        let generation_before = status_u64(&before, "bindings_generation");
        let generation_expected = generation_before + 1;
        let start = Instant::now();
        lua.send_line("reload");
        sess.wait_status(
            |s| {
                s.get("bindings_generation") == Some(&generation_expected.to_string())
                    && s.get("bindings_installed").map(String::as_str) == Some("1")
                    && s.get("bindings_mode").map(String::as_str) == Some("configured")
                    && s.get("bindings_records").map(String::as_str) == Some("232")
                    && s.get("bindings_native").map(String::as_str) == Some("86")
                    && s.get("bindings_aliases").map(String::as_str) == Some("95")
                    && s.get("bindings_globals").map(String::as_str) == Some("51")
                    && s.get("bindings_rejected").map(String::as_str) == Some("0")
                    && s.get("adapter_config_error").map(String::as_str) == Some("-")
            },
            T,
            &format!("bounded reload sample {i}"),
        );
        reload_samples_ns.push(start.elapsed().as_nanos() as u64);
        reload_generations.push(generation_expected);
        assert!(lua.alive(), "Lua adapter exited during reload sample {i}");
        assert!(hypr.alive(), "Hypr adapter exited during reload sample {i}");
    }
    wait_log_contains(
        &lua_log,
        &format!(
            "event install_ok reload=1 gen={} records=232 native=86 aliases=95 skipped=20 duplicate_shadows=0 globals=51",
            reload_generations[RELOAD_SAMPLES - 1]
        ),
        STEP_BOUND,
        "pinned reload install summary",
    );
    assert_eq!(
        stub_command_count(&lua_fx.stub_log),
        stub_count_before_reload,
        "configuration reload must not replay startup stubs"
    );
    assert_eq!(
        hypr.request("j/status"),
        "{\"configProvider\":\"lua\",\"backend\":\"error\"}"
    );
    let clients_after_reload = hypr.request("j/clients");
    for pid in [gtk_pid, foot_pid] {
        assert!(
            clients_after_reload.contains(&format!("\"pid\":{pid}")),
            "hypr clients after reload missing pid {pid}: {clients_after_reload}"
        );
    }
    let reload_generation_final = *reload_generations.last().expect("reload generations");

    // --- 11. Cgroup peak/OOM deltas and final cleanup ----------------------
    let cgroup_after = read_cgroup_memory();
    assert_eq!(
        cgroup_after.oom_kill, cgroup_before.oom_kill,
        "oom_kill delta must be zero"
    );
    assert_eq!(
        cgroup_after.oom, cgroup_before.oom,
        "oom delta must be zero"
    );
    let cgroup_peak_delta = cgroup_after.peak.saturating_sub(cgroup_before.peak);
    let cgroup_oom_kill_delta = cgroup_after.oom_kill.saturating_sub(cgroup_before.oom_kill);

    gtk.assert_alive("GTK client before cleanup");
    foot.assert_alive("foot client before cleanup");
    drop(fixture);
    gtk.terminate();
    foot.terminate();
    lua.terminate();
    hypr.terminate();
    sess.quit();
    let mut cleanup_all_gone = true;
    for pid in &deployment_pids {
        if wait_proc_gone(*pid, STEP_BOUND).is_err() {
            cleanup_all_gone = false;
        }
    }
    assert!(cleanup_all_gone, "deployment processes must be reaped");
    let duration_ms = started.elapsed().as_millis() as u64;

    // --- 12. Timing distributions -----------------------------------------
    let startup_authority = perf::summarize_ns(&[authority_startup_ns]);
    let startup_lua = perf::summarize_ns(&[lua_startup_ns]);
    let startup_hypr = perf::summarize_ns(&[hypr_startup_ns]);
    let startup_deployment = perf::summarize_ns(&[deployment_ready_ns]);
    let window_map = perf::summarize_ns(&[gtk_map_ns, foot_map_ns]);
    let first_frame = perf::summarize_ns(&[gtk_first_frame_ns, foot_first_frame_ns]);
    let frame_present = perf::summarize_ns(&frame_samples_ns);
    let input_broker = perf::summarize_ns(&broker_samples_ns);
    let input_ctl = perf::summarize_ns(&ctl_samples_ns);
    let agent_input = perf::summarize_ns(&agent_samples_ns);
    let capture = perf::summarize_ns(&capture_samples_ns);
    let config_reload = perf::summarize_ns(&reload_samples_ns);

    // --- 13. Machine-readable summary + human summary ---------------------
    let mut kv: Vec<(String, String)> = Vec::new();
    let mut put = |key: &str, value: &str| {
        kv.push((key.to_string(), value.to_string()));
    };
    put("version", "1");
    put("run_id", &run_id);
    put("claim", "pikes_only");
    put("backend", "software-headless");
    put("output", &format!("{OUTPUT_WIDTH}x{OUTPUT_HEIGHT}"));
    put(
        "output_geometry",
        &format!("{OUTPUT_WIDTH}x{OUTPUT_HEIGHT}"),
    );
    put("profile", profile);
    put("presenter", "worker");
    put("worker_presenter", "software");
    put("snapshot_transport", "copy");
    put("hyprland_reference", "BLOCKED");
    put(
        "hyprland_reference_reason",
        "no authorized pinned reference image",
    );
    put("paired_comparison", "BLOCKED");
    put(
        "paired_comparison_reason",
        "no authorized pinned reference image",
    );
    put("physical_display_claim", "NO");
    put("input_to_photon_claim", "NO");
    put("backend_scope", "bounded-lab software-headless only");
    put(
        "versions",
        &format!("gtk3:{gtk_version} foot:{foot_version} lua:{lua_version}"),
    );
    put("omarchy_fixture", OMARCHY_PATH);
    put("omarchy_config", PINNED_CONFIG);
    put(
        "working_directory_claim",
        "software-headless 320x240; no physical GPU/DRM/seat/login",
    );

    put("oracle_config", "PASS");
    put(
        "oracle_config_detail",
        &format!(
            "adapter=pikes-compat-lua+lua-5.5.1 records=232 native=86 aliases=95 globals=51 skipped=20 startup_stubs={stub_count_initial} startup_stubs_once=true"
        ),
    );
    put("oracle_adapters", "PASS");
    put(
        "oracle_adapters_detail",
        "hypr_status=lua hypr_monitors=320x240 hypr_clients=gtk+foot",
    );
    put("oracle_geometry", "PASS");
    put(
        "oracle_geometry_detail",
        &format!(
            "gtk_foot={gtk_foot_layout} three_window={gtk_fixture_foot_layout} disjoint=true bounds=true"
        ),
    );
    put("oracle_frame", "PASS");
    put(
        "oracle_frame_detail",
        &format!(
            "worker_pid={worker_pid} epoch={} header=320x240 gtk_frame_seq={} fixture_initial_seq={} fixture_update_seq={} rect_color_exact=true",
            gtk_frame_header.epoch,
            gtk_frame_header.seq,
            fixture_initial_header.seq,
            traffic_header.seq
        ),
    );
    put("oracle_input", "PASS");
    put("oracle_input_detail", &input_oracle_summary);
    put("oracle_reload", "PASS");
    put(
        "oracle_reload_detail",
        &format!(
            "samples={RELOAD_SAMPLES} final_generation={reload_generation_final} records=232 native=86 aliases=95 globals=51 startup_replay=false"
        ),
    );
    put("oracle_capture", "PASS");
    put(
        "oracle_capture_detail",
        &format!(
            "samples={CAPTURE_SAMPLES} format=ppm_p6 freshness=fresh_worker materializer=presentation_worker width={capture_width} height={capture_height} layers={capture_layers}"
        ),
    );
    put("oracle_pixel_traffic", "PASS");
    put(
        "oracle_pixel_traffic_detail",
        &format!(
            "client_damage_pixels={} composed_damage_pixels={} composition_amplification={composition_amplification:.3} snapshot_bytes_copied={snapshot_bytes_copied} snapshot_incremental_updates={snapshot_incremental_updates} snapshot_full_copies={snapshot_full_copies} damage_recomposes={damage_recomposes} full_recomposes={full_recomposes} skipped_composes={skipped_composes} reused_layers={reused_layers} output_pixel_bytes={output_pixel_bytes} output_write_bytes={output_write_bytes} output_partial_writes={output_partial_writes} output_full_writes={output_full_writes}",
            PARTIAL_PIXELS, damage_pixels
        ),
    );

    put("pids", &pid_set);
    put("role_verification", &role_verification);
    put("process_count", &last_workload_processes.to_string());
    put("process_count_union", &deployment_pids.len().to_string());
    put(
        "mem_authority_processes",
        &last_authority_processes.to_string(),
    );
    put(
        "mem_complete_compositor_processes",
        &last_compositor_processes.to_string(),
    );
    put(
        "mem_compositor_application_workload_processes",
        &last_workload_processes.to_string(),
    );
    put(
        "boundary_compositor_application_workload_scope",
        perf::BOUNDARY_COMPOSITOR_APPLICATION_SCOPE,
    );
    put("lua_interpreter_pid", &lua_interpreter_pid.to_string());
    put(
        "lua_interpreter_discovery",
        if lua_interpreter_present_samples == MEMORY_SAMPLES {
            "persistent"
        } else {
            "partial"
        },
    );
    put(
        "lua_interpreter_present_samples",
        &lua_interpreter_present_samples.to_string(),
    );
    put("memory_samples_total", &MEMORY_SAMPLES.to_string());
    put(
        "excluded_processes",
        "host/unrelated processes never sampled; only dynamically discovered descendants of verified deployment roots",
    );

    for (role, rollup) in &role_totals {
        let pids = role_pids_map
            .get(role)
            .map(|pids| {
                pids.iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .unwrap_or_default();
        put(&format!("mem_{role}_pids"), &pids);
        put(&format!("mem_{role}_pss_kib"), &rollup.pss_kib.to_string());
        put(&format!("mem_{role}_rss_kib"), &rollup.rss_kib.to_string());
        put(&format!("mem_{role}_uss_kib"), &rollup.uss_kib.to_string());
        put(
            &format!("mem_{role}_shared_kib"),
            &rollup.shared_kib.to_string(),
        );
        put(
            &format!("mem_{role}_private_kib"),
            &rollup.private_kib.to_string(),
        );
    }
    for (boundary, totals) in [
        (
            perf::DeploymentBoundary::Authority,
            boundary_totals.authority,
        ),
        (
            perf::DeploymentBoundary::CompleteCompositor,
            boundary_totals.complete_compositor,
        ),
        (
            perf::DeploymentBoundary::CompositorAndApplicationWorkload,
            boundary_totals.compositor_and_application_workload,
        ),
    ] {
        let label = perf::boundary_key(boundary);
        put(&format!("mem_{label}_pss_kib"), &totals.pss_kib.to_string());
        put(&format!("mem_{label}_rss_kib"), &totals.rss_kib.to_string());
        put(&format!("mem_{label}_uss_kib"), &totals.uss_kib.to_string());
        put(
            &format!("mem_{label}_shared_kib"),
            &totals.shared_kib.to_string(),
        );
        put(
            &format!("mem_{label}_private_kib"),
            &totals.private_kib.to_string(),
        );
    }
    put(
        "mem_conservative_role_maxima_total_pss_kib",
        &conservative_total.pss_kib.to_string(),
    );
    put(
        "mem_conservative_role_maxima_total_rss_kib",
        &conservative_total.rss_kib.to_string(),
    );
    put(
        "mem_conservative_role_maxima_total_uss_kib",
        &conservative_total.uss_kib.to_string(),
    );
    put(
        "mem_conservative_role_maxima_total_shared_kib",
        &conservative_total.shared_kib.to_string(),
    );
    put(
        "mem_conservative_role_maxima_total_private_kib",
        &conservative_total.private_kib.to_string(),
    );
    put(
        "mem_conservative_role_maxima_total_scope",
        perf::CONSERVATIVE_AGGREGATION_LABEL,
    );
    if let Some((sample_index, single_totals)) = single_pass {
        put(
            "mem_single_pass_boundary_sample_index",
            &sample_index.to_string(),
        );
        put(
            "mem_single_pass_aggregation",
            perf::SINGLE_PASS_AGGREGATION_LABEL,
        );
        for (boundary, totals) in [
            (perf::DeploymentBoundary::Authority, single_totals.authority),
            (
                perf::DeploymentBoundary::CompleteCompositor,
                single_totals.complete_compositor,
            ),
            (
                perf::DeploymentBoundary::CompositorAndApplicationWorkload,
                single_totals.compositor_and_application_workload,
            ),
        ] {
            let label = perf::boundary_key(boundary);
            put(
                &format!("mem_single_pass_{label}_pss_kib"),
                &totals.pss_kib.to_string(),
            );
            put(
                &format!("mem_single_pass_{label}_rss_kib"),
                &totals.rss_kib.to_string(),
            );
            put(
                &format!("mem_single_pass_{label}_uss_kib"),
                &totals.uss_kib.to_string(),
            );
            put(
                &format!("mem_single_pass_{label}_shared_kib"),
                &totals.shared_kib.to_string(),
            );
            put(
                &format!("mem_single_pass_{label}_private_kib"),
                &totals.private_kib.to_string(),
            );
        }
    } else {
        put(
            "mem_single_pass_aggregation",
            "NOT_MEASURED_missing_rollup_in_every_sample",
        );
    }
    put("mem_samples", &MEMORY_SAMPLES.to_string());
    put(
        "mem_sample_interval_ms",
        &MEMORY_SAMPLE_INTERVAL_MS.to_string(),
    );
    put(
        "mem_aggregation",
        "per_role_max_over_samples_of_live_role_sum_then_boundary_sum_conservative_aggregate_not_simultaneous_peak",
    );

    put("idle_window_ms", &idle_wall_ms.to_string());
    for (role, delta) in &idle_roles {
        let pids = delta
            .pids
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        put(&format!("idle_{role}_pids"), &pids);
        put(&format!("idle_{role}_cpu_ns"), &delta.cpu_ns.to_string());
        put(&format!("idle_{role}_cpu_source"), delta.cpu_source_label());
        put(
            &format!("idle_{role}_voluntary_ctxt_switches"),
            &delta.voluntary.to_string(),
        );
        put(
            &format!("idle_{role}_nonvoluntary_ctxt_switches"),
            &delta.nonvoluntary.to_string(),
        );
        put(
            &format!("idle_{role}_ctxt_switches"),
            &delta.ctxt_switches.to_string(),
        );
    }
    put(
        "idle_authority_boundary_cpu_ns",
        &authority_idle_cpu_ns.to_string(),
    );
    put(
        "idle_authority_boundary_ctxt_switches",
        &authority_idle_ctxt.to_string(),
    );
    put(
        "idle_complete_compositor_boundary_cpu_ns",
        &pikes_idle_cpu_ns.to_string(),
    );
    put(
        "idle_complete_compositor_boundary_ctxt_switches",
        &pikes_idle_ctxt.to_string(),
    );
    put(
        "idle_compositor_application_workload_boundary_cpu_ns",
        &workload_idle_cpu_ns.to_string(),
    );
    put(
        "idle_compositor_application_workload_boundary_ctxt_switches",
        &workload_idle_ctxt.to_string(),
    );
    put(
        "idle_authority_adapter_worker_cpu_ns",
        &pikes_idle_cpu_ns.to_string(),
    );
    put(
        "idle_authority_adapter_worker_ctxt_switches",
        &pikes_idle_ctxt.to_string(),
    );
    let idle_appeared_text = if idle_appeared.is_empty() {
        "-".to_string()
    } else {
        idle_appeared.join(",")
    };
    let idle_exited_text = if idle_exited.is_empty() {
        "-".to_string()
    } else {
        idle_exited.join(",")
    };
    put("idle_appeared_roles", &idle_appeared_text);
    put("idle_exited_roles", &idle_exited_text);
    put("idle_no_new_polling", "PASS");

    for (prefix, stats) in [
        ("startup_authority", startup_authority),
        ("startup_lua_adapter", startup_lua),
        ("startup_hypr_adapter", startup_hypr),
        ("startup_deployment", startup_deployment),
        ("window_map", window_map),
        ("first_frame", first_frame),
        ("frame_present", frame_present),
        ("input_broker_dispatch", input_broker),
        ("input_ctl_dispatch", input_ctl),
        ("agent_input", agent_input),
        ("capture", capture),
        ("config_reload", config_reload),
    ] {
        for (key, value) in perf::timing_fields(prefix, stats) {
            put(&key, &value);
        }
    }
    put(
        "timing_window_map_detail",
        &format!(
            "gtk_us={} foot_us={} poll_interval_ms=5",
            gtk_map_ns / 1000,
            foot_map_ns / 1000
        ),
    );
    put(
        "timing_first_frame_detail",
        &format!(
            "gtk_us={} foot_us={} includes_spawn_and_authored_oracle",
            gtk_first_frame_ns / 1000,
            foot_first_frame_ns / 1000
        ),
    );
    put(
        "timing_method",
        "monotonic_instant_includes_harness_ipc_and_poll_granularity",
    );

    put(
        "pixel_traffic_client_damage_pixels",
        &pixel_traffic.client_damage_pixels.to_string(),
    );
    put(
        "pixel_traffic_client_damage_bytes",
        &pixel_traffic.client_damage_bytes.to_string(),
    );
    put(
        "pixel_traffic_damage_pixels",
        &pixel_traffic.damage_pixels.to_string(),
    );
    put(
        "pixel_traffic_damage_bytes",
        &pixel_traffic.damage_bytes.to_string(),
    );
    put(
        "pixel_traffic_composition_amplification",
        &format!("{composition_amplification:.3}"),
    );
    put(
        "pixel_traffic_snapshot_bytes_copied",
        &pixel_traffic.snapshot_bytes_copied.to_string(),
    );
    put(
        "pixel_traffic_snapshot_incremental_updates",
        &snapshot_incremental_updates.to_string(),
    );
    put(
        "pixel_traffic_snapshot_full_copies",
        &snapshot_full_copies.to_string(),
    );
    put(
        "pixel_traffic_snapshot_full_frame_bytes",
        &(FIXTURE_W as u64 * FIXTURE_H as u64 * 4).to_string(),
    );
    put(
        "pixel_traffic_snapshot_note",
        "D239 retained client snapshots are updated in place under the copy transport only when no reader/in-flight/queued/retired/capture/lock reference exists; initial commit is full, steady 20x15 partial copies 300 px / 1,200 B into the mutable master instead of 4,800 B",
    );
    put(
        "pixel_traffic_full_frame_pixels",
        &pixel_traffic.full_frame_pixels.to_string(),
    );
    put(
        "pixel_traffic_full_frame_pixel_bytes",
        &pixel_traffic.full_frame_pixel_bytes.to_string(),
    );
    put(
        "pixel_traffic_full_frame_write_bytes",
        &pixel_traffic.full_frame_write_bytes.to_string(),
    );
    put(
        "pixel_traffic_ratio_full_to_damage",
        &format!("{pixel_ratio:.3}"),
    );
    put(
        "pixel_traffic_output_pixel_bytes",
        &output_pixel_bytes.to_string(),
    );
    put(
        "pixel_traffic_output_write_bytes",
        &output_write_bytes.to_string(),
    );
    put(
        "pixel_traffic_output_partial_writes",
        &output_partial_writes.to_string(),
    );
    put(
        "pixel_traffic_output_full_writes",
        &output_full_writes.to_string(),
    );
    put(
        "pixel_traffic_output_slots_valid",
        &output_slots_valid.to_string(),
    );
    put(
        "pixel_traffic_publication_ratio_full_to_steady_write",
        &format!("{publication_ratio:.3}"),
    );
    put("pixel_traffic_output_frames_written", "1");
    put(
        "pixel_traffic_output_file_bytes",
        &output_file_len.to_string(),
    );
    put(
        "pixel_traffic_output_path_note",
        "D239 retained snapshot copy and D230 composition/output publication are damage-proportional: the steady 20x15 update copies 1,200 B of damaged snapshot rows (not 4,800 B) and writes only per-slot accumulated damage rows (1,200 B pixels + 64 B header = 1,264 B) to the headless output file, versus the pre-D230 full-frame 307,264 B; the first two publications and post-restart/publication-slot catch-up writes are full and both alternating slots are reader-safe",
    );
    put("pixel_traffic_nested_presenter_bytes", "NOT_MEASURED");
    put(
        "pixel_traffic_nested_presenter_reason",
        "nested presenter partial per-buffer upload is implemented and unit-model tested, but the nested presenter is not active in the software-headless deployment baseline and no nested runtime measurement was run",
    );

    put("cgroup_memory_max", &cgroup_after.max);
    put(
        "cgroup_memory_current_before_bytes",
        &cgroup_before.current.to_string(),
    );
    put(
        "cgroup_memory_current_after_bytes",
        &cgroup_after.current.to_string(),
    );
    put(
        "cgroup_memory_peak_before_bytes",
        &cgroup_before.peak.to_string(),
    );
    put(
        "cgroup_memory_peak_after_bytes",
        &cgroup_after.peak.to_string(),
    );
    put(
        "cgroup_memory_peak_delta_bytes",
        &cgroup_peak_delta.to_string(),
    );
    put(
        "cgroup_oom_kill_before",
        &cgroup_before.oom_kill.to_string(),
    );
    put("cgroup_oom_kill_after", &cgroup_after.oom_kill.to_string());
    put("cgroup_oom_kill_delta", &cgroup_oom_kill_delta.to_string());
    put(
        "cgroup_memory_current_sampled_peak_bytes",
        &memory_result.cgroup_current_max.to_string(),
    );
    put(
        "cgroup_memory_current_delta_bytes",
        &cgroup_after
            .current
            .saturating_sub(cgroup_before.current)
            .to_string(),
    );
    put(
        "cgroup_pids_current_before",
        &cgroup_before.pids_current.to_string(),
    );
    put(
        "cgroup_pids_current_after",
        &cgroup_after.pids_current.to_string(),
    );
    put(
        "cgroup_pids_peak_before",
        &cgroup_before.pids_peak.to_string(),
    );
    put(
        "cgroup_pids_peak_after",
        &cgroup_after.pids_peak.to_string(),
    );
    put(
        "cgroup_pids_peak_delta",
        &cgroup_after
            .pids_peak
            .saturating_sub(cgroup_before.pids_peak)
            .to_string(),
    );
    put(
        "cgroup_reconciliation",
        "role PSS/RSS/USS sums are a conservative aggregate of independently observed per-role maxima (not a simultaneous deployment peak); cgroup memory.current/memory.peak include page cache and kernel accounting; both reported side by side without claiming equality",
    );
    put("cleanup_all_processes_reaped", "true");
    put("duration_ms", &duration_ms.to_string());
    put("result", "PASS");

    let summary = perf::render_summary(&kv).expect("render machine summary");

    let mut human = String::new();
    human.push_str(&format!(
        "claim=pikes_only backend=software-headless output={OUTPUT_WIDTH}x{OUTPUT_HEIGHT} profile={profile} presenter=worker snapshot_transport=copy\n"
    ));
    human.push_str(
        "hyprland_reference=BLOCKED reason=no authorized pinned reference image; paired comparison BLOCKED; no physical display or input-to-photon claim\n",
    );
    human.push_str(&format!(
        "versions: gtk3={gtk_version} foot={foot_version} lua={lua_version}; pinned Omarchy config {PINNED_CONFIG} (records=232 native=86 aliases=95 globals=51 skipped=20; startup stubs={stub_count_initial} once)\n"
    ));
    human.push_str(&format!(
        "oracles: config=PASS adapters=PASS geometry=PASS frame=PASS input=PASS reload=PASS capture=PASS pixel_traffic=PASS; pids=[{pid_set}]; cleanup=reaped\n"
    ));
    human.push_str(&format!(
        "startup/readiness: authority={:.1}ms lua_adapter={:.1}ms hypr_adapter={:.1}ms deployment={:.1}ms\n",
        authority_startup_ns as f64 / 1e6,
        lua_startup_ns as f64 / 1e6,
        hypr_startup_ns as f64 / 1e6,
        deployment_ready_ns as f64 / 1e6
    ));
    human.push_str(&format!(
        "memory KiB (CONSERVATIVE AGGREGATE of independently observed per-role maxima over {MEMORY_SAMPLES} samples, {MEMORY_SAMPLE_INTERVAL_MS} ms apart; NOT a simultaneous deployment peak; dynamic descendant discovery including Lua interpreter pid {lua_interpreter_pid}, present {lua_interpreter_present_samples}/{MEMORY_SAMPLES} memory samples):\n"
    ));
    human.push_str(&format!(
        "  {:<40} {:<14} {:>9} {:>9} {:>9} {:>9} {:>9}\n",
        "role", "pids", "pss", "rss", "uss", "shared", "private"
    ));
    for (role, rollup) in &role_totals {
        let pids = role_pids_map
            .get(role)
            .map(|pids| {
                pids.iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .unwrap_or_default();
        human.push_str(&format!(
            "  {:<40} {:<14} {:>9} {:>9} {:>9} {:>9} {:>9}\n",
            role,
            pids,
            rollup.pss_kib,
            rollup.rss_kib,
            rollup.uss_kib,
            rollup.shared_kib,
            rollup.private_kib
        ));
    }
    for (boundary, totals) in [
        (
            perf::DeploymentBoundary::Authority,
            boundary_totals.authority,
        ),
        (
            perf::DeploymentBoundary::CompleteCompositor,
            boundary_totals.complete_compositor,
        ),
        (
            perf::DeploymentBoundary::CompositorAndApplicationWorkload,
            boundary_totals.compositor_and_application_workload,
        ),
    ] {
        human.push_str(&format!(
            "  {:<40} {:<14} {:>9} {:>9} {:>9} {:>9} {:>9}\n",
            perf::boundary_human_label(boundary),
            "-",
            totals.pss_kib,
            totals.rss_kib,
            totals.uss_kib,
            totals.shared_kib,
            totals.private_kib
        ));
    }
    human.push_str(&format!(
        "  boundary_scope: {}\n",
        perf::BOUNDARY_COMPOSITOR_APPLICATION_SCOPE
    ));
    human.push_str(&format!(
        "  aggregation: {}\n",
        perf::CONSERVATIVE_AGGREGATION_LABEL
    ));
    if let Some((sample_index, single_totals)) = single_pass {
        human.push_str(&format!(
            "  single_pass_sample=#{sample_index} aggregation={} (not an atomic snapshot):\n",
            perf::SINGLE_PASS_AGGREGATION_LABEL
        ));
        for (boundary, totals) in [
            (perf::DeploymentBoundary::Authority, single_totals.authority),
            (
                perf::DeploymentBoundary::CompleteCompositor,
                single_totals.complete_compositor,
            ),
            (
                perf::DeploymentBoundary::CompositorAndApplicationWorkload,
                single_totals.compositor_and_application_workload,
            ),
        ] {
            human.push_str(&format!(
                "    {:<38} {:<14} {:>9} {:>9} {:>9} {:>9} {:>9}\n",
                perf::boundary_human_label(boundary),
                "-",
                totals.pss_kib,
                totals.rss_kib,
                totals.uss_kib,
                totals.shared_kib,
                totals.private_kib
            ));
        }
    } else {
        human.push_str("  single_pass_sample=NOT_MEASURED (missing rollup in every sample)\n");
    }
    human.push_str(&format!(
        "idle ({idle_wall_ms} ms, /proc only): authority={}ns/{}ctx worker={}ns/{}ctx lua_adapter={}ns/{}ctx lua_interpreter={}ns/{}ctx hypr={}ns/{}ctx gtk={}ns/{}ctx foot={}ns/{}ctx pty={}ns/{}ctx; complete_compositor(includes lua_interpreter+helpers)={}ns/{}ctx compositor_application_workload={}ns/{}ctx appeared={:?} exited={:?} PASS\n",
        authority_idle.cpu_ns,
        authority_idle.ctxt_switches,
        worker_idle.cpu_ns,
        worker_idle.ctxt_switches,
        lua_idle.cpu_ns,
        lua_idle.ctxt_switches,
        lua_interpreter_idle.cpu_ns,
        lua_interpreter_idle.ctxt_switches,
        hypr_idle.cpu_ns,
        hypr_idle.ctxt_switches,
        idle_role(perf::ROLE_CLIENT_GTK).cpu_ns,
        idle_role(perf::ROLE_CLIENT_GTK).ctxt_switches,
        idle_role(perf::ROLE_CLIENT_FOOT).cpu_ns,
        idle_role(perf::ROLE_CLIENT_FOOT).ctxt_switches,
        idle_role(perf::ROLE_CLIENT_FOOT_PTY).cpu_ns,
        idle_role(perf::ROLE_CLIENT_FOOT_PTY).ctxt_switches,
        pikes_idle_cpu_ns,
        pikes_idle_ctxt,
        workload_idle_cpu_ns,
        workload_idle_ctxt,
        idle_appeared,
        idle_exited
    ));
    human.push_str("timing distributions: metric samples median_us p95_us p99_us worst_us\n");
    for (prefix, stats) in [
        ("startup_authority", startup_authority),
        ("startup_lua_adapter", startup_lua),
        ("startup_hypr_adapter", startup_hypr),
        ("startup_deployment", startup_deployment),
        ("window_map", window_map),
        ("first_frame", first_frame),
        ("frame_present", frame_present),
        ("input_broker_dispatch", input_broker),
        ("input_ctl_dispatch", input_ctl),
        ("agent_input", agent_input),
        ("capture", capture),
        ("config_reload", config_reload),
    ] {
        human.push_str(&format!(
            "  {:<24} {:>3} {:>10.1} {:>10.1} {:>10.1} {:>10.1}\n",
            prefix, stats.samples, stats.median_us, stats.p95_us, stats.p99_us, stats.worst_us
        ));
    }
    human.push_str(&format!(
        "pixel traffic: client_damage={} px / {} B; composed_damage={} px / {} B (amplification {:.2}x); snapshot_bytes_copied={} B (incremental_updates={} full_copies={}, full snapshot=4,800 B); full_frame={} px / {} B pixel payload (+64 B header = {} B pre-D230 full publication); D230 steady output_write={} B (pixel_bytes={} B + 64 B header, partial_writes={} full_writes={} slots_valid={}); ratio full/composed={:.2}x; publication full/steady={:.2}x; nested presenter NOT_MEASURED (not active in software-headless)\n",
        pixel_traffic.client_damage_pixels,
        pixel_traffic.client_damage_bytes,
        pixel_traffic.damage_pixels,
        pixel_traffic.damage_bytes,
        composition_amplification,
        pixel_traffic.snapshot_bytes_copied,
        snapshot_incremental_updates,
        snapshot_full_copies,
        pixel_traffic.full_frame_pixels,
        pixel_traffic.full_frame_pixel_bytes,
        pixel_traffic.full_frame_write_bytes,
        output_write_bytes,
        output_pixel_bytes,
        output_partial_writes,
        output_full_writes,
        output_slots_valid,
        pixel_ratio,
        publication_ratio
    ));
    human.push_str(&format!(
        "cgroup: memory.max={} memory.current {} -> {} B (sampled peak {} B), memory.peak {} -> {} B (delta {} B), pids.current {} -> {}, pids.peak {} -> {}, oom_kill {} -> {} (delta {}), duration_ms={}, result=PASS\n",
        cgroup_after.max,
        cgroup_before.current,
        cgroup_after.current,
        memory_result.cgroup_current_max,
        cgroup_before.peak,
        cgroup_after.peak,
        cgroup_peak_delta,
        cgroup_before.pids_current,
        cgroup_after.pids_current,
        cgroup_before.pids_peak,
        cgroup_after.pids_peak,
        cgroup_before.oom_kill,
        cgroup_after.oom_kill,
        cgroup_oom_kill_delta,
        duration_ms
    ));
    human.push_str(&format!(
        "reconciliation: compositor_application_workload conservative role-maxima aggregate pss={} KiB rss={} KiB uss={} KiB (NOT a simultaneous peak) vs sampled cgroup memory.current peak={} B; cgroup includes page cache/kernel and counts tasks, role sums are process rollups; reported side by side, no equality claim\n",
        boundary_totals.compositor_and_application_workload.pss_kib,
        boundary_totals.compositor_and_application_workload.rss_kib,
        boundary_totals.compositor_and_application_workload.uss_kib,
        memory_result.cgroup_current_max
    ));

    if let Some(dir) = std::env::var_os("PIKES_ARTIFACT_DIR") {
        let dir = PathBuf::from(dir);
        fs::create_dir_all(&dir).expect("create artifact dir");
        let summary_path = dir.join("perf-baseline-summary.txt");
        fs::write(&summary_path, &summary).expect("write machine summary artifact");
        let human_path = dir.join("perf-baseline-human.txt");
        fs::write(&human_path, &human).expect("write human summary artifact");
        println!("perf-baseline artifact: {}", summary_path.display());
        println!("perf-baseline human artifact: {}", human_path.display());
    }
    for line in human.lines() {
        println!("perf-baseline: {line}");
    }
    println!("perf-baseline: result=PASS duration_ms={duration_ms}");
    assert!(
        duration_ms < 120_000,
        "performance baseline court exceeded bounded duration: {duration_ms} ms"
    );
}
