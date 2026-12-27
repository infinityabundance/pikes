//! Neutral presenter plumbing for the replaceable nested parent-Wayland
//! backend. These default-suite checks cover only the authority-neutral label,
//! journal code, CLI validation and feature gating; the real parent compositor,
//! input bridge and worker-recovery proofs live in the bounded guest
//! `./lab/run nested-court` court.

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
