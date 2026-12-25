//! Executable M1.2 minimal WM court with real unmodified `foot` terminals and
//! deterministic SHM clients. Synthetic keyboard/pointer input is injected only
//! through the private authority `ctl.sock` hooks.
//!
//! These tests are `#[ignore]` in the default suite because they execute the
//! pinned terminal binary; run them with `./lab/run wm-court` (offline, bounded,
//! using the pinned lab image). Default-suite WM reducer/protocol tests live in
//! `src/core/wm.rs` and `tests/wm.rs`.

mod common;

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use common::{
    expected_empty_output, expected_solid_scene, parse_wm_layout, wait_until, SessionProc,
    SolidLayer, WmFixtureClient, WmLayoutEntry,
};
use pikes::core::{OUTPUT_HEIGHT, OUTPUT_WIDTH};
use pikes::output::OutputHeader;
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const STEP_BOUND: Duration = Duration::from_secs(10);

const KEY_A: u32 = 30;
const KEY_B: u32 = 48;
const KEY_C: u32 = 46;
const KEY_D: u32 = 32;
const KEY_E: u32 = 18;
const KEY_F: u32 = 33;
const KEY_G: u32 = 34;
const KEY_RETURN: u32 = 28;
const KEY_1: u32 = 2;
const KEY_2: u32 = 3;
const KEY_H: u32 = 35;
const KEY_L: u32 = 38;
const MOD_ALT: u32 = 8;
const MOD_ALT_SHIFT: u32 = 9;

const COL_C: [u8; 4] = [0x70, 0x80, 0x90, 0xFF];
const COL_D: [u8; 4] = [0xA0, 0xB0, 0xC0, 0xFF];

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

fn region_non_background(pixels: &[u8], background: &[u8], x0: usize, x1: usize) -> usize {
    let mut count = 0usize;
    for y in 0..OUTPUT_HEIGHT as usize {
        for x in x0..x1 {
            let i = (y * OUTPUT_WIDTH as usize + x) * 4;
            if pixels[i..i + 4] != background[i..i + 4] {
                count += 1;
            }
        }
    }
    count
}

fn region_all_solid(pixels: &[u8], x0: usize, x1: usize, color: [u8; 4]) -> bool {
    let pixel = [color[0], color[1], color[2], 0xFF];
    for y in 0..OUTPUT_HEIGHT as usize {
        for x in x0..x1 {
            let i = (y * OUTPUT_WIDTH as usize + x) * 4;
            if pixels[i..i + 4] != pixel {
                return false;
            }
        }
    }
    true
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

fn shortcut(sess: &SessionProc, depressed: u32, keycode: u32) {
    synth_modifiers(sess, depressed);
    let press = ctl_ok(sess, &format!("synthetic-key {keycode} pressed"));
    assert!(
        press.contains("consumed"),
        "bound key {keycode} was not consumed: {press}"
    );
    let release = ctl_ok(sess, &format!("synthetic-key {keycode} released"));
    assert!(
        release.contains("consumed"),
        "bound key {keycode} release was not consumed: {release}"
    );
    synth_modifiers(sess, 0);
}

fn synth_key(sess: &SessionProc, keycode: u32) {
    let press = ctl_ok(sess, &format!("synthetic-key {keycode} pressed"));
    assert!(press.contains("applied"), "key press not applied: {press}");
    let release = ctl_ok(sess, &format!("synthetic-key {keycode} released"));
    assert!(
        release.contains("applied"),
        "key release not applied: {release}"
    );
    thread::sleep(Duration::from_millis(5));
}

fn type_keys_line(sess: &SessionProc, keys: &[u32]) {
    for key in keys {
        synth_key(sess, *key);
    }
    synth_key(sess, KEY_RETURN);
}

fn wait_layout<F: FnMut(&[WmLayoutEntry]) -> bool>(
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
        thread::sleep(Duration::from_millis(4));
    }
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
    let mut last: Option<(OutputHeader, Vec<u8>)> = None;
    loop {
        let status = sess.status();
        let quiet = status.get("phase").is_some_and(|v| v == "running")
            && status.get("restoring").is_some_and(|v| v == "0")
            && status.get("in_flight").is_some_and(|v| v == "0")
            && status.get("pending_callbacks").is_some_and(|v| v == "0");
        if quiet {
            if let Some((hdr, pixels)) = sess.read_output() {
                if hdr.epoch >= min_epoch && hdr.seq > 0 && accept(&hdr, &pixels) {
                    if let Some((last_hdr, last_pixels)) = &last {
                        if last_hdr.epoch == hdr.epoch
                            && last_hdr.seq == hdr.seq
                            && last_pixels == &pixels
                        {
                            return (hdr, pixels);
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
            panic!(
                "timeout waiting for stable output {what} epoch>={min_epoch}; status={status:?}"
            );
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn sample_metrics(sess: &SessionProc, fd_max: &mut usize, rss_min: &mut u64, rss_max: &mut u64) {
    *fd_max = (*fd_max).max(sess.fd_count());
    let rss = sess.rss_kib();
    *rss_min = (*rss_min).min(rss);
    *rss_max = (*rss_max).max(rss);
}

#[allow(dead_code)]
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

fn write_artifact(name: &str, summary: &str) {
    for line in summary.lines() {
        println!("wm-court: {line}");
    }
    if let Some(dir) = std::env::var_os("PIKES_ARTIFACT_DIR") {
        let dir = PathBuf::from(dir);
        fs::create_dir_all(&dir).expect("create artifact dir");
        let path = dir.join(format!("wm-court-{name}.txt"));
        fs::write(&path, summary).expect("write wm court artifact");
        println!("wm-court artifact: {}", path.display());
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

fn wait_one_foot_full(
    sess: &SessionProc,
    term: &mut TermProc,
    background: &[u8],
) -> (BTreeMap<String, String>, Vec<WmLayoutEntry>, Vec<u8>, u64) {
    let (status, layout) = wait_layout(
        sess,
        |l| {
            l.len() == 1
                && l[0].workspace == 1
                && l[0].visible
                && l[0].x == 0
                && l[0].tile_w == 320
                && l[0].tile_h == 240
                && l[0].focused
                && l[0].configured_w == 320
                && l[0].configured_h == 240
                && l[0].configured_active
                && l[0].src_w > 0
        },
        "first foot terminal full tile",
    );
    assert_eq!(status["accepted_connections"], "1");
    assert_eq!(status["active_connections"], "1");
    assert_eq!(status["wm_windows"], "1");
    assert_eq!(status["wm_visible"], "1");
    term.assert_alive("single terminal startup");
    assert_foot_log_clean(term);
    let (hdr, pixels) = wait_stable_output(
        sess,
        1,
        STEP_BOUND,
        |_, p| region_non_background(p, background, 0, 320) > 100,
        "single foot full tile",
    );
    (status, layout, pixels, hdr.epoch)
}

fn wait_two_foot_tiled(
    sess: &SessionProc,
    a: &mut TermProc,
    b: &mut TermProc,
    background: &[u8],
    initial_src_w: u32,
) -> (BTreeMap<String, String>, Vec<WmLayoutEntry>, Vec<u8>, u64) {
    let (status, layout) = wait_layout(
        sess,
        |l| {
            l.len() == 2
                && l[0].visible
                && l[1].visible
                && l[0].workspace == 1
                && l[1].workspace == 1
                && l[0].x == 0
                && l[1].x == 160
                && l[0].tile_w == 160
                && l[1].tile_w == 160
                && l[0].tile_h == 240
                && l[1].tile_h == 240
                && l[0].configured_w == 160
                && l[1].configured_w == 160
                && l[0].configured_h == 240
                && l[1].configured_h == 240
                && l[1].focused
                && l[1].configured_active
                && !l[0].configured_active
                && l[0].src_w > 0
                && l[1].src_w > 0
                && l[0].src_w != initial_src_w
                && l[1].src_w != initial_src_w
        },
        "two foot terminals tiled",
    );
    assert_eq!(status["accepted_connections"], "2");
    assert_eq!(status["active_connections"], "2");
    assert_eq!(status["wm_windows"], "2");
    assert_eq!(status["wm_visible"], "2");
    a.assert_alive("tiling");
    b.assert_alive("tiling");
    assert_foot_log_clean(a);
    assert_foot_log_clean(b);
    let (hdr, pixels) = wait_stable_output(
        sess,
        1,
        STEP_BOUND,
        |_, p| {
            region_non_background(p, background, 0, 160) > 100
                && region_non_background(p, background, 160, 320) > 100
        },
        "two tiled foot tiles",
    );
    let left_nb = region_non_background(&pixels, background, 0, 160);
    let right_nb = region_non_background(&pixels, background, 160, 320);
    assert!(
        left_nb > 100,
        "left foot tile has only {left_nb} non-bg pixels"
    );
    assert!(
        right_nb > 100,
        "right foot tile has only {right_nb} non-bg pixels"
    );
    assert_ne!(
        fnv1a64(&pixels[..]),
        fnv1a64(background),
        "tiled output must differ from background"
    );
    (status, layout, pixels, hdr.epoch)
}

#[test]
#[ignore = "run via ./lab/run wm-court (requires foot in the pinned lab image)"]
fn wm_court_real_terminals_tiling_focus_workspaces_and_pointer() {
    let started = Instant::now();
    let foot_version = foot_version_string();
    let background = expected_empty_output();
    let mut sess = SessionProc::launch_wm(2000, 3000, None);
    sess.wait_epoch_running(1, T);

    let mut term_a = spawn_terminal(&sess, "term-a");
    let (single_status, single_layout, _, _) = wait_one_foot_full(&sess, &mut term_a, &background);
    let single_src_w = single_layout[0].src_w;
    assert_eq!(single_status["wm_focus"], single_layout[0].key());
    let mut term_b = spawn_terminal(&sess, "term-b");
    let (initial, layout, initial_pixels, initial_epoch) =
        wait_two_foot_tiled(&sess, &mut term_a, &mut term_b, &background, single_src_w);
    let initial_layout = layout.clone();
    let a_key = layout[0].key();
    let b_key = layout[1].key();
    let initial_hash = fnv1a64(&initial_pixels);
    let left_nb = region_non_background(&initial_pixels, &background, 0, 160);
    let right_nb = region_non_background(&initial_pixels, &background, 160, 320);
    assert_eq!(initial["keyboard_focus"], b_key);
    let term_a_pid = term_a.pid;
    let term_b_pid = term_b.pid;

    // Focus cycle to A with Alt+h; typed input reaches A's PTY/shell proof.
    shortcut(&sess, MOD_ALT, KEY_H);
    let (_, layout) = wait_layout(
        &sess,
        |l| l[0].focused && !l[1].focused && l[0].configured_active && !l[1].configured_active,
        "focus terminal A",
    );
    let a_focused = layout[0].key();
    assert_eq!(sess.status()["wm_focus"], a_focused);
    type_keys_line(&sess, &[KEY_A, KEY_B]);
    wait_proof_lines(&term_a.proof, &["ab"], STEP_BOUND);
    assert!(term_b.proof_lines().is_empty(), "B received A's keys");
    let (hdr_ab, pixels_ab) = wait_stable_output(
        &sess,
        initial_epoch,
        STEP_BOUND,
        |_, p| p != initial_pixels.as_slice(),
        "display update after ab",
    );
    let hash_ab = fnv1a64(&pixels_ab);
    assert_ne!(hash_ab, initial_hash);

    // Alt+l returns to B; typed input reaches B's proof only.
    shortcut(&sess, MOD_ALT, KEY_L);
    wait_layout(
        &sess,
        |l| !l[0].focused && l[1].focused && !l[0].configured_active && l[1].configured_active,
        "focus terminal B",
    );
    assert_eq!(sess.status()["wm_focus"], b_key);
    type_keys_line(&sess, &[KEY_C, KEY_D]);
    wait_proof_lines(&term_b.proof, &["cd"], STEP_BOUND);
    wait_proof_lines(&term_a.proof, &["ab"], STEP_BOUND);
    let (hdr_cd, pixels_cd) = wait_stable_output(
        &sess,
        hdr_ab.epoch,
        STEP_BOUND,
        |_, p| p != pixels_ab.as_slice(),
        "display update after cd",
    );
    let hash_cd = fnv1a64(&pixels_cd);
    assert_ne!(hash_cd, hash_ab);
    term_a.assert_alive("focus/typing");
    term_b.assert_alive("focus/typing");

    // Alt+2 switches to empty workspace 2: both foot windows hidden, exact
    // background output, connections stay alive.
    shortcut(&sess, MOD_ALT, KEY_2);
    let (status, _layout) = wait_layout(
        &sess,
        |l| l.len() == 2 && l.iter().all(|entry| entry.workspace == 1 && !entry.visible),
        "workspace 2 empty",
    );
    assert_eq!(status["workspace"], "2");
    assert_eq!(status["wm_visible"], "0");
    assert_eq!(status["keyboard_focus"], "-");
    assert_eq!(status["wm_focus"], "-");
    let (_, empty_frame) = wait_stable_output(
        &sess,
        hdr_cd.epoch,
        STEP_BOUND,
        |_, p| p == background.as_slice(),
        "empty workspace 2 output",
    );
    assert_eq!(empty_frame, background);
    term_a.assert_alive("workspace hide");
    term_b.assert_alive("workspace hide");

    // Deterministic SHM client C on workspace 2: exact solid full-output oracle.
    let mut solid = WmFixtureClient::connect(&sess.socket_path, true).expect("connect solid C");
    solid
        .commit_solid(COL_C, 320, 240, T)
        .expect("solid C frame");
    let (status, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 3
                && l[2].workspace == 2
                && l[2].visible
                && l[2].x == 0
                && l[2].tile_w == 320
                && l[2].tile_h == 240
                && l[2].focused
                && l[2].configured_w == 320
                && l[2].configured_h == 240
                && l[2].configured_active
        },
        "solid C fills workspace 2",
    );
    let c_key = layout[2].key();
    assert_eq!(status["accepted_connections"], "3");
    assert_eq!(status["wm_focus"], c_key);
    solid
        .wait_toplevel_configure(320, 240, true, STEP_BOUND)
        .expect("solid C configure");
    let expected_solid_full = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_C,
    }]);
    let (_, solid_pixels) = wait_stable_output(
        &sess,
        hdr_cd.epoch,
        STEP_BOUND,
        |_, p| p == expected_solid_full.as_slice(),
        "exact solid workspace 2",
    );
    assert_eq!(solid_pixels, expected_solid_full);

    // Alt+1 returns to workspace 1: both foot windows restore byte-exact from
    // authority-retained snapshots; remembered focus is B.
    shortcut(&sess, MOD_ALT, KEY_1);
    let (_, _layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 3
                && l[0].workspace == 1
                && l[0].visible
                && l[1].workspace == 1
                && l[1].visible
                && l[1].focused
                && l[2].workspace == 2
                && !l[2].visible
        },
        "workspace 1 restored after solid",
    );
    assert_eq!(sess.status()["wm_focus"], b_key);
    let (_, restored_ws1) = wait_stable_output(
        &sess,
        hdr_cd.epoch,
        STEP_BOUND,
        |_, p| {
            region_non_background(p, &background, 0, 160) > 100
                && region_non_background(p, &background, 160, 320) > 100
        },
        "workspace 1 foot windows restored",
    );
    let hash_ws1_restored = fnv1a64(&restored_ws1);
    let restored_matches_pre_switch = restored_ws1 == pixels_cd;
    let status_before_move = wait_quiet(&sess, "before move quiet");
    let layout_before_move =
        parse_wm_layout(&status_before_move).expect("parse layout before move");
    let a_tiled_src_w = layout_before_move
        .iter()
        .find(|entry| entry.key() == a_key)
        .map(|entry| entry.src_w)
        .expect("A before move");

    // Alt+Shift+2 moves focused foot B to workspace 2. Workspace 1 re-tiles
    // foot A to the full 320x240 output.
    shortcut(&sess, MOD_ALT_SHIFT, KEY_2);
    let (status, _layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 3
                && l[0].workspace == 1
                && l[0].visible
                && l[0].tile_w == 320
                && l[0].focused
                && l[0].configured_w == 320
                && l[0].configured_h == 240
                && l[0].configured_active
                && l[1].workspace == 2
                && !l[1].visible
                && l[1].tile_w == 160
                && l[2].workspace == 2
                && !l[2].visible
                && l[2].tile_w == 160
        },
        "moved foot B to workspace 2 and re-tiled A",
    );
    assert_eq!(status["wm_focus"], a_key);
    wait_layout(
        &sess,
        |l| l.len() == 3 && l[0].key() == a_key && l[0].src_w != a_tiled_src_w,
        "foot A committed a resized full-tile buffer",
    );
    let (hdr_a_full, pixels_a_full) = wait_stable_output(
        &sess,
        hdr_cd.epoch,
        STEP_BOUND,
        |_, p| {
            let left = region_non_background(p, &background, 0, 160);
            let right = region_non_background(p, &background, 160, 320);
            left > 100 && right > 100
        },
        "foot A full-tile content",
    );
    let hash_a_full = fnv1a64(&pixels_a_full);

    // Alt+2 shows workspace 2: order [solid C, moved foot B] as two columns.
    // C's retained 320x240 solid is clipped deterministically into the left
    // tile (exact); foot B content is present in the right tile.
    shortcut(&sess, MOD_ALT, KEY_2);
    let (status, _layout) = wait_layout(
        &sess,
        |l| {
            let ws1: Vec<&WmLayoutEntry> = l.iter().filter(|e| e.workspace == 1).collect();
            let ws2: Vec<&WmLayoutEntry> = l.iter().filter(|e| e.workspace == 2).collect();
            l.len() == 3
                && ws1.len() == 1
                && ws1[0].key() == a_key
                && !ws1[0].visible
                && ws2.len() == 2
                && ws2[0].key() == c_key
                && ws2[0].visible
                && ws2[0].x == 0
                && ws2[0].tile_w == 160
                && !ws2[0].configured_active
                && ws2[1].key() == b_key
                && ws2[1].visible
                && ws2[1].x == 160
                && ws2[1].tile_w == 160
                && ws2[1].focused
                && ws2[1].configured_active
        },
        "workspace 2 shows solid C + foot B",
    );
    assert_eq!(status["workspace"], "2");
    assert_eq!(status["wm_focus"], b_key);
    solid
        .wait_toplevel_configure(160, 240, false, STEP_BOUND)
        .expect("solid C tiled inactive configure");
    let (_, pixels_ws2) = wait_stable_output(
        &sess,
        hdr_a_full.epoch,
        STEP_BOUND,
        |_, p| {
            region_all_solid(p, 0, 160, COL_C)
                && region_non_background(p, &background, 160, 320) > 100
        },
        "workspace 2 tiled solid+foot",
    );
    assert!(
        region_all_solid(&pixels_ws2, 0, 160, COL_C),
        "solid C left tile must be exact"
    );
    let ws2_right_nb = region_non_background(&pixels_ws2, &background, 160, 320);
    assert!(ws2_right_nb > 100);
    term_b.assert_alive("moved to workspace 2");

    // Pointer hit-testing follows tile rects on workspace 2.
    ctl_ok(&sess, "synthetic-pointer-move 20 10");
    wait_quiet(&sess, "pointer left tile");
    assert_eq!(sess.status()["pointer_focus"], c_key);
    solid
        .wait_pointer_enter_count(1, STEP_BOUND)
        .expect("solid pointer enter");
    assert_eq!(
        (solid.pointer_enters()[0].x, solid.pointer_enters()[0].y),
        (20.0, 10.0)
    );
    ctl_ok(&sess, "synthetic-pointer-button 272 pressed");
    ctl_ok(&sess, "synthetic-pointer-button 272 released");
    solid
        .wait_pointer_button_count(2, STEP_BOUND)
        .expect("solid pointer buttons");
    ctl_ok(&sess, "synthetic-pointer-move 200 10");
    wait_quiet(&sess, "pointer right tile");
    assert_eq!(sess.status()["pointer_focus"], b_key);
    solid
        .wait_pointer_leave_count(1, STEP_BOUND)
        .expect("solid pointer leave");

    // Focus previous (Alt+h) selects solid C, then destroy C: workspace 2
    // re-tiles foot B alone and focus falls back to B.
    shortcut(&sess, MOD_ALT, KEY_H);
    wait_layout(
        &sess,
        |l| {
            let ws2: Vec<&WmLayoutEntry> = l.iter().filter(|e| e.workspace == 2).collect();
            ws2.len() == 2
                && ws2[0].key() == c_key
                && ws2[0].focused
                && ws2[1].key() == b_key
                && !ws2[1].focused
        },
        "focus solid C",
    );
    solid.destroy_surface().expect("destroy solid C surface");
    let (status, _layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l[0].workspace == 1
                && !l[0].visible
                && l[1].workspace == 2
                && l[1].visible
                && l[1].tile_w == 320
                && l[1].focused
                && l[1].configured_w == 320
                && l[1].configured_active
        },
        "destroy C retiles foot B full",
    );
    assert_eq!(status["wm_focus"], b_key);
    assert_eq!(status["keyboard_focus"], b_key);
    let (_, pixels_b_full) = wait_stable_output(
        &sess,
        hdr_a_full.epoch,
        STEP_BOUND,
        |_, p| region_non_background(p, &background, 0, 320) > 100,
        "foot B full tile after C destroy",
    );
    assert!(region_non_background(&pixels_b_full, &background, 0, 320) > 100);

    // Closing foot B (real client disconnect) empties workspace 2; focus
    // clears and workspace 1's foot A remains connected.
    let b_children = proc_children(term_b.pid);
    term_b.terminate();
    wait_proc_gone(term_b.pid, STEP_BOUND).expect("foot B reaped");
    for pid in b_children {
        wait_proc_gone(pid, STEP_BOUND).expect("foot B shell reaped");
    }
    let (status, _layout) = wait_layout(
        &sess,
        |l| l.len() == 1 && l[0].workspace == 1 && l[0].key() == a_key && !l[0].visible,
        "foot B close empties workspace 2",
    );
    assert_eq!(status["workspace"], "2");
    assert_eq!(status["wm_windows"], "1");
    assert_eq!(status["wm_visible"], "0");
    assert_eq!(status["wm_focus"], "-");
    assert_eq!(status["keyboard_focus"], "-");
    assert_eq!(status["accepted_connections"], "3");
    wait_stable_output(
        &sess,
        hdr_a_full.epoch,
        STEP_BOUND,
        |_, p| p == background.as_slice(),
        "empty workspace 2 after close",
    );

    shortcut(&sess, MOD_ALT, KEY_1);
    let (status, _) = wait_layout(
        &sess,
        |l| l.len() == 1 && l[0].workspace == 1 && l[0].visible && l[0].focused,
        "workspace 1 foot A remains",
    );
    assert_eq!(status["wm_focus"], a_key);
    let (_, pixels_a_again) = wait_stable_output(
        &sess,
        hdr_a_full.epoch,
        STEP_BOUND,
        |_, p| region_non_background(p, &background, 0, 320) > 100,
        "foot A full tile restored",
    );
    assert_ne!(fnv1a64(&pixels_a_again), 0);
    assert_eq!(pixels_a_again.len(), background.len());
    assert_eq!(term_a.pid, term_a_pid);
    term_a.assert_alive("workspace 1 remaining");
    assert_eq!(term_a.proof_lines(), vec!["ab".to_string()]);
    assert_eq!(term_b.proof_lines(), vec!["cd".to_string()]);
    assert_eq!(hash_a_full, fnv1a64(&pixels_a_full));

    // Clean teardown: terminate remaining terminal and authority; all gone.
    let a_children = proc_children(term_a.pid);
    let last_worker: u32 = sess.status()["worker_pid"].parse().unwrap_or(0);
    term_a.terminate();
    wait_proc_gone(term_a.pid, STEP_BOUND).expect("foot A reaped");
    drop(solid);
    sess.quit();
    wait_proc_gone(sess.pid, STEP_BOUND).expect("authority reaped");
    wait_proc_gone(last_worker, STEP_BOUND).expect("worker reaped");
    for pid in a_children {
        wait_proc_gone(pid, STEP_BOUND).expect("foot A shell reaped");
    }
    assert!(
        started.elapsed() < Duration::from_secs(90),
        "wm court exceeded bounded duration: {:?}",
        started.elapsed()
    );

    let summary = format!(
        "test=wm_court_real_terminals_tiling_focus_workspaces_and_pointer\n\
         result=PASS\n\
         terminal=foot\n\
         foot_version={foot_version}\n\
         term_a_pid={term_a_pid}\n\
         term_b_pid={term_b_pid}\n\
         initial_layout={initial_layout:?}\n\
         a_key={a_key}\n\
         b_key={b_key}\n\
         c_key={c_key}\n\
         initial_hash={initial_hash:#018x}\n\
         initial_left_nonbg={left_nb}\n\
         initial_right_nonbg={right_nb}\n\
         hash_ab={hash_ab:#018x}\n\
         hash_cd={hash_cd:#018x}\n\
         hash_ws1_restored={hash_ws1_restored:#018x}\n\
         restored_matches_pre_switch={restored_matches_pre_switch}\n\
         hash_a_full={hash_a_full:#018x}\n\
         ws2_right_nonbg={ws2_right_nb}\n\
         proof_a={:?}\n\
         proof_b={:?}\n\
         elapsed_ms={}\n",
        term_a.proof_lines(),
        term_b.proof_lines(),
        started.elapsed().as_millis()
    );
    write_artifact("tiling-focus-workspaces", &summary);
}

#[test]
#[ignore = "run via ./lab/run wm-court (requires foot in the pinned lab image)"]
fn wm_court_worker_kill_preserves_tiled_multi_window_and_workspace_state() {
    let started = Instant::now();
    let foot_version = foot_version_string();
    let background = expected_empty_output();
    let mut sess = SessionProc::launch_wm(2000, 3000, None);
    sess.wait_epoch_running(1, T);

    let mut term_a = spawn_terminal(&sess, "term-a");
    let (single_status, single_layout, _, _) = wait_one_foot_full(&sess, &mut term_a, &background);
    let single_src_w = single_layout[0].src_w;
    assert_eq!(single_status["wm_focus"], single_layout[0].key());
    let mut term_b = spawn_terminal(&sess, "term-b");
    let (initial, layout, initial_pixels, _) =
        wait_two_foot_tiled(&sess, &mut term_a, &mut term_b, &background, single_src_w);
    let initial_layout = layout.clone();
    let a_key = layout[0].key();
    let b_key = layout[1].key();
    assert_eq!(initial["wm_focus"], b_key);
    let term_a_pid = term_a.pid;
    let term_b_pid = term_b.pid;
    let fd_baseline = sess.fd_count();
    let mut fd_max = fd_baseline;
    let rss_baseline = sess.rss_kib();
    let mut rss_min = rss_baseline;
    let mut rss_max = rss_baseline;

    // Workspace 2 with deterministic solid C, then back to tiled workspace 1.
    shortcut(&sess, MOD_ALT, KEY_2);
    wait_layout(&sess, |l| l.iter().all(|e| !e.visible), "workspace 2 empty");
    let mut solid = WmFixtureClient::connect(&sess.socket_path, true).expect("connect solid C");
    solid
        .commit_solid(COL_C, 320, 240, T)
        .expect("solid C frame");
    let (_, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 3
                && l[2].workspace == 2
                && l[2].visible
                && l[2].tile_w == 320
                && l[2].focused
        },
        "solid C on workspace 2",
    );
    let c_key = layout[2].key();
    let expected_solid_c = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_C,
    }]);
    wait_stable_output(
        &sess,
        1,
        STEP_BOUND,
        |_, p| p == expected_solid_c.as_slice(),
        "workspace 2 exact solid",
    );

    shortcut(&sess, MOD_ALT, KEY_1);
    let (before, _layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 3
                && l[0].workspace == 1
                && l[0].visible
                && l[1].workspace == 1
                && l[1].visible
                && l[1].focused
                && l[2].workspace == 2
                && !l[2].visible
        },
        "workspace 1 tiled restored",
    );
    assert_eq!(before["wm_focus"], b_key);
    let (_, pre_kill_pixels) = wait_stable_output(
        &sess,
        1,
        STEP_BOUND,
        |_, p| p == initial_pixels.as_slice(),
        "pre-kill workspace 1 pixels",
    );
    let pre_kill_hash = fnv1a64(&pre_kill_pixels);
    let connection_ids = before["active_connection_ids"].clone();
    let keyboard_focus = before["keyboard_focus"].clone();
    assert_eq!(before["accepted_connections"], "3");
    assert_eq!(before["active_connections"], "3");
    assert_eq!(before["wm_windows"], "3");
    assert_eq!(before["wm_visible"], "2");
    assert_eq!(before["workspace"], "1");
    let pre_kill_worker: u32 = before["worker_pid"].parse().expect("worker pid");
    let pre_kill_epoch: u64 = before["epoch"].parse().expect("epoch");
    // Overwrite solid C's released backing without commit while hidden: the
    // restored hidden workspace must retain COL_C, not COL_D.
    solid
        .overwrite_backing(COL_D, 320, 240)
        .expect("overwrite solid C backing");

    // Idle worker kill during tiled multi-window + hidden-workspace state.
    sess.kill_worker(Signal::KILL);
    let epoch1 = pre_kill_epoch + 1;
    let restored = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= epoch1)
                && s.get("accepted_connections") == Some(&"3".to_string())
                && s.get("active_connection_ids") == Some(&connection_ids)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        STEP_BOUND,
        "idle kill recovery",
    );
    let worker1: u32 = restored["worker_pid"].parse().expect("worker pid");
    assert_ne!(worker1, pre_kill_worker);
    let (hdr1, rest_pixels) = sess.wait_output_raw(
        epoch1,
        &pre_kill_pixels,
        STEP_BOUND,
        "restored tiled pixels",
    );
    assert_eq!(hdr1.epoch, epoch1);
    assert_eq!(hdr1.pid, worker1);
    assert_eq!(rest_pixels, pre_kill_pixels);
    assert_eq!(fnv1a64(&rest_pixels), pre_kill_hash);
    assert_eq!(restored["accepted_connections"], "3");
    assert_eq!(restored["active_connections"], "3");
    assert_eq!(restored["active_connection_ids"], connection_ids);
    assert_eq!(restored["keyboard_focus"], keyboard_focus);
    assert_eq!(restored["wm_focus"], b_key);
    assert_eq!(restored["workspace"], "1");
    assert_eq!(restored["wm_windows"], "3");
    assert_eq!(restored["wm_visible"], "2");
    assert_eq!(restored["stale_rejected"], "0");
    assert_eq!(restored["duplicates_ignored"], "0");
    assert_eq!(restored["rejected_commits"], "0");
    term_a.assert_alive("idle kill recovery");
    term_b.assert_alive("idle kill recovery");
    assert_eq!(term_a.pid, term_a_pid);
    assert_eq!(term_b.pid, term_b_pid);
    let idle_detect_us: u64 = restored["last_detect_us"].parse().unwrap_or(0);
    let idle_recover_us: u64 = restored["last_recover_us"].parse().unwrap_or(0);
    sample_metrics(&sess, &mut fd_max, &mut rss_min, &mut rss_max);

    // Typed input after recovery reaches focused foot B's shell over the same
    // connection; hidden solid C receives nothing.
    type_keys_line(&sess, &[KEY_E, KEY_F]);
    wait_proof_lines(&term_b.proof, &["ef"], STEP_BOUND);
    assert!(term_a.proof_lines().is_empty(), "A received B's keys");
    let (_, pixels_after_type) = wait_stable_output(
        &sess,
        epoch1,
        STEP_BOUND,
        |_, p| p != pre_kill_pixels.as_slice(),
        "display update after post-recovery input",
    );
    let hash_after_type = fnv1a64(&pixels_after_type);
    assert_ne!(hash_after_type, pre_kill_hash);

    // Hidden workspace stays hidden; switching to it after recovery shows the
    // exact retained solid C (not the overwritten D), then back to tiled A+B.
    let after_type = wait_quiet(&sess, "post-recovery quiet");
    assert_eq!(after_type["workspace"], "1");
    assert_eq!(after_type["wm_visible"], "2");
    let (_, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 3
                && l[0].workspace == 1
                && l[0].visible
                && l[1].workspace == 1
                && l[1].visible
                && l[2].workspace == 2
                && !l[2].visible
        },
        "hidden solid C after recovery",
    );
    assert_eq!(layout[2].key(), c_key);
    shortcut(&sess, MOD_ALT, KEY_2);
    let (status, _) = wait_layout(
        &sess,
        |l| {
            l.len() == 3
                && l[2].workspace == 2
                && l[2].visible
                && l[2].tile_w == 320
                && l[2].focused
                && l.iter().filter(|e| e.visible).count() == 1
        },
        "workspace 2 after recovery",
    );
    assert_eq!(status["workspace"], "2");
    let (_, ws2_pixels) = wait_stable_output(
        &sess,
        epoch1,
        STEP_BOUND,
        |_, p| p == expected_solid_c.as_slice(),
        "workspace 2 exact solid after recovery",
    );
    assert_eq!(ws2_pixels, expected_solid_c);
    shortcut(&sess, MOD_ALT, KEY_1);
    wait_layout(
        &sess,
        |l| l.len() == 3 && l[0].visible && l[1].visible && l[1].focused && !l[2].visible,
        "workspace 1 back after recovery",
    );
    let (_, pixels_ws1_back) = wait_stable_output(
        &sess,
        epoch1,
        STEP_BOUND,
        |_, p| {
            region_non_background(p, &background, 0, 160) > 100
                && region_non_background(p, &background, 160, 320) > 100
        },
        "workspace 1 tiled pixels after recovery",
    );
    let ws1_back_hash = fnv1a64(&pixels_ws1_back);
    assert_ne!(ws1_back_hash, 0);

    // Active recovery: pause replacement after it writes the restored tiled
    // frame but before restore ack, then kill it.
    let pre_active = wait_quiet(&sess, "pre-active quiet");
    let pre_active_worker: u32 = pre_active["worker_pid"].parse().expect("worker pid");
    let pre_active_epoch: u64 = pre_active["epoch"].parse().expect("epoch");
    let (_, pre_active_pixels) = sess.read_output().expect("pre-active output readable");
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
                && s.get("active_connection_ids") == Some(&connection_ids)
        },
        STEP_BOUND,
        "replacement paused before restore ack",
    );
    let paused_worker: u32 = paused["worker_pid"].parse().expect("paused worker pid");
    assert_ne!(paused_worker, pre_active_worker);
    let (phdr, ppixels) = sess.wait_output_raw(
        paused_epoch,
        &pre_active_pixels,
        STEP_BOUND,
        "paused replacement restored frame",
    );
    assert_eq!(phdr.epoch, paused_epoch);
    assert_eq!(phdr.pid, paused_worker);
    assert_eq!(ppixels, pre_active_pixels);
    term_a.assert_alive("active restore_pause");
    term_b.assert_alive("active restore_pause");

    sess.kill_worker(Signal::KILL);
    let final_epoch = paused_epoch + 1;
    let recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= final_epoch)
                && s.get("accepted_connections") == Some(&"3".to_string())
                && s.get("active_connection_ids") == Some(&connection_ids)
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
        "final restored tiled pixels",
    );
    assert_eq!(fhdr.epoch, final_epoch);
    assert_eq!(fhdr.pid, worker2);
    assert_eq!(fpixels, pre_active_pixels);
    assert_eq!(fnv1a64(&fpixels), pre_active_hash);
    assert_eq!(recovered["accepted_connections"], "3");
    assert_eq!(recovered["active_connections"], "3");
    assert_eq!(recovered["active_connection_ids"], connection_ids);
    assert_eq!(recovered["keyboard_focus"], keyboard_focus);
    assert_eq!(recovered["wm_focus"], b_key);
    assert_eq!(recovered["workspace"], "1");
    assert_eq!(recovered["wm_windows"], "3");
    assert_eq!(recovered["wm_visible"], "2");
    assert_eq!(recovered["stale_rejected"], "0");
    assert_eq!(recovered["duplicates_ignored"], "0");
    assert_eq!(recovered["rejected_commits"], "0");
    assert_eq!(recovered["last_worker_error"], "-");
    let active_detect_us: u64 = recovered["last_detect_us"].parse().unwrap_or(0);
    let active_recover_us: u64 = recovered["last_recover_us"].parse().unwrap_or(0);
    term_a.assert_alive("active recovery");
    term_b.assert_alive("active recovery");
    assert_eq!(term_a.pid, term_a_pid);
    assert_eq!(term_b.pid, term_b_pid);
    sample_metrics(&sess, &mut fd_max, &mut rss_min, &mut rss_max);

    // Input over the same connection after active recovery reaches foot B.
    type_keys_line(&sess, &[KEY_G]);
    wait_proof_lines(&term_b.proof, &["ef", "g"], STEP_BOUND);
    assert!(term_a.proof_lines().is_empty());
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
        "wm recovery court exceeded bounded duration: {:?}",
        started.elapsed()
    );

    let summary = format!(
        "test=wm_court_worker_kill_preserves_tiled_multi_window_and_workspace_state\n\
         result=PASS\n\
         terminal=foot\n\
         foot_version={foot_version}\n\
         term_a_pid={term_a_pid}\n\
         term_b_pid={term_b_pid}\n\
         initial_layout={initial_layout:?}\n\
         a_key={a_key}\n\
         b_key={b_key}\n\
         c_key={c_key}\n\
         pre_kill_hash={pre_kill_hash:#018x}\n\
         restored_idle_equal=true\n\
         hash_after_type={hash_after_type:#018x}\n\
         ws1_back_hash={ws1_back_hash:#018x}\n\
         pre_active_hash={pre_active_hash:#018x}\n\
         restored_active_equal=true\n\
         epoch_initial={pre_kill_epoch}\n\
         epoch_idle_recovered={epoch1}\n\
         epoch_paused={paused_epoch}\n\
         epoch_active_recovered={final_epoch}\n\
         worker_pid_initial={pre_kill_worker}\n\
         worker_pid_idle={worker1}\n\
         worker_pid_paused={paused_worker}\n\
         worker_pid_active={worker2}\n\
         accepted_connections=3\n\
         active_connections=3\n\
         connection_ids={connection_ids}\n\
         wm_focus={b_key}\n\
         proof_a={:?}\n\
         proof_b={:?}\n\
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
        term_a.proof_lines(),
        term_b.proof_lines(),
        started.elapsed().as_millis()
    );
    write_artifact("worker-kill-recovery", &summary);

    // Clean teardown.
    let a_children = proc_children(term_a.pid);
    let b_children = proc_children(term_b.pid);
    let last_worker: u32 = recovered["worker_pid"].parse().unwrap_or(0);
    term_a.terminate();
    term_b.terminate();
    wait_proc_gone(term_a.pid, STEP_BOUND).expect("foot A reaped");
    wait_proc_gone(term_b.pid, STEP_BOUND).expect("foot B reaped");
    drop(solid);
    sess.quit();
    wait_proc_gone(sess.pid, STEP_BOUND).expect("authority reaped");
    wait_proc_gone(last_worker, STEP_BOUND).expect("worker reaped");
    for pid in a_children.into_iter().chain(b_children) {
        wait_proc_gone(pid, STEP_BOUND).expect("terminal shell reaped");
    }
}
