#![cfg(feature = "accelerated-gl")]
//! M2 step (a) software-GL presentation worker contract court.
//!
//! Scope: feature-gated nested/software-GL (Mesa llvmpipe, surfaceless EGL)
//! experiment. It validates the authority/worker process split, sealed-SHM
//! snapshot import as GL textures, offscreen composition/readback, the
//! existing double-buffered output contract and seeded worker recovery.
//! It is NOT hardware acceleration, performs no DRM/KMS scanout and does not
//! advertise recovery classes R2/R3.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::{
    expected_empty_output, expected_output, fixture_pixels, FixtureClient, SessionProc,
    FIXTURE_HEIGHT, FIXTURE_WIDTH,
};
use pikes::backend::gles_worker::GlesCompositor;
use pikes::backend::software::{compose_views_into, LayerView, BACKGROUND};
use pikes::core::{ConnectionId, PixelFormat, SurfaceKey, OUTPUT_HEIGHT, OUTPUT_WIDTH};
use pikes::ipc::LayerMeta;
use pikes::output::{
    create_output_file, read_frame, write_frame, OutputHeader, OUTPUT_FORMAT_XRGB8888,
    OUTPUT_VERSION,
};
use rustix::process::{kill_process, Pid, Signal};

const T: Duration = Duration::from_secs(20);
const FRAME_SNAPSHOT_BYTES: u64 = (FIXTURE_WIDTH * FIXTURE_HEIGHT * 4) as u64;

fn proc_fd_count(pid: u32) -> usize {
    if pid == 0 {
        return 0;
    }
    fs::read_dir(format!("/proc/{pid}/fd"))
        .map(|rd| rd.count())
        .unwrap_or(0)
}

fn proc_rss_kib(pid: u32) -> u64 {
    if pid == 0 {
        return 0;
    }
    let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            return rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
        }
    }
    0
}

fn process_cpu_ns() -> u64 {
    let ts = rustix::time::clock_gettime(rustix::time::ClockId::ProcessCPUTime);
    (ts.tv_sec as u64)
        .saturating_mul(1_000_000_000)
        .saturating_add(ts.tv_nsec as u64)
}

fn proc_schedstat_ns(pid: u32) -> Option<u64> {
    if pid == 0 {
        return None;
    }
    let entries = fs::read_dir(format!("/proc/{pid}/task")).ok()?;
    let mut total = 0u64;
    let mut seen = 0usize;
    for entry in entries.flatten() {
        let path = entry.path().join("schedstat");
        if let Ok(text) = fs::read_to_string(path) {
            if let Some(first) = text.split_whitespace().next() {
                if let Ok(ns) = first.parse::<u64>() {
                    total = total.saturating_add(ns);
                    seen += 1;
                }
            }
        }
    }
    (seen > 0).then_some(total)
}

fn kill_worker_pid(pid: u32) {
    assert!(pid > 0, "worker pid before kill");
    let pid = Pid::from_raw(pid as i32).expect("valid worker pid");
    kill_process(pid, Signal::KILL).expect("SIGKILL worker");
}

fn release_marker(marker: &Path) {
    let mut release = marker.as_os_str().to_os_string();
    release.push(".release");
    fs::write(PathBuf::from(release), b"go\n").expect("write fault release");
}

fn commit_and_verify(
    sess: &SessionProc,
    client: &mut FixtureClient,
    frame: u32,
    epoch: u64,
    committed_frames: &mut u64,
) {
    let seq = client
        .begin_frame(frame)
        .unwrap_or_else(|e| panic!("begin frame {frame}: {e}"));
    *committed_frames += 1;
    client
        .wait_callback(seq, T)
        .unwrap_or_else(|e| panic!("callback {seq} for frame {frame}: {e}"));
    assert_eq!(
        client.callback_count(seq),
        1,
        "frame callback {seq} must complete exactly once"
    );
    client
        .wait_released(seq + 1, T)
        .unwrap_or_else(|e| panic!("release {seq} for frame {frame}: {e}"));
    let (hdr, pixels) = sess.wait_output(epoch, frame, T);
    assert_eq!(hdr.epoch, epoch, "output epoch");
    assert_eq!(
        hdr.pid,
        sess.worker_pid(),
        "output pid must be the current worker"
    );
    let expected = expected_output(frame);
    assert_eq!(pixels, expected, "frame {frame} pixel oracle");
}

#[test]
fn gl_worker_real_client_pixel_oracle_and_two_processes() {
    println!(
        "gl: backend=software-GL(llvmpipe/surfaceless EGL) scope=nested contract experiment; no hardware scanout; R2/R3 NOT advertised"
    );
    let mut sess = SessionProc::launch_gl(2000, 3000, None);
    let status = sess.wait_epoch_running(1, T);
    assert_eq!(status["worker_presenter"], "accelerated");
    assert_eq!(status["snapshot_bytes_copied"], "0");
    let worker_pid: u32 = status["worker_pid"].parse().expect("worker pid");
    assert!(worker_pid > 0, "worker pid");
    assert_ne!(
        worker_pid, sess.pid,
        "authority and worker must be two distinct processes"
    );
    assert!(
        Path::new(&format!("/proc/{worker_pid}")).exists(),
        "worker process must exist independently"
    );

    // Initial empty scene is published as the exact background frame.
    let (initial_hdr, initial_pixels) =
        sess.wait_output_raw(1, &expected_empty_output(), T, "initial background");
    assert_eq!(initial_hdr.pid, worker_pid);
    assert_ne!(initial_hdr.pid, sess.pid);
    assert!(
        initial_pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|px| *px == BACKGROUND),
        "empty output must be the XRGB background"
    );

    let mut client = FixtureClient::connect(&sess.socket_path).expect("fixture client connect");
    let ids = sess.status()["active_connection_ids"].clone();
    let mut committed_frames = 0u64;

    for frame in 1..=3u32 {
        let seq = client.begin_frame(frame).expect("begin frame");
        committed_frames += 1;
        client.wait_callback(seq, T).expect("frame callback");
        client.wait_released(seq + 1, T).expect("buffer release");
        assert_eq!(client.callback_count(seq), 1, "callback exactly once");

        let (hdr, pixels) = sess.wait_output(1, frame, T);
        assert_eq!(hdr.epoch, 1);
        let current_pid = sess.worker_pid();
        assert_eq!(hdr.pid, current_pid, "output publisher pid");
        assert_ne!(hdr.pid, sess.pid, "worker pid != authority pid");
        assert_eq!(pixels, expected_output(frame), "independent oracle frame");

        // Cross-check against the software compose_views_into reference.
        let src = fixture_pixels(frame, FIXTURE_WIDTH, FIXTURE_HEIGHT);
        let meta = LayerMeta {
            surface: SurfaceKey {
                connection: ConnectionId(1),
                surface: 1,
            },
            snapshot: pikes::core::SnapshotId(1),
            generation: frame as u64,
            width: FIXTURE_WIDTH,
            height: FIXTURE_HEIGHT,
            x: 0,
            y: 0,
            tile_width: FIXTURE_WIDTH,
            tile_height: FIXTURE_HEIGHT,
            format: PixelFormat::Xrgb8888,
            stack: 0,
            border: pikes::core::BorderStyle::default(),
            src_x: 0,
            src_y: 0,
            src_width: 0,
            src_height: 0,
            clip: pikes::core::ClipRect::NONE,
            dim: 0,
            opacity: 1000,
        };
        let mut reference = vec![0u8; (OUTPUT_WIDTH * OUTPUT_HEIGHT * 4) as usize];
        assert!(compose_views_into(
            &mut reference,
            OUTPUT_WIDTH,
            OUTPUT_HEIGHT,
            &[LayerView { meta, pixels: &src }]
        ));
        assert_eq!(pixels, reference, "software reference parity");
        assert!(
            pixels.as_chunks::<4>().0.iter().all(|px| px[3] == 0xFF),
            "XRGB output alpha byte must be 0xFF"
        );

        // Authority snapshot-copy contract: exactly one 160x120 XRGB snapshot
        // per committed frame, no extra full-frame copy.
        let st = sess.status();
        assert_eq!(
            st["snapshot_bytes_copied"],
            (committed_frames * FRAME_SNAPSHOT_BYTES).to_string(),
            "authority snapshot copy volume"
        );
        assert_eq!(
            st["snapshots_created"],
            committed_frames.to_string(),
            "snapshot count"
        );
        assert_eq!(st["accepted_connections"], "1");
        assert_eq!(st["active_connection_ids"], ids);
        assert_eq!(st["stale_rejected"], "0");
        assert_eq!(st["duplicates_ignored"], "0");
    }
    sess.quit();
}

#[test]
fn gl_worker_second_client_progress_and_disconnect_during_recovery() {
    let mut sess = SessionProc::launch_gl(3000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut c1 = FixtureClient::connect(&sess.socket_path).expect("client 1");
    let mut c2 = FixtureClient::connect(&sess.socket_path).expect("client 2");
    c1.commit_frame(1, T).expect("c1 frame 1");
    sess.wait_output(1, 1, T);
    c2.commit_frame(2, T).expect("c2 frame 2");
    sess.wait_output(1, 2, T);
    let initial = sess.status();
    assert_eq!(initial["accepted_connections"], "2");
    assert_eq!(initial["active_connections"], "2");
    assert_eq!(initial["snapshot_bytes_copied"], "153600");

    let epoch0 = sess.epoch();
    sess.arm_fault("before_ready_pause");
    sess.kill_worker(Signal::KILL);
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "replacement paused before ready");
    sess.wait_status(
        |s| {
            s.get("phase") == Some(&"recovering".to_string())
                && s.get("epoch") == Some(&(epoch0 + 1).to_string())
                && s.get("worker_pid")
                    .and_then(|p| p.parse::<u32>().ok())
                    .unwrap_or(0)
                    > 0
        },
        T,
        "replacement paused before Ready",
    );

    // Disconnect client 1 during recovery; client 2 must survive and progress.
    drop(c1);
    sess.wait_status(
        |s| s.get("active_connections") == Some(&"1".to_string()),
        T,
        "client 1 disconnect noticed",
    );
    release_marker(&marker);
    sess.wait_epoch_running(epoch0 + 1, T);
    sess.wait_output(epoch0 + 1, 2, T);

    // Restored scene is client 2's frame 2 only; no new snapshot was copied.
    let st = sess.status();
    assert_eq!(st["accepted_connections"], "2");
    assert_eq!(st["active_connections"], "1");
    assert_eq!(st["snapshot_bytes_copied"], "153600");
    assert_eq!(st["active_connection_ids"], "2");

    c2.commit_frame(3, T).expect("c2 frame 3 after recovery");
    sess.wait_output(epoch0 + 1, 3, T);
    client_connectivity_check(&sess, &c2, epoch0 + 1, 3);
    sess.quit();
}

fn client_connectivity_check(sess: &SessionProc, client: &FixtureClient, epoch: u64, frame: u32) {
    let (hdr, pixels) = sess.wait_output(epoch, frame, T);
    assert_eq!(hdr.epoch, epoch);
    assert_eq!(pixels, expected_output(frame));
    assert_eq!(sess.status()["snapshot_bytes_copied"], "230400");
    let _ = client;
}

fn apply_fixture_region(expected: &mut [u8], frame: u32, region: (u32, u32, u32, u32)) {
    let (x, y, w, h) = region;
    let pattern = fixture_pixels(frame, FIXTURE_WIDTH, FIXTURE_HEIGHT);
    for oy in y..y + h {
        for ox in x..x + w {
            let si = ((oy * FIXTURE_WIDTH + ox) * 4) as usize;
            let di = ((oy * OUTPUT_WIDTH + ox) * 4) as usize;
            expected[di..di + 4].copy_from_slice(&pattern[si..si + 4]);
        }
    }
}

const GL_PARTIAL_REGION: (u32, u32, u32, u32) = (40, 30, 20, 15);
const GL_PARTIAL_PIXEL_BYTES: u64 = 20 * 15 * 4;
const GL_PARTIAL_WRITE_BYTES: u64 = GL_PARTIAL_PIXEL_BYTES + 64;
const GL_FULL_PIXEL_BYTES: u64 = (OUTPUT_WIDTH * OUTPUT_HEIGHT * 4) as u64;
const GL_FULL_WRITE_BYTES: u64 = GL_FULL_PIXEL_BYTES + 64;

#[test]
fn gl_worker_partial_updates_publish_damage_and_alternate_slots() {
    println!(
        "gl-partial: backend=software-GL(llvmpipe/surfaceless EGL) scope=nested contract experiment; no hardware scanout; R2/R3 NOT advertised"
    );
    let mut sess = SessionProc::launch_gl(2000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("fixture client");
    let mut expected = expected_output(1);
    let mut committed = 0u64;
    let seq = client.begin_frame(1).expect("frame 1");
    committed += 1;
    client.wait_callback(seq, T).expect("callback 1");
    client.wait_released(seq + 1, T).expect("release 1");
    sess.wait_output_raw(1, &expected, T, "initial frame");
    sess.wait_status(
        |s| {
            s.get("worker_last_output_slots_valid") == Some(&"2".to_string())
                && s.get("worker_output_full_writes")
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0)
                    >= 2
        },
        T,
        "initial full slot population",
    );

    // Warm-up partial update settles both slots' catch-up damage for this
    // region; the pre-warmup slot still carries the first layer-rect damage.
    apply_fixture_region(&mut expected, 2, GL_PARTIAL_REGION);
    let seq = client
        .begin_frame_region(2, GL_PARTIAL_REGION)
        .expect("warmup partial frame");
    committed += 1;
    client.wait_callback(seq, T).expect("warmup callback");
    client.wait_released(seq + 1, T).expect("warmup release");
    sess.wait_output_raw(1, &expected, T, "warmup partial frame");
    let before = sess.wait_status(
        |s| {
            s.get("worker_last_composed_pixels") == Some(&"300".to_string())
                && s.get("worker_output_partial_writes")
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0)
                    >= 1
        },
        T,
        "warmup partial telemetry",
    );
    let before_pixel = before["worker_output_pixel_bytes"].parse::<u64>().unwrap();
    let before_write = before["worker_output_write_bytes"].parse::<u64>().unwrap();
    let before_partial = before["worker_output_partial_writes"]
        .parse::<u64>()
        .unwrap();
    let before_full = before["worker_output_full_writes"].parse::<u64>().unwrap();
    let before_damage = before["worker_damage_recomposes"].parse::<u64>().unwrap();

    // Five steady same-region partial updates at (40,30) 20x15.
    for i in 0..5u32 {
        let frame = 3 + i;
        apply_fixture_region(&mut expected, frame, GL_PARTIAL_REGION);
        let seq = client
            .begin_frame_region(frame, GL_PARTIAL_REGION)
            .expect("begin partial frame");
        committed += 1;
        client
            .wait_callback(seq, T)
            .unwrap_or_else(|e| panic!("callback partial {frame}: {e}"));
        client
            .wait_released(seq + 1, T)
            .unwrap_or_else(|e| panic!("release partial {frame}: {e}"));
        sess.wait_output_raw(1, &expected, T, &format!("partial frame {frame}"));
        let count = u64::from(i + 1);
        let st = sess.wait_status(
            |s| {
                let pixel = s["worker_output_pixel_bytes"].parse::<u64>().unwrap_or(0);
                let write = s["worker_output_write_bytes"].parse::<u64>().unwrap_or(0);
                let partial = s["worker_output_partial_writes"]
                    .parse::<u64>()
                    .unwrap_or(0);
                let full = s["worker_output_full_writes"].parse::<u64>().unwrap_or(0);
                pixel == before_pixel + count * GL_PARTIAL_PIXEL_BYTES
                    && write == before_write + count * GL_PARTIAL_WRITE_BYTES
                    && partial == before_partial + count
                    && full == before_full
            },
            T,
            &format!("partial telemetry update {i}"),
        );
        assert_eq!(st["worker_last_output_pixel_bytes"], "1200");
        assert_eq!(st["worker_last_output_write_bytes"], "1264");
        assert_eq!(st["worker_last_output_slots_valid"], "2");
        assert_eq!(st["worker_last_composed_pixels"], "300");
        assert_eq!(
            st["worker_damage_recomposes"],
            (before_damage + count).to_string()
        );
    }

    // Byte-exact read_frame after alternating-slot publications.
    let (hdr, pixels) = sess.read_output().expect("published output");
    assert_eq!(hdr.epoch, 1);
    assert_eq!(pixels, expected);
    let st = sess.status();
    assert_eq!(st["accepted_connections"], "1");
    assert_eq!(
        st["snapshot_bytes_copied"],
        (committed * FRAME_SNAPSHOT_BYTES).to_string()
    );
    let final_pixel = st["worker_output_pixel_bytes"].parse::<u64>().unwrap();
    let final_write = st["worker_output_write_bytes"].parse::<u64>().unwrap();
    let final_partial = st["worker_output_partial_writes"].parse::<u64>().unwrap();
    println!(
        "gl-partial: region=20x15 at (40,30) partial_pixel_bytes={GL_PARTIAL_PIXEL_BYTES} partial_write_bytes={GL_PARTIAL_WRITE_BYTES} full_pixel_bytes={GL_FULL_PIXEL_BYTES} full_write_bytes={GL_FULL_WRITE_BYTES} steady_partial_writes_delta={} full_writes_delta={} publication_full_to_steady_ratio={:.2}x total_pixel_bytes={final_pixel} total_write_bytes={final_write} total_partial_writes={final_partial} slots_valid={} hardware=false",
        final_partial - before_partial,
        st["worker_output_full_writes"].parse::<u64>().unwrap() - before_full,
        GL_FULL_WRITE_BYTES as f64 / GL_PARTIAL_WRITE_BYTES as f64,
        st["worker_last_output_slots_valid"]
    );
    sess.quit();
}

#[test]
fn gl_worker_recovery_recomposes_full_slots_then_resumes_partial() {
    let mut sess = SessionProc::launch_gl(2000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("fixture client");
    let mut expected = expected_output(1);
    let seq = client.begin_frame(1).expect("frame 1");
    client.wait_callback(seq, T).expect("callback 1");
    client.wait_released(seq + 1, T).expect("release 1");
    sess.wait_output_raw(1, &expected, T, "initial frame");
    sess.wait_status(
        |s| s.get("worker_last_output_slots_valid") == Some(&"2".to_string()),
        T,
        "two valid slots before partial",
    );

    // Warm-up partial update, then one steady partial update before the kill.
    for frame in 2..=3u32 {
        apply_fixture_region(&mut expected, frame, GL_PARTIAL_REGION);
        let seq = client
            .begin_frame_region(frame, GL_PARTIAL_REGION)
            .unwrap_or_else(|e| panic!("partial {frame}: {e}"));
        client
            .wait_callback(seq, T)
            .unwrap_or_else(|e| panic!("callback {frame}: {e}"));
        client
            .wait_released(seq + 1, T)
            .unwrap_or_else(|e| panic!("release {frame}: {e}"));
        sess.wait_output_raw(1, &expected, T, &format!("partial {frame}"));
    }
    let before = sess.wait_status(
        |s| s.get("worker_last_output_pixel_bytes") == Some(&"1200".to_string()),
        T,
        "steady partial before kill",
    );
    let full_before = before["worker_output_full_writes"].parse::<u64>().unwrap();
    let partial_before = before["worker_output_partial_writes"]
        .parse::<u64>()
        .unwrap();

    // Kill the worker: replacement Hello restores the full frame from the
    // authority's sealed snapshot and writes a full slot.
    let epoch0 = sess.epoch();
    sess.kill_worker(Signal::KILL);
    let epoch1 = epoch0 + 1;
    sess.wait_epoch_running(epoch1, T);
    sess.wait_output_raw(epoch1, &expected, T, "restored frame");
    let restored = sess.wait_status(
        |s| {
            s["worker_output_full_writes"].parse::<u64>().unwrap_or(0) > full_before
                && s.get("worker_last_output_slots_valid") == Some(&"1".to_string())
        },
        T,
        "restoration full slot write",
    );
    assert_eq!(
        restored["worker_output_full_writes"]
            .parse::<u64>()
            .unwrap(),
        full_before + 1
    );
    assert_eq!(
        restored["worker_output_partial_writes"]
            .parse::<u64>()
            .unwrap(),
        partial_before
    );

    // First post-recovery publish targets the other invalid slot: full write,
    // then the next same-region update is partial again.
    apply_fixture_region(&mut expected, 4, GL_PARTIAL_REGION);
    let seq = client
        .begin_frame_region(4, GL_PARTIAL_REGION)
        .expect("partial 4 after recovery");
    client.wait_callback(seq, T).expect("callback 4");
    client.wait_released(seq + 1, T).expect("release 4");
    sess.wait_output_raw(epoch1, &expected, T, "post recovery full");
    let after_full = sess.wait_status(
        |s| {
            s["worker_output_full_writes"].parse::<u64>().unwrap_or(0) == full_before + 2
                && s.get("worker_last_output_slots_valid") == Some(&"2".to_string())
        },
        T,
        "post recovery second full slot",
    );
    assert_eq!(
        after_full["worker_output_partial_writes"]
            .parse::<u64>()
            .unwrap(),
        partial_before
    );
    assert_eq!(
        after_full["worker_last_output_pixel_bytes"],
        GL_FULL_PIXEL_BYTES.to_string()
    );

    apply_fixture_region(&mut expected, 5, GL_PARTIAL_REGION);
    let seq = client
        .begin_frame_region(5, GL_PARTIAL_REGION)
        .expect("partial 5 after recovery");
    client.wait_callback(seq, T).expect("callback 5");
    client.wait_released(seq + 1, T).expect("release 5");
    sess.wait_output_raw(epoch1, &expected, T, "post recovery partial");
    let after_partial = sess.wait_status(
        |s| {
            s["worker_output_partial_writes"]
                .parse::<u64>()
                .unwrap_or(0)
                == partial_before + 1
        },
        T,
        "post recovery partial write",
    );
    assert_eq!(
        after_partial["worker_last_output_pixel_bytes"],
        GL_PARTIAL_PIXEL_BYTES.to_string()
    );
    assert_eq!(
        after_partial["worker_last_output_write_bytes"],
        GL_PARTIAL_WRITE_BYTES.to_string()
    );
    assert_eq!(after_partial["worker_last_output_slots_valid"], "2");
    let (hdr, pixels) = sess.read_output().expect("published output");
    assert_eq!(hdr.epoch, epoch1);
    assert_eq!(pixels, expected);
    assert_eq!(after_partial["accepted_connections"], "1");
    assert_eq!(after_partial["active_connections"], "1");
    sess.quit();
}

#[test]
fn gl_worker_completion_fault_semantics_and_one_shot() {
    let mut sess = SessionProc::launch_gl(1500, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("client");
    let mut committed = 0u64;
    commit_and_verify(&sess, &mut client, 1, 1, &mut committed);

    // 1. Duplicate completion from the current worker.
    let e0 = sess.epoch();
    sess.arm_fault("before_completion_duplicate");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(e0 + 1, T);
    let seq2 = client.begin_frame(2).expect("begin 2");
    committed += 1;
    let marker = sess.wait_fault_marker(T);
    release_marker(&marker);
    client.wait_callback(seq2, T).expect("callback 2");
    client.pump(Duration::from_millis(50)).expect("pump");
    sess.wait_output(e0 + 1, 2, T);
    let st = sess.status();
    assert!(
        st["duplicates_ignored"].parse::<u64>().unwrap_or(0) >= 1,
        "duplicate completion not observed: {st:?}"
    );
    assert_eq!(client.callback_count(seq2), 1);
    assert_eq!(
        st["snapshot_bytes_copied"],
        (committed * FRAME_SNAPSHOT_BYTES).to_string()
    );
    let dup_after_one_shot = st["duplicates_ignored"].clone();

    // One-shot: later frames from the same worker must not replay duplicates.
    commit_and_verify(&sess, &mut client, 3, e0 + 1, &mut committed);
    commit_and_verify(&sess, &mut client, 4, e0 + 1, &mut committed);
    let st = sess.status();
    assert_eq!(
        st["duplicates_ignored"], dup_after_one_shot,
        "one-shot completion fault repeated on later frames: {st:?}"
    );

    // 2. Wrong-epoch completion from a live worker.
    let e1 = sess.epoch();
    sess.arm_fault("before_completion_stale_epoch");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(e1 + 1, T);
    let seq5 = client.begin_frame(5).expect("begin 5");
    committed += 1;
    let marker = sess.wait_fault_marker(T);
    release_marker(&marker);
    client.wait_callback(seq5, T).expect("callback 5");
    sess.wait_output(e1 + 1, 5, T);
    let st = sess.status();
    assert!(
        st["stale_rejected"].parse::<u64>().unwrap_or(0) >= 1,
        "stale epoch completion not observed: {st:?}"
    );
    assert_eq!(client.callback_count(seq5), 1);

    // 3. Unknown sequence for the current epoch.
    let e2 = sess.epoch();
    sess.arm_fault("before_completion_stale_seq");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(e2 + 1, T);
    let seq6 = client.begin_frame(6).expect("begin 6");
    committed += 1;
    let marker = sess.wait_fault_marker(T);
    release_marker(&marker);
    client.wait_callback(seq6, T).expect("callback 6");
    sess.wait_output(e2 + 1, 6, T);
    assert_eq!(client.callback_count(seq6), 1);

    // 4. Old/superseded worker reporting completion after replacement.
    let e3 = sess.epoch();
    sess.arm_fault("before_completion_stale_exit");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(e3 + 1, T);
    let seq7 = client.begin_frame(7).expect("begin 7");
    committed += 1;
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists());
    // Do not release: the paused worker is superseded by the authority's
    // progress deadline, then the replacement restores frame 7.
    sess.wait_epoch_running(e3 + 2, T);
    sess.wait_output(e3 + 2, 7, T);
    client
        .wait_callback(seq7, T)
        .expect("callback 7 after restore");
    assert_eq!(client.callback_count(seq7), 1);
    let stale_before = sess.val_u64("stale_rejected");
    release_marker(&marker);
    sess.wait_status(
        |s| s["stale_rejected"].parse::<u64>().unwrap_or(0) > stale_before,
        T,
        "stale completion from superseded worker rejected",
    );
    client.pump(Duration::from_millis(50)).expect("pump");
    assert_eq!(client.callback_count(seq7), 1);
    let (hdr, pixels) = sess.wait_output(e3 + 2, 7, T);
    assert_eq!(hdr.epoch, e3 + 2);
    assert_eq!(pixels, expected_output(7));
    assert_eq!(
        sess.status()["snapshot_bytes_copied"],
        (committed * FRAME_SNAPSHOT_BYTES).to_string()
    );

    // 5. restore_pause: replacement renders the restored Hello scene and
    // pauses before reporting completion. A commit during restoration must
    // not complete its callback until it is presented after restoration.
    let e4 = sess.epoch();
    sess.arm_fault("restore_pause");
    sess.kill_worker(Signal::KILL);
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "restore_pause marker");
    let paused = sess.wait_status(
        |s| {
            s.get("restoring") == Some(&"1".to_string())
                && s.get("epoch") == Some(&(e4 + 1).to_string())
                && s.get("worker_pid")
                    .and_then(|p| p.parse::<u32>().ok())
                    .unwrap_or(0)
                    > 0
        },
        T,
        "restoration paused after Hello render",
    );
    let paused_pid: u32 = paused["worker_pid"].parse().expect("paused pid");
    let (hdr, pixels) = sess.wait_output(e4 + 1, 7, T);
    assert_eq!(hdr.pid, paused_pid);
    assert_eq!(pixels, expected_output(7));

    let seq8 = client.begin_frame(8).expect("commit during restore");
    committed += 1;
    client.wait_released(seq8 + 1, T).expect("release 8");
    client
        .overwrite_backing_without_commit(66)
        .expect("overwrite released backing");
    assert_eq!(
        client.callback_count(seq8),
        0,
        "callback 8 must wait for presentation"
    );
    assert_eq!(
        sess.status()["snapshot_bytes_copied"],
        (committed * FRAME_SNAPSHOT_BYTES).to_string()
    );
    release_marker(&marker);
    sess.wait_epoch_running(e4 + 1, T);
    sess.wait_output(e4 + 1, 8, T);
    client
        .wait_callback(seq8, T)
        .expect("callback 8 after restore");
    assert_eq!(client.callback_count(seq8), 1);
    let st = sess.status();
    assert_eq!(st["accepted_connections"], "1");
    assert_eq!(st["active_connections"], "1");
    assert_eq!(
        st["snapshot_bytes_copied"],
        (committed * FRAME_SNAPSHOT_BYTES).to_string()
    );
    assert_eq!(st["pending_callbacks"], "0");
    assert_eq!(st["in_flight"], "0");

    // Final live progress over the same connection.
    let final_epoch = sess.epoch();
    commit_and_verify(&sess, &mut client, 9, final_epoch, &mut committed);
    assert_eq!(sess.status()["accepted_connections"], "1");
    sess.quit();
}

const SEED: u64 = 0x474c_7365_616d_0001;
const REQUIRED_RECOVERIES: usize = 100;
const ITERATION_BOUND: usize = REQUIRED_RECOVERIES * 2;
const WARMUP_RECOVERIES: usize = 10;

#[derive(Clone, Copy, Debug)]
enum Kind {
    IdleKill,
    RecvPause,
    AfterImportPause,
    BeforeCompletionPause,
    AfterCompletionPause,
    BeforeReadyPause,
    RestorePause,
    StartupExit,
}

impl Kind {
    const ALL: [Kind; 8] = [
        Kind::IdleKill,
        Kind::RecvPause,
        Kind::AfterImportPause,
        Kind::BeforeCompletionPause,
        Kind::AfterCompletionPause,
        Kind::BeforeReadyPause,
        Kind::RestorePause,
        Kind::StartupExit,
    ];

    fn fault(self) -> Option<&'static str> {
        match self {
            Kind::IdleKill => None,
            Kind::RecvPause => Some("recv_pause"),
            Kind::AfterImportPause => Some("after_import_pause"),
            Kind::BeforeCompletionPause => Some("before_completion_pause"),
            Kind::AfterCompletionPause => Some("after_completion_pause"),
            Kind::BeforeReadyPause => Some("before_ready_pause"),
            Kind::RestorePause => Some("restore_pause"),
            Kind::StartupExit => Some("exit_start"),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Kind::IdleKill => "idle_kill",
            Kind::RecvPause => "recv_pause",
            Kind::AfterImportPause => "after_import_pause",
            Kind::BeforeCompletionPause => "before_completion_pause",
            Kind::AfterCompletionPause => "after_completion_pause",
            Kind::BeforeReadyPause => "before_ready_pause",
            Kind::RestorePause => "restore_pause",
            Kind::StartupExit => "startup_exit",
        }
    }
}

struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

#[derive(Clone, Debug)]
struct RecoveryRecord {
    kind: &'static str,
    epoch: u64,
    detect_us: u64,
    recover_running_us: u64,
    kill_to_verified_ms: u64,
}

fn percentile(sorted: &[u64], p: u64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let rank = ((sorted.len() as u64 * p).div_ceil(100)).max(1) as usize;
    sorted[rank.min(sorted.len()) - 1]
}

fn summarize(label: &str, values: &[u64]) -> String {
    let mut v = values.to_vec();
    v.sort_unstable();
    format!(
        "{label}: n={} p50={} p95={} p99={} max={}",
        v.len(),
        percentile(&v, 50),
        percentile(&v, 95),
        percentile(&v, 99),
        v.last().copied().unwrap_or(0)
    )
}

fn verify_presented(
    sess: &SessionProc,
    epoch: u64,
    frame: u32,
    t0: Instant,
) -> (BTreeMap<String, String>, u64) {
    let (hdr, _) = sess.wait_output(epoch, frame, T);
    let verified_ms = t0.elapsed().as_millis() as u64;
    assert_eq!(hdr.epoch, epoch, "restored output header epoch");
    let st = sess.wait_epoch_running(epoch, T);
    let worker_pid: u32 = st["worker_pid"].parse().expect("worker pid");
    assert!(worker_pid > 0, "no worker pid after restore");
    assert_eq!(
        hdr.pid, worker_pid,
        "restored output pid does not match current worker"
    );
    assert_ne!(
        worker_pid, sess.pid,
        "worker must remain a distinct process from the authority"
    );
    assert_eq!(st["worker_presenter"], "accelerated");
    (st, verified_ms)
}

fn assert_recovery_invariants(
    sess: &SessionProc,
    conn_ids: &str,
    epoch: u64,
    expected_spawned: u64,
    committed_frames: u64,
) {
    let st = sess.wait_status(
        |s| {
            s.get("phase").map(|p| p == "running").unwrap_or(false)
                && s.get("epoch").and_then(|e| e.parse::<u64>().ok()) == Some(epoch)
        },
        T,
        &format!("running at epoch {epoch}"),
    );
    assert_eq!(st["accepted_connections"], "1", "connection accepted twice");
    assert_eq!(st["active_connections"], "1", "active client lost");
    assert_eq!(
        st["active_connection_ids"], conn_ids,
        "client identity changed"
    );
    assert_eq!(st["stale_rejected"], "0", "stale completion accepted");
    assert_eq!(st["duplicates_ignored"], "0", "duplicate completion");
    assert_eq!(st["in_flight"], "0", "outstanding submission after restore");
    assert_eq!(
        st["pending_callbacks"], "0",
        "pending callback after restore"
    );
    assert_eq!(st["retired_workers"], "0", "retired worker leaked");
    assert_eq!(
        st["workers_spawned"],
        expected_spawned.to_string(),
        "unexpected worker spawn count"
    );
    let snapshots: u64 = st["snapshots"].parse().unwrap_or(u64::MAX);
    assert!(snapshots <= 1, "snapshot count {snapshots} > 1");
    assert_eq!(
        st["snapshot_bytes_copied"],
        (committed_frames * FRAME_SNAPSHOT_BYTES).to_string(),
        "recovery must not add an authority full-frame copy"
    );
    assert_eq!(
        st["snapshots_created"],
        committed_frames.to_string(),
        "recovery must not create snapshots"
    );
}

#[test]
fn gl_worker_hundred_seeded_recoveries_preserve_connection_scene_and_bounds() {
    println!(
        "gl-faults: backend=software-GL(llvmpipe/surfaceless EGL) scope=nested contract experiment; no hardware scanout; R2/R3 NOT advertised"
    );
    // This court intentionally performs 101 rapid kills; raise the lab-only
    // failure-rate budget so the recovery invariants are measured without
    // triggering the default 5-in-60s fallback (the default budget is covered
    // by the presenter unit tests and fallback-court scenario 7).
    let mut sess = SessionProc::launch_gl_with_failure_budget(3000, 3000, "200:60000");
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("client connect");
    let mut frame: u32 = 1;
    let mut committed_frames: u64 = 0;
    let mut expected_spawned: u64 = 1;

    let seq = client.begin_frame(frame).expect("initial commit");
    committed_frames += 1;
    client.wait_callback(seq, T).expect("initial callback");
    client.wait_released(seq + 1, T).expect("initial release");
    sess.wait_output(1, frame, T);
    let initial = sess.status();
    assert_eq!(initial["accepted_connections"], "1");
    assert_eq!(initial["active_connections"], "1");
    assert_eq!(initial["worker_presenter"], "accelerated");
    assert_eq!(initial["snapshot_bytes_copied"], "76800");
    let conn_ids = initial["active_connection_ids"].clone();
    assert!(!conn_ids.is_empty(), "no active connection id");

    let mut rng = SplitMix64(SEED);
    let mut records: Vec<RecoveryRecord> = Vec::new();
    let mut kind_counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut trend: Vec<(usize, usize, u64, usize, u64)> = Vec::new();
    let mut iterations = 0usize;

    while records.len() < REQUIRED_RECOVERIES {
        iterations += 1;
        assert!(
            iterations <= ITERATION_BOUND,
            "recovery loop failed to converge: {} recoveries in {} iterations",
            records.len(),
            iterations
        );
        let kind = Kind::ALL[(rng.next() % Kind::ALL.len() as u64) as usize];
        let status = sess.wait_epoch_running(1, T);
        let epoch0: u64 = status["epoch"].parse().expect("epoch");
        assert_eq!(
            status["snapshot_bytes_copied"],
            (committed_frames * FRAME_SNAPSHOT_BYTES).to_string()
        );
        let (hdr0, pixels0) = sess.wait_output(epoch0, frame, T);
        assert_eq!(hdr0.pid, sess.worker_pid());
        assert_eq!(pixels0, expected_output(frame));
        assert_eq!(
            sess.status()["snapshot_bytes_copied"],
            (committed_frames * FRAME_SNAPSHOT_BYTES).to_string()
        );

        // After release, overwrite the client's backing memory without
        // committing. Every later restore must show the authority snapshot.
        let junk = (frame + 128) & 0xFF;
        assert_ne!(junk, frame);
        client
            .overwrite_backing_without_commit(junk)
            .expect("overwrite released client backing");

        match kind {
            Kind::IdleKill => {
                sess.arm_fault("none");
                let pid = sess.worker_pid();
                let t0 = Instant::now();
                kill_worker_pid(pid);
                let epoch1 = epoch0 + 1;
                let (st, verified_ms) = verify_presented(&sess, epoch1, frame, t0);
                expected_spawned += 1;
                assert_recovery_invariants(
                    &sess,
                    &conn_ids,
                    epoch1,
                    expected_spawned,
                    committed_frames,
                );
                records.push(RecoveryRecord {
                    kind: kind.label(),
                    epoch: epoch1,
                    detect_us: st["last_detect_us"].parse().unwrap_or(0),
                    recover_running_us: st["last_recover_us"].parse().unwrap_or(0),
                    kill_to_verified_ms: verified_ms,
                });
                *kind_counts.entry(kind.label()).or_default() += 1;

                frame += 1;
                commit_and_verify(&sess, &mut client, frame, epoch1, &mut committed_frames);
            }
            Kind::StartupExit => {
                // Replacement exits before Ready (startup exit fault); the
                // authority must spawn a further epoch and restore frame A.
                sess.arm_fault("exit_start");
                let pid = sess.worker_pid();
                let t0 = Instant::now();
                kill_worker_pid(pid);
                let epoch2 = epoch0 + 2;
                let (st, verified_ms) = verify_presented(&sess, epoch2, frame, t0);
                expected_spawned += 2;
                assert_recovery_invariants(
                    &sess,
                    &conn_ids,
                    epoch2,
                    expected_spawned,
                    committed_frames,
                );
                records.push(RecoveryRecord {
                    kind: kind.label(),
                    epoch: epoch2,
                    detect_us: st["last_detect_us"].parse().unwrap_or(0),
                    recover_running_us: st["last_recover_us"].parse().unwrap_or(0),
                    kill_to_verified_ms: verified_ms,
                });
                *kind_counts.entry(kind.label()).or_default() += 1;

                frame += 1;
                commit_and_verify(&sess, &mut client, frame, epoch2, &mut committed_frames);
            }
            Kind::BeforeReadyPause => {
                sess.arm_fault("before_ready_pause");
                let pid = sess.worker_pid();
                kill_worker_pid(pid);
                let epoch1 = epoch0 + 1;
                let marker = sess.wait_fault_marker(T);
                assert!(marker.exists());
                let paused = sess.wait_status(
                    |s| {
                        s.get("phase").map(|p| p == "recovering").unwrap_or(false)
                            && s.get("epoch").and_then(|e| e.parse::<u64>().ok()) == Some(epoch1)
                            && s.get("worker_pid")
                                .and_then(|p| p.parse::<u32>().ok())
                                .unwrap_or(0)
                                > 0
                    },
                    T,
                    "replacement paused before Ready",
                );
                let paused_pid: u32 = paused["worker_pid"].parse().expect("paused pid");
                let t0 = Instant::now();
                kill_worker_pid(paused_pid);
                let epoch2 = epoch1 + 1;
                let (st, verified_ms) = verify_presented(&sess, epoch2, frame, t0);
                expected_spawned += 2;
                assert_recovery_invariants(
                    &sess,
                    &conn_ids,
                    epoch2,
                    expected_spawned,
                    committed_frames,
                );
                records.push(RecoveryRecord {
                    kind: kind.label(),
                    epoch: epoch2,
                    detect_us: st["last_detect_us"].parse().unwrap_or(0),
                    recover_running_us: st["last_recover_us"].parse().unwrap_or(0),
                    kill_to_verified_ms: verified_ms,
                });
                *kind_counts.entry(kind.label()).or_default() += 1;

                frame += 1;
                commit_and_verify(&sess, &mut client, frame, epoch2, &mut committed_frames);
            }
            Kind::RestorePause => {
                sess.arm_fault("restore_pause");
                let pid = sess.worker_pid();
                kill_worker_pid(pid);
                let epoch1 = epoch0 + 1;
                let marker = sess.wait_fault_marker(T);
                assert!(marker.exists());
                let paused = sess.wait_status(
                    |s| {
                        s.get("phase").map(|p| p == "recovering").unwrap_or(false)
                            && s.get("epoch").and_then(|e| e.parse::<u64>().ok()) == Some(epoch1)
                            && s.get("restoring") == Some(&"1".to_string())
                            && s.get("worker_pid")
                                .and_then(|p| p.parse::<u32>().ok())
                                .unwrap_or(0)
                                > 0
                    },
                    T,
                    "replacement paused after restored Hello render",
                );
                let paused_pid: u32 = paused["worker_pid"].parse().expect("paused pid");
                // The restored epoch-1 generation is already published with A.
                let (hdr_paused, px_paused) = sess.wait_output(epoch1, frame, T);
                assert_eq!(hdr_paused.pid, paused_pid);
                assert_eq!(px_paused, expected_output(frame));
                let t0 = Instant::now();
                kill_worker_pid(paused_pid);
                let epoch2 = epoch1 + 1;
                let (st, verified_ms) = verify_presented(&sess, epoch2, frame, t0);
                expected_spawned += 2;
                assert_recovery_invariants(
                    &sess,
                    &conn_ids,
                    epoch2,
                    expected_spawned,
                    committed_frames,
                );
                records.push(RecoveryRecord {
                    kind: kind.label(),
                    epoch: epoch2,
                    detect_us: st["last_detect_us"].parse().unwrap_or(0),
                    recover_running_us: st["last_recover_us"].parse().unwrap_or(0),
                    kill_to_verified_ms: verified_ms,
                });
                *kind_counts.entry(kind.label()).or_default() += 1;

                frame += 1;
                commit_and_verify(&sess, &mut client, frame, epoch2, &mut committed_frames);
            }
            _ => {
                let point = kind.fault().expect("fault point");
                // Replace the idle worker so the replacement carries the armed
                // boundary fault, then commit a frame into it.
                sess.arm_fault(point);
                let pid = sess.worker_pid();
                let t_arm = Instant::now();
                kill_worker_pid(pid);
                let epoch1 = epoch0 + 1;
                let (st_arm, arm_ms) = verify_presented(&sess, epoch1, frame, t_arm);
                expected_spawned += 1;
                assert_recovery_invariants(
                    &sess,
                    &conn_ids,
                    epoch1,
                    expected_spawned,
                    committed_frames,
                );
                records.push(RecoveryRecord {
                    kind: "arm_replace",
                    epoch: epoch1,
                    detect_us: st_arm["last_detect_us"].parse().unwrap_or(0),
                    recover_running_us: st_arm["last_recover_us"].parse().unwrap_or(0),
                    kill_to_verified_ms: arm_ms,
                });
                *kind_counts.entry("arm_replace").or_default() += 1;

                let new_frame = frame + 1;
                let seq_b = client.begin_frame(new_frame).expect("begin boundary frame");
                committed_frames += 1;
                let marker = sess.wait_fault_marker(T);
                assert!(marker.exists(), "marker missing for {}", kind.label());
                let worker_pid = sess.worker_pid();
                let t0 = Instant::now();
                kill_worker_pid(worker_pid);
                let epoch2 = epoch1 + 1;
                let (st, verified_ms) = verify_presented(&sess, epoch2, new_frame, t0);
                expected_spawned += 1;
                client
                    .wait_callback(seq_b, T)
                    .unwrap_or_else(|e| panic!("callback {seq_b} for {}: {e}", kind.label()));
                assert_eq!(
                    client.callback_count(seq_b),
                    1,
                    "duplicate or missing callback for {}",
                    kind.label()
                );
                client
                    .wait_released(seq_b + 1, T)
                    .unwrap_or_else(|e| panic!("release {seq_b} for {}: {e}", kind.label()));
                assert_recovery_invariants(
                    &sess,
                    &conn_ids,
                    epoch2,
                    expected_spawned,
                    committed_frames,
                );
                records.push(RecoveryRecord {
                    kind: kind.label(),
                    epoch: epoch2,
                    detect_us: st["last_detect_us"].parse().unwrap_or(0),
                    recover_running_us: st["last_recover_us"].parse().unwrap_or(0),
                    kill_to_verified_ms: verified_ms,
                });
                *kind_counts.entry(kind.label()).or_default() += 1;
                frame = new_frame;
            }
        }

        if records.len() > WARMUP_RECOVERIES {
            let worker_pid = sess.worker_pid();
            trend.push((
                records.len(),
                sess.fd_count(),
                sess.rss_kib(),
                proc_fd_count(worker_pid),
                proc_rss_kib(worker_pid),
            ));
        }
        if records.len().is_multiple_of(10) {
            println!(
                "gl-faults: recoveries={} iterations={} last_kind={} last_epoch={} frame={}",
                records.len(),
                iterations,
                records.last().map(|r| r.kind).unwrap_or("-"),
                records.last().map(|r| r.epoch).unwrap_or(0),
                frame
            );
        }
    }

    // Final live check over the same connection.
    let final_epoch = sess.epoch();
    frame += 1;
    commit_and_verify(
        &sess,
        &mut client,
        frame,
        final_epoch,
        &mut committed_frames,
    );
    let final_status = sess.status();
    assert_eq!(final_status["accepted_connections"], "1");
    assert_eq!(final_status["active_connections"], "1");
    assert_eq!(final_status["active_connection_ids"], conn_ids);
    assert_eq!(final_status["stale_rejected"], "0");
    assert_eq!(final_status["duplicates_ignored"], "0");
    assert_eq!(
        final_status["snapshot_bytes_copied"],
        (committed_frames * FRAME_SNAPSHOT_BYTES).to_string()
    );
    assert_eq!(
        final_status["workers_spawned"],
        expected_spawned.to_string()
    );

    assert!(!trend.is_empty(), "no post-warmup trend samples");
    let auth_fds: Vec<usize> = trend.iter().map(|(_, fd, _, _, _)| *fd).collect();
    let auth_rss: Vec<u64> = trend.iter().map(|(_, _, rss, _, _)| *rss).collect();
    let worker_fds: Vec<usize> = trend.iter().map(|(_, _, _, fd, _)| *fd).collect();
    let worker_rss: Vec<u64> = trend.iter().map(|(_, _, _, _, rss)| *rss).collect();
    let fd_min = *auth_fds.iter().min().unwrap();
    let fd_max = *auth_fds.iter().max().unwrap();
    let rss_min = *auth_rss.iter().min().unwrap();
    let rss_max = *auth_rss.iter().max().unwrap();
    let rss_base = auth_rss[0];
    let rss_final = *auth_rss.last().unwrap();
    let wfd_min = *worker_fds.iter().min().unwrap();
    let wfd_max = *worker_fds.iter().max().unwrap();
    let wrss_min = *worker_rss.iter().min().unwrap();
    let wrss_max = *worker_rss.iter().max().unwrap();
    println!(
        "gl-faults: trend samples={} authority_fd_min={} authority_fd_max={} authority_rss_min_kib={} authority_rss_max_kib={} authority_rss_base_kib={} authority_rss_final_kib={} authority_rss_delta_kib={} worker_fd_min={} worker_fd_max={} worker_rss_min_kib={} worker_rss_max_kib={}",
        trend.len(),
        fd_min,
        fd_max,
        rss_min,
        rss_max,
        rss_base,
        rss_final,
        rss_final as i64 - rss_base as i64,
        wfd_min,
        wfd_max,
        wrss_min,
        wrss_max
    );
    assert!(
        fd_max <= fd_min + 2,
        "authority FD count varied beyond bound: min={fd_min} max={fd_max} samples={auth_fds:?}"
    );
    let growth_kib = rss_max.saturating_sub(rss_min);
    assert!(
        growth_kib <= 8192,
        "authority RSS span too large: {growth_kib} KiB (min={rss_min} max={rss_max})"
    );
    let final_growth = rss_final.saturating_sub(rss_base);
    assert!(
        final_growth <= 4096,
        "authority RSS grew after warmup: base={rss_base} final={rss_final} (+{final_growth} KiB)"
    );
    assert!(
        wfd_max <= wfd_min + 4,
        "worker FD count varied beyond bound: min={wfd_min} max={wfd_max}"
    );
    assert!(
        wrss_max.saturating_sub(wrss_min) <= 32768,
        "worker RSS span too large: min={wrss_min} KiB max={wrss_max} KiB"
    );

    println!(
        "gl-faults: seed={SEED:#x} recoveries={} iterations={} kind_counts={:?}",
        records.len(),
        iterations,
        kind_counts
    );
    let mut kinds: BTreeMap<&'static str, Vec<&RecoveryRecord>> = BTreeMap::new();
    for r in &records {
        kinds.entry(r.kind).or_default().push(r);
    }
    for (k, rs) in &kinds {
        let detect: Vec<u64> = rs.iter().map(|r| r.detect_us).collect();
        let running: Vec<u64> = rs.iter().map(|r| r.recover_running_us).collect();
        let verified: Vec<u64> = rs.iter().map(|r| r.kill_to_verified_ms).collect();
        println!("gl-faults: kind={k} count={}", rs.len());
        println!("  {}", summarize("detect_us", &detect));
        println!("  {}", summarize("detect_to_running_us", &running));
        println!("  {}", summarize("kill_to_verified_ms", &verified));
    }
    {
        let all_detect: Vec<u64> = records.iter().map(|r| r.detect_us).collect();
        let all_running: Vec<u64> = records.iter().map(|r| r.recover_running_us).collect();
        let all_verified: Vec<u64> = records.iter().map(|r| r.kill_to_verified_ms).collect();
        println!("gl-faults: ALL");
        println!("  {}", summarize("detect_us", &all_detect));
        println!("  {}", summarize("detect_to_running_us", &all_running));
        println!("  {}", summarize("kill_to_verified_ms", &all_verified));
    }
    println!(
        "gl-faults: PASS backend=software-GL(llvmpipe/surfaceless EGL) scope=nested contract experiment; recoveries={} no_hardware_scanout=yes R2/R3=not_advertised",
        records.len()
    );
    sess.quit();
}

fn fill_fixture_pixels(out: &mut Vec<u8>, frame: u32, width: u32, height: u32) {
    out.clear();
    out.reserve((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let b = x.wrapping_add(frame.wrapping_mul(7)) as u8;
            let g = y.wrapping_add(frame.wrapping_mul(13)) as u8;
            let r = frame.wrapping_mul(29).wrapping_add(17) as u8;
            out.extend_from_slice(&[b, g, r, 0xFF]);
        }
    }
}

#[derive(Debug)]
struct LatencyStats {
    n: usize,
    p50_us: f64,
    p95_us: f64,
    p99_us: f64,
    max_us: f64,
    mean_us: f64,
}

fn latency_stats(ns: &[u64]) -> LatencyStats {
    let mut v = ns.to_vec();
    v.sort_unstable();
    let n = v.len();
    let pct = |p: usize| -> f64 {
        if n == 0 {
            0.0
        } else {
            let rank = (n * p).div_ceil(100).max(1).min(n);
            v[rank - 1] as f64 / 1000.0
        }
    };
    let mean_ns = if n == 0 {
        0.0
    } else {
        v.iter().map(|&x| x as f64).sum::<f64>() / n as f64
    };
    LatencyStats {
        n,
        p50_us: pct(50),
        p95_us: pct(95),
        p99_us: pct(99),
        max_us: v.last().copied().unwrap_or(0) as f64 / 1000.0,
        mean_us: mean_ns / 1000.0,
    }
}

#[test]
fn gl_border_ring_and_content_match_software_composition() {
    let mut comp = GlesCompositor::new(OUTPUT_WIDTH, OUTPUT_HEIGHT).expect("GL compositor");
    let metas = [
        LayerMeta {
            surface: SurfaceKey {
                connection: ConnectionId(1),
                surface: 1,
            },
            snapshot: pikes::core::SnapshotId(1),
            generation: 1,
            width: 141,
            height: 216,
            x: 12,
            y: 12,
            tile_width: 141,
            tile_height: 216,
            format: PixelFormat::Xrgb8888,
            stack: 0,
            border: pikes::core::BorderStyle {
                width: 2,
                rgb: 0x33ccff,
            },
            src_x: 0,
            src_y: 0,
            src_width: 0,
            src_height: 0,
            clip: pikes::core::ClipRect::NONE,
            dim: 0,
            opacity: 1000,
        },
        LayerMeta {
            surface: SurfaceKey {
                connection: ConnectionId(1),
                surface: 2,
            },
            snapshot: pikes::core::SnapshotId(2),
            generation: 1,
            width: 80,
            height: 60,
            x: 0,
            y: 0,
            tile_width: 141,
            tile_height: 120,
            format: PixelFormat::Xrgb8888,
            stack: 1,
            border: pikes::core::BorderStyle {
                width: 2,
                rgb: 0x595959,
            },
            src_x: 0,
            src_y: 0,
            src_width: 0,
            src_height: 0,
            clip: pikes::core::ClipRect::NONE,
            dim: 0,
            opacity: 1000,
        },
    ];
    let pixels: Vec<Vec<u8>> = vec![fixture_pixels(3, 141, 216), fixture_pixels(9, 80, 60)];
    let gl_layers: Vec<_> = metas
        .iter()
        .zip(&pixels)
        .map(|(meta, px)| comp.import_layer(meta, px).expect("GL import"))
        .collect();
    let refs: Vec<&pikes::backend::gles_worker::GlesLayer> = gl_layers.iter().collect();
    let mut gl_out = Vec::new();
    comp.render_layers(&refs, &mut gl_out)
        .expect("GL render borders");
    let views: Vec<LayerView<'_>> = metas
        .iter()
        .zip(&pixels)
        .map(|(meta, px)| LayerView {
            meta: *meta,
            pixels: px,
        })
        .collect();
    let mut sw_out = vec![0u8; (OUTPUT_WIDTH * OUTPUT_HEIGHT * 4) as usize];
    assert!(compose_views_into(
        &mut sw_out,
        OUTPUT_WIDTH,
        OUTPUT_HEIGHT,
        &views
    ));
    assert_eq!(gl_out.len(), sw_out.len());
    let mismatches = gl_out.iter().zip(&sw_out).filter(|(a, b)| a != b).count();
    assert_eq!(
        mismatches, 0,
        "GL border/background/content composition must match software byte-for-byte"
    );
    let px = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * OUTPUT_WIDTH + x) * 4) as usize;
        gl_out[i..i + 4].try_into().unwrap()
    };
    assert_eq!(px(10, 100), [0xff, 0xcc, 0x33, 0xff], "active border left");
    assert_eq!(
        px(154, 100),
        [0xff, 0xcc, 0x33, 0xff],
        "active border right"
    );
    assert_eq!(px(100, 10), [0xff, 0xcc, 0x33, 0xff], "active border top");
    assert_eq!(
        px(100, 229),
        [0xff, 0xcc, 0x33, 0xff],
        "active border bottom"
    );
    let src = fixture_pixels(3, 141, 216);
    let src_i = ((88 * 141 + 88) * 4) as usize;
    assert_eq!(
        px(100, 100),
        [src[src_i], src[src_i + 1], src[src_i + 2], src[src_i + 3]]
    );
}

#[test]
fn gl_monolithic_control_and_split_worker_timing() {
    const WARMUP: usize = 20;
    const FRAMES: usize = 200;
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!(
        "gl-bench: backend=software-GL(llvmpipe/surfaceless EGL) scope=nested contract experiment; no hardware scanout; R2/R3 NOT advertised"
    );
    println!(
        "gl-bench: profile={profile} workload=1x160x120_xrgb_over_320x240 frames={FRAMES} warmup={WARMUP}"
    );

    // 1. Monolithic single-process GL control: same import_memory ->
    // background+layer draw -> readback -> output-write path, no authority/IPC.
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join(format!("pikes-gl-control-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("control temp dir");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).expect("control perms");
    let output_path = dir.join("monolithic.frame");
    let file = create_output_file(&output_path, OUTPUT_WIDTH, OUTPUT_HEIGHT).expect("output file");
    let mut comp = GlesCompositor::new(OUTPUT_WIDTH, OUTPUT_HEIGHT).expect("GL compositor");
    let meta = LayerMeta {
        surface: SurfaceKey {
            connection: ConnectionId(1),
            surface: 1,
        },
        snapshot: pikes::core::SnapshotId(1),
        generation: 1,
        width: FIXTURE_WIDTH,
        height: FIXTURE_HEIGHT,
        x: 0,
        y: 0,
        tile_width: FIXTURE_WIDTH,
        tile_height: FIXTURE_HEIGHT,
        format: PixelFormat::Xrgb8888,
        stack: 0,
        border: pikes::core::BorderStyle::default(),
        src_x: 0,
        src_y: 0,
        src_width: 0,
        src_height: 0,
        clip: pikes::core::ClipRect::NONE,
        dim: 0,
        opacity: 1000,
    };
    let mut pixels = Vec::new();
    let mut frame_buf = Vec::new();
    let pid = std::process::id();
    let mut seq = 0u64;
    let write_mono = |comp: &mut GlesCompositor,
                      pixels: &[u8],
                      frame_buf: &mut Vec<u8>,
                      file: &std::fs::File,
                      seq: &mut u64| {
        let layer = comp.import_layer(&meta, pixels).expect("monolithic import");
        comp.render_layers(&[&layer], frame_buf)
            .expect("monolithic render");
        *seq += 1;
        let header = OutputHeader {
            version: OUTPUT_VERSION,
            format: OUTPUT_FORMAT_XRGB8888,
            width: OUTPUT_WIDTH,
            height: OUTPUT_HEIGHT,
            epoch: 1,
            seq: *seq,
            pid,
        };
        write_frame(file, &header, frame_buf).expect("monolithic write");
    };
    for i in 0..WARMUP {
        let frame = (i as u32) + 1;
        fill_fixture_pixels(&mut pixels, frame, FIXTURE_WIDTH, FIXTURE_HEIGHT);
        write_mono(&mut comp, &pixels, &mut frame_buf, &file, &mut seq);
    }
    let cpu0 = process_cpu_ns();
    let mut mono_latencies = Vec::with_capacity(FRAMES);
    for i in 0..FRAMES {
        let frame = (WARMUP + i + 1) as u32;
        fill_fixture_pixels(&mut pixels, frame, FIXTURE_WIDTH, FIXTURE_HEIGHT);
        let start = Instant::now();
        write_mono(&mut comp, &pixels, &mut frame_buf, &file, &mut seq);
        mono_latencies.push(start.elapsed().as_nanos() as u64);
    }
    let mono_cpu_ns = process_cpu_ns().saturating_sub(cpu0);
    let last_frame = (WARMUP + FRAMES) as u32;
    drop(file);
    let verify_file = fs::File::open(&output_path).expect("open monolithic output");
    let (hdr, out_pixels) = read_frame(&verify_file, (OUTPUT_WIDTH * OUTPUT_HEIGHT * 4) as usize)
        .expect("read monolithic output")
        .expect("valid monolithic frame");
    assert_eq!(hdr.pid, pid);
    assert_eq!(out_pixels, expected_output(last_frame));
    drop(verify_file);
    let _ = fs::remove_dir_all(&dir);
    let mono_lat = latency_stats(&mono_latencies);
    println!(
        "gl-bench: monolithic cpu_us_per_frame={:.2} latency_us p50={:.2} p95={:.2} p99={:.2} max={:.2} mean={:.2} n={}",
        mono_cpu_ns as f64 / FRAMES as f64 / 1000.0,
        mono_lat.p50_us,
        mono_lat.p95_us,
        mono_lat.p99_us,
        mono_lat.max_us,
        mono_lat.mean_us,
        mono_lat.n
    );

    // 2. Split GL worker path over the real Wayland authority + IPC + memfd.
    let mut sess = SessionProc::launch_gl(3000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("fixture client");
    for i in 0..WARMUP {
        let frame = (i as u32) + 1;
        let seq = client.begin_frame(frame).expect("begin warmup");
        client.wait_callback(seq, T).expect("warmup callback");
        client.wait_released(seq + 1, T).expect("warmup release");
    }
    let worker_pid = sess.worker_pid();
    assert!(worker_pid > 0);
    assert_ne!(worker_pid, sess.pid);
    let authority_sched0 = proc_schedstat_ns(sess.pid);
    let worker_sched0 = proc_schedstat_ns(worker_pid);
    let client_cpu0 = process_cpu_ns();
    let mut split_latencies = Vec::with_capacity(FRAMES);
    for i in 0..FRAMES {
        let frame = (WARMUP + i + 1) as u32;
        let start = Instant::now();
        let seq = client.begin_frame(frame).expect("begin split frame");
        client.wait_callback(seq, T).expect("split callback");
        client.wait_released(seq + 1, T).expect("split release");
        split_latencies.push(start.elapsed().as_nanos() as u64);
    }
    let client_cpu_ns = process_cpu_ns().saturating_sub(client_cpu0);
    let authority_sched1 = proc_schedstat_ns(sess.pid);
    let worker_sched1 = proc_schedstat_ns(worker_pid);
    let server_cpu_ns = match (
        authority_sched0,
        worker_sched0,
        authority_sched1,
        worker_sched1,
    ) {
        (Some(a0), Some(w0), Some(a1), Some(w1)) => {
            a1.saturating_sub(a0).saturating_add(w1.saturating_sub(w0))
        }
        _ => 0,
    };
    assert_eq!(
        sess.worker_pid(),
        worker_pid,
        "worker must not be replaced during timing"
    );
    sess.wait_output(1, last_frame, T);
    let st = sess.status();
    assert_eq!(st["worker_presenter"], "accelerated");
    assert_eq!(
        st["snapshot_bytes_copied"],
        ((WARMUP + FRAMES) as u64 * FRAME_SNAPSHOT_BYTES).to_string()
    );
    let split_lat = latency_stats(&split_latencies);
    let server_source = if authority_sched0.is_some() && worker_sched0.is_some() {
        "schedstat"
    } else {
        "unavailable"
    };
    println!(
        "gl-bench: split_worker authority_plus_worker_cpu_us_per_frame={:.2} client_cpu_us_per_frame={:.2} total_cpu_us_per_frame={:.2} server_cpu_source={} latency_us p50={:.2} p95={:.2} p99={:.2} max={:.2} mean={:.2} n={} snapshot_bytes_per_frame={}",
        server_cpu_ns as f64 / FRAMES as f64 / 1000.0,
        client_cpu_ns as f64 / FRAMES as f64 / 1000.0,
        (server_cpu_ns.saturating_add(client_cpu_ns)) as f64 / FRAMES as f64 / 1000.0,
        server_source,
        split_lat.p50_us,
        split_lat.p95_us,
        split_lat.p99_us,
        split_lat.max_us,
        split_lat.mean_us,
        split_lat.n,
        FRAME_SNAPSHOT_BYTES
    );
    println!(
        "gl-bench: scope: software llvmpipe on surfaceless EGL, release={}, same import_memory->draw background+layer->readback->output-write path; split includes Wayland client round trip, authority 76,800 B/frame snapshot copy, memfd and worker IPC; no acceleration claim, no hardware scanout, R2/R3 not advertised",
        profile == "release"
    );
    sess.quit();
}
