# Evidence ledger (M0 + post-review iterations)

> **Archive pointer (D160):** Historical references below to `README.md` refer
> to the former detailed README, now preserved unchanged as
> `docs/evidence-ledger.md`; the current concise overview is the root
> `README.md`.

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
  pinning), `667438e` (extended 100,000-recovery court with deterministic
  shards, duration cap, long-lived sessions, one-shot completion-fault
  consumption fix and test-only `arm-output-fault` hook), `c8b68d2`
  (M2 Step 0: pinned accelerated lab image adding Mesa/GBM, libdrm,
  seatd/libseat, libglvnd, systemd-libs/libudev and libinput, plus a
  non-default compile-only Smithay seam probe and authority-boundary test),
  `333e6d4` (M2 step (a): non-default `accelerated-gl` software-GL worker
  import/compose/readback experiment, neutral presenter mode, shared fault
  semantics and 101-recovery court; still no hardware acceleration/scanout or
  R2/R3 claim), `d56f290` (docs: extended 100,000-recovery court re-run on the
  GL-refactored tree; counts identical to `667438e`, lower baseline RSS), and
  the uncommitted working tree adding the read-only feature-gated EGL/
  software capability probe (`src/backend/egl_probe.rs`, `pikes egl-caps`,
  `./lab/run egl-caps`, 4th authority-boundary test); then `c18a0aa` (lab:
  QEMU TCG guest harness, pinned immutable guest artifacts, `drm-image`
  network phase, offline `drm-court`, feature-gated DRM/VKMS capability probe
  and `-m2-drm` image) and `846f1fe` (guest VKMS/virtio-gpu 9-item DRM recovery
  court: ownership, DMA-BUF lifetime, explicit sync, quarantine, seeded
  recoveries); and the current working tree adds dead-epoch quarantine
  reclamation-on-reap-plus-evidence, exhaustion/fault coverage, count bound
  `1..=4096`, guest/container timeouts 300/360 s and a 500-recovery sustained
  seeded campaign, plus the non-default guest-only `drm-smithay-seam` M2(c)
  experiment (Smithay `DrmDevice`/`GbmDevice`/`EGLDisplay`/`GlesRenderer`/
  `DrmCompositor` driven from a replaceable guest worker on virtio-gpu + VKMS,
  with a VKMS writeback pixel oracle and one kill/reacquire cycle). Still no
  physical GPU/seat/lock/production DRM worker or R2/R3. HEAD `cfac67b` then
  integrates the bounded guest session court (D36: real guest Wayland client →
  persistent authority → replaceable guest DRM worker → VKMS writeback
  oracle) and re-verifies the 100,000-recovery extended court on that tree
  (**100,000/100,000**, counts identical to `667438e`/`d56f290`, artifacts
  `faults-extended-1798217283`/`1798217415`/`1798217539`/`1798217663`; record
  below).
- **Toolchain:** `rustc 1.100.1 (20ddd0171 2026-11-25)`, `cargo 1.100.1
  (3acc79c0c 2026-11-05)` (Arch `rust 1:1.100.1-2`), clippy/rustfmt present,
  no Python, no Node.
- **Image:** current M2-drm guest-lab image
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m2-drm`, id
  `sha256:2091d47ba2ff8a729145baad422e417593a34fa7729381a7ebf5710f883d6441`,
  base `archlinux@sha256:ff915a70e9b20e35d4bd0b596df4d5955ad252c3df03b9fcc8f71890ea5ae334`,
  Arch snapshot `2026/12/20`, package manifest sha256
  `b56d0248c590beffeab73aa1f5ea4b40143e46d5c7c17b1fc4ff1fc85d16d38c` (223
  packages incl. QEMU `11.1.4-1`, no python/`llvm-lit`). The M2 Step 0 `-m2`
  image (`sha256:20019923c17bb29e4c5e81312464ab11b9bdaff4c3659698e9ff1cff205dddf6`,
  190 packages, manifest sha256
  `a1b3ff37cfae18c812b1fea39a90e7a6562a476a8e293d1f2cfa46a635b959de`),
  records through `333e6d4`/`d56f290`, and the superseded 168-package image
  `pikes-lab-omarchy:4.6.3-arch2026-12-20` (id
  `sha256:4326102d33bd93cff3452c8692d4c0e15bc91d7b9e279d308b6406fe220fbf9f`,
  manifest sha256
  `7bd97da8792c34ad666a76e0097cbcc2e89fdf8a5d33a9efe6e94d2f12f68c4c`) are
  historical.
- **Upstream refs:** Omarchy `v4.6.3` commit
  `470ba00c2fc246eaa5903863d9a81c48225687e1` (sparse fixture at
  `/usr/share/omarchy`); Smithay `0.7.1`; wayland-server/client `0.31.14`;
  wayland-protocols `0.32.8`; wayland-backend `0.3.17`. See
  `docs/upstreams.md`, `docs/smithay-seam.md`, `docs/accelerated-recovery.md`.
- **Target/backend:** bounded headless lab container; software SHM worker
  (copy transport default; mapped and arena transports selectable for
  ablation/evaluation) or benchmark-only in-process presenter; double-buffered
  checksummed 320×240 output; per-epoch output descriptor with atomically
  published symlink and epoch-establishment guard. M2 Step 0 added a
  compile-only seam probe behind the non-default `accelerated-seam` feature;
  M2 step (a) adds a non-default `accelerated-gl` nested software-GL worker
  (Mesa surfaceless llvmpipe, no hardware acceleration); the working tree adds
  a read-only `accelerated-gl` EGL/software capability probe
  (`./lab/run egl-caps`); `c18a0aa`/`846f1fe` add a non-default `drm-court`
  `c18a0aa`/`846f1fe` add a non-default `drm-court`
  QEMU TCG guest harness with a synthetic/virtual-kernel DRM capability probe
  and a 9-item VKMS/virtio-gpu recovery court; the working tree adds a
  non-default `drm-smithay-seam` guest-only Smithay DRM stack seam experiment
  (`./lab/run drm-smithay-seam`).
- **Synthetic guest evidence scope:** all QEMU TCG guest results are
  **SYNTHETIC VIRTUAL-KERNEL** evidence (VKMS + virtio-gpu); TCG guest/container
  timings are recorded separately from native performance. There is still no
  physical GPU/DRM/seat/lock path or production DRM worker; M2(b)/(c)/Hardware
  court remain BLOCKED for physical/production evidence (see
  `docs/m2-hardware-plan.md`).
- **Environment topology:** Docker 29.1.5, cgroup v2; `doctor` verifies 4 GiB
  RAM, zero swap, 2 CPUs, 256 PIDs, user 1000:1000, no-new-privileges,
  seccomp 2, caps 0, `--network=none`, host display/session env unset,
  private `XDG_RUNTIME_DIR=/lab/run`.

## Record: working tree on `2b17c31` (measured split-arena/shared CPU reductions, D37)

- **Scope:** focused CPU optimization of the measured software SHM hot paths,
  with recovery invariants unchanged. Accepted changes: (A) aligned 8/4-byte
  volatile word row copy in `src/arena.rs`/`src/session/mod.rs` (byte fallback
  for unaligned rows; volatile-only reads preserved); (B) composition fast paths
  in `src/backend/software.rs` (skip background when a valid opaque XRGB layer
  covers the clipped damage, 16/4-byte background fill, masked `u128`/`u32`
  XRGB row copy forcing alpha `0xFF`; same path in the full oracle); (C)
  `FrameWriterState` cached single-writer output publication in
  `src/output.rs` used by worker/in-process/direct (validates file/slot once,
  alternates slots, no per-frame `fstat`/header `pread`); (E)
  `drain_current_worker` processes one queued worker message per level-triggered
  `poll` wakeup instead of an extra `EAGAIN` receive. Attempted and reverted as
  neutral within noise: fdless `send`/`recv` IPC path, worker stack-array layer
  views, arena-retire allocation reuse, fixed poll-set arrays. No IPC/protocol
  format change, no arena retirement/epoch rule change, no output contract or
  recovery state-machine change, no new dependency, `copy` remains default and
  no shared-memory IPC ring was introduced. Full design/alternatives are D37.
- **Backend/scope:** bounded headless Docker lab, software SHM worker, one
  fixed 320×240 headless output, 1×160×120 XRGB fixture, 76,800 snapshot bytes
  per frame (77,824-byte page-rounded arena slot), 2 CPUs, release benchmark
  profile. **Software SHM headless only — no GPU/DRM/KMS, physical presentation,
  lock/input or LLM claim.**

### Commands and results

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run doctor` | **PASS** | 4 GiB/zero swap/2 CPU/256 PID, isolation, pinned image/toolchain/Omarchy fixture, no Python. | `doctor-1798217969` |
| `./lab/run fmt-fix`, `fmt`, `clippy` | **PASS** | Formatting applied; `cargo fmt --all -- --check` and default `cargo clippy --locked --offline --all-targets -- -D warnings` exit 0. | `fmt-fix-1798218893`, `fmt-1798218893`, `clippy-1798218894` |
| `./lab/run test` | **PASS** | **105 passed + 1 ignored**: 48 lib, 8 `authority_boundary`, 8 bench, 1 faults, 8 hostile, 7 input, 21 integration, 4 journal; ignored `faults_extended`. Includes new word-volatile row-copy and cached-writer parity tests; incremental/full damage oracle tests green. 25 s, peak 625,635,328 B, `oom_kill=0`. | `test-1798218897` |
| `./lab/run faults` | **PASS** | **101/101** recoveries copy and **101/101** arena; seed `0x50696b6573210001`, 63 iterations. Copy: FD 12/12, RSS 5,440→5,440 KiB (+0); arena: FD 12/12, RSS 5,500→5,504 KiB (+4), `arena_retiring_slots=0`; recover_running p50 1,208/1,107 µs, detect p95 2,243/2,239 µs, kill→verified p50 2 / p95 27 ms. 2 s. | `faults-1798218922` |
| `./lab/run faults-extended --shard 0 --shards 100 --timeout 300` | **PASS** | Bounded extended-court smoke: **1000/1000** recoveries across all seven courts; all `status=PASS`, `remaining=0`; static/continuous/concurrent/retired-resume(arena reuse)/backpressure/output-failure/mixed-adversarial; max FD 15, max RSS growth/span 112 KiB (mixed), `arena_retiring_max=2`, `reader_epoch_max=65`; test wall 4.875 s. Full 100,000-recovery court NOT RUN (no recovery state-machine/ownership change; this shard smoke plus 101×2 fault court cover the drain change). | `faults-extended-1798218961` |
| `./lab/run seam` | **PASS** | Shared production worker/session/output/composition modules changed, so seam re-run: accelerated-seam clippy + 1 probe + 8 authority-boundary tests. | `seam-1798218927` |
| `./lab/run gl-seam` | **PASS** | Shared composition/output/worker modules changed: accelerated-gl clippy + 1 `gles_worker` + 1 `egl_probe` + 8 authority-boundary + 5 release `accelerated_gl` tests (27 s). | `gl-seam-1798218932` |
| `./lab/run bench` (fresh baseline, 3 samples) | **PASS (8 tests); split CPU budget FAIL** | Same checkout/config immediately before optimization: monolithic median 42.85 (42.69/42.85/44.50), split arena median 50.98 (50.72/50.98/51.78), copy 63.31, mapped 78.98, direct 19.60 µs/frame; relative overhead median 18.8% (16.3–19.0%). | `bench-1798218799`, `bench-1798218809`, `bench-1798218813` |
| `./lab/run bench` (optimized, 5 samples) | **PASS (8 tests); split CPU budget FAIL** | Monolithic median 33.68 (range 32.83–34.49), split arena median 39.06 (38.69–39.53), copy 53.11, mapped 68.38, direct 14.48 µs/frame; relative overhead median 17.4% (13.3–17.9%); per-process arena authority median 11.78 + worker 9.16 µs/frame. | `bench-1798218819`, `bench-1798218829`, `bench-1798218832`, `bench-1798218834`, `bench-1798218837` |

### Stage profile before optimization (temporary opt-in profiler, artifact `bench-1798218149`)

Release serial frame, process CPU per frame (instrumentation inflates absolute
values; contributions only):

| Stage | Monolithic server (`profile`, 5,200 frames) | Split arena authority | Split arena worker |
|---|---:|---:|---:|
| snapshot total / copy | 8.95 / 8.29 µs | 8.51 / 8.35 µs | — |
| composition | 6.06 µs (in-process) | — | 6.23 µs (occlusion views 0.05) |
| output publication | 7.39 µs | — | 7.05 µs |
| send `PresentArena` (encode+sendmsg) | — | 0.81 µs | — |
| receive worker message (2 calls: msg + `EAGAIN`) | — | 1.98 µs | 1.78 µs (blocking recv CPU + decode) |
| handle `Presented` (shadow ack 0.10 + dispatch 0.29) | — | 0.48 µs | — |
| completion send | — | — | 0.82 µs |
| flush clients | 0.58 µs | 1.29 µs (2 flushes) | — |

### Per-optimization ablation (all release, same container config, serial bench)

| Step | Runs (artifacts) | Monolithic µs/frame | Split arena µs/frame | Result |
|---|---|---|---|---|
| Baseline before A | `bench-1798217995` + fresh `1798218799/809/813` | 42.85–44.61 | 50.72–51.78 | reference |
| A: volatile word row copy | `bench-1798218285`, `1798218298` | 38.55, 38.68 | 46.45, 44.92 | accepted: ~5–6 µs/frame server reduction on both paths; micro/stage copy cost 8.3 µs |
| A+B: composition fast paths | `bench-1798218331`, `1798218343` | 35.11, 34.71 | 44.37, 41.96 | accepted: micro full 19.5→5.8 µs, damage 5.6→3.8 µs; ~3 µs/frame |
| A+B+C: cached output writer | `bench-1798218384`, `1798218397` | 32.52, 31.35 | 39.92, 38.92 | accepted: micro write 6.0→4.5 µs; ~2–3 µs/frame |
| +D fdless IPC (reverted) | `bench-1798218464`, `1798218476` | 30.95, 31.59 | 38.80, 39.83 | neutral within noise; reverted |
| +F1 stack views (reverted) | `bench-1798218512` | 32.77 | 39.07 | neutral; reverted |
| +F2 arena-retire reuse (reverted) | `bench-1798218529` | 31.81 | 39.05 | neutral; reverted |
| +G fixed poll arrays (reverted) | `bench-1798218591/8603/8606` | 30.92–33.23 | 39.31–41.60 | neutral; reverted |
| +E one-message worker drain | `bench-1798218616`, `1798218626`; final `1798218819…837` | 30.92, 33.01; median 33.68 | 37.93, 38.49; median 39.06 | accepted: removes measured `EAGAIN` recv; combined split-only server delta fell from ~5.0 to ~2.4 µs/frame |

### Fresh back-to-back serial benchmark (same checkout/config, 2 CPU, release, 5 samples optimized / 3 baseline)

| Path | Baseline median (range) µs/frame | Optimized median (range) µs/frame | Change | Relative overhead vs monolithic (baseline → optimized) |
|---|---:|---:|---:|---|
| Direct (no Wayland) | 19.60 (19.54–20.26) | 14.48 (14.30–14.72) | −26.1% | — |
| Monolithic Wayland control | 42.85 (42.69–44.50) | 33.68 (32.83–34.49) | −21.4% | reference |
| Split copy (+fd/frame) | 63.31 (62.20–64.47) | 53.11 (52.23–54.11) | −16.1% | +47.7% → +57.7% (median ratios 56.0%) |
| Split mapped (+fd/frame) | 78.98 (78.34–79.95) | 68.38 (66.70–69.14) | −13.4% | +84.3% → +103.0% (median ratios 103.2%) |
| Split arena (0 fd/frame) | 50.98 (50.72–51.78) | 39.06 (38.69–39.53) | −23.4% | +18.9% → **+17.4%** (range 13.3–17.9%) |

- **Split arena movement:** client CPU median 18.10 (17.87–18.38) vs
  monolithic 15.24 (14.83–15.59); server (authority+worker) median 20.88
  (20.64–21.45) = authority 11.78 (11.66–11.90) + worker 9.16 (8.84–9.55) vs
  monolithic server 18.44 (18.00–19.04). `minflt=0`, `arena_allocations=5200`,
  `arena_retiring_slots=0`, `ipc_fds=0`, authority 12 FDs, worker 5 FDs / 1
  thread. Volatile context switches remain 3/frame server-side (15,000) vs
  1/frame monolithic (5,000).
- **Budget verdict:** the original **absolute** 5% figure (~46.47 µs/frame from
  the 44.26 baseline) is met by absolute CPU (arena median 39.06 µs/frame), and
  monolithic is below the 35.41 µs stretch target; the **relative**
  `split_cpu_budget_5pct` line remains **FAIL** at 17.4% median (13.3–17.9%).
  At the optimized baseline the 5% allowance is only ~1.68 µs/frame, while the
  serial single-buffer client alone pays ~2.86 µs/frame extra CPU for the
  separate release-before-completion flush/wakeup; server split-only delta is
  ~2.44 µs (IPC send/recv, completion round-trip, extra flush/shadow). Even a
  zero-cost server transport cannot meet 5% on this serial workload without
  changing client release/callback batching semantics, which was rejected.
- **Pipelined workloads (median of optimized 5 runs, release):** workload2
  multi-client pipelined split 77,233.9 fps vs monolithic 64,738.8 fps
  (**1.19×**, was 1.60–1.73×) with total CPU 29.53 vs 25.60 µs/frame;
  workload3 high-frequency animation split 73,083.5 vs 50,331.4 fps
  (**1.43×**, was 1.87–1.92×), CPU 33.19 vs 28.54 µs/frame; workload4 occluded
  hidden split 73,731.1 vs 72,920.0 fps (**0.99×**, was 0.92–0.93×), CPU 25.41
  vs 22.64 µs/frame; workload5 static idle 0 CPU/0 ctx on both; workload6
  concurrent recovery split arena epoch 1→2, detect 25 µs, detect→running
  504 µs, kill→verified 0.6 ms, accepted connections 2 (IDs 1,2), stale/dup 0,
  `arena_retiring_slots=0`, final pixels oracle-verified. Workload7 saturation
  copy/arena PASS (`attempts=80`, accepted 64/rejected 16, `max_in_flight=64`,
  `workers_spawned` 2→2, `worker_restarted=0`, copy authority FDs 12/75/12,
  arena 12/12/12, drain 2.1/1.6 ms, `arena_free_bytes=67,031,040`). Workload8
  primitives unchanged within noise (`session_core_commit_running` 57.3,
  `worker_presented_running` 49.4, `ipc_encode` 22.3, `ipc_decode` 29.4,
  `arena_alloc/free` 37.6/37.6 ns mean).
- **Microbenchmarks (optimized 5-run medians/ranges; release, 20,000 ops):**
  full compose 5.36 (5.20–5.73) vs baseline 19.55 (19.52–19.67); damage compose
  1.31 (1.30–1.46) vs 5.63 (5.63–5.82); write_frame 4.85 (4.67–6.28) vs 5.62
  (5.53–6.92); damage+write 6.17 (6.07–6.71) vs 11.49 (11.44–11.73) µs/op.
  Output publication remains full-frame; no partial output path exists.

### What this record proves

1. **Measured shared bottlenecks moved:** the serial server CPU reduction comes
   from snapshot row copy, composition (masked XRGB row copy, opaque background
   skip, chunked fill), cached output publication, and removal of the per-frame
   `EAGAIN` worker receive. Both monolithic and split paths were optimized
   equivalently; direct/microbench controls show the same reductions, so the
   comparison remains same-backend and same-workload.
2. **Oracle/ownership/recovery invariants preserved:** word-volatile copy copies
   identical rows for aligned/4-byte/odd cases; masked XRGB and opaque background
   skip pass incremental-vs-full oracle, occlusion, alpha-forcing and
   remove/recovery integration tests; cached writer alternates slots and matches
   stateless publication; arena slot retirement/shadow/epoch rules and IPC
   format are unchanged; `faults` 101/101 on both transports, 1000/1000 bounded
   extended shard smoke across all seven courts, `test` 105 passed + 1 ignored,
   default + feature seams (`seam`, `gl-seam`) pass.
3. **Honest limits and remaining gap:** still software SHM headless only; no
   GPU/DRM/KMS/physical presentation, lock/input, or LLM claim. The relative
   5% split CPU budget remains **FAIL** (median 17.4%, range 13.3–17.9%); the
   residual is dominated by the split process boundary (server ~2.4 µs plus the
   single-buffer client's extra release wakeup ~2.9 µs) and cannot reach 5% on
   this serial workload while preserving release-before-completion delivery.
   Pipelined throughput advantage narrowed (1.19×/1.43×/0.99×) because shared
   work became faster; absolute CPU and direct CPU fell ~21–26%. Copy/mapped
   relative overhead rose (shared baseline shrank; per-frame descriptor transfer
   unchanged). Full 100,000-recovery court NOT RUN (no recovery state-machine
   change); `gl-seam` and `seam` were run because shared production modules
   changed.

## Record: cfac67b (extended 100,000-recovery court re-run after guest DRM session court integration)

- **Scope (2026-12-25, HEAD `cfac67b`):** re-ran the full bounded lab court on
  current tree after integration of the guest DRM session court. The commit's
  change on the default path is limited to the neutral `PresenterMode::Guest`
  enum/label selector in `src/session/mod.rs` (4 lines) and feature-gated guest
  modes/dispatch in `src/main.rs`; the new guest DRM modules are cfg-gated
  behind non-default `drm-session-court`, so the default software/SHM
  authority/worker, recovery, snapshot/arena and IPC paths are unchanged. No
  code changes were made for this re-run; the `667438e` and `d56f290` baseline
  records were not rewritten.
- **Backend/scope:** bounded headless Docker lab, software SHM worker, one
  fixed 320×240 headless output, 1×160×120 XRGB fixture, 76,800 snapshot bytes
  per frame (77,824-byte page-rounded arena slot), 2 CPUs, container image
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m2-drm` (id `sha256:2091d47b…`).
  **Software SHM headless evidence only — synthetic input was not involved; no
  physical GPU, DRM/KMS/VKMS scanout, seat/master reacquisition, device loss or
  R2/R3 claim.** The extended court is separately invoked and not part of
  routine `./lab/run test`.
- **Build used:** release profile default (`--release`, `Cargo.lock` locked,
  offline, 2 Cargo jobs); `faults_extended` binary
  `/lab/target/release/build/pikes/fdd702fc2983c639/out/faults_extended-fdd702fc2983c639`
  built from `pikes v0.0.0` (6.65 s) with `rustc 1.100.1 (20ddd0171
  2026-11-25)`; `Cargo.lock` sha256
  `a2a6bba40c6e3a1124c43d9218983546ea1349970b0cb7e4d51459fc6fe78f42`.

### Commands and results (all exit 0, `timed_out=no`, no OOM)

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run doctor` | **PASS** | 4 GiB/zero swap/2 CPU/256 PID, isolation, image pin `sha256:2091d47b…`, rustc 1.100.1, Omarchy fixture and no-Python verified. | `doctor-1798217241` |
| `./lab/run fmt`, `./lab/run clippy` | **PASS** | `cargo fmt --all -- --check` and default-feature `cargo clippy --locked --offline --all-targets -- -D warnings` exit 0. | `fmt-1798217244`, `clippy-1798217244` |
| `./lab/run test` | **PASS** | **103 passed + 1 ignored**: 46 lib, 8 `authority_boundary`, 8 bench, 1 faults, 8 hostile, 7 input, 21 integration, 4 journal; ignored `faults_extended`. 32 s, peak 55,308,288 B, `pids.peak=13`, `oom_kill=0`. | `test-1798217246` |
| `./lab/run faults` | **PASS** | **101/101** seeded recoveries on copy and **101/101** on arena; seed `0x50696b6573210001`, 63 iterations. Copy: FD 12/12, RSS 5,376→5,376 KiB (+0); arena: FD 12/12, RSS 5,492→5,496 KiB (+4); 2 s, peak 24,391,680 B, `pids.peak=8`, `oom_kill=0`. | `faults-1798217278` |
| `./lab/run faults-extended --shard 0 --shards 4 --timeout 900` | **PASS** | 25,000/25,000; test wall 121,651 ms; container 129 s (incl. 6.65 s release compile); peak 299,491,328 B; `pids.peak=34`; `oom_kill=0`, `docker_oom_killed=false`. | `faults-extended-1798217283` |
| `./lab/run faults-extended --shard 1 --shards 4 --timeout 900` | **PASS** | 25,000/25,000; test wall 121,651 ms; container 121 s; peak 54,968,320 B; `pids.peak=9`; `oom_kill=0`, `docker_oom_killed=false`. | `faults-extended-1798217415` |
| `./lab/run faults-extended --shard 2 --shards 4 --timeout 900` | **PASS** | 25,000/25,000; test wall 121,653 ms; container 122 s; peak 55,341,056 B; `pids.peak=9`; `oom_kill=0`, `docker_oom_killed=false`. | `faults-extended-1798217539` |
| `./lab/run faults-extended --shard 3 --shards 4 --timeout 900` | **PASS** | 25,000/25,000; test wall 121,460 ms; container 121 s; peak 54,804,480 B; `pids.peak=9`; `oom_kill=0`, `docker_oom_killed=false`. | `faults-extended-1798217663` |

- **Extended court totals:** **100,000/100,000** recoveries; per-court static
  snapshots 20,000, continuous updates 20,000, concurrent multi-client 20,000,
  retired/resume-arena-reuse 10,000, IPC backpressure saturation 10,000,
  output-establishment failures 10,000, mixed adversarial 10,000; 32 sessions;
  test wall **486,415 ms** (~486.42 s = 8m06.4s) = shard walls 121,651 +
  121,651 + 121,653 + 121,460 ms; container durations 129/121/122/121 s; 0
  timeouts/OOM.
- **Invariants expected == observed (receipt sums across all four shards; 0
  mismatched fields):** `workers_spawned` 113,793; `restarts` 123,793;
  `spawn_refusals` 10,000; `output_failures` 10,000; `rejected_commits` 10,000;
  `stale_rejected` 10,734; `duplicates_ignored` 1,602; `accepted_connections`
  1,580; `pixel_checks` 263,891; `commits_observed` 770,028; `callbacks`
  780,028; `releases` 780,028; `buffer_overwrites` 89,251. Max FD 15; max RSS
  9,276 KiB; max RSS growth/span 28 KiB (mixed adversarial and backpressure),
  others 4–8 KiB; `reader_epoch_max` 65 (backpressure; 4 retired, 1
  mixed/static); `snapshots_max` 64; `outbound_peak_max` 0; `arena_retiring_max`
  2/1. `callbacks == releases` (780,028); `commits_observed` 770,028 differs
  because the backpressure court observes 162,500 callbacks/releases against
  160,000 observed commits per shard.
- **Artifact verification note:** all counts were re-summed from the four
  `faults-extended-shard-*-of-4.json` receipts and match the run summary; the
  four receipts report `status=PASS`, `profile=release`, `max_seconds=0`, seed
  base `0x50696b65735f6578`, 25,000/25,000 each, zero remaining. Per-shard mixed
  counts vary deterministically with the per-shard seed (stale
  158/195/198/183, duplicates 421/362/419/400, spawns 3468/3433/3420/3472,
  accepted 383/409/374/386) and sum exactly to the prior totals. Tree state
  after the run: `git status --porcelain` empty; only ignored `lab/artifacts/`,
  `lab/.state/` and `target/` changed.
- **Deltas vs `667438e`/`d56f290` (baseline records kept unchanged):** every
  expected==observed invariant counter is identical to `667438e`/`d56f290`.
  Latency distributions have the same shape with ordinary run-to-run variance
  (worst-of-shards p50/p95/p99/max table below; e.g. static `recover_us` p50
  402 vs 392, output `recover_us` p50 25,597 vs 25,587 µs, backpressure
  `detect_us` p95 1,435 vs 1,403). Wall time is 486.415 s vs 482.826 s at
  `d56f290` (+3.589 s, ~0.7%) and 483.612 s at `667438e`; container peaks
  299.5/55.0/55.3/54.8 MB vs 315.9/55.0/55.2/55.6 MB, with zero OOM/timeouts.
  Baseline RSS is higher on this tree/image (non-backpressure post-warmup
  `rss_min_kib` 3,676–4,136 and `rss_max_kib` up to 4,224; backpressure max
  9,276 vs 8,208 KiB; `d56f290` observed 2,796–2,952 min and up to 3,196 max),
  while post-warmup span/growth stays 0–28 KiB everywhere (bounds 8,192 KiB
  span / 4,096 KiB growth / 2 FDs), so FD/RSS remain bounded with no unbounded
  growth. No recovery-semantics regression observed in the software/SHM
  extended court; **no hardware/DRM/X-R2/R3 claim**.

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
| Continuous | 12/12 | 8/8 | 1 | 0 | 0 | 0 / 0 | 0 / 0 | 0 / 0 | 0 |
| Multi-client | 15/15 | 4/4 | 2 | 0 | 0 | 0 / 0 | 0 / 0 | 0 / 0 | 0 |
| Retired/arena | 12/12 | 8/8 | 1 | 4 | 2 | 90,112 / 245,760 | 50,000 / 0 | 49,988 / 50,004 | 0 |
| Backpressure | 12/12 | 28/28 | 64 | 65 | 1 | 62,050,304 / 67,031,040 | 19,996 / 630,000 | 649,736 / 650,000 | 0 |
| Output failures | 12/12 | 8/8 | 1 | 0 | 0 | 0 / 0 | 0 / 0 | 0 / 0 | 0 |
| Mixed | 12/12 | 28/28 | 1 | 1 | 0 | 67,031,040 / 67,031,040 | 4,650 / 384 | 5,026 / 5,038 | 0 |

- **Retired arena invariants:** `arena_bytes=323,584`; while the retired worker
  lives, `arena_retiring_slots=2`, `snapshots=1`,
  `arena_free_bytes=90,112 = 323,584 - 3*77,824` and
  `reader_epoch_entries <= 4`; after the stale completion is rejected and the
  worker is reaped, `arena_retiring_slots=0`, `arena_free_bytes=245,760 =
  323,584 - 77,824` and `reader_epoch_entries <= 2`. Stale expected/observed
  10,000/10,000; `arena_quarantine_reclaims=50,000`; `arena_reuses=49,988`.
- **Backpressure invariants:** `arena_bytes=67,108,864` (64 MiB); at
  saturation `snapshots=64`, 64 in-flight max, `arena_retiring_slots=1`,
  `reader_epoch_entries <= 65`, occupied slots = 64 live + 1 retiring = 65 =
  5,058,560 B; `arena_free_min=62,050,304 = 67,108,864 - 65*77,824`; after
  recovery `arena_free_max=67,031,040 = 67,108,864 - 77,824`; no worker restart
  during saturation (`outbound_peak_max=0`, bounds still enforced).
- **Output-establishment invariants:** 10,000 recoveries, 10,000
  `spawn_refusals` and 10,000 `output_failures`, 20,000 restarts (two attempts
  per recovery), 10,000 successful spawns; the refused epoch never spawned a
  worker and the next epoch established a fresh output generation after the
  retained 25 ms second-attempt backoff.
- **Mixed invariants:** copy/arena sessions are long-lived (8 total);
  13,793 spawns/restarts, 734 stale rejections, 1,602 duplicate completions,
  1,544 intentional secondary connects all matched expectations exactly; no
  unexpected reconnections.

### Latencies (component-wise worst across shards; p50/p95/p99/max)

| Court | `detect_us` | `recover_us` | `kill_to_verified_ms` |
|---|---|---|---|
| Static | 0/0/0/0 | 402/466/499/1816 | 0/0/0/2 |
| Continuous | 0/0/0/0 | 426/492/526/857 | 0/0/0/1 |
| Multi-client | 0/0/0/0 | 459/529/566/1076 | 0/0/0/1 |
| Retired/arena | 12051/12053/12059/12541 | 460/549/592/887 | 14/15/15/15 |
| Backpressure | 1148/1435/1506/2334 | 462/534/571/1395 | 0/0/0/1 |
| Output failures | 0/0/0/0 | 25597/25736/25812/26057 | 25/26/26/26 |
| Mixed | 0/1106/1115/1193 | 451/1532/1576/1781 | 1/2/2/3 |

`detect_us` includes deliberate barrier holds for planted faults; output-court
recover includes the real 25 ms second-attempt backoff; `kill_to_verified_ms`
has 2 ms polling granularity. These are lab measurements only.

### Wall time and receipts

| Shard | Receipt | Test wall (s) | Container wall (s) | Recoveries |
|---|---|---:|---:|---:|
| 0 of 4 | `faults-extended-1798217283/faults-extended-shard-0-of-4.json` | 121.651 | 129 | 25,000/25,000 |
| 1 of 4 | `faults-extended-1798217415/faults-extended-shard-1-of-4.json` | 121.651 | 121 | 25,000/25,000 |
| 2 of 4 | `faults-extended-1798217539/faults-extended-shard-2-of-4.json` | 121.653 | 122 | 25,000/25,000 |
| 3 of 4 | `faults-extended-1798217663/faults-extended-shard-3-of-4.json` | 121.460 | 121 | 25,000/25,000 |
| **Total** | — | **486.415 (8m06.4s)** | — | **100,000/100,000** |

### What this record proves

- On HEAD `cfac67b` (after integrating the feature-gated guest DRM session
  court), the bounded lab's 100,000-recovery extended court passes
  100,000/100,000 across seven courts and four deterministic shards, all
  expected==observed invariants hold, FD/RSS/quarantine bounds remain flat
  (max span/growth 28 KiB), and container peak memory/OOM counters show no
  stress failure. The default suite also passes **103 passed + 1 ignored** and
  `./lab/run faults` passes 101/101 on copy and arena; the neutral
  `PresenterMode::Guest` selector does not regress the default software/SHM
  recovery semantics.

### What this record does not prove

- It is software SHM headless evidence only; synthetic input was not involved.
  It is not hardware acceleration, DMA-BUF, explicit sync, DRM/KMS/VKMS
  scanout, seat/master reacquisition, device-loss or R2/R3 recovery. It uses 32
  long-lived sessions rather than 100,000 fresh clients and does not prove all
  interleavings. The extended court is separately invoked and not part of
  routine `./lab/run test`.

## Record: working tree (integrated guest session court: real Wayland client → persistent authority → replaceable guest DRM worker → VKMS → independent writeback oracle, `drm-session-court`)

- **Scope:** feature-gated guest integration experiment only. `Cargo.toml`
  adds `wayland-client = { version = "=0.31.14", optional = true }` (same
  pinned version already in `Cargo.lock` as dev-dependency; `Cargo.lock`
  unchanged, no new crate) and
  `drm-session-court = ["drm-court", "dep:libc", "dep:wayland-client"]`;
  new `src/backend/drm_session_{court,worker,oracle,client}.rs` (all
  `#[cfg(feature = "drm-session-court")]`); neutral `PresenterMode::Guest`
  selector in `src/session/mod.rs`; guest-internal `pikes drm-session-*`
  modes and staged `mode=session-court` dispatch in `src/main.rs`;
  `lab/drm_session_court.sh`, `./lab/run drm-session-court`,
  `lab/manifest.env` session defaults; `tests/authority_boundary.rs` gains an
  8th gating test and excludes the four modules from the other reference loops.
  Production authority/core/ipc/output/ctl remain free of DRM/EGL/GBM/seat
  tokens; the immutable guest image and `lab/guest.lock` are unchanged.
  **All evidence is synthetic virtual-kernel (VKMS card0 + virtio-gpu card1/
  renderD128 in QEMU TCG); no physical GPU, real scanout, seat/logind/VT/lock,
  production DRM backend promotion, protocol-level dmabuf/syncobj or R2/R3.**
- **Joined path:** real separate `wayland-client` SHM process (160×120
  xdg_toplevel, deterministic A/B patterns, frame callbacks/releases, SHM
  overwrite after release without commit, never reconnects) → persistent
  production `pikes session --presenter guest --snapshot-transport copy
  --worker-stall-ms 30000 --worker-retire-grace-ms 3000` serving a real guest
  Wayland socket → authority's existing `spawn_worker` spawning `pikes worker
  --presenter guest` over the production `SOCK_SEQPACKET` IPC
  (`Hello`/`Present`/`Remove`/`Ready`/`Presented`, sealed snapshot memfds) →
  worker owning VKMS master/fd, composing snapshots into a fresh dumb
  framebuffer (honest CPU compose; no zero-copy/EGL/client-dmabuf path), and
  doing two real atomic commits per frame: scanout-only (`OUT_FENCE_PTR` +
  `PAGE_FLIP_EVENT`, where the `submit` kill boundary lands), then
  scanout+writeback capture (`WRITEBACK_FB_ID`, `WRITEBACK_OUT_FENCE_PTR`,
  CRTC out-fence), gating retirement on `FLIP_COMPLETE` + `VBLANK` + both
  out-fences signaled + `RMFB`/`GETFB2 ENOENT`/`DESTROY_DUMB` → independent
  oracle process owning its `dma_heap/system` mapping, clearing it per worker
  handshake, and verifying exact 640×480 pixels itself. Coordinator holds no
  DRM fd/master (asserted).
- **Fence-retirement closure and kernel finding:** direct ioctls capture CRTC
  and writeback out-fence descriptors that Smithay 0.7.1 `DrmEvent` does not
  expose (D31); no retirement/release while a flip/fence may be pending
  (`reused_pending=0`, `gate_ok=yes`, `live_fbs<=2`, `GETFB2=ENOENT`).
  Diagnostic stress found a synthetic VKMS kernel limitation: killing a worker
  with a pending VKMS writeback composer job can fault
  `vkms_composer_worker` (ring-log oops captured in artifact
  `drm-session-court-1798215852`, trace artifacts `-1798215128`/`-1798215852`),
  after which writeback out-fences never signal; the worker was changed to
  split scanout (killed at `submit`, no writeback job) from capture and to
  bound-retry transient vblank/fence races (max 3 attempts, 50 ms,
  `attempts=` in prep evidence, `present_attempts_gt1` summary). After the
  split, 4×256-cycle stress runs passed with zero retries observed.
- **Oracle independence boundary (honest):** oracle owns expected-pixel logic,
  buffer pages/mapping, per-epoch zeroing/freshness and duplicate-verify
  rejection; worker supplies only the target dma-buf via PRIME import and
  commit. Linux dma-buf has no read-only fd, so the worker holds a writable
  dma-buf fd and a compromised worker could write shared pages itself: this
  proves the joined path and independent verification/ownership, not an
  adversarial security boundary.
- **Artifacts and commands (fresh, final frozen tree; all guest timings TCG):**

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run fmt-fix`, `fmt` | **PASS** | Formatting applied/checked. | `fmt-fix-1798216883`, `fmt-1798216883` |
| `./lab/run clippy` | **PASS** | Default-feature `--all-targets -- -D warnings`. | `clippy-1798216884` |
| `./lab/run shell -- sh -c 'cargo clippy --locked --offline --all-targets --features drm-session-court -- -D warnings'` | **PASS** | Feature clippy exit 0 (cached check). | `shell-1798216884` |
| `./lab/run shell -- sh -c 'cargo clippy --locked --offline --all-targets --features drm-session-court,drm-smithay-seam,accelerated-gl -- -D warnings'` | **PASS** | Combined-feature clippy checked (2.38 s) and cached rerun exit 0. | `shell-1798216884`, `shell-1798217072` |
| `./lab/run drm-session-court` | **PASS** | Default seed `20261225`, 16 recoveries, 39 verified frames (A observed 7, restored A 16, B 16), boundaries `[after_flip:3,handoff:3,idle:4,retiring:3,submit:3]`, handoff kills 3, completion faults 3/3, `stale_rejected=1 duplicates_ignored=2`, worker evidence starts 21/preps 49/retires 46/acks 43/boundaries 9, `baseline_fbs=0` everywhere, final snapshot 1, retired workers 0, focus `1:1`, `accepted_total=2` (one intentional second client), disconnect phase restored client 1 and focus, journal 75 lines with `worker_failed`/`restoration_completed`, FD growth 0 (warmup 12→12), RSS growth +176 KiB, `present_attempts_gt1=0`; guest wall 13 s, build 0 s, QEMU exit 0, serial 53,042 B. | `drm-session-court-1798216851` |
| `./lab/run drm-session-court --seed 20261226 --count 16 --max-seconds 180` | **PASS** | Seeded rotation: 16 recoveries, 38 verified frames (A observed 6, restored A 16, B 16), boundaries `[after_flip:3,handoff:3,idle:3,retiring:3,submit:4]`, starts 21/preps 48/retires 45/acks 42/boundaries 10, same fault/counter/focus/journal invariants, FD growth 0, RSS +180 KiB; guest wall 12 s, serial 52,488 B. | `drm-session-court-1798216866` |
| `./lab/run drm-session-court --seed 20261226 --count 256 --max-seconds 240` (×3) and `--seed 20261225 --count 256` | **PASS** | 256/256 recoveries each (51 `submit` kills per run, 204 across the four runs), 513 main-client commits each, exact oracle, `present_attempts_gt1=0`, FD growth 0, RSS growth +172..+192 KiB, guest wall 133–140 s, serial ~727 KB. | `drm-session-court-1798216274`, `-1798216419`, `-1798216559`, `-1798216703` |
| `./lab/run test` | **PASS** | **103 passed + 1 ignored**: 46 lib, 8 `authority_boundary`, 8 bench, 1 faults, 8 hostile, 7 input, 21 integration, 4 journal; ignored `faults_extended`; 35 s, peak 476,979,200 B, `oom_kill=0`. | `test-1798216889` |
| `./lab/run faults` | **PASS** | 101/101 copy and 101/101 arena. | `faults-1798216930` |
| `./lab/run shell -- sh -c 'cargo test --locked --offline --test authority_boundary'` | **PASS** | Authority-boundary **8/8** (new session-court gating test included). | `shell-1798216931` |
| `./lab/run seam` | **PASS** | Feature seam clippy + probes, `authority_boundary` 8/8. | `seam-1798216934` |
| `./lab/run gl-seam` | **PASS** | Software-GL court 5/5, 101 seeded recoveries, nested llvmpipe scope. | `gl-seam-1798216939` |
| `./lab/run drm-court` | **PASS** | Unchanged guest probe+court (`mode=both`, 32 cycles), `PIKES-DRM-COURT: result=PASS`. | `drm-court-1798216967` |
| `./lab/run drm-smithay-seam` | **PASS** | Unchanged seam fixture `ok=48 unsupported=2 failed=0`. | `drm-smithay-seam-1798216994` |

- **TCG timing matrix (`label=guest_qemu_tcg_not_native`, NOT native performance):**
  - default 16-cycle (`1798216851`, n=16): kill→restored-verified min/avg/max
    170/199/258 ms; B commit→verified 94/106/114 ms; authority detect_us
    0/45878/95653; recover_us 99892/119092/152400; cycle 420/508/624 ms.
  - seeded 16-cycle (`1798216866`, n=16): 173/198/258 ms; 94/104/120 ms;
    detect 0/47995/105970; recover 104739/118437/143788; cycle 388/496/614 ms.
  - 256-cycle (`1798216274`, n=256): 167/199/266 ms; 93/105/116 ms; detect
    0/48917/104046; recover 98048/118946/153988; cycle 385/501/626 ms; other
    three 256 runs within 169–285 ms kill→restored and 383–666 ms cycle.
  - Detection time (`last_detect_us`) is reported separately from time to
    first verified restored frame in every cycle line; all are TCG-guest values.
- **Invariants/trends:** across the default/seeded/256 runs the coordinator
  observed accepted connection identity unchanged (`accepted_total=2` only
  after the intentional second client; active ids `1` / `1,2` then `1`), focus
  and seat state retained (`keyboard_focus=1:1` at cycle boundaries; second
  client moved focus to `2:2` then back), callback/release events completed
  only after authority completion (verified per cycle via client DONE
  counters), stale/duplicate counters matched the scheduled one-shot faults,
  worker evidence ordering/gates/fb-retirement chain held with `baseline_fbs=0`
  and `live_fbs<=2`, quarantine/reuse remained `reused_pending=0`, authority
  post-warmup FD growth was 0 and RSS growth 172–192 KiB (bounds 48 FDs /
  131072 KiB), and all guest serial logs stayed under the 4 MiB cap. Every
  recovery restored frame A exact at the oracle after the replacement worker's
  handshake clear and then verified distinct frame B exact over the original
  connection, including the handoff (paused replacement killed) and
  second-client-disconnect-during-paused-recovery phases.
- **What this record proves:** the existing production Pikes authority can own
  a real Wayland client connection, scene/focus/epoch state and its existing
  worker supervision/recovery path while a replaceable guest DRM worker
  performs real VKMS atomic commits with captured CRTC + writeback out-fences
  and an independent oracle process verifies the kernel-written writeback
  pixels for pre-kill A, restored A (fresh after worker replacement) and new B
  at idle/submit/after_flip/retiring/handoff kill boundaries, with bounded
  worker evidence, journal, FD/RSS and duration; the direct worker path closes
  the out-fence retirement gap locally on the synthetic guest. The VKMS
  composer fault under a pending writeback job at kill time is documented with
  its two-phase mitigation; bounded retry is implemented (`attempts` field,
  `present_attempts_gt1`) though not triggered in the reported runs.
- **What this record does not prove / non-claims:** it is **synthetic
  virtual-kernel VKMS in QEMU TCG**, not physical GPU scanout, R2 or R3; it is
  not a production DRM backend and does not integrate `libseat`/logind/VT/lock,
  physical input devices, `linux-dmabuf`/`linux-drm-syncobj-v1` protocol
  clients, EGL/GBM rendering, zero-copy client buffers or Smithay's
  `DrmCompositor` (the worker is a raw-ioctl fixture with CPU composition into
  a dumb framebuffer). The oracle is independent in logic and page ownership
  but shares a writable dma-buf fd with the worker for PRIME import, so it is
  not an adversarial security boundary. The VKMS kernel fault remains a guest
  kernel limitation; production Smithay out-fence support is still absent.
- **NOT RUN:** `faults-extended` (100k long court; no authority/worker recovery
  state-machine change beyond the neutral guest presenter selector; the
  256-cycle guest stress runs are the relevant bounded evidence), `bench` (no
  performance claim; guest TCG timings recorded separately), `oom-court`,
  `omarchy` (unavailable M0, unchanged).

## Record: working tree (bounded structured diagnostic journal)

- **Scope:** adds the pure-core bounded redacted journal (`src/core/journal.rs`,
  exported from `src/core/mod.rs`), authority recording at real lifecycle
  points (`src/session/mod.rs`, `src/session/wayland.rs`), nonblocking bounded
  control-socket handling and the private `journal` snapshot command, status
  counters (`journal_capacity/total/stored/dropped`), 5 core unit tests,
  `tests/journal.rs` (4 real-client/integration tests), and the isolated
  `journal_ring_record` benchmark primitive in `tests/bench.rs`. No new crate,
  no `Cargo.toml`/`Cargo.lock` change, no public protocol/CLI API change, no
  disk sink, and no diagnostic process/model/LLM/HTTP/network code. All
  verification is the bounded headless software lab; no GPU/DRM/physical
  claim.
- **Schema and storage:** fixed record
  `JournalRecord { seq, epoch, state_generation, kind: JournalKind, a, b, c, d }`
  with closed enum kinds (client connect/disconnect, worker spawn schedule/
  spawned/spawn failed/spawn refused/ready/failed/retired, epoch advanced,
  restoration started/completed, output establish failed/invalidated, stale/
  duplicate rejection, snapshot rejected/budget refused, commit rejected, IPC
  rejected, outbound queue full/dropped, fault injected/released, input focus/
  injection/rejected, seat lifecycle). Preallocated 128-record overwrite-oldest
  ring; record path allocation-free, no I/O/clocks; `stored + dropped == total`;
  bounded snapshot max 64 most recent records in chronological order. Redaction
  is structural: closed code enums, bounded scalars and opaque numeric ids only
  (no strings, pixels, keycodes/keysyms/buttons/coordinates, clipboard,
  credentials, environment, paths, raw FDs).
- **Control hook and nonblocking behavior:** private `ctl.sock` command
  `journal` (extra args/unknown rejected) returns bounded ASCII `ok ... record
  seq=... gen=... epoch=... kind=... a=... b=... c=... d=... end` with 64-record
  and 32 KiB response caps. Control connections are nonblocking with a bounded
  pending list (8) and 512-byte line cap; partial/stalled readers and oversized/
  hostile lines are rejected or serviced incrementally without blocking Wayland/
  input/presentation.

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run doctor` | **PASS** | 4 GiB/zero swap/2 CPU/256 PID, isolation and pins verified. | `doctor-1798210659` |
| `./lab/run fmt-fix`, `fmt` | **PASS** | Formatting applied/checked (exit 0). | `fmt-fix-1798211003`, `fmt-1798211004` |
| `./lab/run clippy` | **PASS** | Default-feature `--all-targets -- -D warnings` exit 0. | `clippy-1798211004` |
| `./lab/run test` | **PASS** | **98 passed + 1 ignored**: 45 lib (incl. 5 journal unit), 7 `authority_boundary`, 8 bench, 1 faults, 8 hostile, 4 input, 21 integration, 4 `journal`; ignored `faults_extended` untouched. 35 s, peak 482,816,000 B, `oom_kill=0`. | `test-1798211009` |
| `./lab/run faults` | **PASS** | 101/101 on copy and arena; copy FD 12→12, RSS 5,448→5,452 KiB (+4); arena FD 12→12, RSS 5,424→5,424 KiB (+0); seed `0x50696b6573210001`, 63 iterations, recoveries 101 both transports. | `faults-1798211046` |
| `./lab/run shell -- sh -c 'cargo test --locked --offline --test authority_boundary'` | **PASS** | Authority-boundary **7/7**. | `shell-1798211048` |
| `./lab/run bench` | **PASS (8/8)** | Release isolated primitives include `journal_ring_record`: mean 20.1 ns/op, p50 20, p99 30, iterations 100,000 (`isolated_in_process_primitive_not_end_to_end_frame_latency`). Existing five-path split numbers: direct 19.78, monolithic 44.26, copy 62.13 (+40.4%), mapped 79.64 (+79.9%), arena 51.64 (+16.7%) µs/frame; informational 5% split budget still **FAIL** (software SHM path). | `bench-1798211051` |
| `./lab/run seam` | **PASS** | Probe 1/1; `authority_boundary` 7/7; peak 353,841,152 B, `oom_kill=0`. | `seam-1798211064` |
| `./lab/run gl-seam` | **PASS** | GL lib oracle 1/1; `egl_probe` lib 1/1; boundary 7/7; release `accelerated_gl` 5/5; 24 s, peak 551,751,680 B, `oom_kill=0`. | `gl-seam-1798211069` |

- **NOT RUN:** `faults-extended` (100k long court; journal is observational and did
  not change recovery/snapshot/IPC state machines; separately invoked),
  `drm-court`/`drm-smithay-seam` (guest QEMU TCG DRM experiments unaffected),
  `oom-court` and `omarchy` (unchanged lab/GPU/Omarchy courts, not affected by
  this increment).

### What this record proves

- Recording a bounded typed event is allocation-free inside the pure core and
  cheap in isolation (20.1 ns mean / p50 20 / p99 30 ns over 100,000 release
  iterations); the ring overwrites oldest with exact `stored + dropped == total`
  accounting and bounded snapshot output.
- Journal records exist for real recovery/fault/supervision paths with expected
  closed kinds/fields: duplicate/stale completion rejection, fault injection/
  release, worker failure/retire/epoch/spawn/ready, restoration start/complete,
  output-establishment failure + spawn refusal, budget refusal; 16 repeated
  idle-kill recoveries stay bounded (ring 128 stored, 64 returned, response <
  16 KiB, authority FD 12/12 and RSS span within bound).
- Redaction tests show client title/app-id strings, distinctive synthetic
  keycodes/buttons/pointer coordinates and raw SHM pixel bytes never appear in
  the snapshot; records parse under a strict closed ASCII/numeric schema.
- A partial/stalled control reader, 10 unread journal requests, an oversized
  line and invalid UTF-8/hostile title line do not block input dispatch or
  presentation (both stay under the 2 s test bound) or panic the authority.

### What this record does not prove

- It does **not** implement or prove a diagnostic process, diagnostic IPC,
  model proposal/action enum validation/rollback, LLM/HTTP/network behavior, a
  disk journal sink, crash/durability of metadata, or any physical/GPU/DRM
  presentation or R2/R3 recovery. The journal is observational metadata only;
  verified pixel/epoch/PID oracles remain the presentation/recovery evidence.
  No new dependency or protocol/CLI surface was added.

## Record: working tree (M2(c) guest Smithay DRM stack seam experiment: `drm-smithay-seam`)

- **Scope:** feature-gated guest experiment only (`Cargo.toml` non-default
  `drm-smithay-seam = ["accelerated-seam", "drm-court", "dep:libc"]`, no new
  crates, `Cargo.lock` unchanged; new `src/backend/drm_smithay_seam.rs`,
  `lab/drm_smithay_seam.sh`, `./lab/run drm-smithay-seam`; `src/main.rs` adds
  guest-internal `drm-smithay-seam[-worker]` modes and routes staged
  `mode=smith-seam`; `tests/authority_boundary.rs` adds a 7th gating test and
  excludes the seam module from the `drm_probe`/`drm_court` reference loops).
  Production authority/worker/core and `lab/guest.lock` are unchanged; the
  immutable guest initramfs is reused unchanged (Mesa/GBM/EGL runtime is staged
  read-only on the 9p share and symlinked inside the disposable guest).
  **All evidence is synthetic/virtual-kernel (VKMS + virtio-gpu in QEMU TCG); no
  physical GPU, R2 or R3.**
- **What the experiment answers:** whether Smithay 0.7.1's public DRM stack
  (`DrmDeviceFd`/`DrmDevice`, `DrmSurface`, `GbmDevice`, `EGLDisplay`/
  `GlesRenderer`, `DrmCompositor`, `ExportFramebuffer<GbmBuffer>`, `Session`)
  can be instantiated and driven from a replaceable guest-side presentation
  worker on the guest's virtual drivers, with exact pixels verified through the
  VKMS writeback connector. It is a seam experiment, not a production backend.
- **Coordinator/worker split:** the coordinator (`pikes drm-smithay-seam`) holds
  no DRM file descriptors or master (`coordinator_drm_fds=OK none`); it owns the
  independent `dma_heap/system` writeback target and a foreign dma-buf fixture,
  passes both to each worker via bounded `SOCK_SEQPACKET` + `SCM_RIGHTS`, and
  reads back/verifies the oracle pixels. Replaceable worker processes
  (`pikes drm-smithay-seam-worker --sock-fd --epoch --frame`) own the DRM master,
  `GbmDevice`/`EGLDisplay`/`GlesRenderer` and `DrmCompositor`.
- **Guest-only session (distinct from production):** Smithay's `Session` is
  implemented by `GuestSession`, which opens the DRM node directly (uid 0 in a
  disposable VM with no seat manager/logind/system bus), reports active, and
  returns unsupported for `change_vt`. DRM master is still acquired through
  Smithay's `Device::acquire_master_lock` (`SET_MASTER`) ioctl. In production,
  `LibSeatSession` (or logind) would grant device open + master via
  seatd/logind, deliver `PauseSession`/`ActivateSession` on VT switches so the
  compositor can pause/reset devices, and handle session activation; none of
  that seat/VT path is exercised or verified here.
- **Per-step results (latest artifact `drm-smithay-seam-1798209206`):**
  - **(a) DRM device/master — PASS.** Node scan
    `card0=vkms, card1=virtio_gpu, renderD128=virtio_gpu`; guest direct
    `SET_MASTER` OK without libseat/logind; `DrmDevice::new` OK with
    `atomic=true connector=53 crtc=45 mode=640x480`; VKMS writeback connector
    `47` with `prop_fence=true` and formats
    `AR24,XR24,AB24,XR48,AR48,RG16`; `DrmDeviceNotifier` pending calloop.
  - **(b) GBM/EGL renderer — PASS with honest driver gaps.** Candidate order is
    `renderD128 → card1 → card0`. On `renderD128` the GBM device, EGL display
    (EGL 1.5, 35 extensions, `dma_import=true`, `dma_export=true`) and
    `GlesRenderer` construct, but GBM buffer allocation fails `errno=13 (EACCES)`
    for both `SCANOUT|RENDERING` and `RENDERING`-only; this is recorded as an
    `UNSUPPORTED` attempt, not hidden. On `card1` (virtio-gpu primary) the full
    `GbmDevice + EGLDisplay + EGLContext + GlesRenderer` path succeeds (EGL 1.5,
    35 extensions, import/export advertised, GBM `SCANOUT|RENDERING` allocation
    OK, Nearest filters), 115–146 ms under TCG per epoch.
  - **(c) composition + atomic commit + exact oracle — PASS.**
    `DrmSurface` (`crtc=45 connector=53 atomic=true commit_pending=true`);
    `DrmCompositor::new` with `GbmAllocator<DrmDeviceFd>`,
    `cursor_gbm=None`, color formats `[Xrgb8888]`, `renderer_formats=80` from
    `Bind<Dmabuf>::supported_formats`, and a custom `SeamExporter`
    (`ExportFramebuffer<GbmBuffer>` doing `PRIME_FD_TO_HANDLE` + `ADDFB2` on the
    VKMS `DrmDeviceFd` because stock `GbmFramebufferExporter` assumes same-node
    GBM/KMS while the guest path uses virtio-gpu GBM buffers imported to VKMS).
    `render_frame` + `queue_frame` + `frame_submitted` OK; vblank delivered via
    `DrmDeviceNotifier` (`DrmEvent::VBlank`; A seq `108` / B seq `120`). The
    VKMS writeback oracle captures the CRTC framebuffer that Smithay committed
    (`GETCRTC fb=58`; writeback connector `47`, `FLIP_COMPLETE` seq 109/121,
    writeback out-fence signaled) into the coordinator-owned dma-buf; full-frame
    XRGB8888 readback is **exact for 307,200 pixels** on frame A `0x51a7` and
    frame B `0x51a8`. Smithay's presentation path is not bypassed: raw ioctls are
    used only to import the oracle target and read back/verify the committed fb.
  - **(d) seam properties — PASS with explicit capability gaps.**
    (i) Kill/reacquire: after commit + oracle for A, epoch 1 worker pid `100` is
    `SIGKILL`ed (`detect_ns=25,063,411`), epoch 2 worker pid `111` reacquires
    DRM master (`master=yes`), constructs the renderer in its own process, and
    presents/verifies frame B exact (`frame_b_verified=yes`); the coordinator
    survives with no DRM fd/master and the old worker is conclusively reaped.
    (ii) Out-fence: Smithay 0.7.1's `DrmEvent` exposes vblank/error only (no
    out-fence fd) and no out-fence reporting API; VKMS reports
    `syncobj_cap=0` and `DrmCompositor` requires `needs_sync=true`. The writeback
    connector's out-fence property is signaled, but that is a raw oracle-helper
    property, not a Smithay API. A production seam must capture/report CRTC
    out-fence descriptors itself (C2 gap).
    (iii) DMA-BUF lifetime/import: same-device GBM dma-buf → Smithay
    `ImportDma::import_dmabuf` OK; the coordinator-owned `dma_heap/system`
    dma-buf survives worker SIGKILL and verifies exact after epoch 2
    (`coordinator_owned_dma_buf_survived_worker_kill=yes exact=yes`), and raw
    PRIME import into VKMS works for the writeback target. However importing a
    foreign coordinator `dma_heap/system` dma-buf through the Smithay renderer is
    `UNSUPPORTED` (`Failed to convert between dmabuf and EGLImage`) on this guest
    virtio-gpu/Mesa path; cross-epoch ownership works at coordinator/kernel/
    writeback level, not via generic foreign-heap `GlesRenderer` import.
    (iv) Process/thread constraints: renderer is constructed inside the worker
    process; coordinator pid `99` holds no DRM fds; compile assertions enforce
    local `GlesRenderer: !Send + !Sync`, `DrmDeviceFd: Send + Sync`,
    `DrmDevice: Send + Sync` (empirical for pinned 0.7.1) and existing
    `LibSeatSession: !Send`.
- **Development history (not fresh acceptance runs):**
  `drm-smithay-seam-1798208865` failed `GbmDevice::new` `ENOENT` before Mesa
  runtime staging; `drm-smithay-seam-1798208959` exposed the render-node
  allocation `EACCES` and the cursor/alloc `EACCES` when passing a GBM cursor
  for `renderD128`, leading to the candidate fallback to `card1`,
  `cursor_gbm=None` and the cross-device `SeamExporter`.

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run fmt-fix`, `fmt` | **PASS** | Formatting applied/checked. | `fmt-fix-1798209222`, `fmt-1798209222` |
| `./lab/run clippy` | **PASS** | Default-feature clippy exit 0. | `clippy-1798209222` |
| `./lab/run shell -- sh -c 'cargo clippy --locked --offline --all-targets --features drm-smithay-seam -- -D warnings'` | **PASS** | Feature `drm-smithay-seam` clippy exit 0. | `shell-1798209225` |
| `./lab/run shell -- sh -c 'cargo clippy --locked --offline --all-targets --features "drm-court accelerated-seam" -- -D warnings'` | **PASS** | Combined feature clippy exit 0. | `shell-1798209226` |
| `./lab/run test` | **PASS** | **81 passed + 1 ignored**: 36 lib, 7 `authority_boundary`, 8 bench, 1 faults, 8 hostile, 21 integration; 31 s, peak 48,345,088 B, `oom_kill=0`, pids peak 13. | `test-1798209227` |
| `./lab/run shell -- sh -c 'cargo test --locked --offline --test authority_boundary'` | **PASS** | Authority-boundary **7/7**. | `shell-1798209258` |
| `./lab/run seam` | **PASS** | Probe 1/1; boundary 7/7; peak 37,228,544 B, `oom_kill=0`. | `seam-1798209258` |
| `./lab/run gl-seam` | **PASS** | GL lib oracle 1/1; `egl_probe` lib 1/1; boundary 7/7; release `accelerated_gl` 5/5; 10 s, peak 127,610,880 B, `oom_kill=0`, pids peak 17. | `gl-seam-1798209258` |
| `./lab/run drm-court` | **PASS** | Default both/seed `20261225`/count 32/max 60; probe `ok=96 unsupported=9 failed=0`, court `ok=105 unsupported=4 failed=0`; guest 20 s, container 21 s, serial 50,179 B, peak 375,242,752 B, `oom_kill=0`, pids peak 9; 32/32 recoveries, 96 verified frames, court wall 16,467 ms, 38/38 quarantined reclaimed by fence evidence, deferred 0. | `drm-court-1798209268` |
| `./lab/run drm-smithay-seam` | **PASS** | `ok=48 unsupported=2 failed=0`, court wall 5,581 ms; guest 9 s, container 12 s, build 3 s, serial 11,596 B, peak 1,063,137,280 B, `oom_kill=0`, pids peak 29. | `drm-smithay-seam-1798209206` |

- **TCG timings (synthetic guest, separately labelled; not native
  performance):** latest `drm-smithay-seam-1798209206` guest wall 9 s, container
  wall 12 s, serial 11,596 B, container peak 1,063,137,280 B, `oom_kill=0`, pids
  peak 29, court wall 5,581 ms; `renderD128` GBM-allocation attempt ~1.57–1.69 s
  (TCG), `card1` renderer construction ~115–146 ms (TCG), worker-kill detection
  `25,063,411` ns. These are input-latency/TCG emulation numbers only.

### What this record proves

- Inside the pinned offline QEMU TCG guest, Smithay 0.7.1's public DRM stack can
  be instantiated and driven from a replaceable worker process: direct
  DRM-master acquisition through a guest-only `Session`, `DrmDevice`/`DrmDeviceFd`
  and atomic `DrmSurface`, `GbmDevice` + EGL + `GlesRenderer` on virtio-gpu
  `card1`, `DrmCompositor` with a custom cross-driver `ExportFramebuffer<GbmBuffer>`
  (`PRIME_FD_TO_HANDLE` + `ADDFB2` onto VKMS), atomic composition/submission and
  vblank via `DrmDeviceNotifier`, with exact 307,200-pixel XRGB8888 writeback
  verification for two distinct frames A and B.
- The worker/coordinator split is real in-process/process-separated: the
  coordinator holds no DRM fds; killing the worker after commit and starting a
  replacement reacquires DRM master and presents/verifies B; coordinator-owned
  dma-buf storage survives worker death. `GlesRenderer` is `!Send`, so renderer
  construction belongs in the worker process.
- Negative facts are precise and reproducible: `renderD128` GBM allocation
  `EACCES`; Smithay `DrmEvent` has no out-fence API (and VKMS has no syncobj);
  foreign `dma_heap/system` dma-buf import through `GlesRenderer` fails
  (`Failed to convert between dmabuf and EGLImage`); stock `GbmFramebufferExporter`
  is same-node and does not cover the cross-driver guest path.

### What this record does not prove

- No physical GPU, physical scanout, R2 or R3; no production DRM worker is
  promoted and no production authority/Wayland client is present in the guest.
  The coordinator/worker and oracle are synthetic fixtures.
- No `LibSeatSession`/logind/seatd production seat path, VT switch, pause/resume,
  session activation, lock or input; the guest runs uid 0 in a disposable VM
  with direct DRM open and no seat manager.
- No Smithay out-fence capture/report API, no `linux-dmabuf`/
  `linux-drm-syncobj-v1` protocol integration, no cross-device/foreign-heap
  `GlesRenderer` DMA-BUF import on this guest path, no production DMA-BUF
  transport. Render-node GBM allocation remains `EACCES` in the guest; only one
  kill/reacquire cycle and two commits were exercised (not a sustained
  campaign); VKMS lacks syncobj/CRC and the writeback oracle reads back the
  committed CRTC fb rather than physical scanout. TCG timings are not native
  performance. `./lab/run bench`, `./lab/run faults`, `./lab/run faults-extended`,
  `./lab/run oom-court` and `./lab/run omarchy` were `NOT RUN` in this batch.

## Record: working tree (drm-court: reclaim kill-during-B on reap+evidence, exhaustion/fault coverage and sustained 500-recovery campaign)

- **Scope:** feature-gated `drm-court` guest fixture/coordinator only
  (`src/backend/drm_court.rs`, `src/backend/drm_court_worker.rs`,
  `src/main.rs` usage, `lab/manifest.env` timeouts); production authority/
  worker/core unchanged; `tests/authority_boundary.rs` still 6/6. **All evidence
  is synthetic/virtual-kernel (VKMS + virtio-gpu in QEMU TCG); no physical GPU,
  R2 or R3.** Count bound raised to `1..=4096`; guest timeout 300 s and
  container timeout 360 s; default seed/count/max-seconds unchanged
  (`20261225`/`32`/`60`).
- **Evidence-gating preserved:** releases still require flip event + vblank +
  signaled out-fence/writeback fence; `release_stale=0`,
  `reused_quarantined=0`; quarantined buffers are never reused.
- **Dead-epoch reclamation rule (closes kill-during-B cap deferral):** the
  present worker forwards its CRTC out-fence and writeback out-fence fds with
  `AT` stage messages (`fence_fds=out,wb`, `SCM_RIGHTS`). On a kill-during-B
  boundary the old `src_b` and writeback buffers are quarantined (never
  reused). The coordinator reclaims a dead-epoch entry only after (1) the
  worker was killed and conclusively reaped (`waitpid` SIGKILL) and (2) a
  replacement worker acquired DRM master (`SET_MASTER` success proves the old
  DRM fd/master references closed). It polls both forwarded fences bounded at
  500 ms. Both present and signaled => `ReclaimByFenceEvidence`; any
  pending/absent fence => owner death makes further proof-of-use impossible =>
  `ReclaimByOwnerDeathNoReuse`. Both decisions drop only the coordinator's
  mapping and fd (the kernel dma-buf reference keeps any pending kernel use
  alive; storage is never rewritten or reused; each entry is removed and
  dropped once). Entries stay pending (old cap fallback could defer) if
  reap/master reacquisition is not established; the receipt asserts
  `deferred_quarantine_boundaries=0`, main-loop `quarantine_refused=0`, and
  `reclaimed_by_fence + reclaimed_by_owner_death + pending == quarantine_ops`.
  Observed runs: all 38 (default) and 600 (sustained) quarantined buffers were
  reclaimed by fence evidence, with `reclaimed_by_owner_death=0`, pending 0 and
  deferred 0.
- **New deterministic fault/resource coverage (guest):**
  - coordinator dma-buf pool cap 16: all 16 outstanding, 17th refused without
    allocation (`refused_reason=pool_exhausted`, `refusal_allocated=no`),
    saturated oracle intact, release/reacquire exact, fds reclaimed (peak 32 →
    baseline 8);
  - worker FB pool cap 16: 16 created, 17th refused at fixture cap
    (`refused=1 reason=pool_exhausted`), existing FBs intact 16, all retired,
    `remaining_fbs=2 baseline_fbs=2`; syncobj pool cap 16 refused beyond cap
    and all destroyed;
  - quarantine saturation: 32 buffers / 39,321,600 B saturated, 33rd refused
    (`refused_count=1`, `over_cap=0`), all 32 patterns intact, reuse attempt
    rejected, all 32 reclaimed (`active_after=0`, fd 8→8), `bounded=yes`;
  - bounded fence-wait timeout: 20 ms timeout observed (`waited_ms=20`), signal
    after write observed; unsignaled syncobj wait timeout (~20 ms) and
    unsignaled export `EINVAL` with state intact until explicit signal, then
    signal/wait/export signaled; coordinator rejects an unsignaled-fence DONE
    (`expected_error=fence_not_signaled`, ledger unchanged);
  - post-reclamation regressions: stale-epoch completion from dead epoch
    rejected (`classified_stale=yes ledger_unchanged=yes`), duplicate
    completion after quarantine reclamation rejected with ledger unchanged;
  - feature-gated lib tests (3 new): reclamation requires reap+master
    reacquisition; pending/missing fence selects owner-death-no-reuse; ledger
    rejects quarantined reuse, stale epoch/token and duplicate completions.
  Saturation/reclaim helper tests run with `--features drm-court --lib`; the
  guest court runs all fault fixtures each invocation.

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run fmt-fix`, `fmt` | **PASS** | Formatting applied/checked. | `fmt-fix-1798208190`, `fmt-1798208190` |
| `./lab/run clippy` | **PASS** | Default-feature clippy exit 0. | `clippy-1798208190` |
| `./lab/run shell -- sh -c 'cargo clippy --locked --offline --all-targets --features drm-court -- -D warnings'` | **PASS** | Feature `drm-court` clippy exit 0. | `shell-1798208190` |
| `./lab/run shell -- sh -c 'cargo test --locked --offline --features drm-court --lib'` | **PASS** | **39 passed** (36 lib + 3 new reclamation/ledger tests). | `shell-1798207954` |
| `./lab/run shell -- sh -c 'cargo test --locked --offline --test authority_boundary'` | **PASS** | Authority-boundary **6/6**. | `shell-1798208191` |
| `./lab/run test` | **PASS** | **80 passed + 1 ignored**: 36 lib, 6 boundary, 8 bench, 1 faults, 8 hostile, 21 integration; 31 s, peak 63,963,136 B, `oom_kill=0`, pids peak 29. | `test-1798208193` |
| `./lab/run faults` | **PASS** | 101/101 copy+arena; 2 s, peak 24,231,936 B, `oom_kill=0`, pids peak 8. | `faults-1798208224` |
| `./lab/run seam` | **PASS** | Probe 1/1; boundary 6/6; peak 159,854,592 B, `oom_kill=0`. | `seam-1798208231` |
| `./lab/run gl-seam` | **PASS** | GL lib oracle 1/1; `egl_probe` lib 1/1; boundary 6/6; release `accelerated_gl` 5/5; 11 s, peak 200,970,240 B, `oom_kill=0`. | `gl-seam-1798208231` |
| `./lab/run drm-court` | **PASS** | Default both/seed `20261225`/count 32/max 60; probe `ok=96 unsupported=9 failed=0`, court `ok=105 unsupported=4 failed=0`; guest 21 s, container 23 s, serial 50,185 B, peak 428,367,872 B, `oom_kill=0`, pids peak 29; court wall 16,991 ms; `deferred=0`, 38/38 quarantined reclaimed by fence evidence; FD growth 0 (bound 48), RSS growth 136 KiB (bound 131,072 KiB). | `drm-court-1798207958` |
| `./lab/run drm-court --court --seed 20261225 --count 5 --max-seconds 60` | **PASS** | Short 5-boundary fault-kill run: 5/5 recoveries, 15 verified frames, boundaries idle/submit/after_flip/retiring/handoff = 1 each, wall 6,821 ms; 6/6 quarantined reclaimed by fence evidence, deferred 0, `release_by_evidence=15 release_stale=0 reused_quarantined=0`; all pool/quarantine/fence fault receipts `OK`. | `drm-court-1798208337` |
| `./lab/run drm-court --court --seed 20261225 --count 500 --max-seconds 280` | **PASS** | Sustained single-coordinator campaign: **500/500 recoveries, 1500 verified frames** (A=500, restored A=500, B=500; boundaries 100 each), oracle exact; `duplicate_rejected=500`, `stale_rejected=102`, `release_by_evidence=1500`, `release_stale=0`, `reused_quarantined=0`; 600/600 quarantined reclaimed by fence evidence, peak 2 buffers/2,457,600 B, pending 0, deferred 0; FD growth 0 (bound 48), RSS growth 188 KiB; worker FD max 8, RSS max 3,044 KiB; court wall 194,356 ms; guest 197 s, container 198 s, serial 442,131 B, peak 374,378,496 B, `oom_kill=0`, pids peak 9. | `drm-court-1798207983` |

- **Fault-check receipts (default artifact `drm-court-1798207958`):**
  `item9_dmabuf_pool_exhaustion=OK cap=16 outstanding=16
  refused_beyond_cap=yes refused_reason=pool_exhausted
  refusal_allocated=no saturated_oracle_intact=yes release/reacquire exact`;
  `item9_fb_pool_exhaustion=OK cap=16 created=16 refused=1
  reason=pool_exhausted existing_fbs_intact=16 retired=16
  remaining_fbs=2 baseline_fbs=2`; `item6_timeline_syncobj` reports
  `syncobj_pool=16_created_signaled_waited_destroyed_refused_beyond_cap=yes
  cap=16`; `item9_quarantine_saturation=OK cap_buffers=32 cap_bytes=39321600
  saturated_buffers=32 refused_beyond_cap=yes refused_count=1 over_cap=0
  oracle_intact=32 reuse_attempt_rejected=yes reclaimed_by_fence=32
  active_after=0 fd_baseline=8 fd_reclaimed=8`; `item9_fence_wait_timeout=OK
  timeout_ms=20 observed_timeout=yes waited_ms=20 signaled_after_signal=yes`;
  `item7_unsignaled_fence_path=OK unsignaled_wait_timeout_ms=20
  wait_result=timeout unsignaled_export_errno=EINVAL expected_error=yes
  state_intact_until_signal=yes signal_recovery=OK`;
  `item7_unsignaled_fence_rejected=OK expected_error=fence_not_signaled
  classified_invalid=yes ledger_unchanged=yes`;
  `item7_post_reclaim_stale=OK dead_epoch=11 current_epoch=12
  classified_stale=yes ledger_unchanged=yes reclaimed_buffers=2
  reclaim_decision=fence_evidence`;
  `item7_post_reclaim_duplicate=OK duplicate_rejected=yes
  ledger_unchanged=yes after_quarantine_reclamation=yes`.
- **TCG timing and latency distributions (synthetic guest, not native
  performance):**

| Run | Guest wall | Container wall | Serial | Container peak | OOM / pids peak | Court wall |
|---|---:|---:|---:|---:|---|---:|
| `drm-court-1798207958` (both, 32) | 21 s | 23 s | 50,185 B | 428,367,872 B | `oom_kill=0`, 29 | 16,991 ms |
| `drm-court-1798207983` (court, 500) | 197 s | 198 s | 442,131 B | 374,378,496 B | `oom_kill=0`, 9 | 194,356 ms |

  Default 32: detect avg 20.12 ms (p50 16.98 / p95 40.83 / max 41.49 ms);
  restored A avg 175.11 ms (p50 205.57 / p95 223.95 / max 232.52 ms); B avg
  255.87 ms (p50 275.13 / p95 306.80 / max 315.85 ms). Sustained 500: detect
  avg 19.70 ms (min 0.228 / p50 16.94 / p95 41.27 / max 47.35 ms); restored A
  avg 174.54 ms (min 106.04 / p50 203.82 / p95 224.33 / max 245.15 ms); B avg
  255.39 ms (min 185.42 / p50 281.76 / p95 306.67 / max 321.82 ms). Run-to-run
  variance checked across new receipts: default court wall 16,756 ms
  (`drm-court-1798207695`) vs 16,991 ms (`7958`), RSS growth 132 vs 136 KiB,
  FD growth 0 both; sustained court wall 190,453 ms (`drm-court-1798207727`)
  vs 194,356 ms (`7983`), detect avg 20.06 vs 19.70 ms, RSS growth 216 vs
  188 KiB, FD growth 0 both (`7727` predates the receipt split and its
  summary line hit the 600-char bound; `7983` is the clean final artifact).

### What this record proves

- Inside the bounded Docker lab without KVM, host devices or network, the
  feature-gated guest court closes kill-during-B quarantine deferral with an
  explicit safe rule: no reclamation before reap + DRM master reacquisition;
  fence evidence preferred, owner-death drop-only fallback never reuses
  storage; no double release (accounting assert); `release_stale=0`,
  `reused_quarantined=0`, `deferred=0`.
- Deterministic fault fixtures cover pool exhaustion/refusal, quarantine
  saturation/refusal/reuse rejection, unsignaled fence/timeout paths, and
  stale/duplicate completions after reclamation without corrupting ledger or
  buffers; one long-lived coordinator completed 500 seeded recoveries / 1500
  exact-oracle frames with constant post-warmup FD count and bounded RSS.
- Default and feature builds/clippy/tests, authority-boundary 6/6, faults
  101/101, seam/gl-seam remain green with the court code feature-gated.

### What this record does not prove

- No physical GPU, physical scanout, R2 or R3; no production DRM worker and no
  authority/Wayland client connection in the guest (recovery/fault cycles are
  coordinator-owned synthetic fixtures with a writeback oracle); no
  seat/logind/libseat, lock, input or session takeover. VKMS lacks syncobj and
  CRC; virtio-gpu cannot PRIME-import udmabuf/dma_heap; vgem absent; future
  timeline-point export `EINVAL`; owner-death-no-reuse fallback was not
  observed (`reclaimed_by_owner_death=0`); one sustained seed/count (`500`)
  under TCG, bound 4096 not exercised; TCG timings are not native performance.
  `./lab/run bench` and the 100k extended court were `NOT RUN` in this batch.
  The guest lab qualifies kernel-facing DRM semantics only and never touches
  the host.

## Record: 846f1fe (drm-court: guest VKMS/virtio-gpu atomic, ownership, DMA-BUF, syncobj and recovery court)

- **Scope:** extends the `c18a0aa` QEMU TCG guest harness with a feature-gated
  (`drm-court`) nine-item DRM recovery court (`src/backend/drm_court.rs`,
  `src/backend/drm_court_worker.rs`, `pikes drm-court-run`/`drm-court-worker`),
  `./lab/run drm-court` flags/defaults and summary verdict checks, and a 6th
  `authority_boundary` test. Default authority/worker builds are unchanged.
  **All evidence is synthetic/virtual-kernel (VKMS + virtio-gpu in QEMU TCG);
  no physical GPU/R2/R3.**
- **Court configuration (`drm-court-1798206652`):** mode=both, seed=20261225,
  count=32, max_seconds=60; verdict PASS; QEMU exit 0; container exit 0;
  probe `PASS` (`ok=96 unsupported=9 failed=0`); court `PASS` (`ok=94
  unsupported=4 failed=0`).

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run doctor` | **PASS** | 4 GiB/zero swap/2 CPU/256 PID; QEMU 11.1.4, `/dev/kvm=absent`, isolation/pins verified. | `doctor-1798206643` |
| `./lab/run fmt-fix`, `fmt` | **PASS** | Formatting applied/checked. | `fmt-fix-1798206641`, `fmt-1798206641` |
| `./lab/run clippy` | **PASS** | Default-feature clippy `--all-targets -- -D warnings` exit 0. | `clippy-1798206641` |
| `./lab/run shell -- cargo clippy --locked --offline --all-targets --features drm-court -- -D warnings` | **PASS** | Feature `drm-court` clippy exit 0 (also `shell-1798206502`/`6543`). | `shell-1798206642` |
| `./lab/run test` | **PASS** | **80 passed + 1 ignored**: 36 lib, 6 `authority_boundary`, 8 bench, 1 faults, 8 hostile, 21 integration; 29 s, peak 49,295,360 B, `oom_kill=0`, `pids.peak=13`. | `test-1798206558` |
| `./lab/run faults` | **PASS** | 101/101 copy+arena; 2 s, peak 24,301,568 B, `pids.peak=8`, `oom_kill=0`. | `faults-1798206590` |
| `./lab/run bench` | **PASS** | 8/8 (software SHM headless; e.g. workload2 split arena 68,695.5 vs mono 41,825.3 fps = 1.64×); no GPU claim. | `bench-1798206594` |
| `./lab/run seam` | **PASS** | Feature clippy; probe 1/1; `authority_boundary` 6/6. | `seam-1798206606` |
| `./lab/run gl-seam` | **PASS** | Feature clippy; GL lib oracle 1/1; `egl_probe` lib test 1/1; boundary 6/6; release `accelerated_gl` 5/5; 23 s, peak 500,142,080 B, `oom_kill=0`. | `gl-seam-1798206613` |
| `./lab/run drm-court` | **PASS** | mode=both seed=20261225 count=32; probe `ok=96 unsupported=9 failed=0`, court `ok=94 unsupported=4 failed=0`, court wall 13,914 ms; guest 18 s, container 18 s, serial 43,839 B, QEMU exit 0, container peak 393,777,152 B, `oom_kill=0`, `pids.peak=9`. | `drm-court-1798206652` |
| `./lab/run drm-court --mode probe` | **PASS** | Probe-only qualification after flags: guest 4 s, serial 12,597 B (pre-flag probe-only `drm-court-1798205229`: guest 4 s, serial 12,599 B, peak 341,291,008 B, `oom_kill=0`, `pids.peak=9`). | `drm-court-1798206646`, `drm-court-1798205229` |
| `./lab/run drm-court --court --count 5` | **PASS** | 5-boundary court; guest 8 s, serial 12,380 B. | `drm-court-1798206467` |

- **Capability qualification (guest `PIKES-DRM-PROBE`, synthetic):**

| Driver/node | Observed support | Observed gaps |
|---|---|---|
| VKMS `/dev/dri/card0` | dumb, ADDFB2/GETFB2/RMFB; atomic (`TEST_ONLY` invalid→EINVAL, valid→commit; atomic commit; `DRM_CLIENT_CAP_ATOMIC`/`UNIVERSAL_PLANES`/`WRITEBACK_CONNECTORS`); atomic + legacy page-flip `FLIP_COMPLETE`; vblank; `CRTC_GET_SEQUENCE`; `OUT_FENCE_PTR`; `IN_FENCE_FD`; writeback connector exact pixel (`AR24,XR24,AB24,XR48,AR48,RG16`); PRIME import/export of udmabuf and `dma_heap/system`; udmabuf/dma_heap sync/export/import sync_file | syncobj binary/timeline `EOPNOTSUPP`; no `CRC_SOURCE` property; `addfb2_modifiers=1` (33 formats/1 modifier) |
| virtio-gpu `/dev/dri/card1` + `/dev/dri/renderD128` | atomic, page-flip, vblank, out-fence/in-fence; binary + timeline syncobj (create/signal/query/wait/export/import, incl. importing a DRM out-fence); cross-device `virtio_gpu→vkms` PRIME | PRIME import of udmabuf/`dma_heap/system` `ENODEV`; no writeback connector; no CRC; no `addfb2_modifiers`; renderD128 client caps `EACCES` |
| Cross-driver/misc | `virtio_gpu→vkms` PRIME export+import OK | `vkms→virtio_gpu` import `ENODEV`; only `dma_heap/system`; vgem module absent; future timeline-point `SYNCOBJ_HANDLE_TO_FD` `EINVAL` (alternative pending out-fence as `IN_FENCE` verified) |

- **Nine-item court matrix (`drm-court-1798206652`, synthetic virtual-kernel):**

| Item | Result / observed evidence |
|---|---|
| 1. VKMS atomic | PASS: driver discovery `card0=vkms` master=yes; plan connector 53/crtc 45/plane 35 at 640×480; `TEST_ONLY` invalid `EINVAL`, valid commit `crtc_id=45 fb_id=57` |
| 2. Framebuffer retirement | PASS: dumb FB pair + PRIME FB; retire only after flip+vblank+out-fence (`getfb2_after=ENOENT`, destroy_dumb OK); `RMFB` while pending allowed, retired-FB reuse rejected (`MODE_ATOMIC flags=0x500 EINVAL`); 2 live FBs |
| 3. Pending flip / out-fence / master close | PASS: out-fence signaled and ordered after flip event; second nonblock commit `EBUSY` (flags=0x601); stale token rejected, duplicate event absent; legacy page-flip OK; master-close pending flip close 32 ms in this artifact (19–35 ms across dev receipts), old pending event unobservable, reopen master + commit OK |
| 4. Worker ownership | PASS: coordinator holds no DRM fds/master; worker epoch 10 pid 104 VKMS master=yes fd_count=6; 33 spawns / 32 replacements; all masters reacquired; 8 live-old-worker handoffs reaped; final kill detect 14.7 ms |
| 5. DMA-BUF lifetime | PASS: `udmabuf`+`dma_heap_system` sources and writeback target created (640×480, 1,228,800 B each); 3 fds passed via `SCM_RIGHTS`; PRIME import to VKMS FB; independent writeback oracle exact; 32 reimports; overwrite-after-proven-release exact (frame 14700, epoch 11); quarantine never reused; worker fds closed on kill, coordinator dma-buf survived; `virtio_gpu_prime_import=ENODEV` reported |
| 6. Syncobj / explicit sync | PASS on virtio-gpu: binary unsignaled wait blocked 20 ms, signal/wait/export/import OK; timeline wait timeout 20 ms `ETIME`, signal 5 then 2 query=5, export signaled point 5, transfer 5→9 query=9, cross-thread wait blocked 127 ms; out-fence→syncobj OK; cross-device `vkms out-fence→virtio_gpu syncobj` OK; `IN_FENCE` acquire-before-sample with unsignaled VKMS pending out-fence: `in_fence_unsignaled_at_submit=true`, `fence_acquisitions=1`, `pre_signal_flip_event=none`, fence signaled after acquire (wait 0 ms in this artifact; 14 ms in 6453/6467), post-signal `FLIP_COMPLETE(seq=97)`. Gaps: VKMS syncobj `EOPNOTSUPP`, future timeline-point export `EINVAL`, vgem absent |
| 7. Validation | PASS: stale epoch rejected unchanged (old 7000/current 11; 9 stale); oversized message rejected (`max_bytes=4096`); unexpected fd rejected and closed (coordinator fd 11→11); duplicate rejected 32×; malformed 1; old-worker stale 8; `release_by_evidence=96 release_stale=0 reused_quarantined=0` |
| 8. Recovery | PASS: 32 recoveries / 96 verified frames; restored A exact + flip/vblank/sequence/out-fence/writeback fence evidence, then B exact; oracle `exact_RGB_XRGB8888`; boundaries idle=8, submit=6, after_flip=5, retiring=5, handoff=8; `separate_metrics=guest_synthetic_fixture_not_authority` |
| 9. Stress / bounds | PASS: seed 20261225, 32/32 completed, court wall 13,914 ms, 3 boundaries deferred at quarantine cap; quarantine 32 buffers/39,321,600 B (released at teardown, zero active reuse); pools dmabuf/fb/syncobj 16 each (saturated/reclaimed); coordinator fd 4→10→40 max 42, post-warmup growth 30 (bound 48); RSS 2,504→3,948→4,040 KiB, post-warmup growth 92 KiB (bound 131,072 KiB); worker fd max 8, RSS max 2,992 KiB |

- **TCG timing record (kept separate from native performance):**

| Run | Guest wall | Container wall | Serial | Container peak | OOM / pids peak |
|---|---:|---:|---:|---:|---|
| `drm-court-1798206652` (both, 32) | 18 s | 18 s | 43,839 B | 393,777,152 B | `oom_kill=0`, pids 9 |
| `drm-court-1798205229` (probe-only) | 4 s | 5 s | 12,599 B | 341,291,008 B | `oom_kill=0`, pids 9 |
| `drm-court-1798206467` (court, 5) | 8 s | — | 12,380 B | — | — |

  Recovery court metrics (all guest synthetic, separate from authority): detect
  avg 18.55 ms (total 593.5 ms); restored A min 109.5 / avg 164.5 / max
  226.5 ms (total 5,263.0 ms); B avg 238.6 ms (total 7,635.5 ms); court wall
  13,914 ms (`item8_recovery_summary` 13,907 ms). These are QEMU TCG guest
  timings and must not be presented as native performance.

### What this record proves

- Inside the bounded Docker lab without KVM, host devices or network, a pinned
  guest kernel + minimal initramfs exposes VKMS, virtio-gpu, udmabuf and
  `dma_heap/system`, and the feature-gated court executes real kernel DRM
  ioctls: atomic TEST_ONLY/commit, evidence-gated FB retirement, pending-flip
  supersession/`EBUSY`, master-close behavior, coordinator/worker ownership,
  SCM_RIGHTS udmabuf/dma_heap PRIME scanout + writeback exact oracle,
  binary/timeline syncobj, out-fence/IN_FENCE ordering, stale/duplicate/
  oversized/fd-injection validation, 32 seeded recoveries with exact restored A
  then B, a 32-buffer quarantine cap, and bounded FD/RSS/quarantine trends.
- Default and feature builds, boundary isolation (6/6), software courts and the
  lab isolation/pin checks still pass.

### What this record does not prove

- No physical GPU, physical scanout, R2 or R3; no production DRM worker and no
  authority/client Wayland connection in the guest (recovery cycles are
  coordinator-owned synthetic fixtures with a writeback pixel oracle); no
  seat/logind/libseat, lock, input or session takeover. VKMS lacks syncobj and
  CRC; virtio-gpu cannot PRIME-import udmabuf/dma_heap; vgem is absent; future
  timeline-point export returns EINVAL; kill-during-B can defer at the
  quarantine cap; TCG timings are not native performance. The guest lab
  qualifies kernel-facing DRM semantics only and never touches the host.

## Record: c18a0aa (lab: QEMU TCG guest harness and VKMS/DRM capability qualification)

- **Scope:** adds the non-default `drm-court` feature (`libc = "=0.2.192"`
  optional, no new crate fetch), `src/backend/drm_probe.rs`, `lab/drm_image.sh`
  (explicit bounded network phase building pinned guest artifacts),
  `lab/drm_court.sh` (offline bounded QEMU TCG execution), `lab/guest.lock`,
  `./lab/run drm-image` and `./lab/run drm-court`, the `-m2-drm` image
  (`sha256:2091d47b…`), and a 5th `authority_boundary` test. All evidence is
  synthetic/virtual-kernel (VKMS + virtio-gpu); no physical GPU/R2/R3.
- **Image and guest pins:** image
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m2-drm` (223 packages, QEMU/qemu-img
  `11.1.4-1`, adds `qemu-system-x86 qemu-img qemu-hw-display-virtio-gpu
  qemu-hw-display-virtio-gpu-pci cpio`); `lab/guest.lock`: linux
  `7.3.9.arch1-1`, busybox `1.36.1-4`, kernel image sha
  `39a4c5b0…2698c`, initramfs sha `db854a56…209c` (1,061,725 B), kernel config
  sha `7d891bc5…5d25`, packages sha `e4ed0472…4816`, builder script sha
  `d164a600…3433`, 9 modules (vkms, virtio_dma_buf, virtio-gpu, netfs, 9pnet,
  9p, 9pnet_virtio, ttm, drm_ttm_helper).

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run doctor` | **PASS** | Guest tools present (QEMU 11.1.4, qemu-img, cpio), `/dev/kvm=absent`, isolation/pins verified. | `doctor-1798205192` |
| `./lab/run image` | **PASS** | Built `-m2-drm` image; 223 packages; QEMU 11.1.4. | `image-1798204237` |
| `./lab/run drm-image` | **PASS** | Built and verified immutable guest cache and `lab/guest.lock` (`vmlinuz`/`initramfs`/`config`/`packages` hashes match the lock); 12 s container. | `drm-image-1798205202` |
| `./lab/run drm-court` | **PASS** | Probe-only qualification: guest 4 s, container 5 s, serial 12,599 B, QEMU exit 0, peak 341,291,008 B, `oom_kill=0`, `pids.peak=9`; `ok=96 unsupported=9 failed=0`. | `drm-court-1798205229` |
| `./lab/run fmt`, `clippy` | **PASS** | Default formatting and clippy exit 0. | `fmt-1798205121`, `clippy-1798205121` |
| `./lab/run test` | **PASS** | **79 passed + 1 ignored**: 36 lib, 5 `authority_boundary`, 8 bench, 1 faults, 8 hostile, 21 integration; 45 s, peak 567,193,600 B, `oom_kill=0`. | `test-1798204967` |
| `./lab/run faults` | **PASS** | 101/101 copy+arena; 12 s, peak 25,288,704 B, `oom_kill=0`. | `faults-1798205015` |
| `./lab/run bench` | **PASS** | 8/8 software SHM headless; no GPU claim. | `bench-1798205030` |
| `./lab/run seam` | **PASS** | Probe 1/1; boundary 5/5. | `seam-1798205054` |
| `./lab/run gl-seam` | **PASS** | 5/5 release `accelerated_gl`; boundary 5/5; 24 s, peak 514,588,672 B, `oom_kill=0`. | `gl-seam-1798205066` |

- **Capability qualification (`drm-court-1798205229`, synthetic virtual-kernel,
  guest `PIKES-DRM-PROBE`, `summary=ok=96 unsupported=9 failed=0`):** VKMS
  card0 supports dumb/ADDFB2/GETFB2/RMFB, atomic `TEST_ONLY` (invalid→EINVAL,
  valid→commit), atomic/legacy page-flip `FLIP_COMPLETE`, vblank,
  `CRTC_GET_SEQUENCE`, `OUT_FENCE_PTR`, `IN_FENCE_FD`, writeback connector
  exact pixel (`AR24,XR24,AB24,XR48,AR48,RG16`), PRIME import/export of udmabuf
  and `dma_heap/system`, and dma-buf sync_file export/import on those providers;
  gaps: syncobj unsupported (`EOPNOTSUPP`), no CRC source. virtio-gpu
  card1/renderD128 supports atomic, page-flip, vblank, out-fence/in-fence,
  binary + timeline syncobj incl. importing DRM out-fence; gaps: PRIME import
  of udmabuf/dma_heap `ENODEV`, no writeback, no CRC, no `addfb2_modifiers`.
  Cross-driver `virtio_gpu→vkms` PRIME OK, `vkms→virtio_gpu` `ENODEV`; only
  `dma_heap/system`; vgem absent; render node client caps `EACCES`.

### What this record proves

- The pinned guest kernel, module closure, deterministic initramfs and
  read-only 9p staging boot and run inside the bounded Docker lab via QEMU TCG
  with no KVM, host devices or network execution; the feature-gated probe
  executes real kernel DRM ioctls and reports VKMS/virtio-gpu capabilities and
  exact errnos under synthetic labels; `drm-image`/`drm-court` pin/cache
  verification, timeouts, serial cap and teardown are exercised.

### What this record does not prove

- No physical GPU, physical scanout, seat/logind/libseat, lock, production DRM
  worker, R2 or R3. VKMS syncobj/CRC gaps and virtio-gpu udmabuf/dma_heap PRIME
  `ENODEV` are pinned virtual-driver properties; TCG timings are not native
  performance. The guest is a disposable test VM inside the lab and never
  touches the host.

## Record: working tree (M2 pre-work: read-only EGL/software capability probe)

- **Scope (uncommitted at time of writing, commit pending):** adds the
  feature-gated `src/backend/egl_probe.rs` (compiled only with non-default
  `accelerated-gl`, gated in `src/backend/mod.rs`; no new dependency,
  `Cargo.toml`/`Cargo.lock` unchanged), `pikes egl-caps`
  (`src/main.rs`), `./lab/run egl-caps` (read-only repo container, network
  none, request 4 GiB/2 CPU/256 PID, timeout 600 s) and a 4th
  `authority_boundary` test (`egl_probe_is_cfg_gated_and_only_under_backend`).
  The probe uses documented Smithay 0.7.1 EGL/GlesRenderer APIs plus
  `smithay::backend::egl::ffi::egl` extension queries; it uses `unsafe` only
  for documented EGL FFI calls with `SAFETY` comments. **Capability probe only
  — no M2(b) DMA-BUF/explicit-sync protocol, no hardware/DRM path.**
- **Observed findings (artifact `egl-caps-1798202052`, exit 0, 1 s, peak
  276,406,272 B, `oom_kill=0`, `pids.peak=28`):**
  - EGL client `1.5 libglvnd`; display vendor `Mesa Project`, EGL `1.5`,
    client APIs `OpenGL OpenGL_ES`; environment
    `EGL_PLATFORM=surfaceless`, `LIBGL_ALWAYS_SOFTWARE=1`,
    `GALLIUM_DRIVER=llvmpipe`, `LP_NUM_THREADS=2`,
    `MESA_SHADER_CACHE_DISABLE=true`.
  - Extensions: `EGL_MESA_platform_surfaceless` (client=yes, not a display
    extension), `EGL_EXT_image_dma_buf_import` (display=yes),
    `EGL_EXT_image_dma_buf_import_modifiers` (display=yes),
    `EGL_KHR_image_base`/`EGL_KHR_gl_texture_2D_image` (display=yes),
    `EGL_KHR_fence_sync` (display=yes; sync object creation `ok`, `native=no`);
    **absent:** `EGL_MESA_image_dma_buf_export` and
    `EGL_ANDROID_native_fence_sync` (client and display), so native fence fd
    export is unavailable and DMA-BUF export is not attempted (missing
    prerequisite `EGL_MESA_image_dma_buf_export`).
  - DMA-BUF format tables: 114 texture formats / 80 render formats;
    `ARGB8888/Linear` and `XRGB8888/Linear` present.
  - GLES vendor `Mesa`, renderer `llvmpipe (LLVM 23.1.5, 256 bits)`
    (`is_llvmpipe=yes`), version `OpenGL ES 3.2 Mesa 26.3.2-arch1.1`, GLSL ES
    `3.20`; `GL_OES_EGL_image`, `GL_OES_EGL_sync`,
    `GL_EXT_memory_object`/`GL_EXT_memory_object_fd` present.
  - EGL devices: one device `0:software=true`; no `EGL_EXT_device_drm`; render
    node property query fails.
  - Device nodes: `/dev/dri` absent, `/dev/udmabuf` absent, `/dev/dma_heap`
    absent; `dev_drm_related_nodes=none`, `dev_syncobj_nodes=none`;
    `/sys/class/drm` lists `card1`, connectors and `renderD128` (read-only
    sysfs visibility only); opening `/dev/dri/renderD128` and `/dev/dri/card0`
    fails `ENOENT`; `GbmDevice::new` not attempted because open failed.
  - **Exact blocker fact:** in the default container, llvmpipe surfaceless EGL
    cannot export a real dma-buf fd (no `EGL_MESA_image_dma_buf_export`); there
    is no exporter/import device node to test a real dma-buf. No bounded real
    dma-buf test path is feasible in the default lab; see
    `docs/m2-hardware-plan.md` §1/§7 for the authorization needed.
- **Commands and validation (in the bounded lab):**

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run doctor` | **PASS** | 4 GiB/zero swap/2 CPU/256 PID, isolation and pins verified. | `doctor-1798202012` |
| `./lab/run egl-caps` | **PASS** | Read-only probe; exit 0, 1 s, peak 276,406,272 B, `oom_kill=0`; findings above. | `egl-caps-1798202052` |
| `./lab/run fmt-fix`, `fmt`, `clippy` | **PASS** | Formatting applied/checked; default-feature clippy `--all-targets -- -D warnings` exit 0. | `fmt-fix-1798202069`, `fmt-1798202069`, `clippy-1798202069` |
| `./lab/run seam` | **PASS** | Feature clippy; probe 1/1; `authority_boundary` 4/4. | `seam-1798202070` |
| `./lab/run gl-seam` | **PASS** | Feature clippy; GL lib oracle 1/1; `egl_probe` lib test 1/1; boundary 4/4; release `accelerated_gl` 5/5; 23 s, peak 535,330,816 B, `oom_kill=0`. | `gl-seam-1798202070` |
| `./lab/run test` | **PASS** | **78 passed + 1 ignored**: 36 lib, 4 `authority_boundary`, 8 bench, 1 faults, 8 hostile, 21 integration; 32 s, peak 399,130,624 B, `oom_kill=0`, `pids.peak=52`. | `test-1798202094` |
| `./lab/run faults` | **PASS** | 101/101 copy+arena; copy FD 12→12 / RSS 4,384→4,388 KiB (+4); arena FD 12→12 / RSS 4,404→4,408 KiB (+4). | `faults-1798202127` |

### What this record proves

- The pinned lab image supports surfaceless software EGL (Mesa llvmpipe) and
  advertises DMA-BUF **import** extensions/formats, while exposing no DMA-BUF
  **export** extension and no DRM/udmabuf/dma-heap/syncobj device nodes.
- Feature gating, `authority_boundary` isolation and default/feature builds
  still pass; the probe is read-only and network-disabled.

### What this record does not prove

- No real DMA-BUF export/import, explicit sync, modifier negotiation, DRM/KMS,
  GBM allocation, seat or hardware acceleration behavior; no M2(b)/(c) or
  harness recovery claim. M2(b)/(c)/Hardware court are **BLOCKED** (see
  `docs/m2-hardware-plan.md` and D27).

## Record: d56f290 (extended 100,000-recovery court re-run after GL worker refactors)

- **Scope:** re-ran the full bounded lab court on current HEAD `d56f290`
  (which only records the M2(a) `333e6d4` experiment) to verify that the
  `c8b68d2`/`333e6d4` GL-worker and image refactors did not change the
  software/SHM extended-court behavior. No code changes were made for this
  re-run; the values were cross-checked against the artifacts and the
  `667438e` baseline record (not rewritten).
- **Commands and results (all exit 0, `timed_out=no`, no OOM):**

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run doctor` | **PASS** | Bounded lab and isolation verified. | `doctor-1798201246` |
| `./lab/run fmt`, `clippy` | **PASS** | `./lab/run fmt` exit 0 (`fmt-1798201248`); `./lab/run clippy` exit 0, 1 s (`clippy-1798201249`). | `fmt-1798201248`, `clippy-1798201249` |
| `./lab/run test` | **PASS** | **77 passed + 1 ignored**: 36 lib, 3 `authority_boundary`, 8 bench, 1 faults, 8 hostile, 21 integration (the 4th boundary test was added later in the working-tree probe record). 30 s, peak 117,948,416 B, `pids.peak=13`. | `test-1798201251` |
| `./lab/run faults` | **PASS** | 101/101 seeded recoveries copy+arena; 2 s, peak 23,920,640 B, `pids.peak=8`. | `faults-1798201282` |
| `./lab/run faults-extended` shard 0/4 | **PASS** | 25,000/25,000; 123 s; peak 315,936,768 B (315.9 MB); `pids.peak=28`; `oom_kill=0`, `docker_oom_killed=false`. | `faults-extended-1798201286` |
| `./lab/run faults-extended` shard 1/4 | **PASS** | 25,000/25,000; 121 s; peak 55,017,472 B (55.0 MB); `pids.peak=9`; `oom_kill=0`. | `faults-extended-1798201411` |
| `./lab/run faults-extended` shard 2/4 | **PASS** | 25,000/25,000; 121 s; peak 55,218,176 B (55.2 MB); `pids.peak=9`; `oom_kill=0`. | `faults-extended-1798201533` |
| `./lab/run faults-extended` shard 3/4 | **PASS** | 25,000/25,000; 121 s; peak 55,562,240 B (55.6 MB); `pids.peak=9`; `oom_kill=0`. | `faults-extended-1798201655` |

- **Extended court totals:** **100,000/100,000** recoveries; per-court static
  snapshots 20,000, continuous updates 20,000, concurrent multi-client 20,000,
  retired/resume-arena-reuse 10,000, IPC backpressure saturation 10,000,
  output-establishment failures 10,000, mixed adversarial 10,000; 32 sessions;
  test wall **482,826 ms** (~482.83 s) = shard walls 120,653 + 120,705 + 120,707
  + 120,761 ms; container durations 123/121/121/121 s; 0 timeouts/OOM.
- **Invariants expected == observed (receipt sums across all four shards):**
  `workers_spawned` 113,793; `restarts` 123,793; `spawn_refusals` 10,000;
  `output_failures` 10,000; `rejected_commits` 10,000; `stale_rejected`
  10,734; `duplicates_ignored` 1,602; `accepted_connections` 1,580;
  `pixel_checks` 263,891; `commits_observed` 770,028; `callbacks` 780,028;
  `releases` 780,028; `buffer_overwrites` 89,251. Max FD 15; max RSS
  8,208 KiB; max RSS growth/span 32 KiB (mixed adversarial), others 0–28 KiB;
  `reader_epoch_max` 65 (backpressure; 4 retired, 1 mixed/static);
  `snapshots_max` 64; `outbound_peak_max` 0; `arena_retiring_max` 2/1.
- **Artifact verification note:** all counts were re-summed from the four
  `faults-extended-shard-*-of-4.json` receipts and match the run summary except
  `callbacks`: the receipts sum to **780,028** (equal to `releases`), not
  770,028 (`commits_observed` 770,028 differs because the backpressure court
  observes 162,500 callbacks/releases against 160,000 observed commits per
  shard). Container metrics also match (e.g. shard peaks 315,936,768 /
  55,017,472 / 55,218,176 / 55,562,240 B; `docker_oom_killed=false`).
- **Deltas vs `667438e` (baseline record kept unchanged):** all invariant
  counts are identical to `667438e`; baseline RSS is lower (~2.9–3.0 MiB vs
  ~3.7–3.8 MiB; observed post-warmup non-backpressure `rss_min_kib`
  2,796–2,952 and `rss_max_kib` up to 3,196; backpressure max 8,208 vs 9,036
  KiB); latency distributions have the same shape (worst-of-shards tables are
  in the artifacts). No behavior regression observed in the software/SHM
  extended court; **no hardware/DRM/X-R2/R3 claim**.

### What this record proves

- On HEAD `d56f290` (after M2 Step 0 and M2(a) GL-worker refactors), the
  bounded lab's 100,000-recovery extended court still passes 100/100%, all
  expected==observed invariants hold, FD/RSS/quarantine bounds remain flat, and
  container peak memory/OOM counters show no stress failure. Counts are
  identical to `667438e`.

### What this record does not prove

- It is software SHM headless evidence only; no hardware acceleration,
  DMA-BUF, explicit sync, DRM/KMS/VKMS scanout, seat/master reacquisition,
  device-loss or R2/R3 recovery. The extended court is separately invoked and
  not part of routine `./lab/run test`.

## Record: 333e6d4 (M2 step (a): feature-gated software-GL worker import/compose/readback and seeded recovery experiment)

- **Scope:** commit `333e6d4` adds the non-default feature
  `accelerated-gl = ["accelerated-seam"]` (`default = []` and `Cargo.lock`
  unchanged; no new direct dependency; one package), the feature-gated
  `src/backend/gles_worker.rs` worker (worker-owned `GlesRenderer`/surfaceless
  EGL on Mesa llvmpipe, offscreen XRGB8888 target, authority sealed-SHM snapshot
  `import_memory` → background + layer draw → `copy_framebuffer`/`map_texture`
  readback → existing output write; public `GlesCompositor`/`GlesLayer` reused
  by the monolithic control), shared worker helpers in
  `src/backend/worker.rs` (`worker_send`, `send_completion_message`,
  `report_presentation_with_fault`, `load_pixels`, `FaultState`/`FaultPoint`),
  neutral `PresenterMode::{Software, Accelerated}` (`--presenter
  software|accelerated`, clear missing-feature error, `worker_presenter=` in
  status), the authority-boundary `gles_worker` gate check (3 boundary tests),
  `./lab/run gl-seam` (`PIKES_GL_SEAM_TIMEOUT=1200`), and feature-gated
  `tests/accelerated_gl.rs`. **Software-GL contract experiment only — no
  hardware acceleration, no DRM/KMS scanout, no R2/R3 claim.**
- **Artifact verification note:** the task-guide values were checked against
  `Cargo.toml`, `lab/manifest.env`, `lab/run`, `lab/image.lock`,
  `src/backend/gles_worker.rs`, `src/backend/worker.rs`, `src/main.rs`,
  `src/session/mod.rs`, `src/backend/mod.rs`, `tests/accelerated_gl.rs`,
  `tests/authority_boundary.rs`, `tests/common/mod.rs` and the named artifacts.
  **No numerical mismatches were found.** Two wording nuances: (1) the
  two-layer unit scene (160x120 at 0,0; 40x30 at 27,19) is offset/overlapping
  but is not clipped by the 320x240 output, so clipping-to-bounds is not
  literally exercised there (the source comment calls it "clipped/overlapping");
  (2) worker RSS `85,540–86,980 KiB` is ~83.5–84.9 MiB (~87.6–89.1 MB decimal),
  so the "~85–87 MB" shorthand is approximate.
- **EGL/platform/format findings:** image
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m2`, Mesa `1:26.3.2-1`; surfaceless
  EGL works with no `/dev/dri`, display socket or network
  (`EGLSurfacelessDisplay`/`EGL_MESA_platform_surfaceless`); the worker sets
  `EGL_PLATFORM=surfaceless`, `LIBGL_ALWAYS_SOFTWARE=1`,
  `GALLIUM_DRIVER=llvmpipe`, `LP_NUM_THREADS=2`,
  `MESA_SHADER_CACHE_DISABLE=true` before EGL init; configless
  `EGLContext::new` succeeds; `GlesRenderer::new` uses nearest filters;
  `Fourcc::Xrgb8888`/`Argb8888` map to Smithay `BGRA_EXT` and little-endian
  `[B,G,R,A]` matches output order; background is drawn from a 1x1 exact XRGB
  texture scaled to 320x240 (not a clear color); `copy_framebuffer(...,
  Fourcc::Xrgb8888)` rows match the output top-to-bottom (no flip); output
  alpha is forced to `0xFF`; only documented Smithay EGL display/renderer
  construction and inherited fd ownership use `unsafe` (no fork or custom GL
  bindings).

### Commands and results

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run fmt-fix`, `fmt`, `clippy` | **PASS** | Formatting applied/checked and default-feature clippy `--all-targets -- -D warnings` exit 0; `exit_status=0`, `timed_out=no`, no OOM. | `fmt-fix-1798191512`, `fmt-1798192143`, `clippy-1798192132` |
| `./lab/run seam` | **PASS** | Feature clippy; probe unit test 1/1; `authority_boundary` 3/3 (adds `accelerated_gl_worker_is_cfg_gated_and_only_under_backend`); exit 0, peak 65,253,376 B. | `seam-1798192143` |
| `./lab/run gl-seam` | **PASS** | Offline bounded feature clippy; GL lib oracle 1/1; `authority_boundary` 3/3; release `accelerated_gl` 5/5. 37 s, peak 1,398,407,168 B, `oom_kill=0`, `pids.peak=52`. | `gl-seam-1798192145` |
| `./lab/run test` | **PASS** | **77 passed + 1 ignored**: 36 lib unit, 3 `authority_boundary`, 8 bench, 1 faults, 8 hostile, 21 integration; ignored `faults_extended` separately invoked. 33 s, peak 398,479,360 B, `oom_kill=0`. | `test-1798192184` |
| `./lab/run faults` | **PASS** | 101/101 seeded recoveries on copy and arena, seed `0x50696b6573210001`, 63 iterations; copy FD 12→12 / RSS 4,296→4,300 KiB (+4); arena FD 12→12 / RSS 4,504→4,508 KiB (+4). | `faults-1798192219` |
| `./lab/run bench` | **PASS (8 bench tests); informational budget FAIL** | Release, 8/8, 10 s, peak 258,064,384 B. Five-path CPU/frame: direct 19.66, monolithic 44.00 (client 15.13 + server 28.87, p50 42.9), split copy 64.35 (+46.2%, p50 55.2), mapped 76.88 (+74.7%, p50 70.0), arena 49.98 (+13.6%, p50 43.8). Budget line `split_cpu_budget_5pct=FAIL overhead_pct=13.6 (copy=46.2, mapped=74.7, arena=13.6; software SHM path)`. | `bench-1798192223` |

### Pixel oracle and two-process evidence

- **Unit oracle (`gl_compositor_matches_software_reference_pixels`, 1/1):**
  empty GL scene equals the exact background from `compose_views_into`; a
  two-layer XRGB scene (160x120 at 0,0 and 40x30 at 27,19) byte-matches
  `compose_views_into`; unit source pixels deliberately carry alpha `0x00` and
  the output alpha is forced to `0xFF`.
- **Real client (`gl_worker_real_client_pixel_oracle_and_two_processes`):**
  initial background output is exact; fixture frames 1–3 byte-match the
  independent `expected_output` and the software `compose_views_into`
  reference; `worker_presenter=accelerated`; authority PID != worker PID;
  output header PID == current worker PID; frame callbacks complete exactly
  once and releases are legal; `snapshot_bytes_copied == 76,800` per committed
  frame and `snapshots_created == committed_frames`; `accepted_connections=1`,
  IDs unchanged, stale/duplicates 0.

### Seeded recovery court (101 recoveries, seed `0x474c7365616d0001`)

- **Counts:** 101 recoveries in 65 iterations across 8 kill/pause kinds:
  `arm_replace` 36, `recv_pause` 13, `before_ready_pause` 11,
  `after_completion_pause` 10, `after_import_pause` 7,
  `before_completion_pause` 6, `idle_kill` 6, `startup_exit` 9,
  `restore_pause` 3.
- **Invariants asserted every iteration:** `accepted_connections=1`,
  `active_connections=1`, unchanged `active_connection_ids`, callbacks exactly
  once, legal releases, zero stale/duplicate completions, zero
  `in_flight`/`pending_callbacks`/`retired_workers`, expected
  `workers_spawned`, `snapshots <= 1`, `snapshots_created == committed_frames`,
  `snapshot_bytes_copied == committed_frames * 76,800` (recovery adds no new
  authority full-frame copy), and restored output header PID == current worker
  PID != authority PID.
- **Latency distributions (all 101, includes deliberate barrier holds):**
  - `detect_us`: p50 `0`, p95 `34,357`, p99 `60,477`, max `68,902`
  - `detect_to_running_us`: p50 `59,397`, p95 `85,164`, p99 `85,839`, max `87,616`
  - `kill_to_verified_ms`: p50 `61`, p95 `88`, p99 `88`, max `90` (`~2 ms` polling)
  - Notable per-kind: `arm_replace`/`recv_pause`/`idle_kill`/`after_completion_pause`
    have `kill_to_verified_ms` p50 61 / max 65; `startup_exit`,
    `before_ready_pause` and `restore_pause` have p50 86 / max 90 (process
    replacement/EGL setup dominates); `restore_pause` `detect_us` p50 60,477
    reflects the deliberate barrier hold.
- **Post-warmup trends (58 samples):** authority FDs 12/12, authority RSS
  3,356–3,360 KiB (base 3,356, final 3,360, +4 KiB); worker FDs 6/6; worker
  RSS 85,540–86,980 KiB.
- **PASS line:** `backend=software-GL(llvmpipe/surfaceless EGL)
  scope=nested contract experiment; recoveries=101 no_hardware_scanout=yes
  R2/R3=not_advertised`.

### Fault semantics and recovery-window behavior

- **Duplicate completion:** `before_completion_duplicate` is observed in
  `duplicates_ignored`, the frame callback still fires once, and later frames
  from the same worker do not replay the injection (one-shot consumption).
- **Stale-epoch completion:** `before_completion_stale_epoch` is observed in
  `stale_rejected`; the callback still fires once.
- **Unknown-sequence completion:** `before_completion_stale_seq` completes the
  frame callback exactly once with no duplicate effects.
- **Superseded/superseded-worker completion (`stale_exit`):** the paused old
  worker is not released; the authority's progress deadline moves to a new
  epoch and the replacement restores frame 7. Releasing the old worker
  afterwards increments `stale_rejected`; callback remains once, output remains
  frame 7 at the new epoch, snapshot bytes unchanged.
- **Restore during commit:** `restore_pause` holds the restored frame 7 (A)
  visible and defers the commit-B (frame 8) callback; the client's released
  backing is overwritten without a commit and the restored A remains correct.
  After the marker is released, frame 8 is presented with exactly one callback;
  `accepted_connections=1`, pending callbacks/in-flight 0, no extra snapshot
  bytes.
- **Second client / disconnect during recovery:** two clients are accepted;
  a kill at `before_ready_pause` leaves client 1 disconnected while client 2
  keeps its connection, progresses after restore (frame 2 then frame 3), and
  preserves `snapshot_bytes_copied` 153,600→230,400 (only the client commits).

### Monolithic GL control vs split GL worker (release, 200 frames, 20 warmup)

| Mode | CPU µs/frame | Latency µs p50 / p95 / p99 / max / mean | Snapshot |
|---|---:|---|---:|
| monolithic `GlesCompositor` (import→background+layer→readback→output write) | 263.79 | 146.16 / 153.58 / 186.34 / 223.02 / 147.54 | — |
| split GL worker (authority+worker 285.28 + client 18.06) | 303.34 total | 190.56 / 203.95 / 239.16 / 306.86 / 193.22 | 76,800 B/frame |

The software-llvmpipe split is slower per frame and higher latency than the
monolithic control. No acceleration claim, no hardware scanout, and R2/R3 are
not advertised.

### What this record proves

- The non-default `accelerated-gl` feature compiles a worker process that owns
  surfaceless-EGL/`GlesRenderer`, imports authority sealed-SHM snapshots as
  textures, composes background+layers into an offscreen target, reads back and
  publishes through the existing output file, all without GL/EGL/DRM types in
  the authority/default build.
- A real Wayland client sees byte-exact correct frames from a distinct worker
  process (header PID == worker PID != authority PID), with one-shot duplicate/
  stale fault semantics identical to the software worker.
- 101 seeded recoveries across the listed boundaries preserve the client
  connection/scene, legal callbacks/releases, zero stale/duplicate effects, no
  new authority full-frame copy (76,800 B per committed frame only), and bounded
  post-warmup FDs/RSS.
- Restore-during-commit defers the new callback correctly; a second client
  progresses while the first disconnects; the monolithic control and split
  worker share the same GL composition path and timing baseline is recorded.

### What this record does not prove

- No hardware acceleration, GPU/DRM/KMS/VKMS output, physical presentation or
  scanout, device-loss/reset, fence or DMA-BUF behavior, seat/master
  acquisition/reacquisition, or R2/R3 recovery; no hardware acceleration claim.
- `Argb8888` uses GL blending and is not covered by the byte-exact oracle
  (fixture XRGB8888); GL worker recomposes the full output on published updates
  (occlusion skip preserved), not incremental damage; llvmpipe replacement cost
  is ~61 ms p50 `kill→verified` (~86 ms p50 for kills during
  `before_ready`/`startup_exit`/`restore_pause`) with 85,540–86,980 KiB worker
  RSS; split GL is slower than the monolithic GL control.
- Passing 101 seeded recoveries is not proof of all interleavings.

## Record: c8b68d2 (M2 Step 0: pinned accelerated lab image + feature-gated compile-only Smithay seam probe)

- **Scope:** commit `c8b68d2` pins `pikes-lab-omarchy:4.6.3-arch2026-12-20-m2`
  (id `sha256:20019923c17bb29e4c5e81312464ab11b9bdaff4c3659698e9ff1cff205dddf6`,
  base unchanged
  `archlinux@sha256:ff915a70e9b20e35d4bd0b596df4d5955ad252c3df03b9fcc8f71890ea5ae334`,
  snapshot `2026/12/20`, 190 packages, `packages_sha256`
  `a1b3ff37cfae18c812b1fea39a90e7a6562a476a8e293d1f2cfa46a635b959de`), adds
  `mesa libdrm seatd systemd-libs libglvnd libinput` to `PIKES_PACKAGES`,
  adds the non-default `accelerated-seam` Cargo feature enabling Smithay 0.7.1
  `backend_drm`/`backend_gbm`/`backend_egl`/`backend_session_libseat`/
  `backend_udev`/`renderer_gl`, updates `Cargo.lock` via `./lab/run fetch`
  (new resolved crates `drm 0.14.1`, `drm-ffi 0.9.1`, `gbm 0.18.0`, `libseat
  0.2.4`, `udev 0.9.3`, `input 0.9.1`, `gl_generator 0.14.0`, `libloading
  0.8.9`; no new direct dependencies or `static_assertions`), adds the
  compile-only `src/backend/accelerated_probe.rs` (custom
  `Element + RenderElement<GlesRenderer>` with external authority metadata,
  custom `ExportFramebuffer<GbmBuffer>`, worker allocator/exporter/compositor
  aliases, frame/import/DRM/libseat/udev typechecks, local compile-time
  `Send`/`!Send` assertions), adds always-on `tests/authority_boundary.rs`,
  and adds `./lab/run seam` (offline bounded feature clippy + probe unit test
  + boundary feature test). **Step 0 only — compile-only seam and pinned
  image; no runtime GL/DRM/EGL initialization, no nested/software-GL worker,
  no GPU/DRM/VKMS evidence, no R2/R3 claim, no default feature change.**
- **Artifact verification note:** the task-guide values were checked against
  `lab/image.lock`, `lab/image-packages.lock`, `Cargo.toml`, `Cargo.lock`,
  `lab/manifest.env`, `lab/run`, `src/backend/accelerated_probe.rs`,
  `tests/authority_boundary.rs`, and the named artifacts. **No numerical
  mismatches were found.** Two provenance clarifications: (1) the top-level
  `doctor-1798190698/console.log` is the isolation probe; the pkg-config
  presence/version checks are in `doctor-1798190698/rustc/console.log`;
  (2) the actual feature-binary linkage check is `shell-1798190796`
  (`shell-1798190788`/`-1798190791` were earlier path probes that produced
  empty/wrong-path output). The previous image (`4.6.3-arch2026-12-20`, id
  `4326102d…`, 168 packages, `7bd97da8…`) is superseded/historical and is
  retained only for older records. The image builder failed once before
  succeeding because `libseat` is not an Arch package name
  (`image-1798190588`: `target not found: libseat`); `seatd` provides
  `libseat.pc`/libseat. The image transaction metrics
  (`image-1798190599/metrics.txt`) record `exit_status=0` and `duration_s=92`
  only; no `memory.peak` was captured for the image build.
- **Package versions observed (`lab/image.lock`,
  `image-1798190599/pkgconfig-versions.txt`):** Mesa `1:26.3.2-1`
  (`gbm.pc 26.3.2-arch1.1`), libdrm `2.4.134-1` (`libdrm.pc 2.4.134`),
  seatd `0.9.3-1` (`libseat.pc 0.9.3`), libglvnd `1.7.1-1` (`egl.pc 1.5`,
  `glesv2.pc 3.2`), systemd-libs `262.2-1` (`libudev.pc 262`), libinput
  `1.33.1-1` (`libinput.pc 1.33.1`). Python `3.14.10-1` and `llvm-lit
  23.1.7-3` were transiently installed as `rust`/`llvm` dependencies in the
  image transaction and removed by `pacman -Rdd` with a presence check;
  neither appears in `lab/image-packages.lock` (190 entries) or
  `image-1798190599/packages.txt`.

### Commands and results

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run image` | **PASS** (earlier `libseat` attempt FAIL) | New image id `sha256:20019923…`, 92 s, 190 packages, manifest sha256 `a1b3ff37…`; package install added Mesa/libdrm/seatd/libglvnd/libinput packages and recorded all seven pkg-config versions; transient python/`llvm-lit` removed and verified absent. Earlier attempt exited 1 in 2 s with `target not found: libseat`. No `memory.peak` in image metrics. | `lab/artifacts/image-1798190599`, `lab/artifacts/image-1798190588` |
| `./lab/run doctor` | **PASS** | Isolation probe: uid/gid 1000, `memory.max=4294967296`, `memory.swap.max=0`, `cpu.max=200000 100000`, `pids.max=256`, no-new-privileges, seccomp 2, caps 0, host display/session env unset, `--network=none`/no non-loopback interfaces, state writable. Toolchain and pkg-config: `pkgconf=/usr/sbin/pkg-config`; `pc_gbm=26.3.2-arch1.1`, `pc_egl=1.5`, `pc_glesv2=3.2`, `pc_libdrm=2.4.134`, `pc_libseat=0.9.3`, `pc_libudev=262`, `pc_libinput=1.33.1`; image pin matched `lab/image.lock`; no python. | `lab/artifacts/doctor-1798190698` (incl. `rustc/console.log`) |
| `./lab/run fetch` | **PASS** | Network-host fetch phase updated `Cargo.lock` with the new Smithay feature crates (`libudev-sys`, `io-lifetimes`, `linux-raw-sys 0.4.15`/`0.9.4`, etc.). This fetch ran against the prior image tag before the `-m2` image was committed. | `lab/artifacts/fetch-1798190435` |
| `./lab/run fmt-fix` / `fmt` / `clippy` | **PASS** | Formatting applied, default-feature `cargo fmt --check` and `cargo clippy --locked --offline --all-targets -- -D warnings` exit 0. | `lab/artifacts/fmt-fix-1798190720`, `fmt-1798190803`, `clippy-1798190803` |
| `./lab/run build` | **PASS** | Default-feature `cargo build --locked --offline` exit 0; default build unchanged (no renderer/DRM feature). | `lab/artifacts/build-1798190803` |
| `./lab/run seam` | **PASS** | Offline bounded feature clippy `--all-targets --features accelerated-seam -- -D warnings` exit 0; probe unit test 1 passed (`backend::accelerated_probe::tests::probe_compiles_and_external_ids_are_distinct`, 36 filtered out); `authority_boundary` 2 passed. Duration 13 s, memory peak 937,889,792 B, `oom_kill=0`, `pids.peak=51`. | `lab/artifacts/seam-1798190720` |
| `./lab/run test` | **PASS** | 76 passed + 1 ignored: 36 lib unit, 2 `authority_boundary`, 8 bench, 1 faults, 8 hostile, 21 integration; ignored `faults_extended` (`invoke via ./lab/run faults-extended`). Duration 34 s, memory peak 438,398,976 B, `oom_kill=0`. | `lab/artifacts/test-1798190736` |
| `./lab/run faults` | **PASS** | 101/101 seeded recoveries on both transports, seed `0x50696b6573210001`; all kinds covered (`after_completion_pause` 10, `after_import_pause` 10, `arm_replace` 38, `before_completion_pause` 7, `before_ready_pause` 14, `idle_kill` 11, `recv_pause` 11). Copy: FD 12→12, RSS 5108→5108 KiB (+0). Arena: FD 12→12, RSS 5336→5340 KiB (+4). Test wall 1.79 s. | `lab/artifacts/faults-1798190772` |
| `./lab/run bench` | **PASS (8 bench tests); split CPU budget FAIL** | Release, 8/8, 10 s, peak 398,315,520 B. Five-path CPU/frame: direct 19.63, monolithic 43.60 (client 15.32 + server 28.28, p50 42.4), split copy 63.85 (+46.5%, p50 54.5), split mapped 78.28 (+79.5%, p50 71.5, `minflt=105000`), split arena 50.44 (+15.7%, p50 44.1, `minflt=0`, `ipc_fds=0`, `arena_allocations=5200`, `arena_retiring_slots=0`). Budget line `split_cpu_budget_5pct=FAIL overhead_pct=15.7 (copy=46.5, mapped=79.5, arena=15.7)`. Workloads: workload2 split 66,744.4 vs mono 41,108.7 fps (1.62×); workload3 66,327.4 vs 33,707.6 fps (1.97×); workload4 occluded 62,288.8 vs 67,832.3 fps (0.92×); idle server/worker CPU 0; workload6 recovery epoch 1→2, detect 15 µs, detect→running 580 µs, kill→verified 0.7 ms, accepted 2 (IDs 1,2), stale/duplicates 0; 100,000-iteration primitives 22.3–60.0 ns/op. | `lab/artifacts/bench-1798190775` |
| `ldd` via `./lab/run shell` | **PASS** | Seam feature test binary and authority feature binary resolve only `libgcc_s.so.1`, `libc.so.6` and `/lib64/ld-linux-x86-64.so.2`; no EGL/GBM/DRM/libseat/libudev/libinput `NEEDED` (EGL is `dlopen`ed at runtime by Smithay). Earlier path probes `shell-1798190788`/`-1798190791` produced empty/wrong-path output. | `lab/artifacts/shell-1798190796` |

### Observed `Send`/`!Send` facts (compile assertions, Smithay 0.7.1)

| Type | Observation | Pinned source / note |
|---|---|---|
| `GlesRenderer` | `!Send`, `!Sync` | `_not_send: PhantomData<*mut ()>` (`backend/renderer/gles/mod.rs:313-314`) |
| `LibSeatSession` | `!Send`, `!Sync` | `Weak<LibSeatSessionImpl>` with `RefCell<Seat>`/`RefCell<HashMap<...>>`; notifier holds `Rc` (`backend/session/libseat.rs:30-58`) |
| `DrmDeviceFd` | `Send + Sync` | `Arc<InternalDrmDeviceFd>` (`backend/drm/device/fd.rs:41-43`); asserted by probe |
| `DrmDevice` | `Send + Sync` — **empirical** | Compile assertion in pinned 0.7.1; no explicit `unsafe impl`/upstream send test in `backend/drm/device/mod.rs:112-120`, so not a documented upstream guarantee |
| `ProbeElement`, `ProbeFrameToken` | `Send + Sync` | Local probe types |
| `WorkerAllocator`, `WorkerExporter`, `WorkerCompositor` | `Send` | Concrete aliases over `DrmDeviceFd`; upstream asserts one concrete `DrmCompositor` is `Send` (`backend/drm/compositor/mod.rs:4432-4444`), custom aliases asserted here |

### What Step 0 proves

- The pinned `-m2` image is buildable from the pinned Arch snapshot, carries the
  six added packages and all seven pkg-config modules, and remains Python-free
  and `llvm-lit`-free; `doctor` verifies pins, limits, isolation and pkg-config.
- The non-default `accelerated-seam` feature resolves offline against the
  updated lockfile without adding a direct dependency or changing the default
  build; default fmt/clippy/build/test/faults/bench remain PASS.
- The concrete Smithay 0.7.1 seam shapes used by a future worker (custom
  element/exporter/aliases, composition/frame/import/DRM/seat/udev calls)
  typecheck under the pinned versions, and the observed `Send`/`!Send` facts
  above are enforced at compile time.
- The authority/pure-core sources contain no forbidden renderer/DRM/EGL/GBM/
  seat tokens, the probe stays cfg-gated under `src/backend`, and feature test
  binaries link only libc/libgcc_s/ld-linux.
- Software SHM recovery and performance are unchanged: 76 tests + 1 ignored,
  faults 101/101 copy+arena with constant FDs and bounded RSS, bench 8/8 with
  the same budget FAIL result.

### What Step 0 does not prove

- No runtime EGL/GBM/DRM/libseat/udev initialization; the probe has no runtime
  caller and the default build never enables the feature.
- No nested/software-GL worker, no GPU/DRM/KMS/VKMS output, no DMA-BUF import/
  scanout/fence behavior, no device hotplug/seat-master acquisition or
  reacquisition, no physical presentation, and no R2/R3 recovery claim.
- No performance claim for an accelerated path (bench numbers are the software
  SHM headless path only); the probe is compile/type/boundary evidence only.
- `tests/authority_boundary.rs` is a source-token check, not a full
  type-system proof; `DrmDevice: Send + Sync` is empirical for pinned 0.7.1.

### Risks and remaining blockers

- **Seatd/libseat package mapping:** Arch has no `libseat` package; `seatd`
  0.9.3-1 provides `libseat.pc`/libseat. The first image attempt failed with
  `target not found: libseat` (`image-1798190588`); keep the mapping in
  `PIKES_PACKAGES`/`lab/image.lock` and re-check on any image rebuild.
- **Empirical `DrmDevice: Send + Sync`:** asserted only for the pinned
  combination; a Smithay/dependency update could change it and must be
  re-audited (do not weaken the assertion silently).
- **Transient python/`llvm-lit`:** the Arch `rust`/`llvm` transaction
  downloaded/installed them; the builder removes both with `pacman -Rdd` and
  fails if `python`/`python3` remains. Current manifest has neither; every
  rebuild must re-verify.
- **Image build telemetry:** the image transaction captured `duration_s=92`
  and exit status but no `memory.peak`; the build container is memory-limited
  (`--memory`), but no peak value is recorded.
- **Remaining blocker (a) nested/software-GL worker:** implement a feature- or
  mode-gated runtime worker that initializes EGL/GBM (Mesa llvmpipe for
  nested/software GL or a headless EGL surface), imports authority snapshots/
  DMA-BUFs, owns the compositor/allocator/exporter aliases, and demonstrates
  worker recovery on the accelerated path with a same-backend control and
  bounded resource evidence. Requires runtime EGL/GBM validation, not just
  compile probing.
- **Remaining blocker (b) GPU/DRM/VKMS:** only in a disposable VM or separately
  approved test machine — DRM device/surface creation, atomic `TEST_ONLY`/
  scanout, vblank/page-flip/out-fence evidence, outstanding-use tracking and
  safe slot/buffer retirement, libseat/logind/seatd and DRM-master
  reacquisition after worker death, device loss, and VKMS/fake-vblank/CRC
  evidence clearly labelled synthetic. R2/R3 remain unadvertised until these
  are proven; no live-desktop fallback.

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
- **Software-GL experiment is not acceleration:** the M2 step (a) GL worker
  (`333e6d4`) runs Mesa llvmpipe on surfaceless EGL; the split GL path is
  slower (303.34 vs 263.79 µs/frame) and higher latency (p50 190.56 vs 146.16
  µs) than its monolithic control, with no DRM/KMS scanout, hardware
  acceleration, device-loss/fence evidence or R2/R3 claim; `Argb8888` blending
  is not byte-exact tested and GL composition is full-frame (occlusion skip
  only).
- **Guest DRM court is synthetic, not a production backend:** the QEMU TCG
  guest lab (`c18a0aa`, `846f1fe`) qualifies kernel-facing DRM semantics on
  VKMS/virtio-gpu only. No physical GPU, real scanout, seat/logind/libseat,
  lock, production DRM worker or Wayland client inside the guest; recovery
  cycles use coordinator-owned synthetic fixtures with a writeback pixel oracle
  (`guest_synthetic_fixture_not_authority`). VKMS lacks syncobj and CRC;
  virtio-gpu cannot PRIME-import udmabuf/dma_heap; vgem is absent; future
  timeline-point export returns `EINVAL`; kill-during-B can defer at the
  32-buffer quarantine cap; TCG timings are not native performance.
- **Not yet implemented from the latest performance direction:** shared-memory
  IPC ring (explicitly **NOT INTRODUCED**); asynchronous/multi-worker
  scheduling beyond the current two-process 2-CPU work; deliberate resumed
  retired workers at every ownership transition (one retired-worker resume case
  is covered); GPU/accelerated damage composition. Done in these commits:
  multi-client pipelined workload court, damage-based composition with
  occlusion/row-copy and oracle, persistent frame composer, bounded outbound
  backpressure queue, isolated primitive timings. The separately invoked
  100,000-recovery extended court (`667438e`) was re-run on `cfac67b`
  (100,000/100,000; not part of routine `./lab/run test`).
- **No IPC ring byte budget:** authority→worker backpressure is a bounded
  256-message FIFO holding owned descriptors until send or epoch cleanup;
  there is still no shared-memory IPC ring or ring byte budget. Messages remain
  bounded by 64 KiB/fd/in-flight/callback counters and the unchanged stall
  deadline; SHM snapshot copy is synchronous in Wayland dispatch.
- **In-process presenter is benchmark-only:** it mirrors the worker's damage,
  occlusion and full-recomposition rules and skips output publication for
  fully occluded updates, but has no recovery; it exists only to isolate split
  overhead fairly and must not be advertised as a session/recovery mode.
- **Not implemented:** hardware GPU/DRM/KMS/VKMS output and scanout (M2 Step 0
  is image pins plus a compile-only seam probe; M2 step (a) adds only a nested
  software-GL llvmpipe worker experiment; `c18a0aa`/`846f1fe` add a synthetic
  QEMU TCG guest probe/court, not a production backend or physical output),
  DMA-BUF protocol/leases/direct scanout in a production path,
  device-loss/fence recovery, ARGB byte-exact GL oracle or GL incremental
  damage, presentation-time, fractional scale, multi-output/hotplug,
  seat/input, popups/subsurfaces semantics, layer-shell, session-lock, idle,
  portals, capture, Xwayland, IME/accessibility, shell adapter,
  diagnostic/model process.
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
  **Physical hardware/seat/lock/input courts:** NOT RUN / NOT IMPLEMENTED;
  guest VKMS/virtio-gpu synthetic qualification and the 9-item court are RUN
  (`drm-court-1798206652`), synthetic only, no physical/R3 claim.
  **100,000-recovery court:** PASS in `667438e`/`d56f290` and re-run on
  `cfac67b` (100,000/100,000 across four shards; separately invoked, not part
  of routine `./lab/run test`). **Shared-memory IPC ring:** NOT INTRODUCED.
- **Passing 101 seeded recoveries is not proof of all interleavings.**

## Next steps

1. Reduce the remaining split CPU/frame (IPC round trip, worker scheduling,
   output write) and re-measure on larger frames and the accelerated path;
   only introduce a shared-memory IPC ring if measurements justify it. Keep
   the monolithic control and oracle parity checks in any change.
2. Keep the separately invoked 100,000-recovery extended court green on future
   recovery/IPC/arena changes (re-run at `cfac67b`), and add deliberate
   retired-worker resume at every ownership transition; broaden
   backpressure/concurrent recovery stress within bounded runtime.
3. M2 Step 0 is complete at `c8b68d2` (pinned accelerated image + compile-only
   seam probe), M2 step (a) at `333e6d4` (feature-gated software-GL llvmpipe
   worker experiment), and the synthetic guest DRM foundation/court at
   `c18a0aa`/`846f1fe` (`./lab/run drm-image`/`drm-court`: VKMS/virtio-gpu
   capability qualification and 9-item recovery court; see
   `docs/contracts.md` §14–§15). Next implement a real M2(b) DMA-BUF/explicit-
   sync production path and an authorized M2(c) composited Smithay DRM worker
   with seat/logind/libseat and out-fence reporting (guest court does not use
   Smithay/seat and is synthetic); then Hardware court physical scanout and
   kill/reacquisition on an approved host/VM before any R2/R3 claim. Keep the
   software-GL and guest-synthetic non-claims explicit.
4. Implement the bounded structured diagnostic journal and M1 seat/input /
   broader xdg-shell semantics with executable courts.

## Record: M1 headless synthetic seat/input court (working tree after `a4955dc`)

- **Code state:** working tree on branch `main` at `a4955dc` adding
  authority-owned `wl_seat` v5 keyboard/pointer (`src/session/wayland.rs`),
  pure deterministic input state (`src/core/input.rs`), private control-socket
  synthetic injection (`src/session/mod.rs`), shared client fixture seat event
  tracking (`tests/common/mod.rs`) and executable court (`tests/input.rs`).
- **Committed scope / status:** headless synthetic input only; no physical
  devices, `/dev/input`, evdev, libinput, udev, logind, seatd/libseat, touch,
  grabs, cursor rendering, lock state, nested/physical presentation or shell
  compatibility claim. `authority_boundary` remained PASS (no forbidden
  renderer/DRM/EGL/GBM/libseat tokens introduced in production modules).
- **Commands and results (fresh artifacts under `lab/artifacts/`):**
  - `./lab/run doctor` **PASS** (`doctor-1798210072`): 4 GiB/0 swap/2 CPU/256
    PID limits verified, pinned image `pikes-lab-omarchy:4.6.3-arch2026-12-20-m2-drm`
    id matches lock, rustc 1.100.1, Omarchy lock, no Python package, network
    isolation and host-env checks PASS.
  - `./lab/run build` **PASS** exit 0 (`build-1798210074`).
  - `./lab/run fmt-fix` **PASS** (`fmt-fix-1798210180`); `./lab/run fmt`
    **PASS** (`fmt-1798210258`).
  - `./lab/run clippy` **PASS** (`clippy-1798210180`, `--all-targets -D warnings`).
  - `./lab/run test` **PASS 89 passed + 1 ignored** (`test-1798210183`): lib
    unit tests **40** (4 new in `core::input::tests`), `authority_boundary`
    **7/7**, `bench` **8/8**, `faults` **1/1**, `hostile` **8/8**, new
    `input` **4/4**, `integration` **21/21**; `faults_extended` remains the
    expected **1 ignored** target (invoke via `./lab/run faults-extended`).
  - `./lab/run faults` **PASS 101/101 copy + 101/101 arena**
    (`faults-1798210221`); trend copy `fd_min=12 fd_max=12 RSS 5340 KiB`,
    arena `fd_min=12 fd_max=12 RSS 5484->5488 KiB`; both transports printed
    `faults: PASS transport=... recoveries=101`. Seed `0x50696b6573210001`.
  - `./lab/run seam` **PASS** (`seam-1798210225`): accelerated-seam clippy,
    1 probe unit test and `authority_boundary` 7/7.
  - `./lab/run gl-seam` **PASS** (`gl-seam-1798210231`): accelerated-gl
    clippy, `gles_worker` 1/1, `egl_probe` 1/1, `authority_boundary` 7/7,
    release `accelerated_gl` **5/5** (software-GL llvmpipe contract
    experiment only; no hardware claim).
  - `./lab/run shell -- sh -c 'cargo test --locked --offline --test
    authority_boundary'` **PASS 7/7** (`shell-1798210258`).
- **Keymap validation (lab, read-only source extraction):** extracted
  `MINIMAL_KEYMAP_TEXT` from `/pikes/src/session/wayland.rs` inside the
  execution container and ran `xkbcli compile-keymap --keymap /tmp/pikes.xkb`;
  **rc=0**, compiled output 1,339 B (`shell-1798210178`). This proves the
  static text is accepted by the pinned `xkbcli`/libxkbcommon; it does not
  provide a full layout database or layout semantics beyond the defined
  subset.
- **Protocol/focus implementation facts:** `wl_seat` global v5 with
  `name=pikes-seat0`, capabilities pointer(1)|keyboard(2) only (no touch);
  `get_touch` rejected with `missing_capability`; keymap `XKB_V1` NUL-terminated
  sealed memfd (size includes NUL); `repeat_info` rate 25 delay 600 ms;
  keyboard `enter` carries authority keys-down u32 bytes and is followed by
  `modifiers`; `wl_pointer` v5 `enter`/`leave`/`motion`/`button`/`axis`/`frame`;
  serials authority-generated nonzero increasing. Keyboard focus = most
  recently mapped xdg_toplevel (first accepted buffer commit with role),
  repeated commits do not steal focus, removal falls back to next most recent;
  pointer focus = output-space hit-test of mapped toplevels in software
  stacking order (higher `SurfaceKey` top), initial pointer `(-1,-1)`.
- **Synthetic injection mechanism/gating:** private `ctl.sock` commands
  `synthetic-key KEYCODE pressed|released`, `synthetic-modifiers D L L G`,
  `synthetic-pointer-move X Y`, `synthetic-pointer-button BUTTON
  pressed|released`, `synthetic-pointer-axis AXIS VALUE`; same lab test-hook
  convention as `arm-output-fault` (not a public protocol/CLI API, no host
  devices or `/dev/input`, no device/seat manager). Bounds: keycode ≤ 0x3ff,
  button ≤ 0xffff, coords ±4096, finite axis |v| ≤ 4096, ≤32 keys and ≤16
  buttons down, ≤16 keyboard and ≤16 pointer objects per connection, ≤16
  mapped input toplevels. Responses report applied/no-focus/duplicate/limit/
  ignored/err; status exposes focus, pointer, modifiers, counts and synthetic
  counters.
- **New tests:** `src/core/input.rs` 4 pure tests (focus mapping/fallback;
  topmost/bounded/geometry-aware pointer hit-test; bounded key/button/modifier
  transitions; nonzero increasing serials). `tests/input.rs` 4 real Wayland
  client tests: (1) seat capabilities/name/keymap/repeat_info, keyboard
  enter+modifiers+key+modifiers serials, duplicate/invalid injection, pointer
  enter/motion/button/axis/frame/leave-outside, second-client focus
  leave-before-enter and fallback on toplevel destruction; (2) client
  disconnect removes focus and seat objects while another client remains and a
  fresh connection works; (3) `before_ready_pause` held worker replacement:
  authority accepts no replacement connection, focus/pointer/seat state survive,
  synthetic input during recovery and after recovery reaches the original
  connection, restored output is frame A after uncommitted SHM overwrite, frame
  B commits legally afterwards; (4) `recv_pause` worker stall and SIGKILL:
  timed control-socket synthetic injection under a 2 s bound completes while
  the worker is stalled and during kill/recovery, reaches the original client,
  and frame B restores with callback/release legal.
- **What this record proves:** in the bounded headless software lab, the
  authority owns and preserves synthetic seat/keyboard/pointer focus, serials
  and state across worker replacement and worker stall/kill; a real
  `wayland-client` connection receives correctly ordered protocol events from
  synthetic injection; the static keymap text is accepted by pinned xkbcli;
  client disconnect cleanup, bounded injection and the existing recovery/bounds
  suites remain green.
- **What this record does not prove:** no physical input, no input device
  hotplug, no evdev/libinput/udev/logind/seatd integration, no touch/tablet/
  relative-pointer/grabs, no full XKB layout database or key-repeat timing, no
  cursor rendering, no window-manager focus policy, no lock/session/login
  integration, no nested/physical presentation or GPU/DRM path, no shell
  compatibility. It is not an Omarchy shell or production session gate.
- **NOT RUN in this batch:** `./lab/run faults-extended` (100,000-recovery
  extended court; default suite keeps it ignored as before), `./lab/run
  drm-court` and `./lab/run drm-smithay-seam` (DRM/guest courts unaffected by
  authority seat/input changes; no GPU/guest run performed), `./lab/run
  egl-caps` (not touched), standalone `./lab/run bench` (bench tests ran inside
  `./lab/run test`; no new performance claim made), `./lab/run omarchy`
  (unavailable/SKIP at M0 per existing record).

- **Passing 101 seeded recoveries and 4 input-court tests is not proof of all
  interleavings or physical input behavior.**

## Record: Physical-vs-protocol input state and bounded control-plane fairness (working tree on `main` at `3d34daa`)

- **Code state:** working tree adds D34 physical held-input separation in
  `src/core/input.rs` + `src/session/wayland.rs`, D35 bounded control-plane
  per-iteration work budgets, monotonic idle/lifetime deadlines and bounded
  deadline reaping in `src/session/mod.rs`, adversarial regressions in
  `tests/input.rs`, contract updates in `docs/contracts.md` §6/§8/§17/§18 and
  decision records D34/D35. No new crates, no protocol version/capability
  change, focus policy unchanged, transport/IPC/worker/GL/DRM paths untouched.
- **Increment facts (D34):** keys, pointer buttons and modifiers are physical,
  seat-wide authority state; every press/release/modifier transition updates
  it even with no focused client. Releases injected while unfocused clear
  `keys_down`/`pointer_buttons`; `duplicate`/`ignored`/bounds (≤32 keys down,
  ≤16 buttons down) unchanged. `InputResult::NoFocus` reports a physical state
  change with no protocol delivery; `Applied` reports state change with
  focused delivery. `synthetic_key`/`synthetic_pointer_button` bump authority
  state generation for both `Applied` and `NoFocus` and emit to matching focus
  only. `wl_keyboard.enter.keys` is the physical keys-down set (accurate:
  empty after unfocused release; actually held key when focus moves during a
  hold), followed by modifiers; `leave` carries serial+surface only; pointer
  buttons have no enter array and start clear after unfocused release. Touch is
  not advertised; axis events are stateless and focus-gated. No per-client
  held state exists; journal remains closed/redacted (no keycodes/buttons).
- **Increment facts (D35):** control plane keeps `MAX_CONTROL_CONNECTIONS = 8`,
  512-byte line cap, 32 KiB response cap and incremental nonblocking I/O, and
  adds per event-loop iteration: ≤4 accepts, ≤4 serviced connections
  round-robin (unserviced first next iteration), ≤4 read calls per connection,
  ≤16 KiB response writes aggregate, ≤2 deadline reaps. Each connection has a
  monotonic deadline `min(last_progress + 1000 ms, accepted_at + 5000 ms)`
  (progress extends it); `next_timeout` includes the earliest control deadline
  and `process_timers` closes expired connections freeing slots. Status adds
  `control_pending`, `control_accepted`, `control_reaped`. Existing synthetic
  input/journal/status/fault hooks, oversized/hostile rejection without
  execution and response caps are unchanged.
- **Commands and results (fresh artifacts under `lab/artifacts/`):**
  - `./lab/run doctor` **PASS** (`doctor-1798212126`): 4 GiB/0 swap/2 CPU/256
    PID limits, pinned image `pikes-lab-omarchy:4.6.3-arch2026-12-20-m2-drm`
    matches lock, rustc 1.100.1, Omarchy lock, no Python, network/host-env
    isolation PASS.
  - `./lab/run fmt-fix` **PASS** (`fmt-fix-1798212253`); `./lab/run fmt`
    **PASS** (`fmt-1798212254`); `./lab/run clippy` **PASS**
    (`clippy-1798212255`, `--all-targets -D warnings`).
  - `./lab/run test` **PASS 102 passed + 1 ignored** (`test-1798212256`):
    lib unit tests **46** (1 new physical/focus-loss test; updated bounded
    physical/focus test), `authority_boundary` **7/7**, `bench` **8/8**,
    `faults` **1/1**, `hostile` **8/8**, `input` **7/7** (3 new regressions:
    unfocused releases clear physical input before next focus; focus move
    physical keys + disconnect-held release/reconnect; control-plane churn),
    `integration` **21/21**, `journal` **4/4**; `faults_extended` remains the
    expected **1 ignored** target.
  - `./lab/run faults` **PASS 101/101 copy + 101/101 arena**
    (`faults-1798212293`); trend copy `fd_min=12 fd_max=12 RSS 5344->5344 KiB`,
    arena `fd_min=12 fd_max=12 RSS 5616->5620 KiB`; both printed
    `faults: PASS transport=... recoveries=101`, seed `0x50696b6573210001`.
  - `./lab/run shell -- sh -c 'cargo test --locked --offline --test
    authority_boundary'` **PASS 7/7** (`shell-1798212295`).
  - Focused churn measurement (`./lab/run shell -- sh -c 'cargo test --locked
    --offline -j 2 --test input
    control_plane_churn_is_bounded_and_idle_slots_are_reaped -- --test-threads=1
    --nocapture'`) **PASS**
    (`shell-1798212311`, debug profile, 2 CPUs, 10 s test bound):
    `connections=1153 oversized=285 garbage=285 partial=5
    control_accepted=4063 control_reaped=10 fd_baseline=12 fd_max=20
    rss_min_kib=5420 rss_max_kib=5444 max_inject_ms=0.10 max_present_ms=2.46
    max_recover_ms=11.06`. Phase A filled all 8 slots with idle/partial-line
    connections, observed a slot-full probe drop, reaped all 8 after the 1 s
    deadline (held sockets read EOF), then served legitimate control/input.
    Phase B held 2 long-lived + 3 short-lived partial/idle connections and
    continuously opened oversized/garbage/journal/unknown connections for
    ≥1200 ms while 4+ presentation rounds, synthetic key/button/pointer
    injection and one worker SIGKILL/recovery ran; `control_reaped` rose to 10
    (2 long-held reaped during churn), presentation max 2.46 ms, injection max
    0.10 ms, recovery max 11.06 ms, FD peak baseline+8 ≤ baseline+16 and RSS
    span 24 KiB ≤ 32 MiB; final phase running, connection id unchanged,
    accepted=active=1, stale/duplicates/rejected=0, pending drained to 0.
  - `./lab/run bench` **PASS 8/8** (`bench-1798212295`, release, 2 CPUs):
    isolated `journal_ring_record` mean **20.1 ns/op**, p50 20, p99 21
    (`iterations=100000`, labeled
    `isolated_in_process_primitive_not_end_to_end_frame_latency`); journal,
    session core, IPC encode/decode, arena allocator, damage union primitives
    unchanged (e.g. core commit 59.5, presented 49.6, IPC encode 22.5 ns/op).
    The informational split-vs-monolithic CPU budget still prints
    `split_cpu_budget_5pct=FAIL` (arena 18.2%, copy 44.1%, mapped 80.7%); no
    performance claim is made by this increment and no steady-state copy was
    added.
- **New tests:** `tests/input.rs` 3 real-Wayland-client regressions:
  (1) `unfocused_releases_clear_physical_input_before_next_client_focus` —
  distinct key/button pressed on A, A disconnects, releases while unfocused
  clear `keys_down`/`pointer_buttons` with `no-focus`, duplicate/ignored
  semantics, B enters with empty keys and no stale key/button events, same
  code works on B, journal contains input events but no keycode/button digits;
  (2) `focus_move_reports_physical_keys_and_disconnect_release_clears` — B's
  enter carries a physically held key, disconnect with key held falls back
  with accurate held-key enter, final unfocused release clears, reconnect's
  enter is empty and release ignored then same-key press/release works;
  (3) `control_plane_churn_is_bounded_and_idle_slots_are_reaped` — idle/partial
  slot reaping, legitimate post-reap control, prolonged hostile churn with
  real frames, synthetic input, worker recovery, FD/RSS and pending bounds.
  `src/core/input.rs` adds
  `held_state_is_physical_across_focus_loss_and_clears_on_release` and updates
  the bounded-state unit test for physical-vs-focus separation.
- **What this record proves:** in the bounded headless software lab, physical
  held input state is authority-owned and cleared by unfocused releases so
  focused clients do not inherit phantom keys/buttons, focus moves/enter keys
  report the accurate physical set, duplicate/ignored/bounds and existing
  recovery focus preservation still hold; and sustained hostile local control
  connection churn cannot monopolize an event-loop iteration or permanently
  occupy control slots, while presentation/input/recovery latency, FD/RSS and
  pending counts remain bounded and legitimate control succeeds after reaping.
- **What this record does not prove / non-claims:** synthetic input only; no
  physical input devices, `/dev/input`, evdev/libinput/udev/logind/seatd,
  hotplug, real key repeat or grabs; `ctl.sock` remains trusted-local test
  control, not a public API or sandbox against same-UID processes (hostile
  clients can still temporarily fill 8 slots until deadline); no touch, no
  cursor rendering, no lock/login/shell integration; no physical GPU/DRM/EGL
  presentation, no R2/R3; no diagnostic process/model/LLM/HTTP/network. Timing
  bounds are debug-lab latency checks, not a performance claim; `/proc` FD/RSS
  sampling is observational.
- **NOT RUN in this batch:** `./lab/run seam` and `./lab/run gl-seam` (no
  accelerated-seam/GL worker or feature code touched; `authority_boundary`
  ran directly PASS 7/7 as above), `./lab/run faults-extended` (100,000-
  recovery extended court unchanged and locally invoked), `./lab/run drm-court`
  / `drm-smithay-seam` / `egl-caps` / `omarchy` (unchanged guest/GPU/shell
  courts; no GPU/guest/live-session run performed).
- **Remaining unverified behavior:** no independent real-device or physical
  presentation test; no test of control-plane behavior under multi-process
  scheduler starvation beyond the bounded 2-CPU lab; no test of a legitimate
  long-lived/streaming control client (not a supported contract); no physical
  seat/lock recovery claim. Passing 102 tests + 1 ignored and the bounded
  churn run is not proof of all interleavings.

## Record: working tree (D38: BeforeCommit/AfterCommit ownership, exact ENOENT retirement proof, deterministic worker fault matrix, tests-only scalar compositor oracle)

- **Scope:** feature-gated guest worker/court refinements and tests-only
  software-compositor oracle. `src/backend/drm_session_worker.rs` adds strict
  `BeforeCommit`/`AfterCommit` attempt classification (`AfterCommit` fatal for
  the epoch, no retry/reuse/release, no prep/retire/ack, `Drop` leaves cleanup
  to kernel fd close, new `retry`/`retry_exhausted`/`uncertain`/
  `retire_rejected` receipts and hit counters), exact `ENOENT` retirement
  proof via `classify_retirement` (any other `GETFB2` errno rejects retirement
  with no evidence), unit tests, and guest-only injection hooks under
  `drm-session-court` (`PIKES_DRM_SESSION_FAULT` spec file: epoch/frame_seq/
  phase/attempts/kind). `src/backend/drm_session_court.rs` adds `--fault-matrix`
  (staged `fault_matrix=1`), 13 deterministic cases, evidence/invariant
  assertions and timing receipts; default campaign receipts and summary are
  unchanged. `src/backend/software.rs` adds `#[cfg(test)]`-only independent
  simple per-pixel scalar oracle functions (no shared helpers, not compiled
  into production binaries) and tests cross-checking full/damage compose,
  covered-skip, XRGB alpha forcing, skip-publish and geometry across varied
  geometries/strides/offsets/damage rects/layer orders/patterns. `lab/run`,
  `lab/drm_session_court.sh`, `src/main.rs` usage, `docs/contracts.md` §19,
  `docs/decisions.md` D38 and `docs/m2-hardware-plan.md` updated. No new crate,
  `Cargo.lock` unchanged, production authority/core/ipc/output/ctl untouched,
  guest image/kernel pins unchanged. **Synthetic guest only (QEMU TCG, VKMS
  card0 + virtio-gpu card1/renderD128); no physical GPU, no R2/R3, production
  DRM backend not promoted, no seat/logind/VT/lock or protocol dmabuf/syncobj.**
- **State-machine rule and classification:** errors before/from the atomic
  commit ioctl are `BeforeCommit` (bounded retry max 3, 50 ms; `kind=retry
  class=before_commit before_commit_retries=N reused_pending=0 hit=..`;
  exhaustion `kind=retry_exhausted attempts=3 reused_pending=0
  retire_evidence=none fatal_epoch=yes`); every error after a successful
  atomic ioctl (missing CRTC/writeback out-fence descriptor, FLIP/VBLANK
  timeout/error, fence poll error/unsignaled fence, WAIT_VBLANK ioctl error,
  CRTC_GET_SEQUENCE error/inactive) is `AfterCommit` and fatal: no retry, no
  reuse/release of pending or previous framebuffers, `kind=uncertain
  class=after_commit quarantined_fb=FB reused_pending=0 retire_evidence=none
  fatal_epoch=yes after_commit_uncertain=1 hit=..`, no prep/retire/ack, worker
  exits and the authority supervisor replaces it/restores the scene. Previous
  framebuffer retirement requires `RMFB` + exact `GETFB2` `ENOENT` +
  `DESTROY_DUMB`; `GETFB2` success is still-present and any other errno is
  `kind=retire_rejected verdict=rejected getfb2_result=err(errno=5)
  evidence=rejected fatal_epoch=yes` with no retire/ack. Audit found all
  worker `GETFB2` sites: new-fb/writeback-fb metadata and retirement; only the
  retirement site recorded absence, now strict.
- **Fault-matrix cases (both seeds, 13/13 executed, every hit counter >0):**

| Case | Injected fault / target | Expected/observed outcome | Receipt hit and ownership invariants |
|---|---|---|---|
| `before_commit_retry_scanout` | atomic commit ioctl error attempt 1 scanout | soft retry, `attempts=2`, same worker | `retry` `before_commit_retries=1 reused_pending=0 hit=before_commit_error hits=1`, exact oracle |
| `before_commit_retry_capture` | atomic commit ioctl error attempt 1 capture | soft retry, `attempts=2`, same worker | `retry phase=capture before_commit_retries=1 hit=before_commit_error hits=1`, exact oracle |
| `before_commit_exhausted` | atomic commit error attempts 1–3 | bounded exhaustion, epoch replaced | 3 `retry` receipts + `retry_exhausted attempts=3 before_commit_retries=3 fatal_epoch=yes hits=3`, no prep/retire/ack for failed frame, exact restored frame |
| `missing_crtc_fence` | returned CRTC out-fence absent (scanout) | `AfterCommit` fatal, epoch replaced | `uncertain phase=scanout quarantined_fb=55 reused_pending=0 retire_evidence=none fatal_epoch=yes hit=missing_crtc_fence hits=1`, no retry/prep/retire/ack, exact restored frame |
| `missing_wb_fence` | returned writeback out-fence absent (capture) | `AfterCommit` fatal, epoch replaced | `uncertain phase=capture ... hit=missing_wb_fence hits=1`, no prep/retire/ack; bounded drain of accepted capture avoids VKMS composer limitation |
| `delayed_flip` | matching FLIP_COMPLETE consumed/not delivered; bounded wait timeout | `AfterCommit` fatal, epoch replaced | `uncertain phase=scanout ... hit=delayed_flip hits=1`, case ~2.65 s (real bounded wait), no retry/fake evidence |
| `delayed_vblank` | matching VBLANK consumed/not delivered; bounded wait timeout | `AfterCommit` fatal, epoch replaced | `uncertain phase=scanout ... hit=delayed_vblank hits=1`, case ~2.67 s, no retry/fake evidence |
| `fence_not_signaled` | CRTC fence poll on never-readable pipe; bounded fence timeout | `AfterCommit` fatal, epoch replaced | `uncertain phase=scanout ... hit=fence_not_signaled hits=1`, case ~1.88 s, no retry/fake evidence |
| `fence_wait_error` | fence poll/ioctl error path (injected EIO) | `AfterCommit` fatal, epoch replaced | `uncertain phase=scanout ... hit=fence_wait_error hits=1`, no retry/fake evidence |
| `vblank_ioctl_error` | WAIT_VBLANK ioctl error (injected EIO) | `AfterCommit` fatal, epoch replaced | `uncertain phase=scanout ... hit=vblank_ioctl_error hits=1`, no retry/fake evidence |
| `crtc_seq_error` | CRTC_GET_SEQUENCE ioctl error (injected EIO) | `AfterCommit` fatal, epoch replaced | `uncertain phase=scanout ... hit=crtc_seq_error hits=1`, no retry/fake evidence |
| `retire_getfb2_error` | GETFB2 after RMFB returns EIO | retirement rejected, epoch replaced | `retire_rejected getfb2_result=err(errno=5) detail=...requires_ENOENT evidence=rejected fatal_epoch=yes hit=retire_getfb2_error hits=1`; legitimate prep exists, no retire/ack |
| `retire_still_present` | GETFB2 after RMFB returns present/Ok | retirement rejected, epoch replaced | `retire_rejected getfb2_result=present detail=...still_present_after_RMFB evidence=rejected fatal_epoch=yes hit=retire_still_present hits=1`; no retire/ack |

  Every fatal case was followed by a distinct normal frame on the surviving
  or replacement epoch verified exact by the oracle (and the restored pre-fault
  frame exact after handshake clear); stale/duplicate counters stayed 0/0;
  authority state invariants (phase running, restoring/in_flight/pending 0,
  accepted/active connection identity, focus) held; journal bounded (75 lines)
  with `worker_failed` and `restoration_completed`.
- **Scalar oracle coverage (`src/backend/software.rs` tests-only):**
  independent scalar pixel/background/clipping/alpha functions; tests
  `scalar_oracle_cross_checks_full_and_damage_across_geometries` (10
  geometries × 6 seeded scenes: full `compose_views`/`compose_views_into`,
  `FrameComposer` full/damage, uninitialized damage fallback, malformed/ARGB/
  XRGB mixed layers, negative/offscreen clipping, random damage rects and
  empty-damage skip-publish), `scalar_oracle_cross_checks_incremental_updates_and_covered_skip`
  (24 seeded scene updates with damage union, scalar damage simulation, full
  parity, opaque XRGB cover with arbitrary alpha bytes and covered-skip
  identity, direct damage), `scalar_oracle_catches_row_copy_chunks_offsets_and_xrgb_alpha`
  (visible row bytes 20 = 16+4, misaligned source/destination offsets, non-0xFF
  X bytes across widths/positions; catches masked row-copy chunk/offset/alpha
  bugs), and `scalar_oracle_verifies_empty_damage_skip_and_geometry_checks`
  (empty/clipped-out damage leaves buffer unchanged, wrong buffer length
  returns false). Three worker unit tests cover `attempt_disposition`,
  `classify_retirement` and `FaultSpec` parse/match/hit behavior.
- **Commands, results and fresh artifacts:**

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run doctor` | **PASS** | Bounded lab memory/cpu/pids/net/uid/toolchain/image/guest checks all PASS. | `doctor-1798221406` |
| `./lab/run fmt-fix`, `fmt` | **PASS** | Formatting applied/checked. | `fmt-fix-1798221257`, `fmt-1798221258` |
| `./lab/run clippy` | **PASS** | Default `--all-targets -- -D warnings`. | `clippy-1798221258` |
| `./lab/run shell -- sh -c 'cargo clippy --locked --offline --all-targets --features drm-session-court -- -D warnings'` | **PASS** | Feature clippy exit 0. | `shell-1798221258` |
| `./lab/run shell -- sh -c 'cargo clippy --locked --offline --all-targets --features drm-session-court,drm-smithay-seam,accelerated-gl -- -D warnings'` | **PASS** | Combined feature clippy exit 0. | `shell-1798221260` |
| `./lab/run shell -- sh -c 'cargo test --locked --offline --lib --features drm-session-court'` | **PASS** | **58 passed** including 3 worker classification/fault-spec and 4 scalar oracle tests. | `shell-1798221400` |
| `./lab/run test` | **PASS** | **109 passed + 1 ignored**: 52 lib, 8 `authority_boundary`, 8 bench, 1 faults, 8 hostile, 7 input, 21 integration, 4 journal; ignored `faults_extended`; 20 s, `oom_kill=0`. | `test-1798221267` |
| `./lab/run faults` | **PASS** | **101/101 copy** and **101/101 arena**; copy FD 12/12 RSS delta 0 KiB, arena FD 12/12 RSS +4 KiB. | `faults-1798221293` |
| `./lab/run shell -- sh -c 'cargo test --locked --offline --test authority_boundary'` | **PASS** | **8/8** (authority free of DRM/renderer tokens; new hooks stay feature-gated under `src/backend`). | `shell-1798221293` |
| `./lab/run drm-session-court` | **PASS** | Default unchanged: seed 20261225, 16 recoveries, 39 verified frames (A observed 7, restored A 16, B 16), boundaries `[after_flip:3,handoff:3,idle:4,retiring:3,submit:3]`, handoff kills 3, completion faults 3/3, `stale=1 dup=2`, starts 21/preps 49/retires 46/acks 43/boundaries 9, `baseline_fbs=0`, focus 1:1, accepted total 2, disconnect phase restored, journal 75 lines with worker_failed/restoration_completed, `present_attempts_gt1=0`, FD growth 0 (warmup 12→12), RSS +164 KiB; guest wall 12 s, serial 53,020 B. | `drm-session-court-1798221299` |
| `./lab/run drm-session-court --fault-matrix` | **PASS** | Seed 20261225, 13/13 cases executed, `before_commit_retries=5 after_commit_uncertain=8 before_commit_exhausted=1 retire_rejected=2 fatal_epochs=11 authority_replacements=11 quarantined_no_reuse=8 reused_pending=0 fake_retirement_evidence=0 fake_prep_or_ack_after_failure=0 oracle=exact_full_frame_640x480_XRGB8888 stale=0 dup=0`, journal 75 lines with worker_failed/restoration_completed, FD growth 0 (12→12), RSS +76 KiB; guest wall 19 s. | `drm-session-court-1798221318` |
| `./lab/run drm-session-court --fault-matrix --seed 20261226` | **PASS** | Seeded matrix identical counters/assertions, 13/13 executed, FD growth 0, RSS +72 KiB; guest wall 19 s. | `drm-session-court-1798221337` |
| `./lab/run drm-court` | **PASS** | Unchanged guest probe+court (`mode=both`, 32 recoveries, 96 verified frames), `summary=ok=105 unsupported=4 failed=0`, coordinator FD post-warmup growth 0, RSS +140 KiB, wall_ms 16,915. | `drm-court-1798221360` |
| `./lab/run seam` | **PASS** | Feature seam clippy + probes + `authority_boundary` 8/8. | `seam-1798221177` |
| `./lab/run gl-seam` | **PASS** | Software-GL court 5/5, 101 seeded recoveries, nested llvmpipe scope; software module shared-path tests ran after scalar-oracle addition. | `gl-seam-1798221181` |

- **TCG timing matrix (`label=guest_qemu_tcg_not_native`, NOT native performance):**
  - default court (`drm-session-court-1798221299`, n=16): kill→restored-verified
    min/avg/max 192/215/271 ms; B commit→verified 78/84/94 ms; authority
    detect_us 0/34092/76469; recover_us 92297/107002/134145; cycle 424/526/715 ms.
  - fault matrix seed 20261225 (`drm-session-court-1798221318`): total_ms=14348;
    per-case total ms `before_commit_retry_scanout:650,
    before_commit_retry_capture:672, before_commit_exhausted:715,
    missing_crtc_fence:633, missing_wb_fence:681, delayed_flip:2652,
    delayed_vblank:2669, fence_not_signaled:1889, fence_wait_error:677,
    vblank_ioctl_error:678, crtc_seq_error:678, retire_getfb2_error:736,
    retire_still_present:756` (fault_case `case_ms` excludes follow-up frame;
    per-case total includes restore/trigger/follow-up; bounded waits account for
    the delayed/fence timeouts).
  - fault matrix seed 20261226 (`drm-session-court-1798221337`): total_ms=14547;
    per-case totals 663/694/758/679/706/2657/2666/1880/689/682/690/766/750 ms.
  - All timings are guest QEMU TCG values, not native performance; detection
    time and time to first verified restored frame remain reported separately.
- **Invariants/trends:** default court unchanged (`present_attempts_gt1=0`, FD
  growth 0, RSS +164 KiB, accepted/active/focus identity preserved, exact
  oracle A/restored A/B, disconnect phase); fault matrix exercised all 13
  injected branches with hit counts >0, no AfterCommit retry, no reuse or
  fabrication of retirement evidence, exact oracle restored/follow-up frames,
  unchanged stale/duplicate counters, bounded journal/FD/RSS; `./lab/run test`
  and feature lib tests green; no production authority/core modules changed.
- **What this record proves:** in the synthetic guest, BeforeCommit failures
  retry safely and boundedly; AfterCommit submission uncertainty quarantines
  pending resources and fails the epoch for real authority supervisor
  replacement/restoration without blind retry or fake retirement evidence;
  non-`ENOENT` `GETFB2` errors are rejected as retirement proof; device/fence/
  timeout error paths are handled without panic or authority-state corruption;
  and the optimized software compositor matches an independent simple scalar
  reference across the tested geometries/damage/occlusion/alpha/skip cases.
- **What this record does not prove / non-claims:** synthetic virtual-kernel
  VKMS in QEMU TCG only; no physical GPU scanout, R2/R3, production DRM worker
  promotion, seat/logind/VT/lock, physical input, EGL/GBM/zero-copy or
  protocol dmabuf/syncobj. The VKMS writeback-composer pending-job kernel
  limitation is distinct and **not solved** by this change: the missing-
  writeback-fence injection only bounds-drains that accepted capture commit in
  the fault matrix to avoid triggering the documented limitation, while still
  classifying the missing descriptor as AfterCommit. Fault injection is
  guest-test-only, feature-gated, deterministic and not production behavior.
  Scalar oracle tests cover bounded seeded geometries/patterns, not all
  possible inputs or independent execution at runtime.
- **NOT RUN:** `./lab/run faults-extended` (100,000-recovery extended court)
  — production authority/worker recovery state machines and default paths
  were not changed; changes are feature-gated guest worker/court logic,
  tests-only scalar oracle and docs. No full 256-cycle guest stress rerun was
  performed for the same reason; the default campaign and two fault-matrix
  seeds cover the changed paths.

## Record: working tree (D39: guest-only deterministic VKMS writeback pending-job failure-boundary reproduction)

- **Scope and fixture:** feature-gated guest-only experiment
  `src/backend/drm_wb_crash.rs` (compiled only with non-default
  `drm-session-court`, no new crate, `Cargo.lock` unchanged), selected by the
  staged immutable initramfs entry `pikes drm-probe` via `mode=wb-crash`
  (`./lab/run drm-wb-crash`). The host script `lab/drm_wb_crash.sh` re-verifies
  `lab/guest.lock` pins, builds the feature binary offline, stages it with its
  libc closure on a read-only virtio-9p share and boots one fresh bounded QEMU
  TCG guest per fixed case (`-accel tcg`, 512 MiB/2 vCPU, no `/dev/kvm`, no
  host devices, no network, serial cap 2 MiB, case timeout 55 s, case max 45 s,
  total 600 s). Coordinator (`pikes drm-wb-crash`) holds no DRM descriptor;
  owning actor (`pikes drm-wb-actor`) takes DRM master and creates the VKMS
  writeback capture commit; optional independent keeper (`pikes drm-wb-keeper`)
  owns a source writeback-client framebuffer (`keeper`) or target dma-buf
  holder fd; fresh replacement probe (`pikes drm-wb-probe`) verifies scanout and
  up to two writeback captures on a new DRM fd/master. Kernel evidence is read
  from `/proc/sys/kernel/tainted` and `SYS_syslog` READ_ALL (with bounded
  `/dev/kmsg` fallback) plus raw serial scanning; console loglevel is set to 7
  only for the case. Coordinator emits `oops_evidence` / `oops_excerpt` and
  `case_result`; observed kernel faults are recorded as evidence, not hidden.
  **Synthetic guest VKMS only; no physical GPU, no R2/R3, no production DRM
  promotion, no seat/logind/VT/lock.**
- **Fixed 13-case reproduction matrix (fresh guest per case, 0 oops, 0 panic,
  0 WARN delta, 0 taint, all 13 guests stable/poweroff, all 13 scanout ok):**

| Case | Point / action / ownership | Observed oops / stack | Replacement probe outcome |
|---|---|---|---|
| `control_scanout_sigkill` | immediate SIGKILL, scanout-only (no writeback job) | no oops; tainted 0 | scanout yes, writeback yes (first capture) |
| `capture_immediate_sigkill` | commit accepted then SIGKILL, actor owns source+wb fb, dma_heap target | no oops; no WARN/taint | scanout yes; capture1/capture2 flip+vblank+CRTC fence yes, **wb fence no after 1500 ms each**, `recovered_later=no`; **writeback wedged for boot** |
| `capture_after_flip_sigkill` | flip/vblank event seen (`flip_ok=yes`), wb fence unsignaled, then SIGKILL | no oops; no WARN/taint | same permanent writeback wedge (`capture1/2 wb_fence=no`) |
| `capture_at_vblank_sigkill` | after flip plus one more VBLANK, then SIGKILL | no oops | scanout yes, writeback yes (first capture) |
| `capture_immediate_close_fd` | immediate explicit DRM fd close/exit | no oops | wedged (`capture1/2 wb_fence=no`) |
| `capture_immediate_drop_master_close` | DROP_MASTER then close | no oops | wedged (master drop is not required) |
| `capture_disable_wb_sigkill` | after flip, blocking commit disabling writeback connector (`CRTC_ID=0`,`WRITEBACK_FB_ID=0`), then SIGKILL | no oops | wedged (disabling connector alone does not drain/complete the in-flight job) |
| `capture_drain_wb_close` | at VBLANK, wait for wb out-fence (`drained=yes drain_ms=21`), then close | no oops | scanout yes, writeback yes (drain avoids wedge) |
| `keeper_owns_source_fb_sigkill` | immediate SIGKILL; separate keeper process owns source fb | no oops | scanout yes, writeback yes (no client source-fb removal commit) |
| `keeper_owns_wb_fb_sigkill` | immediate SIGKILL; keeper owns wb fb only, actor owns source fb | no oops | wedged |
| `keeper_owns_both_sigkill` | immediate SIGKILL; keeper owns source+wb fb | no oops | scanout yes, writeback yes |
| `holder_device_dmabuf_sigkill` | immediate SIGKILL; keeper keeps target dma-buf fd alive, actor imports/owns wb fb | no oops | wedged (target buffer lifetime is not the trigger) |
| `capture_dumb_target_sigkill` | immediate SIGKILL with dumb writeback target instead of dma_heap/PRIME | no oops | wedged (dma_heap/PRIME target is not required) |

- **Observed guest facts (not hypotheses):** a SIGKILL or clean close of
  the DRM client that owns the *source* framebuffer while a writeback capture
  commit is pending leaves scanout healthy (fresh probe scanout commit, flip,
  vblank, CRTC out-fence all succeed) but permanently prevents writeback
  out-fences from signaling for that boot: both probe capture attempts commit,
  flip, vblank and signal the CRTC fence, then time out their writeback
  out-fence after 1500 ms (`capture1_ok=no capture2_ok=no
  writeback_recovered_later=no cleanup=skipped`). Keeping the source
  framebuffer owned by a separate keeper process prevents the wedge; draining
  the pending writeback fence before close prevents it; keeping the target
  dma-buf fd alive, using a dumb target, dropping master before close, owning
  only the writeback framebuffer, or issuing a blocking writeback-disable
  commit do not. No case in this matrix produced a kernel oops, `WARNING:`
  line, panic or taint (`fault_markers_delta=0 warnings_delta=0
  tainted_after=0`), and every guest remained stable enough to run the probe
  and power off normally. The previously recorded pre-split stress artifact
  `drm-session-court-1798215852` (ring log `Oops` in
  `vkms_composer_worker+0x168/0x250 [vkms ...]`, CR2 `0000561e129b5000`, then
  `crtc=true wb=false` for subsequent epochs) is **not** reproduced by any
  single-shot deterministic point here; the deterministic consequence observed
  instead is the permanent writeback-fence wedge, which is the same
  `wb=false` symptom and is itself an unrecovered boot-level failure. The
  recorded oops remains a previously observed stress/secondary kernel fault,
  not something this fixture claims to have eliminated or reproduced.
- **Mechanism (source/upstream hypothesis, separately labelled):** reviewed
  pinned-version-aligned upstream `v7.3` `vkms_writeback.c`, `vkms_composer.c`,
  `vkms_crtc.c`, `vkms_drv.h`, `drm_writeback.c`, `drm_file.c`,
  `drm_framebuffer.c` and `drivers/gpu/drm/drm_vblank_helper.c` (bounded
  research fetch only; no kernel source/headers exist in the immutable guest
  image and no kernel build was attempted). In that source, closing the fd
  triggers `drm_file_free` -> `drm_fb_release` -> `drm_framebuffer_remove` ->
  `atomic_remove_fb` for the client-owned source fb, which commits a new CRTC
  state disabling the plane and replaces `output->composer_state`;
  `vkms_wb_atomic_commit` stores pending job state
  (`crtc_state->active_writeback`, `wb_pending=true`) and queues the job on
  `wb_connector.job_queue`; only `vkms_composer_worker` signals completion via
  `drm_writeback_signal_completion` FIFO pop when composing the state whose
  `wb_pending` is set. If the state carrying the pending job is replaced/freed
  before the vblank timer schedules and runs its composer work, the job stays
  at the head of `job_queue`; each later writeback job's completion pops the
  *previous* job's out-fence, so every new out-fence is permanently one job
  behind (matching the observed capture1/capture2 `wb_fence=no` while flip/
  vblank/CRTC fence work), and scanout remains independent. `vkms_atomic_crtc_
  destroy_state` only warns on pending `composer_work` then frees the state,
  a plausible source of the older `vkms_composer_worker` oops when the work
  runs on a destroyed/replaced state; that UAF path is a hypothesis here, not
  directly observed in these single-shot runs. These are source-based
  hypotheses and synthetic guest observations, not a production VKMS claim.
- **Mitigation/kernel-fix feasibility:** verified guest-level avoidance paths
  are (1) an independent keeper process holding the source framebuffer (or
  framebuffer ownership not tied to the dying worker) and (2) draining the
  pending writeback completion before close/teardown where teardown is not an
  arbitrary SIGKILL. Neither is applied to the normal court worker (no
  production/core change; the court's scheduled `submit` kill deliberately
  lands on the scanout-only commit phase, which has no pending writeback job).
  A kernel fix was **NOT RUN / unverified**: the bounded 4 GiB/2 CPU lab has
  no kernel source/headers/build tree, the guest image and `lab/guest.lock` are
  immutable pins, and building a full matching 7.3.9 kernel/module is outside
  the bounded lab. Candidate upstream-scope fix (lifecycle, to be built and
  verified only in a separately authorized lab/guest image): ensure a pending
  `vkms_writeback_job` is completed/failed/signaled when its CRTC/connector
  state is replaced or the source framebuffer is removed (for example anchor
  the composer state/job lifetime to the work item, cancel/flush pending
  composer work before freeing `vkms_crtc_state`, and avoid leaving a queued
  job stranded when `composer_state` switches). No kernel patch was written or
  loaded; no fix claim is made.
- **Commands, results and fresh artifacts:**

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run doctor` | **PASS** | Bounded memory/cpu/pids/net/uid/toolchain/image/guest checks. | `doctor-1798222320` |
| `./lab/run fmt-fix`, `fmt` | **PASS** | Formatting applied/checked. | `fmt-fix-1798222575`, `fmt-1798222576` |
| `./lab/run clippy` | **PASS** | Default `--all-targets -- -D warnings`. | `clippy-1798222580` |
| `./lab/run shell -- sh -c 'cargo clippy --locked --offline --all-targets --features drm-session-court -- -D warnings && cargo clippy ... --features drm-session-court,drm-smithay-seam,accelerated-gl -- -D warnings'` | **PASS** | Feature and combined-feature clippy exit 0 (also `shell-1798222366`). | `shell-1798222582` |
| `./lab/run shell -- sh -c 'cargo test --locked --offline --lib --features drm-session-court'` | **PASS** | Feature lib tests **60 passed** (includes 2 new wb-crash parse/klog unit tests). | `shell-1798222371` |
| `./lab/run drm-wb-crash` | **PASS** | 13/13 fixed cases executed (one fresh TCG guest each): 0 oops/vkms_composer_worker/kernel_panic, 13 scanout ok, **5 writeback ok / 8 wedged**, 0 probe unresponsive; guest total wall 74 s, 55,108 serial bytes, binary `7c62d67d...`, kernel 7.3.9-arch1-1. | `drm-wb-crash-1798222698` |
| `./lab/run drm-wb-crash --case control_scanout_sigkill` (smoke) | **PASS** | 1/1, scanout+writeback yes. | `drm-wb-crash-1798222377` |
| `./lab/run drm-wb-crash --case capture_immediate_sigkill --case capture_after_flip_sigkill --case capture_at_vblank_sigkill` | **PASS** | 3/3: immediate and after_flip wedge (`wb=false`), at_vblank healthy; 0 oops. | `drm-wb-crash-1798222388` |
| `./lab/run test` | **PASS** | **109 passed + 1 ignored** (52 lib, 8 authority_boundary, 8 bench, 1 faults, 8 hostile, 7 input, 21 integration, 4 journal; ignored `faults_extended`); 25 s, peak 611,119,104 B, `oom_kill=0`. | `test-1798222588` |
| `./lab/run faults` | **PASS** | 101/101 copy and 101/101 arena. | `faults-1798222616` |
| `./lab/run shell -- sh -c 'cargo test --locked --offline --test authority_boundary'` | **PASS** | Authority boundary **8/8** (new gated-module wiring included). | `shell-1798222618` |
| `./lab/run drm-court` | **PASS** | Unchanged guest probe+court `ok=105 unsupported=4 failed=0`. | `drm-court-1798222621` |
| `./lab/run drm-smithay-seam` | **PASS** | Unchanged seam fixture `seam result=PASS` (guest wall 10 s). | `drm-smithay-seam-1798222646` |
| `./lab/run drm-session-court` | **PASS** | Default seed `20261225`, 16 recoveries, 39 verified frames, boundaries `after_flip:3,handoff:3,idle:4,retiring:3,submit:3`, `present_attempts_gt1=0`, FD growth 0, RSS +164 KiB, accepted 2, journal 75 lines. | `drm-session-court-1798222660` |
| `./lab/run drm-session-court --fault-matrix` | **PASS** | 13/13 cases, `before_commit_retries=5 after_commit_uncertain=8 before_commit_exhausted=1 retire_rejected=2 fatal_epochs=11 authority_replacements=11 reused_pending=0 fake_retirement_evidence=0 oracle=exact...`, FD growth 0, RSS +96 KiB. | `drm-session-court-1798222676` |

- **TCG timings (label=guest_qemu_tcg_not_native, not native):** full matrix
  `drm-wb-crash-1798222698`: 13 fresh guests, total wall 74 s, build 0 s
  (cached), per-case QEMU wall 3–8 s (healthy/control/drain/keeper cases 3–4 s;
  wedged cases 6–8 s due to two 1500 ms writeback-fence probe waits); worst
  `capture_dumb_target_sigkill` 7 s; serial total 55,108 B. All guest timings
  are QEMU TCG only and not native performance.
- **What this record proves / non-claims:** in the synthetic VKMS guest, a
  writeback-capture client killed/closed while its writeback job is pending
  deterministically leaves scanout working but permanently wedges writeback
  out-fences for that boot (one-job-lag); keeping the source framebuffer alive
  in an independent keeper or draining completion before close avoids it;
  target-fd lifetime, master drop, dumb vs dma_heap, writeback-fb ownership and
  writeback-connector-disable commits are not the trigger. The normal court's
  scheduled `submit` kill lands on the scanout-only phase and avoids this
  faulty window; that is **not** arbitrary-crash recovery inside the window,
  and the court's writeback-oracle verification depends on VKMS writeback
  health for the boot. No kernel oops was observed in these 13 single-shot
  cases; the older recorded `vkms_composer_worker` oops remains unverified as a
  single-shot deterministic point, and no kernel fix was built or claimed.
  Synthetic virtual-kernel evidence only; no physical GPU, R2/R3, seat/logind/
  VT/lock, production DRM backend promotion, or protocol dmabuf/syncobj.
- **NOT RUN:** `./lab/run faults-extended` (100,000-recovery extended court) —
  production authority/core/worker state machines were not changed; changes
  are feature-gated guest test fixture, lab launcher/script and docs. Kernel
  build/patch verification — infeasible in the bounded 4 GiB/2 CPU immutable-
  guest lab as explained above; candidate fix documented, not claimed.

## Record: working tree (M1.1 one real unmodified terminal application under Pikes with worker-kill state preservation)

- **Scope:** M1.1 adds one real, unmodified Wayland terminal application
  (`foot 1.29.0-2`, pixman/SHM renderer, no GPU) running under the production
  Pikes session authority in the bounded offline Docker lab, preserving the
  client connection/terminal process/PTY/state across presentation-worker
  kills. This is one terminal only: **no broad application compatibility
  claim, no GPU/DRM/EGL/GBM, no physical seat/input/login/lock, no Omarchy
  shell/Quickshell compatibility, no clipboard/primary selection transfer,
  no popups/subsurface/CSD composition, no tiling/workspaces/layer-shell.**
  Synthetic keyboard input only via existing private `ctl.sock` hooks.
- **Image pin and package additions (explicit network phase `./lab/run image`,
  artifact `image-1798222968`):** image
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m3-app`, id
  `sha256:05d39d50f63fc21fb35ba9cf4e63b6f3259ec482776db999ad61e8ebf743e254`,
  base `archlinux@sha256:ff915a70e9b20e35d4bd0b596df4d5955ad252c3df03b9fcc8f71890ea5ae334`,
  Arch snapshot `2026/12/20`, Rust `1.100.1`, Omarchy fixture `v4.6.3` commit
  `470ba00c2fc246eaa5903863d9a81c48225687e1` unchanged; 231 packages,
  `packages_sha256=d40badec86a55ca65b7aefe5f2a575ad8154bc5e617a4364ac69842fe4ebc333`
  (`lab/image.lock`, `lab/image-packages.lock`). Added `foot 1.29.0-2`,
  `ttf-dejavu 2.37+18+g9b5d1b2f-8`, `fcft 3.3.3-1`, `fontconfig 2:2.18.4-1`,
  `freetype2 2.15.0-1`, `graphite 1:1.3.15-1`, `harfbuzz 15.2.0-1`,
  `libutf8proc 2.12.0-1`; no python package added. `doctor` now checks foot's
  exact banner (`foot version: 1.29.0 (Dec 19 2026, branch 'makepkg') +pgo
  +ime +graphemes +toplevel-tag +blur -assertions`) and that
  `fc-match monospace` resolves `DejaVuSansMono.ttf: "DejaVu Sans Mono"
  "Book"`. Omarchy fixture pin unchanged; no new Cargo crates; `Cargo.lock`
  unchanged.
- **Protocol gaps fixed (minimal production authority changes):**
  1. `src/session/wayland.rs` + `src/session/mod.rs`: minimal
     `wl_data_device_manager` v3 global with `wl_data_source`/`wl_data_device`
     object lifecycle/request handling. `foot` refuses to start without this
     global (`no clipboard available (wl_data_device_manager not implemented by
     server)` was observed on the pre-fix run). **Selection, primary selection,
     offers and drag-and-drop data transfer are NOT implemented**; requests are
     accepted/destroyed cleanly and no offers are emitted.
  2. `src/session/wayland.rs`: static self-contained basic-US alphanumeric XKB
     keymap text expanded from `ESC,1..3,a,b,space` to letters `a..z`/`A..Z`,
     digits `0..9`, basic US punctuation, `Escape`, `Tab`, `Return`,
     `BackSpace`, `Space`, `Caps_Lock`, `Shift_L/R`, `Control_L`, `Alt_L` with
     `ONE_LEVEL`/`TWO_LEVEL` types and `modifier_map`. Still a static subset:
     no system XKB layout database, compose/dead keys, multi-layout groups,
     LEDs or key-repeat timers; Pikes links no XKB library. Lab validation:
     `xkbcli compile-keymap` rc=0, compiled output 7,939 B (`shell-1798223419`),
     and a temporary lab-only libxkbcommon probe confirmed base/shift keysyms
     (`a/A,b/B,c/C,d/D,Return,BackSpace,space,Shift_L,Escape`;
     `shell-1798223423`).
  3. `src/session/mod.rs` (`on_commit`): only surfaces holding an active
     `xdg_toplevel` role enter the committed scene. Roleless/cursor/subsurface
     buffer commits release the client buffer and complete callbacks
     immediately (no snapshot, no top-level layer); synchronized subsurface
     composition remains unsupported. Foot is run with its normal option
     `csd.preferred=none` so CSD subsurfaces are not instantiated; the unused
     overlay subsurface is not committed. `wl_subcompositor` v1 from Smithay
     remained present (foot requires its presence at startup).
- **Court processes and fixture:** production `pikes session` authority with
  private 0700 runtime/home; replaceable software worker via the existing
  production spawn/IPC/recovery path; unmodified
  `foot -o font=DejaVu Sans Mono:size=8 -o pad=0x0 -o csd.preferred=none
  -w 320x240 -D <runtime> /bin/sh <fixture.sh>` with private `HOME`/`XDG_*` and
  `WAYLAND_DISPLAY`; fixture script prints `PIKES-TERMINAL-READY`, then for
  each input line appends it to a private proof file and prints
  `MARKER:<line>`. Real path: synthetic `ctl.sock` key/modifier injection →
  authority `wl_keyboard` events → foot XKB → real PTY → `/bin/sh`. No foot
  patches, forks or terminal test hooks. Foot logs non-fatal warnings for
  optional globals it does not find (`primary selection`, `XDG activation`,
  `fractional scaling`, `server-side cursors`, `xdg-toplevel-icon`, `text
  input/IME`); no fatal startup message occurred.
- **Court scenarios and assertions (`tests/app_terminal.rs`):**
  - *Idle worker kill* (`terminal_app_court_idle_worker_kill_preserves_client_state`):
    terminal startup frame differed from background (non-background pixels
    74,412; FNV hash `0x339aa48c00ce0726`); synthetic `a b c Return`→ proof
    `abc`, display hash changed to `0x9b1434513489d999`; kill idle worker
    `SIGKILL`; authority advanced epoch 1→2, worker pid 44→67, restored epoch-2
    output pixels byte-equal to pre-kill reference (`restored_pixels_equal_pre_kill=true`,
    same hash), writer pid matched new worker; terminal pid 45 alive/unchanged,
    connection id `1` unchanged, `accepted_connections=1`,
    `active_connections=1`, `keyboard_focus=1:2`, no reconnect; then
    `d e Backspace Return` → proof `d`, display changed
    (`0xfc9c34b289245fa6`), and `Shift+a Return` → proof `A`, display changed
    (`0xf46ba8c223246571`). Status: stale/duplicates/rejected=0,
    in_flight/pending_callbacks/restoring=0, synthetic events 22,
    ignored/rejected 0; FD 12/12, RSS 5132→5136 KiB; idle detect/recover
    0/2126 µs; total 138 ms (debug container, not performance); teardown
    verified terminal/shell/worker/authority PIDs gone.
  - *Active recovery kill before restore acknowledgement*
    (`terminal_app_court_active_recovery_kill_before_restore_ack`): armed
    existing one-shot `restore_pause`, killed current worker, replacement epoch
    2 paused at restore completion with phase `recovering`; its written epoch-2
    frame was valid/pid-matched and pixel-equal to startup frame
    (`0x339aa48c00ce0726`); killed the paused replacement; epoch 3 replacement
    restored the same pixels exactly (`restored_pixels_equal_ready=true`), same
    terminal pid 16/connection id `1`/focus `1:2`; synthetic `a b c Return` →
    proof `abc`, display changed (`0x9b1434513489d999`); stale/duplicates/
    rejected=0, in_flight/pending/restoring=0, synthetic events 8, FD 12/12,
    RSS 5156→5156 KiB, detect/recover 4890/27055 µs; total 107 ms; clean
    teardown.
  - Pixel verification documented in `docs/contracts.md` §20: independent
    empty-background comparison/count, pixel FNV hashes stable/change checks,
    byte-exact restored-frame comparison to pre-kill reference, and output
    header epoch/pid checks; not OCR or an independent terminal-glyph oracle.
  - Default-suite protocol regressions (`tests/app_protocol.rs`, 3 tests,
    run without foot): data-device manager v3 plus compositor/seat minimum
    versions/object lifecycle; expanded keymap text assertions plus
    `xkbcli compile-keymap` execution; non-toplevel surface commit is released/
    callback-completed but not presented, while xdg_toplevel still presents.
- **Commands, results and fresh artifacts:**

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run image` | **PASS** | Built `pikes-lab-omarchy:4.6.3-arch2026-12-20-m3-app` id `sha256:05d39d50f63fc21fb35ba9cf4e63b6f3259ec482776db999ad61e8ebf743e254`, 231 packages; foot 1.29.0-2; Omarchy fixture unchanged. | `image-1798222968` |
| `./lab/run doctor` | **PASS** | 4 GiB/0 swap/2 CPU/256 PID limits, image id matches lock, rustc 1.100.1, Omarchy lock, no Python, **foot banner + DejaVu monospace PASS**, network/host-env isolation PASS. | `doctor-1798223758` |
| `./lab/run test` | **PASS** | **112 passed + 3 ignored**: 52 lib, 3 `app_protocol`, 8 `authority_boundary`, 8 bench, 1 faults, 8 hostile, 7 input, 21 integration, 4 journal; ignored 2 `app_terminal`, 1 `faults_extended`; 27 s, peak 444,559,360 B, `oom_kill=0` (post-format re-run; same counts as `test-1798223814`). | `test-1798224182` |
| `./lab/run faults` | **PASS** | **101/101 copy** and **101/101 arena**; copy FD 12/12 RSS 4612→4612 KiB, arena FD 12/12 RSS 4712→4716 KiB (+4 KiB); seed `0x50696b6573210001`. | `faults-1798223843` |
| `./lab/run shell -- sh -c 'cargo test --locked --offline --test authority_boundary'` | **PASS** | Authority boundary **8/8** (no forbidden renderer/DRM tokens in production authority/core). | `shell-1798223845` |
| `./lab/run app-court` | **PASS** | 2/2 foot tests: idle worker kill + active `restore_pause` kill before restore ack; exact restored pixels, unchanged connection/focus/terminal PID, proof lines `abc`, `d`, `A`; FD 12/12, RSS delta ≤4 KiB; teardown clean. Re-runs `app-court-1798224160`, final `app-court-1798224231` PASS 2/2 (same hashes/proof; final idle recover 2274 µs, active detect/recover 2803/27209 µs, FD 12/12, RSS delta ≤4 KiB). | `app-court-1798223855`, `app-court-1798224160`, `app-court-1798224231` (summaries `app-court-idle-kill.txt`, `app-court-active-recovery.txt`) |
| `./lab/run fmt-fix`, `./lab/run fmt` | **PASS** | Formatting applied/checked (final). | `fmt-fix-1798224228`, `fmt-1798224229` |
| `./lab/run clippy` | **PASS** | Default `--all-targets -- -D warnings` (final). | `clippy-1798224230` |
| `./lab/run seam` | **PASS** | accelerated-seam clippy, probe 1/1, `authority_boundary` 8/8. | `seam-1798223859` |
| `./lab/run gl-seam` | **PASS** | accelerated-gl clippy, `gles_worker` 1/1, `egl_probe` 1/1, boundary 8/8, release `accelerated_gl` 5/5 (software llvmpipe only). | `gl-seam-1798223881` |
| `./lab/run bench` | **PASS** | Release 8/8 (`bench-1798223955`, 41 s, peak 1,189,859,328 B, `oom_kill=0`): direct 14.05, monolithic 31.45, split copy 52.61, split mapped 70.36, split arena 39.52 µs/frame; informational `split_cpu_budget_5pct=FAIL` 25.7%; no new performance claim. | `bench-1798223955` |

- **What this record proves:** in the bounded headless software lab, an
  **unmodified real Wayland terminal application** (`foot 1.29.0-2`) establishes
  a real client connection to the production authority, renders through the
  replaceable software worker, receives real keyboard events through
  `wl_seat`/`wl_keyboard` and a valid static XKB keymap, runs `/bin/sh` in its
  real PTY, writes proof through that PTY, and preserves its process,
  connection identity, focus and previously displayed terminal pixels across
  idle and active (before-restore-ack) presentation-worker kills. Restored
  frames are verified byte-exact against pre-kill pixels; post-kill input
  (`d`/Backspace/Shift-uppercase) continues over the same connection. The
  default suite covers the added `wl_data_device_manager` object graph,
  expanded keymap compilation and toplevel role guard without foot; authority
  boundary, faults (both transports), seam/gl-seam, formatting/clippy and the
  existing bench remain green.
- **What this record does not prove / non-claims:** only one real application
  (foot) is tested; no other terminal/application compatibility claim. No
  GPU/DRM/EGL/GBM/KMS, physical display, hardware/accelerated path, physical
  input device/hotplug/seatd/logind/VT/lock, login integration, Omarchy
  shell/Quickshell, clipboard/primary selection/DnD data transfer (only the
  data-device object graph exists), popups/subsurface composition/CSD,
  tiling/workspaces/layer-shell, screencopy/portal, or broad protocol
  compliance. The keymap remains a static basic-US subset (no compose/dead
  keys/multi-layout/LEDs/key repeat timers), and input is synthetic through the
  private control socket. Timings are debug-lab bounds, not performance.
- **NOT RUN:** `./lab/run faults-extended` (full 100,000-recovery extended
  court) — production recovery state machines were not changed; faults
  101/101 both transports and the app court recovery tests cover the touched
  paths. Guest DRM courts (`drm-court`, `drm-smithay-seam`, `drm-session-court`,
  `drm-wb-crash`, `drm-image`) — feature-gated guest modules and pinned guest
  artifacts were not changed; no guest/GPU/hardware run was performed.

## Record: working tree (M1.2 minimal authority tiling/focus/workspaces with real-app WM court)

- **Code state:** checkout `4a2e270` plus the M1.2 working tree: new pure
  `src/core/wm.rs`; `src/core/{mod,input,journal}.rs`, `src/ipc.rs` (version 2
  tile destination metadata), `src/backend/{software,gles_worker}.rs` tile
  clipping, `src/session/{mod,wayland}.rs` opt-in `--wm` mode/configures/focus/
  hidden retention, `src/main.rs` `--wm` flag, `tests/common/mod.rs` WM fixture
  client + parse/oracle helpers, new `tests/wm.rs` (3 default tests) and
  `tests/wm_court.rs` (2 ignored real-foot tests), `lab/manifest.env`
  `PIKES_WM_COURT_TIMEOUT=300`, `lab/run` `wm-court` command. No new crates;
  `Cargo.lock` unchanged; image unchanged (`pikes-lab-omarchy:4.6.3-arch2026-12-20-m3-app`,
  id `sha256:05d39d50f63fc21fb35ba9cf4e63b6f3259ec482776db999ad61e8ebf743e254`).
  Toolchain `rustc/cargo 1.100.1`; Omarchy fixture `v4.6.3` commit unchanged.
- **Scope and non-claims:** M1.2 adds an **opt-in** `--wm` production
  authority mode (default remains M0/M1 unmanaged stacked toplevels) with a
  pure deterministic 3-workspace column tiling/focus policy, authority-owned
  `Alt+h/l`, `Alt+Shift+h/l`, `Alt+1/2/3`, `Alt+Shift+1/2/3` shortcuts, tile
  size/`activated` xdg configures, destination tile clipping metadata, hidden
  workspace snapshot retention and worker-recovery preservation. Evidence is
  headless software 320×240 with synthetic keyboard/pointer input through the
  private `ctl.sock` hooks; real apps are unmodified `foot 1.29.0-2` terminals
  plus deterministic SHM clients. **No floating layout, gaps setting,
  keybinding config, full WM config, layer-shell/panel, lock/seat/login,
  physical GPU/input, clipboard transfer, popups/subsurfaces/CSD or broad
  Hyprland/Quickshell compatibility** is implemented or claimed; this is not a
  production WM and `--wm` is not the default session mode.
- **Pure reducer/court scenarios (default suite `tests/wm.rs` + unit tests):**
  - `src/core/wm.rs`: deterministic layout for 1, 2, 3 and 1..=16 windows
    (single full 320×240; two 160/160; three 106/106/108 with last absorbing
    remainder; full coverage; narrow-output zero-width columns), focus
    cycle/wrap, swap, deterministic removal fallback, workspace hide/restore
    order/focus memory, move-to-workspace re-tile, `MAX_LAYERS=16` bound, and
    all shortcut/modifier matching (including Control suppression and unknown
    keys) with bounded consumed-key tracking.
  - `src/core/input.rs` WM visibility sync (only visible tiles hit-testable,
    atomic focus/pointer leave/enter, pointer motion on tile geometry change,
    hidden/unknown focus rejected); `src/core/mod.rs` hidden-layer retention
    and visible-only `Hello`; `src/backend/software.rs` tile clipping of large
    and small sources plus full/damage parity.
  - `tests/wm.rs` (3 real-Wayland-SHM tests): two-column/three-column exact
    solid-scene oracles, configure sizes `160×240`/`106×240`/`108×240` and
    `activated` state, focus shortcuts leave/enter + bound keys not delivered
    and unbound keys routed only to focused client, workspace hide/show with
    hidden commit callback completion and overwritten released-SHM retention,
    move/swap/destroy/focus fallback, pointer tile hit-testing/local coords and
    button routing, idle + active `restore_pause` worker kill on copy and arena
    transports with byte-exact restored pixels, unchanged connection IDs/focus/
    workspace/order and FD/RSS bounds. All 3 pass in `./lab/run test`.
- **Real-foot WM court (`tests/wm_court.rs`, `./lab/run wm-court`):**
  - *Tiling/focus/workspaces/pointer*
    (`wm_court_real_terminals_tiling_focus_workspaces_and_pointer`, PASS):
    two unmodified foot terminals mapped sequentially; window 1 single
    320×240 (configured `320×240`, source `318×234`), window 2 maps -> tiled
    `160×240` columns (`x=0`/`x=160`), both configured `160×240` (A inactive,
    B active) and both source `156×234` (foot cell-grid rounding); output
    left/right tiles have 36,504 non-background pixels each; FNV hashes
    initial `0x8a57ea40379fb055`, after `ab` `0xd6685822e2cf167a`, after `cd`
    `0x2348867a34b3277d`; Alt+h focuses A and Alt+l B, typing `ab`/`cd` reaches
    the corresponding real PTY proof files (`proof_a=["ab"]`,
    `proof_b=["cd"]`) over real `wl_keyboard` events; Alt+2 shows empty
    workspace 2 (exact background), deterministic solid client C fills it with
    exact full-output solid color `[0x70,0x80,0x90,0xFF]` (`COL_C`), compared
    byte-exact against the independent `expected_solid_scene` oracle; Alt+1
    restores workspace 1
    byte-equal to pre-switch (`restored_matches_pre_switch=true`, hash
    `0x2348867a34b3277d`); Alt+Shift+2 moves foot B to workspace 2, workspace 1
    re-tiles foot A full 320×240 (configured `320×240`, source resized to
    `318×234`, hash `0x57eb1b1b8ee4aff9`); Alt+2 shows solid C left tile exact
    and foot B right tile (36,504 non-background pixels); pointer moves hit C
    then B tile rects with surface-local coords `(20,10)`/`(40,10)` and button
    events delivered to C; Alt+h focuses C then destroying C re-tiles foot B
    full 320×240 with focus fallback to B; closing foot B (real disconnect)
    empties workspace 2, clears focus, and workspace 1's foot A remains alive
    and restores. Total elapsed 304 ms (debug-lab).
  - *Worker-kill recovery across tiled multi-window + hidden workspace*
    (`wm_court_worker_kill_preserves_tiled_multi_window_and_workspace_state`,
    PASS): workspace 1 has real foot A+B tiled `160×240`; workspace 2 has
    deterministic solid client C full `320×240` (original layout includes C
    hidden, `connection=3`). Captured `pre_kill_hash=0x8a57ea40379fb055`,
    `connection_ids=1,2,3`, focus `2:5`. Overwrote C's released backing with
    another color without commit. Idle `SIGKILL` of worker: epoch 1→2,
    worker PID 64→110, restored output byte-equal to pre-kill
    (`restored_idle_equal=true`), accepted/active connections 3 and IDs
    unchanged, terminal PIDs 65/87 unchanged/alive, workspace 1, `wm_windows=3`,
    `wm_visible=2`, focus unchanged, stale/duplicate/rejected=0,
    in_flight/pending_callbacks/restoring=0. Typing `ef Return` after recovery
    reaches focused foot B's real PTY proof `["ef"]` over the same connection
    (`hash_after_type=0x0148f1a99985228a`), foot A proof stays empty. Hidden C
    remains hidden; workspace 2 switch shows exact retained solid C (not the
    overwritten backing) and switching back restores tiled A+B. Active
    recovery: armed `restore_pause`, killed current worker, replacement epoch
    3 paused in `recovering` after writing its restored frame (PID 111,
    pixel-equal pre-kill); killed paused replacement; epoch 4 (PID 112)
    restored byte-equal (`restored_active_equal=true`, hash
    `0x0148f1a99985228a`), all connection IDs/PIDs/focus/workspace invariants
    held, and typing `g Return` after active recovery reaches foot B's proof
    `["ef","g"]` again. Idle detect/recover 0/2005 µs, active
    2216/27149 µs (debug-lab; not performance); authority FD baseline 15 max
    18, RSS 5472→5800 KiB (+328 KiB); bounded journal contains `worker_failed`
    and `restoration_completed`; total 221 ms; teardown verified foot A/B,
    shell children, worker and authority PIDs gone.
  - Pixel verification: independent exact solid/background oracles are
    byte-compared for deterministic clients (including hidden retained solid
    and empty workspace); foot tiles are checked by exact configure sizes in
    status, resized foot source dims, non-background pixel counts and FNV
    hashes, not OCR/glyph comparison.
- **Commands, results and fresh artifacts:**

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run doctor` | **PASS** | 4 GiB/0 swap/2 CPU/256 PID limits, image id matches lock, rustc 1.100.1, Omarchy lock, no Python, foot banner + DejaVu monospace, isolation PASS. | `doctor-1798225991` |
| `./lab/run fmt-fix`, `./lab/run fmt` | **PASS** | Formatting applied/checked (final). | `fmt-fix-1798226169`, `fmt-1798226170` |
| `./lab/run clippy` | **PASS** | Default `--all-targets -- -D warnings` (final). | `clippy-1798226171` |
| `./lab/run test` | **PASS** | **123 passed + 5 ignored**: 60 lib, 3 `app_protocol`, 8 `authority_boundary`, 8 bench, 1 faults, 8 hostile, 7 input, 21 integration, 4 journal, 3 `wm`; ignored 2 `app_terminal`, 1 `faults_extended`, 2 `wm_court`; 21 s, peak 185,659,392 B, `oom_kill=0`. | `test-1798226172` |
| `./lab/run faults` | **PASS** | **101/101 copy** and **101/101 arena**; copy FD 12/12 RSS 4940→4944 KiB (+4), arena FD 12/12 RSS 5072→5072 KiB; seed `0x50696b6573210001`. | `faults-1798226193` |
| `./lab/run shell -- sh -c 'cargo test --locked --offline --test authority_boundary'` | **PASS** | Authority boundary **8/8** (no forbidden renderer/DRM tokens in production authority/core). | `shell-1798226043` |
| `./lab/run app-court` | **PASS** | Existing M1.1 court 2/2: idle/active foot hashes/proofs `abc`,`d`,`A` unchanged; idle recover 2141 µs, active detect/recover 2844/27031 µs, FD 12/12, RSS delta 0 KiB, teardown clean. | `app-court-1798226195` |
| `./lab/run wm-court` | **PASS** | New M1.2 court 2/2 real-foot tests: tiling/configures/focus proof `ab`/`cd`, exact solid workspace/hidden retention/pointer/move/swap/destroy/close; idle+active worker kill byte-exact, connection IDs `1,2,3`/PIDs/focus unchanged, post-recovery proof `ef`/`g`, hidden overwritten backing retained; FD 15→18, RSS +328 KiB, clean teardown. | `wm-court-1798226196` (summaries `wm-court-tiling-focus-workspaces.txt`, `wm-court-worker-kill-recovery.txt`) |
| `./lab/run seam` | **PASS** | accelerated-seam clippy, probe 1/1, `authority_boundary` 8/8. | `seam-1798226043` |
| `./lab/run gl-seam` | **PASS** | accelerated-gl clippy, `gles_worker` 1/1 (updated tile clip draw matches software reference), `egl_probe` 1/1, boundary 8/8, release `accelerated_gl` 5/5 (software llvmpipe only). | `gl-seam-1798226063` |
| `./lab/run bench` | **PASS** | Release 8/8 (3.28 s tests, peak 315,211,776 B, `oom_kill=0`): direct 14.04, monolithic 33.91, split copy 51.44, split mapped 68.24, split arena 39.66 µs/frame; informational `split_cpu_budget_5pct=FAIL` 17.0%; no new performance claim. | `bench-1798226103` |
| `./lab/run faults-extended --shard 0 --shards 100 --max-seconds 120 --debug` | **PASS** | Bounded extended shard smoke (not full 100k): **1000/1000** across all 7 courts (static 200, continuous 200, multi 200, retired 100, backpressure 100, output 100, mixed 100), wall 9548 ms, peak 30,748,672 B; receipts `faults-extended-shard-0-of-100.json`. | `faults-extended-1798226120` |

- **What this record proves:** the opt-in `--wm` authority mode deterministically
  tiles mapped xdg_toplevel windows into non-overlapping columns, sends tile
  size/activation configures, changes focus/workspace via authority-consumed
  Alt shortcuts, clips mismatched client buffers into tiles, hides non-current
  workspaces from output/input while retaining their committed snapshots, and
  preserves layout/workspace/focus/order and exact restored pixels across idle
  and active worker kills with real unmodified `foot` terminals and deterministic
  SHM clients. The default unmanaged M0–M1.1 contracts, faults, extended shard
  smoke, app court, boundary, seam/gl-seam and bench remain green.
- **What this record does not prove / non-claims:** `--wm` is opt-in and not
  the default session mode; no floating/gaps/config/keybinding-config, no
  layer-shell/panel/lock/seat/login, no physical GPU/DRM/EGL or physical input,
  no clipboard/DnD transfer, no popups/subsurfaces/CSD, no multi-output/hotplug,
  no broad application compatibility (only foot is real), and no Hyprland/
  Quickshell integration. Foot's cell-grid rounding means exact pixel oracles
  cover deterministic solid clients while foot tiles are verified by configure
  sizes, source resize, non-background counts and hashes. Timings are warm
  debug-lab observations, not performance claims.
- **NOT RUN:** full `./lab/run faults-extended` 100,000-recovery campaign (a
  bounded 1000/1000 shard smoke covers the changed visibility/restoration path;
  the full campaign is heavyweight and locally invoked); guest DRM courts
  (`drm-court`, `drm-smithay-seam`, `drm-session-court`, `drm-wb-crash`,
  `drm-image`) — feature-gated guest modules and pinned guest artifacts were
  unchanged and no guest/GPU/hardware run was performed.

## M1.2 follow-up — atomic WM scene transactions under backpressure, hidden-animation isolation and xdg-shell configure/ack enforcement

- **What changed:** `src/core/mod.rs` replaces per-layer WM effects with one
  atomic `Event::WmTransaction` (optional retained commit, bounded removal set,
  ordered complete final visible layer set), one `scene_generation` bump and one
  `SendScene` effect (or one coalesced deferred scene during restoration).
  `src/ipc.rs` bumps IPC to version 3 and adds `Scene`/`SceneArena` (same 56/72
  byte layer records, ≤16 layers, one fd per layer for `Scene`, zero for
  `SceneArena`); `src/backend/worker.rs` atomically validates/imports the final
  map, composes one full frame and acks once; feature-gated GL/guest workers
  explicitly reject scene transactions. `src/session/mod.rs` stages WM targets
  in one bounded coalesced pending target plus ≤`MAX_LAYERS` pending removals,
  defers only `InFlightFull`/`PendingCallbacksFull`, retries on freed budget,
  and advances input focus/pointer/configures only after core acceptance;
  hidden-only commits update retained scene/snapshot and complete callbacks
  without worker IPC/frame/generation/config/input work. `src/core/journal.rs`
  adds closed `wm_scene_transaction` records; status adds `wm_tx_*`,
  `hidden_commits`, `scene_generation`, `scene_acked_generation`,
  `scene_pending`, `scene_coalesced`, `pending_scene_callbacks`. `wayland.rs`/
  `session/mod.rs` enforce the pinned xdg-shell 0.32.8 configure/ack rules:
  initial bufferless commit + initial ack before buffer commit
  (`xdg_surface.unconfigured_buffer` code 3), monotonic per-surface serials /
  consumed ack serials (`xdg_surface.invalid_serial` code 4 for zero/never-sent/
  duplicate/stale), multiple pending configures (older pending ack valid, latest
  consumes all; later unacked configure does not invalidate an unrelated
  already-configured buffer commit), destroy-before-ack cleanup, role-less
  `not_constructed` and non-positive geometry `invalid_size`.
- **Deterministic test matrices (all PASS, copy and arena unless noted):**
  - *Unit/core/IPC:* all-or-nothing transaction validation/admission (scene,
    visible order, generation, callback/in-flight unchanged on `InFlightFull`,
    retry succeeds once freed), restoration coalescing (`PendingScene` replaced
    across switches, one final `SendScene`, callbacks complete on scene ack),
    one `SendScene` per accepted transaction, hidden commits no generation/no
    effect, `Scene`/`SceneArena` round-trip/validation, seeded unmanaged reducer
    invariants.
  - *Saturation + stalled worker* (`wm_workspace_switch_under_in_flight_saturation_is_atomic_and_converges`):
    80 pipelined visible commits with `recv_pause`-stalled worker -> 64 accepted
    (`in_flight=64`, `pending_callbacks=64`), 16 atomically rejected; swap
    (`Alt+Shift+h`), `Alt+3`, `Alt+2` all rejected/coalesced
    (`deferred_delta=3`, `coalesced_delta=2`, `wm_tx_pending=1`) with accepted
    WM state, input focus, pointer space, configure counts and output sequence
    unchanged while stalled. After `release-fault`: exactly 65 new frames
    (`final_seq_delta=65`: 64 queued ws1 scenes + one final ws2 scene), sampled
    frames all pure ws1 or ws2 exact solid oracles (no mixed frame), final exact
    ws2 oracle and layout/configures/focus, all callbacks/releases legal.
    Receipts: copy `frames_observed=40 fd_peak_delta=63 fd_final_delta=0
    rss_peak_delta_kib=524`; arena `frames_observed=17 fd_peak_delta=0
    fd_final_delta=0 rss_peak_delta_kib=5532`.
  - *Repeated switching during restoration*
    (`wm_repeated_switching_during_restoration_coalesces_to_one_atomic_frame`):
    `restore_pause` paused Hello; 7 switches (including empty ws3) coalesced
    (`scene_pending=1`, `pending_wm=0`, `scene_coalesced≥6`, generation +7);
    release produced one final scene frame (`final seq = restored_seq + 1`),
    exact ws2 oracle, `scene_generation == scene_acked_generation`, focus D,
    no mixed frames, no stale/duplicate/rejected commits, hidden ws1 restored
    byte-exact afterward, FD/RSS bounds.
  - *Disconnect during transition*
    (`wm_disconnect_during_restoration_transition_retires_legally_and_converges`):
    switch to ws2 accepted into pending scene during paused restoration; drop ws2
    C -> pending coalesced, generation +2, D full-tile configure 320×240; drop
    hidden ws1 A -> no generation change; hidden B commit during restore ->
    callback/release completes with no generation change or frame; release
    produced one final frame (`final seq = restored_seq + 1`) showing exact full
    D, active connections 2/accepted unchanged, legal retirement, hidden ws1 B
    restored afterward, FD/RSS bounds.
  - *Hidden sustained animation*
    (`wm_hidden_sustained_animation_does_not_present_or_drive_worker`): 120
    hidden frames then overwrite released backing; zero output frames
    (`presents=0`), zero IPC delta, `scene_generation`/`presented_seq`/worker PID
    unchanged, `hidden_commits` +120, snapshot count/live bytes non-growing,
    callbacks/releases legal; switch shows the last retained hidden snapshot
    (not overwritten backing); 10 visible frames each published a new frame
    (generation +1 per visible frame) with interleaved hidden commits causing no
    frame/generation change. Measured debug-lab (receipt
    `shell-1798237477`): copy `cpu_ticks=1 fd=15→15 rss=5356→5384 KiB`; arena
    `cpu_ticks=1 fd=14→14 rss=5700→5800 KiB` (saturated test receipt
    `shell-1798237488`).
  - *Configure/ack (`tests/app_protocol.rs`, 4 new raw non-auto-acking tests):*
    unconfigured initial buffer commit -> `xdg_surface` error 3 and authority
    healthy for other clients; ack-then-commit accepted, later pending configure
    commit accepted, duplicate ack -> error 4; never-sent and zero ack -> error 4;
    three configures allow acking older pending s2 then latest s3 and stale s2 ->
    error 4; destroy toplevel/xdg_surface/wl_surface before ack leaves no error
    and a fresh role surface on the same connection completes normally. Existing
    unmodified `foot` app-court/wm-court pass unchanged.
- **Commands, fresh results and artifacts:**

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run doctor` | **PASS** | 4 GiB/0 swap/2 CPU/256 PID, image id matches lock, rustc 1.100.1, Omarchy lock, no Python, foot banner + DejaVu monospace, isolation PASS. | `doctor-1798237378` |
| `./lab/run fmt-fix`, `./lab/run fmt` | **PASS** | Formatting applied/checked. | `fmt-fix-1798237486`, `fmt-1798237486` |
| `./lab/run clippy` | **PASS** | `--all-targets -- -D warnings`. | `clippy-1798237487` |
| `./lab/run test` | **PASS** | **134 passed + 5 ignored**: 63 lib, 7 `app_protocol`, 8 `authority_boundary`, 8 bench, 1 faults, 8 hostile, 7 input, 21 integration, 4 journal, 7 `wm`; ignored 2 `app_terminal`, 1 `faults_extended`, 2 `wm_court`; 22 s, peak 60,006,400 B, `oom_kill=0`. | `test-1798237492` |
| `./lab/run faults` | **PASS** | **101/101 copy** and **101/101 arena**; copy FD 12/12 RSS 4988→4988 KiB; arena FD 12/12 RSS 5084→5084 KiB; seed `0x50696b6573210001`. | `faults-1798237417` |
| authority boundary (`cargo test --test authority_boundary`) | **PASS** | **8/8** (no renderer/DRM tokens in production authority/core). | `shell-1798237419` |
| `./lab/run app-court` | **PASS** | M1.1 2/2 foot 1.29.0-2: proofs `abc`,`d`,`A`; idle recover 2403 µs, active detect/recover 4985/27301 µs; FD 12/12, RSS delta 0 KiB; clean teardown. | `app-court-1798237422` |
| `./lab/run wm-court` | **PASS** | M1.2 2/2 real foot: tiling/configures/focus proofs `ab`/`cd`, exact oracles, idle/active recovery proofs `ef`/`g`, connection IDs `1,2,3`/PIDs/focus unchanged; idle recover 2398 µs, active detect/recover 4262/27232 µs; FD 15→18, RSS 5540→5868 KiB (+328); elapsed 316/222 ms. | `wm-court-1798237423` |
| `./lab/run seam` | **PASS** | Accelerated-seam clippy, probe 1/1, authority boundary 8/8. | `seam-1798237426` |
| `./lab/run gl-seam` | **PASS** | GL clippy, `gles_worker` 1/1, `egl_probe` 1/1, boundary 8/8, release `accelerated_gl` 5/5 (software llvmpipe, nested contract only). | `gl-seam-1798237432` |
| `./lab/run bench` | **PASS** (informational) | Release 8/8; direct 16.46, monolithic 34.32, split copy 54.98, mapped 71.51, arena 42.67 µs/frame; arena ratio 1.24× / overhead 24.3% (budget check FAIL informational); no new performance claim. | `bench-1798237460` |
| `./lab/run faults-extended --shard 0 --shards 100 --max-seconds 120 --debug` | **PASS** | Bounded shard smoke (not full 100k): **1000/1000** across all 7 courts (static 200, continuous 200, multi 200, retired 100, backpressure 100, output 100, mixed 100), wall 9758 ms, peak 30,199,808 B. | `faults-extended-1798237519` |
| `./lab/run drm-session-court` | **PASS** | Guest synthetic VKMS/writeback-oracle session court 16 cycles, seed 20261225, scope `not-physical-GPU not-R2 not-R3`; guest wall 11 s. Run because shared authority/IPC/recovery code changed. | `drm-session-court-1798237543` |

- **What this record proves:** within the headless software 320×240 lab, WM
  layout/visibility/workspace/focus/commit/remove changes are admitted and
  applied atomically as one scene generation/transaction/worker full-scene
  composition; admission backpressure defers the whole target into one bounded
  coalesced pending state and retries without partial WM/input/configure
  advance; repeated switching during restoration and disconnects coalesce and
  retire legally; no intermediate mixed-workspace frame is composed and exact
  final/retained solid oracles match for copy and arena transports. Hidden-only
  animation produces no frames, IPC, scene-generation or input/configure work
  and bounded bookkeeping/snapshots. The xdg-shell subset rejects unconfigured
  buffer commits and invalid/stale acks with normative codes while accepting
  valid ack-then-commit, older-pending then latest ack sequences and
  destroy-before-ack cleanup; real unmodified foot courts remain green.
- **What this record does not prove / non-claims:** no production WM/Hyprland
  emulation, no floating/gaps/configurable bindings/layer-shell/lock/seat/login,
  no physical GPU/DRM/input, software headless only, foot only real app,
  synthetic input only. Configure/ack covers the single-toplevel subset only
  (no popups/subsurfaces/CSD/resize states; no full unmap/re-initial-configure
  cycle beyond existing surface removal). WM client commits that cannot be
  admitted are rejected atomically rather than deferred; `Scene` copy transport
  transiently carries one fd per visible layer per in-flight scene (bounded,
  released on convergence), arena stays zero-fd. Hidden commits still copy the
  client snapshot into retained authority storage. Saturating fixed-backend
  timings and CPU ticks are warm debug-lab observations, not performance claims.
- **NOT RUN:** full `./lab/run faults-extended` 100,000-recovery campaign (a
  bounded 1000/1000 shard smoke covers the changed authority recovery/scene
  path; the full campaign is heavyweight and locally invoked); remaining guest
  DRM courts (`drm-court`, `drm-smithay-seam`, `drm-wb-crash`, `drm-image`) —
  guest DRM worker/writeback/Smithay modules were not otherwise changed and
  `drm-session-court` covers the shared production authority/IPC guest path
  (synthetic VKMS only; not physical GPU/R2/R3).

## Record: working tree (D43: guest-only source-framebuffer keeper validated under arbitrary worker termination during pending VKMS writeback)

- **Scope and design:** guest-test-only validation of the D39 source-framebuffer
  keeper workaround under feature `drm-session-court`; no production
  authority/core/IPC/worker-path change and no DRM ownership moved into the
  authority. New `src/backend/drm_session_keeper.rs` (compiled only with
  `drm-session-court`) adds internal `pikes drm-session-keeper`: one bounded
  keeper process per keeper-mode run opens VKMS `card0`, drops any implicit
  master (never `SET_MASTER`), owns a fixed pool of 4 source framebuffers
  (`dma_heap/system` PRIME-imported to GEM handles + `ADDFB2` on its own DRM
  fd) for the whole run, and serves duplicated dma-buf descriptors over a
  private guest `SOCK_SEQPACKET` socket. The replaceable guest worker maps the
  descriptors, composes committed snapshot pixels into the shared keeper pages
  (`DMA_BUF_SYNC_WRITE`), and submits keeper framebuffer ids in its atomic
  commits; it never RMFBs/destroys keeper source framebuffers. It still owns
  its DRM master and its own writeback target framebuffer. Slot pairs rotate by
  epoch parity (2 of 4 slots per epoch). Keeper ownership is lifetime-only: it
  owns no authority state, client connection, IPC, input, scene decision or
  pixel content. **Honest limits:** guest synthetic VKMS workaround only, not a
  production architecture or kernel fix; no read-only dma-buf fd exists, so a
  worker can write shared source pages (not an adversarial isolation boundary);
  the default court still avoids the writeback-pending window by scheduled
  scanout-phase kills and makes no arbitrary-crash-recovery claim.
- **Integrated court extension (`drm-session-court --keeper-pending`):**
  staged `keeper_pending=1`, mutually exclusive with `--fault-matrix`, default
  seed/count unchanged. The coordinator starts the keeper, passes its socket to
  the authority (inherited by spawned workers), and rotates deterministic
  seeded cycles over capture-phase kill boundaries `capture_submit`,
  `capture_after_flip` and `capture_at_vblank`; each boundary receipt records
  `wb_fence=pending|signaled` (0 ms poll at the boundary). Kills the real
  presentation worker while the writeback capture job is pending, then requires
  replacement-worker master acquisition, exact restored A and distinct B over
  the unchanged original client connection (no reconnect), legal callbacks/
  releases, exact stale/duplicate counters (first-three-cycle completion
  faults `before_completion_duplicate`, `before_completion_stale_epoch`,
  `before_completion_stale_seq` are armed and released via ctl on replacement
  restores: `stale_rejected=1 duplicates_ignored=2 fault_released=3`), keeper
  liveness/handshake count
  equal to started epochs, clean keeper teardown (`code:0`, process gone), no
  new kernel oops/panic/WARN/DIED taint (bounded guest syslog + taint
  delta), and bounded FD/RSS. Keeper-mode worker evidence uses
  `source_fb_owner=keeper`/`keeper_fb_retained=yes` with `retired_fb=0
  getfb2_after_rmfb=na live_fbs=5` (no ENOENT retirement claim for keeper-owned
  source FBs); default mode evidence/validation is unchanged.

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run doctor` | **PASS** | 4 GiB/0 swap/2 CPU/256 PID, image id/pins, rustc 1.100.1, no Python, QEMU 11.1.4, no `/dev/kvm`, isolation. | `doctor-1798238778` |
| `./lab/run fmt-fix`, `./lab/run fmt` | **PASS** | Formatting applied/checked. | `fmt-fix-1798238535`, `fmt-1798238536` |
| `./lab/run clippy` | **PASS** | Default `--all-targets -- -D warnings`. | `clippy-1798238536` |
| feature + combined clippy and lib tests (`cargo clippy --features drm-session-court`; combined `drm-session-court,drm-smithay-seam,accelerated-gl`; `cargo test --lib --features drm-session-court`) | **PASS** | Both clippy commands exit 0; feature lib tests **73 passed** (includes 2 new court keeper-mode parse/evidence tests and updated wb-crash parse test). | `shell-1798238570` |
| `./lab/run test` | **PASS** | **134 passed + 5 ignored** (63 lib, 7 `app_protocol`, 8 `authority_boundary`, 8 bench, 1 faults, 8 hostile, 7 input, 21 integration, 4 journal, 7 `wm`; ignored 2 `app_terminal`, 1 `faults_extended`, 2 `wm_court`); 21 s. | `test-1798238615` |
| `./lab/run faults` | **PASS** | **101/101 copy** and **101/101 arena**. | `faults-1798238744` |
| authority boundary (`cargo test --test authority_boundary`) | **PASS** | **8/8** (new keeper module allowlisted as guest backend module; no production authority/core DRM tokens). | `shell-1798238744` |
| `./lab/run drm-court` | **PASS** | Unchanged guest probe+court `ok=105 unsupported=4 failed=0`. | `drm-court-1798238748` |
| `./lab/run drm-smithay-seam` | **PASS** | Unchanged seam `ok=48 unsupported=2 failed=0`, `result=PASS`. | `drm-smithay-seam-1798238768` |
| `./lab/run app-court` | **PASS** | M1.1 foot 2/2. | `app-court-1798238746` |
| `./lab/run wm-court` | **PASS** | M1.2 foot 2/2. | `wm-court-1798238747` |
| `./lab/run drm-session-court` | **PASS** | Default unchanged: seed `20261225`, 16 recoveries, 39 verified frames, boundaries `after_flip:3,handoff:3,idle:4,retiring:3,submit:3`, `present_attempts_gt1=0`, FD growth 0 (warmup 12→12), RSS +172 KiB, accepted_total=2, journal 75 lines, guest wall 11 s, serial 53,015 B. | `drm-session-court-1798238581` |
| `./lab/run drm-session-court --fault-matrix` | **PASS** | 13/13 cases, same counters (`before_commit_retries=5 after_commit_uncertain=8 before_commit_exhausted=1 retire_rejected=2 fatal_epochs=11 authority_replacements=11 quarantined_no_reuse=8 reused_pending=0 fake_retirement_evidence=0 oracle=exact...`), FD growth 0, RSS +128 KiB, guest wall 17 s. | `drm-session-court-1798238596` |
| `./lab/run drm-session-court --keeper-pending --seed 20261225` | **PASS** | 16/16 recoveries, 32 verified frames (restored A 16, B 16), hits `capture_submit:5,capture_after_flip:5,capture_at_vblank:6` = 16/16 confirmed `wb_fence=pending`; keeper alive/clean teardown `code:0`, pool `[56,57,58,59]`, handshakes 18 = started epochs 18; replacement master acquired, oracle exact; completion faults 3/3 `stale_rejected=1 duplicates_ignored=2`; FD growth 0, RSS +180 KiB; kernel `tainted 0→0 fault_markers 0→0 warnings 0→0 vkms_composer_worker_new=0 kernel_panic_new=0`; guest wall 11 s, serial 61,434 B. | `drm-session-court-1798238537` |
| `./lab/run drm-session-court --keeper-pending --seed 20261226` | **PASS** | Same invariants; hits `capture_submit:6,capture_after_flip:5,capture_at_vblank:5` = 16/16 pending; handshakes 18 = epochs 18; completion faults 3/3 `stale_rejected=1 duplicates_ignored=2`; FD growth 0, RSS +180 KiB; kernel clean; guest wall 11 s, serial 61,416 B. | `drm-session-court-1798238554` |
| `./lab/run drm-wb-crash` | **PASS** | **18/18** fixed cases (one fresh TCG guest each): 0 oops/vkms_composer_worker/kernel_panic, 0 probe unresponsive, 18 scanout ok, **9 writeback ok/exact / 9 wedged**; 17 pending-confirmed kills; `keeper_expected_healthy_cases=4 keeper_healthy_cases=4`; old 13 case ids unchanged (still 5 healthy/8 wedged); guest total wall 98 s, serial 80,720 B. | `drm-wb-crash-1798238642` |

- **Writeback-crash case outcomes (fresh guests):**
  - Old baseline 13 unchanged: `control_scanout_sigkill`, `capture_at_vblank_sigkill`,
    `capture_drain_wb_close`, `keeper_owns_source_fb_sigkill`,
    `keeper_owns_both_sigkill` writeback healthy/exact; the other 8 wedge
    (`wb_fence=no` after 1501 ms x2, scanout ok), no oops.
  - New keeper-source pure-termination cases (asserted healthy, all PASS):
    `keeper_source_after_flip_sigkill` (after flip, pending confirmed),
    `keeper_source_at_vblank_sigkill` (after vblank, pending confirmed),
    `keeper_source_pending_job_sigkill` (`pending_job` point, pending
    confirmed), `keeper_source_close_fd` (immediate explicit close, pending
    confirmed): all scanout ok, replacement probe writeback ok and **exact
    checked=307200**, `keeper_exit=code:0`, no oops/WARN/taint.
  - Honest boundary case (observation only):
    `keeper_source_disable_wb_sigkill` (after flip, explicit blocking commit
    disabling the writeback connector, then SIGKILL) still **wedges** writeback
    (`writeback_ok=no writeback_exact=no recovered_later=no`, scanout ok, no
    oops). An explicit writeback-connector-disable commit replaces the VKMS
    composer state while the job is pending, so keeper source-fb ownership does
    not cover that separate state-replacement path; documented, not hidden or
    asserted healthy.
- **TCG timings (label=guest_qemu_tcg_not_native, not native):**
  - `drm-wb-crash-1798238642`: 18 fresh guests, total wall 98 s, build 0 s
    (cached), per-case 3–8 s (healthy/keeper cases 3–4 s; wedged cases 6–8 s
    due to two 1501 ms writeback-fence waits); serial total 80,720 B; kernel
    7.3.9-arch1-1, binary `76ae8f07...`.
  - `drm-session-court-1798238537` (seed 20261225 keeper-pending): guest wall
    11 s, kill_to_restored_verified_ms n=16 min 157 avg 175 max 204,
    b_commit_to_verified_ms n=16 min 74 avg 83 max 91, authority_detect_us
    n=16 min 30,510 avg 59,002 max 86,209, authority_recover_us n=16 min 85,318
    avg 100,540 max 124,010, cycle_ms n=16 min 355 avg 403 max 490.
  - `drm-session-court-1798238554` (seed 20261226 keeper-pending): guest wall
    11 s, kill_to_restored_verified_ms n=16 min 167 avg 175 max 207,
    b_commit_to_verified_ms n=16 min 77 avg 84 max 94, authority_detect_us
    n=16 min 34,742 avg 55,424 max 80,787, authority_recover_us n=16 min 92,148
    avg 100,693 max 126,516, cycle_ms n=16 min 377 avg 401 max 452.
  - Default court `drm-session-court-1798238581`: guest wall 11 s,
    kill_to_restored_verified_ms n=16 min 161 avg 184 max 239;
    fault-matrix `drm-session-court-1798238596`: guest wall 17 s, total
    13,010 ms for 13 cases. All guest timings are QEMU TCG only and not native
    performance.
- **What this record proves / non-claims:** in the synthetic VKMS guest, a
  separate guest-only keeper owning the source framebuffer pool keeps VKMS
  writeback healthy and exact under pure arbitrary worker SIGKILL/close while
  a writeback capture job is pending at immediate/after-flip/pending-job/vblank
  points; the real Wayland client, persistent authority, replacement worker
  and independent writeback oracle preserve connection identity and present
  restored A then B exactly, with no guest kernel oops/WARN/panic/taint, clean
  keeper lifecycle and bounded FD/RSS. This is **not** a kernel fix (the VKMS
  lifecycle limitation remains unfixed upstream; candidate fix still NOT RUN),
  not a production architecture or production DRM/authority ownership, not
  physical GPU/R2/R3, not seat/logind/VT/lock/device-loss evidence, not an
  adversarial isolation boundary (writable dma-buf mapping), and not recovery
  for an explicit writeback-connector-disable commit while pending (observed
  wedge above). The normal court avoids the window by design and does not
  claim arbitrary-crash recovery.
- **NOT RUN:** full `./lab/run faults-extended` 100,000-recovery campaign
  (production recovery state machines unchanged; changes are feature-gated
  guest fixtures, lab scripts and docs); kernel patch/build/load verification
  (no kernel source/build tree fits the bounded 4 GiB/2 CPU immutable-guest
  lab; pins unchanged); physical/seat/lock/R2/R3. One accidental parallel
  invocation of two lab runs raced the shared `/lab/run/runtime` staging and
  produced one discarded `missing_binary` harness failure; every artifact
  quoted above is from a serialized run.

## Record: working tree after `77c2b05` (D44: 100,000-recovery extended court on WM-enabled transactional paths)

- **Scope:** extended `tests/faults_extended.rs` with a second independent
  **100,000-recovery WM-enabled suite** (`--suite wm` / `PIKES_COURT_SUITE=wm`)
  alongside the unchanged headless default (`--suite headless`, legacy receipt
  name) and `--suite all`; updated `lab/run faults-extended`,
  `lab/manifest.env` and docs. Seven WM courts parallel the headless
  distribution: `wm_static_tiled` 20,000 (arena, two tiled windows, persistent
  alive replacement), `wm_continuous_switch` 20,000 (copy, continuous visible
  updates + workspace switch during `restore_pause` coalesced to one pending
  scene), `wm_multi_tiled` 20,000 (copy, four clients/two workspaces, visible
  updates, focus/swap, hidden-workspace commits), `wm_retired_arena_hidden`
  10,000 (arena 6×77,824 B, retired-worker stale-exit resume/quarantine/reuse +
  hidden retained snapshot shown on switch-back after overwritten released
  backing), `wm_transaction_backpressure` 10,000 (arena, 66 pipelined visible
  commits over 64 in-flight/64 pending-callback budget with atomic rejections,
  coalesced pending swap/switch/focus, kill with pending windows, convergence),
  `wm_output_fault_switch` 10,000 (copy, workspace transaction + output
  create/invalidate/publish refusal/retry), and `wm_mixed_adversarial` 10,000
  (copy/arena sessions, nine seeded scenarios covering hidden animation,
  switches during restore, repeated restoring switches, focus/swap kill,
  visible third-window destroy/disconnect during restore, raw
  `unconfigured_buffer`/`invalid_serial` configure/ack cases, and kill during
  restoration pending scene). Every recovery checks exact solid tiled scene
  oracle, intended==presented layout/focus/keyboard-focus/configures/input
  routing, no mixed/unexpected presented `(epoch, seq)` frame, legal once
  callbacks/releases, no baseline connection loss, bounded arena/snapshots/
  reader epochs/FD/RSS and stale/duplicate counters.
- **Production bug found and fixed:** the campaign exposed that the coalesced
  `pending_wm` candidate carried stale transient `consumed_keys`: accepting it
  (including a net-no-op target under saturation) could drop a held shortcut's
  consumed release and resurrect released keys, leaking a release to the
  focused client. Added `Wm::copy_consumed_from` and call it from live accepted
  state before candidate apply/accept in `wm_try_apply`/`wm_drop_window`;
  regressions are the pure `core::wm` unit test and
  `tests/wm.rs::wm_pending_transaction_acceptance_preserves_live_consumed_shortcut_releases`.
  No recovery/transaction/hidden/configure/ownership invariant was weakened.
- **Commands and results (all bounded lab, release unless noted, serialized):**

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run doctor` | **PASS** | 4 GiB/0 swap/2 CPU/256 PID, isolation/pins/rustc/Omarchy PASS. | `doctor-1798239540` |
| `./lab/run fmt` / `fmt-fix`, `clippy` | **PASS** | Formatting check/fix and `--all-targets -D warnings` exit 0. | `fmt-1798240017`, `clippy-1798240017` |
| `./lab/run test` | **PASS** | **136 passed + 5 ignored**: 64 lib, 7 app_protocol, 8 authority_boundary, 8 bench, 1 faults, 8 hostile, 7 input, 21 integration, 4 journal, 8 wm; ignored 2 app_terminal, 1 faults_extended, 2 wm_court; 26 s, peak 563,204,096 B, `oom_kill=0`. | `test-1798240021` |
| `./lab/run faults` | **PASS** | **101/101 copy** and **101/101 arena**; copy FD 12/12 RSS 5752→5756 KiB (+4), arena FD 12/12 RSS 5924→5924 KiB; seed `0x50696b6573210001`. | `faults-1798240051` |
| `./lab/run wm-court` | **PASS** | 2/2 real-foot M1.2 courts: tiling/focus/workspaces/pointer + worker-kill state preservation, proofs `ab`/`cd`, `ef`/`g`, FD 15→18, RSS 6072→6400 KiB. | `wm-court-1798240052` |
| `./lab/run app-court` | **PASS** | 2/2 M1.1 real-foot courts (idle/active kill-before-restore-ack), terminal/connection/focus/pixels preserved. | `app-court-1798240740` |
| `./lab/run seam` | **PASS** | feature clippy, accelerated probe 1/1, authority boundary 8/8. | `seam-1798240741` |
| `./lab/run gl-seam` | **PASS** | feature clippy, GL/EGL lib tests, boundary 8/8, release `accelerated_gl` 5/5 incl. 101-recovery GL court (llvmpipe, no hardware). | `gl-seam-1798240750` |
| `./lab/run faults-extended --shard 0 --shards 100 --max-seconds 180 --timeout 360 --debug` | **PASS** | Headless compatibility smoke: **1000/1000** across 7 courts (static 200, continuous 200, multi 200, retired 100, backpressure 100, output 100, mixed 100), wall 9460 ms, peak 30,380,032 B; legacy receipt name. | `faults-extended-1798240727` |
| `./lab/run faults-extended --suite wm --shard 0 --shards 4 --timeout 2400` | **PASS** | 25,000/25,000; test wall 156,165 ms; container 166 s; peak 331,780,096 B (includes release compile), pids.peak=32, `oom_kill=0`, `timed_out=no`. | `faults-extended-1798240057` |
| `./lab/run faults-extended --suite wm --shard 1 --shards 4 --timeout 2400` | **PASS** | 25,000/25,000; test wall 156,706 ms; container 157 s; peak 83,902,464 B, pids.peak=9, `oom_kill=0`. | `faults-extended-1798240230` |
| `./lab/run faults-extended --suite wm --shard 2 --shards 4 --timeout 2400` | **PASS** | 25,000/25,000; test wall 156,566 ms; container 156 s; peak 84,656,128 B, pids.peak=9, `oom_kill=0`. | `faults-extended-1798240390` |
| `./lab/run faults-extended --suite wm --shard 3 --shards 4 --timeout 2400` | **PASS** | 25,000/25,000; test wall 156,556 ms; container 157 s; peak 84,553,728 B, pids.peak=9, `oom_kill=0`. | `faults-extended-1798240549` |

- **WM campaign totals:** **100,000/100,000** recoveries, **32 sessions**
  (4 each for six courts + 8 for mixed), test wall **625,993 ms**
  (10m26.0s) = 156,165 + 156,706 + 156,566 + 156,556 ms; container walls
  166/157/156/157 s; 0 timeouts/OOM; receipts
  `faults-extended-wm-shard-0-of-4.json` … `-3-of-4.json`. All expected ==
  observed status deltas matched across all courts: `workers_spawned` **121,106**,
  `restarts` **131,106**, `spawn_refusals` **10,000**, `output_failures`
  **10,000**, `rejected_commits` **20,000** (2 per backpressure iteration),
  `stale_rejected` **10,000**, `duplicates_ignored` **0**, `accepted_connections`
  **4,525** (baseline + temp/raw test clients; no unexpected reconnection),
  `commits` **755,699**, `callbacks`/`releases` **775,699**, `pixel_checks`
  **285,681**, `buffer_overwrites` **115,695**.

| WM court | Recoveries | Sessions | Wall (ms) | Commits | Hidden commits | WM tx accepted / deferred / coalesced (observed) | Key WM hit counters |
|---|---:|---:|---:|---:|---:|---:|---|
| `wm_static_tiled` (arena) | 20,000 | 4 | 13,160 | 8 | 0 | 8 / 0 / 0 | configure 40,016; layout 20,004; frame checks 20,004; FD 14/14; RSS span 4 KiB |
| `wm_continuous_switch` (copy) | 20,000 | 4 | 41,216 | 20,008 | 0 | 40,016 / 0 / 0 | switches 20,000; configure 20,004; frames 60,004; FD 15/15; RSS span 784 KiB |
| `wm_multi_tiled` (copy) | 20,000 | 4 | 23,898 | 40,016 | 20,000 | 60,024 / 0 / 0 | focus 10,023; swap 9,977; hidden isolated 20,000; configure 60,062; frames 49,981; FD 21/21; RSS span 1,732 KiB |
| `wm_retired_arena_hidden` (arena 6-slot) | 10,000 | 4 | 150,472 | 40,008 | 20,000 | 60,016 / 0 / 0 | switches 20,008; hidden isolated 20,000; stale 10,000; quarantine/direct reclaims 20,000/20,000; reuses 39,988; retiring max 2; frames 60,004; FD 14/14 |
| `wm_transaction_backpressure` (arena) | 10,000 | 4 | 90,114 | 640,016 | 0 | 660,024 / 30,000 / 20,000 | pending-window kills 10,000; focus 10,000; swap 10,000; rejected 20,000; reuses 659,740; frames 30,004; FD 18/18; RSS span 32 KiB |
| `wm_output_fault_switch` (copy) | 10,000 | 4 | 262,572 | 10,008 | 0 | 20,016 / 0 / 0 | switches 10,008; refusals 10,000; output failures 10,000; restarts 20,000; configure 10,004; frames 30,004; FD 15/15 |
| `wm_mixed_adversarial` (copy/arena) | 10,000 | 8 | 44,548 | 5,635 | 2,204 | 26,828 / 0 / 0 (+coalesced scenes 4,480) | switches 13,354; focus 1,134; swap 1,134; pending kills 1,106; hidden isolated 2,204; configure 27,960; invalid configure/ack 2,164; frames 25,680; reuses 2,754; FD 16–18; RSS span 104 KiB |
| **Total** | **100,000** | **32** | **625,980** | **755,699** | **42,204** | **866,932 / 30,000 / 20,000** | 83,386 switches; 21,157 focus; 21,111 swap; 11,106 pending kills; 42,204 hidden/isolated; 218,058 configure checks; 2,164 invalid configure/ack; 275,681 frame checks; 4,480 coalesced scenes |

- **Invariants and resource trends (maxima across shards):** all baseline
  connection IDs unchanged; zero unexpected reconnections; callbacks/releases
  exactly once and legal; stale/duplicate/rejected counts matched expectations
  exactly; zero mixed-workspace/unexpected presented frames (every observed
  new `(epoch, seq)` checked against the intended solid scene); hidden-only
  commits never bumped generation, sent IPC, presented/woke the worker or
  advanced configures; deferred transactions stayed one bounded coalesced
  target and converged. FD maxima per court 14/15/18/21 (4-client multi),
  constant per court across shards; max authority RSS 10,928 KiB
  (backpressure), max post-warmup span/growth 1,732 KiB (multi; headless bound
  8,192/4,096 KiB), 0 OOM/OOM-kill; `snapshots_max` 2 static/cont/retired/
  output, 4 multi/backpressure, 3 mixed; `reader_epoch_entries` bounded (max 4
  retired, 2 backpressure, 3 mixed); `outbound_peak_max` 0; `arena_retiring_max`
  2 (retired court; 1 at backpressure saturation).
- **Latencies (component-wise worst across shards; µs detect/recover, ms kill→verified):**

| Court | detect p50 / p99 / max | recover p50 / p99 / max | kill→verified p50 / p99 / max |
|---|---:|---:|---:|
| Static tiled | 0 / 0 / 0 | 406–410 / 536 / 857 | 0 / 0 / 1 |
| Continuous switch | 0 / 0 / 0 | 1,524–1,525 / 1,668 / 2,610 | 1 / 1 / 2 |
| Multi tiled | 0 / 0 / 0 | 459–462 / 573 / 1,207 | 0 / 0 / 1 |
| Retired arena hidden | 12,051 / 12,061 / 12,157 | 452–458 / 614 / 881 | 14 / 15 / 15 |
| Transaction backpressure | 6,222 / 6,804 / 7,363 | 483–491 / 623 / 1,097 | 0 / 1 / 1 |
| Output fault switch | 0 / 0 / 0 | 25,552–25,571 / 25,817 / 26,063 | 25 / 26 / 26 |
| Mixed adversarial | 0 / 886 / 1,071 | 1,508–1,516 / 25,756 / 25,942 | 1 / 27 / 27 |

  Timings are warm release-lab observations, not performance SLOs. The output
  court includes the existing 25 ms second-attempt output backoff; retired and
  mixed include the 12 ms/restore-pause stall windows.
- **Comparison with prior headless 100k records (`667438e`/`d56f290`/`cfac67b`):**
  prior headless totals: 113,793 spawns, 123,793 restarts, 10,000 refusals,
  10,000 output failures, 10,000 rejected, 10,734 stale, 1,602 duplicates,
  1,580 accepted connections, 263,891 pixel checks, 770,028 commits observed,
  780,028 callbacks/releases, 89,251 overwrites, FD max 15, RSS max 8,208 KiB,
  max span 32 KiB, reader epochs 65, snapshots 64; WM suite: 121,106 spawns,
  131,106 restarts, same refusals/output failures, 20,000 rejected (2/iter
  backpressure), 10,000 stale (retired only), 0 duplicates (WM mixed injects no
  duplicate completion), 4,525 accepted connections (temp/raw clients), 285,681
  pixel checks, 755,699 commits, 775,699 callbacks/releases, 115,695 overwrites,
  FD max 21, RSS max 10,928 KiB, span 1,732 KiB, reader max 4, snapshots 4.
  Differences follow directly from the WM court structures; all invariants
  expected==observed matched.
- **What this record proves:** on the current tree, the complete bounded
  100,000-recovery extended court passes on the WM-enabled transactional paths
  across all seven WM courts and four deterministic shards: atomic tiled scene
  transactions, workspace/focus/swap/input/configures consistency, hidden
  commit isolation and retained snapshots, retired-worker arena quarantine/
  reuse, admission saturation with bounded coalesced deferral and convergence,
  worker failure/output refusal recovery, raw configure/ack invalid cases, and
  bounded FD/RSS. The consumed-key pending-candidate bug found by the campaign
  is fixed at root cause with a minimal regression. Existing headless courts,
  default suite, faults, WM real-foot court, app court and seam/gl-seam remain
  green.
- **What this record does not prove / non-claims:** headless software-worker
  SHM/arena only; no GPU/DRM/EGL/accelerated path, physical presentation/
  scanout, seat/logind/login/lock, physical input, multi-output/hotplug,
  popups/subsurfaces/CSD, broad app compatibility, or broad Hyprland/Quickshell
  compatibility. The 100k WM suite uses deterministic solid SHM clients (not
  foot); exact pixels are solid-scene oracles, and raw configure/ack cases
  cover the single-toplevel subset. `--suite all` (200k) is wired but **NOT
  RUN** as a campaign; guest DRM courts (`drm-court`, `drm-smithay-seam`,
  `drm-session-court`, `drm-wb-crash`, `drm-image`) were **NOT RUN** in this
  batch (feature-gated/guest artifacts untouched); no performance claim is made.

## Record: working tree after `6682ef4` (D45: unmap/destroy separation, explicit scene stacking order, unchanged-layer reuse and damage recomposition)

- **Scope:** `src/session/mod.rs` (unmap vs destroy lifecycle, reset per-mapping
  configure state, explicit order in `Hello`/`Present`/Scene metadata, worker
  stats status fields), `src/session/wayland.rs` (no protocol surface change;
  xdg-shell req/resp path unchanged), `src/core/mod.rs`
  (`visible_layers_ordered`/`visible_stack_index`, ordered Hello, unit tests),
  `src/ipc.rs` (IPC version 4: `LayerMeta.snapshot` + `stack`, record lengths
  64/80, Present payloads 40/56, `Presented` 16-byte stats payload),
  `src/backend/worker.rs` (ordered `Vec` layers, unchanged snapshot reuse,
  damage-limited Scene/Present recompose, full fallback on order/membership
  change, skip identical/occluded, stats), `src/backend/gles_worker.rs`
  (ordered layers/stack placement, reuse/skip stats), `src/backend/software.rs`
  (tests-only scalar oracle exposed to worker tests, explicit-order test),
  `src/backend/drm_session_worker.rs` (ordered layer Vec compile/order update),
  `tests/common/mod.rs` (`unmap`/`remap_initial` helpers), `tests/wm.rs`,
  `tests/app_protocol.rs`, `tests/integration.rs`, plus focused docs (§2/§5/§7/
  §10/§21, D45). No new crates; `Cargo.lock` unchanged.
- **Lifecycle semantics implemented:** null-buffer commit on a mapped
  xdg_toplevel unmaps (scene/WM removal, re-tile/focus fallback with leave/
  enter, snapshot release under existing reference rules, configure-state reset)
  while preserving wl_surface/xdg_surface/xdg_toplevel identity, role,
  `xdg_records`, connection, generation entry and serial + consumed-ack
  watermark. Remap requires a new bufferless initial commit + fresh configure
  serial + `ack_configure` before attaching a buffer (buffer-before-ack raises
  `xdg_surface.unconfigured_buffer` code 3; old/consumed ack remains
  `invalid_serial` code 4). Destroy (`xdg_toplevel`/`xdg_surface`/`wl_surface`
  destroy or disconnect) retires identity/records/generations and releases
  resources; roleless/cursor null-buffer keeps `wl_surface` identity. WM mode
  uses the D42 atomic `WmTransaction` deferral path for deferred unmap/remap.
- **Ordering/reuse implementation:** IPC v4 layer vectors are explicit
  bottom→top authority order with `LayerMeta.stack` == vector index (validated
  both directions) and Present stack index placement; worker/GL/guest workers
  store ordered vectors and iterate them for composition/occlusion/damage.
  Unmanaged order stays deterministic ascending `SurfaceKey`; WM order is
  stable window order (arbitrary/opposite ids possible, changes on swap/move).
  Worker content identity = surface + snapshot id + generation + geometry/tile/
  format; unchanged layers reuse imports (copy/mapped descriptors dropped
  unread; arena reuse also requires matching offset/len and still validates),
  while complete Scene/Hello messages keep authority arena shadow/superseding
  ack/quarantine invariants unchanged. Scene content/geometry change with
  unchanged order/membership recomposes the clipped old/new rect union (opaque
  occlusion skip); order/membership change or Hello full recomposes; identical/
  covered updates skip composition/output publication while still acking.
- **Commands and results (all bounded lab, fresh artifacts, serialized):**

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run doctor` | **PASS** | 4 GiB/0 swap/2 CPU/256 PID, isolation/pins/rustc/Omarchy/foot PASS. | `doctor-1798243054` |
| `./lab/run fmt-fix` / `fmt` / `clippy` | **PASS** | Formatting fixed/checked; `cargo clippy --all-targets -D warnings` exit 0. | `fmt-fix-1798243054`, `fmt-1798243055`, `clippy-1798243055` |
| `./lab/run test` | **PASS** | **149 passed + 5 ignored**: 69 lib, 10 `app_protocol`, 8 `authority_boundary`, 8 bench, 1 faults, 8 hostile, 7 input, 22 integration, 4 journal, 12 wm; ignored 2 `app_terminal`, 1 `faults_extended`, 2 `wm_court`; 28 s, peak 583,512,064 B, `oom_kill=0`. | `test-1798243061` |
| `./lab/run faults` | **PASS** | **101/101 copy** and **101/101 arena**; seed `0x50696b6573210001`, FD 12/12 copy and arena, RSS stable (copy `rss_base=5764`, `rss_max=5768`, delta 4 KiB; arena delta 0 KiB). | `faults-1798243092` |
| `./lab/run wm-court` | **PASS** | 2/2 real-foot M1.2 courts unchanged (proofs `ab`/`cd`, `ef`/`g`; FD 15→18, RSS 6320→6648 KiB). | `wm-court-1798243094` |
| `./lab/run app-court` | **PASS** | 2/2 real unmodified foot 1.29.0-2 courts unchanged (idle/active kill before restore ack, exact pixels, FD 12/12, RSS ≤+4 KiB). | `app-court-1798243095` |
| `./lab/run seam` | **PASS** | `--features accelerated-seam` clippy, probe 1/1, boundary 8/8. | `seam-1798243101` |
| `./lab/run gl-seam` | **PASS** | `--features accelerated-gl` clippy, GL lib test 1/1, EGL probe 1/1, boundary 8/8, release `accelerated_gl` 5/5 incl. 101-recovery GL court (llvmpipe, no hardware). | `gl-seam-1798243107` |
| `./lab/run faults-extended --suite wm --shard 0 --shards 100 --debug` | **PASS** | Bounded changed-path WM smoke: **1000/1000** across 7 courts (static 200, continuous 200, multi 200, retired 100, backpressure 100, output 100, mixed 100), wall 12,133 ms, peak 33,431,552 B, `oom_kill=0`; receipt `faults-extended-wm-shard-0-of-100.json`. | `faults-extended-1798243139` |
| `./lab/run bench` (3 samples) | **PASS 8/8 each (informational split budget FAIL unchanged)** | Release paired samples below. | `bench-1798243154`, `bench-1798243164`, `bench-1798243167` |
| `./lab/run drm-session-court --count 1 --max-seconds 60 --seed 20261225` | **PASS** | Short guest synthetic session court (QEMU TCG, VKMS+virtio-gpu, not physical GPU/R2/R3): 1 recovery, 3 verified frames, oracle exact 640×480, result=PASS; guest wall 5 s, container 8 s. | `drm-session-court-1798243180` |

- **D45 regression matrices (default suite):**
  - *Unmap/remap raw xdg-shell:* `unmap_keeps_xdg_identity_and_remap_requires_initial_configure_ack`
    (initial map X → null-buffer unmap → background + snapshots=0 → bufferless
    remap commit gets serial s2 > s1 → ack s2 → commit Y → Y presented over the
    same connection; destroy after remap and a fresh role surface succeed);
    `remap_buffer_commit_before_new_ack_raises_unconfigured_buffer` (code 3);
    `unmap_preserves_consumed_ack_serial_watermark` (old serial still code 4).
  - *WM unmap/remap:* `wm_unmap_remap_same_objects_reconfigures_retiles_and_preserves_connection`
    (focused b unmap → callback complete, a re-tiles full with leave/enter and
    320×240 active configure, b initial configure is 0×0 after remap, b remaps
    into two 160×240 columns with b focused active, connection ids unchanged,
    destroy-after-remap retires and snapshots stay bounded);
    `wm_unmap_hidden_window_remap_after_switch_and_worker_recovery` (hidden ws2
    b unmap: scene_generation unchanged, output unchanged, snapshot released,
    no window tracking; switch to empty ws2, kill/replace worker while b
    unmapped, switch back and remap b on ws1 over same objects/connection);
    `wm_unmap_remap_under_transaction_saturation_converges` (copy+arena: 66
    pipelined visible commits on recv_pause worker → 64 accepted/2 rejected;
    unmap b deferred with `wm_tx_pending=1`, accepted state/generation/focus/
    output unchanged; bufferless remap handshake succeeds, remap buffer commit
    rejected atomically; release worker → convergence to a-only full tile,
    focus/leave/enter/configures exact, deferred callback/release legality,
    then b remap buffer maps on same connection, snapshots 2, arena retiring 0).
  - *Stacking order/oracle:* unit scalar oracle test
    `explicit_layer_order_overrides_surface_identifier_order`; worker tests
    `scene_preserves_explicit_order_reuses_unchanged_and_damages_only_change` and
    `present_places_layers_at_authority_stack_index_and_skips_identical`
    (Scene/Hello with surface 9 below surface 2, poisoned fd reuse, damage area
    80×60, identical skip keeps header seq, reorder full 320×240); core
    `explicit_wm_order_is_preserved_across_scene_updates_and_hello`; integration
    `explicit_stacking_order_survives_reverse_commits_and_worker_recovery`
    (copy+arena reverse commits, worker kill/Hello order, occluded skip + reveal).
  - *Reuse/damage counters (WM integration, copy+arena):*
    `wm_single_window_update_reuses_layers_and_limits_damage_recomposition`:
    single-window content update → `worker_damage_recomposes +1`,
    `worker_reused_layers +1`, `worker_last_reused_layers=1`,
    `worker_last_composed_pixels=38400` (160×240 of a 76,800-pixel output),
    `worker_full_recomposes` unchanged, snapshots=2, arena retiring=0; swap/
    reorder negative case → `worker_full_recomposes +1`,
    `worker_last_composed_pixels=76800`, stale/duplicate/rejected 0.
- **Benchmark effect (fresh release samples; software SHM headless, 5000 frames,
  1×160×120→320×240, paired with equivalent monolithic; not GPU/DRM evidence):**

| Sample | direct | monolithic | split copy | split mapped | split arena | arena overhead | copy overhead | p50 mono/copy/arena (µs) | micro damage/write (µs) |
|---|---:|---:|---:|---:|---:|---:|---:|---|---|
| `bench-1798243154` | 14.19 | 32.98 | 50.75 | 67.01 | 38.64 | 17.2% | 53.9% | 31.7 / 41.3 / 31.9 | 1.33 / 4.85 |
| `bench-1798243164` | 14.19 | 32.45 | 52.02 | 70.15 | 38.45 | 18.5% | 60.3% | 31.2 / 41.8 / 31.7 | 1.26 / 4.59 |
| `bench-1798243167` | 14.57 | 32.88 | 52.14 | 71.05 | 39.80 | 21.1% | 58.6% | 31.6 / 41.6 / 32.6 | 1.26 / 5.67 |

  Median (`µs CPU/frame`): direct 14.19, monolithic 32.88, split copy 52.02,
  split mapped 70.15, split arena 38.64; arena overhead 18.5% (17.2–21.1%),
  copy 58.6% (53.9–60.3%), mapped 116.1% (103.2–116.2%); informational
  `split_cpu_budget_5pct=FAIL` remains (unchanged known loss; no new performance
  claim). The unmanaged Present benchmark does not exercise the WM Scene reuse/
  damage path; its effect is shown by the deterministic counters above, not by
  these unmanaged timing rows. All paths copy 76,800 snapshot bytes/frame;
  split arena `arena_allocations=5200`, `arena_retiring_slots=0`.
- **What this record proves:** on the current tree, the default suite (149
  passed + 5 ignored), fault court (101/101 copy+arena), real-foot wm-court and
  app-court (2/2 each), seam/gl-seam, bounded WM extended smoke (1000/1000), a
  short synthetic guest session court (PASS) and fresh release bench 8/8 all
  pass. Unmap and destroy are separated with normative xdg-shell remap
  configure/ack behavior, WM deferral converges atomically under saturation,
  hidden/worker-recovery remap works over the same connection, explicit
  authority stacking order is preserved end-to-end and verified against the
  independent scalar oracle, and unchanged layers reuse imports with
  damage-limited recomposition (counters above).
- **What this record does not prove / non-claims:** still no layer-shell/panel,
  no floating/overlapping WM layout, no production WM/Hyprland/Quickshell
  emulation, no GPU/DRM/accelerated presentation (software-GL is a nested
  llvmpipe contract experiment only), no physical output/input/seat/login/lock,
  no popups/subsurfaces/CSD, no clipboard transfer, no broad app compatibility;
  foot remains the only real app and its court has no explicit unmap-driven
  scenario (raw xdg-shell + deterministic WM clients cover unmap/remap). The
  full 100,000-recovery extended campaigns were **NOT RUN** (recovery state
  machines unchanged apart from non-state stats accounting); only the bounded
  1000-recovery WM shard smoke ran. Guest DRM courts other than the documented
  short `drm-session-court --count 1` TCG run were **NOT RUN**; results are
  synthetic virtual-kernel only. Benchmark timings are three warm release-lab
  samples and not production SLOs.

## Record: working tree after `f65e482` (M1.3: layer-shell panel subset, exclusive zones, stacking, Omarchy theme integration and worker-crash survival)

- **Scope:** `src/core/layer.rs` (new, pure `#![deny(unsafe_code)]` layer
  state/geometry/struts/insertion-order/stacking), `src/core/theme.rs` (new,
  bounded Omarchy `colors.toml` three-key parser), `src/core/mod.rs`, `src/core/wm.rs`
  (usable-area tiling), `src/core/input.rs` (layer pointer hit-testing,
  layer-aware keyboard focus/interactivity, focus restore), `src/backend/software.rs`
  (background-aware composition + tests-only scalar oracle), `src/backend/worker.rs`
  (`background` option), `src/main.rs` (`session --theme PATH`, `worker
  --background RRGGBB|#RRGGBB`), `src/session/wayland.rs`
  (`zwlr_layer_shell_v1` v4 / `zwlr_layer_surface_v1` subset, configure/ack/
  errors, `zxdg_output_manager_v1` v3, null-buffer/lifecycle), `src/session/mod.rs`
  (layer registry/records, atomic `PendingTarget` scene/zone transactions,
  usable-area tiling/configures, status fields `layer_count/layer_mapped/
  layer_configured/usable_area/theme_background/theme_source/layer_layout`),
  `tests/common/mod.rs` (real layer-shell client fixture, configure/layout
  parsing, theme launch), `tests/layer_shell.rs` (new 5 default tests),
  `tests/layer_court.rs` (new 2 ignored real waybar+foot tests),
  `lab/theme_panel_config.sh` (new POSIX sh+awk theme adapter), `lab/run`
  (`layer-court` command, waybar version/banner doctor/image capture),
  `lab/manifest.env` (`waybar`, `-m3-layer`, timeout), `lab/image.lock`,
  `lab/image-packages.lock`, `lab/omarchy.lock`, docs. `Cargo.toml` adds only
  `wayland-protocols-wlr = "=0.3.8"` (client feature) as a dev-dependency
  already in `Cargo.lock`/offline cache; no new production crate.
- **Image and real panel pins:** `yambar` is not present at Arch snapshot
  `2026/12/20` (`target not found: yambar`); fallback real panel is
  **waybar `0.16.0-3`** (banner `Waybar v0.16.0`) with `gtk-layer-shell
  0.10.1-1`, `gtk3 1:3.24.52-2`, `gtkmm3 3.24.11-1`, `jsoncpp 1.9.8-1` and
  existing `ttf-dejavu 2.37+18+g9b5d1b2f-8`/fontconfig/fcft. Current image:
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m3-layer`, id
  `sha256:dced8cf0dcd063f1942be61738844e3da0339fbf002bcddc7e28955370289d9b`,
  base unchanged
  `archlinux@sha256:ff915a70e9b20e35d4bd0b596df4d5955ad252c3df03b9fcc8f71890ea5ae334`,
  snapshot `2026/12/20`, Rust `1.100.1`, Omarchy `v4.6.3` commit
  `470ba00c2fc246eaa5903863d9a81c48225687e1`, 334 packages, `packages_sha256
  9ba7d0e91799abb7aa1d38d474563ddcbd999fac109cf5fbea11555d4f75b338`, no
  python. Build `image-1798245575` succeeded via `./lab/run image` (an
  earlier attempt `image-1798245411` failed on an archive.archlinux.org HTTP/2
  stream reset, not a package/config error; the lock was regenerated by the
  successful build so `waybar_banner=Waybar v0.16.0` is timestamp-free).
  `./lab/run doctor` PASS (`doctor-1798245635`) verifies image id, omarchy,
  rustc, foot, font and waybar version/banner. `waybar --version` writes a
  timestamped log line before the version to stdout, hence the capture uses
  `grep -m1 'Waybar'`; waybar also logs non-fatal portal/system-bus warnings
  in the private lab environment.
- **Protocol/stacking/zone/theme semantics implemented (details in `docs/contracts.md` §23):**
  advertise `zwlr_layer_shell_v1` **v4 only** (background/bottom/top/overlay,
  set_layer, destroy, on_demand; no v5 exclusive-edge, no popups/IME).
  `get_layer_surface` validates layer/surface-role/already-constructed
  (buffer or committed; null attach is bufferless)/namespace ≤64 bytes/16
  layer surfaces; `set_size` ≤4096, margins ±4096, zone -1..=4096,
  anchor bits 0..3, keyboard none/exclusive/on_demand, invalid values post
  protocol errors without panic. Initial bufferless commit (including
  `attach(nil)`) → configure(nonzero monotonic serial, assigned w,h) → ack
  (strict serial watermark) → buffer; state/geometry changes issue new
  configure; null buffer unmaps only if mapped, preserving protocol identity,
  order and serial watermark; remap requires fresh handshake; destroy/disconnect
  ordering safe. Stacking is explicit: background < bottom < regular < top <
  overlay with stable `get_layer_surface` insertion order inside a layer,
  integrated into IPC v4 `LayerMeta.stack`/worker order and independent scalar
  oracle; layer surfaces persist across WM workspaces, are excluded from WM
  windows/tiling/focus cycle. Pointer hit-testing follows stacking; keyboard
  interactivity exclusive/on_demand/none routes and restores focus per
  contract. Positive exclusive zones reserve `zone + edge margin` only for
  normative single-edge anchors (or one edge + both perpendicular edges), per
  edge max, clamped; WM tiling uses `usable_area`, panel map/state/unmap/destroy
  re-tiles atomically inside D42 `PendingTarget` (deferred/coalesced under
  backpressure). `--theme PATH` reads ≤64 KiB/1024 lines `colors.toml` keys
  `background/foreground/accent` exact `#RRGGBB`, ignores comments/sections/
  unknown keys, falls back to default on malformed/missing; status reports
  `theme_source=file|default`, `theme_background`; worker receives the same
  root background. `lab/theme_panel_config.sh` emits static waybar
  config/style from the same file (no clock/scripts/intervals): window
  background = background, left module background = accent, right module
  background = foreground (text = background).
- **Theme and exact pixel checks (no OCR):** pinned
  `/usr/share/omarchy/themes/tokyo-night/colors.toml` → background
  `#1a1b26`, foreground `#a9b1d6`, accent `#7aa2f7`; generated CSS asserted to
  contain all three exact hex values. Real waybar panel layer entry: `layer=2`
  (top), anchors `13` (top|left|right), requested `0×24`, exclusive zone `24`,
  geometry `(0,0,320,24)`, namespace length 6 (`waybar`), serial/acked
  configured → `usable_area=0,24,320,216`. Pixel oracle on output bytes: top
  band center `x=100..220,y=0..24` all exactly `#1a1b26` (BGRA
  `26,1b,1a,ff`), ≥200 exact accent pixels in `x=0..80,y=0..24` (observed
  1458 before stacking overlays), ≥200 exact foreground pixels in
  `x=250..320,y=0..24` (observed 1332), workspace-2 empty `y=24..240` all
  exact theme background; scenario 2 full-output scalar oracle overlays
  deterministic solid clients and the captured panel band in authority order
  and byte-compares full frames including damage updates. No font/glyph OCR
  claim.
- **Recovery matrix (real panel + real tiled foot, `layer-court-1798245714`):**

| Case | Worker/epoch/PID | Connections (accepted/active/ids) | Output/state evidence | Input/panel liveness | FD/RSS (authority) |
|---|---|---|---|---|---|
| Pre-kill idle (panel+foot ready) | epoch 1, worker 36 | 2/2, `1,2` (waybar=1, foot=2) | panel file `0xdba68c7403f73623`, foot tile `(0,24,320,216)`, usable `0,24,320,216`, panel serial/acked stable | keyboard/pointer focus foot `2:5`; proof `[]` | baseline 16 FD, 5892 KiB |
| Idle SIGKILL | epoch 2, worker 73 (new) | 2/2, `1,2` unchanged (no reconnect) | restored byte-exact `0xdba68c7403f73623`; same panel layer entry/geometry/zone; no stale/dup/rejected; `last_detect_us=0`, `last_recover_us=2174` | panel/foot PIDs 44/50 unchanged; typed `ef` → proof `["ef"]`; panel band byte-identical after typing | max 17 FD (+1), RSS 5892 KiB (0 delta) |
| Panel click post-recovery | same epoch 2 | 2/2 `1,2` | pointer focus panel `1:3`, keyboard focus remains foot `2:5`, `wm_focus=2:5`, usable unchanged; click does not change keyboard focus or panel geometry; panel band identical, waybar alive | synthetic pointer moved back to foot `2:5` | bounded above |
| Active `restore_pause` kill | epoch 3 paused worker 74, then epoch 4 worker 75 | 2/2 `1,2` unchanged | paused replacement restored exact `0x58f865f8faffba40`; final active restored byte-exact same hash; same panel/foot PIDs/geometry/zone; no stale/dup/rejected; `last_worker_error=-`; `active_detect_us=2172`, `active_recover_us=27130` | typed `gh` after active recovery → proof `["ef","gh"]`; panel band still byte-identical, both PIDs alive | max 17 FD (+1), RSS 5892 KiB (0 delta) |

  Scenario 1 elapsed 199 ms; teardown verified waybar/foot/children/authority/
  worker PIDs gone. Scenario 2
  (`real_panel_stacking_oracle_workspaces_and_input_routing`, artifact
  `layer-court-panel-stacking-input.txt`, elapsed 223 ms): real panel + 7
  deterministic layer surfaces + regular window; authority order/scalar
  oracle byte-exact; bottom/top opposite-id insertion (`early` inserted after
  `late` is above), panel inserted before top clients, overlay above top;
  workspace 2 hides regular window while background/bottom/panel/top/overlay
  persist and usable area stays `0,24,320,216`; top content update uses
  damage recomposition (`worker_damage_recomposes=2`); pointer panel `1:3`,
  window `7:9`; exclusive layer `9:11` takes keyboard, receives modifiers,
  WM shortcut applied not consumed, unmap restores window; on-demand
  `10:12` click focus, window click restores `7:9`; panel/foot logs no fatal
  entries; accepted connections 10/10 active at end; clean teardown.
- **Commands and results (all bounded lab, fresh artifacts, serialized):**

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run image` | **PASS** (retry after transient HTTP/2 reset) | Built `-m3-layer` image id `sha256:dced8cf0...` (`image-1798245575`); 334 packages, waybar `0.16.0-3`, `Waybar v0.16.0`; no python. | `image-1798245575` (failed earlier `image-1798245411`) |
| `./lab/run doctor` | **PASS** | 4 GiB/0 swap/2 CPU/256 PID, pins rustc/Omarchy/foot/font/waybar `0.16.0-3` banner `Waybar v0.16.0`, image id match, isolation checks. | `doctor-1798245635` |
| `./lab/run fmt-fix` / `fmt` / `clippy` | **PASS** | Format applied/checked; `cargo clippy --all-targets -- -D warnings` exit 0. | `fmt-fix-1798245638`, `fmt-1798245671`, `clippy-1798245666` |
| `./lab/run test` | **PASS** | **161 passed + 7 ignored**: 76 lib (incl. new layer/theme/input unit tests), 10 `app_protocol`, 8 `authority_boundary`, 8 `bench`, 1 `faults`, 8 `hostile`, 7 `input`, 22 `integration`, 4 `journal`, 5 `layer_shell`, 12 `wm`; ignored 2 `app_terminal`, 1 `faults_extended`, 2 `layer_court`, 2 `wm_court`; 29 s, peak 822,743,040 B, `oom_kill=0`. | `test-1798245672` |
| `./lab/run faults` | **PASS** | **101/101 copy** and **101/101 arena**; seed `0x50696b6573210001`, 63 iterations, 7 fault kinds; FD 12/12 both, arena retiring 0; 1.75 s. | `faults-1798245704` |
| explicit boundary (`shell -- cargo test --test authority_boundary`) | **PASS** | 8/8 authority-boundary tests (renderer/DRM/EGL/GBM/libseat tokens absent from production core/session/ipc/output/ctl). Also green inside `test-1798245672`. | `shell-1798245710` |
| `./lab/run app-court` | **PASS** | 2/2 real foot 1.29.0-2: idle proof `abc,d,A`, idle recover 2553 µs, FD 12/12, RSS 5956→5960 KiB; active detect/recover 4944/27270 µs, restored hashes exact, FD 12/12, RSS 5884→5888 KiB; clean teardown. | `app-court-1798245709` (`app-court-idle-kill.txt`, `app-court-active-recovery.txt`) |
| `./lab/run wm-court` | **PASS** | 2/2 real foot M1.2 courts: proofs `ab`/`cd`, `ef`/`g`; idle recover 2671 µs, active detect/recover 4328/27169 µs; FD 15→18, RSS 5880→6204 KiB; elapsed 224 ms; clean teardown. | `wm-court-1798245714` |
| `./lab/run layer-court` | **PASS** | 2/2 real waybar+foot courts above; summaries `layer-court-panel-terminal-recovery.txt` and `layer-court-panel-stacking-input.txt`; container 1 s, peak 42,577,920 B, `oom_kill=0`; clean teardown. | `layer-court-1798245714` |
| `./lab/run seam` | **PASS** | `--features accelerated-seam` clippy, probe 1/1, boundary 8/8. | `seam-1798245718` |
| `./lab/run gl-seam` | **PASS** | `--features accelerated-gl` clippy, GL lib 1/1, EGL probe 1/1, boundary 8/8, release `accelerated_gl` 5/5 incl. 101-recovery GL court (llvmpipe, no hardware scanout). | `gl-seam-1798245736` |
| `./lab/run faults-extended --suite wm --shard 0 --shards 100 --debug` | **PASS** | Bounded changed-path WM smoke **1000/1000** completed across 7 courts (static 200, continuous 200, multi 200, retired 100, backpressure 100, output 100, mixed 100), wall 12,254 ms, 0 failed invariants. | `faults-extended-1798245782` |
| `./lab/run drm-session-court --count 2 --max-seconds 60` | **PASS** | Short guest synthetic court (QEMU TCG, VKMS+virtio-gpu, not physical GPU/R2/R3): seed 20261225, 2 recoveries, 5 verified frames, oracle exact 640×480, boundaries idle+submit, disconnect phase ok, result PASS; container 8 s. | `drm-session-court-1798245797` |
| `./lab/run bench` | **PASS 8/8** (informational split budget FAIL unchanged) | Release, software SHM headless: informational `split_cpu_budget_5pct=FAIL overhead_pct=29.7 (copy=60.8, mapped=124.3, arena=29.7)`; workload2 mono/split_arena 75,244.6/76,004.2 fps p50 62.8/67.3 µs; no new performance claim (unmanaged bench does not exercise layer-shell/WM scene path). | `bench-1798245809` |

- **Regression matrices (default suite):** `tests/layer_shell.rs` 5 tests
  pass: `layer_shell_handshake_configure_ack_errors_and_lifecycle` (handshake,
  buffer/role/namespace/oversize/autosize/popup/wrong-order/destroy/remap
  errors and cleanup), `layer_stacking_pixel_oracle_opposite_id_order_damage_and_covered_commit`
  (background/bottom/regular/top/overlay + opposite-id within-layer order +
  damage recompose + unmap/remap + covered no-new-frame), `exclusive_zones_retile_regular_windows_atomically_and_keep_workspace_zone`
  (top/bottom zones max, zone change state-only, workspace retention,
  clamping, unmap re-tile), `layer_keyboard_interactivity_pointer_routing_and_focus_restoration`
  (none/exclusive/on-demand pointer/keyboard/modifier/shortcut/focus
  restoration), `layer_panel_change_under_backpressure_is_atomic_and_coalesces`
  (recv_pause saturation, deferred panel commit, coalesced state change,
  atomic convergence). Core unit tests cover geometry/strut/edge/anchor/
  bounds/order, theme parsing/fallback/oversize/malformed, and input layer
  hit-test/focus. `tests/layer_court.rs` stays ignored by default; app-court,
  wm-court, faults, seam/gl-seam and D45 paths remain green.
- **What this record proves:** on the current bounded headless lab tree, a
  real unmodified waybar panel configured from the actual pinned Omarchy
  tokyo-night `colors.toml` maps on the production authority through
  configure/ack with a 24 px top exclusive zone, reserves usable area
  `(0,24,320,216)`, renders exact theme background/accent/foreground pixel
  regions, tiles a real unmodified foot terminal below it, participates in
  explicit authority stacking (against an independent scalar full-output
  oracle including opposite-id within-layer order), routes pointer and
  keyboard by layer interactivity, survives idle and active presentation-
  worker SIGKILL with byte-exact restored output, unchanged panel/foot PIDs
  and connection ids, exact released/callback legality, bounded FD/RSS, clean
  teardown, and post-recovery input/panel liveness. Default suite, fault
  court (101/101 copy+arena), app-court (2/2), wm-court (2/2), layer-court
  (2/2), seam/gl-seam, bounded WM extended smoke (1000/1000), short synthetic
  guest session court (`--count 2` PASS) and release bench 8/8 all pass.
- **What this record does not prove / non-claims:** no full layer-shell
  (no popups/popup grabs, no IME/input-method, no v5 exclusive-edge, no
  output selection/removal or `closed`, no subsurface/CSD composition, no
  input grabs, minimal on_demand click focus), no GTK/Quickshell shell, no
  full Omarchy session/theme engine/font/icon database (three exact
  `#RRGGBB` keys only, static panel modules, no OCR or glyph-color claim), no
  physical GPU/DRM/EGL/accelerated scanout, no physical seat/input/logind/
  lock, no multi-output/hotplug, no broad application or Hyprland/Quickshell
  compatibility, no diagnostic/model process. Waybar brings GTK3/gtkmm
  dependencies and non-fatal portal/system-bus warnings in the private lab
  environment; the court runs with private HOME/runtime, no network/devices,
  synthetic ctl input only. The full 100,000-recovery extended campaign was
  **NOT RUN** (no production recovery state machine change; only bounded
  1000-recovery WM smoke ran); guest DRM courts beyond the short
  `drm-session-court --count 2` TCG run were **NOT RUN** and all guest results
  are synthetic virtual-kernel only. Benchmark rows are informational warm
  release-lab samples, not production SLOs.

## Record: working tree after `730be54` (D47: multi-window WM/transaction benchmark court with fresh paired release measurements)

- **Scope and change:** add a multi-window WM/transaction benchmark court to
  `tests/bench.rs` (six new tests, `workload9`–`workload14`) and a
  configurable multi-window solid SHM client `WmPipelinedClient` in
  `tests/common/mod.rs`; add benchmark-only
  `SessionProc::launch_bench_in_process_wm`. Make the benchmark-only in-process
  presenter in `src/session/mod.rs` mirror the worker's ordered layer model,
  unchanged-layer reuse, clipping-damage/occlusion skip, output-publication
  rules and `PresentedStats` counters for `Hello`/`Scene`/`Present`/`Remove`
  (including recording stats), so the monolithic WM control does equivalent
  work rather than always full-recomposing every `Scene`. This is
  **benchmark-control-only** code (`--bench-in-process-presenter`, documented
  as not a session mode in contracts §8.1); normal authority/worker protocol,
  WM transaction, recovery, composition and output behavior is unchanged. No
  new crates; `Cargo.lock` unchanged; image/toolchain/Omarchy pins unchanged.
- **Backend and scope label:** bounded headless Docker lab (4 GiB RAM, 0 swap,
  2 CPUs, 256 PIDs), **release** bench profile (`--release`), software SHM
  worker, single fixed **320×240** headless output (matches existing headless/
  app courts), XRGB8888 SHM clients. All results below are **controlled
  software headless SHM measurements only**; no GPU/DRM/KMS/EGL/accelerated,
  physical display/scanout, seat/input/lock, multi-output or real-desktop
  frame-rate claim. Monolithic control has no recovery and is not a session
  mode. The release bench runs the five existing single-surface paths plus
  workloads 2–8 unchanged and the six new WM workloads (14 bench tests).
- **Workload definitions (fixed, reproducible, output 320×240 XRGB8888):**
  all clients use the real Wayland socket, non-reconnecting SHM xdg-toplevel
  clients, 4 buffers/client, deterministic solid XRGB colors by
  `(client, frame)`, fixed warmup frames excluded from deltas, exact final
  output compared against the independent `expected_solid_scene` oracle, and
  all callbacks/releases asserted exactly once. Split paths launch `--wm` with
  `--snapshot-transport arena` or `copy`; monolithic launches `--wm
  --bench-in-process-presenter` (in-process memory snapshots, no worker, IPC
  or fd passing). One paired sample runs all three modes back-to-back in the
  same bench container/session.
  - **Workload 9 `workload9_wm_two_window_single_updater`:** 2 tiled windows
    `160×240` each (`x=0`, `x=160`), both source `160×240`; client 0 updates
    600 frames after 8 warmup frames, client 1 is static. Exercises the D42/D45
    complete-scene damage/rect-union path with 1 unchanged layer reused.
  - **Workload 10 `workload10_wm_three_window_independent_updaters`:** 3 tiled
    windows `106/106/108×240` (source matches final tile), all three update
    independently 250 frames each (750 measured commits) after 6 warmup
    frames/client. Each commit reuses 2 unchanged layers and damage-composes
    one tile (sum of tile areas per round = 76,800 px = full output).
  - **Workload 11 `workload11_wm_focus_swap_workspace_transactions`:** 4
    clients / 2 workspaces (2 tiled `160×240` per workspace), 600 commits after
    120 warmup commits, with 30 interleaved WM shortcut transactions every 20
    commits cycling `Alt+h`, `Alt+l`, `Alt+Shift+h`, `Alt+Shift+l`, `Alt+2`,
    `Alt+1` (focus prev/next, swap prev/next, workspace 2/1) injected through
    the same private `ctl.sock` synthetic-modifiers/synthetic-key path in all
    three modes (4 control commands per shortcut, included in both modes).
    Commit order is strict deterministic round-robin (`submitted % 4`), so the
    workspace/visibility interleaving is identical for monolithic and split
    modes. Exercises atomic `Scene` transactions, full recompose on swaps/
    workspace switches, damage updates, hidden-workspace commits and focus
    configures. **Coalesced/deferred under worker backpressure is not paired:**
    the synchronous in-process monolithic presenter has no asynchronous worker
    queue and cannot enter D42 deferred/coalesced pending-target state; that
    path is covered functionally by `tests/wm.rs` saturation/restoration tests
    and `tests/faults_extended.rs --suite wm` (1000/1000 smoke here; prior
    100,000/100,000 record), not timed by this paired court. In all five final
    samples this workload had `wm_tx_deferred=0`, `wm_tx_coalesced=0`.
  - **Workload 12 `workload12_wm_sparse_small_window_updates`:** 2 tiled
    windows `160×240` tiles; client 0 static large source `160×240`, client 1
    small source `40×30` at `(160,0)` updates 800 frames after 8 warmup frames.
    Damage area is 1,200 px (1.56% of the 76,800-px output), unchanged large
    layer reused; small per-commit work makes fixed IPC/process cost visible.
  - **Workload 13 `workload13_wm_hidden_workspace_animation`:** 2 tiled hidden
    windows `160×240` on workspace 1 (both update 400 frames each = 800 hidden
    commits after 8 warmup each) while workspace 2 shows a static full
    `320×240` window. Asserts zero published frames (`output_frames=0`),
    unchanged output header seq/pixels, `scene_generation_delta=0`, zero IPC,
    `hidden_commits=800`, retained authority snapshot bytes, and after
    overwriting released SHM backing without commit, switching back shows the
    retained updated hidden colors exactly.
  - **Workload 14 `workload14_wm_static_multi_window_idle`:** 3 tiled
    `106/106/108×240` windows mapped static, settle 50 ms, measure 400 ms idle:
    asserts server/worker CPU 0 ns, 0 context switches, unchanged RSS/FDs,
    unchanged output header/pixels, 0 snapshots/frames. Multi-window idle is
    zero-CPU on all three modes.
- **Methodology correction (not hidden):** an initial release workload 11
  sample (`bench-1798246803`) failed the strict output/snapshot/worker-stats
  parity assertion because the transaction driver skipped clients without a
  free buffer, making commit-to-transaction ordering depend on mode timing.
  A first ordering fix (`bench-1798246838`) busy-looped when the next client
  had no free buffer and was terminated; the final driver targets exactly the
  next deterministic client (`submitted % n`) and polls when that client has
  no free buffer. Both intermediate artifacts are discarded and are not cited
  as passing samples. Five fresh passing samples were taken on the fixed code.
- **Commands and results (all bounded lab, fresh artifacts, serialized):**

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run doctor` | **PASS** | 4 GiB / 0 swap / 2 CPU / 256 PID, pins/image/Omarchy/rustc 1.100.1, isolation, foot/DejaVu/waybar PASS. | `doctor-1798248277` |
| `./lab/run fmt-fix`, `./lab/run fmt`, `./lab/run clippy` | **PASS** | Formatting applied/checked; `cargo clippy --all-targets -- -D warnings` exit 0. | `fmt-fix-1798248187`, `fmt-1798248188`, `clippy-1798248189` |
| `./lab/run test` | **PASS** | **167 passed + 7 ignored**: 76 lib, 10 `app_protocol`, 8 `authority_boundary`, **14 bench** (incl. 6 new WM tests), 1 `faults`, 8 `hostile`, 7 `input`, 22 `integration`, 4 `journal`, 5 `layer_shell`, 12 `wm`; ignored 2 `app_terminal`, 1 `faults_extended`, 2 `layer_court`, 2 `wm_court`; 22 s, peak 64,880,640 B, `oom_kill=0`. | `test-1798248193` |
| `./lab/run faults` | **PASS** | **101/101 copy** and **101/101 arena** seeded recoveries unchanged (seed `0x50696b6573210001`; arena retiring 0). | `faults-1798248222` |
| `./lab/run wm-court` | **PASS** | 2/2 real-foot M1.2 courts: proofs `ab`/`cd`, `ef`/`g`; idle recover 2,418 µs, active detect/recover 4,313/27,328 µs; FD 15→18, RSS 6,676→7,004 KiB; elapsed 222 ms. | `wm-court-1798248230` |
| `./lab/run app-court` | **PASS** | 2/2 M1.1 real unmodified foot courts unchanged (idle/active kill preservation, exact pixels); elapsed 439 ms. | `app-court-1798248234` |
| `./lab/run layer-court` | **PASS** | 2/2 M1.3 real waybar+foot courts unchanged; idle recover 2,338 µs, active detect/recover 4,368/27,347 µs; FD 16→17, RSS 6,640 KiB; elapsed 202 ms. | `layer-court-1798248238` |
| explicit authority boundary (`shell -- cargo test --test authority_boundary`) | **PASS** | **8/8** (no renderer/DRM/EGL/GBM/libseat tokens in production authority/core/session/ipc/output/ctl). | `shell-1798248243` |
| `./lab/run faults-extended --suite wm --shard 0 --shards 100 --debug` | **PASS** | Bounded changed-path WM smoke **1000/1000** (static 200, continuous 200, multi 200, retired 100, backpressure 100, output 100, mixed 100), wall 12,460 ms, peak 34,349,056 B, `oom_kill=0`; not the full 100k campaign. | `faults-extended-1798248247` |
| `./lab/run drm-session-court --count 2 --max-seconds 60` | **PASS** | Short guest synthetic session court (QEMU TCG, VKMS+virtio-gpu; not physical GPU/R2/R3): seed `20261225`, 2 recoveries, 5 verified frames, oracle exact 640×480, completion faults duplicate+stale_epoch released, disconnect phase ok, result PASS. Run because `src/session/mod.rs` changed (benchmark-only presenter path). | `drm-session-court-1798248263` |
| `./lab/run bench` ×5 fresh release paired samples | **PASS 14/14 each** | Five back-to-back paired samples (within each run: monolithic, split arena, split copy executing the same workload): `bench-1798248062`, `bench-1798248072`, `bench-1798248079`, `bench-1798248087`, `bench-1798248095` (4–7 s each; exit 0). All parity assertions (output frames, snapshots/bytes, worker reuse/damage/full/skip stats, hidden commits, WM command counters) passed in every sample. | five `bench-17982480*` artifacts above |

- **Fresh single-surface numbers (existing 5000-frame / 200-warmup workload, 1×160×120 over 320×240, release; 5 samples):**

| Path | CPU µs/frame median (range, sd) | client / server medians | p50 / p99 µs medians (range p50 / p99) | overhead vs monolithic median (range) |
|---|---:|---|---|---|
| direct | 14.00 (13.88–14.18, sd 0.116) | — | 13.9 / 16.6 (13.8–14.0 / 16.2–20.4) | — |
| `wayland_monolithic` | 32.30 (32.00–33.31, sd 0.469) | 15.13 / 17.23 | 30.4 / 40.7 (30.4–32.0 / 40.0–48.2) | baseline |
| split copy | 53.47 (51.34–54.23, sd 1.224) | 17.91 / 35.39 | 44.3 / 65.8 (41.7–45.1 / 63.1–76.0) | +60.7% (59.3–66.6%) |
| split mapped | 69.61 (68.95–70.92, sd 0.664) | 18.12 / 51.33 | 57.0 / 91.3 (56.8–57.9 / 79.4–95.1) | +116.4% (107.0–117.1%) |
| split arena | **39.35** (39.28–40.60, sd 0.520) | 17.92 / 21.42 | 32.5 / 51.2 (32.4–34.4 / 44.2–53.5) | **+22.9%** (18.1–25.7%) |

  Client/server columns are medians from the per-sample wayland rows (`client` / `server` for monolithic; `client` / `authority_plus_worker` for split). **Prior single-surface ~39 µs is preserved within run-to-run noise:** fresh arena median **39.35 µs** (39.28–40.60), versus D37/f65e482 **39.06 µs**, D45 **38.64 µs**, and the later fresh ledger sample **42.67 µs** vs monolithic **34.32 µs**. The fresh monolithic median **32.30 µs** is close to D45 **32.88 µs** and lower than the 42.67-pair's 34.32 µs; the current 39.35 vs 42.67 difference is ordinary single-headless-root variance (the four other fresh samples 39.28–40.60 do not reproduce 42.67). No production optimization was made or claimed; the single-surface split CPU budget line remains informational **FAIL** (22.9% median overhead; known IPC/process/scheduling residual).

- **Fresh multi-window paired results (medians and ranges over 5 samples; CPU µs per measured client commit/frame = client + authority/worker; release):**

| Workload / mode | Frames | CPU µs/frame med (range, sd) | client / server medians | frames/s med (range) | p50 / p99 µs med | vol/nonvol ctx per frame med | minflt med | output frames / snapshots / bytes |
|---|---:|---|---:|---|---:|---|---:|---|
| W9 two-window, one updater — mono | 600 | **37.73** (35.79–38.71, sd 1.056) | 15.08 / 22.39 | 36,770.6 (35,251.6–39,338.1) | 71.8 / 113.2 | 0.252 / 0.005 | 0 | 600 / 600 / 92,160,000 |
| W9 — split arena | 600 | **40.98** (40.48–41.58, sd 0.400) | 15.83 / 25.17 | 61,783.6 (61,534.9–62,764.1) | 51.3 / 125.6 | 1.765 / 0.007 | 82 | 600 / 600 / 92,160,000 |
| W9 — split copy | 600 | **61.90** (59.61–64.02, sd 1.635) | 15.62 / 46.36 | 35,839.0 (34,758.8–38,119.1) | 147.0 / 272.4 | 0.903 / 0.013 | 1 | 600 / 600 / 92,160,000 |
| W10 three-window, all updaters — mono | 750 | **29.52** (28.44–31.00, sd 0.826) | 10.75 / 18.77 | 48,741.4 (46,112.6–51,090.4) | 180.5 / 279.4 | 0.084 / 0.003 | 835 | 750 / 750 / 76,800,000 |
| W10 — split arena | 750 | **32.23** (32.03–34.10, sd 0.780) | 11.01 / 21.24 | 84,964.6 (75,135.8–85,811.1) | 273.0 / 611.9 | 0.444 / 0.005 | 589 | 750 / 750 / 76,800,000 |
| W10 — split copy | 750 | **50.80** (50.00–53.09, sd 1.280) | 12.57 / 38.23 | 44,984.6 (44,249.8–45,975.1) | 718.4 / 884.4 | 0.577 / 0.004 | 672 | 750 / 750 / 76,800,000 |
| W11 focus/swap/workspace (600 commits + 30 tx) — mono | 600 | **34.04** (33.61–36.05, sd 0.991) | 16.26 / 17.78 | 49,184.7 (46,487.2–50,205.7) | 192.5 / 315.2 | 0.272 / 0.003 | 0 | 320 / 600 / 92,160,000; hidden 300 |
| W11 — split arena | 600 | **36.12** (35.49–37.19, sd 0.573) | 16.46 / 19.79 | 57,248.3 (53,988.2–58,297.1) | 141.7 / 307.6 | 1.502 / 0.005 | 3 | 320 / 600 / 92,160,000; hidden 300 |
| W11 — split copy | 600 | **54.45** (53.00–55.53, sd 0.821) | 16.94 / 37.17 | 34,686.4 (32,623.6–36,524.0) | 331.2 / 737.7 | 0.525 / 0.012 | 862 | 320 / 600 / 92,160,000; hidden 300 |
| W12 sparse small window — mono | 800 | **13.35** (13.27–13.42, sd 0.054) | 3.05 / 10.29 | 84,448.3 (84,127.0–85,295.6) | 42.4 / 57.5 | 0.250 / 0.001 | 0 | 800 / 800 / 3,840,000 |
| W12 — split arena | 800 | **17.79** (16.08–19.72, sd 1.319) | 3.77 / 14.02 | 139,735.2 (128,480.9–158,202.4) | 125.2 / 271.7 | 0.089 / 0.001 | 65 | 800 / 800 / 3,840,000 |
| W12 — split copy | 800 | **22.74** (21.99–22.93, sd 0.376) | 3.96 / 18.78 | 97,540.6 (96,032.0–100,060.4) | 316.7 / 394.3 | 0.289 / 0.009 | 4 | 800 / 800 / 3,840,000 |
| W13 hidden-workspace animation — mono | 800 hidden | **26.47** (26.12–27.24, sd 0.386) | 15.44 / 10.96 | 63,312.4 (62,182.3–65,779.3) | 60.8 / 138.1 | 0.971 / 0.003 | 0 | **0** / 800 / 122,880,000; hidden 800 |
| W13 — split arena | 800 hidden | **25.75** (25.54–25.98, sd 0.184) | 15.38 / 10.23 | 64,550.2 (61,531.7–65,398.8) | 61.3 / 124.2 | 0.991 / 0.001 | 0 | **0** / 800 / 122,880,000; hidden 800 |
| W13 — split copy | 800 hidden | **37.08** (36.73–38.18, sd 0.511) | 14.85 / 22.17 | 39,647.3 (37,984.2–40,525.3) | 140.0 / 217.2 | 0.125 / 0.003 | 0 | **0** / 800 / 122,880,000; hidden 800 |
| W14 static multi-window idle (400 ms) | 0 | **0 CPU ns** all modes | — | — | — | 0 / 0 | 0 | 0 / 0 / 0 |

- **Paired overhead and throughput (medians/ranges of per-sample ratios vs equivalent monolithic control):**

| Workload | split arena overhead % med (range) | split arena throughput ratio med (range) | split copy overhead % med (range) | split copy throughput ratio med (range) |
|---|---:|---:|---:|---:|
| W9 two-window single updater | **+8.4%** (7.3–14.5) | **1.69×** (1.57–1.78) | +67.0% (54.0–76.1) | 0.97× (0.90–1.08) |
| W10 three-window all updaters | **+9.8%** (6.9–13.3) | **1.74×** (1.63–1.80) | +75.8% (62.6–79.8) | 0.92× (0.90–0.98) |
| W11 focus/swap/workspace + updates | **+5.0%** (0.8–7.5) | **1.17×** (1.10–1.21) | +55.7% (51.9–64.2) | 0.71× (0.69–0.74) |
| W12 sparse 40×30 updater | **+32.6%** (20.0–47.7) | **1.64×** (1.52–1.87) | +70.3% (65.7–72.1) | 1.16× (1.13–1.17) |
| W13 hidden-workspace animation | **−1.9%** (−6.1 to −1.1) | **0.99×** (0.98–1.03) | +40.3% (36.6–44.2) | 0.62× (0.61–0.63) |
| W14 multi-window idle | 0 (both) | — | 0 (both) | — |

  W11 transaction latency (`ctl` shortcut round trip: 4 control commands per shortcut, included in both modes; 30 transactions/sample): monolithic p50 **69.1 µs** (67.3–72.3), p99 116.9 (98.8–126.7); split arena p50 **42.8 µs** (42.5–43.5), p99 93.5 (48.6–648.2); split copy p50 **99.1 µs** (98.1–101.2), p99 141.0 (121.6–180.8). Transaction count delta = 30, accepted WM transactions delta = 630 (=600 commit transactions + 30 shortcut commands), `wm_tx_deferred=0`, `wm_tx_coalesced=0`, stale/duplicate/rejected = 0 in all modes/samples. W11 output frames = 320, scene generation delta = 320, hidden commits = 300, full recomposes = 20 (2 swaps + 2 workspace switches per 6-command cycle), damage recomposes = 300, reused layers = 300, composed pixels = 13,056,000, identical monolithic/arena/copy.
- **Ablation/attribution and parity:**
  - W9/W10/W12 (content-only damage workloads) have `worker_full_recomposes=0`, `worker_skipped_composes=0`; damage recomposes equal commits; reused layers equal 1/commit (W9, W12) or 2/commit (W10); composed pixels are exactly 600×38,400, 750×25,600 average (sum 76,800/round), and 800×1,200 respectively. Monolithic, arena and copy matched these counters exactly in all five samples (`parity_worker_stats_equal=1`), along with output frames and snapshot counts/bytes (`parity_output_frames_equal=1`, `parity_snapshots_equal=1`). The monolithic control now executes the same D45 reuse/damage/occlusion/skip rules, not a full-recompose baseline.
  - Damage reuse is visible vs full output: each W9/W10 update recomposes one tiled window (38,400 px for W9; 25,440/25,440/25,920 px for W10) not the full 76,800-px output; W12 recomposes 1,200 px (1.56%). W13 publishes zero frames and performs zero worker compositions while still copying retained snapshots and completing callbacks.
  - IPC/transport cost: split arena sends one `Scene`/commit, 0 fds (W9/W10/W12/W13 messages 600/750/800/0; W11 320 messages for 320 scene updates); split copy sends the same messages plus one fd per visible layer per scene (W9 1,200; W10 2,250; W11 640; W12 1,600; W13 0). W13 split copy still costs +40.3% CPU over monolithic/arena despite zero IPC/frames because every hidden commit builds a sealed memfd snapshot in the copy transport; arena reuses slots and is at parity (−1.9%). W12's small commit (~13.4 µs monolithic) exposes the fixed ~4.4 µs arena IPC/process delta as +32.6% relative overhead while throughput is higher from 2-CPU parallelism (1.64×). W9/W10/W11 arena overheads 5.0–9.8% and throughput 1.17–1.74× reflect parallelism with higher total CPU; split copy is slower in wall throughput for W9/W10/W11/W13 (0.62–0.97×) and higher CPU everywhere (+40–76% except W12 +70% with higher wall throughput but higher CPU).
  - Arena invariants: `arena_retiring_slots=0` after all samples; `arena_free_bytes` stable (W9/W10 66,797,568; W11 66,486,272; W12 66,945,024; W13 66,490,368; W14 unchanged); `arena_allocations` = commits (600/750/600/800/800) and `arena_reuses` 596–600 / 728–731 / 597–600 / 791–800 / 800 depending on warmup/slot reuse timing; no per-frame fd on arena. End RSS/FD medians: W9 mono 5,324 KiB/12 FD, arena 6,112+4,836 KiB/14+5, copy 4,956+4,108/15+5; W10 mono 6,064/14, arena 9,060+7,148/16+5, copy 5,416+4,312/18+5; W11 mono 7,564/16, arena 8,508+5,456/18+5, copy 6,764+4,272/21+5; W12 mono 4,680/12, arena 4,596+3,884/14+5, copy 4,296+3,696/15+5; W13 mono 6,556/14, arena 6,300+4,220/16+5, copy 5,744+3,892/18+5; W14 mono 4,968/14, arena 4,752+3,848/16+5, copy 4,420+4,260/18+5.
  - No split path regressed versus the equivalent monolithic baseline in correctness/accounting, and no production optimization was attempted: the measured gaps are IPC/process scheduling and transport copy/materialization costs on the software headless path; monolithic remains a benchmark-only in-process control without recovery. The W11/W13 results also confirm the D42/D45 transactional semantics (atomic scenes, full recompose on reorder/workspace switch, hidden commit isolation and retained snapshots) with parity counters and exact oracles.
- **What this record proves:** the bounded lab now has a dedicated, deterministic, oracle-verified multi-window WM/transaction benchmark court comparing Pikes split arena and copy against an equivalent monolithic Wayland control (with the control executing equivalent reuse/damage/skip logic), and five fresh paired release samples show: (1) the prior single-surface arena ~39 µs result is preserved within normal noise (39.35 µs median vs 39.06 earlier; monolithic 32.30 vs 33.68/32.88 earlier; the 42.67 ledger sample is not reproduced), with informational split-budget FAIL unchanged; (2) damaged multi-window updates reuse unchanged layers and recompose only changed tiles, matching monolithic counters exactly; (3) split arena costs +5–10% CPU on 1/2/3-window update workloads with 1.17–1.74× throughput from parallelism, +32.6% on very small sparse commits, and parity/−1.9% on hidden-workspace animation; split copy costs +40–76% CPU and does not improve wall throughput except on sparse updates; (4) multi-window idle is zero CPU on all modes; (5) default suite 167+7, faults 101/101 copy+arena, wm-court/app-court/layer-court 2/2 each, authority boundary 8/8, bounded WM smoke 1000/1000, short guest session court PASS, fmt/clippy PASS.
- **What this record does not prove / non-claims:** no GPU/DRM/KMS/VKMS/EGL/accelerated presentation, physical display/scanout, seat/input/lock, multi-output/hotplug, real-desktop frame rate or production SLO claim; all numbers are controlled software SHM headless 320×240 2-CPU release-lab samples. The monolithic control is a benchmark-only in-process presenter (no worker recovery, no IPC, no memfd/arena transport, memory snapshots) and is not a session mode. W11 transaction latency includes four private `ctl.sock` control commands per shortcut (synthetic input path) and is not a protocol-level WM command latency claim. Workloads use deterministic solid colors, not text/glyph rendering; the oracle checks exact solid-scene pixels, not application rendering. Coalesced/deferred WM transactions under backpressure are **not timed** by this paired court (no equivalent monolithic asynchronous queue); they are covered functionally by `tests/wm.rs` and the extended WM smoke/prior 100k campaign. W12's relative overhead is dominated by fixed per-commit IPC/process cost at a 1,200-px damage area and has high per-sample p50 variance (split arena 52.4–213.5 µs); W11 split arena p99 has an outlier sample (797.2 µs). Arena `arena_reuses` varies slightly by sample due to concurrent release/reclaim ordering. No optimization was made, so the known split CPU gap and copy-transport overhead remain.
- **NOT RUN:** full `./lab/run faults-extended` 100,000-recovery campaigns (headless or WM; bounded WM 1000/1000 smoke ran, production recovery state machines were not changed beyond benchmark-only presenter code); heavyweight device/GPU/guest DRM suites beyond the short `drm-session-court --count 2` run (`drm-court`, `drm-smithay-seam`, `drm-wb-crash`, `drm-image` were not rerun; pins/guest modules unchanged); no performance claim for debug profile (default suite debug runs 14 bench tests only as functional parity checks; release is the measurement profile).

## Record: working tree after `1423d1f` (M1.4: fail-closed `ext-session-lock-v1` session locking, input isolation, stale-worker rejection and recovery court)

- **Scope and change:** add authority-owned fail-closed `ext-session-lock-v1` v1
  support (`src/core/lock.rs` pure handshake/constants, `src/session/wayland.rs`
  manager/lock/lock-surface handlers, `src/session/mod.rs` lock state machine,
  secure blank snapshot, lock-scene/unlock/retain events, worker fence,
  pending override scene, input isolation, status/journal fields), the bounded
  default-suite tests `tests/session_lock.rs` (9), pure `core::lock` tests (2),
  and the executable `tests/lock_court.rs` (3 ignored scenarios) wired as
  `./lab/run lock-court` with `PIKES_LOCK_COURT_TIMEOUT=480` and non-default
  feature `lock-fixture` (already-pinned optional `wayland-client`; no new
  crate, `Cargo.lock` unchanged). `src/lock_fixture.rs` implements the
  test-only `pikes lock-client` process for real client SIGKILL/input proof.
  `Cargo.toml` enables the already-cached `wayland-protocols` `staging`
  feature for the pinned 0.32.8 `ext-session-lock-v1` XML/API. Docs updated
  (`contracts.md` §25, decisions D48, compatibility, README). No auth/PAM UI,
  physical input, seatd/logind/libseat/VT, guest-local seat/virtual-device
  input, GPU/DRM or production shell work is claimed.
- **Backend and scope label:** bounded headless Docker lab (4 GiB RAM, 0 swap,
  2 CPUs, 256 PIDs), **software SHM headless** single fixed **320×240**
  XRGB8888 output, replaceable software worker, real unmodified `foot 1.29.0-2`
  + `waybar 0.16.0-3` from the pinned image, synthetic `ctl.sock` input and
  deterministic SHM clients. All lock/recovery results are **software-headless
  only**; not GPU/DRM/KMS/physical scanout, not physical input/seat/login, not
  multi-output/hotplug, not authentication, not a production session claim.
- **Protocol/fail-closed behavior verified:** `ext_session_lock_manager_v1` v1,
  `ext_session_lock_v1` v1, `ext_session_lock_surface_v1` v1 only;
  immediate configure `(1,320,240)`; configure/ack serial watermark and commit
  dimension/null-buffer validation; all seven error cases post the normative
  error and terminate the connection while keeping the session fail-closed
  (secure blank, no `locked`); `locked` is sent only after current-worker
  presented scene-generation ack plus every output's committed lock surface;
  second lock while engaging/locked/lost receives one `finished`; lock client
  disconnect/SIGKILL/protocol error/`destroy` after locked never unlock or
  restore ordinary content; `unlock_and_destroy` only from the owning lock in
  `Locked` restores the exact normal scene/focus; `destroy` before locked stays
  fail-closed; `destroy` after locked is `invalid_destroy`; premature
  `unlock_and_destroy` is `invalid_unlock`; active lock-surface destroy falls
  back to the opaque secure blank while still locked and still unlocks via the
  owner. Worker fence on lock grant kills a dirty/paused/saturated old epoch
  and advances epoch before presenting the lock scene; stale-epoch and
  duplicate completions are rejected; recovery `Hello` restores only the
  authority's lock/blank or post-unlock ordinary visible order; no replacement
  client connections are created.
- **Lock input isolation and layer precedence:** while lock-active (including
  `Lost`), only lock surfaces have keyboard/pointer focus; ordinary clients/layers
  receive leave and no key/modifier/pointer/button/axis events; WM shortcuts are
  not consumed; synthetic `ctl.sock` follows the same routing. A held physical
  key across locking is reported to the lock client's `wl_keyboard.enter` and
  its locked release goes to the lock surface; unlock enter carries an empty
  key array (no phantom D34 state). Lock scene = opaque secure blank (bottom) +
  committed lock surface(s) above all WM/layer/panel content; WM layout,
  workspace, layer/panel stacking, exclusive zones and usable area remain
  retained and ordinary hidden commits complete callbacks/releases with zero
  output effect. Unlock restores prior toplevel/WM focus and pointer focus.
- **Commands and results (all bounded lab, fresh artifacts, serialized):**

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run doctor` | **PASS** | 4 GiB / 0 swap / 2 CPU / 256 PID, pins/image/Omarchy/rustc 1.100.1, isolation, foot/DejaVu/waybar PASS. | `doctor-1798250838` |
| `./lab/run fmt-fix`, `./lab/run fmt`, `./lab/run clippy`, explicit feature clippy (`shell -- cargo clippy --locked --offline --features lock-fixture --all-targets -- -D warnings`), final `./lab/run fmt` | **PASS** | Formatting applied/checked; default clippy and lock-fixture clippy exit 0; final format check after docs exit 0. | `fmt-fix-1798250831`, `fmt-1798250832`, `clippy-1798250840`, `shell-1798250841`, `fmt-1798250969` |
| `./lab/run test` | **PASS** | **178 passed + 10 ignored**: 78 lib (incl. 2 `core::lock` unit tests), 10 `app_protocol`, 8 `authority_boundary`, 14 bench, 1 `faults`, 8 `hostile`, 7 `input`, 22 `integration`, 4 `journal`, 5 `layer_shell`, **9 `session_lock`**, 12 `wm`; ignored 2 `app_terminal`, 1 `faults_extended`, 2 `layer_court`, **3 `lock_court`**, 2 `wm_court`; 29 s, peak 70,868,992 B, `oom_kill=0`. | `test-1798250846` |
| `./lab/run lock-court` | **PASS 3/3** | Real waybar+foot lock/unlock/input/worker-kill; process `pikes lock-client` SIGKILL loss+worker recovery+output monitor; acquisition fence/stale/duplicate/unlock-transition/saturation matrix; 0.52 s, peak 42,098,688 B, `oom_kill=0`. | `lock-court-1798250875` (+ inner `lock-court-real-panel-terminal.txt`, `lock-court-process-client-loss.txt`, `lock-court-worker-recovery-matrix.txt`) |
| `./lab/run faults` | **PASS** | **101/101 copy** and **101/101 arena** seeded recoveries unchanged (seed `0x50696b6573210001`). | `faults-1798250880` |
| `./lab/run app-court` | **PASS** | 2/2 M1.1 real unmodified foot courts unchanged; elapsed 454 ms. | `app-court-1798250882` |
| `./lab/run wm-court` | **PASS** | 2/2 M1.2 real-foot WM courts unchanged; elapsed 251 ms. | `wm-court-1798250884` |
| `./lab/run layer-court` | **PASS** | 2/2 M1.3 real waybar+foot courts unchanged; elapsed 208 ms. | `layer-court-1798250885` |
| explicit authority boundary (`shell -- cargo test --test authority_boundary`) | **PASS** | **8/8** (no renderer/DRM/EGL/GBM/libseat tokens in production core/session/ipc/output/ctl). | `shell-1798250886` |
| `./lab/run faults-extended --suite wm --shard 0 --shards 100 --debug` | **PASS** | Bounded changed-path WM smoke **1000/1000** (static 200, continuous 200, multi 200, retired 100, backpressure 100, output 100, mixed 100), wall 14,678 ms, peak 33,738,752 B, `oom_kill=0`; not full 100k. | `faults-extended-1798250890` |
| `./lab/run drm-session-court --count 2 --max-seconds 60` | **PASS** | Short guest synthetic session court (QEMU TCG, VKMS+virtio-gpu; not physical GPU/R2/R3): seed `20261225`, 2 recoveries, 5 verified frames, oracle exact 640×480, duplicate+stale_epoch completion faults released (`stale_rejected=1`, `duplicates_ignored=1`), disconnect phase ok, result PASS. Run because authority/scene/recovery/IPC changed. | `drm-session-court-1798250905` |

- **Lock/unlock and real-app court matrix (`lock-court-1798250875`, real panel+terminal):** waybar pid `29` (layer key `2:6`) and foot pid `30` (WM key `1:2`) connected as `1,2`; lock client added connection `3` (`connections=1,2,3 unchanged`). Lock frame exact 320×240 solid hash `c1f6817258a23325`, zero theme panel background/accent pixels and zero terminal pixels on locked output; pre-lock and post-unlock panel+tiled-terminal pixels hash `f9cb286320791030` equal (byte-exact). While locked, `ZZ`+Return and pointer/button/axis synthetic input produced lock-client proof (`keys=ZZ+Return buttons=2 axes=1 pointer_enter=1`) and PTY proof stayed exactly `ab`; focus was the lock surface (ordinary focus cleared). Worker SIGKILL while locked: epoch `1->2`, pid `21->58`, exact lock frame restored, same connections/focus/panel+terminal alive. Valid unlock restored byte-exact pixels and focus; same PTY connection then accepted `gh` (`ab,gh`); panel/terminal PIDs unchanged; FD `16->21` (bound +16), RSS `7396->7744 KiB` (delta ≤32 MiB); clean teardown panel/terminal/worker/authority gone; elapsed `175 ms`.
- **Client-loss matrix (`lock-court-1798250875`, real `pikes lock-client` process):** process pid `15` requested/acked/committed/locked color `#112233`; input proof file recorded 8 lines (`key 30 1/0`, `pointer-enter`, `button 272 1/0`) while ordinary focus was cleared and ordinary input was blocked. `SIGKILL` (`exit=signal: 9 (SIGKILL)`) -> authority `lock_phase=lost, locked=1, owner=-, lock_retain_on_loss=1, lock_content_layers=1, lock_surfaces=0`, keyboard/pointer focus `-`, output retained exact lock frame hash `f3c6f85c36f05b25`. Second lock got `finished` (`lock_locked_count=0`), accepted connections `3`, active connection id `1` after the rejected client closed, no replacement connection during recovery. Worker SIGKILL while `Lost`: epoch `1->2`, pid `14->18`, retained exact lock frame restored. Output monitor sampled 88 valid frames (`invalid=5` during epoch rotation) with **forbidden unlocked-frame samples `0`**. Hidden ordinary commit completed legally without publication. FD `14->14`, RSS `7192->7192 KiB`; elapsed `134 ms`.
- **Worker/stale/saturation matrix (`lock-court-1798250875`):** (1) acquisition with paused old epoch containing ordinary frame 2: lock request fenced epoch `1->3`, secure blank then lock frame, `frame2_never_published=true`, forbidden monitor samples `0`; (2) stale-epoch completion injection while locked: `stale_rejected=1`, lock state `locked`, pixels intact; (3) duplicate completion injection: `duplicates_ignored=1`, `callback_once=true`, lock state `locked`; (4) worker SIGKILL during authorized unlock transition (paused after import, epoch `5->7`): lock frame remained until pause, then replacement restored exact retained ordinary frame, connections `1,2` unchanged, no partial/lock leak (`forbidden=0`); (5) `recv_pause` saturation: 80 attempts -> `64` accepted in-flight/`16` rejected, peak `in_flight=64`, `pending_callbacks=64`; lock request fenced the paused epoch, `sat1` never leaked (`leaked_sat1=false`), locked pixels exact, unlock converged to `sat1`, connections `1,2` unchanged; monitors `samples=18 invalid=5 forbidden=0`; elapsed `202 ms`.
- **Default-suite lock coverage (no real apps, `tests/session_lock.rs` 9/9):** basic flow with secure-blank-while-engaging, configure/ack/commit, exact lock frame, lock-surface update, hidden ordinary commit callbacks/releases, second-lock `finished` (other + owner), `locked` only after secure evidence, exact unlock restore; 7-case protocol error matrix (commit-before-ack, null buffer, dimensions mismatch, invalid serial, duplicate output, role, already-constructed) all fail closed with no `locked`; premature unlock (`invalid_unlock`) and destroy-after-locked (`invalid_destroy`, retained lock content); lock-surface destroy-to-blank fallback still unlocks; input isolation (ordinary leave/no events; lock gets key/modifier/pointer/button/axis; WM shortcut not consumed; held `KEY_B` enters lock with `keys=[48]`, releases to lock, unlock enter `keys=[]`; focus/pointer restored; post-unlock keys reach ordinary only); WM+layer precedence with panel/overlay/two tiled windows retained and exact restored updated scene/focus; worker fence with paused old epoch and stale-epoch completion rejection, no frame-2 leak, exact unlock restore; client loss after locked (permanent lost, retained lock, worker kill recovery, no reconnect, FD/RSS bounds) and client loss before locked (secure blank fallback).
- **Pixel no-unlocked-frame proofs:** default tests compare full 320×240 XRGB8888 buffers against independent `expected_solid_scene` predictions for exact lock colors (`LOCK_COL`/`LOCK_COL2`/`LOCK_COL3`), authority secure blank `[0x00,0x00,0x00,0xFF]`, ordinary fixtures/`expected_output`, WM+layer scene stack, and assert ordinary pixels absent (exact equality and zero theme-panel color counts). Court output monitors sample the published double-buffered frame file continuously and compare each valid frame against an explicit allowed set (pre-lock ordinary/secure blank/lock content); any other frame would be recorded with epoch/seq/pid/FNV hash. All three monitors reported `forbidden=0` across lock acquisition fence, client SIGKILL/loss, worker kills, stale/duplicate completions, unlock-transition kill, and saturation. Hidden ordinary frame 2/`sat1` published counts were zero before unlock; after valid unlock exact retained latest ordinary pixels appeared.
- **Known gaps / unverified / honest non-claims:** no authentication/PAM UI or password/fingerprint verification (lock client is a test fixture only); no physical input/evdev/libinput/udev, no seatd/logind/libseat/VT switching, **no guest-local seat management or virtual-device input yet** (remaining M1.4 work), no login/session integration; no lock-client restart/takeover or alternative unlock path (a `Lost` lock is permanent until external authority process termination/restart); active lock surface only for one fixed headless software output (no multi-output/new-output-during-lock); no GPU/DRM/KMS/physical scanout or nested/physical session; lock acquisition briefly shows the opaque secure blank/transition before lock content, and an authorized unlock transitions from lock content to ordinary content once the worker presents; no sleep-lock logind budget/Quickshell lock plugin integration. **Full 100,000-recovery campaign is NOT RUN:** lock mode is a new orthogonal fail-closed state layer; the existing non-lock worker failure/restore sequence is preserved, and all new lock/fence/pending-override/stale paths are separately exercised by `tests/session_lock.rs`, the 3-scenario lock court (including frozen-epoch fence, stale/duplicate, unlock-transition kill, saturation 80→64/16) and the 101×2 seeded `faults` court plus 1000/1000 bounded WM smoke. Heavyweight guest/DRM suites (`drm-court`, `drm-smithay-seam`, `drm-wb-crash`) were not rerun (immutable guest artifacts/pins and their code paths unchanged; only the short synthetic `drm-session-court` ran for shared authority/scene/recovery IPC changes).
- **What this record proves:** in the bounded headless software lab, Pikes now has an authority-owned, worker-independent fail-closed `ext-session-lock-v1` v1 subset that (a) sends `locked` only after committed per-output lock surfaces are presented by the current worker epoch, (b) prevents ordinary pixels/input from reaching output/focus while locked and routes synthetic/physical-state input only to lock surfaces with clean D34 unlock state, (c) never unlocks or publishes ordinary content when the lock client dies/disconnects/destroys without valid unlock or while workers are killed/replaced/stale, and (d) restores exact retained panel/tiled-terminal scene and same-connection input after valid unlock. This is not an authentication system, physical-session lock, or production compositor security claim; those require the explicitly remaining M1.4 seat/virtual-input and later login/PAM/login-session gates.

## Record: working tree on `6fb5d58` (M1.4 hardening: non-blocking worker fencing/quarantine and trusted-locker authorization with delegated authenticated takeover)

- **Code state:** HEAD `6fb5d58` plus the working-tree change described here (no history rewrite, no new crates; `Cargo.lock` unchanged). Scope: remove every blocking worker wait from authority event-loop paths and replace with non-blocking SIGKILL + bounded retired-worker quarantine/epoch isolation; add default-fail-closed trusted-locker identity/channel policy and one-shot delegated-auth takeover of a `Lost` lock; extend fixture/tests/court and document budgets/footprint. Still software headless only; no PAM/password handling in the authority, no physical input/seatd/logind/libseat/VT, no GPU/DRM/physical presentation, no LLM/model runtime dependency.
- **Non-blocking retirement/quarantine design (contracts §25, decision D49):** `fence_worker_for_lock`, worker failure retirement and stall retirement all take the child/ipc pair, attempt only non-blocking `try_wait`, signal `SIGKILL` where required, and push an unproven child into `worker.retired` (bounded `MAX_RETIRED_WORKERS=8`). While quarantined its epoch stays in `live_reader_epochs`, so arena slots/snapshot reader epochs/IPC buffers are never reused; retired sockets are drained through existing stale-completion rejection. The event loop polls retired children with non-blocking `try_wait` and a bounded 10 ms timer only while an unreaped entry exists; at the bound new worker spawns (`worker_spawn_refused` reason `quarantine_full`, `quarantine_full_refusals`, `quarantine_spawn_waiting`) and lock engagement/takeover (`lock_rejected_quarantine`) are refused fail-closed and automatically retried after reaping. `cleanup()` signals SIGKILL and drops handles without waiting. Static guard added to `tests/authority_boundary.rs` rejects `.wait()`, `waitpid`, thread sleeps, `.output()` and `.status()` in production `src/core`, `src/session`, `src/ipc.rs`, `src/output.rs`, `src/ctl.rs` (9 boundary tests pass). Real paused/stalled workers are SIGKILLed/fenced and reaped normally; a real kernel D-state process is not created in the container, so `--test-quarantine-hold PATH` deterministically defers `try_wait` while a marker exists to simulate an unreapable child (clearly labeled simulation).
- **Trusted-locker policy and takeover design:** lock requests require a connection on the private `<socket>-lock` socket (0600 in 0700 runtime dir), peer `SO_PEERCRED` uid equal to authority euid, and `/proc/<pid>/exe` matching a canonicalized startup `--trusted-locker PATH` allowlist (bounded to 8, default empty -> all lock requests rejected fail-closed with `finished`, no state/display/input change). `Lost` lock recovery requires a new trusted peer to obtain a one-shot nonce (`lock-takeover-challenge` on `ctl.sock`), complete delegated authentication out of band, send `lock-takeover-authorize NONCE` (one-shot per pid, 5 s TTL, bounded to 4 challenges/authorizations, any attempt consumes the challenge), then request a fresh lock on the trusted channel; that authorization is consumed one-shot and the old lost lock records/content are retired into a secure-blank-only lock scene. A fresh lock surface configure/ack/commit and secure presented frame are required before `locked`; only the new owner can unlock and restore ordinary scene/input. Old lost connection/object and prior owner connection are barred; untrusted/unauthorized/duplicate/replayed attempts receive `finished` with no change. Real authentication is delegated to the trusted locker (production PAM/etc.); the lab fixture checks a runtime credential file (`allow-takeover` line) as a test-only mechanism, with no secrets committed in the repo.
- **Commands and results (all bounded lab, fresh artifacts, serialized):**

| Command | Result | Evidence summary | Artifacts |
|---|---|---|---|
| `./lab/run doctor` | **PASS** | Docker/cgroup v2 memory/swap/CPU/PID limits, image pin, rustc 1.100.1, Omarchy pin, isolation and toolchain checks PASS. | `doctor-1798252771` |
| `./lab/run fmt-fix`, `./lab/run fmt` | **PASS** | Formatting applied then final `cargo fmt --all -- --check` exit 0. | `fmt-fix-1798253162`, `fmt-1798253315` |
| `./lab/run clippy` | **PASS** | Default `cargo clippy --locked --offline --all-targets -- -D warnings` exit 0. | `clippy-1798253316` |
| explicit feature clippy (`./lab/run shell -- cargo clippy --locked --offline --all-targets --features lock-fixture -- -D warnings`) | **PASS** | `lock-fixture` feature clippy exit 0. | `shell-1798253317` |
| `./lab/run seam` | **PASS** | `accelerated-seam` clippy + probe 1/1 + authority boundary **9/9** (includes new no-blocking-wait guard and renderer/DRM boundary). | `seam-1798253347` |
| `./lab/run test` | **PASS** | **183 passed + 11 ignored** (0 failed): 78 lib, 10 app_protocol, 9 authority_boundary, 14 bench, 1 faults, 8 hostile, 7 input, 22 integration, 4 journal, 5 layer_shell, **13 session_lock**, 12 wm; ignored 2 app_terminal, 1 faults_extended, 2 layer_court, **4 lock_court**, 2 wm_court; 27 s, peak 71,680,000 B, `oom_kill=0`. | `test-1798253317` |
| `./lab/run lock-court` | **PASS 4/4** | Existing real foot/waybar, process-loss, worker-recovery/stale/saturation scenarios plus new authenticated-takeover + quarantine-fence scenario; inner summaries include `lock-court-takeover-auth.txt`; elapsed 424 ms new scenario, peak 42,057,728 B, `oom_kill=0`. | `lock-court-1798253344` |
| `./lab/run faults` | **PASS** | **101/101 copy** and **101/101 arena** seeded recoveries unchanged (seed `0x50696b6573210001`), multi-transport bounds and retired/reap invariants PASS. | `faults-1798253345` |
| `./lab/run app-court` | **PASS** | 2/2 real unmodified foot courts PASS; elapsed 441 ms. | `app-court-1798253357` |
| `./lab/run wm-court` | **PASS** | 2/2 real-foot WM courts PASS; elapsed 222 ms. | `wm-court-1798253356` |
| `./lab/run layer-court` | **PASS** | 2/2 real waybar+foot layer/theme/recovery courts PASS; elapsed 201 ms. | `layer-court-1798253358` |
| `./lab/run faults-extended --shard 0 --shards 100 --debug` | **PASS** | Bounded headless shard **1000/1000** (static 200, continuous 200, multi 200, retired 100, backpressure 100, output 100, mixed 100), wall 9,674 ms, peak 30,867,456 B, `oom_kill=0`. Run because retirement/quarantine/supervision changed; full 100k NOT RUN (justification below). | `faults-extended-1798253184` |
| `./lab/run faults-extended --suite wm --shard 0 --shards 100 --debug` | **PASS** | Bounded WM-enabled shard **1000/1000** (all seven WM courts incl. retired arena/backpressure/hidden/mixed), wall 17,191 ms, peak 33,771,520 B, `oom_kill=0`; not full 100k. | `faults-extended-1798253390` |
| `./lab/run drm-session-court --count 2` | **PASS** | Short guest synthetic court (QEMU TCG, VKMS+virtio-gpu writeback oracle; **not physical GPU/R2/R3**): seed `20261225`, 2 recoveries, 5 verified frames, `stale_rejected=1`, `duplicates_ignored=1`, `final_retired_workers=0`, oracle exact 640×480; run because shared authority/IPC/supervision code changed. | `drm-session-court-1798253198` |
| fresh footprint measurement (`./lab/run shell -- cargo build --release --locked --offline` + `wc -c`/`ldd`/`cargo tree`) | **PASS** | Release `pikes` **25,866,096 bytes**; `ldd`: only `libgcc_s.so.1`, `libc.so.6`, `ld-linux-x86-64.so.2`; Rust dependencies **64 unique normal-edge crates** (**70 including build edges**), direct normal deps `rustix 1.1.7`, `smithay 0.7.1`, `wayland-protocols 0.32.8`, `wayland-server 0.31.14`; authority RSS baseline from fresh courts ~**6.8–7.3 MiB** (app 6808/6944, wm 6884, layer 6912, lock 7024/7512 KiB). | `shell-1798253216` |
| `./lab/run bench` | **NOT RUN** | No material change to the presentation/compose/snapshot hot path (changes are lock authorization, worker retirement/quarantine and docs; default debug bench tests pass in `test-1798253317`). No new performance claim. | — |

- **Fence/quarantine responsiveness matrix (fresh default tests + lock court):** deterministic hold simulation (`quarantine_hold=1`) keeps a real-SIGKILLed fenced child unreaped: authority status latency during fence max `<500 ms` bound (court measured `105–128 µs`), synthetic input remains accepted/bounded (`<500 ms` test bound), old epoch stays `retired_workers=1` with `arena_retiring_slots>=1`/`arena_quarantine_reclaims=0` (arena slots never reused), output stays secure blank then lock pixels and never shows the paused unlocked frame 2; releasing the hold marker yields `retired_workers=0`, `arena_retiring_slots=0`, `arena_quarantine_reclaims>=1` and exact unlock restoration to frame 2. Bound test: 8 quarantined dead children (`retired_workers=8`) make spawn refused (`quarantine_full_refusals>=1`, `quarantine_spawn_waiting=<epoch>`, `phase=recovering`, `worker_pid=0`), trusted lock requests rejected fail-closed (`lock_rejected_quarantine>=1`, `lock_phase=unlocked`, output bytes/focus unchanged), three further hostile attempts stay bounded at 8; releasing the hold drains quarantine, retries spawn on the same epoch, restores ordinary frame 1 and allows a fresh lock/unlock. Existing lock-court fence matrix (paused ordinary epoch `1->3`, stale/duplicate, unlock-transition kill, saturation 80→64/16) remains `forbidden=0`.
- **Authorization/takeover matrix (fresh default test + lock court):** no trusted policy configured -> `finished`, `lock_phase=unlocked`, `lock_rejected_unauthorized>=1`, ordinary output/input unchanged; allowlist mismatch on trusted channel -> rejected/unlocked; trusted exe on ordinary socket -> rejected/unlocked; untrusted ordinary-socket request in `Lost` -> `finished`, retained lock pixels; trusted-without-auth in `Lost` -> `finished`, `lock_takeover_rejected_auth>=1`, stays `Lost`; wrong nonce rejected and consumes one-shot challenge (correct replay rejected); valid challenge+authorize+trusted `lock` -> `lock_takeovers=1`, old content retired (`lock_content_layers=0`), secure blank shown, worker SIGKILL during takeover restores blank on a new epoch, fresh lock surface configure/ack/commit locks color2, second lock gets `finished`, unlock restores exact ordinary frame 1 and ordinary keyboard input on the same connection (`active_connection_ids` includes original id). Real-process court: missing/wrong `auth-file` -> `auth-denied`/`finished`/not locked; worker kill during `Lost`/auth failure restores retained lock1; valid `auth-file` -> `auth-ok` challenge/authorize/takeover/locked/unlock with output monitor `forbidden=0` (samples 279, invalid 5 during rotation); untrusted and rejected-auth attempts close with no replacement connection state change.
- **Blocking-operation audit exceptions outside production authority:** `src/core`, `src/session`, `src/ipc.rs`, `src/output.rs`, `src/ctl.rs` and `src/main.rs` contain **no** `.wait()`, `waitpid`, thread sleeps, `.output()` or `.status()` (static guard PASS). Outside those production authority paths, the separate replaceable presentation worker (`src/backend/worker.rs`, `gles_worker.rs`) owns its own fault-pause sleeps/EGL `sync.wait()` (not the authority event loop), and non-default feature-gated guest/DRM court harnesses (`src/backend/drm_*.rs`, never linked into default authority/worker) use `child.wait()`/sleeps for guest-court orchestration; these are not authority event-loop paths and are excluded from the guard scope.
- **Budgets guard / footprint summary:** zero blocking worker waits in production authority (static guard PASS), zero renderer/GPU dependencies in deterministic core/session (boundary 9/9 PASS), bounded queues/allocations (existing bounds + quarantine 8, trusted lockers 8, takeover challenge/auth 4 each, TTL 5 s), zero LLM/model runtime dependency (no diagnostic/model process linked), no idle wakeup regression (poll timer only while quarantined unreaped; no bench claim). Documentation/limits updated in `docs/contracts.md` §25, `docs/decisions.md` D49, `docs/compatibility.md`, `README.md`.
- **Known gaps / unverified / honest non-claims:** no PAM implementation, password or credential handling in the authority; the lab fixture's runtime credential file is a test-only local auth mechanism, not production authentication; real user authentication (PAM/etc.) must be provided by the configured trusted locker; no physical input/evdev/libinput/udev, no seatd/logind/libseat/VT switching, **no guest-local seat management or virtual-device input yet** (remaining M1.4 work), no login/session integration, no session-termination command beyond external authority process termination; one fixed headless software output (no multi-output/new-output lock evidence); no GPU/DRM/KMS/physical scanout or nested/physical session; `/proc` must be available for `/proc/<pid>/exe` identity resolution (failure is fail-closed); a real kernel D-state child was not created—unreapable behavior is deterministically simulated by the hold hook while real SIGKILL responsiveness was measured with paused/blocked workers; the trusted-locker policy is not a same-uid compromise sandbox. **Full 100,000-recovery campaign is NOT RUN:** recovery supervision/retirement changed, so the bounded 1000/1000 headless shard (`faults-extended-1798253184`), the bounded 1000/1000 WM shard (`faults-extended-1798253390`), the 101×2 `faults` court and the default 183-test suite exercise the changed paths; a full campaign remains the gate for a recovery milestone claim. Heavyweight guest/DRM suites (`drm-court`, `drm-smithay-seam`, `drm-wb-crash`) were not rerun (immutable guest pins and their code unchanged; only short synthetic `drm-session-court --count 2` ran).
- **What this record proves:** within the bounded headless software lab, the authority no longer blocks on worker termination/reaping and never reuses a quarantined retired epoch's resources; lock requests are denied by default unless issued by a configured trusted locker over the private trusted channel; untrusted clients cannot lock, unlock, or force states; a `Lost` lock remains locked-secure and only a new trusted locker completing the documented one-shot authenticated handshake can take over and restore exact ordinary scene/input; all existing lock/recovery courts remain green.

## Record: working tree on `7028f38` (M1.4 outstanding: guest-local seat broker and virtual-device kernel input court with lock/recovery isolation)

- **Scope and change:** add the non-default guest-only `seat-court` feature
  (`seat-court = ["drm-session-court", "lock-fixture"]`, no new crates,
  `Cargo.lock` unchanged) with `src/backend/seat_broker.rs` (guest-local seat
  fixture: `/dev/uinput` virtual keyboard `pikes-vkbd` + pointer
  `pikes-vmouse`, real `/dev/input/event*` evdev read/normalization, bounded
  status/ready files and stdin stimulus commands), `src/backend/seat_client.rs`
  (deterministic SHM client fixture with keyboard/modifier/pointer proof files
  and serially increasing events), and `src/backend/seat_court.rs` (three-phase
  guest coordinator); neutral authority input-source IPC in
  `src/session/mod.rs` (`--input-source`, private 0600 `input.sock`, same-uid
  `SO_PEERCRED`, capability announcement, bounded line/read/event budgets,
  held-state release on source loss, lock isolation, closed journal events,
  status counters); `src/core/journal.rs` `InputSource` closed event kind;
  `src/backend/drm_session_worker.rs` bounded `SET_MASTER` `EBUSY` retry for the
  guest dead-epoch master-release race; default suite `tests/input_source.rs`
  (5 tests) and `tests/authority_boundary.rs` (10 tests incl. seat-court gating
  and forbidden `evdev`/`uinput`/`libinput`/`udev`/`seatd`/`logind` tokens in
  production core/session/ipc/output/ctl); guest initramfs module closure adds
  `drivers/input/misc/uinput.ko` (same pinned `linux 7.3.9.arch1-1` and
  `busybox 1.36.1-4` packages/snapshot); lab `./lab/run seat-court` command
  (`lab/seat_court.sh`, `PIKES_SEAT_COURT_TIMEOUT=480`). Docs updated:
  `contracts.md` §6/§25/§26, `decisions.md` D50, `m2-hardware-plan.md`,
  `upstreams.md`, `compatibility.md`, `README.md`. No production core DRM/
  evdev/libinput/udev/seatd/logind tokens; broker modules only under
  `src/backend` behind the non-default feature.
- **Guest image/module change and pins (`lab/guest.lock`):** `./lab/run drm-image
  --force` PASS (`drm-image-1798254398`, 9 s, bounded network phase, builder
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m3-layer` id `sha256:dced8cf0...`):
  `linux=7.3.9.arch1-1`, `release=7.3.9-arch1-1`, `busybox=1.36.1-4`, config
  sha256 `7d891bc5b91b213759354f3feaec39d3c0229a730eca6d64f8ece1d448a45d25`,
  kernel image sha256 `39a4c5b07638dd350a45afdf6745d7fda740d0f9b5ef0e264f116152de82698c`,
  **new initramfs sha256
  `4f880eb15e5808ac861f9f449f8c9a4c9297d687215162527ff7377ac0970e`**
  (1,070,550 B; previously `db854a56...`/1,061,725 B), `packages_sha256
  e4ed04728b3fea0869d2c8b3bfc28147d928ff4f29118d4e89e5f7ef453d4816`, builder
  script sha `c9fb068ec2ba7d0a5180ee649c9723aa98af3591239d5f7698bac6ac6fd9c3de`.
  Kernel config confirmed `CONFIG_INPUT=y`, `CONFIG_INPUT_EVDEV=y`,
  `CONFIG_INPUT_UINPUT=m`; module closure now 10 `.ko` including
  `drivers/input/misc/uinput.ko`; init creates `/dev/input`; guest serial
  reports `module_load=OK path=.../uinput.ko`, `node_uinput=present`.
  `virtio-input`/QMP not used.
- **Real kernel-input proof (guest `seat-court-1798255173`, seed `20261225`, count 2, max_seconds 200, feature `seat-court`, QEMU TCG 512 MiB/2 vCPU, `-net none`, guest wall 6 s + build 4 s, serial 6,035 B, binary sha `fc4751fd9ff1e612edb88833209ebbfd46547903abc6011c43c60d7f4c75c69f`):**
  mode=`guest-seat-uinput-evdev`, `virtual_device_only=yes`, `no_host_input=yes`,
  no physical GPU/R2/R3. Broker counters prove the kernel path:
  phase1 `uinput_commands=21 uinput_events=46 evdev_events=46 forwarded=23
  keys=13 modifiers=2 pointer_moves=4 buttons=2 axes=2 errors=0` (evdev read
  count equals kernel input events written); restarted broker
  `uinput_events=4 evdev_events=4 forwarded=2`; phase2
  `uinput_events=13 evdev_events=13 forwarded=6` (keys 2, pointer moves 2,
  buttons 2); phase3 broker1 `uinput_events=27 evdev_events=27 forwarded=15`,
  broker2 `uinput_events=30 evdev_events=30 forwarded=14`. `pikes seat-client`
  proof files showed `keymap`, `seat-capabilities bits=3`, keyboard enter/leave,
  key press/release, `modifiers depressed=1/0`, pointer enter/motion/button/
  axis/frame with nonzero strictly increasing serials; broker stdout/ready
  lines report `devices=keyboard,mouse uinput=yes evdev=yes
  caps=keyboard,pointer authority=connected`.
- **Court scenarios/results (single disposable guest per run):**
  - **Phase 1 unmanaged overlapping stacking + real input + recovery:** two
    160×120 clients, B topmost; exact 320×240 output matched topmost B pattern;
    keyboard/modifiers/pointer/button/axis hit only B (A proof no key/pointer);
    pointer left outside and re-entered with pointer enter count ≥2; 2 seeded
    worker SIGKILL cycles with a held key restored exact pixels, kept
    `accepted_connections=2` and `active_connection_ids=1,2`, released the held
    key, delivered new input and committed exact new frames on the same
    connections; broker SIGKILL with a held key cleared `keys_down=0` and
    emitted release, restarted broker ran on new uinput/evdev nodes with
    clients unchanged; authority `fd_start=12 fd_max=19`, `rss_start_kib=4320
    rss_max_kib=5968`, `broker_fds=8 client_fds=6 input_events=25 rejected=0`.
  - **Phase 2 WM tiling pointer/stacking:** two tiled windows (`a_xy=0,0`,
    `b_xy=160,0`); broker pointer hit each tile with local `(40,40)` enter and
    leave from the other; button only reached hit tile; keyboard only reached
    WM focus; proofs serial-valid; `fd_start=12 fd_max=12`, `rss=5580 KiB`,
    `broker_fds=8`.
  - **Phase 3 lock isolation/recovery/loss:** trusted `pikes lock-client` on
    private `<socket>-lock` channel (`/mnt/runtime/pikes`, canonical same)
    locked; virtual input reached only lock proof (keys/modifiers/pointer/
    button/axis), ordinary proof key/pointer/button/motion counts unchanged,
    exact lock #123456 pixels; broker SIGKILL/restart while locked kept
    `lock_phase=locked locked=1`, emitted held release, exact lock pixels,
    restarted source delivered lock-only input; worker SIGKILL while locked
    with input active restored exact lock pixels, kept `locked=1`,
    `input_source_connected=1`, unchanged connections and lock-only input;
    clean unlock restored exact ordinary frame 5/focus/input; second lock
    (#654321) then lock-client SIGKILL entered `lost` (`locked=1`), retained
    exact lock pixels across virtual input and another worker SIGKILL, and
    ordinary proof counts stayed unchanged (no ordinary input);
    `fd_start=12 fd_max=20`, `rss_start_kib=5628 rss_max_kib=6920`,
    `broker_fds=8 client_fds=6`; all phases `teardown=ok` and
    `PIKES-SEAT-COURT: result=PASS`.
- **TCG timing (labelled guest QEMU TCG, not native/physical):** seat court
  `PIKES-SEAT-COURT summary ... duration_ms=2158`; QEMU guest wall 6 s; build
  4 s. Existing guest court re-verification after initramfs change (all
  labelled synthetic/virtual-kernel, NOT physical):
  - `./lab/run drm-court --count 8 --max-seconds 45` PASS
    (`drm-court-1798254815`, guest wall 12 s): probe `ok=96 unsupported=9
    failed=0`; court `ok=62 unsupported=4 failed=0 seed=20261225 count=8
    wall_ms=7787` (short count 8; full 32 NOT RUN).
  - `./lab/run drm-smithay-seam` PASS (`drm-smithay-seam-1798254966`, guest
    wall 10 s, `ok=48 unsupported=2 failed=0 wall_ms=5452`).
  - `./lab/run drm-session-court --count 2 --max-seconds 60` PASS
    (`drm-session-court-1798255090`, guest wall 6 s, seed 20261225, 2
    recoveries/5 verified frames, exact 640×480 oracle, TCG
    `kill_to_restored_ms min=175 avg=181 max=187`, `b_commit_to_verified_ms
    min=87 avg=88 max=89`, `cycle_ms 377..557`).
  - `./lab/run drm-session-court --fault-matrix --count 2 --max-seconds 120`
    PASS (`drm-session-court-1798254941`, guest wall 17 s, 13/13 cases,
    `fatal_epochs=11 authority_replacements=11 quarantined_no_reuse=8`,
    TCG `total_ms=13000`, per-case 555–2567 ms, `stale_rejected=0
    duplicates_ignored=0`, oracle exact).
  - `./lab/run drm-session-court --keeper-pending --count 3 --max-seconds 60`
    PASS (`drm-session-court-1798255171`, guest wall 6 s, all 3 pending
    stages hit once, `total_hits=3 wb_pending_hits=3`, keeper alive/clean,
    kernel `tainted_delta=0 warnings_delta=0 kernel_oops=0`, oracle exact,
    TCG `kill_to_restored_verified_ms min=175 avg=187 max=202`).
  - `./lab/run drm-wb-crash` PASS (`drm-wb-crash-1798254984`, 18 fixed cases,
    host summaries report 18/18 PASS; 4 keeper-source certified-healthy cases
    healthy, explicit writeback-disable wedge still recorded honestly; no
    oops/WARN/taint hidden).
- **Default suite / host courts (fresh artifacts):** `./lab/run doctor` PASS
  (`doctor-1798255172`: 4 GiB RAM/0 swap/2 CPU/256 PIDs, no `/dev/kvm`, image
  pin/rustc 1.100.1/QEMU 11.1.4/no python); `./lab/run test` **189 passed + 11
  ignored** (`test-1798255188`): 78 lib, 10 app_protocol, 10
  authority_boundary, 14 bench, 1 faults, 8 hostile, 7 input, **5 new
  input_source**, 22 integration, 4 journal, 5 layer_shell, 13 session_lock,
  12 wm; ignored 2 app_terminal, 1 faults_extended, 2 layer_court, 4
  lock_court, 2 wm_court; 22 s, peak 72,503,296 B, `oom_kill=0`;
  `./lab/run faults` PASS **101/101 copy + 101/101 arena**
  (`faults-1798255124`); `./lab/run lock-court` **4/4 PASS**
  (`lock-court-1798255130`, existing real foot/waybar, lock-client SIGKILL,
  worker matrix, authenticated takeover/quarantine fence; output monitors
  `forbidden=0`); `./lab/run app-court` **2/2** (`app-court-1798255141`),
  `./lab/run wm-court` **2/2** (`wm-court-1798255146`), `./lab/run layer-court`
  **2/2** (`layer-court-1798255140`); `./lab/run fmt` PASS
  (`fmt-1798255101`), `./lab/run clippy` PASS (`clippy-1798255102`), feature
  clippy `--features seat-court` and `--features lock-fixture` all-targets
  `-D warnings` PASS (`shell-1798255111`).
- **Transient/failed runs and fix (honest record):** after adding `uinput.ko`
  the guest boot timing changed and `drm-session-court` once failed
  (`drm-session-court-1798254838`: cycle 1 submit expected epoch 3 got 4) and
  `--fault-matrix` failed twice (`drm-session-court-1798254883` expected
  epoch 3 got 4; `drm-session-court-1798254893` expected epoch 4 got 5) with
  serial `worker failed: SET_MASTER on card0: errno=16(EBUSY)` after a killed
  epoch — the dead-epoch master-release race. Added a bounded 40×5 ms `EBUSY`
  retry on guest fixture `SET_MASTER` (no framebuffer/resource reuse, no
  authority change); all subsequent default/fault-matrix/keeper runs PASS
  above. One keeper run with `--count 2` (`drm-session-court-1798254863`)
  failed because keeper mode asserts all 3 pending stages are hit and count 2
  only covers 2 stages (harness stage coverage, not a regression); count 3
  PASS (`drm-session-court-1798255171`).
- **Honest remaining gaps / non-claims:** guest-local seat fixture only
  (virtual uinput devices inside QEMU TCG; no host/physical input/device, no
  network); not `seatd`/`logind`/`libseat`/VT switching/production seat
  manager, no DRM-master mediation or production DRM worker promotion; guest
  client is deterministic SHM fixture, not unmodified foot inside the guest;
  one fixed headless software output; no physical GPU/R2/R3/nested session;
  full 100,000-recovery extended campaign and full 32-seed `drm-court` are
  **NOT RUN** (recovery/supervision unchanged; 101×2 faults, the 189-test
  default suite and fresh short guest courts ran instead; bounded extended
  shards and `bench`/`seam` were not re-run).
- **What this record proves:** inside the disposable QEMU TCG guest, a
  guest-local seat broker creates real kernel uinput virtual keyboard/pointer
  devices, kernel evdev events are read and normalized by the broker and
  delivered to the persistent authority over a bounded same-uid private
  input-source IPC (not `ctl.sock` synthetic injection); authority focus/WM/
  lock routing, D34 physical held semantics, exact output restoration across
  worker SIGKILL, broker disconnect/restart, lock-only input isolation,
  lock-client loss fail-closed behavior, and bounded FD/RSS all hold; existing
  default/host and guest courts remain green after the guest initramfs change.

## Record: working tree on `81a9764` (D51: bounded accelerated-to-software presenter fallback preserving client connections, scene, input and lock state)

- **Scope and non-claims:** accelerated -> software fallback only; both are
  headless 320×240 XRGB8888 workers and "accelerated" is still Mesa
  llvmpipe/surfaceless EGL (non-default `accelerated-gl` feature), **not
  hardware acceleration**, no DRM/KMS/physical scanout, no physical input/seat
  manager, no production PAM/lock authentication, no automatic re-promotion
  to accelerated, no Hyprland fallback and no guest fallback target. No new
  crates; `Cargo.lock` unchanged; authority boundary 10/10 plus feature clippy
  clean.
- **Implementation summary:** pure policy/state machine
  `src/core/presenter.rs` (`PresenterMode` neutral enum + re-export,
  `FALLBACK_MAX_CONSECUTIVE_FAILURES=3`, startup-failure immediate,
  runtime 3-consecutive-failure fallback, reset only on verified Running
  restoration, one-way no-flap), 6 unit tests; supervisor wiring in
  `src/session/mod.rs` (`handle_worker_failure` decision before core
  `WorkerFailed`, `on_worker_running` on restoration completion, current
  presenter used by `spawn_worker`/status, `fallback_spawns`, bounded
  test-only hook `--test-presenter-fail MODE[:KIND][:COUNT]` and ctl
  `test-presenter-fail SPEC|none` with strict parser, closed journal
  `presenter_fallback`, status `presenter_preferred`, `presenter_transitions`,
  `presenter_failures`, `fallback_threshold=3`, `fallback_used`,
  `fallback_reason`, `fallback_epoch`, `fallback_spawns`, `test_presenter_fail`);
  core journal/status schema; `src/main.rs` `--presenter
  software|accelerated|auto|guest` and hook flag; accelerated worker parity
  for lock/WM/layer `Scene`/`SceneArena` transactions and authority-configured
  theme background (`src/backend/gles_worker.rs`); `tests/common/mod.rs` launch
  helpers; new `tests/fallback.rs` (4 default tests, no feature) and
  `tests/fallback_court.rs` (6 feature-gated ignored scenarios with real
  unmodified foot/waybar); new `./lab/run fallback-court`
  (`PIKES_FALLBACK_COURT_TIMEOUT=600`, release, `--features accelerated-gl`,
  artifacts `lab/artifacts/fallback-court-*`); docs contracts §27/D51 etc.
- **Commands and results (fresh bounded lab, image
  `pikes-lab-omarchy:4.6.3-2026-12-20-m3-layer`, 4 GiB/0
  swap/2 CPU/256 PIDs, offline, uid 1000):**

  | Command | Result | Notes | Artifacts |
  |---|---|---|---|
  | `./lab/run doctor` | **PASS** | 4 GiB RAM, 0 swap, 2 CPU, 256 PID, no `/dev/kvm`, image pin/rustc 1.100.1/no python | `doctor-1798256564` |
  | `./lab/run fmt-fix` / `fmt` | **PASS** | repo writable format then check | `fmt-fix-1798256565`, `fmt-1798256566` |
  | `./lab/run clippy` | **PASS** | default all-targets `-D warnings` | `clippy-1798256567` |
  | `./lab/run test` | **PASS** | **199 passed + 11 ignored**, 23 s, peak 74,756,096 B, `oom_kill=0` | `test-1798256575` |
  | `./lab/run faults` | **PASS** | **101/101 copy + 101/101 arena**, 2 s, peak 24,150,016 B | `faults-1798256598` |
  | `./lab/run fallback-court` | **PASS 6/6** | feature accelerated-gl release; 5 s, peak 247,259,136 B, `oom_kill=0` | `fallback-court-1798256614` |
  | `./lab/run gl-seam` | **PASS** | accelerated-gl clippy + 1 GL lib + 1 `egl_probe` + 10 boundary + 5 release `accelerated_gl` (101/101 recoveries, exact oracle, stale/dup one-shot), 22 s, peak 533,319,680 B | `gl-seam-1798256619` |
  | `./lab/run seam` | **PASS** | accelerated-seam clippy + 1 probe + 10 boundary, 8 s | `seam-1798256641` |
  | `./lab/run app-court` | **PASS 2/2** | real foot idle/active recovery unchanged | `app-court-1798256653` |
  | `./lab/run wm-court` | **PASS 2/2** | real foot minimal WM unchanged | `wm-court-1798256654` |
  | `./lab/run layer-court` | **PASS 2/2** | real waybar+foot theme/layer unchanged | `layer-court-1798256655` |
  | `./lab/run lock-court` | **PASS 4/4** | software lock scenarios unchanged | `lock-court-1798256656` |
  | `./lab/run faults-extended --shard 0 --shards 100 --debug` | **PASS 1000/1000** | bounded headless smoke (7 courts, 9.75 s) | `faults-extended-1798256664` |
  | `./lab/run faults-extended --suite wm --shard 0 --shards 100 --debug` | **PASS 1000/1000** | bounded WM smoke (7 courts, 12.67 s) | `faults-extended-1798256674` |
  | `./lab/run drm-session-court --count 2 --max-seconds 60` | **PASS** | synthetic QEMU TCG/VKMS writeback oracle (not physical), 2 recoveries/5 frames, guest wall 5 s, TCG kill->verified 185..199 ms | `drm-session-court-1798256695` |
  | `./lab/run bench` | **NOT RUN** | steady-state authority/software hot path unchanged; only failure-time supervision/status and feature-gated GL scene/background handling changed | — |
  | full 100,000-recovery headless+WM campaign | **NOT RUN** | supervisor state machine changed; bounded 1000/1000 headless + WM debug shards and 101x2 faults ran; full campaign remains a separate gate | — |

- **Fallback matrix and counters (all fresh `fallback-court-1798256614` inner
  artifacts):**

  | Scenario (artifact) | Injection / failure sequence | Mode transition / counters | Connection/scene/input/lock proof |
  |---|---|---|---|
  | Baseline + single kill + stale completion (`fallback-court-baseline.txt`) | real foot under accelerated; 1 SIGKILL; armed `before_completion_stale_epoch` on replacement | mixed | epoch 1->2, `fallback_used=0`, `transitions=0`, `presenter_failures=1`, `stale_rejected=1`, `duplicates_ignored=0`; connection `1`/PID unchanged; accelerated pixel hash restored then typed post hash in 397 ms |
  | Initial startup/readiness fallback (`fallback-court-startup-failure.txt`) | first accelerated spawn exits before Ready (`accelerated:exit_start:1`) | epoch 2, `fallback_reason=startup_failure`, `failures=1`, `transitions=1`, `workers_spawned=2`, `fallback_spawns=1`, `restarts=1` | waybar panel key `1:3` + foot key `2:5`, connections `1,2` unchanged, usable `0,24,320,216`, theme `1a1b26`/file, exact panel regions, typed proof `abc`, one journal `presenter_fallback`, 212 ms |
  | Replacement startup failures with connected panel+terminal (`fallback-court-replacement-startup-failure.txt`) | real waybar+foot under accelerated; kill + two `exit_start` replacement failures | epoch 4, `failures=3`, `transitions=1`, `workers_spawned=4`, `fallback_spawns=1`, `restarts=3` | connections `1,2` and PIDs unchanged, layout/theme/usable area retained, accelerated pre hash `0x5bf941888da4cb10` == software restored hash exact, post typing hash `0xabcd7f7d43982243`, proof `abc,d`, 628 ms |
  | Runtime repeated failures + software failure bound (`fallback-court-runtime-failure.txt`) | real foot active; kill accelerated, kill paused `before_ready_pause` replacement during recovery, refuse next accelerated spawn; later software hook 4 spawn refusals | epoch 4, `fallback_reason=consecutive_failures`, `failures=3`, `threshold=3`, `transitions=1`, `fallback_spawns=1`, `workers_spawned=3`; then degraded `restarts 3->7`, `consecutive_failures=5`, `worker_pid=0` | connection `1`/PID unchanged; accelerated pre hash `0x9b1434513489d999` == software restored hash exact; typing continues `abc->d`; no re-promotion, clients retained, 922 ms |
  | Locked fallback + unlock + locked software degradation (`fallback-court-locked-fallback.txt`) | real foot hidden under trusted lock; kill accelerated + two refused spawns while locked; second lock then software hook 4 refusals | locked fallback epoch 4, `failures=3`, `transitions=1`, `fallback_spawns=1`; second degrade bounded `consecutive_failures=5`, transitions stays 1 | lock pixels hash `c1f6817258a23325` restored exact `equal=true`; output monitor allowed lock/blank only, `forbidden=0` (samples 15/invalid 138 and 1/327); input lock-only proof, terminal proof unchanged; unlock restores ordinary hash and `abc,d`; locked software degrade stays `lock_phase=locked`, `locked=1`, connections `1,2,3` unchanged, no ordinary leak, 646 ms |
  | Lock-engagement failure (`fallback-court-lock-engagement-fallback.txt`) | paused unlocked frame (`after_import_pause`) fenced by lock request; three refused accelerated spawns during engagement | epoch 2->6, `fallback_reason=consecutive_failures`, `streak_failures=3`, `preferred_failures=4`, `transitions=1` | `engaging`, `locked=1` (authority lock active), `lock_surfaces=0`, secure blank restored exact; monitor allowed blank/lock plus legacy ordinary only epoch<=2, `forbidden=0` (85 samples); then lock handshake exact lock hash `c1f6817258a23325`; unlock restores ordinary (`0x029c0a9dba38f476`), proof `abc,xe`, connections `1,2` unchanged, 520 ms |

- **Default-suite details (`test-1798256575`):** **199 passed + 11 ignored** =
  84 lib (incl. 6 new `core::presenter` unit tests) + 10 `app_protocol` +
  10 `authority_boundary` + 14 `bench` + **4 new `fallback`** + 1 `faults` +
  8 `hostile` + 7 `input` + 5 `input_source` + 22 `integration` + 4 `journal`
  + 5 `layer_shell` + 13 `session_lock` + 12 `wm`; ignored: 2 `app_terminal`,
  1 `faults_extended`, 2 `layer_court`, 4 `lock_court`, 2 `wm_court` (11). The
  new `tests/fallback.rs` (no accelerated feature) covers software status and
  single-kill non-fallback, bounded software hook degradation with
  `workers_spawned=0`/`presenter_failures=5`/becomes degraded, strict bounded
  spec parser, and `--presenter auto` resolving to software without the
  feature. Feature clippy + GL/boundary tests ran in `gl-seam`, and
  `tests/fallback_court.rs` compiles with no warnings under
  `--features accelerated-gl` release.
- **Stale/retired and lock safety:** fallback uses the existing failure epoch
  advance + D49 quarantine; `fallback-court` asserts
  `stale_rejected=0`/`duplicates_ignored=0` in fallback scenarios except the
  explicit accelerated stale-completion baseline where exactly one stale
  completion is rejected (`stale_rejected=1`), `gl-seam` re-proves the
  accelerated duplicate/stale one-shot matrix and 101 recoveries, and the
  lock monitors prove no ordinary frame is published across lock fallback,
  lock engagement fallback and locked software degradation. Exact normalized
  oracle: both presenters XRGB8888 alpha `0xFF`, accelerated/software byte
  equality verified for solid lock, theme panel+terminal and terminal frames;
  no alpha/format normalization difference was needed or observed.
- **What this record proves:** in the bounded headless lab, a persistent
  authority can start with `--presenter accelerated` (llvmpipe software-GL),
  render real unmodified foot/waybar (including WM/theme/lock scenes), and on
  immediate startup/readiness failure or three consecutive runtime/recovery
  failures switch once to the software worker while keeping every client
  connection/ID/PID, exact scene pixels, WM/layer/theme/exclusive layout,
  input, callbacks/releases and authority-owned lock fail-closed state intact;
  normal single-crash accelerated recovery stays accelerated and stale
  accelerated completions are rejected; software failure after fallback is
  bounded/degraded with clients retained; `--presenter auto`/software behavior
  remains compatible; existing 101×2 faults, 1000/1000 headless+WM bounded
  shards, real app/WM/layer/lock courts, gl-seam/seam and guest synthetic
  session court remain green after the supervisor state-machine change.
- **Honest remaining gaps:** llvmpipe software-GL only (no hardware/DRM/
  physical GPU/R2/R3, no scanout); no automatic re-promotion to accelerated;
  guest presenter has no fallback; quarantine-full fallback refusal is covered
  by D49 tests rather than a dedicated fallback court; full 100,000 campaign
  and bench are NOT RUN (reasons above); no physical seat/input, production
  seat manager, PAM/credential handling or Omarchy/Hyprland fallback.

## Record: working tree on `3405a85` (M1.5 native Omarchy adapter, real Quickshell 0.3.2 shell slice and end-to-end desktop recovery court)

- **Scope:** real Quickshell 0.3.2-1 installed in the pinned lab image (Arch
  snapshot 2026/12/20) running the Pikes-authored minimal QML slice
  `lab/omarchy-slice/shell.qml`, plus the native `pikes omarchy-adapter`
  process, two real unmodified `foot 1.29.0-2` terminals and the production
  Pikes authority with `--wm --theme` and fail-closed session lock. This is
  **not** a full Omarchy/Hyprland emulator or the fixture `shell/shell.qml`
  plugin host; see `docs/contracts.md` §28 and D52 for the exact supported
  subset and non-claims.
- **Image/package pin (fresh):** `./lab/run image` built
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell` id
  `sha256:6d8af2364b78cb2f99ea2b384d88fe053f212f5201ff28bfe2a16c8109ad9356`,
  artifact `image-1798257119`; 358 packages (`packages_sha256`
  `6211d54da216e8d03b68b70bc39cf00be726f9770865f53c580e8f9b8c553c2e`), **no
  python** (package check 0 matches); added `quickshell 0.3.2-1` (banner
  `Quickshell 0.3.2 (revision , distributed by Arch Linux)`, QML dir
  `/usr/lib/qt6/qml/Quickshell`), Qt `qt6-base 6.12.1-2`,
  `qt6-declarative 6.12.1-1`, `qt6-wayland 6.12.1-1`, `qt6-svg 6.12.1-1`,
  `pam 1.7.3-1`, `polkit 128-2` (+ pipewire/xcb/jemalloc/cpptrace transitive
  package closure; no new Cargo crates, `Cargo.lock` unchanged). Omarchy
  fixture and commit unchanged (`v4.6.3`, `470ba00c…`). `./lab/run doctor`
  PASS (`doctor-1798257998`) verifies the new tag/id, quickshell
  version/banner/QML dir, no python, foot/waybar/Omarchy fixture and all
  isolation/cgroup checks.
- **What changed:** `src/omarchy.rs` (new typed bounded adapter + JSON
  state/event protocol + unit tests), `src/main.rs`/`src/lib.rs`
  (`omarchy-adapter` subcommand), `src/session/mod.rs` (three theme colors,
  bounded xdg title/app_id, `omarchy-state`/`omarchy-workspace`/`omarchy-focus`
  ctl commands, status fields), `src/session/wayland.rs` (bounded
  set_title/set_app_id), `tests/common/mod.rs` (WmFixtureClient
  set_title/set_app_id), `tests/omarchy_adapter.rs` (3 default tests),
  `tests/omarchy_court.rs` (ignored end-to-end court),
  `tests/authority_boundary.rs` (11th adapter neutrality/no-exec check),
  `lab/omarchy-slice/shell.qml`, `lab/manifest.env`, `lab/run`
  (`omarchy-court`, `omarchy` alias, doctor quickshell checks),
  `lab/image.lock`, `lab/image-packages.lock`, docs. No authority boundary
  violation: new authority code stays renderer/DRM/EGL/GBM/seat-neutral and
  non-blocking; the adapter process has no renderer tokens, no `Command`/
  process spawn and no `unsafe`.
- **Executed commands and results (all inside bounded Docker lab, offline
  execution, serialized so shared Cargo target is not raced):**

| Command | Result | Notes / artifact |
|---|---|---|
| `./lab/run image` | **PASS** | `m1.5-quickshell`, id `sha256:6d8af236…`, 358 pkgs, 0 python; `image-1798257119` |
| `./lab/run doctor` | **PASS** | image id/pins, `quickshell=0.3.2-1`, QML=yes, no python, isolation/cgroup; `doctor-1798257998` |
| `./lab/run fmt-fix` / `fmt` / `clippy` | **PASS** | `fmt-fix-1798257998`, `fmt-1798257999`, `clippy-1798258000` |
| `./lab/run test` | **PASS** | **208 passed + 12 ignored** (89 lib incl. 5 adapter unit tests, 10 app_protocol, 11 authority_boundary incl. new adapter check, 14 bench, 4 fallback, 1 faults, 8 hostile, 7 input, 5 input_source, 22 integration, 4 journal, 5 layer_shell, 3 omarchy_adapter, 13 session_lock, 12 wm; 23 s, peak 76,451,840 B, `oom_kill=0`); `test-1798258023` |
| `./lab/run faults` | **PASS** | **101/101 copy + 101/101 arena** (`faults-1798258051`) |
| `./lab/run app-court` | **PASS** | 2/2 (`app-court-1798258053`) |
| `./lab/run wm-court` | **PASS** | 2/2 (`wm-court-1798258054`) |
| `./lab/run layer-court` | **PASS** | 2/2 (`layer-court-1798258055`) |
| `./lab/run lock-court` | **PASS** | 4/4 (`lock-court-1798258055`) |
| `./lab/run omarchy-court` | **PASS** | 1/1 end-to-end (see below; `omarchy-court-1798258057`) |
| `./lab/run fallback-court` | **PASS** | 6/6 (`fallback-court-1798258058`, release accelerated-gl) |
| `./lab/run faults-extended --shard 0 --shards 100 --debug` | **PASS** | bounded headless smoke **1000/1000**, wall 9,732 ms, peak 30,666,752 B, `oom_kill=0`; `faults-extended-1798258061` |
| `./lab/run faults-extended --suite wm --shard 0 --shards 100 --debug` | **PASS** | bounded WM smoke **1000/1000**, wall 12,494 ms, peak 34,291,712 B, `oom_kill=0`; `faults-extended-1798258071` |
| `./lab/run drm-session-court --count 2 --max-seconds 60` | **PASS** | short synthetic QEMU TCG/VKMS guest court (not physical GPU/R2/R3): seed 20261225, 2 recoveries, 5 verified frames, oracle exact 640x480, guest wall 5 s, container 6 s; `drm-session-court-1798258084` |
| `./lab/run seam` / `gl-seam` / `bench` | **NOT RUN** | shared composer/worker and steady-state hot path unchanged; reason recorded in D52/§28 |
| full 100,000-recovery headless/WM campaigns | **NOT RUN** | recovery state machines/ownership not materially changed (only bounded title/theme state + ctl/adapter); 101x2 faults + 1000/1000 headless & WM smokes + new courts ran; full campaign remains a separate gate |

  *(Note: an intermediate parallel invocation of `drm-session-court` during
  this session failed at guest probe because two concurrent Cargo builds shared
  `/lab/target`; the serialized rerun above passed. Heavy lab jobs must stay
  serialized as AGENTS.md requires.)*
- **End-to-end court evidence (`omarchy-court-1798258057`, inner
  `omarchy-court-quickshell-desktop-recovery.txt`, adapter JSONL and
  quickshell out/log copied into the artifact directory):**
  - shell process = real `quickshell` (`Quickshell 0.3.2 (revision ,
    distributed by Arch Linux)`), `shell_pid=17`, QML slice
    `lab/omarchy-slice/shell.qml`; adapter process = `pikes omarchy-adapter
    --watch`, `adapter_pid=23`, protocol 1; `10` state lines and `17` diff
    event lines in the bounded adapter log.
  - real panel layer: namespace `pikes-omarchy-slice` (len 19), key `1:2`,
    layer top, anchors top|left|right, `0,0,320,24`, exclusive zone 24,
    usable area `(0,24,320,216)`; theme from pinned
    `/usr/share/omarchy/themes/tokyo-night/colors.toml` (`#1a1b26` background,
    `#a9b1d6` foreground, `#7aa2f7` accent). Exact theme band + active
    workspace accent block + status chip foreground + empty root background
    verified. Panel band hashes: empty `0x8d6287e72ac30a4e`, t1 focus
    `0x49a9d679dfb1dd11`, t2 focus `0x5f4fc048fc11280b`, workspace 2
    `0x638044680358f0c5`; returning focus via Alt+h or adapter `--focus next`
    returned the exact earlier band bytes.
  - two real unmodified `foot 1.29.0-2` terminals (`-T pikes-t1`/`pikes-t2`,
    `-a pikes.foot`) tiled 160x216 at y=24; adapter reflected `appId=pikes.foot`,
    titles, focus and both windows; PTY proofs: t1 `cd`; t2
    `ab,ef,gh,ij,kl,mn` across initial typing, focus switching, workspace
    switch, Quickshell pointer click, idle/active/locked worker kills and
    unlock. A real synthetic pointer click on the Quickshell workspace block
    routed pointer focus to panel key `1:2`, switched workspace through QML
    `MouseArea` -> `Quickshell.execDetached` -> adapter -> authority, and
    restored focus to t2 with exact panel band.
  - connections `1,2,3` (Quickshell + two foot) unchanged across idle and
    active worker kills; `1,2,3,4` with lock fixture during lock; shell pid 17,
    adapter pid 23 and foot pids 24/47 unchanged (no reconnect/restart);
    adapter state consistent and lock truthful; adapter workspace/focus
    commands rejected while locked (`err locked`).
  - recovery matrix: idle worker SIGKILL epoch 1->2 restored exact pre-kill
    desktop bytes (`0xb39127e6726be74b`); active `restore_pause` paused epoch 3
    + replacement SIGKILL epoch 4 restored exact previous frame
    (`0x3581000d573e4e60`); lock client full-screen scene
    (`0xc1f6817258a23325`) exact and restored after worker kill epoch 4->5;
    unlock restored exact pre-lock desktop bytes and panel band; post-recovery
    typing worked at every stage; panel band byte-identical after terminal
    typing. `idle_detect_us=0` (kill observed immediately), `idle_recover_us=
    2285`, `active_detect_us=2402`, `active_recover_us=27243`; authority FD
    baseline 21 -> max 23, RSS baseline 7528 -> max 8012 KiB; elapsed 968 ms;
    clean teardown reaped shell, adapter, both foot processes and authority/
    worker.
- **Human-readable demonstration summary:** with real Quickshell 0.3.2 and
  two real terminals connected, killing the compositor's presentation worker
  (idle, paused mid-restoration, or while the session was locked) left the
  shell, adapter, terminal PIDs and every Wayland connection unchanged; the
  first recovered frame matched the pre-kill desktop (or lock) byte-for-byte;
  workspace/focus/theme/lock state stayed consistent in the adapter and
  Quickshell panel; and typing continued in the same PTY after every recovery
  and after unlock.
- **Honest remaining gaps / unverified:** the slice is a Pikes-authored
  minimal QML bar, not the fixture Omarchy `shell.qml`/plugins; adapter supports
  only the closed state/workspace/focus subset (no close/drag/exec/Hyprland IPC);
  no `omarchy-shell` IPC/`applyTheme`/lock plugin/PAM UI/notifications/tray/
  portal/idle/capture/wallpaper; no live theme switch or theme assets; no
  hardware GPU/DRM/KMS/scanout, physical input/seatd/logind/VT or production
  seat manager; no multi-output/fractional scaling; Quickshell package prints
  a non-fatal Qt 6.12.0-vs-6.12.1 build warning (pinned-image observation);
  `seam`/`gl-seam`/`bench`, full 100k campaigns and heavyweight guest DRM
  courts (`drm-court`/`drm-smithay-seam`/`drm-wb-crash`) NOT RUN for reasons
  above.

## Record: working tree on `9b0bc15` (pre-RC hardening: trusted input-source replacement, lab-hooks compile-out, presenter failure-rate budget, module extraction and footprint measurement; D53–D55)

- **Scope and code state:** HEAD `9b0bc15` plus working-tree changes (no
  history rewrite, no new Cargo crate, `Cargo.lock` unchanged, no Python
  anywhere). Adds default-fail-closed trusted input-source broker identity with
  bounded pending handshake slots and identity+hello-before-swap ordering;
  non-default `lab-hooks` Cargo feature compiling out synthetic input/fault
  hooks and test-only flags; fixed-ring presenter failure-rate budget
  (5 failures/60 s, ring 8) across successful restorations; extraction of
  authority responsibilities into `src/session/{control,status,input_source,
  trust,lock_auth,hooks,in_process,snapshot}.rs` (mod.rs 9065 -> 6719 lines);
  `./lab/run footprint` production default release (no hooks) measurement with
  separate stripped deployment copy. Still software headless/llvmpipe lab only;
  no production PAM/login, no physical input/seatd/logind/libseat/VT/production
  seat manager, no GPU/DRM/KMS/physical scanout, no Omarchy/Hyprland fallback,
  no LLM/model runtime.
- **Executed commands and results (all inside bounded offline Docker lab;
  heavy jobs serialized, fresh artifacts under `lab/artifacts/`):**

| Command | Result | Notes / artifact |
|---|---|---|
| `./lab/run doctor` | **PASS** | cgroup/id/image/Omarchy/Quickshell/foot/waybar/no-python/isolation checks; `doctor-1798289123` |
| `./lab/run fmt-fix` / `fmt` | **PASS** | `fmt-fix-1798289367`, `fmt-1798289368` |
| `./lab/run clippy` (default, no features) | **PASS** | production/no-hooks compile+clippy `-D warnings`; `clippy-1798289369` |
| `cargo clippy --features lab-hooks` / `lab-hooks,lock-fixture` via lab shell | **PASS** | feature clippy both exit 0; `shell-1798289373`, `shell-1798289378` |
| `./lab/run build` (default no features) | **PASS** | production debug build; `build-1798289382` |
| `./lab/run test` (`--features lab-hooks`) | **PASS** | **216 passed + 0 failed + 12 ignored** (93 lib incl. 9 presenter + trust test, 10 app_protocol, **13 authority_boundary**, 14 bench, 4 fallback, 1 faults, 8 hostile, 7 input, **7 input_source**, 22 integration, 4 journal, 5 layer_shell, 3 omarchy_adapter, 13 session_lock, 12 wm; ignored 2 app_terminal, 1 faults_extended, 2 layer_court, 4 lock_court, 1 omarchy_court, 2 wm_court); `test-1798289384` |
| `./lab/run faults` | **PASS** | **101/101 copy + 101/101 arena**; `faults-1798289427` |
| `./lab/run app-court` | **PASS** | 2/2; `app-court-1798289429` |
| `./lab/run wm-court` | **PASS** | 2/2; `wm-court-1798289430` |
| `./lab/run layer-court` | **PASS** | 2/2; `layer-court-1798289430` |
| `./lab/run lock-court` | **PASS** | 4/4 (`lock-fixture,lab-hooks`); `lock-court-1798289431` |
| `./lab/run fallback-court` | **PASS** | **7/7** incl. new failure-rate scenario (`accelerated-gl,lab-hooks`, release); `fallback-court-1798289435` |
| `./lab/run omarchy-court` | **PASS** | 1/1 end-to-end (`lock-fixture,lab-hooks`); `omarchy-court-1798289441` |
| `./lab/run faults-extended --shard 0 --shards 100 --debug` | **PASS** | bounded headless smoke **1000/1000**, wall 9,856 ms; `faults-extended-1798289467` |
| `./lab/run faults-extended --suite wm --shard 0 --shards 100 --debug` | **PASS** | bounded WM smoke **1000/1000**, wall 12,658 ms; `faults-extended-1798289477` |
| `./lab/run seam` | **PASS** | accelerated-seam clippy/probe/boundary 13/13; `seam-1798289452` |
| `./lab/run gl-seam` | **PASS** | accelerated-gl,lab-hooks clippy + GL/egl/boundary + release accelerated_gl 5/5 (101/101 recoveries; lab-only `--test-presenter-failure-budget 200:60000` in the 101-recovery court); `gl-seam-1798289490` |
| `./lab/run drm-session-court --count 2 --max-seconds 60` | **PASS** | short synthetic QEMU TCG/VKMS guest court (not physical GPU/R2/R3): seed 20261225, 2 recoveries, 5 verified frames, oracle exact 640x480, guest wall 5 s, binary sha `80643643…`; `drm-session-court-1798289340` |
| `./lab/run seat-court --count 2 --max-seconds 200` | **PASS** | guest-local virtual uinput/evdev seat court (not physical/seatd/logind/VT): seed 20261225, count 2, phases 3 overlap/wm/lock isolation/recovery/broker restart PASS, guest wall 5 s, binary sha `81b09f84…`; `seat-court-1798289350` |
| `./lab/run footprint` | **PASS** | production default release (no features, `debug=1`): unstripped **26,236,808 bytes**, stripped **2,395,000 bytes** (saved 23,841,808), `ldd` only `linux-vdso.so.1`/`libgcc_s.so.1`/`libc.so.6`/`ld-linux-x86-64.so.2`, deps **64 normal / 70 all-edge** unique crates, all checked hook strings **ABSENT**, `--test-presenter-fail` **rejected_unknown_argument**, ctl `synthetic-key` → `err unknown command`, ready/no-client authority RSS **4124 KiB**; `footprint-1798289443` |
| `./lab/run bench` | **NOT RUN** | presenter failure-rate policy is off the frame hot path (only failure/restoration transitions); input-source/pending are off steady-state presentation; worker fault compile-out adds no steady-state work in default production (lab-hooks bench code path unchanged). Not a performance claim. |
| full 100,000-recovery headless/WM campaigns | **NOT RUN** | supervisor/presenter/input paths changed; bounded 1000/1000 headless + WM smokes, 101x2 faults court, 7/7 fallback court and guest courts cover the diff; full campaign remains a separate gate. |

- **Input auth / replacement matrix (`tests/input_source.rs` 7/7,
  `input_source_pending`/`input_source_policy`/`input_source_trusted_sources`):**
  default no `--trusted-input-source` → socket bound but every connection
  rejected (`input_source_policy=none`, accepted=0, connected=0); configured
  allowlist matching test executable → active broker attaches and delivers;
  same-uid different-executable probe (`pikes input-source-probe`) rejected at
  accept with active broker name/accepted/disconnects unchanged and active input
  still delivered; configured allowlist not matching test executable → valid
  hello from same-uid test process rejected; stalled pending connection timeout
  (2 s) leaves active source connected/working; malformed/partial pending and
  bounded pending slots (MAX=2) reject excess without displacing active; valid
  trusted replacement swaps only after hello, releases old held key through
  focused client (`key A released` + `keys_down=0`), increments accepted/
  disconnects, preserves connection; lock isolation/loss/worker-kill tests
  unchanged and pass. Same-uid bad-uid integration case is not creatable
  unprivileged; unit tests in `src/session/trust.rs` cover uid/pid/empty/
  nonexistent allowlist fail-closed behavior. Documented TOCTOU limit: same-uid
  allowed executable/PID reuse is inside the executable trust boundary.
- **Hook compile-out / production verification:** static guards in
  `tests/authority_boundary.rs` (13/13) assert `default = []`, non-default
  `lab-hooks`, cfg-gated `session::hooks` module + types + control dispatch,
  cfg-gated worker fault state/constants, cfg-gated CLI flags/probe, and no
  hook literals in production dispatch/status/input-source modules. Runtime
  production release checks from `footprint-1798289443`: no distinctive
  synthetic/fault/worker-fault strings (`synthetic-key`, `synthetic-modifiers`,
  `synthetic-pointer`, `arm-fault`, `arm-output-fault`, `release-fault`,
  `test-presenter-fail`, `test-presenter-failure-budget`,
  `test-quarantine-hold`, `restore_pause`, `recv_pause`,
  `before_completion_pause`, `before_completion_stale_epoch`) in the default
  release binary; `pikes session --test-presenter-fail ...` returns
  `unknown session argument`; ctl `synthetic-key` returns `err unknown
  command`. Lab commands (`test`, `faults`, `faults-extended`, `bench`,
  `app-court`, `wm-court`, `layer-court`, `lock-court`, `fallback-court`,
  `omarchy-court`, `gl-seam`, guest `drm-session-court`/`drm-wb-crash`/
  `seat-court` scripts) explicitly enable required features including
  `lab-hooks`; `./lab/run build` and default `clippy` compile without any lab
  feature. Direct `cargo test` without `--features lab-hooks` compiles but does
  not provide the hook runtime for hook-dependent integration/court tests;
  documented in README/§29.
- **Presenter failure-rate budget results:** unit tests cover rare isolated
  crashes (1 failure stays accelerated), rapid restore→crash cycles (failure 5
  within 60 s triggers `failure_rate`), slow failures separated by > window
  (12 failures stay accelerated), inclusive boundary (age == window counts),
  fixed ring overwrite (capacity 8, no growth), and existing startup/3-
  consecutive/one-way no-flap rules (9 unit tests). `fallback-court` scenario
  7 (`fallback-court-1798289435`, artifact `failure-rate-budget`) ran 5
  SIGKILL→successful accelerated restoration→client commit cycles in 336 ms:
  failures_in_window=5, window=60000, budget=5, fallback_reason=failure_rate,
  fallback_epoch=6, transitions=1, accepted connection/active id unchanged,
  post-fallback software kill stayed software with preferred_failures=5 and no
  flap. Default accelerated single-kill court (`accelerated_gl.rs`) remains on
  accelerated; the 101-recovery accelerated court uses lab-only
  `--test-presenter-failure-budget 200:60000` so its rapid intentional kills
  test recovery invariants without the default rate rule (production defaults
  fixed 5/60 s).
- **Module extraction line counts (before -> after):** `src/session/mod.rs`
  **9065 -> 6719**; new `status.rs` 815, `input_source.rs` 664, `hooks.rs` 403
  (cfg), `in_process.rs` 339, `lock_auth.rs` 261, `snapshot.rs` 190,
  `control.rs` 92, `trust.rs` 89; existing `wayland.rs` 1992. Boundary test
  enforces ≤7000 lines and module presence. No public API/session behavior
  change; unit tests remain passing.
- **Footprint / budgets:** see `docs/architecture-budget.md` and
  `footprint-1798289443`: deployment artifact is the stripped **2.40 MB** copy,
  not the **26.24 MB** debug-info release binary (older `25.87 MB` figure was
  unstripped debug-info). Release profile keeps `debug = 1` for lab
  diagnostics; stripping is explicit in `./lab/run footprint`. Fresh authority
  RSS in courts: omarchy baseline 7684 -> max 8168 KiB
  (`omarchy-court-1798289441`); ready/no-client baseline 4124 KiB
  (`footprint-1798289443`). Architectural budgets documented (zero blocking
  worker ops, zero renderer/GPU deps in core/session, bounded queues/rings,
  zero LLM dependency, no per-frame presenter work/idle-wakeup regression,
  hook compile-out, compartmentalized adapters/fixtures) with static guards.
- **Docs updated:** `docs/contracts.md` §6/§26/§27/§29,
  `docs/decisions.md` D53–D55 (+D49 historical footprint annotation),
  `docs/architecture-budget.md` (new), `README.md`,
  `docs/compatibility.md`, `docs/upstreams.md`, this record.
- **Remaining unverified / honest non-claims:** no production PAM/login or
  credential verification in authority; no physical input/seatd/logind/libseat/
  VT or production seat manager (seat court is guest-only virtual uinput/evdev);
  no GPU/DRM/KMS/physical scanout or hardware acceleration (accelerated is
  llvmpipe software-GL); no Omarchy/Hyprland shell fallback or full shell
  compatibility; no runtime LLM/model integration; `bench`, full 100k recovery
  campaigns, heavyweight guest DRM courts (`drm-court`/`drm-smithay-seam`/
  `drm-wb-crash`) NOT RUN (stated reasons); stripped artifact measurement uses
  a copy in lab tmpfs, not yet an install/packaging target.

## Record: working tree on `5f08960` (P0 safe session-supervisor with fresh-session fallback/rollback, locked/uncertain auth-required policy and contract-only Hyprland handoff; D56)

- **Scope and code state:** HEAD `5f08960` plus working-tree changes (no
  history rewrite, no new Cargo crate, `Cargo.lock` unchanged, no Python
  anywhere, no host/login configuration changes). Adds a separate bounded
  session-supervisor process (`pikes session-supervisor`, argv0 alias
  `pikes-session`) with pure deterministic policy in
  `src/core/session_supervisor.rs`, IO/process glue in `src/supervisor.rs`,
  bounded `lab-hooks`-only authority exit hook
  `--test-session-exit-after-status N` (compiled out of production), default
  policy/integration tests, a POSIX sh contract fixture
  `lab/session-supervisor-fixture.sh`, the executable contract court
  `tests/session_fallback_court.rs` and `./lab/run session-fallback-court`.
  Supervisor is separate from authority/frame/input paths, modifies no
  login/PAM/seat/DRM configuration, uses no LLM/model and never fakes Hyprland.
  Retrospective positioning note in docs: Arcan (2017) Crash-Resilient Wayland
  Compositing is prior art; Pikes does not claim invention of compositor crash
  recovery.
- **Executed commands and results (all inside bounded offline Docker lab;
  heavy jobs serialized except one documented cargo-lock contention, fresh
  artifacts under `lab/artifacts/`):**

| Command | Result | Notes / artifact |
|---|---|---|
| `./lab/run doctor` | **PASS** | cgroup/id/image/Omarchy/Quickshell/foot/waybar/no-python/isolation; `doctor-1798289916` |
| `./lab/run fmt-fix` / `fmt` | **PASS** | `fmt-fix-1798290440`, `fmt-1798290446` |
| `./lab/run clippy` (default, no features) | **PASS** | `clippy-1798290447` (5 s) |
| `cargo clippy --features lab-hooks --all-targets` and `--features lock-fixture,lab-hooks --all-targets` via lab shell | **PASS** | both `-D warnings` green; `shell-1798290458` |
| `./lab/run test` (`--features lab-hooks`) | **PASS** | **236 passed + 0 failed + 19 ignored** (`test-1798290457`, 36 s, peak 1,012,060,160 B, `oom_kill=0`; 109 lib incl. 16 new pure supervisor tests, 10 app_protocol, **14 authority_boundary** incl. new static guard, 14 bench, 4 fallback, 1 faults, 8 hostile, 7 input, 7 input_source, 22 integration, 4 journal, 5 layer_shell, 3 omarchy_adapter, 13 session_lock, **3 new session_supervisor**, 12 wm; ignored 2 app_terminal, 1 faults_extended, 2 layer_court, 4 lock_court, 1 omarchy_court, **7 session_fallback_court**, 2 wm_court) |
| `./lab/run faults` | **PASS** | **101/101 copy + 101/101 arena** (`faults-1798290503`, 2 s, peak 27,852,800 B, `oom_kill=0`) |
| `./lab/run app-court` | **PASS** | 2/2 (`app-court-1798290509`) |
| `./lab/run wm-court` | **PASS** | 2/2 (`wm-court-1798290514`) |
| `./lab/run layer-court` | **PASS** | 2/2 (`layer-court-1798290515`) |
| `./lab/run lock-court` | **PASS** | 4/4 (`lock-court-1798290516`) |
| `./lab/run fallback-court` | **PASS** | 7/7 release (`fallback-court-1798290523`, 17 s) |
| `./lab/run omarchy-court` | **PASS** | 1/1 (`omarchy-court-1798290544`, 2 s) |
| `./lab/run session-fallback-court` | **PASS** | **7/7 contract court** (`session-fallback-court-1798290551`, 4 s, peak 25,833,472 B, `oom_kill=0`; artifacts `session-fallback-court-{healthy-authority,startup-unknown,crash-loop-fallback,locked-lost-refused,fallback-rollback,both-fail,unknown-midrun}.txt`) |
| `./lab/run faults-extended --suite wm --shard 0 --shards 100 --debug` | **PASS** | bounded WM smoke **1000/1000**, wall 12,698 ms; `faults-extended-1798290559` |
| `./lab/run drm-session-court --count 2 --max-seconds 60` | **PASS** | synthetic QEMU TCG/VKMS guest only (not physical GPU/R2/R3): seed 20261225, 2 recoveries, 5 verified frames, oracle exact 640×480, guest wall 5 s, binary sha `7e684c69…`; `drm-session-court-1798290576` |
| `./lab/run footprint` | **PASS** | default release (no features, `debug=1`): unstripped **26,544,136 bytes**, stripped **2,471,384 bytes** (saved 24,072,752), `ldd` only `linux-vdso.so.1`/`libgcc_s.so.1`/`libc.so.6`/`ld-linux-x86-64.so.2`, deps **64 normal / 70 all-edge**, all checked hook strings **ABSENT** incl. `test-session-exit-after-status`, `--test-presenter-fail` and `--test-session-exit-after-status` both `rejected_unknown_argument`, production `session-supervisor --authority /bin/false` exit **3** / outcome **auth_required** / last_lock_state **unknown**, ready/no-client authority RSS **4256 KiB**; `footprint-1798290598` (9 s, peak 451,850,240 B) |
| `./lab/run bench` | **NOT RUN** | supervisor is a separate process; authority steady-state/frame/input/IPC hot path and recovery state machines are unchanged (only a `lab-hooks`-cfg authority exit hook and cfg field were added). Not a performance claim. |
| full 100,000-recovery headless/WM campaigns | **NOT RUN** | supervisor policy is separate from authority recovery state machines; bounded 1000/1000 WM smoke, 101×2 faults, all feature courts and short guest court cover the diff; full campaign remains a separate gate. |
| real Hyprland execution | **NOT RUN (gate OPEN)** | see investigation below; contract court explicitly labeled fixture-only |

- **Supervisor policy (`src/core/session_supervisor.rs`, 16 unit tests):**
  confirmed-unlocked authority failures are counted in a fixed 8-entry ring;
  fewer than 3 failures within 60 s restart the authority fresh; the 3rd
  triggers one fallback attempt if configured, else `auth_required`
  (`fallback_not_configured`). Startup failure/timeout before any valid status,
  failed probe, missing/unknown `lock_phase`, locked/engaging/lost state and
  stale (>2 s) unlocked observation all fail closed (`auth_required`, no
  fallback, no fresh unlocked authority). Fallback start/health failure rolls
  back once to fresh Pikes; rollback failure is terminal `auth_required`/
  `rollback_failed`, no loop/re-entry. Receipt ring bounded at 64; transition
  count kept separate.
- **Contract court scenario matrix (`session-fallback-court-1798290551`, 7/7;
  `court_kind=contract-test`, `real_hyprland=NOT_RUN`):**

| Scenario | Result | Key evidence / wall ms |
|---|---|---|
| 1 healthy authority, no fallback, clean quit | PASS | authority-1 running unlocked, fallback_used=0, outcome `authority_exited_clean`, wall 296 ms |
| 2 startup failure unknown (`/bin/false`, `/nonexistent`) | PASS | exit 3, `auth_required`, `startup_uncertain`, 0 fallback dirs/proof, no retry; 10/15 ms |
| 3 crash-loop unlocked → fresh fallback | PASS | 3 attempts, failures=3, fallback-1 fresh env/runtime/fd proof, ready file, fixture exits clean, outcome `fallback_exited_clean`; 1259 ms |
| 4 locked and lost then authority SIGKILL | PASS | observed locked/lost before kill, exit 3, `session_locked`/`session_lost`, fallback_used=0, no authority-2/fallback dir; 75/180 ms |
| 5 fallback start failure + health timeout → rollback | PASS | fallback attempted, rollback-1 fresh Pikes running unlocked, clean rollback quit, outcome `rollback_exited_clean`, bounded attempts (3/1/1); 1732 ms both subcases |
| 6 both fallback and rollback fail | PASS | exit 3, `auth_required`/`rollback_failed`, transitions=15 ≤ 64, no further dirs/attempts; 535 ms |
| 7 unknown mid-run (dies before status) | PASS | attempt 1 unlocked then exit, attempt 2 exits before socket/status, exit 3 `session_state_unknown`, fallback_used=0, no attempt 3; 187 ms |

- **Fresh-session isolation evidence (scenario 3):** fixture proof
  (`fallback-ran.txt`) recorded fresh `XDG_RUNTIME_DIR=<root>/fallback-1`,
  `HOME`/`cwd=<root>/home-fallback-1`, `env` keys exactly allowlisted (plus
  shell `PWD`/`SHLVL`/`_`), no `DBUS_SESSION_BUS_ADDRESS`/`WAYLAND_SOCKET`/
  `DISPLAY`/`HYPRLAND_INSTANCE_SIGNATURE`/`PAM_RHOST`/`SSH_AUTH_SOCK`, no
  `authority-`/`ctl.sock`/`wayland-0-lock`/`headless-0`/`input.sock` tokens in
  env/fd/cwd proof; fd links only `/dev/null`, private log, fixture proof tmp
  and fixture script; fallback runtime dir contains only `ready` and
  `fixture-session` (no Pikes sockets); rollback-1 (scenario 5) has fresh
  `ctl.sock`/`wayland-0` and a distinct PID from every authority attempt.
- **Real Hyprland availability attempt and blocker
  (`shell-1798289920`):** read-only query inside the bounded container at the
  pinned snapshot: `pacman -Ss '^hyprland$'` returned
  `extra/hyprland 0.57.2-5`; `pacman -Si hyprland` reported 40+ dependencies
  (`aquamarine`, `hyprcursor`, `hyprgraphics`, `hyprland-guiutils`, `hyprlang`,
  `hyprutils`, `hyprwire`, `lua`, `sdbus-cpp`, `xorg-xwayland`, …). It is not
  installed in `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell`; the
  unprivileged `--cap-drop=ALL` container has no `/dev/dri`, no `/dev/input`,
  no `/run/seatd.sock`, no DRM master/logind/VT/host seat; no package install
  or image rebuild was attempted (would require network phase + large image
  growth and still cannot present). Real Hyprland execution remains NOT RUN
  and the gate stays OPEN; the implemented/proven scope is the POSIX sh fixture
  contract supervisor only.
- **Docs updated:** `docs/contracts.md` §30, `docs/decisions.md` D56,
  `docs/compatibility.md`, `docs/architecture-budget.md`, `docs/upstreams.md`
  (Arcan 2017 prior-art note), `README.md`, this record.
- **Remaining unverified / honest non-claims:** no real Hyprland execution,
  no DRM/KMS/seatd/logind/VT/PAM/login integration, no host/login config
  change, no full Hyprland compatibility/emulator, no LLM/model; supervisor
  does not install SIGTERM handlers (external session manager must manage
  process group/teardown; lab court kills bounded child PIDs from private pid
  files on teardown); status sampling is interval-based and fail-closed rules
  are policy not a kernel security boundary; no durable audit/disk log beyond
  the bounded local receipt; `bench` and full 100k campaigns NOT RUN (stated
  reasons).

## Record: working tree on `bbe39d2` (P0 integrated 100,000-recovery extended campaign covering lock, fallback, layer, input-source and Omarchy paths; D57)

- **Scope and code state:** HEAD `bbe39d2` plus working-tree changes (no
  history rewrite, no push, no new Cargo crate, `Cargo.lock` unchanged, no
  Python anywhere, no production authority/worker source change; the only
  source changes are in test/lab/doc files). Adds `--suite integrated` to
  `tests/faults_extended.rs` (seven integrated courts, 100,000 recoveries),
  `FixtureClient::drain_events` in `tests/common/mod.rs` for reading-client
  fixture pacing, lab selection `lab/run`/`lab/manifest.env` (integrated suite
  compiles non-default `lab-hooks,accelerated-gl`; legacy `headless` default,
  `wm` and `all` unchanged). Production builds remain feature-default `[]`,
  lab hooks compiled out. Docs updated: `docs/contracts.md` §11/§31,
  `docs/decisions.md` D57, `README.md`, this record.
- **Campaign design (100,000 recoveries, deterministic, sharded, release,
  fresh artifacts):**

| Court | Recoveries | Seeded new-path coverage and assertions |
|---|---:|---|
| `integrated_lock_cycles` | 15,000 | Lock engage/lock-surface configure-ack-commit/secure blank/locked, idle + active/recovering worker kills, fail-closed exact lock restore, trusted unlock, exact ordinary restore, locked input isolation, stale/duplicate injection rejection, connection identity and accepted counts; exact lock/ordinary pixels and no unlocked/forbidden frame leak |
| `integrated_lock_loss_takeover` | 10,000 | Trusted client loss -> permanent Lost secure state, rejected untrusted/unauthenticated/second-lock requests, authenticated trusted takeover with fresh lock surface + `locked`, worker kills during Lost/takeover, no unlock without auth, exact ordinary restore after authorized unlock, connection/count stability |
| `integrated_fallback_policy` | 15,000 | Pure policy cases (failure-rate 5/60 s, 3 consecutive, startup-immediate, slow separated, no-flap) + real authority supervision recoveries preserving connections/scene/lock + bounded real accelerated-`llvmpipe` startup/consecutive/locked/failure-rate scenarios (16 across campaign) asserting one-way software transition, reason, no flap |
| `integrated_layer_panel` | 15,000 | Layer-shell panel/overlay fixtures, exclusive-zone retiling, theme colors, exact stacking oracle, hidden-workspace updates, switch-back, overlay unmap/remap with configure/ack, worker kill recovery per mode, bounded extra saturation/unmap/remap session; panel/switches retained, no forbidden mixed frame |
| `integrated_input_source` | 15,000 | Trusted broker attach/replace/detach/held-key release/malformed/stalled-pending attempts, handshake-before-replace invariants, worker kills unlocked and locked, held-key release consistency, ordinary/lock isolation, broker identity changes, bounded pending slots; status accepted/rejected/disconnect/event deltas equal expectations |
| `integrated_omarchy_adapter` | 10,000 | Native adapter state/commands across worker kills, locked command rejection, workspace/focus/theme/window updates; adapter JSON matches authority layout/focus/theme/lock/windows; exact output per update; no reconnect/ownership errors |
| `integrated_mixed_adversarial` | 20,000 | Seeded workspace switches, focus/swap, hidden updates, configure/ack valid+invalid, lock/unlock cycles, layer transitions, client churn/remap, saturation deferral/coalescing, boundary worker kills, output faults, input-source events; intended==presented==input-routing, strict per-frame `(epoch, seq)` oracle, zero mixed/unlocked frame, no stale/duplicate acceptance, legal callbacks/releases, bounded resources |

  All courts use a long-lived authority session per shard (52 sessions total),
  deterministic contiguous global-index slices `[total*S/N,
  total*(S+1)/N)` seeded by the existing `SplitMix64` base+court+index scheme,
  release default and receipt prefix
  `faults-extended-integrated-shard-<S>-of-<N>.json`. `--max-seconds` would
  stop with honest `INCOMPLETE`/remaining counts and non-zero exit (the
  campaign used 0 for full runs; the debug smoke used `--max-seconds 180`).
- **Executed commands and results (all inside bounded offline Docker lab;
  heavy jobs serialized; quotes only from fresh `lab/artifacts/`):**

| Command | Result | Artifact(s) / notes |
|---|---|---|
| `./lab/run faults-extended --suite integrated --shard 0 --shards 4 --timeout 3600` | **PASS** | 25,000/25,000, wall 97,684 ms, container 104 s, peak 460,201,984 B, `oom_kill=0`, `timed_out=no`; `faults-extended-1798293764` |
| `... --shard 1 --shards 4 --timeout 3600` | **PASS** | 25,000/25,000, wall 98,318 ms, container 99 s, peak 79,060,992 B; `faults-extended-1798293873` |
| `... --shard 2 --shards 4 --timeout 3600` | **PASS** | 25,000/25,000, wall 96,928 ms, container 97 s, peak 79,994,880 B; `faults-extended-1798293972` |
| `... --shard 3 --shards 4 --timeout 3600` | **PASS** | 25,000/25,000, wall 96,649 ms, container 97 s, peak 79,708,160 B; `faults-extended-1798294069` |
| `./lab/run faults-extended --suite integrated --shard 0 --shards 100 --debug --timeout 900 --max-seconds 180` | **PASS** | bounded integrated smoke 1000/1000, wall 12.04 s, `oom_kill=0`; `faults-extended-1798294390` |
| `./lab/run test` | **PASS** | **236 passed + 0 failed + 19 ignored**; `test-1798294314` |
| `./lab/run faults` | **PASS** | **101/101 copy + 101/101 arena**; `faults-1798294355` |
| `./lab/run app-court` | **PASS** | 2/2 (`app-court-1798294362`) |
| `./lab/run wm-court` | **PASS** | 2/2 (`wm-court-1798294363`) |
| `./lab/run layer-court` | **PASS** | 2/2 (`layer-court-1798294363`) |
| `./lab/run lock-court` | **PASS** | 4/4 (`lock-court-1798294364`) |
| `./lab/run fallback-court` | **PASS** | 7/7 release (`fallback-court-1798294368`) |
| `./lab/run omarchy-court` | **PASS** | 1/1 (`omarchy-court-1798294374`) |
| `./lab/run session-fallback-court` | **PASS** | 7/7 contract court (`session-fallback-court-1798294376`) |
| `./lab/run fmt` / `./lab/run clippy` | **PASS** | `fmt-1798294291`, `clippy-1798294307` (default features, `-D warnings`) |
| `./lab/run shell -- cargo clippy --locked --offline --features lab-hooks,accelerated-gl --all-targets -- -D warnings` | **PASS** | feature-gated clippy in bounded container; `shell-1798294562` |
| guest DRM/seat courts (`drm-session-court`, `seat-court`, `drm-court`, `drm-smithay-seam`, `drm-wb-crash`) | **NOT RUN** | production authority/worker code unchanged; no shared authority/recovery change; previous guest evidence remains separate |
| previous full headless/WM 100k reruns | **NOT RUN** | integrated 100k is the required P0 gate; legacy suites/defaults preserved; prior headless (`cfac67b`/`6682ef4`) and WM (`6682ef4`) records remain |
| `bench`, `footprint` | **NOT RUN** | no production code or hot-path/packaging change; not a performance/packaging claim |
| real Hyprland execution | **NOT RUN (gate OPEN)** | unchanged from D56/§30 |

- **Campaign totals:** **100,000/100,000 completed, 0 failed, 0 remaining**;
  389,579 ms total test wall (6m29.6 s); container wall 104+99+97+97 s;
  `forbidden_frames_total=0` in all 28 court receipts (lock/layer/mixed
  forbidden frame counters all zero); zero unexpected reconnections/connection
  identity changes; `oom_kill=0`, `timed_out=no`; pids peak ≤ 29; shard
  container CPU throttled 3 periods/5,749 us in compile shard, 0 in cached
  shards.
- **Per-court aggregate (summed over 4 shards; latencies are worst shard
  headline values):**

| Court | Completed | Wall sum ms | recover p99/max µs | kill->verified max ms | FD range | RSS range KiB (span) | Key hit counters |
|---|---:|---:|---:|---:|---|---|---|
| `integrated_lock_cycles` | 15,000 | 66,888 | 1,940 / 2,848 | 5 | 14–14 | 5,652–5,840 (44) | lock cycles 15,000, kills idle/active 10,034/4,966, stale/dup injections 5,004, isolated input checks 3,842, surface commits 20,004, unlocks 15,000 |
| `integrated_lock_loss_takeover` | 10,000 | 50,780 | 894 / 1,167 | 7 | 14–14 | 5,752–5,848 (40) | loss cycles 10,000, takeover attempts/rejections/successes 30,000/40,000/10,000, challenges 20,000, auth rejections 30,000, unauthorized 10,000, second-lock 10,000, rejected requests 30,000, surface commits 20,000 |
| `integrated_fallback_policy` | 15,000 | 24,400 | 1,717 / 2,036 | 2 | 14–14 | 5,488–5,836 (32) | policy cases/triggers 15,000/9,054 (rate 3,046, consecutive 3,018, startup 2,990), slow 2,976, no-flap 15,000, authority recoveries 11,303, locked 3,697, real accelerated scenarios/fallbacks/no-flap 16/16/4 |
| `integrated_layer_panel` | 15,000 | 28,328 | 1,783 / 2,209 | 3 | 23–23 | 5,792–6,184 (316) | maps 3,766, zone changes 3,721, theme checks 7,537, hidden checks 5,563, unmap/remaps 3,758, stacking checks 15,008, recovery checks 15,004, saturation checks 4, forbidden 0 |
| `integrated_input_source` | 15,000 | 32,640 | 1,812 / 2,104 | 2 | 15–16 | 5,628–5,840 (48) | attaches 3,771, replacements 1,892, rejections 11,359, detaches 1,870, pending checks 3,832, handshake checks 5,674, worker kills 15,000, locked checks 1,815, held releases 1,892, policy checks 4, events 20,634, disconnects 5,659 |
| `integrated_omarchy_adapter` | 10,000 | 28,558 | 1,805 / 2,277 | 5 | 17–17 | 5,932–6,320 (192) | observations 11,963, commands 4,879, locked rejected 3,918, workspace/focus/window updates 2,850/2,029/2,002, theme checks 11,993, locked checks 1,959, recovery checks 10,000 |
| `integrated_mixed_adversarial` | 20,000 | 157,974 | 25,746 / 25,956 | 27 | 25–25 | 5,948–7,036 (968) | workspace switches 5,258, focus swaps 9,024, hidden updates 6,703, configure invalid/valid 2,207/4,526, lock cycles 2,203, layer transitions 2,185, client churn 4,382, saturation checks/deferrals/coalesced 2,249 each, worker kills 20,558, boundary kills 2,225, output faults 2,227, input events 44,406, frame checks 60,115, remaps 2,191, forbidden 0 |

  Aggregate new-path hit totals also include lock unlocks 34,674, lock
  surface commits 49,678, input-source accepted 5,667, input-source events
  65,040, layer maps 8,140, layer unmap/remaps 5,943, forbidden total 0,
  presenter failures 62,225. Per-court expected==observed deltas (commits,
  callbacks, releases, spawns, restarts, spawn refusals, output failures,
  accepted connections, rejected/stale/duplicate counters, lock/input-source
  status counters) all matched; resources remained bounded (`snapshots_max`
  0/1/2/4 by court, arena/retiring/outbound/reader-epoch maxima 0).
- **Bugs found/fixed:** no production authority/worker bug was found and no
  production code was changed. Test-harness corrections needed during release
  shard bring-up (all retained as regressions in the new suite): (1)
  long-lived fixture clients that never read their Wayland socket were
  eventually disconnected by pinned `wayland-backend` with
  `ConnectionClosed` (write side bounded outbound buffer could not flush under
  sustained idle focus/configure traffic); added nonblocking
  `FixtureClient::drain_events` and used `WmFixtureClient::drain_now` in
  integrated loops so fixtures model reading clients. (2) The mixed-court
  output oracle was advanced across legitimate lock frames with `verify` so a
  lagging unlock presentation cannot misclassify the restored lock frame as a
  mixed/unlocked leak. (3) Clippy cleanups (`>` bound, range contains,
  `too_many_arguments` allow). No assertion was weakened; the final campaign
  re-ran from fresh artifacts after fixes. Earlier failed bring-up attempts are
  explicitly not counted as campaign results.
- **What this proves:** on the current tree, 100,000 deterministic release
  recoveries across the seven integrated courts preserve client connections
  and exact presented scene (including fail-closed lock content, authorized
  takeover, layer/panel stacking, input-source isolation and Omarchy adapter
  consistency), reject stale/duplicate/invalid protocol inputs, preserve lock
  input isolation and one-way fallback policy (including bounded real
  software-GL accelerated supervision), and stay within bounded FD/RSS/queue/
  snapshot resources while recording all new-path hit counters; plus fresh
  default tests, fault court and real-app/contract courts pass as tabulated.
- **What this does not prove / honest non-claims:** 100,000-scale integrated
  recoveries use deterministic software headless SHM fixture clients and
  synthetic input-source brokers, not real `foot`/`waybar`/`Quickshell` at 100k
  scale (real apps are covered separately by app/wm/layer/lock/fallback/omarchy
  courts; the single shell/Quickshell slice is not exercised 100k times).
  Accelerated fallback scenarios exercise only the bounded pinned software-GL
  (`llvmpipe`) path (16 scenarios across the campaign), not hardware GPU/DRM/
  KMS scanout or physical output; no physical input/seat broker/kernel evdev,
  no logind/VT/PAM/login integration, no real Hyprland execution, and no model/
  LLM integration. Guest DRM/seat courts, full previous headless/WM 100k
  reruns, bench and footprint were NOT RUN with the stated reasons; this
  record is not a performance or hardware-compatibility claim.

## Record: working tree on `69490ae` (Stage 1 architecture/compatibility profile + bounded read-only `diagnose` and external journal export; D58/D59)

- **Scope and code state:** HEAD `69490ae` plus working-tree changes (no
  history rewrite, no push, no new Cargo crate, `Cargo.lock` unchanged, no
  Python anywhere). Docs: new `docs/compatibility-profile.md`
  (`pikes-omarchy-profile/1`, pinned Omarchy `v4.6.3` commit
  `470ba00c2fc246eaa5903863d9a81c48225687e1`, observed Hyprland package
  `extra/hyprland 0.57.2-5` queried/not installed/not run), new
  `docs/positioning.md` (verbatim reviewer positioning, Arcan 2017 prior-art
  acknowledgement, layer ownership, “Malleable by intelligence. Governed by
  invariants.”, AI-control-plane/no-safety-certification/no-model-in-core
  boundaries), new `docs/control-plane.md` (Observe/Diagnose implemented;
  Propose/Validate/Apply+Verify explicitly open with closed typed-contract
  constraints and minimal bounded sequence), `docs/contracts.md` §32,
  `docs/decisions.md` D58/D59, `docs/architecture-budget.md`, `README.md`.
  Code: `src/core/journal.rs` adds allocation-free bounded
  `Journal::last_matching`; `src/session/mod.rs` adds
  `pub const MAX_DIAGNOSE_BYTES = 4096`; `src/session/status.rs` adds fixed
  closed-schema 73-field `diagnose_text()`; `src/session/control.rs` adds
  production `diagnose` dispatch; `src/ctl.rs` adds bounded client reads
  (64 KiB general / 8 KiB diagnose) and `ctl::diagnose`; `src/main.rs` adds
  `pikes diagnose --runtime-dir DIR`; new `tests/diagnose.rs` (5 default
  tests); `tests/authority_boundary.rs` asserts unconditional production
  `diagnose` dispatch; `lab/journal_export.sh` POSIX sh+awk adapter;
  `lab/run footprint` checks production `diagnose` and adapter export while
  hook strings stay absent. No authority recovery state machine, worker/IPC/
  protocol/renderer hot path or lab hook was changed.
- **Compatibility profile contents/gates:** included/excluded tables for
  Wayland app protocols (toplevel-only xdg-shell, bounded layer-shell v4,
  fail-closed session-lock v1, synthetic seat/input, data-device object graph
  only, output v3/xdg-output subset; popups/subsurfaces/CSD/clipboard/*
  transfer/Xwayland/IME/foreign-toplevel/idle/capture/portal/multi-output/
  fractional-scale explicitly NOT IMPLEMENTED), fixed opt-in `--wm`
  workspaces/tiling/focus shortcuts, fixed single `HEADLESS-1` 320×240 scale 1
  output with no Hyprland monitor/window rules, Pikes-native closed
  adapter/control protocol (not Hyprland IPC/`hyprctl`/`.socket2.sock`/
  `omarchy-shell` emulation; actual supported read-only/typed commands/states/
  closed event names listed), only the Pikes-authored minimal Quickshell 0.3.2
  slice (fixture `/usr/share/omarchy/shell/**` NOT RUN), permanent exclusions
  (Hyprland C++ plugin ABI, arbitrary Lua in core, visual effects, complete
  historical config compatibility), explicit bounded-error behavior for
  unsupported operations, current evidence mapping with commit refs and open
  gates. Acceptance criterion “actual Omarchy shell and supported workflows”
  is **OPEN / NOT MET**.
- **`diagnose` schema/bounds/redaction:** production `ctl diagnose` and
  `pikes diagnose --runtime-dir DIR` return ASCII `key=value` framing
  `ok\n...end\n` with `diagnose_version=1`, `scope=session-authority`,
  `redaction=closed-numeric-labels`, `component_authority=pikes-session` and
  73 fixed fields; payload bounded by `MAX_DIAGNOSE_BYTES = 4096` (fresh
  production sample 1714 bytes). Fields cover fault/recovery classification
  (`worker_phase`, `fault_last_class`, latest closed recovery journal event
  with seq/gen/epoch, `recovery_last_detect_us`/`recover_us`, restore
  watermark, presenter transitions/failures/fallback), opaque component/worker
  identity without raw PID/path/error text, worker epoch/output epoch and
  scene generation/ack/presented seq, outstanding resource ownership counts
  (in-flight/callbacks/removes/pending scene, snapshots/live bytes, retiring
  arena slots/arena counters, reader-epoch entries, retired workers/cap),
  configured identifiers only (wm, snapshot transport/budget, input-source
  and trusted-locker policy/counts, theme source), truthful lock summary
  (`lock_phase`/`locked`/owner-present/surfaces/outputs/secure/rejected),
  connection/scene counters and bounded journal summary. All values numeric
  or closed static labels; no client titles/app_id/content/focus labels,
  input keycodes/commands, pixels/screenshots, clipboard, credentials, env,
  paths, raw PIDs or error text; locked diagnose reports lock truth without
  content. Tests in `tests/diagnose.rs`: closed schema/size/determinism,
  redaction with hostile title/app_id and synthetic input, CLI read-only/
  unknown-arg behavior, locked truth, recovery/epoch/generation/status-counter
  agreement, responsiveness under six stalled partial-line control readers
  (near 8-connection bound), and adapter offline behavior.
- **External adapter (`lab/journal_export.sh`):** POSIX sh+awk, no daemon/
  systemd dependency, reads stdin or `--input PATH`, writes one compact JSON
  line (`{"type":"pikes.diagnose",...}` fixed allowlisted subset) to stdout
  or atomically to `--output PATH`; `--max-input-bytes` default 8192 and
  `--max-output-bytes` default 4096; validates `ok`/`end`, required fields,
  allowlist, numeric fields, `[A-Za-z0-9_.-]+` value characters and
  `diagnose_version=1`; rejects unknown/duplicate/malformed/invalid-char/
  oversized input or output with nonzero exit and no record; values are never
  shell-evaluated. Default test asserts stdin/file output equality, bounds and
  hostile value/unknown-field rejection without creating a marker file. The
  adapter is offline-tested only; no real Omarchy/system-journal integration
  exists (documented future pipe/log-shipper/`systemd-cat` wrapper only).
- **Executed commands and fresh artifacts (all inside bounded offline Docker
  lab; heavy jobs serialized; quotes only from fresh `lab/artifacts/`):**

| Command | Result | Artifact(s) / notes |
|---|---|---|
| `./lab/run doctor` | **PASS** | `doctor-1798295058` (4 GiB ceiling, 0 swap, 2 CPUs, 256 PIDs, unprivileged/offline; pinned image/Omarchy/Rust/tools verified) |
| `./lab/run fmt-fix` / `./lab/run fmt` | **PASS** | `fmt-fix-1798295342`, `fmt-1798295344` |
| `./lab/run clippy` | **PASS** | `clippy-1798295345` (default features, `-D warnings`) |
| `./lab/run shell -- cargo clippy --locked --offline --features lab-hooks,accelerated-gl --all-targets -- -D warnings` | **PASS** | `shell-1798295346` |
| `./lab/run test` | **PASS** | **241 passed + 0 failed + 19 ignored** (`test-1798295361`; 109 lib, 10 app_protocol, 14 authority_boundary, 14 bench, **5 new diagnose**, 4 fallback, 1 faults, 8 hostile, 7 input, 5 input_source, 22 integration, 4 journal, 5 layer_shell, 3 omarchy_adapter, 13 session_lock, 3 session_supervisor, 12 wm; ignored courts/extended) |
| `./lab/run faults` | **PASS** | **101/101 copy + 101/101 arena** (`faults-1798295204`) |
| `./lab/run app-court` | **PASS** | 2/2 (`app-court-1798295213`) |
| `./lab/run wm-court` | **PASS** | 2/2 (`wm-court-1798295213`) |
| `./lab/run layer-court` | **PASS** | 2/2 (`layer-court-1798295214`) |
| `./lab/run lock-court` | **PASS** | 4/4 (`lock-court-1798295215`) |
| `./lab/run fallback-court` | **PASS** | 7/7 (`fallback-court-1798295225`) |
| `./lab/run omarchy-court` | **PASS** | 1/1 (`omarchy-court-1798295244`) |
| `./lab/run session-fallback-court` | **PASS** | 7/7 contract court (`session-fallback-court-1798295246`) |
| `./lab/run faults-extended --suite integrated --shard 0 --shards 100 --debug --timeout 1200 --max-seconds 180` | **PASS** | bounded integrated smoke **1000/1000**, wall 11,963 ms (test), container 16 s, peak 700,047,360 B, `oom_kill=0`, `timed_out=no`, `forbidden_frames_total=0` (`faults-extended-1798295281`) |
| `./lab/run footprint` | **PASS** | `footprint-1798295401`: unstripped **26,601,312 bytes** (25.37 MiB) / stripped **2,486,160 bytes** (2.37 MiB), strip saved 24,115,152; `ldd` only vdso/libgcc_s/libc/ld-linux; 64 normal / 70 all-edge crates; all checked hook strings ABSENT; production hook flags rejected; production ctl hook `err unknown command`; **`prod_diagnose=yes`, bytes=1714, `prod_diagnose_export=yes`**; supervisor `/bin/false` exit 3/outcome auth_required/lock unknown; ready baseline RSS 3568 KiB |
| `./lab/run bench` | **NOT RUN** | diagnose/export are read-only off-path control additions; no frame/input/worker/composer hot-path change, so no performance claim |
| full 100,000-recovery campaign | **NOT RUN** | recovery/epoch/lock/fallback/layer/input-source state machines and worker IPC unchanged; bounded integrated 1000/1000 smoke on shared control/status/journal tree passed, separate 100k gate remains open |
| short guest `drm-session-court --count 2` | **NOT RUN** | shared authority change is control/status/journal read-only only; no IPC/protocol/recovery/DRM change (label honestly; prior guest evidence remains separate) |
| real Hyprland / actual Omarchy shell / Xwayland / PAM / GPU-physical | **NOT RUN (gates OPEN)** | unchanged; see `docs/compatibility-profile.md` and non-claims below |

- **One test-harness correction:** the first `tests/diagnose.rs` run failed
  only because it asserted `recovery_last_detect_us > 0` after an idle worker
  kill with no outstanding commit; the authority legitimately reports
  `detect_us = 0` in that case. The assertion was corrected to compare
  `recovery_last_detect_us`/`recovery_last_recover_us` against the authority
  `last_detect_us`/`last_recover_us` status counters and required the latest
  recovery event epoch ≥ replacement epoch. No production behavior was
  changed for this; final test artifact is `test-1798295361`.
- **What this proves:** on this tree, the production no-lab-hooks binary and
  default build expose a bounded, deterministic, closed-schema, redacted
  read-only `diagnose` record that works while locked and under stalled
  control readers without blocking presentation/input, agrees with
  worker/recovery/lock/journal counters, and is exportable through an external
  bounded injection-safe POSIX adapter while keeping hook strings out of the
  production binary; all existing default tests/faults/courts remain green
  and the bounded integrated 1000/1000 smoke passes.
- **What this does not prove / honest non-claims:** no actual Omarchy shell
  or fixture plugin preservation, no Xwayland, no real Hyprland execution,
  no production PAM/login/seat/logind/libseat/VT, no physical input or GPU/
  DRM/KMS/scanout, no multi-output/hotplug/clipboard/IME, no model/LLM runtime
  or inference, no Propose/Validate/Apply control-plane transaction, no
  versioned config apply/rollback, and no real system-journal integration
  (adapter is offline-tested only). No claim of inventing compositor crash
  recovery (Arcan 2017 prior art); no automotive/safety-critical
  certification. Bench/full 100k/guest DRM NOT RUN with the reasons above.
- **Open gates:** actual Omarchy shell/plugins and supported workflows
  (`docs/compatibility-profile.md` acceptance criterion OPEN/NOT MET),
  Wayland protocol completeness (popups/subsurfaces/CSD/clipboard/IME/
  foreign-toplevel/idle/capture/portal/fractional-scale/multi-output/touch),
  Xwayland, production auth/seat/logind, real Hyprland fallback execution,
  GPU/physical validation, and typed Observe/Diagnose→Propose/Validate/Apply+
  Verify transaction interface with model-optional diagnostics.

## Record: simplified P0 session supervisor — reauth after session start, non-destructive health probes, proven process retirement and production fallback environment (D60, working tree on `b986dde`)

- **Scope and deletions:** reviewer P0 findings fixed by removing the D56
  cached-unlocked/freshness eligibility, authority failure ring/window,
  confirmed-unlocked restarts, 3-failure threshold, locked/engaging/lost/unknown
  status gates, authority roles, rollback command/attempts and `--rollback*`
  flags. Lock state is diagnostic only; no decision trusts cached lock state or
  freshness. `SessionSupervisor` is a single-attempt conservative state machine
  with observational health states `Starting`/`Healthy`/`TemporarilyUnresponsive`/
  `Degraded`/`ConfirmedTerminated`/`PendingRetirement`, a `session_begun`
  latch, one fresh-auth startup fallback attempt, no rollback and a bounded
  64-entry receipt ring. `src/supervisor.rs` adds process-group containment,
  bounded retirement proof and production fallback environment policy, and
  removes the generic session-manager behavior (no login/PAM/seat lifecycle).
- **Line counts before/after:** `src/core/session_supervisor.rs` 1,336 →
  **761** (includes 10 unit tests; was 16); `src/supervisor.rs` 889 → **991**;
  two-file total **2,225 → 1,752 lines (-473, -21%)** while adding retirement
  proof, health states and production fallback environment. Default tests
  `tests/session_supervisor.rs` 172 → 528 (6 deterministic process regressions),
  contract court `tests/session_fallback_court.rs` 980 → 1,021 (7 scenarios),
  POSIX fixture 125 → 137 lines (stubborn process-group survivor mode).
- **New policy (deterministic):** missed/error probe or readiness timeout only
  records `temporarily_unresponsive` then `degraded` (after 3 misses), recovers
  to `healthy` on a valid status, and never kills/signals/restarts/falls back;
  missing/unknown lock_phase or malformed status is a probe error preserving the
  session. Only an explicitly configured `--authorized-terminate-unresponsive-ms`
  path may terminate a permanently hung group, still failing closed with
  `auth_required`/`authorized_termination`. First valid status latches
  `session_begun=1`; clean exit after that is `authority_exited_clean`, any
  other termination requires `reauthentication_required` (exit 3, no
  restart/fallback) regardless of cached unlocked state or lock acquisition
  between polls. Startup fallback requires argv `--freshly-authenticated-startup`
  (env spoof ignored), no begun session, configured fallback and proven
  retirement; fallback failure fails closed `fallback_failed` (no rollback/loop).
- **Retirement proof design:** children spawned with `process_group(0)`
  (authority workers inherit the group), direct child reaped via `try_wait`,
  bounded 500 ms `/proc/<pid>/stat` scan excluding zombies verifies zero live
  process-group members before fallback; survivors produce `pending_retirement`/
  `retirement_unproven` fail-closed with no fallback/seat/DRM competition.
  Explicitly authorized terminal teardown and the hung-termination path perform
  bounded process-group SIGTERM then SIGKILL then retirement proof; receipt
  records `retirement_check`/`retirement_survivors`/`cleanup_retirement`/
  `cleanup_survivors`.
- **Production fallback environment:** authority keeps cleared env + fresh
  private runtime/home (`authority-1`, `home-authority-1`, mode 0700). Fallback
  preserves normal user env/config/home/themes/session services (`HOME`,
  `XDG_CONFIG_HOME`/`XDG_CACHE_HOME`/`XDG_DATA_HOME`, `PATH`, locale, other user
  vars), uses a fresh session-scoped `XDG_RUNTIME_DIR`, and strips stale
  compositor variables (`WAYLAND_DISPLAY`, `WAYLAND_SOCKET`, `WAYLAND_*`,
  `HYPRLAND_*`, `PIKES_*`, `DISPLAY`, `XAUTHORITY`, session-desktop labels,
  startup tokens). `WAYLAND_DISPLAY` is stripped, never blindly inherited; the
  fixture proves HOME/config/theme preserved, stale env/socket absent and fresh
  runtime dir without authority tokens. The session-start latch ensures
  automatic login / startup proof cannot bypass required reauthentication.
- **Fresh bounded-lab artifacts (all offline inside Docker, heavy jobs serialized):**

| Command | Result | Artifact / notes |
|---|---|---|
| `./lab/run doctor` | **PASS** | `doctor-1798300818` (4 GiB, 0 swap, 2 CPUs, 256 PIDs, unprivileged/offline, pinned image verified) |
| `./lab/run fmt-fix` / `./lab/run fmt` | **PASS** | `fmt-fix-1798301550`, `fmt-1798301551` |
| `./lab/run clippy` | **PASS** | `clippy-1798301553` (default features, `-D warnings`) |
| `./lab/run shell -- cargo clippy --locked --offline --features lock-fixture,lab-hooks,accelerated-gl --all-targets -- -D warnings` | **PASS** | `shell-1798301553` |
| `./lab/run test` | **PASS** | **238 passed + 0 failed + 19 ignored** (`test-1798301558`; lib 103 incl. 10 supervisor policy; authority_boundary 14; session_supervisor **6**; session_fallback_court 7 ignored; other suites unchanged) |
| `./lab/run session-fallback-court` | **PASS** | **7/7** contract scenarios (`session-fallback-court-1798301601`; artifacts per scenario: healthy, startup-fresh-fallback+env, death-after-lock, missed-probe, surviving-child, fallback-failure-bounded, authorized-hung) |
| `./lab/run faults` | **PASS** | **101/101 copy + 101/101 arena** (`faults-1798301611`) |
| `./lab/run app-court` | **PASS** | 2/2 (`app-court-1798301613`) |
| `./lab/run wm-court` | **PASS** | 2/2 (`wm-court-1798301614`) |
| `./lab/run layer-court` | **PASS** | 2/2 (`layer-court-1798301615`) |
| `./lab/run lock-court` | **PASS** | 4/4 (`lock-court-1798301616`) |
| `./lab/run fallback-court` | **PASS** | 7/7 (`fallback-court-1798301617`) |
| `./lab/run omarchy-court` | **PASS** | 1/1 (`omarchy-court-1798301636`) |
| `./lab/run faults-extended --suite integrated --shard 0 --shards 100 --debug --timeout 1200 --max-seconds 180` | **PASS** | bounded integrated smoke **1000/1000**, wall 12,251 ms, peak 687,083,520 B, `oom_kill=0`, `forbidden_frames_total=0` (`faults-extended-1798301643`) |
| `./lab/run footprint` | **PASS** | `footprint-1798301665`: unstripped **26,601,880 B** / stripped **2,481,416 B** (saved 24,120,464), 64 normal / 70 all-edge crates, ldd only vdso/libgcc_s/libc/ld-linux, all checked hook strings ABSENT incl. `test-session-stall-status-after`, production hook flags rejected, prod supervisor `/bin/false` exit **3**/`outcome=auth_required`/`last_lock_state=unknown`, prod `diagnose` yes 1714 B + export yes, ready RSS 3392 KiB |
| `./lab/run bench` | **NOT RUN** | supervisor is a separate process; steady-state frame/input/IPC/recovery hot path unchanged. Not a performance claim. |
| full 100,000-recovery campaign | **NOT RUN** | supervisor separate; only cfg-gated `lab-hooks` authority status-stall/exit hooks/control branch changed, covered by default tests + bounded integrated 1000/1000 smoke; full campaign remains a separate gate. |
| short guest `drm-session-court --count 2` | **NOT RUN** | authority hot path/recovery/DRM unchanged; change is a cfg-gated `lab-hooks` status control branch only; prior guest evidence remains separate. |
| real Hyprland / actual Omarchy shell / Xwayland / PAM / physical GPU | **NOT RUN (gates OPEN)** | real Hyprland still not installed/run; no login manager/PAM/seat/logind/libseat/VT implementation in Pikes; no host changes. |

- **What this proves:** the simplified supervisor on this tree deterministically
  requires reauthentication after a begun Pikes session (including lock
  acquisition between polls), preserves sessions on missed probes, blocks
  startup fallback fail-closed when process-group retirement is unproven but
  bounded-cleans stubborn survivors, preserves normal user env/config/home/
  themes while stripping stale compositor env/sockets, and keeps all existing
  tests/faults/courts plus bounded integrated smoke green.
- **What this does not prove / honest non-claims:** POSIX sh fixture contract
  only; real Hyprland execution NOT RUN; no login manager/PAM/authentication/
  seat lifecycle implementation in Pikes; no host login/config/device changes;
  no physical GPU/DRM/KMS/scanout; no bench/full-100k/guest claims. Full
  remaining gates unchanged (`docs/compatibility-profile.md`).

## Record: Laboratory vs Target compatibility contracts, authority session/state generation, verified-secure lock evidence and canonical diagnose schema (D61/D62, working tree on `e2afe4e`)

- **Scope and code state:** HEAD `e2afe4e` plus working-tree source/test/lab/
  docs changes (no history rewrite, no push, no new Cargo crate/dependency,
  `Cargo.lock` unchanged, no Python anywhere). New pure module
  `src/core/diagnose.rs` (`#![deny(unsafe_code)]`) is the canonical typed
  diagnose schema: 76 ordered fields with kind `numeric|label`, `required`,
  `exported`, version `1`, `MAX_DIAGNOSE_BYTES = 4096` including 8 framing
  bytes, `render_schema()` and a validating `DiagnoseBuilder` that emits in
  canonical order and fails closed to a fixed bounded fallback on internal
  mismatch (2 unit tests). `src/session/status.rs` renders diagnose through the
  builder and adds `authority_session_id`/`authority_state_generation` plus
  separate `lock_outputs_committed`/`lock_outputs_secure_verified` in status
  and diagnose (old committed-only `lock_outputs_secure` removed).
  `src/session/mod.rs` adds the stable opaque 16-hex FNV-1a
  `authority_session_id` (private runtime path + PID + start time; correlation
  label only, never auth), exposes monotonic `state_generation` in status/
  diagnose, adds the shared per-output `lock_output_secure_verified` predicate
  used by both `maybe_confirm_lock` and reporting, and closes missing
  authoritative state-generation bumps (accepted WM/layer target even without
  derived scene-generation change, lock surface ack/drop/LockScene changes,
  locked layer state updates, layer registry insert/remove);
  `src/session/wayland.rs` bumps on layer-surface registration; `src/main.rs`
  adds standalone read-only `pikes diagnose --schema`; `lab/journal_export.sh`
  is rewritten as a documented lab fixture requiring `--schema PATH` and
  deriving allowlist/numeric/required/version/JSON projection from the
  canonical schema with no duplicated field list; `lab/run footprint` checks
  production `--schema` and schema-driven export; `tests/diagnose.rs` grows to
  7 default tests with schema-derived alignment/validation; existing court/
  lock tests updated to `lock_outputs_secure_verified`. No worker/renderer/
  composition/IPC protocol or recovery state-machine change; no new daemon/
  model/LLM.
- **Compatibility contract changes (D61):** `docs/compatibility-profile.md`
  split into Part A `pikes-omarchy-lab-profile/1` (implemented/tested today,
  retaining Stage 1 facts, explicit failures and evidence mapping) and Part B
  `pikes-omarchy-target-profile/1` (release requirement pinned to Omarchy
  Quattro `v4.6.3` commit `470ba00c2fc246eaa5903863d9a81c48225687e1`: stock
  Omarchy acceptance tests, essential keybindings/workspaces/tiling/focus,
  required window-rule/monitor subset, supported-workflow `hyprctl`/IPC/event
  translation, Omarchy shell/Quickshell integration, themes/dotfiles,
  existing-user-config validated translation, validated Lua subset required by
  the pinned release via external adapter only, visual effects against
  compatibility+performance budgets, Xwayland where required, real Hyprland
  fallback, production auth/seat/physical gates), with an acceptance matrix
  whose unimplemented rows are explicitly **OPEN** and the headline **drop-in
  compatibility is a target until achieved**. Architecture split: external
  compatibility adapter (config incl. validated Lua subset/`hyprctl`/IPC/events/
  Quickshell; no scene/epoch/security ownership); razor-thin Hyprland/QML/Lua-
  aware-free core/session authority; replaceable renderer/presenter owning
  composition/presentation/essential visual effects (animations/rounding/blur
  not persistent authority and not blanket-excluded from Pikes); Hyprland C++
  plugin ABI permanently excluded. README/positioning/compatibility/upstreams/
  architecture-budget updated accordingly with prominent development status.
- **Diagnose refinements (D62):** `pikes diagnose --schema` emits bounded
  `ok`/`schema_version=1`/`diagnose_version=1`/`max_diagnose_bytes=4096`/
  `version_field=diagnose_version`/`field_count=76`/
  `field=name:kind:required:exported`/`end`; runtime diagnose field
  names/order/kinds are asserted equal to the canonical schema exactly; schema
  output bounded ≤4096 bytes. `authority_session_id` is identical in status,
  diagnose and CLI (`pikes diagnose --runtime-dir DIR`) and 16 lowercase hex
  chars; `authority_state_generation` agrees across status/diagnose and
  advances on accepted scene/input/window commit, lock transition and worker
  recovery. Lock evidence: `lock_outputs_committed` = committed matching lock
  surfaces; `lock_outputs_secure_verified` = active Engaged/Locked phase + worker
  Running + `lock_required_generation > 0` + `scene_acked_generation >=
  lock_required_generation` (current epoch acknowledged/presented lock scene) +
  committed lock surface with live protocol surface record, the exact gate for
  the `locked` event. New default test drives deterministic worker
  `before_completion_pause` (engaging: committed=1, verified=0, no `locked`
  event, acked<required), release to locked (both 1), `restore_pause` worker
  replacement (phase locked, committed=1, verified=0 during recovery), then
  verified=1 after replacement presentation, then lock-client `drop` to Lost
  (fail-closed `locked=1`/phase lost, committed=0, verified=0). `locked=1`
  remains lock-active/retained (`lock_phase != unlocked`); `lock_phase=locked`
  and protocol `locked` require verified evidence. No raw PID/path/time is
  emitted by the session id; redaction tests still pass with hostile
  title/app_id/input.
- **Executed commands and fresh artifacts (all inside bounded offline Docker
  lab; heavy jobs serialized; quotes only from fresh `lab/artifacts/`):**

| Command | Result | Artifact(s) / notes |
|---|---|---|
| `./lab/run doctor` | **PASS** | `doctor-1798302472` (4 GiB ceiling, 0 swap, 2 CPUs, 256 PIDs, unprivileged/offline; pinned image/Omarchy/Rust/tools verified) |
| `./lab/run fmt-fix` / `./lab/run fmt` | **PASS** | `fmt-fix-1798302486`, `fmt-1798302488`, final re-check `fmt-1798302867` |
| `./lab/run clippy` | **PASS** | `clippy-1798302489`, final re-check `clippy-1798302868` (default features, `-D warnings`) |
| `./lab/run shell -- cargo clippy --locked --offline --features lock-fixture,lab-hooks,accelerated-gl --all-targets -- -D warnings` | **PASS** | `shell-1798302710` (post-code-change feature clippy) |
| `./lab/run test` | **PASS** | **242 passed + 19 ignored** (`test-1798302640`; lib **105** incl. 2 new canonical diagnose unit tests; `tests/diagnose.rs` **7**; all other suites unchanged; ignored are fast/release court targets) |
| `./lab/run faults` | **PASS** | **101/101 copy + 101/101 arena** (`faults-1798302730`; no OOM/timeout) |
| `./lab/run app-court` | **PASS** | 2/2 (`app-court-1798302738`) |
| `./lab/run wm-court` | **PASS** | 2/2 (`wm-court-1798302739`) |
| `./lab/run layer-court` | **PASS** | 2/2 (`layer-court-1798302739`) |
| `./lab/run lock-court` | **PASS** | 4/4 (`lock-court-1798302740`) |
| `./lab/run fallback-court` | **PASS** | 7/7 (`fallback-court-1798302751`) |
| `./lab/run omarchy-court` | **PASS** | 1/1 (`omarchy-court-1798302771`; Pikes-authored Quickshell slice only) |
| `./lab/run session-fallback-court` | **PASS** | 7/7 contract court (`session-fallback-court-1798302773`; real Hyprland NOT RUN) |
| `./lab/run faults-extended --suite integrated --shard 0 --shards 100 --debug --timeout 1200 --max-seconds 180` | **PASS** | bounded integrated smoke **1000/1000** completed (sum of shard courts), `status=PASS`, wall 12,551 ms, container 17 s, peak 541,130,752 B, `oom_kill=0`, `timed_out=no`, `forbidden_frames_total=0`, `session_count` across courts; `faults-extended-1798302790` |
| `./lab/run footprint` | **PASS** | `footprint-1798302826`: unstripped **26,645,712 B** (25.41 MiB) / stripped **2,492,712 B** (2.38 MiB), saved 24,153,000; `ldd` only vdso/libgcc_s/libc/ld-linux; 64 normal / 70 all-edge crates; all checked hook strings ABSENT; production hook flags rejected; prod ctl hook `err unknown command`; **`prod_diagnose=yes`, bytes=1815**; **`prod_diagnose_schema=yes`**; **`prod_diagnose_export=yes`** (schema-driven lab fixture); ready baseline RSS **3,520 KiB** |
| `./lab/run drm-session-court --count 2` | **PASS** | `drm-session-court-1798302848`: seed `20261225`, count 2, `result=PASS`, guest kernel `7.3.9-arch1-1`, binary sha256 `efaf186d3b068138d0904b0631e2acdc5e22024d148ef5c79b90ff48121f3d54`, recoveries 2, verified frames 5, oracle exact; synthetic guest VKMS/writeback only, **not physical GPU/R2/R3** |
| `./lab/run bench` | **NOT RUN** | change is canonical diagnose metadata/read-only control/status and lock-evidence reporting/state-generation counter (single O(1) integer bump at authority apply points); no steady-state frame/composition/renderer/input-dispatch hot-path code changed, so no performance claim |
| full 100,000-recovery campaign | **NOT RUN** | recovery/epoch/fencing/worker IPC/protocol state machines unchanged; bounded integrated smoke 1000/1000 and all 7 courts + short guest court passed on the shared authority tree; full campaign remains a separate gate |
| real Hyprland / actual Omarchy shell / Xwayland / PAM / GPU-physical | **NOT RUN (gates OPEN)** | unchanged; target compatibility profile and all target rows remain OPEN; drop-in compatibility is a target until achieved |

- **One implementation correction during validation:** the first `./lab/run
  test` run failed only on the new `core::diagnose::tests` builder negative
  test because `Builder::prepare/finish` still contained `debug_assert!` panics
  on deliberate internal mismatch; assertions were removed so the builder
  always fails closed to the fixed bounded fallback without panicking the
  authority. No other behavior changed; final test artifact `test-1798302640`
  is green (242 passed + 19 ignored).
- **What this proves:** on this tree the production no-hooks binary exposes a
  single canonical 76-field bounded/redacted diagnose schema (≤4096 bytes,
  runtime sample 1815 bytes) with a bounded machine-readable `--schema` output
  consumed by the lab export fixture (no duplicated field list), opaque
  per-session identity and monotonic authority state generation in status/
  diagnose, and separate committed-vs-verified-secure lock evidence that
  agrees with the `locked` event gate and never overstates engaging/recovery/
  lost states; existing tests/faults/all courts/bounded integrated smoke/short
  guest court/footprint remain green.
- **What this does not prove / honest non-claims:** no actual Omarchy shell/
  fixture plugins/`omarchy-shell` IPC/`Quickshell.Hyprland`; no Hyprland
  config translation or validated Lua subset; no `hyprctl`/Hyprland IPC/event
  socket emulation; no visual effects/animations/rounding/blur; no Xwayland;
  no real Hyprland execution; no PAM/login/seat/logind/libseat/VT/physical
  input; no physical GPU/DRM/KMS/scanout; no model/LLM/inference/provider
  integration; no Propose/Validate/Apply transaction framework; no claim of
  inventing compositor crash recovery (Arcan 2017 prior art); no automotive/
  safety-critical certification. **Drop-in compatibility is a target until
  achieved.**
- **Open gates:** all Target compatibility profile rows (`docs/compatibility-
  profile.md` Part B acceptance matrix), Wayland app surface completeness,
  Xwayland, production auth/seat/logind, real Hyprland fallback execution,
  GPU/physical validation, Hyprland config/Lua/IPC/Quickshell translation,
  visual effects, and typed Propose/Validate/Apply/rollback with optional
  model diagnostics (`docs/control-plane.md`). Bench, full 100k, and
  `faults-extended` long campaign remain separate gates.

## Record: canonical six-operation native control protocol + reversible layout transaction vertical slice (D63, working tree on `f421343`)

- **Scope and code state:** HEAD `f421343` plus working-tree source/test/lab/
  docs changes (no history rewrite, no push, no new Cargo crate/dependency,
  `Cargo.lock` unchanged, no Python anywhere). New pure module
  `src/core/control.rs` (`#![deny(unsafe_code)]`) is the single canonical
  definition for `pikes-control` v1: the six operations
  (`capabilities`/`inspect`/`events`/`validate`/`apply`/`rollback`), closed
  action enum (`layout.move_focused_window`, target workspace `1..=3`),
  explicit unsupported actions/capabilities, closed error codes, permissions/
  constraints/limits/generation semantics, every response `SchemaDef`, bounded
  JSON parser (`MAX_CONTROL_REQUEST_BYTES=400`), validating `SchemaBuilder`
  (fixed order/kind/required coverage, fail-closed), capabilities renderer and
  pure WM action simulation (`simulate_action`/`wm_layout_equal`). New
  production `src/session/control_plane.rs` handles `control <json>` over the
  existing nonblocking budgeted same-uid private `ctl.sock` (response caps:
  32 KiB global, capabilities 16 KiB, inspect/events 32 KiB, mutation 16 KiB;
  events 64 records/read; history 16; scene layers 32; windows 16). New
  `src/control_cli.rs` + `src/main.rs` subcommands and `src/ctl.rs`
  `control_request`; `src/core/journal.rs` adds bounded scalar kinds
  `control_transaction`, `control_rollback`, `control_transaction_presented`
  and reverse label helpers for event detail; `src/core/input.rs` adds
  side-effect-free `wm_sync_would_change` so validate predicts exact
  state-generation bumps from input routing; `src/session/mod.rs` adds bounded
  transaction/pending-presentation state, presentation-ack reconciliation in
  `dispatch_event`, and control counters; `src/session/control.rs` dispatches
  the protocol unconditionally in production (no lab-hooks); `src/session/
  status.rs` exposes recovery-kind predicate to inspect. No worker/renderer/
  composition/IPC protocol or recovery state machine changed; no new daemon/
  framework/proposal engine/model/LLM/inference/network/arbitrary commands.
- **Protocol/CLI surface:** `pikes capabilities [--runtime-dir DIR] [--json]`;
  `pikes inspect <workspace|scene|renderer|resources|policies|recovery|metrics|
  surface KEY> [--explain] [--json]`; `pikes events [--since N] [--json]`;
  `pikes validate/apply (layout.move_focused_window --to-workspace N |
  ACTION_JSON | --action-json JSON) [--expected-generation G]`; `pikes
  rollback TXN --expected-generation G`. `--json` emits the exact canonical
  authority response (compared byte-equal with raw `ctl` responses in tests);
  human rendering is summary-only. All responses are stamped with
  `authority_session_id`/`authority_state_generation` where applicable; inspect
  is one atomic dispatch snapshot; `surface --explain` distinguishes typed
  verified facts (`*_verified`, `decision_codes`, `hidden_reason`) from
  explicit `unavailable` evidence; untrusted app_id/title metadata is bounded,
  control-stripped, JSON-escaped and never journaled.
- **Transaction/rollback model proved:** apply requires `--wm`, unlocked
  session, no pending WM target, exact `expected_generation`, valid focused
  window/target and current admission; stale/locked/no-wm/busy/deferred/
  malformed/unsupported requests reject with no state generation change or
  partial scene/keyboard/configure mutation (rejected attempts recorded in
  events). Accepted apply uses the existing D42 `apply_scene_target` atomic WM
  transaction path and returns txn id + committed generation + scene
  generation; response `presented_verified` is false until a separate worker
  scene-ack event (`control_transaction_presented`) matches the exact committed
  `scene_generation`, and the test waits for that event. Rollback stores pure
  before/after WM snapshots for ≤16 transactions, validates txn existence/
  reversibility/not-already-rolled-back/window-alive/structural after-state
  equality (supersession) plus lock/generation preconditions, applies the
  inverse through the same atomic transition and marks the original rolled
  back; rollback records are irreversible; rejections are explicit and
  recorded. Tests/court verify byte-exact restored output pixels/order/focus/
  visibility both normally and after worker SIGKILL/recovery, plus repeat
  rollback (`already_rolled_back`), rollback-of-rollback
  (`irreversible_transaction`), superseding second transaction
  (`transaction_superseded`), destroyed moved window (`window_gone`), missing
  txn (`transaction_not_found`), stale expected generation
  (`stale_generation`), locked (`locked`), no `--wm` (`wm_disabled`) and
  unsupported action (`unsupported_action` + `supported_actions`).
- **Tests added:** `src/core/control.rs` 5 unit tests (capabilities closure/
  bounds, closed request/action parsing + duplicate/unknown/version/target/
  oversize rejection, envelope corrupt/hostile rejection, pure deterministic
  simulation, schema-builder fail-closed); `tests/control_plane.rs` 2 default
  integration tests (full inspect/validate/apply/events/rollback lifecycle,
  CLI/API parity, stalled-reader input/presentation fairness, worker recovery,
  byte-exact pixels, supersession/window-gone/irreversible/repeat errors,
  hostile/malformed/oversized/unknown-field requests, locked/no-wm policy
  rejections, events dropped/missed/resync bounds); `tests/control_plane_court.rs`
  2 ignored court tests (real unmodified `foot` reversible slice + stalled
  partial control readers with input delivery/proof, worker kill/recovery,
  byte-exact foot rollback pixels, hostile bounds; deterministic SHM fixture
  recovery/supersession/inspect/oversize-line matrix); `tests/authority_boundary.rs`
  asserts canonical control protocol/CLI remain unconditional production
  dispatch and hook literals stay absent. New lab command `./lab/run
  control-plane-court` (features `lock-fixture,lab-hooks`, timeout 420 s).
- **One implementation correction during validation:** initial validate
  predicted `current_generation + 1`, but accepted WM focus-transfer
  transactions also bump the authority state generation once when input
  routing changes focus; added side-effect-free `InputState::wm_sync_would_change`
  and included its predicted bump in validate (`predicted_generation` now equals
  the subsequent apply `committed_generation`; tests assert CLI/API parity,
  validate purity and exact prediction).
- **Executed commands and fresh artifacts (all inside bounded offline Docker
  lab; heavy jobs serialized; quotes only from fresh `lab/artifacts/`):**

| Command | Result | Artifact(s) / notes |
|---|---|---|
| `./lab/run doctor` | **PASS** | `doctor-1798305904` (4 GiB ceiling, 0 swap, 2 CPUs, 256 PIDs, unprivileged/offline; pinned image/Omarchy/Rust/tools verified) |
| `./lab/run fmt-fix` / `./lab/run fmt` | **PASS** | `fmt-fix-1798306108`, `fmt-1798306109` (final) |
| `./lab/run clippy` | **PASS** | `clippy-1798306110` (default features, `-D warnings`) |
| `./lab/run shell -- cargo clippy --locked --offline --features lock-fixture,lab-hooks,accelerated-gl --all-targets -- -D warnings` | **PASS** | `shell-1798306012` |
| `./lab/run test` | **PASS** | **249 passed + 21 ignored** (`test-1798305851`; lib **110** incl. 5 control unit tests; `tests/control_plane.rs` **2**; all other suites unchanged) |
| `./lab/run faults` | **PASS** | **101/101 copy + 101/101 arena** (`faults-1798305907`; copy fd 14/14 rss delta 72 KiB; arena fd 14/14 rss delta 8 KiB; all kill-to-verified max 27 ms) |
| `./lab/run app-court` | **PASS** | 2/2 (`app-court-1798305913`) |
| `./lab/run wm-court` | **PASS** | 2/2 (`wm-court-1798305913`) |
| `./lab/run layer-court` | **PASS** | 2/2 (`layer-court-1798305916`) |
| `./lab/run lock-court` | **PASS** | 4/4 (`lock-court-1798305919`) |
| `./lab/run fallback-court` | **PASS** | 7/7 (`fallback-court-1798305926`) |
| `./lab/run omarchy-court` | **PASS** | 1/1 (`omarchy-court-1798305948`; Pikes-authored Quickshell slice only) |
| `./lab/run session-fallback-court` | **PASS** | 7/7 contract court (`session-fallback-court-1798305952`; real Hyprland NOT RUN) |
| `./lab/run control-plane-court` | **PASS** | **2/2** (`control-plane-court-1798305964`; real foot reversible slice + deterministic fixtures, worker recovery, byte-exact rollback, stalled readers, hostile/bounded requests) |
| `./lab/run faults-extended --suite integrated --shard 0 --shards 100 --debug --timeout 1200 --max-seconds 180` | **PASS** | bounded integrated smoke **1000/1000** (`faults-extended-1798305967`), `status=PASS`, wall 12,281 ms, container 17 s, peak 552,308,736 B, `oom_kill=0`, `timed_out=no`, `forbidden_frames_total=0` |
| `./lab/run footprint` | **PASS** | `footprint-1798306000`: unstripped **27,703,248 B** (26.42 MiB) / stripped **2,771,304 B** (2.64 MiB), saved 24,931,944; `ldd` only vdso/libgcc_s/libc/ld-linux; 64 normal / 70 all-edge crates; all checked hook strings ABSENT; production hook flags rejected; prod ctl hook `err unknown command`; `prod_diagnose=yes` bytes=1815; `prod_diagnose_schema=yes`; `prod_diagnose_export=yes`; ready baseline RSS **4,808 KiB** |
| `./lab/run drm-session-court --count 2` | **PASS** | `drm-session-court-1798305987`: seed `20261225`, count 2, `result=PASS`, guest kernel `7.3.9-arch1-1`, binary sha256 `4d3636185c312108126fbf1ba0a2f62a4a3463c01867a17989805e0570ca0b00`, recoveries 2, verified_frames 5, oracle exact 640x480; synthetic guest VKMS/writeback only — **not physical GPU/R2/R3** |
| `./lab/run bench` | **NOT RUN** | no steady-state frame/composition/renderer/input-dispatch hot-path code changed; control commands are explicit off-path reads/mutations and state-generation additions are O(1) authority increments; no performance claim |
| full 100,000-recovery campaign | **NOT RUN** | recovery/epoch/fencing/worker IPC/protocol state machines unchanged; bounded integrated smoke 1000/1000 and all courts passed on the shared authority tree; full campaign remains a separate gate |
| real Hyprland / actual Omarchy shell / Xwayland / PAM / GPU-physical | **NOT RUN (gates OPEN)** | unchanged; target compatibility profile and all target rows remain OPEN; drop-in compatibility is a target until achieved |

- **What this proves:** on this tree the production no-hooks binary exposes a
  canonical, bounded, typed six-operation local control protocol with
  single-generation atomic inspect, JSON-escaped bounded untrusted metadata,
  bounded journal-backed events with explicit dropped/resync and separate
  applied vs exact-ack presented-verified milestones, side-effect-free
  validate prediction, generation-checked atomic WM apply with explicit
  stale/locked/no-wm/busy/deferred rejections, and byte-exact reversible
  rollback (including after worker kill/recovery and with supersession/
  window-gone/irreversible explicit errors); CLI `--json` equals authority/API
  canonical responses; existing tests/faults/courts/bounded integrated smoke/
  short guest court/footprint remain green.
- **What this does not prove / honest non-claims:** only one reversible layout
  action (`layout.move_focused_window`); no general config/presenter/policy
  transaction system, no proposal engine, no LLM/model/inference/provider or
  network transport, no durable journal/TSDB/system-journal integration, no
  arbitrary command execution; no actual Omarchy shell/fixture plugins/
  `omarchy-shell` IPC/`Quickshell.Hyprland`; no Hyprland config/Lua subset/
  `hyprctl`/IPC/event emulation; no Xwayland; no visual effects; no real
  Hyprland execution; no PAM/seat/logind/VT/physical input; no physical GPU/
  DRM/KMS/scanout. **Drop-in compatibility is a target until achieved.**
- **Open gates:** all Target compatibility profile rows
  (`docs/compatibility-profile.md` Part B acceptance matrix), Wayland app
  surface completeness, Xwayland, production auth/seat/logind, real Hyprland
  fallback execution, GPU/physical validation, Hyprland config/Lua/IPC/
  Quickshell translation, visual effects, optional Propose/model diagnostics
  and further versioned control actions/general configuration transactions
  (`docs/control-plane.md`). Bench, full 100k, and `faults-extended` long
  campaign remain separate gates.

## Record: deterministic session-supervisor admission boundary and fail-closed `/proc` retirement proof (D64/D65, working tree on `325c328`)

- **Scope of change:** localized supervisor/admission hardening only. Added
  the private deterministic startup admission gate (supervisor-created 0700
  `<fresh-runtime-dir>/gate`, env `PIKES_ADMISSION_GATE_DIR`, exact markers
  `pre_admission`/`admit`/`admitted`, status `admission=pre_admission|admitted`,
  authority pre-admission phase with no client-facing listeners, deferred
  listener/worker/ready activation, pure `AdmissionState` policy with sticky
  ambiguity, admission-based `session_begun` latch, one-interval delayed first
  status probe) and fail-closed injectable `/proc` process-group retirement
  scan (`PgidScan::{Zero,Members,Unknown}`, fake-proc-root unit tests). Live
  validation was performed only inside the bounded Docker lab (4 GiB/0 swap/
  2 CPU/256 PID, offline, uid 1000); no host commands/tests. No Python.
- **Admission / death / listener matrix (all fresh artifacts):**

  | Case | Mechanism / observed result | Evidence |
  |---|---|---|
  | Pre-admission authority has no client listeners | Direct gated authority reported `admission=pre_admission`; `wayland-0`, `wayland-0-lock`, `input.sock` connections failed and `ready` was absent; after `admit` marker all three connected, `ready` existed and status was `admission=admitted` | default `tests/session_supervisor.rs::pre_admission_authority_refuses_client_listeners_until_admitted` (`test-1798309545`) |
  | Confirmed pre-admission death + fresh auth + proven retirement → startup fallback | Fixture confirms `pre_admission` (no sockets) then exits; receipt `admission=pre_admission`, `session_begun=0`, `retirement_check=proven`, `fallback_used=1`, `outcome=fallback_exited_clean` (env/theme/stale-env proof unchanged) | `session-fallback-court-1798309586` startup-fresh scenario; default env test (`test-1798309545`) |
  | Confirmed pre-admission death without fresh auth proof → refused | `auth_required`/`startup_unproven`, `admission=pre_admission`, `fallback_used=0`, env spoof ignored | court startup-refused + default test (`test-1798309545`) |
  | Unconfirmed / ambiguous pre-admission death → never fallback | `/bin/false` with fresh auth + fallback: `auth_required`/`admission_ambiguous`, `admission=ambiguous`, `session_begun=0`, `retirement_check=not_required`, `fallback_used=0` | court startup-ambiguous + default startup refusal (`test-1798309545`) |
  | Client connects after admission, death before any status poll | Real Wayland client (`FixtureClient`) connected after `admission=admitted`; killed before delayed first status probe (`last_lock_state=unknown`); `auth_required`/`reauthentication_required`, `session_begun=1`, no fallback | court client-after-admission + default `UnixStream` client regression (`session-fallback-court-1798309586`, `test-1798309545`) |
  | Trusted-locker acquisition after admission, death before any status poll | Trusted locker connected to `wayland-0-lock`, locked/committed and observed `locked`; killed before first status probe; `auth_required`/`reauthentication_required`, `last_lock_state=unknown`, no fallback | court locker-after-admission (`session-fallback-court-1798309586`) |
  | Lock acquired between polls after admitted status → reauth | Existing between-polls regression now begins from confirmed `admission=admitted`; `auth_required`/`reauthentication_required`, no fallback | court death-after-lock (`session-fallback-court-1798309586`) |
  | Death during release before `admitted` ack; admitted without status; status admitted without release; malformed ambiguity sticky | Pure policy regressions fail closed (`admission_ambiguous` or `reauthentication_required`), no fallback | 14 pure policy unit tests incl. 4 new admission tests (`test-1798309545`) |

- **Fail-closed `/proc` retirement matrix (fake proc roots + real `/proc` integration):**

  | Case | Result | Evidence |
  |---|---|---|
  | Nonexistent or regular-file proc root | `PgidScan::Unknown` → `prove_retirement_in` unproven with `proc_unknown=true` | unit `unreadable_or_missing_proc_root_fails_closed_unknown` (`test-1798309545`) |
  | Unreadable I/O error on member stat (directory where stat expected) | `PgidScan::Unknown` (not zero) | unit `unreadable_or_unparseable_member_stat_fails_closed_unknown` |
  | Unparseable stat / missing pgrp | `PgidScan::Unknown` | same unit |
  | Unrelated PGID, zombies (`Z`), dead (`X`) excluded; live target counted | `Members(2)` target, `Members(1)` other, `Zero` absent | unit `unrelated_pgid_members_and_zombies_are_excluded` |
  | Vanished member stat (`NotFound`) | tolerated; zero/remaining live counts correct | unit `vanished_proc_entry_is_tolerated_but_errors_are_not` |
  | Empty root + reaped child | `proven=true`, `proc_unknown=false`, survivors 0 | unit `zero_live_members_and_reaped_child_is_proven` |
  | Live PGID member blocks proof | unproven survivors 1 | unit `live_member_in_pgid_blocks_retirement_proof` |
  | Real `/proc` stubborn grandchild | `retirement_check=unproven`, `retirement_survivors=2`, `retirement_proc_unknown=0`, `last_auth_reason=retirement_unproven`, cleanup bounded-retired group (`cleanup_retirement=proven`, survivor absent) | court surviving-child (`session-fallback-court-1798309586`) |
  | Unreadable real `/proc` | **unit-level fake-root fixture only** (cannot be simulated as unprivileged uid in the container; `/proc` remains readable) | 6 unit tests in `src/supervisor.rs` (`test-1798309545`) |

- **Commands and results (fresh bounded lab; all `oom_kill=0`, `timed_out=no`):**

  | Command | Result | Notes / artifact |
  |---|---|---|
  | `./lab/run doctor` | **PASS** | image pin/rustc 1.100.1/no python/limits/isolation; `doctor-1798309238` (4 s, peak 8,523,776 B) |
  | `./lab/run fmt-fix` / `fmt` | **PASS** | `fmt-fix-1798309541`, `fmt-1798309542` |
  | `./lab/run clippy` (default no features) | **PASS** | all-targets `-D warnings`; `clippy-1798309421` (6 s, peak 469,168,128 B) |
  | feature clippy `--all-targets --features lock-fixture,lab-hooks,accelerated-gl` via lab shell | **PASS** | `shell-1798309429` (6 s, peak 478,330,880 B) |
  | `./lab/run test` (`--features lab-hooks`) | **PASS** | **261 passed + 0 failed + 21 ignored** (`test-1798309545`, 39 s, peak 1,023,672,320 B): lib **120** (incl. 14 supervisor policy + 6 fake-proc unit tests), authority_boundary 14, session_supervisor **8**, session_fallback_court 9 ignored, all prior suites unchanged |
  | `./lab/run faults` | **PASS** | **101/101 copy + 101/101 arena** (`faults-1798309438`, 4 s, peak 394,448,896 B) |
  | `./lab/run app-court` / `wm-court` / `layer-court` / `lock-court` | **PASS** | 2/2, 2/2, 2/2, 4/4 (`app-court-1798309445`, `wm-court-1798309448`, `layer-court-1798309451`, `lock-court-1798309454`) |
  | `./lab/run fallback-court` / `omarchy-court` / `control-plane-court` | **PASS** | 7/7, 1/1, 2/2 (`fallback-court-1798309460`, `omarchy-court-1798309482`, `control-plane-court-1798309485`) |
  | `./lab/run session-fallback-court` | **PASS** | **9/9** labeled contract court (`session-fallback-court-1798309586`, 8 s, peak 274,587,648 B; artifacts per scenario incl. `client-after-admission`, `locker-after-admission`, `startup-fresh-fallback`, `surviving-child`, `missed-probe`, `authorized-hung`, `death-after-lock`, `fallback-failure-bounded`, `healthy-authority`; real Hyprland NOT RUN) |
  | `./lab/run faults-extended --suite integrated --shard 0 --shards 100 --debug --timeout 1200 --max-seconds 180` | **PASS** | bounded integrated smoke **1000/1000**, wall 12,512 ms, container 17 s, peak 547,336,192 B, `forbidden_frames_total=0` (`faults-extended-1798309502`) — run because shared authority startup/listener/control code changed |
  | `./lab/run drm-session-court --count 2 --max-seconds 60` | **PASS** | synthetic QEMU TCG/VKMS guest court (not physical GPU/R2/R3): seed 20261225, recoveries 2, verified_frames 5, oracle exact 640x480, guest_wall 6 s/build 7 s, binary sha256 `c1a0095f71fee948b607ee2db2f40d7a5447a92deed0cd72ef7305ef99a3e133`, FD growth 0, RSS growth +176 KiB (`drm-session-court-1798309523`, 14 s, peak 689,168,384 B); launches authority standalone without the admission gate, confirming backwards compatibility |
  | `./lab/run footprint` | **PASS** | default no-features release (`debug=1`): unstripped **27,933,464 B** (26.64 MiB), stripped **2,806,368 B** (2.68 MiB), saved **25,127,096**; deps **64 normal / 70 all-edge**; all hook strings ABSENT; hook flags rejected unknown; production supervisor `--authority /bin/false` exit 3 / `outcome=auth_required` / `last_lock_state=unknown`; diagnose 1815 B, schema/export yes; ready baseline RSS **3812 KiB** (`footprint-1798309488`, 10 s, peak 554,950,656 B) |
  | `./lab/run bench` | **NOT RUN** | Admission gate and `/proc` scan are startup/retirement-only; no steady-state frame/composition/renderer/input/IPC hot-path code changed. No performance claim. |
  | full 100,000-recovery headless/WM campaigns | **NOT RUN** | Authority startup/listener creation and supervisor retirement code changed; bounded integrated 1000/1000 smoke, 101x2 faults, all courts and short synthetic guest court cover the diff; full campaign remains a separate gate. |

- **Line counts:** `src/core/session_supervisor.rs` 761→**1,034**
  (production 631 + 14 unit tests 402), `src/supervisor.rs` 991→**1,375**
  (production 1,225 + 6 fake-proc unit tests 149) = **2,409** total
  (production 1,856 + tests 551; previous total 1,752 without supervisor unit
  tests; +657 includes admission gate/fail-closed proc proof and expanded
  deterministic tests). New `src/session/admission.rs` **222**;
  `src/session/mod.rs` 6,889→**6,881** (net, budget 7,000);
  `tests/session_supervisor.rs` 525→**710**; `tests/session_fallback_court.rs`
  1,018→**1,181** (9 scenarios); `lab/session-supervisor-fixture.sh`
  137→**162**.
- **What this proves:** inside the bounded lab, a gated authority cannot expose
  Wayland/trusted-locker/input listeners before deterministic admission;
  status reports truthful pre-admission/admitted state; startup fallback is
  eligible only for confirmed pre-admission death with fresh-auth proof and
  proven retirement; any unconfirmed/ambiguous/release/admitted death fails
  closed to reauthentication; and `/proc` uncertainty fails retirement closed
  as unproven. Existing courts and standalone authority launches remain green.
- **Honest non-claims / remaining unverified:** labeled POSIX sh contract
  fixture only; **real Hyprland execution NOT RUN** (gate OPEN); no login/PAM/
  seat/logind/VT lifecycle implementation; no physical GPU/DRM/KMS/scanout
  (guest VKMS/writeback is synthetic TCG evidence only); the admission gate is
  a same-uid private-directory marker protocol (not a same-uid sandbox; a
  same-uid process with access to the runtime dir could write markers, and a
  hostile process still cannot connect to client-facing listeners because they
  do not exist pre-admission); real unreadable `/proc` is unit-fixture only
  because the unprivileged container `/proc` stays readable; no login/session
  manager or Hyprland compatibility layer; full 100k and bench NOT RUN as
  above.

## Record: session-bound control transactions, explicit authorization/confirmation levels and permanent architecture budget gates (D66/D67, working tree on `3787adc`)

- **Scope of change:** localized control-protocol/CLI/tests/docs plus new
  permanent regression gates and minimal presentation extraction. Changes:
  `src/core/control.rs` (session-bound commands, closed `stale_session`, closed
  `ConfirmationLevel`, authorization/confirmation schema fields, event
  `session_id`/`confirmation_level`, response `confirmation_level`/
  `scanout_kernel_confirmed`, validate optional expected session, capabilities
  bound 24 KiB), new presentation-only
  `src/core/control_presentation.rs` (prose/schema descriptions and
  capabilities renderer/tables), `src/session/control_plane.rs` (session
  preconditions, confirmation levels, inspect scene/surface vocabulary,
  event confirmation levels/session id), `src/control_cli.rs`
  (`--expected-session` flags/help/human formatting), `src/main.rs` usage,
  `tests/control_plane.rs` (+2 tests, session-bound existing flows, paused
  worker accepted vs presented), `tests/control_plane_court.rs` CLI flows,
  new `tests/architecture_budget.rs`, new `lab/budgets.env` and
  `lab/budget.sh`, `lab/run` `budget`/footprint budget checks,
  `tests/bench.rs` (allocation/idle budget assertions + release
  `control_plane_interference_bound`). No host commands/tests; no Python; all
  work in the bounded Docker lab.
- **Session binding / authorization / confirmation semantics:**

  | Aspect | Implemented behavior | Evidence |
  |---|---|---|
  | Required mutation preconditions | `apply`/`rollback` require `expected_session_id` matching `authority_session_id` AND `expected_generation`; missing/malformed request fields `invalid_request`, mismatch `stale_session`, no state change/generation advance; `validate` accepts both optionally and reports `stale_session`/`stale_generation` in `validation_errors` | `tests/control_plane.rs` (4 tests), `tests/control_plane_court.rs` 2/2, `src/core/control.rs` unit tests |
  | Worker recovery vs fresh restart | Same authority session id survives worker kill/recovery (new epoch); correct session+generation rollback works across recovery; fresh authority restart changes session id, rejects old-session apply/rollback `stale_session`, and old transaction ids are not portable (`transaction_not_found`) | `test-1798310230`, `control-plane-court-1798310278` |
  | Authorization boundary | Capabilities `authorization` explicitly says `local_same_uid_private_socket_cli_trust_only`; delegated/scoped agent permissions `none_not_implemented` and listed unsupported; permissions include `no_delegated_or_scoped_agent_permissions`; no scoped agent permission model implemented/advertised | `tests/control_plane.rs`, `tests/architecture_budget.rs`, `src/core/control.rs` unit tests |
  | Frozen operations | Exactly six operations (`capabilities`, `inspect`, `events`, `validate`, `apply`, `rollback`) and one reversible action; no extras; capabilities lists `requires_expected_session` true only for apply/rollback | same tests + `dependency_and_protocol_freeze_budgets_hold` |
  | Confirmation vocabulary | Closed `accepted` / `presented_worker_confirmed` / `scanout_kernel_confirmed`; apply/rollback responses report `accepted` (or `presented_worker_confirmed` only if exact ack already present) + `scanout_kernel_confirmed=false`; applied/rolled_back events carry `accepted`, `control_transaction_presented` alone carries `presented_worker_confirmed`; events/response carry session id | `tests/control_plane.rs` paused-worker test + `control-plane-court-1798310278`; full event stream asserted no `scanout_kernel_confirmed` |
  | Kernel scanout honesty | `KERNEL_SCANOUT_EVIDENCE_AVAILABLE=false`; capabilities marks `scanout_kernel_confirmed` `available=false`, `evidence=not_available_software_headless_worker`; inspect scene and surface `--explain` expose `presented_worker_confirmed`/`kernel_scanout_verified=false`/`confirmation_level` and unavailable `scanout_kernel_confirmed`; synthetic guest DRM court not wired to control plane | `budget-1798310323` source/deps gate, `footprint-1798310339` production checks, `drm-session-court-1798310370` (synthetic TCG only) |

- **Permanent architecture budgets (definition/current/gate):**

  | Budget | Definition / limit | Fresh value | Gate artifact |
  |---|---|---|---|
  | Trusted production code size | Non-empty non-comment physical lines before first inline `#[cfg(test)]` across `src/**/*.rs` excluding `src/backend/**` and `src/lock_fixture.rs`; total ≤ 26,500 SLOC; per module ≤ 6,000; `core/control.rs` ≤ 2,300; `core/control_presentation.rs` ≤ 450; `session/control_plane.rs` ≤ 1,850; `control_cli.rs` ≤ 800; `session/mod.rs` raw ≤ 7,000 | 33 files, **24,856 SLOC** (top: `session/mod.rs` 5,588, `core/control.rs` 2,106, `session/wayland.rs` 1,829, `session/control_plane.rs` 1,663, `core/mod.rs` 1,443); control.rs 2,106, control_presentation 376, control_plane 1,663, control_cli 701; session/mod raw 6,881 | `tests/architecture_budget.rs`, `budget-1798310323`, `test-1798310230` |
  | Authority memory | Ready RSS (worker running, no clients) ≤ 6,144 KiB | **3,716 KiB** (budget gate) / **3,720 KiB** (footprint) | `budget-1798310323`, `footprint-1798310339` |
  | Idle CPU | 400 ms window: CPU ≤ 10,000,000 ns, context switches ≤ 20 (libtest bench server+worker same bounds) | **0 ns, 0 switches** (monolithic and split) | `budget-1798310323`, `bench-1798310343` (`idle_cpu_budget` PASS) |
  | Normal-frame allocations/copying | Serial arena path: minflt ≤ 0, arena allocations = warmup+frames, retiring slots 0, snapshot bytes = frames × 76,800; no production allocator counter (documented proxy metrics); mapped/copy minor faults recorded as known non-arena costs | arena minflt **0**, allocations **5,200** (200+5,000), retiring **0**, snapshot bytes **384,000,000**; mapped minflt 105,000 recorded | `budget-1798310323`, `bench-1798310343` (`steady_state_allocation_budget` PASS) |
  | Dependency count | unique normal ≤ 64; all ≤ 70; `Cargo.lock` packages ≤ 130; no new direct deps | **64 / 70 / 125** | `budget-1798310323`, `footprint-1798310339`, `tests/architecture_budget.rs` |
  | Binary size | default no-feature release (`debug=1`): unstripped ≤ 30,000,000 B; stripped ≤ 3,145,728 B | **27,994,552 B** unstripped / **2,825,112 B** stripped; previous 27,933,464 / 2,806,368 (+61,088 / +18,744 B) | `budget-1798310323`, `footprint-1798310339` |
  | Control-plane interference | release `control_plane_interference_bound`: 60 sequential frames/phase, 2 concurrent inspect/events/validate readers; concurrent p99 ≤ 5×base p99 + 50 ms (and p50 bound); synthetic-key dispatch p99 ≤ 250 ms; no worker/connection change or stale/duplicate/reject | budget run: 639 ok / 0 err; base frame p50/p99 **151.9/366.4 µs**, concurrent **196.6/297.0 µs** (allowed p99 51,832.1 µs); input p99 **43.2 → 136.7 µs** (limit 250,000 µs) — PASS. Full bench: 618 ok/0 err; 136.3/416.6 → 192.4/325.0 µs; input 40.4→52.9 µs | `budget-1798310323`, `bench-1798310343` |

- **Extraction / binary impact:** prose descriptions, capability documentation
  tables and the capabilities renderer moved to presentation-only
  `src/core/control_presentation.rs` (401 raw / 376 production SLOC); human
  formatting remains only in `src/control_cli.rs` (730 raw / 701 SLOC); typed
  validation/parsing/schemas/`SchemaBuilder` remain in `src/core/control.rs`
  (2,626 raw / 2,106 SLOC). Canonical JSON stays the wire protocol because
  moving serialization out would require extra IPC or break one-canonical-
  protocol parity; the authority handler references the presentation renderer
  only for `capabilities`; the single `pikes` binary still links the CLI and
  capability renderer, so extraction tightened the module boundary without
  shrinking the artifact, while required protocol/schema/authorization/
  confirmation fields grew the stripped binary by 18,744 B (measured before/
  after in `footprint-1798310339`).
- **Commands and results (fresh bounded lab; all `oom_kill=0`, `timed_out=no` unless noted):**

  | Command | Result | Notes / artifact |
  |---|---|---|
  | `./lab/run doctor` | **PASS** | image/rustc 1.100.1/no python/limits/isolation; 4 GiB/0 swap/2 CPU/256 PID; `doctor-1798310394` |
  | `./lab/run fmt-fix` / `fmt` | **PASS** | `fmt-fix-1798310223`, `fmt-1798310224` |
  | `./lab/run clippy` / feature clippy (`lock-fixture,lab-hooks,accelerated-gl`) via lab shell | **PASS** | all-targets `-D warnings`; `clippy-1798310226`, `shell-1798310394` (6 s, peak 478,941,184 B) |
  | `./lab/run test` | **PASS** | **266 passed + 0 failed + 23 ignored** (`test-1798310230`, 37 s, peak 982,433,792 B); lib 120, authority_boundary 14, new architecture_budget 2, control_plane 4, bench 15, all prior suites unchanged |
  | `./lab/run faults` | **PASS** | **101/101 copy + 101/101 arena** (`faults-1798310275`, 2 s, peak 24,682,496 B; copy RSS delta +68 KiB, arena +68 KiB, zero stale/duplicate) |
  | `./lab/run app-court` / `wm-court` / `layer-court` / `lock-court` | **PASS** | 2/2, 2/2, 2/2, 4/4 (`app-court-1798310285`, `wm-court-1798310285`, `layer-court-1798310286`, `lock-court-1798310287`) |
  | `./lab/run fallback-court` / `omarchy-court` / `session-fallback-court` | **PASS** | 7/7, 1/1, 9/9 (`fallback-court-1798310291`, `omarchy-court-1798310310`, `session-fallback-court-1798310312`, 9 s, peak 198,234,112 B; contract-only, real Hyprland NOT RUN) |
  | `./lab/run control-plane-court` | **PASS** | **2/2** (`control-plane-court-1798310278`, 4 s, peak 392,343,552 B): real foot + deterministic fixtures, worker recovery, byte-exact rollback, session-bound CLI, stalled readers, hostile bounds |
  | `./lab/run budget` | **PASS** | source/deps/size/RSS/idle/allocation/interference gates all PASS; `budget-1798310323` (14 s, peak 559,841,280 B) |
  | `./lab/run footprint` | **PASS** | unstripped **27,994,552 B**, stripped **2,825,112 B**, saved **25,169,440**; deps 64/70; hooks absent; hook flags rejected; production supervisor exit 3/auth_required; diagnose 1815 B/schema/export yes; baseline RSS **3,720 KiB**; budgets pass (`footprint-1798310339`) |
  | `./lab/run bench` | **PASS** | **15/15** release tests, 5 s, peak 30,224,384 B (`bench-1798310343`); allocation/idle budgets PASS; interference PASS (618 ok/0 err); full same-backend benchmarks retained |
  | `./lab/run faults-extended --suite integrated --shard 0 --shards 100 --debug --timeout 1200 --max-seconds 180` | **PASS** | bounded integrated smoke **1000/1000**, wall 12,607 ms, 17 s container, peak 539,447,296 B, `forbidden_frames_total=0` (`faults-extended-1798310350`) — run because shared authority/control handler changed |
  | `./lab/run drm-session-court --count 2 --max-seconds 60` | **PASS** | synthetic QEMU TCG/VKMS guest court only (not physical GPU/R2/R3): seed 20261225, count 2, recoveries 2, verified_frames 5, oracle exact 640x480, guest_wall 6 s/build 4 s, kill_to_restored 189..201 ms, FD growth 0, RSS growth +168 KiB, binary sha256 `819d79fadf852ddd44aaa973026ee57676c74368f89af9de749fc7cfb3f0bb63` (`drm-session-court-1798310370`, 10 s, peak 548,581,376 B); launches authority standalone |
  | full 100,000-recovery headless/WM campaigns | **NOT RUN** | recovery state machines and worker/IPC composition unchanged; the change is in the control protocol/handler/CLI, budgets/docs and bench assertions; bounded integrated 1000/1000 + 101×2 faults + all courts cover the diff; full campaign remains a separate gate |

- **Line counts:** `src/core/control.rs` 2,636→**2,626 raw** (2,106
  production SLOC), new `src/core/control_presentation.rs` **401 raw** (376
  SLOC), `src/session/control_plane.rs` 1,621→**1,727 raw** (1,663 SLOC),
  `src/control_cli.rs` 669→**730 raw** (701 SLOC); `src/session/mod.rs`
  6,881 raw unchanged (budget 7,000); trusted production total **24,856 SLOC**
  across 33 files.
- **What this proves:** inside the bounded lab, control mutations are bound to
  both authority session identity and state generation; stale/wrong sessions
  and fresh restarts reject explicitly with no change; rollback history is
  not portable across sessions; capabilities exposes the local same-UID-only
  authorization boundary with no delegated/scoped agent permission claim;
  accepted vs worker-confirmed presentation are distinct and a paused worker
  cannot promote a transaction; kernel scanout confirmation is explicitly
  unavailable and never emitted on software; permanent source/dependency/
  binary/RSS/idle/allocation/interference regression gates execute and pass
  in the bounded lab.
- **Honest non-claims / remaining unverified:** local same-UID private-socket
  CLI trust only; no delegated/scoped/per-agent permission model; no kernel
  scanout evidence on the software headless path (future DRM/guest worker
  evidence required; synthetic TCG guest DRM court is not a control-plane
  confirmation source); budgets are lab regression gates, not hardware or
  real-time guarantees; interference thresholds are conservative regression
  bounds; the single binary did not shrink from presentation extraction
  (grew 18,744 B stripped for required protocol fields); one layout action
  only; no LLM/model/network/durable journal; full 100k NOT RUN as justified
  above; real Hyprland NOT RUN; physical GPU/DRM/KMS/scanout unverified.

## Record: real Hyprland feasibility inside the bounded Docker/QEMU lab and differential compatibility court foundation (D68, working tree on `bbd69e0`)

- **Scope of change:** no production Rust source/dependency change. Added
  bounded lab compat tooling/docs only: `lab/compat_court.sh`
  (`compat-observation/1`, `compat-compare/1`, fixture self-test, container
  and guest reference attempts, Pikes observation, comparison, `all`
  summary), `lab/compat-fixtures/{reference,pikes}-contract-fixture.txt`
  (harness contract fixtures only, explicitly not execution evidence),
  `lab/hyprland_image.sh`, `lab/hyprland.lock`,
  `lab/hyprland-packages.lock`, `lab/run` (`compat-image`, `compat-court` +
  cached verification), `lab/manifest.env` compat pins/timeouts/guest memory
  `PIKES_GUEST_COMPAT_MEMORY=1024M`. Primary `lab/image.lock`,
  `PIKES_IMAGE_TAG` and `lab/guest.lock`/immutable guest artifacts unchanged.
- **Commands actually run (all through `./lab/run` inside Docker; no host
  commands/tests; no Python; offline execution):**

  | Command | Result | Fresh artifact / notes |
  |---|---|---|
  | `./lab/run doctor` | **PASS** | `doctor-1798311412`; 4 GiB/0 swap/2 CPU/256 PID, uid/gid 1000, no devices/network, image id `sha256:6d8af236…`, no Python, QEMU 11.1.4, disk state 12,919 MiB / docker 8,287 MiB free |
  | `./lab/run compat-image` | **PASS (cached verified)** | offline verification against `lab/hyprland.lock`; optional layer `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell-compat-hyprland0.57.2` id `sha256:a7c5b81120956684eebed5148195482ef3af6e75f6dc095ded0acb1130a86341`, Hyprland `0.57.2-5`, builder script sha256 matches lock |
  | `./lab/run compat-court --mode self-test` | **PASS (harness contract only)** | `compat-court-1798311414`; fixture comparator + missing-key DIFF + unknown UNKNOWN + schema rejection; 0 s, peak 8,515,584 B; explicitly `real_hyprland_execution=no` |
  | `./lab/run compat-court --mode reference` | **BLOCKED (expected)** | `compat-court-1798311447`; container exit 10 / launcher exit 3, 0 s, peak 18,874,368 B; `Hyprland --verify-config` exit 0, run exit **134**, `terminate called after throwing an instance of 'std::runtime_error'; what(): CBackend::create() failed!`, no Wayland socket; env: `dev_dri=absent`, `seatd_sock=absent`, `logind=absent`, `wayland_display=unset`, `display=unset`; Aquamarine strings include `libseat: failed to open a seat`, `Cannot open backend: no allocator available`, `DRM Backend failed`, `No backend could be opened` |
  | `./lab/run compat-court --mode guest` | **PASS / RAN** | `compat-court-1798311416` (also fresh in `all`); 16 s, peak 1,208,999,936 B, `oom_kill=0`, `timed_out=no`; guest kernel `7.3.9-arch1-1` and initramfs/config hashes verified against `lab/guest.lock`; Hyprland binary sha256 `ea127b5f57f4adc41b9a4151033042107300e9292cd21f95d05b007ef33af4a4`; `seatd=socket_ready`; DRM `card0` faux/vkms + `card1` virtio-pci/Virtual-2 selected; ready 3 s; wayland socket `wayland-1`; `hyprctl_clients=1`, `foot_mapped=yes`, `grim_exit=0`, PNG 5585 bytes, magic `89504e470d0a1a0a`, IHDR `00000140000000f0` (320×240); runtime staging removed after run (artifact ~88 KB) |
  | `./lab/run compat-court --mode pikes` | **PASS** | `compat-court-1798311450`; 1 s, peak 23,420,928 B; real `wayland-info` 32 lines/10 interfaces; adapter JSON `workspace:1`, `workspaceCount:3`, `windowsTotal:1`, `windows[0].appId=compat-foot`, `layersMapped:0`; fixed observation rows `workspace.count=3`, `workspace.active=1`, `client.count=1`, `client.foot.mapped=yes`, `layer.waybar.mapped=unknown` |
  | `./lab/run compat-court --mode all` | **PASS** | `compat-court-1798311480` (840 KB); 17 s, container exit 0, peak **1,218,691,072 B**, requested 4,294,967,296 B, memory.events `oom 0 oom_kill 0`, pids.peak 26, cpu usage 18,364,931 µs / throttled 123 µs; summary: self-test PASS (harness only), container BLOCKED, guest RAN, `real_hyprland_executed=yes`, pikes PASS, comparison available |

- **Reference execution evidence (real, unmodified, from fresh
  `compat-court-1798311480`):**
  - version: `Hyprland 0.57.2 built from branch v0.57.2 at commit
    11cbc6c577b84ffb1edf4df3fc5b6128c3ae6947 clean (VERSION: bump to 0.57.2).`;
    `hyprctl -j version` reports the same branch/commit and
    `buildAquamarine: 0.16.0`.
  - backend: Aquamarine DRM backend on `/dev/dri/card1` (`virtio_gpu`,
    connector/monitor `Virtual-2`, 320×240, `Red Hat Inc. QEMU Monitor`);
    `CDRMRenderer` on `/dev/dri/renderD128`; `Using: OpenGL ES 3.2 Mesa
    26.3.2-arch1.1`, `Vendor: Mesa`, `Renderer: llvmpipe (LLVM 23.1.5, 128
    bits)`; `AQ_NO_MODIFIERS` enabled; Wayland-backend attempt failed with no
    parent compositor and fell back; VKMS `card0` enumerated but not selected.
  - client/presentation: real unmodified `wayland-info` enumerated **73**
    globals; real unmodified `foot 1.29.0-2` (`--app-id=compat-foot`) mapped
    and visible in `hyprctl clients` (`mapped: 1`, `at: 21,21`, `size:
    278,198`, workspace 1; `hyprctl_clients=1`); real `grim 1.5.0-2` captured
    320×240 PNG (5585 B, sha256 recorded in receipt, valid PNG magic/IHDR).
  - IPC/config: `.socket.sock` and `.socket2.sock` present; `hyprctl -j
    version|monitors|workspaces` and `configerrors` work; minimal Lua config
    (`misc/animation/debug`) accepted with empty `configerrors`.
- **Differential comparison (fresh `compat-court-1798311480/compare.txt`):**
  **82 rows: 9 MATCH, 71 DIFF, 1 UNKNOWN, 1 ARCHITECTURAL_DIFFERENCE.**
  MATCH rows: `client.count` 1=1, `client.foot.mapped` yes=yes,
  `workspace.active` 1=1, and shared globals
  `wl_shm=2`, `wl_subcompositor=1`, `wl_output=4`,
  `wl_data_device_manager=3`, `zxdg_output_manager_v1=3`,
  `ext_session_lock_manager_v1=1`. DIFF rows include 73 vs 10 exposed global
  sets and protocol versions (`wl_compositor` 6 vs 5, `xdg_wm_base` 7 vs 1,
  `wl_seat` 9 vs 5, `zwlr_layer_shell_v1` 5 vs 4), workspace count 1 vs 3,
  config fixture (`hyprland-lua-minimal-no-configerrors` vs
  `default-session-no-config-fixture`), IPC surface (`hyprland-socket1+socket2`
  vs `pikes-native-ctl+adapter`) and `hyprctl` support
  (`supported_measured` vs `unsupported_explicit`). UNKNOWN:
  `layer.waybar.mapped` (unknown on both sides; waybar not launched in this
  foundation slice). ARCHITECTURAL_DIFFERENCE: `recovery.worker_restart`
  (reference `not_applicable_no_worker_architecture` vs Pikes
  `supported_preserves_client_connection`) — recorded as architecture
  difference, not compatibility equivalence. No performance comparison is
  claimed.
- **Validation NOT RUN (justified):** Rust `fmt`/`fmt-fix`/`clippy`/`test` —
  no Rust source, tests, Cargo manifest/lock or feature changed; all additions
  are POSIX sh/awk lab scripts, fixtures and docs. Existing app/wm/layer/lock/
  fallback/omarchy/control-plane/session-fallback courts and authority-boundary
  tests — no shared Rust/protocol code changed (self-test + Pikes observation
  exercise the existing authority/adapter only in the compat container demo).
  Existing guest courts — immutable `lab/guest.lock` artifacts unchanged;
  compat guest itself re-verified their hashes before boot. Full 100k/bench —
  presentation/input/recovery hot path unchanged. `./lab/run build` separate
  compile NOT RUN because `compat-court --mode pikes` compiled the existing
  `pikes` debug binary offline with `--features lab-hooks` (cargo build
  succeeded in the bounded container).
- **What this proves:** inside the bounded lab, the real pinned unmodified
  Hyprland 0.57.2 reference can start on a synthetic QEMU TCG DRM/virtio-gpu
  output with Mesa llvmpipe software rendering, expose a Wayland socket and
  IPC, accept a real unmodified `foot` client, enumerate globals and render a
  real screenshot; the unprivileged Docker container without DRM/seat/logind/
  parent Wayland cannot start it and fails with the captured exit-134
  `CBackend::create() failed!` error; the differential harness normalizes and
  compares reference and Pikes observations with explicit categories and
  honest DIFF/UNKNOWN/ARCHITECTURAL_DIFFERENCE handling; the fixture self-test
  validates only the comparator contract and is labeled as such.
- **Honest non-claims / remaining unverified:** real Hyprland was **not** run
  in the host/container default environment, over a physical GPU/DRM/KMS/
  scanout, with hardware acceleration or real seatd/logind/VT/PAM; the guest
  run uses synthetic QEMU TCG + llvmpipe and a guest-local root-run `seatd`.
  Actual Omarchy shell/plugins/`omarchy-shell` IPC/`Quickshell.Hyprland`/
  config/keybinding/layer/Xwayland/stock acceptance workflows were **NOT RUN**;
  real Hyprland supervisor fallback integration remains OPEN/contract-only;
  layer/panel row and full Omarchy workflow fixtures remain unknown/open; no
  drop-in compatibility, Hyprland emulation, physical GPU or performance
  equivalence is claimed.

## Record: control-plane layout generation, explicit window targets, production session env preservation and busy-desktop regression court (D69/D70/D71, working tree on `0d22ec3`)

- **Scope of change:** `pikes-control` protocol bumped to v2 with three
  distinct stamps: `authority_state_generation` (existing), `layout_generation`
  (layout/security intent only) and `presentation_seq` (worker presented
  frames); explicit stable monotonic never-reused `window_id` per
  xdg_toplevel; closed action changed from implicit focused-window move to
  `layout.move_window` with required `window_id` + `target_workspace` (1..=3);
  mutations bound to `expected_session_id` + `expected_layout_generation`
  (`stale_session`/`stale_layout_generation`/`unknown_window`/`window_gone`);
  rollback supersession checks layout intent + live non-reused window identity
  (not content/presentation) and lock/unlock advances layout generation;
  presentation promotion accepts worker ack watermark >= transaction scene
  generation with unchanged layout intent; supervisor production default now
  preserves the real desktop session environment for both managed authority
  and fallback with private 0700 generation runtime subdirs
  `$XDG_RUNTIME_DIR/pikes/<authority-1|fallback-1>`, strips stale compositor/
  session vars, and keeps `--isolated-test-env` for lab fixtures. Files:
  `src/core/{control,control_presentation,layer,wm,journal}.rs`,
  `src/session/{mod,control_plane,status}.rs`, new
  `src/session/window_identity.rs`, `src/control_cli.rs`, `src/main.rs`,
  `src/supervisor.rs`, `lab/session-supervisor-fixture.sh`, tests
  `control_plane.rs`/`control_plane_court.rs`/`session_supervisor.rs`/
  `session_fallback_court.rs`/`architecture_budget.rs`/`bench.rs`, docs.
- **Generation increment rules (D69):** `layout_generation` advances only via
  centralized `SessionState::bump_layout_generation` and structural intent
  checks (`wm_layout_equal` + `layer::layout_intent_changed` in
  `apply_scene_target`): window map/unmap/destroy/remap, WM tiling/workspace
  membership/order/active/focus/window set, output geometry, layer stack/
  layer/geometry/exclusive-zone/margin maps, and lock/security transitions
  (enter/locked/lost/unlock, lock-surface register/drop). It does not advance
  on content snapshots/commits (visible or hidden), frame/presentation
  sequence, worker/presenter restart/recovery/epoch/fallback, pointer motion,
  modifier/key state, journal writes or control reads. Window ids are assigned
  at first map, kept across unmap/remap, retired on destroy/disconnect, and the
  monotonic counter is never rewound or reused within an authority session
  (Wayland object-id reuse protection), enforced by tests.
- **Presentation race root cause/fix (D69/D70):** the previous promotion
  required exact `scene_acked_generation == transaction scene_generation`; when
  concurrent visible content/frame commits advanced the scene generation and
  were acked first (or an ack covered a later scene), the pending transaction
  was marked skipped and `control_transaction_presented` was never emitted, so
  waiting clients could flake. Fix: promote pending presentation when
  `acked_scene_generation >= transaction scene_generation` while transaction
  layout intent is still current, record the actual `acked_scene_generation`
  in the event, and mark hidden-only/no-scene-change transactions accepted
  without a presented milestone. `tests/control_plane_court.rs::read_presented_output`
  now waits on explicit evidence (`scene_acked_generation >= scene_generation`,
  `presentation_seq > 0`, `confirmation_level=presented_worker_confirmed`); no
  sleeps.
- **Busy-desktop regression matrix (default tests + court busy-desktop test):**
  high-rate visible content commits -> layout generation unchanged, conditional
  layout apply succeeds; video-like continuous visible animation -> succeeds;
  hidden-window animation -> succeeds; target window destroyed/reused/unmap
  semantics -> `unknown_window` rejection (and unmap/remap keeps stable id while
  advancing layout generation); relevant layout/focus/workspace change ->
  `stale_layout_generation`; locked session -> `locked`; lock followed by
  unlock -> pre-lock transaction rejected (layout generation advanced, also
  supersession); authority restart -> `stale_session` and non-portable rollback;
  renderer (worker) kill/recovery -> expected `layout_generation` unchanged,
  conditional apply succeeds, rollback restores pixels with explicit
  presentation evidence; validate prediction includes layout delta and
  `presentation_independent:true`. New `tests/control_plane.rs` default tests:
  `control_plane_busy_desktop_generation_and_window_target_matrix`,
  `control_plane_renderer_restart_preserves_layout_generation_and_rollback_pixels`;
  ignored court test
  `control_plane_court_busy_desktop_conditional_layout_and_presentation_evidence`.
- **Environment preservation matrix (D70):** production default preserves
  HOME, `XDG_CONFIG_HOME`/`XDG_DATA_HOME`/`XDG_CACHE_HOME`/`XDG_STATE_HOME`,
  `DBUS_SESSION_BUS_ADDRESS`, `PIPEWIRE_REMOTE`/user PipeWire vars, locale,
  PATH, other user vars and Omarchy config/themes for authority and fallback;
  sets child `XDG_RUNTIME_DIR` to private 0700
  `$XDG_RUNTIME_DIR/pikes/<authority-1|fallback-1>` (gate at
  `<subdir>/gate`); strips `WAYLAND_DISPLAY`, `WAYLAND_SOCKET`, `WAYLAND_*`,
  `HYPRLAND_*`, `PIKES_*`, `DISPLAY`, `XAUTHORITY`, `XDG_CURRENT_DESKTOP`,
  `XDG_SESSION_DESKTOP`, `SWAYSOCK`, `I3SOCK`, `DESKTOP_STARTUP_ID`,
  `XDG_ACTIVATION_TOKEN`; authority gets `WAYLAND_DISPLAY=wayland-0`, fallback
  inherits none; receipt records `env_policy=production|isolated_test_fixture`.
  Explicit `--isolated-test-env` reproduces cleared-env private fixture
  home/runtime under `--runtime-root`; login/reauth/admission/retirement rules
  unchanged.
- **Commands actually run (all through `./lab/run` inside the bounded Docker
  lab; no host cargo/tests, no Python; offline execution):**

  | Command | Result | Fresh artifact / notes |
  |---|---|---|
  | `./lab/run doctor` | **PASS** | `doctor-1798316357`; 4 GiB/0 swap/2 CPU/256 PID, uid/gid 1000, seccomp/noprivs/caps, no host env/socket/display/network, 0 s, peak 8,331,264 B |
  | `./lab/run fmt-fix` / `fmt` | **PASS** | `fmt-fix-1798316375`, `fmt-1798316376` |
  | `./lab/run clippy` | **PASS** | default `--all-targets -D warnings`; `clippy-1798316377` |
  | `./lab/run shell -- cargo clippy --locked --offline --features lock-fixture,lab-hooks,accelerated-gl --all-targets -- -D warnings` | **PASS** | feature clippy for touched court/feature code; `shell-1798316386` |
  | `./lab/run test` | **PASS** | 270 passed / 0 failed / 24 ignored, 42 s, peak 1,230,135,296 B, `oom_kill=0` (`test-1798316394`) |
  | `./lab/run faults` | **PASS** | copy+arena **101/101** recoveries, `faults-1798316440` (2 s, peak 24,788,992 B) |
  | `./lab/run app-court` / `wm-court` / `layer-court` / `lock-court` | **PASS** | 2/2, 2/2, 2/2, 4/4 (`app-court-1798316444`, `wm-court-1798316445`, `layer-court-1798316446`, `lock-court-1798316446`) |
  | `./lab/run fallback-court` / `omarchy-court` / `session-fallback-court` | **PASS** | 7/7, 1/1, **9/9** (`fallback-court-1798316451`, `omarchy-court-1798316472`, `session-fallback-court-1798316474`; contract-only, real Hyprland NOT RUN) |
  | `./lab/run control-plane-court` | **PASS** | **3/3** (`control-plane-court-1798316482`, 1 s, peak 199,208,960 B): real foot + deterministic fixtures + busy-desktop conditional layout with explicit presentation evidence |
  | `./lab/run budget` | **PASS** | **34 files, 25,305 SLOC**; `session/mod.rs` 6,963 raw/5,662 SLOC; `control.rs` 2,183; `control_presentation.rs` 407; `control_plane.rs` 1,728; `control_cli.rs` 725; deps 64/70/125; binary 28,004,520 / 2,835,952 B; ready RSS 4,516 KiB; idle 0 ns/0 switches; arena minflt 0, 5,200 slots, 0 retiring, 384,000,000 snapshot bytes; interference 592 ok/0 err PASS (`budget-1798316487`, 30 s, peak 801,746,944 B) |
  | `./lab/run footprint` | **PASS** | unstripped **28,004,520 B**, stripped **2,835,952 B**, savings **25,168,568 B**; deps 64/70; hooks absent; hook flags rejected; supervisor fail-closed exit 3; diagnose 1815 B/schema/export yes; baseline RSS **4,400 KiB** (`footprint-1798316519`, 1 s, peak 67,084,288 B) |
  | `./lab/run bench` | **PASS** | **15/15** release tests, 4 s, peak 30,662,656 B, `oom_kill=0` (`bench-1798316522`); allocation/idle budgets PASS; interference 592 ok/0 err, frame p50/p99 115.5/289.2 -> 179.5/291.1 us, input 41.9 -> 54.2 us |
  | `./lab/run faults-extended --suite integrated --shard 0 --shards 100 --debug --timeout 1200 --max-seconds 180` | **PASS** | bounded integrated smoke **1000/1000**, wall 12,607 ms, 17 s container, peak 548,679,680 B, `forbidden_frames_total=0` (`faults-extended-1798316535`) — run because shared authority/control/state changed |
  | `./lab/run drm-session-court --count 2` | **PASS** | synthetic QEMU TCG/VKMS guest only (label: synthetic/guest-vkms/writeback-oracle-640x480, not physical GPU/R2/R3): seed 20261225, count 2, recoveries 2, oracle exact, guest_wall 5 s/build 5 s, kill_to_restored 178..194 ms, detect 0..19,118 us, recover 100,616..110,117 us, authority binary sha256 `8f2303cd0ebdd964041c9f7b022733181bb2e54af003cf231440a5b3c8d2fe7c` (`drm-session-court-1798316554`, 10 s, peak 578,150,400 B) — short guest run because authority/session state/control changed |
  | full 100,000-recovery headless/WM/integrated campaigns | **NOT RUN** | recovery/epoch/fencing/worker IPC composition state machines unchanged; the diff changes authority control-state accounting, layout/window-id tracking, supervisor env handling and tests; bounded integrated 1000/1000 smoke + 101x2 faults + all courts + short synthetic guest court cover the diff; full campaign remains a separate gate. |

- **What this proves:** inside the bounded lab, layout generation is independent of
  content/presentation/worker recovery (busy-desktop matrix incl. high-rate
  visible commits, video-like animation, hidden animation, renderer restart,
  prediction with `presentation_independent:true`); layout/focus/workspace/
  lock-unlock changes invalidate conditional transactions; explicit stable
  window ids resist Wayland object-id reuse and unmap/remap preserves identity;
  rollback restores byte-exact pixels with explicit worker presentation
  evidence; production supervisor preserves the real desktop environment while
  isolating each generation's runtime dir; presentation flake root cause is
  fixed with watermark-based evidence and no sleeps.
- **Honest non-claims / remaining unverified:** local same-UID private-socket
  CLI trust only (no delegated/scoped agent permissions); no
  `scanout_kernel_confirmed` on software headless; one layout action
  (`layout.move_window`) only; coarse layout generation semantics (no
  dependency tracking); no LLM/model/inference/network/durable journal; real
  Omarchy shell/Hyprland workflows still open; no physical GPU/seat/logind/
  PAM/VT/DRM; auth/diagnose/supervisor-court remains contract-only for real
  Hyprland; budgets/footprint are lab regression measures, not hardware/
  real-time guarantees; full 100k NOT RUN as justified above.

## Record: differential row classification taxonomy and fail-closed release compatibility gate (D72, working tree on 5ac26a3)

- **Scope of change:** no production Rust source/dependency change. Added
  `lab/compat-requirements/requirements-v1.tsv` (`compat-requirements/1`, 82
  explicit observed row ids: 14 `required_omarchy`, 30
  `required_app_interop`, 28 `optional`, 9 `intentional_exclusion`, 1
  `pikes_advantage`; 44 `required_for_gate=yes`, every row with rationale tied
  to pinned Omarchy Quattro `v4.6.3` target profile); updated
  `lab/compat_court.sh` (manifest-classified `compat-compare/2` report with
  per-category counts, incompleteness and strict observation/report validation;
  fail-closed `gate_evaluate`/`run_gate`; gate self-test matrix); updated
  `lab/run` (`compat-gate [--self-test | --reference PATH --pikes PATH]`,
  help, dispatch); `lab/manifest.env` (`PIKES_COMPAT_GATE_TIMEOUT=300`); docs.
  No production authority/worker/adapter behavior changed; no new crate; no
  Python.
- **Commands actually run (all through `./lab/run` inside Docker; no host
  cargo/tests; no Python; offline execution):**

  | Command | Result | Fresh artifact / notes |
  |---|---|---|
  | `./lab/run doctor` | **PASS** | `doctor-1798317128`; 4 GiB/0 swap/2 CPU/256 PID, uid/gid 1000, no devices/network/Python, pinned image/Omarchy v4.6.3, 0 s, peak 8,364,032 B |
  | `./lab/run shell -- sh -n /pikes/lab/compat_court.sh` and `... /pikes/lab/run` | **PASS** | `shell-1798317018`/`shell-1798316944`; both POSIX scripts syntax-checked inside lab |
  | `./lab/run compat-court --mode self-test` | **PASS (harness contract only)** | `compat-court-1798317017`; report v2 classification, missing-key DIFF, UNKNOWN, schema/malformed/duplicate/empty rejection; `real_hyprland_execution=no` |
  | `./lab/run compat-gate --self-test` | **PASS (harness contract only)** | `compat-gate-1798317017`; 15 cases: pass, req_diff, req_unknown, req_missing_one, req_missing_both, optional_diff, unclassified, empty, schema_mismatch, malformed, duplicate_key, missing_role, truncated, report_bad_counts, report_truncated; results in `gate-self-test/results.txt` |
  | `./lab/run compat-court --mode all` | **PASS (diagnostic)** | `compat-court-1798317020`; 18 s, container peak 1,215,819,776 B, `oom_kill=0`, `timed_out=no`; self-test PASS, container reference BLOCKED exit 134, guest real Hyprland RAN (73 globals, foot mapped, grim 5585 B PNG 320×240), Pikes observation PASS; comparison `compat-compare/2` with classification/incompleteness summary; `release_gate=separate_command_compat-gate_not_run_by_diagnostic_all` |
  | `./lab/run compat-court --mode compare --reference lab/artifacts/compat-court-1798317020/reference-observation.txt --pikes lab/artifacts/compat-court-1798317020/pikes-observation.txt` | **PASS (deterministic)** | `compat-court-1798317128`; output byte-identical to `compat-court-1798317020/compare.txt` |
  | `./lab/run compat-gate --reference lab/artifacts/compat-court-1798317020/reference-observation.txt --pikes lab/artifacts/compat-court-1798317020/pikes-observation.txt` | **FAIL (expected honest gate failure)** | `compat-gate-1798317039`, 1 s, peak 8,376,320 B, container exit 1; `validation=PASS`, `required_total=44`, `required_match=9`, `required_failed=35`, `required_missing_value=26`, `missing_required_rows=0`, `unclassified_rows=0`, `reason=required_rows_failed`; non-gating `optional_nonmatch=28`, `intentional_exclusion_nonmatch=9`, `pikes_advantage_nonmatch=1` |

- **Fresh differential comparison (`compat-court-1798317020/compare.txt`):**
  raw **82 rows: 9 MATCH, 71 DIFF, 1 UNKNOWN, 1
  ARCHITECTURAL_DIFFERENCE** (same raw row set as D68, unchanged counts).
  Per category: `required_omarchy` 14 rows (2 MATCH, 11 DIFF, 1 UNKNOWN; 14
  gating), `required_app_interop` 30 rows (7 MATCH, 23 DIFF; 30 gating),
  `optional` 28 rows (28 DIFF, non-gating), `intentional_exclusion` 9 rows
  (9 DIFF, non-gating), `pikes_advantage` 1 row (1 ARCHITECTURAL_DIFFERENCE,
  non-gating). `incompleteness`: `unclassified=0`, `missing_required=26`
  (required rows present in the real Hyprland guest observation but missing
  from the Pikes observation side: ext-data-control, ext-foreign-toplevel-list
  and image-capture sources, ext-idle-notifier, ext-image-copy-capture,
  wp-cursor-shape, wp-fractional-scale, wp-single-pixel-buffer, wp-viewporter,
  xdg-activation, xdg-wm-dialog, xwayland-shell, zwlr-data-control,
  zwlr-foreign-toplevel, zwlr-output-manager, zwlr-screencopy,
  zwp-idle-inhibit, zwp-keyboard-shortcuts-inhibit, zwp-linux-dmabuf,
  zwp-pointer-constraints, zwp-primary-selection, zwp-relative-pointer,
  zwp-text-input v1/v3, zxdg-decoration).
- **Fresh release gate (`compat-gate-1798317039/gate.txt`): `status=FAIL`.**
  Required rows: 44 total, 9 MATCH (`client.count`, `client.foot.mapped`,
  `workspace.active`, `protocol.ext_session_lock_manager_v1`,
  `protocol.wl_data_device_manager`, `protocol.wl_output`, `protocol.wl_shm`,
  `protocol.wl_subcompositor`, `protocol.zxdg_output_manager_v1`), 35 failed = 12 `required_omarchy` + 23
  `required_app_interop`: 26 `missing_required_value`, 8 `required_diff`, 1
  `required_unknown`. Failing `required_omarchy` rows: `config.accepted` DIFF,
  `ipc.hyprctl` DIFF, `ipc.surface` DIFF, `layer.waybar.mapped` UNKNOWN,
  `protocol.zwlr_layer_shell_v1` DIFF (5 vs 4), `workspace.count` DIFF (1 vs
  3), and missing on Pikes: `protocol.ext_idle_notifier_v1`,
  `protocol.xwayland_shell_v1`, `protocol.zwlr_foreign_toplevel_manager_v1`,
  `protocol.zwlr_output_manager_v1`, `protocol.zwlr_screencopy_manager_v1`,
  `protocol.zwp_idle_inhibit_manager_v1`. Failing `required_app_interop` rows:
  DIFF `protocol.wl_compositor` (6 vs 5), `protocol.wl_seat` (9 vs 5),
  `protocol.xdg_wm_base` (7 vs 1); missing on Pikes: `protocol.ext_data_control_manager_v1`,
  `protocol.ext_foreign_toplevel_image_capture_source_manager_v1`,
  `protocol.ext_foreign_toplevel_list_v1`,
  `protocol.ext_image_copy_capture_manager_v1`,
  `protocol.ext_output_image_capture_source_manager_v1`,
  `protocol.wp_cursor_shape_manager_v1`,
  `protocol.wp_fractional_scale_manager_v1`,
  `protocol.wp_single_pixel_buffer_manager_v1`, `protocol.wp_viewporter`,
  `protocol.xdg_activation_v1`, `protocol.xdg_wm_dialog_v1`,
  `protocol.zwlr_data_control_manager_v1`,
  `protocol.zwp_keyboard_shortcuts_inhibit_manager_v1`,
  `protocol.zwp_linux_dmabuf_v1`, `protocol.zwp_pointer_constraints_v1`,
  `protocol.zwp_primary_selection_device_manager_v1`,
  `protocol.zwp_relative_pointer_manager_v1`,
  `protocol.zwp_text_input_manager_v1`, `protocol.zwp_text_input_manager_v3`,
  `protocol.zxdg_decoration_manager_v1`. `unclassified_rows=0`. No required
  row was downgraded or omitted to force a pass; the gate asserts the honest
  open state.
- **Gate self-test matrix (fresh `compat-gate-1798317017/gate-self-test/results.txt`,
  harness-contract only):** PASS cases `pass` (44/44 required MATCH, 1
  pikes_advantage ARCHITECTURAL_DIFFERENCE, 28 optional + 9 intentional
  exclusions all MATCH) and `optional_diff` (required all MATCH; optional and
  intentional_exclusion DIFF + pikes_advantage architectural difference
  non-gating). FAIL cases: `req_diff` (required DIFF),
  `req_unknown` (required UNKNOWN), `req_missing_one` (required missing one
  side), `req_missing_both` (required row absent both sides),
  `unclassified` (extra observed row not in manifest), `empty` (no rows),
  `schema_mismatch` (compat-observation/999), `malformed` (malformed line),
  `duplicate_key` (duplicate row key), `missing_role` (missing role),
  `truncated` (required rows missing from truncated observation),
  `report_bad_counts` and `report_truncated` (tampered/truncated
  `compat-compare/2` rejected by `gate_evaluate`). Each case records
  expect/result/status/reason in `gate-self-test/results.txt`; labeled
  `scope=harness-contract-only fixture_backed=yes real_hyprland_execution=no`.
- **Validation NOT RUN (justified):** Rust `fmt`/`fmt-fix`/`clippy`/`test`,
  authority-boundary, app/wm/layer/lock/fallback/omarchy/control-plane/
  session-fallback courts and full 100k/bench — no Rust source, tests,
  Cargo manifest/lock, protocol or shared authority/presenter/input hot path
  changed; all changes are POSIX sh/awk lab tooling, a tracked TSV manifest
  and docs. `./lab/run shell -- sh -n` syntax checks ran inside the lab.
  Primary image and immutable guest artifacts/`lab/guest.lock` unchanged;
  compat guest re-verified them before boot. Fresh `compat-court --mode all`
  exercised the existing authority/adapter and real pinned Hyprland guest.
- **What this proves:** inside the bounded lab, every observed differential
  row is explicitly classified by a tracked versioned manifest; report v2
  exposes per-category counts and incompleteness; diagnostic compare/all
  remains informational while reporting classification; the release gate
  rejects required DIFF/UNKNOWN/missing, unclassified rows and
  empty/malformed/truncated/duplicate/schema-mismatch/inconsistent inputs
  (including tampered reports) without vacuous pass; and the current real
  observation pair honestly FAILS the release gate with 35 failing required
  rows across both required categories.
- **Honest non-claims / remaining unverified:** classification is an initial
  taxonomy grounded in the pinned Omarchy v4.6.3 target profile, not a
  completed audit of real Omarchy shell/plugin dependencies; harness and gate
  self-tests are fixture contracts only, not Hyprland or Pikes execution
  evidence; real comparison remains limited to the current reference fixture
  shape/workloads (73 globals, workspace/client/foot/layer/config/IPC rows, one
  guest-TCG/llvmpipe synthetic DRM reference observation, no physical GPU or
  real Omarchy shell/config/keybinding/Lua/IPC/Xwayland workflows);
  `required_omarchy`/`required_app_interop` rows are not asserted to be a
  complete set of future observed requirements and must evolve; optional
  DIFF rows are non-gating by decision, not support; the real release gate is
  OPEN / FAIL.

## Record: repeated statistical control-plane performance court with tighter latency targets and fairness investigation (D73, working tree on 59279b0)

- **Scope of change:** no production Rust source, Cargo manifest/lock,
  protocol or shared authority/event-loop behavior changed. Added
  `tests/perf_court.rs` (ignored bounded statistical court: 5 patterns × 5
  interleaved paired trials, 100 frames + 100 input samples per phase, real
  Wayland SHM client over release software/arena authority+worker, separate
  reader noise/load driver threads using public bounded `pikes::ctl`); updated
  `lab/budgets.env` (`PERF_COURT_*` tighter targets + outer ceilings retained),
  `lab/budget.sh` (runs perf court with `--ignored --exact`), `lab/run`
  (`perf-court` command/help/dispatch), `lab/manifest.env`
  (`PIKES_PERF_COURT_TIMEOUT=600`); docs
  `architecture-budget.md`, `contracts.md` §34/§36, `decisions.md` D73,
  `control-plane.md`, `README.md`. No new dependency, no Python, offline bounded
  lab only.
- **Commands actually run (all through `./lab/run` inside the bounded Docker
  lab; no host cargo/tests/installs; no Python; offline execution):**

  | Command | Result | Fresh artifact / notes |
  |---|---|---|
  | `./lab/run doctor` | **PASS** | `doctor-1798317695`; 4 GiB/0 swap/2 CPU/256 PID, uid/gid 1000, no devices/network/Python, pinned image/Omarchy v4.6.3, fresh |
  | `./lab/run fmt-fix` / `fmt` | **PASS** | `fmt-fix-1798317558`, `fmt-1798317560` |
  | `./lab/run clippy` | **PASS** | default `--all-targets -D warnings` incl. new `tests/perf_court.rs`; `clippy-1798317561` |
  | `./lab/run shell -- cargo clippy --locked --offline --features lock-fixture,lab-hooks,accelerated-gl --all-targets -- -D warnings` | **PASS** | feature clippy; `shell-1798317561` |
  | `./lab/run shell -- sh -n /pikes/lab/run` and `... /pikes/lab/budget.sh` | **PASS** | `shell-1798317696` |
  | `./lab/run test` | **PASS** | **270 passed / 0 failed / 25 ignored** (new ignored perf court included), 29 s container, peak 357,191,680 B, `oom_kill=0` (`test-1798317580`) |
  | `./lab/run faults` | **PASS** | `faults-1798317614`: copy **101/101**, arena **101/101** |
  | `./lab/run app-court` / `wm-court` / `layer-court` / `lock-court` | **PASS** | 2/2, 2/2, 2/2, 4/4 (`app-court-1798317616`, `wm-court-1798317617`, `layer-court-1798317617`, `lock-court-1798317618`) |
  | `./lab/run fallback-court` / `omarchy-court` / `control-plane-court` / `session-fallback-court` | **PASS** | 7/7, 1/1, **3/3**, 9/9 (`fallback-court-1798317619`, `omarchy-court-1798317623`, `control-plane-court-1798317624`, `session-fallback-court-1798317625`) |
  | `./lab/run perf-court` ×5 fresh after final formatting/refactor | **PASS 5/5** | `perf-court-1798317565`, `-1798317568`, `-1798317569`, `-1798317571`, `-1798317572`; each 25 paired trials, 1 passed/0 failed/1 ignored in ~1.2 s test, container 1 s, peak ~29–30 MB, `oom_kill=0`; all `perf_court: budget=PASS` |
  | `./lab/run budget` | **PASS** | `budget-1798317650`, 5 s, peak 67,219,456 B, `oom_kill=0`; SLOC 25,305/34 files; deps 64/70/125; binary 28,004,520/2,835,952 B; ready RSS 4,604 KiB; idle 0 ns/0 switches; arena minflt 0, 5,200 slots, 0 retiring, 384,000,000 snapshot bytes; outer interference 598 ok/0 err PASS; **perf-court tighter targets PASS** |
  | `./lab/run footprint` | **PASS** | `footprint-1798317662`, peak 67,133,440 B; unstripped **28,004,520 B**, stripped **2,835,952 B**, savings **25,168,568 B**; deps 64/70; hooks absent; hook flags rejected; supervisor fail-closed exit 3 `auth_required`/`unknown`; diagnose 1815 B/schema/export yes; baseline RSS **4,616 KiB** |
  | `./lab/run bench` | **PASS** | **15/15** release tests, 5 s, peak 30,101,504 B, `oom_kill=0` (`bench-1798317662`); arena/idle budgets PASS; outer interference 637 ok/0 err, frame p50/p99 116.2/257.1 → 181.3/273.4 µs, input 42.5→58.0 µs |
  | bounded integrated smoke 1000/1000 | **NOT RUN** | no production authority/control/event-loop change; diff is new test + lab budget/launcher + budgets/docs; perf-court exercises the unchanged shared authority/worker session |
  | `./lab/run drm-session-court --count 2` | **NOT RUN** | only test/lab/budgets/docs changed; no shared authority/IPC hot path changed |
  | full 100,000-recovery campaigns | **NOT RUN** | recovery/epoch/fencing/worker IPC state machines unchanged |

- **Methodology (exact):** `tests/perf_court.rs::control_plane_performance_court`
  launches one `--wm` release authority + software presentation worker over
  `arena` transport, connects a real `WmFixtureClient` with seat, commits an
  initial solid frame and waits quiescent/keyboard focus. It runs 5 patterns ×
  5 trials; trial order alternates baseline-first/concurrent-first per
  pattern+trial. Each phase measures 100 deterministic unique 320×240 solid
  frames and 100 synthetic-key press/release samples (50 pairs). **Frame
  latency** = `Instant::now()` before `commit_solid` until an independent
  observer reads a checksummed published output header whose full pixel slot
  matches the independently predicted solid scene (includes Wayland commit,
  snapshot/IPC, worker composition/output write, callback/release waits and
  verification; header changes polled with yield/20 µs backoff, full frame read
  only on change). **Input dispatch latency** = start before `ctl synthetic-key`
  press/release until the real Wayland client records the key event. **Control
  load patterns:** `single_reader` 1 mixed request thread (inspect
  workspace/scene/renderer/resources/policies/recovery/metrics, inspect
  surface --explain, events since 0, validate layout.move_window);
  `multi_reader` 4 mixed threads; `large_response` 3 threads cycling
  capabilities/inspect scene/resources/recovery/events; `many_connections` 6
  large-response threads (near 8-slot cap); `connection_churn` 1 legitimate
  mixed reader + 1 noise thread holding 3 partial/idle connections recycled at
  300 ms and issuing oversized-line (640 B), garbage bytes, truncated
  `status`/`journal`/unknown-command connections. Reader threads use
  `pikes::ctl::control_request` (one bounded request per connection), validate
  the canonical envelope on first response and check bounded JSON envelopes
  thereafter; transport failures/non-canonical responses count as legitimate
  errors; noise drops are counted separately. Per-phase authority+worker CPU is
  summed per-task `schedstat` ns (fallback `/proc` ticks×10 ms), context
  switches from `/proc/<pid>/status`, and driver-process CPU from
  `CLOCK_PROCESS_CPUTIME_ID`. Reported metrics: per-trial and pooled
  p50/p95/p99/max, per-trial mean/sd/min/max spreads, response bytes, noise
  attempts, CPU/context switches, invariants (worker PID unchanged, accepted/
  active connections 1, zero rejected/stale/duplicate commits,
  `control_pending=0`, FD growth ≤8).
- **Representative per-trial results (`perf-court-1798317572/console.log`;
  frame/input latencies in µs; order B=baseline_first, C=concurrent_first;
  `ctl` is concurrent pooled p99 µs):**

  | Pattern | Trial/order | Frame p50 B→C | Frame p99 B→C | Input p99 B→C | Control p99 | Control ok/err |
  |---|---|---|---|---|---|---|
  | single_reader | 0/B | 89.8→103.2 | 241.6→199.9 | 20.4→48.9 | 73.9 | 641/0 |
  | single_reader | 1/C | 79.7→93.0 | 128.9→619.6 | 22.3→46.8 | 79.4 | 655/0 |
  | single_reader | 2/B | 78.8→95.2 | 127.9→139.8 | 27.5→49.9 | 70.4 | 684/0 |
  | single_reader | 3/C | 79.8→94.0 | 116.7→167.4 | 34.4→68.7 | 71.6 | 656/0 |
  | single_reader | 4/B | 78.7→81.2 | 124.6→144.8 | 32.8→66.0 | 52.5 | 653/0 |
  | multi_reader | 0/C | 83.3→203.0 | 173.5→486.9 | 36.3→278.2 | 155.9 | 2177/0 |
  | multi_reader | 1/B | 82.6→181.2 | 122.1→281.0 | 37.5→183.5 | 117.6 | 2193/0 |
  | multi_reader | 2/C | 86.2→200.6 | 141.9→390.0 | 35.8→142.7 | 133.4 | 2284/0 |
  | multi_reader | 3/B | 83.7→191.2 | 144.6→688.3 | 37.1→154.3 | 125.4 | 2263/0 |
  | multi_reader | 4/C | 89.7→187.0 | 140.7→639.2 | 42.3→162.7 | 122.2 | 2269/0 |
  | large_response | 0/B | 81.4→258.0 | 152.6→416.7 | 34.9→161.5 | 308.7 | 1121/0 |
  | large_response | 1/C | 81.7→225.5 | 133.0→482.6 | 32.8→325.3 | 387.6 | 1082/0 |
  | large_response | 2/B | 81.3→260.3 | 125.1→465.4 | 32.7→268.5 | 277.9 | 1135/0 |
  | large_response | 3/C | 83.4→239.5 | 128.8→424.8 | 26.9→208.2 | 301.9 | 1067/0 |
  | large_response | 4/B | 81.3→242.1 | 127.3→478.3 | 36.3→293.4 | 284.6 | 1147/0 |
  | many_connections | 0/C | 91.3→282.0 | 149.2→662.8 | 37.6→639.8 | 675.4 | 1468/0 |
  | many_connections | 1/B | 85.6→308.9 | 120.9→534.4 | 44.6→694.7 | 667.7 | 1480/0 |
  | many_connections | 2/C | 82.5→276.3 | 132.8→559.7 | 34.2→424.6 | 536.9 | 1431/0 |
  | many_connections | 3/B | 82.4→309.9 | 139.1→621.7 | 22.0→529.6 | 649.4 | 1486/0 |
  | many_connections | 4/C | 90.7→291.2 | 130.0→688.0 | 71.6→422.9 | 724.5 | 1449/0 |
  | connection_churn | 0/B | 90.1→92.3 | 157.2→173.5 | 20.3→50.3 | 77.3 | 618/0 (noise 19) |
  | connection_churn | 1/C | 89.5→105.6 | 138.3→163.0 | 32.5→86.4 | 71.3 | 691/0 (noise 21) |
  | connection_churn | 2/B | 88.6→97.5 | 124.3→297.8 | 30.4→53.6 | 68.2 | 634/0 (noise 20) |
  | connection_churn | 3/C | 84.5→94.6 | 124.4→189.6 | 60.6→56.7 | 78.2 | 649/0 (noise 20) |
  | connection_churn | 4/B | 85.1→97.3 | 136.2→180.8 | 56.4→61.0 | 77.3 | 620/0 (noise 21) |

- **Aggregated results (`perf-court-1798317572`; pooled p50/p95/p99/max µs;
  CPU ms/frame and context switches mean; min throughput):**

  | Pattern | Pooled base frame p50/p99 | Pooled conc frame p50/p95/p99/max | Conc frame p99 mean±sd [min–max] | Frame p50/p99 delta max | Pooled input p99 base→conc | Control p99 (ok/err) | Frames/s min | Ctrl req/s min | CPU base→conc | Ctx sw base→conc |
  |---|---|---|---|---|---|---|---|---|---|---|
  | single_reader | 79.8/153.4 | 93.8/139.0/185.8/1581.7 | 254.3±205.6 [139.8–619.6] | 16.4/490.7 µs | 34.4→66.0 | 69.3 (3289/0) | 6471.5 | 36,361.6 | 0.0515→0.1523 | 403.4→693.8 |
  | multi_reader | 83.7/142.1 | 193.1/267.3/543.3/761.8 | 497.1±169.6 [281.0–688.3] | 119.8/543.7 µs | 42.3→180.2 | 128.8 (11186/0) | 3925.0 | 64,089.0 | 0.0537→0.3280 | 407.0→122.2 |
  | large_response | 81.7/133.0 | 249.7/367.9/478.3/533.0 | 453.6±30.7 [416.7–482.6] | 179.0/351.0 µs | 34.9→281.2 | 303.3 (5552/0) | 3330.1 | 27,270.0 | 0.0511→0.4077 | 403.4→145.0 |
  | many_connections | 85.2/138.3 | 293.3/492.5/621.7/970.2 | 613.3±65.6 [534.4–688.0] | 227.5/558.0 µs | 44.1→607.0 | 649.0 (7314/0) | 2792.7 | 26,308.3 | 0.0531→0.5518 | 405.4→131.0 |
  | connection_churn | 88.2/149.3 | 97.2/153.5/192.7/323.0 | 200.9±55.1 [163.0–297.8] | 16.1/173.6 µs | 42.1→66.9 | 72.8 (3212/0) | 6771.9 | 34,827.9 | 0.0526→0.1656 | 405.4→527.2 |

  Response bytes: mixed/churn max 12,846–13,039 B; large/many max **19,950 B**
  (capabilities = 81.2% of 24 KiB bound, 60.9% of 32 KiB global cap). Noise:
  `connection_churn` ~19–21 attempts/trial (partial/idle recycled at 300 ms,
  garbage/oversized/truncated included); never counted as legitimate errors.
  Invariants: worker PID unchanged, accepted/active connections 1, rejected/
  stale/duplicate commits 0, `control_pending=0`, FD 14→14; all 25 trials
  alternated order as designed.

- **Five-run stability and target derivation (fresh runs
  `1798317565/1798317568/1798317569/1798317571/1798317572`, worst observed
  across all 5 patterns × 5 runs):** frame p50 delta **227.5 µs** (target
  1,000,000 ns, 4.4× margin), frame p99 delta **595.8 µs** (target 2,000,000
  ns, 3.4×), pooled frame p99 **621.7 µs** / worst-trial frame p99 **727.9 µs**
  (target 5,000,000 ns, 8.0×/6.9×; outer ~51 ms), pooled input p99 **607.0 µs**
  / worst-trial input p99 **694.7 µs** (target 2,000,000 ns, 3.3×/2.9×; outer
  250 ms), pooled control p99 **679.7 µs** / worst-trial **740.5 µs** (target
  2,000,000 ns, 2.9×/2.7×; 0 errors), minimum throughput **2,792.7 frames/s**
  (target 1,000/s, 2.8×) and **24,826.2 control requests/s** (target 5,000/s,
  5.0×). Targets were also validated over earlier derivation batches; all
  fresh 5 runs plus the budget-invoked run passed. Outer ceilings
  `INTERFERENCE_P99_MULTIPLIER=5`, `INTERFERENCE_ADD_NS=50000000`,
  `INPUT_DISPATCH_MAX_NS=250000000` remain unchanged.
- **Fairness investigation (no fix/ablation because no material interference):**
  sustained control reads at the highest tested pressure (`many_connections`, 6
  concurrent large-response readers near slot cap) raised pooled frame p50
  85.2→293.3 µs and p99 138.3→621.7 µs and input p99 44.1→607.0 µs while
  control p99 was 649.0 µs with 7,314 ok/0 err and ≥2,792.7 frames/s /
  ≥26,308 control req/s. All absolute tails stayed sub-millisecond (worst
  pooled p99 0.62 ms frame / 0.61 ms input / 0.65 ms control), far below a
  16.7 ms 60 Hz frame budget; CPU rose from ~0.053 to ~0.552 ms/frame for the
  extra bounded control work; context switches were 405→131 mean for
  `many_connections` (control traffic keeps poll ready) and 403→694 for
  `single_reader`. No worker/connection change, no slot leak, no FD growth, no
  legitimate control errors. D35 per-iteration budgets and event-loop ordering
  were left unchanged; idle-deadline reaping/full-slot fairness remains covered
  by `tests/input.rs::control_plane_churn_is_bounded_and_idle_slots_are_reaped`.
  Speculative fixes considered and rejected on this data: reduce serviced
  connections/iteration 4→2, reduce write budget 16→8 KiB, or defer response
  rendering across iterations — none is justified by the measured tails and
  each would change D35 semantics without demonstrated benefit.
- **Fresh budget/footprint/bench numbers from this change:**
  - `budget-1798317650`: 34 files, **25,305 SLOC** (`session/mod.rs` 5,662
    SLOC/6,963 raw; `control.rs` 2,183; `control_presentation.rs` 407;
    `control_plane.rs` 1,728; `control_cli.rs` 725); deps **64 normal / 70 all /
    125 lock packages**; binary **28,004,520 B** unstripped / **2,835,952 B**
    stripped; ready RSS **4,604 KiB**; idle **0 ns / 0 switches**; arena
    **minflt 0**, 5,200 slots (200+5,000), 0 retiring, 384,000,000 snapshot
    bytes; outer interference 598 ok/0 err, base frame p50/p99 114.7/254.8 µs →
    concurrent 179.5/266.7 µs (allowed 51,273.8 µs), input p99 42.0→54.0 µs
    (limit 250,000 µs) PASS; perf-court tighter targets **PASS**.
  - `footprint-1798317662`: unstripped **28,004,520 B**, stripped **2,835,952
    B**, savings **25,168,568 B**; deps 64/70; hooks absent; hook flags
    rejected; supervisor fail-closed exit 3 `auth_required`/
    `last_lock_state=unknown`; diagnose 1815 B + schema + export yes; baseline
    RSS **4,616 KiB**; budget PASS.
  - `bench-1798317662`: **15/15** release tests; arena/idle budgets PASS; outer
    interference 637 ok/0 err, base frame p50/p99 116.2/257.1 µs → concurrent
    181.3/273.4 µs (allowed 51,285.6 µs), input p99 42.5→58.0 µs (limit
    250,000 µs) PASS; steady-state arena minflt 0, 5,200 slots, 0 retiring,
    384,000,000 snapshot bytes; mapped minflt 107,500.
- **What this proves / honest non-claims:** inside the bounded software-headless
  lab container, repeated interleaved paired measurements across five control
  patterns show sustained control-plane load (including near-slot-cap
  large-response readers and partial/idle/garbage connection noise) has
  sub-millisecond absolute impact on frame presentation, input dispatch and
  control requests with zero legitimate errors, and permanent tighter targets
  derived from repeated runs gate regressions while outer safety ceilings stay
  documented. Remaining unverified/not claimed: no hardware GPU/DRM/KMS/
  physical scanout or real-time/frame-deadline guarantee; software SHM/arena
  only; "large response" is 19,950 B capabilities (near its 24 KiB bound), not
  a literal 32 KiB response; slow-reader response blocking is bounded by the
  32 KiB cap/16 KiB-per-iteration write budget and partial-line slot occupancy
  until D35 deadlines remains documented trust caveat; no mutation writes mixed
  into the frame oracle; bounded integrated 1000/1000, guest
  `drm-session-court --count 2` and full 100k are NOT RUN because no production
  authority/worker/IPC/state-machine code changed; no AI/model feature added.

## D74/D75 fresh validation record — unique per-launch runtime ownership, preserved user session environment and safe startup-fallback taxonomy

- **Change scope:** supervisor-only (D74/D75): unique atomically created 0700
  per-launch runtime namespace `l-<12hex>` under `--runtime-root` holding
  per-generation private runtime subdirs, gate, logs, pid files, spawn-error
  log and default receipt; production children preserve the real user
  `XDG_RUNTIME_DIR`/HOME/config/D-Bus/PipeWire and receive an absolute
  `WAYLAND_DISPLAY=<runtime-dir>/wayland-0`; explicit `AdmissionState::
  SpawnFailed` distinct from `Unknown` with unchanged fail-closed outcomes for
  released/admitted/unknown/running-crash; consolidated env/runtime helpers and
  removed/folded duplicate policy tests. No authority/worker/IPC/admission
  code (`src/session/**`) changed; `src/session/mod.rs` remains 6,963 raw.
  No new dependency (64 normal / 70 all / 125 lock packages).
- **Runtime/env ownership evidence (default `tests/session_supervisor.rs` 13 + court 11/11):**
  - Repeated/concurrent production launches sharing one `--runtime-root` and
    one user `XDG_RUNTIME_DIR` create distinct `l-*` 0700 dirs, distinct
    `authority-1`/`fallback-1` 0700 runtime subdirs, distinct `authority-1.log`
    / `.pid` / receipts/`launch_dir`; a third sequential launch after stale
    `authority-1`/`stale.txt` created gets another distinct namespace and
    leaves stale entries untouched; user runtime dir keeps only its
    pre-existing service (no `$XDG_RUNTIME_DIR/pikes`, no deterministic
    `authority-1`). Artifacts: `session-fallback-court-runtime-namespace.txt`
    (`launch_dirs=l-1a640477fac3,l-35c856f0bd6e,l-a19d993bfd32`,
    `user_runtime_entries=pipewire-0`), test
    `repeated_and_concurrent_production_launches_use_unique_private_namespaces`.
  - Production env proof (authority fixture + fallback fixture + real
    authority): user `XDG_RUNTIME_DIR` preserved unchanged (not replaced by the
    private dir), HOME/XDG config-data-cache-state/DBus/PipeWire/locale/cwd
    preserved, internal `{runtime-dir}` private under the unique launch dir,
    `WAYLAND_DISPLAY` absolute into the child's private generation namespace
    (stale `wayland-99`/`HYPRLAND_*`/`PIKES_*`/`DISPLAY`/`XAUTHORITY`/desktop/
    session/startup vars stripped), no `$XDG_RUNTIME_DIR/pikes`; real authority
    `/proc/<pid>/environ` check confirms user `XDG_RUNTIME_DIR`, absolute
    `WAYLAND_DISPLAY`, live socket connect and clean exit. Isolated fixture mode
    still clears env and uses private `<launch>/<label>` runtime/home.
- **Startup-fallback taxonomy matrix (pure policy 13 + `session_supervisor` 13 + court 11/11):**

  | Case | Observed result | Evidence |
  |---|---|---|
  | `SpawnFailed` (authority missing, no process) + fresh-auth + fallback | fallback runs once, `admission=spawn_failed`, `session_begun=0`, `retirement_check=proven`, exit 0 `fallback_exited_clean`; without fresh proof `startup_unproven`; without fallback `fallback_not_configured`; pre-existing admission evidence fails `admission_ambiguous` | test `spawn_failure_allows_startup_fallback_with_fresh_proof_and_config`; policy `spawn_failed_is_distinct_from_unknown_and_permits_startup_fallback`; court `session-fallback-court-spawn-failed.txt` |
  | Confirmed pre-admission unreleased exit + fresh-auth + fallback | fallback only after retirement proof; `retirement_unproven` blocks when survivor remains | existing tests + court `surviving-child`, `startup-fresh-fallback` |
  | Releasing / Admitted / death-before-status / locker-before-status | `auth_required` (`admission_ambiguous` while releasing; `reauthentication_required` once admitted), exit 3, no fallback | policy release/admitted tests; court `death-after-lock`, `client-after-admission`, `locker-after-admission` |
  | `Unknown` / malformed / ambiguous evidence | `auth_required`/`admission_ambiguous`, ambiguity sticky, no fallback | policy `unconfirmed_or_ambiguous_admission_death_never_falls_back`; court startup-ambiguous refusal |
  | Running authority crash after session begun | `auth_required`/`reauthentication_required`, no restart/fallback | test `authority_death_after_session_begun_requires_reauth_even_with_startup_proof`; court `death-after-lock` |
  | Renderer/worker crash | recovered inside existing authority session by worker-epoch recovery; not a supervisor fallback | default tests/faults/courts unchanged |

- **Commands actually run (fresh bounded Docker lab artifacts under `lab/artifacts/`):**

  | Command | Result | Key evidence |
  |---|---|---|
  | `./lab/run doctor` | **PASS** | uid/gid 1000, 4 GiB, swap 0, 2 CPUs, 256 PIDs, no caps, no network, image/rustc/omarchy pins match (`doctor-1798320027`) |
  | `./lab/run fmt-fix` / `./lab/run fmt` | **PASS** | `fmt-fix-1798320162`, `fmt-1798320180` |
  | `./lab/run clippy`; feature clippy `--features lock-fixture,lab-hooks,accelerated-gl` | **PASS** | default `clippy-1798320181`; feature `shell-1798320188` |
  | `./lab/run test` (`--features lab-hooks`) | **PASS** | **272 passed + 0 failed + 27 ignored** (44 s, peak 1,422,213,120 B, `oom_kill=0`): lib 119 incl. 13 policy + 6 fake-`/proc`, authority_boundary 14, session_supervisor **13**, session_fallback_court 11 ignored (`test-1798320196`) |
  | `./lab/run faults` | **PASS** | **101/101 copy + 101/101 arena** (`faults-1798320245`) |
  | `./lab/run app-court` / `wm-court` / `layer-court` / `lock-court` | **PASS** | 2/2, 2/2, 2/2, 4/4 (`app-court-1798320250`, `wm-court-1798320251`, `layer-court-1798320252`, `lock-court-1798320252`) |
  | `./lab/run fallback-court` / `omarchy-court` / `control-plane-court` | **PASS** | 7/7, 1/1, 3/3 (`fallback-court-1798320257`, `omarchy-court-1798320278`, `control-plane-court-1798320280`) |
  | `./lab/run session-fallback-court` | **PASS** | **11/11** labeled contract court (`session-fallback-court-1798320282`, 9 s, peak 204,435,456 B; artifacts: `healthy-authority`, `startup-fresh-fallback`, `death-after-lock`, `client-after-admission`, `locker-after-admission`, `missed-probe`, `surviving-child`, `fallback-failure-bounded`, `authorized-hung`, `spawn-failed`, `runtime-namespace`; real Hyprland NOT RUN) |
  | `./lab/run faults-extended --suite integrated --shard 0 --shards 100 --debug --timeout 1200 --max-seconds 180` | **PASS** | bounded integrated smoke **1000/1000** (`status=PASS`, 7 courts, wall 12,448 ms, container 17 s, peak 575,205,376 B, `oom_kill=0`, `forbidden_frames_total=0`; `faults-extended-1798320343`) |
  | `./lab/run drm-session-court --count 2` | **PASS (TCG)** | synthetic virtual-kernel VKMS+virtio-gpu writeback oracle, seed 20261225, count 2, recoveries 2, verified frames 5, oracle exact, not physical GPU/R2/R3; label `guest_qemu_tcg_not_native` (`drm-session-court-1798320365`, guest wall 5 s, peak 588,566,528 B) |
  | `./lab/run budget` | **PASS** | `budget_verdict=PASS` (`budget-1798320297`, 32 s, peak 824,803,328 B): 34 files, **25,333 / 26,500 SLOC**; `session/mod.rs` 5,662 SLOC / 6,963 raw; `supervisor.rs` 1,184 SLOC / 1,469 raw; deps 64/70/125; unstripped **28,010,200 B** / stripped **2,837,544 B**; ready RSS **3,720 KiB**; idle **0 ns / 0 switches**; arena minflt 0, 5,200 slots, 0 retiring, 384,000,000 snapshot bytes; outer interference 613 ok/0 err, base frame p50/p99 122.8/257.8 µs → concurrent 185.0/398.7 µs (allowed 51,288.9 µs), input p99 54.5→84.0 µs (limit 250,000 µs) PASS; perf court PASS |
  | `./lab/run footprint` | **PASS** | default no-features release: unstripped **28,010,200 B**, stripped **2,837,544 B**, savings **25,172,656 B**; deps 64/70; all hook strings ABSENT; hook flags rejected; production supervisor `/bin/false` exit 3 / `outcome=auth_required` / `last_lock_state=unknown`; diagnose 1815 B + schema/export yes; baseline RSS **3,816 KiB** (`footprint-1798320334`, peak 67,063,808 B) |
  | `./lab/run bench` | **NOT RUN** | control-plane/authority hot path unchanged; `budget-1798320297` already ran the outer interference bound, arena/idle budgets and the 5-trial perf court PASS; full bench remains separate |
  | full 100,000-recovery campaigns | **NOT RUN** | recovery/epoch/fencing/worker IPC/admission state machines unchanged; bounded integrated 1000/1000 smoke, 101×2 faults, all courts and short synthetic guest court cover the diff; full campaign remains its own gate |

- **Line counts before → after:** `src/core/session_supervisor.rs` 1,034 →
  **1,076** raw (production SLOC 535 → **556**; 13 inline tests);
  `src/supervisor.rs` 1,440 → **1,469** raw (production SLOC 1,177 → **1,184**;
  6 fake-`/proc` unit tests). Combined raw 2,474 → **2,545**; production SLOC
  1,712 → **1,740** (+28 total; consolidation removed the old
  `create_private_dir`/`ensure_private_root` duplication, merged probe error
  arms, shared the startup-fallback gate and dropped/folded two duplicate
  policy tests). `tests/session_supervisor.rs` 920 → **1,214**;
  `tests/session_fallback_court.rs` 1,248 → **1,510**;
  `lab/session-supervisor-fixture.sh` stays **165** lines;
  `lab/run` 2,332 → **2,336** (footprint receipt discovery under `l-*`).
- **What this proves / honest non-claims:** inside the bounded offline
  unprivileged lab, repeated/concurrent supervisors sharing a runtime root and
  real user runtime dir produce unique private 0700 namespaces with unique
  logs/receipts, preserve the user's `XDG_RUNTIME_DIR`/HOME/config/D-Bus/
  PipeWire, expose a resolvable absolute `WAYLAND_DISPLAY`, and classify
  startup failure with explicit `SpawnFailed` vs `Unknown` (fallback only for
  spawn failure or confirmed pre-admission death with trusted fresh-auth proof
  and retirement proof). Explicitly NOT claimed: real Hyprland supervisor
  fallback execution (contract fixture only; gate OPEN); `--freshly-
  authenticated-startup` is a trusted-context assertion, not production
  authentication; no PAM/login/VT/seat/logind/DRM/physical-GPU or session-
  manager implementation; a future real fallback compositor must honor the
  provided `{runtime-dir}`/absolute `WAYLAND_DISPLAY` contract (unverified for
  Hyprland); no stale launch-dir pruning (documented external retention);
  unique names avoid collisions and are not a same-uid security sandbox.

## Record: bind presentation confirmation to uninterrupted committed layout generation and session (D76, working tree on `7fbe337`)

- **Scope of change:** `ControlTransactionRecord` and
  `PendingControlPresentation` now capture the committed `layout_generation`
  and authority session id at apply/rollback commit; promotion to
  `presented_worker_confirmed` in `control_note_scene_acks` requires acked
  scene generation >= committed scene generation AND exact committed layout
  generation/session AND committed (not rolled-back/superseded) status AND
  unlocked session AND structural WM/layer layout intent equal to the
  committed after-state. `bump_layout_generation` performs a bounded sweep that
  expires pending confirmations on any layout/focus/workspace/window/layer/
  output/lock/security transition (or session mismatch) and emits a bounded
  closed-outcome event `control_transaction_presentation_superseded`
  (`outcome=presentation_superseded`, distinct from `accepted`/
  `presented_worker_confirmed`, no confirmation level) with txn, action,
  scene_generation, `committed_layout_generation` and
  `current_layout_generation` (plus the event `layout_generation` stamp); the
  pending record is removed so no later ack can confirm. Presented events now
  carry `outcome=presented`; metrics expose bounded
  `control_presentation_superseded` and `control_pending_presentations`;
  capabilities `generation` exposes `presentation_binding` and closed
  `presentation_outcomes=presented_or_presentation_superseded` (the two
  pre-existing overlong `layout_advances_on`/`layout_excluded` labels were
  shortened below the 128-char label bound so the generation object renders
  instead of `{}`). Files: `src/core/{control,control_presentation,journal}.rs`,
  `src/session/{mod,control_plane,window_identity}.rs`, tests
  `control_plane.rs`/`control_plane_court.rs`, docs
  `control-plane.md`/`contracts.md`/`decisions.md`/`evidence.md`/
  `architecture-budget.md`/`README.md`. No new dependency, no lab hooks in
  production, no Python.
- **Promotion predicate / outcome semantics:** promote only when
  `record.id == pending.txn`, `record.status == Committed`,
  `record.session_id == authority_session_id`,
  `record.layout_generation == current layout_generation`,
  `!record.presentation_superseded && !record.presented_verified`,
  `wm_layout_equal(current wm, record.after_wm)`,
  `!layer::layout_intent_changed(current layers, record.after_layers)`,
  session unlocked, and worker `scene_acked_generation >= pending.scene_generation`.
  A layout/security bump or session mismatch expires pending eagerly (and is
  re-checked on ack) recording one `presentation_superseded` event per
  transaction with committed vs current layout generation; content-only
  commits and renderer kill/restart (unchanged layout generation) preserve
  pending eligibility, and a replacement worker's covering restoration ack
  promotes it. Lock engage/locked/lost/takeover/unlock already bump layout
  generation, so pre-lock pending transactions expire before lock ack and
  cannot confirm during lock or after unlock.
- **Deterministic regressions (no sleeps; explicit pause/fault markers and
  event barriers):**
  - `tests/control_plane.rs::control_plane_presentation_confirmation_a_b_a_supersession`:
    two windows, paused replacement worker; apply A (B→ws2, committed gen
    G+1), B (A→ws2, G+2) and A2 (A→ws1, G+3; structurally equal to A).
    Asserts superseded events for A (committed G+1, current G+2) and B
    (committed G+2, current G+3) with `outcome=presentation_superseded`, no
    confirmation level, pending count 1→0/2 superseded, no presented event for
    A/B before or after release, only A2 confirms
    (`outcome=presented`, `presented_worker_confirmed`, layout_generation G+3,
    ack >= scene A2), truthful scene/metrics fields, stale apply/validate/
    rollback preconditions rejected, rollback of superseded B rejected
    `transaction_superseded`, final A pixels exact.
  - `tests/control_plane.rs::control_plane_presentation_confirmation_lock_before_presentation`:
    paused worker + pending apply (committed G+1); lock engages before ack;
    asserts explicit superseded outcome (committed G+1, current G+2), no
    presented event during lock or after unlock, locked apply/validate errors,
    layout generation advances at lock and unlock, stale pre-lock apply/rollback/
    validate preconditions fail `stale_layout_generation`, and a fresh
    post-unlock transaction still confirms normally.
  - `tests/control_plane.rs::control_plane_pending_presentation_survives_renderer_restart`
    (positive control): paused worker + pending apply; kill the paused worker;
    replacement worker restores with unchanged layout generation and its
    covering ack promotes the same transaction to `presented_worker_confirmed`
    (`outcome=presented`, layout_generation unchanged, session unchanged,
    pending 0, superseded 0, presented 1).
  - `tests/control_plane_court.rs::control_plane_court_presentation_superseded_a_b_a_and_lock_before_presentation`:
    deterministic court extension covering both A→B→A supersession (with
    final presented evidence and exact output) and lock-before-presentation
    (superseded event, no confirmation, stale pre-lock precondition rejection).
    Existing busy-desktop/renderer-restart assertions remain green.
- **Commands actually run (all through `./lab/run` inside the bounded offline
  Docker lab; no host cargo/tests, no Python; fresh artifacts under
  `lab/artifacts/`):**

  | Command | Result | Fresh artifact / notes |
  |---|---|---|
  | `./lab/run doctor` | **PASS** | `doctor-1798320848`; 4 GiB/0 swap/2 CPU/256 PID, uid/gid 1000, seccomp/noprivs/caps, no host env/socket/display/network, 0 s, peak 8,306,688 B |
  | `./lab/run fmt-fix` / `./lab/run fmt` | **PASS** | `fmt-fix-1798320894`, final `fmt-1798321085` |
  | `./lab/run clippy` | **PASS** | default `--all-targets -D warnings`; `clippy-1798321086` |
  | `./lab/run shell -- cargo clippy --locked --offline --features lock-fixture,lab-hooks,accelerated-gl --all-targets -- -D warnings` | **PASS** | feature clippy after label fix; `shell-1798320954` |
  | `./lab/run test` | **PASS** | **275 passed / 0 failed / 28 ignored**, 41 s container, peak 1,159,270,400 B, `oom_kill=0` (`test-1798320901`); `tests/control_plane.rs` 9/9 |
  | `./lab/run faults` | **PASS** | copy **101/101** + arena **101/101**; `faults-1798320964` (2 s, peak 29,032,448 B) |
  | `./lab/run control-plane-court` | **PASS** | **4/4** (`control-plane-court-1798320949`, 4 s, peak 427,532,288 B): new A→B→A + lock-before-presentation scenario plus real foot, deterministic fixtures, busy-desktop test |
  | `./lab/run app-court` / `wm-court` / `layer-court` / `lock-court` | **PASS** | 2/2, 2/2, 2/2, 4/4 (`app-court-1798320969`, `wm-court-1798320970`, `layer-court-1798320971`, `lock-court-1798320972`) |
  | `./lab/run fallback-court` / `omarchy-court` / `session-fallback-court` | **PASS** | 7/7, 1/1, **11/11 contract** (`fallback-court-1798320976`, `omarchy-court-1798320997`, `session-fallback-court-1798320999`; real Hyprland NOT RUN) |
  | `./lab/run budget` | **PASS** | **34 files, 25,513 / 26,500 SLOC**; `session/mod.rs` 5,668 SLOC / 6,971 raw; `core/control.rs` 2,211; `control_presentation.rs` 422; `session/control_plane.rs` 1,833; deps 64/70/125; binary 28,042,776 / 2,844,272 B; ready RSS **3,840 KiB**; idle **0 ns / 0 switches**; arena minflt 0, 5,200 slots, 0 retiring, 384,000,000 snapshot bytes; outer interference 597 ok/0 err, base frame p50/p99 117.6/250.7 → concurrent 176.5/243.5 µs (allowed 51,253.4 µs), input p99 46.8→53.4 µs (limit 250,000 µs) PASS; perf court PASS (5 patterns × 5 trials: worst pooled frame p50 delta 211.5 µs, worst-trial 235.4 µs; worst pooled frame p99 delta 461.4 µs / worst-trial 510.0 µs; worst pooled frame p99 597.0 µs; worst input p99 465.3 µs; worst control p99 608.3 µs; 0 errors; min 2,762.8 frames/s, 26,409.0 control req/s) (`budget-1798321010`, 33 s, peak 803,782,656 B) |
  | `./lab/run footprint` | **PASS** | unstripped **28,042,776 B**, stripped **2,844,272 B**, savings **25,198,504 B**; deps 64/70; hook strings ABSENT; hook flags rejected; production diagnose 1815 B + schema/export yes; baseline RSS **3,796 KiB** (`footprint-1798321048`, peak 66,318,336 B) |
  | `./lab/run faults-extended --suite integrated --shard 0 --shards 100 --debug --timeout 1200 --max-seconds 180` | **PASS** | bounded integrated smoke **1000/1000**, 7 courts, wall 12,815 ms, container 18 s, peak 547,254,272 B, `oom_kill=0`, `forbidden_frames_total=0` (`faults-extended-1798321051`) — run because control/authority state/event path changed |
  | `./lab/run drm-session-court --count 2` | **PASS (TCG)** | synthetic QEMU TCG/VKMS+virtio-gpu writeback oracle only (label `synthetic/guest-vkms/writeback-oracle-640x480`, not physical GPU/R2/R3): seed 20261225, count 2, recoveries 2, verified_frames 5, oracle exact, kill_to_restored 191..195 ms, detect 0..19,716 µs, recover 110,457..113,448 µs, guest_wall 6 s/build 4 s, peak 590,110,720 B (`drm-session-court-1798321071`) — short guest run because shared authority/control state changed |
  | `./lab/run bench` / separate `./lab/run perf-court` | **NOT RUN (bench); perf court PASS inside budget** | control acks remain off the frame/input hot path; `budget-1798321010` already ran the outer interference bound, arena/idle budgets and the 5-trial perf court PASS; full bench remains separate |
  | full 100,000-recovery headless/WM/integrated campaigns | **NOT RUN** | recovery/epoch/fencing/worker IPC composition state machines unchanged; diff changes control-state accounting/confirmation events and tests; bounded integrated 1000/1000 smoke + 101×2 faults + all courts + short synthetic guest court cover the diff; full campaign remains a separate gate |

- **What this proves:** inside the bounded lab, pending presentation confirmation is
  bound to the exact committed layout generation and session and expires with
  an explicit closed `presentation_superseded` outcome whenever layout/security
  intent changes, preventing false confirmation after A→B→A restoration or
  lock-before-presentation; lock and unlock advance layout generation and
  stale pre-lock preconditions reject; renderer kill/restart with unchanged
  layout generation preserves valid pending confirmation and a replacement
  worker's covering ack promotes it; content-only commits remain
  presentation-independent; capabilities/events expose closed presentation
  outcome/binding vocabulary and truthful pending/superseded counters.
- **Honest non-claims / remaining unverified:** local same-UID private-socket
  CLI trust only; one reversible layout action (`layout.move_window`); no
  dependency tracking (any layout/security transition supersedes); no
  `scanout_kernel_confirmed` on the software headless worker; no physical
  GPU/DRM/EGL, real Hyprland/Omarchy login session, PAM/seat/logind/VT; no
  model/inference/network/durable journal; budgets/footprint/perf are lab
  regression measures, not hardware/real-time guarantees. `bench`, separate
  `perf-court` (covered by budget) and full 100k are NOT RUN as justified
  above; the synthetic guest DRM court remains TCG-only and is not a
  control-plane confirmation source.

## Record: working tree on `a35a2b6` (D77/D78 behavioral/semantic acceptance predicates, pinned Omarchy source audit and stricter release gate)

- **Scope of change (lab/docs/tests only, no production Rust authority
  growth, no new AI ops):** `lab/compat-requirements/requirements-v2.tsv`
  (`compat-requirements/2`, 88 rows, closed predicates `exact` /
  `version_ge:<min>` / `behavioral`), `lab/compat_court.sh` (manifest v2,
  report `compat-compare/3`, predicate evaluation, gate reason fields,
  expanded self-tests), `lab/compat-fixtures/*` (harness contract fixtures),
  `lab/compat_behavior_court.sh` + `./lab/run compat-behavior` (executable
  behavioral court contracts), `docs/compatibility-audit.md` (new read-only
  pinned Omarchy source audit), `docs/compatibility-profile.md`,
  `docs/contracts.md` §35/§35.1/§35.2, `docs/decisions.md` D77/D78, `README.md`,
  this record. No Omarchy fixture changes; no Python; no installs; no host
  test/build commands.
- **Pinned Omarchy source audit (read-only inside bounded primary image via
  `./lab/run shell`; sparse fixture v4.6.3 `470ba00c...`):** observed facts vs
  hypotheses recorded in `docs/compatibility-audit.md`. Source evidence:
  - Global shortcuts: `shell/shell.qml:1877,1884,1886` watches
    `default/omarchy/shortcuts` and registers `GlobalShortcut`; Quickshell
    `Hyprland/_GlobalShortcuts` + binary `hyprland_global_shortcuts_manager_v1`
    -> **required_omarchy** (reclassified, `version_ge:1` + behavioral row).
  - Focus grab: `shell/Ui/PopupCard.qml:89` and
    `shell/plugins/dock/DockWindow.qml:395` use `HyprlandFocusGrab`; Quickshell
    `Hyprland/_FocusGrab` + binary `hyprland_focus_grab_manager_v1` ->
    **required_omarchy** (reclassified).
  - Night light: `shell/plugins/services/nightlight/Service.qml:51-54,60` and
    `bin/omarchy-toggle-nightlight` call `hyprctl hyprsunset`; Quickshell does
    not bind CTM; `hyprsunset` not installed in pinned image; real Hyprland
    0.57.2 guest exposes `hyprland_ctm_control_manager_v1` v2 -> **provisional
    required_omarchy** pending live `hyprsunset`/shell confirmation (hypothesis).
  - Other observed dependencies: `PanelWindow` layer shell (bar/dock/
    background/overlay/lock), `WlSessionLock`/`WlSessionLockSurface` +
    `Quickshell.Services.Pam`, `IdleMonitor`, `Quickshell.Wayland
    ToplevelManager`, `ScreencopyView`, clipboard plugin `wl-paste`/
    `wl-copy` (both missing in image), `omarchy-shell-<md5>.sock` IPC framing,
    `Hyprland` `.socket.sock`/`.socket2.sock`, `hyprctl` queries/dispatch/
    eval/hyprsunset, 4,524-line Hyprland Lua config subset using dofile/require/
    io.popen/os.execute/hl.dsp.*/`o.*` helpers. `hyprland_toplevel_mapping_manager_v1`
    remains provisional exclusion pending live shell check.
- **Artifacts/tool checks:** manifest v2 structural check inside lab: `rows=88
  bad=0`; `sh -n` PASS inside lab (`shell-1798321565`) for
  `compat_court.sh`, `compat_behavior_court.sh`, `lab/run`.
- **Commands actually run (fresh bounded Docker artifacts under `lab/artifacts/`):**

  | Command | Result | Key evidence |
  |---|---|---|
  | `./lab/run doctor` | **PASS** | image/rustc/Omarchy pins, limits/isolation verified (`doctor-1798321248`) |
  | `./lab/run compat-court --mode self-test` | **PASS** | fixture-only harness contract; semantic version match, behavioral mechanism-equivalent match, presence-only DIFF, unknown predicate reject (`compat-court-1798321568`) |
  | `./lab/run compat-gate --self-test` | **PASS** | 23 fixture cases: pass, optional_diff, req_version_match, req_behavior_match, req_config_equiv PASS; req_version_incompatible, req_behavior_presence_only, req_behavior_diff, req_config_diff, req_unknown, missing one/both, unclassified, empty/malformed/schema/duplicate/missing-role/truncated, report_bad_counts/report_truncated, unknown_predicate FAIL with expected reasons (`compat-gate-1798321567`, harness-contract only) |
  | `./lab/run compat-behavior` | **OPEN (exit 3)** | 9 behavioral court contracts all OPEN, 0 PASS; source audit lines recorded; `wl-paste=no`, `wl-copy=no`, `hyprsunset=no`, `waybar=yes`, `quickshell=yes`; no fake pass (`compat-behavior-1798321583`) |
  | `./lab/run compat-court --mode all` | **PASS (diagnostic)** | 23 s, peak 959,889,408 B, `oom_kill=0`; self-test PASS, container BLOCKED exit 134, guest real pinned Hyprland 0.57.2 RAN (73 globals, foot mapped, grim 5616 B PNG 320×240), Pikes observation PASS; comparison `compat-compare/3`: 88 rows = 13 MATCH / 67 DIFF / 7 UNKNOWN / 1 ARCHITECTURAL_DIFFERENCE (`compat-court-1798321586`) |
  | `./lab/run compat-gate --reference lab/artifacts/compat-court-1798321586/reference-observation.txt --pikes lab/artifacts/compat-court-1798321586/pikes-observation.txt` | **FAIL (honest)** | required_total=53 (exact 5 / version_ge 39 / behavioral 9), required_match=13, required_failed=40 (29 missing values, 3 behavioral not proven, 7 UNKNOWN, 1 DIFF), behavioral_proven=0/not_proven=9, missing_required_rows=0, unclassified_rows=0, non-gating optional=28/intentional=6/pikes_advantage=1 (`compat-gate-1798321612`) |
  | `./lab/run fmt` / `fmt-fix` / `clippy` / `test` | **NOT RUN** | no Rust source, Cargo manifest or Rust test changed (lab/docs/manifest-only diff); no new dependency |
  | existing app/wm/layer/lock/fallback/omarchy/control-plane/session-fallback courts, faults, bench, full 100k | **NOT RUN** | authority/worker/IPC/recovery code unchanged; no production Rust surface touched |

- **Per-category semantic/behavioral results (`compat-gate-1798321612`):**
  `required_omarchy` 21 rows (3 match, 13 diff, 5 unknown, gate 21);
  `required_app_interop` 32 rows (10 match, 20 diff, 2 unknown, gate 32);
  `optional` 28 diff; `intentional_exclusion` 6 diff; `pikes_advantage` 1
  architectural difference. Matches include semantic version floors
  (`wl_compositor` 5>=4 vs ref 6, `xdg_wm_base` 1>=1 vs 7, `wl_seat` 5>=5 vs
  9, `zwlr_layer_shell_v1` 4>=4 vs 5) plus shared versions and
  `client.count`/`client.foot.mapped`/`workspace.active`; these are **not**
  behavioral claims. Behavioral rows are 0/9 proven: 6 are UNKNOWN (`unknown`)
  and `config.accepted`/`ipc.surface`/`ipc.hyprctl` are DIFF
  `required_behavior_not_proven`; `layer.waybar.mapped` and `workspace.count`
  remain UNKNOWN/DIFF; 29 required protocol globals are missing on Pikes,
  including the three reclassified Hyprland-specific protocols.
- **Self-test matrix (harness-contract only, not Hyprland/Omarchy evidence):**
  presence-only evidence for required behavioral row -> FAIL
  (`required_behavior_not_proven`); behavioral `verified:pass:*` with different
  mechanisms -> PASS; semantic `version_ge` reference higher/Pikes at floor ->
  MATCH PASS vs Pikes below floor -> FAIL
  (`required_version_below_requirement`); config mechanism-different
  `verified:accepted:hyprland-lua-subset` vs `verified:accepted:pikes-translation`
  -> PASS vs `verified:rejected` -> FAIL (`required_behavior_diff`); unknown
  predicate -> FAIL (`manifest_invalid_predicate`); empty/incomplete/malformed/
  duplicate/schema mismatch -> FAIL; optional/intentional/advantage non-matches
  -> PASS (non-gating).
- **What this proves:** the release-compatibility requirement model now
  distinguishes identity, client-required protocol version floors, and
  end-to-end behavioral evidence; mechanism-different but behavior-equivalent
  observations can match; presence/object-graph-only evidence explicitly fails
  required behavioral rows; the pinned sparse Omarchy fixture's actual
  dependencies for the three Hyprland-specific protocols were audited with
  exact file paths; behavioral court contracts are executable and honestly OPEN.
- **Honest non-claims / remaining unverified:** source audit is a read-only
  sparse-fixture inspection, **not** live unmodified Omarchy shell/plugin/
  config/IPC/theme/PAM execution (live execution still NOT RUN); `hyprsunset`
  and `wl-clipboard` are not installed; CTM and toplevel-mapping dependencies
  are provisional pending live checks; Lua minimal subset and per-client
  protocol minima remain provisional; behavioral courts are 9/9 OPEN (no
  clipboard transfer, synchronized subsurface composition, global shortcut
  workflow, focus grab interaction, night light color transform, stock Omarchy
  shell layer behavior, validated config translation or Hyprland IPC semantic
  behavior proven under Pikes); real waybar layer-court is separate subset
  evidence only; git history not rewritten; gate remains honestly FAIL. No
  model/API/provider integration added.

## Record: role-specific fallback env with guest Hyprland check, launch retention, early-exit proof, input-test race and positive behavioral evidence (D79/D80/D81, working tree on `60a40f6`)

- **Scope of change:** production Rust changes are limited to the separate
  supervisor process/policy (`src/supervisor.rs`, `src/core/session_supervisor.rs`);
  shared authority authority/wayland/window/control/frame/input-source IPC paths
  were not modified. Tests/lab: `tests/session_supervisor.rs`,
  `tests/session_fallback_court.rs`, `tests/input_source.rs`,
  `lab/session-supervisor-fixture.sh`, `lab/compat_court.sh`,
  `lab/compat_behavior_court.sh`, `lab/compat-requirements/requirements-v3.tsv`,
  `lab/compat-fixtures/*` (observation schema v2), `lab/run`,
  `lab/manifest.env`. Docs: `docs/contracts.md` §30/§35, `docs/decisions.md`
  D79/D80/D81, this record, `docs/compatibility-profile.md`,
  `docs/architecture-budget.md`, `README.md`. No new crate/dependency, no
  Python, no host build/test/install, no git history rewrite, no model/API
  integration.
- **Role-specific environment design (D79):** `EnvRole::Authority` (and its
  session children) receives absolute
  `WAYLAND_DISPLAY=<authority runtime dir>/wayland-0`; `EnvRole::Fallback` is a
  native compositor session and receives no `WAYLAND_DISPLAY`, `WAYLAND_SOCKET`,
  `HYPRLAND_*`, `PIKES_*`, `DISPLAY` or `XAUTHORITY` (stale parent-compositor
  vars stripped for both). Both preserve the user's real `XDG_RUNTIME_DIR`,
  HOME, XDG config/data/cache/state, D-Bus, PipeWire and locale; each gets its
  own private `{runtime-dir}` under the unique per-launch `l-<12hex>` namespace.
  `--isolated-test-env` remains cleared fixture mode.
- **Guest real-Hyprland fallback-role verification method/result (honest
  label):** inside the bounded QEMU TCG compat guest (synthetic `virtio-gpu`/
  VKMS + Mesa llvmpipe, guest-local seatd, no physical GPU/scanout, no host
  session/PAM) `run_guest` builds/stages the current Pikes binary + POSIX sh
  `authority-pre-admission-exit` fixture + a guest fallback wrapper, runs the
  **real** `pikes session-supervisor --freshly-authenticated-startup` with stale
  parent vars (`WAYLAND_DISPLAY=wayland-nonexistent-parent`, `WAYLAND_SOCKET`,
  `DISPLAY`, `XAUTHORITY`, `HYPRLAND_INSTANCE_SIGNATURE`, `PIKES_STALE_TOKEN`),
  and the real supervisor fallback path launches **real pinned Hyprland 0.57.2**
  through that wrapper. The wrapper captures/checks the inherited fallback env
  first, then adds only guest-determinism `HYPRLAND_NO_*` and guest DRM/Mesa
  variables. Fresh `compat-court-1798324429` guest result:
  `fallback_hyprland_env_verified=yes`, `fallback_supervisor_exit=0`,
  `fallback_receipt_outcome=fallback_exited_clean`,
  `fallback_receipt_admission=pre_admission`,
  `fallback_receipt_session_begun=0`, `fallback_receipt_fallback_used=1`,
  `fallback_receipt_fallback_healthy=1`,
  `fallback_receipt_startup_fallback_proof=pre_admission_unreleased`,
  `fallback_receipt_env_policy=production`,
  `fallback_receipt_retirement_check=proven`,
  `fallback_receipt_cleanup_retirement=proven`;
  `fallback_env_forbidden_total=0`, `fallback_env_wayland_display=0`,
  `fallback_env_wayland_socket=0`, `fallback_env_hyprland=0`,
  `fallback_env_pikes=0`, `fallback_env_display=0`,
  `fallback_env_xauthority=0`, `fallback_env_xdg_runtime_dir=/tmp/run`,
  `fallback_env_home=/tmp/home`; `fallback_result_ready=yes`,
  `fallback_result_wayland_socket=wayland-1`, `fallback_result_hyprctl=ok`,
  `fallback_result_foot_mapped=yes`, `fallback_result_grim_exit=0` (PNG 5408 B).
  The wrapper is a guest harness, not production code; no real login/PAM/seatd/
  logind/VT/physical GPU or host execution is claimed. The default contract
  court remains a POSIX sh fixture.
- **Bounded retired-launch retention:** marker `supervisor-retired.txt` exact
  `retirement=proven\n` (0600) written only after terminal receipt + proven
  cleanup retirement; keep last `RETIRED_KEEP=8` total proven-retired
  `l-<12hex>` dirs (prune to 7 others + current); require current-euid owner,
  mode 0700, regular non-symlink dir/marker; bounded scan 512, deletion 32/run,
  2,048 entries, depth 8; symlink-safe (never follows symlinks); fail-closed on
  any read/stat/remove error; never prune current, active, pending-retirement/
  unproven, wrong-owner/mode, symlink, non-`l-<12hex>` or unrelated entries;
  vanished raced candidates tolerated; repeated/concurrent safe. Evidence:
  default `retired_launch_dirs_have_bounded_retention_and_preserve_active_unproven_unrelated`
  and court `session-fallback-court-retention.txt`
  (`fixture_retired=12 retained_retired=8`,
  `active_preserved=yes unproven_preserved=yes wrong_mode_preserved=yes
  unrelated_preserved=yes symlink_not_followed=yes`, concurrent retained ≤8).
- **Positive early-exit proof matrix (D79):**

  | Case | Evidence required | Result |
  |---|---|---|
  | Spawn failed (`SpawnFailed`) | fresh-auth + configured fallback + attempts + no pre-existing admission evidence; no child exists (trivial retirement) | fallback permitted; missing fresh proof/fallback → `startup_unproven`/`fallback_not_configured` |
  | Confirmed pre-admission unreleased exit | exact gate `pre_admission`, no `admit`/`admitted`, no release sent, `session_begun=0`, no `wayland-0`/`wayland-0-lock`/`input.sock` artifact, proven process-group retirement | fallback permitted (`startup_fallback_proof=pre_admission_unreleased`) |
  | Missing/unconfirmed pre-admission death | no positive gate confirmation | `auth_required`/`admission_ambiguous` |
  | Contradictory listener artifact | `wayland-0` exists in authority runtime dir | `auth_required`/`admission_ambiguous` (`startup_fallback_proof=none`) |
  | External `admit` or `admitted` gate marker | gate contradiction vs supervisor release state | `auth_required`/`admission_ambiguous` |
  | Malformed/unreadable gate marker | exact marker validation failure | `auth_required`/`admission_ambiguous` |
  | Released (`Releasing`) / admitted / running crash / unknown | release token sent or admission/exit uncertain | `auth_required` (`admission_ambiguous`/`reauthentication_required`), no fallback |
  | Retirement unproven | survivors or uncertain `/proc` after pre-admission exit | `auth_required`/`retirement_unproven`, no replacement |

  Pure policy records `StartupFallbackProof` (`none|spawn_failed|
  pre_admission_unreleased`) and refuses `on_retirement_proven` unless proof
  matches admission state and `session_begun=0`. `release_authority_gate`
  re-checks/reaps child exit before writing `admit`; `poll_managed` classifies
  an exit observed during gate observation without post-hoc release. Receipts
  carry `startup_fallback_proof`. Court `early-exit-proof` artifact records the
  four contradictory cases all `auth_required_admission_ambiguous` (not
  fallback).
- **Input-source test race (D81, test-only):** `FakeBroker` accepts only
  connection-closure errors on rejection-expecting writes; the lab-hooks probe
  accepts success or closure write error while independently asserting the
  rejection counter increment and preserved trusted source. Production trust
  policy untouched. Repeated targeted run 10/10 PASS (`shell-1798324422`).
- **Behavioral predicate/provenance semantics (D80):**
  `compat-requirements/3` gives each behavioral row explicit allowed success
  outcomes (`behavioral:<outcome>[,<outcome>...]`); both sides must have equal
  outcomes in the allowed vocabulary, so matching timeout/error/fail/timeout
  outcomes are DIFF/UNKNOWN, never pass; mechanism differences still match.
  Observations bump to `compat-observation/2` (optional
  `behavioral_court_run`), report to `compat-compare/4` (run-id metadata), gate
  to `compat-gate/2`. Required behavioral rows that MATCH additionally need a
  fresh `compat-behavioral-evidence/1` artifact within 900 s with matching
  tracked court-script sha256, manifest sha256, run id on both observations and
  a PASS row whose outcome/values equal the observations; missing/stale/forged/
  static-report-only evidence FAILs. `compat-behavior` emits honest all-OPEN
  evidence. Self-test results: comparator PASS with timeout/error/fail DIFF;
  gate self-test PASS 33 cases including both-timeout/error/fail FAIL,
  mechanism-different success PASS, provenance missing/stale/forged-script/
  forged-row/run-id-mismatch/static-observation/static-report FAIL, fresh
  paired-court evidence PASS (`compat-court-1798324426`,
  `compat-gate-1798324426`, harness-contract only).
- **Commands actually run (fresh artifacts under `lab/artifacts/`; all through
  `./lab/run` inside bounded offline unprivileged Docker, QEMU TCG only):**

  | Command | Result | Fresh artifact / notes |
  |---|---|---|
  | `./lab/run doctor` | **PASS** | `doctor-1798324467`; 4 GiB/0 swap/2 CPU/256 PID, isolation and pinned image/Omarchy/Rust checks |
  | `./lab/run fmt-fix` / `./lab/run fmt` | **PASS** | `fmt-fix-1798324315`, `fmt-1798324316` |
  | `./lab/run clippy` | **PASS** | default `--all-targets -D warnings`; `clippy-1798324317` |
  | `./lab/run shell -- cargo clippy --locked --offline --features lock-fixture,lab-hooks,accelerated-gl --all-targets -- -D warnings` | **PASS** | `shell-1798324323` |
  | `./lab/run test` | **PASS** | **278 passed / 0 failed / 30 ignored**, 43 s container, peak 1,229,418,496 B, `oom_kill=0` (`test-1798324330`); `tests/session_supervisor.rs` 15/15; policy 14 + fake-`/proc` 6; `session_fallback_court` 13 ignored |
  | `./lab/run faults` | **PASS** | copy **101/101** + arena **101/101**; fd 14→14, RSS delta 68/64 KiB (`faults-1798324379`) |
  | `./lab/run app-court` / `wm-court` / `layer-court` / `lock-court` | **PASS** | 2/2, 2/2, 2/2, 4/4 (`app-court-1798324381`, `wm-court-1798324382`, `layer-court-1798324383`, `lock-court-1798324383`) |
  | `./lab/run fallback-court` / `omarchy-court` / `control-plane-court` | **PASS** | 7/7, 1/1, 4/4 (`fallback-court-1798324388`, `omarchy-court-1798324407`, `control-plane-court-1798324409`) |
  | `./lab/run session-fallback-court` | **PASS** | **13/13** contract scenarios incl. role-specific env, early-exit positive proof matrix (4 contradictory cases) and bounded retention (`session-fallback-court-1798324410`, artifacts `session-fallback-court-{startup-fresh-fallback,early-exit-proof,retention,...}.txt`) |
  | targeted input-source trust test ×10 | **PASS** | 10/10 consecutive (`shell-1798324422`) |
  | `./lab/run compat-court --mode self-test` | **PASS** | fixture-only harness contract; timeout/error/fail matching DIFF (`compat-court-1798324426`) |
  | `./lab/run compat-gate --self-test` | **PASS** | 33 cases harness-contract only incl. explicit success vocabularies and provenance missing/stale/forged/static FAIL (`compat-gate-1798324426`) |
  | `./lab/run compat-behavior` | **OPEN (exit 3)** | 9/9 OPEN, 0 PASS; honest all-OPEN `behavioral-evidence.txt`; source audit lines/tool checks (`compat-behavior-1798324427`) |
  | `./lab/run compat-court --mode all` | **PASS (diagnostic)** | `compat-court-1798324429`, 27 s, peak 1,461,104,640 B, `oom_kill=0`; self-test PASS, container BLOCKED exit 134, guest real pinned Hyprland RAN (73 globals, foot mapped, grim 5585 B PNG 320×240) and real supervisor fallback-role env verification `fallback_hyprland_env_verified=yes` (supervisor exit 0, pre_admission/unreleased proof, fallback used/healthy, retirement+cleanup proven, forbidden env 0, XDG_RUNTIME_DIR `/tmp/run`, Hyprland socket `wayland-1`, hyprctl ok, foot mapped, grim 5408 B), Pikes observation PASS; comparison `compat-compare/4` 88 rows = 13 MATCH / 67 DIFF / 7 UNKNOWN / 1 ARCHITECTURAL_DIFFERENCE |
  | `./lab/run compat-gate --reference lab/artifacts/compat-court-1798324429/reference-observation.txt --pikes lab/artifacts/compat-court-1798324429/pikes-observation.txt` | **FAIL (honest)** | `compat-gate-1798324464`, `compat-gate/2`: required_total 53, match 13, failed 40 (29 missing values, 3 behavioral not proven, 7 unknown, 1 diff), behavioral 0/9 proven, provenance missing, 0 unclassified; no requirement weakened |
  | `./lab/run budget` | **PASS** | 34 files **25,758 / 26,500 SLOC** (`supervisor.rs` 1,738 raw/1,400 SLOC, `session/mod.rs` 6,971 raw, deps 64/70/125, unstripped 28,205,176 B, stripped **2,873,552 B**, ready RSS 4,700 KiB, idle 0 ns/0 switches, perf court PASS; outer interference/perf within targets) (`budget-1798324467`) |
  | `./lab/run footprint` | **PASS** | unstripped 28,205,176 B, stripped **2,873,552 B**, hook strings absent, hook flags rejected, baseline RSS 4,680 KiB (`footprint-1798324500`) |
  | `./lab/run faults-extended --suite integrated --shard 0 --shards 100 --debug --timeout 1200 --max-seconds 180` | **PASS** | bounded integrated smoke **1000/1000**, 7 courts, wall 12,563 ms, peak 500,645,888 B, `oom_kill=0`, `forbidden_frames_total=0` (`faults-extended-1798324501`) |
  | short synthetic guest `drm-session-court --count 2` | **NOT RUN** | shared authority IPC/protocol/session state machines unchanged; supervisor-only production change with synthetic guest executed in compat-court above |
  | `./lab/run bench` / separate `perf-court` | **bench NOT RUN; perf court PASS in budget** | control/authority hot path unchanged; `budget-1798324467` ran outer interference bounds, allocation/idle and 5-trial perf court PASS |
  | full 100,000-recovery headless/WM/integrated campaigns | **NOT RUN** | recovery/epoch/fencing/worker IPC state machines unchanged; bounded 1000/1000 integrated smoke + 101×2 faults + all courts + short guest env run cover the diff |

- **What this proves:** fallback compositor role no longer inherits a parent
  pointer, while authority clients still resolve the absolute Pikes socket;
  a real in-guest supervisor fallback path launches real pinned Hyprland and
  observes its environment/socket/hyprctl/foot behavior; retired launch dirs
  are bounded without touching active/unproven/unrelated/symlinked resources;
  early-exit fallback requires positive unreleased pre-admission proof plus
  proven retirement and never proceeds on contradiction/uncertainty; the
  input-source trust test accepts authority-side closure while still proving
  rejection and trusted-source preservation; behavioral acceptance now needs
  explicit per-row success outcomes and fresh paired-court provenance rather
  than matching outcome strings or a static report.
- **Honest non-claims / remaining unverified:** real Hyprland fallback execution
  ran only as the labeled synthetic QEMU TCG guest wrapper result (virtio-gpu/
  VKMS + llvmpipe, guest-local seatd; no physical GPU/scanout, host desktop,
  login/PAM/seatd/logind/VT or real Omarchy shell); the default supervisor court
  stays a POSIX sh contract fixture; retention is same-uid local keep-last-N,
  not an external GC/security boundary; provenance binds local hashes/timestamps
  and run ids, not cryptographic attestation; behavioral courts remain OPEN
  9/9 and the real release gate remains honestly FAIL (53 required, 13 match,
  40 failed); no requirement was weakened; no new subsystem/crate/daemon/model.

## Record: external real-Lua compatibility adapter vertical slice (D82/D83/D84, working tree on 3dc8498)

- **Code state:** working tree on `3dc8498` adds:
  `src/compat_adapter/hl_shim.lua` (bounded Lua 5.5 recording shim),
  `src/compat_adapter/protocol.rs` (standalone validation/translation/wire
  format, no deps), `src/bin/pikes-compat-lua.rs` (separate external binary;
  spawns pinned system `lua`, never linked into authority), `src/core/bindings.rs`
  (pure validated native record table), `src/session/adapter_ipc.rs` (private
  `adapter.sock` bridge), small `session/{mod,wayland,status}.rs` integration
  (arrow keymap keys, configured binding match/dispatch, status counters),
  `tests/compat_lua_adapter.rs`, `tests/lua_adapter_court.rs`,
  `lab/lua_audit.sh`, new `./lab/run lua-adapter-court`, `ADAPTER_*` budgets,
  doctor Lua pin check and docs. No new crate/dependency (deps 64/70/125); no
  Lua runtime linked in authority; no new AI/model operation; six-op control
  plane frozen. All work/validation ran only inside the bounded Docker lab
  (`./lab/run ...`), offline, uid 1000, 4 GiB/0 swap/2 CPU/256 PID.
- **Audit / required `hl.*` API subset (measured, fresh):**
  `./lab/run shell -- sh /pikes/lab/lua_audit.sh` → `shell-1798325806`.
  Runtime `/usr/sbin/lua` `Lua 5.5.1` (pkg `5.5.1-1`, Hyprland 0.57.2 dep; no
  5.4 claim). Unmodified pinned `config/hypr/hyprland.lua` (byte-identical
  private copy; 9 files/9,383 B) evaluates under real Lua 5.5.1 through the
  recording shim: `load_status=ok`, 618 shim lines, **252 `hl.bind` calls**, 87
  `require` calls. Static surface: **30 distinct `hl.*` names / 39 tokens**
  (incl. `hl.dsp.*`). 15 top-level names triggered at load (bind 252,
  window_rule 76, on 23, animation 18, env 15, layer_rule 7, gesture 7,
  config 5, curve 5, get_config 3, get_windows 2, monitor/workspace_rule/
  get_workspace/get_active_monitor 1 each) plus `hl.dsp.*` descriptors
  (exec_cmd 95, global 51, focus 11, group 12, window 34, workspace.special 2,
  layout 1). 15 static names are callback/conditional-only/not executed
  (`dispatch`, `exec_cmd`, `timer`, `unbind`, `device`, `plugin.*`,
  `get_active_window`, `get_active_workspace`, `get_monitors`, `get_monitor`,
  `get_workspace_windows`, `get_workspaces`,
  `exec_scheduled_prop_refresh_immediately`). 23 `hl.on` calls register 16
  events (hyprland.start 3, workspace.created 2, window.open 2,
  window.move_to_workspace 2, monitor.added 2, config.reloaded 2, ten more
  once each); callbacks are registered, never executed, and autostart never
  replays. Shim host policy: `os.execute` never runs (static 3; load-time 0),
  `io.popen` returns nil (2 load-time hardware probes denied; static 3),
  write-mode `io.open`/`os.remove` denied; 36 read `io.open` calls, 0 write
  attempts. Bind classification: 15 native, 96 exec, 141 unsupported; after
  adapter validation installed **73 records = 15 native + 58 aliases** with
  **179 explicitly skipped** (`global:51`, `dispatch:36`,
  `option_unsupported:27`, `workspace_slot_out_of_range:21`,
  `keys_unsupported:11`, `callback_expression:8`, `callback_lua:7`,
  `focus_workspace:5`, `window_move:5`, `window_move_workspace:2`,
  `focus_args:2`, `focus_monitor:2`, `window_swap:2`), 0 duplicate shadows.
  **Honest gap:** config acceptance/keybinding subset only; window rules/
  monitors/layers/animations/gestures/env effects/timers/arbitrary Lua
  callbacks/hyprctl/Quickshell/autostart are not applied; `hyprctl` missing
  in `omarchy-cmd-terminal-cwd` is nonfatal and falls back to `$HOME`.
- **Vertical slice court (`./lab/run lua-adapter-court` → PASS,
  `lua-adapter-court-1798325968`, 3.77 s, peak container ~348 MB):** real
  pinned Lua 5.5.1 + unmodified pinned Omarchy config copy (9 files, 9,383 B,
  hash `882acb64fc679115`) → atomic gen 1 install (73/15/58); `SUPER+RETURN`
  → adapter `omarchy-launch-terminal` → real unmodified foot window tiled
  320×240 (`terminal1_key=1:2`, typing `abc` observed in fixture shell);
  configured native `SUPER+1/2`, `SUPER+Left/Right`, `SUPER+Shift+Left/Right`,
  `SUPER+Shift+2`/`SUPER+Shift+1` execute directly in Rust with zero adapter
  dispatches and layout-generation changes; worker SIGKILL idle (`epoch
  1→2`, recover 2,342 µs) and active restore-pause boundary (`epoch 2→4`,
  recover 27,099 µs) preserve windows/bindings/config/adapter and replay no
  autostart/terminal; lock blocks configured bindings/alias dispatch, lock
  surface keeps keyboard routing and native shortcuts resume after unlock;
  adapter SIGKILL keeps existing window typing/native shortcuts, alias drop
  bounded (`alias_drop_ctl_us=4216`, dropped counter +1) with no hang;
  adapter restart gen 2 reinstall restores external dispatch; valid reload
  gen 3 (3/2/1) atomically replaced bindings and dispatched reloaded command;
  `os.execute`/`io.popen` load-side-effect markers absent; invalid Lua syntax,
  infinite-loop Lua timeout and 600 KiB oversized config each logged explicit
  errors and retained last-known-good gen 4; pinned config restored gen 5
  (73/15/58). Resources: authority FDs 12 initial / 22 max / 22 final, RSS
  min/max 7,072/9,576 KiB; adapter2 RSS 3,104 KiB / 5 FDs. Artifacts:
  `lab/artifacts/lua-adapter-court-1798325968/lua-adapter-court-{summary.txt,adapter.log,adapter2.log}`;
  final post-format re-run `lua-adapter-court-1798326298` PASS 1/1 again
  (3.54 s, adapter RSS 2,256 KiB/5 FDs, authority RSS max 8,836 KiB, same
  73/15/58/179 and reload/lock/kill matrix).
- **Default-suite protocol/authority/lock tests:** `tests/compat_lua_adapter.rs`
  **7 passed** (chord parsing, shim translation/gaps, fail-closed parser,
  >128 rejection, response parsing, authority socket hello/install/
  reject-last-known-good/conflict/bounds/alias dispatch/drop/reconnect/
  configured+default native fallback, locked session routing); `core::bindings`
  4 tests; `architecture_budget` 3 tests.
- **Validation (all inside bounded lab; fresh artifacts):**

  | Command | Result | Evidence |
  |---|---|---|
  | `./lab/run doctor` | **PASS** | `doctor-1798325858`; 4 GiB/0 swap/2 CPU/256 PID, no caps/network/host env, image/rustc/Omarchy pins match; new `PASS lua=Lua 5.5.1 (pkg 5.5.1-1)` |
  | `./lab/run fmt-fix` / `fmt` / `clippy` (+ feature `lab-hooks,lock-fixture`) | **PASS** | initial `fmt-fix-1798325820`, `fmt-1798325821`, `clippy-1798325840`, feature clippy `shell-1798325845` (0 warnings); final post-edit recheck `fmt-fix-1798326224`, `fmt-1798326226`, `clippy-1798326227` all exit 0 |
  | `./lab/run test` | **PASS** | **290 passed, 0 failed, 31 ignored** (35 suites) `test-1798325858` (+12 passed/+1 ignored vs D80); final post-format run `test-1798326257` same counts |
  | `./lab/run faults` | **PASS** | 101/101 copy + 101/101 arena `faults-1798325905` |
  | `./lab/run app-court` / `wm-court` / `layer-court` | **PASS** | 2/2, 2/2, 2/2 (`app-court-1798325910`, `wm-court-1798325910`, `layer-court-1798325915`) |
  | `./lab/run lock-court` / `control-plane-court` | **PASS** | 4/4, 4/4 (`lock-court-1798325927`, `control-plane-court-1798325929`) |
  | `./lab/run fallback-court` / `omarchy-court` / `session-fallback-court` | **PASS** | 7/7, 1/1, 13/13 (`fallback-court-1798325937`, `omarchy-court-1798325934`, `session-fallback-court-1798325916`) |
  | `./lab/run lua-adapter-court` | **PASS** | 1/1, 3.77 s `lua-adapter-court-1798325968` (details above) |
  | `./lab/run budget` | **PASS** | `budget-1798325983`: trusted 36 files **26,447 / 26,500 SLOC**, `session/mod.rs` 6,993/7,000 raw; adapter 1,159/1,400 Rust SLOC (611 + 548), shim 627/800 lines; authority binary 28,385,072/2,895,904 B; adapter binary 1,845,608/580,856 B; deps 64/70/125; ready RSS 4,708/6,144 KiB; idle 0 ns/0 switches; arena minflt 0/5200 slots/0 retiring; interference 622 ok/0 err; perf court PASS; `budget_verdict=PASS` |
  | `./lab/run footprint` | **PASS** | `footprint-1798326014`: authority unstripped 28,385,072 B / stripped 2,895,904 B; adapter unstripped 1,845,608 B / stripped 580,856 B; same 4 dynamic libs; deps 64/70; all hook strings absent; production supervisor fail-closed exit 3/auth_required; baseline RSS 4,752 KiB; `budget_verdict=yes` |
  | `./lab/run perf-court` | **PASS** | `perf-court-1798326019`: worst pooled frame p50 delta 207.7 µs, p99 delta 402.9 µs, frame p99 pooled/worst 550.9/593.9 µs, input p99 492.9/496.9 µs, control p99 614.7/637.5 µs, 0 errors, min 2,662.97 fps / 26,754.3 req/s |
  | `./lab/run bench` | **PASS** | 15/15 release tests `bench-1798326021` (idle budget PASS, 4.35 s) |
  | `./lab/run faults-extended --suite integrated --shard 0 --shards 100 --debug --timeout 1200 --max-seconds 180` | **PASS** | bounded integrated smoke **1000/1000** (`faults-extended-1798326029`, 7 courts, wall 12,443 ms, peak 646,668,288 B, `forbidden_frames_total=0`) |
  | `./lab/run drm-session-court --count 2` | **PASS (TCG guest)** | `drm-session-court-1798326053`, 2 recoveries, 5 verified frames, exact 640×480 XRGB8888 oracle, FDs 12→15, RSS 4,756→6,428 KiB; labeled synthetic QEMU TCG guest VKMS/virtio-gpu, not physical/R2/R3 |
  | full 100,000-recovery campaigns | **NOT RUN** | recovery/epoch/fencing/worker-IPC state machines unchanged; bounded 1000/1000 integrated smoke + 101×2 faults + all courts + short guest court cover the authority/input/binding diff |
  | `compat-court` / `compat-gate` | **NOT RUN this change** | previous real paired court `compat-court-1798324429` and gate `compat-gate-1798324464` remain the latest; release gate remains honestly **FAIL** (53 required, 13 match, 40 failed, behavioral 0/9); no required compatibility row is claimed newly passed; the new adapter slice is separately courted and full Omarchy config/IPC/Quickshell rows stay OPEN |

- **What this proves:** the pinned unmodified Omarchy Hyprland Lua config
  evaluates under real pinned Lua 5.5.1 in a separate external process with
  bounded host API and denied load-time shell side effects; a validated
  subset of its declarative keybindings becomes native typed records + opaque
  adapter aliases installed atomically; Omarchy's own `SUPER+RETURN` opens a
  real foot terminal and typing works; native window/workspace shortcuts run
  directly in Rust with no Lua/IPC per press and survive adapter and renderer
  failure; lock isolation and renderer-restart no-replay hold; the adapter
  fails open/bounded for external commands and reinstalls atomically on
  restart/reload while refusing malformed/hostile configs with last-known-good.
- **Honest non-claims / remaining open gates:** this is a bounded vertical
  slice, **not full Omarchy config compatibility**; window rules/monitors/
  layers/animations/curves/gestures/env effects/timers/arbitrary Lua
  callbacks/autostart/`hyprctl`/Hyprland IPC/`omarchy-shell`/Quickshell/PAM/
  Xwayland/portals/clipboard/IME/physical GPU/DRM/seat/login remain open;
  no Lua 5.4 claim; system Lua is external and the lab uses a `uwsm-app`/
  terminal-list environment substitution and fixture shell; external command
  side effects are trusted-config/adapter-owned and not transactional; no
  new AI/model operation and agents use the native typed API, not Lua.

## Record: scheduled adapter IPC, 1024-binding lookup, generation-bound aliases/token acks, transaction rejection and fallback assertion fix (D85–D87, working tree on e08b651)

- **Code state:** working tree on `e08b651` changes
  `src/session/adapter_ipc.rs` (bounded per-iteration service, complete-line
  backlog hook, whole-transaction rejection/nested/unexpected-line handling,
  token-echoing `ok install token=.. gen=..` / `err install token=.. reason=..`,
  compact status formatter), `src/core/bindings.rs` (MAX_BINDINGS=1024,
  keycodes 1..=127, sorted packed-key binary search, duplicate/validation
  cleanup), `src/session/mod.rs` (2-line bounded adapter-service scheduling:
  zero-timeout while complete buffered lines remain, one service pass per
  iteration, no busy spin/blocking), `src/compat_adapter/protocol.rs`
  (1024 ceiling, AliasBook generation/ack state machine, strict token-echo
  response/error parsers, generation-bound alias prefixes),
  `src/bin/pikes-compat-lua.rs` (process nonce, never-reused attempt token,
  token-correlated reply handling, fail-closed uncertain-dispatch logging,
  late/duplicate/stale ack handling), `tests/compat_lua_adapter.rs` (fragmented
  127/128/129/251/1024 installs, transaction rejection matrix, pure alias/ack
  matrix, deterministic real-adapter fake-authority lost/delayed/mismatched/
  duplicate-ack process regression, 1024-binding input-dispatch sample),
  `tests/session_fallback_court.rs` (exact observed `unlocked` label assertion),
  `tests/bench.rs` (1024-binding lookup benchmark), `lab/budgets.env` (adapter
  budget 1,600 with measured justification), docs. `hl_shim.lua` unchanged;
  no new crate/dependency (deps 64 normal/70 all/125 lock); no Lua linkage in
  authority; six-op control plane/diagnose schema unchanged; no new model/AI
  operation. All commands ran only inside the bounded offline unprivileged
  Docker lab through `./lab/run ...`.
- **IPC buffering/scheduling design:** `service()` reads up to 512 bytes and
  services at most 16 complete lines per event-loop iteration. When complete
  lines remain in the read buffer after that batch (including after the
  kernel socket has been drained), `has_pending_lines()` makes `next_timeout`
  return zero and the loop runs one bounded service pass per iteration (the
  previous per-poll readiness-only callback could strand buffered lines).
  Incomplete lines wait normally for more socket data; zero timeout occurs
  only while a complete buffered line exists; no busy spin or blocking.
  Line caps: 512-byte line (max valid alias record ≤84 B incl. newline;
  generated 1024-record fixture 28,204 B), 8 KiB write buffer, ≤1024 records.
- **Capacity / lookup implementation and measurements:** `MAX_BINDINGS=1024`
  in adapter protocol and authority table; accepted keycodes 1..=127 (static
  typing keymap plus standard input codes up to 127; client XKB keymap remains
  the smaller typing subset). Authority records are sorted at install by
  `((modifiers & mask) << 8) | keycode`; lookup is binary search (native path
  no allocation; alias path bounded ≤64-byte clone). Duplicate chords in one
  authority transaction remain rejected (whole transaction); adapter Lua-load
  duplicate chords remain last-wins and counted. Fragmented install matrix
  (`shell-1798334318`, chunks 7/29/131/3/257 bytes with deliberate 1 ms sleeps):

  | Bindings | Wire bytes | Elapsed (incl. chunk sleeps) | Result |
  |---|---|---|---|
  | 127 | 3,472 | 14.8 ms | `ok install token=.. gen=1 records=127`; status applied |
  | 128 | 3,498 | 14.8 ms | `ok install token=.. gen=2 records=128`; status applied |
  | 129 | 3,524 | 14.8 ms | `ok install token=.. gen=3 records=129`; status applied |
  | 251 | 6,836 | 28.3 ms | `ok install token=.. gen=4 records=251`; status applied |
  | 1,024 | 28,204 | 115.8 ms | `ok install token=.. gen=5 records=1024 native=1023 aliases=1`; alias chord dispatched, native chord consumed with no adapter dispatch, all lines processed |

  Release lookup microbench (`bench-1798334509`, 100,000 samples over 1024
  records): mean **64.4 ns**, median **40 ns**, p99 **60 ns**, max **1,903 ns**
  (diagnostic bounded assertion median <10 µs, p99 <100 µs); end-to-end lab
  synthetic-key ctl dispatch with 1024 installed bindings
  (`shell-1798334318`, 30 samples): median **15 µs**, max **24 µs**.
- **Alias non-reuse / token-ack / fail-closed matrix (D86):** aliases are
  `c<process-nonce>-<never-reused-attempt-token>-<index>`. Pure `AliasBook`
  test (`test-1798334393`): unacknowledged/lost-ack dispatch → explicit
  `uncertain_generation` drop; mismatched token → stale ignored; delayed old
  ack → duplicate ignored; matching ack commits generation/counts; old alias
  after reload → `unknown_alias`, never new command; consistent matching
  rejection with no prior ambiguity keeps old map; error for a later
  transaction after an earlier ambiguity stays uncertain; later matching
  success recovers; inconsistent response counts do not swap; different
  process nonces never collide. Deterministic real `pikes-compat-lua` process
  regression with a fake authority socket and shim-output fixture
  (`real_adapter_fails_closed_on_lost_delayed_and_mismatched_install_acks` in
  `test-1798334393`):

  | Case | Observed policy |
  |---|---|
  | Initial install token 1 ack withheld | `dispatch alias1` logged `dispatch_dropped reason=uncertain_generation`; command A not executed |
  | Mismatched ack token 999 | `install_response_stale token=999 expected=1`; still uncertain; dispatch dropped |
  | Matching ack token 1 gen 1 counts 2/1/1 | `install_ok reload=0 gen=1 ... token=1`; command A executed once |
  | Reload B token 2 ack withheld (aliases differ) | old and new aliases both dropped uncertain; B not run; A not re-run |
  | Delayed old ack token 1 while awaiting token 2 | `install_response_duplicate token=1`; still uncertain; old alias does not execute |
  | Matching ack token 2 gen 2 | `install_ok reload=1 gen=2 ... token=2`; old alias → `unknown_alias` drop; new alias executes B; A remains once |
  | Third reload token 3 rejected `err install token=3 reason=invalid_alias` | `install_rejected token=3 reason=invalid_alias uncertain=0`; gen-2 map retained (B executes again), C never runs |
  | Duplicate ack token 2 after commit | `install_response_duplicate token=2`; state unchanged |

- **Whole-transaction rejection vs unsupported declarations (D86):**
  `authority_rejects_malformed_install_transactions_and_keeps_last_known_good`
  (`test-1798334393`) covers nested install/missing end, unexpected line in
  middle, token mismatch, invalid end token, short/extra record count,
  invalid record/action/modifier/keycode/alias/workspace, count 1025, duplicate
  chord, invalid header, extra end, out-of-transaction rec/end, unknown command,
  truncated connection close and oversized line/connection drop: every case
  returns one token-echoing error and leaves generation 1 records 2
  (1 native/1 alias) intact; last-known-good alias still dispatches and
  existing/native paths continue. Unsupported individual Lua declarations
  remain explicit adapter skips (73 records/179 skips unchanged).
- **Fallback court state-label assertion fix (D87):**
  `assert_reauth_fail_closed(expect_between_polls=true)` in
  `tests/session_fallback_court.rs` previously accepted `last_lock_state` as
  `unlocked | unknown` although the test waits for observed `unlocked` before
  locking and killing the authority between polls. It now asserts the exact
  observed receipt label `unlocked` while keeping all fail-closed
  outcome/auth-reason/no-restart/no-fallback/proof assertions (cached unlocked
  state is never trusted). Fresh `session-fallback-court-1798334458` **13/13
  PASS**; safety semantics unchanged.
- **Budget / footprint / complete deployment (fresh):** authority remained
  within the unchanged 26,500 ceiling at **26,461/26,500 SLOC** (36 files;
  +14 net vs 26,447 after consolidating verbose status formatting;
  `adapter_ipc.rs` raw 472→478 / SLOC 434→438, `core/bindings.rs` raw 484→552 /
  SLOC 221→227, `session/mod.rs` raw 6,993→6,997 / SLOC 5,689→5,693, budget
  7,000 raw); adapter budget deliberately raised 1,400→1,600 for D86's alias
  transaction state machine, measured **1,526/1,600 SLOC** (`pikes-compat-lua`
  758, `protocol.rs` 768) vs 1,159 baseline; shim 627/800. `budget-1798334522`
  PASS: authority binary 28,308,232 B unstripped / 2,887,576 B stripped (vs
  D84 28,385,072/2,895,904), adapter binary 1,958,472 B / 594,104 B stripped
  (vs D84 1,845,608/580,856, no Lua linkage), deps 64/70/125, ready RSS 3,772
  KiB, idle 0 ns/0 switches, arena minflt 0 / 5,200 slots / 0 retiring /
  384,000,000 snapshot bytes, interference 618 ok/0 err with frame p50/p99
  138.3/273.4 → 175.6/231.6 µs (allowed 51,367.2 µs) and input p99 24.2→50.8 µs
  (limit 250,000 µs), perf court PASS (`budget-1798334522`). `footprint-1798334545`
  PASS: baseline RSS 3,904 KiB, all checked hook strings ABSENT, hook flags
  rejected, prod ctl hook `err unknown command`, diagnose/schema/export yes,
  supervisor fail-closed exit 3/auth_required/unknown, `budget_verdict=yes`.
  Perf court `perf-court-1798334492` PASS: worst pooled frame p50 delta 208.4 µs
  / worst-trial 215.7 µs, frame p99 delta 407.4/424.9 µs, frame p99
  521.7/568.2 µs, input p99 508.0/525.3 µs, control p99 599.6/628.0 µs, 0
  errors, min 2,926.3 frames/s and 25,876.1 control req/s. Bench
  `bench-1798334509` **16/16** PASS (4.27 s; idle budget PASS; new lookup line).
  Complete deployment footprint: authority stripped 2,887,576 B + external
  adapter stripped 594,104 B + system `/usr/sbin/lua` + user config home;
  split idle authority+worker RSS ~3,872+3,224 KiB (`bench-1798334509`
  workload5), adapter court busy 2,368 KiB/5 FDs
  (`lua-adapter-court-1798334335`). Trusted and deployment footprints are
  reported separately, not conflated.
- **Commands actually run (fresh artifacts; all inside bounded offline lab):**

  | Command | Result | Fresh artifact / notes |
  |---|---|---|
  | `./lab/run doctor` | **PASS** | `doctor-1798334714`; 4 GiB/0 swap/2 CPU/256 PID, isolation, image/rustc/Omarchy/Lua pins |
  | `./lab/run fmt-fix` / `./lab/run fmt` | **PASS** | `fmt-fix-1798334392`, `fmt-1798334701` |
  | `./lab/run clippy` (default) | **PASS** | `clippy-1798334702` |
  | `./lab/run shell -- cargo clippy --locked --offline --features lock-fixture,lab-hooks,accelerated-gl --all-targets -- -D warnings` | **PASS** | `shell-1798334708` |
  | `./lab/run test` | **PASS** | **296 passed / 0 failed / 31 ignored** (`test-1798334393`; lib 125, bench 16, compat_lua_adapter 11, authority_boundary 14, architecture_budget 3, etc.) |
  | `./lab/run faults` | **PASS** | copy **101/101** + arena **101/101** (`faults-1798334443`; fd 15→15, RSS delta 68/4 KiB) |
  | `./lab/run app-court` / `wm-court` / `layer-court` / `lock-court` | **PASS** | 2/2, 2/2, 2/2, 4/4 (`app-court-1798334449`, `wm-court-1798334450`, `layer-court-1798334451`, `lock-court-1798334451`) |
  | `./lab/run control-plane-court` / `omarchy-court` / `session-fallback-court` / `fallback-court` | **PASS** | 4/4, 1/1, **13/13**, 7/7 (`control-plane-court-1798334456`, `omarchy-court-1798334457`, `session-fallback-court-1798334458`, `fallback-court-1798334467`) |
  | `./lab/run lua-adapter-court` | **PASS** | 1/1, 3.43 s `lua-adapter-court-1798334335`: real Lua 5.5.1 pinned config 73/15/58, 179 skips, foot/typing, native zero-dispatch, worker kills/reloads/adapter restart/gen 5 restore; authority FDs 12/22/22, RSS 6,100–8,556 KiB; adapter2 RSS 2,368 KiB/5 FDs |
  | `./lab/run perf-court` | **PASS** | `perf-court-1798334492` (numbers above) |
  | `./lab/run bench` | **PASS** | **16/16** `bench-1798334509`; includes `configured_binding_lookup ... mean_ns=64.4 median_ns=40 p99_ns=60` |
  | `./lab/run budget` | **PASS** | `budget-1798334522` (SLOC/binary/RSS/idle/arena/interference/perf above) |
  | `./lab/run footprint` | **PASS** | `footprint-1798334545` (numbers above; hook strings absent) |
  | `./lab/run faults-extended --suite integrated --shard 0 --shards 100 --debug --timeout 1200 --max-seconds 180` | **PASS** | bounded smoke **1000/1000**, 7 courts, wall 11,997 ms, `forbidden_frames_total=0` (`faults-extended-1798334548`) |
  | `./lab/run drm-session-court --count 2 --max-seconds 60` | **PASS (TCG guest)** | `drm-session-court-1798334567`: 2 recoveries, 5 verified frames, exact 640×480 XRGB8888 oracle, boundaries idle/submit, disconnect-during-paused-recovery, fd growth 0, RSS 4,704→6,408 KiB; labeled synthetic QEMU TCG VKMS/virtio-gpu, not physical/R2/R3 |
  | full 100,000-recovery headless/WM/integrated campaigns | **NOT RUN** | recovery/epoch/fencing/worker-IPC state machines unchanged; event-loop adapter service scheduling changed (bounded IPC only), covered by 1000/1000 integrated smoke + 101×2 faults + in-process 1024-bound tests + all courts + short guest court; full campaign remains a separate gate |
  | compat-court / compat-gate | **NOT RUN this change** | latest remain `compat-court-1798324429` / `compat-gate-1798324464`; release gate remains honestly FAIL (53 required, 13 match, 40 failed); no compatibility row newly claimed |

- **What this proves:** buffered complete adapter lines are no longer stranded
  after a kernel socket drain; a 1024-binding table is bounded, installable
  over fragmented 512-byte reads and binary-searched with measured sub-100 ns
  release lookup; malformed/incomplete/inconsistent transactions reject whole
  and retain last-known-good; aliases are generation-bound/non-reused; token
  correlation and fail-closed uncertainty ensure lost/delayed/mismatched/
  duplicate acknowledgements never execute a wrong command (native bindings
  unaffected); the fallback court's observed diagnostic state label assertion
  matches receipt semantics without weakening fail-closed safety; trusted
  authority budget unchanged, adapter budget deliberately adjusted with
  measured justification.
- **Honest non-claims / remaining open gates:** no full Omarchy/Lua config
  semantics (window rules/monitors/layers/animations/curves/gestures/env/
  timers/arbitrary callbacks/autostart/hyprctl/IPC/Quickshell/PAM/Xwayland/
  portals/clipboard/IME); no Lua 5.4 claim; no physical GPU/DRM/KMS/input/
  seat/login; no LLM/model/diagnostic process or network path; the 1,024
  ceiling/line caps are bounded fixed limits, not an unbounded binding store;
  external command side effects remain trusted-config/adapter-owned and not
  transactional; alias uncertainty drops external dispatches until a matching
  acknowledgement/reload resolves them (native actions continue); lab and
  guest court results are synthetic/software and not production hardware/
  real-time/SLO evidence.

## Record: shared typed native command vocabulary and essential native WM operations (D88–D89, working tree on 9fa74e1)

- **What the partial work contained and what was completed/fixed:** the
  previous attempt left uncommitted D88/D89 implementation across WM/core,
  control plane, Lua adapter/shim, session dispatch and tests. Review found it
  built and passed default tests but had gaps: default shortcuts only reached
  workspaces 1..3; `xdg_toplevel.configure` omitted the `fullscreen` state;
  the native-commands court lacked explicit validate/stale-session/shortcut-
  implicit-target and client `set_fullscreen`/`unset_fullscreen` coverage. I
  completed: ten-workspace default bindings (`Alt+1..9/0`, shift move),
  fullscreen configure state `2` with configure-state deduplication and
  restore, and those court assertions; corrected budget rationale text to the
  actual consolidation/file counts; updated all docs listed below.
- **Shared typed command vocabulary / permissions / reversibility:** one
  closed `WmCommand` enum + pure `Wm::apply_command_in` reducer in
  `src/core/wm.rs` serves physical bindings, configured Lua native tokens,
  control-plane actions and future Hyprland IPC. Commands: `FocusPrev/Next`,
  `FocusDirection(Left|Right|Up|Down)`, `FocusWindow`, `SwapPrev/Next`,
  `SwapDirection`, `SwitchWorkspace(0..9)`, `MoveToWorkspace`,
  `Close`, `ToggleFloat`, `ToggleFullscreen`. Semantics are shared,
  permissions are not: physical/Lua shortcuts resolve implicit focused/
  current targets at dispatch time; control-plane/AI mutations require
  explicit targets + exact `expected_session_id` + exact
  `expected_layout_generation` + `--wm` + unlocked session. Control action
  enum (protocol_version 3): reversible `layout.move_window`,
  `layout.swap_window`, `focus.window`, `focus.direction` (explicit window
  must be focused), `workspace.switch` (`1..=10`), `window.toggle_float`,
  `window.toggle_fullscreen`; irreversible `window.close`
  (`status:"close_requested"`, `reversible:false`, rollback rejects
  `irreversible_transaction`). History remains bounded (16 records).
- **Semantics:** ten workspaces with hidden retention/recovery; directional
  focus picks nearest other visible window whose doubled rect-center is
  strictly in the direction (primary gap, orthogonal gap, stable order, no
  wrap); float uses deterministic centered 2/3 usable-area rect (53,40,213x160
  on 320x240) cascaded 16 px per floating index, clamped, excluded from
  tiling and stacked above tiled; fullscreen uses full output (0,0,320x240),
  ignores exclusive zones, stacks above floating, restores prior state/order;
  regular-layer stacking tiled < floating < fullscreen with layer top/overlay
  still above; configure sends wire states `2` fullscreen + `4` activated with
  size updates; client `set_fullscreen`/`unset_fullscreen` maps onto the
  shared toggle; close sends only `xdg_toplevel.close`, client may ignore,
  layout updates on actual unmap/destroy; lock rejects all commands;
  worker kill/recovery preserves state/pixels/accepted connection identities;
  pointer hit-testing follows visible stacking (floating/fullscreen over tiled).
  Lua adapter wire tokens `focus_*`, `swap_*`, `close`, `float`, `fullscreen`,
  `workspace:0..9`, `move_workspace:0..9` map to the same commands; native
  shortcuts execute directly in Rust with zero adapter dispatches.
- **Fresh validation (all inside bounded offline lab; software headless unless
  labeled):**

  | Command | Result | Fresh artifact / notes |
  |---|---|---|
  | `./lab/run doctor` | **PASS** | `doctor-1798337580` (4 GiB/0 swap/2 CPU/256 PID, isolation, pinned image/rustc/Omarchy/Lua/foot) |
  | `./lab/run fmt-fix` / `fmt` | **PASS** | `fmt-fix-1798338329`, `fmt-1798338334` |
  | `./lab/run clippy` / feature clippy (`lock-fixture,lab-hooks,accelerated-gl`) | **PASS** | `clippy-1798338336`, `shell-1798338390` |
  | `./lab/run test` | **PASS** | **301 passed / 0 failed / 32 ignored** (`test-1798338344`; 13 `tests/wm.rs` incl. floating/fullscreen pointer hit-testing stacking, 10 `tests/control_plane.rs`, updated `compat_lua_adapter`/omarchy/lua/architecture tests) |
  | `./lab/run faults` | **PASS** | copy **101/101** + arena **101/101** (`faults-1798337941`) |
  | `./lab/run app-court` / `wm-court` / `layer-court` / `lock-court` | **PASS** | 2/2, 2/2, 2/2, 4/4 (`app-court-1798337942`, `wm-court-1798337943`, `layer-court-1798337944`, `lock-court-1798337945`) |
  | `./lab/run fallback-court` / `omarchy-court` / `control-plane-court` / `lua-adapter-court` / `session-fallback-court` | **PASS** | 7/7, 1/1, 4/4, 1/1, 13/13 (`fallback-court-1798337947`, `omarchy-court-1798337967`, `control-plane-court-1798337969`, `lua-adapter-court-1798337970`, `session-fallback-court-1798337975`); lua court 102 records = 44 native/58 aliases, 150 explicit skips, native shortcuts workspace/focus/swap/move/float/fullscreen/close, authority FD 12/19, RSS 7,372–9,756 KiB, adapter2 3,144 KiB/5 FDs |
  | `./lab/run native-commands-court` | **PASS** | `native-commands-court-1798337974`: real foot 1.29.0 typing `abc`; ten workspaces; implicit-target physical shortcuts; float 53,40,213x160; fullscreen 0,0,320x240; directional focus; client set/unset fullscreen; validate/stale-layout/stale-session/locked rejects; close honored (foot exits) + ignored (state retained, rollback `irreversible_transaction`); worker kills recovered while floating/fullscreen with accepted connection ids preserved; rollback move/switch/float/fullscreen/focus; FD 12→18, RSS 7,272–8,968 KiB, duration 298 ms |
  | `./lab/run budget` | **PASS** | `budget-1798337988`: authority SLOC **27,408/28,500** in 37 files; top `session/mod.rs` 5,241 SLOC/6,499 raw (budget 6,600), `control.rs` 2,514/2,650, `control_presentation.rs` 453/475, `control_plane.rs` 1,881/1,980, `control_cli.rs` 781/820; renderer **1,637/1,800**; adapter Rust **1,559/1,600** (bin 758 + protocol 801), shim **648/800**; deployment SLOC **30,604/32,000**; deps 64 normal/70 all/125 lock; authority binary 28,787,192 B unstripped / 2,958,848 B stripped; adapter 1,967,240/596,456 B; deployment stripped 3,555,304/4,194,304 B; ready RSS 4,584/6,144 KiB; idle 0 ns/0 ctx; arena minflt 0/5,200 slots/0 retiring/384,000,000 snapshot bytes; interference 616 ok/0 err, frame p50/p99 122.2/257.1→182.0/240.9 µs (allowed 51,285.3 µs), input p99 28.6→55.2 µs; perf court PASS |
  | `./lab/run footprint` | **PASS** | `footprint-1798338025`: baseline RSS 4,664 KiB, all hook strings ABSENT, hook flags rejected, prod ctl `err unknown command`, `budget_verdict=yes` |
  | `./lab/run perf-court` | **PASS** | `perf-court-1798338025`: 5 patterns × 5 paired trials; worst pooled/worst-trial frame p50 delta 206.3/219.3 µs (limit 1 ms), frame p99 delta 402.6/431.7 µs (2 ms), frame p99 537.4/588.3 µs (5 ms), input p99 464.1/503.0 µs (2 ms), control p99 630.7/688.4 µs (2 ms), 0 errors, min 2,767.7 frames/s and 25,175.5 control req/s |
  | `./lab/run bench` | **PASS** | **16/16** `bench-1798338027`; configured 1024-binding lookup mean 70.5 ns/median 50/p99 70 ns; idle/arena/allocation budgets PASS |
  | `./lab/run faults-extended --suite integrated --shard 0 --shards 100 --debug --timeout 1200 --max-seconds 180` | **PASS** | bounded smoke **1000/1000**, wall 13,234 ms, `forbidden_frames_total=0` (`faults-extended-1798338040`) |
  | `./lab/run drm-session-court --count 2 --max-seconds 60` | **PASS (TCG guest)** | `drm-session-court-1798338058`: 2 recoveries, 5 verified frames, exact 640×480 XRGB8888 oracle, boundaries idle/submit, second-client disconnect during paused recovery, FD growth 0, RSS 4,708→6,360 KiB; labeled synthetic QEMU TCG VKMS, not physical GPU/R2/R3 |
  | `./lab/run shell -- sh /pikes/lab/lua_audit.sh` | **PASS** | `shell-1798338083`: real Lua 5.5.1 loads unmodified pinned config, `records=618`, 252 binds, 30 static hl names/39 tokens, 44 native/96 exec/112 unsupported baseline, side effects denied |
  | full 100,000-recovery headless/WM/integrated campaigns | **NOT RUN** | recovery/epoch/fencing/worker-IPC state machines unchanged; D88 changes WM state/dispatch/control presentation bookkeeping (no worker protocol/epoch transition changes); covered by 101×2 faults + 1000/1000 integrated smoke + native-commands court worker kills + all courts; full campaign remains a separate gate |
  | compat-court / compat-gate | **NOT RUN this change** | no compatibility claim changed; latest remain `compat-court-1798324429` / `compat-gate-1798324464`; release gate remains honestly FAIL |

- **Budget rationale (D89):** authority WM glue/helpers were consolidated from
  `session/mod.rs` into `session/wm.rs` (`session/mod.rs` raw 6,997→6,499,
  new `session/wm.rs` 576 raw lines) before adding the shared reducer; no
  production code moved outside the trusted boundary to game counters.
  Authority SLOC ceiling was deliberately adjusted 26,500→28,500 (measured
  27,408, 1,092/3.8% headroom) for essential compositor semantics; focused
  ceilings follow measured values; `session/mod.rs` raw budget was reduced
  7,000→6,600. New separate renderer (`1,800`), complete-deployment SLOC
  (`32,000`) and combined stripped-binary (`4 MiB`) budgets were added, and
  adapter Rust/shim/binary budgets remain separate (1,559/1,600 SLOC,
  648/800 lines, 1,967,240/2,500,000 B unstripped, 596,456/1,048,576 B
  stripped; combined deployment stripped 3,555,304 B). Per-file SLOC from the
  fresh budget: `session/mod.rs` 5,241 (6,499 raw/6,600), `core/control.rs`
  2,514/2,650, `session/control_plane.rs` 1,881/1,980, `session/wayland.rs`
  1,853, `core/mod.rs` 1,444, `supervisor.rs` 1,400, `session/status.rs`
  1,044, `ipc.rs` 950, `main.rs` 910, `core/journal.rs` 829, `core/wm.rs` 825,
  `omarchy.rs` 821, `control_presentation.rs` 453/475, `control_cli.rs`
  781/820, adapter bin 758, adapter protocol 801, shim 648 lines, renderer
  `software.rs`+`worker.rs` 1,637/1,800.
- **Honest non-claims / remaining open gates:** minimal WM semantics only
  (column tiling, ten workspaces, deterministic float/fullscreen, directional
  focus, close request); no gaps/config rules/monitors/visual effects/
  popups/CSD; no full Hyprland config/Lua semantics/IPC or Omarchy shell;
  no LLM/model/proposal engine in the authority; no physical GPU/DRM/KMS/
  seat/login/PAM; no delegated/scoped agent permissions; `scanout_kernel_confirmed`
  remains unavailable/never emitted on software headless; compat release gate
  remains open/FAIL; lab and guest results are synthetic/software and not
  production hardware/real-time/SLO evidence.

## Record: configured binding replacement, atomic follow move, bounded trusted `io.popen` and fullscreen focus invariant (D90/D91, working tree on `d57ac4b`)

- **Scope (2026-12-27, HEAD `d57ac4b` + uncommitted D90/D91 fixes):** four
  reviewer P0 fixes inside the bounded lab: configured binding table replaces
  defaults; explicit atomic `follow` move-to-workspace; bounded trusted live
  config `io.popen` vs discovery denial; fullscreen/focus visibility invariant.
  Backend software headless (320×240) for default/courts, QEMU TCG guest for
  `drm-session-court` and the one-off Hyprland 0.57.2 reference probe; no
  physical GPU/display/session was used.

### Commands and results (fresh `lab/artifacts/` only)

| Command | Result | Fresh artifact / key output |
|---|---|---|
| `./lab/run doctor` | **PASS** | `doctor-1798344766`: bounded 4 GiB/0 swap/2 CPU/256 PID, offline/no-python image, tools/pins verified |
| `./lab/run fmt-fix` / `fmt` | **PASS** | `fmt-fix-1798345181`, `fmt-1798345182` |
| `./lab/run clippy` | **PASS** | `clippy-1798345183` (`--all-targets -D warnings`); feature clippy `lock-fixture,lab-hooks` PASS `shell-1798345246` |
| `./lab/run test` | **PASS** | `test-1798345189`: **308 passed / 0 failed / 32 ignored** across 36 test binaries (was 301/32; +7 default tests: wm follow-under-saturation + fullscreen-focus invariant, control-plane follow/fullscreen invariant, compat adapter table replacement + follow wire tokens, and core wm follow/invariant unit tests) |
| `./lab/run faults` | **PASS** | `faults-1798344265`: **101/101 copy and 101/101 arena** (`iterations=63`, seed `0x50696b6573210001`); copy FD 15/15 RSS Δ68 KiB; arena FD 15/15 RSS Δ8 KiB |
| `./lab/run wm-court` | **PASS** | `wm-court-1798344256` 2/2: real foot 1.29.0 tiling/focus/workspaces/pointer, D90 follow move to ws2 (`ws2_right_nonbg=36504`, proof `ab`/`cd`, restored hash match), worker kill recovery accepted ids `1,2,3`, `wm_focus=2:5`, FD max 21, RSS 7,288–7,620 KiB |
| `./lab/run control-plane-court` | **PASS** | `control-plane-court-1798344256` 4/4 (real foot reversible slice, busy desktop/conditional layout/presentation evidence, supersession, lock-before-presentation) |
| `./lab/run native-commands-court` | **PASS** | `native-commands-court-1798344257` 1/1: ten workspaces, float/fullscreen/directional/close/rollback, worker recovery, FD 12→18, RSS 6,720–8,052 KiB, 274 ms |
| `./lab/run lua-adapter-court` | **PASS** | `lua-adapter-court-1798345184` 1/1: 102 records (44 native/58 aliases/150 skips), trusted popen exact/cap/hung-kill/no-replay, discovery denied, binding replacement/unbound pass-through, follow behavior, FD 12→19, RSS 7,020–9,556 KiB, adapter2 3,228 KiB/5 FDs, 4,593 ms |
| `./lab/run app-court` / `layer-court` / `lock-court` / `fallback-court` / `session-fallback-court` / `omarchy-court` | **PASS** | `app-court-1798344267` 2/2; `layer-court-1798344268` 2/2; `lock-court-1798344268` 4/4; `fallback-court-1798344270` 7/7; `session-fallback-court-1798344291` 13/13; `omarchy-court-1798344310` 1/1 (Quickshell 0.3.2 slice, foot, lock/recovery exact) |
| `./lab/run faults-extended --suite integrated --shard 0 --shards 100 --debug --max-seconds 180` | **PASS** | `faults-extended-1798344327`: bounded smoke **1000/1000**, wall 12,273 ms, all seven integrated courts, `forbidden_frames_total=0` |
| `./lab/run drm-session-court --count 2 --max-seconds 60` | **PASS (QEMU TCG)** | `drm-session-court-1798344347`: 2 recoveries, 5 verified frames (A observed 1, restored A 2, B 2), oracle exact 640×480 XRGB8888, boundaries idle/submit, second-client disconnect during paused recovery, FD growth 0/max 15, RSS 4,764→6,404 KiB; label synthetic guest VKMS writeback, not physical GPU/R2/R3 |
| `./lab/run shell -- sh /pikes/lab/lua_audit.sh` | **PASS** | `shell-1798344317`: real Lua 5.5.1 loads unmodified pinned config (9 files/9,383 B/hash `882acb64fc679115`); discovery `load_status=ok records=618` 2 `io.popen` probes denied; trusted `trusted_load_status=ok trusted_records=624` 4 bounded probes executed (0 denied); 252 bind calls; static 30 hl names/39 tokens, os.execute=3/io.popen=3/os.remove=2/io.open=23; 36 read io.open, 0 write; os.execute/os.remove 0 attempts at load |
| `./lab/run budget` | **PASS** | `budget-1798345219`: authority **27,725/28,500** SLOC (37 files), `session/mod.rs` 5,244 SLOC / **6,502 raw /6,600**, `control.rs` 2,537/2,650, `control_presentation.rs` 453/475, `control_plane.rs` 1,895/1,980, `control_cli.rs` 790/820; renderer **1,637/1,800**; adapter Rust **1,597/1,600** (bin 789 + protocol 808), shim **715/800**; deployment **30,959/32,000** SLOC; deps 64/70/125; ready RSS 4,692/6,144 KiB; authority stripped 2,942,776 B, adapter 602,744 B, deployment stripped 3,545,520/4,194,304 B; idle budget PASS; interference 621 ok/0 err, frame p50/p99 141.3/277.2→182.0/242.4 µs (allowed 51,385.9 µs), input p99 36.6→72.8 µs; perf PASS |
| `./lab/run footprint` | **PASS** | `footprint-1798345230`: authority 28,621,504 B unstripped / 2,942,776 B stripped; adapter 1,987,592 / 602,744 B; baseline RSS 4,808/6,144 KiB; hook strings ABSENT; `budget_verdict=yes` |
| `./lab/run perf-court` | **PASS** | `perf-court-1798345246`: 5 patterns × 5 paired trials; worst pooled/worst-trial frame p50 delta 206.6/211.6 µs (limit 1,000 µs), p99 delta 429.6/449.7 µs (2,000 µs), frame p99 pooled/worst 544.6/561.6 µs (5,000 µs), input p99 536.9/674.1 µs (2,000 µs), control p99 668.7/708.9 µs (2,000 µs), 0 errors, min 2,839.0 frames/s and 25,463.5 control req/s |
| `./lab/run bench` | **PASS** | `bench-1798345345`: **16/16** release tests (earlier passes `bench-1798344459/4472/4477`); configured 1024-binding lookup mean 68.5 ns/median 40/p99 70 ns; idle/arena/allocation PASS; key workload lines below |
| full 100,000-recovery suites | **NOT RUN** | recovery/epoch/fencing/worker-IPC state machines unchanged by D90/D91; authority WM/binding/focus policy changed materially, covered by `faults` 101×2, bounded integrated smoke 1000/1000, all courts incl. worker kills/recovery and `drm-session-court` guest; full campaign remains a separate gate |
| `compat-court --mode guest` reference probe (temporary local script edit, reverted) | **RAN (reference probe only)** | `compat-court-1798344589`: real Hyprland 0.57.2 in QEMU TCG guest; see finding 4 below; no committed compat_court change |

### Finding matrices

1. **Binding table replacement/defaults (D90):**
   - Without config: `bindings_installed=0`, `bindings_mode=default`,
     `bindings_defaults_active=1`; default `Alt+2`/`Alt+1` consumed and switch
     workspaces (`tests/compat_lua_adapter.rs`, default suite; `tests/wm.rs`).
   - With validated configured table: status `bindings_mode=configured`,
     `bindings_defaults_active=0`; ack `ok install ... defaults=0`; journal
     `binding_table`; unbound former default chord `Alt+2` is not consumed and
     reaches the focused deterministic client (default suite) or real foot
     (`lua-adapter-court-1798345184`: `unbound_default_chord=pass_through_to_focused_client`,
     `binding_table_replacement=defaults_disabled_configured_only`); configured
     native chords execute directly in Rust; duplicate/rejected install keeps
     generation/records and defaults stay disabled; second valid install
     atomically replaces whole table (old chords pass through); malformed Lua,
     infinite loop timeout, oversized config, rejected reload and adapter loss
     retain last-known-good configured table (`malformed_lua_last_known_good=yes`,
     `hostile_infinite_loop=timeout_bounded,last_known_good_retained`,
     `hostile_oversized=refused,last_known_good_retained`, restored gen 5);
     authority/adapter protocol requires `hello 2` and `defaults=`; no clear/
     removal protocol exists (defaults only before first configured install).
2. **Atomic follow move semantics (D90):**
   - Pure reducer `move_to_workspace_follow_is_one_atomic_visible_transition`
     (single `CommandOutcome::Changed`, target focus/visibility, no-follow
     source fallback, follow into fullscreen workspace respects invariant).
   - Control plane
     `control_plane_follow_move_and_fullscreen_focus_invariant`: validate
     predicts `current_workspace_before=1/after=2`, `focus_after=B`, layout
     generation +1; apply `scene_generation=before+1` and exactly one output
     frame (`hdr.seq=before+1`); rollback restores workspace/focus/pixels;
     follow=false keeps active workspace and focus falls back to A; worker kill/
     restore after follow preserves workspace 2/focus B/pixels and layout
     generation; locked follow move (`follow:true`) rejected (`locked`) in the
     policy lock test (`control_plane_policy_rejections_events_bounds_and_lock`).
   - Saturation/backpressure `wm_follow_move_under_saturation_is_atomic_and_converges`:
     paused worker + 64 in-flight entries -> follow shortcut deferred
     (`wm_tx_pending=1`, workspace/focus/scene/output unchanged), resume drains
     queued scenes then sends pending target once; final `hdr.seq=before+64+1`,
     all observed frames are `ws1` or `ws2` (no mixed frame), final ws2 B-only
     focused with one configure/geometry.
   - Real terminals `wm-court-1798344256` moves foot window to ws2 with follow,
     verifies active workspace/focus/pixels/typing; Lua court verifies
     `move_workspace`/`move_workspace_follow` tokens and native follow behavior;
     CLI `--follow/--no-follow` default no-follow; control JSON absent follow
     defaults false for backward compatibility.
3. **Trusted `io.popen` vs discovery (D90):**
   - Trusted adapter mode: exact command output, 65,536-byte cap enforced,
     hung `sleep` subprocess killed within bounded timeout, write-mode popen
     denied, `os.execute`/write `io.open`/`os.remove` denied, authority remains
     responsive and is never a subprocess parent, no replay after worker
     restart (`lua-adapter-court-1798345184`:
     `trusted_popen=exact_output:EXACT_OUTPUT,output_cap_bytes:65536,hung_subprocess:killed_bounded,side_effects_replayed_on_worker_restart:no`,
     `load_side_effects_denied=os.execute,write_io.open,write_io.popen`).
   - Discovery/audit mode: `io.popen` returns nil without executing
     (`discovery_popen=denied_without_execution`; audit summary
     `host_io_popen=2`, denied 2).
   - Unmodified pinned Omarchy config loads in both modes; trusted executes 4
     bounded hardware probes vs discovery denying 2 (`shell-1798344317`).
   - Shim/adapter lifecycle: Lua in own process group, group KILL on timeout/
     failure/exit, adapter config timeout and atomic last-known-good retained;
     no authority dependency.
4. **Fullscreen/focus visibility invariant (D91):**
   - Pure reducer `fullscreen_focus_invariant_blocks_obscured_targets`:
     covered targets skipped/rejected; mapping behind fullscreen keeps visible
     focus; fullscreen on background target recounts focus; exit fullscreen
     restores focusability.
   - Real Wayland SHM integration
     `wm_fullscreen_focus_invariant_blocks_obscured_input_and_survives_recovery`
     in `tests/wm.rs` (15 passed): fullscreen A covers B; native
     focus/prev/next/directional/swap/workspace and mapping C behind A keep A
     focused; exact output pixels remain A fullscreen; typed key reaches only
     A and not obscured B/C; worker kill/restore preserves connections/focus/
     pixels and post-recovery typing still reaches A only; exiting fullscreen
     makes B focusable and typing reaches B.
   - Control API path: validate `focus.window` on obscured B -> `no_change`,
     apply error `no_change`; `focus.direction` obscured-only -> `no_target`;
     layout generation/output unchanged; unfullscreen refocus succeeds.
   - Hyprland reference (guest probe `compat-court-1798344589`, QEMU TCG,
     Hyprland 0.57.2, two real foot clients): with foot2 fullscreen, clients JSON
     reported foot1 `visible=false acceptsInput=false` and foot2 `fullscreen=2`;
     explicit `hl.dsp.focus({ window = "class:compat-foot" })` returned ok,
     foot1 became visible/acceptsInput/active and foot2 was automatically
     unfullscreened (`fullscreen=0`) back to tiled rects
     `[21,21,133x198]`/`[166,21,133x198]`. Pikes matches the no-input-to-
     invisible rule but chooses conservative reject/no-op instead of implicit
     unfullscreen; this is a documented policy difference, not Hyprland parity.

### Fresh release bench highlights (`bench-1798345345`, software headless)

- `workload2_multi_client_pipelined`: mono 62,271 fps / split_arena 77,446 fps
  (1.24×), p99 145.7/117.6 µs, parity all 1.
- `workload3_high_frequency_animation`: mono 49,099 fps / split_arena 73,941 fps
  (1.51×), p99 85.9/81.7 µs, 0 rejects, parity all 1.
- `workload9_wm_two_window_single_updater`: mono 32,456 fps / split_arena
  57,925 fps (1.78×), overhead 5.6%, parity all 1.
- `workload11_wm_focus_swap_workspace_transactions`: mono 42,673 fps /
  split_arena 53,359 fps (1.25×), overhead −0.6%, WM transaction p99
  117.5/119.9 µs, 0 rejects, parity all 1.
- `workload13_wm_hidden_workspace_animation`: mono 63,923 fps / split_arena
  59,200 fps (0.93×), overhead −9.1%, 0 rejects, parity all 1.
- `idle_cpu_budget`: PASS (0 ns/0 context switches).

### Honest gaps / remaining unverified

- Full 100,000-recovery suites are **NOT RUN** because recovery/epoch/fencing/
  worker-IPC state machines were not changed; bounded integrated smoke
  (1000/1000), `faults` 101/101 both transports, worker-kill recovery in WM/
  control/Lua/omarchy/lock courts, and short QEMU TCG `drm-session-court` were
  run instead.
- Focus visibility policy is minimal-WM deterministic reject/no-op; the
  Hyprland 0.57.2 guest probe (single observation, temporary script, not
  committed) shows Hyprland unfullscreens on explicit hidden focus. No full
  Hyprland parity, full Omarchy shell/IPC, Xwayland, portals, IME, physical
  GPU/DRM/KMS, login/seat, or model integration is claimed.
- Trusted config `io.popen` is read-only and bounded; `os.execute`, write-mode
  `io.popen`/`io.open` and `os.remove` remain denied; no binding-table clear/
  removal operation exists (last-known-good retained on failure/adapter loss).
- Bench note: two early `workload3` attempts on a loaded host failed with
  transient in-flight rejects (27/49) while the split worker lagged; three
  consecutive fresh bench runs passed 16/16 (`bench-1798344459/472/477`) and
  after the final adapter-only tweak `bench-1798345345` passed 16/16 (quoted
  above); no non-WM commit-path source change was made.
- All numbers above are quoted only from fresh `lab/artifacts/`; high-rate
  benches are regression measurements, not hardware/real-time guarantees.

## Record: cached authoritative layout, clone-free content commits and validated startup output geometry (D92–D93, working tree after `46797ec`)

### Commands and results (fresh bounded lab artifacts only)

- `./lab/run doctor` PASS (`doctor-1798346109`, 4 GiB/2 CPU/256 PID,
  network=none, image digest/locks pinned, uid/gid 1000).
- `./lab/run fmt-fix` / `./lab/run fmt` / `./lab/run clippy` PASS
  (`fmt-fix-1798346647`, `fmt-1798346655`, `clippy-1798346657`); feature check
  `./lab/run shell -- cargo clippy --locked --offline --features
  accelerated-gl,lock-fixture,lab-hooks --all-targets ... -- -D warnings` PASS
  (`shell-1798346664`).
- `./lab/run test` PASS: **314 passed, 0 failed, 32 ignored**
  (`test-1798347010`, 30 s container). One earlier run `test-1798346967`
  transiently failed the non-optimization interference test under host load
  (concurrent debug frame p99 303,642 µs vs 76,140 µs allowed); immediate fresh
  rerun passed all 314. New tests: cached-layout oracle/mixed-sequence/clone
  (`src/core/wm.rs`), `wm_content_commits_do_not_recompute_layout_or_sync_configures`,
  `wm_variable_output_geometry_tiling_float_fullscreen_and_recovery`,
  `output_geometry_validation_resize_plan_and_layer_scaling_are_bounded`,
  `output_size_cli_rejects_invalid_and_oversize_geometry_explicitly`,
  `workload15_wm_large_workspace_content_and_layout` (added to benchmark).
- `./lab/run faults` PASS **101/101 copy and 101/101 arena**
  (`faults-1798346675`, both transports).
- Courts PASS: `app-court` 2/2 (`app-court-1798346683`), `wm-court` 2/2
  (`wm-court-1798346685`), `layer-court` 2/2 (`layer-court-1798346686`),
  `lock-court` 4/4 (`lock-court-1798346687`), `fallback-court` 7/7
  (`fallback-court-1798346696`), `omarchy-court` 1/1
  (`omarchy-court-1798346716`), `session-fallback-court` 13/13
  (`session-fallback-court-1798346718`, labeled POSIX sh contract),
  `control-plane-court` 4/4 (`control-plane-court-1798346727`),
  `lua-adapter-court` 1/1 (`lua-adapter-court-1798346728`; 102 records
  44 native/58 aliases, 150 skips, authority RSS max 9,584 KiB), `native-commands-court`
  1/1 (`native-commands-court-1798346733`).
- `./lab/run budget` PASS (`budget-1798346737`, `budget_verdict=PASS`): trusted
  source **27,960/28,500 SLOC** (37 files, 540 headroom; `session/mod.rs` raw
  **6,365/6,600**; control focused budgets 2,537/2,650, 453/475, 1,895/1,980,
  790/820); renderer **1,605/1,800**; adapter Rust **1,597/1,600**; shim
  **715/800**; deployment **31,162/32,000** (authority 27,960 + renderer 1,605
  + adapter 1,597); deps 64 normal/70 all/125 lock; idle CPU **0 ns/0 ctx**;
  ready RSS **4,556 KiB**; arena steady-state `minflt=0`, allocations 5,200,
  retiring 0, snapshot bytes exact.
- `./lab/run footprint` PASS (`footprint-1798346777`): authority unstripped
  **28,742,832 B** / stripped **2,952,832 B**, adapter 1,987,592/602,744 B,
  combined deployment stripped **3,555,576 B** (≤4,194,304), hook strings
  absent, 4 dynamic libs, baseline RSS 4,520 KiB.
- `./lab/run perf-court` PASS (`perf-court-1798346839`; also inside
  `budget-1798346737`): 25 paired trials over 5 patterns; worst pooled frame p50
  delta 216.4 µs / worst-trial 222.8 µs; worst pooled frame p99 delta 477.5 µs
  / worst-trial 502.2 µs; pooled frame p99 701.3 µs; input p99 pooled 543.1 µs;
  control p99 pooled 704.0 µs / worst-trial 768.2 µs; 0 errors; min 2,624.8
  frames/s and 23,788.9 control req/s.
- `./lab/run bench` PASS **17/17** fresh (`bench-1798346830`, release software
  headless, 4.64 s test): workload15 content aggregate mono total 22.80±1.46 /
  authority+worker 16.17±0.62 µs/frame, split 25.89±0.53 / 18.21±0.57; layout
  mono 29.28±0.14 / 17.62±0.06, split 31.73±0.47 / 19.97±0.49; 0 content
  layout recomputations, 8,670 cache reuses/3 content trials, 18 recomputations
  and 9,216 reuses/36 configures over 3 layout trials; all parity flags 1,
  idle budget PASS, arena steady-state `minflt=0`/5,200 allocations/0 retiring.
  One earlier fresh run `bench-1798346814` failed only the arena steady-state
  minor-fault assertion (`minflt=1` vs budget 0) under host load; immediate
  rerun passed. Full bench single-window arena control: 41.27 µs/frame
  (`mono` 34.03) in that run; paired baseline vs optimized dedicated runs
  `shell-1798346794/6796`, `6802/6803`, `6805/6806` measured arena
  39.61/40.53, 39.47/40.83, 43.13/44.36 µs/frame (baseline/optimized) —
  preserved within run-to-run noise, no improvement claimed.
- `./lab/run faults-extended --suite integrated --shard 0 --shards 100` PASS
  **1,000/1,000** (`faults-extended-1798346849`, release, all seven integrated
  courts PASS, remaining 0, forbidden_frames 0).
- `./lab/run drm-session-court --count 2` PASS (`drm-session-court-1798346866`,
  **synthetic QEMU TCG guest VKMS/virtio-gpu writeback oracle, not physical
  GPU**; real client/authority/worker, kill_to_restored 178–180 ms,
  b_commit_to_verified 86–88 ms, recovery boundaries idle+submit, stale/
  duplicate rejected, second-client disconnect during recovery and focus
  restored; oracle 640×480 guest scanout, authority worker invoked with
  default `--output-size 320x240`).

### D92 before/after all-process measurement and ablation

- **Same-source baseline comparison:** copied HEAD `46797ec` source into a
  temporary untracked baseline (removed before commit) and compiled the same
  current `tests/bench.rs`/`common` workload15 against it; release runs serial,
  3 trials × 320 frames per phase, 10 clients/10 windows/10 workspaces/8
  visible, external real-Lua adapter attached with 7 configured bindings.
  Baseline artifact `shell-1798346552`; optimized `shell-1798346598`.
  - Content-only visible commits: monolithic total client+authority+worker+
    adapter CPU 24.48±1.82 → 21.14±1.44 µs/frame (−13.6%); authority+worker
    19.00±1.76 → 14.35±1.37 (−24.5%); p50 latency 563.7±37.6 → 415.4±44.8 µs
    (−26.3%). Split arena: total 30.89±1.10 → 27.42±1.46 (−11.2%);
    authority+worker 22.98±0.70 → 19.22±1.29 (−16.4%); p50 495.6±20.3 →
    384.9±50.9; p99 666.0±55.7 → 504.6±62.8. Optimized content runs show
    `wm_layout_recomputes=0`, cache reuses 8,670, configures 0.
  - Layout phase (320 commits + 20 transactions): monolithic total
    34.21±0.36 → 31.55±2.48 (−7.8%), authority+worker 22.09±0.16 →
    18.73±1.13 (−15.2%), WM transaction p50 233.3/215.3/212.2 →
    158.4/153.4/153.3 µs; split arena total 34.95±0.43 → 31.78±0.28 (−9.1%),
    authority+worker 22.78±0.27 → 19.95±0.26 (−12.4%), transaction p50
    111.8/114.2/116.1 → 80.7/82.8/86.3 µs. Optimized 3-trial sums: 18 layout
    recomputations, 9,216 cache reuses, 36 configures (6/3,072/12 per trial).
  - **Ablation:** clone-free content path is isolated by the content phase (no
    layout intent, 0 configures/recomputes, only scene/callback/release work);
    layout phase adds WM intent changes + cache invalidation + configure sync;
    monolithic vs split arena isolates worker/IPC; attached idle adapter CPU
    delta was 0 ns in quoted release runs, so all-process figures include its
    presence but no active-adapter claim. No GPU/AVX2/Rayon changes were made
    or claimed; no further allocation pooling was retained without a measured
    win.

### Geometry/resize status and gaps

- Startup variable geometry is implemented and tested at 640×480 and 500×300:
  output header/slots, software/GL/in-process composers, input bounds, lock
  surfaces, layer/exclusive-zone/usable-area scaling, WM tiling/float/fullscreen,
  configures, exact scalar pixel oracles and worker-kill recovery; invalid and
  over-budget sizes are rejected explicitly at CLI parse (no output created).
- Pure `OutputResizePlan` planning is tested (`from`, `to`, `changed`,
  `frame_bytes`, `output_file_bytes`). **Runtime transactional `output.resize`
  is not implemented/not advertised** (control plane v3 remains eight actions);
  generation-bound live output/worker geometry cutover, lock-secure resize and
  rollback remain OPEN (D93).
- Full 100,000-recovery suites are **NOT RUN** (recovery/epoch/fencing/worker-IPC
  state machines were not materially changed; only WM layout cache/commit path
  and startup output geometry plumbing changed); bounded integrated 1,000 smoke
  and TCG `drm-session-court --count 2` were run instead. All numbers are
  fresh `lab/artifacts/` release-lab regression measurements, not hardware,
  real-time, physical GPU/DRM/KMS or Hyprland performance-parity claims.

## Record: usable-area focus geometry, io.popen completion status and fullscreen takeover against pinned Omarchy (D94–D96, working tree after `3240211`)

Date 2026-12-27. All commands ran only through `./lab/run ...` inside the
bounded offline/unprivileged Docker lab (no host cargo/tests/installs, no
Python); fresh artifacts are under `lab/artifacts/`.

### Changes and validation summary

- **D94 usable-area geometry/focus presentability:** `map_window_in(surface,
  output, area)` is the real map path (locked and unlocked commit paths); it
  validates focus against the same `(output, usable_area)` pair consumed by
  cached layout, scene/input/configures, floating/fullscreen policies,
  directional focus/swap, lock restore (`focus_surface_in`) and lock-path layer
  changes (`wm_enforce_focus_geometry`). Presentable means non-empty,
  non-negative and contained in output; empty/negative/off-output rects are
  obscured and never focusable. **Zero usable area regression:** real
  layer-shell overlay panels reserving all usable height (top `0x24`/zone 240)
  and all usable width (left `24x0`/zone 320) in
  `tests/wm.rs::wm_panel_exhausted_usable_area_blocks_map_focus_and_recovers`:
  a newly mapped window is tracked zero-size/not visible, not configured, gets
  no input and is not focused (`synthetic-key no-focus`); fullscreen still
  covers the full output below the overlay panel (exact pixel oracle), toggling
  fullscreen off returns to zero-size hidden, unmapping the panel restores
  visible/focused/configured/input/pixels, and worker recovery preserves the
  state. Unit coverage in `src/core/wm.rs`
  `usable_area_geometry_controls_map_and_focus_presentability`; no panic or
  underflow observed.
- **D95 `io.popen` real completion status:** trusted read-mode `io.popen` no
  longer masks status through a `head`-tail pipeline. The shim runs the
  command under `timeout --foreground -s TERM -k 0.2 <ms> sh -c <cmd>` with a
  private temp status directory under adapter-provided `PIKES_LUA_WORK_DIR`, a
  status file written inside the subshell, output truncated to the cap with
  the remainder drained to `/dev/null`, shell status `128<rc<193` re-raised as
  signal `rc-128`, and exit status preserved for Lua 5.5.1 `handle:close()`.
  `tests/lua_adapter_court.rs` matrix (8 trusted popens + 1 denied) verified:
  exact output, exit 0 (`true,"exit",0`), exit 7 (`nil,"exit",7`), signal 15
  (`nil,"signal",15`), 65,536-byte cap with status 0, hung `sleep 41` bounded
  timeout status, load side-effect non-replay on worker restart, and write-mode
  denial. Adapter log `mode=trusted io_popen=8 io_popen_denied=1`; summary
  `trusted_popen=exact_output:EXACT_OUTPUT,output_cap_bytes:65536,
  exit_status:0/7,signal_status:nil:signal:15,hung_subprocess:killed_bounded_
  timeout_status,side_effects_replayed_on_worker_restart:no`. Discovery mode
  still denies without execution.
- **D96 fullscreen takeover reference and policy:** `lab/compat_court.sh` was
  extended to stage pinned `/usr/share/omarchy/config/hypr` read-only and run
  the real-foot A/B/C fullscreen/focus probe twice (`./lab/run compat-court`,
  artifact `compat-court-1798353205`, PASS, 57 s, peak RSS 1,766,645,760 B,
  QEMU TCG guest, result lines in `guest/receipt.txt`). Pinned Hyprland 0.57.2
  loading the unmodified pinned Omarchy config (`omarchy_config_ready=1`,
  `omarchy_config_errors=` empty, `misc:on_focus_under_fullscreen = int: 1 set:
  true`) observed: fullscreen B; explicit focus A -> A `fullscreen=2` at
  `0,0 320x240` focusHistoryID 0/active, B `fullscreen=0` tiled
  `167,12 141x216`; refocus/refullscreen B works; mapping C behind fullscreen
  B -> C `fullscreen=2` focused at `0,0`, A/B tiled `141x101`; focusing A
  makes A `fullscreen=2` and C `fullscreen=0` tiled. Default minimal Hyprland
  config reports `misc:on_focus_under_fullscreen = int: 2 set: false` and only
  unfullscreens B on explicit focus without transferring fullscreen (A/B tiled
  `133x198`), and mapping C unfullscreens B/focuses C. **Pikes implements the
  pinned-Omarchy option-1 takeover** in the atomic `WmCommand` reducer
  (`reveal_plan_in`/`take_over_focus_in`/`can_take_over_focus_in`): explicit
  focus/window/cycle/directional focus on a presentable obscured target clears
  covering fullscreen window(s), transfers fullscreen to the target and makes
  focus one layout-generation/scene/configure transaction with rollback and
  worker-recovery preservation; API obscured `focus.window` validates
  `predicted_layout_generation = current+1` and applies; `focus.direction`
  without a geometric candidate remains `no_target`; swap never focuses an
  obscured window; zero/off-output targets remain unfocusable. Pikes retains
  D91's map-behind-fullscreen no-steal rule, which differs from pinned
  Hyprland+Omarchy (it focuses newly opened C and transfers fullscreen) — an
  explicit documented difference, not parity. Evidence:
  `tests/wm.rs::wm_fullscreen_focus_takeover_transfers_fullscreen_and_survives_recovery`,
  `src/core/wm.rs::fullscreen_focus_takeover_transfers_fullscreen_atomically_and_preserves_invariant`,
  `tests/control_plane.rs::control_plane_follow_move_and_fullscreen_focus_invariant`.

### Fresh commands and artifacts (bounded lab)

- `./lab/run doctor` PASS `doctor-1798352473` (4 GiB/2 CPU/256 PID, no
  privileges, network none).
- `./lab/run fmt-fix` PASS `fmt-fix-1798353283`; `./lab/run fmt` PASS
  `fmt-1798353340`; `./lab/run clippy` PASS `clippy-1798353340`; feature clippy
  `cargo clippy --locked --offline --features accelerated-gl,lock-fixture,lab-hooks
  --all-targets -- -D warnings` PASS `shell-1798353347`.
- `./lab/run test` PASS **316 passed, 0 failed, 32 ignored** (`test-1798353284`;
  36 binaries ok; `tests/wm.rs` 20, `tests/control_plane.rs` 11,
  `tests/compat_lua_adapter.rs` 14).
- `./lab/run faults` PASS **101/101 copy + 101/101 arena**
  (`faults-1798353381`).
- Courts PASS: `app-court-1798353386` 2/2; `wm-court-1798353387` 2/2;
  `layer-court-1798353387` 2/2; `lock-court-1798353391` 4/4;
  `fallback-court-1798353393` 7/7; `omarchy-court-1798353414` 1/1;
  `session-fallback-court-1798353419` 13/13 contract; `control-plane-court-1798353428`
  4/4 (includes D96 takeover validate/apply/rollback/pixels/typing/recovery);
  `native-commands-court-1798353429` 1/1.
- `./lab/run lua-adapter-court` PASS 1/1 `lua-adapter-court-1798353357`:
  config 9 files/9,383 B/hash `882acb64fc679115`; 102 records = 44 native/58
  aliases/150 explicit skips; authority FD 12→19; authority RSS
  7,528–9,808 KiB; adapter2 RSS 3,200 KiB/5 FDs; duration 4,683 ms; idle
  worker kill epoch 1→2 detect 0/recover 2,362 µs; active epoch 2→4 detect
  2,531/recover 27,026 µs; native focus control 101 µs; alias drop 4,190 µs;
  trusted popen matrix 8/denied 1; discovery popen denied.
- `./lab/run shell -- sh /pikes/lab/lua_audit.sh` PASS `shell-1798353369`:
  discovery `load_status=ok records=618`, 2 load-time popen denied without
  execution; trusted `trusted_load_status=ok records=624`, 4 hardware probes
  executed/0 denied; 252 bind calls; static 30 `hl.*` names/39 tokens;
  `os.execute=3`, `io.popen=3`, `os.remove=2`, `io.open=23`; 36 read `io.open`,
  0 write; modules including workspace modes/layouts/toggles.
- `./lab/run budget` PASS `budget-1798353436` (`budget_verdict=PASS`):
  authority **28,120/28,500 SLOC** (37 files, 380 headroom); top
  `session/mod.rs` 5,118 SLOC / raw **6,368/6,600**, `core/control.rs`
  2,537/2,650, `control_presentation.rs` 453/475, `session/control_plane.rs`
  1,895/1,980, `control_cli.rs` 790/820, `core/wm.rs` 1,235; renderer
  1,605/1,800; adapter Rust **1,598/1,600** (bin 790 + protocol 808; ceiling
  unchanged), shim 730/800; deployment SLOC 31,323/32,000; authority binary
  unstripped 28,754,656 / stripped **2,953,256 B**, adapter 1,988,688 /
  **603,768 B**, combined stripped **3,557,024/4,194,304 B**; deps 64 normal/
  70 all/125 lock; ready RSS **4,520 KiB**, idle CPU 0 ns/0 ctx switches;
  arena `minflt=0`, allocations 5,200, retiring 0, snapshot bytes 384,000,000;
  interference 616 ok/0 err, frame p50/p99 119.0/258.4 → 180.9/278.6 µs
  (allowed p99 51,291.9 µs), input p99 24.6→57.4 µs (limit 250,000 µs);
  embedded perf court PASS. No ceiling was raised for this change; the +1
  adapter Rust SLOC (1,597→1,598) is the `PIKES_LUA_WORK_DIR` env pass-through
  and fits the unchanged 1,600 ceiling.
- `./lab/run footprint` PASS `footprint-1798353478`: authority baseline RSS
  4,504 KiB; diagnose 1,815 B; binary numbers above; `budget_verdict=yes`.
- `./lab/run perf-court` PASS `perf-court-1798353479`: 25 paired trials over 5
  patterns; worst pooled frame p50 delta 207,906 ns / worst-trial 218,567 ns
  (`many_connections`); worst pooled frame p99 delta 423,980 ns / worst-trial
  450,971 ns; pooled frame p99 577,246 ns; input p99 pooled 441,944 ns;
  control p99 pooled 634,703 ns / worst-trial 658,096 ns; 0 errors; min
  2,866.94 frames/s and 26,687.70 control req/s. Pre-existing non-gating
  `split_cpu_budget_5pct=FAIL` (overhead 20.2%) remains diagnostic only.
- `./lab/run bench` PASS **17/17** `bench-1798353480`: workload15 content
  aggregate mono total 19.62±0.74 / authority+worker 13.42±0.72 µs/frame,
  p50 391.8±22.7; split 26.38±1.35 / 18.72±1.21, p50 348.1±4.9; 0 layout
  recomputes, 8,670 cache reuses, 0 configures. Layout mono total 30.18±0.74 /
  authority+worker 18.49±0.66, p50 407.0±4.3; split 31.55±0.22 / 19.60±0.12,
  p50 350.7±5.3; 18 recomputes/9,234 reuses/36 configures; all parity flags 1;
  idle CPU budget PASS; arena steady-state allocation PASS.
- `./lab/run faults-extended --suite integrated --shard 0 --shards 100` PASS
  **1,000/1,000** `faults-extended-1798353496` (release, all seven integrated
  courts PASS, remaining 0, `forbidden_frames_total=0`, wall_ms 4,584).
- `./lab/run drm-session-court --count 2` PASS `drm-session-court-1798353513`:
  **synthetic QEMU TCG guest VKMS/virtio-gpu writeback oracle, not physical
  GPU**; seed 20261225 count 2; exact 640×480 scanout; kill_to_restored
  218–221 ms; B commit to verified 86–89 ms; authority detect 0–21,234 µs;
  recover 107,670–109,806 µs; boundaries idle+submit; stale/duplicate rejected;
  second client disconnect during recovery with focus restored; worker evidence
  starts 4/preps 9/retires 9/acks 9; final active connections 1; no DRM FDs in
  authority (`coordinator_drm_fds=none`).

### Gaps / honest non-claims

- Full 100,000-recovery suites are **NOT RUN**: recovery/epoch/fencing/worker-
  IPC state machines were not materially changed; this change altered WM
  focus/usable-area geometry, the adapter popen wrapper and fullscreen focus
  policy. Fresh bounded coverage: default suite, faults 101×2, all courts,
  integrated 1,000 smoke, and TCG guest count 2.
- The D96 reference run proves pinned Hyprland 0.57.2 with the unmodified
  pinned Omarchy config loaded (`omarchy_config_ready=1`, no config errors,
  option `misc:on_focus_under_fullscreen=1`) in the limited guest A/B/C probe
  only. It is not full Omarchy shell/Quickshell/autostart/IPC/`hyprctl`/
  Xwayland runtime, not a physical GPU/seat/login test, and not a Hyprland
  parity claim; the compat gate remains FAIL honestly. Pikes map-behind-
  fullscreen no-steal intentionally differs from pinned Hyprland+Omarchy.
- No physical GPU/DRM/KMS/seat/login, no LLM/model inference or network, no
  full Omarchy shell/Quickshell integration, no Xwayland, and no runtime
  `output.resize` (D93) are claimed; `split_cpu_budget_5pct` is a pre-existing
  non-gating diagnostic.

## Record: replaceable nested 1280×720 parent-Wayland presenter backend and guest input/recovery court (D97–D98, working tree on `de84a06`)

**Scope:** nested presentation worker backend (`nested-presenter` feature,
parent Wayland xdg_toplevel via `wayland-client` + wl_shm, fixed 1280×720),
parent wl_seat input bridge into the existing trusted `input.sock` protocol,
inner-session preservation vs outer-window recreation, inner lock non-claims,
and a bounded QEMU TCG guest court. No host device/display/input/Docker socket,
no network in execution containers, no Python.

### Fresh bounded commands and results

- `./lab/run doctor` PASS `doctor-1798356515` (Docker/cgroup 4 GiB, zero swap,
  2 CPUs, 256 PIDs, pinned image/Rust/Lua/foot/waybar/QEMU, no KVM, no host
  display/network/home/env leakage).
- `./lab/run fmt` PASS `fmt-1798356515`; `./lab/run clippy` PASS
  `clippy-1798356516`; feature clippy
  `cargo clippy --all-targets --features nested-court,lab-hooks -- -D warnings`
  and `--features nested-presenter` PASS `shell-1798356526`.
- `./lab/run test` PASS **324 passed / 0 failed / 32 ignored**
  `test-1798356527` (was 316+32; +8 default tests: nested presenter
  label/code/fallback, CLI feature/fixed-geometry validation, worker
  `FramePresenter` sink/idle-pump hook, architecture/boundary budgets,
  guest-court command gating, nested fault-spec parser).
- `./lab/run faults` PASS **101/101 copy + 101/101 arena**
  `faults-1798356581` (seed `0x50696b6573210001`, all seven fault kinds).
- Courts (all PASS): `app-court` 2/2 `app-court-1798356583` (real unmodified
  foot), `wm-court` 2/2 `wm-court-1798356583`, `layer-court` 2/2
  `layer-court-1798356584`, `lock-court` 4/4 `lock-court-1798356591`,
  `fallback-court` 7/7 `fallback-court-1798356596`, `omarchy-court` 1/1
  `omarchy-court-1798356617`, `session-fallback-court` 13/13
  `session-fallback-court-1798356619`, `control-plane-court` 4/4
  `control-plane-court-1798356631`, `lua-adapter-court` 1/1
  `lua-adapter-court-1798356632`, `native-commands-court` 1/1
  `native-commands-court-1798356637`.
- `./lab/run nested-court --seed 20261226` PASS
  `nested-court-1798357052` (primary fresh artifact; QEMU TCG guest_wall=135s,
  qemu_exit=0, coordinator_exit=0, serial_bytes=8981) and repeat default seed
  PASS `nested-court-1798356760` (guest_wall=133s). Pinned guest kernel
  `7.3.9-arch1-1`; binary `sha256=244c259b2f9b3b15cbd8f03d8696a4cc4ff4977f7e97aeae8e4a38f0d431f80e`;
  guest artifacts: 15 PNG screenshots, 37-line transcript, `authority.err`.
- `./lab/run budget` PASS `budget-1798356642`: authority **28,193/28,500 SLOC**
  (37 files, 307 headroom; top `session/mod.rs` 5,122 SLOC / raw
  **6,375/6,600**), renderer **1,656/1,800**, nested presenter **704/800**,
  adapter Rust **1,598/1,600** (bin 790 + protocol 808; unchanged ceiling),
  shim 730/800, deployment **32,151/33,000** (authority 28,193 + renderer
  1,656 + nested presenter 704 + adapter 1,598; D98 deliberate ceiling
  32,000→33,000 with 849 headroom), deps 64 normal/70 all/125 lock; authority
  ready RSS 4,660/6,144 KiB, idle CPU 0 ns/0 ctx; steady-state arena minflt=0,
  interference/perf court PASS.
- `./lab/run footprint` PASS `footprint-1798356677`: default release authority
  unstripped 28,780,768 / stripped **2,957,168 B**, adapter 1,988,688 /
  **603,768 B**, combined stripped **3,560,936/4,194,304 B**; baseline RSS
  4,548 KiB; hook strings absent, prod hook flags rejected. Feature-gated
  release binary measurement `shell-1798356907`: `--features nested-presenter`
  **30,083,448 B unstripped / 3,242,848 B stripped**, `readelf -d` NEEDED
  only `libgcc_s.so.1`, `libc.so.6`, `ld-linux-x86-64.so.2` (also confirmed
  `shell-1798357209`); nested-court debug
  binary (`nested-court,lab-hooks`) 49,176,680 / 10,082,248 B.
- `./lab/run perf-court` PASS `perf-court-1798356682` (release arena,
  software-headless, 5 patterns × 5 alternating paired trials, 100 frames +
  100 input samples/phase): worst pooled frame p50 delta 198.2 µs
  (`many_connections`), worst pooled frame p99 delta 409.8 µs, pooled frame
  p99 worst pattern 543.7 µs, pooled input p99 ceiling worst pattern 485.7 µs,
  control p99 pooled worst pattern 610.1 µs, 0 control errors, min 2,883.0
  frames/s and 26,605.5 control req/s; `budget=PASS`.
- `./lab/run bench` PASS **17/17** `bench-1798356683` (release software
  headless, all parity flags 1): workload15 large-workspace content compare
  320 frames, mono 69,426.4 fps / 19.25 total CPU µs/frame / p50 379.6 µs,
  split-arena 99,490.0 fps / 26.58 µs/frame / p50 336.9 µs; layout compare
  mono 49,911.0 fps / 29.88 µs/frame / p50 407.5 µs, split 65,198.4 fps /
  30.78 µs/frame / p50 342.5 µs; idle CPU budget PASS (`0 ns/0 ctx`).
- `./lab/run drm-session-court --count 2` PASS
  `drm-session-court-1798356693` (label: synthetic QEMU TCG VKMS/virtio-gpu
  writeback oracle, not physical GPU/R2/R3): kill_to_restored_verified
  189–194 ms, B commit to verified 82–97 ms, authority detect 0–21,540 µs,
  recover 106,576–110,831 µs; disconnect-during-paused-recovery and stale/
  duplicate checks PASS; coordinator holds no DRM fd.
- `./lab/run faults-extended --suite integrated --shard 0 --shards 100` PASS
  **1,000/1,000** `faults-extended-1798356707` (all seven integrated courts,
  remaining 0, `forbidden_frames_total=0`, wall_ms=4,703).
- `./lab/run compat-court --mode guest` PASS/RAN `compat-court-1798356708`
  (real pinned Hyprland 0.57.2 in guest, foot mapped, grim PNG 1280×240
  `grim_ihdr=00000140000000f0`; fallback supervisor env verification
  `fallback_env_forbidden_total=0`, `fallback_result_hyprland=ok`, real fallback
  Hyprland still works).

### Nested guest court (`nested-court-1798357052`, seed 20261226)

- Parent/guest: QEMU 11.1.4 TCG, 2 CPUs, 1024 MiB, no `/dev/kvm`, virtio-gpu
  1280×720, guest seatd `/run/seatd.sock`, pinned real Hyprland 0.57.2
  (`11cbc6c5…`) with llvmpipe, real guest uinput `pikes-vkbd`/`pikes-vmouse`
  (`/dev/input/event2/3`, dev 13:66/13:67, synthetic udev data for the
  disposable initramfs); `hyprctl devices` sees both; parent display
  `wayland-1`; no host devices.
- Outer window/display: authority started with `--presenter nested
  --output-size 1280x720 --wm --input-source --trusted-input-source <pikes>`;
  outer window `556cf1ed4280@1280x720:0,0`; `grim` PNG dimensions 1280×720;
  outer-vs-inner headless byte-exact compare `mismatches=0` after initial
  typing, after shortcuts, after unlock, and after every recovery
  (`after-abc.png`, `after-shortcuts.png`, `after-unlock.png`,
  `final.png`, etc.).
- Interactive inner session and input path: real unmodified `foot` A/B
  (PIDs 201/214, connection IDs 1/2) mapped, typed `abc` each through parent
  uinput/evdev→Hyprland wl_seat→nested worker→trusted input.sock→authority→foot
  (proof lines verified); deterministic seat-client (conn 3) pointer enter +
  button 272 click at parent target `(1066,360)` routed to inner tile
  `852,0,428,720`; `Alt+2` workspace 2, `Alt+1` back, `Alt+L` focus
  `3:7→1:2`, `Alt+F` float `(0,0,426,720)→(213,120,853,480)` exact expected,
  `Alt+Return` fullscreen `(0,0,1280,720)`, toggles restored; all via real
  parent keyboard/pointer events (no synthetic ctl input).
- Worker-kill preservation (six SIGKILLs across five scenarios: idle, active,
  recovering pause/kill, locked, Lua-active): every kill replaced worker PID/epoch (1→2→3→paused 4→
  final 5→locked 6→locked 7→Lua 8), authority-reported detect_us=0 and
  recover_us 443,212–1,734,751 µs, wall kill-to-restored-new-outer-window
  1,794–3,074 ms in QEMU TCG; old/new outer client address
  `556cf1ed4280` reused by parent but PID changed (198→235→247→258→268→278→308);
  accepted connection count, active connection IDs, foot PIDs and proof
  contents unchanged (no reconnect/replay); byte-exact inner scene restored;
  outer window showed restored pixels; continued typing `d`/`f`/`g`/`h` into
  the original terminals. Recovering pause marker exercised paused epoch 4;
  Lua-active kill preserved Lua foot PID 296, configured bindings
  (`mode=configured records=7`, 6 native/1 alias), adapter connection and
  original proofs; after recovery `Alt+H/L` configured native focus moved
  back and typing `h` appended to foot A.
- Inner lock: lock client PID 267, lock surface `4:8`, `lock_phase=locked`,
  outer window shows lock pixels; ordinary client proofs unchanged under
  lock; lock-surface key events 6 (keys routed only to lock); parent cursor
  moved `(1064,360)→(1096,383)` with parent input active (explicit proof inner
  lock does not secure parent desktop); worker killed while locked → lock
  stays locked, same lock PID alive, restored lock frame byte-exact, ordinary
  input still isolated; unlock restored ordinary scene and outer match.
- Interactive transcript/receipt: `lab/artifacts/nested-court-1798357052/guest-out/nested-session-transcript.txt`
  (37 lines) records `authority_nested_started`, terminal maps/typing,
  pointer/click, workspace/focus/float/fullscreen, outer matches, all six
  worker SIGKILL exchanges, lock isolation/non-parent-security, Lua launch/recovery,
  resource bounds and `interactive_session_complete steps=open_terminals,type,tile,focus,workspace,float,fullscreen,pointer_click,lua_binding,kill_renderer,continue screenshots=15`.
  PNGs: `after-abc.png`, `after-shortcuts.png`, `idle-recovered.png`,
  `idle-kill-recovered.png`, `active-recovered.png`,
  `active-kill-recovered.png`, `recovering-recovered.png`,
  `inner-locked.png`, `locked-recovered.png`, `locked-kill-recovered.png`,
  `after-unlock.png`, `lua-launched.png`, `lua-recovered.png`,
  `lua-active-kill-recovered.png`, `final.png`.
- Resource bounds in court: authority FD start 14 / max 30 / growth 16; RSS
  start 5,460 / max 17,644 / growth 12,184 KiB (bounded; includes lock client,
  adapter, Lua terminal and parent presentation buffers); `max_seconds=420`
  cap; guest serial 8,981 B under 6 MiB cap.

### Honest gaps / remaining unverified

- Nested parent is a synthetic guest Hyprland 0.57.2 + llvmpipe + virtio-gpu
  under QEMU TCG, with synthetic guest uinput input and guest-local seatd; it
  is **not** a physical GPU/DRM/KMS/scanout, physical keyboard/pointer/seat/
  logind session, or host desktop. No physical or host-device nested path was
  exercised.
- Inner session preservation does **not** preserve the outer parent window or
  its parent-client identity/PID; the parent compositor may reuse the window
  address string, and new outer window identity is verified only in this
  guest. No parent-side window rules/decoration/scaling/remembered position
  or parent window manager semantics are claimed.
- Inner lock is not parent-desktop security: parent focus/input/cursor remains
  active by design and was tested. No PAM/password UI, parent-level lock or
  host login integration is claimed.
- No runtime resize (fixed 1280×720 only), no clipboard/data-device/IME/
  Xwayland, no full Omarchy shell/Quickshell/IPC, no model/LLM inference; the
  guest court uses deterministic `pikes` seat/lock clients in addition to real
  unmodified `foot` terminals, and Lua adapter phase uses the bounded pinned
  real Lua adapter.
- Full 100,000-recovery suites are **NOT RUN** for this change: the authority/
  worker IPC protocol, epoch/fencing and recovery state machines were not
  materially changed (only the neutral presenter mode/CLI argument and the
  shared `FramePresenter` hook/idle poll); fresh bounded coverage includes
  default suite 324, faults 101×2, all courts, integrated 1,000 smoke, TCG
  guest DRM count 2, and two fresh nested guest runs (six kills each). No
  nested 100k-recovery trend is claimed; the guest court samples FD/RSS bounds
  only.

---

## D99–D102 nested reviewer P0/P1 closure: epoch-fenced input, redacted logs, intentional close/backpressure, scoped shortcut inhibition, fullscreen map takeover and three presentation evidence levels

- **Scope:** Completed in the bounded Docker/QEMU TCG lab on branch `main`
  (base HEAD `3a1284c`) with no host cargo/rustc/docker/qemu/tests/installs, no
  Python, no new crates (only the already-cached `wayland-protocols` feature
  set), no graphics framework, and no history rewrite. Changes cover reviewer
  findings 1–9: per-worker-epoch input token/fencing (D99), raw input log
  redaction + scoped shortcut inhibition + seat capability lifecycle (D100),
  intentional parent/escape close + bounded backpressure + three presentation
  evidence levels (D101), Omarchy option-1 fullscreen map takeover (D102), and
  fresh tests/docs/budgets. Source/tests/lab/docs only are committed; no
  `lab/.state` or `lab/artifacts`.
- **Fresh validation commands and artifacts (`lab/artifacts/`):**

| Command | Result | Evidence |
|---|---|---|
| `./lab/run doctor` | **PASS** | `doctor-1798380785` (QEMU 11.1.4 TCG/no /dev/kvm, pinned guest tools) |
| `./lab/run fmt-fix` + `./lab/run fmt` | **PASS** | `fmt-fix-1798380545`, `fmt-1798380547` |
| `./lab/run clippy` | **PASS** | `clippy-1798380548` |
| feature clippy (`lab-hooks,nested-court`) and (`accelerated-gl,lock-fixture,lab-hooks`) | **PASS** | `shell-1798380555`, `shell-1798380563` (`-D warnings`) |
| `./lab/run test` | **PASS** | `test-1798380574`: **328 passed / 0 failed / 32 ignored** (was 324; +4 new regressions incl. epoch fence, intentional close/restart, log redaction scan, map takeover unit) |
| `./lab/run faults` | **PASS** | `faults-1798380620`: **101/101 copy + 101/101 arena** |
| app / wm / layer / lock / fallback / omarchy / session-fallback courts | **PASS** | `app-court-1798380631` 2/2, `wm-court-1798380632` 2/2, `layer-court-1798380632` 2/2, `lock-court-1798380633` 4/4, `fallback-court-1798380638` 7/7, `omarchy-court-1798380658` 1/1, `session-fallback-court-1798380660` 13/13 |
| control-plane / lua-adapter / native-commands courts | **PASS** | `control-plane-court-1798380669` 4/4, `lua-adapter-court-1798380670` 1/1, `native-commands-court-1798380676` 1/1 |
| `./lab/run faults-extended --suite integrated --shard 0 --shards 100 --debug --timeout 1200 --max-seconds 180` | **PASS** | `faults-extended-1798380681`: bounded integrated smoke **1000/1000** across 7 courts, wall 12,262 ms, `forbidden_frames_total=0` |
| `./lab/run seat-court` | **PASS** | `seat-court-1798380698` (guest-local uinput/evdev -> broker -> authority, 3 phases, lock isolation/recovery/broker restart) |
| `./lab/run drm-session-court --count 2` | **PASS (TCG synthetic guest)** | `drm-session-court-1798380709`: count 2, 2 recoveries, oracle exact 640×480 VKMS writeback, FD growth 0, RSS growth 176 KiB; **not physical GPU/R2/R3** |
| `./lab/run budget` | **PASS** | `budget-1798380722`: `budget_verdict=PASS` |
| `./lab/run footprint` | **PASS** | `footprint-1798380758`: `budget_verdict=yes` |
| `./lab/run perf-court` | **PASS** | `perf-court-1798380759`: 25 paired trials / 5 patterns, 0 errors, all targets ok |
| `./lab/run bench` | **PASS** | `bench-1798380760`: **17/17**, idle 0 ns / 0 ctx, interference budget PASS |
| `./lab/run nested-court --seed 20261225` (fresh final) | **PASS** | `nested-court-1798380786`: guest wall 162 s (TCG), 17 PNGs, 49 transcript lines; synthetic parent Hyprland 0.57.2 + llvmpipe + virtio-gpu + guest uinput; **not physical GPU/host input/parent-desktop security** |
| `./lab/run nested-court --seed 20261226` (repeat) | **PASS** | `nested-court-1798380363`: same phases/scenarios, seed 20261226, guest wall 161 s |
| full 100,000-recovery campaigns | **NOT RUN** | Recovery/epoch fencing state machines changed only for intentional `PresenterClosed` no-spawn degrade and input fence; bounded coverage: faults 101×2, integrated 1000/1000, all courts, seat-court, short TCG guest DRM count 2, and two full nested guest runs. The full campaign remains a separate gate. |
| `compat-court` guest | **NOT RUN** | No `lab/compat_*` script/Omarchy config probe changed; D102 matches the pinned reference observation already recorded in `compat-court-1798353205` (mapping C while fullscreen B makes C fullscreen+focused). |

- **Epoch-fenced nested input / token lifecycle (D99):** `src/session/input_source.rs`
  generates a 128-bit `/dev/urandom` token per worker epoch, passes it only
  on that worker's spawn command line (`--input-token` with `--epoch`), validates
  `hello ... epoch=N token=...` before replace, marks it single-use, rejects
  replay/stale/wrong tokens, and re-checks current epoch on every active line.
  `fence_worker_input()` on retirement/failure/epoch advance/intentional close
  clears pending handshakes, invalidates the token, closes the active input
  connection (discarding buffered bytes) and releases held keys/buttons/
  modifiers through focused D34 routing without changing lock state. Status
  exposes only `input_source_token_epoch`, `input_source_epoch`,
  `input_source_epoch_fenced`, `input_source_token_rejected` (never the token).
  Default lock regression
  `input_source_epoch_fencing_revokes_retired_worker_and_releases_held_state`
  proves wrong/replay/retired tokens rejected, held state released, the
  retired connection kept open cannot deliver late/buffered events to the lock
  client, lock/connections unchanged, and a fresh 32-hex replacement token
  attaches/delivers. Guest nested court records token epoch == worker epoch on
  every reattach/restart and fenced token on both intentional closes.
  **Trust boundary:** same-executable allowlist + current-epoch single-use
  token, not a same-uid sandbox.
- **Logging redaction (D100):** nested worker logs contain only aggregate
  `input_summary key_events=... modifier_events=... motion_events=...
  button_events=... axis_events=... released=... dropped=... inhibitor_*`
  and `presented count/buffer/released/parent_acknowledged` outcomes (D108
  rename; historical D100 log used `parent_confirmed`); raw parent
  keycode/modifier logs removed; nested-input fixture emits only
  `key/tap/btn/rel/wheel commands=N`; status exposes `pointer_inside` and
  `modifiers_active` booleans instead of coordinates/modifier bitmask; status
  never emits raw input values. Tests: source-scan
  `nested_production_logs_and_fixture_output_never_include_raw_input_content`,
  status raw-marker assertions in the epoch-fence test, guest
  `worker_log_redaction=ok` scan of authority/worker logs; existing journal/
  diagnose redaction tests remain green.
- **Intentional close vs failure, explicit restart, backpressure (D101):**
  Parent `xdg_toplevel.close` and local focused `Ctrl+Alt+Escape` report
  `ERROR_CODE_PRESENTER_CLOSED`; authority retires/fences worker and enters
  `Degraded` with `presenter_closed=1` and **no** auto-spawn/epoch advance/
  outer-window recreation/inner state loss. Private ctl `restart-presenter`
  (only when closed) starts a new epoch/token and restores the committed inner
  scene. Temporary `WouldBlock` is classified pending and retried bounded
  (unit `would_block_flush_is_pending_and_recovers_when_writable` includes a
  real nonblocking full socketpair drain/recovery); bounded 2 s flush/free-
  buffer deadlines remain fatal per policy. Default test
  `presenter_intentional_close_stops_recovery_and_restarts_only_explicitly`;
  guest court verifies parent-close and escape: `outer_window_closed=yes
  auto_respawn=no inner_connections_preserved=yes inner_frame_retained=yes
  input_source_fenced=yes`, explicit restart creates new outer window with
  byte-exact restore and typing continues (`j`/`k`).
- **Scoped shortcut inhibition / seat capability lifecycle (D100):** Parent
  `wayland-info` in guest reports
  `interface: 'zwp_keyboard_shortcuts_inhibit_manager_v1', version: 1`;
  worker `shortcut_inhibit available=yes`. Real-parent focused test: parent
  binds `SUPER+G` to touch `/tmp/parent-shortcut-leak`; focused nested Pikes
  adapter receives `SUPER+G` (touch `/tmp/inner-shortcut-received`) and parent
  binding does **not** execute: `shortcut_inhibition_scope=surface_focused
  protocol=present parent_binding=SUPER+G inner_received=yes
  parent_shortcut_executed=no inhibitor_scoped=yes`. After parent close the
  nested surface is gone and the parent shortcut works again:
  `shortcut_inhibition_release cause=parent_close parent_shortcut_works=yes`.
  Worker requests only while focused+keyboard, honors active/inactive, releases
  on focus loss/keyboard capability loss/close/shutdown; pure unit tests cover
  add/remove/readd seat caps, inhibitor lifecycle/recovery, escape helper.
  Parent without protocol takes honest `available=no` fallback (guest recorded
  protocol presence); real seat hotplug removal is **NOT RUN** in guest (unit
  lifecycle only — explicit gap).
- **Presentation evidence levels (D101):** `status`/inspect/capabilities use
  four distinct levels (`accepted`, `worker_confirmed`,
  `parent_presentation_confirmed`, `physical_presentation_confirmed`;
  D108 later renamed callback/release evidence to `parent_acknowledged` and
  marked parent presentation feedback unavailable). Nested
  worker only sets parent confirmation when a parent `wl_surface.frame`
  callback or `wl_buffer.release` is actually observed for a submitted frame;
  skipped completions neither consume nor claim parent confirmation. Default
  software tests assert `worker_confirmed` with parent=0/physical=0; guest
  nested court receipt records `presentation_evidence worker_confirmed=1
  parent_presentation_confirmed=1 physical_presentation_confirmed=0
  level=parent_presentation_confirmed parent_confirmation_source=wl_surface_frame_callback_or_wl_buffer_release`
  (historical D99 keys; D108 renames to
  `accepted=1 worker_confirmed=1 parent_acknowledged=1
  parent_presentation_confirmed=0 physical=0 level=parent_acknowledged`).
  Physical presentation is unavailable and always false on software/nested/
  synthetic guest paths.
- **Fullscreen map takeover (D102):** New presentable regular window mapped
  while fullscreen atomically becomes fullscreen+focused and clears existing
  fullscreen window(s) in one layout-intent transaction (zero/exhausted usable
  area or non-presentable window never takes over). Unit tests assert single
  `layout_version` bump, zero-area no-steal, exact fullscreen/focus; integration
  `wm_fullscreen_focus_takeover_transfers_fullscreen_and_survives_recovery`
  verifies mapped C fullscreen+focused exact pixels/input, cycle/directional/API
  takeover, rollback/worker recovery and swap/toggle. Matches pinned
  Hyprland+Omarchy observation from `compat-court-1798353205`.
- **Final budgets/footprint (fresh):** authority **28,631/29,000 SLOC** (37
  files, 369 headroom; was 28,193/28,500; deliberate measured ceiling
  increase +435 for required epoch/close/evidence/WM logic); `session/mod.rs`
  raw **6,457/6,600**; focused ceilings hold: control.rs 2,548/2,650,
  control_presentation.rs 464/475, control_plane.rs 1,925/1,980, control_cli.rs
  790/820; renderer **1,733/1,800** (`worker.rs`/`software.rs`; +77 parent
  confirmation/close plumbing); nested presenter **1,133/1,200** (deliberate
  measured ceiling from 800 for scoped inhibition/seat lifecycle/parent
  confirmation/backpressure); adapter Rust **1,598/1,600** (unchanged), shim
  730/800; complete deployment **33,095/34,000** (28,631+1,733+1,133+1,598;
  ceiling deliberately raised from 33,000 with 905 headroom); authority ready
  RSS **4,660 KiB**/6,144 (budget) and baseline 4,504 KiB (footprint); idle CPU
  0 ns / 0 ctx; arena steady-state PASS; default release authority
  28,998,928 B unstripped / **2,997,264 B** stripped (≤30,000,000/
  3,145,728), adapter 1,988,688 / 603,768 B, combined stripped **3,601,032 B**
  ≤4,194,304; deps unchanged 64 normal / 70 all / 125 lock packages; hook
  strings absent; no new crate.
- **Remaining unverified / non-claims:** parent is synthetic QEMU TCG guest
  Hyprland 0.57.2 + llvmpipe + virtio-gpu, not physical GPU/KMS/scanout or
  host desktop; guest input is synthetic uinput/evdev, not physical keyboard/
  pointer/seat/logind; inner lock does not secure parent desktop; no full
  Omarchy shell/Quickshell/IPC/Xwayland/parent config; no LLM/model/provider.
  Real seat-capability hotplug removal, real parent backpressure induction,
  real old-worker SIGSTOP resumption in guest, and full 100k campaigns are
  **NOT RUN** (covered by pure/unit/socketpair + deterministic stale-
  connection/epoch tests, and full 1000/recovery court exercise); parents
  lacking shortcut-inhibit protocol use the documented honest no-global-
  inhibition fallback; nested token trust boundary is same-executable +
  epoch-token, not a same-uid sandbox. Byte-exact outer/inner screenshots and
  parent callback/release confirmation do not become physical scanout claims.

## D103–D105 dwindle layout parity, minimal gaps/borders and xdg-shell tiled states/config (fresh bounded lab)

- **Scope:** implements the reviewer P1 findings with the smallest deterministic
  compatibility: pure dwindle tree in `src/core/wm.rs`, closed minimal
  gaps/border config installed atomically through the existing external Lua
  adapter (`hello 3`/`cfg`), software/GL/nested deterministic border ring
  composition, IPC v5 layer border metadata, `xdg_wm_base` v2 tiled edge states
  (`5 6 7 8`) gated by client version. No layout plugin framework, decoration
  engine, animation, per-side gaps, gradients, rules or new crate. Honest
  non-claims: minimal dwindle/gaps/borders only, no full layout/decoration/
  animation/rules config; solid first active gradient color only (alpha
  ignored); fullscreen suppresses gaps/border; floating keeps bounded 2/3
  centered cascade; layers/lock never draw WM borders; directional focus uses
  rect-center heuristic; initial configure remains `0 0 []` (reference
  initializes to monitor size); Pikes omits Hyprland's `maximized` state `1`;
  synthetic QEMU TCG guest Hyprland/llvmpipe only; no Omarchy shell/IPC/
  Xwayland/LLM/physical GPU.
- **Reference differential (pinned Hyprland 0.57.2
  `11cbc6c577b84ffb1edf4df3fc5b6128c3ae6947` + unmodified pinned Omarchy
  config, guest 320×240, `compat-court-1798386085` all-mode; guest
  `compat-court-1798386001`, pikes `compat-court-1798386068`):**
  `omarchy_config_ready=1`, empty configerrors, `general.layout=dwindle`,
  `gaps_in=5`, `gaps_out=10`, `border_size=2`, `dwindle.force_split=2`,
  `dwindle.preserve_split=true`. Reference geometry N=1..5
  (`omarchyfull_n*_wm`): N1 `12,12 296×216`; N2 `12,12 141×216` +
  `167,12 141×216`; N3 `12,12 141×216`, `167,12 141×101`, `167,127 141×101`;
  N4 adds `242,127 66×101`; N5 adds `242,182 66×46` (with N4 `w3 61×101`,
  `w4 66×101`; N5 `w4 66×41`). Reference configure events: initial
  `320 240 states 5 6 7 8`, then tile-sized `states 5 6 7 8 1 4` (maximized
  `1` + activated `4` on top of tiled edges). Default minimal-config reference
  probe recorded `general.layout=dwindle set:false`,
  `force_split=int 0 set:false`, `preserve_split=bool false set:false` with
  states `5 6 7 8` / `5 6 7 8 1 4`. Pikes configured with the pinned config
  via the adapter reproduced all compared rows:
  `dwindle_reference_compare=matched=15 mismatched=0 missing=0
  reference_rows=15`. Pikes dm320 style status:
  `wm_layout_policy=dwindle wm_gaps_in=5 wm_gaps_out=10 wm_border_size=2
  wm_col_active_border=33ccff wm_col_inactive_border=595959
  bindings_mode=configured bindings_records=102 bindings_generation=1`.
  Pikes 1280×720 computed/observed N1 `12,12 1256×696`; N2 `12,12 621×696`,
  `647,12 621×696`; N3 `12,12 621×696`, `647,12 621×341`,
  `647,367 621×341`; N4 `647,367 301×341`, `962,367 306×341`; N5
  `962,367 306×161`, `962,542 306×166`. Pikes wire configures: initial
  `configure 0 0 states`, then `configure W H states 5 6 7 8 4` (tiled edges
  + activated, no maximized state). Configure states strict tests also cover
  inactive tiled `[5,6,7,8]`, fullscreen active `[2,4]`, unfullscreen
  `[5,6,7,8,4]`, float clears edges, unmap/remap reset, and v1 clients receive
  no tiled states (`tests/wm.rs::wm_xdg_tiled_states_follow_tiling_float_fullscreen_and_client_version`;
  `tests/compat_lua_adapter.rs`). Limited probe scope: 320×240 guest monitor,
  N1..5 insertion order, pinned Omarchy config only; no claim of full parity
  for untested rules (manual resize/split bias/smart split/master/scrolling/
  directional focal-history).
- **Gaps/borders deterministic composition:** closed `WmConfig` keys parsed
  from `cfg` lines (`general.layout` only `dwindle`, `gaps_in/out ≤100`,
  `border_size ≤20`, `rgb`/`rgba` colors) validated atomically with the binding
  table; bad config rejects whole transaction and keeps last-known-good.
  Software (`tests/wm.rs`, `tests/compat_lua_adapter.rs` exact pixel/color
  oracles including gap background and active/inactive border swap),
  GL (`gl-seam-1798385628`, `tests/accelerated_gl.rs`
  `gl_border_ring_and_content_match_software_composition` + 6/6 release tests),
  and nested presenter (`nested-court-1798385828`) all draw identical border
  rings and content clipping; fullscreen suppresses border/gaps; worker
  kill/recovery restores exact style pixels in default and guest courts.
- **Nested guest court extension (`nested-court-1798385828`, seed 20261225,
  PASS, 17 screenshots, 54 transcript lines):** three real windows dwindle
  tiled at 1280×720: `order=foot-a:0,0,640x720 foot-b:640,0,640x360
  seat-client:640,360,640x360`; float/fullscreen toggles; Lua pinned config
  install `layout=dwindle gaps_in=5 gaps_out=10 border_size=2
  active=33ccff inactive=595959`; exact pixels before/after worker kill
  (`lua_style_pixels label=lua-launched|recovered active_border=33ccff
  inactive_border=595959 gap=background focus_geom=962,367,306,341
  inactive_geom=647,367,301,341`); `SUPER+RETURN` launched a fourth terminal
  over the adapter (102 configured bindings? nested fixture configured 8
  records); worker kill/recovery preserved layout, connections, pixels and
  typing (`lua_phase_worker_kill_continue ... alive_after_recovery=yes
  connections_preserved=yes typing_continued=yes`); full interactive
  transcript steps include open/type/dwindle/focus/workspace/float/fullscreen/
  pointer/inner lock/parent close/escape/explicit restart/lua binding/shortcut
  inhibition/kill renderer/continue. Synthetic guest parent + uinput +
  llvmpipe only, no host devices/physical GPU/parent-desktop security.
- **Fresh validation (all inside bounded lab; artifacts `lab/artifacts/`):**
  doctor PASS (`doctor-1798385776`); `fmt-fix-1798385503`/`fmt` PASS;
  clippy PASS (`clippy-1798385606`), feature seam PASS
  (`seam-1798385611` 15/15 boundary), GL seam PASS (`gl-seam-1798385628`
  6/6 incl. border parity); default suite **331 passed / 0 failed / 32
  ignored** (`test-1798385673`, 37 test binaries; `tests/wm.rs` 21,
  `compat_lua_adapter` 16, `control_plane` 11, `architecture_budget` 4,
  `bench` 17, `presenter_nested` 6); faults **101/101 copy + 101/101 arena**
  (`faults-1798385727`); courts PASS: wm 2/2 (`wm-court-1798385729`),
  lua-adapter 1/1 (`lua-adapter-court-1798385730`, 102 records=44 native+58
  aliases, 150 skipped, pinned style 5/10/2 33ccff 595959), native-commands
  1/1 (`native-commands-court-1798385739`), control-plane 4/4
  (`control-plane-court-1798385740`), app 2/2 (`app-court-1798385748`),
  layer 2/2 (`layer-court-1798385749`), lock 4/4 (`lock-court-1798385750`),
  fallback 7/7 (`fallback-court-1798385752`), omarchy 1/1
  (`omarchy-court-1798385758`), session-fallback 13/13
  (`session-fallback-court-1798385760`); integrated mixed smoke
  **1000/1000** (`faults-extended-1798385482`, wall 12,683 ms,
  `forbidden_frames_total=0`, 205 kills/24 output faults/30 invalid raw
  configures); short guest `drm-session-court --count 2` PASS
  (`drm-session-court-1798386156`, TCG guest VKMS/writeback oracle 640×480,
  kill-to-restored 211 ms, not physical GPU/R2/R3); compat all-mode PASS
  (`compat-court-1798386085`, reference_guest=RAN, `dwindle_reference_compare
  matched=15`, comparison 88 rows unchanged 13 MATCH/67 DIFF/7 UNKNOWN/1
  ARCH DIFFERENCE; release gate remains separate honest FAIL/not rerun).
- **Budgets/footprint/perf (fresh):** budget PASS (`budget-1798385776`):
  authority **29,166/29,250 SLOC** in 37 files (84 headroom; deliberate
  D103–D105 measured ceiling 29,000→29,250 for essential dwindle/gaps/border/
  config semantics after consolidating helpers; `session/mod.rs` raw
  **6,473/6,600**; focused control.rs 2,554/2,650,
  control_presentation.rs 464/475, control_plane.rs 1,938/1,980,
  control_cli.rs 790/820); renderer **1,787/1,800**; nested presenter
  **1,133/1,200**; adapter Rust **1,599/1,600** (bin 790 + protocol 809,
  unchanged ceiling); shim **753/800**; deployment **33,685/34,000 SLOC**;
  ready RSS **4,592/6,144 KiB**, idle 0 ns/0 switches; perf-court PASS
  (`perf-court-1798385818`, frame p50 pooled delta 185,947 ns ≤1,000,000);
  bench PASS (`bench-1798385813`, 17/17, steady-state arena minflt=0);
  footprint PASS (`footprint-1798385813`): authority unstripped 29,171,264 B
  / stripped **3,025,544 B** (≤3,145,728), adapter 2,074,800 / 615,176 B,
  combined stripped **3,640,720/4,194,304 B**, deps 64 normal / 70 all,
  hook strings absent, baseline RSS 4,740 KiB.
- **Remaining unverified / NOT RUN:** full 100k faults-extended NOT RUN
  (recovery/epoch/fencing state machines unchanged; bounded integrated 1000
  smoke passes); compat release gate not rerun (separate command; still
  honestly FAIL/OPEN); no full Hyprland dwindle/config parity, no decoration/
  animation/rules/monitors, no Omarchy shell/Hyprland IPC/Xwayland/PAM/seat/
  logind/physical GPU; reference differential limited to 320×240 N=1..5
  pinned Omarchy config probe.

## D106–D108 reducer lock admission, atomic adapter install ack and precise presentation evidence levels (fresh bounded lab)

- **Implemented/root-cause fixes:** (D106) `SessionCore::apply_wm_transaction`
  and ordinary `Event::Commit` reject with `StateError::Locked` (journal state
  error code 7) whenever `lock_active` (Engaging/Locked/Lost) or a coalesced
  lock/unlock override scene is pending; no ordinary WM/style/config/scene
  target or presentation effect can replace the secure blank/lock scene, and
  lock-state worker recovery restores only the lock scene. Adapter config
  reload under lock rejects the whole binding+config install with
  `err install token=<t> reason=locked` and retains last-known-good.
  (D107) Adapter `end` validates all records/config (`BindingTable::check` +
  closed config parse), stages exactly one ready install, and the authority
  admits a changed `WmConfig` through the existing `wm_try_apply` WM/scene
  transaction before committing `BindingTable::install` and responding `ok
  install ...`; locked/override -> `reason=locked`, pre-existing pending WM
  target or deferrable `InFlightFull`/`PendingCallbacksFull` ->
  `reason=deferred` with the admission-attempt pending target rolled back,
  other rejection -> `reason=state_rejected`/validation label. Binding-only
  installs (unchanged config) touch no scene; no mixed new-bindings/old-layout
  or old-bindings/new-layout state exists; last-known-good aliases/table/config
  remain on rejection and retry commits together. (D108) Five closed levels:
  `accepted` (authority committed), `worker_confirmed` (worker submitted),
  `parent_acknowledged` (parent frame callback/buffer release; worker
  `PresentedStats.parent_acknowledged`, nested log `parent_acknowledged=`,
  status/control `parent_acknowledged`), `parent_presentation_confirmed`
  (actual parent presentation feedback protocol; unavailable/never emitted
  because none is bound; `PARENT_PRESENTATION_EVIDENCE_AVAILABLE=false`), and
  `physical_presentation_confirmed` (unavailable/always false). Status adds
  `presentation_accepted`/`presentation_parent_acknowledged` and keeps
  `presentation_parent_presentation_confirmed=0`/
  `presentation_physical_presentation_confirmed=0`; control inspect/explain/
  apply/rollback and capabilities expose the five levels with accurate
  availability; nested byte-exact screenshots are integration evidence only.
- **Lock-state config reload matrix (`tests/session_lock.rs`, exact pixels):**
  Engaging (before lock ack/commit): install rejected `reason=locked`, output
  exact opaque secure blank, lock_content_layers=0, config/bindings unchanged,
  no pending WM target. Locked (lock surface committed, `locked` sent): install
  rejected `reason=locked`, output exact LOCK_COL, hidden ordinary commit
  retained but output stays LOCK_COL, config/bindings unchanged. Lost (owner
  disconnect with retained content): rejected `reason=locked`, output exact
  LOCK_COL after ordinary hidden commit. Recovering (`restore_pause` on killed
  worker while locked): rejected `reason=locked` while paused/recovering with
  output exact restored LOCK_COL and lock_verified=0, second rejection after
  recovery, then authenticated `unlock_and_destroy` restores ordinary frame
  and the same style install returns `ok install token=.. gen=1 records=1
  native=1 aliases=0 defaults=0` with exact bordered 12,12 296×216
  `33ccff` pixels. Existing lock-court `lock-court-1798389676` 4/4 PASS
  (duplicate completion, unlock-transition kill, saturation 80 submitted/64
  accepted/16 rejected, monitors forbidden=0).
- **Backpressure install matrix (`tests/compat_lua_adapter.rs`, `recv_pause`):**
  64 rapid window commits fill `in_flight=64`/`pending_callbacks=64`; style+binding install returns `err install token=1
  reason=deferred`, `bindings_installed=0`, `bindings_generation=0`,
  `bindings_records=0`, `adapter_installs_ok=0`, `rejected=1`, gaps/border 0,
  `wm_tx_pending=0`, in_flight still 64. Release fault -> drain to in_flight=0/
  pending_callbacks=0 with layout still 0,0 320×240 and exact unbordered
  pixels, binding/config legacy state unchanged; retry same install returns
  `ok install token=2 gen=1 records=1 native=1 aliases=0 defaults=0`, style
  applied (x=12,y=12,296×216, gaps 5/10, border 2) and exact bordered
  `33ccff` pixels. Existing `tests/compat_lua_adapter.rs` 16 default cases
  and `lua-adapter-court-1798389681` 1/1 PASS (102 records=44 native+58
  aliases, 150 skips, pinned 5/10/2 33ccff/595959).
- **Presentation evidence tests:** default `test-1798389497` 335 passed / 0
  failed / 32 ignored; `architecture_budget`/`control_plane` assert five
  names `accepted`, `worker_confirmed`, `parent_acknowledged`,
  `parent_presentation_confirmed`, `physical_presentation_confirmed` and
  parent-ack availability only with `nested-presenter`,
  parent-presentation evidence unavailable
  (`not_available_parent_presentation_feedback_protocol_not_bound`), physical unavailable; paused
  worker inspect scene now reports `accepted` (not `unavailable`) until
  worker ack; `presenter_nested` asserts `presentation_accepted=1`,
  worker_confirmed=1, parent_acknowledged=0, parent_presentation_confirmed=0,
  physical=0 without parent feature. Guest `nested-court-1798390237` PASS
  (seed 20261225, guest wall 161 s, 17 screenshots, 54 transcript lines)
  records `presentation_evidence accepted=1 worker_confirmed=1
  parent_acknowledged=1 parent_presentation_confirmed=0
  physical_presentation_confirmed=0 level=parent_acknowledged
  acknowledgement_source=wl_surface_frame_callback_or_wl_buffer_release
  parent_presentation_feedback=unavailable` and preserves outer-vs-inner
  byte-exact pixels; synthetic guest Hyprland 0.57.2 + llvmpipe + virtio-gpu
  under QEMU TCG only.
- **Fresh validation/artifacts:** doctor (`doctor-1798389377`); fmt-fix/fmt
  (`fmt-fix-1798389494`, `fmt-1798389496`); clippy (`clippy-1798389395`),
  seam (`seam-1798389781` 15/15), gl-seam (`gl-seam-1798389796` 6/6),
  nested-feature clippy (`shell-1798390236`);
  faults (`faults-1798389674` 101/101 copy + 101/101 arena); courts PASS
  app (`app-court-1798389700` 2/2), wm (`wm-court-1798389701` 2/2), layer
  (`layer-court-1798389702` 2/2), lock (`lock-court-1798389676` 4/4),
  fallback (`fallback-court-1798389702` 7/7), omarchy
  (`omarchy-court-1798389701` 1/1), session-fallback
  (`session-fallback-court-1798389703` 13/13), control-plane
  (`control-plane-court-1798389687` 4/4), lua-adapter
  (`lua-adapter-court-1798389681` 1/1), native-commands
  (`native-commands-court-1798389686` 1/1); integrated suite
  (`faults-extended-1798389831`) PASS 100,000/100,000 in 391.6 s (full
  integrated suite ran instead of requested 1,000 smoke; 7 courts incl.
  lock 15,000 + loss/takeover 10,000; forbidden_frames_total=0); TCG
  `drm-session-court-1798389830 --count 2` PASS (synthetic guest
  VKMS/writeback only); budget `budget-1798389729` PASS, footprint
  `footprint-1798389730` PASS, perf-court `perf-court-1798389783` PASS,
  bench `bench-1798389784` 17/17 PASS.
- **Budgets (fresh):** authority **29,215/29,250 SLOC** in 37 files (35
  headroom, unchanged ceiling; `session/mod.rs` raw 6,473/6,600; focused
  control.rs 2,563/2,650, control_presentation.rs 416/475,
  control_plane.rs 1,962/1,980, control_cli.rs 790/820); renderer
  1,787/1,800; nested presenter 1,133/1,200; adapter Rust 1,599/1,600
  (bin 790 + protocol 809); shim 753/800; deployment 33,734/34,000;
  ready RSS 4,796/6,144 KiB, baseline 4,604 KiB, idle 0/0; footprint
  authority 29,177,496 B unstripped / **3,024,976 B** stripped, adapter
  2,074,800/615,176 B, combined stripped **3,640,152/4,194,304 B**, deps
  64 normal/70 all/125 lock, hook strings absent; perf-court separate PASS
  (worst pooled frame p50 delta ~222 µs, worst-trial p99 ~510 µs, 0 errors,
  min ~2,676 frames/s / ~24.3k control req/s). No ceiling was raised and
  no code was moved out to game counters; duplicated capabilities generation
  rendering was consolidated (-48 SLOC in control_presentation.rs).
- **Remaining unverified / NOT RUN:** legacy headless 100k suite NOT RUN
  (recovery/epoch/fencing state machines unchanged; `faults` 101/101 and
  integrated 100,000/100,000 pass); no physical presentation confirmation,
  no parent presentation feedback (no protocol bound), nested-court
  screenshots not physical/parent presentation evidence; synthetic guest
  Hyprland/llvmpipe/virtio-gpu under QEMU TCG only; no full Omarchy shell/
  Hyprland IPC/Xwayland/PAM/seat/logind/physical GPU; no LLM/model/provider;
  release compat gate not rerun (separate command; honest FAIL/OPEN).

## D109–D112 minimal surface hierarchy: xdg popups, wl_subsurfaces, window geometry and client-side decoration (fresh bounded lab)

- **Implementation/root-cause fixes:** valid `xdg_surface.get_popup` no longer
  terminates clients; one authority-owned `SurfaceHierarchy`
  (`src/session/surface.rs`, pure geometry/constraint math in
  `src/core/surface.rs` `#![deny(unsafe_code)]`) covers toplevels, xdg popups
  and wl_subsurfaces with shared parent/child order, relative placement,
  clipping, pointer regions, lifetime retirement, configure/grab/dismissal
  and deterministic flattening through the existing `WmTransaction` and
  IPC v6 (`src_x/src_y` + `ClipRect`); limits nodes=64/depth=4/children=8.
  `xdg_wm_base` advertises v3; `wl_subcompositor`/`wl_subsurface` and
  `zxdg_decoration_manager_v1` client-side-only negotiation are implemented.
  Software/GL/nested workers share the same `LayerMeta` clip/src semantics;
  software composition removed its duplicated full-compose loop and the
  independent scalar oracle covers clipped/scrolled layers; lock dismisses
  popups/suppresses subsurfaces; hidden workspaces retain the hierarchy;
  worker-kill recovery restores pixels/stacking/connections; clipboard object
  graph remains intact and transfer is still separate/not faked.
- **Popup/positioner matrix (`tests/surface_hierarchy.rs`):** anchor/gravity/
  offset matrix and constraint clamping (flip/slide/resize deterministic),
  configure/ack with `unconfigured_buffer` before ack, invalid positioner/
  geometry protocol errors isolating only offenders, popup grab pointer
  capture + outside-click/Escape/parent-unmap dismissal with `popup_done`,
  nested popup stacking/parent-destroy retirement, v3 reposition event/ack,
  reactive reconstrain on accepted layout change, topmost-destroy check,
  serial-validated grab, bounded hierarchy counts. Deviations documented in
  `docs/contracts.md` §39 (outside-click dismissal consumes the click;
  effective window geometry clamps to surface+subsurface bounds; unset
  geometry = base buffer bounds; no dynamic parent-size reflow; no layer-shell
  popups).
- **Subsurface matrix:** synchronized/desynchronized commit semantics (sync
  children applied atomically with parent commit), double-buffered position,
  sibling `place_above`/`place_below` order, stacking above parent, clipping to
  parent window/output, pointer hit-testing without keyboard focus, role/
  cycle/limit errors, destroy/parent retirement, deferred pre-role parent
  adoption, hidden release under layer-shell/lock/roleless parents.
- **Window geometry matrix:** offset/shadow patterned buffer oracle,
  geometry-vs-buffer source cropping, pointer enter/leave hit-testing inside
  vs outside geometry (shadows not interactive), partial clamp, geometry-only
  commit, invalid/empty geometry `invalid_size`, WM placement/configure bounds,
  popup/subsurface relation to parent geometry, worker recovery.
- **Decoration matrix:** `zxdg_decoration_manager_v1` v1 + toplevel decoration
  always answers `client_side` (no SSD/titlebar/toolkit claim; Pikes gaps and
  borders are compositor spacing), configure only on mode change, accepts
  `server_side` request without terminating and responds with xdg configure,
  invalid mode/duplicate/pre-buffer/orphaned errors, clean destroy.
- **Recovery/lock/scalar oracle:** default recovery kills worker with active
  popup/subsurface hierarchy and asserts exact restored pixels/stacking and
  unchanged accepted connection identity; lock dismisses grabbing popups,
  suppresses subsurfaces, isolates input and restores on unlock; hidden
  workspace retention/dismissal; dedicated ignored court
  `./lab/run surface-hierarchy-court` (`surface-hierarchy-court-1798394098`)
  PASS: seed default, real Wayland SHM client, cycles=8,
  worker_kill_recoveries=8, epoch=9, fd 17/17, RSS max 7,808 KiB, output
  hashes first=a77215d608baad55 last=bac01ce6af5b545d, artifact
  `lab/artifacts/surface-hierarchy-court-1798394098/surface-hierarchy-recovery.txt`.
  Software scalar oracle covers clipped/scrolled layers; GL/nested parity
  court passes below.
- **Fresh validation commands/results (bounded lab, offline, unprivileged):**
  - `./lab/run doctor` PASS (`doctor-1798394052`).
  - `./lab/run fmt-fix` (`fmt-fix-1798394661`), `./lab/run fmt`
    (`fmt-1798394812`), `./lab/run clippy` (`clippy-1798394814`) PASS;
    feature clippy `./lab/run shell -- cargo clippy --locked --offline
    --all-targets --features nested-presenter,nested-court,lab-hooks -- -D
    warnings` PASS (`shell-1798394821`).
  - `./lab/run test` PASS (`test-1798394766`): **351 passed / 0 failed / 33
    ignored** (39 targets; new `tests/surface_hierarchy.rs` 12/12, new
    `src/core/surface.rs` 3 unit tests, new ignored court target 1 ignored;
    existing `app_protocol` 10/10, `integration` 22/22, `wm` 21/21,
    `control_plane` 11/11, `architecture_budget` 4/4, `authority_boundary`
    15/15, `bench` 17/17).
  - `./lab/run faults` PASS (`faults-1798394092`): **101/101 copy + 101/101
    arena**; trend FD stable 15/15, RSS delta 4 KiB copy / 68 KiB arena.
  - Courts PASS: app-court 2/2 (`app-court-1798394103`), wm-court 2/2
    (`wm-court-1798394108`), layer-court 2/2 (`layer-court-1798394112`),
    lock-court 4/4 (`lock-court-1798394116`), fallback-court 7/7
    (`fallback-court-1798394121`), omarchy-court 1/1
    (`omarchy-court-1798394129`), session-fallback-court 13/13
    (`session-fallback-court-1798394134`), control-plane-court 4/4
    (`control-plane-court-1798394146`), lua-adapter-court 1/1
    (`lua-adapter-court-1798394151`), native-commands-court 1/1
    (`native-commands-court-1798394159`); seam 15/15 (`seam-1798394826`),
    gl-seam 6/6 with 101 GL recoveries (`gl-seam-1798394831`, llvmpipe
    software-GL only).
  - Bounded integrated smoke `./lab/run faults-extended --suite integrated
    --shards 100 --shard 0` PASS (`faults-extended-1798394310`):
    **1,000/1,000** (7 integrated courts, 150/100/150/150/150/100/200,
    `forbidden_frames_total=0`, release). Full 100k integrated/legacy suites
    **NOT RUN**: recovery/epoch/fencing state machines were not materially
    changed; 101/101 faults, bounded 1,000/1,000 integrated and the new
    surface-hierarchy worker-kill court are fresh evidence.
  - Short synthetic guest `./lab/run drm-session-court --count 2` PASS
    (`drm-session-court-1798394325`): QEMU **TCG**, synthetic guest
    VKMS/virtio-gpu writeback oracle 640×480 XRGB8888 exact, 2 recoveries,
    boundaries idle/submit, stale/duplicate completion faults released,
    kill-to-restored-verified 177/185 ms (TCG label
    `guest_qemu_tcg_not_native`), not physical GPU/R2/R3.
  - `./lab/run nested-court` PASS (`nested-court-1798394339`): seed 20261225,
    synthetic guest Hyprland 0.57.2 parent + uinput + llvmpipe 1280×720;
    17 screenshots, 54 transcript lines; inner foot/deterministic clients
    preserved across idle/active/recovering/locked/Lua worker kills, outer
    window recreated with byte-exact restore, inner lock fail-closed, parent
    close/escape explicit restart, Lua style/binding and scoped shortcut
    inhibition observed; QEMU TCG only, no host devices/physical GPU and no
    parent-desktop security claim.
  - `./lab/run budget` PASS (`budget-1798394228`) after deliberate binary
    ceiling revision; `./lab/run footprint` PASS (`footprint-1798394243`);
    `./lab/run perf-court` PASS (`perf-court-1798394248`); `./lab/run bench`
    PASS 17/17 (`bench-1798394253`).
- **Budgets/footprint (fresh, D112 deliberate measured revision):**
  authority **32,726/33,500 SLOC in 39 files** (774 headroom; was 29,215/
  29,250; new `core/surface.rs` 512 raw/354 SLOC, `session/surface.rs` 2,173
  SLOC, `session/wayland.rs` 2,585 SLOC, `session/mod.rs` raw 6,619/6,700);
  focused control.rs 2,563/2,650, control_presentation.rs 416/475,
  control_plane.rs 1,962/1,980, control_cli.rs 790/820; renderer
  **1,753/1,800**; nested presenter 1,133/1,200; adapter Rust 1,599/1,600
  (bin 790 + protocol 809); shim 753/800; deployment **37,211/38,000 SLOC**;
  ready RSS **4,164/6,144 KiB**, baseline 3,912 KiB, idle 0 ns/0 switches;
  authority binary **30,816,512 B** unstripped / **3,291,712 B** stripped
  (new ceilings 32,000,000 / 3,407,872 B; +266,736 B stripped vs D108 for
  protocol/hierarchy code; combined deployment stripped
  **3,906,888/4,194,304 B**); adapter 2,074,800 / 615,176 B; deps 64 normal
  / 70 all / 125 lock; hook strings absent; same four dynamic libs; perf-court
  worst pooled/trial frame p50 delta 217.7/225.1 µs, p99 delta 434.8/471.0 µs,
  0 control errors, minima 2,782.3 frames/s and 25,855.8 control req/s; bench
  arena minflt=0, allocations 5,200, retiring 0, snapshot bytes 384,000,000,
  idle budget PASS, configured lookup mean 68.7 ns. No supervisor/control/
  presentation/renderer/adapter ceiling raised; no code moved out of the
  trusted boundary.
- **Remaining unverified / NOT RUN:** no unmodified real GTK/Qt/Firefox/
  desktop menu suite run (real deterministic Wayland SHM clients + existing
  foot/waybar/Quickshell-slice courts only); minimal deterministic popup
  constraints/subsurface semantics and documented deviations in §39; no SSD
  titlebars/decoration toolkit; no layer-shell popups; clipboard/primary
  transfer/DnD remains a separate open follow-up (object graph intact, no
  transfer claimed); full 100k suites NOT RUN (reason above); compat-court
  NOT RUN (compat scripts/fixtures unchanged this change; release compat gate
  remains separate honest FAIL/OPEN); nested/DRM guest courts are synthetic
  QEMU TCG VKMS/llvmpipe evidence, not physical GPU/presentation or
  parent-desktop security; no full Omarchy shell/IPC/Xwayland/LLM/physical
  GPU.

## Record: D113–D116 popup serial/focus ownership, parent-relative stacking, locked hierarchy atomicity and hidden-presenter liveness (fresh bounded lab)

- **Scope:** working tree on `ae64ce0` implementing the surface/nested
  reviewer P0/P1 fixes; QEMU TCG guest synthetic evidence only, not physical
  GPU/KMS/scanout or parent-desktop security.
- **Designs verified:**
  - **D113 serial/focus:** every delivered keyboard/pointer event records a
    bounded `(serial, destination connection/surface, bound wl_seat ObjectId)`
    entry; per-connection seat bindings are tracked. `xdg_popup.grab(seat,
    serial)` requires the popup client to own the serial, the supplied seat to
    be that client's live seat and the exact delivery seat, and the popup/
    parent state checks; the serial is consumed on success. Invalid, unknown,
    stale, reused, cross-client or wrong-seat attempts post `invalid_grab`
    (code 0) on the offending popup only and leave other clients' records
    intact. The topmost mapped grabbing popup (including nested chain topmost)
    gets wl_keyboard focus (enter/leave/key/modifiers/repeat); the parent
    toplevel gets leave and regains focus with an accurate held-keys enter on
    dismissal; lock clears grabs and keeps lock-only input.
  - **D114 parent-relative stacking:** each node has ordered subsurface
    children plus a parent marker; below-marker children compose before the
    parent and above-marker children after it; `place_above/place_below`
    relative to parent or siblings updates the order on hierarchy commit;
    clipping, pointer hit regions, destroy/retire and worker recovery use the
    same flattened order.
  - **D115 atomic hierarchy commit:** `Event::RetainCommits` validates all
    layers, duplicate surfaces, lock keys and aggregate `MAX_LAYERS` before
    mutating the retained scene. The locked branch stages candidate
    hierarchy/WM/geometry and installs all on success; any layer/snapshot/
    validation failure releases all snapshots, completes callbacks, leaves
    the secure lock scene/counters unchanged and retains no ordinary layer.
    Unlocked `WmTransaction` installs atomically and applies geometry records
    only on success; mapped-node flags are set only on accepted paths. An
    already-mapped toplevel content-only commit uses a clone-free fast path
    (no hierarchy/WM clone).
  - **D116 hidden liveness:** nested `present_frame` never waits on parent
    callbacks/release/flush; `WouldBlock`, full buffers or full callback ring
    queue the single latest pending frame (coalesced/replaced) and pump from
    the worker idle loop. Every submitted frame requests a callback and at
    most two are outstanding. Visibility is informational and follows
    `wl_surface.frame` callback progress only (guest Hyprland releases a hidden
    surface's buffer while withholding its callback): 2000 ms without the
    latest callback logs `parent_visibility state=hidden`; a later callback
    logs visible and flushes the latest pending frame. It never fails/restarts
    the worker, advances epoch or recreates the window. Authority worker stall
    recovery remains worker IPC completion/progress based (default 500 ms,
    court 2000 ms), and a real SIGKILL while hidden recovers immediately.
- **Validation commands (all via `./lab/run`, fresh artifacts):**

| Command | Result | Fresh artifact / notes |
|---|---|---|
| `./lab/run doctor` | **PASS** | `doctor-1798406443` (4 GiB/0 swap/2 CPU/256 PID, isolation, pinned image/rustc/Omarchy/Lua/foot) |
| `./lab/run fmt-fix` / `fmt` | **PASS** | `fmt-fix-1798406042`, `fmt-1798406044` |
| `./lab/run clippy` / feature clippy | **PASS** | `clippy-1798406046`, `shell-1798406046` (`nested-presenter,nested-court,lab-hooks --all-targets -D warnings`) |
| `./lab/run test` | **PASS** | `test-1798406443`: **355 passed / 0 failed / 33 ignored** (39 targets; `surface_hierarchy` 16/16 including D113–D115 regressions; `architecture_budget` 4/4) |
| nested-worker feature unit tests | **PASS** | `shell-1798406035`: 5/5 (`hidden_parent_is_informational_and_never_a_failure_signal`, deterministic socketpair WouldBlock recovery, seat caps/inhibitor, escape helpers) |
| `./lab/run faults` | **PASS** | `faults-1798406061`: **101/101 copy + 101/101 arena** |
| `./lab/run surface-hierarchy-court` | **PASS** | `surface-hierarchy-court-1798406063`: 8 cycles/8 worker-kill recoveries, epoch 9, fd 17/17, RSS max 8,516 KiB, hashes `a77215d608baad55`→`bac01ce6af5b545d` |
| `./lab/run app-court` / `wm-court` / `layer-court` / `lock-court` | **PASS** | 2/2 (`app-court-1798406063`), 2/2 (`wm-court-1798406064`), 2/2 (`layer-court-1798406064`), 4/4 (`lock-court-1798406065`) |
| `./lab/run fallback-court` / `omarchy-court` / `session-fallback-court` / `control-plane-court` / `lua-adapter-court` / `native-commands-court` | **PASS** | 7/7 (`fallback-court-1798406070`), 1/1 (`omarchy-court-1798406092`), 13/13 (`session-fallback-court-1798406094`), 4/4 (`control-plane-court-1798406103`), 1/1 (`lua-adapter-court-1798406104`), 1/1 (`native-commands-court-1798406109`) |
| `./lab/run seam` | **PASS** | `seam-1798406332`: 15/15 |
| `./lab/run nested-court --max-seconds 540` | **PASS** | `nested-court-1798406121`: seed 20261225, synthetic guest Hyprland 0.57.2 parent + uinput + llvmpipe, guest wall 187 s, 20 PNG screenshots, 60 transcript lines; full existing matrix plus hidden matrix below |
| `./lab/run faults-extended --suite integrated --shards 100 --shard 0` | **PASS** | `faults-extended-1798406321`: **1,000/1,000** bounded smoke (7 integrated courts, `forbidden_frames_total=0`, release) |
| `./lab/run drm-session-court --count 2 --max-seconds 300` | **PASS** | `drm-session-court-1798406414`: QEMU **TCG** synthetic guest VKMS/virtio-gpu writeback oracle 640×480 XRGB8888 exact, 2 recoveries, boundaries idle/submit, duplicate/stale completion faults released, kill-to-restored-verified 188/192 ms (avg 190 ms), `guest_qemu_tcg_not_native`; not physical GPU/R2/R3 |
| `./lab/run budget` | **PASS** | `budget-1798405989`: authority **33,057/33,500 SLOC** (443 headroom) in 39 files; `session/mod.rs` raw 6,624/6,700; renderer **1,753/1,800**; nested presenter **1,199/1,200**; adapter Rust **1,599/1,600** (bin 790 + protocol 809); shim 753/800; deployment **37,608/38,000** (33,057+1,753+1,199+1,599); deps 64 normal/70 all/125 lock; stripped authority 3,306,480/3,407,872 B; deployment stripped 3,921,656/4,194,304 B; ready RSS **4,948/6,144 KiB**; idle 0 ns/0 switches |
| `./lab/run footprint` | **PASS** | `footprint-1798406112`: baseline RSS 4,932 KiB, authority unstripped 30,907,712 B / stripped 3,306,480 B, adapter 2,074,800 / 615,176 B, combined stripped 3,921,656 B, deps 64/70, hook strings absent |
| `./lab/run perf-court` | **PASS** | `perf-court-1798406120`: 25 paired trials/5 patterns; worst pooled/worst-trial frame p50 delta 213,997/229,888 ns, p99 delta 454,973/560,370 ns, input p99 483,528/510,647 ns, control p99 633,615/697,694 ns, 0 control errors, minima 2,757.28 frames/s and 25,429.01 control req/s |
| `./lab/run bench` | **PASS** | `bench-1798406115`: 17/17; arena `minflt=0`, allocations 5,200, retiring 0, snapshot bytes 384,000,000; idle budget PASS; known informational `split_cpu_budget_5pct=FAIL` overhead 18.8% (arena) unchanged |

- **Serial/focus matrix (`tests/surface_hierarchy.rs` + core/input tests in `test-1798406443`):**
  - Client B using client A's serial → `invalid_grab` code 0 on B; A's original serial
    remains valid and is consumed once; reused serial rejected; stale nonzero
    serial rejected; wrong second wl_seat object rejected; A continues normally.
  - Valid A grab gives topmost grabbing popup keyboard `enter`, repeat info,
    modifiers and key delivery while parent toplevel gets `leave`; outside
    click/Escape dismissal gives parent `enter` carrying the held key and the
    matching release; lock clears grab and keeps lock-only focus; worker kill
    during grab restores focus/held state and hierarchy; multiple popups
    (nested chain) route keyboard to topmost and pointer to topmost grabbing
    popup; existing grab tests use fresh clicks because serials are single-use.
- **Stacking oracle (`tests/surface_hierarchy.rs`):**
  - `place_below(parent)` child hidden under opaque parent; `place_above(parent)`
    visible above; sibling above/below reorder and crossing the parent boundary;
    pointer hits the correct visible layer; sync/desync commit and clipping
    retain parent-relative order; worker SIGKILL recovery restores exact pixels,
    order and pointer hits; destroy/retire removes child and preserves order.
- **Locked exhaustion matrix (`tests/surface_hierarchy.rs`):**
  - 31 retained layers (MAX_LAYERS=32) plus synchronized parent+child commit
    (2 layers) rejected atomically in unlocked, Engaging, Locked and Lost
    states; `rejected_commits` increments once per batch, commits unchanged,
    red/secure lock scene unchanged, zero partial layers; freeing one layer
    after unlock accepts the synchronized commit; Engaging blank stays black;
    snapshot-budget exhaustion under lock (budget 2×320×240×4 + 100×80×4 + 1024)
    keeps lock scene/live bytes/hidden/commits and yields empty scene after
    unlock with no partial layer.
- **Hidden-presenter liveness matrix (`nested-court-1798406121`):**
  - Two hide/show cycles via real parent workspace switch `1→2→1` + focus;
    hidden interval 2400 ms past the court's 2000 ms worker-stall interval and
    the 2000 ms informational hidden-detection interval; nine deterministic
    inner updates per cycle while hidden.
  - Cycle 0: epoch 1, worker PID 199, outer window preserved `55a890a57590`,
    `authority_idle_cpu_ticks=0`, `worker_idle_cpu_ticks=2`, 1.2 s idle window,
    authority RSS 13,960 KiB, worker RSS 20,668 KiB (growth 96 KiB),
    `pending_frames_max=1`, `coalesced=12`, shown outer matches latest inner
    byte-exact; cycle 1 same epoch/PID/window, hidden duration 2400 ms, worker
    idle ticks 1, `coalesced=19`, matches latest; no restart/epoch advance/
    window recreation.
  - Hidden real SIGKILL: old PID 199/epoch 1 → new PID 267/epoch 2, input
    source reattached, wall recovery 7,685 ms, latest inner frame restored
    byte-exact, inner connections/PIDs proof preserved, new outer window moved
    to workspace 1/focused and matched latest inner; no unbounded pending.
  - Parent `parent_visibility state=hidden/visible` logs show 2 s callback-only
    detection (buffer release observed while callback withheld), coalescing
    bounded to one pending frame and no failure/restart attempt.
- **Budgets/footprint:** authority **33,057/33,500 SLOC** (443 headroom; was
  32,726/33,500 at D112), `session/mod.rs` raw **6,624/6,700**, renderer
  **1,753/1,800**, nested presenter **1,199/1,200** (consolidated within
  unchanged ceiling; 1 SLOC headroom), adapter **1,599/1,600**, shim 753/800,
  deployment **37,608/38,000**; no ceiling raised and no code moved out of the
  trusted boundary; stripped authority **3,306,480 B**, combined deployment
  stripped **3,921,656 B**, ready RSS **4,948/6,144 KiB**, baseline 4,932 KiB,
  idle 0 ns/0 context switches, deps 64/70/125, hook strings absent.
- **Gaps / non-claims / NOT RUN:** synthetic QEMU TCG guest Hyprland 0.57.2 +
  llvmpipe/virtio-gpu + uinput/seatd only, no physical GPU/KMS/scanout/seat/
  logind and no parent-desktop security; hidden is induced by parent workspace
  switch, not every occlusion/minimize/unmap policy; idle CPU ticks are guest
  TCG regression observations, not hardware real-time claims; hidden detection
  is informational callback-progress heuristic (buffer release is not proof of
  presentation); no full GTK/Qt/Firefox/menu toolkit suite, no SSD titlebars,
  no layer-shell popups, no IME/Xwayland, no clipboard transfer (object graph
  only), no full Omarchy shell/IPC/LLM. Full 100k integrated/legacy suites
  **NOT RUN** (bounded 1,000/1,000 integrated smoke, faults 101/101 and the
  surface-hierarchy/nested courts are fresh evidence; recovery/epoch state
  machines unchanged, only presentation liveness/authority surface paths
  changed); compat-court **NOT RUN** (compat scripts/fixtures unchanged).

## Record: Stable session app_id parent hidden placement, hidden/visible SIGSTOP stall detection, atomic locked removal and serial provenance authorization (D117–D120, working tree on `59f5ce6`)

- **Scope changed:** `src/session/mod.rs` (neutral per-session `PIKES_SESSION_ID`
  at worker spawn; seat-binding tuple without separate input-serial ring;
  serial grant clearing on lock engage/Locked/Lost/unlock),
  `src/backend/nested_worker.rs` (bounded stable `pikes-<sid>` app_id),
  `src/backend/nested_court.rs` (parent rule hidden placement, repeated hidden
  kills without court move, hidden+visible SIGSTOP with old-worker SIGCONT),
  `src/core/input.rs` (bounded reusable `SerialGrant` provenance/authorization
  registry), `src/core/mod.rs` (`RetainCommits { layers, remove }` atomic
  validation/removal), `src/session/{surface,wayland}.rs` (locked removal
  atomicity, popup grab relation/provenance/lock invalidation),
  `src/supervisor.rs` (gate release requires live private `ctl.sock`),
  `lab/session-supervisor-fixture.sh` + `tests/{session_supervisor,integration,
  surface_hierarchy,common/surface}.rs`, `lab/budgets.env` (nested presenter
  measured revision 1,200→1,225). No new crate, daemon, protocol or subsystem.
- **D117 stable app_id / parent hidden placement:** authority passes neutral
  `PIKES_SESSION_ID=<authority_session_id>` to the worker (stable across worker
  epochs, independent of PID/epoch); nested worker derives bounded `pikes-<sid>`
  (≤16 hex chars of session id, max 22 bytes, fallback `pikes`; title `pikes`)
  and sets `xdg_toplevel.set_app_id`; no parent placement logic exists in the
  authority. Guest court installs the pinned parent Hyprland 0.57.2 rule via
  `hyprctl eval`: `hl.window_rule({ match = { class = "pikes-dff00bdcbc945f77" },
  workspace = "1 silent" })` and performs no window move in hidden paths.
- **D118 hidden/visible SIGSTOP:** normal authority IPC-completion/progress
  watchdog (production default 500 ms verified hostless; guest court bounded
  `--worker-stall-ms 2000` + `--worker-retire-grace-ms 15000` due QEMU TCG
  startup; 500 ms court attempt failed `restore_pause marker missing for paused
  replacement worker` in `nested-court-1798409948`). Parent callback inactivity
  remains informational only.
- **D119 locked hierarchy removal atomicity + serial provenance:**
  `RetainCommits { layers, remove }` validates layers/removals/duplicates/
  overlapping keys/lock keys/aggregate `MAX_LAYERS` (removals accounted) before
  mutation, removes retained tracking and releases old/removed snapshots only
  if unreferenced. Locked hierarchy passes `remove_keys` atomically with parent
  content layers (removals counted in `hidden_commits`/generation).
  `core/input.rs` registry `MAX_SERIAL_GRANTS=32`, single-use `SerialGrant`
  (serial, surface, connection, seat u32 token, provenance: user
  `PointerButtonPress`/`KeyboardKeyPress` vs non-authorizing `FocusEnter`/
  `Notification`), errors `Unknown`/`NotUserAction`/`WrongConnection`/
  `WrongSeat`/`TargetNotAuthorized`; popup grab requires same hierarchy root
  tree relation; lock engage/Locked/Lost/unlock, seat destroy and disconnect
  clear grants; reusable for future clipboard/agent target-bound input.
- **D120 early-exit race:** `release_authority_gate` could write `admit` after
  seeing `pre_admission` while a dying fixture/authority had no live control
  endpoint, racing the 20 ms probe. Fixed to release only when
  `<runtime-dir>/ctl.sock` exists as a socket (already required before
  publishing `pre_admission`); still re-checks child exit before `admit`;
  fail-closed ambiguity preserved. Added
  `authority-pre-admission-exit-delayed` fixture (marker, 0.3 s without ctl
  socket, exit) and deterministic process test.
- **Validation commands (all via `./lab/run`, fresh artifacts):**

| Command | Result | Fresh artifact / notes |
|---|---|---|
| `./lab/run doctor` | **PASS** | `doctor-1798410724` (bounded 4 GiB/0 swap/2 CPU/256 PID, isolation/pins) |
| `./lab/run fmt-fix` / `fmt` | **PASS** | `fmt-fix-1798410501`, `fmt-1798410503` |
| `./lab/run clippy` / feature clippy | **PASS** | `clippy-1798410504`; `shell-1798410512` (`--features nested-presenter,nested-court,lab-hooks --all-targets -D warnings`, `-j 2`) |
| `./lab/run test` | **PASS** | `test-1798410524`: **360 passed / 0 failed / 33 ignored** (39 targets; `surface_hierarchy` 18/18, `session_supervisor` 16/16, `integration` 23/23, `architecture_budget` 4/4) |
| `./lab/run faults` | **PASS** | `faults-1798410557`: **101/101 copy + 101/101 arena** |
| `./lab/run surface-hierarchy-court` | **PASS** | `surface-hierarchy-court-1798410564`: 8 cycles/8 worker-kill recoveries, epoch 9, fd 17/17, RSS max 8,584 KiB, hashes `a77215d608baad55`→`bac01ce6af5b545d` |
| `./lab/run app-court` / `wm-court` / `layer-court` / `lock-court` | **PASS** | 2/2 (`app-court-1798410568`), 2/2 (`wm-court-1798410569`), 2/2 (`layer-court-1798410569`), 4/4 (`lock-court-1798410570`) |
| `./lab/run fallback-court` / `omarchy-court` / `control-plane-court` / `lua-adapter-court` / `native-commands-court` | **PASS** | 7/7 (`fallback-court-1798410575`), 1/1 (`omarchy-court-1798410599`), 4/4 (`control-plane-court-1798410601`), 1/1 (`lua-adapter-court-1798410602`), 1/1 (`native-commands-court-1798410607`) |
| `./lab/run session-fallback-court` (repeat) | **PASS** | 13/13 twice (`session-fallback-court-1798410611`, `session-fallback-court-1798410620`) |
| `./lab/run nested-court --max-seconds 540` | **PASS** | `nested-court-1798410724`: seed 20261225, 29 screenshots, 70 transcript lines, guest wall 253 s; full existing matrix plus hidden-placement and SIGSTOP phases below |
| `./lab/run faults-extended --suite integrated --shards 10 --shard 0 --max-seconds 300` | **PASS** | `faults-extended-1798411146`: **10,000/10,000** bounded integrated shard, `forbidden_frames_total=0`, wall 39,385 ms; earlier 1,000/1,000 smoke `faults-extended-1798410645` (wall 4,552 ms) |
| `./lab/run drm-session-court --count 2 --max-seconds 300` | **PASS** | `drm-session-court-1798410632`: QEMU **TCG** guest VKMS/virtio-gpu writeback oracle 640×480 exact, count 2, recoveries 2, idle+submit boundaries, duplicate/stale completion faults released, kill-to-restored-verified 177–192 ms (avg 184 ms), `guest_qemu_tcg_not_native`; not physical GPU/R2/R3 |
| `./lab/run budget` | **PASS** | `budget-1798410659`: authority **33,247/33,500 SLOC** (253 headroom, 39 files; was 33,057), `session/mod.rs` raw 6,624/6,700, renderer 1,753/1,800, nested presenter **1,214/1,225**, adapter Rust 1,599/1,600 (bin 790 + protocol 809), shim 753/800, deployment **37,813/38,000** (33,247+1,753+1,214+1,599), lock 125, deps 64 normal/70 all, authority unstripped 30,958,936/32,000,000 B, stripped 3,313,376/3,407,872 B, deployment stripped 3,928,552/4,194,304 B, ready RSS 4,884/6,144 KiB, idle 0 ns/0 switches |
| `./lab/run footprint` | **PASS** | `footprint-1798410705`: baseline RSS 4,848 KiB, authority 30,958,936 / 3,313,376 B, adapter 2,074,800 / 615,176 B, combined stripped 3,928,552 B, deps 64/70, hook strings absent |
| `./lab/run perf-court` | **PASS** | `perf-court-1798410709`: 25 paired trials/5 patterns, 0 control errors; global minima 2,787.87 frames/s and 23,818.60 control req/s (target lines in console) |
| `./lab/run bench` | **PASS** | `bench-1798410715`: 17/17; idle budget PASS; arena `minflt=0`, allocations 5,200, retiring 0, snapshot bytes 384,000,000; existing informational `split_cpu_budget_5pct=FAIL` overhead 29.6% |

- **Hidden placement without `hyprctl` move matrix (`nested-court-1798410724`):**
  - Authority session id `dff00bdcbc945f77`, outer class/app_id
    `pikes-dff00bdcbc945f77`; parent rule
    `hl.window_rule({ match = { class = "pikes-dff00bdcbc945f77" }, workspace =
    "1 silent" })` installed with `hyprctl eval` (`hyprctl_eval=ok`).
  - Hidden crash kill while parent active workspace 2: old PID 199/epoch 1 →
    new PID 268/epoch 2, wall 11,378 ms, replacement on hidden workspace 1,
    active workspace 2, `focus_stolen=no`, `hyprctl_move_used=no`, preserved
    inner connections/PIDs, latest inner restored, continued input `g`.
  - Two repeated hidden placement kill cycles under the rule: 268/epoch 2 →
    290/epoch 3 wall 11,472 ms and 290/3 → 313/4 wall 11,441 ms; both
    `hidden_workspace=1`, `active_workspace_during_recovery=2`,
    `focus_stolen=no`, `visible_workspace_entry=no`, `hyprctl_move_used=no`,
    stable app_id, preserved connections/PIDs, byte-exact outer matches inner,
    continued input `h`/`l`.
- **Genuine SIGSTOP stall matrix (`nested-court-1798410724` + `test-1798410524`):**
  - Hidden SIGSTOP: PID 313/epoch 4 → 338/epoch 5; `detect_us=2,002,604`
    (court bounded 2000 ms watchdog), wall 2,277 ms, first verified frame
    2,519 ms; hidden workspace 1/active 2; no focus steal; no `hyprctl` move;
    inner connections/PIDs preserved; latest outer matches inner; old worker
    `SIGCONT` after replacement `old_sigcont_stale_rejected=true`,
    `old_sigcont_terminated=false`, `old_worker_cannot_publish=yes`; continued
    input `j`.
  - Visible SIGSTOP: PID 338/epoch 5 → 360/epoch 6; `detect_us=2,002,420`, wall
    2,282 ms, first verified frame 4,839 ms; workspace 1/active 1;
    `old_sigcont_stale_rejected=false`, `old_sigcont_terminated=true`,
    `old_worker_cannot_publish=yes`; inner preserved, latest outer matches inner,
    continued input `k`.
  - Hostless production default timeout test
    `worker_sigstop_stall_is_detected_at_default_timeout_and_recovers` passes
    in `test-1798410524` (500 ms default, detected within 300 ms..3 s, old
    worker fence/SIGCONT safety); parent callback inactivity alone never stalled
    or restarted the worker.
- **Locked removal atomicity matrix (`tests/surface_hierarchy.rs` in `test-1798410524`):**
  - `locked_hierarchy_removal_releases_child_and_never_resurrects`: in
    `Locked`, `Engaging`, `Lost`, and recovering (`restore_pause`) states a
    synchronized child unmap plus parent content commit is one `RetainCommits`
    transaction; child snapshot/live bytes drop and snapshot count decreases,
    callbacks complete, secure/lock scene and commit counters stay intact, no
    partial acceptance, worker recovery preserves the consistent scene, after
    unlock the child is absent and a fresh recommit brings it back; no protocol
    errors.
- **Serial provenance/relation/lock matrix (`tests/surface_hierarchy.rs` in `test-1798410524`):**
  - Keyboard user-action serial accepted for popup grab and still accepted
    after worker kill/recovery; keyboard focus-enter and pointer focus-enter
    serials rejected; same-client unrelated toplevel serial rejected;
    descendant subsurface serial of the popup parent accepted; pre-lock serial
    rejected after lock/unlock (lock engage/Locked/Lost/unlock clear grants);
    cross-client, wrong-seat, reused, stale/unknown cases rejected on offending
    popup only; `core/input.rs` unit test covers provenance/owner/seat/target/
    single-use/clear.
- **Early-exit fallback analysis/fix:** previous `release_authority_gate` could
  write `admit` after observing `pre_admission` even when the dying fixture had
  no live `ctl.sock`, racing the 20 ms probe. Fix requires `<runtime-dir>/ctl.sock`
  to exist as a socket before writing `admit` and still re-checks child exit;
  delayed pre-admission fixture writes only the marker, sleeps 0.3 s without a
  control socket, then exits, and the new process regression asserts
  deterministic pre-admission unreleased fallback (`no admit/admitted`,
  `startup_fallback_proof=pre_admission_unreleased`). External Mousepad
  segfault remains open/unreproduced and unverified.
- **Budgets/footprint:** authority **33,247/33,500 SLOC** (253 headroom; was
  33,057; ceiling unchanged), `session/mod.rs` raw **6,624/6,700**, renderer
  **1,753/1,800**, nested presenter **1,214/1,225** (sole deliberate measured
  revision 1,200→1,225 for +15 SLOC bounded stable app_id derivation; 11
  headroom), adapter Rust **1,599/1,600**, shim 753/800, deployment
  **37,813/38,000**; stripped authority **3,313,376 B**, combined deployment
  stripped **3,928,552 B**, ready RSS **4,884/6,144 KiB**, baseline 4,848 KiB,
  idle 0 ns/0 switches, deps 64/70/125, hook strings absent; no code moved out
  of the trusted boundary or excluded to game counters.
- **Gaps / non-claims / NOT RUN:** synthetic QEMU TCG guest Hyprland 0.57.2 +
  llvmpipe/virtio-gpu + uinput/seatd only; no physical GPU/KMS/scanout/seat/
  logind, no parent-desktop security; parent placement rule is parent-specific
  synthetic guest evidence (Pikes implements no window rules/placement logic);
  guest stall watchdog is bounded to 2 s for TCG startup while production
  default 500 ms is verified hostless only; hidden is induced by parent
  workspace switch, not all occlusion/minimize/unmap policies; no full
  GTK/Qt/Firefox/menu toolkit suite, no SSD titlebars, no layer-shell popups,
  no IME/Xwayland, no clipboard transfer (object graph only; authorization
  registry pending future use), no full Omarchy shell/IPC/LLM. Full 100k
  integrated/legacy suites **NOT RUN** (fresh bounded 10,000/10,000 integrated
  shard `faults-extended-1798411146`, 1,000/1,000 smoke
  `faults-extended-1798410645`, faults 101/101, courts fresh; last full 100k
  pass was at `0860a22`); compat-court **NOT RUN** (compat scripts/fixtures
  unchanged). External Mousepad segfault reported out-of-band remains
  open/unreproduced.

## Record: D121–D123 lean clipboard/primary selection mediation and minimal server-side decoration negotiation (fresh bounded lab)

Working tree on `93ba4d3` (fresh artifacts under `lab/artifacts/`; all commands
run only through `./lab/run` inside the bounded Docker image
`pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell`, uid 1000, 4 GiB RAM,
0 swap, 2 CPUs, 256 PIDs, offline/unprivileged, no host devices).

- **Commands/results (fresh):**
  - `./lab/run doctor` earlier fresh `doctor-1798411340` PASS (pinned image
    verified; no source/fixture change since).
  - `./lab/run fmt-fix` (`fmt-fix-1798412550`, exit 0); final
    `./lab/run fmt` (`fmt-1798413236`, exit 0), `./lab/run clippy`
    (`clippy-1798413238`, exit 0), feature clippy `./lab/run shell -- cargo
    clippy --locked --offline --features
    nested-presenter,nested-court,lab-hooks --all-targets -j 2 -- -D warnings`
    (`shell-1798412561`, exit 0).
  - `./lab/run test` `test-1798413239` exit 0: **370 passed, 0 failed, 34
    ignored** (`surface_hierarchy` 20/20 including the three new decoration
    tests; new `clipboard_selection` 8/8).
  - `./lab/run faults` `faults-1798412609`: **copy 101/101 PASS, arena 101/101
    PASS** (detect p95 2,289/2,302 us; kill-to-verified p50 2 ms, p99 27 ms).
  - Courts all PASS: `surface-hierarchy-court-1798412611`
    (`decoration_mode=server_side`, cycles=8, worker_kill_recoveries=8,
    fd 17..17, rss_max 8,720 KiB, 50 ms); `clipboard-court-1798412611` (see
    matrix below); `app-court-1798412613` (foot, `foot_log_fatal=none`);
    `wm-court-1798412614`; `layer-court-1798412615`;
    `lock-court-1798412615` (4/4); `fallback-court-1798412621` (7/7);
    `omarchy-court-1798412646`; `session-fallback-court-1798412648` (13/13);
    `control-plane-court-1798412657` (4/4);
    `lua-adapter-court-1798412659`; `native-commands-court-1798412664`.
  - Bounded integrated suites: `./lab/run faults-extended --suite integrated
    --shards 100 --shard 0 --max-seconds 300` `faults-extended-1798412704`
    1,000/1,000 PASS (`forbidden_frames_total=0`, `stale_observed=0`,
    `dup_observed=0`, 4,534 ms); `--shards 10 --shard 0 --max-seconds 600`
    `faults-extended-1798412715` 10,000/10,000 PASS (`forbidden_frames_total=0`,
    39,667 ms).
  - Guest/TCG: `./lab/run drm-session-court --count 2 --max-seconds 300`
    `drm-session-court-1798412758` PASS (label `guest_qemu_tcg_not_native`,
    seed 20261225, scope synthetic/guest-vkms/writeback-oracle-640x480,
    kill-to-restored-verified n=2 min=177/avg=184/max=192 ms,
    b-commit-to-verified min=88/avg=93/max=98 ms; not physical GPU).
    `./lab/run nested-court --max-seconds 600` `nested-court-1798412773`
    PASS (263 s; inner lock/worker-kill/recovery/input transcript unchanged).
  - Compatibility reference/probe (fresh before docs): guest
    `compat-court-1798412376` result=RAN (`fallback_hyprland_env_verified=yes`,
    pinned Hyprland 0.57.2) and Pikes `compat-court-1798412478` PASS
    (`wayland_info_lines=34`, `observation=measured`, dwindle geometry rows
    unchanged). `compat-image` unchanged (no package added).
  - Budget/performance/footprint: `./lab/run budget` `budget-1798412667`
    PASS (`budget_verdict=PASS`, authority ready RSS 4,872/6,144 KiB, idle
    0 ns/0 switches, arena minflt 0, perf targets ok); `./lab/run perf-court`
    `perf-court-1798412692` PASS; `./lab/run bench` `bench-1798412694`
    17/17 PASS; `./lab/run footprint` `footprint-1798412699`
    `budget_verdict=yes` (unstripped authority 31,749,224/32,000,000 B,
    stripped authority **3,432,880/3,584,000 B**, adapter unstripped
    2,074,800/2,500,000, stripped 615,176/1,048,576, combined stripped
    **4,048,056/4,194,304 B**, deps 64 normal/70 all, baseline RSS 4,796 KiB,
    hook strings absent).
- **Clipboard/primary selection security/transfer/lock/recovery matrix
  (`tests/clipboard_selection.rs`, `clipboard-court-1798412611`):**
  - Deterministic real wayland-client SHM/source/receiver fd transfer: text and
    binary mime (e.g. `application/octet-stream` / image mime) byte-exact via
    receiver-provided pipe; authority never reads/copies/logs payload; primary
    selection transfer likewise via `zwp_primary_selection_*`.
  - `set_selection` serial authorization: user keyboard/pointer press serial
    on the bound seat with keyboard focus accepted once; focus-enter,
    notification, wrong-client, wrong-seat, reused, unknown and unfocused
    serials rejected silently without changing selection or consuming another
    client's grant.
  - Focus semantics: only focused connection's device receives
    `data_offer`/`offer` + `selection`; focus change sends `selection(NULL)`
    to old focus and offers to new focus; old source ownership retained;
    focus-less clients receive no offers; stale offers closed on receiver use
    after destruction/focus loss.
  - Source destroy/replacement/cancel: explicit source destroy removes
    ownership/offers without cancel; replacement cancels previous source;
    source client disconnect removes ownership; receiver from destroyed source
    fails cleanly (fd closed, no panic/block). DnD `start_drag` clean no-op,
    no client termination; invalid action mask posts `invalid_action_mask`.
  - Lock: lock engage cancels all owners (`cancelled`), clears offers and
    shows `selection(NULL)` to every device including lock surfaces; locked
    `set_selection` rejected; ordinary content not disclosed during
    engaging/locked/lost/recovering; after authenticated unlock pre-lock
    ownership is cleared (deterministic fail-closed) and fresh user action
    required. `clipboard-court` reports `lock_isolation=cleared`.
  - Session/worker: auth authority session selection state never persisted
    across restart/fresh session; renderer worker `SIGKILL` and replacement
    preserves source ownership/offers and transfers on the original accepted
    connections. Court: cycles=8, transfers=32, worker_kill_recoveries=8,
    epoch=9, bytes=904, FD 19..33, max RSS 8,748 KiB, 97 ms.
  - Bounds: 64 sources/64 devices global, 16 sources/8 devices per connection,
    64 mimes, ≤256 bytes/mime, ≤4096 bytes total, printable ASCII; hostile
    mime/source floods ignored without authority panic/block; excess objects
    untracked. `real_app_clipboard=untested` (pinned image has no
    `wl-copy`/`wl-paste`/`wl-clipboard`; not added).
- **Decoration negotiation/reference/pixel matrix (D122):**
  - Policy: `zxdg_decoration_manager_v1` v1 always answers `server_side`
    (mode 2) for regular toplevels; `get_toplevel_decoration` emits
    `configure(2)` immediately; duplicate → `already_constructed` (1);
    committed/mapped buffer → `unconfigured_buffer` (0); invalid mode →
    `invalid_mode` (2); orphaned toplevel → `orphaned` (3); decoration
    configure deduplicated; `set_mode`/`unset_mode` on already-configured
    toplevel emit `xdg_surface.configure` with a new serial; valid clients
    never terminated. Border ring is compositor-owned only (existing
    `WmConfig` gaps/border ring in `--wm`, none in unmanaged); no titlebar/
    toolkit; fullscreen suppresses border and takes full output geometry.
  - Pixel oracle (`tests/surface_hierarchy.rs`): configured gaps 5/10, border
    2, active `33ccff`, inactive `595959`; single tiled, two tiled
    active/inactive, floating over tiled, fullscreen full-output no border
    verified against expected solid scene with borders; `surface_hierarchy`
    20/20.
  - Pinned Hyprland 0.57.2 reference (guest `compat-court-1798412376`):
    source `XDGDecoration.cpp` returns SERVER_SIDE for default/request/release;
    minimal config (`defaultdec_*`) and pinned Omarchy config (`omarchydec_*`)
    with `wmprobe observe|client|server|unset` all start `decoration 2`;
    `client` request yields another `decoration 2` configure; `server`/`unset`
    yield no extra decoration configure; no `xdg_surface.configure` solely
    from set/unset in these probes; Hyprland advertises decoration manager
    version 2, Pikes v1. Pikes `compat-court-1798412478`
    (`pikes_decoration_*`): all four modes start `decoration 2`, and
    set/unset emit `xdg-configure` after the initial configure (deliberate
    protocol-response ordering difference documented in §41/D122).
- **Budget numbers (fresh):** authority **34,162/34,800 SLOC** in 40 files
  (638 headroom; was 33,247/33,500; `src/session/selection.rs` 978 SLOC,
  `wayland.rs` 2,596), `session/mod.rs` raw **6,634/6,700** (unchanged
  ceiling), `control.rs` 2,563/2,650, `control_presentation.rs` 416/475,
  `control_plane.rs` 1,962/1,980, `control_cli.rs` 790/820, renderer
  **1,753/1,800**, nested presenter **1,214/1,225**, adapter Rust
  **1,599/1,600**, shim 753/800, deployment **38,728/39,500**; stripped
  authority **3,432,880/3,584,000 B**, unstripped 31,749,224/32,000,000 B,
  combined stripped **4,048,056/4,194,304 B**, adapter 2,074,800/2,500,000
  and 615,176/1,048,576, deps 64/70, ready RSS 4,872/6,144 KiB (budget) and
  baseline 4,796 KiB (footprint), idle 0 ns/0 switches, arena minflt 0. No
  unrelated ceiling raised; no code moved out/excluded (D123).
- **Gaps / non-claims / NOT RUN:** no clipboard history/sync/AI/manager, no
  DnD, no payload storage/logging; no real-app clipboard utility evidence
  (`wl-clipboard` absent from pinned image; not added; differential
  `behavior.clipboard.transfer` remains OPEN); no SSD titlebar/widget
  toolkit, no GTK/Qt/Quickshell decoration toolkit suite, no Xwayland; no
  physical GPU/DRM/KMS/scanout/seat/logind/VT, no Omarchy shell/IPC/LLM;
  guest reference/TCG evidence is synthetic QEMU TCG + llvmpipe, not physical
  hardware. Full 100,000 integrated suite **NOT RUN** (authority
  protocol/serial/lock materially changed, so fresh bounded 1,000 and 10,000
  integrated shards were run instead; last full 100k pass at `0860a22`).
  `compat-behavior` remains OPEN (no wl-clipboard; other rows unimplemented).

## Record: D124–D127 real wl-clipboard compatibility, data-control, empty-selection state and offer lifetime (fresh bounded lab)

Working tree on `ce6fde6` with the clipboard compatibility change; all commands
run only through `./lab/run` inside the bounded Docker lab (uid 1000, 4 GiB RAM,
0 swap, 2 CPUs, 256 PIDs, offline/unprivileged execution; no host devices,
no Python). Artifacts are fresh under `lab/artifacts/`.

- **Image pins (bounded network phase):** `./lab/run image` added pinned Arch
  `wl-clipboard` (`1:2.3.0-1`, banner `wl-clipboard 2.3.0`, 359-package
  `lab/image-packages.lock` sha256
  `cf8288e75b5f095abe34ffd7097899951b8efaa534c06416fb87edf28c314f2d`):
  primary tag `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell-wlclipboard`,
  image id `sha256:bb5a270ec4286621e8ffee5c33c520d7f9fe4ceb0984e5cd10ca39e74ed4a139`.
  `./lab/run compat-image --force` (`compat-image-1798419323`) rebuilt the
  compat layer from the new base: tag
  `...-wlclipboard-compat-hyprland0.57.2`, id
  `sha256:c0bba3291b3d15721bec598f72b3acb9a74143533d7db5ded2c75beaa414b3dd`,
  hyprland 0.57.2-5; `lab/manifest.env`, `lab/image.lock`,
  `lab/image-packages.lock`, `lab/omarchy.lock`, `lab/hyprland.lock` updated;
  no Python package. `./lab/run doctor` fresh `doctor-1798420406` PASS
  (`wl-clipboard=1:2.3.0-1 banner=wl-clipboard 2.3.0`, image lock match, all
  bounded/no-host checks PASS).
- **Commands/results (fresh):**
  - `./lab/run fmt-fix` (`fmt-fix-1798419374` exit 0), final `./lab/run fmt`
    (`fmt-1798420390`/`fmt-1798420392` exit 0), `./lab/run clippy`
    (`clippy-1798420394` exit 0), feature clippy `./lab/run shell -- cargo
    clippy --locked --offline --features nested-presenter,nested-court,lab-hooks
    --all-targets -j 2 -- -D warnings` (`shell-1798420395` exit 0).
  - `./lab/run test` `test-1798420618` exit 0: **376 passed, 0 failed, 34
    ignored** (`clipboard_selection` 12/12, `clipboard_tools` 2/2; prior
    D121 baseline 370/34).
  - `./lab/run clipboard-court` `clipboard-court-1798420019` PASS (software
    headless): cycles=8, transfers=32, worker_kill_recoveries=9, epoch=10,
    bytes=904, FD 16..36, max RSS 9,676 KiB, elapsed 2,500 ms,
    `lock_isolation=cleared`, `lock_inflight_fd_boundary=yes`,
    `wl_clipboard_version=wl-clipboard_2.3.0`,
    `wl_clipboard_roundtrip=ok`, `wl_clipboard_clear_no_hang=ok`,
    `wl_clipboard_watch=ok`, `wl_clipboard_legacy_focus=ok`,
    `data_control_protocols=wlr_v2+ext_v1`, `data_control_authorized=yes`,
    `data_control_unauthorized_rejected=yes`, `empty_selection_state=yes`,
    `legacy_focus_enter=yes`, `offer_cap=128`, `offer_over_cap_denied=12`,
    `offer_late_destroy_safe=yes`, `offer_resumed=yes`,
    `fresh_session_isolated=yes`, `real_app_clipboard=wl-copy+wl-paste+watch_court`.
  - `./lab/run faults` `faults-1798420022`: **copy 101/101 PASS, arena 101/101
    PASS** (kill-to-verified p50 2 ms, p99 28 ms; arena RSS delta 4 KiB,
    copy 72 KiB; copy FD 15..15).
  - Courts (fresh, all PASS): `surface-hierarchy-court-1798420031`
    (`decoration_mode=server_side`), `app-court-1798420031`,
    `wm-court-1798420032`, `layer-court-1798420032`,
    `lock-court-1798420033` (4/4), `fallback-court-1798420039` (7/7),
    `omarchy-court-1798420062`, `session-fallback-court-1798420064` (13/13),
    `control-plane-court-1798420073` (4/4),
    `lua-adapter-court-1798420074`, `native-commands-court-1798420080`.
  - Guest nested QEMU TCG court `./lab/run nested-court --max-seconds 600`
    `nested-court-1798419486` PASS (guest_wall 263 s; synthetic parent
    Hyprland 0.57.2 + virtio-gpu/llvmpipe + uinput/seatd; not physical
    GPU/input). Runtime manifest `wl_clipboard_version=1:2.3.0-1`,
    `wl_clipboard_banner=wl-clipboard 2.3.0`, `wl_copy_staged=yes`,
    `wl_paste_staged=yes`; guest transcript `wl_clipboard_phase
    data_control=wlr_v2+ext_v1 allowlist=wl-copy,wl-paste oracle=exact
    second_transfer=exact clear_no_hang=yes watch=nil+data+nil
    worker_recovery=yes`; existing lock/parent-close/escape/lua phases
    unchanged.
  - Reference/compat: `compat-court-1798420087` guest result=RAN
    (`fallback_hyprland_env_verified=yes`, pinned Hyprland 0.57.2 on virtio-gpu
    TCG) and `compat-court-1798420174` Pikes PASS (`wayland_info_lines=34`,
    default data-control globals omitted, dwindle geometry rows unchanged);
    `compat-behavior-1798420084` OPEN (9 OPEN / 0 PASS; `wl-paste=yes`,
    `wl-copy=yes`, `hyprsunset=no`; clipboard row reason updated honestly to
    isolated real-utility proof with stock Omarchy plugin/shell not executed);
    `compat-gate --self-test` `compat-gate-1798420086` PASS.
  - Guest DRM session court `./lab/run drm-session-court --count 2
    --max-seconds 300` `drm-session-court-1798420444` PASS (label
    `guest_qemu_tcg_not_native`, seed 20261225, synthetic VKMS/virtio-gpu
    writeback oracle 640x480; kill-to-restored n=2 min/avg/max
    177/184/192 ms, b-commit-to-verified 81/87/94 ms; not physical GPU).
  - Budget/footprint/performance: `./lab/run budget` `budget-1798420238` PASS
    (`budget_verdict=PASS`, ready RSS 5,148/6,144 KiB, idle 0 ns/0 switches,
    arena minflt 0, perf targets ok); `./lab/run footprint-1798420248`
    `budget_verdict=yes`; `./lab/run perf-court` `perf-court-1798420252` PASS;
    `./lab/run bench` `bench-1798420266` 17/17 PASS (an earlier fresh run
    `bench-1798420254` transiently failed `workload2_multi_client_pipelined`
    with 32 unexpected rejects and passed on clean rerun; no clipboard path is
    involved and the existing `split_cpu_budget_5pct` informational line reports
    the known ~16% arena-vs-monolithic overhead without failing the gate).
  - Bounded integrated suites: `faults-extended-1798420274` (integrated,
    shards 100, shard 0, --max-seconds 300) **1,000/1,000 PASS**
    (forbidden_frames_total=0, wall 4,570 ms); `faults-extended-1798420285`
    (shards 10, shard 0, --max-seconds 600) **10,000/10,000 PASS**
    (forbidden_frames_total=0, stale/dup observed 0, wall 39,425 ms). Full
    100,000 integrated suite **NOT RUN** (clipboard selection/offer/security
    state changed, but the recovery/epoch state machine itself was not
    materially changed; bounded 1,000 and 10,000 shards were run instead; last
    full 100k pass at `0860a22`).
- **Real wl-clipboard court scope:** installed `wl-clipboard 1:2.3.0-1`
  (`/usr/bin/wl-copy`/`wl-paste`, also present in `/usr/sbin`); archived Omarchy sparse fixture audit
  shows `Clipboard.qml:453,465` uses `wl-paste --type text|image --watch
  capture.sh ...`, `capture.sh:32` uses `wl-paste --list-types`, and
  `persist.sh:10,17,24` uses `wl-paste --list-types`/`wl-copy`; no direct
  stock-shell data-control client beyond wl-clipboard was observed. Real
  regression: `printf '%s' "pikes-clipboard-oracle" | timeout 5s wl-copy
  --type text/plain`; `timeout 5s wl-paste --no-newline` exact match;
  second transfer/`--type` replacement exact; `wl-copy --clear`; `wl-paste`
  exits not 124 and empty; worker SIGKILL/restart preserves ownership;
  `wl-paste --watch` logs initial nil, data one, data two, clear nil;
  legacy path without data-control works through the focused keyboard-enter
  clipboard grant, while `wl-paste --watch` fails explicitly (not timeout)
  because no data-control global is advertised. Executed in both the bounded
  container software-headless session (`tests/clipboard_tools.rs`,
  `clipboard_court`) and the QEMU TCG guest (`nested_court`).
- **Clipboard/primary/data-control/security matrix:** deterministic real
  Wayland clients cover text/binary/primary fd transfer, focus offers/clear,
  empty-selection focus notification state machine, scoped keyboard
  focus-enter grants (focused client/seat only, single-use, stale/focus-loss/
  unfocused/pointer/locked rejected, popup strict user-action preserved),
  data-control wlr v2 + ext v1 authorized/un-authorized/default-omitted,
  hostile 140-cycle offer cap (128 per connection/512 global, 12 deferred,
  FD/RSS bounded, double proxy destroy safe, capacity resumes, disconnect
  cleanup then fresh client offer), in-flight fd survives lock while new
  offers/receives/ownership are rejected and post-unlock requires fresh user
  action. Authority reads no payload bytes and logs none; no history/sync/AI;
  DnD remains a clean no-op (`start_drag`).
- **Budget numbers (fresh):** authority **34,959/35,600 SLOC** in 40 files
  (641 headroom; `session/selection.rs` 1,700; `wayland.rs` 2,611;
  `session/mod.rs` raw 6,650/6,700), renderer 1,753/1,800, nested presenter
  1,214/1,225, adapter Rust 1,599/1,600, shim 753/800, deployment
  **39,525/40,300**; stripped authority **3,535,976/3,584,000 B**, unstripped
  **32,242,368/33,500,000 B** (deliberate measured revision 32,000,000→
  33,500,000), combined deployment stripped **4,151,152/4,194,304 B**, adapter
  2,074,800/2,500,000 B and 615,176/1,048,576 B, deps 64 normal / 70 all / 125
  lock packages, ready RSS 5,148/6,144 KiB (budget) and baseline 4,860 KiB
  (footprint), idle 0 ns/0 switches, arena minflt 0, hook strings absent.
  D127 records the deliberate measured ceilings; unrelated ceilings unchanged.
- **Gaps / non-claims / NOT RUN:** no clipboard history/sync/AI/manager, no
  DnD, no payload memory/logging; no stock Omarchy clipboard plugin/Quickshell
  shell execution (differential `behavior.clipboard.transfer` remains OPEN);
  real utility compatibility is limited to pinned `wl-clipboard 2.3.0` in
  isolated Pikes sessions (container + guest); live unmodified apps beyond
  foot/waybar/quickshell-slice are not exercised; no physical GPU/DRM/KMS/
  scanout/seat/logind/VT, no host input, no Xwayland, no LLM; guest evidence is
  synthetic QEMU TCG + llvmpipe/virtio-gpu/VKMS. Data-control trusted-client
  policy is an executable/uid allowlist, not a sandbox against a compromised
  same-uid allowlisted binary. Full 100k integrated suite and older legacy
  200k suites NOT RUN.

## Record: D128–D130 data-control per-client visibility, offer exhaustion recovery and authorized worker-materialized window capture (fresh bounded lab)

Working tree on `c95c59a` with the clipboard-refinement and capture change.
All commands run only through `./lab/run` inside the bounded Docker lab
(uid 1000, 4 GiB RAM, 0 swap, 2 CPUs, 256 PIDs, offline/unprivileged execution;
no host devices, no Python). Artifacts are fresh under `lab/artifacts/`.

- **Environment:** `./lab/run doctor` `doctor-1798457508` PASS (Docker 29.1.5,
  cgroup v2 limits verified, pinned image
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell-wlclipboard`
  `sha256:bb5a270ec4286621e8ffee5c33c520d7f9fe4ceb0984e5cd10ca39e74ed4a139`
  matches `lab/image.lock`, rustc 1.100.1, foot 1.29.0, wl-clipboard 2.3.0,
  Lua 5.5.1, quickshell 0.3.2, waybar 0.16.0, no `/dev/kvm` → QEMU TCG only).
- **Commands/results (fresh):**
  - Formatting/clippy: `fmt-fix-1798456765` exit 0, `fmt-1798456775` exit 0,
    `clippy-1798456777` exit 0, feature clippy `shell-1798456787`
    (`accelerated-gl`, `nested-presenter`, `nested-court`, `drm-session-court`,
    `lock-fixture` + `lab-hooks`, all-targets `-D warnings`) exit 0,
    `seam-1798457367` PASS, `gl-seam-1798457385` 6/6 PASS (software-GL
    llvmpipe nested contract; `gl-faults` 101 recoveries PASS, no hardware
    scanout, R2/R3 not advertised).
  - Focused capture: `shell-1798456768` `capture_window` **8/8 PASS**;
    `shell-1798457462` accelerated feature test **1/1 PASS**
    (`capture_unavailable` + `freshness=unavailable`, worker phase remains
    running).
  - Full default suite `./lab/run test` `test-1798456846` exit 0: **385
    passed, 0 failed, 35 ignored** (prior D124–D127 baseline 376/34;
    `clipboard_selection` 13/13, `clipboard_tools` 2/2, `capture_window`
    8/8; new ignored `capture_court` makes 35 ignored).
  - `./lab/run faults` `faults-1798456904`: **copy 101/101 PASS, arena
    101/101 PASS** (kill-to-verified p50/p99 2/27–28 ms; arena RSS delta
    8 KiB, FD 15..15).
  - `./lab/run clipboard-court` `clipboard-court-1798456906` PASS:
    cycles=8 transfers=32 worker_kill_recoveries=9 epoch=10 bytes=904
    FD 16..36 RSS max 9,752 KiB elapsed 1,477 ms lock_isolation=cleared
    lock_inflight_fd_boundary=yes wl_clipboard_version=wl-clipboard_2.3.0
    wl_clipboard_roundtrip=ok wl_clipboard_clear_no_hang=ok
    wl_clipboard_watch=ok wl_clipboard_legacy_focus=ok
    data_control_protocols=wlr_v2+ext_v1 data_control_authorized=yes
    data_control_per_client_visibility=yes data_control_unauthorized_rejected=yes
    empty_selection_state=yes legacy_focus_enter=yes offer_cap=128
    offer_over_cap_cleared=1 offer_over_cap_suppressed=11
    offer_late_destroy_safe=yes offer_resumed=yes fresh_session_isolated=yes
    real_app_clipboard=wl-copy+wl-paste+watch_court.
  - `./lab/run capture-court` `capture-court-1798456908` PASS:
    backend=software-headless protocol_version=4 format=ppm_p6 hash=fnv1a64
    layers=4 hierarchy_oracle=exact unrelated_floating_window=excluded
    top_panel=excluded hidden_workspace=yes
    content_generation=changed_on_commit stable_on_layout
    geometry_generation=layout_generation freshness=fresh_worker/unavailable
    materializer=presentation_worker fd_mode=scm_rights
    authorization=default_deny+capability_scoped cli_output=mode0600+hash_verified
    worker_failure=unavailable_then_recovery lock=engaging/locked/unlocked/lost_rejected
    no_pixel_log=status+diagnose+journal+events captured_hashes=3.
  - Courts (all fresh PASS): `surface-hierarchy-court-1798456908`
    (`decoration_mode=server_side`, cycles=8 recoveries=8 fd 17..17 RSS
    9,012 KiB), `app-court-1798456908`, `wm-court-1798456909`,
    `layer-court-1798456910`, `lock-court-1798456910` (4/4),
    `fallback-court-1798456916` (7/7), `omarchy-court-1798456940`,
    `session-fallback-court-1798456942`, `control-plane-court-1798456951`
    (4/4), `lua-adapter-court-1798456952`, `native-commands-court-1798456957`.
  - Budget/footprint/performance: `./lab/run budget` `budget-1798456960`
    `budget_verdict=PASS` (ready RSS 4,972/6,144 KiB, idle 0 ns / 0 context
    switches, arena minflt 0, all source/dependency/binary/perf checks ok);
    `./lab/run footprint` `footprint-1798457003` `budget_verdict=yes`
    (authority unstripped 32,965,072/33,500,000 B, stripped
    3,635,760/3,680,000 B; deployment stripped 4,250,936/4,300,000 B;
    adapter 2,074,800/2,500,000 B and 615,176/1,048,576 B; baseline RSS
    5,076/6,144 KiB; deps 64 normal/70 all; hook strings absent);
    `./lab/run perf-court` `perf-court-1798457003` PASS (25 trials, 5
    patterns, `control_errors=0`, all target checks ok); `./lab/run bench`
    `bench-1798457005` 17/17 PASS (same-backend parity checks all 1).
  - Bounded integrated recoveries: `./lab/run faults-extended --suite
    integrated --shards 100 --shard 0 --max-seconds 300`
    `faults-extended-1798457025` **1,000/1,000 PASS** wall 4,607 ms;
    `--shards 10 --shard 0 --max-seconds 600` `faults-extended-1798457036`
    **10,000/10,000 PASS** wall 40,089 ms; both `forbidden_frames_total=0`.
    Full 100,000 integrated suite **NOT RUN** (authority selection/control/
    capture-lock guard changed, but the recovery/epoch state machine itself was
    not materially changed; bounded 1,000 and 10,000 shards were run; last full
    100k pass at `0860a22`).
  - Guest QEMU TCG: `./lab/run drm-session-court --count 2 --max-seconds 300`
    `drm-session-court-1798457076` PASS (TCG label
    `guest_qemu_tcg_not_native`, synthetic VKMS/writeback oracle 640×480,
    count=2 recoveries=2 verified_frames=5, `result=PASS`);
    `./lab/run nested-court --max-seconds 600` `nested-court-1798457087`
    PASS (synthetic parent Hyprland 0.57.2 + virtio-gpu/llvmpipe + uinput/seatd;
    `wl_clipboard_phase data_control=wlr_v2+ext_v1 allowlist=wl-copy,wl-paste
    oracle=exact second_transfer=exact clear_no_hang=yes
    watch=nil+data+nil worker_recovery=yes`; lock/presenter/Lua phases PASS).
    `compat-court` guest **SKIP (reason: image pins and package/Omarchy/
    Hyprland locks unchanged; only `lab/run` capture-court wiring/timeout was
    added, so no compat image layer change was needed)**.
- **Data-control visibility/trust/offer-exhaustion matrix (D128, §40):**
  unauthorized same-UID client (exe not in allowlist) sees no
  `wlr_data_control_manager_v1`/`ext_data_control_manager_v1` global in its
  registry; direct bind of the hidden global name raises a protocol error on
  that adversarial connection only, with no inert manager/events and no
  ordinary-client termination; legacy selection keeps working; bind-time auth
  retained as defense in depth. Authorized allowlisted `wl-copy`/`wl-paste`/
  `--watch` still work. Offer exhaustion across 4 connections/65 selection
  changes: 128/connection + 512 global cap, explicit `selection(NULL)` on first
  deferral/focus enter, duplicate NULL suppressed while still deferred
  (`offer_over_cap_cleared=1`, `offer_over_cap_suppressed=11`), compliant legacy
  focus switching exposes no stale selection, destroying offers frees budget
  and resumes a fresh offer/payload, still-capped connection remains explicitly
  empty, no client hang/termination. Documentation states same-UID executable
  allowlisting is not hostile same-UID isolation and is not reused unmodified
  for agent permissions.
- **Capture authorization/protocol/materialization/no-log matrix (D129, §42):**
  default-deny with no controller; input-only capability rejects capture
  `unauthorized`; capture capability succeeds; capability strings report
  `scoped_agent_permissions=explicit_trusted_controller_exe_capability_capture_only`,
  no delegated/agent identity, protocol v4/7 operations with capture-only
  unsupported additions; CLI writes mode-0600 PPM P6 whose bytes/hash match
  metadata and oracle. Target hierarchy oracle matches byte-exact PPM pixels
  for toplevel + inner/overflow subsurfaces + popup, window-local clipped to
  placed window geometry; unrelated floating window and top panel excluded;
  hidden workspace capture returns same content/oracle and advances geometry;
  geometry offsets/borders/gaps/fullscreen transitions advance
  `geometry_generation`/layout without changing content when pixels unchanged;
  unknown/destroyed/unmapped/subsurface/oversized (>1024) targets rejected
  without descriptors; null/zero/invalid ids rejected `invalid_request` or
  `invalid_target`; stale layout/session rejected; engaging/locked/lost
  reject `locked`; recovering worker and pending worker failure return
  canonical `capture_unavailable` + `freshness=unavailable` with no
  fd/image_hash; lock engagement while pending fails closed with unavailable
  and no pixels; replacement worker restores scene and fresh capture succeeds
  with new `worker_epoch`; GPU feature-gated worker returns honest
  `capture_unavailable` with running phase preserved. Authority validates PPM
  header/size and streaming FNV-1a64 over the worker-written file without
  logging pixels; journal/events record only outcome/window_id/width/height;
  `assert_no_pixel_leak` verifies no `P6\n` bytes, `image_hash`/`image_bytes`
  metadata or captured hashes in status/diagnose/journal/events. Capture adds
  no authority image encoding/composition, no continuous service, and no new
  dependency/crate.
- **Budget numbers (fresh):** authority **36,528/37,200 SLOC** in 41 files
  (672 headroom; top `session/mod.rs` 5,447, `core/control.rs` 2,673,
  `session/wayland.rs` 2,611, `session/surface.rs` 2,496,
  `session/control_plane.rs` 1,993, `session/selection.rs` 1,762,
  `core/mod.rs` 1,652, `core/wm.rs` 1,621, `supervisor.rs` 1,404,
  `ipc.rs` 1,294, `session/status.rs` 1,123, `main.rs` 1,037),
  `session/mod.rs` raw **6,758/6,800**; focused `control.rs` 2,673/2,710,
  `control_presentation.rs` 430/475, `control_plane.rs` 1,993/2,020,
  `control_cli.rs` 934/960; renderer **1,943/1,980**, nested presenter
  1,214/1,225, adapter Rust 1,599/1,600, shim 753/800, deployment
  **41,284/42,100**; stripped authority **3,635,760/3,680,000 B**, unstripped
  **32,965,072/33,500,000 B**, combined deployment stripped
  **4,250,936/4,300,000 B**, adapter 2,074,800/2,500,000 B and
  615,176/1,048,576 B, deps 64 normal / 70 all / 125 lock packages,
  ready RSS 4,972/6,144 KiB (budget) and baseline 5,076/6,144 KiB
  (footprint), idle 0 ns/0 switches, arena minflt 0, hook strings absent.
  D130 records deliberate measured ceilings; unrelated ceilings unchanged;
  no code moved out of the trusted boundary or excluded.
- **Gaps / non-claims / NOT RUN:** no LLM/model/inference/automation framework
  or provider, no clipboard history/sync/AI/manager, no continuous screenshot
  service or screenshot watcher, no GPU-backed capture (honest
  `capture_unavailable`), no authority image encoder/graphics engine, no DnD,
  no stock Omarchy clipboard plugin/Quickshell shell execution (behavioral
  `clipboard.transfer` row remains OPEN), no full Omarchy shell/Hyprland IPC/
  Xwayland, no PAM/seat/logind/VT/physical GPU/DRM/KMS scanout or host input,
  synthetic QEMU TCG guest only. Same-UID executable allowlists for
  data-control/capture are local policy trust, not hostile same-UID isolation
  and not a general agent permission system. Full 100k integrated suite,
  older legacy 200k suites, compat-court guest (image pins unchanged) and
  physical-hardware evidence are NOT RUN; all other listed commands above ran
  fresh and PASS.

## Record: D131–D132 authorized target-bound input (second explicit agent primitive)

- **Scope:** protocol v5 adds the closed `input` operation over the existing
  `ctl.sock`/CLI/schema/journal/generation stack (no new IPC, crate, daemon or
  Python). Default-deny explicit trusted-controller executable
  `input` capability (`CONTROLLER_CAP_INPUT = 2`; `--trusted-agent-capture`
  remains capture-only), exact `expected_session_id`, optional
  layout/geometry generation, stable never-reused `window_id`, atomic closed
  actions (`pointer_move`, `pointer_click`, `pointer_axis`, `key` tap with
  temporary modifiers restored), authority-owned placement mapping/read-only
  hit-test/occlusion rejection, popup-grab and exclusive-layer focus
  semantics, WM shortcut bypass for agent taps, lock rejection/revocation at
  the authority dispatch root, worker-independent delivery during recovery,
  truthful `dispatched`/`accepted`/`consumed` status plus pre-dispatch
  `content_generation`/`geometry_generation`, bounded redacted `agent_input`
  journal/events (outcome/action kind/window_id only) and CLI input
  JSON/human/`text` convenience (bounded printable-ASCII US-keymap expansion).
  The 8-operation capabilities response renders 29,646 B, so
  `MAX_CAPABILITIES_BYTES` was deliberately revised 28 → 30 KiB (still below
  the 32 KiB global response cap); docs/tests/perf limits updated. During
  development focused tests caught a missing `input_generation` capabilities
  schema field and the 28 KiB overrun; both were fixed before the final runs.
- **Verification commands (all via `./lab/run`, serial, bounded):**
  - `./lab/run doctor` `doctor-1798459163` **PASS** (4 GiB RAM, 0 swap, 2 CPUs,
    256 PIDs, seccomp/no-privs, pinned image/rustc 1.100.1/Omarchy lock,
    net non-loopback 0, no Python).
  - `./lab/run fmt` `fmt-1798459042` **PASS**; `./lab/run clippy`
    `clippy-1798459046` **PASS**.
  - `./lab/run shell -- sh -c 'cd /pikes && for t in control_plane
    agent_input capture_window architecture_budget authority_boundary; do
    cargo test --locked --offline --features lab-hooks -j 2 --test "$t" --
    --test-threads=1 || exit 1; done'` `shell-1798458948` **PASS**
    (control_plane 11/11, agent_input 8/8, capture_window 8/8,
    architecture_budget 4/4, authority_boundary 15/15).
  - `./lab/run test` `test-1798458959` **PASS**: 46 suites, **394 passed, 36
    ignored, 0 failed** (includes new `tests/agent_input.rs` 8/8;
    `tests/agent_input_court.rs` 1 ignored default).
  - `./lab/run agent-input-court` `agent-input-court-1798459020` **PASS**:
    `backend=software-headless protocol_version=5
    authorization=default_deny+input_capability window_local_click=dispatched
    key_tap=delivered modifiers=temporary_restored
    content_generation=changed_on_commit geometry_generation=layout_generation
    lock=engaging/locked/unlocked_rejected
    stale_after_unlock=stale_layout_generation
    worker_recovery=stable_window_id_delivered journal=redacted+agent_input`.
  - Regression courts (fresh PASS, serial): `capture-court-1798459024`
    (`protocol_version=5`, hashes/oracle/fd/lock/worker-recovery matrix),
    `control-plane-court-1798459026` 4/4, `lock-court-1798459032` 4/4
    (including real panel/terminal + worker kill recovery),
    `surface-hierarchy-court-1798459036` (8 cycles/8 recoveries, fd 17..17),
    `clipboard-court-1798459038`.
  - `./lab/run budget` `budget-1798459058` **PASS**
    (`budget_verdict=PASS`): authority **37,919/38,600 SLOC in 42 files**
    (681 headroom; top `session/mod.rs` 5,452, `core/control.rs` 3,007,
    `session/wayland.rs` 2,783, `session/surface.rs` 2,506,
    `session/control_plane.rs` 2,021, `session/selection.rs` 1,762,
    `core/mod.rs` 1,652, `core/wm.rs` 1,621, `supervisor.rs` 1,404,
    `ipc.rs` 1,294, `control_cli.rs` 1,236, `session/status.rs` 1,123),
    `session/mod.rs` raw 6,764/6,800; focused `control.rs` 3,007/3,060,
    `control_presentation.rs` 448/475, `control_plane.rs` 2,021/2,050,
    `control_cli.rs` 1,236/1,260; renderer 1,943/1,980, nested 1,214/1,225,
    adapter 1,599/1,600 (bin 790 + protocol 809), shim 753/800, deployment
    **42,675/43,400**; unstripped authority 33,114,760/33,500,000 B, stripped
    3,677,880/3,680,000 B, combined deployment stripped
    4,293,056/4,300,000 B, adapter 2,074,800/2,500,000 B and
    615,176/1,048,576 B, deps 64 normal/70 all/125 lock, ready RSS
    **5,120/6,144 KiB**, idle 0 ns/0 context switches, arena minflt 0, all
    perf/interference targets ok (perf control max bytes 29,647, 0 errors).
  - `./lab/run footprint` `footprint-1798459106` **PASS**
    (`budget_verdict=yes`): baseline RSS **5,152/6,144 KiB**, hook strings
    absent, production hook flags rejected, same four dynamic libs/no Lua.
    Final post-comment budget/footprint rechecks after no code changes:
    `budget-1798459176` `budget_verdict=PASS` and `footprint-1798459191`
    `budget_verdict=yes` (baseline RSS 4,864/6,144 KiB); the recorded SLOC/
    binary/limit values are unchanged.
- **Truthfulness / redaction evidence:** `tests/agent_input.rs` and
  `tests/agent_input_court.rs` assert pointer/key delivery only to the
  addressed client hierarchy, rejection (`no_target`/`not_focused`/`locked`/
  `stale_layout_generation`/`invalid_target`/`unknown_window`/`window_gone`/
  `stale_session`/`unsupported_version`) without wrong-window delivery,
  pre-dispatch `content_generation` unchanged until client commit, no
  raw keycode/coordinate/button/text in status/diagnose/journal/events, and
  no application-level or presentation success claim.
- **Gaps / non-claims / NOT RUN:** software-headless lab only; no physical
  input devices/seat/libinput/uinput, no GPU/DRM/KMS scanout or hardware
  presentation, no login/PAM; no general input stream/IME/text protocol
  (CLI `text` is a bounded US-keymap convenience, not an authority feature);
  no delegated/per-agent identity model and executable allowlists are not
  hostile same-UID isolation. **NOT RUN:** full 100k integrated recovery
  campaign, guest QEMU `drm-session-court`/`nested-court`/`compat-court` for
  this change, full standalone `bench`/`perf-court` (only budget's bench/perf
  assertions ran), and other non-capture/control-plane regression courts
  (`wm-court`, `app-court`, `layer-court`, `fallback-court`, `omarchy-court`,
  `session-fallback-court`, `lua-adapter-court`, `native-commands-court`) —
  they were unchanged and outside this diff's focused regression set.

## Record: D133 real GTK3/Qt6 application workload court

- **Scope:** new bounded ignored court `tests/real_apps_court.rs` (single
  `#[ignore]` test `real_apps_court_matrix_summary`, run via
  `./lab/run real-apps-court`, timeout `PIKES_REAL_APPS_COURT_TIMEOUT=420`)
  with fixtures `tests/fixtures/gtk_app.c` and `tests/fixtures/qt_app.cpp`.
  All validation ran only through `./lab/run` in the bounded container,
  serially, software-headless. No new crates, packages, image pins, network
  phases or Python. The court compiles the fixtures offline into
  `sess.runtime_dir/fixtures/` using the pinned `/usr/sbin/gcc` +
  `pkg-config --cflags/--libs gtk+-3.0` and `/usr/sbin/g++ -fPIC -pie` +
  `pkg-config --cflags/--libs Qt6Widgets`; package versions measured by the
  court are **GTK 3.24.52** and **Qt6Widgets 6.12.1** (Arch `gtk3 3.24.52`,
  `qt6-base 6.12.1` pinned image packages). Fixtures are real unmodified
  toolkit processes (`pikes-gtk-fixture`, `pikes-qt-fixture`) over real
  Wayland connections with independent flushed application logs as oracle;
  fixed-size frameless `300x220` windows on separate workspaces.
- **Essential production fix (D133):** real GTK3/Qt6 clipboard
  `set_selection` uses the latest keyboard serial, which for an atomic agent
  key tap is the key-release serial. Pikes previously tagged releases
  `SerialProvenance::Notification`, rejected by clipboard selection
  authorization. `src/core/input.rs` adds `SerialProvenance::KeyboardKeyRelease`
  and `is_clipboard_action()` (pointer-button-press / keyboard-key-press /
  keyboard-key-release) used only by `authorize_clipboard_serial`; popup
  grabs keep strict `is_user_action()` (press only), single-use grants,
  wrong-seat/connection/target checks and lock/focus invalidation.
  `src/session/wayland.rs` tags key-release serials in `synthetic_key` and
  `agent_key_tap` with `KeyboardKeyRelease`. Unit tests extend the provenance
  matrix (key-release rejected for popup grab, accepted for clipboard;
  `Notification` rejected for clipboard). No security invariant was weakened,
  no crate/dependency/package was added, and no code was moved out of the
  trusted boundary.
- **Court scenarios (all PASS, 10/10, `real-apps-court-1798460759`,
  elapsed 3,436 ms, peak memory 544,886,784 B, oom_kill=0, exit=0):**
  1. GTK3 form: discover GTK window via `inspect workspace`, capture
     metadata/PPM hash (`300x220`), authorized target-bound click into entry,
     type `Hello Pikes`, click Submit; app log receives exact entry/submit,
     Qt app receives nothing; response `dispatched`/events and pre-dispatch
     `content_generation`; content commit changes capture `content_generation`
     while `geometry_generation` stays layout; keys/modifiers restored.
  2. GTK `GtkMenu` popup: Open Menu click, app `menu-mapped`, capture layers
     1→2 with popup geometry (popup surface `153x72`, window-local rect
     x=160,y=98,w=141,h=60; CSS zero padding/margin/border/shadow,
     `menuitem min-height:30px`), deterministic pointer click on Option Alpha
     (`menu-activated=Option Alpha`), no cross-delivery; second popup grabs
     keyboard focus (`keyboard_focus == pointer_focus ==` popup surface key)
     and targeted Down/Return activates Option Alpha; outside click dismissal
     returns `status=consumed` with `dispatched_events=0` and no release;
     unrelated windows/panels excluded from capture.
  3. Qt6 form + clipboard interoperability: move Qt to workspace 2, focus
     window, targeted click/type/click on `QLineEdit`/Submit with exact Qt
     app log; GTK→Qt clipboard via targeted Ctrl+A, Ctrl+C then focus/click
     Qt entry and Ctrl+V, exact text pasted in Qt log; Qt→GTK reverse also
     passes.
  4. Continuous ~50 ms GTK and Qt animation: targeted clicks/keys/submit
     accepted and logged while animating, `geometry_generation` stable,
     `content_generation` changes, capture works, no stale-layout error
     without generation pin, animation stops cleanly.
  5. Worker SIGKILL mid-task: partial text typed in GTK and Qt; kill worker;
     epoch advances; both app PIDs stay identical, both connections/window_ids
     unchanged, app `ready` count remains 1 (no reconnect/relaunch), session
     and layout generation preserved; continued typing concatenates and
     Submit/click/capture work after recovery.
  6. Target lifecycle/stale identity: terminate GTK fixture; old window_id
     input/capture rejected `unknown_window`/`window_gone` without crash;
     relaunch fixture yields a different `window_id`; old target stays
     rejected, new target input/capture works; Qt unaffected.
  7. Lock mid-task: with real GTK/Qt connected and trusted locker fixture
     engaged, input rejects `locked`, capture rejects locked, app logs
     unchanged, connections/PIDs unchanged through engaging/locked; after
     authenticated unlock fresh input/capture works with app state preserved;
     pre-lock generation-pinned input rejects `stale_layout_generation`;
     keys/modifiers restored and 0 held.
  8. Redaction/no raw leak: 15 `agent_input` journal events contain only
     outcome/input_action/window_id; status, diagnose, journal, events,
     inspect workspace and control responses contain no typed sentinel
     (`PikesSecretXYZ`) or `P6` pixel payload; capture pixels checked only by
     PPM size/format/hash/freshness.
  9. Explicit NOT RUN gates: `chromium=NOT_RUN firefox=NOT_RUN
     electron=NOT_RUN nested_parent_hidden=NOT_RUN
     physical_gpu_presentation=NOT_RUN`; summary/artifact labels
     `backend=software-headless`, `scope=real-process-toolkit-clients`,
     `toolkits=gtk3-3.24.52+qt6-6.12.1`.
- **Verification commands (all via `./lab/run`, serial, bounded):**
  - `./lab/run doctor` `doctor-1798459412` **PASS** (4 GiB RAM, 0 swap, 2
    CPUs, 256 PIDs, no-privs/seccomp, pinned image/rustc/Omarchy lock,
    non-loopback network 0, no Python).
  - `./lab/run fmt` `fmt-1798460782` **PASS**; `./lab/run clippy`
    `clippy-1798460784` **PASS** (docs-only final recheck after record
    updates: `fmt-1798461046` **PASS**, `clippy-1798461050` **PASS**).
  - `./lab/run real-apps-court` `real-apps-court-1798460759` **PASS**:
    `real-apps-court: PASS backend=software-headless
    toolkits=gtk3-3.24.52+qt6-6.12.1 chromium=NOT_RUN firefox=NOT_RUN
    electron=NOT_RUN nested=NOT_RUN scenarios=10/10 elapsed_ms=3436
    (summary artifact lines as above; 10/10 scenarios PASS).
  - `./lab/run test` `test-1798460851` **PASS**: **394 passed, 0 failed,
    37 ignored** (36 previous ignored + new ignored `real_apps_court`;
    default suite count unchanged otherwise).
  - `./lab/run budget` `budget-1798460799` **PASS** (`budget_verdict=PASS`):
    authority **37,931/38,600 SLOC in 42 files** (669 headroom; top
    `session/mod.rs` 5,452, `core/control.rs` 3,007, `session/wayland.rs`
    2,788, `session/surface.rs` 2,506, `session/control_plane.rs` 2,021,
    `session/selection.rs` 1,762, `core/mod.rs` 1,652, `core/wm.rs` 1,621,
    `supervisor.rs` 1,404, `ipc.rs` 1,294, `control_cli.rs` 1,236,
    `session/status.rs` 1,123), `session/mod.rs` raw 6,764/6,800; focused
    `control.rs` 3,007/3,060, `control_presentation.rs` 448/475,
    `control_plane.rs` 2,021/2,050, `control_cli.rs` 1,236/1,260; renderer
    **1,943/1,980**, nested 1,214/1,225, adapter 1,599/1,600, shim 753/800,
    deployment **42,687/43,400**; unstripped authority
    **33,115,168/33,500,000 B**, stripped **3,677,880/3,680,000 B** (2,120 B
    headroom), combined deployment stripped **4,293,056/4,300,000 B** (6,944 B
    headroom), adapter 2,074,800/2,500,000 B and 615,176/1,048,576 B, deps 64
    normal/70 all/125 lock; ready RSS **4,932/6,144 KiB**, idle 0 ns/0 context
    switches, arena minflt 0, perf/interference targets ok. No
    `lab/budgets.env` ceiling revision: all existing ceilings hold and the
    SLOC delta is +12 within unchanged ceilings.
  - `./lab/run footprint` `footprint-1798460843` **PASS**
    (`budget_verdict=yes`): unstripped 33,115,168 B, stripped 3,677,880 B,
    adapter 2,074,800/615,176 B, baseline RSS **4,736/6,144 KiB**, hook
    strings absent, production hook flags rejected, same four dynamic libs/no
    Lua linkage, `budget_deployment_stripped_bytes=yes 4,293,056/4,300,000`.
  - Regression courts after the production provenance fix (fresh, serial,
    all **PASS**): `./lab/run agent-input-court`
    `agent-input-court-1798460947`, `./lab/run clipboard-court`
    `clipboard-court-1798460949` (wl-clipboard 2.3.0 roundtrip/clear/
    watch/legacy focus PASS), `./lab/run app-court` `app-court-1798460952`
    (foot 1.29.0, 2/2), `./lab/run capture-court` `capture-court-1798460955`,
    `./lab/run lock-court` `lock-court-1798460956` (4/4, including real
    waybar/foot lock and worker recovery).
- **Truthfulness / non-claims:** real GTK3 3.24.52 and real Qt6 6.12.1
  fixture clients on Pikes **software-headless** only. This is **not**
  Chromium/Firefox/Electron evidence (no browser pinned in the image), not
  parent-hidden/nested guest evidence, not physical GPU/DRM/presentation or
  physical input/seat/login evidence, and not broad toolkit/desktop-menu/
  titlebar compatibility; fixtures use fixed-size frameless windows and
  deterministic geometry. Rows for Firefox/Chromium/desktop shell remain
  OPEN/NOT RUN in compatibility docs. Docs edits after the final code/court
  runs were documentation-only.

## Record: D134–D135 optional pinned Chromium layer and real Chromium workload court

- **Scope:** new optional pinned browser image layer
  (`lab/browser_image.sh`, `PIKES_BROWSER_*`/`PIKES_CHROMIUM_VERSION_PIN` in
  `lab/manifest.env`, `lab/browser.lock`, `lab/browser-packages.lock`,
  `./lab/run browser-image [--force]` and `./lab/run browser-court`) plus
  ignored real unmodified Chromium court
  `tests/browser_court.rs::browser_court_matrix_summary` with deterministic
  local page `tests/fixtures/chromium_page.html` (inline HTML/CSS/JS, no
  external resources/fonts/network). Only the explicit `browser-image`
  network phase installs packages in a bounded root container; `browser-court`
  executes offline (`--network=none`) in a bounded `1000:1000` container on
  the browser image with repository read-only and 600 s timeout. No Python
  (builder removes/verifies absence), no new Cargo crate; primary
  `PIKES_IMAGE_TAG`/`lab/image.lock`/`lab/image-packages.lock` and compat
  Hyprland pins are unchanged.
- **Pinned browser layer (`browser-image-1798461372` PASS, 11 s, peak
  753,729,536 B, pids peak 12, oom_kill=0):** base primary image
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell-wlclipboard` id
  `sha256:bb5a270ec4286621e8ffee5c33c520d7f9fe4ceb0984e5cd10ca39e74ed4a139`;
  browser tag
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell-wlclipboard-browser-chromium159.0.8154.112`
  id `sha256:b5ca6518757d4a1892ca777984dbe000cfed02ab8350d16dfed7396c53617fb8`;
  Arch snapshot `2026/12/20`; `chromium 159.0.8154.112-1` (observed
  `Chromium 159.0.8154.112 Arch Linux`); 369 locked packages (10 added over
  the 359-package primary: `chromium`, `libva 2.24.1-1`, `libxslt
  1.1.45-5`, `libxss 1.2.5-1`, `minizip 1:1.4-1`, `nspr 4.41-1`, `nss
  3.135-1`, `openh264 2.7.0-1`, `simdutf 9.3.3-1`, `ttf-liberation
  2.1.5-2`); `/usr/bin/chromium` wrapper sha256
  `eaed39c36bdf6ff6ff23f9f5215aaab017e59723b96f27f7fcd5e0be833a172b` (16 KiB),
  core `/usr/lib/chromium/chromium` sha256
  `60f2ca04931f7dd6dd7966d92c9ac54cd45f1aa1f1e348f0bd92337915c1807f`
  (328 MiB; `/usr/lib/chromium` total 423 MiB); `builder_script_sha256`
  `8f4dacb42bc203da9ddc63da6ed0da47e6c1e90d02279452d4d69808afcda4fa`;
  `lab/browser.lock` written and post-write verified; Python absent.
- **Essential production fix (D135):** real Chromium sets primary selection
  and clipboard selection with the **same** Ctrl+C user-action serial. Pikes'
  prior single-use `SerialGrant` was consumed by primary and rejected
  clipboard ownership, so `wl-paste` saw no selection. `src/core/input.rs`
  adds `MAX_SELECTION_SERIAL_USES=4` and a private `selection_uses` counter:
  genuine user-action serials (including `KeyboardKeyRelease` where
  `is_clipboard_action` allows it) may authorize a bounded same-action
  selection burst for the same connection/seat/focused surface and are then
  removed; over-bound reuse is rejected silently; `FocusEnterClipboard`
  remains strictly single-use; any selection use prevents a popup grab from
  consuming that serial and popup grabs remain strictly user-action-only and
  single-use; owner/connection/seat/focus/target/lock invalidation checks are
  unchanged. `src/core/input.rs` unit test and
  `tests/clipboard_selection.rs` updated for bounded reuse/over-bound/popup-
  grab rejection.
- **Court launch/scope:** real unmodified `/usr/bin/chromium` as user 1000
  with clean env (`HOME`/XDG dirs/user-data-dir/disk-cache under
  `sess.runtime_dir`, `XDG_RUNTIME_DIR`, `WAYLAND_DISPLAY`, `LANG/LC_ALL=
  C.UTF-8`, `TMPDIR=/tmp`, no DISPLAY/DBUS), deterministic page
  `file:///pikes/tests/fixtures/chromium_page.html`, arguments:
  `--no-sandbox --test-type --no-first-run --no-default-browser-check
  --disable-background-networking --disable-component-update --disable-sync
  --disable-translate --disable-extensions --disable-default-apps
  --disable-crash-reporter --disable-breakpad --disable-dev-shm-usage
  --disable-gpu --disable-gpu-compositing --password-store=basic
  --ozone-platform=wayland --force-device-scale-factor=1
  --window-size=320,240 --class=pikes-chromium-fixture --app=<page>
  --user-data-dir=<runtime>/chromium-N/profile --disk-cache-dir=<runtime>/
  chromium-N/disk-cache --enable-logging=stderr --v=0`.
  `--no-sandbox` is required by the bounded cap-drop/no-new-privileges
  container; `--test-type` is needed to suppress Chromium's unsupported-flag
  infobar that otherwise shrinks the viewport and shifts page coordinates;
  both are test-only (not production Pikes configuration). Page JS updates
  `document.title` (`PIKESCHROM|ready=1|name=...|submit=...|choice=...|
  custom=...|anim=...`, bounded untrusted desktop metadata observed via
  `inspect workspace`, not journaled) and Chromium stderr console state as the
  application-state oracle; Chromium stderr is retained as bounded app-side
  artifacts (`chromium-0.err.log`, `chromium-1.err.log`).
- **Court result (`browser-court-1798462657` PASS, 9/9 scenario groups, elapsed
  5,875 ms, peak 158,650,368 B, Chromium RSS 210,316 KiB, oom_kill=0,
  `chromium_app_id=chrome-__pikes_tests_fixtures_chromium_page.html-Default`,
  `chromium_capture_dimensions=320x240`, `chromium_startup_layers=1`):**
  1. Startup/map/geometry/capture: one 320x240 toplevel, page ready title,
     nonzero PPM P6 capture/hash, no extra windows.
  2. Target-bound form fill/submit: click input, type `PikesChrom42`,
     title/console oracle exact; Submit click sets `submit=PikesChrom42`;
     truthful `dispatched`/event counts, content generation changes,
     geometry generation stable; unrelated fixture receives no input.
  3. Native `<select>` popup + custom menu: click opens a separate Chromium
     popup layer (`layers 1→2`, scene popup `rect=16,126,160x50`, windows
     unchanged); targeted Down+Return selects `Beta` (`choice=Beta`);
     in-page custom menu pointer selects `custom=Two`. Native select PASS
     (no Pikes protocol blocker).
  4. Clipboard interop: Chromium Ctrl+A/C text read by real `/usr/bin/wl-paste
     --no-newline` exactly (`ClipChrom99`); real `/usr/bin/wl-copy` text
     (`PasteFromWl77`) pasted via Ctrl+V updates Chromium input/title; real
     Chromium `wl_data_device` selection works.
  5. Continuous animation: page animation toggled on/off; content commits
     advance content generation while geometry generation stays stable;
     clicks/keys/submit accepted and capture works.
  6. Presentation-worker SIGKILL mid-task: partial `Recov` typed, worker
     SIGKILL with epoch advance; Chromium PID/connection/window_id/key/title
     unchanged, session/layout generation preserved, old worker epoch not
     reused; continued typing `ery42` → `Recovery42`, Submit works and
     capture uses newer worker epoch without relaunching Chromium; pre-kill
     clipboard selection still pastes after the kill.
  7. Stale target lifecycle: terminate Chromium; old window_id input/capture
     rejected `unknown_window`/`window_gone`; relaunch yields different
     `window_id`, old remains rejected, new input/submit/capture works.
  8. Lock mid-task: trusted locker engages; targeted input rejects `locked`,
     capture rejects locked, Chromium stays alive/connected and state
     preserved; unlock preserves page state, fresh input works, old
     generation-pinned request rejects `stale_layout_generation`.
  9. Truthful/redacted evidence: 10 `agent_input` events contain only
     outcome/input_action/window_id; status/diagnose/journal/events contain no
     raw typed/clipboard sentinels, keycodes, coordinates or P6 pixels;
     capture PPM validated; final title includes the sentinel as bounded
     untrusted metadata; summary explicitly labels software-headless and
     `firefox=NOT_RUN electron=NOT_RUN nested_parent_hidden=NOT_RUN
     physical_gpu_presentation=NOT_RUN general_browser_compatibility=NOT_RUN`.
- **Validation commands (all `./lab/run`, serial, bounded):**
  - `./lab/run doctor` (initial session `doctor-1798461188` **PASS**: 4 GiB
    RAM, 0 swap, 2 CPUs, 256 PIDs, pinned image/rustc/Omarchy locks, no
    non-loopback network, no Python; Docker root free ~20.7 GiB).
  - `./lab/run browser-image --force` `browser-image-1798461372` **PASS**
    (details above; primary image unchanged).
  - `./lab/run fmt` `fmt-1798462367` **PASS** and
    `fmt-1798462428` **PASS** (after test edit); `./lab/run clippy`
    `clippy-1798462372` **PASS** and `clippy-1798462644` **PASS** (final).
  - `./lab/run browser-court` `browser-court-1798462657` **PASS** (details
    above; final run after lab/run summary receipt fix).
  - `./lab/run test` `test-1798462432` **PASS**: **394 passed, 0 failed,
    38 ignored** (previous 37 ignored + new ignored `browser_court`).
  - `./lab/run budget` `budget-1798462580` **PASS**
    (`budget_verdict=PASS`): authority **37,947/38,600 SLOC in 42 files**
    (653 headroom), renderer 1,943/1,980, nested 1,214/1,225, adapter
    1,599/1,600, deployment **42,703/43,400**; unstripped authority
    **33,114,944/33,500,000 B**, stripped **3,677,928/3,680,000 B** (2,072 B
    headroom), combined deployment **4,293,104/4,300,000 B** (6,896 B),
    deps 64 normal/70 all/125 lock; ready RSS 4,936/6,144 KiB; ready/idle/
    perf/arena targets PASS. An earlier serial attempt `budget-1798462499`
    passed all SLOC/binary ceilings but failed six perf-court timing targets
    under transient host load; immediate rerun passed all perf targets. No
    `lab/budgets.env` ceiling revision (SLOC +16, stripped +48 B within
    unchanged ceilings).
  - `./lab/run footprint` `footprint-1798462554` **PASS**
    (`budget_verdict=yes`): unstripped 33,114,944 B, stripped 3,677,928 B,
    adapter 2,074,800/615,176 B, deployment 4,293,104 B, baseline RSS
    4,800/6,144 KiB, hook strings absent, production hook flags rejected,
    no Lua linkage.
  - Regression courts after production fix (fresh, serial, all **PASS**):
    `agent-input-court-1798462557`, `real-apps-court-1798462559` (10/10,
    GTK3 3.24.52/Qt6 6.12.1), `capture-court-1798462564`,
    `lock-court-1798462566` (4/4), `clipboard-court-1798462576` (wl-clipboard
    2.3.0 roundtrip/clear/watch/legacy PASS).
- **Explicit non-claims:** Pikes software-headless only, one real unmodified
  Chromium process/version, one fixed local `file://` page, fixed 320x240
  geometry, targeted control input/capture. Not Firefox/Electron/nested/
  parent-hidden, not physical GPU/DRM/KMS/scanout or physical input/seat/login,
  not general browser compatibility, browser chrome, video/media, Web Store,
  extensions, site compatibility or production `--no-sandbox` configuration.
  Chromium console/stderr artifacts contain app-side test page state; Pikes
  status/diagnose/journal/events/control responses stay redacted. Docs edits
  after final code/court runs were documentation-only.

## Record: D136 dedicated extended primitives campaign (100,000 seeded recoveries across input/capture/clipboard/lock-hidden boundaries)

> **Historical schedule; superseded by D152:** D136's four-sub-court split
> (30k/25k/25k/20k) and its full-run evidence below remain unchanged as the
> historical record. D152 rebalances the same 100,000-recovery union to five
> 20,000 sub-courts (adding `boundary_shell_protocols` for D146–D151
> boundaries); the full revised 100,000 run **PASSED** under D152
> (`primitives-campaign-1798499885`, `-1798500243`, `-1798500593`,
> `-1798500944`). See D152 evidence at the end of this document.

- **Scope:** new ignored integration campaign `tests/primitives_campaign.rs`
  and `./lab/run primitives-campaign` (contract §46, D136) running exactly
  **100,000** seeded recoveries, one presentation-worker `SIGKILL`/recovery
  per iteration, over four new sub-courts: `primitive_input` (30,000),
  `primitive_capture` (25,000), `primitive_clipboard` (25,000),
  `primitive_lock_hidden` (20,000). Long-lived session per sub-court; real
  `SurfaceClient` Wayland clients, real authority path, headless software
  presentation worker only. Existing `tests/faults_extended.rs` is unchanged.
- **Lab/lint/format/test commands (serial, bounded, `./lab/run` only):**
  - `./lab/run doctor` `doctor-1798463853` **PASS**.
  - `./lab/run clippy` `clippy-1798464024` **PASS** (final; earlier iterations
    fixed clippy/fmt diagnostics).
  - `./lab/run fmt` / `fmt-fix` `fmt-1798464022` **PASS** (final).
  - Bounded smoke `./lab/run primitives-campaign --shards 100 --shard 0
    --max-seconds 120 --timeout 900` `primitives-campaign-1798464025`
    **PASS 1,000/1,000** across all four courts (wall 14,857 ms, container
    peak 318,443,520 B, pids peak 29, `oom_kill=0`; all branch counters hit).
  - Full campaign, four serial shards
    `./lab/run primitives-campaign --shards 4 --shard S --timeout 3600`
    (`S=0..3`):
    - `primitives-campaign-1798464056` S0/4 **PASS 25,000/25,000**, test wall
      376,056 ms, container 376 s, peak 76,926,976 B, pids peak 10,
      `oom_kill=0`.
    - `primitives-campaign-1798464435` S1/4 **PASS 25,000/25,000**, wall
      375,675 ms, container 375 s, peak 78,245,888 B, pids peak 10,
      `oom_kill=0`.
    - `primitives-campaign-1798464813` S2/4 **PASS 25,000/25,000**, wall
      378,844 ms, container 379 s, peak 76,918,784 B, pids peak 10,
      `oom_kill=0`.
    - `primitives-campaign-1798465195` S3/4 **PASS 25,000/25,000**, wall
      382,314 ms, container 382 s, peak 78,696,448 B, pids peak 10,
      `oom_kill=0`.
    - Union: `expected_recoveries=100,000`, `completed_recoveries=100,000`,
      `remaining_recoveries=0`, `status=PASS` on all four receipts;
      `forbidden_frames_total=0`, `reconnect_events_total=0`,
      `raw_leak_events_total=0`, `wrong_target_events_total=0`,
      `stale_completion_accepts_total=0`.
  - `./lab/run test` `test-1798465598` **PASS**: **394 passed, 0 failed,
    39 ignored** (previous 38 ignored + new ignored `primitives_campaign`).
  - Existing-suite no-regression smoke `./lab/run faults-extended --suite
    integrated --shards 100 --shard 0 --max-seconds 120 --timeout 900`
    `faults-extended-1798465655` **PASS 1,000/1,000**, wall 4,596 ms,
    `forbidden_frames_total=0` (`tests/faults_extended.rs` unmodified).
- **Aggregate exercised branches (sum across 4 shards, all PASS):**
  - `primitive_input`: idle kills 20,579 / active kills 1,880 / paused kills
    3,796 / pre-ready paused kills 3,745; paused-recovery actions 7,541;
    post-recovery verified 30,000; stale pre-kill rejects 30,000; authorized
    pointer clicks 42,250 / keys 8,778 / moves 5,957 / axes 3,015; rejects
    stale_session 3,045 / stale_layout 3,006 / unknown_window 2,906 /
    invalid_target 5,878 / not_focused 3,091 / unsupported_version 2,940 /
    invalid_action 3,078 / invalid_request 2,973; hidden-workspace checks and
    rejects 3,083; journal redaction checks 118.
  - `primitive_capture`: idle kills 17,165 / active kills 1,582 / paused kills
    3,188 / pre-ready paused kills 3,065; captures ok 50,195 (all
    `fresh_worker`); recovering-worker `capture_unavailable` 6,253; rejects
    stale_session 6,086 / stale_layout 6,068 / unknown_window 3,451 /
    window_gone 391 / invalid_target 3,017 / invalid_request 2,998 /
    unsupported_version 2,989 / locked 390; hidden-workspace captures and
    hidden input rejects 3,125; no-leak checks 195; stale-completion checks
    50,000.
  - `primitive_clipboard`: idle kills 15,617 / active kills 3,176 / paused
    kills 3,100 / pre-ready paused kills 3,107; serial sets 25,000 (primary
    sets 25,000); bounded reuse ok 3,126 / over-bound silent rejects 1,563;
    focus-offer refreshes 24,805; fd payload transfers 3,645 clipboard
    (1,368 primary) totaling 156,888 exact bytes; wrong-connection rejects
    1,562 / wrong-seat rejects 196; owner-disconnect clears 196; focus-enter
    accepts 195 / single-use rejects 195; lock clears 195 / locked set rejects
    390; preserved across recovery 24,805; post-unlock fresh 195 / stale
    rejects 195; no-leak checks 98; lock-state preserved 195.
  - `primitive_lock_hidden`: idle kills 14,999 / paused kills 5,001; lock
    cycles 20,000; engaging checks 20,000 / locked checks 20,000; kills during
    engaging 4,032 / locked 15,968; input rejects 35,968; capture rejects
    35,968; clipboard clears 20,000 / rejects 35,968 / sets 20,000; state
    preserved 20,000; unlocks 20,000; post-unlock inputs 20,000 / captures
    20,000 / fresh selection 20,000; stale post-unlock rejects 40,000
    generation + 20,000 selection; hidden checks/captures/input rejects
    13,206 (hidden commits 2,053); forbidden-frame checks 26,085; unlock frame
    checks 20,000.
- **Per-court shard detail (wall ms; latencies µs p50/p95/p99/max; FD bounds;
  RSS KiB min–max span/growth):**
  - S0: input wall 136,362, detect 435/796/1045/1262, recover
    4108/8486/8649/8889, verify 3662/7665/7874/8103, FD 18–18, RSS
    5920–7844 (span 1924, growth 748); capture wall 120,779, detect
    435/786/834/983, recover 1037/2123/2210/2454, verify 596/1343/1579/1749,
    FD 15–15, RSS 6132–7256 (1124/768); clipboard wall 98,568, detect
    449/797/856/80240, recover 2117/4309/4571/82083, verify
    1673/3499/3784/9492, FD 18–18, RSS 6372–8236 (1864/896); lock_hidden wall
    51,942, detect 457/1140/1554/11821, recover 1227/2321/2774/12626, verify
    769/1221/1519/6024, FD 18–18, RSS 6368–7460 (1092/288).
  - S1: input wall 136,247, detect 435/797/1089/8539, recover
    4103/8480/8672/29454, verify 3660/7662/7880/23646, FD 18–18, RSS
    6240–7716 (1476/404); capture wall 120,774, detect 434/784/823/1101,
    recover 1035/2115/2189/2536, verify 594/1332/1433/1719, FD 15–15, RSS
    6036–7168 (1132/636); clipboard wall 105,504, detect 443/789/840/1219,
    recover 2106/4257/4520/8985, verify 1667/3463/3754/8095, FD 18–18, RSS
    6360–8368 (2008/396); lock_hidden wall 57,878, detect 457/1131/1460/9818,
    recover 1224/2315/2744/11971, verify 768/1263/1533/5378, FD 18–18, RSS
    6496–7540 (1044/728).
  - S2: input wall 144,447, detect 441/815/2468/8981, recover
    4112/8491/9211/44519, verify 3666/7668/7901/37798, FD 18–18, RSS
    6172–8052 (1880/852); capture wall 121,603, detect 443/803/1545/4550,
    recover 1052/2168/4718/8191, verify 606/1383/2688/7122, FD 15–15, RSS
    6132–7280 (1148/200); clipboard wall 106,331, detect 451/800/855/1174,
    recover 2119/4316/4563/9070, verify 1677/3522/3773/8170, FD 18–18, RSS
    5956–8184 (2228/808); lock_hidden wall 56,912, detect 460/1155/2952/10868,
    recover 1228/2349/6278/15160, verify 768/1308/3190/5782, FD 18–18, RSS
    6344–7392 (1048/120).
  - S3: input wall 129,905, detect 442/832/2897/8407, recover
    4114/8518/10679/19979, verify 3666/7681/7961/15225, FD 18–18, RSS
    6300–8136 (1836/196); capture wall 120,094, detect 443/799/2037/6375,
    recover 1048/2160/4681/10775, verify 602/1385/2604/9873, FD 15–15, RSS
    6256–7336 (1080/488); clipboard wall 95,745, detect 456/1086/4257/11412,
    recover 2135/5496/9219/17319, verify 1686/3665/6993/11788, FD 18–18, RSS
    6432–8344 (1912/1208); lock_hidden wall 50,753, detect 461/1150/2548/7386,
    recover 1235/2328/5879/9641, verify 773/1248/2840/7655, FD 18–18, RSS
    6384–7504 (1120/564).
  Per-court sub-totals are 7,500 input, 6,250 capture, 6,250 clipboard and
  5,000 lock_hidden per shard; sum 100,000. The smoke receipt 1,000/1,000 was
  partitioned 300/250/250/200.
- **No production change / budget:** the campaign exposed no production
  correctness or resource-ownership bug; no production code changed and no
  `lab/budgets.env` ceiling was revised. `./lab/run budget` and
  `./lab/run footprint` were **NOT RUN** for this docs/test-only campaign; the
  last measured D135 production values remain authority 37,947/38,600 SLOC
  (42 files), stripped authority 3,677,928/3,680,000 B, combined stripped
  deployment 4,293,104/4,300,000 B.
- **Explicit non-claims:** headless software presentation worker, synthetic
  Wayland clients (real `SurfaceClient`), real authority path only. No physical
  GPU/DRM/KMS/scanout/presentation, no physical input/seat/login, no real
  toolkit or browser process in this campaign (see D133/D134 separately), no
  accelerated path, no authority-crash/device-loss evidence, not a claim about
  all crash realisations, and no nested Hyprland parent-hidden `app_id`
  placement evidence (`./lab/run nested-court` was **NOT RUN** for this
  campaign; hidden-workspace/target isolation is covered here instead).
  Paused-restore latencies include the harness hold. Docs edits after the last
  code/test runs were documentation-only.

## Record: D137 bounded nested agent-desktop comparison court (nested Pikes baseline vs nested pinned Hyprland 0.57.2 reference; COMPARED in QEMU TCG synthetic guest)

- **Code state / scope:** uncommitted working tree on `9f98893` (branch
  `main`). Guest-only non-default feature harness
  (`src/backend/nested_bench.rs`, `#[cfg(feature = "nested-court")]`,
  `lab/nested_court.sh --mode bench`, `lab/run nested-bench`,
  `lab/manifest.env` bench bounds). No production authority/core/session
  behavior or image/lock pin was changed and no new Cargo crate/dependency
  was added; `main.rs` gained the feature-gated `nested-bench` CLI arm/stub
  and `backend/mod.rs` the gated module declaration (main.rs is counted in
  production SLOC/binary: +15 authority SLOC, +368 B stripped). `src/backend`
  bench code is excluded from the production architecture budget. Existing
  `nested-court` behavior was preserved and re-run as a fresh regression
  (`nested-court-1798472146` PASS). Final code includes guest DRM node
  discovery + `CREATE_DUMB` probes + EGL/GBM/dmabuf/PRIME probe, private
  mount-namespace nested Hyprland variants (selected `swap_nodes`), parent
  client baseline captured before each attempt, and zero-denominator ratio
  handling. The earlier reference-SKIP artifact `nested-bench-1798469244` is
  superseded by the COMPARED run below.
- **Commands actually run (serial inside the bounded lab):**
  - `./lab/run doctor` **PASS** (`doctor-1798469025`), uid 1000, 4 GiB
    RAM, 0 swap, 2 CPUs, 256 PIDs, network none, host display/input/bus
    absent, pinned compat image/Rust 1.100.1/QEMU 11.1.4 present,
    `/dev/kvm` absent (TCG only)
  - `./lab/run fmt` PASS (`fmt-1798471920`); `./lab/run clippy` PASS
    (`clippy-1798471922`); feature clippy `./lab/run shell -- cargo clippy
    --locked --offline -j 2 --all-targets --features nested-court,lab-hooks
    -- -D warnings` PASS (`shell-1798471922`)
  - `./lab/run nested-bench --seed 20261225 --max-seconds 180` **PASS**
    (`nested-bench-1798471974`, guest wall 54 s, build 7 s, qemu_exit=0,
    coordinator exit 0, serial 17,907 B, binary sha256
    `22c6240c9c1c56f70fd4d099fcfe2d955ab57c089e59bc6dea8bcb020e21d3f6`,
    feature debug binary unstripped 57,596,088 B / stripped 12,523,672 B;
    QEMU 11.1.4 TCG, guest kernel `7.3.9-arch1-1`). Verdict `PASS`,
    `nested_bench_result=PASS`, `reference_status=PASS`,
    `comparison_status=COMPARED_QEMU_TCG_SYNTHETIC`.
  - `./lab/run nested-court --seed 20261225 --max-seconds 420` **PASS**
    (`nested-court-1798472146`, guest wall 261 s, build 0 s, same binary
    sha256 `22c6240c...e21d3f6`; 30 screenshots, 72 transcript lines,
    `result=PASS`; all interactive/pointer/idle-kill/active-kill/
    recovering-kill/inner-lock/parent-close/escape-close/explicit-restart/
    lua-binding/shortcut-inhibition phases passed).
  - `./lab/run test` PASS (`test-1798471937`): **394 passed, 0 failed,
    39 ignored** (unchanged from D136; `nested-bench` adds no default/ignored
    test).
  - `./lab/run budget` **PASS** (`budget-1798472545`, `budget_verdict=PASS`,
    43 s, peak 985,296,896 B, oom_kill=0): authority **37,962/38,600 SLOC**
    in 42 files (638 headroom; +15 over D135 for main.rs/mod.rs gated
    dispatch), `session/mod.rs` raw 6,764/6,800, `control.rs` 3,007/3,060,
    `control_presentation.rs` 448/475, `control_plane.rs` 2,021/2,050,
    `control_cli.rs` 1,236/1,260, renderer 1,943/1,980, nested presenter
    1,214/1,225, adapter 1,599/1,600, deployment **42,718/43,400**;
    unstripped authority 33,116,312/33,500,000 B, stripped authority
    **3,678,296/3,680,000 B** (1,704 B headroom; +368 B over D135), combined
    deployment stripped **4,293,472/4,300,000 B** (6,528 B headroom),
    adapter 2,074,800/2,500,000 and 615,176/1,048,576 B, deps 64/70/125,
    ready RSS 4,888/6,144 KiB, idle 0 ns/0 switches, perf/interference PASS.
  - `./lab/run footprint` **PASS** (`footprint-1798472591`,
    `budget_verdict=yes`, 1 s, peak 79,167,488 B, oom_kill=0): baseline RSS
    5,040/6,144 KiB, same binary/size figures, hook strings absent, deps
    64/70. No `lab/budgets.env` ceiling revision was needed.
- **Phase 0 unblocking evidence (same QEMU TCG guest + same parent Hyprland
  0.57.2 + same llvmpipe/uinput environment):**
  - Parent environment probes: `wayland-info` against parent
    `/tmp/run/wayland-1` and a private symlink both succeeded with 73 globals,
    including `wl_compositor`, `wl_shm`, `xdg_wm_base`,
    `zwp_linux_dmabuf_v1`, `wl_seat`, `wl_output` (all yes). Guest-side
    EGL/Wayland probe initialized Mesa EGL 1.5 for `default`, `swrast`,
    `kms_swrast`, `llvmpipe_always`, `swrast_always` (configs
    60/60/165/60/60). Guest `/dev/dri` entries: `card0,card1,renderD128`.
  - Guest DRM layout (from receipt):
    `card0:driver=faux_driver:renders=none:dev=/dev/dri/card0`;
    `card1:driver=virtio-pci:renders=renderD128:dev=/dev/dri/card1`.
  - `CREATE_DUMB` probe (1280x720 bpp32): `/dev/dri/card0` ok
    (`handle=1,pitch=5120,size=3686400`); `/dev/dri/card1` ok (same);
    `/dev/dri/renderD128` `dumb=err:EACCES(13)`.
  - EGL/GBM/dmabuf/PRIME probe: allocating on `/dev/dri/card1` (drm backend)
    yields bo fd=10 stride=5120 fourcc=0x34325258 modifier=0x0 and imports
    successfully into both `/dev/dri/renderD128` and `/dev/dri/card1`
    (`prime_import rc=0 errno=0 handle=1`; EGL `ext_dma_import=1`,
    `ext_dma_import_modifiers=1`, import with/without modifier `ok`
    `err=0x3000`). Allocating on `/dev/dri/card0` yields a bo, but PRIME
    import fails on both nodes (`rc=-1 errno=19 handle=0`) and EGL import
    fails (`0x3003`).
  - Prior Phase 0 blocker (superseded artifact `nested-bench-1798469244`):
    nested Hyprland's Wayland backend opened `/dev/dri/renderD128`, received
    the 1280x720 configure, and failed
    `KMS: DRM_IOCTL_MODE_CREATE_DUMB failed: Permission denied` /
    `GBM: Failed to allocate a GBM buffer: bo null` because the render node
    rejects dumb allocation and parent Hyprland holds DRM master on the
    primary card.
  - Bounded private-namespace device-node variants (all inside
    `unshare(CLONE_NEWNS)` + private mounts; parent mount namespace and
    parent DRM master untouched):
    - `bind_owner` (bind `/dev/dri/card1` over `/dev/dri/renderD128`) and
      `hide_all_dri` (hide cards + render nodes): libdrm
      `drmGetDeviceFromDevId failed` against the parent dmabuf feedback
      dev_t, then `Cannot open backend: no allocator available` /
      `CBackend::create() failed!` (artifact
      `nested-bench-1798469817` attempts 4-5).
    - `bind_free` (bind `/dev/dri/card0` over `/dev/dri/renderD128`): nested
      process exited without a usable instance socket, and the card0 probe
      above shows cross-device dmabuf/EGL import fails (`errno=19`/`0x3003`).
    - `swap_nodes` (selected): private tmpfs over `/dev/dri` with `mknod`
      character nodes whose device numbers are swapped -- `card1` carries
      the renderD128 dev_t (so libdrm's feedback lookup resolves) and
      `renderD128` carries the primary card1 dev_t (so Aquamarine's opened
      node accepts software GBM dumb allocation). Diagnostic swap_nodes runs
      (`nested-bench-1798470535`, `nested-bench-1798471342`) showed
      `GBM: Allocated a new buffer ... LINEAR` and swapchain reconfiguration,
      but still reported no outer window because the parent client baseline
      was captured after Hyprland had already mapped the window. Capturing
      the baseline before spawning each attempt fixed detection; attempt 1
      then mapped outer `aquamarine` (`nested-bench-1798471445`,
      `nested-bench-1798471571`, final `nested-bench-1798471974`).
    - Other bounded env variants tested during investigation included
      `wayland_llvmpipe`, `wayland_gbm_swrast`, `wayland_swrast`,
      `wayland_gbm_always_sw`, `wayland_gbm_kms_sw` and direct vs
      `dbus-run-session`; the final measurement used attempt 1
      `dbus-run-session/wayland_gbm_always_sw/swap_nodes` without preload or
      diagnostic logging.
- **Reference candidate raw measurement (nested unmodified pinned Hyprland
  0.57.2 inside parent Hyprland, private `dbus-run-session`, minimal Lua
  config `scale=1`, `bitdepth=8`, animations/logo/splash/borders/gaps off,
  one unmodified staged foot; `nested-bench-1798471974`):**
  - Outer window: class `aquamarine`, title `aquamarine - WAYLAND-1`, pid 224
    (Hyprland pid/root pid 222), geometry `1280x720@0,0`; inner foot pid 242
    (child 243) launched with `hyprctl -i <sig> dispatch exec_cmd`
    (`response=ok`); inner focus `bench-foot` pid 242 confirmed.
  - Cold startup (guest monotonic ms): nested Hyprland instance signature
    ready 4,535; outer window ready 5,804; inner foot ready 7,418; total
    7,418; startup peak RSS 162,152 KiB / PSS 130,318 KiB. Visible
    compositor tree pids 222,223,224 (includes private dbus daemon) RSS
    157,948 / PSS 127,612 KiB; foot pids 242,243 RSS 11,828 / PSS 6,573 KiB;
    total visible pids 222,223,224,242,243 RSS 169,776 / PSS 134,185 KiB.
  - Hidden memory (outer placed on parent workspace 1 via
    `hl.window_rule({ match = { class = "aquamarine" }, workspace = "1
    silent" })`, response ok; parent active workspace 2; focus not stolen):
    compositor pids 222,223,224 RSS 169,720 / PSS 139,322 KiB; foot pids
    242,243 RSS 11,868 / PSS 6,610 KiB; total RSS 181,588 / PSS 145,932
    KiB; dwell 2,400 ms alive yes foot alive yes.
  - Idle CPU (2,000 ms guest window, `clk_tck=100`, roots 222,242): visible
    25 ticks / 250 ms (`cpu_pct_x100=1250`); hidden 0 ticks / 0 ms
    (`cpu_pct_x100=0`).
  - Tasks: visible parent-uinput kernel evdev path via parent Hyprland into
    focused nested Hyprland/foot, marker `abc` (keys=4), completion 98 ms,
    proof ok. Hidden task **NOT_RUN**: pinned Hyprland 0.57.2 has no
    target-bound/hidden-window control-input API; bounded `hyprctl dispatch`
    probe `hl.dsp.send_key_state({ key = "a", state = "pressed" })` failed
    with `hl.send_key_state: 'mods' is required` and
    `send_key_state: 'state' must be "down", "up", or ...`; parent active
    workspace stayed 2 and parent focus unchanged.
  - Recovery: `not_applicable` (killing nested Hyprland is not equivalent to
    a replaceable presentation worker: Hyprland alive after kill yes, inner
    foot alive before yes / after no, outer window gone yes, inner session
    lost yes, proof unchanged yes). Reported as an architectural capability
    difference, not a timing race.
- **Pikes nested baseline raw measurement (same guest/run; authority +
  replaceable nested presenter worker + one unmodified staged foot; no
  Omarchy shell/adapter; `nested-bench-1798471974`):**
  - Candidate setup: authority pid 276, nested presenter worker pid 277
    (session `a97c34d8dccf8efb`, app_id `pikes-a97c34d8dccf8efb`, outer
    window `0x55eedcd432c0`, geometry `1280x720@0,0`), foot pid 280 (child
    281); production default watchdog except court bounded stall settings
    where applicable; trusted controller allowlist enabled for `capture,input`.
  - Cold startup (guest monotonic ms): authority ready 271; outer window
    ready 1,813; inner foot ready 620; total 2,433; startup peak RSS 36,776
    KiB / PSS 22,046 KiB. Visible compositor pids 276,277 RSS 25,880 / PSS
    15,811 KiB; foot pids 280,281 RSS 11,596 / PSS 6,858 KiB; total pids
    276,277,280,281 RSS 37,476 / PSS 22,669 KiB.
  - Hidden memory (parent rule `workspace = "1 silent"` for
    `pikes-a97c34d8dccf8efb`, response ok; parent active workspace 2; focus
    not stolen): compositor pids 276,277 RSS 33,472 / PSS 23,028 KiB; foot
    pids 280,281 RSS 11,644 / PSS 6,906 KiB; total RSS 45,116 / PSS 29,934
    KiB; dwell 2,501 ms stable yes, `hidden_visibility_log_delta=1`, epoch
    1->1, worker pid 277->277 (no restart), parent active workspace 2, focus
    unchanged.
  - Idle CPU (2,000 ms, `clk_tck=100`, roots 276,280): visible 2 ticks /
    20 ms (`cpu_pct_x100=100`); hidden 2 ticks / 20 ms (`cpu_pct_x100=100`).
  - Tasks: visible parent-uinput path via parent Hyprland and nested
    presenter authority into focused foot, marker `abc` (keys=4), completion
    10 ms, proof ok; visible authority control-protocol v5 target-bound
    input marker `def` (4 requests, 16 dispatched events), completion 20 ms,
    proof ok; hidden (outer on parent workspace 1, parent workspace 2)
    control-target marker `ghi` (4 requests, 16 events), completion 56 ms,
    parent active workspace stayed 2, parent focus unchanged, proof ok.
    Wrong-target/focus safety: focused `bench-other`, target `bench-foot`
    (window id 1 vs focused id 2) rejected `not_focused`, both proof files
    unchanged, wrong-window delivery no. Parent hidden placement rule
    `hl.window_rule({ match = { class = "pikes-a97c34d8dccf8efb" },
    workspace = "1 silent" })` response ok; active workspace 2, focus not
    stolen.
  - Presenter recovery (hidden SIGKILL of nested worker): old worker 277
    epoch 1 -> new worker 314 epoch 2; `detect_ms_from_status=0` /
    `detect_us_from_status=0` as recorded, `recover_us_from_status=286,630`,
    wall recovery 321 ms; outer window recreated yes (new PID 314, parent
    reused address `0x55eedcd432c0`) at 453 ms; restored inner headless
    frame byte-exact at 547 ms; inner foot PIDs 280,306 preserved; inner
    connection preserved; no client reconnect; hidden placement preserved
    (outer workspace 1, parent active workspace 2, focus not stolen);
    resumed typing marker `jkl` (16 events) 37 ms. Accepted/active inner
    connections stayed unchanged (accepted 2, active ids `1,2`). Note: not a
    fair timing race against Hyprland's process model (Hyprland lacks a
    replaceable presentation worker; its kill loses the session).
- **Raw comparison table (Pikes vs Hyprland; N=1 QEMU TCG synthetic guest;
  ratio = Pikes/Hyprland, lower is better; NOT native-hardware
  performance):**

  | metric | Pikes | Hyprland | ratio / note |
  |---|---|---|---|
  | startup_total (ms) | 2433 | 7418 | 0.328 |
  | startup_outer (ms) | 1813 | 5804 | 0.312 |
  | visible_total_rss (KiB) | 37476 | 169776 | 0.221 |
  | visible_compositor_rss (KiB) | 25880 | 157948 | 0.164 |
  | visible_compositor_pss (KiB) | 15811 | 127612 | 0.124 |
  | visible_idle_cpu_ms (2000 ms window) | 20 | 250 | 0.080 |
  | visible_uinput_task_ms (abc, 4 keys) | 10 | 98 | 0.102 |
  | hidden_total_rss (KiB) | 45116 | 181588 | 0.248 |
  | hidden_compositor_pss (KiB) | 23028 | 139322 | 0.165 |
  | hidden_idle_cpu_ms (2000 ms window) | 20 | 0 | `NOT_RUN_denominator_zero`; recorded numeric loss (`pikes:20>hyprland:0`) |
  | hidden_total_pss (KiB) | 29934 | 145932 | 0.205 |

  Additional raw rows not in the ratio list: Pikes visible foot RSS/PSS
  11,596/6,858 KiB vs Hyprland 11,828/6,573; hidden foot RSS/PSS
  11,644/6,906 vs 11,868/6,610; hidden compositor RSS 33,472 vs 169,720;
  startup peak RSS/PSS 36,776/22,046 vs 162,152/130,318; hidden/visible total
  RSS growth 1.20x (Pikes) vs 1.07x (Hyprland), though Pikes absolute hidden
  total RSS is lower in this synthetic guest. Pikes visible control task 20
  ms, hidden control task 56 ms, wrong-target `not_focused` rejected with no
  wrong-window delivery; Hyprland hidden task NOT_RUN and recovery
  `not_applicable` (capability differences, not numeric races).
- **Receipt comparison summary:** `comparison_status=COMPARED_QEMU_TCG_SYNTHETIC`,
  scope `SAME_QEMU_TCG_GUEST_SAME_PARENT_HYPRLAND_0.57.2_SAME_UINPUT_LLVMPIPE_SINGLE_INNER_FOOT_SMALL_SAMPLE`.
  Numeric wins (Pikes lower): `startup_total(0.328x)`,
  `startup_outer(0.312x)`, `visible_total_rss(0.221x)`,
  `visible_compositor_rss(0.164x)`, `visible_compositor_pss(0.124x)`,
  `visible_idle_cpu_ms(0.080x)`, `visible_uinput_task_ms(0.102x)`,
  `hidden_total_rss(0.248x)`, `hidden_compositor_pss(0.165x)`,
  `hidden_total_pss(0.205x)`. Numeric losses:
  `hidden_idle_cpu_ms(pikes:20>hyprland:0,ratio_undefined_denominator_zero)`.
  Capability wins recorded: hidden target-bound task supported by Pikes
  authority control v5 vs Hyprland NOT_RUN; wrong-target `not_focused`
  rejection/no wrong-window delivery vs Hyprland lacking equivalent API;
  replaceable presentation worker recovery preserving inner session/PIDs vs
  Hyprland compositor kill losing inner session. Capability losses recorded:
  Hyprland reference includes full desktop compositor stack while Pikes
  candidate is minimal core only (no Omarchy shell/adapter in either);
  Hyprland private `dbus-run-session` is included in its compositor memory/
  startup; nested Hyprland foot launch uses hyprctl dispatch overhead while
  Pikes spawns foot directly.
- **Wins / losses / capability differences (bounded):**
  - Wins (synthetic guest): lower startup, visible/hidden memory, visible
    idle CPU and visible uinput task latency in this single QEMU TCG guest
    run; target-bound control input works for visible and hidden inner foot
    with wrong-window rejection; hidden presenter SIGKILL preserves inner
    PIDs/connections/placement and resumes typing; hidden operation/liveness
    holds without worker restart/epoch advance.
  - Losses / costs (observed): hidden idle CPU was 20 ms for Pikes vs 0 ms
    for Hyprland in the sampled window (zero-denominator loss as recorded);
    Pikes foot PSS slightly higher; Pikes hidden/visible total RSS grew 1.20x
    vs 1.07x; Pikes uses a 2-process authority+worker model (Hyprland tree
    includes a 3rd pid for its private dbus daemon); numbers are synthetic
    TCG guest observations, not native hardware performance.
  - Capability differences (not numeric races): Hyprland 0.57.2 has no
    equivalent target-bound control-input primitive in this pinned build
    (hidden task NOT_RUN, bounded dispatch probe recorded); Hyprland has no
    replaceable presentation worker (killing nested Hyprland loses inner
    clients, so Pikes recovery is an architectural capability difference,
    not an apples-to-apples race).
- **Explicit non-claims:** QEMU TCG + llvmpipe synthetic guest only, not
  native hardware or production latency; one unmodified inner `foot`
  workload (no Chromium/Firefox nested comparison; browser layer not staged
  in the compat guest -> nested browser **NOT RUN**); no physical GPU/DRM/
  scanout/seat/login/input; no Omarchy shell/adapter/Quickshell in either
  candidate; no model-token/screenshot/wrong-window metrics for Hyprland
  internal API (not measured); small sample (single guest run); parent
  Hyprland pinned 0.57.2; comparison ratios/wins/losses are bounded
  synthetic-guest observations with the asymmetries above, not native
  performance claims; production default behavior unchanged, with the
  feature-gated main.rs CLI stub measured within the existing authority SLOC/binary
  ceilings (+15 SLOC, +368 B stripped) and fresh
  `budget-1798472545`/`footprint-1798472591` PASS (no ceiling revision).

## Record: D138 layer-shell popups via `zwlr_layer_surface_v1.get_popup` (working tree on `5a70ec3`)

- **Scope:** essential layer-shell interoperability before stock Omarchy shell
  menu work: `xdg_surface.get_popup` accepts `parent = NULL` (unparented
  hierarchy popup node; committing without a parent posts
  `xdg_surface.not_constructed`), `zwlr_layer_surface_v1.get_popup` validates
  the live same-client popup/layer pair and attaches it to a lazily created
  `NodeRole::Layer` hierarchy root before the popup's initial commit.
  Layer-rooted popups use the layer surface's authoritative placed rectangle
  as parent geometry and constrain to the output rectangle relative to the
  parent; they compose immediately above their parent layer surface within
  its layer band (background < bottom < regular windows < top < overlay; later
  same-layer surfaces stay above earlier popups). Layer unmap/destroy,
  wl_surface destroy and client disconnect send `popup_done` and retire the
  popup tree; layer unmap keeps the layer root for remap; lock dismisses all
  popups, rejects/dismisses commits and does not resurrect popups on unlock;
  worker SIGKILL recovery preserves the authority-owned layer popup scene and
  client connection. Pointer routing/popup-local coordinates/click-to-focus
  map to the parent layer for `on_demand`; grabbing popups get keyboard focus
  and `keyboard_focus_is_layer` prevents WM bindings from stealing their
  keys; serial authorization reuses the existing same-client/seat/layer-root
  user-action provenance path. No new crate, `LAYER_SHELL_VERSION` stays 4,
  no session field; `src/session/mod.rs` raw grew 6,764→6,770.
- **Fresh bounded lab commands (sequential, offline, software-headless):**
  - `./lab/run doctor`: PASS.
  - `./lab/run fmt-fix` (`fmt-fix-1798473818`), `./lab/run fmt`
    (`fmt-1798473832`), `./lab/run clippy` (`clippy-1798473820`): PASS.
  - `./lab/run test` (`test-1798473837`): PASS, **404 passed / 0 failed /
    39 ignored**, including `tests/layer_popups.rs` **10/10** (deferred
    initial configure, configure constraint/stacking/unmap/remap, pointer
    routing/grab capture/dismissal, keyboard focus/WM shortcuts/on-demand,
    serial authorization single-use/wrong client/seat/focus-enter/key-release,
    nested tree and destroy/disconnect cleanup, lock dismissal/rejection/
    unlock isolation, protocol errors, hierarchy bound, worker SIGKILL
    recovery with preserved connection). Existing `layer_shell`,
    `surface_hierarchy`, `hostile`, `wm` etc. remain PASS.
  - `./lab/run layer-court` (`layer-court-1798473722`): PASS 2/2 (real
    unmodified waybar panel + foot terminal regressions, panel stacking/input
    and worker-kill recovery).
  - `./lab/run surface-hierarchy-court`
    (`surface-hierarchy-court-1798473728`): PASS (decoration/server-side and
    8 worker-kill recoveries, fd 17/17, RSS 8,960 KiB).
  - `./lab/run budget` (`budget-1798474048`): PASS after deliberate measured
    ceiling revision: authority **38,413/38,600 SLOC** in 42 files
    (`wayland.rs` 2,893, `surface.rs` 2,771, `session/mod.rs` raw
    6,770/6,800), renderer 1,943/1,980, nested presenter 1,214/1,225,
    adapter Rust 1,599/1,600, deployment **43,169/43,400 SLOC**, unstripped
    authority 33,254,592/33,500,000 B, stripped authority
    **3,710,400/3,780,000 B** (revised from 3,680,000 B; +32,104 B / +0.9%,
    69,600 B headroom), combined deployment stripped
    **4,325,576/4,400,000 B** (revised from 4,300,000 B, 74,424 B headroom),
    adapter 2,074,800/2,500,000 B and 615,176/1,048,576 B, deps 64/70/125,
    ready RSS 5,024/6,144 KiB, idle 0 ns/0 context switches, perf and
    interference targets PASS.
  - `./lab/run footprint` (`footprint-1798474060`): PASS,
    `budget_verdict=yes`, stripped authority 3,710,400/3,780,000 B, stripped
    deployment 4,325,576/4,400,000 B, adapter 615,176/1,048,576 B,
    baseline RSS 5,052/6,144 KiB, deps 64/70, hook strings absent, no Lua
    linkage.
- **Not run / non-claims:** physical GPU/DRM/scanout, physical input/seat/
  login/PAM, nested/guest/accelerated layer-popup paths, real unmodified
  Omarchy/Quickshell shell menus, full layer-shell/IME/SSD toolkit are NOT
  RUN and not claimed. Layer popup reactive reconstrain/`xdg_popup.reposition`
  share the existing geometry path but have no dedicated layer-popup
  integration test; depth-limit enforcement is not directly exercised (node
  count bound is). All evidence is bounded software-headless SHM/worker
  synthetic in the lab container. See `docs/contracts.md` §48, D138.

## Record: D139 shared surface-local coordinates and popup/grab correctness (commits `3432a92` + `f9a73a4`)

- **Scope:** combined correctness bundle across two commits. `3432a92`
  introduces the pure allocation-free `SurfaceMapping` in
  `src/core/surface.rs` (visible output rectangle + surface-local origin;
  `InputRect` re-export in `src/core/input.rs`) and shared placement helpers
  `PlacedNode::input_mapping()`, `layer_input_mapping()`,
  `wm_toplevel_input_mapping()` across placement, hit-testing, capture content
  coordinates, control-plane prediction and authorized agent input; WM mapping
  clamps visible geometry to the tile while preserving geometry origin, and
  hierarchy/unmanaged mapping uses placed layer `src_x`/`src_y` and tile.
  `f9a73a4` fixes `apply_hierarchy_commit` null-buffer popup lifecycle
  distinction (awaiting initial configure / configured-but-unmapped /
  previously mapped / dismissed-retired: pre-map `attach(NULL)` preserves
  node/configured/applied state and completes callbacks without `popup_done`,
  removal or scene change; mapped unmap dismisses/removes exactly once; no
  resurrection), adds shared `subtree_keys()`/`subtree_height()` with
  `dismiss_layer_popups()` retiring complete mixed popup+subsurface subtrees
  (popup_done only to Popup nodes in reverse creation order, layer root
  retained; reused by `remove_popup_nodes`/`retire_hierarchy_nodes`/
  `destroy_popup_cleanup`), includes layer-rooted popup subsurfaces in layer
  input ordering with visible scene stack index/clip, makes nested layer popup
  descendants inherit the output-rect constraint via hierarchy-root detection
  (toplevel-rooted nested popups keep usable area), enforces
  `depth(parent)+1+subtree_height(child) <= MAX_HIERARCHY_DEPTH` on attach and
  per pending-subsurface edge (dropping over-deep pending edges), and adds
  bounded paired key-action tracking (`grant_key_serial`, surface/seat/keycode)
  where paired press/release share strict single-use popup-grab authorization
  (consuming one invalidates both; unpaired release is clipboard-only; grants
  clear on lock/connection/seat). `handle_popup_grab` keeps `invalid_grab` for
  structural violations while serial 0/unknown/reused/unpaired/focus-enter,
  wrong connection/seat, unauthorized target, unbound/wrong-owner seat and
  lock denial gracefully dismiss the popup subtree with `popup_done`/scene/
  input retirement and no protocol error/disconnect. `tests/surface_hierarchy.rs::window_geometry_offsets_hit_testing_and_clamping`
  was updated for geometry/clamping pointer correspondence, and
  `tests/capture_window.rs::capture_content_pixel_and_pointer_local_coordinates_correspond`
  verifies capture pixel ↔ physical/authorized-input correspondence.
- **Recorded artifacts (bounded software-headless synthetic; not rerun for this documentation-only change):**
  - Coordinate commit (`3432a92`): `budget-1798476327` PASS,
    `test-1798476205` PASS (410 passed / 0 failed / 39 ignored),
    `capture-court-1798476278` PASS, `agent-input-court-1798476281` PASS,
    `real-apps-court-1798476284` 10/10 PASS, `browser-court-1798476290`
    9/9 PASS.
  - Popup bundle (`f9a73a4`, final): `budget-1798477304` PASS,
    `footprint-1798477337` `budget_verdict=yes`, `test-1798477340`
    **417 passed / 0 failed / 39 ignored**, `layer-court-1798477207` PASS,
    `surface-hierarchy-court-1798477204` PASS,
    `real-apps-court-1798477211` 10/10 PASS, `browser-court-1798477217`
    9/9 PASS.
  - Deliberate measured budget revision already present in `lab/budgets.env`
    D139: authority SLOC 38,600→**39,400**, deployment 43,400→**44,200**,
    unstripped authority 33,500,000→**34,000,000 B**. Measured after both
    commits: authority **38,744 SLOC in 42 files**, deployment **43,500 SLOC**,
    unstripped authority **33,566,088 B**, stripped authority
    **3,739,936/3,780,000 B**, deployment stripped **4,355,112/4,400,000 B**,
    ready RSS baseline **5,196/6,144 KiB** as recorded in the budget comment
    (`budget-1798477304` ready RSS 5,264/6,144 KiB and `footprint-1798477337`
    baseline 5,284/6,144 KiB stayed within the unchanged ceiling), deps
    64/70/125, renderer 1,943/1,980, nested presenter 1,214/1,225, adapter
    1,599/1,600.
- **Not run / non-claims:** real unmodified Omarchy/Quickshell shell and
  stock shell acceptance, physical GPU/DRM/KMS scanout and physical input/
  seat/logind/VT/PAM are NOT RUN/not claimed. Evidence is bounded
  software-headless SHM/worker synthetic in the lab container. See
  `docs/contracts.md` §49 and D139.

## Record: D140 independent 1080p+ capture bounds (commit `5d4014a` on `f9a73a4`)

- **Scope:** replace the 1024×1024/1,048,576-pixel capture ceiling with
  independent checked bounds in `src/core/mod.rs`:
  `MAX_CAPTURE_DIM=4096`, `MAX_CAPTURE_PIXELS=8_388_608`,
  `MAX_CAPTURE_BYTES=pixels*3`, `MAX_CAPTURE_FILE_BYTES=MAX_CAPTURE_BYTES+64`,
  `MAX_CAPTURE_WORKING_BYTES=MAX_CAPTURE_PIXELS*4+MAX_CAPTURE_FILE_BYTES`
  (~56 MiB transient worker xRGB compose + PPM), `MAX_PENDING_CAPTURES=4` and
  `MAX_PENDING_CAPTURE_BYTES=64 MiB` aggregate pending payload metadata.
  Checked helpers `capture_payload_bytes`, `capture_file_bytes`,
  `capture_working_bytes`, `capture_geometry_fits` and
  `capture_pending_budget_allows` are shared by authority, worker and IPC.
  The worker rejects over-bound geometry before allocating/composing/writing
  output; pending aggregate payload accounting rejects with `busy`; the
  authority allocates no pixels and retains no permanent framebuffer;
  `capabilities.limits` schema adds `max_capture_dim`,
  `max_capture_pixels`, `max_capture_file_bytes`,
  `max_capture_working_bytes`, `max_pending_captures` and
  `max_pending_capture_bytes`. `tests/capture_window.rs` adds pixel overage
  `4096×2049` via edge subsurfaces → `capture_too_large` (no fd/pixels/healthy
  connection) and a full 1920×1080 oracle verifying PPM header/pixels/length/
  hash, `fresh_worker`, unchanged worker PID and bounded idle RSS (printed
  `image_bytes=6220817 authority_rss_before_kib=16744 after=16752
  worker_rss_before=23036 after=23100`); unit tests cover core/worker/IPC/
  session capture/control-plane validation.
- **Fresh recorded commands/artifacts on committed tree (bounded software-headless synthetic):**
  - `./lab/run budget` (`budget-1798477945`): PASS — authority
    **38,822/39,400 SLOC in 42 files**, deployment **43,571/44,200 SLOC**,
    unstripped authority **33,571,856/34,000,000 B**, stripped authority
    **3,739,608/3,780,000 B**, deployment stripped **4,354,784/4,400,000 B**,
    ready RSS **5,048/6,144 KiB**, deps 64/70/125, renderer **1,936/1,980**,
    adapter **1,599/1,600**, nested presenter **1,214/1,225**.
  - `./lab/run footprint` (`footprint-1798477952`): PASS,
    `budget_verdict=yes`, baseline RSS **5,184/6,144 KiB**; both `budget` and
    `footprint` were rerun fresh on the committed tree at 1798477945/
    1798477952.
  - `./lab/run test` (`test-1798477758`): PASS, **422 passed / 0 failed /
    39 ignored** (includes `capture_large_1080p_window_with_bounded_idle_resources`
    and updated oversized-target test).
  - `./lab/run capture-court` (`capture-court-1798477755`): PASS;
    `./lab/run agent-input-court` (`agent-input-court-1798477823`): PASS;
    `./lab/run real-apps-court` (`real-apps-court-1798477879`): 10/10 PASS.
  - Recorded subagent formatting/clippy artifacts `fmt-1798477739` and
    `clippy-1798477725`: PASS (cited as recorded; not rerun by this
    documentation-only change).
- **Not run / non-claims:** direct >4096 dimension integration case is
  unreachable because `MAX_SURFACE_DIM` is also 4096 and layer validation
  rejects larger placed tiles; dimension overage is covered by shared-
  validator/worker/IPC unit tests while pixel overage is covered end-to-end.
  Evidence is software-headless synthetic only; no physical GPU/capture/DRM
  evidence and no real 4K application court are claimed. See
  `docs/contracts.md` §50 and D140.

## Record: D141 real-application oracles — capture-driven Chromium and real GTK3 + gtk-layer-shell bar (commits `6c0a7a9` + `cc4b6ef`)

- **Code state / scope:** test-only diffs, no production authority/worker/
  control-plane, dependency, image pin or `lab/budgets.env` change.
  `6c0a7a9` modifies `tests/browser_court.rs` (604 insertions); `cc4b6ef` adds
  `tests/fixtures/gtk_layer_bar.c` and extends `tests/real_apps_court.rs`
  (1,583 insertions total). Because only test files changed, production SLOC/
  binary/footprint remain the D140 baseline (`budget-1798477945` PASS /
  `footprint-1798477952` `budget_verdict=yes`) and no fresh budget measurement
  was rerun; the default suite gained two ignored tests (`test-1798483713`:
  422 passed / 0 failed / 41 ignored; previously 39 ignored).
- **Capture-driven Chromium (`tests/browser_court.rs`):** added pure pixel
  observation helpers (`CapturedPixels`, `PixelRect`, 4-connected
  `find_solid_color` with ±8 per-channel tolerance, `detect_dark_border`,
  `assert_detected_dims`, `assert_solid_density`, `rect_pixel_diff`) and a new
  scenario after Scenario 3 ("capture-driven form + menu task"). It captures
  a fresh 320x240 Chromium frame, detects the input border, blue submit button
  and green custom toggle from pixels (no blind INPUT/SUBMIT/CUSTOM
  coordinates), types `CaptureDriven7`, waits for title `name=CaptureDriven7`
  plus localized input-rect pixel diff, clicks the detected submit center,
  waits for `submit=CaptureDriven7` plus capture hash/content change, opens
  the custom menu via the detected toggle, detects beta row `#cccccc` in the
  right-half region, clicks the detected beta center, waits for `custom=Two`
  and confirms beta pixels gone; it verifies unrelated window keys/buttons/
  enters unchanged, `keys_down`/modifiers 0, and the raw-leak list. Final
  detected coordinates: `input=(125,30) submit=(65,70) toggle=(234,110)
  beta=(234,171)`.
  - **Commands / results (bounded software-headless):** `./lab/run
    browser-court` final `browser-court-1798478670` **PASS**
    (`test result: ok. 1 passed`), scenarios=10/10, `elapsed_ms=6367`,
    Chromium 159.0.8154.112 Arch Linux, native select PASS,
    `agent_input_events=10`, `typed_key_events=48`, `chromium_rss_kib=212488`,
    `container_memory_peak=235200512`, oom 0. Earlier
    `browser-court-1798478610` **PASS** (before moving Scenario 2b after
    Scenario 3; 11 agent input events, `elapsed_ms=6445`, peak 240,250,880 B).
    Recorded `fmt-1798478602` / `fmt-1798478666` / `clippy-1798478606` **PASS**.
  - **Non-claims:** fixed local fixture page, software-headless 320x240, one
    Chromium; not Firefox/Electron/general browser/GPU/nested/physical;
    detection depends on the fixture's documented CSS colors within ±8 plus
    defensive size/density checks; no full menu item automation beyond the
    fixture.
- **Real GTK3 + gtk-layer-shell bar (`tests/fixtures/gtk_layer_bar.c`,
  `tests/real_apps_court.rs`):** a real GTK3 + gtk-layer-shell 0.10.1 layer bar
  is compiled offline with gcc + pkg-config (`gtk-layer-shell-0 gtk+-3.0`):
  Top layer namespace `pikes-gtk-layer-bar` (len 19), anchors top+sides (13),
  requested 0x24, exclusive zone 24, keyboard OnDemand (2), configured
  320x24; a real `GtkMenu` (`One`, `More` with real submenu `Sub A`/`Sub B`)
  via `gtk_menu_popup_at_widget`, bounded app-log oracle. New ignored test
  `real_gtk_layer_shell_bar_menu_submenu_recovery` (separate session) verifies
  layer configure/layout/usable area `0,24,320,216`, exact bar pixels
  `#203040`/button `#2e7d32`, menu scene `surface 1:5 x=16 y=24 140x60
  stack=1`, submenu scene `1:6 x=140 y=54 180x60 stack=2 constrained=yes`,
  item geometry from app log + scene placement, pointer/keyboard grab focus,
  activation `menu-activated=one` and `submenu-activated=sub-b`, item/Escape/
  outside-click dismissals, 5 menu opens/closes, 2 submenu maps/closes, popup
  removal, byte-exact bar-only pixels, no resurrection, focus return, and
  hidden-scene worker SIGKILL recovery (`epoch 1->2`, worker 98->134,
  accepted_connections=1/active=1/connection_ids=1, restored byte-exact
  pixels/scene, connection preserved, post-recovery `Sub B` activation).
  - **Commands / results:** `./lab/run real-apps-court`
    `real-apps-court-1798481392` **PASS** (`test result: ok. 2 passed`):
    existing matrix summary `test=real_apps_court_matrix_summary result=PASS
    ... scenarios=10/10 elapsed_ms=3379` plus
    `real-apps-court-layer-bar.txt`:
    `layer-bar PASS backend=software-headless
    toolkits=gtk3-3.24.52+gtk-layer-shell-0.10.1 bar=320x24 zone=24 menus=5
    popup_layers=2 recovery_epoch=1->2 elapsed_ms=1743`; container duration
    7 s, peak 385,560,576 B, oom 0. Recorded `fmt-1798481366`,
    `fmt-1798481384`, `clippy-1798481389` **PASS** (`clippy-1798481371`
    failed on test-only `let_unit_value` lints before the fix).
  - **Non-claims:** synthetic software-headless real toolkit fixture (not
    waybar/Quickshell/Mousepad/Chromium); no physical GPU;
    `gtk-layer-shell` requests width 0 for left+right anchors and Pikes
    configures 320x24 (documented); no full layer-shell/toolkit coverage.
- **Cross-court suite check:** default `./lab/run test` (`test-1798483713`)
  **422 passed / 0 failed / 41 ignored**; this is the current default-suite
  result. See `docs/contracts.md` §44, §45, §51 and D141.

## Record: D142 10 alternating paired nested trials (commit `5582694`)

- **Code state / scope:** `src/backend/nested_bench.rs`, `lab/nested_court.sh`,
  `lab/run`, `lab/manifest.env`. Guest-only non-default `nested-court` feature
  harness; no production authority behavior, `src/main.rs`, image/lock pin,
  Cargo dependency or `lab/budgets.env` change. `--trials N` defaults to 10
  and accepts 1..=64; `./lab/run nested-bench [--seed N] [--max-seconds N]
  [--trials N]` passes through `lab/nested_court.sh --mode bench` -> guest
  court-config -> `pikes-bin nested-bench --trials N`. Manifest defaults:
  `PIKES_NESTED_BENCH_TIMEOUT=1500`, `PIKES_GUEST_NESTED_BENCH_TRIALS=10`,
  `PIKES_GUEST_NESTED_BENCH_MAX_SECONDS=900`,
  `PIKES_GUEST_NESTED_BENCH_TIMEOUT=1020`; the latent bug where bench mode
  used `PIKES_GUEST_NESTED_TIMEOUT` is fixed.
- **Trial isolation / failure / stats:** per-trial base `<base>/trial-NN`
  with fresh runtime/fixtures/logs/markers; alternating order (even
  reference-first, odd Pikes-first); bounded cleanup/workspace restore;
  per-trial metric snapshots; reference SKIP/FAIL recorded honestly; Pikes
  failure stops; incomplete pairs yield
  `comparison_status=NOT_RUN_INCOMPLETE_PAIRS` with no fabricated ratios/wins/
  losses; timeout fails with trial index/completed count. Over complete pairs:
  median average of middle two for even n; p95 nearest-rank `ceil(0.95n)`
  (n=10 equals max); population SD divisor n; paired delta Pikes−Hyprland;
  ratio-of-medians primary; per-trial paired ratio when Hyprland>0
  (median/min/max plus zero-denominator count); zero denominator =
  `NOT_RUN_denominator_zero`, numeric loss if Pikes median>0. 14 metrics:
  startup_total, startup_outer, visible_startup_peak_pss, visible_total_rss/
  pss, visible_compositor_rss/pss, visible_idle_cpu_ms,
  visible_uinput_task_ms, hidden_total_rss/pss, hidden_compositor_rss/pss,
  hidden_idle_cpu_ms. Process trees: Pikes compositor = authority +
  replaceable nested presenter worker; Hyprland compositor = Hyprland +
  private dbus daemon stack; totals include inner foot + child; no Omarchy
  shell/adapter in either and no browser. Receipt schema `nested-bench/1`
  extended with trial counts, aggregate metrics and compact `trial_records`;
  bounded `nested-bench-trials.tsv` (49 cols); per-trial attempt logs copied
  as `trial-NN-hypr-nested-attempt-M.log`; `NON_CLAIMS` updated to
  `repeated_paired_trials_same_single_guest_not_hardware` (removed
  `small_sample_single_guest_run`).
- **Commands / artifacts:** recorded `fmt-1798482551`,
  `clippy-1798482553`, feature clippy `shell-1798482553` **PASS**. Smoke
  `./lab/run nested-bench --trials 2` `nested-bench-1798481944` **PASS** 2/2
  pairs (guest_wall 93 s, container 106 s, serial 42,441 B, peak
  1,822,076,928 B, oom 0); initial full `nested-bench-1798482067` **PASS**
  10/10 (guest_wall 403 s, container 407 s, serial 150,339 B, peak
  2,134,663,168 B, oom 0); final post-label-fix default
  `nested-bench-1798482560` **PASS** 10/10 complete pairs (guest_wall 426 s,
  container 438 s, build 8 s, serial_bytes 150,362, memory.peak 2,194,862,080
  B, qemu_exit 0, timed_out no, OOM kills 0).
- **Final aggregate (`nested-bench-1798482560`, n=10, complete pairs; all
  values from console `aggregate=metric=` lines):**

  | Metric | Pikes median (mean, p95, sd) | Hyprland median (mean, p95, sd) | delta median | ratio of medians | paired ratio median [min..max] |
  |---|---|---|---|---|---|
  | startup_total (ms) | 2031.500 (2232.800, 3670, 495.286) | 5964 (6734.100, 11611, 1790.125) | -3889.500 | 0.341 | 0.353 [0.174..0.646] |
  | startup_outer (ms) | 1485.500 (1575.800, 2090, 197.553) | 4393.500 (5110.800, 8977, 1468.578) | -2906.500 | 0.338 | 0.337 [0.164..0.476] |
  | visible_startup_peak_pss (KiB) | 22603.500 (22424.300, 22669, 328.909) | 132043 (133418.900, 141677, 5477.181) | -109969.500 | 0.171 | 0.167 [0.158..0.178] |
  | visible_total_rss (KiB) | 38650 (38592.800, 38840, 295.664) | 173344 (173116, 178668, 4204.092) | -134600 | 0.223 | 0.224 [0.216..0.230] |
  | visible_total_pss (KiB) | 22756 (22761.200, 22811, 20.716) | 136704 (136577.200, 141985, 4047.847) | -113936 | 0.166 | 0.167 [0.160..0.173] |
  | visible_compositor_rss (KiB) | 27052 (26983.200, 27220, 300.196) | 161488 (161262.400, 166820, 4203.142) | -134344 | 0.168 | 0.168 [0.162..0.173] |
  | visible_compositor_pss (KiB) | 15897 (15903.500, 15947, 27.296) | 130231 (130091.700, 135514, 4059.566) | -114310.500 | 0.122 | 0.122 [0.117..0.127] |
  | visible_idle_cpu_ms | 20 (21, 40, 8.307) | 315 (324, 490, 65.452) | -295 | 0.063 | 0.064 [0.020..0.115] |
  | visible_uinput_task_ms | 10 (13.900, 48, 11.371) | 120 (107.300, 201, 58.786) | -110 | 0.083 | 0.086 [0.062..0.588] |
  | hidden_total_rss (KiB) | 46344 (46341.200, 46632, 283.854) | 177780 (178581.600, 186756, 6748.034) | -131364 | 0.261 | 0.261 [0.248..0.276] |
  | hidden_total_pss (KiB) | 30065 (30072.600, 30117, 20.910) | 141174 (142034.700, 150057, 6577.387) | -111103 | 0.213 | 0.213 [0.200..0.228] |
  | hidden_compositor_rss (KiB) | 34702 (34686.800, 34968, 288.672) | 165890 (166688.800, 174852, 6741.122) | -131132 | 0.209 | 0.210 [0.198..0.223] |
  | hidden_compositor_pss (KiB) | 23166.500 (23170.100, 23218, 26.155) | 134657 (135510.300, 143546, 6589.121) | -111497.500 | 0.172 | 0.172 [0.161..0.185] |
  | hidden_idle_cpu_ms | 20 (20, 30, 8.944) | 0 (2, 10, 4) | +20 | NOT_RUN_denominator_zero | n=2, 3.000 [3.000..3.000], zero_denom_trials=8 |

  - `comparison=status=COMPARED_QEMU_TCG_SYNTHETIC ... trials_requested=10
    trials_paired_complete=10 order=alternating
    stats=median_primary_p95_nearest_rank_sd_population
    ratio=ratio_of_medians`; numeric wins = 13 metrics
    (`startup_total` 0.341x, `startup_outer` 0.338x,
    `visible_startup_peak_pss` 0.171x, `visible_total_rss` 0.223x,
    `visible_total_pss` 0.166x, `visible_compositor_rss` 0.168x,
    `visible_compositor_pss` 0.122x, `visible_idle_cpu_ms` 0.063x,
    `visible_uinput_task_ms` 0.083x, `hidden_total_rss` 0.261x,
    `hidden_total_pss` 0.213x, `hidden_compositor_rss` 0.209x,
    `hidden_compositor_pss` 0.172x); numeric loss = `hidden_idle_cpu_ms`
    (Pikes median 20 ms > Hyprland median 0 ms, ratio undefined denominator
    zero).
  - **Functional counts (all 10/10):** Pikes `visible_uinput_task_ok`,
    `visible_control_task_ok`, `hidden_task_ok`, `hidden_stable`,
    `hidden_task_parent_focus_unchanged`, `wrong_target_rejected`,
    `wrong_target_wrong_window_delivery=no`, `wrong_target_proof_unchanged`,
    `recovery_status=PASS`, `recovery_latest_inner_restored_byte_exact`,
    `recovery_inner_connection_preserved`, `recovery_no_client_reconnect`,
    `recovery_hidden_placement_preserved`; Hyprland
    `visible_uinput_task_ok`, `hidden_focus_unchanged`, `hidden_focus_stolen=no`,
    `hidden_task_parent_focus_unchanged`, `hidden_alive`, `hidden_foot_alive`,
    `hidden_rule_installed`, `recovery_outer_window_gone`,
    `recovery_inner_session_lost`. Hyprland hidden target-bound task remained
    NOT_RUN all 10 trials; Hyprland recovery `not_applicable`.
- **Non-claims:** one synthetic QEMU TCG llvmpipe guest, same parent Hyprland
  0.57.2, one foot workload, no browser/Omarchy shell/adapter, not hardware/
  native; Hyprland reference includes full compositor stack/private dbus/
  `hyprctl` dispatch foot launch; Pikes minimal core; p95 nearest-rank n=10
  equals max; no production authority/default-suite change (`src/main.rs`
  unchanged); budget not rerun for harness-only changes because production
  sources unchanged. See `docs/contracts.md` §47, §52 and D142.

## Record: D143 unmodified pinned Omarchy shell bring-up court (commit `2859d84`)

- **Code state / scope:** test-only addition to `tests/omarchy_court.rs`
  (1,856 insertions), no production authority/adapter/worker code, dependency,
  image pin or `lab/budgets.env` change. New ignored test
  `unmodified_omarchy_shell_layer_ipc_menu_worker_recovery` launches the actual
  unmodified pinned `/usr/share/omarchy/shell` via `quickshell -n -p
  /usr/share/omarchy/shell` against Pikes `--wm --theme` software-headless
  320x240 with isolated HOME/XDG/runtime, `OMARCHY_PATH=/usr/share/omarchy`,
  and direct `qs ipc -n -p /usr/share/omarchy/shell call -- ...` (not the
  `omarchy-shell` CLI because the pinned image lacks `socat`).
- **Observed / verified (`omarchy-court-1798483632`):** four startup layers
  mapped/configured, usable area `0,26,320,214`: bar `1:2` Layer=Top(2)
  anchors=13 req 0x26 zone=26 geom 0,0,320,26 keyboard=0 namespace_len=11
  (`omarchy-bar`); bottom `1:4` Layer=Bottom(1) anchors=13 req 0x39 zone=-1
  geom 320x39 namespace_len=16; background `1:6` Layer=Background(0)
  anchors=15 geom 320x240 namespace_len=18; second top panel `1:8` Layer=Top(2)
  anchors=11 req 399x0 zone=-1 geom -79,0,399x240 namespace_len=21. Shell
  ping `ok`; 44 plugins; `omarchy.bar` enabled+active; `omarchy.menu`
  enabled/known kinds include `menu`. Toggling the menu opens real Overlay
  layer `1:10` (layer=3, anchors=15, req 0x0, zone=-1, keyboard=1, geom
  0,0,320,240, namespace_len=12 = `omarchy-menu`) at highest scene stack
  index 4 kind overlay; output hash changes (final `0x1907840007c5b6ab` →
  `0xa68f06dce29e521b`, bar non-bg 5656, full non-bg 29964, distinct colors
  538) and overlay render checks pass. Hide returns to 4 layers/base scene/
  baseline output hash; reopen works. Worker SIGKILL with the menu open:
  epoch 1→2, worker PID 124→1871 (final), shell PID 125 unchanged,
  accepted/active/connection ids 6/1/1 unchanged, layer layout/scene match
  pre-kill, recovered output epoch 2 and `diff_pixels=0` byte-exact when no
  client commit occurs, `commits` 44→44 and `scene_generation` 46→46
  unchanged, `recovery_recover_us=6412` final (earlier artifact
  `omarchy-court-1798483578` recorded 5522), post-recovery ping/hide/reopen/
  hide all ok. Shell log clean of fatal protocol errors; expected warnings
  counted: `warn_hyprland_instance_signature_unset=1`,
  `warn_hyprland_ipc_errors=6`, `warn_hyprctl_missing=4`,
  `warn_dbus_unavailable=8`, `warn_pipewire_unavailable=1`,
  `warn_network_unavailable=1`, `warn_python3_missing=25`,
  `warn_inotifywait_missing=1`, `warn_theme_state_missing=1`,
  `warn_qt_abi_mismatch=1`; `socat_present=false`;
  `omarchy_shell_cli_used=false`; shell descendants reaped/session quit;
  `elapsed_ms=2479`.
- **Commands / results:** final `./lab/run omarchy-court`
  `omarchy-court-1798483632` **PASS** 2/2 (`test result: ok. 2 passed; 0
  failed`), container duration 4 s, memory.peak 259,010,560 B, oom 0; earlier
  `omarchy-court-1798483578` **PASS** 2/2; `doctor-1798483466`,
  `fmt-1798483575`, `clippy-1798483577` **PASS** (also `fmt-1798483503`,
  `fmt-1798483513`, `clippy-1798483515`, `fmt-1798483620`,
  `fmt-1798483629` **PASS**; initial `clippy-1798483506` failed on a test-only
  type mismatch before the fix). Default suite `./lab/run test`
  (`test-1798483713`) **422 passed / 0 failed / 41 ignored** (ignored 39→41
  for the new ignored tests in `real_apps_court` and `omarchy_court`).
- **Non-claims / gaps:** not a full Omarchy desktop; `HYPRLAND_INSTANCE_SIGNATURE`
  unset and `hyprctl` absent, so `Quickshell.Hyprland` IPC (monitors/
  workspaces/toplevels/active-window), dock, global shortcuts, dispatch and
  `hyprctl` commands are NOT RUN; `omarchy-shell` CLI not used because pinned
  image lacks `socat` (direct `qs ipc` used); no DBus/PipeWire/NetworkManager/
  UPower/PAM/polkit/network/audio/tray functionality in the minimal lab
  container; no `python3`/agent collectors; no physical GPU/DRM/input/seat/
  login; menu overlay layer/scene/output observed but full menu item
  functionality NOT verified because Hyprland IPC is absent; synthetic
  keyboard Escape NOT RUN (menu key handling not deterministic in the minimal
  image); pinned unmodified Omarchy shell 4.6.3 tree at 320x240
  software-headless only. See `docs/contracts.md` §28, §53 and D143.

## Record: D144 external Hyprland IPC compatibility adapter, authority state/commands and real-shell IPC court (commits `3d77332`, `67da531`, `abae9d3`)

- **Code state / scope:** three commits, no new crate, dependency, image pin or
  Python. `3d77332`: additive `omarchy-state` fields (`session_id`,
  `output_name=HEADLESS-1`, `output_width`, `output_height`, `output_scale=1`,
  per-window `window_meta=<conn:surf>,<window_id>,<floating>,<fullscreen>`
  emitted immediately after each `window=` line with atomic truncation so a
  window without meta is never emitted; v=1 unchanged; old `omarchy-adapter`
  parser ignores additive keys), closed typed ctl commands
  `omarchy-focus-window ID`, `omarchy-focus-direction left|right|up|down`,
  `omarchy-move-window ID WORKSPACE [follow|nofollow]`,
  `omarchy-close-window ID`, `omarchy-toggle-float ID`,
  `omarchy-toggle-fullscreen ID` reusing `WmCommand`/`Direction`, the shared
  WM/lock guard, strict parsing, unknown/non-WM/id-based rejection with
  `err wm disabled`/`err locked`/`err unknown window`; new
  `tests/omarchy_commands.rs`. `67da531`: standalone external
  `pikes-compat-hypr` (`src/bin/pikes-compat-hypr.rs`, std-only thin
  CLI/socket loop) + pure std-only `src/compat_adapter/hypr_ipc.rs`
  (protocol/state/JSON/event/dispatch parser; no `pikes::`, no I/O/process;
  unit tests at end) + default-suite `tests/hypr_ipc_adapter.rs`; budget/lab
  updates (`tests/architecture_budget.rs` sums production SLOC across all
  `src/compat_adapter/**` + `src/bin/**` and adds
  `external_hyprland_adapter_is_separate_and_bounded`; `lab/budget.sh`/
  `lab/run footprint` measure `pikes-compat-hypr` and include it in complete
  deployment stripped bytes `authority + pikes-compat-lua + pikes-compat-hypr`;
  `lab/budgets.env` measured revisions below). `abae9d3`: test-only new
  ignored test
  `tests/omarchy_court.rs::unmodified_omarchy_shell_consumes_external_hyprland_ipc_adapter`
  (existing slice and D143 tests unchanged).
- **Adapter semantics / bounds:** CLI `pikes-compat-hypr --runtime-dir DIR
  --signature SIG [--interval-ms N] [--log PATH]`; signature 1..=64 bytes of
  `[A-Za-z0-9._-]`; interval 20..=1000 ms strictly validated. Socket dir
  strictly `<XDG_RUNTIME_DIR>/hypr/<SIG>` (requires absolute
  `XDG_RUNTIME_DIR`, no `/tmp` fallback); dirs 0700/sockets 0600; symlink/dir
  collisions refused; stale socket unlink/rebind. Initial bounded
  `omarchy-state` fetch with retry, 2 s ctl timeouts, 64 KiB ctl cap;
  single-threaded nonblocking request/event loop; request max 4096 bytes, one
  request/connection, Quickshell-like no-EOF-required response in one write no
  trailing newline; balanced-parenthesis dispatch completion so chunked
  requests cannot end early; event clients max 8, nonblocking 64 KiB
  per-client queue, slow/overflow clients dropped; log capped 64 KiB closed
  event/count/error tokens only (no titles/app_ids/raw expressions). Queries:
  `j/status` -> `{"configProvider":"lua"}`; `j/monitors` single synthetic
  `HEADLESS-1` monitor (id 0, output width/height/scale from state, synthetic
  96-DPI physical dimensions, refresh 60.0, focused true, activeWorkspace
  numeric id/name without hex address, reserved clamped from usable area,
  availableModes); `j/workspaces` active+occupied sorted ids with numeric
  names, monitor `HEADLESS-1`, monitorID 0, windows, `hasfullscreen`,
  `tiledLayout:dwindle`; `j/clients` deterministic order, synthetic stable
  `address:"0x<window_id>"`, class/initialClass app_id, title/initialTitle,
  pid 0, workspace id/name, monitor 0, at/size, floating,
  fullscreen/fullscreenClient 2 if fullscreen else 0, pinned false, tags [],
  hidden false, mapped true, focusHistoryID 0 for focused else deterministic,
  stableId. Unknown -> `unknown request`; malformed/oversized -> `invalid
  request`; dispatch returns exact `ok` only when authority response starts
  with `ok`, else bounded safe `err ...`/`unsupported request`/`authority
  unavailable`. Closed dispatch subset: `o.workspaces.focus(<slot>,
  "<output>")` -> `omarchy-workspace N`; `hl.dsp.focus({workspace="N"})`;
  `hl.dsp.focus({monitor="HEADLESS-1"})` no-op;
  `hl.dsp.focus({window="address:<hex>"})` and `hl.get_window(...)` form;
  `hl.dsp.focus({direction="l"|"r"|"u"|"d"})`;
  `hl.dsp.window.set_prop(no_anim "1"|"unset")` no-op;
  `hl.dsp.window.move({workspace="N", follow=true|false optional default
  true, window=...})`; `hl.dsp.window.close`;
  `hl.dsp.window.float({action="toggle"|"on"|"off"})`;
  `hl.dsp.window.fullscreen({mode="fullscreen"})`. Address optional `0x`,
  1..=16 hex resolves to snapshot `window_id`. Explicitly rejects relative/
  special/named workspaces, `maximized`, unknown/extra/duplicate fields,
  escapes, control chars, multiline Lua functions,
  `hl.dsp.layout/global/exec_cmd`, `alter_zorder/pin/tag/resize/center`,
  `hl.config/hl.window_rule/eval`, raw shell/`hyprctl` strings, arbitrary text,
  unknown addresses. Lock check before dispatch + authority lock guard. No
  Lua/shell execution or command strings from clients. Events
  `event>>data\n`, no initial replay (initial state via `j/*`), fields/order
  for Quickshell 0.3.2: `createworkspacev2>>id,id` before window/workspace
  events for a new workspace; `focusedmon>>HEADLESS-1,ws` +
  `workspacev2>>ws,ws`; `closewindow>>0x..`; `movewindowv2>>0x..,ws,ws`;
  `changefloatingmode>>0x..,0|1`; `windowtitlev2>>0x..,title`;
  `openwindow>>0x..,ws,class,title`; `activewindowv2>>0x..` and empty
  `activewindowv2>>` on focus-clear (raw listeners only; Quickshell 0.3.2
  ignores empty data for active model — known limitation, no ghost non-zero
  address fabricated); focused-workspace aggregate `fullscreen>>1`/`0`;
  `configreloaded>>` on output/usable change; `destroyworkspacev2>>id,id`
  after closes/moves/switch; `session_id` change emits previous-window close
  events + `configreloaded>>`. Titles/classes sanitized (control chars ->
  space; class commas -> space; bounded 256 bytes). Deterministic diff order.
- **Commands / validation results:** `fmt-1798485355` PASS,
  `clippy-1798485360` PASS, `shell-1798485376` PASS (4 tests),
  `shell-1798485386` PASS (3 tests old adapter),
  `test-1798485389` **426 passed / 0 failed / 41 ignored**;
  `fmt-1798486460` PASS, `clippy-1798486462` PASS, `shell-1798486463` PASS
  (2 integration + 10 unit), `test-1798486467` **439 passed / 0 failed / 41
  ignored** (pre-court; final after court `test-1798487408` **439 passed / 0
  failed / 42 ignored**), `budget-1798486526` PASS,
  `footprint-1798486537` `budget_verdict=yes`; `fmt-1798487375` PASS,
  `clippy-1798487377` PASS, `omarchy-court-1798487378` **PASS 3 passed / 0
  failed / 25.74 s** (container 27 s, `memory.peak=290,684,928 B`,
  `oom_kill=0`). Court artifact
  `lab/artifacts/omarchy-court-1798487378/omarchy-court-real-omarchy-shell-hyprland-ipc.txt`
  plus distinct `omarchy-court-hypr-ipc-adapter.log/err` and
  `omarchy-court-hypr-ipc-qs.{out,err}` logs.
- **Measured current budget/footprint (`budget-1798486526`,
  `footprint-1798486537`):** authority **38,965/39,400 SLOC in 42 files**
  (ceiling unchanged; 435 headroom), renderer **1,936/1,980**, nested
  presenter **1,214/1,225**, adapter Rust **3,466/3,550** (Lua 1,599 +
  Hyprland 1,867: `hypr_ipc` 1,200 + `bin` 667), shim **753/800**,
  deployment **45,581/46,400** (authority 38,965 + renderer 1,936 + nested
  1,214 + adapter 3,466); authority unstripped **33,604,168/34,000,000 B**,
  stripped **3,748,536/3,780,000 B**; Lua adapter **2,074,800/2,500,000 B**
  and **615,176/1,048,576 B**; Hyprland adapter **1,708,912/1,760,000 B** and
  **492,704/512,000 B**; deployment stripped **4,856,416/4,950,000 B**
  (authority 3,748,536 + Lua 615,176 + Hyprland 492,704); ready RSS
  **4,876/6,144 KiB** budget, footprint baseline **5,004/6,144 KiB**; idle
  CPU **0/10,000,000 ns**, ctx **0/20**; deps **64 normal / 70 all / 125
  lock**. Hyprland adapter `ldd` lists the same four libs (`linux-vdso`,
  `libgcc_s`, `libc`, `ld-linux`) and no Lua linkage. Deliberate measured
  `lab/budgets.env` revisions: `ADAPTER_RUST_SLOC_BUDGET` 1,600 -> 3,550
  (sums all `src/compat_adapter/**` + `src/bin/**`), `DEPLOYMENT_SLOC_BUDGET`
  44,200 -> 46,400, `DEPLOYMENT_STRIPPED_BYTES_BUDGET` 4,400,000 -> 4,950,000,
  new `HYPR_ADAPTER_BINARY_UNSTRIPPED_BYTES_BUDGET=1,760,000` and
  `HYPR_ADAPTER_BINARY_STRIPPED_BYTES_BUDGET=512,000`. Rationale: standalone
  external adapter for the observed pinned shell `Quickshell.Hyprland`;
  authority SLOC/binary ceilings unchanged; no code moved/excluded to game
  counters; no new crate/deps.
- **Observed real-shell IPC court facts (D144, software-headless 320x240):**
  signature `pikes-hypr-court`, adapter command/env; `j/status` exact;
  `j/monitors` `HEADLESS-1` 320x240 focused true active workspace 1, reserved
  `[0,0,0,0]` before shell and `[0,26,0,0]` after shell exclusive zone;
  `j/workspaces` workspace 1; `j/clients` `[]`. Five settled base layers/usable
  `0,26,320,214`: bar Top(2) order 0 anchors 13 req 0x26 zone 26 geom
  0,0 320x26 ns_len 11; bottom Bottom(1) order 1 anchors 13 req 0x39 zone -1
  geom 0,0 320x39 ns_len 16; background Background(0) order 2 anchors 15 geom
  320x240 ns_len 18; notifications panel Overlay(3) order 3/4 anchors 11 req
  399x0 zone -1 geom -79,0 399x240 ns_len 21; dock Top(2) order 3/4 anchors 14
  req 0x207 zone 0 geom 0,33 320x207 ns_len 12 (`omarchy-dock`). Panel/dock
  async insertion order may swap; after fullscreen toggle the notifications
  panel may remap; the test re-reads settled layout/scene and asserts distinct
  insertion slots `0..=4`. The dock now maps and the panel moves to Overlay
  because IPC supplies monitor/workspace state and startup completes (D143
  had 4 layers without IPC). `qs ipc shell ping`=ok, 44 plugins,
  `omarchy.bar` enabled+active; shell log summary
  `warn_hyprland_instance_signature_unset=0`, `warn_hyprland_ipc_errors=0`,
  missing-hyprland-socket warning 0; expected gaps remain `hyprctl=8`,
  global-shortcut=46, DBus=8, PipeWire=1, network=1, `python3`=25,
  `inotifywait`=1, theme-state=1, Qt ABI=1; shell log clean of fatal errors
  (warning counts may vary run-to-run). Workspace IPC:
  `dispatch o.workspaces.focus(2, "HEADLESS-1")` -> ok, authority workspace 2,
  `j/monitors` active 2, `j/workspaces` ws2 windows 0 and no ws1; events
  `createworkspacev2>>2,2|focusedmon>>HEADLESS-1,2|workspacev2>>2,2|destroyworkspacev2>>1,1`
  (plus initial `configreloaded>>` when usable area changed); shell bar band
  and output changed (`initial_output_hash=0x77a7b65bccdbeb0f`, initial bar
  band `0x1c73b2cc78b46a98`, ws2 bar `0x45be648c3549333f`, ws2 output
  `0xe71d6e12e30a84dc`); `dispatch hl.dsp.focus({ workspace = "1" })` -> ok
  and shell returned byte-exact to initial hash
  `0x77a7b65bccdbeb0f`; events for 1. The minute-rollover alignment helper may
  sleep up to 10 s near a minute boundary (bounded). Window path: real
  `WmFixtureClient` key `45:11`, `window_id=2`, address `0x2`, title
  `pikes-hypr-title`, app_id `pikes.hypr`; authority WM tiled at `0,26`
  320x214 configured active; `j/clients`/`j/workspaces` fields; events
  `openwindow>>0x2,1,pikes.hypr,pikes-hypr-title`, `activewindowv2>>0x2`;
  output diff exactly 68,480 px = 320x214 and exact HYPR_WIN_COL pixels;
  `window_bar_changed=false` honestly (workspace 1 already active/full-opacity
  slot; bar stats valid). Verified focus, `set_prop no_anim` no-op, move
  follow/nofollow, float toggle, fullscreen toggle (`fullscreen>>1`/`0`),
  close (`closewindow>>0x2`), refusals (`exec_cmd`, special workspace, unknown
  address, multiline -> non-ok, no pwn file
  `/tmp/pikes-hypr-ipc-court-pwned`, state unchanged, shell alive), and real
  `LockFixtureClient` lock (adapter reads answered, mutating dispatch
  `err locked`, state unchanged, unlock restored scene, shell/adapter PIDs
  unchanged). Menu + worker recovery: menu overlay opened/hidden with IPC;
  worker SIGKILL with menu open: epoch 1->2, worker pid 131->1683, shell pid
  133 unchanged, adapter pid 132 unchanged, `active_connections=1` /
  `active_connection_ids=1`; layout/scene restored; recovered output
  byte-exact `diff_pixels=0` (hash `0x123434f228651bb2`), `recover_us=5405`,
  `detect_us=0`; commits 86->101 and scene_generation 95->110 (shell did
  commit frames during/after recovery) so do **not** claim "no client
  commit"; oracle is byte-exact output/layout/scene plus unchanged PIDs and
  active connection ids. Accepted connections grew 45->47 due transient
  unmodified-shell Wayland connections during recovery; test asserts
  non-regression plus unchanged active ids (do not claim accepted exactly
  unchanged). Initial accepted connections=22. Post-recovery adapter requests,
  ping, menu hide/reopen, workspace 2 dispatch and bar reaction ok.
- **Non-claims:** `bar_pointer_click=NOT_RUN` (no deterministic synthetic
  pointer-coordinate proof; proof is real adapter dispatch + shell event/pixel
  rendering); no `hyprctl` binary/commands (`hyprctl` absent in pinned
  primary image; Style/KeyboardLayout/layout scripts/nightlight/remote-session
  warnings remain); no `hyprland_toplevel_mapping_v1`/`hyprland_focus_grab_v1`/
  `hyprland_global_shortcuts_v1` protocols (at D144; D146 later adds bounded
  authority `zwlr_foreign_toplevel_manager_v1` v3 with real-shell
  `ActiveWindow`/`ToplevelManager` court `omarchy-court-1798492589` PASS 4/0,
  bar middle-click `NOT_RUN` due notifications overlay geometry hit test); no
  `startup-cover.sock` adapter
  (shell logs bounded QLocalSocket ServerNotFoundError retries); no DBus/
  PipeWire/NetworkManager/UPower/PAM/polkit/network/audio/tray functionality
  or `python3`/agent collectors; no physical GPU/DRM/input/seat/login;
  software-headless 320x240 only; menu overlay layer/scene/output observed but
  full menu item functionality not exercised; no full desktop/drop-in
  certification. `tests/hypr_ipc_adapter.rs` covers raw Quickshell-style
  sockets against the real authority/WM/lock fixture including stale-socket
  restart and lock refusal, but not real Quickshell (separate court). D143
  scope remains distinct: D143 had 4 layers, signature unset, `hyprctl`
  absent; D144 sets signature `pikes-hypr-court`, launches the external
  adapter, observes 5 layers including dock and `Quickshell.Hyprland`
  connected, while still having no `hyprctl` binary/commands or
  `hyprland_toplevel_mapping_v1`/global-shortcut/focus-grab protocols (D146
  later adds bounded authority `zwlr_foreign_toplevel_manager_v1` v3 with
  real-shell `ActiveWindow`/`ToplevelManager` court
  `omarchy-court-1798492589` PASS 4/0; bar middle-click `NOT_RUN`). See
  `docs/contracts.md` §54 and D144.

### D145 evidence — client-only CLI presentation (`status`, `wait`, `events --follow/--jsonl`, `watch`)

- **Scope / commits:** `6ff4550` adds binary-only `src/cli/**`
  (`mod.rs`, `style.rs`, `status.rs`) plus `pikes status` and separate
  client-presentation budget accounting; `164151c` adds `src/cli/wait.rs`,
  `src/cli/events.rs`, `src/cli/watch.rs`, `pikes wait`, `pikes events
  --follow/--jsonl`, `pikes watch`, a 7-SLOC events intercept in
  `src/control_cli.rs` and `"wait" | "watch"` dispatch in `src/main.rs`.
  No authority/control-plane/protocol behavior change, no new crate/package/
  dependency, existing control commands (including `events` without
  `--follow/--jsonl`) unchanged; `src/lib.rs` never references `src/cli/**`.
- **Status slice validation (`6ff4550`):** `doctor-1798488194` PASS;
  `fmt-1798488500` PASS; `clippy-1798488505` PASS; `shell-1798488510` PASS
  (6 `cli_presentation` integration + 15 `--bin pikes` unit);
  `test-1798488543` **461 passed / 0 failed / 42 ignored**;
  `budget-1798488592` PASS; `footprint-1798488609` `budget_verdict=yes`.
  Baseline measurements (measurement artifacts `shell-1798488515`,
  `footprint-1798488522`): client presentation 763 SLOC (`status.rs` 421,
  `style.rs` 216, `mod.rs` 126); authority 38,976/39,400 (42 files); deployment
  46,355; authority unstripped 33,836,104 B, stripped 3,793,840 B, deployment
  stripped 4,901,720 B. Deliberate measured ceilings then: new
  `CLIENT_PRESENTATION_SLOC_BUDGET=795`; `DEPLOYMENT_SLOC_BUDGET` 46,400->
  48,000; `BINARY_STRIPPED_BYTES_BUDGET` 3,780,000->3,920,000 B.
- **Extension validation (`164151c`):** `doctor-1798488936` PASS;
  `fmt-1798489414` PASS; `clippy-1798489346` PASS; `shell-1798489354` PASS
  (15/15 `cli_presentation` integration); `shell-1798489360` PASS (28/28
  `--bin pikes` unit); `test-1798489419` **483 passed / 0 failed / 42
  ignored** (53 test binaries); `budget-1798489466` PASS;
  `footprint-1798489489` `budget_verdict=yes`.
- **Final measured (`budget-1798489466` / `footprint-1798489489`):** client
  presentation **2,261/2,360 SLOC** (`wait.rs` 856, `status.rs` 430,
  `events.rs` 381, `mod.rs` 249, `style.rs` 206, `watch.rs` 139; 99 headroom
  ~4.4%); authority **38,993/39,400 SLOC** (42 files; 407 headroom;
  `src/control_cli.rs` 1,243/1,260); renderer 1,936/1,980; nested presenter
  1,214/1,225; adapter Rust 3,466/3,550; deployment **47,870/48,000**
  (38,993 + 1,936 + 1,214 + 3,466 + 2,261; 130 headroom); authority
  unstripped **34,268,824/35,650,000 B** (deliberate measured revision
  34,000,000->35,650,000, ~4.0% headroom), stripped **3,877,064/3,920,000 B**
  (ceiling unchanged, 42,936 B ~1.1% headroom); Lua adapter
  **2,074,800/2,500,000 B** and **615,176/1,048,576 B** unchanged; Hyprland
  adapter **1,708,912/1,760,000 B** and **492,704/512,000 B** unchanged;
  deployment stripped **4,984,944/5,185,000 B** (deliberate measured revision
  4,950,000->5,185,000, ~4.0% headroom); ready RSS **4,900/6,144 KiB** budget /
  **5,104/6,144 KiB** footprint baseline; idle CPU 0/10,000,000 ns, ctx 0/20;
  deps 64 normal / 70 all / 125 lock packages. Other deliberate measured
  revisions: `CLIENT_PRESENTATION_SLOC_BUDGET` 795->2,360,
  `BINARY_UNSTRIPPED_BYTES_BUDGET` 34,000,000->35,650,000,
  `DEPLOYMENT_STRIPPED_BYTES_BUDGET` 4,950,000->5,185,000; authority,
  renderer, nested, adapter and RSS ceilings unchanged; no code moved/excluded
  to game counters.
- **Test coverage (`tests/cli_presentation.rs` + `src/cli/**` unit tests):**
  status plain live fields, JSON single-line parity, colour precedence
  (`--color always/never`, `NO_COLOR`, `TERM=dumb`, `--no-animation`), help/
  errors, lock+unlock without state regression, worker recovery epoch/restarts;
  wait help/errors/duration validation, renderer/lock/unlock conditions,
  worker-confirmed presented+timeout, real integration superseded outcome,
  content-changed per-window generation isolation; events help/invalid flag
  combinations, one-shot JSONL matches canonical events, follow streams new
  events exactly once, unit cursor/resync/duplicate/has_more helpers; watch
  `--once` and continuous dedupe following workspace changes, help/arg errors;
  unit style policy/sanitizer/duration/spinner/status parsing.
- **Semantics recorded:** `pikes status` derives only existing `ctl status`
  fields with fail-closed health (locked/degraded/starting/recovering/
  operational/unknown), plain stable line, TTY styling, compact client-derived
  `pikes-status/1` JSON. `pikes wait` supports `worker-confirmed --transaction
  TXN`, `renderer-running [--epoch N]`, `locked|unlocked`, and
  `content-changed --window ID --after GEN`, ~50ms monotonic polling, strict
  timeout default 5s/max 300s, exit 0 satisfied/1 error-rejected-resync/2
  superseded/124 timeout; timeout is an explicit structured outcome, not a
  rejection/failure claim; transaction scans retained journal from
  `oldest_sequence-1` bounded 16 pages/2048 events and emits explicit
  `resync_required` on in-wait history loss; client-derived `pikes-wait/1`
  JSON. `events --jsonl` emits canonical event records one per compact line
  (no wrapper/ANSI; records have no `type`) and explicit
  `{"type":"resync","required":true,"reason":"history_gap",...}` control
  lines; `--follow` tails from `--since` or current newest, bounded 16
  pages/cycle, emits each `seq>cursor` once ascending, interval 20..=1000ms
  default 100ms, rejects `--follow --json`/`--jsonl --json`, human warnings on
  stderr. `pikes watch` polls `ctl status` only, `--once` matches status,
  continuous dedupes changed selected reports, interval 50..=5000ms default
  500ms, client-derived `pikes-watch/1` JSON, no spinner/clear/alt-screen.
  `--json`/`--jsonl` never contain ANSI/spinner; non-TTY plain is stable;
  `display_text` strips control/ESC characters; no cursor hide/alt-screen/raw
  mode; spinner only TTY animation after ~120ms at ~8Hz without percentages.
- **Non-claims:** interactive PTY/TTY auto pretty+spinner rendering **NOT
  RUN** in a PTY (policy and spinner unit-tested; `--color always` and
  non-TTY integration tested); no full-screen TTY dashboard (watch prints
  changed frames; no clear/alt-screen); no session discovery (`--runtime-dir`
  required); pre-existing control commands keep original plain/TTY output
  (reviewed dry-run/apply/inspect mockups not implemented); no shell
  completions or per-command help for pre-existing commands; Ctrl+C uses
  default signal termination (no explicit handler; no raw mode/cursor hide/
  alternate screen; spinner cleared on normal completion); wait transaction
  observes only retained/future bounded journal events; `pikes-status/1`,
  `pikes-wait/1`, `pikes-watch/1` are client-derived convenience schemas,
  not canonical authority control schemas; no authority hot-path/protocol/
  policy/steady-state change, no new dependency, client code compiled into the
  pikes binary (hence measured binary budget revisions). See
  `docs/control-plane.md`, `docs/contracts.md` §55 and D145.
- **Reverse if:** client code moves into or links the authority library,
  authority steady-state work or new protocol operations are added for
  presentation, `--json`/`--jsonl` gains decoration or loses canonical data,
  timeout/superseded/resync are mislabeled as failure/success, JSONL silently
  drops history, or pre-existing CLI behavior changes.

### D146 evidence — bounded `zwlr_foreign_toplevel_manager_v1` v3 authority support

- **Implementation:** `src/session/foreign_toplevel.rs` (565 SLOC), one
  `SessionState` field, global creation (`v3`), pre-`flush_clients()` sync and
  disconnect cleanup in `src/session/mod.rs` (6 SLOC); no new crate/package or
  `Cargo.lock` change. Contract in `docs/contracts.md` §56, decision/budget in
  `docs/decisions.md` D146 and `docs/architecture-budget.md` D146.
- **Validation commands and results:** `./lab/run doctor` →
  `doctor-1798490807` PASS; `./lab/run fmt` → `fmt-1798491782` PASS;
  `./lab/run clippy` → `clippy-1798491772` PASS; focused
  `./lab/run shell -- sh -c 'cargo test --locked --offline --features lab-hooks -j 2 --test foreign_toplevel -- --test-threads=2 --nocapture'`
  → `shell-1798491730` 5 passed/0 failed; `./lab/run test` →
  `test-1798491837` **488 passed / 0 failed / 42 ignored**; `./lab/run
  budget` → `budget-1798491965` PASS (prior run `budget-1798491914` failed
  only statistical perf-court noisy outlier trials; SLOC/binary/RSS checks
  passed there too); `./lab/run footprint` → `footprint-1798491975`
  `budget_verdict=yes`.
- **Measured budgets/footprint:** authority **39,564/40,000 SLOC** (43 files;
  revised 39,400 -> 40,000), `src/session/mod.rs` raw **6,777/6,800**,
  deployment **48,441/49,000 SLOC** (revised 48,000 -> 49,000), renderer
  **1,936/1,980**, nested **1,214/1,225**, adapter **3,466/3,550**, client
  presentation **2,261/2,360**; unstripped **34,591,504/35,650,000 B**,
  stripped authority **3,939,296/4,100,000 B** (revised 3,920,000 ->
  4,100,000 B), deployment stripped **5,047,176/5,185,000 B**, ready RSS
  budget **4,612/6,144 KiB**, footprint baseline **4,544/6,144 KiB**, idle CPU
  0 ns / ctx 0; deps **64 normal / 70 all / 125 lock**; adapter binaries
  unchanged.
- **Covered / non-claims:** default-suite real client fixture tests cover
  global v3, initial/changed events, focus/workspace/activate/close/
  fullscreen/max-min/rectangle, unmap/destroy/remap closed semantics, stale
  closed requests, manager stop/limit/hostile disconnect bounds, lock
  refusal/restore, v1 fullscreen omission and worker epoch handle preservation.
  The real unmodified Omarchy/Quickshell `ToplevelManager` court is recorded
  below (`omarchy-court-1798492589` PASS 4/0) with bar middle-click `NOT_RUN`
  because the full-screen notifications overlay wins the geometry-only layer
  hit test; no `parent` event, maximize/minimize/geometry/icon properties, no
  Hyprland toplevel mapping protocol and no physical GPU/DRM/input/seat/login
  claims.

### D146 follow-up evidence — real unmodified-shell `ToplevelManager` court

- **Change scope:** test/docs only. New ignored court test
  `unmodified_omarchy_shell_toplevel_manager_tracks_active_window` in
  `tests/omarchy_court.rs` reuses the real pinned Omarchy shell 4.6.3 +
  `pikes-compat-hypr` setup, enables built-in `omarchy.active-window` via
  `qs ipc shell enablePlugin ... '{"section":"left"}'`, and observes
  `Quickshell.Wayland.ToplevelManager` consumption through
  `debugBarGeometry`, output bar/frame hashes, `omarchy-state` and synthetic
  input. No production source, `Cargo.lock`, lab image, budget or dependency
  changed.
- **Validation commands and artifacts (bounded lab, sequential):**
  `./lab/run doctor` `doctor-1798492124` PASS; focused
  `./lab/run shell -- sh -c 'cargo test --locked --offline --features lock-fixture,lab-hooks -j 2 --test omarchy_court -- --ignored --test-threads=1 --exact unmodified_omarchy_shell_toplevel_manager_tracks_active_window --nocapture'`
  `shell-1798492456` **1 passed / 0 failed** (`elapsed_ms=17352`, container
  peak 308,940,800 B, oom 0); `./lab/run omarchy-court`
  `omarchy-court-1798492589` **4 passed / 0 failed / 0 ignored** (39 s
  container, peak 292,270,080 B, oom 0; new court `elapsed_ms=21394`);
  `./lab/run fmt` `fmt-1798492533` PASS; `./lab/run clippy`
  `clippy-1798492537` PASS; `./lab/run test` `test-1798492540`
  **488 passed / 0 failed / 43 ignored** (new ignored test; prior default
  42 ignored +1; no new default test); `budget`/`footprint` NOT RUN because
  only tests/docs changed and the gates scan production `src/` (prior D146
  `budget-1798491965` PASS and `footprint-1798491975` `budget_verdict=yes`
  remain the production baseline).
- **Measured real-shell evidence (`omarchy-court-1798492589`, software-headless
  320x240, signature `pikes-hypr-court`, shell pid 4012/adapter pid 4011):**
  five settled base layers/usable `0,26,320,214`; widget enabled through shell
  IPC `ok`, section `left`; hidden baseline geometry at `x=141,y=0,width=0,height=0`,
  `visible=false,itemVisible=false,itemWidth=0,itemHeight=26`, output hash
  `0xf0938addaa3cccbe`, bar hash `0x7d0ff02dc3541031` equal to pre-enable bar
  hash. Window A (`pikesA`/`pikes.alpha`, `omarchy-state id=2`) became visible
  with slot `141,0,64,26`, `itemWidth=64`, frame hash `0xfca3c8bb3f392355`,
  bar hash `0xd8bddb66bd8f5755`. Title `pikes-alpha-long` changed width to
  136 (Δ72), frame hash `0x7bb412779709edaf`, bar hash
  `0xdb2f467bcda421af`; empty title showed app_id `pikes.alpha` width 99
  (frame/bar hashes `0x4d3173c6a45e0dd8`/`0x097472a2c1b801d8`); app_id change
  to `pikes.alpha.app` gave width 128 (Δ29, frame/bar hashes
  `0xb99fdd05c43c425d`/`0x2126ae257390765d`); restoring long title returned
  width 136/bar hash `0xdb2f467bcda421af`. Window B (`beta-window-B`/
  `pikes.beta`, `id=3`) focused via `omarchy-focus-window 3` produced slot
  `141,0,114,26`, `itemWidth=114`, frame hash `0x7ee078c7c34aefc3`, bar hash
  `0xc94772209747a3c3` (Δ-22 vs A). Synthetic pointer move to `198,13`
  produced `pointer_focus=1:8` (notifications overlay layer 3, namespace len
  21, geometry `-79,0,399,240`) instead of bar `1:2`; middle-click color is
  `NOT_RUN` with that reason, and authority `omarchy-close-window 3` delivered
  one xdg close to window B (`window_b_close_count=1`), after which dropping B
  returned widget width 136/bar hash `0xdb2f467bcda421af` and window A active.
  Worker SIGKILL while A active recovered epoch 1→2 (worker pid 4010→5313,
  shell/adapter PIDs unchanged, accepted connections 44→44, active 2/ids
  `1,33` unchanged, `recover_us=5551`, `detect_us=0`, output hash
  `0x7bb412779709edaf`, bar hash `0xdb2f467bcda421af`, `diff_pixels=0`,
  widget `itemWidth=136`, window A present, stale close 0); dropping A hid the
  widget back to width 0 and baseline hashes. Log clean (fatal warnings 0,
  `warn_hyprland_instance_signature_unset=0`, `warn_hyprland_ipc_errors=0`,
  foreign-toplevel/ToplevelManager warning lines 0; expected hyprctl=8,
  DBus=8, PipeWire=1, network=1, python3=25, inotifywait=1, theme-state=1,
  Qt ABI=1 remain); shell descendants reaped, adapter/session gone.
- **Non-claims:** no internal Quickshell protocol-log proof beyond observed
  widget state/geometry/pixels; bar middle-click ToplevelManager.close path
  `NOT_RUN` due overlay input-region limitation in the current authority layer
  hit test; no full shell certification, no menu exercise in this focused
  court, no `hyprland_toplevel_mapping_manager_v1`/focus-grab/global-shortcut,
  no `hyprctl`, no DBus/PipeWire/network/audio/tray/PAM/polkit, no physical
  GPU/DRM/input/seat/login; only software-headless 320x240.

### D147 evidence — bounded layer/layer-popup `wl_surface.set_input_region` pointer hit testing

- **Change scope:** production `src/core/input.rs` (pure bounded
  `SurfaceInputRegion`/`InputRegionRect`/`InputRegionOp`, `MAX_INPUT_REGION_RECTS=64`,
  layer/popup region fields, region-aware `hit_test_layers` using
  `to_surface_local`), `src/session/wm.rs`
  (`layer_input_surfaces_for` reads committed region), `src/session/surface.rs`
  (`committed_input_region` converts Smithay `SurfaceAttributes.input_region`;
  `layer_popup_input_surfaces_for` carries it; state-only hierarchy commit
  early return calls `sync_layer_input()`). Tests: pure unit tests in
  `src/core/input.rs`; new `tests/input_region.rs` (2 real-client tests);
  `tests/common/mod.rs` and `tests/common/surface.rs` add
  `wl_surface.set_input_region`/`wl_region` fixture helpers;
  `tests/omarchy_court.rs` activates the real bar pointer-focus/middle-click
  close branch. Scope is mapped layer surfaces and layer popups; toplevel/
  hierarchy input regions are NOT applied. No new crate or `Cargo.lock` change.
- **Validation commands and results (bounded lab, sequential):**
  `./lab/run doctor` → `doctor-1798493002` PASS; `./lab/run fmt` →
  `fmt-1798493388` PASS; `./lab/run clippy` → `clippy-1798493188` PASS;
  focused pure unit tests PASS; focused integration
  `./lab/run shell -- sh -c 'cargo test ... --test input_region ...'` →
  `shell-1798493078` 2 passed/0 failed; focused `layer_shell` 5 + `layer_popups`
  13 → `shell-1798493086` 18 passed/0 failed; `./lab/run test` →
  `test-1798493204` **492 passed / 0 failed / 43 ignored** (4 new default
  tests: 2 unit + 2 integration; prior 488/0/43); `./lab/run budget` →
  `budget-1798493308` PASS; `./lab/run footprint` → `footprint-1798493364`
  `budget_verdict=yes`; focused real-shell
  `./lab/run shell -- sh -c 'cargo test --features lock-fixture,lab-hooks --test omarchy_court unmodified_omarchy_shell_toplevel_manager_tracks_active_window -- --ignored --test-threads=1 --nocapture'`
  → `shell-1798493150` **1 passed / 0 failed** (`elapsed_ms=17352`);
  `./lab/run omarchy-court` → `omarchy-court-1798493272` **4 passed / 0 failed**
  (33.07 s test, container 34 s, peak 328,200,192 B, oom 0).
- **Measured budgets/footprint (no revision):** authority **39,688/40,000 SLOC**
  (43 files, was 39,564; +124; 312 headroom), `src/session/mod.rs` raw
  **6,777/6,800**, deployment **48,565/49,000 SLOC** (was 48,441; +124; 435
  headroom), renderer **1,936/1,980**, nested **1,214/1,225**, adapter
  **3,466/3,550**, client presentation **2,261/2,360**; unstripped authority
  **34,643,808/35,650,000 B**, stripped authority **3,945,336/4,100,000 B**,
  deployment stripped **5,053,216/5,185,000 B**, Lua adapter
  **2,074,800/2,500,000 B** and **615,176/1,048,576 B**, Hyprland adapter
  **1,708,912/1,760,000 B** and **492,704/512,000 B** unchanged; ready RSS
  budget **4,408/6,144 KiB**, footprint baseline **4,328/6,144 KiB**, idle CPU
  0 ns/10,000,000, ctx 0/20; deps **64 normal / 70 all / 125 lock**.
- **Real-shell evidence (`omarchy-court-1798493272`, software-headless 320x240):**
  unmodified pinned shell 4.6.3 + `pikes-compat-hypr`, signature
  `pikes-hypr-court`, 5 base layers/usable `0,26,320,214`; window A
  `id=2`/`key=25:11` active slot `141,0,64,26`, `item_width=64`; window B
  `id=3`/`key=34:12` active slot `141,0,114,26`, `item_width=114`; synthetic
  pointer move to `198,13` gives `pointer_focus=1:2` equal to `bar_key=1:2`
  with `panel_key=1:8` (full-screen notifications overlay input region empty,
  skipped by hit test); real middle click yields `close_click=PASS`,
  `close_via=shell-toplevelmanager-middle-click`, `window_b_close_count=1`
  (xdg close delivered by the shell's `ToplevelManager.close()` path, no
  authority `omarchy-close-window` fallback); moving the pointer off the bar
  keeps later bar-band comparisons stable; remaining window A returns to
  `item_width=136`; worker SIGKILL epoch 1->2 preserves widget width/bar
  hash/window and no stale close (`diff_pixels=0`, `recover_us=5240`); final
  hide returns baseline hashes. No `NOT_RUN` fallback remains in that court.
- **Non-claims:** mapped layer surfaces/layer popups only (toplevel and other
  hierarchy input regions NOT applied); keyboard focus and layer/popup
  ranking/stacking unchanged; no physical GPU/DRM/input/seat/login; no full
  shell certification; D146 non-claims (`parent`, maximize/minimize/geometry/
  icon/pinned properties, Hyprland toplevel mapping protocol, `hyprctl`) remain
  unchanged.

### D148 evidence — bounded `hyprland_toplevel_mapping_v1` (v1) authority support

- **Scope/dependency:** new `protocols/hyprland/hyprland-toplevel-mapping-v1.xml`
  (exact official Hyprland/Quickshell XML including BSD license), new
  `src/session/hyprland_mapping.rs` (generated server module via
  `wayland_scanner::generate_interfaces!`/`generate_server_code!` from that
  XML; authority global `hyprland_toplevel_mapping_manager_v1` v1), a bounded
  `foreign_toplevel_handle_key` accessor in `src/session/foreign_toplevel.rs`
  and global/state/disconnect wiring in `src/session/mod.rs`. `Cargo.toml`
  adds direct normal `wayland-scanner = "=0.31.11"` (already in
  `Cargo.lock`/registry cache; `Cargo.lock` only adds `"wayland-scanner"` to
  the `pikes` dependency list; no other crate, lock packages stay 125, deps
  stay 64 normal / 70 all).
- **Semantics/bounds:** 16 managers global / 4 per connection; 64 mapping
  handles per manager; over-limit manager bind or handle creation is a
  protocol error (`post_error(0, ...)` on the manager) with no unbounded
  state; manager destroy drops tracking (created handles remain valid until
  their destroy; no further events), handle destroy/disconnect clean up
  tracked resources. `get_window_for_toplevel_wlr` validates same
  client/connection and live/non-closed `ForeignToplevelState` handle, then
  emits `window_address(hi, lo)` from `SessionState::window_id_for(key)`
  (`hi=0`/`lo=window_id` for small ids; `0x<window_id>` matches
  `pikes-compat-hypr` `j/clients`) or `failed` for closed/stale/unknown/
  unmapped/wrong-connection targets. One-shot handles emit their result once;
  lock is metadata-only and does not alter mapping; addresses are authority
  state and stable across worker epochs. Pikes does not advertise
  `ext_foreign_toplevel_list_v1`; `get_window_for_toplevel` initializes the
  new handle and immediately emits `failed`. External `pikes-compat-hypr`
  remains required/unchanged.
- **Default tests:** new `tests/hyprland_mapping.rs` (real `wayland-client` +
  `wayland-protocols-wlr` + generated client code from the same XML, 3 tests)
  PASS (`shell-1798493885` 3/0): v1 global advertisement, exact hi/lo and
  reconstructed `0x<window_id>` from `omarchy-state`, one-shot repeat,
  lock-neutral mapping, worker SIGKILL epoch 1→2 same address, closed window
  and stopped foreign manager `failed`, two-client isolation/teardown,
  manager destroy slot reuse + handle destroy validity, 4/conn + 16/global
  manager overflow, 64 handles success + 65th protocol error, disconnect
  cleanup and healthy fresh-client remap. Ext-handle request is compile-only/
  non-claimed because the absent ext global prevents constructing one.
- **Real-shell evidence:** `tests/omarchy_court.rs` tracks
  `warn_hyprland_toplevel_mapping` and asserts 0 in both real unmodified-shell
  courts while preserving prior warnings assertions. Full
  `omarchy-court-1798493913` PASS **4 passed / 0 failed** (software-headless
  320x240, signature `pikes-hypr-court`, container peak 562,864,128 B, oom 0):
  Hyprland IPC court log summary
  `warn_hyprland_instance_signature_unset=0 warn_hyprland_ipc_errors=0
  warn_hyprland_toplevel_mapping=0 missing_socket_warning=0` and expected
  `warn_hyprctl_missing=8`, `warn_global_shortcut_protocol=46`, DBus=8,
  PipeWire=1, network=1, python3=25, inotifywait=1, theme-state=1, Qt ABI=1;
  ToplevelManager court log summary
  `warn_hyprland_instance_signature_unset=0 warn_hyprland_ipc_errors=0
  warn_hyprland_toplevel_mapping=0 warn_foreign_toplevel_toplevelmanager=0`.
  The warning-absence plus default real-client binding tests are the evidence;
  no internal Quickshell protocol-log or Dock-mapping claim is made.
- **Budget/footprint (deliberate measured revision):** fresh bounded lab
  `test-1798494045` **495 passed / 0 failed / 43 ignored**;
  `budget-1798494087` PASS and `footprint-1798494136` `budget_verdict=yes`:
  authority **40,017/40,500 SLOC** in 44 files (was 39,688/43; +329; 483
  headroom), `src/session/mod.rs` raw **6,783/6,800**, deployment
  **48,894/49,500 SLOC** (+329; 606 headroom), renderer 1,936/1,980, nested
  1,214/1,225, adapter 3,466/3,550, client presentation 2,261/2,360.
  `SOURCE_TOTAL_SLOC_BUDGET` deliberately revised 40,000→40,500 and
  `DEPLOYMENT_SLOC_BUDGET` 49,000→49,500 for measured headroom; no code moved
  or excluded. Unstripped authority 34,897,736/35,650,000 B, stripped
  3,979,752/4,100,000 B, deployment stripped 5,087,632/5,185,000 B, Lua
  adapter 2,074,832/2,500,000 B and 615,176/1,048,576 B, Hyprland adapter
  1,708,896/1,760,000 B and 492,704/512,000 B, ready RSS budget 4,512/6,144
  KiB, footprint baseline 4,348/6,144 KiB, idle CPU 0 ns/ctx 0, deps 64
  normal/70 all/125 lock unchanged; no binary ceiling revision.
- **Validation artifacts:** `doctor-1798493623` PASS; `fmt-1798493908` PASS;
  `shell-1798493885` 3/0; `omarchy-court-1798493913` 4/0;
  `clippy-1798493968` PASS; `test-1798494045` 495/0/43;
  `budget-1798494087` PASS; `footprint-1798494136` `budget_verdict=yes`.
  See `docs/decisions.md` D148, `docs/contracts.md` §58 and
  `docs/architecture-budget.md` D148.
- **Non-claims:** no `ext_foreign_toplevel_list_v1`; no Quickshell internal
  handle-request or Dock-mapping proof beyond warning absence/default tests;
  no `hyprland_focus_grab_v1`, `hyprland_global_shortcuts_v1`, `hyprctl`,
  general Hyprland dispatch/Lua or other Hyprland-private protocols; no
  physical GPU/DRM/input/seat/login; no full shell certification; lock does
  not gate metadata mapping.

### D149 evidence — bounded `hyprland_focus_grab_v1` (v1) authority support and real-shell outside-click dismissal

- **Scope/dependency:** new `protocols/hyprland/hyprland-focus-grab-v1.xml`
  (exact official BSD-licensed Hyprland/Quickshell XML), new
  `src/session/focus_grab.rs` (build-time server codegen via pinned
  `wayland-scanner = "=0.31.11"`, global
  `hyprland_focus_grab_manager_v1` v1), bounded focus-grab whitelist/keyboard
  state and pointer ordering in `src/core/input.rs` and
  `src/session/wayland.rs`, and small global/state/disconnect/prune wiring in
  `src/session/mod.rs`. `src/session/status.rs` adds `focus_grab_active` and
  `focus_grab_grabs`. No new crate or Cargo.lock package changes (125 lock
  packages, 64 normal / 70 all deps unchanged).
- **Semantics/bounds:** 16 managers global / 4 per connection; 32 grabs
  global / 8 per connection / 4 per manager; 32 surfaces per grab
  (`MAX_LAYERS`) over pending+committed lists. Over-capacity manager bind/grab
  create and surface add fail closed with protocol error and no state growth;
  manager destroy leaves existing grabs valid; disconnect drops all tracked
  managers/grabs; wrong-client/dead/untracked surfaces are ignored/rejected.
  Pending copies committed, duplicate adds/stable commits do not churn,
  commit empty/non-empty drives activation/deactivation, another active grab is
  cleared first with `cleared`, surface destruction/unmap removes from both
  lists (active empty clears/emits; remaining mapped surface takes keyboard),
  grab destroy deactivates without sending `cleared` to the destroyed object,
  and lock clears active grabs and blocks activation while locked. The
  authority owns grab state across worker epochs and runs one cheap per-loop
  sync/prune before flush; no extra thread/timer.
- **Input semantics:** keyboard focus precedence is lock > active focus-grab
  target > existing keyboard grab/layer/toplevel; target is existing keyboard
  focus when still whitelisted+mapped else highest-stacking mapped whitelisted
  surface with committed-order ties (all-unmapped -> no focus, no leak). WM
  shortcuts are gated off while a grab is active. Outside-whitelist pointer
  button press clears the grab, emits `cleared`, applies focus delta, bumps
  state and consumes the press before xdg popup dismissal/click-to-focus;
  inside-whitelist clicks deliver normally; pointer motion never clears; agent
  target-bound pointer input shares the path and consumes outside clicks.
- **Default tests:** `tests/hyprland_focus_grab.rs` (real `wayland-client` +
  generated client code from the same XML, 8 tests) PASS
  (`shell-1798495333` 8/0, 0.62 s): global v1; active grab/keyboard routing;
  inside click delivery, outside motion no-clear and outside click consumed
  with no underlying button + focus restore; pending/commit/duplicates/empty
  commit/unmap/layer and wl_surface destroy/grab destroy; shortcuts and lock
  clearing/no locked activation/fresh post-unlock commit; two-client
  single-active and disconnect isolation; worker SIGKILL preservation;
  manager destroy keeps active grab and rebind slot; per-manager 4 /
  per-connection 8 / global 32 grab and 32-surface overflow fail closed;
  manager 4/conn + 16/global overflow; raw foreign surface id rejected and
  isolated; agent target-bound outside click consumed. `tests/common/surface.rs`
  adds the focus-grab client fixture and raw injection helper.
- **Real-shell evidence:** `tests/omarchy_court.rs` tracks
  `warn_hyprland_focus_grab` and asserts 0 in the Hyprland IPC,
  ToplevelManager and new court summaries. New ignored court
  `unmodified_omarchy_shell_focus_grab_dock_menu_outside_click` opens the real
  unmodified shell dock settings menu via synthetic right click at `(160,213)`
  on dock `1:8` (`0,33,320,207`), then clicks background `(160,29)`
  (`pointer_focus=1:6`) and proves the menu closes via real
  `HyprlandFocusGrab` `cleared` without shell hide IPC. Focused
  `shell-1798495336` PASS 1/0 (10.88 s, container peak 342,343,680 B, oom 0):
  `focus_grab_active_on_open=1 focus_grab_grabs_on_open=1`,
  `baseline_output_hash=0xed63ca3726cfb304`, `open_output_hash=0xef0061114b115259`,
  `open_diff_pixels=18269`, outside press `ok synthetic-pointer-button consumed`,
  `focus_grab_active_after_outside=0`, `closed_output_hash=0xed63ca3726cfb304`
  (`closed_diff_pixels=0`), reopen matches open, worker SIGKILL epoch 1→2
  recovery active/hash matches reopen, post-recovery outside press consumed
  and final output baseline, `warn_hyprland_focus_grab=0`. Full
  `omarchy-court-1798495397` PASS **5 passed / 0 failed** (software-headless
  320x240, container peak 210,391,040 B, oom 0, 51.73 s): dock key `1:8`,
  baseline `0xaddb42e1e641ed7b`, open `0x4d9b02bcb083480a` diff 18269, closed
  baseline diff 0, reopen matches open, recovery epoch 2 active/hash matches
  reopen, final baseline, and all three real-shell log summaries record
  `warn_hyprland_focus_grab=0` (existing expected warnings remain:
  `hyprctl=7/8/6`, global-shortcut=46 in Hyprland IPC court, DBus=8,
  PipeWire=1, network=1, python3=25, inotifywait=1, theme-state=1, Qt ABI=1).
- **Budget/footprint (deliberate measured revision):** `test-1798495356`
  **503 passed / 0 failed / 44 ignored** (495 prior + 8 new default tests;
  ignored 43 prior + 1 new ignored real-shell court); `budget-1798495076`
  PASS and `footprint-1798495126` `budget_verdict=yes`: authority
  **40,677/41,200 SLOC** in 45 files (was 40,017/44; +660; focus_grab 521,
  input +101, wayland +16, status +8, mod +14), `src/session/mod.rs` raw
  **6,798/6,800**, deployment **49,554/50,200 SLOC** (+660), renderer
  1,936/1,980, nested 1,214/1,225, adapter 3,466/3,550, client presentation
  2,261/2,360. Deliberate ceilings revised `SOURCE_TOTAL_SLOC_BUDGET`
  40,500→41,200 and `DEPLOYMENT_SLOC_BUDGET` 49,500→50,200 (~1.3% headroom);
  no code moved/excluded. Binary/RSS/deps unchanged ceilings: unstripped
  authority **35,074,520/35,650,000 B**, stripped **4,002,392/4,100,000 B**,
  deployment stripped **5,110,272/5,185,000 B**, Lua adapter
  **2,074,832/2,500,000 B** and **615,176/1,048,576 B**, Hyprland adapter
  **1,708,896/1,760,000 B** and **492,704/512,000 B**, ready RSS budget
  **4,716/6,144 KiB**, footprint baseline **4,632/6,144 KiB**, idle CPU
  0 ns/ctx 0, deps 64 normal/70 all/125 lock.
- **Validation artifacts:** `doctor-1798495324` PASS; `fmt-1798495327` PASS;
  focused new `shell-1798495333` 8/0; focused real-shell `shell-1798495336`
  1/0; `clippy-1798495351` PASS; full `test-1798495356` 503/0/44; full
  `omarchy-court-1798495397` 5/0; `budget-1798495076` PASS;
  `footprint-1798495126` `budget_verdict=yes`. See `docs/decisions.md` D149,
  `docs/contracts.md` §59 and `docs/architecture-budget.md` D149.
- **Non-claims:** bounded authority subset; same-surface whitelist only; no
  new status listing beyond active/grab counts; no
  `hyprland_global_shortcuts_v1`, `ext-idle-notify-v1`, `hyprctl` binary/
  commands, general Hyprland dispatch/Lua or other Hyprland-private
  protocols; real-shell evidence covers the dock settings menu outside-click
  path and worker recovery, not every PopupCard/menu/dock popup workflow; no
  physical GPU/DRM/input/seat/login; no full shell certification; software-
  headless 320x240 only.

### D150 evidence — bounded `hyprland_global_shortcuts_v1` (v1) authority support and typed global bindings

- **Scope/dependency:** new exact official BSD-licensed XML
  `protocols/hyprland/hyprland-global-shortcuts-v1.xml`, new
  `src/session/global_shortcuts.rs` (build-time server codegen via pinned
  `wayland-scanner = "=0.31.11"`, global advertisement,
  `SessionState` state/init/disconnect/lock cleanup wiring), closed
  `BindingAction::GlobalShortcut(String)` plus bounded target validation and
  mixed native/alias/global counts in `src/core/bindings.rs`, authority
  adapter global record acceptance/validation/status in
  `src/session/adapter_ipc.rs`, `bindings_globals` and shortcut counts in
  `src/session/status.rs`, release-pairing hook in `src/session/wayland.rs`,
  and `hl.dsp.global` classification + wire `rec <mod> <keycode> global
  <target>` translation/encoding in `src/compat_adapter/protocol.rs`,
  `src/compat_adapter/hl_shim.lua` and `src/bin/pikes-compat-lua.rs`. No new
  crate or Cargo.lock package (deps stay 64 normal / 70 all / 125 lock).
- **Bounds/semantics:** 16 global / 4 per-connection managers; 256 global /
  128 per-connection / 64 per-manager shortcuts; bounded printable ASCII
  metadata (`id`/`app_id` non-empty <=128 B, `description`/
  `trigger_description` <=256 B); invalid metadata closes with error 1,
  capacity with error 2, duplicate `app_id`+`id` with spec `already_taken`
  (0) while the existing shortcut remains live; manager destroy keeps
  shortcut objects valid until their own destroy; shortcut destroy/resource
  destroy/disconnect cleanup stops events without panics. Generic
  `trigger_global_shortcut("app_id:name", pressed)` splits on first colon,
  allows `A-Za-z0-9_.:-` bounded parts (`omarchy:panelAt.right:1`), emits
  realtime `(tv_sec_hi, tv_sec_lo, tv_nsec)` `pressed`/`released` to matching
  live shortcuts, returns match status, is suppressed while locked and uses
  no thread/timer. Adapter binding presses remember at most 32
  `keycode -> target` pairs; release emits `released` alongside
  `release_consumed` and clears on release/lock/disconnect/shortcut destroy
  with no duplicate events. Existing lock/layer/focus-grab input gating is
  preserved; global bindings are not dispatched under those conditions.
- **Default tests:** `tests/hyprland_global_shortcuts.rs` (real
  `wayland-client` + generated client code, 2 tests) covers v1 global,
  registration/exact app_id/id, duplicate `already_taken` error 0 and
  existing-shortcut trigger, bounded managers/shortcuts/strings fail closed,
  manager destroy keeps shortcuts, shortcut destroy stops events, disconnect
  cleanup, colon names, adapter handshake/invalid target, consumed synthetic
  key press/release with exactly one pressed+released valid split realtime
  timestamps, unrelated/unknown target no event, lock suppression/release
  cleanup, worker SIGKILL preservation and post-recovery trigger.
  `src/core/bindings.rs` adds target/mixed-count unit test;
  `tests/compat_lua_adapter.rs` adds shim global classification/translate/
  encode and authority global install/validation/dispatch tests (19 tests).
- **Real Lua adapter court:** `lua-adapter-court-1798496600` PASS 1/0
  (software-headless, container peak 244,367,360 B, oom 0, 4.71 s). Pinned
  unmodified Omarchy config `lua_bind_calls=252`; before: `records=102
  native=44 aliases=58 skipped=150` with explicit `global:51`,
  `keys_unsupported:11`, `option_unsupported:27`. After: `raw_binds=252
  bind_calls=252`, install `records=140 native=44 aliases=58 globals=38
  skipped=112 duplicate_shadows=0`; `global:51` removed (38 installed as
  globals; 13 moved to existing explicit reasons `keys_unsupported:13` and
  `option_unsupported:38`), exact explicit skipped list
  `callback_expression:8,callback_lua:7,dispatch:31,focus_monitor:2,
  focus_workspace:5,keys_unsupported:13,option_unsupported:38,
  window_fullscreen:1,window_move:5,window_move_workspace:2`. Existing
  last-known-good/reload/lock/worker/adapter-kill/discovery assertions still
  pass. Lua court verifies shim translation/install, not live global trigger
  delivery to a real shell.
- **Real unmodified shell court:** `omarchy-court-1798496608` PASS **5
  passed / 0 failed / 0 ignored** (software-headless 320x240, container peak
  214,929,408 B, oom 0, 53.81 s). All four real-shell leaf summaries record
  `warn_global_shortcut_protocol=0` (up from 46 shell warnings before) and
  shell startup helpers wait for exactly 46 registered shortcuts over the
  protocol; no shell errors. Shells run with the Hyprland IPC adapter only,
  so combined real-shell+Lua-adapter live global-shortcut trigger is not
  exercised in D150; default tests exercise a hand-built adapter global
  record with a real Wayland shortcut client. D151 later closes the combined
  live-trigger gap (see below).
- **Budget/footprint (deliberate measured revision):** `test-1798496559`
  **508 passed / 0 failed / 44 ignored**; `budget-1798496664` PASS and
  `footprint-1798496677` `budget_verdict=yes`: authority **41,137/41,200
  SLOC** in 46 files (was 40,677/45; +460), `src/session/mod.rs` raw
  **6,805/6,830** (deliberate measured ceiling revision 6,800->6,830 for
  essential module/state/init/disconnect/lock wiring; no code moved or
  excluded), deployment **50,054/50,200 SLOC** (+500), renderer 1,936/1,980,
  nested 1,214/1,225, adapter Rust **3,506/3,550**, Lua shim **777/800**
  lines, client presentation 2,261/2,360, deps 64 normal / 70 all / 125 lock.
  Unchanged binary ceilings: unstripped authority **35,371,792/35,650,000 B**,
  stripped **4,039,720/4,100,000 B**, deployment stripped **5,149,344/
  5,185,000 B**, Lua adapter **2,074,896/2,500,000 B** and **616,920/
  1,048,576 B**, Hyprland adapter **1,708,896/1,760,000 B** and **492,704/
  512,000 B**; ready RSS budget **4,780/6,144 KiB**, footprint baseline
  **4,732/6,144 KiB**, idle CPU 0 ns/ctx 0.
- **Validation artifacts:** `doctor-1798495863` PASS; `fmt-1798496547` PASS;
  focused `shell-1798496554` PASS (`hyprland_global_shortcuts` 2/0,
  `compat_lua_adapter` 19/0, global bindings unit 1/0);
  `clippy-1798496556` PASS; full `test-1798496559` 508/0/44;
  `lua-adapter-court-1798496600` PASS 1/0;
  `omarchy-court-1798496608` PASS 5/0; `budget-1798496664` PASS;
  `footprint-1798496677` `budget_verdict=yes`. See `docs/decisions.md`
  D150, `docs/contracts.md` §60 and `docs/architecture-budget.md` D150.
- **Non-claims:** bounded authority registration/trigger subset only; no
  general Hyprland dispatch/Lua, arbitrary commands, `hyprctl` or
  `ext-idle-notify-v1`; at D150 no combined real-shell+Lua live
  global-shortcut trigger evidence was recorded (D151 later closes this with
  real pinned Omarchy Lua config `SUPER + SPACE` opening the real unmodified
  shell menu overlay, synthetic Escape close, and worker SIGKILL recovery;
  second-press toggle under exclusive layer keyboard focus remains not
  claimed); no physical GPU/DRM/input/seat/login; software-headless 320x240
  only; no full Omarchy shell certification or general compatibility
  certification.

### D151 evidence — combined real-shell + pinned Omarchy Lua live global-shortcut trigger

- **Scope (test/docs only):** new ignored court
  `unmodified_omarchy_shell_global_shortcut_opens_menu` in
  `tests/omarchy_court.rs` with isolated Lua-fixture helpers copied from
  `tests/lua_adapter_court.rs`; docs D151 updates. No production `src/`,
  dependency, protocol or `Cargo.lock` change; test-only code has no
  production SLOC budget impact.
- **Combined fixture:** isolated byte-verified copy of pinned unmodified
  `/usr/share/omarchy/config/hypr` (9 files, 9,383 bytes, FNV-1a64
  `882acb64fc679115`), trusted `pikes-compat-lua` on the copied
  `hyprland.lua`, `pikes-compat-hypr` with signature `pikes-hypr-court`, and
  the unmodified pinned `/usr/share/omarchy/shell` at software-headless
  320x240. Authority status: `bindings_mode=configured`, `bindings_records=140`,
  `bindings_native=44`, `bindings_aliases=58`, `bindings_globals=38`,
  `bindings_rejected=0`, `adapter_installs_ok=1`,
  `adapter_installs_rejected=0`; adapter log `event lua_loaded
  lua_version=Lua 5.5`, `event install_ok reload=0 gen=1 records=140 native=44
  aliases=58 skipped=112 duplicate_shadows=0 globals=38`, `event ready`. Real
  shell registers 46 global shortcuts over `hyprland_global_shortcuts_v1`
  (`global_shortcut_managers=1`, `global_shortcuts=46`) with
  `warn_global_shortcut_protocol=0`.
- **Live trigger and menu:** synthetic chord derived from existing mapping:
  `SUPER + SPACE` = modifiers 64, keycode 57 (`synthetic-modifiers 64 0 0 0`,
  keycode 57 pressed/released both `consumed`, modifiers reset). No `qs ipc`
  summon/hide was used for opening (`summon_ipc_used=false`,
  `hide_ipc_fallback_used=false`). Baseline: 5 layers
  `2:1:2:order=0|1:1:4:order=1|0:1:6:order=2|3:1:8:order=3|2:1:9:order=4`,
  no menu overlay, usable `0,26,320,214`, output hash
  `0xa00175f971e8d64b`, bar hash `0x57453c93da3a4f0c`, non-bg 1,409, bar
  non-bg 968, distinct colors 213. After the shortcut, real shell menu
  overlay `1:11` layer 3 order 5 geometry `0,0,320,240`, scene stack index 5,
  output hash `0xda11c57e5b5866d2`, `open_diff_from_base_pixels=76749`,
  `menu_open_ms=10`. Synthetic Escape keycode 1 routed to the exclusive menu
  layer (`menu_close_path=synthetic_escape`, response `ok synthetic-key
  applied`) closed the menu; layout returned to the exact 5-layer baseline and
  output returned byte-exact `0xa00175f971e8d64b` (`closed_diff_pixels=0`).
- **Worker recovery:** pre-kill epoch 1 worker pid 3043; worker SIGKILL;
  recovery epoch 2 worker pid 4623. Shell pid 3098, Hypr adapter pid 3044 and
  Lua adapter pid 3045 unchanged; accepted connections 38, active connection
  id 1 stable; `bindings_mode=configured`/`bindings_records=140`/
  `bindings_native=44`/`bindings_aliases=58`/`bindings_globals=38` and
  `global_shortcuts=46` preserved (`adapter_connected=1`); recovered output
  hash `0xa00175f971e8d64b` byte-exact (`recovery_output_diff_pixels=0`),
  `recovery_detect_us=0`, `recovery_recover_us=4426`, `recovery_wall_ms=11`.
  Post-recovery synthetic Super+Space opened the menu again
  (`1:12` layer 3 order 6 geometry `0,0,320,240`, hash
  `0xda11c57e5b5866d2`, diff 76,749 px, `menu_open_ms=10`); synthetic Escape
  closed it, final hash `0xa00175f971e8d64b` byte-exact. Shell log clean with
  `warn_hyprland_instance_signature_unset=0`, `warn_hyprland_ipc_errors=0`,
  `warn_hyprland_toplevel_mapping=0`, `warn_hyprland_focus_grab=0`,
  `warn_global_shortcut_protocol=0`; expected non-global warnings remain
  (`hyprctl=7`, DBus 8, PipeWire 1, network 1, python3 25, inotifywait 1,
  theme-state 1, Qt ABI 1); Lua adapter log clean; shell/Lua descendants reaped.
- **Validation artifacts:** `doctor-1798496977` PASS;
  `omarchy-court-1798497197` PASS **6 passed / 0 failed / 0 ignored**
  (62.34 s, peak 358,559,744 B, oom 0, new leaf `elapsed_ms=17965`); focused
  `shell-1798497171` PASS 1/0 (10.94 s, peak 357,249,024 B, oom 0);
  `test-1798497270` **508 passed / 0 failed / 45 ignored** (44 prior ignored
  + 1 new ignored court; default tests unchanged); `fmt-1798497194` PASS;
  final `fmt-1798497469` PASS after docs; `clippy-1798497486` PASS;
  budget/footprint NOT RUN (production `src/` and binaries unchanged;
  test/docs-only change). See `docs/decisions.md` D151 and
  `docs/contracts.md` §61.
- **Non-claims:** no second-press toggle while the exclusive menu layer holds
  keyboard focus (authority suppresses adapter bindings under layer keyboard
  focus; close used synthetic Escape as recorded); no general Hyprland
  dispatch/Lua, arbitrary commands, `hyprctl` or `ext-idle-notify-v1`; no
  physical GPU/DRM/input/seat/login; software-headless 320x240 only; no full
  Omarchy shell/desktop or general compatibility certification; full
  `behavior.global_shortcuts.workflow` certification remains OPEN.

## Record: D152 extended 100,000-recovery primitives campaign — `boundary_shell_protocols` added (FULL 100,000 PASS)

- **Scope (test/docs only):** revise `tests/primitives_campaign.rs` to the
  D152 five-sub-court schedule totaling exactly **100,000** recoveries:
  `primitive_input` 20,000, `primitive_capture` 20,000,
  `primitive_clipboard` 20,000, `primitive_lock_hidden` 20,000 and new
  `boundary_shell_protocols` 20,000 (court id 35; existing court ids/logic/
  assertions unchanged). The new court adds real Wayland client fixtures and
  checks for `zwlr_foreign_toplevel_manager_v1` v3,
  `hyprland_toplevel_mapping_v1`, `hyprland_focus_grab_v1`,
  `hyprland_global_shortcuts_v1` + adapter global bindings, layer input
  regions, occasional lock transitions, all across one presentation-worker
  SIGKILL/recovery per iteration. Receipt adds `boundary_counters_total`
  aggregate counters and keeps per-court counters/zero invariants. Test-only
  `tests/common/surface.rs` resets stale focus-grab cleared counts on reused
  protocol ids; `lab/run` help text updates counts. No production `src/`,
  dependency or `Cargo.lock` change; test-only code excluded from budgets.
- **Validation commands/artifacts (serial, bounded `./lab/run` only):**
  - focused compile `./lab/run shell -- sh -c 'cargo test --locked
    --offline --features lab-hooks -j 2 --test primitives_campaign
    --no-run'` `shell-1798498474` **PASS**;
  - `./lab/run fmt` `fmt-1798498419` **PASS**;
  - `./lab/run clippy` `clippy-1798498422` **PASS**;
  - bounded smoke `./lab/run primitives-campaign --shards 100 --shard 0
    --max-seconds 120 --timeout 900` `primitives-campaign-1798498439`
    **PASS 1,000/1,000** (200 per sub-court; release+lab-hooks; wall
    14,109 ms, container peak 575,184,896 B, `oom_kill=0`; receipt
    `primitives-campaign-shard-0-of-100.json`);
  - `./lab/run test` `test-1798498478` **PASS 508 passed / 0 failed /
    45 ignored** (unchanged default/ignored counts).
  - `./lab/run budget` / `./lab/run footprint` **NOT RUN**: test/docs-only,
    production `src/` unchanged and tests excluded from budgets; D150/D151
    measured ceilings remain current baseline (authority 41,137/41,200 SLOC
    in 46 files, deployment 50,054/50,200 SLOC, deps 64/70/125; binary/RSS
    ceilings unchanged).
- **Bounded smoke detail (`primitives-campaign-1798498439`, shard 0/100):**
  per-court completed 200/200 PASS; `boundary_shell_protocols` wall 898 ms,
  detect_us p50/p95/p99/max 426/1,065/1,116/1,418, recover_us
  1,365/2,451/2,532/2,861, verify_after_detect_us 951/1,517/1,684/1,774,
  FD 27–27, RSS 6,136–6,236 KiB (span 100, growth 100, 180 samples); all
  courts zero `forbidden_frames`, `reconnect_events`, `raw_leak_events`,
  `wrong_target_events`, `stale_completion_accepts`. New court counters:
  `boundary_recoveries` 200; foreign initial events 2/titles 263/appids 56/
  states 253/activate 29/close 13/closed 13/stale ignored 13/fullscreen 21/
  workspace 26/recovery 200; mapping ok 400/one-shot 400/recovery 200/
  cleanup 420/failed 20 (closed 13, stale 7)/wrong-client rejected 7;
  grab activate 213/inside pass 200/motion no-clear 200/keyboard 200/outside
  clear 123/commit clear 15/surface-destroy clear 12/grab destroy 38/
  replacement 24/lock clear 13/recovery 187/cleanup 200; shortcut adapter
  install 1/register 1/pressed 420/released 407/timestamps 420/unknown target
  no-event 200/unrelated chord no-event 200/duplicate release 50/duplicate
  rejected 4/bounds rejected 1/lock suppressed 13/destroy cleanup 4/
  disconnect cleanup 3/recovery 200; region empty click-through 250/add hit
  200/subtract hole 200/commit update 400/clear whole 50/recovery 200; lock
  transitions 13 with grab-cleared/shortcut-suppressed/foreign-refused/
  kills-locked/stale-cleanup/restore/connection-preserved 13 each;
  no-stale/duplicate/wrong-target/reconnect/leak/cleanup checks 200 each.
  (`shortcut_pressed` exceeds `shortcut_released` by 13 because each lock
  transition deliberately leaves one pre-lock press unpaired to prove lock
  release-pairing cleanup/no stray release after unlock.) Smoke unions:
  200×5 = 1,000; full-run union remains five 20,000 = 100,000.
- **Pre-fix shard 0 failure and honest diagnosis (test-harness only):**
  the first full-run attempt on `6a03478` (artifact
  `primitives-campaign-1798498639`) failed in shard 0 at
  `boundary_shell_protocols` global iteration 336 with
  `timeout waiting for boundary lock deactivates foreign handles`. Root
  cause was the test fixture: long-lived `win_a`/`win_b` xdg clients never
  drained their event queues, so pending configures filled wayland-backend's
  bounded 4 KiB server outbound buffer and the server killed the client
  (`client_disconnected`) when `write_message`/`flush` failed; no production
  `src/` bug was found and no assertion was weakened. Fix commit `8adee12`
  adds `win_a.pump(1 ms)`/`win_b.pump(1 ms)` each iteration (test-only, 9
  lines). Boundary-only release verification after the fix:
  `shell-1798499850` **PASS 400/400** in 2.53 s; focused compile
  `shell-1798499871` PASS; `clippy-1798499875` PASS. The failed artifact is
  preserved alongside the passing four-shard records.
- **Full 100,000-recovery run (PASS; code tree `8adee12`, release+lab-hooks,
  hardware/container limits 4 GiB RAM, 0 swap, 2 CPUs, 256 PIDs):**
  `./lab/run doctor` `doctor-1798499881` PASS; then four serial shards
  `./lab/run primitives-campaign --shards 4 --shard S --timeout 3600`:

  | Shard | Artifact | Expected/Completed | Receipt wall ms | Container s | Peak B | PIDs peak | `oom_kill` | `timed_out` | Frame checks |
  |---:|---|---:|---:|---:|---:|---:|---:|---|---:|
  | 0 | `primitives-campaign-1798499885` | 25,000/25,000 | 348,739 | 356 | 550,940,672 | 29 | 0 | no | 6,532 |
  | 1 | `primitives-campaign-1798500243` | 25,000/25,000 | 347,466 | 348 | 66,306,048 | 10 | 0 | no | 6,514 |
  | 2 | `primitives-campaign-1798500593` | 25,000/25,000 | 348,892 | 349 | 66,875,392 | 10 | 0 | no | 6,476 |
  | 3 | `primitives-campaign-1798500944` | 25,000/25,000 | 349,597 | 350 | 65,921,024 | 10 | 0 | no | 6,563 |

  All four receipts report `status=PASS`, `shards=4`, each sub-court
  5,000/5,000 and remaining 0; union **100,000/100,000** across five 20,000
  sub-courts (total receipt wall 1,394,694 ms). Every shard has
  `forbidden_frames_total=0`, `reconnect_events_total=0`,
  `raw_leak_events_total=0`, `wrong_target_events_total=0`,
  `stale_completion_accepts_total=0` (26,085 frame checks total). Receipts:
  `primitives-campaign-shard-0-of-4.json` … `-3-of-4.json`.

- **Per-court aggregate (sum of four shard receipts):**

  | Sub-court | Expected/Completed | Shard sessions | Court wall ms | FD bounds | RSS span/growth KiB per shard (max) | Zero invariants |
  |---|---:|---:|---:|---|---|---|
  | `primitive_input` | 20,000/20,000 | 4 | 368,459 | 18–18 | 1,732–1,884 / 176–1,392 | 0 |
  | `primitive_capture` | 20,000/20,000 | 4 | 51,443 | 15–15 | 1,092–1,136 / 28–792 | 0 |
  | `primitive_clipboard` | 20,000/20,000 | 4 | 141,878 | 18–18 | 1,772–1,932 / 1,136–1,264 | 0 |
  | `primitive_lock_hidden` | 20,000/20,000 | 4 | 706,250 | 18–18 | 1,044–1,128 / 136–736 | 0 |
  | `boundary_shell_protocols` | 20,000/20,000 | 4 | 126,656 | 27–27 | 948–952 / 632–664 | 0 |

  All courts have 128 trend samples per shard and constant FD bounds; no
  post-warmup unbounded FD/RSS growth was observed. Per-court shard wall
  ranges: input 91,678–92,909 ms, capture 12,618–13,246 ms, clipboard
  35,230–36,159 ms, lock_hidden 176,175–176,880 ms, boundary 31,447–31,878
  ms. Latency detail (per-shard µs p50/p95/p99/max) is in each artifact
  `console.log`; representative boundary court S0 detect
  404/1,021/1,065/1,171, recover 1,315/2,388/2,473/2,852, verify
  922/1,522/1,684/1,891; S3 detect 406/1,022/1,075/1,467, recover
  1,315/2,408/2,506/2,897, verify 922/1,587/1,699/1,864.

- **Aggregate exercised branches across all four shards (nonzero every
  court, including all new D146–D151 boundaries):**
  - `primitive_input`: idle kills 13,665 / active 1,250 / paused 2,527 /
    pre-ready paused 2,558; paused-recovery actions 5,085; post-recovery
    verified 20,000; stale pre-kill rejects 20,000; clicks 28,177 / keys
    5,852 / moves 4,006 / axes 1,965; rejects stale_session 2,057 /
    stale_layout 2,012 / unknown_window 1,927 / invalid_target 3,918 /
    not_focused 2,054 / unsupported_version 1,949 / invalid_action 2,033 /
    invalid_request 1,968; hidden checks+rejects 2,082; journal redaction
    checks 79.
  - `primitive_capture`: idle kills 13,801 / active 1,217 / paused 2,522 /
    pre-ready paused 2,460; captures ok 40,156 (all fresh_worker);
    recovering unavailable 4,982; rejects stale_session 4,844 /
    stale_layout 4,894 / unknown_window 2,779 / window_gone 312 /
    invalid_target 2,441 / invalid_request 2,357 / unsupported_version
    2,373 / locked 312; hidden captures+input rejects 2,500; no-leak 156;
    stale-completion 40,000.
  - `primitive_clipboard`: idle kills 12,520 / active 2,509 / paused 2,495 /
    pre-ready paused 2,476; serial sets 20,000 (primary 20,000); reuse ok
    2,500 / over-bound silent rejects 1,250; focus-offer refreshes 19,844;
    fd transfers 2,907 clipboard (1,094 primary) totaling 124,898 exact
    bytes; wrong-connection rejects 1,250 / wrong-seat 156; owner-disconnect
    clears 156; focus-enter accepts 156 / single-use rejects 156; lock clears
    156 / locked set rejects 312; preserved across recovery 19,844;
    post-unlock fresh 156 / stale rejects 156; no-leak 79; lock-state
    preserved 156.
  - `primitive_lock_hidden`: idle kills 14,999 / paused 5,001; lock cycles
    20,000; engaging/locked checks 20,000 each; kills engaging 4,032 /
    locked 15,968; input+clipboard rejects 35,968 each; capture rejects
    35,968; clipboard clears 20,000 / sets 20,000; state preserved 20,000;
    unlocks 20,000; post-unlock inputs+captures 20,000 each / fresh selection
    20,000; stale rejects 40,000 generation + 20,000 selection; hidden
    checks/captures/input rejects 13,206 (commits 2,053); forbidden frames
    26,085; unlock frames 20,000.
  - `boundary_shell_protocols`: recoveries 20,000; foreign initial events 8 /
    titles 27,439 / appids 4,886 / states 23,775 / activate 2,522 / close
    1,250 / closed 1,250 / stale ignored 1,250 / fullscreen 2,551 /
    workspace 2,497 / recovery 20,000; mapping ok 40,000 / one-shot 40,000 /
    recovery 20,000 / cleanup 41,875 / failed 1,875 (closed 1,250, stale
    625) / wrong-client rejected 625; grab activate 21,250 / inside 20,000 /
    motion no-clear 20,000 / keyboard 20,000 / outside clear 11,682 / commit
    clear 2,343 / surface-destroy clear 1,250 / destroy 3,636 / replace
    2,339 / lock clear 1,250 / recovery 18,750 / cleanup 20,000; shortcut
    adapter install 4 / register 4 / pressed 41,875 / released 40,625 /
    timestamps 41,875 / unknown target no-event 20,000 / unrelated chord
    no-event 20,000 / duplicate release 5,000 / duplicate rejected 313 /
    bounds rejected 79 / lock suppressed 1,250 / destroy cleanup 313 /
    disconnect cleanup 312 / recovery 20,000; region empty click-through
    25,000 / add hit 20,000 / subtract hole 20,000 / commit update 40,000 /
    clear whole 5,000 / recovery 20,000; lock transitions 1,250 with
    grab-cleared/shortcut-suppressed/foreign-refused/kill-locked/
    stale-cleanup/restore/connection-preserved 1,250 each; no-stale/
    duplicate/wrong-target/reconnect/leak/cleanup checks 20,000 each.
    (`shortcut_pressed` exceeds `shortcut_released` by 1,250 because each
    lock transition deliberately leaves one pre-lock press unpaired to prove
    lock release-pairing cleanup/no stray release after unlock.)

- **What this proves / honest non-claims:** inside the pinned bounded lab on
  the release `lab-hooks` build, on the real authority/worker path with
  synthetic Wayland clients and the software headless worker (320×240), the
  revised five-sub-court campaign executed 100,000 seeded recoveries
  (20,000 each, one presentation-worker SIGKILL/recovery per iteration),
  exercising D146–D151 foreign-toplevel/mapping/focus-grab/global-shortcut/
  layer-input-region/lock boundaries through worker recovery and lock
  transitions with zero forbidden frames/reconnect/raw-leak/wrong-target/
  stale-completion and bounded FD/RSS trends. It does not claim physical
  GPU/DRM/KMS/scanout/presentation/input/seat/login, real toolkit/browser or
  real-shell-at-100k behavior, nested parent-hidden placement, accelerated
  path, device-loss or authority-crash behavior; paused-restore latencies
  include harness hold; mapping wrong-client injection is rejected
  fail-closed by Wayland object scoping without an address. No production
  `src/`, dependency or `Cargo.lock` change; `./lab/run budget` and
  `./lab/run footprint` **NOT RUN** (test/docs-only; tests excluded from
  budgets; D150/D151 production ceilings remain current baseline).
  `./lab/run test` after the test-only fix `test-1798501326` **PASS 508
  passed / 0 failed / 45 ignored**; final `./lab/run fmt` `fmt-1798501444`
  PASS after docs.
- **Non-claims:** headless software presentation worker, synthetic real
  Wayland client fixtures, real authority path only; no physical GPU/DRM/
  KMS/scanout/presentation/input/seat/login, no real toolkit/browser or
  nested parent-hidden placement, no accelerated path/device loss/authority
  crash claims; paused-restore timings include harness hold. Mapping
  closed/stale handles return `failed`; cross-connection/foreign handle
  injection is rejected fail-closed without an address (counted
  `boundary_mapping_wrong_client_rejected`). No new protocol versions or
  general Hyprland dispatch/Lua/`hyprctl`/`ext-idle-notify-v1` claims; the
  new court remains a bounded authority subset. See `docs/decisions.md` D152,
  `docs/contracts.md` §62 and `docs/architecture-budget.md` D152.

### D153 evidence — bounded toplevel and hierarchy `wl_surface.set_input_region` pointer routing

- **Change scope:** production `src/core/input.rs` (new pure
  `HierarchyInputSurface { surface, rect, input_region }`; region-bearing
  `toplevels`/`hierarchy_surfaces`/`grab_focus`; `region_hit` through mapping
  origins/clips; `map_toplevel`, `sync_wm_toplevels`, `wm_sync_would_change`,
  `sync_hierarchy_surfaces` region parameters; targeted
  `set_toplevel_input_region` refresh), `src/session/surface.rs`
  (`pointer_input_surface` from `committed_input_region`, hierarchy pointer
  records, state-only hierarchy commit refresh), `src/session/wayland.rs`
  (simple-toplevel map/state region refresh), `src/session/wm.rs`
  (region-bearing `wm_sync_input`, targeted refresh on existing-window
  content-only commits without changing the clone-free fast path), and
  `src/session/control_plane.rs` (validate prediction uses the same records).
  Tests: pure unit
  `core::input::tests::toplevel_and_hierarchy_input_regions_track_origins_and_commit_updates`;
  `tests/input_region.rs` expanded 2 -> 7 real Wayland SHM client tests
  (toplevel click-through/add/subtract/empty/clear/commit updates and client
  input events, window-geometry origin/shadow/commit updates, subsurface and
  popup local origins with synchronized state-only commits, WM
  content-only/state-only commit refresh, worker SIGKILL recovery preserving
  region behavior on the original connection). No new crate, protocol,
  fixture dependency or `Cargo.lock` change. Scope limits: lock surfaces,
  popup-grab capture, keyboard focus/stacking unchanged; pointer constraints,
  cursor shape and touch unchanged/unsupported; deterministic fixtures only
  (no new GTK/real-shell court run).
- **Validation commands and results (bounded lab, sequential):**
  `./lab/run doctor` -> `doctor-1798501630` PASS; `./lab/run fmt` ->
  `fmt-1798501971` PASS; `./lab/run clippy` -> `clippy-1798501993` PASS;
  focused unit `./lab/run shell -- sh -c 'cargo test --locked --offline
  --features lab-hooks --lib core::input::tests -- --nocapture'` ->
  `shell-1798501977` **12 passed / 0 failed**; focused integration
  `./lab/run shell -- sh -c 'cargo test --locked --offline --features lab-hooks
  --test input_region -- --nocapture --test-threads=1'` -> `shell-1798501984`
  **7 passed / 0 failed**; focused regression
  `shell-1798502012` **71 passed / 0 failed** (`input` 7,
  `surface_hierarchy` 25, `wm` 21, `layer_shell` 5, `layer_popups` 13); full
  `./lab/run test` -> `test-1798502023` **514 passed / 0 failed / 45
  ignored** (6 new default tests: 1 unit + 5 integration; prior 508/0/45;
  duration 64 s, memory peak 2,244,874,240 B, oom 0); `./lab/run budget` ->
  `budget-1798502099` PASS (duration 47 s, memory peak 1,024,061,440 B,
  oom 0); `./lab/run footprint` -> `footprint-1798502153`
  `budget_verdict=yes`. Focused sibling test command:
  `./lab/run shell -- sh -c 'cargo test --locked --offline --features lab-hooks
  --test input --test surface_hierarchy --test wm --test layer_shell --test
  layer_popups -- --test-threads=2'`. Real-shell/GTK court for D153 NOT RUN
  (no shell change; D147 shell court remains the recorded evidence).
- **Measured budgets/footprint (no revision):** authority **41,192/41,200
  SLOC** in 46 files (+55, 8 headroom), `src/session/mod.rs` raw
  **6,806/6,830**, deployment **50,109/50,200 SLOC** (+55, 91 headroom),
  renderer 1,936/1,980, nested presenter 1,214/1,225, adapter Rust
  3,506/3,550, Lua shim 777/800, client presentation 2,261/2,360;
  unstripped authority **35,438,008/35,650,000 B**, stripped authority
  **4,046,400/4,100,000 B**, deployment stripped **5,156,024/5,185,000 B**,
  Lua adapter 2,074,896/2,500,000 and 616,920/1,048,576 B, Hyprland adapter
  1,708,896/1,760,000 and 492,704/512,000 B; ready RSS 4,616/6,144 KiB,
  footprint baseline 4,564/6,144 KiB, idle CPU 0 ns/10,000,000 and ctx
  0/20; deps 64 normal / 70 all / 125 lock packages.
- **Non-claims:** deterministic fixture coverage only at D153 implementation
  time (no D153 real-shell/GTK rerun; see the post-commit follow-up below);
  lock surfaces, popup-grab capture, keyboard focus, layer/toplevel stacking
  unchanged; no pointer constraints/cursor-shape/touch; no physical GPU/DRM/
  input/seat/login; no full shell/desktop certification; D147 layer routing
  and D146–D152 non-claims remain unchanged.

### D153 follow-up evidence — real-application and real-shell validation (`f1049d4`)

- **Change scope:** docs-only validation addendum on `f1049d4`; no production
  source, test assertion, lab image, dependency, protocol or `Cargo.lock`
  change. Existing courts rerun unchanged inside the bounded lab (serial,
  `./lab/run` only). The original D153 evidence above remains the
  implementation-time deterministic-fixture record; this addendum records
  fresh real-client regression evidence.
- **Validation commands and results (fresh bounded lab artifacts):**
  `./lab/run doctor` -> `doctor-1798502287` PASS (4 GiB RAM, zero swap,
  2 CPUs, 256 PIDs, network disabled, image matches `lab/image.lock`);
  `./lab/run real-apps-court` -> `real-apps-court-1798502290` **PASS 2 passed
  / 0 failed** (test 5.34 s, container 5 s, peak 345,841,664 B, oom 0, exit
  0): `real_apps_court_matrix_summary` PASS 10/10 scenarios (GTK3 3.24.52 +
  Qt6 6.12.1 form input, GTK popup capture/pointer/keyboard dismissal,
  clipboard both directions, animation, worker SIGKILL recovery, stale
  targets, lock mid-task, redaction; elapsed 3588 ms) and
  `real_gtk_layer_shell_bar_menu_submenu_recovery` PASS (GTK3 3.24.52 +
  gtk-layer-shell 0.10.1 bar 320x24 zone 24; 5 menu opens/closes, 2 submenu
  maps/closes, item/Escape/outside-click dismissal; worker epoch 1->2, byte
  exact pixels, connection preserved, `input_focus_after_close`
  pointer/keyboard `1:3`; elapsed 1740 ms). `./lab/run omarchy-court` ->
  `omarchy-court-1798502297` **PASS 6 passed / 0 failed** (test 58.98 s,
  container 65 s, peak 588,115,968 B, oom 0, exit 0): all six ignored
  `tests/omarchy_court.rs` tests passed — `real_quickshell_omarchy_slice_desktop_recovery_and_lock`,
  `unmodified_omarchy_shell_consumes_external_hyprland_ipc_adapter`,
  `unmodified_omarchy_shell_focus_grab_dock_menu_outside_click`,
  `unmodified_omarchy_shell_global_shortcut_opens_menu`,
  `unmodified_omarchy_shell_layer_ipc_menu_worker_recovery`, and
  `unmodified_omarchy_shell_toplevel_manager_tracks_active_window` (5 base
  layers, usable `0,26,320,214`; synthetic pointer `198,13` gives
  `pointer_focus=1:2` equal to `bar_key=1:2` over empty-region panel `1:10`,
  `close_click=PASS` via shell ToplevelManager middle-click; worker SIGKILL
  recovery epoch 1->2 `diff_pixels=0`; dock focus-grab outside-click and
  recovery; global-shortcut menu open/close baseline; relevant protocol
  warnings asserted 0). `./lab/run browser-court` ->
  `browser-court-1798502374` **PASS 1 passed / 0 failed** (test 6.53 s,
  container 6 s, peak 162,752,752 B, oom 0, exit 0):
  `browser_court_matrix_summary` PASS 10/10 scenarios on real Chromium
  159.0.8154.112 (startup/map/capture, forms, native select popup, custom
  menu, clipboard, animation, worker SIGKILL recovery, stale targets, lock,
  redaction) using the cached pinned browser layer verified against
  `lab/browser.lock`; no browser-image build or network phase was started.
- **Non-claims:** existing courts with unchanged assertions are regression
  evidence on real GTK/Qt/shell/Chromium clients, not new D153-specific
  `set_input_region` assertions on toolkit toplevels; software-headless
  synthetic input/presentation at 320x240; no Chromium/Firefox/Electron
  nested, physical GPU/DRM/input/seat/login or full shell/desktop
  certification; original D153 and D147–D152 non-claims remain unchanged.

### D154 evidence — bounded `ext-idle-notify-v1` (v2) authority support

- **Change scope:** production new pure `src/core/idle.rs` (bounded
  notification records/deadlines/idled/resumed transitions, bounds 64/16,
  `#![deny(unsafe_code)]`) and new `src/session/idle.rs` (global v2,
  manager/notification dispatch, manager destroy keeping notifications,
  notification destroy/connection cleanup, seat validation, once-per-loop
  bounded sync and `next_timeout()` earliest deadline, activity/resume flush),
  plus minimal hooks in `src/session/mod.rs` (module/field/two initializers,
  global creation, disconnect cleanup, poll deadline, loop sync),
  `src/session/hooks.rs` and `src/session/input_source.rs` (seat-input
  activity only). Uses existing pinned `wayland-protocols 0.32.8` staging
  types; no new crate, XML copy, dependency or `Cargo.lock` change. Tests:
  7 pure `core::idle` unit tests; new `tests/ext_idle_notify.rs` 9 real
  `wayland-client` tests; `tests/omarchy_court.rs` `idle_notify` warning
  counter asserted 0 in all real-shell leaves plus new ignored court
  `unmodified_omarchy_shell_idle_monitor_tracks_idle_and_seat_activity`.
  Budget/footprint ceilings deliberately revised in the same change (see
  `lab/budgets.env` and `docs/architecture-budget.md` D154).
- **Validation commands and results (bounded lab, sequential):**
  `./lab/run doctor` -> `doctor-1798502762` PASS (4 GiB RAM, zero swap, 2
  CPUs, 256 PIDs, network disabled, image matches `lab/image.lock`);
  `./lab/run fmt` -> `fmt-1798503379` PASS; `./lab/run clippy` ->
  `clippy-1798503385` PASS; extra feature clippy
  `./lab/run shell -- sh -c 'cargo clippy --locked --offline -j 2
  --all-targets --features lab-hooks -- -D warnings'` -> `shell-1798503406`
  PASS; focused pure unit `./lab/run shell -- sh -c 'cargo test --locked
  --offline --features lab-hooks --lib core::idle::tests -- --nocapture'` ->
  `shell-1798503700` **7 passed / 0 failed**; focused integration
  `./lab/run shell -- sh -c 'cargo test --locked --offline --features
  lab-hooks --test ext_idle_notify -- --test-threads=1 --nocapture'` ->
  `shell-1798503703` **9 passed / 0 failed** (6.91 s); full `./lab/run test`
  -> `test-1798503519` **530 passed / 0 failed / 46 ignored** (prior
  514/0/45; duration 76 s, peak 2,497,056,768 B, oom 0); `./lab/run
  omarchy-court` -> `omarchy-court-1798503624` **PASS 7 passed / 0 failed**
  (test 64.95 s, container 71 s, peak 597,700,608 B, oom 0; all leaves
  `warn_idle_notify=0`; new leaf summary
  `lab/artifacts/omarchy-court-1798503624/omarchy-court-real-omarchy-shell-idle-notify.txt`:
  isolated `shell.json` `screensaver=1 lock=0`, `idle:true`/`inIdleCycle:true`
  -> synthetic pointer seat input -> `idle:false` -> re-armed
  `idle:true`, `elapsed_ms=2466`). `./lab/run budget` -> `budget-1798503606`
  **PASS** (duration 11 s, peak 407,764,992 B, oom 0, ready RSS 4,740/6,144
  KiB, idle CPU 0 ns/ctx 0); `./lab/run footprint` -> `footprint-1798503515`
  **`budget_verdict=yes`** (baseline RSS 4,764/6,144 KiB). The pre-change
  warning remains preserved at
  `lab/artifacts/omarchy-court-1798502297/omarchy-court-hypr-ipc-qs.out:23`.
- **Measured budgets/footprint (deliberate revision):** authority
  **41,629/42,500 SLOC** in 48 files (+437; was 41,192/41,200; 871
  headroom), `src/session/mod.rs` raw **6,816/6,830**, deployment
  **50,546/51,600 SLOC** (+437; was 50,109/50,200; 1,054 headroom), renderer
  1,936/1,980, nested presenter 1,214/1,225, adapter Rust 3,506/3,550, Lua
  shim 777/800, client presentation 2,261/2,360; authority unstripped
  **35,808,120/37,300,000 B**, stripped **4,097,256/4,220,000 B**,
  deployment stripped **5,206,880/5,340,000 B**, Lua adapter 2,074,896/
  2,500,000 and 616,920/1,048,576 B, Hyprland adapter 1,708,896/1,760,000
  and 492,704/512,000 B; deps 64 normal/70 all/125 lock, hook strings absent.
- **Non-claims:** bounded authority idle-notification subset only; no
  `zwp_idle_inhibit_manager_v1`, presence sensor, physical GPU/DRM/input/seat/
  login, PAM/screensaver/lock process implementation or GUI screensaver/lock
  integration; `get_input_idle_notification` has identical no-inhibitor
  semantics honestly because no inhibitors exist; agent target-bound input is
  not activity; lock-screen input is activity and lock transitions are not;
  real-shell evidence uses `qs ipc call -- idle status` because shell
  `console.log` idle lines are suppressed by `QT_LOGGING_RULES=*.debug=false`;
  no full Omarchy shell/desktop certification.

### D155 evidence — bounded external `hyprctl` multi-call shim in `pikes-compat-hypr`

- **Change scope:** new pure `src/compat_adapter/hyprctl.rs` (std-only,
  no I/O/process/Lua/shell/unsafe; bounded argument parsing, blank-line batch
  JSON formatting, synthetic devices JSON, JSON escaping and bounded error
  sanitization) and thin multi-call wiring in `src/bin/pikes-compat-hypr.rs`
  (argv[0] basename `hyprctl` selects shim mode; otherwise existing adapter
  server mode unchanged; validated runtime/signature env, bounded `.socket.sock`
  forwarding, bounded timeouts/reads/stderr; authority untouched). Tests:
  7 new pure unit tests; new `tests/hypr_ipc_adapter.rs` shim test plus lock
  court extension; `tests/architecture_budget.rs` pure-module/path checks;
  `tests/omarchy_court.rs` private temp bin `hyprctl` symlink for all real-shell
  leaves, old `warn_hyprctl_missing > 0` strengthened to `== 0`, updated
  non-claims, and notification panel expected geometry updated for the shim's
  zero `general:gaps_out` (`-74,0,394,240`). No new crate/dependency/protocol/
  `Cargo.lock` change, no lab image/manifest/lock change; deliberate measured
  adapter SLOC/Hypr binary ceiling revisions recorded in `lab/budgets.env`,
  `docs/architecture-budget.md` and `docs/decisions.md` D155.
- **Closed subset implemented:** `-j status|monitors|workspaces|clients`
  (flag before/after) forwarded as existing closed socket requests;
  `dispatch <expr>` forwarded to existing closed mapping/lock/validation
  (nonzero unless exact `ok`); local `-j getoption NAME` and `-j --batch` of
  semicolon-separated `getoption` only for six closed policy options
  (`decoration:rounding`, `general:gaps_out`, `animations:enabled`,
  `input:kb_layout`, `input:kb_variant`, `general:layout`) with blank-line
  separated JSON chunks for `Style.qml`; `-j devices` synthetic
  `pikesSynthetic:true` single `pikes-seat0` fixed static-US keyboard and
  empty mice/tablets/touch/switches. `hyprsunset ...`, mutating commands,
  `keyword`/`reload`/`eval`/`switchxkblayout`/`binds`/`instances`/`layers`/
  `activeworkspace`/`activewindow`/`monitors all`, unknown options, malformed/
  control/oversize inputs fail closed nonzero with bounded stderr and no stdout.
- **Validation commands and results (fresh bounded lab, serial, `./lab/run`
  only):** `./lab/run doctor` -> `doctor-1798503958` PASS;
  `./lab/run fmt` -> `fmt-1798504253` PASS and final `fmt-1798504464` PASS;
  `./lab/run clippy` -> `clippy-1798504292` PASS and final `clippy-1798504470`
  PASS; feature clippy
  `./lab/run shell -- sh -c 'cargo clippy --locked --offline -j 2
  --all-targets --features lab-hooks -- -D warnings'` -> `shell-1798504296`
  PASS; focused pure unit
  `./lab/run shell -- sh -c 'cargo test --locked --offline --features lab-hooks
  -j 2 --bin pikes-compat-hypr -- --nocapture'` -> `shell-1798504260`
  **17 passed / 0 failed** (7 new `hyprctl` + 10 existing `hypr` unit tests);
  focused adapter integration `./lab/run shell -- sh -c 'cargo test --locked
  --offline --features lab-hooks -j 2 --test hypr_ipc_adapter -- --nocapture
  --test-threads=1'` -> `shell-1798504264` **3 passed / 0 failed** (includes
  lock refusal through shim); full `./lab/run test` -> `test-1798504376`
  **538 passed / 0 failed / 46 ignored** (prior 530/0/46; +8 default tests =
  7 unit + 1 integration; duration 43 s, peak 537,362,432 B, oom 0);
  `./lab/run omarchy-court` -> `omarchy-court-1798504301` **PASS 7 passed /
  0 failed** (test 62.24 s, container 64 s, peak 359,391,232 B, pids peak 64,
  oom 0); all six real-shell leaves record `warn_hyprctl_missing=0` (before
  `omarchy-court-1798503624`: 4/7/6/7/4/7 respectively); real observable shim
  effect: zero `general:gaps_out` changed shell notification panel geometry
  from `-79,0,399,240` to `-74,0,394,240` (real shell render/recovery/lock
  assertions all PASS); `./lab/run budget` -> `budget-1798504428` **PASS**
  (`budget_verdict=PASS`, duration 10 s, peak 412,352,512 B, oom 0; ready RSS
  4,528/6,144 KiB, idle CPU 0 ns/ctx 0); `./lab/run footprint` ->
  `footprint-1798504459` **`budget_verdict=yes`** (baseline RSS 4,636/6,144
  KiB). Pre-revision measurement `shell-1798504268` failed the old adapter
  3,550 SLOC ceiling at 3,935; pre-revision `footprint-1798504274` had
  `budget_verdict=no` on old Hypr binary ceilings; both preserved historically.
- **Measured budgets/footprint (deliberate revision):** authority
  **41,629/42,500 SLOC** in 48 files (unchanged), `src/session/mod.rs` raw
  6,816/6,830, renderer 1,936/1,980, nested presenter 1,214/1,225, adapter
  Rust **3,935/4,030 SLOC** (`hyprctl.rs` 279 + `pikes-compat-hypr.rs` 817 +
  existing 2,839; was 3,506/3,550; +429; 95 headroom ~2.4%), Lua shim
  777/800, client presentation 2,261/2,360; deployment **50,975/51,600 SLOC**
  (+429; unchanged ceiling; 625 headroom). Fresh `footprint-1798504459`:
  authority unstripped **35,808,120/37,300,000 B**, stripped **4,097,256/
  4,220,000 B** unchanged; deployment stripped **5,229,352/5,340,000 B**
  (+22,472 B; unchanged ceiling); Lua adapter 2,074,896/2,500,000 and
  616,920/1,048,576 B unchanged; Hyprland adapter unstripped **1,848,240/
  1,925,000 B** (+139,344 B; was 1,760,000; 76,760 headroom ~4.2%) and
  stripped **515,176/536,000 B** (+22,472 B; was 512,000; 20,824 headroom
  ~4.0%); deps 64 normal/70 all/125 lock; hook strings absent. Deliberate
  measured ceiling revisions: `ADAPTER_RUST_SLOC_BUDGET` 3,550 -> 4,030,
  `HYPR_ADAPTER_BINARY_UNSTRIPPED_BYTES_BUDGET` 1,760,000 -> 1,925,000,
  `HYPR_ADAPTER_BINARY_STRIPPED_BYTES_BUDGET` 512,000 -> 536,000.
- **Non-claims:** bounded external shim only; no general `hyprctl`/Hyprland
  emulation or drop-in shell/desktop certification; no `keyword`/`reload`/
  `setcursor`/`eval`/`output`/`switchxkblayout`/`hyprsunset` mutation or
  layout switching; no physical devices (`pikes-seat0` synthetic stub only);
  no host Hyprland/`/tmp` fallback, no process spawn/Lua/shell, no raw
  arg/title logging; `devices`/`getoption` values are Pikes policy stubs, not
  hardware probes; unsupported pinned scripts still fail closed.

### D156 evidence — extended boundary campaign with D153 toplevel input regions and D154 idle notifications (FULL 100,000 PASS)

- **Scope (test/docs only):** extend `tests/primitives_campaign.rs`
  `boundary_shell_protocols` (court id 35) with the D153 bounded toplevel
  `wl_surface.set_input_region` and D154 bounded `ext-idle-notify-v1` v2
  boundaries; add test-only `WmFixtureClient` helpers (`set_input_region`,
  `clear_input_region`, `commit_surface_state`) in `tests/common/mod.rs`.
  Five-sub-court union remains exactly **100,000** (20,000 per sub-court);
  existing sub-court logic/assertions, production `src/`, dependencies,
  `Cargo.lock`, lab image/manifest/lock and historical D152 artifacts
  unchanged. New counters in `PrimitiveCounts` merge/summary/JSON and
  `boundary_counters_total`: `boundary_toplevel_region_empty`,
  `boundary_toplevel_region_restored`, `boundary_toplevel_region_recovery`,
  `boundary_idle_created`, `boundary_idle_idled`, `boundary_idle_recovery`,
  `boundary_idle_resumed`, `boundary_idle_destroyed`,
  `boundary_idle_input_variant`; completed-range nonzero checks cover each new
  branch.
- **Validation commands/results (fresh, bounded, serial, `./lab/run` only):**
  `./lab/run doctor` -> `doctor-1798504926` **PASS** (4 GiB RAM, zero swap,
  2 CPUs, 256 PIDs, network disabled, image matches `lab/image.lock`);
  `./lab/run fmt` -> `fmt-1798504931` **PASS**; pre-commit `./lab/run fmt` ->
  `fmt-1798505086` **PASS**; post-docs `fmt-1798506620` **PASS**;
  `./lab/run clippy` -> `clippy-1798504949` **PASS**; bounded smoke `./lab/run primitives-campaign --shards 100
  --shard 0 --timeout 300` -> `primitives-campaign-1798504959` **PASS
  1,000/1,000** (200 per sub-court, remaining 0, release+lab-hooks, wall
  13,803 ms, container 22 s, peak 617,381,888 B, pids peak 10, `oom_kill=0`;
  boundary court wall 1,307 ms, detect µs 414/1,032/1,121/1,164, recover µs
  1,321/2,468/2,596/2,649, verify-after-detect µs 921/1,629/1,768/1,846,
  FD 28–28, RSS 6,208–6,292 KiB span/growth 84/84 over 180 samples; new
  counters toplevel empty 25/restored 25/recovery 6; idle created 6/idled
  6/recovery 6/resumed 6/destroyed 6/input-variant 3; all zero invariants 0);
  `./lab/run test` -> `test-1798504988` **PASS 538 passed / 0 failed / 46
  ignored** (duration 72 s, peak 2,442,440,704 B, `oom_kill=0`).
- **Full 100,000-recovery run (PASS; code tree `c49b808`, release+lab-hooks,
  hardware/container limits 4 GiB RAM, 0 swap, 2 CPUs, 256 PIDs):** four
  serial shards `./lab/run primitives-campaign --shards 4 --shard S
  --timeout 1200` (`S=0..3`), each 25,000/25,000 (5,000 per sub-court):

  | Shard | Artifact | Expected/Completed | Receipt wall ms | Container s | Peak B | PIDs peak | `oom_kill` | `timed_out` | Frame checks |
  |---:|---|---:|---:|---:|---:|---:|---:|---|---:|
  | 0 | `primitives-campaign-1798505102` | 25,000/25,000 | 348,657 | 349 | 66,912,256 | 10 | 0 | no | 6,532 |
  | 1 | `primitives-campaign-1798505454` | 25,000/25,000 | 348,391 | 349 | 66,564,096 | 10 | 0 | no | 6,514 |
  | 2 | `primitives-campaign-1798505805` | 25,000/25,000 | 353,644 | 354 | 65,736,704 | 10 | 0 | no | 6,476 |
  | 3 | `primitives-campaign-1798506162` | 25,000/25,000 | 351,441 | 351 | 66,609,152 | 10 | 0 | no | 6,563 |

  All four receipts report `status=PASS`, `shards=4`, each sub-court
  5,000/5,000 and remaining 0; union **100,000/100,000** across five 20,000
  sub-courts (total receipt wall 1,402,133 ms). Every shard has
  `forbidden_frames_total=0`, `reconnect_events_total=0`,
  `raw_leak_events_total=0`, `wrong_target_events_total=0`,
  `stale_completion_accepts_total=0` (26,085 frame checks total). No shard
  failed; no minimal reproducer was needed. Receipts:
  `primitives-campaign-shard-0-of-4.json` … `-3-of-4.json`.

- **Per-court aggregate (sum of four shard receipts):**

  | Sub-court | Expected/Completed | Shard sessions | Court wall ms | FD bounds | RSS span/growth KiB per shard (max) | Zero invariants |
  |---|---:|---:|---:|---|---|---|
  | `primitive_input` | 20,000/20,000 | 4 | 368,743 | 18–18 | 1,736–1,888 / 184–1,404 | 0 |
  | `primitive_capture` | 20,000/20,000 | 4 | 50,556 | 15–15 | 1,088–1,136 / 28–812 | 0 |
  | `primitive_clipboard` | 20,000/20,000 | 4 | 141,374 | 18–18 | 1,772–1,936 / 1,132–1,256 | 0 |
  | `primitive_lock_hidden` | 20,000/20,000 | 4 | 711,592 | 18–18 | 1,040–1,120 / 136–736 | 0 |
  | `boundary_shell_protocols` | 20,000/20,000 | 4 | 129,858 | 28–28 | 948–952 / 632–652 | 0 |

  All courts have 128 trend samples per shard and constant FD bounds; no
  post-warmup unbounded FD/RSS growth was observed. The boundary court's
  constant FD moved from D152's 27–27 to 28–28 because the long-lived v2
  idle-notify client connection is alive for the whole shard. Per-court shard
  wall ranges: input 91,739–92,954 ms, capture 12,523–12,727 ms, clipboard
  35,116–35,527 ms, lock_hidden 176,041–180,954 ms, boundary 31,717–33,674
  ms. Representative boundary latency (µs p50/p95/p99/max): S0 detect
  406/1,023/1,072/1,172, recover 1,326/2,413/2,535/2,840, verify
  929/1,495/1,708/2,018; S1 detect 403/1,021/1,074/1,191, recover
  1,326/2,390/2,518/2,820, verify 930/1,429/1,682/1,890; S2 detect
  412/1,037/1,122/1,459, recover 1,360/2,426/2,585/3,008, verify
  950/1,402/1,677/1,981; S3 detect 415/1,064/1,174/6,599, recover
  1,391/2,495/2,819/9,549, verify 971/1,467/1,794/8,777.

- **Aggregate exercised branches across all four shards (nonzero every
  court, including new D153/D154 boundaries):**
  - Fresh aggregate counters for the unchanged four courts (same logic/
    schedule and seeds): input clicks 28,177/keys 5,852/moves 4,006/axes 1,965/
    rejects 17,918 (stale_session 2,057, stale_layout 2,012, unknown_window
    1,927, invalid_target 3,918, not_focused 2,054, unsupported_version
    1,949, invalid_action 2,033, invalid_request 1,968)/hidden checks 2,082 +
    hidden rejects 2,082/journal redaction 79; capture ok 40,156 (fresh
    40,156)/recovering unavailable 4,982/rejects 18,000/hidden captures 2,500
    + hidden input rejects 2,500/no-leak 156/stale-completion 40,000;
    clipboard serial sets+primary 20,000 each/transfers 2,907+1,094 totaling
    124,898 B/reuse ok 2,500/over-bound 1,250/focus refresh 19,844/wrong conn
    1,250 + wrong seat 156/disconnect clears 156/lock clears 156/post-unlock
    fresh 156 + stale 156/no-leak 79; lock cycles 20,000/kills engaging 4,032
    + locked 15,968/input+clipboard rejects 35,968 each/capture rejects
    35,968/clipboard clears 20,000/unlocks 20,000/post-unlock inputs+captures
    20,000 each/fresh selection 20,000/stale rejects 40,000 generation +
    20,000 selection/hidden checks+captures+input rejects 13,206 (commits
    2,053)/forbidden frames 26,085/unlock frames 20,000).
  - `boundary_shell_protocols` existing D146–D152 aggregates unchanged
    (recoveries 20,000; foreign initial 8/titles 27,439/appids 4,886/states
    23,775/activate 2,522/close 1,250/closed 1,250/stale ignored 1,250/
    fullscreen 2,551/workspace 2,497/recovery 20,000; mapping ok 40,000/
    one-shot 40,000/recovery 20,000/cleanup 41,875/failed 1,875 (closed
    1,250, stale 625)/wrong-client rejected 625; grab activate 21,250/inside
    20,000/motion no-clear 20,000/keyboard 20,000/outside clear 11,682/
    commit clear 2,343/surface-destroy clear 1,250/destroy 3,636/replace
    2,339/lock clear 1,250/recovery 18,750/cleanup 20,000; shortcut adapter
    install 4/register 4/pressed 41,875/released 40,625/timestamps 41,875/
    unknown target no-event 20,000/unrelated chord no-event 20,000/duplicate
    release 5,000/duplicate rejected 313/bounds rejected 79/lock suppressed
    1,250/destroy cleanup 313/disconnect cleanup 312/recovery 20,000; layer
    region empty click-through 25,000/add hit 20,000/subtract hole 20,000/
    commit update 40,000/clear whole 5,000/recovery 20,000; lock transitions
    1,250 with grab-cleared/shortcut-suppressed/foreign-refused/kill-locked/
    stale-cleanup/restore/connection-preserved 1,250 each; no-stale/duplicate/
    wrong-target/reconnect/leak/cleanup checks 20,000 each).
  - New D156 aggregate counters: `boundary_toplevel_region_empty` 2,500,
    `boundary_toplevel_region_restored` 2,500,
    `boundary_toplevel_region_recovery` 625, `boundary_idle_created` 625,
    `boundary_idle_idled` 625, `boundary_idle_recovery` 625,
    `boundary_idle_resumed` 625, `boundary_idle_destroyed` 625,
    `boundary_idle_input_variant` 313. Per-shard: S0 toplevel 625/625/156,
    idle 156 each/variant 78; S1 625/625/157, idle 156 each/variant 78;
    S2 625/625/156, idle 156 each/variant 78; S3 625/625/156, idle 157 each/
    variant 79.
- **What this proves / honest non-claims:** inside the pinned bounded lab on
  the release `lab-hooks` build, on the real authority/worker path with
  synthetic Wayland clients and the software headless worker (320×240), the
  five-sub-court campaign executed 100,000 seeded recoveries (20,000 each,
  one presentation-worker SIGKILL/recovery per iteration), exercising the
  D146–D154 boundaries including toplevel `set_input_region` state-only
  empty/restore and held-region recovery click-through and v2 timeout-0 idle
  notification create/idle/recovery/resume/re-arm/destroy, with zero
  forbidden frames/reconnect/raw-leak/wrong-target/stale-completion and
  bounded FD/RSS trends. It does not claim physical GPU/DRM/KMS/scanout/
  presentation/input/seat/login, real toolkit/browser/real-shell-at-100k
  behavior, nested parent-hidden placement, accelerated path, device-loss,
  authority-crash, `zwp_idle_inhibit_manager_v1` inhibitors, or toolkit/
  full-shell toplevel region semantics; paused-restore latencies include
  harness hold; agent target-bound input is not part of the campaign idle
  activity workload (default `tests/ext_idle_notify.rs` covers it). No
  production `src/`, dependency or `Cargo.lock` change; `./lab/run budget`
  and `./lab/run footprint` **NOT RUN** (test/docs-only; tests excluded from
  budgets; D153/D154/D155 production ceilings remain current baseline). See
  `docs/decisions.md` D156, `docs/contracts.md` §65 and
  `docs/architecture-budget.md` D156.

### D157 evidence — client-side CLI help registry and static shell completions

- **Scope (client-only):** new `src/cli/help.rs` (19-command closed registry +
  `run_early` central help intercept) and `src/cli/completions.rs` (static
  deterministic bash/zsh/fish scripts and POSIX/Fish quoting helpers), wired by
  `src/cli/mod.rs` (`mod completions; mod help; pub use help::run_early;`) and
  one 3-SLOC early hook in `src/main.rs` replacing the old `-h|--help|help`
  arm. `src/lib.rs` unchanged/does not reference `src/cli/**`;
  `src/control_cli.rs` unchanged (1,243/1,260 SLOC); no authority library,
  hot path, protocol, worker or policy change; no new crate/dependency/
  `Cargo.lock`/lab image change. Help is plain ASCII, bounded, no ANSI/env/
  filesystem lookup; `--runtime-dir DIR is currently required (no session
  discovery yet)` is documented for runtime-directory commands. `pikes
  --help`/`-h`/`help` exit 0 on stdout; `help COMMAND` and `COMMAND --help`/
  `-h` work for all 19 registered commands including pre-existing control
  commands; help wins over other flags; unknown/extra help exits 1 on bounded
  stderr. `pikes completions <bash|zsh|fish>` writes static scripts (<64 KiB,
  no writes/exec/autodetection/env/ANSI) to stdout exit 0 and rejects missing/
  unknown/extra arguments exit 1 on stderr. Tests: five new
  `tests/cli_presentation.rs` binary tests (top-level help, all-command help,
  unknown/extra help, deterministic shell-specific completions, completion arg
  errors), four new pure `src/cli/help.rs` unit tests (registry uniqueness/
  plainness, runtime-dir note, bounded plain rendering/unknown lookup,
  sanitized bounded unknown error) and four new pure `src/cli/completions.rs`
  unit tests (deterministic bounded scripts/markers/coverage, quote escaping,
  argument validation, sanitized bounded invalid-shell error);
  `tests/architecture_budget.rs` requires both new files.
- **Validation (fresh bounded lab, serial, `./lab/run` only):**
  `./lab/run doctor` -> `doctor-1798507034` **PASS**; `./lab/run fmt` ->
  `fmt-1798507037` **PASS** and final `fmt-1798507121` **PASS**;
  `./lab/run clippy` -> `clippy-1798507049` **PASS**; feature clippy
  `./lab/run shell -- sh -c 'cargo clippy --locked --offline -j 2 --all-targets
  --features lab-hooks -- -D warnings'` -> `shell-1798507127` **PASS**; focused
  client integration `shell-1798507053` **20 passed / 0 failed** (prior 15 +
  5); focused bin unit `shell-1798507059` **36 passed / 0 failed** (prior 28
  + 8); pre-revision architecture measurement `shell-1798507064` **FAIL**
  (client 3,116 > old 2,360; deployment 51,829 > old 51,600) preserved
  honestly; pre-revision `./lab/run footprint` -> `footprint-1798507072`
  `budget_verdict=yes` (5,324,264/5,340,000 B, 15,736 B headroom); after
  deliberate measured revisions `./lab/run budget` -> `budget-1798507096`
  **PASS** (`budget_verdict=PASS`, duration 11 s, peak 484,798,464 B, oom 0;
  ready RSS 4,720/6,144 KiB; idle CPU 0 ns/ctx 0; architecture 6/6); full
  `./lab/run test` -> `test-1798507144` **551 passed / 0 failed / 46 ignored**
  (prior 538/0/46; +13 default tests; duration 41 s, peak 431,435,776 B, oom 0);
  final `./lab/run footprint` -> `footprint-1798507195`
  **`budget_verdict=yes`** (baseline RSS 4,624/6,144 KiB).
- **Budget/footprint (deliberate measured revisions, same commit):** client
  presentation **3,116/3,250 SLOC** (`wait.rs` 856, `help.rs` 644, `status.rs`
  430, `events.rs` 381, `mod.rs` 252, `completions.rs` 208, `style.rs` 206,
  `watch.rs` 139; was 2,261/2,360; ceiling 2,360 -> 3,250, 134 headroom ~4.3%);
  authority **41,628/42,500 SLOC** in 48 files (ceiling unchanged; baseline
  41,629, net -1 main wiring; no authority hot-path source change),
  `src/session/mod.rs` raw **6,816/6,830**, focused `control.rs` 3,013/3,060,
  `control_presentation.rs` 464/475, `control_plane.rs` 2,021/2,050,
  `control_cli.rs` 1,243/1,260 unchanged; renderer 1,936/1,980, nested
  presenter 1,214/1,225, adapter Rust 3,935/4,030, Lua shim 777/800;
  deployment **51,829/52,900 SLOC** (authority 41,628 + renderer 1,936 + nested
  1,214 + adapter 3,935 + client 3,116; was 50,975/51,600; ceiling 51,600 ->
  52,900, 1,071 headroom ~2.1%). Binary footprint: authority unstripped
  **36,049,208/37,300,000 B**, stripped **4,192,168/4,220,000 B** (27,832 B
  ~0.66% headroom; authority binary ceilings unchanged), Lua adapter
  2,074,896/2,500,000 and 616,920/1,048,576 B, Hyprland adapter
  1,848,240/1,925,000 and 515,176/536,000 B unchanged, combined deployment
  stripped **5,324,264/5,430,000 B** (was 5,229,352/5,340,000; ceiling
  5,340,000 -> 5,430,000, 105,736 B ~2.0% headroom); deps 64 normal / 70 all /
  125 lock; hook strings absent. Ceiling revisions/rationale are in
  `lab/budgets.env`, `docs/architecture-budget.md`, `docs/decisions.md` D157
  and `docs/contracts.md` §66.
- **Non-claims:** no session discovery; no shell completion execution in an
  interactive bash/zsh/fish session, no dynamic completion calls/command
  execution/file writes/config autodetection/environment data/timestamps/ANSI
  in scripts; static token hints only; no canonical protocol, authority hot
  path, worker, policy, control-plane or plain/JSON runtime output change; no
  new crate/dependency/`Cargo.lock`/lab image change; internal lab-only
  commands are not in the user-facing registry; no-argument/unknown-command
  `pikes` still prints usage on stderr and exits 2.
- **Reverse if:** any registered help invocation exits nonzero, writes stderr,
  emits ANSI or returns JSON; unknown `help` exits 0; help/completion metadata
  drifts from actual syntax or omits the runtime-directory discovery note;
  completion scripts become non-deterministic, write files, invoke external
  commands, embed environment/time data or ANSI, or reject valid shells/
  missing/unknown/extra arguments incorrectly; `control_cli` grows beyond
  budget or non-help CLI behavior/error tests change.

### D158 evidence — fail-closed bounded input-region overflow

- **Scope:** pure `src/core/input.rs` (`SurfaceInputRegion` explicit
  `overflow: bool`, `SurfaceInputRegion::overflow()`, `is_overflow()`, fail-closed
  `from_rects`/`contains_local`, comments updated for
  `MAX_INPUT_REGION_RECTS=64` no longer ignoring later ops) and
  `src/session/wayland.rs` custom
  `Dispatch<wl_region::WlRegion, RegionUserData, SessionState>` replacing the
  `delegate_dispatch!` line: non-positive Add/Subtract skipped locally;
  positive ops inspect `get_region_attributes(region).rects.len()` (cloned
  bounded <=65), set `set_last_error("input region overflow: fail-closed")` at
  64 stored rects and forward the 65th, drop further positive ops above 65,
  and delegate all other/forwarded requests to `CompositorState` preserving
  Smithay behavior including `client_scale`. `committed_input_region` in
  `src/session/surface.rs` doc updated; conversion already goes through
  `SurfaceInputRegion::from_rects` and therefore yields overflow fail-closed.
  No new protocol/global/crate/dependency/`Cargo.lock`/lab image change; no
  code moved out of the trusted boundary or excluded.
- **Tests:** `src/core/input.rs` pure tests updated/added: exact through 64,
  65 adds overflow, 64 adds + 65th subtract overflow with no truncated accept,
  exact subtracts within bound, non-positive ops after cap skipped without
  overflow, explicit/constructed overflow rejects all points (13 `core::input`
  tests total). `tests/input_region.rs` adds 3 default tests (10 total):
  `toplevel_input_region_overflow_fails_closed_and_recovers` (64 adds + 65th
  subtract: click-through to lower, `last_worker_error` contains `input region
  overflow`, no client disconnect, click delivered to lower not overflowed,
  valid region/clear restores), `toplevel_input_region_nonpositive_ops_after_cap_do_not_overflow`
  (64 adds + 150 non-positive ops exact and no overflow error), and
  `toplevel_input_region_positive_ops_beyond_cap_fail_closed_and_bounded`
  (65 adds and 140 mixed positive ops fail closed, bounded, no disconnect,
  valid region restores). `tests/agent_input.rs` adds
  `agent_input_does_not_dispatch_to_overflowed_input_region_target` proving an
  authorized target-bound `pointer_click` on an overflowed window returns
  `no_target` with no client button event and a valid bounded region restores
  delivery.
- **Validation (fresh bounded lab, serial, `./lab/run` only):**
  `./lab/run doctor` -> `doctor-1798509009` **PASS**; `./lab/run fmt` ->
  `fmt-1798509013` **PASS**; `./lab/run clippy` -> `clippy-1798509019`
  **PASS**; feature clippy `./lab/run shell -- sh -c 'cargo clippy --locked
  --offline -j 2 --all-targets --features lab-hooks -- -D warnings'` ->
  `shell-1798509059` **PASS**; focused pure `cargo test --locked --offline
  --lib core::input::tests` -> `shell-1798509039` **13 passed / 0 failed**
  (147 filtered out); focused integration `cargo test --locked --offline
  --features lab-hooks --test input_region -- --test-threads=1` ->
  `shell-1798509046` **10 passed / 0 failed**; focused agent regression
  `cargo test ... --test agent_input
  agent_input_does_not_dispatch_to_overflowed_input_region_target` ->
  `shell-1798509054` **1 passed / 0 failed**; full `./lab/run test` ->
  `test-1798509079` **556 passed / 0 failed / 46 ignored** (73 s, peak
  2,409,226,240 B, oom 0; prior 551/0/46, +5 new default tests);
  `./lab/run budget` -> `budget-1798509162` **PASS** (`budget_verdict=PASS`,
  52 s, peak 1,092,231,168 B, oom 0; ready RSS 5,016/6,144 KiB; idle CPU 0
  ns/ctx 0); `./lab/run footprint` -> `footprint-1798509221`
  **`budget_verdict=yes`** (baseline RSS 4,920/6,144 KiB, 0 s peak 86,085,632 B,
  oom 0). `./lab/run real-apps-court` -> `real-apps-court-1798509224`
  **PASS 2/0** (GTK3/Qt6 matrix 10/10, layer-bar menus/recovery PASS, 5.16 s
  test / 5 s container, peak 346,677,248 B, oom 0). `./lab/run omarchy-court`
  -> `omarchy-court-1798509232` **FAIL 5 passed / 2 failed** (74 s, peak
  576,827,392 B, oom 0): existing strict `accepted_connections` assertions
  after worker recovery in `unmodified_omarchy_shell_layer_ipc_menu_worker_recovery`
  (line 3387, expected "6", got "8") and
  `unmodified_omarchy_shell_toplevel_manager_tracks_active_window` (line 6381,
  expected "52", got "54"); all other five real-shell leaves (including
  hyprland IPC, focus grab, global shortcut, idle, slice) passed. Isolated
  rerun `./lab/run shell -- sh -c 'cargo test --locked --offline --features
  lock-fixture,lab-hooks -j 2 --test omarchy_court -- --ignored
  --test-threads=1 --nocapture
  unmodified_omarchy_shell_layer_ipc_menu_worker_recovery'` ->
  `shell-1798509353` **PASS 1/0** (2.45 s). Full rerun `./lab/run
  omarchy-court` -> `omarchy-court-1798509371` **PASS 7/0** (54.85 s, peak
  222,212,096 B, oom 0), all real-shell leaves including ToplevelManager and
  idle. The failing tests' own `qs ipc` client invocations are known transient
  Wayland connections (pre-accepted counts 6 and 52 match shell + qs calls);
  no connection acceptance code changed. Minimal reproducer is the two named
  existing tests under the full court invocation; both pass in the reruns.
  Browser court **NOT RUN** (not requested).
- **Budget/footprint (ceilings unchanged; no measured revision):** authority
  **41,676/42,500 SLOC** in 48 files (was 41,628; +48 in `src/core/input.rs`
  1,412 and `src/session/wayland.rs` 2,939), `src/session/mod.rs` raw
  **6,816/6,830** unchanged, focused control budgets unchanged (`control.rs`
  3,013/3,060, `control_presentation.rs` 464/475, `control_plane.rs`
  2,021/2,050, `control_cli.rs` 1,243/1,260), renderer 1,936/1,980, nested
  presenter 1,214/1,225, adapter Rust 3,935/4,030, Lua shim 777/800, client
  presentation 3,116/3,250; deployment **51,877/52,900 SLOC** (was 51,829;
  +48; 1,023 headroom ~1.9%). Binary footprint from
  `budget-1798509162`/`footprint-1798509221`: authority unstripped
  **36,109,552/37,300,000 B** (+60,344), stripped **4,199,848/4,220,000 B**
  (+7,680; 20,152 B ~0.48% headroom); Lua adapter 2,074,896/2,500,000 and
  616,920/1,048,576 B, Hyprland adapter 1,848,240/1,925,000 and 515,176/536,000
  B unchanged; combined deployment stripped **5,331,944/5,430,000 B** (was
  5,324,264; +7,680; 98,056 B ~1.8% headroom); deps 64 normal / 70 all / 125
  lock; hook strings absent. Rationale for keeping existing ceilings is in
  `docs/decisions.md` D158, `docs/architecture-budget.md` D158 and
  `lab/budgets.env` D158; `docs/contracts.md` §57/§67.
- **Non-claims:** no arbitrary-size input regions; more than 64 valid ordered
  operations fail closed click-through rather than being approximated; no new
  protocol/global/crate/dependency/`Cargo.lock`/lab image change; no change to
  keyboard focus, stacking, lock surfaces, popup-grab capture, pointer
  constraints, cursor shape or touch; overflow is per `wl_region` object and the
  early cap applies to all `wl_region` ops (including opaque regions) with the
  static status message; no client disconnect/protocol error/journal spam; no
  physical GPU/DRM/input/seat/login or full-shell certification claim.
- **Reverse if:** a region with more than 64 positive ordered operations ever
  contains a point (`is_overflow()` false, non-empty `rects()`, `is_empty()`
  false or `contains_local` true); a 65th subtract yields an over-inclusive
  clickable region; a 65th positive op is silently dropped instead of failing
  closed or status is missing; non-positive ops trigger overflow/count toward
  the cap; a `wl_region` exceeds 65 rectangles; real clients/shell regress or
  receive protocol errors/disconnects from the custom dispatch; or any
  budget/footprint ceiling is exceeded.

### D159 evidence — signed hierarchy-aware capture bounds, hierarchy generation and signed target-bound input

- **Delivered contract:** `capture_hierarchy_layers` now returns one
  `CaptureHierarchy { layers, origin_x, origin_y, width, height,
  hierarchy_generation }` over the shared hierarchy helpers. Bounds are the
  checked i64 union of each raw layer's placed tile intersected with existing
  clip when non-NONE (subsurfaces parent-clipped; popups may extend
  left/up/right/down of parent). Signed `origin_x = min_x - placed.x`,
  `origin_y = min_y - placed.y`; image `(u,v)` <-> window-relative
  `(origin_x+u, origin_y+v)`; layers shift by `min_x/min_y` for unchanged
  geometry-only worker materialization; oversize rejects `capture_too_large`.
  Capture response adds `origin_x`/`origin_y` (i64) and
  `hierarchy_generation` (u64) after width/height; input response adds
  `hierarchy_generation`. Deterministic nonzero hierarchy generation hashes
  signed bounds plus ordered surface identity/image-local geometry/src/clip/
  dimensions, excluding content/snapshot/generation/worker/desktop-placement
  changes. `capture` and `input` accept optional
  `expected_hierarchy_generation`; mismatch returns closed
  `stale_hierarchy_generation` with expected/current stamps. `InputAction`
  pointer x/y are signed i32 checked against signed hierarchy bounds,
  mapped to output with checked arithmetic/`MAX_POINTER_COORD`; negative
  popup-outside coordinates deliver popup-local events; outside-hierarchy is
  `invalid_target`, unrelated window/layer occlusion remains `no_target`.
  Protocol version 5 -> 6. CLI input help fixed to default left=272; closed
  aliases side/extra/forward/back/task (275..279) plus `--if-hierarchy-gen`
  added to capture/input help/completions/parsing.
- **Tests:** `tests/capture_window.rs` adds
  `capture_popup_outside_parent_signed_bounds_generation_lock_and_recovery`
  (left/up popup at -10,-5 and right/down popup at 110,80 -> signed origin
  -10,-5, 160x115 exact PPM; reposition to -20,-15 -> 170x125; popup destroy ->
  140x105; content-only commit keeps hierarchy generation; stale/current
  expected hierarchy; overflow popup -> `capture_too_large`; lock rejection;
  worker SIGKILL recovery preserves geometry/capture) and existing tests keep
  exact pixel oracles while asserting new fields. `tests/agent_input.rs` adds
  `agent_input_popup_outside_parent_signed_target_and_hierarchy_generation`
  (negative signed click `(-5,-2)` -> popup local `(5,3)`, animation expected
  input accepted with same generation, reposition old stale/new accepted local
  `(10,10)`, outside `invalid_target`, top-layer cover `no_target` then
  restored, lock rejects injection/capture, worker recovery preserves
  generation/delivery) and CLI `--if-hierarchy-gen`/signed/default-left/
  symbolic-button checks. Courts `capture_court`/`agent_input_court` update to
  `protocol_version=6`; campaign request versions/fields updated without
  schedule change.
- **Validation (fresh bounded lab, serial, `./lab/run` only):**
  `./lab/run doctor` -> `doctor-1798510069` **PASS**; `./lab/run fmt` ->
  `fmt-1798510911` **PASS**; `./lab/run clippy` -> `clippy-1798510627` **PASS**;
  feature clippy `cargo clippy --locked --offline -j 2 --all-targets --features
  lab-hooks -- -D warnings` -> `shell-1798510843` **PASS**; focused pure
  `cargo test --locked --offline -j 2 --lib core::control::tests` ->
  `shell-1798510919` **6 passed / 0 failed**; focused `capture_window` ->
  `shell-1798510927` **11 passed / 0 failed**; focused `agent_input` ->
  `shell-1798510932` **10 passed / 0 failed**; full `./lab/run test` ->
  `test-1798510727` **558 passed / 0 failed / 46 ignored** (41 s, peak
  433,238,016 B, oom 0); `./lab/run capture-court` ->
  `capture-court-1798510939` **PASS 1/0** (`protocol_version=6`);
  `./lab/run agent-input-court` -> `agent-input-court-1798510943` **PASS 1/0**
  (`protocol_version=6`); `./lab/run real-apps-court` ->
  `real-apps-court-1798510866` **PASS 2/0** (GTK3/Qt6 matrix 10/10 +
  GTK3 layer-bar menus/recovery); `./lab/run browser-court` ->
  `browser-court-1798510875` **PASS 1/0** (Chromium 159 10/10);
  `./lab/run budget` -> `budget-1798510772` **PASS** (55 s, peak
  1,302,052,864 B, oom 0, ready RSS 4,664/6,144 KiB, idle CPU 0 ns/0 ctx);
  `./lab/run footprint` -> `footprint-1798510837` **`budget_verdict=yes`**
  (baseline RSS 4,912/6,144 KiB, deps 64/70, hook strings absent).
  `./lab/run omarchy-court` **NOT RUN** (not requested this task). Campaign
  100,000 **NOT RUN** (not requested; schedule unchanged).
- **Budget / footprint (deliberate measured focused revisions):** authority
  **42,020/42,500 SLOC** in 48 files (+344), `src/session/mod.rs` raw
  **6,816/6,830** unchanged; focused `control.rs` 3,063/3,120 (was 3,060),
  `control_presentation.rs` 479/500 (was 475), `control_plane.rs` 2,037/2,050,
  `control_cli.rs` 1,273/1,300 (was 1,260); renderer 1,936/1,980, nested
  presenter 1,214/1,225, adapter Rust 3,935/4,030, Lua shim 777/800, client
  presentation 3,126/3,250; deployment **52,231/52,900 SLOC** (+354). Authority
  unstripped **36,160,080/37,300,000 B** (+50,528), stripped
  **4,215,368/4,220,000 B** (+15,520; 4,632 B ~0.11% headroom); Lua adapter
  2,074,896/2,500,000 and 616,920/1,048,576 B, Hyprland adapter 1,848,240/
  1,925,000 and 515,176/536,000 B unchanged; combined deployment stripped
  **5,347,464/5,430,000 B** (+15,520; 82,536 B ~1.5% headroom). Focused
  ceiling revisions are deliberate measured revisions with rationale in
  `lab/budgets.env`, `docs/decisions.md` D159 and `docs/architecture-budget.md`
  D159; all other ceilings unchanged and no code moved/excluded.
- **Non-claims:** no arbitrary/multi-output capture, GPU/DRM physical
  presentation, new protocol/global/crate/dependency, general synthetic input
  streams/text/IME/drag, popup-local capture coordinate re-origin, or
  physical/seat/login/full-shell claim; campaign schedule unchanged and not
  run; stripped authority binary headroom is tight (4,632 B) and must be
  measured fresh on the next change.
- **Reverse if:** capture clips mapped popups/subsurfaces outside parent
  geometry or includes unrelated windows/panels/lock surfaces, signed
  origin/bounds diverge from exact PPM oracle, hierarchy generation changes on
  content-only/snapshot/worker-recovery/desktop-placement or fails on
  popup/subsurface/root geometry/surface replacement, stale hierarchy is
  accepted/current rejected, negative popup coordinates fail/redirect, outside
  coordinates are accepted, lock allows capture/injection, or any budget/
  footprint ceiling is exceeded.

### D160 evidence — concise README overview, preserved evidence ledger and recovery demonstration

- **Delivered documentation:** moved the existing detailed `README.md`
  unchanged to `docs/evidence-ledger.md` (git rename, 3,074 preserved lines
  plus top archive note) preserving all receipts/tables/history through D159;
  added concise root `README.md` (209 lines) with positioning/status, short
  recovery demonstration, measured performance/footprint table with cited
  artifact IDs, bounded-lab installation/trial instructions, current
  compatibility limitations and documentation links. Added archive pointer
  notes to `docs/decisions.md` and this ledger header; historical entries were
  not rewritten. No production `src/`, test, lab launcher/image/manifest/lock,
  Cargo manifest/lock or dependency change.
- **Fresh D160 validation (bounded lab, serial, `./lab/run` only):**
  `./lab/run doctor` -> `doctor-1798511139` **PASS** (all resource,
  isolation, image-pin and tool checks);
  `./lab/run primitives-campaign --shards 100 --shard 0 --timeout 300` ->
  `primitives-campaign-1798511144` **PASS** (release, `expected=1000
  completed=1000 remaining=0`, `wall_ms=16622`, peak 604,344,320 B, oom 0,
  `forbidden_frames=0`, `reconnect_events=0`, `raw_leak_events=0`,
  `wrong_target_events=0`, `stale_completion_accepts=0`; receipt
  `primitives-campaign-shard-0-of-100.json`); `./lab/run omarchy-court` ->
  `omarchy-court-1798511177` **PASS 7/0** (63.87 s; all real-shell leaves
  including real shell IPC, focus grab, global shortcut and
  ToplevelManager; software-headless 320x240); `./lab/run faults` ->
  `faults-1798511259` **PASS** (`copy` and `arena` transports each 101 seeded
  recoveries, 1.79 s test, 2 s container, oom 0).
- **Cited historical measurements (labeled, not re-run for D160):**
  D159 `budget-1798510772`/`footprint-1798510837` authority stripped
  4,215,368 B (~4.02 MiB), unstripped 36,160,080 B, complete stripped
  deployment 5,347,464 B (~5.10 MiB), ready RSS 4,664 KiB (`budget`) vs
  baseline 4,912 KiB (`footprint`; no-client samples with different settle
  timing), idle CPU 0 ns/0 context switches, authority 42,020/42,500 SLOC in
  48 files, deps 64 normal / 70 all / 125 lock; D159 `test-1798510727`
  558 passed / 0 failed / 46 ignored; D156
  `primitives-campaign-1798505102`/`1798505454`/`1798505805`/`1798506162`
  100,000/100,000; D159 `real-apps-court-1798510866` **PASS 2/0** (GTK3/Qt6
  10/10 + layer-bar); D159 `browser-court-1798510875` **PASS 1/0**
  (Chromium 159 10/10). README labels all as bounded Docker
  software-headless (guest QEMU TCG where applicable) synthetic lab evidence,
  not physical/accelerated validation or general performance superiority.
- **NOT RUN (docs-only D160):** `./lab/run build`, `fmt`, `clippy`, `test`,
  `budget`, `footprint`, `real-apps-court`, `browser-court` and the full
  100,000 campaign; no budget/footprint rerun because production is unchanged.
- **Non-claims:** no production behavior, protocol, compatibility, recovery,
  physical, visual-effects or model-runtime change; drop-in compatibility
  remains OPEN; citations preserve artifact/scope labels.

### D161 evidence — authority helper consolidation gate

- **Scope and behavior:** consolidated exact duplicate authority helpers only:
  removed `capture_error_for` wrapper, delegated `input_reject` to
  `input_reject_hierarchy`, shared control mutation precheck/apply-target/
  presentation-evidence/parse-error helpers in `session/control_plane.rs`,
  centralized the six identical `client_connection` implementations in
  `session/window_identity.rs`, and shared `ctl.rs` request validation. No
  protocol/schema/key-order/error-code/limit/behavior change, no new crate/
  dependency/unsafe, no lab image/manifest/lock change, no code moved/excluded.
  Audited retained distinctions are recorded in `docs/decisions.md` D161
  (`capture_error_json` vs `render_error_json` field differences, schema
  contracts, surface coordinate-space/clip semantics, protocol-specific
  capacity/cleanup rules, validate vs fail-fast error accumulation).
- **Fresh D161 validation (bounded lab, serial, `./lab/run` only):**
  `./lab/run doctor` -> `doctor-1798511509` **PASS**; baseline
  `./lab/run budget` -> `budget-1798511513` **PASS** and
  `./lab/run footprint` -> `footprint-1798511535` `budget_verdict=yes`;
  initial `fmt-1798511591` **FAIL** (blank lines left after removals) fixed,
  final `fmt-1798511614` **PASS**; initial `clippy-1798511605` **FAIL**
  (`&str` label lifetime in shared helper) fixed, final `clippy-1798511617`
  **PASS**; full `test-1798511644` **558 passed / 0 failed / 46 ignored**
  (peak 2,471,919,616 B, oom 0); `capture-court-1798511735` **PASS 1/0**;
  `agent-input-court-1798511738` **PASS 1/0**;
  `control-plane-court-1798511742` **PASS 4/0**;
  `real-apps-court-1798511827` **PASS 2/0** (GTK3/Qt6 matrix 10/10 +
  GTK3 layer-bar menus/recovery); `omarchy-court-1798511835` **PASS 7/0**
  (66.23 s, real shell leaves incl. focus grab, global shortcut and
  ToplevelManager); after `budget-1798511751` **PASS** (peak 1,254,203,392 B,
  oom 0, ready RSS 4,908/6,144 KiB, idle CPU 0 ns/0 ctx); after
  `footprint-1798511811` **`budget_verdict=yes`** (baseline RSS 4,728/6,144
  KiB, deps 64/70, hook strings absent). `browser-court` and 100,000 campaign
  **NOT RUN** (not required; no protocol path semantics changed).
- **Measured budget/footprint (no ceiling revisions):** authority SLOC
  **42,020 -> 41,880 / 42,500** (-140, 620 headroom) in 48 files; focused
  `control_plane.rs` **2,037 -> 1,943 / 2,050** (-94, 107 headroom);
  `selection.rs` 1,762 -> 1,757; `session/mod.rs` raw **6,816/6,830** and
  focused `control.rs` 3,063/3,120, `control_presentation.rs` 479/500,
  `control_cli.rs` 1,273/1,300 unchanged; client presentation 3,126/3,250;
  complete deployment **52,231 -> 52,091 / 52,900** (-140). Authority
  unstripped **36,160,080 -> 36,164,864 / 37,300,000 B** (+4,784); authority
  stripped **4,215,368 -> 4,216,192 / 4,220,000 B** (+824; 3,808 B ~0.09%
  headroom); combined deployment stripped **5,347,464 -> 5,348,288 /
  5,430,000 B** (+824; 81,712 B ~1.5% headroom); Lua adapter 2,074,896/
  2,500,000 and 616,920/1,048,576 B, Hyprland adapter 1,848,240/1,925,000 and
  515,176/536,000 B unchanged. All existing ceilings pass; no numeric ceiling
  changed; stripped authority headroom remains tight and must be remeasured on
  the next change.
- **Non-claims:** helper consolidation only; no new protocol/global/crate/
  dependency, no canonical JSON/key-order/error/limit/behavior change, no code
  moved/excluded, no physical/GPU/seat/login/full-shell claim; courts and tests
  remain bounded Docker software-headless evidence.
