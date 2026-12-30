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
