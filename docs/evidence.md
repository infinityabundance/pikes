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
  output ownership) plus the `c0c630f` working tree: reusable composition
  buffers/views, worker import-buffer reuse, selectable snapshot transport
  with ablation (`copy` default, `mapped` negative result), retired-worker
  output regression, and research-note refinements; then `2d24531`
  (output-establishment epoch guard, restoration watermark/reconciliation,
  removal acknowledgements), `46077fd` (reusable IPC buffers, persistent
  snapshot arena transport, five-path high-resolution benchmark), and
  `8b1004c` (arena slots retire only after a superseding acknowledgement or
  worker reaping, authority-side worker scene shadow, adversarial reuse and
  cross-epoch retired-worker tests).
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
  (copy transport default; mapped and arena transports selectable for
  ablation/evaluation) or benchmark-only in-process presenter; double-buffered
  checksummed 320×240 output; per-epoch output descriptor with atomically
  published symlink and epoch-establishment guard. No GPU/DRM/VKMS/seat/lock.
- **Environment topology:** Docker 29.1.5, cgroup v2; `doctor` verifies 4 GiB
  RAM, zero swap, 2 CPUs, 256 PIDs, user 1000:1000, no-new-privileges,
  seccomp 2, caps 0, `--network=none`, host display/session env unset,
  private `XDG_RUNTIME_DIR=/lab/run`.

## Record: 8b1004c (arena superseding-ack/cross-epoch slot retirement, worker scene shadow, adversarial reuse tests)

- **Scope:** commit `8b1004c` changes the arena ownership contract: snapshot
  entries track `sent_epochs` (every worker epoch a slot was successfully
  published to), a `WorkerSceneShadow` follows the current epoch's applied
  worker layer map plus pending sent `Hello`/`Present`/`Remove` operations and
  applies acknowledged ops in FIFO order before core dispatch on valid
  `Presented { epoch, seq }`, and slot reuse now requires every reader epoch
  to be either the current epoch with no shadow reference or a superseded
  epoch with no live retired worker. There is no IPC/protocol change, no new
  dependency, and `copy` remains the default transport.
- **Backend/scope:** bounded headless Docker lab, software SHM worker, one
  fixed 320×240 headless output, 1×160×120 XRGB fixture, 76,800 snapshot bytes
  per frame (77,824-byte page-rounded arena slot). These are **software SHM
  headless numbers only — not GPU/DRM/KMS or physical-presentation evidence**.

### Commands and results

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run fmt-fix` | **PASS** | Formatting applied in the bounded container, exit 0. | `lab/artifacts/fmt-fix-1798180208` |
| `./lab/run fmt` | **PASS** | `cargo fmt --all -- --check`, exit 0. | `lab/artifacts/fmt-1798180208` |
| `./lab/run clippy` | **PASS** | `cargo clippy --locked --offline --all-targets -- -D warnings`, exit 0. | `lab/artifacts/clippy-1798180209` |
| `./lab/run test` | **PASS** | 56 tests passed, 0 failed: 29 lib unit tests, 17 `integration`, 8 `hostile`, 1 `faults`, 1 `bench` (debug, bench 33.52 s; total 40 s, memory peak 341,667,840 bytes, oom_kill=0). Exit 0. | `lab/artifacts/test-1798180214` |
| `./lab/run faults` | **PASS** | Seeded court (seed `0x50696b6573210001`, 63 iterations, 101 recoveries) passed on **both** transports. Copy: FD min=max=12, RSS 5136→5140 KiB (+4 KiB post-warmup over 58 samples); `detect_us` p50=0 p95=2195 p99=2211 max=2232; `recover_running_us` p50=1438 p95=26557 p99=26616 max=26709; `kill_to_verified_ms` p50=2 p95=27 p99=27 max=27. Arena: FD min=max=12, RSS 4808→4808 KiB (+0 KiB over 58 samples); `detect_us` p50=0 p95=2198 p99=2249 max=2260; `recover_running_us` p50=1342 p95=26385 p99=26498 max=26509; `kill_to_verified_ms` p50=2 p95=27 p99=27 max=27; zero per-frame fds and `arena_retiring_slots=0`. 2 s. | `lab/artifacts/faults-1798180187` |
| `./lab/run bench` | **PASS (measurement executed); split CPU budget FAIL** | Release, 5000 frames after 200 warmup, five paths; high-resolution server CPU from `/proc/<pid>/task/*/schedstat` with 10 ms ticks cross-check, minor faults and context switches. Latest run: direct 34.79 µs CPU/frame (p50 34.7); monolithic 57.18 (client 15.29 + server 41.89), p50 54.7; split copy 78.38 (18.03 + 60.35), p50 69.3, **+37.1%** (1.37×); split mapped 96.05 (18.06 + 77.99), p50 88.3, **+68.0%** (1.68×); split arena 65.31 (18.35 + 46.96), p50 58.2, **+14.2%** (1.14×). `split_cpu_budget_5pct=FAIL overhead_pct=14.2`. All paths copy 76,800 snapshot bytes/frame; split authority sends 1 Present/frame (+ Presented reply); copy/mapped pass 1 fd/frame, arena 0. Arena `arena_free_bytes=67,031,040`, `arena_allocations=5200`, `arena_retiring_slots=0`. | `lab/artifacts/bench-1798180193` |

### Latest bench detail (`bench-1798180193`, software SHM headless)

- **Direct:** mean 34.79 µs CPU/frame, p50 34.7 µs.
- **Monolithic Wayland:** mean 57.18 µs/frame (client 15.29 + server
  41.89), p50 54.7; `server_ticks_10ms=20`, minflt=18, vol_ctx=5000,
  nonvol_ctx=59; authority/server FDs 10; memory 3668→4040 KiB.
- **Split copy:** mean 78.38 (client 18.03 + authority+worker 60.35), p50
  69.3, **+37.1%** (1.37× vs monolithic); `server_ticks_10ms=30`, minflt=0,
  vol_ctx=15000, nonvol_ctx=105; authority 12 FDs, worker 5 FDs / 1 thread.
- **Split mapped:** mean 96.05 (18.06 + 77.99), p50 88.3, **+68.0%** (1.68×);
  `server_ticks_10ms=38`, minflt=107,500, vol_ctx=15011, nonvol_ctx=144.
  Negative result at 76.8 KiB; remains ablation only.
- **Split arena:** mean 65.31 (18.35 + 46.96), p50 58.2, **+14.2%** (1.14×);
  `server_ticks_10ms=22`, minflt=0, vol_ctx=15000, nonvol_ctx=34;
  `arena_free_bytes=67,031,040`, `arena_allocations=5200
  (= WARMUP+FRAMES)`, `arena_retiring_slots=0`, `ipc_fds=0/frame`;
  authority 12 FDs, worker 5 FDs / 1 thread.
- **Remaining performance gap:** arena still misses the provisional 5% split
  CPU budget and the -20% target (+14.2% here; copy +37.1%, mapped +68.0%).
  The residual is IPC round trip, worker process scheduling, composition and
  output writes; all paths still copy 76,800 snapshot bytes per frame. Copy
  remains the default transport; arena is selectable for ablation/evaluation.
  No IPC/protocol change and no new dependency were added in this commit.

### What this record proves

1. **Slot retirement waits for superseding acknowledgement or reaping**, not
   just acknowledgement of the original publication. `SnapshotEntry` tracks
   `sent_epochs`; `ArenaRetire` carries `reader_epochs`; a released slot is
   reusable only when every reader epoch is the current epoch with no
   remaining reference in `WorkerSceneShadow` (applied worker layer map union
   offsets referenced by pending `Hello`/`Present`/arena `Remove` ops) or a
   superseded epoch with no live entry in `worker.retired`. Never-sent
   snapshots free immediately. The shadow applies pending ops with
   `op.seq <= ack` in FIFO order before core dispatch on a valid current-epoch
   `Presented` (verified by core `awaits_completion`), ignores
   stale/duplicate/unknown acks, and clears when the current worker ends.
   Unit test `session::tests::arena_slot_retirement_requires_superseding_ack_or_reaped_worker`
   covers pending `Hello`, superseding `Present`, replacement `Hello`, removal
   ack, superseded-epoch pinning, never-sent immediate free, low/duplicate
   acks and shadow clear.
2. **Adversarial multi-client reuse**
   (`integration::arena_adversarial_multi_client_slot_reuse_waits_for_superseding_ack`):
   5-slot arena, two clients, replacement worker paused before completion, top
   surface replacement plus lower commit. The old retirement rule yielded
   `retiring=0`/`free=163840` and corrupted output; now `snapshots=3`,
   `arena_retiring_slots=2`, `arena_free_bytes=8192`, output stays frame 2
   then frame 4, post-destroy frame 5, and accepted/active connection IDs are
   unchanged with `ipc_fds_passed=0`, `duplicates_ignored=0`, `stale_rejected=0`.
3. **Cross-epoch retired worker pinning**
   (`integration::arena_retired_worker_pins_slots_across_epochs_until_reaped`):
   a stalled restore worker (epoch 2) is retired alive; epoch 3 restores and
   later replaces S1. S1's slot stays quarantined (`arena_retiring_slots=1`)
   across pressure commits while retired epoch 2 lives, the retired worker's
   stale completion is rejected without changing current output/PID/epoch,
   and the slot is freed (`arena_free_bytes` recovers by one slot) after the
   retired worker is reaped. `arena_commit_during_restore_retires_only_after_ack`
   still passes.
4. **Fault court and overall suite:** unit 29, integration 17, hostile 8,
   faults 1 (101 recoveries each on copy and arena), bench 1 = 56 tests.
   Copy FD min=max=12, RSS +4 KiB; arena FD min=max=12, RSS +0 KiB;
   `arena_retiring_slots=0` after recovery on the arena court.
5. **Closes the review finding:** the superseding-acknowledgement/cross-epoch
   slot-reuse defect (early recycling while a worker could still read a slot,
   and loss of a still-live retired epoch's reader set across epochs) is now
   covered by the shadow-based retirement rule and the two adversarial tests
   above. Still **software SHM headless only**; no GPU/DRM/KMS, physical
   presentation, or lock/input evidence is claimed.

## Record: 2d24531 + 46077fd (correctness batch, arena transport, high-resolution benchmark)

- **Scope:** correctness batch `2d24531` (output-establishment epoch guard +
  deterministic rotation-fault injection; restoration watermark + intervening
  commit/remove reconciliation + removal acknowledgements + `restore_pause`)
  and performance batch `46077fd` (reusable IPC buffers; persistent snapshot
  arena transport with explicit slot retirement/quarantine; five-path
  high-resolution benchmark). Both commits were verified together before push.
- **Backend/scope:** bounded headless Docker lab, software SHM worker, one
  fixed 320×240 headless output, 1×160×120 XRGB fixture, 76,800 snapshot bytes
  per frame (77,824-byte page-rounded arena slot). These are **software SHM
  headless numbers only — not GPU/DRM/KMS or physical-presentation evidence**.

### Commands and results

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run fmt` | **PASS** | `cargo fmt --all -- --check`, exit 0. | `lab/artifacts/fmt-1798179165` |
| `./lab/run clippy` | **PASS** | `cargo clippy --locked --offline --all-targets -- -D warnings`, exit 0. | `lab/artifacts/clippy-1798179169` |
| `./lab/run test` | **PASS** | 53 tests passed, 0 failed: 28 lib unit tests, 8 `hostile`, 15 `integration`, 1 `faults`, 1 `bench` (debug, bench 33.15 s; total 37 s, peak RSS 150,659,072 bytes, oom_kill=0). Exit 0. | `lab/artifacts/test-1798179179` |
| `./lab/run faults` | **PASS** | Seeded court (seed `0x50696b6573210001`, 63 iterations, 101 recoveries) passed on **both** transports. Copy: FD min=max=12, RSS 4956→4960 KiB (+4 KiB post-warmup over 58 samples); `recover_running_us` p50=1444 p95=26513 max=26627; `kill_to_verified_ms` p50=2 p95=27 max=27. Arena: FD min=max=12, RSS 5096→5096 KiB (+0 KiB over 58 samples); `recover_running_us` p50=1336 p95=26426 max=26513; `kill_to_verified_ms` p50=2 p95=27 max=27; zero per-frame fds and `arena_retiring_slots=0`. 1.80 s. | `lab/artifacts/faults-1798179059` |
| `./lab/run bench` | **PASS (measurement executed); split CPU budget FAIL** | Release, 5000 frames after 200 warmup, five paths; high-resolution server CPU from `/proc/<pid>/task/*/schedstat` with 10 ms ticks cross-check, minor faults and context switches. Latest run: direct 34.10 µs/frame; monolithic 57.61 (client 15.46 + server 42.15), p50 55.7; split copy 78.84 (18.12 + 60.73), p50 68.8, **+36.9%**; split mapped 94.84 (18.31 + 76.53), p50 87.1, **+64.6%**; split arena 65.81 (18.13 + 47.68), p50 59.5, **+14.2%**. `split_cpu_budget_5pct=FAIL overhead_pct=14.2`. All paths copy 76,800 snapshot bytes/frame; split authority sends 1 Present/frame (+ Presented reply); copy/mapped pass 1 fd/frame, arena 0. | `lab/artifacts/bench-1798179173` (earlier `bench-1798179135`) |

### Latest bench detail (`bench-1798179173`, software SHM headless)

- **Direct:** mean 34.10 µs CPU/frame, p50 33.5 µs.
- **Monolithic Wayland:** mean 57.61 µs/frame (client 15.46 + server
  42.15), p50 55.7; `server_ticks_10ms=21`, minflt=18, vol_ctx=4999,
  nonvol_ctx=53; authority/server FDs 10; memory 3580→4060 KiB.
- **Split copy:** mean 78.84 (client 18.12 + authority+worker 60.73), p50
  68.8, **+36.9%** (1.37× vs monolithic); `server_ticks_10ms=30`, minflt=1,
  vol_ctx=15000, nonvol_ctx=97; authority 12 FDs, worker 5 FDs / 1 thread.
- **Split mapped:** mean 94.84 (18.31 + 76.53), p50 87.1, **+64.6%** (1.65×);
  `server_ticks_10ms=37`, minflt=105,000, vol_ctx=15011, nonvol_ctx=212.
  Negative result at 76.8 KiB; remains ablation only.
- **Split arena:** mean 65.81 (18.13 + 47.68), p50 59.5, **+14.2%** (1.14×);
  `server_ticks_10ms=23`, minflt=0, vol_ctx=14999, nonvol_ctx=63;
  `arena_free_bytes=67,031,040`, `arena_allocations=5200
  (= WARMUP+FRAMES)`, `arena_retiring_slots=0`, `ipc_fds=0/frame`;
  authority 12 FDs, worker 5 FDs / 1 thread.
- **Earlier run (`bench-1798179135`):** printed arena 64.66 µs/frame (+9.8%,
  p50 57.6 vs 56.9), monolithic 58.87, copy 78.96 (+34.1%), mapped 93.20
  (+58.3%). That run exited FAIL on the pre-fix benchmark assertion
  (`arena_allocations` expected 5000 vs observed 5200); the assertion was
  corrected to `WARMUP+FRAMES = 5200` before the passing `bench-1798179173`
  run. The printed timing range is valid run-to-run variation, but the failing
  artifact must not be cited as a passing run.
- **Corrective analysis:** the persistent arena reduced split-only CPU overhead
  from **~35–37% to ~10–14%** on this workload (copy 34.1–36.9%, mapped
  58.3–64.6%, arena 9.8–14.2%). It **still misses the provisional 5% split CPU
  budget and the -20% target**; the ~8 µs/frame residual versus monolithic
  remains IPC round trip, worker process scheduling, composition and output
  writes. Mapped remains negative. No GPU/DRM evidence exists, and these are
  not production SLO numbers.

### What this record proves

1. **Output-establishment epoch guard (D17):** `spawn_worker(epoch)` refuses
   unless the authority established that exact epoch's output generation. A
   failed rotation (`create`, `invalidate`, `publish`) removes the partial
   file, leaves the previous generation published as last-known-good, clears
   `output_epoch` to 0 and increments `output_failures`; refusals increment
   `spawn_refusals`, while `workers_spawned` counts only actual spawns.
   `integration::output_rotation_failure_blocks_worker_spawn_until_output_is_established`
   covers each stage once (`output_failures=1`, `spawn_refusals=1`,
   `workers_spawned=2`, restored frame A on epoch `n+2`);
   `persistent_output_rotation_failure_degrades_without_spawning_on_stale_output`
   with `publish:always` reaches `Degraded` with `workers_spawned=1`,
   `output_epoch=0`, `output_failures≥1`, `spawn_refusals≥1`, and published
   generation still epoch 1.
2. **Restoration watermark and reconciliation (D18):** `Restoration { seq,
   watermark }` limits restore-completion callbacks to commits covered by the
   `Hello` snapshot. Commits during restoration are queued and presented
   after restore; removals during restore are reconciled; removal
   acknowledgements advance `presented_seq` and are not duplicates; a fresh
   `Hello` supersedes queued restore work. Core tests
   `commit_during_restore_is_presented_only_after_watermark_callbacks`,
   `remove_during_restore_is_reconciled_after_restore`,
   `fresh_hello_supersedes_queued_restore_commits`; integration tests
   `commit_during_scene_restoration_is_presented_after_restore`,
   `surface_destroy_during_restore_is_reconciled`; `restore_pause` is exercised
   in the fault court across both transports.
3. **Reusable IPC buffers (D19):** `encode_message_into`,
   `send_message_into`, `recv_message_into`; authority and worker reuse
   send/recv buffers. The arena benchmark reports minflt=0 and no per-frame
   64 KiB receive allocation (copy minflt=1). All 53 tests pass with reused
   buffers.
4. **Persistent snapshot arena (D20):** one authority memfd capped at 64 MiB,
   `F_SEAL_SHRINK|F_SEAL_GROW` only, worker maps read-only once, zero per-frame
   fds/memfd/mapping. Tests: arena allocator/capacity/copy/read-only-slice/
   unsealed-rejection units; `ipc::arena_messages_roundtrip_and_validate_slices`;
   `integration::arena_snapshot_transport_recovers_and_reuses_slots`
   (200,000 B budget → 200,704 B arena → two 77,824 B slots, 60 frames reuse,
   exact `arena_free_bytes=122,880`, `ipc_fds_passed=0`);
   `arena_transport_recovers_at_submission_boundaries`;
   `arena_commit_during_restore_retires_only_after_ack`
   (`arena_retiring_slots=1` with `pending_restore_commits=1` until the
   restoration `Hello` is acknowledged; restored frame A is still rendered
   from the quarantined slot, then the slot is freed). The 101-recovery court
   runs on both copy and arena and asserts zero arena fds and zero quarantined
   slots after verified recovery. Bench asserts `arena_allocations=5200`,
   `ipc_fds=0` and `arena_retiring_slots=0`.
5. **Benchmark evidence upgrade:** server CPU now uses per-thread
   `schedstat` runtime nanoseconds cross-checked against 10 ms ticks; minor
   faults and voluntary/non-voluntary context switches are recorded; fifth
   path `wayland_split_arena`; explicit `split_cpu_budget_5pct=FAIL` line.
6. **Remaining gap and unverified behavior:** the 5% split CPU budget is still
   **FAIL** and the -20% target is far off; arena improved the relative
   overhead but did not eliminate the IPC/process floor. The arena
   retirement/quarantine contract is covered by targeted tests and the fault
   court, not by exhaustive interleaving or a 100,000-recovery court, and
   published-slot immutability is ownership-enforced (no `F_SEAL_WRITE`).
   Still NOT RUN / NOT IMPLEMENTED: GPU/DRM/KMS/VKMS, physical presentation,
   DMA-BUF/leases/fences, multi-output, seat/input/lock/capture, Omarchy shell
   court (`./lab/run omarchy` remains SKIP, G4 open), Miri, external
   coverage-guided fuzzing, and retired-worker resume at every ownership
   transition. Single-headless-host runs; `schedstat` is high-resolution for
   server CPU but the 10 ms tick cross-check remains coarse; fault
   `kill_to_verified_ms` has 2 ms polling granularity. Passing 101 seeded
   recoveries per transport is not proof of all interleavings.

## Prior record: previous review batches (through c0c630f working tree)

Statuses below are as of that earlier record and are superseded by the new
record above where they differ (for example, reusable IPC buffers and arena
storage are now implemented).

### Commands and results (prior record)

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
