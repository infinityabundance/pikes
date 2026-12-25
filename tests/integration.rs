mod common;

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use common::{expected_empty_output, expected_output, FixtureClient, SessionProc};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);

fn release_from_marker(marker: &std::path::Path) {
    let mut s = marker.as_os_str().to_os_string();
    s.push(".release");
    fs::write(std::path::PathBuf::from(s), b"go\n").expect("write release");
}

#[test]
fn real_connection_survives_worker_kill_and_restores_frame() {
    let mut sess = SessionProc::launch(1000, 2000, None);
    sess.wait_epoch_running(1, T);
    let initial = sess.read_output().expect("initial output frame");
    assert_eq!(initial.0.epoch, 1);
    assert!(initial.0.seq >= 1);

    let mut client = FixtureClient::connect(&sess.socket_path).expect("client connect");
    client.commit_frame(1, T).expect("commit frame A");
    let (hdr_a, _) = sess.wait_output(1, 1, T);
    assert_eq!(hdr_a.epoch, 1);

    let status = sess.status();
    assert_eq!(status["accepted_connections"], "1");
    assert_eq!(status["active_connections"], "1");
    let connection_ids = status["active_connection_ids"].clone();

    // Buffer has been released; client overwrites its backing memory without
    // committing. The authority must still restore frame A.
    client
        .overwrite_backing_without_commit(99)
        .expect("overwrite released buffer");

    let worker_pid_before = sess.worker_pid();
    assert!(worker_pid_before > 0);
    sess.kill_worker(Signal::KILL);

    let status_after = sess.wait_epoch_running(2, T);
    assert_eq!(status_after["accepted_connections"], "1");
    assert_eq!(status_after["active_connection_ids"], connection_ids);
    // Restored scene shows A, not the uncommitted overwrite.
    let (hdr_a2, _) = sess.wait_output(2, 1, T);
    assert!(hdr_a2.epoch >= 2);
    assert_eq!(hdr_a2.pid, sess.worker_pid());
    assert_ne!(sess.worker_pid(), worker_pid_before);

    // Distinct frame B over the original connection.
    session_commit_and_verify(&sess, &mut client, 2);
    let status_final = sess.status();
    assert_eq!(status_final["accepted_connections"], "1");
    assert_eq!(status_final["active_connections"], "1");
    assert_eq!(status_final["active_connection_ids"], connection_ids);
    assert_eq!(status_final["stale_rejected"], "0");
    assert_eq!(status_final["duplicates_ignored"], "0");
    assert!(status_final["snapshots"].parse::<u64>().unwrap() <= 2);
    sess.quit();
}

fn session_commit_and_verify(sess: &SessionProc, client: &mut FixtureClient, frame: u32) {
    let epoch = sess.epoch();
    client
        .commit_frame(frame, T)
        .unwrap_or_else(|e| panic!("commit frame {frame}: {e}"));
    sess.wait_output(epoch, frame, T);
}

#[test]
fn kill_at_each_submission_and_retirement_boundary() {
    for point in [
        "recv_pause",
        "after_import_pause",
        "before_completion_pause",
        "after_completion_pause",
    ] {
        let mut sess = SessionProc::launch(1500, 2000, None);
        sess.wait_epoch_running(1, T);
        let mut client = FixtureClient::connect(&sess.socket_path).expect("client connect");
        client.commit_frame(1, T).expect("commit frame A");
        sess.wait_output(1, 1, T);

        let epoch0 = sess.epoch();
        // Arm the next worker with the fault, then replace the idle worker.
        sess.arm_fault(point);
        sess.kill_worker(Signal::KILL);
        sess.wait_epoch_running(epoch0 + 1, T);
        sess.wait_output(epoch0 + 1, 1, T);

        // Commit frame B; the armed worker pauses at the chosen boundary.
        let seq_b = client.begin_frame(2).expect("begin frame B");
        let marker = sess.wait_fault_marker(T);
        assert!(marker.exists(), "marker missing for {point}");

        // Kill the worker exactly at the boundary.
        sess.kill_worker(Signal::KILL);
        sess.wait_epoch_running(epoch0 + 2, T);
        // Authority committed B before submission; restored scene must be B.
        sess.wait_output(epoch0 + 2, 2, T);
        client.wait_callback(seq_b, T).expect("callback B");
        assert_eq!(client.callback_count(seq_b), 1, "callback count for B");
        client.wait_released(seq_b + 1, T).expect("release B");

        // Continue over the same connection with frame C.
        session_commit_and_verify(&sess, &mut client, 3);
        let status = sess.status();
        assert_eq!(status["accepted_connections"], "1", "point {point}");
        assert_eq!(status["active_connections"], "1", "point {point}");
        assert_eq!(status["stale_rejected"], "0", "point {point}");
        assert_eq!(status["duplicates_ignored"], "0", "point {point}");
        sess.quit();
    }
}

#[test]
fn second_client_makes_progress_while_first_is_stalled() {
    let mut sess = SessionProc::launch(2000, 2000, None);
    sess.wait_epoch_running(1, T);
    let mut c1 = FixtureClient::connect(&sess.socket_path).expect("client 1");
    let mut c2 = FixtureClient::connect(&sess.socket_path).expect("client 2");
    c1.commit_frame(1, T).expect("c1 frame 1");
    sess.wait_output(1, 1, T);
    // Client 2 is composited above client 1 and covers the same fixture area.
    c2.commit_frame(2, T).expect("c2 frame 2");
    sess.wait_output(1, 2, T);

    let epoch0 = sess.epoch();
    sess.arm_fault("recv_pause");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch0 + 1, T);
    sess.wait_output(epoch0 + 1, 2, T);

    let commits_before = sess.val_u64("commits");
    let seq1 = c1.begin_frame(3).expect("c1 begin 3");
    let _marker = sess.wait_fault_marker(T);
    // The authority must keep accepting protocol work while the worker holds
    // the first submission.
    let seq2 = c2.begin_frame(4).expect("c2 begin 4");
    sess.wait_status(
        |s| s["commits"].parse::<u64>().unwrap_or(0) >= commits_before + 2,
        T,
        "both commits accepted while worker stalled",
    );
    // Frame numbers are per-connection; both clients start at their own 0.
    assert_eq!((seq1, seq2), (1, 1));

    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch0 + 2, T);
    // Latest committed scene: client 2's frame 4 on top.
    sess.wait_output(epoch0 + 2, 4, T);
    c1.wait_callback(seq1, T).expect("c1 callback 3");
    c2.wait_callback(seq2, T).expect("c2 callback 4");
    assert_eq!(c1.callback_count(seq1), 1);
    assert_eq!(c2.callback_count(seq2), 1);
    let status = sess.status();
    assert_eq!(status["accepted_connections"], "2");
    assert_eq!(status["active_connections"], "2");
    sess.quit();
}

#[test]
fn client_disconnect_during_recovery_keeps_second_client() {
    let mut sess = SessionProc::launch(2000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut c1 = FixtureClient::connect(&sess.socket_path).expect("client 1");
    let mut c2 = FixtureClient::connect(&sess.socket_path).expect("client 2");
    c1.commit_frame(1, T).expect("c1 frame 1");
    sess.wait_output(1, 1, T);
    c2.commit_frame(5, T).expect("c2 frame 5");
    sess.wait_output(1, 5, T);

    let epoch0 = sess.epoch();
    sess.arm_fault("before_ready_pause");
    sess.kill_worker(Signal::KILL);
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists());
    // Authority is waiting for the replacement worker's Ready event.
    sess.wait_status(
        |s| {
            s.get("phase").map(|p| p == "recovering").unwrap_or(false)
                && s.get("epoch")
                    .and_then(|e| e.parse::<u64>().ok())
                    .unwrap_or(0)
                    > epoch0
        },
        T,
        "recovering with paused worker",
    );
    // Disconnect client 1 during recovery.
    drop(c1);
    sess.wait_status(
        |s| s.get("active_connections") == Some(&"1".to_string()),
        T,
        "client 1 disconnect noticed",
    );
    // Unpause the worker; it must restore only client 2's frame.
    release_from_marker(&marker);
    sess.wait_epoch_running(epoch0 + 1, T);
    sess.wait_output(epoch0 + 1, 5, T);

    c2.commit_frame(6, T).expect("c2 frame 6");
    sess.wait_output(epoch0 + 1, 6, T);
    let status = sess.status();
    assert_eq!(status["accepted_connections"], "2");
    assert_eq!(status["active_connections"], "1");
    assert_eq!(status["snapshots"], "1");
    sess.quit();
}

#[test]
fn duplicate_and_stale_completions_are_rejected() {
    let mut sess = SessionProc::launch(150, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("client");
    client.commit_frame(1, T).expect("frame 1");
    sess.wait_output(1, 1, T);

    // 1. Duplicate completion from the current worker.
    let e0 = sess.epoch();
    sess.arm_fault("before_completion_duplicate");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(e0 + 1, T);
    let seq2 = client.begin_frame(2).expect("begin 2");
    let marker = sess.wait_fault_marker(T);
    release_from_marker(&marker);
    client.wait_callback(seq2, T).expect("callback 2");
    client.pump(Duration::from_millis(50)).expect("pump");
    sess.wait_output(e0 + 1, 2, T);
    let st = sess.status();
    assert!(
        st["duplicates_ignored"].parse::<u64>().unwrap() >= 1,
        "duplicate completion not observed: {st:?}"
    );
    assert_eq!(client.callback_count(seq2), 1);

    // 2. Wrong-epoch completion from a live worker.
    let e1 = sess.epoch();
    sess.arm_fault("before_completion_stale_epoch");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(e1 + 1, T);
    let seq3 = client.begin_frame(3).expect("begin 3");
    let marker = sess.wait_fault_marker(T);
    release_from_marker(&marker);
    client.wait_callback(seq3, T).expect("callback 3");
    sess.wait_output(e1 + 1, 3, T);
    let st = sess.status();
    assert!(
        st["stale_rejected"].parse::<u64>().unwrap() >= 1,
        "stale epoch not observed: {st:?}"
    );
    assert_eq!(client.callback_count(seq3), 1);

    // 3. Unknown sequence for the current epoch.
    let e2 = sess.epoch();
    sess.arm_fault("before_completion_stale_seq");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(e2 + 1, T);
    let seq4 = client.begin_frame(4).expect("begin 4");
    let marker = sess.wait_fault_marker(T);
    release_from_marker(&marker);
    client.wait_callback(seq4, T).expect("callback 4");
    sess.wait_output(e2 + 1, 4, T);
    assert_eq!(client.callback_count(seq4), 1);

    // 4. Old worker reporting completion after the authority replaced it.
    let e3 = sess.epoch();
    sess.arm_fault("before_completion_stale_exit");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(e3 + 1, T);
    let seq5 = client.begin_frame(5).expect("begin 5");
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists());
    // Do not release yet: the worker is stalled with an outstanding frame.
    // The authority's progress deadline must replace it.
    sess.wait_epoch_running(e3 + 2, T);
    sess.wait_output(e3 + 2, 5, T);
    client
        .wait_callback(seq5, T)
        .expect("callback 5 after restore");
    let stale_before = sess.val_u64("stale_rejected");
    // Now let the superseded worker emit its old-epoch completion and exit.
    release_from_marker(&marker);
    sess.wait_status(
        |s| s["stale_rejected"].parse::<u64>().unwrap_or(0) > stale_before,
        T,
        "stale completion from superseded worker rejected",
    );
    client.pump(Duration::from_millis(50)).expect("pump");
    assert_eq!(client.callback_count(seq5), 1);
    sess.wait_output(e3 + 2, 5, T);
    sess.quit();
}

#[test]
fn repeated_worker_crashes_degrade_and_stop_spawning() {
    let mut sess = SessionProc::launch(500, 1000, Some("exit_start"));
    let status = sess.wait_status(
        |s| s.get("phase").map(|p| p == "degraded").unwrap_or(false),
        T,
        "degraded after capped restarts",
    );
    assert_eq!(status["restarts"], "4");
    assert_eq!(status["consecutive_failures"], "5");
    assert_eq!(status["worker_pid"], "0");
    let restarts = status["restarts"].clone();
    std::thread::sleep(Duration::from_millis(200));
    let status2 = sess.status();
    assert_eq!(status2["phase"], "degraded");
    assert_eq!(status2["restarts"], restarts);
    assert_eq!(status2["worker_pid"], "0");
    sess.quit();
}

/// A stalled worker is retired alive while its replacement starts. When the
/// retired worker resumes it must only write its own epoch generation; the
/// authority-published headless output must remain the replacement's frame.
#[test]
fn retired_worker_cannot_corrupt_published_output() {
    let mut sess = SessionProc::launch(150, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("client connect");
    client.commit_frame(1, T).expect("frame 1");
    sess.wait_output(1, 1, T);

    let epoch0 = sess.epoch();
    sess.arm_fault("recv_pause");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch0 + 1, T);
    sess.wait_output(epoch0 + 1, 1, T);

    let seq_b = client.begin_frame(2).expect("begin frame 2");
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists());

    // The authority's progress deadline retires the paused worker alive and
    // starts the replacement, which publishes a new epoch generation.
    sess.wait_epoch_running(epoch0 + 2, T);
    sess.wait_output(epoch0 + 2, 2, T);
    let replacement_pid = sess.worker_pid();
    assert!(replacement_pid > 0);
    let stale_before = sess.val_u64("stale_rejected");

    // Let the retired old worker finish its work: it imports, renders and
    // writes frame 2 for the old epoch, then reports a stale completion.
    release_from_marker(&marker);
    sess.wait_status(
        |s| s["stale_rejected"].parse::<u64>().unwrap_or(0) > stale_before,
        T,
        "stale completion from retired worker rejected",
    );

    // The published output must stay on the replacement generation.
    let expected = expected_output(2);
    for _ in 0..200 {
        let (hdr, pixels) = sess.read_output().expect("published output readable");
        assert!(
            hdr.epoch >= epoch0 + 2,
            "retired worker wrote published output: {hdr:?}"
        );
        assert_eq!(hdr.pid, replacement_pid);
        assert_eq!(pixels, expected);
        std::thread::sleep(Duration::from_millis(1));
    }

    client
        .wait_callback(seq_b, T)
        .expect("callback for frame 2 after restore");
    assert_eq!(client.callback_count(seq_b), 1);
    client.wait_released(seq_b + 1, T).expect("frame 2 release");

    client
        .commit_frame(3, T)
        .expect("frame 3 after stale resume");
    sess.wait_output(epoch0 + 2, 3, T);
    let st = sess.status();
    assert_eq!(st["accepted_connections"], "1");
    assert_eq!(st["active_connections"], "1");
    assert_eq!(st["output_epoch"], (epoch0 + 2).to_string());
    assert!(st["stale_rejected"].parse::<u64>().unwrap() >= 1);
    sess.quit();
}

#[test]
fn mapped_snapshot_transport_recovers_after_worker_kill() {
    let mut sess = SessionProc::launch_with_snapshot_transport("mapped");
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("client connect");
    client.commit_frame(1, T).expect("frame 1");
    sess.wait_output(1, 1, T);
    let ids = sess.status()["active_connection_ids"].clone();

    let epoch0 = sess.epoch();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch0 + 1, T);
    sess.wait_output(epoch0 + 1, 1, T);
    client
        .overwrite_backing_without_commit(88)
        .expect("overwrite released backing");
    client
        .commit_frame(2, T)
        .expect("frame 2 over same connection");
    sess.wait_output(epoch0 + 1, 2, T);
    let st = sess.status();
    assert_eq!(st["accepted_connections"], "1");
    assert_eq!(st["active_connection_ids"], ids);
    assert_eq!(st["snapshots"], "1");
    sess.quit();
}

/// A failed output rotation must never let `spawn_worker` proceed with the
/// previous epoch's output resource. One-shot failure at each establishment
/// stage is refused for that epoch and recovered on the next rotation.
#[test]
fn output_rotation_failure_blocks_worker_spawn_until_output_is_established() {
    for stage in ["create", "invalidate", "publish"] {
        let mut sess = SessionProc::launch_with_output_fault(1500, 2000, stage);
        sess.wait_epoch_running(1, T);
        let mut client = FixtureClient::connect(&sess.socket_path).expect("client connect");
        client.commit_frame(1, T).expect("frame A");
        sess.wait_output(1, 1, T);
        let ids = sess.status()["active_connection_ids"].clone();

        let epoch0 = sess.epoch();
        let pid0 = sess.worker_pid();
        sess.kill_worker(Signal::KILL);

        // Epoch epoch0+1 fails rotation and must be refused; the following
        // epoch establishes a fresh output file and spawns a worker.
        let st = sess.wait_epoch_running(epoch0 + 2, T);
        assert_eq!(
            st["output_epoch"],
            (epoch0 + 2).to_string(),
            "stage {stage}"
        );
        assert_eq!(st["output_failures"], "1", "stage {stage}");
        assert_eq!(st["spawn_refusals"], "1", "stage {stage}");
        assert_eq!(st["workers_spawned"], "2", "stage {stage}");
        assert_eq!(st["accepted_connections"], "1", "stage {stage}");
        assert_eq!(st["active_connection_ids"], ids, "stage {stage}");
        assert_ne!(sess.worker_pid(), pid0);

        // Restored scene is still A, published by the replacement worker.
        let (hdr, pixels) = sess.wait_output(epoch0 + 2, 1, T);
        assert_eq!(hdr.epoch, epoch0 + 2, "stage {stage}");
        assert_eq!(hdr.pid, sess.worker_pid(), "stage {stage}");
        assert_eq!(pixels, expected_output(1), "stage {stage}");
        let link = fs::read_link(&sess.output_path).expect("read published output link");
        assert_eq!(
            link,
            PathBuf::from(format!("headless-0.epoch-{}.frame", epoch0 + 2)),
            "stage {stage}"
        );

        // Same connection continues on the established generation.
        client.commit_frame(2, T).expect("frame B");
        sess.wait_output(epoch0 + 2, 2, T);
        let st = sess.status();
        assert_eq!(st["duplicates_ignored"], "0", "stage {stage}");
        assert_eq!(st["in_flight"], "0", "stage {stage}");
        assert_eq!(st["pending_callbacks"], "0", "stage {stage}");
        sess.quit();
    }
}

/// Persistent rotation failure degrades the session instead of spawning a
/// worker on a stale output generation. The last published frame stays the
/// last established one and the authority remains responsive.
#[test]
fn persistent_output_rotation_failure_degrades_without_spawning_on_stale_output() {
    let mut sess = SessionProc::launch_with_output_fault(1500, 1000, "publish:always");
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("client connect");
    client.commit_frame(1, T).expect("frame A");
    let (hdr_a, _) = sess.wait_output(1, 1, T);
    let worker1 = hdr_a.pid;
    assert_eq!(worker1, sess.worker_pid());

    sess.kill_worker(Signal::KILL);
    let st = sess.wait_status(
        |s| s.get("phase").map(|p| p == "degraded").unwrap_or(false),
        T,
        "degraded after persistent output rotation failure",
    );
    assert_eq!(st["workers_spawned"], "1");
    assert_eq!(st["worker_pid"], "0");
    assert_eq!(st["output_epoch"], "0");
    assert!(st["output_failures"].parse::<u64>().unwrap() >= 1);
    assert!(st["spawn_refusals"].parse::<u64>().unwrap() >= 1);
    assert_eq!(st["restarts"], "4");
    assert_eq!(st["accepted_connections"], "1");
    assert_eq!(st["active_connections"], "1");

    // The published output still resolves to the last established generation.
    let link = fs::read_link(&sess.output_path).expect("published output link");
    assert_eq!(link, PathBuf::from("headless-0.epoch-1.frame"));
    let (hdr, pixels) = sess.read_output().expect("published output readable");
    assert_eq!(hdr.epoch, 1);
    assert_eq!(hdr.pid, worker1);
    assert_eq!(pixels, expected_output(1));

    // No worker was ever spawned on the stale generation.
    std::thread::sleep(Duration::from_millis(100));
    let st2 = sess.status();
    assert_eq!(st2["workers_spawned"], "1");
    assert_eq!(st2["phase"], "degraded");
    assert_eq!(st2["active_connections"], "1");
    assert_eq!(st2["pending_callbacks"], "0");
    assert_eq!(st2["in_flight"], "0");
    sess.quit();
}

/// A commit accepted after the restoration Hello snapshot must not have its
/// callback completed by the restored frame, and must still be presented.
#[test]
fn commit_during_scene_restoration_is_presented_after_restore() {
    let mut sess = SessionProc::launch(1500, 2000, None);
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("client connect");
    client.commit_frame(1, T).expect("frame A");
    sess.wait_output(1, 1, T);
    let ids = sess.status()["active_connection_ids"].clone();

    let epoch0 = sess.epoch();
    // The replacement worker pauses after importing/rendering the restoration
    // Hello and before reporting the restored frame complete.
    sess.arm_fault("restore_pause");
    sess.kill_worker(Signal::KILL);
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists());
    let st = sess.wait_status(
        |s| s.get("restoring") == Some(&"1".to_string()),
        T,
        "restoration in progress",
    );
    assert_eq!(st["phase"], "recovering");
    assert_eq!(st["epoch"], (epoch0 + 1).to_string());
    assert!(st["restore_watermark"].parse::<u64>().unwrap() >= 1);

    // Commit frame B after the Hello was sent, while restoration is pending.
    let commits_before = sess.val_u64("commits");
    let seq_b = client
        .begin_frame(2)
        .expect("commit frame B during restore");
    sess.wait_status(
        |s| s["commits"].parse::<u64>().unwrap_or(0) == commits_before + 1,
        T,
        "commit accepted during restoration",
    );
    client
        .wait_released(seq_b + 1, T)
        .expect("buffer release B");
    client
        .overwrite_backing_without_commit(66)
        .expect("overwrite released backing");
    assert_eq!(
        client.callback_count(seq_b),
        0,
        "callback must not complete before B is presented"
    );
    let st = sess.status();
    assert_eq!(st["pending_callbacks"], "1");
    assert_eq!(st["pending_restore_commits"], "1");
    assert_eq!(st["in_flight"], "0");
    assert_eq!(st["snapshots"], "1");

    // While the worker is paused after rendering the restored scene, the new
    // generation shows restored frame A, never the intervening frame B.
    let (hdr, pixels) = sess.read_output().expect("restored frame rendered");
    assert_eq!(hdr.epoch, epoch0 + 1);
    assert_eq!(hdr.pid, sess.worker_pid());
    assert_eq!(pixels, expected_output(1));
    let link = fs::read_link(&sess.output_path).expect("published output link");
    assert_eq!(
        link,
        PathBuf::from(format!("headless-0.epoch-{}.frame", epoch0 + 1))
    );

    release_from_marker(&marker);
    sess.wait_epoch_running(epoch0 + 1, T);
    sess.wait_output(epoch0 + 1, 2, T);
    client
        .wait_callback(seq_b, T)
        .expect("callback for B after presentation");
    client.pump(Duration::from_millis(50)).expect("pump");
    assert_eq!(client.callback_count(seq_b), 1);
    let st = sess.status();
    assert_eq!(st["pending_callbacks"], "0");
    assert_eq!(st["pending_restore_commits"], "0");
    assert_eq!(st["in_flight"], "0");
    assert_eq!(st["snapshots"], "1");
    assert_eq!(st["duplicates_ignored"], "0");
    assert_eq!(st["accepted_connections"], "1");
    assert_eq!(st["active_connection_ids"], ids);

    // Same connection continues with frame C.
    client.commit_frame(3, T).expect("frame C");
    sess.wait_output(epoch0 + 1, 3, T);
    sess.quit();
}

/// A surface removed while restoration is in flight is reconciled after the
/// restored frame completes: the worker is told to remove the layer.
#[test]
fn surface_destroy_during_restore_is_reconciled() {
    let mut sess = SessionProc::launch(1500, 2000, None);
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("client connect");
    client.commit_frame(1, T).expect("frame A");
    sess.wait_output(1, 1, T);
    let ids = sess.status()["active_connection_ids"].clone();

    let epoch0 = sess.epoch();
    sess.arm_fault("restore_pause");
    sess.kill_worker(Signal::KILL);
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists());
    sess.wait_status(
        |s| s.get("restoring") == Some(&"1".to_string()),
        T,
        "restoration in progress",
    );

    // Destroy the surface while the worker holds an uncompleted restoration
    // of it. Authority state retires the snapshot immediately.
    client
        .destroy_surface()
        .expect("destroy surface during restore");
    sess.wait_status(
        |s| s["snapshots"] == "0" && s["active_connections"] == "1",
        T,
        "snapshot released after destroy during restore",
    );

    release_from_marker(&marker);
    sess.wait_epoch_running(epoch0 + 1, T);
    // Restoration completes, then the reconciled removal clears the layer.
    sess.wait_output_raw(
        epoch0 + 1,
        &expected_empty_output(),
        T,
        "empty scene after destroy during restore",
    );
    sess.wait_status(
        |s| s["pending_removes"] == "0",
        T,
        "removal reconciled and acknowledged",
    );
    let st = sess.status();
    assert_eq!(st["snapshots"], "0");
    assert_eq!(st["pending_callbacks"], "0");
    assert_eq!(st["in_flight"], "0");
    assert_eq!(st["duplicates_ignored"], "0");
    assert_eq!(st["accepted_connections"], "1");
    assert_eq!(st["active_connection_ids"], ids);

    // A recreated surface over the same connection presents normally.
    client.create_role_surface().expect("recreate surface");
    client
        .commit_frame(2, T)
        .expect("frame B on recreated surface");
    sess.wait_output(epoch0 + 1, 2, T);
    let st = sess.status();
    assert_eq!(st["snapshots"], "1");
    assert_eq!(st["pending_callbacks"], "0");
    assert_eq!(st["in_flight"], "0");
    assert_eq!(st["active_connection_ids"], ids);
    sess.quit();
}

/// Persistent snapshot arena: released-buffer overwrite recovery, zero
/// per-frame descriptors, and bounded slot reuse with an arena that holds only
/// two page-rounded slots for the fixture frame.
#[test]
fn arena_snapshot_transport_recovers_and_reuses_slots() {
    let budget = 200_000u64;
    // Fixture snapshot is 76,800 bytes -> 19 pages (77,824 bytes) per slot;
    // the page-rounded arena holds two slots (155,648 of 200,704 bytes).
    let mut sess = SessionProc::launch_arena_with_budget(1500, 2000, budget);
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("client connect");
    client.commit_frame(1, T).expect("frame 1");
    sess.wait_output(1, 1, T);
    let ids = sess.status()["active_connection_ids"].clone();
    let st = sess.status();
    assert_eq!(st["arena_bytes"], "200704");
    assert_eq!(st["arena_free_bytes"], "122880");
    assert_eq!(st["ipc_fds_passed"], "0");

    client
        .overwrite_backing_without_commit(88)
        .expect("overwrite released backing");
    let epoch0 = sess.epoch();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch0 + 1, T);
    sess.wait_output(epoch0 + 1, 1, T);
    let st = sess.status();
    assert_eq!(st["accepted_connections"], "1");
    assert_eq!(st["active_connection_ids"], ids);
    assert_eq!(st["snapshots"], "1");
    assert_eq!(st["arena_retiring_slots"], "0");
    assert_eq!(st["ipc_fds_passed"], "0");

    // Many sequential frames must reuse the two arena slots; a leaked slot
    // would exhaust the arena after the third commit.
    for frame in 2..=60u32 {
        client.commit_frame(frame, T).expect("arena frame commit");
        sess.wait_output(epoch0 + 1, frame, T);
    }
    let st = sess.status();
    assert_eq!(st["rejected_commits"], "0");
    assert_eq!(st["snapshots"], "1");
    assert_eq!(st["arena_retiring_slots"], "0");
    assert_eq!(st["arena_free_bytes"], "122880");
    assert_eq!(st["arena_allocations"], "60");
    assert_eq!(st["ipc_fds_passed"], "0");
    assert_eq!(st["accepted_connections"], "1");
    assert_eq!(st["active_connection_ids"], ids);
    assert_eq!(st["stale_rejected"], "0");
    assert_eq!(st["duplicates_ignored"], "0");
    assert_eq!(st["pending_callbacks"], "0");
    assert_eq!(st["in_flight"], "0");
    sess.quit();
}

/// Arena transport under worker kills at each submission/retirement boundary.
#[test]
fn arena_transport_recovers_at_submission_boundaries() {
    for point in [
        "recv_pause",
        "after_import_pause",
        "before_completion_pause",
        "after_completion_pause",
    ] {
        let mut sess = SessionProc::launch_with_snapshot_transport("arena");
        sess.wait_epoch_running(1, T);
        let mut client = FixtureClient::connect(&sess.socket_path).expect("client connect");
        client.commit_frame(1, T).expect("commit frame A");
        sess.wait_output(1, 1, T);
        let ids = sess.status()["active_connection_ids"].clone();

        let epoch0 = sess.epoch();
        sess.arm_fault(point);
        sess.kill_worker(Signal::KILL);
        sess.wait_epoch_running(epoch0 + 1, T);
        sess.wait_output(epoch0 + 1, 1, T);

        let seq_b = client.begin_frame(2).expect("begin frame B");
        let marker = sess.wait_fault_marker(T);
        assert!(marker.exists(), "marker missing for {point}");
        client
            .overwrite_backing_without_commit(55)
            .expect("overwrite released backing");

        sess.kill_worker(Signal::KILL);
        sess.wait_epoch_running(epoch0 + 2, T);
        sess.wait_output(epoch0 + 2, 2, T);
        client.wait_callback(seq_b, T).expect("callback B");
        assert_eq!(client.callback_count(seq_b), 1, "callback count for B");
        client.wait_released(seq_b + 1, T).expect("release B");

        client.commit_frame(3, T).expect("commit frame C");
        sess.wait_output(epoch0 + 2, 3, T);
        let st = sess.status();
        assert_eq!(st["accepted_connections"], "1", "point {point}");
        assert_eq!(st["active_connection_ids"], ids, "point {point}");
        assert_eq!(st["stale_rejected"], "0", "point {point}");
        assert_eq!(st["duplicates_ignored"], "0", "point {point}");
        assert_eq!(st["ipc_fds_passed"], "0", "point {point}");
        assert_eq!(st["arena_retiring_slots"], "0", "point {point}");
        assert_eq!(st["snapshots"], "1", "point {point}");
        sess.quit();
    }
}

/// Arena slots published in a restoration Hello are quarantined until the
/// worker acknowledges the Hello, then the intervening commit is presented.
#[test]
fn arena_commit_during_restore_retires_only_after_ack() {
    let mut sess = SessionProc::launch_with_snapshot_transport("arena");
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("client connect");
    client.commit_frame(1, T).expect("frame A");
    sess.wait_output(1, 1, T);
    let ids = sess.status()["active_connection_ids"].clone();
    let arena_bytes: u64 = sess.val_u64("arena_bytes");
    let slot_bytes: u64 = (160u64 * 120 * 4).div_ceil(4096) * 4096;

    let epoch0 = sess.epoch();
    sess.arm_fault("restore_pause");
    sess.kill_worker(Signal::KILL);
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists());
    sess.wait_status(
        |s| s.get("restoring") == Some(&"1".to_string()),
        T,
        "restoration in progress",
    );

    // The restoration Hello published frame A's slot. Replacing the scene with
    // frame B releases A, but its slot must stay quarantined until the worker
    // acknowledges the Hello.
    let commits_before = sess.val_u64("commits");
    let seq_b = client
        .begin_frame(2)
        .expect("commit frame B during restore");
    sess.wait_status(
        |s| s["commits"].parse::<u64>().unwrap_or(0) == commits_before + 1,
        T,
        "commit accepted during restoration",
    );
    client.wait_released(seq_b + 1, T).expect("release B");
    let st = sess.status();
    assert_eq!(st["pending_restore_commits"], "1");
    assert_eq!(st["arena_retiring_slots"], "1");
    assert_eq!(
        st["arena_free_bytes"],
        (arena_bytes - 2 * slot_bytes).to_string()
    );
    assert_eq!(st["ipc_fds_passed"], "0");

    // Restored output is A, rendered from the still-quarantined arena slot.
    let (hdr, pixels) = sess.read_output().expect("restored frame rendered");
    assert_eq!(hdr.epoch, epoch0 + 1);
    assert_eq!(pixels, expected_output(1));

    release_from_marker(&marker);
    sess.wait_epoch_running(epoch0 + 1, T);
    sess.wait_output(epoch0 + 1, 2, T);
    client.wait_callback(seq_b, T).expect("callback B");
    client.pump(Duration::from_millis(50)).expect("pump");
    assert_eq!(client.callback_count(seq_b), 1);
    let st = sess.status();
    assert_eq!(st["pending_restore_commits"], "0");
    assert_eq!(st["arena_retiring_slots"], "0");
    assert_eq!(
        st["arena_free_bytes"],
        (arena_bytes - slot_bytes).to_string()
    );
    assert_eq!(st["snapshots"], "1");
    assert_eq!(st["duplicates_ignored"], "0");
    assert_eq!(st["accepted_connections"], "1");
    assert_eq!(st["active_connection_ids"], ids);

    client.commit_frame(3, T).expect("frame C");
    sess.wait_output(epoch0 + 1, 3, T);
    sess.quit();
}
