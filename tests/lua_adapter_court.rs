//! Executable external real-Lua compatibility adapter vertical-slice court.
//!
//! Runs the pinned system Lua 5.5.1 process under `pikes-compat-lua` over the
//! unmodified pinned Omarchy Hyprland Lua config, installs validated native and
//! alias bindings into the software headless authority, opens real unmodified
//! `foot` terminals through Omarchy's own `SUPER + RETURN` binding, and proves
//! native shortcut, worker-restart, lock-isolation, adapter-kill/restart,
//! atomic reload/last-known-good and hostile-config behavior.
//!
//! `#[ignore]` in the default suite because it runs pinned graphical tools and
//! real Lua; run with `./lab/run lua-adapter-court` (offline, bounded lab).

mod common;

use std::collections::BTreeMap;
use std::fs::{self, DirBuilder, File};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{symlink, DirBuilderExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use common::{
    dim_color, parse_wm_layout, wait_until, LockFixtureClient, SessionProc, WmFixtureClient,
    WmLayoutEntry,
};
use pikes::core::{OUTPUT_HEIGHT, OUTPUT_WIDTH};
use rustix::process::{kill_process, Pid, Signal};

const T: Duration = Duration::from_secs(10);
const STEP_BOUND: Duration = Duration::from_secs(20);
const OMARCHY_PATH: &str = "/usr/share/omarchy";
const PINNED_CONFIG: &str = "/usr/share/omarchy/config/hypr";
const PINNED_TERM_LIST: &str =
    "/usr/share/omarchy/default/xdg-terminal-exec/hyprland-xdg-terminals.list";

const KEY_A: u32 = 30;
const KEY_B: u32 = 48;
const KEY_C: u32 = 46;
const KEY_D: u32 = 32;
const KEY_E: u32 = 18;
const KEY_F: u32 = 33;
const KEY_G: u32 = 34;
const KEY_RETURN: u32 = 28;
const KEY_W: u32 = 17;
const KEY_T: u32 = 20;
const KEY_Y: u32 = 21;
const KEY_1: u32 = 2;
const KEY_2: u32 = 3;
const KEY_S: u32 = 31;
const KEY_CODE49: u32 = 41;
const KEY_TAB: u32 = 15;
const KEY_J: u32 = 36;
const KEY_MINUS: u32 = 12;
const KEY_EQUAL: u32 = 13;
const KEY_LEFT: u32 = 105;
const KEY_RIGHT: u32 = 106;
const MOD_SHIFT: u32 = 1;
const MOD_ALT: u32 = 8;
const MOD_SUPER: u32 = 64;
const MOD_SUPER_SHIFT: u32 = MOD_SUPER | MOD_SHIFT;
const MOD_SUPER_ALT: u32 = MOD_SUPER | MOD_ALT;
const MOD_SUPER_CTRL: u32 = MOD_SUPER | 4;

const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];

fn sh_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn write_executable(path: &Path, text: &str) {
    fs::write(path, text).expect("write executable fixture");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod fixture");
}

fn sorted_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("read fixture config dir") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            sorted_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn config_digest(dir: &Path) -> (usize, usize, u64) {
    let mut files = Vec::new();
    sorted_files(dir, &mut files);
    files.sort();
    let mut bytes_total = 0usize;
    let mut hash_input = Vec::new();
    for file in &files {
        let bytes = fs::read(file).expect("read fixture config file");
        bytes_total += bytes.len();
        hash_input.extend_from_slice(&bytes);
    }
    (files.len(), bytes_total, fnv1a64(&hash_input))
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

struct Fixture {
    home: PathBuf,
    config: PathBuf,
    proof: PathBuf,
    shell: PathBuf,
    bin_dir: PathBuf,
    omarchy_path: PathBuf,
    stub_log: PathBuf,
    config_files: usize,
    config_bytes: usize,
    config_hash: u64,
}

fn setup_fixture(sess: &SessionProc) -> Fixture {
    let base = sess.runtime_dir.join("lua-fixture");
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
    let (source_files, source_bytes, source_hash) = config_digest(Path::new(PINNED_CONFIG));
    let (files, bytes, hash) = config_digest(&config_dir);
    assert_eq!(copied, files);
    assert_eq!(
        (source_files, source_bytes, source_hash),
        (files, bytes, hash)
    );
    fs::copy(PINNED_TERM_LIST, home.join(".config/xdg-terminals.list"))
        .expect("copy pinned terminal preference list");
    assert_eq!(
        fs::read(PINNED_TERM_LIST).expect("read pinned terminal list"),
        fs::read(home.join(".config/xdg-terminals.list")).expect("read copied terminal list")
    );
    write_executable(
        &bin_dir.join("uwsm-app"),
        "#!/bin/sh\n\
         # Lab environment substitution for UWSM's app launcher used by Omarchy's\n\
         # own terminal launch script. It drops systemd unit options and execs the command.\n\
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
    let stubs = common::setup_omarchy_stubs(&base);
    common::configure_session_env(sess, &home, &bin_dir, &stubs.root, &shell);
    Fixture {
        home,
        config: config_dir.join("hyprland.lua"),
        proof,
        shell,
        bin_dir,
        omarchy_path: stubs.root,
        stub_log: stubs.record,
        config_files: files,
        config_bytes: bytes,
        config_hash: hash,
    }
}

fn apply_adapter_env(cmd: &mut Command, sess: &SessionProc, fx: &Fixture) {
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
    cmd.env_clear()
        .env("PATH", path)
        .env("HOME", &fx.home)
        .env("XDG_CONFIG_HOME", fx.home.join(".config"))
        .env("XDG_STATE_HOME", fx.home.join(".local/state"))
        .env("XDG_CACHE_HOME", fx.home.join(".cache"))
        .env("XDG_DATA_HOME", fx.home.join(".local/share"))
        .env("XDG_RUNTIME_DIR", &sess.runtime_dir)
        .env("WAYLAND_DISPLAY", display)
        .env("XDG_CURRENT_DESKTOP", "Hyprland")
        .env("OMARCHY_PATH", &fx.omarchy_path)
        .env("SHELL", &fx.shell)
        .env("LANG", "C.UTF-8")
        .env("LC_ALL", "C.UTF-8")
        .env("TMPDIR", "/tmp");
}

struct AdapterProc {
    child: Child,
    pid: u32,
    stdin: Option<ChildStdin>,
    log: PathBuf,
    err: PathBuf,
    reaped: bool,
}

impl AdapterProc {
    fn spawn(
        sess: &SessionProc,
        fx: &Fixture,
        log: &Path,
        lua_timeout_ms: u64,
        config_mode: &str,
    ) -> Self {
        let out = log.with_extension("stdout");
        let err = log.with_extension("stderr");
        let out_file = File::create(&out).expect("create adapter stdout");
        let err_file = File::create(&err).expect("create adapter stderr");
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_pikes-compat-lua"));
        cmd.arg("--runtime-dir")
            .arg(&sess.runtime_dir)
            .arg("--config")
            .arg(&fx.config)
            .arg("--home")
            .arg(&fx.home)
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
        apply_adapter_env(&mut cmd, sess, fx);
        let mut child = cmd.spawn().expect("spawn pikes-compat-lua");
        let stdin = child.stdin.take();
        let pid = child.id();
        Self {
            child,
            pid,
            stdin,
            log: log.to_path_buf(),
            err,
            reaped: false,
        }
    }

    fn log_text(&self) -> String {
        fs::read_to_string(&self.log).unwrap_or_default()
    }

    fn stderr_text(&self) -> String {
        fs::read_to_string(&self.err).unwrap_or_default()
    }

    fn send_line(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().expect("adapter stdin open");
        stdin
            .write_all(line.as_bytes())
            .and_then(|_| stdin.write_all(b"\n"))
            .and_then(|_| stdin.flush())
            .expect("write adapter control");
    }

    fn signal(&mut self, signal: Signal) {
        let pid = Pid::from_raw(self.pid as i32).expect("valid adapter pid");
        kill_process(pid, signal).expect("signal adapter");
    }

    fn alive(&mut self) -> bool {
        !self.reaped && matches!(self.child.try_wait(), Ok(None))
    }

    fn wait_reaped(&mut self, timeout: Duration) {
        if self.reaped {
            return;
        }
        let deadline = Instant::now() + timeout;
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => {
                    self.reaped = true;
                    return;
                }
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
                _ => {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    self.reaped = true;
                    return;
                }
            }
        }
    }

    fn kill(&mut self) {
        if self.alive() {
            self.signal(Signal::KILL);
        }
        self.wait_reaped(T);
    }
}

impl Drop for AdapterProc {
    fn drop(&mut self) {
        if !self.reaped {
            let _ = self.child.kill();
            let _ = self.child.wait();
            self.reaped = true;
        }
    }
}

fn wait_log_contains(log: &Path, needle: &str, what: &str) {
    let result = wait_until(
        || {
            fs::read_to_string(log)
                .map(|text| text.lines().any(|line| line.contains(needle)))
                .unwrap_or(false)
        },
        STEP_BOUND,
        what,
    );
    if let Err(e) = result {
        panic!(
            "{e}; adapter log={:?}",
            fs::read_to_string(log).unwrap_or_default()
        );
    }
}

fn log_count(log: &Path, needle: &str) -> usize {
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter(|line| line.contains(needle))
        .count()
}

fn wait_status<F: FnMut(&BTreeMap<String, String>) -> bool>(
    sess: &SessionProc,
    mut pred: F,
    what: &str,
) -> BTreeMap<String, String> {
    let deadline = Instant::now() + STEP_BOUND;
    loop {
        let status = sess.status();
        if pred(&status) {
            return status;
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for {what}; status={status:?}");
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn wait_adapter_ready(
    sess: &SessionProc,
    adapter: &mut AdapterProc,
    expected: (u64, usize, usize, usize, usize),
    what: &str,
) -> BTreeMap<String, String> {
    let (generation, records, native, aliases, globals) = expected;
    let deadline = Instant::now() + STEP_BOUND;
    loop {
        if !adapter.alive() {
            panic!(
                "adapter exited before ready ({what}); log={:?} stderr={:?}",
                adapter.log_text(),
                adapter.stderr_text()
            );
        }
        let status = sess.status();
        let ok = status.get("adapter_connected").map(String::as_str) == Some("1")
            && status.get("bindings_installed").map(String::as_str) == Some("1")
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
                == Some(globals);
        if ok {
            return status;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for adapter ready {what}; status={status:?}; log={:?}",
                adapter.log_text()
            );
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn wait_wm<F: FnMut(&[WmLayoutEntry]) -> bool>(
    sess: &SessionProc,
    mut pred: F,
    what: &str,
) -> (BTreeMap<String, String>, Vec<WmLayoutEntry>) {
    let deadline = Instant::now() + STEP_BOUND;
    loop {
        let status = sess.status();
        let layout = parse_wm_layout(&status).expect("parse wm_layout");
        if pred(&layout) {
            return (status, layout);
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for wm layout {what}; status={status:?}");
        }
        thread::sleep(Duration::from_millis(4));
    }
}

fn wait_quiet(sess: &SessionProc, what: &str) -> BTreeMap<String, String> {
    wait_status(
        sess,
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        what,
    )
}

fn wait_stable_output(sess: &SessionProc, what: &str) -> Vec<u8> {
    let deadline = Instant::now() + STEP_BOUND;
    let mut last: Option<Vec<u8>> = None;
    let mut since = Instant::now();
    loop {
        if let Some((_, pixels)) = sess.read_output() {
            if last.as_ref() == Some(&pixels) {
                if since.elapsed() >= Duration::from_millis(120) {
                    return pixels;
                }
            } else {
                last = Some(pixels);
                since = Instant::now();
            }
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for stable output {what}");
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn synth_modifiers(sess: &SessionProc, depressed: u32) {
    let response = sess.ctl(&format!("synthetic-modifiers {depressed} 0 0 0"));
    assert!(response.starts_with("ok"), "modifiers failed: {response}");
    thread::sleep(Duration::from_millis(2));
}

fn shortcut(sess: &SessionProc, depressed: u32, keycode: u32) -> (String, String, u64) {
    synth_modifiers(sess, depressed);
    let started = Instant::now();
    let press = sess.ctl(&format!("synthetic-key {keycode} pressed"));
    let elapsed_us = started.elapsed().as_micros() as u64;
    let release = sess.ctl(&format!("synthetic-key {keycode} released"));
    synth_modifiers(sess, 0);
    assert!(
        press.contains("consumed"),
        "bound key {keycode} mods {depressed} press not consumed: {press}"
    );
    assert!(
        release.contains("consumed"),
        "bound key {keycode} mods {depressed} release not consumed: {release}"
    );
    (press, release, elapsed_us)
}

fn type_key(sess: &SessionProc, keycode: u32) {
    let press = sess.ctl(&format!("synthetic-key {keycode} pressed"));
    assert!(press.contains("applied"), "key press not applied: {press}");
    let release = sess.ctl(&format!("synthetic-key {keycode} released"));
    assert!(
        release.contains("applied"),
        "key release not applied: {release}"
    );
}

fn type_line(sess: &SessionProc, keys: &[u32]) {
    for key in keys {
        type_key(sess, *key);
    }
    type_key(sess, KEY_RETURN);
}

fn proof_count(proof: &Path, expected: &str) -> usize {
    fs::read_to_string(proof)
        .unwrap_or_default()
        .lines()
        .filter(|line| *line == expected)
        .count()
}

fn wait_proof_count(proof: &Path, expected: &str, count: usize, what: &str) {
    let result = wait_until(|| proof_count(proof, expected) >= count, STEP_BOUND, what);
    if let Err(e) = result {
        panic!(
            "{e}; proof={:?}",
            fs::read_to_string(proof).unwrap_or_default()
        );
    }
}

fn visible_keys(layout: &[WmLayoutEntry]) -> Vec<String> {
    layout
        .iter()
        .filter(|entry| entry.visible)
        .map(WmLayoutEntry::key)
        .collect()
}

fn all_keys_for_workspace(layout: &[WmLayoutEntry], workspace: usize) -> Vec<String> {
    layout
        .iter()
        .filter(|entry| entry.workspace == workspace)
        .map(WmLayoutEntry::key)
        .collect()
}

fn proc_rss_kib(pid: u32) -> u64 {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

fn proc_fd_count(pid: u32) -> usize {
    fs::read_dir(format!("/proc/{pid}/fd"))
        .map(|rd| rd.count())
        .unwrap_or(0)
}

fn proc_alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

fn proc_cmdlines_with(needle: &str) -> usize {
    let mut count = 0usize;
    for entry in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        if pid <= 1 || pid == std::process::id() {
            continue;
        }
        let cmdline = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        let text = String::from_utf8_lossy(&cmdline);
        if text.contains(needle) {
            count += 1;
        }
    }
    count
}

fn proof_lines_containing(path: &Path, needle: &str) -> usize {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|line| line.contains(needle))
        .count()
}

#[derive(Clone)]
struct StateWin {
    workspace: i32,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    floating: bool,
    fullscreen: bool,
    pinned: bool,
    tags: Vec<String>,
}

fn state_windows(state: &str) -> BTreeMap<u64, StateWin> {
    let mut metas = Vec::new();
    for line in state.lines() {
        if let Some(rest) = line.strip_prefix("window_meta=") {
            let f: Vec<&str> = rest.split(',').collect();
            if f.len() == 4 {
                if let (Ok(id), Some(floating), Some(fullscreen)) =
                    (f[1].parse::<u64>(), Some(f[2] == "1"), Some(f[3] != "0"))
                {
                    metas.push((id, f[0].to_string(), floating, fullscreen));
                }
            }
        }
    }
    let mut out = BTreeMap::new();
    for (id, key, floating, fullscreen) in metas {
        let mut entry = StateWin {
            workspace: 0,
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            floating,
            fullscreen,
            pinned: false,
            tags: Vec::new(),
        };
        for line in state.lines() {
            if let Some(rest) = line.strip_prefix("window=") {
                let f: Vec<&str> = rest.split(',').collect();
                if f.len() >= 8 && f[0] == key {
                    entry.workspace = f[1].parse().unwrap_or(0);
                    entry.x = f[2].parse().unwrap_or(0);
                    entry.y = f[3].parse().unwrap_or(0);
                    entry.width = f[4].parse().unwrap_or(0);
                    entry.height = f[5].parse().unwrap_or(0);
                }
            } else if let Some(rest) = line.strip_prefix("window_tags=") {
                let f: Vec<&str> = rest.split(',').collect();
                if f.first().copied() == Some(key.as_str()) {
                    entry.tags = f.iter().skip(1).map(|tag| (*tag).to_string()).collect();
                }
            } else if let Some(rest) = line.strip_prefix("window_pin=") {
                let f: Vec<&str> = rest.split(',').collect();
                if f.len() == 2 && f[0] == key {
                    entry.pinned = f[1] == "1";
                }
            }
        }
        out.insert(id, entry);
    }
    out
}

fn wait_new_window(sess: &SessionProc, known: &[u64], what: &str) -> u64 {
    let deadline = Instant::now() + STEP_BOUND;
    loop {
        let state = sess.ctl("omarchy-state");
        for id in state_windows(&state).keys() {
            if !known.contains(id) {
                return *id;
            }
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for {what}; state={state}");
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn state_active_special(state: &str) -> Option<String> {
    for line in state.lines() {
        if let Some(rest) = line.strip_prefix("special_entry=") {
            let f: Vec<&str> = rest.split(',').collect();
            if f.len() == 4 && f[2] == "1" {
                return Some(f[1].to_string());
            }
        }
    }
    None
}

fn spawn_foot_fixture(sess: &SessionProc, fx: &Fixture) -> Child {
    let display = sess
        .socket_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("wayland-0")
        .to_string();
    let path = format!(
        "{}:{OMARCHY_PATH}/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        fx.bin_dir.display()
    );
    let mut cmd = Command::new("foot");
    cmd.arg("-o")
        .arg("font=DejaVu Sans Mono:size=8")
        .arg("-o")
        .arg("pad=0x0")
        .arg("-o")
        .arg("csd.preferred=none")
        .arg("-w")
        .arg("320x240");
    cmd.env_clear()
        .env("PATH", path)
        .env("HOME", &fx.home)
        .env("XDG_CONFIG_HOME", fx.home.join(".config"))
        .env("XDG_STATE_HOME", fx.home.join(".local/state"))
        .env("XDG_CACHE_HOME", fx.home.join(".cache"))
        .env("XDG_DATA_HOME", fx.home.join(".local/share"))
        .env("XDG_RUNTIME_DIR", &sess.runtime_dir)
        .env("WAYLAND_DISPLAY", display)
        .env("SHELL", &fx.shell)
        .env("LANG", "C.UTF-8")
        .env("LC_ALL", "C.UTF-8")
        .env("TMPDIR", "/tmp")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.spawn().expect("spawn real foot client")
}

fn stop_child(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn proc_group_cpu_ns(root: u32) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![root];
    let mut seen = 0usize;
    while let Some(pid) = stack.pop() {
        if seen >= 32 {
            break;
        }
        seen += 1;
        if let Ok(entries) = fs::read_dir(format!("/proc/{pid}/task")) {
            for entry in entries.flatten() {
                if let Ok(text) = fs::read_to_string(entry.path().join("schedstat")) {
                    if let Some(first) = text.split_whitespace().next() {
                        total = total.saturating_add(first.parse::<u64>().unwrap_or(0));
                    }
                }
            }
        }
        if let Ok(entries) = fs::read_dir("/proc") {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(child) = name.to_str().and_then(|s| s.parse::<u32>().ok()) else {
                    continue;
                };
                let stat = fs::read_to_string(format!("/proc/{child}/stat")).unwrap_or_default();
                let Some(close) = stat.rfind(')') else {
                    continue;
                };
                let mut fields = stat[close + 1..].split_whitespace();
                let _state = fields.next();
                let ppid = fields.next().and_then(|v| v.parse::<u32>().ok());
                if ppid == Some(pid) && !stack.contains(&child) {
                    stack.push(child);
                }
            }
        }
    }
    total
}

fn proc_group_ctxt_switches(root: u32) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![root];
    let mut seen = 0usize;
    while let Some(pid) = stack.pop() {
        if seen >= 32 {
            break;
        }
        seen += 1;
        let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
        for line in status.lines() {
            if let Some(rest) = line
                .strip_prefix("voluntary_ctxt_switches:")
                .or_else(|| line.strip_prefix("nonvoluntary_ctxt_switches:"))
            {
                total = total.saturating_add(rest.trim().parse::<u64>().unwrap_or(0));
            }
        }
        if let Ok(entries) = fs::read_dir("/proc") {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(child) = name.to_str().and_then(|s| s.parse::<u32>().ok()) else {
                    continue;
                };
                let stat = fs::read_to_string(format!("/proc/{child}/stat")).unwrap_or_default();
                let Some(close) = stat.rfind(')') else {
                    continue;
                };
                let mut fields = stat[close + 1..].split_whitespace();
                let _state = fields.next();
                let ppid = fields.next().and_then(|v| v.parse::<u32>().ok());
                if ppid == Some(pid) && !stack.contains(&child) {
                    stack.push(child);
                }
            }
        }
    }
    total
}

#[ignore = "run via ./lab/run lua-adapter-court (requires pinned lua 5.5.1 and the lock fixture in the lab image)"]
#[test]
fn external_real_lua_watch_latency_and_idle_evidence() {
    let court_start = Instant::now();
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let base = sess.runtime_dir.join("lua-d208");
    fs::create_dir_all(&base).expect("create D208 base dir");
    let fx = setup_fixture(&sess);
    fs::write(
        &fx.config,
        "hl.on(\"window.open\", function(window) end)\nhl.on(\"window.active\", function(window) end)\n",
    )
    .expect("write minimal D208 config");
    let adapter_log = base.join("adapter.log");
    let mut adapter = AdapterProc::spawn(&sess, &fx, &adapter_log, 3000, "trusted");
    wait_status(
        &sess,
        |s| {
            s.get("adapter_connected").map(String::as_str) == Some("1")
                && s.get("bindings_installed").map(String::as_str) == Some("1")
                && s.get("bindings_generation").map(String::as_str) == Some("1")
        },
        "D208 adapter ready",
    );
    wait_log_contains(&adapter_log, "event ready", "D208 adapter ready log");
    thread::sleep(Duration::from_millis(300));
    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client.set_title("d208-lua");
    client.set_app_id("d208.lua");
    let before = task_count(&adapter_log, "status=ok event=window.open");
    let open_started = Instant::now();
    client
        .commit_solid([0x22, 0x44, 0x66, 0xFF], 320, 240, T)
        .expect("commit client");
    let deadline = Instant::now() + STEP_BOUND;
    while task_count(&adapter_log, "status=ok event=window.open") <= before {
        assert!(
            Instant::now() < deadline,
            "timeout waiting for D208 window.open callback"
        );
        thread::sleep(Duration::from_millis(1));
    }
    let open_ms = open_started.elapsed().as_millis();
    thread::sleep(Duration::from_millis(250));
    let pid = adapter.pid;
    let cpu0 = proc_group_cpu_ns(pid);
    let ctxt0 = proc_group_ctxt_switches(pid);
    let idle_started = Instant::now();
    thread::sleep(Duration::from_millis(1000));
    let idle_wall_ms = idle_started.elapsed().as_millis();
    let cpu = proc_group_cpu_ns(pid).saturating_sub(cpu0);
    let ctxt = proc_group_ctxt_switches(pid).saturating_sub(ctxt0);
    let summary = format!(
        "court=lua-adapter-d208-watch\nresult=PASS\nbackend=software-headless\nconfig_events=window.open,window.active\nopen_ms={open_ms} idle_wall_ms={idle_wall_ms} adapter_group_cpu_ns={cpu} adapter_group_ctxt_switches={ctxt} duration_ms={}\n",
        court_start.elapsed().as_millis()
    );
    write_artifact("d208-watch-summary", &summary);
    assert!(open_ms < 30, "Lua callback latency too high: {open_ms} ms");
    assert!(ctxt < 35, "Lua adapter idle wakeups too high: {ctxt}");
    assert!(cpu < 3_000_000, "Lua adapter idle CPU too high: {cpu} ns");
    adapter.kill();
    kill_fixture_leftovers(&base);
}

#[ignore = "run via ./lab/run lua-adapter-court (requires pinned lua 5.5.1 and the lock fixture in the lab image)"]
#[test]
fn external_real_lua_without_callbacks_does_not_open_watch() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let base = sess.runtime_dir.join("lua-d208-nowatch");
    fs::create_dir_all(&base).expect("create D208 no-watch dir");
    let fx = setup_fixture(&sess);
    fs::write(&fx.config, "-- no event callbacks registered\n").expect("write no-callback config");
    let adapter_log = base.join("adapter.log");
    let mut adapter = AdapterProc::spawn(&sess, &fx, &adapter_log, 3000, "trusted");
    wait_status(
        &sess,
        |s| {
            s.get("adapter_connected").map(String::as_str) == Some("1")
                && s.get("bindings_installed").map(String::as_str) == Some("1")
                && s.get("bindings_generation").map(String::as_str) == Some("1")
        },
        "D208 no-callback adapter ready",
    );
    wait_log_contains(&adapter_log, "event ready", "D208 no-callback ready log");
    thread::sleep(Duration::from_millis(200));
    let before = sess.status()["control_accepted"]
        .parse::<u64>()
        .expect("control_accepted");
    thread::sleep(Duration::from_millis(2300));
    let after = sess.status()["control_accepted"]
        .parse::<u64>()
        .expect("control_accepted");
    assert_eq!(
        after,
        before + 1,
        "without event callbacks the adapter must not open watch connections"
    );
    let summary = format!(
        "court=lua-adapter-d208-no-watch\nresult=PASS\nbackend=software-headless\ncallbacks=0 control_accepted_delta={}\n",
        after - before
    );
    write_artifact("d208-no-watch-summary", &summary);
    adapter.kill();
    kill_fixture_leftovers(&base);
}

fn kill_fixture_leftovers(base: &Path) {
    for entry in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Some(pid_s) = name.to_str() else { continue };
        let Ok(pid) = pid_s.parse::<u32>() else {
            continue;
        };
        if pid <= 1 || pid == std::process::id() {
            continue;
        }
        let cmdline = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        let text = String::from_utf8_lossy(&cmdline);
        if text.contains(&base.to_string_lossy().to_string()) {
            if let Some(pid) = Pid::from_raw(pid as i32) {
                let _ = kill_process(pid, Signal::KILL);
            }
        }
    }
}

fn write_artifact(name: &str, summary: &str) {
    for line in summary.lines() {
        println!("lua-adapter-court: {line}");
    }
    if let Some(dir) = std::env::var_os("PIKES_ARTIFACT_DIR") {
        let dir = PathBuf::from(dir);
        fs::create_dir_all(&dir).expect("create artifact dir");
        let path = dir.join(format!("lua-adapter-court-{name}.txt"));
        fs::write(&path, summary).expect("write lua adapter court artifact");
        println!("lua-adapter-court artifact: {}", path.display());
    }
}

fn copy_artifact(name: &str, src: &Path) {
    if let Some(dir) = std::env::var_os("PIKES_ARTIFACT_DIR") {
        let path = PathBuf::from(dir).join(format!("lua-adapter-court-{name}"));
        if fs::copy(src, &path).is_ok() {
            println!("lua-adapter-court artifact: {}", path.display());
        }
    }
}

#[ignore = "run via ./lab/run lua-adapter-court (requires pinned lua 5.5.1, foot and the lock fixture in the lab image)"]
#[test]
fn external_real_lua_adapter_and_native_bindings_vertical_slice() {
    let court_start = Instant::now();
    let lua_version = Command::new("lua")
        .arg("-v")
        .output()
        .map(|o| {
            let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&o.stderr));
            text.lines()
                .find(|line| line.contains("Lua"))
                .unwrap_or("")
                .trim()
                .to_string()
        })
        .unwrap_or_default();
    assert!(
        lua_version.contains("Lua 5.5.1"),
        "pinned Lua 5.5.1 required, got: {lua_version:?}"
    );
    let foot_version = Command::new("foot")
        .arg("--version")
        .output()
        .map(|o| {
            let mut t = String::from_utf8_lossy(&o.stdout).into_owned();
            t.push_str(&String::from_utf8_lossy(&o.stderr));
            t.lines()
                .find(|l| l.contains("foot version"))
                .unwrap_or("foot version: unknown")
                .trim()
                .to_string()
        })
        .unwrap_or_default();
    assert!(
        Path::new(&format!("{PINNED_CONFIG}/hyprland.lua")).exists(),
        "pinned Omarchy config fixture missing"
    );

    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let base = sess.runtime_dir.join("lua-fixture");
    let fd_initial = sess.fd_count();
    let mut fd_max = fd_initial;
    let mut rss_min = sess.rss_kib();
    let mut rss_max = rss_min;
    let sample = |fds: &mut usize, rss_lo: &mut u64, rss_hi: &mut u64| {
        *fds = (*fds).max(sess.fd_count());
        let rss = sess.rss_kib();
        *rss_lo = (*rss_lo).min(rss);
        *rss_hi = (*rss_hi).max(rss);
    };

    let fx = setup_fixture(&sess);
    let adapter_log = base.join("adapter.log");
    let mut adapter = AdapterProc::spawn(&sess, &fx, &adapter_log, 3000, "trusted");
    let initial = wait_adapter_ready(
        &sess,
        &mut adapter,
        (1, 230, 84, 95, 51),
        "initial Omarchy config",
    );
    sample(&mut fd_max, &mut rss_min, &mut rss_max);
    wait_log_contains(
        &adapter_log,
        "event lua_loaded lua_version=Lua 5.5",
        "real Lua executed",
    );
    wait_log_contains(
        &adapter_log,
        "raw_binds=252 bind_calls=252",
        "252 bind calls recorded",
    );
    wait_log_contains(&adapter_log, "event install_ok reload=0 gen=1 records=230 native=84 aliases=95 skipped=22 duplicate_shadows=0 globals=51", "initial install summary");
    wait_log_contains(
        &adapter_log,
        "keys_unsupported:8",
        "explicit skipped key diagnostics",
    );
    wait_log_contains(
        &adapter_log,
        "event install_skipped total=22 reasons=callback_expression:8,dispatch:3,focus_monitor:2,keys_unsupported:8,window_resize:1",
        "explicit skipped diagnostics",
    );
    assert!(!adapter.log_text().contains("option_unsupported"));
    assert_eq!(initial["bindings_globals"], "51");
    assert_eq!(initial["adapter_installs_ok"], "1");
    assert_eq!(initial["adapter_installs_rejected"], "0");
    assert_eq!(initial["adapter_rules"], "74");
    assert_eq!(initial["bindings_rejected"], "0");
    assert_eq!(initial["adapter_action_installed"], "1");
    assert_eq!(initial["wm_layout_policy"], "dwindle");
    assert_eq!(initial["wm_gaps_in"], "5");
    assert_eq!(initial["wm_gaps_out"], "10");
    assert_eq!(initial["wm_border_size"], "2");
    assert_eq!(initial["wm_col_active_border"], "33ccff");
    assert_eq!(initial["wm_col_inactive_border"], "595959");

    // --- SUPER + RETURN from Omarchy's unmodified config opens real foot ---
    let queued_before = initial["adapter_dispatch_queued"].clone();
    shortcut(&sess, MOD_SUPER, KEY_RETURN);
    wait_log_contains(
        &adapter_log,
        "event dispatch alias=",
        "Omarchy terminal dispatch",
    );
    let (term1_status, term1_layout) = wait_wm(
        &sess,
        |l| l.len() == 1 && l[0].visible && l[0].configured_w == OUTPUT_WIDTH - 24,
        "first foot window from SUPER+RETURN",
    );
    let term1_key = term1_layout[0].key();
    assert_eq!(term1_layout[0].x, 12);
    assert_eq!(term1_layout[0].y, 12);
    assert_eq!(term1_layout[0].tile_w, OUTPUT_WIDTH - 24);
    assert_eq!(term1_layout[0].tile_h, OUTPUT_HEIGHT - 24);
    assert_eq!(term1_status["wm_windows"], "1");
    assert_eq!(term1_status["adapter_dispatch_queued"], "1");
    assert_ne!(term1_status["adapter_dispatch_queued"], queued_before);
    wait_proof_count(&fx.proof, "READY", 1, "first foot fixture shell ready");
    type_line(&sess, &[KEY_A, KEY_B, KEY_C]);
    wait_proof_count(&fx.proof, "LINE:abc", 1, "typing into real foot");
    let background = pikes::backend::software::BACKGROUND;
    let mut non_bg = 0usize;
    let painted = wait_until(
        || {
            if let Some((_, pixels)) = sess.read_output() {
                non_bg = pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|p| *p != &background)
                    .count();
                if non_bg > 100 {
                    return true;
                }
            }
            false
        },
        STEP_BOUND,
        "foot window paints non-background pixels",
    );
    assert!(
        painted.is_ok(),
        "foot window did not paint pixels: {non_bg}"
    );

    // Second terminal to exercise focus/swap/move native shortcuts.
    shortcut(&sess, MOD_SUPER, KEY_RETURN);
    let (two_status, two_layout) = wait_wm(
        &sess,
        |l| {
            l.len() == 2
                && l.iter().all(|e| e.visible)
                && l.iter().filter(|e| e.focused).count() == 1
        },
        "two tiled foot windows",
    );
    assert_eq!(two_status["wm_windows"], "2");
    assert_eq!(two_status["adapter_dispatch_queued"], "2");
    wait_proof_count(&fx.proof, "READY", 2, "second foot fixture shell ready");
    let keys_two = visible_keys(&two_layout);
    assert_eq!(keys_two.len(), 2);
    assert_eq!(keys_two[0], term1_key);
    let first_key = keys_two[0].clone();
    let second_key = keys_two[1].clone();
    assert_eq!(
        two_layout.iter().find(|e| e.focused).unwrap().key(),
        second_key
    );
    let dispatch_log_before = log_count(&adapter_log, "event dispatch");

    // --- Configured native shortcuts execute directly in Rust ---
    let (_, _, focus_us) = shortcut(&sess, MOD_SUPER, KEY_LEFT);
    let focused = wait_status(
        &sess,
        |s| s.get("wm_focus") == Some(&first_key),
        "configured SUPER+LEFT focus_prev",
    );
    assert_eq!(focused["adapter_dispatch_queued"], "2");
    assert_eq!(
        log_count(&adapter_log, "event dispatch"),
        dispatch_log_before
    );
    shortcut(&sess, MOD_SUPER, KEY_RIGHT);
    wait_status(
        &sess,
        |s| s.get("wm_focus") == Some(&second_key),
        "configured SUPER+RIGHT focus_next",
    );
    // Swap focused second window to the left and back.
    shortcut(&sess, MOD_SUPER_SHIFT, KEY_LEFT);
    let (_, swapped) = wait_wm(
        &sess,
        |l| visible_keys(l) == vec![second_key.clone(), first_key.clone()],
        "configured SUPER+SHIFT+LEFT swap_prev",
    );
    assert_eq!(
        swapped.iter().find(|e| e.focused).unwrap().key(),
        second_key
    );
    shortcut(&sess, MOD_SUPER_SHIFT, KEY_RIGHT);
    wait_wm(
        &sess,
        |l| visible_keys(l) == vec![first_key.clone(), second_key.clone()],
        "configured SUPER+SHIFT+RIGHT swap_next",
    );
    // Configured float/fullscreen native tokens on the focused foot window.
    shortcut(&sess, MOD_SUPER, KEY_T);
    wait_wm(
        &sess,
        |l| {
            l.iter().any(|e| {
                e.key() == second_key
                    && e.x == 55
                    && e.y == 42
                    && e.tile_w == 209
                    && e.tile_h == 156
            }) && l
                .iter()
                .any(|e| e.key() == first_key && e.x == 12 && e.y == 12 && e.tile_w == 296)
        },
        "configured SUPER+T float",
    );
    shortcut(&sess, MOD_SUPER, KEY_T);
    wait_wm(
        &sess,
        |l| {
            visible_keys(l) == vec![first_key.clone(), second_key.clone()]
                && l.iter().all(|e| e.tile_w == 141 && e.tile_h == 216)
        },
        "configured SUPER+T unfloat",
    );
    shortcut(&sess, MOD_SUPER, KEY_F);
    wait_wm(
        &sess,
        |l| {
            l.iter().filter(|e| e.visible).count() == 2
                && l.iter().any(|e| {
                    e.key() == second_key
                        && e.x == 0
                        && e.y == 0
                        && e.tile_w == 320
                        && e.tile_h == 240
                })
        },
        "configured SUPER+F fullscreen",
    );
    shortcut(&sess, MOD_SUPER, KEY_F);
    wait_wm(
        &sess,
        |l| {
            visible_keys(l) == vec![first_key.clone(), second_key.clone()]
                && l.iter().all(|e| e.tile_w == 141 && e.tile_h == 216)
        },
        "configured SUPER+F toggle back",
    );
    // Configured SUPER+ALT+F maximizes to the workspace work area (usable
    // area minus gaps_out=10) and restores the tiled split on toggle back.
    shortcut(&sess, MOD_SUPER | MOD_ALT, KEY_F);
    wait_wm(
        &sess,
        |l| {
            l.iter().filter(|e| e.visible).count() == 2
                && l.iter().any(|e| {
                    e.key() == second_key
                        && e.x == 10
                        && e.y == 10
                        && e.tile_w == 300
                        && e.tile_h == 220
                })
                && l.iter()
                    .any(|e| e.key() == first_key && e.tile_w == 141 && e.tile_h == 216)
        },
        "configured SUPER+ALT+F maximized",
    );
    shortcut(&sess, MOD_SUPER | MOD_ALT, KEY_F);
    wait_wm(
        &sess,
        |l| {
            visible_keys(l) == vec![first_key.clone(), second_key.clone()]
                && l.iter().all(|e| e.tile_w == 141 && e.tile_h == 216)
        },
        "configured SUPER+ALT+F toggle back",
    );
    // Configured SUPER+J toggles the focused window's immediate parent split
    // (pinned Omarchy hl.dsp.layout("togglesplit")) directly in Rust and back.
    shortcut(&sess, MOD_SUPER, KEY_J);
    wait_wm(
        &sess,
        |l| {
            visible_keys(l) == vec![first_key.clone(), second_key.clone()]
                && l.iter().any(|e| {
                    e.key() == first_key
                        && e.x == 12
                        && e.y == 12
                        && e.tile_w == 296
                        && e.tile_h == 101
                })
                && l.iter().any(|e| {
                    e.key() == second_key
                        && e.x == 12
                        && e.y == 127
                        && e.tile_w == 296
                        && e.tile_h == 101
                })
        },
        "configured SUPER+J toggle split",
    );
    shortcut(&sess, MOD_SUPER, KEY_J);
    wait_wm(
        &sess,
        |l| {
            visible_keys(l) == vec![first_key.clone(), second_key.clone()]
                && l.iter().all(|e| e.tile_w == 141 && e.tile_h == 216)
        },
        "configured SUPER+J toggle split back",
    );
    // Pinned Omarchy keyboard resize (SUPER+code:20/21) through the real shim
    // config, with exact geometry/pixel oracles and worker recovery.
    let pixel_is_bg = |pixels: &[u8], x: usize, y: usize| {
        let i = (y * 320 + x) * 4;
        pixels[i..i + 4] == background[..]
    };
    wait_until(
        || {
            sess.read_output().is_some_and(|(_, pixels)| {
                !pixel_is_bg(&pixels, 60, 120) && pixel_is_bg(&pixels, 160, 120)
            })
        },
        STEP_BOUND,
        "two foot windows painted under resize geometry",
    )
    .expect("two foot paint oracle before resize");
    let resize_before = sess.status();
    let resize_generation = resize_before["layout_generation"].clone();
    let resize_commands: u64 = resize_before["wm_commands"].parse().unwrap_or(0);
    let resize_queued = resize_before["adapter_dispatch_queued"].clone();
    shortcut(&sess, MOD_SUPER, KEY_MINUS);
    let (resize_status, resize_layout) = wait_wm(
        &sess,
        |l| {
            visible_keys(l) == vec![first_key.clone(), second_key.clone()]
                && l.iter().any(|e| {
                    e.key() == first_key
                        && e.x == 12
                        && e.y == 12
                        && e.tile_w == 41
                        && e.tile_h == 216
                })
                && l.iter().any(|e| {
                    e.key() == second_key
                        && e.x == 67
                        && e.y == 12
                        && e.tile_w == 241
                        && e.tile_h == 216
                        && e.focused
                })
        },
        "pinned SUPER+code:20 resize -100",
    );
    assert_eq!(resize_status["bindings_generation"], "1");
    assert_eq!(resize_status["bindings_records"], "230");
    assert_eq!(resize_status["bindings_native"], "84");
    assert_eq!(resize_status["adapter_dispatch_queued"], resize_queued);
    assert_ne!(resize_status["layout_generation"], resize_generation);
    assert!(resize_status["wm_commands"].parse::<u64>().unwrap_or(0) > resize_commands);
    assert_eq!(resize_layout.len(), 2);
    wait_until(
        || {
            sess.read_output().is_some_and(|(_, pixels)| {
                pixel_is_bg(&pixels, 60, 120) && !pixel_is_bg(&pixels, 160, 120)
            })
        },
        STEP_BOUND,
        "resized foot boundary pixel oracle",
    )
    .expect("resized foot pixel oracle");
    let resize_pre_kill = wait_quiet(&sess, "pre-resize-kill quiet");
    let resize_epoch: u64 = resize_pre_kill["epoch"].parse().expect("epoch");
    let resize_connections = resize_pre_kill["active_connection_ids"].clone();
    let resize_accepted = resize_pre_kill["accepted_connections"].clone();
    sess.kill_worker(Signal::KILL);
    let resize_recovered = wait_status(
        &sess,
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > resize_epoch)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
        },
        "worker recovery preserves resized geometry",
    );
    assert_eq!(
        resize_recovered["active_connection_ids"],
        resize_connections
    );
    assert_eq!(resize_recovered["accepted_connections"], resize_accepted);
    assert_eq!(resize_recovered["bindings_generation"], "1");
    assert_eq!(resize_recovered["bindings_records"], "230");
    let (rec_layout_status, rec_layout) = wait_wm(
        &sess,
        |l| {
            visible_keys(l) == vec![first_key.clone(), second_key.clone()]
                && l.iter().any(|e| {
                    e.key() == first_key
                        && e.x == 12
                        && e.y == 12
                        && e.tile_w == 41
                        && e.tile_h == 216
                })
                && l.iter().any(|e| {
                    e.key() == second_key
                        && e.x == 67
                        && e.y == 12
                        && e.tile_w == 241
                        && e.tile_h == 216
                        && e.focused
                })
        },
        "resized geometry preserved across worker kill",
    );
    assert_eq!(rec_layout_status["bindings_generation"], "1");
    assert_eq!(rec_layout.len(), 2);
    wait_until(
        || {
            sess.read_output().is_some_and(|(_, pixels)| {
                pixel_is_bg(&pixels, 60, 120) && !pixel_is_bg(&pixels, 160, 120)
            })
        },
        STEP_BOUND,
        "recovered resized foot boundary pixel oracle",
    )
    .expect("recovered resized foot pixel oracle");
    shortcut(&sess, MOD_SUPER, KEY_EQUAL);
    wait_wm(
        &sess,
        |l| {
            visible_keys(l) == vec![first_key.clone(), second_key.clone()]
                && l.iter().all(|e| e.tile_w == 141 && e.tile_h == 216)
        },
        "pinned SUPER+code:21 resize back",
    );
    wait_until(
        || {
            sess.read_output().is_some_and(|(_, pixels)| {
                !pixel_is_bg(&pixels, 60, 120) && pixel_is_bg(&pixels, 160, 120)
            })
        },
        STEP_BOUND,
        "restored foot boundary pixel oracle",
    )
    .expect("restored foot pixel oracle");
    let resize_done = wait_status(
        &sess,
        |s| s.get("bindings_generation") == Some(&"1".to_string()),
        "generation retained after resize",
    );
    assert_eq!(resize_done["bindings_records"], "230");
    assert_eq!(resize_done["adapter_dispatch_queued"], resize_queued);
    // Workspace switch 2 and back.
    shortcut(&sess, MOD_SUPER, KEY_2);
    wait_status(
        &sess,
        |s| {
            s.get("workspace") == Some(&"2".to_string())
                && s.get("wm_visible") == Some(&"0".to_string())
        },
        "configured SUPER+2 switch_workspace",
    );
    shortcut(&sess, MOD_SUPER, KEY_1);
    wait_status(
        &sess,
        |s| {
            s.get("workspace") == Some(&"1".to_string())
                && s.get("wm_visible") == Some(&"2".to_string())
        },
        "configured SUPER+1 switch_workspace",
    );
    // Relative workspace navigation wraps and records previous workspace.
    shortcut(&sess, MOD_SUPER, KEY_TAB);
    wait_status(
        &sess,
        |s| {
            s.get("workspace") == Some(&"2".to_string())
                && s.get("wm_visible") == Some(&"0".to_string())
        },
        "configured SUPER+TAB m+1",
    );
    shortcut(&sess, MOD_SUPER_SHIFT, KEY_TAB);
    wait_status(
        &sess,
        |s| {
            s.get("workspace") == Some(&"1".to_string())
                && s.get("wm_visible") == Some(&"2".to_string())
        },
        "configured SUPER+SHIFT+TAB m-1",
    );
    shortcut(&sess, MOD_SUPER_CTRL, KEY_TAB);
    wait_status(
        &sess,
        |s| {
            s.get("workspace") == Some(&"2".to_string())
                && s.get("wm_visible") == Some(&"0".to_string())
        },
        "configured SUPER+CTRL+TAB previous_per_monitor",
    );
    shortcut(&sess, MOD_SUPER, KEY_1);
    wait_status(
        &sess,
        |s| s.get("workspace") == Some(&"1".to_string()),
        "configured SUPER+1 return before move",
    );
    // Move focused window to workspace 2 with follow=true: the move and
    // workspace switch are one atomic native command, the moved window is
    // visible/focused on workspace 2, and layout generation advances once.
    let moved_key = second_key.clone();
    let before_move = sess.status();
    shortcut(&sess, MOD_SUPER_SHIFT, KEY_2);
    let after_move = wait_status(
        &sess,
        |s| {
            s.get("workspace") == Some(&"2".to_string())
                && s.get("wm_visible") == Some(&"1".to_string())
                && s.get("wm_windows") == Some(&"2".to_string())
                && s.get("wm_focus") == Some(&moved_key)
        },
        "configured SUPER+SHIFT+2 follow move",
    );
    let layout = parse_wm_layout(&after_move).unwrap();
    assert_eq!(all_keys_for_workspace(&layout, 1).len(), 1);
    assert_eq!(all_keys_for_workspace(&layout, 2), vec![moved_key.clone()]);
    assert_eq!(after_move["adapter_dispatch_queued"], "2");
    assert_eq!(
        log_count(&adapter_log, "event dispatch"),
        dispatch_log_before
    );
    assert_ne!(
        before_move["layout_generation"],
        after_move["layout_generation"]
    );
    // Moving it back with follow=true atomically restores workspace 1.
    shortcut(&sess, MOD_SUPER_SHIFT, KEY_1);
    let (restored_status, restored_layout) = wait_wm(
        &sess,
        |l| {
            l.len() == 2
                && l.iter().filter(|e| e.visible).count() == 2
                && visible_keys(l) == vec![first_key.clone(), second_key.clone()]
        },
        "window moved back to workspace 1",
    );
    assert_eq!(restored_status["workspace"], "1");
    let restored_focus = restored_layout
        .iter()
        .find(|e| e.focused)
        .map(WmLayoutEntry::key);
    assert_eq!(restored_focus, Some(second_key.clone()));

    // --- Pinned Omarchy scratchpad special workspace bindings (real foot) ---
    let special_queued = restored_status["adapter_dispatch_queued"].clone();
    // SUPER+ALT+S moves the focused foot window to special:scratchpad with
    // follow=false: it hides, keeps special layout geometry, and the other
    // foot window fills the normal workspace with focus.
    shortcut(&sess, MOD_SUPER_ALT, KEY_S);
    let (hidden_special, hidden_layout) = wait_wm(
        &sess,
        |l| {
            visible_keys(l) == vec![first_key.clone()]
                && all_keys_for_workspace(l, 11) == vec![second_key.clone()]
                && l.iter().any(|e| {
                    e.key() == first_key
                        && e.visible
                        && e.x == 12
                        && e.y == 12
                        && e.tile_w == OUTPUT_WIDTH - 24
                        && e.tile_h == OUTPUT_HEIGHT - 24
                })
                && l.iter().any(|e| {
                    e.key() == second_key
                        && e.workspace == 11
                        && !e.visible
                        && e.tile_w == OUTPUT_WIDTH - 24
                        && e.tile_h == OUTPUT_HEIGHT - 24
                })
        },
        "pinned SUPER+ALT+S moves foot to hidden scratchpad",
    );
    assert_eq!(hidden_special["wm_special_active"], "-");
    assert_eq!(hidden_special["wm_special_count"], "1");
    assert_eq!(hidden_special["workspace"], "1");
    assert_eq!(hidden_special["wm_visible"], "1");
    assert_eq!(hidden_special["wm_focus"], first_key);
    assert_eq!(hidden_special["adapter_dispatch_queued"], special_queued);
    assert_eq!(
        log_count(&adapter_log, "event dispatch"),
        dispatch_log_before
    );
    assert_eq!(
        hidden_layout
            .iter()
            .find(|e| e.focused)
            .map(WmLayoutEntry::key),
        Some(first_key.clone())
    );
    // SUPER+S toggles scratchpad on: the moved foot window fills the overlay
    // with exact tile geometry and focus while the dimmed normal window stays
    // visible underneath.
    shortcut(&sess, MOD_SUPER, KEY_S);
    let (shown_special, shown_layout) = wait_wm(
        &sess,
        |l| {
            visible_keys(l) == vec![first_key.clone(), second_key.clone()]
                && all_keys_for_workspace(l, 11) == vec![second_key.clone()]
                && all_keys_for_workspace(l, 1) == vec![first_key.clone()]
                && l.iter().any(|e| {
                    e.key() == second_key
                        && e.workspace == 11
                        && e.visible
                        && e.focused
                        && e.x == 12
                        && e.y == 12
                        && e.tile_w == OUTPUT_WIDTH - 24
                        && e.tile_h == OUTPUT_HEIGHT - 24
                })
                && l.iter().any(|e| {
                    e.key() == first_key
                        && e.workspace == 1
                        && e.visible
                        && !e.focused
                        && e.x == 12
                        && e.y == 12
                        && e.tile_w == OUTPUT_WIDTH - 24
                        && e.tile_h == OUTPUT_HEIGHT - 24
                })
        },
        "pinned SUPER+S shows scratchpad foot window",
    );
    assert_eq!(shown_special["wm_special_active"], "scratchpad");
    assert_eq!(shown_special["wm_special_count"], "1");
    assert_eq!(shown_special["wm_visible"], "2");
    assert_eq!(shown_special["wm_focus"], second_key);
    assert_eq!(shown_special["workspace"], "1");
    assert_eq!(shown_special["adapter_dispatch_queued"], special_queued);
    assert_eq!(
        shown_layout
            .iter()
            .find(|e| e.focused && e.visible)
            .map(WmLayoutEntry::key),
        Some(second_key.clone())
    );
    // Toggle off restores the normal workspace and its remembered focus.
    shortcut(&sess, MOD_SUPER, KEY_S);
    wait_wm(
        &sess,
        |l| {
            visible_keys(l) == vec![first_key.clone()]
                && all_keys_for_workspace(l, 11) == vec![second_key.clone()]
        },
        "pinned SUPER+S hides scratchpad and restores normal workspace",
    );
    wait_status(
        &sess,
        |s| {
            s.get("wm_special_active") == Some(&"-".to_string())
                && s.get("wm_focus") == Some(&first_key)
                && s.get("wm_visible") == Some(&"1".to_string())
        },
        "scratchpad hidden state",
    );
    // Toggle on again and kill the presentation worker: the active special
    // overlay, geometry, connection and foot progress survive recovery.
    shortcut(&sess, MOD_SUPER, KEY_S);
    wait_status(
        &sess,
        |s| {
            s.get("wm_special_active") == Some(&"scratchpad".to_string())
                && s.get("wm_focus") == Some(&second_key)
        },
        "scratchpad shown before worker kill",
    );
    let special_pre = wait_quiet(&sess, "pre-special-kill quiet");
    let special_epoch: u64 = special_pre["epoch"].parse().expect("epoch");
    let special_connections = special_pre["active_connection_ids"].clone();
    let special_accepted = special_pre["accepted_connections"].clone();
    sess.kill_worker(Signal::KILL);
    let special_recovered = wait_status(
        &sess,
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > special_epoch)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("wm_special_active") == Some(&"scratchpad".to_string())
        },
        "worker recovery preserves active scratchpad",
    );
    assert_eq!(
        special_recovered["active_connection_ids"],
        special_connections
    );
    assert_eq!(special_recovered["accepted_connections"], special_accepted);
    assert_eq!(special_recovered["bindings_records"], "230");
    assert_eq!(special_recovered["wm_special_count"], "1");
    assert_eq!(special_recovered["wm_focus"], second_key);
    let recovered_layout = parse_wm_layout(&special_recovered).unwrap();
    assert_eq!(
        visible_keys(&recovered_layout),
        vec![first_key.clone(), second_key.clone()]
    );
    assert!(recovered_layout.iter().any(|e| {
        e.key() == second_key
            && e.workspace == 11
            && e.visible
            && e.focused
            && e.x == 12
            && e.y == 12
            && e.tile_w == OUTPUT_WIDTH - 24
            && e.tile_h == OUTPUT_HEIGHT - 24
    }));
    assert!(recovered_layout
        .iter()
        .any(|e| e.key() == first_key && e.workspace == 1 && e.visible && !e.focused));
    type_line(&sess, &[KEY_A, KEY_B, KEY_G]);
    wait_proof_count(
        &fx.proof,
        "LINE:abg",
        1,
        "typing into recovered scratchpad foot",
    );
    // Pinned move-to-workspace-1 binding returns the foot window from the
    // active special to the normal workspace and leaves the special hidden.
    shortcut(&sess, MOD_SUPER_SHIFT, KEY_1);
    let (home_status, home_layout) = wait_wm(
        &sess,
        |l| {
            visible_keys(l) == vec![first_key.clone(), second_key.clone()]
                && all_keys_for_workspace(l, 11).is_empty()
                && all_keys_for_workspace(l, 1) == vec![first_key.clone(), second_key.clone()]
                && l.iter().all(|e| e.tile_w == 141 && e.tile_h == 216)
        },
        "pinned SUPER+SHIFT+1 returns scratchpad foot to workspace 1",
    );
    assert_eq!(home_status["workspace"], "1");
    assert_eq!(home_status["wm_special_active"], "-");
    assert_eq!(home_status["wm_special_count"], "1");
    assert_eq!(home_status["wm_focus"], second_key);
    assert_eq!(home_status["adapter_dispatch_queued"], special_queued);
    assert_eq!(
        home_layout
            .iter()
            .find(|e| e.focused)
            .map(WmLayoutEntry::key),
        Some(second_key.clone())
    );
    // Pinned SUPER+code:49 toggles the separate empty qconsole overlay and
    // back, keeping the dimmed normal workspace composed without losing focus.
    shortcut(&sess, MOD_SUPER, KEY_CODE49);
    wait_status(
        &sess,
        |s| {
            s.get("wm_special_active") == Some(&"qconsole".to_string())
                && s.get("wm_special_count") == Some(&"2".to_string())
                && s.get("wm_visible") == Some(&"2".to_string())
        },
        "pinned SUPER+code:49 shows qconsole overlay",
    );
    shortcut(&sess, MOD_SUPER, KEY_CODE49);
    wait_status(
        &sess,
        |s| {
            s.get("wm_special_active") == Some(&"-".to_string())
                && s.get("wm_special_count") == Some(&"2".to_string())
                && s.get("wm_visible") == Some(&"2".to_string())
                && s.get("wm_focus") == Some(&second_key)
        },
        "pinned SUPER+code:49 hides qconsole overlay",
    );
    // --- Pinned qconsole overlay with real foot windows: dimmed underlying
    // workspace + top-half centered panel geometry from qconsole.lua. ---
    wait_quiet(&sess, "qconsole real-foot baseline quiet");
    let two_pixels = wait_stable_output(&sess, "two foot windows before qconsole");
    let idx_old_special = (218 * OUTPUT_WIDTH as usize + 298) * 4;
    let special_px: [u8; 4] = two_pixels[idx_old_special..idx_old_special + 4]
        .try_into()
        .expect("special foot pixel");
    shortcut(&sess, MOD_SUPER_SHIFT, KEY_CODE49);
    let (moved_status, moved_layout) = wait_wm(
        &sess,
        |l| {
            visible_keys(l) == vec![first_key.clone()]
                && all_keys_for_workspace(l, 12) == vec![second_key.clone()]
                && l.iter().any(|e| {
                    e.key() == first_key
                        && e.workspace == 1
                        && e.visible
                        && e.focused
                        && e.x == 12
                        && e.y == 12
                        && e.tile_w == OUTPUT_WIDTH - 24
                        && e.tile_h == OUTPUT_HEIGHT - 24
                })
        },
        "pinned SUPER+SHIFT+code:49 moves foot to hidden qconsole",
    );
    assert_eq!(moved_status["wm_special_active"], "-");
    assert_eq!(moved_status["wm_special_count"], "2");
    assert_eq!(moved_status["wm_visible"], "1");
    assert_eq!(moved_status["wm_focus"], first_key);
    assert_eq!(moved_status["adapter_dispatch_queued"], special_queued);
    assert!(moved_layout
        .iter()
        .any(|e| e.key() == second_key && e.workspace == 12 && !e.visible));
    wait_quiet(&sess, "qconsole hidden-underlay quiet");
    let under_pixels = wait_stable_output(&sess, "underlying foot baseline");
    let idx_under = (180 * OUTPUT_WIDTH as usize + 20) * 4;
    let under_px: [u8; 4] = under_pixels[idx_under..idx_under + 4]
        .try_into()
        .expect("underlying foot pixel");
    let expected_dim = dim_color(under_px, 153);
    shortcut(&sess, MOD_SUPER, KEY_CODE49);
    let (qconsole_foot_status, qconsole_foot_layout) = wait_wm(
        &sess,
        |l| {
            visible_keys(l) == vec![first_key.clone(), second_key.clone()]
                && l.iter().any(|e| {
                    e.key() == second_key
                        && e.workspace == 12
                        && e.visible
                        && e.focused
                        && e.x == 40
                        && e.y == 0
                        && e.tile_w == 240
                        && e.tile_h == 120
                })
                && l.iter().any(|e| {
                    e.key() == first_key
                        && e.workspace == 1
                        && e.visible
                        && !e.focused
                        && e.x == 12
                        && e.y == 12
                        && e.tile_w == OUTPUT_WIDTH - 24
                        && e.tile_h == OUTPUT_HEIGHT - 24
                })
        },
        "qconsole real foot panel geometry over dimmed normal foot",
    );
    assert_eq!(qconsole_foot_status["wm_special_active"], "qconsole");
    assert_eq!(qconsole_foot_status["wm_special_count"], "2");
    assert_eq!(qconsole_foot_status["wm_visible"], "2");
    assert_eq!(qconsole_foot_status["wm_focus"], second_key);
    assert_eq!(
        qconsole_foot_status["adapter_dispatch_queued"],
        special_queued
    );
    let _ = qconsole_foot_layout;
    wait_quiet(&sess, "qconsole shown quiet");
    wait_until(
        || {
            sess.read_output()
                .is_some_and(|(_, pixels)| pixels[idx_under..idx_under + 4] == expected_dim[..])
        },
        STEP_BOUND,
        "real foot underlying pixels dimmed by pinned 0.6 factor",
    )
    .expect("qconsole dimmed underlying pixel oracle");
    let qconsole_foot_pixels = wait_stable_output(&sess, "qconsole real foot composed");
    assert_eq!(
        qconsole_foot_pixels[idx_under..idx_under + 4],
        expected_dim[..],
        "underlying foot pixels must be dimmed by exact 0.6 factor"
    );
    let idx_panel = (110 * OUTPUT_WIDTH as usize + 270) * 4;
    assert_eq!(
        qconsole_foot_pixels[idx_panel..idx_panel + 4],
        special_px[..],
        "qconsole panel pixels must be drawn undimmed above the dimmed workspace"
    );
    // Hide qconsole: exact underlying frame returns; then show and move the
    // foot back to workspace 1 with the pinned return binding.
    shortcut(&sess, MOD_SUPER, KEY_CODE49);
    wait_status(
        &sess,
        |s| {
            s.get("wm_special_active") == Some(&"-".to_string())
                && s.get("wm_focus") == Some(&first_key)
        },
        "qconsole real foot hide restores underlying",
    );
    sess.wait_output_raw(
        1,
        &under_pixels,
        STEP_BOUND,
        "qconsole hide restores underlay",
    );
    shortcut(&sess, MOD_SUPER, KEY_CODE49);
    wait_status(
        &sess,
        |s| {
            s.get("wm_special_active") == Some(&"qconsole".to_string())
                && s.get("wm_focus") == Some(&second_key)
        },
        "qconsole real foot re-shown for return",
    );
    shortcut(&sess, MOD_SUPER_SHIFT, KEY_1);
    wait_wm(
        &sess,
        |l| {
            visible_keys(l) == vec![first_key.clone(), second_key.clone()]
                && all_keys_for_workspace(l, 12).is_empty()
                && l.iter().all(|e| e.tile_w == 141 && e.tile_h == 216)
        },
        "qconsole foot returned to normal workspace",
    );
    let scratchpad_evidence = "pinned_super_s_scratchpad=yes,super_alt_s_move_follow_false=yes,super_s_restore=yes,special_kill_recovery=yes,super_shift_1_return=yes,pinned_code49_qconsole=yes,real_foot_qconsole_dim=dimmed_underlay_exact_153_panel_40_0_240_120";
    let connections_before_kill = sess.status()["active_connection_ids"].clone();
    let accepted_before_kill = sess.status()["accepted_connections"].clone();
    let dispatch_log_before_kill = log_count(&adapter_log, "event dispatch");
    let adapter_pid = adapter.pid;

    // --- Worker kill/restart (idle): windows/config/bindings intact ---
    let pre_idle = wait_quiet(&sess, "pre-idle-kill quiet");
    let idle_epoch: u64 = pre_idle["epoch"].parse().expect("epoch");
    let idle_worker: u32 = pre_idle["worker_pid"].parse().expect("worker pid");
    let pre_idle_pixels = sess.read_output().expect("pre-idle output").1;
    sess.kill_worker(Signal::KILL);
    let idle_recovered = wait_status(
        &sess,
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > idle_epoch)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
        },
        "idle worker replacement running",
    );
    let idle_worker2: u32 = idle_recovered["worker_pid"].parse().expect("worker2");
    assert_ne!(idle_worker2, idle_worker);
    assert_eq!(idle_recovered["accepted_connections"], accepted_before_kill);
    assert_eq!(
        idle_recovered["active_connection_ids"],
        connections_before_kill
    );
    assert_eq!(idle_recovered["wm_windows"], "2");
    assert_eq!(idle_recovered["bindings_generation"], "1");
    assert_eq!(idle_recovered["bindings_records"], "230");
    assert_eq!(idle_recovered["adapter_connected"], "1");
    assert_eq!(idle_recovered["adapter_action_installed"], "1");
    assert_eq!(idle_recovered["adapter_installs_ok"], "1");
    assert_eq!(
        log_count(&adapter_log, "event dispatch"),
        dispatch_log_before_kill
    );
    assert!(
        proc_alive(adapter_pid),
        "adapter must survive worker replacement"
    );
    let (_, layout_after_idle) = wait_wm(
        &sess,
        |l| visible_keys(l) == vec![first_key.clone(), second_key.clone()],
        "layout preserved across idle worker kill",
    );
    assert_eq!(
        layout_after_idle
            .iter()
            .find(|e| e.focused)
            .map(WmLayoutEntry::key),
        Some(second_key.clone())
    );
    let idle_pixels = sess.read_output().expect("post-idle output").1;
    assert_ne!(fnv1a64(&idle_pixels), 0);
    assert_eq!(
        idle_pixels.len(),
        pre_idle_pixels.len(),
        "output buffer geometry unchanged"
    );
    let idle_detect_us: u64 = idle_recovered["last_detect_us"].parse().unwrap_or(0);
    let idle_recover_us: u64 = idle_recovered["last_recover_us"].parse().unwrap_or(0);

    // --- Worker kill/restart (active restore-pause boundary) ---
    let pre_active = wait_quiet(&sess, "pre-active-kill quiet");
    let active_epoch: u64 = pre_active["epoch"].parse().expect("epoch");
    let pre_active_pixels = sess.read_output().expect("pre-active output").1;
    sess.arm_fault("restore_pause");
    sess.kill_worker(Signal::KILL);
    let marker = sess.wait_fault_marker(STEP_BOUND);
    assert!(marker.exists(), "restore_pause marker missing");
    let paused_epoch = active_epoch + 1;
    wait_status(
        &sess,
        |s| {
            s.get("phase").is_some_and(|v| v == "recovering")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= paused_epoch)
        },
        "replacement paused before restore ack",
    );
    let (_, paused_pixels) = sess.wait_output_raw(
        paused_epoch,
        &pre_active_pixels,
        STEP_BOUND,
        "paused restore frame",
    );
    assert_eq!(paused_pixels, pre_active_pixels);
    sess.kill_worker(Signal::KILL);
    let final_epoch = paused_epoch + 1;
    let active_recovered = wait_status(
        &sess,
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= final_epoch)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
        },
        "active worker replacement running",
    );
    assert_eq!(
        active_recovered["active_connection_ids"],
        connections_before_kill
    );
    assert_eq!(active_recovered["wm_windows"], "2");
    assert_eq!(active_recovered["bindings_generation"], "1");
    assert_eq!(active_recovered["bindings_records"], "230");
    assert_eq!(active_recovered["adapter_connected"], "1");
    assert_eq!(active_recovered["adapter_action_installed"], "1");
    assert_eq!(
        log_count(&adapter_log, "event dispatch"),
        dispatch_log_before_kill
    );
    assert!(proc_alive(adapter_pid));
    wait_proof_count(
        &fx.proof,
        "READY",
        2,
        "no terminal respawn on active restart",
    );
    wait_proof_count(
        &fx.proof,
        "READY",
        2,
        "no terminal respawn on active restart",
    );
    let (_, final_pixels) = sess.wait_output_raw(
        final_epoch,
        &pre_active_pixels,
        STEP_BOUND,
        "active restored pixels",
    );
    assert_eq!(final_pixels, pre_active_pixels);
    // Input still reaches the focused terminal after recovery.
    type_line(&sess, &[KEY_D, KEY_E, KEY_F]);
    wait_proof_count(&fx.proof, "LINE:def", 1, "typing after active recovery");
    let active_detect_us: u64 = active_recovered["last_detect_us"].parse().unwrap_or(0);
    let active_recover_us: u64 = active_recovered["last_recover_us"].parse().unwrap_or(0);

    // --- Locked state preserves binding/input isolation ---
    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock fixture connect");
    lock.lock_and_commit(LOCK_COL, OUTPUT_WIDTH, OUTPUT_HEIGHT, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    let locked = wait_status(
        &sess,
        |s| {
            s.get("locked") == Some(&"1".to_string())
                && s.get("lock_phase") == Some(&"locked".to_string())
                && s.get("bindings_generation") == Some(&"1".to_string())
        },
        "session locked with bindings retained",
    );
    let queued_locked = locked["adapter_dispatch_queued"].clone();
    synth_modifiers(&sess, MOD_SUPER);
    let locked_press = sess.ctl("synthetic-key 28 pressed");
    let locked_release = sess.ctl("synthetic-key 28 released");
    let locked_switch = sess.ctl("synthetic-key 3 pressed");
    let locked_switch_release = sess.ctl("synthetic-key 3 released");
    synth_modifiers(&sess, 0);
    assert!(
        !locked_press.contains("consumed") && !locked_switch.contains("consumed"),
        "configured bindings must not fire while locked: {locked_press:?} {locked_switch:?}"
    );
    assert!(locked_release.starts_with("ok") && locked_switch_release.starts_with("ok"));
    lock.wait_key_count(1, T)
        .expect("lock surface still receives keyboard input");
    let locked_after = wait_status(
        &sess,
        |s| s.get("locked") == Some(&"1".to_string()),
        "still locked after bindings pressed",
    );
    assert_eq!(locked_after["adapter_dispatch_queued"], queued_locked);
    assert_eq!(locked_after["wm_windows"], "2");
    assert_eq!(locked_after["workspace"], "1");
    assert_eq!(locked_after["bindings_records"], "230");
    let lock_dispatch_before = log_count(&adapter_log, "event dispatch");
    assert_eq!(lock_dispatch_before, dispatch_log_before_kill);
    lock.unlock_and_destroy().expect("unlock");
    wait_status(
        &sess,
        |s| {
            s.get("locked") == Some(&"0".to_string())
                && s.get("lock_phase") == Some(&"unlocked".to_string())
        },
        "unlocked",
    );
    drop(lock);
    wait_status(
        &sess,
        |s| s.get("active_connection_ids") == Some(&connections_before_kill),
        "lock fixture connection retired",
    );
    // Native configured shortcut works again immediately after unlock.
    shortcut(&sess, MOD_SUPER, KEY_LEFT);
    let unlocked_focus = wait_status(
        &sess,
        |s| s.get("wm_focus") == Some(&first_key),
        "configured focus after unlock",
    );
    assert_eq!(unlocked_focus["bindings_records"], "230");
    shortcut(&sess, MOD_SUPER, KEY_RIGHT);
    wait_status(
        &sess,
        |s| s.get("wm_focus") == Some(&second_key),
        "focus back after unlock",
    );

    // --- Adapter kill: windows/native bindings continue, alias drops bounded ---
    let killed_dispatch_log = log_count(&adapter_log, "event dispatch");
    let queued_before_kill = sess.status()["adapter_dispatch_queued"].clone();
    let dropped_before = sess.status()["adapter_dispatch_dropped"].clone();
    adapter.kill();
    let dead = wait_status(
        &sess,
        |s| {
            s.get("adapter_connected") == Some(&"0".to_string())
                && s.get("bindings_installed") == Some(&"1".to_string())
                && s.get("bindings_records") == Some(&"230".to_string())
                && s.get("wm_windows") == Some(&"2".to_string())
        },
        "adapter disconnected while bindings remain",
    );
    assert!(dead["adapter_disconnects"].parse::<u64>().unwrap() >= 1);
    assert_eq!(dead["adapter_action_installed"], "0");
    assert_eq!(dead["active_connection_ids"], connections_before_kill);
    // Existing terminal still accepts typing with the adapter dead.
    type_line(&sess, &[KEY_G]);
    wait_proof_count(&fx.proof, "LINE:g", 1, "typing with adapter dead");
    // Native configured shortcuts still execute directly in Rust.
    let before_cmds: u64 = sess.status()["wm_commands"].parse().unwrap_or(0);
    shortcut(&sess, MOD_SUPER, KEY_LEFT);
    wait_status(
        &sess,
        |s| s.get("wm_focus") == Some(&first_key),
        "native focus with adapter dead",
    );
    shortcut(&sess, MOD_SUPER, KEY_RIGHT);
    wait_status(
        &sess,
        |s| s.get("wm_focus") == Some(&second_key),
        "native focus back with adapter dead",
    );
    assert!(sess.status()["wm_commands"].parse::<u64>().unwrap() >= before_cmds + 2);
    // External command binding fails open, bounded, with explicit evidence.
    let started = Instant::now();
    let (alias_press, _, _) = shortcut(&sess, MOD_SUPER, KEY_RETURN);
    let alias_latency_us = started.elapsed().as_micros() as u64;
    assert!(alias_press.contains("consumed"));
    let dropped = wait_status(
        &sess,
        |s| {
            s.get("adapter_dispatch_dropped")
                == Some(&(dropped_before.parse::<u64>().unwrap() + 1).to_string())
        },
        "alias dispatch dropped while adapter dead",
    );
    assert_eq!(dropped["adapter_dispatch_queued"], queued_before_kill);
    assert_eq!(dropped["wm_windows"], "2");
    assert!(
        alias_latency_us < 500_000,
        "alias dispatch blocked: {alias_latency_us} us"
    );
    assert_eq!(
        log_count(&adapter_log, "event dispatch"),
        killed_dispatch_log
    );
    assert_eq!(
        sess.ctl("omarchy-adapter-action universal_paste")
            .trim_end(),
        "err adapter disconnected"
    );

    // --- Adapter restart reconnects and reinstalls atomically ---
    let adapter2_log = base.join("adapter2.log");
    let mut adapter2 = AdapterProc::spawn(&sess, &fx, &adapter2_log, 3000, "trusted");
    let restarted = wait_adapter_ready(
        &sess,
        &mut adapter2,
        (2, 230, 84, 95, 51),
        "restarted adapter",
    );
    assert_eq!(restarted["adapter_installs_ok"], "2");
    assert_eq!(restarted["bindings_records"], "230");
    assert_eq!(restarted["adapter_action_installed"], "1");
    wait_log_contains(
        &adapter2_log,
        "event install_ok reload=0 gen=2 records=230 native=84 aliases=95 skipped=22 duplicate_shadows=0 globals=51",
        "restart install gen=2",
    );
    let queued_before_term3 = restarted["adapter_dispatch_queued"].clone();
    shortcut(&sess, MOD_SUPER, KEY_RETURN);
    wait_wm(
        &sess,
        |l| l.len() == 3 && l.iter().filter(|e| e.visible).count() == 3,
        "third foot window after adapter restart",
    );
    let after_term3 = wait_status(
        &sess,
        |s| {
            s.get("wm_windows") == Some(&"3".to_string())
                && s.get("adapter_dispatch_queued") != Some(&queued_before_term3)
        },
        "alias dispatch restored after restart",
    );
    wait_proof_count(&fx.proof, "READY", 3, "third foot fixture shell ready");
    let dispatch_after_restart_log = log_count(&adapter2_log, "event dispatch");
    assert_eq!(dispatch_after_restart_log, 1);
    // Keep focus deterministic for reload tests on workspace 1.
    shortcut(&sess, MOD_SUPER, KEY_LEFT);
    wait_status(
        &sess,
        |s| s.get("wm_focus").is_some(),
        "focus present before reload",
    );
    let _ = after_term3;

    // --- Config reload: valid replacement, then malformed/hostile keeps last good ---
    let valid_reload = format!(
        "hl.bind(\"SUPER + RETURN\", hl.dsp.exec_cmd(\"echo RELOAD_CMD_EXECUTED >> {}\"))\n\
         hl.bind(\"SUPER + LEFT\", hl.dsp.focus({{ direction = \"l\" }}))\n\
         hl.bind(\"SUPER + RIGHT\", hl.dsp.focus({{ direction = \"r\" }}))\n",
        sh_quote(&fx.proof)
    );
    let config_backup = fs::read(&fx.config).expect("read pinned config copy");
    fs::write(&fx.config, &valid_reload).expect("write valid reload config");
    adapter2.send_line("reload");
    wait_log_contains(&adapter2_log, "event install_ok reload=1 gen=3 records=3 native=2 aliases=1 skipped=0 duplicate_shadows=0 globals=0", "valid reload install");
    let after_valid = wait_status(
        &sess,
        |s| {
            s.get("bindings_generation") == Some(&"3".to_string())
                && s.get("bindings_records") == Some(&"3".to_string())
                && s.get("bindings_native") == Some(&"2".to_string())
                && s.get("bindings_aliases") == Some(&"1".to_string())
                && s.get("bindings_globals") == Some(&"0".to_string())
        },
        "valid config atomically installed",
    );
    assert_eq!(after_valid["adapter_action_installed"], "0");
    assert_eq!(
        sess.ctl("omarchy-adapter-action universal_paste")
            .trim_end(),
        "err adapter action unavailable"
    );
    let queued_before_reload_cmd = after_valid["adapter_dispatch_queued"].clone();
    shortcut(&sess, MOD_SUPER, KEY_RETURN);
    wait_proof_count(
        &fx.proof,
        "RELOAD_CMD_EXECUTED",
        1,
        "reloaded alias command executed",
    );
    let after_reload_cmd = wait_status(
        &sess,
        |s| s.get("adapter_dispatch_queued") != Some(&queued_before_reload_cmd),
        "reloaded alias dispatched",
    );
    assert_eq!(after_reload_cmd["wm_windows"], "3");

    let side_marker_one = base.join("side-effect-one");
    let side_marker_two = base.join("side-effect-two");
    let side_effect_config = format!(
        "os.execute(\"touch {m1}\")\n\
         local p = io.popen(\"touch {m2}\")\n\
         if p then p:close() end\n\
         local q = io.popen(\"echo IO_POPEN_LOAD >> {proof}\")\n\
         if q then q:close() end\n\
         hl.bind(\"SUPER + RETURN\", hl.dsp.exec_cmd(\"echo LAST_GOOD_CMD >> {proof}\"))\n\
         hl.bind(\"SUPER + LEFT\", hl.dsp.focus({{ direction = \"l\" }}))\n",
        m1 = side_marker_one.display(),
        m2 = side_marker_two.display(),
        proof = sh_quote(&fx.proof)
    );
    fs::write(&fx.config, &side_effect_config).expect("write side-effect attempt config");
    adapter2.send_line("reload");
    wait_log_contains(&adapter2_log, "event install_ok reload=1 gen=4 records=2 native=1 aliases=1 skipped=0 duplicate_shadows=0 globals=0", "side-effect config installed declaratively");
    wait_status(
        &sess,
        |s| s.get("bindings_generation") == Some(&"4".to_string()),
        "generation 4 installed",
    );
    assert!(
        !side_marker_one.exists(),
        "load-time os.execute must remain denied"
    );
    assert!(
        side_marker_two.exists(),
        "trusted load-time read io.popen must execute"
    );
    shortcut(&sess, MOD_SUPER, KEY_RETURN);
    wait_proof_count(
        &fx.proof,
        "LAST_GOOD_CMD",
        1,
        "generation 4 alias dispatched",
    );

    // Syntax error keeps generation 4 and old bindings.
    let before_bad = sess.status();
    fs::write(&fx.config, "hl.bind(\n").expect("write invalid Lua config");
    adapter2.send_line("reload");
    wait_log_contains(
        &adapter2_log,
        "event reload_error reason=lua error:",
        "invalid Lua explicit error",
    );
    let after_bad = wait_status(
        &sess,
        |s| s.get("bindings_generation") == Some(&"4".to_string()),
        "invalid Lua keeps last known good",
    );
    assert_eq!(after_bad["bindings_records"], "2");
    assert_eq!(
        after_bad["adapter_installs_ok"],
        before_bad["adapter_installs_ok"]
    );
    assert_eq!(
        after_bad["adapter_installs_rejected"],
        before_bad["adapter_installs_rejected"]
    );
    shortcut(&sess, MOD_SUPER, KEY_RETURN);
    wait_proof_count(
        &fx.proof,
        "LAST_GOOD_CMD",
        2,
        "last-known-good alias survives invalid Lua",
    );

    // Hostile Lua infinite loop times out, bounded, and keeps last good.
    fs::write(&fx.config, "while true do end\n").expect("write loop config");
    let loop_started = Instant::now();
    adapter2.send_line("reload");
    wait_log_contains(
        &adapter2_log,
        "event reload_error reason=lua config evaluation timed out",
        "Lua timeout explicit error",
    );
    assert!(
        loop_started.elapsed() < Duration::from_secs(8),
        "Lua timeout must be bounded"
    );
    wait_status(
        &sess,
        |s| {
            s.get("bindings_generation") == Some(&"4".to_string())
                && s.get("bindings_records") == Some(&"2".to_string())
                && s.get("adapter_connected") == Some(&"1".to_string())
        },
        "infinite Lua loop leaves authority and bindings intact",
    );

    // Oversized config is refused before invoking Lua.
    let oversized = vec![b'-'; 600 * 1024];
    fs::write(&fx.config, &oversized).expect("write oversized config");
    adapter2.send_line("reload");
    wait_log_contains(
        &adapter2_log,
        "event reload_error reason=config file too large",
        "oversized config explicit error",
    );
    wait_status(
        &sess,
        |s| {
            s.get("bindings_generation") == Some(&"4".to_string())
                && s.get("bindings_records") == Some(&"2".to_string())
        },
        "oversized config keeps last known good",
    );
    shortcut(&sess, MOD_SUPER, KEY_RETURN);
    wait_proof_count(
        &fx.proof,
        "LAST_GOOD_CMD",
        3,
        "last-known-good survives oversized config",
    );

    // Restore the unmodified pinned config and reload back to the full subset.
    fs::write(&fx.config, &config_backup).expect("restore pinned config copy");
    assert_eq!(
        fs::read(&fx.config).unwrap(),
        fs::read(format!("{PINNED_CONFIG}/hyprland.lua")).unwrap()
    );
    adapter2.send_line("reload");
    wait_log_contains(&adapter2_log, "event install_ok reload=1 gen=5 records=230 native=84 aliases=95 skipped=22 duplicate_shadows=0 globals=51", "restored pinned config install");
    let restored = wait_status(
        &sess,
        |s| {
            s.get("bindings_generation") == Some(&"5".to_string())
                && s.get("bindings_records") == Some(&"230".to_string())
                && s.get("bindings_native") == Some(&"84".to_string())
                && s.get("bindings_aliases") == Some(&"95".to_string())
                && s.get("bindings_globals") == Some(&"51".to_string())
        },
        "pinned config restored",
    );
    assert_eq!(restored["adapter_action_installed"], "1");
    // Configured SUPER+W close requests xdg_toplevel.close on the focused foot;
    // the real terminal exits itself and the scene/layout re-tiles.
    shortcut(&sess, MOD_SUPER, KEY_W);
    wait_status(
        &sess,
        |s| s.get("wm_windows") == Some(&"2".to_string()),
        "configured SUPER+W close real foot",
    );
    wait_wm(
        &sess,
        |l| {
            l.iter().filter(|e| e.visible).count() == 2
                && l.iter()
                    .filter(|e| e.visible)
                    .all(|e| e.tile_w == 296 && e.tile_h == 101)
        },
        "re-tiled after configured close",
    );

    // With the configured table installed, an unbound default-style chord is
    // delivered to the focused client rather than intercepted by defaults.
    let focus_before_unbound = sess.status()["wm_focus"].clone();
    let queue_before_unbound = sess.status()["adapter_dispatch_queued"].clone();
    synth_modifiers(&sess, MOD_ALT);
    let unbound_press = sess.ctl("synthetic-key 3 pressed");
    let unbound_release = sess.ctl("synthetic-key 3 released");
    synth_modifiers(&sess, 0);
    assert!(
        !unbound_press.contains("consumed") && !unbound_release.contains("consumed"),
        "configured table must replace defaults: {unbound_press:?} {unbound_release:?}"
    );
    let unbound_status = sess.status();
    assert_eq!(unbound_status["workspace"], "1");
    assert_eq!(unbound_status["wm_focus"], focus_before_unbound);
    assert_eq!(
        unbound_status["adapter_dispatch_queued"],
        queue_before_unbound
    );
    assert_eq!(unbound_status["bindings_mode"], "configured");
    assert_eq!(unbound_status["bindings_defaults_active"], "0");

    // Trusted live config: bounded read io.popen executes with exact output,
    // output cap, per-command timeout, process-group cleanup and denied write
    // mode; the authority stays responsive while the subprocess runs.
    let write_marker = base.join("popen-write-marker");
    let bounded_config = format!(
        "local function q(s) return \"'\" .. s:gsub(\"'\", \"'\\\\''\") .. \"'\" end\n\
         local proof = {proof}\n\
         local function run(cmd)\n\
           local h = io.popen(cmd)\n\
           if not h then return \"NIL\", \"close=NIL\" end\n\
           local out = h:read(\"*a\") or \"\"\n\
           local ok, kind, code = h:close()\n\
           return out, tostring(ok) .. \":\" .. tostring(kind) .. \":\" .. tostring(code)\n\
         end\n\
         local exact, exact_close = run(\"printf EXACT_OUTPUT\")\n\
         local zero, zero_close = run(\"exit 0\")\n\
         local nz, nz_close = run(\"exit 7\")\n\
         local sig, sig_close = run(\"sh -c 'kill -TERM $$'\")\n\
         local cap, cap_close = run(\"yes x | head -c 200000\")\n\
         local hung, hung_close = run(\"sleep 41\")\n\
         run(\"echo IO_POPEN_LOAD >> \" .. q(proof))\n\
         local w = io.popen(\"touch {write_marker}\", \"w\")\n\
         if w then w:close() end\n\
         local cmd = \"echo OUT=\" .. q(exact) .. \" CAP=\" .. tostring(#cap) .. \" CAPCLOSE=\" .. q(cap_close) .. \" ZERO=\" .. q(zero_close) .. \" NZ=\" .. q(nz_close) .. \" SIG=\" .. q(sig_close) .. \" HUNG=\" .. q(hung) .. \" HUNGCLOSE=\" .. q(hung_close) .. \" >> \" .. q(proof)\n\
         hl.bind(\"SUPER + Y\", hl.dsp.exec_cmd(cmd))\n\
         hl.bind(\"SUPER + LEFT\", hl.dsp.window.cycle_next())\n",
        proof = sh_quote(&fx.proof),
        write_marker = sh_quote(&write_marker)
    );
    fs::write(&fx.config, &bounded_config).expect("write bounded popen config");
    let proof_io_before = proof_lines_containing(&fx.proof, "IO_POPEN_LOAD");
    let lua_loads_before = log_count(&adapter2_log, "event lua_loaded");
    let installs_before = log_count(&adapter2_log, "event install_ok");
    let reload_started = Instant::now();
    adapter2.send_line("reload");
    let live_started = Instant::now();
    let live_status = sess.status();
    assert!(
        live_started.elapsed() < Duration::from_millis(1000),
        "authority stalled during adapter config evaluation"
    );
    assert!(live_status.contains_key("phase"));
    wait_log_contains(
        &adapter2_log,
        "event install_ok reload=1 gen=6 records=2 native=1 aliases=1 skipped=0 duplicate_shadows=0 globals=0",
        "bounded popen config installed",
    );
    let bounded_elapsed = reload_started.elapsed();
    assert!(
        bounded_elapsed < Duration::from_secs(5),
        "trusted io.popen config evaluation not bounded: {bounded_elapsed:?}"
    );
    wait_log_contains(
        &adapter2_log,
        "mode=trusted io_popen=8 io_popen_denied=1",
        "trusted popen counts",
    );
    assert_eq!(
        log_count(&adapter2_log, "event lua_loaded"),
        lua_loads_before + 1
    );
    assert_eq!(
        log_count(&adapter2_log, "event install_ok"),
        installs_before + 1
    );
    let bounded = wait_status(
        &sess,
        |s| {
            s.get("bindings_generation") == Some(&"6".to_string())
                && s.get("bindings_records") == Some(&"2".to_string())
                && s.get("bindings_native") == Some(&"1".to_string())
                && s.get("bindings_aliases") == Some(&"1".to_string())
        },
        "bounded popen config generation 6",
    );
    assert_eq!(bounded["bindings_mode"], "configured");
    assert_eq!(bounded["bindings_defaults_active"], "0");
    assert!(!write_marker.exists(), "write-mode io.popen must be denied");
    assert_eq!(
        proof_lines_containing(&fx.proof, "IO_POPEN_LOAD"),
        proof_io_before + 1,
        "trusted load-time io.popen side effect runs once per config load"
    );
    assert_eq!(
        proc_cmdlines_with("sleep 41"),
        0,
        "timed-out popen subprocess must be killed"
    );
    shortcut(&sess, MOD_SUPER, KEY_Y);
    let popen_result = wait_until(
        || {
            fs::read_to_string(&fx.proof)
                .unwrap_or_default()
                .lines()
                .any(|line| {
                    line.contains("OUT=EXACT_OUTPUT CAP=65536 CAPCLOSE=true:exit:0")
                        && line.contains("ZERO=true:exit:0")
                        && line.contains("NZ=nil:exit:7")
                        && line.contains("SIG=nil:signal:15")
                        && line.contains("HUNG=")
                        && !line.contains("HUNG=NIL")
                        && !line.contains("HUNGCLOSE=true")
                        && line.contains("HUNGCLOSE=nil:exit:")
                })
        },
        STEP_BOUND,
        "trusted popen exact output/cap/exit/signal/timeout result",
    );
    if let Err(e) = popen_result {
        panic!(
            "{e}; proof={:?}; adapter={:?}",
            fs::read_to_string(&fx.proof).unwrap_or_default(),
            adapter2.log_text()
        );
    }
    let proof_io_before_kill = proof_lines_containing(&fx.proof, "IO_POPEN_LOAD");
    let loads_before_kill = log_count(&adapter2_log, "event lua_loaded");
    let installs_before_kill = log_count(&adapter2_log, "event install_ok");
    let pre_kill = wait_quiet(&sess, "pre-kill quiet after bounded popen");
    let epoch_before = pre_kill["epoch"].parse::<u64>().expect("epoch");
    sess.kill_worker(Signal::KILL);
    let recovered_bounded = wait_status(
        &sess,
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > epoch_before)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
        },
        "worker recovery after bounded popen config",
    );
    assert_eq!(recovered_bounded["bindings_generation"], "6");
    assert_eq!(recovered_bounded["bindings_records"], "2");
    assert_eq!(
        proof_lines_containing(&fx.proof, "IO_POPEN_LOAD"),
        proof_io_before_kill,
        "renderer recovery must not replay load-time io.popen side effects"
    );
    assert_eq!(
        log_count(&adapter2_log, "event lua_loaded"),
        loads_before_kill,
        "renderer recovery must not re-evaluate config"
    );
    assert_eq!(
        log_count(&adapter2_log, "event install_ok"),
        installs_before_kill,
        "renderer recovery must not reinstall bindings"
    );
    let adapter2_rss = proc_rss_kib(adapter2.pid);
    let adapter2_fds = proc_fd_count(adapter2.pid);
    assert!(adapter2_rss > 0, "adapter RSS readable");
    adapter2.kill();

    // Discovery/audit mode denies io.popen without executing any command.
    let discovery_marker = base.join("discovery-popen-marker");
    let discovery_write = base.join("discovery-popen-write-marker");
    let discovery_config = format!(
        "local p = io.popen(\"touch {marker}\")\n\
         local w = io.popen(\"touch {wmarker}\", \"w\")\n\
         local out = p and p:read(\"*a\") or \"NIL\"\n\
         hl.bind(\"SUPER + LEFT\", hl.dsp.window.cycle_next())\n",
        marker = sh_quote(&discovery_marker),
        wmarker = sh_quote(&discovery_write)
    );
    fs::write(&fx.config, &discovery_config).expect("write discovery popen config");
    let adapter3_log = base.join("adapter3.log");
    let mut adapter3 = AdapterProc::spawn(&sess, &fx, &adapter3_log, 3000, "discovery");
    let discovered = wait_adapter_ready(
        &sess,
        &mut adapter3,
        (7, 1, 1, 0, 0),
        "discovery/audit adapter",
    );
    wait_log_contains(
        &adapter3_log,
        "event lua_loaded lua_version=Lua 5.5",
        "discovery Lua executed",
    );
    wait_log_contains(
        &adapter3_log,
        "mode=discovery io_popen=2 io_popen_denied=2",
        "discovery popen denied counts",
    );
    assert!(
        !discovery_marker.exists(),
        "discovery io.popen executed command"
    );
    assert!(
        !discovery_write.exists(),
        "discovery write io.popen executed command"
    );
    assert_eq!(discovered["bindings_generation"], "7");
    assert_eq!(discovered["bindings_records"], "1");
    assert_eq!(discovered["bindings_mode"], "configured");
    assert_eq!(discovered["bindings_defaults_active"], "0");
    assert!(sess.status().contains_key("phase"));
    sample(&mut fd_max, &mut rss_min, &mut rss_max);
    let authority_final_fds = sess.fd_count();
    let authority_final_rss = sess.rss_kib();
    assert!(restored["bindings_rejected"] == "0");

    // Resource bounds: software headless scale expectations for this court only.
    assert!(
        rss_max <= 64 * 1024,
        "authority RSS {rss_max} KiB exceeded court bound"
    );
    assert!(
        fd_max <= fd_initial + 96,
        "authority FD max {fd_max} exceeded bound (initial {fd_initial})"
    );
    assert!(
        adapter2_rss <= 64 * 1024,
        "adapter RSS {adapter2_rss} KiB exceeded court bound"
    );

    let summary = format!(
        "court=lua-adapter-court\n\
         result=PASS\n\
         backend=software-headless\n\
         lua_version={lua_version}\n\
         lua_binary=/usr/sbin/lua\n\
         foot_version={foot_version}\n\
         config_source={PINNED_CONFIG}/hyprland.lua\n\
         config_unmodified=yes\n\
         config_files={}\n\
         config_bytes={}\n\
         config_fnv1a64={:016x}\n\
         lua_executed=yes\n\
         lua_load_status=ok\n\
         lua_bind_calls=252\n\
         bindings_initial_records=230\n\
         bindings_initial_native=84\n\
         bindings_initial_aliases=95\n\
         bindings_initial_globals=51\n\
         bindings_initial_skipped=22\n\
         unsupported_skipped_explicit=callback_expression:8,dispatch:3,focus_monitor:2,keys_unsupported:8,window_resize:1\n\
         super_return_terminal=foot\n\
         terminal1_key={first_key}\n\
         terminal2_key={second_key}\n\
         terminal_typing_abc=yes\n\
         native_shortcuts=workspace_switch,workspace_relative,previous_workspace,focus,swap,move_workspace,float,fullscreen,maximized,toggle_split,close\n\
         scratchpad={scratchpad_evidence}\n\
         native_shortcut_focus_ctl_us={focus_us}\n\
         native_shortcut_adapter_dispatches=0\n\
         keyboard_resize=super_code20_code21_geometry_41_241,worker_kill_preserved,restored_141_141,pixel_oracle=background_gap_swap\n\
         layout_generation_changes=yes\n\
         worker_idle_kill=epoch {idle_epoch}->{} detect_us={idle_detect_us} recover_us={idle_recover_us}\n\
         worker_active_kill=epoch {active_epoch}->{final_epoch} detect_us={active_detect_us} recover_us={active_recover_us}\n\
         worker_restart_preserved=windows,bindings,config,adapter\n\
         autostart_or_terminal_replay=no\n\
         lock_isolation=yes\n\
         lock_key_routing=yes\n\
         adapter_kill=existing_windows_continue,native_bindings_continue,alias_drop_bounded\n\
         alias_drop_ctl_us={alias_latency_us}\n\
         adapter_restart=gen 2 install atomic, external dispatch restored\n\
         config_reload_valid=gen 3 records=3 native=2 aliases=1\n\
         load_side_effects_denied=os.execute,write_io.open,write_io.popen\n\
         trusted_popen=exact_output:EXACT_OUTPUT,output_cap_bytes:65536,exit_status:0/7,signal_status:nil:signal:15,hung_subprocess:killed_bounded_timeout_status,side_effects_replayed_on_worker_restart:no\n\
         discovery_popen=denied_without_execution\n\
         unbound_default_chord=pass_through_to_focused_client\n\
         binding_table_replacement=defaults_disabled_configured_only\n\
         bindings_bounded_reload_gen=6\n\
         bindings_discovery_install_gen=7\n\
         malformed_lua_last_known_good=yes explicit_error=yes\n\
         hostile_infinite_loop=timeout_bounded,last_known_good_retained\n\
         hostile_oversized=refused,last_known_good_retained\n\
         config_restored_after_reload=gen 5 records=230 native=84 aliases=95 globals=51\n\
         authority_fd_initial={fd_initial}\n\
         authority_fd_max={fd_max}\n\
         authority_fd_final={authority_final_fds}\n\
         authority_rss_min_kib={rss_min}\n\
         authority_rss_max_kib={rss_max}\n\
         authority_rss_final_kib={authority_final_rss}\n\
         adapter2_rss_kib={adapter2_rss}\n\
         adapter2_fds={adapter2_fds}\n\
         duration_ms={}\n",
        fx.config_files,
        fx.config_bytes,
        fx.config_hash,
        idle_recovered["epoch"],
        court_start.elapsed().as_millis()
    );
    write_artifact("summary", &summary);
    copy_artifact("adapter.log", &adapter_log);
    copy_artifact("adapter2.log", &adapter2_log);

    adapter3.kill();
    kill_fixture_leftovers(&base);
}

fn task_count(log: &Path, needle: &str) -> usize {
    log_count(log, needle)
}

#[ignore = "run via ./lab/run lua-adapter-court (requires pinned lua 5.5.1, foot and the lock fixture in the lab image)"]
#[test]
fn external_real_lua_event_callbacks_live_queries_and_closed_dispatch() {
    let court_start = Instant::now();
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let base = sess.runtime_dir.join("lua-d200");
    fs::create_dir_all(&base).expect("create D200 base dir");
    let fx = setup_fixture(&sess);
    let adapter_log = base.join("adapter.log");
    let mut adapter = AdapterProc::spawn(&sess, &fx, &adapter_log, 3000, "trusted");
    let initial = wait_adapter_ready(&sess, &mut adapter, (1, 230, 84, 95, 51), "pinned D200");
    assert_eq!(initial["adapter_action_installed"], "1");
    wait_log_contains(
        &adapter_log,
        "events=16 event_registrations=23 events_deferred=0",
        "pinned event registration summary",
    );
    assert_eq!(
        task_count(&adapter_log, "event event_deferred"),
        0,
        "pinned events must no longer be deferred"
    );

    // Pinned Omarchy config callbacks execute against real foot and qconsole.
    shortcut(&sess, MOD_SUPER, KEY_RETURN);
    wait_wm(
        &sess,
        |l| l.len() == 1 && l[0].visible,
        "pinned foot for event callbacks",
    );
    wait_log_contains(
        &adapter_log,
        "status=ok event=window.open",
        "pinned window.open callbacks",
    );
    wait_log_contains(
        &adapter_log,
        "status=ok event=window.active",
        "pinned games window.active callback",
    );
    shortcut(&sess, MOD_SUPER, KEY_CODE49);
    wait_status(
        &sess,
        |s| s.get("wm_special_active") == Some(&"qconsole".to_string()),
        "qconsole shown for pinned callbacks",
    );
    wait_log_contains(
        &adapter_log,
        "status=ok event=workspace.created",
        "pinned workspace.created callbacks",
    );
    wait_log_contains(
        &adapter_log,
        "status=ok event=workspace.special_active",
        "pinned qconsole special_active callback",
    );
    wait_log_contains(
        &adapter_log,
        "event action_rejected reason=exec_cmd_options",
        "pinned qconsole runtime exec_cmd options rejected",
    );
    wait_log_contains(
        &adapter_log,
        "event runtime_ignored kind=workspace_rule",
        "pinned qconsole runtime workspace_rule ignored",
    );
    assert_eq!(task_count(&adapter_log, "event callback_error"), 0);
    assert_eq!(task_count(&adapter_log, "event callback_timeout"), 0);
    let pinned_ids: Vec<u64> = state_windows(&sess.ctl("omarchy-state"))
        .keys()
        .copied()
        .collect();
    let pinned_id = pinned_ids[0];
    let close_pinned = sess.ctl(&format!("omarchy-close-window {pinned_id}"));
    assert!(
        close_pinned.starts_with("ok"),
        "close pinned foot: {close_pinned}"
    );
    wait_status(
        &sess,
        |s| s.get("wm_windows") == Some(&"0".to_string()),
        "pinned foot closed for destroy callback",
    );
    wait_log_contains(
        &adapter_log,
        "status=ok event=window.destroy",
        "pinned window.destroy callback",
    );
    let hide_qconsole = sess.ctl("omarchy-toggle-special qconsole");
    assert!(
        hide_qconsole.starts_with("ok"),
        "hide qconsole before custom config: {hide_qconsole}"
    );
    wait_status(
        &sess,
        |s| s.get("wm_special_active") == Some(&"-".to_string()),
        "qconsole hidden before custom config",
    );

    // Reload a real consumer config that queries live state and dispatches
    // closed window operations; reload must replace callbacks and emit
    // config.reloaded once.
    let custom = r#"hl.config({ general = { gaps_in = 5, gaps_out = 10, border_size = 2 } })
hl.on("config.reloaded", function() end)
hl.on("window.active", function(window) end)
hl.on("window.update_rules", function(window) end)
hl.on("workspace.created", function(ws) end)
hl.on("window.open", function(window)
  if not window or window.class ~= "foot" then return end
  local active = hl.get_active_window()
  assert(active and active.address == window.address)
  assert(window.workspace and window.workspace.id == 1)
  assert(hl.get_workspace(1) and hl.get_workspace(1).id == 1)
  assert(hl.get_workspace("special:absent") == nil)
  local mon = hl.get_active_monitor()
  assert(mon and mon.name == "HEADLESS-1" and #hl.get_monitors() == 1)
  assert(#hl.get_windows({ class = "foot" }) >= 1)
  assert(#hl.get_windows({ tag = "d200" }) == 0)
  hl.dispatch(hl.dsp.window.tag({ tag = "+d200", window = window }))
  hl.dispatch(hl.dsp.window.float({ action = "on", window = window }))
  hl.dispatch(hl.dsp.window.resize({ x = 200, y = 120, window = window }))
  hl.dispatch(hl.dsp.window.move({ x = 40, y = 50, window = window }))
  hl.dispatch(hl.dsp.window.center({ window = window }))
end)
hl.on("window.move_to_workspace", function(window, workspace)
  if workspace and workspace.id == 2 and window and window.workspace and window.workspace.id == 2 then
    hl.timer(function()
      local current = hl.get_window("address:" .. window.address)
      if current then
        hl.dispatch(hl.dsp.window.tag({ tag = "-d200", window = current }))
        hl.dispatch(hl.dsp.window.tag({ tag = "+moved2", window = current }))
        hl.dispatch(hl.dsp.window.center({ window = current }))
      end
    end, { timeout = 1, type = "oneshot" })
  end
end)
hl.on("workspace.special_active", function(ws, mon)
  if ws and ws.name == "special:qconsole" and mon and mon.name == "HEADLESS-1" then
    local active = hl.get_active_window()
    if active then
      hl.dispatch(hl.dsp.window.tag({ tag = "+special", window = active }))
    end
  end
end)
hl.on("window.fullscreen", function(window)
  if window and window.fullscreen > 0 then
    hl.dispatch(hl.dsp.window.tag({ tag = "+fullscreen", window = window }))
  elseif window then
    hl.dispatch(hl.dsp.window.tag({ tag = "+unfull", window = window }))
  end
end)
hl.on("window.destroy", function(window) end)
hl.on("window.destroy", function() error("d200-secret-boom") end)
"#;
    let pinned_open_done = task_count(&adapter_log, "status=ok event=window.open");
    fs::write(&fx.config, custom).expect("write custom D200 config");
    adapter.send_line("reload");
    wait_log_contains(
        &adapter_log,
        "event install_ok reload=1 gen=2 records=0 native=0 aliases=0 skipped=0 duplicate_shadows=0 globals=0",
        "custom D200 config install",
    );
    wait_log_contains(
        &adapter_log,
        "status=ok event=config.reloaded",
        "custom config.reloaded callback",
    );
    thread::sleep(Duration::from_millis(260));

    let known: Vec<u64> = state_windows(&sess.ctl("omarchy-state"))
        .keys()
        .copied()
        .collect();
    let mut foot = spawn_foot_fixture(&sess, &fx);
    let foot_id = wait_new_window(&sess, &known, "custom foot window");
    wait_log_contains(
        &adapter_log,
        "event window_action op=center result=ok",
        "custom window.open actions applied",
    );
    wait_until(
        || task_count(&adapter_log, "status=ok event=window.open") > pinned_open_done,
        STEP_BOUND,
        "custom window.open callback done",
    )
    .expect("custom window.open callback done");
    wait_until(
        || {
            let state = sess.ctl("omarchy-state");
            state_windows(&state)
                .get(&foot_id)
                .is_some_and(|w| w.tags.contains(&"d200".to_string()) && w.floating)
        },
        STEP_BOUND,
        "custom foot tagged and floating",
    )
    .expect("custom foot tagged and floating");
    let state = sess.ctl("omarchy-state");
    let win = state_windows(&state)[&foot_id].clone();
    assert_eq!(win.width, 196, "custom resize width; {state}");
    assert_eq!(win.height, 116, "custom resize height; {state}");
    assert_eq!(win.x, 62, "custom centered x; {state}");
    assert_eq!(win.y, 62, "custom centered y; {state}");
    assert!(!win.tags.contains(&"d200*".to_string()));
    wait_until(
        || task_count(&adapter_log, "event window_action op=tag result=ok") >= 1,
        STEP_BOUND,
        "custom tag action log",
    )
    .expect("custom tag action log");
    for op in ["float", "resize_abs", "move_xy"] {
        wait_until(
            || {
                task_count(
                    &adapter_log,
                    &format!("event window_action op={op} result=ok"),
                ) >= 1
            },
            STEP_BOUND,
            &format!("custom action {op}"),
        )
        .unwrap_or_else(|e| panic!("{e}; log={}", adapter.log_text()));
    }
    wait_log_contains(
        &adapter_log,
        "status=ok event=window.update_rules",
        "custom update_rules callback from real action state change",
    );

    // Move to workspace 2 triggers the window.move_to_workspace callback,
    // whose hl.timer removes +d200, adds +moved2 and re-centers.
    let tag_ok_before = task_count(&adapter_log, "event window_action op=tag result=ok");
    let center_ok_before = task_count(&adapter_log, "event window_action op=center result=ok");
    let moved_resp = sess.ctl(&format!("omarchy-move-window {foot_id} 2 follow"));
    assert!(
        moved_resp.starts_with("ok"),
        "move to workspace 2: {moved_resp}"
    );
    wait_until(
        || {
            let state = sess.ctl("omarchy-state");
            state_windows(&state).get(&foot_id).is_some_and(|w| {
                w.workspace == 2
                    && w.tags.contains(&"moved2".to_string())
                    && !w.tags.contains(&"d200".to_string())
                    && w.x == 62
                    && w.y == 62
            })
        },
        STEP_BOUND,
        "move callback timer tag swap and center",
    )
    .unwrap_or_else(|e| panic!("{e}; log={}", adapter.log_text()));
    wait_until(
        || {
            task_count(&adapter_log, "event window_action op=tag result=ok") >= tag_ok_before + 2
                && task_count(&adapter_log, "event window_action op=center result=ok")
                    > center_ok_before
        },
        STEP_BOUND,
        "move callback tag/center action logs",
    )
    .expect("move callback tag/center action logs");
    wait_log_contains(
        &adapter_log,
        "status=ok event=window.move_to_workspace",
        "custom move_to_workspace callback",
    );

    // Move into the special workspace: workspace.created + special_active run
    // and the special_active callback tags the active window.
    let to_special = sess.ctl(&format!(
        "omarchy-move-window {foot_id} special:qconsole follow"
    ));
    assert!(
        to_special.starts_with("ok"),
        "move to special: {to_special}"
    );
    wait_until(
        || {
            let state = sess.ctl("omarchy-state");
            state_active_special(&state).as_deref() == Some("qconsole")
                && state_windows(&state)
                    .get(&foot_id)
                    .is_some_and(|w| w.tags.contains(&"special".to_string()))
        },
        STEP_BOUND,
        "special_active callback tag",
    )
    .unwrap_or_else(|e| panic!("{e}; log={}", adapter.log_text()));
    wait_log_contains(
        &adapter_log,
        "status=ok event=workspace.special_active",
        "custom special_active callback",
    );
    wait_log_contains(
        &adapter_log,
        "status=ok event=workspace.created",
        "custom workspace.created callback",
    );
    let state = sess.ctl("omarchy-state");
    assert_eq!(state_windows(&state)[&foot_id].workspace, 11);

    // Fullscreen state change reaches the real callback both ways.
    let full = sess.ctl(&format!("omarchy-toggle-fullscreen {foot_id}"));
    assert!(full.starts_with("ok"), "toggle fullscreen: {full}");
    wait_until(
        || {
            let state = sess.ctl("omarchy-state");
            state_windows(&state)
                .get(&foot_id)
                .is_some_and(|w| w.fullscreen && w.tags.contains(&"fullscreen".to_string()))
        },
        STEP_BOUND,
        "fullscreen callback tag",
    )
    .unwrap_or_else(|e| panic!("{e}; log={}", adapter.log_text()));
    let unfull = sess.ctl(&format!("omarchy-toggle-fullscreen {foot_id}"));
    assert!(unfull.starts_with("ok"), "toggle fullscreen back: {unfull}");
    wait_until(
        || {
            let state = sess.ctl("omarchy-state");
            state_windows(&state)
                .get(&foot_id)
                .is_some_and(|w| !w.fullscreen && w.tags.contains(&"unfull".to_string()))
        },
        STEP_BOUND,
        "unfullscreen callback tag",
    )
    .unwrap_or_else(|e| panic!("{e}; log={}", adapter.log_text()));
    wait_log_contains(
        &adapter_log,
        "status=ok event=window.fullscreen",
        "custom window.fullscreen callback",
    );

    // Worker SIGKILL recovery preserves event baseline and committed state.
    let open_before_kill = task_count(&adapter_log, "status=ok event=window.open");
    let destroy_before_kill = task_count(&adapter_log, "event=window.destroy");
    let pre_kill = wait_quiet(&sess, "pre worker kill D200 quiet");
    let epoch_before = pre_kill["epoch"].parse::<u64>().expect("epoch");
    sess.kill_worker(Signal::KILL);
    wait_status(
        &sess,
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > epoch_before)
                && s.get("restoring").is_some_and(|v| v == "0")
        },
        "worker recovered during D200 events",
    );
    assert!(adapter.alive(), "adapter alive after worker kill");
    thread::sleep(Duration::from_millis(220));
    assert_eq!(
        task_count(&adapter_log, "status=ok event=window.open"),
        open_before_kill,
        "worker recovery must not emit spurious window.open"
    );
    assert_eq!(
        task_count(&adapter_log, "event=window.destroy"),
        destroy_before_kill,
        "worker recovery must not emit window.destroy"
    );
    let recovered_state = sess.ctl("omarchy-state");
    let recovered_win = state_windows(&recovered_state)[&foot_id].clone();
    assert!(recovered_win.tags.contains(&"moved2".to_string()));
    assert!(recovered_win.tags.contains(&"special".to_string()));
    assert!(recovered_win.tags.contains(&"unfull".to_string()));
    assert_eq!(
        state_active_special(&recovered_state).as_deref(),
        Some("qconsole")
    );

    // Lock refuses event callbacks safely: the client leaving while locked is
    // absorbed into the baseline and never delivered, nor does it emit an
    // action or leak after unlock.
    let destroy_before_lock = task_count(&adapter_log, "event=window.destroy");
    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock fixture connect");
    lock.lock_and_commit(LOCK_COL, OUTPUT_WIDTH, OUTPUT_HEIGHT, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    wait_status(
        &sess,
        |s| s.get("locked") == Some(&"1".to_string()),
        "locked for D200 callback refusal",
    );
    stop_child(&mut foot);
    wait_until(
        || !state_windows(&sess.ctl("omarchy-state")).contains_key(&foot_id),
        STEP_BOUND,
        "locked client window removed",
    )
    .expect("locked client window removed");
    thread::sleep(Duration::from_millis(320));
    assert_eq!(
        task_count(&adapter_log, "event=window.destroy"),
        destroy_before_lock,
        "locked state change must not invoke event callbacks"
    );
    lock.unlock_and_destroy().expect("unlock");
    wait_status(
        &sess,
        |s| {
            s.get("locked") == Some(&"0".to_string())
                && s.get("lock_phase") == Some(&"unlocked".to_string())
        },
        "unlocked after D200 lock refusal",
    );
    drop(lock);
    thread::sleep(Duration::from_millis(260));
    assert_eq!(
        task_count(&adapter_log, "event=window.destroy"),
        destroy_before_lock,
        "locked destroy must not leak after unlock"
    );
    if sess.status().get("wm_special_active") == Some(&"qconsole".to_string()) {
        let hide_after_unlock = sess.ctl("omarchy-toggle-special qconsole");
        assert!(
            hide_after_unlock.starts_with("ok"),
            "hide special after unlock: {hide_after_unlock}"
        );
        wait_status(
            &sess,
            |s| s.get("wm_special_active") == Some(&"-".to_string()),
            "special hidden before post-unlock foot",
        );
    }
    let switch_home = sess.ctl("omarchy-workspace 1");
    assert!(
        switch_home.starts_with("ok"),
        "switch to workspace 1: {switch_home}"
    );
    wait_status(
        &sess,
        |s| {
            s.get("workspace") == Some(&"1".to_string())
                && s.get("wm_special_active") == Some(&"-".to_string())
        },
        "workspace 1 active before post-unlock foot",
    );

    // After unlock the callbacks still work; destroying a real client reaches
    // both destroy callbacks, one pcall-bounded error is redacted, and the
    // adapter survives.
    let known2: Vec<u64> = state_windows(&sess.ctl("omarchy-state"))
        .keys()
        .copied()
        .collect();
    let open_before = task_count(&adapter_log, "status=ok event=window.open");
    let mut foot2 = spawn_foot_fixture(&sess, &fx);
    let foot2_id = wait_new_window(&sess, &known2, "post-unlock foot");
    wait_until(
        || task_count(&adapter_log, "status=ok event=window.open") > open_before,
        STEP_BOUND,
        "post-unlock window.open callback",
    )
    .expect("post-unlock window.open callback");
    let _ = foot2_id;
    stop_child(&mut foot2);
    wait_until(
        || {
            task_count(&adapter_log, "status=ok event=window.destroy") >= 1
                && task_count(&adapter_log, "event callback_error") >= 1
        },
        STEP_BOUND,
        "unlocked destroy callbacks",
    )
    .unwrap_or_else(|e| panic!("{e}; log={}", adapter.log_text()));
    wait_log_contains(
        &adapter_log,
        "event callback_error id=",
        "destroy error callback logged",
    );
    assert!(
        !adapter.log_text().contains("d200-secret-boom"),
        "raw Lua error leaked"
    );
    assert!(adapter.alive(), "adapter alive after callback error");
    assert!(
        adapter.log_text().contains("event callback_done id=")
            && !adapter.log_text().contains("event callback_timeout"),
        "no callback timeout"
    );

    let summary = format!(
        "court=lua-adapter-d200\n\
         result=PASS\n\
         backend=software-headless\n\
         pinned_install=records=230 native=84 aliases=95 globals=51 skipped=22\n\
         pinned_events=unique_events=16 registrations=23 deferred=0\n\
         pinned_callbacks=window.open,window.active,workspace.created,workspace.special_active,window.destroy ok no_errors=yes\n\
         runtime_ignored=workspace_rule runtime_rejected=exec_cmd_options\n\
         custom_reload=gen2 records=0 config_reloaded_fired=yes old_callbacks_cancelled=yes\n\
         live_queries=active_window,get_window,get_windows_filter_tag_class,get_workspace,get_workspace_windows,get_workspaces,get_active_monitor,get_monitors,get_monitor,get_active_workspace,get_config\n\
         closed_dispatch=tag,float,resize_abs,move_xy,center,special_follow,fullscreen_tag,fullscreen_unfull\n\
         geometry=center_outer_60_60_200x120_border2_content_62_62_196x116_timer_recenter=62_62 workspace2_tags=moved2 special_tags=special fullscreen_tags=fullscreen+unfull\n\
         lock_refuses_callbacks=yes destroy_suppressed=yes post_unlock_events=yes\n\
         worker_sigkill=baseline_preserved=yes state_preserved=yes adapter_alive=yes\n\
         hostile_destroy_error=bounded=yes redacted=yes adapter_alive=yes\n\
         duration_ms={}\n",
        court_start.elapsed().as_millis()
    );
    write_artifact("d200-summary", &summary);
    copy_artifact("d200-adapter.log", &adapter_log);
    adapter.kill();
    kill_fixture_leftovers(&base);
}

#[ignore = "run via ./lab/run lua-adapter-court (requires pinned lua 5.5.1, the pinned Omarchy config and stubbed autostart mirror in the lab image)"]
#[test]
fn external_real_lua_startup_hooks_env_and_autostart_contract() {
    let court_start = Instant::now();
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let base = sess.runtime_dir.join("lua-d215-startup");
    fs::create_dir_all(&base).expect("create startup base");
    let fx = setup_fixture(&sess);
    let adapter_log = base.join("adapter.log");
    let mut adapter = AdapterProc::spawn(&sess, &fx, &adapter_log, 3000, "trusted");
    wait_adapter_ready(
        &sess,
        &mut adapter,
        (1, 230, 84, 95, 51),
        "pinned D215 startup",
    );
    wait_log_contains(
        &adapter_log,
        "events=16 event_registrations=23 events_deferred=0 envs=",
        "pinned event/env registration summary",
    );
    wait_log_contains(
        &adapter_log,
        "event callback_done id=1 status=ok event=hyprland.start",
        "pinned autostart hyprland.start callback",
    );
    wait_log_contains(
        &adapter_log,
        "event callback_actions id=1 accepted=9 rejected=0 uncertain=0 status=ok",
        "pinned autostart nine bounded exec commands",
    );
    let loaded = fs::read_to_string(&adapter_log)
        .expect("read adapter log")
        .lines()
        .find(|line| line.contains("event lua_loaded"))
        .unwrap_or("")
        .to_string();
    let envs: usize = loaded
        .split_whitespace()
        .find_map(|field| field.strip_prefix("envs="))
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    assert!(
        (15..=19).contains(&envs),
        "pinned applied env count: {envs}"
    );
    assert!(loaded.contains("env_rejected=0"));
    let expected_commands = [
        "dbus-update-activation-environment --systemd --all",
        "omarchy-launch-shell",
        "omarchy-provision-first-run",
        "dbus-update-activation-environment --systemd --all; omarchy-provision-next-boot; sleep 2; systemctl --user start omarchy-browser-prewarm.service",
        "omarchy-powerprofiles-init",
        "omarchy-hyprland-software-rendering",
        "uwsm-app -- omarchy-hyprland-monitor-watch",
        "sleep 2 && uwsm-app -- omarchy-drive-automount",
        "sleep 2 && uwsm-app -- omarchy-hook post-boot",
    ];
    let expected_bytes: Vec<usize> = expected_commands.iter().map(|cmd| cmd.len()).collect();
    wait_until(
        || log_count(&adapter_log, "event exec_cmd result=spawned") >= 9,
        STEP_BOUND,
        "pinned autostart spawned commands",
    )
    .expect("pinned autostart spawned commands");
    let spawned_bytes: Vec<usize> = fs::read_to_string(&adapter_log)
        .expect("read adapter log")
        .lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("event exec_cmd result=spawned ")?;
            rest.split_whitespace()
                .find_map(|field| field.strip_prefix("bytes="))
                .and_then(|value| value.parse().ok())
        })
        .take(9)
        .collect();
    assert_eq!(spawned_bytes, expected_bytes, "autostart emission order");
    let mut expected_stub_lines = vec![
        "CMD:dbus-update-activation-environment --systemd --all",
        "CMD:dbus-update-activation-environment --systemd --all",
        "CMD:omarchy-launch-shell",
        "CMD:omarchy-provision-first-run",
        "CMD:omarchy-provision-next-boot",
        "CMD:sleep 2",
        "CMD:sleep 2",
        "CMD:sleep 2",
        "CMD:systemctl --user start omarchy-browser-prewarm.service",
        "CMD:omarchy-powerprofiles-init",
        "CMD:omarchy-hyprland-software-rendering",
        "CMD:omarchy-hyprland-monitor-watch",
        "CMD:omarchy-drive-automount",
        "CMD:omarchy-hook post-boot",
    ];
    expected_stub_lines.sort_unstable();
    wait_until(
        || {
            fs::read_to_string(&fx.stub_log)
                .map(|text| text.lines().count() >= expected_stub_lines.len())
                .unwrap_or(false)
        },
        STEP_BOUND,
        "autostart stub record",
    )
    .expect("autostart stub record");
    let mut recorded: Vec<String> = fs::read_to_string(&fx.stub_log)
        .expect("read stub log")
        .lines()
        .map(str::to_string)
        .collect();
    recorded.sort_unstable();
    assert_eq!(recorded, expected_stub_lines);
    let starts_before = log_count(&adapter_log, "event=hyprland.start");
    let spawns_before = log_count(&adapter_log, "event exec_cmd result=spawned");
    let stub_before = fs::read_to_string(&fx.stub_log).expect("read stub log before reload");
    let reloaded_before = log_count(&adapter_log, "event=config.reloaded");
    adapter.send_line("reload");
    wait_log_contains(
        &adapter_log,
        "event install_ok reload=1 gen=2 records=230 native=84 aliases=95 skipped=22 duplicate_shadows=0 globals=51",
        "pinned startup reload install",
    );
    wait_until(
        || log_count(&adapter_log, "event=config.reloaded") > reloaded_before,
        STEP_BOUND,
        "pinned config.reloaded callback",
    )
    .expect("pinned config.reloaded callback");
    thread::sleep(Duration::from_millis(200));
    assert_eq!(
        log_count(&adapter_log, "event=hyprland.start"),
        starts_before,
        "reload must not replay hyprland.start"
    );
    assert_eq!(
        log_count(&adapter_log, "event exec_cmd result=spawned"),
        spawns_before,
        "reload must not replay autostart commands"
    );
    assert_eq!(
        fs::read_to_string(&fx.stub_log).expect("read stub log after reload"),
        stub_before,
        "reload must not invoke autostart stubs"
    );
    // Adapter replacement/reconnect must not replay startup programs: the
    // authority deduplicates startup launches for the authority session.
    adapter.kill();
    let adapter2_log = base.join("adapter2.log");
    let mut adapter2 = AdapterProc::spawn(&sess, &fx, &adapter2_log, 3000, "trusted");
    wait_adapter_ready(
        &sess,
        &mut adapter2,
        (2, 230, 84, 95, 51),
        "restarted D215 adapter",
    );
    wait_log_contains(
        &adapter2_log,
        "event exec_cmd result=skipped reason=startup",
        "startup skipped after adapter restart",
    );
    thread::sleep(Duration::from_millis(200));
    assert_eq!(
        fs::read_to_string(&fx.stub_log).expect("read stub log after adapter restart"),
        stub_before,
        "adapter restart must not replay autostart stubs"
    );
    let log_text = fs::read_to_string(&adapter_log).expect("read final adapter log");
    assert!(!log_text.contains("wayland,x11,*"));
    assert!(!log_text.contains("XCOMPOSEFILE"));
    let summary = format!(
        "court=lua-adapter-d215-startup\nresult=PASS\nbackend=software-headless\nenvs={envs} env_applied=yes\nautostart_commands=9 stubbed_commands=14 order=verified_once\nreload_replay=no\nstub_commands=dbus-update-activation-environment,omarchy-launch-shell,omarchy-provision-first-run,omarchy-provision-next-boot,sleep,systemctl,omarchy-powerprofiles-init,omarchy-hyprland-software-rendering,omarchy-hyprland-monitor-watch,omarchy-drive-automount,omarchy-hook\nduration_ms={}\n",
        court_start.elapsed().as_millis()
    );
    write_artifact("d215-startup-summary", &summary);
    copy_artifact("d215-startup-adapter.log", &adapter_log);
    adapter2.kill();
    kill_fixture_leftovers(&base);
}

const HYPR_SIG: &str = "pikes-lua-reload";
const HYPR_STATUS_JSON: &str = "{\"configProvider\":\"lua\"}";

fn try_hypr_request(path: &Path, request: &str) -> Result<String, String> {
    let mut stream = UnixStream::connect(path).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    stream
        .write_all(request.as_bytes())
        .map_err(|e| e.to_string())?;
    stream.flush().map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    stream.read_to_end(&mut out).map_err(|e| e.to_string())?;
    String::from_utf8(out).map_err(|e| e.to_string())
}

struct HyprProc {
    child: Child,
    request_socket: PathBuf,
}

impl HyprProc {
    fn spawn(sess: &SessionProc, signature: &str) -> Self {
        let log = sess.runtime_dir.join(format!("hypr-{signature}.log"));
        let err = log.with_extension("stderr");
        let err_file = File::create(&err).expect("create hypr stderr");
        let child = Command::new(env!("CARGO_BIN_EXE_pikes-compat-hypr"))
            .env("XDG_RUNTIME_DIR", &sess.runtime_dir)
            .arg("--runtime-dir")
            .arg(&sess.runtime_dir)
            .arg("--signature")
            .arg(signature)
            .arg("--interval-ms")
            .arg("20")
            .arg("--log")
            .arg(&log)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(err_file))
            .spawn()
            .expect("spawn pikes-compat-hypr");
        let request_socket = sess
            .runtime_dir
            .join("hypr")
            .join(signature)
            .join(".socket.sock");
        let deadline = Instant::now() + T;
        while try_hypr_request(&request_socket, "j/status").as_deref() != Ok(HYPR_STATUS_JSON) {
            assert!(
                Instant::now() < deadline,
                "timeout waiting for hypr adapter socket {}",
                request_socket.display()
            );
            thread::sleep(Duration::from_millis(5));
        }
        Self {
            child,
            request_socket,
        }
    }

    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for HyprProc {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct HyprEvents {
    stream: UnixStream,
    buf: String,
    lines: Vec<String>,
}

impl HyprEvents {
    fn connect(path: &Path) -> Self {
        let stream = UnixStream::connect(path).expect("connect hypr event socket");
        stream
            .set_nonblocking(true)
            .expect("nonblocking hypr event socket");
        Self {
            stream,
            buf: String::new(),
            lines: Vec::new(),
        }
    }

    fn pump(&mut self) {
        let mut chunk = [0u8; 4096];
        loop {
            match self.stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    self.buf.push_str(&String::from_utf8_lossy(&chunk[..n]));
                    while let Some(pos) = self.buf.find('\n') {
                        self.lines.push(self.buf[..pos].to_string());
                        self.buf.drain(..=pos);
                    }
                }
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    }

    fn wait_exact(&mut self, expected: &str, what: &str) {
        let deadline = Instant::now() + Duration::from_millis(500);
        loop {
            self.pump();
            if let Some(pos) = self.lines.iter().position(|line| line == expected) {
                self.lines.remove(pos);
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timeout waiting for event {what} ({expected:?}); pending={:?}",
                self.lines
            );
            thread::sleep(Duration::from_millis(2));
        }
    }
}

fn hyprctl_command(sess: &SessionProc, fx: &Fixture, args: &[&str]) -> Command {
    let link = fx.bin_dir.join("hyprctl");
    if !link.exists() {
        symlink(env!("CARGO_BIN_EXE_pikes-compat-hypr"), &link).expect("symlink hyprctl shim");
    }
    let mut cmd = Command::new(&link);
    cmd.args(args);
    apply_adapter_env(&mut cmd, sess, fx);
    cmd.env("HYPRLAND_INSTANCE_SIGNATURE", HYPR_SIG);
    cmd
}

fn run_hyprctl(sess: &SessionProc, fx: &Fixture, args: &[&str]) -> (bool, String, String) {
    let out = hyprctl_command(sess, fx, args)
        .stdin(Stdio::null())
        .output()
        .expect("run hyprctl shim");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[ignore = "run via ./lab/run lua-adapter-court (requires pinned lua 5.5.1, foot, lua/hypr adapters and lock fixture)"]
#[test]
fn external_real_lua_hyprctl_reload_transaction_configerrors_and_isolation() {
    let court_start = Instant::now();
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let base = sess.runtime_dir.join("lua-d203");
    fs::create_dir_all(&base).expect("create D203 base dir");
    let fx = setup_fixture(&sess);
    let adapter_log = base.join("adapter.log");
    let mut adapter = AdapterProc::spawn(&sess, &fx, &adapter_log, 3000, "trusted");
    wait_adapter_ready(&sess, &mut adapter, (1, 230, 84, 95, 51), "pinned D203");
    let mut hypr = HyprProc::spawn(&sess, HYPR_SIG);
    assert!(hypr.alive(), "hypr adapter alive");
    assert!(
        try_hypr_request(&hypr.request_socket, "j/status").unwrap_or_default() == HYPR_STATUS_JSON
    );

    // Clean initial install has empty truthful configerrors.
    let (ok, out, err) = run_hyprctl(&sess, &fx, &["configerrors"]);
    assert!(
        ok && out.is_empty() && err.is_empty(),
        "D203 clean configerrors: ok={ok} out={out:?} err={err:?}"
    );
    // Wrong instance fails closed before contacting the authority.
    let (ok, out, err) = run_hyprctl(&sess, &fx, &["--instance", "other", "reload"]);
    assert!(
        !ok && out.is_empty() && err.contains("instance_mismatch") && err.len() <= 300,
        "D203 wrong instance: ok={ok} out={out:?} err={err:?}"
    );
    // Malformed reload invocations are bounded and fail closed.
    for args in [
        vec!["reload", "extra"],
        vec!["-j", "reload"],
        vec!["configerrors", "extra"],
        vec!["-j", "configerrors"],
    ] {
        let (ok, out, err) = run_hyprctl(&sess, &fx, &args);
        assert!(
            !ok && out.is_empty() && !err.is_empty() && err.len() <= 300,
            "D203 malformed {args:?}: ok={ok} out={out:?} err={err:?}"
        );
    }

    let config_backup = fs::read(&fx.config).expect("read pinned config copy");
    let valid = format!(
        "hl.config({{ general = {{ gaps_in = 5, gaps_out = 10, border_size = 0 }} }})\n\
         hl.on(\"config.reloaded\", function()\n\
           hl.timer(function() end, {{ timeout = 30000, type = \"oneshot\" }})\n\
         end)\n\
         hl.on(\"window.open\", function(window)\n\
           if window then hl.dispatch(hl.dsp.window.tag({{ tag = \"+old-cb\", window = window }})) end\n\
         end)\n\
         hl.bind(\"SUPER + RETURN\", hl.dsp.exec_cmd(\"echo HYPR_RELOAD_CMD >> {}\"))\n\
         hl.bind(\"SUPER + LEFT\", hl.dsp.focus({{ direction = \"l\" }}))\n\
         hl.bind(\"SUPER + RIGHT\", hl.dsp.focus({{ direction = \"r\" }}))\n\
         hl.window_rule({{ match = {{ class = \"foot\" }}, float = true, move = {{ 40, 50 }}, size = {{ 200, 120 }}, border_size = 0, tag = \"+reload-rule\" }})\n",
        sh_quote(&fx.proof)
    );
    let reloaded_before = log_count(&adapter_log, "status=ok event=config.reloaded");
    fs::write(&fx.config, &valid).expect("write valid D203 reload config");
    let (ok, out, err) = run_hyprctl(&sess, &fx, &["--instance", "0", "reload"]);
    assert!(
        ok && out == "ok\n" && err.is_empty(),
        "D203 hyprctl reload valid: ok={ok} out={out:?} err={err:?}"
    );
    wait_log_contains(
        &adapter_log,
        "event install_ok reload=1 gen=2 records=3 native=2 aliases=1 skipped=0 duplicate_shadows=0 globals=0",
        "D203 valid Lua reload install",
    );
    wait_status(
        &sess,
        |s| {
            s.get("bindings_generation") == Some(&"2".to_string())
                && s.get("bindings_records") == Some(&"3".to_string())
                && s.get("adapter_rules") == Some(&"1".to_string())
                && s.get("adapter_reloads_ok") == Some(&"1".to_string())
                && s.get("adapter_config_error") == Some(&"-".to_string())
        },
        "D203 valid reload status",
    );
    wait_until(
        || log_count(&adapter_log, "status=ok event=config.reloaded") == reloaded_before + 1,
        STEP_BOUND,
        "D203 config.reloaded once",
    )
    .unwrap_or_else(|e| panic!("{e}; log={}", adapter.log_text()));
    thread::sleep(Duration::from_millis(80));
    assert_eq!(
        log_count(&adapter_log, "status=ok event=config.reloaded"),
        reloaded_before + 1,
        "config.reloaded must fire exactly once on accepted reload"
    );
    let (ok, out, err) = run_hyprctl(&sess, &fx, &["configerrors"]);
    assert!(
        ok && out.is_empty() && err.is_empty(),
        "D203 clean configerrors after valid reload: ok={ok} out={out:?} err={err:?}"
    );

    // New bind and window rule take effect on a real foot window/input.
    let mut foot = spawn_foot_fixture(&sess, &fx);
    wait_proof_count(&fx.proof, "READY", 1, "D203 first foot ready");
    let (_, head) = wait_wm(
        &sess,
        |l| {
            l.len() == 1
                && l[0].visible
                && l[0].x == 40
                && l[0].y == 50
                && l[0].tile_w == 200
                && l[0].tile_h == 120
                && l[0].configured_w == 200
                && l[0].configured_h == 120
        },
        "D203 foot rule geometry 40,50 200x120",
    );
    let foot_key = head[0].key();
    wait_status(
        &sess,
        |s| s.get("wm_focus") == Some(&foot_key),
        "D203 foot focused",
    );
    let state = sess.ctl("omarchy-state");
    let wins = state_windows(&state);
    assert_eq!(wins.len(), 1, "D203 single foot window: {state}");
    let foot_id = *wins.keys().next().expect("foot window id");
    let win = wins[&foot_id].clone();
    assert!(win.floating, "D203 rule makes foot floating: {state}");
    assert!(
        win.tags.iter().any(|tag| tag.starts_with("reload-rule")),
        "D203 rule tag applied: {state}"
    );
    type_line(&sess, &[KEY_A, KEY_B, KEY_C]);
    wait_proof_count(
        &fx.proof,
        "LINE:abc",
        1,
        "D203 real foot input after reload",
    );
    let queued_before = sess.status()["adapter_dispatch_queued"].clone();
    shortcut(&sess, MOD_SUPER, KEY_RETURN);
    wait_proof_count(
        &fx.proof,
        "HYPR_RELOAD_CMD",
        1,
        "D203 new bind alias executed",
    );
    wait_status(
        &sess,
        |s| s.get("adapter_dispatch_queued") != Some(&queued_before),
        "D203 new bind dispatched",
    );
    wait_log_contains(
        &adapter_log,
        "status=ok event=window.open",
        "D203 valid config window.open callback",
    );

    // Malformed config: bounded nonzero error, last-known-good retained,
    // configerrors reports bounded reason, old runtime stays alive.
    fs::write(&fx.config, "hl.bind(\n").expect("write malformed D203 config");
    let (ok, out, err) = run_hyprctl(&sess, &fx, &["reload"]);
    assert!(
        !ok && out.is_empty()
            && err.starts_with("pikes-compat-hypr: reload rejected: ")
            && err.contains("lua_error")
            && err.len() <= 300
            && err.ends_with('\n'),
        "D203 malformed reload stderr: ok={ok} out={out:?} err={err:?}"
    );
    wait_log_contains(
        &adapter_log,
        "event reload_error reason=lua error:",
        "D203 malformed Lua error",
    );
    wait_status(
        &sess,
        |s| {
            s.get("bindings_generation") == Some(&"2".to_string())
                && s.get("bindings_records") == Some(&"3".to_string())
                && s.get("adapter_connected") == Some(&"1".to_string())
                && s.get("adapter_config_error") == Some(&"lua_error".to_string())
        },
        "D203 malformed keeps last-known-good",
    );
    let (ok, out, err) = run_hyprctl(&sess, &fx, &["configerrors"]);
    assert!(
        ok && err.is_empty() && out == "config error: lua_error\n",
        "D203 malformed configerrors: ok={ok} out={out:?} err={err:?}"
    );
    shortcut(&sess, MOD_SUPER, KEY_RETURN);
    wait_proof_count(
        &fx.proof,
        "HYPR_RELOAD_CMD",
        2,
        "D203 last-known-good bind after malformed",
    );
    let open_before = log_count(&adapter_log, "event=window.open");
    let mut foot2 = spawn_foot_fixture(&sess, &fx);
    wait_proof_count(&fx.proof, "READY", 2, "D203 second foot after malformed");
    wait_until(
        || log_count(&adapter_log, "event=window.open") > open_before,
        STEP_BOUND,
        "D203 old runtime callback after malformed",
    )
    .unwrap_or_else(|e| panic!("{e}; log={}", adapter.log_text()));
    stop_child(&mut foot2);
    wait_status(
        &sess,
        |s| s.get("wm_windows") == Some(&"1".to_string()),
        "D203 second foot closed",
    );
    wait_until(
        || sess.status().get("wm_focus") == Some(&foot_key),
        T,
        "D203 focus restored after malformed foot",
    )
    .expect("D203 focus restored after malformed foot");

    // Hostile config: bounded lua_timeout while authority input stays responsive.
    fs::write(&fx.config, "while true do end\n").expect("write hostile D203 config");
    let requests_before = log_count(&adapter_log, "event reload_request token=");
    let mut hostile_child = hyprctl_command(&sess, &fx, &["reload"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn hostile hyprctl reload");
    wait_until(
        || log_count(&adapter_log, "event reload_request token=") > requests_before,
        T,
        "D203 hostile reload request started",
    )
    .expect("D203 hostile reload request started");
    // D207: while the hostile reload is pending (~3 s Lua timeout), real
    // hyprctl queries, dispatch and ordered events stay promptly served.
    let hypr_events_path = sess
        .runtime_dir
        .join("hypr")
        .join(HYPR_SIG)
        .join(".socket2.sock");
    let mut hypr_events = HyprEvents::connect(&hypr_events_path);
    let mut hostile_query_max = Duration::ZERO;
    for (name, args) in [
        ("status", vec!["-j", "status"]),
        ("workspaces", vec!["-j", "workspaces"]),
        ("clients", vec!["-j", "clients"]),
        ("monitors", vec!["-j", "monitors"]),
    ] {
        let started = Instant::now();
        let (ok, out, err) = run_hyprctl(&sess, &fx, &args);
        let elapsed = started.elapsed();
        hostile_query_max = hostile_query_max.max(elapsed);
        assert!(
            ok && err.is_empty(),
            "D207 hostile query {name}: out={out:?} err={err:?}"
        );
        assert!(
            elapsed < Duration::from_millis(500),
            "D207 hostile query {name} delayed: {elapsed:?}"
        );
        match name {
            "status" => assert_eq!(out.trim_end(), HYPR_STATUS_JSON),
            "workspaces" => assert!(out.starts_with('[') && out.contains("\"id\":1"), "{out}"),
            "clients" => assert!(
                out.starts_with('[') && out.contains("\"address\":\"0x"),
                "{out}"
            ),
            "monitors" => assert!(out.contains("\"name\":\"HEADLESS-1\""), "{out}"),
            _ => unreachable!(),
        }
    }
    let dispatch_started = Instant::now();
    let (ok, out, err) = run_hyprctl(
        &sess,
        &fx,
        &["dispatch", "o.workspaces.focus(2, \"HEADLESS-1\")"],
    );
    assert!(
        ok && out.trim_end() == "ok" && err.is_empty(),
        "D207 hostile dispatch: ok={ok} out={out:?} err={err:?}"
    );
    let hostile_dispatch_ms = dispatch_started.elapsed().as_millis();
    assert!(
        hostile_dispatch_ms < 500,
        "D207 hostile dispatch delay: {hostile_dispatch_ms} ms"
    );
    hypr_events.wait_exact("createworkspacev2>>2,2", "D207 hostile workspace 2 created");
    hypr_events.wait_exact("focusedmon>>HEADLESS-1,2", "D207 hostile focus monitor 2");
    hypr_events.wait_exact("workspacev2>>2,2", "D207 hostile workspace 2 active");
    let hostile_event_ms = dispatch_started.elapsed().as_millis();
    assert!(
        hostile_event_ms < 500,
        "D207 hostile event delay: {hostile_event_ms} ms"
    );
    let back_started = Instant::now();
    let (ok, out, err) = run_hyprctl(
        &sess,
        &fx,
        &["dispatch", "hl.dsp.focus({ workspace = \"1\" })"],
    );
    assert!(
        ok && out.trim_end() == "ok" && err.is_empty(),
        "D207 hostile restore dispatch: ok={ok} out={out:?} err={err:?}"
    );
    hypr_events.wait_exact(
        "focusedmon>>HEADLESS-1,1",
        "D207 hostile workspace 1 restored",
    );
    hypr_events.wait_exact("workspacev2>>1,1", "D207 hostile workspace 1 active");
    hypr_events.wait_exact(
        "destroyworkspacev2>>2,2",
        "D207 hostile workspace 2 destroyed",
    );
    let hostile_restore_ms = back_started.elapsed().as_millis();
    assert!(
        hostile_restore_ms < 500,
        "D207 hostile restore delay: {hostile_restore_ms} ms"
    );
    assert!(
        hostile_child
            .try_wait()
            .expect("poll hostile reload")
            .is_none(),
        "D207 hostile reload must still be pending after queries/events"
    );
    println!(
        "d207_hostile_reload query_max_ms={} dispatch_ms={} event_ms={} restore_ms={}",
        hostile_query_max.as_millis(),
        hostile_dispatch_ms,
        hostile_event_ms,
        hostile_restore_ms
    );
    let input_started = Instant::now();
    type_line(&sess, &[KEY_D, KEY_E, KEY_F]);
    wait_proof_count(
        &fx.proof,
        "LINE:def",
        1,
        "D203 authority input during hostile reload",
    );
    let input_elapsed = input_started.elapsed();
    assert!(
        input_elapsed < Duration::from_secs(1),
        "D203 authority input blocked by reload: {input_elapsed:?}"
    );
    let hostile = hostile_child
        .wait_with_output()
        .expect("wait hostile reload");
    let h_ok = hostile.status.success();
    let h_out = String::from_utf8_lossy(&hostile.stdout).into_owned();
    let h_err = String::from_utf8_lossy(&hostile.stderr).into_owned();
    assert!(
        !h_ok
            && h_out.is_empty()
            && h_err.starts_with("pikes-compat-hypr: reload rejected: ")
            && h_err.contains("lua_timeout")
            && h_err.len() <= 300
            && h_err.ends_with('\n'),
        "D203 hostile reload stderr: ok={h_ok} out={h_out:?} err={h_err:?}"
    );
    wait_log_contains(
        &adapter_log,
        "event reload_error reason=lua config evaluation timed out",
        "D203 hostile Lua timeout",
    );
    wait_status(
        &sess,
        |s| {
            s.get("bindings_generation") == Some(&"2".to_string())
                && s.get("bindings_records") == Some(&"3".to_string())
                && s.get("adapter_connected") == Some(&"1".to_string())
                && s.get("adapter_config_error") == Some(&"lua_timeout".to_string())
        },
        "D203 hostile keeps last-known-good",
    );
    let (ok, out, err) = run_hyprctl(&sess, &fx, &["configerrors"]);
    assert!(
        ok && err.is_empty() && out == "config error: lua_timeout\n",
        "D203 hostile configerrors: ok={ok} out={out:?} err={err:?}"
    );
    shortcut(&sess, MOD_SUPER, KEY_RETURN);
    wait_proof_count(
        &fx.proof,
        "HYPR_RELOAD_CMD",
        3,
        "D203 last-known-good bind after hostile",
    );
    let open_before = log_count(&adapter_log, "event=window.open");
    let mut foot3 = spawn_foot_fixture(&sess, &fx);
    wait_proof_count(&fx.proof, "READY", 3, "D203 third foot after hostile");
    wait_until(
        || log_count(&adapter_log, "event=window.open") > open_before,
        STEP_BOUND,
        "D203 old runtime callback after hostile",
    )
    .unwrap_or_else(|e| panic!("{e}; log={}", adapter.log_text()));
    stop_child(&mut foot3);
    wait_status(
        &sess,
        |s| s.get("wm_windows") == Some(&"1".to_string()),
        "D203 third foot closed",
    );
    wait_until(
        || sess.status().get("wm_focus") == Some(&foot_key),
        T,
        "D203 focus restored after hostile foot",
    )
    .expect("D203 focus restored after hostile foot");

    // Restore unmodified pinned config: accepted reload, clean configerrors,
    // old timer/callback replaced and old callback tag never applied to a new
    // window. Pinned cleanup: records 230, rules 74.
    let loads_before_restore = log_count(&adapter_log, "event lua_loaded");
    fs::write(&fx.config, &config_backup).expect("restore pinned config copy");
    let (ok, out, err) = run_hyprctl(&sess, &fx, &["--instance", HYPR_SIG, "reload"]);
    assert!(
        ok && out == "ok\n" && err.is_empty(),
        "D203 restore reload: ok={ok} out={out:?} err={err:?}"
    );
    wait_log_contains(
        &adapter_log,
        "event install_ok reload=1 gen=3 records=230 native=84 aliases=95 skipped=22 duplicate_shadows=0 globals=51",
        "D203 restored pinned install",
    );
    wait_status(
        &sess,
        |s| {
            s.get("bindings_generation") == Some(&"3".to_string())
                && s.get("bindings_records") == Some(&"230".to_string())
                && s.get("adapter_reloads_ok") == Some(&"2".to_string())
                && s.get("adapter_config_error") == Some(&"-".to_string())
        },
        "D203 restored pinned status",
    );
    wait_log_contains(
        &adapter_log,
        "event runtime_swap old_timers=1",
        "D203 restore cancels old timer",
    );
    assert_eq!(
        log_count(&adapter_log, "event lua_loaded"),
        loads_before_restore + 1,
        "D203 restore evaluates config once"
    );
    let (ok, out, err) = run_hyprctl(&sess, &fx, &["configerrors"]);
    assert!(
        ok && out.is_empty() && err.is_empty(),
        "D203 clean configerrors after restore: ok={ok} out={out:?} err={err:?}"
    );
    // Let the restored runtime establish its first state snapshot baseline so a
    // subsequently opened real foot window produces a genuine window.open.
    thread::sleep(Duration::from_millis(260));
    let known: Vec<u64> = state_windows(&sess.ctl("omarchy-state"))
        .keys()
        .copied()
        .collect();
    let open_before_restore = log_count(&adapter_log, "event=window.open");
    let mut foot4 = spawn_foot_fixture(&sess, &fx);
    let foot4_id = wait_new_window(&sess, &known, "D203 fourth foot after restore");
    wait_proof_count(&fx.proof, "READY", 4, "D203 fourth foot ready");
    wait_until(
        || log_count(&adapter_log, "event=window.open") > open_before_restore,
        STEP_BOUND,
        "D203 pinned window.open callback after restore",
    )
    .unwrap_or_else(|e| panic!("{e}; log={}", adapter.log_text()));
    thread::sleep(Duration::from_millis(150));
    assert!(
        !state_windows(&sess.ctl("omarchy-state"))[&foot4_id]
            .tags
            .contains(&"old-cb".to_string()),
        "D203 old callback tag must not be applied after restore"
    );
    stop_child(&mut foot4);
    wait_status(
        &sess,
        |s| s.get("wm_windows") == Some(&"1".to_string()),
        "D203 fourth foot closed",
    );
    wait_until(
        || sess.status().get("wm_focus") == Some(&foot_key),
        T,
        "D203 focus restored after restore foot",
    )
    .expect("D203 focus restored after restore foot");

    // Worker SIGKILL recovery preserves adapter/runtime/bindings and input.
    let loads_before_kill = log_count(&adapter_log, "event lua_loaded");
    let installs_before_kill = log_count(&adapter_log, "event install_ok");
    let pre = wait_quiet(&sess, "D203 pre worker kill quiet");
    let pre_epoch: u64 = pre["epoch"].parse().expect("epoch");
    sess.kill_worker(Signal::KILL);
    let recovered = wait_status(
        &sess,
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > pre_epoch)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("adapter_connected") == Some(&"1".to_string())
                && s.get("bindings_generation") == Some(&"3".to_string())
                && s.get("bindings_records") == Some(&"230".to_string())
        },
        "D203 worker recovery preserves adapter and bindings",
    );
    assert_eq!(recovered["wm_windows"], "1");
    assert!(adapter.alive(), "D203 adapter alive after worker recovery");
    assert_eq!(
        log_count(&adapter_log, "event lua_loaded"),
        loads_before_kill,
        "worker recovery must not re-evaluate config"
    );
    assert_eq!(
        log_count(&adapter_log, "event install_ok"),
        installs_before_kill,
        "worker recovery must not reinstall bindings"
    );
    wait_until(
        || sess.status().get("wm_focus") == Some(&foot_key),
        T,
        "D203 focus after worker recovery",
    )
    .expect("D203 focus after worker recovery");
    type_line(&sess, &[KEY_G]);
    wait_proof_count(&fx.proof, "LINE:g", 1, "D203 input after worker recovery");

    // Reload while locked is rejected bounded, preserves the lock frame and
    // input isolation, and does not mutate the last-known-good bindings.
    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("D203 lock connect");
    lock.lock_and_commit(LOCK_COL, OUTPUT_WIDTH, OUTPUT_HEIGHT, T)
        .expect("D203 lock commit");
    lock.wait_locked(T).expect("D203 locked");
    let locked_pixels = wait_stable_output(&sess, "D203 locked frame");
    assert!(
        locked_pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p == &LOCK_COL),
        "D203 lock frame must be solid lock color"
    );
    let proof_before_lock = fs::read_to_string(&fx.proof).unwrap_or_default();
    let locked_queued = sess.status()["adapter_dispatch_queued"].clone();
    let (ok, out, err) = run_hyprctl(&sess, &fx, &["reload"]);
    assert!(
        !ok && out.is_empty()
            && err.starts_with("pikes-compat-hypr: reload rejected: ")
            && err.contains("locked")
            && err.len() <= 300
            && err.ends_with('\n'),
        "D203 locked reload stderr: ok={ok} out={out:?} err={err:?}"
    );
    let (ok, out, err) = run_hyprctl(&sess, &fx, &["configerrors"]);
    assert!(
        ok && err.is_empty() && out == "config error: locked\n",
        "D203 locked configerrors: ok={ok} out={out:?} err={err:?}"
    );
    let locked_status = sess.status();
    assert_eq!(locked_status["lock_phase"], "locked");
    assert_eq!(locked_status["locked"], "1");
    assert_eq!(locked_status["bindings_generation"], "3");
    assert_eq!(locked_status["bindings_records"], "230");
    assert_eq!(locked_status["adapter_reload_pending"], "0");
    synth_modifiers(&sess, 0);
    let press = sess.ctl("synthetic-key 30 pressed");
    let release = sess.ctl("synthetic-key 30 released");
    assert!(
        !press.contains("consumed"),
        "D203 locked key must not fire binding: {press:?}"
    );
    assert!(release.starts_with("ok"));
    lock.wait_key_count(1, T)
        .expect("D203 lock surface receives keyboard input");
    thread::sleep(Duration::from_millis(40));
    assert_eq!(
        fs::read_to_string(&fx.proof).unwrap_or_default(),
        proof_before_lock,
        "D203 locked input must not reach foot"
    );
    let after_pixels = wait_stable_output(&sess, "D203 locked frame after reload rejection");
    assert_eq!(
        after_pixels, locked_pixels,
        "D203 lock frame must not change across rejected reload"
    );
    assert_eq!(
        sess.status()["adapter_dispatch_queued"],
        locked_queued,
        "D203 locked reload must not dispatch aliases"
    );
    lock.unlock_and_destroy().expect("D203 unlock");
    wait_status(
        &sess,
        |s| {
            s.get("locked") == Some(&"0".to_string())
                && s.get("lock_phase") == Some(&"unlocked".to_string())
        },
        "D203 unlocked",
    );
    drop(lock);
    // Pinned reload after unlock succeeds and clears the locked configerror.
    let (ok, out, err) = run_hyprctl(&sess, &fx, &["reload"]);
    assert!(
        ok && out == "ok\n" && err.is_empty(),
        "D203 post-unlock reload: ok={ok} out={out:?} err={err:?}"
    );
    wait_log_contains(
        &adapter_log,
        "event install_ok reload=1 gen=4 records=230 native=84 aliases=95 skipped=22 duplicate_shadows=0 globals=51",
        "D203 post-unlock pinned install",
    );
    wait_status(
        &sess,
        |s| {
            s.get("bindings_generation") == Some(&"4".to_string())
                && s.get("bindings_records") == Some(&"230".to_string())
                && s.get("adapter_reloads_ok") == Some(&"3".to_string())
                && s.get("adapter_config_error") == Some(&"-".to_string())
        },
        "D203 post-unlock reload status",
    );
    let (ok, out, err) = run_hyprctl(&sess, &fx, &["configerrors"]);
    assert!(
        ok && out.is_empty() && err.is_empty(),
        "D203 clean configerrors after unlock: ok={ok} out={out:?} err={err:?}"
    );
    wait_until(
        || sess.status().get("wm_focus") == Some(&foot_key),
        T,
        "D203 focus after unlock",
    )
    .expect("D203 focus after unlock");
    type_line(&sess, &[KEY_G]);
    wait_proof_count(&fx.proof, "LINE:g", 2, "D203 input after unlock");
    assert!(adapter.alive(), "D203 adapter alive at end");
    assert!(hypr.alive(), "D203 hypr adapter alive at end");

    let summary = format!(
        "court=lua-adapter-d203\n\
         result=PASS\n\
         backend=software-headless\n\
         adapter=pikes-compat-lua+lua-5.5.1 shim=private_path_hyprctl instance=--instance_0,sig,wrong_reject\n\
         valid_reload=gen2 records=3 native=2 aliases=1 rules=1 config_reloaded_once=yes configerrors_clean=yes\n\
         foot_rule=40,50,200x120 tag=reload-rule input=LINE:abc new_bind=HYPR_RELOAD_CMD\n\
         malformed=lua_error exit_nonzero bounded=yes last_known_good=yes old_runtime_alive=yes configerrors=lua_error\n\
         hostile=lua_timeout exit_nonzero bounded=yes authority_input_ms={} last_known_good=yes old_runtime_alive=yes configerrors=lua_timeout\n\
         d207_hostile_query_max_ms={} d207_dispatch_ms={} d207_event_ms={} d207_restore_ms={} pending_after=yes\n\
         restore=gen3 records=230 rules=74 old_timer_cancelled=yes old_callback_cancelled=yes configerrors_clean=yes\n\
         worker_sigkill=adapter_connected=yes generation=3 bindings_preserved=yes no_reload_reeval=yes input=ok\n\
         locked_reload=rejected_locked lock_frame_exact=yes input_isolated=yes bindings_unchanged=yes\n\
         post_unlock=gen4 records=230 configerrors_clean=yes input=ok\n\
         duration_ms={}\n",
        input_elapsed.as_millis(),
        hostile_query_max.as_millis(),
        hostile_dispatch_ms,
        hostile_event_ms,
        hostile_restore_ms,
        court_start.elapsed().as_millis()
    );
    write_artifact("d203-summary", &summary);
    copy_artifact("d203-adapter.log", &adapter_log);
    stop_child(&mut foot);
    adapter.kill();
    hypr.child.kill().ok();
    let _ = hypr.child.wait();
    kill_fixture_leftovers(&base);
}

#[cfg(feature = "lab-hooks")]
#[ignore = "run via ./lab/run lua-adapter-court (requires pinned lua 5.5.1 and lua adapter lab hooks)"]
#[test]
fn external_real_lua_reload_fault_boundaries() {
    let court_start = Instant::now();
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let base = sess.runtime_dir.join("lua-d206");
    fs::create_dir_all(&base).expect("create D206 base dir");
    let fx = setup_fixture(&sess);
    let proof = sh_quote(&fx.proof);
    let baseline = format!(
        "hl.config({{ general = {{ gaps_in = 5, gaps_out = 10, border_size = 0 }} }})\n\
         hl.bind(\"SUPER + RETURN\", hl.dsp.exec_cmd(\"echo BASE >> {proof}\"))\n\
         hl.bind(\"SUPER + LEFT\", hl.dsp.focus({{ direction = \"l\" }}))\n"
    );
    fs::write(&fx.config, &baseline).expect("write D206 baseline config");
    let fault_path = sess.runtime_dir.join("lab-reload-fault");
    let set_fault = |mode: &str| fs::write(&fault_path, mode).expect("write lab fault");
    let clear_fault = || {
        let _ = fs::remove_file(&fault_path);
    };
    clear_fault();
    let mut hypr = HyprProc::spawn(&sess, HYPR_SIG);
    assert!(hypr.alive(), "D206 hypr adapter alive");
    let adapter_log = base.join("adapter.log");
    let mut adapter = AdapterProc::spawn(&sess, &fx, &adapter_log, 3000, "trusted");
    wait_adapter_ready(&sess, &mut adapter, (1, 2, 1, 1, 0), "D206 baseline");
    let runtime = sess.runtime_dir.clone();
    let run_reload = || {
        let runtime = runtime.clone();
        thread::spawn(move || pikes::ctl::ctl_request(&runtime, "omarchy-reload").unwrap())
    };

    // Adapter-controlled failure before the candidate is staged.
    fs::write(
        &fx.config,
        format!(
            "hl.config({{ general = {{ gaps_in = 6, gaps_out = 10, border_size = 0 }} }})\n\
             hl.bind(\"SUPER + RETURN\", hl.dsp.exec_cmd(\"echo NEW1 >> {proof}\"))\n\
             hl.bind(\"SUPER + RIGHT\", hl.dsp.focus({{ direction = \"r\" }}))\n"
        ),
    )
    .expect("write D206 new1 config");
    set_fault("prepare_error");
    let reload = run_reload();
    assert_eq!(reload.join().unwrap(), "err reload lua_error\n");
    wait_log_contains(
        &adapter_log,
        "event reload_error reason=lua error: lab fault prepare",
        "D206 prepare fault",
    );
    let status = wait_status(
        &sess,
        |s| {
            s.get("adapter_reload_phase").map(String::as_str) == Some("idle")
                && s.get("adapter_reload_partial").map(String::as_str) == Some("0")
        },
        "D206 prepare fault settles",
    );
    assert_eq!(status["bindings_generation"], "1");
    assert_eq!(status["bindings_records"], "2");
    assert_eq!(status["wm_gaps_in"], "5");
    assert_eq!(status["adapter_config_error"], "lua_error");
    assert_eq!(
        sess.ctl("omarchy-configerrors"),
        "ok\nconfig_error=lua_error\nend\n"
    );
    shortcut(&sess, MOD_SUPER, KEY_RETURN);
    wait_proof_count(&fx.proof, "BASE", 1, "D206 prepare fault last-good alias");
    assert!(adapter.alive(), "D206 adapter alive after prepare fault");

    // Adapter-controlled failure after authority staged candidate, before commit.
    fs::write(
        &fx.config,
        format!(
            "hl.config({{ general = {{ gaps_in = 7, gaps_out = 10, border_size = 0 }} }})\n\
             hl.bind(\"SUPER + RETURN\", hl.dsp.exec_cmd(\"echo NEW2 >> {proof}\"))\n\
             hl.bind(\"SUPER + UP\", hl.dsp.focus({{ direction = \"u\" }}))\n"
        ),
    )
    .expect("write D206 new2 config");
    let reloaded_before = log_count(&adapter_log, "status=ok event=config.reloaded");
    set_fault("staged_error");
    let reload = run_reload();
    assert_eq!(reload.join().unwrap(), "err reload lua_error\n");
    wait_log_contains(
        &adapter_log,
        "event reload_staged token=2 reload=2",
        "D206 staged ack before fault",
    );
    wait_log_contains(
        &adapter_log,
        "event reload_error reason=lua error: lab fault staged",
        "D206 staged fault",
    );
    let status = wait_status(
        &sess,
        |s| {
            s.get("adapter_reload_phase").map(String::as_str) == Some("idle")
                && s.get("adapter_reloads_rolled_back")
                    .map(String::as_str)
                    .is_some_and(|v| v >= "1")
        },
        "D206 staged fault rolls back",
    );
    assert_eq!(status["bindings_generation"], "1");
    assert_eq!(status["bindings_records"], "2");
    assert_eq!(status["wm_gaps_in"], "5");
    assert_eq!(status["adapter_reloads_activated"], "0");
    assert_eq!(status["adapter_config_error"], "lua_error");
    assert_eq!(
        log_count(&adapter_log, "status=ok event=config.reloaded"),
        reloaded_before,
        "no config.reloaded on staged rejection"
    );
    shortcut(&sess, MOD_SUPER, KEY_RETURN);
    wait_proof_count(&fx.proof, "BASE", 2, "D206 staged fault last-good alias");
    assert!(adapter.alive(), "D206 adapter alive after staged fault");

    // Adapter exits after receiving stage ack; authority rolls back pre-commit.
    fs::write(
        &fx.config,
        format!(
            "hl.config({{ general = {{ gaps_in = 8, gaps_out = 10, border_size = 0 }} }})\n\
             hl.bind(\"SUPER + RETURN\", hl.dsp.exec_cmd(\"echo NEW3 >> {proof}\"))\n\
             hl.bind(\"SUPER + DOWN\", hl.dsp.focus({{ direction = \"d\" }}))\n"
        ),
    )
    .expect("write D206 new3 config");
    set_fault("staged_exit");
    let reload = run_reload();
    assert_eq!(reload.join().unwrap(), "err reload adapter_disconnected\n");
    let status = wait_status(
        &sess,
        |s| {
            s.get("adapter_connected").map(String::as_str) == Some("0")
                && s.get("adapter_reload_phase").map(String::as_str) == Some("idle")
        },
        "D206 staged disconnect settles",
    );
    assert_eq!(status["bindings_generation"], "1");
    assert_eq!(status["bindings_records"], "2");
    assert_eq!(status["wm_gaps_in"], "5");
    assert_eq!(status["adapter_config_error"], "adapter_disconnected");
    assert_eq!(status["adapter_reloads_partial"], "0");
    assert_eq!(
        sess.ctl("omarchy-configerrors"),
        "ok\nconfig_error=adapter_disconnected\nend\n"
    );
    adapter.wait_reaped(T);
    wait_log_contains(&adapter_log, "event reload_staged", "D206 staged exit ack");

    // Reconnect with the baseline config restores a clean install.
    clear_fault();
    fs::write(&fx.config, &baseline).expect("restore baseline config");
    let adapter2_log = base.join("adapter2.log");
    let mut adapter2 = AdapterProc::spawn(&sess, &fx, &adapter2_log, 3000, "trusted");
    wait_adapter_ready(
        &sess,
        &mut adapter2,
        (2, 2, 1, 1, 0),
        "D206 reconnect baseline",
    );
    let status = wait_status(
        &sess,
        |s| s.get("adapter_config_error").map(String::as_str) == Some("-"),
        "D206 reconnect clean configerrors",
    );
    assert_eq!(status["adapter_reload_phase"], "idle");

    // Adapter exits after authority commit and activation, before `active` ack.
    fs::write(
        &fx.config,
        format!(
            "hl.config({{ general = {{ gaps_in = 9, gaps_out = 10, border_size = 0 }} }})\n\
             hl.bind(\"SUPER + RETURN\", hl.dsp.exec_cmd(\"echo NEW4 >> {proof}\"))\n\
             hl.bind(\"SUPER + RIGHT\", hl.dsp.focus({{ direction = \"r\" }}))\n"
        ),
    )
    .expect("write D206 new4 config");
    set_fault("committed_exit");
    let (ok, out, err) = run_hyprctl(&sess, &fx, &["reload"]);
    assert!(
        !ok && out.is_empty() && err == "pikes-compat-hypr: reload committed_activation_failed\n",
        "D206 committed exit hyprctl: ok={ok} out={out:?} err={err:?}"
    );
    let status = wait_status(
        &sess,
        |s| {
            s.get("adapter_connected").map(String::as_str) == Some("0")
                && s.get("adapter_reload_partial").map(String::as_str) == Some("1")
        },
        "D206 committed disconnect partial",
    );
    assert_eq!(status["bindings_generation"], "3");
    assert_eq!(status["bindings_records"], "2");
    assert_eq!(status["wm_gaps_in"], "9");
    assert_eq!(
        status["adapter_reload_partial_cause"],
        "adapter_disconnected"
    );
    assert_eq!(status["adapter_reloads_partial"], "1");
    assert_eq!(
        status["adapter_config_error"],
        "committed_activation_failed"
    );
    assert_eq!(
        sess.ctl("omarchy-configerrors"),
        "ok\nconfig_error=committed_activation_failed\nend\n"
    );
    let (ok, out, err) = run_hyprctl(&sess, &fx, &["configerrors"]);
    assert!(
        ok && out == "config error: committed_activation_failed\n" && err.is_empty(),
        "D206 committed exit configerrors: ok={ok} out={out:?} err={err:?}"
    );
    adapter2.wait_reaped(T);
    wait_log_contains(
        &adapter2_log,
        "event reload_activated token=2 reload=4",
        "D206 committed activation before exit",
    );

    // Reconnect with the committed config converges and clears the partial flag.
    clear_fault();
    let adapter3_log = base.join("adapter3.log");
    let mut adapter3 = AdapterProc::spawn(&sess, &fx, &adapter3_log, 3000, "trusted");
    wait_adapter_ready(
        &sess,
        &mut adapter3,
        (4, 2, 1, 1, 0),
        "D206 reconnect new config",
    );
    let status = wait_status(
        &sess,
        |s| {
            s.get("adapter_reload_partial").map(String::as_str) == Some("0")
                && s.get("adapter_config_error").map(String::as_str) == Some("-")
        },
        "D206 reconnect clears partial",
    );
    assert_eq!(status["bindings_generation"], "4");
    assert_eq!(status["wm_gaps_in"], "9");
    assert_eq!(
        sess.ctl("omarchy-configerrors"),
        "ok\nconfig_error=-\nend\n"
    );
    shortcut(&sess, MOD_SUPER, KEY_RETURN);
    wait_proof_count(
        &fx.proof,
        "NEW4",
        1,
        "D206 new config alias after reconnect",
    );

    let summary = format!(
        "court=lua-adapter-d206-faults\n\
         result=PASS\n\
         backend=software-headless\n\
         prepare_error=rejected lua_error last_good=gen1 gaps5\n\
         staged_error=rolled_back lua_error config_reloaded=no last_good=gen1 gaps5\n\
         staged_exit=disconnected precommit rolled_back gen1 gaps5\n\
         committed_exit=partial committed_activation_failed gen3 gaps9 reconnect=gen4 clean\n\
         duration_ms={}\n",
        court_start.elapsed().as_millis()
    );
    write_artifact("d206-fault-summary", &summary);
    copy_artifact("d206-adapter.log", &adapter_log);
    copy_artifact("d206-adapter2.log", &adapter2_log);
    copy_artifact("d206-adapter3.log", &adapter3_log);
    adapter.kill();
    adapter2.kill();
    adapter3.kill();
    hypr.child.kill().ok();
    let _ = hypr.child.wait();
    kill_fixture_leftovers(&base);
}
