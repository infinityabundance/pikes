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

The software worker recomposes only a damaged rectangle: since D229 client
`wl_surface` damage is retained and propagated through authority/IPC so the
composed damage tracks changed pixels (measured 1.00x composition
amplification; §15), and since D230 the headless output writer publishes only
independent per-slot accumulated damage rows (and the nested presenter uploads
per-parent-buffer damage), so a steady 20x15 update writes 1,200 B pixels /
1,264 B including the header instead of the 307,264 B full frame (§16). Since
D239 (§23) the authority also retains ordinary client snapshots
incrementally in the default copy transport: the same steady 20x15 update
copies 1,200 B into mutable retained storage instead of the historical
4,800 B full surface. Remaining gaps are incremental snapshot transport for
mapped/arena (and immutable output/internal/lock classes), GPU/DRM/
accelerated-worker damage publication, nested runtime byte measurement and
scaled/effect damage mapping. Target architecture:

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
- Role memory sums are a **conservative aggregate of independently observed
  per-role maxima**, never a simultaneous deployment peak; where a single
  bounded pass samples all live PIDs, report that single-pass total separately
  and label it as sequential reads, not an atomic snapshot. The perf-baseline
  boundary is **compositor + application workload** (Quickshell/Omarchy services
  are not launched), not a complete-desktop claim. Report process rollups and
  cgroup `memory.current`/`memory.peak` side by side without claiming equality.
- Report the baseline, backend, workload, build profile, sample count and
  absolute timings; preserve raw artifacts and paired-court outputs.
- VM timings are never presented as physical display or input-to-photon
  benchmarks.
- Existing `./lab/run budget`, `footprint`, `bench` and `perf-court` remain the
  current bounded gates; the Performance Atlas courts are additional and are
  currently **NOT RUN** for the paired Hyprland reference (reference image is
  not authorized/present).

## 7. Measured Pikes-only baseline (D217, historical)

> **D219 correction:** this original D217 table measured a fixed seven-PID
> role list and omitted the persistent Lua interpreter spawned by
> `pikes-compat-lua`. The corrected dynamic-descendant, three-boundary
> baseline with Lua interpreter and cgroup reconciliation is in §8; the §7
> numbers below are preserved as historical evidence only.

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

> **Historical D217 baseline.** The `snapshot_bytes_copied` row above records
> the pre-D239 full-surface snapshot copy (4,800 B). D239 (§23) later measures
> a steady 20x15 partial update copying 1,200 B (300 px) in the default copy
> transport; composition and publication follow §15/§16 and D239.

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

## 8. Corrected three-boundary baseline (D219, historical labels)

> **D221 correction:** the D219 third boundary called "Complete desktop" is **compositor + application workload** (the court does not launch Quickshell or Omarchy services). D221 also labels role sums as a conservative aggregate of independent per-role maxima, reports a single-pass total separately, and renames the boundary in summary keys/human output. The D219 tables below are preserved as historical evidence with their original label.

`./lab/run perf-baseline` now discovers and classifies every live descendant
of verified deployment roots per sample from `/proc` ppid/cmdline, includes
the persistent Lua interpreter child of `pikes-compat-lua` in both memory and
idle totals, and reports three nested boundaries:

- **Authority**: trusted compositor core process(es) and direct authority
helpers (`authority`, `authority_helper`; one process in this baseline).
- **Complete compositor**: authority + presentation worker + Lua adapter +
persistent Lua interpreter + Hyprland adapter + every required helper
descendant (5 processes in this baseline).
- **Complete desktop**: complete compositor + the court's workload client
processes (`client_gtk`, `client_foot`, `client_foot_pty`; 8 processes in
this baseline). The perf-baseline court does not launch Quickshell or
Omarchy services, so no Quickshell/Omarchy service claim is made here.

Two fresh final runs: `perf-baseline-1798651966` (2557 ms) and
`perf-baseline-1798651975` (2545 ms), both PASS, `claim=pikes_only`,
`backend=software-headless` 320x240, release, `presenter=worker`,
`snapshot_transport=copy`, all correctness oracles PASS, cleanup reaped,
`oom_kill` delta 0. Verified pids both runs:
`authority:16,worker:17,hypr_adapter:18,lua_adapter:19,lua_interpreter:20,
client_gtk:98,client_foot:104,client_foot_pty:105`; Lua interpreter present
in 3/3 memory samples. **Paired Hyprland comparison remains BLOCKED** (no
authorized pinned reference image); no physical display or input-to-photon
claim.

### 8.1 Per-role and three-boundary memory (KiB, max per-field over 3 samples 10 ms apart)

Run 1 `perf-baseline-1798651966`:

| Role / boundary | PIDs | PSS | RSS | USS | Shared | Private |
|---|---:|---:|---:|---:|---:|---:|
| authority | 16 | 4165 | 6348 | 3064 | 3284 | 3064 |
| worker | 17 | 2342 | 4228 | 1424 | 2804 | 1424 |
| lua_adapter | 19 | 1703 | 2968 | 1560 | 1408 | 1560 |
| lua_interpreter | 20 | 1519 | 2828 | 1352 | 1476 | 1352 |
| hypr_adapter | 18 | 859 | 2008 | 740 | 1268 | 740 |
| client_gtk | 98 | 18196 | 21668 | 15956 | 5712 | 15956 |
| client_foot | 104 | 5262 | 8464 | 3348 | 5116 | 3348 |
| client_foot_pty | 105 | 207 | 1160 | 112 | 1048 | 112 |
| **AUTHORITY boundary** | 1 | **4165** | **6348** | **3064** | **3284** | **3064** |
| **COMPLETE COMPOSITOR boundary** | 5 | **10588** | **18380** | **8140** | **10240** | **8140** |
| **COMPLETE DESKTOP boundary** | 8 | **34253** | **49672** | **27556** | **22116** | **27556** |

Run 2 `perf-baseline-1798651975`:

| Role / boundary | PIDs | PSS | RSS | USS | Shared | Private |
|---|---:|---:|---:|---:|---:|---:|
| authority | 16 | 4188 | 6336 | 3120 | 3216 | 3120 |
| worker | 17 | 2445 | 4432 | 1544 | 2888 | 1544 |
| lua_adapter | 19 | 1739 | 3004 | 1596 | 1408 | 1596 |
| lua_interpreter | 20 | 1521 | 2820 | 1352 | 1468 | 1352 |
| hypr_adapter | 18 | 881 | 2044 | 760 | 1284 | 760 |
| client_gtk | 98 | 18176 | 21620 | 15936 | 5684 | 15936 |
| client_foot | 104 | 5281 | 8476 | 3360 | 5116 | 3360 |
| client_foot_pty | 105 | 203 | 1124 | 112 | 1012 | 112 |
| **AUTHORITY boundary** | 1 | **4188** | **6336** | **3120** | **3216** | **3120** |
| **COMPLETE COMPOSITOR boundary** | 5 | **10774** | **18636** | **8372** | **10264** | **8372** |
| **COMPLETE DESKTOP boundary** | 8 | **34434** | **49856** | **27780** | **22076** | **27780** |

The persistent Lua interpreter adds 1,519/2,821/1,352 KiB (run 1) and
1,521/2,820/1,352 KiB (run 2) to the Complete compositor boundary; the
corrected complete-compositor PSS is ~10.6-10.8 MiB and complete-desktop PSS
~34.3-34.4 MiB, not the 7-pid D217 total.

### 8.2 Idle window (1000 ms, `/proc` only, per boundary)

| Run | Authority | Complete compositor (incl. Lua interpreter) | Complete desktop | Appeared/exited |
|---|---|---|---|---|
| `1798651966` | 0 ns / 0 ctx | 238,874 ns / 20 ctx | 401,352 ns / 40 ctx | none |
| `1798651975` | 0 ns / 0 ctx | 222,807 ns / 21 ctx | 352,413 ns / 41 ctx | none |

Per-role both runs: authority 0/0, worker 0/0, lua_adapter 238,874 ns/20 ctx
(run 1) and 222,807 ns/21 ctx (run 2), **lua_interpreter 0 ns/0 ctx both**,
hypr_adapter 0/0, client_gtk 162,478 ns/20 ctx and 129,606 ns/20 ctx,
client_foot 0/0, client_foot_pty 0/0. The court's authority/worker/Lua/Hypr/
combined bounded idle gates all pass.

### 8.3 Cgroup reconciliation (sampled, side by side)

| Run | memory.max | memory.current before -> after | sampled current peak | memory.peak before -> after (delta) | pids.current/peak | oom_kill |
|---|---:|---|---:|---|---|---:|
| `1798651966` | 17179869184 | 20,525,056 -> 44,859,392 B | 41,926,656 B | 22,839,296 -> 92,172,288 B (+69,332,992 B) | 6->38 / 7->48 | 0 |
| `1798651975` | 17179869184 | 20,348,928 -> 46,010,368 B | 42,520,576 B | 22,360,064 -> 93,458,432 B (+71,098,368 B) | 6->38 / 7->48 | 0 |

Both artifacts state explicitly that role/boundary sums are process rollups
(per-field maxima) while cgroup `memory.current`/`memory.peak` include page
cache and kernel accounting; they are reported side by side with no equality
claim. Run 1's larger memory.peak delta is the bound container's warm page
cache/build-share accounting, not a role-sum claim.

### 8.4 Timing distributions and pixel traffic (run `perf-baseline-1798651975`)

Sample sizes are unchanged from §7 (startup 1 each, window map/first frame 2,
frame present 20, broker/ctl input 12 each, agent input 6, capture 5, reload
3). Run 2 medians (us): startup authority 2318.3, Lua 51797.4, Hypr 5167.9,
deployment 72861.7; window map 10485.5 (worst 46135.7); first frame 10539.9
(worst 46255.7); frame present 76.3 (p95 156.3, p99/worst 241.9); broker input
40.7; ctl input 56.6; agent input 57.2; capture 310.4; reload 55946.0 (p95/
p99/worst 63373.3). Run 1 medians: startup authority 2316.4, Lua 51839.9,
Hypr 5175.5, deployment 72915.5; window map 10446.3 (worst 45939.2); first
frame 10512.0 (worst 46078.0); frame present 79.7 (p95 156.4, p99 233.9);
broker/ctl/agent 35.1/50.2/53.7; capture 287.5; reload 58063.7. Pixel traffic
is identical to §7: 4,800 B changed/snapshot payload, 15,225 px / 60,900 B
worker damage rectangle, full 76,800 px / 307,200 B pixels + 64 B header =
307,264 B per present (ratio 5.044x), output file 614,464 B; nested-presenter
bytes remain `NOT_MEASURED` (not active in the software-headless baseline).

### 8.5 Remaining open/blocked

- Paired Pikes-vs-pinned-Hyprland comparison remains **BLOCKED** (no
  authorized pinned reference image); the benchmark matrix, p99 certification
  sample sizes and optimisation rows remain OPEN.
- Quickshell and Omarchy services are not launched by `perf-baseline`, so
  Complete desktop currently covers the court's real workload clients only
  (GTK3 and foot + PTY); identical-services whole-session measurement, physical
  GPU/DRM/seat/login/display/input-to-photon evidence and long-running
  stability remain open.

## 9. D221 accounting refinements and IPC reactor latency

### 9.1 Labels, conservative maxima and single-pass totals

`tests/common/perf.rs` and `tests/perf_baseline.rs` now report:

- **Boundary 1 — Authority**: trusted authority core and direct helpers.
- **Boundary 2 — Complete compositor**: authority + worker + Lua adapter +
  persistent Lua interpreter + Hyprland adapter + required helpers (5 processes
  in this baseline).
- **Boundary 3 — Compositor + application workload**: complete compositor +
  the court's real workload client processes (`client_gtk`, `client_foot`,
  `client_foot_pty`; 8 processes). `boundary_compositor_application_workload_scope`
  and human output state explicitly that Quickshell/Omarchy services are not
  launched.

Role and boundary memory values are explicitly a **conservative aggregate of
independently observed per-role maxima** (`mem_aggregation`,
`mem_conservative_role_maxima_total_scope`), never a simultaneous deployment
peak. Each run also reports a **single-pass sample** (`mem_single_pass_boundary_sample_index`,
`mem_single_pass_aggregation`) taken from one bounded pass that sampled all live
PIDs sequentially; this is not an atomic snapshot. In these runs the maximum
PSS sample also happened to contain the per-role maxima, so the single-pass and
aggregate numbers coincide; the distinction and labels remain explicit and are
covered by the pure test `boundary_labels_and_conservative_maxima_vs_single_pass_are_explicit`.
Cgroup `memory.current`/`memory.peak` are kept side by side with no equality
claim.

Two fresh final runs: `perf-baseline-1798657962` (2561 ms) and
`perf-baseline-1798657972` (2588 ms), both PASS, `claim=pikes_only`, release,
`backend=software-headless` 320x240, all correctness oracles PASS, clean reap,
`oom_kill` delta 0. Verified pids: run 1
`authority:75,worker:76,hypr_adapter:77,lua_adapter:78,lua_interpreter:79,client_gtk:157,client_foot:163,client_foot_pty:164`;
run 2 `authority:16,worker:17,hypr_adapter:18,lua_adapter:19,lua_interpreter:20,client_gtk:98,client_foot:104,client_foot_pty:105`.

Run 1 (`perf-baseline-1798657962`, KiB):

| Role / boundary | PIDs | PSS | RSS | USS | Shared | Private |
|---|---:|---:|---:|---:|---:|---:|
| authority | 75 | 4181 | 6332 | 3116 | 3216 | 3116 |
| worker | 76 | 2456 | 4432 | 1560 | 2872 | 1560 |
| lua_adapter | 78 | 1725 | 2928 | 1592 | 1336 | 1592 |
| lua_interpreter | 79 | 1510 | 2816 | 1344 | 1472 | 1344 |
| hypr_adapter | 77 | 895 | 2064 | 772 | 1292 | 772 |
| client_gtk | 157 | 18266 | 21744 | 16024 | 5720 | 16024 |
| client_foot | 163 | 5276 | 8464 | 3368 | 5096 | 3368 |
| client_foot_pty | 164 | 207 | 1128 | 116 | 1012 | 116 |
| **Authority (role-maxima aggregate)** | 1 | **4181** | **6332** | **3116** | **3216** | **3116** |
| **Complete compositor (role-maxima aggregate)** | 5 | **10767** | **18572** | **8384** | **10188** | **8384** |
| **Compositor + application workload (role-maxima aggregate)** | 8 | **34516** | **49908** | **27892** | **22016** | **27892** |
| Single-pass sample #0 (all live PIDs, sequential) | 8 | 34516 | 49908 | 27892 | 22016 | 27892 |

Run 2 (`perf-baseline-1798657972`, KiB):

| Role / boundary | PIDs | PSS | RSS | USS | Shared | Private |
|---|---:|---:|---:|---:|---:|---:|
| authority | 16 | 4187 | 6360 | 3112 | 3248 | 3112 |
| worker | 17 | 2334 | 4276 | 1436 | 2840 | 1436 |
| lua_adapter | 19 | 1730 | 2976 | 1592 | 1384 | 1592 |
| lua_interpreter | 20 | 1519 | 2824 | 1352 | 1472 | 1352 |
| hypr_adapter | 18 | 878 | 1984 | 764 | 1220 | 764 |
| client_gtk | 98 | 18302 | 21712 | 16116 | 5596 | 16116 |
| client_foot | 104 | 5262 | 8408 | 3388 | 5020 | 3388 |
| client_foot_pty | 105 | 212 | 1164 | 116 | 1048 | 116 |
| **Authority (role-maxima aggregate)** | 1 | **4187** | **6360** | **3112** | **3248** | **3112** |
| **Complete compositor (role-maxima aggregate)** | 5 | **10648** | **18420** | **8256** | **10164** | **8256** |
| **Compositor + application workload (role-maxima aggregate)** | 8 | **34424** | **49704** | **27876** | **21828** | **27876** |
| Single-pass sample #0 (all live PIDs, sequential) | 8 | 34424 | 49704 | 27876 | 21828 | 27876 |

Idle 1000 ms (`/proc` only): run 1 authority/worker/lua_interpreter/hypr/foot/pty
0 ns/0 ctx, lua_adapter 393,826 ns/20 ctx, gtk 267,529 ns/20 ctx →
complete compositor 393,826 ns/20 ctx, compositor+application workload
661,355 ns/40 ctx; run 2 lua_adapter 355,339 ns/20 ctx, gtk 278,376 ns/20 ctx
→ complete compositor 355,339 ns/20 ctx, workload 633,715 ns/40 ctx; the other
roles 0/0; appeared=`[]`, exited=`[]` both. Cgroup run 1: `memory.max=17179869184`,
current 61,071,360 -> 84,463,616 B (sampled peak 81,326,080 B), peak
379,580,416 -> 379,580,416 B (delta 0), pids.current 6 -> 38, pids.peak 29 -> 48,
oom_kill 0; run 2 current 20,500,480 -> 43,270,144 B (sampled peak 42,098,688 B),
peak 22,831,104 -> 90,714,112 B (delta 67,883,008 B), pids same, oom_kill 0.
Run 2 timing medians (samples unchanged): startup authority 2.33 ms, Lua
52.03 ms, Hypr 5.22 ms, deployment 78.30 ms; window map 10.39 ms (worst 45.98);
first frame 10.44 ms (worst 46.11); frame present 90.9 us (p95 152.8, worst
250.2); broker 25.3 us; ctl 58.2 us; agent 53.7 us; capture 345.9 us; reload
58.55 ms (p95 67.10). Run 1 medians: startup 2.30/51.76/5.18/72.96 ms; map
10.47 (worst 46.09); first frame 10.53 (worst 46.24); frame 78.9 us (p95 129.4,
worst 231.9); broker/ctl/agent 26.8/57.2/50.9 us; capture 346.1 us; reload
58.35 ms (p95 62.59). Pixel traffic is unchanged from §7/§8: 4,800 B
changed/snapshot, 15,225 px / 60,900 B damage rectangle, 76,800 px / 307,200 B
+64 B header = 307,264 B per present (ratio 5.044x), output file 614,464 B,
nested-presenter bytes `NOT_MEASURED`.

### 9.2 IPC reactor latency evidence (external Hyprland adapter only)

`src/bin/pikes-compat-hypr.rs` replaces the D219 global 250 ms response-drain
event barrier with a fully nonblocking, deadline-aware, bounded fair reactor:
per-connection request state machines (Reading/Ready/Writing/Draining),
nonblocking reads/writes with `poll` POLLIN/POLLOUT readiness, bounded write
queues/budgets, per-peer-pid (SO_PEERCRED) consistency hold for the Quickshell
phantom-toplevel race that is never extended by overlapping requests and never
holds a different process's event subscriber, explicit request overload
rejection and stalled-client disconnect, 500 ms receive/admission deadline,
40 ms settle timeout for unrecognized requests, and POLLOUT-monitored event
subscribers with bounded 64 KiB queues and drop accounting. Kernel send
buffers on accepted sockets are bounded to 4 KiB so backpressure reaches the
explicit queues promptly.

The deterministic latency test (`hypr_ipc_slow_request_readers_do_not_delay_unrelated_event_subscriber`)
keeps an event subscriber in a separate process (`tests/fixtures/unix_event_stream.c`)
while two overlapping slow request readers continuously open request sockets,
send `j/clients`, and leave responses unread for a 420 ms storm. Each trial
measures one title event from client commit to child receipt:

| Measurement | Samples | Median | p95 | Worst |
|---|---:|---:|---:|---:|
| Pre-D221 D219 barrier, baseline (`shell-1798657220`) | 8 | 99 us | 121 us | 121 us |
| Pre-D221 D219 barrier, 2 slow readers | 5 | 340,002 us | 340,025 us | 340,025 us |
| D221 reactor, baseline (`test-1798658295`) | 8 | 117 us | 161 us | 161 us |
| D221 reactor, 2 slow readers (`test-1798658295`) | 5 | 243 us | 395 us | 395 us |

Sample definitions: 8 baseline samples and 5 contention (2 slow readers)
samples; p95 equals the maximum at n=5; the assertion is worst observed
latency < 150 ms (a diagnostic distribution, not p99 certification). All five
D221 stress events were delivered while the slow readers were still active;
the pre-fix events were gated behind the 420 ms storm (~3,435x baseline;
340.025 ms worst). The corrected D221 comparison is median-to-median: 243 us
is approximately 1,399x lower than the 340,002 us pre-fix median (the historical
861x figure was median-to-maximum and is not the improvement); worst stress
latency was 395 us. Earlier D221 iterations recorded stress medians/worsts
355/377 us (`shell-1798657361`) and 372/469 us (`shell-1798657648`). The D219
reviewer's >6,000 ms overlapping-reader case is not reproduced by this shorter
bounded storm, but the removed global barrier was its cause;
unrelated-subscriber delivery is now independent of slow readers.

Additional adapter stress/regression tests all PASS in `test-1798658295`
(27 tests in `tests/hypr_ipc_adapter.rs`): 16 silent connections plus an
incomplete fragmented dispatch do not block healthy requests/events and the
partial request is disconnected at the 500 ms receive deadline; fragmented
queries/commands and half-closed complete/incomplete requests respond promptly;
unknown query/malformed dispatch settle within 40 ms (no 2 s wait); a large
`j/clients` response (>8 KiB) to a slow reader does not block healthy requests
or a concurrent large response; 16 saturated Writing readers produce explicit
`err overloaded` rejection and recovery after disconnect; 8 event subscribers
reject a ninth explicitly and a slow/full subscriber is dropped on bounded
queue saturation while a healthy subscriber continues and a new subscriber
recovers. The existing D219 race regressions remain PASS and `omarchy-court`
passed three consecutive full runs (`omarchy-court-1798657978`, `-1798658061`,
`-1798658147`), 9/0 each.

### 9.3 Remaining open/blocked

- Paired Pikes-vs-pinned-Hyprland comparison remains **BLOCKED** (no
authorized pinned reference image); the benchmark matrix, p99 certification
sample sizes and optimisation rows remain OPEN.
- The consistency hold is a bounded proxy, not a protocol acknowledgement:
socket closure is not proof that Quickshell applied a response, and the hold
only correlates same-process (SO_PEERCRED pid) request/event sockets. Its
exact limits are documented in `docs/contracts.md` §118.
- Resolution-aware memory accounting, identical-services whole-session
measurement, physical GPU/DRM/seat/login/display/input-to-photon evidence,
incremental snapshot retention, GPU/DRM/accelerated-worker damage publication
and telemetry, nested runtime byte measurement, idle-wakeup redesign and
long-running stability remain open (software-headless D230 per-buffer partial
publication is measured in §16).

## 10. D223 Hyprland-faithful framing, burst admission and synchronous authority stall

D223 deletes the speculative request-completeness machinery in
`src/bin/pikes-compat-hypr.rs` and drains request bytes to `EAGAIN`/EOF before
classifying the accumulated request (pinned Hyprland `CUnixPeer::readRequest()`
semantics). The 16-request fixed rejection regression is replaced by explicit
kernel listener backlogs (`REQUEST_LISTEN_BACKLOG=256`, event `32`) with 128
active request slots and fair `<=8` accepts/`<=4` handlers per iteration.

Measured request-burst admission (`hypr_ipc_burst_of_80_requests_all_served_within_backlog`,
80 legitimate connections opened before writes; artifact
`d223-burst-admission.txt` in `test-1798660649`):

| Condition | Samples | Requests served | Elapsed |
|---|---:|---:|---:|
| Idle | 1 | 80/80 | 857 us |
| 2-thread CPU contention | 1 | 80/80 | 809 us |

Silent-client admission deadline under the same 2-thread CPU contention was
measured at 500 ms (`d223-stalled-eviction.txt`): empty silent clients are
disconnected at the fixed 500 ms accept-to-receive deadline; at the active
ceiling only the oldest silently empty `Reading` (no buffered/readable bytes)
or oldest `Draining` connection is evicted, and explicit `err overloaded` is
reserved for genuine active-slot exhaustion. There is no guessed 50 ms grace.

Consistency-hold regression (`d223-hold-overlap.txt`): two overlapping
same-process large unread requests plus the same process's event subscription
and an independent-process subscriber. Unrelated delivery was 674 us; the
same-peer event stayed held and was delivered after the fixed 250 ms deadline
at ~230,029 us while both request slots remained open/unread (queued event not
dropped, hold not extended by overlap).

Residual synchronous authority stall (explicit limitation, artifact
`d223-authority-stall.txt`): while the authority was `SIGSTOP`ed, a
`j/monitors` request blocked the adapter loop until its synchronous
`ctl_request_bounded` deadline; the request returned `err monitors unavailable`
at 2,050 ms (`CTL_TIMEOUT=2 s`) and an unrelated cached `j/status` was
observably delayed 1,750 ms before responding; `SIGCONT` restored live
`j/monitors`. The adapter external socket path is nonblocking, but handlers are
not fully nonblocking: a delayed authority response can still stall the loop up
to 2 s. Serving reads from a generation-stamped watch snapshot and submitting
mutations as asynchronous ordered authority transactions remains required end
state.

Fresh D223 latency run (`test-1798660649`, same bounded 2-slow-reader storm):
8 baseline samples median 147 us / p95 166 / worst 166 us; 5 contention samples
median 382 / p95 486 / worst 486 us; p95 equals max at n=5, assertion worst
observed <150 ms, 5/5 events delivered during the storm. This is a diagnostic
software-headless 320x240 distribution, not p99 certification. D221 historical
rows remain in §9 with corrected definitions (8 baseline / 5 contention samples,
p95=max, worst<150 ms, median-to-median ~1,399x, not 861x median-to-max).

Budgets after deletion (`budget-1798661089` PASS, `footprint-1798661102`
`budget_verdict=yes`): adapter Rust 12,401/12,650 SLOC (`pikes-compat-hypr.rs`
2,014), deployment 66,488/67,800, authority 47,621/48,500 unchanged, Hyprland
adapter stripped 682,168/695,800 B (unstripped 3,883,224 diagnostic reference
3,960,000), deployment stripped 6,287,368/6,388,800 B, ready RSS 5,008/6,144 KiB
(budget) / 5,004 KiB baseline (footprint), idle 0 ns/0 ctx, deps 64/70/125,
match/test artifacts `doctor-1798660623`, `fmt-1798660623`,
`fmt-1798660627`, `clippy-1798660631`, focused `shell-1798660635` 32/0,
`test-1798660649` 892/0/57, `working-day-court-1798660719`/`-1798660746`
34/12/6/0 across 52, `omarchy-court-1798660780`/`-1798660879`/`-1798660966`
9/0 each, `usability-court-1798661063` PASS, `lock-court-1798661072` 4/0,
`lua-adapter-court-1798661073` 7/0, all oom_kill=0, claim=pikes_only,
software-headless 320x240. Paired pinned Hyprland comparison remains BLOCKED.

## 11. D224 lock synchronisation, classification honesty and IPC coverage

D224 makes no performance claim change and changes no production code or
budget ceiling. D223 statistics remain the current diagnostic baseline: 8
baseline / 5 contention samples, p95 equals max at n=5, assertion worst
observed <150 ms, median-to-median ~1,399x (not 861x median-to-max). Fresh
D224 bounded-lab budgets confirm the deleted-code ceilings still hold:
`budget-1798662060` PASS (authority 47,621/48,500 SLOC; adapter Rust
12,401/12,650; deployment 66,488/67,800; Hyprland stripped 682,168/695,800 B;
deployment stripped 6,287,368/6,388,800 B; ready RSS 5,064/6,144 KiB; idle
0 ns/0 ctx; peak 409,915,392 B) and `footprint-1798662078`
`budget_verdict=yes` (baseline RSS 5,024/6,144 KiB, deps 64/70/125,
`prod_diagnose_bytes=1815`, `prod_diagnose_schema=yes`).

IPC request coverage is tracked in
`lab/compat-requirements/ipc-request-coverage.tsv`: reviewer-audit baseline at
D221 is 36/65 answered (55.4%, 29 remaining; request acceptance is not
behavioural parity), and the independently verified pinned Hyprland 0.57.2
socket1 source inventory is 38 builtins (10 answered / 4 partial / 24 not
answered). No latency, throughput or memory comparison against Hyprland is
created or strengthened by this increment; paired pinned Hyprland comparison
remains BLOCKED.

## 12. D226 scoped lock-screen provenance

D226 makes no performance claim change and changes no production rendering or
presentation path. It adds one bounded `/proc/<pid>/stat` process-group read
and one allowlisted-executable re-check at lock-request admission (no steady-
frame cost) and a single exclusive session role bit. D223 statistics remain
the current diagnostic baseline (8 baseline / 5 contention samples, p95=max,
assertion worst <150 ms, median-to-median ~1,399x); no latency, throughput or
memory comparison against pinned Hyprland is created or strengthened and the
paired pinned Hyprland comparison remains BLOCKED.

Fresh D226 bounded-lab budgets confirm unchanged ceilings hold:
`budget-1798667873` PASS (authority **48,185/48,500** SLOC in 50 files,
`session/mod.rs` raw 6,920/6,920, adapter Rust 12,492/12,650, deployment
67,143/67,800, authority stripped 4,525,592/4,610,000 B, unstripped
38,274,800 diagnostic reference 39,000,000 B, Lua adapter stripped
1,162,360/1,185,000 B, Hyprland adapter stripped 682,632/695,800 B,
deployment stripped 6,370,584/6,388,800 B, ready RSS 5,028/6,144 KiB, idle
0 ns/0 ctx, lock packages 125/130, peak 1,310,228,480 B, oom_kill=0) and
`footprint-1798667949` `budget_verdict=yes` (baseline RSS 5,084/6,144 KiB,
deps 64 normal / 70 all / 125 lock, `prod_diagnose_bytes=1815`,
`prod_diagnose_schema=yes`, `field_count=76`). No ceiling was revised and no
code was moved, excluded, minified or obfuscated.

## 13. D227 pinned mouse drag/resize bindings and interactive floating drag/resize

D227 is an observable-compatibility increment rather than a performance
increment; no new benchmark claim is made. Current pinned install truth (real
pinned config + real Lua 5.5.1 adapter, `lua-adapter-court-1798670869`) is
**`records=232 native=86 aliases=95 globals=51 skipped=20`**
(`callback_expression:8,dispatch:2,focus_monitor:2,keys_unsupported:8`),
replacing the historical D193/D198/D217/D219/D221/D226 measurement of
`records=230 native=84 aliases=95 globals=51 skipped=22` which remains
historical for those cited runs; the two new native records are the stock
`SUPER+mouse:272` `window.drag()` and `SUPER+mouse:273` `window.resize()`
binds with exact `{mouse=true}`. Interactive floating drag/resize motion is
driven from the existing physical pointer path and commits through the
existing authoritative WM transaction/configure/compose/worker path; no new
thread, polling loop or per-frame copy was added (threshold/clamp arithmetic
is bounded per motion event, and the interaction state is O(1) in
`InputState`). Fresh bounded lab: `test-1798671192` 910/0/59 (64 s, peak
464,809,984 B), `budget-1798671271` PASS (13 s, peak 466,731,008 B;
authority 48,737/49,650 SLOC, adapter Rust 12,543/12,650, Lua shim
2,140/2,200, deployment 67,746/69,000 SLOC, ready RSS 5,308/6,144 KiB, idle
0 ns/0 ctx), `footprint-1798671284` `budget_verdict=yes` (baseline RSS
5,116/6,144 KiB, deps 64/70/125, `prod_diagnose_bytes=1815`, `field_count=76`),
all oom_kill=0. `working-day-court-1798670364`/`-1798670408` and
`usability-court-1798670810` prove real-foot geometry/pixel/lock/worker-kill
behavior but make no throughput or to-photon latency claim; paired Hyprland
comparison remains BLOCKED and all claims are `pikes_only`, software-headless
320x240. See `docs/decisions.md` D227, `docs/evidence.md` D227,
`docs/contracts.md` §123 and `docs/architecture-budget.md` D227.

## 14. D228 resolution-aware resource accounting and high-resolution outputs

D228 is a resource-accounting and compatibility-boundary increment: outputs no
longer share the 8 MiB client-surface snapshot limit, while client surfaces
retain their unchanged `MAX_SURFACE_DIM=4096` / `MAX_SNAPSHOT_BYTES=8 MiB`
limits and capture retains its independent `MAX_CAPTURE_*` class. Output
policy is `MAX_OUTPUT_DIM=8192`, `MAX_OUTPUT_FRAME_BYTES=64 MiB`
(5120x2880 = 58,982,400 B accepted; 7680x4320 = 132,710,400 B rejected),
`MAX_OUTPUT_FILE_BYTES=128 MiB + 64 B`, and a separate explicit output-snapshot
aggregate `MAX_AGGREGATE_OUTPUT_SNAPSHOT_BYTES=192 MiB` (3 frames). The
executable court is `./lab/run resolution-court`
(`tests/resolution_accounting.rs`, release, software-headless, sequential,
`resolution-court-1798673028`, 5 measurements / 0 skipped, 1,257 ms, peak
container memory 877,686,784 B, oom_kill 0).

**Methods and labels.** Each resolution starts a fresh release authority +
software presentation worker, a real 320x240 Wayland SHM fixture client
(pixels verified at the output), real pinned Lua adapter + Lua 5.5.1
interpreter and real pinned Hyprland adapter (`j/monitors` geometry verified).
Per-role PSS/RSS are conservative aggregates of independent per-role maxima
over 3 samples 10 ms apart and are **not** a simultaneous deployment peak; the
single-pass measured process tree is separately labelled and is a sequential
read. `authority_helper` is the authority's non-worker descendant group
(included in the tree, excluded from the steady single-pass role list when
absent). `renderer_working_estimate` is output frame bytes + retained client
snapshot bytes (307,200 B in every row); the court reports output frame/file
allocation bytes, retained client/output snapshot bytes from status, lock
output-snapshot bytes (secure blank + committed lock surface = 2 frames, 0
after unlock), worker-SIGKILL recovery tree re-measurement, and bounded
window capture where it fits the independent capture class. cgroup
memory.current/memory.peak are reported side by side only; no equality is
claimed. All numbers are Pikes-only on this software-headless backend; no
physical GPU/DRM/seat, Omarchy full desktop service set, input-to-photon
latency or paired Hyprland differential claim is made.

| Output | Frame bytes | Output file bytes | Worker PSS KiB | Authority PSS KiB | Lua adapter / interpreter / Hypr PSS KiB | Single-pass tree PSS KiB | Recovery tree PSS KiB (worker / authority) | Lock output snapshot bytes | Renderer working estimate B | Capture (dimensions, file B, working B) | cgroup current before -> after B |
|---|---:|---:|---:|---:|---|---:|---|---:|---:|---|---|
| 320x240 | 307,200 | 614,464 | 2,037 | 3,899 | 1,758 / 1,636 / 947 | 13,515 | 10,628 (2,053 / 4,227) | 614,400 | 614,400 | 296x216, 191,823, 447,616 | 169,897,984 -> 178,044,928 |
| 1920x1080 | 8,294,400 | 16,588,864 | 9,833 | 3,960 | 1,806 / 1,621 / 933 | 20,720 | 18,495 (9,877 / 4,258) | 16,588,800 | 8,601,600 | 1896x1056, 6,006,545, 14,015,296 | 172,662,784 -> 224,354,304 |
| 2560x1440 | 14,745,600 | 29,491,264 | 16,140 | 3,952 | 1,765 / 1,627 / 922 | 25,571 | 24,809 (16,090 / 4,402) | 29,491,200 | 15,052,800 | 2536x1416, 10,772,945, 25,136,896 | 188,665,856 -> 259,235,840 |
| 3840x2160 | 33,177,600 | 66,355,264 | 34,167 | 3,901 | 1,742 / 1,626 / 948 | 42,384 | 42,738 (34,143 / 4,273) | 66,355,200 | 33,484,800 | 3816x2136, 24,452,945, 57,056,896 | 197,406,720 -> 387,969,024 |
| 5120x2880 | 58,982,400 | 117,964,864 | 59,336 | 3,971 | 1,784 / 1,624 / 915 | 67,630 | 67,959 (59,359 / 4,269) | 117,964,800 | 59,289,600 | `capture_too_large` (full output exceeds 8,388,608 px independent cap) | 257,638,400 -> 501,141,504 |

**Observations and overhead beyond the pixel buffer.** Worker PSS tracks the
output frame buffer almost linearly: subtracting one frame from worker PSS
leaves a roughly constant 1.70–1.77 MiB of worker/runtime overhead across all
five resolutions (e.g. 2,037 KiB at 307,200 B frame and 59,336 KiB at
58,982,400 B frame). Authority PSS remains ~3.9 MiB constant; external
adapters and the Lua interpreter remain ~0.9–1.8 MiB; the full single-pass
tree beyond one pixel frame stays roughly constant at ~10.3–13.5 MiB
(including adapters and fixture/court helpers). Lock/secure-blank output
snapshots are exactly two frames while locked and release to 0 after unlock;
retained client snapshots stay 307,200 B and steady output snapshots are 0.
Window capture succeeds through 3840x2160 with its independent working bound
and returns explicit `capture_too_large` at 5120x2880. The worker-SIGKILL
recovery tree delta is within the role-level noise and preserves connection
IDs and fixture pixels at every resolution (epoch 1->2). No recovery-only
full-frame copy is added; the only new authority-side memory saving is that
internal solid snapshots no longer materialize a full-output temporary `Vec`
(arena repeats one row; sealed streams bounded ≤1 MiB chunks).

**Validation and budget.** Full default suite `test-1798673609` **923 passed /
0 failed / 60 ignored across 68 blocks**; `resolution-court-1798673028` 5/0;
`working-day-court-1798673084`/`-1798673123` 34/12/6/0 across 52;
`omarchy-court-1798673152`/`-1798673241`/`-1798673328` 10/0 each;
`usability-court-1798673421` PASS; `lock-court-1798673434` 4/0;
`lua-adapter-court-1798673436` 7/0; `budget-1798673461` PASS;
`footprint-1798673511` `budget_verdict=yes`; all oom_kill=0. No budget
ceiling revision: authority 48,889/49,650 SLOC (`session/mod.rs` raw
6,872/6,920), deployment 67,914/69,000 SLOC, renderer 2,043/2,075, ready RSS
4,712/6,144 KiB (budget) / baseline 5,208/6,144 KiB (footprint), deps
64/70/125, `field_count=76`. See `docs/decisions.md` D228,
`docs/evidence.md` D228, `docs/contracts.md` §124 and
`docs/architecture-budget.md` D228.

## 15. D229 client damage retention and composition amplification

D229 closes the composition-amplification half of the §3 gap for the software
worker: client `wl_surface` damage is retained at commit, normalized/clipped and
bounded in the authority snapshot, propagated as bounded `IpcRect` lists on
`Present`/`PresentArena`/`Scene`/`SceneArena` (IPC v10), mapped into output
coordinates through placement/source/tile/clip bounds, and used as a safe hint
by the worker. Geometry/style/order/removal/first-frame/recovery cases fall back
to full old/new/order rectangles (full output for dim changes), and occlusion
skips occur only when a higher opaque layer covers the actual damage. Non-claims:
no incremental snapshot copy (the authority still copies the full sealed
snapshot before releasing SHM), no GPU/DRM damage path, `scale_rect_outward` is
pure/tested only (runtime placement is 1:1), and the output writer/nested
presenter still publish the complete frame (D230).

**Measured pixel traffic (`perf-baseline-1798674993`, software-headless
release, deterministic 40x30 fixture, 20x15 partial update at (5,4), border
2).** The worker `PresentedStats.composed_pixels` and the fixture pixel oracle
are used directly; values are absolute for this workload and duration 2,583 ms.

| Quantity | Measured |
|---|---:|
| Client damaged pixels / bytes | **300 px / 1,200 B** (20x15 of a 40x30 buffer) |
| Worker composed damage (`composed_pixels`) | **300 px / 1,200 B** |
| Composition amplification (composed / client damaged) | **1.00x** |
| Authority full sealed snapshot copied | **4,800 B** (40x30x4; unchanged) |
| Full output frame (320x240) pixel payload | **76,800 px / 307,200 B** |
| Output write per present (frame + 64 B header) | **307,264 B** (full-frame publication remains) |
| Full-frame / composed payload ratio | **256.00x** |
| Nested presenter payload | **NOT MEASURED** (not active in software-headless) |

For comparison, the D217 §7.5 baseline measured 4,800 B client payload and a
15,225 px / 60,900 B composed damage rectangle (145x105 tile+border) against
the same 76,800 px full frame: composition amplification dropped from 5.044x
full-frame ratio / 15,225 px over-damage to 1.00x for this partial update,
while full-frame publication remains explicitly open (D230). Oracle tests
(`src/backend/worker.rs`, `src/backend/software.rs`, `tests/integration.rs`)
verify byte-identical frames against fresh full composition across partial
updates, 320x240 layers, moves, occlusion skip, removal, order/fallback changes
and worker `Hello` recovery; copy and arena transports both assert 300 composed
pixels for the real-clients partial-update case.

**Validation and scope.** Full default suite `test-1798675224` 936 passed /
0 failed / 60 ignored across 68 blocks; `perf-baseline-1798674993` PASS;
`working-day-court-1798675343`/`-1798675389` 34/12/6/0 across 52;
`omarchy-court-1798675530`/`-1798675632`/`-1798676053` three 10/0 passes after
the known pre-existing D144 helper-connection transient failure
`omarchy-court-1798675421`; `usability-court-1798675726` PASS;
`lock-court-1798675740` 4/0; `lua-adapter-court-1798675745` 7/0;
`budget-1798675989` PASS after deliberate measured ~2% ceiling revisions;
`footprint-1798675986` `budget_verdict=yes`; all oom_kill=0. Measurements are
Pikes-only software-headless on a 320x240 output with a 40x30 SHM fixture; no
physical GPU/DRM/seat, nested-presenter, input-to-photon or paired Hyprland
differential claim is made. See `docs/decisions.md` D229,
`docs/evidence.md` D229, `docs/contracts.md` §125 and
`docs/architecture-budget.md` D229.

## 16. D230 damage-proportional output publication

D230 closes the publication-amplification half of the §3 gap for the software
headless output writer (and implements the analogous per-parent-buffer upload
model for the nested presenter). `FrameWriterState` tracks independent content
validity and pending damage history for both output slots. Each publication
unions the current frame's validated, frame-clipped damage into both slots,
writes only the pending accumulated damage rows into the inactive slot when
that slot is valid (a full write when it is invalid or pending covers the
frame), then publishes the checksummed header last; the active slot is never
modified. Missing/empty/invalid/out-of-frame damage falls back to a full
conservative write. First two publications, restarts (a new writer marks both
slots invalid), invalidation, full-compose/recovery `Hello` frames and
full-pending catch-up write full slots. Worker `Presented` completions (IPC
v11, 32-byte payload) now carry truthful actual output write bytes, pixel
bytes, partial/full write flags and valid-slot count, accumulated by the
authority status. The legacy stateless `write_frame` and full-frame publication
paths remain available; no incremental snapshot copy, GPU/DRM damage path or
nested runtime measurement is claimed.

**Measured publication traffic (`perf-baseline-1798677368`, software-headless
release, 320x240 output, deterministic 40x30 SHM fixture, 20x15 partial update
at (5,4), single measured steady publication after same-region warmup settling;
benchmark duration 2,842 ms, one measured partial publication, composition
amplification 1.00x).** Worker `PresentedStats` deltas are used directly; the
fixture pixel oracle confirms the byte-identical output file.

| Quantity | Pre-D230 full publication | D230 steady publication |
|---|---:|---:|
| Client damaged pixels / bytes | 300 px / 1,200 B | 300 px / 1,200 B |
| Worker composed damage | 300 px / 1,200 B | 300 px / 1,200 B |
| Composition amplification | 1.00x | **1.00x** |
| Output pixel payload bytes written | 307,200 B (76,800 px) | **1,200 B (300 px)** |
| Output write bytes incl. 64 B header | 307,264 B | **1,264 B** |
| Output partial / full writes for update | 0 / 1 | **1 / 0** |
| Output slots valid after update | 2 | **2** |
| Full-frame / steady write ratio | 1.00x | **243.09x** |
| Authority sealed snapshot copied | 4,800 B | 4,800 B (unchanged) |
| Nested presenter upload bytes | NOT MEASURED | **NOT MEASURED** (partial per-buffer upload implemented and unit-model tested; nested presenter is not active in the software-headless deployment baseline) |

> **Historical D230 snapshot column.** The authority snapshot row above
> records D230, before D239 (`snapshot: retain client snapshots incrementally
> with strict reader gating`); D239 (§23) subsequently measures 1,200 B (300 px)
> for the same steady update in the default copy transport.

First-frame/recovery full writes are confirmed by unit tests (first two
publications full; restarted/invalidated writer full again; 20x15 steady
partial writes exactly 1,200 B + 64 B header) and integration tests (copy and
arena transports: steady third publication writes exactly 1,264 B with one
partial and zero full writes; worker SIGKILL recovery writes Hello full to one
slot and the first post-recovery publish full to the other with zero partial
writes while restoring byte-exact pixels). Output unit tests also cover active/
inactive slot byte preservation, pending accumulation across queued frames and
arbitrary slots, multi-region merge/overflow, clipping/empty/full fallback,
partial-publication race hooks and a concurrent reader thread.

**Validation and scope.** `perf-baseline-1798677368` PASS; full default suite
`test-1798677489` **944 passed / 0 failed / 60 ignored across 67 blocks**;
`working-day-court-1798677723`/`-1798677762` 34/12/6/0 across 52;
`omarchy-court-1798677792`/`-1798677888`/`-1798677980` three 10/0;
`usability-court-1798678069` PASS; `lock-court-1798678082` 4/0;
`lua-adapter-court-1798678085` 7/0; `resolution-court-1798678105` 5/0;
`budget-1798678168` PASS and `footprint-1798677707` `budget_verdict=yes`; all
  oom_kill=0.
Measurements are Pikes-only software-headless on a 320x240 output with a 40x30
SHM fixture; no physical GPU/DRM/seat, accelerated-worker publication,
nested runtime, input-to-photon or paired Hyprland differential claim is made.
See `docs/decisions.md` D230, `docs/evidence.md` D230,
`docs/contracts.md` §126 and `docs/architecture-budget.md` D230.

## 17. D231 accelerated software-GL damage composition and publication

D231 extends damage proportionality and truthful output telemetry to the
feature-gated `accelerated-gl` Mesa surfaceless llvmpipe worker (a software-GL
contract experiment, not hardware). The persistent offscreen target composes
only the safe damage region, reads back only that region, and publishes through
`FrameWriterState::write_frame_damage` with per-slot history and the same
`PresentedStats` output counters as the software worker. The worker waits
explicitly and boundedly (2 s) on the EGL fence before readback/publication and
only authorizes publication for the completed render generation. The pinned
lab observes `EGL_KHR_fence_sync` non-native completion (`native=no`, zero
timeouts/failures); no hardware or async fence is claimed.

**Measured accelerated llvmpipe publication (`gl-seam-1798679360`, release
320x240, deterministic 160x120 SHM fixture, 20x15 partial region at (40,30),
warm-up then five steady partial updates).**

| Quantity | Full frame | Accelerated steady partial |
|---|---:|---:|
| Composed/readback pixels | 76,800 px | **300 px** |
| Output pixel payload bytes | 307,200 B | **1,200 B** |
| Output write bytes incl. 64 B header | 307,264 B | **1,264 B** |
| Partial / full writes per update | 0 / 1 | **1 / 0** |
| Slots valid after update | 2 | **2** |
| Full-frame / steady write ratio | 1.00x | **243.09x** |
| Warm-up slot catch-up write | — | 76,800 B (first layer-rect damage) |
| Recovery full slot writes | — | 2 full slots, then partial resumes |

Software `perf-baseline-1798679519` remains unchanged: client/composed
300/300 px / 1,200 B (amplification 1.00x), steady output write 1,264 B,
full/steady 243.09x, all oracles PASS. Oracle evidence: unit tests compare
partial GL against full GL/software composition across content updates, moves,
border/opacity, border-crossing regions, dim, occlusion, removals and recovery
(fractional opacity is matched byte-exactly against full GL because the
software integer oracle rounds one channel differently); integration tests
assert `read_frame` exactness on alternating slots and recovery over a real
client connection.

**Non-claims and blockers.** Measurements are nested software-GL llvmpipe only;
there is no hardware acceleration, DMA-BUF import/export, `linux-dmabuf`,
`linux-drm-syncobj-v1`, native fence, DRM/KMS scanout, physical output or R2/R3
claim. D25–D29 and D231 record the BLOCKED hardware/DMA-BUF blockers (no
export/native-fence extensions on llvmpipe, no `/dev/dri`/`/dev/udmabuf`/
`/dev/dma_heap`/syncobj/seat/DRM master; guest DRM evidence is synthetic QEMU
TCG only). See `docs/decisions.md` D231, `docs/evidence.md` D231 and
`docs/contracts.md` §127.

## 18. D232 bounded stock scrolling workspace layout

D232 adds no steady-state per-frame rendering/input path change: scrolling
layout is pure bounded authority state/geometry (at most `MAX_LAYERS` windows,
O(windows) deterministic column/target arithmetic) served through the existing
layout cache and status/state IPC. The measured budget gate
`budget-1798683030` PASS (oom_kill=0) reports ready RSS 5,336/6,144 KiB, idle
0 ns/0 context switches, unchanged dependency counts 64/70/125, and deployment
stripped 6,502,144/6,576,000 B; `footprint-1798683039` `budget_verdict=yes`
with baseline RSS 5,328/6,144 KiB, `prod_diagnose_bytes=1815`,
`field_count=76`. No new performance claim is made for scrolling geometry;
bench baseline/control-plane budgets remain governed by D230/D231 and were
not redefined here.

## 19. D233 bounded surface-bound idle inhibition

D233 adds no steady-state frame, render, input or publication path work. The
new inhibitor state is bounded (64 global / 16 per connection records, 16/4
managers) and reconciled once per event-loop iteration inside the existing
`sync_idle()` path only when a notification or inhibitor exists; while an
honored inhibitor suspends an inhibit-aware notification, its deadline is
excluded from `next_timeout()` and adds no timer or poll wakeup. The
incremental real-client test `idle_inhibit_active_notification_does_not_add_idle_wakeups`
measured ≤ 1 authority CPU tick over 400 ms with an inhibited long-timeout
notification. Fresh bounded lab `budget-1798683743` PASS (oom_kill=0) reports
ready RSS 4,944/6,144 KiB, idle **0 ns / 0 context switches**, unchanged
dependency counts 64/70/125, authority stripped 4,672,128/4,692,000 B and
deployment stripped 6,536,272/6,576,000 B; `footprint-1798683818`
`budget_verdict=yes` with baseline RSS 5,176/6,144 KiB,
`prod_diagnose_bytes=1815`, `field_count=76`. No performance claim beyond the
unchanged idle/budget gates and no paired Hyprland/desktop differential
measurement is made.

## 20. D234 bounded window-rule enforcement

D234 adds no steady-state per-frame render or publication work and no new
thread/timer/poll source. `no_follow_mouse` adds one authority flag check on
`follow_pointer_focus`; `no_dim` is a per-window accessor check in compositing
geometry; `idle_inhibit` reconciles bounded visible-window records inside the
existing once-per-loop `sync_idle()` only when WM/adapter rules or idle state
exist, and reuses D233's suspended-deadline logic so an inhibited notification
adds no poll wakeup; `keep_aspect_ratio` adds bounded deterministic integer
arithmetic only on floating resize requests; `no_screen_share` adds one flag
check on native capture; reload/re-evaluation is bounded by
`MAX_PENDING_EVALS=4` and only runs on explicit rules-changed signals. The
incremental real-client idle suppression test remains at ≤1 authority CPU
tick over 400 ms (D233) with no extra idle wakeups; no new performance claim
beyond the unchanged gates is made.

Fresh bounded lab `budget-1798688502` PASS (71 s, peak 1,258,438,656 B,
oom_kill=0) reports ready RSS **4,920/6,144 KiB**, idle **0 ns / 0 context
switches**, unchanged dependency counts 64/70/125, authority stripped
4,683,928/4,692,000 B, Lua adapter stripped 1,194,088/1,220,000 B and
deployment stripped 6,561,224/6,576,000 B; `footprint-1798688581`
`budget_verdict=yes` with baseline RSS 5,152/6,144 KiB,
`prod_diagnose_bytes=1815`, `field_count=76`. Deliberate measured budget
revisions are limited to the Lua shim line budget (2,201/2,250), Lua adapter
stripped binary (1,194,088/1,220,000 B) and its diagnostic unstripped
reference (6,705,840/6,850,000 B); all SLOC ceilings remain at D233 values and
pass. Bench/control-plane/interference budgets remain governed by the
existing gates and were not redefined; no paired Hyprland/desktop differential
or physical performance claim is made. See `docs/decisions.md` D234,
`docs/evidence.md` D234, `docs/contracts.md` §130 and
`docs/architecture-budget.md` D234.

## 21. D237 protected session launch environment and reuse-safe child lifecycle

D237 adds no steady-state per-frame render, path or publication work. The
protected launch identity is applied only when spawning a session child;
`session-identity` is one bounded control request at adapter startup; child
reaping remains the existing 50 ms nonblocking timer while children are live
(explicitly recorded residual idle-wakeup work). PGID shutdown adds one
bounded `/proc/<pgid>/stat` read per retained/active group at shutdown, not on
steady-state paths. Fresh bounded lab `budget-1798694044` PASS (69 s, peak
1,384,644,608 B, oom_kill=0) reports ready RSS **5,344/6,144 KiB**, idle **0
ns / 0 context switches**, unchanged dependency counts 64/70/125, authority
stripped 4,666,592/4,692,000 B (unstripped 39,259,648 diagnostic reference
39,600,000), Lua adapter stripped 1,194,088/1,220,000 B, Hyprland adapter
stripped 683,912/695,800 B and deployment stripped 6,544,592/6,576,000 B;
`footprint-1798694119` `budget_verdict=yes` with baseline RSS 5,244/6,144
KiB, `prod_diagnose_bytes=1815`, `field_count=76`. No budget ceilings were
revised: authority 51,984/52,250 SLOC, adapter Rust 12,878/12,950,
deployment 71,712/72,150. Bench/control-plane/interference budgets remain
governed by existing gates and were not redefined; no paired differential or
physical performance claim is made. See `docs/decisions.md` D237,
`docs/evidence.md` D237, `docs/contracts.md` §132 and
`docs/architecture-budget.md` D237.

## 22. D238 proportional full-resolution clients, layers, capture and real full-resolution court

D238 removes the historical 8 MiB/4096 client-surface limitation with
proportional classes: client dimension `MAX_SURFACE_DIM = MAX_OUTPUT_DIM =
8192`; per-client-surface envelope `MAX_SNAPSHOT_BYTES = 2 * 64 MiB = 128 MiB`;
default aggregate client budget `max(64 MiB, 4 * output_frame_bytes)` capped
at 256 MiB; independent output class (8192/64 MiB/192 MiB aggregate); arena
upper bound 448 MiB; capture derived from the output frame class
(`MAX_CAPTURE_DIM=8192`, `MAX_CAPTURE_PIXELS=16,777,216` = 64 MiB/4, file
50,331,712 B, working 117,440,576 B, pending metadata 201,326,592 B =
4 maximum payloads). No steady-state per-frame render, publication, input,
BIPC or adapter path work is added; the changes are admission bounds and
checked arithmetic only. No dependency, diagnose field (`field_count=76`),
stock Omarchy file or image change. The executable court is the same
`./lab/run resolution-court` (release, software-headless, sequential,
`resolution-court-1798695533`, baseline + full-resolution 9 measurements /
0 skipped, 1,246 ms + 3,892 ms, peak container memory 1,239,732,224 B,
oom_kill 0).

**Methods and labels.** Each D238 resolution starts a fresh release authority
+ software presentation worker + WM with a real GTK3 3.24.52 full-screen
fixture, real Qt6 6.12.1 full-screen fixture, real unmodified foot 1.29.0
made full-screen through a WM transition, a full-resolution `wlr-layer-shell`
background wallpaper surface, an overlapping overlay layer, full-size SHM
fixture windows, full-window authorized capture (PPM P6 with exact dimensions,
length, fnv1a64 hash and GTK/Qt drawn-pixel samples), maximize/fullscreen/
unfullscreen protocol transitions, lock/unlock and worker SIGKILL recovery
with a post-recovery commit over the same connection. App PSS is the sum of
`/proc/<pid>/smaps_rollup` Pss over the app process tree while full-screen;
steady authority/worker PSS is the maximum measured at each application and
four-surface stage; synthetic SHM fixtures are in-harness memfds rather than
separate app processes. cgroup `memory.peak` is monotonic for the container
lifetime and reported before/after plus at recovery. All claims are
Pikes-only software-headless: no physical GPU/DRM/seat, no Hyprland
differential, no Chromium/authorized browser layer, and actual Omarchy
wallpaper image assets remain environment-blocked (the wallpaper surface is a
full-resolution solid layer fixture).

| Output | Frame bytes | Client default budget bytes | Live 4 full surfaces B | Capture file / working / one-request metadata bytes | Capture pending budget bytes | App tree PSS KiB (GTK / Qt / foot) | Authority / worker PSS KiB | cgroup current before -> after B | Peak cgroup peak B | Recovery worker PSS KiB / cgroup peak B |
|---|---:|---:|---:|---|---:|---|---:|---|---:|---|
| 320x240 | 307,200 | 67,108,864 (64 MiB min) | 1,228,800 | 230,415 / 537,664 / 230,400 | 201,326,592 | 19,968 / 20,702 / 7,500 | 5,174 / 3,743 | 151,740,416 -> 163,106,816 | 793,649,152 | 2,527 / 793,649,152 |
| 2560x1440 (1440p) | 14,745,600 | 67,108,864 (64 MiB min) | 58,982,400 | 11,059,217 / 25,804,864 / 11,059,200 | 201,326,592 | 26,937 / 34,719 / 15,647 | 75,955 / 102,405 | 152,973,312 -> 434,245,632 | 793,649,152 | 44,755 / 793,649,152 |
| 3840x2160 (4K) | 33,177,600 | 132,710,400 (4 x frame) | 132,710,400 | 24,883,217 / 58,060,864 / 24,883,200 | 201,326,592 | 36,034 / 52,696 / 26,182 | 165,751 / 228,545 | 152,100,864 -> 783,265,792 | 793,649,152 | 98,929 / 793,649,152 |
| 5120x2880 (5K) | 58,982,400 | 235,929,600 (4 x frame) | 235,929,600 | 44,236,817 / 103,219,264 / 44,236,800 | 201,326,592 | 48,601 / 77,976 / 40,742 | 234,356 / 289,762 | 149,872,640 -> 1,142,525,952 | 1,239,732,224 | 174,534 / 952,700,928 |

**Observations and non-claims.** At each resolution four full-resolution
surfaces fit exactly at the live aggregate budget for 4K/5K (and below the
64 MiB minimum at 320x240/1440p) and a fifth is rejected before copy at
1440p/4K/5K; three full surfaces + a 16,384 B overlapping overlay surface are
simultaneously retained and exact live bytes are asserted. Full-window capture
now produces exact full-resolution PPMs at 1440p/4K/5K (24,883,217 B at 4K and
44,236,817 B at 5K) with the capture classes independent of retained
snapshots; the baseline 320x240 fixture court's 5K capture also succeeds
(5096x2856, 43,662,545 B). Worker/authority PSS scale with the retained
surfaces and worker output frame, app PSS scales with the full-screen toolkit
buffer, and cgroup current/peak show the combined live buffer cost with
oom_kill 0 and all processes reaped. No recovery-only full-frame copy is
added; capture remains request-scoped and dropped after delivery. Validation:
`test-1798695643` 982 passed/0 failed/61 ignored across 69 blocks;
`working-day-court` 36/11/6/0 twice; three consecutive omarchy 10/0 after two
pre-existing notifications-layer remap transients; usability/lock/lua-adapter
pass; `budget-1798695785` PASS with authority 51,993/52,250 SLOC;
`footprint-1798696430` `budget_verdict=yes`; all oom_kill=0. See
`docs/decisions.md` D238, `docs/evidence.md` D238 and `docs/contracts.md`
§133.

## 23. D239 damage-proportional retained snapshots

D239 closes the snapshot-retention half of the §3 gap in the default
**copy transport**. Ordinary client snapshots use an unsealed authority-owned
`SnapshotStorage::Mutable(File)`; a validated precise partial surface damage
commit rewrites only the damaged rows in place under a strict reader gate
(copy transport, not in-process, Running phase, `in_flight_len()==0`, no
pending callbacks/removes/scene/restore, no queued worker outbound, no
retired/quarantined worker, no pending capture/map/target, lock Unlocked,
surface mapped to the scene snapshot), reuses the `SnapshotId` and bumps layer
generation. Rejected commits discard the staged patch without mutating the
master. `IPC_VERSION` 12 adds bounded surface-local
`Message::Present.snapshot_damage`; the software worker copy-import path
reuses its owned pixel buffer and reads only those surface-local rows, with
full fallback on any mismatch. Mapped/Arena/output/internal/lock snapshots
and in-process/GL/guest/Scene/Hello imports remain full/immutable.

**Measured pixel traffic (`perf-baseline-1798699478`, release,
software-headless 320x240 output, deterministic 40x30 SHM fixture, 20x15
partial update at (5,4), steady same-region measurement after warmup).**

| Quantity | Pre-D239 (D230) | D239 steady |
|---|---:|---:|
| Client damaged pixels / bytes | 300 px / 1,200 B | 300 px / 1,200 B |
| Authority snapshot copied | 4,800 B (full 40x30) | **1,200 B (300 px)** |
| Snapshot copy reduction vs full surface | 1.00x | **4.00x** |
| Snapshot incremental / full copies | 0 / 1 | **1 / 0** |
| Initial full snapshot copy | 4,800 B | 4,800 B (unchanged fallback) |
| Worker composed damage | 300 px / 1,200 B | 300 px / 1,200 B |
| Composition amplification | 1.00x | **1.00x** |
| Output publication bytes incl. 64 B header | 1,264 B | **1,264 B** |
| Output partial / full writes, valid slots | 1 / 0, 2 | **1 / 0, 2** |
| Publication full-frame / steady ratio | 243.09x | **243.09x** |

Byte-exactness is verified by `tests/snapshot_incremental.rs` against an
immutable arena full-snapshot reference sequence across partial rects,
alternating buffers, ARGB↔XRGB, resize, full/empty damage, destroy/recreate,
in-flight/retired/quarantined-worker fallbacks, lock/unlock, pending capture
and worker SIGKILL recovery; `tests/perf_baseline.rs` asserts exactly 1,200 B.
Validation and budget: full suite `test-1798699349` 992/0/61 across 70 blocks;
`perf-baseline-1798699478` PASS; working-day, omarchy, usability, lock,
lua-adapter and resolution courts pass; authority **52,234/52,250 SLOC** held
firm and no ceiling raised; see `docs/decisions.md` D239, `docs/evidence.md`
D239 and `docs/contracts.md` §134. Non-claims: the reviewer-reported 1080p
~4.1 MB→2.2 KB result is unverified in the Pikes lab; no physical/GPU/DRM/
seat/Hyprland differential claim; mapped/arena/output/internal/lock remain
full; no DMA-BUF path; Compatibility Atlas unchanged.

## 24. D240 consumer IPC inventory and plain-query closure

D240 changes no rendering, snapshot, composition or publication path; it adds
consumer-level IPC request forms and an honest provenance-cited inventory in
the external compatibility adapter. No steady-state performance claim is made
from this increment. Measured deployment resource effect is neutral-to-smaller:
authority stripped 4,688,800 B unchanged, Hypr adapter 690,152 B (from 692,680
B after consolidation), deployment stripped 6,573,040 B (from 6,575,568 B),
ready RSS 5,700/6,144 KiB (budget), idle 0 ns / 0 context switches, deps
64/70/125. Validation artifacts: `budget-1798703057` PASS,
`footprint-1798703093` `budget_verdict=yes`, full suite `test-1798701587`
995/0/61, working-day 36/11/6/0, omarchy 10/0 x3. See `docs/decisions.md`
D240, `docs/evidence.md` D240 and `docs/contracts.md` §135.

## 25. D241 relative floating move/resize closure

D241 changes only external adapter dispatch parsing/translation; no render,
composition, snapshot or publication path changes. No steady-state performance
claim is made. Measured footprint: authority stripped 4,688,800 B unchanged;
Hypr adapter 690,224/695,800 B; deployment 6,573,112/6,576,000 B; adapter Rust
13,103/13,200 SLOC; deployment 72,239/72,400; ready RSS 5,528/6,144 KiB; idle
0 ns/0 context switches. Validation: `budget-1798703723` PASS,
`footprint-1798703741` `budget_verdict=yes`, full suite 995/0/61, working-day
36/11/6/0, omarchy 10/0. See `docs/decisions.md` D241, `docs/evidence.md`
D241 and `docs/contracts.md` §136.

## 26. D243 event-driven Lua adapter wakeup and eval env

D243 removes the Lua adapter's 50 ms idle poll cap in favour of a nonblocking
self-pipe notify pair polled alongside the authority socket, watch stream and
eval descriptors; runtime stdout and stdin control wakeups are delivered
immediately and `IDLE_POLL_CAP` is only a 60 s safety ceiling, while busy wait,
watch long-poll, timers, callback retries and eval deadlines are unchanged.
Idle evidence: `lua-adapter-court-1798731477` reports `open_ms=2
idle_wall_ms=1000 adapter_group_cpu_ns=0 adapter_group_ctxt_switches=0`, and
budget reports authority idle 0 ns / 0 context switches. The bounded eval
`hl.env` path changes no rendering, composition, snapshot or publication path;
no performance or differential claim is made. Footprint: authority stripped
4,688,800 B unchanged; Lua adapter 1,201,336 B; Hypr adapter 693,176 B;
deployment 6,583,312 B; adapter Rust 13,280/13,450 SLOC; deployment
72,416/72,600 SLOC; ready RSS 6,452/6,656 KiB (budget) / 6,260/6,656 KiB
(footprint) with the RSS delta confined to file-backed mapping residency on the
unchanged authority binary (Pss_Anon 440 KiB). Validation:
`budget-1798731796` PASS, `footprint-1798731812` `budget_verdict=yes`, full
suite `test-1798731407` 996/0/61, working-day 36/11/6/0, omarchy 10/0. See
`docs/decisions.md` D243, `docs/evidence.md` D243 and `docs/contracts.md` §138.

## 27. D244 per-snapshot reader gating (truthful counters only)

D244 removes the global `in_flight_len() == 0` / `pending_callbacks() == 0`
gate from the copy-transport authority snapshot master and replaces it with
per-`SnapshotId` reader checks over in-flight/scene/restoration/queued-message
and accounted pending-callback references; non-reader safety gates remain
unchanged. The focused two-window test
(`tests/snapshot_incremental.rs::unrelated_in_flight_present_allows_incremental_other_surface`)
proves with a paused after-import in-flight Present on surface A that surface
B's 4x4 partial commit reuses its SnapshotId, `snapshot_incremental_updates`
increments by 1, `snapshot_full_copies` does not change, `snapshot_bytes_copied`
increases by exactly **64 B** (damage pixels x 4), and the combined output is
byte-exact; same-surface active readers still force a **4,800 B** full copy and
new SnapshotId, then post-ack incremental resume (400 B).

No new timing or 1080p claim is made: `perf-baseline-1798733518` (release,
software-headless 320x240, 40x30 fixture, 20x15 partial) reconfirms the existing
single-window steady counters unchanged (client 300 px/1,200 B -> authority
snapshot 1,200 B, `snapshot_incremental_updates=1`, `snapshot_full_copies=0`,
composed 1,200 B, output publication 1,264 B, full/steady 243.09x, duration
2,793 ms). The reviewer-reported 1080p result remains unverified. Validation:
full `test-1798733225` 998/0/61, focused `shell-1798733215` 11/0, working-day
36/11/6/0, omarchy 10/0, lua-adapter 7/0, lock 4/0, resolution 2/0,
`budget-1798733100` PASS, `footprint-1798733174` `budget_verdict=yes`. Budget:
authority SLOC 52,249/52,250 firm; authority stripped 4,692,320/4,700,000 B
(narrow binary revision from 4,692,000 B); deployment stripped 6,586,832/
6,650,000 B; ready RSS 5,848/6,656 KiB (budget). Renderer full-window
acquisition/copy-on-write, physical GPU and differential parity remain open;
see `docs/decisions.md` D244, `docs/evidence.md` D244 and `docs/contracts.md`
§139.

## 28. D245 bounded tiled pointer interaction and canonical outer geometry

D245 is an observable-compatibility and geometry-consistency increment, not a
performance claim. Pointer drag/reorder and pointer split resize reuse the
existing authority pointer interaction and WM transaction path: tiled drag
motion is O(1) state until release, where one bounded displayed-window scan
selects the drop target and one existing `swap_placed_in` transaction applies
it; tiled resize applies one incremental bounded `ResizeWindow` ratio update
per accepted motion through the existing layout intent/cache path; hit testing
and drop targets share the single `outer_rect_from_content` helper (no extra
full-frame copy, no renderer or worker change, no new thread/polling loop).
Fresh bounded-lab validation: `test-1798734613` 1001/0/61 across 70 blocks,
`working-day-court-1798734473` 36/11/6/0, `usability-court-1798734265` PASS,
`omarchy-court-1798734281` 10/0, `lock-court-1798734277` 4/0,
`budget-1798734594` PASS and `footprint-1798734059` `budget_verdict=yes`
(authority 52,320/52,400 SLOC after one deliberate measured revision;
deployment 72,502/72,600 SLOC; authority stripped 4,699,000/4,700,000 B;
ready RSS 5,860/6,656 KiB budget, baseline 5,808/6,656 KiB footprint; idle
0 ns / 0 context switches; deps 64/70/125). No throughput, to-photon latency,
differential parity or GPU/physical claim is made; paired Hyprland comparison
remains open. See `docs/decisions.md` D245, `docs/evidence.md` D245 and
`docs/contracts.md` §140.
