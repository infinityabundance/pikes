//! Executable P1 native AI-interaction vertical-slice court:
//! real unmodified `foot` terminal and deterministic SHM fixtures under the
//! `--wm` authority exercising the canonical control protocol end to end
//! (capabilities/inspect/validate/apply/events/rollback), generation-checked
//! atomic layout transactions, separate applied vs presented-verified
//! milestones, reversible rollback with byte-exact pixels after worker
//! recovery, policy rejection, hostile request bounds and stalled control
//! reader fairness.
//!
//! `#[ignore]` in the default suite because the first test executes the pinned
//! `foot` binary; run with `./lab/run control-plane-court` (offline, bounded,
//! pinned lab image).

mod common;

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use common::{
    expected_empty_output, expected_solid_scene, run_pikes_cli, wait_until, LockFixtureClient,
    SessionProc, SolidLayer, WmFixtureClient,
};
use pikes::core::control::{
    parse_json, validate_response_envelope, ControlAction, ControlCommand, InspectTarget, JsonValue,
};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const BOUND: Duration = Duration::from_secs(2);
const KEY_X: u32 = 45;
const KEY_RETURN: u32 = 28;
const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];
const MAX_RESPONSE: usize = 32 * 1024;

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
        .unwrap_or_else(|| panic!("window {key} missing from inspect workspace: {workspace:?}"))
}

fn events_since(sess: &SessionProc, since: u64) -> JsonValue {
    sess.control_cmd(&ControlCommand::Events { since })
}

fn wait_quiet(sess: &SessionProc, what: &str) -> BTreeMap<String, String> {
    let status = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        T,
        what,
    );
    wait_until(
        || {
            let scene = sess.control_cmd(&ControlCommand::Inspect {
                target: InspectTarget::Scene,
            });
            u64_field(&scene, "scene_acked_generation") >= u64_field(&scene, "scene_generation")
        },
        T,
        "scene ack watermark",
    )
    .unwrap_or_else(|e| panic!("{what}: {e}"));
    status
}

fn wait_event<F: FnMut(&JsonValue) -> bool>(
    sess: &SessionProc,
    since: u64,
    mut predicate: F,
    what: &str,
) -> JsonValue {
    let deadline = Instant::now() + T;
    loop {
        let response = events_since(sess, since);
        for event in array_field(&response, "events") {
            if predicate(event) {
                return event.clone();
            }
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for event {what}; last={response:?}"
        );
        thread::sleep(Duration::from_millis(2));
    }
}

fn cli_json(args: &[&str], runtime_dir: &Path) -> (bool, String, JsonValue) {
    let runtime = runtime_dir.to_str().expect("runtime dir utf8");
    let mut full = args.to_vec();
    full.push("--runtime-dir");
    full.push(runtime);
    full.push("--json");
    let (ok, stdout, stderr) = run_pikes_cli(&full);
    assert!(
        stdout.starts_with('{'),
        "CLI did not emit canonical JSON: args={args:?} stdout={stdout:?} stderr={stderr:?}"
    );
    validate_response_envelope(&stdout).expect("canonical CLI envelope");
    let value = parse_json(&stdout, MAX_RESPONSE).expect("CLI JSON");
    (ok, stdout, value)
}

fn sh_quote(path: &Path) -> String {
    let s = path.to_string_lossy();
    format!("'{}'", s.replace('\'', "'\\''"))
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
    fn log_text(&self) -> String {
        fs::read_to_string(&self.log_path).unwrap_or_default()
    }

    fn assert_alive(&mut self, context: &str) {
        assert!(
            matches!(self.child.try_wait(), Ok(None)),
            "terminal process {} exited during {context}; log={:?}",
            self.pid,
            self.log_text()
        );
    }

    fn terminate(&mut self) {
        if !self.reaped {
            let _ = self.child.kill();
            let _ = self.child.wait();
            self.reaped = true;
        }
    }
}

impl Drop for TermProc {
    fn drop(&mut self) {
        self.terminate();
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

fn wait_proof_contains(path: &Path, needle: &str, timeout: Duration) {
    wait_until(
        || {
            fs::read_to_string(path)
                .unwrap_or_default()
                .lines()
                .any(|line| line.contains(needle))
        },
        timeout,
        &format!("proof contains {needle:?}"),
    )
    .unwrap_or_else(|e| panic!("{e}; proof={:?}", fs::read_to_string(path)));
}

/// Read the output only after explicit authority presentation evidence: the
/// running worker acknowledged the current scene generation and inspect reports
/// presented_worker_confirmed for that exact generation. No sleeps/stability
/// sampling are used.
fn read_presented_output(sess: &SessionProc, what: &str) -> Vec<u8> {
    wait_quiet(sess, what);
    wait_until(
        || {
            let scene = sess.control_cmd(&ControlCommand::Inspect {
                target: InspectTarget::Scene,
            });
            u64_field(&scene, "scene_acked_generation") >= u64_field(&scene, "scene_generation")
                && u64_field(&scene, "presentation_seq") > 0
                && str_field(&scene, "confirmation_level") == "presented_worker_confirmed"
        },
        T,
        &format!("explicit presentation evidence for {what}"),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    wait_until(
        || sess.read_output().is_some(),
        T,
        &format!("published output for {what}"),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    sess.read_output().expect("published output").1
}

fn key_press_release(sess: &SessionProc, keycode: u32) {
    for direction in ["pressed", "released"] {
        let deadline = Instant::now() + BOUND;
        loop {
            let response = sess.ctl(&format!("synthetic-key {keycode} {direction}"));
            if response.starts_with("ok") {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "synthetic key {keycode} {direction} failed: {response:?}"
            );
            thread::sleep(Duration::from_millis(2));
        }
    }
}

#[ignore = "run via ./lab/run control-plane-court (requires foot in the pinned lab image)"]
#[test]
fn control_plane_court_real_foot_reversible_slice_and_worker_recovery() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    wait_quiet(&sess, "initial quiet");
    let background = expected_empty_output();
    let mut term = spawn_terminal(&sess, "foot-a");
    let workspace = {
        let deadline = Instant::now() + T;
        loop {
            let workspace = inspect_workspace(&sess);
            let windows = array_field(&workspace, "windows");
            if windows.len() == 1
                && bool_field(&windows[0], "visible")
                && bool_field(&windows[0], "focused")
                && u64_field(&windows[0], "width") == 320
                && u64_field(&windows[0], "height") == 240
            {
                break workspace;
            }
            assert!(
                Instant::now() < deadline,
                "timeout waiting for real foot mapped: {workspace:?}"
            );
            thread::sleep(Duration::from_millis(5));
        }
    };
    let windows = array_field(&workspace, "windows");
    assert_eq!(str_field(&windows[0], "app_id"), "foot");
    assert!(!str_field(&windows[0], "title").is_empty());
    let key = str_field(&windows[0], "key").to_string();
    let window_id = u64_field(&windows[0], "window_id");
    term.assert_alive("initial mapping");
    let pixels_before = read_presented_output(&sess, "foot initial frame");
    assert_ne!(pixels_before, background);

    // Capabilities via CLI and stalled partial control readers do not block
    // input delivery or presentation.
    let (cli_ok, _, caps) = cli_json(&["capabilities"], &sess.runtime_dir);
    assert!(cli_ok);
    assert_eq!(str_field(&caps, "protocol"), "pikes-control");
    assert_eq!(u64_field(&caps, "protocol_version"), 3);
    let ctl_path = sess.runtime_dir.join("ctl.sock");
    let mut partials = Vec::new();
    for _ in 0..6 {
        let mut stream = UnixStream::connect(&ctl_path).expect("connect partial control reader");
        stream
            .write_all(b"control {\"op\":\"inspect\",\"target\":")
            .expect("write partial control line");
        stream.flush().expect("flush partial control line");
        partials.push(stream);
    }
    let start = Instant::now();
    key_press_release(&sess, KEY_X);
    key_press_release(&sess, KEY_RETURN);
    wait_proof_contains(&term.proof, "x", BOUND);
    assert!(
        start.elapsed() < BOUND,
        "input delayed by partial control readers: {:?}",
        start.elapsed()
    );
    drop(partials);
    wait_until(
        || sess.status().get("control_pending") == Some(&"0".to_string()),
        T,
        "partial control readers reaped",
    )
    .expect("control pending reaped");
    wait_quiet(&sess, "quiet after typing");
    let workspace = inspect_workspace(&sess);
    let windows = array_field(&workspace, "windows");
    assert_eq!(windows.len(), 1);
    assert_eq!(str_field(&windows[0], "key"), key);
    assert!(bool_field(&windows[0], "visible"));
    assert!(bool_field(&windows[0], "focused"));
    let pixels_before = read_presented_output(&sess, "foot frame before transaction");

    // Inspect all targets with --explain typed evidence.
    let scene = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Scene,
    });
    let surface = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Surface {
            surface: pikes::core::control::parse_surface_ref(&key).expect("surface key"),
            explain: true,
        },
    });
    assert!(bool_field(&surface, "tracked"));
    let explain = surface.field("explain").expect("explain");
    assert!(bool_field(explain, "present_verified"));
    assert!(bool_field(explain, "tile_rect_verified"));
    assert!(bool_field(explain, "buffer_verified"));
    assert!(array_field(explain, "decision_codes")
        .iter()
        .any(|code| code.as_str() == Some("present_verified")));
    let g0 = u64_field(&workspace, "authority_state_generation");
    let l0 = u64_field(&workspace, "layout_generation");
    let session_id = str_field(&workspace, "authority_session_id").to_string();
    assert_eq!(session_id, sess.status()["authority_session_id"]);
    assert_eq!(u64_field(&scene, "authority_state_generation"), g0);
    assert_eq!(u64_field(&scene, "layout_generation"), l0);
    assert_eq!(str_field(&scene, "authority_session_id"), session_id);
    let action = ControlAction::MoveWindow {
        window_id,
        target_workspace: 2,
        follow: false,
    };

    // Validate dry-run, stale rejection, atomic apply and applied vs presented.
    let validate = sess.control_cmd(&ControlCommand::Validate {
        action,
        expected_layout_generation: Some(l0),
        expected_session_id: Some(session_id.clone()),
    });
    assert!(bool_field(&validate, "valid"));
    let predicted_layout = u64_field(&validate, "predicted_layout_generation");
    assert_eq!(predicted_layout, l0 + 1);
    let predicted_generation = u64_field(&validate, "predicted_authority_state_generation");
    assert!(predicted_generation > g0 && predicted_generation <= g0 + 2);
    let delta = validate.field("delta").expect("delta");
    assert_eq!(str_field(delta, "moved_window"), key);
    assert_eq!(u64_field(delta, "moved_window_id"), window_id);
    assert_eq!(u64_field(delta, "to_workspace"), 2);
    assert_eq!(inspect_workspace(&sess), workspace);

    let seq_before = u64_field(&events_since(&sess, 0), "newest_sequence");
    let stale = sess.control_cmd(&ControlCommand::Apply {
        action,
        expected_layout_generation: l0 - 1,
        expected_session_id: session_id.clone(),
    });
    assert!(!bool_field(&stale, "ok"));
    assert_eq!(str_field(&stale, "error"), "stale_layout_generation");
    assert_eq!(inspect_workspace(&sess), workspace);

    let apply = sess.control_cmd(&ControlCommand::Apply {
        action,
        expected_layout_generation: l0,
        expected_session_id: session_id.clone(),
    });
    assert!(bool_field(&apply, "ok"));
    let txn = u64_field(&apply, "txn");
    assert_eq!(txn, 1);
    assert_eq!(
        u64_field(&apply, "committed_authority_state_generation"),
        predicted_generation
    );
    assert_eq!(
        u64_field(&apply, "committed_layout_generation"),
        predicted_layout
    );
    assert!(
        str_field(&apply, "confirmation_level") == "accepted"
            || str_field(&apply, "confirmation_level") == "presented_worker_confirmed"
    );
    assert!(!bool_field(&apply, "scanout_kernel_confirmed"));
    let scene_generation = u64_field(&apply, "scene_generation");
    wait_event(
        &sess,
        seq_before,
        |event| {
            event.field("kind").and_then(JsonValue::as_str) == Some("control_transaction")
                && event.field("outcome").and_then(JsonValue::as_str) == Some("applied")
                && event.field("txn").and_then(JsonValue::as_u64) == Some(txn)
        },
        "applied milestone",
    );
    let presented = wait_event(
        &sess,
        seq_before,
        |event| {
            event.field("kind").and_then(JsonValue::as_str) == Some("control_transaction_presented")
                && event.field("txn").and_then(JsonValue::as_u64) == Some(txn)
                && event
                    .field("acked_scene_generation")
                    .and_then(JsonValue::as_u64)
                    .is_some_and(|acked| acked >= scene_generation)
        },
        "presented verified milestone",
    );
    assert_eq!(str_field(&presented, "action"), "layout.move_window");
    let workspace_moved = inspect_workspace(&sess);
    assert!(matches!(
        workspace_moved.field("focus"),
        Some(JsonValue::Null)
    ));
    let hidden = array_field(&workspace_moved, "windows")
        .iter()
        .find(|window| str_field(window, "key") == key)
        .expect("foot window");
    assert_eq!(u64_field(hidden, "window_id"), window_id);
    assert_eq!(u64_field(hidden, "workspace"), 2);
    assert!(!bool_field(hidden, "visible"));
    let surface_hidden = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Surface {
            surface: pikes::core::control::parse_surface_ref(&key).expect("surface key"),
            explain: true,
        },
    });
    let hidden_explain = surface_hidden.field("explain").expect("explain");
    assert_eq!(
        str_field(hidden_explain, "hidden_reason"),
        "hidden_workspace"
    );
    assert!(!bool_field(hidden_explain, "present_verified"));
    sess.wait_output_raw(1, &background, T, "foot hidden background");

    // Worker kill/recovery while the transaction is applied preserves state.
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
        "worker recovery while moved",
    );
    let recovered_epoch: u64 = recovered["epoch"].parse().expect("epoch");
    sess.wait_output_raw(
        recovered_epoch,
        &background,
        T,
        "restored hidden-scene background",
    );
    let workspace_recovered = inspect_workspace(&sess);
    let hidden = array_field(&workspace_recovered, "windows")
        .iter()
        .find(|window| str_field(window, "key") == key)
        .expect("foot window after recovery");
    assert_eq!(u64_field(hidden, "workspace"), 2);
    assert!(!bool_field(hidden, "visible"));
    let l_recovered = u64_field(&workspace_recovered, "layout_generation");
    assert_eq!(l_recovered, predicted_layout);

    // Rollback restores the original workspace/order/focus and exact foot
    // pixels after worker recovery.
    let (rollback_ok, _, rollback) = cli_json(
        &[
            "rollback",
            &txn.to_string(),
            "--if-layout-gen",
            &l_recovered.to_string(),
            "--session",
            &session_id,
        ],
        &sess.runtime_dir,
    );
    assert!(rollback_ok);
    assert!(bool_field(&rollback, "ok"));
    assert_eq!(str_field(&rollback, "status"), "rolled_back");
    assert_eq!(u64_field(&rollback, "rolled_back_txn"), txn);
    let new_txn = u64_field(&rollback, "txn");
    assert_eq!(new_txn, 2);
    let rollback_scene_generation = u64_field(&rollback, "scene_generation");
    wait_event(
        &sess,
        seq_before,
        |event| {
            event.field("kind").and_then(JsonValue::as_str) == Some("control_transaction_presented")
                && event.field("txn").and_then(JsonValue::as_u64) == Some(new_txn)
                && event
                    .field("acked_scene_generation")
                    .and_then(JsonValue::as_u64)
                    .is_some_and(|acked| acked >= rollback_scene_generation)
        },
        "rollback presented verified milestone",
    );
    wait_event(
        &sess,
        seq_before,
        |event| {
            event.field("kind").and_then(JsonValue::as_str) == Some("control_rollback")
                && event.field("outcome").and_then(JsonValue::as_str) == Some("rolled_back")
                && event.field("target_txn").and_then(JsonValue::as_u64) == Some(txn)
        },
        "rollback milestone",
    );
    let restored = inspect_workspace(&sess);
    assert_eq!(str_field(&restored, "focus"), key);
    let restored_window = array_field(&restored, "windows")
        .iter()
        .find(|window| str_field(window, "key") == key)
        .expect("foot window restored");
    assert_eq!(u64_field(restored_window, "workspace"), 1);
    assert!(bool_field(restored_window, "visible"));
    assert!(bool_field(restored_window, "focused"));
    let restored_pixels = read_presented_output(&sess, "rollback foot pixels");
    assert_eq!(restored_pixels, pixels_before);
    term.assert_alive("after rollback");
    // Malformed/unknown control requests are bounded and do not panic.
    for (request, error) in [
        (
            "{\"op\":\"inspect\",\"target\":\"scene\",\"extra\":1}",
            "invalid_request",
        ),
        (
            "{\"op\":\"apply\",\"action\":{\"action\":\"config.set\"},\"expected_layout_generation\":0}",
            "unsupported_action",
        ),
    ] {
        let response = sess.control(request);
        assert!(response.len() <= 16 * 1024);
        let value = parse_json(&response, MAX_RESPONSE).expect("bounded error JSON");
        assert!(!bool_field(&value, "ok"));
        assert_eq!(str_field(&value, "error"), error);
    }
    assert_eq!(sess.status()["phase"], "running");
    term.terminate();
    sess.quit();
}

fn expected_ab() -> Vec<u8> {
    expected_solid_scene(&[
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 160,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_A,
        },
        SolidLayer {
            x: 160,
            y: 0,
            tile_w: 160,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_B,
        },
    ])
}

fn expected_a() -> Vec<u8> {
    expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_A,
    }])
}

#[ignore = "run via ./lab/run control-plane-court (deterministic fixtures; no foot required)"]
#[test]
fn control_plane_court_deterministic_fixtures_recovery_supersession_and_bounds() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    wait_quiet(&sess, "initial quiet");
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.set_title("fixture-alpha");
    a.set_app_id("pikes.alpha");
    a.commit_solid(COL_A, 320, 240, T).expect("a commit");
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
    b.set_title("fixture-beta");
    b.set_app_id("pikes.beta");
    b.commit_solid(COL_B, 320, 240, T).expect("b commit");
    let expected_ab = expected_ab();
    sess.wait_output_raw(1, &expected_ab, T, "A+B tiled");
    wait_quiet(&sess, "two-window quiet");
    let workspace0 = inspect_workspace(&sess);
    let key_b = str_field(&array_field(&workspace0, "windows")[1], "key").to_string();
    let id_a = u64_field(&array_field(&workspace0, "windows")[0], "window_id");
    let id_b = u64_field(&array_field(&workspace0, "windows")[1], "window_id");
    let l0 = u64_field(&workspace0, "layout_generation");
    let seq_before = u64_field(&events_since(&sess, 0), "newest_sequence");

    // Validate/apply/rollback with exact pixel oracle across recovery.
    let session_id = str_field(&workspace0, "authority_session_id").to_string();
    let move_b = ControlAction::MoveWindow {
        window_id: id_b,
        target_workspace: 3,
        follow: false,
    };
    let validate = sess.control_cmd(&ControlCommand::Validate {
        action: move_b,
        expected_layout_generation: Some(l0),
        expected_session_id: Some(session_id.clone()),
    });
    assert!(bool_field(&validate, "valid"));
    let apply = sess.control_cmd(&ControlCommand::Apply {
        action: move_b,
        expected_layout_generation: l0,
        expected_session_id: session_id.clone(),
    });
    assert!(bool_field(&apply, "ok"));
    let txn = u64_field(&apply, "txn");
    assert_eq!(txn, 1);
    let after_move_layout = u64_field(&apply, "committed_layout_generation");
    assert_eq!(after_move_layout, l0 + 1);
    wait_quiet(&sess, "quiet after move");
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
        "worker recovery after deterministic move",
    );
    let recovered_epoch: u64 = recovered["epoch"].parse().expect("epoch");
    let expected_a = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_A,
    }]);
    sess.wait_output_raw(recovered_epoch, &expected_a, T, "recovered single A");
    let workspace_moved = inspect_workspace(&sess);
    let l_recovered = u64_field(&workspace_moved, "layout_generation");
    assert_eq!(l_recovered, after_move_layout);
    let rollback = sess.control_cmd(&ControlCommand::Rollback {
        txn,
        expected_layout_generation: l_recovered,
        expected_session_id: session_id.clone(),
    });
    assert!(bool_field(&rollback, "ok"));
    wait_quiet(&sess, "quiet after rollback");
    sess.wait_output_raw(1, &expected_ab, T, "rollback exact A+B");
    let restored = inspect_workspace(&sess);
    assert_eq!(str_field(&restored, "focus"), key_b);
    assert_eq!(array_field(&restored, "windows").len(), 2);

    // Second superseding transaction rejects rollback of the first.
    let l = u64_field(&inspect_workspace(&sess), "layout_generation");
    let apply2 = sess.control_cmd(&ControlCommand::Apply {
        action: ControlAction::MoveWindow {
            window_id: id_b,
            target_workspace: 2,
            follow: false,
        },
        expected_layout_generation: l,
        expected_session_id: session_id.clone(),
    });
    assert!(bool_field(&apply2, "ok"));
    let txn2 = u64_field(&apply2, "txn");
    wait_quiet(&sess, "quiet after apply2");
    let l = u64_field(&inspect_workspace(&sess), "layout_generation");
    let apply3 = sess.control_cmd(&ControlCommand::Apply {
        action: ControlAction::MoveWindow {
            window_id: id_a,
            target_workspace: 3,
            follow: false,
        },
        expected_layout_generation: l,
        expected_session_id: session_id.clone(),
    });
    assert!(bool_field(&apply3, "ok"));
    wait_quiet(&sess, "quiet after apply3");
    let l = u64_field(&inspect_workspace(&sess), "layout_generation");
    let superseded = sess.control_cmd(&ControlCommand::Rollback {
        txn: txn2,
        expected_layout_generation: l,
        expected_session_id: session_id.clone(),
    });
    assert!(!bool_field(&superseded, "ok"));
    assert_eq!(str_field(&superseded, "error"), "transaction_superseded");

    // Bounded response limits and hostile/oversized requests.
    for target in [
        InspectTarget::Workspace,
        InspectTarget::Scene,
        InspectTarget::Renderer,
        InspectTarget::Resources,
        InspectTarget::Policies,
        InspectTarget::Recovery,
        InspectTarget::Metrics,
        InspectTarget::Surface {
            surface: pikes::core::control::parse_surface_ref(&key_b).expect("surface b"),
            explain: true,
        },
    ] {
        let raw = sess.control(&ControlCommand::Inspect { target }.render_request_json());
        assert!(raw.len() <= 32 * 1024, "inspect response over bound");
        validate_response_envelope(&raw).expect("canonical inspect envelope");
    }
    for request in [
        "{\"op\":\"events\",\"since\":1,\"extra\":true}",
        "{\"op\":\"validate\",\"action\":{\"action\":\"layout.move_window\",\"window_id\":1,\"target_workspace\":11}}",
        "{\"op\":\"inspect\",\"target\":\"surface\",\"surface\":\"bad\"}",
        "{\"op\":\"apply\",\"action\":{\"action\":\"config.set\"},\"expected_layout_generation\":0}",
        "malformed",
    ] {
        let response = sess.control(request);
        let value = parse_json(&response, MAX_RESPONSE).expect("bounded error JSON");
        assert!(!bool_field(&value, "ok"));
        assert!(response.len() <= 16 * 1024);
    }
    // Raw oversized control line is rejected by the existing bounded line cap.
    let mut oversized = UnixStream::connect(sess.runtime_dir.join("ctl.sock"))
        .expect("connect oversized control reader");
    oversized
        .write_all(&[b'A'; 512])
        .expect("write oversized control line");
    oversized.flush().expect("flush oversized control line");
    let _ = oversized.shutdown(std::net::Shutdown::Write);
    let mut response = [0u8; 128];
    oversized
        .set_read_timeout(Some(BOUND))
        .expect("oversized read timeout");
    let n = std::io::Read::read(&mut oversized, &mut response).expect("oversized response");
    assert!(String::from_utf8_lossy(&response[..n]).starts_with("err control line too long"));
    let tail = events_since(&sess, seq_before);
    assert!(!array_field(&tail, "events").is_empty());
    assert_eq!(sess.status()["phase"], "running");
    sess.quit();
}

#[ignore = "run via ./lab/run control-plane-court (busy-desktop fixtures; no foot required)"]
#[test]
fn control_plane_court_busy_desktop_conditional_layout_and_presentation_evidence() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    wait_quiet(&sess, "busy court initial quiet");
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.commit_solid(COL_A, 320, 240, T).expect("a commit");
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
    b.commit_solid(COL_B, 320, 240, T).expect("b commit");
    sess.wait_output_raw(1, &expected_ab(), T, "busy court A+B");
    wait_quiet(&sess, "busy court quiet");
    let ws0 = inspect_workspace(&sess);
    let key_b = str_field(&array_field(&ws0, "windows")[1], "key").to_string();
    let id_b = u64_field(&array_field(&ws0, "windows")[1], "window_id");
    let session = str_field(&ws0, "authority_session_id").to_string();
    let l0 = u64_field(&ws0, "layout_generation");
    let p0 = u64_field(&ws0, "presentation_seq");
    let seq = u64_field(&events_since(&sess, 0), "newest_sequence");
    for frame in 0..16u32 {
        let color = if frame % 2 == 0 {
            [0x21, 0x32, 0x43, 0xFF]
        } else {
            [0x54, 0x65, 0x76, 0xFF]
        };
        a.commit_solid(color, 320, 240, T).expect("busy commit");
    }
    wait_quiet(&sess, "busy court content quiet");
    let ws = inspect_workspace(&sess);
    assert_eq!(u64_field(&ws, "layout_generation"), l0);
    assert!(u64_field(&ws, "presentation_seq") > p0);
    let action = ControlAction::MoveWindow {
        window_id: id_b,
        target_workspace: 2,
        follow: false,
    };
    let validate = sess.control_cmd(&ControlCommand::Validate {
        action,
        expected_layout_generation: Some(l0),
        expected_session_id: Some(session.clone()),
    });
    assert!(bool_field(&validate, "valid"));
    assert_eq!(u64_field(&validate, "predicted_layout_generation"), l0 + 1);
    let apply = sess.control_cmd(&ControlCommand::Apply {
        action,
        expected_layout_generation: l0,
        expected_session_id: session.clone(),
    });
    assert!(bool_field(&apply, "ok"), "busy apply: {apply:?}");
    let txn = u64_field(&apply, "txn");
    let scene_generation = u64_field(&apply, "scene_generation");
    assert_eq!(u64_field(&apply, "committed_layout_generation"), l0 + 1);
    let presented = wait_event(
        &sess,
        seq,
        |event| {
            event.field("kind").and_then(JsonValue::as_str) == Some("control_transaction_presented")
                && event.field("txn").and_then(JsonValue::as_u64) == Some(txn)
                && event
                    .field("acked_scene_generation")
                    .and_then(JsonValue::as_u64)
                    .is_some_and(|acked| acked >= scene_generation)
        },
        "busy presented evidence",
    );
    assert_eq!(
        str_field(&presented, "confirmation_level"),
        "presented_worker_confirmed"
    );
    assert_eq!(u64_field(&presented, "layout_generation"), l0 + 1);
    wait_quiet(&sess, "busy court after apply");
    // Hidden-window animation (B hidden on ws2) does not advance layout gen.
    for frame in 0..12u32 {
        let color = if frame % 2 == 0 {
            [0x89, 0x9A, 0xAB, 0xFF]
        } else {
            [0xBC, 0xCD, 0xDE, 0xFF]
        };
        b.commit_solid(color, 320, 240, T)
            .expect("hidden animation commit");
    }
    wait_quiet(&sess, "busy court hidden animation quiet");
    let ws_hidden = inspect_workspace(&sess);
    assert_eq!(u64_field(&ws_hidden, "layout_generation"), l0 + 1);
    assert!(!bool_field(window_by_key(&ws_hidden, &key_b), "visible"));
    let rollback = sess.control_cmd(&ControlCommand::Rollback {
        txn,
        expected_layout_generation: l0 + 1,
        expected_session_id: session,
    });
    assert!(bool_field(&rollback, "ok"), "busy rollback: {rollback:?}");
    let rollback_txn = u64_field(&rollback, "txn");
    let rollback_scene = u64_field(&rollback, "scene_generation");
    wait_event(
        &sess,
        seq,
        |event| {
            event.field("kind").and_then(JsonValue::as_str) == Some("control_rollback")
                && event.field("outcome").and_then(JsonValue::as_str) == Some("rolled_back")
                && event.field("new_txn").and_then(JsonValue::as_u64) == Some(rollback_txn)
        },
        "busy rollback event",
    );
    wait_event(
        &sess,
        seq,
        |event| {
            event.field("kind").and_then(JsonValue::as_str) == Some("control_transaction_presented")
                && event.field("txn").and_then(JsonValue::as_u64) == Some(rollback_txn)
                && event
                    .field("acked_scene_generation")
                    .and_then(JsonValue::as_u64)
                    .is_some_and(|acked| acked >= rollback_scene)
        },
        "busy rollback presented evidence",
    );
    wait_quiet(&sess, "busy court restored quiet");
    let restored = inspect_workspace(&sess);
    assert_eq!(u64_field(&restored, "layout_generation"), l0 + 2);
    assert_eq!(str_field(&restored, "focus"), key_b);
    sess.quit();
}

#[ignore = "run via ./lab/run control-plane-court (presentation supersession fixtures; no foot required)"]
#[test]
fn control_plane_court_presentation_superseded_a_b_a_and_lock_before_presentation() {
    // --- A -> B -> A supersession with a paused worker ---
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    wait_quiet(&sess, "court a-b-a initial quiet");
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.commit_solid(COL_A, 320, 240, T).expect("a commit");
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
    b.commit_solid(COL_B, 320, 240, T).expect("b commit");
    sess.wait_output_raw(1, &expected_ab(), T, "court a-b-a A+B");
    wait_quiet(&sess, "court a-b-a two-window quiet");
    let ws = inspect_workspace(&sess);
    let id_a = u64_field(&array_field(&ws, "windows")[0], "window_id");
    let id_b = u64_field(&array_field(&ws, "windows")[1], "window_id");
    let session = str_field(&ws, "authority_session_id").to_string();
    let l0 = u64_field(&ws, "layout_generation");
    let seq = u64_field(&events_since(&sess, 0), "newest_sequence");
    let epoch_before = sess.epoch();
    sess.arm_fault("recv_pause");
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
        "court a-b-a paused worker",
    );
    let paused_epoch: u64 = recovered["epoch"].parse().expect("epoch");
    sess.wait_output_raw(paused_epoch, &expected_ab(), T, "court a-b-a restored A+B");
    wait_quiet(&sess, "court a-b-a paused quiet");
    assert_eq!(
        u64_field(&inspect_workspace(&sess), "layout_generation"),
        l0
    );
    let apply_a = sess.control_cmd(&ControlCommand::Apply {
        action: ControlAction::MoveWindow {
            window_id: id_b,
            target_workspace: 2,
            follow: false,
        },
        expected_layout_generation: l0,
        expected_session_id: session.clone(),
    });
    assert!(bool_field(&apply_a, "ok"), "court apply A: {apply_a:?}");
    let txn_a = u64_field(&apply_a, "txn");
    let g_a = u64_field(&apply_a, "committed_layout_generation");
    let scene_a = u64_field(&apply_a, "scene_generation");
    assert!(!bool_field(&apply_a, "presented_verified"));
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "court worker must pause before scene A");
    let apply_b = sess.control_cmd(&ControlCommand::Apply {
        action: ControlAction::MoveWindow {
            window_id: id_a,
            target_workspace: 2,
            follow: false,
        },
        expected_layout_generation: g_a,
        expected_session_id: session.clone(),
    });
    assert!(bool_field(&apply_b, "ok"), "court apply B: {apply_b:?}");
    let txn_b = u64_field(&apply_b, "txn");
    let g_b = u64_field(&apply_b, "committed_layout_generation");
    let scene_b = u64_field(&apply_b, "scene_generation");
    let sup_a = wait_event(
        &sess,
        seq,
        |event| {
            event.field("kind").and_then(JsonValue::as_str)
                == Some("control_transaction_presentation_superseded")
                && event.field("txn").and_then(JsonValue::as_u64) == Some(txn_a)
        },
        "court superseded A",
    );
    assert_eq!(str_field(&sup_a, "outcome"), "presentation_superseded");
    assert_eq!(u64_field(&sup_a, "scene_generation"), scene_a);
    assert_eq!(u64_field(&sup_a, "committed_layout_generation"), g_a);
    assert_eq!(u64_field(&sup_a, "current_layout_generation"), g_b);
    assert_eq!(u64_field(&sup_a, "layout_generation"), g_b);
    assert!(sup_a.field("confirmation_level").is_none());
    let apply_c = sess.control_cmd(&ControlCommand::Apply {
        action: ControlAction::MoveWindow {
            window_id: id_a,
            target_workspace: 1,
            follow: false,
        },
        expected_layout_generation: g_b,
        expected_session_id: session.clone(),
    });
    assert!(bool_field(&apply_c, "ok"), "court apply C: {apply_c:?}");
    let txn_c = u64_field(&apply_c, "txn");
    let g_c = u64_field(&apply_c, "committed_layout_generation");
    let scene_c = u64_field(&apply_c, "scene_generation");
    let sup_b = wait_event(
        &sess,
        seq,
        |event| {
            event.field("kind").and_then(JsonValue::as_str)
                == Some("control_transaction_presentation_superseded")
                && event.field("txn").and_then(JsonValue::as_u64) == Some(txn_b)
        },
        "court superseded B",
    );
    assert_eq!(str_field(&sup_b, "outcome"), "presentation_superseded");
    assert_eq!(u64_field(&sup_b, "scene_generation"), scene_b);
    assert_eq!(u64_field(&sup_b, "committed_layout_generation"), g_b);
    assert_eq!(u64_field(&sup_b, "current_layout_generation"), g_c);
    let metrics = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Metrics,
    });
    assert_eq!(u64_field(&metrics, "control_pending_presentations"), 1);
    assert_eq!(u64_field(&metrics, "control_presentation_superseded"), 2);
    sess.release_fault();
    let presented = wait_event(
        &sess,
        seq,
        |event| {
            event.field("kind").and_then(JsonValue::as_str) == Some("control_transaction_presented")
                && event.field("txn").and_then(JsonValue::as_u64) == Some(txn_c)
                && event
                    .field("acked_scene_generation")
                    .and_then(JsonValue::as_u64)
                    .is_some_and(|acked| acked >= scene_c)
        },
        "court presented C",
    );
    assert_eq!(str_field(&presented, "outcome"), "presented");
    assert_eq!(
        str_field(&presented, "confirmation_level"),
        "presented_worker_confirmed"
    );
    assert_eq!(u64_field(&presented, "layout_generation"), g_c);
    assert_eq!(str_field(&presented, "session_id"), session);
    wait_quiet(&sess, "court a-b-a post-release quiet");
    sess.wait_output_raw(paused_epoch, &expected_a(), T, "court a-b-a final A");
    for event in array_field(&events_since(&sess, seq), "events") {
        let kind = event.field("kind").and_then(JsonValue::as_str);
        let txn = event.field("txn").and_then(JsonValue::as_u64);
        assert!(
            !(kind == Some("control_transaction_presented")
                && (txn == Some(txn_a) || txn == Some(txn_b))),
            "court superseded transaction must never confirm: {event:?}"
        );
    }
    let metrics = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Metrics,
    });
    assert_eq!(u64_field(&metrics, "control_pending_presentations"), 0);
    assert_eq!(u64_field(&metrics, "control_presentation_superseded"), 2);
    assert_eq!(u64_field(&metrics, "control_presented"), 1);
    let final_ws = inspect_workspace(&sess);
    assert_eq!(u64_field(&final_ws, "layout_generation"), g_c);
    sess.quit();

    // --- Lock before presentation ---
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    wait_quiet(&sess, "court lock-before initial quiet");
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect lock a");
    a.commit_solid(COL_A, 320, 240, T).expect("lock a commit");
    sess.wait_output_raw(1, &expected_a(), T, "court lock-before single A");
    wait_quiet(&sess, "court lock-before single quiet");
    let ws = inspect_workspace(&sess);
    let id_a = u64_field(&array_field(&ws, "windows")[0], "window_id");
    let session = str_field(&ws, "authority_session_id").to_string();
    let l0 = u64_field(&ws, "layout_generation");
    let seq = u64_field(&events_since(&sess, 0), "newest_sequence");
    let epoch_before = sess.epoch();
    sess.arm_fault("recv_pause");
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
        "court lock-before paused worker",
    );
    let paused_epoch: u64 = recovered["epoch"].parse().expect("epoch");
    sess.wait_output_raw(
        paused_epoch,
        &expected_a(),
        T,
        "court lock-before restored A",
    );
    wait_quiet(&sess, "court lock-before paused quiet");
    let apply = sess.control_cmd(&ControlCommand::Apply {
        action: ControlAction::MoveWindow {
            window_id: id_a,
            target_workspace: 2,
            follow: false,
        },
        expected_layout_generation: l0,
        expected_session_id: session.clone(),
    });
    assert!(
        bool_field(&apply, "ok"),
        "court lock-before apply: {apply:?}"
    );
    let txn = u64_field(&apply, "txn");
    let g_a = u64_field(&apply, "committed_layout_generation");
    assert_eq!(g_a, l0 + 1);
    assert_eq!(str_field(&apply, "confirmation_level"), "accepted");
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "court worker must pause before lock");
    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("court lock fixture");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("court lock commit");
    lock.wait_locked(T).expect("court locked event");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("lock_outputs_secure_verified")
                    .is_some_and(|v| v == "1")
        },
        T,
        "court lock-before locked",
    );
    let superseded = wait_event(
        &sess,
        seq,
        |event| {
            event.field("kind").and_then(JsonValue::as_str)
                == Some("control_transaction_presentation_superseded")
                && event.field("txn").and_then(JsonValue::as_u64) == Some(txn)
        },
        "court pre-lock superseded",
    );
    assert_eq!(str_field(&superseded, "outcome"), "presentation_superseded");
    assert_eq!(u64_field(&superseded, "committed_layout_generation"), g_a);
    assert_eq!(u64_field(&superseded, "current_layout_generation"), g_a + 1);
    let l_locked = u64_field(&inspect_workspace(&sess), "layout_generation");
    assert!(l_locked > g_a);
    let during_lock = sess.control_cmd(&ControlCommand::Apply {
        action: ControlAction::MoveWindow {
            window_id: id_a,
            target_workspace: 1,
            follow: false,
        },
        expected_layout_generation: l_locked,
        expected_session_id: session.clone(),
    });
    assert!(!bool_field(&during_lock, "ok"));
    assert_eq!(str_field(&during_lock, "error"), "locked");
    lock.unlock_and_destroy().expect("court unlock");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "unlocked")
                && s.get("locked").is_some_and(|v| v == "0")
        },
        T,
        "court unlocked",
    );
    wait_quiet(&sess, "court lock-before post-unlock quiet");
    let l_unlocked = u64_field(&inspect_workspace(&sess), "layout_generation");
    assert!(l_unlocked > l_locked);
    let stale_apply = sess.control_cmd(&ControlCommand::Apply {
        action: ControlAction::MoveWindow {
            window_id: id_a,
            target_workspace: 1,
            follow: false,
        },
        expected_layout_generation: g_a,
        expected_session_id: session.clone(),
    });
    assert!(!bool_field(&stale_apply, "ok"));
    assert_eq!(str_field(&stale_apply, "error"), "stale_layout_generation");
    let stale_rollback = sess.control_cmd(&ControlCommand::Rollback {
        txn,
        expected_layout_generation: g_a,
        expected_session_id: session.clone(),
    });
    assert!(!bool_field(&stale_rollback, "ok"));
    assert_eq!(
        str_field(&stale_rollback, "error"),
        "stale_layout_generation"
    );
    for event in array_field(&events_since(&sess, seq), "events") {
        assert!(
            !(event.field("kind").and_then(JsonValue::as_str)
                == Some("control_transaction_presented")
                && event.field("txn").and_then(JsonValue::as_u64) == Some(txn)),
            "court pre-lock transaction must never confirm: {event:?}"
        );
    }
    let metrics = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Metrics,
    });
    assert_eq!(u64_field(&metrics, "control_pending_presentations"), 0);
    assert!(u64_field(&metrics, "control_presentation_superseded") >= 1);
    sess.quit();
}
