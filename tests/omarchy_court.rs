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
use std::fs::{self, DirBuilder, File};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use common::capture::{
    array_field, assert_capture_error, bool_field, capture_raw, capture_request_json, str_field,
};
use common::{
    expected_empty_output, expected_solid_scene, parse_layer_layout, parse_usable_area,
    parse_wm_layout, wait_until, LayerLayoutEntry, LockFixtureClient, SessionProc, SolidLayer,
    WmFixtureClient, WmLayoutEntry,
};
use pikes::core::control::{ControlCommand, InputAction, InspectTarget, JsonValue};
use pikes::core::theme::{parse_omarchy_colors, rgb_to_xrgb_bytes, xrgb_bytes_to_hex};
use pikes::core::{OUTPUT_HEIGHT, OUTPUT_WIDTH};
use pikes::output::OutputHeader;
use rustix::process::{kill_process, kill_process_group, Pid, Signal};

const T: Duration = Duration::from_secs(10);
const STEP_BOUND: Duration = Duration::from_secs(20);
const THEME_PATH: &str = "/usr/share/omarchy/themes/tokyo-night/colors.toml";

const PANEL_HEIGHT: u32 = 24;
const PANEL_ZONE: i32 = 24;
const PANEL_NAMESPACE_LEN: usize = 19; // "pikes-omarchy-slice"
const ANCHOR_TOP_SIDES: u32 = 1 | 4 | 8;
const BTN_LEFT: u32 = 272;
const BTN_MIDDLE: u32 = 274;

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
    let state = sess.ctl("omarchy-state");
    assert!(
        state.contains(&format!("layer_pid={panel_key},{}", shell.pid)),
        "real layer pid must equal the Quickshell process: {state}"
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
    let state = sess.ctl("omarchy-state");
    assert!(
        state.contains(&format!("window_pid={t1_key},{t1_pid}")),
        "real foot t1 pid must be recorded: {state}"
    );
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
    let state = sess.ctl("omarchy-state");
    assert!(
        state.contains(&format!("window_pid={t2_key},{t2_pid}")),
        "real foot t2 pid must be recorded: {state}"
    );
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
// The shell's notification panel is 394 px at zero general:gaps_out and grows
// by round(gaps_out / 2) as the live authority option is applied by Style.
const REAL_SHELL_PANEL_REQ_W: u32 = 394;

fn expected_shell_panel_geometry(status: &BTreeMap<String, String>) -> (u32, i32) {
    let gaps_out: u32 = status
        .get("wm_gaps_out")
        .and_then(|value| value.parse().ok())
        .expect("status wm_gaps_out");
    let width = REAL_SHELL_PANEL_REQ_W + gaps_out.div_ceil(2);
    let x = i32::try_from(OUTPUT_WIDTH).expect("output width")
        - i32::try_from(width).expect("panel width");
    (width, x)
}
const REAL_SHELL_USABLE_AREA: (i32, i32, u32, u32) = (0, 26, 320, 214);
const REAL_SHELL_GLOBAL_SHORTCUT_COUNT: usize = 46;
const REAL_SHELL_MIN_BAR_PIXELS: usize = 64;
const REAL_SHELL_MIN_NON_BG_PIXELS: usize = 64;
const REAL_SHELL_MENU_MIN_EXTRA_PIXELS: usize = 1024;
const REAL_SHELL_CLIPBOARD_NAME_LEN: usize = 17; // "omarchy-clipboard"

static NEXT_QS_IPC: AtomicU64 = AtomicU64::new(1);

struct RealShellCtx {
    runtime: PathBuf,
    dir: PathBuf,
    bin_dir: PathBuf,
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
        let bin_dir = dir.join("bin");
        let home = dir.join("home");
        let config_home = home.join(".config");
        let cache_home = home.join(".cache");
        let data_home = home.join(".local/share");
        let state_home = home.join(".local/state");
        for path in [
            &dir,
            &bin_dir,
            &home,
            &config_home,
            &cache_home,
            &data_home,
            &state_home,
        ] {
            fs::create_dir_all(path).expect("create real shell isolated runtime directory");
        }
        // Private temp bin dir symlink reaped with the test runtime dir. An
        // installation would create the same symlink/alias for the multi-call
        // pikes-compat-hypr binary so `hyprctl` invocations resolve to the
        // bounded external shim without placing anything in the host PATH.
        let hyprctl_link = bin_dir.join("hyprctl");
        let _ = fs::remove_file(&hyprctl_link);
        let shim_bin = Path::new(env!("CARGO_BIN_EXE_pikes-compat-hypr"));
        assert!(
            shim_bin.is_file(),
            "pikes-compat-hypr binary missing for real-shell hyprctl shim: {}",
            shim_bin.display()
        );
        std::os::unix::fs::symlink(shim_bin, &hyprctl_link)
            .expect("create real-shell private hyprctl symlink");
        // Match the authority's protected session launch environment: the
        // session socket is addressed by its absolute path, which Quickshell
        // also includes in its per-display IPC instance identity.
        let wayland_display = sess.socket_path.to_string_lossy().into_owned();
        Self {
            runtime,
            dir,
            bin_dir,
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
                format!(
                    "{}:{REAL_OMARCHY_PATH}/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
                    self.bin_dir.display()
                ),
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
    spawn_real_omarchy_shell_with_signature(sess, None)
}

fn spawn_real_omarchy_shell_with_signature(
    sess: &SessionProc,
    hypr_signature: Option<&str>,
) -> (AppProc, RealShellCtx) {
    spawn_real_omarchy_shell_prepared(sess, hypr_signature, |_| {})
}

fn write_idle_shell_config(ctx: &RealShellCtx, screensaver: u32, lock: u32) {
    let defaults = fs::read_to_string(format!("{REAL_OMARCHY_PATH}/config/omarchy/shell.json"))
        .expect("read pinned default shell.json");
    assert!(defaults.contains("\"screensaver\": 150"));
    assert!(defaults.contains("\"lock\": 300"));
    let modified = defaults
        .replace(
            "\"screensaver\": 150",
            &format!("\"screensaver\": {screensaver}"),
        )
        .replace("\"lock\": 300", &format!("\"lock\": {lock}"));
    let dir = ctx.config_home.join("omarchy");
    fs::create_dir_all(&dir).expect("create isolated omarchy config dir");
    let path = dir.join("shell.json");
    fs::write(&path, &modified).expect("write isolated idle shell.json");
    let written = fs::read_to_string(&path).expect("read isolated idle shell.json");
    assert!(written.contains(&format!("\"screensaver\": {screensaver}")));
    assert!(written.contains(&format!("\"lock\": {lock}")));
}

fn spawn_real_omarchy_shell_with_idle_config(
    sess: &SessionProc,
    screensaver: u32,
    lock: u32,
) -> (AppProc, RealShellCtx) {
    spawn_real_omarchy_shell_prepared(sess, None, |ctx| {
        write_idle_shell_config(ctx, screensaver, lock)
    })
}

fn spawn_real_omarchy_shell_prepared<F: FnOnce(&RealShellCtx)>(
    sess: &SessionProc,
    hypr_signature: Option<&str>,
    prepare: F,
) -> (AppProc, RealShellCtx) {
    assert!(
        Path::new(REAL_SHELL_QML).exists(),
        "pinned unmodified Omarchy shell QML missing: {REAL_SHELL_QML}"
    );
    let ctx = RealShellCtx::new(sess);
    prepare(&ctx);
    let out_path = ctx.dir.join("qs.out");
    let log_path = ctx.dir.join("qs.err");
    let out_file = File::create(&out_path).expect("create real shell stdout");
    let log_file = File::create(&log_path).expect("create real shell stderr");
    let mut cmd = Command::new("quickshell");
    cmd.arg("-n").arg("-p").arg(REAL_SHELL_PATH);
    ctx.configure(&mut cmd);
    if let Some(signature) = hypr_signature {
        cmd.env("HYPRLAND_INSTANCE_SIGNATURE", signature);
    }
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

fn assert_base_layers(
    layout: &[LayerLayoutEntry],
    status: &BTreeMap<String, String>,
    what: &str,
) -> RealShellBaseInfo {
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

    let (panel_w, panel_x) = expected_shell_panel_geometry(status);
    let panel = find_unique_layer(layout, 2, REAL_SHELL_PANEL_NAME_LEN, what).clone();
    assert_eq!(panel.order, 3, "{what}: panel order");
    assert_eq!(panel.layer, 2, "{what}: panel layer");
    assert_eq!(
        panel.anchors, REAL_SHELL_ANCHOR_PANEL,
        "{what}: panel anchors"
    );
    assert_eq!(panel.req_w, panel_w, "{what}: panel req width");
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
    assert_eq!((panel.x, panel.y), (panel_x, 0), "{what}: panel position");
    assert_eq!(
        (panel.width, panel.height),
        (panel_w, OUTPUT_HEIGHT),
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
        let shortcuts_ok = status
            .get("global_shortcuts")
            .and_then(|value| value.parse::<usize>().ok())
            == Some(REAL_SHELL_GLOBAL_SHORTCUT_COUNT);
        if quiet
            && connections_ok
            && layers_ok
            && shortcuts_ok
            && parse_usable_area(&status).ok() == Some(REAL_SHELL_USABLE_AREA)
        {
            if let Ok(layout) = parse_layer_layout(&status) {
                let (panel_w, panel_x) = expected_shell_panel_geometry(&status);
                let panel_settled = layout.len() == 4
                    && layout.iter().any(|entry| {
                        entry.namespace_len == REAL_SHELL_PANEL_NAME_LEN
                            && entry.req_w == panel_w
                            && entry.x == panel_x
                    })
                    && layout.iter().all(|entry| {
                        entry.connection == 1
                            && entry.mapped
                            && entry.initial_configured
                            && entry.configured
                            && entry.acked_serial == Some(entry.serial)
                    });
                if panel_settled {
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
            x: i64::from(base.panel.x),
            y: 0,
            tile_w: u64::from(base.panel.req_w),
            tile_h: u64::from(OUTPUT_HEIGHT),
            src_w: u64::from(base.panel.req_w),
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

/// The empty-workspace base shell paints its dock content below the bar (the
/// app-grid icon is 441 non-background pixels at fontScale 1; the bar is
/// ~1,090). A base frame carrying only the bar is still an early startup
/// frame, not a settled baseline: the dock's QML content and input mask
/// arrive with a later frame. Require bounded dock content before any test
/// captures a baseline or clicks the dock.
const REAL_SHELL_MIN_DOCK_CONTENT_PIXELS: usize = 256;

fn real_shell_base_render_ok(pixels: &[u8], empty: &[u8]) -> bool {
    if !render_with_bar_ok(pixels, empty) {
        return false;
    }
    let stats = real_shell_pixel_stats(pixels);
    stats.non_bg_total
        >= stats
            .bar_non_bg
            .saturating_add(REAL_SHELL_MIN_DOCK_CONTENT_PIXELS)
}

fn wait_real_shell_base_render(
    sess: &SessionProc,
    ctx: &RealShellCtx,
    shell: &AppProc,
    empty: &[u8],
    what: &str,
) -> (OutputHeader, Vec<u8>) {
    let deadline = Instant::now() + STEP_BOUND;
    let mut last: Option<(OutputHeader, Vec<u8>)> = None;
    let mut stable_since = Instant::now();
    loop {
        let status = sess.status();
        let quiet = status.get("phase").is_some_and(|v| v == "running")
            && status.get("restoring").is_some_and(|v| v == "0")
            && status.get("in_flight").is_some_and(|v| v == "0")
            && status.get("pending_callbacks").is_some_and(|v| v == "0");
        if quiet {
            if let Some((hdr, pixels)) = sess.read_output() {
                if hdr.epoch >= 1 && hdr.seq > 0 && real_shell_base_render_ok(&pixels, empty) {
                    if let Some((last_hdr, last_pixels)) = last.as_ref() {
                        if last_pixels == &pixels
                            && last_hdr.pid == hdr.pid
                            && last_hdr.epoch == hdr.epoch
                        {
                            if stable_since.elapsed() >= Duration::from_millis(120) {
                                return (*last_hdr, last_pixels.clone());
                            }
                        } else {
                            last = Some((hdr, pixels));
                            stable_since = Instant::now();
                        }
                    } else {
                        last = Some((hdr, pixels));
                        stable_since = Instant::now();
                    }
                } else {
                    last = None;
                }
            }
        } else {
            last = None;
        }
        if Instant::now() >= deadline {
            let pixel_state =
                sess.read_output().map(|(hdr, pixels)| {
                    let stats = real_shell_pixel_stats(&pixels);
                    let lower_nonbg = pixels
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .enumerate()
                        .filter(|(index, pixel)| {
                            (*index as u32 / OUTPUT_WIDTH) >= REAL_SHELL_BAR_ROWS as u32
                                && **pixel != stats.dominant
                        })
                        .count();
                    format!(
                    "seq={} epoch={} pid={} hash={:#018x} non_bg={} bar_non_bg={} lower_nonbg={}",
                    hdr.seq, hdr.epoch, hdr.pid, stats.hash, stats.non_bg_total,
                    stats.bar_non_bg, lower_nonbg
                )
                });
            let config = run_qs_ipc(ctx, &["shell", "listShellConfig"]);
            let scene = scene_summary(&real_scene_layers(sess));
            let shell_log = shell.log_text();
            let mut log_lines: Vec<String> = shell_log
                .lines()
                .filter(|line| {
                    !line.contains("ServerNotFoundError")
                        && !line.contains("omarchy-agent-usage")
                        && !line.contains("python3")
                        && !line.contains("pw.conf")
                        && !line.contains("Could not connect to DBus")
                        && !line.contains("pipewire")
                        && !line.contains("NetworkManager")
                        && !line.contains("Network will not work")
                        && !line.contains("polkit")
                        && !line.contains("StatusNotifier")
                        && !line.contains("Bluetooth")
                        && !line.contains("inotifywait")
                        && !line.contains("theme.name failed")
                        && !line.contains("Saving logs")
                })
                .map(str::to_string)
                .collect();
            let qslog = fs::read_dir(sess.runtime_dir.join("quickshell"))
                .ok()
                .and_then(|entries| {
                    entries
                        .flatten()
                        .flat_map(|entry| {
                            fs::read_dir(entry.path())
                                .ok()
                                .into_iter()
                                .flatten()
                                .flatten()
                        })
                        .map(|entry| entry.path().join("log.qslog"))
                        .find(|path| path.is_file())
                })
                .and_then(|path| fs::read_to_string(path).ok());
            if let Some(raw) = qslog {
                let interesting: Vec<String> = raw
                    .lines()
                    .filter(|line| {
                        let lower = line.to_ascii_lowercase();
                        lower.contains("openwindow")
                            || lower.contains("closewindow")
                            || lower.contains("toplevel")
                            || lower.contains("workspace")
                            || lower.contains("monitor")
                            || lower.contains("error")
                            || lower.contains("cannot")
                            || lower.contains("failed")
                    })
                    .map(str::to_string)
                    .collect();
                log_lines.extend(interesting.into_iter().take(60));
            }
            let log = log_lines.join("\n");
            let sock = ctx
                .runtime
                .join("hypr")
                .join(HYPR_SIGNATURE)
                .join(".socket.sock");
            let direct_monitors = try_hypr_raw_request(&sock, "j/monitors")
                .map(|s| bounded_tail(&s, 400))
                .unwrap_or_else(|e| format!("err:{e}"));
            let direct_workspaces = try_hypr_raw_request(&sock, "j/workspaces")
                .map(|s| bounded_tail(&s, 400))
                .unwrap_or_else(|e| format!("err:{e}"));
            let adapter_log =
                fs::read_to_string(ctx.runtime.join("compat-hypr.log")).unwrap_or_default();
            let status_diag = format!(
                "commits={} scene_generation={} scene_acked_generation={} rejected_commits={} snapshots={} live_snapshot_bytes={} worker_full={} worker_damage={} worker_skipped={} worker_reused={} worker_last_reused={} worker_last_pixels={} presented_seq={} pending_callbacks={} pointer_focus={}",
                status.get("commits").map(String::as_str).unwrap_or("-"),
                status.get("scene_generation").map(String::as_str).unwrap_or("-"),
                status.get("scene_acked_generation").map(String::as_str).unwrap_or("-"),
                status.get("rejected_commits").map(String::as_str).unwrap_or("-"),
                status.get("snapshots").map(String::as_str).unwrap_or("-"),
                status.get("live_snapshot_bytes").map(String::as_str).unwrap_or("-"),
                status.get("worker_full_recomposes").map(String::as_str).unwrap_or("-"),
                status.get("worker_damage_recomposes").map(String::as_str).unwrap_or("-"),
                status.get("worker_skipped_composes").map(String::as_str).unwrap_or("-"),
                status.get("worker_reused_layers").map(String::as_str).unwrap_or("-"),
                status.get("worker_last_reused_layers").map(String::as_str).unwrap_or("-"),
                status.get("worker_last_composed_pixels").map(String::as_str).unwrap_or("-"),
                status.get("presented_seq").map(String::as_str).unwrap_or("-"),
                status.get("pending_callbacks").map(String::as_str).unwrap_or("-"),
                status.get("pointer_focus").map(String::as_str).unwrap_or("-"),
            );
            panic!(
                "timeout waiting for settled real-shell output {what}; pixels={pixel_state:?}; config={:?}; adapter_log={:?}; log={:?}; scene={scene}; layer_layout={}; {status_diag}; direct_monitors={direct_monitors:?}; direct_workspaces={direct_workspaces:?}",
                bounded_tail(&config.stdout, 1600),
                bounded_tail(&adapter_log, 6000),
                bounded_tail(&log, 3000),
                status.get("layer_layout").map(String::as_str).unwrap_or("-")
            );
        }
        thread::sleep(Duration::from_millis(10));
    }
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

fn wait_settled_output<F: FnMut(&[u8]) -> bool>(
    sess: &SessionProc,
    min_epoch: u64,
    timeout: Duration,
    mut accept: F,
    what: &str,
) -> (OutputHeader, Vec<u8>) {
    let deadline = Instant::now() + timeout;
    let mut last: Option<(OutputHeader, Vec<u8>)> = None;
    let mut stable_since = Instant::now();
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
                            if stable_since.elapsed() >= Duration::from_millis(120) {
                                return (*last_hdr, last_pixels.clone());
                            }
                        } else {
                            last = Some((hdr, pixels));
                            stable_since = Instant::now();
                        }
                    } else {
                        last = Some((hdr, pixels));
                        stable_since = Instant::now();
                    }
                } else {
                    last = None;
                }
            }
        } else {
            last = None;
        }
        if Instant::now() >= deadline {
            let pixels = sess.read_output().map(|(hdr, pixels)| {
                let stats = real_shell_pixel_stats(&pixels);
                let lower_nonbg = pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .enumerate()
                    .filter(|(index, pixel)| {
                        (*index as u32 / OUTPUT_WIDTH) >= REAL_SHELL_BAR_ROWS as u32
                            && **pixel != stats.dominant
                    })
                    .count();
                format!(
                    "seq={} epoch={} pid={} hash={:#018x} non_bg={} bar_non_bg={} lower_nonbg={} dominant={:02x}{:02x}{:02x}{:02x}",
                    hdr.seq, hdr.epoch, hdr.pid, stats.hash, stats.non_bg_total,
                    stats.bar_non_bg, lower_nonbg, stats.dominant[0], stats.dominant[1],
                    stats.dominant[2], stats.dominant[3]
                )
            });
            panic!(
                "timeout waiting for settled real-shell output {what}; pixels={pixels:?}; status={status:?}"
            );
        }
        thread::sleep(Duration::from_millis(10));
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

/// Detailed byte-level output diff used by timed-out oracle waits (test-only
/// diagnostics; never part of a passing assertion).
fn output_diff_summary(expected: &[u8], actual: &[u8]) -> String {
    let expected_pixels = expected.as_chunks::<4>().0;
    let actual_pixels = actual.as_chunks::<4>().0;
    if expected.len() != actual.len() || expected_pixels.len() != actual_pixels.len() {
        return format!(
            "len_mismatch expected_bytes={} actual_bytes={}",
            expected.len(),
            actual.len()
        );
    }
    let mut diff_pixels = 0usize;
    let mut bar_diff_pixels = 0usize;
    let mut min_x = u32::MAX;
    let mut min_y = u32::MAX;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut sample: Option<(u32, u32, [u8; 4], [u8; 4])> = None;
    for (index, (a, b)) in expected_pixels.iter().zip(actual_pixels.iter()).enumerate() {
        if a == b {
            continue;
        }
        diff_pixels += 1;
        let x = (index as u32) % OUTPUT_WIDTH;
        let y = (index as u32) / OUTPUT_WIDTH;
        if y < REAL_SHELL_BAR_ROWS as u32 {
            bar_diff_pixels += 1;
        }
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
        if sample.is_none() {
            sample = Some((x, y, *a, *b));
        }
    }
    match sample {
        Some((x, y, a, b)) => format!(
            "diff_pixels={diff_pixels} bar_diff_pixels={bar_diff_pixels} bbox={min_x},{min_y}-{max_x},{max_y} sample_xy={x},{y} expected={:02x}{:02x}{:02x}{:02x} actual={:02x}{:02x}{:02x}{:02x}",
            a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3]
        ),
        None => "diff_pixels=0".to_string(),
    }
}

fn wait_output_byte_exact(
    sess: &SessionProc,
    min_epoch: u64,
    timeout: Duration,
    expected: &[u8],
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
                if hdr.epoch >= min_epoch && hdr.seq > 0 && pixels == expected {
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
            let current = sess.read_output();
            let detail = match current {
                Some((hdr, pixels)) => format!(
                    "header=epoch:{} seq:{} pid:{} {}",
                    hdr.epoch,
                    hdr.seq,
                    hdr.pid,
                    output_diff_summary(expected, &pixels)
                ),
                None => "no output frame readable".to_string(),
            };
            panic!(
                "timeout waiting for byte-exact real-shell output {what}; {detail}; pointer_focus={} pointer_inside={} workspace={} scene_generation={} scene_acked_generation={} layout_generation={} layers={} layer_layout={}",
                status.get("pointer_focus").map(String::as_str).unwrap_or("-"),
                status.get("pointer_inside").map(String::as_str).unwrap_or("-"),
                status.get("workspace").map(String::as_str).unwrap_or("-"),
                status.get("scene_generation").map(String::as_str).unwrap_or("-"),
                status.get("scene_acked_generation").map(String::as_str).unwrap_or("-"),
                status.get("layout_generation").map(String::as_str).unwrap_or("-"),
                status.get("layer_count").map(String::as_str).unwrap_or("-"),
                status.get("layer_layout").map(String::as_str).unwrap_or("-"),
            );
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn bounded_tail(text: &str, max: usize) -> String {
    let trimmed = text.trim();
    if trimmed.len() <= max {
        return trimmed.to_string();
    }
    let mut start = trimmed.len() - max;
    while start < trimmed.len() && !trimmed.is_char_boundary(start) {
        start += 1;
    }
    format!("...{}", &trimmed[start..])
}

fn wait_pointer_focus(
    sess: &SessionProc,
    expected: &str,
    probe: (i32, i32),
    timeout: Duration,
    what: &str,
    extra: Option<(&RealShellCtx, &AppProc)>,
) -> BTreeMap<String, String> {
    let deadline = Instant::now() + timeout;
    loop {
        let status = sess.status();
        if status
            .get("pointer_focus")
            .is_some_and(|value| value == expected)
        {
            return status;
        }
        if Instant::now() >= deadline {
            let extra_detail = match extra {
                Some((ctx, shell)) => {
                    let config = run_qs_ipc(ctx, &["shell", "listShellConfig"]);
                    let log = bounded_tail(&shell.log_text(), 1600);
                    format!(
                        " shell_config_ok={} shell_config={:?} shell_log={log:?}",
                        config.success,
                        bounded_tail(&config.stdout, 1600)
                    )
                }
                None => String::new(),
            };
            let probe_detail = sess
                .read_output()
                .map(|(hdr, pixels)| {
                    let idx = ((probe.1.max(0) as usize) * OUTPUT_WIDTH as usize
                        + probe.0.max(0) as usize)
                        * 4;
                    let color = pixels
                        .get(idx..idx + 4)
                        .map(|c| format!("{:02x}{:02x}{:02x}{:02x}", c[0], c[1], c[2], c[3]))
                        .unwrap_or_else(|| "-".to_string());
                    let stats = real_shell_pixel_stats(&pixels);
                    let mut lower_nonbg = 0usize;
                    let mut lower_bbox = (u32::MAX, u32::MAX, 0u32, 0u32);
                    let chunks = pixels.as_chunks::<4>().0;
                    let dominant = stats.dominant;
                    for (index, pixel) in chunks.iter().enumerate() {
                        let x = index as u32 % OUTPUT_WIDTH;
                        let y = index as u32 / OUTPUT_WIDTH;
                        if y >= REAL_SHELL_BAR_ROWS as u32 && *pixel != dominant {
                            lower_nonbg += 1;
                            lower_bbox.0 = lower_bbox.0.min(x);
                            lower_bbox.1 = lower_bbox.1.min(y);
                            lower_bbox.2 = lower_bbox.2.max(x);
                            lower_bbox.3 = lower_bbox.3.max(y);
                        }
                    }
                    format!(
                        "header_epoch={} header_seq={} header_pid={} probe_pixel={} output_hash={:#018x} non_bg={} lower_nonbg={} lower_bbox={},{}-{},{} dominant={:02x}{:02x}{:02x}{:02x}",
                        hdr.epoch, hdr.seq, hdr.pid, color, stats.hash, stats.non_bg_total,
                        lower_nonbg, lower_bbox.0, lower_bbox.1, lower_bbox.2, lower_bbox.3,
                        dominant[0], dominant[1], dominant[2], dominant[3]
                    )
                })
                .unwrap_or_else(|| "no output frame".to_string());
            panic!(
                "timeout waiting for {what}; expected_pointer_focus={expected} pointer_focus={} pointer_inside={} pointer_buttons={} focus_grab_active={} focus_grab_grabs={} wm_focus={} keyboard_focus={} wm_windows={} layer_count={} layout_generation={} authority_state_generation={} rejected_commits={} commits={} scene_generation={} {probe_detail}{extra_detail} layer_layout={}",
                status.get("pointer_focus").map(String::as_str).unwrap_or("-"),
                status.get("pointer_inside").map(String::as_str).unwrap_or("-"),
                status.get("pointer_buttons").map(String::as_str).unwrap_or("-"),
                status.get("focus_grab_active").map(String::as_str).unwrap_or("-"),
                status.get("focus_grab_grabs").map(String::as_str).unwrap_or("-"),
                status.get("wm_focus").map(String::as_str).unwrap_or("-"),
                status.get("keyboard_focus").map(String::as_str).unwrap_or("-"),
                status.get("wm_windows").map(String::as_str).unwrap_or("-"),
                status.get("layer_count").map(String::as_str).unwrap_or("-"),
                status.get("layout_generation").map(String::as_str).unwrap_or("-"),
                status.get("authority_state_generation").map(String::as_str).unwrap_or("-"),
                status.get("rejected_commits").map(String::as_str).unwrap_or("-"),
                status.get("commits").map(String::as_str).unwrap_or("-"),
                status.get("scene_generation").map(String::as_str).unwrap_or("-"),
                status.get("layer_layout").map(String::as_str).unwrap_or("-"),
            );
        }
        thread::sleep(Duration::from_millis(2));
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
    hyprland_toplevel_mapping: usize,
    hyprland_focus_grab: usize,
    global_shortcut_protocol: usize,
    idle_notify: usize,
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
        hyprland_toplevel_mapping: log_line_count(
            &log,
            &["compositor does not support hyprland-toplevel-mapping-v1"],
        ),
        hyprland_focus_grab: log_line_count(
            &log,
            &["compositor does not support the hyprland_focus_grab_v1"],
        ),
        global_shortcut_protocol: log_line_count(
            &log,
            &[
                "hyprland_global_shortcuts_v1",
                "globalshortcut",
                "global shortcut",
            ],
        ),
        idle_notify: log_line_count(
            &log,
            &[
                "cannot create idle monitor",
                "ext-idle-notify-v1 is not supported",
            ],
        ),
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
    let base = assert_base_layers(
        &initial_layout,
        &initial_status,
        "initial unmodified Omarchy shell",
    );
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
    assert!(
        recovered_status["accepted_connections"]
            .parse::<u64>()
            .is_ok_and(|count| pre_accepted.parse::<u64>().is_ok_and(|pre| count >= pre)),
        "accepted_connections must not regress across worker recovery: pre={pre_accepted} recovered={}",
        recovered_status["accepted_connections"]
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
    assert_eq!(
        log_summary.global_shortcut_protocol, 0,
        "Quickshell must not warn that hyprland_global_shortcuts_v1 is unsupported"
    );
    assert_eq!(
        log_summary.idle_notify, 0,
        "Quickshell must not warn that ext-idle-notify-v1 is unsupported"
    );
    assert!(
        log_summary.hyprland_missing() > 0,
        "expected Hyprland IPC absence warnings in the shell log: hyprland_unset={} ipc_errors={}",
        log_summary.hyprland_unset,
        log_summary.hyprland_ipc_errors
    );
    assert_eq!(
        log_summary.hyprctl, 0,
        "private-path bounded hyprctl shim must remove missing-hyprctl warnings"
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
         panel_key={} panel_layer=2 panel_anchors=11 panel_req=394x0 panel_exclusive_zone=-1 panel_geometry=-74,0,394,240 panel_namespace_len=21\n\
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
         warn_global_shortcut_protocol={}\n\
         warn_idle_notify={}\n\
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
         non_claim_hyprland_ipc=NOT RUN: HYPRLAND_INSTANCE_SIGNATURE unset; bounded external hyprctl shim (local closed getoption batch/single, synthetic single-US-keyboard devices, hyprsunset rejected nonzero) is available via a private PATH symlink and startup missing-hyprctl warnings are 0; Quickshell.Hyprland IPC (monitors/workspaces/toplevels/active-window), dock, global shortcut triggering and socket-forwarded hyprctl queries/dispatch are not exercised; unmodified shell global shortcut registration via hyprland_global_shortcuts_v1 is warning-free\n\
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
        log_summary.global_shortcut_protocol,
        log_summary.idle_notify,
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

// ---------------------------------------------------------------------------
// Unmodified Omarchy shell + external pikes-compat-hypr IPC adapter court
// ---------------------------------------------------------------------------

const HYPR_SIGNATURE: &str = "pikes-hypr-court";
const HYPR_STATUS_JSON: &str = "{\"configProvider\":\"lua\",\"backend\":\"error\"}";
const HYPR_WIN_COL: [u8; 4] = [0x30, 0x60, 0x90, 0xFF];
const REAL_SHELL_DOCK_NAME_LEN: usize = 12; // "omarchy-dock"

fn hypr_file_mode(path: &Path) -> u32 {
    fs::metadata(path)
        .unwrap_or_else(|e| panic!("metadata {}: {e}", path.display()))
        .permissions()
        .mode()
        & 0o777
}

fn wait_adapter_event_client_count(log_path: &Path, min_count: usize) {
    let deadline = Instant::now() + T;
    loop {
        let log = fs::read_to_string(log_path).unwrap_or_default();
        let max_count = log
            .lines()
            .filter_map(|line| line.strip_prefix("event event_client count="))
            .filter_map(|value| value.trim().parse::<usize>().ok())
            .max()
            .unwrap_or(0);
        if max_count >= min_count {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for compat-hypr event client count >= {min_count}; log={log:?}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn try_hypr_raw_request(path: &Path, request: &str) -> Result<String, String> {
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
    let _ = stream.flush();
    let mut out = Vec::new();
    stream.read_to_end(&mut out).map_err(|e| e.to_string())?;
    String::from_utf8(out).map_err(|e| e.to_string())
}

fn hypr_raw_request(path: &Path, request: &str) -> String {
    try_hypr_raw_request(path, request)
        .unwrap_or_else(|e| panic!("hypr request to {} failed: {e}", path.display()))
}

struct HyprAdapterProc {
    proc: AppProc,
    socket_dir: PathBuf,
    request_socket: PathBuf,
    event_socket: PathBuf,
    log_path: PathBuf,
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
            .arg("--interval-ms")
            .arg("20")
            .arg("--log")
            .arg(&log_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(err_file))
            .spawn()
            .expect("spawn pikes-compat-hypr");
        let pid = child.id();
        let proc = AppProc {
            child,
            pid,
            log_path: log_path.clone(),
            out_path: err_path,
            reaped: false,
        };
        let socket_dir = runtime.join("hypr").join(signature);
        let request_socket = socket_dir.join(".socket.sock");
        let event_socket = socket_dir.join(".socket2.sock");
        let deadline = Instant::now() + T;
        loop {
            if request_socket.exists()
                && event_socket.exists()
                && UnixStream::connect(&event_socket).is_ok()
                && try_hypr_raw_request(&request_socket, "j/status").as_deref()
                    == Ok(HYPR_STATUS_JSON)
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "timeout waiting for compat-hypr sockets under {}; log={:?}",
                socket_dir.display(),
                proc.log_text()
            );
            thread::sleep(Duration::from_millis(5));
        }
        Self {
            proc,
            socket_dir,
            request_socket,
            event_socket,
            log_path,
        }
    }

    fn request(&self, request: &str) -> String {
        hypr_raw_request(&self.request_socket, request)
    }

    fn dispatch(&self, expression: &str) -> String {
        self.request(&format!("dispatch {expression}"))
    }

    fn assert_alive(&mut self, context: &str) {
        self.proc.assert_alive(context);
    }

    fn terminate(&mut self) {
        self.proc.terminate();
    }
}

struct HyprEvents {
    stream: UnixStream,
    buf: String,
    lines: Vec<String>,
    seen: Vec<String>,
}

impl HyprEvents {
    fn connect(path: &Path) -> Self {
        let stream = UnixStream::connect(path)
            .unwrap_or_else(|e| panic!("connect hypr event socket {}: {e}", path.display()));
        stream
            .set_nonblocking(true)
            .expect("nonblocking hypr event socket");
        Self {
            stream,
            buf: String::new(),
            lines: Vec::new(),
            seen: Vec::new(),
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
                        let line = self.buf[..pos].to_string();
                        self.buf.drain(..=pos);
                        self.seen.push(line.clone());
                        self.lines.push(line);
                    }
                }
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    }

    fn wait_line<F: FnMut(&str) -> bool>(&mut self, mut pred: F, what: &str) -> String {
        let deadline = Instant::now() + T;
        loop {
            self.pump();
            if let Some(pos) = self.lines.iter().position(|line| pred(line)) {
                return self.lines.remove(pos);
            }
            assert!(
                Instant::now() < deadline,
                "timeout waiting for hypr event {what}; pending={:?} seen={:?}",
                self.lines,
                self.seen
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn wait_exact(&mut self, expected: &str) {
        let expected_owned = expected.to_string();
        let got = self.wait_line(|line| line == expected_owned, expected);
        assert_eq!(got, expected);
    }
}

fn wait_hypr_request<F: FnMut(&str) -> bool>(
    adapter: &HyprAdapterProc,
    request: &str,
    mut pred: F,
    what: &str,
) -> String {
    let deadline = Instant::now() + T;
    loop {
        let response = adapter.request(request);
        if pred(&response) {
            return response;
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for compat-hypr {what}; response={response}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn wait_hypr_request_contains(
    adapter: &HyprAdapterProc,
    request: &str,
    needle: &str,
    what: &str,
) -> String {
    let needle_owned = needle.to_string();
    wait_hypr_request(
        adapter,
        request,
        |response| response.contains(&needle_owned),
        what,
    )
}

#[derive(Clone, Debug)]
struct CourtWindow {
    key: String,
    workspace: u32,
    visible: bool,
    focused: bool,
    id: u64,
    floating: bool,
    fullscreen: u8,
}

fn parse_court_windows(response: &str) -> Vec<CourtWindow> {
    let lines: Vec<&str> = response.lines().collect();
    assert_eq!(
        lines.first().copied(),
        Some("ok"),
        "state header: {response}"
    );
    let mut out = Vec::new();
    let mut index = 1usize;
    while index < lines.len() {
        let Some(value) = lines[index].strip_prefix("window=") else {
            index += 1;
            continue;
        };
        let fields: Vec<&str> = value.split(',').collect();
        assert_eq!(fields.len(), 10, "window fields: {value:?}");
        let meta = lines
            .get(index + 1)
            .and_then(|line| line.strip_prefix("window_meta="))
            .unwrap_or_else(|| panic!("window missing window_meta: {response}"));
        let meta_fields: Vec<&str> = meta.split(',').collect();
        assert_eq!(meta_fields.len(), 4, "window_meta fields: {meta:?}");
        assert_eq!(meta_fields[0], fields[0], "window_meta key mismatch");
        out.push(CourtWindow {
            key: fields[0].to_string(),
            workspace: fields[1].parse().expect("window workspace"),
            visible: fields[7] == "1",
            focused: fields[6] == "1",
            id: meta_fields[1].parse().expect("window meta id"),
            floating: meta_fields[2] == "1",
            fullscreen: meta_fields[3].parse().expect("fullscreen mode"),
        });
        index += 2;
    }
    out
}

fn omarchy_state_ignoring_shell_layers(response: &str) -> String {
    response
        .lines()
        .filter(|line| !line.starts_with("layers_mapped="))
        .collect::<Vec<_>>()
        .join("\n")
}

fn wait_court_windows<F: FnMut(&[CourtWindow]) -> bool>(
    sess: &SessionProc,
    mut pred: F,
    what: &str,
) -> (String, Vec<CourtWindow>) {
    let deadline = Instant::now() + T;
    loop {
        let response = sess.ctl("omarchy-state");
        assert!(
            response.starts_with("ok\n"),
            "omarchy-state failed: {response}"
        );
        let windows = parse_court_windows(&response);
        if pred(&windows) {
            return (response, windows);
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for authority state {what}; state={response}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn wait_shell_startup_reloads(sess: &SessionProc) -> BTreeMap<String, String> {
    // The unmodified shell's bar/dock sync-glass startup invokes the pinned
    // omarchy-restart-hyprctl. Those scripts can overlap, so the bounded
    // single-flight authority transaction accepts one and rejects the other as
    // busy; wait for a settled baseline of one initial install plus one or
    // more accepted reloads.
    let deadline = Instant::now() + T;
    let mut last_key: Option<(String, String)> = None;
    let mut stable_since: Option<Instant> = None;
    loop {
        let status = sess.status();
        let connected = status.get("adapter_connected").map(String::as_str) == Some("1");
        let idle = status.get("adapter_reload_pending").map(String::as_str) == Some("0");
        let rejected = status.get("adapter_installs_rejected").map(String::as_str) == Some("0");
        let installs = status
            .get("adapter_installs_ok")
            .and_then(|v| v.parse::<u64>().ok());
        let reloads = status
            .get("adapter_reloads_ok")
            .and_then(|v| v.parse::<u64>().ok());
        let generation = status
            .get("bindings_generation")
            .and_then(|v| v.parse::<u64>().ok());
        let consistent = connected
            && idle
            && rejected
            && installs.is_some_and(|n| n >= 2)
            && reloads.is_some_and(|r| r >= 1)
            && installs
                .zip(reloads)
                .is_some_and(|(installed, reloaded)| installed == reloaded + 1)
            && generation == installs;
        let key = (
            status
                .get("adapter_installs_ok")
                .cloned()
                .unwrap_or_default(),
            status
                .get("bindings_generation")
                .cloned()
                .unwrap_or_default(),
        );
        if consistent {
            if last_key.as_ref() == Some(&key) {
                if stable_since.is_some_and(|since| since.elapsed() >= Duration::from_millis(300)) {
                    return status;
                }
            } else {
                last_key = Some(key);
                stable_since = Some(Instant::now());
            }
        } else {
            last_key = None;
            stable_since = None;
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for shell startup reload baseline; status={status:?}");
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn wait_real_shell_base_hypr(
    sess: &SessionProc,
    shell: &mut AppProc,
    expected_layers: usize,
    timeout: Duration,
) -> (BTreeMap<String, String>, Vec<LayerLayoutEntry>) {
    let deadline = Instant::now() + timeout;
    let expected_text = expected_layers.to_string();
    loop {
        shell.assert_alive("unmodified Omarchy shell startup with Hyprland IPC");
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
        let layers_ok = status.get("layer_count") == Some(&expected_text)
            && status.get("layer_mapped") == Some(&expected_text)
            && status.get("layer_configured") == Some(&expected_text);
        let shortcuts_ok = status
            .get("global_shortcuts")
            .and_then(|value| value.parse::<usize>().ok())
            == Some(REAL_SHELL_GLOBAL_SHORTCUT_COUNT);
        if quiet
            && connections_ok
            && layers_ok
            && shortcuts_ok
            && parse_usable_area(&status).ok() == Some(REAL_SHELL_USABLE_AREA)
        {
            if let Ok(layout) = parse_layer_layout(&status) {
                // With HYPRLAND_INSTANCE_SIGNATURE set, the shell's boot intro
                // resolves after its startup-cover socket retries and moves the
                // notifications surface from Top to Overlay. Wait for that
                // settled base layout before asserting the exact layout, and
                // for the asynchronous Style hyprctl getoption refresh to apply
                // the authority gaps_out to the notification panel width.
                let (panel_w, panel_x) = expected_shell_panel_geometry(&status);
                let panel_settled = layout.len() == expected_layers
                    && layout.iter().any(|entry| {
                        entry.layer == 3
                            && entry.namespace_len == REAL_SHELL_PANEL_NAME_LEN
                            && entry.req_w == panel_w
                            && entry.x == panel_x
                    });
                if panel_settled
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
                "timeout waiting for unmodified Omarchy shell base layers with IPC; expected={expected_layers}; status={status:?}; log={:?}",
                shell.log_text()
            );
        }
        thread::sleep(Duration::from_millis(20));
    }
}

#[derive(Clone, Debug)]
struct RealShellIpcBaseInfo {
    bar: LayerLayoutEntry,
    bottom: LayerLayoutEntry,
    background: LayerLayoutEntry,
    panel: LayerLayoutEntry,
    dock: LayerLayoutEntry,
}

fn assert_base_layers_with_ipc(
    layout: &[LayerLayoutEntry],
    status: &BTreeMap<String, String>,
    what: &str,
) -> RealShellIpcBaseInfo {
    assert_eq!(
        layout.len(),
        5,
        "{what}: expected 4 base layers plus the dock layer: {layout:?}"
    );
    for entry in layout {
        assert_base_layer_common(entry, what);
    }
    let orders: BTreeSet<u64> = layout.iter().map(|entry| entry.order).collect();
    assert_eq!(
        orders.len(),
        layout.len(),
        "{what}: duplicate layer insertion orders in {layout:?}"
    );

    let bar = find_unique_layer(layout, 2, REAL_SHELL_BAR_NAME_LEN, what).clone();
    assert_eq!(bar.order, 0, "{what}: bar order");
    assert_eq!(
        bar.anchors, REAL_SHELL_ANCHOR_TOP_SIDES,
        "{what}: bar anchors"
    );
    assert_eq!((bar.req_w, bar.req_h), (0, REAL_SHELL_BAR_HEIGHT));
    assert_eq!(bar.exclusive_zone, REAL_SHELL_BAR_ZONE);
    assert_eq!(
        (
            bar.margin_top,
            bar.margin_right,
            bar.margin_bottom,
            bar.margin_left
        ),
        (0, 0, 0, 0)
    );
    assert_eq!(bar.keyboard, 0);
    assert_eq!((bar.x, bar.y), (0, 0));
    assert_eq!(
        (bar.width, bar.height),
        (OUTPUT_WIDTH, REAL_SHELL_BAR_HEIGHT)
    );

    let bottom = find_unique_layer(layout, 1, REAL_SHELL_BOTTOM_NAME_LEN, what).clone();
    assert_eq!(bottom.order, 1, "{what}: bottom order");
    assert_eq!(
        bottom.anchors, REAL_SHELL_ANCHOR_TOP_SIDES,
        "{what}: bottom anchors"
    );
    assert_eq!((bottom.req_w, bottom.req_h), (0, REAL_SHELL_BOTTOM_HEIGHT));
    assert_eq!(bottom.exclusive_zone, -1);
    assert_eq!(
        (
            bottom.margin_top,
            bottom.margin_right,
            bottom.margin_bottom,
            bottom.margin_left
        ),
        (0, 0, 0, 0)
    );
    assert_eq!(bottom.keyboard, 0);
    assert_eq!((bottom.x, bottom.y), (0, 0));
    assert_eq!(
        (bottom.width, bottom.height),
        (OUTPUT_WIDTH, REAL_SHELL_BOTTOM_HEIGHT)
    );

    let background = find_unique_layer(layout, 0, REAL_SHELL_BACKGROUND_NAME_LEN, what).clone();
    assert_eq!(background.order, 2, "{what}: background order");
    assert_eq!(background.anchors, REAL_SHELL_ANCHOR_ALL);
    assert_eq!((background.req_w, background.req_h), (0, 0));
    assert_eq!(background.exclusive_zone, -1);
    assert_eq!(
        (
            background.margin_top,
            background.margin_right,
            background.margin_bottom,
            background.margin_left
        ),
        (0, 0, 0, 0)
    );
    assert_eq!(background.keyboard, 0);
    assert_eq!((background.x, background.y), (0, 0));
    assert_eq!(
        (background.width, background.height),
        (OUTPUT_WIDTH, OUTPUT_HEIGHT)
    );

    let (panel_w, panel_x) = expected_shell_panel_geometry(status);
    let panel = find_unique_layer(layout, 3, REAL_SHELL_PANEL_NAME_LEN, what).clone();
    assert!(
        panel.order > background.order,
        "{what}: panel order {} must follow initial base layers",
        panel.order
    );
    assert_eq!(panel.anchors, REAL_SHELL_ANCHOR_PANEL);
    assert_eq!((panel.req_w, panel.req_h), (panel_w, 0));
    assert_eq!(panel.exclusive_zone, -1);
    assert_eq!(
        (
            panel.margin_top,
            panel.margin_right,
            panel.margin_bottom,
            panel.margin_left
        ),
        (0, 0, 0, 0)
    );
    assert_eq!(panel.keyboard, 0);
    assert_eq!((panel.x, panel.y), (panel_x, 0));
    assert_eq!((panel.width, panel.height), (panel_w, OUTPUT_HEIGHT));

    let dock = find_unique_layer(layout, 2, REAL_SHELL_DOCK_NAME_LEN, what).clone();
    assert!(
        dock.order > background.order,
        "{what}: dock order {} must follow initial base layers",
        dock.order
    );
    assert_ne!(
        panel.order, dock.order,
        "{what}: panel and dock must occupy distinct top-layer insertion slots"
    );
    assert_eq!(dock.anchors, 2 | 4 | 8, "{what}: dock anchors");
    assert_eq!(
        (dock.req_w, dock.req_h),
        (0, 207),
        "{what}: dock request size"
    );
    assert_eq!(dock.exclusive_zone, 0, "{what}: dock exclusive zone");
    assert_eq!(
        (
            dock.margin_top,
            dock.margin_right,
            dock.margin_bottom,
            dock.margin_left
        ),
        (0, 0, 0, 0),
        "{what}: dock margins"
    );
    assert_eq!(dock.keyboard, 0, "{what}: dock keyboard interactivity");
    assert_eq!((dock.x, dock.y), (0, 33), "{what}: dock position");
    assert_eq!(
        (dock.width, dock.height),
        (OUTPUT_WIDTH, 207),
        "{what}: dock geometry"
    );

    RealShellIpcBaseInfo {
        bar,
        bottom,
        background,
        panel,
        dock,
    }
}

fn scene_kind_for_layer(layer: u32) -> &'static str {
    match layer {
        0 => "background",
        1 => "bottom",
        2 => "top",
        _ => "overlay",
    }
}

fn expected_ipc_base_scene(base: &RealShellIpcBaseInfo) -> Vec<RealSceneLayer> {
    // Pikes stacks by layer, then authority insertion order within a layer.
    // The notifications panel moves Top -> Overlay once the boot intro ends,
    // and the async panel/dock insertion slots can be either 3 or 4.
    let mut entries: Vec<(u32, u64, RealSceneLayer)> = vec![
        (
            base.background.layer,
            base.background.order,
            RealSceneLayer {
                stack_index: 0,
                surface: base.background.key(),
                kind: scene_kind_for_layer(base.background.layer).to_string(),
                x: 0,
                y: 0,
                tile_w: u64::from(OUTPUT_WIDTH),
                tile_h: u64::from(OUTPUT_HEIGHT),
                src_w: u64::from(OUTPUT_WIDTH),
                src_h: u64::from(OUTPUT_HEIGHT),
            },
        ),
        (
            base.bottom.layer,
            base.bottom.order,
            RealSceneLayer {
                stack_index: 0,
                surface: base.bottom.key(),
                kind: scene_kind_for_layer(base.bottom.layer).to_string(),
                x: 0,
                y: 0,
                tile_w: u64::from(OUTPUT_WIDTH),
                tile_h: u64::from(REAL_SHELL_BOTTOM_HEIGHT),
                src_w: u64::from(OUTPUT_WIDTH),
                src_h: u64::from(REAL_SHELL_BOTTOM_HEIGHT),
            },
        ),
        (
            base.bar.layer,
            base.bar.order,
            RealSceneLayer {
                stack_index: 0,
                surface: base.bar.key(),
                kind: scene_kind_for_layer(base.bar.layer).to_string(),
                x: 0,
                y: 0,
                tile_w: u64::from(OUTPUT_WIDTH),
                tile_h: u64::from(REAL_SHELL_BAR_HEIGHT),
                src_w: u64::from(OUTPUT_WIDTH),
                src_h: u64::from(REAL_SHELL_BAR_HEIGHT),
            },
        ),
        (
            base.panel.layer,
            base.panel.order,
            RealSceneLayer {
                stack_index: 0,
                surface: base.panel.key(),
                kind: scene_kind_for_layer(base.panel.layer).to_string(),
                x: i64::from(base.panel.x),
                y: 0,
                tile_w: u64::from(base.panel.req_w),
                tile_h: u64::from(OUTPUT_HEIGHT),
                src_w: u64::from(base.panel.req_w),
                src_h: u64::from(OUTPUT_HEIGHT),
            },
        ),
        (
            base.dock.layer,
            base.dock.order,
            RealSceneLayer {
                stack_index: 0,
                surface: base.dock.key(),
                kind: scene_kind_for_layer(base.dock.layer).to_string(),
                x: 0,
                y: 33,
                tile_w: u64::from(OUTPUT_WIDTH),
                tile_h: 207,
                src_w: u64::from(OUTPUT_WIDTH),
                src_h: 207,
            },
        ),
    ];
    entries.sort_by_key(|(layer, order, _)| (*layer, *order));
    entries
        .into_iter()
        .enumerate()
        .map(|(index, (_, _, mut layer))| {
            layer.stack_index = index as u64;
            layer
        })
        .collect()
}

fn wait_menu_open_hypr(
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
    let expected_layers = base_layout.len() + 1;
    let expected_text = expected_layers.to_string();
    let max_base_order = base_layout
        .iter()
        .map(|entry| entry.order)
        .max()
        .unwrap_or(0);
    loop {
        shell.assert_alive("unmodified Omarchy menu open with Hyprland IPC");
        let status = sess.status();
        let quiet = status.get("phase").is_some_and(|v| v == "running")
            && status.get("restoring").is_some_and(|v| v == "0")
            && status.get("in_flight").is_some_and(|v| v == "0")
            && status.get("pending_callbacks").is_some_and(|v| v == "0");
        let connections_ok = status.get("active_connections") == Some(&"1".to_string())
            && status.get("active_connection_ids") == Some(&"1".to_string());
        let layers_ok = status.get("layer_count") == Some(&expected_text)
            && status.get("layer_mapped") == Some(&expected_text)
            && status.get("layer_configured") == Some(&expected_text);
        if quiet
            && connections_ok
            && layers_ok
            && parse_usable_area(&status).ok() == Some(REAL_SHELL_USABLE_AREA)
        {
            if let Ok(layout) = parse_layer_layout(&status) {
                if layout.len() == expected_layers {
                    let base_present = base_layout
                        .iter()
                        .all(|base_entry| layout.contains(base_entry));
                    let extras: Vec<&LayerLayoutEntry> = layout
                        .iter()
                        .filter(|entry| !base_layout.contains(entry))
                        .collect();
                    if base_present && extras.len() == 1 {
                        let overlay = (*extras[0]).clone();
                        if menu_overlay_fields_ok(&overlay) && overlay.order > max_base_order {
                            return (status, layout.clone(), overlay);
                        }
                    }
                }
            }
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for unmodified Omarchy menu overlay with IPC; status={status:?}; log={:?}",
                shell.log_text()
            );
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn wait_menu_hidden_hypr(
    sess: &SessionProc,
    shell: &mut AppProc,
    base_layout: &[LayerLayoutEntry],
    timeout: Duration,
) -> BTreeMap<String, String> {
    let deadline = Instant::now() + timeout;
    let expected_text = base_layout.len().to_string();
    loop {
        shell.assert_alive("unmodified Omarchy menu hide with Hyprland IPC");
        let status = sess.status();
        let quiet = status.get("phase").is_some_and(|v| v == "running")
            && status.get("restoring").is_some_and(|v| v == "0")
            && status.get("in_flight").is_some_and(|v| v == "0")
            && status.get("pending_callbacks").is_some_and(|v| v == "0");
        let connections_ok = status.get("active_connections") == Some(&"1".to_string())
            && status.get("active_connection_ids") == Some(&"1".to_string());
        let layers_ok = status.get("layer_count") == Some(&expected_text)
            && status.get("layer_mapped") == Some(&expected_text)
            && status.get("layer_configured") == Some(&expected_text);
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
                "timeout waiting for unmodified Omarchy menu to hide with IPC; status={status:?}; log={:?}",
                shell.log_text()
            );
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn align_away_from_minute_rollover() {
    let sec = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        % 60;
    if sec >= 50 {
        thread::sleep(Duration::from_secs(61 - sec));
    }
}

#[ignore = "run via ./lab/run omarchy-court (requires quickshell 0.3.2, the pinned unmodified Omarchy shell tree and the pikes-compat-hypr binary in the lab image)"]
#[test]
fn unmodified_omarchy_shell_consumes_external_hyprland_ipc_adapter() {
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

    let mut adapter = HyprAdapterProc::spawn(&sess, HYPR_SIGNATURE);
    let adapter_pid = adapter.proc.pid;
    assert_eq!(adapter.request("j/status"), HYPR_STATUS_JSON);
    let initial_monitors = adapter.request("j/monitors");
    assert!(initial_monitors.starts_with('[') && initial_monitors.ends_with(']'));
    assert!(initial_monitors.contains("\"name\":\"HEADLESS-1\""));
    assert!(initial_monitors.contains("\"width\":320,\"height\":240"));
    assert!(initial_monitors.contains("\"focused\":true"));
    assert!(initial_monitors.contains("\"locked\":false,\"lockPhase\":\"unlocked\""));
    assert!(initial_monitors.contains(
        "\"activeWorkspace\":{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\"}"
    ));
    assert!(initial_monitors.contains("\"reserved\":[0,0,0,0]"));
    let initial_workspaces = adapter.request("j/workspaces");
    assert!(initial_workspaces.starts_with('[') && initial_workspaces.ends_with(']'));
    assert!(initial_workspaces
        .contains("{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\""));
    assert!(initial_workspaces.contains("\"windows\":0"));
    assert_eq!(adapter.request("j/clients"), "[]");
    assert_eq!(hypr_file_mode(&adapter.socket_dir), 0o700);
    assert_eq!(
        hypr_file_mode(adapter.socket_dir.parent().expect("hypr dir")),
        0o700
    );
    assert_eq!(hypr_file_mode(&adapter.request_socket), 0o600);
    assert_eq!(hypr_file_mode(&adapter.event_socket), 0o600);
    let mut events = HyprEvents::connect(&adapter.event_socket);
    wait_adapter_event_client_count(&adapter.log_path, 1);

    let (mut shell, ctx) = spawn_real_omarchy_shell_with_signature(&sess, Some(HYPR_SIGNATURE));
    let (initial_status, initial_layout) =
        wait_real_shell_base_hypr(&sess, &mut shell, 5, STEP_BOUND);
    shell.assert_alive("initial unmodified Omarchy shell with Hyprland IPC");
    let shell_pid = shell.pid;
    let initial_accepted = initial_status["accepted_connections"].clone();
    let initial_active = initial_status["active_connections"].clone();
    let initial_ids = initial_status["active_connection_ids"].clone();
    assert_eq!(initial_active, "1");
    assert_eq!(initial_ids, "1");
    assert_eq!(
        parse_usable_area(&initial_status).unwrap(),
        REAL_SHELL_USABLE_AREA
    );
    let base_info =
        assert_base_layers_with_ipc(&initial_layout, &initial_status, "initial IPC shell");
    let layers_raw = wait_hypr_request_contains(
        &adapter,
        "j/layers",
        &format!("\"pid\":{}", shell_pid),
        "real shell layer pid",
    );
    assert!(
        layers_raw.contains(&format!("\"pid\":{}", shell_pid)),
        "real shell layers must report the verified Quickshell pid: {layers_raw}"
    );
    let initial_orders: Vec<u64> = {
        let mut orders: Vec<u64> = initial_layout.iter().map(|entry| entry.order).collect();
        orders.sort_unstable();
        orders
    };
    assert_eq!(
        initial_orders,
        vec![0, 1, 2, 3, 4],
        "initial IPC shell layer insertion orders"
    );

    let base_layer_count = initial_layout.len();
    let expected_base_scene = expected_ipc_base_scene(&base_info);
    let initial_scene = wait_real_scene_layers(
        &sess,
        |layers| layers == expected_base_scene.as_slice(),
        STEP_BOUND,
        "initial layer stack with Hyprland IPC",
    );
    assert_eq!(initial_scene, expected_base_scene);
    events.wait_exact("configreloaded>>");

    // The adapter's monitor reserved area tracks the shell's exclusive zone.
    let monitors_after_shell = wait_hypr_request_contains(
        &adapter,
        "j/monitors",
        "\"reserved\":[0,26,0,0]",
        "shell-exclusive monitor reserved area",
    );
    assert!(monitors_after_shell.contains(
        "\"activeWorkspace\":{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\"}"
    ));
    assert_eq!(adapter.request("j/clients"), "[]");

    let ping_reply = qs_ipc_ok(&ctx, &["shell", "ping"], "shell ping with IPC");
    assert_eq!(ping_reply.stdout.trim(), "ok", "shell ping output");
    let plugins_reply = qs_ipc_ok(
        &ctx,
        &["shell", "listPlugins"],
        "shell listPlugins with IPC",
    );
    let plugins_value = pikes::core::control::parse_json(&plugins_reply.stdout, 64 * 1024)
        .expect("parse real shell listPlugins JSON");
    let plugin_entries = plugins_value
        .as_array()
        .expect("real shell listPlugins JSON array");
    assert!(
        plugin_entries.len() > 20,
        "expected >20 plugins, got {}",
        plugin_entries.len()
    );
    let bar_plugin = plugin_entries
        .iter()
        .find(|plugin| plugin.field("id").and_then(JsonValue::as_str) == Some("omarchy.bar"))
        .expect("omarchy.bar plugin present");
    assert_eq!(
        bar_plugin.field("enabled").and_then(JsonValue::as_bool),
        Some(true)
    );
    assert_eq!(
        bar_plugin.field("active").and_then(JsonValue::as_bool),
        Some(true)
    );
    let plugin_count = plugin_entries.len();

    align_away_from_minute_rollover();
    let (_, initial_pixels) = wait_real_shell_base_render(
        &sess,
        &ctx,
        &shell,
        &empty,
        "initial real-shell render with Hyprland IPC",
    );
    let initial_stats = real_shell_pixel_stats(&initial_pixels);
    assert_real_shell_render(
        &initial_pixels,
        &empty,
        &initial_stats,
        true,
        "initial unmodified Omarchy shell with Hyprland IPC",
    );

    assert_eq!(
        adapter.dispatch("o.workspaces.focus(2, \"HEADLESS-1\")"),
        "ok"
    );
    sess.wait_status(
        |s| s.get("workspace").is_some_and(|v| v == "2"),
        T,
        "authority workspace 2 via shell IPC dispatch",
    );
    events.wait_exact("createworkspacev2>>2,2");
    events.wait_exact("focusedmon>>HEADLESS-1,2");
    events.wait_exact("workspacev2>>2,2");
    let monitors_2 = wait_hypr_request_contains(
        &adapter,
        "j/monitors",
        "\"activeWorkspace\":{\"address\":\"2\",\"id\":2,\"type\":\"normal\",\"name\":\"2\"}",
        "monitor workspace 2",
    );
    assert!(monitors_2.contains("\"reserved\":[0,26,0,0]"));
    let workspaces_2 = wait_hypr_request_contains(
        &adapter,
        "j/workspaces",
        "{\"address\":\"2\",\"id\":2,\"type\":\"normal\",\"name\":\"2\"",
        "workspace 2 list",
    );
    assert!(workspaces_2.contains("\"windows\":0"));
    assert!(
        !workspaces_2.contains("{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\"")
    );
    let (_, ws2_pixels) = wait_stable_output_with_header(
        &sess,
        1,
        STEP_BOUND,
        |pixels| {
            let stats = real_shell_pixel_stats(pixels);
            stats.bar_band_hash != initial_stats.bar_band_hash
                && stats.bar_non_bg >= REAL_SHELL_MIN_BAR_PIXELS
        },
        "shell bar reaction to workspace 2 IPC",
    );
    let ws2_stats = real_shell_pixel_stats(&ws2_pixels);
    assert_real_shell_render(
        &ws2_pixels,
        &empty,
        &ws2_stats,
        true,
        "workspace 2 shell render with IPC",
    );
    assert_ne!(ws2_stats.bar_band_hash, initial_stats.bar_band_hash);
    assert_ne!(ws2_stats.hash, initial_stats.hash);
    shell.assert_alive("shell workspace 2 reaction");

    assert_eq!(
        adapter.dispatch("hl.dsp.focus({ workspace = \"1\" })"),
        "ok"
    );
    sess.wait_status(
        |s| s.get("workspace").is_some_and(|v| v == "1"),
        T,
        "authority workspace 1 via shell IPC dispatch",
    );
    events.wait_exact("focusedmon>>HEADLESS-1,1");
    events.wait_exact("workspacev2>>1,1");
    events.wait_exact("destroyworkspacev2>>2,2");
    wait_hypr_request_contains(
        &adapter,
        "j/monitors",
        "\"activeWorkspace\":{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\"}",
        "monitor back to workspace 1",
    );
    wait_hypr_request(
        &adapter,
        "j/workspaces",
        |response| !response.contains("\"id\":2,"),
        "workspace 2 removed after return to 1",
    );
    let (_, baseline_return_pixels) = wait_output_byte_exact(
        &sess,
        1,
        STEP_BOUND,
        &initial_pixels,
        "shell output byte-exact return to initial baseline",
    );
    assert_eq!(baseline_return_pixels, initial_pixels);
    assert_eq!(
        real_shell_pixel_stats(&baseline_return_pixels).hash,
        initial_stats.hash
    );

    // Window/client/events through the unmodified shell and adapter.
    let mut client =
        WmFixtureClient::connect(&sess.socket_path, true).expect("connect window fixture");
    client.set_title("pikes-hypr-title");
    client.set_app_id("pikes.hypr");
    client
        .commit_solid(HYPR_WIN_COL, 320, 240, T)
        .expect("commit window fixture");
    let (_, win_layout) = wait_wm(
        &sess,
        |entries| entries.len() == 1 && entries[0].visible && entries[0].focused,
        "one visible focused fixture window with shell IPC",
    );
    assert_eq!(win_layout[0].workspace, 1);
    assert_eq!((win_layout[0].x, win_layout[0].y), (0, 26));
    assert_eq!((win_layout[0].tile_w, win_layout[0].tile_h), (320, 214));
    assert_eq!((win_layout[0].src_w, win_layout[0].src_h), (320, 240));
    assert_eq!(
        (win_layout[0].configured_w, win_layout[0].configured_h),
        (320, 214)
    );
    assert!(win_layout[0].configured_active);
    let (_, win_meta) = wait_court_windows(
        &sess,
        |windows| windows.len() == 1 && windows[0].visible && windows[0].workspace == 1,
        "one metadata window on workspace 1",
    );
    let win_id = win_meta[0].id;
    let win_key = win_meta[0].key.clone();
    assert!(win_id > 0);
    let addr = format!("0x{win_id:x}");
    assert_eq!(win_layout[0].key(), win_key);
    events.wait_exact(&format!("openwindow>>{addr},1,pikes.hypr,pikes-hypr-title"));
    events.wait_exact(&format!("activewindowv2>>{addr}"));
    let clients = wait_hypr_request_contains(
        &adapter,
        "j/clients",
        &format!("\"address\":\"{addr}\""),
        "adapter fixture client",
    );
    assert!(clients.contains("\"title\":\"pikes-hypr-title\""));
    assert!(clients.contains("\"class\":\"pikes.hypr\""));
    assert!(clients
        .contains("\"workspace\":{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\"}"));
    assert!(clients.contains(&format!("\"stableId\":\"{win_id}\"")));
    let workspaces_win = wait_hypr_request_contains(
        &adapter,
        "j/workspaces",
        "\"windows\":1",
        "workspace 1 occupied",
    );
    assert!(
        workspaces_win.contains("{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\"")
    );
    let (_, win_pixels) = wait_stable_output_with_header(
        &sess,
        1,
        STEP_BOUND,
        |pixels| pixels != initial_pixels.as_slice() && render_with_bar_ok(pixels, &empty),
        "shell renders fixture window",
    );
    let win_stats = real_shell_pixel_stats(&win_pixels);
    assert_real_shell_render(
        &win_pixels,
        &empty,
        &win_stats,
        true,
        "fixture window shell render",
    );
    assert_ne!(win_stats.hash, initial_stats.hash);
    let win_diff_pixels = initial_pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(win_pixels.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a != b)
        .count();
    let win_bar_changed = win_stats.bar_band_hash != initial_stats.bar_band_hash;
    let win_color_pixels = win_pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| **pixel == HYPR_WIN_COL)
        .count();
    assert_eq!(
        win_diff_pixels,
        (OUTPUT_WIDTH * 214) as usize,
        "fixture window must replace exactly the tiled usable-area pixels"
    );
    assert_eq!(
        win_color_pixels,
        (OUTPUT_WIDTH * 214) as usize,
        "fixture window's solid pixels must fill the tiled usable area"
    );

    assert_eq!(
        adapter.dispatch(&format!("hl.dsp.focus({{ window = \"address:{addr}\" }})")),
        "ok"
    );
    let (_, focused_meta) = wait_court_windows(
        &sess,
        |windows| windows.len() == 1 && windows[0].id == win_id && windows[0].focused,
        "fixture window focused via adapter",
    );
    assert_eq!(focused_meta[0].id, win_id);
    let noop_state = omarchy_state_ignoring_shell_layers(&sess.ctl("omarchy-state"));
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.set_prop({{ prop = \"no_anim\", value = \"1\", window = \"address:{addr}\" }})"
        )),
        "ok"
    );
    assert_eq!(
        omarchy_state_ignoring_shell_layers(&sess.ctl("omarchy-state")),
        noop_state
    );

    // Move window to workspace 2 following it.
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.move({{ workspace = \"2\", follow = true, window = \"address:{addr}\" }})"
        )),
        "ok"
    );
    sess.wait_status(
        |s| s.get("workspace").is_some_and(|v| v == "2"),
        T,
        "authority workspace 2 after follow move",
    );
    events.wait_exact("createworkspacev2>>2,2");
    events.wait_exact("focusedmon>>HEADLESS-1,2");
    events.wait_exact("workspacev2>>2,2");
    events.wait_exact(&format!("movewindowv2>>{addr},2,2"));
    events.wait_exact("destroyworkspacev2>>1,1");
    let (_, moved_meta) = wait_court_windows(
        &sess,
        |windows| windows.len() == 1 && windows[0].workspace == 2 && windows[0].visible,
        "window follows to workspace 2",
    );
    assert_eq!(moved_meta[0].id, win_id);
    let clients_2 = wait_hypr_request_contains(
        &adapter,
        "j/clients",
        "\"workspace\":{\"address\":\"2\",\"id\":2,\"type\":\"normal\",\"name\":\"2\"}",
        "client workspace 2",
    );
    assert!(clients_2.contains(&format!("\"address\":\"{addr}\"")));
    let workspaces_moved = wait_hypr_request_contains(
        &adapter,
        "j/workspaces",
        "{\"address\":\"2\",\"id\":2,\"type\":\"normal\",\"name\":\"2\"",
        "workspace 2 occupied",
    );
    assert!(workspaces_moved.contains("\"windows\":1"));
    assert!(!workspaces_moved
        .contains("{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\""));
    let (_, moved_pixels) = wait_stable_output_with_header(
        &sess,
        1,
        STEP_BOUND,
        |pixels| pixels != win_pixels.as_slice() && render_with_bar_ok(pixels, &empty),
        "shell output after window follow move",
    );
    let moved_stats = real_shell_pixel_stats(&moved_pixels);
    assert_real_shell_render(
        &moved_pixels,
        &empty,
        &moved_stats,
        true,
        "moved window shell render",
    );
    assert_ne!(moved_stats.hash, win_stats.hash);

    // Move back to workspace 1 without following: active stays 2 and window hides.
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.move({{ workspace = \"1\", follow = false, window = \"address:{addr}\" }})"
        )),
        "ok"
    );
    sess.wait_status(
        |s| s.get("workspace").is_some_and(|v| v == "2"),
        T,
        "authority stays workspace 2 after nofollow move",
    );
    events.wait_exact("createworkspacev2>>1,1");
    events.wait_exact(&format!("movewindowv2>>{addr},1,1"));
    let (_, back_meta) = wait_court_windows(
        &sess,
        |windows| {
            windows.len() == 1
                && windows[0].workspace == 1
                && !windows[0].visible
                && windows[0].id == win_id
        },
        "window moved back to workspace 1 hidden",
    );
    assert_eq!(back_meta[0].workspace, 1);
    let workspaces_back = wait_hypr_request_contains(
        &adapter,
        "j/workspaces",
        "{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\"",
        "workspace 1 occupied while active 2",
    );
    assert!(
        workspaces_back.contains("{\"address\":\"2\",\"id\":2,\"type\":\"normal\",\"name\":\"2\"")
    );
    assert!(workspaces_back.contains("\"windows\":1"));

    assert_eq!(
        adapter.dispatch("hl.dsp.focus({ workspace = \"1\" })"),
        "ok"
    );
    sess.wait_status(
        |s| s.get("workspace").is_some_and(|v| v == "1"),
        T,
        "authority workspace 1 after focus dispatch",
    );
    events.wait_exact("focusedmon>>HEADLESS-1,1");
    events.wait_exact("workspacev2>>1,1");
    wait_court_windows(
        &sess,
        |windows| windows.len() == 1 && windows[0].workspace == 1 && windows[0].visible,
        "window visible again on workspace 1",
    );

    // Floating, fullscreen toggles and closed request delivery.
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.float({{ action = \"toggle\", window = \"address:{addr}\" }})"
        )),
        "ok"
    );
    wait_court_windows(
        &sess,
        |windows| windows.len() == 1 && windows[0].floating && windows[0].fullscreen == 0,
        "fixture window floating",
    );
    events.wait_exact(&format!("changefloatingmode>>{addr},1"));
    let floating_state = omarchy_state_ignoring_shell_layers(&sess.ctl("omarchy-state"));
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.float({{ action = \"off\", window = \"address:{addr}\" }})"
        )),
        "ok"
    );
    wait_court_windows(
        &sess,
        |windows| windows.len() == 1 && !windows[0].floating,
        "fixture window tiled again",
    );
    events.wait_exact(&format!("changefloatingmode>>{addr},0"));
    assert_ne!(
        omarchy_state_ignoring_shell_layers(&sess.ctl("omarchy-state")),
        floating_state
    );

    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.fullscreen({{ mode = \"fullscreen\", window = \"address:{addr}\" }})"
        )),
        "ok"
    );
    wait_court_windows(
        &sess,
        |windows| windows.len() == 1 && windows[0].fullscreen == 2,
        "fixture window fullscreen",
    );
    events.wait_exact("fullscreen>>1");
    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.fullscreen({{ mode = \"fullscreen\", window = \"address:{addr}\" }})"
        )),
        "ok"
    );
    wait_court_windows(
        &sess,
        |windows| windows.len() == 1 && windows[0].fullscreen == 0,
        "fixture window leaves fullscreen",
    );
    events.wait_exact("fullscreen>>0");

    // The shell consumes fullscreen-off asynchronously: its 100 ms event
    // debounce, IPC refresh and 250 ms settle timer remap the notifications
    // surface afterwards. Wait for the authority shell state to settle before
    // taking the refusal baseline so a queued shell remap cannot look like a
    // refusal side effect.
    let mut settled_state = String::new();
    let mut stable_since = Instant::now();
    let mut observed = false;
    wait_until(
        || {
            let state = omarchy_state_ignoring_shell_layers(&sess.ctl("omarchy-state"));
            if !observed || state != settled_state {
                settled_state = state;
                stable_since = Instant::now();
                observed = true;
                return false;
            }
            stable_since.elapsed() >= Duration::from_millis(600)
        },
        STEP_BOUND,
        "shell fullscreen-off remap settled before refusal baseline",
    )
    .expect("shell state stability after fullscreen-off");
    let baseline_before_refusal = settled_state.clone();
    for expression in [
        // D313 accepts the closed placement option subset; effect keys
        // outside that subset remain refused by the typed dispatch parser.
        "hl.dsp.exec_cmd(\"touch /tmp/pikes-hypr-ipc-court-pwned\", { opacity = \"1 1\" })"
            .to_string(),
        "hl.dsp.focus({ workspace = \"special:scratchpad\" })".to_string(),
        "hl.dsp.focus({ window = \"address:0xdeadbeef\" })".to_string(),
        "hl.dsp.focus({\nworkspace = \"2\"\n})".to_string(),
    ] {
        let response = adapter.dispatch(&expression);
        assert!(
            response != "ok" && !response.starts_with("ok"),
            "dispatch {expression:?} must be refused, got {response:?}"
        );
        assert!(response.len() <= 160 && !response.contains('\n'));
    }
    assert!(!Path::new("/tmp/pikes-hypr-ipc-court-pwned").exists());
    assert_eq!(
        omarchy_state_ignoring_shell_layers(&sess.ctl("omarchy-state")),
        baseline_before_refusal
    );
    shell.assert_alive("refused dispatch");

    assert_eq!(
        adapter.dispatch(&format!(
            "hl.dsp.window.close({{ window = \"address:{addr}\" }})"
        )),
        "ok"
    );
    client.wait_close(T).expect("fixture receives xdg close");
    assert_eq!(client.close_count(), 1);
    client.destroy_surface().expect("destroy fixture surface");
    wait_court_windows(
        &sess,
        |windows| windows.is_empty(),
        "fixture window removed after destroy",
    );
    events.wait_exact(&format!("closewindow>>{addr}"));
    wait_hypr_request(
        &adapter,
        "j/clients",
        |response| response == "[]",
        "adapter clients empty after close",
    );
    wait_hypr_request(
        &adapter,
        "j/workspaces",
        |response| {
            response.contains("{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\"")
                && response.contains("\"windows\":0")
        },
        "workspace 1 empty after close",
    );
    drop(client);
    sess.wait_status(
        |s| {
            s.get("active_connections").is_some_and(|v| v == "1")
                && s.get("active_connection_ids").is_some_and(|v| v == "1")
        },
        T,
        "fixture connection closed",
    );

    // The fullscreen toggle made the shell's notifications surface step aside
    // and remap, so re-read the settled base layout before the menu/recovery
    // stages and compare against this current exact base.
    let (post_window_status, post_window_layout) =
        wait_real_shell_base_hypr(&sess, &mut shell, 5, STEP_BOUND);
    let post_window_layout_text = post_window_status["layer_layout"].clone();
    let post_window_base = assert_base_layers_with_ipc(
        &post_window_layout,
        &post_window_status,
        "post-window IPC shell",
    );
    let post_window_scene_expected = expected_ipc_base_scene(&post_window_base);
    let post_window_scene = wait_real_scene_layers(
        &sess,
        |layers| layers == post_window_scene_expected.as_slice(),
        STEP_BOUND,
        "post-window base layer stack with Hyprland IPC",
    );
    assert_eq!(post_window_scene, post_window_scene_expected);
    let (_, post_window_pixels) = wait_stable_output_with_header(
        &sess,
        1,
        STEP_BOUND,
        |pixels| render_with_bar_ok(pixels, &empty),
        "post-window base render with Hyprland IPC",
    );
    let post_window_stats = real_shell_pixel_stats(&post_window_pixels);
    assert_real_shell_render(
        &post_window_pixels,
        &empty,
        &post_window_stats,
        true,
        "post-window base shell render with Hyprland IPC",
    );

    // Menu overlay with IPC enabled.
    let _menu_open = qs_ipc_ok(
        &ctx,
        &["shell", "toggle", "omarchy.menu", "{\"menu\":\"root\"}"],
        "open omarchy.menu with IPC",
    );
    let (open_status, open_layout, open_overlay) =
        wait_menu_open_hypr(&sess, &mut shell, &post_window_layout, STEP_BOUND);
    assert_eq!(
        open_status["layer_count"],
        (base_layer_count + 1).to_string()
    );
    assert_menu_overlay_entry(&open_overlay, "menu overlay with Hyprland IPC");
    let expected_overlay_scene = {
        let mut layers = post_window_scene.clone();
        layers.push(RealSceneLayer {
            stack_index: base_layer_count as u64,
            surface: open_overlay.key(),
            kind: "overlay".to_string(),
            x: 0,
            y: 0,
            tile_w: u64::from(OUTPUT_WIDTH),
            tile_h: u64::from(OUTPUT_HEIGHT),
            src_w: u64::from(OUTPUT_WIDTH),
            src_h: u64::from(OUTPUT_HEIGHT),
        });
        layers
    };
    let open_scene = wait_real_scene_layers(
        &sess,
        |layers| layers == expected_overlay_scene.as_slice(),
        STEP_BOUND,
        "menu overlay scene with Hyprland IPC",
    );
    assert_eq!(open_scene, expected_overlay_scene);
    let (_, open_pixels) = wait_stable_output_with_header(
        &sess,
        1,
        STEP_BOUND,
        |pixels| menu_overlay_render_ok(pixels, &empty, initial_stats.non_bg_total),
        "menu overlay render with Hyprland IPC",
    );
    let open_stats = real_shell_pixel_stats(&open_pixels);
    assert_menu_overlay_render(
        &open_stats,
        initial_stats.non_bg_total,
        "menu open with IPC",
    );
    shell.assert_alive("menu open with IPC");

    // Presentation worker SIGKILL with IPC + menu open.
    let pre_status = wait_quiet(&sess, "pre kill quiet with IPC");
    let pre_epoch: u64 = pre_status["epoch"].parse().expect("pre-kill epoch");
    let pre_worker: u32 = pre_status["worker_pid"]
        .parse()
        .expect("pre-kill worker pid");
    let pre_accepted = pre_status["accepted_connections"].clone();
    let pre_active = pre_status["active_connections"].clone();
    let pre_ids = pre_status["active_connection_ids"].clone();
    let pre_commits = pre_status["commits"].clone();
    let pre_scene_gen = pre_status["scene_generation"].clone();
    assert_eq!(pre_active, "1");
    assert_eq!(pre_ids, "1");
    assert_eq!(
        parse_usable_area(&pre_status).unwrap(),
        REAL_SHELL_USABLE_AREA
    );
    let pre_layout = parse_layer_layout(&pre_status).expect("pre-kill layer layout");
    assert_eq!(pre_layout.as_slice(), open_layout.as_slice());
    let pre_scene = real_scene_layers(&sess);
    assert_eq!(pre_scene, expected_overlay_scene);
    let (pre_hdr, pre_pixels) = wait_stable_output_with_header(
        &sess,
        pre_epoch,
        STEP_BOUND,
        |pixels| menu_overlay_render_ok(pixels, &empty, initial_stats.non_bg_total),
        "pre-kill real-shell output with IPC",
    );
    assert_eq!(pre_hdr.epoch, pre_epoch);
    let pre_stats = real_shell_pixel_stats(&pre_pixels);
    assert_real_shell_render(
        &pre_pixels,
        &empty,
        &pre_stats,
        false,
        "pre-kill menu open with IPC",
    );
    assert_menu_overlay_render(
        &pre_stats,
        initial_stats.non_bg_total,
        "pre-kill menu with IPC",
    );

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
    let pre_accepted_count: u64 = pre_accepted.parse().expect("pre accepted count");
    let rec_accepted_count: u64 = recovered_status["accepted_connections"]
        .parse()
        .expect("recovered accepted count");
    assert!(
        rec_accepted_count >= pre_accepted_count,
        "accepted_connections must not regress across recovery: pre={pre_accepted_count} recovered={rec_accepted_count}"
    );
    assert_eq!(recovered_status["active_connections"], pre_active);
    assert_eq!(recovered_status["active_connection_ids"], pre_ids);
    assert_eq!(
        parse_usable_area(&recovered_status).unwrap(),
        REAL_SHELL_USABLE_AREA
    );
    assert_eq!(shell.pid, shell_pid);
    shell.assert_alive("post worker recovery with IPC");
    adapter.assert_alive("post worker recovery with IPC");
    assert_eq!(adapter.proc.pid, adapter_pid);
    assert!(proc_alive(shell_pid));
    assert!(proc_alive(adapter_pid));

    let (rec_hdr, rec_pixels) = wait_stable_output_with_header(
        &sess,
        epoch1,
        STEP_BOUND,
        |pixels| menu_overlay_render_ok(pixels, &empty, initial_stats.non_bg_total),
        "recovered real-shell output with IPC",
    );
    assert_eq!(rec_hdr.epoch, epoch1);
    assert_eq!(rec_hdr.pid, recovered_worker);
    let rec_stats = real_shell_pixel_stats(&rec_pixels);
    let diff_pixels = pre_pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(rec_pixels.as_chunks::<4>().0.iter())
        .filter(|(before, after)| before != after)
        .count();
    assert_eq!(
        diff_pixels, 0,
        "recovered output must be byte-exact (pre_hash={:#018x}, rec_hash={:#018x})",
        pre_stats.hash, rec_stats.hash
    );
    assert_eq!(rec_pixels, pre_pixels);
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
    let post_accepted_count: u64 = post_status["accepted_connections"]
        .parse()
        .expect("post accepted count");
    assert!(post_accepted_count >= pre_accepted_count);
    assert_eq!(post_status["active_connections"], "1");
    assert_eq!(post_status["active_connection_ids"], "1");

    // Adapter and shell survive renderer replacement.
    assert_eq!(adapter.request("j/status"), HYPR_STATUS_JSON);
    let monitors_rec = adapter.request("j/monitors");
    assert!(monitors_rec.contains("\"name\":\"HEADLESS-1\""));
    assert!(monitors_rec.contains("\"width\":320,\"height\":240"));
    assert!(monitors_rec.contains("\"focused\":true"));
    assert!(monitors_rec.contains(
        "\"activeWorkspace\":{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\"}"
    ));
    assert!(monitors_rec.contains("\"reserved\":[0,26,0,0]"));
    let workspaces_rec = adapter.request("j/workspaces");
    assert!(
        workspaces_rec.contains("{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\"")
    );
    assert!(workspaces_rec.contains("\"windows\":0"));
    assert_eq!(adapter.request("j/clients"), "[]");
    let ping_after = qs_ipc_ok(&ctx, &["shell", "ping"], "shell ping after recovery");
    assert_eq!(ping_after.stdout.trim(), "ok");

    // Hide restored menu, then post-recovery IPC workspace switch reaction.
    let _hide_after = qs_ipc_ok(
        &ctx,
        &["shell", "hide", "omarchy.menu"],
        "hide omarchy.menu after recovery",
    );
    let hidden_after = wait_menu_hidden_hypr(&sess, &mut shell, &post_window_layout, STEP_BOUND);
    assert_eq!(
        parse_layer_layout(&hidden_after).unwrap(),
        post_window_layout
    );
    let (_, hidden_pixels) = wait_stable_output_with_header(
        &sess,
        epoch1,
        STEP_BOUND,
        |pixels| pixels != rec_pixels.as_slice() && render_with_bar_ok(pixels, &empty),
        "post-recovery menu hidden output",
    );
    let hidden_stats = real_shell_pixel_stats(&hidden_pixels);
    assert_real_shell_render(
        &hidden_pixels,
        &empty,
        &hidden_stats,
        true,
        "post-recovery menu hidden with IPC",
    );

    assert_eq!(
        adapter.dispatch("o.workspaces.focus(2, \"HEADLESS-1\")"),
        "ok"
    );
    sess.wait_status(
        |s| s.get("workspace").is_some_and(|v| v == "2"),
        T,
        "post-recovery workspace 2 dispatch",
    );
    wait_hypr_request_contains(
        &adapter,
        "j/monitors",
        "\"activeWorkspace\":{\"address\":\"2\",\"id\":2,\"type\":\"normal\",\"name\":\"2\"}",
        "post-recovery monitor workspace 2",
    );
    let (_, rec_ws2_pixels) = wait_stable_output_with_header(
        &sess,
        epoch1,
        STEP_BOUND,
        |pixels| {
            let stats = real_shell_pixel_stats(pixels);
            stats.bar_band_hash != hidden_stats.bar_band_hash
                && stats.bar_non_bg >= REAL_SHELL_MIN_BAR_PIXELS
        },
        "post-recovery shell bar reaction to workspace 2",
    );
    let rec_ws2_stats = real_shell_pixel_stats(&rec_ws2_pixels);
    assert_real_shell_render(
        &rec_ws2_pixels,
        &empty,
        &rec_ws2_stats,
        true,
        "post-recovery workspace 2 shell render",
    );
    assert_eq!(
        adapter.dispatch("hl.dsp.focus({ workspace = \"1\" })"),
        "ok"
    );
    sess.wait_status(
        |s| s.get("workspace").is_some_and(|v| v == "1"),
        T,
        "post-recovery workspace 1 dispatch",
    );
    wait_hypr_request_contains(
        &adapter,
        "j/monitors",
        "\"activeWorkspace\":{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\"}",
        "post-recovery monitor workspace 1",
    );
    let (_, rec_ws1_pixels) = wait_stable_output_with_header(
        &sess,
        epoch1,
        STEP_BOUND,
        |pixels| pixels != rec_ws2_pixels.as_slice() && render_with_bar_ok(pixels, &empty),
        "post-recovery workspace 1 shell render",
    );
    let rec_ws1_stats = real_shell_pixel_stats(&rec_ws1_pixels);
    assert_real_shell_render(
        &rec_ws1_pixels,
        &empty,
        &rec_ws1_stats,
        true,
        "post-recovery workspace 1 shell render",
    );

    // Real session lock with the unmodified shell and IPC adapter connected:
    // reads keep answering, dispatch fails closed, and unlocking restores the
    // shell scene without restarting the shell or adapter.
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true)
        .expect("connect lock fixture beside real shell");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock real shell session");
    lock.wait_locked(T).expect("locked event beside real shell");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
        },
        T,
        "real shell session locked",
    );
    let lock_deadline = Instant::now() + T;
    loop {
        let canary = adapter.dispatch("hl.dsp.focus({ monitor = \"HEADLESS-1\" })");
        if canary == "err locked" {
            break;
        }
        assert_eq!(
            canary, "ok",
            "no-op monitor focus must remain harmless until the adapter observes the lock"
        );
        assert!(
            Instant::now() < lock_deadline,
            "timeout waiting for adapter to observe real-shell lock"
        );
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(adapter.request("j/status"), HYPR_STATUS_JSON);
    let monitors_locked = adapter.request("j/monitors");
    assert!(monitors_locked.contains("\"name\":\"HEADLESS-1\""));
    assert!(
        monitors_locked.contains("\"locked\":true,\"lockPhase\":\"locked\""),
        "locked real-shell monitor state: {monitors_locked}"
    );
    assert!(monitors_locked.contains(
        "\"activeWorkspace\":{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\"}"
    ));
    let workspaces_locked = adapter.request("j/workspaces");
    assert!(workspaces_locked
        .contains("{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\""));
    assert!(workspaces_locked.contains("\"windows\":0"));
    assert_eq!(adapter.request("j/clients"), "[]");
    let locked_state = omarchy_state_ignoring_shell_layers(&sess.ctl("omarchy-state"));
    for expression in [
        "o.workspaces.focus(2, \"HEADLESS-1\")".to_string(),
        "hl.dsp.focus({ workspace = \"2\" })".to_string(),
        "hl.dsp.focus({ monitor = \"HEADLESS-1\" })".to_string(),
    ] {
        assert_eq!(
            adapter.dispatch(&expression),
            "err locked",
            "locked dispatch {expression:?} must fail closed"
        );
    }
    assert_eq!(
        omarchy_state_ignoring_shell_layers(&sess.ctl("omarchy-state")),
        locked_state
    );
    assert_eq!(sess.status()["workspace"], "1");
    shell.assert_alive("locked real shell with IPC");
    adapter.assert_alive("locked compat-hypr adapter");
    lock.unlock_and_destroy()
        .expect("unlock real shell session");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "unlocked")
                && s.get("locked").is_some_and(|v| v == "0")
        },
        T,
        "real shell session unlocked",
    );
    drop(lock);
    sess.wait_status(
        |s| {
            s.get("active_connections").is_some_and(|v| v == "1")
                && s.get("active_connection_ids").is_some_and(|v| v == "1")
        },
        T,
        "lock fixture connection closed",
    );
    let monitors_unlocked = wait_hypr_request_contains(
        &adapter,
        "j/monitors",
        "\"locked\":false,\"lockPhase\":\"unlocked\"",
        "unlocked real-shell monitor state",
    );
    assert!(monitors_unlocked.contains("\"name\":\"HEADLESS-1\""));
    let unlocked_scene = wait_real_scene_layers(
        &sess,
        |layers| layers == post_window_scene_expected.as_slice(),
        STEP_BOUND,
        "post-unlock shell base scene",
    );
    assert_eq!(unlocked_scene, post_window_scene_expected);
    let ping_unlocked = qs_ipc_ok(&ctx, &["shell", "ping"], "shell ping after unlock");
    assert_eq!(ping_unlocked.stdout.trim(), "ok");
    shell.assert_alive("post-unlock real shell");
    adapter.assert_alive("post-unlock compat-hypr adapter");

    // Reopen and hide the menu once more after recovery.
    let _post_open = qs_ipc_ok(
        &ctx,
        &["shell", "toggle", "omarchy.menu", "{\"menu\":\"root\"}"],
        "post-recovery reopen omarchy.menu with IPC",
    );
    let (_, _, post_overlay) =
        wait_menu_open_hypr(&sess, &mut shell, &post_window_layout, STEP_BOUND);
    assert_menu_overlay_entry(&post_overlay, "post-recovery menu overlay with IPC");
    let _post_hide = qs_ipc_ok(
        &ctx,
        &["shell", "hide", "omarchy.menu"],
        "post-recovery hide omarchy.menu with IPC",
    );
    let final_hidden = wait_menu_hidden_hypr(&sess, &mut shell, &post_window_layout, STEP_BOUND);
    assert_eq!(
        parse_layer_layout(&final_hidden).unwrap(),
        post_window_layout
    );
    assert_eq!(shell.pid, shell_pid);
    shell.assert_alive("final unmodified Omarchy shell with IPC");
    adapter.assert_alive("final compat-hypr adapter");

    let log_summary = real_shell_log_summary(
        &shell,
        "real unmodified Omarchy shell with external Hyprland IPC adapter",
    );
    let mut full_log = fs::read_to_string(&shell.log_path).unwrap_or_default();
    if !full_log.ends_with('\n') {
        full_log.push('\n');
    }
    full_log.push_str(&fs::read_to_string(&shell.out_path).unwrap_or_default());
    let lower_log = full_log.to_ascii_lowercase();
    assert_eq!(
        log_summary.hyprland_unset, 0,
        "HYPRLAND_INSTANCE_SIGNATURE must be set for the unmodified shell"
    );
    assert_eq!(
        log_summary.hyprland_ipc_errors, 0,
        "Quickshell.Hyprland IPC requests must not error with the adapter serving sockets; log={full_log}"
    );
    assert_eq!(log_summary.hyprland_missing(), 0);
    assert!(
        !lower_log.contains("unable to find hyprland socket"),
        "shell log must not report a missing hyprland socket; log={full_log}"
    );
    assert_eq!(
        log_summary.hyprland_toplevel_mapping, 0,
        "Quickshell must not warn that hyprland-toplevel-mapping-v1 is unsupported; log={full_log}"
    );
    assert_eq!(
        log_summary.hyprland_focus_grab, 0,
        "Quickshell must not warn that hyprland_focus_grab_v1 is unsupported; log={full_log}"
    );
    let global_shortcut = log_summary.global_shortcut_protocol;
    assert_eq!(
        global_shortcut, 0,
        "Quickshell must not warn that hyprland_global_shortcuts_v1 is unsupported; log={full_log}"
    );
    assert_eq!(
        log_summary.idle_notify, 0,
        "Quickshell must not warn that ext-idle-notify-v1 is unsupported; log={full_log}"
    );
    assert_eq!(
        log_summary.hyprctl, 0,
        "private-path bounded hyprctl shim must remove missing-hyprctl warnings; log={full_log}"
    );
    assert!(
        log_summary.dbus > 0,
        "expected absent-DBus warnings to remain; log={full_log}"
    );
    assert!(
        log_summary.pipewire > 0,
        "expected absent-PipeWire warnings to remain; log={full_log}"
    );
    assert!(
        log_summary.network > 0,
        "expected absent-network backend warnings to remain; log={full_log}"
    );
    assert!(
        log_summary.python3 > 0,
        "expected absent-python3 warnings to remain; log={full_log}"
    );

    let adapter_log = fs::read_to_string(&adapter.log_path).unwrap_or_default();
    assert!(!adapter_log.contains("pikes-hypr-title"));
    assert!(!adapter_log.contains("pikes.hypr"));
    assert!(!adapter_log.contains("address:"));
    let detect_us: u64 = post_status["last_detect_us"].parse().unwrap_or(0);
    let recover_us: u64 = post_status["last_recover_us"].parse().unwrap_or(0);

    // Clean teardown.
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
    adapter.terminate();
    wait_proc_gone(adapter_pid, STEP_BOUND).expect("compat-hypr adapter reaped");
    sess.quit();
    wait_proc_gone(sess.pid, STEP_BOUND).expect("authority reaped");
    wait_proc_gone(last_worker, STEP_BOUND).expect("worker reaped");

    assert!(
        started.elapsed() < Duration::from_secs(240),
        "real-shell Hyprland IPC court exceeded bounded duration: {:?}",
        started.elapsed()
    );

    let summary = format!(
        "real-shell-hyprland-ipc PASS backend=software-headless shell_path={REAL_SHELL_PATH} quickshell_version={quickshell_version}\n\
         test=unmodified_omarchy_shell_consumes_external_hyprland_ipc_adapter\n\
         result=PASS\n\
         backend=software-headless output=320x240 backend_scope=software-headless-only\n\
         shell=unmodified-omarchy-shell shell_path={REAL_SHELL_PATH} shell_pid={shell_pid}\n\
         signature={HYPR_SIGNATURE} adapter_pid={adapter_pid}\n\
         theme={THEME_PATH}\n\
         accepted_connections_initial={initial_accepted} active_connections_initial={initial_active} active_connection_ids_initial={initial_ids}\n\
         base_layer_count={base_layer_count} usable_area=0,26,320,214\n\
         layer_layout_initial={}\n\
         scene_initial={}\n\
         layer_layout_post_window={}\n\
         scene_post_window={}\n\
         initial_output_hash={:#018x} initial_bar_band_hash={:#018x} initial_bar_non_bg_pixels={} initial_full_non_bg_pixels={}\n\
         ipc_ping=ok ipc_plugin_count={plugin_count} ipc_plugin_omarchy_bar_enabled=true ipc_plugin_omarchy_bar_active=true\n\
         workspace_2_dispatch=ok workspace_2_bar_band_hash={:#018x} workspace_2_output_hash={:#018x}\n\
         workspace_1_dispatch=ok baseline_return_byte_exact=true baseline_return_hash={:#018x}\n\
         window_key={win_key} window_id={win_id} window_address={addr}\n\
         window_output_hash={:#018x} window_bar_band_hash={:#018x} window_bar_changed={win_bar_changed} window_diff_initial_pixels={win_diff_pixels} window_exact_color_pixels={win_color_pixels}\n\
         window_move_follow=ok window_move_nofollow=ok window_float_toggle=ok window_fullscreen_toggle=ok window_set_prop_noop=ok window_close=ok\n\
         refusal_exec_cmd=refused refusal_special_workspace=refused refusal_unknown_address=refused refusal_multiline=refused\n\
         menu_open_with_ipc=ok menu_overlay_key={} menu_hide_with_ipc=ok\n\
         pre_kill_epoch={pre_epoch} pre_kill_worker_pid={pre_worker} pre_kill_accepted_connections={pre_accepted} pre_kill_output_hash={:#018x}\n\
         recovery_epoch={epoch1} recovery_worker_pid={recovered_worker} recovery_epoch_advanced=true\n\
         recovery_shell_pid_unchanged=true recovery_adapter_pid_unchanged=true recovery_adapter_pid={adapter_pid}\n\
         recovery_accepted_connections={} recovery_active_connections={} recovery_active_connection_ids={}\n\
         recovery_layout_matches=true recovery_scene_matches=true recovery_output_bytes_exact=true\n\
         recovery_output_epoch={} recovery_output_pid={} recovery_output_hash={:#018x}\n\
         recovery_output_diff_pixels={diff_pixels} recovery_commits_before={pre_commits} recovery_commits_after={} recovery_scene_generation_before={pre_scene_gen} recovery_scene_generation_after={}\n\
         recovery_detect_us={detect_us} recovery_recover_us={recover_us}\n\
         post_recovery_adapter_requests=ok post_recovery_ping=ok post_recovery_menu_hide=ok post_recovery_workspace_2_dispatch=ok\n\
         post_recovery_workspace_2_bar_band_hash={:#018x} post_recovery_reopen_menu=ok post_recovery_hide_menu=ok\n\
         shell_log_clean=true warn_hyprland_instance_signature_unset={} warn_hyprland_ipc_errors={} warn_hyprland_toplevel_mapping={} warn_hyprland_focus_grab={} warn_idle_notify={} missing_socket_warning=0\n\
         warn_hyprctl_missing={} warn_global_shortcut_protocol={global_shortcut} warn_dbus_unavailable={} warn_pipewire_unavailable={} warn_network_unavailable={} warn_python3_missing={} warn_inotifywait_missing={} warn_theme_state_missing={} warn_qt_abi_mismatch={}\n\
         events_seen={}\n\
         bar_pointer_click=NOT_RUN (no deterministic pointer click coordinate proof in this court; real shell consumed adapter dispatch and rendered bar changes)\n\
         session_lock_with_real_shell=PASS (LockFixtureClient locked the real shell session; adapter reads answered, dispatch returned err locked, state stayed unchanged; unlock restored the shell scene; shell and adapter PIDs unchanged)\n\
         non_claim_hyprctl=bounded external multi-call hyprctl shim via private PATH symlink: local closed getoption batch/single, synthetic single-US-keyboard devices, hyprsunset rejected nonzero/no stdout, socket-forwarded closed status/monitors/clients/workspaces/activewindow/activeworkspace/cursorpos and dispatch; no general hyprctl, keyword/reload/eval/hyprsunset/output/switchxkblayout, physical devices or layout switching; startup missing-hyprctl warnings asserted 0\n\
         non_claim_protocols=bounded hyprland_global_shortcuts_v1 registration implemented (warning asserted 0); bounded hyprland_focus_grab_v1 implemented; hyprland-toplevel-mapping-v1 warning asserted 0; combined real-shell+Lua adapter live global-shortcut trigger not exercised (shell runs with hypr IPC adapter only); other expected Quickshell warnings remain\n\
         non_claim_startup_cover=adapter serves only .socket.sock/.socket2.sock; shell startup-cover.sock is absent and the shell logs its bounded QLocalSocket ServerNotFoundError retries\n\
         non_claim_services=no DBus/PipeWire/NetworkManager/UPower/PAM/polkit/network/audio/tray functionality in minimal lab container; no python collectors; no physical GPU/DRM/input/seat/login; software-headless only\n\
         non_claim_menu=menu overlay layer/scene/output observed; full menu item functionality not exercised\n\
         shell_descendant_count={descendant_count} shell_children_reaped=true shell_gone=true adapter_gone=true session_quit=true\n\
         elapsed_ms={}\n",
        initial_status["layer_layout"],
        scene_summary(&initial_scene),
        post_window_layout_text,
        scene_summary(&post_window_scene),
        initial_stats.hash,
        initial_stats.bar_band_hash,
        initial_stats.bar_non_bg,
        initial_stats.non_bg_total,
        ws2_stats.bar_band_hash,
        ws2_stats.hash,
        initial_stats.hash,
        win_stats.hash,
        win_stats.bar_band_hash,
        open_overlay.key(),
        pre_stats.hash,
        recovered_status["accepted_connections"],
        recovered_status["active_connections"],
        recovered_status["active_connection_ids"],
        rec_hdr.epoch,
        rec_hdr.pid,
        rec_stats.hash,
        post_status["commits"],
        post_status["scene_generation"],
        rec_ws2_stats.bar_band_hash,
        log_summary.hyprland_unset,
        log_summary.hyprland_ipc_errors,
        log_summary.hyprland_toplevel_mapping,
        log_summary.hyprland_focus_grab,
        log_summary.idle_notify,
        log_summary.hyprctl,
        log_summary.dbus,
        log_summary.pipewire,
        log_summary.network,
        log_summary.python3,
        log_summary.inotifywait,
        log_summary.theme_state,
        log_summary.qt_abi,
        events.seen.join("|"),
        started.elapsed().as_millis(),
    );
    write_artifact("real-omarchy-shell-hyprland-ipc", &summary);
    copy_artifact_log("hypr-ipc-qs.out", &shell.out_path);
    copy_artifact_log("hypr-ipc-qs.err", &shell.log_path);
    copy_artifact_log("hypr-ipc-adapter.log", &adapter.log_path);
    copy_artifact_log("hypr-ipc-adapter.err", &adapter.proc.out_path);
}

// ---------------------------------------------------------------------------
// Unmodified Omarchy shell ToplevelManager (ActiveWindow) court
// ---------------------------------------------------------------------------

const ACTIVE_WINDOW_ID: &str = "omarchy.active-window";
// The real shell lays the ActiveWindow widget out in the left section after
// menu/workspaces, so its slot can extend past the 320px bar edge. Keep these
// labels short and visibly distinct near their start so the clipped on-screen
// text and pixel hashes actually change with the ToplevelManager state.
const ACTIVE_TITLE_A: &str = "pikesA";
const ACTIVE_TITLE_A_LONG: &str = "pikes-alpha-long";
const ACTIVE_APP_A: &str = "pikes.alpha";
const ACTIVE_APP_A_LONG: &str = "pikes.alpha.app";
const ACTIVE_TITLE_B: &str = "beta-window-B";
const ACTIVE_APP_B: &str = "pikes.beta";
const ACTIVE_WIN_A_COL: [u8; 4] = [0x30, 0x60, 0x90, 0xFF];
const ACTIVE_WIN_B_COL: [u8; 4] = [0x90, 0x60, 0x30, 0xFF];

#[derive(Clone, Debug, PartialEq, Eq)]
struct ActiveWindowGeometry {
    id: String,
    section: String,
    x: i64,
    y: i64,
    width: i64,
    height: i64,
    visible: bool,
    item_visible: bool,
    item_width: i64,
    item_height: i64,
}

impl ActiveWindowGeometry {
    fn center(&self) -> (i64, i64) {
        (self.x + self.width / 2, self.y + self.height / 2)
    }
}

fn active_window_geometry(reply_stdout: &str) -> Option<ActiveWindowGeometry> {
    let value = pikes::core::control::parse_json(reply_stdout, 64 * 1024)
        .unwrap_or_else(|e| panic!("parse debugBarGeometry JSON: {e}; stdout={reply_stdout:?}"));
    let entries = value
        .as_array()
        .unwrap_or_else(|| panic!("debugBarGeometry must be a JSON array: {reply_stdout:?}"));
    for entry in entries {
        if entry.field("id").and_then(JsonValue::as_str) != Some(ACTIVE_WINDOW_ID) {
            continue;
        }
        let int = |name: &str| {
            entry
                .field(name)
                .and_then(JsonValue::as_i64)
                .unwrap_or_else(|| {
                    panic!("debugBarGeometry active-window missing {name}: {entry:?}")
                })
        };
        let flag = |name: &str| {
            entry
                .field(name)
                .and_then(JsonValue::as_bool)
                .unwrap_or_else(|| {
                    panic!("debugBarGeometry active-window missing {name}: {entry:?}")
                })
        };
        return Some(ActiveWindowGeometry {
            id: ACTIVE_WINDOW_ID.to_string(),
            section: entry
                .field("section")
                .and_then(JsonValue::as_str)
                .unwrap_or("")
                .to_string(),
            x: int("x"),
            y: int("y"),
            width: int("width"),
            height: int("height"),
            visible: flag("visible"),
            item_visible: flag("itemVisible"),
            item_width: int("itemWidth"),
            item_height: int("itemHeight"),
        });
    }
    None
}

fn wait_active_window_widget<F: FnMut(&ActiveWindowGeometry) -> bool>(
    ctx: &RealShellCtx,
    shell: &mut AppProc,
    mut pred: F,
    what: &str,
) -> ActiveWindowGeometry {
    let deadline = Instant::now() + STEP_BOUND;
    let mut last: Option<ActiveWindowGeometry> = None;
    let mut stable_since = Instant::now();
    loop {
        shell.assert_alive(what);
        let reply = qs_ipc_ok(ctx, &["shell", "debugBarGeometry"], what);
        let current = active_window_geometry(&reply.stdout);
        if let Some(geometry) = current.as_ref() {
            if pred(geometry) {
                if last.as_ref() == Some(geometry)
                    && stable_since.elapsed() >= Duration::from_millis(250)
                {
                    return geometry.clone();
                }
                if last.as_ref() != Some(geometry) {
                    last = Some(geometry.clone());
                    stable_since = Instant::now();
                }
            } else {
                last = None;
                stable_since = Instant::now();
            }
        } else {
            last = None;
            stable_since = Instant::now();
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for active-window widget {what}; geometry={:?}",
                reply.stdout.trim()
            );
        }
        thread::sleep(Duration::from_millis(30));
    }
}

#[ignore = "run via ./lab/run omarchy-court (requires quickshell 0.3.2, the pinned unmodified Omarchy shell tree and the pikes-compat-hypr binary in the lab image)"]
#[test]
fn unmodified_omarchy_shell_toplevel_manager_tracks_active_window() {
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

    let mut adapter = HyprAdapterProc::spawn(&sess, HYPR_SIGNATURE);
    let adapter_pid = adapter.proc.pid;
    assert_eq!(adapter.request("j/status"), HYPR_STATUS_JSON);

    let (mut shell, ctx) = spawn_real_omarchy_shell_with_signature(&sess, Some(HYPR_SIGNATURE));
    let (initial_status, initial_layout) =
        wait_real_shell_base_hypr(&sess, &mut shell, 5, STEP_BOUND);
    shell.assert_alive("initial unmodified Omarchy shell for ToplevelManager");
    let shell_pid = shell.pid;
    let initial_accepted = initial_status["accepted_connections"].clone();
    let initial_active = initial_status["active_connections"].clone();
    let initial_ids = initial_status["active_connection_ids"].clone();
    assert_eq!(initial_active, "1");
    assert_eq!(initial_ids, "1");
    assert_eq!(
        parse_usable_area(&initial_status).unwrap(),
        REAL_SHELL_USABLE_AREA
    );
    let base_info = assert_base_layers_with_ipc(
        &initial_layout,
        &initial_status,
        "ToplevelManager shell base",
    );
    let bar_key = base_info.bar.key();
    let panel_key = base_info.panel.key();
    let base_layout_len = initial_layout.len();

    align_away_from_minute_rollover();
    let (_, pre_enable_pixels) = wait_real_shell_base_render(
        &sess,
        &ctx,
        &shell,
        &empty,
        "pre-enable real-shell render for ToplevelManager",
    );
    let pre_enable_stats = real_shell_pixel_stats(&pre_enable_pixels);
    assert_real_shell_render(
        &pre_enable_pixels,
        &empty,
        &pre_enable_stats,
        true,
        "pre-enable shell render for ToplevelManager",
    );

    // Enable the built-in ActiveWindow bar widget through the unmodified
    // shell's own IPC; it is not in the default bar layout.
    let enable_reply = qs_ipc_ok(
        &ctx,
        &[
            "shell",
            "enablePlugin",
            ACTIVE_WINDOW_ID,
            "{\"section\":\"left\"}",
        ],
        "enable omarchy.active-window",
    );
    assert_eq!(
        enable_reply.stdout.trim(),
        "ok",
        "enablePlugin omarchy.active-window output"
    );
    let hidden = wait_active_window_widget(
        &ctx,
        &mut shell,
        |g| !g.item_visible && g.item_width == 0 && !g.visible && g.width == 0,
        "hidden active-window widget with no mapped window",
    );
    let enabled_status = wait_quiet(&sess, "quiet after enabling active-window widget");
    assert_eq!(
        parse_layer_layout(&enabled_status).unwrap(),
        initial_layout,
        "enabling hidden active-window widget must not change base layers"
    );
    assert_eq!(
        parse_usable_area(&enabled_status).unwrap(),
        REAL_SHELL_USABLE_AREA,
        "enabling hidden active-window widget must not change usable area"
    );
    let (_, baseline_pixels) = wait_stable_output_with_header(
        &sess,
        1,
        STEP_BOUND,
        |pixels| render_with_bar_ok(pixels, &empty),
        "baseline real-shell render after enabling hidden active-window",
    );
    let baseline_stats = real_shell_pixel_stats(&baseline_pixels);
    assert_eq!(
        baseline_stats.bar_band_hash, pre_enable_stats.bar_band_hash,
        "hidden active-window widget baseline bar band hash"
    );
    let baseline_geometry_text = format!("{hidden:?}");

    // First real window maps; ActiveWindow becomes visible with its title.
    let mut client_a =
        WmFixtureClient::connect(&sess.socket_path, false).expect("connect window A fixture");
    client_a.set_title(ACTIVE_TITLE_A);
    client_a.set_app_id(ACTIVE_APP_A);
    client_a
        .commit_solid(ACTIVE_WIN_A_COL, OUTPUT_WIDTH, 240, T)
        .expect("commit window A fixture");
    let (_, win_a_layout) = wait_wm(
        &sess,
        |entries| {
            entries.len() == 1
                && entries[0].visible
                && entries[0].focused
                && entries[0].workspace == 1
        },
        "one visible focused window A with active-window widget",
    );
    assert_eq!((win_a_layout[0].x, win_a_layout[0].y), (0, 26));
    assert_eq!(
        (win_a_layout[0].tile_w, win_a_layout[0].tile_h),
        (OUTPUT_WIDTH, 214)
    );
    let (state_a, windows_a) = wait_court_windows(
        &sess,
        |windows| windows.len() == 1 && windows[0].visible && windows[0].workspace == 1,
        "omarchy-state reports window A",
    );
    let win_a_id = windows_a[0].id;
    let win_a_key = windows_a[0].key.clone();
    assert!(win_a_id > 0, "window A id in omarchy-state: {state_a}");
    assert_eq!(win_a_layout[0].key(), win_a_key);
    let geom_a = wait_active_window_widget(
        &ctx,
        &mut shell,
        |g| g.item_visible && g.item_width > 0 && g.visible && g.width > 0,
        "active-window widget showing window A title",
    );
    assert_eq!(geom_a.id, ACTIVE_WINDOW_ID);
    assert!(
        geom_a.x >= 0 && geom_a.x < OUTPUT_WIDTH as i64 && geom_a.y >= 0,
        "window A active-window slot geometry out of bar bounds: {geom_a:?}"
    );
    assert!(
        geom_a.y + geom_a.height <= REAL_SHELL_BAR_HEIGHT as i64,
        "window A active-window slot geometry out of bar bounds: {geom_a:?}"
    );
    let (_, pixels_a) = wait_stable_output_with_header(
        &sess,
        1,
        STEP_BOUND,
        |pixels| {
            let stats = real_shell_pixel_stats(pixels);
            stats.bar_band_hash != baseline_stats.bar_band_hash
                && render_with_bar_ok(pixels, &empty)
        },
        "bar renders active window A title",
    );
    let stats_a = real_shell_pixel_stats(&pixels_a);
    assert_real_shell_render(
        &pixels_a,
        &empty,
        &stats_a,
        true,
        "active window A shell render",
    );
    assert_ne!(stats_a.bar_band_hash, baseline_stats.bar_band_hash);
    assert_ne!(stats_a.hash, baseline_stats.hash);
    let geom_a = wait_active_window_widget(
        &ctx,
        &mut shell,
        |g| g == &geom_a,
        "settled active-window widget for window A title",
    );

    // Title update propagates through the real shell's ToplevelManager.
    client_a.set_title(ACTIVE_TITLE_A_LONG);
    let geom_a_long = wait_active_window_widget(
        &ctx,
        &mut shell,
        |g| g.item_visible && g.item_width > geom_a.item_width,
        "active-window widget width after longer title A",
    );
    let (_, pixels_a_long) = wait_stable_output_with_header(
        &sess,
        1,
        STEP_BOUND,
        |pixels| {
            let stats = real_shell_pixel_stats(pixels);
            stats.bar_band_hash != stats_a.bar_band_hash && render_with_bar_ok(pixels, &empty)
        },
        "bar renders longer title A",
    );
    let stats_a_long = real_shell_pixel_stats(&pixels_a_long);
    assert_real_shell_render(
        &pixels_a_long,
        &empty,
        &stats_a_long,
        true,
        "longer title A shell render",
    );
    assert_ne!(stats_a_long.bar_band_hash, stats_a.bar_band_hash);
    let geom_a_long = wait_active_window_widget(
        &ctx,
        &mut shell,
        |g| g == &geom_a_long,
        "settled active-window widget for longer title A",
    );

    // Empty title falls back to app_id, and app_id changes update the widget.
    client_a.set_title("");
    let geom_a_app = wait_active_window_widget(
        &ctx,
        &mut shell,
        |g| {
            g.item_visible
                && g.item_width > 0
                && g.item_width != geom_a_long.item_width
                && g.width > 0
        },
        "active-window widget empty-title app_id fallback",
    );
    let (_, pixels_a_app) = wait_stable_output_with_header(
        &sess,
        1,
        STEP_BOUND,
        |pixels| {
            let stats = real_shell_pixel_stats(pixels);
            stats.bar_band_hash != stats_a_long.bar_band_hash && render_with_bar_ok(pixels, &empty)
        },
        "bar renders empty-title app_id fallback",
    );
    let stats_a_app = real_shell_pixel_stats(&pixels_a_app);
    assert_ne!(stats_a_app.bar_band_hash, stats_a_long.bar_band_hash);
    let geom_a_app = wait_active_window_widget(
        &ctx,
        &mut shell,
        |g| g == &geom_a_app,
        "settled active-window widget for app_id fallback",
    );
    client_a.set_app_id(ACTIVE_APP_A_LONG);
    let geom_app_long = wait_active_window_widget(
        &ctx,
        &mut shell,
        |g| g.item_visible && g.item_width != geom_a_app.item_width && g.item_width > 0,
        "active-window widget width after app_id change",
    );
    let (_, pixels_app_long) = wait_stable_output_with_header(
        &sess,
        1,
        STEP_BOUND,
        |pixels| {
            let stats = real_shell_pixel_stats(pixels);
            stats.bar_band_hash != stats_a_app.bar_band_hash && render_with_bar_ok(pixels, &empty)
        },
        "bar renders changed app_id fallback",
    );
    let stats_app_long = real_shell_pixel_stats(&pixels_app_long);
    assert_ne!(stats_app_long.bar_band_hash, stats_a_app.bar_band_hash);
    let geom_app_long = wait_active_window_widget(
        &ctx,
        &mut shell,
        |g| g == &geom_app_long,
        "settled active-window widget for changed app_id",
    );

    // Restore the non-empty title A for the remaining checks; the displayed
    // width and bar hash return to the previously measured long-title values.
    client_a.set_title(ACTIVE_TITLE_A_LONG);
    let geom_a_restored = wait_active_window_widget(
        &ctx,
        &mut shell,
        |g| g.item_visible && g.item_width == geom_a_long.item_width,
        "active-window widget restored title A width",
    );
    let (_, pixels_a_restored) = wait_stable_output_with_header(
        &sess,
        1,
        STEP_BOUND,
        |pixels| {
            let stats = real_shell_pixel_stats(pixels);
            stats.bar_band_hash == stats_a_long.bar_band_hash && render_with_bar_ok(pixels, &empty)
        },
        "bar returns to restored title A",
    );
    let stats_a_restored = real_shell_pixel_stats(&pixels_a_restored);
    assert_eq!(stats_a_restored.bar_band_hash, stats_a_long.bar_band_hash);
    let geom_a_restored = wait_active_window_widget(
        &ctx,
        &mut shell,
        |g| g == &geom_a_restored,
        "settled active-window widget for restored title A",
    );
    assert_eq!(geom_a_restored.item_width, geom_a_long.item_width);

    // Second real window maps and is focused; ActiveWindow shows title B.
    let mut client_b =
        WmFixtureClient::connect(&sess.socket_path, false).expect("connect window B fixture");
    client_b.set_title(ACTIVE_TITLE_B);
    client_b.set_app_id(ACTIVE_APP_B);
    client_b
        .commit_solid(ACTIVE_WIN_B_COL, OUTPUT_WIDTH, 240, T)
        .expect("commit window B fixture");
    let (_, windows_ab) = wait_court_windows(
        &sess,
        |windows| {
            windows.len() == 2
                && windows.iter().all(|w| w.visible && w.workspace == 1)
                && windows.iter().any(|w| w.id == win_a_id)
                && windows.iter().filter(|w| w.focused).count() == 1
        },
        "omarchy-state reports windows A and B",
    );
    let win_b = windows_ab
        .iter()
        .find(|w| w.id != win_a_id)
        .expect("second window in omarchy-state");
    let win_b_id = win_b.id;
    let win_b_key = win_b.key.clone();
    assert!(win_b_id > 0 && win_b_id != win_a_id);
    let focus_b = ctl_ok(&sess, &format!("omarchy-focus-window {win_b_id}"));
    assert_eq!(focus_b.trim(), format!("ok wm-focus-window {win_b_id}"));
    wait_court_windows(
        &sess,
        |windows| {
            windows.len() == 2
                && windows
                    .iter()
                    .any(|w| w.id == win_b_id && w.focused && w.visible)
                && windows.iter().filter(|w| w.focused).count() == 1
        },
        "window B focused in omarchy-state",
    );
    wait_wm(
        &sess,
        |entries| {
            entries.len() == 2
                && entries
                    .iter()
                    .find(|e| e.focused)
                    .is_some_and(|e| e.key() == win_b_key)
        },
        "window B focused in wm layout",
    );
    let geom_b = wait_active_window_widget(
        &ctx,
        &mut shell,
        |g| {
            g.item_visible
                && g.item_width > 0
                && g.item_width != geom_a_restored.item_width
                && g.visible
                && g.width > 0
        },
        "active-window widget showing focused window B title",
    );
    assert_eq!(geom_b.id, ACTIVE_WINDOW_ID);
    let (_, pixels_b) = wait_stable_output_with_header(
        &sess,
        1,
        STEP_BOUND,
        |pixels| {
            let stats = real_shell_pixel_stats(pixels);
            stats.bar_band_hash != stats_a_restored.bar_band_hash
                && render_with_bar_ok(pixels, &empty)
        },
        "bar renders active window B title",
    );
    let stats_b = real_shell_pixel_stats(&pixels_b);
    assert_real_shell_render(
        &pixels_b,
        &empty,
        &stats_b,
        true,
        "active window B shell render",
    );
    assert_ne!(stats_b.bar_band_hash, stats_a_restored.bar_band_hash);
    assert_ne!(geom_b.item_width, geom_a_restored.item_width);
    let geom_b = wait_active_window_widget(
        &ctx,
        &mut shell,
        |g| g == &geom_b,
        "settled active-window widget for window B",
    );

    // Real middle click on the visible ActiveWindow widget. The shell's
    // full-screen notifications overlay (layer=3, namespace len 21, geometry
    // -79,0,399,240) sets an empty wl_surface input region, so hit-testing
    // must skip it and give the bar pointer focus; the widget's
    // ToplevelManager close path then delivers xdg_toplevel.close.
    let (click_x, click_y) = geom_b.center();
    assert!(
        click_x > 0 && click_x < OUTPUT_WIDTH as i64,
        "active-window click x={click_x} geometry={geom_b:?}"
    );
    assert!(
        click_y >= 0 && click_y < REAL_SHELL_BAR_HEIGHT as i64,
        "active-window click y={click_y} geometry={geom_b:?}"
    );
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-move {click_x} {click_y}"),
    );
    let expected_bar = bar_key.clone();
    let pointer_status = sess.wait_status(
        |s| s.get("pointer_focus").is_some_and(|f| *f == expected_bar),
        T,
        "bar pointer focus over active-window widget",
    );
    let pointer_focus = pointer_status["pointer_focus"].clone();
    assert_eq!(
        pointer_focus,
        bar_key,
        "bar must own pointer focus over the empty-input-region notifications overlay; panel_key={panel_key} geom_b={geom_b:?} click=({click_x},{click_y})"
    );
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_MIDDLE} pressed"),
    );
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_MIDDLE} released"),
    );
    client_b
        .wait_close(T)
        .expect("window B receives xdg_toplevel.close from ActiveWindow middle click");
    let close_click_status = "PASS";
    let close_via = "shell-toplevelmanager-middle-click";
    let window_b_close_count = client_b.close_count();
    assert_eq!(window_b_close_count, 1, "window B close count");
    let close_click_note =
        "shell ActiveWindow middle click through bar pointer focus over empty-region notifications overlay";
    // Move the synthetic pointer off the bar so later bar-band pixel
    // comparisons are not affected by hover state at the click position.
    ctl_ok(&sess, "synthetic-pointer-move 200 200");
    wait_quiet(
        &sess,
        "pointer moved off bar after active-window close click",
    );

    // Drop the closed target: the remaining window A becomes active again.
    drop(client_b);
    wait_court_windows(
        &sess,
        |windows| {
            windows.len() == 1
                && windows[0].id == win_a_id
                && windows[0].focused
                && windows[0].visible
        },
        "remaining window A focused after closing B",
    );
    let geom_remaining = wait_active_window_widget(
        &ctx,
        &mut shell,
        |g| g.item_visible && g.item_width == geom_a_restored.item_width,
        "active-window widget returns to window A title after closing B",
    );
    let (_, pixels_remaining) = wait_stable_output_with_header(
        &sess,
        1,
        STEP_BOUND,
        |pixels| {
            let stats = real_shell_pixel_stats(pixels);
            stats.bar_band_hash == stats_a_restored.bar_band_hash
                && render_with_bar_ok(pixels, &empty)
        },
        "bar returns to window A after closing B",
    );
    let stats_remaining = real_shell_pixel_stats(&pixels_remaining);
    assert_eq!(
        stats_remaining.bar_band_hash,
        stats_a_restored.bar_band_hash
    );
    let geom_remaining = wait_active_window_widget(
        &ctx,
        &mut shell,
        |g| g == &geom_remaining,
        "settled active-window widget for remaining window A",
    );
    assert_eq!(geom_remaining.item_width, geom_a_restored.item_width);
    shell.assert_alive("after active-window close click");
    adapter.assert_alive("after active-window close click");

    // Kill the presentation worker while window A remains active. Foreign
    // toplevel handles and the shell connection survive the worker epoch.
    let pre_status = wait_quiet(&sess, "pre toplevel worker kill quiet");
    let pre_epoch: u64 = pre_status["epoch"].parse().expect("pre-kill epoch");
    let pre_worker: u32 = pre_status["worker_pid"]
        .parse()
        .expect("pre-kill worker pid");
    let pre_accepted = pre_status["accepted_connections"].clone();
    let pre_active = pre_status["active_connections"].clone();
    let pre_ids = pre_status["active_connection_ids"].clone();
    let pre_layout = parse_layer_layout(&pre_status).expect("pre-kill layer_layout");
    assert_eq!(pre_layout.len(), base_layout_len);
    let pre_scene = real_scene_layers(&sess);
    let (pre_hdr, pre_pixels) = wait_stable_output_with_header(
        &sess,
        1,
        STEP_BOUND,
        |pixels| {
            let stats = real_shell_pixel_stats(pixels);
            stats.bar_band_hash == stats_a_restored.bar_band_hash
                && render_with_bar_ok(pixels, &empty)
        },
        "pre-kill active window A output",
    );
    assert_eq!(pre_hdr.epoch, pre_epoch);
    let pre_stats = real_shell_pixel_stats(&pre_pixels);
    let pre_commits = pre_status["commits"].clone();
    let pre_scene_gen = pre_status["scene_generation"].clone();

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
    assert!(
        recovered_status["accepted_connections"]
            .parse::<u64>()
            .is_ok_and(|count| pre_accepted.parse::<u64>().is_ok_and(|pre| count >= pre)),
        "accepted_connections must not regress across worker recovery: pre={pre_accepted} recovered={}",
        recovered_status["accepted_connections"]
    );
    assert_eq!(recovered_status["active_connections"], pre_active);
    assert_eq!(recovered_status["active_connection_ids"], pre_ids);
    assert_eq!(
        parse_usable_area(&recovered_status).unwrap(),
        REAL_SHELL_USABLE_AREA
    );
    assert_eq!(shell.pid, shell_pid);
    shell.assert_alive("post worker recovery with active window");
    adapter.assert_alive("post worker recovery with active window");
    let (rec_hdr, rec_pixels) = wait_stable_output_with_header(
        &sess,
        epoch1,
        STEP_BOUND,
        |pixels| {
            let stats = real_shell_pixel_stats(pixels);
            stats.bar_band_hash == pre_stats.bar_band_hash && render_with_bar_ok(pixels, &empty)
        },
        "recovered active window A output",
    );
    assert!(rec_hdr.epoch >= epoch1);
    assert_eq!(rec_hdr.pid, recovered_worker);
    let rec_stats = real_shell_pixel_stats(&rec_pixels);
    assert_eq!(
        rec_stats.bar_band_hash, pre_stats.bar_band_hash,
        "active-window bar band hash across worker recovery"
    );
    let geom_recovered = wait_active_window_widget(
        &ctx,
        &mut shell,
        |g| g.item_visible && g.item_width == geom_a_restored.item_width,
        "active-window widget survives worker recovery",
    );
    assert_eq!(geom_recovered.item_width, geom_a_restored.item_width);
    assert_eq!(geom_recovered, geom_remaining);
    let (_, windows_recovered) = wait_court_windows(
        &sess,
        |windows| {
            windows.len() == 1
                && windows[0].id == win_a_id
                && windows[0].focused
                && windows[0].visible
        },
        "window A still present and focused after worker recovery",
    );
    assert_eq!(windows_recovered[0].id, win_a_id);
    client_a
        .pump(Duration::from_millis(150))
        .expect("pump window A after worker recovery");
    assert_eq!(
        client_a.close_count(),
        0,
        "no stale close to surviving window across worker recovery"
    );
    let detect_us: u64 = recovered_status["last_detect_us"].parse().unwrap_or(0);
    let recover_us: u64 = recovered_status["last_recover_us"].parse().unwrap_or(0);
    let pixels_equal = rec_pixels == pre_pixels;
    let commits_changed = recovered_status["commits"] != pre_commits;
    let scene_gen_changed = recovered_status["scene_generation"] != pre_scene_gen;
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
            "recovered active-window pixels differ from pre-kill (pre_hash={:#018x}, recovered_hash={:#018x}, diff_pixels={diff_pixels}) with no client commit and identical layer/scene state",
            pre_stats.hash,
            rec_stats.hash
        );
    }

    // Drop the final window: ActiveWindow hides with zero width again.
    drop(client_a);
    wait_court_windows(
        &sess,
        |windows| windows.is_empty(),
        "omarchy-state empty after dropping final window",
    );
    let final_hidden = wait_active_window_widget(
        &ctx,
        &mut shell,
        |g| !g.item_visible && g.item_width == 0 && !g.visible && g.width == 0,
        "active-window widget hides with no windows",
    );
    let (_, final_pixels) = wait_stable_output_with_header(
        &sess,
        epoch1,
        STEP_BOUND,
        |pixels| {
            let stats = real_shell_pixel_stats(pixels);
            stats.bar_band_hash == baseline_stats.bar_band_hash
                && render_with_bar_ok(pixels, &empty)
        },
        "final hidden active-window output returns to baseline",
    );
    let final_stats = real_shell_pixel_stats(&final_pixels);
    assert_eq!(final_stats.bar_band_hash, baseline_stats.bar_band_hash);
    assert_eq!(final_hidden.item_width, 0);
    shell.assert_alive("final active-window shell");
    adapter.assert_alive("final active-window adapter");

    let log_summary = real_shell_log_summary(
        &shell,
        "real unmodified Omarchy shell ToplevelManager court",
    );
    let mut full_log = fs::read_to_string(&shell.log_path).unwrap_or_default();
    if !full_log.ends_with('\n') {
        full_log.push('\n');
    }
    full_log.push_str(&fs::read_to_string(&shell.out_path).unwrap_or_default());
    let lower_log = full_log.to_ascii_lowercase();
    assert_eq!(
        log_summary.hyprland_unset, 0,
        "HYPRLAND_INSTANCE_SIGNATURE must be set for the unmodified shell"
    );
    assert_eq!(
        log_summary.hyprland_ipc_errors, 0,
        "Quickshell.Hyprland IPC requests must not error with the adapter serving sockets; log={full_log}"
    );
    assert_eq!(log_summary.hyprland_missing(), 0);
    assert!(
        !lower_log.contains("unable to find hyprland socket"),
        "shell log must not report a missing hyprland socket; log={full_log}"
    );
    assert_eq!(
        log_summary.hyprland_toplevel_mapping, 0,
        "Quickshell must not warn that hyprland-toplevel-mapping-v1 is unsupported; log={full_log}"
    );
    assert_eq!(
        log_summary.hyprland_focus_grab, 0,
        "Quickshell must not warn that hyprland_focus_grab_v1 is unsupported; log={full_log}"
    );
    assert_eq!(
        log_summary.global_shortcut_protocol, 0,
        "Quickshell must not warn that hyprland_global_shortcuts_v1 is unsupported; log={full_log}"
    );
    assert_eq!(
        log_summary.idle_notify, 0,
        "Quickshell must not warn that ext-idle-notify-v1 is unsupported; log={full_log}"
    );
    assert_eq!(
        log_summary.hyprctl, 0,
        "private-path bounded hyprctl shim must remove missing-hyprctl warnings; log={full_log}"
    );
    let foreign_toplevel_warnings = log_line_count(
        &full_log,
        &[
            "foreign-toplevel",
            "foreign_toplevel",
            "toplevelmanager",
            "toplevel manager",
        ],
    );

    // Clean teardown.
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
    adapter.terminate();
    wait_proc_gone(adapter_pid, STEP_BOUND).expect("compat-hypr adapter reaped");
    sess.quit();
    wait_proc_gone(sess.pid, STEP_BOUND).expect("authority reaped");
    wait_proc_gone(last_worker, STEP_BOUND).expect("worker reaped");

    assert!(
        started.elapsed() < Duration::from_secs(240),
        "real-shell ToplevelManager court exceeded bounded duration: {:?}",
        started.elapsed()
    );

    let summary = format!(
        "real-shell-toplevel-manager PASS backend=software-headless shell_path={REAL_SHELL_PATH} quickshell_version={quickshell_version}\n\
         test=unmodified_omarchy_shell_toplevel_manager_tracks_active_window\n\
         result=PASS\n\
         backend=software-headless output=320x240 backend_scope=software-headless-only\n\
         shell=unmodified-omarchy-shell shell_path={REAL_SHELL_PATH} shell_pid={shell_pid}\n\
         signature={HYPR_SIGNATURE} adapter_pid={adapter_pid}\n\
         theme={THEME_PATH} base_layer_count={base_layout_len} usable_area=0,26,320,214\n\
         accepted_connections_initial={initial_accepted} active_connections_initial={initial_active} active_connection_ids_initial={initial_ids}\n\
         widget_id={ACTIVE_WINDOW_ID} enable_plugin_ipc=ok section={}\n\
         baseline_hidden_geometry={baseline_geometry_text}\n\
         baseline_output_hash={:#018x} baseline_bar_band_hash={:#018x} pre_enable_bar_band_hash={:#018x} hidden_widget_bar_unchanged=true\n\
         window_a_id={win_a_id} window_a_key={win_a_key} window_a_title={ACTIVE_TITLE_A} window_a_app_id={ACTIVE_APP_A}\n\
         active_a_slot_geometry={},{},{},{} active_a_item_width={} active_a_item_height={}\n\
         active_a_output_hash={:#018x} active_a_bar_band_hash={:#018x} active_a_bar_changed_from_baseline=true\n\
         title_a_long={ACTIVE_TITLE_A_LONG} title_a_long_item_width={} width_delta={} title_a_long_output_hash={:#018x} title_a_long_bar_band_hash={:#018x} title_change_bar_changed=true\n\
         empty_title_app_id={ACTIVE_APP_A} empty_title_item_width={} empty_title_output_hash={:#018x} empty_title_bar_band_hash={:#018x} empty_title_fallback_bar_changed=true\n\
         app_id_long={ACTIVE_APP_A_LONG} app_id_long_item_width={} app_id_width_delta={} app_id_long_output_hash={:#018x} app_id_long_bar_band_hash={:#018x} app_id_change_bar_changed=true\n\
         restored_title_item_width={} restored_bar_band_hash={:#018x}\n\
         window_b_id={win_b_id} window_b_key={win_b_key} window_b_title={ACTIVE_TITLE_B} window_b_app_id={ACTIVE_APP_B}\n\
         active_b_slot_geometry={},{},{},{} active_b_item_width={} active_b_item_height={}\n\
         active_b_output_hash={:#018x} active_b_bar_band_hash={:#018x} active_b_width_delta_from_a={}\n\
         pointer_move={click_x},{click_y} pointer_focus={pointer_focus} bar_key={bar_key} panel_key={panel_key} close_click={close_click_status} close_via={close_via}\n\
         close_click_note={close_click_note}\n\
         window_b_close_request=ok window_b_close_count={} remaining_window_a_id={win_a_id} remaining_item_width={} remaining_bar_band_hash={:#018x}\n\
         pre_kill_epoch={pre_epoch} pre_kill_worker_pid={pre_worker} pre_kill_accepted_connections={pre_accepted} pre_kill_active_connections={pre_active} pre_kill_active_connection_ids={pre_ids}\n\
         pre_kill_output_hash={:#018x} pre_kill_bar_band_hash={:#018x}\n\
         recovery_epoch={epoch1} recovery_worker_pid={recovered_worker} recovery_epoch_advanced=true\n\
         recovery_shell_pid_unchanged=true recovery_adapter_pid_unchanged=true\n\
         recovery_accepted_connections={} recovery_active_connections={} recovery_active_connection_ids={}\n\
         recovery_output_epoch={} recovery_output_pid={} recovery_output_hash={:#018x} recovery_bar_band_hash={:#018x}\n\
         recovery_pixels_equal={pixels_equal} recovery_output_diff_pixels={diff_pixels} recovery_commits_changed={commits_changed} recovery_scene_generation_changed={scene_gen_changed}\n\
         recovery_detect_us={detect_us} recovery_recover_us={recover_us}\n\
         recovery_widget_item_width={} recovery_widget_matches_pre_geometry=true recovery_window_a_present=true recovery_stale_close_count=0\n\
         final_widget_hidden_geometry={final_hidden:?}\n\
         final_output_hash={:#018x} final_bar_band_hash={:#018x} final_bar_matches_baseline=true\n\
         shell_log_clean=true warn_hyprland_instance_signature_unset={} warn_hyprland_ipc_errors={} warn_hyprland_toplevel_mapping={} warn_hyprland_focus_grab={} warn_idle_notify={} warn_global_shortcut_protocol={} warn_foreign_toplevel_toplevelmanager={foreign_toplevel_warnings}\n\
         warn_hyprctl_missing={} warn_dbus_unavailable={} warn_pipewire_unavailable={} warn_network_unavailable={} warn_python3_missing={} warn_inotifywait_missing={} warn_theme_state_missing={} warn_qt_abi_mismatch={}\n\
         toplevel_manager_binding_proof=omarchy.active-window widget enabled via real shell IPC tracked title/app_id/active focus/close/hide through Quickshell ToplevelManager; no internal protocol logs claimed\n\
         non_claim_protocols=bounded hyprland_global_shortcuts_v1 registration implemented (warning asserted 0); bounded hyprland_focus_grab_v1 implemented; hyprland-toplevel-mapping-v1 warning asserted 0; combined real-shell+Lua adapter live global-shortcut trigger not exercised (shell runs with hypr IPC adapter only); no full shell certification; only software-headless 320x240\n\
         non_claim_services=no DBus/PipeWire/NetworkManager/UPower/PAM/polkit/network/audio/tray; no python collectors; no physical GPU/DRM/input/seat/login; bounded external hyprctl shim via private PATH symlink (no general hyprctl or physical devices)\n\
         non_claim_menu=menu not exercised in this focused ToplevelManager court\n\
         shell_descendant_count={descendant_count} shell_children_reaped=true shell_gone=true adapter_gone=true session_quit=true\n\
         elapsed_ms={}\n",
        hidden.section,
        baseline_stats.hash,
        baseline_stats.bar_band_hash,
        pre_enable_stats.bar_band_hash,
        geom_a.x,
        geom_a.y,
        geom_a.width,
        geom_a.height,
        geom_a.item_width,
        geom_a.item_height,
        stats_a.hash,
        stats_a.bar_band_hash,
        geom_a_long.item_width,
        geom_a_long.item_width - geom_a.item_width,
        stats_a_long.hash,
        stats_a_long.bar_band_hash,
        geom_a_app.item_width,
        stats_a_app.hash,
        stats_a_app.bar_band_hash,
        geom_app_long.item_width,
        geom_app_long.item_width - geom_a_app.item_width,
        stats_app_long.hash,
        stats_app_long.bar_band_hash,
        geom_a_restored.item_width,
        stats_a_restored.bar_band_hash,
        geom_b.x,
        geom_b.y,
        geom_b.width,
        geom_b.height,
        geom_b.item_width,
        geom_b.item_height,
        stats_b.hash,
        stats_b.bar_band_hash,
        geom_b.item_width - geom_a_restored.item_width,
        window_b_close_count,
        geom_remaining.item_width,
        stats_remaining.bar_band_hash,
        pre_stats.hash,
        pre_stats.bar_band_hash,
        recovered_status["accepted_connections"],
        recovered_status["active_connections"],
        recovered_status["active_connection_ids"],
        rec_hdr.epoch,
        rec_hdr.pid,
        rec_stats.hash,
        rec_stats.bar_band_hash,
        geom_recovered.item_width,
        final_stats.hash,
        final_stats.bar_band_hash,
        log_summary.hyprland_unset,
        log_summary.hyprland_ipc_errors,
        log_summary.hyprland_toplevel_mapping,
        log_summary.hyprland_focus_grab,
        log_summary.idle_notify,
        log_summary.global_shortcut_protocol,
        log_summary.hyprctl,
        log_summary.dbus,
        log_summary.pipewire,
        log_summary.network,
        log_summary.python3,
        log_summary.inotifywait,
        log_summary.theme_state,
        log_summary.qt_abi,
        started.elapsed().as_millis(),
    );
    write_artifact("real-omarchy-shell-toplevel-manager", &summary);
    copy_artifact_log("toplevel-qs.out", &shell.out_path);
    copy_artifact_log("toplevel-qs.err", &shell.log_path);
    copy_artifact_log("toplevel-adapter.log", &adapter.log_path);
    copy_artifact_log("toplevel-adapter.err", &adapter.proc.out_path);
}

// ---------------------------------------------------------------------------
// Unmodified Omarchy shell Hyprland focus-grab popup outside-click court
// ---------------------------------------------------------------------------

#[ignore = "run via ./lab/run omarchy-court (requires quickshell 0.3.2, the pinned unmodified Omarchy shell tree and the pikes-compat-hypr binary in the lab image)"]
#[test]
fn unmodified_omarchy_shell_focus_grab_dock_menu_outside_click() {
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
    let mut adapter = HyprAdapterProc::spawn(&sess, HYPR_SIGNATURE);
    let adapter_pid = adapter.proc.pid;
    assert_eq!(adapter.request("j/status"), HYPR_STATUS_JSON);

    let (mut shell, ctx) = spawn_real_omarchy_shell_with_signature(&sess, Some(HYPR_SIGNATURE));
    let (initial_status, initial_layout) =
        wait_real_shell_base_hypr(&sess, &mut shell, 5, STEP_BOUND);
    shell.assert_alive("initial unmodified Omarchy shell for focus-grab court");
    let shell_pid = shell.pid;
    let base_layer_count = initial_layout.len();
    assert_eq!(base_layer_count, 5);
    assert_eq!(
        parse_usable_area(&initial_status).unwrap(),
        REAL_SHELL_USABLE_AREA
    );
    let base_info =
        assert_base_layers_with_ipc(&initial_layout, &initial_status, "focus-grab shell base");
    let dock = base_info.dock.clone();
    let dock_key = dock.key();
    // Empty workspace dock: only the apps slot is centered in the dock body
    // (slot = 48px + 3px gap, iconInset 6, iconSize 36 at fontScale 1).
    let click_x = dock.x + (dock.width as i32) / 2;
    let click_y = dock.y + dock.height as i32 - (48 + 3) + 24;
    let outside_x = dock.x + (dock.width as i32) / 2;
    let outside_y = dock.y - 4;

    align_away_from_minute_rollover();
    let (_, baseline_pixels) = wait_real_shell_base_render(
        &sess,
        &ctx,
        &shell,
        &empty,
        "baseline real-shell render for focus grab",
    );
    let baseline_stats = real_shell_pixel_stats(&baseline_pixels);
    assert_real_shell_render(
        &baseline_pixels,
        &empty,
        &baseline_stats,
        true,
        "baseline focus-grab shell render",
    );
    assert_eq!(sess.status()["focus_grab_active"], "0");

    // Right-click the dock apps slot: DockWindow opens its settings menu and
    // the unmodified shell activates HyprlandFocusGrab on the dock surface.
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-move {click_x} {click_y}"),
    );
    wait_pointer_focus(
        &sess,
        &dock_key,
        (click_x, click_y),
        T,
        "dock pointer focus before opening menu",
        Some((&ctx, &shell)),
    );
    let open_press = ctl_ok(&sess, "synthetic-pointer-button 273 pressed");
    assert!(
        !open_press.contains("consumed"),
        "dock right click must reach the shell: {open_press}"
    );
    ctl_ok(&sess, "synthetic-pointer-button 273 released");
    sess.wait_status(
        |s| s.get("focus_grab_active").is_some_and(|v| v == "1"),
        T,
        "real shell focus grab active after dock menu opens",
    );
    let open_status = sess.status();
    let open_grabs = open_status["focus_grab_grabs"].clone();
    let (_, open_pixels) = wait_stable_output_with_header(
        &sess,
        1,
        STEP_BOUND,
        |pixels| {
            let stats = real_shell_pixel_stats(pixels);
            stats.hash != baseline_stats.hash && render_with_bar_ok(pixels, &empty)
        },
        "dock menu open output change",
    );
    let open_stats = real_shell_pixel_stats(&open_pixels);
    assert_ne!(open_stats.hash, baseline_stats.hash);
    let open_diff_pixels = baseline_pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(open_pixels.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert!(open_diff_pixels > 0, "dock menu must change output pixels");
    shell.assert_alive("dock menu open");

    // Synthetic left click outside the whitelisted dock surface on the
    // background strip clears the real shell's HyprlandFocusGrab; the shell
    // receives `cleared`, closes the menu via QML onCleared, and the output
    // returns byte-exact to baseline without any shell hide IPC.
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-move {outside_x} {outside_y}"),
    );
    let outside_status = sess.status();
    let outside_pointer_focus = outside_status["pointer_focus"].clone();
    assert_ne!(
        outside_pointer_focus, dock_key,
        "outside click must not target the whitelisted dock surface"
    );
    let outside_press = ctl_ok(&sess, "synthetic-pointer-button 272 pressed");
    assert!(
        outside_press.contains("consumed"),
        "outside focus-grab click must be consumed: {outside_press}"
    );
    ctl_ok(&sess, "synthetic-pointer-button 272 released");
    sess.wait_status(
        |s| s.get("focus_grab_active").is_some_and(|v| v == "0"),
        T,
        "focus grab cleared by outside click",
    );
    let (_, closed_pixels) = wait_stable_output_with_header(
        &sess,
        1,
        STEP_BOUND,
        |pixels| pixels == baseline_pixels.as_slice(),
        "dock menu closed output returns baseline",
    );
    assert_eq!(closed_pixels, baseline_pixels);
    let closed_stats = real_shell_pixel_stats(&closed_pixels);
    assert_eq!(closed_stats.hash, baseline_stats.hash);
    shell.assert_alive("dock menu closed by outside click");

    // Reopen through the same real dock menu and then SIGKILL the presentation
    // worker while the popup/grab is active; authority-owned grab state must
    // survive recovery and the outside click must still dismiss the popup.
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-move {click_x} {click_y}"),
    );
    wait_pointer_focus(
        &sess,
        &dock_key,
        (click_x, click_y),
        T,
        "dock pointer focus before reopening menu",
        Some((&ctx, &shell)),
    );
    ctl_ok(&sess, "synthetic-pointer-button 273 pressed");
    ctl_ok(&sess, "synthetic-pointer-button 273 released");
    sess.wait_status(
        |s| s.get("focus_grab_active").is_some_and(|v| v == "1"),
        T,
        "real shell focus grab active after reopen",
    );
    let (_, reopen_pixels) = wait_stable_output_with_header(
        &sess,
        1,
        STEP_BOUND,
        |pixels| {
            let stats = real_shell_pixel_stats(pixels);
            stats.hash != baseline_stats.hash && render_with_bar_ok(pixels, &empty)
        },
        "dock menu reopen output change",
    );
    let reopen_stats = real_shell_pixel_stats(&reopen_pixels);
    let pre_kill_epoch = sess.epoch();
    let pre_kill_worker = sess.worker_pid();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(pre_kill_epoch + 1, T);
    sess.wait_status(
        |s| s.get("focus_grab_active").is_some_and(|v| v == "1"),
        T,
        "grab active after worker recovery",
    );
    let (recovered_hdr, recovered_pixels) = wait_stable_output_with_header(
        &sess,
        pre_kill_epoch + 1,
        STEP_BOUND,
        |pixels| {
            let stats = real_shell_pixel_stats(pixels);
            stats.hash != baseline_stats.hash && render_with_bar_ok(pixels, &empty)
        },
        "dock menu persisted across worker recovery",
    );
    let recovered_stats = real_shell_pixel_stats(&recovered_pixels);
    assert_eq!(sess.status()["focus_grab_active"], "1");
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-move {outside_x} {outside_y}"),
    );
    let recovered_outside = ctl_ok(&sess, "synthetic-pointer-button 272 pressed");
    assert!(
        recovered_outside.contains("consumed"),
        "outside click after recovery must be consumed: {recovered_outside}"
    );
    ctl_ok(&sess, "synthetic-pointer-button 272 released");
    sess.wait_status(
        |s| s.get("focus_grab_active").is_some_and(|v| v == "0"),
        T,
        "focus grab cleared after worker recovery",
    );
    let (_, final_pixels) = wait_stable_output_with_header(
        &sess,
        pre_kill_epoch + 1,
        STEP_BOUND,
        |pixels| pixels == baseline_pixels.as_slice(),
        "post-recovery outside click returns baseline",
    );
    assert_eq!(final_pixels, baseline_pixels);
    shell.assert_alive("final unmodified Omarchy shell focus grab court");
    adapter.assert_alive("final compat-hypr adapter focus grab court");

    let log_summary =
        real_shell_log_summary(&shell, "real unmodified Omarchy shell focus-grab court");
    let mut full_log = fs::read_to_string(&shell.log_path).unwrap_or_default();
    if !full_log.ends_with('\n') {
        full_log.push('\n');
    }
    full_log.push_str(&fs::read_to_string(&shell.out_path).unwrap_or_default());
    assert_eq!(
        log_summary.hyprland_unset, 0,
        "HYPRLAND_INSTANCE_SIGNATURE must be set for the unmodified shell"
    );
    assert_eq!(
        log_summary.hyprland_ipc_errors, 0,
        "Quickshell.Hyprland IPC requests must not error with the adapter serving sockets; log={full_log}"
    );
    assert_eq!(
        log_summary.hyprland_toplevel_mapping, 0,
        "Quickshell must not warn that hyprland-toplevel-mapping-v1 is unsupported; log={full_log}"
    );
    assert_eq!(
        log_summary.hyprland_focus_grab, 0,
        "Quickshell must not warn that hyprland_focus_grab_v1 is unsupported; log={full_log}"
    );
    assert_eq!(
        log_summary.global_shortcut_protocol, 0,
        "Quickshell must not warn that hyprland_global_shortcuts_v1 is unsupported; log={full_log}"
    );
    assert_eq!(
        log_summary.idle_notify, 0,
        "Quickshell must not warn that ext-idle-notify-v1 is unsupported; log={full_log}"
    );
    assert_eq!(
        log_summary.hyprctl, 0,
        "private-path bounded hyprctl shim must remove missing-hyprctl warnings; log={full_log}"
    );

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
    adapter.terminate();
    wait_proc_gone(adapter_pid, STEP_BOUND).expect("compat-hypr adapter reaped");
    sess.quit();
    wait_proc_gone(sess.pid, STEP_BOUND).expect("authority reaped");
    wait_proc_gone(last_worker, STEP_BOUND).expect("worker reaped");
    assert!(
        started.elapsed() < Duration::from_secs(240),
        "real-shell focus-grab court exceeded bounded duration: {:?}",
        started.elapsed()
    );

    let reopen_matches_open = reopen_stats.hash == open_stats.hash;
    let recovered_equal = recovered_stats.hash == reopen_stats.hash;
    let summary = format!(
        "real-shell-focus-grab PASS backend=software-headless shell_path={REAL_SHELL_PATH} quickshell_version={quickshell_version}\n\
         test=unmodified_omarchy_shell_focus_grab_dock_menu_outside_click\n\
         result=PASS\n\
         backend=software-headless output=320x240 backend_scope=software-headless-only\n\
         shell=unmodified-omarchy-shell shell_path={REAL_SHELL_PATH} shell_pid={shell_pid}\n\
         signature={HYPR_SIGNATURE} adapter_pid={adapter_pid}\n\
         theme={THEME_PATH} base_layer_count={base_layer_count} usable_area=0,26,320,214\n\
         dock_key={dock_key} dock_geometry={},{},{},{}\n\
         dock_menu_open=ok open_pointer_click={click_x},{click_y} open_press={open_press}\n\
         focus_grab_active_on_open={} focus_grab_grabs_on_open={open_grabs}\n\
         baseline_output_hash={:#018x} open_output_hash={:#018x} open_diff_pixels={open_diff_pixels}\n\
         outside_pointer_move={outside_x},{outside_y} outside_pointer_focus={outside_pointer_focus} outside_press={outside_press}\n\
         outside_click_cleared=true focus_grab_active_after_outside=0\n\
         closed_output_hash={:#018x} closed_matches_baseline=true closed_diff_pixels=0\n\
         reopen_menu=ok reopen_output_hash={:#018x} reopen_matches_open={}\n\
         pre_kill_epoch={pre_kill_epoch} pre_kill_worker_pid={pre_kill_worker} recovery_epoch={} recovery_worker_pid={} recovery_epoch_advanced=true\n\
         focus_grab_active_after_recovery=1 recovery_output_hash={:#018x} recovery_matches_reopen={recovered_equal}\n\
         post_recovery_outside_press={recovered_outside} post_recovery_focus_grab_active=0 final_output_hash={:#018x} final_matches_baseline=true\n\
         shell_log_clean=true warn_hyprland_instance_signature_unset={} warn_hyprland_ipc_errors={} warn_hyprland_toplevel_mapping={} warn_hyprland_focus_grab={} warn_idle_notify={} warn_global_shortcut_protocol={}\n\
         warn_hyprctl_missing={} warn_dbus_unavailable={} warn_pipewire_unavailable={} warn_network_unavailable={} warn_python3_missing={} warn_inotifywait_missing={} warn_theme_state_missing={} warn_qt_abi_mismatch={}\n\
         popup_proof=dock settings menu opened by real shell synthetic right click; outside synthetic click consumed by authority focus grab and shell cleared closed menu without shell hide IPC\n\
         worker_recovery=grab active across worker SIGKILL epoch {pre_kill_epoch}->{}; outside click still closed menu\n\
         non_claim_protocols=bounded hyprland_global_shortcuts_v1 registration implemented (warning asserted 0); hyprland_focus_grab_v1 bounded authority subset exercised through unmodified shell dock menu; combined real-shell+Lua adapter live global-shortcut trigger not exercised (shell runs with hypr IPC adapter only); no full shell certification\n\
         non_claim_services=no DBus/PipeWire/NetworkManager/UPower/PAM/polkit/network/audio/tray; no python collectors; no physical GPU/DRM/input/seat/login; software-headless 320x240 only\n\
         shell_descendant_count={descendant_count} shell_children_reaped=true shell_gone=true adapter_gone=true session_quit=true\n\
         elapsed_ms={}\n",
        dock.x, dock.y, dock.width, dock.height,
        open_status["focus_grab_active"],
        baseline_stats.hash, open_stats.hash,
        closed_stats.hash,
        reopen_stats.hash, recover_eq(reopen_matches_open),
        recovered_hdr.epoch, recovered_hdr.pid,
        recovered_stats.hash,
        baseline_stats.hash,
        log_summary.hyprland_unset, log_summary.hyprland_ipc_errors,
        log_summary.hyprland_toplevel_mapping, log_summary.hyprland_focus_grab,
        log_summary.idle_notify,
        log_summary.global_shortcut_protocol,
        log_summary.hyprctl, log_summary.dbus, log_summary.pipewire,
        log_summary.network, log_summary.python3, log_summary.inotifywait,
        log_summary.theme_state, log_summary.qt_abi,
        recovered_hdr.epoch,
        started.elapsed().as_millis(),
    );
    let _ = &mut shell;
    let _ = &mut adapter;
    write_artifact("real-omarchy-shell-focus-grab", &summary);
    copy_artifact_log("focus-grab-qs.out", &shell.out_path);
    copy_artifact_log("focus-grab-qs.err", &shell.log_path);
    copy_artifact_log("focus-grab-adapter.log", &adapter.log_path);
    copy_artifact_log("focus-grab-adapter.err", &adapter.proc.out_path);
}

fn recover_eq(value: bool) -> &'static str {
    if value {
        "true"
    } else {
        "false"
    }
}

// ---------------------------------------------------------------------------
// Unmodified Omarchy shell + external real-Lua adapter live global shortcut
// ---------------------------------------------------------------------------

const LUA_PINNED_CONFIG: &str = "/usr/share/omarchy/config/hypr";
const LUA_PINNED_TERM_LIST: &str =
    "/usr/share/omarchy/default/xdg-terminal-exec/hyprland-xdg-terminals.list";
/// `parse_key_token("SPACE")` in `src/compat_adapter/protocol.rs` -> 57.
const KEY_SPACE: u32 = 57;
/// XKB Escape keycode routed to the exclusive menu layer.
const KEY_ESCAPE: u32 = 1;
/// XKB Mod4 (Super) bit, matching `pikes::core::bindings::MOD_SUPER`.
const MOD_SUPER: u32 = 1 << 6;
const MOD_CTRL: u32 = 1 << 2;
const KEY_S: u32 = 31;
const KEY_V: u32 = 47;
/// `code:49` in the pinned Omarchy binding: evdev keycode 41.
const KEY_CODE49: u32 = 41;

fn lua_write_executable(path: &Path, text: &str) {
    fs::write(path, text).expect("write executable fixture");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod fixture");
}

fn lua_sorted_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("read fixture config dir") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            lua_sorted_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn lua_config_digest(dir: &Path) -> (usize, usize, u64) {
    let mut files = Vec::new();
    lua_sorted_files(dir, &mut files);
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

fn lua_copy_tree(src: &Path, dst: &Path) -> usize {
    fs::create_dir_all(dst).expect("create fixture config dir");
    let mut count = 0usize;
    for entry in fs::read_dir(src).expect("read pinned config dir") {
        let entry = entry.expect("pinned config entry");
        let path = entry.path();
        let target = dst.join(entry.file_name());
        if path.is_dir() {
            count += lua_copy_tree(&path, &target);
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

struct LuaFixture {
    home: PathBuf,
    config: PathBuf,
    shell: PathBuf,
    bin_dir: PathBuf,
    omarchy_path: PathBuf,
    stub_log: PathBuf,
    config_files: usize,
    config_bytes: usize,
    config_hash: u64,
}

fn setup_lua_fixture(sess: &SessionProc) -> LuaFixture {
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
            .expect("create Lua fixture dir");
    }
    let config_dir = home.join(".config/hypr");
    let copied = lua_copy_tree(Path::new(LUA_PINNED_CONFIG), &config_dir);
    let (source_files, source_bytes, source_hash) = lua_config_digest(Path::new(LUA_PINNED_CONFIG));
    let (files, bytes, hash) = lua_config_digest(&config_dir);
    assert_eq!(copied, files);
    assert_eq!(
        (source_files, source_bytes, source_hash),
        (files, bytes, hash)
    );
    fs::copy(
        LUA_PINNED_TERM_LIST,
        home.join(".config/xdg-terminals.list"),
    )
    .expect("copy pinned terminal preference list");
    assert_eq!(
        fs::read(LUA_PINNED_TERM_LIST).expect("read pinned terminal list"),
        fs::read(home.join(".config/xdg-terminals.list")).expect("read copied terminal list")
    );
    lua_write_executable(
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
    lua_write_executable(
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
    LuaFixture {
        home,
        config: config_dir.join("hyprland.lua"),
        shell,
        bin_dir,
        omarchy_path: stubs.root,
        stub_log: stubs.record,
        config_files: files,
        config_bytes: bytes,
        config_hash: hash,
    }
}

fn assert_startup_stubs(fx: &LuaFixture) {
    wait_until(
        || {
            fs::read_to_string(&fx.stub_log)
                .map(|text| {
                    text.contains("CMD:omarchy-hook post-boot")
                        && text
                            .contains("CMD:systemctl --user start omarchy-browser-prewarm.service")
                        && text.contains("CMD:omarchy-launch-shell")
                })
                .unwrap_or(false)
        },
        T,
        "pinned autostart stub commands",
    )
    .expect("pinned autostart stub commands");
    let log = fs::read_to_string(&fx.stub_log).unwrap_or_default();
    for needle in [
        "CMD:omarchy-launch-shell",
        "CMD:omarchy-provision-first-run",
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

fn apply_lua_adapter_env(cmd: &mut Command, sess: &SessionProc, fx: &LuaFixture) {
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

struct LuaAdapterProc {
    child: Child,
    pid: u32,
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
            .stdin(Stdio::null())
            .stdout(Stdio::from(out_file))
            .stderr(Stdio::from(err_file));
        apply_lua_adapter_env(&mut cmd, sess, fx);
        let child = cmd.spawn().expect("spawn pikes-compat-lua");
        let pid = child.id();
        Self {
            child,
            pid,
            log_path: log.to_path_buf(),
            err_path: err,
            reaped: false,
        }
    }

    fn alive(&mut self) -> bool {
        !self.reaped && matches!(self.child.try_wait(), Ok(None))
    }

    fn log_text(&self) -> String {
        fs::read_to_string(&self.log_path).unwrap_or_default()
    }

    fn stderr_text(&self) -> String {
        fs::read_to_string(&self.err_path).unwrap_or_default()
    }

    fn terminate(&mut self) {
        if self.reaped {
            return;
        }
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait().expect("reap Lua adapter");
        self.reaped = true;
    }
}

impl Drop for LuaAdapterProc {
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

fn wait_lua_log_contains(log: &Path, needle: &str, what: &str) {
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

fn wait_lua_bindings_configured(
    sess: &SessionProc,
    adapter: &mut LuaAdapterProc,
    expected: (u64, usize, usize, usize, usize),
    what: &str,
) -> BTreeMap<String, String> {
    let (generation, records, native, aliases, globals) = expected;
    let deadline = Instant::now() + STEP_BOUND;
    loop {
        if !adapter.alive() {
            panic!(
                "pikes-compat-lua exited before configured ({what}); log={:?} stderr={:?}",
                adapter.log_text(),
                adapter.stderr_text()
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
            return status;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for configured Lua adapter ({what}); status={status:?}; log={:?}",
                adapter.log_text()
            );
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn wait_menu_hidden_hypr_try(
    sess: &SessionProc,
    shell: &mut AppProc,
    base_layout: &[LayerLayoutEntry],
    timeout: Duration,
) -> Option<BTreeMap<String, String>> {
    let deadline = Instant::now() + timeout;
    let expected_text = base_layout.len().to_string();
    loop {
        shell.assert_alive("unmodified Omarchy menu hide with Hyprland IPC");
        let status = sess.status();
        let quiet = status.get("phase").is_some_and(|v| v == "running")
            && status.get("restoring").is_some_and(|v| v == "0")
            && status.get("in_flight").is_some_and(|v| v == "0")
            && status.get("pending_callbacks").is_some_and(|v| v == "0");
        let connections_ok = status.get("active_connections") == Some(&"1".to_string())
            && status.get("active_connection_ids") == Some(&"1".to_string());
        let layers_ok = status.get("layer_count") == Some(&expected_text)
            && status.get("layer_mapped") == Some(&expected_text)
            && status.get("layer_configured") == Some(&expected_text);
        if quiet
            && connections_ok
            && layers_ok
            && parse_usable_area(&status).ok() == Some(REAL_SHELL_USABLE_AREA)
        {
            if let Ok(layout) = parse_layer_layout(&status) {
                if layout.as_slice() == base_layout {
                    return Some(status);
                }
            }
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

struct MenuCloseEvidence {
    method: String,
    escape_response: String,
    pixels: Vec<u8>,
}

fn dismiss_menu_and_wait_baseline(
    sess: &SessionProc,
    shell: &mut AppProc,
    ctx: &RealShellCtx,
    base_layout: &[LayerLayoutEntry],
    baseline_pixels: &[u8],
    min_epoch: u64,
    what: &str,
) -> MenuCloseEvidence {
    let escape_response = synth_key(sess, KEY_ESCAPE);
    let (method, status) =
        if let Some(status) = wait_menu_hidden_hypr_try(sess, shell, base_layout, T) {
            ("synthetic_escape".to_string(), status)
        } else {
            let _ = qs_ipc_ok(ctx, &["shell", "hide", "omarchy.menu"], what);
            (
                "qs_ipc_hide_fallback".to_string(),
                wait_menu_hidden_hypr(sess, shell, base_layout, STEP_BOUND),
            )
        };
    assert_eq!(
        parse_layer_layout(&status).expect("hidden layer layout"),
        base_layout,
        "{what}: base layout restored"
    );
    let (_, pixels) = wait_stable_output_with_header(
        sess,
        min_epoch,
        STEP_BOUND,
        |pixels| pixels == baseline_pixels,
        what,
    );
    assert_eq!(pixels, baseline_pixels, "{what}: byte-exact baseline");
    MenuCloseEvidence {
        method,
        escape_response,
        pixels,
    }
}

fn diff_pixels_between(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len(), "pixel buffer length");
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(before, after)| before != after)
        .count()
}

fn diff_bar_pixels_between(a: &[u8], b: &[u8]) -> usize {
    let bar_len = OUTPUT_WIDTH as usize * REAL_SHELL_BAR_ROWS * 4;
    assert!(a.len() >= bar_len && b.len() >= bar_len, "bar band length");
    a[..bar_len]
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b[..bar_len].as_chunks::<4>().0.iter())
        .filter(|(before, after)| before != after)
        .count()
}

#[ignore = "run via ./lab/run omarchy-court (requires quickshell 0.3.2, the pinned unmodified Omarchy shell tree, the pikes-compat-hypr and pikes-compat-lua binaries and pinned Lua 5.5.1 in the lab image)"]
#[test]
fn unmodified_omarchy_shell_global_shortcut_opens_menu() {
    let started = Instant::now();
    let quickshell_version = quickshell_version_string();
    let lua_version = lua_version_string();
    assert!(
        lua_version.contains("Lua 5.5.1"),
        "pinned Lua 5.5.1 required, got: {lua_version:?}"
    );
    assert!(
        Path::new(REAL_SHELL_QML).exists(),
        "pinned unmodified Omarchy shell QML missing: {REAL_SHELL_QML}"
    );
    assert!(
        Path::new(&format!("{LUA_PINNED_CONFIG}/hyprland.lua")).exists(),
        "pinned Omarchy Lua config fixture missing"
    );
    let theme_path = Path::new(THEME_PATH);
    assert!(
        theme_path.exists(),
        "pinned Omarchy theme file missing: {THEME_PATH}"
    );
    let empty = expected_empty_output();

    let mut sess = SessionProc::launch_wm_with_theme(theme_path);
    sess.wait_epoch_running(1, T);

    let mut hypr_adapter = HyprAdapterProc::spawn(&sess, HYPR_SIGNATURE);
    let hypr_adapter_pid = hypr_adapter.proc.pid;
    assert_eq!(hypr_adapter.request("j/status"), HYPR_STATUS_JSON);

    let lua_base = sess.runtime_dir.join("lua-fixture");
    let fx = setup_lua_fixture(&sess);
    let lua_log = lua_base.join("adapter.log");
    let mut lua_adapter = LuaAdapterProc::spawn(&sess, &fx, &lua_log, 3000, "trusted");
    let lua_adapter_pid = lua_adapter.pid;
    let configured_status = wait_lua_bindings_configured(
        &sess,
        &mut lua_adapter,
        (1, 232, 86, 95, 51),
        "initial pinned Omarchy Lua config",
    );
    wait_lua_log_contains(
        &lua_log,
        "event lua_loaded lua_version=Lua 5.5",
        "real pinned Lua executed",
    );
    wait_lua_log_contains(
        &lua_log,
        "event install_ok reload=0 gen=1 records=232 native=86 aliases=95 skipped=20 duplicate_shadows=0 globals=51",
        "initial install_ok with pinned config globals",
    );
    wait_lua_log_contains(&lua_log, "event ready", "Lua adapter ready");
    assert_startup_stubs(&fx);
    assert_eq!(configured_status["bindings_mode"], "configured");
    assert_eq!(configured_status["bindings_records"], "232");
    assert_eq!(configured_status["bindings_native"], "86");
    assert_eq!(configured_status["bindings_aliases"], "95");
    assert_eq!(configured_status["bindings_globals"], "51");
    assert_eq!(configured_status["adapter_action_installed"], "1");

    let (mut shell, ctx) = spawn_real_omarchy_shell_with_signature(&sess, Some(HYPR_SIGNATURE));
    let (_initial_status, initial_layout) =
        wait_real_shell_base_hypr(&sess, &mut shell, 5, STEP_BOUND);
    let initial_status = wait_shell_startup_reloads(&sess);
    shell.assert_alive("initial unmodified Omarchy shell for global shortcut court");
    let shell_pid = shell.pid;
    assert_eq!(shell.pid, shell_pid);
    let base_layer_count = initial_layout.len();
    assert_eq!(base_layer_count, 5);
    assert_eq!(
        parse_usable_area(&initial_status).unwrap(),
        REAL_SHELL_USABLE_AREA
    );
    assert_eq!(initial_status["active_connections"], "1");
    assert_eq!(initial_status["active_connection_ids"], "1");
    assert_eq!(initial_status["global_shortcuts"], "46");
    assert!(
        initial_status
            .get("global_shortcut_managers")
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(0)
            >= 1,
        "real shell must register at least one global shortcuts manager: {initial_status:?}"
    );
    assert_eq!(initial_status["bindings_mode"], "configured");
    assert_eq!(initial_status["bindings_records"], "232");
    assert_eq!(initial_status["bindings_native"], "86");
    assert_eq!(initial_status["bindings_aliases"], "95");
    assert_eq!(initial_status["bindings_globals"], "51");
    assert_eq!(initial_status["bindings_rejected"], "0");
    let base_installs: u64 = initial_status["adapter_installs_ok"]
        .parse()
        .expect("base installs");
    let base_reloads: u64 = initial_status["adapter_reloads_ok"]
        .parse()
        .expect("base reloads");
    let base_generation: u64 = initial_status["bindings_generation"]
        .parse()
        .expect("base generation");
    assert!(base_installs >= 2, "expected startup reload(s)");
    assert_eq!(base_reloads, base_installs - 1);
    assert_eq!(base_generation, base_installs);
    assert_eq!(initial_status["adapter_installs_rejected"], "0");
    assert!(
        initial_layout
            .iter()
            .all(|entry| !menu_overlay_fields_ok(entry)),
        "menu overlay must be absent at baseline: {initial_layout:?}"
    );
    let base_info = assert_base_layers_with_ipc(
        &initial_layout,
        &initial_status,
        "global-shortcut shell base",
    );
    let expected_base_scene = expected_ipc_base_scene(&base_info);
    let base_scene = wait_real_scene_layers(
        &sess,
        |layers| layers == expected_base_scene.as_slice(),
        STEP_BOUND,
        "base layer stack for global shortcut court",
    );
    assert_eq!(base_scene, expected_base_scene);
    let base_layer_keys = initial_layout
        .iter()
        .map(|entry| format!("{}:{}:order={}", entry.layer, entry.key(), entry.order))
        .collect::<Vec<_>>()
        .join("|");

    align_away_from_minute_rollover();
    let (_, baseline_pixels) = wait_real_shell_base_render(
        &sess,
        &ctx,
        &shell,
        &empty,
        "baseline real-shell render for global shortcut court",
    );
    let baseline_stats = real_shell_pixel_stats(&baseline_pixels);
    assert_real_shell_render(
        &baseline_pixels,
        &empty,
        &baseline_stats,
        true,
        "baseline global-shortcut shell render",
    );

    // Real pinned Omarchy config installs SUPER+SPACE -> omarchy:menu.root via
    // the external Lua adapter; the unmodified shell registered that shortcut
    // over hyprland_global_shortcuts_v1. A synthetic Super+Space chord must
    // reach the shell's GlobalShortcut.pressed and open the real menu overlay
    // without any shell IPC summon.
    let open_started = Instant::now();
    shortcut(&sess, MOD_SUPER, KEY_SPACE);
    let menu_open_ms = open_started.elapsed().as_millis();
    let (open_status, open_layout, open_overlay) =
        wait_menu_open_hypr(&sess, &mut shell, &initial_layout, STEP_BOUND);
    assert_eq!(open_layout.len(), base_layer_count + 1);
    assert_menu_overlay_entry(&open_overlay, "global shortcut menu overlay");
    let open_overlay_key = open_overlay.key();
    let open_overlay_order = open_overlay.order;
    assert_eq!(open_status["global_shortcuts"], "46");
    assert_eq!(open_status["bindings_mode"], "configured");
    assert_eq!(open_status["bindings_records"], "232");
    assert_eq!(open_status["bindings_native"], "86");
    assert_eq!(open_status["bindings_aliases"], "95");
    assert_eq!(open_status["bindings_globals"], "51");
    let expected_open_scene = {
        let mut layers = base_scene.clone();
        layers.push(RealSceneLayer {
            stack_index: base_layer_count as u64,
            surface: open_overlay_key.clone(),
            kind: "overlay".to_string(),
            x: 0,
            y: 0,
            tile_w: u64::from(OUTPUT_WIDTH),
            tile_h: u64::from(OUTPUT_HEIGHT),
            src_w: u64::from(OUTPUT_WIDTH),
            src_h: u64::from(OUTPUT_HEIGHT),
        });
        layers
    };
    let open_scene = wait_real_scene_layers(
        &sess,
        |layers| layers == expected_open_scene.as_slice(),
        STEP_BOUND,
        "menu overlay scene from real global shortcut",
    );
    assert_eq!(open_scene, expected_open_scene);
    let (_, open_pixels) = wait_stable_output_with_header(
        &sess,
        1,
        STEP_BOUND,
        |pixels| menu_overlay_render_ok(pixels, &empty, baseline_stats.non_bg_total),
        "menu overlay render from real global shortcut",
    );
    let open_stats = real_shell_pixel_stats(&open_pixels);
    assert_real_shell_render(
        &open_pixels,
        &empty,
        &open_stats,
        false,
        "menu open from real global shortcut",
    );
    assert_menu_overlay_render(
        &open_stats,
        baseline_stats.non_bg_total,
        "menu open from real global shortcut",
    );
    let open_diff_pixels = diff_pixels_between(&baseline_pixels, &open_pixels);
    assert!(
        open_diff_pixels > 0 && open_stats.hash != baseline_stats.hash,
        "global shortcut menu must change the output frame: base={:#018x} open={:#018x}",
        baseline_stats.hash,
        open_stats.hash
    );
    shell.assert_alive("menu open from real global shortcut");

    let first_close = dismiss_menu_and_wait_baseline(
        &sess,
        &mut shell,
        &ctx,
        &initial_layout,
        &baseline_pixels,
        1,
        "menu closed after real global shortcut returns baseline",
    );
    let closed_stats = real_shell_pixel_stats(&first_close.pixels);
    assert_eq!(first_close.pixels, baseline_pixels);
    assert_eq!(closed_stats.hash, baseline_stats.hash);
    shell.assert_alive("menu closed by synthetic Escape or hide fallback");

    // Kill the presentation worker while bindings and global shortcuts are
    // active. Authority state, shell connection and both adapters must survive;
    // the same synthetic chord must open the menu again after recovery.
    let pre_status = wait_quiet(&sess, "pre-kill quiet for global shortcut court");
    let pre_epoch: u64 = pre_status["epoch"].parse().expect("pre-kill epoch");
    let pre_worker: u32 = pre_status["worker_pid"]
        .parse()
        .expect("pre-kill worker pid");
    let pre_accepted = pre_status["accepted_connections"].clone();
    let pre_active = pre_status["active_connections"].clone();
    let pre_ids = pre_status["active_connection_ids"].clone();
    assert_eq!(pre_status["bindings_mode"], "configured");
    assert_eq!(pre_status["global_shortcuts"], "46");
    let pre_layout = parse_layer_layout(&pre_status).expect("pre-kill layer layout");
    assert_eq!(pre_layout, initial_layout);
    let pre_scene = real_scene_layers(&sess);
    assert_eq!(pre_scene, base_scene);
    let (pre_hdr, pre_pixels) = wait_stable_output_with_header(
        &sess,
        pre_epoch,
        STEP_BOUND,
        |pixels| pixels == baseline_pixels.as_slice(),
        "pre-kill baseline output for global shortcut court",
    );
    assert_eq!(pre_hdr.epoch, pre_epoch);
    assert_eq!(pre_pixels, baseline_pixels);

    let kill_started = Instant::now();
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
    let recovery_wall_ms = kill_started.elapsed().as_millis();
    assert_eq!(recovered_status["epoch"], epoch1.to_string());
    let recovered_worker: u32 = recovered_status["worker_pid"]
        .parse()
        .expect("recovered worker pid");
    assert_ne!(recovered_worker, pre_worker);
    assert!(
        recovered_status["accepted_connections"]
            .parse::<u64>()
            .is_ok_and(|count| pre_accepted.parse::<u64>().is_ok_and(|pre| count >= pre)),
        "accepted_connections must not regress across worker recovery: pre={pre_accepted} recovered={}",
        recovered_status["accepted_connections"]
    );
    assert_eq!(recovered_status["active_connections"], pre_active);
    assert_eq!(recovered_status["active_connection_ids"], pre_ids);
    assert_eq!(recovered_status["bindings_mode"], "configured");
    assert_eq!(recovered_status["bindings_records"], "232");
    assert_eq!(recovered_status["bindings_native"], "86");
    assert_eq!(recovered_status["bindings_aliases"], "95");
    assert_eq!(recovered_status["bindings_globals"], "51");
    assert_eq!(recovered_status["bindings_rejected"], "0");
    assert_eq!(recovered_status["global_shortcuts"], "46");
    assert_eq!(recovered_status["adapter_connected"], "1");
    assert_eq!(
        recovered_status["adapter_installs_ok"],
        initial_status["adapter_installs_ok"]
    );
    assert_eq!(recovered_status["adapter_installs_rejected"], "0");
    assert_eq!(
        recovered_status["adapter_reloads_ok"],
        initial_status["adapter_reloads_ok"]
    );
    assert_eq!(
        recovered_status["bindings_generation"],
        initial_status["bindings_generation"]
    );
    assert_eq!(shell.pid, shell_pid);
    assert_eq!(hypr_adapter.proc.pid, hypr_adapter_pid);
    assert_eq!(lua_adapter.pid, lua_adapter_pid);
    assert!(proc_alive(shell_pid));
    assert!(proc_alive(hypr_adapter_pid));
    assert!(proc_alive(lua_adapter_pid));
    shell.assert_alive("post worker recovery for global shortcut court");
    hypr_adapter.assert_alive("post worker recovery for global shortcut court");
    assert!(
        lua_adapter.alive(),
        "Lua adapter must survive worker recovery"
    );
    assert_eq!(hypr_adapter.request("j/status"), HYPR_STATUS_JSON);
    let detect_us: u64 = recovered_status["last_detect_us"].parse().unwrap_or(0);
    let recover_us: u64 = recovered_status["last_recover_us"].parse().unwrap_or(0);
    let (rec_hdr, rec_pixels) = wait_stable_output_with_header(
        &sess,
        epoch1,
        STEP_BOUND,
        |pixels| pixels == baseline_pixels.as_slice(),
        "recovered baseline output for global shortcut court",
    );
    assert!(rec_hdr.epoch >= epoch1);
    assert_eq!(rec_hdr.pid, recovered_worker);
    assert_eq!(rec_pixels, baseline_pixels);
    let recovery_diff_pixels = diff_pixels_between(&baseline_pixels, &rec_pixels);

    let post_open_started = Instant::now();
    shortcut(&sess, MOD_SUPER, KEY_SPACE);
    let post_recovery_menu_open_ms = post_open_started.elapsed().as_millis();
    let (post_open_status, post_open_layout, post_overlay) =
        wait_menu_open_hypr(&sess, &mut shell, &pre_layout, STEP_BOUND);
    assert_eq!(post_open_layout.len(), base_layer_count + 1);
    assert_menu_overlay_entry(&post_overlay, "post-recovery global shortcut menu overlay");
    let post_overlay_key = post_overlay.key();
    let post_overlay_order = post_overlay.order;
    assert_eq!(post_open_status["global_shortcuts"], "46");
    assert_eq!(post_open_status["bindings_mode"], "configured");
    assert_eq!(post_open_status["bindings_records"], "232");
    assert_eq!(post_open_status["bindings_globals"], "51");
    let expected_post_open_scene = {
        let mut layers = base_scene.clone();
        layers.push(RealSceneLayer {
            stack_index: base_layer_count as u64,
            surface: post_overlay_key.clone(),
            kind: "overlay".to_string(),
            x: 0,
            y: 0,
            tile_w: u64::from(OUTPUT_WIDTH),
            tile_h: u64::from(OUTPUT_HEIGHT),
            src_w: u64::from(OUTPUT_WIDTH),
            src_h: u64::from(OUTPUT_HEIGHT),
        });
        layers
    };
    let post_open_scene = wait_real_scene_layers(
        &sess,
        |layers| layers == expected_post_open_scene.as_slice(),
        STEP_BOUND,
        "post-recovery menu overlay scene from real global shortcut",
    );
    assert_eq!(post_open_scene, expected_post_open_scene);
    let (_, post_open_pixels) = wait_stable_output_with_header(
        &sess,
        epoch1,
        STEP_BOUND,
        |pixels| menu_overlay_render_ok(pixels, &empty, baseline_stats.non_bg_total),
        "post-recovery menu overlay render from real global shortcut",
    );
    let post_open_stats = real_shell_pixel_stats(&post_open_pixels);
    assert_real_shell_render(
        &post_open_pixels,
        &empty,
        &post_open_stats,
        false,
        "post-recovery menu open from real global shortcut",
    );
    assert_menu_overlay_render(
        &post_open_stats,
        baseline_stats.non_bg_total,
        "post-recovery menu open from real global shortcut",
    );
    let post_open_diff_pixels = diff_pixels_between(&baseline_pixels, &post_open_pixels);
    assert!(
        post_open_diff_pixels > 0 && post_open_stats.hash != baseline_stats.hash,
        "post-recovery global shortcut menu must change the output frame: base={:#018x} open={:#018x}",
        baseline_stats.hash,
        post_open_stats.hash
    );

    let second_close = dismiss_menu_and_wait_baseline(
        &sess,
        &mut shell,
        &ctx,
        &pre_layout,
        &baseline_pixels,
        epoch1,
        "post-recovery menu closed returning baseline",
    );
    assert_eq!(second_close.pixels, baseline_pixels);
    let final_stats = real_shell_pixel_stats(&second_close.pixels);
    assert_eq!(final_stats.hash, baseline_stats.hash);
    shell.assert_alive("final unmodified Omarchy shell global shortcut court");
    hypr_adapter.assert_alive("final compat-hypr adapter global shortcut court");
    assert!(
        lua_adapter.alive(),
        "final Lua adapter global shortcut court"
    );

    let lua_log_text = lua_adapter.log_text();
    assert!(
        !lua_log_text.contains("install_rejected")
            && !lua_log_text.contains("config_error")
            && !lua_log_text.contains("socket_error"),
        "Lua adapter log must report a clean pinned-config install: {lua_log_text:?}"
    );
    let log_summary = real_shell_log_summary(
        &shell,
        "real unmodified Omarchy shell global shortcut court",
    );
    let mut full_log = fs::read_to_string(&shell.log_path).unwrap_or_default();
    if !full_log.ends_with('\n') {
        full_log.push('\n');
    }
    full_log.push_str(&fs::read_to_string(&shell.out_path).unwrap_or_default());
    assert_eq!(
        log_summary.hyprland_unset, 0,
        "HYPRLAND_INSTANCE_SIGNATURE must be set for the unmodified shell"
    );
    assert_eq!(
        log_summary.hyprland_ipc_errors, 0,
        "Quickshell.Hyprland IPC requests must not error; log={full_log}"
    );
    assert_eq!(
        log_summary.hyprland_toplevel_mapping, 0,
        "Quickshell must not warn that hyprland-toplevel-mapping-v1 is unsupported; log={full_log}"
    );
    assert_eq!(
        log_summary.hyprland_focus_grab, 0,
        "Quickshell must not warn that hyprland_focus_grab_v1 is unsupported; log={full_log}"
    );
    assert_eq!(
        log_summary.global_shortcut_protocol, 0,
        "Quickshell must not warn that hyprland_global_shortcuts_v1 is unsupported; log={full_log}"
    );
    assert_eq!(
        log_summary.idle_notify, 0,
        "Quickshell must not warn that ext-idle-notify-v1 is unsupported; log={full_log}"
    );
    assert_eq!(
        log_summary.hyprctl, 0,
        "private-path bounded hyprctl shim must remove missing-hyprctl warnings; log={full_log}"
    );

    // Clean teardown: Lua adapter, shell and its descendants, Hypr adapter,
    // authority and worker. No grandchildren or temp fixture processes remain.
    let lua_descendants = all_descendants(lua_adapter.pid);
    let lua_descendant_count = lua_descendants.len();
    let shell_descendants = all_descendants(shell.pid);
    let shell_descendant_count = shell_descendants.len();
    let last_worker = sess.worker_pid();
    lua_adapter.terminate();
    wait_proc_gone(lua_adapter_pid, STEP_BOUND).expect("Lua adapter reaped");
    for pid in &lua_descendants {
        if proc_alive(*pid) {
            let _ = kill_process(Pid::from_raw(*pid as i32).expect("pid"), Signal::KILL);
        }
        wait_proc_gone(*pid, STEP_BOUND).expect("Lua adapter descendant reaped");
    }
    shell.terminate();
    wait_proc_gone(shell.pid, STEP_BOUND).expect("unmodified Omarchy shell reaped");
    for pid in &shell_descendants {
        if proc_alive(*pid) {
            let _ = kill_process(Pid::from_raw(*pid as i32).expect("pid"), Signal::KILL);
        }
        wait_proc_gone(*pid, STEP_BOUND).expect("real shell descendant reaped");
    }
    hypr_adapter.terminate();
    wait_proc_gone(hypr_adapter_pid, STEP_BOUND).expect("compat-hypr adapter reaped");
    sess.quit();
    wait_proc_gone(sess.pid, STEP_BOUND).expect("authority reaped");
    wait_proc_gone(last_worker, STEP_BOUND).expect("worker reaped");

    assert!(
        started.elapsed() < Duration::from_secs(240),
        "real-shell global-shortcut court exceeded bounded duration: {:?}",
        started.elapsed()
    );

    let baseline_hash = baseline_stats.hash;
    let baseline_bar_hash = baseline_stats.bar_band_hash;
    let open_hash = open_stats.hash;
    let closed_hash = closed_stats.hash;
    let recovery_hash = real_shell_pixel_stats(&rec_pixels).hash;
    let post_open_hash = post_open_stats.hash;
    let final_hash = final_stats.hash;
    let first_close_method = &first_close.method;
    let first_escape_response = first_close.escape_response.trim();
    let second_close_method = &second_close.method;
    let second_escape_response = second_close.escape_response.trim();
    let hide_ipc_fallback_used =
        first_close.method != "synthetic_escape" || second_close.method != "synthetic_escape";
    let base_non_bg = baseline_stats.non_bg_total;
    let base_distinct = baseline_stats.distinct;
    let base_bar_non_bg = baseline_stats.bar_non_bg;
    let global_shortcut_managers = &initial_status["global_shortcut_managers"];
    let open_overlay_geometry = format!(
        "{},{},{},{}",
        open_overlay.x, open_overlay.y, open_overlay.width, open_overlay.height
    );
    let post_overlay_geometry = format!(
        "{},{},{},{}",
        post_overlay.x, post_overlay.y, post_overlay.width, post_overlay.height
    );
    let base_gen = initial_status["bindings_generation"].clone();
    let base_installs = initial_status["adapter_installs_ok"].clone();
    let base_reloads = initial_status["adapter_reloads_ok"].clone();
    let summary = format!(
        "real-shell-global-shortcut PASS backend=software-headless shell_path={REAL_SHELL_PATH} quickshell_version={quickshell_version}\n\
         test=unmodified_omarchy_shell_global_shortcut_opens_menu\n\
         result=PASS\n\
         backend=software-headless output=320x240 backend_scope=software-headless-only\n\
         shell=unmodified-omarchy-shell shell_path={REAL_SHELL_PATH} shell_pid={shell_pid}\n\
         hypr_signature={HYPR_SIGNATURE} hypr_adapter_pid={hypr_adapter_pid}\n\
         lua_adapter=external-pikes-compat-lua lua_adapter_pid={lua_adapter_pid} lua_version={lua_version}\n\
         config_source={LUA_PINNED_CONFIG}/hyprland.lua config_copy_verified=true config_unmodified=yes config_files={} config_bytes={} config_fnv1a64={:016x}\n\
         adapter_install_ok=event install_ok reload=0 gen=1 records=232 native=86 aliases=95 skipped=20 duplicate_shadows=0 globals=51\n\
         bindings_mode=configured bindings_installed=1 bindings_generation={base_gen} bindings_records=232 bindings_native=86 bindings_aliases=95 bindings_globals=51 bindings_rejected=0 adapter_installs_ok={base_installs} adapter_reloads_ok={base_reloads} adapter_installs_rejected=0\n\
         theme={THEME_PATH} base_layer_count={base_layer_count} usable_area=0,26,320,214\n\
         base_layer_keys={base_layer_keys}\n\
         menu_overlay_absent_at_baseline=true global_shortcuts=46 global_shortcut_managers={global_shortcut_managers}\n\
         base_output_hash={baseline_hash:#018x} base_bar_band_hash={baseline_bar_hash:#018x} base_non_bg_pixels={base_non_bg} base_bar_non_bg_pixels={base_bar_non_bg} base_distinct_colors={base_distinct}\n\
         shortcut_chord=SUPER+SPACE shortcut_modifiers=64 shortcut_keycode=57 synthetic_press_consumed=true synthetic_release_consumed=true\n\
         menu_open_via=synthetic_super_space_shortcut_no_shell_ipc summon_ipc_used=false hide_ipc_fallback_used={hide_ipc_fallback_used} menu_open_ms={menu_open_ms}\n\
         menu_overlay_key={open_overlay_key} menu_overlay_order={open_overlay_order} menu_overlay_geometry={open_overlay_geometry} menu_overlay_scene_stack_index={} menu_overlay_kind=overlay\n\
         open_output_hash={open_hash:#018x} open_diff_from_base_pixels={open_diff_pixels}\n\
         menu_close_path={first_close_method} menu_close_escape_response={first_escape_response:?}\n\
         closed_output_hash={closed_hash:#018x} closed_matches_baseline=true closed_diff_pixels=0\n\
         pre_kill_epoch={pre_epoch} pre_kill_worker_pid={pre_worker}\n\
         recovery_epoch={} recovery_worker_pid={recovered_worker} recovery_epoch_advanced=true\n\
         recovery_shell_pid_unchanged=true recovery_lua_adapter_pid_unchanged=true recovery_hypr_adapter_pid_unchanged=true\n\
         recovery_accepted_connections={} recovery_active_connections={} recovery_active_connection_ids={}\n\
         recovery_bindings_mode=configured recovery_bindings_records=232 recovery_bindings_native=86 recovery_bindings_aliases=95 recovery_bindings_globals=51 recovery_global_shortcuts=46 recovery_adapter_connected=1\n\
         recovery_output_epoch={} recovery_output_pid={} recovery_output_hash={recovery_hash:#018x} recovery_matches_baseline=true recovery_output_diff_pixels={recovery_diff_pixels}\n\
         recovery_detect_us={detect_us} recovery_recover_us={recover_us} recovery_wall_ms={recovery_wall_ms}\n\
         post_recovery_shortcut_trigger=ok post_recovery_menu_open_ms={post_recovery_menu_open_ms}\n\
         post_recovery_menu_overlay_key={post_overlay_key} post_recovery_menu_overlay_order={post_overlay_order} post_recovery_menu_overlay_geometry={post_overlay_geometry}\n\
         post_recovery_open_output_hash={post_open_hash:#018x} post_recovery_open_diff_pixels={post_open_diff_pixels}\n\
         post_recovery_close_path={second_close_method} post_recovery_close_escape_response={second_escape_response:?}\n\
         final_output_hash={final_hash:#018x} final_matches_baseline=true\n\
         shell_log_clean=true warn_hyprland_instance_signature_unset={} warn_hyprland_ipc_errors={} warn_hyprland_toplevel_mapping={} warn_hyprland_focus_grab={} warn_idle_notify={} warn_global_shortcut_protocol={}\n\
         warn_hyprctl_missing={} warn_dbus_unavailable={} warn_pipewire_unavailable={} warn_network_unavailable={} warn_python3_missing={} warn_inotifywait_missing={} warn_theme_state_missing={} warn_qt_abi_mismatch={}\n\
         shortcut_proof=real unmodified shell GlobalShortcut.pressed fired by authority from synthetic SUPER+SPACE installed through external pikes-compat-lua over pinned unmodified Omarchy Lua config; real menu overlay opened without qs ipc summon/hide IPC\n\
         worker_recovery=bindings configured and 46 global shortcuts preserved across presentation worker SIGKILL epoch {pre_epoch}->{}; post-recovery SUPER+SPACE reopened menu and close returned byte-exact baseline\n\
         non_claim_protocols=second-press toggle while exclusive menu layer keyboard focus is active not claimed (authority suppresses adapter bindings under layer keyboard focus; close used observed path above); no general Hyprland dispatch/Lua, arbitrary commands or general hyprctl (bounded external hyprctl shim present); bounded ext-idle-notify-v1 v2 is implemented and the idle-monitor unsupported warning is asserted 0; no physical GPU/DRM/input/seat/login; software-headless 320x240 only; no full Omarchy shell certification\n\
         non_claim_services=no DBus/PipeWire/NetworkManager/UPower/PAM/polkit/network/audio/tray; no python collectors; bounded external hyprctl shim present (no general hyprctl); no full menu item functionality claim\n\
         lua_adapter_log_clean=true shell_descendant_count={shell_descendant_count} lua_descendant_count={lua_descendant_count} shell_children_reaped=true lua_children_reaped=true shell_gone=true hypr_adapter_gone=true lua_adapter_gone=true session_quit=true worker_gone=true\n\
         elapsed_ms={}\n",
        fx.config_files,
        fx.config_bytes,
        fx.config_hash,
        open_scene.last().expect("open overlay scene").stack_index,
        recovered_status["epoch"],
        recovered_status["accepted_connections"],
        recovered_status["active_connections"],
        recovered_status["active_connection_ids"],
        rec_hdr.epoch,
        rec_hdr.pid,
        log_summary.hyprland_unset,
        log_summary.hyprland_ipc_errors,
        log_summary.hyprland_toplevel_mapping,
        log_summary.hyprland_focus_grab,
        log_summary.idle_notify,
        log_summary.global_shortcut_protocol,
        log_summary.hyprctl,
        log_summary.dbus,
        log_summary.pipewire,
        log_summary.network,
        log_summary.python3,
        log_summary.inotifywait,
        log_summary.theme_state,
        log_summary.qt_abi,
        recovered_status["epoch"],
        started.elapsed().as_millis(),
    );
    write_artifact("real-omarchy-shell-global-shortcut", &summary);
    copy_artifact_log("global-shortcut-qs.out", &shell.out_path);
    copy_artifact_log("global-shortcut-qs.err", &shell.log_path);
    copy_artifact_log("global-shortcut-hypr-adapter.log", &hypr_adapter.log_path);
    copy_artifact_log(
        "global-shortcut-hypr-adapter.err",
        &hypr_adapter.proc.out_path,
    );
    copy_artifact_log("global-shortcut-lua-adapter.log", &lua_log);
    copy_artifact_log("global-shortcut-lua-adapter.err", &lua_adapter.err_path);
}

fn wait_idle_status<F: FnMut(&str) -> bool>(
    ctx: &RealShellCtx,
    shell: &mut AppProc,
    timeout: Duration,
    mut pred: F,
    what: &str,
) -> String {
    let deadline = Instant::now() + timeout;
    let mut last: String;
    loop {
        shell.assert_alive(what);
        let reply = run_qs_ipc(ctx, &["idle", "status"]);
        if reply.success {
            last = reply.stdout.trim().to_string();
            if pred(&last) {
                return last;
            }
        } else {
            last = format!("stdout={:?} stderr={:?}", reply.stdout, reply.stderr);
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for real idle service status {what}; last={last}; log={:?}",
                shell.log_text()
            );
        }
        thread::sleep(Duration::from_millis(100));
    }
}

#[ignore = "run via ./lab/run omarchy-court (requires quickshell 0.3.2 and the pinned unmodified Omarchy shell tree in the lab image)"]
#[test]
fn unmodified_omarchy_shell_idle_monitor_tracks_idle_and_seat_activity() {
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

    let mut sess = SessionProc::launch_wm_with_theme(theme_path);
    sess.wait_epoch_running(1, T);
    let (mut shell, ctx) = spawn_real_omarchy_shell_with_idle_config(&sess, 1, 0);
    let (_initial_status, _initial_layout) = wait_real_shell_base(&sess, &mut shell, STEP_BOUND);
    shell.assert_alive("initial unmodified Omarchy shell idle-notify court");
    let config_path = ctx.config_home.join("omarchy").join("shell.json");
    let config_text = fs::read_to_string(&config_path).expect("read isolated shell.json");
    assert!(config_text.contains("\"screensaver\": 1"));
    assert!(config_text.contains("\"lock\": 0"));

    // The real unmodified Omarchy idle service creates Quickshell's IdleMonitor
    // (ext_idle_notifier_v1) and reports idle after the short configured timeout.
    let idle_status = wait_idle_status(
        &ctx,
        &mut shell,
        STEP_BOUND,
        |s| {
            s.contains("\"enabled\":true")
                && s.contains("\"idle\":true")
                && s.contains("\"inIdleCycle\":true")
                && s.contains("\"screensaver\":1")
                && s.contains("\"lock\":0")
        },
        "real idle service idle transition",
    );
    let log_now = shell.log_text();
    assert!(
        !log_now.contains("Cannot create idle monitor"),
        "real shell must create its idle monitor; log={log_now:?}"
    );
    assert!(
        !log_now.contains("ext-idle-notify-v1 is not supported"),
        "real shell must not report ext-idle-notify-v1 unsupported; log={log_now:?}"
    );

    // Genuine synthetic seat input resumes the idle monitor, and the timeout
    // re-arms and idles again through the same original shell connection.
    ctl_ok(&sess, "synthetic-pointer-move 24 24");
    let active_status = wait_idle_status(
        &ctx,
        &mut shell,
        T,
        |s| s.contains("\"idle\":false"),
        "real idle service active transition",
    );
    let rearmed_status = wait_idle_status(
        &ctx,
        &mut shell,
        T,
        |s| s.contains("\"idle\":true"),
        "real idle service re-armed idle transition",
    );
    shell.assert_alive("post idle activity shell");

    let log_summary =
        real_shell_log_summary(&shell, "real unmodified Omarchy shell idle-notify court");
    assert_eq!(
        log_summary.idle_notify, 0,
        "Quickshell must not warn that ext-idle-notify-v1 is unsupported"
    );
    assert_eq!(
        log_summary.hyprctl, 0,
        "private-path bounded hyprctl shim must remove missing-hyprctl warnings"
    );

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
    sess.quit();
    wait_proc_gone(sess.pid, STEP_BOUND).expect("authority reaped");
    wait_proc_gone(last_worker, STEP_BOUND).expect("worker reaped");
    assert!(
        started.elapsed() < Duration::from_secs(180),
        "real-shell idle-notify court exceeded bounded duration: {:?}",
        started.elapsed()
    );

    let summary = format!(
        "real-shell-idle-notify PASS backend=software-headless shell_path={REAL_SHELL_PATH} quickshell_version={quickshell_version}\n\
         test=unmodified_omarchy_shell_idle_monitor_tracks_idle_and_seat_activity\n\
         result=PASS\n\
         backend=software-headless output=320x240 backend_scope=software-headless-only\n\
         shell=unmodified-omarchy-shell shell_path={REAL_SHELL_PATH} shell_pid={}\n\
         config_copy_isolated=true idle_screensaver_seconds=1 idle_lock_seconds=0\n\
         idle_status_initial={}\n\
         idle_status_active={}\n\
         idle_status_rearmed={}\n\
         warn_idle_notify={} warn_hyprland_ipc_errors={} warn_hyprctl_missing={} warn_dbus_unavailable={} warn_pipewire_unavailable={} warn_network_unavailable={} warn_python3_missing={} warn_inotifywait_missing={} warn_theme_state_missing={} warn_qt_abi_mismatch={}\n\
         non_claim_protocols=bounded ext-idle-notify-v1 v2 and zwp_idle_inhibit_manager_v1 v1 authority support (surface-bound inhibitor suppresses get_idle_notification and survives visibility changes while get_input_idle_notification ignores inhibitors); real unmodified shell idle service idle/active/re-arm observed through Quickshell IdleMonitor status via qs ipc (shell console.log idle lines are suppressed by QT_LOGGING_RULES=*.debug=false); logind/PAM inhibitors, sleep and screensaver/lock process actions not implemented or claimed in minimal lab image\n\
         non_claim_services=no DBus/PipeWire/NetworkManager/UPower/PAM/polkit/network/audio/tray; no python collectors; no physical GPU/DRM/input/seat/login; software-headless 320x240 only; no full Omarchy shell certification\n\
         shell_descendant_count={descendant_count} shell_children_reaped=true shell_gone=true session_quit=true\n\
         elapsed_ms={}\n",
        shell.pid,
        idle_status,
        active_status,
        rearmed_status,
        log_summary.idle_notify,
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
    );
    write_artifact("real-omarchy-shell-idle-notify", &summary);
    copy_artifact_log("idle-qs.out", &shell.out_path);
    copy_artifact_log("idle-qs.err", &shell.log_path);
}

fn run_ctx_tool(ctx: &RealShellCtx, bin: &Path, args: &[&str], stdin: Option<&[u8]>) -> QsReply {
    let seq = NEXT_QS_IPC.fetch_add(1, Ordering::Relaxed);
    let out_path = ctx
        .dir
        .join(format!("tool-{}-{seq}.out", std::process::id()));
    let err_path = ctx
        .dir
        .join(format!("tool-{}-{seq}.err", std::process::id()));
    let out_file = File::create(&out_path).expect("create tool stdout");
    let err_file = File::create(&err_path).expect("create tool stderr");
    let mut cmd = Command::new(bin);
    cmd.args(args);
    ctx.configure(&mut cmd);
    cmd.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::from(out_file))
    .stderr(Stdio::from(err_file));
    let mut child = cmd
        .spawn()
        .unwrap_or_else(|e| panic!("spawn {}: {e}", bin.display()));
    if let Some(data) = stdin {
        let mut pipe = child.stdin.take().expect("tool stdin pipe");
        pipe.write_all(data).expect("write tool stdin");
    }
    let deadline = Instant::now() + T;
    loop {
        match child.try_wait().expect("wait tool child") {
            Some(_) => break,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("tool {} {:?} timed out after {T:?}", bin.display(), args);
            }
            None => thread::sleep(Duration::from_millis(5)),
        }
    }
    let status = child.wait().expect("reap tool child");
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

fn pinned_clipboard_tool_paths() -> (PathBuf, PathBuf, Vec<PathBuf>) {
    let mut wl_copy: Option<PathBuf> = None;
    let mut wl_paste: Option<PathBuf> = None;
    let mut allowlist: Vec<PathBuf> = Vec::new();
    for candidate in [
        "/usr/bin/wl-copy",
        "/usr/sbin/wl-copy",
        "/usr/bin/wl-paste",
        "/usr/sbin/wl-paste",
    ] {
        let path = Path::new(candidate);
        if !path.is_file() {
            continue;
        }
        let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if !allowlist.contains(&canonical) {
            allowlist.push(canonical.clone());
        }
        if candidate.ends_with("wl-copy") && wl_copy.is_none() {
            wl_copy = Some(canonical.clone());
        }
        if candidate.ends_with("wl-paste") && wl_paste.is_none() {
            wl_paste = Some(canonical);
        }
    }
    (
        wl_copy.expect("pinned wl-copy missing from lab image"),
        wl_paste.expect("pinned wl-paste missing from lab image"),
        allowlist,
    )
}

fn shell_connection_active(status: &BTreeMap<String, String>) -> bool {
    status
        .get("active_connection_ids")
        .is_some_and(|ids| ids.split(',').any(|id| id.trim() == "1"))
}

fn wait_clipboard_base_hypr(
    sess: &SessionProc,
    shell: &mut AppProc,
    expected_layers: usize,
    timeout: Duration,
) -> (BTreeMap<String, String>, Vec<LayerLayoutEntry>) {
    let deadline = Instant::now() + timeout;
    let expected_text = expected_layers.to_string();
    loop {
        shell.assert_alive("unmodified Omarchy stock clipboard shell base");
        let status = sess.status();
        let quiet = status.get("phase").is_some_and(|v| v == "running")
            && status.get("restoring").is_some_and(|v| v == "0")
            && status.get("in_flight").is_some_and(|v| v == "0")
            && status.get("pending_callbacks").is_some_and(|v| v == "0");
        let connections_ok = shell_connection_active(&status)
            && status
                .get("active_connections")
                .and_then(|value| value.parse::<u64>().ok())
                .is_some_and(|count| count >= 1);
        let layers_ok = status.get("layer_count") == Some(&expected_text)
            && status.get("layer_mapped") == Some(&expected_text)
            && status.get("layer_configured") == Some(&expected_text);
        let shortcuts_ok = status
            .get("global_shortcuts")
            .and_then(|value| value.parse::<usize>().ok())
            == Some(REAL_SHELL_GLOBAL_SHORTCUT_COUNT);
        if quiet
            && connections_ok
            && layers_ok
            && shortcuts_ok
            && parse_usable_area(&status).ok() == Some(REAL_SHELL_USABLE_AREA)
        {
            if let Ok(layout) = parse_layer_layout(&status) {
                let (panel_w, panel_x) = expected_shell_panel_geometry(&status);
                let panel_settled = layout.len() == expected_layers
                    && layout.iter().any(|entry| {
                        entry.layer == 3
                            && entry.namespace_len == REAL_SHELL_PANEL_NAME_LEN
                            && entry.req_w == panel_w
                            && entry.x == panel_x
                    });
                if panel_settled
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
                "timeout waiting for unmodified Omarchy shell base layers with IPC (clipboard watchers allowed); expected={expected_layers}; status={status:?}; log={:?}",
                shell.log_text()
            );
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn wait_clipboard_overlay_hypr(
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
    let expected_layers = base_layout.len() + 1;
    let expected_text = expected_layers.to_string();
    loop {
        shell.assert_alive("unmodified Omarchy clipboard overlay");
        let status = sess.status();
        let quiet = status.get("phase").is_some_and(|v| v == "running")
            && status.get("restoring").is_some_and(|v| v == "0")
            && status.get("in_flight").is_some_and(|v| v == "0")
            && status.get("pending_callbacks").is_some_and(|v| v == "0");
        let connections_ok = shell_connection_active(&status);
        let layers_ok = status.get("layer_count") == Some(&expected_text)
            && status.get("layer_mapped") == Some(&expected_text)
            && status.get("layer_configured") == Some(&expected_text);
        if quiet
            && connections_ok
            && layers_ok
            && parse_usable_area(&status).ok() == Some(REAL_SHELL_USABLE_AREA)
        {
            if let Ok(layout) = parse_layer_layout(&status) {
                if layout.len() == expected_layers {
                    let base_present = base_layout
                        .iter()
                        .all(|base_entry| layout.contains(base_entry));
                    let extras: Vec<&LayerLayoutEntry> = layout
                        .iter()
                        .filter(|entry| !base_layout.contains(entry))
                        .collect();
                    if base_present && extras.len() == 1 {
                        let overlay = (*extras[0]).clone();
                        if overlay.layer == 3
                            && overlay.namespace_len == REAL_SHELL_CLIPBOARD_NAME_LEN
                            && overlay.mapped
                            && overlay.initial_configured
                            && overlay.configured
                            && overlay.acked_serial == Some(overlay.serial)
                        {
                            return (status, layout.clone(), overlay);
                        }
                    }
                }
            }
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for unmodified Omarchy clipboard overlay; status={status:?}; log={:?}",
                shell.log_text()
            );
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn assert_real_shell_log_clean(shell: &AppProc, what: &str) -> ShellLogSummary {
    let log_summary = real_shell_log_summary(shell, what);
    let mut full_log = fs::read_to_string(&shell.log_path).unwrap_or_default();
    if !full_log.ends_with('\n') {
        full_log.push('\n');
    }
    full_log.push_str(&fs::read_to_string(&shell.out_path).unwrap_or_default());
    assert_eq!(
        log_summary.hyprland_unset, 0,
        "HYPRLAND_INSTANCE_SIGNATURE must be set for the unmodified shell; log={full_log}"
    );
    assert_eq!(
        log_summary.hyprland_ipc_errors, 0,
        "Quickshell.Hyprland IPC requests must not error; log={full_log}"
    );
    assert_eq!(
        log_summary.hyprland_toplevel_mapping, 0,
        "Quickshell must not warn that hyprland-toplevel-mapping-v1 is unsupported; log={full_log}"
    );
    assert_eq!(
        log_summary.hyprland_focus_grab, 0,
        "Quickshell must not warn that hyprland_focus_grab_v1 is unsupported; log={full_log}"
    );
    assert_eq!(
        log_summary.global_shortcut_protocol, 0,
        "Quickshell must not warn that hyprland_global_shortcuts_v1 is unsupported; log={full_log}"
    );
    assert_eq!(
        log_summary.idle_notify, 0,
        "Quickshell must not warn that ext-idle-notify-v1 is unsupported; log={full_log}"
    );
    assert_eq!(
        log_summary.hyprctl, 0,
        "private-path bounded hyprctl shim must remove missing-hyprctl warnings; log={full_log}"
    );
    log_summary
}

#[ignore = "run via ./lab/run omarchy-court (requires quickshell 0.3.2, the pinned unmodified Omarchy shell tree, the pikes-compat-hypr and pikes-compat-lua binaries and pinned Lua 5.5.1 in the lab image)"]
#[test]
fn unmodified_omarchy_shell_consumes_special_workspace_events() {
    let started = Instant::now();
    let quickshell_version = quickshell_version_string();
    let lua_version = lua_version_string();
    assert!(
        lua_version.contains("Lua 5.5.1"),
        "pinned Lua 5.5.1 required, got: {lua_version:?}"
    );
    assert!(
        Path::new(REAL_SHELL_QML).exists(),
        "pinned unmodified Omarchy shell QML missing: {REAL_SHELL_QML}"
    );
    assert!(
        Path::new(&format!("{LUA_PINNED_CONFIG}/hyprland.lua")).exists(),
        "pinned Omarchy Lua config fixture missing"
    );
    let theme_path = Path::new(THEME_PATH);
    assert!(
        theme_path.exists(),
        "pinned Omarchy theme file missing: {THEME_PATH}"
    );
    let empty = expected_empty_output();

    let mut sess = SessionProc::launch_wm_with_theme(theme_path);
    sess.wait_epoch_running(1, T);

    let mut hypr_adapter = HyprAdapterProc::spawn(&sess, HYPR_SIGNATURE);
    let hypr_adapter_pid = hypr_adapter.proc.pid;
    assert_eq!(hypr_adapter.request("j/status"), HYPR_STATUS_JSON);
    let mut events = HyprEvents::connect(&hypr_adapter.event_socket);
    wait_adapter_event_client_count(&hypr_adapter.log_path, 1);

    let fx = setup_lua_fixture(&sess);
    let lua_log = sess.runtime_dir.join("lua-fixture").join("adapter.log");
    let mut lua_adapter = LuaAdapterProc::spawn(&sess, &fx, &lua_log, 3000, "trusted");
    let lua_adapter_pid = lua_adapter.pid;
    let initial_status = wait_lua_bindings_configured(
        &sess,
        &mut lua_adapter,
        (1, 232, 86, 95, 51),
        "initial pinned Omarchy Lua config for special workspace court",
    );
    wait_lua_log_contains(
        &lua_log,
        "event install_ok reload=0 gen=1 records=232 native=86 aliases=95 skipped=20 duplicate_shadows=0 globals=51",
        "pinned special bindings install_ok",
    );
    wait_lua_log_contains(&lua_log, "event ready", "Lua adapter ready");
    assert_startup_stubs(&fx);
    assert_eq!(initial_status["bindings_mode"], "configured");

    let (mut shell, ctx) = spawn_real_omarchy_shell_with_signature(&sess, Some(HYPR_SIGNATURE));
    let (_shell_status, base_layout) = wait_real_shell_base_hypr(&sess, &mut shell, 5, STEP_BOUND);
    let shell_status = wait_shell_startup_reloads(&sess);
    shell.assert_alive("initial unmodified Omarchy shell for special workspace court");
    let shell_pid = shell.pid;
    assert_eq!(shell_status["global_shortcuts"], "46");
    assert_eq!(shell_status["bindings_mode"], "configured");
    assert_eq!(shell_status["bindings_records"], "232");
    assert_eq!(shell_status["bindings_native"], "86");
    assert_eq!(shell_status["bindings_aliases"], "95");
    assert_eq!(shell_status["bindings_globals"], "51");
    assert_eq!(shell_status["bindings_rejected"], "0");
    let base_installs: u64 = shell_status["adapter_installs_ok"]
        .parse()
        .expect("base installs");
    let base_reloads: u64 = shell_status["adapter_reloads_ok"]
        .parse()
        .expect("base reloads");
    let base_generation: u64 = shell_status["bindings_generation"]
        .parse()
        .expect("base generation");
    assert!(base_installs >= 2, "expected startup reload(s)");
    assert_eq!(base_reloads, base_installs - 1);
    assert_eq!(base_generation, base_installs);
    assert_eq!(shell_status["adapter_installs_rejected"], "0");
    assert_eq!(shell_status["adapter_action_installed"], "1");
    assert_eq!(
        parse_usable_area(&shell_status).unwrap(),
        REAL_SHELL_USABLE_AREA
    );
    let base_layer_count = base_layout.len();
    let base_info = assert_base_layers_with_ipc(&base_layout, &shell_status, "special shell base");
    let expected_base_scene = expected_ipc_base_scene(&base_info);
    let base_scene = wait_real_scene_layers(
        &sess,
        |layers| layers == expected_base_scene.as_slice(),
        STEP_BOUND,
        "base layer stack for special workspace court",
    );
    assert_eq!(base_scene, expected_base_scene);
    let base_layer_keys = base_layout
        .iter()
        .map(|entry| format!("{}:{}:order={}", entry.layer, entry.key(), entry.order))
        .collect::<Vec<_>>()
        .join("|");
    let plugins_reply = qs_ipc_ok(
        &ctx,
        &["shell", "listPlugins"],
        "shell listPlugins for special workspace court",
    );
    let plugins_value = pikes::core::control::parse_json(&plugins_reply.stdout, 64 * 1024)
        .expect("parse real shell listPlugins JSON for special court");
    let workspaces_plugin = plugins_value
        .as_array()
        .expect("listPlugins array")
        .iter()
        .find(|plugin| plugin.field("id").and_then(JsonValue::as_str) == Some("omarchy.workspaces"))
        .expect("omarchy.workspaces plugin present");
    assert_eq!(
        workspaces_plugin
            .field("enabled")
            .and_then(JsonValue::as_bool),
        Some(true)
    );
    assert!(hypr_adapter
        .request("j/monitors")
        .contains("\"specialWorkspace\":{\"address\":\"\",\"type\":\"\",\"name\":\"\"}"));
    assert!(hypr_adapter
        .request("j/workspaces")
        .contains("{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\""));

    align_away_from_minute_rollover();
    let (_, baseline_pixels) = wait_real_shell_base_render(
        &sess,
        &ctx,
        &shell,
        &empty,
        "baseline real-shell render for special workspace court",
    );
    let baseline_stats = real_shell_pixel_stats(&baseline_pixels);
    assert_real_shell_render(
        &baseline_pixels,
        &empty,
        &baseline_stats,
        true,
        "baseline special-workspace shell render",
    );

    // Pinned SUPER+code:49 toggles special:qconsole through the configured
    // native binding. The external adapter emits activespecial/activespecialv2;
    // the real unmodified shell's Bar.qml consumes activespecial and fills the
    // clear bar with the theme background while special:qconsole is open.
    shortcut(&sess, MOD_SUPER, KEY_CODE49);
    let qconsole_status = sess.wait_status(
        |s| {
            s.get("wm_special_active")
                .is_some_and(|value| value == "qconsole")
                && s.get("wm_special_count").is_some_and(|v| v == "1")
                && s.get("workspace").is_some_and(|v| v == "1")
                && s.get("wm_visible").is_some_and(|v| v == "0")
        },
        T,
        "pinned SUPER+code:49 shows qconsole special workspace",
    );
    events.wait_exact("activespecial>>special:qconsole,HEADLESS-1");
    events.wait_exact("activespecialv2>>special:qconsole,special:qconsole,HEADLESS-1");
    let monitors_qconsole = wait_hypr_request_contains(
        &hypr_adapter,
        "j/monitors",
        "\"specialWorkspace\":{\"address\":\"special:qconsole\",\"type\":\"special\",\"name\":\"special:qconsole\"}",
        "monitor active qconsole special",
    );
    assert!(monitors_qconsole.contains(
        "\"activeWorkspace\":{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\"}"
    ));
    let workspaces_qconsole = wait_hypr_request_contains(
        &hypr_adapter,
        "j/workspaces",
        "{\"address\":\"special:qconsole\",\"type\":\"special\",\"name\":\"special:qconsole\",",
        "qconsole special workspace listed",
    );
    assert!(workspaces_qconsole.contains("\"windows\":0"));
    let (_, qconsole_pixels) = wait_settled_output(
        &sess,
        1,
        STEP_BOUND,
        |pixels| {
            let stats = real_shell_pixel_stats(pixels);
            stats.bar_band_hash != baseline_stats.bar_band_hash
                && render_with_bar_ok(pixels, &empty)
        },
        "real shell bar reaction to activespecial qconsole",
    );
    let qconsole_stats = real_shell_pixel_stats(&qconsole_pixels);
    assert_real_shell_render(
        &qconsole_pixels,
        &empty,
        &qconsole_stats,
        true,
        "qconsole special shell render",
    );
    assert_ne!(qconsole_stats.bar_band_hash, baseline_stats.bar_band_hash);
    assert_ne!(qconsole_stats.hash, baseline_stats.hash);
    let qconsole_diff_pixels = diff_pixels_between(&baseline_pixels, &qconsole_pixels);
    let qconsole_bar_diff_pixels = diff_bar_pixels_between(&baseline_pixels, &qconsole_pixels);
    let qconsole_outside_bar_diff_pixels = qconsole_diff_pixels - qconsole_bar_diff_pixels;
    assert!(
        qconsole_bar_diff_pixels >= REAL_SHELL_MIN_BAR_PIXELS,
        "real shell bar must repaint for activespecial qconsole: bar_diff={qconsole_bar_diff_pixels} full_diff={qconsole_diff_pixels}"
    );
    assert!(
        qconsole_outside_bar_diff_pixels > 0,
        "active special workspace must dim underlying shell layers outside the bar band: full_diff={qconsole_diff_pixels} bar_diff={qconsole_bar_diff_pixels}"
    );
    let ping_qconsole = qs_ipc_ok(&ctx, &["shell", "ping"], "shell ping with qconsole open");
    assert_eq!(ping_qconsole.stdout.trim(), "ok");
    shell.assert_alive("qconsole special shown");

    // Toggle qconsole off: exact hide events, adapter state reset, and the
    // output returns byte-exact to the baseline frame.
    shortcut(&sess, MOD_SUPER, KEY_CODE49);
    let qconsole_hidden_status = sess.wait_status(
        |s| {
            s.get("wm_special_active").is_some_and(|value| value == "-")
                && s.get("wm_special_count").is_some_and(|v| v == "1")
                && s.get("workspace").is_some_and(|v| v == "1")
        },
        T,
        "pinned SUPER+code:49 hides qconsole special workspace",
    );
    events.wait_exact("activespecial>>,HEADLESS-1");
    events.wait_exact("activespecialv2>>,,HEADLESS-1");
    wait_hypr_request_contains(
        &hypr_adapter,
        "j/monitors",
        "\"specialWorkspace\":{\"address\":\"\",\"type\":\"\",\"name\":\"\"}",
        "monitor no active special after qconsole hide",
    );
    let (_, qconsole_closed_pixels) = wait_settled_output(
        &sess,
        1,
        STEP_BOUND,
        |pixels| pixels == baseline_pixels.as_slice(),
        "real shell output returns baseline after qconsole hide",
    );
    assert_eq!(qconsole_closed_pixels, baseline_pixels);
    let qconsole_closed_stats = real_shell_pixel_stats(&qconsole_closed_pixels);
    assert_eq!(qconsole_closed_stats.hash, baseline_stats.hash);

    // Pinned SUPER+S toggles special:scratchpad through the configured native
    // binding. The pinned Workspaces.qml filters non-positive workspace ids
    // (it does not render special overlays), so the bar/output stays at the
    // baseline while the adapter event stream and monitor JSON report the
    // scratchpad show/hide and the shell remains healthy.
    shortcut(&sess, MOD_SUPER, KEY_S);
    let scratchpad_status = sess.wait_status(
        |s| {
            s.get("wm_special_active")
                .is_some_and(|value| value == "scratchpad")
                && s.get("wm_special_count").is_some_and(|v| v == "2")
                && s.get("workspace").is_some_and(|v| v == "1")
                && s.get("wm_visible").is_some_and(|v| v == "0")
        },
        T,
        "pinned SUPER+S shows scratchpad special workspace",
    );
    events.wait_exact("activespecial>>special:scratchpad,HEADLESS-1");
    events.wait_exact("activespecialv2>>special:scratchpad,special:scratchpad,HEADLESS-1");
    let monitors_scratchpad = wait_hypr_request_contains(
        &hypr_adapter,
        "j/monitors",
        "\"specialWorkspace\":{\"address\":\"special:scratchpad\",\"type\":\"special\",\"name\":\"special:scratchpad\"}",
        "monitor active scratchpad special",
    );
    assert!(monitors_scratchpad.contains(
        "\"activeWorkspace\":{\"address\":\"1\",\"id\":1,\"type\":\"normal\",\"name\":\"1\"}"
    ));
    let workspaces_scratchpad = wait_hypr_request_contains(
        &hypr_adapter,
        "j/workspaces",
        "{\"address\":\"special:scratchpad\",\"type\":\"special\",\"name\":\"special:scratchpad\",",
        "scratchpad special workspace listed",
    );
    assert!(workspaces_scratchpad.contains("\"windows\":0"));
    let (_, scratchpad_pixels) = wait_settled_output(
        &sess,
        1,
        STEP_BOUND,
        |pixels| pixels != baseline_pixels.as_slice(),
        "real shell output dimmed across empty scratchpad show",
    );
    assert!(diff_pixels_between(&baseline_pixels, &scratchpad_pixels) > 0);
    let ping_scratchpad = qs_ipc_ok(&ctx, &["shell", "ping"], "shell ping with scratchpad open");
    assert_eq!(ping_scratchpad.stdout.trim(), "ok");

    shortcut(&sess, MOD_SUPER, KEY_S);
    let scratchpad_hidden_status = sess.wait_status(
        |s| {
            s.get("wm_special_active").is_some_and(|value| value == "-")
                && s.get("wm_special_count").is_some_and(|v| v == "2")
                && s.get("workspace").is_some_and(|v| v == "1")
        },
        T,
        "pinned SUPER+S hides scratchpad special workspace",
    );
    events.wait_exact("activespecial>>,HEADLESS-1");
    events.wait_exact("activespecialv2>>,,HEADLESS-1");
    wait_hypr_request_contains(
        &hypr_adapter,
        "j/monitors",
        "\"specialWorkspace\":{\"address\":\"\",\"type\":\"\",\"name\":\"\"}",
        "monitor no active special after scratchpad hide",
    );
    let (_, final_pixels) = wait_settled_output(
        &sess,
        1,
        STEP_BOUND,
        |pixels| pixels == baseline_pixels.as_slice(),
        "final real shell output baseline after scratchpad hide",
    );
    assert_eq!(final_pixels, baseline_pixels);
    let final_stats = real_shell_pixel_stats(&final_pixels);
    assert_eq!(final_stats.hash, baseline_stats.hash);
    shell.assert_alive("final unmodified Omarchy shell special workspace court");
    hypr_adapter.assert_alive("final compat-hypr adapter special workspace court");
    assert!(
        lua_adapter.alive(),
        "final Lua adapter special workspace court"
    );

    let log_summary = assert_real_shell_log_clean(
        &shell,
        "real unmodified Omarchy shell special workspace court",
    );
    let lua_log_text = lua_adapter.log_text();
    assert!(
        !lua_log_text.contains("install_rejected")
            && !lua_log_text.contains("config_error")
            && !lua_log_text.contains("socket_error"),
        "Lua adapter log must report a clean pinned-config install: {lua_log_text:?}"
    );

    let lua_descendants = all_descendants(lua_adapter.pid);
    let lua_descendant_count = lua_descendants.len();
    let shell_descendants = all_descendants(shell.pid);
    let shell_descendant_count = shell_descendants.len();
    let last_worker = sess.worker_pid();
    lua_adapter.terminate();
    wait_proc_gone(lua_adapter_pid, STEP_BOUND).expect("Lua adapter reaped");
    for pid in &lua_descendants {
        if proc_alive(*pid) {
            let _ = kill_process(Pid::from_raw(*pid as i32).expect("pid"), Signal::KILL);
        }
        wait_proc_gone(*pid, STEP_BOUND).expect("Lua adapter descendant reaped");
    }
    shell.terminate();
    wait_proc_gone(shell.pid, STEP_BOUND).expect("unmodified Omarchy shell reaped");
    for pid in &shell_descendants {
        if proc_alive(*pid) {
            let _ = kill_process(Pid::from_raw(*pid as i32).expect("pid"), Signal::KILL);
        }
        wait_proc_gone(*pid, STEP_BOUND).expect("real shell descendant reaped");
    }
    hypr_adapter.terminate();
    wait_proc_gone(hypr_adapter_pid, STEP_BOUND).expect("compat-hypr adapter reaped");
    sess.quit();
    wait_proc_gone(sess.pid, STEP_BOUND).expect("authority reaped");
    wait_proc_gone(last_worker, STEP_BOUND).expect("worker reaped");
    assert!(
        started.elapsed() < Duration::from_secs(240),
        "real-shell special-workspace court exceeded bounded duration: {:?}",
        started.elapsed()
    );

    let events_seen = events.seen.join("|");
    let final_stats_hash = final_stats.hash;
    let base_gen = shell_status["bindings_generation"].clone();
    let base_installs = shell_status["adapter_installs_ok"].clone();
    let base_reloads = shell_status["adapter_reloads_ok"].clone();
    let summary = format!(
        "real-shell-special-workspace PASS backend=software-headless shell_path={REAL_SHELL_PATH} quickshell_version={quickshell_version}\n\
         test=unmodified_omarchy_shell_consumes_special_workspace_events\n\
         result=PASS\n\
         backend=software-headless output=320x240 backend_scope=software-headless-only\n\
         shell=unmodified-omarchy-shell shell_path={REAL_SHELL_PATH} shell_pid={shell_pid}\n\
         hypr_signature={HYPR_SIGNATURE} hypr_adapter_pid={hypr_adapter_pid}\n\
         lua_adapter=external-pikes-compat-lua lua_adapter_pid={lua_adapter_pid} lua_version={lua_version}\n\
         config_source={LUA_PINNED_CONFIG}/hyprland.lua config_copy_verified=true config_unmodified=yes config_files={} config_bytes={} config_fnv1a64={:016x}\n\
         adapter_install_ok=event install_ok reload=0 gen=1 records=232 native=86 aliases=95 skipped=20 duplicate_shadows=0 globals=51\n\
         bindings_mode=configured bindings_generation={base_gen} bindings_records=232 bindings_native=86 bindings_aliases=95 bindings_globals=51 bindings_rejected=0 adapter_installs_ok={base_installs} adapter_reloads_ok={base_reloads} adapter_installs_rejected=0\n\
         base_layer_count={base_layer_count} base_layer_keys={base_layer_keys} usable_area=0,26,320,214\n\
         workspaces_plugin=omarchy.workspaces workspaces_plugin_enabled=true\n\
         qconsole_status active={} count={} workspace={} visible={}\n\
         qconsole_events=activespecial>>special:qconsole,HEADLESS-1|activespecialv2>>special:qconsole,special:qconsole,HEADLESS-1\n\
         qconsole_monitor={} qconsole_workspaces={}\n\
         qconsole_bar_band_hash={:#018x} qconsole_output_hash={:#018x} qconsole_diff_pixels={qconsole_diff_pixels} qconsole_bar_diff_pixels={qconsole_bar_diff_pixels} qconsole_outside_bar_diff_pixels={qconsole_outside_bar_diff_pixels}\n\
         qconsole_close_events=activespecial>>,HEADLESS-1|activespecialv2>>,,HEADLESS-1 qconsole_close_status active={} count={} workspace={} qconsole_closed_hash={:#018x} qconsole_closed_matches_baseline=true\n\
         scratchpad_status active={} count={} workspace={} visible={}\n\
         scratchpad_events=activespecial>>special:scratchpad,HEADLESS-1|activespecialv2>>special:scratchpad,special:scratchpad,HEADLESS-1\n\
         scratchpad_monitor={} scratchpad_workspaces={}\n\
         scratchpad_dimmed_underlay=true scratchpad_output_hash={:#018x}\n\
         scratchpad_close_events=activespecial>>,HEADLESS-1|activespecialv2>>,,HEADLESS-1 scratchpad_close_status active={} count={} workspace={}\n\
         final_output_hash={final_stats_hash:#018x} final_matches_baseline=true\n\
         adapter_events_seen={events_seen}\n\
         shell_log_clean=true warn_hyprland_instance_signature_unset={} warn_hyprland_ipc_errors={} warn_hyprland_toplevel_mapping={} warn_hyprland_focus_grab={} warn_idle_notify={} warn_global_shortcut_protocol={} warn_hyprctl_missing={}\n\
         shell_consumer_proof=pinned SUPER+code:49 and SUPER+S bound shortcuts executed through the real Lua adapter; compat-hypr emitted exact activespecial/activespecialv2 payloads (pinned special workspace identity, no synthetic numeric id) and monitor/workspace JSON; unmodified shell Bar.qml noteSpecial consoleMonitor consumed activespecial and repainted only the 320x26 bar band (bar_diff={qconsole_bar_diff_pixels}, hash {:#018x}->{:#018x}), then returned byte-exact baseline on hide. notifications/Service.qml also handles activespecial/activespecialv2 refresh; pinned Workspaces.qml does not render special workspaces, so scratchpad show/hide still dims the underlying shell layers outside the bar band while the bar band and geometry stay unchanged, and hide restores the byte-exact baseline.\n\
         non_claim_protocols=bounded named special workspace state/JSON/events/dispatch only; no multi-monitor specials, no hl.dsp.focus special, no general Hyprland dispatch/Lua; no physical GPU/DRM/input/seat/login; software-headless 320x240 only\n\
         non_claim_services=no DBus/PipeWire/NetworkManager/UPower/PAM/polkit/network/audio/tray; no python collectors; no full Omarchy shell certification\n\
         shell_descendant_count={shell_descendant_count} lua_descendant_count={lua_descendant_count} shell_children_reaped=true lua_children_reaped=true shell_gone=true hypr_adapter_gone=true lua_adapter_gone=true session_quit=true worker_gone=true\n\
         elapsed_ms={}\n",
        fx.config_files,
        fx.config_bytes,
        fx.config_hash,
        qconsole_status["wm_special_active"],
        qconsole_status["wm_special_count"],
        qconsole_status["workspace"],
        qconsole_status["wm_visible"],
        monitors_qconsole.trim(),
        workspaces_qconsole.trim(),
        qconsole_stats.bar_band_hash,
        qconsole_stats.hash,
        qconsole_hidden_status["wm_special_active"],
        qconsole_hidden_status["wm_special_count"],
        qconsole_hidden_status["workspace"],
        qconsole_closed_stats.hash,
        scratchpad_status["wm_special_active"],
        scratchpad_status["wm_special_count"],
        scratchpad_status["workspace"],
        scratchpad_status["wm_visible"],
        monitors_scratchpad.trim(),
        workspaces_scratchpad.trim(),
        real_shell_pixel_stats(&scratchpad_pixels).hash,
        scratchpad_hidden_status["wm_special_active"],
        scratchpad_hidden_status["wm_special_count"],
        scratchpad_hidden_status["workspace"],
        log_summary.hyprland_unset,
        log_summary.hyprland_ipc_errors,
        log_summary.hyprland_toplevel_mapping,
        log_summary.hyprland_focus_grab,
        log_summary.idle_notify,
        log_summary.global_shortcut_protocol,
        log_summary.hyprctl,
        baseline_stats.bar_band_hash,
        qconsole_stats.bar_band_hash,
        started.elapsed().as_millis(),
    );
    write_artifact("real-omarchy-shell-special-workspace", &summary);
    copy_artifact_log("special-qs.out", &shell.out_path);
    copy_artifact_log("special-qs.err", &shell.log_path);
    copy_artifact_log("special-hypr-adapter.log", &hypr_adapter.log_path);
    copy_artifact_log("special-hypr-adapter.err", &hypr_adapter.proc.out_path);
    copy_artifact_log("special-lua-adapter.log", &lua_log);
    copy_artifact_log("special-lua-adapter.err", &lua_adapter.err_path);
    let _ = (&ctx, &mut shell, &mut hypr_adapter);
}

#[ignore = "run via ./lab/run omarchy-court (requires quickshell 0.3.2, the pinned unmodified Omarchy shell tree with the stock clipboard plugin, wl-clipboard, the pikes-compat-hypr and pikes-compat-lua binaries and pinned Lua 5.5.1 in the lab image)"]
#[test]
fn unmodified_omarchy_shell_stock_clipboard_plugin_end_to_end() {
    let started = Instant::now();
    let quickshell_version = quickshell_version_string();
    let lua_version = lua_version_string();
    assert!(
        lua_version.contains("Lua 5.5.1"),
        "pinned Lua 5.5.1 required, got: {lua_version:?}"
    );
    assert!(
        Path::new(REAL_SHELL_QML).exists(),
        "pinned unmodified Omarchy shell QML missing: {REAL_SHELL_QML}"
    );
    assert!(
        Path::new(&format!("{LUA_PINNED_CONFIG}/hyprland.lua")).exists(),
        "pinned Omarchy Lua config fixture missing"
    );
    assert!(
        Path::new("/usr/share/omarchy/shell/plugins/clipboard/Clipboard.qml").exists(),
        "pinned stock Omarchy clipboard plugin missing"
    );
    assert!(
        Path::new("/usr/share/omarchy/bin/omarchy-clipboard-paste-text").exists(),
        "pinned Omarchy clipboard paste helper missing"
    );
    let theme_path = Path::new(THEME_PATH);
    assert!(
        theme_path.exists(),
        "pinned Omarchy theme file missing: {THEME_PATH}"
    );
    let empty = expected_empty_output();
    let (wl_copy, wl_paste, allowlist) = pinned_clipboard_tool_paths();
    let mut sess =
        SessionProc::launch_wm_with_theme_and_data_control_allowlist(theme_path, &allowlist);
    sess.wait_epoch_running(1, T);

    let mut hypr_adapter = HyprAdapterProc::spawn(&sess, HYPR_SIGNATURE);
    let hypr_adapter_pid = hypr_adapter.proc.pid;
    assert_eq!(hypr_adapter.request("j/status"), HYPR_STATUS_JSON);

    let fx = setup_lua_fixture(&sess);
    let lua_log = sess.runtime_dir.join("lua-fixture").join("adapter.log");
    let mut lua_adapter = LuaAdapterProc::spawn(&sess, &fx, &lua_log, 3000, "trusted");
    let lua_adapter_pid = lua_adapter.pid;
    let initial_status = wait_lua_bindings_configured(
        &sess,
        &mut lua_adapter,
        (1, 232, 86, 95, 51),
        "initial pinned Omarchy Lua config for stock clipboard court",
    );
    wait_lua_log_contains(
        &lua_log,
        "event install_ok reload=0 gen=1 records=232 native=86 aliases=95 skipped=20 duplicate_shadows=0 globals=51",
        "pinned clipboard shortcut bindings install_ok",
    );
    wait_lua_log_contains(&lua_log, "event ready", "Lua adapter ready");
    assert_startup_stubs(&fx);
    assert_eq!(initial_status["bindings_mode"], "configured");

    let (mut shell, ctx) = spawn_real_omarchy_shell_with_signature(&sess, Some(HYPR_SIGNATURE));
    let (_shell_status, base_layout) = wait_clipboard_base_hypr(&sess, &mut shell, 5, STEP_BOUND);
    let shell_status = wait_shell_startup_reloads(&sess);
    shell.assert_alive("initial unmodified Omarchy shell for stock clipboard court");
    let shell_pid = shell.pid;
    assert_eq!(shell_status["global_shortcuts"], "46");
    assert_eq!(shell_status["bindings_mode"], "configured");
    assert_eq!(shell_status["bindings_records"], "232");
    assert_eq!(shell_status["bindings_native"], "86");
    assert_eq!(shell_status["bindings_aliases"], "95");
    assert_eq!(shell_status["bindings_globals"], "51");
    let base_installs: u64 = shell_status["adapter_installs_ok"]
        .parse()
        .expect("base installs");
    let base_reloads: u64 = shell_status["adapter_reloads_ok"]
        .parse()
        .expect("base reloads");
    let base_generation: u64 = shell_status["bindings_generation"]
        .parse()
        .expect("base generation");
    assert!(base_installs >= 2, "expected startup reload(s)");
    assert_eq!(base_reloads, base_installs - 1);
    assert_eq!(base_generation, base_installs);
    assert_eq!(shell_status["adapter_installs_rejected"], "0");
    assert_eq!(
        parse_usable_area(&shell_status).unwrap(),
        REAL_SHELL_USABLE_AREA
    );
    let base_layer_count = base_layout.len();
    let base_info =
        assert_base_layers_with_ipc(&base_layout, &shell_status, "stock clipboard shell base");
    let expected_base_scene = expected_ipc_base_scene(&base_info);
    let base_scene = wait_real_scene_layers(
        &sess,
        |layers| layers == expected_base_scene.as_slice(),
        STEP_BOUND,
        "base layer stack for stock clipboard court",
    );
    assert_eq!(base_scene, expected_base_scene);
    let base_layer_keys = base_layout
        .iter()
        .map(|entry| format!("{}:{}:order={}", entry.layer, entry.key(), entry.order))
        .collect::<Vec<_>>()
        .join("|");

    let plugins_reply = qs_ipc_ok(
        &ctx,
        &["shell", "listPlugins"],
        "shell listPlugins for stock clipboard court",
    );
    let plugins_value = pikes::core::control::parse_json(&plugins_reply.stdout, 64 * 1024)
        .expect("parse real shell listPlugins JSON for clipboard court");
    let plugin_entries = plugins_value
        .as_array()
        .expect("listPlugins array for clipboard court");
    let clipboard_plugin = plugin_entries
        .iter()
        .find(|plugin| plugin.field("id").and_then(JsonValue::as_str) == Some("omarchy.clipboard"))
        .expect("omarchy.clipboard plugin present");
    assert_eq!(
        clipboard_plugin
            .field("enabled")
            .and_then(JsonValue::as_bool),
        Some(true)
    );
    assert!(
        clipboard_plugin
            .field("kinds")
            .and_then(JsonValue::as_array)
            .is_some_and(|kinds| kinds.iter().any(|kind| kind.as_str() == Some("overlay"))),
        "omarchy.clipboard plugin must declare overlay kind: {clipboard_plugin:?}"
    );

    let history_path = ctx.home.join(".local/state/omarchy/clipboard-history.json");
    wait_until(
        || {
            fs::read_to_string(&history_path)
                .map(|text| text.contains("[]"))
                .unwrap_or(false)
        },
        STEP_BOUND,
        "stock clipboard plugin initializes history file",
    )
    .unwrap_or_else(|e| panic!("{e}; shell_log={:?}", shell.log_text()));
    wait_until(
        || find_descendant(shell.pid, &["wl-paste", "--watch", "capture.sh"]).is_some(),
        STEP_BOUND,
        "stock clipboard plugin wl-paste --watch watcher running",
    )
    .unwrap_or_else(|e| panic!("{e}; shell_log={:?}", shell.log_text()));
    let watcher_ready = true;

    align_away_from_minute_rollover();
    let (_, baseline_pixels) = wait_real_shell_base_render(
        &sess,
        &ctx,
        &shell,
        &empty,
        "baseline real-shell render for stock clipboard court",
    );
    let baseline_stats = real_shell_pixel_stats(&baseline_pixels);
    assert_real_shell_render(
        &baseline_pixels,
        &empty,
        &baseline_stats,
        true,
        "baseline stock clipboard shell render",
    );

    // Real wl-copy publishes a text selection; the stock shell clipboard
    // plugin's wl-paste --watch watcher (allowed by the authority data-control
    // allowlist) runs capture.sh and records the entry in its history file.
    let allowlist_text = allowlist
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join(",");
    let clip_text = "pikes-stock-clipboard-e2e";
    let copy = run_ctx_tool(
        &ctx,
        &wl_copy,
        &["--type", "text/plain"],
        Some(clip_text.as_bytes()),
    );
    assert!(
        copy.success,
        "real wl-copy failed: stdout={:?} stderr={:?}",
        copy.stdout, copy.stderr
    );
    wait_until(
        || {
            fs::read_to_string(&history_path)
                .map(|text| text.contains(clip_text))
                .unwrap_or(false)
        },
        STEP_BOUND,
        "stock clipboard plugin captures copied text",
    )
    .unwrap_or_else(|e| {
        panic!(
            "{e}; history={:?}; shell_log={:?}",
            fs::read_to_string(&history_path).unwrap_or_default(),
            shell.log_text()
        )
    });
    let history_text = fs::read_to_string(&history_path).expect("read clipboard history");
    let history_value = pikes::core::control::parse_json(&history_text, 64 * 1024)
        .expect("parse clipboard history");
    let history_entries = history_value
        .as_array()
        .expect("clipboard history JSON array");
    let recorded_index = history_entries
        .iter()
        .position(|entry| {
            entry.field("type").and_then(JsonValue::as_str) == Some("text")
                && entry.field("text").and_then(JsonValue::as_str) == Some(clip_text)
        })
        .unwrap_or_else(|| panic!("copied text missing from clipboard history: {history_text:?}"));
    let history_entries_before_overlay = history_entries.len();
    assert_eq!(
        history_entries[recorded_index]
            .field("text")
            .and_then(JsonValue::as_str),
        Some(clip_text)
    );

    // The stock shell's own paste helper reads that history entry and re-copies
    // it through real wl-clipboard; an independent wl-paste observes the text.
    let paste_script = Path::new("/usr/share/omarchy/bin/omarchy-clipboard-paste-text");
    let index_text = recorded_index.to_string();
    let paste_reply = run_ctx_tool(
        &ctx,
        paste_script,
        &["--copy-only", "--history-index", &index_text],
        None,
    );
    assert!(
        paste_reply.success,
        "stock clipboard paste helper failed: stdout={:?} stderr={:?}",
        paste_reply.stdout, paste_reply.stderr
    );
    let pasted = run_ctx_tool(&ctx, &wl_paste, &["--no-newline"], None);
    assert!(
        pasted.success,
        "real wl-paste after stock helper failed: stdout={:?} stderr={:?}",
        pasted.stdout, pasted.stderr
    );
    assert_eq!(pasted.stdout, clip_text, "stock clipboard paste roundtrip");
    let paste_roundtrip_text = pasted.stdout.trim().to_string();

    // Pinned SUPER+CTRL+V dispatches the shell's own panel global shortcut
    // (omarchy:panel.omarchy.clipboard); the stock clipboard overlay maps and
    // renders its history entry, then hides back to the settled baseline.
    shortcut(&sess, MOD_SUPER | MOD_CTRL, KEY_V);
    let (overlay_status, overlay_layout, overlay_entry) =
        wait_clipboard_overlay_hypr(&sess, &mut shell, &base_layout, STEP_BOUND);
    assert_eq!(overlay_layout.len(), base_layer_count + 1);
    assert_eq!(overlay_entry.layer, 3, "clipboard overlay layer");
    assert_eq!(
        overlay_entry.namespace_len, REAL_SHELL_CLIPBOARD_NAME_LEN,
        "clipboard overlay namespace length"
    );
    assert_eq!(overlay_entry.anchors, REAL_SHELL_ANCHOR_ALL);
    assert_eq!((overlay_entry.x, overlay_entry.y), (0, 0));
    assert_eq!(
        (overlay_entry.width, overlay_entry.height),
        (OUTPUT_WIDTH, OUTPUT_HEIGHT)
    );
    let overlay_key = overlay_entry.key();
    let overlay_order = overlay_entry.order;
    let (_, overlay_pixels) = wait_settled_output(
        &sess,
        1,
        STEP_BOUND,
        |pixels| {
            pixels != baseline_pixels.as_slice()
                && render_nontrivial_ok(pixels, &empty)
                && real_shell_pixel_stats(pixels).hash != baseline_stats.hash
        },
        "real shell renders stock clipboard overlay with history",
    );
    let overlay_stats = real_shell_pixel_stats(&overlay_pixels);
    assert_ne!(overlay_stats.hash, baseline_stats.hash);
    let overlay_diff_pixels = diff_pixels_between(&baseline_pixels, &overlay_pixels);
    assert!(
        overlay_diff_pixels >= REAL_SHELL_MIN_NON_BG_PIXELS,
        "clipboard overlay must present bounded visible changes: diff_pixels={overlay_diff_pixels}"
    );
    let ping_overlay = qs_ipc_ok(
        &ctx,
        &["shell", "ping"],
        "shell ping with clipboard overlay open",
    );
    assert_eq!(ping_overlay.stdout.trim(), "ok");
    shell.assert_alive("stock clipboard overlay shown");
    hypr_adapter.assert_alive("compat-hypr adapter clipboard court");
    assert!(lua_adapter.alive(), "Lua adapter clipboard court");

    let escape_response = synth_key(&sess, KEY_ESCAPE);
    let (closed_status, closed_layout) =
        wait_clipboard_base_hypr(&sess, &mut shell, base_layer_count, STEP_BOUND);
    assert_eq!(
        closed_layout, base_layout,
        "clipboard overlay hide restores base layers"
    );
    assert_eq!(
        parse_layer_layout(&closed_status).unwrap(),
        base_layout,
        "clipboard overlay hide restores base layer entries"
    );
    let (_, closed_pixels) = wait_settled_output(
        &sess,
        1,
        STEP_BOUND,
        |pixels| pixels == baseline_pixels.as_slice(),
        "real shell output baseline after clipboard overlay hide",
    );
    assert_eq!(closed_pixels, baseline_pixels);
    let closed_stats = real_shell_pixel_stats(&closed_pixels);
    assert_eq!(closed_stats.hash, baseline_stats.hash);
    shell.assert_alive("final unmodified Omarchy shell stock clipboard court");
    hypr_adapter.assert_alive("final compat-hypr adapter stock clipboard court");
    assert!(
        lua_adapter.alive(),
        "final Lua adapter stock clipboard court"
    );

    let log_summary = assert_real_shell_log_clean(
        &shell,
        "real unmodified Omarchy shell stock clipboard plugin court",
    );
    let lua_log_text = lua_adapter.log_text();
    assert!(
        !lua_log_text.contains("install_rejected")
            && !lua_log_text.contains("config_error")
            && !lua_log_text.contains("socket_error"),
        "Lua adapter log must report a clean pinned-config install: {lua_log_text:?}"
    );

    let lua_descendants = all_descendants(lua_adapter.pid);
    let lua_descendant_count = lua_descendants.len();
    let shell_descendants = all_descendants(shell.pid);
    let shell_descendant_count = shell_descendants.len();
    let last_worker = sess.worker_pid();
    lua_adapter.terminate();
    wait_proc_gone(lua_adapter_pid, STEP_BOUND).expect("Lua adapter reaped");
    for pid in &lua_descendants {
        if proc_alive(*pid) {
            let _ = kill_process(Pid::from_raw(*pid as i32).expect("pid"), Signal::KILL);
        }
        wait_proc_gone(*pid, STEP_BOUND).expect("Lua adapter descendant reaped");
    }
    shell.terminate();
    wait_proc_gone(shell.pid, STEP_BOUND).expect("unmodified Omarchy shell reaped");
    for pid in &shell_descendants {
        if proc_alive(*pid) {
            let _ = kill_process(Pid::from_raw(*pid as i32).expect("pid"), Signal::KILL);
        }
        wait_proc_gone(*pid, STEP_BOUND).expect("real shell descendant reaped");
    }
    hypr_adapter.terminate();
    wait_proc_gone(hypr_adapter_pid, STEP_BOUND).expect("compat-hypr adapter reaped");
    sess.quit();
    wait_proc_gone(sess.pid, STEP_BOUND).expect("authority reaped");
    wait_proc_gone(last_worker, STEP_BOUND).expect("worker reaped");
    assert!(
        started.elapsed() < Duration::from_secs(240),
        "real-shell stock clipboard court exceeded bounded duration: {:?}",
        started.elapsed()
    );

    let base_gen = shell_status["bindings_generation"].clone();
    let base_installs = shell_status["adapter_installs_ok"].clone();
    let base_reloads = shell_status["adapter_reloads_ok"].clone();
    let summary = format!(
        "real-shell-stock-clipboard PASS backend=software-headless shell_path={REAL_SHELL_PATH} quickshell_version={quickshell_version}\n\
         test=unmodified_omarchy_shell_stock_clipboard_plugin_end_to_end\n\
         result=PASS\n\
         backend=software-headless output=320x240 backend_scope=software-headless-only\n\
         shell=unmodified-omarchy-shell shell_path={REAL_SHELL_PATH} shell_pid={shell_pid}\n\
         hypr_signature={HYPR_SIGNATURE} hypr_adapter_pid={hypr_adapter_pid}\n\
         lua_adapter=external-pikes-compat-lua lua_adapter_pid={lua_adapter_pid} lua_version={lua_version}\n\
         config_source={LUA_PINNED_CONFIG}/hyprland.lua config_copy_verified=true config_unmodified=yes config_files={} config_bytes={} config_fnv1a64={:016x}\n\
         bindings_mode=configured bindings_generation={base_gen} bindings_records=232 bindings_native=86 bindings_aliases=95 bindings_globals=51 adapter_installs_ok={base_installs} adapter_reloads_ok={base_reloads} adapter_installs_rejected=0\n\
         base_layer_count={base_layer_count} base_layer_keys={base_layer_keys} usable_area=0,26,320,214\n\
         plugin_id=omarchy.clipboard plugin_enabled=true plugin_kinds_overlay=true plugin_count={}\n\
         data_control_allowlist={allowlist_text} data_control_allowlist_count={} data_control_watcher_ready={watcher_ready} history_file_initialized=true\n\
         copied_text={clip_text} wl_copy_exit=ok wl_paste_roundtrip={paste_roundtrip_text} history_entries={history_entries_before_overlay} history_index={recorded_index}\n\
         stock_paste_helper=omarchy-clipboard-paste-text stock_paste_helper_exit=ok\n\
         overlay_shortcut=SUPER+CTRL+V overlay_global_target=omarchy:panel.omarchy.clipboard overlay_layer_key={overlay_key} overlay_layer_order={overlay_order} overlay_layer=3 overlay_namespace_len=17 overlay_geometry=0,0,320,240\n\
         overlay_output_hash={:#018x} overlay_diff_pixels={overlay_diff_pixels} baseline_output_hash={:#018x} overlay_layer_count={} overlay_status_layer_count={}\n\
         overlay_close_path=synthetic_escape overlay_close_escape_response={escape_response:?} closed_output_hash={:#018x} closed_matches_baseline=true closed_diff_pixels=0\n\
         shell_log_clean=true warn_hyprland_instance_signature_unset={} warn_hyprland_ipc_errors={} warn_hyprland_toplevel_mapping={} warn_hyprland_focus_grab={} warn_idle_notify={} warn_global_shortcut_protocol={} warn_hyprctl_missing={}\n\
         clipboard_consumer_proof=real unmodified Omarchy shell stock omarchy.clipboard plugin loaded at startup (overlay keepLoaded, first-party enabled); shell wl-paste --watch watcher captured real wl-copy text through the authority trusted data-control allowlist into clipboard-history.json; pinned omarchy-clipboard-paste-text read that history entry and re-copied via real wl-copy observed by independent wl-paste; pinned SUPER+CTRL+V global shortcut opened the stock omarchy-clipboard overlay layer and changed the rendered output; synthetic Escape delivered to the overlay's exclusive keyboard focus closed it and restored byte-exact baseline.\n\
         non_claim_services=no DBus/PipeWire/NetworkManager/UPower/PAM/polkit/network/audio/tray; no python3 (sweep.sh python path is skipped on a fresh history); image clipboard entries/capture.sh image branch not exercised; no physical GPU/DRM/input/seat/login; software-headless 320x240 only\n\
         shell_descendant_count={shell_descendant_count} lua_descendant_count={lua_descendant_count} shell_children_reaped=true lua_children_reaped=true shell_gone=true hypr_adapter_gone=true lua_adapter_gone=true session_quit=true worker_gone=true\n\
         elapsed_ms={}\n",
        fx.config_files,
        fx.config_bytes,
        fx.config_hash,
        plugin_entries.len(),
        allowlist.len(),
        overlay_stats.hash,
        baseline_stats.hash,
        overlay_layout.len(),
        overlay_status["layer_count"],
        closed_stats.hash,
        log_summary.hyprland_unset,
        log_summary.hyprland_ipc_errors,
        log_summary.hyprland_toplevel_mapping,
        log_summary.hyprland_focus_grab,
        log_summary.idle_notify,
        log_summary.global_shortcut_protocol,
        log_summary.hyprctl,
        started.elapsed().as_millis(),
    );
    write_artifact("real-omarchy-shell-stock-clipboard", &summary);
    copy_artifact_log("clipboard-qs.out", &shell.out_path);
    copy_artifact_log("clipboard-qs.err", &shell.log_path);
    copy_artifact_log("clipboard-hypr-adapter.log", &hypr_adapter.log_path);
    copy_artifact_log("clipboard-hypr-adapter.err", &hypr_adapter.proc.out_path);
    copy_artifact_log("clipboard-lua-adapter.log", &lua_log);
    copy_artifact_log("clipboard-lua-adapter.err", &lua_adapter.err_path);
    let _ = (&ctx, &mut shell, &mut hypr_adapter);
}

// ---------------------------------------------------------------------------
// D226: unmodified Omarchy lock-screen / Quickshell session-locker provenance
// ---------------------------------------------------------------------------

const D226_ORD_COL: [u8; 4] = [0x20, 0x30, 0x40, 0xFF];
const D226_LOCK1: [u8; 4] = [0x33, 0x22, 0x11, 0xFF];
const D226_LOCK2: [u8; 4] = [0x66, 0x55, 0x44, 0xFF];
const D226_LOCK3: [u8; 4] = [0x99, 0x88, 0x77, 0xFF];

fn qml_quote_path(path: &Path) -> String {
    format!("\"{}\"", path.display())
}

fn write_lock_harness_qml(
    path: &Path,
    color: &str,
    unlock_file: &Path,
    ctl_socket: Option<&Path>,
    takeover: bool,
) {
    let template = r#"import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Wayland

ShellRoot {
  id: root
  property bool lockedNow: false
  property bool challengeSent: false
  property string pendingNonce: ""
  property bool authorizeRequested: false
  property bool authorizeSent: false
  property bool authorized: false
  readonly property string unlockPath: __UNLOCK__
  readonly property string ctlPath: __CTL__
  readonly property bool requireTakeover: __TAKEOVER__
  readonly property string lockColor: "__COLOR__"

  function maybeUnlock() {
    if (String(unlockView.text() || "").trim() === "unlock" && root.lockedNow) {
      root.lockedNow = false
      console.log("PIKES_LOCK_HARNESS unlock")
    }
  }
  function sendChallenge() {
    if (!root.requireTakeover || root.challengeSent) return
    root.challengeSent = true
    challengeSocket.write("lock-takeover-challenge\n")
    challengeSocket.flush()
    console.log("PIKES_LOCK_HARNESS challenge")
  }
  function handleChallenge(data) {
    var lines = String(data || "").split("\n")
    for (var i = 0; i < lines.length; i++) {
      var match = lines[i].trim().match(/nonce=([0-9]+)/)
      if (match) {
        root.pendingNonce = match[1]
        root.authorizeRequested = true
        authorizeSocket.connected = true
      }
    }
  }
  function sendAuthorize() {
    if (!root.authorizeRequested || root.authorizeSent) return
    root.authorizeSent = true
    authorizeSocket.write("lock-takeover-authorize " + root.pendingNonce + "\n")
    authorizeSocket.flush()
    console.log("PIKES_LOCK_HARNESS authorize " + root.pendingNonce)
  }
  function handleAuthorize(data) {
    var lines = String(data || "").split("\n")
    for (var i = 0; i < lines.length; i++) {
      if (lines[i].trim() === "ok authorized" && !root.authorized) {
        root.authorized = true
        root.lockedNow = true
        console.log("PIKES_LOCK_HARNESS authorized")
      }
    }
  }

  WlSessionLock {
    id: sessionLock
    locked: root.lockedNow
    onSecureStateChanged: console.log("PIKES_LOCK_HARNESS secure=" + secure)
    onLockStateChanged: console.log("PIKES_LOCK_HARNESS locked=" + locked)
    WlSessionLockSurface {
      color: root.lockColor
      Rectangle { anchors.fill: parent; color: root.lockColor }
    }
  }
  FileView {
    id: unlockView
    path: root.unlockPath
    watchChanges: true
    printErrors: false
    onLoaded: root.maybeUnlock()
    onFileChanged: reload()
  }
  Socket {
    id: challengeSocket
    path: root.ctlPath
    parser: SplitParser {
      splitMarker: "\n"
      onRead: function(data) { root.handleChallenge(data) }
    }
    onConnectionStateChanged: {
      if (connected) root.sendChallenge()
    }
  }
  Socket {
    id: authorizeSocket
    path: root.ctlPath
    parser: SplitParser {
      splitMarker: "\n"
      onRead: function(data) { root.handleAuthorize(data) }
    }
    onConnectionStateChanged: {
      if (connected) root.sendAuthorize()
    }
  }
  Component.onCompleted: {
    console.log("PIKES_LOCK_HARNESS start")
    if (root.requireTakeover) {
      challengeSocket.connected = true
    } else {
      root.lockedNow = true
    }
  }
}
"#;
    let ctl = ctl_socket
        .map(qml_quote_path)
        .unwrap_or_else(|| "\"\"".to_string());
    let qml = template
        .replace("__UNLOCK__", &qml_quote_path(unlock_file))
        .replace("__CTL__", &ctl)
        .replace("__TAKEOVER__", if takeover { "true" } else { "false" })
        .replace("__COLOR__", color);
    fs::write(path, qml).expect("write lock harness QML");
}

fn configure_lock_session_env(sess: &SessionProc, ctx: &RealShellCtx) {
    common::configure_session_env(
        sess,
        &ctx.home,
        &ctx.bin_dir,
        Path::new(REAL_OMARCHY_PATH),
        Path::new("/bin/sh"),
    );
    for (name, value) in [
        ("XDG_DATA_DIRS", "/usr/local/share:/usr/share"),
        ("QT_QPA_PLATFORM", "wayland"),
        ("QT_QUICK_BACKEND", "software"),
        ("QT_LOGGING_RULES", "*.debug=false"),
        ("NO_AT_BRIDGE", "1"),
    ] {
        let response = sess.session_env(name, value);
        assert!(
            response.starts_with("ok env"),
            "session-env {name}: {response}"
        );
    }
}

fn lock_harness_log_path(config_path: &Path) -> PathBuf {
    config_path.with_extension("qs.log")
}

fn lock_harness_out_path(config_path: &Path) -> PathBuf {
    config_path.with_extension("qs.out")
}

fn spawn_lock_session_child(
    sess: &SessionProc,
    quickshell: &Path,
    config_path: &Path,
    what: &str,
) -> u32 {
    let mut command = format!(
        "exec {} -n -p {}",
        sh_quote(quickshell),
        sh_quote(config_path)
    );
    if config_path.is_file() {
        command.push_str(&format!(
            " > {} 2> {}",
            sh_quote(&lock_harness_out_path(config_path)),
            sh_quote(&lock_harness_log_path(config_path))
        ));
    }
    let response = sess.session_exec(&command, None, true);
    let pid: u32 = response
        .trim()
        .strip_prefix("ok exec pid=")
        .and_then(|raw| raw.split_whitespace().next())
        .and_then(|raw| raw.parse().ok())
        .unwrap_or_else(|| panic!("{what}: session-exec failed: {response:?}"));
    let st = sess.wait_status(
        |s| s.get("session_locker_group") == Some(&pid.to_string()),
        T,
        what,
    );
    assert_eq!(st["session_locker_group"], pid.to_string());
    pid
}

fn wait_lock_harness_locked(
    sess: &SessionProc,
    epoch: u64,
    color: [u8; 4],
    what: &str,
) -> BTreeMap<String, String> {
    let expected = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color,
    }]);
    let status = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("lock_outputs_secure_verified")
                    .is_some_and(|v| v == "1")
                && s.get("lock_surfaces").is_some_and(|v| v == "1")
                && s.get("lock_surface_keys")
                    .is_some_and(|keys| !keys.is_empty() && keys != "-")
                && s.get("keyboard_focus") == s.get("lock_surface_keys")
        },
        STEP_BOUND,
        what,
    );
    sess.wait_output_raw(epoch, &expected, STEP_BOUND, what);
    status
}

fn wait_lock_harness_locked_with_log(
    sess: &SessionProc,
    epoch: u64,
    color: [u8; 4],
    what: &str,
    config_path: &Path,
) -> BTreeMap<String, String> {
    let expected = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color,
    }]);
    let deadline = Instant::now() + STEP_BOUND;
    loop {
        let status = sess.status();
        let locked = status.get("lock_phase").is_some_and(|v| v == "locked")
            && status.get("locked").is_some_and(|v| v == "1")
            && status
                .get("lock_outputs_secure_verified")
                .is_some_and(|v| v == "1")
            && status.get("lock_surfaces").is_some_and(|v| v == "1")
            && status
                .get("lock_surface_keys")
                .is_some_and(|keys| !keys.is_empty() && keys != "-")
            && status.get("keyboard_focus") == status.get("lock_surface_keys");
        if locked {
            if let Some((header, pixels)) = sess.read_output() {
                if header.epoch >= epoch && pixels == expected {
                    return status;
                }
            }
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for {what}; status={status:?}; qs_out={:?}; qs_log={:?}",
                fs::read_to_string(lock_harness_out_path(config_path)).unwrap_or_default(),
                fs::read_to_string(lock_harness_log_path(config_path)).unwrap_or_default()
            );
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn ordinary_window_info(sess: &SessionProc, app_id: &str) -> (u64, String) {
    let workspace = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Workspace,
    });
    let window_id = array_field(&workspace, "windows")
        .iter()
        .find(|window| window.field("app_id").and_then(JsonValue::as_str) == Some(app_id))
        .and_then(|window| window.field("window_id").and_then(JsonValue::as_u64))
        .unwrap_or_else(|| panic!("window {app_id} missing from inspect workspace"));
    (
        window_id,
        str_field(&workspace, "authority_session_id").to_string(),
    )
}

fn assert_lock_capture_and_agent_input_denied(
    sess: &SessionProc,
    ordinary: &mut WmFixtureClient,
    window_id: u64,
    session_id: &str,
    what: &str,
) {
    let capture = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, None, None),
    );
    assert_capture_error(&capture, "locked");
    let keys_before = ordinary.key_count();
    let response = sess.control_cmd(&ControlCommand::Input {
        window_id,
        expected_layout_generation: None,
        expected_hierarchy_generation: None,
        expected_session_id: session_id.to_string(),
        action: InputAction::Key {
            keycode: KEY_A,
            modifiers: 0,
        },
    });
    assert!(
        !bool_field(&response, "ok"),
        "{what}: agent input accepted while locked: {response:?}"
    );
    assert_eq!(str_field(&response, "error"), "locked", "{what}");
    ordinary
        .pump(Duration::from_millis(25))
        .expect("ordinary pump");
    assert_eq!(
        ordinary.key_count(),
        keys_before,
        "{what}: ordinary agent input leaked"
    );
}

fn assert_capture_ok_after_unlock(sess: &SessionProc, window_id: u64, what: &str) {
    let reply = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, None, None),
    );
    assert!(
        bool_field(&reply.value, "ok"),
        "{what}: capture after unlock failed: {}",
        reply.raw
    );
    assert!(
        reply.image.is_some(),
        "{what}: successful capture missing image descriptor"
    );
}

struct LockLuaAdapter {
    child: Child,
    pid: u32,
    log: PathBuf,
    base: PathBuf,
    reaped: bool,
}

impl LockLuaAdapter {
    fn spawn(sess: &SessionProc, tag: &str, root: &Path) -> Self {
        let base = root.join(format!("lua-{tag}"));
        let home = base.join("home");
        for dir in [
            home.join(".config"),
            home.join(".local/state"),
            home.join(".local/share"),
            home.join(".cache"),
        ] {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&dir)
                .expect("create lock Lua adapter home dir");
        }
        let config_path = home.join(".config/lock-provenance.lua");
        fs::write(
            &config_path,
            "hl.bind(\"SUPER + X\", hl.dsp.exec_cmd(\"true\"))\n",
        )
        .expect("write lock Lua adapter config");
        let log = base.join("adapter.log");
        let display = sess
            .socket_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("wayland-0")
            .to_string();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_pikes-compat-lua"));
        cmd.arg("--runtime-dir")
            .arg(&sess.runtime_dir)
            .arg("--config")
            .arg(&config_path)
            .arg("--home")
            .arg(&home)
            .arg("--omarchy-path")
            .arg(REAL_OMARCHY_PATH)
            .arg("--log")
            .arg(&log)
            .arg("--lua-timeout-ms")
            .arg("3000")
            .arg("--config-mode")
            .arg("trusted")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        cmd.env_clear()
            .env(
                "PATH",
                "/usr/share/omarchy/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
            )
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_STATE_HOME", home.join(".local/state"))
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("XDG_RUNTIME_DIR", &sess.runtime_dir)
            .env("WAYLAND_DISPLAY", display)
            .env("XDG_CURRENT_DESKTOP", "Hyprland")
            .env("OMARCHY_PATH", REAL_OMARCHY_PATH)
            .env("LANG", "C.UTF-8")
            .env("LC_ALL", "C.UTF-8")
            .env("TMPDIR", "/tmp");
        let child = cmd.spawn().expect("spawn pikes-compat-lua lock fixture");
        let pid = child.id();
        Self {
            child,
            pid,
            log,
            base,
            reaped: false,
        }
    }

    fn kill(&mut self) {
        if self.reaped {
            return;
        }
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
        self.reaped = true;
    }
}

impl Drop for LockLuaAdapter {
    fn drop(&mut self) {
        if !self.reaped {
            if matches!(self.child.try_wait(), Ok(None)) {
                let _ = self.child.kill();
            }
            let _ = self.child.wait();
            self.reaped = true;
        }
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn wait_lock_lua_adapter(
    sess: &SessionProc,
    connected: bool,
    what: &str,
) -> BTreeMap<String, String> {
    let expected = if connected { "1" } else { "0" };
    sess.wait_status(
        |s| {
            s.get("adapter_connected").map(String::as_str) == Some(expected)
                && (!connected || s.get("bindings_installed").map(String::as_str) == Some("1"))
        },
        STEP_BOUND,
        what,
    )
}

#[ignore = "run via ./lab/run omarchy-court (D226 real Quickshell session-locker provenance and unmodified stock lock plugin environment check)"]
#[test]
fn unmodified_omarchy_lock_screen_session_locker_provenance() {
    let started = Instant::now();
    let quickshell_version = quickshell_version_string();
    let quickshell = fs::canonicalize("/usr/bin/quickshell")
        .expect("canonical /usr/bin/quickshell in pinned lab image");
    let theme_path = Path::new(THEME_PATH);
    assert!(theme_path.exists(), "pinned theme missing: {THEME_PATH}");
    assert!(
        Path::new(REAL_SHELL_QML).exists(),
        "pinned unmodified Omarchy shell QML missing: {REAL_SHELL_QML}"
    );
    let test_exe = fs::canonicalize(std::env::current_exe().expect("current exe"))
        .expect("canonical test exe");

    // --- Actual unmodified pinned Omarchy shell lock plugin (stock files) ---
    // The primary lab image has no /etc/pam.d/omarchy-lock-password; the
    // unmodified lock plugin must truthfully answer missing-pam without
    // requesting the compositor lock. No PAM file or stock file is created or
    // modified.
    let stock_missing_pam = {
        let mut sess = SessionProc::launch_wm_with_theme_lockers_and_controllers(
            theme_path,
            std::slice::from_ref(&quickshell),
            &[],
        );
        sess.wait_epoch_running(1, T);
        let ctx = RealShellCtx::new(&sess);
        configure_lock_session_env(&sess, &ctx);
        let stock_pid = spawn_lock_session_child(
            &sess,
            &quickshell,
            Path::new(REAL_SHELL_PATH),
            "unmodified Omarchy shell marked session child",
        );
        wait_until(
            || {
                let reply = run_qs_ipc(&ctx, &["shell", "ping"]);
                reply.success && reply.stdout.trim() == "ok"
            },
            STEP_BOUND,
            "unmodified Omarchy shell ready",
        )
        .expect("unmodified Omarchy shell ready");
        let status_reply = run_qs_ipc(&ctx, &["lock", "status"]);
        assert!(
            status_reply.success,
            "stock lock status failed: stdout={:?} stderr={:?}",
            status_reply.stdout, status_reply.stderr
        );
        assert!(
            status_reply.stdout.contains("\"passwordPam\":false"),
            "stock lock status must report missing PAM configuration: {:?}",
            status_reply.stdout
        );
        let lock_reply = run_qs_ipc(&ctx, &["lock", "lock"]);
        assert!(
            lock_reply.success,
            "stock lock lock failed: stdout={:?} stderr={:?}",
            lock_reply.stdout, lock_reply.stderr
        );
        assert_eq!(
            lock_reply.stdout.trim(),
            "missing-pam",
            "unmodified stock lock plugin must return missing-pam without PAM"
        );
        let st = sess.status();
        assert_eq!(st["lock_phase"], "unlocked");
        assert_eq!(st["locked"], "0");
        assert_eq!(st["lock_surfaces"], "0");
        assert_eq!(st["session_locker_group"], stock_pid.to_string());
        let descendants = all_descendants(stock_pid);
        sess.quit();
        wait_proc_gone(stock_pid, STEP_BOUND).expect("stock shell reaped");
        for pid in descendants {
            if proc_alive(pid) {
                let _ = kill_process(Pid::from_raw(pid as i32).expect("pid"), Signal::KILL);
            }
            wait_proc_gone(pid, STEP_BOUND).expect("stock shell descendant reaped");
        }
        true
    };
    assert!(stock_missing_pam);

    // --- Real Quickshell WlSessionLock harness (same binary/protocol) ---
    let mut sess = SessionProc::launch_wm_with_theme_lockers_and_controllers(
        theme_path,
        std::slice::from_ref(&quickshell),
        &[format!("{},capture,input", test_exe.display())],
    );
    sess.wait_epoch_running(1, T);
    let ctx = RealShellCtx::new(&sess);
    configure_lock_session_env(&sess, &ctx);
    let harness_dir = sess.runtime_dir.join("d226-lock-harness");
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&harness_dir)
        .expect("create D226 lock harness dir");

    let mut ordinary = WmFixtureClient::connect(&sess.socket_path, true).expect("ordinary app");
    ordinary.set_title("pikes-d226");
    ordinary.set_app_id("pikes.d226");
    ordinary
        .commit_solid(D226_ORD_COL, 320, 240, T)
        .expect("ordinary app solid frame");
    let (_, ordinary_layout) = wait_wm(
        &sess,
        |layout| {
            layout.len() == 1
                && layout[0].visible
                && layout[0].focused
                && layout[0].tile_w == 320
                && layout[0].tile_h == 240
        },
        "ordinary tiled app",
    );
    let ordinary_key = ordinary_layout[0].key();
    let ordinary_st = sess.wait_status(
        |s| {
            s.get("keyboard_focus").is_some_and(|v| v == &ordinary_key)
                && s.get("wm_focus").is_some_and(|v| v == &ordinary_key)
        },
        T,
        "ordinary app focus",
    );
    let ordinary_connection = ordinary_st["active_connection_ids"].clone();
    ordinary
        .wait_keyboard_enter_count(1, T)
        .expect("ordinary keyboard enter");
    let ordinary_expected = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: D226_ORD_COL,
    }]);
    sess.wait_output_raw(1, &ordinary_expected, STEP_BOUND, "ordinary baseline frame");
    let (window_id, session_id) = ordinary_window_info(&sess, "pikes.d226");

    let mut adapter = LockLuaAdapter::spawn(&sess, "a", &harness_dir);
    wait_lock_lua_adapter(&sess, true, "initial Lua adapter connected");
    let adapter_pid = adapter.pid;

    // 1. Real Quickshell acquires the session lock from a marked session child
    // process group on the ordinary Wayland socket.
    let unlock1 = harness_dir.join("unlock1.txt");
    let qml1 = harness_dir.join("harness1.qml");
    write_lock_harness_qml(&qml1, "#112233", &unlock1, None, false);
    let harness1 = spawn_lock_session_child(
        &sess,
        &quickshell,
        &qml1,
        "Quickshell lock harness session child",
    );
    let locked1 =
        wait_lock_harness_locked_with_log(&sess, 1, D226_LOCK1, "Quickshell session lock", &qml1);
    assert_eq!(locked1["session_locker_group"], harness1.to_string());
    assert_eq!(locked1["lock_outputs_committed"], "1");
    assert!(locked1["lock_surface_commits"].parse::<u64>().unwrap() >= 1);
    let lock_owner = locked1["lock_owner"].clone();
    let lock_keys = locked1["lock_surface_keys"].clone();
    assert_ne!(lock_owner, "-");
    assert!(proc_alive(harness1));
    assert!(locked1["active_connection_ids"]
        .split(',')
        .any(|id| id == ordinary_connection));
    ctl_ok(&sess, "synthetic-pointer-move 100 100");
    let input_st = sess.wait_status(
        |s| s.get("pointer_focus") == s.get("lock_surface_keys"),
        T,
        "lock pointer focus",
    );
    assert_eq!(input_st["keyboard_focus"], lock_keys);
    let ordinary_keys_before = ordinary.key_count();
    synth_key(&sess, KEY_A);
    ordinary
        .pump(Duration::from_millis(25))
        .expect("ordinary pump");
    assert_eq!(ordinary.key_count(), ordinary_keys_before);
    assert_eq!(sess.status()["keyboard_focus"], lock_keys);
    assert_lock_capture_and_agent_input_denied(
        &sess,
        &mut ordinary,
        window_id,
        &session_id,
        "locked Quickshell",
    );

    // 2. Renderer SIGKILL while locked: new epoch restores the exact lock frame
    // with the locker connection/input intact and no ordinary frame leak.
    let epoch_locked = sess.epoch();
    let locked_worker = sess.worker_pid();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch_locked + 1, T);
    let restored = wait_lock_harness_locked(
        &sess,
        epoch_locked + 1,
        D226_LOCK1,
        "lock restored after renderer SIGKILL",
    );
    assert_ne!(restored["worker_pid"], locked_worker.to_string());
    assert_eq!(restored["lock_owner"], lock_owner);
    assert_eq!(restored["keyboard_focus"], lock_keys);
    assert_eq!(restored["session_locker_group"], harness1.to_string());
    assert!(proc_alive(harness1));
    assert_lock_capture_and_agent_input_denied(
        &sess,
        &mut ordinary,
        window_id,
        &session_id,
        "locked after renderer SIGKILL",
    );

    // 3. Adapter termination/replacement while locked: lock and ordinary app
    // survive; capture/agent input remain rejected.
    adapter.kill();
    wait_lock_lua_adapter(&sess, false, "Lua adapter terminated while locked");
    let after_adapter_kill = wait_lock_harness_locked(
        &sess,
        epoch_locked + 1,
        D226_LOCK1,
        "lock survives adapter termination",
    );
    assert_eq!(after_adapter_kill["lock_owner"], lock_owner);
    assert!(proc_alive(harness1));
    assert_lock_capture_and_agent_input_denied(
        &sess,
        &mut ordinary,
        window_id,
        &session_id,
        "adapter terminated while locked",
    );
    let mut adapter2 = LockLuaAdapter::spawn(&sess, "b", &harness_dir);
    wait_lock_lua_adapter(
        &sess,
        true,
        "replacement Lua adapter connected while locked",
    );
    let adapter2_pid = adapter2.pid;
    assert_ne!(adapter2_pid, adapter_pid);
    let after_adapter_replace = wait_lock_harness_locked(
        &sess,
        epoch_locked + 1,
        D226_LOCK1,
        "lock survives adapter replacement",
    );
    assert_eq!(after_adapter_replace["lock_owner"], lock_owner);
    assert!(proc_alive(harness1));
    assert_lock_capture_and_agent_input_denied(
        &sess,
        &mut ordinary,
        window_id,
        &session_id,
        "adapter replaced while locked",
    );

    // 4. Unlock through the authorized Quickshell locker restores the exact
    // prior frame and focus/input routing.
    fs::write(&unlock1, b"unlock\n").expect("write harness1 unlock");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "unlocked")
                && s.get("locked").is_some_and(|v| v == "0")
                && s.get("lock_surfaces").is_some_and(|v| v == "0")
                && s.get("lock_content_layers").is_some_and(|v| v == "0")
        },
        STEP_BOUND,
        "unlocked by authorized Quickshell locker",
    );
    sess.wait_output_raw(
        epoch_locked + 1,
        &ordinary_expected,
        STEP_BOUND,
        "ordinary frame restored after Quickshell unlock",
    );
    let unlocked = wait_quiet(&sess, "post Quickshell unlock quiet");
    assert_eq!(unlocked["keyboard_focus"], ordinary_key);
    assert_eq!(unlocked["wm_focus"], ordinary_key);
    let ordinary_keys_before = ordinary.key_count();
    synth_key(&sess, KEY_A);
    ordinary
        .wait_key_count(ordinary_keys_before + 2, T)
        .expect("ordinary input restored after unlock");
    assert_capture_ok_after_unlock(&sess, window_id, "after Quickshell unlock");

    // Release the marked role group for the next locker phase.
    kill_process_group(
        Pid::from_raw(harness1 as i32).expect("harness1"),
        Signal::KILL,
    )
    .expect("kill harness1 group");
    sess.wait_status(
        |s| {
            s.get("session_locker_group").is_some_and(|v| v == "-")
                && s.get("session_exec_live").is_some_and(|v| v == "0")
        },
        STEP_BOUND,
        "unlocked harness group reaped",
    );
    wait_proc_gone(harness1, STEP_BOUND).expect("harness1 gone");

    // 5. Locker termination while locked -> Lost with retained lock, worker
    // recovery retains the lock and never leaks an ordinary frame.
    let unlock2 = harness_dir.join("unlock2.txt");
    let qml2 = harness_dir.join("harness2.qml");
    write_lock_harness_qml(&qml2, "#445566", &unlock2, None, false);
    let harness2 = spawn_lock_session_child(
        &sess,
        &quickshell,
        &qml2,
        "second Quickshell lock harness session child",
    );
    let locked2 = wait_lock_harness_locked(
        &sess,
        epoch_locked + 1,
        D226_LOCK2,
        "second Quickshell lock",
    );
    assert_eq!(locked2["session_locker_group"], harness2.to_string());
    kill_process_group(
        Pid::from_raw(harness2 as i32).expect("harness2"),
        Signal::KILL,
    )
    .expect("kill locker harness2 while locked");
    wait_proc_gone(harness2, STEP_BOUND).expect("harness2 terminated reaped");
    let lost = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "lost")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("lock_owner").is_some_and(|v| v == "-")
                && s.get("lock_retain_on_loss").is_some_and(|v| v == "1")
                && s.get("lock_surfaces").is_some_and(|v| v == "0")
                && s.get("lock_content_layers").is_some_and(|v| v == "1")
                && s.get("keyboard_focus").is_some_and(|v| v == "-")
                && s.get("pointer_focus").is_some_and(|v| v == "-")
        },
        STEP_BOUND,
        "locker termination lost retained lock",
    );
    assert_eq!(lost["session_locker_group"], "-");
    let lock2_expected = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: D226_LOCK2,
    }]);
    sess.wait_output_raw(
        epoch_locked + 1,
        &lock2_expected,
        STEP_BOUND,
        "retained lock frame after locker termination",
    );
    assert!(sess.status()["active_connection_ids"]
        .split(',')
        .any(|id| id == ordinary_connection));
    ordinary
        .pump(Duration::from_millis(25))
        .expect("ordinary pump lost");
    assert_lock_capture_and_agent_input_denied(
        &sess,
        &mut ordinary,
        window_id,
        &session_id,
        "lost lock after locker termination",
    );

    let epoch_lost = sess.epoch();
    let lost_worker = sess.worker_pid();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch_lost + 1, T);
    sess.wait_output_raw(
        epoch_lost + 1,
        &lock2_expected,
        STEP_BOUND,
        "retained lock frame after worker SIGKILL during loss",
    );
    let recovered_lost = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "lost")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("lock_owner").is_some_and(|v| v == "-")
                && s.get("lock_content_layers").is_some_and(|v| v == "1")
                && s.get("lock_surfaces").is_some_and(|v| v == "0")
        },
        STEP_BOUND,
        "lost retained lock after worker recovery",
    );
    assert_ne!(recovered_lost["worker_pid"], lost_worker.to_string());
    assert!(recovered_lost["active_connection_ids"]
        .split(',')
        .any(|id| id == ordinary_connection));
    assert_lock_capture_and_agent_input_denied(
        &sess,
        &mut ordinary,
        window_id,
        &session_id,
        "lost lock after worker recovery",
    );

    // Stale/dead marked group: a separate allowlisted Quickshell outside any
    // live marked session group is rejected while Lost, with no state change.
    let rejected_before = sess.status()["lock_rejected_unauthorized"]
        .parse::<u64>()
        .unwrap();
    let qml_outside = harness_dir.join("outside.qml");
    let unlock_outside = harness_dir.join("outside-unlock.txt");
    write_lock_harness_qml(&qml_outside, "#eeeeee", &unlock_outside, None, false);
    let out_path = harness_dir.join("outside.out");
    let err_path = harness_dir.join("outside.err");
    let mut outside_cmd = Command::new(&quickshell);
    outside_cmd.arg("-n").arg("-p").arg(&qml_outside);
    ctx.configure(&mut outside_cmd);
    outside_cmd
        .stdin(Stdio::null())
        .stdout(Stdio::from(
            File::create(&out_path).expect("outside stdout"),
        ))
        .stderr(Stdio::from(
            File::create(&err_path).expect("outside stderr"),
        ));
    let mut outside = outside_cmd.spawn().expect("spawn outside Quickshell");
    let outside_pid = outside.id();
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "lost")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("lock_rejected_unauthorized")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > rejected_before)
        },
        STEP_BOUND,
        "allowlisted Quickshell outside marked group rejected during loss",
    );
    sess.wait_output_raw(
        epoch_lost + 1,
        &lock2_expected,
        STEP_BOUND,
        "lock unchanged after outside Quickshell rejection",
    );
    let _ = outside.kill();
    let _ = outside.wait();
    wait_proc_gone(outside_pid, STEP_BOUND).expect("outside Quickshell reaped");

    // 6. Authenticated recovery: a new marked Quickshell performs the trusted
    // locker challenge/authorize handshake from its own process, takes over
    // the Lost lock on the ordinary socket, then unlocks to the exact prior
    // ordinary frame and focus.
    let unlock3 = harness_dir.join("unlock3.txt");
    let qml3 = harness_dir.join("harness3.qml");
    let ctl_socket = sess.runtime_dir.join("ctl.sock");
    write_lock_harness_qml(&qml3, "#778899", &unlock3, Some(&ctl_socket), true);
    let harness3 = spawn_lock_session_child(
        &sess,
        &quickshell,
        &qml3,
        "authenticated takeover Quickshell session child",
    );
    let takeover = wait_lock_harness_locked_with_log(
        &sess,
        epoch_lost + 1,
        D226_LOCK3,
        "authenticated Quickshell takeover lock",
        &qml3,
    );
    assert_eq!(takeover["lock_takeovers"], "1");
    assert_eq!(takeover["lock_takeover_authorized"], "1");
    assert_eq!(takeover["session_locker_group"], harness3.to_string());
    assert_ne!(takeover["lock_owner"], "-");
    assert!(proc_alive(harness3));
    assert!(takeover["active_connection_ids"]
        .split(',')
        .any(|id| id == ordinary_connection));
    assert_lock_capture_and_agent_input_denied(
        &sess,
        &mut ordinary,
        window_id,
        &session_id,
        "takeover lock",
    );
    fs::write(&unlock3, b"unlock\n").expect("write harness3 unlock");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "unlocked")
                && s.get("locked").is_some_and(|v| v == "0")
                && s.get("lock_surfaces").is_some_and(|v| v == "0")
                && s.get("lock_content_layers").is_some_and(|v| v == "0")
        },
        STEP_BOUND,
        "unlocked after authenticated takeover",
    );
    sess.wait_output_raw(
        epoch_lost + 1,
        &ordinary_expected,
        STEP_BOUND,
        "exact prior ordinary frame restored after takeover unlock",
    );
    let final_unlocked = wait_quiet(&sess, "post takeover unlock quiet");
    assert_eq!(final_unlocked["keyboard_focus"], ordinary_key);
    assert_eq!(final_unlocked["wm_focus"], ordinary_key);
    assert_eq!(final_unlocked["lock_takeovers"], "1");
    assert!(final_unlocked["lock_unlocks"].parse::<u64>().unwrap() >= 1);
    let ordinary_keys_before = ordinary.key_count();
    synth_key(&sess, KEY_A);
    ordinary
        .wait_key_count(ordinary_keys_before + 2, T)
        .expect("ordinary input restored after takeover unlock");
    assert_capture_ok_after_unlock(&sess, window_id, "after takeover unlock");

    // Clean teardown: harnesses, adapters, authority/worker.
    kill_process_group(
        Pid::from_raw(harness3 as i32).expect("harness3"),
        Signal::KILL,
    )
    .expect("kill harness3 group");
    sess.wait_status(
        |s| s.get("session_locker_group").is_some_and(|v| v == "-"),
        STEP_BOUND,
        "harness3 marked group cleared",
    );
    wait_proc_gone(harness3, STEP_BOUND).expect("harness3 gone");
    adapter2.kill();
    let last_worker = sess.worker_pid();
    sess.quit();
    wait_proc_gone(sess.pid, STEP_BOUND).expect("authority reaped");
    wait_proc_gone(last_worker, STEP_BOUND).expect("worker reaped");
    assert!(
        started.elapsed() < Duration::from_secs(180),
        "D226 lock-screen court exceeded bounded duration: {:?}",
        started.elapsed()
    );

    let summary = format!(
        "test=unmodified_omarchy_lock_screen_session_locker_provenance\n\
         result=PASS\n\
         backend=software-headless output=320x240\n\
         quickshell_version={quickshell_version}\n\
         quickshell={}\n\
         unmodified_stock_shell={REAL_SHELL_PATH}\n\
         stock_lock_lock=missing-pam stock_pam_configured=false stock_lock_environment_blocked=true (no /etc/pam.d/omarchy-lock-password in pinned image; stock files unmodified; no PAM faked)\n\
         lock_harness=minimal_quickshell_WlSessionLock_WlSessionLockSurface (real Quickshell binary/protocol; labeled harness, not stock)\n\
         ordinary_app_connection={ordinary_connection} focus={ordinary_key}\n\
         lock1_surface_configured_acked_committed=true lock1_frame_exact=true lock1_secure_verified=1 lock1_input_focus={lock_keys}\n\
         lock1_locker_pid={harness1} lock1_lock_owner={lock_owner}\n\
         renderer_sigkill_while_locked_lock_restored=true locker_connection_intact=true ordinary_app_alive=true\n\
         adapter_terminated_and_replaced_while_locked=true adapter_pids={adapter_pid}->{adapter2_pid} lock_survived=true ordinary_app_survived=true\n\
         capture_and_agent_input_denied_while_locked=true\n\
         unlock_restored_exact_prior_frame=true unlock_restored_focus=true ordinary_input_after_unlock=true\n\
         locker_termination_while_locked=lost_retained=true lock2_frame_retained=true worker_sigkill_during_loss_retained=true no_ordinary_frame_leak=true\n\
         outside_allowlisted_quickshell_rejected=true stale_marked_group_rejected=true\n\
         authenticated_takeover_from_marked_quickshell=true lock_takeovers={} lock_takeover_authorized={} takeover_unlock_exact_restore=true\n\
         elapsed_ms={}\n",
        quickshell.display(),
        takeover["lock_takeovers"],
        takeover["lock_takeover_authorized"],
        started.elapsed().as_millis(),
    );
    write_artifact("lock-screen-provenance", &summary);
    copy_artifact_log("lock-lua-adapter-b.log", &adapter2.log);
    let _ = (&ctx, &mut ordinary);
}
