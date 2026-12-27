//! Executable court for the shared typed native command vocabulary and
//! essential compositor operations: ten workspaces, directional focus,
//! floating, fullscreen, close, reversible control-plane transactions,
//! worker recovery and fail-closed lock checks, using a real unmodified `foot`
//! terminal and deterministic SHM fixtures with an independent scalar pixel
//! oracle.
//!
//! `#[ignore]` in the default suite because it executes the pinned `foot`
//! binary; run with `./lab/run native-commands-court` (offline, bounded,
//! pinned lab image).

mod common;

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use common::{
    expected_empty_output, expected_solid_scene, parse_wm_layout, wait_until, LockFixtureClient,
    SessionProc, SolidLayer, WmFixtureClient, WmLayoutEntry,
};
use pikes::core::control::{ControlAction, ControlCommand, InspectTarget, JsonValue};
use pikes::core::wm::Direction;
use pikes::core::{OUTPUT_HEIGHT, OUTPUT_WIDTH};
use pikes::output::OutputHeader;
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const STEP_BOUND: Duration = Duration::from_secs(10);
const KEY_A: u32 = 30;
const KEY_B: u32 = 48;
const KEY_C: u32 = 46;
const KEY_RETURN: u32 = 28;
const KEY_0: u32 = 11;
const KEY_1: u32 = 2;
const KEY_LEFT: u32 = 105;
const KEY_RIGHT: u32 = 106;
const MOD_ALT: u32 = 8;
const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];

fn sh_quote(path: &Path) -> String {
    let s = path.to_string_lossy();
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn ctl_ok(sess: &SessionProc, command: &str) -> String {
    let response = sess.ctl(command);
    assert!(
        response.starts_with("ok"),
        "ctl {command:?} failed: {response}"
    );
    response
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

fn synth_modifiers(sess: &SessionProc, depressed: u32) {
    let response = ctl_ok(sess, &format!("synthetic-modifiers {depressed} 0 0 0"));
    assert!(
        response.contains("applied") || response.contains("no-focus"),
        "modifiers {depressed} unexpected: {response}"
    );
    thread::sleep(Duration::from_millis(2));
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

fn wait_fullscreen_configure(client: &mut WmFixtureClient, fullscreen: bool) {
    let deadline = Instant::now() + T;
    loop {
        client
            .pump(Duration::from_millis(5))
            .expect("pump configure");
        if client
            .toplevel_configures()
            .last()
            .is_some_and(|configure| configure.states.contains(&2) == fullscreen)
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for client configure fullscreen={fullscreen}"
        );
    }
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
                && s.get("wm_tx_pending").is_some_and(|v| v == "0")
                && s.get("scene_generation") == s.get("scene_acked_generation")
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

fn region_all_rect(pixels: &[u8], x: usize, y: usize, w: usize, h: usize, color: [u8; 4]) -> bool {
    let pixel = [color[0], color[1], color[2], 0xFF];
    for yy in y..y + h {
        for xx in x..x + w {
            let i = (yy * OUTPUT_WIDTH as usize + xx) * 4;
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

#[allow(dead_code)]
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

    fn wait_exit(&mut self, timeout: Duration) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => {
                    self.reaped = true;
                    return Ok(());
                }
                Ok(None) if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(10));
                }
                Ok(None) => return Err(format!("terminal {} did not exit", self.pid)),
                Err(e) => return Err(format!("terminal wait: {e}")),
            }
        }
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
    let script_text = format!(
        "#!/bin/sh\n\
         printf 'PIKES-TERMINAL-READY\\n'\n\
         while IFS= read -r line; do\n\
         \tprintf '%s\\n' \"$line\" >> {proof}\n\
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
        .stdout(Stdio::null())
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

fn wait_proc_gone(pid: u32, timeout: Duration) -> Result<(), String> {
    wait_until(
        || !Path::new(&format!("/proc/{pid}")).exists(),
        timeout,
        &format!("process {pid} gone"),
    )
}

fn wait_proof_line(path: &Path, expected: &str, timeout: Duration) {
    let result = wait_until(
        || {
            fs::read_to_string(path)
                .unwrap_or_default()
                .lines()
                .any(|line| line == expected)
        },
        timeout,
        "terminal proof line",
    );
    if let Err(e) = result {
        panic!(
            "{e}; proof={:?}",
            fs::read_to_string(path).unwrap_or_default()
        );
    }
}

fn u64_field(value: &JsonValue, name: &str) -> u64 {
    value
        .field(name)
        .and_then(JsonValue::as_u64)
        .unwrap_or_else(|| panic!("missing/non-u64 field {name}: {value:?}"))
}

fn bool_field(value: &JsonValue, name: &str) -> bool {
    value
        .field(name)
        .and_then(JsonValue::as_bool)
        .unwrap_or_else(|| panic!("missing/non-bool field {name}: {value:?}"))
}

fn str_field<'a>(value: &'a JsonValue, name: &str) -> &'a str {
    value
        .field(name)
        .and_then(JsonValue::as_str)
        .unwrap_or_else(|| panic!("missing/non-string field {name}: {value:?}"))
}

fn array_field<'a>(value: &'a JsonValue, name: &str) -> &'a [JsonValue] {
    value
        .field(name)
        .and_then(JsonValue::as_array)
        .unwrap_or_else(|| panic!("missing/non-array field {name}: {value:?}"))
}

fn inspect_workspace(sess: &SessionProc) -> JsonValue {
    sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Workspace,
    })
}

fn window_by_key<'a>(workspace: &'a JsonValue, key: &str) -> &'a JsonValue {
    array_field(workspace, "windows")
        .iter()
        .find(|window| window.field("key").and_then(JsonValue::as_str) == Some(key))
        .unwrap_or_else(|| panic!("window {key} missing: {workspace:?}"))
}

fn apply_action(sess: &SessionProc, action: ControlAction, l: u64, session: &str) -> JsonValue {
    sess.control_cmd(&ControlCommand::Apply {
        action,
        expected_layout_generation: l,
        expected_session_id: session.to_string(),
    })
}

fn validate_action(sess: &SessionProc, action: ControlAction, l: u64, session: &str) -> JsonValue {
    sess.control_cmd(&ControlCommand::Validate {
        action,
        expected_layout_generation: Some(l),
        expected_session_id: Some(session.to_string()),
    })
}

fn rollback_txn(sess: &SessionProc, txn: u64, l: u64, session: &str) -> JsonValue {
    sess.control_cmd(&ControlCommand::Rollback {
        txn,
        expected_layout_generation: l,
        expected_session_id: session.to_string(),
    })
}

fn write_artifact(name: &str, summary: &str) {
    for line in summary.lines() {
        println!("native-commands-court: {line}");
    }
    if let Some(dir) = std::env::var_os("PIKES_ARTIFACT_DIR") {
        let dir = PathBuf::from(dir);
        fs::create_dir_all(&dir).expect("create artifact dir");
        let path = dir.join(format!("native-commands-court-{name}.txt"));
        fs::write(&path, summary).expect("write native-commands court artifact");
        println!("native-commands-court artifact: {}", path.display());
    }
}

#[test]
#[ignore = "run via ./lab/run native-commands-court (requires foot and lock fixture in the pinned lab image)"]
fn native_commands_court_real_foot_deterministic_oracle_ten_workspaces_recovery() {
    let started = Instant::now();
    let foot_version = foot_version_string();
    let background = expected_empty_output();
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    wait_quiet(&sess, "native-commands initial quiet");
    let fd_initial = sess.fd_count();
    let mut fd_max = fd_initial;
    let mut rss_min = sess.rss_kib();
    let mut rss_max = rss_min;
    let mut sample = |sess: &SessionProc| {
        fd_max = fd_max.max(sess.fd_count());
        let rss = sess.rss_kib();
        rss_min = rss_min.min(rss);
        rss_max = rss_max.max(rss);
    };

    // --- Real unmodified foot terminal, typing proof and tiled with fixture ---
    let mut term = spawn_terminal(&sess, "term1");
    let (_, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 1
                && l[0].workspace == 1
                && l[0].visible
                && l[0].tile_w == OUTPUT_WIDTH
                && l[0].tile_h == OUTPUT_HEIGHT
                && l[0].configured_w == OUTPUT_WIDTH
                && l[0].configured_h == OUTPUT_HEIGHT
                && l[0].focused
                && l[0].src_w > 0
        },
        "foot full workspace 1",
    );
    let foot_key = layout[0].key();
    term.assert_alive("initial map");
    wait_stable_output(
        &sess,
        1,
        STEP_BOUND,
        |_, p| region_non_background(p, &background, 0, 320) > 100,
        "foot paints",
    );
    synth_key(&sess, KEY_A);
    synth_key(&sess, KEY_B);
    synth_key(&sess, KEY_C);
    synth_key(&sess, KEY_RETURN);
    wait_proof_line(&term.proof, "abc", T);

    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect A");
    a.commit_solid(COL_A, 320, 240, T).expect("A commit");
    let (status, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l[0].visible
                && l[1].visible
                && l[0].key() == foot_key
                && l[0].tile_w == 160
                && l[1].tile_w == 160
                && l[1].focused
                && l[1].configured_w == 160
                && l[0].configured_w == 160
        },
        "foot + deterministic A tiled",
    );
    let a_key = layout[1].key();
    assert_eq!(status["workspace_count"], "10");
    wait_stable_output(
        &sess,
        1,
        STEP_BOUND,
        |_, p| region_all_rect(p, 160, 0, 160, 240, COL_A),
        "right tile exact A",
    );
    // --- Physical bindings resolve implicit focus/workspace at dispatch time ---
    shortcut(&sess, MOD_ALT, KEY_LEFT);
    wait_layout(
        &sess,
        |entries| entries.iter().any(|e| e.key() == foot_key && e.focused),
        "implicit focus left foot",
    );
    shortcut(&sess, MOD_ALT, KEY_RIGHT);
    wait_layout(
        &sess,
        |entries| entries.iter().any(|e| e.key() == a_key && e.focused),
        "implicit focus right A",
    );
    // Alt+0 selects the tenth workspace; Alt+1 returns without losing state.
    shortcut(&sess, MOD_ALT, KEY_0);
    wait_layout(
        &sess,
        |entries| entries.iter().all(|e| !e.visible),
        "tenth workspace hides tiled windows",
    );
    shortcut(&sess, MOD_ALT, KEY_1);
    wait_layout(
        &sess,
        |entries| {
            entries
                .iter()
                .any(|e| e.key() == a_key && e.visible && e.focused)
                && entries
                    .iter()
                    .any(|e| e.key() == foot_key && e.visible && e.tile_w == 160)
        },
        "return to workspace 1 restores tiled focus",
    );
    let ws = inspect_workspace(&sess);
    assert_eq!(u64_field(&ws, "workspace_count"), 10);
    assert_eq!(u64_field(&ws, "workspace"), 1);
    let id_foot = u64_field(window_by_key(&ws, &foot_key), "window_id");
    let id_a = u64_field(window_by_key(&ws, &a_key), "window_id");
    let session = str_field(&ws, "authority_session_id").to_string();
    let mut l = u64_field(&ws, "layout_generation");
    let accepted_before = status["active_connection_ids"].clone();
    sample(&sess);

    // --- Ten workspaces: move A to workspace 10, switch, rollback ---
    let move_a = ControlAction::MoveWindow {
        window_id: id_a,
        target_workspace: 10,
        follow: false,
    };
    let validate = validate_action(&sess, move_a, l, &session);
    assert!(
        bool_field(&validate, "valid"),
        "validate move A ws10: {validate:?}"
    );
    let stale_l_gen = apply_action(&sess, move_a, l + 1, &session);
    assert!(!bool_field(&stale_l_gen, "ok"));
    assert_eq!(str_field(&stale_l_gen, "error"), "stale_layout_generation");
    let stale_session = apply_action(&sess, move_a, l, "wrongsession");
    assert!(!bool_field(&stale_session, "ok"));
    assert_eq!(str_field(&stale_session, "error"), "stale_session");
    let apply = apply_action(&sess, move_a, l, &session);
    assert!(bool_field(&apply, "ok"), "move A ws10: {apply:?}");
    let txn_move = u64_field(&apply, "txn");
    l += 1;
    wait_quiet(&sess, "quiet after move to ws10");
    wait_layout(
        &sess,
        |entries| entries.len() == 2 && entries[0].key() == foot_key && entries[0].visible,
        "foot alone on ws1",
    );
    let switch_10 = ControlAction::SwitchWorkspace {
        target_workspace: 10,
    };
    let apply = apply_action(&sess, switch_10, l, &session);
    assert!(bool_field(&apply, "ok"), "switch ws10: {apply:?}");
    let txn_switch = u64_field(&apply, "txn");
    l += 1;
    wait_quiet(&sess, "quiet after switch ws10");
    let expected_a_full = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_A,
    }]);
    wait_stable_output(
        &sess,
        1,
        STEP_BOUND,
        |_, p| p == expected_a_full.as_slice(),
        "workspace 10 exact A",
    );
    let ws10 = inspect_workspace(&sess);
    assert_eq!(u64_field(&ws10, "workspace"), 10);
    assert_eq!(str_field(&ws10, "focus"), a_key);
    let rb = rollback_txn(&sess, txn_switch, l, &session);
    assert!(bool_field(&rb, "ok"), "rollback switch: {rb:?}");
    l += 1;
    wait_quiet(&sess, "quiet after switch rollback");
    let rb = rollback_txn(&sess, txn_move, l, &session);
    assert!(bool_field(&rb, "ok"), "rollback move: {rb:?}");
    l += 1;
    wait_quiet(&sess, "quiet after move rollback");
    wait_stable_output(
        &sess,
        1,
        STEP_BOUND,
        |_, p| region_all_rect(p, 160, 0, 160, 240, COL_A),
        "foot+A after txn rollback",
    );

    // --- Float A over full tiled foot, worker recovery preserves pixels ---
    let float_a = ControlAction::ToggleFloat { window_id: id_a };
    let apply = apply_action(&sess, float_a, l, &session);
    assert!(bool_field(&apply, "ok"), "float A: {apply:?}");
    let txn_float = u64_field(&apply, "txn");
    l += 1;
    wait_quiet(&sess, "quiet after float A");
    wait_layout(
        &sess,
        |entries| {
            entries.iter().any(|e| {
                e.key() == a_key && e.x == 53 && e.y == 40 && e.tile_w == 213 && e.tile_h == 160
            }) && entries
                .iter()
                .any(|e| e.key() == foot_key && e.tile_w == 320 && e.tile_h == 240)
        },
        "A floating over full foot",
    );
    wait_stable_output(
        &sess,
        1,
        STEP_BOUND,
        |_, p| region_all_rect(p, 53, 40, 213, 160, COL_A),
        "floating A rect exact",
    );
    let ws_float = inspect_workspace(&sess);
    assert!(bool_field(window_by_key(&ws_float, &a_key), "floating"));
    let epoch_before = sess.epoch();
    sess.kill_worker(Signal::KILL);
    let recovered = sess.wait_status(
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
        "worker recovery while floating",
    );
    let recovered_epoch: u64 = recovered["epoch"].parse().expect("epoch");
    wait_stable_output(
        &sess,
        recovered_epoch,
        STEP_BOUND,
        |_, p| region_all_rect(p, 53, 40, 213, 160, COL_A),
        "floating A restored",
    );
    assert_eq!(
        sess.status()["active_connection_ids"],
        accepted_before,
        "accepted connection identities preserved across worker replacement"
    );
    wait_quiet(&sess, "quiet after floating recovery");
    let rb = rollback_txn(&sess, txn_float, l, &session);
    assert!(bool_field(&rb, "ok"), "rollback float: {rb:?}");
    l += 1;
    wait_quiet(&sess, "quiet after float rollback");
    wait_layout(
        &sess,
        |entries| {
            entries.len() == 2
                && entries.iter().any(|e| e.key() == a_key && e.tile_w == 160)
                && entries
                    .iter()
                    .any(|e| e.key() == foot_key && e.tile_w == 160)
        },
        "A tiled again",
    );

    // --- Fullscreen A, worker recovery, rollback exact pixels ---
    let full_a = ControlAction::ToggleFullscreen { window_id: id_a };
    let apply = apply_action(&sess, full_a, l, &session);
    assert!(bool_field(&apply, "ok"), "fullscreen A: {apply:?}");
    let txn_full = u64_field(&apply, "txn");
    l += 1;
    wait_quiet(&sess, "quiet after fullscreen A");
    wait_stable_output(
        &sess,
        1,
        STEP_BOUND,
        |_, p| p == expected_a_full.as_slice(),
        "fullscreen A covers output",
    );
    let epoch_before = sess.epoch();
    sess.kill_worker(Signal::KILL);
    let recovered = sess.wait_status(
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
        "worker recovery while fullscreen",
    );
    let recovered_epoch: u64 = recovered["epoch"].parse().expect("epoch");
    wait_stable_output(
        &sess,
        recovered_epoch,
        STEP_BOUND,
        |_, p| p == expected_a_full.as_slice(),
        "fullscreen A restored",
    );
    wait_quiet(&sess, "quiet after fullscreen recovery");
    let ws_full = inspect_workspace(&sess);
    assert!(bool_field(window_by_key(&ws_full, &a_key), "fullscreen"));
    assert_eq!(layout_gen(&ws_full), l);
    let rb = rollback_txn(&sess, txn_full, l, &session);
    assert!(bool_field(&rb, "ok"), "rollback fullscreen: {rb:?}");
    l += 1;
    wait_quiet(&sess, "quiet after fullscreen rollback");
    wait_stable_output(
        &sess,
        1,
        STEP_BOUND,
        |_, p| region_all_rect(p, 160, 0, 160, 240, COL_A),
        "tiled A after fullscreen rollback",
    );
    assert_eq!(layout_gen(&inspect_workspace(&sess)), l);

    // --- Client-requested set/unset_fullscreen maps to the shared command ---
    a.set_fullscreen_request();
    wait_layout(
        &sess,
        |entries| {
            entries.iter().any(|e| {
                e.key() == a_key && e.x == 0 && e.y == 0 && e.tile_w == 320 && e.tile_h == 240
            })
        },
        "client set_fullscreen geometry",
    );
    wait_fullscreen_configure(&mut a, true);
    wait_stable_output(
        &sess,
        1,
        STEP_BOUND,
        |_, p| p == expected_a_full.as_slice(),
        "client set_fullscreen covers output",
    );
    let ws_client_full = inspect_workspace(&sess);
    assert!(bool_field(
        window_by_key(&ws_client_full, &a_key),
        "fullscreen"
    ));
    a.unset_fullscreen_request();
    wait_layout(
        &sess,
        |entries| {
            entries
                .iter()
                .any(|e| e.key() == a_key && e.tile_w == 160 && e.focused)
                && entries
                    .iter()
                    .any(|e| e.key() == foot_key && e.tile_w == 160)
        },
        "client unset_fullscreen restores tiling",
    );
    wait_fullscreen_configure(&mut a, false);
    wait_stable_output(
        &sess,
        1,
        STEP_BOUND,
        |_, p| region_all_rect(p, 160, 0, 160, 240, COL_A),
        "client unset_fullscreen restores pixels",
    );
    let ws_client_restored = inspect_workspace(&sess);
    assert!(!bool_field(
        window_by_key(&ws_client_restored, &a_key),
        "fullscreen"
    ));
    l = layout_gen(&ws_client_restored);

    // --- Directional focus and lock rejection ---
    let focus_left = ControlAction::FocusDirection {
        window_id: id_a,
        direction: Direction::Left,
    };
    let apply = apply_action(&sess, focus_left, l, &session);
    assert!(bool_field(&apply, "ok"), "focus left: {apply:?}");
    let txn_focus = u64_field(&apply, "txn");
    l += 1;
    wait_layout(
        &sess,
        |l| l.iter().any(|e| e.key() == foot_key && e.focused),
        "focus foot left",
    );
    let rb = rollback_txn(&sess, txn_focus, l, &session);
    assert!(bool_field(&rb, "ok"), "rollback focus: {rb:?}");
    wait_layout(
        &sess,
        |l| l.iter().any(|e| e.key() == a_key && e.focused),
        "focus A restored",
    );

    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock fixture client");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
        },
        T,
        "locked",
    );
    let locked_ws = inspect_workspace(&sess);
    let l_locked = u64_field(&locked_ws, "layout_generation");
    let locked_session = str_field(&locked_ws, "authority_session_id").to_string();
    let locked = apply_action(
        &sess,
        ControlAction::ToggleFloat { window_id: id_a },
        l_locked,
        &locked_session,
    );
    assert!(!bool_field(&locked, "ok"));
    assert_eq!(str_field(&locked, "error"), "locked");
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "unlocked")
                && s.get("locked").is_some_and(|v| v == "0")
        },
        T,
        "unlocked",
    );
    wait_quiet(&sess, "quiet after unlock");
    let after_lock = inspect_workspace(&sess);
    assert!(!bool_field(window_by_key(&after_lock, &a_key), "floating"));
    l = u64_field(&after_lock, "layout_generation");

    // --- Close real foot via explicit control action: foot exits itself ---
    let close_foot = ControlAction::CloseWindow { window_id: id_foot };
    let apply = apply_action(&sess, close_foot, l, &session);
    assert!(bool_field(&apply, "ok"), "close foot: {apply:?}");
    assert_eq!(str_field(&apply, "status"), "close_requested");
    assert!(!bool_field(&apply, "reversible"));
    term.wait_exit(STEP_BOUND)
        .expect("foot exits on xdg_toplevel.close");
    wait_proc_gone(term.pid, STEP_BOUND).expect("foot process gone");
    wait_quiet(&sess, "foot gone");
    wait_stable_output(
        &sess,
        1,
        STEP_BOUND,
        |_, p| p == expected_a_full.as_slice(),
        "A full after real foot close",
    );
    let ws_after_foot = inspect_workspace(&sess);
    assert_eq!(array_field(&ws_after_foot, "windows").len(), 1);
    assert!(
        layout_gen(&ws_after_foot) > l,
        "foot unmap advances layout generation from {l} to {}",
        layout_gen(&ws_after_foot)
    );

    // --- Close deterministic A ignored: state remains, rollback irreversible ---
    l = layout_gen(&ws_after_foot);
    let scene_before = u64_field(
        &sess.control_cmd(&ControlCommand::Inspect {
            target: InspectTarget::Scene,
        }),
        "scene_generation",
    );
    let close_a = ControlAction::CloseWindow { window_id: id_a };
    let apply = apply_action(&sess, close_a, l, &session);
    assert!(bool_field(&apply, "ok"), "close A: {apply:?}");
    assert_eq!(str_field(&apply, "status"), "close_requested");
    assert_eq!(u64_field(&apply, "scene_generation"), scene_before);
    let txn_close = u64_field(&apply, "txn");
    a.wait_close(T).expect("A receives close request");
    assert_eq!(a.close_count(), 1);
    let ws_closed = inspect_workspace(&sess);
    assert_eq!(array_field(&ws_closed, "windows").len(), 1);
    let rb = rollback_txn(&sess, txn_close, l, &session);
    assert!(!bool_field(&rb, "ok"));
    assert_eq!(str_field(&rb, "error"), "irreversible_transaction");
    a.destroy_surface().expect("A destroys toplevel");
    wait_quiet(&sess, "A destroyed");
    wait_stable_output(
        &sess,
        1,
        STEP_BOUND,
        |_, p| p == expected_empty_output().as_slice(),
        "empty output after A destroy",
    );
    sample(&sess);
    assert!(
        fd_max <= fd_initial + 96,
        "authority FD max {fd_max} exceeded bound (initial {fd_initial})"
    );
    assert!(
        rss_max <= 64 * 1024,
        "authority RSS max {rss_max} KiB exceeded bound"
    );
    let status_final = wait_quiet(&sess, "final quiet");
    assert_eq!(status_final["wm_windows"], "0");
    assert_eq!(status_final["workspace_count"], "10");
    assert_eq!(status_final["workspace"], "1");

    let summary = format!(
        "court=native-commands-court\n\
         result=PASS\n\
         backend=software-headless\n\
         foot_version={foot_version}\n\
         workspaces=10\n\
         foot_terminal_typing=abc\n\
         foot_close_honored=yes\n\
         deterministic_close_ignored_then_destroy=yes\n\
         float_geometry=53,40,213x160\n\
         fullscreen_geometry=0,0,320x240\n\
         directional_focus=left\n\
         worker_kill_recovery=floating,fullscreen\n\
         accepted_connection_ids_preserved=true\n\
         rollback=move,switch,float,fullscreen,focus\n\
         close_rollback=irreversible_transaction\n\
         locked_commands_rejected=yes\n\
         authority_fd_initial={fd_initial}\n\
         authority_fd_max={fd_max}\n\
         authority_rss_min_kib={rss_min}\n\
         authority_rss_max_kib={rss_max}\n\
         duration_ms={}\n",
        started.elapsed().as_millis()
    );
    write_artifact("summary", &summary);
    term.terminate();
    sess.quit();
}

fn layout_gen(workspace: &JsonValue) -> u64 {
    u64_field(workspace, "layout_generation")
}
