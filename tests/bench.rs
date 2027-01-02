//! Same-backend benchmark over the identical 160x120 XRGB fixture layer
//! composed into the 320x240 headless output:
//!
//! 1. `direct`: one process loops fixture -> compose -> output write. No
//!    Wayland client, protocol, snapshot or recovery contract.
//! 2. `wayland_monolithic`: the real Wayland client + the same session
//!    authority/protocol/snapshot/callback code, but with the benchmark-only
//!    in-process presenter (`--bench-in-process-presenter`). Authority-owned
//!    snapshots are stored in memory; there is no worker process, memfd
//!    sealing/import, descriptor transfer or IPC.
//! 3. `wayland_split_*`: the real Wayland client + authority + separate worker
//!    process over SOCK_SEQPACKET, with selectable snapshot transport:
//!    - `copy`: sealed memfd per frame, worker reads into a reused buffer;
//!    - `mapped`: direct mapped memfd copy, per-frame read-only worker mapping;
//!    - `arena`: persistent authority-owned snapshot arena, worker mapped once,
//!      `(offset, len)` slices with zero per-frame descriptors or memfd.
//!
//! Comparing each split path against `wayland_monolithic` isolates the cost of
//! the process boundary for that transport on this software SHM path. Child
//! CPU is the sum of `/proc/<pid>/task/*/schedstat` runtime nanoseconds (ns
//! resolution; falls back to `/proc/<pid>/stat` 10 ms ticks if unavailable),
//! with `/proc/<pid>/stat` ticks and minor faults and `/proc/<pid>/status`
//! context switches recorded alongside for cross-check. Client-side CPU uses
//! CLOCK_PROCESS_CPUTIME_ID and includes the test harness's Wayland polling.
//!
//! Honest scope: headless software backend, file-backed output, bounded lab
//! container, one run per invocation. Not GPU/DRM evidence and not a
//! production SLO.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

use common::{
    expected_empty_output, expected_output, expected_solid_scene, fixture_pixels, parse_wm_layout,
    FixtureClient, PipelinedClient, SessionProc, SolidLayer, WmFixtureClient, WmPipelinedClient,
    FIXTURE_HEIGHT, FIXTURE_WIDTH,
};
use pikes::arena::{SlotAllocator, ARENA_PAGE};
use pikes::backend::software::{compose_views_into, layer_rect, FrameComposer, LayerView};
use pikes::core::journal::{Journal, JournalEvent, JOURNAL_CAPACITY};
use pikes::core::{
    ConnectionId, Effect, Event, Layer, PixelFormat, SessionCore, SnapshotId, SurfaceKey,
    WorkerEpoch, WorkerPhase, OUTPUT_HEIGHT, OUTPUT_WIDTH,
};
use pikes::ipc::{decode_message, encode_message_into, LayerMeta, Message};
use pikes::output::{
    create_output_file, FrameWriterState, OutputHeader, OUTPUT_FORMAT_XRGB8888, OUTPUT_VERSION,
};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::process::Signal;

const WARMUP: usize = 200;
const FRAMES: usize = 5000;
const T: Duration = Duration::from_secs(10);
const SNAPSHOT_BYTES: usize = (FIXTURE_WIDTH * FIXTURE_HEIGHT * 4) as usize;
const OUTPUT_FRAME_BYTES: usize = (OUTPUT_WIDTH * OUTPUT_HEIGHT * 4) as usize + 64;
const FRAME_CYCLE: u32 = 250;

fn budget_value(key: &str) -> u64 {
    let text = include_str!("../lab/budgets.env");
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((name, value)) = line.split_once('=') {
            if name.trim() == key {
                return value
                    .trim()
                    .parse::<u64>()
                    .unwrap_or_else(|_| panic!("invalid budget {key}"));
            }
        }
    }
    panic!("missing budget {key}");
}

fn frame_for(i: usize) -> u32 {
    (i as u32 % FRAME_CYCLE) + 1
}

fn process_cpu_ns() -> u64 {
    let ts = rustix::time::clock_gettime(rustix::time::ClockId::ProcessCPUTime);
    (ts.tv_sec as u64)
        .saturating_mul(1_000_000_000)
        .saturating_add(ts.tv_nsec as u64)
}

/// utime + stime in clock ticks (USER_HZ = 100 on the lab kernel).
fn proc_cpu_ticks(pid: u32) -> u64 {
    if pid == 0 {
        return 0;
    }
    let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return 0;
    };
    let Some(close) = stat.rfind(')') else {
        return 0;
    };
    let fields: Vec<&str> = stat[close + 1..].split_whitespace().collect();
    let utime: u64 = fields.get(11).and_then(|v| v.parse().ok()).unwrap_or(0);
    let stime: u64 = fields.get(12).and_then(|v| v.parse().ok()).unwrap_or(0);
    utime.saturating_add(stime)
}

fn proc_status_kv(pid: u32, key: &str) -> u64 {
    if pid == 0 {
        return 0;
    }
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
    if pid == 0 {
        return 0;
    }
    fs::read_dir(format!("/proc/{pid}/fd"))
        .map(|rd| rd.count())
        .unwrap_or(0)
}

/// Sum of per-task `schedstat` runtime nanoseconds under `/proc/<pid>/task`.
/// This is a high-resolution CPU clock for another process; `None` when the
/// kernel does not expose parseable schedstat entries.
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
    if seen == 0 {
        None
    } else {
        Some(total)
    }
}

fn pair_schedstat_ns(a: u32, b: u32) -> Option<u64> {
    let sa = proc_schedstat_ns(a)?;
    let sb = if b != 0 && b != a {
        proc_schedstat_ns(b)?
    } else {
        0
    };
    Some(sa.saturating_add(sb))
}

fn proc_minflt(pid: u32) -> u64 {
    if pid == 0 {
        return 0;
    }
    let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return 0;
    };
    let Some(close) = stat.rfind(')') else {
        return 0;
    };
    let fields: Vec<&str> = stat[close + 1..].split_whitespace().collect();
    // After `comm`: state=0 ... minflt=7, cminflt=8, majflt=9, cmajflt=10,
    // utime=11, stime=12.
    fields.get(7).and_then(|v| v.parse().ok()).unwrap_or(0)
}

fn proc_ctxt_switches(pid: u32) -> (u64, u64) {
    if pid == 0 {
        return (0, 0);
    }
    let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    let mut voluntary = 0u64;
    let mut nonvoluntary = 0u64;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("voluntary_ctxt_switches:") {
            voluntary = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("nonvoluntary_ctxt_switches:") {
            nonvoluntary = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
        }
    }
    (voluntary, nonvoluntary)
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
    }
}

struct DirectResult {
    latencies_ns: Vec<u64>,
    cpu_ns: u64,
}

fn run_direct() -> DirectResult {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join(format!("pikes-bench-direct-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("direct temp dir");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).expect("direct temp perms");
    let path = dir.join("direct.frame");
    let file = create_output_file(&path, OUTPUT_WIDTH, OUTPUT_HEIGHT).expect("direct output");
    let mut writer =
        FrameWriterState::new(&file, OUTPUT_WIDTH, OUTPUT_HEIGHT).expect("direct writer");
    let meta = layer_meta();
    let damage = layer_rect(&meta);
    let pid = std::process::id();
    let mut seq = 0u64;
    let mut composer = FrameComposer::new();

    for i in 0..WARMUP {
        seq += 1;
        let pixels = fixture_pixels(frame_for(i), FIXTURE_WIDTH, FIXTURE_HEIGHT);
        let view = LayerView {
            meta,
            pixels: &pixels,
        };
        let ok = if i == 0 {
            composer.full(OUTPUT_WIDTH, OUTPUT_HEIGHT, &[view])
        } else {
            composer.damage(OUTPUT_WIDTH, OUTPUT_HEIGHT, &[view], damage)
        };
        assert!(ok);
        let header = OutputHeader {
            version: OUTPUT_VERSION,
            format: OUTPUT_FORMAT_XRGB8888,
            width: OUTPUT_WIDTH,
            height: OUTPUT_HEIGHT,
            epoch: 1,
            seq,
            pid,
        };
        writer
            .write_frame(&file, &header, &composer.buffer)
            .expect("direct warmup write");
    }

    let cpu0 = process_cpu_ns();
    let mut latencies_ns = Vec::with_capacity(FRAMES);
    for i in 0..FRAMES {
        let start = Instant::now();
        seq += 1;
        let pixels = fixture_pixels(frame_for(WARMUP + i), FIXTURE_WIDTH, FIXTURE_HEIGHT);
        assert!(composer.damage(
            OUTPUT_WIDTH,
            OUTPUT_HEIGHT,
            &[LayerView {
                meta,
                pixels: &pixels,
            }],
            damage,
        ));
        let header = OutputHeader {
            version: OUTPUT_VERSION,
            format: OUTPUT_FORMAT_XRGB8888,
            width: OUTPUT_WIDTH,
            height: OUTPUT_HEIGHT,
            epoch: 1,
            seq,
            pid,
        };
        writer
            .write_frame(&file, &header, &composer.buffer)
            .expect("direct measured write");
        latencies_ns.push(start.elapsed().as_nanos() as u64);
    }
    let cpu_ns = process_cpu_ns().saturating_sub(cpu0);
    // Verify the incremental direct output equals the full-frame reference.
    let last_pixels = fixture_pixels(
        frame_for(WARMUP + FRAMES - 1),
        FIXTURE_WIDTH,
        FIXTURE_HEIGHT,
    );
    let mut oracle = vec![0u8; OUTPUT_FRAME_BYTES - 64];
    assert!(compose_views_into(
        &mut oracle,
        OUTPUT_WIDTH,
        OUTPUT_HEIGHT,
        &[LayerView {
            meta,
            pixels: &last_pixels,
        }],
    ));
    assert_eq!(
        composer.buffer, oracle,
        "direct incremental output must match full-frame oracle"
    );
    drop(file);
    let _ = fs::remove_dir_all(&dir);
    DirectResult {
        latencies_ns,
        cpu_ns,
    }
}

fn run_microbenchmarks() {
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let iters: usize = if cfg!(debug_assertions) { 500 } else { 20_000 };
    let meta = layer_meta();
    let damage = layer_rect(&meta);
    let pixels = fixture_pixels(1, FIXTURE_WIDTH, FIXTURE_HEIGHT);
    let view = LayerView {
        meta,
        pixels: &pixels,
    };

    let mut full_composer = FrameComposer::new();
    let t0 = process_cpu_ns();
    for _ in 0..iters {
        assert!(full_composer.full(OUTPUT_WIDTH, OUTPUT_HEIGHT, &[view]));
    }
    let full_ns = process_cpu_ns().saturating_sub(t0);

    let mut damage_composer = FrameComposer::new();
    assert!(damage_composer.full(OUTPUT_WIDTH, OUTPUT_HEIGHT, &[view]));
    let t0 = process_cpu_ns();
    for _ in 0..iters {
        assert!(damage_composer.damage(OUTPUT_WIDTH, OUTPUT_HEIGHT, &[view], damage));
    }
    let damage_ns = process_cpu_ns().saturating_sub(t0);

    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join(format!("pikes-bench-micro-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("micro temp dir");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).expect("micro temp perms");
    let path = dir.join("micro.frame");
    let file = create_output_file(&path, OUTPUT_WIDTH, OUTPUT_HEIGHT).expect("micro output");
    let mut writer =
        FrameWriterState::new(&file, OUTPUT_WIDTH, OUTPUT_HEIGHT).expect("micro writer");
    let pid = std::process::id();
    let mut seq = 0u64;
    let mut header = OutputHeader {
        version: OUTPUT_VERSION,
        format: OUTPUT_FORMAT_XRGB8888,
        width: OUTPUT_WIDTH,
        height: OUTPUT_HEIGHT,
        epoch: 1,
        seq: 0,
        pid,
    };

    let t0 = process_cpu_ns();
    for _ in 0..iters {
        seq += 1;
        header.seq = seq;
        writer
            .write_frame(&file, &header, &damage_composer.buffer)
            .expect("micro write");
    }
    let write_ns = process_cpu_ns().saturating_sub(t0);

    let mut combined_composer = FrameComposer::new();
    assert!(combined_composer.full(OUTPUT_WIDTH, OUTPUT_HEIGHT, &[view]));
    let t0 = process_cpu_ns();
    for _ in 0..iters {
        assert!(combined_composer.damage(OUTPUT_WIDTH, OUTPUT_HEIGHT, &[view], damage));
        seq += 1;
        header.seq = seq;
        writer
            .write_frame(&file, &header, &combined_composer.buffer)
            .expect("micro combined write");
    }
    let combined_ns = process_cpu_ns().saturating_sub(t0);
    drop(file);
    let _ = fs::remove_dir_all(&dir);

    let per_op = |ns: u64| ns as f64 / iters as f64;
    let full = per_op(full_ns);
    let damage = per_op(damage_ns);
    let write = per_op(write_ns);
    let combined = per_op(combined_ns);
    println!(
        "bench: micro_profile={profile} iterations={iters} fixture=160x120_xrgb_over_320x240_headless lab_software=1 (process CPU time per op)"
    );
    println!(
        "bench: micro_full_compose ns_per_op={full:.0} us_per_op={:.2}",
        full / 1000.0
    );
    println!(
        "bench: micro_damage_compose ns_per_op={damage:.0} us_per_op={:.2}",
        damage / 1000.0
    );
    println!(
        "bench: micro_write_frame ns_per_op={write:.0} us_per_op={:.2}",
        write / 1000.0
    );
    println!(
        "bench: micro_damage_plus_write ns_per_op={combined:.0} us_per_op={:.2}",
        combined / 1000.0
    );
}

struct PipelineResult {
    latencies_ns: Vec<u64>,
    total_cpu_ns: u64,
    bench_cpu_ns: u64,
    server_cpu_ns: u64,
    authority_sched_ns: Option<u64>,
    worker_sched_ns: Option<u64>,
    server_cpu_source: &'static str,
    server_cpu_ticks: u64,
    server_minflt: u64,
    server_voluntary_switches: u64,
    server_nonvoluntary_switches: u64,
    ipc_messages: u64,
    ipc_fds: u64,
    snapshots_created: u64,
    snapshot_bytes: u64,
    arena_free_bytes: u64,
    arena_allocations: u64,
    arena_retiring_slots: u64,
    idle_server_rss_kib: u64,
    idle_worker_rss_kib: u64,
    end_server_rss_kib: u64,
    end_worker_rss_kib: u64,
    end_server_fds: usize,
    end_worker_fds: usize,
    end_worker_threads: u64,
    in_process: bool,
}

fn run_wayland_pipeline(in_process: bool, transport: &str) -> PipelineResult {
    let mut sess = if in_process {
        SessionProc::launch_bench_in_process()
    } else if transport == "mapped" {
        SessionProc::launch_with_snapshot_transport("mapped")
    } else if transport == "arena" {
        SessionProc::launch_with_snapshot_transport("arena")
    } else {
        SessionProc::launch(1000, 3000, None)
    };
    sess.wait_epoch_running(1, T);
    let expected_presenter = if in_process { "in-process" } else { "worker" };
    assert_eq!(sess.status()["presenter"], expected_presenter);

    let idle_server_rss_kib = sess.rss_kib();
    let initial_worker_pid = sess.worker_pid();
    let idle_worker_rss_kib = proc_status_kv(initial_worker_pid, "VmRSS:");

    let mut client = FixtureClient::connect(&sess.socket_path).expect("bench client connect");
    for i in 0..WARMUP {
        client
            .commit_frame(frame_for(i), T)
            .expect("pipeline warmup commit");
    }
    let worker_pid = sess.worker_pid();
    assert_eq!(
        worker_pid, initial_worker_pid,
        "worker changed during warmup"
    );
    let before = sess.status();
    let before_ipc: u64 = before["ipc_messages"].parse().unwrap_or(0);
    let before_fds: u64 = before["ipc_fds_passed"].parse().unwrap_or(0);
    let before_created: u64 = before["snapshots_created"].parse().unwrap_or(0);
    let before_bytes: u64 = before["snapshot_bytes_copied"].parse().unwrap_or(0);

    let bench_cpu0 = process_cpu_ns();
    let server_ticks0 = proc_cpu_ticks(sess.pid) + proc_cpu_ticks(worker_pid);
    let server_sched0 = pair_schedstat_ns(sess.pid, worker_pid);
    let authority_sched0 = proc_schedstat_ns(sess.pid);
    let worker_sched0 = if worker_pid != 0 && worker_pid != sess.pid {
        proc_schedstat_ns(worker_pid)
    } else {
        Some(0)
    };
    let server_minflt0 = proc_minflt(sess.pid) + proc_minflt(worker_pid);
    let (vol0, nonvol0) = proc_ctxt_switches(sess.pid);
    let (wvol0, wnonvol0) = proc_ctxt_switches(worker_pid);
    let mut latencies_ns = Vec::with_capacity(FRAMES);
    let mut last_frame = 0;
    for i in 0..FRAMES {
        let frame = frame_for(WARMUP + i);
        last_frame = frame;
        let start = Instant::now();
        client
            .commit_frame(frame, T)
            .expect("pipeline measured commit");
        latencies_ns.push(start.elapsed().as_nanos() as u64);
    }
    let bench_cpu_ns = process_cpu_ns().saturating_sub(bench_cpu0);
    let server_ticks1 = proc_cpu_ticks(sess.pid) + proc_cpu_ticks(worker_pid);
    let server_ticks = server_ticks1.saturating_sub(server_ticks0);
    let server_cpu_ns_ticks = server_ticks.saturating_mul(10_000_000);
    let server_sched1 = pair_schedstat_ns(sess.pid, worker_pid);
    let (server_cpu_ns, server_cpu_source) = match (server_sched0, server_sched1) {
        (Some(a), Some(b)) if b >= a => (b - a, "schedstat_ns"),
        _ => (server_cpu_ns_ticks, "proc_ticks_10ms"),
    };
    let authority_sched_ns = match (authority_sched0, proc_schedstat_ns(sess.pid)) {
        (Some(a), Some(b)) if b >= a => Some(b - a),
        _ => None,
    };
    let worker_sched_ns = match (worker_sched0, proc_schedstat_ns(worker_pid)) {
        (Some(a), Some(b)) if b >= a => Some(b - a),
        _ => None,
    };
    let server_minflt =
        (proc_minflt(sess.pid) + proc_minflt(worker_pid)).saturating_sub(server_minflt0);
    let (vol1, nonvol1) = proc_ctxt_switches(sess.pid);
    let (wvol1, wnonvol1) = proc_ctxt_switches(worker_pid);
    let server_voluntary_switches = vol1
        .saturating_sub(vol0)
        .saturating_add(wvol1.saturating_sub(wvol0));
    let server_nonvoluntary_switches = nonvol1
        .saturating_sub(nonvol0)
        .saturating_add(wnonvol1.saturating_sub(wnonvol0));

    assert_eq!(sess.worker_pid(), worker_pid, "worker changed during bench");
    let end = sess.status();
    assert_eq!(end["presenter"], expected_presenter);
    assert_eq!(end["accepted_connections"], "1");
    assert_eq!(end["active_connections"], "1");
    assert_eq!(end["stale_rejected"], "0");
    assert_eq!(end["duplicates_ignored"], "0");
    // Pixel oracle for the final frame.
    sess.wait_output(1, last_frame, T);

    let end_server_rss_kib = sess.rss_kib();
    let end_worker_rss_kib = proc_status_kv(worker_pid, "VmRSS:");
    let end_server_fds = sess.fd_count();
    let end_worker_fds = proc_fd_count(worker_pid);
    let end_worker_threads = proc_status_kv(worker_pid, "Threads:");
    let result = PipelineResult {
        latencies_ns,
        total_cpu_ns: bench_cpu_ns.saturating_add(server_cpu_ns),
        bench_cpu_ns,
        server_cpu_ns,
        authority_sched_ns,
        worker_sched_ns,
        server_cpu_source,
        server_cpu_ticks: server_ticks,
        server_minflt,
        server_voluntary_switches,
        server_nonvoluntary_switches,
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
        arena_free_bytes: end["arena_free_bytes"].parse().unwrap_or(0),
        arena_allocations: end["arena_allocations"].parse().unwrap_or(0),
        arena_retiring_slots: end["arena_retiring_slots"].parse().unwrap_or(0),
        idle_server_rss_kib,
        idle_worker_rss_kib,
        end_server_rss_kib,
        end_worker_rss_kib,
        end_server_fds,
        end_worker_fds,
        end_worker_threads,
        in_process,
    };
    assert!(end_server_fds > 0);
    sess.quit();
    result
}

fn print_latencies(label: &str, lat: &Stats) {
    println!(
        "bench: {label} latency_us p50={:.1} p95={:.1} p99={:.1} max={:.1} mean={:.1}",
        lat.p50_us, lat.p95_us, lat.p99_us, lat.max_us, lat.mean_us
    );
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
    run_microbenchmarks();
    let direct = run_direct();
    let mono = run_wayland_pipeline(true, "memory");
    let split_copy = run_wayland_pipeline(false, "copy");
    let split_mapped = run_wayland_pipeline(false, "mapped");
    let split_arena = run_wayland_pipeline(false, "arena");

    let direct_lat = stats_us(&direct.latencies_ns);
    let mono_lat = stats_us(&mono.latencies_ns);
    let split_copy_lat = stats_us(&split_copy.latencies_ns);
    let split_mapped_lat = stats_us(&split_mapped.latencies_ns);
    let split_arena_lat = stats_us(&split_arena.latencies_ns);
    let direct_cpu = direct.cpu_ns as f64 / FRAMES as f64 / 1000.0;
    let mono_cpu = mono.total_cpu_ns as f64 / FRAMES as f64 / 1000.0;
    let split_copy_cpu = split_copy.total_cpu_ns as f64 / FRAMES as f64 / 1000.0;
    let split_mapped_cpu = split_mapped.total_cpu_ns as f64 / FRAMES as f64 / 1000.0;
    let split_arena_cpu = split_arena.total_cpu_ns as f64 / FRAMES as f64 / 1000.0;
    let overhead = |cpu: f64| -> (f64, f64) {
        let ratio = if mono_cpu > 0.0 { cpu / mono_cpu } else { 0.0 };
        (ratio, (ratio - 1.0) * 100.0)
    };
    let (copy_ratio, copy_pct) = overhead(split_copy_cpu);
    let (mapped_ratio, mapped_pct) = overhead(split_mapped_cpu);
    let (arena_ratio, arena_pct) = overhead(split_arena_cpu);
    let mono_vs_direct_ratio = if direct_cpu > 0.0 {
        mono_cpu / direct_cpu
    } else {
        0.0
    };

    print_latencies("direct", &direct_lat);
    print_latencies("wayland_monolithic", &mono_lat);
    print_latencies("wayland_split_copy", &split_copy_lat);
    print_latencies("wayland_split_mapped", &split_mapped_lat);
    print_latencies("wayland_split_arena", &split_arena_lat);

    println!(
        "bench: direct cpu_us_per_frame={:.2} (no protocol/snapshot/recovery)",
        direct_cpu
    );
    println!(
        "bench: wayland_monolithic cpu_us_per_frame={:.2} client={:.2} server={:.2} server_cpu_source={} server_ticks_10ms={} minflt={} vol_ctx={} nonvol_ctx={} ratio_vs_direct={:.2}x memory_kib idle_server={} end_server={} end_server_fds={}",
        mono_cpu,
        mono.bench_cpu_ns as f64 / FRAMES as f64 / 1000.0,
        mono.server_cpu_ns as f64 / FRAMES as f64 / 1000.0,
        mono.server_cpu_source,
        mono.server_cpu_ticks,
        mono.server_minflt,
        mono.server_voluntary_switches,
        mono.server_nonvoluntary_switches,
        mono_vs_direct_ratio,
        mono.idle_server_rss_kib,
        mono.end_server_rss_kib,
        mono.end_server_fds
    );
    let print_split = |label: &str, r: &PipelineResult, cpu: f64| {
        println!(
            "bench: {label} cpu_us_per_frame={:.2} client={:.2} authority_plus_worker={:.2} authority={:.2} worker={:.2} server_cpu_source={} server_ticks_10ms={} minflt={} vol_ctx={} nonvol_ctx={} memory_kib idle_authority={} idle_worker={} end_authority={} end_worker={} end_authority_fds={} end_worker_fds={} end_worker_threads={} arena_free_bytes={} arena_allocations={} arena_retiring_slots={}",
            cpu,
            r.bench_cpu_ns as f64 / FRAMES as f64 / 1000.0,
            r.server_cpu_ns as f64 / FRAMES as f64 / 1000.0,
            r.authority_sched_ns.unwrap_or(0) as f64 / FRAMES as f64 / 1000.0,
            r.worker_sched_ns.unwrap_or(0) as f64 / FRAMES as f64 / 1000.0,
            r.server_cpu_source,
            r.server_cpu_ticks,
            r.server_minflt,
            r.server_voluntary_switches,
            r.server_nonvoluntary_switches,
            r.idle_server_rss_kib,
            r.idle_worker_rss_kib,
            r.end_server_rss_kib,
            r.end_worker_rss_kib,
            r.end_server_fds,
            r.end_worker_fds,
            r.end_worker_threads,
            r.arena_free_bytes,
            r.arena_allocations,
            r.arena_retiring_slots
        );
    };
    print_split("wayland_split_copy", &split_copy, split_copy_cpu);
    print_split("wayland_split_mapped", &split_mapped, split_mapped_cpu);
    print_split("wayland_split_arena", &split_arena, split_arena_cpu);
    println!(
        "bench: split_copy_vs_wayland_monolithic cpu_ratio={:.2}x overhead_pct={:.1} p50_us_split={:.1} p50_us_mono={:.1}",
        copy_ratio, copy_pct, split_copy_lat.p50_us, mono_lat.p50_us
    );
    println!(
        "bench: split_mapped_vs_wayland_monolithic cpu_ratio={:.2}x overhead_pct={:.1} p50_us_split={:.1} p50_us_mono={:.1}",
        mapped_ratio, mapped_pct, split_mapped_lat.p50_us, mono_lat.p50_us
    );
    println!(
        "bench: split_arena_vs_wayland_monolithic cpu_ratio={:.2}x overhead_pct={:.1} p50_us_split={:.1} p50_us_mono={:.1}",
        arena_ratio, arena_pct, split_arena_lat.p50_us, mono_lat.p50_us
    );
    println!(
        "bench: ipc_per_frame split_copy: authority_sends={:.2} (Present; +1 Presented reply by protocol) authority_fds_passed={:.2}; split_mapped: authority_sends={:.2} authority_fds_passed={:.2}; split_arena: authority_sends={:.2} authority_fds_passed={:.2}; monolithic: ipc_messages={:.2} ipc_fds={:.2}",
        split_copy.ipc_messages as f64 / FRAMES as f64,
        split_copy.ipc_fds as f64 / FRAMES as f64,
        split_mapped.ipc_messages as f64 / FRAMES as f64,
        split_mapped.ipc_fds as f64 / FRAMES as f64,
        split_arena.ipc_messages as f64 / FRAMES as f64,
        split_arena.ipc_fds as f64 / FRAMES as f64,
        mono.ipc_messages as f64 / FRAMES as f64,
        mono.ipc_fds as f64 / FRAMES as f64
    );
    println!(
        "bench: snapshots_per_frame snapshot_bytes_copied: monolithic={:.0} split_copy={:.0} split_mapped={:.0} split_arena={:.0} (all {SNAPSHOT_BYTES}/frame); worker_output_bytes_written={OUTPUT_FRAME_BYTES} (header 64 + pixels)",
        mono.snapshot_bytes as f64 / FRAMES as f64,
        split_copy.snapshot_bytes as f64 / FRAMES as f64,
        split_mapped.snapshot_bytes as f64 / FRAMES as f64,
        split_arena.snapshot_bytes as f64 / FRAMES as f64
    );
    println!(
        "bench: scope: direct = no Wayland/snapshot; wayland_monolithic = real client + same authority/protocol/snapshot/callback/composition/output, in-process memory snapshots, no worker/IPC/memfd/fd-pass; split_copy = copy-to-Vec + memfd write + worker read into reused buffer; split_mapped = direct mapped memfd copy + read-only worker mapping; split_arena = single copy into persistent authority arena slot, worker mapped once, offset/len slices, zero per-frame memfd/mapping/fd. All include the same real client/protocol/snapshot copy/composition/output."
    );

    assert_eq!(direct_lat.n, FRAMES);
    assert_eq!(mono_lat.n, FRAMES);
    assert_eq!(split_copy_lat.n, FRAMES);
    assert_eq!(split_mapped_lat.n, FRAMES);
    assert_eq!(split_arena_lat.n, FRAMES);
    for (name, r) in [
        ("monolithic", &mono),
        ("split_copy", &split_copy),
        ("split_mapped", &split_mapped),
        ("split_arena", &split_arena),
    ] {
        assert_eq!(
            r.snapshots_created, FRAMES as u64,
            "{name}: expected one snapshot per frame"
        );
        assert_eq!(
            r.snapshot_bytes,
            (FRAMES * SNAPSHOT_BYTES) as u64,
            "{name}: unexpected snapshot copy volume"
        );
    }
    assert!(mono.in_process);
    assert_eq!(mono.ipc_messages, 0, "in-process must not use worker IPC");
    assert_eq!(mono.ipc_fds, 0, "in-process must not pass descriptors");
    for (name, r, expect_fds) in [
        ("split_copy", &split_copy, FRAMES as u64),
        ("split_mapped", &split_mapped, FRAMES as u64),
        ("split_arena", &split_arena, 0),
    ] {
        assert_eq!(
            r.ipc_messages, FRAMES as u64,
            "{name}: expected one authority Present per frame"
        );
        assert_eq!(
            r.ipc_fds, expect_fds,
            "{name}: unexpected descriptor transfer volume"
        );
    }
    // arena_allocations is cumulative over the session, including warmup frames.
    assert_eq!(
        split_arena.arena_allocations,
        (WARMUP + FRAMES) as u64,
        "arena should allocate one slot per frame including warmup"
    );
    assert_eq!(
        split_arena.arena_retiring_slots, 0,
        "no arena slot may remain quarantined after acks"
    );
    assert!(
        split_arena.arena_free_bytes >= SNAPSHOT_BYTES as u64,
        "arena free space collapsed: {}",
        split_arena.arena_free_bytes
    );
    assert_eq!(split_copy.arena_free_bytes, 0);
    assert_eq!(split_mapped.arena_free_bytes, 0);
    let arena_minflt_budget = budget_value("STEADY_STATE_MINFLT_ARENA_BUDGET");
    assert!(
        split_arena.server_minflt <= arena_minflt_budget,
        "steady-state arena minflt={} exceeds budget {arena_minflt_budget}",
        split_arena.server_minflt
    );
    println!(
        "bench: steady_state_allocation_budget profile={} arena_minflt={} arena_minflt_budget={} arena_allocations={} expected_arena_slots={} arena_retiring_slots={} snapshot_bytes={} expected_snapshot_bytes={} PASS",
        profile_name(),
        split_arena.server_minflt,
        arena_minflt_budget,
        split_arena.arena_allocations,
        WARMUP + FRAMES,
        split_arena.arena_retiring_slots,
        split_arena.snapshot_bytes,
        FRAMES * SNAPSHOT_BYTES
    );
    let best_ratio = copy_ratio.min(mapped_ratio).min(arena_ratio);
    let best_pct = copy_pct.min(mapped_pct).min(arena_pct);
    if best_ratio <= 1.05 {
        println!(
            "bench: split_cpu_budget_5pct=PASS overhead_pct={best_pct:.1} (best transport vs equivalent Wayland monolithic baseline)"
        );
    } else {
        println!(
            "bench: split_cpu_budget_5pct=FAIL overhead_pct={best_pct:.1} (copy={copy_pct:.1}, mapped={mapped_pct:.1}, arena={arena_pct:.1}; vs equivalent Wayland monolithic baseline; software SHM path)"
        );
    }
}

// ---------------------------------------------------------------------------
// P7 workload court: pipelined clients, occlusion, idle, recovery,
// saturation/backpressure and nanosecond primitives.
// ---------------------------------------------------------------------------

fn profile_name() -> &'static str {
    if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    }
}

fn frames_for(start: usize, count: usize) -> Vec<u32> {
    (0..count).map(|i| frame_for(start + i)).collect()
}

#[derive(Clone, Copy)]
struct ProcSample {
    client_cpu_ns: u64,
    server_sched_ns: Option<u64>,
    server_ticks: u64,
    server_minflt: u64,
    server_vol: u64,
    server_nonvol: u64,
}

fn proc_sample(sess: &SessionProc, worker_pid: u32) -> ProcSample {
    let (vol, nonvol) = proc_ctxt_switches(sess.pid);
    let (wvol, wnonvol) = proc_ctxt_switches(worker_pid);
    ProcSample {
        client_cpu_ns: process_cpu_ns(),
        server_sched_ns: pair_schedstat_ns(sess.pid, worker_pid),
        server_ticks: proc_cpu_ticks(sess.pid).saturating_add(proc_cpu_ticks(worker_pid)),
        server_minflt: proc_minflt(sess.pid).saturating_add(proc_minflt(worker_pid)),
        server_vol: vol.saturating_add(wvol),
        server_nonvol: nonvol.saturating_add(wnonvol),
    }
}

struct WindowSample {
    wall: Duration,
    client_cpu_ns: u64,
    server_cpu_ns: u64,
    server_cpu_source: &'static str,
    server_ticks: u64,
    server_minflt: u64,
    server_vol: u64,
    server_nonvol: u64,
}

fn window_delta(before: ProcSample, after: ProcSample, wall: Duration) -> WindowSample {
    let server_ticks = after.server_ticks.saturating_sub(before.server_ticks);
    let ticks_ns = server_ticks.saturating_mul(10_000_000);
    let (server_cpu_ns, server_cpu_source) = match (before.server_sched_ns, after.server_sched_ns) {
        (Some(a), Some(b)) if b >= a => (b - a, "schedstat_ns"),
        _ => (ticks_ns, "proc_ticks_10ms"),
    };
    WindowSample {
        wall,
        client_cpu_ns: after.client_cpu_ns.saturating_sub(before.client_cpu_ns),
        server_cpu_ns,
        server_cpu_source,
        server_ticks,
        server_minflt: after.server_minflt.saturating_sub(before.server_minflt),
        server_vol: after.server_vol.saturating_sub(before.server_vol),
        server_nonvol: after.server_nonvol.saturating_sub(before.server_nonvol),
    }
}

fn launch_bench_session(in_process: bool, transport: &str) -> SessionProc {
    if in_process {
        SessionProc::launch_bench_in_process()
    } else if transport == "arena" {
        SessionProc::launch_with_snapshot_transport("arena")
    } else if transport == "mapped" {
        SessionProc::launch_with_snapshot_transport("mapped")
    } else {
        SessionProc::launch(1000, 3000, None)
    }
}

struct DriverOutcome {
    wall: Duration,
    latencies_ns: Vec<u64>,
    frames: usize,
}

fn poll_clients(clients: &[PipelinedClient], timeout: Duration) -> Result<Vec<bool>, String> {
    let ts = Timespec {
        tv_sec: timeout.as_secs() as i64,
        tv_nsec: timeout.subsec_nanos() as i64,
    };
    let mut pfds: Vec<PollFd<'_>> = clients
        .iter()
        .map(|c| {
            PollFd::new(
                c.connection(),
                PollFlags::IN | PollFlags::HUP | PollFlags::ERR,
            )
        })
        .collect();
    let polled = poll(&mut pfds, Some(&ts)).map_err(|e| format!("poll: {e}"))?;
    if polled == 0 {
        return Ok(vec![false; clients.len()]);
    }
    Ok(pfds
        .iter()
        .map(|p| {
            p.revents()
                .intersects(PollFlags::IN | PollFlags::HUP | PollFlags::ERR)
        })
        .collect())
}

/// Round-robin single driver loop: submit a frame whenever a client has a
/// released buffer, dispatch/poll for callbacks and releases, and stop only
/// after every submitted frame has both completed its callback and released
/// its buffer. Never waits for one callback before submitting the next.
fn drive_pipelined(
    clients: &mut [PipelinedClient],
    batches: &[Vec<u32>],
    timeout: Duration,
) -> Result<DriverOutcome, String> {
    assert_eq!(clients.len(), batches.len());
    let n = clients.len();
    let lat_start: Vec<usize> = clients.iter().map(|c| c.latencies_ns().len()).collect();
    let mut next_idx = vec![0usize; n];
    let deadline = Instant::now() + timeout;
    let wall_start = Instant::now();
    let mut cursor = 0usize;
    loop {
        for c in clients.iter_mut() {
            c.dispatch_pending_and_absorb()?;
        }
        for _ in 0..n {
            let i = cursor % n;
            cursor = cursor.wrapping_add(1);
            if next_idx[i] < batches[i].len() && clients[i].has_free_buffer() {
                let frame = batches[i][next_idx[i]];
                clients[i].submit(frame)?;
                next_idx[i] += 1;
            }
        }
        let all_submitted = (0..n).all(|i| next_idx[i] == batches[i].len());
        if all_submitted
            && clients
                .iter()
                .all(|c| c.pending_callbacks() == 0 && !c.has_in_use_buffers())
        {
            break;
        }
        let can_submit_more =
            (0..n).any(|i| next_idx[i] < batches[i].len() && clients[i].has_free_buffer());
        if can_submit_more {
            continue;
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(format!(
                "pipelined driver timeout: submitted={next_idx:?} pending={:?}",
                clients
                    .iter()
                    .map(|c| c.pending_callbacks())
                    .collect::<Vec<_>>()
            ));
        }
        let slice = deadline
            .saturating_duration_since(now)
            .min(Duration::from_millis(20));
        let ready = poll_clients(clients, slice)?;
        for (i, is_ready) in ready.into_iter().enumerate() {
            if is_ready {
                clients[i].read_now()?;
            }
        }
    }
    let wall = wall_start.elapsed();
    for c in clients.iter_mut() {
        c.dispatch_pending_and_absorb()?;
    }
    let latencies_ns: Vec<u64> = clients
        .iter()
        .enumerate()
        .flat_map(|(i, c)| c.latencies_ns()[lat_start[i]..].iter().copied())
        .collect();
    let frames = batches.iter().map(|b| b.len()).sum();
    Ok(DriverOutcome {
        wall,
        latencies_ns,
        frames,
    })
}

/// Submit a pipelined batch without waiting for callbacks; wait only until
/// every submitted buffer has been released by the authority.
fn submit_pipelined_release_only(
    clients: &mut [PipelinedClient],
    batches: &[Vec<u32>],
    timeout: Duration,
) -> Result<Duration, String> {
    assert_eq!(clients.len(), batches.len());
    let n = clients.len();
    let start_release: Vec<u64> = clients.iter().map(|c| c.release_total()).collect();
    let start_submitted: Vec<u64> = clients.iter().map(|c| c.submitted_frames()).collect();
    let mut next_idx = vec![0usize; n];
    let deadline = Instant::now() + timeout;
    let wall_start = Instant::now();
    let mut cursor = 0usize;
    loop {
        for c in clients.iter_mut() {
            c.dispatch_pending_and_absorb()?;
        }
        for _ in 0..n {
            let i = cursor % n;
            cursor = cursor.wrapping_add(1);
            if next_idx[i] < batches[i].len() && clients[i].has_free_buffer() {
                clients[i].submit(batches[i][next_idx[i]])?;
                next_idx[i] += 1;
            }
        }
        let all_submitted = (0..n).all(|i| next_idx[i] == batches[i].len());
        let all_released = (0..n).all(|i| {
            let submitted = clients[i].submitted_frames() - start_submitted[i];
            let released = clients[i].release_total() - start_release[i];
            submitted == batches[i].len() as u64 && released == submitted
        });
        if all_submitted && all_released {
            break;
        }
        let can_submit_more =
            (0..n).any(|i| next_idx[i] < batches[i].len() && clients[i].has_free_buffer());
        if can_submit_more {
            continue;
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(format!(
                "release-only timeout: submitted={next_idx:?} in_use={:?}",
                clients
                    .iter()
                    .map(|c| c.has_in_use_buffers())
                    .collect::<Vec<_>>()
            ));
        }
        let slice = deadline
            .saturating_duration_since(now)
            .min(Duration::from_millis(20));
        let ready = poll_clients(clients, slice)?;
        for (i, is_ready) in ready.into_iter().enumerate() {
            if is_ready {
                clients[i].read_now()?;
            }
        }
    }
    Ok(wall_start.elapsed())
}

struct WorkloadMetrics {
    mode: &'static str,
    transport: &'static str,
    frames: usize,
    window: WindowSample,
    latencies_ns: Vec<u64>,
    idle_server_rss_kib: u64,
    idle_worker_rss_kib: u64,
    end_server_rss_kib: u64,
    end_worker_rss_kib: u64,
    end_server_fds: usize,
    end_worker_fds: usize,
    accepted_connections: u64,
    active_connections: u64,
    rejected_commits: u64,
    workers_spawned: u64,
    worker_pid: u32,
    arena_retiring_slots: u64,
}

fn print_pipelined_mode(workload: &str, m: &WorkloadMetrics) {
    let lat = stats_us(&m.latencies_ns);
    let frames = m.frames.max(1) as f64;
    let wall_s = m.window.wall.as_secs_f64().max(1e-9);
    let fps = m.frames as f64 / wall_s;
    let client_us = m.window.client_cpu_ns as f64 / frames / 1000.0;
    let server_us = m.window.server_cpu_ns as f64 / frames / 1000.0;
    let total_us = client_us + server_us;
    println!(
        "bench: {workload} mode={} transport={} profile={} frames={} wall_ms={:.1} frames_per_sec={:.1} total_cpu_us_per_frame={:.2} client_cpu_us_per_frame={:.2} authority_plus_worker_cpu_us_per_frame={:.2} server_cpu_source={} server_ticks_10ms={} minflt={} voluntary_ctx_per_frame={:.3} nonvoluntary_ctx_per_frame={:.3} idle_authority_rss_kib={} idle_worker_rss_kib={} end_authority_rss_kib={} end_worker_rss_kib={} end_authority_fds={} end_worker_fds={} accepted_connections={} active_connections={} rejected_commits={} workers_spawned={} worker_pid={} arena_retiring_slots={}",
        m.mode,
        m.transport,
        profile_name(),
        m.frames,
        m.window.wall.as_secs_f64() * 1000.0,
        fps,
        total_us,
        client_us,
        server_us,
        m.window.server_cpu_source,
        m.window.server_ticks,
        m.window.server_minflt,
        m.window.server_vol as f64 / frames,
        m.window.server_nonvol as f64 / frames,
        m.idle_server_rss_kib,
        m.idle_worker_rss_kib,
        m.end_server_rss_kib,
        m.end_worker_rss_kib,
        m.end_server_fds,
        m.end_worker_fds,
        m.accepted_connections,
        m.active_connections,
        m.rejected_commits,
        m.workers_spawned,
        m.worker_pid,
        m.arena_retiring_slots
    );
    println!(
        "bench: {workload} mode={} latency_us p50={:.1} p95={:.1} p99={:.1} max={:.1} mean={:.1}",
        m.mode, lat.p50_us, lat.p95_us, lat.p99_us, lat.max_us, lat.mean_us
    );
}

fn run_workload2_case(in_process: bool, transport: &'static str) -> WorkloadMetrics {
    let mode = if in_process {
        "monolithic_control"
    } else {
        "split_arena"
    };
    let mut sess = launch_bench_session(in_process, transport);
    sess.wait_epoch_running(1, T);
    assert_eq!(
        sess.status()["presenter"],
        if in_process { "in-process" } else { "worker" }
    );
    let idle_server_rss_kib = sess.rss_kib();
    let worker_pid = sess.worker_pid();
    let idle_worker_rss_kib = proc_status_kv(worker_pid, "VmRSS:");

    let mut clients = vec![
        PipelinedClient::connect(&sess.socket_path, 4).expect("workload2 client 0"),
        PipelinedClient::connect(&sess.socket_path, 4).expect("workload2 client 1"),
    ];
    let warm = if cfg!(debug_assertions) { 2 } else { 8 };
    let warm_batches = vec![frames_for(0, warm), frames_for(50, warm)];
    drive_pipelined(&mut clients, &warm_batches, T).expect("workload2 warmup");
    sess.wait_status(
        |s| s["in_flight"] == "0" && s["pending_callbacks"] == "0",
        T,
        "workload2 warmup quiescent",
    );
    let warm_top_last = *warm_batches[1].last().expect("warm last frame");
    sess.wait_output(1, warm_top_last, T);

    let before_status = sess.status();
    let ids_before = before_status["active_connection_ids"].clone();
    let workers_before: u64 = before_status["workers_spawned"].parse().unwrap_or(0);
    let rejected_before: u64 = before_status["rejected_commits"].parse().unwrap_or(0);
    assert_eq!(before_status["accepted_connections"], "2");
    assert_eq!(before_status["active_connections"], "2");
    assert_eq!(sess.worker_pid(), worker_pid);

    let fpc = if cfg!(debug_assertions) { 16 } else { 1000 };
    let batches = vec![frames_for(200, fpc), frames_for(1000, fpc)];
    let before = proc_sample(&sess, worker_pid);
    let outcome = drive_pipelined(&mut clients, &batches, T).expect("workload2 measured");
    let after = proc_sample(&sess, worker_pid);
    let window = window_delta(before, after, outcome.wall);

    assert_eq!(
        sess.worker_pid(),
        worker_pid,
        "worker changed during workload"
    );
    let end = sess.status();
    assert_eq!(
        end["workers_spawned"],
        workers_before.to_string(),
        "worker restarted during workload"
    );
    assert_eq!(end["accepted_connections"], "2");
    assert_eq!(end["active_connections"], "2");
    assert_eq!(end["active_connection_ids"], ids_before);
    assert_eq!(end["stale_rejected"], "0");
    assert_eq!(end["duplicates_ignored"], "0");
    assert_eq!(end["in_flight"], "0");
    assert_eq!(end["pending_callbacks"], "0");
    let rejected_commits = end["rejected_commits"]
        .parse::<u64>()
        .unwrap_or(0)
        .saturating_sub(rejected_before);
    assert_eq!(
        rejected_commits, 0,
        "unexpected rejects in pipelined workload"
    );
    for (i, c) in clients.iter().enumerate() {
        assert_eq!(
            c.submitted_frames(),
            (warm + fpc) as u64,
            "client {i} submitted"
        );
        assert!(
            c.all_callbacks_once(),
            "client {i} callbacks not exactly once"
        );
        assert!(c.releases_complete(), "client {i} releases incomplete");
        assert!(c.callback_counts_all_one(), "client {i} duplicate callback");
    }
    let top_last = *batches[1].last().expect("top last frame");
    let epoch = sess.epoch();
    let (hdr, _) = sess.wait_output(epoch, top_last, T);
    assert_eq!(hdr.epoch, epoch);
    assert_eq!(
        hdr.pid,
        if in_process { sess.pid } else { worker_pid },
        "output publisher pid"
    );

    let end_server_rss_kib = sess.rss_kib();
    let end_worker_rss_kib = proc_status_kv(worker_pid, "VmRSS:");
    let end_server_fds = sess.fd_count();
    let end_worker_fds = proc_fd_count(worker_pid);
    let arena_retiring_slots: u64 = end["arena_retiring_slots"].parse().unwrap_or(0);
    if transport == "arena" {
        assert_eq!(arena_retiring_slots, 0, "arena slots quarantined");
    }
    let metrics = WorkloadMetrics {
        mode,
        transport,
        frames: outcome.frames,
        window,
        latencies_ns: outcome.latencies_ns,
        idle_server_rss_kib,
        idle_worker_rss_kib,
        end_server_rss_kib,
        end_worker_rss_kib,
        end_server_fds,
        end_worker_fds,
        accepted_connections: end["accepted_connections"].parse().unwrap_or(0),
        active_connections: end["active_connections"].parse().unwrap_or(0),
        rejected_commits,
        workers_spawned: end["workers_spawned"].parse().unwrap_or(0),
        worker_pid,
        arena_retiring_slots,
    };
    sess.quit();
    metrics
}

fn run_workload3_case(in_process: bool, transport: &'static str) -> WorkloadMetrics {
    let mode = if in_process {
        "monolithic_control"
    } else {
        "split_arena"
    };
    let mut sess = launch_bench_session(in_process, transport);
    sess.wait_epoch_running(1, T);
    assert_eq!(
        sess.status()["presenter"],
        if in_process { "in-process" } else { "worker" }
    );
    let idle_server_rss_kib = sess.rss_kib();
    let worker_pid = sess.worker_pid();
    let idle_worker_rss_kib = proc_status_kv(worker_pid, "VmRSS:");
    let mut clients =
        vec![PipelinedClient::connect(&sess.socket_path, 4).expect("workload3 client")];

    let warm = if cfg!(debug_assertions) { 2 } else { 8 };
    let warm_batches = vec![frames_for(0, warm)];
    drive_pipelined(&mut clients, &warm_batches, T).expect("workload3 warmup");
    sess.wait_status(
        |s| s["in_flight"] == "0" && s["pending_callbacks"] == "0",
        T,
        "workload3 warmup quiescent",
    );
    sess.wait_output(1, *warm_batches[0].last().expect("warm last"), T);

    let before_status = sess.status();
    let ids_before = before_status["active_connection_ids"].clone();
    let workers_before: u64 = before_status["workers_spawned"].parse().unwrap_or(0);
    let rejected_before: u64 = before_status["rejected_commits"].parse().unwrap_or(0);
    let fpc = if cfg!(debug_assertions) { 24 } else { 2000 };
    let batches = vec![frames_for(300, fpc)];
    let before = proc_sample(&sess, worker_pid);
    let outcome = drive_pipelined(&mut clients, &batches, T).expect("workload3 measured");
    let after = proc_sample(&sess, worker_pid);
    let window = window_delta(before, after, outcome.wall);

    assert_eq!(
        sess.worker_pid(),
        worker_pid,
        "worker changed during animation"
    );
    let end = sess.status();
    assert_eq!(end["workers_spawned"], workers_before.to_string());
    assert_eq!(end["accepted_connections"], "1");
    assert_eq!(end["active_connections"], "1");
    assert_eq!(end["active_connection_ids"], ids_before);
    assert_eq!(end["stale_rejected"], "0");
    assert_eq!(end["duplicates_ignored"], "0");
    assert_eq!(end["in_flight"], "0");
    assert_eq!(end["pending_callbacks"], "0");
    let rejected_commits = end["rejected_commits"]
        .parse::<u64>()
        .unwrap_or(0)
        .saturating_sub(rejected_before);
    assert_eq!(rejected_commits, 0, "unexpected rejects in animation");
    let c = &clients[0];
    assert_eq!(c.submitted_frames(), (warm + fpc) as u64);
    assert!(
        c.all_callbacks_once(),
        "animation callbacks not exactly once"
    );
    assert!(c.releases_complete(), "animation releases incomplete");
    let last_frame = *batches[0].last().expect("last animation frame");
    let epoch = sess.epoch();
    let (hdr, _) = sess.wait_output(epoch, last_frame, T);
    assert_eq!(hdr.epoch, epoch);
    assert_eq!(hdr.pid, if in_process { sess.pid } else { worker_pid });

    let end_server_rss_kib = sess.rss_kib();
    let end_worker_rss_kib = proc_status_kv(worker_pid, "VmRSS:");
    let end_server_fds = sess.fd_count();
    let end_worker_fds = proc_fd_count(worker_pid);
    let arena_retiring_slots: u64 = end["arena_retiring_slots"].parse().unwrap_or(0);
    if transport == "arena" {
        assert_eq!(arena_retiring_slots, 0);
    }
    let metrics = WorkloadMetrics {
        mode,
        transport,
        frames: outcome.frames,
        window,
        latencies_ns: outcome.latencies_ns,
        idle_server_rss_kib,
        idle_worker_rss_kib,
        end_server_rss_kib,
        end_worker_rss_kib,
        end_server_fds,
        end_worker_fds,
        accepted_connections: end["accepted_connections"].parse().unwrap_or(0),
        active_connections: end["active_connections"].parse().unwrap_or(0),
        rejected_commits,
        workers_spawned: end["workers_spawned"].parse().unwrap_or(0),
        worker_pid,
        arena_retiring_slots,
    };
    sess.quit();
    metrics
}

fn run_workload4_case(in_process: bool, transport: &'static str) -> WorkloadMetrics {
    let mode = if in_process {
        "monolithic_control"
    } else {
        "split_arena"
    };
    let mut sess = launch_bench_session(in_process, transport);
    sess.wait_epoch_running(1, T);
    let idle_server_rss_kib = sess.rss_kib();
    let worker_pid = sess.worker_pid();
    let idle_worker_rss_kib = proc_status_kv(worker_pid, "VmRSS:");
    let mut clients = vec![
        PipelinedClient::connect(&sess.socket_path, 4).expect("workload4 bottom"),
        PipelinedClient::connect(&sess.socket_path, 1).expect("workload4 top"),
    ];
    let warm = if cfg!(debug_assertions) { 2 } else { 4 };
    // Establish a static opaque top layer covering the whole bottom fixture.
    drive_pipelined(&mut clients, &[frames_for(0, warm), vec![]], T)
        .expect("workload4 bottom warm");
    drive_pipelined(&mut clients, &[vec![], vec![2]], T).expect("workload4 top setup");
    sess.wait_status(
        |s| s["in_flight"] == "0" && s["pending_callbacks"] == "0",
        T,
        "workload4 setup quiescent",
    );
    sess.wait_output(1, 2, T);
    let (hdr_before, pixels_before) = sess.read_output().expect("workload4 static output");
    assert_eq!(pixels_before, expected_output(2));

    let before_status = sess.status();
    let ids_before = before_status["active_connection_ids"].clone();
    let workers_before: u64 = before_status["workers_spawned"].parse().unwrap_or(0);
    let rejected_before: u64 = before_status["rejected_commits"].parse().unwrap_or(0);
    assert_eq!(before_status["accepted_connections"], "2");
    assert_eq!(before_status["active_connections"], "2");

    let hidden_frames = if cfg!(debug_assertions) { 24 } else { 1500 };
    let batches = vec![frames_for(500, hidden_frames), vec![]];
    let before = proc_sample(&sess, worker_pid);
    let outcome = drive_pipelined(&mut clients, &batches, T).expect("workload4 hidden");
    let after = proc_sample(&sess, worker_pid);
    let window = window_delta(before, after, outcome.wall);

    assert_eq!(sess.worker_pid(), worker_pid);
    let end = sess.status();
    assert_eq!(end["workers_spawned"], workers_before.to_string());
    assert_eq!(end["accepted_connections"], "2");
    assert_eq!(end["active_connections"], "2");
    assert_eq!(end["active_connection_ids"], ids_before);
    assert_eq!(end["stale_rejected"], "0");
    assert_eq!(end["duplicates_ignored"], "0");
    assert_eq!(end["in_flight"], "0");
    assert_eq!(end["pending_callbacks"], "0");
    let rejected_commits = end["rejected_commits"]
        .parse::<u64>()
        .unwrap_or(0)
        .saturating_sub(rejected_before);
    assert_eq!(rejected_commits, 0, "unexpected rejects in hidden workload");
    assert_eq!(clients[0].submitted_frames(), (warm + hidden_frames) as u64);
    assert_eq!(clients[1].submitted_frames(), 1);
    for (i, c) in clients.iter().enumerate() {
        assert!(c.all_callbacks_once(), "hidden client {i} callbacks");
        assert!(c.releases_complete(), "hidden client {i} releases");
    }
    // Hidden bottom updates must not compose or publish a frame.
    let (hdr_after, pixels_after) = sess.read_output().expect("workload4 output after hidden");
    assert_eq!(
        hdr_after.seq, hdr_before.seq,
        "hidden update published a frame (header seq changed)"
    );
    assert_eq!(hdr_after.epoch, hdr_before.epoch);
    assert_eq!(pixels_after, expected_output(2));
    assert_eq!(hdr_after.pid, hdr_before.pid);

    let end_server_rss_kib = sess.rss_kib();
    let end_worker_rss_kib = proc_status_kv(worker_pid, "VmRSS:");
    let end_server_fds = sess.fd_count();
    let end_worker_fds = proc_fd_count(worker_pid);
    let arena_retiring_slots: u64 = end["arena_retiring_slots"].parse().unwrap_or(0);
    if transport == "arena" {
        assert_eq!(arena_retiring_slots, 0);
    }
    let metrics = WorkloadMetrics {
        mode,
        transport,
        frames: outcome.frames,
        window,
        latencies_ns: outcome.latencies_ns,
        idle_server_rss_kib,
        idle_worker_rss_kib,
        end_server_rss_kib,
        end_worker_rss_kib,
        end_server_fds,
        end_worker_fds,
        accepted_connections: end["accepted_connections"].parse().unwrap_or(0),
        active_connections: end["active_connections"].parse().unwrap_or(0),
        rejected_commits,
        workers_spawned: end["workers_spawned"].parse().unwrap_or(0),
        worker_pid,
        arena_retiring_slots,
    };
    sess.quit();
    metrics
}

fn compare_workload(label: &str, mono: &WorkloadMetrics, split: &WorkloadMetrics) {
    let mono_lat = stats_us(&mono.latencies_ns);
    let split_lat = stats_us(&split.latencies_ns);
    let mono_frames = mono.frames.max(1) as f64;
    let split_frames = split.frames.max(1) as f64;
    let mono_wall = mono.window.wall.as_secs_f64().max(1e-9);
    let split_wall = split.window.wall.as_secs_f64().max(1e-9);
    let mono_fps = mono.frames as f64 / mono_wall;
    let split_fps = split.frames as f64 / split_wall;
    let mono_cpu =
        (mono.window.client_cpu_ns + mono.window.server_cpu_ns) as f64 / mono_frames / 1000.0;
    let split_cpu =
        (split.window.client_cpu_ns + split.window.server_cpu_ns) as f64 / split_frames / 1000.0;
    let ratio = if mono_fps > 0.0 {
        split_fps / mono_fps
    } else {
        0.0
    };
    println!(
        "bench: {label}_compare mode_mono=monolithic_control mode_split=split_arena frames_mono={} frames_split={} mono_frames_per_sec={:.1} split_frames_per_sec={:.1} throughput_ratio_split_over_mono={:.2}x mono_total_cpu_us_per_frame={:.2} split_total_cpu_us_per_frame={:.2} mono_p50_us={:.1} split_p50_us={:.1} mono_p99_us={:.1} split_p99_us={:.1} mono_vol_ctx_per_frame={:.3} split_vol_ctx_per_frame={:.3} mono_nonvol_ctx_per_frame={:.3} split_nonvol_ctx_per_frame={:.3} mono_authority_rss_kib={} split_authority_plus_worker_rss_kib={} mono_fds={} split_authority_fds={} split_worker_fds={}",
        mono.frames,
        split.frames,
        mono_fps,
        split_fps,
        ratio,
        mono_cpu,
        split_cpu,
        mono_lat.p50_us,
        split_lat.p50_us,
        mono_lat.p99_us,
        split_lat.p99_us,
        mono.window.server_vol as f64 / mono_frames,
        split.window.server_vol as f64 / split_frames,
        mono.window.server_nonvol as f64 / mono_frames,
        split.window.server_nonvol as f64 / split_frames,
        mono.end_server_rss_kib,
        split.end_server_rss_kib + split.end_worker_rss_kib,
        mono.end_server_fds,
        split.end_server_fds,
        split.end_worker_fds
    );
}

#[test]
fn workload2_multi_client_pipelined() {
    let fpc = if cfg!(debug_assertions) { 16 } else { 1000 };
    let warm = if cfg!(debug_assertions) { 2 } else { 8 };
    println!(
        "bench: workload2_multi_client_pipelined profile={} clients=2 buffers_per_client=4 frames_per_client={fpc} total_frames={} warmup_frames_per_client={warm} driver=round_robin_single_loop transport_split=arena",
        profile_name(),
        fpc * 2
    );
    let mono = run_workload2_case(true, "memory");
    let split = run_workload2_case(false, "arena");
    print_pipelined_mode("workload2_multi_client_pipelined", &mono);
    print_pipelined_mode("workload2_multi_client_pipelined", &split);
    compare_workload("workload2_multi_client_pipelined", &mono, &split);
    assert_eq!(mono.frames, fpc * 2);
    assert_eq!(split.frames, fpc * 2);
}

#[test]
fn workload3_high_frequency_animation() {
    let frames = if cfg!(debug_assertions) { 24 } else { 2000 };
    let warm = if cfg!(debug_assertions) { 2 } else { 8 };
    println!(
        "bench: workload3_high_frequency_animation profile={} clients=1 buffers=4 frames={frames} warmup_frames={warm} full_surface_updates=1 transport_split=arena",
        profile_name()
    );
    let mono = run_workload3_case(true, "memory");
    let split = run_workload3_case(false, "arena");
    print_pipelined_mode("workload3_high_frequency_animation", &mono);
    print_pipelined_mode("workload3_high_frequency_animation", &split);
    compare_workload("workload3_high_frequency_animation", &mono, &split);
    assert_eq!(mono.frames, frames);
    assert_eq!(split.frames, frames);
}

#[test]
fn workload4_occluded_hidden_updates() {
    let frames = if cfg!(debug_assertions) { 24 } else { 1500 };
    let warm = if cfg!(debug_assertions) { 2 } else { 4 };
    println!(
        "bench: workload4_occluded_hidden_updates profile={} clients=2 buffers_bottom=4 buffers_top=1 hidden_frames={frames} warmup_frames={warm} static_top_opaque=1 transport_split=arena",
        profile_name()
    );
    let mono = run_workload4_case(true, "memory");
    let split = run_workload4_case(false, "arena");
    print_pipelined_mode("workload4_occluded_hidden_updates", &mono);
    print_pipelined_mode("workload4_occluded_hidden_updates", &split);
    compare_workload("workload4_occluded_hidden_updates", &mono, &split);
    assert_eq!(mono.frames, frames);
    assert_eq!(split.frames, frames);
}

struct IdleMetrics {
    mode: &'static str,
    transport: &'static str,
    interval_ms: u64,
    window: WindowSample,
    server_rss_kib: u64,
    worker_rss_kib: u64,
    server_fds: usize,
    worker_fds: usize,
}

fn run_idle_case(in_process: bool, transport: &'static str) -> IdleMetrics {
    let mode = if in_process {
        "monolithic_control"
    } else {
        "split_arena"
    };
    let mut sess = launch_bench_session(in_process, transport);
    sess.wait_epoch_running(1, T);
    let (hdr, _) = sess.wait_output_raw(1, &expected_empty_output(), T, "initial empty output");
    assert!(hdr.seq > 0);
    sess.wait_status(
        |s| s["in_flight"] == "0" && s["pending_callbacks"] == "0",
        T,
        "idle quiescent",
    );
    let worker_pid = sess.worker_pid();
    std::thread::sleep(Duration::from_millis(50));
    let server_rss_kib = sess.rss_kib();
    let worker_rss_kib = proc_status_kv(worker_pid, "VmRSS:");
    let server_fds = sess.fd_count();
    let worker_fds = proc_fd_count(worker_pid);
    let interval = Duration::from_millis(400);
    let before = proc_sample(&sess, worker_pid);
    std::thread::sleep(interval);
    let after = proc_sample(&sess, worker_pid);
    let window = window_delta(before, after, interval);
    assert_eq!(sess.rss_kib(), server_rss_kib, "idle authority RSS changed");
    assert_eq!(
        proc_status_kv(worker_pid, "VmRSS:"),
        worker_rss_kib,
        "idle worker RSS changed"
    );
    assert_eq!(sess.fd_count(), server_fds, "idle authority FDs changed");
    assert_eq!(
        proc_fd_count(worker_pid),
        worker_fds,
        "idle worker FDs changed"
    );
    assert_eq!(sess.worker_pid(), worker_pid, "idle worker changed");
    assert!(
        window.server_cpu_ns <= 10_000_000,
        "idle server+worker CPU too high: {} ns over {:?}",
        window.server_cpu_ns,
        interval
    );
    assert!(
        window.server_vol + window.server_nonvol <= 20,
        "idle context switches too high: vol={} nonvol={}",
        window.server_vol,
        window.server_nonvol
    );
    let metrics = IdleMetrics {
        mode,
        transport,
        interval_ms: interval.as_millis() as u64,
        window,
        server_rss_kib,
        worker_rss_kib,
        server_fds,
        worker_fds,
    };
    sess.quit();
    metrics
}

#[test]
fn workload5_static_desktop_idle() {
    println!(
        "bench: workload5_static_desktop_idle profile={} clients=0 buffers=0 frames=0 interval_ms=400 warmup=settle_50ms transport_split=arena",
        profile_name()
    );
    let mono = run_idle_case(true, "memory");
    let split = run_idle_case(false, "arena");
    for m in [&mono, &split] {
        let secs = m.interval_ms as f64 / 1000.0;
        let cpu_us = m.window.server_cpu_ns as f64 / 1000.0;
        println!(
            "bench: workload5_static_desktop_idle mode={} transport={} profile={} interval_ms={} server_worker_cpu_ns={} server_worker_cpu_us={:.1} server_worker_cpu_us_per_sec={:.1} voluntary_ctx_switches={} nonvoluntary_ctx_switches={} authority_rss_kib={} worker_rss_kib={} authority_fds={} worker_fds={} server_cpu_source={} client_cpu_delta_ns={}",
            m.mode,
            m.transport,
            profile_name(),
            m.interval_ms,
            m.window.server_cpu_ns,
            cpu_us,
            cpu_us / secs,
            m.window.server_vol,
            m.window.server_nonvol,
            m.server_rss_kib,
            m.worker_rss_kib,
            m.server_fds,
            m.worker_fds,
            m.window.server_cpu_source,
            m.window.client_cpu_ns
        );
    }
    let idle_cpu_budget = budget_value("IDLE_CPU_NS_BUDGET");
    let idle_ctx_budget = budget_value("IDLE_CTX_SWITCH_BUDGET");
    let mono_ctx = mono.window.server_vol + mono.window.server_nonvol;
    let split_ctx = split.window.server_vol + split.window.server_nonvol;
    let idle_ok = mono.window.server_cpu_ns <= idle_cpu_budget
        && split.window.server_cpu_ns <= idle_cpu_budget
        && mono_ctx <= idle_ctx_budget
        && split_ctx <= idle_ctx_budget;
    println!(
        "bench: idle_cpu_budget profile={} interval_ms={} cpu_budget_ns={} ctx_budget={} mono_cpu_ns={} split_cpu_ns={} mono_ctx={} split_ctx={} budget={}",
        profile_name(),
        mono.interval_ms,
        idle_cpu_budget,
        idle_ctx_budget,
        mono.window.server_cpu_ns,
        split.window.server_cpu_ns,
        mono_ctx,
        split_ctx,
        if idle_ok { "PASS" } else { "FAIL" }
    );
    assert!(
        idle_ok,
        "idle CPU/context-switch budget failed: mono(cpu={},ctx={}) split(cpu={},ctx={}) budgets({},{})",
        mono.window.server_cpu_ns,
        mono_ctx,
        split.window.server_cpu_ns,
        split_ctx,
        idle_cpu_budget,
        idle_ctx_budget
    );
    println!(
        "bench: workload5_static_desktop_idle_compare mono_server_worker_cpu_ns={} split_server_worker_cpu_ns={} mono_cpu_us_per_sec={:.1} split_cpu_us_per_sec={:.1} mono_ctx_switches={} split_ctx_switches={} mono_rss_kib={} split_authority_plus_worker_rss_kib={}",
        mono.window.server_cpu_ns,
        split.window.server_cpu_ns,
        mono.window.server_cpu_ns as f64 / 1000.0 / (mono.interval_ms as f64 / 1000.0),
        split.window.server_cpu_ns as f64 / 1000.0 / (split.interval_ms as f64 / 1000.0),
        mono.window.server_vol + mono.window.server_nonvol,
        split.window.server_vol + split.window.server_nonvol,
        mono.server_rss_kib,
        split.server_rss_kib + split.worker_rss_kib
    );
}

struct RecoveryMetrics {
    frames_before: usize,
    frames_after: usize,
    pre_wall: Duration,
    post_wall: Duration,
    kill_to_verified: Duration,
    epoch_before: u64,
    epoch_after: u64,
    workers_spawned_before: u64,
    workers_spawned_after: u64,
    authority_detect_us: u64,
    authority_recover_us: u64,
    accepted_connections: u64,
    connection_ids: String,
    end_authority_rss_kib: u64,
    end_worker_rss_kib: u64,
    end_authority_fds: usize,
    end_worker_fds: usize,
    arena_retiring_slots: u64,
}

fn run_recovery_case() -> RecoveryMetrics {
    let mut sess = SessionProc::launch_with_transport_timing(2000, 3000, "arena");
    sess.wait_epoch_running(1, T);
    let idle_server_rss_kib = sess.rss_kib();
    let idle_worker_pid = sess.worker_pid();
    let idle_worker_rss_kib = proc_status_kv(idle_worker_pid, "VmRSS:");
    let mut clients = vec![
        PipelinedClient::connect(&sess.socket_path, 4).expect("recovery client 0"),
        PipelinedClient::connect(&sess.socket_path, 4).expect("recovery client 1"),
    ];
    let warm = if cfg!(debug_assertions) { 2 } else { 4 };
    let warm_batches = vec![frames_for(0, warm), frames_for(20, warm)];
    drive_pipelined(&mut clients, &warm_batches, T).expect("recovery warmup");
    sess.wait_status(
        |s| s["in_flight"] == "0" && s["pending_callbacks"] == "0",
        T,
        "recovery warmup quiescent",
    );
    let warm_top_last = *warm_batches[1].last().expect("warm top last");
    sess.wait_output(1, warm_top_last, T);

    let before_status = sess.status();
    let ids_before = before_status["active_connection_ids"].clone();
    assert_eq!(before_status["accepted_connections"], "2");
    assert_eq!(before_status["active_connections"], "2");
    let workers_spawned_before: u64 = before_status["workers_spawned"].parse().unwrap_or(0);
    let epoch_before = sess.epoch();
    let worker_pid_before = sess.worker_pid();
    assert!(worker_pid_before > 0);
    let rejected_before: u64 = before_status["rejected_commits"].parse().unwrap_or(0);

    let per_phase = if cfg!(debug_assertions) { 4 } else { 10 };
    let pre_batches = vec![frames_for(50, per_phase), frames_for(80, per_phase)];
    let pre_wall = submit_pipelined_release_only(&mut clients, &pre_batches, T)
        .expect("recovery pre-kill submission");
    let frames_before: usize = pre_batches.iter().map(|b| b.len()).sum();
    let pre_status = sess.status();
    assert_eq!(
        pre_status["workers_spawned"],
        workers_spawned_before.to_string(),
        "worker failed before kill"
    );

    let kill_at = Instant::now();
    sess.kill_worker(Signal::KILL);

    let post_batches = vec![frames_for(120, per_phase), frames_for(150, per_phase)];
    let post_outcome =
        drive_pipelined(&mut clients, &post_batches, T).expect("recovery post-kill drive");
    let frames_after: usize = post_batches.iter().map(|b| b.len()).sum();
    let top_last = *post_batches[1].last().expect("post top last");
    let (hdr, _) = sess.wait_output(epoch_before + 1, top_last, T);
    let kill_to_verified = kill_at.elapsed();

    let end = sess.wait_status(
        |s| {
            s.get("phase").map(|p| p == "running").unwrap_or(false)
                && s.get("in_flight") == Some(&"0".to_string())
                && s.get("pending_callbacks") == Some(&"0".to_string())
                && s.get("pending_restore_commits") == Some(&"0".to_string())
        },
        T,
        "recovery quiescent",
    );
    let epoch_after: u64 = end["epoch"].parse().unwrap_or(0);
    let workers_spawned_after: u64 = end["workers_spawned"].parse().unwrap_or(0);
    let new_worker_pid = sess.worker_pid();
    assert!(epoch_after > epoch_before, "epoch did not advance");
    assert!(
        new_worker_pid > 0 && new_worker_pid != worker_pid_before,
        "worker was not replaced"
    );
    assert_eq!(
        workers_spawned_after,
        workers_spawned_before + 1,
        "unexpected worker restarts during recovery"
    );
    assert_eq!(end["accepted_connections"], "2", "accepted changed");
    assert_eq!(end["active_connections"], "2", "active changed");
    assert_eq!(end["active_connection_ids"], ids_before, "ids changed");
    assert_eq!(end["stale_rejected"], "0");
    assert_eq!(end["duplicates_ignored"], "0");
    assert_eq!(end["rejected_commits"], rejected_before.to_string());
    assert_eq!(end["arena_retiring_slots"], "0");
    assert_eq!(hdr.epoch, epoch_after);
    assert_eq!(hdr.pid, new_worker_pid);
    for (i, c) in clients.iter().enumerate() {
        assert_eq!(
            c.submitted_frames(),
            (warm + per_phase + per_phase) as u64,
            "recovery client {i} submitted count"
        );
        assert!(c.all_callbacks_once(), "recovery client {i} callbacks");
        assert!(
            c.callback_counts_all_one(),
            "recovery client {i} duplicate callbacks"
        );
        assert!(c.releases_complete(), "recovery client {i} releases");
    }

    let end_authority_rss_kib = sess.rss_kib();
    let end_worker_rss_kib = proc_status_kv(new_worker_pid, "VmRSS:");
    let end_authority_fds = sess.fd_count();
    let end_worker_fds = proc_fd_count(new_worker_pid);
    let authority_detect_us: u64 = end["last_detect_us"].parse().unwrap_or(0);
    let authority_recover_us: u64 = end["last_recover_us"].parse().unwrap_or(0);
    let metrics = RecoveryMetrics {
        frames_before,
        frames_after,
        pre_wall,
        post_wall: post_outcome.wall,
        kill_to_verified,
        epoch_before,
        epoch_after,
        workers_spawned_before,
        workers_spawned_after,
        authority_detect_us,
        authority_recover_us,
        accepted_connections: end["accepted_connections"].parse().unwrap_or(0),
        connection_ids: end["active_connection_ids"].clone(),
        end_authority_rss_kib,
        end_worker_rss_kib,
        end_authority_fds,
        end_worker_fds,
        arena_retiring_slots: end["arena_retiring_slots"].parse().unwrap_or(0),
    };
    assert_eq!(metrics.accepted_connections, 2);
    assert_eq!(metrics.connection_ids, ids_before);
    assert_eq!(metrics.arena_retiring_slots, 0);
    println!(
        "bench: workload6_recovery mode=split_arena transport=arena profile={} clients=2 buffers_per_client=4 frames_before={} frames_after={} warmup_frames_per_client={warm} pre_wall_ms={:.1} post_wall_ms={:.1} pre_frames_per_sec={:.1} post_frames_per_sec={:.1} epoch_before={} epoch_after={} workers_spawned_before={} workers_spawned_after={} authority_detect_us={} authority_recover_detect_to_running_us={} kill_to_verified_output_ms={:.1} accepted_connections={} connection_ids={} stale_rejected=0 duplicates_ignored=0 arena_retiring_slots={} end_authority_rss_kib={} end_worker_rss_kib={} end_authority_fds={} end_worker_fds={} idle_authority_rss_kib={} idle_worker_rss_kib={}",
        profile_name(),
        metrics.frames_before,
        metrics.frames_after,
        metrics.pre_wall.as_secs_f64() * 1000.0,
        metrics.post_wall.as_secs_f64() * 1000.0,
        metrics.frames_before as f64 / metrics.pre_wall.as_secs_f64().max(1e-9),
        metrics.frames_after as f64 / metrics.post_wall.as_secs_f64().max(1e-9),
        metrics.epoch_before,
        metrics.epoch_after,
        metrics.workers_spawned_before,
        metrics.workers_spawned_after,
        metrics.authority_detect_us,
        metrics.authority_recover_us,
        metrics.kill_to_verified.as_secs_f64() * 1000.0,
        metrics.accepted_connections,
        metrics.connection_ids,
        metrics.arena_retiring_slots,
        metrics.end_authority_rss_kib,
        metrics.end_worker_rss_kib,
        metrics.end_authority_fds,
        metrics.end_worker_fds,
        idle_server_rss_kib,
        idle_worker_rss_kib
    );
    println!(
        "bench: workload6_recovery_compare mode_mono=monolithic_control recovery=N/A reason=in_process_presenter_has_no_recoverable_worker mode_split=split_arena recovery_verified=1"
    );
    sess.quit();
    metrics
}

#[test]
fn workload6_concurrent_recovery_and_rendering() {
    let _ = run_recovery_case();
}

struct SaturationMetrics {
    transport: &'static str,
    attempts: usize,
    accepted: usize,
    rejected: u64,
    max_in_flight_observed: u64,
    workers_spawned_before: u64,
    workers_spawned_after: u64,
    baseline_authority_fds: usize,
    peak_authority_fds: usize,
    end_authority_fds: usize,
    baseline_worker_fds: usize,
    peak_worker_fds: usize,
    end_worker_fds: usize,
    baseline_authority_rss_kib: u64,
    peak_authority_rss_kib: u64,
    end_authority_rss_kib: u64,
    accepted_last_frame: u32,
    arena_free_bytes_end: u64,
    drain_wall: Duration,
}

fn run_saturation_case(
    transport: &'static str,
    stall_ms: u64,
    retire_ms: u64,
) -> SaturationMetrics {
    let mut sess = SessionProc::launch_with_transport_timing(stall_ms, retire_ms, transport);
    sess.wait_epoch_running(1, T);
    let mut clients =
        vec![PipelinedClient::connect(&sess.socket_path, 4).expect("saturation client")];
    drive_pipelined(&mut clients, &[vec![1]], T).expect("saturation seed");
    sess.wait_status(
        |s| s["in_flight"] == "0" && s["pending_callbacks"] == "0",
        T,
        "saturation seed quiescent",
    );
    sess.wait_output(1, 1, T);
    let seed_status = sess.status();
    let ids_before = seed_status["active_connection_ids"].clone();
    let epoch_seed = sess.epoch();
    let baseline_authority_fds = sess.fd_count();
    let baseline_worker_fds = proc_fd_count(sess.worker_pid());
    let baseline_authority_rss_kib = sess.rss_kib();

    // Arm recv_pause on the next worker, then replace the idle worker. The
    // replacement restores the scene via Hello (not Present) and pauses on the
    // first Present, leaving its receive queue unread.
    sess.arm_fault("recv_pause");
    sess.kill_worker(Signal::KILL);
    let epoch_stall = epoch_seed + 1;
    sess.wait_epoch_running(epoch_stall, T);
    sess.wait_output(epoch_stall, 1, T);
    let stalled_status = sess.status();
    let workers_spawned_before: u64 = stalled_status["workers_spawned"].parse().unwrap_or(0);
    let worker_pid_stalled = sess.worker_pid();
    let epoch_before_stall = sess.epoch();
    assert_eq!(epoch_before_stall, epoch_stall);
    assert_eq!(workers_spawned_before, 2, "expected initial + replacement");
    let rejected_before_stall: u64 = stalled_status["rejected_commits"].parse().unwrap_or(0);

    let attempts = 80usize; // > MAX_IN_FLIGHT (64)
    let frames = frames_for(100, attempts);
    clients[0]
        .submit(frames[0])
        .expect("saturation first submit");
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "recv_pause marker missing");

    let mut idx = 1usize;
    let mut max_in_flight_observed = 0u64;
    let mut next_checkpoint = 8usize;
    let deadline = Instant::now() + T;
    while idx < attempts {
        clients[0]
            .dispatch_pending_and_absorb()
            .expect("saturation absorb");
        while clients[0].has_free_buffer() && idx < attempts {
            clients[0].submit(frames[idx]).expect("saturation submit");
            idx += 1;
            if idx >= next_checkpoint || idx == attempts {
                let st = sess.status();
                let inflight: u64 = st["in_flight"].parse().unwrap_or(0);
                assert!(
                    inflight <= 64,
                    "in_flight {inflight} exceeds MAX_IN_FLIGHT at idx {idx}: {st:?}"
                );
                max_in_flight_observed = max_in_flight_observed.max(inflight);
                assert_eq!(
                    st["workers_spawned"],
                    workers_spawned_before.to_string(),
                    "worker restarted while socket unread at idx {idx}: {st:?}"
                );
                assert_eq!(
                    st["worker_pid"],
                    worker_pid_stalled.to_string(),
                    "worker pid changed while socket unread"
                );
                assert_eq!(
                    st["epoch"],
                    epoch_before_stall.to_string(),
                    "epoch changed while socket unread"
                );
                next_checkpoint += 8;
            }
        }
        if idx >= attempts {
            break;
        }
        let now = Instant::now();
        assert!(
            now < deadline,
            "timeout submitting saturation frames at {idx}"
        );
        let slice = deadline
            .saturating_duration_since(now)
            .min(Duration::from_millis(20));
        let ready = poll_clients(&clients, slice).expect("saturation poll");
        for (i, is_ready) in ready.into_iter().enumerate() {
            if is_ready {
                clients[i].read_now().expect("saturation read");
            }
        }
    }

    // Wait until every submitted buffer has been released (accepted and
    // rejected commits both release the client buffer) and rejected callbacks
    // have arrived, while accepted callbacks stay pending.
    let deadline = Instant::now() + T;
    loop {
        clients[0]
            .dispatch_pending_and_absorb()
            .expect("saturation release absorb");
        if clients[0].releases_complete()
            && clients[0].pending_callbacks() == 64
            && clients[0].submitted_frames() == (attempts + 1) as u64
        {
            break;
        }
        let now = Instant::now();
        assert!(
            now < deadline,
            "timeout waiting saturation releases: submitted={} released={} pending_callbacks={}",
            clients[0].submitted_frames(),
            clients[0].release_total(),
            clients[0].pending_callbacks()
        );
        let slice = deadline
            .saturating_duration_since(now)
            .min(Duration::from_millis(20));
        let ready = poll_clients(&clients, slice).expect("saturation release poll");
        for (i, is_ready) in ready.into_iter().enumerate() {
            if is_ready {
                clients[i].read_now().expect("saturation release read");
            }
        }
    }

    let stalled_status = sess.status();
    assert_eq!(stalled_status["in_flight"], "64", "expected MAX_IN_FLIGHT");
    assert_eq!(stalled_status["pending_callbacks"], "64");
    let rejected = stalled_status["rejected_commits"]
        .parse::<u64>()
        .unwrap_or(0)
        .saturating_sub(rejected_before_stall);
    assert_eq!(
        rejected,
        (attempts - 64) as u64,
        "unexpected rejection count under saturation: {stalled_status:?}"
    );
    assert_eq!(
        stalled_status["workers_spawned"],
        workers_spawned_before.to_string(),
        "worker restarted under backpressure: {stalled_status:?}"
    );
    assert_eq!(stalled_status["worker_pid"], worker_pid_stalled.to_string());
    assert_eq!(stalled_status["epoch"], epoch_before_stall.to_string());
    assert_eq!(stalled_status["accepted_connections"], "1");
    assert_eq!(stalled_status["active_connections"], "1");
    assert_eq!(stalled_status["active_connection_ids"], ids_before);
    let peak_authority_fds = sess.fd_count();
    let peak_worker_fds = proc_fd_count(worker_pid_stalled);
    let peak_authority_rss_kib = sess.rss_kib();
    assert!(
        peak_authority_fds <= baseline_authority_fds + 200,
        "authority FDs grew beyond bound: baseline={baseline_authority_fds} peak={peak_authority_fds}"
    );
    assert!(
        peak_worker_fds <= baseline_worker_fds + 8,
        "worker FDs grew beyond bound"
    );
    assert!(
        peak_authority_rss_kib <= baseline_authority_rss_kib + 64 * 1024,
        "authority RSS grew beyond bound: baseline={baseline_authority_rss_kib} peak={peak_authority_rss_kib}"
    );

    let drain_start = Instant::now();
    sess.release_fault();
    let _ = drive_pipelined(&mut clients, &[vec![]], T).expect("saturation drain after resume");
    let drain_wall = drain_start.elapsed();
    let after = sess.wait_status(
        |s| s["in_flight"] == "0" && s["pending_callbacks"] == "0",
        T,
        "saturation drained",
    );
    assert_eq!(after["workers_spawned"], workers_spawned_before.to_string());
    assert_eq!(after["worker_pid"], worker_pid_stalled.to_string());
    assert_eq!(after["epoch"], epoch_before_stall.to_string());
    assert_eq!(
        after["rejected_commits"],
        (rejected_before_stall + rejected).to_string()
    );
    assert_eq!(after["stale_rejected"], "0");
    assert_eq!(after["duplicates_ignored"], "0");
    assert_eq!(after["accepted_connections"], "1");
    assert_eq!(after["active_connections"], "1");
    assert_eq!(after["active_connection_ids"], ids_before);
    let arena_free_bytes_end: u64 = after["arena_free_bytes"].parse().unwrap_or(0);
    if transport == "arena" {
        assert_eq!(after["arena_retiring_slots"], "0");
        assert!(arena_free_bytes_end >= SNAPSHOT_BYTES as u64 / 2);
    }
    let accepted_last_frame = frames[63];
    let (hdr, _) = sess.wait_output(epoch_before_stall, accepted_last_frame, T);
    assert_eq!(hdr.epoch, epoch_before_stall);
    assert_eq!(hdr.pid, worker_pid_stalled);
    let c = &clients[0];
    assert_eq!(c.submitted_frames(), (attempts + 1) as u64);
    assert!(
        c.all_callbacks_once(),
        "saturation callbacks not exactly once"
    );
    assert!(
        c.callback_counts_all_one(),
        "saturation duplicate callbacks"
    );
    assert!(c.releases_complete(), "saturation releases incomplete");

    let end_authority_fds = sess.fd_count();
    let end_worker_fds = proc_fd_count(worker_pid_stalled);
    let end_authority_rss_kib = sess.rss_kib();
    assert!(
        end_authority_fds <= baseline_authority_fds + 16,
        "authority FDs not reclaimed: baseline={baseline_authority_fds} end={end_authority_fds}"
    );
    assert!(
        end_worker_fds <= baseline_worker_fds + 8,
        "worker FDs not reclaimed"
    );
    assert!(
        end_authority_rss_kib <= baseline_authority_rss_kib + 64 * 1024,
        "authority RSS not bounded after drain"
    );
    let metrics = SaturationMetrics {
        transport,
        attempts,
        accepted: 64,
        rejected,
        max_in_flight_observed: max_in_flight_observed.max(64),
        workers_spawned_before,
        workers_spawned_after: after["workers_spawned"].parse().unwrap_or(0),
        baseline_authority_fds,
        peak_authority_fds,
        end_authority_fds,
        baseline_worker_fds,
        peak_worker_fds,
        end_worker_fds,
        baseline_authority_rss_kib,
        peak_authority_rss_kib,
        end_authority_rss_kib,
        accepted_last_frame,
        arena_free_bytes_end,
        drain_wall,
    };
    sess.quit();
    metrics
}

#[test]
fn saturation_backpressure_bounds_and_worker_stability() {
    let stall_ms = if cfg!(debug_assertions) {
        30_000
    } else {
        5_000
    };
    println!(
        "bench: workload7_saturation_backpressure profile={} stall=fault_recv_pause stall_ms={stall_ms} retire_ms=3000 buffers=4 attempts=80 max_in_flight=64 transports=copy,arena",
        profile_name()
    );
    for transport in ["copy", "arena"] {
        let m = run_saturation_case(transport, stall_ms, 3000);
        println!(
            "bench: workload7_saturation_backpressure transport={} profile={} attempts={} accepted={} rejected={} max_in_flight_observed={} workers_spawned_before={} workers_spawned_after={} worker_restarted=0 baseline_authority_fds={} peak_authority_fds={} end_authority_fds={} baseline_worker_fds={} peak_worker_fds={} end_worker_fds={} baseline_authority_rss_kib={} peak_authority_rss_kib={} end_authority_rss_kib={} accepted_last_frame={} final_output_verified=1 arena_free_bytes_end={} drain_after_resume_ms={:.1}",
            m.transport,
            profile_name(),
            m.attempts,
            m.accepted,
            m.rejected,
            m.max_in_flight_observed,
            m.workers_spawned_before,
            m.workers_spawned_after,
            m.baseline_authority_fds,
            m.peak_authority_fds,
            m.end_authority_fds,
            m.baseline_worker_fds,
            m.peak_worker_fds,
            m.end_worker_fds,
            m.baseline_authority_rss_kib,
            m.peak_authority_rss_kib,
            m.end_authority_rss_kib,
            m.accepted_last_frame,
            m.arena_free_bytes_end,
            m.drain_wall.as_secs_f64() * 1000.0
        );
        assert_eq!(m.workers_spawned_after, m.workers_spawned_before);
        assert_eq!(m.max_in_flight_observed, 64);
    }
}

// ---------------------------------------------------------------------------
// Nanosecond primitive benchmarks (isolated in-process primitives).
// ---------------------------------------------------------------------------

struct PrimitiveStats {
    mean_ns: f64,
    p50_ns: f64,
    p99_ns: f64,
}

fn ns_stats(ns: &[u64]) -> PrimitiveStats {
    let mut v = ns.to_vec();
    v.sort_unstable();
    let n = v.len();
    let pct = |p: usize| -> f64 {
        if n == 0 {
            return 0.0;
        }
        let rank = (n * p).div_ceil(100).max(1).min(n);
        v[rank - 1] as f64
    };
    let mean = if n == 0 {
        0.0
    } else {
        v.iter().map(|&x| x as f64).sum::<f64>() / n as f64
    };
    PrimitiveStats {
        mean_ns: mean,
        p50_ns: pct(50),
        p99_ns: pct(99),
    }
}

fn print_primitive(label: &str, ns: &[u64], iters: usize) {
    let st = ns_stats(ns);
    println!(
        "bench: primitive {label} ns_per_op mean={:.1} p50={:.0} p99={:.0} iterations={iters} profile={} note=isolated_in_process_primitive_not_end_to_end_frame_latency",
        st.mean_ns,
        st.p50_ns,
        st.p99_ns,
        profile_name()
    );
}

fn primitive_layer(n: u64) -> Layer {
    Layer {
        surface: SurfaceKey {
            connection: ConnectionId(1),
            surface: 1,
        },
        snapshot: SnapshotId(n),
        generation: n,
        width: FIXTURE_WIDTH,
        height: FIXTURE_HEIGHT,
        x: 0,
        y: 0,
        tile_width: FIXTURE_WIDTH,
        tile_height: FIXTURE_HEIGHT,
        format: PixelFormat::Xrgb8888,
        border: pikes::core::BorderStyle::default(),
        src_x: 0,
        src_y: 0,
        src_width: 0,
        src_height: 0,
        clip: pikes::core::ClipRect::NONE,
        dim: 0,
        opacity: 1000,
    }
}

fn core_running() -> SessionCore {
    let mut core = SessionCore::new(WorkerEpoch(1));
    let epoch = core.epoch;
    let effects = core
        .reduce(Event::WorkerReady { epoch })
        .expect("worker ready reduce");
    let seq = effects
        .iter()
        .find_map(|e| match e {
            Effect::SendHello { seq, .. } => Some(*seq),
            _ => None,
        })
        .expect("hello seq");
    core.reduce(Event::WorkerPresented { epoch, seq })
        .expect("restore presented reduce");
    assert_eq!(core.phase, WorkerPhase::Running);
    core
}

fn run_primitive_benchmarks() {
    let iters: usize = if cfg!(debug_assertions) {
        2_000
    } else {
        100_000
    };

    // 1. SessionCore Commit reduction in Running (ack outside timed region to
    // keep in_flight/scene bounded and snapshots unique).
    let mut core = core_running();
    let epoch = core.epoch;
    let mut commit_lat = Vec::with_capacity(iters);
    for i in 0..iters {
        let layer = primitive_layer(i as u64 + 1);
        let start = Instant::now();
        let effects = core.reduce(Event::Commit { layer }).expect("commit reduce");
        commit_lat.push(start.elapsed().as_nanos() as u64);
        let seq = effects
            .iter()
            .find_map(|e| match e {
                Effect::Committed { seq } => Some(*seq),
                _ => None,
            })
            .expect("committed seq");
        core.reduce(Event::WorkerPresented { epoch, seq })
            .expect("ack reduce");
    }
    print_primitive("session_core_commit_running", &commit_lat, iters);

    // 2. SessionCore WorkerPresented reduction in Running (commit setup untimed).
    let mut core = core_running();
    let epoch = core.epoch;
    let mut presented_lat = Vec::with_capacity(iters);
    for i in 0..iters {
        let layer = primitive_layer(i as u64 + 1);
        let effects = core.reduce(Event::Commit { layer }).expect("commit setup");
        let seq = effects
            .iter()
            .find_map(|e| match e {
                Effect::Committed { seq } => Some(*seq),
                _ => None,
            })
            .expect("setup seq");
        let start = Instant::now();
        core.reduce(Event::WorkerPresented { epoch, seq })
            .expect("presented reduce");
        presented_lat.push(start.elapsed().as_nanos() as u64);
    }
    print_primitive(
        "session_core_worker_presented_running",
        &presented_lat,
        iters,
    );

    // 3. IPC encode/decode for Present (one descriptor reused across decodes).
    let meta = layer_meta();
    let mut buf = Vec::new();
    let mut encode_lat = Vec::with_capacity(iters);
    let mut seq = 1u64;
    for _ in 0..iters {
        let msg = Message::Present {
            epoch: 1,
            seq,
            layer: meta,
            damage: Vec::new(),
            snapshot_damage: Vec::new(),
        };
        seq = seq.wrapping_add(1);
        let start = Instant::now();
        encode_message_into(&msg, &mut buf).expect("encode present");
        encode_lat.push(start.elapsed().as_nanos() as u64);
    }
    print_primitive("ipc_encode_message_into_present", &encode_lat, iters);

    let raw_fd = rustix::fs::memfd_create(
        "pikes-primitive-fd",
        rustix::fs::MemfdFlags::CLOEXEC | rustix::fs::MemfdFlags::ALLOW_SEALING,
    )
    .expect("primitive memfd");
    let mut fd = Some(raw_fd);
    let mut decode_lat = Vec::with_capacity(iters);
    for _ in 0..iters {
        let owned = fd.take().expect("primitive fd");
        let start = Instant::now();
        let (msg, mut fds) = decode_message(&buf, vec![owned]).expect("decode present");
        decode_lat.push(start.elapsed().as_nanos() as u64);
        std::hint::black_box(&msg);
        fd = Some(fds.pop().expect("decode returned fd"));
    }
    print_primitive("ipc_decode_message_present", &decode_lat, iters);

    // 4. Arena SlotAllocator alloc/free of one page-rounded fixture slot.
    let mut allocator = SlotAllocator::new(ARENA_PAGE * 38);
    let mut alloc_lat = Vec::with_capacity(iters);
    let mut free_lat = Vec::with_capacity(iters);
    for _ in 0..iters {
        let start = Instant::now();
        let (offset, len) = allocator.alloc(SNAPSHOT_BYTES).expect("slot alloc");
        alloc_lat.push(start.elapsed().as_nanos() as u64);
        let start = Instant::now();
        allocator.free(offset, len);
        free_lat.push(start.elapsed().as_nanos() as u64);
    }
    print_primitive("arena_slot_allocator_alloc", &alloc_lat, iters);
    print_primitive("arena_slot_allocator_free", &free_lat, iters);

    // 5. Damage Rect union + clip operations.
    let old = layer_rect(&meta);
    let mut shifted_meta = meta;
    shifted_meta.x = 16;
    shifted_meta.y = 8;
    let new = layer_rect(&shifted_meta);
    let mut rect_lat = Vec::with_capacity(iters);
    for _ in 0..iters {
        let start = Instant::now();
        let damage = old.union(new).clip_to(OUTPUT_WIDTH, OUTPUT_HEIGHT);
        std::hint::black_box(damage);
        rect_lat.push(start.elapsed().as_nanos() as u64);
    }
    print_primitive("damage_rect_union_clip", &rect_lat, iters);

    // 6. Bounded journal ring record (allocation-free fixed-slot overwrite).
    let mut journal = Journal::new();
    let mut journal_lat = Vec::with_capacity(iters);
    for i in 0..iters {
        let start = Instant::now();
        let seq = journal.record(
            1,
            i as u64,
            JournalEvent::ClientConnected {
                connection: (i as u64) & 0xffff,
            },
        );
        std::hint::black_box(seq);
        journal_lat.push(start.elapsed().as_nanos() as u64);
    }
    assert_eq!(journal.len(), iters.min(JOURNAL_CAPACITY));
    assert_eq!(journal.total, iters as u64);
    assert_eq!(
        journal.dropped,
        iters.saturating_sub(JOURNAL_CAPACITY) as u64
    );
    print_primitive("journal_ring_record", &journal_lat, iters);
}

#[test]
fn workload8_nanosecond_primitives() {
    println!(
        "bench: workload8_nanosecond_primitives profile={} iterations={} timer=std_instant_now scope=isolated_in_process_primitives",
        profile_name(),
        if cfg!(debug_assertions) { 2_000 } else { 100_000 }
    );
    run_primitive_benchmarks();
}

// ---------------------------------------------------------------------------
// P8 multi-window WM/transaction benchmark court: deterministic tiled scenes
// with real clients, authority WM transactions and equivalent monolithic
// in-process Wayland control (arena and copy split transports).
// ---------------------------------------------------------------------------

const WM_MOD_ALT: u32 = 8;
const WM_MOD_ALT_SHIFT: u32 = 9;
const WM_KEY_1: u32 = 2;
const WM_KEY_2: u32 = 3;
const WM_KEY_H: u32 = 35;
const WM_KEY_L: u32 = 38;
const WM_KEY_0: u32 = 11;
const WM_MAX_PENDING: usize = 32;
const WM_IDLE_INTERVAL_MS: u64 = 400;
const WM_TX_CYCLE: [(u32, u32); 6] = [
    (WM_MOD_ALT, WM_KEY_H),
    (WM_MOD_ALT, WM_KEY_L),
    (WM_MOD_ALT_SHIFT, WM_KEY_H),
    (WM_MOD_ALT_SHIFT, WM_KEY_L),
    (WM_MOD_ALT, WM_KEY_2),
    (WM_MOD_ALT, WM_KEY_1),
];
const W15_TX_CYCLE: [(u32, u32); 8] = [
    (WM_MOD_ALT, WM_KEY_H),
    (WM_MOD_ALT, WM_KEY_L),
    (WM_MOD_ALT_SHIFT, WM_KEY_H),
    (WM_MOD_ALT_SHIFT, WM_KEY_L),
    (WM_MOD_ALT, WM_KEY_2),
    (WM_MOD_ALT, WM_KEY_1),
    (WM_MOD_ALT, WM_KEY_0),
    (WM_MOD_ALT, WM_KEY_1),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WmBenchMode {
    Monolithic,
    SplitArena,
    SplitCopy,
}

impl WmBenchMode {
    fn label(self) -> &'static str {
        match self {
            Self::Monolithic => "monolithic_control",
            Self::SplitArena => "split_arena",
            Self::SplitCopy => "split_copy",
        }
    }

    fn transport(self) -> &'static str {
        match self {
            Self::Monolithic => "memory",
            Self::SplitArena => "arena",
            Self::SplitCopy => "copy",
        }
    }

    fn is_split(self) -> bool {
        !matches!(self, Self::Monolithic)
    }

    fn launch(self) -> SessionProc {
        match self {
            Self::Monolithic => SessionProc::launch_bench_in_process_wm(),
            Self::SplitArena => SessionProc::launch_wm_with_transport("arena"),
            Self::SplitCopy => SessionProc::launch_wm_with_transport("copy"),
        }
    }
}

fn wm_color(client: usize, frame: u32) -> [u8; 4] {
    let h = frame.wrapping_mul(0x9E37_79B1)
        ^ ((client as u32).wrapping_add(1)).wrapping_mul(0x85EB_CA6B);
    [
        (h & 0xFF) as u8,
        ((h >> 8) & 0xFF) as u8,
        ((h >> 16) & 0xFF) as u8,
        0xFF,
    ]
}

fn wm_solid_layer(
    x: i32,
    y: i32,
    tile_w: u32,
    tile_h: u32,
    src_w: u32,
    src_h: u32,
    color: [u8; 4],
) -> SolidLayer {
    SolidLayer {
        x,
        y,
        tile_w,
        tile_h,
        src_w,
        src_h,
        color,
    }
}

fn wm_two_scene(frames: [u32; 2]) -> Vec<u8> {
    expected_solid_scene(&[
        wm_solid_layer(0, 0, 160, 240, 160, 240, wm_color(0, frames[0])),
        wm_solid_layer(160, 0, 160, 240, 160, 240, wm_color(1, frames[1])),
    ])
}

fn wm_three_scene(frames: [u32; 3]) -> Vec<u8> {
    expected_solid_scene(&[
        wm_solid_layer(0, 0, 160, 240, 160, 240, wm_color(0, frames[0])),
        wm_solid_layer(160, 0, 160, 120, 160, 120, wm_color(1, frames[1])),
        wm_solid_layer(160, 120, 160, 120, 160, 120, wm_color(2, frames[2])),
    ])
}

fn wm_sparse_scene(frames: [u32; 2]) -> Vec<u8> {
    expected_solid_scene(&[
        wm_solid_layer(0, 0, 160, 240, 160, 240, wm_color(0, frames[0])),
        wm_solid_layer(160, 0, 160, 240, 40, 30, wm_color(1, frames[1])),
    ])
}

fn wm_full_scene(client: usize, frame: u32) -> Vec<u8> {
    expected_solid_scene(&[wm_solid_layer(
        0,
        0,
        320,
        240,
        320,
        240,
        wm_color(client, frame),
    )])
}

fn status_u64(status: &BTreeMap<String, String>, key: &str) -> u64 {
    status
        .get(key)
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0)
}

fn status_delta(
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
    key: &str,
) -> u64 {
    status_u64(after, key).saturating_sub(status_u64(before, key))
}

fn wm_status_quiescent(status: &BTreeMap<String, String>) -> bool {
    status.get("phase").is_some_and(|v| v == "running")
        && status.get("restoring").is_some_and(|v| v == "0")
        && status.get("in_flight").is_some_and(|v| v == "0")
        && status.get("pending_callbacks").is_some_and(|v| v == "0")
        && status.get("wm_tx_pending").is_some_and(|v| v == "0")
        && status.get("scene_pending").is_some_and(|v| v == "0")
        && status.get("scene_generation") == status.get("scene_acked_generation")
}

fn launch_wm_bench(mode: WmBenchMode) -> SessionProc {
    let sess = mode.launch();
    sess.wait_epoch_running(1, T);
    let status = sess.status();
    assert_eq!(status["wm_enabled"], "1", "wm not enabled");
    assert_eq!(
        status["presenter"],
        if mode.is_split() {
            "worker"
        } else {
            "in-process"
        }
    );
    if mode.is_split() {
        assert!(sess.worker_pid() > 0, "split mode requires a worker");
    } else {
        assert_eq!(sess.worker_pid(), 0, "monolithic control has no worker");
    }
    sess
}

fn poll_wm_clients(clients: &[WmPipelinedClient], timeout: Duration) -> Result<Vec<bool>, String> {
    let ts = Timespec {
        tv_sec: timeout.as_secs() as i64,
        tv_nsec: timeout.subsec_nanos() as i64,
    };
    let mut pfds: Vec<PollFd<'_>> = clients
        .iter()
        .map(|c| {
            PollFd::new(
                c.connection(),
                PollFlags::IN | PollFlags::HUP | PollFlags::ERR,
            )
        })
        .collect();
    let polled = poll(&mut pfds, Some(&ts)).map_err(|e| format!("poll: {e}"))?;
    if polled == 0 {
        return Ok(vec![false; clients.len()]);
    }
    Ok(pfds
        .iter()
        .map(|p| {
            p.revents()
                .intersects(PollFlags::IN | PollFlags::HUP | PollFlags::ERR)
        })
        .collect())
}

fn wait_wm_client_quiet(client: &mut WmPipelinedClient, timeout: Duration) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    loop {
        client.dispatch_pending_and_absorb()?;
        if client.pending_callbacks() == 0 && !client.has_in_use_buffers() {
            client.dispatch_pending_and_absorb()?;
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "timeout waiting wm client quiet: pending={} in_use={}",
                client.pending_callbacks(),
                client.has_in_use_buffers()
            ));
        }
        let ready = poll_wm_clients(std::slice::from_ref(client), Duration::from_millis(10))?;
        if ready[0] {
            client.read_now()?;
        }
    }
}

fn drain_wm_clients(clients: &mut [WmPipelinedClient]) -> Result<(), String> {
    for client in clients.iter_mut() {
        client.dispatch_pending_and_absorb()?;
    }
    for _ in 0..8 {
        let ready = poll_wm_clients(clients, Duration::from_millis(2))?;
        if !ready.iter().any(|ready| *ready) {
            break;
        }
        for (index, is_ready) in ready.into_iter().enumerate() {
            if is_ready {
                clients[index].read_now()?;
            }
        }
    }
    for client in clients.iter_mut() {
        client.dispatch_pending_and_absorb()?;
    }
    Ok(())
}

fn wm_map_client(
    sess: &SessionProc,
    width: u32,
    height: u32,
    buffers: usize,
    color: [u8; 4],
    expected_windows: usize,
    timeout: Duration,
) -> WmPipelinedClient {
    let mut client = WmPipelinedClient::connect(&sess.socket_path, width, height, buffers)
        .expect("wm bench client connect");
    client.submit_color(color).expect("wm bench initial commit");
    wait_wm_client_quiet(&mut client, timeout).expect("wm bench initial callback/release");
    sess.wait_status(
        |s| {
            status_u64(s, "wm_windows") as usize == expected_windows
                && status_u64(s, "in_flight") == 0
                && status_u64(s, "pending_callbacks") == 0
        },
        timeout,
        &format!("wm bench {expected_windows} windows mapped"),
    );
    client
}

fn wm_shortcut(sess: &SessionProc, mods: u32, key: u32) -> Result<(), String> {
    let mods_resp = sess.ctl(&format!("synthetic-modifiers {mods} 0 0 0"));
    if !mods_resp.starts_with("ok") {
        return Err(format!("synthetic-modifiers failed: {mods_resp}"));
    }
    let press = sess.ctl(&format!("synthetic-key {key} pressed"));
    if !press.contains("consumed") {
        return Err(format!("shortcut press not consumed: {press}"));
    }
    let release = sess.ctl(&format!("synthetic-key {key} released"));
    if !release.contains("consumed") {
        return Err(format!("shortcut release not consumed: {release}"));
    }
    let reset = sess.ctl("synthetic-modifiers 0 0 0 0");
    if !reset.starts_with("ok") {
        return Err(format!("synthetic-modifiers reset failed: {reset}"));
    }
    Ok(())
}

struct WmDriverOutcome {
    wall: Duration,
    frames: usize,
    transactions: usize,
    latencies_ns: Vec<u64>,
    tx_latencies_ns: Vec<u64>,
    last_frames: Vec<u32>,
}

fn drive_wm_updates(
    clients: &mut [WmPipelinedClient],
    batches: &[Vec<u32>],
    max_pending: usize,
    timeout: Duration,
) -> Result<WmDriverOutcome, String> {
    assert_eq!(clients.len(), batches.len());
    let n = clients.len();
    let lat_start: Vec<usize> = clients.iter().map(|c| c.latencies_ns().len()).collect();
    let mut next_idx = vec![0usize; n];
    let deadline = Instant::now() + timeout;
    let wall_start = Instant::now();
    let mut cursor = 0usize;
    loop {
        for client in clients.iter_mut() {
            client.dispatch_pending_and_absorb()?;
        }
        let pending_total: usize = clients.iter().map(|c| c.pending_callbacks()).sum();
        if pending_total < max_pending {
            for _ in 0..n {
                let i = cursor % n;
                cursor = cursor.wrapping_add(1);
                if next_idx[i] < batches[i].len() && clients[i].has_free_buffer() {
                    let frame = batches[i][next_idx[i]];
                    clients[i].submit_color(wm_color(i, frame))?;
                    next_idx[i] += 1;
                }
            }
        }
        let all_submitted = (0..n).all(|i| next_idx[i] == batches[i].len());
        if all_submitted
            && clients
                .iter()
                .all(|c| c.pending_callbacks() == 0 && !c.has_in_use_buffers())
        {
            break;
        }
        let pending_now: usize = clients.iter().map(|c| c.pending_callbacks()).sum();
        let can_submit_more = pending_now < max_pending
            && (0..n).any(|i| next_idx[i] < batches[i].len() && clients[i].has_free_buffer());
        if can_submit_more {
            continue;
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(format!(
                "wm update driver timeout: submitted={next_idx:?} pending={:?}",
                clients
                    .iter()
                    .map(|c| c.pending_callbacks())
                    .collect::<Vec<_>>()
            ));
        }
        let slice = deadline
            .saturating_duration_since(now)
            .min(Duration::from_millis(20));
        let ready = poll_wm_clients(clients, slice)?;
        for (i, is_ready) in ready.into_iter().enumerate() {
            if is_ready {
                clients[i].read_now()?;
            }
        }
    }
    let wall = wall_start.elapsed();
    for client in clients.iter_mut() {
        client.dispatch_pending_and_absorb()?;
    }
    let latencies_ns: Vec<u64> = clients
        .iter()
        .enumerate()
        .flat_map(|(i, c)| c.latencies_ns()[lat_start[i]..].iter().copied())
        .collect();
    let frames = batches.iter().map(|batch| batch.len()).sum();
    let last_frames = batches
        .iter()
        .map(|batch| batch.last().copied().unwrap_or(0))
        .collect();
    Ok(WmDriverOutcome {
        wall,
        frames,
        transactions: 0,
        latencies_ns,
        tx_latencies_ns: Vec::new(),
        last_frames,
    })
}

#[allow(clippy::too_many_arguments)]
fn drive_wm_transactions(
    sess: &SessionProc,
    clients: &mut [WmPipelinedClient],
    start_frames: &[u32],
    total_commits: usize,
    transaction_every: usize,
    max_pending: usize,
    timeout: Duration,
    cycle: &[(u32, u32)],
) -> Result<WmDriverOutcome, String> {
    let n = clients.len();
    assert_eq!(start_frames.len(), n);
    assert!(n > 0 && transaction_every > 0);
    let lat_start: Vec<usize> = clients.iter().map(|c| c.latencies_ns().len()).collect();
    let mut last_frames = start_frames.to_vec();
    let mut submitted = 0usize;
    let mut next_tx_at = transaction_every;
    let mut tx_index = 0usize;
    let mut tx_latencies_ns = Vec::new();
    let deadline = Instant::now() + timeout;
    let wall_start = Instant::now();
    loop {
        for client in clients.iter_mut() {
            client.dispatch_pending_and_absorb()?;
        }
        let pending_total: usize = clients.iter().map(|c| c.pending_callbacks()).sum();
        if submitted < total_commits && pending_total < max_pending {
            for _ in 0..n {
                if submitted >= total_commits {
                    break;
                }
                // Deterministic round-robin submission order: the next commit
                // always targets `submitted % n`, independent of which client
                // has released a buffer first. This keeps the workspace/commit
                // interleaving identical for monolithic and split modes.
                let i = submitted % n;
                if !clients[i].has_free_buffer() {
                    break;
                }
                last_frames[i] = last_frames[i].wrapping_add(1);
                let frame = last_frames[i];
                clients[i].submit_color(wm_color(i, frame))?;
                submitted += 1;
                if submitted == next_tx_at && submitted <= total_commits {
                    let (mods, key) = cycle[tx_index % cycle.len()];
                    let tx_start = Instant::now();
                    wm_shortcut(sess, mods, key)?;
                    tx_latencies_ns.push(tx_start.elapsed().as_nanos() as u64);
                    tx_index += 1;
                    next_tx_at += transaction_every;
                }
            }
        }
        let all_submitted = submitted == total_commits;
        let all_tx_issued = next_tx_at > total_commits;
        if all_submitted
            && all_tx_issued
            && clients
                .iter()
                .all(|c| c.pending_callbacks() == 0 && !c.has_in_use_buffers())
            && wm_status_quiescent(&sess.status())
        {
            break;
        }
        let pending_now: usize = clients.iter().map(|c| c.pending_callbacks()).sum();
        let can_submit_more = submitted < total_commits
            && pending_now < max_pending
            && clients[submitted % n].has_free_buffer();
        if can_submit_more {
            continue;
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(format!(
                "wm transaction driver timeout: submitted={submitted}/{total_commits} tx={tx_index} pending={:?}",
                clients
                    .iter()
                    .map(|c| c.pending_callbacks())
                    .collect::<Vec<_>>()
            ));
        }
        let slice = if all_submitted && all_tx_issued {
            deadline
                .saturating_duration_since(now)
                .min(Duration::from_millis(1))
        } else {
            deadline
                .saturating_duration_since(now)
                .min(Duration::from_millis(20))
        };
        let ready = poll_wm_clients(clients, slice)?;
        for (i, is_ready) in ready.into_iter().enumerate() {
            if is_ready {
                clients[i].read_now()?;
            }
        }
    }
    let wall = wall_start.elapsed();
    for client in clients.iter_mut() {
        client.dispatch_pending_and_absorb()?;
    }
    let latencies_ns: Vec<u64> = clients
        .iter()
        .enumerate()
        .flat_map(|(i, c)| c.latencies_ns()[lat_start[i]..].iter().copied())
        .collect();
    Ok(WmDriverOutcome {
        wall,
        frames: total_commits,
        transactions: tx_index,
        latencies_ns,
        tx_latencies_ns,
        last_frames,
    })
}

struct WmMetrics {
    mode: WmBenchMode,
    wall: Duration,
    frames: usize,
    transactions: usize,
    client_cpu_ns: u64,
    server_cpu_ns: u64,
    server_cpu_source: &'static str,
    server_ticks: u64,
    server_minflt: u64,
    server_vol: u64,
    server_nonvol: u64,
    latencies_ns: Vec<u64>,
    tx_latencies_ns: Vec<u64>,
    idle_authority_rss_kib: u64,
    idle_worker_rss_kib: u64,
    end_authority_rss_kib: u64,
    end_worker_rss_kib: u64,
    end_authority_fds: usize,
    end_worker_fds: usize,
    end_worker_threads: u64,
    worker_pid: u32,
    snapshots_created: u64,
    snapshot_bytes_copied: u64,
    ipc_messages: u64,
    ipc_fds_passed: u64,
    output_frames: u64,
    hidden_commits: u64,
    worker_reused_layers: u64,
    worker_composed_pixels: u64,
    worker_full_recomposes: u64,
    worker_damage_recomposes: u64,
    worker_skipped_composes: u64,
    wm_commands: u64,
    wm_tx_accepted: u64,
    wm_tx_deferred: u64,
    wm_tx_coalesced: u64,
    scene_generation_delta: u64,
    rejected_commits: u64,
    stale_rejected: u64,
    duplicates_ignored: u64,
    arena_allocations: u64,
    arena_reuses: u64,
    arena_retiring_slots: u64,
    arena_free_bytes: u64,
    accepted_connections: u64,
    active_connections: u64,
    active_connection_ids: String,
    workers_spawned: u64,
    wm_layout_recomputes: u64,
    wm_layout_cache_reuses: u64,
}

#[allow(clippy::too_many_arguments)]
fn build_wm_metrics(
    mode: WmBenchMode,
    sess: &SessionProc,
    worker_pid: u32,
    idle_authority_rss_kib: u64,
    idle_worker_rss_kib: u64,
    before: ProcSample,
    after: ProcSample,
    wall: Duration,
    frames: usize,
    transactions: usize,
    latencies_ns: Vec<u64>,
    tx_latencies_ns: Vec<u64>,
    before_status: &BTreeMap<String, String>,
    after_status: &BTreeMap<String, String>,
    before_output_seq: u64,
    after_output_seq: u64,
) -> WmMetrics {
    let window = window_delta(before, after, wall);
    let end_authority_rss_kib = sess.rss_kib();
    let end_worker_rss_kib = proc_status_kv(worker_pid, "VmRSS:");
    let end_authority_fds = sess.fd_count();
    let end_worker_fds = proc_fd_count(worker_pid);
    let end_worker_threads = proc_status_kv(worker_pid, "Threads:");
    WmMetrics {
        mode,
        wall,
        frames,
        transactions,
        client_cpu_ns: window.client_cpu_ns,
        server_cpu_ns: window.server_cpu_ns,
        server_cpu_source: window.server_cpu_source,
        server_ticks: window.server_ticks,
        server_minflt: window.server_minflt,
        server_vol: window.server_vol,
        server_nonvol: window.server_nonvol,
        latencies_ns,
        tx_latencies_ns,
        idle_authority_rss_kib,
        idle_worker_rss_kib,
        end_authority_rss_kib,
        end_worker_rss_kib,
        end_authority_fds,
        end_worker_fds,
        end_worker_threads,
        worker_pid,
        snapshots_created: status_delta(before_status, after_status, "snapshots_created"),
        snapshot_bytes_copied: status_delta(before_status, after_status, "snapshot_bytes_copied"),
        ipc_messages: status_delta(before_status, after_status, "ipc_messages"),
        ipc_fds_passed: status_delta(before_status, after_status, "ipc_fds_passed"),
        output_frames: after_output_seq.saturating_sub(before_output_seq),
        hidden_commits: status_delta(before_status, after_status, "hidden_commits"),
        worker_reused_layers: status_delta(before_status, after_status, "worker_reused_layers"),
        worker_composed_pixels: status_delta(before_status, after_status, "worker_composed_pixels"),
        worker_full_recomposes: status_delta(before_status, after_status, "worker_full_recomposes"),
        worker_damage_recomposes: status_delta(
            before_status,
            after_status,
            "worker_damage_recomposes",
        ),
        worker_skipped_composes: status_delta(
            before_status,
            after_status,
            "worker_skipped_composes",
        ),
        wm_commands: status_delta(before_status, after_status, "wm_commands"),
        wm_tx_accepted: status_delta(before_status, after_status, "wm_tx_accepted"),
        wm_tx_deferred: status_delta(before_status, after_status, "wm_tx_deferred"),
        wm_tx_coalesced: status_delta(before_status, after_status, "wm_tx_coalesced"),
        scene_generation_delta: status_delta(before_status, after_status, "scene_generation"),
        rejected_commits: status_delta(before_status, after_status, "rejected_commits"),
        stale_rejected: status_delta(before_status, after_status, "stale_rejected"),
        duplicates_ignored: status_delta(before_status, after_status, "duplicates_ignored"),
        arena_allocations: status_delta(before_status, after_status, "arena_allocations"),
        arena_reuses: status_delta(before_status, after_status, "arena_reuses"),
        arena_retiring_slots: status_u64(after_status, "arena_retiring_slots"),
        arena_free_bytes: status_u64(after_status, "arena_free_bytes"),
        accepted_connections: status_u64(after_status, "accepted_connections"),
        active_connections: status_u64(after_status, "active_connections"),
        active_connection_ids: after_status
            .get("active_connection_ids")
            .cloned()
            .unwrap_or_default(),
        workers_spawned: status_u64(after_status, "workers_spawned"),
        wm_layout_recomputes: status_delta(before_status, after_status, "wm_layout_recomputes"),
        wm_layout_cache_reuses: status_delta(before_status, after_status, "wm_layout_cache_reuses"),
    }
}

fn print_wm_mode(workload: &str, m: &WmMetrics) {
    let lat = stats_us(&m.latencies_ns);
    let frames = m.frames.max(1) as f64;
    let wall_s = m.wall.as_secs_f64().max(1e-9);
    let fps = m.frames as f64 / wall_s;
    let client_us = m.client_cpu_ns as f64 / frames / 1000.0;
    let server_us = m.server_cpu_ns as f64 / frames / 1000.0;
    let total_us = client_us + server_us;
    println!(
        "bench: {workload} mode={} transport={} profile={} frames={} wm_transactions={} wall_ms={:.1} frames_per_sec={:.1} total_cpu_us_per_frame={:.2} client_cpu_us_per_frame={:.2} authority_plus_worker_cpu_us_per_frame={:.2} server_cpu_source={} server_ticks_10ms={} minflt={} voluntary_ctx_per_frame={:.3} nonvoluntary_ctx_per_frame={:.3} idle_authority_rss_kib={} idle_worker_rss_kib={} end_authority_rss_kib={} end_worker_rss_kib={} end_authority_fds={} end_worker_fds={} end_worker_threads={} worker_pid={}",
        m.mode.label(),
        m.mode.transport(),
        profile_name(),
        m.frames,
        m.transactions,
        m.wall.as_secs_f64() * 1000.0,
        fps,
        total_us,
        client_us,
        server_us,
        m.server_cpu_source,
        m.server_ticks,
        m.server_minflt,
        m.server_vol as f64 / frames,
        m.server_nonvol as f64 / frames,
        m.idle_authority_rss_kib,
        m.idle_worker_rss_kib,
        m.end_authority_rss_kib,
        m.end_worker_rss_kib,
        m.end_authority_fds,
        m.end_worker_fds,
        m.end_worker_threads,
        m.worker_pid
    );
    println!(
        "bench: {workload} mode={} latency_us p50={:.1} p95={:.1} p99={:.1} max={:.1} mean={:.1}",
        m.mode.label(),
        lat.p50_us,
        lat.p95_us,
        lat.p99_us,
        lat.max_us,
        lat.mean_us
    );
    if !m.tx_latencies_ns.is_empty() {
        let tx = stats_us(&m.tx_latencies_ns);
        println!(
            "bench: {workload} mode={} wm_transaction_latency_us p50={:.1} p95={:.1} p99={:.1} max={:.1} mean={:.1} transactions={}",
            m.mode.label(),
            tx.p50_us,
            tx.p95_us,
            tx.p99_us,
            tx.max_us,
            tx.mean_us,
            m.transactions
        );
    }
    println!(
        "bench: {workload} mode={} stats output_frames={} hidden_commits={} snapshots_created={} snapshot_bytes_copied={} ipc_messages={} ipc_fds_passed={} worker_reused_layers={} worker_composed_pixels={} worker_full_recomposes={} worker_damage_recomposes={} worker_skipped_composes={} wm_commands={} wm_tx_accepted={} wm_tx_deferred={} wm_tx_coalesced={} wm_layout_recomputes={} wm_layout_cache_reuses={} scene_generation_delta={} rejected_commits={} stale_rejected={} duplicates_ignored={} arena_allocations={} arena_reuses={} arena_retiring_slots={} arena_free_bytes={} accepted_connections={} active_connections={} active_connection_ids={} workers_spawned={}",
        m.mode.label(),
        m.output_frames,
        m.hidden_commits,
        m.snapshots_created,
        m.snapshot_bytes_copied,
        m.ipc_messages,
        m.ipc_fds_passed,
        m.worker_reused_layers,
        m.worker_composed_pixels,
        m.worker_full_recomposes,
        m.worker_damage_recomposes,
        m.worker_skipped_composes,
        m.wm_commands,
        m.wm_tx_accepted,
        m.wm_tx_deferred,
        m.wm_tx_coalesced,
        m.wm_layout_recomputes,
        m.wm_layout_cache_reuses,
        m.scene_generation_delta,
        m.rejected_commits,
        m.stale_rejected,
        m.duplicates_ignored,
        m.arena_allocations,
        m.arena_reuses,
        m.arena_retiring_slots,
        m.arena_free_bytes,
        m.accepted_connections,
        m.active_connections,
        m.active_connection_ids,
        m.workers_spawned
    );
}

fn print_wm_idle_mode(workload: &str, m: &WmMetrics) {
    let secs = m.wall.as_secs_f64().max(1e-9);
    let cpu_us = m.server_cpu_ns as f64 / 1000.0;
    println!(
        "bench: {workload} mode={} transport={} profile={} windows=3 interval_ms={} frames=0 server_worker_cpu_ns={} server_worker_cpu_us={:.1} server_worker_cpu_us_per_sec={:.1} voluntary_ctx_switches={} nonvoluntary_ctx_switches={} authority_rss_kib={} worker_rss_kib={} authority_fds={} worker_fds={} server_cpu_source={} end_authority_rss_kib={} end_worker_rss_kib={} worker_pid={} accepted_connections={} active_connections={}",
        m.mode.label(),
        m.mode.transport(),
        profile_name(),
        m.wall.as_millis(),
        m.server_cpu_ns,
        cpu_us,
        cpu_us / secs,
        m.server_vol,
        m.server_nonvol,
        m.idle_authority_rss_kib,
        m.idle_worker_rss_kib,
        m.end_authority_fds,
        m.end_worker_fds,
        m.server_cpu_source,
        m.end_authority_rss_kib,
        m.end_worker_rss_kib,
        m.worker_pid,
        m.accepted_connections,
        m.active_connections
    );
}

fn assert_wm_clients_complete(clients: &[WmPipelinedClient]) {
    for (index, client) in clients.iter().enumerate() {
        assert!(
            client.all_callbacks_once(),
            "client {index} callbacks not exactly once"
        );
        assert!(
            client.callback_counts_all_one(),
            "client {index} duplicate callback"
        );
        assert!(
            client.releases_complete(),
            "client {index} releases incomplete"
        );
    }
}

fn assert_wm_common_invariants(
    workload: &str,
    mode: WmBenchMode,
    metrics: &WmMetrics,
    before_status: &BTreeMap<String, String>,
    after_status: &BTreeMap<String, String>,
    expected_connections: usize,
    expected_worker_pid: u32,
) {
    assert_eq!(
        metrics.accepted_connections,
        expected_connections as u64,
        "{workload} {} accepted connections",
        mode.label()
    );
    assert_eq!(
        metrics.active_connections,
        expected_connections as u64,
        "{workload} {} active connections",
        mode.label()
    );
    assert_eq!(metrics.rejected_commits, 0, "{workload} rejected commits");
    assert_eq!(metrics.stale_rejected, 0, "{workload} stale rejected");
    assert_eq!(metrics.duplicates_ignored, 0, "{workload} duplicates");
    assert_eq!(
        metrics.worker_pid, expected_worker_pid,
        "{workload} worker pid"
    );
    assert_eq!(
        after_status["workers_spawned"], before_status["workers_spawned"],
        "{workload} worker restarted"
    );
    assert_eq!(
        after_status["active_connection_ids"], before_status["active_connection_ids"],
        "{workload} connection identity changed"
    );
    if mode == WmBenchMode::SplitArena {
        assert_eq!(
            metrics.arena_retiring_slots, 0,
            "{workload} arena quarantined"
        );
        assert!(metrics.arena_free_bytes > 0, "{workload} arena exhausted");
    } else {
        assert_eq!(metrics.arena_free_bytes, 0);
        assert_eq!(metrics.arena_retiring_slots, 0);
    }
}

fn compare_wm(workload: &str, mono: &WmMetrics, split: &WmMetrics, output_parity: bool) {
    let mono_lat = stats_us(&mono.latencies_ns);
    let split_lat = stats_us(&split.latencies_ns);
    let mono_frames = mono.frames.max(1) as f64;
    let split_frames = split.frames.max(1) as f64;
    let mono_cpu = (mono.client_cpu_ns + mono.server_cpu_ns) as f64 / mono_frames / 1000.0;
    let split_cpu = (split.client_cpu_ns + split.server_cpu_ns) as f64 / split_frames / 1000.0;
    let cpu_ratio = if mono_cpu > 0.0 {
        split_cpu / mono_cpu
    } else {
        0.0
    };
    let overhead_pct = (cpu_ratio - 1.0) * 100.0;
    let mono_fps = mono.frames as f64 / mono.wall.as_secs_f64().max(1e-9);
    let split_fps = split.frames as f64 / split.wall.as_secs_f64().max(1e-9);
    let throughput_ratio = if mono_fps > 0.0 {
        split_fps / mono_fps
    } else {
        0.0
    };
    let parity_output = !output_parity || mono.output_frames == split.output_frames;
    let parity_snapshots = mono.snapshots_created == split.snapshots_created
        && mono.snapshot_bytes_copied == split.snapshot_bytes_copied;
    // Composition decisions must match exactly. The split worker additionally
    // counts a layer as reused when only its placement/style metadata changed
    // (identical imported pixels), while the in-process control still derives
    // reuse telemetry from full metadata equality; only that counter may
    // differ, and split reuse is never lower.
    let parity_worker_stats = split.worker_reused_layers >= mono.worker_reused_layers
        && mono.worker_composed_pixels == split.worker_composed_pixels
        && mono.worker_full_recomposes == split.worker_full_recomposes
        && mono.worker_damage_recomposes == split.worker_damage_recomposes
        && mono.worker_skipped_composes == split.worker_skipped_composes;
    let parity_hidden = mono.hidden_commits == split.hidden_commits;
    let parity_wm = mono.wm_commands == split.wm_commands
        && mono.wm_tx_accepted == split.wm_tx_accepted
        && mono.wm_tx_deferred == split.wm_tx_deferred
        && mono.wm_tx_coalesced == split.wm_tx_coalesced;
    println!(
        "bench: {workload}_compare mode_mono={} mode_split={} frames_mono={} frames_split={} wm_transactions_mono={} wm_transactions_split={} mono_frames_per_sec={:.1} split_frames_per_sec={:.1} throughput_ratio_split_over_mono={:.2}x mono_total_cpu_us_per_frame={:.2} split_total_cpu_us_per_frame={:.2} cpu_ratio={:.2}x overhead_pct={:.1} mono_p50_us={:.1} split_p50_us={:.1} mono_p99_us={:.1} split_p99_us={:.1} mono_vol_ctx_per_frame={:.3} split_vol_ctx_per_frame={:.3} mono_nonvol_ctx_per_frame={:.3} split_nonvol_ctx_per_frame={:.3} parity_output_frames_equal={} parity_snapshots_equal={} parity_worker_stats_equal={} parity_hidden_equal={} parity_wm_equal={}",
        mono.mode.label(),
        split.mode.label(),
        mono.frames,
        split.frames,
        mono.transactions,
        split.transactions,
        mono_fps,
        split_fps,
        throughput_ratio,
        mono_cpu,
        split_cpu,
        cpu_ratio,
        overhead_pct,
        mono_lat.p50_us,
        split_lat.p50_us,
        mono_lat.p99_us,
        split_lat.p99_us,
        mono.server_vol as f64 / mono_frames,
        split.server_vol as f64 / split_frames,
        mono.server_nonvol as f64 / mono_frames,
        split.server_nonvol as f64 / split_frames,
        u8::from(parity_output),
        u8::from(parity_snapshots),
        u8::from(parity_worker_stats),
        u8::from(parity_hidden),
        u8::from(parity_wm)
    );
    assert!(parity_output, "{workload}: output frame parity failed");
    assert!(parity_snapshots, "{workload}: snapshot parity failed");
    assert!(
        parity_worker_stats,
        "{workload}: worker composition stats parity failed"
    );
    assert!(parity_hidden, "{workload}: hidden commit parity failed");
    assert!(
        parity_wm,
        "{workload}: WM transaction counter parity failed"
    );
    assert_eq!(mono.rejected_commits, 0);
    assert_eq!(split.rejected_commits, 0);
    assert_eq!(mono.stale_rejected, 0);
    assert_eq!(split.stale_rejected, 0);
    assert_eq!(mono.duplicates_ignored, 0);
    assert_eq!(split.duplicates_ignored, 0);
}

fn compare_wm_idle(workload: &str, mono: &WmMetrics, split: &WmMetrics) {
    let secs = mono.wall.as_secs_f64().max(1e-9);
    let mono_us_s = mono.server_cpu_ns as f64 / 1000.0 / secs;
    let split_us_s = split.server_cpu_ns as f64 / 1000.0 / secs;
    let parity = mono.output_frames == split.output_frames
        && mono.snapshots_created == split.snapshots_created
        && mono.wm_commands == split.wm_commands
        && mono.hidden_commits == split.hidden_commits;
    println!(
        "bench: {workload}_compare mode_mono={} mode_split={} mono_server_worker_cpu_ns={} split_server_worker_cpu_ns={} mono_cpu_us_per_sec={:.1} split_cpu_us_per_sec={:.1} mono_ctx_switches={} split_ctx_switches={} mono_rss_kib={} split_authority_plus_worker_rss_kib={} parity_output_frames_equal={} parity_snapshots_equal={} parity_wm_equal={} parity_hidden_equal={}",
        mono.mode.label(),
        split.mode.label(),
        mono.server_cpu_ns,
        split.server_cpu_ns,
        mono_us_s,
        split_us_s,
        mono.server_vol + mono.server_nonvol,
        split.server_vol + split.server_nonvol,
        mono.end_authority_rss_kib,
        split.end_authority_rss_kib + split.end_worker_rss_kib,
        u8::from(mono.output_frames == split.output_frames),
        u8::from(mono.snapshots_created == split.snapshots_created),
        u8::from(mono.wm_commands == split.wm_commands),
        u8::from(mono.hidden_commits == split.hidden_commits)
    );
    assert!(parity, "{workload}: idle parity failed");
}

fn run_w9_case(mode: WmBenchMode) -> WmMetrics {
    let mut sess = launch_wm_bench(mode);
    let worker_pid = sess.worker_pid();
    let epoch = sess.epoch();
    let idle_authority_rss_kib = sess.rss_kib();
    let idle_worker_rss_kib = proc_status_kv(worker_pid, "VmRSS:");
    let mut clients = vec![
        wm_map_client(&sess, 160, 240, 4, wm_color(0, 0), 1, T),
        wm_map_client(&sess, 160, 240, 4, wm_color(1, 0), 2, T),
    ];
    drain_wm_clients(&mut clients).expect("w9 drain");
    sess.wait_output_raw(epoch, &wm_two_scene([0, 0]), T, "w9 initial output");
    let warm: u32 = if cfg!(debug_assertions) { 2 } else { 8 };
    let frames: u32 = if cfg!(debug_assertions) { 12 } else { 600 };
    let warm_batches = vec![(1..=warm).collect::<Vec<u32>>(), Vec::new()];
    drive_wm_updates(&mut clients, &warm_batches, WM_MAX_PENDING, T).expect("w9 warmup");
    let (before_header, _) =
        sess.wait_output_raw(epoch, &wm_two_scene([warm, 0]), T, "w9 warm output");
    let before_status = sess.wait_status(wm_status_quiescent, T, "w9 warm quiescent");
    let before = proc_sample(&sess, worker_pid);
    let measured_batches = vec![
        ((warm + 1)..=(warm + frames)).collect::<Vec<u32>>(),
        Vec::new(),
    ];
    let outcome =
        drive_wm_updates(&mut clients, &measured_batches, WM_MAX_PENDING, T).expect("w9 measured");
    let after = proc_sample(&sess, worker_pid);
    let after_status = sess.wait_status(wm_status_quiescent, T, "w9 measured quiescent");
    let final_frames = [warm + frames, 0];
    let expected_final = wm_two_scene(final_frames);
    let (after_header, final_pixels) =
        sess.wait_output_raw(epoch, &expected_final, T, "w9 final output");
    assert_eq!(final_pixels, expected_final);
    assert_eq!(sess.worker_pid(), worker_pid, "w9 worker changed");
    assert_wm_clients_complete(&clients);
    let metrics = build_wm_metrics(
        mode,
        &sess,
        worker_pid,
        idle_authority_rss_kib,
        idle_worker_rss_kib,
        before,
        after,
        outcome.wall,
        outcome.frames,
        outcome.transactions,
        outcome.latencies_ns,
        outcome.tx_latencies_ns,
        &before_status,
        &after_status,
        before_header.seq,
        after_header.seq,
    );
    assert_wm_common_invariants(
        "workload9_wm_two_window_single_updater",
        mode,
        &metrics,
        &before_status,
        &after_status,
        2,
        worker_pid,
    );
    assert_eq!(metrics.frames, frames as usize);
    assert_eq!(metrics.output_frames, frames as u64);
    assert_eq!(metrics.worker_reused_layers, frames as u64);
    assert_eq!(metrics.worker_damage_recomposes, frames as u64);
    assert_eq!(metrics.worker_full_recomposes, 0);
    assert_eq!(metrics.worker_skipped_composes, 0);
    assert_eq!(metrics.worker_composed_pixels, frames as u64 * 160 * 240);
    assert_eq!(metrics.snapshots_created, frames as u64);
    assert_eq!(metrics.snapshot_bytes_copied, frames as u64 * 160 * 240 * 4);
    assert_eq!(metrics.hidden_commits, 0);
    assert_eq!(metrics.wm_commands, 0);
    assert_eq!(metrics.wm_tx_accepted, frames as u64);
    match mode {
        WmBenchMode::Monolithic => {
            assert_eq!(metrics.ipc_messages, 0);
            assert_eq!(metrics.ipc_fds_passed, 0);
        }
        WmBenchMode::SplitArena => {
            assert_eq!(metrics.ipc_messages, frames as u64);
            assert_eq!(metrics.ipc_fds_passed, 0);
        }
        WmBenchMode::SplitCopy => {
            assert_eq!(metrics.ipc_messages, frames as u64);
            assert_eq!(
                metrics.ipc_fds_passed, frames as u64,
                "single-layer Present sends only the changed layer"
            );
        }
    }
    sess.quit();
    metrics
}

#[test]
fn workload9_wm_two_window_single_updater() {
    let warm: u32 = if cfg!(debug_assertions) { 2 } else { 8 };
    let frames: u32 = if cfg!(debug_assertions) { 12 } else { 600 };
    println!(
        "bench: workload9_wm_two_window_single_updater profile={} geometry=320x240 headless clients=2 sources=160x240+160x240 buffers=4 frames={frames} warmup={warm} workload=two_window_tiled_single_updater_modes=monolithic_control,split_arena,split_copy",
        profile_name()
    );
    let mono = run_w9_case(WmBenchMode::Monolithic);
    let arena = run_w9_case(WmBenchMode::SplitArena);
    let copy = run_w9_case(WmBenchMode::SplitCopy);
    for metrics in [&mono, &arena, &copy] {
        print_wm_mode("workload9_wm_two_window_single_updater", metrics);
    }
    compare_wm(
        "workload9_wm_two_window_single_updater",
        &mono,
        &arena,
        true,
    );
    compare_wm("workload9_wm_two_window_single_updater", &mono, &copy, true);
    assert_eq!(mono.frames, frames as usize);
    assert_eq!(arena.frames, frames as usize);
    assert_eq!(copy.frames, frames as usize);
}

fn run_w10_case(mode: WmBenchMode) -> WmMetrics {
    let mut sess = launch_wm_bench(mode);
    let worker_pid = sess.worker_pid();
    let epoch = sess.epoch();
    let idle_authority_rss_kib = sess.rss_kib();
    let idle_worker_rss_kib = proc_status_kv(worker_pid, "VmRSS:");
    let mut clients = vec![
        wm_map_client(&sess, 160, 240, 4, wm_color(0, 0), 1, T),
        wm_map_client(&sess, 160, 120, 4, wm_color(1, 0), 2, T),
        wm_map_client(&sess, 160, 120, 4, wm_color(2, 0), 3, T),
    ];
    drain_wm_clients(&mut clients).expect("w10 drain");
    sess.wait_output_raw(epoch, &wm_three_scene([0, 0, 0]), T, "w10 initial output");
    let warm: u32 = if cfg!(debug_assertions) { 2 } else { 6 };
    let fpc: u32 = if cfg!(debug_assertions) { 5 } else { 250 };
    let warm_frames = (1..=warm).collect::<Vec<u32>>();
    let warm_batches = vec![warm_frames.clone(), warm_frames.clone(), warm_frames];
    drive_wm_updates(&mut clients, &warm_batches, WM_MAX_PENDING, T).expect("w10 warmup");
    let (before_header, _) = sess.wait_output_raw(
        epoch,
        &wm_three_scene([warm, warm, warm]),
        T,
        "w10 warm output",
    );
    let before_status = sess.wait_status(wm_status_quiescent, T, "w10 warm quiescent");
    let before = proc_sample(&sess, worker_pid);
    let measured: Vec<u32> = ((warm + 1)..=(warm + fpc)).collect();
    let measured_batches = vec![measured.clone(), measured.clone(), measured];
    let outcome =
        drive_wm_updates(&mut clients, &measured_batches, WM_MAX_PENDING, T).expect("w10 measured");
    let after = proc_sample(&sess, worker_pid);
    let after_status = sess.wait_status(wm_status_quiescent, T, "w10 measured quiescent");
    let final_frame = warm + fpc;
    let expected_final = wm_three_scene([final_frame, final_frame, final_frame]);
    let (after_header, final_pixels) =
        sess.wait_output_raw(epoch, &expected_final, T, "w10 final output");
    assert_eq!(final_pixels, expected_final);
    assert_eq!(sess.worker_pid(), worker_pid, "w10 worker changed");
    assert_wm_clients_complete(&clients);
    let metrics = build_wm_metrics(
        mode,
        &sess,
        worker_pid,
        idle_authority_rss_kib,
        idle_worker_rss_kib,
        before,
        after,
        outcome.wall,
        outcome.frames,
        outcome.transactions,
        outcome.latencies_ns,
        outcome.tx_latencies_ns,
        &before_status,
        &after_status,
        before_header.seq,
        after_header.seq,
    );
    assert_wm_common_invariants(
        "workload10_wm_three_window_independent_updaters",
        mode,
        &metrics,
        &before_status,
        &after_status,
        3,
        worker_pid,
    );
    let total = (fpc * 3) as usize;
    assert_eq!(metrics.frames, total);
    assert_eq!(metrics.output_frames, total as u64);
    assert_eq!(metrics.worker_reused_layers, (fpc as u64) * 6);
    assert_eq!(metrics.worker_damage_recomposes, total as u64);
    assert_eq!(metrics.worker_full_recomposes, 0);
    assert_eq!(metrics.worker_skipped_composes, 0);
    assert_eq!(metrics.worker_composed_pixels, (fpc as u64) * 76_800);
    assert_eq!(metrics.snapshots_created, total as u64);
    assert_eq!(metrics.snapshot_bytes_copied, (fpc as u64) * 307_200);
    assert_eq!(metrics.hidden_commits, 0);
    assert_eq!(metrics.wm_commands, 0);
    assert_eq!(metrics.wm_tx_accepted, total as u64);
    match mode {
        WmBenchMode::Monolithic => {
            assert_eq!(metrics.ipc_messages, 0);
            assert_eq!(metrics.ipc_fds_passed, 0);
        }
        WmBenchMode::SplitArena => {
            assert_eq!(metrics.ipc_messages, total as u64);
            assert_eq!(metrics.ipc_fds_passed, 0);
        }
        WmBenchMode::SplitCopy => {
            assert_eq!(metrics.ipc_messages, total as u64);
            assert_eq!(
                metrics.ipc_fds_passed, total as u64,
                "single-layer Present sends only the changed layer"
            );
        }
    }
    sess.quit();
    metrics
}

#[test]
fn workload10_wm_three_window_independent_updaters() {
    let warm: u32 = if cfg!(debug_assertions) { 2 } else { 6 };
    let fpc: u32 = if cfg!(debug_assertions) { 5 } else { 250 };
    println!(
        "bench: workload10_wm_three_window_independent_updaters profile={} geometry=320x240 headless clients=3 sources=160x240+160x120+160x120 buffers=4 frames_per_client={fpc} total_frames={} warmup={warm} workload=three_window_tiled_all_updating_modes=monolithic_control,split_arena,split_copy",
        profile_name(),
        fpc * 3
    );
    let mono = run_w10_case(WmBenchMode::Monolithic);
    let arena = run_w10_case(WmBenchMode::SplitArena);
    let copy = run_w10_case(WmBenchMode::SplitCopy);
    for metrics in [&mono, &arena, &copy] {
        print_wm_mode("workload10_wm_three_window_independent_updaters", metrics);
    }
    compare_wm(
        "workload10_wm_three_window_independent_updaters",
        &mono,
        &arena,
        true,
    );
    compare_wm(
        "workload10_wm_three_window_independent_updaters",
        &mono,
        &copy,
        true,
    );
    assert_eq!(mono.frames, (fpc * 3) as usize);
    assert_eq!(arena.frames, (fpc * 3) as usize);
    assert_eq!(copy.frames, (fpc * 3) as usize);
}

fn run_w11_case(mode: WmBenchMode) -> WmMetrics {
    let mut sess = launch_wm_bench(mode);
    let worker_pid = sess.worker_pid();
    let epoch = sess.epoch();
    let idle_authority_rss_kib = sess.rss_kib();
    let idle_worker_rss_kib = proc_status_kv(worker_pid, "VmRSS:");
    let mut clients = vec![
        wm_map_client(&sess, 160, 240, 4, wm_color(0, 0), 1, T),
        wm_map_client(&sess, 160, 240, 4, wm_color(1, 0), 2, T),
    ];
    wm_shortcut(&sess, WM_MOD_ALT, WM_KEY_2).expect("w11 switch ws2 empty");
    sess.wait_status(
        |s| {
            status_u64(s, "workspace") == 2
                && status_u64(s, "wm_visible") == 0
                && wm_status_quiescent(s)
        },
        T,
        "w11 ws2 empty",
    );
    clients.push(wm_map_client(&sess, 160, 240, 4, wm_color(2, 0), 3, T));
    clients.push(wm_map_client(&sess, 160, 240, 4, wm_color(3, 0), 4, T));
    wm_shortcut(&sess, WM_MOD_ALT, WM_KEY_1).expect("w11 back to ws1");
    let initial_status = sess.wait_status(
        |s| {
            status_u64(s, "workspace") == 1
                && status_u64(s, "wm_visible") == 2
                && wm_status_quiescent(s)
        },
        T,
        "w11 ws1 restored",
    );
    let layout = parse_wm_layout(&initial_status).expect("w11 initial layout");
    let visible: Vec<_> = layout.iter().filter(|entry| entry.visible).collect();
    assert_eq!(visible.len(), 2, "w11 initial visible windows");
    assert_eq!(visible[0].x, 0);
    assert_eq!(visible[0].tile_w, 160);
    assert_eq!(visible[1].x, 160);
    assert_eq!(visible[1].tile_w, 160);
    drain_wm_clients(&mut clients).expect("w11 drain");
    sess.wait_output_raw(epoch, &wm_two_scene([0, 0]), T, "w11 initial output");
    let tx_every: usize = if cfg!(debug_assertions) { 4 } else { 20 };
    let warm_commits = tx_every * 6;
    let warm = drive_wm_transactions(
        &sess,
        &mut clients,
        &[0, 0, 0, 0],
        warm_commits,
        tx_every,
        WM_MAX_PENDING,
        T,
        &WM_TX_CYCLE,
    )
    .expect("w11 warmup");
    let expected_warm = wm_two_scene([warm.last_frames[0], warm.last_frames[1]]);
    let (before_header, _) = sess.wait_output_raw(epoch, &expected_warm, T, "w11 warm output");
    let before_status = sess.wait_status(
        |s| wm_status_quiescent(s) && status_u64(s, "workspace") == 1,
        T,
        "w11 warm quiescent",
    );
    drain_wm_clients(&mut clients).expect("w11 post-warm drain");
    let before = proc_sample(&sess, worker_pid);
    let frames: usize = if cfg!(debug_assertions) { 24 } else { 600 };
    let outcome = drive_wm_transactions(
        &sess,
        &mut clients,
        &warm.last_frames,
        frames,
        tx_every,
        WM_MAX_PENDING,
        T,
        &WM_TX_CYCLE,
    )
    .expect("w11 measured");
    let after = proc_sample(&sess, worker_pid);
    let after_status = sess.wait_status(
        |s| wm_status_quiescent(s) && status_u64(s, "workspace") == 1,
        T,
        "w11 measured quiescent",
    );
    let final_layout = parse_wm_layout(&after_status).expect("w11 final layout");
    let final_visible: Vec<_> = final_layout.iter().filter(|entry| entry.visible).collect();
    assert_eq!(final_visible.len(), 2, "w11 final visible windows");
    assert_eq!(final_visible[0].connection, 1);
    assert_eq!(final_visible[0].x, 0);
    assert_eq!(final_visible[0].tile_w, 160);
    assert_eq!(final_visible[1].connection, 2);
    assert_eq!(final_visible[1].x, 160);
    assert_eq!(final_visible[1].tile_w, 160);
    let expected_final = wm_two_scene([outcome.last_frames[0], outcome.last_frames[1]]);
    let (after_header, final_pixels) =
        sess.wait_output_raw(epoch, &expected_final, T, "w11 final output");
    assert_eq!(final_pixels, expected_final);
    assert_eq!(sess.worker_pid(), worker_pid, "w11 worker changed");
    assert_wm_clients_complete(&clients);
    let metrics = build_wm_metrics(
        mode,
        &sess,
        worker_pid,
        idle_authority_rss_kib,
        idle_worker_rss_kib,
        before,
        after,
        outcome.wall,
        outcome.frames,
        outcome.transactions,
        outcome.latencies_ns,
        outcome.tx_latencies_ns,
        &before_status,
        &after_status,
        before_header.seq,
        after_header.seq,
    );
    assert_wm_common_invariants(
        "workload11_wm_focus_swap_workspace_transactions",
        mode,
        &metrics,
        &before_status,
        &after_status,
        4,
        worker_pid,
    );
    assert_eq!(metrics.frames, frames);
    assert_eq!(metrics.transactions, frames / tx_every);
    assert_eq!(metrics.wm_commands, outcome.transactions as u64);
    assert_eq!(
        metrics.wm_tx_accepted,
        (frames + outcome.transactions) as u64
    );
    assert_eq!(metrics.wm_tx_deferred, 0);
    assert_eq!(metrics.wm_tx_coalesced, 0);
    assert_eq!(metrics.snapshots_created, frames as u64);
    assert!(metrics.output_frames > 0, "w11 no output frames");
    assert!(metrics.hidden_commits > 0, "w11 no hidden commits");
    assert!(metrics.worker_reused_layers > 0);
    assert!(metrics.worker_damage_recomposes > 0);
    assert!(metrics.worker_full_recomposes > 0);
    assert!(metrics.worker_composed_pixels > 0);
    assert!(metrics.scene_generation_delta > 0);
    match mode {
        WmBenchMode::Monolithic => {
            assert_eq!(metrics.ipc_messages, 0);
            assert_eq!(metrics.ipc_fds_passed, 0);
        }
        WmBenchMode::SplitArena => {
            assert!(metrics.ipc_messages > 0);
            assert_eq!(metrics.ipc_fds_passed, 0);
        }
        WmBenchMode::SplitCopy => {
            assert!(metrics.ipc_messages > 0);
            assert!(metrics.ipc_fds_passed > 0);
        }
    }
    sess.quit();
    metrics
}

#[test]
fn workload11_wm_focus_swap_workspace_transactions() {
    let tx_every: usize = if cfg!(debug_assertions) { 4 } else { 20 };
    let frames: usize = if cfg!(debug_assertions) { 24 } else { 600 };
    println!(
        "bench: workload11_wm_focus_swap_workspace_transactions profile={} geometry=320x240 headless clients=4 workspaces=2 two_tiled_per_ws buffers=4 frames={frames} wm_transactions={} transaction_every={tx_every} cycle=alt_h,alt_l,alt_shift_h,alt_shift_l,alt_2,alt_1 injection=ctl_synthetic_modifiers_and_keys workload=updates_interleaved_with_focus_swap_workspace_modes=monolithic_control,split_arena,split_copy",
        profile_name(),
        frames / tx_every
    );
    let mono = run_w11_case(WmBenchMode::Monolithic);
    let arena = run_w11_case(WmBenchMode::SplitArena);
    let copy = run_w11_case(WmBenchMode::SplitCopy);
    for metrics in [&mono, &arena, &copy] {
        print_wm_mode("workload11_wm_focus_swap_workspace_transactions", metrics);
    }
    compare_wm(
        "workload11_wm_focus_swap_workspace_transactions",
        &mono,
        &arena,
        true,
    );
    compare_wm(
        "workload11_wm_focus_swap_workspace_transactions",
        &mono,
        &copy,
        true,
    );
    assert_eq!(mono.frames, frames);
    assert_eq!(arena.frames, frames);
    assert_eq!(copy.frames, frames);
    assert_eq!(mono.transactions, frames / tx_every);
    assert_eq!(arena.transactions, frames / tx_every);
    assert_eq!(copy.transactions, frames / tx_every);
}

fn run_w12_case(mode: WmBenchMode) -> WmMetrics {
    let mut sess = launch_wm_bench(mode);
    let worker_pid = sess.worker_pid();
    let epoch = sess.epoch();
    let idle_authority_rss_kib = sess.rss_kib();
    let idle_worker_rss_kib = proc_status_kv(worker_pid, "VmRSS:");
    let mut clients = vec![
        wm_map_client(&sess, 160, 240, 4, wm_color(0, 0), 1, T),
        wm_map_client(&sess, 40, 30, 4, wm_color(1, 0), 2, T),
    ];
    drain_wm_clients(&mut clients).expect("w12 drain");
    sess.wait_output_raw(epoch, &wm_sparse_scene([0, 0]), T, "w12 initial output");
    let warm: u32 = if cfg!(debug_assertions) { 2 } else { 8 };
    let frames: u32 = if cfg!(debug_assertions) { 16 } else { 800 };
    let warm_batches = vec![Vec::new(), (1..=warm).collect::<Vec<u32>>()];
    drive_wm_updates(&mut clients, &warm_batches, WM_MAX_PENDING, T).expect("w12 warmup");
    let (before_header, _) =
        sess.wait_output_raw(epoch, &wm_sparse_scene([0, warm]), T, "w12 warm output");
    let before_status = sess.wait_status(wm_status_quiescent, T, "w12 warm quiescent");
    let before = proc_sample(&sess, worker_pid);
    let measured_batches = vec![
        Vec::new(),
        ((warm + 1)..=(warm + frames)).collect::<Vec<u32>>(),
    ];
    let outcome =
        drive_wm_updates(&mut clients, &measured_batches, WM_MAX_PENDING, T).expect("w12 measured");
    let after = proc_sample(&sess, worker_pid);
    let after_status = sess.wait_status(wm_status_quiescent, T, "w12 measured quiescent");
    let final_frames = [0, warm + frames];
    let expected_final = wm_sparse_scene(final_frames);
    let (after_header, final_pixels) =
        sess.wait_output_raw(epoch, &expected_final, T, "w12 final output");
    assert_eq!(final_pixels, expected_final);
    assert_eq!(sess.worker_pid(), worker_pid, "w12 worker changed");
    assert_wm_clients_complete(&clients);
    let metrics = build_wm_metrics(
        mode,
        &sess,
        worker_pid,
        idle_authority_rss_kib,
        idle_worker_rss_kib,
        before,
        after,
        outcome.wall,
        outcome.frames,
        outcome.transactions,
        outcome.latencies_ns,
        outcome.tx_latencies_ns,
        &before_status,
        &after_status,
        before_header.seq,
        after_header.seq,
    );
    assert_wm_common_invariants(
        "workload12_wm_sparse_small_window_updates",
        mode,
        &metrics,
        &before_status,
        &after_status,
        2,
        worker_pid,
    );
    assert_eq!(metrics.frames, frames as usize);
    assert_eq!(metrics.output_frames, frames as u64);
    assert_eq!(metrics.worker_reused_layers, frames as u64);
    assert_eq!(metrics.worker_damage_recomposes, frames as u64);
    assert_eq!(metrics.worker_full_recomposes, 0);
    assert_eq!(metrics.worker_skipped_composes, 0);
    assert_eq!(metrics.worker_composed_pixels, frames as u64 * 40 * 30);
    assert_eq!(metrics.snapshots_created, frames as u64);
    assert_eq!(metrics.snapshot_bytes_copied, frames as u64 * 40 * 30 * 4);
    assert_eq!(metrics.hidden_commits, 0);
    assert_eq!(metrics.wm_commands, 0);
    assert_eq!(metrics.wm_tx_accepted, frames as u64);
    match mode {
        WmBenchMode::Monolithic => {
            assert_eq!(metrics.ipc_messages, 0);
            assert_eq!(metrics.ipc_fds_passed, 0);
        }
        WmBenchMode::SplitArena => {
            assert_eq!(metrics.ipc_messages, frames as u64);
            assert_eq!(metrics.ipc_fds_passed, 0);
        }
        WmBenchMode::SplitCopy => {
            assert_eq!(metrics.ipc_messages, frames as u64);
            assert_eq!(
                metrics.ipc_fds_passed, frames as u64,
                "single-layer Present sends only the changed layer"
            );
        }
    }
    sess.quit();
    metrics
}

#[test]
fn workload12_wm_sparse_small_window_updates() {
    let warm: u32 = if cfg!(debug_assertions) { 2 } else { 8 };
    let frames: u32 = if cfg!(debug_assertions) { 16 } else { 800 };
    println!(
        "bench: workload12_wm_sparse_small_window_updates profile={} geometry=320x240 headless clients=2 sources=160x240+40x30 buffers=4 frames={frames} warmup={warm} workload=two_window_tiled_small_updater_sparse_damage_modes=monolithic_control,split_arena,split_copy",
        profile_name()
    );
    let mono = run_w12_case(WmBenchMode::Monolithic);
    let arena = run_w12_case(WmBenchMode::SplitArena);
    let copy = run_w12_case(WmBenchMode::SplitCopy);
    for metrics in [&mono, &arena, &copy] {
        print_wm_mode("workload12_wm_sparse_small_window_updates", metrics);
    }
    compare_wm(
        "workload12_wm_sparse_small_window_updates",
        &mono,
        &arena,
        true,
    );
    compare_wm(
        "workload12_wm_sparse_small_window_updates",
        &mono,
        &copy,
        true,
    );
    assert_eq!(mono.frames, frames as usize);
    assert_eq!(arena.frames, frames as usize);
    assert_eq!(copy.frames, frames as usize);
}

fn run_w13_case(mode: WmBenchMode) -> WmMetrics {
    let mut sess = launch_wm_bench(mode);
    let worker_pid = sess.worker_pid();
    let epoch = sess.epoch();
    let idle_authority_rss_kib = sess.rss_kib();
    let idle_worker_rss_kib = proc_status_kv(worker_pid, "VmRSS:");
    let mut clients = vec![
        wm_map_client(&sess, 160, 240, 4, wm_color(0, 0), 1, T),
        wm_map_client(&sess, 160, 240, 4, wm_color(1, 0), 2, T),
    ];
    drain_wm_clients(&mut clients).expect("w13 drain ws1");
    sess.wait_output_raw(epoch, &wm_two_scene([0, 0]), T, "w13 ws1 initial");
    wm_shortcut(&sess, WM_MOD_ALT, WM_KEY_2).expect("w13 switch ws2");
    sess.wait_status(
        |s| {
            status_u64(s, "workspace") == 2
                && status_u64(s, "wm_visible") == 0
                && wm_status_quiescent(s)
        },
        T,
        "w13 ws2 empty",
    );
    clients.push(wm_map_client(&sess, 320, 240, 4, wm_color(2, 0), 3, T));
    drain_wm_clients(&mut clients).expect("w13 drain ws2");
    let ws2_expected = wm_full_scene(2, 0);
    let (ws2_header, _) = sess.wait_output_raw(epoch, &ws2_expected, T, "w13 ws2 initial output");
    let warm: u32 = if cfg!(debug_assertions) { 2 } else { 8 };
    let frames: u32 = if cfg!(debug_assertions) { 12 } else { 400 };
    let warm_frames = (1..=warm).collect::<Vec<u32>>();
    let warm_batches = vec![warm_frames.clone(), warm_frames, Vec::new()];
    drive_wm_updates(&mut clients, &warm_batches, WM_MAX_PENDING, T).expect("w13 warmup");
    let before_status = sess.wait_status(wm_status_quiescent, T, "w13 warm quiescent");
    let (before_header, before_pixels) = sess.read_output().expect("w13 warm output");
    assert_eq!(before_header.seq, ws2_header.seq);
    assert_eq!(before_pixels, ws2_expected);
    let before = proc_sample(&sess, worker_pid);
    let measured: Vec<u32> = ((warm + 1)..=(warm + frames)).collect();
    let measured_batches = vec![measured.clone(), measured, Vec::new()];
    let outcome =
        drive_wm_updates(&mut clients, &measured_batches, WM_MAX_PENDING, T).expect("w13 measured");
    let after = proc_sample(&sess, worker_pid);
    let after_status = sess.wait_status(wm_status_quiescent, T, "w13 measured quiescent");
    let (after_header, after_pixels) = sess.read_output().expect("w13 measured output");
    assert_eq!(
        after_header.seq, before_header.seq,
        "w13 hidden update published a frame"
    );
    assert_eq!(after_pixels, ws2_expected);
    assert_eq!(sess.worker_pid(), worker_pid, "w13 worker changed");
    assert_wm_clients_complete(&clients);
    let metrics = build_wm_metrics(
        mode,
        &sess,
        worker_pid,
        idle_authority_rss_kib,
        idle_worker_rss_kib,
        before,
        after,
        outcome.wall,
        outcome.frames,
        outcome.transactions,
        outcome.latencies_ns,
        outcome.tx_latencies_ns,
        &before_status,
        &after_status,
        before_header.seq,
        after_header.seq,
    );
    assert_wm_common_invariants(
        "workload13_wm_hidden_workspace_animation",
        mode,
        &metrics,
        &before_status,
        &after_status,
        3,
        worker_pid,
    );
    let total_frames = outcome.frames as u64;
    assert_eq!(metrics.frames, outcome.frames);
    assert_eq!(metrics.output_frames, 0);
    assert_eq!(metrics.hidden_commits, total_frames);
    assert_eq!(metrics.scene_generation_delta, 0);
    assert_eq!(metrics.snapshots_created, total_frames);
    assert_eq!(metrics.snapshot_bytes_copied, total_frames * 160 * 240 * 4);
    assert_eq!(metrics.worker_reused_layers, 0);
    assert_eq!(metrics.worker_composed_pixels, 0);
    assert_eq!(metrics.worker_full_recomposes, 0);
    assert_eq!(metrics.worker_damage_recomposes, 0);
    assert_eq!(metrics.worker_skipped_composes, 0);
    assert_eq!(metrics.ipc_messages, 0);
    assert_eq!(metrics.ipc_fds_passed, 0);
    assert_eq!(metrics.wm_commands, 0);
    assert_eq!(metrics.wm_tx_accepted, total_frames);
    clients[0]
        .overwrite_backing_without_commit([0xAA, 0xBB, 0xCC, 0xFF])
        .expect("w13 overwrite A backing");
    clients[1]
        .overwrite_backing_without_commit([0xAA, 0xBB, 0xCC, 0xFF])
        .expect("w13 overwrite B backing");
    let final_hidden = warm + frames;
    let expected_ws1 = wm_two_scene([final_hidden, final_hidden]);
    wm_shortcut(&sess, WM_MOD_ALT, WM_KEY_1).expect("w13 back ws1");
    sess.wait_status(
        |s| {
            status_u64(s, "workspace") == 1
                && status_u64(s, "wm_visible") == 2
                && wm_status_quiescent(s)
        },
        T,
        "w13 ws1 restored",
    );
    let (_, restored_pixels) =
        sess.wait_output_raw(epoch, &expected_ws1, T, "w13 retained hidden output");
    assert_eq!(restored_pixels, expected_ws1);
    sess.quit();
    metrics
}

#[test]
fn workload13_wm_hidden_workspace_animation() {
    let warm: u32 = if cfg!(debug_assertions) { 2 } else { 8 };
    let frames: u32 = if cfg!(debug_assertions) { 12 } else { 400 };
    println!(
        "bench: workload13_wm_hidden_workspace_animation profile={} geometry=320x240 headless clients=3 workspaces=2 visible_ws2_full=320x240 hidden_ws1_two=160x240 buffers=4 frames_per_hidden_client={frames} total_frames={} warmup_per_hidden_client={warm} workload=hidden_workspace_animation_no_publication_modes=monolithic_control,split_arena,split_copy",
        profile_name(),
        frames * 2
    );
    let mono = run_w13_case(WmBenchMode::Monolithic);
    let arena = run_w13_case(WmBenchMode::SplitArena);
    let copy = run_w13_case(WmBenchMode::SplitCopy);
    for metrics in [&mono, &arena, &copy] {
        print_wm_mode("workload13_wm_hidden_workspace_animation", metrics);
    }
    compare_wm(
        "workload13_wm_hidden_workspace_animation",
        &mono,
        &arena,
        true,
    );
    compare_wm(
        "workload13_wm_hidden_workspace_animation",
        &mono,
        &copy,
        true,
    );
    assert_eq!(mono.frames, (frames * 2) as usize);
    assert_eq!(arena.frames, (frames * 2) as usize);
    assert_eq!(copy.frames, (frames * 2) as usize);
    assert_eq!(mono.output_frames, 0);
}

fn wm_eight_scene(frames: &[u32; 8]) -> Vec<u8> {
    let tiles = [
        (0, 0, 160, 240),
        (160, 0, 160, 120),
        (160, 120, 80, 120),
        (240, 120, 80, 60),
        (240, 180, 40, 60),
        (280, 180, 40, 30),
        (280, 210, 20, 30),
        (300, 210, 20, 30),
    ];
    let mut layers = Vec::with_capacity(8);
    for (i, frame) in frames.iter().enumerate() {
        let (x, y, tile_w, tile_h) = tiles[i];
        layers.push(wm_solid_layer(
            x,
            y,
            tile_w,
            tile_h,
            40,
            240,
            wm_color(i, *frame),
        ));
    }
    expected_solid_scene(&layers)
}

fn wm_client_configures(clients: &[WmPipelinedClient]) -> u64 {
    clients
        .iter()
        .map(|client| client.configure_count() as u64)
        .sum()
}

struct BenchAdapter {
    child: Child,
    pid: u32,
}

impl Drop for BenchAdapter {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn spawn_bench_adapter(sess: &SessionProc) -> BenchAdapter {
    let base = sess.runtime_dir.join("bench-adapter");
    let home = base.join("home");
    fs::create_dir_all(&home).expect("bench adapter home");
    let config = base.join("config.lua");
    fs::write(
        &config,
        concat!(
            "hl.bind(\"ALT + H\", hl.dsp.window.cycle_next({ next = false }))\n",
            "hl.bind(\"ALT + L\", hl.dsp.window.cycle_next())\n",
            "hl.bind(\"ALT + SHIFT + H\", hl.dsp.window.swap({ direction = \"l\" }))\n",
            "hl.bind(\"ALT + SHIFT + L\", hl.dsp.window.swap({ direction = \"r\" }))\n",
            "hl.bind(\"ALT + 1\", hl.dsp.focus({ workspace = 1 }))\n",
            "hl.bind(\"ALT + 2\", hl.dsp.focus({ workspace = 2 }))\n",
            "hl.bind(\"ALT + 0\", hl.dsp.focus({ workspace = 10 }))\n",
        ),
    )
    .expect("bench adapter config");
    let log = base.join("adapter.log");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_pikes-compat-lua"));
    cmd.arg("--runtime-dir")
        .arg(&sess.runtime_dir)
        .arg("--config")
        .arg(&config)
        .arg("--home")
        .arg(&home)
        .arg("--omarchy-path")
        .arg("/usr/share/omarchy")
        .arg("--log")
        .arg(&log)
        .arg("--lua-timeout-ms")
        .arg("1000")
        .env_clear()
        .env("HOME", &home)
        .env("XDG_RUNTIME_DIR", &sess.runtime_dir)
        .env("OMARCHY_PATH", "/usr/share/omarchy")
        .env(
            "PATH",
            "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        )
        .env("LANG", "C.UTF-8")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let child = cmd.spawn().expect("spawn bench adapter");
    let pid = child.id();
    let st = sess.wait_status(
        |s| status_u64(s, "adapter_installs_ok") >= 1,
        T,
        "bench adapter installed",
    );
    assert_eq!(
        st.get("bindings_mode").map(String::as_str),
        Some("configured")
    );
    assert!(
        status_u64(&st, "bindings_records") >= 7,
        "adapter records={} native={} log={}",
        status_u64(&st, "bindings_records"),
        status_u64(&st, "bindings_native"),
        fs::read_to_string(&log).unwrap_or_default()
    );
    BenchAdapter { child, pid }
}

fn pid_cpu_ns(pid: u32) -> (u64, &'static str) {
    if let Some(ns) = proc_schedstat_ns(pid) {
        (ns, "schedstat_ns")
    } else {
        (
            proc_cpu_ticks(pid).saturating_mul(10_000_000),
            "proc_ticks_10ms",
        )
    }
}

struct W15Setup {
    sess: SessionProc,
    clients: Vec<WmPipelinedClient>,
    worker_pid: u32,
    epoch: u64,
    idle_authority_rss_kib: u64,
    idle_worker_rss_kib: u64,
    adapter: BenchAdapter,
}

fn setup_w15(mode: WmBenchMode) -> W15Setup {
    let sess = launch_wm_bench(mode);
    let adapter = spawn_bench_adapter(&sess);
    let worker_pid = sess.worker_pid();
    let epoch = sess.epoch();
    let idle_authority_rss_kib = sess.rss_kib();
    let idle_worker_rss_kib = proc_status_kv(worker_pid, "VmRSS:");
    let mut clients = Vec::with_capacity(10);
    for i in 0..8usize {
        clients.push(wm_map_client(&sess, 40, 240, 4, wm_color(i, 0), i + 1, T));
    }
    drain_wm_clients(&mut clients).expect("w15 drain ws1");
    sess.wait_output_raw(epoch, &wm_eight_scene(&[0; 8]), T, "w15 ws1 initial");
    wm_shortcut(&sess, WM_MOD_ALT, WM_KEY_2).expect("w15 switch ws2");
    sess.wait_status(
        |s| {
            status_u64(s, "workspace") == 2
                && status_u64(s, "wm_visible") == 0
                && wm_status_quiescent(s)
        },
        T,
        "w15 ws2 empty",
    );
    clients.push(wm_map_client(&sess, 320, 240, 4, wm_color(8, 0), 9, T));
    wm_shortcut(&sess, WM_MOD_ALT, WM_KEY_0).expect("w15 switch ws10");
    sess.wait_status(
        |s| {
            status_u64(s, "workspace") == 10
                && status_u64(s, "wm_visible") == 0
                && wm_status_quiescent(s)
        },
        T,
        "w15 ws10 empty",
    );
    clients.push(wm_map_client(&sess, 320, 240, 4, wm_color(9, 0), 10, T));
    wm_shortcut(&sess, WM_MOD_ALT, WM_KEY_1).expect("w15 back ws1");
    sess.wait_status(
        |s| {
            status_u64(s, "workspace") == 1
                && status_u64(s, "wm_visible") == 8
                && wm_status_quiescent(s)
        },
        T,
        "w15 ws1 restored",
    );
    drain_wm_clients(&mut clients).expect("w15 drain restored");
    sess.wait_output_raw(epoch, &wm_eight_scene(&[0; 8]), T, "w15 ws1 restored");
    W15Setup {
        sess,
        clients,
        worker_pid,
        epoch,
        idle_authority_rss_kib,
        idle_worker_rss_kib,
        adapter,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum W15Phase {
    Content,
    Layout,
}

fn run_w15_case(mode: WmBenchMode, phase: W15Phase) -> (WmMetrics, u64, u64) {
    let W15Setup {
        mut sess,
        mut clients,
        worker_pid,
        epoch,
        idle_authority_rss_kib,
        idle_worker_rss_kib,
        adapter,
    } = setup_w15(mode);
    let (adapter_cpu0, adapter_cpu_source) = pid_cpu_ns(adapter.pid);
    let configures_delta;
    let metrics = match phase {
        W15Phase::Content => {
            let warm: u32 = if cfg!(debug_assertions) { 2 } else { 8 };
            let fpc: u32 = if cfg!(debug_assertions) { 2 } else { 40 };
            let warm_frames: Vec<u32> = (1..=warm).collect();
            let mut warm_batches: Vec<Vec<u32>> = vec![warm_frames; 8];
            warm_batches.extend(std::iter::repeat_n(Vec::new(), 2));
            drive_wm_updates(&mut clients, &warm_batches, WM_MAX_PENDING, T)
                .expect("w15 content warmup");
            let (before_header, _) = sess.wait_output_raw(
                epoch,
                &wm_eight_scene(&[warm; 8]),
                T,
                "w15 content warm output",
            );
            let before_status = sess.wait_status(wm_status_quiescent, T, "w15 content warm");
            drain_wm_clients(&mut clients).expect("w15 content pre-drain");
            let configures_before = wm_client_configures(&clients);
            let before = proc_sample(&sess, worker_pid);
            let measured: Vec<u32> = ((warm + 1)..=(warm + fpc)).collect();
            let mut measured_batches: Vec<Vec<u32>> = vec![measured; 8];
            measured_batches.extend(std::iter::repeat_n(Vec::new(), 2));
            let outcome = drive_wm_updates(&mut clients, &measured_batches, WM_MAX_PENDING, T)
                .expect("w15 content measured");
            let after = proc_sample(&sess, worker_pid);
            let after_status = sess.wait_status(wm_status_quiescent, T, "w15 content measured");
            let expected_final = wm_eight_scene(&[warm + fpc; 8]);
            let (after_header, final_pixels) =
                sess.wait_output_raw(epoch, &expected_final, T, "w15 content final output");
            assert_eq!(final_pixels, expected_final);
            drain_wm_clients(&mut clients).expect("w15 content post-drain");
            configures_delta = wm_client_configures(&clients).saturating_sub(configures_before);
            let metrics = build_wm_metrics(
                mode,
                &sess,
                worker_pid,
                idle_authority_rss_kib,
                idle_worker_rss_kib,
                before,
                after,
                outcome.wall,
                outcome.frames,
                outcome.transactions,
                outcome.latencies_ns,
                outcome.tx_latencies_ns,
                &before_status,
                &after_status,
                before_header.seq,
                after_header.seq,
            );
            let total = (8 * fpc) as u64;
            assert_eq!(metrics.frames, total as usize);
            assert_eq!(metrics.output_frames, total);
            assert_eq!(metrics.wm_commands, 0);
            assert_eq!(metrics.wm_tx_accepted, total);
            assert_eq!(metrics.hidden_commits, 0);
            assert_eq!(metrics.snapshots_created, total);
            assert_eq!(metrics.snapshot_bytes_copied, total * 40 * 240 * 4);
            assert_eq!(metrics.worker_reused_layers, total * 7);
            assert_eq!(metrics.worker_damage_recomposes, total);
            assert_eq!(metrics.worker_full_recomposes, 0);
            assert_eq!(metrics.worker_skipped_composes, 0);
            assert_eq!(metrics.scene_generation_delta, total);
            assert_eq!(configures_delta, 0, "content-only updates sent configures");
            match mode {
                WmBenchMode::Monolithic => {
                    assert_eq!(metrics.ipc_messages, 0);
                    assert_eq!(metrics.ipc_fds_passed, 0);
                }
                WmBenchMode::SplitArena => {
                    assert_eq!(metrics.ipc_messages, total);
                    assert_eq!(metrics.ipc_fds_passed, 0);
                }
                WmBenchMode::SplitCopy => {
                    assert_eq!(metrics.ipc_messages, total);
                    assert_eq!(metrics.ipc_fds_passed, total * 2);
                }
            }
            metrics
        }
        W15Phase::Layout => {
            let tx_every: usize = if cfg!(debug_assertions) { 8 } else { 16 };
            let frames: usize = if cfg!(debug_assertions) { 64 } else { 320 };
            let warm_commits = tx_every * 6;
            let warm = drive_wm_transactions(
                &sess,
                &mut clients,
                &[0; 10],
                warm_commits,
                tx_every,
                WM_MAX_PENDING,
                T,
                &W15_TX_CYCLE,
            )
            .expect("w15 layout warmup");
            let before_status = sess.wait_status(
                |s| wm_status_quiescent(s) && status_u64(s, "workspace") == 1,
                T,
                "w15 layout warm quiescent",
            );
            drain_wm_clients(&mut clients).expect("w15 layout pre-drain");
            let (before_header, _) = sess.read_output().expect("w15 layout warm output");
            let configures_before = wm_client_configures(&clients);
            let before = proc_sample(&sess, worker_pid);
            let outcome = drive_wm_transactions(
                &sess,
                &mut clients,
                &warm.last_frames,
                frames,
                tx_every,
                WM_MAX_PENDING,
                T,
                &W15_TX_CYCLE,
            )
            .expect("w15 layout measured");
            let after = proc_sample(&sess, worker_pid);
            let after_status = sess.wait_status(
                |s| wm_status_quiescent(s) && status_u64(s, "workspace") == 1,
                T,
                "w15 layout measured quiescent",
            );
            let (after_header, final_pixels) = sess.read_output().expect("w15 layout final output");
            let final_layout = parse_wm_layout(&after_status).expect("w15 final layout");
            let visible: Vec<_> = final_layout.iter().filter(|entry| entry.visible).collect();
            assert_eq!(visible.len(), 8, "w15 final visible windows");
            let mut expected_layers = Vec::with_capacity(8);
            for entry in &visible {
                assert!(
                    (1..=8).contains(&entry.connection),
                    "w15 visible connection"
                );
                let idx = (entry.connection - 1) as usize;
                expected_layers.push(wm_solid_layer(
                    entry.x,
                    entry.y,
                    entry.tile_w,
                    entry.tile_h,
                    40,
                    240,
                    wm_color(idx, outcome.last_frames[idx]),
                ));
            }
            let expected_final = expected_solid_scene(&expected_layers);
            assert_eq!(final_pixels, expected_final);
            drain_wm_clients(&mut clients).expect("w15 layout post-drain");
            configures_delta = wm_client_configures(&clients).saturating_sub(configures_before);
            let metrics = build_wm_metrics(
                mode,
                &sess,
                worker_pid,
                idle_authority_rss_kib,
                idle_worker_rss_kib,
                before,
                after,
                outcome.wall,
                outcome.frames,
                outcome.transactions,
                outcome.latencies_ns,
                outcome.tx_latencies_ns,
                &before_status,
                &after_status,
                before_header.seq,
                after_header.seq,
            );
            assert_eq!(metrics.frames, frames);
            assert_eq!(metrics.transactions, frames / tx_every);
            assert_eq!(metrics.wm_commands, outcome.transactions as u64);
            assert_eq!(
                metrics.wm_tx_accepted,
                (frames + outcome.transactions) as u64
            );
            assert_eq!(metrics.wm_tx_deferred, 0);
            assert_eq!(metrics.wm_tx_coalesced, 0);
            assert_eq!(metrics.snapshots_created, frames as u64);
            assert!(metrics.output_frames > 0);
            assert!(metrics.hidden_commits > 0);
            assert!(metrics.worker_reused_layers > 0);
            assert!(metrics.worker_damage_recomposes > 0);
            assert!(metrics.worker_full_recomposes > 0);
            assert!(metrics.scene_generation_delta > 0);
            assert!(
                configures_delta > 0,
                "layout/input phase sent no configures"
            );
            metrics
        }
    };
    assert_wm_common_invariants(
        "workload15_wm_large_workspace",
        mode,
        &metrics,
        &sess.status(),
        &sess.status(),
        10,
        worker_pid,
    );
    let (adapter_cpu1, _) = pid_cpu_ns(adapter.pid);
    let adapter_cpu_ns = adapter_cpu1.saturating_sub(adapter_cpu0);
    assert_eq!(sess.worker_pid(), worker_pid, "w15 worker changed");
    assert_wm_clients_complete(&clients);
    println!(
        "bench: workload15_wm_large_workspace mode={} phase={} adapter_pid={} adapter_cpu_ns={} adapter_cpu_us_per_frame={:.2} adapter_cpu_source={} all_processes_cpu_us_per_frame={:.2}",
        mode.label(),
        match phase {
            W15Phase::Content => "content",
            W15Phase::Layout => "layout",
        },
        adapter.pid,
        adapter_cpu_ns,
        adapter_cpu_ns as f64 / metrics.frames.max(1) as f64 / 1000.0,
        adapter_cpu_source,
        (metrics.client_cpu_ns + metrics.server_cpu_ns + adapter_cpu_ns) as f64
            / metrics.frames.max(1) as f64
            / 1000.0
    );
    sess.quit();
    (metrics, configures_delta, adapter_cpu_ns)
}

fn summary4(values: &[f64]) -> (f64, f64, f64, f64) {
    let n = values.len().max(1) as f64;
    let mean = values.iter().sum::<f64>() / n;
    let sd = (values.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / n).sqrt();
    let min = values.iter().copied().fold(f64::INFINITY, f64::min);
    let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    (mean, sd, min, max)
}

#[test]
fn workload15_wm_large_workspace_content_and_layout() {
    let modes = [WmBenchMode::Monolithic, WmBenchMode::SplitArena];
    for (phase, label) in [
        (W15Phase::Content, "workload15_wm_large_workspace_content"),
        (W15Phase::Layout, "workload15_wm_large_workspace_layout"),
    ] {
        println!(
            "bench: {label} profile={} geometry=320x240 headless clients=10 windows=10 workspaces=10 visible=8 sources=8x40x240+2x320x240 buffers=4 workload=large_workspace_content_vs_layout_input_configures_modes=monolithic_control,split_arena",
            profile_name()
        );
        let trials = if cfg!(debug_assertions) { 1 } else { 3 };
        let mut mode_results = Vec::new();
        for mode in modes {
            let mut runs = Vec::new();
            for trial in 0..trials {
                let (metrics, configures, adapter_cpu_ns) = run_w15_case(mode, phase);
                print_wm_mode(label, &metrics);
                println!(
                    "bench: {label} mode={} trial={} configures_delta={} layout_recomputes={} layout_cache_reuses={} adapter_cpu_ns={}",
                    mode.label(),
                    trial,
                    configures,
                    metrics.wm_layout_recomputes,
                    metrics.wm_layout_cache_reuses,
                    adapter_cpu_ns
                );
                runs.push((metrics, configures, adapter_cpu_ns));
            }
            let total_cpu: Vec<f64> = runs
                .iter()
                .map(|(m, _, a)| {
                    (m.client_cpu_ns + m.server_cpu_ns + a) as f64 / m.frames.max(1) as f64 / 1000.0
                })
                .collect();
            let server_cpu: Vec<f64> = runs
                .iter()
                .map(|(m, _, _)| m.server_cpu_ns as f64 / m.frames.max(1) as f64 / 1000.0)
                .collect();
            let p50: Vec<f64> = runs
                .iter()
                .map(|(m, _, _)| stats_us(&m.latencies_ns).p50_us)
                .collect();
            let p99: Vec<f64> = runs
                .iter()
                .map(|(m, _, _)| stats_us(&m.latencies_ns).p99_us)
                .collect();
            let (t_mean, t_sd, t_min, t_max) = summary4(&total_cpu);
            let (s_mean, s_sd, s_min, s_max) = summary4(&server_cpu);
            let (p50_mean, p50_sd, p50_min, p50_max) = summary4(&p50);
            let (p99_mean, p99_sd, p99_min, p99_max) = summary4(&p99);
            println!(
                "bench: {label} aggregate mode={} samples={} total_cpu_us_per_frame_mean={:.2} sd={:.2} min={:.2} max={:.2} authority_worker_cpu_us_per_frame_mean={:.2} sd={:.2} min={:.2} max={:.2} p50_us_mean={:.1} sd={:.1} min={:.1} max={:.1} p99_us_mean={:.1} sd={:.1} min={:.1} max={:.1} layout_recomputes_sum={} layout_cache_reuses_sum={} configures_delta_sum={}",
                mode.label(),
                trials,
                t_mean, t_sd, t_min, t_max,
                s_mean, s_sd, s_min, s_max,
                p50_mean, p50_sd, p50_min, p50_max,
                p99_mean, p99_sd, p99_min, p99_max,
                runs.iter().map(|(m, _, _)| m.wm_layout_recomputes).sum::<u64>(),
                runs.iter().map(|(m, _, _)| m.wm_layout_cache_reuses).sum::<u64>(),
                runs.iter().map(|(_, c, _)| *c).sum::<u64>()
            );
            mode_results.push(runs);
        }
        compare_wm(label, &mode_results[0][0].0, &mode_results[1][0].0, true);
    }
}

fn run_w14_case(mode: WmBenchMode) -> WmMetrics {
    let mut sess = launch_wm_bench(mode);
    let worker_pid = sess.worker_pid();
    let epoch = sess.epoch();
    let mut clients = vec![
        wm_map_client(&sess, 160, 240, 4, wm_color(0, 0), 1, T),
        wm_map_client(&sess, 160, 120, 4, wm_color(1, 0), 2, T),
        wm_map_client(&sess, 160, 120, 4, wm_color(2, 0), 3, T),
    ];
    drain_wm_clients(&mut clients).expect("w14 drain");
    let expected = wm_three_scene([0, 0, 0]);
    let (header0, pixels0) = sess.wait_output_raw(epoch, &expected, T, "w14 initial output");
    assert_eq!(pixels0, expected);
    let before_status = sess.wait_status(wm_status_quiescent, T, "w14 initial quiescent");
    std::thread::sleep(Duration::from_millis(50));
    let idle_authority_rss_kib = sess.rss_kib();
    let idle_worker_rss_kib = proc_status_kv(worker_pid, "VmRSS:");
    let authority_fds = sess.fd_count();
    let worker_fds = proc_fd_count(worker_pid);
    let interval = Duration::from_millis(WM_IDLE_INTERVAL_MS);
    let before = proc_sample(&sess, worker_pid);
    std::thread::sleep(interval);
    let after = proc_sample(&sess, worker_pid);
    let window = window_delta(before, after, interval);
    assert_eq!(
        sess.rss_kib(),
        idle_authority_rss_kib,
        "idle authority RSS changed"
    );
    assert_eq!(
        proc_status_kv(worker_pid, "VmRSS:"),
        idle_worker_rss_kib,
        "idle worker RSS changed"
    );
    assert_eq!(sess.fd_count(), authority_fds, "idle authority FDs changed");
    assert_eq!(
        proc_fd_count(worker_pid),
        worker_fds,
        "idle worker FDs changed"
    );
    assert_eq!(sess.worker_pid(), worker_pid, "idle worker changed");
    assert!(
        window.server_cpu_ns <= 10_000_000,
        "idle server+worker CPU too high: {} ns over {:?}",
        window.server_cpu_ns,
        interval
    );
    assert!(
        window.server_vol + window.server_nonvol <= 20,
        "idle context switches too high: vol={} nonvol={}",
        window.server_vol,
        window.server_nonvol
    );
    let (header1, pixels1) = sess.read_output().expect("w14 post-idle output");
    assert_eq!(header1.seq, header0.seq, "idle published a frame");
    assert_eq!(pixels1, expected);
    let after_status = sess.status();
    let metrics = build_wm_metrics(
        mode,
        &sess,
        worker_pid,
        idle_authority_rss_kib,
        idle_worker_rss_kib,
        before,
        after,
        interval,
        0,
        0,
        Vec::new(),
        Vec::new(),
        &before_status,
        &after_status,
        header0.seq,
        header1.seq,
    );
    assert_wm_common_invariants(
        "workload14_wm_static_multi_window_idle",
        mode,
        &metrics,
        &before_status,
        &after_status,
        3,
        worker_pid,
    );
    assert_eq!(metrics.output_frames, 0);
    assert_eq!(metrics.snapshots_created, 0);
    assert_eq!(metrics.worker_reused_layers, 0);
    assert_eq!(metrics.worker_composed_pixels, 0);
    assert_eq!(metrics.ipc_messages, 0);
    assert_eq!(metrics.ipc_fds_passed, 0);
    assert_eq!(metrics.wm_commands, 0);
    assert_eq!(metrics.hidden_commits, 0);
    assert_wm_clients_complete(&clients);
    sess.quit();
    metrics
}

#[test]
fn workload14_wm_static_multi_window_idle() {
    println!(
        "bench: workload14_wm_static_multi_window_idle profile={} geometry=320x240 headless clients=3 sources=160x240+160x120+160x120 frames=0 interval_ms={WM_IDLE_INTERVAL_MS} warmup=settle_50ms workload=three_window_tiled_static_idle_modes=monolithic_control,split_arena,split_copy",
        profile_name()
    );
    let mono = run_w14_case(WmBenchMode::Monolithic);
    let arena = run_w14_case(WmBenchMode::SplitArena);
    let copy = run_w14_case(WmBenchMode::SplitCopy);
    for metrics in [&mono, &arena, &copy] {
        print_wm_idle_mode("workload14_wm_static_multi_window_idle", metrics);
    }
    compare_wm_idle("workload14_wm_static_multi_window_idle", &mono, &arena);
    compare_wm_idle("workload14_wm_static_multi_window_idle", &mono, &copy);
}

#[test]
fn configured_binding_lookup_with_1024_records_is_bounded() {
    use pikes::core::bindings::{
        BindingAction, BindingRecord, BindingTable, MAX_BINDINGS, MOD_ALLOWED_MASK,
    };
    use pikes::core::wm::WmCommand;
    let masks = [1u32, 4, 5, 8, 9, 12, 13, 64, 65, 68, 69, 72, 73, 76, 77];
    let mut records = Vec::with_capacity(MAX_BINDINGS);
    let mut probes = Vec::with_capacity(MAX_BINDINGS);
    'outer: for mask in masks {
        for keycode in 1..=127u32 {
            if records.len() == MAX_BINDINGS {
                break 'outer;
            }
            records.push(BindingRecord {
                keycode,
                modifiers: mask,
                action: if records.len() % 5 == 0 {
                    BindingAction::DispatchAlias(format!("c0-1-{}", records.len()))
                } else {
                    BindingAction::Native(WmCommand::FocusNext)
                },
                options: 0,
            });
            probes.push((keycode, mask));
        }
    }
    assert_eq!(records.len(), MAX_BINDINGS);
    let mut table = BindingTable::new();
    table
        .install(records.clone())
        .expect("install 1024 binding records");
    for record in &records {
        assert_eq!(
            table.match_action(record.keycode, record.modifiers | (1 << 7)),
            Some(record.action.clone())
        );
    }
    let missing = (0..100_000u64).map(|i| {
        let (keycode, mask) = probes[(i as usize) % probes.len()];
        (keycode, mask)
    });
    let mut samples_ns = Vec::with_capacity(100_001);
    let start = Instant::now();
    let mut present_count = 0usize;
    for (keycode, mask) in missing {
        let t0 = Instant::now();
        if table.match_action(keycode, mask).is_some() {
            present_count += 1;
        }
        samples_ns.push(t0.elapsed().as_nanos() as u64);
    }
    let elapsed_ns = start.elapsed().as_nanos() as u64;
    assert_eq!(present_count, 100_000);
    assert_eq!(table.match_action(128, MOD_ALLOWED_MASK), None);

    samples_ns.sort_unstable();
    let median_ns = samples_ns[samples_ns.len() / 2];
    let p99_ns = samples_ns[(samples_ns.len() * 99) / 100];
    let max_ns = *samples_ns.last().unwrap();
    println!(
        "bench: configured_binding_lookup profile={} records=1024 lookups=100000 elapsed_ns={} mean_ns={:.1} median_ns={} p99_ns={} max_ns={} bounded=PASS",
        profile_name(),
        elapsed_ns,
        elapsed_ns as f64 / samples_ns.len() as f64,
        median_ns,
        p99_ns,
        max_ns
    );
    assert!(
        median_ns < 10_000 && p99_ns < 100_000,
        "1024-binding lookup regressed: median={median_ns}ns p99={p99_ns}ns"
    );
}

#[test]
fn control_plane_interference_bound() {
    // Conservative lab regression gate: sustained concurrent control-plane
    // reads (inspect/events/validate) must not stall frame presentation or
    // input dispatch beyond the documented budget. Not a hard real-time claim.
    let mut sess = SessionProc::launch_wm_with_transport("arena");
    sess.wait_epoch_running(1, T);
    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("wm fixture client");
    let initial = [0x10, 0x20, 0x30, 0xFF];
    client
        .commit_solid(initial, 320, 240, T)
        .expect("initial solid commit");
    let initial_expected = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: initial,
    }]);
    sess.wait_output_raw(1, &initial_expected, T, "initial interference output");
    sess.wait_status(wm_status_quiescent, T, "interference initial quiescent");
    let worker_pid = sess.worker_pid();
    let keycode = 45u32;

    let observe_frame = |sess: &SessionProc, color: [u8; 4]| {
        let expected = expected_solid_scene(&[SolidLayer {
            x: 0,
            y: 0,
            tile_w: 320,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color,
        }]);
        let deadline = Instant::now() + T;
        loop {
            if let Some((header, pixels)) = sess.read_output() {
                if header.epoch >= 1 && pixels == expected {
                    return;
                }
            }
            assert!(
                Instant::now() < deadline,
                "timeout observing expected output frame"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let measure_frames = |sess: &SessionProc, client: &mut WmFixtureClient, offset: u32| {
        let frames = if cfg!(debug_assertions) { 12 } else { 60 };
        let mut latencies = Vec::with_capacity(frames);
        for i in 0..frames {
            let seed = offset + i as u32;
            let color = [
                ((seed * 7 + 31) % 200 + 20) as u8,
                ((seed * 3 + 17) % 200 + 20) as u8,
                ((seed * 11 + 43) % 200 + 20) as u8,
                0xFF,
            ];
            let start = Instant::now();
            client
                .commit_solid(color, 320, 240, T)
                .expect("measured solid commit");
            observe_frame(sess, color);
            latencies.push(start.elapsed().as_nanos() as u64);
        }
        latencies
    };
    let measure_input = |sess: &SessionProc, client: &mut WmFixtureClient| {
        let samples = if cfg!(debug_assertions) { 3 } else { 5 };
        let mut latencies = Vec::with_capacity(samples);
        for _ in 0..samples {
            let before = client.key_count();
            let start = Instant::now();
            let response = sess.ctl(&format!("synthetic-key {keycode} pressed"));
            assert!(response.starts_with("ok"), "synthetic key: {response:?}");
            client
                .wait_key_count(before + 1, T)
                .expect("key press dispatch");
            latencies.push(start.elapsed().as_nanos() as u64);
            let response = sess.ctl(&format!("synthetic-key {keycode} released"));
            assert!(response.starts_with("ok"), "synthetic key: {response:?}");
            client
                .wait_key_count(before + 2, T)
                .expect("key release dispatch");
        }
        latencies
    };

    // Baseline: same session/backend/workload with no control-plane readers.
    let base_frames = measure_frames(&sess, &mut client, 0);
    let base_input = measure_input(&sess, &mut client);

    // Sustained concurrent inspect/events/validate reads over the private socket.
    let stop = Arc::new(AtomicBool::new(false));
    let ok_requests = Arc::new(AtomicU64::new(0));
    let err_requests = Arc::new(AtomicU64::new(0));
    let mut readers = Vec::new();
    for _ in 0..2 {
        let runtime_dir = sess.runtime_dir.clone();
        let stop = Arc::clone(&stop);
        let ok_requests = Arc::clone(&ok_requests);
        let err_requests = Arc::clone(&err_requests);
        readers.push(std::thread::spawn(move || {
            let requests = [
                "{\"op\":\"inspect\",\"target\":\"workspace\"}",
                "{\"op\":\"inspect\",\"target\":\"scene\"}",
                "{\"op\":\"inspect\",\"target\":\"metrics\"}",
                "{\"op\":\"events\",\"since\":0}",
                "{\"op\":\"validate\",\"action\":{\"action\":\"layout.move_window\",\"window_id\":1,\"target_workspace\":2}}",
            ];
            let mut index = 0usize;
            while !stop.load(Ordering::Relaxed) {
                let request = requests[index % requests.len()];
                index = index.wrapping_add(1);
                match pikes::ctl::control_request(&runtime_dir, request) {
                    Ok(response) if response.starts_with('{') => {
                        ok_requests.fetch_add(1, Ordering::Relaxed);
                    }
                    _ => {
                        err_requests.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
        }));
    }
    let concurrent_frames = measure_frames(&sess, &mut client, 10_000);
    let concurrent_input = measure_input(&sess, &mut client);
    stop.store(true, Ordering::Relaxed);
    for reader in readers {
        reader.join().expect("control reader thread");
    }
    let ok_requests = ok_requests.load(Ordering::Relaxed);
    let err_requests = err_requests.load(Ordering::Relaxed);
    assert!(ok_requests > 0, "no concurrent control requests succeeded");
    assert_eq!(
        sess.worker_pid(),
        worker_pid,
        "worker changed under control reads"
    );
    sess.wait_status(wm_status_quiescent, T, "interference final quiescent");
    let status = sess.status();
    assert_eq!(status["accepted_connections"], "1");
    assert_eq!(status["active_connections"], "1");
    assert_eq!(status["rejected_commits"], "0");
    assert_eq!(status["stale_rejected"], "0");
    assert_eq!(status["duplicates_ignored"], "0");

    let base_lat = stats_us(&base_frames);
    let concurrent_lat = stats_us(&concurrent_frames);
    let base_input_lat = stats_us(&base_input);
    let concurrent_input_lat = stats_us(&concurrent_input);
    let multiplier = budget_value("INTERFERENCE_P99_MULTIPLIER") as f64;
    let add_ns = budget_value("INTERFERENCE_ADD_NS") as f64;
    let allowed_p99_ns = base_lat.p99_us * 1000.0 * multiplier + add_ns;
    let concurrent_p99_ns = concurrent_lat.p99_us * 1000.0;
    let input_limit_ns = budget_value("INPUT_DISPATCH_MAX_NS") as f64;
    let concurrent_input_p99_ns = concurrent_input_lat.p99_us * 1000.0;
    let bounded = concurrent_p99_ns <= allowed_p99_ns
        && concurrent_input_p99_ns <= input_limit_ns
        && concurrent_lat.p50_us <= base_lat.p50_us * multiplier + add_ns / 1000.0;
    println!(
        "bench: control_plane_interference profile={} frames_per_phase={} readers=2 requests_ok={} requests_err={} base_frame_p50_us={:.1} base_frame_p99_us={:.1} concurrent_frame_p50_us={:.1} concurrent_frame_p99_us={:.1} allowed_p99_us={:.1} base_input_p99_us={:.1} concurrent_input_p99_us={:.1} input_limit_us={:.1} budget={}",
        profile_name(),
        base_frames.len(),
        ok_requests,
        err_requests,
        base_lat.p50_us,
        base_lat.p99_us,
        concurrent_lat.p50_us,
        concurrent_lat.p99_us,
        allowed_p99_ns / 1000.0,
        base_input_lat.p99_us,
        concurrent_input_lat.p99_us,
        input_limit_ns / 1000.0,
        if bounded { "PASS" } else { "FAIL" }
    );
    assert!(
        bounded,
        "control-plane interference exceeded conservative lab budget: frame p99 {:.1}us (allowed {:.1}us), input p99 {:.1}us (allowed {:.1}us)",
        concurrent_lat.p99_us,
        allowed_p99_ns / 1000.0,
        concurrent_input_lat.p99_us,
        input_limit_ns / 1000.0
    );
    sess.quit();
}
