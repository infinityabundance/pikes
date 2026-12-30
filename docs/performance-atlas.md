# Pikes Performance Atlas (programme, D216)

This document is the performance counterpart to the
[Compatibility Atlas](Compatibility%20Atlas/Pikes-D186-Omarchy-Compatibility-Atlas.md).
It is a **programme and measurement contract**, not a claim of achieved
performance. Every entry requires a correctness oracle and a paired performance
court inside the bounded Docker laboratory. All current entries are
**NOT MEASURED / OPEN** unless an evidence artifact is cited.

## 1. Governing distinction

Hyprland already implements damage tracking, occlusion culling, direct scanout,
GPU compositing, explicit synchronisation, damage-aware and cached blur,
variable frame scheduling, hardware cursors and direct client-buffer access.
Pikes must **match** these techniques and then eliminate work elsewhere as an
entire compositor architecture. Pikes must never claim a performance advantage
by disabling visual effects, functionality or correctness; comparisons are
valid only at equivalent visual and functional quality, in full-effects and
reduced-effects profiles, measuring the complete deployment process tree and
whole session.

## 2. Architectural optimisation objectives

| Area | Objective | Correctness oracle | Paired court | Status |
|---|---|---|---|---|
| Layout | Cached incremental updates; no unrelated workspace recomputation | exact geometry/state tests | layout update latency under 20 windows | OPEN |
| Window rules | Compiled matchers/expressions; evaluate only affected rules | rule policy/deferred/open-rule courts | rule evaluation cost/reload | OPEN |
| Scene | Stable identities, generation-based changes | inspect/generation/events tests | scene diff cost | OPEN |
| Input | Allocation-free common paths, bounded lookup | input/focus/key repeat tests | p50/p95/p99 input dispatch | OPEN |
| Damage | Small region sets, effect dependency expansion | pixel/partial-recompose tests | damage expansion cost | OPEN |
| Occlusion | Region-aware elimination of unnecessary drawing | occlusion/pixel tests | composition cost | OPEN |
| Animation | One evaluator, active-transition scheduling only | animation trajectory/timing courts | frame consistency/deadline misses | OPEN |
| Blur | Cache reusable backgrounds, invalidate affected regions | pixel/tolerance tests | blur cost at identical settings | OPEN |
| Shadows | Reusable masks/analytic evaluation | pixel/tolerance tests | shadow cost | OPEN |
| GPU | Persistent buffers/pipelines, batched submission | accelerated backend courts | composition/frame time | OPEN |
| IPC | Bounded messages, coalescing, no pixel serialisation | protocol/control courts | control/event latency | OPEN |
| CLI/agents | Event-driven subscriptions, no repeated full-state polling | watch/event courts | idle wakeups/agent latency | OPEN |
| Memory | Measured working sets, bounded arenas | arena/recovery tests | whole process-tree PSS/USS | OPEN |
| Scheduling | Deadlines, backpressure, no stale-frame accumulation | fault/backpressure courts | p95/p99 frame deadlines | OPEN |
| Recovery | Incremental retained state, no hot-path duplication | worker SIGKILL/recovery courts | recovery latency/survival | OPEN |

## 3. End-to-end pixel movement (current known gap)

The software worker can recompose only a damaged rectangle, but the output path
currently still passes the complete composed framebuffer to its output writer
and nested presenter. Incremental composition therefore does not yet translate
into incremental end-to-end memory traffic. Target architecture:

- damage-only end-to-end paths;
- zero-copy buffer sharing where correctness permits;
- explicit buffer lifetime and fence management;
- GPU-native composition;
- end-to-end damage tracking and direct scanout;
- persistent reusable render targets;
- on-demand capture only, never unnecessary capture work;
- no CPU readback from GPU memory.

A DMA-BUF descriptor alone does not prove immutability or recoverability; the
resource-lifetime contract must preserve Pikes' recovery guarantees.

Illustrative payload only (not measured Pikes or Hyprland bandwidth): at
3840x2160, 144 Hz, two full-frame 32-bit transfers per frame are 31.64 MiB and
9.56 GB/s of pixel payload; 10% damaged pixels is 0.956 GB/s; 1% is 0.096 GB/s.
Real traffic also includes source reads, destination writes and composition.

## 4. Latency programme

Instrument all internal stages in the Docker VM: input delivery, focus/hit-test/
binding/routing, application processing, surface commit/damage/scene transaction,
composition/effects/frame submission, presentation/refresh timing. Optimise
p95/p99 and worst-case transactions, frame-deadline reliability, responsiveness
during configuration reloads, heavy agent activity, rendering pressure and
simultaneous animations. Frame budgets: 60 Hz 16.67 ms, 120 Hz 8.33 ms,
144 Hz 6.94 ms, 240 Hz 4.17 ms, 360 Hz 2.78 ms. Physical input-to-photon
remains a separate unverified claim.

## 5. Required benchmark matrix (Pikes vs pinned Hyprland)

Same Docker VM, equivalent functionality/quality, paired and interleaved runs,
median/p95/p99/worst reported, losses recorded as carefully as wins:

| Workload | Measurements |
|---|---|
| Idle desktop | CPU, wakeups, whole-session PSS |
| Terminal scrolling | frame processing time, memory bandwidth |
| Chromium video | composition cost, dropped frames |
| Window animations | frame consistency, deadline misses |
| Glassy desktop | blur cost at identical settings |
| 20-window workspace | layout, focus, damage update time |
| Rapid window resizing | CPU, frame latency, input responsiveness |
| Multiple virtual outputs | scaling behaviour, aggregate cost |
| Agent workload | capture latency, input delivery, human interference |
| Configuration reload | worst-case stalls, responsiveness |
| Renderer failure | recovery time, application survival |

Never benchmark Pikes with effects disabled against Hyprland with effects
enabled.

## 6. Measurement rules

- Measure the complete compositor process tree (authority, workers, adapters,
  supervisor) and separately the whole session with identical Omarchy services;
  never equate authority-ready RSS with total session memory.
- Report the baseline, backend, workload, build profile, sample count and
  absolute timings; preserve raw artifacts and paired-court outputs.
- VM timings are never presented as physical display or input-to-photon
  benchmarks.
- Existing `./lab/run budget`, `footprint`, `bench` and `perf-court` remain the
  current bounded gates; the Performance Atlas courts are additional and are
  currently **NOT RUN** for the paired Hyprland reference (reference image is
  not authorized/present).

## 7. Measured Pikes-only baseline (D217)

`./lab/run perf-baseline` (`tests/perf_baseline.rs`, release profile) is the
first executable Performance Atlas slice. It starts a real bounded
software-headless 320x240 session with the real pinned Omarchy config through
the external Lua adapter, the external Hyprland IPC adapter, a real GTK3
client and a real foot terminal, verifies configuration/adapter/geometry/
frame/input/reload/capture/pixel-traffic oracles **before** measuring, then
collects `/proc` and harness metrics for the complete verified deployment
process tree. Tooling is test/lab-only and does not change production source
or budgets. Raw artifacts: `perf-baseline-summary.txt` (ordered `key=value`)
and `perf-baseline-human.txt` in `lab/artifacts/perf-baseline-*/`.

Scope label: `claim=pikes_only`, `backend=software-headless`, output 320x240,
`profile=release`, `presenter=worker`, `snapshot_transport=copy`. **Paired
Hyprland comparison is BLOCKED** (`reason=no authorized pinned reference
image`) and no physical display or input-to-photon claim is made.

### 7.1 Repeatability runs

| Evidence ID | Result | Duration | Total PSS / RSS / USS (KiB) | Idle authority+adapter+worker |
|---|---|---|---|---|
| `perf-baseline-1798635120` | PASS | 2539 ms | 32985 / 46888 / 26572 | 661,467 ns / 20 ctx per 1000 ms |
| `perf-baseline-1798635125` | PASS | 2543 ms | 32684 / 46972 / 25956 | 793,056 ns / 20 ctx per 1000 ms |

Both runs verified the same pinned config (`records=230 native=84 aliases=95
globals=51 skipped=22`, 14 startup stubs once), three disjoint in-bounds
320x240 tile geometries, exact worker-published frame header/geometry and
inner-rectangle pixel oracle, real GTK3 `entry=a`, broker/ctl/agent input
delivery, three reloads (`generation 1 -> 4`, no startup replay), five
`ppm_p6` captures (`fresh_worker`/`presentation_worker`) and a partial-damage
recompose path (`damage_recomposes=1 full_recomposes=0 skipped_composes=0`).
Both had `cleanup_all_processes_reaped=true`, `oom_kill delta=0`; run 2's
warm-cache cgroup peak was 93,659,136 B (delta 70,594,560 B); run 1 compiled
in-container and its peak was already 313,896,960 B (delta 0).

### 7.2 Process-tree memory (run `perf-baseline-1798635125`, KiB)

Max per-field over 3 samples 10 ms apart; only verified same-session pids
(`authority:16,worker:17,lua_adapter:19,hypr_adapter:18,client_gtk:98,client_foot:104,client_foot_pty:105`);
unrelated/host processes are never sampled. Run 1 is within 0.2% RSS / 0.9%
PSS / 2.3% USS of this table.

| Role | PSS | RSS | USS | Shared | Private |
|---|---:|---:|---:|---:|---:|
| authority | 3969 | 6304 | 2724 | 3580 | 2724 |
| worker | 2505 | 4636 | 1432 | 3204 | 1432 |
| lua_adapter | 1722 | 3000 | 1576 | 1424 | 1576 |
| hypr_adapter | 868 | 2020 | 744 | 1276 | 744 |
| client_gtk | 18187 | 21544 | 16000 | 5544 | 16000 |
| client_foot | 5234 | 8388 | 3368 | 5020 | 3368 |
| client_foot_pty | 199 | 1080 | 112 | 968 | 112 |
| **TOTAL** | **32684** | **46972** | **25956** | **21016** | **25956** |

This confirms the measurement rule: authority RSS alone is not the deployment
or session cost; adapters and real clients are reported separately and in the
total.

### 7.3 Idle window (1000 ms, `/proc` only, no authority polling)

Run `perf-baseline-1798635125`: authority **0 ns / 0 ctx**, worker **0 ns /
0 ctx**, Lua adapter **793,056 ns / 20 ctx** (voluntary 20, non-voluntary 0),
Hyprland adapter **0 ns / 0 ctx**, GTK client 499,884 ns / 20 ctx (fixture
50 ms idle timer), foot **0 ns / 0 ctx**, foot PTY child **0 ns / 0 ctx**.
Authority+adapter+worker total **793,056 ns / 20 ctx** per 1000 ms
(run 1: 661,467 ns / 20 ctx). The court gates authority/worker
(<=10 ms / <=20 ctx), Lua (<=3 ms / <=35 ctx), Hypr (<=5 ms / <=20 ctx) and
the combined group (<=10 ms / <=75 ctx) to detect new polling.

### 7.4 Timing distributions (run `perf-baseline-1798635125`)

Monotonic wall-clock samples include harness IPC and 5 ms poll granularity
for map/first-frame; these are bounded-VM baseline readings, not physical or
hard real-time claims.

| Metric | Samples | Median us | p95 us | p99 us | Worst us |
|---|---:|---:|---:|---:|---:|
| startup_authority | 1 | 2293.7 | 2293.7 | 2293.7 | 2293.7 |
| startup_lua_adapter | 1 | 46598.1 | 46598.1 | 46598.1 | 46598.1 |
| startup_hypr_adapter | 1 | 5167.7 | 5167.7 | 5167.7 | 5167.7 |
| startup_deployment | 1 | 72543.7 | 72543.7 | 72543.7 | 72543.7 |
| window_map (GTK+foot) | 2 | 10415.2 | 45950.2 | 45950.2 | 45950.2 |
| first_frame (GTK+foot) | 2 | 10486.0 | 46069.8 | 46069.8 | 46069.8 |
| frame_present (deterministic) | 20 | 96.3 | 227.3 | 308.1 | 308.1 |
| input_broker_dispatch | 12 | 39.7 | 98.6 | 98.6 | 98.6 |
| input_ctl_dispatch | 12 | 56.9 | 61.0 | 61.0 | 61.0 |
| agent_input | 6 | 57.0 | 65.2 | 65.2 | 65.2 |
| capture | 5 | 291.6 | 350.0 | 350.0 | 350.0 |
| config_reload | 3 | 55761.0 | 60996.0 | 60996.0 | 60996.0 |

Run `perf-baseline-1798635120` medians: startup authority/lua/hypr/deployment
2277.9/46433.6/5162.0/72359.4 us; window_map 10466.6 (worst 46035.7);
first_frame 10525.5 (worst 46186.7); frame_present 94.8 (p99 525.7);
input broker/ctl/agent 36.6/55.6/58.9; capture 300.6; reload 55836.8
(p95 62525.8). Startup/input/capture/reload medians vary by <3% (small-sample
broker outlier ~8%, frame p99 single outlier 525.7 vs 308.1 us); the exact
samples are in the two artifacts. GTK/foot map detail is recorded separately
in the artifacts (`gtk_us`/`foot_us`); GTK includes toolkit startup.

### 7.5 End-to-end pixel-traffic baseline (measured)

A deterministic 40x30 client update under the real pinned config (border 2)
took exactly one damage recompose (`full_recomposes=0`, `skipped=0`,
`reused_layers=2`):

| Quantity | Measured |
|---|---:|
| Changed client payload / authority `snapshot_bytes_copied` | **4,800 B** (40x30x4) |
| Worker recomposed damage rectangle (`worker_composed_pixels`) | **15,225 px = 60,900 B** (145x105 tile+border rect; both runs identical) |
| Full software output frame passed to output writer | **76,800 px = 307,200 B** pixel payload (+64 B header = **307,264 B** written per present) |
| Full-frame / damage-rectangle payload ratio | **5.044x** |
| Headless output file size (two full slots + header) | **614,464 B** |

This quantifies the known §3 gap without production hooks: incremental
composition recomposes only 60,900 B (for a 4,800 B changed layer), but the
output path still writes the complete 307,200 B composed framebuffer per
present. Nested-presenter full-frame bytes are **NOT MEASURED** because the
nested presenter is not active in this software-headless baseline; no number
is invented for it.

### 7.6 Remaining open/blocked

- Paired Pikes-vs-pinned-Hyprland comparisons remain **BLOCKED** (no
authorized pinned reference image); the benchmark matrix in §5, latency
improvement targets in §4 and optimisation rows in §2 remain **OPEN**.
- This baseline is a single bounded deployment workload (3 clients, idle +
sparse updates), not the full benchmark matrix, multi-output, 20-window,
Chromium/animation/blur/glassy, renderer-failure or long-running stability
coverage.
- Supervisor-inclusive and Quickshell whole-session identical-services
measurement, physical display/input-to-photon evidence and GPU/DRM
comparisons remain open.
