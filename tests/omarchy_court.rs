//! Executable M1.5 end-to-end Omarchy desktop slice court: real Quickshell
//! 0.3.2 running the bounded QML slice (`lab/omarchy-slice/shell.qml`), the
//! native `pikes omarchy-adapter` process, real unmodified `foot` terminals
//! and the production Pikes authority with `--wm --theme` and a fail-closed
//! session lock, across deliberate presentation-worker SIGKILLs.
//!
//! `#[ignore]` in the default suite because it runs pinned graphical binaries;
//! run with `./lab/run omarchy-court` (offline, bounded, pinned lab image).

mod common;

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use common::{
    expected_solid_scene, parse_layer_layout, parse_usable_area, parse_wm_layout, wait_until,
    LayerLayoutEntry, LockFixtureClient, SessionProc, SolidLayer, WmLayoutEntry,
};
use pikes::core::theme::{parse_omarchy_colors, rgb_to_xrgb_bytes, xrgb_bytes_to_hex};
use pikes::core::{OUTPUT_HEIGHT, OUTPUT_WIDTH};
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
