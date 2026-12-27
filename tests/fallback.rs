//! Fast default-suite tests for the bounded presenter fallback policy,
//! status/journal plumbing and the test-only failure injection hook. No
//! accelerated/GL feature is required: the pure state machine is covered in
//! `pikes::core::presenter` unit tests and the authority is exercised on the
//! default software presenter here.

mod common;

use std::time::Duration;

use common::{FixtureClient, SessionProc};
#[cfg(feature = "lab-hooks")]
use pikes::session::PresenterMode;
#[cfg(feature = "lab-hooks")]
use pikes::session::{TestPresenterFail, TestPresenterFailKind};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);

#[test]
fn software_presenter_single_kill_recovers_without_fallback() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    let initial = sess.wait_epoch_running(1, T);
    assert_eq!(initial["presenter_preferred"], "software");
    assert_eq!(initial["worker_presenter"], "software");
    assert_eq!(initial["presenter_transitions"], "0");
    assert_eq!(initial["presenter_failures"], "0");
    assert_eq!(initial["fallback_threshold"], "3");
    assert_eq!(initial["fallback_used"], "0");
    assert_eq!(initial["fallback_reason"], "-");
    assert_eq!(initial["fallback_epoch"], "0");
    assert_eq!(initial["fallback_spawns"], "0");
    assert_eq!(initial["test_presenter_fail"], "-");

    let mut client = FixtureClient::connect(&sess.socket_path).expect("client connect");
    client.commit_frame(1, T).expect("frame 1");
    sess.wait_output(1, 1, T);
    let ids = sess.status()["active_connection_ids"].clone();

    sess.kill_worker(Signal::KILL);
    let recovered = sess.wait_epoch_running(2, T);
    sess.wait_output(2, 1, T);
    assert_eq!(recovered["accepted_connections"], "1");
    assert_eq!(recovered["active_connections"], "1");
    assert_eq!(recovered["active_connection_ids"], ids);
    assert_eq!(recovered["worker_presenter"], "software");
    assert_eq!(recovered["presenter_preferred"], "software");
    assert_eq!(recovered["presenter_transitions"], "0");
    assert_eq!(recovered["presenter_failures"], "1");
    assert_eq!(recovered["fallback_used"], "0");
    assert_eq!(recovered["fallback_reason"], "-");
    assert_eq!(recovered["fallback_epoch"], "0");
    assert_eq!(recovered["fallback_spawns"], "0");
    assert_eq!(recovered["stale_rejected"], "0");
    assert_eq!(recovered["duplicates_ignored"], "0");

    client.commit_frame(2, T).expect("frame 2");
    sess.wait_output(2, 2, T);
    let journal = sess.ctl("journal");
    assert!(journal.contains("worker_failed"));
    assert!(journal.contains("restoration_completed"));
    assert!(!journal.contains("presenter_fallback"));
    sess.quit();
}

#[cfg(feature = "lab-hooks")]
#[test]
fn software_presenter_failure_hook_degrades_bounded_without_fallback() {
    // The bounded test-only hook refuses the first five software spawns: the
    // authority must exhaust MAX_RESTART_ATTEMPTS and enter Degraded without
    // inventing a presenter fallback (software has no fallback target).
    let mut sess = SessionProc::launch_with_test_presenter_fail(1000, 3000, "software:5");
    let status = sess.wait_status(
        |s| s.get("phase").is_some_and(|p| p == "degraded"),
        T,
        "bounded software degradation",
    );
    assert_eq!(status["phase"], "degraded");
    assert_eq!(status["worker_presenter"], "software");
    assert_eq!(status["presenter_preferred"], "software");
    assert_eq!(status["worker_pid"], "0");
    assert_eq!(status["workers_spawned"], "0");
    assert_eq!(status["restarts"], "4");
    assert_eq!(status["consecutive_failures"], "5");
    assert_eq!(status["presenter_failures"], "5");
    assert_eq!(status["presenter_transitions"], "0");
    assert_eq!(status["fallback_used"], "0");
    assert_eq!(status["fallback_reason"], "-");
    assert_eq!(status["fallback_epoch"], "0");
    assert_eq!(status["fallback_spawns"], "0");
    assert_eq!(status["test_presenter_fail"], "-");

    std::thread::sleep(Duration::from_millis(150));
    let again = sess.status();
    assert_eq!(again["phase"], "degraded");
    assert_eq!(again["workers_spawned"], "0");
    assert_eq!(again["restarts"], status["restarts"]);
    assert_eq!(again["fallback_used"], "0");
    let journal = sess.ctl("journal");
    assert!(!journal.contains("presenter_fallback"));
    sess.quit();
}

#[cfg(feature = "lab-hooks")]
#[test]
fn test_presenter_fail_spec_parser_is_bounded_and_strict() {
    let spawn = TestPresenterFail::parse("accelerated").expect("default spec");
    assert_eq!(spawn.mode, PresenterMode::Accelerated);
    assert_eq!(spawn.kind, TestPresenterFailKind::Spawn);
    assert_eq!(spawn.remaining, 1);
    assert_eq!(spawn.label(), "accelerated:spawn:1");

    let counted = TestPresenterFail::parse("accelerated:2").expect("counted spec");
    assert_eq!(counted.kind, TestPresenterFailKind::Spawn);
    assert_eq!(counted.remaining, 2);

    let exit = TestPresenterFail::parse("accelerated:exit_start:3").expect("exit spec");
    assert_eq!(exit.kind, TestPresenterFailKind::ExitStart);
    assert_eq!(exit.remaining, 3);
    assert_eq!(exit.label(), "accelerated:exit_start:3");

    let explicit = TestPresenterFail::parse("software:spawn:1").expect("explicit spec");
    assert_eq!(explicit.mode, PresenterMode::Software);
    assert_eq!(explicit.kind, TestPresenterFailKind::Spawn);

    let nested = TestPresenterFail::parse("nested:exit_start:2").expect("nested spec");
    assert_eq!(nested.mode, PresenterMode::Nested);
    assert_eq!(nested.kind, TestPresenterFailKind::ExitStart);
    assert_eq!(nested.remaining, 2);
    assert_eq!(nested.label(), "nested:exit_start:2");
    assert_eq!(PresenterMode::Nested.label(), "nested");
    assert_eq!(PresenterMode::Nested.code(), 4);
    assert_eq!(PresenterMode::Nested.fallback_target(), None);

    for bad in [
        "",
        "bogus",
        "accelerated:0",
        "accelerated:spawn:0",
        "accelerated:spawn:1:extra",
        "accelerated:weird:1",
        "accelerated:1:extra",
    ] {
        assert!(
            TestPresenterFail::parse(bad).is_err(),
            "spec {bad:?} must be rejected"
        );
    }
}

#[cfg(not(feature = "accelerated-gl"))]
#[test]
fn presenter_auto_resolves_to_software_without_the_feature() {
    let mut sess = SessionProc::launch_with_presenter(1000, 3000, "auto", None);
    let status = sess.wait_epoch_running(1, T);
    assert_eq!(status["worker_presenter"], "software");
    assert_eq!(status["presenter_preferred"], "software");
    let mut client = FixtureClient::connect(&sess.socket_path).expect("client connect");
    client.commit_frame(1, T).expect("frame 1");
    sess.wait_output(1, 1, T);
    sess.quit();
}
