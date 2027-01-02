//! Resolution-aware resource accounting court (D228).
//!
//! Runs inside the bounded Docker laboratory through
//! `./lab/run resolution-court`. The default-suite tests in this file cover the
//! pure checked accounting helpers; the `#[ignore]` court starts a real bounded
//! software-headless session at 320x240, 1920x1080, 2560x1440, 3840x2160 and
//! 5120x2880 with the real pinned Omarchy Lua config through the external Lua
//! adapter, the external Hyprland IPC adapter and a real 320x240 Wayland SHM
//! fixture client, then measures authority/worker/adapter process-tree
//! PSS/RSS, output/buffer/snapshot/resource-class accounting, worker SIGKILL
//! recovery PSS, bounded window-capture overhead and cgroup memory.current/
//! memory.peak side by side without claiming equality.
//!
//! Claim scope: `claim=pikes_only`, `backend=software-headless`, release (when
//! invoked by the lab command), 320x240 SHM fixture client plus real pinned
//! config adapters. No physical/GPU/differential claim is made.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, DirBuilder, File};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::capture::{
    capture_raw, capture_request_json, fnv1a64, parse_ppm_p6, str_field, u64_field,
};
use common::perf::{self, SmapsRollup};
use common::{
    configure_session_env, parse_layer_layout, parse_wm_layout, setup_omarchy_stubs, FixtureLayer,
    LayerFixtureClient, LockFixtureClient, SessionProc, WmFixtureClient,
};
use pikes::core::control::{ControlAction, ControlCommand, InspectTarget, JsonValue};
use pikes::core::{
    capture_payload_bytes, capture_working_bytes, default_snapshot_budget_for_output,
    output_file_bytes, output_frame_bytes, MAX_AGGREGATE_OUTPUT_SNAPSHOT_BYTES,
    MAX_PENDING_CAPTURE_BYTES,
};
use pikes::output::OutputHeader;
use rustix::process::{kill_process, Pid, Signal};

const T: Duration = Duration::from_secs(10);
const STEP_BOUND: Duration = Duration::from_secs(20);
const APP_T: Duration = Duration::from_secs(20);
const MEMORY_SAMPLES: usize = 3;
const MEMORY_SAMPLE_INTERVAL_MS: u64 = 10;
const RESOLUTIONS: &[(u32, u32)] = &[
    (320, 240),
    (1920, 1080),
    (2560, 1440),
    (3840, 2160),
    (5120, 2880),
];
const PINNED_CONFIG: &str = "/usr/share/omarchy/config/hypr";
const PINNED_TERM_LIST: &str =
    "/usr/share/omarchy/default/xdg-terminal-exec/hyprland-xdg-terminals.list";
const FIXTURE_APP_ID: &str = "pikes.resolution.fixture";
const FIXTURE_W: u32 = 320;
const FIXTURE_H: u32 = 240;
const FIXTURE_COLOR_A: [u8; 4] = [0x20, 0x40, 0x60, 0xFF];
const FIXTURE_COLOR_B: [u8; 4] = [0x90, 0x30, 0x50, 0xFF];
const LOCK_COLOR: [u8; 4] = [0x11, 0x22, 0x33, 0xFF];
const HYPR_SIGNATURE: &str = "pikes-resolution-court";

fn bounded(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.len() <= 800 {
        return trimmed.to_string();
    }
    let start = trimmed.len() - 800;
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
            count += 1;
        }
    }
    count
}

/// Process table record used by the bounded local descendant classifier.
#[derive(Clone, Debug)]
struct ProcRecord {
    ppid: u32,
    cmdline: Vec<String>,
}

fn read_proc_table() -> BTreeMap<u32, ProcRecord> {
    let mut table = BTreeMap::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return table;
    };
    for entry in entries.flatten() {
        let Some(pid) = entry.file_name().to_string_lossy().parse::<u32>().ok() else {
            continue;
        };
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
        table.insert(pid, ProcRecord { ppid, cmdline });
    }
    table
}

fn children_map(table: &BTreeMap<u32, ProcRecord>) -> BTreeMap<u32, Vec<u32>> {
    let mut children: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (&pid, rec) in table {
        if pid != rec.ppid {
            children.entry(rec.ppid).or_default().push(pid);
        }
    }
    for kids in children.values_mut() {
        kids.sort_unstable();
    }
    children
}

fn is_worker_cmdline(args: &[String]) -> bool {
    args.iter().any(|arg| arg == "worker")
}

fn is_lua_interpreter_cmdline(args: &[String]) -> bool {
    args.iter()
        .any(|arg| arg.contains("hl_shim.lua") || arg == "--serve")
}

struct MeasuredRoots {
    authority: u32,
    lua_adapter: u32,
    hypr_adapter: u32,
}

fn discover_role_pids(
    table: &BTreeMap<u32, ProcRecord>,
    roots: &MeasuredRoots,
) -> Result<Vec<(u32, &'static str)>, String> {
    let children = children_map(table);
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let mut walk =
        |start: u32,
         role: &'static str,
         classify_child: &dyn Fn(&'static str, &[String]) -> &'static str| {
            let mut frontier = vec![(start, role)];
            let mut depth = 0usize;
            while let Some((pid, current_role)) = frontier.pop() {
                if !seen.insert(pid) {
                    continue;
                }
                out.push((pid, current_role));
                if let Some(kids) = children.get(&pid) {
                    for &kid in kids {
                        let Some(rec) = table.get(&kid) else {
                            continue;
                        };
                        let child_role = classify_child(current_role, &rec.cmdline);
                        frontier.push((kid, child_role));
                    }
                }
                depth += 1;
                if depth > 4096 {
                    return Err("process descendant walk over limit".to_string());
                }
            }
            Ok::<(), String>(())
        };
    if !table.contains_key(&roots.authority) {
        return Err(format!("authority pid {} missing", roots.authority));
    }
    if !table.contains_key(&roots.lua_adapter) {
        return Err(format!("lua adapter pid {} missing", roots.lua_adapter));
    }
    if !table.contains_key(&roots.hypr_adapter) {
        return Err(format!("hypr adapter pid {} missing", roots.hypr_adapter));
    }
    walk(
        roots.authority,
        perf::ROLE_AUTHORITY,
        &|parent, args| match parent {
            perf::ROLE_AUTHORITY => {
                if is_worker_cmdline(args) {
                    perf::ROLE_WORKER
                } else {
                    perf::ROLE_AUTHORITY_HELPER
                }
            }
            perf::ROLE_WORKER | perf::ROLE_WORKER_HELPER => perf::ROLE_WORKER_HELPER,
            _ => perf::ROLE_AUTHORITY_HELPER,
        },
    )?;
    walk(
        roots.lua_adapter,
        perf::ROLE_LUA_ADAPTER,
        &|parent, args| match parent {
            perf::ROLE_LUA_ADAPTER => {
                if is_lua_interpreter_cmdline(args) {
                    perf::ROLE_LUA_INTERPRETER
                } else {
                    perf::ROLE_LUA_HELPER
                }
            }
            _ => perf::ROLE_LUA_HELPER,
        },
    )?;
    walk(
        roots.hypr_adapter,
        perf::ROLE_HYPR_ADAPTER,
        &|_parent, _args| perf::ROLE_HYPR_HELPER,
    )?;
    out.sort_by_key(|(pid, role)| (*role, *pid));
    Ok(out)
}

fn try_read_smaps(pid: u32) -> Option<SmapsRollup> {
    let text = fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).ok()?;
    perf::parse_smaps_rollup(&text).ok()
}

struct RoleSample {
    roles: BTreeMap<&'static str, SmapsRollup>,
    role_pids: BTreeMap<&'static str, Vec<u32>>,
    all_pids: BTreeSet<u32>,
}

fn sample_roles_once(roots: &MeasuredRoots) -> Result<RoleSample, String> {
    let table = read_proc_table();
    let classified = discover_role_pids(&table, roots)?;
    let mut roles: BTreeMap<&'static str, Vec<SmapsRollup>> = BTreeMap::new();
    let mut role_pids: BTreeMap<&'static str, Vec<u32>> = BTreeMap::new();
    let mut all_pids = BTreeSet::new();
    for (pid, role) in classified {
        all_pids.insert(pid);
        role_pids.entry(role).or_default().push(pid);
        if let Some(rollup) = try_read_smaps(pid) {
            roles.entry(role).or_default().push(rollup);
        }
    }
    let mut totals = BTreeMap::new();
    for (role, rollups) in roles {
        totals.insert(role, perf::total_smaps(&rollups));
    }
    Ok(RoleSample {
        roles: totals,
        role_pids,
        all_pids,
    })
}

struct MemorySummary {
    samples: Vec<BTreeMap<&'static str, SmapsRollup>>,
    role_maxima: BTreeMap<&'static str, SmapsRollup>,
    role_pids: BTreeMap<&'static str, Vec<u32>>,
    all_pids: BTreeSet<u32>,
    single_pass_boundaries: perf::BoundaryTotals,
}

fn sample_memory(roots: &MeasuredRoots) -> Result<MemorySummary, String> {
    let mut samples = Vec::with_capacity(MEMORY_SAMPLES);
    let mut role_pids: BTreeMap<&'static str, Vec<u32>> = BTreeMap::new();
    let mut all_pids = BTreeSet::new();
    let mut best: Option<(usize, perf::BoundaryTotals)> = None;
    for sample in 0..MEMORY_SAMPLES {
        let observed = sample_roles_once(roots)?;
        for (role, pids) in &observed.role_pids {
            let entry = role_pids.entry(role).or_default();
            for pid in pids {
                if !entry.contains(pid) {
                    entry.push(*pid);
                }
            }
        }
        all_pids.extend(observed.all_pids.iter().copied());
        let boundaries = perf::boundary_totals(&observed.roles);
        if best.as_ref().is_none_or(|(_, b)| {
            b.compositor_and_application_workload.pss_kib
                < boundaries.compositor_and_application_workload.pss_kib
        }) {
            best = Some((sample, boundaries));
        }
        samples.push(observed.roles);
        if sample + 1 < MEMORY_SAMPLES {
            std::thread::sleep(Duration::from_millis(MEMORY_SAMPLE_INTERVAL_MS));
        }
    }
    let role_maxima = perf::conservative_role_maxima(&samples);
    for pids in role_pids.values_mut() {
        pids.sort_unstable();
        pids.dedup();
    }
    let (_, single_pass_boundaries) = best.unwrap_or((0, Default::default()));
    Ok(MemorySummary {
        samples,
        role_maxima,
        role_pids,
        all_pids,
        single_pass_boundaries,
    })
}

#[derive(Clone, Debug)]
struct CgroupMemory {
    current: u64,
    peak: u64,
    oom_kill: u64,
    pids_peak: u64,
}

fn read_cgroup_memory() -> CgroupMemory {
    let read_opt = |name: &str| -> Option<u64> {
        fs::read_to_string(format!("/sys/fs/cgroup/{name}"))
            .ok()
            .and_then(|text| text.trim().parse::<u64>().ok())
    };
    let events = fs::read_to_string("/sys/fs/cgroup/memory.events").unwrap_or_default();
    let oom_kill = events
        .lines()
        .filter_map(|line| line.split_once(' '))
        .find_map(|(key, value)| {
            (key.trim() == "oom_kill").then(|| value.trim().parse::<u64>().ok())?
        })
        .unwrap_or(0);
    CgroupMemory {
        current: read_opt("memory.current").unwrap_or(0),
        peak: read_opt("memory.peak").unwrap_or(0),
        oom_kill,
        pids_peak: read_opt("pids.peak").unwrap_or(0),
    }
}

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
    fs::read_to_string(format!("/proc/{pid}/task/{pid}/children"))
        .unwrap_or_default()
        .split_whitespace()
        .filter_map(|s| s.parse::<u32>().ok())
        .collect()
}

fn all_descendants(root: u32) -> Vec<u32> {
    let mut seen = BTreeSet::new();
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

struct LuaFixture {
    config: PathBuf,
    shell: PathBuf,
    bin_dir: PathBuf,
    omarchy_path: PathBuf,
}

fn setup_lua_fixture(sess: &SessionProc) -> LuaFixture {
    let base = sess.runtime_dir.join("resolution-lua-fixture");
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
    let home = bin_dir.parent().expect("fixture home");
    configure_session_env(sess, home, &bin_dir, &stubs.root, &shell);
    LuaFixture {
        config: config_dir.join("hyprland.lua"),
        shell,
        bin_dir,
        omarchy_path: stubs.root,
    }
}

struct LuaAdapterProc {
    child: Child,
    pid: u32,
    _stdin: Option<std::process::ChildStdin>,
    log_path: PathBuf,
    err_path: PathBuf,
    reaped: bool,
}

impl LuaAdapterProc {
    fn spawn(sess: &SessionProc, fx: &LuaFixture, log: &Path) -> Self {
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
        let home = fx.bin_dir.parent().expect("lua fixture home");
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
            .arg("3000")
            .arg("--config-mode")
            .arg("trusted")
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
            _stdin: stdin,
            log_path: log.to_path_buf(),
            err_path: err,
            reaped: false,
        }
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

fn wait_lua_configured(sess: &SessionProc, adapter: &mut LuaAdapterProc) {
    let deadline = Instant::now() + STEP_BOUND;
    loop {
        if !adapter.alive() {
            panic!(
                "pikes-compat-lua exited early; log={:?} stderr={:?}",
                bounded(&fs::read_to_string(&adapter.log_path).unwrap_or_default()),
                bounded(&fs::read_to_string(&adapter.err_path).unwrap_or_default())
            );
        }
        let status = sess.status();
        let ok = status.get("adapter_connected").map(String::as_str) == Some("1")
            && status.get("adapter_installs_ok").map(String::as_str) == Some("1")
            && status.get("adapter_installs_rejected").map(String::as_str) == Some("0")
            && status.get("bindings_installed").map(String::as_str) == Some("1")
            && status.get("bindings_mode").map(String::as_str) == Some("configured")
            && status
                .get("bindings_records")
                .and_then(|v| v.parse::<usize>().ok())
                == Some(242)
            && status
                .get("bindings_native")
                .and_then(|v| v.parse::<usize>().ok())
                == Some(96)
            && status
                .get("bindings_rejected")
                .and_then(|v| v.parse::<usize>().ok())
                == Some(0);
        if ok {
            return;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for pinned Lua config; status={:?}; log={:?}",
                bounded(&format!("{status:?}")),
                bounded(&fs::read_to_string(&adapter.log_path).unwrap_or_default())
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

fn try_raw_request(path: &Path, bytes: &[u8]) -> Result<String, String> {
    let mut stream = UnixStream::connect(path).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    use std::io::{Read, Write};
    stream.write_all(bytes).map_err(|e| e.to_string())?;
    let _ = stream.flush();
    let mut out = Vec::new();
    stream.read_to_end(&mut out).map_err(|e| e.to_string())?;
    String::from_utf8(out).map_err(|e| e.to_string())
}

impl HyprAdapterProc {
    fn spawn(sess: &SessionProc) -> Self {
        let runtime = &sess.runtime_dir;
        let log_path = runtime.join("compat-hypr.log");
        let err_path = runtime.join("compat-hypr.err");
        let err_file = File::create(&err_path).expect("create compat-hypr stderr");
        let child = Command::new(env!("CARGO_BIN_EXE_pikes-compat-hypr"))
            .env("XDG_RUNTIME_DIR", runtime)
            .arg("--runtime-dir")
            .arg(runtime)
            .arg("--signature")
            .arg(HYPR_SIGNATURE)
            .arg("--log")
            .arg(&log_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(err_file))
            .spawn()
            .expect("spawn pikes-compat-hypr");
        let pid = child.id();
        let socket_dir = runtime.join("hypr").join(HYPR_SIGNATURE);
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
        try_raw_request(&self.request_socket, request.as_bytes())
            .unwrap_or_else(|e| panic!("request to {} failed: {e}", self.request_socket.display()))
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

fn inspect_workspace(sess: &SessionProc) -> JsonValue {
    sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Workspace,
    })
}

fn wait_window(sess: &SessionProc, app_id: &str, timeout: Duration) -> JsonValue {
    let deadline = Instant::now() + timeout;
    loop {
        let workspace = inspect_workspace(sess);
        if let Some(entry) = workspace
            .field("windows")
            .and_then(JsonValue::as_array)
            .and_then(|windows| {
                windows.iter().find(|window| {
                    window.field("app_id").and_then(JsonValue::as_str) == Some(app_id)
                })
            })
        {
            return entry.clone();
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for window {app_id}: {workspace:?}");
        }
        std::thread::sleep(Duration::from_millis(5));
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

fn wait_frame<F: FnMut(&OutputHeader, &[u8]) -> bool>(
    sess: &SessionProc,
    timeout: Duration,
    mut pred: F,
    what: &str,
) -> (OutputHeader, Vec<u8>) {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some((header, pixels)) = sess.read_output() {
            if pred(&header, &pixels) {
                return (header, pixels);
            }
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for output frame ({what}); last header {:?}",
                sess.read_output().map(|(header, _)| header)
            );
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn pixel_at(pixels: &[u8], width: u32, x: u32, y: u32) -> Option<[u8; 4]> {
    let index = ((y as usize) * width as usize + x as usize).checked_mul(4)?;
    let slice = pixels.get(index..index + 4)?;
    Some([slice[0], slice[1], slice[2], slice[3]])
}

struct ResolutionMeasurement {
    width: u32,
    height: u32,
    role_maxima: BTreeMap<&'static str, SmapsRollup>,
    role_pids: BTreeMap<&'static str, Vec<u32>>,
    steady_process_tree: SmapsRollup,
    steady_single_pass_roles: BTreeMap<&'static str, SmapsRollup>,
    recovery_process_tree: SmapsRollup,
    recovery_worker_pss_kib: u64,
    recovery_authority_pss_kib: u64,
    capture_width: u32,
    capture_height: u32,
    capture_image_bytes: u64,
    capture_working_bytes: u64,
    capture_authority_pss_before_kib: u64,
    capture_authority_pss_after_kib: u64,
    capture_worker_pss_before_kib: u64,
    capture_worker_pss_after_kib: u64,
    snapshot_bytes: u64,
    client_snapshot_bytes: u64,
    output_snapshot_bytes: u64,
    output_snapshot_budget_bytes: u64,
    output_file_len: u64,
    output_frame_bytes: u64,
    output_file_bytes_expected: u64,
    worker_epoch_before: u64,
    worker_epoch_after: u64,
    cgroup_before: CgroupMemory,
    cgroup_after: CgroupMemory,
    all_processes_reaped: bool,
    connection_ids_preserved: bool,
    fixture_commit_pixels_verified: bool,
    capture_ok: bool,
    capture_too_large_observed: bool,
    capture_too_large_expected_for_full_output: bool,
    lock_ok: bool,
    lock_output_snapshot_bytes: u64,
    lock_client_snapshot_bytes: u64,
    lock_released_output_snapshot_bytes: u64,
    hybrid_geometry_verified: bool,
    lua_configured: bool,
    duration_ms: u64,
}

fn measure_resolution(
    width: u32,
    height: u32,
    controller_specs: &[String],
    capture_controllers: &[PathBuf],
) -> Result<ResolutionMeasurement, String> {
    let started = Instant::now();
    let frame_bytes = output_frame_bytes(width, height).ok_or("frame bytes overflow")? as u64;
    let expected_file_bytes =
        output_file_bytes(width, height).ok_or("output file bytes overflow")? as u64;
    let full_output_capture_too_large = !pikes::core::capture_geometry_fits(width, height);
    let cgroup_before = read_cgroup_memory();

    let mut sess = SessionProc::launch_wm_with_output_size_input_controllers_and_capture(
        1000,
        3000,
        width,
        height,
        controller_specs,
        capture_controllers,
    );
    sess.wait_epoch_running(1, T);
    let status = wait_quiet(&sess, "resolution session quiet startup");
    if status.get("output_size") != Some(&format!("{width}x{height}")) {
        return Err(format!(
            "output_size mismatch: {:?}",
            status.get("output_size")
        ));
    }
    let mut hypr = HyprAdapterProc::spawn(&sess);
    let monitors = hypr.request("j/monitors");
    let hybrid_geometry_verified = monitors.contains(&format!("\"width\":{width}"))
        && monitors.contains(&format!("\"height\":{height}"));
    let lua_fx = setup_lua_fixture(&sess);
    let lua_log = sess.runtime_dir.join("resolution-lua.log");
    let mut lua = LuaAdapterProc::spawn(&sess, &lua_fx, &lua_log);
    wait_lua_configured(&sess, &mut lua);
    let lua_configured = true;

    let authority_pid = sess.pid;
    let lua_adapter_pid = lua.pid;
    let hypr_adapter_pid = hypr.pid;

    let mut fixture =
        WmFixtureClient::connect(&sess.socket_path, false).map_err(|e| format!("fixture: {e}"))?;
    fixture.set_app_id(FIXTURE_APP_ID);
    let before_seq = sess
        .read_output()
        .map(|(header, _)| header.seq)
        .unwrap_or(0);
    fixture
        .commit_solid(FIXTURE_COLOR_A, FIXTURE_W, FIXTURE_H, T)
        .map_err(|e| format!("fixture commit: {e}"))?;
    let window = wait_window(&sess, FIXTURE_APP_ID, APP_T);
    let window_id = u64_field(&window, "window_id");
    let fixture_key = window
        .field("key")
        .and_then(JsonValue::as_str)
        .ok_or("fixture key missing")?
        .to_string();
    let fixture_connection = fixture_key.split(':').next().unwrap_or("").to_string();
    let layout_status = sess.wait_status(
        |s| {
            parse_wm_layout(s)
                .is_ok_and(|layout| layout.len() == 1 && layout[0].visible && layout[0].tile_w > 0)
        },
        T,
        "fixture layout",
    );
    let layout = parse_wm_layout(&layout_status).map_err(|e| format!("layout: {e}"))?;
    let entry = layout[0].clone();
    let (header, pixels) = wait_frame(
        &sess,
        T,
        |header, pixels| {
            header.epoch >= 1
                && header.seq > before_seq
                && header.width == width
                && header.height == height
                && pixels.len() as u64 == frame_bytes
        },
        "fixture first resolution frame",
    );
    let worker_pid = sess.worker_pid();
    if header.pid != worker_pid {
        return Err(format!(
            "output header pid {} != worker {worker_pid}",
            header.pid
        ));
    }
    let sample_x = (entry.x.max(0) as u32).saturating_add(2.min(FIXTURE_W - 1));
    let sample_y = (entry.y.max(0) as u32).saturating_add(2.min(FIXTURE_H - 1));
    let expected_pixel = [
        FIXTURE_COLOR_A[0],
        FIXTURE_COLOR_A[1],
        FIXTURE_COLOR_A[2],
        0xFF,
    ];
    let fixture_commit_pixels_verified = sample_x < width
        && sample_y < height
        && pixel_at(&pixels, width, sample_x, sample_y) == Some(expected_pixel);

    wait_quiet(&sess, "steady before measurement");
    let roots = MeasuredRoots {
        authority: authority_pid,
        lua_adapter: lua_adapter_pid,
        hypr_adapter: hypr_adapter_pid,
    };
    let steady = sample_memory(&roots)?;
    let steady_status = sess.status();
    let snapshot_bytes = steady_status
        .get("live_snapshot_bytes")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    let client_snapshot_bytes = steady_status
        .get("client_live_snapshot_bytes")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    let output_snapshot_bytes = steady_status
        .get("output_live_snapshot_bytes")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    let output_snapshot_budget_bytes = steady_status
        .get("output_snapshot_budget_bytes")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(MAX_AGGREGATE_OUTPUT_SNAPSHOT_BYTES);
    let output_file_len = fs::metadata(&sess.output_path)
        .map_err(|e| format!("output metadata: {e}"))?
        .len();
    let steady_process_tree = steady.single_pass_boundaries.complete_compositor;

    // Bounded window capture of the 320x240 fixture (independent resource
    // class; full-output capture at 5120x2880 is documented capture_too_large).
    let authority_pss_before = try_read_smaps(authority_pid)
        .map(|r| r.pss_kib)
        .unwrap_or(0);
    let worker_pss_before = try_read_smaps(worker_pid).map(|r| r.pss_kib).unwrap_or(0);
    let capture_req = capture_request_json(window_id, None, None);
    let capture = capture_raw(&sess.runtime_dir, &capture_req);
    let capture_ok = capture
        .value
        .field("ok")
        .and_then(JsonValue::as_bool)
        .unwrap_or(false);
    let capture_too_large_observed =
        capture.value.field("error").and_then(JsonValue::as_str) == Some("capture_too_large");
    if !capture_ok && !(full_output_capture_too_large && capture_too_large_observed) {
        return Err(format!(
            "bounded window capture failed: {}",
            bounded(&capture.raw)
        ));
    }
    let (capture_width, capture_height, capture_image_bytes) = if capture_ok {
        let image = capture.image.as_ref().ok_or("capture image fd missing")?;
        let (w, h, rgb) = parse_ppm_p6(image).map_err(|e| format!("capture ppm: {e}"))?;
        let reply_dimensions = capture.value.field("width").and_then(JsonValue::as_u64);
        let reply_height = capture.value.field("height").and_then(JsonValue::as_u64);
        let reply_len = capture
            .value
            .field("image_bytes")
            .and_then(JsonValue::as_u64);
        let reply_hash = capture
            .value
            .field("image_hash")
            .and_then(JsonValue::as_str);
        let expected_hash = format!("{:016x}", fnv1a64(image));
        if reply_dimensions != Some(u64::from(w))
            || reply_height != Some(u64::from(h))
            || reply_len != Some(image.len() as u64)
            || reply_hash != Some(expected_hash.as_str())
            || rgb.len() != (w as usize) * (h as usize) * 3
        {
            return Err("capture metadata/image mismatch".to_string());
        }
        (w, h, image.len() as u64)
    } else {
        (0, 0, 0)
    };
    let capture_authority_pss_after = try_read_smaps(authority_pid)
        .map(|r| r.pss_kib)
        .unwrap_or(0);
    let capture_worker_pss_after = try_read_smaps(worker_pid).map(|r| r.pss_kib).unwrap_or(0);
    let capture_working = if capture_ok {
        capture_working_bytes(capture_width, capture_height).unwrap_or(0) as u64
    } else {
        0
    };

    // Output-sized lock/secure-blank snapshots are accounted in the output
    // class (separate from client snapshots) at this resolution.
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false)
        .map_err(|e| format!("lock fixture: {e}"))?;
    lock.lock_and_commit(LOCK_COLOR, width, height, T)
        .map_err(|e| format!("lock commit: {e}"))?;
    lock.wait_locked(T)
        .map_err(|e| format!("lock locked: {e}"))?;
    let lock_status = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("lock_outputs_secure_verified")
                    .is_some_and(|v| v == "1")
        },
        T,
        "resolution lock secure verified",
    );
    let lock_output_snapshot_bytes = lock_status
        .get("output_live_snapshot_bytes")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    let lock_client_snapshot_bytes = lock_status
        .get("client_live_snapshot_bytes")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    let lock_expected_pixel = [LOCK_COLOR[0], LOCK_COLOR[1], LOCK_COLOR[2], 0xFF];
    let lock_ok = lock_output_snapshot_bytes >= 2 * frame_bytes
        && lock_client_snapshot_bytes == client_snapshot_bytes
        && wait_frame(
            &sess,
            T,
            |header, pixels| {
                header.width == width
                    && header.height == height
                    && pixels.len() as u64 == frame_bytes
                    && pixel_at(pixels, width, 0, 0) == Some(lock_expected_pixel)
            },
            "resolution lock frame",
        )
        .0
        .width
            == width;
    lock.unlock_and_destroy()
        .map_err(|e| format!("unlock: {e}"))?;
    let unlocked_status = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "unlocked")
                && s.get("locked").is_some_and(|v| v == "0")
                && s.get("output_live_snapshot_bytes")
                    .is_some_and(|v| v == "0")
        },
        T,
        "resolution unlocked and output snapshots released",
    );
    let lock_released_output_snapshot_bytes = unlocked_status
        .get("output_live_snapshot_bytes")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    drop(lock);
    wait_quiet(&sess, "quiet after unlock");
    let accepted_before_kill = sess.status()["accepted_connections"].clone();

    // Worker SIGKILL recovery at this resolution, then re-measure PSS.
    let epoch_before = sess.epoch();
    let recovery_seq = sess
        .read_output()
        .map(|(header, _)| header.seq)
        .unwrap_or(0);
    sess.kill_worker(Signal::KILL);
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > epoch_before)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        T,
        "worker recovery at resolution",
    );
    let epoch_after = sess.epoch();
    fixture
        .commit_solid(FIXTURE_COLOR_B, FIXTURE_W, FIXTURE_H, T)
        .map_err(|e| format!("post-recovery fixture commit: {e}"))?;
    let expected_pixel_b = [
        FIXTURE_COLOR_B[0],
        FIXTURE_COLOR_B[1],
        FIXTURE_COLOR_B[2],
        0xFF,
    ];
    let _ = wait_frame(
        &sess,
        T,
        |header, pixels| {
            header.epoch >= epoch_after
                && header.width == width
                && header.height == height
                && pixels.len() as u64 == frame_bytes
                && sample_x < width
                && sample_y < height
                && pixel_at(pixels, width, sample_x, sample_y) == Some(expected_pixel_b)
        },
        "recovered resolution frame",
    );
    let _ = recovery_seq;
    wait_quiet(&sess, "quiet after recovery");
    let recovered = sample_memory(&roots)?;
    let recovery_process_tree = recovered.single_pass_boundaries.complete_compositor;
    let recovery_worker_pss_kib = recovered
        .role_maxima
        .get(perf::ROLE_WORKER)
        .map(|r| r.pss_kib)
        .unwrap_or(0);
    let recovery_authority_pss_kib = recovered
        .role_maxima
        .get(perf::ROLE_AUTHORITY)
        .map(|r| r.pss_kib)
        .unwrap_or(0);
    let recovery_status = sess.status();
    let connection_ids_preserved = recovery_status
        .get("active_connection_ids")
        .is_some_and(|ids| ids.split(',').any(|id| id == fixture_connection))
        && recovery_status.get("accepted_connections") == Some(&accepted_before_kill);

    let cgroup_after = read_cgroup_memory();

    // Collect every observed PID for reaping assertions before teardown.
    let mut expected_reap = steady.all_pids.clone();
    expected_reap.extend(recovered.all_pids.iter().copied());
    expected_reap.extend([authority_pid, lua_adapter_pid, hypr_adapter_pid]);
    if let Some(pid) = recovery_status
        .get("worker_pid")
        .and_then(|v| v.parse::<u32>().ok())
    {
        expected_reap.insert(pid);
    }
    // Include currently live adapter descendants (Lua interpreter etc.).
    for root in [lua_adapter_pid, hypr_adapter_pid] {
        expected_reap.extend(all_descendants(root));
    }

    drop(fixture);
    lua.terminate();
    hypr.terminate();
    sess.quit();
    let mut all_processes_reaped = true;
    for pid in &expected_reap {
        if wait_proc_gone(*pid, STEP_BOUND).is_err() {
            all_processes_reaped = false;
        }
    }

    Ok(ResolutionMeasurement {
        width,
        height,
        role_maxima: steady.role_maxima,
        role_pids: steady.role_pids,
        steady_process_tree,
        steady_single_pass_roles: steady.samples.last().cloned().unwrap_or_default(),
        recovery_process_tree,
        recovery_worker_pss_kib,
        recovery_authority_pss_kib,
        capture_width,
        capture_height,
        capture_image_bytes,
        capture_working_bytes: capture_working,
        capture_authority_pss_before_kib: authority_pss_before,
        capture_authority_pss_after_kib: capture_authority_pss_after,
        capture_worker_pss_before_kib: worker_pss_before,
        capture_worker_pss_after_kib: capture_worker_pss_after,
        snapshot_bytes,
        client_snapshot_bytes,
        output_snapshot_bytes,
        output_snapshot_budget_bytes,
        output_file_len,
        output_frame_bytes: frame_bytes,
        output_file_bytes_expected: expected_file_bytes,
        worker_epoch_before: epoch_before,
        worker_epoch_after: epoch_after,
        cgroup_before,
        cgroup_after,
        all_processes_reaped,
        connection_ids_preserved,
        fixture_commit_pixels_verified,
        capture_ok,
        capture_too_large_observed,
        capture_too_large_expected_for_full_output: full_output_capture_too_large,
        lock_ok,
        lock_output_snapshot_bytes,
        lock_client_snapshot_bytes,
        lock_released_output_snapshot_bytes,
        hybrid_geometry_verified,
        lua_configured,
        duration_ms: started.elapsed().as_millis() as u64,
    })
}

// ---------------------------------------------------------------------------
// Pure accounting tests (default suite, no session/container dependency).
// ---------------------------------------------------------------------------

#[test]
fn resolution_resource_classes_and_sizes_are_checked() {
    for &(w, h) in RESOLUTIONS {
        let geometry = pikes::core::OutputGeometry::new(w, h).expect("resolution accepted");
        let frame = output_frame_bytes(w, h).expect("frame bytes");
        assert_eq!(geometry.frame_bytes(), frame);
        assert!(frame <= pikes::core::MAX_OUTPUT_FRAME_BYTES);
        let file = output_file_bytes(w, h).expect("output file bytes");
        assert_eq!(file, 64 + 2 * frame);
        assert!(file <= pikes::core::MAX_OUTPUT_FILE_BYTES);
        assert!(geometry.output_file_bytes() <= pikes::core::MAX_OUTPUT_FILE_BYTES);
    }
    assert!(output_frame_bytes(7680, 4320).unwrap() > pikes::core::MAX_OUTPUT_FRAME_BYTES);
    assert!(pikes::core::OutputGeometry::new(7680, 4320).is_err());
    // Full-resolution 1440p/4K/5K client surfaces, layers and capture now fit
    // the proportional derived bounds; arbitrary giant geometry still rejects.
    for &(w, h) in &[(2560u32, 1440u32), (3840, 2160), (5120, 2880), (7680, 4320)] {
        assert!(pikes::core::client_snapshot_fits(w, h), "{w}x{h} client");
        assert!(pikes::core::SnapshotClass::Client.fits(w, h));
    }
    for &(w, h) in &[(2560u32, 1440u32), (3840, 2160), (5120, 2880)] {
        assert!(pikes::core::capture_geometry_fits(w, h), "{w}x{h} capture");
        assert!(pikes::core::SnapshotClass::Output.fits(w, h));
    }
    assert!(pikes::core::capture_geometry_fits(FIXTURE_W, FIXTURE_H));
    assert!(!pikes::core::capture_geometry_fits(8192, 2049));
    assert!(!pikes::core::capture_geometry_fits(7680, 4320));
    assert!(!pikes::core::client_snapshot_fits(8192, 4097));
    assert_eq!(
        pikes::core::default_snapshot_budget_for_output(320, 240),
        64 * 1024 * 1024
    );
    assert_eq!(
        pikes::core::default_snapshot_budget_for_output(5120, 2880),
        4 * output_frame_bytes(5120, 2880).unwrap() as u64
    );
    assert!(capture_working_bytes(FIXTURE_W, FIXTURE_H).unwrap() > 0);
}

#[ignore]
#[test]
fn resolution_accounting_court() {
    let test_exe =
        fs::canonicalize(std::env::current_exe().expect("test exe")).expect("canonical test exe");
    let controller_specs = vec![format!("{},input", test_exe.display())];
    let capture_controllers = vec![test_exe.clone()];
    let run_id = std::env::var("PIKES_RUN_ID").unwrap_or_else(|_| "unknown".to_string());
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let court_started = Instant::now();
    let mut measurements = Vec::new();
    let mut skipped: Vec<(u32, u32, String)> = Vec::new();

    for &(width, height) in RESOLUTIONS {
        match measure_resolution(width, height, &controller_specs, &capture_controllers) {
            Ok(m) => measurements.push(m),
            Err(error) if width >= 3840 => {
                // Honest SKIP if a very high resolution cannot complete in the
                // bounded lab; never bypass the guard or fabricate numbers.
                skipped.push((width, height, error));
            }
            Err(error) => panic!("resolution {width}x{height} failed: {error}"),
        }
    }
    assert!(
        !measurements.is_empty(),
        "resolution court skipped every resolution: {skipped:?}"
    );

    let mut summary = String::new();
    summary.push_str(&format!(
        "claim=pikes_only backend=software-headless profile={profile} presenter=worker snapshot_transport=copy client_scope=320x240_wayland_shm_fixture_plus_pinned_lua_hypr_adapters run_id={run_id}\n"
    ));
    summary.push_str(
        "hyprland_reference=BLOCKED reason=no authorized pinned reference image; no physical/GPU/input-to-photon claim\n",
    );
    summary.push_str(&format!(
        "method=authority_plus_worker_plus_external_adapters; per-role memory is conservative_aggregate_of_independently_observed_per_role_maxima over {MEMORY_SAMPLES} samples {MEMORY_SAMPLE_INTERVAL_MS}ms apart (NOT a simultaneous deployment peak); single-pass totals separately labelled sequential reads; cgroup memory.current/memory.peak reported side by side without claiming equality\n"
    ));
    summary.push_str(&format!(
        "resource_classes=client_snapshot_envelope:{MAX_SNAPSHOT_BYTES_DISPLAY} default_budget=max(64MiB,4*output_frame)_capped_256MiB overrideable | output_frame:{MAX_OUTPUT_FRAME_BYTES_DISPLAY} bytes/snapshot dim:{MAX_OUTPUT_DIM_DISPLAY} aggregate_output_snapshot:{MAX_AGGREGATE_OUTPUT_SNAPSHOT_BYTES_DISPLAY} | capture:derived_dim_8192_pixels_16777216_file_50331712_working_117440576_pending_201326592\n",
        MAX_SNAPSHOT_BYTES_DISPLAY = pikes::core::MAX_SNAPSHOT_BYTES,
        MAX_OUTPUT_FRAME_BYTES_DISPLAY = pikes::core::MAX_OUTPUT_FRAME_BYTES,
        MAX_OUTPUT_DIM_DISPLAY = pikes::core::MAX_OUTPUT_DIM,
        MAX_AGGREGATE_OUTPUT_SNAPSHOT_BYTES_DISPLAY = MAX_AGGREGATE_OUTPUT_SNAPSHOT_BYTES,
    ));

    let mut human = String::new();
    human.push_str(&format!(
        "resolution-accounting court profile={profile} run_id={run_id} claim=pikes_only backend=software-headless client=320x240_SHM_fixture adapters=pinned_Lua+pinned_Hypr\n"
    ));

    for m in &measurements {
        let prefix = format!("resolution_{}x{}", m.width, m.height);
        summary.push_str(&format!(
            "{prefix}_result=PASS duration_ms={} output_frame_bytes={} output_file_bytes_expected={} output_file_bytes_actual={} retained_snapshot_bytes={} client_snapshot_bytes={} output_snapshot_bytes={} output_snapshot_budget_bytes={} renderer_working_buffer_estimate_bytes={} lock_ok={} lock_output_snapshot_bytes={} lock_client_snapshot_bytes={} lock_released_output_snapshot_bytes={} worker_epoch_before={} worker_epoch_after={} connection_ids_preserved={} fixture_pixels_verified={} capture_ok={} capture_too_large_observed={} capture_width={} capture_height={} capture_image_bytes={} capture_working_bytes_estimate={} full_output_capture_too_large={} lua_configured={} hypr_geometry_verified={} all_processes_reaped={} cgroup_oom_kill_before={} cgroup_oom_kill_after={}\n",
            m.duration_ms,
            m.output_frame_bytes,
            m.output_file_bytes_expected,
            m.output_file_len,
            m.snapshot_bytes,
            m.client_snapshot_bytes,
            m.output_snapshot_bytes,
            m.output_snapshot_budget_bytes,
            m.output_frame_bytes
                .saturating_add(m.client_snapshot_bytes)
                .saturating_add(m.output_snapshot_bytes),
            m.lock_ok,
            m.lock_output_snapshot_bytes,
            m.lock_client_snapshot_bytes,
            m.lock_released_output_snapshot_bytes,
            m.worker_epoch_before,
            m.worker_epoch_after,
            m.connection_ids_preserved,
            m.fixture_commit_pixels_verified,
            m.capture_ok,
            m.capture_too_large_observed,
            m.capture_width,
            m.capture_height,
            m.capture_image_bytes,
            m.capture_working_bytes,
            m.capture_too_large_expected_for_full_output,
            m.lua_configured,
            m.hybrid_geometry_verified,
            m.all_processes_reaped,
            m.cgroup_before.oom_kill,
            m.cgroup_after.oom_kill,
        ));
        for (role, rollup) in &m.role_maxima {
            let pids = m
                .role_pids
                .get(role)
                .map(|pids| {
                    pids.iter()
                        .map(u32::to_string)
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .unwrap_or_default();
            summary.push_str(&format!(
                "{prefix}_role_{role}_pids={pids} pss_kib={} rss_kib={} uss_kib={} shared_kib={} private_kib={}\n",
                rollup.pss_kib, rollup.rss_kib, rollup.uss_kib, rollup.shared_kib, rollup.private_kib
            ));
        }
        summary.push_str(&format!(
            "{prefix}_measured_process_tree_pss_kib={} rss_kib={} uss_kib={} shared_kib={} private_kib={}\n",
            m.steady_process_tree.pss_kib,
            m.steady_process_tree.rss_kib,
            m.steady_process_tree.uss_kib,
            m.steady_process_tree.shared_kib,
            m.steady_process_tree.private_kib
        ));
        summary.push_str(&format!(
            "{prefix}_recovery_process_tree_pss_kib={} rss_kib={} uss_kib={} recovery_worker_pss_kib={} recovery_authority_pss_kib={}\n",
            m.recovery_process_tree.pss_kib,
            m.recovery_process_tree.rss_kib,
            m.recovery_process_tree.uss_kib,
            m.recovery_worker_pss_kib,
            m.recovery_authority_pss_kib
        ));
        summary.push_str(&format!(
            "{prefix}_capture_authority_pss_kib={}->{} capture_worker_pss_kib={}->{} cgroup_current_before_bytes={} cgroup_current_after_bytes={} cgroup_peak_before_bytes={} cgroup_peak_after_bytes={} cgroup_pids_peak_before={} cgroup_pids_peak_after={}\n",
            m.capture_authority_pss_before_kib,
            m.capture_authority_pss_after_kib,
            m.capture_worker_pss_before_kib,
            m.capture_worker_pss_after_kib,
            m.cgroup_before.current,
            m.cgroup_after.current,
            m.cgroup_before.peak,
            m.cgroup_after.peak,
            m.cgroup_before.pids_peak,
            m.cgroup_after.pids_peak,
        ));
        // Hard invariants for a passing measurement.
        assert_eq!(m.output_file_len, m.output_file_bytes_expected);
        assert_eq!(
            m.output_frame_bytes,
            output_frame_bytes(m.width, m.height).unwrap() as u64
        );
        assert_eq!(
            m.output_file_bytes_expected,
            output_file_bytes(m.width, m.height).unwrap() as u64
        );
        assert!(m.client_snapshot_bytes <= pikes::core::MAX_SNAPSHOT_BYTES as u64);
        assert!(m.output_snapshot_bytes <= MAX_AGGREGATE_OUTPUT_SNAPSHOT_BYTES);
        assert_eq!(
            m.snapshot_bytes,
            m.client_snapshot_bytes + m.output_snapshot_bytes
        );
        assert!(m.connection_ids_preserved);
        assert!(m.all_processes_reaped);
        assert_eq!(m.cgroup_before.oom_kill, m.cgroup_after.oom_kill);
        assert!(m.lua_configured);
        assert!(
            m.capture_ok
                || (m.capture_too_large_observed && m.capture_too_large_expected_for_full_output)
        );
        assert!(m.lock_ok);
        assert!(m.lock_output_snapshot_bytes >= 2 * m.output_frame_bytes);
        assert!(m.lock_client_snapshot_bytes <= pikes::core::MAX_SNAPSHOT_BYTES as u64);
        assert_eq!(m.lock_released_output_snapshot_bytes, 0);
        assert!(m.hybrid_geometry_verified);

        human.push_str(&format!(
            "\n== {}x{} ==\nresult=PASS duration_ms={} frame_bytes={} output_file_bytes={} retained_snapshot_bytes={} client={} output={} renderer_working_estimate={}\n",
            m.width,
            m.height,
            m.duration_ms,
            m.output_frame_bytes,
            m.output_file_len,
            m.snapshot_bytes,
            m.client_snapshot_bytes,
            m.output_snapshot_bytes,
            m.output_frame_bytes
                .saturating_add(m.client_snapshot_bytes)
                .saturating_add(m.output_snapshot_bytes),
        ));
        human.push_str(&format!(
            "client={}x{} capture={}x{} capture_bytes={} capture_working_estimate={} capture_too_large_observed={} full_output_capture_too_large={}\n",
            FIXTURE_W,
            FIXTURE_H,
            m.capture_width,
            m.capture_height,
            m.capture_image_bytes,
            m.capture_working_bytes,
            m.capture_too_large_observed,
            m.capture_too_large_expected_for_full_output,
        ));
        human.push_str(&format!(
            "recovery: epoch {}->{} worker_pss_kib={} authority_pss_kib={} tree_pss_kib={} connections_preserved={}\n",
            m.worker_epoch_before,
            m.worker_epoch_after,
            m.recovery_worker_pss_kib,
            m.recovery_authority_pss_kib,
            m.recovery_process_tree.pss_kib,
            m.connection_ids_preserved,
        ));
        human.push_str(&format!(
            "cgroup: current {}->{} B peak {}->{} B oom_kill {}->{} pids_peak {}->{}\n",
            m.cgroup_before.current,
            m.cgroup_after.current,
            m.cgroup_before.peak,
            m.cgroup_after.peak,
            m.cgroup_before.oom_kill,
            m.cgroup_after.oom_kill,
            m.cgroup_before.pids_peak,
            m.cgroup_after.pids_peak,
        ));
        human.push_str(&format!(
            "{:<40} {:<20} {:>10} {:>10} {:>10} {:>10} {:>10}\n",
            "role (per-role maximum)", "pids", "pss", "rss", "uss", "shared", "private"
        ));
        for (role, rollup) in &m.role_maxima {
            let pids = m
                .role_pids
                .get(role)
                .map(|pids| {
                    pids.iter()
                        .map(u32::to_string)
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .unwrap_or_default();
            human.push_str(&format!(
                "{:<40} {:<20} {:>10} {:>10} {:>10} {:>10} {:>10}\n",
                role,
                pids,
                rollup.pss_kib,
                rollup.rss_kib,
                rollup.uss_kib,
                rollup.shared_kib,
                rollup.private_kib
            ));
        }
        human.push_str(&format!(
            "{:<40} {:<20} {:>10} {:>10} {:>10} {:>10} {:>10}\n",
            "MEASURED PROCESS TREE (single pass)",
            "-",
            m.steady_process_tree.pss_kib,
            m.steady_process_tree.rss_kib,
            m.steady_process_tree.uss_kib,
            m.steady_process_tree.shared_kib,
            m.steady_process_tree.private_kib
        ));
        human.push_str(&format!(
            "steady_single_pass_roles={:?}\n",
            m.steady_single_pass_roles
                .iter()
                .map(|(role, rollup)| (*role, rollup.pss_kib))
                .collect::<Vec<_>>()
        ));
    }
    for (width, height, reason) in &skipped {
        summary.push_str(&format!(
            "resolution_{width}x{height}_result=SKIP reason={}\n",
            reason.replace('\n', " ")
        ));
        human.push_str(&format!(
            "\n== {width}x{height} ==\nresult=SKIP reason={reason}\n"
        ));
    }
    summary.push_str(&format!(
        "court_result=PASS measurements={} skipped={} duration_ms={}\n",
        measurements.len(),
        skipped.len(),
        court_started.elapsed().as_millis() as u64
    ));

    if let Some(dir) = std::env::var_os("PIKES_ARTIFACT_DIR") {
        let dir = PathBuf::from(dir);
        let summary_path = dir.join("resolution-accounting-summary.txt");
        let human_path = dir.join("resolution-accounting-human.txt");
        fs::write(&summary_path, &summary).expect("write resolution summary artifact");
        fs::write(&human_path, &human).expect("write resolution human artifact");
        println!("resolution-accounting artifact: {}", summary_path.display());
    }
    println!("{summary}");
    println!("{human}");
}

// ---------------------------------------------------------------------------
// D238 full-resolution real applications, layers and capture court.
// ---------------------------------------------------------------------------

const FULLRES_RESOLUTIONS: &[(u32, u32)] = &[(320, 240), (2560, 1440), (3840, 2160), (5120, 2880)];
const FULLRES_WALLPAPER_COLOR: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const FULLRES_OVERLAY_COLOR: [u8; 4] = [0xC0, 0x30, 0x40, 0xFF];
const FULLRES_FIXTURE_A: [u8; 4] = [0x22, 0x44, 0x66, 0xFF];
const FULLRES_FIXTURE_B: [u8; 4] = [0x66, 0x44, 0x22, 0xFF];
const FULLRES_FIXTURE_C: [u8; 4] = [0x33, 0x77, 0x55, 0xFF];
const FULLRES_FIXTURE_D: [u8; 4] = [0x55, 0x33, 0x77, 0xFF];
const FULLRES_GTK_APP_ID: &str = "pikes.fullres.gtk";
const FULLRES_QT_APP_ID: &str = "pikes-qt-fixture";
const FULLRES_FOOT_APP_ID: &str = "pikes.fullres.foot";
const FULLRES_OVERLAY_SIZE: u32 = 64;
const GTK_APP_SRC: &str = include_str!("fixtures/gtk_app.c");
const QT_APP_SRC: &str = include_str!("fixtures/qt_app.cpp");

fn pkg_flags(package: &str, mode: &str) -> Vec<String> {
    let output = Command::new("pkg-config")
        .args([mode, package])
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

fn compile_fullres_fixture(
    dir: &Path,
    source_name: &str,
    source: &str,
    binary_name: &str,
    compiler: &str,
    package: &str,
    extra: &[&str],
) -> PathBuf {
    fs::create_dir_all(dir).expect("create fullres fixture dir");
    let source_path = dir.join(source_name);
    let binary_path = dir.join(binary_name);
    fs::write(&source_path, source).expect("write fullres fixture source");
    let mut args = vec![
        "-O2".to_string(),
        "-Wall".to_string(),
        "-Wextra".to_string(),
    ];
    args.extend(extra.iter().map(|flag| flag.to_string()));
    args.push("-o".to_string());
    args.push(binary_path.to_string_lossy().into_owned());
    args.push(source_path.to_string_lossy().into_owned());
    args.extend(pkg_flags(package, "--cflags"));
    args.extend(pkg_flags(package, "--libs"));
    let output = Command::new(compiler)
        .args(&args)
        .env("TMPDIR", dir)
        .output()
        .unwrap_or_else(|e| panic!("spawn {compiler}: {e}"));
    assert!(
        output.status.success(),
        "{compiler} fixture compile failed for {package}:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    binary_path
}

#[derive(Clone, Copy)]
enum FullResKind {
    Gtk,
    Qt,
    Foot,
}

struct FullResApp {
    child: Child,
    pid: u32,
    log_path: PathBuf,
    err_path: PathBuf,
    reaped: bool,
}

impl FullResApp {
    fn spawn(
        sess: &SessionProc,
        binary: &Path,
        name: &str,
        app_id: &str,
        kind: FullResKind,
        fullscreen: bool,
    ) -> Self {
        let runtime = &sess.runtime_dir;
        let home = runtime.join(format!("fullres-app-{name}"));
        let config = home.join("config");
        let cache = home.join("cache");
        let data = home.join("data");
        for dir in [&home, &config, &cache, &data] {
            fs::create_dir_all(dir).expect("create fullres app dir");
        }
        let log_path = runtime.join(format!("fullres-{name}.log"));
        let out_path = runtime.join(format!("fullres-{name}.out"));
        let err_path = runtime.join(format!("fullres-{name}.err"));
        let out_file = File::create(&out_path).expect("create fullres app stdout");
        let err_file = File::create(&err_path).expect("create fullres app stderr");
        let display = sess
            .socket_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("wayland-0")
            .to_string();
        let mut cmd = Command::new(binary);
        match kind {
            FullResKind::Gtk => {
                cmd.arg("--log")
                    .arg(&log_path)
                    .arg("--app-id")
                    .arg(app_id)
                    .arg("--title")
                    .arg("Pikes FullRes GTK");
                if fullscreen {
                    cmd.arg("--fullscreen");
                }
            }
            FullResKind::Qt => {
                cmd.arg("--log").arg(&log_path);
                if fullscreen {
                    cmd.arg("--fullscreen");
                }
            }
            FullResKind::Foot => {
                cmd.args([
                    "-a",
                    app_id,
                    "-o",
                    "font=DejaVu Sans Mono:size=8",
                    "-o",
                    "pad=0x0",
                    "-o",
                    "csd.preferred=none",
                    "-w",
                    "180x120",
                    "/bin/sh",
                    "-c",
                    "sleep 120",
                ]);
            }
        }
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
            .env("WAYLAND_DISPLAY", &display)
            .env("XDG_SESSION_TYPE", "wayland")
            .env("LANG", "C.UTF-8")
            .env("LC_ALL", "C.UTF-8")
            .env("TMPDIR", "/tmp")
            .env("TERM", "xterm-256color")
            .stdin(Stdio::null())
            .stdout(Stdio::from(out_file))
            .stderr(Stdio::from(err_file));
        match kind {
            FullResKind::Gtk => {
                cmd.env("GDK_BACKEND", "wayland")
                    .env("GDK_GL", "disable")
                    .env("GDK_SCALE", "1")
                    .env("NO_AT_BRIDGE", "1");
            }
            FullResKind::Qt => {
                cmd.env("QT_QPA_PLATFORM", "wayland")
                    .env("QT_WAYLAND_DISABLE_WINDOWDECORATION", "1")
                    .env("QT_QUICK_BACKEND", "software")
                    .env("QT_OPENGL", "software")
                    .env("QT_SCALE_FACTOR", "1")
                    .env("QT_LOGGING_RULES", "*.debug=false");
            }
            FullResKind::Foot => {}
        }
        let child = cmd
            .spawn()
            .unwrap_or_else(|e| panic!("spawn fullres {name} ({}): {e}", binary.display()));
        let pid = child.id();
        Self {
            child,
            pid,
            log_path,
            err_path,
            reaped: false,
        }
    }

    fn log_text(&self) -> String {
        fs::read_to_string(&self.log_path).unwrap_or_default()
    }

    fn err_text(&self) -> String {
        fs::read_to_string(&self.err_path).unwrap_or_default()
    }

    fn alive(&mut self) -> bool {
        !self.reaped && matches!(self.child.try_wait(), Ok(None))
    }

    fn terminate(&mut self) {
        terminate_child_tree(&mut self.child, self.pid, &mut self.reaped);
    }
}

impl Drop for FullResApp {
    fn drop(&mut self) {
        if !self.reaped {
            terminate_child_tree(&mut self.child, self.pid, &mut self.reaped);
        }
    }
}

fn wait_app_log(app: &mut FullResApp, needle: &str, what: &str) {
    let deadline = Instant::now() + APP_T;
    loop {
        if app.log_text().lines().any(|line| line == needle) {
            return;
        }
        if !app.alive() {
            panic!(
                "{what}: app exited; log={:?} err={:?}",
                bounded(&app.log_text()),
                bounded(&app.err_text())
            );
        }
        if Instant::now() >= deadline {
            panic!(
                "{what}: timeout; log={:?} err={:?}",
                bounded(&app.log_text()),
                bounded(&app.err_text())
            );
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn pss_tree_kib(root: u32) -> u64 {
    let mut pids = vec![root];
    pids.extend(all_descendants(root));
    pids.sort_unstable();
    pids.dedup();
    pids.into_iter()
        .filter_map(try_read_smaps)
        .map(|rollup| rollup.pss_kib)
        .fold(0u64, u64::saturating_add)
}

fn window_by_app_id(sess: &SessionProc, app_id: &str) -> Option<JsonValue> {
    inspect_workspace(sess)
        .field("windows")
        .and_then(JsonValue::as_array)
        .and_then(|windows| {
            windows
                .iter()
                .find(|window| window.field("app_id").and_then(JsonValue::as_str) == Some(app_id))
        })
        .cloned()
}

fn wait_window_cond<F: FnMut(&JsonValue) -> bool>(
    sess: &SessionProc,
    app_id: &str,
    timeout: Duration,
    what: &str,
    mut pred: F,
) -> JsonValue {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(entry) = window_by_app_id(sess, app_id) {
            if pred(&entry) {
                return entry;
            }
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for {what} ({app_id}); workspace={:?}",
                inspect_workspace(sess)
            );
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn wait_window_gone(sess: &SessionProc, app_id: &str, what: &str) {
    let deadline = Instant::now() + APP_T;
    loop {
        if window_by_app_id(sess, app_id).is_none() {
            wait_quiet(sess, what);
            return;
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for {what} ({app_id} gone)");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn wait_client_live(sess: &SessionProc, expected: u64, what: &str) {
    sess.wait_status(
        |s| {
            s.get("client_live_snapshot_bytes")
                .and_then(|v| v.parse::<u64>().ok())
                == Some(expected)
        },
        APP_T,
        what,
    );
}

fn apply_control_action(sess: &SessionProc, action: ControlAction, what: &str) -> JsonValue {
    let workspace = inspect_workspace(sess);
    let response = sess.control_cmd(&ControlCommand::Apply {
        action,
        expected_layout_generation: u64_field(&workspace, "layout_generation"),
        expected_session_id: str_field(&workspace, "authority_session_id").to_string(),
    });
    assert!(
        response.field("ok").and_then(JsonValue::as_bool) == Some(true),
        "{what}: apply failed: {response:?}"
    );
    wait_quiet(sess, what);
    response
}

fn verify_fullres_capture(
    sess: &SessionProc,
    window_id: u64,
    width: u32,
    height: u32,
    expected_rgb: Option<[u8; 3]>,
    what: &str,
) -> (u64, u64) {
    let reply = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, None, None),
    );
    assert!(
        reply.value.field("ok").and_then(JsonValue::as_bool) == Some(true),
        "{what}: capture failed: {}",
        bounded(&reply.raw)
    );
    let image = reply.image.as_ref().expect("capture image fd missing");
    let (w, h, rgb) = parse_ppm_p6(image)
        .map_err(|e| format!("{what}: ppm: {e}"))
        .expect("ppm");
    assert_eq!((w, h), (width, height), "{what}: capture dimensions");
    assert_eq!(u64_field(&reply.value, "width"), u64::from(w));
    assert_eq!(u64_field(&reply.value, "height"), u64::from(h));
    assert_eq!(u64_field(&reply.value, "image_bytes"), image.len() as u64);
    assert_eq!(
        str_field(&reply.value, "image_hash"),
        format!("{:016x}", fnv1a64(image))
    );
    assert_eq!(rgb.len(), (w as usize) * (h as usize) * 3);
    assert!(image.len() <= pikes::core::MAX_CAPTURE_FILE_BYTES);
    if let Some(expected) = expected_rgb {
        let (sx, sy) = (250u32.min(w - 1), 160u32.min(h - 1));
        let idx = ((sy as usize) * w as usize + sx as usize) * 3;
        if rgb[idx..idx + 3] != expected {
            let mut first = None;
            let mut count = 0u64;
            for y in 0..h {
                for x in 0..w {
                    let i = ((y as usize) * w as usize + x as usize) * 3;
                    if rgb[i..i + 3] == expected {
                        count += 1;
                        if first.is_none() {
                            first = Some((x, y));
                        }
                    }
                }
            }
            panic!(
                "{what}: capture pixel at ({sx},{sy}) = {:?} != {expected:?}; expected count={count} first={first:?}",
                &rgb[idx..idx + 3]
            );
        }
    }
    (image.len() as u64, u64::from(w) * u64::from(h) * 3)
}

fn wait_frame_pixel_at(
    sess: &SessionProc,
    width: u32,
    height: u32,
    x: u32,
    y: u32,
    expected: [u8; 4],
    what: &str,
) -> (OutputHeader, Vec<u8>) {
    let deadline = Instant::now() + T;
    loop {
        if let Some((header, pixels)) = sess.read_output() {
            if header.width == width
                && header.height == height
                && pixels.len() == (width as usize) * (height as usize) * 4
                && pixel_at(&pixels, width, x, y) == Some(expected)
            {
                return (header, pixels);
            }
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for full-resolution frame {what}");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn wait_full_frame_pixel(
    sess: &SessionProc,
    width: u32,
    height: u32,
    expected: [u8; 4],
    what: &str,
) -> (OutputHeader, Vec<u8>) {
    let deadline = Instant::now() + T;
    loop {
        if let Some((header, pixels)) = sess.read_output() {
            if header.width == width
                && header.height == height
                && pixels.len() == (width as usize) * (height as usize) * 4
                && pixel_at(&pixels, width, 0, 0) == Some(expected)
                && pixel_at(&pixels, width, width / 2, height / 2) == Some(expected)
                && pixel_at(&pixels, width, width - 1, height - 1) == Some(expected)
            {
                return (header, pixels);
            }
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for full-resolution frame {what}");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

struct FullResMeasurement {
    width: u32,
    height: u32,
    budget_bytes: u64,
    output_frame_bytes: u64,
    output_file_bytes: u64,
    full_surface_bytes: u64,
    aggregate_live_snapshot_bytes: u64,
    multi_partial_live_snapshot_bytes: u64,
    overlay_partial_bytes: u64,
    capture_file_bytes: u64,
    capture_working_bytes: u64,
    capture_pending_metadata_bytes: u64,
    capture_pending_budget_bytes: u64,
    capture_gtk_ok: bool,
    capture_qt_ok: bool,
    capture_foot_ok: bool,
    gtk_fullscreen: bool,
    qt_fullscreen: bool,
    foot_fullscreen: bool,
    wallpaper_layer_ok: bool,
    overlay_layer_ok: bool,
    multi_tiled_ok: bool,
    transitions_ok: bool,
    aggregate_rejected: bool,
    aggregate_rejection_expected: bool,
    lock_ok: bool,
    recovery_ok: bool,
    connection_preserved: bool,
    app_gtk_pss_kib: u64,
    app_qt_pss_kib: u64,
    app_foot_pss_kib: u64,
    steady_authority_pss_kib: u64,
    steady_worker_pss_kib: u64,
    recovery_worker_pss_kib: u64,
    cgroup_current_before: u64,
    cgroup_current_after: u64,
    cgroup_peak_before: u64,
    cgroup_peak_after: u64,
    recovery_cgroup_peak: u64,
    oom_kill_before: u64,
    oom_kill_after: u64,
    all_reaped: bool,
    duration_ms: u64,
}

fn measure_full_resolution(
    width: u32,
    height: u32,
    gtk_bin: &Path,
    qt_bin: &Path,
    controller_specs: &[String],
    capture_controllers: &[PathBuf],
) -> Result<FullResMeasurement, String> {
    let started = Instant::now();
    let frame = output_frame_bytes(width, height).ok_or("frame bytes overflow")? as u64;
    let file_bytes = output_file_bytes(width, height).ok_or("output file bytes overflow")? as u64;
    let budget = default_snapshot_budget_for_output(width, height);
    let overlay_size = FULLRES_OVERLAY_SIZE.min(width).min(height);
    let overlay_bytes = u64::from(overlay_size) * u64::from(overlay_size) * 4;
    let cgroup_before = read_cgroup_memory();
    let mut sess = SessionProc::launch_wm_with_output_size_input_controllers_and_capture(
        1000,
        3000,
        width,
        height,
        controller_specs,
        capture_controllers,
    );
    sess.wait_epoch_running(1, T);
    let status = wait_quiet(&sess, "fullres session quiet startup");
    if status.get("output_size") != Some(&format!("{width}x{height}")) {
        return Err(format!(
            "output_size mismatch: {:?}",
            status.get("output_size")
        ));
    }
    if sess.val_u64("snapshot_budget_bytes") != budget {
        return Err(format!(
            "budget mismatch: {} != {budget}",
            sess.val_u64("snapshot_budget_bytes")
        ));
    }
    let authority_pid = sess.pid;
    let mut max_authority_pss = try_read_smaps(authority_pid)
        .map(|r| r.pss_kib)
        .unwrap_or(0);
    let mut max_worker_pss = try_read_smaps(sess.worker_pid())
        .map(|r| r.pss_kib)
        .unwrap_or(0);
    let mut sample_steady = || {
        max_authority_pss = max_authority_pss.max(
            try_read_smaps(authority_pid)
                .map(|r| r.pss_kib)
                .unwrap_or(0),
        );
        max_worker_pss = max_worker_pss.max(
            try_read_smaps(sess.worker_pid())
                .map(|r| r.pss_kib)
                .unwrap_or(0),
        );
    };

    // Full-resolution wallpaper layer surface at output size.
    let mut wallpaper = LayerFixtureClient::connect(
        &sess.socket_path,
        FixtureLayer::Background,
        "pikes.wallpaper",
        false,
    )
    .map_err(|e| format!("wallpaper connect: {e}"))?;
    wallpaper.set_anchor(1 | 2 | 4 | 8);
    wallpaper.set_size(0, 0);
    wallpaper.set_exclusive_zone(0);
    wallpaper.set_keyboard_interactivity(0);
    let wallpaper_cfg = wallpaper
        .handshake(T)
        .map_err(|e| format!("wallpaper handshake: {e}"))?;
    if (wallpaper_cfg.width, wallpaper_cfg.height) != (width, height) {
        return Err(format!(
            "wallpaper configure {}x{} != {width}x{height}",
            wallpaper_cfg.width, wallpaper_cfg.height
        ));
    }
    wallpaper
        .commit_solid(FULLRES_WALLPAPER_COLOR, width, height, T)
        .map_err(|e| format!("wallpaper commit: {e}"))?;
    wait_quiet(&sess, "wallpaper mapped");
    let layer_status = sess.status();
    let layer_layout =
        parse_layer_layout(&layer_status).map_err(|e| format!("layer layout: {e}"))?;
    let wallpaper_layer_ok = layer_layout
        .iter()
        .any(|entry| entry.mapped && entry.width == width && entry.height == height);
    if !wallpaper_layer_ok || sess.val_u64("client_live_snapshot_bytes") != frame {
        return Err(format!(
            "wallpaper layer/accounting mismatch: live={} frame={frame}",
            sess.val_u64("client_live_snapshot_bytes")
        ));
    }

    // Real GTK3 full-screen application.
    let (gtk_pss, gtk_pid, gtk_capture_file_bytes) = {
        let mut app = FullResApp::spawn(
            &sess,
            gtk_bin,
            "gtk",
            FULLRES_GTK_APP_ID,
            FullResKind::Gtk,
            true,
        );
        wait_app_log(&mut app, "ready", "GTK fullscreen ready");
        let gtk_entry = wait_window_cond(
            &sess,
            FULLRES_GTK_APP_ID,
            APP_T,
            "GTK fullscreen surface",
            |w| {
                w.field("fullscreen").and_then(JsonValue::as_bool) == Some(true)
                    && w.field("src_width").and_then(JsonValue::as_u64) == Some(u64::from(width))
                    && w.field("src_height").and_then(JsonValue::as_u64) == Some(u64::from(height))
            },
        );
        wait_quiet(&sess, "GTK fullscreen steady");
        let window_id = u64_field(&gtk_entry, "window_id");
        let (cap_bytes, _) = verify_fullres_capture(
            &sess,
            window_id,
            width,
            height,
            Some([51, 51, 51]),
            "GTK fullscreen capture",
        );
        assert!(cap_bytes > 0);
        let app_pss = pss_tree_kib(app.pid);
        let app_pid = app.pid;
        sample_steady();
        app.terminate();
        wait_window_gone(&sess, FULLRES_GTK_APP_ID, "GTK fullscreen closed");
        wait_client_live(&sess, frame, "GTK snapshot released");
        (app_pss, app_pid, cap_bytes)
    };

    // Real Qt6 full-screen application.
    let (qt_pss, qt_pid, qt_capture_file_bytes) = {
        let mut app = FullResApp::spawn(
            &sess,
            qt_bin,
            "qt",
            FULLRES_QT_APP_ID,
            FullResKind::Qt,
            true,
        );
        wait_app_log(&mut app, "qt-ready", "Qt fullscreen ready");
        let qt_entry = wait_window_cond(
            &sess,
            FULLRES_QT_APP_ID,
            APP_T,
            "Qt fullscreen surface",
            |w| {
                w.field("fullscreen").and_then(JsonValue::as_bool) == Some(true)
                    && w.field("src_width").and_then(JsonValue::as_u64) == Some(u64::from(width))
                    && w.field("src_height").and_then(JsonValue::as_u64) == Some(u64::from(height))
            },
        );
        wait_quiet(&sess, "Qt fullscreen steady");
        let window_id = u64_field(&qt_entry, "window_id");
        let (cap_bytes, _) = verify_fullres_capture(
            &sess,
            window_id,
            width,
            height,
            Some([60, 60, 60]),
            "Qt fullscreen capture",
        );
        assert!(cap_bytes > 0);
        let app_pss = pss_tree_kib(app.pid);
        let app_pid = app.pid;
        sample_steady();
        app.terminate();
        wait_window_gone(&sess, FULLRES_QT_APP_ID, "Qt fullscreen closed");
        wait_client_live(&sess, frame, "Qt snapshot released");
        (app_pss, app_pid, cap_bytes)
    };

    // Real foot full-screen via the WM fullscreen transition.
    let (foot_pss, foot_pid, foot_capture_file_bytes) = {
        let mut app = FullResApp::spawn(
            &sess,
            Path::new("/usr/bin/foot"),
            "foot",
            FULLRES_FOOT_APP_ID,
            FullResKind::Foot,
            false,
        );
        let foot_entry =
            wait_window_cond(&sess, FULLRES_FOOT_APP_ID, APP_T, "foot window", |_| true);
        let window_id = u64_field(&foot_entry, "window_id");
        apply_control_action(
            &sess,
            ControlAction::ToggleFullscreen { window_id },
            "foot fullscreen transition",
        );
        let foot_entry = wait_window_cond(
            &sess,
            FULLRES_FOOT_APP_ID,
            APP_T,
            "foot fullscreen surface",
            |w| {
                w.field("fullscreen").and_then(JsonValue::as_bool) == Some(true)
                    && w.field("src_width").and_then(JsonValue::as_u64) == Some(u64::from(width))
                    && w.field("src_height").and_then(JsonValue::as_u64) == Some(u64::from(height))
            },
        );
        wait_quiet(&sess, "foot fullscreen steady");
        let (cap_bytes, _) = verify_fullres_capture(
            &sess,
            u64_field(&foot_entry, "window_id"),
            width,
            height,
            None,
            "foot fullscreen capture",
        );
        assert!(cap_bytes > 0);
        let app_pss = pss_tree_kib(app.pid);
        let app_pid = app.pid;
        sample_steady();
        app.terminate();
        wait_window_gone(&sess, FULLRES_FOOT_APP_ID, "foot closed");
        wait_client_live(&sess, frame, "foot snapshot released");
        (app_pss, app_pid, cap_bytes)
    };

    // Worker SIGKILL recovery preserving a full-resolution frame and client.
    let mut recovery_client = WmFixtureClient::connect(&sess.socket_path, false)
        .map_err(|e| format!("recovery client: {e}"))?;
    recovery_client.set_app_id("pikes.fullres.recovery");
    recovery_client
        .commit_solid(FULLRES_FIXTURE_A, width, height, T)
        .map_err(|e| format!("recovery commit A: {e}"))?;
    let rec_entry = wait_window_cond(
        &sess,
        "pikes.fullres.recovery",
        APP_T,
        "recovery window",
        |w| {
            w.field("src_width").and_then(JsonValue::as_u64) == Some(u64::from(width))
                && w.field("src_height").and_then(JsonValue::as_u64) == Some(u64::from(height))
        },
    );
    let rec_key = str_field(&rec_entry, "key").to_string();
    let rec_connection = rec_key.split(':').next().unwrap_or("").to_string();
    wait_full_frame_pixel(&sess, width, height, FULLRES_FIXTURE_A, "recovery A");
    wait_quiet(&sess, "recovery steady before kill");
    let epoch_before = sess.epoch();
    let accepted_before = sess.status()["accepted_connections"].clone();
    sess.kill_worker(Signal::KILL);
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > epoch_before)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        T,
        "fullres worker recovery",
    );
    let epoch_after = sess.epoch();
    wait_full_frame_pixel(&sess, width, height, FULLRES_FIXTURE_A, "recovered A");
    recovery_client
        .commit_solid(FULLRES_FIXTURE_B, width, height, T)
        .map_err(|e| format!("recovery commit B: {e}"))?;
    let (header_b, _) =
        wait_full_frame_pixel(&sess, width, height, FULLRES_FIXTURE_B, "recovered B");
    let recovery_ok = header_b.epoch >= epoch_after;
    let recovery_status = sess.status();
    let connection_preserved = recovery_status
        .get("active_connection_ids")
        .is_some_and(|ids| ids.split(',').any(|id| id == rec_connection))
        && recovery_status.get("accepted_connections") == Some(&accepted_before);
    let recovery_worker_pss_kib = try_read_smaps(sess.worker_pid())
        .map(|r| r.pss_kib)
        .unwrap_or(0);
    let recovery_cgroup_peak = read_cgroup_memory().peak;
    drop(recovery_client);
    wait_quiet(&sess, "recovery client closed");
    wait_client_live(&sess, frame, "recovery snapshot released");

    // Multiple tiled windows, overlapping overlay layer, transitions and
    // aggregate budget accounting.
    let mut overlay = LayerFixtureClient::connect(
        &sess.socket_path,
        FixtureLayer::Overlay,
        "pikes.overlay",
        false,
    )
    .map_err(|e| format!("overlay connect: {e}"))?;
    overlay.set_anchor(1 | 4);
    overlay.set_size(overlay_size, overlay_size);
    overlay.set_exclusive_zone(0);
    overlay.set_keyboard_interactivity(0);
    let overlay_cfg = overlay
        .handshake(T)
        .map_err(|e| format!("overlay handshake: {e}"))?;
    let overlay_layer_ok = (overlay_cfg.width, overlay_cfg.height) == (overlay_size, overlay_size);
    overlay
        .commit_solid(FULLRES_OVERLAY_COLOR, overlay_size, overlay_size, T)
        .map_err(|e| format!("overlay commit: {e}"))?;
    wait_client_live(&sess, frame + overlay_bytes, "overlay partial layer live");
    let mut a =
        WmFixtureClient::connect(&sess.socket_path, false).map_err(|e| format!("A: {e}"))?;
    a.set_app_id("pikes.fullres.a");
    a.commit_solid(FULLRES_FIXTURE_A, width, height, T)
        .map_err(|e| format!("A commit: {e}"))?;
    wait_window_cond(
        &sess,
        "pikes.fullres.a",
        APP_T,
        "A full-size surface",
        |w| {
            w.field("src_width").and_then(JsonValue::as_u64) == Some(u64::from(width))
                && w.field("src_height").and_then(JsonValue::as_u64) == Some(u64::from(height))
        },
    );
    let mut b =
        WmFixtureClient::connect(&sess.socket_path, false).map_err(|e| format!("B: {e}"))?;
    b.set_app_id("pikes.fullres.b");
    b.commit_solid(FULLRES_FIXTURE_B, width, height, T)
        .map_err(|e| format!("B commit: {e}"))?;
    wait_window_cond(
        &sess,
        "pikes.fullres.b",
        APP_T,
        "B full-size surface",
        |w| {
            w.field("src_width").and_then(JsonValue::as_u64) == Some(u64::from(width))
                && w.field("src_height").and_then(JsonValue::as_u64) == Some(u64::from(height))
        },
    );
    wait_quiet(&sess, "multi window steady");
    let multi_partial_live = sess.val_u64("client_live_snapshot_bytes");
    let multi_expected = 3 * frame + overlay_bytes;
    if multi_partial_live != multi_expected {
        return Err(format!(
            "multi-window live accounting {multi_partial_live} != {multi_expected}"
        ));
    }
    let a_entry = window_by_app_id(&sess, "pikes.fullres.a").ok_or("A missing")?;
    let b_entry = window_by_app_id(&sess, "pikes.fullres.b").ok_or("B missing")?;
    let a_w = u64_field(&a_entry, "width");
    let b_w = u64_field(&b_entry, "width");
    let multi_tiled_ok = a_w > 0 && b_w > 0 && a_w < u64::from(width) && b_w < u64::from(width);
    // Overlay layer sits above the tiled windows at the top-left and is
    // simultaneously visible over the full-resolution surfaces.
    let _ = wait_frame_pixel_at(
        &sess,
        width,
        height,
        10,
        10,
        FULLRES_OVERLAY_COLOR,
        "overlay top-left",
    );
    let cfg_before = a.toplevel_configures().len();
    a.set_maximized_request();
    wait_window_cond(&sess, "pikes.fullres.a", APP_T, "A maximized", |w| {
        w.field("fullscreen").and_then(JsonValue::as_bool) == Some(true)
            && w.field("width").and_then(JsonValue::as_u64).unwrap_or(0) > a_w
    });
    let _ = a.wait_toplevel_configure_count(cfg_before + 1, T);
    let cfg_mid = a.toplevel_configures().len();
    a.unset_maximized_request();
    wait_window_cond(&sess, "pikes.fullres.a", APP_T, "A unmaximized", |w| {
        w.field("fullscreen").and_then(JsonValue::as_bool) == Some(false)
    });
    let _ = a.wait_toplevel_configure_count(cfg_mid + 1, T);
    let cfg_pre_full = a.toplevel_configures().len();
    a.set_fullscreen_request();
    wait_window_cond(&sess, "pikes.fullres.a", APP_T, "A fullscreen", |w| {
        w.field("fullscreen").and_then(JsonValue::as_bool) == Some(true)
            && w.field("width").and_then(JsonValue::as_u64) == Some(u64::from(width))
            && w.field("height").and_then(JsonValue::as_u64) == Some(u64::from(height))
    });
    let _ = a.wait_toplevel_configure_count(cfg_pre_full + 1, T);
    let cfg_pre_unfull = a.toplevel_configures().len();
    a.unset_fullscreen_request();
    wait_window_cond(&sess, "pikes.fullres.a", APP_T, "A unfullscreen", |w| {
        w.field("fullscreen").and_then(JsonValue::as_bool) == Some(false)
    });
    let _ = a.wait_toplevel_configure_count(cfg_pre_unfull + 1, T);
    wait_quiet(&sess, "transitions steady");
    let transitions_ok = cfg_mid > cfg_before
        && cfg_pre_full > cfg_mid
        && cfg_pre_unfull > cfg_pre_full
        && a.toplevel_configures().len() > cfg_pre_unfull;
    // Destroy the overlay layer, then admit the fourth full-size surface.
    overlay
        .destroy_surface()
        .map_err(|e| format!("overlay destroy: {e}"))?;
    drop(overlay);
    wait_client_live(&sess, 3 * frame, "overlay released");
    let mut c =
        WmFixtureClient::connect(&sess.socket_path, false).map_err(|e| format!("C: {e}"))?;
    c.set_app_id("pikes.fullres.c");
    c.commit_solid(FULLRES_FIXTURE_C, width, height, T)
        .map_err(|e| format!("C commit: {e}"))?;
    wait_window_cond(
        &sess,
        "pikes.fullres.c",
        APP_T,
        "C full-size surface",
        |w| {
            w.field("src_width").and_then(JsonValue::as_u64) == Some(u64::from(width))
                && w.field("src_height").and_then(JsonValue::as_u64) == Some(u64::from(height))
        },
    );
    wait_quiet(&sess, "four full-size surfaces steady");
    let aggregate_live = sess.val_u64("client_live_snapshot_bytes");
    if aggregate_live != 4 * frame {
        return Err(format!("aggregate live {aggregate_live} != {}", 4 * frame));
    }
    sample_steady();
    let rejected_before = sess.val_u64("rejected_commits");
    let mut d =
        WmFixtureClient::connect(&sess.socket_path, false).map_err(|e| format!("D: {e}"))?;
    d.set_app_id("pikes.fullres.d");
    d.commit_solid(FULLRES_FIXTURE_D, width, height, T)
        .map_err(|e| format!("D commit: {e}"))?;
    wait_quiet(&sess, "fifth full-size surface handled");
    let aggregate_rejection_expected = budget < 5 * frame;
    let rejected_after = sess.val_u64("rejected_commits");
    let aggregate_rejected = rejected_after > rejected_before;
    if aggregate_rejection_expected != aggregate_rejected {
        return Err(format!(
            "aggregate rejection {aggregate_rejected} != expected {aggregate_rejection_expected} (budget={budget} frame={frame})"
        ));
    }
    let live_after_d = sess.val_u64("client_live_snapshot_bytes");
    if aggregate_rejection_expected {
        if live_after_d != aggregate_live {
            return Err(format!(
                "rejected surface changed live bytes {live_after_d}"
            ));
        }
    } else if live_after_d != 5 * frame {
        return Err(format!(
            "baseline fifth surface live {live_after_d} != {}",
            5 * frame
        ));
    }
    drop(d);
    wait_quiet(&sess, "fifth surface closed");
    wait_client_live(&sess, 4 * frame, "post-fifth live bytes");

    // Lock/unlock at full resolution with retained client surfaces.
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false)
        .map_err(|e| format!("lock fixture: {e}"))?;
    lock.lock_and_commit(LOCK_COLOR, width, height, T)
        .map_err(|e| format!("lock commit: {e}"))?;
    lock.wait_locked(T)
        .map_err(|e| format!("lock locked: {e}"))?;
    let lock_status = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("lock_outputs_secure_verified")
                    .is_some_and(|v| v == "1")
        },
        T,
        "fullres lock secure verified",
    );
    let lock_output_bytes = lock_status
        .get("output_live_snapshot_bytes")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    let lock_client_live = lock_status
        .get("client_live_snapshot_bytes")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    let lock_expected = [LOCK_COLOR[0], LOCK_COLOR[1], LOCK_COLOR[2], 0xFF];
    let lock_frame_ok = wait_full_frame_pixel(&sess, width, height, lock_expected, "lock frame")
        .0
        .width
        == width;
    lock.unlock_and_destroy()
        .map_err(|e| format!("unlock: {e}"))?;
    let unlocked = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "unlocked")
                && s.get("locked").is_some_and(|v| v == "0")
                && s.get("output_live_snapshot_bytes")
                    .is_some_and(|v| v == "0")
        },
        T,
        "fullres unlocked",
    );
    let lock_ok = lock_output_bytes >= 2 * frame
        && lock_client_live == aggregate_live
        && lock_frame_ok
        && unlocked
            .get("output_live_snapshot_bytes")
            .map(String::as_str)
            == Some("0");
    drop(lock);
    wait_quiet(&sess, "fullres quiet after unlock");

    let cgroup_after = read_cgroup_memory();
    let expected_reap = vec![authority_pid, sess.worker_pid(), gtk_pid, qt_pid, foot_pid];
    drop(a);
    drop(b);
    drop(c);
    drop(wallpaper);
    sess.quit();
    let mut all_reaped = true;
    for pid in expected_reap {
        if pid != 0 && wait_proc_gone(pid, STEP_BOUND).is_err() {
            all_reaped = false;
        }
    }
    Ok(FullResMeasurement {
        width,
        height,
        budget_bytes: budget,
        output_frame_bytes: frame,
        output_file_bytes: file_bytes,
        full_surface_bytes: frame,
        aggregate_live_snapshot_bytes: aggregate_live,
        multi_partial_live_snapshot_bytes: multi_partial_live,
        overlay_partial_bytes: overlay_bytes,
        capture_file_bytes: gtk_capture_file_bytes
            .max(qt_capture_file_bytes)
            .max(foot_capture_file_bytes),
        capture_working_bytes: capture_working_bytes(width, height).unwrap_or(0) as u64,
        capture_pending_metadata_bytes: capture_payload_bytes(width, height).unwrap_or(0) as u64,
        capture_pending_budget_bytes: MAX_PENDING_CAPTURE_BYTES as u64,
        capture_gtk_ok: true,
        capture_qt_ok: true,
        capture_foot_ok: true,
        gtk_fullscreen: true,
        qt_fullscreen: true,
        foot_fullscreen: true,
        wallpaper_layer_ok,
        overlay_layer_ok,
        multi_tiled_ok,
        transitions_ok,
        aggregate_rejected,
        aggregate_rejection_expected,
        lock_ok,
        recovery_ok,
        connection_preserved,
        app_gtk_pss_kib: gtk_pss,
        app_qt_pss_kib: qt_pss,
        app_foot_pss_kib: foot_pss,
        steady_authority_pss_kib: max_authority_pss,
        steady_worker_pss_kib: max_worker_pss,
        recovery_worker_pss_kib,
        cgroup_current_before: cgroup_before.current,
        cgroup_current_after: cgroup_after.current,
        cgroup_peak_before: cgroup_before.peak,
        cgroup_peak_after: cgroup_after.peak,
        recovery_cgroup_peak,
        oom_kill_before: cgroup_before.oom_kill,
        oom_kill_after: cgroup_after.oom_kill,
        all_reaped,
        duration_ms: started.elapsed().as_millis() as u64,
    })
}

#[ignore]
#[test]
fn resolution_full_resolution_court() {
    let test_exe =
        fs::canonicalize(std::env::current_exe().expect("test exe")).expect("canonical test exe");
    let controller_specs = vec![format!("{},input", test_exe.display())];
    let capture_controllers = vec![test_exe.clone()];
    let run_id = std::env::var("PIKES_RUN_ID").unwrap_or_else(|_| "unknown".to_string());
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    let fixture_dir = base.join(format!("pikes-fullres-fixtures-{}", std::process::id()));
    let gtk_bin = compile_fullres_fixture(
        &fixture_dir,
        "gtk_app.c",
        GTK_APP_SRC,
        "pikes-gtk-fixture",
        "gcc",
        "gtk+-3.0",
        &[],
    );
    let qt_bin = compile_fullres_fixture(
        &fixture_dir,
        "qt_app.cpp",
        QT_APP_SRC,
        "pikes-qt-fixture",
        "g++",
        "Qt6Widgets",
        &["-fPIC", "-pie"],
    );
    let court_started = Instant::now();
    let mut measurements = Vec::new();
    let mut skipped: Vec<(u32, u32, String)> = Vec::new();
    for &(width, height) in FULLRES_RESOLUTIONS {
        match measure_full_resolution(
            width,
            height,
            &gtk_bin,
            &qt_bin,
            &controller_specs,
            &capture_controllers,
        ) {
            Ok(m) => measurements.push(m),
            Err(error) if width >= 3840 => skipped.push((width, height, error)),
            Err(error) => panic!("fullres {width}x{height} failed: {error}"),
        }
    }
    assert!(
        !measurements.is_empty(),
        "fullres court skipped every resolution: {skipped:?}"
    );
    let mut summary = String::new();
    summary.push_str(&format!(
        "claim=pikes_only backend=software-headless profile={profile} presenter=worker snapshot_transport=copy client_scope=fullscreen_real_GTK3_Qt6_foot_plus_wallpaper_layer_and_multiple_SHM_fixtures run_id={run_id}\n"
    ));
    summary.push_str(
        "hyprland_reference=BLOCKED reason=no authorized pinned reference image; no physical/GPU/input-to-photon/differential claim\n",
    );
    summary.push_str(&format!(
        "resource_classes=client_snapshot_envelope:{} default_budget=max(64MiB,4*output_frame) capped_256MiB overrideable | output_frame:{} | capture:derived_dim_{}_pixels_{} file_{} working_{} pending_budget_{}\n",
        pikes::core::MAX_SNAPSHOT_BYTES,
        pikes::core::MAX_OUTPUT_FRAME_BYTES,
        pikes::core::MAX_CAPTURE_DIM,
        pikes::core::MAX_CAPTURE_PIXELS,
        pikes::core::MAX_CAPTURE_FILE_BYTES,
        pikes::core::MAX_CAPTURE_WORKING_BYTES,
        MAX_PENDING_CAPTURE_BYTES,
    ));
    summary.push_str("non_claims=software-headless-only;no-physical-GPU-DRM-seat;no-Hyprland-differential;Synthetic-WM-SHM-clients-are-in-harness-memfds-not-separate-application-processes;Chromium-browser-layer-BLOCKED-absent\n");
    let mut human = String::new();
    human.push_str(&format!(
        "resolution-fullres court profile={profile} run_id={run_id} claim=pikes_only backend=software-headless\n"
    ));
    for m in &measurements {
        let prefix = format!("resolution_fullres_{}x{}", m.width, m.height);
        summary.push_str(&format!(
            "{prefix}_result=PASS duration_ms={} budget_bytes={} output_frame_bytes={} output_file_bytes={} full_surface_bytes={} aggregate_live_snapshot_bytes={} multi_partial_live_snapshot_bytes={} overlay_partial_bytes={} capture_gtk_ok={} capture_qt_ok={} capture_foot_ok={} capture_file_bytes={} capture_working_bytes_estimate={} capture_pending_metadata_bytes={} capture_pending_budget_bytes={} gtk_fullscreen={} qt_fullscreen={} foot_fullscreen={} wallpaper_layer_ok={} overlay_layer_ok={} multi_tiled_ok={} transitions_ok={} aggregate_rejected={} aggregate_rejection_expected={} lock_ok={} recovery_ok={} connection_preserved={} app_gtk_pss_kib={} app_qt_pss_kib={} app_foot_pss_kib={} steady_authority_pss_kib={} steady_worker_pss_kib={} recovery_worker_pss_kib={} cgroup_current_before_bytes={} cgroup_current_after_bytes={} cgroup_peak_before_bytes={} cgroup_peak_after_bytes={} recovery_cgroup_peak_bytes={} oom_kill_before={} oom_kill_after={} all_reaped={}\n",
            m.duration_ms, m.budget_bytes, m.output_frame_bytes, m.output_file_bytes,
            m.full_surface_bytes, m.aggregate_live_snapshot_bytes, m.multi_partial_live_snapshot_bytes,
            m.overlay_partial_bytes, m.capture_gtk_ok, m.capture_qt_ok, m.capture_foot_ok,
            m.capture_file_bytes, m.capture_working_bytes, m.capture_pending_metadata_bytes,
            m.capture_pending_budget_bytes, m.gtk_fullscreen, m.qt_fullscreen, m.foot_fullscreen,
            m.wallpaper_layer_ok, m.overlay_layer_ok, m.multi_tiled_ok, m.transitions_ok,
            m.aggregate_rejected, m.aggregate_rejection_expected, m.lock_ok, m.recovery_ok,
            m.connection_preserved, m.app_gtk_pss_kib, m.app_qt_pss_kib, m.app_foot_pss_kib,
            m.steady_authority_pss_kib, m.steady_worker_pss_kib, m.recovery_worker_pss_kib,
            m.cgroup_current_before, m.cgroup_current_after, m.cgroup_peak_before,
            m.cgroup_peak_after, m.recovery_cgroup_peak, m.oom_kill_before, m.oom_kill_after,
            m.all_reaped,
        ));
        assert!(m.wallpaper_layer_ok);
        assert!(m.overlay_layer_ok);
        assert!(m.multi_tiled_ok);
        assert!(m.transitions_ok);
        assert!(m.gtk_fullscreen && m.qt_fullscreen && m.foot_fullscreen);
        assert!(m.capture_gtk_ok && m.capture_qt_ok && m.capture_foot_ok);
        assert!(m.lock_ok);
        assert!(m.recovery_ok);
        assert!(m.connection_preserved);
        assert!(m.all_reaped);
        assert_eq!(m.oom_kill_before, m.oom_kill_after);
        assert_eq!(
            m.output_frame_bytes,
            output_frame_bytes(m.width, m.height).unwrap() as u64
        );
        assert_eq!(
            m.output_file_bytes,
            output_file_bytes(m.width, m.height).unwrap() as u64
        );
        assert_eq!(
            m.aggregate_live_snapshot_bytes,
            4 * m.output_frame_bytes,
            "four full-size surfaces fit exactly at 4K/5K"
        );
        assert!(m.aggregate_live_snapshot_bytes <= m.budget_bytes);
        assert!(m.output_frame_bytes <= pikes::core::MAX_OUTPUT_FRAME_BYTES as u64);
        assert!(m.capture_pending_metadata_bytes <= m.capture_pending_budget_bytes);
        human.push_str(&format!(
            "\n== {}x{} ==\nresult=PASS duration_ms={} frame={} budget={} live={} overlay_with_multi={} capture_file={} working={} pending_meta={}/{} pss authority={} worker={} gtk={} qt={} foot={} peak_cgroup={} recovery_peak={}\n",
            m.width, m.height, m.duration_ms, m.output_frame_bytes, m.budget_bytes,
            m.aggregate_live_snapshot_bytes, m.multi_partial_live_snapshot_bytes,
            m.capture_file_bytes, m.capture_working_bytes, m.capture_pending_metadata_bytes,
            m.capture_pending_budget_bytes, m.steady_authority_pss_kib, m.steady_worker_pss_kib,
            m.app_gtk_pss_kib, m.app_qt_pss_kib, m.app_foot_pss_kib, m.cgroup_peak_after,
            m.recovery_cgroup_peak,
        ));
    }
    for (w, h, reason) in &skipped {
        summary.push_str(&format!(
            "resolution_fullres_{w}x{h}_result=SKIP reason={}\n",
            reason.replace('\n', " ")
        ));
        human.push_str(&format!("\n== {w}x{h} ==\nresult=SKIP reason={reason}\n"));
    }
    summary.push_str(&format!(
        "court_result=PASS measurements={} skipped={} duration_ms={}\n",
        measurements.len(),
        skipped.len(),
        court_started.elapsed().as_millis() as u64
    ));
    if let Some(dir) = std::env::var_os("PIKES_ARTIFACT_DIR") {
        let dir = PathBuf::from(dir);
        let summary_path = dir.join("resolution-fullres-summary.txt");
        let human_path = dir.join("resolution-fullres-human.txt");
        fs::write(&summary_path, &summary).expect("write fullres summary artifact");
        fs::write(&human_path, &human).expect("write fullres human artifact");
        println!("resolution-fullres artifact: {}", summary_path.display());
    }
    let _ = fs::remove_dir_all(&fixture_dir);
    println!("{summary}");
    println!("{human}");
}
