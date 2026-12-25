//! Same-backend benchmark with three paths over the identical 160x120 XRGB
//! fixture layer composed into the 320x240 headless output:
//!
//! 1. `direct`: one process loops fixture -> compose -> output write. No
//!    Wayland client, protocol, snapshot or recovery contract.
//! 2. `wayland_monolithic`: the real Wayland client + the same session
//!    authority/protocol/snapshot/callback code, but with the benchmark-only
//!    in-process presenter (`--bench-in-process-presenter`). Authority-owned
//!    snapshots are stored in memory; there is no worker process, memfd
//!    sealing/import, descriptor transfer or IPC.
//! 3. `wayland_split`: the real Wayland client + authority + separate worker
//!    process over SOCK_SEQPACKET + SCM_RIGHTS with sealed memfd snapshots.
//!
//! Comparing 3 against 2 isolates the cost of the process boundary, memfd
//! seal/import, descriptor pass and IPC round trip on this software SHM path.
//! Comparing 2 against 1 shows the cost of real Wayland protocol processing,
//! the authority snapshot copy and the recovery bookkeeping.
//!
//! Honest scope: headless software backend, file-backed output, bounded lab
//! container, one run per invocation. Not GPU/DRM evidence and not a
//! production SLO. Child CPU uses /proc/<pid>/stat ticks (10 ms resolution on
//! the lab kernel), so absolute per-frame child CPU has ~2-3% quantization.
//! Client-side CPU uses CLOCK_PROCESS_CPUTIME_ID and includes the test
//! harness's Wayland polling.

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

use common::{fixture_pixels, FixtureClient, SessionProc, FIXTURE_HEIGHT, FIXTURE_WIDTH};
use pikes::backend::software::{compose_views_into, ensure_frame_buffer, LayerView};
use pikes::core::{ConnectionId, PixelFormat, SurfaceKey, OUTPUT_HEIGHT, OUTPUT_WIDTH};
use pikes::ipc::LayerMeta;
use pikes::output::{
    create_output_file, write_frame, OutputHeader, OUTPUT_FORMAT_XRGB8888, OUTPUT_VERSION,
};

const WARMUP: usize = 200;
const FRAMES: usize = 5000;
const T: Duration = Duration::from_secs(10);
const SNAPSHOT_BYTES: usize = (FIXTURE_WIDTH * FIXTURE_HEIGHT * 4) as usize;
const OUTPUT_FRAME_BYTES: usize = (OUTPUT_WIDTH * OUTPUT_HEIGHT * 4) as usize + 64;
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
    let meta = layer_meta();
    let pid = std::process::id();
    let mut seq = 0u64;
    let mut out = Vec::new();
    ensure_frame_buffer(&mut out, OUTPUT_WIDTH, OUTPUT_HEIGHT);

    for i in 0..WARMUP {
        seq += 1;
        let pixels = fixture_pixels(frame_for(i), FIXTURE_WIDTH, FIXTURE_HEIGHT);
        assert!(compose_views_into(
            &mut out,
            OUTPUT_WIDTH,
            OUTPUT_HEIGHT,
            &[LayerView {
                meta,
                pixels: &pixels,
            }],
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
        write_frame(&file, &header, &out).expect("direct warmup write");
    }

    let cpu0 = process_cpu_ns();
    let mut latencies_ns = Vec::with_capacity(FRAMES);
    for i in 0..FRAMES {
        let start = Instant::now();
        seq += 1;
        let pixels = fixture_pixels(frame_for(WARMUP + i), FIXTURE_WIDTH, FIXTURE_HEIGHT);
        assert!(compose_views_into(
            &mut out,
            OUTPUT_WIDTH,
            OUTPUT_HEIGHT,
            &[LayerView {
                meta,
                pixels: &pixels,
            }],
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
        write_frame(&file, &header, &out).expect("direct measured write");
        latencies_ns.push(start.elapsed().as_nanos() as u64);
    }
    let cpu_ns = process_cpu_ns().saturating_sub(cpu0);
    drop(file);
    let _ = fs::remove_dir_all(&dir);
    DirectResult {
        latencies_ns,
        cpu_ns,
    }
}

struct PipelineResult {
    latencies_ns: Vec<u64>,
    total_cpu_ns: u64,
    bench_cpu_ns: u64,
    server_cpu_ns: u64,
    server_cpu_ticks: u64,
    ipc_messages: u64,
    ipc_fds: u64,
    snapshots_created: u64,
    snapshot_bytes: u64,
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
    let server_cpu_ticks = server_ticks1.saturating_sub(server_ticks0);
    let server_cpu_ns = server_cpu_ticks.saturating_mul(10_000_000);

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
        server_cpu_ticks,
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
    let direct = run_direct();
    let mono = run_wayland_pipeline(true, "memory");
    let split_copy = run_wayland_pipeline(false, "copy");
    let split_mapped = run_wayland_pipeline(false, "mapped");

    let direct_lat = stats_us(&direct.latencies_ns);
    let mono_lat = stats_us(&mono.latencies_ns);
    let split_copy_lat = stats_us(&split_copy.latencies_ns);
    let split_mapped_lat = stats_us(&split_mapped.latencies_ns);
    let direct_cpu = direct.cpu_ns as f64 / FRAMES as f64 / 1000.0;
    let mono_cpu = mono.total_cpu_ns as f64 / FRAMES as f64 / 1000.0;
    let split_copy_cpu = split_copy.total_cpu_ns as f64 / FRAMES as f64 / 1000.0;
    let split_mapped_cpu = split_mapped.total_cpu_ns as f64 / FRAMES as f64 / 1000.0;
    let overhead = |cpu: f64| -> (f64, f64) {
        let ratio = if mono_cpu > 0.0 { cpu / mono_cpu } else { 0.0 };
        (ratio, (ratio - 1.0) * 100.0)
    };
    let (copy_ratio, copy_pct) = overhead(split_copy_cpu);
    let (mapped_ratio, mapped_pct) = overhead(split_mapped_cpu);
    let mono_vs_direct_ratio = if direct_cpu > 0.0 {
        mono_cpu / direct_cpu
    } else {
        0.0
    };

    print_latencies("direct", &direct_lat);
    print_latencies("wayland_monolithic", &mono_lat);
    print_latencies("wayland_split_copy", &split_copy_lat);
    print_latencies("wayland_split_mapped", &split_mapped_lat);

    println!(
        "bench: direct cpu_us_per_frame={:.2} (no protocol/snapshot/recovery)",
        direct_cpu
    );
    println!(
        "bench: wayland_monolithic cpu_us_per_frame={:.2} client={:.2} server={:.2} server_ticks_10ms={} ratio_vs_direct={:.2}x memory_kib idle_server={} end_server={} end_server_fds={}",
        mono_cpu,
        mono.bench_cpu_ns as f64 / FRAMES as f64 / 1000.0,
        mono.server_cpu_ns as f64 / FRAMES as f64 / 1000.0,
        mono.server_cpu_ticks,
        mono_vs_direct_ratio,
        mono.idle_server_rss_kib,
        mono.end_server_rss_kib,
        mono.end_server_fds
    );
    let print_split = |label: &str, r: &PipelineResult, cpu: f64| {
        println!(
            "bench: {label} cpu_us_per_frame={:.2} client={:.2} authority_plus_worker={:.2} server_ticks_10ms={} memory_kib idle_authority={} idle_worker={} end_authority={} end_worker={} end_authority_fds={} end_worker_fds={} end_worker_threads={}",
            cpu,
            r.bench_cpu_ns as f64 / FRAMES as f64 / 1000.0,
            r.server_cpu_ns as f64 / FRAMES as f64 / 1000.0,
            r.server_cpu_ticks,
            r.idle_server_rss_kib,
            r.idle_worker_rss_kib,
            r.end_server_rss_kib,
            r.end_worker_rss_kib,
            r.end_server_fds,
            r.end_worker_fds,
            r.end_worker_threads
        );
    };
    print_split("wayland_split_copy", &split_copy, split_copy_cpu);
    print_split("wayland_split_mapped", &split_mapped, split_mapped_cpu);
    println!(
        "bench: split_copy_vs_wayland_monolithic cpu_ratio={:.2}x overhead_pct={:.1} p50_us_split={:.1} p50_us_mono={:.1}",
        copy_ratio, copy_pct, split_copy_lat.p50_us, mono_lat.p50_us
    );
    println!(
        "bench: split_mapped_vs_wayland_monolithic cpu_ratio={:.2}x overhead_pct={:.1} p50_us_split={:.1} p50_us_mono={:.1}",
        mapped_ratio, mapped_pct, split_mapped_lat.p50_us, mono_lat.p50_us
    );
    println!(
        "bench: ipc_per_frame split_copy: authority_sends={:.2} (Present; +1 Presented reply by protocol) authority_fds_passed={:.2}; split_mapped: authority_sends={:.2} authority_fds_passed={:.2}; monolithic: ipc_messages={:.2} ipc_fds={:.2}",
        split_copy.ipc_messages as f64 / FRAMES as f64,
        split_copy.ipc_fds as f64 / FRAMES as f64,
        split_mapped.ipc_messages as f64 / FRAMES as f64,
        split_mapped.ipc_fds as f64 / FRAMES as f64,
        mono.ipc_messages as f64 / FRAMES as f64,
        mono.ipc_fds as f64 / FRAMES as f64
    );
    println!(
        "bench: snapshots_per_frame snapshot_bytes_copied: monolithic={:.0} split_copy={:.0} split_mapped={:.0} (all {SNAPSHOT_BYTES}/frame); worker_output_bytes_written={OUTPUT_FRAME_BYTES} (header 64 + pixels)",
        mono.snapshot_bytes as f64 / FRAMES as f64,
        split_copy.snapshot_bytes as f64 / FRAMES as f64,
        split_mapped.snapshot_bytes as f64 / FRAMES as f64
    );
    println!(
        "bench: scope: direct = no Wayland/snapshot; wayland_monolithic = real client + same authority/protocol/snapshot/callback/composition/output, in-process memory snapshots, no worker/IPC/memfd/fd-pass; split_copy = copy-to-Vec + memfd write + worker read into reused buffer; split_mapped = direct mapped memfd copy + read-only worker mapping. All include the same real client/protocol/snapshot copy/composition/output."
    );

    assert_eq!(direct_lat.n, FRAMES);
    assert_eq!(mono_lat.n, FRAMES);
    assert_eq!(split_copy_lat.n, FRAMES);
    assert_eq!(split_mapped_lat.n, FRAMES);
    for (name, r) in [
        ("monolithic", &mono),
        ("split_copy", &split_copy),
        ("split_mapped", &split_mapped),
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
    for (name, r) in [("split_copy", &split_copy), ("split_mapped", &split_mapped)] {
        assert_eq!(
            r.ipc_messages, FRAMES as u64,
            "{name}: expected one authority Present per frame"
        );
        assert_eq!(
            r.ipc_fds, FRAMES as u64,
            "{name}: expected one descriptor transfer per frame"
        );
    }
    let best_ratio = copy_ratio.min(mapped_ratio);
    let best_pct = copy_pct.min(mapped_pct);
    if best_ratio <= 1.05 {
        println!(
            "bench: split_cpu_budget_5pct=PASS overhead_pct={best_pct:.1} (best transport vs equivalent Wayland monolithic baseline)"
        );
    } else {
        println!(
            "bench: split_cpu_budget_5pct=FAIL overhead_pct={best_pct:.1} (copy={copy_pct:.1}, mapped={mapped_pct:.1}; vs equivalent Wayland monolithic baseline; software SHM path)"
        );
    }
}
