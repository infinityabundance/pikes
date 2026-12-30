//! Executable M1.3 layer-shell court: real unmodified `waybar` panel configured
//! from pinned Omarchy theme colors, exclusive zones, deterministic layer
//! stacking oracle, input routing and worker SIGKILL recovery with a real
//! unmodified `foot` terminal.
//!
//! These tests are `#[ignore]` in the default suite because they execute the
//! pinned panel and terminal binaries; run them with `./lab/run layer-court`
//! (offline, bounded, using the pinned lab image). Default-suite protocol and
//! geometry tests live in `tests/layer_shell.rs` and `src/core/layer.rs`.

mod common;

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use common::{
    parse_layer_layout, parse_usable_area, parse_wm_layout, wait_until, FixtureLayer,
    LayerFixtureClient, SessionProc, WmFixtureClient, WmLayoutEntry,
};
use pikes::core::theme::{parse_omarchy_colors, rgb_to_xrgb_bytes, xrgb_bytes_to_hex};
use pikes::core::{OUTPUT_HEIGHT, OUTPUT_WIDTH};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const STEP_BOUND: Duration = Duration::from_secs(10);
const THEME_PATH: &str = "/usr/share/omarchy/themes/tokyo-night/colors.toml";

const KEY_A: u32 = 30;
const KEY_B: u32 = 48;
const KEY_E: u32 = 18;
const KEY_F: u32 = 33;
const KEY_G: u32 = 34;
const KEY_H: u32 = 35;
const KEY_1: u32 = 2;
const KEY_2: u32 = 3;
const KEY_RETURN: u32 = 28;
const MOD_ALT: u32 = 8;

const ANCHOR_TOP_LEFT: u32 = 1 | 4;
const ANCHOR_TOP_SIDES: u32 = 1 | 4 | 8;

const PANEL_HEIGHT: u32 = 24;
const PANEL_ZONE: i32 = 24;
const PANEL_NAMESPACE_LEN: usize = 6; // "waybar"

const BG_LAYER_COL: [u8; 4] = [0x11, 0x22, 0x33, 0xFF];
const BOTTOM_LATE_COL: [u8; 4] = [0x21, 0x32, 0x43, 0xFF];
const BOTTOM_EARLY_COL: [u8; 4] = [0x31, 0x42, 0x53, 0xFF];
const WIN_COL: [u8; 4] = [0x70, 0x80, 0x90, 0xFF];
const TOP_LATE_COL: [u8; 4] = [0x41, 0x52, 0x63, 0xFF];
const TOP_EARLY_COL: [u8; 4] = [0x51, 0x62, 0x73, 0xFF];
const TOP_EARLY_COL2: [u8; 4] = [0x61, 0x72, 0x83, 0xFF];
const OVERLAY_COL: [u8; 4] = [0x81, 0x92, 0xA3, 0xFF];
const EXCL_COL: [u8; 4] = [0x91, 0xA2, 0xB3, 0xFF];
const OD_COL: [u8; 4] = [0xA1, 0xB2, 0xC3, 0xFF];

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

fn fill_rect(out: &mut [u8], x: i32, y: i32, w: u32, h: u32, color: [u8; 4]) {
    for oy in y..y.saturating_add(h as i32) {
        if oy < 0 || oy >= OUTPUT_HEIGHT as i32 {
            continue;
        }
        for ox in x..x.saturating_add(w as i32) {
            if ox < 0 || ox >= OUTPUT_WIDTH as i32 {
                continue;
            }
            let i = ((oy as usize) * OUTPUT_WIDTH as usize + ox as usize) * 4;
            out[i] = color[0];
            out[i + 1] = color[1];
            out[i + 2] = color[2];
            out[i + 3] = 0xFF;
        }
    }
}

/// Copy a full-width horizontal band of `rows` from the source frame at
/// `src_y` to `dst_y` (used for the independently captured panel pixels).
fn blit_band(out: &mut [u8], dst_y: usize, src: &[u8], src_y: usize, rows: usize) {
    let width = OUTPUT_WIDTH as usize;
    let band = width * 4;
    for row in 0..rows {
        let dst = (dst_y + row) * band;
        let s = (src_y + row) * band;
        out[dst..dst + band].copy_from_slice(&src[s..s + band]);
    }
}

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

fn waybar_version_string() -> String {
    let output = Command::new("waybar")
        .arg("--version")
        .output()
        .expect("run waybar --version (pinned lab image must include waybar)");
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    text.lines()
        .find(|line| line.contains("Waybar"))
        .unwrap_or("Waybar version: unknown")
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

fn wait_layer_layout<F: FnMut(&[common::LayerLayoutEntry]) -> bool>(
    sess: &SessionProc,
    mut pred: F,
    what: &str,
) -> (BTreeMap<String, String>, Vec<common::LayerLayoutEntry>) {
    let deadline = Instant::now() + T;
    loop {
        let status = sess.status();
        let layout = parse_layer_layout(&status).expect("parse layer_layout");
        if pred(&layout) {
            return (status, layout);
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for layer layout: {what}; status={status:?}");
        }
        thread::sleep(Duration::from_millis(3));
    }
}

fn wait_wm_layout<F: FnMut(&[WmLayoutEntry]) -> bool>(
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

#[allow(clippy::too_many_arguments)]
fn handshake_map(
    client: &mut LayerFixtureClient,
    anchor: u32,
    req_w: u32,
    req_h: u32,
    margin: (i32, i32, i32, i32),
    zone: i32,
    kb: u32,
    color: [u8; 4],
    buf_w: u32,
    buf_h: u32,
) -> common::LayerConfigureRecord {
    client.set_anchor(anchor);
    client.set_size(req_w, req_h);
    client.set_margin(margin.0, margin.1, margin.2, margin.3);
    client.set_exclusive_zone(zone);
    client.set_keyboard_interactivity(kb);
    let configure = client.handshake(T).expect("layer handshake");
    client
        .commit_solid(color, buf_w, buf_h, T)
        .expect("layer solid frame");
    configure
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
            "panel process {} exited during {context}; log={:?}",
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

fn spawn_panel(sess: &SessionProc, theme_path: &Path, theme: &ThemeExpect) -> AppProc {
    let runtime = &sess.runtime_dir;
    let panel_dir = runtime.join("panel");
    let home = panel_dir.join("home");
    let config_home = home.join("config");
    let cache_home = home.join("cache");
    let data_home = home.join("data");
    fs::create_dir_all(&config_home).expect("create panel config home");
    fs::create_dir_all(&cache_home).expect("create panel cache home");
    fs::create_dir_all(&data_home).expect("create panel data home");
    let config = panel_dir.join("config.json");
    let style = panel_dir.join("style.css");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("lab/theme_panel_config.sh");
    let status = Command::new("sh")
        .arg(&script)
        .arg(theme_path)
        .arg(&panel_dir)
        .arg(PANEL_HEIGHT.to_string())
        .status()
        .expect("run theme_panel_config.sh");
    assert!(status.success(), "theme panel config adapter failed");
    let config_text = fs::read_to_string(&config).expect("panel config readable");
    assert!(config_text.contains("\"layer\": \"top\""));
    let style_text = fs::read_to_string(&style).expect("panel style readable");
    assert!(
        style_text.contains(&format!("#{}", theme.bg_hex))
            && style_text.contains(&format!("#{}", theme.fg_hex))
            && style_text.contains(&format!("#{}", theme.accent_hex)),
        "generated panel style must contain exact theme colors: {style_text}"
    );

    let wayland_display = sess
        .socket_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("wayland-0")
        .to_string();
    let log_path = panel_dir.join("waybar.log");
    let out_path = panel_dir.join("waybar.out");
    let out_file = File::create(&out_path).expect("create waybar stdout");
    let log_file = File::create(&log_path).expect("create waybar log");
    let mut cmd = Command::new("waybar");
    cmd.arg("-c")
        .arg(&config)
        .arg("-s")
        .arg(&style)
        .arg("-l")
        .arg("warning");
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
        .env("XDG_DATA_DIRS", "/usr/local/share:/usr/share")
        .env("WAYLAND_DISPLAY", &wayland_display)
        .env("GDK_BACKEND", "wayland")
        .env("LANG", "C.UTF-8")
        .env("LC_ALL", "C.UTF-8")
        .env("TMPDIR", "/tmp")
        .stdin(Stdio::null())
        .stdout(Stdio::from(out_file))
        .stderr(Stdio::from(log_file));
    let child = cmd.spawn().expect("spawn unmodified waybar panel");
    let pid = child.id();
    AppProc {
        child,
        pid,
        log_path,
        out_path,
        reaped: false,
    }
}

fn assert_panel_log_clean(panel: &AppProc) {
    let log = panel.log_text();
    for fatal in [
        "Failed to acquire required resources",
        "does not support wlr-layer-shell",
        "Timed out waiting for initial .configure",
        "Protocol error",
    ] {
        assert!(
            !log.contains(fatal),
            "waybar log contains fatal message {fatal:?}: {log}"
        );
    }
}

fn wait_panel_mapped(
    sess: &SessionProc,
    what: &str,
) -> (BTreeMap<String, String>, common::LayerLayoutEntry) {
    let deadline = Instant::now() + T;
    loop {
        let status = sess.status();
        if status.get("phase").is_some_and(|v| v == "running")
            && status.get("accepted_connections") == Some(&"1".to_string())
            && status.get("active_connections") == Some(&"1".to_string())
            && status.get("layer_count") == Some(&"1".to_string())
            && status.get("layer_mapped") == Some(&"1".to_string())
            && status.get("layer_configured") == Some(&"1".to_string())
            && status
                .get("theme_background")
                .is_some_and(|v| v == "1a1b26")
            && status.get("theme_source").is_some_and(|v| v == "file")
            && parse_usable_area(&status).ok() == Some((0, 24, 320, 216))
        {
            let layout = parse_layer_layout(&status).expect("parse layer_layout");
            if layout.len() == 1
                && layout[0].layer == 2
                && layout[0].anchors == ANCHOR_TOP_SIDES
                && layout[0].req_w == 0
                && layout[0].req_h == PANEL_HEIGHT
                && layout[0].exclusive_zone == PANEL_ZONE
                && layout[0].keyboard == 0
                && layout[0].x == 0
                && layout[0].y == 0
                && layout[0].width == 320
                && layout[0].height == PANEL_HEIGHT
                && layout[0].mapped
                && layout[0].configured
                && layout[0].initial_configured
                && layout[0].acked_serial == Some(layout[0].serial)
                && layout[0].namespace_len == PANEL_NAMESPACE_LEN
            {
                return (status, layout[0].clone());
            }
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for real panel mapped: {what}; status={status:?}");
        }
        thread::sleep(Duration::from_millis(5));
    }
}

/// Wait for the real panel to be mapped and its theme-colored pixels stable.
fn wait_panel_pixels(
    sess: &SessionProc,
    theme: &ThemeExpect,
    what: &str,
) -> (BTreeMap<String, String>, common::LayerLayoutEntry, Vec<u8>) {
    let (status, entry) = wait_panel_mapped(sess, what);
    let pixels = wait_stable_output(
        sess,
        1,
        T,
        |p| {
            region_all(p, 100, 220, 0, PANEL_HEIGHT as usize, theme.bg)
                && count_color(p, 0, 80, 0, PANEL_HEIGHT as usize, theme.accent) >= 200
                && count_color(
                    p,
                    250,
                    OUTPUT_WIDTH as usize,
                    0,
                    PANEL_HEIGHT as usize,
                    theme.fg,
                ) >= 200
                && region_all(
                    p,
                    0,
                    OUTPUT_WIDTH as usize,
                    PANEL_HEIGHT as usize,
                    OUTPUT_HEIGHT as usize,
                    theme.bg,
                )
        },
        what,
    );
    (status, entry, pixels)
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

fn spawn_terminal(sess: &SessionProc, name: &str) -> TermProc {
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
        .arg("-w")
        .arg("320x240")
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

fn proc_children(pid: u32) -> Vec<u32> {
    let path = format!("/proc/{pid}/task/{pid}/children");
    fs::read_to_string(path)
        .unwrap_or_default()
        .split_whitespace()
        .filter_map(|s| s.parse::<u32>().ok())
        .collect()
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

fn sample_metrics(sess: &SessionProc, fd_max: &mut usize, rss_min: &mut u64, rss_max: &mut u64) {
    *fd_max = (*fd_max).max(sess.fd_count());
    let rss = sess.rss_kib();
    *rss_min = (*rss_min).min(rss);
    *rss_max = (*rss_max).max(rss);
}

fn write_artifact(name: &str, summary: &str) {
    for line in summary.lines() {
        println!("layer-court: {line}");
    }
    if let Some(dir) = std::env::var_os("PIKES_ARTIFACT_DIR") {
        let dir = PathBuf::from(dir);
        fs::create_dir_all(&dir).expect("create artifact dir");
        let path = dir.join(format!("layer-court-{name}.txt"));
        fs::write(&path, summary).expect("write layer court artifact");
        println!("layer-court artifact: {}", path.display());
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

fn panel_entry_key(layout: &[common::LayerLayoutEntry]) -> String {
    layout
        .iter()
        .find(|e| {
            e.layer == 2
                && e.exclusive_zone == PANEL_ZONE
                && e.req_h == PANEL_HEIGHT
                && e.width == 320
                && e.height == PANEL_HEIGHT
                && e.namespace_len == PANEL_NAMESPACE_LEN
        })
        .map(|e| e.key())
        .expect("real panel layer entry")
}

fn wait_foot_below_panel(sess: &SessionProc) -> (BTreeMap<String, String>, WmLayoutEntry) {
    let (status, layout) = wait_wm_layout(
        sess,
        |l| {
            l.len() == 1
                && l[0].workspace == 1
                && l[0].visible
                && l[0].x == 0
                && l[0].y == PANEL_HEIGHT as i32
                && l[0].tile_w == 320
                && l[0].tile_h == 216
                && l[0].configured_w == 320
                && l[0].configured_h == 216
                && l[0].configured_active
                && l[0].focused
                && l[0].src_w > 0
        },
        "real foot tiled below exclusive panel zone",
    );
    (status, layout[0].clone())
}

fn wait_foot_pixels(sess: &SessionProc, theme: &ThemeExpect, what: &str) -> Vec<u8> {
    wait_stable_output(
        sess,
        1,
        STEP_BOUND,
        |p| {
            region_all(p, 100, 220, 0, PANEL_HEIGHT as usize, theme.bg)
                && count_color(p, 0, 80, 0, PANEL_HEIGHT as usize, theme.accent) >= 200
                && count_color(
                    p,
                    250,
                    OUTPUT_WIDTH as usize,
                    0,
                    PANEL_HEIGHT as usize,
                    theme.fg,
                ) >= 200
                && count_color(
                    p,
                    0,
                    OUTPUT_WIDTH as usize,
                    PANEL_HEIGHT as usize,
                    OUTPUT_HEIGHT as usize,
                    theme.bg,
                ) < 40_000
        },
        what,
    )
}

#[ignore = "run via ./lab/run layer-court (requires waybar and foot in the pinned lab image)"]
#[test]
fn real_panel_terminal_theme_recovery_and_panel_liveness() {
    let started = Instant::now();
    let waybar_version = waybar_version_string();
    let foot_version = foot_version_string();
    let theme_path = Path::new(THEME_PATH);
    assert!(
        theme_path.exists(),
        "pinned theme file missing: {THEME_PATH}"
    );
    let theme = load_theme(theme_path);

    let mut sess = SessionProc::launch_wm_with_theme(theme_path);
    sess.wait_epoch_running(1, T);

    let mut panel = spawn_panel(&sess, theme_path, &theme);
    let (panel_status, panel_entry, panel_frame) =
        wait_panel_pixels(&sess, &theme, "real panel theme pixels");
    assert_eq!(panel_status["usable_area"], "0,24,320,216");
    assert_eq!(panel_status["theme_background"], "1a1b26");
    assert_eq!(panel_status["theme_source"], "file");
    let panel_key = panel_entry.key();
    assert_eq!(
        panel_key,
        panel_entry_key(&parse_layer_layout(&panel_status).unwrap())
    );
    assert_panel_log_clean(&panel);
    panel.assert_alive("initial panel map");

    // Exact panel theme pixel checks: window background region, accent block
    // and foreground block derived from the pinned colors.toml.
    assert!(region_all(&panel_frame, 100, 220, 0, 24, theme.bg));
    assert!(
        count_color(&panel_frame, 0, 80, 0, 24, theme.accent) >= 200,
        "accent block missing exact theme accent color"
    );
    assert!(
        count_color(&panel_frame, 250, 320, 0, 24, theme.fg) >= 200,
        "foreground block missing exact theme foreground color"
    );

    let mut term = spawn_terminal(&sess, "term");
    let (foot_status, foot_layout) = wait_foot_below_panel(&sess);
    let foot_key = foot_layout.key();
    assert_eq!(foot_status["accepted_connections"], "2");
    assert_eq!(foot_status["active_connections"], "2");
    assert_eq!(foot_status["keyboard_focus"], foot_key);
    assert_eq!(foot_status["wm_focus"], foot_key);
    assert_eq!(parse_usable_area(&foot_status).unwrap(), (0, 24, 320, 216));
    term.assert_alive("initial terminal tile");
    let foot_pixels = wait_foot_pixels(&sess, &theme, "panel + tiled terminal pixels");
    // Panel remains exact above the terminal tile; terminal content covers the
    // usable area below the exclusive zone.
    assert!(region_all(&foot_pixels, 100, 220, 0, 24, theme.bg));
    assert!(count_color(&foot_pixels, 0, 80, 0, 24, theme.accent) >= 200);
    assert!(count_color(&foot_pixels, 250, 320, 0, 24, theme.fg) >= 200);
    assert!(
        count_color(&foot_pixels, 0, 320, 24, 240, theme.bg) < 40_000,
        "terminal tile must occupy the usable area below the panel"
    );

    let panel_pid = panel.pid;
    let foot_pid = term.pid;
    let connections = sess.status()["active_connection_ids"].clone();
    assert_foot_log_clean(&term);

    // Workspace switch keeps panel, exclusive zone and usable area; root
    // background (authority --theme) fills the empty workspace exactly.
    shortcut(&sess, MOD_ALT, KEY_2);
    let ws2 = sess.wait_status(
        |s| {
            s.get("workspace").is_some_and(|v| v == "2")
                && s.get("layer_mapped").is_some_and(|v| v == "1")
                && s.get("layer_configured").is_some_and(|v| v == "1")
                && s.get("usable_area").is_some_and(|v| v == "0,24,320,216")
                && s.get("accepted_connections").is_some_and(|v| v == "2")
        },
        T,
        "workspace 2 keeps panel and zone",
    );
    assert_eq!(ws2["active_connection_ids"], connections);
    let ws2_layers = parse_layer_layout(&ws2).unwrap();
    assert_eq!(ws2_layers.len(), 1);
    assert_eq!(ws2_layers[0].key(), panel_key);
    assert!(ws2_layers[0].mapped && ws2_layers[0].configured);
    let ws2_pixels = wait_stable_output(
        &sess,
        1,
        T,
        |p| {
            region_all(p, 100, 220, 0, 24, theme.bg)
                && count_color(p, 0, 80, 0, 24, theme.accent) >= 200
                && count_color(p, 250, 320, 0, 24, theme.fg) >= 200
                && region_all(p, 0, 320, 24, 240, theme.bg)
        },
        "workspace 2 exact theme root + panel",
    );
    assert!(region_all(&ws2_pixels, 0, 320, 24, 240, theme.bg));
    panel.assert_alive("workspace 2 panel");
    term.assert_alive("workspace 2 terminal");

    shortcut(&sess, MOD_ALT, KEY_1);
    let (ws1_status, ws1_layout) = wait_wm_layout(
        &sess,
        |l| {
            l.len() == 1
                && l[0].key() == foot_key
                && l[0].visible
                && l[0].y == 24
                && l[0].tile_h == 216
                && l[0].focused
        },
        "workspace 1 retiled below panel",
    );
    assert_eq!(ws1_status["usable_area"], "0,24,320,216");
    assert_eq!(ws1_layout[0].key(), foot_key);
    wait_foot_pixels(&sess, &theme, "workspace 1 panel + terminal restored");

    let fd_baseline = sess.fd_count();
    let mut fd_max = fd_baseline;
    let rss_baseline = sess.rss_kib();
    let mut rss_min = rss_baseline;
    let mut rss_max = rss_baseline;
    sample_metrics(&sess, &mut fd_max, &mut rss_min, &mut rss_max);

    // Idle worker SIGKILL with real panel + terminal connected.
    let pre_kill = wait_quiet(&sess, "pre idle kill quiet");
    assert_eq!(pre_kill["accepted_connections"], "2");
    assert_eq!(pre_kill["active_connections"], "2");
    assert_eq!(pre_kill["active_connection_ids"], connections);
    assert_eq!(pre_kill["keyboard_focus"], foot_key);
    assert_eq!(pre_kill["usable_area"], "0,24,320,216");
    let pre_kill_layers = parse_layer_layout(&pre_kill).unwrap();
    assert_eq!(pre_kill_layers.len(), 1);
    assert_eq!(pre_kill_layers[0].key(), panel_key);
    let pre_kill_pixels = sess.read_output().expect("pre-kill output").1;
    let pre_kill_hash = fnv1a64(&pre_kill_pixels);
    let pre_kill_worker: u32 = pre_kill["worker_pid"].parse().expect("worker pid");
    let pre_kill_epoch: u64 = pre_kill["epoch"].parse().expect("epoch");

    sess.kill_worker(Signal::KILL);
    let epoch1 = pre_kill_epoch + 1;
    let restored = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= epoch1)
                && s.get("accepted_connections") == Some(&"2".to_string())
                && s.get("active_connection_ids") == Some(&connections)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        STEP_BOUND,
        "idle worker kill recovery with panel and terminal",
    );
    let worker1: u32 = restored["worker_pid"].parse().expect("worker1 pid");
    assert_ne!(worker1, pre_kill_worker);
    let (hdr1, rest_pixels) = sess.wait_output_raw(
        epoch1,
        &pre_kill_pixels,
        STEP_BOUND,
        "restored panel + terminal pixels",
    );
    assert_eq!(hdr1.epoch, epoch1);
    assert_eq!(hdr1.pid, worker1);
    assert_eq!(rest_pixels, pre_kill_pixels);
    assert_eq!(fnv1a64(&rest_pixels), pre_kill_hash);
    assert_eq!(restored["accepted_connections"], "2");
    assert_eq!(restored["active_connections"], "2");
    assert_eq!(restored["active_connection_ids"], connections);
    assert_eq!(restored["keyboard_focus"], foot_key);
    assert_eq!(restored["wm_focus"], foot_key);
    assert_eq!(restored["usable_area"], "0,24,320,216");
    assert_eq!(restored["layer_mapped"], "1");
    assert_eq!(restored["layer_configured"], "1");
    assert_eq!(restored["stale_rejected"], "0");
    assert_eq!(restored["duplicates_ignored"], "0");
    assert_eq!(restored["rejected_commits"], "0");
    let restored_layers = parse_layer_layout(&restored).unwrap();
    assert_eq!(restored_layers.len(), 1);
    assert_eq!(restored_layers[0].key(), panel_key);
    assert_eq!(
        restored_layers[0].acked_serial,
        pre_kill_layers[0].acked_serial
    );
    assert!(restored_layers[0].mapped && restored_layers[0].configured);
    panel.assert_alive("idle recovery");
    term.assert_alive("idle recovery");
    assert_eq!(panel.pid, panel_pid);
    assert_eq!(term.pid, foot_pid);
    assert_panel_log_clean(&panel);
    let idle_detect_us: u64 = restored["last_detect_us"].parse().unwrap_or(0);
    let idle_recover_us: u64 = restored["last_recover_us"].parse().unwrap_or(0);
    sample_metrics(&sess, &mut fd_max, &mut rss_min, &mut rss_max);

    // Post-recovery input reaches the focused terminal over the same
    // connection; the panel stays rendered above it.
    type_keys_line(&sess, &[KEY_E, KEY_F]);
    wait_proof_lines(&term.proof, &["ef"], STEP_BOUND);
    let after_type = wait_quiet(&sess, "post-recovery typed input quiet");
    assert_eq!(after_type["keyboard_focus"], foot_key);
    assert_eq!(after_type["usable_area"], "0,24,320,216");
    let after_type_pixels = sess.read_output().expect("post-type output").1;
    assert_ne!(fnv1a64(&after_type_pixels), pre_kill_hash);
    assert_eq!(
        &after_type_pixels[..(320 * 24 * 4)],
        &pre_kill_pixels[..(320 * 24 * 4)],
        "panel theme band must stay byte-identical after terminal input"
    );
    panel.assert_alive("post-recovery terminal input");
    term.assert_alive("post-recovery terminal input");

    // Panel is still interactive and renders after recovery: pointer over the
    // real panel routes to the layer surface, none-interactivity keeps
    // keyboard focus on the terminal, a synthetic click does not break it.
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    let pointer_panel = sess.wait_status(
        |s| s.get("pointer_focus").is_some_and(|f| f == &panel_key),
        T,
        "pointer focus on real panel layer",
    );
    assert_eq!(pointer_panel["keyboard_focus"], foot_key);
    ctl_ok(&sess, "synthetic-pointer-button 272 pressed");
    ctl_ok(&sess, "synthetic-pointer-button 272 released");
    let after_click = wait_quiet(&sess, "panel click quiet");
    assert_eq!(after_click["keyboard_focus"], foot_key);
    assert_eq!(after_click["wm_focus"], foot_key);
    assert_eq!(after_click["usable_area"], "0,24,320,216");
    panel.assert_alive("panel click after recovery");
    assert_panel_log_clean(&panel);
    let after_click_pixels = sess.read_output().expect("panel click output").1;
    assert_eq!(
        &after_click_pixels[..(320 * 24 * 4)],
        &pre_kill_pixels[..(320 * 24 * 4)],
        "panel band must still render identically after click"
    );
    ctl_ok(&sess, "synthetic-pointer-move 160 120");
    let pointer_foot = sess.wait_status(
        |s| s.get("pointer_focus").is_some_and(|f| f == &foot_key),
        T,
        "pointer focus returns to tiled terminal",
    );
    assert_eq!(pointer_foot["keyboard_focus"], foot_key);

    // Active recovery: pause replacement after it writes the restored frame,
    // then SIGKILL the paused replacement.
    let pre_active = wait_quiet(&sess, "pre active recovery quiet");
    let pre_active_worker: u32 = pre_active["worker_pid"].parse().expect("worker pid");
    let pre_active_epoch: u64 = pre_active["epoch"].parse().expect("epoch");
    let (_, pre_active_pixels) = sess.read_output().expect("pre-active output");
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
                && s.get("accepted_connections") == Some(&"2".to_string())
                && s.get("active_connection_ids") == Some(&connections)
        },
        STEP_BOUND,
        "paused replacement with panel and terminal",
    );
    let paused_worker: u32 = paused["worker_pid"].parse().expect("paused worker pid");
    assert_ne!(paused_worker, pre_active_worker);
    let (phdr, ppixels) = sess.wait_output_raw(
        paused_epoch,
        &pre_active_pixels,
        STEP_BOUND,
        "paused replacement restored panel + terminal",
    );
    assert_eq!(phdr.epoch, paused_epoch);
    assert_eq!(phdr.pid, paused_worker);
    assert_eq!(ppixels, pre_active_pixels);
    panel.assert_alive("active restore_pause");
    term.assert_alive("active restore_pause");

    sess.kill_worker(Signal::KILL);
    let final_epoch = paused_epoch + 1;
    let recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= final_epoch)
                && s.get("accepted_connections") == Some(&"2".to_string())
                && s.get("active_connection_ids") == Some(&connections)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        STEP_BOUND,
        "active recovery complete",
    );
    let worker2: u32 = recovered["worker_pid"].parse().expect("worker2 pid");
    assert_ne!(worker2, paused_worker);
    let (fhdr, fpixels) = sess.wait_output_raw(
        final_epoch,
        &pre_active_pixels,
        STEP_BOUND,
        "final restored panel + terminal pixels",
    );
    assert_eq!(fhdr.epoch, final_epoch);
    assert_eq!(fhdr.pid, worker2);
    assert_eq!(fpixels, pre_active_pixels);
    assert_eq!(fnv1a64(&fpixels), pre_active_hash);
    assert_eq!(recovered["accepted_connections"], "2");
    assert_eq!(recovered["active_connections"], "2");
    assert_eq!(recovered["active_connection_ids"], connections);
    assert_eq!(recovered["keyboard_focus"], foot_key);
    assert_eq!(recovered["usable_area"], "0,24,320,216");
    assert_eq!(recovered["stale_rejected"], "0");
    assert_eq!(recovered["duplicates_ignored"], "0");
    assert_eq!(recovered["rejected_commits"], "0");
    assert_eq!(recovered["last_worker_error"], "-");
    let final_layers = parse_layer_layout(&recovered).unwrap();
    assert_eq!(final_layers.len(), 1);
    assert_eq!(final_layers[0].key(), panel_key);
    assert!(final_layers[0].mapped && final_layers[0].configured);
    panel.assert_alive("active recovery");
    term.assert_alive("active recovery");
    assert_eq!(panel.pid, panel_pid);
    assert_eq!(term.pid, foot_pid);
    assert_panel_log_clean(&panel);
    let active_detect_us: u64 = recovered["last_detect_us"].parse().unwrap_or(0);
    let active_recover_us: u64 = recovered["last_recover_us"].parse().unwrap_or(0);
    sample_metrics(&sess, &mut fd_max, &mut rss_min, &mut rss_max);

    type_keys_line(&sess, &[KEY_G, KEY_H]);
    wait_proof_lines(&term.proof, &["ef", "gh"], STEP_BOUND);
    let after_active = wait_quiet(&sess, "post active recovery input quiet");
    assert_eq!(after_active["keyboard_focus"], foot_key);
    let after_active_pixels = sess.read_output().expect("post-active output").1;
    assert_eq!(
        &after_active_pixels[..(320 * 24 * 4)],
        &pre_active_pixels[..(320 * 24 * 4)],
        "panel band must remain byte-identical after active recovery"
    );

    let journal = ctl_ok(&sess, "journal");
    assert!(journal.contains("worker_failed"));
    assert!(journal.contains("restoration_completed"));
    assert!(
        fd_max <= fd_baseline + 16,
        "authority FD growth exceeded bound: baseline={fd_baseline} max={fd_max}"
    );
    assert!(
        rss_max.saturating_sub(rss_baseline) <= 32 * 1024,
        "authority RSS growth exceeded bound: baseline={rss_baseline} max={rss_max} KiB"
    );
    assert!(
        started.elapsed() < Duration::from_secs(90),
        "layer court exceeded bounded duration: {:?}",
        started.elapsed()
    );

    let summary = format!(
        "test=real_panel_terminal_theme_recovery_and_panel_liveness\n\
         result=PASS\n\
         panel=waybar\n\
         panel_version={waybar_version}\n\
         terminal=foot\n\
         foot_version={foot_version}\n\
         theme={THEME_PATH}\n\
         theme_background=#{bg}\n\
         theme_foreground=#{fg}\n\
         theme_accent=#{accent}\n\
         panel_pid={panel_pid}\n\
         foot_pid={foot_pid}\n\
         panel_key={panel_key}\n\
         foot_key={foot_key}\n\
         panel_geometry=0,0,320,24\n\
         panel_exclusive_zone=24\n\
         panel_namespace_len={namespace_len}\n\
         usable_area=0,24,320,216\n\
         theme_background_status={theme_bg_status}\n\
         theme_source={theme_source}\n\
         panel_bg_region_exact=true\n\
         panel_accent_region_exact=true\n\
         panel_fg_region_exact=true\n\
         workspace_switch_zone_kept=true\n\
         root_background_theme_exact=true\n\
         accepted_connections=2\n\
         connection_ids={connections}\n\
         pre_kill_hash={pre_kill_hash:#018x}\n\
         restored_idle_equal=true\n\
         pre_active_hash={pre_active_hash:#018x}\n\
         restored_active_equal=true\n\
         panel_band_identical_after_typing=true\n\
         panel_pointer_focus={panel_key}\n\
         post_recovery_proof={proof:?}\n\
         epoch_initial={pre_kill_epoch}\n\
         epoch_idle_recovered={epoch1}\n\
         epoch_paused={paused_epoch}\n\
         epoch_active_recovered={final_epoch}\n\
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
        bg = theme.bg_hex,
        fg = theme.fg_hex,
        accent = theme.accent_hex,
        namespace_len = PANEL_NAMESPACE_LEN,
        theme_bg_status = recovered["theme_background"],
        theme_source = recovered["theme_source"],
        proof = term.proof_lines()
    );
    write_artifact("panel-terminal-recovery", &summary);

    // Clean teardown: panel, terminal (and its shell), authority and worker.
    let foot_children = proc_children(term.pid);
    let panel_children = proc_children(panel.pid);
    let last_worker: u32 = recovered["worker_pid"].parse().unwrap_or(0);
    term.terminate();
    panel.terminate();
    wait_proc_gone(term.pid, STEP_BOUND).expect("foot reaped");
    wait_proc_gone(panel.pid, STEP_BOUND).expect("waybar reaped");
    for pid in foot_children.into_iter().chain(panel_children) {
        wait_proc_gone(pid, STEP_BOUND).expect("app child reaped");
    }
    sess.quit();
    wait_proc_gone(sess.pid, STEP_BOUND).expect("authority reaped");
    wait_proc_gone(last_worker, STEP_BOUND).expect("worker reaped");
}

#[derive(Clone, Copy)]
struct OracleState<'a> {
    theme: &'a ThemeExpect,
    panel_frame: &'a [u8],
    ws: usize,
    top_early_color: [u8; 4],
    exclusive: Option<[u8; 4]>,
    on_demand: Option<[u8; 4]>,
}

fn build_oracle(state: &OracleState<'_>) -> Vec<u8> {
    let mut out = vec![0u8; (OUTPUT_WIDTH * OUTPUT_HEIGHT * 4) as usize];
    fill_rect(&mut out, 0, 0, OUTPUT_WIDTH, OUTPUT_HEIGHT, state.theme.bg);
    // Background layer inserted after the real panel, but drawn below regular.
    fill_rect(&mut out, 0, 0, 320, 240, BG_LAYER_COL);
    // Bottom layer: late inserted first, early inserted second (opposite of
    // ascending surface key) so early is above late within the layer.
    fill_rect(&mut out, 0, 0, 120, 100, BOTTOM_LATE_COL);
    fill_rect(&mut out, 0, 0, 120, 100, BOTTOM_EARLY_COL);
    if state.ws == 1 {
        fill_rect(&mut out, 0, 24, 320, 216, WIN_COL);
    }
    // Real top panel inserted into the top layer before deterministic top
    // clients; use the independently captured panel pixels.
    blit_band(&mut out, 0, state.panel_frame, 0, 24);
    fill_rect(&mut out, 140, 4, 100, 40, TOP_LATE_COL);
    fill_rect(&mut out, 140, 4, 100, 40, state.top_early_color);
    fill_rect(&mut out, 250, 0, 40, 40, OVERLAY_COL);
    if let Some(color) = state.exclusive {
        fill_rect(&mut out, 10, 30, 60, 40, color);
    }
    if let Some(color) = state.on_demand {
        fill_rect(&mut out, 50, 90, 60, 30, color);
    }
    out
}

fn wait_oracle(sess: &SessionProc, state: &OracleState<'_>, what: &str) -> Vec<u8> {
    let expected = build_oracle(state);
    wait_stable_output(sess, 1, T, |p| p == expected.as_slice(), what)
}

fn layer_key_where<F: FnMut(&common::LayerLayoutEntry) -> bool>(
    sess: &SessionProc,
    mut pred: F,
) -> String {
    let status = sess.status();
    parse_layer_layout(&status)
        .expect("parse layer_layout")
        .into_iter()
        .find(|entry| pred(entry))
        .map(|entry| entry.key())
        .expect("matching layer entry")
}

#[ignore = "run via ./lab/run layer-court (requires waybar in the pinned lab image)"]
#[test]
fn real_panel_stacking_oracle_workspaces_and_input_routing() {
    let started = Instant::now();
    let waybar_version = waybar_version_string();
    let theme_path = Path::new(THEME_PATH);
    assert!(
        theme_path.exists(),
        "pinned theme file missing: {THEME_PATH}"
    );
    let theme = load_theme(theme_path);

    let mut sess = SessionProc::launch_wm_with_theme(theme_path);
    sess.wait_epoch_running(1, T);

    let mut panel = spawn_panel(&sess, theme_path, &theme);
    let (panel_status, panel_entry, panel_frame) =
        wait_panel_pixels(&sess, &theme, "real panel theme pixels");
    let panel_key = panel_entry.key();
    assert_eq!(
        panel_key,
        panel_entry_key(&parse_layer_layout(&panel_status).unwrap())
    );
    assert_panel_log_clean(&panel);
    panel.assert_alive("panel initial map");

    // Deferred surfaces: early connections have lower SurfaceKeys but are
    // inserted into the layer after the late ones (authority insertion order).
    let mut bottom_early =
        LayerFixtureClient::connect_deferred(&sess.socket_path, false).expect("bottom early");
    let mut bottom_late =
        LayerFixtureClient::connect_deferred(&sess.socket_path, false).expect("bottom late");
    let mut top_early =
        LayerFixtureClient::connect_deferred(&sess.socket_path, false).expect("top early");
    let mut top_late =
        LayerFixtureClient::connect_deferred(&sess.socket_path, false).expect("top late");

    let mut background = LayerFixtureClient::connect(
        &sess.socket_path,
        FixtureLayer::Background,
        "pikes-test",
        false,
    )
    .expect("background client");
    handshake_map(
        &mut background,
        ANCHOR_TOP_SIDES,
        0,
        240,
        (0, 0, 0, 0),
        0,
        0,
        BG_LAYER_COL,
        320,
        240,
    );

    bottom_late.get_layer(FixtureLayer::Bottom, "bottom-late");
    handshake_map(
        &mut bottom_late,
        ANCHOR_TOP_LEFT,
        120,
        100,
        (0, 0, 0, 0),
        0,
        0,
        BOTTOM_LATE_COL,
        120,
        100,
    );
    let (_, late_layout) = wait_layer_layout(
        &sess,
        |l| l.iter().filter(|e| e.layer == 1 && e.mapped).count() == 1,
        "bottom late mapped first",
    );
    let bottom_late_key = late_layout
        .iter()
        .find(|e| e.layer == 1)
        .expect("bottom late entry")
        .key();
    bottom_early.get_layer(FixtureLayer::Bottom, "bottom-early");
    handshake_map(
        &mut bottom_early,
        ANCHOR_TOP_LEFT,
        120,
        100,
        (0, 0, 0, 0),
        0,
        0,
        BOTTOM_EARLY_COL,
        120,
        100,
    );
    let (_, bottom_layout) = wait_layer_layout(
        &sess,
        |l| l.iter().filter(|e| e.layer == 1 && e.mapped).count() == 2,
        "both bottom surfaces mapped",
    );
    let bottom_entries: Vec<_> = bottom_layout.iter().filter(|e| e.layer == 1).collect();
    assert_eq!(bottom_entries.len(), 2);
    assert_eq!(bottom_entries[0].key(), bottom_late_key);
    assert!(bottom_entries[0].order < bottom_entries[1].order);

    let mut regular = WmFixtureClient::connect(&sess.socket_path, true).expect("regular window");
    regular
        .commit_solid(WIN_COL, 320, 240, T)
        .expect("regular window solid");
    let (reg_status, reg_layout) = wait_wm_layout(
        &sess,
        |l| {
            l.len() == 1
                && l[0].visible
                && l[0].x == 0
                && l[0].y == 24
                && l[0].tile_w == 320
                && l[0].tile_h == 216
                && l[0].configured_w == 320
                && l[0].configured_h == 216
                && l[0].focused
        },
        "regular window tiled below panel",
    );
    let win_key = reg_layout[0].key();
    assert_eq!(reg_status["keyboard_focus"], win_key);
    assert_eq!(reg_status["usable_area"], "0,24,320,216");

    top_late.get_layer(FixtureLayer::Top, "top-late");
    handshake_map(
        &mut top_late,
        ANCHOR_TOP_LEFT,
        100,
        40,
        (4, 0, 0, 140),
        0,
        0,
        TOP_LATE_COL,
        100,
        40,
    );
    top_early.get_layer(FixtureLayer::Top, "top-early");
    handshake_map(
        &mut top_early,
        ANCHOR_TOP_LEFT,
        100,
        40,
        (4, 0, 0, 140),
        0,
        0,
        TOP_EARLY_COL,
        100,
        40,
    );
    let mut overlay = LayerFixtureClient::connect(
        &sess.socket_path,
        FixtureLayer::Overlay,
        "pikes-test",
        false,
    )
    .expect("overlay client");
    handshake_map(
        &mut overlay,
        ANCHOR_TOP_LEFT,
        40,
        40,
        (0, 0, 0, 250),
        0,
        0,
        OVERLAY_COL,
        40,
        40,
    );
    let (_, stack_layout) = wait_layer_layout(
        &sess,
        |l| {
            l.iter().filter(|e| e.layer == 0 && e.mapped).count() == 1
                && l.iter().filter(|e| e.layer == 1 && e.mapped).count() == 2
                && l.iter().filter(|e| e.layer == 2 && e.mapped).count() == 3
                && l.iter().filter(|e| e.layer == 3 && e.mapped).count() == 1
        },
        "all deterministic layers mapped around real panel",
    );
    let top_entries: Vec<_> = stack_layout
        .iter()
        .filter(|e| e.layer == 2 && e.namespace_len != PANEL_NAMESPACE_LEN)
        .collect();
    assert_eq!(top_entries.len(), 2);
    assert!(top_entries[0].order < top_entries[1].order);
    assert!(
        panel_entry.order < top_entries[0].order,
        "real panel must be inserted before deterministic top clients"
    );

    let oracle = OracleState {
        theme: &theme,
        panel_frame: &panel_frame,
        ws: 1,
        top_early_color: TOP_EARLY_COL,
        exclusive: None,
        on_demand: None,
    };
    let full = wait_oracle(
        &sess,
        &oracle,
        "full panel + regular + layer stacking oracle",
    );
    assert_eq!(pixel(&full, 150, 10), TOP_EARLY_COL);
    assert_eq!(pixel(&full, 150, 35), TOP_EARLY_COL);
    assert_eq!(pixel(&full, 270, 10), OVERLAY_COL);
    assert_eq!(pixel(&full, 270, 30), OVERLAY_COL);
    assert_eq!(pixel(&full, 100, 120), WIN_COL);

    // Workspace 2 hides regular windows; background/bottom/panel/top/overlay
    // layers persist, and within-layer opposite-id order is visible on bottom.
    shortcut(&sess, MOD_ALT, KEY_2);
    let (ws2_status, _) = wait_wm_layout(
        &sess,
        |l| l.len() == 1 && !l[0].visible,
        "workspace 2 hides regular window",
    );
    assert_eq!(ws2_status["workspace"], "2");
    assert_eq!(ws2_status["usable_area"], "0,24,320,216");
    assert_eq!(ws2_status["layer_mapped"], "7");
    let ws2_oracle = OracleState { ws: 2, ..oracle };
    let ws2_pixels = wait_oracle(&sess, &ws2_oracle, "workspace 2 layer stacking oracle");
    assert_eq!(pixel(&ws2_pixels, 50, 60), BOTTOM_EARLY_COL);
    assert_eq!(pixel(&ws2_pixels, 200, 120), BG_LAYER_COL);
    assert_eq!(pixel(&ws2_pixels, 150, 10), TOP_EARLY_COL);
    assert_eq!(pixel(&ws2_pixels, 270, 10), OVERLAY_COL);
    assert!(region_all(&ws2_pixels, 100, 130, 0, 24, theme.bg));
    assert!(count_color(&ws2_pixels, 0, 80, 0, 24, theme.accent) >= 200);

    shortcut(&sess, MOD_ALT, KEY_1);
    wait_wm_layout(
        &sess,
        |l| l.len() == 1 && l[0].visible && l[0].y == 24 && l[0].tile_h == 216 && l[0].focused,
        "workspace 1 regular window restored",
    );
    wait_oracle(&sess, &oracle, "workspace 1 oracle restored");

    // Content-only update of top-early: damage recomposition stays exact.
    top_early
        .commit_solid(TOP_EARLY_COL2, 100, 40, T)
        .expect("top early damage update");
    let updated_oracle = OracleState {
        top_early_color: TOP_EARLY_COL2,
        ..oracle
    };
    let updated = wait_oracle(&sess, &updated_oracle, "top early damage oracle");
    assert_eq!(pixel(&updated, 150, 10), TOP_EARLY_COL2);
    let quiet = wait_quiet(&sess, "after damage update quiet");
    assert!(
        quiet["worker_damage_recomposes"].parse::<u64>().unwrap() >= 1,
        "content-only layer update must use damage recomposition"
    );

    // Pointer over the real panel routes to the panel layer; none-interactivity
    // keeps keyboard focus on the regular window.
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    let panel_pointer = sess.wait_status(
        |s| s.get("pointer_focus").is_some_and(|f| f == &panel_key),
        T,
        "pointer focus on real panel",
    );
    assert_eq!(panel_pointer["keyboard_focus"], win_key);
    ctl_ok(&sess, "synthetic-pointer-button 272 pressed");
    ctl_ok(&sess, "synthetic-pointer-button 272 released");
    let after_panel_click = wait_quiet(&sess, "panel click quiet");
    assert_eq!(after_panel_click["keyboard_focus"], win_key);
    assert_eq!(after_panel_click["wm_focus"], win_key);
    panel.assert_alive("panel pointer click");
    assert_panel_log_clean(&panel);
    wait_oracle(&sess, &updated_oracle, "panel click leaves scene untouched");

    // Exclusive top layer takes keyboard focus, receives keys/modifiers, and
    // WM shortcuts are not consumed while the layer owns the keyboard.
    let mut exclusive =
        LayerFixtureClient::connect(&sess.socket_path, FixtureLayer::Top, "pikes-test", true)
            .expect("exclusive layer");
    exclusive
        .wait_seat_capabilities(T)
        .expect("exclusive seat caps");
    handshake_map(
        &mut exclusive,
        ANCHOR_TOP_LEFT,
        60,
        40,
        (30, 0, 0, 10),
        0,
        1,
        EXCL_COL,
        60,
        40,
    );
    let exclusive_key = layer_key_where(&sess, |e| e.keyboard == 1 && e.mapped);
    let excl_status = sess.wait_status(
        |s| s.get("keyboard_focus").is_some_and(|f| f == &exclusive_key),
        T,
        "exclusive layer keyboard focus",
    );
    assert_eq!(excl_status["wm_focus"], win_key);
    exclusive
        .wait_keyboard_enter_count(1, T)
        .expect("exclusive keyboard enter");
    let window_enters_before = regular.keyboard_enters().len();
    let window_keys_before = regular.key_count();
    synth_key(&sess, KEY_B);
    exclusive
        .wait_key_count(2, T)
        .expect("exclusive receives key");
    assert_eq!(regular.key_count(), window_keys_before);
    synth_modifiers(&sess, MOD_ALT);
    exclusive
        .pump(Duration::from_millis(20))
        .expect("pump exclusive");
    assert!(
        exclusive
            .modifier_events()
            .iter()
            .any(|m| m.depressed == MOD_ALT),
        "exclusive layer must receive modifier state"
    );
    let shortcut_press = ctl_ok(&sess, &format!("synthetic-key {KEY_H} pressed"));
    let _ = ctl_ok(&sess, &format!("synthetic-key {KEY_H} released"));
    assert!(
        shortcut_press.contains("applied"),
        "exclusive layer key must not be consumed as WM shortcut: {shortcut_press}"
    );
    synth_modifiers(&sess, 0);
    let excl_oracle = OracleState {
        exclusive: Some(EXCL_COL),
        ..updated_oracle
    };
    let excl_pixels = wait_oracle(&sess, &excl_oracle, "exclusive layer stacking oracle");
    assert_eq!(pixel(&excl_pixels, 20, 40), EXCL_COL);
    assert_eq!(pixel(&excl_pixels, 20, 20), theme.accent);

    exclusive.unmap().expect("unmap exclusive layer");
    let restored = sess.wait_status(
        |s| {
            s.get("keyboard_focus").is_some_and(|f| f == &win_key)
                && s.get("wm_focus").is_some_and(|f| f == &win_key)
        },
        T,
        "focus restored to regular window after exclusive unmap",
    );
    assert_eq!(restored["keyboard_focus"], win_key);
    regular
        .wait_keyboard_enter_count(window_enters_before + 1, T)
        .expect("regular window enter after exclusive removed");
    synth_key(&sess, KEY_A);
    regular
        .wait_key_count(window_keys_before + 2, T)
        .expect("regular key after focus restore");
    wait_oracle(&sess, &updated_oracle, "exclusive unmap oracle");

    // On-demand top layer: no keyboard focus initially, pointer over it routes
    // to it, click takes focus, key reaches it, clicking the window restores.
    let mut on_demand =
        LayerFixtureClient::connect(&sess.socket_path, FixtureLayer::Top, "pikes-test", true)
            .expect("on-demand layer");
    on_demand
        .wait_seat_capabilities(T)
        .expect("on-demand seat caps");
    handshake_map(
        &mut on_demand,
        ANCHOR_TOP_LEFT,
        60,
        30,
        (90, 0, 0, 50),
        0,
        2,
        OD_COL,
        60,
        30,
    );
    let on_demand_key = layer_key_where(&sess, |e| e.keyboard == 2 && e.mapped);
    wait_quiet(&sess, "on-demand mapped quiet");
    assert_eq!(sess.status()["keyboard_focus"], win_key);
    let od_oracle = OracleState {
        on_demand: Some(OD_COL),
        ..updated_oracle
    };
    wait_oracle(&sess, &od_oracle, "on-demand layer stacking oracle");
    ctl_ok(&sess, "synthetic-pointer-move 60 100");
    wait_quiet(&sess, "pointer over on-demand");
    assert_eq!(sess.status()["pointer_focus"], on_demand_key);
    assert_eq!(sess.status()["keyboard_focus"], win_key);
    ctl_ok(&sess, "synthetic-pointer-button 272 pressed");
    ctl_ok(&sess, "synthetic-pointer-button 272 released");
    let od_focused = sess.wait_status(
        |s| s.get("keyboard_focus").is_some_and(|f| f == &on_demand_key),
        T,
        "on-demand click focus",
    );
    assert_eq!(od_focused["wm_focus"], win_key);
    on_demand
        .wait_keyboard_enter_count(1, T)
        .expect("on-demand keyboard enter");
    let window_keys_od = regular.key_count();
    synth_key(&sess, KEY_B);
    on_demand
        .wait_key_count(2, T)
        .expect("on-demand receives key");
    assert_eq!(regular.key_count(), window_keys_od);

    ctl_ok(&sess, "synthetic-pointer-move 200 150");
    let win_pointer = sess.wait_status(
        |s| s.get("pointer_focus").is_some_and(|f| f == &win_key),
        T,
        "pointer focus to regular window",
    );
    assert_eq!(win_pointer["pointer_focus"], win_key);
    // Stock follow_mouse hover must not steal focus from an active on-demand
    // layer; the click below is what restores regular window focus.
    assert_eq!(
        win_pointer["keyboard_focus"], on_demand_key,
        "hover stole keyboard focus from on-demand layer"
    );
    assert_eq!(win_pointer["wm_focus"], win_key);
    ctl_ok(&sess, "synthetic-pointer-button 272 pressed");
    ctl_ok(&sess, "synthetic-pointer-button 272 released");
    let win_focused = sess.wait_status(
        |s| s.get("keyboard_focus").is_some_and(|f| f == &win_key),
        T,
        "window click restores focus from on-demand",
    );
    assert_eq!(win_focused["keyboard_focus"], win_key);
    regular
        .wait_keyboard_enter_count(window_enters_before + 2, T)
        .expect("regular enter after on-demand click");
    synth_key(&sess, KEY_A);
    regular
        .wait_key_count(window_keys_od + 2, T)
        .expect("regular key after on-demand restore");

    on_demand.unmap().expect("unmap on-demand layer");
    wait_oracle(&sess, &updated_oracle, "on-demand unmap oracle");
    panel.assert_alive("after input routing");
    assert_panel_log_clean(&panel);
    assert!(
        started.elapsed() < Duration::from_secs(90),
        "layer stacking court exceeded bounded duration: {:?}",
        started.elapsed()
    );

    let summary = format!(
        "test=real_panel_stacking_oracle_workspaces_and_input_routing\n\
         result=PASS\n\
         panel=waybar\n\
         panel_version={waybar_version}\n\
         theme={THEME_PATH}\n\
         theme_background=#{bg}\n\
         theme_foreground=#{fg}\n\
         theme_accent=#{accent}\n\
         panel_key={panel_key}\n\
         win_key={win_key}\n\
         layer_order=background<bottom<regular<top(panel,tops)<overlay\n\
         bottom_opposite_id_order=early_above_late\n\
         top_opposite_id_order=early_above_late_above_panel\n\
         panel_theme_band_exact=true\n\
         full_scalar_oracle=true\n\
         damage_recompose={}\n\
         workspace_switch_layers_persist=true\n\
         pointer_panel={}\n\
         pointer_window={}\n\
         exclusive_keyboard_focus={}\n\
         exclusive_shortcut_not_consumed=true\n\
         exclusive_focus_restored=true\n\
         on_demand_click_focus={}\n\
         window_click_focus_restored={}\n\
         accepted_connections={}\n\
         elapsed_ms={}\n",
        quiet["worker_damage_recomposes"],
        panel_key,
        win_key,
        exclusive_key,
        on_demand_key,
        win_key,
        sess.status()["accepted_connections"],
        started.elapsed().as_millis(),
        waybar_version = waybar_version,
        bg = theme.bg_hex,
        fg = theme.fg_hex,
        accent = theme.accent_hex
    );
    write_artifact("panel-stacking-input", &summary);

    let panel_children = proc_children(panel.pid);
    panel.terminate();
    wait_proc_gone(panel.pid, STEP_BOUND).expect("waybar reaped");
    for pid in panel_children {
        wait_proc_gone(pid, STEP_BOUND).expect("waybar child reaped");
    }
    drop((
        background,
        bottom_late,
        bottom_early,
        top_late,
        top_early,
        overlay,
        exclusive,
        on_demand,
        regular,
    ));
    sess.quit();
    wait_proc_gone(sess.pid, STEP_BOUND).expect("authority reaped");
}
