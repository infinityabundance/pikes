![Pikes](docs/pikes.png)

# Pikes

Pikes is an independent, recoverable native-Rust display system for Omarchy
Quattro. The target architecture keeps a persistent **session authority**
(owning accepted Wayland connections, protocol objects, committed scene state
and worker epochs) while a separately killable **presentation worker** composes
and presents frames. Clients keep their Wayland connection and do not
reconnect when the worker fails and is replaced.

**Current milestone: M0 vertical slice plus M2 Step 0 only.** M2 Step 0 adds
the pinned accelerated lab image and a non-default, compile-only Smithay seam
probe (`c8b68d2`). There is still no runtime GL/DRM/EGL/seat initialization,
nested or GPU presentation, seat/input, session-lock, Xwayland, Omarchy shell
integration or diagnostic/model process. The Omarchy integration matrix in
`docs/compatibility.md` is almost entirely `NOT IMPLEMENTED`; gate G4 is open.
R2/R3 recovery tiers are not advertised. This is not a daily-driver compositor
yet.

## What works now (executed in the bounded Docker lab)

- Pure deterministic session core (`src/core/mod.rs`, no unsafe/I/O/clocks):
  commits, presentation intents, in-flight uses, callback bookkeeping, sealed
  snapshot lifetimes, worker epochs, bounded restart/backoff to `Degraded`,
  restoration watermark with queued intervening commits, reconciled removals
  and removal acknowledgements.
- Persistent session authority (`pikes session`) with real Wayland/SHM clients
  on a fixed headless `HEADLESS-1` output (320×240): `wl_compositor`,
  `wl_surface`, `wl_shm` (ARGB8888/XRGB8888), `wl_output`, and a minimal direct
  `xdg-shell` v1 toplevel subset (popups explicitly rejected). Output
  establishment is guarded per epoch: a worker is spawned only after that
  epoch's output generation is successfully created, initialized and
  published; rotation failures are deterministic and reportable.
- Replaceable software worker (`pikes worker`) over bounded `SOCK_SEQPACKET` +
  `SCM_RIGHTS` IPC with reusable send/recv buffers. Client SHM is validated,
  copied into an authority-owned snapshot at commit (a sealed memfd under the
  default `copy` transport, or a page-aligned slot in a persistent arena under
  `arena`), the client buffer is released immediately, and restores read only
  the authority snapshot — never released/overwritten client memory.
- Recovery evidence: one real client connection survives kills at running,
  recv, after-import, before-completion, after-completion and startup
  boundaries; restored output is verified by exact pixels + header epoch/PID;
  duplicate/stale/superseded completions are rejected; commits during
  restoration are presented after watermark callbacks, removals are
  reconciled, and removal acknowledgements advance the presentation watermark;
  second clients keep progressing; 101 seeded recoveries run on **both copy and
  arena transports** in the fault court with constant FD count and bounded RSS.
  The separately invoked extended court (`./lab/run faults-extended`) passes
  **100,000/100,000** recoveries across seven courts and four deterministic
  shards (32 long-lived sessions, 483.6 s total test wall; software headless
  only).
- Snapshot transport selection: `--snapshot-transport copy|mapped|arena`
  (default `copy`; worker `--arena-fd` for arena). The arena transport creates
  one authority memfd sized from the snapshot budget (capped at 64 MiB), maps
  it read-only once in the worker, passes `(offset, len)` with zero per-frame
  descriptors, and retires a published slot only after every reader epoch has
  acknowledged a superseding operation that no longer references it or its
  worker process has been reaped (authority worker-scene shadow + explicit
  quarantine). Historical reader epochs are pruned to the current, live-retired
  and queued epochs (`reader_epoch_entries` stays bounded), and queued arena
  references pin their slot/shadow state at enqueue before socket transmission
  (`de5b589`).
- Hostile SHM inputs (oversized geometry, 64 MiB over-budget buffer without
  copying, truncated pool SIGBUS, malformed stride, unsupported format) are
  contained to the offending connection/commit; a good client continues.
- Damage-based incremental composition (`src/backend/software.rs`,
  `src/backend/worker.rs`): persistent `FrameComposer` with the unchanged
  full-frame `compose_views_into`/`compose_views` path as an independent pixel
  oracle; `Present`/`PresentArena` damage is the clipped union of the old and
  new layer rects; empty damage or damage fully covered by a higher valid opaque
  Xrgb8888 layer skips composition and output write while still updating layer
  state and acknowledging completion (callbacks/releases occur once; output
  header `seq`/pixels stay unchanged); `Remove` completes and reveals only when
  visible; `Hello`/`HelloArena` recovery forces full recomposition including
  empty background. XRGB row-copy forces output alpha `0xFF`; ARGB and
  malformed layers are never assumed opaque. Monolithic and direct benchmark
  controls use the same damage/occlusion semantics and assert oracle parity.
- Bounded outbound backpressure (`src/session/mod.rs`): a nonblocking
  authority→worker send that returns `WouldBlock` queues the message with owned
  descriptors in a FIFO capped at `MAX_OUTBOUND_WORKER_MESSAGES = 256` instead
  of failing the epoch. Bookkeeping (`sent_epochs`, worker shadow, IPC counters)
  applies only on actual socket send; the queue drains each loop and via
  `POLLOUT`, clears on epoch failure/retire/cleanup, and leaves the stall
  deadline unchanged. This fixes epoch restarts when a paused worker's receive
  queue fills at the lab's `net.unix.max_dgram_qlen=10` (~11th send).
- Bounded Docker lab (`lab/`) with a pinned sparse Omarchy v4.6.3 fixture on a
  pinned Arch snapshot, no Python, network disabled for execution, cgroup v2
  limits verified by `doctor`, plus a tiny-budget OOM classification court, a
  split-vs-monolithic benchmark with a pipelined workload court, and a
  separately invoked extended recovery court with deterministic shards,
  duration cap and JSON receipts.
- M2 Step 0 accelerated seam probe and pinned image (`c8b68d2`, **compile-only**):
  the lab image `pikes-lab-omarchy:4.6.3-arch2026-12-20-m2` (190 packages, no
  Python/`llvm-lit`) adds Mesa/GBM, libdrm, seatd/libseat, libglvnd
  EGL/GLES, systemd-libs/libudev and libinput; `./lab/run doctor` verifies
  pkg-config presence/versions for `gbm egl glesv2 libdrm libseat libudev
  libinput`. A non-default `accelerated-seam` feature enables Smithay 0.7.1
  `backend_drm`/`backend_gbm`/`backend_egl`/`backend_session_libseat`/
  `backend_udev`/`renderer_gl` and compiles `src/backend/accelerated_probe.rs`
  (custom `Element + RenderElement<GlesRenderer>` with authority metadata,
  custom `ExportFramebuffer<GbmBuffer>`, worker allocator/exporter/compositor
  aliases, frame/import/DRM/libseat/udev typechecks, compile-time `Send`
  assertions). Observed bounds: `GlesRenderer` and `LibSeatSession` are
  `!Send`/`!Sync`; `DrmDeviceFd` is `Send+Sync`; `DrmDevice` is empirically
  `Send+Sync` in pinned 0.7.1 (not an upstream guarantee); the probe
  element/token and worker aliases are `Send`. No runtime path exists;
  always-on `tests/authority_boundary.rs` enforces that authority/pure-core
  sources carry no renderer/DRM/EGL/GBM/seat tokens and that the probe is
  cfg-gated under `src/backend`. `./lab/run seam` runs offline feature clippy
  plus the probe and boundary tests.

## What is not implemented or proven

- M2 Step 0 is compile-only: no runtime GL/EGL/GBM/DRM/libseat/udev
  initialization, no nested/software-GL worker, no GPU/DRM/VKMS presentation,
  scanout, fences or seat/master reacquisition; no R2/R3 recovery claim.
  Feature test binaries link only `libc`/`libgcc_s`/`ld-linux` (EGL is
  `dlopen`ed at runtime by Smithay).
- No nested/DRM/GPU presentation, DMA-BUF import/leases, fences, direct
  scanout, presentation-time, fractional scale or multi-output.
- No seat, keyboard/pointer input, focus, grabs, clipboard/data-device, popups,
  subsurfaces semantics or layer-shell.
- No session-lock, idle, portals/capture/screen-sharing or Xwayland.
- No Omarchy Quickshell/Hyprland IPC adapter (`./lab/run omarchy` reports SKIP;
  the fixture is sparse and upstream tests rely on Python/Node).
- No diagnostic/model process (architecture invariant: none is required to
  render, recover or shut down).
- Against an **equivalent monolithic Wayland baseline** (real client + same
  authority/protocol/snapshot copy/composition/output, in-process presentation
  with memory snapshots), the latest release run (`bench-1798190775`, software
  SHM headless only, not GPU/DRM evidence) measured: direct 19.63 µs CPU/frame;
  monolithic 43.60 µs/frame (client 15.32 + server 28.28, p50 42.4); **split
  copy 63.85 µs/frame** (client 17.95 + authority+worker 45.91, p50 54.5,
  **+46.5%**); **split mapped 78.28 µs/frame** (p50 71.5, **+79.5%**, negative
  at this 76.8 KiB fixture); **split arena 50.44 µs/frame** (client 18.09 +
  authority+worker 32.35, p50 44.1, **+15.7%**, `minflt=0`, `ipc_fds=0`,
  `arena_allocations=5200`, `arena_retiring_slots=0`). The preceding run
  (`bench-1798184401`) measured copy 64.27 (+44.1%), mapped 79.15 (+77.4%) and
  arena 51.08 (+14.5%) — ordinary run-to-run variance, no material regression.
  Damage-based composition cut absolute CPU on every path (direct
  34.79→19.53; monolithic 57.18→43.22; copy 78.38→61.92; mapped 96.05→76.81;
  arena 65.31→50.13 in the P6/P7 runs), but relative split overhead rose for
  copy/mapped because fixed IPC/process cost dominates once composition is
  cheaper; arena remains ~14–17%. Arena still misses the 5% provisional budget
  and the -20% target; mapped remains negative and copy stays the default. All
  paths still copy 76,800 snapshot bytes per frame. The 5% budget is recorded as
  **FAIL**; accelerated-path measurement is future work. See `docs/evidence.md`
  and D12/D16/D17/D19/D20/D21/D22/D23/D24/D25 in `docs/decisions.md`.

## Performance and workloads

The newest release run (`bench-1798190775`, bounded 2-CPU software SHM headless
lab, 1×160×120 fixture over 320×240; **not GPU/DRM evidence**) reported direct
19.63, monolithic 43.60, split copy 63.85 (+46.5%), mapped 78.28 (+79.5%) and
arena 50.44 (+15.7%) µs/frame; the workload rows below are from
`bench-1798181558` and differ only by run-to-run variance (the newest run
repeated the court with workload2 split 66,744.4 vs monolithic 41,108.7 fps /
1.62×, workload3 66,327.4 vs 33,707.6 fps / 1.97×, workload4 occluded 0.92× and
idle server/worker CPU 0):

| Workload (P7 release run `bench-1798181558`) | Mode | Throughput | CPU µs/frame (client + server/authority+worker) | p50/p99 µs | Volume/nonvol ctx/frame |
|---|---|---:|---|---:|---|
| 2 clients ×4 buffers, 1000 frames/client, warm 8 | monolithic control | 42,121.5 fps | 33.60 (12.20 + 21.40) | 140.7/198.4 | 0.125/0.002 |
| 2 clients ×4 buffers, 1000 frames/client, warm 8 | split arena | 67,270.0 fps (**1.60×**) | 37.20 (12.82 + 24.38) | 167.0/245.9 | 0.740/0.001 |
| 1 client ×4 buffers, 2000 frames, warm 8 | monolithic control | 33,362.5 fps | 38.34 (12.31 + 26.03) | 93.0/130.1 | 0.250/0.002 |
| 1 client ×4 buffers, 2000 frames, warm 8 | split arena | 62,505.4 fps (**1.87×**) | 41.76 (13.13 + 28.63) | 100.4/343.9 | 0.575/0.003 |
| Occluded hidden bottom, 2 clients, 1500 frames, static opaque top | monolithic control | 68,492.4 fps | 25.30 (12.98 + 12.33) | 37.8/54.2 | 0.361/0.001 |
| Occluded hidden bottom, 2 clients, 1500 frames, static opaque top | split arena | 63,025.7 fps (**0.92×**) | 28.26 (13.23 + 15.03) | 79.7/115.0 | 1.239/0.003 |
| Static desktop idle, 400 ms | both | — | server/worker CPU 0 ns (0.0 µs/s) | — | 0/0 |

- **Workload interpretation:** pipelined workloads show a 1.60–1.87×
  throughput advantage from client/authority/worker parallelism on the 2-CPU
  lab, with total split CPU/frame 8.9–11.7% higher and higher tail latency;
  occluded hidden updates show no split throughput advantage (0.92×) and still
  preserve output header `seq`/pixels with callbacks/releases exactly once,
  connection IDs preserved and `arena_retiring_slots=0`; idle CPU is zero on
  both paths; monolithic has no recovery. Concurrent recovery (split arena
  only; monolithic `recovery=N/A`) ran 2 clients ×4 buffers with pre/post
  56,540.3 / 33,807.5 fps, epoch 1→2, workers_spawned 1→2, detect→running
  523 µs, kill→verified output 0.6 ms, accepted connections 2 (IDs 1,2),
  stale/duplicates 0, retiring slots 0, final pixels oracle-verified.
- **Composition microbenchmarks:** release, 20,000 ops: full compose 19.80
  µs/op vs damage compose 5.66 (~71% cheaper, still short of the -80% research
  target), write_frame 5.66, damage_plus_write 11.90 (P6 run: 19.58 / 5.94 /
  5.56 / 11.63). Output publication is separately ~5.7 µs per visible frame.
- **Backpressure:** saturation test (copy and arena), 80 attempts with
  `MAX_IN_FLIGHT=64`, paused worker (`recv_pause`, stall 5 s, retire grace 3 s):
  accepted 64, rejected 16, max in-flight 64, `workers_spawned` 2→2 with no
  worker restart; copy FDs 12→75 peak→12 (worker 5→6→5), authority RSS
  3,696→3,984 KiB, drain 2.0 ms; arena FDs 12/12/12 and 5/5/5, RSS
  3,688→8,920 KiB, drain 1.7 ms, `arena_free_bytes=67,031,040`. Without the
  outbound queue this scenario restarted the worker; the queue kept the epoch
  intact. Lab finding: `net.unix.max_dgram_qlen=10` fills the receive queue
  around the 11th authority send. Queue is FIFO ≤256 messages with owned
  descriptors, bookkeeping only on actual send, drained each loop and via
  `POLLOUT`, cleared on epoch failure/retire/cleanup; stall deadline unchanged.
- **Isolated primitives:** release, 100,000 iterations (mean ns/op; not
  end-to-end frame latency): `session_core_commit_running` 58.3,
  `session_core_worker_presented_running` 47.9,
  `ipc_encode_message_into_present` 22.7, `ipc_decode_message_present` 29.6,
  `arena_slot_allocator_alloc` 36.5, `arena_slot_allocator_free` 37.7,
  `damage_rect_union_clip` 23.0.
- **Suite status:** `./lab/run test` passes **76 tests plus 1 ignored** extended
  target (36 unit + 2 `authority_boundary` + 8 bench + 1 faults + 8 hostile +
  21 integration; 34 s, peak 438,398,976 B, artifact `test-1798190736`);
  `./lab/run seam` passes feature clippy + 1 probe test + 2 boundary tests
  (13 s, peak 937,889,792 B, artifact `seam-1798190720`); default fmt/clippy/
  build pass. `./lab/run faults` passes 101/101 seeded recoveries on both copy
  and arena (copy FD 12→12/RSS +0 KiB; arena FD 12→12/RSS +4 KiB); `./lab/run
  faults-extended` shards 0–3 of 4 pass **100,000/100,000** recoveries across
  seven courts (483.6 s total test wall, 121–122 s container wall per shard);
  `./lab/run bench` passes 8 bench tests (newest `bench-1798190775`: direct
  19.63, monolithic 43.60, copy 63.85 +46.5%, mapped 78.28 +79.5%, arena 50.44
  +15.7% p50 44.1 vs 42.4). The split CPU budget is still **FAIL** (arena
  +15.7%, copy +46.5%, mapped +79.5% vs monolithic in the newest bench run;
  arena varied 14.5–17.5% across recent runs). A **shared-memory IPC ring is
  NOT INTRODUCED**; copy remains the default transport and no
  GPU/DRM/accelerated-path evidence is claimed (M2 Step 0 is compile-only).
  The extended court is separately invoked and not part of routine
  `./lab/run test`.

## Lab usage

Everything builds/tests inside the bounded Docker lab; do not run Cargo on the
host. There is no Python anywhere.

```sh
./lab/run doctor     # verify Docker, cgroup limits, host reserve, pins, isolation
./lab/run build      # cargo build --locked --offline (bounded, network disabled)
./lab/run test       # unit + boundary + integration + hostile + faults + bench tests (76; extended ignored)
./lab/run faults     # seeded 100+ recovery court (copy and arena transports)
./lab/run faults-extended [--shard S] [--shards N] [--max-seconds S] [--timeout S] [--debug]
                     # separately invoked 100,000-recovery court (release default; receipts)
./lab/run bench      # release benchmark + microbenchmarks + workload court (8 tests)
./lab/run oom-court  # disposable 64 MiB cgroup OOM classification court
./lab/run reserve-selftest  # budget/headroom formula with mocked small hosts
./lab/run fmt        # cargo fmt --check
./lab/run fmt-fix    # cargo fmt --all in the bounded container (repo writable)
./lab/run clippy     # cargo clippy --all-targets -- -D warnings
./lab/run seam       # offline feature-gated accelerated-seam clippy + probe/boundary tests
./lab/run omarchy    # SKIP: no pinned shell fixture court at M0
./lab/run shell -- sh -c '...'   # read-only command inside the bounded container
./lab/run clean [--image] [--target] [--cargo]
```

Session/worker options include `--snapshot-transport copy|mapped|arena`
(default `copy`) and worker `--arena-fd`; `./lab/run bench` runs all five paths
including `wayland_split_arena`, and `./lab/run faults` runs the seeded court on
copy and arena. `./lab/run faults-extended` runs deterministic contiguous
shards (`--shard S --shards N`) and writes
`faults-extended-shard-<S>-of-<N>.json` receipts under the artifact directory;
`--max-seconds` stops after the current recovery with an `INCOMPLETE` non-zero
receipt, and `PIKES_EXTENDED_TIMEOUT=7200` bounds each shard (`--timeout`
overrides; `--debug` selects the debug profile). `./lab/run image` and
`./lab/run fetch` are the explicit
limited-network phases;
execution and tests run offline (`--network=none`) with 4 GiB RAM, zero swap,
2 CPUs, 256 PIDs, 2 Cargo jobs and 2 test threads by default (lowered
automatically to preserve host reserve). Run artifacts and cgroup metrics are
written under `lab/artifacts/<run>/` (gitignored).

## Repository layout

```text
Cargo.toml Cargo.lock
src/
  lib.rs, main.rs        # session / worker / ctl process modes
  core/mod.rs            # pure deterministic reducer (deny unsafe)
  arena.rs               # authority-owned persistent snapshot arena
  ipc.rs                 # bounded SEQPACKET + SCM_RIGHTS framing (reused buffers)
  output.rs              # headless frame file with torn-frame detection
  backend/software.rs    # software composition, damage/occlusion, full-frame oracle
  backend/worker.rs      # replaceable worker, persistent composer, fault points
  backend/accelerated_probe.rs # M2 Step 0 compile-only seam probe (non-default feature)
  session/mod.rs         # authority event loop, supervision, snapshots, outbound queue
  session/wayland.rs     # Smithay handlers + minimal xdg-shell v1 subset
  ctl.rs                 # private control socket client
tests/
  common/mod.rs          # real wayland-client fixtures (incl. pipelined multi-buffer) + session helpers
  authority_boundary.rs  # always-on authority/pure-core source boundary checks
  integration.rs         # recovery, boundary kills, stale/duplicate completions, occlusion
  hostile.rs             # malformed SHM, truncation, lifecycle during recovery
  faults.rs              # seeded 100+ recovery court + FD/RSS trends
  faults_extended.rs     # ignored 100,000-recovery court (shards, duration cap, receipts)
  bench.rs               # monolithic vs split + pipelined/occluded/idle/recovery/saturation/primitive court
lab/                     # bounded Docker launcher, pins, package manifest
docs/
  upstreams.md           # pinned sources, observed facts vs hypotheses
  decisions.md           # numbered decisions, risks, reversal conditions
  contracts.md           # executed M0 contracts and limits
  evidence.md            # commands, results, artifacts, known losses
  compatibility.md       # audited Omarchy v4.6.3 integration matrix
  smithay-seam.md        # source audit: DRM/exporter/seat seam for accelerated worker
  accelerated-recovery.md # cited research: DMA-BUF/sync/DRM/seat/GPU-reset recovery seam
```

## License

Apache-2.0 (see `LICENSE`). Upstream pins and their provenance are recorded in
`docs/upstreams.md`.
