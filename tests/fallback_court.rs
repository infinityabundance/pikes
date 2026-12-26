#![cfg(feature = "accelerated-gl")]
//! Feature-gated accelerated-to-software presenter fallback court.
//!
//! Real unmodified applications (`foot` terminal and `waybar` panel) run under
//! the non-default `accelerated-gl` software-GL/llvmpipe presenter, then the
//! accelerated worker fails (startup/readiness, repeated runtime failures
//! during idle/active/recovery, locked, lock engagement). The persistent
//! authority must fall back once, boundedly, to the software worker without
//! disconnecting clients or changing accepted connection identities, restoring
//! the exact scene (or fail-closed lock scene), preserving WM/layer/theme
//! state, rejecting stale completions and keeping writes/panel/theme/lock
//! input behavior intact.
//!
//! Scope/non-claims: this is Mesa llvmpipe on surfaceless EGL inside the
//! bounded lab, **not hardware acceleration**, no DRM/KMS scanout, no physical
//! input/seat and no production login/lock authentication. Tests are `#[ignore]`
//! because they execute the real applications; run via
//! `./lab/run fallback-court`.

mod common;

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use common::{
    expected_empty_output, expected_solid_scene, parse_layer_layout, parse_usable_area,
    parse_wm_layout, wait_until, FixtureClient, LockFixtureClient, SessionProc, SolidLayer,
};
use pikes::core::theme::{parse_omarchy_colors, rgb_to_xrgb_bytes, xrgb_bytes_to_hex};
use pikes::core::{OUTPUT_HEIGHT, OUTPUT_WIDTH};
use pikes::output::{read_frame, OutputHeader};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(20);
const STEP_BOUND: Duration = Duration::from_secs(20);
const THEME_PATH: &str = "/usr/share/omarchy/themes/tokyo-night/colors.toml";

const KEY_E: u32 = 18;
const KEY_RETURN: u32 = 28;
const KEY_A: u32 = 30;
const KEY_D: u32 = 32;
const KEY_C: u32 = 46;
const KEY_B: u32 = 48;
const KEY_X: u32 = 45;
const KEY_Z: u32 = 44;

const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];
const SECURE_BLANK: [u8; 4] = [0x00, 0x00, 0x00, 0xFF];
const PANEL_HEIGHT: u32 = 24;
const PANEL_ZONE: i32 = 24;
const PANEL_NAMESPACE_LEN: usize = 6; // "waybar"
const ANCHOR_TOP_SIDES: u32 = 1 | 4 | 8;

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

fn non_background_count(pixels: &[u8], background: &[u8]) -> usize {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(background.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a != b)
        .count()
}

fn full_scene(color: [u8; 4]) -> Vec<u8> {
    expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color,
    }])
}

fn sh_quote(path: &Path) -> String {
    let s = path.to_string_lossy();
    format!("'{}'", s.replace('\'', "'\\''"))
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

fn ctl_ok(sess: &SessionProc, command: &str) -> String {
    let response = sess.ctl(command);
    assert!(
        response.starts_with("ok"),
        "ctl {command:?} failed: {response}"
    );
    response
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

fn type_line(sess: &SessionProc, keys: &[u32]) {
    for key in keys {
        synth_key(sess, *key);
    }
    synth_key(sess, KEY_RETURN);
}

fn release_marker(marker: &Path) {
    let mut release = marker.as_os_str().to_os_string();
    release.push(".release");
    fs::write(PathBuf::from(release), b"go\n").expect("write fault release");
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

fn wait_stable_output<F: FnMut(&OutputHeader, &[u8]) -> bool>(
    sess: &SessionProc,
    min_epoch: u64,
    timeout: Duration,
    mut accept: F,
    what: &str,
) -> (OutputHeader, Vec<u8>) {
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
                if hdr.epoch >= min_epoch && hdr.seq > 0 && accept(&hdr, &pixels) {
                    if last.as_ref() == Some(&pixels) {
                        return (hdr, pixels);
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

fn write_artifact(name: &str, summary: &str) {
    for line in summary.lines() {
        println!("fallback-court: {line}");
    }
    if let Some(dir) = std::env::var_os("PIKES_ARTIFACT_DIR") {
        let dir = PathBuf::from(dir);
        fs::create_dir_all(&dir).expect("create artifact dir");
        let path = dir.join(format!("fallback-court-{name}.txt"));
        fs::write(&path, summary).expect("write fallback court artifact");
        println!("fallback-court artifact: {}", path.display());
    }
}

// ---------------------------------------------------------------------------
// Real `foot` terminal process fixture (unmodified)
// ---------------------------------------------------------------------------

struct FootProc {
    child: Child,
    pid: u32,
    proof: PathBuf,
    log_path: PathBuf,
    reaped: bool,
}

impl FootProc {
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

impl Drop for FootProc {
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

fn assert_foot_log_clean(term: &FootProc) {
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

fn spawn_foot(sess: &SessionProc, name: &str) -> FootProc {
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
    drop(out_path);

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
    FootProc {
        child,
        pid,
        proof,
        log_path,
        reaped: false,
    }
}

fn wait_foot_ready(sess: &SessionProc, foot: &mut FootProc, what: &str) -> (OutputHeader, Vec<u8>) {
    let background = expected_empty_output();
    let status = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("accepted_connections").is_some_and(|v| v == "1")
                && s.get("active_connections").is_some_and(|v| v == "1")
                && s.get("keyboard_focus").is_some_and(|v| v != "-")
                && s.get("snapshots")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= 1)
                && s.get("commits")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= 1)
        },
        T,
        what,
    );
    assert_ne!(status["active_connection_ids"], "");
    let (hdr, pixels) = wait_stable_output(
        sess,
        1,
        T,
        |hdr, p| {
            hdr.seq > 0 && p != background.as_slice() && non_background_count(p, &background) > 100
        },
        what,
    );
    foot.assert_alive(what);
    assert_foot_log_clean(foot);
    (hdr, pixels)
}

// ---------------------------------------------------------------------------
// Real `waybar` panel fixture (unmodified, pinned Omarchy theme)
// ---------------------------------------------------------------------------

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
        let _ = self.child.wait().expect("reap panel process");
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

fn assert_panel_pixels(pixels: &[u8], theme: &ThemeExpect) {
    assert!(
        region_all(pixels, 100, 220, 0, 24, theme.bg),
        "panel background region mismatch"
    );
    assert!(
        count_color(pixels, 0, 80, 0, 24, theme.accent) >= 200,
        "panel accent region mismatch"
    );
    assert!(
        count_color(pixels, 250, 320, 0, 24, theme.fg) >= 200,
        "panel foreground region mismatch"
    );
}

fn panel_regions_ok(pixels: &[u8], theme: &ThemeExpect) -> bool {
    region_all(pixels, 100, 220, 0, 24, theme.bg)
        && count_color(pixels, 0, 80, 0, 24, theme.accent) >= 200
        && count_color(pixels, 250, 320, 0, 24, theme.fg) >= 200
}

fn wait_panel_mapped_pixels(
    sess: &SessionProc,
    theme: &ThemeExpect,
    what: &str,
) -> (BTreeMap<String, String>, Vec<u8>) {
    let deadline = Instant::now() + T;
    let status = loop {
        let status = sess.status();
        let layout = parse_layer_layout(&status).expect("parse layer_layout");
        let entry_ok = layout.iter().any(|entry| {
            entry.layer == 2
                && entry.anchors == ANCHOR_TOP_SIDES
                && entry.req_w == 0
                && entry.req_h == PANEL_HEIGHT
                && entry.exclusive_zone == PANEL_ZONE
                && entry.keyboard == 0
                && entry.x == 0
                && entry.y == 0
                && entry.width == 320
                && entry.height == PANEL_HEIGHT
                && entry.mapped
                && entry.configured
                && entry.initial_configured
                && entry.acked_serial == Some(entry.serial)
                && entry.namespace_len == PANEL_NAMESPACE_LEN
        });
        if entry_ok
            && status.get("phase").is_some_and(|v| v == "running")
            && status.get("accepted_connections") == Some(&"1".to_string())
            && status.get("active_connections") == Some(&"1".to_string())
            && status.get("layer_count") == Some(&"1".to_string())
            && status.get("layer_mapped") == Some(&"1".to_string())
            && status.get("layer_configured") == Some(&"1".to_string())
            && status.get("theme_background") == Some(&theme.bg_hex)
            && status.get("theme_source") == Some(&"file".to_string())
            && parse_usable_area(&status).ok() == Some((0, 24, 320, 216))
        {
            break status;
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for real panel mapped: {what}; status={status:?}");
        }
        thread::sleep(Duration::from_millis(5));
    };
    let pixels = wait_stable_output(
        sess,
        1,
        T,
        |hdr, p| {
            hdr.seq > 0
                && panel_regions_ok(p, theme)
                && region_all(
                    p,
                    0,
                    OUTPUT_WIDTH as usize,
                    24,
                    OUTPUT_HEIGHT as usize,
                    theme.bg,
                )
        },
        what,
    )
    .1;
    (status, pixels)
}

fn wait_foot_tiled_pixels(
    sess: &SessionProc,
    foot: &mut FootProc,
    theme: &ThemeExpect,
    what: &str,
) -> (BTreeMap<String, String>, String, Vec<u8>) {
    let deadline = Instant::now() + T;
    let (status, layout) = loop {
        let status = sess.status();
        let layout = parse_wm_layout(&status).expect("parse wm_layout");
        if layout.len() == 1
            && layout[0].visible
            && layout[0].x == 0
            && layout[0].y == 24
            && layout[0].tile_w == 320
            && layout[0].tile_h == 216
            && layout[0].configured_active
            && layout[0].focused
            && status.get("accepted_connections") == Some(&"2".to_string())
            && status.get("active_connections") == Some(&"2".to_string())
            && parse_usable_area(&status).ok() == Some((0, 24, 320, 216))
        {
            break (status, layout[0].clone());
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for real terminal tile: {what}; status={status:?}");
        }
        thread::sleep(Duration::from_millis(5));
    };
    let pixels = wait_stable_output(
        sess,
        1,
        T,
        |hdr, p| {
            hdr.seq > 0
                && panel_regions_ok(p, theme)
                && count_color(p, 0, 320, 24, 240, theme.bg) < 40_000
        },
        what,
    )
    .1;
    foot.assert_alive(what);
    assert_foot_log_clean(foot);
    let foot_key = layout.key();
    (status, foot_key, pixels)
}

// ---------------------------------------------------------------------------
// Published-output monitor (lock fallback must never publish ordinary content)
// ---------------------------------------------------------------------------

#[derive(Default)]
struct MonitorState {
    samples: u64,
    invalid: u64,
    forbidden: Vec<String>,
}

struct OutputMonitor {
    stop: Arc<AtomicBool>,
    state: Arc<Mutex<MonitorState>>,
    handle: Option<thread::JoinHandle<()>>,
}

impl OutputMonitor {
    fn start(output_path: &Path, allowed: Vec<Vec<u8>>, legacy: Option<(Vec<u8>, u64)>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(MonitorState::default()));
        let stop_thread = stop.clone();
        let state_thread = state.clone();
        let path = output_path.to_path_buf();
        let handle = thread::spawn(move || {
            while !stop_thread.load(Ordering::Relaxed) {
                let frame = File::open(&path).ok().and_then(|file| {
                    read_frame(&file, (OUTPUT_WIDTH * OUTPUT_HEIGHT * 4) as usize)
                        .ok()
                        .flatten()
                });
                let mut st = state_thread.lock().unwrap_or_else(|e| e.into_inner());
                match frame {
                    Some((header, pixels)) => {
                        st.samples = st.samples.saturating_add(1);
                        let ok_allowed = allowed.iter().any(|a| a == &pixels);
                        let ok_legacy = legacy.as_ref().is_some_and(|(old, max_epoch)| {
                            old == &pixels && header.epoch <= *max_epoch
                        });
                        if !ok_allowed && !ok_legacy && st.forbidden.len() < 16 {
                            st.forbidden.push(format!(
                                "epoch={} seq={} pid={} hash={:016x}",
                                header.epoch,
                                header.seq,
                                header.pid,
                                fnv1a64(&pixels)
                            ));
                        }
                    }
                    None => st.invalid = st.invalid.saturating_add(1),
                }
                drop(st);
                thread::sleep(Duration::from_micros(500));
            }
        });
        Self {
            stop,
            state,
            handle: Some(handle),
        }
    }

    fn stop(mut self) -> (u64, u64, Vec<String>) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        (st.samples, st.invalid, st.forbidden.clone())
    }
}

fn assert_no_fallback_yet(status: &BTreeMap<String, String>) {
    assert_eq!(status["presenter_preferred"], "accelerated");
    assert_eq!(status["worker_presenter"], "accelerated");
    assert_eq!(status["presenter_transitions"], "0");
    assert_eq!(status["fallback_used"], "0");
    assert_eq!(status["fallback_reason"], "-");
    assert_eq!(status["fallback_epoch"], "0");
    assert_eq!(status["fallback_spawns"], "0");
    assert_eq!(status["fallback_threshold"], "3");
}

fn assert_fallback_status(
    status: &BTreeMap<String, String>,
    reason: &str,
    preferred_failures: u32,
    epoch: u64,
) {
    assert_eq!(status["presenter_preferred"], "accelerated");
    assert_eq!(status["worker_presenter"], "software");
    assert_eq!(status["presenter_transitions"], "1");
    assert_eq!(status["fallback_used"], "1");
    assert_eq!(status["fallback_reason"], reason);
    assert_eq!(status["fallback_epoch"], epoch.to_string());
    assert_eq!(
        status["presenter_failures"],
        preferred_failures.to_string(),
        "fallback status: {status:?}"
    );
    assert_eq!(status["test_presenter_fail"], "-");
    assert!(status["fallback_spawns"].parse::<u64>().unwrap() >= 1);
}

fn assert_connection_retained(status: &BTreeMap<String, String>, accepted: &str, ids: &str) {
    assert_eq!(status["accepted_connections"], accepted);
    assert_eq!(status["active_connections"], accepted);
    assert_eq!(status["active_connection_ids"], ids);
}

// ---------------------------------------------------------------------------
// Scenario 1: accelerated baseline, single-crash recovery stays accelerated
// and rejects a stale accelerated completion (no fallback).
// ---------------------------------------------------------------------------

#[ignore = "run via ./lab/run fallback-court (requires accelerated-gl, foot)"]
#[test]
fn fallback_court_baseline_and_single_kill_stay_accelerated() {
    let started = Instant::now();
    let foot_version = foot_version_string();
    let mut sess = SessionProc::launch_gl(2000, 3000, None);
    let initial = sess.wait_epoch_running(1, T);
    assert_no_fallback_yet(&initial);
    assert_eq!(initial["presenter_failures"], "0");

    let mut foot = spawn_foot(&sess, "term");
    let (ready_hdr, ready_pixels) = wait_foot_ready(&sess, &mut foot, "baseline terminal ready");
    assert_eq!(ready_hdr.epoch, 1);
    assert!(
        ready_pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|px| px[3] == 0xFF),
        "XRGB output alpha must be 0xFF under accelerated presenter"
    );
    let ready_hash = fnv1a64(&ready_pixels);

    type_line(&sess, &[KEY_A, KEY_B, KEY_C]);
    wait_proof_lines(&foot.proof, &["abc"], STEP_BOUND);
    thread::sleep(Duration::from_millis(100));
    let (pre_hdr, pre_pixels) = wait_stable_output(
        &sess,
        1,
        STEP_BOUND,
        |hdr, p| hdr.seq > 0 && p != ready_pixels.as_slice(),
        "accelerated terminal abc frame",
    );
    assert_eq!(pre_hdr.epoch, 1);
    let pre_hash = fnv1a64(&pre_pixels);
    let pre_status = wait_quiet(&sess, "pre-kill quiet");
    assert_no_fallback_yet(&pre_status);
    assert_eq!(pre_status["worker_presenter"], "accelerated");
    assert_eq!(pre_status["accepted_connections"], "1");
    let connections = pre_status["active_connection_ids"].clone();
    let focus = pre_status["keyboard_focus"].clone();
    let terminal_pid = foot.pid;
    let worker0: u32 = pre_status["worker_pid"].parse().expect("worker pid");
    let epoch0: u64 = pre_status["epoch"].parse().expect("epoch");
    assert_eq!(epoch0, 1);

    // Normal single-crash replacement: arm the stale-epoch completion fault on
    // the replacement and kill the accelerated worker once. The replacement
    // must restore on accelerated (no fallback), then reject the stale
    // completion from its own frame and continue serving the same connection.
    sess.arm_fault("before_completion_stale_epoch");
    sess.kill_worker(Signal::KILL);
    let epoch1 = epoch0 + 1;
    let restored = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|e| e.parse::<u64>().ok())
                    .is_some_and(|e| e >= epoch1)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        T,
        "single-kill accelerated recovery",
    );
    let worker1: u32 = restored["worker_pid"].parse().expect("replacement pid");
    assert_ne!(worker1, worker0);
    let (rest_hdr, rest_pixels) = sess.wait_output_raw(
        epoch1,
        &pre_pixels,
        STEP_BOUND,
        "restored accelerated frame",
    );
    assert_eq!(rest_hdr.epoch, epoch1);
    assert_eq!(rest_hdr.pid, worker1);
    assert_eq!(rest_pixels, pre_pixels);
    assert_eq!(fnv1a64(&rest_pixels), pre_hash);
    assert_eq!(restored["worker_presenter"], "accelerated");
    assert_eq!(restored["presenter_preferred"], "accelerated");
    assert_eq!(restored["presenter_transitions"], "0");
    assert_eq!(restored["fallback_used"], "0");
    assert_eq!(restored["fallback_reason"], "-");
    assert_eq!(restored["presenter_failures"], "1");
    assert_eq!(restored["restarts"], "1");
    assert_eq!(restored["stale_rejected"], "0");
    assert_eq!(restored["duplicates_ignored"], "0");
    assert_connection_retained(&restored, "1", &connections);
    assert_eq!(restored["keyboard_focus"], focus);
    foot.assert_alive("single-kill accelerated recovery");
    assert_eq!(foot.pid, terminal_pid);

    // New input after recovery triggers the armed stale-epoch completion: the
    // authority must reject the stale completion while presenting the valid
    // frame from the current accelerated epoch.
    type_line(&sess, &[KEY_D]);
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "stale-epoch fault marker missing");
    let before_stale = sess.val_u64("stale_rejected");
    release_marker(&marker);
    sess.wait_status(
        |s| s["stale_rejected"].parse::<u64>().unwrap_or(0) > before_stale,
        T,
        "stale accelerated completion rejected",
    );
    wait_proof_lines(&foot.proof, &["abc", "d"], STEP_BOUND);
    thread::sleep(Duration::from_millis(100));
    let (post_hdr, post_pixels) = wait_stable_output(
        &sess,
        epoch1,
        STEP_BOUND,
        |hdr, p| hdr.seq > 0 && p != pre_pixels.as_slice(),
        "accelerated frame after stale completion rejection",
    );
    assert!(post_hdr.epoch >= epoch1);
    assert_eq!(post_hdr.pid, sess.worker_pid());
    let post_hash = fnv1a64(&post_pixels);
    assert_ne!(post_hash, pre_hash);
    let post = sess.status();
    assert_no_fallback_yet(&post);
    assert_eq!(post["stale_rejected"], "1");
    assert_eq!(post["duplicates_ignored"], "0");
    assert_eq!(post["in_flight"], "0");
    assert_eq!(post["pending_callbacks"], "0");
    assert_connection_retained(&post, "1", &connections);
    foot.assert_alive("accelerated post-stale input");
    assert_foot_log_clean(&foot);
    let journal = ctl_ok(&sess, "journal");
    assert!(journal.contains("worker_failed"));
    assert!(journal.contains("restoration_completed"));
    assert!(journal.contains("stale_rejected"));
    assert!(!journal.contains("presenter_fallback"));

    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(90),
        "baseline court exceeded bound: {elapsed:?}"
    );
    write_artifact(
        "baseline",
        &format!(
            "scenario=accelerated-baseline-single-kill-stale-completion\n\
             backend=software-GL(llvmpipe/surfaceless-EGL) scope=nested-not-hardware\n\
             terminal=foot version={foot_version} pid={terminal_pid}\n\
             connections={connections} accepted=1 unchanged=true\n\
             epoch={epoch0}->{} worker_pid={worker0}->{worker1}\n\
             ready_hash={ready_hash:#018x} abc_hash={pre_hash:#018x} post_hash={post_hash:#018x}\n\
             stale_rejected=1 duplicates_ignored=0\n\
             presenter=accelerated fallback_used=0 transitions=0\n\
             proof={:?} elapsed_ms={}\n\
             result=PASS",
            rest_hdr.epoch,
            foot.proof_lines(),
            elapsed.as_millis()
        ),
    );

    let worker_pid = sess.worker_pid();
    let authority_pid = sess.pid;
    foot.terminate();
    sess.quit();
    wait_proc_gone(terminal_pid, STEP_BOUND).expect("foot reaped");
    wait_proc_gone(worker_pid, STEP_BOUND).expect("worker reaped");
    wait_proc_gone(authority_pid, STEP_BOUND).expect("authority reaped");
}

// ---------------------------------------------------------------------------
// Scenario 2: startup/readiness failure falls back immediately to software
// with a real panel + tiled terminal (theme, exclusive zone, layout retained).
// ---------------------------------------------------------------------------

#[ignore = "run via ./lab/run fallback-court (requires accelerated-gl, foot, waybar)"]
#[test]
fn fallback_court_startup_failure_panel_and_terminal() {
    let started = Instant::now();
    let waybar_version = waybar_version_string();
    let foot_version = foot_version_string();
    let theme_path = Path::new(THEME_PATH);
    assert!(theme_path.exists(), "pinned theme file missing");
    let theme = load_theme(theme_path);

    // First accelerated spawn starts then exits before Ready (exit_start test
    // hook scoped to the accelerated presenter only).
    let mut sess =
        SessionProc::launch_gl_wm_with_theme(theme_path, Some("accelerated:exit_start:1"));
    let status = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("worker_presenter") == Some(&"software".to_string())
                && s.get("fallback_used") == Some(&"1".to_string())
                && s.get("epoch")
                    .is_some_and(|v| v.parse::<u64>().unwrap_or(0) >= 2)
        },
        T,
        "startup failure fallback to software",
    );
    assert_eq!(status["presenter_preferred"], "accelerated");
    assert_eq!(status["worker_presenter"], "software");
    assert_eq!(status["fallback_reason"], "startup_failure");
    assert_eq!(status["fallback_epoch"], "2");
    assert_eq!(status["epoch"], "2");
    assert_eq!(status["presenter_transitions"], "1");
    assert_eq!(status["presenter_failures"], "1");
    assert_eq!(status["fallback_spawns"], "1");
    assert_eq!(status["workers_spawned"], "2");
    assert_eq!(status["restarts"], "1");
    assert_eq!(status["consecutive_failures"], "0");
    assert_eq!(status["test_presenter_fail"], "-");
    let epoch = 2u64;

    let mut panel = spawn_panel(&sess, theme_path, &theme);
    let (panel_status, _panel_pixels) =
        wait_panel_mapped_pixels(&sess, &theme, "panel after fallback");
    assert_panel_log_clean(&panel);
    panel.assert_alive("panel after fallback");
    assert_eq!(panel_status["usable_area"], "0,24,320,216");
    assert_eq!(panel_status["theme_background"], theme.bg_hex);
    assert_eq!(panel_status["theme_source"], "file");
    let panel_key = parse_layer_layout(&panel_status)
        .expect("parse layer layout")
        .first()
        .expect("panel entry")
        .key();

    let mut foot = spawn_foot(&sess, "term");
    let (foot_status, foot_key, foot_pixels) =
        wait_foot_tiled_pixels(&sess, &mut foot, &theme, "tiled terminal after fallback");
    assert_ne!(panel_key, foot_key);
    let connections = foot_status["active_connection_ids"].clone();
    assert_eq!(connections, "1,2");
    assert_ne!(foot_status["keyboard_focus"], "-");
    assert_eq!(foot_status["keyboard_focus"], foot_key);
    assert_eq!(parse_usable_area(&foot_status).unwrap(), (0, 24, 320, 216));
    let initial_hash = fnv1a64(&foot_pixels);
    let panel_pid = panel.pid;
    let foot_pid = foot.pid;

    // Real terminal input works after the presenter fallback while the panel
    // pixels and exclusive zone remain exact.
    type_line(&sess, &[KEY_A, KEY_B, KEY_C]);
    wait_proof_lines(&foot.proof, &["abc"], STEP_BOUND);
    thread::sleep(Duration::from_millis(100));
    let typed_pixels = wait_stable_output(
        &sess,
        epoch,
        STEP_BOUND,
        |hdr, p| hdr.seq > 0 && p != foot_pixels.as_slice() && panel_regions_ok(p, &theme),
        "panel + terminal after typed input on software fallback",
    )
    .1;
    assert!(panel_regions_ok(&typed_pixels, &theme));
    assert!(count_color(&typed_pixels, 0, 80, 0, 24, theme.accent) >= 200);
    assert!(count_color(&typed_pixels, 250, 320, 0, 24, theme.fg) >= 200);
    assert!(count_color(&typed_pixels, 0, 320, 24, 240, theme.bg) < 40_000);
    assert_ne!(fnv1a64(&typed_pixels), initial_hash);
    foot.assert_alive("terminal input after fallback");
    assert_foot_log_clean(&foot);
    assert_panel_log_clean(&panel);
    panel.assert_alive("panel after terminal input");

    let final_status = wait_quiet(&sess, "post-startup-fallback quiet");
    assert_fallback_status(&final_status, "startup_failure", 1, 2);
    assert_connection_retained(&final_status, "2", &connections);
    assert_eq!(final_status["epoch"], "2");
    assert_eq!(final_status["workers_spawned"], "2");
    assert_eq!(final_status["fallback_spawns"], "1");
    assert_eq!(final_status["restarts"], "1");
    assert_eq!(final_status["usable_area"], "0,24,320,216");
    assert_eq!(final_status["theme_background"], theme.bg_hex);
    assert_eq!(
        parse_layer_layout(&final_status).unwrap()[0].key(),
        panel_key
    );
    let journal = ctl_ok(&sess, "journal");
    assert_eq!(
        journal.matches("presenter_fallback").count(),
        1,
        "fallback must transition exactly once: {journal}"
    );
    assert!(journal.contains("worker_failed"));
    assert!(journal.contains("restoration_completed"));

    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(90),
        "startup fallback court exceeded bound: {elapsed:?}"
    );
    write_artifact(
        "startup-failure",
        &format!(
            "scenario=startup-readiness-failure-fallback-panel-terminal\n\
             backend=llvmpipe-software-GL accelerated-primary -> software-fallback\n\
             panel=waybar version={waybar_version} pid={panel_pid} key={panel_key}\n\
             terminal=foot version={foot_version} pid={foot_pid} key={foot_key}\n\
             fallback_reason=startup_failure fallback_epoch=2 transitions=1 failures=1\n\
             workers_spawned=2 fallback_spawns=1 restarts=1\n\
             connections={connections} accepted=2 unchanged=true\n\
             usable_area=0,24,320,216 theme_bg={} theme_source=file\n\
             output_hash_initial={initial_hash:#018x} output_hash_typed={:#018x}\n\
             proof={:?} elapsed_ms={}\n\
             result=PASS",
            theme.bg_hex,
            fnv1a64(&typed_pixels),
            foot.proof_lines(),
            elapsed.as_millis()
        ),
    );

    let worker_pid = sess.worker_pid();
    let authority_pid = sess.pid;
    foot.terminate();
    panel.terminate();
    sess.quit();
    wait_proc_gone(foot_pid, STEP_BOUND).expect("foot reaped");
    wait_proc_gone(panel_pid, STEP_BOUND).expect("panel reaped");
    wait_proc_gone(worker_pid, STEP_BOUND).expect("worker reaped");
    wait_proc_gone(authority_pid, STEP_BOUND).expect("authority reaped");
}

// ---------------------------------------------------------------------------
// Scenario 2b: replacement startup/readiness failures while a real panel +
// terminal are already connected under the accelerated presenter. The
// software fallback restores the exact accelerated scene with panel/layout,
// theme, connection identities and terminal input retained.
// ---------------------------------------------------------------------------

#[ignore = "run via ./lab/run fallback-court (requires accelerated-gl, foot, waybar)"]
#[test]
fn fallback_court_replacement_startup_failure_preserves_panel_and_connection() {
    let started = Instant::now();
    let waybar_version = waybar_version_string();
    let foot_version = foot_version_string();
    let theme_path = Path::new(THEME_PATH);
    assert!(theme_path.exists(), "pinned theme file missing");
    let theme = load_theme(theme_path);

    let mut sess = SessionProc::launch_gl_wm_with_theme(theme_path, None);
    let initial = sess.wait_epoch_running(1, T);
    assert_no_fallback_yet(&initial);
    assert_eq!(initial["presenter_failures"], "0");

    let mut panel = spawn_panel(&sess, theme_path, &theme);
    let (_panel_status, _panel_pixels) =
        wait_panel_mapped_pixels(&sess, &theme, "accelerated panel baseline");
    assert_panel_log_clean(&panel);
    panel.assert_alive("accelerated panel baseline");
    let panel_key = parse_layer_layout(&sess.status())
        .expect("parse layer layout")
        .first()
        .expect("panel entry")
        .key();

    let mut foot = spawn_foot(&sess, "term");
    let (foot_status, foot_key, foot_pixels) = wait_foot_tiled_pixels(
        &sess,
        &mut foot,
        &theme,
        "accelerated tiled terminal baseline",
    );
    let connections = foot_status["active_connection_ids"].clone();
    assert_eq!(connections, "1,2");
    assert_eq!(foot_status["keyboard_focus"], foot_key);
    assert_eq!(parse_usable_area(&foot_status).unwrap(), (0, 24, 320, 216));
    let accelerated_status = sess.status();
    assert_no_fallback_yet(&accelerated_status);
    assert_eq!(accelerated_status["worker_presenter"], "accelerated");
    let panel_pid = panel.pid;
    let foot_pid = foot.pid;
    let worker0: u32 = accelerated_status["worker_pid"]
        .parse()
        .expect("worker pid");

    type_line(&sess, &[KEY_A, KEY_B, KEY_C]);
    wait_proof_lines(&foot.proof, &["abc"], STEP_BOUND);
    thread::sleep(Duration::from_millis(100));
    let pre_pixels = wait_stable_output(
        &sess,
        1,
        STEP_BOUND,
        |hdr, p| {
            hdr.seq > 0
                && p != foot_pixels.as_slice()
                && panel_regions_ok(p, &theme)
                && count_color(p, 0, 320, 24, 240, theme.bg) < 40_000
        },
        "accelerated panel + typed terminal frame",
    )
    .1;
    let pre_hash = fnv1a64(&pre_pixels);
    let quiet = wait_quiet(&sess, "pre-kill accelerated panel+terminal quiet");
    assert_no_fallback_yet(&quiet);
    assert_eq!(quiet["presenter_failures"], "0");

    // Two replacement exit-start startup failures after the runtime kill reach
    // the consecutive threshold: kill (1) + exit_start (2) + exit_start (3).
    sess.set_test_presenter_fail("accelerated:exit_start:2");
    sess.kill_worker(Signal::KILL);
    let epoch = 4u64;
    let fallback = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("worker_presenter") == Some(&"software".to_string())
                && s.get("fallback_used") == Some(&"1".to_string())
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= epoch)
        },
        T,
        "replacement startup failures fallback",
    );
    assert_fallback_status(&fallback, "consecutive_failures", 3, epoch);
    assert_eq!(fallback["epoch"], epoch.to_string());
    assert_eq!(fallback["workers_spawned"], "4");
    assert_eq!(fallback["fallback_spawns"], "1");
    assert_eq!(fallback["restarts"], "3");
    assert_connection_retained(&fallback, "2", &connections);
    assert_eq!(fallback["keyboard_focus"], foot_key);
    assert_eq!(fallback["usable_area"], "0,24,320,216");
    assert_eq!(fallback["theme_background"], theme.bg_hex);
    assert_eq!(parse_layer_layout(&fallback).unwrap()[0].key(), panel_key);
    assert_eq!(parse_wm_layout(&fallback).unwrap()[0].key(), foot_key);
    assert_eq!(fallback["stale_rejected"], "0");
    assert_eq!(fallback["duplicates_ignored"], "0");
    foot.assert_alive("replacement startup fallback");
    panel.assert_alive("replacement startup fallback");
    assert_eq!(foot.pid, foot_pid);
    assert_eq!(panel.pid, panel_pid);

    let (fb_hdr, fb_pixels) = sess.wait_output_raw(
        epoch,
        &pre_pixels,
        STEP_BOUND,
        "software restores exact accelerated panel+terminal frame",
    );
    assert_eq!(fb_hdr.epoch, epoch);
    let software_worker: u32 = fallback["worker_pid"].parse().expect("worker pid");
    assert_eq!(fb_hdr.pid, software_worker);
    assert_ne!(software_worker, worker0);
    assert_eq!(fb_pixels, pre_pixels);
    assert_eq!(fnv1a64(&fb_pixels), pre_hash);

    thread::sleep(Duration::from_millis(150));
    let stable = sess.status();
    assert_fallback_status(&stable, "consecutive_failures", 3, epoch);
    assert_eq!(stable["workers_spawned"], "4");
    assert_eq!(stable["fallback_spawns"], "1");
    assert_eq!(stable["presenter_transitions"], "1");
    assert_connection_retained(&stable, "2", &connections);

    type_line(&sess, &[KEY_D]);
    wait_proof_lines(&foot.proof, &["abc", "d"], STEP_BOUND);
    thread::sleep(Duration::from_millis(100));
    let post_pixels = wait_stable_output(
        &sess,
        epoch,
        STEP_BOUND,
        |hdr, p| {
            hdr.seq > 0
                && p != pre_pixels.as_slice()
                && panel_regions_ok(p, &theme)
                && count_color(p, 0, 320, 24, 240, theme.bg) < 40_000
        },
        "panel + terminal after fallback typing",
    )
    .1;
    assert!(panel_regions_ok(&post_pixels, &theme));
    assert_ne!(fnv1a64(&post_pixels), pre_hash);
    foot.assert_alive("post-fallback typing");
    assert_foot_log_clean(&foot);
    assert_panel_log_clean(&panel);
    assert_panel_pixels(&post_pixels, &theme);
    let journal = ctl_ok(&sess, "journal");
    assert_eq!(
        journal.matches("presenter_fallback").count(),
        1,
        "fallback must transition exactly once: {journal}"
    );
    assert!(journal.contains("worker_failed"));
    assert!(journal.contains("restoration_completed"));

    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(90),
        "replacement startup fallback court exceeded bound: {elapsed:?}"
    );
    write_artifact(
        "replacement-startup-failure",
        &format!(
            "scenario=replacement-startup-readiness-failures-preserve-panel-terminal-connection\n\
             backend=llvmpipe-software-GL -> software-shm fallback\n\
             panel=waybar version={waybar_version} pid={panel_pid} key={panel_key}\n\
             terminal=foot version={foot_version} pid={foot_pid} key={foot_key}\n\
             fallback_reason=consecutive_failures fallback_epoch={epoch} failures=3 transitions=1\n\
             workers_spawned=4 fallback_spawns=1 restarts=3 exit_start_failures=2\n\
             connections={connections} accepted=2 unchanged=true pids_unchanged=true\n\
             usable_area=0,24,320,216 theme_bg={} theme_source=file layout_retained=true\n\
             output_pre_hash={pre_hash:#018x} software_restored_hash={:#018x} equal=true\n\
             post_hash={:#018x} proof={:?} elapsed_ms={}\n\
             result=PASS",
            theme.bg_hex,
            fnv1a64(&fb_pixels),
            fnv1a64(&post_pixels),
            foot.proof_lines(),
            elapsed.as_millis()
        ),
    );

    let worker_pid = sess.worker_pid();
    let authority_pid = sess.pid;
    foot.terminate();
    panel.terminate();
    sess.quit();
    wait_proc_gone(foot_pid, STEP_BOUND).expect("foot reaped");
    wait_proc_gone(panel_pid, STEP_BOUND).expect("panel reaped");
    wait_proc_gone(worker_pid, STEP_BOUND).expect("worker reaped");
    wait_proc_gone(authority_pid, STEP_BOUND).expect("authority reaped");
}

// ---------------------------------------------------------------------------
// Scenario 3: repeated runtime failures beyond threshold (kill during
// recovery + spawn failures) fall back once, restore exact pixels, typed input
// continues, then software-failure after fallback is bounded/degraded with
// clients retained.
// ---------------------------------------------------------------------------

#[ignore = "run via ./lab/run fallback-court (requires accelerated-gl, foot)"]
#[test]
fn fallback_court_runtime_failures_and_software_failure_bound() {
    let started = Instant::now();
    let foot_version = foot_version_string();
    let mut sess = SessionProc::launch_gl(2000, 3000, None);
    let initial = sess.wait_epoch_running(1, T);
    assert_no_fallback_yet(&initial);

    let mut foot = spawn_foot(&sess, "term");
    let _ = wait_foot_ready(&sess, &mut foot, "terminal ready");
    type_line(&sess, &[KEY_A, KEY_B, KEY_C]);
    wait_proof_lines(&foot.proof, &["abc"], STEP_BOUND);
    thread::sleep(Duration::from_millis(100));
    let (pre_hdr, pre_pixels) = wait_stable_output(
        &sess,
        1,
        STEP_BOUND,
        |hdr, _| hdr.seq > 0 && hdr.epoch == 1,
        "pre-fallback accelerated frame",
    );
    assert_eq!(pre_hdr.epoch, 1);
    let pre_hash = fnv1a64(&pre_pixels);
    let pre_status = wait_quiet(&sess, "pre-kill quiet");
    assert_no_fallback_yet(&pre_status);
    let connections = pre_status["active_connection_ids"].clone();
    let focus = pre_status["keyboard_focus"].clone();
    let terminal_pid = foot.pid;
    let worker0: u32 = pre_status["worker_pid"].parse().expect("worker pid");
    let epoch0: u64 = pre_status["epoch"].parse().expect("epoch");
    assert_eq!(epoch0, 1);

    // Failure 1: kill the healthy accelerated worker. The replacement pauses
    // before Ready.
    sess.arm_fault("before_ready_pause");
    sess.kill_worker(Signal::KILL);
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "before_ready_pause marker missing");
    let paused = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "recovering")
                && s.get("epoch") == Some(&"2".to_string())
                && s.get("worker_pid")
                    .and_then(|p| p.parse::<u32>().ok())
                    .unwrap_or(0)
                    > 0
        },
        T,
        "replacement paused before Ready",
    );
    let paused_pid: u32 = paused["worker_pid"].parse().expect("paused pid");
    assert_ne!(paused_pid, worker0);

    // Failure 2: kill the paused replacement worker during recovery. Failure
    // 3: the next accelerated spawn is refused by the bounded test hook.
    sess.set_test_presenter_fail("accelerated:1");
    sess.kill_worker(Signal::KILL);
    let epoch_fallback = epoch0 + 3;
    let fallback_status = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("worker_presenter") == Some(&"software".to_string())
                && s.get("fallback_used") == Some(&"1".to_string())
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= epoch_fallback)
        },
        T,
        "runtime failures fallback to software",
    );
    assert_fallback_status(&fallback_status, "consecutive_failures", 3, epoch_fallback);
    assert_eq!(fallback_status["epoch"], epoch_fallback.to_string());
    let epoch = epoch_fallback;
    assert_eq!(fallback_status["restarts"], "3");
    assert_eq!(fallback_status["consecutive_failures"], "0");
    assert_eq!(fallback_status["workers_spawned"], "3");
    assert_eq!(fallback_status["fallback_spawns"], "1");
    assert_eq!(fallback_status["retired_workers"], "0");
    assert_eq!(fallback_status["stale_rejected"], "0");
    assert_eq!(fallback_status["duplicates_ignored"], "0");
    assert_eq!(fallback_status["in_flight"], "0");
    assert_eq!(fallback_status["pending_callbacks"], "0");
    assert_connection_retained(&fallback_status, "1", &connections);
    assert_eq!(fallback_status["keyboard_focus"], focus);
    foot.assert_alive("runtime fallback");
    assert_eq!(foot.pid, terminal_pid);

    let (fb_hdr, fb_pixels) = sess.wait_output_raw(
        epoch,
        &pre_pixels,
        STEP_BOUND,
        "software fallback restored accelerated snapshot",
    );
    assert_eq!(fb_hdr.epoch, epoch);
    let software_worker: u32 = fallback_status["worker_pid"].parse().expect("worker pid");
    assert_eq!(fb_hdr.pid, software_worker);
    assert_ne!(software_worker, worker0);
    assert_eq!(fb_pixels, pre_pixels);
    assert_eq!(fnv1a64(&fb_pixels), pre_hash);

    // No flapping: the presenter stays on software and no extra spawns appear.
    thread::sleep(Duration::from_millis(150));
    let stable = sess.status();
    assert_fallback_status(&stable, "consecutive_failures", 3, epoch);
    assert_eq!(stable["workers_spawned"], "3");
    assert_eq!(stable["fallback_spawns"], "1");
    assert_eq!(stable["presenter_transitions"], "1");
    assert_connection_retained(&stable, "1", &connections);

    // Input over the same connection/process continues under software.
    type_line(&sess, &[KEY_D]);
    wait_proof_lines(&foot.proof, &["abc", "d"], STEP_BOUND);
    thread::sleep(Duration::from_millis(100));
    let (post_hdr, post_pixels) = wait_stable_output(
        &sess,
        epoch,
        STEP_BOUND,
        |hdr, p| hdr.seq > 0 && p != pre_pixels.as_slice(),
        "typed frame under software fallback",
    );
    assert!(post_hdr.epoch >= epoch);
    assert_eq!(post_hdr.pid, sess.worker_pid());
    assert_ne!(fnv1a64(&post_pixels), pre_hash);
    foot.assert_alive("post-fallback input");
    assert_foot_log_clean(&foot);
    let journal = ctl_ok(&sess, "journal");
    assert_eq!(
        journal.matches("presenter_fallback").count(),
        1,
        "fallback must transition exactly once: {journal}"
    );
    assert!(journal.contains("worker_failed"));
    assert!(journal.contains("restoration_completed"));

    // Software failure after fallback: bounded retries, then Degraded with
    // clients still connected and no presenter re-promotion or flapping.
    let spawned_before_kill = sess.status()["workers_spawned"].clone();
    let restarts_before_kill = sess.status()["restarts"].clone();
    sess.set_test_presenter_fail("software:4");
    sess.kill_worker(Signal::KILL);
    let degraded = sess.wait_status(
        |s| s.get("phase").is_some_and(|v| v == "degraded"),
        T,
        "bounded degraded after software failures post-fallback",
    );
    assert_eq!(degraded["phase"], "degraded");
    assert_eq!(degraded["worker_presenter"], "software");
    assert_eq!(degraded["presenter_preferred"], "accelerated");
    assert_eq!(degraded["presenter_transitions"], "1");
    assert_eq!(degraded["fallback_used"], "1");
    assert_eq!(degraded["fallback_reason"], "consecutive_failures");
    assert_eq!(degraded["fallback_epoch"], epoch.to_string());
    assert_eq!(degraded["presenter_failures"], "3");
    assert_eq!(degraded["fallback_spawns"], "1");
    assert_eq!(degraded["workers_spawned"], spawned_before_kill);
    assert_eq!(degraded["worker_pid"], "0");
    assert_eq!(degraded["consecutive_failures"], "5");
    assert_eq!(degraded["test_presenter_fail"], "-");
    let expected_restarts: u64 = restarts_before_kill.parse::<u64>().unwrap() + 4;
    assert_eq!(degraded["restarts"], expected_restarts.to_string());
    assert_eq!(degraded["accepted_connections"], "1");
    assert_eq!(degraded["active_connections"], "1");
    assert_eq!(degraded["active_connection_ids"], connections);
    assert_eq!(degraded["stale_rejected"], "0");
    assert_eq!(degraded["duplicates_ignored"], "0");
    foot.assert_alive("degraded after software failure");
    assert_eq!(foot.pid, terminal_pid);
    thread::sleep(Duration::from_millis(150));
    let degraded2 = sess.status();
    assert_eq!(degraded2["phase"], "degraded");
    assert_eq!(degraded2["workers_spawned"], spawned_before_kill);
    assert_eq!(degraded2["restarts"], degraded["restarts"]);
    assert_eq!(degraded2["presenter_transitions"], "1");

    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(120),
        "runtime fallback court exceeded bound: {elapsed:?}"
    );
    write_artifact(
        "runtime-failure",
        &format!(
            "scenario=runtime-repeat-failures-fallback+software-failure-bounded\n\
             backend=llvmpipe-software-GL -> software-shm fallback\n\
             terminal=foot version={foot_version} pid={terminal_pid}\n\
             connections={connections} accepted=1 unchanged=true\n\
             epoch={epoch0}->{epoch} worker_pid={worker0}->{software_worker} degraded_pid=0\n\
             fallback_reason=consecutive_failures failures=3 threshold=3\n\
             fallback_epoch={epoch} transitions=1 fallback_spawns=1 workers_spawned=3\n\
             output_pre_hash={pre_hash:#018x} software_restored_hash={:#018x} equal=true\n\
             post_hash={:#018x} proof={:?}\n\
             software_failure_after_fallback=degraded restarts={restarts_before_kill}->{expected_restarts}\n\
             clients_retained=true no_repromotion=true elapsed_ms={}\n\
             result=PASS",
            fnv1a64(&fb_pixels),
            fnv1a64(&post_pixels),
            foot.proof_lines(),
            elapsed.as_millis()
        ),
    );

    let authority_pid = sess.pid;
    foot.terminate();
    sess.quit();
    wait_proc_gone(terminal_pid, STEP_BOUND).expect("foot reaped");
    wait_proc_gone(authority_pid, STEP_BOUND).expect("authority reaped");
}

// ---------------------------------------------------------------------------
// Scenario 4: fallback while locked restores the secure lock scene exactly,
// never shows ordinary content, keeps input lock-only and unlock works;
// software failure after fallback while locked remains fail-closed.
// ---------------------------------------------------------------------------

#[ignore = "run via ./lab/run fallback-court (requires accelerated-gl, foot)"]
#[test]
fn fallback_court_locked_fallback_and_unlock() {
    let started = Instant::now();
    let foot_version = foot_version_string();
    let mut sess = SessionProc::launch_gl(2000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut foot = spawn_foot(&sess, "term");
    let _ = wait_foot_ready(&sess, &mut foot, "terminal ready before lock");
    type_line(&sess, &[KEY_A, KEY_B, KEY_C]);
    wait_proof_lines(&foot.proof, &["abc"], STEP_BOUND);
    thread::sleep(Duration::from_millis(100));
    ctl_ok(&sess, "synthetic-pointer-move 160 150");
    let quiet = wait_quiet(&sess, "pre-lock quiet");
    assert_no_fallback_yet(&quiet);
    assert_eq!(
        quiet["presenter_failures"], "0",
        "pre-lock status: {quiet:?}"
    );
    assert_eq!(quiet["epoch"], "1", "pre-lock status: {quiet:?}");
    let ordinary_pixels = sess.read_output().expect("pre-lock output").1;
    let ordinary_hash = fnv1a64(&ordinary_pixels);
    let ordinary_ids = quiet["active_connection_ids"].clone();
    let ordinary_focus = quiet["keyboard_focus"].clone();
    let terminal_pid = foot.pid;
    let lock_pixels = full_scene(LOCK_COL);

    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock client");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked");
    let locked = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("lock_outputs_secure_verified")
                    .is_some_and(|v| v == "1")
                && s.get("keyboard_focus") == s.get("lock_surface_keys")
        },
        T,
        "locked with accelerated worker",
    );
    let lock_epoch: u64 = locked["epoch"].parse().expect("lock epoch");
    assert_eq!(
        locked["presenter_failures"], "0",
        "locked status: {locked:?}"
    );
    assert_eq!(lock_epoch, 1, "locked status: {locked:?}");
    sess.wait_output_raw(lock_epoch, &lock_pixels, T, "accelerated lock frame");
    let lock_ids = locked["active_connection_ids"].clone();
    assert_eq!(lock_ids, format!("{ordinary_ids},2"));
    let lock_keys = locked["lock_surface_keys"].clone();
    assert_ne!(lock_keys, ordinary_focus);
    assert_eq!(locked["accepted_connections"], "2");
    assert_eq!(locked["active_connections"], "2");
    assert_eq!(locked["keyboard_focus"], lock_keys);
    assert_eq!(locked["pointer_focus"], lock_keys);
    foot.assert_alive("locked before fallback");
    assert_eq!(foot.proof_lines(), vec!["abc".to_string()]);

    let monitor = OutputMonitor::start(
        &sess.output_path,
        vec![lock_pixels.clone(), full_scene(SECURE_BLANK)],
        None,
    );
    thread::sleep(Duration::from_millis(5));

    // Kill the accelerated worker while locked, followed by two refused
    // accelerated spawns: three consecutive failures trigger fallback while
    // the authority-owned lock state stays locked.
    sess.set_test_presenter_fail("accelerated:2");
    sess.kill_worker(Signal::KILL);
    let epoch_fallback = lock_epoch + 3;
    let fallback = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("worker_presenter") == Some(&"software".to_string())
                && s.get("fallback_used") == Some(&"1".to_string())
                && s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= epoch_fallback)
        },
        T,
        "locked fallback to software",
    );
    assert_fallback_status(&fallback, "consecutive_failures", 3, epoch_fallback);
    assert_eq!(fallback["epoch"], epoch_fallback.to_string());
    let epoch = epoch_fallback;
    assert_eq!(fallback["lock_phase"], "locked");
    assert_eq!(fallback["locked"], "1");
    assert_eq!(fallback["lock_outputs_secure_verified"], "1");
    assert_eq!(fallback["keyboard_focus"], lock_keys);
    assert_eq!(fallback["pointer_focus"], lock_keys);
    assert_connection_retained(&fallback, "2", &lock_ids);
    assert_eq!(fallback["stale_rejected"], "0");
    assert_eq!(fallback["duplicates_ignored"], "0");
    assert_eq!(fallback["workers_spawned"], "2");
    assert_eq!(fallback["fallback_spawns"], "1");
    foot.assert_alive("locked fallback");
    let (fb_hdr, fb_pixels) = sess.wait_output_raw(
        epoch,
        &lock_pixels,
        STEP_BOUND,
        "software-restored lock frame",
    );
    assert_eq!(fb_hdr.epoch, epoch);
    assert_eq!(fb_hdr.pid, sess.worker_pid());
    assert_eq!(fb_pixels, lock_pixels);
    assert_eq!(lock.lock_locked_count(), 1);
    let (samples, invalid, forbidden) = monitor.stop();
    assert!(samples > 0, "output monitor saw no frames");
    assert!(
        forbidden.is_empty(),
        "ordinary/unrelated frame leaked during locked fallback: {forbidden:?} (invalid={invalid})"
    );

    // Input stays lock-only after fallback; ordinary terminal receives nothing.
    let keys_before = lock.key_events().len();
    synth_key(&sess, KEY_Z);
    lock.wait_key_count(keys_before + 2, T)
        .expect("lock key after fallback");
    thread::sleep(Duration::from_millis(40));
    assert_eq!(foot.proof_lines(), vec!["abc".to_string()]);
    let (_, still_lock) = sess.read_output().expect("locked output");
    assert_eq!(still_lock, lock_pixels);

    // Unlock after fallback restores the retained ordinary scene and focus.
    lock.unlock_and_destroy().expect("unlock after fallback");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked after fallback",
    );
    let unlocked = wait_quiet(&sess, "post-unlock quiet");
    assert_eq!(unlocked["keyboard_focus"], ordinary_focus);
    assert_eq!(unlocked["lock_surfaces"], "0");
    assert_eq!(unlocked["lock_content_layers"], "0");
    assert_eq!(unlocked["accepted_connections"], "2");
    assert_eq!(unlocked["active_connection_ids"], lock_ids);
    assert_fallback_status(&unlocked, "consecutive_failures", 3, epoch);
    foot.assert_alive("post-unlock");
    sess.wait_output_raw(
        epoch,
        &ordinary_pixels,
        STEP_BOUND,
        "restored ordinary scene",
    );
    type_line(&sess, &[KEY_D]);
    wait_proof_lines(&foot.proof, &["abc", "d"], STEP_BOUND);
    thread::sleep(Duration::from_millis(100));
    let (post_hdr, post_pixels) = wait_stable_output(
        &sess,
        epoch,
        STEP_BOUND,
        |hdr, p| hdr.seq > 0 && p != ordinary_pixels.as_slice(),
        "post-unlock typed frame",
    );
    assert!(post_hdr.epoch >= epoch);
    assert_ne!(fnv1a64(&post_pixels), ordinary_hash);

    // Software-failure after fallback while locked again: bounded degradation
    // retains clients and fails closed (lock stays locked, no ordinary content).
    let mut lock2 = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock2");
    lock2
        .lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("second lock");
    lock2.wait_locked(T).expect("second locked");
    let locked2 = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked") == Some(&"1".to_string())
                && s.get("keyboard_focus") == s.get("lock_surface_keys")
        },
        T,
        "second locked",
    );
    let lock2_epoch: u64 = locked2["epoch"].parse().expect("lock2 epoch");
    sess.wait_output_raw(lock2_epoch, &lock_pixels, T, "second lock frame");
    let ids3 = locked2["active_connection_ids"].clone();
    assert_eq!(locked2["accepted_connections"], "3");
    assert_eq!(locked2["active_connections"], "3");
    assert_eq!(ids3, "1,2,3");
    let monitor2 = OutputMonitor::start(
        &sess.output_path,
        vec![lock_pixels.clone(), full_scene(SECURE_BLANK)],
        None,
    );
    sess.set_test_presenter_fail("software:4");
    sess.kill_worker(Signal::KILL);
    let degraded = sess.wait_status(
        |s| s.get("phase").is_some_and(|v| v == "degraded"),
        T,
        "degraded locked after software failure",
    );
    assert_eq!(degraded["lock_phase"], "locked");
    assert_eq!(degraded["locked"], "1");
    assert_eq!(degraded["worker_presenter"], "software");
    assert_eq!(degraded["presenter_transitions"], "1");
    assert_eq!(degraded["fallback_used"], "1");
    assert_eq!(degraded["presenter_failures"], "3");
    assert_eq!(degraded["consecutive_failures"], "5");
    assert_eq!(degraded["test_presenter_fail"], "-");
    assert_connection_retained(&degraded, "3", &ids3);
    assert_eq!(degraded["keyboard_focus"], degraded["lock_surface_keys"]);
    foot.assert_alive("degraded locked");
    let keys_before2 = lock2.key_events().len();
    synth_key(&sess, KEY_Z);
    lock2
        .wait_key_count(keys_before2 + 2, T)
        .expect("lock2 key while degraded locked");
    assert_eq!(foot.proof_lines(), vec!["abc".to_string(), "d".to_string()]);
    let (samples2, invalid2, forbidden2) = monitor2.stop();
    assert!(samples2 > 0);
    assert!(
        forbidden2.is_empty(),
        "ordinary frame leaked during degraded locked state: {forbidden2:?} (invalid={invalid2})"
    );

    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(120),
        "locked fallback court exceeded bound: {elapsed:?}"
    );
    write_artifact(
        "locked-fallback",
        &format!(
            "scenario=locked-fallback-restore-input-isolation-unlock+locked-software-degrade\n\
             backend=llvmpipe-software-GL -> software-shm fallback\n\
             terminal=foot version={foot_version} pid={terminal_pid}\n\
             lock=ext-session-lock-v1 fixture connections={lock_ids} accepted=2 unchanged=true\n\
             lock_epoch={lock_epoch} fallback_epoch={epoch} worker_presenter=software\n\
             fallback_reason=consecutive_failures failures=3 transitions=1\n\
             lock_pixels_hash={:016x} restored_hash={:016x} equal=true\n\
             monitor1_samples={samples} invalid={invalid} forbidden=0\n\
             unlock_restored_ordinary=true ordinary_hash={ordinary_hash:#018x}\n\
             post_unlock_hash={:#018x} proof_after_unlock={:?}\n\
             locked_software_degrade=degraded lock_phase=locked locked=1 connections=1,2,3\n\
             monitor2_samples={samples2} invalid={invalid2} forbidden=0\n\
             elapsed_ms={}\n\
             result=PASS",
            fnv1a64(&lock_pixels),
            fnv1a64(&fb_pixels),
            fnv1a64(&post_pixels),
            foot.proof_lines(),
            elapsed.as_millis()
        ),
    );

    let worker_pid = sess.worker_pid();
    let authority_pid = sess.pid;
    drop(lock2);
    foot.terminate();
    sess.quit();
    wait_proc_gone(terminal_pid, STEP_BOUND).expect("foot reaped");
    if worker_pid != 0 {
        let _ = wait_proc_gone(worker_pid, STEP_BOUND);
    }
    wait_proc_gone(authority_pid, STEP_BOUND).expect("authority reaped");
}

// ---------------------------------------------------------------------------
// Scenario 5: accelerated failure during lock engagement (fenced in-flight
// unlocked frame + three failed accelerated spawns) falls back fail-closed on
// the secure blank, converges, then locks/unlocks normally.
// ---------------------------------------------------------------------------

#[ignore = "run via ./lab/run fallback-court (requires accelerated-gl, foot)"]
#[test]
fn fallback_court_lock_engagement_failure_fail_closed() {
    let started = Instant::now();
    let foot_version = foot_version_string();
    let mut sess = SessionProc::launch_gl(2000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut foot = spawn_foot(&sess, "term");
    let _ = wait_foot_ready(&sess, &mut foot, "terminal ready before engagement");
    type_line(&sess, &[KEY_A, KEY_B, KEY_C]);
    wait_proof_lines(&foot.proof, &["abc"], STEP_BOUND);
    thread::sleep(Duration::from_millis(100));
    let quiet = wait_quiet(&sess, "pre-engagement quiet");
    let ordinary_before = sess.read_output().expect("ordinary output").1;
    let ordinary_hash = fnv1a64(&ordinary_before);
    let connections = quiet["active_connection_ids"].clone();
    let connections_with_lock = format!("{connections},2");
    let focus = quiet["keyboard_focus"].clone();
    let terminal_pid = foot.pid;
    let lock_pixels = full_scene(LOCK_COL);
    let blank_pixels = full_scene(SECURE_BLANK);

    // Restart the accelerated worker into `after_import_pause`, then make the
    // real terminal commit a frame that remains in-flight in the paused epoch.
    sess.arm_fault("after_import_pause");
    sess.kill_worker(Signal::KILL);
    let epoch1 = 2u64;
    let paused = sess.wait_epoch_running(epoch1, T);
    assert_eq!(paused["worker_presenter"], "accelerated");
    assert_no_fallback_yet(&paused);
    sess.wait_output_raw(epoch1, &ordinary_before, T, "restored paused epoch scene");
    synth_key(&sess, KEY_X);
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "after_import_pause marker missing");
    sess.wait_status(
        |s| {
            s.get("in_flight").is_some_and(|v| v == "1")
                && s.get("pending_callbacks").is_some_and(|v| v == "1")
        },
        T,
        "unlocked frame in flight in paused accelerated epoch",
    );

    // Request a lock: the authority fences the paused epoch (non-blocking),
    // then three accelerated spawn attempts fail (bounded hook), triggering
    // fallback while the lock is still Engaging/fail-closed.
    sess.set_test_presenter_fail("accelerated:3");
    let monitor = OutputMonitor::start(
        &sess.output_path,
        vec![blank_pixels.clone(), lock_pixels.clone()],
        Some((ordinary_before.clone(), epoch1)),
    );
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock client");
    lock.request_lock().expect("request lock");
    let epoch = epoch1 + 4;
    let engaging = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("worker_presenter") == Some(&"software".to_string())
                && s.get("fallback_used") == Some(&"1".to_string())
                && s.get("lock_phase").is_some_and(|v| v == "engaging")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= epoch)
        },
        T,
        "lock engagement failure fallback fail-closed",
    );
    assert_fallback_status(&engaging, "consecutive_failures", 4, epoch);
    assert_eq!(engaging["epoch"], epoch.to_string());
    assert_eq!(engaging["lock_phase"], "engaging");
    assert_eq!(engaging["locked"], "1");
    assert_eq!(engaging["lock_surfaces"], "0");
    assert_eq!(engaging["lock_content_layers"], "0");
    assert_eq!(engaging["keyboard_focus"], "-");
    assert_eq!(engaging["pointer_focus"], "-");
    assert_eq!(engaging["accepted_connections"], "2");
    assert_eq!(engaging["active_connections"], "2");
    assert_eq!(engaging["active_connection_ids"], connections_with_lock);
    assert_eq!(engaging["workers_spawned"], "3");
    assert_eq!(engaging["fallback_spawns"], "1");
    assert_eq!(engaging["stale_rejected"], "0");
    assert_eq!(engaging["duplicates_ignored"], "0");
    foot.assert_alive("lock engagement fallback");
    let (blank_hdr, blank_seen) = sess.wait_output_raw(
        epoch,
        &blank_pixels,
        T,
        "secure blank after engagement fallback",
    );
    assert_eq!(blank_hdr.epoch, epoch);
    assert_eq!(blank_hdr.pid, sess.worker_pid());
    assert_eq!(blank_seen, blank_pixels);

    // Complete the lock handshake on the software worker; input stays
    // lock-only and the terminal's paused frame never publishes unlocked.
    lock.get_lock_surface().expect("get lock surface");
    let configure = lock.wait_lock_configure(T).expect("configure");
    lock.ack_configure(configure.serial).expect("ack");
    lock.commit_lock_solid(LOCK_COL, 320, 240, T)
        .expect("lock commit");
    lock.wait_locked(T)
        .expect("locked after engagement fallback");
    let locked = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("lock_outputs_secure_verified")
                    .is_some_and(|v| v == "1")
                && s.get("keyboard_focus") == s.get("lock_surface_keys")
        },
        T,
        "locked after engagement fallback",
    );
    sess.wait_output_raw(epoch, &lock_pixels, T, "secure lock frame after fallback");
    let lock_keys = locked["lock_surface_keys"].clone();
    assert_eq!(locked["keyboard_focus"], lock_keys);
    assert_fallback_status(&locked, "consecutive_failures", 4, epoch);
    assert_connection_retained(&locked, "2", &connections_with_lock);
    let keys_before = lock.key_events().len();
    synth_key(&sess, KEY_Z);
    lock.wait_key_count(keys_before + 2, T)
        .expect("lock key after engagement fallback");
    thread::sleep(Duration::from_millis(40));
    assert_eq!(foot.proof_lines(), vec!["abc".to_string()]);
    let (samples, invalid, forbidden) = monitor.stop();
    assert!(samples > 0);
    assert!(
        forbidden.is_empty(),
        "unlocked/new-epoch frame leaked during lock engagement fallback: {forbidden:?} (invalid={invalid})"
    );

    // Unlock restores the ordinary terminal scene and focus; the paused frame's
    // input ("x") was accepted into the shell line so typing e+Return yields
    // "xe" over the same connection/process.
    lock.unlock_and_destroy()
        .expect("unlock after engagement fallback");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked after engagement fallback",
    );
    let unlocked = wait_quiet(&sess, "post-engagement-unlock quiet");
    assert_eq!(unlocked["keyboard_focus"], focus);
    assert_eq!(unlocked["lock_surfaces"], "0");
    assert_eq!(unlocked["lock_content_layers"], "0");
    assert_connection_retained(&unlocked, "2", &connections_with_lock);
    foot.assert_alive("unlocked after engagement fallback");
    type_line(&sess, &[KEY_E]);
    wait_proof_lines(&foot.proof, &["abc", "xe"], STEP_BOUND);
    thread::sleep(Duration::from_millis(100));
    let (restored_hdr, restored_pixels) = wait_stable_output(
        &sess,
        epoch,
        STEP_BOUND,
        |hdr, p| {
            hdr.seq > 0
                && p != lock_pixels.as_slice()
                && p != blank_pixels.as_slice()
                && p != ordinary_before.as_slice()
                && non_background_count(p, &expected_empty_output()) > 100
        },
        "ordinary restored after engagement fallback",
    );
    assert!(restored_hdr.epoch >= epoch);
    assert_eq!(restored_hdr.pid, sess.worker_pid());
    assert_ne!(fnv1a64(&restored_pixels), ordinary_hash);
    assert_ne!(restored_pixels, lock_pixels);
    assert_eq!(sess.status()["stale_rejected"], "0");
    assert_eq!(sess.status()["duplicates_ignored"], "0");
    assert_foot_log_clean(&foot);
    let journal = ctl_ok(&sess, "journal");
    assert_eq!(
        journal.matches("presenter_fallback").count(),
        1,
        "fallback must transition exactly once: {journal}"
    );

    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(120),
        "lock engagement fallback court exceeded bound: {elapsed:?}"
    );
    write_artifact(
        "lock-engagement-fallback",
        &format!(
            "scenario=lock-engagement-failure-fallback-fail-closed-converge\n\
             backend=llvmpipe-software-GL -> software-shm fallback\n\
             terminal=foot version={foot_version} pid={terminal_pid}\n\
             connections={connections_with_lock} accepted=2 unchanged=true\n\
             paused_epoch={epoch1} fallback_epoch={epoch} streak_failures=3 preferred_failures=4 transitions=1\n\
             engaging_lock_phase=engaging secured_blank=true lock_surfaces=0\n\
             locked_after_fallback=true lock_pixels_hash={:016x}\n\
             monitor_samples={samples} invalid={invalid} forbidden=0\n\
             unlock_restored_ordinary=true restored_hash={:#018x} proof={:?}\n\
             elapsed_ms={}\n\
             result=PASS",
            fnv1a64(&lock_pixels),
            fnv1a64(&restored_pixels),
            foot.proof_lines(),
            elapsed.as_millis()
        ),
    );

    let worker_pid = sess.worker_pid();
    let authority_pid = sess.pid;
    drop(lock);
    foot.terminate();
    sess.quit();
    wait_proc_gone(terminal_pid, STEP_BOUND).expect("foot reaped");
    wait_proc_gone(worker_pid, STEP_BOUND).expect("worker reaped");
    wait_proc_gone(authority_pid, STEP_BOUND).expect("authority reaped");
}

// ---------------------------------------------------------------------------
// Scenario 7: bounded failure-rate budget triggers fallback across repeated
// successful restore -> crash-on-client-activity cycles (anti-flapping).
// ---------------------------------------------------------------------------

#[ignore = "run via ./lab/run fallback-court (requires accelerated-gl, lab-hooks)"]
#[test]
fn fallback_court_failure_rate_budget_triggers_across_successful_restorations() {
    let started = Instant::now();
    let mut sess = SessionProc::launch_gl(2000, 3000, None);
    let initial = sess.wait_epoch_running(1, T);
    assert_no_fallback_yet(&initial);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("client connect");
    client.commit_frame(1, T).expect("frame 1");
    sess.wait_output(1, 1, T);
    let connected = sess.status();
    assert_eq!(connected["accepted_connections"], "1");
    let accepted = connected["accepted_connections"].clone();
    let ids = connected["active_connection_ids"].clone();

    // Five crash -> verified-restoration cycles within the 60 s window. Each
    // crash is separated by a successful accelerated restoration and client
    // commit activity, so the consecutive streak never reaches 3; only the
    // bounded failure-rate budget must trigger fallback on failure 5.
    for cycle in 1..=5u64 {
        let epoch = cycle + 1;
        sess.kill_worker(Signal::KILL);
        let status = sess.wait_epoch_running(epoch, T);
        assert_connection_retained(&status, &accepted, &ids);
        if cycle < 5 {
            assert_eq!(status["worker_presenter"], "accelerated");
            assert_eq!(status["fallback_used"], "0");
            assert_eq!(status["presenter_failures"], cycle.to_string());
            assert_eq!(status["presenter_failures_in_window"], cycle.to_string());
        } else {
            assert_eq!(status["worker_presenter"], "software");
            assert_eq!(status["fallback_used"], "1");
            assert_eq!(status["fallback_reason"], "failure_rate");
            assert_eq!(status["presenter_failures"], "5");
            assert_eq!(status["presenter_failures_in_window"], "5");
            assert_eq!(status["presenter_failure_window_ms"], "60000");
            assert_eq!(status["presenter_failure_budget"], "5");
            assert_eq!(status["presenter_transitions"], "1");
            assert_eq!(status["fallback_epoch"], epoch.to_string());
            assert!(status["fallback_spawns"].parse::<u64>().unwrap() >= 1);
        }
        // Client activity after each restoration succeeds on the same
        // connection; the buffer release proves the restored epoch presented.
        client
            .commit_frame(cycle as u32 + 1, T)
            .expect("client activity after restoration");
        sess.wait_output(epoch, cycle as u32 + 1, T);
        let status = sess.status();
        assert_connection_retained(&status, &accepted, &ids);
    }
    let journal = ctl_ok(&sess, "journal");
    assert_eq!(
        journal.matches("presenter_fallback").count(),
        1,
        "failure-rate fallback must transition exactly once: {journal}"
    );
    assert_eq!(journal.matches("kind=presenter_fallback").count(), 1);
    assert!(journal.contains("worker_failed"));
    assert!(journal.contains("restoration_completed"));

    // No flapping: further software failures stay on software and never
    // increment preferred-presenter failures or transitions.
    sess.kill_worker(Signal::KILL);
    let status = sess.wait_epoch_running(7, T);
    assert_connection_retained(&status, &accepted, &ids);
    assert_eq!(status["worker_presenter"], "software");
    assert_eq!(status["fallback_used"], "1");
    assert_eq!(status["fallback_reason"], "failure_rate");
    assert_eq!(status["presenter_transitions"], "1");
    assert_eq!(status["presenter_failures"], "5");
    client
        .commit_frame(7, T)
        .expect("frame 7 after software kill");
    sess.wait_output(7, 7, T);
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(90),
        "failure-rate fallback court exceeded bound: {elapsed:?}"
    );
    write_artifact(
        "failure-rate-budget",
        &format!(
            "scenario=repeated-restore-crash-cycles-failure-rate-fallback\n\
             backend=llvmpipe-software-GL -> software-shm fallback\n\
             cycles=5 successes_between=4 streak_failures=1\n\
             failures_in_window=5 window_ms=60000 budget=5\n\
             fallback_reason=failure_rate fallback_epoch=6 transitions=1\n\
             connections={accepted} active_ids={ids} unchanged=true\n\
             post_fallback_software_kill=no-flap preferred_failures=5\n\
             elapsed_ms={}\n\
             result=PASS",
            elapsed.as_millis()
        ),
    );
    sess.quit();
}
