# Evidence ledger (M0 + post-review iterations)

Machine-readable per-run artifacts are generated locally under
`/mnt/1tb_kingston/pikes/lab/artifacts/<name>-<epoch>/` (`console.log`,
`metrics.txt`, `container-metrics.txt`) and are gitignored. This file records
commands actually run and observed results. Statuses:
`PASS` / `FAIL` / `SKIP (reason)` / `NOT RUN`.

## Record header

- **Code state:** M0 through `460f824`; review-1 fixes (`df008b9` README
  banner, `368c3c4` double-buffered checksummed output, `10a146e` aggregate
  snapshot budget, `c40bff1` equivalent monolithic Wayland benchmark,
  `eee3260` accelerated-seam research); review-2 fixes (`79c91be` per-epoch
  output ownership) plus the final working tree: reusable composition
  buffers/views, worker import-buffer reuse, selectable snapshot transport
  with ablation (`copy` default, `mapped` negative result), retired-worker
  output regression, and research-note refinements.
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
  `docs/upstreams.md`, `docs/smithay-seam.md`, `docs/accelerated-recovery.md`.
- **Target/backend:** bounded headless lab container; software SHM worker
  (copy transport default; mapped transport ablation) or benchmark-only
  in-process presenter; double-buffered checksummed 320×240 output; per-epoch
  output descriptor with atomically published symlink. No GPU/DRM/VKMS/seat/
  lock.
- **Environment topology:** Docker 29.1.5, cgroup v2; `doctor` verifies 4 GiB
  RAM, zero swap, 2 CPUs, 256 PIDs, user 1000:1000, no-new-privileges,
  seccomp 2, caps 0, `--network=none`, host display/session env unset,
  private `XDG_RUNTIME_DIR=/lab/run`.

## Commands and results (final batch)

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run doctor` | **PASS** | Host total 125.47 GiB, available 17.50 GiB; usable 17.50 GiB, headroom 5.25 GiB, requested/ceiling 4.00 GiB, cpus 2, pids 256; all 24 isolation/pin/toolchain checks PASS. | `lab/artifacts/doctor-1798177800` |
| `./lab/run fmt` | **PASS** | `cargo fmt --all -- --check`, exit 0. | `lab/artifacts/fmt-1798177765` |
| `./lab/run clippy` | **PASS** | `cargo clippy --locked --offline --all-targets -- -D warnings`, exit 0. | `lab/artifacts/clippy-1798177765` |
| `./lab/run test` | **PASS** | 38 tests passed, 0 failed: 20 lib unit tests, 8 `integration` (incl. `retired_worker_cannot_corrupt_published_output`, `mapped_snapshot_transport_recovers_after_worker_kill`), 8 `hostile`, 1 `faults`, 1 `bench` (debug, 26.2 s). Exit 0, peak RSS 319,942,656 bytes, oom_kill=0, 30 s. | `lab/artifacts/test-1798177765` |
| `./lab/run faults` | **PASS** | 101 seeded recoveries (seed `0x50696b6573210001`, 63 iterations) in 0.89 s. FD min=max=12; VmRSS 4652→4656 KiB (+4 KiB post-warmup over 58 samples); detect_us p50=0 p95=2182 p99=2197 max=2219; recover_running_us p50=1426 p95=26481 p99=26533 max=26536; kill→verified frame p50=2 ms p95=27 ms max=27 ms; `before_ready_pause` recover_running p50=26453 µs (second-attempt backoff). | `lab/artifacts/faults-1798177801` |
| `./lab/run bench` | **PASS (measurement executed); split CPU budget FAIL** | Release, 5000 frames after 200 warmup, 1×160×120→320×240 headless, four paths. Three runs: direct 33.9–34.1 µs CPU/frame; equivalent monolithic Wayland 57.0–59.1 µs/frame (client 15.0–15.7 + server 42.0; 21 ticks); **split copy transport 79.7–80.2 µs/frame** (client 18.0–18.2 + authority+worker 62.0; 31 ticks) → **1.35–1.40×, +34.8% to +40.4%** vs monolithic; p50 70.1–72.5 vs 56.2–57.7 µs. **split mapped transport 95.9–101.5 µs/frame** (+62.2% to +76.1%) — negative result at 76.8 KiB. All paths copy 76,800 snapshot bytes/frame; split paths: 1 Present (+1 Presented reply), 1 fd/frame; monolithic: 0 IPC/fds. Copy memory: idle authority 3280–3292 / worker 3224–3504 KiB → end 3508–3600 / 3364–3696 KiB; authority 12 FDs, worker 5 FDs, 1 thread. Monolithic server: idle 3408–3460 → end 3904–3976 KiB, 10 FDs. | `lab/artifacts/bench-1798177802`, `bench-1798177803` (earlier `bench-1798177734`) |
| `./lab/run reserve-selftest` | **PASS** | 22 mocked small-host assertions. | `lab/artifacts/reserve-selftest-1798177805` |
| `./lab/run oom-court` | **PASS** | 64 MiB disposable container: exit 137, timed_out=no, peak 67,108,864, oom_kill=1, Docker OOMKilled=true, survived=0. | `lab/artifacts/oom-court-1798177805` |
| `./lab/run omarchy` | **SKIP** (exit 3) | No pinned shell fixture court; G4 open. | n/a |

## What the latest review fixes prove

1. **Cross-epoch output ownership (D16):** each worker epoch gets an
   authority-created output file (`headless-0.epoch-<N>.frame`) and an
   inherited descriptor via `--output-fd`; the authority atomically republishes
   the `headless-0.frame` symlink and unlinks the old epoch path on failure.
   `retired_worker_cannot_corrupt_published_output` pauses a worker before
   processing (`recv_pause`), lets the stall deadline retire it alive and start
   a replacement, then resumes the old worker so it renders/writes frame 2 for
   its old epoch and sends a stale completion. Published output stays on the
   replacement epoch/PID/pixels for 200 ms of sampling; the same client
   connection then commits frame 3. This closes the review finding that
   stale-completion rejection did not stop an old worker writing a shared
   output path.
2. **Buffer reuse and snapshot transport ablation:** composition now runs
   into a reusable frame buffer (`compose_views_into`/`ensure_frame_buffer`)
   in the worker, monolithic in-process baseline and direct control; worker
   copy-import reuses the surface's previous buffer. Snapshot transport is
   selectable (`--snapshot-transport copy|mapped`, `--import-transport
   copy|mapped`):
   - **copy (default):** authority copies client rows into a Vec, writes the
     sealed memfd; worker reads into its reused buffer. Split absolute cost
     improved from 84.2–85.7 µs to 79.7–80.2 µs/frame.
   - **mapped (ablation):** authority copies directly into a writable memfd
     mapping and unmaps before sealing; worker verifies seals and maps the
     snapshot read-only. At 76.8 KiB this measured 95.9–101.5 µs/frame
     (+62% to +76% vs monolithic), so it is not the default. The negative
     result is recorded rather than hidden; re-test at larger frame sizes
     before selecting mapped transport by size.
   - Monolithic baseline also improved (63.0–63.1 → 57.0–59.1 µs), so the
     relative split overhead is +34.8% to +40.4% (previously +33.5% to
     +36.2%): absolute Pikes cost fell, the optimized control fell more.
3. **Research-note refinements (`docs/accelerated-recovery.md`):** H-B2 now
   states the single-buffered client deadlock risk of withholding
   `wl_buffer.release` until a replacement frame arrives; presentation and
   retirement are distinguished (scanout success does not free a buffer while
   later readers remain); H-B3 acceptance now reads “sampling/scanout never
   occurs before the acquire point is satisfied”.

## Retained contracts (bounded lab only)

- R1 SHM software worker recovery on one headless output: same real client
  connection survives worker SIGKILL at running/idle/startup/recv/after-import/
  before-completion/after-completion; restored pixels come from authority
  sealed snapshots after released/overwritten client buffers; callbacks/releases
  legal; stale/duplicate completions rejected; crash loop stops after 4
  restart attempts / 5 consecutive failures in `Degraded`.
- Hostile SHM inputs contained: oversized dims, 64 MiB per-snapshot over-budget
  buffer rejected without copy, aggregate live-snapshot budget (64 MiB default,
  configurable, conservative pre-copy admission) rejects third 76,800 B
  snapshot in the 160,000 B test before copy/allocation, truncated pool SIGBUS,
  malformed stride/unsupported format, xdg `defunct_role_object` and explicit
  popup refusal; good client keeps connection id; commit during unavailable
  worker restored; surface destroy during recovery retires snapshot and
  recreated surface works.
- Headless output v2 double-buffered checksummed publication with deterministic
  writer/reader race regressions; per-epoch output ownership (above).
- Lab isolation: verified cgroup limits, no network/host display, no Python,
  pinned image/Omarchy/toolchain; 64 MiB OOM court classifies kill; mocked
  reserve selftest passes in-container.

## Known losses, gaps and unverified behavior

- **Performance targets not met:** split copy transport is still **+34.8% to
  +40.4% CPU/frame** vs the equivalent monolithic Wayland baseline (79.7–80.2
  vs 57.0–59.1 µs); the review's 20% advantage target requires eliminating
  35+ µs/frame from the current split path and is not close. The remaining gap
  is memfd create/ftruncate/write/seal, descriptor transfer, worker process
  import read/reuse and IPC round trip. Mapped transport is slower at 76.8 KiB.
- **Not yet implemented from the latest performance direction:** multi-client
  pipelined benchmark; asynchronous authority/worker scheduling; damage-based
  composition; persistent IPC buffers/ring; retained snapshot buffer pools or
  generation reuse without per-frame memfd create/mmap; 100,000-recovery
  extended court; deliberate resumed retired workers at every ownership
  transition (one retired-worker resume case is covered).
- **No IPC ring byte budget:** messages bounded by 64 KiB/fd/in-flight/callback
  counters and synchronous sends; SHM snapshot copy is synchronous in Wayland
  dispatch.
- **In-process presenter is benchmark-only:** no recovery; exists only to
  isolate split overhead fairly.
- **Not implemented:** GPU/DRM/KMS/VKMS, DMA-BUF import/leases/fences/direct
  scanout, presentation-time, fractional scale, multi-output/hotplug,
  seat/input, popups/subsurfaces semantics, layer-shell, session-lock, idle,
  portals, capture, Xwayland, IME/accessibility, shell adapter, diagnostic/
  model process.
- **Sparse Omarchy fixture:** upstream tests use Python/Node and were NOT RUN;
  `./lab/run omarchy` SKIP, G4 open.
- **Measurement uncertainty:** single-headless-machine runs per invocation
  (three runs reported as ranges); child/server CPU uses 10 ms `/proc` ticks
  over 5000 frames (21 monolithic, 31–42 split ticks, ~±2–3% quantization);
  fault `kill_to_verified_ms` has 2 ms polling granularity; `detect_us`
  includes barrier hold for planted faults.
- **Miri:** NOT RUN (no Miri in pinned image). **External coverage-guided
  fuzzing:** NOT RUN (bounded deterministic decoder fuzz in unit tests).
  **Hardware/VM/VKMS/DRM/lock/input courts:** NOT RUN / NOT IMPLEMENTED.
- **Passing 101 seeded recoveries is not proof of all interleavings.**

## Next steps

1. Build the multi-client, asynchronous/pipelined performance court (with
   same-optimization monolithic control) and damage-based composition; target
   closing the remaining memfd/IPC gap honestly.
2. Extend fault court toward 100,000 seeded recoveries and add deliberate
   retired-worker resume at every ownership transition, IPC backpressure and
   concurrent recovery load within bounded runtime.
3. Execute M2 Step 0 from `docs/accelerated-recovery.md` (pinned accelerated
   image + compile-only seam probe, then feature-gated nested/software-GL
   worker) before any R2/R3 claim.
4. Implement the bounded structured diagnostic journal and M1 seat/input /
   broader xdg-shell semantics with executable courts.
