# Evidence ledger (M0 + post-review fixes)

Machine-readable per-run artifacts are generated locally under
`/mnt/1tb_kingston/pikes/lab/artifacts/<name>-<epoch>/` (`console.log`,
`metrics.txt`, `container-metrics.txt`) and are gitignored. This file records
the commands actually run and their observed results. Statuses:
`PASS` / `FAIL` / `SKIP (reason)` / `NOT RUN`.

## Record header

- **Code state:** M0 through `460f824`; post-review batch adds: README banner
  (`df008b9`), double-buffered checksummed headless output publication
  (`368c3c4`), aggregate snapshot-memory budget (`10a146e`), and the
  benchmark-only in-process presenter / equivalent monolithic Wayland
  benchmark (in the final working tree represented below).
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
  `docs/upstreams.md` and `docs/smithay-seam.md`.
- **Target/backend:** bounded headless lab container; software SHM worker or
  benchmark-only in-process presenter; double-buffered file-backed 320×240
  headless output. No GPU/DRM/VKMS/seat/lock.
- **Environment topology:** Docker 29.1.5 on Linux with cgroup v2; effective
  container limits verified by `doctor` as 4 GiB RAM (`memory.max=4294967296`),
  zero swap (`memory.swap.max=0`), 2 CPUs (`cpu.max=200000 100000`), 256 PIDs,
  user 1000:1000, `no-new-privileges=1`, `seccomp=2`, effective caps `0`,
  `--network=none` (no non-lo interfaces, no routes), host display/session
  environment unset, private `XDG_RUNTIME_DIR=/lab/run`.

## Commands and results (final batch)

Run order: `doctor`, `fmt`, `clippy`, `test`, `faults`, `bench`,
`reserve-selftest`, `oom-court`, `omarchy`.

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run doctor` | **PASS** | Host total 125.47 GiB, available 17.50 GiB, parent max/avail `-1`; usable 17.50 GiB, headroom 5.25 GiB, requested/ceiling 4.00 GiB, cpus 2, pids 256; state_free 8819 MiB, docker_root_free 24026 MiB. All 24 checks PASS (uid/gid 1000, memory.max=4294967296, swap=0, cpu.max=`200000 100000`, pids=256, noprivs=1, seccomp=2, caps 0, host Wayland/DISPLAY/DBus unset, no host paths in env, no network, state writable, image/Omarchy pins, rustc, no python package). | `lab/artifacts/doctor-1798176685` |
| `./lab/run fmt` | **PASS** | `cargo fmt --all -- --check`, exit 0. | `lab/artifacts/fmt-1798176686` |
| `./lab/run clippy` | **PASS** | `cargo clippy --locked --offline --all-targets -- -D warnings`, exit 0. | `lab/artifacts/clippy-1798176686` |
| `./lab/run test` | **PASS** | 36 tests passed, 0 failed: 20 lib unit tests (incl. 5 output tests: deterministic write/read torn-frame regressions, checksum/slot/geometry rejection; seeded pure-reducer property test 32×400; bounded IPC decoder fuzz ≤20,000 iters/250 ms), 6 `integration`, 8 `hostile` (incl. aggregate snapshot budget admission), 1 `faults`, 1 `bench` in debug. Exit 0, peak RSS 150,233,088 bytes, oom_kill=0, 22 s (bench debug 20.3 s). | `lab/artifacts/test-1798176686` |
| `./lab/run faults` | **PASS** | 101 seeded recoveries (seed `0x50696b6573210001`, 63 iterations) in 0.90 s. Kinds: `arm_replace` 38, `before_ready_pause` 14, `idle_kill` 11, `recv_pause` 11, `after_import_pause` 10, `after_completion_pause` 10, `before_completion_pause` 7. Every recovery: accepted_connections=1, active id unchanged, exact frame pixels + header epoch/PID, callback once, no stale/duplicate, in_flight/pending_callbacks=0, snapshots ≤ 1, retired_workers=0. Post-warmup (58 samples): authority FD min=max=12; VmRSS min=4684 max=4688 base=4684 final=4688 KiB (delta +4 KiB). Timings: ALL detect_us p50=0 p95=2180 p99=2219 max=2232; recover_running_us p50=997 p95=26093 p99=26140 max=26161; kill_to_verified_ms p50=2 p95=27 p99=27 max=27. Per class: `before_ready_pause` detect p50=2054 µs, recover_running p50=26075 µs (second-attempt backoff after two consecutive failures), kill_to_verified p50=27 ms; other classes kill_to_verified p50=2 ms. | `lab/artifacts/faults-1798176708` |
| `./lab/run bench` | **PASS (measurement executed); split CPU budget FAIL vs equivalent Wayland monolithic baseline** | Release, 5000 frames after 200 warmup, 1×160×120 XRGB over 320×240 headless. **direct** (no Wayland/snapshot): latency p50/p95/p99 = 34.6/36.6/41.9 µs, CPU 35.01 µs/frame. **wayland_monolithic** (real client + same authority/protocol/snapshot/callback/composition/output, benchmark-only in-process presenter with memory snapshots, no worker/memfd/IPC): latency p50/p95/p99 = 61.3/66.0/77.1 µs; CPU 62.97 µs/frame (14.97 client + 48.00 server; 24 ticks @10 ms); 0 IPC/0 fds, 1 snapshot copy (76,800 B)/frame; RSS idle server 3208 KiB → end 3976 KiB; server FDs 10. **wayland_split** (real client + authority + worker, sealed memfd, fd pass, IPC): latency p50/p95/p99 = 76.9/85.7/107.1 µs; CPU 85.74 µs/frame (17.74 client + 68.00 authority+worker; 34 ticks); 1 authority `Present` + 1 `Presented` reply, 1 fd passed, 1 snapshot copy/frame; RSS idle authority 3260 / worker 3040 KiB → end 3496 / 3428 KiB; FDs authority 12 / worker 5, worker threads 1. **split vs equivalent Wayland monolithic: 1.36×, +36.2% CPU** (earlier run: 1.33×, +33.5%, 84.19 vs 63.09 µs). Provisional 5% split CPU target **not met** on this software SHM path. | `lab/artifacts/bench-1798176709` (earlier `bench-1798176660`) |
| `./lab/run reserve-selftest` | **PASS** | 22 mocked small-host assertions inside the bounded container: 8 GiB/6 GiB host → ceiling 2 GiB; ignored cgroup `max`; tiny 2 GiB/1 GiB host → ceiling 0 (launcher floor refuses); parent/child cgroup limits → ceiling 3 GiB; 5 GiB parent limit → exactly 1 GiB floor; `1536m` request honored below cap. | `lab/artifacts/reserve-selftest-1798176711` |
| `./lab/run oom-court` | **PASS** | Disposable container 64 MiB RAM / 64 MiB memory+swap / 1 CPU / 64 PIDs: probe killed; console `oom-probe-start`, `oom-probe-exit=137`; exit_status=137, timed_out=no, memory.peak=67108864, memory.events oom_kill=1, docker_oom_killed=true, survived=0. Classified OOM kill; no retry. | `lab/artifacts/oom-court-1798176711` |
| `./lab/run omarchy` | **SKIP** (exit 3) | No pinned Omarchy shell fixture court; sparse fixture lacks full shell/assets and upstream tests require Python/Node. Gate G4 remains open. | n/a |

The shared wait helper prints `lab: FAIL: container OOM-killed` for the
non-zero probe container in `oom-court`; the court's classification line is
`oom-court: PASS`.

## What the post-review fixes prove

1. **P0 headless publication race fixed** (`src/output.rs`): version 2 layout
   is a 64-byte checksummed header plus two pixel slots. The writer writes the
   inactive slot before publishing the header; readers validate checksum,
   copy the referenced slot, re-read, and accept only identical valid headers.
   Deterministic hook tests force (a) writer pause after pixel write before
   header publish — reader still sees the whole previous frame; (b) writer
   publish after reader copied the old slot — reader retries and returns the
   new whole frame; (c) checksum corruption and out-of-range slot rejected;
   (d) geometry/pixel-length/reserved `seq=0` writes rejected. Existing
   integration/fault/hostile pixel oracles still pass on the new format.
2. **P1 aggregate snapshot-memory budget** (`src/session/mod.rs`): default
   64 MiB live snapshot budget (configurable `--snapshot-budget-bytes`,
   reported in status). Checked **before** pixel copy/allocation:
   `live_snapshot_bytes + new_snapshot_bytes <= budget` (conservative; no
   credit for a snapshot the same commit may later release). Test
   `aggregate_snapshot_budget_enforced_before_copy` (budget 160,000 B): first
   two 76,800 B clients accepted (live 153,600), third rejected with
   `snapshots_created`/`snapshot_bytes_copied` unchanged, previous output
   preserved, connection kept; disconnect frees budget; replacement commit
   accepted and old snapshot released (live back to 76,800).
3. **P1 equivalent monolithic Wayland benchmark** (`tests/bench.rs`,
   benchmark-only `--bench-in-process-presenter`): compares a real client +
   same authority/protocol/snapshot/compose/output path with in-process
   memory snapshots against the split authority+worker path. Split overhead
   measured +33.5% to +36.2% CPU (see table), replacing the earlier mismatched
   comparison (+131.7% to +145.3% vs a no-protocol direct loop). The
   in-process mode is explicitly a benchmark control, not a supported
   session/recovery path.

## Previously proven contracts retained (bounded lab only)

- R1 SHM software worker recovery on single headless output: one real client
  connection survives worker SIGKILL at running/idle/startup/recv/after-import/
  before-completion/after-completion boundaries; restored pixels come from
  authority sealed snapshots after released/overwritten client buffers;
  callbacks/releases legal; stale/duplicate completions rejected; new frames
  continue over the same connection.
- Hostile SHM inputs contained: oversized dimension, 64 MiB per-snapshot
  over-budget buffer rejected without copy, truncated pool SIGBUS, malformed
  stride, unsupported format, xdg role errors (`defunct_role_object` for early
  destroy, explicit `invalid_surface_state` popup refusal); good client keeps
  its connection id; commit while worker unavailable restored; surface destroy
  during recovery retires snapshot and recreated surface works on same
  connection.
- Bounded supervision: crash loop stops after 4 restart attempts / 5
  consecutive failures in `Degraded` with no further spawns; stale stalled
  worker retired within grace and reaped; deterministic backoff.
- Lab isolation: verified cgroup limits, no network/host display, no Python,
  pinned image/Omarchy/toolchain; tiny 64 MiB OOM court classifies the kill
  from cgroup + Docker evidence without touching the host; mocked reserve
  policy selftest passes in-container.

## Known losses, gaps and unverified behavior

- **Split overhead (FAIL vs provisional 5% CPU target):** +33.5% to +36.2%
  CPU per frame vs the equivalent monolithic Wayland baseline, from memfd
  creation/write/seal, fd pass, worker process import/read and IPC round trip.
  Both Wayland paths already include the required 76,800 B snapshot copy and
  real client/protocol cost. No accelerated path exists yet to demonstrate the
  no-extra-copy healthy-path invariant.
- **No IPC ring byte budget:** queues are bounded by message/fd/in-flight/
  callback counters and synchronous sends; the 4 MiB / 256-message ring is not
  implemented. SHM snapshot copying is synchronous in Wayland dispatch.
- **In-process presenter is benchmark-only:** no failure handling, no worker
  epochs, no recovery; must not be advertised as a session mode. It exists to
  isolate split overhead fairly.
- **Fault instrumentation:** fault points are compiled into the worker binary,
  inert unless armed via the private `ctl.sock`; stale-completion tests rely
  on the retire grace and output epoch oracle.
- **Not implemented:** GPU/DRM/KMS/VKMS, DMA-BUF import/leases/fences/direct
  scanout, presentation-time, fractional scale, multi-output/hotplug,
  seat/input, popups/subsurfaces semantics, layer-shell, ext-session-lock,
  idle, portals, capture, Xwayland, IME/accessibility, Quickshell/Hyprland
  integration, diagnostic/model process (`docs/smithay-seam.md` records the
  public DRM/exporter/seat seam gaps and D15 the provisional plan).
- **Sparse Omarchy fixture:** upstream tests use Python/Node and were NOT RUN;
  `./lab/run omarchy` SKIP, G4 open.
- **Measurement uncertainty:** bench is one headless-machine run per
  invocation (two runs reported as a range); child/authority/worker CPU uses
  10 ms `/proc` ticks over 5000 frames (24 monolithic, 33–34 split ticks,
  ~±2–3% quantization); fault `kill_to_verified_ms` has 2 ms polling
  granularity; `detect_us` includes barrier hold for planted faults.
- **Miri:** NOT RUN (no Miri component in the pinned image). **External
  coverage-guided fuzzing:** NOT RUN (bounded deterministic decoder fuzz is in
  unit tests). **Hardware/VM/VKMS/DRM/lock/input/hardware courts:** NOT RUN /
  NOT IMPLEMENTED.
- **Passing 101 seeded recoveries is not proof of all interleavings.**

## Next steps

1. Research/design the accelerated recovery seam (DMA-BUF leases, explicit
   sync/linux-drm-syncobj, page-flip/vblank completion evidence, direct
   scanout seam gap, seat/DRM-master reacquisition) before any R2/R3 claim.
2. Narrow the remaining split overhead (IPC/coalescing, header/memfd reuse,
   measured against the equivalent monolithic baseline) without weakening the
   snapshot/recovery contract.
3. Start M1 seat/input + broader xdg-shell semantics with executable courts;
   add the bounded structured fault journal and external fuzz harness.
