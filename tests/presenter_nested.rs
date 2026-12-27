//! Neutral presenter plumbing for the replaceable nested parent-Wayland
//! backend. These default-suite checks cover only the authority-neutral label,
//! journal code, CLI validation and feature gating; the real parent compositor,
//! input bridge and worker-recovery proofs live in the bounded guest
//! `./lab/run nested-court` court.

mod common;

use std::fs;
use std::process::Command;

use pikes::core::journal::presenter_mode_label;
use pikes::core::presenter::PresenterMode;

#[test]
fn nested_presenter_mode_is_neutral_labeled_and_non_fallback() {
    assert_eq!(PresenterMode::Nested.label(), "nested");
    assert_eq!(PresenterMode::Nested.code(), 4);
    assert_eq!(PresenterMode::Nested.fallback_target(), None);
    for (code, label) in [
        (1, "software"),
        (2, "accelerated"),
        (3, "guest"),
        (4, "nested"),
    ] {
        assert_eq!(presenter_mode_label(code), label);
    }
    assert_eq!(presenter_mode_label(5), "unknown");
}

#[test]
fn nested_session_cli_requires_feature_and_fixed_geometry_without_output() {
    let dir = std::env::temp_dir().join(format!("pikes-nested-cli-reject-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let output = Command::new(env!("CARGO_BIN_EXE_pikes"))
        .arg("session")
        .arg("--runtime-dir")
        .arg(&dir)
        .arg("--presenter")
        .arg("nested")
        .arg("--output-size")
        .arg("640x480")
        .output()
        .expect("run pikes session --presenter nested");
    assert!(
        !output.status.success(),
        "nested presenter accepted a non-1280x720 geometry"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    if cfg!(feature = "nested-presenter") {
        assert!(
            stderr.contains("fixed --output-size 1280x720"),
            "unexpected nested geometry rejection: {stderr:?}"
        );
    } else {
        assert!(
            stderr.contains("built without the nested-presenter feature"),
            "unexpected nested feature rejection: {stderr:?}"
        );
    }
    assert!(
        !dir.join("headless-0.frame").exists(),
        "rejected nested session created an output frame"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn nested_worker_cli_reports_missing_feature_or_fixed_geometry() {
    let output = Command::new(env!("CARGO_BIN_EXE_pikes"))
        .arg("worker")
        .arg("--ipc-fd")
        .arg("0")
        .arg("--epoch")
        .arg("1")
        .arg("--output-fd")
        .arg("0")
        .arg("--presenter")
        .arg("nested")
        .output()
        .expect("run pikes worker --presenter nested");
    assert!(
        !output.status.success(),
        "nested worker unexpectedly started without a parent session"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    if cfg!(feature = "nested-presenter") {
        assert!(
            stderr.contains("fixed 1280x720 output"),
            "unexpected nested worker rejection: {stderr:?}"
        );
    } else {
        assert!(
            stderr.contains("built without the nested-presenter feature"),
            "unexpected nested worker feature rejection: {stderr:?}"
        );
    }
}

#[cfg(not(feature = "nested-court"))]
#[test]
fn nested_guest_court_commands_are_feature_gated() {
    for command in ["nested-court", "nested-input"] {
        let output = Command::new(env!("CARGO_BIN_EXE_pikes"))
            .arg(command)
            .output()
            .expect("run feature-gated nested guest command");
        assert!(
            !output.status.success(),
            "{command} unexpectedly ran without the nested-court feature"
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("nested-court feature"),
            "unexpected {command} feature rejection: {stderr:?}"
        );
    }
}

use std::collections::BTreeMap;
use std::io::Write as _;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use common::{FixtureClient, SessionProc};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);

fn status_u64(status: &BTreeMap<String, String>, key: &str) -> u64 {
    status
        .get(key)
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0)
}

fn epoch_broker(sess: &SessionProc, epoch: u64, token: &str) -> UnixStream {
    let mut stream = UnixStream::connect(sess.input_socket_path()).expect("connect input.sock");
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    stream
        .write_all(
            format!(
                "hello caps=keyboard,pointer name=presenter-close epoch={epoch} token={token}\n"
            )
            .as_bytes(),
        )
        .expect("hello write");
    stream.flush().expect("hello flush");
    stream
}

fn connected_client(sess: &SessionProc) -> FixtureClient {
    let mut client = FixtureClient::connect_with_seat(&sess.socket_path, 5).expect("client seat");
    client.wait_seat_capabilities(T).expect("seat caps");
    client.wait_keymap_count(1, T).expect("keymap");
    client.commit_frame(1, T).expect("commit frame 1");
    client
        .wait_keyboard_enter_count(1, T)
        .expect("keyboard focus");
    sess.wait_output(1, 1, T);
    client
}

#[test]
fn presenter_intentional_close_stops_recovery_and_restarts_only_explicitly() {
    let mut sess = SessionProc::launch_with_input_source_epoch_fence(1000, 3000);
    sess.wait_epoch_running(1, T);
    let pid1 = sess.worker_pid();
    let (epoch1, token1) = sess
        .input_epoch_token_args(pid1)
        .expect("epoch 1 input token");
    let mut client = connected_client(&sess);
    let mut broker = epoch_broker(&sess, epoch1, &token1);
    let st = sess.wait_status(
        |s| {
            s.get("input_source_connected").is_some_and(|v| v == "1")
                && s.get("input_source_name")
                    .is_some_and(|v| v == "presenter-close")
        },
        T,
        "epoch token attached",
    );
    assert_eq!(st["presenter_closed"], "0");
    assert_eq!(st["presentation_confirmation_level"], "worker_confirmed");
    assert_eq!(st["presentation_parent_acknowledged"], "0");
    assert_eq!(st["presentation_parent_presentation_confirmed"], "0");
    assert_eq!(st["presentation_physical_presentation_confirmed"], "0");
    assert_eq!(st["presentation_worker_confirmed"], "1");
    assert_eq!(st["presentation_accepted"], "1");
    assert!(
        sess.ctl("restart-presenter").starts_with("err"),
        "restart-presenter must be rejected outside intentional close"
    );
    broker
        .write_all(b"key 30 pressed\n")
        .expect("held key press");
    broker.flush().expect("flush held key");
    client.wait_key_count(1, T).expect("held key delivered");
    let st = sess.status();
    assert_eq!(st["keys_down"], "1");
    let active_before = st["active_connection_ids"].clone();
    let accepted_before = st["accepted_connections"].clone();
    let presented_before = st["presented_seq"].clone();

    sess.arm_fault("presenter_close");
    let old_pid = sess.worker_pid();
    sess.kill_worker(Signal::KILL);
    let st = sess.wait_status(
        |s| {
            s.get("presenter_closed").is_some_and(|v| v == "1")
                && s.get("phase").is_some_and(|v| v == "degraded")
        },
        T,
        "intentional presenter close",
    );
    assert_eq!(st["worker_pid"], "0");
    assert_eq!(st["input_source_connected"], "0");
    assert_eq!(st["keys_down"], "0");
    assert_eq!(st["modifiers_active"], "0");
    assert_eq!(st["pointer_buttons"], "0");
    assert_eq!(st["input_source_token_epoch"], "0");
    assert!(status_u64(&st, "input_source_epoch_fenced") >= 2);
    assert_eq!(st["active_connection_ids"], active_before);
    assert_eq!(st["accepted_connections"], accepted_before);
    assert_eq!(st["presentation_confirmation_level"], "worker_confirmed");
    assert_eq!(st["presentation_parent_acknowledged"], "0");
    assert_eq!(st["presentation_parent_presentation_confirmed"], "0");
    assert_eq!(st["presentation_physical_presentation_confirmed"], "0");
    assert_eq!(st["presented_seq"], presented_before);
    let epoch_closed: u64 = st["epoch"].parse().expect("closed epoch");
    let restarts_closed = st["restarts"].clone();
    assert!(epoch_closed > epoch1);
    // Held key from the closed worker is released through D34 authority state.
    client
        .wait_key_count(2, T)
        .expect("held key released on close");
    assert_eq!(
        client.key_events().last().map(|k| (k.key, k.state)),
        Some((30, 0))
    );
    // Journal records the intentional failure class without raw input content.
    let journal = sess.ctl("journal");
    assert!(
        journal.contains("kind=worker_failed a=6"),
        "journal missing presenter_closed failure code: {journal}"
    );
    assert!(!journal.contains("key 30") && !journal.contains("code=30"));

    // No recovery loop, outer recreation or auto respawn while degraded.
    std::thread::sleep(Duration::from_millis(350));
    let st = sess.status();
    assert_eq!(st["phase"], "degraded");
    assert_eq!(st["presenter_closed"], "1");
    assert_eq!(st["worker_pid"], "0");
    assert_eq!(st["epoch"], epoch_closed.to_string());
    assert_eq!(st["restarts"], restarts_closed);
    assert_eq!(st["active_connection_ids"], active_before);
    assert_eq!(st["accepted_connections"], accepted_before);
    assert_eq!(st["commits"], "1");

    // Late/buffered events from the old worker input connection are dropped.
    let _ = broker.write_all(b"key 48 pressed\nkey 48 released\n");
    let _ = broker.flush();
    client.pump(Duration::from_millis(80)).expect("client pump");
    assert_eq!(
        client.key_events().len(),
        2,
        "late events from closed worker delivered"
    );
    let rejected_before = status_u64(&st, "input_source_token_rejected");
    let mut stale = UnixStream::connect(sess.input_socket_path()).expect("stale reconnect");
    let _ = stale.write_all(
        format!("hello caps=keyboard,pointer name=stale epoch={epoch1} token={token1}\n")
            .as_bytes(),
    );
    let _ = stale.flush();
    let st = sess.wait_status(
        |s| status_u64(s, "input_source_token_rejected") > rejected_before,
        T,
        "stale token rejected after close",
    );
    assert_eq!(st["input_source_connected"], "0");
    assert_eq!(st["presenter_closed"], "1");

    // Explicit restart starts a new epoch and new token; inner connections,
    // committed scene and input continue without recreating authority state.
    let response = sess.ctl("restart-presenter");
    assert!(
        response.starts_with("ok restart-presenter epoch="),
        "restart-presenter failed: {response}"
    );
    let st = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("presenter_closed").is_some_and(|v| v == "0")
                && s.get("worker_pid")
                    .and_then(|v| v.parse::<u32>().ok())
                    .is_some_and(|pid| pid != 0 && pid != old_pid)
        },
        T,
        "explicit presenter restart",
    );
    assert_eq!(st["active_connection_ids"], active_before);
    assert_eq!(st["accepted_connections"], accepted_before);
    let epoch_new: u64 = st["epoch"].parse().expect("new epoch");
    assert!(epoch_new > epoch_closed);
    assert_eq!(st["input_source_token_epoch"], epoch_new.to_string());
    let pid_new: u32 = st["worker_pid"].parse().expect("new pid");
    let (token_epoch, token_new) = sess
        .input_epoch_token_args(pid_new)
        .expect("restarted worker token");
    assert_eq!(token_epoch, epoch_new);
    assert_ne!(token_new, token1);
    let mut restarted = epoch_broker(&sess, token_epoch, &token_new);
    sess.wait_status(
        |s| {
            s.get("input_source_connected").is_some_and(|v| v == "1")
                && s.get("input_source_name")
                    .is_some_and(|v| v == "presenter-close")
        },
        T,
        "restarted token attached",
    );
    // Explicit restart restores the committed inner scene (frame 1) from the
    // retained authority snapshots, then accepts the same client's next frame.
    sess.wait_output(epoch_new, 1, T);
    client.commit_frame(2, T).expect("commit frame 2");
    sess.wait_output(epoch_new, 2, T);
    restarted
        .write_all(b"key 31 pressed\nkey 31 released\n")
        .expect("restarted input");
    restarted.flush().expect("flush restarted input");
    client
        .wait_key_count(4, T)
        .expect("input after explicit restart");
    let st = sess.status();
    assert_eq!(st["keys_down"], "0");
    assert_eq!(st["presenter_closed"], "0");
    assert_eq!(st["active_connection_ids"], active_before);
    sess.quit();
}

fn log_calls_before_tests(source: &str, names: &[&str]) -> Vec<String> {
    let production = source
        .split_once("#[cfg(test)]")
        .map(|(before, _)| before)
        .unwrap_or(source);
    let mut calls = Vec::new();
    let bytes = production.as_bytes();
    for name in names {
        let mut from = 0usize;
        while let Some(found) = production[from..].find(&format!("{name}(")) {
            let start = from + found;
            let prefix = &production[..start];
            let is_definition = prefix.trim_end().ends_with("fn");
            from = start + name.len() + 1;
            if is_definition {
                continue;
            }
            let mut depth = 0usize;
            let mut end = start + name.len();
            for (offset, byte) in bytes[start + name.len()..].iter().enumerate() {
                match byte {
                    b'(' => depth += 1,
                    b')' => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            end = start + name.len() + offset + 1;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            calls.push(production[start..end].to_string());
            from = end.max(from);
        }
    }
    calls
}

#[test]
fn nested_production_logs_and_fixture_output_never_include_raw_input_content() {
    let worker = include_str!("../src/backend/nested_worker.rs");
    let calls = log_calls_before_tests(worker, &["worker_note", "eprintln!", "println!"]);
    assert!(!calls.is_empty(), "expected production aggregate log calls");
    for call in &calls {
        for forbidden in [
            "parent_key",
            "parent_modifiers",
            "keysym",
            "code=",
            "evdev=",
            "{evdev}",
            "{key}",
            "{button}",
            "{code}",
            "{mods_",
            "{surface_",
            "{width}",
            "{height}",
            "pointer-move",
            "pointer-button",
            "pointer-axis",
            "modifiers {",
            "key {",
        ] {
            assert!(
                !call.contains(forbidden),
                "raw input content marker {forbidden:?} in production log call: {call}"
            );
        }
    }
    let summary = calls
        .iter()
        .find(|call| call.contains("input_summary"))
        .expect("aggregate input_summary log");
    for aggregate in [
        "key_events=",
        "modifier_events=",
        "motion_events=",
        "button_events=",
        "dropped=",
        "released=",
    ] {
        assert!(
            summary.contains(aggregate),
            "input_summary missing aggregate {aggregate}: {summary}"
        );
    }

    let fixture = include_str!("../src/backend/nested_input.rs");
    let emits = log_calls_before_tests(fixture, &["emit"]);
    assert!(!emits.is_empty(), "expected nested-input emits");
    for call in &emits {
        for forbidden in [
            "{code}", "{value}", "{dx}", "{dy}", "code=", "value=", "dx=", "dy=",
        ] {
            assert!(
                !call.contains(forbidden),
                "raw input value {forbidden:?} in nested-input log: {call}"
            );
        }
    }
}
