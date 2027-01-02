//! Default-suite tests for bounded authority DPMS state: exact black output
//! blanking, restoration, toggle idempotence, retained commits, worker-recovery
//! blanking and lock-scene precedence using real Wayland SHM clients.

mod common;

use std::collections::BTreeMap;
use std::time::Duration;

use common::{expected_solid_scene, LockFixtureClient, SessionProc, SolidLayer, WmFixtureClient};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
const COL_C: [u8; 4] = [0x70, 0x80, 0x90, 0xFF];
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];
const SECURE_BLANK: [u8; 4] = [0x00, 0x00, 0x00, 0xFF];

fn solid_full(color: [u8; 4]) -> Vec<u8> {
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

fn ctl_ok(sess: &SessionProc, command: &str) -> String {
    let response = sess.ctl(command);
    assert!(
        response.starts_with("ok"),
        "ctl {command:?} failed: {response}"
    );
    response
}

fn state_field(sess: &SessionProc, key: &str) -> String {
    let response = sess.ctl("omarchy-state");
    assert!(
        response.starts_with("ok\n"),
        "omarchy-state failed: {response}"
    );
    response
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once('=')?;
            (name == key).then(|| value.to_string())
        })
        .unwrap_or_else(|| panic!("missing {key} in omarchy-state: {response}"))
}

fn u64_field(status: &BTreeMap<String, String>, key: &str) -> u64 {
    status
        .get(key)
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or_else(|| panic!("missing/non-numeric status {key}: {status:?}"))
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

fn wait_exact(sess: &SessionProc, expected: &[u8], min_epoch: u64, what: &str) {
    wait_quiet(sess, what);
    sess.wait_output_raw(min_epoch, expected, T, what);
}

fn start_wm_with_a() -> (SessionProc, WmFixtureClient) {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("connect a");
    a.commit_solid(COL_A, 320, 240, T).expect("commit A");
    wait_exact(&sess, &solid_full(COL_A), 1, "initial A frame");
    (sess, a)
}

#[test]
fn omarchy_dpms_blank_restore_toggle_and_retained_commits() {
    let (mut sess, mut a) = start_wm_with_a();
    let black = solid_full(SECURE_BLANK);
    assert_eq!(state_field(&sess, "dpms_status"), "1");
    assert_eq!(sess.status()["dpms_status"], "1");
    assert_eq!(
        sess.ctl("omarchy-dpms").trim(),
        "err usage: omarchy-dpms enable|disable|toggle"
    );
    assert_eq!(
        sess.ctl("omarchy-dpms sideways").trim(),
        "err invalid dpms action"
    );
    assert_eq!(
        sess.ctl("omarchy-dpms enable extra").trim(),
        "err usage: omarchy-dpms enable|disable|toggle"
    );

    assert_eq!(ctl_ok(&sess, "omarchy-dpms disable").trim(), "ok dpms off");
    sess.wait_status(
        |s| s.get("dpms_status").is_some_and(|v| v == "0"),
        T,
        "dpms_status 0",
    );
    assert_eq!(state_field(&sess, "dpms_status"), "0");
    assert_eq!(sess.status()["dpms_status"], "0");
    wait_exact(&sess, &black, 1, "exact black dpms blank");

    // Repeating the same action is idempotent.
    assert_eq!(ctl_ok(&sess, "omarchy-dpms disable").trim(), "ok dpms off");
    wait_exact(&sess, &black, 1, "idempotent dpms blank");
    assert_eq!(ctl_ok(&sess, "omarchy-dpms enable").trim(), "ok dpms on");
    wait_exact(&sess, &solid_full(COL_A), 1, "enable restores A");
    assert_eq!(state_field(&sess, "dpms_status"), "1");
    assert_eq!(sess.status()["dpms_status"], "1");

    // Toggle twice restores the exact scene through the black blank.
    assert_eq!(ctl_ok(&sess, "omarchy-dpms toggle").trim(), "ok dpms off");
    wait_exact(&sess, &black, 1, "toggle off blank");
    assert_eq!(ctl_ok(&sess, "omarchy-dpms toggle").trim(), "ok dpms on");
    wait_exact(&sess, &solid_full(COL_A), 1, "toggle on restores A");

    // The single cached internal blank snapshot is reused: a later disable/
    // enable cycle creates no additional full snapshot copy.
    let before = wait_quiet(&sess, "toggle quiet");
    let copies_before = u64_field(&before, "snapshot_full_copies");
    let created_before = u64_field(&before, "snapshots_created");
    let bytes_before = u64_field(&before, "snapshot_bytes_copied");
    ctl_ok(&sess, "omarchy-dpms disable");
    wait_exact(&sess, &black, 1, "second disable blank");
    ctl_ok(&sess, "omarchy-dpms enable");
    wait_exact(&sess, &solid_full(COL_A), 1, "second enable restores A");
    let after = wait_quiet(&sess, "second toggle quiet");
    assert_eq!(
        u64_field(&after, "snapshot_full_copies"),
        copies_before,
        "re-toggling must reuse the cached blank snapshot"
    );
    assert_eq!(
        u64_field(&after, "snapshots_created"),
        created_before,
        "re-toggling must not allocate another snapshot"
    );
    assert_eq!(
        u64_field(&after, "snapshot_bytes_copied"),
        bytes_before,
        "re-toggling must not copy another full output frame"
    );

    // Client commits while blanked complete callbacks/release, are retained,
    // never reveal pixels while off, and appear after enable.
    ctl_ok(&sess, "omarchy-dpms disable");
    wait_exact(&sess, &black, 1, "blank before hidden commit");
    let commits_before = u64_field(&sess.status(), "commits");
    a.commit_solid(COL_B, 320, 240, T)
        .expect("commit B while dpms off");
    sess.wait_status(
        |s| {
            s.get("commits")
                .and_then(|v| v.parse::<u64>().ok())
                .is_some_and(|v| v > commits_before)
        },
        T,
        "commit accepted while blanked",
    );
    wait_quiet(&sess, "hidden commit quiet");
    let (_, pixels) = sess.read_output().expect("blank output readable");
    assert_eq!(pixels, black, "commit while off must not reveal pixels");
    ctl_ok(&sess, "omarchy-dpms enable");
    wait_exact(
        &sess,
        &solid_full(COL_B),
        1,
        "retained commit B visible after enable",
    );
    sess.quit();
}

#[test]
fn dpms_worker_sigkill_while_off_recovers_blank_and_enable_restores_latest() {
    let (mut sess, mut a) = start_wm_with_a();
    let black = solid_full(SECURE_BLANK);
    ctl_ok(&sess, "omarchy-dpms disable");
    wait_exact(&sess, &black, 1, "blank before commit");
    a.commit_solid(COL_B, 320, 240, T)
        .expect("commit B while dpms off");
    wait_quiet(&sess, "hidden commit before kill");
    let epoch = sess.epoch();
    let accepted_before = u64_field(&sess.status(), "accepted_connections");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch + 1, T);
    wait_exact(&sess, &black, epoch + 1, "worker recovery blank");
    assert_eq!(
        u64_field(&sess.status(), "accepted_connections"),
        accepted_before,
        "worker replacement must not reconnect the client"
    );
    assert_eq!(state_field(&sess, "dpms_status"), "0");
    ctl_ok(&sess, "omarchy-dpms enable");
    wait_exact(
        &sess,
        &solid_full(COL_B),
        epoch + 1,
        "enable after recovery restores retained B",
    );
    a.commit_solid(COL_C, 320, 240, T)
        .expect("commit C after recovery");
    wait_exact(
        &sess,
        &solid_full(COL_C),
        epoch + 1,
        "original connection still presents C",
    );
    sess.quit();
}

#[test]
fn dpms_lock_scene_precedence_locked_control_and_unlock_blank() {
    let (mut sess, _a) = start_wm_with_a();
    let black = solid_full(SECURE_BLANK);
    let lock_scene = solid_full(LOCK_COL);
    ctl_ok(&sess, "omarchy-dpms disable");
    wait_exact(&sess, &black, 1, "blank before lock");

    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock fixture client");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "locked"),
        T,
        "session locked",
    );
    wait_exact(&sess, &lock_scene, 1, "lock scene over dpms blank");
    assert_eq!(state_field(&sess, "dpms_status"), "0");

    // DPMS control is allowed while locked, but the secure lock scene remains
    // the presented output in both directions.
    assert_eq!(ctl_ok(&sess, "omarchy-dpms enable").trim(), "ok dpms on");
    sess.wait_status(
        |s| s.get("dpms_status").is_some_and(|v| v == "1"),
        T,
        "dpms on while locked",
    );
    wait_quiet(&sess, "locked enable quiet");
    let (_, pixels) = sess.read_output().expect("lock output after enable");
    assert_eq!(
        pixels, lock_scene,
        "enable while locked must keep secure lock scene"
    );
    assert_eq!(ctl_ok(&sess, "omarchy-dpms disable").trim(), "ok dpms off");
    sess.wait_status(
        |s| s.get("dpms_status").is_some_and(|v| v == "0"),
        T,
        "dpms off while locked",
    );
    wait_quiet(&sess, "locked disable quiet");
    let (_, pixels) = sess.read_output().expect("lock output after disable");
    assert_eq!(
        pixels, lock_scene,
        "disable while locked must keep secure lock scene"
    );

    // Unlock while DPMS is off stays black until enable restores the latest
    // ordinary scene.
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked",
    );
    wait_exact(&sess, &black, 1, "unlock while dpms off stays blank");
    assert_eq!(state_field(&sess, "dpms_status"), "0");
    ctl_ok(&sess, "omarchy-dpms enable");
    wait_exact(
        &sess,
        &solid_full(COL_A),
        1,
        "enable after unlock restores ordinary scene",
    );
    assert_eq!(state_field(&sess, "dpms_status"), "1");
    sess.quit();
}
