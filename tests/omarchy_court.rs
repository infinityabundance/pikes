//! Executable M1.5 end-to-end Omarchy desktop slice court: real Quickshell
//! 0.3.2 running the bounded QML slice (`lab/omarchy-slice/shell.qml`), the
//! native `pikes omarchy-adapter` process, real unmodified `foot` terminals
//! and the production Pikes authority with `--wm --theme` and a fail-closed
//! session lock, across deliberate presentation-worker SIGKILLs.
//!
//! `#[ignore]` in the default suite because it runs pinned graphical binaries;
//! run with `./lab/run omarchy-court` (offline, bounded, pinned lab image).

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use common::capture::array_field;
use common::{
    expected_empty_output, expected_solid_scene, parse_layer_layout, parse_usable_area,
    parse_wm_layout, wait_until, LayerLayoutEntry, LockFixtureClient, SessionProc, SolidLayer,
    WmLayoutEntry,
};
use pikes::core::control::{ControlCommand, InspectTarget, JsonValue};
use pikes::core::theme::{parse_omarchy_colors, rgb_to_xrgb_bytes, xrgb_bytes_to_hex};
use pikes::core::{OUTPUT_HEIGHT, OUTPUT_WIDTH};
use pikes::output::OutputHeader;
use rustix::process::{kill_process, Pid, Signal};

const T: Duration = Duration::from_secs(10);
const STEP_BOUND: Duration = Duration::from_secs(20);
const THEME_PATH: &str = "/usr/share/omarchy/themes/tokyo-night/colors.toml";

const PANEL_HEIGHT: u32 = 24;
const PANEL_ZONE: i32 = 24;
const PANEL_NAMESPACE_LEN: usize = 19; // "pikes-omarchy-slice"
const ANCHOR_TOP_SIDES: u32 = 1 | 4 | 8;
const BTN_LEFT: u32 = 272;

const KEY_A: u32 = 30;
const KEY_B: u32 = 48;
const KEY_C: u32 = 46;
const KEY_D: u32 = 32;
const KEY_E: u32 = 18;
const KEY_F: u32 = 33;
const KEY_G: u32 = 34;
const KEY_H: u32 = 35;
const KEY_I: u32 = 23;
const KEY_J: u32 = 36;
const KEY_K: u32 = 37;
const KEY_L: u32 = 38;
const KEY_M: u32 = 50;
const KEY_N: u32 = 49;
const KEY_RETURN: u32 = 28;
const MOD_ALT: u32 = 8;

const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];

const PANEL_BAND_LEN: usize = OUTPUT_WIDTH as usize * PANEL_HEIGHT as usize * 4;

fn sh_quote(path: &Path) -> String {
    let s = path.to_string_lossy();
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn pixel(pixels: &[u8], x: usize, y: usize) -> [u8; 4] {
    let i = (y * OUTPUT_WIDTH as usize + x) * 4;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
}

fn region_all(pixels: &[u8], x0: usize, x1: usize, y0: usize, y1: usize, color: [u8; 4]) -> bool {
    for y in y0..y1 {
        for x in x0..x1 {
            if pixel(pixels, x, y) != color {
                return false;
            }
        }
    }
    true
}

fn count_color(pixels: &[u8], x0: usize, x1: usize, y0: usize, y1: usize, color: [u8; 4]) -> usize {
    let mut count = 0usize;
    for y in y0..y1 {
        for x in x0..x1 {
            if pixel(pixels, x, y) == color {
                count += 1;
            }
        }
    }
    count
}

fn panel_band(pixels: &[u8]) -> &[u8] {
    &pixels[..PANEL_BAND_LEN]
}

fn panel_theme_ok(pixels: &[u8], theme: &ThemeExpect, active_workspace: u32) -> bool {
    if !region_all(pixels, 160, 164, 0, 24, theme.bg) {
        return false;
    }
    if !region_all(pixels, 164, 292, 0, 4, theme.bg) {
        return false;
    }
    for index in 0..10usize {
        let accent = count_color(pixels, index * 16, (index + 1) * 16, 0, 24, theme.accent);
        if index as u32 + 1 == active_workspace {
            if accent < 200 {
                return false;
            }
        } else if accent != 0 {
            return false;
        }
    }
    count_color(pixels, 296, 320, 0, 24, theme.fg) >= 300
}

fn assert_panel_theme(pixels: &[u8], theme: &ThemeExpect, active_workspace: u32, what: &str) {
    assert!(
        region_all(pixels, 160, 164, 0, 24, theme.bg),
        "{what}: panel background gap must be exact theme background"
    );
    assert!(
        region_all(pixels, 164, 292, 0, 4, theme.bg),
        "{what}: panel top background strip must be exact theme background"
    );
    for index in 0..10usize {
        let accent = count_color(pixels, index * 16, (index + 1) * 16, 0, 24, theme.accent);
        if index as u32 + 1 == active_workspace {
            assert!(
                accent >= 200,
                "{what}: active workspace {} block accent pixels={accent}",
                index + 1
            );
        } else {
            assert_eq!(
                accent,
                0,
                "{what}: inactive workspace {} block must have no accent",
                index + 1
            );
        }
    }
    assert!(
        count_color(pixels, 296, 320, 0, 24, theme.fg) >= 300,
        "{what}: status chip must carry exact theme foreground"
    );
}

fn root_theme_ok(pixels: &[u8], theme: &ThemeExpect) -> bool {
    region_all(
        pixels,
        0,
        OUTPUT_WIDTH as usize,
        PANEL_HEIGHT as usize,
        OUTPUT_HEIGHT as usize,
        theme.bg,
    )
}

struct ThemeExpect {
    bg: [u8; 4],
    fg: [u8; 4],
    accent: [u8; 4],
    bg_hex: String,
    fg_hex: String,
    accent_hex: String,
}

fn load_theme(path: &Path) -> ThemeExpect {
    let text = fs::read_to_string(path).expect("pinned Omarchy colors.toml readable");
    let colors = parse_omarchy_colors(&text).expect("parse pinned Omarchy colors.toml");
    assert_eq!(colors.background, [0x1a, 0x1b, 0x26]);
    assert_eq!(colors.foreground, [0xa9, 0xb1, 0xd6]);
    assert_eq!(colors.accent, [0x7a, 0xa2, 0xf7]);
    let bg = rgb_to_xrgb_bytes(colors.background);
    let fg = rgb_to_xrgb_bytes(colors.foreground);
    let accent = rgb_to_xrgb_bytes(colors.accent);
    ThemeExpect {
        bg,
        fg,
        accent,
        bg_hex: xrgb_bytes_to_hex(bg),
        fg_hex: xrgb_bytes_to_hex(fg),
        accent_hex: xrgb_bytes_to_hex(accent),
    }
}

fn quickshell_version_string() -> String {
    let output = Command::new("quickshell")
        .arg("--version")
        .output()
        .expect("run quickshell --version (pinned lab image must include quickshell)");
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    text.lines()
        .find(|line| line.contains("Quickshell"))
        .unwrap_or("Quickshell version: unknown")
        .trim()
        .to_string()
}

fn foot_version_string() -> String {
    let output = Command::new("foot")
        .arg("--version")
        .output()
        .expect("run foot --version (pinned lab image must include foot)");
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    text.lines()
        .find(|line| line.contains("foot version"))
        .unwrap_or("foot version: unknown")
        .trim()
        .to_string()
}

fn slice_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("lab/omarchy-slice")
}

fn run_adapter(sess: &SessionProc, args: &[&str]) -> (bool, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_pikes"))
        .arg("omarchy-adapter")
        .arg("--runtime-dir")
        .arg(&sess.runtime_dir)
        .args(args)
        .output()
        .expect("run pikes omarchy-adapter");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn ctl_ok(sess: &SessionProc, command: &str) -> String {
    let response = sess.ctl(command);
    assert!(
        response.starts_with("ok"),
        "ctl {command:?} failed: {response}"
    );
    response
}

fn synth_modifiers(sess: &SessionProc, depressed: u32) {
    let response = ctl_ok(sess, &format!("synthetic-modifiers {depressed} 0 0 0"));
    assert!(
        response.contains("applied") || response.contains("no-focus"),
        "modifiers {depressed} unexpected: {response}"
    );
    thread::sleep(Duration::from_millis(5));
}

fn synth_key(sess: &SessionProc, keycode: u32) -> String {
    let press = ctl_ok(sess, &format!("synthetic-key {keycode} pressed"));
    assert!(
        press.contains("applied") || press.contains("consumed") || press.contains("no-focus"),
        "key press {keycode} unexpected: {press}"
    );
    let release = ctl_ok(sess, &format!("synthetic-key {keycode} released"));
    assert!(
        release.contains("applied") || release.contains("consumed") || release.contains("no-focus"),
        "key release {keycode} unexpected: {release}"
    );
    thread::sleep(Duration::from_millis(5));
    press
}

fn shortcut(sess: &SessionProc, depressed: u32, keycode: u32) {
    synth_modifiers(sess, depressed);
    let press = ctl_ok(sess, &format!("synthetic-key {keycode} pressed"));
    assert!(
        press.contains("consumed"),
        "bound key not consumed: {press}"
    );
    let release = ctl_ok(sess, &format!("synthetic-key {keycode} released"));
    assert!(
        release.contains("consumed"),
        "bound key release not consumed: {release}"
    );
    synth_modifiers(sess, 0);
}

fn type_keys_line(sess: &SessionProc, keys: &[u32]) {
    for key in keys {
        synth_key(sess, *key);
    }
    synth_key(sess, KEY_RETURN);
}

fn wait_quiet(sess: &SessionProc, what: &str) -> BTreeMap<String, String> {
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        T,
        what,
    )
}

fn wait_stable_output<F: FnMut(&[u8]) -> bool>(
    sess: &SessionProc,
    min_epoch: u64,
    timeout: Duration,
    mut accept: F,
    what: &str,
) -> Vec<u8> {
    let deadline = Instant::now() + timeout;
    let mut last: Option<Vec<u8>> = None;
    loop {
        let status = sess.status();
        let quiet = status.get("phase").is_some_and(|v| v == "running")
            && status.get("restoring").is_some_and(|v| v == "0")
            && status.get("in_flight").is_some_and(|v| v == "0")
            && status.get("pending_callbacks").is_some_and(|v| v == "0");
        if quiet {
            if let Some((hdr, pixels)) = sess.read_output() {
                if hdr.epoch >= min_epoch && hdr.seq > 0 && accept(&pixels) {
                    if last.as_ref() == Some(&pixels) {
                        return pixels;
                    }
                    last = Some(pixels);
                } else {
                    last = None;
                }
            }
        } else {
            last = None;
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for stable output {what}; status={status:?}");
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn wait_panel_frame(
    sess: &SessionProc,
    theme: &ThemeExpect,
    active_workspace: u32,
    expected_band: Option<&[u8]>,
    what: &str,
) -> Vec<u8> {
    wait_stable_output(
        sess,
        1,
        STEP_BOUND,
        |p| {
            if !panel_theme_ok(p, theme, active_workspace) {
                return false;
            }
            match expected_band {
                Some(expected) => panel_band(p) == expected,
                None => true,
            }
        },
        what,
    )
}

fn wait_proc_gone(pid: u32, timeout: Duration) -> Result<(), String> {
    if pid == 0 {
        return Ok(());
    }
    wait_until(
        || !Path::new(&format!("/proc/{pid}")).exists(),
        timeout,
        &format!("process {pid} gone"),
    )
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
    let path = format!("/proc/{pid}/task/{pid}/children");
    fs::read_to_string(path)
        .unwrap_or_default()
        .split_whitespace()
        .filter_map(|s| s.parse::<u32>().ok())
        .collect()
}

fn cmdline_matches(pid: u32, parts: &[&str]) -> bool {
    let Ok(raw) = fs::read(format!("/proc/{pid}/cmdline")) else {
        return false;
    };
    let text = String::from_utf8_lossy(&raw);
    parts.iter().all(|part| text.contains(part))
}

fn find_descendant(root: u32, parts: &[&str]) -> Option<u32> {
    let mut frontier = vec![root];
    for _ in 0..8 {
        let mut next = Vec::new();
        for pid in frontier {
            for child in proc_children(pid) {
                if cmdline_matches(child, parts) {
                    return Some(child);
                }
                next.push(child);
            }
        }
        if next.is_empty() {
            break;
        }
        frontier = next;
    }
    None
}

fn wait_adapter_pid(shell_pid: u32) -> u32 {
    let deadline = Instant::now() + T;
    loop {
        if let Some(pid) = find_descendant(shell_pid, &["omarchy-adapter", "--watch"]) {
            return pid;
        }
        assert!(
            Instant::now() < deadline,
            "timeout finding omarchy-adapter child of quickshell {shell_pid}"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

struct AppProc {
    child: Child,
    pid: u32,
    log_path: PathBuf,
    out_path: PathBuf,
    reaped: bool,
}

impl AppProc {
    fn alive(&mut self) -> bool {
        if self.reaped {
            return false;
        }
        matches!(self.child.try_wait(), Ok(None))
    }

    fn assert_alive(&mut self, context: &str) {
        assert!(
            self.alive(),
            "process {} exited during {context}; log={:?}",
            self.pid,
            self.log_text()
        );
    }

    fn log_text(&self) -> String {
        let mut text = fs::read_to_string(&self.log_path).unwrap_or_default();
        text.push_str(&fs::read_to_string(&self.out_path).unwrap_or_default());
        text
    }

    fn terminate(&mut self) {
        if self.reaped {
            return;
        }
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait().expect("reap process");
        self.reaped = true;
    }
}

impl Drop for AppProc {
    fn drop(&mut self) {
        if !self.reaped {
            if matches!(self.child.try_wait(), Ok(None)) {
                let _ = self.child.kill();
            }
            let _ = self.child.wait();
            self.reaped = true;
        }
    }
}

fn spawn_shell_slice(sess: &SessionProc, adapter_log: &Path) -> AppProc {
    let runtime = &sess.runtime_dir;
    let dir = runtime.join("slice");
    let home = dir.join("home");
    let config_home = home.join("config");
    let cache_home = home.join("cache");
    let data_home = home.join("data");
    let state_home = home.join("state");
    fs::create_dir_all(&config_home).expect("create slice config home");
    fs::create_dir_all(&cache_home).expect("create slice cache home");
    fs::create_dir_all(&data_home).expect("create slice data home");
    fs::create_dir_all(&state_home).expect("create slice state home");
    let slice = slice_dir();
    assert!(
        slice.join("shell.qml").exists(),
        "QML shell slice missing: {}",
        slice.display()
    );
    let log_path = dir.join("quickshell.log");
    let out_path = dir.join("quickshell.out");
    let out_file = File::create(&out_path).expect("create quickshell stdout");
    let log_file = File::create(&log_path).expect("create quickshell log");
    let wayland_display = sess
        .socket_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("wayland-0")
        .to_string();
    let mut cmd = Command::new("quickshell");
    cmd.arg("-p").arg(&slice);
    cmd.env_clear()
        .env(
            "PATH",
            "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        )
        .env("HOME", &home)
        .env("XDG_RUNTIME_DIR", runtime)
        .env("XDG_CONFIG_HOME", &config_home)
        .env("XDG_CACHE_HOME", &cache_home)
        .env("XDG_DATA_HOME", &data_home)
        .env("XDG_STATE_HOME", &state_home)
        .env("XDG_DATA_DIRS", "/usr/local/share:/usr/share")
        .env("WAYLAND_DISPLAY", &wayland_display)
        .env("QT_QPA_PLATFORM", "wayland")
        .env("QT_QUICK_BACKEND", "software")
        .env("QT_LOGGING_RULES", "*.debug=false")
        .env("PIKES_ADAPTER_BIN", env!("CARGO_BIN_EXE_pikes"))
        .env("PIKES_RUNTIME_DIR", runtime)
        .env("PIKES_ADAPTER_LOG", adapter_log)
        .env("LANG", "C.UTF-8")
        .env("LC_ALL", "C.UTF-8")
        .env("TMPDIR", "/tmp")
        .stdin(Stdio::null())
        .stdout(Stdio::from(out_file))
        .stderr(Stdio::from(log_file));
    let child = cmd.spawn().expect("spawn real Quickshell shell slice");
    let pid = child.id();
    AppProc {
        child,
        pid,
        log_path,
        out_path,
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
        if self.reaped {
            return false;
        }
        matches!(self.child.try_wait(), Ok(None))
    }

    fn assert_alive(&mut self, context: &str) {
        assert!(
            self.alive(),
            "terminal process {} exited during {context}; log={:?}",
            self.pid,
            self.log_text()
        );
    }

    fn log_text(&self) -> String {
        fs::read_to_string(&self.log_path).unwrap_or_default()
    }

    fn proof_lines(&self) -> Vec<String> {
        fs::read_to_string(&self.proof)
            .unwrap_or_default()
            .lines()
            .map(|line| line.to_string())
            .collect()
    }

    fn terminate(&mut self) {
        if self.reaped {
            return;
        }
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait().expect("reap terminal process");
        self.reaped = true;
    }
}

impl Drop for TermProc {
    fn drop(&mut self) {
        if !self.reaped {
            if matches!(self.child.try_wait(), Ok(None)) {
                let _ = self.child.kill();
            }
            let _ = self.child.wait();
            self.reaped = true;
        }
    }
}

fn spawn_terminal(sess: &SessionProc, name: &str, title: &str) -> TermProc {
    let runtime = &sess.runtime_dir;
    let term_dir = runtime.join(name);
    let home = term_dir.join("home");
    let config = home.join("config");
    let cache = home.join("cache");
    fs::create_dir_all(&config).expect("create terminal config dir");
    fs::create_dir_all(&cache).expect("create terminal cache dir");
    let proof = term_dir.join("proof.txt");
    let script = term_dir.join("fixture.sh");
    let log_path = term_dir.join("foot.log");
    let out_path = term_dir.join("foot.out");

    let script_text = format!(
        "#!/bin/sh\n\
         printf 'PIKES-TERMINAL-READY\\n'\n\
         while IFS= read -r line; do\n\
         \tprintf '%s\\n' \"$line\" >> {proof}\n\
         \tprintf 'MARKER:%s\\n' \"$line\"\n\
         done\n",
        proof = sh_quote(&proof)
    );
    fs::write(&script, script_text).expect("write terminal fixture script");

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
        .arg("-T")
        .arg(title)
        .arg("-a")
        .arg("pikes.foot")
        .arg("-w")
        .arg("160x216")
        .arg("-D")
        .arg(runtime)
        .arg("/bin/sh")
        .arg(&script);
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

fn wait_proof_lines(path: &Path, expected: &[&str], timeout: Duration) {
    let result = wait_until(
        || {
            let text = fs::read_to_string(path).unwrap_or_default();
            let lines: Vec<&str> = if text.is_empty() {
                Vec::new()
            } else {
                text.lines().collect()
            };
            lines == expected
        },
        timeout,
        &format!("proof file lines {expected:?}"),
    );
    if let Err(e) = result {
        panic!(
            "{e}; proof={:?}",
            fs::read_to_string(path).unwrap_or_default()
        );
    }
}

fn assert_foot_log_clean(term: &TermProc) {
    let log = term.log_text();
    for fatal in [
        "failed to execute",
        "no clipboard available",
        "no compositor",
        "no sub compositor",
        "no shared memory buffers interface",
        "no XDG shell interface",
        "no seats available",
        "no monitors available",
    ] {
        assert!(
            !log.contains(fatal),
            "foot log contains fatal message {fatal:?}: {log}"
        );
    }
}

fn assert_panel_entry(entry: &LayerLayoutEntry, what: &str) {
    assert_eq!(entry.layer, 2, "{what}: panel layer");
    assert_eq!(entry.anchors, ANCHOR_TOP_SIDES, "{what}: panel anchors");
    assert_eq!(entry.req_w, 0, "{what}: panel req width");
    assert_eq!(entry.req_h, PANEL_HEIGHT, "{what}: panel req height");
    assert_eq!(entry.exclusive_zone, PANEL_ZONE, "{what}: exclusive zone");
    assert_eq!(entry.margin_top, 0, "{what}: margin top");
    assert_eq!(entry.margin_right, 0, "{what}: margin right");
    assert_eq!(entry.margin_bottom, 0, "{what}: margin bottom");
    assert_eq!(entry.margin_left, 0, "{what}: margin left");
    assert_eq!(entry.keyboard, 0, "{what}: keyboard interactivity");
    assert_eq!((entry.x, entry.y), (0, 0), "{what}: panel position");
    assert_eq!(
        (entry.width, entry.height),
        (OUTPUT_WIDTH, PANEL_HEIGHT),
        "{what}: panel geometry"
    );
    assert!(entry.mapped, "{what}: panel mapped");
    assert!(entry.configured, "{what}: panel configured");
    assert!(entry.initial_configured, "{what}: panel initial configure");
    assert_eq!(entry.acked_serial, Some(entry.serial), "{what}: ack serial");
    assert_eq!(
        entry.namespace_len, PANEL_NAMESPACE_LEN,
        "{what}: namespace length"
    );
}

fn wait_slice_panel(
    sess: &SessionProc,
    theme: &ThemeExpect,
    expected_connections: u32,
    what: &str,
) -> (BTreeMap<String, String>, LayerLayoutEntry) {
    let deadline = Instant::now() + STEP_BOUND;
    loop {
        let status = sess.status();
        let connections_ok = status.get("accepted_connections")
            == Some(&expected_connections.to_string())
            && status.get("active_connections") == Some(&expected_connections.to_string());
        if status.get("phase").is_some_and(|v| v == "running")
            && connections_ok
            && status.get("layer_count") == Some(&"1".to_string())
            && status.get("layer_mapped") == Some(&"1".to_string())
            && status.get("layer_configured") == Some(&"1".to_string())
            && status
                .get("theme_background")
                .is_some_and(|v| v == &theme.bg_hex)
            && status
                .get("theme_foreground")
                .is_some_and(|v| v == &theme.fg_hex)
            && status
                .get("theme_accent")
                .is_some_and(|v| v == &theme.accent_hex)
            && status.get("theme_source").is_some_and(|v| v == "file")
            && parse_usable_area(&status).ok() == Some((0, PANEL_ZONE, 320, 216))
        {
            let layout = parse_layer_layout(&status).expect("parse layer_layout");
            if layout.len() == 1 {
                assert_panel_entry(&layout[0], what);
                return (status, layout[0].clone());
            }
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for real Quickshell panel: {what}; status={status:?}");
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn wait_wm<F: FnMut(&[WmLayoutEntry]) -> bool>(
    sess: &SessionProc,
    mut pred: F,
    what: &str,
) -> (BTreeMap<String, String>, Vec<WmLayoutEntry>) {
    let deadline = Instant::now() + T;
    loop {
        let status = sess.status();
        let layout = parse_wm_layout(&status).expect("parse wm_layout");
        if pred(&layout) {
            return (status, layout);
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for wm layout: {what}; status={status:?}");
        }
        thread::sleep(Duration::from_millis(3));
    }
}

fn adapter_log_text(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

fn adapter_last_state(path: &Path) -> Option<String> {
    adapter_log_text(path)
        .lines()
        .rev()
        .find(|line| line.contains("\"type\":\"state\""))
        .map(|line| line.to_string())
}

fn wait_adapter_state<F: FnMut(&str) -> bool>(path: &Path, mut pred: F, what: &str) -> String {
    let deadline = Instant::now() + T;
    loop {
        if let Some(state) = adapter_last_state(path) {
            if pred(&state) {
                return state;
            }
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for adapter state: {what}; log={:?}",
                adapter_log_text(path)
            );
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn adapter_event_present(path: &Path, needle: &str) -> bool {
    adapter_log_text(path)
        .lines()
        .any(|line| line.contains(needle))
}

fn sample_metrics(sess: &SessionProc, fd_max: &mut usize, rss_min: &mut u64, rss_max: &mut u64) {
    *fd_max = (*fd_max).max(sess.fd_count());
    let rss = sess.rss_kib();
    *rss_min = (*rss_min).min(rss);
    *rss_max = (*rss_max).max(rss);
}

fn write_artifact(name: &str, summary: &str) {
    for line in summary.lines() {
        println!("omarchy-court: {line}");
    }
    if let Some(dir) = std::env::var_os("PIKES_ARTIFACT_DIR") {
        let dir = PathBuf::from(dir);
        fs::create_dir_all(&dir).expect("create artifact dir");
        let path = dir.join(format!("omarchy-court-{name}.txt"));
        fs::write(&path, summary).expect("write omarchy court artifact");
        println!("omarchy-court artifact: {}", path.display());
    }
}

fn copy_artifact_log(name: &str, src: &Path) {
    if let Some(dir) = std::env::var_os("PIKES_ARTIFACT_DIR") {
        let path = PathBuf::from(dir).join(format!("omarchy-court-{name}"));
        if fs::copy(src, &path).is_ok() {
            println!("omarchy-court artifact: {}", path.display());
        }
    }
}

#[ignore = "run via ./lab/run omarchy-court (requires quickshell, foot and the lock-fixture binary in the pinned lab image)"]
#[test]
fn real_quickshell_omarchy_slice_desktop_recovery_and_lock() {
    let started = Instant::now();
    let quickshell_version = quickshell_version_string();
    let foot_version = foot_version_string();
    let theme_path = Path::new(THEME_PATH);
    assert!(
        theme_path.exists(),
        "pinned theme file missing: {THEME_PATH}"
    );
    let theme = load_theme(theme_path);
    let mut sess = SessionProc::launch_wm_with_theme(theme_path);
    sess.wait_epoch_running(1, T);

    let adapter_log = sess.runtime_dir.join("adapter-events.jsonl");
    let mut shell = spawn_shell_slice(&sess, &adapter_log);
    let (slice_status, panel_entry) =
        wait_slice_panel(&sess, &theme, 1, "initial Quickshell panel");
    let panel_key = panel_entry.key();
    assert!(
        panel_key.starts_with("1:"),
        "Quickshell must own the first accepted connection: {panel_key}"
    );
    assert_eq!(slice_status["theme_source"], "file");
    shell.assert_alive("initial panel map");
    let shell_pid = shell.pid;
    let adapter_pid = wait_adapter_pid(shell_pid);
    assert!(proc_alive(adapter_pid), "adapter child must be alive");

    // Adapter initial state and panel event from the real Quickshell slice.
    let initial_state = wait_adapter_state(
        &adapter_log,
        |s| {
            s.contains("\"workspace\":1")
                && s.contains("\"layersMapped\":1")
                && s.contains("\"usableArea\":{\"x\":0,\"y\":24,\"width\":320,\"height\":216}")
                && s.contains("\"background\":\"#1a1b26\"")
                && s.contains("\"foreground\":\"#a9b1d6\"")
                && s.contains("\"accent\":\"#7aa2f7\"")
        },
        "adapter initial state with panel usable area and theme",
    );
    assert!(initial_state.contains("\"focus\":null"));
    assert!(initial_state.contains("\"locked\":false"));
    assert!(adapter_event_present(
        &adapter_log,
        "\"name\":\"panel_changed\""
    ));

    let empty_panel_frame = wait_panel_frame(&sess, &theme, 1, None, "empty desktop panel pixels");
    assert_panel_theme(&empty_panel_frame, &theme, 1, "empty desktop panel");
    assert!(
        root_theme_ok(&empty_panel_frame, &theme),
        "empty workspace must show exact theme root background"
    );
    let band_empty = panel_band(&empty_panel_frame).to_vec();
    let connections_shell = sess.status()["active_connection_ids"].clone();
    assert_eq!(connections_shell, "1");

    // First real unmodified foot terminal.
    let mut term1 = spawn_terminal(&sess, "term1", "pikes-t1");
    let t1_pid = term1.pid;
    let (t1_status, t1_layout) = wait_wm(
        &sess,
        |l| {
            l.len() == 1
                && l[0].workspace == 1
                && l[0].visible
                && l[0].x == 0
                && l[0].y == PANEL_ZONE
                && l[0].tile_w == 320
                && l[0].tile_h == 216
                && l[0].configured_w == 320
                && l[0].configured_h == 216
                && l[0].focused
                && l[0].src_w > 0
        },
        "first foot terminal tiled below Quickshell panel",
    );
    let t1_key = t1_layout[0].key();
    assert_eq!(t1_status["accepted_connections"], "2");
    assert_eq!(t1_status["keyboard_focus"], t1_key);
    assert_eq!(t1_status["wm_focus"], t1_key);
    assert_eq!(parse_usable_area(&t1_status).unwrap(), (0, 24, 320, 216));
    term1.assert_alive("initial tile");
    let state = wait_adapter_state(
        &adapter_log,
        |s| {
            s.contains("\"appId\":\"pikes.foot\"")
                && s.contains("\"title\":\"pikes-t1\"")
                && s.contains(&format!("\"focus\":{{\"id\":\"{t1_key}\""))
                && s.contains("\"windowsTotal\":1")
        },
        "adapter reflects first foot app_id/title/focus",
    );
    assert!(state.contains("\"visible\":true"));
    let frame_t1 = wait_panel_frame(&sess, &theme, 1, None, "panel after first terminal focus");
    assert_panel_theme(&frame_t1, &theme, 1, "after first terminal");
    let band_t1 = panel_band(&frame_t1).to_vec();
    assert_ne!(
        band_t1, band_empty,
        "panel focus label must change when a real window gains focus"
    );
    assert!(
        count_color(&frame_t1, 0, 320, 24, 240, theme.bg) < 40_000,
        "first terminal tile must occupy the usable area below the panel"
    );

    // Second real unmodified foot terminal.
    let mut term2 = spawn_terminal(&sess, "term2", "pikes-t2");
    let t2_pid = term2.pid;
    let (t2_status, t2_layout) = wait_wm(
        &sess,
        |l| {
            l.len() == 2
                && l.iter().all(|e| {
                    e.workspace == 1
                        && e.visible
                        && e.y == PANEL_ZONE
                        && e.tile_w == 160
                        && e.tile_h == 216
                        && e.configured_w == 160
                        && e.configured_h == 216
                        && e.src_w > 0
                })
                && l.iter().filter(|e| e.focused).count() == 1
                && l.iter().any(|e| e.x == 0)
                && l.iter().any(|e| e.x == 160)
        },
        "two foot terminals tiled below Quickshell panel",
    );
    assert_eq!(t2_status["accepted_connections"], "3");
    let connections = t2_status["active_connection_ids"].clone();
    assert_eq!(connections, "1,2,3");
    let t2_key = t2_layout
        .iter()
        .find(|e| e.focused)
        .expect("focused terminal")
        .key();
    assert_eq!(t2_layout[0].key(), t1_key);
    assert_eq!(t2_layout[1].key(), t2_key);
    assert_eq!(t2_status["keyboard_focus"], t2_key);
    assert_eq!(t2_status["wm_focus"], t2_key);
    let state = wait_adapter_state(
        &adapter_log,
        |s| {
            s.contains("\"title\":\"pikes-t2\"")
                && s.contains(&format!("\"focus\":{{\"id\":\"{t2_key}\""))
                && s.contains("\"windowsTotal\":2")
                && s.contains("\"title\":\"pikes-t1\"")
        },
        "adapter reflects second foot terminal focus and both windows",
    );
    assert!(state.contains("\"visible\":true"));
    let frame_t2 = wait_panel_frame(&sess, &theme, 1, None, "panel after second terminal focus");
    assert_panel_theme(&frame_t2, &theme, 1, "after second terminal");
    let band_t2 = panel_band(&frame_t2).to_vec();
    assert_ne!(
        band_t2, band_t1,
        "panel focus label must change between terminals"
    );
    assert!(adapter_event_present(
        &adapter_log,
        "\"name\":\"focus_changed\""
    ));
    assert!(adapter_event_present(
        &adapter_log,
        "\"name\":\"windows_changed\""
    ));

    // Focused terminal typing (t2), then shortcut focus to t1, adapter focus
    // command to t2, and a real Quickshell pointer click switching workspace.
    type_keys_line(&sess, &[KEY_A, KEY_B]);
    wait_proof_lines(&term2.proof, &["ab"], STEP_BOUND);
    assert!(term1.proof_lines().is_empty());

    shortcut(&sess, MOD_ALT, KEY_H);
    let _ = sess.wait_status(
        |s| s.get("wm_focus").is_some_and(|v| v == &t1_key),
        T,
        "Alt+h focus previous terminal",
    );
    let _ = wait_adapter_state(
        &adapter_log,
        |s| s.contains(&format!("\"focus\":{{\"id\":\"{t1_key}\"")),
        "adapter focus t1 after Alt+h",
    );
    let frame_back_t1 = wait_panel_frame(
        &sess,
        &theme,
        1,
        Some(&band_t1),
        "panel returns byte-identically to t1 focus band",
    );
    assert_eq!(panel_band(&frame_back_t1), band_t1.as_slice());
    type_keys_line(&sess, &[KEY_C, KEY_D]);
    wait_proof_lines(&term1.proof, &["cd"], STEP_BOUND);

    let (ok, stdout, stderr) = run_adapter(&sess, &["--focus", "next"]);
    assert!(
        ok && stdout.contains("ok wm-focus next"),
        "adapter focus next failed: stderr={stderr}"
    );
    let _ = sess.wait_status(
        |s| s.get("wm_focus").is_some_and(|v| v == &t2_key),
        T,
        "adapter --focus next applies",
    );
    let _ = wait_adapter_state(
        &adapter_log,
        |s| s.contains(&format!("\"focus\":{{\"id\":\"{t2_key}\"")),
        "adapter focus t2 after --focus next",
    );
    let frame_back_t2 = wait_panel_frame(
        &sess,
        &theme,
        1,
        Some(&band_t2),
        "panel returns byte-identically to t2 focus band",
    );
    assert_eq!(panel_band(&frame_back_t2), band_t2.as_slice());
    type_keys_line(&sess, &[KEY_E, KEY_F]);
    wait_proof_lines(&term2.proof, &["ab", "ef"], STEP_BOUND);

    // Workspace switch via adapter command: empty workspace 2 shows exact
    // theme background with the Quickshell panel moved to workspace 2.
    let (ok, _, stderr) = run_adapter(&sess, &["--workspace", "2"]);
    assert!(ok, "adapter workspace 2 failed: {stderr:?}");
    let (ws2_status, ws2_layout) = wait_wm(
        &sess,
        |l| l.len() == 2 && l.iter().all(|e| !e.visible),
        "workspace 2 hides both terminals",
    );
    assert_eq!(ws2_status["workspace"], "2");
    assert_eq!(ws2_status["accepted_connections"], "3");
    assert_eq!(ws2_status["active_connection_ids"], connections);
    assert_eq!(parse_usable_area(&ws2_status).unwrap(), (0, 24, 320, 216));
    assert_eq!(ws2_layout.len(), 2);
    let _ = wait_adapter_state(
        &adapter_log,
        |s| {
            s.contains("\"workspace\":2")
                && s.contains("\"focus\":null")
                && s.contains("\"visible\":false")
                && s.contains("\"active\":true")
        },
        "adapter state for workspace 2",
    );
    assert!(adapter_event_present(
        &adapter_log,
        "\"name\":\"workspace_changed\""
    ));
    let frame_ws2 = wait_panel_frame(&sess, &theme, 2, None, "workspace 2 panel + root theme");
    assert_panel_theme(&frame_ws2, &theme, 2, "workspace 2 panel");
    assert!(
        root_theme_ok(&frame_ws2, &theme),
        "workspace 2 root background must be exact theme background"
    );
    let band_ws2 = panel_band(&frame_ws2).to_vec();
    assert_ne!(band_ws2, band_t2);
    term1.assert_alive("workspace 2");
    term2.assert_alive("workspace 2");
    shell.assert_alive("workspace 2");

    // Click workspace 1 in the real Quickshell panel: Qt QML MouseArea ->
    // execDetached native adapter -> authority workspace 1, focus restored.
    ctl_ok(&sess, "synthetic-pointer-move 14 12");
    let pointer_panel = sess.wait_status(
        |s| s.get("pointer_focus").is_some_and(|f| f == &panel_key),
        T,
        "pointer focus on real Quickshell panel",
    );
    assert_eq!(pointer_panel["keyboard_focus"], "-");
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} pressed"),
    );
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} released"),
    );
    let click_status = sess.wait_status(
        |s| {
            s.get("workspace").is_some_and(|v| v == "1")
                && s.get("wm_focus").is_some_and(|v| v == &t2_key)
                && s.get("keyboard_focus").is_some_and(|v| v == &t2_key)
        },
        T,
        "real panel click switches to workspace 1 and restores focus",
    );
    assert_eq!(click_status["active_connection_ids"], connections);
    let (click_layout_status, click_layout) = wait_wm(
        &sess,
        |l| {
            l.len() == 2
                && l.iter()
                    .all(|e| e.visible && e.y == PANEL_ZONE && e.tile_h == 216)
                && l.iter().filter(|e| e.focused).count() == 1
                && l.iter()
                    .find(|e| e.focused)
                    .is_some_and(|e| e.key() == t2_key)
        },
        "workspace 1 terminals restored after panel click",
    );
    assert_eq!(click_layout_status["usable_area"], "0,24,320,216");
    assert_eq!(click_layout.len(), 2);
    let _ = wait_adapter_state(
        &adapter_log,
        |s| {
            s.contains("\"workspace\":1")
                && s.contains(&format!("\"focus\":{{\"id\":\"{t2_key}\""))
                && s.contains("\"title\":\"pikes-t2\"")
        },
        "adapter state restored after panel click",
    );
    let frame_click = wait_panel_frame(
        &sess,
        &theme,
        1,
        Some(&band_t2),
        "panel after click equals t2 focus band",
    );
    assert_eq!(panel_band(&frame_click), band_t2.as_slice());
    type_keys_line(&sess, &[KEY_G, KEY_H]);
    wait_proof_lines(&term2.proof, &["ab", "ef", "gh"], STEP_BOUND);
    term1.assert_alive("after panel click");
    term2.assert_alive("after panel click");
    shell.assert_alive("after panel click");
    assert_foot_log_clean(&term1);
    assert_foot_log_clean(&term2);
    assert_eq!(shell.pid, shell_pid);
    assert_eq!(adapter_pid, wait_adapter_pid(shell_pid));
    assert!(proc_alive(adapter_pid));

    let fd_baseline = sess.fd_count();
    let mut fd_max = fd_baseline;
    let rss_baseline = sess.rss_kib();
    let mut rss_min = rss_baseline;
    let mut rss_max = rss_baseline;
    sample_metrics(&sess, &mut fd_max, &mut rss_min, &mut rss_max);

    // --- Idle presentation worker SIGKILL with shell slice + adapter + 2 foot ---
    let pre_idle = wait_quiet(&sess, "pre idle kill quiet");
    assert_eq!(pre_idle["accepted_connections"], "3");
    assert_eq!(pre_idle["active_connections"], "3");
    assert_eq!(pre_idle["active_connection_ids"], connections);
    assert_eq!(pre_idle["keyboard_focus"], t2_key);
    assert_eq!(pre_idle["wm_focus"], t2_key);
    assert_eq!(pre_idle["workspace"], "1");
    let pre_kill_pixels = sess.read_output().expect("pre-idle-kill output").1;
    assert_panel_theme(&pre_kill_pixels, &theme, 1, "pre idle kill");
    assert_eq!(panel_band(&pre_kill_pixels), band_t2.as_slice());
    let pre_kill_hash = fnv1a64(&pre_kill_pixels);
    let pre_kill_worker: u32 = pre_idle["worker_pid"].parse().expect("worker pid");
    let pre_kill_epoch: u64 = pre_idle["epoch"].parse().expect("epoch");
    let pre_kill_layers = parse_layer_layout(&pre_idle).unwrap();
    assert_eq!(pre_kill_layers.len(), 1);
    assert_eq!(pre_kill_layers[0].key(), panel_key);

    sess.kill_worker(Signal::KILL);
    let epoch1 = pre_kill_epoch + 1;
    let restored_idle = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= epoch1)
                && s.get("accepted_connections") == Some(&"3".to_string())
                && s.get("active_connection_ids") == Some(&connections)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        STEP_BOUND,
        "idle worker kill recovery with Quickshell + adapter + two terminals",
    );
    let worker1: u32 = restored_idle["worker_pid"].parse().expect("worker1");
    assert_ne!(worker1, pre_kill_worker);
    let (hdr1, idle_pixels) = sess.wait_output_raw(
        epoch1,
        &pre_kill_pixels,
        STEP_BOUND,
        "byte-exact idle restored desktop pixels",
    );
    assert_eq!(hdr1.epoch, epoch1);
    assert_eq!(hdr1.pid, worker1);
    assert_eq!(idle_pixels, pre_kill_pixels);
    assert_eq!(fnv1a64(&idle_pixels), pre_kill_hash);
    assert_eq!(restored_idle["accepted_connections"], "3");
    assert_eq!(restored_idle["active_connection_ids"], connections);
    assert_eq!(restored_idle["keyboard_focus"], t2_key);
    assert_eq!(restored_idle["wm_focus"], t2_key);
    assert_eq!(restored_idle["workspace"], "1");
    assert_eq!(restored_idle["usable_area"], "0,24,320,216");
    assert_eq!(restored_idle["theme_background"], theme.bg_hex);
    assert_eq!(restored_idle["theme_foreground"], theme.fg_hex);
    assert_eq!(restored_idle["theme_accent"], theme.accent_hex);
    assert_eq!(restored_idle["stale_rejected"], "0");
    assert_eq!(restored_idle["duplicates_ignored"], "0");
    let idle_layers = parse_layer_layout(&restored_idle).unwrap();
    assert_eq!(idle_layers.len(), 1);
    assert_panel_entry(&idle_layers[0], "idle recovery panel");
    assert_eq!(idle_layers[0].key(), panel_key);
    assert_eq!(idle_layers[0].acked_serial, pre_kill_layers[0].acked_serial);
    shell.assert_alive("idle recovery");
    term1.assert_alive("idle recovery");
    term2.assert_alive("idle recovery");
    assert_eq!((term1.pid, term2.pid), (t1_pid, t2_pid));
    assert_eq!(shell.pid, shell_pid);
    assert_eq!(adapter_pid, wait_adapter_pid(shell_pid));
    assert!(
        proc_alive(adapter_pid),
        "adapter must not restart on recovery"
    );

    let _ = wait_adapter_state(
        &adapter_log,
        |s| {
            s.contains("\"workspace\":1")
                && s.contains("\"title\":\"pikes-t2\"")
                && s.contains(&format!("\"focus\":{{\"id\":\"{t2_key}\""))
        },
        "adapter state consistent after idle recovery",
    );
    let idle_detect_us: u64 = restored_idle["last_detect_us"].parse().unwrap_or(0);
    let idle_recover_us: u64 = restored_idle["last_recover_us"].parse().unwrap_or(0);
    sample_metrics(&sess, &mut fd_max, &mut rss_min, &mut rss_max);

    // Same terminal connection/PTY continues; panel band stays byte-identical.
    type_keys_line(&sess, &[KEY_I, KEY_J]);
    wait_proof_lines(&term2.proof, &["ab", "ef", "gh", "ij"], STEP_BOUND);
    let after_idle_type = wait_quiet(&sess, "post idle recovery typing quiet");
    assert_eq!(after_idle_type["keyboard_focus"], t2_key);
    assert_eq!(after_idle_type["active_connection_ids"], connections);
    let after_idle_pixels = sess.read_output().expect("post idle typing output").1;
    assert_ne!(fnv1a64(&after_idle_pixels), pre_kill_hash);
    assert_eq!(
        panel_band(&after_idle_pixels),
        band_t2.as_slice(),
        "panel band must remain byte-identical after terminal typing post-recovery"
    );
    assert_panel_theme(&after_idle_pixels, &theme, 1, "post idle typing");

    // --- Active (paused during restoration) worker SIGKILL ---
    let pre_active = wait_quiet(&sess, "pre active recovery quiet");
    let pre_active_worker: u32 = pre_active["worker_pid"].parse().expect("worker pid");
    let pre_active_epoch: u64 = pre_active["epoch"].parse().expect("epoch");
    let (_, pre_active_pixels) = sess.read_output().expect("pre-active output");
    assert_panel_theme(&pre_active_pixels, &theme, 1, "pre active kill");
    assert_eq!(panel_band(&pre_active_pixels), band_t2.as_slice());
    let pre_active_hash = fnv1a64(&pre_active_pixels);
    sess.arm_fault("restore_pause");
    sess.kill_worker(Signal::KILL);
    let marker = sess.wait_fault_marker(STEP_BOUND);
    assert!(marker.exists(), "restore_pause marker missing");
    let paused_epoch = pre_active_epoch + 1;
    let paused = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "recovering")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= paused_epoch)
                && s.get("accepted_connections") == Some(&"3".to_string())
                && s.get("active_connection_ids") == Some(&connections)
        },
        STEP_BOUND,
        "paused replacement with Quickshell + adapter + terminals",
    );
    let paused_worker: u32 = paused["worker_pid"].parse().expect("paused worker pid");
    assert_ne!(paused_worker, pre_active_worker);
    let (phdr, ppixels) = sess.wait_output_raw(
        paused_epoch,
        &pre_active_pixels,
        STEP_BOUND,
        "paused replacement restored Quickshell desktop pixels",
    );
    assert_eq!(phdr.epoch, paused_epoch);
    assert_eq!(phdr.pid, paused_worker);
    assert_eq!(ppixels, pre_active_pixels);
    shell.assert_alive("active restore_pause");
    term1.assert_alive("active restore_pause");
    term2.assert_alive("active restore_pause");
    assert_eq!(shell.pid, shell_pid);
    assert_eq!(adapter_pid, wait_adapter_pid(shell_pid));
    assert!(proc_alive(adapter_pid));

    sess.kill_worker(Signal::KILL);
    let final_epoch = paused_epoch + 1;
    let recovered_active = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= final_epoch)
                && s.get("accepted_connections") == Some(&"3".to_string())
                && s.get("active_connection_ids") == Some(&connections)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        STEP_BOUND,
        "active recovery complete",
    );
    let worker2: u32 = recovered_active["worker_pid"].parse().expect("worker2");
    assert_ne!(worker2, paused_worker);
    let (fhdr, fpixels) = sess.wait_output_raw(
        final_epoch,
        &pre_active_pixels,
        STEP_BOUND,
        "final byte-exact Quickshell desktop pixels",
    );
    assert_eq!(fhdr.epoch, final_epoch);
    assert_eq!(fhdr.pid, worker2);
    assert_eq!(fpixels, pre_active_pixels);
    assert_eq!(fnv1a64(&fpixels), pre_active_hash);
    assert_eq!(recovered_active["accepted_connections"], "3");
    assert_eq!(recovered_active["active_connection_ids"], connections);
    assert_eq!(recovered_active["keyboard_focus"], t2_key);
    assert_eq!(recovered_active["wm_focus"], t2_key);
    assert_eq!(recovered_active["usable_area"], "0,24,320,216");
    assert_eq!(recovered_active["stale_rejected"], "0");
    assert_eq!(recovered_active["duplicates_ignored"], "0");
    let active_layers = parse_layer_layout(&recovered_active).unwrap();
    assert_eq!(active_layers.len(), 1);
    assert_panel_entry(&active_layers[0], "active recovery panel");
    assert_eq!(active_layers[0].key(), panel_key);
    assert!(active_layers[0].mapped && active_layers[0].configured);
    shell.assert_alive("active recovery");
    term1.assert_alive("active recovery");
    term2.assert_alive("active recovery");
    assert_eq!(
        (shell.pid, term1.pid, term2.pid),
        (shell_pid, t1_pid, t2_pid)
    );
    assert_eq!(adapter_pid, wait_adapter_pid(shell_pid));
    assert!(proc_alive(adapter_pid));
    let active_detect_us: u64 = recovered_active["last_detect_us"].parse().unwrap_or(0);
    let active_recover_us: u64 = recovered_active["last_recover_us"].parse().unwrap_or(0);
    sample_metrics(&sess, &mut fd_max, &mut rss_min, &mut rss_max);

    type_keys_line(&sess, &[KEY_K, KEY_L]);
    wait_proof_lines(&term2.proof, &["ab", "ef", "gh", "ij", "kl"], STEP_BOUND);
    let after_active = wait_quiet(&sess, "post active recovery typing quiet");
    assert_eq!(after_active["keyboard_focus"], t2_key);
    assert_eq!(after_active["active_connection_ids"], connections);
    let after_active_pixels = sess.read_output().expect("post active recovery output").1;
    assert_eq!(
        panel_band(&after_active_pixels),
        band_t2.as_slice(),
        "panel band must remain byte-identical after active recovery typing"
    );

    // --- Fail-closed lock + worker kill while locked + unlock restore ---

    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock fixture client");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit full lock surface");
    lock.wait_locked(T).expect("locked event");
    let lock_expected = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: LOCK_COL,
    }]);
    sess.wait_output_raw(
        final_epoch,
        &lock_expected,
        STEP_BOUND,
        "exact full-screen lock frame",
    );
    let locked_status = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("lock_outputs_secure_verified")
                    .is_some_and(|v| v == "1")
                && s.get("keyboard_focus") == s.get("lock_surface_keys")
        },
        T,
        "locked evidence and lock input focus",
    );
    let connections_with_lock = {
        let ids = locked_status["active_connection_ids"].clone();
        assert!(
            ids.starts_with(&format!("{connections},")),
            "lock connection must extend the existing connections: {ids}"
        );
        ids
    };
    assert_eq!(locked_status["accepted_connections"], "4");
    assert_eq!(
        locked_status["active_connection_ids"],
        connections_with_lock
    );
    assert_eq!(parse_layer_layout(&locked_status).unwrap().len(), 1);
    assert_eq!(
        parse_usable_area(&locked_status).unwrap(),
        (0, 24, 320, 216)
    );
    let lock_keys = locked_status["lock_surface_keys"].clone();
    assert_eq!(locked_status["keyboard_focus"], lock_keys);
    assert_ne!(locked_status["keyboard_focus"], t2_key);
    let _ = wait_adapter_state(
        &adapter_log,
        |s| s.contains("\"locked\":true") && s.contains("\"lockPhase\":\"locked\""),
        "adapter state reports lock truthfully",
    );
    assert!(adapter_event_present(
        &adapter_log,
        "\"name\":\"lock_changed\""
    ));
    let (ok, _, stderr) = run_adapter(&sess, &["--workspace", "2"]);
    assert!(!ok, "workspace command must be rejected while locked");
    assert!(
        stderr.contains("locked"),
        "unexpected locked command stderr: {stderr}"
    );
    let (ok, _, stderr) = run_adapter(&sess, &["--focus", "next"]);
    assert!(!ok, "focus command must be rejected while locked");
    assert!(stderr.contains("locked"));
    let status_after_locked_reject = sess.status();
    assert_eq!(status_after_locked_reject["workspace"], "1");
    assert_eq!(status_after_locked_reject["wm_focus"], t2_key);
    shell.assert_alive("locked");
    term1.assert_alive("locked");
    term2.assert_alive("locked");
    assert_eq!(adapter_pid, wait_adapter_pid(shell_pid));
    assert!(proc_alive(adapter_pid));

    // Worker SIGKILL while locked restores exact lock pixels and keeps the
    // shell/adapter/terminal connections and PIDs unchanged.
    let locked_epoch = sess.epoch();
    let locked_worker = sess.worker_pid();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(locked_epoch + 1, T);
    sess.wait_output_raw(
        locked_epoch + 1,
        &lock_expected,
        STEP_BOUND,
        "restored exact lock frame after worker kill",
    );
    let locked_recovered = wait_quiet(&sess, "recovered lock quiet");
    assert_ne!(locked_recovered["worker_pid"], locked_worker.to_string());
    assert_eq!(locked_recovered["lock_phase"], "locked");
    assert_eq!(locked_recovered["locked"], "1");
    assert_eq!(locked_recovered["accepted_connections"], "4");
    assert_eq!(
        locked_recovered["active_connection_ids"],
        connections_with_lock
    );
    assert_eq!(locked_recovered["keyboard_focus"], lock_keys);
    let (_, locked_after_kill) = sess.read_output().expect("locked output after kill");
    assert_eq!(locked_after_kill, lock_expected);
    assert_eq!(count_color(&locked_after_kill, 0, 320, 0, 24, theme.bg), 0);
    shell.assert_alive("worker recovery while locked");
    term1.assert_alive("worker recovery while locked");
    term2.assert_alive("worker recovery while locked");
    assert_eq!(
        (shell.pid, term1.pid, term2.pid),
        (shell_pid, t1_pid, t2_pid)
    );
    assert_eq!(adapter_pid, wait_adapter_pid(shell_pid));
    assert!(proc_alive(adapter_pid));
    let _ = wait_adapter_state(
        &adapter_log,
        |s| s.contains("\"locked\":true") && s.contains("\"lockPhase\":\"locked\""),
        "adapter state still locked after worker recovery",
    );

    // Unlock restores the exact pre-lock desktop frame (Quickshell panel +
    // two foot terminals) with the same connections/PIDs/focus.
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "unlocked")
                && s.get("locked").is_some_and(|v| v == "0")
        },
        T,
        "unlocked phase",
    );
    sess.wait_output_raw(
        locked_epoch + 1,
        &after_active_pixels,
        STEP_BOUND,
        "byte-exact restored Quickshell desktop after unlock",
    );
    let unlocked = wait_quiet(&sess, "post-unlock quiet");
    assert_eq!(unlocked["accepted_connections"], "4");
    assert_eq!(unlocked["active_connection_ids"], connections_with_lock);
    assert_eq!(unlocked["keyboard_focus"], t2_key);
    assert_eq!(unlocked["wm_focus"], t2_key);
    assert_eq!(unlocked["workspace"], "1");
    assert_eq!(unlocked["usable_area"], "0,24,320,216");
    let unlocked_layers = parse_layer_layout(&unlocked).unwrap();
    assert_eq!(unlocked_layers.len(), 1);
    assert_panel_entry(&unlocked_layers[0], "unlocked panel");
    assert_eq!(unlocked_layers[0].key(), panel_key);
    let (_, unlocked_pixels) = sess.read_output().expect("post-unlock output");
    assert_eq!(unlocked_pixels, after_active_pixels);
    assert_eq!(fnv1a64(&unlocked_pixels), fnv1a64(&after_active_pixels));
    assert_eq!(panel_band(&unlocked_pixels), band_t2.as_slice());
    let _ = wait_adapter_state(
        &adapter_log,
        |s| {
            s.contains("\"locked\":false")
                && s.contains("\"lockPhase\":\"unlocked\"")
                && s.contains("\"workspace\":1")
                && s.contains(&format!("\"focus\":{{\"id\":\"{t2_key}\""))
        },
        "adapter state restored after unlock",
    );

    type_keys_line(&sess, &[KEY_M, KEY_N]);
    wait_proof_lines(
        &term2.proof,
        &["ab", "ef", "gh", "ij", "kl", "mn"],
        STEP_BOUND,
    );
    let after_unlock = wait_quiet(&sess, "post-unlock typing quiet");
    assert_eq!(after_unlock["keyboard_focus"], t2_key);
    assert_eq!(after_unlock["active_connection_ids"], connections_with_lock);
    let after_unlock_pixels = sess.read_output().expect("post-unlock typing output").1;
    assert_eq!(
        panel_band(&after_unlock_pixels),
        band_t2.as_slice(),
        "panel band must stay byte-identical after unlock typing"
    );
    shell.assert_alive("post unlock");
    term1.assert_alive("post unlock");
    term2.assert_alive("post unlock");
    assert_eq!(
        (shell.pid, term1.pid, term2.pid),
        (shell_pid, t1_pid, t2_pid)
    );
    assert_eq!(adapter_pid, wait_adapter_pid(shell_pid));
    assert!(proc_alive(adapter_pid));
    assert_foot_log_clean(&term1);
    assert_foot_log_clean(&term2);
    sample_metrics(&sess, &mut fd_max, &mut rss_min, &mut rss_max);
    assert!(
        fd_max <= fd_baseline + 16,
        "authority FD growth exceeded bound: baseline={fd_baseline} max={fd_max}"
    );
    assert!(
        rss_max.saturating_sub(rss_baseline) <= 48 * 1024,
        "authority RSS growth exceeded bound: baseline={rss_baseline} max={rss_max} KiB"
    );

    assert!(
        started.elapsed() < Duration::from_secs(180),
        "omarchy court exceeded bounded duration: {:?}",
        started.elapsed()
    );

    let adapter_events = adapter_log_text(&adapter_log);
    let event_count = adapter_events
        .lines()
        .filter(|line| line.contains("\"type\":\"event\""))
        .count();
    let state_count = adapter_events
        .lines()
        .filter(|line| line.contains("\"type\":\"state\""))
        .count();
    assert!(
        event_count >= 5,
        "expected adapter diff events, got {event_count}"
    );
    assert!(
        state_count >= 5,
        "expected adapter state lines, got {state_count}"
    );

    let summary = format!(
        "test=real_quickshell_omarchy_slice_desktop_recovery_and_lock\n\
         result=PASS\n\
         backend=software-shm-headless output=320x240 backend_scope=software-headless-only\n\
         shell=quickshell_omarchy_slice\n\
         quickshell_version={quickshell_version}\n\
         qml_slice=lab/omarchy-slice/shell.qml\n\
         shell_pid={shell_pid}\n\
         adapter_process=omarchy-adapter\n\
         adapter_pid={adapter_pid}\n\
         adapter_protocol=1\n\
         adapter_state_lines={state_count}\n\
         adapter_event_lines={event_count}\n\
         adapter_log=omarchy-court-adapter-events.jsonl\n\
         terminal=foot\n\
         foot_version={foot_version}\n\
         foot_pid_t1={t1_pid}\n\
         foot_pid_t2={t2_pid}\n\
         theme={THEME_PATH}\n\
         theme_background=#{bg}\n\
         theme_foreground=#{fg}\n\
         theme_accent=#{accent}\n\
         panel_namespace=pikes-omarchy-slice\n\
         panel_key={panel_key}\n\
         panel_geometry=0,0,320,24\n\
         panel_exclusive_zone=24\n\
         panel_namespace_len={namespace_len}\n\
         usable_area=0,24,320,216\n\
         workspace_count=10\n\
         panel_theme_band_exact=true\n\
         panel_active_workspace_accent_exact=true\n\
         panel_status_chip_foreground_exact=true\n\
         root_background_theme_exact=true\n\
         panel_empty_hash={band_empty:#018x}\n\
         panel_t1_hash={band_t1:#018x}\n\
         panel_t2_hash={band_t2:#018x}\n\
         panel_ws2_hash={band_ws2:#018x}\n\
         focus_switch_alt_h_panel_exact=true\n\
         focus_switch_adapter_next_panel_exact=true\n\
         workspace_switch_adapter_command=true\n\
         workspace_switch_real_quickshell_pointer_click=true\n\
         click_pointer_focus={panel_key}\n\
         adapter_state_consistent=true\n\
         adapter_commands_locked_rejected=true\n\
         accepted_connections_initial=3\n\
         connection_ids={connections}\n\
         connections_with_lock={connections_with_lock}\n\
         shell_pid_unchanged=true\n\
         adapter_pid_unchanged=true\n\
         foot_pids_unchanged=true\n\
         pre_kill_hash={pre_kill_hash:#018x}\n\
         restored_idle_equal=true\n\
         pre_active_hash={pre_active_hash:#018x}\n\
         restored_active_equal=true\n\
         lock_scene_hash={lock_hash:#018x}\n\
         locked_scene_exact=true\n\
         lock_scene_restored_after_worker_kill=true\n\
         unlock_restored_desktop_exact=true\n\
         panel_band_identical_after_typing=true\n\
         proof_t1=cd\n\
         proof_t2=ab,ef,gh,ij,kl,mn\n\
         epoch_initial={pre_kill_epoch}\n\
         epoch_idle_recovered={epoch1}\n\
         epoch_paused={paused_epoch}\n\
         epoch_active_recovered={final_epoch}\n\
         epoch_locked={locked_epoch}\n\
         epoch_locked_recovered={locked_epoch_recovered}\n\
         worker_pid_initial={pre_kill_worker}\n\
         worker_pid_idle={worker1}\n\
         worker_pid_paused={paused_worker}\n\
         worker_pid_active={worker2}\n\
         idle_detect_us={idle_detect_us}\n\
         idle_recover_us={idle_recover_us}\n\
         active_detect_us={active_detect_us}\n\
         active_recover_us={active_recover_us}\n\
         fd_baseline={fd_baseline}\n\
         fd_max={fd_max}\n\
         rss_baseline_kib={rss_baseline}\n\
         rss_min_kib={rss_min}\n\
         rss_max_kib={rss_max}\n\
         elapsed_ms={}\n",
        started.elapsed().as_millis(),
        t1_pid = t1_pid,
        t2_pid = t2_pid,
        namespace_len = PANEL_NAMESPACE_LEN,
        bg = theme.bg_hex,
        fg = theme.fg_hex,
        accent = theme.accent_hex,
        band_empty = fnv1a64(&band_empty),
        band_t1 = fnv1a64(&band_t1),
        band_t2 = fnv1a64(&band_t2),
        band_ws2 = fnv1a64(&band_ws2),
        lock_hash = fnv1a64(&lock_expected),
        locked_epoch_recovered = locked_epoch + 1,
    );
    write_artifact("quickshell-desktop-recovery", &summary);
    copy_artifact_log("adapter-events.jsonl", &adapter_log);
    copy_artifact_log("quickshell.out", &shell.out_path);
    copy_artifact_log("quickshell.log", &shell.log_path);

    // Clean teardown: shells, adapter, terminals, lock client, authority/worker.
    let shell_children = proc_children(shell.pid);
    let t1_children = proc_children(term1.pid);
    let t2_children = proc_children(term2.pid);
    let last_worker: u32 = sess.worker_pid();
    drop(lock);
    term1.terminate();
    term2.terminate();
    shell.terminate();
    wait_proc_gone(term1.pid, STEP_BOUND).expect("foot t1 reaped");
    wait_proc_gone(term2.pid, STEP_BOUND).expect("foot t2 reaped");
    wait_proc_gone(shell.pid, STEP_BOUND).expect("quickshell reaped");
    for pid in shell_children
        .into_iter()
        .chain(t1_children)
        .chain(t2_children)
    {
        if proc_alive(pid) {
            let _ = kill_process(Pid::from_raw(pid as i32).expect("pid"), Signal::KILL);
        }
        wait_proc_gone(pid, STEP_BOUND).expect("child process reaped");
    }
    if proc_alive(adapter_pid) {
        let _ = kill_process(
            Pid::from_raw(adapter_pid as i32).expect("pid"),
            Signal::KILL,
        );
    }
    wait_proc_gone(adapter_pid, STEP_BOUND).expect("adapter process gone");
    sess.quit();
    wait_proc_gone(sess.pid, STEP_BOUND).expect("authority reaped");
    wait_proc_gone(last_worker, STEP_BOUND).expect("worker reaped");
}

// ---------------------------------------------------------------------------
// Unmodified Omarchy shell (pinned primary image) real-shell court
// ---------------------------------------------------------------------------

const REAL_SHELL_PATH: &str = "/usr/share/omarchy/shell";
const REAL_SHELL_QML: &str = "/usr/share/omarchy/shell/shell.qml";
const REAL_OMARCHY_PATH: &str = "/usr/share/omarchy";
const REAL_SHELL_BAR_ROWS: usize = 26;
const REAL_SHELL_BAR_NAME_LEN: usize = 11; // "omarchy-bar"
const REAL_SHELL_BOTTOM_NAME_LEN: usize = 16;
const REAL_SHELL_BACKGROUND_NAME_LEN: usize = 18;
const REAL_SHELL_PANEL_NAME_LEN: usize = 21;
const REAL_SHELL_MENU_NAME_LEN: usize = 12; // "omarchy-menu"
const REAL_SHELL_ANCHOR_TOP_SIDES: u32 = 1 | 4 | 8;
const REAL_SHELL_ANCHOR_ALL: u32 = 1 | 2 | 4 | 8;
const REAL_SHELL_ANCHOR_PANEL: u32 = 1 | 2 | 8;
const REAL_SHELL_BAR_HEIGHT: u32 = 26;
const REAL_SHELL_BAR_ZONE: i32 = 26;
const REAL_SHELL_BOTTOM_HEIGHT: u32 = 39;
const REAL_SHELL_PANEL_REQ_W: u32 = 399;
const REAL_SHELL_PANEL_X: i32 = -79;
const REAL_SHELL_USABLE_AREA: (i32, i32, u32, u32) = (0, 26, 320, 214);
const REAL_SHELL_MIN_BAR_PIXELS: usize = 64;
const REAL_SHELL_MIN_NON_BG_PIXELS: usize = 64;
const REAL_SHELL_MENU_MIN_EXTRA_PIXELS: usize = 1024;

static NEXT_QS_IPC: AtomicU64 = AtomicU64::new(1);

struct RealShellCtx {
    runtime: PathBuf,
    dir: PathBuf,
    home: PathBuf,
    config_home: PathBuf,
    cache_home: PathBuf,
    data_home: PathBuf,
    state_home: PathBuf,
    wayland_display: String,
}

impl RealShellCtx {
    fn new(sess: &SessionProc) -> Self {
        let runtime = sess.runtime_dir.clone();
        let dir = runtime.join("real-shell");
        let home = dir.join("home");
        let config_home = home.join(".config");
        let cache_home = home.join(".cache");
        let data_home = home.join(".local/share");
        let state_home = home.join(".local/state");
        for path in [
            &dir,
            &home,
            &config_home,
            &cache_home,
            &data_home,
            &state_home,
        ] {
            fs::create_dir_all(path).expect("create real shell isolated runtime directory");
        }
        let wayland_display = sess
            .socket_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("wayland-0")
            .to_string();
        Self {
            runtime,
            dir,
            home,
            config_home,
            cache_home,
            data_home,
            state_home,
            wayland_display,
        }
    }

    fn configure(&self, cmd: &mut Command) {
        cmd.env_clear()
            .env(
                "PATH",
                format!("{REAL_OMARCHY_PATH}/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"),
            )
            .env("HOME", &self.home)
            .env("XDG_RUNTIME_DIR", &self.runtime)
            .env("XDG_CONFIG_HOME", &self.config_home)
            .env("XDG_CACHE_HOME", &self.cache_home)
            .env("XDG_DATA_HOME", &self.data_home)
            .env("XDG_STATE_HOME", &self.state_home)
            .env("XDG_DATA_DIRS", "/usr/local/share:/usr/share")
            .env("WAYLAND_DISPLAY", &self.wayland_display)
            .env("OMARCHY_PATH", REAL_OMARCHY_PATH)
            .env("QT_QPA_PLATFORM", "wayland")
            .env("QT_QUICK_BACKEND", "software")
            .env("QT_LOGGING_RULES", "*.debug=false")
            .env("NO_AT_BRIDGE", "1")
            .env("LANG", "C.UTF-8")
            .env("LC_ALL", "C.UTF-8")
            .env("TMPDIR", "/tmp");
    }
}

struct QsReply {
    success: bool,
    stdout: String,
    stderr: String,
}

fn run_qs_ipc(ctx: &RealShellCtx, call_args: &[&str]) -> QsReply {
    let seq = NEXT_QS_IPC.fetch_add(1, Ordering::Relaxed);
    let out_path = ctx
        .dir
        .join(format!("ipc-{}-{seq}.out", std::process::id()));
    let err_path = ctx
        .dir
        .join(format!("ipc-{}-{seq}.err", std::process::id()));
    let out_file = File::create(&out_path).expect("create qs ipc stdout");
    let err_file = File::create(&err_path).expect("create qs ipc stderr");
    let mut cmd = Command::new("qs");
    cmd.arg("ipc")
        .arg("-n")
        .arg("-p")
        .arg(REAL_SHELL_PATH)
        .arg("call")
        .arg("--")
        .args(call_args);
    ctx.configure(&mut cmd);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::from(out_file))
        .stderr(Stdio::from(err_file));
    let mut child = cmd.spawn().expect("spawn qs ipc client");
    let deadline = Instant::now() + T;
    loop {
        match child.try_wait().expect("wait qs ipc client") {
            Some(_) => break,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                let stdout = fs::read_to_string(&out_path).unwrap_or_default();
                let stderr = fs::read_to_string(&err_path).unwrap_or_default();
                let _ = fs::remove_file(&out_path);
                let _ = fs::remove_file(&err_path);
                panic!(
                    "qs ipc {call_args:?} timed out after {T:?}; stdout={stdout:?} stderr={stderr:?}"
                );
            }
            None => thread::sleep(Duration::from_millis(5)),
        }
    }
    let status = child.wait().expect("reap qs ipc client");
    let stdout = fs::read_to_string(&out_path).unwrap_or_default();
    let stderr = fs::read_to_string(&err_path).unwrap_or_default();
    let _ = fs::remove_file(&out_path);
    let _ = fs::remove_file(&err_path);
    QsReply {
        success: status.success(),
        stdout,
        stderr,
    }
}

fn qs_ipc_ok(ctx: &RealShellCtx, call_args: &[&str], what: &str) -> QsReply {
    let reply = run_qs_ipc(ctx, call_args);
    assert!(
        reply.success,
        "qs ipc {call_args:?} ({what}) failed; stdout={:?} stderr={:?}",
        reply.stdout, reply.stderr
    );
    reply
}

fn spawn_real_omarchy_shell(sess: &SessionProc) -> (AppProc, RealShellCtx) {
    assert!(
        Path::new(REAL_SHELL_QML).exists(),
        "pinned unmodified Omarchy shell QML missing: {REAL_SHELL_QML}"
    );
    let ctx = RealShellCtx::new(sess);
    let out_path = ctx.dir.join("qs.out");
    let log_path = ctx.dir.join("qs.err");
    let out_file = File::create(&out_path).expect("create real shell stdout");
    let log_file = File::create(&log_path).expect("create real shell stderr");
    let mut cmd = Command::new("quickshell");
    cmd.arg("-n").arg("-p").arg(REAL_SHELL_PATH);
    ctx.configure(&mut cmd);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::from(out_file))
        .stderr(Stdio::from(log_file));
    let child = cmd.spawn().expect("spawn unmodified Omarchy shell");
    let pid = child.id();
    (
        AppProc {
            child,
            pid,
            log_path,
            out_path,
            reaped: false,
        },
        ctx,
    )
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

fn binary_in_path(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[derive(Clone, Debug)]
struct RealShellBaseInfo {
    bar: LayerLayoutEntry,
    bottom: LayerLayoutEntry,
    background: LayerLayoutEntry,
    panel: LayerLayoutEntry,
}

fn assert_base_layer_common(entry: &LayerLayoutEntry, what: &str) {
    assert_eq!(entry.connection, 1, "{what}: shell connection id");
    assert!(entry.mapped, "{what}: mapped");
    assert!(entry.initial_configured, "{what}: initial configure");
    assert!(entry.configured, "{what}: configured");
    assert_eq!(entry.acked_serial, Some(entry.serial), "{what}: ack serial");
}

fn find_unique_layer<'a>(
    layout: &'a [LayerLayoutEntry],
    layer: u32,
    namespace_len: usize,
    what: &str,
) -> &'a LayerLayoutEntry {
    let mut matches = layout
        .iter()
        .filter(|entry| entry.layer == layer && entry.namespace_len == namespace_len);
    let first = matches.next().unwrap_or_else(|| {
        panic!("{what}: missing layer={layer} namespace_len={namespace_len}; layout={layout:?}")
    });
    assert!(
        matches.next().is_none(),
        "{what}: duplicate layer={layer} namespace_len={namespace_len}; layout={layout:?}"
    );
    first
}

fn assert_base_layers(layout: &[LayerLayoutEntry], what: &str) -> RealShellBaseInfo {
    assert_eq!(
        layout.len(),
        4,
        "{what}: expected 4 base layers: {layout:?}"
    );
    for entry in layout {
        assert_base_layer_common(entry, what);
    }
    let bar = find_unique_layer(layout, 2, REAL_SHELL_BAR_NAME_LEN, what).clone();
    assert_eq!(bar.order, 0, "{what}: bar order");
    assert_eq!(bar.layer, 2, "{what}: bar layer");
    assert_eq!(
        bar.anchors, REAL_SHELL_ANCHOR_TOP_SIDES,
        "{what}: bar anchors"
    );
    assert_eq!(bar.req_w, 0, "{what}: bar req width");
    assert_eq!(bar.req_h, REAL_SHELL_BAR_HEIGHT, "{what}: bar req height");
    assert_eq!(
        bar.exclusive_zone, REAL_SHELL_BAR_ZONE,
        "{what}: bar exclusive zone"
    );
    assert_eq!(
        (
            bar.margin_top,
            bar.margin_right,
            bar.margin_bottom,
            bar.margin_left
        ),
        (0, 0, 0, 0),
        "{what}: bar margins"
    );
    assert_eq!(bar.keyboard, 0, "{what}: bar keyboard interactivity");
    assert_eq!((bar.x, bar.y), (0, 0), "{what}: bar position");
    assert_eq!(
        (bar.width, bar.height),
        (OUTPUT_WIDTH, REAL_SHELL_BAR_HEIGHT),
        "{what}: bar geometry"
    );

    let bottom = find_unique_layer(layout, 1, REAL_SHELL_BOTTOM_NAME_LEN, what).clone();
    assert_eq!(bottom.order, 1, "{what}: bottom order");
    assert_eq!(bottom.layer, 1, "{what}: bottom layer");
    assert_eq!(
        bottom.anchors, REAL_SHELL_ANCHOR_TOP_SIDES,
        "{what}: bottom anchors"
    );
    assert_eq!(bottom.req_w, 0, "{what}: bottom req width");
    assert_eq!(
        bottom.req_h, REAL_SHELL_BOTTOM_HEIGHT,
        "{what}: bottom req height"
    );
    assert_eq!(bottom.exclusive_zone, -1, "{what}: bottom exclusive zone");
    assert_eq!(
        (
            bottom.margin_top,
            bottom.margin_right,
            bottom.margin_bottom,
            bottom.margin_left
        ),
        (0, 0, 0, 0),
        "{what}: bottom margins"
    );
    assert_eq!(bottom.keyboard, 0, "{what}: bottom keyboard interactivity");
    assert_eq!((bottom.x, bottom.y), (0, 0), "{what}: bottom position");
    assert_eq!(
        (bottom.width, bottom.height),
        (OUTPUT_WIDTH, REAL_SHELL_BOTTOM_HEIGHT),
        "{what}: bottom geometry"
    );

    let background = find_unique_layer(layout, 0, REAL_SHELL_BACKGROUND_NAME_LEN, what).clone();
    assert_eq!(background.order, 2, "{what}: background order");
    assert_eq!(background.layer, 0, "{what}: background layer");
    assert_eq!(
        background.anchors, REAL_SHELL_ANCHOR_ALL,
        "{what}: background anchors"
    );
    assert_eq!(background.req_w, 0, "{what}: background req width");
    assert_eq!(background.req_h, 0, "{what}: background req height");
    assert_eq!(
        background.exclusive_zone, -1,
        "{what}: background exclusive zone"
    );
    assert_eq!(
        (
            background.margin_top,
            background.margin_right,
            background.margin_bottom,
            background.margin_left
        ),
        (0, 0, 0, 0),
        "{what}: background margins"
    );
    assert_eq!(
        background.keyboard, 0,
        "{what}: background keyboard interactivity"
    );
    assert_eq!(
        (background.x, background.y),
        (0, 0),
        "{what}: background position"
    );
    assert_eq!(
        (background.width, background.height),
        (OUTPUT_WIDTH, OUTPUT_HEIGHT),
        "{what}: background geometry"
    );

    let panel = find_unique_layer(layout, 2, REAL_SHELL_PANEL_NAME_LEN, what).clone();
    assert_eq!(panel.order, 3, "{what}: panel order");
    assert_eq!(panel.layer, 2, "{what}: panel layer");
    assert_eq!(
        panel.anchors, REAL_SHELL_ANCHOR_PANEL,
        "{what}: panel anchors"
    );
    assert_eq!(
        panel.req_w, REAL_SHELL_PANEL_REQ_W,
        "{what}: panel req width"
    );
    assert_eq!(panel.req_h, 0, "{what}: panel req height");
    assert_eq!(panel.exclusive_zone, -1, "{what}: panel exclusive zone");
    assert_eq!(
        (
            panel.margin_top,
            panel.margin_right,
            panel.margin_bottom,
            panel.margin_left
        ),
        (0, 0, 0, 0),
        "{what}: panel margins"
    );
    assert_eq!(panel.keyboard, 0, "{what}: panel keyboard interactivity");
    assert_eq!(
        (panel.x, panel.y),
        (REAL_SHELL_PANEL_X, 0),
        "{what}: panel position"
    );
    assert_eq!(
        (panel.width, panel.height),
        (REAL_SHELL_PANEL_REQ_W, OUTPUT_HEIGHT),
        "{what}: panel geometry"
    );

    RealShellBaseInfo {
        bar,
        bottom,
        background,
        panel,
    }
}

fn menu_overlay_fields_ok(entry: &LayerLayoutEntry) -> bool {
    entry.connection == 1
        && entry.layer == 3
        && entry.anchors == REAL_SHELL_ANCHOR_ALL
        && entry.req_w == 0
        && entry.req_h == 0
        && entry.exclusive_zone == -1
        && entry.margin_top == 0
        && entry.margin_right == 0
        && entry.margin_bottom == 0
        && entry.margin_left == 0
        && entry.keyboard == 1
        && entry.x == 0
        && entry.y == 0
        && entry.width == OUTPUT_WIDTH
        && entry.height == OUTPUT_HEIGHT
        && entry.mapped
        && entry.initial_configured
        && entry.configured
        && entry.acked_serial == Some(entry.serial)
        && entry.namespace_len == REAL_SHELL_MENU_NAME_LEN
}

fn assert_menu_overlay_entry(entry: &LayerLayoutEntry, what: &str) {
    assert_eq!(entry.connection, 1, "{what}: overlay connection id");
    assert_eq!(entry.layer, 3, "{what}: overlay layer");
    assert_eq!(
        entry.anchors, REAL_SHELL_ANCHOR_ALL,
        "{what}: overlay anchors"
    );
    assert_eq!(entry.req_w, 0, "{what}: overlay req width");
    assert_eq!(entry.req_h, 0, "{what}: overlay req height");
    assert_eq!(entry.exclusive_zone, -1, "{what}: overlay exclusive zone");
    assert_eq!(
        (
            entry.margin_top,
            entry.margin_right,
            entry.margin_bottom,
            entry.margin_left
        ),
        (0, 0, 0, 0),
        "{what}: overlay margins"
    );
    assert_eq!(entry.keyboard, 1, "{what}: overlay keyboard interactivity");
    assert_eq!((entry.x, entry.y), (0, 0), "{what}: overlay position");
    assert_eq!(
        (entry.width, entry.height),
        (OUTPUT_WIDTH, OUTPUT_HEIGHT),
        "{what}: overlay geometry"
    );
    assert!(entry.mapped, "{what}: overlay mapped");
    assert!(
        entry.initial_configured,
        "{what}: overlay initial configure"
    );
    assert!(entry.configured, "{what}: overlay configured");
    assert_eq!(
        entry.acked_serial,
        Some(entry.serial),
        "{what}: overlay ack serial"
    );
    assert_eq!(
        entry.namespace_len, REAL_SHELL_MENU_NAME_LEN,
        "{what}: overlay namespace length"
    );
}

fn assert_menu_open_layout(
    layout: &[LayerLayoutEntry],
    base_layout: &[LayerLayoutEntry],
    what: &str,
) -> LayerLayoutEntry {
    assert_eq!(layout.len(), 5, "{what}: expected 5 layers: {layout:?}");
    let non_overlay: Vec<&LayerLayoutEntry> =
        layout.iter().filter(|entry| entry.layer != 3).collect();
    assert_eq!(
        non_overlay.len(),
        base_layout.len(),
        "{what}: base layer count"
    );
    for (entry, base_entry) in non_overlay.iter().zip(base_layout.iter()) {
        assert_eq!(*entry, base_entry, "{what}: base layer must be unchanged");
    }
    let mut overlays = layout.iter().filter(|entry| entry.layer == 3);
    let overlay = overlays
        .next()
        .unwrap_or_else(|| panic!("{what}: missing overlay layer: {layout:?}"))
        .clone();
    assert!(
        overlays.next().is_none(),
        "{what}: duplicate overlay layer: {layout:?}"
    );
    assert_menu_overlay_entry(&overlay, what);
    let max_base_order = base_layout
        .iter()
        .map(|entry| entry.order)
        .max()
        .unwrap_or(0);
    assert!(
        overlay.order > max_base_order,
        "{what}: overlay order {} must exceed base max order {max_base_order}",
        overlay.order
    );
    overlay
}

fn wait_real_shell_base(
    sess: &SessionProc,
    shell: &mut AppProc,
    timeout: Duration,
) -> (BTreeMap<String, String>, Vec<LayerLayoutEntry>) {
    let deadline = Instant::now() + timeout;
    loop {
        shell.assert_alive("unmodified Omarchy shell startup");
        let status = sess.status();
        let quiet = status.get("phase").is_some_and(|v| v == "running")
            && status.get("restoring").is_some_and(|v| v == "0")
            && status.get("in_flight").is_some_and(|v| v == "0")
            && status.get("pending_callbacks").is_some_and(|v| v == "0");
        let connections_ok = status.get("active_connections") == Some(&"1".to_string())
            && status.get("active_connection_ids") == Some(&"1".to_string())
            && status
                .get("accepted_connections")
                .is_some_and(|value| value.parse::<u64>().is_ok_and(|count| count >= 1));
        let layers_ok = status.get("layer_count") == Some(&"4".to_string())
            && status.get("layer_mapped") == Some(&"4".to_string())
            && status.get("layer_configured") == Some(&"4".to_string());
        if quiet
            && connections_ok
            && layers_ok
            && parse_usable_area(&status).ok() == Some(REAL_SHELL_USABLE_AREA)
        {
            if let Ok(layout) = parse_layer_layout(&status) {
                if layout.len() == 4
                    && layout.iter().all(|entry| {
                        entry.connection == 1
                            && entry.mapped
                            && entry.initial_configured
                            && entry.configured
                            && entry.acked_serial == Some(entry.serial)
                    })
                {
                    return (status, layout);
                }
            }
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for unmodified Omarchy shell base layers; status={status:?}; log={:?}",
                shell.log_text()
            );
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn wait_menu_open(
    sess: &SessionProc,
    shell: &mut AppProc,
    base_layout: &[LayerLayoutEntry],
    timeout: Duration,
) -> (
    BTreeMap<String, String>,
    Vec<LayerLayoutEntry>,
    LayerLayoutEntry,
) {
    let deadline = Instant::now() + timeout;
    let max_base_order = base_layout
        .iter()
        .map(|entry| entry.order)
        .max()
        .unwrap_or(0);
    loop {
        shell.assert_alive("unmodified Omarchy menu open");
        let status = sess.status();
        let quiet = status.get("phase").is_some_and(|v| v == "running")
            && status.get("restoring").is_some_and(|v| v == "0")
            && status.get("in_flight").is_some_and(|v| v == "0")
            && status.get("pending_callbacks").is_some_and(|v| v == "0");
        let connections_ok = status.get("active_connections") == Some(&"1".to_string())
            && status.get("active_connection_ids") == Some(&"1".to_string());
        let layers_ok = status.get("layer_count") == Some(&"5".to_string())
            && status.get("layer_mapped") == Some(&"5".to_string())
            && status.get("layer_configured") == Some(&"5".to_string());
        if quiet
            && connections_ok
            && layers_ok
            && parse_usable_area(&status).ok() == Some(REAL_SHELL_USABLE_AREA)
        {
            if let Ok(layout) = parse_layer_layout(&status) {
                if layout.len() == 5 {
                    let non_overlay: Vec<&LayerLayoutEntry> =
                        layout.iter().filter(|entry| entry.layer != 3).collect();
                    if non_overlay.len() == base_layout.len()
                        && non_overlay
                            .iter()
                            .zip(base_layout.iter())
                            .all(|(entry, base_entry)| *entry == base_entry)
                    {
                        if let Some(overlay) = layout.iter().find(|entry| entry.layer == 3).cloned()
                        {
                            if menu_overlay_fields_ok(&overlay) && overlay.order > max_base_order {
                                return (status, layout.clone(), overlay);
                            }
                        }
                    }
                }
            }
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for unmodified Omarchy menu overlay; status={status:?}; log={:?}",
                shell.log_text()
            );
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn wait_menu_hidden(
    sess: &SessionProc,
    shell: &mut AppProc,
    base_layout: &[LayerLayoutEntry],
    timeout: Duration,
) -> BTreeMap<String, String> {
    let deadline = Instant::now() + timeout;
    loop {
        shell.assert_alive("unmodified Omarchy menu hide");
        let status = sess.status();
        let quiet = status.get("phase").is_some_and(|v| v == "running")
            && status.get("restoring").is_some_and(|v| v == "0")
            && status.get("in_flight").is_some_and(|v| v == "0")
            && status.get("pending_callbacks").is_some_and(|v| v == "0");
        let connections_ok = status.get("active_connections") == Some(&"1".to_string())
            && status.get("active_connection_ids") == Some(&"1".to_string());
        let layers_ok = status.get("layer_count") == Some(&"4".to_string())
            && status.get("layer_mapped") == Some(&"4".to_string())
            && status.get("layer_configured") == Some(&"4".to_string());
        if quiet
            && connections_ok
            && layers_ok
            && parse_usable_area(&status).ok() == Some(REAL_SHELL_USABLE_AREA)
        {
            if let Ok(layout) = parse_layer_layout(&status) {
                if layout.as_slice() == base_layout {
                    return status;
                }
            }
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for unmodified Omarchy menu to hide; status={status:?}; log={:?}",
                shell.log_text()
            );
        }
        thread::sleep(Duration::from_millis(20));
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RealSceneLayer {
    stack_index: u64,
    surface: String,
    kind: String,
    x: i64,
    y: i64,
    tile_w: u64,
    tile_h: u64,
    src_w: u64,
    src_h: u64,
}

fn real_scene_layers(sess: &SessionProc) -> Vec<RealSceneLayer> {
    let scene = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Scene,
    });
    array_field(&scene, "layers")
        .iter()
        .map(|layer| RealSceneLayer {
            stack_index: layer
                .field("stack_index")
                .and_then(JsonValue::as_u64)
                .expect("scene stack_index"),
            surface: layer
                .field("surface")
                .and_then(JsonValue::as_str)
                .expect("scene surface")
                .to_string(),
            kind: layer
                .field("kind")
                .and_then(JsonValue::as_str)
                .expect("scene kind")
                .to_string(),
            x: layer
                .field("x")
                .and_then(JsonValue::as_i64)
                .expect("scene x"),
            y: layer
                .field("y")
                .and_then(JsonValue::as_i64)
                .expect("scene y"),
            tile_w: layer
                .field("tile_width")
                .and_then(JsonValue::as_u64)
                .expect("scene tile_width"),
            tile_h: layer
                .field("tile_height")
                .and_then(JsonValue::as_u64)
                .expect("scene tile_height"),
            src_w: layer
                .field("src_width")
                .and_then(JsonValue::as_u64)
                .expect("scene src_width"),
            src_h: layer
                .field("src_height")
                .and_then(JsonValue::as_u64)
                .expect("scene src_height"),
        })
        .collect()
}

fn scene_summary(layers: &[RealSceneLayer]) -> String {
    layers
        .iter()
        .map(|layer| {
            format!(
                "stack={}:surface={}:kind={}:rect={},{}:{}x{}:src={}x{}",
                layer.stack_index,
                layer.surface,
                layer.kind,
                layer.x,
                layer.y,
                layer.tile_w,
                layer.tile_h,
                layer.src_w,
                layer.src_h
            )
        })
        .collect::<Vec<_>>()
        .join("|")
}

fn wait_real_scene_layers<F: FnMut(&[RealSceneLayer]) -> bool>(
    sess: &SessionProc,
    mut pred: F,
    timeout: Duration,
    what: &str,
) -> Vec<RealSceneLayer> {
    let deadline = Instant::now() + timeout;
    loop {
        let layers = real_scene_layers(sess);
        if pred(&layers) {
            return layers;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for real-shell scene {what}; scene={}",
                scene_summary(&layers)
            );
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn expected_base_scene(base: &RealShellBaseInfo) -> Vec<RealSceneLayer> {
    vec![
        RealSceneLayer {
            stack_index: 0,
            surface: base.background.key(),
            kind: "background".to_string(),
            x: 0,
            y: 0,
            tile_w: u64::from(OUTPUT_WIDTH),
            tile_h: u64::from(OUTPUT_HEIGHT),
            src_w: u64::from(OUTPUT_WIDTH),
            src_h: u64::from(OUTPUT_HEIGHT),
        },
        RealSceneLayer {
            stack_index: 1,
            surface: base.bottom.key(),
            kind: "bottom".to_string(),
            x: 0,
            y: 0,
            tile_w: u64::from(OUTPUT_WIDTH),
            tile_h: u64::from(REAL_SHELL_BOTTOM_HEIGHT),
            src_w: u64::from(OUTPUT_WIDTH),
            src_h: u64::from(REAL_SHELL_BOTTOM_HEIGHT),
        },
        RealSceneLayer {
            stack_index: 2,
            surface: base.bar.key(),
            kind: "top".to_string(),
            x: 0,
            y: 0,
            tile_w: u64::from(OUTPUT_WIDTH),
            tile_h: u64::from(REAL_SHELL_BAR_HEIGHT),
            src_w: u64::from(OUTPUT_WIDTH),
            src_h: u64::from(REAL_SHELL_BAR_HEIGHT),
        },
        RealSceneLayer {
            stack_index: 3,
            surface: base.panel.key(),
            kind: "top".to_string(),
            x: i64::from(REAL_SHELL_PANEL_X),
            y: 0,
            tile_w: u64::from(REAL_SHELL_PANEL_REQ_W),
            tile_h: u64::from(OUTPUT_HEIGHT),
            src_w: u64::from(REAL_SHELL_PANEL_REQ_W),
            src_h: u64::from(OUTPUT_HEIGHT),
        },
    ]
}

fn expected_menu_scene(
    base: &RealShellBaseInfo,
    overlay: &LayerLayoutEntry,
) -> Vec<RealSceneLayer> {
    let mut layers = expected_base_scene(base);
    layers.push(RealSceneLayer {
        stack_index: 4,
        surface: overlay.key(),
        kind: "overlay".to_string(),
        x: 0,
        y: 0,
        tile_w: u64::from(OUTPUT_WIDTH),
        tile_h: u64::from(OUTPUT_HEIGHT),
        src_w: u64::from(OUTPUT_WIDTH),
        src_h: u64::from(OUTPUT_HEIGHT),
    });
    layers
}

fn wait_real_shell_recovered(
    sess: &SessionProc,
    shell: &mut AppProc,
    pre_layout: &[LayerLayoutEntry],
    pre_scene: &[RealSceneLayer],
    expected_epoch: u64,
    old_worker: u32,
    timeout: Duration,
) -> BTreeMap<String, String> {
    let deadline = Instant::now() + timeout;
    loop {
        shell.assert_alive("unmodified Omarchy shell during worker recovery");
        let status = sess.status();
        let epoch_ok = status
            .get("epoch")
            .and_then(|value| value.parse::<u64>().ok())
            .is_some_and(|epoch| epoch >= expected_epoch);
        let worker_ok = status
            .get("worker_pid")
            .and_then(|value| value.parse::<u32>().ok())
            .is_some_and(|pid| pid != old_worker);
        let quiet = status.get("phase").is_some_and(|v| v == "running")
            && status.get("restoring").is_some_and(|v| v == "0")
            && status.get("in_flight").is_some_and(|v| v == "0")
            && status.get("pending_callbacks").is_some_and(|v| v == "0")
            && status.get("scene_pending").is_some_and(|v| v == "0");
        if epoch_ok && worker_ok && quiet {
            if let Ok(layout) = parse_layer_layout(&status) {
                if layout.as_slice() == pre_layout {
                    let scene = real_scene_layers(sess);
                    if scene.as_slice() == pre_scene {
                        return status;
                    }
                }
            }
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for real-shell worker recovery; status={status:?}; log={:?}",
                shell.log_text()
            );
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[derive(Clone, Debug)]
struct PixelStats {
    hash: u64,
    bar_band_hash: u64,
    dominant: [u8; 4],
    non_bg_total: usize,
    bar_non_bg: usize,
    distinct: usize,
}

fn pixel_hex(color: [u8; 4]) -> String {
    format!(
        "#{:02x}{:02x}{:02x}{:02x}",
        color[0], color[1], color[2], color[3]
    )
}

fn real_shell_pixel_stats(pixels: &[u8]) -> PixelStats {
    let expected_len = OUTPUT_WIDTH as usize * OUTPUT_HEIGHT as usize * 4;
    assert_eq!(pixels.len(), expected_len, "real-shell output frame length");
    let mut counts: BTreeMap<[u8; 4], usize> = BTreeMap::new();
    let chunks = pixels.as_chunks::<4>().0;
    for color in chunks {
        *counts.entry(*color).or_insert(0) += 1;
    }
    let dominant = counts
        .iter()
        .max_by_key(|(_, count)| **count)
        .map(|(color, _)| *color)
        .expect("non-empty output framebuffer");
    let non_bg_total = chunks.iter().filter(|color| **color != dominant).count();
    let bar_len = OUTPUT_WIDTH as usize * REAL_SHELL_BAR_ROWS * 4;
    let bar_pixels = &pixels[..bar_len];
    let bar = bar_pixels.as_chunks::<4>().0;
    let bar_non_bg = bar.iter().filter(|color| **color != dominant).count();
    PixelStats {
        hash: fnv1a64(pixels),
        bar_band_hash: fnv1a64(bar_pixels),
        dominant,
        non_bg_total,
        bar_non_bg,
        distinct: counts.len(),
    }
}

fn render_nontrivial_ok(pixels: &[u8], empty: &[u8]) -> bool {
    let expected_len = OUTPUT_WIDTH as usize * OUTPUT_HEIGHT as usize * 4;
    if pixels.len() != expected_len || pixels == empty {
        return false;
    }
    let stats = real_shell_pixel_stats(pixels);
    stats.non_bg_total >= REAL_SHELL_MIN_NON_BG_PIXELS && stats.distinct >= 2
}

fn render_with_bar_ok(pixels: &[u8], empty: &[u8]) -> bool {
    if !render_nontrivial_ok(pixels, empty) {
        return false;
    }
    real_shell_pixel_stats(pixels).bar_non_bg >= REAL_SHELL_MIN_BAR_PIXELS
}

fn menu_overlay_render_ok(pixels: &[u8], empty: &[u8], base_non_bg: usize) -> bool {
    if !render_nontrivial_ok(pixels, empty) {
        return false;
    }
    let stats = real_shell_pixel_stats(pixels);
    stats.non_bg_total >= base_non_bg.saturating_add(REAL_SHELL_MENU_MIN_EXTRA_PIXELS)
}

fn assert_menu_overlay_render(stats: &PixelStats, base_non_bg: usize, what: &str) {
    assert!(
        stats.non_bg_total >= base_non_bg.saturating_add(REAL_SHELL_MENU_MIN_EXTRA_PIXELS),
        "{what}: menu overlay presented non-background pixels={} (base shell={base_non_bg}), expected at least {} extra overlay pixels",
        stats.non_bg_total,
        REAL_SHELL_MENU_MIN_EXTRA_PIXELS
    );
}

fn assert_real_shell_render(
    pixels: &[u8],
    empty: &[u8],
    stats: &PixelStats,
    require_bar: bool,
    what: &str,
) {
    let expected_len = OUTPUT_WIDTH as usize * OUTPUT_HEIGHT as usize * 4;
    assert_eq!(pixels.len(), expected_len, "{what}: full output frame size");
    assert_ne!(
        pixels, empty,
        "{what}: unmodified shell output must differ from empty software output"
    );
    assert!(
        stats.non_bg_total >= REAL_SHELL_MIN_NON_BG_PIXELS,
        "{what}: non-background pixels={} (expected bounded non-trivial shell content)",
        stats.non_bg_total
    );
    assert!(
        stats.distinct >= 2,
        "{what}: distinct colors={} (expected non-trivial content)",
        stats.distinct
    );
    if require_bar {
        assert!(
            stats.bar_non_bg >= REAL_SHELL_MIN_BAR_PIXELS,
            "{what}: bar band non-background pixels={} (expected non-trivial shell bar content)",
            stats.bar_non_bg
        );
    }
}

fn wait_stable_output_with_header<F: FnMut(&[u8]) -> bool>(
    sess: &SessionProc,
    min_epoch: u64,
    timeout: Duration,
    mut accept: F,
    what: &str,
) -> (OutputHeader, Vec<u8>) {
    let deadline = Instant::now() + timeout;
    let mut last: Option<(OutputHeader, Vec<u8>)> = None;
    loop {
        let status = sess.status();
        let quiet = status.get("phase").is_some_and(|v| v == "running")
            && status.get("restoring").is_some_and(|v| v == "0")
            && status.get("in_flight").is_some_and(|v| v == "0")
            && status.get("pending_callbacks").is_some_and(|v| v == "0");
        if quiet {
            if let Some((hdr, pixels)) = sess.read_output() {
                if hdr.epoch >= min_epoch && hdr.seq > 0 && accept(&pixels) {
                    if let Some((last_hdr, last_pixels)) = last.as_ref() {
                        if last_pixels == &pixels
                            && last_hdr.pid == hdr.pid
                            && last_hdr.epoch == hdr.epoch
                        {
                            return (*last_hdr, last_pixels.clone());
                        }
                    }
                    last = Some((hdr, pixels));
                } else {
                    last = None;
                }
            }
        } else {
            last = None;
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for stable real-shell output {what}; status={status:?}");
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn log_line_count(log: &str, needles: &[&str]) -> usize {
    log.lines()
        .filter(|line| {
            let lower = line.to_ascii_lowercase();
            needles.iter().any(|needle| lower.contains(needle))
        })
        .count()
}

struct ShellLogSummary {
    hyprland_unset: usize,
    hyprland_ipc_errors: usize,
    hyprctl: usize,
    dbus: usize,
    pipewire: usize,
    network: usize,
    python3: usize,
    inotifywait: usize,
    theme_state: usize,
    qt_abi: usize,
}

impl ShellLogSummary {
    fn hyprland_missing(&self) -> usize {
        self.hyprland_unset + self.hyprland_ipc_errors
    }
}

fn real_shell_log_summary(shell: &AppProc, what: &str) -> ShellLogSummary {
    let mut log = fs::read_to_string(&shell.log_path).unwrap_or_default();
    if !log.ends_with('\n') {
        log.push('\n');
    }
    log.push_str(&fs::read_to_string(&shell.out_path).unwrap_or_default());
    let lower = log.to_ascii_lowercase();
    for fatal in [
        "protocol error",
        "lost connection",
        "fatal",
        "segfault",
        "segmentation fault",
        "core dumped",
        "aborted",
    ] {
        assert!(
            !lower.contains(fatal),
            "real shell log contains fatal message {fatal:?} during {what}: {log}"
        );
    }
    ShellLogSummary {
        hyprland_unset: log_line_count(&log, &["hyprland_instance_signature is unset"]),
        hyprland_ipc_errors: log_line_count(&log, &["quickshell.hyprland.ipc"]),
        hyprctl: log_line_count(&log, &["hyprctl"]),
        dbus: log_line_count(&log, &["dbus"]),
        pipewire: log_line_count(&log, &["pipewire"]),
        network: log_line_count(
            &log,
            &[
                "network will not work",
                "could not find an available backend",
            ],
        ),
        python3: log_line_count(&log, &["python3"]),
        inotifywait: log_line_count(&log, &["inotifywait"]),
        theme_state: log_line_count(&log, &["theme.name failed"]),
        qt_abi: log_line_count(&log, &["built against qt"]),
    }
}

#[ignore = "run via ./lab/run omarchy-court (requires quickshell 0.3.2 and the pinned unmodified Omarchy shell tree in the lab image)"]
#[test]
fn unmodified_omarchy_shell_layer_ipc_menu_worker_recovery() {
    let started = Instant::now();
    let quickshell_version = quickshell_version_string();
    assert!(
        Path::new(REAL_SHELL_QML).exists(),
        "pinned unmodified Omarchy shell QML missing: {REAL_SHELL_QML}"
    );
    let theme_path = Path::new(THEME_PATH);
    assert!(
        theme_path.exists(),
        "pinned Omarchy theme file missing: {THEME_PATH}"
    );
    let empty = expected_empty_output();

    let mut sess = SessionProc::launch_wm_with_theme(theme_path);
    sess.wait_epoch_running(1, T);

    let (mut shell, ctx) = spawn_real_omarchy_shell(&sess);
    let (initial_status, initial_layout) = wait_real_shell_base(&sess, &mut shell, STEP_BOUND);
    let base = assert_base_layers(&initial_layout, "initial unmodified Omarchy shell");
    shell.assert_alive("initial unmodified Omarchy shell layers");
    let shell_pid = shell.pid;
    let initial_accepted = initial_status["accepted_connections"].clone();
    let initial_active = initial_status["active_connections"].clone();
    let initial_ids = initial_status["active_connection_ids"].clone();
    assert_eq!(initial_active, "1");
    assert_eq!(initial_ids, "1");
    assert!(
        initial_accepted
            .parse::<u64>()
            .is_ok_and(|count| count >= 1),
        "accepted_connections must include the shell connection: {initial_accepted}"
    );
    assert_eq!(
        parse_usable_area(&initial_status).unwrap(),
        REAL_SHELL_USABLE_AREA
    );
    assert_eq!(initial_status["layer_count"], "4");
    assert_eq!(initial_status["layer_mapped"], "4");
    assert_eq!(initial_status["layer_configured"], "4");

    let expected_scene = expected_base_scene(&base);
    let initial_scene = wait_real_scene_layers(
        &sess,
        |layers| layers == expected_scene.as_slice(),
        STEP_BOUND,
        "initial layer stack",
    );
    assert_eq!(initial_scene, expected_scene);

    let (_, initial_pixels) = wait_stable_output_with_header(
        &sess,
        1,
        STEP_BOUND,
        |pixels| render_with_bar_ok(pixels, &empty),
        "initial real-shell render",
    );
    let initial_stats = real_shell_pixel_stats(&initial_pixels);
    assert_real_shell_render(
        &initial_pixels,
        &empty,
        &initial_stats,
        true,
        "initial unmodified Omarchy shell",
    );
    shell.assert_alive("initial unmodified Omarchy shell render");

    // Real Quickshell IPC through the direct qs client (omarchy-shell CLI is
    // deliberately not used: the pinned primary image lacks socat).
    let ping_reply = qs_ipc_ok(&ctx, &["shell", "ping"], "shell ping");
    assert_eq!(ping_reply.stdout.trim(), "ok", "shell ping output");
    let plugins_reply = qs_ipc_ok(&ctx, &["shell", "listPlugins"], "shell listPlugins");
    let plugins_value = pikes::core::control::parse_json(&plugins_reply.stdout, 64 * 1024)
        .expect("parse real shell listPlugins JSON");
    let plugin_entries = plugins_value
        .as_array()
        .expect("real shell listPlugins JSON array");
    let plugin_count = plugin_entries.len();
    assert!(
        plugin_count > 20,
        "expected more than 20 Omarchy plugins, got {plugin_count}"
    );
    let bar_plugin = plugin_entries
        .iter()
        .find(|plugin| plugin.field("id").and_then(JsonValue::as_str) == Some("omarchy.bar"))
        .expect("omarchy.bar plugin present");
    assert_eq!(
        bar_plugin.field("enabled").and_then(JsonValue::as_bool),
        Some(true),
        "omarchy.bar enabled"
    );
    assert_eq!(
        bar_plugin.field("active").and_then(JsonValue::as_bool),
        Some(true),
        "omarchy.bar active"
    );
    let menu_plugin = plugin_entries
        .iter()
        .find(|plugin| plugin.field("id").and_then(JsonValue::as_str) == Some("omarchy.menu"))
        .expect("omarchy.menu plugin present");
    assert_eq!(
        menu_plugin.field("enabled").and_then(JsonValue::as_bool),
        Some(true),
        "omarchy.menu enabled"
    );
    let menu_kinds = menu_plugin
        .field("kinds")
        .and_then(JsonValue::as_array)
        .expect("omarchy.menu kinds array");
    assert!(
        menu_kinds.iter().any(|kind| kind.as_str() == Some("menu")),
        "omarchy.menu kinds must include menu: {menu_kinds:?}"
    );
    let menu_plugin_active = menu_plugin
        .field("active")
        .and_then(JsonValue::as_bool)
        .unwrap_or(false);

    // Real Omarchy menu overlay open.
    let pre_menu_pixels = initial_pixels.clone();
    let pre_menu_hash = initial_stats.hash;
    let _open_reply = qs_ipc_ok(
        &ctx,
        &["shell", "toggle", "omarchy.menu", "{\"menu\":\"root\"}"],
        "open omarchy.menu",
    );
    let (open_status, _open_layout, open_overlay) =
        wait_menu_open(&sess, &mut shell, &initial_layout, STEP_BOUND);
    assert_menu_overlay_entry(&open_overlay, "first menu overlay");
    let open_expected_scene = expected_menu_scene(&base, &open_overlay);
    let open_scene = wait_real_scene_layers(
        &sess,
        |layers| layers == open_expected_scene.as_slice(),
        STEP_BOUND,
        "menu open layer stack above base layers",
    );
    assert_eq!(open_scene, open_expected_scene);
    assert_eq!(open_scene.last().expect("overlay layer").kind, "overlay");
    assert_eq!(
        open_scene.last().expect("overlay layer").stack_index,
        4,
        "menu overlay must be the highest scene stack layer"
    );
    let (_, open_pixels) = wait_stable_output_with_header(
        &sess,
        1,
        STEP_BOUND,
        |pixels| {
            pixels != pre_menu_pixels.as_slice()
                && menu_overlay_render_ok(pixels, &empty, initial_stats.non_bg_total)
        },
        "menu open output change",
    );
    let open_stats = real_shell_pixel_stats(&open_pixels);
    assert_real_shell_render(
        &open_pixels,
        &empty,
        &open_stats,
        false,
        "menu open unmodified Omarchy shell",
    );
    assert_ne!(
        open_stats.hash, pre_menu_hash,
        "menu overlay must change the output frame"
    );
    assert_menu_overlay_render(&open_stats, initial_stats.non_bg_total, "first menu open");
    shell.assert_alive("menu open");

    // Hide menu via real Quickshell IPC.
    let _hide_reply = qs_ipc_ok(
        &ctx,
        &["shell", "hide", "omarchy.menu"],
        "hide omarchy.menu",
    );
    let hide_status = wait_menu_hidden(&sess, &mut shell, &initial_layout, STEP_BOUND);
    assert_eq!(
        parse_layer_layout(&hide_status).unwrap().as_slice(),
        initial_layout.as_slice()
    );
    let hide_scene = wait_real_scene_layers(
        &sess,
        |layers| layers == expected_scene.as_slice(),
        STEP_BOUND,
        "menu hidden base layer stack",
    );
    assert_eq!(hide_scene, expected_scene);
    let (_, hide_pixels) = wait_stable_output_with_header(
        &sess,
        1,
        STEP_BOUND,
        |pixels| pixels != open_pixels.as_slice() && render_with_bar_ok(pixels, &empty),
        "menu hidden output",
    );
    let hide_stats = real_shell_pixel_stats(&hide_pixels);
    assert_real_shell_render(
        &hide_pixels,
        &empty,
        &hide_stats,
        true,
        "menu hidden unmodified Omarchy shell",
    );
    shell.assert_alive("menu hidden");

    // Reopen once to prove repeatability and leave the menu open for the
    // presentation-worker SIGKILL recovery.
    let _reopen_reply = qs_ipc_ok(
        &ctx,
        &["shell", "toggle", "omarchy.menu", "{\"menu\":\"root\"}"],
        "reopen omarchy.menu",
    );
    let (open2_status, _open2_layout, open2_overlay) =
        wait_menu_open(&sess, &mut shell, &initial_layout, STEP_BOUND);
    assert_menu_overlay_entry(&open2_overlay, "reopened menu overlay");
    let open2_expected_scene = expected_menu_scene(&base, &open2_overlay);
    let open2_scene = wait_real_scene_layers(
        &sess,
        |layers| layers == open2_expected_scene.as_slice(),
        STEP_BOUND,
        "reopened menu layer stack",
    );
    assert_eq!(open2_scene, open2_expected_scene);
    assert_eq!(open2_status["layer_count"], "5");
    let (_, reopen_pixels) = wait_stable_output_with_header(
        &sess,
        1,
        STEP_BOUND,
        |pixels| {
            pixels != hide_pixels.as_slice()
                && menu_overlay_render_ok(pixels, &empty, initial_stats.non_bg_total)
        },
        "reopened menu output",
    );
    let reopen_stats = real_shell_pixel_stats(&reopen_pixels);
    assert_real_shell_render(
        &reopen_pixels,
        &empty,
        &reopen_stats,
        false,
        "reopened menu unmodified Omarchy shell",
    );
    assert_menu_overlay_render(&reopen_stats, initial_stats.non_bg_total, "reopened menu");
    shell.assert_alive("menu reopened");

    // Capture pre-kill status/output with the real shell and menu overlay open.
    let pre_status = wait_quiet(&sess, "pre real-shell worker kill quiet");
    let pre_epoch: u64 = pre_status["epoch"].parse().expect("pre-kill epoch");
    let pre_worker: u32 = pre_status["worker_pid"]
        .parse()
        .expect("pre-kill worker pid");
    let pre_accepted = pre_status["accepted_connections"].clone();
    let pre_active = pre_status["active_connections"].clone();
    let pre_ids = pre_status["active_connection_ids"].clone();
    assert_eq!(pre_active, "1");
    assert_eq!(pre_ids, "1");
    let pre_commits = pre_status["commits"].clone();
    let pre_scene_gen = pre_status["scene_generation"].clone();
    assert_eq!(
        parse_usable_area(&pre_status).unwrap(),
        REAL_SHELL_USABLE_AREA
    );
    let pre_layout = parse_layer_layout(&pre_status).expect("pre-kill layer_layout");
    let pre_overlay =
        assert_menu_open_layout(&pre_layout, &initial_layout, "pre-kill menu overlay");
    let pre_scene = real_scene_layers(&sess);
    assert_eq!(pre_scene, expected_menu_scene(&base, &pre_overlay));
    let (pre_hdr, pre_pixels) = wait_stable_output_with_header(
        &sess,
        pre_epoch,
        STEP_BOUND,
        |pixels| menu_overlay_render_ok(pixels, &empty, initial_stats.non_bg_total),
        "pre-kill real-shell output",
    );
    assert_eq!(pre_hdr.epoch, pre_epoch);
    let pre_stats = real_shell_pixel_stats(&pre_pixels);
    assert_real_shell_render(
        &pre_pixels,
        &empty,
        &pre_stats,
        false,
        "pre-kill menu open unmodified Omarchy shell",
    );
    assert_menu_overlay_render(&pre_stats, initial_stats.non_bg_total, "pre-kill menu");

    // Presentation worker SIGKILL with the real shell + real menu overlay open.
    sess.kill_worker(Signal::KILL);
    let epoch1 = pre_epoch + 1;
    let recovered_status = wait_real_shell_recovered(
        &sess,
        &mut shell,
        &pre_layout,
        &pre_scene,
        epoch1,
        pre_worker,
        STEP_BOUND,
    );
    assert_eq!(recovered_status["epoch"], epoch1.to_string());
    let recovered_worker: u32 = recovered_status["worker_pid"]
        .parse()
        .expect("recovered worker pid");
    assert_ne!(recovered_worker, pre_worker);
    assert_eq!(
        recovered_status["accepted_connections"], pre_accepted,
        "accepted_connections must not change across worker recovery"
    );
    assert_eq!(recovered_status["active_connections"], pre_active);
    assert_eq!(recovered_status["active_connection_ids"], pre_ids);
    assert_eq!(
        parse_usable_area(&recovered_status).unwrap(),
        REAL_SHELL_USABLE_AREA
    );
    assert_eq!(shell.pid, shell_pid);
    shell.assert_alive("post worker recovery");
    assert!(
        proc_alive(shell_pid),
        "real shell process must remain alive"
    );

    let (rec_hdr, rec_pixels) = wait_stable_output_with_header(
        &sess,
        epoch1,
        STEP_BOUND,
        |pixels| menu_overlay_render_ok(pixels, &empty, initial_stats.non_bg_total),
        "recovered real-shell output",
    );
    assert_eq!(rec_hdr.epoch, epoch1);
    assert_eq!(rec_hdr.pid, recovered_worker);
    let rec_stats = real_shell_pixel_stats(&rec_pixels);
    assert_real_shell_render(
        &rec_pixels,
        &empty,
        &rec_stats,
        false,
        "recovered menu open unmodified Omarchy shell",
    );
    assert_menu_overlay_render(&rec_stats, initial_stats.non_bg_total, "recovered menu");

    let post_status = wait_real_shell_recovered(
        &sess,
        &mut shell,
        &pre_layout,
        &pre_scene,
        epoch1,
        pre_worker,
        STEP_BOUND,
    );
    assert_eq!(post_status["epoch"], epoch1.to_string());
    assert_eq!(
        post_status["accepted_connections"], pre_accepted,
        "accepted_connections changed after recovery"
    );
    assert_eq!(post_status["active_connections"], "1");
    assert_eq!(post_status["active_connection_ids"], "1");
    let pixels_equal = rec_pixels == pre_pixels;
    let commits_changed = post_status["commits"] != pre_commits;
    let scene_gen_changed = post_status["scene_generation"] != pre_scene_gen;
    let diff_pixels = pre_pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(rec_pixels.as_chunks::<4>().0.iter())
        .filter(|(before, after)| before != after)
        .count();
    if !pixels_equal {
        assert!(
            commits_changed || scene_gen_changed,
            "recovered real-shell pixels differ from pre-kill (pre_hash={:#018x}, recovered_hash={:#018x}, diff_pixels={diff_pixels}) with no client commit and identical layer/scene state (commits={}, scene_generation={})",
            pre_stats.hash,
            rec_stats.hash,
            post_status["commits"],
            post_status["scene_generation"]
        );
    }
    let detect_us: u64 = post_status["last_detect_us"].parse().unwrap_or(0);
    let recover_us: u64 = post_status["last_recover_us"].parse().unwrap_or(0);

    // Real IPC remains responsive after worker recovery.
    let ping_after_recovery = qs_ipc_ok(&ctx, &["shell", "ping"], "shell ping after recovery");
    assert_eq!(ping_after_recovery.stdout.trim(), "ok");
    shell.assert_alive("ping after recovery");

    // Hide the restored menu overlay after recovery.
    let _hide_after_reply = qs_ipc_ok(
        &ctx,
        &["shell", "hide", "omarchy.menu"],
        "hide omarchy.menu after recovery",
    );
    let hide_after_status = wait_menu_hidden(&sess, &mut shell, &initial_layout, STEP_BOUND);
    assert_eq!(
        parse_layer_layout(&hide_after_status).unwrap().as_slice(),
        initial_layout.as_slice()
    );
    let hide_after_scene = wait_real_scene_layers(
        &sess,
        |layers| layers == expected_scene.as_slice(),
        STEP_BOUND,
        "post-recovery menu hidden layer stack",
    );
    assert_eq!(hide_after_scene, expected_scene);
    let (_, hide_after_pixels) = wait_stable_output_with_header(
        &sess,
        epoch1,
        STEP_BOUND,
        |pixels| pixels != rec_pixels.as_slice() && render_with_bar_ok(pixels, &empty),
        "post-recovery menu hidden output",
    );
    let hide_after_stats = real_shell_pixel_stats(&hide_after_pixels);
    assert_real_shell_render(
        &hide_after_pixels,
        &empty,
        &hide_after_stats,
        true,
        "post-recovery menu hidden unmodified Omarchy shell",
    );
    shell.assert_alive("menu hidden after recovery");

    // Reopen and hide once more after recovery.
    let _post_toggle_reply = qs_ipc_ok(
        &ctx,
        &["shell", "toggle", "omarchy.menu", "{\"menu\":\"root\"}"],
        "post-recovery reopen omarchy.menu",
    );
    let (_post_open_status, _post_open_layout, post_open_overlay) =
        wait_menu_open(&sess, &mut shell, &initial_layout, STEP_BOUND);
    assert_menu_overlay_entry(&post_open_overlay, "post-recovery menu overlay");
    let post_open_expected_scene = expected_menu_scene(&base, &post_open_overlay);
    let post_open_scene = wait_real_scene_layers(
        &sess,
        |layers| layers == post_open_expected_scene.as_slice(),
        STEP_BOUND,
        "post-recovery reopened menu layer stack",
    );
    assert_eq!(post_open_scene, post_open_expected_scene);
    let (_, post_open_pixels) = wait_stable_output_with_header(
        &sess,
        epoch1,
        STEP_BOUND,
        |pixels| {
            pixels != hide_after_pixels.as_slice()
                && menu_overlay_render_ok(pixels, &empty, initial_stats.non_bg_total)
        },
        "post-recovery reopened menu output",
    );
    let post_open_stats = real_shell_pixel_stats(&post_open_pixels);
    assert_real_shell_render(
        &post_open_pixels,
        &empty,
        &post_open_stats,
        false,
        "post-recovery reopened menu unmodified Omarchy shell",
    );
    assert_menu_overlay_render(
        &post_open_stats,
        initial_stats.non_bg_total,
        "post-recovery reopened menu",
    );
    let _final_hide_reply = qs_ipc_ok(
        &ctx,
        &["shell", "hide", "omarchy.menu"],
        "final hide omarchy.menu",
    );
    let final_hidden_status = wait_menu_hidden(&sess, &mut shell, &initial_layout, STEP_BOUND);
    assert_eq!(
        parse_layer_layout(&final_hidden_status).unwrap().as_slice(),
        initial_layout.as_slice()
    );
    let final_scene = wait_real_scene_layers(
        &sess,
        |layers| layers == expected_scene.as_slice(),
        STEP_BOUND,
        "final menu hidden layer stack",
    );
    assert_eq!(final_scene, expected_scene);
    let (_, final_pixels) = wait_stable_output_with_header(
        &sess,
        epoch1,
        STEP_BOUND,
        |pixels| pixels != post_open_pixels.as_slice() && render_with_bar_ok(pixels, &empty),
        "final menu hidden output",
    );
    let final_stats = real_shell_pixel_stats(&final_pixels);
    assert_real_shell_render(
        &final_pixels,
        &empty,
        &final_stats,
        true,
        "final menu hidden unmodified Omarchy shell",
    );
    assert_eq!(shell.pid, shell_pid);
    shell.assert_alive("final unmodified Omarchy shell");

    let log_summary = real_shell_log_summary(&shell, "real unmodified Omarchy shell court");
    assert!(
        log_summary.hyprland_missing() > 0,
        "expected Hyprland IPC absence warnings in the shell log: hyprland_unset={} ipc_errors={}",
        log_summary.hyprland_unset,
        log_summary.hyprland_ipc_errors
    );
    assert!(
        log_summary.hyprctl > 0,
        "expected absent-hyprctl warnings in the shell log"
    );
    assert!(
        log_summary.dbus > 0,
        "expected absent-DBus warnings in the shell log"
    );
    assert!(
        log_summary.pipewire > 0,
        "expected absent-PipeWire warnings in the shell log"
    );
    assert!(
        log_summary.network > 0,
        "expected absent-network backend warnings in the shell log"
    );
    assert!(
        log_summary.python3 > 0,
        "expected absent-python3 warnings in the shell log"
    );
    let socat_path = binary_in_path("socat");
    let socat_present = socat_path.is_some();

    // Clean teardown: terminate shell, reap all descendants, quit session.
    let shell_descendants = all_descendants(shell.pid);
    let descendant_count = shell_descendants.len();
    let last_worker = sess.worker_pid();
    shell.terminate();
    wait_proc_gone(shell.pid, STEP_BOUND).expect("unmodified Omarchy shell reaped");
    for pid in &shell_descendants {
        if proc_alive(*pid) {
            let _ = kill_process(Pid::from_raw(*pid as i32).expect("pid"), Signal::KILL);
        }
        wait_proc_gone(*pid, STEP_BOUND).expect("real shell descendant reaped");
    }
    for pid in &shell_descendants {
        assert!(
            !proc_alive(*pid),
            "real shell descendant {pid} still alive after cleanup"
        );
    }
    sess.quit();
    wait_proc_gone(sess.pid, STEP_BOUND).expect("authority reaped");
    wait_proc_gone(last_worker, STEP_BOUND).expect("worker reaped");

    assert!(
        started.elapsed() < Duration::from_secs(180),
        "real-shell court exceeded bounded duration: {:?}",
        started.elapsed()
    );

    let summary = format!(
        "real-shell PASS backend=software-headless shell=unmodified-omarchy-shell path={REAL_SHELL_PATH} quickshell_version={quickshell_version}\n\
         test=unmodified_omarchy_shell_layer_ipc_menu_worker_recovery\n\
         result=PASS\n\
         backend=software-headless output=320x240 backend_scope=software-headless-only\n\
         shell=unmodified-omarchy-shell shell_path={REAL_SHELL_PATH}\n\
         quickshell_version={quickshell_version}\n\
         theme={THEME_PATH}\n\
         shell_pid={shell_pid}\n\
         accepted_connections_initial={initial_accepted}\n\
         active_connections_initial={initial_active}\n\
         active_connection_ids_initial={initial_ids}\n\
         layer_count_initial=4 layer_mapped_initial=4 layer_configured_initial=4\n\
         usable_area=0,26,320,214\n\
         layer_layout_initial={}\n\
         bar_key={} bar_layer=2 bar_anchors=13 bar_req=0x26 bar_exclusive_zone=26 bar_geometry=0,0,320,26 bar_keyboard=0 bar_namespace_len=11\n\
         bottom_key={} bottom_layer=1 bottom_anchors=13 bottom_req=0x39 bottom_exclusive_zone=-1 bottom_geometry=0,0,320,39 bottom_namespace_len=16\n\
         background_key={} background_layer=0 background_anchors=15 background_req=0x0 background_exclusive_zone=-1 background_geometry=0,0,320,240 background_namespace_len=18\n\
         panel_key={} panel_layer=2 panel_anchors=11 panel_req=399x0 panel_exclusive_zone=-1 panel_geometry=-79,0,399,240 panel_namespace_len=21\n\
         scene_initial={}\n\
         empty_output_hash={:#018x}\n\
         initial_output_hash={:#018x}\n\
         initial_bar_band_hash={:#018x}\n\
         initial_dominant_pixel_bgra={}\n\
         initial_bar_non_bg_pixels={}\n\
         initial_full_non_bg_pixels={}\n\
         initial_distinct_colors={}\n\
         ipc_ping=ok\n\
         ipc_plugin_count={plugin_count}\n\
         ipc_plugin_omarchy_bar_enabled=true\n\
         ipc_plugin_omarchy_bar_active=true\n\
         ipc_plugin_omarchy_menu_known=true\n\
         ipc_plugin_omarchy_menu_enabled=true\n\
         ipc_plugin_omarchy_menu_active={menu_plugin_active}\n\
         menu_open_ipc=ok\n\
         menu_open_layer_key={} menu_open_layer=3 menu_open_anchors=15 menu_open_req=0x0 menu_open_exclusive_zone=-1 menu_open_keyboard=1 menu_open_geometry=0,0,320,240 menu_open_namespace_len=12\n\
         menu_open_layer_layout={}\n\
         menu_open_scene={}\n\
         menu_open_scene_stack_index={} menu_open_scene_kind={}\n\
         menu_open_pre_hash={pre_menu_hash:#018x}\n\
         menu_open_post_hash={:#018x}\n\
         menu_open_output_changed=true\n\
         menu_open_bar_non_bg_pixels={}\n\
         menu_open_full_non_bg_pixels={}\n\
         menu_open_distinct_colors={}\n\
         menu_hide_ipc=ok\n\
         menu_hide_layer_count=4 menu_hide_layout_matches=true menu_hide_scene_matches=true\n\
         menu_hide_output_hash={:#018x}\n\
         menu_reopen_ipc=ok\n\
         menu_reopen_layer_key={} menu_reopen_output_hash={:#018x}\n\
         pre_kill_epoch={pre_epoch}\n\
         pre_kill_worker_pid={pre_worker}\n\
         pre_kill_accepted_connections={pre_accepted}\n\
         pre_kill_active_connections={pre_active}\n\
         pre_kill_active_connection_ids={pre_ids}\n\
         pre_kill_layer_count=5\n\
         pre_kill_layer_layout={}\n\
         pre_kill_scene={}\n\
         pre_kill_output_hash={:#018x}\n\
         pre_kill_bar_band_hash={:#018x}\n\
         pre_kill_bar_non_bg_pixels={}\n\
         recovery_epoch={epoch1}\n\
         recovery_worker_pid={recovered_worker}\n\
         recovery_epoch_advanced=true\n\
         recovery_shell_pid_unchanged=true\n\
         recovery_accepted_connections={}\n\
         recovery_active_connections={}\n\
         recovery_active_connection_ids={}\n\
         recovery_layer_count={}\n\
         recovery_layout_matches=true\n\
         recovery_scene_matches=true\n\
         recovery_output_epoch={}\n\
         recovery_output_pid={}\n\
         recovery_output_hash={:#018x}\n\
         recovery_bar_band_hash={:#018x}\n\
         recovery_bar_non_bg_pixels={}\n\
         recovery_output_pixels_equal={pixels_equal}\n\
         recovery_output_diff_pixels={diff_pixels}\n\
         recovery_client_commit_window={}\n\
         recovery_commits_before={pre_commits}\n\
         recovery_commits_after={}\n\
         recovery_scene_generation_before={pre_scene_gen}\n\
         recovery_scene_generation_after={}\n\
         recovery_detect_us={detect_us}\n\
         recovery_recover_us={recover_us}\n\
         recovery_ping=ok\n\
         post_recovery_hide=ok\n\
         post_recovery_hide_output_hash={:#018x}\n\
         post_recovery_reopen=ok\n\
         post_recovery_reopen_layer_key={} post_recovery_reopen_output_hash={:#018x}\n\
         post_recovery_hide_again=ok\n\
         final_hidden_output_hash={:#018x}\n\
         shell_log_clean=true\n\
         expected_warnings_allowed=true\n\
         warn_hyprland_instance_signature_unset={}\n\
         warn_hyprland_ipc_errors={}\n\
         warn_hyprctl_missing={}\n\
         warn_dbus_unavailable={}\n\
         warn_pipewire_unavailable={}\n\
         warn_network_unavailable={}\n\
         warn_python3_missing={}\n\
         warn_inotifywait_missing={}\n\
         warn_theme_state_missing={}\n\
         warn_qt_abi_mismatch={}\n\
         socat_present={socat_present}\n\
         omarchy_shell_cli_used=false\n\
         synthetic_input=NOT RUN (menu key handling not verified in minimal lab image)\n\
         non_claim_hyprland_ipc=NOT RUN: HYPRLAND_INSTANCE_SIGNATURE unset and hyprctl absent; Quickshell.Hyprland IPC (monitors/workspaces/toplevels/active-window), dock, global shortcuts, dispatch and hyprctl commands are not exercised\n\
         non_claim_cli=omarchy-shell CLI not used because the pinned primary image lacks socat; direct Quickshell qs ipc used\n\
         non_claim_services=no DBus/PipeWire/NetworkManager/UPower/PAM/polkit/network/audio/tray functionality in minimal lab container; no python3/agent collectors; no physical GPU/DRM/input/seat/login; synthetic software-headless only; unmodified pinned Omarchy shell 4.6.3 tree, 320x240\n\
         non_claim_menu=menu overlay layer/scene/output observed; full menu item functionality NOT verified because Hyprland IPC is absent\n\
         shell_descendant_count={descendant_count}\n\
         shell_children_reaped=true\n\
         shell_gone=true\n\
         session_quit=true\n\
         elapsed_ms={}\n",
        initial_status["layer_layout"],
        base.bar.key(),
        base.bottom.key(),
        base.background.key(),
        base.panel.key(),
        scene_summary(&initial_scene),
        fnv1a64(&empty),
        initial_stats.hash,
        initial_stats.bar_band_hash,
        pixel_hex(initial_stats.dominant),
        initial_stats.bar_non_bg,
        initial_stats.non_bg_total,
        initial_stats.distinct,
        open_overlay.key(),
        open_status["layer_layout"],
        scene_summary(&open_scene),
        open_scene.last().expect("overlay scene layer").stack_index,
        open_scene.last().expect("overlay scene layer").kind,
        open_stats.hash,
        open_stats.bar_non_bg,
        open_stats.non_bg_total,
        open_stats.distinct,
        hide_stats.hash,
        open2_overlay.key(),
        reopen_stats.hash,
        open2_status["layer_layout"],
        scene_summary(&pre_scene),
        pre_stats.hash,
        pre_stats.bar_band_hash,
        pre_stats.bar_non_bg,
        recovered_status["accepted_connections"],
        recovered_status["active_connections"],
        recovered_status["active_connection_ids"],
        recovered_status["layer_count"],
        rec_hdr.epoch,
        rec_hdr.pid,
        rec_stats.hash,
        rec_stats.bar_band_hash,
        rec_stats.bar_non_bg,
        commits_changed || scene_gen_changed,
        post_status["commits"],
        post_status["scene_generation"],
        hide_after_stats.hash,
        post_open_overlay.key(),
        post_open_stats.hash,
        final_stats.hash,
        log_summary.hyprland_unset,
        log_summary.hyprland_ipc_errors,
        log_summary.hyprctl,
        log_summary.dbus,
        log_summary.pipewire,
        log_summary.network,
        log_summary.python3,
        log_summary.inotifywait,
        log_summary.theme_state,
        log_summary.qt_abi,
        started.elapsed().as_millis(),
        socat_present = socat_present,
    );
    write_artifact("real-omarchy-shell", &summary);
    copy_artifact_log("qs.out", &shell.out_path);
    copy_artifact_log("qs.err", &shell.log_path);
}
