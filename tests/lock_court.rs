//! Executable M1.4 fail-closed session-lock court: real unmodified foot
//! terminal and waybar panel as ordinary apps behind a deterministic lock
//! client, lock-client process SIGKILL, worker kills at acquisition/locked/
//! unlock/client-loss, stale/duplicate completions, saturation/backpressure and
//! exact pixel restoration.
//!
//! These tests are `#[ignore]` in the default suite because they execute real
//! applications and the feature-gated `pikes lock-client` fixture process; run
//! them with `./lab/run lock-court` (offline, bounded, pinned image).

mod common;

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use common::{
    expected_output, expected_solid_scene, parse_layer_layout, parse_usable_area, parse_wm_layout,
    wait_until, FixtureClient, LockFixtureClient, SessionProc, SolidLayer, SolidPipelinedClient,
};
use pikes::core::theme::{parse_omarchy_colors, rgb_to_xrgb_bytes};
use pikes::core::{OUTPUT_HEIGHT, OUTPUT_WIDTH};
use pikes::output::read_frame;
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const STEP_BOUND: Duration = Duration::from_secs(20);
const THEME_PATH: &str = "/usr/share/omarchy/themes/tokyo-night/colors.toml";

const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];
const LOCK_COL2: [u8; 4] = [0x65, 0x43, 0x21, 0xFF];
const LOCK_COL3: [u8; 4] = [0xAA, 0xBB, 0xCC, 0xFF];
const SECURE_BLANK: [u8; 4] = [0x00, 0x00, 0x00, 0xFF];

const SAT_COL0: [u8; 4] = [0x31, 0x32, 0x33, 0xFF];
const SAT_COL1: [u8; 4] = [0x41, 0x42, 0x43, 0xFF];

const KEY_A: u32 = 30;
const KEY_B: u32 = 48;
const KEY_G: u32 = 34;
const KEY_H: u32 = 35;
const KEY_Z: u32 = 44;
const KEY_RETURN: u32 = 28;
const BTN_LEFT: u32 = 272;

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

fn sat_scene(color: [u8; 4]) -> Vec<u8> {
    expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 160,
        tile_h: 120,
        src_w: 160,
        src_h: 120,
        color,
    }])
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
    let release = ctl_ok(sess, &format!("synthetic-key {keycode} released"));
    assert!(
        press.contains("applied") || press.contains("consumed") || press.contains("no-focus"),
        "key press {keycode} unexpected: {press}"
    );
    assert!(
        release.contains("applied") || release.contains("consumed") || release.contains("no-focus"),
        "key release {keycode} unexpected: {release}"
    );
    press
}

fn synth_line(sess: &SessionProc, keys: &[u32]) {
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

fn write_artifact(name: &str, summary: &str) {
    for line in summary.lines() {
        println!("lock-court: {line}");
    }
    if let Some(dir) = std::env::var_os("PIKES_ARTIFACT_DIR") {
        let dir = PathBuf::from(dir);
        fs::create_dir_all(&dir).expect("create artifact dir");
        let path = dir.join(format!("lock-court-{name}.txt"));
        fs::write(&path, summary).expect("write lock court artifact");
        println!("lock-court artifact: {}", path.display());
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

struct Metrics {
    fd_baseline: usize,
    fd_max: usize,
    rss_baseline: u64,
    rss_max: u64,
}

impl Metrics {
    fn new(sess: &SessionProc) -> Self {
        let fd = sess.fd_count();
        let rss = sess.rss_kib();
        Self {
            fd_baseline: fd,
            fd_max: fd,
            rss_baseline: rss,
            rss_max: rss,
        }
    }

    fn sample(&mut self, sess: &SessionProc) {
        self.fd_max = self.fd_max.max(sess.fd_count());
        self.rss_max = self.rss_max.max(sess.rss_kib());
    }
}

struct OutputMonitor {
    stop: Arc<AtomicBool>,
    state: Arc<Mutex<MonitorState>>,
    handle: Option<thread::JoinHandle<()>>,
}

#[derive(Default)]
struct MonitorState {
    samples: u64,
    invalid: u64,
    forbidden: Vec<String>,
}

impl OutputMonitor {
    fn start(output_path: &Path, allowed: Vec<Vec<u8>>) -> Self {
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
                        if !allowed
                            .iter()
                            .any(|allowed_pixels| allowed_pixels == &pixels)
                            && st.forbidden.len() < 16
                        {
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

struct ThemeExpect {
    bg: [u8; 4],
    accent: [u8; 4],
    fg: [u8; 4],
}

fn load_theme(path: &Path) -> ThemeExpect {
    let text = fs::read_to_string(path).expect("read pinned Omarchy theme");
    let colors = parse_omarchy_colors(&text).expect("parse pinned Omarchy theme");
    ThemeExpect {
        bg: rgb_to_xrgb_bytes(colors.background),
        accent: rgb_to_xrgb_bytes(colors.accent),
        fg: rgb_to_xrgb_bytes(colors.foreground),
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

fn spawn_panel(sess: &SessionProc, theme_path: &Path) -> AppProc {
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
        .arg("24")
        .status()
        .expect("run theme_panel_config.sh");
    assert!(status.success(), "theme panel config adapter failed");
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

struct TermProc {
    child: Child,
    pid: u32,
    proof: PathBuf,
    log_path: PathBuf,
    out_path: PathBuf,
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
        let mut text = fs::read_to_string(&self.log_path).unwrap_or_default();
        text.push_str(&fs::read_to_string(&self.out_path).unwrap_or_default());
        text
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
        out_path,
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

fn wait_panel_and_terminal(sess: &SessionProc, theme: &ThemeExpect) -> (String, String, Vec<u8>) {
    let deadline = Instant::now() + STEP_BOUND;
    let (status, panel_key) = loop {
        let st = sess.status();
        let layers = parse_layer_layout(&st).unwrap();
        if let Some(entry) = layers.iter().find(|entry| {
            entry.layer == 2
                && entry.req_h == 24
                && entry.exclusive_zone == 24
                && entry.width == 320
                && entry.height == 24
                && entry.namespace_len == 6
                && entry.mapped
                && entry.configured
        }) {
            break (st, entry.key());
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for real panel map: {st:?}"
        );
        thread::sleep(Duration::from_millis(3));
    };
    assert_eq!(status["usable_area"], "0,24,320,216");
    let deadline = Instant::now() + STEP_BOUND;
    let (status, layout) = loop {
        let st = sess.status();
        let layout = parse_wm_layout(&st).unwrap();
        if layout.len() == 1
            && layout[0].visible
            && layout[0].x == 0
            && layout[0].y == 24
            && layout[0].tile_w == 320
            && layout[0].tile_h == 216
            && layout[0].configured_active
            && layout[0].focused
        {
            break (st, layout[0].clone());
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for real terminal tile: {st:?}"
        );
        thread::sleep(Duration::from_millis(3));
    };
    let foot_key = layout.key();
    assert_eq!(status["keyboard_focus"], foot_key);
    assert_eq!(status["wm_focus"], foot_key);
    assert_eq!(parse_usable_area(&status).unwrap(), (0, 24, 320, 216));
    let deadline = Instant::now() + STEP_BOUND;
    let mut stable: Option<Vec<u8>> = None;
    let pixels = loop {
        let quiet = sess.status();
        let is_quiet = quiet.get("phase").is_some_and(|v| v == "running")
            && quiet.get("restoring").is_some_and(|v| v == "0")
            && quiet.get("in_flight").is_some_and(|v| v == "0")
            && quiet.get("pending_callbacks").is_some_and(|v| v == "0");
        if is_quiet {
            if let Some((_, pixels)) = sess.read_output() {
                let panel_ok = region_all(&pixels, 100, 220, 0, 24, theme.bg)
                    && count_color(&pixels, 0, 80, 0, 24, theme.accent) >= 200
                    && count_color(&pixels, 250, 320, 0, 24, theme.fg) >= 200;
                let term_ok = count_color(&pixels, 0, 320, 24, 240, theme.bg) < 40_000;
                if panel_ok && term_ok {
                    if stable.as_ref() == Some(&pixels) {
                        break pixels;
                    }
                    stable = Some(pixels);
                } else {
                    stable = None;
                }
            } else {
                stable = None;
            }
        } else {
            stable = None;
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for panel+terminal pixels"
        );
        thread::sleep(Duration::from_millis(5));
    };
    (panel_key, foot_key, pixels)
}

#[ignore = "run via ./lab/run lock-court (requires foot/waybar and the lock-fixture binary)"]
#[test]
fn lock_court_real_panel_terminal_lock_input_and_unlock_restore() {
    let started = Instant::now();
    let theme_path = Path::new(THEME_PATH);
    assert!(theme_path.exists(), "pinned theme file missing");
    let theme = load_theme(theme_path);
    let mut sess = SessionProc::launch_wm_with_theme(theme_path);
    sess.wait_epoch_running(1, T);

    let mut panel = spawn_panel(&sess, theme_path);
    let mut term = spawn_terminal(&sess, "term");
    let (panel_key, foot_key, initial_pixels) = wait_panel_and_terminal(&sess, &theme);
    assert_panel_pixels(&initial_pixels, &theme, "initial panel+terminal");
    panel.assert_alive("initial map");
    term.assert_alive("initial map");
    assert_eq!(sess.status()["accepted_connections"], "2");
    let connections = sess.status()["active_connection_ids"].clone();
    assert_eq!(connections, "1,2");
    let panel_pid = panel.pid;
    let foot_pid = term.pid;

    // Real terminal input reaches the PTY before locking.
    synth_line(&sess, &[KEY_A, KEY_B]);
    wait_proof_lines(&term.proof, &["ab"], STEP_BOUND);
    wait_quiet(&sess, "pre-lock quiet");
    thread::sleep(Duration::from_millis(40));
    let (before_hdr, before_lock_pixels) = sess.read_output().expect("pre-lock output");
    assert_panel_pixels(&before_lock_pixels, &theme, "pre-lock with terminal output");
    let before_hash = fnv1a64(&before_lock_pixels);
    assert_panel_alive(&mut panel, "pre-lock");
    term.assert_alive("pre-lock");

    ctl_ok(&sess, "synthetic-pointer-move 160 150");
    wait_quiet(&sess, "pointer over terminal");
    let mut metrics = Metrics::new(&sess);
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock client");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked");
    let lock_expected = full_scene(LOCK_COL);
    sess.wait_output_raw(1, &lock_expected, T, "exact lock frame");
    let st = sess.wait_status(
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
    let connections_with_lock = format!("{connections},3");
    assert_ne!(st["keyboard_focus"], foot_key);
    assert_eq!(st["accepted_connections"], "3");
    assert_eq!(st["active_connection_ids"], connections_with_lock);
    assert_eq!(parse_layer_layout(&st).unwrap().len(), 1);
    assert_eq!(parse_wm_layout(&st).unwrap().len(), 1);
    assert_eq!(st["usable_area"], "0,24,320,216");
    let lock_keys = st["lock_surface_keys"].clone();
    assert_eq!(st["pointer_focus"], lock_keys);
    let (_, locked_pixels) = sess.read_output().expect("locked output");
    assert_eq!(locked_pixels, lock_expected);
    assert_eq!(count_color(&locked_pixels, 0, 320, 0, 24, theme.bg), 0);
    assert_eq!(count_color(&locked_pixels, 0, 320, 24, 240, theme.bg), 0);
    assert!(!region_all(&locked_pixels, 100, 220, 0, 24, theme.bg));

    // Authentication-style input reaches the lock client and never the PTY.
    synth_line(&sess, &[KEY_Z, KEY_Z]);
    ctl_ok(&sess, "synthetic-pointer-move 170 160");
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} pressed"),
    );
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} released"),
    );
    ctl_ok(&sess, "synthetic-pointer-axis 0 1.5");
    lock.wait_key_count(6, T).expect("lock key proof");
    lock.wait_pointer_enter_count(1, T)
        .expect("lock pointer enter proof");
    lock.wait_pointer_button_count(2, T)
        .expect("lock pointer button proof");
    lock.wait_pointer_axis_count(1, T)
        .expect("lock pointer axis proof");
    assert_eq!(
        lock.key_events()
            .iter()
            .map(|event| (event.key, event.state))
            .collect::<Vec<_>>(),
        vec![
            (KEY_Z, 1),
            (KEY_Z, 0),
            (KEY_Z, 1),
            (KEY_Z, 0),
            (KEY_RETURN, 1),
            (KEY_RETURN, 0)
        ]
    );
    thread::sleep(Duration::from_millis(40));
    assert_eq!(term.proof_lines(), vec!["ab".to_string()]);
    let (_, pixels) = sess.read_output().expect("output after lock input");
    assert_eq!(pixels, lock_expected);
    assert_panel_alive(&mut panel, "locked input isolation");
    term.assert_alive("locked input isolation");

    // Worker SIGKILL while locked restores the exact lock frame on a new epoch
    // with the same connections and lock focus.
    let epoch0 = sess.epoch();
    let pid0 = sess.worker_pid();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch0 + 1, T);
    sess.wait_output_raw(epoch0 + 1, &lock_expected, T, "recovered lock frame");
    let recovered = wait_quiet(&sess, "recovered lock quiet");
    assert_ne!(recovered["worker_pid"], pid0.to_string());
    assert_eq!(recovered["lock_phase"], "locked");
    assert_eq!(recovered["accepted_connections"], "3");
    assert_eq!(recovered["active_connection_ids"], connections_with_lock);
    assert_eq!(recovered["keyboard_focus"], lock_keys);
    metrics.sample(&sess);
    panel.assert_alive("worker recovery while locked");
    term.assert_alive("worker recovery while locked");

    // Valid unlock restores panel + tiled terminal byte-exactly and focus.
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked phase",
    );
    sess.wait_output_raw(
        epoch0 + 1,
        &before_lock_pixels,
        T,
        "byte-exact restored panel+terminal",
    );
    let restored = wait_quiet(&sess, "post-unlock quiet");
    assert_eq!(restored["accepted_connections"], "3");
    assert_eq!(restored["active_connection_ids"], connections_with_lock);
    assert_eq!(restored["keyboard_focus"], foot_key);
    assert_eq!(restored["wm_focus"], foot_key);
    assert_eq!(restored["usable_area"], "0,24,320,216");
    let restored_layers = parse_layer_layout(&restored).unwrap();
    assert_eq!(restored_layers.len(), 1);
    assert_eq!(restored_layers[0].key(), panel_key);
    assert!(restored_layers[0].mapped && restored_layers[0].configured);
    let (_, restored_pixels) = sess.read_output().expect("restored output");
    assert_eq!(restored_pixels, before_lock_pixels);
    assert_eq!(fnv1a64(&restored_pixels), before_hash);
    assert_ne!(before_hdr.seq, 0);

    // Same connection/PTY receives terminal input after unlock.
    synth_line(&sess, &[KEY_G, KEY_H]);
    wait_proof_lines(&term.proof, &["ab", "gh"], STEP_BOUND);
    assert_panel_pixels(
        &sess.read_output().expect("post-unlock terminal output").1,
        &theme,
        "post-unlock panel remains exact",
    );
    panel.assert_alive("post-unlock");
    term.assert_alive("post-unlock");
    assert_eq!(
        (panel.pid, term.pid),
        (panel_pid, foot_pid),
        "panel/terminal PIDs must not change"
    );
    assert_eq!(
        sess.status()["active_connection_ids"],
        connections_with_lock
    );
    metrics.sample(&sess);
    assert!(
        metrics.fd_max <= metrics.fd_baseline + 16,
        "fd bound {} -> {}",
        metrics.fd_baseline,
        metrics.fd_max
    );
    assert!(
        metrics.rss_max.saturating_sub(metrics.rss_baseline) <= 32 * 1024,
        "rss bound {} -> {} KiB",
        metrics.rss_baseline,
        metrics.rss_max
    );

    let worker_pid = sess.worker_pid();
    let authority_pid = sess.pid;
    drop(lock);
    panel.terminate();
    term.terminate();
    sess.quit();
    wait_proc_gone(panel_pid, STEP_BOUND).expect("panel gone");
    wait_proc_gone(foot_pid, STEP_BOUND).expect("terminal gone");
    wait_proc_gone(worker_pid, STEP_BOUND).expect("worker gone");
    wait_proc_gone(authority_pid, STEP_BOUND).expect("authority gone");
    let elapsed = started.elapsed();
    assert!(elapsed < Duration::from_secs(90), "elapsed {elapsed:?}");
    write_artifact(
        "real-panel-terminal",
        &format!(
            "scenario=real-panel-terminal-lock-input-unlock-restore\n\
             backend=software-shm-headless output=320x240 backend_scope=software-headless-only\n\
             panel=waybar pid={panel_pid} key={panel_key}\n\
             terminal=foot pid={foot_pid} key={foot_key} proof=ab,gh\n\
             lock_pixels_hash={:016x} before_lock_hash={:016x} restored_hash={:016x}\n\
             worker_kill_locked_epoch={}->{} pid={}->{}\n\
             lock_input_proof=keys=ZZ+Return buttons=2 axes=1 pointer_enter=1\n\
             pty_unchanged_while_locked=true connections={} unchanged=true\n\
             focus_restored=true panel_restored_exact=true terminal_input_after_unlock=true\n\
             fd_baseline={} fd_max={} rss_baseline_kib={} rss_max_kib={}\n\
             teardown=panel_gone,terminal_gone,worker_gone,authority_gone elapsed_ms={}\n\
             result=PASS",
            fnv1a64(&lock_expected),
            before_hash,
            fnv1a64(&restored_pixels),
            epoch0,
            epoch0 + 1,
            pid0,
            recovered["worker_pid"],
            connections_with_lock,
            metrics.fd_baseline,
            metrics.fd_max,
            metrics.rss_baseline,
            metrics.rss_max,
            elapsed.as_millis()
        ),
    );
}

fn assert_panel_pixels(pixels: &[u8], theme: &ThemeExpect, what: &str) {
    assert!(
        region_all(pixels, 100, 220, 0, 24, theme.bg),
        "panel background region mismatch ({what})"
    );
    assert!(
        count_color(pixels, 0, 80, 0, 24, theme.accent) >= 200,
        "panel accent region mismatch ({what})"
    );
    assert!(
        count_color(pixels, 250, 320, 0, 24, theme.fg) >= 200,
        "panel foreground region mismatch ({what})"
    );
}

fn assert_panel_alive(panel: &mut AppProc, context: &str) {
    panel.assert_alive(context);
    let log = panel.log_text();
    for fatal in [
        "Failed to acquire required resources",
        "does not support wlr-layer-shell",
        "Timed out waiting for initial .configure",
        "Protocol error",
    ] {
        assert!(
            !log.contains(fatal),
            "waybar log contains {fatal:?} during {context}: {log}"
        );
    }
}

fn lock_process_status(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

fn wait_lock_process_locked(path: &Path, child: &mut Child) {
    let deadline = Instant::now() + STEP_BOUND;
    loop {
        if lock_process_status(path)
            .lines()
            .any(|line| line == "locked")
        {
            return;
        }
        if let Ok(Some(status)) = child.try_wait() {
            panic!("lock-client process exited early: {status}");
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for lock-client process locked status: {:?}",
            lock_process_status(path)
        );
        thread::sleep(Duration::from_millis(5));
    }
}

#[ignore = "run via ./lab/run lock-court (requires the lock-fixture binary)"]
#[test]
fn lock_court_process_client_sigkill_loss_and_worker_recovery() {
    let started = Instant::now();
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut ordinary =
        FixtureClient::connect_with_seat(&sess.socket_path, 5).expect("ordinary seat client");
    ordinary.wait_seat_capabilities(T).expect("seat caps");
    ordinary.commit_frame(1, T).expect("ordinary frame 1");
    sess.wait_output(1, 1, T);
    ordinary
        .wait_keyboard_enter_count(1, T)
        .expect("ordinary enter");
    let connections = sess.status()["active_connection_ids"].clone();
    assert_eq!(connections, "1");
    let ordinary_keys_before = ordinary.key_events().len();
    ctl_ok(&sess, "synthetic-pointer-move 10 20");
    let _ = ordinary.pump(Duration::from_millis(20));

    let runtime = &sess.runtime_dir;
    let status_path = runtime.join("lock-client-status.txt");
    let input_proof = runtime.join("lock-client-input.txt");
    let lock_color_hex = "#112233";
    let lock_color = [0x33, 0x22, 0x11, 0xFF];
    let mut child = Command::new(env!("CARGO_BIN_EXE_pikes"))
        .arg("lock-client")
        .arg("--socket")
        .arg(&sess.lock_socket_path)
        .arg("--color")
        .arg(lock_color_hex)
        .arg("--status")
        .arg(&status_path)
        .arg("--input-proof")
        .arg(&input_proof)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn pikes lock-client fixture");
    let lock_pid = child.id();
    wait_lock_process_locked(&status_path, &mut child);
    let lock_expected = full_scene(lock_color);
    let lock_surface_epoch = sess.epoch();
    sess.wait_output_raw(1, &lock_expected, T, "process lock frame");
    let st = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("lock_outputs_secure_verified")
                    .is_some_and(|v| v == "1")
                && s.get("keyboard_focus") == s.get("lock_surface_keys")
        },
        T,
        "process lock confirmed",
    );
    assert_eq!(st["accepted_connections"], "2");
    assert_eq!(st["active_connection_ids"], "1,2");
    assert_eq!(st["lock_surfaces"], "1");
    let lock_keys = st["lock_surface_keys"].clone();
    assert_eq!(st["pointer_focus"], lock_keys);
    assert!(status_path.is_file());

    // Input proof from the real lock-client process while ordinary focus is out.
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} pressed"));
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} released"));
    ctl_ok(&sess, "synthetic-pointer-move 80 60");
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} pressed"),
    );
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} released"),
    );
    wait_until(
        || {
            let text = lock_process_status(&input_proof);
            text.contains("key 30 1")
                && text.contains("key 30 0")
                && text.contains("button 272 1")
                && text.contains("button 272 0")
                && text.contains("pointer-enter")
        },
        T,
        "lock-client process input proof",
    )
    .expect("lock client input proof");
    ordinary
        .pump(Duration::from_millis(40))
        .expect("ordinary pump");
    assert_eq!(ordinary.key_events().len(), ordinary_keys_before);
    assert_eq!(ordinary.pointer_buttons().len(), 0);
    let (_, pixels) = sess.read_output().expect("locked output");
    assert_eq!(pixels, lock_expected);

    // Monitor every published frame from here through client loss and worker
    // recovery: only the locked frame (or secure blank) is ever allowed.
    let monitor = OutputMonitor::start(
        &sess.output_path,
        vec![lock_expected.clone(), full_scene(SECURE_BLANK)],
    );
    thread::sleep(Duration::from_millis(5));

    // SIGKILL the lock-client process: the authority must stay locked.
    child.kill().expect("SIGKILL lock-client process");
    let exit = child.wait().expect("reap lock-client");
    assert!(!exit.success(), "lock-client must be killed: {exit:?}");
    wait_proc_gone(lock_pid, STEP_BOUND).expect("lock-client process gone");
    let lost = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "lost")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("lock_owner").is_some_and(|v| v == "-")
                && s.get("lock_retain_on_loss").is_some_and(|v| v == "1")
                && s.get("lock_surfaces").is_some_and(|v| v == "0")
                && s.get("lock_content_layers").is_some_and(|v| v == "1")
        },
        T,
        "lock lost after process SIGKILL",
    );
    assert_eq!(lost["keyboard_focus"], "-");
    assert_eq!(lost["pointer_focus"], "-");
    sess.wait_output_raw(lock_surface_epoch, &lock_expected, T, "retained lock frame");

    // Second lock rejected with finished; ordinary input blocked.
    let mut second =
        LockFixtureClient::connect(&sess.lock_socket_path, false).expect("second lock");
    second.request_lock().expect("second lock request");
    second.wait_finished(T).expect("second lock finished");
    assert_eq!(second.lock_locked_count(), 0);
    drop(second);
    sess.wait_status(
        |s| {
            s.get("active_connection_ids").is_some_and(|v| v == "1")
                && s.get("lock_phase").is_some_and(|v| v == "lost")
        },
        T,
        "second lock connection closed",
    );
    let press = ctl_ok(&sess, &format!("synthetic-key {KEY_A} pressed"));
    assert!(press.contains("no-focus"), "input after loss: {press}");
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} released"));
    ordinary
        .pump(Duration::from_millis(40))
        .expect("ordinary pump");
    assert_eq!(ordinary.key_events().len(), ordinary_keys_before);
    assert_eq!(sess.status()["keys_down"], "0");
    let (_, pixels) = sess.read_output().expect("lost output");
    assert_eq!(pixels, lock_expected);

    // Worker SIGKILL during client-loss restores the retained lock scene on a
    // replacement epoch; no replacement client connections appear.
    let mut metrics = Metrics::new(&sess);
    let epoch0 = sess.epoch();
    let pid0 = sess.worker_pid();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch0 + 1, T);
    sess.wait_output_raw(epoch0 + 1, &lock_expected, T, "recovered lost lock");
    let recovered = wait_quiet(&sess, "recovered lost lock quiet");
    assert_ne!(recovered["worker_pid"], pid0.to_string());
    assert_eq!(recovered["lock_phase"], "lost");
    assert_eq!(recovered["locked"], "1");
    assert_eq!(recovered["active_connections"], "1");
    assert_eq!(recovered["accepted_connections"], "3");
    assert_eq!(recovered["active_connection_ids"], "1");
    assert_eq!(recovered["stale_rejected"], "0");
    assert_eq!(recovered["duplicates_ignored"], "0");
    metrics.sample(&sess);
    assert!(metrics.fd_max <= metrics.fd_baseline + 16);
    assert!(metrics.rss_max.saturating_sub(metrics.rss_baseline) <= 32 * 1024);

    // Hidden ordinary commits complete legally but never publish while lost.
    ordinary.commit_frame(2, T).expect("hidden ordinary commit");
    wait_quiet(&sess, "hidden commit after loss");
    let (_, pixels) = sess.read_output().expect("lost output after hidden commit");
    assert_eq!(pixels, lock_expected);
    metrics.sample(&sess);
    assert!(epoch0 + 1 >= lock_surface_epoch);

    let (samples, invalid, forbidden) = monitor.stop();
    assert!(samples > 0, "output monitor observed no frames");
    assert!(
        forbidden.is_empty(),
        "unlocked content published while locked/lost: {forbidden:?} (samples={samples}, invalid={invalid})"
    );

    let worker_pid = sess.worker_pid();
    let authority_pid = sess.pid;
    let input_text = lock_process_status(&input_proof);
    sess.quit();
    wait_proc_gone(worker_pid, STEP_BOUND).expect("worker gone");
    wait_proc_gone(authority_pid, STEP_BOUND).expect("authority gone");
    let elapsed = started.elapsed();
    assert!(elapsed < Duration::from_secs(90), "elapsed {elapsed:?}");
    write_artifact(
        "process-client-loss",
        &format!(
            "scenario=lock-client-process-sigkill-loss-worker-recovery\n\
             backend=software-shm-headless output=320x240 backend_scope=software-headless-only\n\
             lock_client=process pid={lock_pid} exit={exit} killed_by_sigkill=true\n\
             input_proof_lines={} ordinary_input_blocked=true focus_cleared=true\n\
             lost_state=lock_phase=lost locked=1 owner=- retain=1 content_layers=1 surfaces=0\n\
             second_lock=finished locked_count=0 connections_after=1 accepted=3 unchanged_during_worker_kill=true\n\
             worker_kill_lost_epoch={}->{} pid={}->{}\n\
             output_monitor_samples={} invalid={} forbidden=0\n\
             lock_pixels_hash={:016x}\n\
             fd_baseline={} fd_max={} rss_baseline_kib={} rss_max_kib={}\n\
             teardown=worker_gone,authority_gone elapsed_ms={}\n\
             result=PASS",
            input_text.lines().count(),
            epoch0,
            epoch0 + 1,
            pid0,
            recovered["worker_pid"],
            samples,
            invalid,
            fnv1a64(&lock_expected),
            metrics.fd_baseline,
            metrics.fd_max,
            metrics.rss_baseline,
            metrics.rss_max,
            elapsed.as_millis()
        ),
    );
}

#[ignore = "run via ./lab/run lock-court (requires the lock-fixture binary)"]
#[test]
fn lock_court_worker_recovery_matrix_stale_duplicate_unlock_and_saturation() {
    let started = Instant::now();
    let mut summary = String::new();
    summary
        .push_str("scenario=worker-recovery-matrix+stale+duplicate+unlock-transition+saturation\n");
    summary.push_str(
        "backend=software-shm-headless output=320x240 backend_scope=software-headless-only\n",
    );

    // Part 1: paused old unlocked epoch fenced by lock acquisition; forbidden
    // ordinary frame 2 must never be published while engaging/locked.
    {
        let mut sess = SessionProc::launch(1000, 3000, None);
        sess.wait_epoch_running(1, T);
        let mut ordinary = FixtureClient::connect(&sess.socket_path).expect("ordinary");
        ordinary.commit_frame(1, T).expect("frame 1");
        sess.wait_output(1, 1, T);
        let ids = sess.status()["active_connection_ids"].clone();
        let epoch0 = sess.epoch();
        sess.arm_fault("after_import_pause");
        sess.kill_worker(Signal::KILL);
        sess.wait_epoch_running(epoch0 + 1, T);
        sess.wait_output(epoch0 + 1, 1, T);
        let seq2 = ordinary.begin_frame(2).expect("frame 2 begin");
        let marker = sess.wait_fault_marker(T);
        assert!(marker.exists());
        sess.wait_status(
            |s| {
                s.get("in_flight").is_some_and(|v| v == "1")
                    && s.get("pending_callbacks").is_some_and(|v| v == "1")
            },
            T,
            "frame 2 in flight in paused unlocked epoch",
        );
        let monitor = OutputMonitor::start(
            &sess.output_path,
            vec![
                expected_output(1),
                full_scene(SECURE_BLANK),
                full_scene(LOCK_COL),
            ],
        );
        thread::sleep(Duration::from_millis(3));
        let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock");
        lock.request_lock().expect("request lock");
        sess.wait_status(
            |s| {
                s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= epoch0 + 2)
                    && s.get("lock_phase").is_some_and(|v| v == "engaging")
            },
            T,
            "fenced lock acquisition",
        );
        sess.wait_output_raw(
            epoch0 + 2,
            &full_scene(SECURE_BLANK),
            T,
            "secure blank fence",
        );
        lock.get_lock_surface().expect("lock surface");
        let configure = lock.wait_lock_configure(T).expect("configure");
        lock.ack_configure(configure.serial).expect("ack");
        lock.commit_lock_solid(LOCK_COL, 320, 240, T)
            .expect("lock commit");
        lock.wait_locked(T).expect("locked");
        sess.wait_output_raw(epoch0 + 2, &full_scene(LOCK_COL), T, "locked after fence");
        ordinary.wait_callback(seq2, T).expect("frame 2 callback");
        ordinary
            .wait_released(seq2 + 1, T)
            .expect("frame 2 release");
        wait_quiet(&sess, "acquire fence quiet");
        let (samples, invalid, forbidden) = monitor.stop();
        assert!(samples > 0, "acquisition monitor observed nothing");
        assert!(
            forbidden.is_empty(),
            "ordinary frame 2 leaked during lock acquisition: {forbidden:?} invalid={invalid}"
        );

        // Stale-epoch completion while locked.
        let epoch1 = sess.epoch();
        sess.arm_fault("before_completion_stale_epoch");
        sess.kill_worker(Signal::KILL);
        sess.wait_epoch_running(epoch1 + 1, T);
        sess.wait_output_raw(epoch1 + 1, &full_scene(LOCK_COL), T, "restored lock");
        let stale_before = sess.val_u64("stale_rejected");
        let (seq, released) = lock
            .begin_lock_solid(LOCK_COL2, 320, 240)
            .expect("lock2 begin");
        let marker = sess.wait_fault_marker(T);
        release_marker(&marker);
        lock.wait_callback_and_release(seq, released, T)
            .expect("lock2 completion");
        sess.wait_status(
            |s| {
                s.get("stale_rejected")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > stale_before)
            },
            T,
            "stale epoch rejected",
        );
        sess.wait_output_raw(epoch1 + 1, &full_scene(LOCK_COL2), T, "lock color 2");
        let stale_count = sess.val_u64("stale_rejected");

        // Duplicate completion while locked.
        let epoch2 = sess.epoch();
        sess.arm_fault("before_completion_duplicate");
        sess.kill_worker(Signal::KILL);
        sess.wait_epoch_running(epoch2 + 1, T);
        sess.wait_output_raw(epoch2 + 1, &full_scene(LOCK_COL2), T, "restored lock2");
        let dup_before = sess.val_u64("duplicates_ignored");
        let (seq3, released3) = lock
            .begin_lock_solid(LOCK_COL3, 320, 240)
            .expect("lock3 begin");
        let marker = sess.wait_fault_marker(T);
        release_marker(&marker);
        lock.wait_callback_and_release(seq3, released3, T)
            .expect("lock3 completion");
        sess.wait_status(
            |s| {
                s.get("duplicates_ignored")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > dup_before)
            },
            T,
            "duplicate completion ignored",
        );
        lock.pump(Duration::from_millis(40)).expect("lock pump");
        assert_eq!(lock.callback_count(seq3), 1);
        sess.wait_output_raw(epoch2 + 1, &full_scene(LOCK_COL3), T, "lock color 3");
        let dup_count = sess.val_u64("duplicates_ignored");
        assert_eq!(sess.status()["lock_phase"], "locked");
        assert_eq!(lock.lock_locked_count(), 1);

        // Worker SIGKILL during an authorized unlock transition: pause after
        // import of the unlocked scene, kill, then verify exact recovery to
        // the retained ordinary frame with no lock residue.
        let epoch3 = sess.epoch();
        sess.arm_fault("after_import_pause");
        sess.kill_worker(Signal::KILL);
        sess.wait_epoch_running(epoch3 + 1, T);
        sess.wait_output_raw(epoch3 + 1, &full_scene(LOCK_COL3), T, "restored lock3");
        let monitor = OutputMonitor::start(
            &sess.output_path,
            vec![
                full_scene(LOCK_COL3),
                expected_output(2),
                full_scene(SECURE_BLANK),
            ],
        );
        lock.unlock_and_destroy().expect("unlock");
        sess.wait_status(
            |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
            T,
            "unlock transition phase",
        );
        let marker = sess.wait_fault_marker(T);
        assert!(marker.exists(), "unlock after_import_pause marker missing");
        let (_, still_lock) = sess.read_output().expect("paused unlock output");
        assert_eq!(still_lock, full_scene(LOCK_COL3));
        let epoch4 = sess.epoch();
        sess.kill_worker(Signal::KILL);
        sess.wait_epoch_running(epoch4 + 1, T);
        sess.wait_output_raw(
            epoch4 + 1,
            &expected_output(2),
            T,
            "restored ordinary frame",
        );
        let st = wait_quiet(&sess, "unlock transition recovery quiet");
        let expected_connections = format!("{ids},2");
        assert_eq!(st["accepted_connections"], "2");
        assert_eq!(st["active_connection_ids"], expected_connections);
        assert_eq!(st["lock_phase"], "unlocked");
        assert_eq!(st["lock_surfaces"], "0");
        assert_eq!(st["lock_content_layers"], "0");
        let (samples, invalid, forbidden) = monitor.stop();
        assert!(samples > 0);
        assert!(
            forbidden.is_empty(),
            "unlock transition published partial frame: {forbidden:?} invalid={invalid}"
        );
        let worker_ok = st["phase"] == "running";
        assert!(worker_ok);
        summary.push_str(&format!(
            "acquire_fence=epoch={}->{} blank_then_lock=true frame2_never_published=true\n\
             stale_completion=count={} lock_state=locked\n\
             duplicate_completion=count={} callback_once=true lock_state=locked\n\
             unlock_transition_kill=epoch={}->{} paused_lock_then_restored_ordinary=true connections={} unchanged=true\n",
            epoch0, epoch0 + 2, stale_count, dup_count, epoch3, epoch4 + 1, expected_connections
        ));
        sess.quit();
    }

    // Part 2: saturation/backpressure under recv_pause: 64 in-flight ordinary
    // frames coalesce; lock acquisition fences the paused epoch, never leaks a
    // saturated ordinary frame, and unlock converges to the retained latest.
    {
        let mut sess = SessionProc::launch(1000, 3000, None);
        sess.wait_epoch_running(1, T);
        let mut sat = SolidPipelinedClient::connect(&sess.socket_path, 160, 120, 8)
            .expect("saturation client");
        sat.submit_solid(SAT_COL0).expect("initial submit");
        wait_until(
            || {
                let _ = sat.pump(Duration::from_millis(2));
                sat.processed_callbacks() >= 1
            },
            T,
            "initial saturated client callback",
        )
        .expect("initial callback");
        sess.wait_output_raw(1, &sat_scene(SAT_COL0), T, "initial solid scene");
        wait_quiet(&sess, "pre-saturation quiet");

        let epoch0 = sess.epoch();
        sess.arm_fault("recv_pause");
        sess.kill_worker(Signal::KILL);
        sess.wait_epoch_running(epoch0 + 1, T);
        sess.wait_output_raw(epoch0 + 1, &sat_scene(SAT_COL0), T, "restored initial");
        wait_quiet(&sess, "restored pre-saturation quiet");
        let ids_before = sess.status()["active_connection_ids"].clone();
        let expected_connections = format!("{ids_before},2");
        let mut metrics = Metrics::new(&sess);
        let releases_before = sat.release_total();
        let mut submitted = 0usize;
        let attempts = 80usize;
        let deadline = Instant::now() + T;
        let mut marker_seen = false;
        while submitted < attempts {
            sat.dispatch_pending_and_absorb()
                .expect("saturation absorb");
            while sat.has_free_buffer() && submitted < attempts {
                sat.submit_solid(SAT_COL1).expect("saturation submit");
                submitted += 1;
                if submitted == 1 && !marker_seen {
                    let marker = sess.wait_fault_marker(T);
                    assert!(marker.exists(), "recv_pause marker missing");
                    marker_seen = true;
                }
            }
            if submitted < attempts {
                assert!(Instant::now() < deadline, "timeout submitting saturation");
                sat.pump(Duration::from_millis(2)).expect("saturation pump");
            }
        }
        let saturated = {
            let deadline = Instant::now() + T;
            loop {
                sat.dispatch_pending_and_absorb().expect("saturation drain");
                let st = sess.status();
                let released = sat.release_total().saturating_sub(releases_before);
                let rejected = st["rejected_commits"].parse::<u64>().unwrap();
                if released == attempts as u64
                    && rejected >= (attempts - 64) as u64
                    && st["in_flight"] == "64"
                    && st["pending_callbacks"] == "64"
                {
                    break st;
                }
                assert!(
                    Instant::now() < deadline,
                    "timeout saturation state: {st:?}"
                );
                sat.pump(Duration::from_millis(5)).expect("saturation wait");
            }
        };
        assert_eq!(saturated["active_connection_ids"], ids_before);
        let (_, pre_lock_pixels) = sess.read_output().expect("pre-lock saturated output");
        assert_eq!(pre_lock_pixels, sat_scene(SAT_COL0));
        let monitor = OutputMonitor::start(
            &sess.output_path,
            vec![
                sat_scene(SAT_COL0),
                full_scene(SECURE_BLANK),
                full_scene(LOCK_COL),
            ],
        );
        thread::sleep(Duration::from_millis(3));

        let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock");
        lock.request_lock().expect("lock request under saturation");
        sess.wait_status(
            |s| {
                s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= epoch0 + 2)
                    && s.get("lock_phase").is_some_and(|v| v == "engaging")
            },
            T,
            "lock fence under saturation",
        );
        sess.wait_output_raw(epoch0 + 2, &full_scene(SECURE_BLANK), T, "secure blank");
        lock.get_lock_surface().expect("lock surface");
        let configure = lock.wait_lock_configure(T).expect("configure");
        lock.ack_configure(configure.serial).expect("ack");
        lock.commit_lock_solid(LOCK_COL, 320, 240, T)
            .expect("lock commit");
        lock.wait_locked(T).expect("locked");
        sess.wait_output_raw(epoch0 + 2, &full_scene(LOCK_COL), T, "lock color");
        let quiet = wait_quiet(&sess, "post-saturation lock quiet");
        assert_eq!(quiet["lock_phase"], "locked");
        assert_eq!(quiet["pending_callbacks"], "0");
        assert_eq!(quiet["accepted_connections"], "2");
        assert_eq!(quiet["active_connection_ids"], expected_connections);
        let (samples, invalid, forbidden) = monitor.stop();
        assert!(samples > 0);
        assert!(
            forbidden.is_empty(),
            "saturated ordinary frame leaked while locking: {forbidden:?} invalid={invalid}"
        );
        metrics.sample(&sess);

        lock.unlock_and_destroy().expect("unlock");
        sess.wait_status(
            |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
            T,
            "unlock after saturation",
        );
        sess.wait_output_raw(
            epoch0 + 2,
            &sat_scene(SAT_COL1),
            T,
            "converged retained latest ordinary frame",
        );
        let final_st = wait_quiet(&sess, "saturation final quiet");
        assert_eq!(final_st["accepted_connections"], "2");
        assert_eq!(final_st["active_connection_ids"], expected_connections);
        let rejected_total = saturated["rejected_commits"].clone();
        assert!(
            final_st["pending_callbacks"] == "0",
            "final callbacks not converged: {final_st:?}"
        );
        summary.push_str(&format!(
            "saturation=submitted={} accepted=64 rejected={} peak_in_flight=64 \
             peak_pending_callbacks=64 output_before_lock=sat0 leaked_sat1=false \
             locked_pixels=true unlock_converged=true connections={} unchanged=true\n\
             monitors=samples={} invalid={} forbidden=0\n",
            attempts, rejected_total, expected_connections, samples, invalid
        ));
        sess.quit();
    }

    let elapsed = started.elapsed();
    assert!(elapsed < Duration::from_secs(90), "elapsed {elapsed:?}");
    summary.push_str(&format!(
        "teardown=authority_gone elapsed_ms={} result=PASS\n",
        elapsed.as_millis()
    ));
    write_artifact("worker-recovery-matrix", &summary);
}

fn release_marker(marker: &Path) {
    let mut path = marker.as_os_str().to_os_string();
    path.push(".release");
    fs::write(PathBuf::from(path), b"go\n").expect("write fault release");
}

fn wait_child_exit(child: &mut Child, timeout: Duration, what: &str) -> std::process::ExitStatus {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status,
            Ok(None) => {}
            Err(e) => panic!("{what}: try_wait: {e}"),
        }
        assert!(Instant::now() < deadline, "timeout waiting for {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn lock_client_command(sess: &SessionProc, color: &str, status: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_pikes"));
    cmd.arg("lock-client")
        .arg("--socket")
        .arg(&sess.lock_socket_path)
        .arg("--color")
        .arg(color)
        .arg("--status")
        .arg(status)
        .arg("--ctl-socket")
        .arg(sess.runtime_dir.join("ctl.sock"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

#[ignore = "run via ./lab/run lock-court (requires the lock-fixture binary)"]
#[test]
fn lock_court_authenticated_takeover_and_quarantine_fence() {
    let started = Instant::now();
    let mut summary = String::new();
    summary.push_str("scenario=authenticated-trusted-takeover+quarantine-fence\n");
    summary.push_str(
        "backend=software-shm-headless output=320x240 backend_scope=software-headless-only\n",
    );

    // Part 1: real lock-client process loss -> Lost -> rejected untrusted /
    // unauthenticated takeovers -> valid trusted authenticated takeover -> unlock.
    {
        let mut sess = SessionProc::launch(1000, 3000, None);
        sess.wait_epoch_running(1, T);
        let mut ordinary =
            FixtureClient::connect_with_seat(&sess.socket_path, 5).expect("ordinary seat client");
        ordinary.wait_seat_capabilities(T).expect("seat caps");
        ordinary.wait_keymap_count(1, T).expect("keymap");
        ordinary.commit_frame(1, T).expect("ordinary frame 1");
        sess.wait_output(1, 1, T);
        ordinary
            .wait_keyboard_enter_count(1, T)
            .expect("ordinary enter");
        let expected_ordinary = expected_output(1);
        let runtime = &sess.runtime_dir;
        let lock1 = [0x33, 0x22, 0x11, 0xFF];
        let lock2 = [0x66, 0x55, 0x44, 0xFF];
        let status1 = runtime.join("takeover-status1.txt");
        let input1 = runtime.join("takeover-input1.txt");
        let mut cmd = lock_client_command(&sess, "#112233", &status1);
        cmd.arg("--input-proof").arg(&input1);
        let mut child1 = cmd.spawn().expect("spawn initial lock-client");
        let lock_pid1 = child1.id();
        wait_lock_process_locked(&status1, &mut child1);
        sess.wait_output_raw(1, &full_scene(lock1), T, "initial process lock");
        wait_status_locked(&sess, "initial process lock confirmed");

        let monitor = OutputMonitor::start(
            &sess.output_path,
            vec![
                expected_ordinary.clone(),
                full_scene(SECURE_BLANK),
                full_scene(lock1),
                full_scene(lock2),
            ],
        );
        thread::sleep(Duration::from_millis(3));

        // SIGKILL the trusted lock client -> Lost with retained lock content.
        child1.kill().expect("SIGKILL initial lock client");
        let exit1 = child1.wait().expect("reap initial lock client");
        assert!(!exit1.success());
        wait_proc_gone(lock_pid1, STEP_BOUND).expect("initial lock client gone");
        let lost = sess.wait_status(
            |s| {
                s.get("lock_phase").is_some_and(|v| v == "lost")
                    && s.get("locked").is_some_and(|v| v == "1")
                    && s.get("lock_retain_on_loss").is_some_and(|v| v == "1")
            },
            T,
            "lost after trusted lock client kill",
        );
        assert_eq!(lost["keyboard_focus"], "-");
        assert_eq!(lost["pointer_focus"], "-");
        sess.wait_output_raw(1, &full_scene(lock1), T, "retained lock after loss");

        // Worker SIGKILL during Lost/auth-failure keeps fail-closed lock state.
        let epoch0 = sess.epoch();
        let worker_pid0 = sess.worker_pid();
        sess.kill_worker(Signal::KILL);
        sess.wait_epoch_running(epoch0 + 1, T);
        sess.wait_output_raw(
            epoch0 + 1,
            &full_scene(lock1),
            T,
            "recovered lost lock after worker kill",
        );
        let recovered = wait_quiet(&sess, "lost lock worker recovery quiet");
        assert_ne!(recovered["worker_pid"], worker_pid0.to_string());
        assert_eq!(recovered["lock_phase"], "lost");
        let locked_epoch = epoch0 + 1;

        // Untrusted connection (ordinary socket) cannot take over.
        let mut untrusted =
            LockFixtureClient::connect(&sess.socket_path, false).expect("untrusted request");
        untrusted.request_lock().expect("untrusted lock request");
        untrusted.wait_finished(T).expect("untrusted finished");
        assert_eq!(untrusted.lock_locked_count(), 0);
        drop(untrusted);

        // Trusted fixture process without authentication cannot take over.
        let auth_deny = runtime.join("auth-deny.txt");
        fs::write(&auth_deny, b"deny-takeover\n").expect("write denied auth file");
        let mut bad_cases = Vec::new();
        for (name, auth) in [("missing", None), ("wrong", Some(auth_deny.clone()))] {
            let status = runtime.join(format!("takeover-{name}-status.txt"));
            let mut cmd = lock_client_command(&sess, "#2A3B4C", &status);
            cmd.arg("--takeover");
            if let Some(auth) = auth {
                cmd.arg("--auth-file").arg(&auth);
            }
            let mut child = cmd.spawn().expect("spawn unauthenticated takeover");
            let status_out = wait_child_exit(
                &mut child,
                STEP_BOUND,
                &format!("{name} unauthenticated takeover"),
            );
            assert!(
                status_out.success(),
                "{name} takeover child: {status_out:?}"
            );
            let text = lock_process_status(&status);
            assert!(
                text.contains("auth-denied"),
                "{name} auth-denied missing: {text}"
            );
            assert!(text.contains("finished"), "{name} finished missing: {text}");
            assert!(
                !text.contains("locked"),
                "{name} unexpectedly locked: {text}"
            );
            let st = sess.status();
            assert_eq!(st["lock_phase"], "lost");
            assert!(st["lock_takeover_rejected_auth"].parse::<u64>().unwrap() >= 1);
            bad_cases.push(format!("{name}=auth-denied,finished"));
        }
        let st = sess.wait_status(
            |s| {
                s.get("lock_phase").is_some_and(|v| v == "lost")
                    && s.get("active_connection_ids").is_some_and(|v| v == "1")
                    && s.get("lock_rejected_unauthorized")
                        .and_then(|v| v.parse::<u64>().ok())
                        .is_some_and(|v| v >= 1)
            },
            T,
            "failed takeover attempts closed, still lost",
        );
        assert_eq!(st["lock_content_layers"], "1");
        sess.wait_output_raw(
            locked_epoch,
            &full_scene(lock1),
            T,
            "retained lock after failed takeovers",
        );

        // Valid authenticated trusted takeover.
        let auth_ok = runtime.join("auth-ok.txt");
        fs::write(&auth_ok, b"allow-takeover\n").expect("write valid auth file");
        fs::set_permissions(&auth_ok, fs::Permissions::from_mode(0o600))
            .expect("chmod valid auth file");
        let status_ok = runtime.join("takeover-ok-status.txt");
        let unlock_file = runtime.join("takeover-unlock.txt");
        let mut cmd = lock_client_command(&sess, "#445566", &status_ok);
        cmd.arg("--takeover")
            .arg("--auth-file")
            .arg(&auth_ok)
            .arg("--unlock-file")
            .arg(&unlock_file);
        let mut child_ok = cmd.spawn().expect("spawn authenticated takeover");
        wait_lock_process_locked(&status_ok, &mut child_ok);
        let ok_text = lock_process_status(&status_ok);
        assert!(ok_text.contains("auth-ok"), "auth-ok missing: {ok_text}");
        assert!(
            ok_text.contains("takeover-challenge"),
            "challenge missing: {ok_text}"
        );
        let takeover_status = sess.wait_status(
            |s| {
                s.get("lock_phase").is_some_and(|v| v == "locked")
                    && s.get("lock_takeovers").is_some_and(|v| v == "1")
                    && s.get("lock_takeover_authorized").is_some_and(|v| v == "1")
            },
            T,
            "authenticated takeover locked",
        );
        assert_eq!(takeover_status["locked"], "1");
        sess.wait_output_raw(locked_epoch, &full_scene(lock2), T, "takeover lock frame");
        assert_ne!(
            sess.read_output().expect("takeover output").1,
            expected_ordinary
        );

        // Unlock with the new trusted owner; ordinary scene and input restore.
        fs::write(&unlock_file, b"unlock\n").expect("write unlock file");
        let ok_exit = wait_child_exit(&mut child_ok, STEP_BOUND, "authenticated unlock");
        assert!(ok_exit.success(), "takeover child unlock: {ok_exit:?}");
        let unlocked = sess.wait_status(
            |s| {
                s.get("lock_phase").is_some_and(|v| v == "unlocked")
                    && s.get("lock_surfaces").is_some_and(|v| v == "0")
                    && s.get("lock_content_layers").is_some_and(|v| v == "0")
            },
            T,
            "unlocked after authenticated takeover",
        );
        assert!(unlocked["active_connection_ids"]
            .split(',')
            .any(|id| id == "1"));
        sess.wait_output_raw(
            locked_epoch,
            &expected_ordinary,
            T,
            "ordinary restored after takeover unlock",
        );
        wait_quiet(&sess, "takeover unlocked quiet");
        synth_key(&sess, KEY_A);
        ordinary
            .wait_key_count(2, T)
            .expect("ordinary input after takeover unlock");
        let (samples, invalid, forbidden) = monitor.stop();
        assert!(samples > 0);
        assert!(
            forbidden.is_empty(),
            "forbidden non-secure frame during takeover: {forbidden:?} invalid={invalid}"
        );
        summary.push_str(&format!(
            "takeover=initial_process_sigkill_lost=true worker_kill_during_lost_epoch={}->{} \
             untrusted_rejected=true rejected_auth_cases={} \
             auth_ok=challenge+authorize+takeover+locked+unlock=true lock_takeovers={} \
             ordinary_restored_exact=true input_after_unlock=true \
             monitor_samples={} invalid={} forbidden=0\n",
            epoch0,
            locked_epoch,
            bad_cases.join("|"),
            takeover_status["lock_takeovers"],
            samples,
            invalid
        ));
        sess.quit();
    }

    // Part 2: real process lock acquisition fences a paused worker whose child
    // reaping is held (simulated unkillable D-state) while the authority stays
    // responsive and keeps the retired epoch's arena slot quarantined.
    {
        let hold = std::env::temp_dir().join(format!(
            "pikes-court-quarantine-hold-{}",
            std::process::id()
        ));
        let _ = fs::remove_file(&hold);
        let mut sess = SessionProc::launch_arena_quarantine_hold(1000, 3000, &hold);
        sess.wait_epoch_running(1, T);
        let mut ordinary = FixtureClient::connect(&sess.socket_path).expect("ordinary");
        ordinary.commit_frame(1, T).expect("frame 1");
        sess.wait_output(1, 1, T);
        let epoch0 = sess.epoch();
        sess.arm_fault("after_import_pause");
        sess.kill_worker(Signal::KILL);
        sess.wait_epoch_running(epoch0 + 1, T);
        sess.wait_output(epoch0 + 1, 1, T);
        let seq2 = ordinary.begin_frame(2).expect("frame 2 begin");
        let marker = sess.wait_fault_marker(T);
        assert!(marker.exists(), "after_import_pause marker missing");
        sess.wait_status(
            |s| {
                s.get("in_flight").is_some_and(|v| v == "1")
                    && s.get("pending_callbacks").is_some_and(|v| v == "1")
            },
            T,
            "frame 2 in flight before fence",
        );
        fs::write(&hold, b"").expect("create quarantine hold");
        let status_fence = sess.runtime_dir.join("fence-status.txt");
        let unlock_fence = sess.runtime_dir.join("fence-unlock.txt");
        let mut cmd = lock_client_command(&sess, "#CCBBAA", &status_fence);
        cmd.arg("--unlock-file").arg(&unlock_fence);
        let mut child = cmd.spawn().expect("spawn fence lock-client");
        let deadline = Instant::now() + T;
        let mut max_status_latency = Duration::ZERO;
        let fenced = loop {
            let call = Instant::now();
            let st = sess.status();
            max_status_latency = max_status_latency.max(call.elapsed());
            if st["epoch"].parse::<u64>().unwrap_or(0) >= epoch0 + 2
                && st["lock_phase"] == "engaging"
                && st["retired_workers"] == "1"
                && st["quarantine_hold"] == "1"
            {
                break st;
            }
            assert!(Instant::now() < deadline, "timeout fence status: {st:?}");
            thread::sleep(Duration::from_millis(2));
        };
        assert!(
            max_status_latency < Duration::from_millis(500),
            "authority status latency during fence {max_status_latency:?}"
        );
        assert!(fenced["arena_retiring_slots"].parse::<u64>().unwrap() >= 1);
        assert_eq!(fenced["arena_quarantine_reclaims"], "0");
        sess.wait_output_raw(
            epoch0 + 2,
            &full_scene(SECURE_BLANK),
            T,
            "secure blank after process fence",
        );
        assert_ne!(
            sess.read_output().expect("output").1,
            expected_output(2),
            "paused unlocked frame leaked"
        );
        wait_lock_process_locked(&status_fence, &mut child);
        sess.wait_output_raw(
            epoch0 + 2,
            &full_scene(LOCK_COL3),
            T,
            "locked after fenced quarantine",
        );
        let pinned = sess.status();
        assert_eq!(pinned["lock_phase"], "locked");
        assert_eq!(pinned["retired_workers"], "1");
        assert!(pinned["arena_retiring_slots"].parse::<u64>().unwrap() >= 1);
        assert_eq!(pinned["arena_quarantine_reclaims"], "0");
        fs::remove_file(&hold).expect("release quarantine hold");
        let reaped = sess.wait_status(
            |s| {
                s.get("retired_workers").is_some_and(|v| v == "0")
                    && s.get("arena_retiring_slots").is_some_and(|v| v == "0")
            },
            T,
            "fenced worker reaped after hold release",
        );
        assert!(reaped["arena_quarantine_reclaims"].parse::<u64>().unwrap() >= 1);
        fs::write(&unlock_fence, b"unlock\n").expect("write fence unlock");
        let exit = wait_child_exit(&mut child, STEP_BOUND, "fence unlock");
        assert!(exit.success(), "fence lock-client exit: {exit:?}");
        sess.wait_status(
            |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
            T,
            "unlocked after quarantine fence",
        );
        sess.wait_output_raw(
            epoch0 + 2,
            &expected_output(2),
            T,
            "ordinary frame 2 restored after fence quarantine",
        );
        ordinary.wait_callback(seq2, T).expect("frame 2 callback");
        let _ = fs::remove_file(&hold);
        summary.push_str(&format!(
            "quarantine_fence=real_sigkill_unreaped_sim=true status_latency_us={} \
             retired_workers_pinned=true arena_slot_quarantined=true leaked_frame2=false \
             reap_after_release=true arena_quarantine_reclaims={} unlock_restored_frame2=true\n",
            max_status_latency.as_micros(),
            reaped["arena_quarantine_reclaims"]
        ));
        sess.quit();
    }

    let elapsed = started.elapsed();
    assert!(elapsed < Duration::from_secs(90), "elapsed {elapsed:?}");
    summary.push_str(&format!(
        "teardown=authority_gone elapsed_ms={} result=PASS\n",
        elapsed.as_millis()
    ));
    write_artifact("takeover-auth", &summary);
}

fn wait_status_locked(sess: &SessionProc, what: &str) -> BTreeMap<String, String> {
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("lock_outputs_secure_verified")
                    .is_some_and(|v| v == "1")
                && s.get("keyboard_focus") == s.get("lock_surface_keys")
        },
        T,
        what,
    )
}
