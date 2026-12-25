# Evidence ledger (M0)

Machine-readable per-run artifacts are generated locally under
`/mnt/1tb_kingston/pikes/lab/artifacts/<name>-<epoch>/` (`console.log`,
`metrics.txt`, `container-metrics.txt`) and are gitignored. This file records
the commands actually run and their observed results. Statuses:
`PASS` / `FAIL` / `SKIP (reason)` / `NOT RUN`.

## Record header

- **Code state:** M0 implementation through `460f824` plus the follow-up batch
  that added the seeded pure-reducer property test, `lab/budget.awk` /
  `lab/reserve_selftest.sh`, and the `reserve-selftest` command. The `faults`,
  `bench` and `oom-court` rows were captured immediately before that batch
  (same production code; the follow-up changed only the pure-core test file
  and extracted the launcher budget formula). `fmt`/`clippy`/`test`/`doctor`/
  `reserve-selftest` IDs are from the final working tree.
- **Toolchain:** `rustc 1.100.1 (20ddd0171 2026-11-25)`, `cargo 1.100.1
  (3acc79c0c 2026-11-05)` (Arch `rust 1:1.100.1-2`), clippy/rustfmt present,
  no Python, no Node.
- **Image:** `pikes-lab-omarchy:4.6.3-arch2026-12-20`, id
  `sha256:4326102d33bd93cff3452c8692d4c0e15bc91d7b9e279d308b6406fe220fbf9f`,
  base `archlinux@sha256:ff915a70e9b20e35d4bd0b596df4d5955ad252c3df03b9fcc8f71890ea5ae334`,
  Arch snapshot `2026/12/20`, package manifest sha256
  `7bd97da8792c34ad666a76e0097cbcc2e89fdf8a5d33a9efe6e94d2f12f68c4c`.
- **Upstream refs:** Omarchy `v4.6.3` commit
  `470ba00c2fc246eaa5903863d9a81c48225687e1` (sparse fixture at
  `/usr/share/omarchy`); Smithay `0.7.1`; wayland-server/client `0.31.14`;
  wayland-protocols `0.32.8`; wayland-backend `0.3.17`. See
  `docs/upstreams.md`.
- **Target/backend:** bounded headless lab container; software SHM worker,
  file-backed 320×240 headless output. No GPU/DRM/VKMS/seat/lock.
- **Environment topology:** Docker 29.1.5 on Linux with cgroup v2; effective
  container limits verified by `doctor` as 4 GiB RAM (`memory.max=4294967296`),
  zero swap (`memory.swap.max=0`), 2 CPUs (`cpu.max=200000 100000`), 256 PIDs,
  user 1000:1000, `no-new-privileges=1`, `seccomp=2`, effective caps `0`,
  `--network=none` (no non-lo interfaces, no routes), host display/session
  environment unset, private `XDG_RUNTIME_DIR=/lab/run`.

## Commands and results (final batch)

Run order: `fmt`, `clippy`, `test`, `faults`, `bench`, `oom-court`, `omarchy`
(plus `doctor` immediately before the batch).

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run doctor` | **PASS** | Host total 125.47 GiB, available 17.50 GiB, parent max/avail `-1`; usable 17.50 GiB, headroom 5.25 GiB, requested/ceiling 4.00 GiB, cpus 2, pids 256; state_free 8819 MiB, docker_root_free 24026 MiB. All 24 checks PASS: uid/gid 1000, memory.max=4294967296, swap=0, cpu.max=`200000 100000`, pids=256, noprivs=1, seccomp=2, caps 0, host Wayland/DISPLAY/DBus unset, no host paths in env, no network, state writable, image id matches lock, rustc 1.100.1, Omarchy v4.6.3 fixture + lock commit, no python package in image. (Re-run after `budget.awk` extraction: same PASS verdict.) | `lab/artifacts/doctor-1798174789` (earlier `doctor-1798174566`) |
| `./lab/run reserve-selftest` | **PASS** | 22 mocked small-host assertions inside the bounded container: 8 GiB/6 GiB host → ceiling 2 GiB; ignored cgroup `max`; tiny 2 GiB/1 GiB host → ceiling 0 (launcher floor refuses); parent/child cgroup limits → ceiling 3 GiB; 5 GiB parent limit → exactly 1 GiB floor; `1536m` request honored below cap. Exit 0. | `lab/artifacts/reserve-selftest-1798174789` |
| `./lab/run fmt` | **PASS** | `cargo fmt --all -- --check`, exit 0. | `lab/artifacts/fmt-1798174839` |
| `./lab/run clippy` | **PASS** | `cargo clippy --locked --offline --all-targets -- -D warnings`, exit 0. | `lab/artifacts/clippy-1798174839` |
| `./lab/run test` | **PASS** | 31 tests passed, 0 failed: 16 lib unit tests (seeded pure-reducer property test: 32 seeds × 400 events; bounded deterministic IPC decoder fuzz ≤20,000 iterations/250 ms over mutated corpus + random bytes), 6 `integration`, 7 `hostile` (including xdg `defunct_role_object` early-destroy and explicit unsupported-popup rejection), 1 `faults`, 1 `bench` (debug). Exit 0, peak RSS 316,125,184 bytes, oom_kill=0, 16 s. Note: `cargo test` runs the bench test in debug too (~12.4 s). | `lab/artifacts/test-1798175457` |
| `./lab/run faults` | **PASS** | 101 seeded recoveries (seed `0x50696b6573210001`, 63 iterations) in 0.91 s. Kinds: `arm_replace` 38, `before_ready_pause` 14, `idle_kill` 11, `recv_pause` 11, `after_import_pause` 10, `after_completion_pause` 10, `before_completion_pause` 7. Every recovery: accepted_connections=1, active id unchanged, exact frame pixels + header epoch/PID, callback once, no stale/duplicate, in_flight/pending_callbacks=0, snapshots ≤ 1, retired_workers=0. Post-warmup (58 samples): authority FD min=max=12; VmRSS min=max=base=final=4704 KiB, delta 0. See below for timing split. | `lab/artifacts/faults-1798174710` |
| `./lab/run bench` | **PASS (measurement executed); split CPU budget FAIL** | Release, 5000 frames after 200 warmup, 1×160×120 XRGB over 320×240 headless. Mono: latency p50/p95/p99 = 34.2/47.1/52.9 µs (max 85.9, mean 35.4); CPU 35.34 µs/frame. Split: latency p50/p95/p99 = 73.0/80.5/89.7 µs (max 120.6, mean 74.5); CPU 81.86 µs/frame (17.86 bench/client-side + 64.00 authority+worker; child 32 ticks at 10 ms resolution) → **2.32×, +131.7%** vs mono. Per frame: 1 authority→worker `Present` (+1 `Presented` reply by protocol), 1 fd passed, 1 snapshot created, 76,800 snapshot bytes copied, 307,248 output bytes written. Memory: idle authority 3260 KiB / worker 2864 KiB; end 3440 / 3252 KiB; end authority FDs 12, worker FDs 5, worker threads 1. Earlier 5000-frame run observed +145.3% (2.45×); provisional 5% split CPU target is **not met** on this SHM software path. | `lab/artifacts/bench-1798174711` (earlier `bench-1798174501`) |
| `./lab/run oom-court` | **PASS** | Disposable container 64 MiB RAM, 64 MiB memory+swap, 1 CPU, 64 PIDs (below verified budget): probe `awk` allocation loop killed; console `oom-probe-start`, `oom-probe-exit=137`; `exit_status=137`, `timed_out=no`, `memory.peak=67108864`, `memory.events` `oom_kill=1`, `docker_oom_killed=true`, survived=0. Classified as OOM kill; no retry. | `lab/artifacts/oom-court-1798174712` |
| `./lab/run omarchy` | **SKIP** (exit 3) | No pinned Omarchy shell fixture court at M0; sparse fixture lacks full shell/assets and upstream tests require Python/Node (not in image). Gate G4 remains open. | n/a |

Notes on the `lab: FAIL: container OOM-killed` line printed by the shared
wait helper during `oom-court`: that line is the generic non-zero-exit
diagnostic for the offending probe container (expected here); the court's own
classification line is `oom-court: PASS`.

## Fault-court timing (latest run, seed `0x50696b6573210001`)

`detect_us` is the authority-reported delay from an outstanding submission/start
to failure detection; for planted barriers it includes the deliberate hold
before the test sends SIGKILL (about 2 ms), and for idle/after-completion kills
there is no outstanding submission so it reports 0. `recover_running_us` is
authority detection → phase `Running`. `kill_to_verified_ms` is outer wall time
from SIGKILL to the verified restored output frame (2 ms polling granularity).

| Kind | n | detect_us p50 | recover_running_us p50 | kill_to_verified_ms p50 / max |
|---|---|---|---|---|
| `idle_kill` | 11 | 0 | 1010 | 2 / 2 |
| `arm_replace` | 38 | 0 | 1019 | 2 / 2 |
| `recv_pause` | 11 | 111 | 970 | 2 / 2 |
| `after_import_pause` | 10 | 110 | 969 | 2 / 3 |
| `before_completion_pause` | 7 | 2196 | 1017 | 2 / 2 |
| `after_completion_pause` | 10 | 0 | 1009 | 2 / 2 |
| `before_ready_pause` | 14 | 2043 | 26109 | 27 / 27 |
| **ALL** | **101** | **0** | **1022** | **2 / 27** |

`before_ready_pause` is two consecutive failures (old worker killed, then the
paused replacement killed before `Ready`), so the replacement waits the
second-attempt backoff (25 ms) — the ~26 ms `recover_running_us` is expected
policy, not detection delay. Recovery wall time for that class is 27 ms.

## What is proven (bounded to the tested contract)

1. **Connection preservation + visual restoration (R1, SHM software, headless
   only):** one persistent real Wayland client connection survives worker
   SIGKILL at running/idle and at recv, after-import, before-completion,
   after-completion and startup barriers. After buffer release and uncommitted
   client overwrite, restored output shows the last committed frame from the
   authority's sealed snapshot, with exact header epoch and current worker PID,
   then a distinct new frame over the same connection. Accepted connection
   count remains 1 and the active connection id is unchanged across 101
   seeded recoveries.
2. **Legal resource and completion lifecycle:** one callback per commit (not
   duplicated by restore or duplicate completion); one release per commit;
   stale-epoch and unknown-sequence completions rejected and never retire
   current resources; superseded stalled worker's late completion rejected;
   snapshots released only when unreferenced by scene and in-flight uses;
   surface destroy during recovery retires the scene/snapshot and a new
   surface works over the same connection; client commit while the worker is
   unavailable is accepted into scene state and restored.
3. **Bounded supervision:** committed crash loop stops after 4 restart
   attempts / 5 consecutive failures in `Degraded` with `worker_pid=0` and no
   further spawns; a slow/stalled worker is retired with bounded grace and
   reaped; backoff is deterministic (`0,0,25,50,100,200 ms`).
4. **Hostile-input containment:** oversized dimension, 64 MiB over-budget
   buffer (rejected before copying; `snapshot_bytes_copied` and
   `snapshots_created` unchanged), truncated SHM pool SIGBUS, bad stride and
   unsupported SHM format are contained; a second client keeps its connection
   id and continues committing/displaying.
5. **Lab isolation and containment:** effective cgroup limits, no network,
   no host display/session env, no Python, pinned image/Omarchy/Rust; a tiny
   64 MiB container OOM kill is classified from cgroup + Docker evidence
   without touching the host.
6. **Baseline measurement:** split pipeline vs in-process same-backend control
   with absolute latency/CPU, IPC/FD/snapshot copy counts, memory and FD
   counts recorded (and the 5% CPU budget reported as FAIL for the SHM path).

## Known losses, gaps and unverified behavior

- **Split overhead (FAIL vs provisional 5% CPU target):** +131.7% to +145.3%
  CPU per frame on the SHM software path, dominated by the required per-frame
  snapshot copy (76,800 bytes, volatile byte loop), memfd seal/import, fd
  pass and IPC round trip; the split path also includes the real Wayland
  client protocol/harness in the bench. No accelerated path exists yet to
  demonstrate the no-extra-copy healthy-path invariant.
- **Global memory budget:** per-snapshot cap (8 MiB) and per-counter limits
  exist, but there is no single global snapshot-byte budget; SHM snapshot
  copying is synchronous in Wayland dispatch. A burst within limits can still
  stall protocol service; measure before expanding protocol scope.
- **No IPC ring:** the 4 MiB / 256-message ring budget is not implemented as a
  ring; queues are bounded by in-flight/callback counters and synchronous
  per-event sends.
- **Fault instrumentation:** fault points are compiled into the worker binary
  and are inert unless armed via the private `ctl.sock`. The
  `before_completion_stale_exit` integration test keeps a stalled old worker
  alive until the retire grace to exercise stale completion rejection; the
  output header epoch oracle prevents accepting its frame.
- **Not implemented:** GPU/DRM/KMS/VKMS, DMA-BUF/fences/direct scanout,
  presentation-time, fractional scale, multi-output/hotplug, seat/input,
  popups/subsurfaces semantics, layer-shell, ext-session-lock, idle, portals,
  capture, Xwayland, IME/accessibility, Quickshell/Hyprland integration,
  diagnostic/model process.
- **Sparse Omarchy fixture:** `/usr/share/omarchy` lacks root `AGENTS.md`,
  install scripts, non-`colors.toml` themes, `bin/omasnap`; upstream tests use
  Python/Node and were **NOT RUN** (`./lab/run omarchy` SKIP, G4 open).
- **Measurement uncertainty:** bench is a single-headless-machine run per
  invocation (two 5000-frame release runs reported as a range); worker/authority
  CPU uses 10 ms `/proc` ticks over 5000 frames (32–33 ticks, ~±3%);
  fault-court `kill_to_verified_ms` has 2 ms polling granularity; `detect_us`
  includes barrier hold for planted faults. No randomized/interleaved multi-run
  campaign yet.
- **Host-reserve policy:** `doctor` verifies the current host and refuses if
  unverifiable; the budget formula is now exercised with mocked small-host
  readings by `./lab/run reserve-selftest` inside the bounded container. This
  covers the arithmetic/refusal logic, not Docker cgroup enforcement on an
  untested host class (verify with `doctor` there).
- **Miri:** **NOT RUN** (no Miri component in the pinned image; pure reducer is
  `deny(unsafe_code)` but Miri coverage of eligible pure code is not claimed).
- **Fuzzing:** a deterministic bounded decoder fuzz loop is part of the unit
  tests (≤20,000 iterations / 250 ms, corpus mutations + random bytes, no
  panics, accepted frames re-encode/decode identically). External
  coverage-guided fuzzing (cargo-fuzz/libFuzzer, corpus artifacts, RSS/time
  harness) is **NOT RUN** and remains future work.
- **Physical/hardware court:** **NOT RUN / NOT IMPLEMENTED** (no DRM/seat/lock
  code; no VM/VKMS profile executed; no physical presentation or GPU reset
  evidence; no hardware acceptance).
- **Unsupported-global caveat:** `CompositorState::new` creates a
  `wl_subcompositor` global; synchronized subsurface semantics are not tested
  and are outside the M0 contract (recorded in `docs/contracts.md` §2).
- **Passing 101 seeded recoveries is not proof of all interleavings.**
- **Protocol-error correction:** an earlier direct xdg-shell stub posted
  `xdg_wm_base.Role` for both early `xdg_surface` destruction and unsupported
  popups. It now posts `xdg_surface.defunct_role_object` (on the xdg_surface)
  for destroy-before-role and `xdg_wm_base.invalid_surface_state` for the
  explicit M0 popup refusal; both are verified to disconnect only the
  offending connection in `tests/hostile.rs`.
- **Miri/fuzz:** still NOT RUN as noted above.

## Record template for future runs

Future evidence rows should keep the compact record shape:

```text
commit / dirty state / toolchain / image digest / upstream refs
target / backend / hardware+driver / enabled features / workload / seed
effective limits / memory.peak / OOM counter delta / timings / exit status
suite & case IDs / PASS / FAIL / SKIP / NOT RUN
raw artifact paths / first failure / known losses / unsupported behaviors
```

Done in the follow-up batches: mocked host-reserve selftest, seeded pure
reducer property test, bounded IPC decoder fuzz, xdg protocol-error fix and
Smithay DRM/exporter seam audit (`docs/smithay-seam.md`). Next smallest tasks:
external coverage-guided fuzz harness with corpus artifacts and RSS caps,
then M1 (seats/input + larger xdg-shell semantics) only with matching
executable courts.
