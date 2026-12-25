//! Same-backend benchmark: in-process monolithic control vs the real split
//! authority + software worker pipeline, both composing the identical
//! 160x120 XRGB fixture layer into the 320x240 headless output.
//!
//! Honest scope: headless software backend, file-backed output device, lab
//! container, one machine, one process/run. This is not GPU/DRM evidence and
//! not a production SLO. Ratios near zero are misleading, so absolute
//! microseconds are reported alongside.

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

use common::{fixture_pixels, FixtureClient, SessionProc, FIXTURE_HEIGHT, FIXTURE_WIDTH};
use pikes::backend::software::{compose, LayerPixels};
use pikes::core::{ConnectionId, PixelFormat, SurfaceKey, OUTPUT_HEIGHT, OUTPUT_WIDTH};
use pikes::ipc::LayerMeta;
use pikes::output::{
    create_output_file, write_frame, OutputHeader, OUTPUT_FORMAT_XRGB8888, OUTPUT_VERSION,
};

const WARMUP: usize = 200;
const FRAMES: usize = 5000;
const T: Duration = Duration::from_secs(10);
const SNAPSHOT_BYTES: usize = (FIXTURE_WIDTH * FIXTURE_HEIGHT * 4) as usize;
const OUTPUT_FRAME_BYTES: usize = (OUTPUT_WIDTH * OUTPUT_HEIGHT * 4) as usize + 48;
const FRAME_CYCLE: u32 = 250;

fn frame_for(i: usize) -> u32 {
    (i as u32 % FRAME_CYCLE) + 1
}

fn process_cpu_ns() -> u64 {
    let ts = rustix::time::clock_gettime(rustix::time::ClockId::ProcessCPUTime);
    (ts.tv_sec as u64)
        .saturating_mul(1_000_000_000)
        .saturating_add(ts.tv_nsec as u64)
}

/// utime + stime in clock ticks (USER_HZ, reported as 10 ms per tick on the
/// lab kernel; coarse but adequate over thousands of frames).
fn proc_cpu_ticks(pid: u32) -> u64 {
    let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return 0;
    };
    let Some(close) = stat.rfind(')') else {
        return 0;
    };
    let fields: Vec<&str> = stat[close + 1..].split_whitespace().collect();
    // After comm: index 0 is state (field 3); utime is field 14 (index 11).
    let utime: u64 = fields.get(11).and_then(|v| v.parse().ok()).unwrap_or(0);
    let stime: u64 = fields.get(12).and_then(|v| v.parse().ok()).unwrap_or(0);
    utime.saturating_add(stime)
}

fn proc_status_kv(pid: u32, key: &str) -> u64 {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix(key) {
            return rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
        }
    }
    0
}

fn proc_fd_count(pid: u32) -> usize {
    fs::read_dir(format!("/proc/{pid}/fd"))
        .map(|rd| rd.count())
        .unwrap_or(0)
}

#[derive(Debug)]
struct Stats {
    n: usize,
    p50_us: f64,
    p95_us: f64,
    p99_us: f64,
    max_us: f64,
    mean_us: f64,
}

fn stats_us(ns: &[u64]) -> Stats {
    let mut v: Vec<u64> = ns.to_vec();
    v.sort_unstable();
    let n = v.len();
    let pct = |p: usize| -> f64 {
        if n == 0 {
            return 0.0;
        }
        let rank = (n * p).div_ceil(100).max(1).min(n);
        v[rank - 1] as f64 / 1000.0
    };
    let mean_ns = if n == 0 {
        0.0
    } else {
        v.iter().map(|&x| x as f64).sum::<f64>() / n as f64
    };
    Stats {
        n,
        p50_us: pct(50),
        p95_us: pct(95),
        p99_us: pct(99),
        max_us: v.last().copied().unwrap_or(0) as f64 / 1000.0,
        mean_us: mean_ns / 1000.0,
    }
}

fn layer_meta() -> LayerMeta {
    LayerMeta {
        surface: SurfaceKey {
            connection: ConnectionId(1),
            surface: 1,
        },
        generation: 1,
        width: FIXTURE_WIDTH,
        height: FIXTURE_HEIGHT,
        x: 0,
        y: 0,
        format: PixelFormat::Xrgb8888,
    }
}

struct MonoResult {
    latencies_ns: Vec<u64>,
    cpu_ns: u64,
}

fn run_monolithic() -> MonoResult {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join(format!("pikes-bench-mono-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mono temp dir");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).expect("mono temp perms");
    let path = dir.join("mono.frame");
    let file = create_output_file(&path, OUTPUT_WIDTH, OUTPUT_HEIGHT).expect("mono output");
    let meta = layer_meta();
    let pid = std::process::id();
    let mut seq = 0u64;

    // Warmup.
    for i in 0..WARMUP {
        seq += 1;
        let pixels = fixture_pixels(frame_for(i), FIXTURE_WIDTH, FIXTURE_HEIGHT);
        let layer = LayerPixels { meta, pixels };
        let out = compose(OUTPUT_WIDTH, OUTPUT_HEIGHT, &[layer]);
        let header = OutputHeader {
            version: OUTPUT_VERSION,
            format: OUTPUT_FORMAT_XRGB8888,
            width: OUTPUT_WIDTH,
            height: OUTPUT_HEIGHT,
            epoch: 1,
            seq,
            pid,
        };
        write_frame(&file, &header, &out).expect("mono warmup write");
    }

    let cpu0 = process_cpu_ns();
    let mut latencies_ns = Vec::with_capacity(FRAMES);
    for i in 0..FRAMES {
        let start = Instant::now();
        seq += 1;
        let pixels = fixture_pixels(frame_for(WARMUP + i), FIXTURE_WIDTH, FIXTURE_HEIGHT);
        let layer = LayerPixels { meta, pixels };
        let out = compose(OUTPUT_WIDTH, OUTPUT_HEIGHT, &[layer]);
        let header = OutputHeader {
            version: OUTPUT_VERSION,
            format: OUTPUT_FORMAT_XRGB8888,
            width: OUTPUT_WIDTH,
            height: OUTPUT_HEIGHT,
            epoch: 1,
            seq,
            pid,
        };
        write_frame(&file, &header, &out).expect("mono measured write");
        latencies_ns.push(start.elapsed().as_nanos() as u64);
    }
    let cpu_ns = process_cpu_ns().saturating_sub(cpu0);
    drop(file);
    let _ = fs::remove_dir_all(&dir);
    MonoResult {
        latencies_ns,
        cpu_ns,
    }
}

struct SplitResult {
    latencies_ns: Vec<u64>,
    total_cpu_ns: u64,
    bench_cpu_ns: u64,
    child_cpu_ns: u64,
    child_cpu_ticks: u64,
    ipc_messages: u64,
    ipc_fds: u64,
    snapshots_created: u64,
    snapshot_bytes: u64,
    idle_auth_rss_kib: u64,
    idle_worker_rss_kib: u64,
    end_auth_rss_kib: u64,
    end_worker_rss_kib: u64,
    end_auth_fds: usize,
    end_worker_fds: usize,
    end_worker_threads: u64,
}

fn run_split() -> SplitResult {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let idle_auth_rss_kib = sess.rss_kib();
    let idle_auth_fds = sess.fd_count();
    let initial_worker_pid = sess.worker_pid();
    let idle_worker_rss_kib = proc_status_kv(initial_worker_pid, "VmRSS:");

    let mut client = FixtureClient::connect(&sess.socket_path).expect("bench client connect");
    for i in 0..WARMUP {
        client
            .commit_frame(frame_for(i), T)
            .expect("split warmup commit");
    }
    let worker_pid = sess.worker_pid();
    assert_eq!(
        worker_pid, initial_worker_pid,
        "worker was replaced during warmup"
    );
    let before = sess.status();
    let before_ipc: u64 = before["ipc_messages"].parse().unwrap_or(0);
    let before_fds: u64 = before["ipc_fds_passed"].parse().unwrap_or(0);
    let before_created: u64 = before["snapshots_created"].parse().unwrap_or(0);
    let before_bytes: u64 = before["snapshot_bytes_copied"].parse().unwrap_or(0);

    let bench_cpu0 = process_cpu_ns();
    let child_ticks0 = proc_cpu_ticks(sess.pid) + proc_cpu_ticks(worker_pid);
    let mut latencies_ns = Vec::with_capacity(FRAMES);
    let mut last_frame = 0;
    for i in 0..FRAMES {
        let frame = frame_for(WARMUP + i);
        last_frame = frame;
        let start = Instant::now();
        client
            .commit_frame(frame, T)
            .expect("split measured commit");
        latencies_ns.push(start.elapsed().as_nanos() as u64);
    }
    let bench_cpu_ns = process_cpu_ns().saturating_sub(bench_cpu0);
    let child_ticks1 = proc_cpu_ticks(sess.pid) + proc_cpu_ticks(worker_pid);
    // USER_HZ = 100 on the lab kernel: 10 ms per tick. Coarse, but sampled
    // over thousands of frames.
    let child_cpu_ticks = child_ticks1.saturating_sub(child_ticks0);
    let child_cpu_ns = child_cpu_ticks.saturating_mul(10_000_000);

    assert_eq!(sess.worker_pid(), worker_pid, "worker changed during bench");
    let end = sess.status();
    assert_eq!(end["accepted_connections"], "1");
    assert_eq!(end["active_connections"], "1");
    assert_eq!(end["stale_rejected"], "0");
    assert_eq!(end["duplicates_ignored"], "0");
    // Pixel oracle for the final frame.
    sess.wait_output(1, last_frame, T);

    let end_auth_rss_kib = sess.rss_kib();
    let end_worker_rss_kib = proc_status_kv(worker_pid, "VmRSS:");
    let end_auth_fds = sess.fd_count();
    let end_worker_fds = proc_fd_count(worker_pid);
    let end_worker_threads = proc_status_kv(worker_pid, "Threads:");
    let result = SplitResult {
        latencies_ns,
        total_cpu_ns: bench_cpu_ns.saturating_add(child_cpu_ns),
        bench_cpu_ns,
        child_cpu_ns,
        child_cpu_ticks,
        ipc_messages: end["ipc_messages"]
            .parse::<u64>()
            .unwrap_or(0)
            .saturating_sub(before_ipc),
        ipc_fds: end["ipc_fds_passed"]
            .parse::<u64>()
            .unwrap_or(0)
            .saturating_sub(before_fds),
        snapshots_created: end["snapshots_created"]
            .parse::<u64>()
            .unwrap_or(0)
            .saturating_sub(before_created),
        snapshot_bytes: end["snapshot_bytes_copied"]
            .parse::<u64>()
            .unwrap_or(0)
            .saturating_sub(before_bytes),
        idle_auth_rss_kib,
        idle_worker_rss_kib,
        end_auth_rss_kib,
        end_worker_rss_kib,
        end_auth_fds,
        end_worker_fds,
        end_worker_threads,
    };
    assert!(idle_auth_fds > 0);
    sess.quit();
    result
}

#[test]
fn monolithic_vs_split_worker_same_backend() {
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!(
        "bench: profile={profile} workload=1x160x120_xrgb_over_320x240_headless frames={FRAMES} warmup={WARMUP} seed=fixture"
    );
    let mono = run_monolithic();
    let split = run_split();

    let mono_lat = stats_us(&mono.latencies_ns);
    let split_lat = stats_us(&split.latencies_ns);
    let mono_cpu_us = mono.cpu_ns as f64 / FRAMES as f64 / 1000.0;
    let split_cpu_us = split.total_cpu_ns as f64 / FRAMES as f64 / 1000.0;
    let ratio = if mono_cpu_us > 0.0 {
        split_cpu_us / mono_cpu_us
    } else {
        0.0
    };
    let overhead_pct = (ratio - 1.0) * 100.0;

    println!(
        "bench: mono latency_us p50={:.1} p95={:.1} p99={:.1} max={:.1} mean={:.1}",
        mono_lat.p50_us, mono_lat.p95_us, mono_lat.p99_us, mono_lat.max_us, mono_lat.mean_us
    );
    println!(
        "bench: split latency_us p50={:.1} p95={:.1} p99={:.1} max={:.1} mean={:.1}",
        split_lat.p50_us, split_lat.p95_us, split_lat.p99_us, split_lat.max_us, split_lat.mean_us
    );
    println!(
        "bench: cpu_us_per_frame mono_inprocess={:.2} split_pipeline_total={:.2} split_bench_client_side={:.2} split_child_authority_plus_worker={:.2} child_cpu_ticks_10ms={} ratio={:.2}x overhead_pct={:.1}",
        mono_cpu_us,
        split_cpu_us,
        split.bench_cpu_ns as f64 / FRAMES as f64 / 1000.0,
        split.child_cpu_ns as f64 / FRAMES as f64 / 1000.0,
        split.child_cpu_ticks,
        ratio,
        overhead_pct
    );
    println!(
        "bench: ipc_per_frame authority_sends={:.2} (Present; +1 Presented reply observed by protocol) authority_fds_passed={:.2} snapshots_created={:.2} snapshot_bytes_copied={:.0} worker_output_bytes_written={}",
        split.ipc_messages as f64 / FRAMES as f64,
        split.ipc_fds as f64 / FRAMES as f64,
        split.snapshots_created as f64 / FRAMES as f64,
        split.snapshot_bytes as f64 / FRAMES as f64,
        OUTPUT_FRAME_BYTES
    );
    println!(
        "bench: memory_kib idle_authority={} idle_worker={} end_authority={} end_worker={} end_authority_fds={} end_worker_fds={} end_worker_threads={}",
        split.idle_auth_rss_kib,
        split.idle_worker_rss_kib,
        split.end_auth_rss_kib,
        split.end_worker_rss_kib,
        split.end_auth_fds,
        split.end_worker_fds,
        split.end_worker_threads
    );
    println!(
        "bench: scope note: split = real Wayland client + authority + worker (includes protocol, memfd snapshot/copy, fd pass, IPC round trip, output write). mono = same software compose+output write in one process (no client protocol, snapshot, IPC or recovery contract). Each split frame snapshots {SNAPSHOT_BYTES} client bytes into a sealed memfd and passes 1 fd; both paths write {} output bytes.",
        OUTPUT_FRAME_BYTES
    );

    assert_eq!(mono_lat.n, FRAMES);
    assert_eq!(split_lat.n, FRAMES);
    // Per-frame accounting: one Present (1 fd) + one Presented per healthy frame.
    assert_eq!(
        split.snapshots_created, FRAMES as u64,
        "expected one snapshot per frame"
    );
    assert_eq!(
        split.snapshot_bytes,
        (FRAMES * SNAPSHOT_BYTES) as u64,
        "unexpected snapshot copy volume"
    );
    assert_eq!(
        split.ipc_messages, FRAMES as u64,
        "expected one authority Present per frame"
    );
    assert_eq!(
        split.ipc_fds, FRAMES as u64,
        "expected one descriptor transfer per frame"
    );
    if ratio <= 1.05 {
        println!("bench: split_cpu_budget_5pct=PASS overhead_pct={overhead_pct:.1}");
    } else {
        println!(
            "bench: split_cpu_budget_5pct=FAIL overhead_pct={overhead_pct:.1} (software SHM snapshot path; accelerated path unmeasured)"
        );
    }
}
