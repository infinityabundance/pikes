mod common;

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use common::{expected_empty_output, expected_output, FixtureClient, SessionProc, WmFixtureClient};
use rustix::process::{kill_process, Pid, Signal};

const T: Duration = Duration::from_secs(10);

fn launch_transport(transport: &str) -> SessionProc {
    if transport == "arena" {
        SessionProc::launch_with_snapshot_transport("arena")
    } else {
        SessionProc::launch(1000, 3000, None)
    }
}

fn release_from_marker(marker: &std::path::Path) {
    let mut s = marker.as_os_str().to_os_string();
    s.push(".release");
    fs::write(std::path::PathBuf::from(s), b"go\n").expect("write release");
}

#[test]
fn occluded_update_preserves_output_and_completion_then_removal_reveals() {
    for transport in ["copy", "arena"] {
        let mut sess = launch_transport(transport);
        sess.wait_epoch_running(1, T);
        let mut bottom = FixtureClient::connect(&sess.socket_path).expect("bottom connect");
        let mut top = FixtureClient::connect(&sess.socket_path).expect("top connect");

        bottom.commit_frame(1, T).expect("bottom frame 1");
        sess.wait_output(1, 1, T);
        top.commit_frame(2, T).expect("top frame 2");
        sess.wait_output(1, 2, T);
        let (hdr_before, _) = sess.read_output().expect("published top frame");

        // Bottom changes under the fully covering opaque top layer: the
        // callback completes, but output composition/publication is skipped.
        let seq = bottom.begin_frame(3).expect("begin hidden frame 3");
        bottom
            .wait_callback(seq, T)
            .expect("callback for occluded update");
        bottom
            .wait_released(seq + 1, T)
            .expect("release for occluded update");
        bottom.pump(Duration::from_millis(50)).expect("pump");
        assert_eq!(
            bottom.callback_count(seq),
            1,
            "occluded update callback count ({transport})"
        );
        sess.wait_status(
            |s| s["in_flight"] == "0" && s["pending_callbacks"] == "0",
            T,
            "occluded update acknowledged",
        );
        let (hdr_after, pixels_after) = sess.read_output().expect("output after occluded update");
        assert_eq!(
            pixels_after,
            expected_output(2),
            "occluded update must preserve published pixels ({transport})"
        );
        assert_eq!(
            hdr_after.seq, hdr_before.seq,
            "occluded update must not publish a frame ({transport})"
        );

        // Removing the occluder reveals the updated bottom layer.
        top.destroy_surface().expect("destroy top surface");
        sess.wait_output(1, 3, T);
        let st = sess.wait_status(
            |s| s["pending_removes"] == "0",
            T,
            "removal acknowledged after reveal",
        );
        assert_eq!(st["duplicates_ignored"], "0");
        assert_eq!(st["stale_rejected"], "0");
        assert_eq!(st["accepted_connections"], "2");
        sess.quit();
    }
}

#[test]
fn worker_recovery_full_recomposes_occluded_scene_then_incremental_damage() {
    for transport in ["copy", "arena"] {
        let mut sess = launch_transport(transport);
        sess.wait_epoch_running(1, T);
        let mut bottom = FixtureClient::connect(&sess.socket_path).expect("bottom connect");
        let mut top = FixtureClient::connect(&sess.socket_path).expect("top connect");
        bottom.commit_frame(1, T).expect("bottom frame 1");
        sess.wait_output(1, 1, T);
        top.commit_frame(2, T).expect("top frame 2");
        sess.wait_output(1, 2, T);

        // Replacement worker must restore the full scene via Hello and then
        // apply subsequent damage/occlusion incrementally.
        let full_writes_before = sess.val_u64("worker_output_full_writes");
        let partial_writes_before = sess.val_u64("worker_output_partial_writes");
        let epoch0 = sess.epoch();
        sess.kill_worker(Signal::KILL);
        sess.wait_epoch_running(epoch0 + 1, T);
        sess.wait_output(epoch0 + 1, 2, T);
        let hello_status = sess.status();
        assert_eq!(
            hello_status["worker_last_output_slots_valid"], "1",
            "Hello restoration must full-write exactly one slot and invalidate the other"
        );
        assert!(
            sess.val_u64("worker_output_full_writes") > full_writes_before,
            "Hello restoration must perform a full output write ({transport})"
        );

        let seq = bottom.begin_frame(3).expect("begin hidden frame 3");
        bottom
            .wait_callback(seq, T)
            .expect("callback for occluded update after recovery");
        bottom
            .wait_released(seq + 1, T)
            .expect("release for occluded update after recovery");
        bottom.pump(Duration::from_millis(50)).expect("pump");
        assert_eq!(bottom.callback_count(seq), 1);
        sess.wait_status(
            |s| s["in_flight"] == "0" && s["pending_callbacks"] == "0",
            T,
            "occluded update acknowledged after recovery",
        );
        let (_, pixels) = sess.read_output().expect("output after hidden update");
        assert_eq!(
            pixels,
            expected_output(2),
            "restored occluded scene must stay unchanged ({transport})"
        );

        top.destroy_surface().expect("destroy top surface");
        sess.wait_output(epoch0 + 1, 3, T);
        let st = sess.wait_status(
            |s| s["pending_removes"] == "0",
            T,
            "removal acknowledged after recovery",
        );
        assert_eq!(st["accepted_connections"], "2");
        assert_eq!(st["active_connections"], "2");
        assert_eq!(st["stale_rejected"], "0");
        assert_eq!(st["duplicates_ignored"], "0");
        assert_eq!(
            st["worker_last_output_slots_valid"], "2",
            "second publication after recovery must also write the other slot fully"
        );
        assert_eq!(
            st["worker_output_full_writes"]
                .parse::<u64>()
                .unwrap()
                .saturating_sub(full_writes_before),
            2,
            "Hello plus the first post-recovery publish must be full writes ({transport})"
        );
        assert_eq!(
            st["worker_output_partial_writes"]
                .parse::<u64>()
                .unwrap()
                .saturating_sub(partial_writes_before),
            0,
            "post-recovery slot warmup must not use partial writes ({transport})"
        );
        sess.quit();
    }
}

#[test]
fn partial_client_damage_is_propagated_and_byte_identical() {
    const W: u32 = 40;
    const H: u32 = 30;
    const PX: u32 = 5;
    const PY: u32 = 4;
    const PW: u32 = 20;
    const PH: u32 = 15;
    let color_a = [0x20, 0x40, 0x60, 0xFF];
    let color_b = [0x90, 0x30, 0x50, 0xFF];
    for transport in ["copy", "arena"] {
        let mut sess = launch_transport(transport);
        sess.wait_epoch_running(1, T);
        let mut client = WmFixtureClient::connect(&sess.socket_path, false)
            .expect("connect partial-damage fixture");
        client
            .commit_solid(color_a, W, H, T)
            .expect("initial solid frame");
        let mut expected_a = expected_empty_output();
        for y in 0..H {
            for x in 0..W {
                let index = ((y * pikes::core::OUTPUT_WIDTH + x) * 4) as usize;
                expected_a[index..index + 4]
                    .copy_from_slice(&[color_a[0], color_a[1], color_a[2], 0xFF]);
            }
        }
        sess.wait_output_raw(1, &expected_a, T, "initial partial fixture frame");
        let composed_before = sess.val_u64("worker_composed_pixels");
        let full_before = sess.val_u64("worker_full_recomposes");
        let damage_before = sess.val_u64("worker_damage_recomposes");
        let output_full_before = sess.val_u64("worker_output_full_writes");
        let output_partial_before = sess.val_u64("worker_output_partial_writes");
        let output_pixels_before = sess.val_u64("worker_output_pixel_bytes");
        let output_writes_before = sess.val_u64("worker_output_write_bytes");

        client
            .commit_solid_region(color_b, W, H, (PX, PY, PW, PH), T)
            .expect("partial region commit");
        let mut expected_b = expected_a.clone();
        for y in PY..PY + PH {
            for x in PX..PX + PW {
                let index = ((y * pikes::core::OUTPUT_WIDTH + x) * 4) as usize;
                expected_b[index..index + 4]
                    .copy_from_slice(&[color_b[0], color_b[1], color_b[2], 0xFF]);
            }
        }
        sess.wait_output_raw(1, &expected_b, T, "partial damaged frame oracle");
        let composed_delta = sess
            .val_u64("worker_composed_pixels")
            .saturating_sub(composed_before);
        assert_eq!(
            composed_delta,
            u64::from(PW * PH),
            "composed damage must equal client-damaged pixels ({transport})"
        );
        assert_eq!(
            sess.val_u64("worker_full_recomposes")
                .saturating_sub(full_before),
            0,
            "partial update must not full recompose ({transport})"
        );
        assert!(
            sess.val_u64("worker_damage_recomposes")
                .saturating_sub(damage_before)
                >= 1,
            "partial update must use the damage path ({transport})"
        );
        let status = sess.status();
        assert_eq!(
            status["worker_last_output_slots_valid"], "2",
            "second publication must initialize the other output slot ({transport})"
        );
        let published_writes = sess
            .val_u64("worker_output_full_writes")
            .saturating_sub(output_full_before)
            + sess
                .val_u64("worker_output_partial_writes")
                .saturating_sub(output_partial_before);
        assert_eq!(
            published_writes, 1,
            "the partial update must publish exactly one output frame ({transport})"
        );
        let first_update_pixels = sess
            .val_u64("worker_output_pixel_bytes")
            .saturating_sub(output_pixels_before);
        assert!(
            first_update_pixels > 0,
            "output pixel bytes must be observable ({transport})"
        );
        assert_eq!(
            sess.val_u64("worker_output_write_bytes")
                .saturating_sub(output_writes_before),
            first_update_pixels + 64,
            "output write bytes include the header ({transport})"
        );

        // Third publication alternates back to the first slot and writes only
        // the accumulated 20x15 damage rows.
        let color_c = [0xC0, 0x40, 0x30, 0xFF];
        let composed_before_c = sess.val_u64("worker_composed_pixels");
        let full_before_c = sess.val_u64("worker_full_recomposes");
        let damage_before_c = sess.val_u64("worker_damage_recomposes");
        let output_full_before_c = sess.val_u64("worker_output_full_writes");
        let output_partial_before_c = sess.val_u64("worker_output_partial_writes");
        let output_pixels_before_c = sess.val_u64("worker_output_pixel_bytes");
        let output_writes_before_c = sess.val_u64("worker_output_write_bytes");
        client
            .commit_solid_region(color_c, W, H, (PX, PY, PW, PH), T)
            .expect("second partial region commit");
        let mut expected_c = expected_b.clone();
        for y in PY..PY + PH {
            for x in PX..PX + PW {
                let index = ((y * pikes::core::OUTPUT_WIDTH + x) * 4) as usize;
                expected_c[index..index + 4]
                    .copy_from_slice(&[color_c[0], color_c[1], color_c[2], 0xFF]);
            }
        }
        sess.wait_output_raw(1, &expected_c, T, "steady partial damaged frame oracle");
        assert_eq!(
            sess.val_u64("worker_composed_pixels")
                .saturating_sub(composed_before_c),
            u64::from(PW * PH),
            "steady partial composed pixels ({transport})"
        );
        assert_eq!(
            sess.val_u64("worker_full_recomposes")
                .saturating_sub(full_before_c),
            0
        );
        assert!(
            sess.val_u64("worker_damage_recomposes")
                .saturating_sub(damage_before_c)
                >= 1
        );
        assert_eq!(
            sess.val_u64("worker_output_partial_writes")
                .saturating_sub(output_partial_before_c),
            1,
            "steady partial update must write only the accumulated damage rows ({transport})"
        );
        assert_eq!(
            sess.val_u64("worker_output_full_writes")
                .saturating_sub(output_full_before_c),
            0,
            "steady partial update must not write a full frame ({transport})"
        );
        let steady_pixel_bytes = sess
            .val_u64("worker_output_pixel_bytes")
            .saturating_sub(output_pixels_before_c);
        assert_eq!(
            steady_pixel_bytes,
            u64::from(PW * PH * 4),
            "steady output pixel bytes must equal the damaged region ({transport})"
        );
        assert_eq!(
            sess.val_u64("worker_output_write_bytes")
                .saturating_sub(output_writes_before_c),
            steady_pixel_bytes + 64,
            "steady output write bytes include the header ({transport})"
        );
        let status = sess.status();
        assert_eq!(status["accepted_connections"], "1");
        assert_eq!(status["rejected_commits"], "0");
        sess.quit();
    }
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
fn worker_sigstop_stall_is_detected_at_default_timeout_and_recovers() {
    let mut sess = SessionProc::launch(500, 5000, None);
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("client");
    client.commit_frame(1, T).expect("frame 1");
    sess.wait_output(1, 1, T);
    let epoch0 = sess.epoch();
    let old_pid = sess.worker_pid();
    let conns_before = sess.status()["active_connection_ids"].clone();
    assert!(old_pid > 0);
    sess.kill_worker(Signal::STOP);
    let stop_start = std::time::Instant::now();
    let seq = client.begin_frame(2).expect("commit during stopped worker");
    let st = sess.wait_status(
        |s| {
            s.get("phase").map(String::as_str) == Some("running")
                && s.get("worker_pid")
                    .and_then(|v| v.parse::<u32>().ok())
                    .is_some_and(|p| p != 0 && p != old_pid)
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|e| e > epoch0)
        },
        T,
        "SIGSTOP stall recovery at default timeout",
    );
    let detect_us = st["last_detect_us"].parse::<u64>().unwrap_or(0);
    assert!(
        (300_000..=3_000_000).contains(&detect_us),
        "default 500 ms stall detect time out of bounds: {detect_us} us"
    );
    let new_epoch = sess.epoch();
    sess.wait_output(new_epoch, 2, T);
    client
        .wait_callback(seq, T)
        .expect("callback after stall recovery");
    assert_eq!(sess.status()["accepted_connections"], "1");
    assert_eq!(sess.status()["active_connection_ids"], conns_before);
    assert_eq!(sess.epoch(), new_epoch);
    assert!(stop_start.elapsed() < T);
    // Resume the stopped old worker after replacement: its epoch is fenced and
    // any stale completion is rejected without touching the new epoch.
    let stale_before = sess.val_u64("stale_rejected");
    kill_process(Pid::from_raw(old_pid as i32).expect("pid"), Signal::CONT)
        .expect("SIGCONT old worker");
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let old_alive = std::path::Path::new(&format!("/proc/{old_pid}")).exists();
        if !old_alive
            || sess.val_u64("stale_rejected") > stale_before
            || std::time::Instant::now() >= deadline
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let after = sess.status();
    assert_eq!(after["epoch"], new_epoch.to_string());
    assert_eq!(after["worker_pid"], st["worker_pid"]);
    let old_alive_after = std::path::Path::new(&format!("/proc/{old_pid}")).exists();
    assert!(
        sess.val_u64("stale_rejected") > stale_before || !old_alive_after,
        "old stopped worker neither fenced nor stale-rejected after SIGCONT"
    );
    sess.wait_output(new_epoch, 2, T);
    client
        .commit_frame(3, T)
        .expect("continue input after recovery");
    sess.wait_output(new_epoch, 3, T);
    let old_still = std::path::Path::new(&format!("/proc/{old_pid}")).exists();
    if old_still {
        let _ = kill_process(Pid::from_raw(old_pid as i32).expect("pid"), Signal::KILL);
    }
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
fn one_shot_completion_fault_does_not_repeat_on_later_frames() {
    let mut sess = SessionProc::launch(1500, 2000, None);
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("client");
    client.commit_frame(1, T).expect("frame 1");
    sess.wait_output(1, 1, T);

    let e0 = sess.epoch();
    sess.arm_fault("before_completion_duplicate");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(e0 + 1, T);
    let seq2 = client.begin_frame(2).expect("begin 2");
    let marker = sess.wait_fault_marker(T);
    release_from_marker(&marker);
    client.wait_callback(seq2, T).expect("callback 2");
    client.wait_released(seq2 + 1, T).expect("release 2");
    sess.wait_output(e0 + 1, 2, T);
    let st = sess.wait_status(
        |s| s["duplicates_ignored"].parse::<u64>().unwrap_or(0) >= 1,
        T,
        "one-shot duplicate observed",
    );
    let dup_before = st["duplicates_ignored"].parse::<u64>().expect("dup count");
    assert_eq!(dup_before, 1);

    // Later frames from the same worker must be clean: the armed fault is
    // one-shot and must not inject duplicate completions again.
    let seq3 = client.begin_frame(3).expect("begin 3");
    client.wait_callback(seq3, T).expect("callback 3");
    client.wait_released(seq3 + 1, T).expect("release 3");
    sess.wait_output(e0 + 1, 3, T);
    let seq4 = client.begin_frame(4).expect("begin 4");
    client.wait_callback(seq4, T).expect("callback 4");
    client.wait_released(seq4 + 1, T).expect("release 4");
    sess.wait_output(e0 + 1, 4, T);

    let st = sess.status();
    assert_eq!(
        st["duplicates_ignored"],
        dup_before.to_string(),
        "one-shot completion fault repeated on later frames: {st:?}"
    );
    assert_eq!(st["stale_rejected"], "0");
    assert_eq!(st["in_flight"], "0");
    assert_eq!(st["pending_callbacks"], "0");
    assert_eq!(client.callback_count(seq2), 1);
    assert_eq!(client.callback_count(seq3), 1);
    assert_eq!(client.callback_count(seq4), 1);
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

#[test]
fn explicit_stacking_order_survives_reverse_commits_and_worker_recovery() {
    for transport in ["copy", "arena"] {
        let mut sess = launch_transport(transport);
        sess.wait_epoch_running(1, T);
        let mut bottom = FixtureClient::connect(&sess.socket_path).expect("bottom connect");
        let mut top = FixtureClient::connect(&sess.socket_path).expect("top connect");
        // Commit the top (higher SurfaceKey) layer first, then the lower one:
        // the authority's explicit stack must keep the top on top regardless
        // of commit order and after Hello restoration.
        top.commit_frame(2, T).expect("top frame 2 first");
        sess.wait_output(1, 2, T);
        bottom.commit_frame(1, T).expect("bottom frame 1 second");
        sess.wait_status(
            |s| s["in_flight"] == "0" && s["pending_callbacks"] == "0",
            T,
            "bottom commit acknowledged",
        );
        assert_eq!(
            sess.read_output().expect("output after reverse commit").1,
            expected_output(2),
            "higher-SurfaceKey layer remains on top ({transport})"
        );
        let before = sess.status();
        let full_before = before["worker_full_recomposes"].parse::<u64>().unwrap_or(0);
        let epoch0 = sess.epoch();
        sess.kill_worker(Signal::KILL);
        sess.wait_epoch_running(epoch0 + 1, T);
        sess.wait_output(epoch0 + 1, 2, T);
        let st = sess.wait_status(
            |s| s["in_flight"] == "0" && s["pending_callbacks"] == "0",
            T,
            "restored order acknowledged",
        );
        assert_eq!(
            sess.read_output().expect("restored output").1,
            expected_output(2),
            "Hello restoration preserves explicit stacking order ({transport})"
        );
        assert!(
            st["worker_full_recomposes"].parse::<u64>().unwrap_or(0) > full_before,
            "worker Hello must full recompose ({transport})"
        );
        assert_eq!(st["accepted_connections"], "2");
        assert_eq!(st["stale_rejected"], "0");
        assert_eq!(st["duplicates_ignored"], "0");
        // Bottom update under the opaque top is occluded and skipped, then
        // removing the top reveals that updated bottom layer with order intact.
        let (hdr_before, _) = sess.read_output().expect("pre-occluded output");
        bottom.commit_frame(3, T).expect("occluded bottom frame 3");
        let st = sess.wait_status(
            |s| s["in_flight"] == "0" && s["pending_callbacks"] == "0",
            T,
            "occluded bottom acknowledged",
        );
        let (hdr_after, pixels_after) = sess.read_output().expect("occluded output");
        assert_eq!(hdr_after.seq, hdr_before.seq);
        assert_eq!(pixels_after, expected_output(2));
        assert_eq!(st["stale_rejected"], "0");
        top.destroy_surface().expect("destroy top surface");
        sess.wait_output(epoch0 + 1, 3, T);
        assert_eq!(
            sess.read_output().expect("revealed output").1,
            expected_output(3)
        );
        sess.quit();
    }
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

/// Persistent (static-scene) arena snapshots must not accumulate historical
/// reader epochs across repeated worker recovery: metadata stays bounded while
/// the same slot is restored to each replacement epoch.
#[test]
fn arena_persistent_snapshot_reader_epochs_stay_bounded_across_recoveries() {
    let mut sess = SessionProc::launch_with_snapshot_transport("arena");
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("client connect");
    client.commit_frame(1, T).expect("frame 1");
    sess.wait_output(1, 1, T);
    let ids = sess.status()["active_connection_ids"].clone();

    let recoveries = 24u32;
    let mut max_entries = 0u64;
    for _ in 0..recoveries {
        let epoch = sess.epoch();
        sess.kill_worker(Signal::KILL);
        sess.wait_epoch_running(epoch + 1, T);
        sess.wait_output(epoch + 1, 1, T);
        let st = sess.status();
        let entries: u64 = st["reader_epoch_entries"]
            .parse()
            .expect("reader_epoch_entries status key");
        max_entries = max_entries.max(entries);
        assert!(
            entries <= 2,
            "reader epoch metadata grew to {entries} at epoch {}: {st:?}",
            epoch + 1
        );
        assert_eq!(st["snapshots"], "1");
        assert_eq!(st["arena_retiring_slots"], "0");
    }
    assert!(max_entries <= 2, "reader epochs bounded: max={max_entries}");
    let st = sess.status();
    assert_eq!(st["accepted_connections"], "1");
    assert_eq!(st["active_connections"], "1");
    assert_eq!(st["active_connection_ids"], ids);
    assert_eq!(st["stale_rejected"], "0");
    assert_eq!(st["duplicates_ignored"], "0");
    assert_eq!(st["ipc_fds_passed"], "0");
    assert_eq!(st["epoch"], (1 + recoveries).to_string());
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

/// Adversarial multi-client arena slot reuse: acknowledging a publication does
/// not prove the worker stopped reading that slot. The worker retains top
/// layer A (frame 2) while composing c1's frame 3; replacing A with B releases
/// A's snapshot, but its slot must stay quarantined until the worker
/// acknowledges the superseding Present B, not merely because Hello/A was
/// acked.
///
/// Deterministic interleaving (5-slot arena, A is c2's frame 2 at offset 0):
/// 1. c2 (top layer) commits frame 2 -> offset 0 = A, then c1 commits frame 1
///    -> offset 1. Both Present acks finish; output is frame 2.
/// 2. Replace the worker with one armed with `after_import_pause`; its
///    restoration Hello restores {c2: A(0), c1: frame1(1)} and is acknowledged.
/// 3. c1 commits frame 3 -> offset 2, releasing and quarantining frame 1's
///    slot. The worker imports c1's frame 3 (retaining A at offset 0) and
///    pauses at `after_import_pause` BEFORE composing with the retained A.
/// 4. While paused: c2 commits replacement B frame 4 -> offset 3 (releases and
///    quarantines A) and c1 commits frame 5 -> offset 4 (frame 3's snapshot
///    stays live because its Present is unacknowledged; all five slots stay
///    occupied, retiring_slots=2, free=8192). Under the old publication-ack
///    rule A would be freed immediately on B's commit and reused by frame 5,
///    corrupting the retained layer (retiring_slots=0, free=163840). The
///    published output is still frame 2 (Hello's render).
/// 5. Release the pause: the worker composes frame 3 from the intact A slot
///    (top pixels frame 2), then applies B and frame 5. Final output is frame 4
///    (B top); destroying c2 leaves c1's frame 5 intact.
#[test]
fn arena_adversarial_multi_client_slot_reuse_waits_for_superseding_ack() {
    let budget = 395_000u64; // page-rounded 397,312 = 5 fixture slots (77,824 each)
    let slot_bytes = 77_824u64;
    let mut sess = SessionProc::launch_arena_with_budget(3000, 2000, budget);
    sess.wait_epoch_running(1, T);
    let mut c1 = FixtureClient::connect(&sess.socket_path).expect("client 1");
    let mut c2 = FixtureClient::connect(&sess.socket_path).expect("client 2");
    let st = sess.status();
    assert_eq!(st["arena_bytes"], "397312");
    assert_eq!(st["arena_free_bytes"], "397312");
    assert_eq!(st["accepted_connections"], "2");
    let ids = st["active_connection_ids"].clone();

    // c2 is the top layer (higher connection id). Commit it first so A uses
    // offset 0, then commit c1's lower layer.
    c2.commit_frame(2, T).expect("c2 frame 2");
    sess.wait_output(1, 2, T);
    c1.commit_frame(1, T).expect("c1 frame 1");
    sess.wait_output(1, 2, T);
    let st = sess.status();
    assert_eq!(st["arena_retiring_slots"], "0");
    assert_eq!(
        st["arena_free_bytes"],
        (397_312u64 - 2 * slot_bytes).to_string()
    );

    // Replace the worker with one that pauses after importing the next
    // Present, before composing.
    let epoch0 = sess.epoch();
    sess.arm_fault("after_import_pause");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch0 + 1, T);
    sess.wait_output(epoch0 + 1, 2, T);

    // c1 commits frame 3: authority allocates slot 2, sends Present(c1, f3),
    // and quarantines frame 1's slot because the current worker scene still
    // references it.
    let seq_c1_3 = c1.begin_frame(3).expect("c1 begin frame 3");
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "after_import_pause marker missing");
    c1.wait_released(seq_c1_3 + 1, T)
        .expect("release c1 frame 3");
    let st = sess.status();
    assert_eq!(st["arena_retiring_slots"], "1");

    // While the worker is paused (holding A in its imported layer map),
    // replace top A with B and commit another bottom frame.
    let seq_c2_4 = c2.begin_frame(4).expect("c2 begin B frame 4");
    c2.wait_released(seq_c2_4 + 1, T)
        .expect("release c2 frame 4");
    let seq_c1_5 = c1.begin_frame(5).expect("c1 begin frame 5");
    c1.wait_released(seq_c1_5 + 1, T)
        .expect("release c1 frame 5");

    // Published output is still the restored frame 2 (the worker paused before
    // composing frame 3), and no slot may have been recycled while paused.
    let (hdr, pixels) = sess.read_output().expect("paused output readable");
    assert_eq!(hdr.epoch, epoch0 + 1);
    assert_eq!(pixels, expected_output(2), "paused output corrupted");
    let st = sess.status();
    assert_eq!(
        st["arena_retiring_slots"], "2",
        "released slots must stay quarantined until superseding ack: {st:?}"
    );
    assert_eq!(
        st["arena_free_bytes"], "8192",
        "all five slots must stay occupied (no reuse of retained slot): {st:?}"
    );
    // Frame 3's snapshot is still held by its unacknowledged in-flight Present.
    assert_eq!(st["snapshots"], "3");
    assert_eq!(st["ipc_fds_passed"], "0");

    // Let the worker finish frame 3 with the intact A slot, then apply B and
    // frame 5.
    release_from_marker(&marker);
    c1.wait_callback(seq_c1_3, T).expect("c1 frame 3 callback");
    c2.wait_callback(seq_c2_4, T).expect("c2 frame 4 callback");
    c1.wait_callback(seq_c1_5, T).expect("c1 frame 5 callback");
    sess.wait_output(epoch0 + 1, 4, T);
    let st = sess.status();
    assert_eq!(st["arena_retiring_slots"], "0");
    assert_eq!(
        st["arena_free_bytes"],
        (397_312u64 - 2 * slot_bytes).to_string()
    );
    assert_eq!(st["snapshots"], "2");
    assert_eq!(st["in_flight"], "0");
    assert_eq!(st["pending_callbacks"], "0");

    // Destroy top client c2's surface: the remaining c1 frame 5 must still be
    // intact in its arena slot.
    c2.destroy_surface().expect("destroy c2 surface");
    sess.wait_output(epoch0 + 1, 5, T);
    sess.wait_status(
        |s| {
            s["snapshots"] == "1" && s["arena_retiring_slots"] == "0" && s["pending_removes"] == "0"
        },
        T,
        "removal acknowledged and arena slot reclaimed",
    );
    let st = sess.status();
    assert_eq!(st["snapshots"], "1");
    assert_eq!(st["arena_retiring_slots"], "0");
    assert_eq!(
        st["arena_free_bytes"],
        (397_312u64 - slot_bytes).to_string()
    );
    assert_eq!(st["accepted_connections"], "2");
    assert_eq!(st["active_connections"], "2");
    assert_eq!(st["active_connection_ids"], ids);
    assert_eq!(st["duplicates_ignored"], "0");
    assert_eq!(st["stale_rejected"], "0");
    assert_eq!(st["in_flight"], "0");
    assert_eq!(st["pending_callbacks"], "0");
    sess.quit();
}

/// Resumed retired worker after slots would otherwise be recycled / cross-epoch
/// reader test: a superseded worker that is still alive (stalled, retired alive
/// by the progress deadline) continues to pin every slot that was published to
/// its epoch, even after the new epoch overwrote `sent` with its own Hello ack
/// and even after the new epoch acknowledged a replacement Present.
#[test]
fn arena_retired_worker_pins_slots_across_epochs_until_reaped() {
    let budget = 320_000u64; // page-rounded 323,584 = 4 fixture slots (77,824 each)
    let slot_bytes = 77_824u64;
    let arena_bytes = 323_584u64;
    // Small stall deadline retires the paused restore worker alive; a modest
    // retire grace keeps it alive across the pressure commits below.
    let mut sess = SessionProc::launch_arena_with_budget(150, 1500, budget);
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("client connect");
    client.commit_frame(1, T).expect("frame 1");
    sess.wait_output(1, 1, T);
    let st = sess.status();
    let ids = st["active_connection_ids"].clone();
    assert_eq!(st["arena_bytes"], arena_bytes.to_string());

    // Epoch 2 restores S1 but pauses in Hello completion while holding S1 in
    // its layer map.
    let epoch0 = sess.epoch();
    sess.arm_fault("restore_pause");
    sess.kill_worker(Signal::KILL);
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "restore_pause marker missing");

    // The stall deadline retires epoch 2 alive and starts epoch 3, which
    // restores and acknowledges S1 and becomes Running while epoch 2 lives.
    let epoch3 = epoch0 + 2;
    sess.wait_epoch_running(epoch3, T);
    sess.wait_output(epoch3, 1, T);
    let st = sess.status();
    assert_eq!(st["retired_workers"], "1", "epoch 2 must be retired alive");
    assert_eq!(st["epoch"], epoch3.to_string());

    // Commit frame 2, replacing S1. Epoch 3 no longer references S1 after the
    // Present ack, but retired epoch 2 still holds S1's slot, so it stays
    // quarantined. The old rule overwrote `sent` with epoch 3's Hello ack and
    // freed S1 immediately.
    client.commit_frame(2, T).expect("frame 2");
    sess.wait_output(epoch3, 2, T);
    let st = sess.status();
    assert_eq!(
        st["retired_workers"], "1",
        "retired worker reaped too early"
    );
    assert!(
        st["arena_retiring_slots"].parse::<u64>().unwrap() >= 1,
        "S1 slot must remain quarantined while retired epoch 2 lives: {st:?}"
    );

    // Pressure slot reuse while the retired worker is alive; only S1's slot
    // stays pinned (newer snapshots were never published to epoch 2).
    for frame in 3..=4u32 {
        client.commit_frame(frame, T).expect("pressure frame");
        sess.wait_output(epoch3, frame, T);
        let st = sess.status();
        assert_eq!(
            st["retired_workers"], "1",
            "retired worker reaped too early"
        );
        assert_eq!(st["arena_retiring_slots"], "1");
        assert_eq!(st["snapshots"], "1");
    }
    let st = sess.status();
    assert!(st["arena_allocations"].parse::<u64>().unwrap() >= 4);
    assert_eq!(st["arena_retiring_slots"], "1");
    let free_quarantined = st["arena_free_bytes"].parse::<u64>().expect("free bytes");
    assert_eq!(
        free_quarantined,
        arena_bytes - 2 * slot_bytes,
        "one live + one quarantined slot must be occupied"
    );

    // Let retired epoch 2 resume: it reports a stale completion that must be
    // rejected without affecting the current epoch's output or connection.
    let stale_before = sess.val_u64("stale_rejected");
    release_from_marker(&marker);
    sess.wait_status(
        |s| s["stale_rejected"].parse::<u64>().unwrap_or(0) > stale_before,
        T,
        "stale completion from retired epoch 2 rejected",
    );
    let epoch3_pid = sess.worker_pid();
    assert!(epoch3_pid > 0);
    let expected4 = expected_output(4);
    for _ in 0..50 {
        let (hdr, pixels) = sess.read_output().expect("published output readable");
        assert_eq!(hdr.epoch, epoch3);
        assert_eq!(hdr.pid, epoch3_pid);
        assert_eq!(pixels, expected4);
        std::thread::sleep(Duration::from_millis(1));
    }
    let st = sess.status();
    assert_eq!(st["accepted_connections"], "1");
    assert_eq!(st["active_connection_ids"], ids);
    assert_eq!(st["worker_pid"], epoch3_pid.to_string());

    // Retired worker grace expires: S1's slot is reclaimed and free space
    // recovers with no quarantined slots left.
    let st = sess.wait_status(
        |s| s["retired_workers"] == "0" && s["arena_retiring_slots"] == "0",
        T,
        "retired worker reaped and S1 slot reclaimed",
    );
    assert_eq!(st["snapshots"], "1");
    let free_reclaimed = st["arena_free_bytes"].parse::<u64>().expect("free bytes");
    assert_eq!(free_reclaimed, arena_bytes - slot_bytes);
    assert!(free_reclaimed >= free_quarantined + slot_bytes);

    // Subsequent commits work over the same connection and stay bounded.
    client.commit_frame(5, T).expect("frame 5 after reaping");
    sess.wait_output(epoch3, 5, T);
    let st = sess.status();
    assert_eq!(st["accepted_connections"], "1");
    assert_eq!(st["active_connection_ids"], ids);
    assert_eq!(st["snapshots"], "1");
    assert_eq!(st["arena_retiring_slots"], "0");
    assert_eq!(st["in_flight"], "0");
    assert_eq!(st["pending_callbacks"], "0");
    assert_eq!(st["duplicates_ignored"], "0");
    assert!(st["stale_rejected"].parse::<u64>().unwrap() >= 1);
    sess.quit();
}
