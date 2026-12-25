//! Seeded R1 fault court: repeatedly kill the presentation worker at chosen
//! submission/retirement boundaries and prove that one real Wayland client
//! connection survives, the committed scene is restored from the authority's
//! sealed snapshot (never from client-released SHM), callbacks/releases are
//! legal, stale epochs stay rejected and post-warmup FD/RSS do not grow.
//!
//! Statuses are honest: this is a headless software-worker court in the
//! bounded lab. It is not GPU, DRM, lock or physical presentation evidence.
//! Detection time reported by the authority is the interval from the failure
//! of an outstanding submission to failure detection; for planted-boundary
//! cases it includes the deliberate barrier hold before the test kills the
//! worker. Recovery wall time is measured from SIGKILL to the verified
//! restored output frame (polling granularity ~2 ms).

mod common;

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use common::{FixtureClient, SessionProc};
use rustix::process::{kill_process, Pid, Signal};

/// Wait for the restored output frame and assert it came from the current
/// worker epoch and PID (not a stale frame or a still-running old process).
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
    (st, verified_ms)
}

const SEED: u64 = 0x5069_6b65_7321_0001;
const REQUIRED_RECOVERIES: usize = 100;
const ITERATION_BOUND: usize = REQUIRED_RECOVERIES * 2;
const WARMUP_RECOVERIES: usize = 10;
const T: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug)]
enum Kind {
    IdleKill,
    RecvPause,
    AfterImportPause,
    BeforeCompletionPause,
    AfterCompletionPause,
    BeforeReadyPause,
}

impl Kind {
    const ALL: [Kind; 6] = [
        Kind::IdleKill,
        Kind::RecvPause,
        Kind::AfterImportPause,
        Kind::BeforeCompletionPause,
        Kind::AfterCompletionPause,
        Kind::BeforeReadyPause,
    ];

    fn fault(self) -> Option<&'static str> {
        match self {
            Kind::IdleKill => None,
            Kind::RecvPause => Some("recv_pause"),
            Kind::AfterImportPause => Some("after_import_pause"),
            Kind::BeforeCompletionPause => Some("before_completion_pause"),
            Kind::AfterCompletionPause => Some("after_completion_pause"),
            Kind::BeforeReadyPause => Some("before_ready_pause"),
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
        }
    }
}

/// Deterministic splitmix64 stream for the seeded recovery schedule.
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
    /// Authority-reported delay from outstanding-submission start to failure
    /// detection (microseconds). Includes any deliberate barrier hold.
    detect_us: u64,
    /// Authority-reported time from failure detection to the authority phase
    /// returning to Running (microseconds).
    recover_running_us: u64,
    /// External wall time from SIGKILL to verified restored output frame
    /// (milliseconds, 2 ms polling granularity).
    kill_to_verified_ms: u64,
}

fn kill_worker_pid(pid: u32) {
    assert!(pid > 0, "worker pid before kill");
    let pid = Pid::from_raw(pid as i32).expect("valid worker pid");
    kill_process(pid, Signal::KILL).expect("SIGKILL worker");
}

/// Assert the invariants that must hold after every verified recovery.
fn assert_recovery_invariants(sess: &SessionProc, conn_ids: &str, epoch: u64) {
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
    let snapshots: u64 = st["snapshots"].parse().unwrap_or(u64::MAX);
    assert!(snapshots <= 1, "snapshot count {} > 1", snapshots);
    if st["arena_bytes"].parse::<u64>().unwrap_or(0) > 0 {
        assert_eq!(
            st["ipc_fds_passed"], "0",
            "arena transport passed a per-frame descriptor"
        );
        assert_eq!(
            st["arena_retiring_slots"], "0",
            "arena slot still quarantined after verified recovery"
        );
        assert!(
            st["reader_epoch_entries"]
                .parse::<u64>()
                .unwrap_or(u64::MAX)
                <= 2,
            "reader epoch metadata unbounded after verified recovery: {}",
            st["reader_epoch_entries"]
        );
    }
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

#[test]
fn hundred_seeded_recoveries_preserve_connection_scene_and_bounds() {
    for transport in ["copy", "arena"] {
        println!("faults: transport={transport}");
        run_seeded_recoveries(transport);
    }
}

fn run_seeded_recoveries(transport: &str) {
    let mut sess = if transport == "arena" {
        SessionProc::launch_with_snapshot_transport("arena")
    } else {
        SessionProc::launch(1000, 3000, None)
    };
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("client connect");

    let mut frame: u32 = 1;
    client.commit_frame(frame, T).expect("initial commit");
    sess.wait_output(1, frame, T);
    let initial = sess.status();
    assert_eq!(initial["accepted_connections"], "1");
    let conn_ids = initial["active_connection_ids"].clone();
    assert!(!conn_ids.is_empty(), "no active connection id");

    let mut rng = SplitMix64(SEED);
    let mut records: Vec<RecoveryRecord> = Vec::new();
    let mut kind_counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    // Post-warmup trend of (recovery index, authority FDs, authority VmRSS KiB).
    let mut trend: Vec<(usize, usize, u64)> = Vec::new();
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
        let epoch0 = sess.wait_epoch_running(1, T)["epoch"]
            .parse::<u64>()
            .expect("epoch");
        sess.wait_output(epoch0, frame, T);

        // After release, overwrite client backing memory without committing.
        // Every later restore must still show `frame`, never this junk.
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
                assert_recovery_invariants(&sess, &conn_ids, epoch1);
                records.push(RecoveryRecord {
                    kind: kind.label(),
                    epoch: epoch1,
                    detect_us: st["last_detect_us"].parse().unwrap_or(0),
                    recover_running_us: st["last_recover_us"].parse().unwrap_or(0),
                    kill_to_verified_ms: verified_ms,
                });
                *kind_counts.entry(kind.label()).or_default() += 1;

                // Live client commits still work over the same connection.
                frame += 1;
                client.commit_frame(frame, T).expect("post-recovery commit");
                sess.wait_output(epoch1, frame, T);
            }
            Kind::BeforeReadyPause => {
                // Kill a running idle worker; the replacement pauses before
                // Ready, then we kill it while the authority is recovering.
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
                assert_recovery_invariants(&sess, &conn_ids, epoch2);
                records.push(RecoveryRecord {
                    kind: kind.label(),
                    epoch: epoch2,
                    detect_us: st["last_detect_us"].parse().unwrap_or(0),
                    recover_running_us: st["last_recover_us"].parse().unwrap_or(0),
                    kill_to_verified_ms: verified_ms,
                });
                *kind_counts.entry(kind.label()).or_default() += 1;

                frame += 1;
                client.commit_frame(frame, T).expect("post-recovery commit");
                sess.wait_output(epoch2, frame, T);
            }
            _ => {
                let point = kind.fault().expect("fault point");
                // First replace the idle worker so the replacement carries the
                // armed boundary fault, then commit a new frame into it.
                sess.arm_fault(point);
                let pid = sess.worker_pid();
                let t_arm = Instant::now();
                kill_worker_pid(pid);
                let epoch1 = epoch0 + 1;
                let (st_arm, arm_ms) = verify_presented(&sess, epoch1, frame, t_arm);
                assert_recovery_invariants(&sess, &conn_ids, epoch1);
                records.push(RecoveryRecord {
                    kind: "arm_replace",
                    epoch: epoch1,
                    detect_us: st_arm["last_detect_us"].parse().unwrap_or(0),
                    recover_running_us: st_arm["last_recover_us"].parse().unwrap_or(0),
                    kill_to_verified_ms: arm_ms,
                });
                *kind_counts.entry("arm_replace").or_default() += 1;

                let new_frame = frame + 1;
                let seq = client.begin_frame(new_frame).expect("begin boundary frame");
                let marker = sess.wait_fault_marker(T);
                assert!(marker.exists(), "marker missing for {}", kind.label());
                let worker_pid = sess.worker_pid();
                let t0 = Instant::now();
                kill_worker_pid(worker_pid);
                let epoch2 = epoch1 + 1;
                let (st, verified_ms) = verify_presented(&sess, epoch2, new_frame, t0);
                client
                    .wait_callback(seq, T)
                    .unwrap_or_else(|e| panic!("callback {seq} for {}: {e}", kind.label()));
                assert_eq!(
                    client.callback_count(seq),
                    1,
                    "duplicate or missing callback for {}",
                    kind.label()
                );
                client
                    .wait_released(seq + 1, T)
                    .unwrap_or_else(|e| panic!("release {seq} for {}: {e}", kind.label()));
                assert_recovery_invariants(&sess, &conn_ids, epoch2);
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
            trend.push((records.len(), sess.fd_count(), sess.rss_kib()));
        }
        if records.len().is_multiple_of(10) {
            println!(
                "faults: recoveries={} iterations={} last_kind={} last_epoch={} frame={}",
                records.len(),
                iterations,
                records.last().map(|r| r.kind).unwrap_or("-"),
                records.last().map(|r| r.epoch).unwrap_or(0),
                frame
            );
        }
    }

    // Final live check over the same connection.
    frame += 1;
    client.commit_frame(frame, T).expect("final commit");
    let final_status = sess.status();
    let final_epoch: u64 = final_status["epoch"].parse().expect("final epoch");
    sess.wait_output(final_epoch, frame, T);
    assert_eq!(final_status["accepted_connections"], "1");
    assert_eq!(final_status["active_connections"], "1");
    assert_eq!(final_status["active_connection_ids"], conn_ids);
    assert_eq!(final_status["stale_rejected"], "0");
    assert_eq!(final_status["duplicates_ignored"], "0");
    if transport == "arena" {
        assert_eq!(final_status["ipc_fds_passed"], "0");
        assert_eq!(final_status["arena_retiring_slots"], "0");
    }

    // Post-warmup FD/RSS trend: bounded, no monotonic growth.
    assert!(!trend.is_empty(), "no post-warmup trend samples");
    let fds: Vec<usize> = trend.iter().map(|(_, fd, _)| *fd).collect();
    let rss: Vec<u64> = trend.iter().map(|(_, _, r)| *r).collect();
    let fd_min = *fds.iter().min().unwrap();
    let fd_max = *fds.iter().max().unwrap();
    let rss_min = *rss.iter().min().unwrap();
    let rss_max = *rss.iter().max().unwrap();
    let rss_base = rss[0];
    let rss_final = *rss.last().unwrap();
    println!(
        "faults: trend samples={} fd_min={} fd_max={} rss_min_kib={} rss_max_kib={} rss_base_kib={} rss_final_kib={} rss_delta_kib={}",
        trend.len(),
        fd_min,
        fd_max,
        rss_min,
        rss_max,
        rss_base,
        rss_final,
        rss_final as i64 - rss_base as i64
    );
    // A leaked worker fd or client would grow monotonically with recoveries.
    assert!(
        fd_max <= fd_min + 2,
        "authority FD count varied beyond bound: min={fd_min} max={fd_max} samples={fds:?}"
    );
    // Sealed snapshots and bounded buffers are freed; allow allocator slack
    // for repeated 160x120 frame snapshots (~76.8 KiB each) far below growth.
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

    // Report per-kind detection and recovery distributions separately.
    println!(
        "faults: seed={SEED:#x} recoveries={} iterations={} kinds={:?}",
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
        println!("faults: kind={k} count={}", rs.len());
        println!("  {}", summarize("detect_us", &detect));
        println!("  {}", summarize("recover_running_us", &running));
        println!("  {}", summarize("kill_to_verified_ms", &verified));
    }
    {
        let all_detect: Vec<u64> = records.iter().map(|r| r.detect_us).collect();
        let all_running: Vec<u64> = records.iter().map(|r| r.recover_running_us).collect();
        let all_verified: Vec<u64> = records.iter().map(|r| r.kill_to_verified_ms).collect();
        println!("faults: ALL");
        println!("  {}", summarize("detect_us", &all_detect));
        println!("  {}", summarize("recover_running_us", &all_running));
        println!("  {}", summarize("kill_to_verified_ms", &all_verified));
    }
    println!(
        "faults: PASS transport={transport} recoveries={}",
        records.len()
    );
    sess.quit();
}
