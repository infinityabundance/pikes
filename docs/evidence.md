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
  cross-epoch retired-worker tests), `f31ec0c` (damage-based incremental
  composition with occlusion, XRGB row-copy fast path, full-frame oracle and
  microbenchmarks), `aa95d77` (pipelined multi-client workload court,
  bounded outbound backpressure queue, saturation and primitive benchmarks),
  `de5b589` (arena historical reader-epoch pruning and enqueue-time arena
  pinning), and `667438e` (extended 100,000-recovery court with deterministic
  shards, duration cap, long-lived sessions, one-shot completion-fault
  consumption fix and test-only `arm-output-fault` hook).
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

## Record: 667438e (extended 100,000-recovery court with deterministic shards, duration cap and long-lived sessions)

- **Scope:** commit `667438e` adds `tests/faults_extended.rs` (an `#[ignore]`
  test target invoked only by `./lab/run faults-extended`), the lab command and
  `PIKES_EXTENDED_TIMEOUT=7200`, deterministic contiguous shard partitioning,
  an INCOMPLETE duration-cap receipt contract, 32 long-lived sessions across
  seven courts, minimal status counters (`arena_reuses`,
  `arena_quarantine_reclaims`, `arena_direct_reclaims`, `outbound_queued`,
  `outbound_peak`), `launch_with_transport_and_worker_fault`, a one-shot worker
  fault consumption fix (`take_triggered_name`) with regression test
  `integration::one_shot_completion_fault_does_not_repeat_on_later_frames`, and
  the test-only control hook `arm-output-fault STAGE[:COUNT|always]`. No
  production backoff/rotation semantics changed; the real 25 ms second-attempt
  backoff was retained. No shared-memory IPC ring was introduced; `copy`
  remains the default transport.
- **Backend/scope:** bounded headless Docker lab, software SHM worker, one
  fixed 320×240 headless output, 1×160×120 XRGB fixture, 76,800 snapshot bytes
  per frame (77,824-byte page-rounded arena slot), 2 CPUs. These are **software
  SHM headless numbers only — not GPU/DRM/KMS or physical-presentation
  evidence**. Latency values are bounded-lab measurements; the extended court
  is not part of routine `./lab/run test`.
- **Artifact verification note (actual values, with task-guide mismatches):**
  values below come from the four named receipts and companion artifacts.
  Two task-guide figures were corrected against them: (1) the retired-worker
  court totals are **20,000 spawns/restarts and 10,000 stale rejections**
  (5,000/2,500 per shard; two spawns/restarts and one stale per recovery), not
  40,000 and 20,000; (2) the backpressure arena is 64 MiB = **67,108,864 B**
  (`arena_free_max` after recovery is 67,031,040 = 67,108,864 - 77,824), so
  saturation occupies 65 slots = 64 live snapshots + 1 retiring slot =
  5,058,560 B and `arena_free_min` is **62,050,304 = 67,108,864 - 65*77,824**
  (not `67,031,040 - 77,824`). The task guide's other figures matched the
  artifacts, including the component-wise worst latency percentiles, 32
  long-lived sessions (1,544 mixed secondary connects = 1,552 accepted minus 8
  primary sessions), 483.6 s total test wall and 121–122 s container wall per
  shard.

### Commands and results

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run fmt-fix` | **PASS** | Formatting applied in the bounded container, exit 0. | `lab/artifacts/fmt-fix-1798183818` |
| `./lab/run fmt` | **PASS** | `cargo fmt --all -- --check`, exit 0. | `lab/artifacts/fmt-1798184413` |
| `./lab/run clippy` | **PASS** | `cargo clippy --locked --offline --all-targets -- -D warnings`, exit 0. | `lab/artifacts/clippy-1798184413` |
| `./lab/run test` | **PASS** | 74 tests passed, 1 ignored extended target: 36 lib unit, 8 `bench` (debug, 26.50 s), 1 `faults`, 8 `hostile`, 21 `integration`; `faults_extended` reported `ignored, invoke via ./lab/run faults-extended` (0 passed, 1 ignored). Total 34 s, memory peak 403,709,952 bytes, oom_kill=0. | `lab/artifacts/test-1798183826` |
| `./lab/run faults` | **PASS** | 101 seeded recoveries on **both** transports. Copy: FD 12/12, RSS 5164→5164 KiB (0 delta; 58 samples). Arena: FD 12/12, RSS 5184→5188 KiB (+4 KiB; 58 samples), zero per-frame fds, `arena_retiring_slots=0`, `reader_epoch_entries <= 2`. 1.80 s. | `lab/artifacts/faults-1798183869` |
| `./lab/run faults-extended` shards 0–3 of 4 (`--shards 4 --timeout 900`) | **PASS** | Each shard 25,000/25,000 recoveries, release profile, seed base `0x50696b65735f6578`; total 100,000/100,000; test wall 483.6 s (8m03.6s); container wall 121–122 s/shard. Full tables below. | `lab/artifacts/faults-extended-1798183895` (shard 0), `-1798184020` (shard 1), `-1798184146` (shard 2), `-1798184271` (shard 3) |
| `./lab/run faults-extended --shards 100 --max-seconds 1` (1 s cap) | **PASS (behaviour); exit 101 INCOMPLETE** | Receipt `INCOMPLETE`, shards=100, shard=0, max_seconds=1, expected=1000, completed=638, remaining=362, wall_ms=1003; non-zero exit 101. Duration cap stops after the current recovery. | `lab/artifacts/faults-extended-1798183878` |
| `./lab/run bench` | **PASS (8 bench tests); split CPU budget FAIL** | Release, 8 tests; direct 19.80 µs/frame, monolithic 44.61 (client 15.76 + server 28.85), split copy 64.27 (+44.1%), mapped 79.15 (+77.4%), arena 51.08 (+14.5%, p50 44.3 vs 43.0); budget line `split_cpu_budget_5pct=FAIL overhead_pct=14.5 (copy=44.1, mapped=77.4, arena=14.5)`. Arena `ipc_fds=0`, `arena_allocations=5200`, `arena_retiring_slots=0`. | `lab/artifacts/bench-1798184401` |

### Extended court results (totals across shards 0–3 of 4)

| Court (transport) | Recoveries | Sessions | Spawns / restarts | Commits | Callbacks / releases | Pixel checks | Special |
|---|---:|---:|---|---:|---:|---:|---|
| Static snapshots (arena) | 20,000 | 4 (1/shard) | 20,000 / 20,000 | 4 (1/shard) | 4 / 4 | 20,004 | 1 commit/shard, 1 overwrite/shard |
| Continuous single-client updates (copy) | 20,000 | 4 (1/shard) | 20,000 / 20,000 | 20,004 | 20,004 / 20,004 | 40,004 | 20,000 overwrites |
| Concurrent multi-client (copy) | 20,000 | 4 (1/shard) | 20,000 / 20,000 | 40,008 | 40,008 / 40,008 | 60,008 | 8 accepted primary connections |
| Retired-worker resume / arena reuse (arena) | 10,000 | 4 (1/shard) | 20,000 / 20,000 | 50,004 | 50,004 / 50,004 | 80,004 | stale 10,000/10,000; quarantine reclaims 50,000; `arena_reuses` 49,988 |
| Backpressure / saturation (arena) | 10,000 | 4 (1/shard) | 10,000 / 10,000 | 640,000 | 650,000 / 650,000 | 20,004 | rejected 10,000/10,000; 64 in-flight max; 1 retiring slot; no worker restart during saturation |
| Output-establishment failures (copy) | 10,000 | 4 (1/shard) | 10,000 / 20,000 | 10,004 | 10,004 / 10,004 | 20,004 | `spawn_refusals` 10,000/10,000; `output_failures` 10,000/10,000 |
| Mixed adversarial (copy even / arena odd) | 10,000 | 8 (2/shard, 1,250/session) | 13,793 / 13,793 | 10,004 | 10,004 / 10,004 | 23,863 | stale 734/734; duplicates 1,602/1,602; accepted 1,552 = 8 primary + 1,544 intentional secondary |
| **Total** | **100,000** | **32** | — | — | — | — | 0 unexpected reconnections; callbacks/releases once and legal; stale/duplicate/rejected matched expected |

### Invariants and resource trends (maxima across shards)

| Court | FD min/max | Post-warmup RSS span/growth (KiB) | Max snapshots | Max `reader_epoch_entries` | Max retiring | Arena free min/max (B) | Arena reclaims (quarantine/direct) | Arena reuses / allocations | Max `outbound_peak` |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Static | 12/12 | 4/4 | 1 | 1 | 0 | 67,031,040 / 67,031,040 | 0 / 0 | 0 / 4 | 0 |
| Continuous | 12/12 | 0/0 | 1 | 0 | 0 | 0 / 0 | 0 / 0 | 0 / 0 | 0 |
| Multi-client | 15/15 | 0/0 | 2 | 0 | 0 | 0 / 0 | 0 / 0 | 0 / 0 | 0 |
| Retired/arena | 12/12 | 12/12 | 1 | 4 | 2 | 90,112 / 245,760 | 50,000 / 0 | 49,988 / 50,004 | 0 |
| Backpressure | 12/12 | 32/32 | 64 | 65 | 1 | 62,050,304 / 67,031,040 | 19,996 / 630,000 | 649,736 / 650,000 | 0 |
| Output failures | 12/12 | 0/0 | 1 | 0 | 0 | 0 / 0 | 0 / 0 | 0 / 0 | 0 |
| Mixed | 12/12 | 28/28 | 1 | 1 | 0 | 67,031,040 / 67,031,040 | 4,650 / 384 | 5,026 / 5,038 | 0 |

- **Retired arena invariants:** `arena_bytes=323,584`; while the retired worker
  lives, `arena_retiring_slots=2`, `snapshots=1` and
  `arena_free_bytes=90,112 = 323,584 - 3*77,824` with
  `reader_epoch_entries <= 4`; after the stale completion is rejected and the
  worker is reaped, `arena_retiring_slots=0`, `arena_free_bytes=245,760 =
  323,584 - 77,824` and `reader_epoch_entries <= 2`. Stale expected/observed
  10,000/10,000; `arena_quarantine_reclaims=50,000`; `arena_reuses=49,988`.
- **Backpressure invariants:** `arena_bytes=67,108,864` (64 MiB). At
  saturation `snapshots=64`, `in_flight=64`, `pending_callbacks=64`,
  `arena_retiring_slots=1` (after the first iteration), `reader_epoch_entries
  <= 65`, and occupied slots = 64 live + 1 retiring = 65 = 5,058,560 B;
  `arena_free_min=62,050,304 = 67,108,864 - 65*77,824`; after recovery
  `arena_free_max=67,031,040 = 67,108,864 - 77,824`. No worker restart occurred
  during saturation (`workers_spawned`/`restarts` matched only the planted
  kills); `outbound_peak` observed 0 because 64 tiny arena messages fit the
  socket buffer, while assertions still enforce `<= 64` and worker stability.
- **Output-establishment invariants:** 10,000 recoveries, 10,000
  `spawn_refusals` and 10,000 `output_failures`, 20,000 restarts
  (two attempts per recovery), 10,000 successful spawns; the refused epoch
  never spawned a worker and the next epoch established a fresh output
  generation after the retained 25 ms second-attempt backoff.
- **Mixed invariants:** copy/arena sessions are long-lived (8 total);
  13,793 spawns/restarts, 734 stale rejections, 1,602 duplicate completions,
  1,544 intentional secondary connects all matched expectations exactly; no
  unexpected reconnections.

### Latencies (component-wise worst across shards; p50/p95/p99/max)

| Court | `detect_us` | `recover_us` | `kill_to_verified_ms` |
|---|---|---|---|
| Static | 0/0/0/0 | 392/460/512/816 | 0/0/0/1 |
| Continuous | 0/0/0/0 | 416/481/538/1191 | 0/0/0/1 |
| Multi-client | 0/0/0/0 | 451/526/583/1879 | 0/0/0/2 |
| Retired/arena | 12051/12054/12058/12170 | 435/516/596/1246 | 14/15/15/18 |
| Backpressure | 1114/1403/1481/2714 | 435/513/570/995 | 0/0/0/1 |
| Output failures | 0/0/0/0 | 25587/25762/25843/26264 | 25/26/26/27 |
| Mixed | 0/1108/1122/1233 | 450/1536/1586/1830 | 1/2/2/4 |

`detect_us` includes deliberate barrier holds for planted faults; output-court
recover includes the real 25 ms second-attempt backoff; `kill_to_verified_ms`
has 2 ms polling granularity. These are lab measurements only.

### Wall time and receipts

| Shard | Receipt | Test wall (s) | Container wall (s) | Recoveries |
|---|---|---:|---:|---|
| 0 of 4 | `faults-extended-1798183895/faults-extended-shard-0-of-4.json` | 121.048 | 121 | 25,000/25,000 |
| 1 of 4 | `faults-extended-1798184020/faults-extended-shard-1-of-4.json` | 120.967 | 122 | 25,000/25,000 |
| 2 of 4 | `faults-extended-1798184146/faults-extended-shard-2-of-4.json` | 120.851 | 121 | 25,000/25,000 |
| 3 of 4 | `faults-extended-1798184271/faults-extended-shard-3-of-4.json` | 120.746 | 121 | 25,000/25,000 |
| **Total** | — | **483.612 (8m03.6s)** | — | **100,000/100,000** |

### What this record proves

1. **Extended recovery court passes 100,000/100,000** across seven courts and
   four deterministic shards with exact per-court counters/deltas (zero
   unexpected reconnections, callbacks/releases once and legal, stale/duplicate/
   rejected matched expected). This is a separately invoked release court; the
   routine suite still runs 74 tests plus 1 ignored extended target.
2. **Corner fixes are covered:** historical arena reader epochs stay bounded
   (`reader_epoch_entries <= 4` pressure, `<= 2` after reap, `<= 65` under
   64-snapshot saturation); queued arena references pin slots at enqueue; one
   `before_completion_duplicate` fault no longer replays on later frames
   (`integration::one_shot_completion_fault_does_not_repeat_on_later_frames`);
   output-establishment failures refuse spawn until a fresh generation is
   established; `arm-output-fault` is test-only and production backoff is
   unchanged.
3. **Honest interpretation and gaps:** the result is still **software SHM
   headless only**; it uses 32 long-lived sessions rather than 100,000 fresh
   clients and does not prove all interleavings, GPU/DRM/KMS, physical
   presentation, seat/lock or accelerated-path behavior. The output court
   relies on the test-only `arm-output-fault` hook; saturation observed
   `outbound_peak=0` because 64 tiny arena messages fit the socket buffer
   (bounds are still asserted). Latencies/RSS are lab measurements; the
   extended court is not part of routine `./lab/run test`. Bench remains PASS
   8/8 with the pre-existing split CPU budget **FAIL** (arena +14.5% here vs
   +17.5% at `de5b589` and +16.0% at the prior P7 run — ordinary run-to-run
   variance; no material regression).

## Record: de5b589 (arena reader-epoch pruning and enqueue-time arena pinning)

- **Scope:** commit `de5b589` follows D20/D22 with two arena ownership fixes:
  (1) `live_reader_epochs()` (current core epoch + live `worker.retired` epochs
  + epochs referenced by queued outbound messages) and lazy
  `prune_reader_epochs()` remove conclusively reaped historical reader epochs
  from snapshot `sent_epochs` and `arena_retire.reader_epochs`, gated by
  `reader_epochs_dirty`; (2) `WorkerStateEffect` is applied at enqueue/direct
  send via `apply_worker_state_effect`/`complete_direct_send`, so queued
  `PresentArena`/`HelloArena`/arena `Remove` pin `sent_epochs` and shadow ops
  before socket transmission succeeds; `note_worker_send` only counts
  `ipc_messages`/`ipc_fds_passed` on actual send, draining does not repeat
  bookkeeping, queue clearing marks metadata dirty, and the direct path keeps
  borrowed fds. Status adds `reader_epoch_entries`. No IPC/protocol change and
  no new dependency; `copy` remains the default transport.
- **Backend/scope:** bounded headless Docker lab, software SHM worker, one
  fixed 320×240 headless output, 1×160×120 XRGB fixture, 76,800 snapshot bytes
  per frame (77,824-byte page-rounded arena slot). Software SHM headless only —
  no GPU/DRM/KMS or physical-presentation evidence.

### Commands and results

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run fmt-fix` | **PASS** | Formatting applied, exit 0. | `lab/artifacts/fmt-fix-1798182401` |
| `./lab/run fmt` | **PASS** | `cargo fmt --all -- --check`, exit 0. | `lab/artifacts/fmt-1798182401` |
| `./lab/run clippy` | **PASS** | `cargo clippy --locked --offline --all-targets -- -D warnings`, exit 0. | `lab/artifacts/clippy-1798182402` |
| `./lab/run test` | **PASS** | 73 tests passed, 0 failed: 36 lib unit, 8 `bench` (debug, 26.65 s), 1 `faults`, 8 `hostile`, 20 `integration`; total 34 s, memory peak 518,565,888 bytes, oom_kill=0. Includes new unit/integration reader-epoch tests. | `lab/artifacts/test-1798182406` |
| `./lab/run faults` | **PASS** | 101 seeded recoveries on both transports. Copy: FD 12/12, RSS 5060→5064 KiB (+4 KiB post-warmup, 58 samples). Arena: FD 12/12, RSS 5220→5220 KiB (0 delta), zero per-frame fds, `arena_retiring_slots=0`, `reader_epoch_entries <= 2`. 1.78 s. | `lab/artifacts/faults-1798182445` |
| `./lab/run bench` | **PASS (8 tests); split CPU budget FAIL** | Release, 8 tests; direct 19.59 µs/frame, monolithic 44.19, split copy 63.87 (+44.5%), mapped 80.50 (+82.2%), arena 51.94 (+17.5%, p50 45.7 vs 42.6); budget line `FAIL overhead_pct=17.5`. Arena `arena_allocations=5200`, `arena_retiring_slots=0`, `ipc_fds=0`. Versus prior P7 run arena 50.13 µs (+16.0%): ordinary run-to-run variance, no material regression. | `lab/artifacts/bench-1798182451` (prior run `bench-1798181558`) |

### What this record proves

1. **Reader-epoch metadata is bounded across recoveries:**
   `reader_epoch_entries` retains only current, live-retired and queued epochs;
   unit tests `reader_epoch_pruning_keeps_current_retired_and_queued_epochs` and
   `queued_arena_message_pins_slot_until_drained_acked_or_reaped`,
   integration `arena_persistent_snapshot_reader_epochs_stay_bounded_across_recoveries`
   (24 recoveries, `reader_epoch_entries <= 2`, `snapshots=1`, retiring 0), and
   the `tests/faults.rs` invariant (`reader_epoch_entries <= 2` on arena
   recovery) cover the path.
2. **Queued arena references pin slots before transmission:** enqueue-time
   effects keep a queued message's slot/shadow reference alive until drain/ack
   or reaping; actual-send counters are not double-counted on drain; clearing
   the queue marks metadata dirty; direct sends still use borrowed fds.
3. **Honest interpretation and gaps:** still software SHM headless only; the
   `./lab/run faults`/`test` artifacts above are from the pre-extended-court
   checkpoint (the later `667438e` record supersedes the suite count). The
   split CPU budget remains **FAIL** (arena +17.5% at this run, +16.0% prior);
   the observed +1.81 µs absolute / +1.5 percentage-point swing is run-to-run
   variance, not a code regression. No GPU/DRM, physical presentation,
   lock/input or accelerated-path claim is made.

## Record: f31ec0c + aa95d77 (damage-based composition P6, pipelined workload court and outbound backpressure P7)

- **Scope:** `f31ec0c` adds damage-based incremental composition with
  occlusion and an XRGB row-copy fast path on a persistent `FrameComposer`;
  the unchanged full-frame `compose_views_into`/`compose_views` path remains
  the independent pixel oracle. The worker uses damage `union(old rect, new
  rect)` clipped for `Present`/`PresentArena`, skips compose and output write
  when damage is empty or fully covered by a higher valid opaque Xrgb8888
  layer while still updating layer state and acknowledging completion,
  damage-composes/removes or skips removal when occluded and always completes,
  and invalidates history + full-recomposes (including empty background) on
  `Hello`/`HelloArena`. The monolithic in-process control matches these rules
  and also skips output publication and frame-sequence increment for fully
  occluded updates (fixed in `aa95d77`); the direct control renders a full
  first frame then per-frame damage and asserts oracle equality. `aa95d77`
  adds `PipelinedClient` (real non-reconnecting multi-buffer SHM client with
  per-buffer release tracking), the workload court (pipelined multi-client,
  high-frequency animation, occluded hidden updates, static idle, concurrent
  recovery, saturation/backpressure, isolated nanosecond primitives), and a
  bounded FIFO authority→worker outbound queue (`MAX_OUTBOUND_WORKER_MESSAGES =
  256`, owned descriptors, bookkeeping only on actual send, drained in the
  loop and on `POLLOUT`, cleared on epoch failure/retire/cleanup) so
  `WouldBlock` backpressure no longer kills/restarts the epoch.
- **Backend/scope:** bounded headless Docker lab, software SHM worker, one
  fixed 320×240 headless output, 1×160×120 XRGB fixture, 76,800 snapshot bytes
  per frame (77,824-byte page-rounded arena slot), 2 CPUs. These are **software
  SHM headless numbers only — not GPU/DRM/KMS or physical-presentation
  evidence**. `copy` remains the default transport; split benchmark workloads
  use arena for ablation. No shared-memory IPC ring was introduced.
- **Artifact verification note:** the newest artifacts are
  `test-1798181526`, `bench-1798181558` and `faults-1798181556`; values below
  come from them. The task guide's workload/saturation/primitives values match
  the immediately preceding re-run `bench-1798181494` (same HEAD), and its P6
  before/after + micro numbers match the P6 run `bench-1798180761`; the
  differences from the newest run are ordinary run-to-run variance (for
  example workload2 split 66,890.8 vs 67,270.0 fps; workload6
  detect/recover/kill→verified 308/546 µs/0.7 ms vs 0/523 µs/0.6 ms; arena
  saturation RSS 8,920 vs 8,956 KiB and drain 1.7 vs 1.8 ms). No code changed
  between those bench runs.

### Commands and results

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run fmt-fix` | **PASS** | Formatting applied in the bounded container, exit 0. | `lab/artifacts/fmt-fix-1798181516` |
| `./lab/run fmt` | **PASS** | `cargo fmt --all -- --check`, exit 0. | `lab/artifacts/fmt-1798181516` |
| `./lab/run clippy` | **PASS** | `cargo clippy --locked --offline --all-targets -- -D warnings`, exit 0. | `lab/artifacts/clippy-1798181516` |
| `./lab/run test` | **PASS** | 70 tests passed, 0 failed: 34 lib unit tests, 8 `bench` (debug, 25.87 s), 1 `faults`, 8 `hostile`, 19 `integration`; total 30 s, memory peak 75,165,696 bytes, oom_kill=0. Includes 5 new software unit tests and 2 new integration tests (both transports). | `lab/artifacts/test-1798181526` |
| `./lab/run faults` | **PASS** | Seeded court (seed `0x50696b6573210001`, 63 iterations, 101 recoveries) passed on **both** transports. Copy: FD min=max=12, RSS 5052→5056 KiB (+4 KiB post-warmup over 58 samples); `detect_us` p50=0 p95=2201 p99=2265 max=2272; `recover_running_us` p50=1403 p95=26471 p99=26495 max=26514; `kill_to_verified_ms` p50=2 p95=27 p99=27 max=27. Arena: FD min=max=12, RSS 5164→5164 KiB (+0 KiB); `detect_us` p50=0 p95=2197 p99=2234 max=2239; `recover_running_us` p50=1342 p95=26411 p99=26476 max=26497; `kill_to_verified_ms` p50=2 p95=27 p99=27 max=27; zero per-frame fds, `arena_retiring_slots=0`. 2 s. | `lab/artifacts/faults-1798181556` |
| `./lab/run bench` | **PASS (8 bench tests); split CPU budget FAIL** | Release, 8 tests: five-path monolithic/split benchmark (5000 frames after 200 warmup), microbenchmarks (20,000 ops), and workloads 2–8 (pipelined, animation, occluded hidden, idle, concurrent recovery, saturation copy+arena, isolated primitives). Latest run detailed below. `split_cpu_budget_5pct=FAIL overhead_pct=16.0 (copy=43.3, mapped=77.7, arena=16.0)`. | `lab/artifacts/bench-1798181558` |
| 100,000-recovery extended court | **NOT RUN** | Still the 101-seeded-recovery court (copy and arena) only. | — |
| Shared-memory IPC ring | **NOT INTRODUCED** | Authority→worker backpressure is a bounded 256-message owned-descriptor FIFO; no shared-memory ring. | — |

### P6 composition microbenchmarks and before/after (`f31ec0c`)

Microbenchmarks (release, 20,000 ops, process CPU time per op; P6 run
`bench-1798180761` / newest `bench-1798181558`):

| Micro op | P6 run (µs/op) | Newest run (µs/op) | ns/op (newest) |
|---|---:|---:|---:|
| `full_compose` | 19.58 | 19.80 | 19,802 |
| `damage_compose` | 5.94 | 5.66 | 5,662 |
| `write_frame` | 5.56 | 5.66 | 5,664 |
| `damage_plus_write` | 11.63 | 11.90 | 11,903 |

Damage composition is ~70–71% cheaper than full composition (still short of the
`-80%` research target); output publication is a separate ~5.6–5.7 µs per
visible frame. Debug runs use fewer iterations (500).

Five-path release benchmark (µs CPU/frame; overhead vs equivalent monolithic
Wayland baseline):

| Path | Before (`8b1004c`, `bench-1798180193`) | P6 (`f31ec0c`, `bench-1798180761`) | Newest (`aa95d77`, `bench-1798181558`) |
|---|---:|---:|---:|
| Direct | 34.79 | 19.55 | 19.53 (p50 19.4) |
| Monolithic Wayland | 57.18 | 44.50 | 43.22 (p50 41.2; 2.21× direct) |
| Split copy | 78.38 (+37.1%) | 63.60 (+42.9%) | 61.92 (+43.3%, 1.43×; p50 52.9; client 17.80 + authority+worker 44.12) |
| Split mapped | 96.05 (+68.0%) | 80.37 (+80.6%) | 76.81 (+77.7%, 1.78×; p50 70.1; client 17.83 + authority+worker 58.98) |
| Split arena | 65.31 (+14.2%) | 50.72 (+14.0%) | 50.13 (+16.0%, 1.16×; p50 44.1; client 18.03 + authority+worker 32.11) |

Absolute CPU fell across all paths after P6. Relative copy/mapped overhead rose
because fixed IPC/process costs dominate once composition is cheaper; arena
relative overhead stayed roughly flat. All paths still copy 76,800 snapshot
bytes/frame; newest run `arena_free_bytes=67,031,040`, `arena_allocations=5200`,
`arena_retiring_slots=0`, `ipc_fds=0`/frame for arena vs 1/frame for
copy/mapped; split arena minflt=0, copy minflt=1, mapped minflt=105,000. The
split CPU budget (5% provisional, -20% target) remains **FAIL**.

### P7 workload court (`aa95d77`, newest `bench-1798181558`, release)

| Workload | Mode | Frames / wall | Throughput | CPU µs/frame (client + server/authority+worker) | p50/p99 µs | vol/nonvol ctx/frame | End RSS KiB (authority+worker) | FDs (authority+worker) |
|---|---|---|---:|---|---:|---|---|---|
| workload2 multi-client pipelined (2 clients ×4 buffers, 1000 frames/client, warm 8) | monolithic_control | 2000 / 47.5 ms | 42,121.5 fps | 33.60 (12.20 + 21.40) | 140.7/198.4 | 0.125/0.002 | 4,648 | 12 |
| workload2 multi-client pipelined | split_arena | 2000 / 29.7 ms | 67,270.0 fps (**1.60×**) | 37.20 (12.82 + 24.38) | 167.0/245.9 | 0.740/0.001 | 5,028 + 4,200 | 14 + 5 |
| workload3 high-frequency animation (1 client ×4 buffers, 2000 frames, warm 8) | monolithic_control | 2000 / 59.9 ms | 33,362.5 fps | 38.34 (12.31 + 26.03) | 93.0/130.1 | 0.250/0.002 | 4,264 | 10 |
| workload3 high-frequency animation | split_arena | 2000 / 32.0 ms | 62,505.4 fps (**1.87×**) | 41.76 (13.13 + 28.63) | 100.4/343.9 | 0.575/0.003 | 5,324 + 4,880 | 12 + 5 |
| workload4 occluded hidden bottom (2 clients: bottom 4 / top 1 buffers, 1500 hidden frames, static opaque top, warm 4) | monolithic_control | 1500 / 21.9 ms | 68,492.4 fps | 25.30 (12.98 + 12.33) | 37.8/54.2 | 0.361/0.001 | 4,204 | 12 |
| workload4 occluded hidden bottom | split_arena | 1500 / 23.8 ms | 63,025.7 fps (**0.92×**) | 28.26 (13.23 + 15.03) | 79.7/115.0 | 1.239/0.003 | 4,492 + 3,720 | 14 + 5 |
| workload5 static desktop idle (400 ms) | monolithic_control | 0 | — | server/worker CPU 0 ns = 0.0 µs/s | — | 0/0 | 3,620 | 8 |
| workload5 static desktop idle | split_arena | 0 | — | server/worker CPU 0 ns = 0.0 µs/s | — | 0/0 | 3,536 + 3,276 | 10 + 5 |

- **Workload4 semantics:** both modes verify the output header `seq` and pixels
  are unchanged for hidden updates, client callbacks and buffer releases occur
  exactly once, accepted connection IDs are preserved, and
  `arena_retiring_slots=0`. (Full-output oracle is enforced in the
  corresponding integration tests and in the monolithic/direct controls.)
- **Workload6 concurrent recovery and rendering (split arena only):**
  clients=2, buffers=4, frames_before=20, frames_after=20, warm=4; pre
  56,540.3 fps (0.4 ms), post 33,807.5 fps (0.6 ms); epoch 1→2, workers_spawned
  1→2; authority detect 0 µs, detect→running 523 µs, kill→verified output
  0.6 ms; final pixels match oracle, accepted_connections=2 (IDs 1,2),
  stale/duplicate/rejected 0, `arena_retiring_slots=0`. Monolithic control
  reports `recovery=N/A reason=in_process_presenter_has_no_recoverable_worker`.
- **Absolute CPU/tail tradeoff:** pipelined throughput advantage is 1.60–1.87×
  on the 2-CPU lab, while split total CPU/frame is 8.9–11.7% higher
  (workload2 33.60→37.20, workload3 38.34→41.76, workload4 25.30→28.26) and
  tail latency is higher; the occluded hidden workload shows no split
  throughput advantage (0.92×); idle CPU is zero on both paths. The monolithic
  control has no recovery. Still software SHM headless only; default transport
  remains `copy`; no GPU/DRM.

### Saturation and backpressure (`workload7`, newest `bench-1798181558`)

`attempts=80`, `MAX_IN_FLIGHT=64` (`accepted 64`, `rejected 16`, max
in-flight observed 64), `recv_pause`, `stall_ms=5000`, `retire_ms=3000`,
4 buffers, final output verified:

| Transport | workers_spawned | worker_restarted | Authority FDs (base/peak/end) | Worker FDs (base/peak/end) | Authority RSS KiB (base/peak/end) | Drain after resume | Arena free (end) |
|---|---:|---:|---|---|---|---:|---:|
| copy | 2→2 | 0 | 12/75/12 | 5/6/5 | 3,696/3,984/3,984 | 2.0 ms | 0 |
| arena | 2→2 | 0 | 12/12/12 | 5/5/5 | 3,688/8,920/8,920 | 1.7 ms | 67,031,040 |

Without the outbound queue this scenario restarted the worker
(`WouldBlock` was treated as a protocol failure); with the queue the epoch
stayed intact and the bound held. `net.unix.max_dgram_qlen=10` in the lab
means the paused worker's receive queue fills around the 11th authority send.

### Isolated primitive timings (`workload8`, release, 100,000 iterations)

Isolated in-process primitives only — **not** end-to-end frame latency. Values
are mean/p50/p99 ns:

| Primitive | mean | p50 | p99 |
|---|---:|---:|---:|
| `session_core_commit_running` | 58.3 | 60 | 71 |
| `session_core_worker_presented_running` | 47.9 | 50 | 61 |
| `ipc_encode_message_into_present` | 22.7 | 20 | 40 |
| `ipc_decode_message_present` | 29.6 | 30 | 31 |
| `arena_slot_allocator_alloc` | 36.5 | 40 | 41 |
| `arena_slot_allocator_free` | 37.7 | 40 | 50 |
| `damage_rect_union_clip` | 23.0 | 20 | 31 |

### What this record proves

1. **Damage composition matches the full-frame oracle and stays conservative.**
   Five software unit tests cover Rect helpers, occlusion qualification (only
   valid non-empty opaque XRGB covering the clipped damage; ARGB/malformed
   never opaque), incremental-vs-full parity across moves/resizes/negative and
   out-of-bounds layers/malformed layers, XRGB row-copy alpha forcing, and
   removal clearing only the damage rect. Two integration tests run on both
   copy and arena: `occluded_update_preserves_output_and_completion_then_removal_reveals`
   and `worker_recovery_full_recomposes_occluded_scene_then_incremental_damage`.
   `Hello`/`HelloArena` invalidate history and force full recomposition
   including empty background; direct and monolithic controls verify the same
   semantics (monolithic skips output publication/frame-seq increment for fully
   occluded updates, matching the worker).
2. **Hidden updates complete without phantom output.** A fully occluded update
   updates layer state, completes the client callback and releases its buffer
   exactly once, preserves connection IDs and leaves the output header `seq`
   and pixels unchanged; removal always completes and reveals only when
   visible.
3. **Outbound backpressure is bounded and does not kill the epoch.** The FIFO
   queue caps at 256 messages with owned descriptors, applies bookkeeping only
   on actual socket send, drains in the loop and on `POLLOUT`, clears on epoch
   failure/retire/cleanup, and keeps the stall deadline unchanged. Saturation
   copy+arena passes at 64 in-flight with no worker restart, bounded FDs/RSS and
   short drain; the previous behavior restarted the worker.
4. **Pipelined workloads show a real throughput advantage from parallelism,**
   1.60–1.87× on 2 CPUs, with higher total CPU/frame (8.9–11.7%) and tail
   latency; occluded hidden updates have no split advantage (0.92×); static
   idle is zero CPU on both; concurrent recovery restores and continues
   rendering with epoch 1→2 and verified output. Monolithic is an in-process
   control with no recovery and is not a session mode.
5. **Measurement has limits and open targets.** Damage composition is ~70–71%
   cheaper vs the `-80%` target; metadata primitives are 22–60 ns isolated; the
   split CPU budget is still **FAIL** (arena +16.0%, copy +43.3%, mapped
   +77.7%; split CPU remains higher than monolithic); the **100,000-recovery
   court is still NOT RUN** (101 seeds × copy/arena only) and a **shared-memory
   IPC ring is NOT INTRODUCED**. All evidence is bounded software SHM headless;
   no GPU/DRM/KMS/VKMS, physical presentation, lock/input or Omarchy-shell
   claim.
6. **Suite totals:** 70 tests = 34 unit + 8 bench + 1 faults + 8 hostile + 19
   integration; fault court PASS 101/101 copy and 101/101 arena; bench PASS 8
   tests; fmt/clippy PASS.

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

- **Performance targets not met:** the newest release run measures split copy
  **+43.3%** CPU/frame (61.92 vs monolithic 43.22 µs), split mapped **+77.7%**
  (76.81) and split arena **+16.0%** (50.13); all still miss the provisional 5%
  split CPU budget and the `-20%` target. Damage composition is ~70–71% cheaper
  than full composition (latest 19.80→5.66 µs; P6 19.58→5.94) but still misses
  the `-80%` research target, and output publication adds a separate ~5.6–5.7
  µs for visible frames. Pipelined workloads show a 1.60–1.87× throughput
  advantage on the 2-CPU lab from client/authority/worker parallelism, while
  total split CPU/frame remains 8.9–11.7% higher and tail latency is higher;
  occluded hidden updates show no split advantage (0.92×). The residual is IPC
  round trip, worker process scheduling, composition and output writes; all
  paths still copy 76,800 snapshot bytes per frame.
- **Not yet implemented from the latest performance direction:** shared-memory
  IPC ring (explicitly **NOT INTRODUCED**); 100,000-recovery extended court
  (**NOT RUN**, still 101 seeds × copy/arena); asynchronous/multi-worker
  scheduling beyond the current two-process 2-CPU work; deliberate resumed
  retired workers at every ownership transition (one retired-worker resume case
  is covered); GPU/accelerated damage composition. Done in these commits:
  multi-client pipelined workload court, damage-based composition with
  occlusion/row-copy and oracle, persistent frame composer, bounded outbound
  backpressure queue, isolated primitive timings.
- **No IPC ring byte budget:** authority→worker backpressure is a bounded
  256-message FIFO holding owned descriptors until send or epoch cleanup;
  there is still no shared-memory IPC ring or ring byte budget. Messages remain
  bounded by 64 KiB/fd/in-flight/callback counters and the unchanged stall
  deadline; SHM snapshot copy is synchronous in Wayland dispatch.
- **In-process presenter is benchmark-only:** it mirrors the worker's damage,
  occlusion and full-recomposition rules and skips output publication for
  fully occluded updates, but has no recovery; it exists only to isolate split
  overhead fairly and must not be advertised as a session/recovery mode.
- **Not implemented:** GPU/DRM/KMS/VKMS, DMA-BUF import/leases/fences/direct
  scanout, presentation-time, fractional scale, multi-output/hotplug,
  seat/input, popups/subsurfaces semantics, layer-shell, session-lock, idle,
  portals, capture, Xwayland, IME/accessibility, shell adapter, diagnostic/
  model process.
- **Sparse Omarchy fixture:** upstream tests use Python/Node and were NOT RUN;
  `./lab/run omarchy` SKIP, G4 open.
- **Measurement uncertainty:** single-headless-machine runs per invocation;
  release runs vary modestly between re-runs of the same HEAD (for example
  workload2 split 66,890.8 vs 67,270.0 fps, P6 arena 50.72 vs 50.13 µs, arena
  saturation RSS 8,920 vs 8,956 KiB); child/server CPU now uses high-resolution
  `/proc/<pid>/task/*/schedstat` with 10 ms tick cross-check over 5000 frames;
  fault `kill_to_verified_ms` has 2 ms polling granularity; `detect_us`
  includes barrier hold for planted faults. Isolated primitive timings
  (`workload8`) are not end-to-end latencies.
- **Miri:** NOT RUN (no Miri in pinned image). **External coverage-guided
  fuzzing:** NOT RUN (bounded deterministic decoder fuzz in unit tests).
  **Hardware/VM/VKMS/DRM/lock/input courts:** NOT RUN / NOT IMPLEMENTED.
  **100,000-recovery court:** NOT RUN (101-seeded court only).
  **Shared-memory IPC ring:** NOT INTRODUCED.
- **Passing 101 seeded recoveries is not proof of all interleavings.**

## Next steps

1. Reduce the remaining split CPU/frame (IPC round trip, worker scheduling,
   output write) and re-measure on larger frames and the accelerated path;
   only introduce a shared-memory IPC ring if measurements justify it. Keep
   the monolithic control and oracle parity checks in any change.
2. Extend the fault court toward 100,000 seeded recoveries and add deliberate
   retired-worker resume at every ownership transition; broaden
   backpressure/concurrent recovery stress within bounded runtime.
3. Execute M2 Step 0 from `docs/accelerated-recovery.md` (pinned accelerated
   image + compile-only seam probe, then feature-gated nested/software-GL
   worker) before any R2/R3 claim.
4. Implement the bounded structured diagnostic journal and M1 seat/input /
   broader xdg-shell semantics with executable courts.
