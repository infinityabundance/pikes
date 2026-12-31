//! Hostile-input and lifecycle edge tests for the M0 SHM authority.
//!
//! These exercise untrusted client inputs (oversized geometry, snapshot-budget
//! overflow, truncated SHM pools, malformed buffer requests) and resource
//! lifecycle during recovery (client commits while the worker is unavailable,
//! surface destruction during recovery, re-creation over the same connection).
//! A hostile client must never crash the authority or disturb another client.

mod common;

use std::time::Duration;

use common::{
    expected_empty_output, expected_output, make_memfd, BufferSpec, FixtureClient, SessionProc,
};
use rustix::process::Signal;
use wayland_client::protocol::wl_shm;

const T: Duration = Duration::from_secs(10);

fn good_id_of(status: &std::collections::BTreeMap<String, String>, good: &str) -> bool {
    status["active_connection_ids"]
        .split(',')
        .any(|id| id == good)
}

fn launch() -> (SessionProc, FixtureClient, String) {
    let sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("client connect");
    client.commit_frame(1, T).expect("initial commit");
    sess.wait_output(1, 1, T);
    let ids = sess.status()["active_connection_ids"].clone();
    (sess, client, ids)
}

#[test]
fn oversized_dimension_commit_rejected_other_client_continues() {
    let (mut sess, mut good, good_ids) = launch();
    let mut hostile = FixtureClient::connect(&sess.socket_path).expect("hostile connect");

    // 8193x1 exceeds MAX_SURFACE_DIM (8192) but is a well-formed SHM buffer.
    let file = make_memfd("pikes-hostile-dim", 8193 * 4);
    let (_pool, buffer) = hostile.create_pool_buffer(
        &file,
        BufferSpec {
            pool_size: 8193 * 4,
            offset: 0,
            width: 8193,
            height: 1,
            stride: 8193 * 4,
            format: wl_shm::Format::Xrgb8888,
        },
    );
    let seq = hostile
        .begin_frame_with_buffer(&buffer, 8193, 1)
        .expect("commit oversized");

    hostile
        .wait_callback(seq, T)
        .expect("callback for rejected commit");
    sess.wait_status(
        |s| s["rejected_commits"].parse::<u64>().unwrap_or(0) >= 1,
        T,
        "oversized commit rejected",
    );
    let st = sess.status();
    assert_eq!(st["snapshots"], "1", "rejected commit created a snapshot");
    assert_eq!(st["accepted_connections"], "2");
    assert_eq!(st["active_connections"], "2");

    // The good client is unaffected and keeps its connection identity.
    good.commit_frame(2, T).expect("good client continues");
    sess.wait_output(1, 2, T);
    let st = sess.status();
    assert!(good_id_of(&st, &good_ids), "good connection id changed");
    assert_eq!(st["pending_callbacks"], "0");
    assert_eq!(st["in_flight"], "0");
    sess.quit();
}

#[test]
fn snapshot_budget_overflow_rejected_without_copying() {
    let (mut sess, mut good, good_ids) = launch();
    let mut hostile = FixtureClient::connect(&sess.socket_path).expect("hostile connect");

    // 8192x4096 is within the per-dimension and 128 MiB client envelope but
    // needs 128 MiB, over the 64 MiB default aggregate at the 320x240 output.
    // The pool is sparse; the authority must reject before reading or copying
    // any pixels.
    let size: usize = 8192 * 4096 * 4;
    let file = make_memfd("pikes-hostile-budget", size as u64);
    let (_pool, buffer) = hostile.create_pool_buffer(
        &file,
        BufferSpec {
            pool_size: size as i32,
            offset: 0,
            width: 8192,
            height: 4096,
            stride: 8192 * 4,
            format: wl_shm::Format::Xrgb8888,
        },
    );
    let before = sess.status();
    let copied_before: u64 = before["snapshot_bytes_copied"].parse().unwrap_or(0);
    let created_before: u64 = before["snapshots_created"].parse().unwrap_or(0);

    let seq = hostile
        .begin_frame_with_buffer(&buffer, 8192, 4096)
        .expect("commit over-budget");
    hostile
        .wait_callback(seq, T)
        .expect("callback for over-budget commit");
    sess.wait_status(
        |s| s["rejected_commits"].parse::<u64>().unwrap_or(0) >= 1,
        T,
        "over-budget commit rejected",
    );
    let st = sess.status();
    assert_eq!(st["snapshots"], "1");
    assert_eq!(
        st["snapshot_bytes_copied"],
        copied_before.to_string(),
        "over-budget commit copied pixels"
    );
    assert_eq!(
        st["snapshots_created"],
        created_before.to_string(),
        "over-budget commit created a snapshot"
    );

    good.commit_frame(2, T).expect("good client continues");
    sess.wait_output(1, 2, T);
    assert!(good_id_of(&sess.status(), &good_ids));
    sess.quit();
}

#[test]
fn truncated_shm_pool_does_not_kill_authority_or_other_client() {
    let (mut sess, mut good, good_ids) = launch();
    let mut hostile = FixtureClient::connect(&sess.socket_path).expect("hostile connect");

    let size = 160 * 120 * 4;
    let file = make_memfd("pikes-hostile-truncate", size as u64);
    let (_pool, buffer) = hostile.create_pool_buffer(
        &file,
        BufferSpec {
            pool_size: size,
            offset: 0,
            width: 160,
            height: 120,
            stride: 160 * 4,
            format: wl_shm::Format::Xrgb8888,
        },
    );
    // Shrink the backing memfd behind the server's mapping, so the server's
    // first read faults (SIGBUS) rather than reading a valid committed image.
    rustix::fs::ftruncate(&file, 0).expect("truncate hostile pool");
    let seq = hostile
        .begin_frame_with_buffer(&buffer, 160, 120)
        .expect("commit truncated buffer");

    sess.wait_status(
        |s| s["rejected_commits"].parse::<u64>().unwrap_or(0) >= 1,
        T,
        "truncated pool commit rejected",
    );
    // Smithay posts a wl_shm error for a bad pool mapping, so the offending
    // connection may be disconnected; the authority must stay alive and the
    // good client must be unaffected either way.
    let got_error = hostile.wait_protocol_error(Duration::from_millis(500));
    if got_error {
        sess.wait_status(
            |s| s["active_connections"] == "1",
            T,
            "offending connection disconnected",
        );
    } else {
        let st = sess.wait_status(
            |s| s["active_connections"] == "2",
            T,
            "both connections active",
        );
        // If the authority kept the connection, the callback was completed and
        // the client is still usable at the protocol level.
        let _ = seq;
        assert_eq!(st["pending_callbacks"], "0");
    }
    let st = sess.status();
    assert_eq!(st["accepted_connections"], "2");
    assert_eq!(st["active_connection_ids"], good_ids);
    assert_eq!(st["snapshots"], "1");

    good.commit_frame(2, T)
        .expect("good client continues after SIGBUS");
    sess.wait_output(1, 2, T);
    sess.quit();
}

#[test]
fn malformed_buffer_requests_kill_only_the_offending_connection() {
    let (mut sess, mut good, good_ids) = launch();

    // 1. stride smaller than width*bpp: Smithay rejects wl_shm.create_buffer
    // with a protocol error on the hostile connection only.
    let mut bad_stride = FixtureClient::connect(&sess.socket_path).expect("bad stride connect");
    let size = 160 * 120 * 4;
    let file = make_memfd("pikes-bad-stride", size as u64);
    let (_pool, _buffer) = bad_stride.create_pool_buffer(
        &file,
        BufferSpec {
            pool_size: size,
            offset: 0,
            width: 160,
            height: 120,
            stride: 100,
            format: wl_shm::Format::Xrgb8888,
        },
    );
    assert!(
        bad_stride.wait_protocol_error(T),
        "server did not reject malformed stride"
    );
    sess.wait_status(
        |s| s["active_connections"] == "1" && s["accepted_connections"] == "2",
        T,
        "bad-stride client disconnected, good client kept",
    );
    assert_eq!(sess.status()["active_connection_ids"], good_ids);
    good.commit_frame(2, T).expect("good client continues");
    sess.wait_output(1, 2, T);

    // 2. unsupported SHM format on a new connection: same isolation.
    let mut bad_format = FixtureClient::connect(&sess.socket_path).expect("bad format connect");
    let file2 = make_memfd("pikes-bad-format", size as u64);
    let (_pool2, _buffer2) = bad_format.create_pool_buffer(
        &file2,
        BufferSpec {
            pool_size: size,
            offset: 0,
            width: 160,
            height: 120,
            stride: 160 * 4,
            format: wl_shm::Format::Rgb565,
        },
    );
    assert!(
        bad_format.wait_protocol_error(T),
        "server did not reject unsupported format"
    );
    sess.wait_status(
        |s| s["active_connections"] == "1" && s["accepted_connections"] == "3",
        T,
        "bad-format client disconnected, good client kept",
    );
    let st = sess.status();
    assert_eq!(st["active_connection_ids"], good_ids);
    good.commit_frame(3, T)
        .expect("good client continues again");
    sess.wait_output(1, 3, T);
    assert_eq!(st["stale_rejected"], "0");
    sess.quit();
}

#[test]
fn aggregate_snapshot_budget_enforced_before_copy() {
    const BUDGET: u64 = 160_000;
    const FRAME_BYTES: u64 = (160 * 120 * 4) as u64;
    let mut sess = SessionProc::launch_with_snapshot_budget(1000, 3000, None, Some(BUDGET));
    sess.wait_epoch_running(1, T);
    let mut c1 = FixtureClient::connect(&sess.socket_path).expect("client 1");
    let mut c2 = FixtureClient::connect(&sess.socket_path).expect("client 2");
    let mut c3 = FixtureClient::connect(&sess.socket_path).expect("client 3");

    c1.commit_frame(1, T).expect("client 1 frame 1");
    sess.wait_output(1, 1, T);
    let st = sess.status();
    assert_eq!(st["snapshots"], "1");
    assert_eq!(st["live_snapshot_bytes"], FRAME_BYTES.to_string());
    assert_eq!(st["snapshot_budget_bytes"], BUDGET.to_string());

    c2.commit_frame(2, T).expect("client 2 frame 2");
    sess.wait_output(1, 2, T);
    let st = sess.status();
    assert_eq!(st["snapshots"], "2");
    assert_eq!(st["live_snapshot_bytes"], (2 * FRAME_BYTES).to_string());
    let created_before: u64 = st["snapshots_created"].parse().unwrap();
    let copied_before: u64 = st["snapshot_bytes_copied"].parse().unwrap();

    // A third 76,800-byte snapshot would put live bytes at 230,400 > 160,000.
    // It must be rejected before copying or allocating snapshot storage.
    c3.commit_frame(3, T)
        .expect("rejected commit still releases and completes");
    sess.wait_status(
        |s| s["rejected_commits"].parse::<u64>().unwrap_or(0) == 1,
        T,
        "aggregate snapshot budget rejection",
    );
    let st = sess.status();
    assert_eq!(st["snapshots_created"], created_before.to_string());
    assert_eq!(st["snapshot_bytes_copied"], copied_before.to_string());
    assert_eq!(st["snapshots"], "2");
    assert_eq!(st["live_snapshot_bytes"], (2 * FRAME_BYTES).to_string());
    assert_eq!(st["accepted_connections"], "3");
    assert_eq!(st["active_connections"], "3");
    let (_, pixels) = sess.read_output().expect("output readable");
    assert_eq!(pixels, expected_output(2), "rejected frame must not appear");

    // A client leaving releases its snapshot, freeing budget for updates.
    drop(c2);
    sess.wait_status(
        |s| {
            s["active_connections"] == "2"
                && s["snapshots"] == "1"
                && s["live_snapshot_bytes"] == FRAME_BYTES.to_string()
        },
        T,
        "snapshot released on client disconnect",
    );
    c1.commit_frame(4, T)
        .expect("commit accepted after budget freed");
    sess.wait_output(1, 4, T);
    let st = sess.status();
    assert_eq!(st["rejected_commits"], "1");
    // Replacing c1's layer allocates the new snapshot while the old one is
    // still live (76,800 + 76,800 <= 160,000), then releases the old one.
    assert_eq!(st["snapshots"], "1");
    assert_eq!(st["live_snapshot_bytes"], FRAME_BYTES.to_string());
    sess.quit();
}

#[test]
fn xdg_role_errors_are_reported_only_to_offender() {
    let (mut sess, mut good, good_ids) = launch();

    // 1. Destroying an xdg_surface before its role object is a
    // defunct_role_object error on that client only.
    let mut bad_destroy = FixtureClient::connect(&sess.socket_path).expect("bad destroy connect");
    bad_destroy
        .destroy_xdg_surface_before_role()
        .expect("destroy xdg_surface early");
    assert!(
        bad_destroy.wait_protocol_error(T),
        "server did not reject xdg_surface destroyed before its role"
    );
    sess.wait_status(
        |s| s["active_connections"] == "1" && s["accepted_connections"] == "2",
        T,
        "early-destroy client disconnected, good client kept",
    );
    assert_eq!(sess.status()["active_connection_ids"], good_ids);
    good.commit_frame(2, T).expect("good client continues");
    sess.wait_output(1, 2, T);

    // 2. Unsupported popups are rejected explicitly, not silently accepted.
    let mut bad_popup = FixtureClient::connect(&sess.socket_path).expect("bad popup connect");
    bad_popup
        .request_unsupported_popup()
        .expect("request popup");
    assert!(
        bad_popup.wait_protocol_error(T),
        "server did not reject unsupported popup"
    );
    sess.wait_status(
        |s| s["active_connections"] == "1" && s["accepted_connections"] == "3",
        T,
        "popup client disconnected, good client kept",
    );
    let st = sess.status();
    assert_eq!(st["active_connection_ids"], good_ids);
    good.commit_frame(3, T)
        .expect("good client continues again");
    sess.wait_output(1, 3, T);
    sess.quit();
}

#[test]
fn client_commit_while_worker_unavailable_is_restored() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("client connect");
    client.commit_frame(1, T).expect("frame 1");
    sess.wait_output(1, 1, T);
    let ids = sess.status()["active_connection_ids"].clone();

    let epoch0 = sess.epoch();
    sess.arm_fault("before_ready_pause");
    sess.kill_worker(Signal::KILL);
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists());
    sess.wait_status(
        |s| {
            s.get("phase").map(|p| p == "recovering").unwrap_or(false)
                && s.get("epoch").and_then(|e| e.parse::<u64>().ok()) == Some(epoch0 + 1)
                && s.get("worker_pid")
                    .and_then(|p| p.parse::<u32>().ok())
                    .unwrap_or(0)
                    > 0
        },
        T,
        "worker paused before ready",
    );

    // Commit a distinct frame while no worker can present it. The commit must
    // be accepted into authority scene state, not rejected or dropped.
    let commits_before: u64 = sess.val_u64("commits");
    let seq = client
        .begin_frame(2)
        .expect("commit while worker unavailable");
    sess.wait_status(
        |s| s["commits"].parse::<u64>().unwrap_or(0) == commits_before + 1,
        T,
        "commit accepted while worker unavailable",
    );
    // Authority owns the snapshot and releases the client buffer immediately.
    client.wait_released(seq + 1, T).expect("buffer released");
    assert_eq!(
        client.callback_count(seq),
        0,
        "callback before presentation"
    );
    // The client overwrites its released backing memory without committing.
    client
        .overwrite_backing_without_commit(77)
        .expect("overwrite released backing");

    // Let the replacement worker become ready. The restored scene must be the
    // committed frame 2, and the pending callback must complete exactly once.
    sess.release_fault();
    sess.wait_epoch_running(epoch0 + 1, T);
    sess.wait_output(epoch0 + 1, 2, T);
    client
        .wait_callback(seq, T)
        .expect("callback after restore");
    assert_eq!(client.callback_count(seq), 1);
    client.pump(Duration::from_millis(50)).expect("pump");

    let st = sess.status();
    assert_eq!(st["accepted_connections"], "1");
    assert_eq!(st["active_connection_ids"], ids);
    assert_eq!(st["rejected_commits"], "0");
    assert_eq!(st["pending_callbacks"], "0");
    assert_eq!(st["in_flight"], "0");
    assert_eq!(st["snapshots"], "1");
    sess.quit();
}

#[test]
fn surface_destroy_during_recovery_does_not_resurrect_scene() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("client connect");
    client.commit_frame(1, T).expect("frame 1");
    sess.wait_output(1, 1, T);
    let ids = sess.status()["active_connection_ids"].clone();

    let epoch0 = sess.epoch();
    sess.arm_fault("before_ready_pause");
    sess.kill_worker(Signal::KILL);
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists());
    sess.wait_status(
        |s| {
            s.get("phase").map(|p| p == "recovering").unwrap_or(false)
                && s.get("epoch").and_then(|e| e.parse::<u64>().ok()) == Some(epoch0 + 1)
                && s.get("worker_pid")
                    .and_then(|p| p.parse::<u32>().ok())
                    .unwrap_or(0)
                    > 0
        },
        T,
        "worker paused before ready",
    );

    // Destroy the toplevel role, xdg_surface and wl_surface while recovery is
    // in progress. The authority must retire the scene and its snapshot.
    client
        .destroy_surface()
        .expect("destroy surface during recovery");
    sess.wait_status(
        |s| s["snapshots"] == "0" && s["active_connections"] == "1",
        T,
        "scene snapshot released after surface destroy",
    );

    sess.release_fault();
    sess.wait_epoch_running(epoch0 + 1, T);
    let expected_empty = expected_empty_output();
    let (hdr, _) = sess.wait_output_raw(
        epoch0 + 1,
        &expected_empty,
        T,
        "empty scene after surface destroy",
    );
    assert_eq!(hdr.epoch, epoch0 + 1);
    let worker_pid: u32 = sess.status()["worker_pid"].parse().expect("worker pid");
    assert_eq!(hdr.pid, worker_pid);
    assert_eq!(sess.status()["snapshots"], "0");

    // A new surface/role over the same connection works and is presented by
    // the replacement worker.
    client.create_role_surface().expect("recreate surface");
    client
        .commit_frame(3, T)
        .expect("commit on recreated surface");
    sess.wait_output(epoch0 + 1, 3, T);
    let st = sess.status();
    assert_eq!(st["accepted_connections"], "1");
    assert_eq!(st["active_connection_ids"], ids);
    assert_eq!(st["snapshots"], "1");
    assert_eq!(st["pending_callbacks"], "0");
    assert_eq!(st["in_flight"], "0");
    sess.quit();
}
