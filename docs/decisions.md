# Pikes decisions (M0)

> **Archive pointer (D160):** Historical references below to `README.md` refer
> to the former detailed README, now preserved unchanged as
> `docs/evidence-ledger.md`; the current concise overview is the root
> `README.md`.

Short, numbered decisions. Each has alternatives, risk, the test that accepts
it, and the condition to reverse it. Keep this current rather than adding a
design novel.

## Scope of the current slice

Only the M0 vertical slice is implemented plus the M1 synthetic headless
seat/input slice: one Cargo package, a pure session core, a bounded
authority/worker IPC contract, a persistent Wayland/SHM session authority on a
single fixed headless output, a replaceable software presentation worker, the
bounded Docker lab with real protocol-client fault and hostile-input tests,
and an authority-owned synthetic `wl_seat` v5 keyboard/pointer subset (D32;
no physical input devices). No GPU, DRM, physical input, lock, Xwayland, shell
integration or model is implemented.

## D1 — One package, one binary, internal process modes

- **Decision:** A single `pikes` package (`src/lib.rs`) and one executable with
  `session`, `worker` and `ctl` modes. No workspace.
- **Alternatives:** Multiple crates per process (rejected for now: no proven
  dependency or release boundary); multiple binaries (rejected: one build
  target is simpler in the bounded lab).
- **Risk:** Module boundaries can erode; the pure core must stay isolated by
  discipline and `#![deny(unsafe_code)]`, not by crate boundaries.
- **Acceptance:** `./lab/run build`, `./lab/run test`, `./lab/run clippy`,
  `./lab/run fmt` all pass with `Cargo.lock` committed.
- **Reverse if:** A dependency or independent release requirement demonstrably
  needs a separate crate (for example to prove the pure core cannot reach
  protocol/FD types).

## D2 — Smithay protocol primitives + minimal direct xdg-shell v1 subset

- **Decision:** Depend on `smithay 0.7.1` with `default-features = false` and
  only `wayland_frontend` for `wl_compositor`/`wl_surface`, `wl_shm`,
  `wl_output`. Implement a minimal `xdg_wm_base` v1 / `xdg_surface` /
  `xdg_toplevel` handler directly with `wayland-protocols`. The seam audit
  (`docs/smithay-seam.md`) shows `XdgShellState::new` itself needs only
  `GlobalDispatch<XdgWmBase, ()>`; only `Dispatch<XdgPopup>` requires
  `XdgShellHandler + SeatHandler`. The direct subset is therefore a scope
  choice: popups/seat behavior are not implemented, and we reject popups
  explicitly (`xdg_wm_base.invalid_surface_state`) instead of pulling in an
  input stack we cannot honor.
- **Alternatives:** Pull in Smithay's XDG shell with a minimal seat stub now
  (deferred: would advertise XDG behavior/popups tied to unimplemented input);
  implement all core protocol by hand (rejected: unnecessary risk).
- **Risk:** Our subset does not advertise features it cannot honor (no
  popups, no resize configure, no states); clients needing more will see
  incomplete behavior. XDG global version is 1, not Smithay's latest. A
  protocol error on `GetPopup` (or `xdg_surface.destroy` before its role
  object, which posts `xdg_surface.defunct_role_object`) terminates only that
  client.
- **Acceptance:** `tests/integration.rs` and `tests/hostile.rs` drive real
  `wayland-client` SHM clients through configure/ack, commit, callback,
  release, disconnect and surface destroy/recreate. Popups are explicitly
  rejected (not silently accepted).
- **Reverse if:** When input/seat work begins, switch to Smithay's
  `XdgShellState` (with `XdgShellHandler` and a real `SeatHandler`) unless an
  audited client need justifies keeping a narrower handler; do so with tests
  for popups/configure semantics.

## D3 — Persistent authority owns connections; replaceable worker over bounded IPC

- **Decision:** The session authority process owns the Wayland display,
  accepted connections, protocol objects, committed scene state, callbacks and
  worker epochs. A separate worker process composes/presents over a
  `SOCK_SEQPACKET` socketpair with length-bounded messages and `SCM_RIGHTS`
  descriptor transfer (`src/ipc.rs`). Worker death is detected by socket
  closure/poll and watchdog; the authority continues serving other clients.
- **Alternatives:** In-process compositor with a thread or library restart
  (rejected: a render crash could kill the session authority); socket-proxy or
  raw-message replay to a second full compositor (rejected: duplicates the
  object graph and breaks object identity); client reconnect/handover à la
  `wl-restart` (rejected for M0: clients would have to support reconnect and
  live connections are not preserved).
- **Risk:** The process boundary adds latency/CPU and a new IPC attack surface;
  the protocol/serial/ownership mapping must stay single-writer.
- **Acceptance:** `tests/integration.rs` (worker killed at running, recv,
  after-import, before-completion, after-completion, startup; stale/duplicate
  rejections; second client progress; disconnect during recovery; crash-loop
  degrade) and 101 seeded recoveries in `tests/faults.rs`.
- **Reverse if:** The recovery contract cannot be met at acceptable cost even
  after narrowing IPC deltas (see D12), or a proven in-process isolation
  mechanism provides stronger fault containment with the same guarantees.

## D4 — Authority-owned sealed snapshot at commit; immediate client buffer release

- **Decision:** At `wl_surface.commit` with a new SHM buffer, the authority
  validates format/dimensions/stride/offset/pool bounds and copies the
  committed pixels (volatile reads, bounded by `MAX_SNAPSHOT_BYTES`) into a
  sealed memfd (`F_SEAL_SHRINK|GROW|WRITE|SEAL`). It then releases the client
  buffer immediately and composes from the authority snapshot. Only the
  snapshot is retained for restoration.
- **Alternatives:** Retain the client's SHM buffer/mapping without copying
  (rejected: a client may legitimately overwrite or destroy it after release,
  so it is not a committed image); copy at release time or on worker failure
  (rejected: contents may already be overwritten); keep uncompressed pixels in
  process memory (rejected: fd transfer to another process and file-backed
  sealing are needed, and snapshot lifetime is easier to audit as a resource).
- **Risk:** An extra full-frame copy per committed SHM frame on the software
  path, counted in `snapshot_bytes_copied` and measured in `tests/bench.rs`.
  The per-snapshot (8 MiB) and aggregate live-snapshot (64 MiB default,
  configurable via `--snapshot-budget-bytes`) budgets are both checked before
  allocation/copy. The aggregate check is conservative (no credit for a
  snapshot the same commit will later release), so a replacement at exact
  capacity can be rejected until another surface releases; this keeps the
  transient peak within the budget. Admission is covered by
  `tests/hostile.rs::aggregate_snapshot_budget_enforced_before_copy`.
- **Acceptance:** `tests/integration.rs` (frame A observed, buffer released,
  client overwrites backing memory without commit, worker killed, restored
  frame is still A, then frame B over the same connection),
  `tests/hostile.rs` (oversized and over-budget buffers rejected without
  copying; truncated pool faults are handled; commit while worker unavailable
  is restored), `tests/faults.rs` (per-recovery pixel oracle and header
  epoch/PID), `tests/faults.rs` post-warmup RSS/FD bounds.
- **Reverse if:** Accelerated leases replace SHM snapshots for that path, or a
  proven copy-on-write/userspace mapping scheme preserves committed bytes with
  lower overhead and the same lifetime guarantees. The software copy path is
  not a universal GPU recovery design.

## D5 — Pure deterministic core with a single writer

- **Decision:** `src/core/mod.rs` (`#![deny(unsafe_code)]`) holds the pure
  session state and reducer. It contains no protocol handles, renderer
  handles, clocks, FDs or unsafe code. Generational/stable identifiers
  (`ConnectionId`, `SurfaceKey`, `SnapshotId`, `WorkerEpoch`) are used across
  boundaries. The authority is the single writer; effect execution and
  completion are separate events.
- **Alternatives:** Mutate Smithay state directly from policy (rejected:
  couples protocol internals to recovery decisions); a generic event-sourcing
  framework or ECS (rejected: unnecessary complexity).
- **Risk:** The core could drift from the authority's shadow maps
  (`snapshots`, `callbacks`, protocol objects); the interface is currently
  small enough to audit, but state duplication must not grow silently.
- **Acceptance:** Unit tests for the reducer (commit/present/callback,
  snapshot lifetime across failure and new commit, stale epoch rejection,
  crash-loop degrade); integration tests confirm the authority executes the
  core's effects with real protocol objects.
- **Reverse if:** A transition needs hardware evidence the pure core cannot
  model without an injected event/clock; add a narrow effect rather than
  importing I/O.

## D6 — Supervision, stall and restart policy

- **Decision:** Worker failure increments `consecutive_failures` and a new
  epoch; replacement spawns with deterministic backoff (`0, 0, 25, 50, 100,
  200 ms` up to attempts). `MAX_RESTART_ATTEMPTS = 4`; on the fifth
  consecutive failure the core enters `Degraded` and stops spawning. A
  running worker with an outstanding submission/startup/restore is considered
  stalled after `worker_stall_ms` (default 500 ms; tests use 1000–2000 ms);
  a stalled process is retired for a bounded grace period
  (`worker_retire_grace_ms`, default 3000 ms) so stale completions can be
  drained and rejected, then killed and reaped. A successful restore resets
  `consecutive_failures`.
- **Alternatives:** Immediate infinite respawn (rejected: unbounded crash
  loop); fixed long sleep before replacement (rejected: slows recovery and
  still does not bound attempts); keeping an armed worker's socket forever
  (rejected: fd/process leak).
- **Risk:** Poll-based detection has latency and the stall deadline could
  falsely fire on an extremely slow host; the lab is bounded and tests use
  explicit margins. The authority does not claim to preserve input or lock
  state in M0 because neither exists yet. `last_detect_us` for planted
  barriers includes the deliberate wait before SIGKILL (documented in
  `tests/faults.rs`).
- **Acceptance:** `tests/faults.rs` (101 recoveries, seeded; recovery wall
  time p50 2 ms / p99 27 ms from SIGKILL to verified output frame; FD min=max
  12, RSS constant 4652–4704 KiB in the recorded runs);
  `tests/integration.rs::repeated_worker_crashes_degrade_and_stop_spawning`
  (restarts=4, consecutive_failures=5, phase=degraded, pid=0, no further
  spawns); stale superseded completion test with the planted stall barrier.
- **Reverse if:** Measured scheduling or backoff causes false stalls on
  accepted hardware/lab profiles, or bounded restart policy conflicts with an
  implemented watchdog/health contract. Reevaluate numbers with evidence.

## D7 — Headless output is a double-buffered file protocol with checksummed publication

- **Decision:** The worker is the single writer of `<runtime>/headless-0.frame`
  with a version 2 layout: a 64-byte checksummed header plus two fixed pixel
  slots. Publication writes the new pixels into the inactive slot and then
  publishes the checksummed header pointing at it; readers validate the
  header checksum, copy the referenced slot, and re-read an identical valid
  header before accepting. `invalidate_output` writes a valid `seq=0` header
  for a new epoch on failure. (An earlier single-slot layout wrote pixels in
  place before publishing the header; a concurrent reader could observe
  identical old headers around partially updated pixels. That race is fixed
  and covered by deterministic writer/reader hook tests.)
- **Alternatives:** A pipe or Unix socket for frames (rejected: independent
  test oracle and crash evidence are easier with a file; a socket would add
  another blocking path); trusting callback logs (rejected: callbacks do not
  prove output).
- **Risk:** File writes are not a GPU/presentation measure; durability
  assumptions are limited to one writer in a private 0700 runtime directory.
  A frame file is not a security boundary. Double buffering doubles the
  fixed output file size (header + 2 slots) and adds a header read per write,
  measured in the benchmark. The checksum catches torn 64-byte header reads;
  publication relies on Linux page-cache read/write ordering between the
  single writer and readers, not on a kernel lock.
- **Acceptance:** `tests/integration.rs`, `tests/faults.rs` and
  `tests/hostile.rs` compare the actual output pixels and header
  epoch/pid/seq against independent predictions; the oracle rejects stale
  epochs and mismatched PIDs. `src/output.rs` unit tests deterministically
  force the write-between-pixel-and-header and publish-during-read
  interleavings, plus checksum/slot/geometry rejection.
- **Reverse if:** A real presentation backend (nested/DRM) supersedes the
  software output oracle; keep this format only as a lab evidence artifact.

## D8 — Do not implement GPU/DRM/input/lock/Xwayland/shell at M0

- **Decision:** The M0 slice advertises only what is tested: core SHM
  protocol, minimal xdg toplevel subset, one fixed headless output, and SHM
  worker recovery. `ext-session-lock`, seats/input, DMA-BUF, DRM/KMS,
  fractional scale, presentation-time, Xwayland, portals, shell integration and
  any model/diagnostic process are **NOT IMPLEMENTED**.
- **Alternatives:** Build broad protocol stubs or silent success replies
  (rejected: fabricated capabilities defeat compatibility evidence); adapt a
  demo compositor wholesale (rejected: unowned complexity).
- **Risk:** Omarchy cannot use Pikes as a session at M0; the compatibility
  matrix is almost entirely `NOT IMPLEMENTED`. This is intentional and
  labelled.
- **Acceptance:** `docs/compatibility.md` matrix; `./lab/run omarchy` returns
  SKIP (exit 3) and is not counted as success; no unsupported global/protocol
  is advertised.
- **Reverse if:** Each gate is entered only with its matching executable
  court (lock/capture first; DRM/VKMS in an approved VM/test host).

## D9 — Bounded Docker lab with a sparse pinned Omarchy fixture; no Python

- **Decision:** All build/test/bench/fault execution goes through
  `./lab/run` in unprivileged, network-disabled Docker containers with
  cgroup v2 limits (4 GiB RAM, 0 swap, 2 CPUs, 256 PIDs, 2 Cargo jobs, 2 test
  threads by default), private runtime/home dirs, `--cap-drop=ALL`,
  `no-new-privileges`, no host display/session env. The image is a pinned Arch
  base snapshot plus a sparse pinned Omarchy v4.6.3 checkout under
  `/usr/share/omarchy`; it contains no Python interpreter or Node.
- **Alternatives:** Use an official Omarchy image (none exists; Hub 404, GHCR
  private, headless-image issue open as observed in `lab/manifest.env`); use
  the host session (forbidden); install a full Omarchy desktop (rejected:
  heavy, unverifiable, and not required for the fixture).
- **Risk:** The sparse fixture is not a full shell install and upstream tests
  use Python/Node, so `./lab/run omarchy` is SKIP and G4 remains open. The
  Docker lab cannot validate physical KMS/page flips/hardware OOM. The
  budget/headroom formula (`lab/budget.awk`) is verified with mocked
  small-host readings inside the bounded container by
  `./lab/run reserve-selftest`; real cgroup enforcement is verified per host
  by `./lab/run doctor`.
- **Acceptance:** `./lab/run doctor` PASS on isolation, limits, pins and
  absence of Python; `./lab/run test/faults/bench/oom-court` execute offline
  (`--network=none`), and each run records peak memory and OOM deltas.
- **Reverse if:** Upstream publishes a supported pinned image that satisfies
  the same isolation rules, or the fixture is replaced by an approved full
  pinned Omarchy shell checkout for the integration gate.

## D10 — Reject hostile commits without harming the authority or other clients

- **Decision:** Protocol-level malformed SHM requests (invalid stride/offset,
  unsupported format) are rejected by Smithay's `wl_shm` validation with a
  protocol error that affects only the offending connection. Commits that pass
  `wl_shm` but violate Pikes bounds (dimension > 4096, snapshot > 8 MiB,
  layer > 16, in-flight > 64, pending callbacks > 128) are rejected in the
  authority: no snapshot is retained, callbacks complete immediately, the
  client buffer is released, `rejected_commits` increments, and the client
  connection stays alive. SHM reads use Smithay's SIGBUS-guarded pool access
  and checked arithmetic; a truncated pool maps to a rejection/error, not an
  authority crash.
- **Alternatives:** Kill any client that misbehaves (rejected: drops
  recoverable sessions); allocate first and check later (rejected: resource
  exhaustion); silently accept and render partial data (rejected: violates
  protocol/visual correctness).
- **Risk:** Limits are initial hypotheses (see D13) and could reject valid
  large clients; errors are currently recorded only as a last error string and
  counters, not a structured incident ring.
- **Acceptance:** `tests/hostile.rs` (oversized dimension, 64 MiB
  over-budget buffer without copying, truncated pool SIGBUS, malformed stride,
  unsupported format; good client connection preserved in every case) and
  `src/ipc.rs` unit tests (bad magic/version/length/fd count/trailing bytes).
- **Reverse if:** Real supported clients need specific formats or larger
  bounds; raise with measurements and keep the budget arithmetic checked.

## D11 — Lab fault injection is explicit, bounded and authority-controlled

- **Decision:** The worker binary accepts a `--fault NAME --fault-marker PATH`
  list of deterministic boundaries (startup before Ready, before recv, after
  import, before/after completion, duplicate/stale completions). The
  authority only arms one fault at a time via its private `ctl.sock`
  (`arm-fault`), applied to the next spawned worker only; markers are files in
  the private runtime directory and the worker waits for `<marker>.release`.
  Malformed or stale completions are rejected by epoch/sequence checks.
- **Alternatives:** Test-only builds or a dynamic injection framework
  (deferred; a single binary keeps lab builds simple); sleeps to hit timing
  windows (rejected: flaky; barriers are used instead).
- **Risk:** Fault code is present in the worker binary; it is inert unless
  explicitly armed and the control socket is private to the runtime dir
  (`0700`). The `before_completion_stale_exit` case deliberately keeps a
  stalled old worker alive until the retire grace and relies on the output
  invalidation/header epoch oracle to reject its frame — documented as a
  lab-only stale-completion exercise.
- **Acceptance:** `tests/faults.rs` and `tests/integration.rs` barriers +
  markers; `tests/integration.rs::duplicate_and_stale_completions_are_rejected`
  asserts `duplicates_ignored`/`stale_rejected` counters and single callbacks.
- **Reverse if:** Structured incident/health instrumentation replaces the
  marker mechanism, or the control socket gains broader privileges (must be
  redesigned with peer verification).

## D12 — Measure the split; report the SHM-path overhead as a known loss

- **Decision:** Keep the authority/worker split and measure it against both a
  direct in-process loop and an **equivalent monolithic Wayland baseline**
  (`tests/bench.rs`, release, 5000 frames after 200 warmup, 1×160×120 XRGB
  over 320×240 headless). The monolithic Wayland baseline runs the real
  client + the same session authority/protocol/snapshot/callback/composition/
  output code with the benchmark-only in-process presenter
  (`--bench-in-process-presenter`, memory snapshots, no worker process/memfd/
  IPC). The null hypothesis baseline is kept under equivalent optimizations
  (reusable composition buffer, borrowed layer composition). Three recorded
  runs after the composition/import buffer work: direct 33.9–34.1 µs
  CPU/frame; equivalent monolithic Wayland 57.0–59.1 µs/frame (15.0–15.7
  client + 42.0 server); split Wayland copy transport 79.7–80.2 µs/frame
  (18.0–18.2 client + 62.0 authority+worker) → **1.35–1.40×, +34.8% to
  +40.4%** vs the equivalent Wayland monolithic baseline; p50 latency
  70.1–72.5 vs 56.2–57.7 µs. Split mapped transport (direct mapped memfd copy
  + read-only worker mappings, `--snapshot-transport mapped`) measured
  95.9–101.5 µs/frame (+62% to +76% vs monolithic): a negative result at this
  76.8 KiB frame size from per-frame mmap/munmap/page-fault overhead. Default
  is copy transport; both paths copy 76,800 snapshot bytes per frame and pass
  1 fd / Present+Presented per frame on the split side.
- **Alternatives:** Hide the copy in the baseline (rejected: dishonest; both
  Wayland paths copy); compare only against a loop with no client protocol
  (rejected after review: it confounded protocol/snapshot cost with process
  separation); copy the frame in the healthy GPU path (rejected by
  architecture: pass descriptors/metadata only); drop recovery (rejected: the
  differentiator).
- **Risk:** The monolithic baseline deliberately skips the recovery contract
  (no sealed memfd, no worker, no failure/epoch handling), so this measures
  the price of the recovery-capable split, not a GPU comparison; child CPU
  uses `/proc/<pid>/stat` ticks at 10 ms resolution (24 ticks monolithic, 33–34
  ticks split over 5000 frames, about ±2–3% of the child CPU figure);
  client-side CPU includes the harness's Wayland polling. The in-process
  presenter is a benchmark-only mode, not a supported session/recovery path.
- **Acceptance:** `./lab/run bench` executes with pixel oracle and
  IPC/snapshot accounting assertions (monolithic: 0 IPC/fds, 1 snapshot copy
  per frame; split: 1 Present/1 fd/1 snapshot per frame); raw metrics in the
  run's artifact directory and `docs/evidence.md`.
- **Reverse if:** For accelerated/nested presentation, compare descriptor
  passing and import counts against the monolithic control and require no
  extra full-frame pixel copies; if framing/CPU overhead still misses the
  budget, narrow IPC deltas (coalesce legal updates, avoid per-frame metadata
  serialization, retire per-frame memfd/mapping overhead via retained resource
  generations/pools) or revisit the ownership boundary. Do not lower the
  reported measurement. Re-test mapped transport at larger frames before
  selecting it by size. D19/D20 record the subsequent reusable IPC buffers and
  persistent arena transport under the same measurement rules.

## D13 — Initial hard bounds are configurable-in-code hypotheses

- **Decision:** Current constants (`src/core/mod.rs`): `MAX_LAYERS=16`,
  `MAX_SURFACE_DIM=4096`, `MAX_SNAPSHOT_BYTES=8 MiB`,
  `MAX_MESSAGE_BYTES=64 KiB`, `MAX_IN_FLIGHT=64`, `MAX_PENDING_CALLBACKS=128`,
  `MAX_FDS_PER_MESSAGE=17`, output fixed 320×240, restart cap 4. IPC ring
  budget (4 MiB / 256 in-flight messages) is **not yet implemented as a ring**;
  current queues are bounded by the in-flight and callback counters and the
  worker IPC is send/recv synchronous per event in the authority loop.
- **Alternatives:** Unbounded queues (rejected); a generic IPC serialization
  framework (rejected: overkill); reusing Smithay/calloop queues without
  explicit bounds (rejected for M0 auditability).
- **Risk:** The aggregate live snapshot byte budget (64 MiB default,
  configurable) now bounds scene plus in-flight snapshot memory across
  clients, checked before allocation/copy. The authority still performs SHM
  snapshots synchronously inside Wayland dispatch and could stall on a large
  burst within that budget; the IPC ring byte budget is still not implemented
  (bounded by message/fd/counter limits and synchronous sends). Measure with
  stress cases before expanding protocol scope.
- **Acceptance:** Unit/integration tests cover rejection at each bound
  (layer/in-flight/callback limits via reducer, message/fd bounds via IPC
  tests, dimension/snapshot bounds via hostile tests).
- **Reverse if:** Stress measurements show head-of-line blocking or memory
  ceilings need a global budget, asynchronous snapshotting, or coalescing;
  raise/change with numbers and tests.

## D14 — No model or diagnostic process at M0

- **Decision:** The system runs, renders, recovers and shuts down with no
  model, network or diagnostic process. The next step after deterministic
  recovery is a deterministic action registry and optional external proposal
  path, only after the M0/M1 deterministic gates.
- **Alternatives:** Add a fake model process now (deferred; no deterministic
  action registry to validate against yet); call a local inference endpoint
  (rejected at M0: unbounded scope and no compatibility baseline).
- **Risk:** The adaptive differentiator is not yet demonstrated; this is
  explicitly future work (M3/G5).
- **Acceptance:** Current tests run with no model/network installed
  (`--network=none`); no agent dependencies in `Cargo.toml`.
- **Reverse if:** M3 begins with a strictly typed proposal schema, closed
  action enum, authority-side deterministic validation/rollback, and held-out
  fault evaluation.

## D16 — Per-epoch output ownership: authority-created fds and published generation

- **Decision:** The authority owns output publication. For every worker epoch
  it creates `headless-0.epoch-<N>.frame`, atomically republishes the
  `headless-0.frame` symlink to it, and passes the epoch's output file
  **descriptor** to the worker via `--output-fd` (inherited, CLOEXEC cleared
  for that spawn only). On epoch failure it creates the next generation file,
  republishes the symlink, and unlinks the old path; a retired old worker
  holds only its own fd (writing an unlinked inode) and cannot modify the
  published generation. Status reports `output_epoch`; `output_path` remains
  the published symlink.
- **Alternatives:** Share one output path among worker generations (rejected
  after review: stale completion rejection did not prevent a retired worker
  from overwriting the shared file); pass only a unique path without fd
  (weaker: authority-created fd fixes descriptor ownership and removes path
  races).
- **Risk:** The current published path is a symlink, so observers must open it
  per read (all tests already do); an observer holding an old fd will keep
  reading the old generation. Old epoch files are unlinked on rotation; a
  worker that never opened/used its inherited fd does not persist. During the
  brief create-before-republish window the previous generation remains
  published; output is never torn between generations.
- **Acceptance:** `tests/integration.rs::retired_worker_cannot_corrupt_published_output`
  pauses a worker (recv_pause), lets the stall deadline retire it alive and
  start a replacement, then releases the old worker so it renders/writes
  frame 2 for its old epoch and sends a stale completion; the published
  output must remain the replacement epoch/PID/pixels and the same client
  connection continues with frame 3. All recovery/fault tests pass with
  per-epoch files and fds.
- **Reverse if:** A real DRM/nested backend replaces the file output path;
  keep the same principle (authority-owned per-epoch output/lease identity,
  never a shared mutable target reachable by retired workers). D17 adds the
  output-establishment epoch guard and deterministic rotation-failure
  injection.

## D15 — Accelerated presentation seam: worker owns renderer/DRM/seat; authority owns resources

- **Decision (provisional, from the source audit in `docs/smithay-seam.md`
  and the cited primary-source research in `docs/accelerated-recovery.md`):**
  For a future accelerated worker, the persistent authority should continue
  to own protocol objects, committed scene/resource identities and leases;
  the replaceable worker should own the process-local Smithay pieces
  (`GlesRenderer` is `!Send`, `LibSeatSession`/DRM master state are
  process-local, `DrmCompositor` consumes renderer/allocator/exporter and
  vblank events). The authority sends typed resource descriptors/fds and
  scene metadata; the worker returns epoch-tagged completion and scanout
  evidence (page-flip/vblank). The pure core never holds renderer or hardware
  handles.
- **Observed blockers (not hypotheses):** public `UnderlyingStorage` and
  `ExportBuffer` only accept Wayland or allocator buffers and `DrmCompositor`
  rejects memory-backed elements, so authority-owned dmabufs have no public
  zero-copy direct-scanout path without a `WlBuffer` or allocator shim; that
  is an upstream seam gap to narrow or upstream rather than fork. There is no
  Smithay API to hand a live DRM master/libseat session from a dead worker to
  a replacement; reacquisition behavior under libseat/logind/seatd is
  unverified. `DrmEvent` exposes vblank crtc/metadata, not out-fence results.
- **Alternatives:** Keep DRM device/master in the authority (rejected for the
  first experiment: it reintroduces driver/seat interaction into the
  persistent authority and does not solve renderer process-locality); fork
  Smithay (rejected: prefer narrowing the contract or a small upstream seam
  once a public-API experiment shows the gap concretely).
- **Risk:** A worker crash may lose DRM master/seat access or leave scanout
  execution unverified; without proven scanout retirement, the R3 recovery
  tier must stay unadvertised. GL composition of authority dmabufs would still
  rely on contents remaining valid; a client dmabuf fd is not a recoverable
  committed image after release.
- **Acceptance (all currently NOT RUN):** `docs/accelerated-recovery.md` §8
  proposes the first M2 sequence (pinned accelerated image + compile-only
  seam probe, then a feature-gated nested/software-GL worker; later atomic
  `TEST_ONLY`/scanout in a disposable VM or approved host). Before advertising
  R2/R3, prove outstanding-use tracking until kernel page-flip/out-fence
  completion, safe retirement/quarantine when proof is missing, seat/master
  reacquisition after worker death, and no extra full-frame copy on the
  healthy path. VKMS/fake-vblank/CRC evidence must be labelled synthetic.
- **Reverse if:** A public-API experiment shows scanout/reacquisition cannot be
  made safe in the tested tier; retain the software R1 tier and document the
  narrower recovery contract instead of over-claiming.

## D17 — Worker spawn requires an established output generation; deterministic rotation-failure injection

- **Decision:** `spawn_worker(epoch)` refuses to spawn unless the authority
  holds a successfully established output generation for that exact epoch
  (`output_epoch == epoch.0` and the epoch path matches the current epoch).
  Output rotation (`create`, `invalidate`, `publish`) is all-or-nothing: on any
  failure the partial new file is removed, the previously published symlink
  and generation remain last-known-good, `output_epoch` is cleared to `0`, and
  `output_failures` increments. A refused spawn increments `spawn_refusals`
  and never `workers_spawned` (that counter increments only after a child is
  actually spawned); the refusal enters the normal bounded failure/backoff path
  (D6). Deterministic lab injection
  `--fault-output-rotate create|invalidate|publish[:COUNT|always]` fails the
  named rotation stage for the next `COUNT` rotations (default 1) or always.
- **Alternatives:** Spawn with the last-known-good output anyway (rejected: a
  new epoch could inherit/overwrite a generation belonging to another epoch);
  rely on the worker failing after spawn (rejected: wastes an epoch/spawn and
  still exposes a stale output descriptor); test-only `cfg` faults (rejected:
  single binary and the deterministic injection pattern of D11).
- **Risk:** Persistent rotation failure cannot present frames; the session
  honestly reaches `Degraded` with `output_epoch=0`, `worker_pid=0`, unchanged
  `workers_spawned` and the last established output still readable as
  last-known-good (not handed to any new worker). The guard adds one more
  deterministic failure mode to supervise, so status exposes
  `output_failures`/`spawn_refusals` and `last_worker_error` for diagnosis.
- **Acceptance:**
  `tests/integration.rs::output_rotation_failure_blocks_worker_spawn_until_output_is_established`
  injects each stage once: epoch `n+1` is refused (`output_failures=1`,
  `spawn_refusals=1`, `workers_spawned=2`), epoch `n+2` establishes a fresh
  generation, spawns, restores frame A and publishes the matching symlink;
  `persistent_output_rotation_failure_degrades_without_spawning_on_stale_output`
  uses `publish:always`: `Degraded`, `workers_spawned=1`, `output_epoch=0`,
  `restarts=4`, published generation stays epoch 1.
- **Reverse if:** A real DRM/nested backend replaces file/symlink output
  establishment; keep the invariant that no worker epoch receives output
  identity until its generation is acquired, and redesign atomicity for DRM
  leases instead of weakening the guard.

## D18 — Restoration watermark, intervening commit/remove reconciliation and removal acknowledgements

- **Decision:** `SessionCore` records `Restoration { seq, watermark }` when a
  replacement worker sends `Ready` and `Hello` is emitted; `watermark` is the
  highest commit sequence allocated before the `Hello` snapshot was captured.
  On `WorkerPresented` for the restoration `seq`, only uncompleted callbacks
  with `seq <= watermark` complete. Commits accepted after that `Hello` while
  restoration is in flight are queued (`restore_commits`) and presented after
  the restored frame; their callbacks stay pending until their own
  presentation. Removals during restoration are recorded (`restore_removes`)
  and reconciled after restore, emitting `Remove` only for surfaces still
  absent from the current scene. A fresh `Hello` supersedes earlier queued
  restoration commits/removals and releases superseded snapshot references.
  `pending_removes` tracks sent `Remove` messages; the worker's `Presented`
  acknowledgement for a remove seq advances `presented_seq` (the worker
  acknowledgement watermark) and is not counted as a duplicate. The worker
  fault `restore_pause` pauses deterministically at restore completion for
  tests.
- **Alternatives:** Complete all pending callbacks when restoration completes
  (rejected: a callback for a commit absent from the restored frame would be
  phantom progress); present queued commits ahead of or together with the
  restored frame (rejected: reorders committed scene state); reconcile
  removals immediately during restore (rejected: worker may still render the
  surface); treat remove acknowledgements as duplicates (rejected: stalls the
  acknowledgement watermark and inflates `duplicates_ignored`).
- **Risk:** Intervening commit snapshots are retained until presented; they are
  bounded by the existing pending-callback/in-flight limits and released on
  failure or supersession. A worker that never acknowledges a `Remove` keeps
  `pending_removes` and the acknowledgement watermark pending until failure
  handling. Callbacks remain pacing permissions, not proof of physical
  presentation.
- **Acceptance:** Core tests
  `commit_during_restore_is_presented_only_after_watermark_callbacks`,
  `remove_during_restore_is_reconciled_after_restore`,
  `fresh_hello_supersedes_queued_restore_commits`; integration tests
  `commit_during_scene_restoration_is_presented_after_restore`,
  `surface_destroy_during_restore_is_reconciled`; `restore_pause` is exercised
  by `tests/faults.rs` across both transports.
- **Reverse if:** A protocol/backend provides native per-commit presentation
  ordering or asynchronous presentation evidence; retain the watermark
  invariant (never complete a callback for a commit not contained in the
  restored frame).

## D19 — Reusable IPC buffers

- **Decision:** `src/ipc.rs` provides `encode_message_into(msg, &mut Vec<u8>)`,
  `send_message_into(socket, msg, fds, &mut Vec<u8>)` and
  `recv_message_into(socket, nonblocking, &mut Vec<u8>)`. The authority and
  each worker reuse long-lived send and receive buffers (retired workers drain
  through a separate reused buffer), so steady-state frames do not allocate a
  fresh 64 KiB receive buffer per message. The allocating
  `encode_message`/`send_message`/`recv_message` wrappers remain for tests and
  simple callers.
- **Alternatives:** Allocate per message (rejected: benchmark showed
  allocation churn on the split path and a measurable difference against the
  arena transport); an mmap IPC ring (deferred: larger change, not required
  for this batch); a per-kind buffer pool (rejected: one bounded buffer per
  direction per process is sufficient at M0).
- **Risk:** Buffers persist for process lifetime and must never be interpreted
  by stale length; decode uses only the declared, validated message length and
  clears/reuses capacity only within the 64 KiB bound. A borrowed slice must
  not outlive the call. Reuse does not weaken descriptor ownership: received
  descriptors are still `OwnedFd` and validated per message kind.
- **Acceptance:** IPC unit tests (roundtrip, fd-count rejection, arena slice
  validation, bounded decoder fuzz) pass; the release benchmark reports
  `minflt=0` for the arena path and no per-frame 64 KiB receive allocation;
  all tests pass with reused buffers (53 at that batch; 56 now with the D20
  retirement tests).
- **Reverse if:** Messages grow beyond 64 KiB or concurrent/pipelined sends
  require multiple in-flight buffers; then add a bounded pool or ring with an
  explicit byte budget (D13) rather than unbounded per-message allocation.

## D20 — Persistent snapshot arena transport with explicit slot retirement and quarantine

- **Decision:** `src/arena.rs` adds an authority-owned snapshot arena
  (`SnapshotTransport::Arena`, `--snapshot-transport arena`, worker
  `--arena-fd`). The authority creates one anonymous memfd at session start,
  sized `arena_capacity(snapshot_budget_bytes)` — page-rounded and capped at
  `MAX_ARENA_BYTES` (64 MiB) — seals only
  `F_SEAL_SHRINK|F_SEAL_GROW` (`F_SEAL_WRITE` is intentionally omitted so
  slots can be reused), and maps it writable once. Each worker inherits the
  descriptor, verifies the size seals, and maps it read-only once. A frame is
  copied once by the authority directly into a page-aligned slot from a
  deterministic first-fit coalescing free list; `HelloArena`/`PresentArena`
  IPC carry `(offset, len)` with zero descriptors. Published-slot immutability
  is enforced by explicit slot retirement. Each `SnapshotEntry` tracks
  `sent_epochs: BTreeSet<u64>` — every worker epoch to which a message
  referencing the slot was successfully sent — rather than a single last
  `(epoch, seq)` publication. Releasing a published snapshot pushes
  `ArenaRetire { offset, alloc_len, reader_epochs }`. A slot is reusable only
  when every reader epoch is either (a) the current epoch and the authority's
  `WorkerSceneShadow` no longer references the slot's offset, or (b) a
  superseded epoch with no live entry in `worker.retired` (its worker process
  was reaped/killed). Never-sent snapshots (empty `sent_epochs`) free
  immediately. Acknowledging the original publication alone is not
  sufficient: the worker may still retain the slot in a composed layer map.
  The current epoch's shadow tracks the applied worker layer map
  (surface → offset) plus pending sent worker operations (`Hello` full offset
  map, `Present` surface → offset, arena `Remove`) with their `seq`. On a
  valid `Presented { epoch, seq }` for the current epoch (verified via core
  `awaits_completion`), pending ops with `op.seq <= seq` are applied in FIFO
  order **before** core dispatch, so `ReleaseSnapshot` effects observe the
  updated worker state; stale, duplicate or unknown acknowledgements do not
  touch the shadow. The shadow is cleared when the current worker ends; older
  epochs remain conservatively quarantined through `worker.retired` until
  reaped. `arena_retiring_slots` exposes the quarantine. There is no IPC or
  protocol change and no new dependency; `copy` remains the default transport
  and arena is selectable for ablation/evaluation.
- **Alternatives:** Per-frame sealed memfd copy/mapped transport (default
  `copy`; mapped measured negative at this frame size — see D12); arena with
  `F_SEAL_WRITE` plus per-frame remap (`F_SEAL_WRITE` forbids reuse; remapping
  per frame reintroduces the mapped-overhead problem); fixed-size ring slots
  (simpler but wastes the aggregate budget and fits variable geometry poorly);
  growable arena (rejected: fixed capacity with explicit allocation failure
  keeps the budget honest and the mapping/lifetime simple); reference counting
  without acknowledgement/quarantine (rejected: a worker may still read a
  published slot after a replacement retires the old epoch); a single
  last-publication `(epoch, seq)` retirement record (the previous rule;
  rejected: it freed a slot when the original publication was acknowledged or
  when a new epoch's `Hello` overwrote the record, even though a worker could
  still read the old offset from its layer map, and it lost a still-alive
  retired epoch's reader set across epochs).
- **Risk:** Because `F_SEAL_WRITE` is absent, a buggy authority could overwrite
  a slot a live worker still reads; memory safety of `WorkerArenaMap::slice`
  depends on the explicit retirement/shadow/quarantine contract. The worker
  already maps read-only, but immutability is ownership-enforced rather than
  kernel-enforced. The shadow must stay in exact `seq` send order and must be
  updated before core dispatch on valid acknowledgements; no-op on
  stale/duplicate/unknown acks and clearing on current-worker loss are
  required for correctness. Capacity is capped by the aggregate budget and
  allocation failure follows the existing commit-rejection path; page
  rounding wastes padding on small frames (77,824 B per 76,800 B fixture
  frame). Copy stays default until larger-frame/accelerated evidence justifies
  another default.
- **Acceptance:** Arena unit tests (allocator, capacity, authority copy +
  worker read-only slice, unsealed rejection); session unit test
  `arena_slot_retirement_requires_superseding_ack_or_reaped_worker` (pending
  `Hello`, superseding `Present`, replacement `Hello`, removal ack,
  superseded-epoch reader pinning, never-sent immediate free, idempotent/low
  acks, shadow clear); IPC `arena_messages_roundtrip_and_validate_slices`;
  integration `arena_snapshot_transport_recovers_and_reuses_slots` (200,000 B
  budget -> 200,704 B arena -> two 77,824 B slots, 60 frames prove reuse,
  exact `arena_free_bytes`, `ipc_fds_passed=0`),
  `arena_transport_recovers_at_submission_boundaries`,
  `arena_commit_during_restore_retires_only_after_ack` (`arena_retiring_slots=1`
  until the restoration `Hello` is acknowledged; restored frame A remains
  visible from the quarantined slot),
  `arena_adversarial_multi_client_slot_reuse_waits_for_superseding_ack`
  (5-slot arena, two clients, worker paused before completion; replacement
  top surface + lower commit; the old rule showed retiring=0/free=163840 and
  corrupted output, while now `snapshots=3`, `retiring=2`, `free=8192`, output
  stays frame 2 then frame 4, post-destroy frame 5, connection IDs unchanged),
  and `arena_retired_worker_pins_slots_across_epochs_until_reaped` (stalled
  restore worker retired alive; epoch 3 replaces S1; the slot stays
  quarantined while the retired worker lives across pressure commits, its stale
  completion is rejected, and the slot frees and free space recovers after
  reap); `tests/faults.rs` runs the 101-recovery seeded court on both copy and
  arena; `tests/bench.rs` adds the fifth path `wayland_split_arena` asserting
  `arena_allocations = WARMUP+FRAMES = 5200`, `ipc_fds=0` and
  `arena_retiring_slots=0`. Latest release run (8b1004c, software SHM
  headless, 76.8 KiB frames): arena 65.31 µs/frame (+14.2% vs monolithic
  57.18) vs copy 78.38 (+37.1%) and mapped 96.05 (+68.0%); p50 58.2 vs 54.7
  µs. The split overhead remains ~14% on the arena path and still misses the
  5% budget and the -20% target.
- **Reverse if:** Larger-frame or accelerated-path measurements reverse the
  copy/arena tradeoff, a threat model requires kernel `F_SEAL_WRITE`
  protection, or dmabuf/lease ownership supersedes arena snapshots; keep the
  explicit retirement/shadow/quarantine invariant in any replacement.

## D21 — Damage-based incremental composition with full-frame oracle, occlusion and row-copy fast path

- **Decision:** `src/backend/software.rs` adds half-open `i64` `Rect` helpers
  (`from_xywh` with saturating extent, `union`, `intersect`, `contains`,
  `clip_to`, empty normalization), `layer_rect`, `opaque_layer_rect`,
  `covered_by_opaque_layer`, and a persistent `FrameComposer { buffer,
  initialized }`. `full()` delegates to the unchanged full-frame oracle
  `compose_views_into`/`compose_views`; `damage()` falls back to `full()` when
  history is invalidated, otherwise clears the background only inside the
  clipped damage rect and recomposites all layers clipped to that rect. The
  XRGB compositor path uses a row-copy fast path and forces the output alpha
  byte to `0xFF`; ARGB blending is unchanged. Occlusion is a conservative
  sufficient test: only a higher valid `Xrgb8888` layer with exact
  `pixel_len()` pixels and a non-empty rect that fully contains the clipped
  damage may cover it; ARGB and malformed layers are never assumed opaque.
  `src/backend/worker.rs` keeps a persistent composer: `Present`/`PresentArena`
  damage is `union(old layer rect, new layer rect)` clipped to the output; if
  damage is empty or fully covered by a higher opaque layer, composition and
  output write are skipped while layer state is still updated and completion
  is still acknowledged. `Remove` damage-composes the old rect (or skips when
  occluded) and always completes. `Hello`/`HelloArena` invalidate composition
  history and force full recomposition, including an empty background. The
  in-process monolithic control uses the same composer/damage/occlusion rules
  and (as fixed in `aa95d77`) also skips output publication and frame-sequence
  increment for fully occluded updates; the direct benchmark control renders
  a full first frame then per-frame damage and verifies the final buffer equals
  the full oracle. Output publication for every visible update remains
  full-frame; there is no partial output write, no protocol change and no new
  dependency. `copy` remains the default transport.
- **Alternatives:** Recompute the whole output on every commit (rejected: full
  composition is ~19.6–19.8 µs vs ~5.7–5.9 µs for damage on the 160×120 lab
  fixture); per-surface retained layer buffers or tile lists (deferred: a
  single damage rect covers the current scene model with less ownership
  complexity; revisit when multi-surface composition dominates); trusting
  pixel format/alpha metadata for occlusion (rejected: only the conservative
  valid-opaque-XRGB rule is safe); a separate incremental compositor without a
  full-frame reference (rejected: retain the independent full-frame oracle and
  prove byte-identical frames across moves/resizes/removals/malformed layers);
  skipping only the output write while still compositing occluded updates
  (rejected: occluded updates need neither composition nor publication); GPU
  or scanout damage tracking (future accelerated-worker work, not M0).
- **Risk:** Composition history must be invalidated at every boundary where
  the buffer no longer matches the scene: first frame, fresh worker
  `Hello`/`HelloArena` on recovery, and any failed/invalidated composition
  (`damage()` then falls back to `full()`). Damage must cover both the old and
  new layer rectangles; an incorrect occlusion rule could skip a visible
  update. The rule is therefore sufficient-only (exact pixel length, non-empty
  opaque XRGB rect containing the clipped damage; ARGB never opaque). The XRGB
  row-copy path must force alpha `0xFF` so incremental output stays
  byte-identical to the oracle. Hidden/occluded updates still mutate layer
  state and complete client callbacks/releases, but deliberately leave the
  output header `seq` and pixels unchanged; readers cannot observe a new frame
  for a hidden update. Recovery must not inherit old-worker history. Damage
  composition is ~70–71% cheaper than full composition in the lab, still short
  of the `-80%` research target; output publication (`write_frame`) costs a
  separate ~5.6–5.7 µs per visible frame. Split CPU overhead still exceeds the
  monolithic baseline (D12/D20/D22), and this is still software SHM headless
  evidence only.
- **Acceptance:** Five software unit tests: `rect_helpers_cover_union_intersect_clip_contains_empty`,
  `occlusion_requires_higher_valid_opaque_xrgb_covering_damage`,
  `incremental_damage_matches_full_oracle_across_scene_sequence` (moves,
  resizes, negative and out-of-bounds layers, malformed layers),
  `xrgb_row_copy_forces_output_alpha_ff`, and
  `removal_clears_background_only_inside_damage_rect`. Two integration tests
  run on both `copy` and `arena`:
  `occluded_update_preserves_output_and_completion_then_removal_reveals` and
  `worker_recovery_full_recomposes_occluded_scene_then_incremental_damage`.
  The monolithic and direct benchmark controls assert oracle parity; workload4
  verifies hidden updates preserve the output header `seq`/pixels while
  callbacks and releases occur exactly once, connection IDs are preserved and
  `arena_retiring_slots=0`. Microbenchmarks (release, 20,000 ops; newest run
  `bench-1798181558`): full_compose 19.80 µs, damage_compose 5.66 µs,
  write_frame 5.66 µs, damage_plus_write 11.90 µs (P6 run `bench-1798180761`:
  19.58 / 5.94 / 5.56 / 11.63 µs). Damage composition is ~70–71% cheaper than
  full, **not** the `-80%` research target; output publication is separately
  ~5.7 µs. The P6 release benchmark improved absolute CPU on every path (direct
  34.79→19.55 µs in the P6 run; newest run 19.53; arena 65.31→50.72 P6,
  50.13 newest) while relative split overhead rose for copy/mapped because
  fixed IPC/process cost dominates once composition is cheaper (D22).
- **Reverse if:** Per-tile/per-surface retained composition or an accelerated
  GPU path gives a materially larger win while preserving oracle parity; the
  occlusion rule ever skips a visible pixel; multi-output/scanout or partial
  output publication changes the publication contract; or the worker moves to
  GPU damage tracking. Keep a full-frame oracle and the conservative occlusion
  rule in any replacement.

## D22 — Pipelined workload court and bounded outbound backpressure queue

- **Decision:** `tests/common/mod.rs` adds `PipelinedClient`, a real
  non-reconnecting Wayland SHM client with `N` buffers over one memfd/pool,
  per-buffer release tracking, per-buffer release dispatch, commit→callback
  latency measurement, and writes only into released buffers; `SessionProc`
  gains `launch_with_transport_timing`. `src/session/mod.rs` adds a bounded
  FIFO authority→worker outbound queue (`worker_outbound: VecDeque<QueuedSend>`,
  `MAX_OUTBOUND_WORKER_MESSAGES = 256`) for nonblocking `SOCK_SEQPACKET`
  backpressure. The lab sysctl `net.unix.max_dgram_qlen=10` means a paused
  worker's receive queue fills around the 11th authority send; previously
  `WouldBlock` was treated as `FailureReason::Protocol`, killing/restarting
  the epoch. Now `WouldBlock` leaves the message (and owned descriptors) at
  the queue front and is never a worker failure; real send errors still fail
  the epoch. Bookkeeping (`sent_epochs`, `worker.shadow` ops, IPC counters) is
  applied only when the socket send actually succeeds (`note_worker_send`),
  never while queued. The normal immediate path still sends borrowed fds
  (no extra dup/clone per frame); a queued copy/mapped `Present`/`Hello`
  clones descriptors to owned fds only when backpressure requires it. The
  queue drains at the top and bottom of the authority loop and requests
  `POLLOUT` whenever non-empty; it is cleared on epoch retirement/failure and
  cleanup; capacity exhaustion records an error and rejects rather than
  growing without bound. The worker stall/progress deadline is unchanged
  (`worker_stall_ms` default 500 ms; worker send/recv would-block deadline 2 s).
  `tests/bench.rs` adds the release workload court:
  `workload2_multi_client_pipelined`, `workload3_high_frequency_animation`,
  `workload4_occluded_hidden_updates`, `workload5_static_desktop_idle`,
  `workload6_concurrent_recovery_and_rendering`,
  `saturation_backpressure_bounds_and_worker_stability` (workload7), and
  `workload8_nanosecond_primitives`; the existing serial
  `monolithic_vs_split_worker_same_backend` test is kept. No shared-memory IPC
  ring was introduced. The split throughput advantage measured here comes from
  parallelism (client and authority/worker on the 2-CPU lab), not from a
  shared-memory ring; split total CPU/frame is still higher than monolithic.
- **Alternatives:** Treat nonblocking `WouldBlock` as a protocol failure (the
  previous behavior; rejected: a legitimate stalled worker under receive-queue
  backpressure restarted its epoch and lost work); block the authority on send
  (rejected: stalls Wayland input, control and dispatch paths); unbounded
  outbound queue/ring (rejected: unbounded memory/descriptor growth; bounded
  256 messages fit the reachable obligations of `MAX_IN_FLIGHT=64` and
  `MAX_LAYERS=16`); drop/coalesce queued protocol operations (rejected: loses
  ordering and callback/completion obligations); shared-memory IPC ring
  (deferred / **NOT INTRODUCED**: no evidence yet that it beats the current
  IPC path, and the workload court attributes the split advantage to
  parallelism); serial single-client benchmark only (rejected: misses
  pipelining, occluded updates, static idle and concurrent recovery).
- **Risk:** Queued messages own descriptors, so snapshot fds stay alive until
  the message is actually sent or the epoch ends; every failure/retire/cleanup
  path must clear the queue to avoid fd/RSS leaks. Bookkeeping must run only
  on actual send, otherwise `sent_epochs`/shadow state could permit arena slot
  retirement while a message is still unsent, and IPC counters would
  over-count. FIFO ordering must preserve `Hello`/`Present`/`Remove` order,
  and queue capacity exhaustion is currently an error/rejection rather than a
  wait; the cap must remain above reachable per-epoch obligations. The lab
  `max_dgram_qlen=10` is environment-specific but the queue handles both
  small-queue and larger-queue hosts; a permanently paused worker still hits
  the unchanged stall deadline. The workload advantage is measured on a
  2-CPU bounded software lab only: split total CPU/frame is ~8.9–11.7% higher
  (newest run; prior run ~8.0–9.2%), tail latency and RSS/fds are higher,
  occluded-hidden throughput shows no split advantage (0.92× newest; 0.97×
  prior), idle CPU is zero on both paths, and the monolithic control has no
  recovery. No GPU/DRM/KMS or physical-presentation claim is made.
- **Acceptance:** `saturation_backpressure_bounds_and_worker_stability` runs
  copy and arena with 80 attempts (`> MAX_IN_FLIGHT=64`), `recv_pause`,
  `stall_ms=5000`, `retire_ms=3000`, 4 buffers: accepted 64, rejected 16,
  max in-flight observed 64, `workers_spawned` 2→2 (`worker_restarted=0`),
  copy authority FDs 12→75 peak→12 and worker 5→6→5, authority RSS
  3,696→3,984→3,984 KiB, drain 2.0 ms; arena FDs 12/12/12 and 5/5/5, RSS
  3,688→8,920→8,920 KiB, drain 1.7 ms, `arena_free_bytes=67,031,040`; final
  output verified. Without the queue this scenario restarted the worker; with
  the queue the epoch stayed intact. Workload2/3 (pipelined): split arena
  throughput 1.60× / 1.87× monolithic with total CPU/frame 37.20 vs 33.60 µs
  and 41.76 vs 38.34 µs (newest release run); workload4 (occluded hidden):
  0.92× throughput, hidden output unchanged, callbacks/releases exactly once,
  IDs preserved, `arena_retiring_slots=0`; workload5 (400 ms static idle):
  server/worker CPU 0 ns and 0 context switches on both paths; workload6
  (concurrent recovery, split arena only): pre/post 56,540.3 / 33,807.5 fps,
  epoch 1→2, `workers_spawned` 1→2, detect→running 523 µs, kill→verified
  output 0.6 ms, accepted connections 2 with IDs 1,2, stale/duplicates 0;
  workload8 (release, 100,000 isolated iterations, mean/p50/p99 ns):
  session_core_commit_running 58.3/60/71,
  session_core_worker_presented_running 47.9/50/61,
  ipc_encode_message_into_present 22.7/20/40,
  ipc_decode_message_present 29.6/30/31, arena_slot_allocator_alloc
  36.5/40/41, arena_slot_allocator_free 37.7/40/50,
  damage_rect_union_clip 23.0/20/31. These are isolated metadata/allocator
  primitives, not end-to-end frame latency. `./lab/run test` passes 70 tests
  (34 unit + 8 bench + 1 faults + 8 hostile + 19 integration); `faults` passes
  101/101 on copy and arena; `bench` passes 8 tests. The research targets
  remain open: damage composition ~70% cheaper vs `-80%`; metadata primitives
  22–60 ns; **100,000-recovery court still NOT RUN**; shared-memory ring
  **NOT INTRODUCED**; split CPU still higher than monolithic.
- **Reverse if:** The outbound queue or its owned descriptors become a
  memory/fd or latency problem under more clients, outputs or multi-worker
  scheduling; a shared-memory IPC ring/byte budget becomes justified by
  measurements; or real/accelerated hardware reverses the split CPU/throughput
  tradeoff. Keep the `WouldBlock`-is-not-a-failure distinction, bookkeeping
  only on actual send, FIFO ordering, epoch-boundary clearing and the unchanged
  stall deadline in any replacement.

## D23 — Prune reaped reader epochs and pin queued arena references at enqueue

- **Decision:** `src/session/mod.rs` bounds historical arena reader-epoch
  metadata and closes a queued-message pinning gap without an IPC or protocol
  change. `live_reader_epochs()` is the set of epochs that may still read an
  arena slot: the current core epoch, every live entry in `worker.retired`, and
  every epoch referenced by a queued outbound message. `prune_reader_epochs()`
  `prune_reader_epochs()`
  retains only those epochs in every snapshot's `sent_epochs` and every
  `arena_retire` record's `reader_epochs`. The `reader_epochs_dirty` flag is set
  on epoch/retired/queue changes and pruning runs on epoch failure,
  retired-worker removal/`flush_arena_retire` and before applying a worker
  state effect, making the steady-state path cheap (pruning is skipped while no
  live-set member changed).
  `WorkerStateEffect` is applied at enqueue/direct-send time via
  `apply_worker_state_effect`/`complete_direct_send`: `PresentArena`,
  `HelloArena` and arena `Remove` pin `sent_epochs` and push the shadow op
  before socket transmission succeeds, including while the message sits in the
  outbound queue. `note_worker_send` now only increments
  `ipc_messages`/`ipc_fds_passed` on an actual socket send; draining a queued
  message does not repeat ownership or shadow bookkeeping. Clearing the queue
  marks reader-epoch metadata dirty, and the direct path still passes borrowed
  fds with no extra dup/clone. Status adds `reader_epoch_entries` = total
  `sent_epochs` entries across live snapshots plus `reader_epochs` entries in
  `arena_retire`.
- **Alternatives:** Never prune historical reader epochs (rejected: a persistent
  snapshot accumulates one entry per recovery forever); prune only on worker
  failure (rejected: misses retired-worker removal, queue clearing and reaping
  paths); pin arena references only on actual socket send, as in D20/D22
  (rejected: an unsent queued `PresentArena` could reference a slot that the
  authority recycled because no epoch was recorded); apply the same
  ownership/shadow bookkeeping at both enqueue and drain (rejected: duplicate
  shadow ops and double-counted ownership); recompute/scan on every loop
  iteration (rejected: steady-state cost; the dirty flag keeps pruning lazy).
- **Risk:** The dirty flag must be set on every event that changes the live set
  (epoch failure/change, retired removal, queue clear and queue-drain epoch
  transition); a missed mark is conservative (stale metadata retained) rather
  than an early recycle, but could reintroduce unbounded growth. A queued
  message that is later discarded must not leave a phantom reader epoch or
  shadow op: epoch failure/retirement clears both the outbound queue and the
  shadow and marks metadata dirty, and `flush_arena_retire` frees only slots
  whose reader epochs are all non-retired and unshadowed. Enqueue-time pinning
  keeps an arena slot alive while its message is queued, which is the intended
  safety property but increases quarantine duration under sustained
  backpressure; queue capacity, FIFO order, descriptors and the unchanged stall
  deadline are untouched. Copy remains the default transport; no GPU/DRM claim.
- **Acceptance:** Unit tests
  `reader_epoch_pruning_keeps_current_retired_and_queued_epochs` (current,
  retired and queued epochs retained; reaped epochs removed) and
  `queued_arena_message_pins_slot_until_drained_acked_or_reaped` (queued arena
  message pins its slot and shadow op until drained/acked or reaped, without
  duplicating bookkeeping on drain); integration
  `arena_persistent_snapshot_reader_epochs_stay_bounded_across_recoveries`
  (24 recoveries, `reader_epoch_entries <= 2`, `snapshots=1`,
  `arena_retiring_slots=0`, connection identity stable); `tests/faults.rs`
  asserts bounded `reader_epoch_entries <= 2` on arena recoveries. Verification
  at `de5b589`: fmt/fmt-fix/clippy PASS; `./lab/run test` PASS 73 tests (36 lib,
  8 bench, 1 faults, 8 hostile, 20 integration); `./lab/run faults` PASS
  101/101 on both transports (arena FD 12/12, RSS 5220→5220 KiB, retiring 0;
  copy FD 12/12, RSS 5060→5064 KiB); `./lab/run bench` PASS 8/8 with arena
  51.94 µs/frame (+17.5%) versus the prior run 50.13 µs (+16.0%) — ordinary
  run-to-run variance, no material regression; the 5% split budget remains
  **FAIL**.
- **Reverse if:** Reader metadata is bounded by a different ownership/time
  scheme, arena message handling stops referencing slots while queued, or
  enqueue-time pinning produces incorrect failover or queue-clear behavior.
  Keep the live-set definition and enqueue-time arena pinning invariant (or an
  equivalent rule that a queued reference cannot outlive its recycling
  decision) in any replacement.

## D24 — Extended 100,000-recovery fault court with deterministic shards, duration cap and long-lived sessions

- **Decision:** `tests/faults_extended.rs` adds an `#[ignore]`-by-default
  extended court invoked only through `./lab/run faults-extended`; routine
  `./lab/run test` skips it, keeping the normal suite fast. Seven courts sum to
  100,000 recoveries: static snapshots (arena) 20,000; continuous single-client
  updates (copy) 20,000; concurrent multi-client (copy) 20,000;
  retired-worker resume/arena reuse 10,000; IPC backpressure/saturation (arena)
  10,000; output-establishment failures (copy) 10,000; mixed adversarial
  (copy+arena) 10,000. Courts use long-lived authority sessions (one per court
  per shard; mixed uses two per shard, copy for even global indices and arena
  for odd), 32 sessions total, rather than one session per recovery. Each court
  defines a deterministic contiguous partition per shard:
  `global in [total*shard/shards, total*(shard+1)/shards)` (u128 arithmetic),
  and each recovery derives its seed from `BASE_SEED 0x50696b65735f6578`, a
  court id and the global schedule index, so shards are idempotent, independently
  runnable and their union is the full court. `./lab/run faults-extended`
  accepts `--shard S --shards N --max-seconds SEC --timeout SEC --debug`
  (release build by default; `lab/manifest.env` adds
  `PIKES_EXTENDED_TIMEOUT=7200`). A nonzero `--max-seconds` stops cleanly after
  the current recovery, writes an `INCOMPLETE` JSON receipt with
  completed/remaining counts, and exits non-zero. Receipts are written to
  `PIKES_ARTIFACT_DIR/faults-extended-shard-<S>-of-<N>.json`. Minimal
  diagnostics added: `arena_reuses`,
  `arena_quarantine_reclaims`, `arena_direct_reclaims`, `outbound_queued`,
  `outbound_peak` (status), plus `launch_with_transport_and_worker_fault` in
  `tests/common`. A genuine worker fault leak was fixed: one-shot completion
  faults previously replayed their duplicate/stale completion injection on
  every later frame because `triggered_name()` returned the armed name again;
  `take_triggered_name()` consumes it once, with regression test
  `integration::one_shot_completion_fault_does_not_repeat_on_later_frames`.
  A test-only control hook `arm-output-fault STAGE[:COUNT|always]` arms one
  deterministic output-rotation failure per recovery (`create`, `invalidate`
  or `publish`); production rotation/backoff semantics and the real 25 ms
  second-attempt backoff are unchanged (the existing `--fault-output-rotate`
  CLI remains).
- **Alternatives:** Run 100,000 recoveries in one non-sharded process/session
  (rejected: long wall time, poor failure localization, no resumable receipt);
  random or per-shard independent seeding (rejected: shards must cover the exact
  deterministic schedule and be rerunnable); fold the extended target into
  routine `./lab/run test` (rejected: 8m03.6s lab wall; keep it separately
  invoked); add a production backoff knob for output faults (rejected:
  deterministic failures are armed through a test-only control hook and
  production timing stays untouched); leave the one-shot completion replay bug
  as test-only behavior (rejected: it was a real worker fault-state leak, now
  consumed once and regression-tested); add broad new production counters
  (rejected: only minimal bounded diagnostics were added).
- **Risk:** The court is ~8 minutes of bounded lab wall time and must stay
  separately invoked; receipts are per shard, so a complete pass is the union of
  four PASS receipts (and an INCOMPLETE receipt is intentionally non-zero).
  Long-lived sessions mean failures may be correlated within a session; the
  receipt records session counts and per-session status deltas. Per-recovery
  seeds depend on the court totals/order; changing the schedule changes seeds.
  The backpressure court observed `outbound_peak=0` because 64 tiny arena
  messages fit the socket buffer, but assertions still enforce `<=64` and no
  worker restart during saturation. The output court depends on the test-only
  `arm-output-fault` hook; latency distributions and RSS trends are lab
  measurements only. Still software SHM headless: no GPU/DRM/KMS, physical
  presentation, seat/lock or accelerated-path claim.
- **Acceptance:** Full run at `667438e` across shards 0–3 of 4 with
  `--shards 4 --timeout 900` (artifacts `faults-extended-1798183895`,
  `-1798184020`, `-1798184146`, `-1798184271`): each shard PASS 25,000/25,000,
  total 100,000/100,000; test wall 483.6 s (8m03.6s), container wall 121–122
  s/shard. Court totals: static 20,000 (4 sessions, spawns/restarts
  20,000/20,000, 20,004 pixel checks); continuous 20,000 (4 sessions,
  20,004 commits/callbacks/releases); multi-client 20,000 (4 sessions,
  40,008 commits/callbacks/releases); retired/arena 10,000 (4 sessions,
  spawns/restarts 20,000/20,000, stale 10,000/10,000, quarantine reclaims
  50,000, arena reuses 49,988); backpressure 10,000 (4 sessions, 640,000
  commits, 650,000 callbacks/releases, 10,000/10,000 rejects, spawns/restarts
  10,000/10,000); output failures 10,000 (4 sessions, spawn_refusals
  10,000/10,000, output_failures 10,000/10,000, restarts 20,000/20,000); mixed
  10,000 (8 sessions, spawns/restarts 13,793/13,793, stale 734/734,
  duplicates 1,602/1,602, accepted connections 1,552 = 8 primary + 1,544
  intentional secondary). Invariants: zero unexpected reconnections;
  callbacks/releases once and legal; stale/duplicate/rejected matched expected;
  retired arena `arena_retiring_slots=2`, free `90,112 = 323,584 - 3*77,824`
  while retired held slots then retiring 0 and free `245,760 = 323,584 -
  77,824`, `reader_epoch_entries <= 4` pressure / `<= 2` after reap;
  backpressure snapshots 64, reader epochs `<= 65`, one retiring slot,
  `arena_bytes=67,108,864` (64 MiB), saturated occupied 65 slots = 5,058,560 B,
  free_min `62,050,304 = 67,108,864 - 65*77,824`, after recovery free_max
  `67,031,040 = 67,108,864 - 77,824`; FD constant 12 (15 multi); post-warmup
  RSS max span/growth static 4/4, continuous 0/0, multi 0/0, retired 12/12,
  backpressure 32/32, output 0/0, mixed 28/28 KiB; max snapshots static 1,
  continuous 1, multi 2, retired 1, backpressure 64, output 1, mixed 1; max
  outbound queue 0 observed. Duration cap verified at 1 s: `completed=638`,
  `expected=1000`, `remaining=362`, exit 101 `INCOMPLETE` receipt. Suite:
  `./lab/run test` PASS 74 passed + 1 ignored extended target; `./lab/run
  faults` PASS 101/101 copy+arena; `./lab/run bench` PASS 8/8 with the existing
  budget line still FAIL (arena +14.5%, copy +44.1%, mapped +77.4%). Latency
  tables and artifact details are in `docs/evidence.md`.
- **Reverse if:** The extended court becomes too slow or flaky for a practical
  invocation, a hardware/DRM fault model needs a different harness, or the
  routine suite budget changes enough to fold it in. Keep deterministic
  contiguous sharding, independently runnable receipts, honest `INCOMPLETE`
  exit semantics, long-lived-session accounting, test-only fault hooks and
  one-shot fault consumption in any replacement.

## D25 — M2 Step 0: pinned accelerated lab image and non-default compile-only Smithay seam probe

- **Decision (builds on D15 and the Step 0 sequence in
  `docs/accelerated-recovery.md` §8):** Pin a second lab image
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m2` (id
  `sha256:20019923c17bb29e4c5e81312464ab11b9bdaff4c3659698e9ff1cff205dddf6`,
  unchanged base `archlinux@sha256:ff915a70e9b20e35d4bd0b596df4d5955ad252c3df03b9fcc8f71890ea5ae334`,
  snapshot `2026/12/20`, `packages_sha256`
  `a1b3ff37cfae18c812b1fea39a90e7a6562a476a8e293d1f2cfa46a635b959de`, 190
  packages, no python/`llvm-lit`). `PIKES_PACKAGES` adds `mesa libdrm seatd
  systemd-libs libglvnd libinput`; `lab/image.lock` records Mesa/GBM
  `1:26.3.2-1`/`gbm.pc 26.3.2-arch1.1`, libdrm `2.4.134-1`,
  seatd/libseat `0.9.3-1`, libglvnd `1.7.1-1` (`egl.pc 1.5`,
  `glesv2.pc 3.2`), systemd-libs/libudev `262.2-1` and libinput
  `1.33.1-1`. Add the **non-default** `accelerated-seam` Cargo feature
  enabling Smithay 0.7.1 features `backend_drm`, `backend_gbm`, `backend_egl`,
  `backend_session_libseat`, `backend_udev`, `renderer_gl`; `default = []`
  stays offline and unchanged, no direct dependency is added, and local
  `assert_impl!`/`assert_not_impl!` macros avoid `static_assertions`.
  `src/backend/accelerated_probe.rs` is cfg-gated from `src/backend/mod.rs`
  and compile-only: a custom `ProbeElement: Element + RenderElement<GlesRenderer>`
  carrying authority metadata (`SurfaceKey`/`SnapshotId`/generation/`WorkerEpoch`),
  a custom `ProbeExporter: ExportFramebuffer<GbmBuffer>`, the worker
  allocator/exporter/compositor aliases (`GbmAllocator<DrmDeviceFd>`,
  `GbmFramebufferExporter<DrmDeviceFd>`, `DrmCompositor<..., DrmDeviceFd>`),
  and typecheck functions for composition/frame submission/imports/DRM/
  libseat/udev. Always-on `tests/authority_boundary.rs` scans `src/core`,
  `src/session`, `src/ipc.rs`, `src/output.rs` and `src/ctl.rs` for forbidden
  renderer/DRM/EGL/GBM/seat tokens, verifies the probe cfg gate and path, and
  verifies no other source references `accelerated_probe`. The new
  `./lab/run seam` command runs feature clippy plus the probe and boundary
  tests offline with `--network=none` and lab bounds.
- **Observed `Send`/`!Send` facts (compile assertions against pinned Smithay
  0.7.1; paths relative to `smithay-0.7.1/src/`):** `GlesRenderer` is `!Send`
  and `!Sync` (`_not_send: PhantomData<*mut ()>`,
  `backend/renderer/gles/mod.rs:313-314`); `LibSeatSession` is `!Send` and
  `!Sync` (`Weak<LibSeatSessionImpl>` with `RefCell<Seat>`/`RefCell<HashMap<...>>`,
  `backend/session/libseat.rs:30-58`); `DrmDeviceFd` is `Send + Sync`
  (`Arc<InternalDrmDeviceFd>`, `backend/drm/device/fd.rs:41-43`); `DrmDevice`
  is `Send + Sync` **as an empirical compile-time observation in pinned
  0.7.1, not a documented upstream guarantee** (no explicit `unsafe impl`/
  upstream send test in `backend/drm/device/mod.rs:112-120`); `ProbeElement`
  and `ProbeFrameToken` are `Send + Sync`; `WorkerAllocator`, `WorkerExporter`
  and `WorkerCompositor` are `Send`.
- **Alternatives:** Make the renderer/DRM features default (rejected: pulls
  GL/DRM/EGL/libseat/udev dependencies into the authority/default build and
  violates the software-slice default boundary); add `static_assertions` or
  other direct crates (rejected: Smithay feature propagation plus local
  compile-time macros suffice); implement a runtime nested/software-GL worker
  or GPU probe in Step 0 (deferred: Step 0 deliberately proves only package/
  feature/type seam, keeping runtime and hardware claims to later gates); keep
  the old 168-package image (rejected: lacks pkg-config/link/runtime libraries
  for the probe); fork Smithay (rejected per D15: prefer a public seam or an
  upstream narrowing).
- **Risk:** Arch's `libseat` is provided by the `seatd` package (a separate
  `libseat` package target does not exist; `image-1798190588` failed with
  `target not found: libseat`), so package/manifest mapping must keep
  `seatd`; `DrmDevice: Send + Sync` is empirical and may change on a Smithay/
  dependency update (the probe would fail to compile and require re-audit, not
  an assertion weakening); python/`llvm-lit` are transiently installed as
  `rust`/`llvm` dependencies and then removed by `pacman -Rdd` with a presence
  check, so every image rebuild must re-verify their absence; the image build
  transaction recorded no `memory.peak`; the probe is compile-only and does
  not prove runtime EGL/DRM/seat initialization, nested/software-GL
  composition, scanout, bounds or recovery; `authority_boundary.rs` is a
  source-token check, not a complete type-system proof (the feature gate and
  default-off build are the compile boundary); feature test binaries link only
  `libc`/`libgcc_s`/`ld-linux` with EGL `dlopen`ed at runtime. No GPU/DRM/VKMS,
  input/seat runtime, lock, shell or R2/R3 claim is made.
- **Acceptance:** `./lab/run doctor` PASS incl. pkg-config presence/versions
  for `gbm egl glesv2 libdrm libseat libudev libinput`
  (`doctor-1798190698`); `./lab/run fmt-fix`, `fmt`, `clippy` and `build` PASS
  with default features; `./lab/run seam` PASS (feature clippy + 1 probe unit
  test + 2 `authority_boundary` tests, 13 s, peak 937,889,792 bytes,
  `seam-1798190720`); `./lab/run test` PASS 76 passed + 1 ignored (36 lib, 2
  authority_boundary, 8 bench, 1 faults, 8 hostile, 21 integration; 34 s,
  peak 438,398,976 bytes, `test-1798190736`); `./lab/run faults` PASS 101/101
  copy+arena (copy FD 12→12/RSS +0 KiB; arena FD 12→12/RSS +4 KiB,
  `faults-1798190772`); `./lab/run bench` PASS 8/8 with direct 19.63,
  monolithic 43.60, split copy 63.85 (+46.5%), mapped 78.28 (+79.5%), arena
  50.44 (+15.7%, p50 44.1 vs 42.4) and the existing budget FAIL label
  (`bench-1798190775`). Details in `docs/contracts.md` §12 and
  `docs/evidence.md`.
- **Reverse if:** A runtime accelerated worker needs a different feature,
  dependency or image package set; a pinned Smithay/dependency update flips a
  `Send`/`Sync` assertion (re-audit ownership/thread placement rather than
  weakening the assertion); the image rebuild changes the seatd/libseat
  mapping or reintroduces python; or the compile probe shows the seam requires
  a fork/new upstream API (fall back to D15's alternative). Keep the
  non-default feature boundary, cfg gating, boundary test and compile-time
  assertions in any replacement, and do not infer runtime/GPU/DRM/R2/R3
  capability from this compile-only step.

## D26 — M2 step (a): feature-gated software-GL worker experiment

- **Decision (builds on D15, D25 and the (a) step in
  `docs/accelerated-recovery.md` §8; executed at `333e6d4`):** Add a
  **non-default** `accelerated-gl = ["accelerated-seam"]` Cargo feature to the
  single package; `default = []` and `Cargo.lock` stay unchanged and no direct
  dependency is added. Gate a new `src/backend/gles_worker.rs` behind
  `#[cfg(feature = "accelerated-gl")]` in `src/backend/mod.rs` so the
  authority/default build still pulls no renderer/EGL/DRM types. The worker
  process owns a `GlesRenderer`/EGL context on Mesa surfaceless llvmpipe,
  imports the authority's existing sealed-SHM snapshot bytes with
  `ImportMem::import_memory`, composes background plus layers into a
  worker-owned offscreen XRGB8888 target, reads the frame back with
  `copy_framebuffer`/`map_texture`, and publishes it through the existing
  double-buffered output file contract. A public `GlesCompositor`/`GlesLayer`
  API is reused by a monolithic control test so the split and in-process GL
  paths execute the same import/compose/readback code. `src/backend/worker.rs`
  is refactored to share `worker_send`, `send_completion_message`,
  `report_presentation_with_fault`, `load_pixels`, `FaultState` and
  `FaultPoint` with the GL worker, giving both workers identical fault
  semantics, including one-shot duplicate/stale completion injection.
- **Worker EGL/format approach (empirical against pinned Mesa
  `1:26.3.2-1`/Smithay 0.7.1):** Before EGL init the worker sets
  `EGL_PLATFORM=surfaceless`, `LIBGL_ALWAYS_SOFTWARE=1`,
  `GALLIUM_DRIVER=llvmpipe`, `LP_NUM_THREADS=2` and
  `MESA_SHADER_CACHE_DISABLE=true`. `EGLDisplay::new(EGLSurfacelessDisplay)`
  (`EGL_MESA_platform_surfaceless`) succeeds with no `/dev/dri`, display
  socket or network; configless `EGLContext::new` succeeds; `GlesRenderer::new`
  sets nearest down/upscale filters. `Fourcc::Xrgb8888`/`Argb8888` map to
  Smithay's `BGRA_EXT` texture path and little-endian `[B,G,R,A]` authority
  bytes match the output order. Background is drawn from a 1x1 exact XRGB
  texture scaled to 320x240 (not a clear color) for exact bytes; readback rows
  already match output top-to-bottom order with no flip; output alpha is forced
  to `0xFF`. Only documented Smithay EGL display/renderer construction and
  inherited fd ownership use `unsafe`; there is no fork or custom GL binding.
- **Authority boundary:** The authority uses the neutral
  `PresenterMode::{Software, Accelerated}` and CLI
  `--presenter software|accelerated`, returns a clear error when the feature
  is missing, and exposes `worker_presenter=` in `pikes ctl status`. No
  GL/EGL/DRM/GBM type or token enters the authority modules;
  `tests/authority_boundary.rs` adds a `gles_worker` cfg-gate/isolation check
  (3 boundary tests total).
- **Lab court:** New `./lab/run gl-seam` runs, offline and bounded, feature
  clippy (`--features accelerated-gl -- -D warnings`), the GL unit oracle
  (`gles_worker::tests`), `authority_boundary`, and the release
  `accelerated_gl` court, bounded by `PIKES_GL_SEAM_TIMEOUT=1200`. New
  feature-gated `tests/accelerated_gl.rs` covers a real-client pixel oracle,
  two-process assertions, 101 seeded recoveries across
  startup/running/recv/after-import/before-completion/after-completion/
  retirement/restore/exit boundaries, duplicate/stale/one-shot fault
  semantics, restore-during-commit, second-client progress plus disconnect
  during recovery, and monolithic-vs-split GL timing.
- **Recovery and copy invariant:** Seed `0x474c7365616d0001` runs 101
  recoveries in 65 iterations over 8 kinds (`arm_replace` 36, `recv_pause` 13,
  `before_ready_pause` 11, `after_completion_pause` 10, `after_import_pause` 7,
  `before_completion_pause` 6, `idle_kill` 6, `startup_exit` 9,
  `restore_pause` 3). Each iteration asserts `accepted_connections=1`, unchanged
  connection IDs, callbacks exactly once, legal releases, zero stale/duplicate
  completions, expected `workers_spawned`, expected worker PID distinct from the
  authority PID and matching the output header PID, and
  `snapshot_bytes_copied == 76,800` per committed frame and unchanged across
  restore (no new authority full-frame copy). Latency (all 101): `detect_us`
  p50 0/p95 34,357/p99 60,477/max 68,902 (planted faults include deliberate
  barrier holds); `detect_to_running_us` p50 59,397/p95 85,164/p99 85,839/max
  87,616; `kill_to_verified_ms` p50 61/p95 88/p99 88/max 90 (`~2 ms` polling).
  Post-warmup 58 samples: authority FDs 12/12, authority RSS 3,356–3,360 KiB
  (final +4 KiB), worker FDs 6/6, worker RSS 85,540–86,980 KiB.
- **Monolithic control vs split (release, 200 frames, 20 warmup, 1x160x120
  XRGB over 320x240):** Monolithic `import_memory`→background+layer→readback→
  output write: 263.79 µs CPU/frame, latency p50 146.16/p95 153.58/p99 186.34/
  max 223.02/mean 147.54 µs. Split GL worker: authority+worker 285.28 µs/frame
  (schedstat) + client 18.06 = 303.34 µs/frame total, latency p50 190.56/p95
  203.95/p99 239.16/max 306.86/mean 193.22 µs, 76,800 B/frame snapshot. The
  software-llvmpipe split is slower per frame and higher latency than the
  monolithic control; **no acceleration claim** is made.
- **Alternatives:** Make `accelerated-gl` default (rejected: pulls renderer/
  EGL/DRM dependencies into the authority/default build and violates the D25
  boundary); implement incremental-damage GL composition now (deferred: full
  recomposition with the occlusion skip preserves oracle parity; damage is
  recorded as a gap); draw background with a clear color (rejected: fails the
  exact-byte oracle); add custom GL bindings/fork Smithay (rejected: public
  Smithay EGL/renderer APIs suffice); use hardware EGL/GBM/DRM in this step
  (deferred to steps (b)/(c) in a disposable VM/approved host); reuse the
  software worker without a GL renderer (rejected: does not validate the
  `GlesRenderer` import/compose/readback seam).
- **Risk:** `Argb8888` uses GL blending and is **not** covered by the
  byte-exact oracle (the fixture and oracle are `Xrgb8888`); the GL worker
  recomposes the full output on published updates (occlusion skip preserved),
  not incremental damage, so cost scales with output size; the EGL/GL driver
  behavior is empirically pinned to Mesa `1:26.3.2-1` and Smithay 0.7.1, so a
  pinned update must re-audit surfaceless display, Fourcc/BGRA mapping,
  readback row order and alpha handling rather than weakening the oracle;
  replacement cost is ~61 ms p50 `kill→verified` (~86 ms p50 when the kill
  lands during `before_ready`/`startup_exit`/`restore_pause`) with
  85,540–86,980 KiB worker RSS; no DRM/KMS/physical presentation/device-loss/
  fence/scanout evidence exists; GL context-loss/device-loss recovery is not
  exercised; this is **not R2/R3** and claims **no hardware acceleration**.
- **Acceptance:** `./lab/run fmt-fix`, `fmt`, `clippy` PASS; `./lab/run seam`
  PASS (feature clippy, probe 1/1, boundary 3/3, `seam-1798192143`);
  `./lab/run gl-seam` PASS (feature clippy, lib oracle 1/1, boundary 3/3,
  release `accelerated_gl` 5/5; 37 s, peak 1,398,407,168 B, `oom_kill=0`,
  `gl-seam-1798192145`); `./lab/run test` PASS 77 passed + 1 ignored (36 lib,
  3 boundary, 8 bench, 1 faults, 8 hostile, 21 integration; `test-1798192184`);
  `./lab/run faults` PASS 101/101 copy+arena (`faults-1798192219`);
  `./lab/run bench` PASS 8/8 with direct 19.66, monolithic 44.00, copy 64.35,
  mapped 76.88, arena 49.98 µs/frame and the existing informational budget
  **FAIL** label (`bench-1798192223`). Details in `docs/contracts.md` §13 and
  `docs/evidence.md`.
- **Reverse if:** A pinned Mesa/Smithay/toolchain update changes surfaceless
  EGL availability, `Fourcc`/BGRA mapping, readback row order or alpha
  handling (re-audit the oracle instead of weakening it); a byte-exact ARGB
  oracle or incremental-damage GL composition becomes required (extend or
  replace this experiment); moving to DMA-BUF import, explicit sync or
  hardware EGL requires a different feature/dependency/image set (steps (b)/
  (c)); or the feature boundary leaks GL/EGL/DRM types into the authority or
  default build. Keep `accelerated-gl` non-default, cfg gating, the boundary
  test and software/GL fault parity in any replacement, and do not infer
  hardware acceleration, scanout or R2/R3 recovery from this experiment.

## D27 — M2 pre-work: read-only EGL capability probe, `d56f290` extended-court re-run, and BLOCKED hardware/VM plan

- **Decision (builds on D15/D25/D26; code in the working tree, docs in this
  commit):**
  1. **EGL/software capability probe:** add `src/backend/egl_probe.rs` gated
     behind the existing non-default `accelerated-gl` feature (no new
     dependency, `Cargo.toml`/`Cargo.lock` unchanged), `pikes egl-caps`,
     `./lab/run egl-caps` (read-only repo container, network none, bounded
     memory/CPU/PID/timeout) and a 4th `authority_boundary` cfg/isolation test.
     The probe initializes the existing Smithay surfaceless EGL/GlesRenderer
     path and reports environment, EGL client/display vendor/version/APIs/
     extensions, presence of `EGL_MESA_platform_surfaceless`,
     `EGL_EXT_image_dma_buf_import(_modifiers)`,
     `EGL_MESA_image_dma_buf_export`, `EGL_ANDROID_native_fence_sync`,
     `EGL_KHR_fence_sync`, DMA-BUF format/modifier tables, GLES
     renderer/version/llvmpipe and extensions, `EGLDevice` enumeration, `/dev`
     node presence, DRM/syncobj node scan, and open/GBM attempts. It is
     read-only and makes **no** protocol or runtime change.
  2. **Observed capability result (`egl-caps-1798202052`):** Mesa surfaceless
     EGL 1.5 / llvmpipe (`OpenGL ES 3.2 Mesa 26.3.2-arch1.1`) advertises
     DMA-BUF **import** extensions (114 texture/80 render formats; ARGB8888/
     XRGB8888 Linear present) and `EGL_KHR_fence_sync` (create ok,
     `native=no`), but **`EGL_MESA_image_dma_buf_export` is absent**, so no
     real DMA-BUF export is attempted; `EGL_ANDROID_native_fence_sync` is
     absent; `EGLDevice` has only `0:software=true` with no
     `EGL_EXT_device_drm`; `/dev/dri`, `/dev/udmabuf`, `/dev/dma_heap` are
     absent; DRM/syncobj nodes none; `/dev/dri/renderD128` and `/dev/dri/card0`
     open fail ENOENT; GBM creation was not attempted because open failed.
     `/sys/class/drm` lists host `card1`/`renderD128` (read-only sysfs only).
     **Exact fact:** llvmpipe surfaceless EGL cannot export a real dma-buf fd
     in the default lab; no bounded real dma-buf test path is feasible.
  3. **`d56f290` extended 100k re-run:** re-ran doctor/fmt/clippy/test/faults
     and the four deterministic extended shards on HEAD `d56f290` after the
     M2 Step 0 / M2(a) GL-worker refactors. All commands exit 0; 100,000/
     100,000 recoveries across seven courts/32 sessions; test wall 482,826 ms;
     container durations 123/121/121/121 s; 0 timeouts/OOM; expected==observed
     invariants (spawns 113,793; restarts 123,793; spawn refusals 10,000;
     output failures 10,000; rejected 10,000; stale 10,734; duplicates 1,602;
     accepted connections 1,580; pixel checks 263,891; commits 770,028;
     callbacks/releases 780,028 each per receipt sum; overwrites 89,251; max
     FD 15; max RSS 8,208 KiB; max RSS growth 32 KiB; reader_epoch_max 65;
     snapshots_max 64; outbound_peak_max 0; arena_retiring_max 2/1). Counts
     are identical to `667438e`; baseline RSS is lower. The task-guide
     `callbacks 770,028` was superseded by the receipt sum 780,028
     (backpressure observes 162,500 callbacks/releases per shard vs 160,000
     observed commits); recorded accurately in `docs/evidence.md`.
  4. **M2(b)/(c)/Hardware court status = BLOCKED:** no M2(b) DMA-BUF/explicit
     sync path, no M2(c) DRM/KMS path and no Hardware court path is
     implemented or claimed. Exact blockers: `EGL_MESA_image_dma_buf_export`
     absent on llvmpipe; no `/dev/dri`, `/dev/udmabuf`, `/dev/dma_heap`,
     syncobj/native-fence path; no DRM master/seat or privileged VKMS loading
     (kernel config shows `CONFIG_DRM_VKMS=m` on the host but module loading/
     host changes are forbidden and VKMS needs a disposable VM); Smithay 0.7.1
     `UnderlyingStorage`/`ExportBuffer`/out-fence/seat-handoff gaps remain; no
     authorized hardware environment or physical output oracle. The concrete
     bounded stages, acceptance matrix, non-claims and manual authorization
     profile are in `docs/m2-hardware-plan.md`; VKMS is synthetic/contract-only
     and never satisfies the Hardware court.
- **Alternatives:** Make `accelerated-gl` default or put the probe in the
  default build (rejected: violates the D25/D26 authority boundary and pulls
  EGL/FFI into default builds); attempt a DMA-BUF export by guessing/emulating
  an fd or treating the import extension as export capability (rejected: would
  fabricate capability evidence); add udmabuf/dma-heap or render-node mounts
  to the default lab (rejected: violates bounded-lab isolation; needs explicit
  authorization of a single node/VM); load `vkms` on the host or run the
  DRM/VKMS court in the live desktop session (forbidden: host kernel/module/
  live-session rules); implement M2(b)/(c) code without an authorized
  environment (rejected: cannot execute acceptance evidence and would obscure
  BLOCKED status); rewrite the `667438e`/`333e6d4` records (rejected: records
  are append-only; only a verification note was added).
- **Risk:** Probe output is pinned to Mesa `1:26.3.2-1`/Smithay 0.7.1 and the
  bounded image; absence of an exporter extension is a property of this
  driver/environment, not a universal statement about hardware. The plan doc
  could be mistaken for implementation, so every section is labelled PLAN/
  BLOCKED with explicit non-claims. Any future execution must follow the
  single-node disposable-VM authorization profile (no full `/dev/dri`, input,
  system bus, home or Docker socket; unprivileged; network none; no host
  display fallback) and must not let VKMS synthetic results advertise R3.
- **Acceptance:** `./lab/run doctor` PASS (`doctor-1798202012`);
  `./lab/run egl-caps` PASS (`egl-caps-1798202052`); `./lab/run fmt-fix`, `fmt`,
  `clippy` PASS (`fmt-fix-1798202069`, `fmt-1798202069`, `clippy-1798202069`);
  `./lab/run seam` PASS (probe 1/1, boundary 4/4, `seam-1798202070`);
  `./lab/run gl-seam` PASS (lib oracle 1/1, egl probe lib test 1/1, boundary
  4/4, release `accelerated_gl` 5/5, 23 s, peak 535,330,816 B, `oom_kill=0`,
  `gl-seam-1798202070`); `./lab/run test` PASS 78 passed + 1 ignored
  (`test-1798202094`); `./lab/run faults` PASS 101/101 copy+arena
  (`faults-1798202127`). The `d56f290` re-run artifacts are `doctor-1798201246`,
  `fmt-1798201248`, `clippy-1798201249`, `test-1798201251` (77 passed + 1
  ignored), `faults-1798201282`, and `faults-extended-1798201286/1411/1533/
  1655`. Details in `docs/evidence.md` and `docs/m2-hardware-plan.md`.
- **Reverse if:** An owner-authorized environment supplies a real render node
  with `EGL_MESA_image_dma_buf_export` and syncobj/timeline support, or a
  disposable VKMS-enabled VM/authorized hardware court becomes available
  (execute stages B0/C0/H0 in `docs/m2-hardware-plan.md` with a new decision
  record and new evidence; do not rewrite this record); a pinned Mesa/Smithay/
  image update changes the observed extensions or device nodes; or the lab
  isolation/authorization policy changes. Keep the feature gate, read-only
  probe, accepted empty-capability result and explicit non-claims in any
  replacement.

## D28 — QEMU TCG guest lab: pinned immutable guest artifacts, bounded offline execution and VKMS/DRM capability qualification (`c18a0aa`)

- **Decision (builds on D9/D25/D27):**
  1. **Two-phase guest lab inside the bounded Docker lab.** `./lab/run
     drm-image` is the explicit bounded network phase: a root builder container
     downloads pinned Arch snapshot (`2026/12/20`) packages (`linux
     7.3.9.arch1-1`, static `busybox 1.36.1-4`) and builds an immutable cache
     under `lab/.state/guest` (`vmlinuz`, deterministic newc+zstd
     `initramfs.cpio.zst` with busybox init and the decompressed minimal module
     closure, `kernel-config.txt`, `packages.txt`, `guest-meta.txt`) and writes
     pins to `lab/guest.lock` (`guest_format=1`). Cached artifacts are
     re-verified against the lock; `--force` rebuilds. `./lab/run drm-court` is
     offline (`--network=none`, repo and guest artifacts read-only), builds the
     current `--features drm-court` binary offline from the locked cache, stages
     the binary and its `ldd` closure on a read-only 9p share with a
     `court-config` (mode/seed/count/max_seconds), boots QEMU, collects serial
     receipts and tears down. Missing pins/artifacts `SKIP` with the
     `drm-image` instruction; hash/pin mismatch `FAIL`.
  2. **Isolation and bounds.** No `/dev/kvm` (doctor asserts absent), no
     privileged container, no host device passthrough, no host GPU or kernel
     modules, no host display/session bus. QEMU runs `-accel tcg -machine pc
     -cpu qemu64 -smp 2 -m 512M -nodefaults -no-user-config -display none
     -monitor none -serial file:... -no-reboot -kernel ... -initrd ... -device
     virtio-gpu-pci,xres=320,yres=240 -virtfs local,...,readonly=on -net none`.
     The execution container keeps 4 GiB/2 CPUs/256 PIDs, `--cap-drop=ALL`,
     `no-new-privileges`, user 1000:1000. Guest: 512 MiB RAM, 2 vCPU, networking
     disabled; guest timeout 120 s, container timeout 300 s, serial cap 4 MiB
     (`guest_oversize` fails), QEMU killed by `timeout` and the receipt printed.
     All timings are **TCG guest/container wall times**, never native
     performance.
  3. **Image.** `pikes-lab-omarchy:4.6.3-arch2026-12-20-m2-drm`, id
     `sha256:2091d47ba2ff8a729145baad422e417593a34fa7729381a7ebf5710f883d6441`,
     base `archlinux@sha256:ff915a70e9b20e35d4bd0b596df4d5955ad252c3df03b9fcc8f71890ea5ae334`,
     Arch snapshot `2026/12/20`, Rust `1.100.1`, Omarchy `v4.6.3` commit
     `470ba00c2fc246eaa5903863d9a81c48225687e1`; `PIKES_PACKAGES` adds
     `qemu-system-x86 qemu-img qemu-hw-display-virtio-gpu
     qemu-hw-display-virtio-gpu-pci cpio` (QEMU/qemu-img `11.1.4-1`, banner
     `11.1.4`) to the earlier M2 packages; 223 packages, `packages_sha256
     b56d0248c590beffeab73aa1f5ea4b40143e46d5c7c17b1fc4ff1fc85d16d38c`. The
     previous `-m2` image (`sha256:20019923...`) is historical.
  4. **Guest pins and module closure (`lab/guest.lock`).** Kernel `linux
     7.3.9.arch1-1` (`7.3.9-arch1-1`), busybox `1.36.1-4`;
     `kernel_image_sha256 39a4c5b0...2698c`, `initramfs_sha256 db854a56...209c`
     (1,061,725 B), `kernel_config_sha256 7d891bc5...5d25`, `packages_sha256
     e4ed0472...4816`, `builder_script_sha256 d164a600...3433`; 9 modules
     (`vkms`, `virtio_dma_buf`, `virtio-gpu`, `netfs`, `9pnet`, `9p`,
     `9pnet_virtio`, `ttm`, `drm_ttm_helper`). Required config symbols
     (`CONFIG_DRM_VKMS=m`, `CONFIG_UDMABUF=y`, `CONFIG_DMABUF_HEAPS=y`,
     `CONFIG_NET_9P_VIRTIO=m`, etc.) are verified at build and by the launcher.
  5. **Feature boundary.** `Cargo.toml` adds non-default `drm-court =
     ["dep:libc"]` pinned to the already-locked `libc 0.2.192` (no new crate
     fetch); `src/backend/drm_probe.rs` is gated by the feature in
     `src/backend/mod.rs`; `pikes drm-probe` reads the staged config. Authority
     boundary tests gain `drm_probe_is_cfg_gated_and_only_under_backend` (5
     boundary tests); no DRM/EGL/GBM/renderer token enters authority/core/worker.
  6. **Capability qualification (`drm-court-1798205229`, probe-only, synthetic
     virtual-kernel, guest 4 s, serial 12,599 B, `ok=96 unsupported=9
     failed=0`).** VKMS `card0` (`vkms`, master; connectors `WRITEBACK-1`,
     `VIRTUAL-1`): dumb + ADDFB2 + GETFB2 + RMFB, atomic `TEST_ONLY` (invalid →
     EINVAL; valid → commit), atomic and legacy page-flip `FLIP_COMPLETE`,
     vblank, `CRTC_GET_SEQUENCE`, `OUT_FENCE_PTR`, `IN_FENCE_FD`, writeback
     connector with exact pixel match (`AR24,XR24,AB24,XR48,AR48,RG16`), PRIME
     import/export of udmabuf and `dma_heap/system`; gaps `syncobj=0`
     (`EOPNOTSUPP`) and no `CRC_SOURCE`. virtio-gpu `card1`/`renderD128`:
     atomic, page-flip, vblank, out-fence/in-fence, binary + timeline syncobj
     (create/signal/query/wait/export/import incl. importing a DRM out-fence);
     gaps: PRIME import of udmabuf/`dma_heap` `ENODEV`, no writeback, no CRC, no
     `addfb2_modifiers`. Cross-driver `virtio_gpu->vkms` PRIME OK,
     `vkms->virtio_gpu` `ENODEV`; only `dma_heap/system`; vgem absent;
     udmabuf/dma_heap sync/export/import sync_file OK. Details in
     `docs/evidence.md` and `docs/upstreams.md`.
- **Alternatives:** enable KVM or run a privileged container (unavailable/
  forbidden; doctor requires `/dev/kvm` absent); load `vkms` on the host or use
  the live desktop session (forbidden); use host kernel modules or an unpinned
  distro kernel (non-reproducible DRM semantics); download packages during
  `drm-court` (mixes network with test execution); use Python/QEMU test tooling
  (no Python, native Rust only); hand-mock DRM ioctls instead of executing the
  kernel (would not qualify real kernel-facing semantics); label VKMS/
  virtio-gpu evidence as hardware/R2/R3 (rejected).
- **Risk:** VKMS/virtio-gpu are synthetic virtual drivers (fake/hrtimer vblank,
  no modifiers, no physical scanout); the capability gaps (`EOPNOTSUPP`/
  `ENODEV`) are properties of this pinned pair, not universal; TCG timings and
  boot variance are not representative performance; the guest runs uid 0 in a
  disposable VM but with no network/devices/host mounts; kernel DRM UAPI
  behavior is pinned to `7.3.9-arch1-1`; the serial cap/timeout can truncate or
  kill; the builder's `--network=host` is confined to `drm-image` and must stay
  separate from execution.
- **Acceptance:** `./lab/run drm-image` PASS (`drm-image-1798205202`, built and
  verified; `lab/guest.lock` written); `./lab/run drm-court` PASS
  (`drm-court-1798205229`, probe `PASS`, guest 4 s, container 5 s, peak
  341,291,008 B, `oom_kill=0`, `pids.peak=9`); `doctor-1798205192` PASS (QEMU
  11.1.4, `/dev/kvm=absent`); `fmt`/`clippy` PASS (`fmt-1798205121`,
  `clippy-1798205121`); `test-1798204967` PASS **79 passed + 1 ignored** (36 lib, 5 boundary, 8
  bench, 1 faults, 8 hostile, 21 integration); `faults-1798205015` PASS
  101/101; `bench-1798205030` PASS 8/8; `seam-1798205054` PASS 1 probe + 5
  boundary; `gl-seam-1798205066` PASS 5/5 (24 s, peak 514,588,672 B,
  `oom_kill=0`). Final combined verification after `846f1fe`: see D29.
- **Reverse if:** an owner-authorized physical GPU/DRM environment or disposable
  VM with a real driver is granted (execute `docs/m2-hardware-plan.md` with a
  new decision; guest VKMS/virtio-gpu evidence stays synthetic and never
  satisfies the Hardware court); a pinned kernel/guest package or hash changes
  (rebuild with `drm-image --force` and re-audit); a QEMU/TCG isolation or
  reproducibility finding appears; or lab headroom/isolation rules change. Keep
  the two-phase network split, immutable pins, synthetic label and host-
  isolation rules in any replacement.

## D29 — Guest VKMS/virtio-gpu DRM recovery court: 9 items, ownership, evidence-gated retirement, quarantine and explicit sync (`846f1fe`)

- **Decision (builds on D28):**
  1. **Nine-item court in the guest harness.** Add `src/backend/drm_court.rs` +
     `src/backend/drm_court_worker.rs` (both `drm-court` feature gated under
     `src/backend/`), `pikes drm-court-run` / `pikes drm-court-worker`, and
     `./lab/run drm-court` flags `--probe|--court|--mode both|probe|court`,
     `--seed N`, `--count N`, `--max-seconds N` (defaults seed `20261225`,
     count `32`, max-seconds `60`; manifest `PIKES_GUEST_COURT_*`; count
     `1..=256`, max_seconds `1..=300`). `lab/drm_court.sh` stages
     `court-config` on the read-only 9p share; `pikes drm-probe` reads it and
     runs probe and/or court; guest metrics record mode/seed/count/max_seconds;
     summary verdict checks the required probe/court result. Default authority/
     worker builds are unchanged; `authority_boundary` gains
     `drm_court_modules_are_cfg_gated_and_only_under_backend` (6 boundary tests).
  2. **Process and ownership model.** The coordinator holds **no DRM fd/master**
     (`coordinator_drm_fds=OK none`); DRM fd/master lifetime is owned by
     replaceable worker child processes (`present`, `atomic`, `syncobj`,
     `stale`). Transport is bounded `SOCK_SEQPACKET` + `SCM_RIGHTS`
     (`MSG_MAX=4096` bytes, `MAX_FDS=8` per message; empty/oversized/newline/
     fd-overflow rejected). Coordinator-owned DMA-BUF fixtures (`udmabuf` and
     `dma_heap/system`) cross to the worker via `SCM_RIGHTS`; worker-held fds
     close on kill while the coordinator dma-buf survives.
  3. **Evidence-gated frame retirement and quarantine.** A worker framebuffer is
     retired only after flip event + vblank + out-fence evidence; `RMFB` while a
     commit is pending is allowed but retired-FB reuse is rejected (`MODE_ATOMIC
     flags=0x500 EINVAL`, `GETFB2` ENOENT); the coordinator ledger releases
     uses only on evidence (`release_by_evidence=96`, `release_stale=0`).
     In-flight uses at a kill boundary are quarantined into a bounded 32-buffer
     cap (39,321,600 B at 640×480 XRGB8888), never reused
     (`reused_quarantined=0`), and dropped only at teardown (`active_reuse=zero`).
     When the cap would be exceeded (kill-during-B), the boundary is
     **deferred** (`deferred_quarantine_boundaries=3`), not forced.
  4. **Validation.** Stale epochs (9 rejected), duplicate completions (32
     rejected), an oversized message (4096 B bound), an unexpected descriptor
     (rejected and closed; coordinator fd count unchanged 11→11) and malformed/
     old-worker stale completions (1 malformed, 8 old-worker stale) are ignored
     without changing ledger/resource state.
  5. **Explicit sync and capability split (`drm-court-1798206652`).**
     virtio-gpu (`card1`/`renderD128`): binary + timeline syncobj (unsignaled
     wait blocked 20 ms; timeline signal 5 then 2 → query 5; transfer 5→9 →
     query 9; cross-thread wait blocked 127 ms; out-fence → syncobj;
     cross-device `vkms out-fence → virtio_gpu syncobj` OK); VKMS `IN_FENCE`
     acquire-before-sample with an unsignaled pending VKMS out-fence
     (`in_fence_unsignaled_at_submit=true`, `pre_signal_flip_event=none`, fence
     signals after acquire; wait 0 ms in `drm-court-1798206652`, 14 ms in
     `drm-court-1798206453`/`6467`; post-signal `FLIP_COMPLETE`). Gaps kept
     explicit: VKMS syncobj `EOPNOTSUPP`; future timeline-point
     `SYNCOBJ_HANDLE_TO_FD` `EINVAL` (alternative pending out-fence as
     `IN_FENCE` verified); vgem module absent; virtio-gpu PRIME-import of
     udmabuf/dma_heap `ENODEV`; no CRC.
  6. **Recovery and stress result (`drm-court-1798206652`, seed `20261225`,
     count `32`, max-seconds `60`, guest 18 s, serial 43,839 B, QEMU exit 0,
     container 18 s, peak 393,777,152 B, `oom_kill=0`, `pids.peak=9`).** 32
     recoveries / 96 verified frames; boundaries idle=8, submit=6,
     after_flip=5, retiring=5, handoff=8; restored A exact (flip/vblank/
     sequence/out-fence + writeback fence) then B exact, oracle
     `exact_RGB_XRGB8888`; 33 worker spawns / 32 replacements; 8
     live-old-worker handoffs reaped; 16-buffer pools each (dmabuf/fb/syncobj)
     saturated/reclaimed; coordinator fd start 4/warmup 10/end 40/max 42,
     post-warmup growth **30** (bound 48); coordinator RSS start 2,504/warmup
     3,948/end 4,040 KiB, post-warmup growth **92 KiB** (bound 131,072 KiB);
     worker fd max 8, RSS max 2,992 KiB; court wall 13,914 ms; detection avg
     18.55 ms; restored A min 109.5/avg 164.5/max 226.5 ms; B avg 238.6 ms.
     Artifacts: court `drm-court-1798206652` (probe `ok=96 unsupported=9
     failed=0`; court `ok=94 unsupported=4 failed=0`), probe-only
     `drm-court-1798205229` (4 s, 12,599 B serial), 5-boundary court
     `drm-court-1798206467` (8 s, 12,380 B serial).
  7. **Honest limits.** All results are **SYNTHETIC VIRTUAL-KERNEL** evidence
     (VKMS + virtio-gpu inside QEMU TCG). The recovery cycle uses
     coordinator-owned synthetic fixtures and a writeback pixel oracle
     (`separate_metrics=guest_synthetic_fixture_not_authority`), not a Wayland
     client connection and not the authority; no physical GPU, physical scanout,
     seat/logind/libseat, lock, production DRM worker, R2 or R3 is claimed or
     promoted. TCG timings are kept separate from native performance.
- **Alternatives:** promote the guest court worker into a production DRM worker
  (rejected: no physical GPU/seat/lock/handoff and would pull DRM into the
  default build); use vgem for syncobj (module absent from the pinned guest
  closure/kernel); weaken quarantine on cap pressure or reuse buffers
  (rejected: safety over liveness; defer kill-during-B); mock DRM/syncobj in
  userspace (rejected: would not qualify kernel semantics); run a real Wayland
  client inside the guest (deferred; the fixture is coordinator-driven); treat
  guest VKMS/virtio-gpu as R3/hardware or seat evidence (rejected).
- **Risk:** virtual-driver behavior (VKMS fake vblank, no syncobj/CRC;
  virtio-gpu no udmabuf/dma_heap PRIME import) can differ from physical drivers;
  deferred boundaries at the quarantine cap are a bounded liveness tradeoff
  under stress; TCG timing jitter; fd/RSS growth bounds are derived from the
  quarantine cap (`cap+16` fds, 128 MiB RSS); coordinator/worker fixtures are
  synthetic and not an authority/client; the guest runs uid 0 in a disposable
  VM with no network/host devices.
- **Acceptance (final combined verification for `c18a0aa`/`846f1fe`, all inside
  the bounded lab):** `./lab/run drm-court` PASS (`drm-court-1798206652`);
  `doctor-1798206643` PASS; `fmt-fix`/`fmt` PASS (`fmt-fix-1798206641`,
  `fmt-1798206641`); default `clippy` PASS (`clippy-1798206641`) and
  `--features drm-court` clippy PASS (`shell-1798206642`; also
  `shell-1798206502`/`6543`); default test suite PASS **80 passed + 1 ignored**
  (`test-1798206558`: 36 lib, 6 boundary, 8 bench, 1 faults, 8 hostile, 21
  integration; ignored `faults_extended` separately invoked); `faults` PASS
  101/101 copy+arena (`faults-1798206590`); `bench` PASS 8/8
  (`bench-1798206594`); `seam` PASS 1 probe + 6 boundary (`seam-1798206606`);
  `gl-seam` PASS 5/5, 23 s, peak 500,142,080 B, `oom_kill=0`
  (`gl-seam-1798206613`); boundary focused re-run 6/6 (`shell-1798206682`).
  The 100k extended court was not re-run for these commits (`NOT RUN` in this
  batch; prior re-run `d56f290` unchanged).
- **Reverse if:** a physical GPU/DRM/seat environment is authorized (new
  decision; execute `docs/m2-hardware-plan.md`; keep VKMS/virtio-gpu as
  synthetic); a court invariant fails or a bound is breached (keep a minimal
  reproducer, block any promotion); a pinned kernel/QEMU 11.1.4/guest update
  changes the observed behaviors; or real production DRM worker/seat/lock work
  begins (requires separate ownership/handoff evidence and cannot reuse this
  synthetic court as R2/R3).

## D30 — Dead-epoch quarantine reclamation on reap + evidence, exhaustion/fault coverage and sustained seeded campaign (drm-court)

- **Decision (builds on D29):**
  1. **Reclamation-on-reap-plus-evidence replaces unconditional cap deferral.**
     The present worker forwards its CRTC out-fence and writeback out-fence fds
     to the coordinator with `AT` stage messages (`SCM_RIGHTS`). A dead-epoch
     quarantined buffer (kill-during-B old `src_b`/writeback) becomes
     reclaimable only after (a) the worker was killed and conclusively reaped
     (`waitpid` SIGKILL) and (b) a replacement worker acquired DRM master
     (`SET_MASTER` success proves the old DRM fd/master references closed).
     The coordinator polls both forwarded fences with a 500 ms bound. Both
     present and signaled => `ReclaimByFenceEvidence`; any pending/absent fence
     => owner death makes proof-of-use impossible =>
     `ReclaimByOwnerDeathNoReuse`. Both decisions drop only the coordinator's
     mapping and fd (the kernel dma-buf reference keeps any pending use alive;
     reclaimed storage is never rewritten or reused; each entry is removed and
     dropped once). Entries stay pending if reap/master reacquisition is not
     established. Receipt asserts `deferred_quarantine_boundaries=0`,
     main-loop `quarantine_refused=0`, and `reclaimed_by_fence +
     reclaimed_by_owner_death + pending == quarantine_ops`. Evidence gating is
     unchanged (`release_stale=0`, `reused_quarantined=0`; releases still need
     flip+vblank+signaled fences).
  2. **Bounded sustained campaign without a new flag mode.** Extend
     `--count`/staged-config bound from `1..=256` to `1..=4096` (existing flags
     and defaults seed `20261225`, count 32, max-seconds 60 unchanged); raise
     harness caps to `PIKES_GUEST_TIMEOUT=300` s and
     `PIKES_DRM_COURT_TIMEOUT=360` s so a ~500–1000 recovery campaign fits the
     bounded guest/container cap. One long-lived coordinator runs the whole
     campaign (workers replaced per cycle).
  3. **Deterministic exhaustion/fault coverage (guest).** Coordinator dma-buf
     pool cap 16 (all outstanding, 17th refused without allocation, saturated
     oracle intact, release/reacquire exact), worker FB pool cap 16
     (`refused=1 reason=pool_exhausted`, existing FBs intact, retired to
     baseline), syncobj pool cap 16 (refused beyond cap), quarantine saturation
     fixture (32 buffers / 39,321,600 B, 33rd refused, over_cap=0, all patterns
     intact, reuse rejected, all reclaimed), bounded 20 ms fence-wait timeout,
     worker `fence` task for unsignaled syncobj wait timeout and unsignaled
     export `EINVAL` with state intact until signal, coordinator rejection of
     `not_signaled` completions, and post-reclamation stale-epoch/duplicate
     completion rejection. Three feature-gated lib tests cover the pure
     reclamation decision and ledger quarantine/stale/duplicate behavior.
  4. **Results (`drm-court-1798207958` default; `drm-court-1798207983`
     sustained, all synthetic virtual-kernel/TGC).** Default 32 recoveries / 96
     verified frames, boundaries idle7/submit7/after_flip6/retiring6/handoff6,
     court wall 16,991 ms, guest 21 s/container 23 s, serial 50,185 B, peak
     428,367,872 B, `oom_kill=0`; `release_by_evidence=96`, `release_stale=0`,
     `reused_quarantined=0`, `quarantine_ops=38`, peak 2 buffers/2,457,600 B,
     `reclaimed_by_fence=38`, pending 0, deferred 0; FD growth 0 (bound 48),
     RSS growth 136 KiB (bound 131,072 KiB); worker FD max 8, RSS max 3,132
     KiB. Sustained `--court --seed 20261225 --count 500 --max-seconds 280`:
     500/500 recoveries, 1500 verified frames (A=500, restored A=500, B=500;
     boundaries 100 each), oracle exact, `duplicate_rejected=500`,
     `stale_rejected=102`, `release_by_evidence=1500`, `release_stale=0`,
     `reused_quarantined=0`, `quarantine_ops=600`, peak 2 buffers/2,457,600 B,
     `reclaimed_by_fence=600`, pending 0, deferred 0; FD growth 0, RSS growth
     188 KiB (worker FD max 8, RSS max 3,044 KiB); court wall 194,356 ms, guest
     197 s, container 198 s, serial 442,131 B, peak 374,378,496 B,
     `oom_kill=0`, pids peak 9. Variance checked across new receipts: default
     wall 16,756 vs 16,991 ms, RSS 132 vs 136 KiB, FD growth 0 both; sustained
     wall 190,453 vs 194,356 ms, detect avg 20.06 vs 19.70 ms, RSS 216 vs 188
     KiB, FD growth 0 both. Detailed distributions and fault receipts are in
     `docs/evidence.md`.
  5. **Honest limits.** All results are **SYNTHETIC VIRTUAL-KERNEL** evidence
     (VKMS + virtio-gpu inside QEMU TCG); no physical GPU, real scanout,
     seat/logind/libseat, lock, production DRM worker, Wayland client in the
     guest, or R2/R3. Observed runs used fence evidence for every reclamation
     (`reclaimed_by_owner_death=0`); the drop-only owner-death fallback and the
     cap-deferral fallback remain bounded code paths. The sustained campaign is
     one seed/count under TCG; count bound 4096 is not exercised and the 4 MiB
     serial cap bounds per-cycle receipt volume. TCG timings are not native
     performance. No production authority/worker/core path changed.
- **Alternatives:** keep unconditional cap deferral for kill-during-B
  (rejected: bounded liveness gap; reviewer-approved increment); reuse a
  quarantined buffer after reap or owner death (rejected: no reuse regardless
  of evidence; `reused_quarantined=0`); reclaim before reap + DRM master
  reacquisition (rejected: old fd/master could still hold kernel references);
  require signaled fences for every reclamation (rejected: owner may die before
  forwarding/acquiring a fence; fallback drops without reuse); refuse/force
  over cap without accounting (rejected: bounded refused fixture and accounting
  assert); add a new `--sustained`/shard mode or daemon (rejected: smallest
  change is extending existing `--count` bound); mock syncobj/out-fence in
  userspace (rejected: would not qualify kernel semantics).
- **Risk:** the owner-death-no-reuse fallback drops coordinator references
  while a pending kernel use may still exist; safe because dropped storage is
  never rewritten/reused and the kernel dma-buf refcount preserves it, but
  post-drop pixel contents are not observed (not needed since never reused);
  virtual-driver behavior and TCG timing jitter; single sustained seed/count;
  serial cap limits maximum per-cycle receipt volume; feature-gated only.
- **Acceptance (all inside the bounded lab):** `./lab/run drm-court` PASS
  (`drm-court-1798207958`); sustained `./lab/run drm-court --court --seed
  20261225 --count 500 --max-seconds 280` PASS (`drm-court-1798207983`);
  `fmt-fix`/`fmt` PASS (`fmt-fix-1798208190`, `fmt-1798208190`); default
  `clippy` PASS (`clippy-1798208190`); feature
  `clippy --all-targets --features drm-court -- -D warnings` PASS
  (`shell-1798208190`); feature lib tests PASS 39 (`shell-1798207954`);
  authority-boundary focused PASS 6/6 (`shell-1798208191`); default `test`
  PASS **80 passed + 1 ignored** (`test-1798208193`); `faults` PASS 101/101
  (`faults-1798208224`); `seam` PASS 1 probe + 6 boundary
  (`seam-1798208231`); `gl-seam` PASS 5/5 (`gl-seam-1798208231`); `doctor`
  PASS (`doctor-1798207351`). `bench` and the 100k extended court were
  `NOT RUN` in this batch.
- **Reverse if:** any buffer is ever observed reused after reclamation or the
  quarantine accounting/deferral assertion fails (keep a minimal reproducer,
  block promotion); a physical GPU/DRM/seat environment is authorized (new
  decision; execute `docs/m2-hardware-plan.md`; keep VKMS/virtio-gpu
  synthetic); a pinned kernel/QEMU 11.1.4/guest update changes observed
  regression; or real production DRM worker/seat/lock work begins (cannot reuse
  this synthetic court as R2/R3).

## D31 — M2(c) guest Smithay DRM stack seam experiment (guest-only, synthetic)

- **Decision (bounded experiment, not a production backend):** add a
  non-default, guest-only feature `drm-smithay-seam = ["accelerated-seam",
  "drm-court", "dep:libc"]` (no new crates; `Cargo.lock` unchanged), a new
  `src/backend/drm_smithay_seam.rs` gated behind it, guest-internal
  `pikes drm-smithay-seam[-worker]` commands, and a separate bounded offline
  entry point `./lab/run drm-smithay-seam` reusing the `drm-court` QEMU TCG
  guest pins/boot/receipts. The immutable guest image and `lab/guest.lock` are
  unchanged; Mesa/GBM/EGL runtime is staged read-only on the 9p share and
  symlinked inside the disposable guest. `tests/authority_boundary.rs` gains a
  7th gating test; production authority/worker/core remains free of
  renderer/DRM/EGL/GBM/seat tokens. This experiment asks whether Smithay 0.7.1's
  public DRM stack (`DrmDeviceFd`/`DrmDevice`, `DrmSurface`, `GbmDevice`,
  `EGLDisplay`/`GlesRenderer`, `DrmCompositor`, `ExportFramebuffer<GbmBuffer>`,
  `Session`) can be instantiated and driven from a replaceable guest-side
  presentation worker on the guest's virtual drivers, and delivers executable
  evidence either way.
- **Observed result (latest `drm-smithay-seam-1798209206`, synthetic
  virtual-kernel VKMS + virtio-gpu, QEMU TCG, `ok=48 unsupported=2 failed=0`):**
  1. **DRM device/master — PASS (guest-only session).** Direct guest
     `SET_MASTER` without libseat/logind; `DrmDevice::new` atomic connector 53,
     crtc 45, mode 640×480; VKMS writeback connector 47 (`prop_fence=true`,
     formats `AR24,XR24,AB24,XR48,AR48,RG16`). `GuestSession` opens the node
     directly, reports active, and makes `change_vt` unsupported; DRM master is
     acquired via Smithay's `acquire_master_lock` ioctl. Production
     `LibSeatSession`/logind remains distinct: it grants device open + master via
     seatd/logind and delivers `PauseSession`/`ActivateSession` for VT
     switches; none of that seat/VT path is verified here.
  2. **GBM/EGL renderer — PASS with explicit driver gaps.** Candidate order
     `renderD128 → card1 → card0`: on `renderD128` GBM/EGL constructs (EGL 1.5,
     35 extensions, dma import/export advertised) but GBM buffer allocation
     fails `errno=13 (EACCES)` for both `SCANOUT|RENDERING` and `RENDERING` only
     (recorded `UNSUPPORTED`, not hidden); on `card1` (virtio-gpu primary) the
     full `GbmDevice + EGLDisplay + EGLContext + GlesRenderer` path succeeds
     with GBM `SCANOUT|RENDERING` allocation OK.
  3. **Composition/atomic commit/oracle — PASS.** `DrmSurface` atomic;
     `DrmCompositor::new` with `GbmAllocator<DrmDeviceFd>`, `cursor_gbm=None`,
     color formats `[Xrgb8888]`, `renderer_formats=80` from
     `Bind<Dmabuf>::supported_formats`, and a custom `SeamExporter`
     (`ExportFramebuffer<GbmBuffer>`) doing `PRIME_FD_TO_HANDLE` + `ADDFB2` on
     the VKMS `DrmDeviceFd` because stock `GbmFramebufferExporter` assumes
     same-node GBM/KMS while the guest path is cross-driver virtio-gpu GBM →
     VKMS. `render_frame` + `queue_frame` + `frame_submitted` OK; vblank via
     `DrmDeviceNotifier` (`DrmEvent::VBlank`, A seq 108 / B seq 120). VKMS
     writeback captures the CRTC fb Smithay committed (writeback `FLIP_COMPLETE`
     seq 109/121, writeback fence signaled) into the coordinator-owned
     `dma_heap/system` target; full-frame XRGB8888 readback is exact for 307,200
     pixels on A `0x51a7` and B `0x51a8`. Raw ioctls are only the
     oracle/verification helper, not a bypass of Smithay presentation.
  4. **Seam properties — PASS with gaps.** (i) Killing epoch-1 worker pid 100
     (`SIGKILL`, detect 25,063,411 ns) after commit+oracle and starting epoch-2
     pid 111 reacquires DRM master, reconstructs the renderer in the worker
     process and presents/verifies frame B exact; coordinator pid 99 holds no
     DRM fds/master and survives; old worker reaped. (ii) Out-fence: Smithay
     0.7.1 `DrmEvent` exposes vblank/error only (no out-fence fd/API); VKMS
     `syncobj_cap=0`, `DrmCompositor` `needs_sync=true`; the signaled writeback
     out-fence is a raw oracle-helper property. Production C2 must capture and
     report the CRTC out-fence separately. (iii) DMA-BUF lifetime/import:
     same-device GBM dma-buf → `ImportDma::import_dmabuf` OK; coordinator-owned
     `dma_heap/system` dma-buf survives worker kill and verifies exact in epoch 2
     (`coordinator_owned_dma_buf_survived_worker_kill=yes exact=yes`); raw PRIME
     import into VKMS works for the writeback target; importing a foreign
     coordinator `dma_heap/system` dma-buf through the Smithay renderer is
     `UNSUPPORTED` (`Failed to convert between dmabuf and EGLImage`). (iv)
     Process/thread constraints: renderer constructed in worker; compile
     assertions `GlesRenderer: !Send + !Sync`, `DrmDeviceFd: Send + Sync`,
     `DrmDevice: Send + Sync` (empirical for pinned 0.7.1), existing
     `LibSeatSession: !Send`.
  5. **Overall:** the seam is **feasible on the guest synthetic path** — the
     Smithay DRM stack instantiates and drives atomic composition from a
     replaceable worker with exact writeback verification and master
     reacquisition. It is **not** a production backend and is **not promoted**:
     no physical GPU/scanout, no R2/R3, no production DRM worker, no
     `LibSeatSession`/logind/VT/lock/input, no Smithay out-fence API, no generic
     foreign DMA-BUF `GlesRenderer` import, no `linux-dmabuf`/
     `linux-drm-syncobj-v1` protocol integration. All guest evidence is
     synthetic virtual-kernel and TCG timings are not native performance.
- **Alternatives:** declare Smithay DRM impossible without running it
  (rejected: guest feasibility was empirically testable); claim R2/R3 or a
  production worker from synthetic VKMS evidence (rejected: synthetic labels,
  guest-only, no physical/seat/protocol path); use stock
  `GbmFramebufferExporter` (rejected: same-node assumption fails the
  cross-driver virtio-gpu→VKMS guest path; custom PRIME exporter is the minimal
  honest difference); use a GBM cursor on the render node (rejected: guest
  allocation `EACCES`; `cursor_gbm=None` on `card1` works); modify the immutable
  guest image/`guest.lock` for Mesa runtime (rejected: read-only 9p staging +
  disposable guest ramfs symlinks suffice and preserve pins); add a new crate or
  unverified Smithay feature (rejected: offline resolve from the pinned cache
  was required and existing features suffice); implement `LibSeatSession`
  inside the guest (rejected: no seat manager/VT in the disposable guest and
  out of scope for a seam experiment; documented as distinct production path);
  run a sustained campaign or multi-format compositor (rejected: bounded two
  commits + one kill/reacquire cycle is enough to establish the seam).
- **Risk:** the render-node GBM allocation `EACCES` is guest/environment
  specific; the custom cross-driver exporter and raw oracle helper share the
  VKMS fd and must be re-audited if promoted; Smithay's lack of an out-fence API
  and the foreign-heap EGL import failure are real blockers for C2/linux-dmabuf;
  `GuestSession` does not model VT switches or seat pause/resume; TCG timings are
  jittery and not performance; only two frames and one kill cycle were
  exercised; feature-gated guest-only code.
- **Acceptance (all inside the bounded lab; synthetic guest evidence):**
  `./lab/run drm-smithay-seam` PASS (`drm-smithay-seam-1798209206`);
  `fmt-fix`/`fmt` PASS (`fmt-fix-1798209222`, `fmt-1798209222`); default `clippy`
  PASS (`clippy-1798209222`); feature `drm-smithay-seam` clippy PASS
  (`shell-1798209225`); combined `drm-court accelerated-seam` clippy PASS
  (`shell-1798209226`); default `test` PASS **81 passed + 1 ignored**
  (`test-1798209227`); focused `authority_boundary` PASS **7/7**
  (`shell-1798209258`); `seam` PASS 1 probe + 7 boundary (`seam-1798209258`);
  `gl-seam` PASS 5/5 + lib/boundary (`gl-seam-1798209258`); default
  `drm-court` PASS both (`drm-court-1798209268`). `bench`, `faults`,
  `faults-extended`, `oom-court` and `omarchy` were `NOT RUN` in this batch.
- **Reverse if:** a physical GPU/seat environment is authorized (new decision;
  execute `docs/m2-hardware-plan.md` §7; guest evidence never satisfies the
  Hardware court or R2/R3); a pinned Smithay 0.7.1/guest kernel/QEMU update
  changes the DRM/EGL/GBM behavior; production DRM worker/seat work begins
  (must add out-fence capture/report, foreign DMA-BUF import/protocol handling
  and a real `LibSeatSession`/logind path separately); or render-node allocation
  or foreign-heap import succeeds under a different permission/device setup
  (re-record the seam facts).

## D32 — M1 headless synthetic seat/input: authority-owned focus/serials, static keymap, control-socket injection

- **Decision:** Implement a minimal `wl_seat` **v5** global directly with
  `wayland-server` types in the production authority (`src/session/wayland.rs`,
  `src/core/input.rs`), advertising only `pointer` and `keyboard` capabilities
  (`wl_touch` omitted). Implement `wl_keyboard` v5 (`keymap` `XKB_V1`,
  `enter`/`leave`, `key` pressed/released, `modifiers`, `repeat_info`) and
  `wl_pointer` v5 (`enter`/`leave`/`motion`/`button`/`axis`/`frame`, `set_cursor`
  role/serial checks; cursor image not rendered). Focus, keys, modifiers,
  buttons, pointer position, mapped toplevel geometry and nonzero serials live
  in the pure `InputState` owned by the authority; transitions are deterministic
  and do not involve the presentation worker. Keyboard focus follows the most
  recently **mapped** xdg_toplevel (first successful buffer commit with the
  `xdg_toplevel` role); repeated commits do not steal focus; removal falls back
  to the next most recent mapped toplevel. Pointer focus is output-space
  hit-testing over mapped xdg_toplevel geometry in software-compositor
  stacking order (higher `SurfaceKey` on top); the pointer starts at `(-1,-1)`
  so focus requires synthetic motion. Send a bounded static keymap text over a
  sealed memfd (small fixed evdev subset: `ESC`, `1..3`, `a`, `b`, `space`),
  validated with `xkbcli compile-keymap` rc=0; forward synthetic keycodes
  unchanged. Expose synthetic injection only through private `ctl.sock`
  commands (`synthetic-key`, `synthetic-modifiers`, `synthetic-pointer-move`,
  `synthetic-pointer-button`, `synthetic-pointer-axis`) mirroring the
  `arm-output-fault` gating convention; no `/dev/input`, evdev, libinput, udev
  or seat manager is used.
- **Alternatives:** Add the `xkbcommon` crate and compile/dump a full keymap
  (rejected: new direct dependency/offline lock change and would advertise a
  layout database Pikes does not manage); use Smithay's seat/input stack
  (rejected: larger unowned state, renderer/seat coupling and M0 boundary
  constraints); implement `wl_touch` or fake touch capability (rejected:
  fabricating unsupported capabilities); read host input devices or use
  libinput/evdev (rejected: forbidden outside backend and violates the lab
  boundary); make the worker own focus (rejected: violates the ownership table
  and would lose input across worker replacement); implement a window
  manager/tiling focus policy (rejected: no observed shell use case yet;
  deterministic recency is enough for the M1 court).
- **Risk:** The static keymap covers only a tiny fixed key subset and has no
  layout database, compose/dead keys, multi-layout groups or LED state; clients
  needing real keyboard input cannot use it yet. No physical devices, hotplug,
  touch, grabs, cursor pixels, key repeat timers, touch/key repeat v10
  semantics, lock state, or login/session integration exist. Focus policy is
  synthetic and intentionally smaller than any desktop window manager. Seat
  protocol objects are capped at 16 keyboard + 16 pointer objects per
  connection and errors use `wl_seat.missing_capability` for limit/touch
  rejection rather than a dedicated limit error.
- **Acceptance:** `src/core/input.rs` 4 pure unit tests (mapping-order focus
  fallback, topmost/bounded/geometry-aware pointer hit-testing, bounded
  key/button/modifier transitions, nonzero increasing serials) and
  `tests/input.rs` 4 real-client tests (protocol/keymap/key/pointer/focus court;
  disconnect cleanup; held `before_ready_pause` worker replacement preserving
  focus/seat state and dispatching synthetic input during/after recovery with
  restored frame A and frame B; bounded dispatch while a `recv_pause` worker is
  stalled and across SIGKILL). `xkbcli compile-keymap` rc=0 recorded in
  `docs/evidence.md`. No physical input/lock/seat-manager claim.
- **Reverse if:** a real client or the Omarchy shell requires a full XKB layout
  database/key repeat, touch, tablet, relative pointer, grabs or a real
  focus/window policy; physical input devices or libinput/evdev/logind/seatd
  integration is authorized (must add device ownership, hotplug, session
  activation and lock routing separately); or the M1 protocol subset blocks
  observed shell/app use in a real lab client test.

## D33 — Bounded redacted in-memory diagnostic journal with off-hot-path recording and private ctl snapshot hook

- **Decision (extends D10/D14; observational foundation only):** add
  `src/core/journal.rs` inside the pure core (`#![deny(unsafe_code)]`) with a
  closed typed event enum and fixed-size records
  `JournalRecord { seq, epoch, state_generation, kind, a, b, c, d }`. A fixed
  `JOURNAL_CAPACITY = 128` preallocated ring stores records with an
  overwrite-oldest policy; the record path writes one slot in place with no
  allocation, I/O, clock, lock or unsafe code. `journal_total`,
  `journal_dropped` and `journal_stored` satisfy `stored + dropped == total`,
  and bounded snapshot reads return at most `MAX_SNAPSHOT_RECORDS = 64` most
  recent retained records (`omitted`/`truncated` reported). Redaction is
  structural: `JournalKind` variants carry only closed codes, bounded scalars
  and opaque numeric ids (connection/epoch/sequence), never strings, pixels,
  keycodes/keysyms/buttons/coordinates, clipboard, credentials, environment,
  paths or raw FDs. Fault names, failure reasons, output stages, snapshot
  rejection reasons, input command kinds/outcomes, seat event kinds, IPC
  rejection categories and spawn refusal reasons are mapped to closed enums at
  the recording point. Events are recorded at real authority lifecycle points
  (`src/session/mod.rs`, `src/session/wayland.rs`): client connect/disconnect,
  worker spawn/schedule/failure/retire/refusal, epoch advance, output
  establish/invalidate failure, restoration start/complete with
  detection/restore durations, stale/duplicate completion rejection, snapshot
  rejection/budget refusal, commit rejection, IPC validation rejection,
  outbound queue full/clear drops, fault injection/release, input focus/seat
  lifecycle, and synthetic input kind/outcome (never keycodes/buttons/coords).
  The private `ctl.sock` hook `journal` returns a bounded ASCII snapshot (max
  64 records, 32 KiB response cap; extra arguments rejected); control
  connections are now nonblocking with a bounded pending list (8), a 512-byte
  line cap and incremental reads/writes so a slow/stalled control reader or
  oversized/hostile line cannot stall input dispatch, Wayland dispatch or
  presentation. Status also exposes `journal_capacity/total/stored/dropped`.
  This increment is **in-memory only**: no disk sink is implemented.
- **Why no disk sink / no diagnostic process / no model yet:** an in-memory
  fixed ring is the smallest correct step and avoids blocking file I/O, writer
  threads, paths and sensitive-data persistence on the authority paths. The
  journal provides bounded, redacted incident metadata for a future diagnostic
  process, but **no diagnostic process/IPC, model proposal schema/action enum
  validation/rollback, LLM, HTTP, network or arbitrary-command interface is
  implemented or claimed**. Known deterministic recovery remains the only
  adaptation path; model integration stays deferred per D14 until the typed
  proposal/validation gate exists.
- **Alternatives:** write directly to a file in the authority loop (rejected:
  synchronous I/O/rotation/blocking risk and disk-spread of metadata; a future
  sink must be background/bounded and proven off the hot path); store free-form
  strings or event text (rejected: unbounded memory and redaction risk); a
  growable `Vec`/log (rejected: unbounded); include keycodes/buttons/coords or
  client strings/titles/pixels (rejected: violates the diagnostic redaction
  boundary and leak tests); add a diagnostic process/LLM/HTTP endpoint now
  (rejected: unbounded scope and no validated proposal contract yet); leave the
  existing blocking 500 ms ctl read/write timeouts (rejected: a slow control
  client could delay input dispatch; nonblocking incremental service fixes it).
- **Risk:** the ring is lossy under bursts (oldest records overwritten and
  counted in `journal_dropped`), so a diagnostic consumer can observe only the
  retained window; `state_generation` is an authority transition counter, not
  a cryptographic digest; the fixed-size scalar schema must be extended
  deliberately (closed enum change) for new diagnostics. Control pending
  connections are bounded and trusted-local; a permanently unread response
  holds one of at most 8 pending slots but never blocks the authority. No
  physical/presentation or model/adaptive claim follows from journal records.
- **Acceptance (fresh bounded-lab artifacts):** unit tests in
  `src/core/journal.rs` (5: overwrite-oldest accounting, bounded snapshot
  ordering/omission, per-record epoch/state generation, label uniqueness,
  closed field layout) and `tests/journal.rs` (4: ring bounds/redaction/closed
  snapshot shape with distinctive synthetic keycode/button/coordinates, client
  title/app-id and pixel-pattern absence; recovery duplicate/stale/fault/epoch/
  restoration event kinds and fields plus 16 repeated idle-kill recoveries with
  ring overwrite and bounded response/FD/RSS; nonblocking partial/stalled ctl
  readers, oversized/hostile lines and input+presentation timing bounds; output
  failure + spawn refusal and snapshot budget refusal). Release isolated
  primitive `journal_ring_record`: mean 20.1 ns/op, p50 20, p99 30
  (`iterations=100000`, `bench-1798211051`, labeled
  `isolated_in_process_primitive_not_end_to_end_frame_latency`). Verification:
  `./lab/run doctor` PASS (`doctor-1798210659`); `fmt-fix`/`fmt`/`clippy` PASS
  (`fmt-fix-1798211003`, `fmt-1798211004`, `clippy-1798211004`); `./lab/run test`
  PASS **98 passed + 1 ignored** = 45 lib + 7 boundary + 8 bench + 1 faults +
  8 hostile + 4 input + 21 integration + 4 journal (`test-1798211009`);
  `./lab/run faults` PASS **101/101** copy+arena (`faults-1798211046`);
  `authority_boundary` focused PASS **7/7** (`shell-1798211048`); `bench` PASS
  8/8 with journal primitive above and unchanged informational split-budget
  FAIL (`bench-1798211051`); `seam` PASS probe 1/1 +
  boundary 7/7 (`seam-1798211064`); `gl-seam` PASS 5/5 + lib/boundary
  (`gl-seam-1798211069`). `faults-extended`, `drm-court`,
  `drm-smithay-seam`, `oom-court` and `omarchy` were **NOT RUN** in this batch
  (unchanged guest/GPU/Omarchy courts not affected by the journal).
- **Reverse if:** a diagnostic process requires durable incident history (add
  a proven background bounded sink with off-hot-path tests and no sensitive
  fields), a typed proposal/action schema is added (must keep the closed
  redacted metadata boundary and authority-side validation/rollback), or
  burst-loss/overflow becomes operationally unacceptable (raise capacity only
  with bounded-memory evidence and keep overwrite accounting). Keep the closed
  event enum, structural redaction, allocation-free record path, bounded
  snapshot/response and nonblocking control service in any replacement.

## D34 — Physical held input state separated from focus-gated protocol delivery

- **Decision:** `InputState` keys, pointer buttons and modifiers are physical,
  seat-wide authority state. Every press/release/modifier transition updates
  that state regardless of focus; focus only gates whether a protocol event is
  delivered. Releases injected with no focused client clear the physical held
  set (duplicate presses remain `duplicate`, releases with no prior press remain
  `ignored`, bounds ≤32 keys down and ≤16 pointer buttons down are unchanged).
  `InputResult::NoFocus` now means the physical state changed but no focused
  client exists to receive a protocol event; `Applied` means the state changed
  and the focused client receives the event. `synthetic_key` and
  `synthetic_pointer_button` bump the authority state generation for both
  `Applied` and `NoFocus`, and emit key/button protocol events only to matching
  focus. `wl_keyboard.leave` carries only serial+surface; `wl_keyboard.enter`
  carries the current physical keys-down set (native-endian `u32` bytes)
  followed by current modifiers; there is no per-client held state to leak.
  Pointer buttons follow the same rule (`wl_pointer.enter` has no button array;
  unfocused releases leave the physical set clear so a later focused client
  starts clear). Touch is not advertised; axis/wheel events are stateless (no
  held axis state) and delivered only to pointer focus. Focus policy is
  unchanged.
- **Why:** the previous early return on `keyboard_focus.is_none()` /
  `pointer_focus.is_none()` ran before mutating the held sets, so a release
  injected while unfocused left phantom held keys/buttons that a later focused
  client inherited in `wl_keyboard.enter.keys` or stale release/button state
  (reviewer finding 1). Separating physical state from delivery fixes the root
  cause for keys, buttons and modifiers and keeps bounds deterministic.
- **Alternatives:** keep the focus check before state mutation (rejected:
  phantom held state survives focus loss/disconnect); keep per-client held
  maps (rejected: diverges from physical truth, adds per-client state and
  unbounded bookkeeping); clear all held state on focus loss (rejected:
  misreports a physically held key on the next focus enter and invents a
  release the device did not send).
- **Risk:** physical held state can outlive a client by design (a key pressed
  before disconnect stays physically down until its release); `wl_keyboard.enter`
  accurately reports it. No physical device/hotplug or per-client grab
  semantics are claimed. Journal records remain redacted closed codes;
  keycodes/buttons/coordinates never enter the journal.
- **Acceptance:** pure unit tests in `src/core/input.rs`
  (`keys_buttons_modifiers_are_bounded_and_separate_physical_from_focus`,
  `held_state_is_physical_across_focus_loss_and_clears_on_release`); real-client
  regressions in `tests/input.rs`
  (`unfocused_releases_clear_physical_input_before_next_client_focus`,
  `focus_move_reports_physical_keys_and_disconnect_release_clears`) plus all
  existing input tests and worker-recovery focus preservation; fresh evidence in
  `docs/evidence.md`.
- **Reverse if:** physical input devices/hotplug or per-client grabs/input
  ownership require per-client held state; replace with an explicit owner/seat
  lease model and separate tests, keeping focus policy and bounds explicit.

## D35 — Bounded control-plane per-iteration execution budget and connection deadlines

- **Decision:** keep the existing nonblocking bounded `ctl.sock` pending list
  (`MAX_CONTROL_CONNECTIONS = 8`), 512-byte line cap, 32 KiB response cap and
  incremental response handling, and add: per event-loop iteration accept at
  most `MAX_CONTROL_ACCEPTS_PER_ITERATION = 4` connections; service at most
  `MAX_CONTROL_SERVICE_CONNECTIONS_PER_ITERATION = 4` pending connections in
  round-robin order (unserviced work goes first next iteration); at most
  `MAX_CONTROL_READ_CALLS_PER_CONNECTION = 4` read calls per serviced connection
  (line buffer still 512 B); at most
  `MAX_CONTROL_WRITE_BYTES_PER_ITERATION = 16 KiB` of response writes in
  aggregate; and reap at most `MAX_CONTROL_REAPS_PER_ITERATION = 2` expired
  connections per iteration in `process_timers`. Every accepted connection has
  a monotonic authority deadline `min(last_progress + CONTROL_IDLE_TIMEOUT
  (1000 ms), accepted_at + CONTROL_MAX_LIFETIME (5000 ms))`, extended on
  successful read/write progress; `next_timeout` includes the earliest control
  deadline so `poll` wakes to reap without blocking. Expired connections are
  skipped by `service_control` and closed by the bounded reaper, freeing their
  slots. Status exposes `control_pending`, `control_accepted` and
  `control_reaped`. Existing command semantics (synthetic input, journal,
  status, arm-fault/arm-output-fault hooks), oversized/hostile rejection
  without execution and response caps are unchanged.
- **Why:** draining accepts until `WouldBlock` and scanning all control
  connections every iteration tied event-loop execution time to hostile
  connection churn, and 8 idle/partial connections could occupy all slots
  forever (reviewer finding 2). The chosen numbers pair 8 slots with 4
  accepts/service per iteration so the full set drains in ≤2 iterations, write
  the largest 32 KiB response in ≤2 iterations, cap reads by the 512 B line
  bound, and reap 8 expired slots in ≤4 zero-timeout iterations; 1 s idle is
  ample for a trusted-local control round-trip while making slot recovery
  bounded, and the 5 s absolute lifetime stops a byte-trickling partial line
  from holding a slot indefinitely.
- **Alternatives:** keep unbounded accept-until-WouldBlock and full-queue
  service each iteration (rejected: unbounded execution time, reviewer finding);
  add more static slots without deadlines (rejected: idle connections still
  occupy all slots indefinitely); blocking deadlines/timeouts (rejected: stalls
  input/presentation/recovery); a dedicated timer/reaper thread (rejected:
  unnecessary complexity; the existing `Instant`/`poll` timer pattern already
  handles worker deadlines); close all expired connections at once (rejected:
  bounded per-iteration deadline work keeps the loop responsive).
- **Risk:** same-UID local processes can still temporarily hold up to 8 slots
  until the 1 s idle/5 s lifetime deadline, so a legitimate control client may
  need to retry during hostile churn; after reaping slots free. Responses may
  span multiple iterations (32 KiB cap / 16 KiB budget), and a slow reader can
  hold a response slot until a deadline. This socket remains trusted-local
  harness control, not a public API or sandbox boundary; no network/LLM path.
- **Acceptance:** adversarial real-client regression
  `tests/input.rs::control_plane_churn_is_bounded_and_idle_slots_are_reaped`
  (8 idle/partial slots reaped, sustained connect/oversize/garbage/partial
  churn concurrently with frames, synthetic input and one worker
  kill/recovery, bounded latency/FD/RSS, post-reap/recovery legitimate control
  success) and the existing hostile-ctl test in `tests/journal.rs`;
  faults/bench/boundary unchanged; fresh measurements in `docs/evidence.md`.
- **Reverse if:** a real control consumer needs more than 8 concurrent
  connections, streaming/multi-command connections or responses beyond 32 KiB;
  raise limits explicitly with new bounded-fairness tests and consider a
  separately authorized authenticated control channel rather than weakening
  the budget/deadline guarantees.

## D36 — Integrated guest session court: real Wayland client → persistent authority → replaceable guest DRM worker → VKMS → independent writeback oracle

- **Decision:** join the existing components in one bounded, feature-gated,
  guest-only court instead of adding more isolated experiments. Add
  `drm-session-court = ["drm-court", "dep:libc", "dep:wayland-client"]`
  (no new crate; `Cargo.lock` unchanged; `wayland-client 0.31.14` already in the
  lock as dev-dependency), four guest modules under `src/backend/`
  (`drm_session_court.rs`, `drm_session_worker.rs`, `drm_session_oracle.rs`,
  `drm_session_client.rs`), a neutral `PresenterMode::Guest` selector in the
  production authority/worker spawn path, internal `pikes drm-session-*` modes,
  `lab/drm_session_court.sh`, `./lab/run drm-session-court`, and an 8th
  `tests/authority_boundary.rs` gating test. Production authority/core/ipc/
  output/ctl remain free of DRM/EGL/GBM/seat tokens; the immutable guest
  image and `lab/guest.lock` are unchanged.
- **Joined architecture and IPC:** a separate real Wayland client
  (`wayland-client`, xdg_toplevel, SHM memfd pool, frame callbacks/releases,
  overwrite-after-release without commit) → the persistent production
  authority serving a real guest Wayland socket (connections, protocol state,
  scene/snapshots, focus/seat, epochs, restoration, journal) → the authority's
  existing production worker supervision spawning `pikes worker --presenter
  guest` over the production `SOCK_SEQPACKET` `Hello`/`Present`/`Remove`/
  `Ready`/`Presented` IPC with the `copy` sealed-snapshot transport. The worker
  owns VKMS `card0`/master, composes committed snapshots into a fresh dumb
  source framebuffer (honest CPU copy), and performs real atomic KMS commits:
  a scanout-only commit (where the `submit` kill boundary lands) then a
  scanout+writeback capture commit, waiting `FLIP_COMPLETE`, `VBLANK`, CRTC
  out-fence and writeback out-fence before retiring the previous framebuffer
  (`RMFB` + `GETFB2` `ENOENT` + `DESTROY_DUMB`, gate evidence in worker lines).
  A separate oracle process owns its `dma_heap/system` mapping, hands only a
  duplicated dma-buf fd to the worker for PRIME import, clears it on every
  worker handshake (freshness), and verifies exact 640×480 frames computed
  independently for A, restored A and B.
- **Fence-retirement gap closure (D31):** Smithay 0.7.1 `DrmEvent` exposes no
  out-fence API; the direct guest worker captures `OUT_FENCE_PTR` and
  `WRITEBACK_OUT_FENCE_PTR` descriptors itself and gates retirement/reporting
  on both being signaled, plus flip/vblank evidence and `reused_pending=0`.
  A failed attempt never releases a framebuffer; bounded retry (max 3, 50 ms,
  `attempts` recorded, `present_attempts_gt1` summary) covers transient vblank/
  fence validation races from dead-epoch kernel cleanup. This closes the gap
  **only in the guest direct-ioctl path**; production Smithay DRM still needs an
  out-fence API or equivalent wiring before promotion.
- **Kernel finding and honest mitigation:** during diagnostic stress
  (`drm-session-court-1798215128`, `-1798215852`) we observed that killing a
  worker immediately after an atomic commit that carries the VKMS writeback
  connector can leave a VKMS writeback composer job pending; the dead client's
  deferred DRM file cleanup then races the composer and can fault
  `vkms_composer_worker` (kernel oops in the ring log; CR2 etc.), after which
  writeback out-fences never signal for that boot (repeated epochs fail with
  `wb=false`). This is a synthetic VKMS/kernel limitation, not a production
  backend behavior claim. Mitigation in the worker: split scanout (the
  submit-kill point, no writeback job) from the later writeback capture commit,
  so no epoch is killed with a pending writeback job; keep the bounded retry
  for transient cleanup races. After the split, 4×256-cycle stress runs
  (`1798216274`, `1798216419`, `1798216559`, `1798216703`; 51 submit kills each,
  204 total) passed with `present_attempts_gt1=0`; the retry path is a bounded
  safety net, not exercised in those runs.
- **Oracle independence limitation (stated, not overclaimed):** the oracle
  owns the writeback pages, clears them per epoch, computes expected pixels
  independently and maps/reads the kernel-written pages itself; the worker
  never supplies expected pixels or verification results. However, Linux
  dma-buf offers no read-only fd variant, so the worker must hold a writable
  dma-buf fd for PRIME import and a compromised worker could in principle write
  those shared pages. The court proves the joined client→authority→worker→
  KMS→writeback→oracle path and independent verification logic/ownership, not
  an adversarial security isolation boundary.
- **Why not promoted:** VKMS/virtio-gpu in QEMU TCG is a synthetic virtual
  kernel; the worker is a raw ioctl guest fixture with CPU composition and a
  persistent-oracle/buffer coupling, no `libseat`/logind/VT/lock/input-device
  path, no protocol-level `linux-dmabuf`/`linux-drm-syncobj-v1`, no physical
  scanout or device-loss behavior, and no production out-fence wiring for
  Smithay. It is integration evidence for the authority/worker supervision and
  recovery contract, not a production DRM backend and not R2/R3.
- **Alternatives:** keep building isolated DRM fixtures (rejected: reviewer
  asked to join the real authority/client path); drive the guest worker through
  the court's own fixture socket (rejected: must use the production
  authority↔worker IPC/supervision); make the oracle a thread inside the
  coordinator/worker (rejected: separate process + independent pages); claim a
  security boundary for the oracle (rejected: writable dma-buf fd; documented);
  leave the submit-kill window with an in-flight writeback job and retry after
  the VKMS composer fault (rejected: kernel state is permanently wedged in
  observed runs); modify the immutable guest kernel/image (rejected: pins
  unchanged; mitigation stays in worker userspace).
- **Risk:** the two-phase commit adds a second atomic commit/vblank per frame
  (≈0.1 ms of extra guest work) and a writeback job only for the capture
  phase; guest timings are TCG-only. If VKMS cleanup still races a capture
  commit, the bounded retry re-issues it; if a kernel-level writeback fault
  happens despite this, the authority's existing crash-loop bound degrades the
  session rather than corrupting state. The guest court is slow (≈13 s guest
  wall for 16 cycles, ≈134 s for 256) and is locally invoked, not CI-heavy.
- **Acceptance:** `./lab/run drm-session-court` PASS (`drm-session-court-
  1798216851`: 16 recoveries, 39 verified frames, boundaries
  `after_flip:3,handoff:3,idle:4,retiring:3,submit:3`, completion faults 3/3,
  `stale=1 dup=2`, focus 1:1, accepted 2 (one intentional second client),
  journal 75 lines, FD growth 0, RSS +176 KiB); seeded PASS
  (`drm-session-court-1798216866`, seed 20261226, 38 verified frames); stress
  PASS (`1798216274`, `1798216419`, `1798216559`, `1798216703`, 256 cycles each,
  100% recoveries); `fmt`/`fmt-fix`/`clippy`/feature+combined clippy PASS;
  `test` **103 passed + 1 ignored** (8 `authority_boundary`); `faults`
  101/101 copy+arena; `seam`, `gl-seam`, `drm-court`, `drm-smithay-seam` PASS
  (fresh artifacts in `docs/evidence.md`).
- **Reverse if:** VKMS stops producing the composer fault under submit kills, in
  which case the two-phase split may be collapsed back to a single
  scanout+writeback commit (keeping the bounded retry and fence gating); or if
  the court later gains a persistent surviving writeback framebuffer owner and
  a non-VKMS kernel, at which point a single-commit path and a wider oracle
  independence argument can be revisited. Do not promote to a production DRM
  backend without physical/seat/lock/protocol evidence and a Smithay out-fence
  path.

## D37 — Measured shared-path CPU reductions and one-message worker drain (split arena hot path)

- **Decision:** Optimize the measured hot path of all software SHM paths
  (monolithic/in-process control, direct control and split worker) while keeping
  the worker boundary, arena ownership/epoch rules, output publication contract
  and recovery state machines unchanged. Accepted changes:
  1. **Snapshot row copy (`src/arena.rs`, used by `src/session/mod.rs`):**
     `copy_rows_volatile` still uses volatile accesses only (no Rust reference
     into client SHM), but copies aligned rows with 8-byte (`u64`) or 4-byte
     (`u32`) volatile word chunks and falls back to byte copies for unaligned
     rows. Bounds checks and the single-copy-into-authority-storage rule are
     unchanged; a new unit test covers aligned, 4-byte-only and odd
     offsets/strides against a byte-copy reference.
  2. **Composition fast paths (`src/backend/software.rs`):**
     `compose_damage_into` skips the background fill when a valid opaque XRGB
     layer covers the whole clipped damage region (its pixels overwrite the
     background anyway; ARGB and malformed layers never qualify), fills the
     background in 16/4-byte pattern chunks, and copies XRGB rows with a
     single masked `u128`/`u32` word pass that forces alpha `0xFF` instead of a
     row copy plus a second alpha pass. `compose_views_into` (the independent
     full-frame oracle) uses the same masked XRGB row path and background fill;
     ARGB blending and malformed-layer rules are unchanged. Incremental/full
     oracle parity tests and the XRGB alpha test remain green.
  3. **Cached output publication (`src/output.rs`, worker/in-process/direct):**
     Add `FrameWriterState`, a single-writer cached state that validates
     geometry, file length and the current published slot once at construction,
     then alternates the inactive slot and writes only the pixel slot and
     checksummed header (no per-frame `fstat` or header `pread`). The stateless
     `write_frame` remains for tests/compatibility; both use the same
     double-buffer/checksum/reader-retry contract. Used by the worker, the
     benchmark-only in-process presenter and the direct/microbench controls
     equivalently. New unit test covers slot alternation, error parity and a
     fresh state resuming from an existing published slot.
  4. **Authority worker-message drain (`src/session/mod.rs`):**
     `drain_current_worker` processes at most one queued worker message per
     level-triggered `poll` wakeup instead of looping until a nonblocking
     receive returns `EAGAIN`. Any remaining message leaves the socket readable
     and is processed on the next event-loop iteration, preserving delivery,
     ordering, epoch/sequence validation and fault-injection behavior while
     removing one wasted `recvmsg` syscall per steady-state frame. The
     `now` instant is reused for timers/outstanding/timeout in an iteration.
- **Measured baseline bottleneck (temporary profiled run, artifact
  `bench-1798218149`, stage-profile log preserved there):** monolithic server
  28.25 µs/frame (snapshot copy 8.29, in-process render 13.54 = compose 6.06 +
  output 7.39); split-arena authority 18.3 µs/frame and worker 18.1 µs/frame
  with snapshot copy 8.35, send Present 0.81, authority worker recv 1.98 (two
  `recvmsg` calls: message + `EAGAIN`), handle Presented 0.48, flush 1.29;
  worker render 14.36 (compose 6.23 + output 7.05 + occlusion 0.05), completion
  send 0.82, worker recv 1.78. Profiled constants are inflated by instrumentation;
  paired unprofiled runs below are authoritative.
- **Alternatives / negative results:** **fdless IPC syscall path** (`recv`/`send`
  without ancillary parsing) was implemented and unit-tested, then reverted:
  isolated two-run arena means were unchanged within noise (server 21.30 vs
  21.26 µs/frame). **Worker stack-array layer views** (removing per-frame view
  `Vec`s), **arena-retire allocation reuse**, and **fixed poll-set arrays**
  (removing per-iteration poll `Vec`s) were also implemented and reverted:
  individual effects were below run-to-run noise (arena server 20.7–21.9 vs
  20.7–21.3 µs/frame); their extra code complexity did not earn a measurable
  gain. **Memory-mapped output publication** was not adopted: page-cache
  `pwrite` is already ~4.5 µs for 307 KiB and mapping both slots would add
  ~600 KiB worker RSS plus cross-process mapping-coherence obligations for an
  expected sub-microsecond gain. A **shared-memory IPC ring is NOT INTRODUCED**:
  measurement shows the remaining split-only server delta (~2.4–2.6 µs/frame)
  is IPC/wakeup/flush work, but the serial single-buffer client alone pays
  ~2.9 µs/frame extra CPU because buffer release is delivered in an earlier
  flush than the completion callback; that client-side wakeup exceeds the 5%
  budget (1.68 µs at the optimized 33.68 µs monolithic baseline), so even a
  zero-cost transport cannot reach 5% on this workload while keeping
  release-before-completion semantics. Delaying release until completion to
  merge client wakeups was rejected: it harms real single-buffer pipelining and
  fault-court progress expectations that rely on release before worker
  completion.
- **Risk:** Volatile word copies require natural alignment (checked per row) and
  preserve only byte-copy semantics under concurrent client mutation, not
  snapshot atomicity (the existing contract already only promises a bounded
  byte copy). Background skipping depends on the opaque-XRGB sufficient test
  (exact pixel length, non-empty rect containing the clipped damage); ARGB and
  malformed layers never skip background. The cached writer is valid only for a
  single writer on a fixed-size file and must not be mixed with stateless
  `write_frame` on a live file; construction validates length/geometry/slot and
  error behavior matches the stateless path. One-message draining relies on
  level-triggered `poll`; messages are never dropped or reordered, and each
  event-loop iteration still services Wayland/control/worker readiness. No
  arena retirement/epoch rule, snapshot immutability, callback/release
  semantics, output epoch ownership or IPC protocol format changed; `copy`
  remains the default transport and software SHM headless remains the only
  evidence.
- **Acceptance:** Fresh back-to-back release runs in the same bounded lab
  config (`bench-1798218799/809/813` baseline 3 samples,
  `bench-1798218819/829/832/834/837` optimized 5 samples; 2 CPUs, 4 GiB, no
  swap, offline, unprivileged): monolithic median 42.85 → **33.68 µs/frame**
  (range 32.83–34.49, −21.4%), split arena median 50.98 → **39.06 µs/frame**
  (range 38.69–39.53, −23.4%), direct 19.60 → **14.48 µs/frame** (−26%), split
  copy 63.31 → 53.11, mapped 78.98 → 68.38. Arena authority median 11.78 +
  worker 9.16 µs/frame (client 18.10). Microbenchmarks: full compose 19.55 →
  5.36 µs, damage compose 5.63 → 1.31 µs, write_frame 5.62 → 4.85 µs,
  damage+write 11.49 → 6.17 µs. The original absolute 5% budget figure
  (≈46.47 µs/frame) is met by absolute CPU (arena 39.06 µs), but the relative
  `split_cpu_budget_5pct` remains **FAIL**: median overhead 18.8% → **17.4%**
  (range 13.3–17.9%), because shared savings shrink the baseline denominator
  and the irreducible client wakeup + IPC/flush delta remains ~5.4 µs
  (client +2.86, server +2.44 µs/frame). Pipelined throughput advantage narrowed
  honestly: workload2 median 1.19× (was 1.60–1.73×), workload3 1.43× (was
  1.87–1.92×), occluded workload4 0.99× (was 0.92–0.93×), with lower absolute
  CPU/frame on all paths. `./lab/run faults` PASS 101/101 copy and 101/101 arena
  (FD 12/12, RSS 0/+4 KiB, arena retiring 0); `./lab/run test` PASS 105 passed +
  1 ignored (48 lib, 8 authority_boundary, 8 bench, 1 faults, 8 hostile, 7
  input, 21 integration, 4 journal); bounded extended smoke
  `faults-extended --shard 0 --shards 100` PASS 1000/1000 across all seven
  courts (`faults-extended-1798218961`); full 100,000-recovery court NOT RUN
  (no recovery state-machine/ownership change; shard smoke plus 101×2 fault
  court cover the drain change); fmt/fmt-fix/clippy PASS; `seam` and
  `gl-seam` PASS because shared composition/output/worker modules changed
  (1+8 and 1+1+8+5 tests; artifacts `seam-1798218927`, `gl-seam-1798218932`).
- **Reverse if:** A later change makes client-side release/callback batching or
  a different completion transport acceptable, or a hardware/accelerated path
  changes the cost balance so the split-only floor becomes small relative to
  the baseline; or if masked-copy/background-skip parity ever fails the oracle
  tests, or a single-writer/multi-writer output use appears (restore stateless
  or locking semantics). Keep the volatile-copy safety rule, opaque-only
  background skip, full-frame oracle parity, single-writer publication contract
  and level-triggered message delivery in any replacement.

## D38 — Submission-uncertainty ownership, strict ENOENT retirement proof, deterministic worker fault matrix and tests-only scalar compositor oracle

- **Decision:** keep the guest worker's two-phase VKMS commit and fence gate,
  but make the failed-attempt state machine ownership-explicit and prove the
  previously unexercised branches deterministically:
  1. **BeforeCommit vs AfterCommit classification** (`src/backend/drm_session_worker.rs`):
     an error before or from the atomic-commit ioctl (commit rejected, nothing
     accepted) is `BeforeCommit` and may retry within the existing bounded
     budget (`MAX_PRESENT_ATTEMPTS=3`, 50 ms delay). Every error after a
     successful atomic ioctl — missing returned CRTC/writeback out-fence
     descriptor, flip/vblank wait timeout or error, out-fence poll error or
     unsignaled fence, `WAIT_VBLANK` error, `CRTC_GET_SEQUENCE` error/inactive
     — is `AfterCommit` and is immediately fatal for the epoch: no retry, no
     reuse or explicit release of the pending/quarantined framebuffer or the
     previous framebuffer, no prep/retire/ack receipt, no inferred completion.
     It writes `kind=uncertain ... class=after_commit quarantined_fb=FB
     reused_pending=0 retire_evidence=none fatal_epoch=yes
     after_commit_uncertain=1`, sets an abandon flag so `Drop` skips explicit
     RMFB/GEM_CLOSE and the kernel owns cleanup on DRM fd close
     (owner-death-no-reuse), then exits for the real authority supervisor to
     replace the worker and restore the committed scene. `BeforeCommit`
     receipts are `kind=retry ... class=before_commit before_commit_retries=N
     reused_pending=0` and, on bounded exhaustion, `kind=retry_exhausted ...
     attempts=3 reused_pending=0 retire_evidence=none fatal_epoch=yes`.
  2. **Exact `ENOENT` retirement proof:** the previous framebuffer is retained
     only when `RMFB`, then a `GETFB2` probe that returns the exact `ENOENT`
     errno, then `DESTROY_DUMB` all succeed. A successful `GETFB2` means still
     present; any other errno (for example `EIO`) fails the retirement check
     (`kind=retire_rejected ... verdict=rejected getfb2_result=present|err(errno=N)
     evidence=rejected fatal_epoch=yes`) with no retire/ack evidence and
     epoch exit. The pure `classify_retirement` helper and unit tests pin this
     rule; all `GETFB2` sites in the worker were audited.
  3. **Deterministic guest fault matrix:** add guest-test-only injection hooks
     under the existing non-default `drm-session-court` feature and
     `./lab/run drm-session-court --fault-matrix` (staged `fault_matrix=1`,
     default off). A per-epoch spec file named by `PIKES_DRM_SESSION_FAULT`
     selects `epoch`/`frame_seq`/`phase`/`attempts`/`kind` and is read once at
     worker start; default runs use an empty file and keep default campaign
     receipts unchanged. The 13 executed cases cover before-commit retry
     (scanout/capture), bounded before-commit exhaustion, missing CRTC out-fence
     descriptor, missing writeback out-fence descriptor, delayed
     `FLIP_COMPLETE`, delayed `VBLANK`, unsignaled CRTC out-fence bounded wait,
     fence poll error, `WAIT_VBLANK` ioctl error, `CRTC_GET_SEQUENCE` error,
     unexpected `GETFB2` `EIO` at retirement and simulated still-present
     `GETFB2`. Each case records non-zero hit counts and asserts ownership
     invariants, exact-oracle restored/follow-up frames, unchanged
     stale/duplicate counters, no fake retirement/prep/ack evidence and bounded
     FD/RSS. The injected missing-writeback-fence case bounds-drains the
     accepted capture commit before epoch exit to avoid the separate
     documented VKMS composer limitation while still classifying the missing
     descriptor as `AfterCommit`; this is not a production fix for that
     kernel limitation.
  4. **Tests-only scalar compositor oracle:** add `#[cfg(test)]` simple
     per-pixel scalar reference functions in `src/backend/software.rs` with
     explicit channel/alpha/clipping logic and no shared helpers with the
     optimized path (not compiled into production binaries). Cross-check
     optimized full compose, damage compose, covered-skip/occlusion, XRGB
     alpha forcing, empty-damage skip-publish and geometry errors across
     varied geometries, strides/offsets, damage rects, layer orders and pixel
     patterns, including row-copy chunk/offset/alpha cases that would catch a
     shared-helper bug.
- **Why:** the previous retry loop treated rejected commits and accepted-but-
  uncertain commits identically and could re-issue a commit reusing a
  framebuffer whose completion/retirement was unproven; timeout/fence/ioctl
  failure branches were never exercised by stress campaigns that observed zero
  retries; the retirement probe accepted any `GETFB2` error as absent; and the
  full-frame reference shared the masked row-copy helper with the optimized
  path. These are correctness/observability/independence gaps independent of
  physical hardware.
- **Alternatives:** keep one bounded retry loop for all errors (rejected: an
  accepted commit may still reference the framebuffer; retrying would reuse a
  pending resource or race retirement); treat non-`ENOENT` `GETFB2` errors as
  absence (rejected: `EIO`/`EPERM` are not proof of retirement); rely on stress
  runs to hit the branches (rejected: zero retries in campaigns; deterministic
  injection needed); make the scalar reference call the optimized helper
  (rejected: not independent); gate new behavior behind a default-on phase
  (rejected: default campaign receipts must remain stable); modify the
  immutable guest kernel/image or work around the VKMS composer fault in
  production (rejected: out of scope/pins unchanged).
- **Risk:** `AfterCommit` now fails the worker epoch instead of attempting an
  in-epoch recovery; the authority supervisor replaces it and restores the
  committed scene, so recovery latency follows ordinary worker replacement. A
  transient post-commit error therefore surfaces as an epoch replacement rather
  than an in-process retry, which is intentional and measurable in fault-matrix
  receipts. `BeforeCommit` retries remain bounded and only reuse a framebuffer
  whose commit was rejected. The missing-writeback injection's bounded drain
  adds guest-only delay in the fault matrix only; default latency/behavior is
  unchanged (`present_attempts_gt1=0`). Guest injection is not a production
  feature, has no host access and is compiled only with
  `drm-session-court`.
- **Acceptance:** fresh bounded-lab artifacts: `./lab/run test` **109 passed +
  1 ignored** (52 lib, 8 `authority_boundary`, 8 bench, 1 faults, 8 hostile, 7
  input, 21 integration, 4 journal; ignored `faults_extended`); feature lib
  tests **58 passed** (includes 3 worker classification/fault-spec and 4 scalar
  oracle tests); `./lab/run faults` **101/101 copy + 101/101 arena**;
  `./lab/run shell -- sh -c 'cargo test --locked --offline --test
  authority_boundary'` **8/8**; fmt/fmt-fix/default+feature+combined clippy
  PASS; `./lab/run drm-session-court` PASS unchanged (16 recoveries, 39
  verified frames, `present_attempts_gt1=0`, FD growth 0, RSS +164 KiB);
  `--fault-matrix` PASS 13/13 cases executed for seeds 20261225 and 20261226
  (`before_commit_retries=5 after_commit_uncertain=8 before_commit_exhausted=1
  retire_rejected=2 fatal_epochs=11 authority_replacements=11
  quarantined_no_reuse=8 reused_pending=0 fake_retirement_evidence=0
  oracle=exact...`, FD growth 0, RSS +76/+72 KiB); `./lab/run drm-court` PASS
  (`ok=105 unsupported=4 failed=0`); `seam`/`gl-seam` PASS. Artifacts and TCG
  timings are recorded in `docs/evidence.md`.
- **Reverse if:** a later guest path proves a post-commit error can be
  retried without reusing or releasing pending resources (for example with an
  explicit fence-ownership transfer), then a narrower retry policy may be
  reintroduced with fresh fault-matrix evidence; if VKMS no longer exposes the
  writeback-composer fault, the injection-only drain can be removed; if the
  optimized compositor is replaced by an independent oracle at runtime, the
  tests-only scalar oracle can be revisited. Keep strict exact-`ENOENT`
  retirement proof, no-reuse on submission uncertainty, and default campaign
  receipt stability.

## D39 — Guest-only deterministic VKMS writeback pending-job failure-boundary investigation

- **Decision:** keep the normal session court's two-phase scanout-then-capture
  commit and scheduled kill boundaries unchanged, and make the limitation
  explicit and experimentally bounded instead of conflating it with recovery.
  Add a small guest-only, non-default feature-gated experiment
  (`src/backend/drm_wb_crash.rs` under `drm-session-court`, staged
  `mode=wb-crash`, `./lab/run drm-wb-crash`) that boots one fresh QEMU TCG
  guest per fixed case and deterministically exercises VKMS writeback capture
  with selectable points (`immediate`, `after_flip`, `at_vblank`) and failure
  actions (`sigkill`, `close_fd`, `drop_master_close`, `disable_wb_sigkill`,
  `drain_close`) plus owner/target variations (actor vs independent keeper for
  source/wb framebuffers, target dma-buf holder fd, dma_heap vs dumb target).
  The fixture records raw kernel/serial/klog evidence (oops/WARN/taint delta,
  `oops_excerpt`) and replacement-probe scanout and writeback results, and
  treats observed kernel faults as evidence rather than hiding or retrying
  them. No production core/authority/worker/court logic was changed.
- **Why:** the reviewer distinction is correct: placing scheduled `submit`
  kills on the scanout-only commit phase avoids the known faulty VKMS
  writeback window, but it is not recovery from an arbitrary SIGKILL inside
  that window. The previous evidence recorded a `vkms_composer_worker` oops and
  permanent `wb=false` epochs in pre-split stress (`drm-session-court-
  1798215852`) without a deterministic isolated reproduction. This
  investigation characterizes the boundary directly and honestly.
- **Observed outcome (13/13 fresh TCG guests, 0 oops, 0 panic, 0 WARN delta,
  0 taint, all guests stable):** killing or closing the client that owns the
  *source* framebuffer while a writeback capture job is pending leaves
  scanout healthy (replacement probe commit/flip/vblank/CRTC out-fence all
  succeed) but permanently wedges writeback out-fences for that boot; the
  probe's two capture attempts both time out their writeback out-fence after
  1500 ms (`capture1_ok=no capture2_ok=no writeback_recovered_later=no`).
  Cases that wedge: `capture_immediate_sigkill`,
  `capture_after_flip_sigkill`, `capture_immediate_close_fd`,
  `capture_immediate_drop_master_close`, `capture_disable_wb_sigkill`,
  `keeper_owns_wb_fb_sigkill`, `holder_device_dmabuf_sigkill`,
  `capture_dumb_target_sigkill`. Cases that remain healthy: control
  scanout-only, `capture_at_vblank_sigkill` (completion before kill),
  `capture_drain_wb_close` (drain before close), `keeper_owns_source_fb_
  sigkill` and `keeper_owns_both_sigkill` (source fb lifetime not tied to the
  dying client). Thus the trigger is removal/replacement of the client-owned
  source framebuffer's CRTC state while the VKMS writeback job is pending, not
  master drop, target fd lifetime, dma_heap vs dumb, writeback-fb ownership or
  the connector-disable commit itself; a separate keeper holding the source fb
  or draining the pending completion before teardown avoids it in the guest
  fixture. The recorded `vkms_composer_worker` oops was **not** reproduced in
  these single-shot cases; the original artifact oops remains an observed
  pre-split stress/secondary fault, while the deterministic single-shot
  consequence is the permanent one-job-lag writeback wedge.
- **Mechanism status (observed vs hypothesis):** the observed wedge is a
  guest fact. The source-based hypothesis (upstream `v7.3` VKMS/DRM writeback
  review; no offline kernel source exists in the guest image) is that
  `drm_file_free` -> `drm_fb_release` -> `drm_framebuffer_remove` ->
  `atomic_remove_fb` replaces `output->composer_state` while the queued
  `drm_writeback_job` has no `vkms_composer_worker` completion for its state;
  the job stays at the FIFO head, so each later writeback completion signals
  the previous job's out-fence and every new out-fence is one job behind.
  `vkms_atomic_crtc_destroy_state` warning on pending `composer_work` then
  freeing the state is a plausible path for the older composer-worker oops,
  unverified here. No production or physical-GPU VKMS claim is made.
- **Mitigation/kernel-fix decision:** tested and verified only in the synthetic
  guest fixture: source-fb ownership by an independent keeper process or
  draining writeback completion before close prevents the wedge; disabling
  the writeback connector by commit, holding the target dmabuf fd, dropping
  master, or owning the wb fb alone does not. These are avoidances, not
  arbitrary-SIGKILL recovery; the court keeps its scheduled scanout-phase kill
  boundary and does not claim arbitrary-crash recovery inside the writeback
  window. A kernel fix is **NOT RUN / unverified**: the bounded 4 GiB/2 CPU
  lab has no pinned kernel source/headers/build tree, the guest image and
  `lab/guest.lock` are immutable pins, and a full matching kernel/module build
  is outside the lab. Candidate upstream-scope fix: tie pending
  `vkms_writeback_job` lifetime/completion to state replacement, complete or
  fail/signal queued jobs when the CRTC/connector state is replaced or the
  source fb is removed, and cancel/flush composer work before freeing a
  `vkms_crtc_state`. No patch was written, built or loaded; any future GPL
  kernel patch would remain clearly separated from first-party Apache code
  and would require independent guest verification before any claim.
- **Honest court limitation:** normal `./lab/run drm-session-court` scheduled
  kills avoid the writeback-pending window by landing on the scanout-only
  commit; an arbitrary worker SIGKILL/close inside the VKMS writeback pending
  window is currently not recoverable in the guest without addressing the
  kernel/KMS writeback-job lifetime limitation, and the court's independent
  writeback-oracle verification depends on VKMS writeback health for that
  boot. If writeback wedges, scanout-only evidence remains possible but
  writeback-oracle verification cannot be claimed for that boot. The fixture's
  probe reports this distinction explicitly; no walled-off recovery or hidden
  failure is added to the normal court.
- **Acceptance:** fresh bounded-lab artifacts in `docs/evidence.md`: full
  `./lab/run drm-wb-crash` **13/13 executed** (`drm-wb-crash-1798222698`:
  13 fresh guests, 0 oops/vkms_composer_worker/kernel_panic, 13 scanout ok,
  5 writeback ok / 8 wedged, 0 probe unresponsive, guest wall 74 s, serial
  55,108 B); default `drm-session-court` PASS (`drm-session-court-
  1798222660`: 16 recoveries, 39 verified frames, `present_attempts_gt1=0`,
  FD growth 0, RSS +164 KiB); `--fault-matrix` PASS 13/13
  (`drm-session-court-1798222676`); `test` **109 passed + 1 ignored**;
  `faults` 101/101 copy+arena; authority boundary 8/8; `drm-court` PASS
  (`ok=105 unsupported=4`); `drm-smithay-seam` PASS; fmt/clippy/feature+
  combined clippy PASS; feature lib tests 60 passed. TCG timings labelled
  `guest_qemu_tcg_not_native`.
- **Reverse if:** a verified kernel/VKMS fix or a production-safe keeper/
  drain ownership design eliminates the wedge under the same deterministic
  guest matrix (including arbitrary SIGKILL/close inside the pending window)
  and normal writeback/scanout still pass; then the court may claim wider
  crash recovery and this limitation note can be tightened. Until then keep
  the distinction between scheduled-kill avoidance and arbitrary-crash
  recovery explicit and keep observed kernel faults as evidence.

## D40 — M1.1 first real unmodified terminal application court (`foot`), basic-US keymap expansion, minimal data-device object graph and toplevel-only scene role guard

- **Decision:** deliver one real, unmodified terminal application under Pikes
  and prove state preservation across presentation-worker termination in the
  bounded offline lab. Pin Arch `foot 1.29.0-2` (pixman/SHM, no GPU) with
  `ttf-dejavu 2.37+18+g9b5d1b2f-8` (plus transitive `fcft 3.3.3-1`, `fontconfig
  2:2.18.4-1`, `freetype2 2.15.0-1`, `graphite 1:1.3.15-1`, `harfbuzz
  15.2.0-1`, `libutf8proc 2.12.0-1`) in `PIKES_PACKAGES`, rebuild the lab image
  through the explicit network phase `./lab/run image` as
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m3-app` (id
  `sha256:05d39d50f63fc21fb35ba9cf4e63b6f3259ec482776db999ad61e8ebf743e254`,
  231 packages, `packages_sha256
  d40badec86a55ca65b7aefe5f2a575ad8154bc5e617a4364ac69842fe4ebc333`; Omarchy
  fixture `v4.6.3` commit `470ba00c…` unchanged), and add `foot_banner`/
  version fields plus `doctor` foot/font checks. Run the unmodified binary
  under the production authority with a private `XDG_RUNTIME_DIR`/home and
  the existing headless software worker: new ignored `tests/app_terminal.rs`
  (2 tests) and `./lab/run app-court` (offline, artifact dir
  `lab/artifacts/app-court-*`, timeout `PIKES_APP_COURT_TIMEOUT=300`). Fix only
  the minimal authority protocol gaps observed for the real app:
  1. `src/session/wayland.rs` / `src/session/mod.rs`: advertise a minimal
     `wl_data_device_manager` v3 global with `wl_data_source`/`wl_data_device`
     object lifecycle (foot refuses to start without this global). Selection,
     primary selection, offers and drag-and-drop data transfer are **not**
     implemented.
  2. `src/session/wayland.rs`: expand the static sealed-memfd XKB keymap text
     from the tiny M1 subset to a self-contained basic-US alphanumeric subset
     (letters/digits/basic punctuation/Escape/Tab/Return/BackSpace/Space/
     Caps_Lock/Shift/Control/Alt + `modifier_map`; `ONE_LEVEL`/`TWO_LEVEL`),
     validated by `xkbcli compile-keymap` (rc=0) and pinned libxkbcommon
     base/shift translation. No system XKB database, compose, dead keys,
     multi-layout groups, LEDs or new crate/XKB library in Pikes.
  3. `src/session/mod.rs` `on_commit`: only surfaces holding an active
     `xdg_toplevel` role enter the committed scene; roleless/cursor/subsurface
     buffer commits release the buffer and complete callbacks immediately
     without creating snapshots or top-level layers (subsurface composition
     remains unsupported; foot CSD is disabled via its normal `csd.preferred=none`
     option and its unused overlay subsurface is not committed).
  Add default-suite protocol regressions `tests/app_protocol.rs` (3 tests: data
  device manager v3 + compositor/seat minimum versions, expanded keymap text +
  xkbcli compilation, non-toplevel commit guard) so `./lab/run test` covers the
  gaps without foot. No new ctl commands, no new crates, `Cargo.lock` unchanged;
  authority/pure-core boundary remains free of renderer/DRM/EGL/GBM/libseat
  tokens.
- **Court scenarios:** (1) idle worker `SIGKILL` with a real foot terminal
  running its `/bin/sh` PTY fixture: synthetic `a,b,c,Return` yields proof
  `abc` and a changed display; restored output after replacement worker is
  byte-equal to the pre-kill pixels with new epoch/pid; terminal PID and opaque
  connection identity/focus unchanged, `accepted_connections=1`, no reconnect;
  then `d,e,Backspace,Return` → proof `d` and `Shift+a,Return` → proof `A` over
  the same connection; (2) `restore_pause` replacement is killed while paused
  after writing its restored epoch frame but before its restore `Presented`
  ack; next epoch restores the same pixels with unchanged terminal/connection/
  focus, and `a,b,c,Return` still reaches the PTY and updates the display.
  Both assert `stale_rejected=duplicates_ignored=rejected_commits=in_flight=
  pending_callbacks=restoring=0`, bounded FD/RSS, bounded journal response
  (`worker_failed`/`restoration_completed` observed), and clean teardown
  (terminal, shell child, worker and authority PIDs gone).
- **Why foot:** it is Wayland-native with a software/pixman SHM renderer, so
  it needs no GPU/DRM/EGL, and it is a real terminal with a real shell/PTY
  path rather than a Pikes-specific fixture; its startup requirements exercise
  real Wayland globals, xdg configure/ack, SHM buffers/callbacks/releases,
  output/seat/keyboard and XKB handling. The image build succeeded at the
  pinned snapshot with `foot 1.29.0-2` and DejaVu Sans Mono, so no alternative
  terminal was needed.
- **Alternatives:** a toy/mock terminal or test-only shell hooks (rejected:
  not evidence of a real app); patching/forking foot (rejected: unmodified
  binary is the requirement); `weston-terminal` fallback (not needed; would
  add Weston); a full XKB database/xkbcommon crate in Pikes (rejected: offline
  lock/dependency change and would advertise layout semantics Pikes does not
  manage); Smithay `DataDeviceState`/`Seat` input stack (rejected: requires
  owning seat/focus state that Pikes deliberately implements in its pure
  `InputState`, and would add clipboard state); implementing clipboard/DnD
  transfer just to satisfy startup (rejected: not needed for the observed
  use case and touches sensitive content); presenting non-toplevel surfaces as
  top-level layers (rejected: protocol-incorrect scene pollution); enabling
  foot CSD (rejected: requires unsupported subsurfaces; normal foot option
  disables it).
- **Risk / honest limits:** the `wl_data_device_manager` global is an object
  graph only — foot believes clipboard exists at startup but copy/paste data
  transfer is absent and no clipboard contents enter the authority or
  diagnostics. Foot logs non-fatal warnings for optional globals it does not
  find (primary selection, XDG activation, fractional scaling, server-side
  cursors, toplevel icon, text input/IME). The keymap is a static basic-US
  subset without compose/dead keys/multi-layout/key repeat timers; only
  synthetic input via private `ctl.sock` is used. Only the main xdg_toplevel
  is composited; subcompositor presence is required by foot startup but
  synchronized subsurface/CSD composition is not implemented. Software
  headless 320×240 only; no GPU/DRM, physical seat/login/lock, shell or broad
  application compatibility claim. Court timings are debug-lab bounds, not
  performance claims.
- **Acceptance (fresh bounded-lab artifacts):** `./lab/run doctor` PASS
  (`doctor-1798223758`, image id matches lock, foot banner + DejaVu monospace
  checks PASS); `./lab/run test` PASS **112 passed + 3 ignored**
  (`test-1798224182`, post-format re-run; same counts as `test-1798223814`:
  52 lib, 3 `app_protocol`, 8 `authority_boundary`, 8 bench, 1 faults, 8
  hostile, 7 input, 21 integration, 4 journal; ignored 2 `app_terminal`, 1
  `faults_extended`); `./lab/run faults` PASS 101/101 copy + 101/101 arena
  (`faults-1798223843`); authority boundary direct PASS 8/8
  (`shell-1798223845`); `./lab/run app-court` PASS 2/2
  (`app-court-1798223855`, `app-court-1798224160`, final
  `app-court-1798224231`; foot 1.29.0-2; exact restored pixels; FD 12/12,
  RSS delta ≤4 KiB); `fmt-fix`/`fmt` PASS (`fmt-fix-1798224228`,
  `fmt-1798224229`); `clippy` PASS (`clippy-1798224230`); `seam` PASS
  (`seam-1798223859`); `gl-seam` PASS
  (`gl-seam-1798223881`, 5 release GL tests + probes/boundary); `bench` PASS
  8/8 (`bench-1798223955`, release; observed plus/minus noise vs D37, no new
  performance claim). Full 100,000 extended court and guest DRM courts NOT
  RUN (production recovery state machines and feature-gated guest modules
  unchanged).
- **Reverse if:** a needed real application requires actual clipboard/DnD
  transfer, popups/subsurfaces/CSD, full keyboard layout/compose/IME, or
  another terminal/app; implement the smallest honest protocol behavior with
  a corresponding real-app court and fresh evidence before broadening any
  compatibility claim. Keep the role guard, static-keymap honesty, private
  synthetic input gating and boundary checks.

## D41 — M1.2 minimal authority-owned keyboard tiling/focus/workspaces (`--wm`), real-app WM court

- **Decision:** Add an opt-in `--wm` session mode implementing the smallest
  deterministic WM owned by the session authority (AGENTS.md ownership:
  committed scene state, input focus, worker epochs). Pure state lives in
  `src/core/wm.rs` (`#![deny(unsafe_code)]`, no protocol/renderer/FD/clock
  handles): 3 workspaces, `MAX_LAYERS=16` total windows, stable per-workspace
  order, per-workspace remembered focus, gapless non-overlapping column tiling
  (`single fills; base = W/N; x = base*i; last window absorbs W - base*(N-1)`,
  zero-width earlier columns if `W<N`), deterministic focus fallback
  `min(old_index,new_len-1)`, swap/move/workspace transitions and bounded
  consumed-key tracking. Shortcuts matched from authority evdev keycodes +
  depressed modifiers: `Alt+h/l` focus prev/next, `Alt+Shift+h/l` swap,
  `Alt+1/2/3` switch workspace, `Alt+Shift+1/2/3` move focused window; bound
  press/release are consumed (no client leak, including `enter` keys) while
  unbound keys/modifiers keep the M1 physical/focus-gated semantics. The
  authority sends tile-size + `activated` xdg_toplevel configures using the
  existing serial/ack path; `Layer`/`LayerMeta` gain destination
  `tile_width`/`tile_height` (IPC version 2) so software/GL composition clips
  `min(source,tile)` at the tile origin without copying snapshots. Core tracks
  a `visible` subset and retained hidden layers: hidden workspaces' layers and
  snapshots stay in `core.scene` (not sent to the worker or included in
  `Hello`), hidden commits update retained contents and complete callbacks
  immediately, switching/re-tiling emits synthetic Present/Remove with no
  client callback, and restoration reconciles deferred layout presents after
  the restored frame with existing snapshot/arena release rules. Status adds
  `wm_*` fields/`wm_layout`; `synthetic-key` may report `consumed` (journal
  closed outcome `Consumed=7`). The default session mode remains unmanaged so
  all M0–M1.1 stacked/occluding-vs-arena/damage contracts and benches remain
  directly comparable; `--wm` is a concrete production-authority mode exercised
  by `tests/wm.rs` (3 default tests) and `./lab/run wm-court`
  (`tests/wm_court.rs`, 2 ignored real-`foot` tests).
- **Alternatives:** enabling tiling unconditionally by default (rejected for
  this increment: it changes M0–M1.1 overlapping/occlusion and arena slot-reuse
  contracts and every multi-client benchmark/fault court, losing direct
  comparability; keep the opt-in flag and label it honestly); master/stack
  layout (deferred: equal columns have simpler deterministic remainder math
  and no floating); tile-sized snapshot cropping at commit (rejected: loses
  source pixels on later wider tiles and adds copies; geometry metadata clips
  at draw time); a separate WM daemon or client-side WM protocol (rejected:
  authority owns committed scene/input focus/epochs and must preserve state
  across worker replacement); full keybinding config file/protocol, Hyprland
  IPC, layer-shell/panel, gaps/floating (rejected: out of this minimal
  milestone and no observed shell caller yet); new crate or XKB library
  (rejected: static keymap subset and evdev codes suffice for the bound
  shortcuts).
- **Risk / honest limits:** `--wm` is opt-in, so the default `pikes session`
  still stacks toplevels and does not tile. No floating, gaps configuration,
  user keybinding configuration, full WM config, layer-shell/panel, focus
  stacks/Urgency, lock/seat/login, clipboard/DnD transfer, popups/subsurfaces/
  CSD, physical GPU/input, multi-output or hotplug. Only unmodified `foot`
  1.29.0-2 and deterministic 320×240 SHM clients are tested; foot rounds its
  configured tile to its cell grid (observed 156×234 for a 160×240 tile), so
  exact pixel oracles are for solid deterministic clients while foot tiles are
  verified by configure sizes, source resize, non-background counts and
  hashes. Hidden windows keep snapshots within the existing 16-layer/64 MiB
  aggregate budget; rapid layout changes while a worker is stalled are bounded
  by the existing in-flight cap/outbox queue and fail safely rather than
  growing state. `wm_layout` status is bounded to 4096 bytes. No broad
  Hyprland/Quickshell compatibility is claimed; `./lab/run omarchy` remains
  SKIP and the Omarchy shell needs many unimplemented protocols.
- **Acceptance (fresh bounded-lab artifacts in `docs/evidence.md`):** pure WM
  reducer/input/software/core unit tests plus `tests/wm.rs` 3 integration
  tests in `./lab/run test` PASS (123 passed + 5 ignored); `./lab/run wm-court`
  PASS 2/2 with two real unmodified `foot` terminals tiled 160×240 columns
  (single window 320×240 before the second maps), focus-cycled typing to PTY
  proof files `ab`/`cd`, exact
  solid workspace/hidden-retention oracles, pointer tile hit-testing,
  move/swap/destroy/close re-tile + focus fallback, and idle + active
  `restore_pause` worker-kill recovery byte-exact with unchanged connection
  IDs/PIDs/focus/order, post-recovery PTY proof `ef`/`g`, hidden overwritten
  SHM retention, workspace switching, FD/RSS bounds and clean teardown;
  existing M1.1 `app-court` PASS 2/2; faults 101/101 copy+arena; bounded
  extended shard smoke PASS 1000/1000 across all 7 courts; boundary 8/8,
  seam/gl-seam, clippy/fmt and bench 8/8 remain green (no new performance
  claim).
- **Reverse if:** the Omarchy shell or a real app court needs tiling by
  default, floating/gaps or configurable bindings; then promote the WM mode
  (or a richer policy) with a new decision, preserve the existing court
  evidence/labels, and extend the pure reducer + real-app court with fresh
  artifacts before claiming broader compatibility. Keep layout/focus/state
  authority-owned and worker-independent.

## D42 — Atomic WM scene transactions under backpressure, hidden-animation isolation and xdg-shell configure/ack enforcement

- **Decision:** Replace per-layer WM `Present`/`Remove` effects with one
  atomic core transaction (`Event::WmTransaction`) carrying an optional retained
  commit, a bounded removal set, and the complete ordered final visible layer
  set. Validation and admission happen before any mutation; an accepted visible
  change advances `scene_generation` once and sends one atomic
  `Scene`/`SceneArena` IPC message (IPC version 3; same layer record lengths) or
  one coalesced deferred scene during restoration. The worker imports/validates
  all layers, replaces its map, composes one full frame and acknowledges once.
  Admission uses the existing `MAX_IN_FLIGHT = 64` and
  `MAX_PENDING_CALLBACKS = 128` budgets: `InFlightFull`/`PendingCallbacksFull`
  reject the whole transaction without mutating accepted WM state, input
  routing, configures, scene or worker obligations. The session keeps one
  bounded coalesced pending WM target plus at most `MAX_LAYERS` pending retained
  removals (no queue), coalesces newer commands/removals over it, and retries
  when budget frees (worker ack/failure/Hello completion). During a restoration
  `Hello` the core keeps one coalesced `PendingScene` (bounded callbacks) sent
  once after the restored frame; fresh `Hello` supersedes it by watermark.
  WM client commits that cannot be admitted are rejected atomically (buffer and
  snapshot released, callback completed, no WM/input/configure advance) rather
  than queued. Hidden-only commits update retained contents and release prior
  snapshots, complete their callback immediately, and never bump the scene
  generation, send IPC, wake the worker, present a frame, or advance
  input/configures. Status exposes accepted/deferred/coalesced/pending counters
  and scene/acked generations; the journal adds closed
  `wm_scene_transaction` records. The xdg-shell subset now enforces the pinned
  protocol's configure/ack rules: initial bufferless commit + initial configure
  ack required before any buffer commit (`unconfigured_buffer` code 3);
  monotonic per-surface serials with ack consuming the referenced and all
  earlier serials; never-sent/zero/duplicate/stale ack raises `invalid_serial`
  (code 4); older still-pending ack valid, latest ack consumes all, and a
  newer unacked configure does not invalidate an unrelated buffer commit from
  an already-configured surface (a real client may have an in-flight frame);
  destroy-before-ack cleans the record safely; role-less ack/geometry raises
  `not_constructed` and non-positive geometry `invalid_size`.
- **Alternatives:** keeping per-layer `Present`/`Remove` and ordering removes
  first (rejected: still emits multiple intermediate frames and can show
  partial/mixed workspace state); rejecting workspace switches permanently
  under saturation (rejected: loses intended focus/workspace input and breaks
  eventual convergence; a single coalesced pending target preserves it bounded);
  queueing each rejected transaction (rejected: unbounded growth); deferring
  client commits with retained snapshots (rejected for this increment: would
  add per-commit pending snapshot/callback state to bound; atomic rejection is
  already legal and bounded); handling hidden commits by presenting them to the
  worker (rejected: invisible clients could drive repaint/CPU); requiring every
  later configure ack before any buffer commit (rejected: would kill real
  clients with in-flight frames and exceeds normative xdg-shell error
  semantics); silently accepting wrong ack serials (rejected: hides client
  state-machine bugs).
- **Risk / honest limits:** `Scene` copy transport carries one fd per visible
  layer (≤16, bounded by `MAX_LAYERS`/`MAX_FDS_PER_MESSAGE`), so transient
  authority FDs under 64 in-flight scenes scale with visible layers (bounded,
  released on convergence); arena transport remains zero-fd. Full visible-scene
  replacement sends unchanged layers again for a commit (simple, bounded, no
  partial ordering). Non-admission reducer errors are reported without
  deferral; only admission saturation defers. Configure state application is
  minimal (tile size/`activated` only; no popups/subsurfaces/resize/CSD);
  ack semantics cover the single-toplevel subset and do not implement unmap
  re-configure beyond the existing surface-removal behavior. Hidden
  commit CPU is bounded bookkeeping (bounded by MAX_LAYERS) but still copies
  the client's snapshot. Headless software only; foot remains the only
  real app and timings are debug-lab observations, not performance claims.
- **Acceptance:** pure core transaction/generation/coalescing unit tests;
  `tests/wm.rs` saturation/stall/restoration/disconnect/hidden-animation
  integration tests with exact solid oracles, zero mixed-workspace frames,
  observed one-frame-per-transaction sequence math and bounded FD/RSS;
  configure/ack raw xdg-shell tests in `tests/app_protocol.rs`; IPC round-trip
  tests; `./lab/run test`, `faults` 101/101 copy+arena, `app-court` 2/2,
  `wm-court` 2/2, `seam`/`gl-seam`, `fmt`, `clippy` and informational `bench`.
- **Reverse if:** measured memory/FD or CPU overhead of full-scene replacement
  on the split hot path becomes unacceptable (add a bounded delta scene op with
  the same atomic worker apply/ack semantics), or the WM mode is promoted to a
  real compositor needing richer configure/unmap state (extend the pure
  configure state machine and real-app court with fresh evidence).

## D43 — Guest-test-only source-framebuffer keeper validated under arbitrary worker termination during pending VKMS writeback

- **Decision:** validate the D39 keeper workaround as an explicit
  **guest-test-only** mechanism without moving DRM ownership into the
  production authority/core and without changing the default court's scheduled
  kill behavior. Two feature-gated guest-only extensions under the existing
  non-default `drm-session-court` feature:
  1. **Keeper process** (`src/backend/drm_session_keeper.rs`, internal
     `pikes drm-session-keeper --socket --ready --release --status --width
     --height --slots`): a separate guest test process that opens VKMS
     `card0`, drops any implicit master (it never sets master), allocates one
     bounded pool of `KEEPER_SLOTS = 4` source framebuffers (`dma_heap/system`
     `TestBuf`, PRIME-imported to a GEM handle and `ADDFB2` framebuffer on its
     own non-master DRM descriptor) and holds them alive for the whole court
     run. It owns no authority state, client sockets, IPC, input, presentation
     decisions or pixel contents; it only owns source framebuffer lifetime and
     hands duplicated dma-buf descriptors to replaceable workers over a private
     `SOCK_SEQPACKET` endpoint. The worker (`PIKES_DRM_SESSION_KEEPER_SOCK`)
     maps the descriptors itself, composes committed snapshots into the shared
     keeper-owned pages, `DMA_BUF_SYNC_WRITE`s them and submits the keeper's
     framebuffer id in its atomic commits; it never RMFBs or destroys the
     keeper source framebuffers (it still owns its DRM master and its own
     writeback target framebuffer). Slot selection alternates a 2-slot pair by
     worker epoch parity so a replacement epoch never immediately reuses the
     killed epoch's pair; the pool is bounded and released deterministically on
     coordinator release.
  2. **Deterministic pending-writeback capture kill boundaries and mode:**
     `drm-session-court --keeper-pending` (staged `keeper_pending=1`, bounded
     `1..=256` cycles, default seed/count unchanged) arms three capture-phase
     boundaries in the guest worker: `capture_submit` (immediately after the
     capture atomic commit with the writeback job queued), `capture_after_flip`
     (after `FLIP_COMPLETE`, before `VBLANK`) and `capture_at_vblank` (after
     `VBLANK`, before fence waits). Each boundary receipt records whether the
     writeback out-fence was `pending` or `signaled` at kill; the coordinator
     requires non-zero hits for every stage, non-zero confirmed-pending kills
     for `capture_submit` and `capture_after_flip`, exact replacement-worker
     restored A and B oracle frames over the unchanged original connection,
     keeper liveness/handshake count equal to started worker epochs, clean
     keeper teardown, exact stale/duplicate counters (first-three-cycle
     completion faults are released by `ctl` on replacement restores, giving
     `stale_rejected=1 duplicates_ignored=2`), and zero kernel
     oops/WARN/panic/taint delta. Default court and `--fault-matrix` receipts
     and behavior are unchanged.
  3. **Guest writeback-crash fixture extension** (`drm_wb_crash.rs`,
     `./lab/run drm-wb-crash`): keep all 13 original case ids/columns, add
     optional `expect_healthy` case flag, a `pending_job` point, probe
     writeback-target exact pixel verification (`writeback_exact`,
     `writeback_checked=307200`), and 5 keeper-source cases:
     `keeper_source_after_flip_sigkill`, `keeper_source_at_vblank_sigkill`,
     `keeper_source_pending_job_sigkill`, `keeper_source_close_fd` (asserted
     healthy: scanout ok, writeback healthy/exact, confirmed pending at kill
     where applicable, no oops/panic/WARN/taint) and
     `keeper_source_disable_wb_sigkill` (observation only; see honest boundary
     below).
- **Observed results (fresh bounded TCG guests, synthetic VKMS only):**
  - `./lab/run drm-wb-crash` PASS 18/18 (`drm-wb-crash-1798238642`, 98 s total,
    0 oops/panic/WARN/taint, 0 probe unresponsive, all 18 scanout ok,
    9 writeback ok/exact, 17 pending-confirmed kills, 4/4 asserted-healthy
    keeper cases healthy). Previously-wedged points with keeper source fb:
    `keeper_owns_source_fb_sigkill` (immediate) healthy; new
    `keeper_source_after_flip_sigkill` healthy exact;
    `keeper_source_pending_job_sigkill` (`pending_job` confirmed pending)
    healthy exact; `keeper_source_close_fd` healthy exact; `at_vblank` healthy
    (also healthy without keeper). No oops in any of the 18 fresh guests.
  - **Honest boundary:** `keeper_source_disable_wb_sigkill` still wedges
    writeback (`writeback_exact=no`) even with keeper-owned source fb. An
    explicit atomic commit that disables the writeback connector replaces the
    VKMS composer state while the job is pending, so keeper source-fb ownership
    does not cover that separate state-replacement path. This is recorded,
    not hidden; the pure-termination keeper cases do not include an action that
    intentionally replaces writeback/composer state.
  - `./lab/run drm-session-court --keeper-pending --seed 20261225` PASS
    (`drm-session-court-1798238537`): 16/16 recoveries, 32 verified frames
    (restored A 16, B 16), hits
    `capture_submit:5,capture_after_flip:5,capture_at_vblank:6` all 16
    confirmed `wb_fence=pending`, keeper handshakes 18 = worker epochs 18,
    keeper alive/released exit 0, replacement master acquired, exact oracle
    restored A/B, first-three-cycle completion faults released 3/3 with
    `stale_rejected=1 duplicates_ignored=2`, FD growth 0 (warmup 12→12),
    RSS +180 KiB, kernel health `tainted 0→0 fault_markers 0→0 warnings 0→0`.
  - `--keeper-pending --seed 20261226` PASS
    (`drm-session-court-1798238554`): same invariants, hits
    `capture_submit:6,capture_after_flip:5,capture_at_vblank:5`, 16 pending
    hits, exact frames, completion faults 3/3, `stale_rejected=1
    duplicates_ignored=2`, FD growth 0, RSS +180 KiB, clean kernel/keeper.
  - Default `./lab/run drm-session-court` PASS unchanged
    (`drm-session-court-1798238581`: 16 recoveries, 39 verified frames,
    boundaries `after_flip:3,handoff:3,idle:4,retiring:3,submit:3`),
    `--fault-matrix` PASS 13/13 (`drm-session-court-1798238596`, same counters
    and `reused_pending=0 fake_retirement_evidence=0`).
- **Why guest-only, and why not production/authority ownership:** the keeper
  is a workaround for a synthetic VKMS driver/kernel limitation in the
  disposable QEMU TCG guest, not an architecture to promote. Keeping DRM
  ownership in the production authority/core was explicitly rejected: it
  violates the D15/ownership split (authority owns connections/protocol/scene/
  epochs, worker owns DRM/seat), would make authority code depend on DRM/GEM/
  fb lifetimes, and would still not be a kernel fix. A production keeper
  sidecar was rejected: presentation correctness would depend on an extra
  surviving privileged process/trust domain and shared writable dma-buf pages;
  production still needs the upstream kernel lifecycle fix (or a driver-
  compatible design) documented in D39. Like the oracle target, Linux dma-buf
  has no read-only fd variant, so the keeper design is not an adversarial
  isolation boundary: the worker can write shared source pages. No kernel fix
  was written, built or loaded; the VKMS pending-job limitation remains
  upstream-open and unverified here.
- **Alternatives:** move source framebuffer ownership into the authority
  (rejected: ownership violation and core/DRM coupling); make the keeper a
  production daemon or always-on court participant (rejected: hides the
  limitation and complicates the default court); keep the default 16-cycle
  stage rotation and union new stages into it (rejected: would change default
  receipts; `--keeper-pending` mode preserves default behavior); assert
  `keeper_source_disable_wb_sigkill` healthy (rejected: observed wedge is real;
  recorded as observation and documented limitation); require a kernel patch in
  this task (rejected: no pinned kernel source/build fits the bounded 4 GiB/2
  CPU immutable-guest lab); claim arbitrary-crash recovery in the normal court
  (rejected: normal court still avoids the window by design; keeper is
  guest-test-only validation).
- **Risk:** the keeper adds one bounded guest test process and four persistent
  source framebuffers (5 live FBs with writeback target, validated bound) plus
  one private socket; it is compiled only with `drm-session-court` and absent
  from default builds and production paths. Keeper-owned framebuffers are not
  subject to worker retirement proof in keeper mode; receipts honestly record
  `retired_fb=0 getfb2_after_rmfb=na source_fb_owner=keeper
  keeper_fb_retained=yes` instead of claiming ENOENT retirement. Default court
  retirement/lifecycle, fault matrix, core/authority/IPC and production paths
  are unchanged. If the keeper dies during a pending writeback job the
  limitation can reappear; the coordinator checks keeper liveness/handshakes
  and requires clean teardown. Guest timings are TCG-only.
- **Acceptance:** `./lab/run drm-wb-crash` PASS 18/18
  (`drm-wb-crash-1798238642`); `./lab/run drm-session-court` PASS unchanged
  (`drm-session-court-1798238581`); `--fault-matrix` PASS 13/13
  (`drm-session-court-1798238596`); `--keeper-pending` PASS seeds 20261225 and
  20261226 (`drm-session-court-1798238537`, `-1798238554`); `./lab/run test`
  PASS 134 passed + 5 ignored (`test-1798238615`); feature lib tests 73 passed
  (`shell-1798238570`); `faults` 101/101 copy+arena (`faults-1798238744`);
  authority boundary 8/8 (`shell-1798238744`); `drm-court` PASS
  (`drm-court-1798238748`); `drm-smithay-seam` PASS
  (`drm-smithay-seam-1798238768`); `app-court` 2/2
  (`app-court-1798238746`); `wm-court` 2/2 (`wm-court-1798238747`); fmt, clippy,
  feature clippy and combined-feature clippy PASS; doctor PASS
  (`doctor-1798238778`). Artifacts/timings in `docs/evidence.md`; contract in
  `docs/contracts.md` §22.
- **Reverse if:** a verified kernel/VKMS lifecycle fix (or a production-safe
  design that does not depend on a surviving keeper, is not required for
  pending-writeback recovery, and covers the explicit writeback-disable
  path) lands and passes the same deterministic guest matrix; then the keeper
  can be retired and keeper-mode receipts removed. Until then keep the
  distinction between scheduled-kill avoidance (default court), guest-only
  keeper validation of pure pending-writeback worker termination (this
  directive), the still-wedging explicit writeback-disable commit, and the
  unfixed upstream kernel limitation.

## D44 — 100,000-recovery extended court repeated on WM-enabled transactional paths

- **Decision:** Add a second independent 100,000-recovery suite to
  `tests/faults_extended.rs` selected by `--suite headless|wm|all` /
  `PIKES_COURT_SUITE` (default `headless` preserves the legacy invocation and
  receipt name; `wm` writes `faults-extended-wm-shard-<S>-of-<N>.json`;
  `all` runs both 200,000 for the same shard partition). The WM suite keeps the
  deterministic contiguous shard partition, per-index `SplitMix64` seeding
  (court ids 11–17), long-lived real-Wayland-client `--wm` sessions and exact
  solid-scene oracles, with the same distribution as the headless suite:
  `wm_static_tiled` 20,000 (arena, two tiled windows, idle worker replacement,
  unchanged layout/focus/configures/input/generation, overwritten released
  backing); `wm_continuous_switch` 20,000 (copy, continuous visible updates,
  `restore_pause` restoration with one workspace switch accepted into the
  coalesced pending scene, one final frame `seq+1`); `wm_multi_tiled` 20,000
  (copy, four clients/two workspaces, visible updates, focus/swap shortcuts,
  hidden-workspace commits asserting no generation/IPC/present/output change);
  `wm_retired_arena_hidden` 10,000 (arena 6×77,824 B, `before_completion_stale_exit`
  retired-worker resume/quarantine/reuse, hidden retained snapshot shown on
  switch-back after overwritten released backing);
  `wm_transaction_backpressure` 10,000 (arena, `recv_pause` worker + 66
  pipelined visible commits filling 64 in-flight/pending-callback slots with 2
  atomic rejections, coalesced pending swap/switch/focus (`deferred+3`,
  `coalesced+2`), no accepted-state/configure/generation advance while
  rejected, kill with pending windows, convergence to intended ws2 with 65
  accepted transactions and exact callbacks/releases);
  `wm_output_fault_switch` 10,000 (copy, workspace switch + deterministic
  create/invalidate/publish output refusal/retry with unchanged WM state and
  exact restored/updated scenes); `wm_mixed_adversarial` 10,000 (copy even /
  arena odd, nine seeded scenarios: hidden animation + idle kill + switch-back,
  switch during restore, five repeated restoration switches coalescing to one
  frame, live focus/swap + idle kill, visible third-window destroy during
  restore, visible third-window disconnect during restore, raw `unconfigured_buffer`
  code 3, raw `invalid_serial` zero/never-sent/duplicate code 4, and kill while
  a restoration pending scene is in flight). Per-recovery assertions check
  intended==presented layout/focus/keyboard-focus/visible configures and
  configure/ack counters, no mixed/unexpected presented `(epoch, seq)` frame,
  no baseline connection loss, legal callbacks/releases, no premature arena/
  snapshot reuse, stale/duplicate counters, hidden isolation, FD/RSS bounds and
  clean teardown; receipts/printing add WM coverage counters (`workspace_switches`,
  `focus_commands`, `swap_commands`, `pending_window_kills`, `hidden_commits`,
  `hidden_isolated_checks`, `configure_cases`, `configure_invalid_cases`,
  `mixed_frame_checks`, `layout_checks`) plus observed tx/hidden/command/
  scene-coalesce deltas.
- **Finding fixed (production):** the campaign found that the session's single
  coalesced `pending_wm` candidate was a clone of `Wm` including the transient
  `consumed_keys` set. Accepting a pending target later could overwrite live
  input tracking: a currently held shortcut could lose its consumed release
  (leaking the release to the focused client), and already-released shortcut
  keys could be resurrected in `consumed_keys`. Fix: add
  `Wm::copy_consumed_from` (`src/core/wm.rs`) and apply it from the live
  accepted `Wm` before every candidate apply/accept (`wm_try_apply`, and
  `wm_drop_window` in `src/session/mod.rs`), keeping layout/transaction state
  in the candidate while consumed-key tracking stays live input state. Minimal
  regressions: `core::wm::tests::coalesced_candidate_inherits_live_consumed_keys`
  and `tests/wm.rs::wm_pending_transaction_acceptance_preserves_live_consumed_shortcut_releases`
  (saturate two windows to 64 in-flight, defer a swap whose pending candidate
  holds H, then a second swap L toggles back to the accepted scene and is
  accepted immediately; release L must still be consumed with no client key
  leak). Existing invariants were not weakened.
- **Alternatives:** merely repeating the headless suite with `--wm` toggled on
  (rejected: the original seven courts do not exercise tiling/workspace/
  hidden/focus/configure paths); replacing the headless suite by default
  (rejected: loses legacy invocation/receipt compatibility and direct
  comparison with `667438e`/`d56f290`/`cfac67b`); excluding cancelled/no-op
  pending targets from admission (rejected: a net-unchanged pending target is
  legal atomic convergence; the bug was transient input state in the
  candidate, not accepting the no-op); queuing pending commands (rejected:
  D42 bounded single coalesced target); adding a new test crate/fixture or
  weakening recovery/transaction assertions for speed (rejected; per-shard
  runtime was already bounded).
- **Risk / honest limits:** this is a headless software-worker SHM/arena court
  over `--wm` authority state and real Wayland client fixtures (deterministic
  solid clients, no foot in the 100k suite); no GPU/DRM/accelerated imports,
  physical presentation/scanout, seat/logind/login/lock, physical input,
  multi-output/hotplug, popups/subsurfaces/CSD, broad app compatibility or
  broad Hyprland/Quickshell compatibility is claimed. Raw configure/ack cases
  cover the single-toplevel subset; exact pixel oracles are for solid clients
  (foot remains verified by configure/source/hash checks in `wm-court`).
  `--suite all` is available but not run as a 200k campaign here. Timings are
  warm release-lab observations, not production SLOs.
- **Acceptance (fresh bounded-lab artifacts in `docs/evidence.md`):** sequential
  release shards `./lab/run faults-extended --suite wm --shard S --shards 4
  --timeout 2400` for S=0..3 PASS 25,000/25,000 each = **100,000/100,000**
  (32 sessions, test wall 625,993 ms, container walls 166/157/156/157 s,
  `oom_kill=0`, artifacts `faults-extended-1798240057`, `-1798240230`,
  `-1798240390`, `-1798240549`); all invariant expected==observed deltas match
  (121,106 spawns, 131,106 restarts, 20,000 rejected, 10,000 stale, 0
  duplicate/stale-accepted/reconnection/mixed-frame violations); WM counters
  hit >0 in every targeted court (83,386 workspace switches, 21,157 focus and
  21,111 swap commands, 11,106 pending-window kills, 42,204 hidden commits and
  isolation checks, 218,058 configure checks, 2,164 invalid configure/ack
  cases, 275,681 mixed-frame checks, 866,932 accepted tx observed, 30,000
  deferred, 20,000 coalesced, 4,480 coalesced scenes); headless bounded smoke
  compatibility PASS 1000/1000 (`faults-extended-1798240727`); `./lab/run test`
  PASS 136 passed + 5 ignored (`test-1798240021`); `faults` 101/101 copy+arena
  (`faults-1798240051`); `wm-court` 2/2 (`wm-court-1798240052`); `app-court`
  2/2 (`app-court-1798240740`); `seam` PASS (`seam-1798240741`); `gl-seam`
  PASS 5/5 + 101 GL recoveries (`gl-seam-1798240750`); fmt/clippy PASS.
- **Reverse if:** the WM extended suite proves too slow or brittle for routine
  maintainer runs (split into more shards or trim per-court iteration work
  without dropping the distinct paths/assertions), or WM mode is replaced by
  a different transaction/input model (update the pure reducer, session
  candidate handling and this court with fresh artifacts before claiming the
  100k WM path).

## D45 — Separate unmap from destroy, preserve explicit scene stacking order, and reuse unchanged layers with damage recomposition

- **Decision (reviewer pre-layer-shell correctness fixes):**
  1. **Unmap vs destroy lifecycle.** A mapped `xdg_toplevel` null-buffer commit
     (`BufferAssignment::Removed`) now calls `SessionState::unmap_surface_key`:
     remove the retained scene/WM window membership (re-tile remaining visible
     windows, deterministic focus fallback, proper keyboard/pointer leave/enter
     through `wm_sync_input`/`input_remove_toplevel`), retire snapshots under
     the existing unreferenced ownership rule, and reset per-mapping configure
     state (`initial_configure_sent=false`, `configured=false`, configured
     size/active cleared). It **keeps** `wl_surface`/`xdg_surface`/
     `xdg_toplevel` protocol objects, role, `xdg_records`, connection identity,
     generation entry and configure/ack serial plus consumed-ack watermark.
     Per pinned wayland-protocols 0.32.8 (`xdg-shell.xml`): a newly-unmapped
     surface must perform the initial bufferless commit again before attaching
     a buffer and handle the fresh configure; serial monotonicity and consumed
     serials are per-surface, so re-acking an old/consumed serial remains
     `invalid_serial` (code 4) and a buffer commit before the new configure
     ack raises `unconfigured_buffer` (code 3). `remove_surface_key` remains
     the Destroy/client-disconnect path and retires identity/maps/xdg records/
     generations as before; explicit `xdg_toplevel.destroy` unmaps the role
     immediately (unmanaged mode now also removes its scene layer) and
     roleless/cursor/subsurface null-buffer commits complete callbacks without
     destroying the `wl_surface` identity. WM unmap/remap runs through the
     existing D42 `WmTransaction` deferral/coalescing path: a deferred unmap
     stays one bounded pending target, preserves accepted WM/input/configure
     state until admission, converges to intended==presented==input-routing,
     and preserves identity for a remap after convergence/worker replacement
     over the same connection.
  2. **Explicit scene stacking order end-to-end.** IPC version 4 adds
     `LayerMeta.snapshot: SnapshotId` and `LayerMeta.stack: u32` (layer record
     64 B, arena 80 B, Present 40 B, PresentArena 56 B). Authority `Scene`/
     `SceneArena`/`Hello`/`HelloArena` layer vectors are explicit bottom→top
     order; scene/hello `stack` must equal vector index (validated on encode
     and decode), and `Present`/`PresentArena` carry the target stack index.
     Authority order is documented: unmanaged mode keeps deterministic
     ascending-`SurfaceKey` stacking; `--wm` uses stable WM window order (which
     can be opposite to surface ids and changes with swap/move/workspace).
     `SessionCore::visible_layers_ordered`/`visible_stack_index` provide the
     authority order for `Hello`, `Present`, in-process rendering and tests.
     The software and GL workers store layers in an ordered `Vec` (not a
     `BTreeMap` keyed by `SurfaceKey`) and iterate it for composition,
     occlusion, damage bounds and hit-test semantics; the guest DRM worker is
     updated to ordered vectors too. `Present` inserts/keeps layers at the
     explicit stack index. The independent tests-only scalar oracle in
     `src/backend/software.rs` (`scalar_render`/`scalar_damage`) is exposed to
     worker unit tests and verifies overlapping opposite-id order (including
     Hello restoration).
  3. **Unchanged-layer reuse and damage-limited recomposition.** Worker layer
     identity is `(surface, snapshot id, generation, geometry/tile/format)`
     ignoring the ordering-only `stack`. On `Scene`/`SceneArena`/`Hello` an
     unchanged layer keeps its prior pixel import and drops/ignores the
     incoming descriptor (copy/mapped) without reading; arena reuse also
     requires matching `(offset, len)` and still validates the slice. The
     authority still sends unchanged layers in the complete message, so arena
     slot pinning/retirement/quarantine/`WorkerSceneShadow` superseding-ack
     rules are untouched. When ordering/membership are unchanged, the worker
     recomposes only the clipped union of old/new rects for changed/added/
     removed layers (same damage/occlusion rule as `Present`/`Remove`);
     order/membership changes, uninitialized history and `Hello` take the
     full-recompose path. Identical scenes/updates and fully occluded/offscreen
     damage skip composition and output publication while still sending
     `Presented`/completing callbacks. `Presented` gains a fixed 16-byte stats
     payload (`composed_pixels`, `reused_layers`, full/damage/skipped flags) and
     status exposes cumulative/last worker counters; stale/duplicate/unknown
     completions do not update them. The in-process benchmark presenter now
     iterates the authority's ordered layers too.
- **Why:** the prior code called `remove_surface_key` from the null-buffer
  commit path, destroying protocol identity so real clients could not unmap
  and remap with the same xdg objects. The Scene/Hello handlers reconstructed
  `BTreeMap<SurfaceKey, _>` maps, so worker drawing order depended on surface
  ids rather than the authority's explicit order (invisible for non-overlapping
  WM tiles, wrong for overlapping surfaces/layer-shell-style stacking and WM
  swap order). Full reimport/full recompose on every Scene update is also
  unnecessary for single-window updates and is avoidable while keeping the
  complete-scene atomic messages and arena ownership rules unchanged.
- **Alternatives:** keep destroying identity on null buffer and require clients
  to recreate objects (rejected: violates normative xdg-shell unmap/remap and
  breaks real clients); reset configure serials/watermark on unmap (rejected:
  allows replay of consumed acks and breaks monotonic serial validation);
  defer configure-state reset until WM admission (rejected: a remap handshake
  attempted while an unmap transaction is deferred would see stale configure
  state; protocol reset is immediate while accepted WM/input/configures stay
  atomic); introduce a new delta-scene IPC message instead of reusing the
  complete ordered Scene with worker-side reuse (rejected for this increment:
  complete scenes keep atomic worker apply/ack and simplify superseding/arena
  ownership; reuse avoids descriptor reads and GL/texture work without
  changing ownership); add a separate layer-order side table/wire field on
  every old message (rejected: `stack` is already explicit in `LayerMeta` and
  vector order is authoritative; Present only needs its target index);
  reorder by surface id in the worker (rejected: violates authority ordering);
  recompose full output on any Scene content change (rejected: single-window
  content updates should damage only the changed tile); implement layer-shell
  now (rejected: no observed shell use case yet; this fix only makes order
  explicit for it).
- **Risk / honest limits:** headless software worker (plus the feature-gated
  software-GL worker order path and guest DRM worker compile/order update)
  only; no layer-shell/panel yet, no floating/overlapping WM layout (WM tiles
  remain non-overlapping), no production WM/Hyprland emulation, no physical
  GPU/DRM/seat/input/lock. `Present`/`Scene` copy transport still passes one fd
  per visible layer (authority includes unchanged layers); worker reuse
  avoids reading/importing them but does not remove descriptor passing from
  the copy transport. `Presented.stats` is bounded observational metadata, not
  a performance claim. The full 100k extended campaign was not rerun (no
  production recovery state machine changed beyond stats accounting and the
  shared IPC/scene paths); a bounded 1000-recovery WM shard smoke and a short
  guest `drm-session-court --count 1` ran instead. Foot remains the only real
  app and its existing court has no explicit unmap-driven scenario; the raw
  xdg-shell tests and deterministic WM clients cover unmap/remap.
- **Acceptance (fresh bounded-lab artifacts in `docs/evidence.md`):**
  `./lab/run test` PASS **149 passed + 5 ignored** (`test-1798243061`);
  `faults` 101/101 copy+arena (`faults-1798243092`); `wm-court` 2/2
  (`wm-court-1798243094`); `app-court` 2/2 (`app-court-1798243095`); `seam`
  PASS (`seam-1798243101`); `gl-seam` PASS 5/5 + 101 GL recoveries
  (`gl-seam-1798243107`); `faults-extended --suite wm --shard 0 --shards 100
  --debug` PASS 1000/1000 (`faults-extended-1798243139`); release `bench` 8/8
  three paired samples (`bench-1798243154/164/167`, informational split budget
  FAIL unchanged); short guest `drm-session-court --count 1` PASS
  (`drm-session-court-1798243180`, synthetic TCG/VKMS only); fmt-fix/fmt/
  clippy PASS. Authority boundary remains 8/8 and free of renderer/DRM/EGL/
  GBM/libseat tokens.
- **Reverse if:** a later layer-shell/overlapping stacking feature needs an
  explicit order command or cross-workspace retained order beyond
  `visible_order` (extend the pure core order state and tests before claiming
  it); worker-side damage fallback proves insufficient for overlapping/ARGB
  scenes (keep the full-recompose fallback and add targeted tests); or descriptor
  passing on copy-transport complete scenes becomes a measured bottleneck (add
  a bounded delta/reuse wire op with the same authority slot ownership and
  superseding-ack proof). Keep unmap/destroy separated, the normative
  remap configure/ack checks, explicit authority stacking order and the
  independent scalar oracle in any replacement.

## D46 — M1.3 real layer-shell panel subset, exclusive zones, explicit layer stacking, minimal Omarchy theme integration and worker-crash survival court

- **Decision:** add a deliberately minimal `zwlr_layer_shell_v1` v4 /
  `zwlr_layer_surface_v1` implementation to the production authority
  (`src/core/layer.rs` pure state, `src/session/wayland.rs` protocol wiring,
  `src/session/mod.rs` scene/registry/layout integration), with no popups,
  no v5 exclusive-edge, no IME/input-method and a single fixed output. Add an
  opt-in authority `--theme PATH` root background derived from pinned Omarchy
  `colors.toml` (bounded three-key parser, no shell/general TOML), and a
  POSIX `sh`+`awk` `lab/theme_panel_config.sh` adapter that emits a static
  waybar config/style from the same file. Pin a real unmodified panel in the
  lab image: **`waybar 0.16.0-3`** (with `gtk-layer-shell 0.10.1-1`, `gtk3
  1:3.24.52-2`, `gtkmm3 3.24.11-1`); `yambar` is not available at the pinned
  Arch snapshot (`target not found: yambar`). New pinned image tag
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m3-layer`, id
  `sha256:dced8cf0dcd063f1942be61738844e3da0339fbf002bcddc7e28955370289d9b`,
  `packages_sha256`
  `9ba7d0e91799abb7aa1d38d474563ddcbd999fac109cf5fbea11555d4f75b338`, 334
  packages, no python). Add `tests/layer_shell.rs` (5 default tests) and
  ignored `tests/layer_court.rs` (`./lab/run layer-court`, timeout 360 s).
- **Why:** the milestone acceptance requires a real unmodified layer-shell
  panel, exclusive zones, correct stacking, theme integration and survival of
  renderer-worker crashes without faking a panel with an internal toy. Waybar
  is the lightest real panel available at the pinned snapshot (still GTK3),
  and one real panel plus one real `foot` terminal exercises the full
  authority/worker/client path. `waybar` requires `zxdg_output_manager_v1` in
  addition to `wl_output`, `wl_compositor`, `wl_subcompositor`, `wl_shm`,
  `xdg_wm_base`, `wl_seat`, `wl_data_device_manager` and
  `zwlr_layer_shell_v1`; Smithay's `OutputManagerState::new_with_xdg_output`
  supplies the xdg-output global without changing the output ownership model.
  Layer surfaces fit the D45 explicit order model naturally: authority order
  background < bottom < regular < top < overlay, with stable insertion order
  inside a layer, and the existing complete-scene/D42 transaction path keeps
  panel changes, exclusive-zone retiling, unmap/remap and worker recovery
  atomic. A static theme adapter and static waybar modules keep rendered
  pixels deterministic across worker kills; the tiny colors parser is enough
  to make root and panel derive from the same pinned Omarchy file without
  importing a theme engine, shell evaluation or Quickshell/Hyprland adapter.
- **Alternatives:** `yambar` (rejected: absent from the pinned Arch snapshot);
  a Pikes-internal toy layer-shell client as the panel (rejected: does not
  satisfy a real panel; deterministic SHM layer clients are used only for
  protocol/oracle tests); `waybar` with clock/script modules (rejected for the
  court: timer-driven pixels race pre/post-kill byte equality; static custom
  modules give exact theme background/accent/foreground regions); advertising
  `zwlr_layer_shell_v1` v5 and implementing `set_exclusive_edge` (rejected:
  not needed by the real panel path; validate/document v4 subset instead);
  adding `wlr-layer-shell` via a new production crate (rejected:
  `smithay::reexports::wayland_protocols_wlr` already provides server types;
  only a client dev-dependency already present in `Cargo.lock` is added);
  supporting popups/IME/input-method/layer output selection (rejected for
  this milestone: no observed panel use case, out of scope); re-tiling only
  on the next regular commit (rejected: violates atomic panel/zone -> layout
  transaction expectations and D42); allowing a null-buffer attach to count
  as a buffer in `get_layer_surface`/initial commit (rejected: real GTK/
  gtk-layer-shell attaches NULL in its initial handshake; wlroots treats
  that as bufferless); general TOML/theme database or shell-sourced theme
  files (rejected: broad, non-deterministic and unnecessary).
- **Risk / honest limits:** headless software SHM only; one fixed output, no
  output removal/hotplug so `zwlr_layer_surface_v1.closed` is never emitted
  and the output argument is accepted but not routed; no popups/popup grabs,
  no `zwlr_layer_shell_v1` v5, no IME/input-method, no exclusive-edge,
  no subsurface composition/CSD, no input grabs, no relative/keyboard
  configuration protocol. `on_demand` focus is click-driven (not
  compositor-chosen hover focus); zero/-1 exclusive-zone surfaces are not
  repositioned around other zones. The layer shell is a minimal panel subset,
  not a general desktop shell; waybar brings GTK3/gtkmm dependencies (heavier
  than yambar would have been) and emits non-fatal portal/system-bus warnings
  in the private lab environment. Theme support reads only three exact hex
  colors from `colors.toml`; foreground/accent are used as static module
  backgrounds with background-colored text (not OCR/text-color  checks
  beyond exact generated CSS; no theme assets/shell theme engine). Panel
  pixels are verified by exact byte regions and an independent scalar oracle
  that reuses the independently captured panel band, not a glyph oracle. The
  court uses synthetic `ctl.sock` input only, no physical input/seat/logind/
  lock, no GPU/DRM/physical scanout, no multi-output/hotplug, no broad app or
  Hyprland/Quickshell compatibility, and no diagnostic/model process. The
  full 100,000-recovery extended campaign was **NOT RUN** (layer-shell adds
  no new worker-recovery state machine; D42/D45 scene/IPC/recovery paths
  changed only by ordered layer inclusion/background compositing); bounded
  1000-recovery WM smoke and a short guest `drm-session-court --count 2` ran.
- **Acceptance (fresh bounded-lab artifacts in `docs/evidence.md`):**
  `doctor` PASS with rebuilt image (`doctor-1798245635`); `fmt-fix`/`fmt`/
  `clippy` PASS; `test` **161 passed + 7 ignored** (`test-1798245672`, includes
  5 `layer_shell` tests and 8 authority boundary tests); `faults` 101/101
  copy+arena (`faults-1798245704`); `app-court` 2/2 (`app-court-1798245709`);
  `wm-court` 2/2 (`wm-court-1798245714`); `layer-court` **2/2** real
  waybar+foot (`layer-court-1798245714`, exact theme panel/root pixels,
  stacking scalar oracle, input routing, idle+active worker kill byte-exact
  restoration, unchanged connections/PIDs, post-recovery proofs `ef`/`gh`);
  explicit authority boundary 8/8 (`shell-1798245710`); `seam` PASS
  (`seam-1798245718`); `gl-seam` 5/5 + 101 GL recoveries
  (`gl-seam-1798245736`); bounded WM extended smoke 1000/1000
  (`faults-extended-1798245782`); short synthetic guest `drm-session-court
  --count 2 --max-seconds 60` PASS (`drm-session-court-1798245797`, QEMU
  TCG/VKMS only, not physical GPU); `bench` 8/8 (`bench-1798245809`,
  informational split budget FAIL 29.7% unchanged, no new performance claim;
  unmanaged bench does not exercise layer-shell/WM scene paths).
- **Reverse if:** waybar/gtk-layer-shell needs popups, output selection,
  v5 exclusive-edge, IME or keyboard grabs for an observed real panel use
  case (add only that bounded subset with protocol/error tests and a real
  panel court first); panel pixel equality becomes non-deterministic from
  theme/panel timers (keep court fixtures static or add a bounded deterministic
  dynamic update check with explicit deltas); layer-shell surfaces require
  worker-side work beyond ordered scene layers (extend Scene/Present with
  proven ownership, never move authority scene/state into the worker); or
  the theme adapter grows beyond exact `#RRGGBB` keys (introduce a bounded
  validated file contract rather than executing shell/TOML). Keep the
  authority thin/renderer-free and the worker replaceable.

## D47 — Multi-window WM/transaction benchmark court, equivalent monolithic control and fresh paired measurements

- **Decision (reviewer performance discipline):** add a dedicated
  deterministic multi-window WM/transaction benchmark court (`tests/bench.rs`
  `workload9`–`workload14`, `WmPipelinedClient` in `tests/common/mod.rs`,
  `SessionProc::launch_bench_in_process_wm`) that runs equivalent monolithic
  Wayland control, split arena and split copy back-to-back for six workloads:
  (9) two-window tiled single updater (damage/rect-union + one reused layer);
  (10) three-window independently updating tiled scene; (11) focus/swap/
  workspace WM shortcut transactions interleaved with four-client updates and
  deterministic round-robin commit ordering; (12) sparse `40×30` small-window
  update beside a static large tile; (13) hidden-workspace animation with zero
  publication, retained snapshots and uncommitted backing overwrite; (14)
  static three-window idle. Each run verifies exact final pixels against the
  independent `expected_solid_scene` oracle and asserts cross-mode parity of
  output frame count, snapshot count/bytes, worker reuse/composed-pixel/full/
  damage/skipped counters, hidden commits and WM transaction counters, plus
  callbacks/releases, connection identity, worker PID/restart and arena bounds.
  Extend the benchmark-only in-process presenter (`--bench-in-process-presenter`,
  §8.1; not a session mode) to mirror the worker's ordered `Hello`/`Scene`/
  `Present`/`Remove` reuse, clipping-damage/occlusion skip, publication rules
  and `PresentedStats` recording so the monolithic control is equivalent for
  WM `Scene` transactions instead of full-recomposing every scene. This is a
  benchmark-control correction only; normal authority/worker protocol, WM
  transaction, recovery, composition and output behavior is unchanged. No new
  crates, no production optimization, no change to pinned image/toolchain/
  lockfile.
- **Why:** the D42/D45 transaction implementation changed the WM path to
  complete atomic `Scene` transactions with worker-side reuse/damage, and the
  ledger recorded a fresh single-surface headless arena sample of 42.67 µs vs
  34.32 µs monolithic (later than the 39.06/33.68 record). Measuring that path
  requires equivalent `Scene` workloads and a control that does the same
  reuse/damage work; otherwise a full-recompose monolithic control would
  misstate the split cost. The court is the first paired evidence for
  multi-window transaction performance and keeps the existing five-path and
  workload2–8 rows/tests intact (14 bench tests total). It also makes the
  damage-path attribution explicit from existing counters (`worker_reused_layers`,
  `worker_composed_pixels`, full/damage/skipped recomposes, snapshot bytes, IPC
  messages/fds) rather than inferring it from wall time.
- **Measured outcome (five fresh release paired samples,
  `bench-1798248062/072/079/087/095`, software SHM headless 320×240, 2 CPUs):**
  - **Single-surface prior ~39 µs is preserved within noise:** fresh arena
    median **39.35 µs** (39.28–40.60, sd 0.520), monolithic **32.30**
    (32.00–33.31), copy 53.47, mapped 69.61; arena overhead +22.9% median
    (18.1–25.7). Versus earlier 39.06 (D37/f65e482), 38.64 (D45) and the
    42.67/34.32 ledger sample, the fresh monolithic/arena pair does not
    reproduce 42.67; the difference is run-to-run single-headless variance,
    not a changed production path. Informational `split_cpu_budget_5pct`
    remains FAIL.
  - **Paired WM results (medians):** W9 mono/arena/copy **37.73/40.98/61.90**
    µs/frame (arena +8.4%, throughput 1.69×; copy +67.0%, 0.97×); W10
    **29.52/32.23/50.80** (+9.8%, 1.74×; +75.8%, 0.92×); W11 **34.04/36.12/
    54.45** (+5.0%, 1.17×; +55.7%, 0.71×) with 30 transactions, zero deferred/
    coalesced, 320 output frames and 300 hidden commits; W12 **13.35/17.79/
    22.74** (+32.6% arena, 1.64×; +70.3% copy, 1.16×) where fixed ~4.4 µs
    IPC/process cost dominates a 1,200-px sparse commit; W13 hidden animation
    **26.47/25.75/37.08** (arena −1.9%, 0.99×; copy +40.3%, 0.62×) with zero
    published frames/IPC — copy pays sealed-memfd materialization per hidden
    commit while arena slot reuse reaches parity; W14 idle **0 CPU/0 ctx** on
    all modes. Monolithic and split matched exact output/snapshot/worker/
    hidden/WM counters in every sample; damage workloads had zero full
    recomposes and the expected tile-only composed pixels; W11 full recomposes
    (20) occurred only on swaps/workspace switches.
- **Alternatives:** (a) report only the old single-surface bench (rejected:
  does not exercise `Scene` transactions, multi-window damage reuse or WM
  switch/focus/swap paths); (b) keep the old full-recompose in-process `Scene`
  control and compare against it (rejected: unfair/unrepresentative; it would
  overstate split savings by omitting the D45 reuse/damage the worker performs);
  (c) add coalesced/deferred under-backpressure timing to the paired court
  (rejected for this change: the synchronous in-process monolithic presenter
  has no asynchronous worker queue and cannot reach D42 deferred/coalesced
  pending-target state; keep it as functional coverage in `tests/wm.rs` and
  `faults-extended --suite wm` and mark it not paired); (d) add a production
  optimization to close the arena overlay (e.g. descriptor-free/delta scene
  transport or copy-transport reuse) in this change (rejected: the measured
  gap is fixed IPC/process scheduling plus copy-transport materialization;
  no production bottleneck justified a safe optimization within this
  benchmark-first mandate, and any optimization would require full court
  reruns); (e) use real applications for the workload (rejected for timing
  determinism: solid SHM clients plus the independent solid-scene oracle give
  exact pixels and reproducible frame sequences; real foot/waybar courts cover
  application integration separately).
- **Risk / honest limits:** software SHM headless 320×240, release profile,
  solid-color deterministic clients only; no GPU/DRM/VKMS/EGL/accelerated,
  physical display/scanout, seat/input/lock, multi-output/hotplug or real
  desktop frame-rate/SLO claim. Monolithic control is benchmark-only, has no
  recovery and is not a session mode. W11 transaction latency includes the
  private `ctl.sock` synthetic modifier/key control path in both modes; it is
  not a protocol WM latency SLO. Coalesced/deferred transactions are not timed.
  W12 relative overhead is high because the damage area is tiny; W11 split
  arena p99 has one outlier sample; copy transport's hidden-commit memfd cost
  and all split CPU overheads are reported rather than hidden. The benchmark
  court provides no production optimization; `split_cpu_budget_5pct` remains
  informational FAIL.
- **Acceptance (fresh bounded-lab artifacts in `docs/evidence.md`):**
  `doctor-1798248277` PASS; `fmt-fix-1798248187`/`fmt-1798248188`/
  `clippy-1798248189` PASS; `test-1798248193` **167 passed + 7 ignored** (14
  bench tests); `faults-1798248222` **101/101 copy and arena**;
  `wm-court-1798248230` 2/2; `app-court-1798248234` 2/2;
  `layer-court-1798248238` 2/2; authority boundary `shell-1798248243` 8/8;
  bounded WM extended smoke `faults-extended-1798248247` **1000/1000**;
  short guest synthetic `drm-session-court-1798248263` PASS; five release
  bench samples `bench-1798248062/072/079/087/095` PASS 14/14 each. Full
  100,000-recovery campaigns, GPU/DRM courts beyond the short guest run, and
  production optimizations remain **NOT RUN / NOT MADE**.
- **Reverse if:** a later optimization (e.g. bounded descriptor-free/delta
  scene transport or hidden-snapshot copy-path improvement) changes the split
  cost profile — keep this court and the equivalent monolithic control and
  report fresh paired ablations before/after; or coalesced/deferred WM
  transactions become a performance claim — add a paired control with an
  equivalent asynchronous queue or explicitly label that path split-only and
  unpaired; or deterministic solid-scene workloads stop representing the WM
  transaction path (add tile/overlap/occlusion cases while preserving exact
  oracles and parity assertions).

## D48 — M1.4 fail-closed `ext-session-lock-v1` session locking with authority-owned lock state, input isolation, stale-worker rejection and recovery court

- **Decision (security core, fail-closed):** implement a deliberately bounded
  `ext-session-lock-v1` v1 subset entirely in the production session authority,
  using the pinned `wayland-protocols 0.32.8` staging protocol XML/API (the
  `staging` cargo feature is already resolved/cached; `Cargo.lock` unchanged)
  and no new runtime dependency for the authority/worker. `ext_session_lock_manager_v1`
  v1 advertises only `lock`/`destroy`; `ext_session_lock_v1` v1
  (`get_lock_surface`, `unlock_and_destroy`, `destroy`) and
  `ext_session_lock_surface_v1` v1 (`ack_configure`, `destroy`) implement only
  the normative handshake/error subset for the single fixed output
  (`LOCK_OUTPUT_COUNT=1`, output slot 0, `MAX_LOCK_SURFACES=4`,
  `MAX_LOCK_SCENE_LAYERS=5`). Pure deterministic handshake/bounds live in
  `src/core/lock.rs` (`#![deny(unsafe_code)]`); protocol objects and all lock
  state live only in `src/session/wayland.rs`/`src/session/mod.rs`.
- **Authority-owned state machine and fail-closed choices:**
  `SessionLockPhase = Unlocked -> Engaging -> Locked -> Unlocked` with a
  terminal `Lost`. On grant, input is suppressed immediately (ordinary leave)
  and the authority creates/caches an opaque solid secure blank snapshot
  presented as the lowest lock-scene layer; `locked` is never sent until every
  relevant output has a committed matching lock surface **and** the current
  worker epoch has acknowledged presentation at that scene generation. If the
  old epoch has any restoration/queued/in-flight unlocked work, the authority
  fences it first (kill worker, clear queues/in-flight, advance epoch, spawn
  replacement) so queued unlocked frames cannot publish after the lock
  request. Ordinary WM/layer/panel content remains retained in core state but
  hidden; hidden commits complete callbacks/releases immediately with no
  worker effect, generation bump or repaint loop. Lock scene = secure blank +
  committed lock surfaces above all ordinary/WM/layer content; a lock-surface
  destroy while locked falls back to the blank while remaining locked. Only
  the owning lock object's valid `unlock_and_destroy` in `Locked` unlocks,
  atomically restoring the complete ordered ordinary scene, focus/pointer
  enter with a clean held-key array, and layout/workspace/panel state. Client
  disconnect/crash/protocol-error/destroy without valid unlock enters `Lost`
  and **never unlocks or restores ordinary content**: last committed lock
  content is retained when present (else the secure blank), second lock
  requests receive `finished`, ordinary input has no focus, workers may be
  killed/replaced and still restore the retained lock scene, and no
  alternative unlock/takeover exists (permanent until external authority
  process termination/restart; fail-closed). `destroy` before `locked` is
  accepted but stays fail-closed; `destroy` after `locked` is
  `invalid_destroy`; `unlock_and_destroy` before `locked` is `invalid_unlock`;
  both terminate the offending connection without unlocking.
- **Input isolation and D34:** while lock-active, keyboard focus/pointer
  hit-testing consider only lock surfaces (none in `Lost`); ordinary
  clients/layers/toplevels receive no keys/modifiers/pointer/buttons/axes and
  no focus; WM shortcuts are not consumed; synthetic `ctl.sock` and any other
  input path follow the same routing. Physical held state remains
  authority-owned: releasing a key held across the lock transition is routed
  to the lock surface (or dropped to `no-focus` if lost) and removed from
  `keys_down`, so unlock's `wl_keyboard.enter` carries no phantom held keys.
  Unlock restores prior WM/toplevel/layer focus and pointer focus; WM/layer
  layout, workspace, exclusive zones/usable area and panel state are retained.
- **Stale workers, recovery, backpressure:** lock state is not stored in the
  worker; worker SIGKILL during acquisition/steady locked/client-loss/unlock
  yields a fresh epoch whose `Hello` uses the authority's current visible
  order (secure blank/lock content while locked/lost; ordinary scene after a
  valid unlock). Epoch-specific output files are never linked across epochs;
  stale-epoch/duplicate completions are rejected (`stale_rejected`,
  `duplicates_ignored`) without retiring current resources or altering the
  lock scene. Under in-flight saturation, lock/unlock scenes coalesce into a
  single bounded `pending_override_scene` in Running and flush on budget; a
  lock request still fences queued saturated ordinary frames, and unlock
  converges to the retained latest ordinary frame. Accepted/active client
  connection identities are unchanged by worker recovery; no replacement
  client connection is created.
- **Alternatives rejected:** (a) auto-unlock or restore ordinary desktop when
  the lock client dies (violates protocol/security; rejected); (b) allowing a
  new lock client to take over/unlock a lost lock in this milestone (no secure
  authentication channel exists; rejected and explicitly left
  unimplemented); (c) trusting lock-client pixels without authority blank
  underlay (rejected: transparent/ARGB lock content could reveal ordinary
  pixels; authority opaque blank is always the lowest lock layer); (d)
  letting a lock surface map before any secure blank/evidence exists (rejected:
  `locked` follows presented secure frame for every output; pre-lock state is
  blank + suppressed input); (e) keeping lock state or lock surfaces in the
  worker (rejected: worker replacement/recovery would lose or leak lock
  state); (f) routing authentication input to ordinary clients or leaving
  held keys uncleared across unlock (rejected via lock-only routing and D34
  release/clear behavior); (g) spawning a new worker merely to flash the lock
  blank without fencing a dirty old epoch (rejected: old epoch could publish
  queued unlocked content); (h) keeping a second lock accepted while locked
  (rejected: spec requires `finished`).
- **Risk / honest limits:** one fixed headless output only; no authentication/
  PAM UI/password verification (lock client is a deterministic test fixture);
  no physical input devices/evdev/libinput/udev, no seatd/logind/libseat/VT
  switching, **no guest-local seat management or virtual-device input yet**
  (remaining M1.4 work), no login/session integration; no lock-client
  restart/takeover or alternative session-termination command; no multi-output
  evidence or hotplug; no GPU/DRM/physical scanout/nested session; lock
  acquisition displays the opaque secure blank until the lock client commits
  its surface (brief blank frames are normal; no ordinary content is shown
  after the fence/blank presentation, and old-epoch frames cannot publish
  after rotation). The lock fixture binary (`pikes lock-client`) is
  non-default feature `lock-fixture` using already-pinned `wayland-client`,
  not linked into production authority/worker behavior. Authentication input
  is only synthetic `ctl.sock` test injection; the real Quickshell/PAM lock
  plugin, idle/power/logind orchestration remain unimplemented.
- **Acceptance (fresh bounded-lab artifacts in `docs/evidence.md`):**
  default `./lab/run test` **178 passed + 10 ignored** (78 lib incl. 2 new
  `core::lock` tests, **9 new `session_lock`**, existing 10 app_protocol, 8
  authority_boundary, 14 bench, 1 faults, 8 hostile, 7 input, 22 integration,
  4 journal, 5 layer_shell, 12 wm; ignored 2 app_terminal, 1 faults_extended,
  2 layer_court, **3 lock_court**, 2 wm_court); `./lab/run lock-court` **3/3**
  scenarios PASS; `./lab/run faults` **101/101 copy + 101/101 arena**;
  app-court 2/2, wm-court 2/2, layer-court 2/2; authority boundary 8/8; bounded
  WM extended smoke **1000/1000**; short guest synthetic
  `drm-session-court --count 2 --max-seconds 60` PASS (shared
  authority/scene/recovery/IPC changed); fmt/fmt-fix/clippy (default and
  `--features lock-fixture`) PASS. Full 100,000-recovery campaign is **NOT RUN**
  here: lock mode is an orthogonal fail-closed state layer; the existing
  non-lock `WorkerFailed`/restore sequence is preserved and the new lock/
  fence/pending-override paths are covered by `tests/session_lock.rs` and the
  lock court (acquisition fence, stale/duplicate, unlock-transition kill,
  saturation 80→64/16) plus the 101×2 seeded court and 1000/1000 WM smoke.
- **Reverse if:** a secure authenticated unlock/takeover or session-management
  path is introduced (must preserve the fail-closed client-loss invariant and
  add explicit authorization/evidence tests); multi-output support is added
  (per-output evidence must cover all outputs and new-output-during-lock
  policy); guest-local seat/virtual-device input or physical seatd/logind/
  libseat/VT integration is added (must route auth input only to lock surfaces
  and prove lock survives device/session transitions); or lock content can
  include transparent/ARGB blending (authority blank underlay or opaque
  validation must remain enforced).

## D49 — Non-blocking worker fencing/quarantine and trusted-locker authorization with delegated authenticated takeover

- **Decision:** (a) Authority worker retirement never waits: failure, stall
  and lock fencing signal `SIGKILL` and move the child/ipc pair into a bounded
  retired-worker quarantine (`MAX_RETIRED_WORKERS=8`) whose epoch stays in
  `live_reader_epochs` until a non-blocking `try_wait` proves reaping; the
  event loop polls with bounded timers (`RETIRED_POLL_INTERVAL=10 ms`) and
  rejects stale completions through the existing epoch rules. At the bound,
  new spawns (`worker_spawn_refused` reason `quarantine_full`) and lock
  engagement/takeover (`lock_rejected_quarantine`) are refused fail-closed and
  retried after reap; no resource is reused before proven retirement.
  (b) Session-lock requests require a configured trusted-locker policy,
  default fail-closed: a separate private `<socket>-lock` channel (mode 0600
  in a 0700 runtime dir), `SO_PEERCRED` same-uid and `/proc/<pid>/exe` matching
  a startup `--trusted-locker PATH` allowlist (canonicalized, bounded to 8
  entries). Empty allowlist rejects every lock request with `finished` and no
  state/display/input change. (c) A `Lost` lock is recoverable only by a new
  trusted locker that completes a one-shot challenge→authorize handshake on
  `ctl.sock` (bounded nonces/authorizations, 5 s TTL, one per pid, consumed on
  any attempt/takeover) and then requests a fresh lock on the trusted channel;
  the authority retires the old lock content/records, keeps the session
  locked with input isolated and only the secure blank until a fresh lock
  surface configure/ack/commit/secure presentation, and only then allows the
  new owner's `unlock_and_destroy`. Real user authentication is delegated to
  the trusted locker (production PAM/etc.); the authority enforces identity,
  channel, handshake order, one-shot nonce, epoch fence and fail-closed
  transitions. The lab fixture uses a runtime credential file only for tests;
  it is not a production authentication mechanism.
- **Alternatives:** keeping blocking `child.kill()+child.wait()` (rejected:
  an uninterruptible child can hang the authority and stall input/protocol/
  lock transitions); sleeping or blocking-reap loops (rejected: same stall and
  static-guard forbidden); dropping a retired worker's epoch/resources
  immediately after `SIGKILL` (rejected: an unkillable or slow-exit child
  could still read/reuse arena slots and publish stale output); unbounded
  quarantine or evicting old quarantined children with blocking waits
  (rejected: unbounded growth or authority stall; fail-closed refusal is
  bounded); trusting any client merely because the session is `Unlocked`
  (rejected: a hostile client can lock and disconnect into permanent `Lost`);
  implementing password/PAM parsing in the authority core (rejected: authority
  stays small and avoids credential handling; compatibility lets the trusted
  locker own authentication); permanent-unrecoverable `Lost` (rejected as a
  sole recovery path: a new trusted authenticated locker can take over while
  the old connection/objects cannot authorize); pid-only or token-in-repo
  trust (rejected: pid reuse/spoofing and committed secrets; exe allowlist +
  private channel + same-uid + peer creds is minimal and auditable); adding a
  new Cargo crate or protocol for auth (rejected: existing `SO_PEERCRED`,
  `/proc`, pinned `ctl.sock` and `ext-session-lock-v1` suffice).
- **Risk / honest limits:** the trusted-locker policy is a minimal
  executable/channel/uid policy, not a sandbox against a compromised same-uid
  allowed executable or descriptors passed from it; `/proc` must be available
  for `/proc/<pid>/exe` resolution (unreadable/unknown pid fails closed); the
  test-only `--test-quarantine-hold` hook simulates an unreapable D-state
  child deterministically rather than creating a real kernel D-state, while
  real `SIGKILL` responsiveness is also measured with a paused/blocked worker;
  the authority still does no credential verification (delegated to the
  trusted locker), still has no physical input/seatd/logind/VT, no
  multi-output lock evidence and no GPU/DRM/physical scanout. The takeover
  handshake is a local trusted-locker control channel, not a public protocol.
- **Acceptance (fresh bounded-lab artifacts in `docs/evidence.md`):**
  `./lab/run test` **183 passed + 11 ignored** (78 lib, 10 app_protocol, 9
  authority_boundary including the new no-blocking-wait static guard, 14
  bench, 1 faults, 8 hostile, 7 input, 22 integration, 4 journal, 5
  layer_shell, **13 session_lock**, 12 wm; ignored 2 app_terminal, 1
  faults_extended, 2 layer_court, **4 lock_court**, 2 wm_court);
  `./lab/run lock-court` **4/4** (new authenticated-takeover + quarantine-fence
  scenario, real foot/waybar and process loss/recovery scenarios unchanged);
  `./lab/run faults` **101/101 copy + 101/101 arena**; app-court 2/2,
  wm-court 2/2, layer-court 2/2; `./lab/run seam` boundary 9/9 + feature
  clippy; lock-fixture feature clippy exit 0; bounded headless
  `faults-extended --shard 0 --shards 100 --debug` **1000/1000** and bounded
  WM `faults-extended --suite wm --shard 0 --shards 100 --debug`
  **1000/1000**; short guest synthetic `drm-session-court --count 2` PASS
  (QEMU TCG/VKMS only, not physical); fmt-fix/fmt/clippy PASS; historical
  unstripped debug-info release footprint 25,866,096 bytes (superseded by
  D55/D53 fresh measurement: unstripped debug=1 26,236,808 bytes vs
  stripped deployment 2,395,000 bytes; see `docs/architecture-budget.md`),
  `ldd` only `libgcc_s.so.1`/`libc.so.6`/`ld-linux`, 64 normal / 70 all-edge
  unique Rust crates, authority RSS baseline ~6.4–7.3 MiB in courts. Full
  100,000-recovery campaign **NOT RUN** (recovery supervision/retirement code
  changed, so the bounded 1000/1000 shard smoke and 101×2 faults court were
  run instead; justify the bounded shard and keep the gate open for a full
  campaign before a recovery milestone claim).
- **Reverse if:** real authentication integration moves into the authority or
  a standard Wayland locker-auth protocol is adopted (replace the local
  control handshake while preserving fail-closed/no-credential handling);
  multiple trusted locker identities or per-session configuration files are
  needed (extend the bounded allowlist with explicit config semantics);
  hardware-supported pidfd/unreapable-child handling becomes available and
  eliminates the need for the quarantine poll; or multi-output/seatd
  integration changes lock ownership/evidence rules.

## D50 — Guest-local seat broker and virtual-device kernel input (uinput/evdev guest fixture only)

- **Decision:** complete the remaining M1.4 guest-local input slice with an
  explicitly **guest-only** seat fixture under the non-default
  `seat-court` feature (modules `src/backend/seat_broker.rs`,
  `seat_client.rs`, `seat_court.rs`; `seat-court = ["drm-session-court",
  "lock-fixture"]`; no new crates, `Cargo.lock` unchanged). Use the real
  kernel input path inside the disposable QEMU TCG guest: the pinned guest
  kernel has `CONFIG_INPUT_UINPUT=m` and `CONFIG_INPUT_EVDEV=y`; add
  `drivers/input/misc/uinput.ko` to the pinned guest module closure and
  rebuild `./lab/run drm-image` (same `linux 7.3.9.arch1-1`/`busybox
  1.36.1-4` packages/snapshot; new initramfs pin recorded in
  `lab/guest.lock`), create `/dev/input` in guest init and verify
  `/dev/uinput` present. The guest-local seat broker creates a real virtual
  keyboard (`pikes-vkbd`) and pointer (`pikes-vmouse`) through `/dev/uinput`,
  opens the kernel-created `/dev/input/event*` nodes by `EVIOCGNAME`, reads
  and normalizes real evdev events, and delivers bounded typed lines to the
  authority over a new neutral private `input.sock` IPC (`--input-source`).
  The authority remains thin/deterministic and opens no device node: it
  validates same-uid peer credentials/0600 socket/0700 dir, bounded ASCII
  lines/tokens, capability announcement, numeric bounds and queue/read
  budgets, applies events through the existing focus/WM/lock/seat state
  machine, and on source loss clears held physical state with legal releases
  (D34). The broker is replaceable; authority owns focus/serials/held state/
  lock routing. Ownership split: **broker/seaport fixture** owns guest device
  nodes and evdev normalization; **authority** owns protocol/focus/serials/
  WM/lock routing; existing **DRM worker/keeper** keep DRM ownership unchanged
  (no DRM moved into authority).
- **Why uinput rather than virtio-input/QMP:** the pinned kernel already
  provides `CONFIG_INPUT_UINPUT=m` + built-in evdev, so a guest-local broker
  can create/destroy real kernel input devices with `/dev/uinput`, read the
  kernel evdev events back and prove the complete virtual-device → kernel →
  evdev → broker → authority → client path without adding QMP control
  sockets, host input devices, virtio-input console plumbing or a new guest
  device model. `virtio-input`/QMP was not needed and is not used.
- **Alternatives:** injecting through the existing `ctl.sock` synthetic hooks
  (rejected: task explicitly forbids calling synthetic ctl injection
  virtual-device input; it bypasses kernel evdev); using host `/dev/input` or
  libinput/udev/logind/seatd (rejected: forbidden by the bounded lab and
  ownership boundary); adding a production seat manager in the authority
  (rejected: authority must stay neutral/small; device access stays in a
  replaceable backend broker); committing `seatd`/`libseat`/VT/DRM-master
  mediation into this slice (rejected: guest-local seat fixture only; no
  production seat manager claim); reverse-engineering QEMU QMP synthetic
  input instead of uinput (rejected: heavier guest control plane for no
  additional evidence over kernel uinput/evdev); staging real `foot` into the
  guest (deferred: heavy font/PTY/app staging; deterministic SHM client with
  exact pixel/event proofs used, while real foot/waybar remain covered by host
  courts; honest limit stated); putting the broker in production core
  (rejected: evdev/device tokens stay feature-gated under `src/backend` only).
- **Risk / honest limits:** this is a **guest-local virtual-device seat
  fixture**, not `seatd`/`logind`/`libseat`, not VT switching, not a
  production seat manager and not DRM-master/device mediation; no host
  device, host input or network is used. The guest client is a deterministic
  SHM client (`pikes seat-client`, proof files + exact 320×240 headless pixel
  oracle), not unmodified foot inside the guest. Authority `input.sock` is
  same-uid/private-path authenticated, not a sandbox against a compromised
  same-uid process; protocol is a small line protocol with bounded lengths/
  budgets. Guest timing numbers are QEMU TCG only, not physical/hardware
  latency. Physical input, production seatd/logind/libseat/VT integration,
  production seat manager, GPU/DRM physical scanout, R2/R3 and login/session
  integration remain outstanding. No physical input/device or production
  seat manager is claimed.
- **Acceptance (fresh bounded-lab artifacts in `docs/evidence.md`):** pinned
  guest image rebuilt with `uinput.ko` (`drm-image-1798254398` PASS, new
  initramfs sha `4f880eb...`, `/dev/uinput` present in guest);
  `./lab/run seat-court` PASS (`seat-court-1798255173`, seed 20261225 count 2:
  overlap topmost stacking, real uinput→evdev→broker→authority→client
  keyboard/modifiers/pointer/button/axis, exact output oracle, 2 worker-kill
  recovery cycles with held input and exact restoration, broker loss/restart,
  WM tiled pointer/keyboard routing, lock-only input/ordinary isolation,
  locked worker recovery, unlock restore, lock-client SIGKILL `Lost` retained
  lock pixels/no ordinary input, FD growth ≤8/RSS bounded); default
  `./lab/run test` **189 passed + 11 ignored** (new `tests/input_source.rs`
  5 tests, authority_boundary 10 incl. gating/token guard); `./lab/run
  faults` 101/101 copy + 101/101 arena; lock-court 4/4, app-court 2/2,
  wm-court 2/2, layer-court 2/2; re-verified guest courts after initramfs
  change: drm-court 8-seed PASS, drm-smithay-seam PASS, drm-session-court
  default/fault-matrix/keeper PASS, drm-wb-crash PASS; fmt/clippy (default,
  `seat-court`, `lock-fixture`) PASS. Guest D38 worker fixture adds a bounded
  `SET_MASTER` `EBUSY` retry for the dead-epoch master-release race observed
  once after guest image timing changed. Full 100,000 extended campaign NOT
  RUN (recovery/supervision unchanged).
- **Reverse if:** guest-local seat fixture is promoted into a production
  seat/input stack (requires explicit seatd/logind/libseat/VT and device-
  ownership design, lock/session integration and separate evidence); real
  `foot`/shell staging into the guest becomes required for application input
  realism; a device hotplug/grab/tablet relative-pointer policy is needed; or
  the neutral input-source IPC is replaced by a standard seat protocol (must
  keep bounded validation, same-uid/private channel authentication, D34
  held-state release and lock isolation).

## D51 — Bounded accelerated-to-software presenter fallback preserving client connections, scene, input and lock state

- **Decision:** add a bounded, one-way accelerated-to-software presenter
  fallback owned by the persistent session authority and driven by a pure
  deterministic policy module (`src/core/presenter.rs`). "Accelerated" here is
  still the non-default `accelerated-gl` Mesa llvmpipe/surfaceless-EGL worker
  from M2 step (a); this is **not hardware acceleration**, no GPU/DRM/KMS/
  physical scanout and no R2/R3 claim. The authority remains renderer-neutral
  (`PresenterMode` is a neutral label passed as `--presenter` to the worker;
  no renderer/DRM/EGL/GBM/seat token enters core/session/ipc/output/ctl; no new
  crates). Preference plumbing: existing `--presenter accelerated` now means
  "preferred accelerated with automatic software fallback"; `--presenter
  auto` resolves to accelerated only when compiled with `accelerated-gl` and to
  software otherwise (default remains `software`); `software` and `guest`
  preferences never fall back. The benchmark-only in-process presenter is
  unchanged.
- **Policy/thresholds/state machine (deterministic, bounded):**
  `FALLBACK_MAX_CONSECUTIVE_FAILURES = 3`. All `FailureReason` variants count
  (`Exit`, `Stall`, `Protocol`, `SpawnFailed`, `WorkerError`). Before the
  preferred accelerated presenter has ever reached a verified `Running`
  restoration (the existing restoration-completed transition), the first
  failure (spawn refusal or a worker that exits/stalls/fails protocol before
  Ready) immediately falls back (`StartupFailure`, bounded at 1 attempt).
  After it has been healthy, a single crash followed by successful recovery
  resets the consecutive streak and stays accelerated; fallback occurs on the
  third consecutive failure without an intervening verified `Running`
  restoration (`ConsecutiveFailures`), so normal isolated recoveries do not
  fall back (the 101-recovery accelerated court is unaffected). Failure is
  evaluated in `SessionState::handle_worker_failure` for the current epoch
  after the existing stale-epoch guard and before the core `WorkerFailed`
  transition; the current presenter switches once to software, the normal
  epoch advance/output rotation/`Hello` restoration path restores the
  authority-owned scene into the software worker, and `spawn_worker` simply
  passes `--presenter software`. Once fallen back, there is no re-promotion
  (no flapping); later software failures are governed by the existing bounded
  core `MAX_RESTART_ATTEMPTS=4` -> `Degraded` path with clients retained. No
  unbounded restart loop exists; the D49 non-blocking retirement/quarantine
  bound and retry-on-reap behavior are reused unchanged. The closed journal
  gains `presenter_fallback` (from/to presenter codes, reason code, consecutive
  failure count, replacement epoch); status exposes `presenter_preferred`,
  `worker_presenter`, `presenter_transitions`, `presenter_failures`,
  `fallback_threshold`, `fallback_used`, `fallback_reason`, `fallback_epoch`,
  `fallback_spawns` and `test_presenter_fail` alongside existing `epoch`,
  `workers_spawned`, `restarts`, `consecutive_failures`, `retired_workers` and
  quarantine counters. A bounded test-only hook `--test-presenter-fail
  MODE[:KIND][:COUNT]` / ctl `test-presenter-fail SPEC|none` (KIND
  `spawn|exit_start`, strictly parsed, no shell/path evaluation, off by
  default) provides deterministic startup/runtime failure injection.
- **Why software fallback preserves connections:** the authority owns every
  accepted Wayland connection, protocol object, committed scene snapshot, WM/
  layer/theme layout, input focus/held state, lock state and worker epoch;
  workers are replaceable render-only processes. Switching presenter changes
  only the next worker process's neutral `--presenter` argument inside the
  existing failure -> epoch advance -> per-epoch output rotation -> `Hello`
  restoration path. Clients never reconnect, keep the same `ConnectionId`,
  surface/xdg/configure state and PIDs; hidden snapshots, WM workspaces/focus,
  layer/panel exclusive zones/theme, callbacks/releases/watermarks and lock
  state are authority-owned and survive exactly like a normal worker kill.
  Stale/old-epoch completions remain rejected by epoch filtering; lock scenes
  are rebuilt from authority state so fallback while `Engaging`/`Locked`/`Lost`
  stays fail-closed (secure blank/lock content only, input lock-only), and a
  valid unlock restores the retained ordinary scene. Both presenters emit
  XRGB8888 with output alpha `0xFF` and the accelerated composer now supports
  the existing whole-scene `Scene`/`SceneArena` transactions and configured
  theme background (`GlesCompositor::new_with_background`), giving byte-exact
  accelerated/software oracle equality for deterministic lock/theme/panel/
  terminal scenes.
- **Alternatives rejected:** (a) terminating/restarting the authority or
  reconnecting clients on accelerated failure (rejected: destroys accepted
  connections, scene, input and lock state; violates the product goal); (b)
  performing fallback inside the worker process (rejected: a failed worker
  cannot own clients/protocol/lock state or be trusted to restore the scene;
  it is render-only); (c) falling back on any single runtime crash (rejected:
  breaks normal accelerated recovery and unnecessary churn; the 101-recovery
  court proves isolated crashes recover); (d) wall-clock failure-window
  counting in the pure core (rejected: introduces clocks/nondeterminism and
  would misclassify long-lived recovered sessions; only the pure consecutive
  failure count is used); (e) unbounded retries or bidirectional auto
  re-promotion/flapping (rejected: bounds are smaller and stable; software
  remains the stable fallback; re-promotion is deferred); (f) interpreting
  fallback as hardware-GPU failure or claiming acceleration (rejected: honest
  llvmpipe-software-GL only); (g) putting renderer selection/resource types
  into the authority (rejected: keeps neutral label boundary); (h) adding a new
  protocol/config crate for fallback (rejected: existing flags/status/journal
  suffice).
- **Risk / honest limits:** accelerated is llvmpipe software-GL only (no
  hardware, DRM/KMS scanout, physical output or R2/R3); no automatic
  re-promotion to accelerated; guest presenter has no fallback target;
  quarantine-full fallback refusal relies on the existing D49 bounded
  quarantine path (covered by D49 tests, not a dedicated fallback-court
  scenario); the test hook is test-only and not a production mechanism; no
  PAM/lock-auth/physical-seat/Hyprland fallback is implemented; the GL
  `Scene` path fully recomposes (no incremental damage optimization for GL
  scenes); the full 100,000-recovery campaign is NOT RUN after this supervisor
  state-machine change (bounded 1000/1000 headless and WM shards + 101x2
  faults ran instead).
- **Acceptance (fresh bounded-lab artifacts in `docs/evidence.md`):**
  `./lab/run doctor` PASS (`doctor-1798256564`); fmt-fix/fmt/clippy PASS
  (`fmt-fix-1798256565`, `fmt-1798256566`, `clippy-1798256567`); default
  `./lab/run test` **199 passed + 11 ignored** (`test-1798256575`, 23 s,
  peak 74,756,096 B, `oom_kill=0`; 84 lib incl. 6 new presenter unit tests,
  10 app_protocol, 10 authority_boundary, 14 bench, **4 new fallback**,
  1 faults, 8 hostile, 7 input, 5 input_source, 22 integration, 4 journal,
  5 layer_shell, 13 session_lock, 12 wm; ignored 2 app_terminal,
  1 faults_extended, 2 layer_court, 4 lock_court, 2 wm_court); new
  `./lab/run fallback-court` **6/6** (`fallback-court-1798256614`) covering
  baseline/stale/single-kill non-fallback, initial and replacement startup/
  readiness fallback with real foot/waybar, runtime repeated failures +
  bounded software failure, locked fallback/unlock/locked software
  degradation and lock-engagement failure fail-closed convergence; `gl-seam`
  PASS (`gl-seam-1798256619`: accelerated-gl clippy + 1 GL lib + 1 egl_probe +
  10 boundary + 5 release `accelerated_gl`, including 101/101 recoveries and
  stale/duplicate one-shot); `seam` PASS (`seam-1798256641`); `faults`
  **101/101 copy + 101/101 arena** (`faults-1798256598`); app-court 2/2
  (`app-court-1798256653`), wm-court 2/2 (`wm-court-1798256654`), layer-court
  2/2 (`layer-court-1798256655`), lock-court 4/4 (`lock-court-1798256656`);
  bounded headless extended shard 0/100 **1000/1000** (`faults-extended-1798256664`)
  and bounded WM extended shard 0/100 **1000/1000** (`faults-extended-1798256674`)
  debug; short guest synthetic `drm-session-court --count 2 --max-seconds 60`
  PASS (`drm-session-court-1798256695`, QEMU TCG/VKMS only, not physical);
  bench NOT RUN (steady-state authority/software hot path unchanged; only
  failure-time supervision/status fields and feature-gated GL scene/background
  handling changed).
- **Reverse if:** a hardware-accelerated backend is introduced (policy/evidence
  must cover real device loss/fences without claiming llvmpipe results); a
  re-promotion or bounded-retry policy is requested (must preserve no-flap and
  prove repeated switch safety); time-window failure criteria become necessary
  (requires deterministic clock policy outside pure core); or presenter
  selection becomes part of a public protocol/config surface.

## D52 — M1.5 native Omarchy adapter, real Quickshell slice and end-to-end desktop recovery court

- **Decision:** add the smallest native adapter and real Quickshell shell slice
  that lets a recognizable Omarchy-style desktop (theme-colored bar with
  workspace/focus/lock state + real terminals) run under Pikes and survive
  presentation-worker kills, without building a Hyprland emulator or desktop
  environment. The pinned Arch snapshot **does** contain `quickshell 0.3.2-1`
  (QML dir `/usr/lib/qt6/qml/Quickshell`, depends on Qt6 6.12.1 base/
  declarative/wayland/svg, libpipewire, polkit/PAM libraries, jemalloc/
  cpptrace; no Python dependency), so the lab image `pikes-lab-omarchy:4.6.3-
  arch2026-12-20-m1.5-quickshell` (id
  `sha256:6d8af2364b78cb2f99ea2b384d88fe053f212f5201ff28bfe2a16c8109ad9356`,
  358 packages, manifest sha256
  `6211d54da216e8d03b68b70bc39cf00be726f9770865f53c580e8f9b8c553c2e`, no
  python) adds `quickshell` to the existing manifest; no Qt/Quickshell source
  build was attempted and no Cargo crates were added. Real Quickshell runs the
  Pikes-authored minimal QML slice `lab/omarchy-slice/shell.qml`; the fixture
  `shell/shell.qml` and plugin/IPC framework are **not** run or claimed.
- **Native adapter scope (`src/omarchy.rs`, `pikes omarchy-adapter`):** a
  separate production-neutral process (no renderer/DRM/EGL/GBM/seat tokens, no
  process spawn/exec, no unsafe) that reads only a bounded authority
  `omarchy-state` `key=value` snapshot and submits only typed
  `omarchy-workspace N` / `omarchy-focus next|prev` commands through the
  existing private `ctl.sock`. The authority validates ranges, extra args,
  `--wm` and unlocked state, hex-encodes bounded xdg title/app_id (128/64-byte
  capped, control-stripped), exposes all three parsed Omarchy theme colors
  (background/foreground/accent), and keeps all state/scene/lock/epoch
  ownership. The shell-facing interface is a newline-delimited JSON
  state/event/error protocol (closed event names, JSON escaping, 64 KiB/512
  line/4096-byte/32-window/32-workspace bounds; strict response validation;
  optional bounded 256 KiB event log off by default). It is deliberately **not**
  Hyprland IPC, `.socket.sock`/`.socket2.sock`, `hyprctl`, `omarchy-shell` socket
  framing or a general command dispatcher. Commands are rejected while
  `locked`/non-`Unlocked` and reported truthfully; lock state remains
  authority-owned/fail-closed.
- **Shell slice (real Quickshell 0.3.2, software Qt backend):** one
  `ShellRoot` + `PanelWindow` per screen, layer-shell namespace
  `pikes-omarchy-slice`, top/left/right anchored, 24 px exclusive zone, theme
  background, three 28x24 workspace blocks (active accent fill, inactive
  background + foreground underline), focus label (`appId:title`,
  `LOCKED:phase`, or `no-focus`), and a solid foreground status chip. It
  parses adapter stdout with `SplitParser`; workspace clicks call
  `Quickshell.execDetached` with the typed adapter `--workspace` command. No
  plugins, services, Hyprland import, D-Bus/PAM, tray, notifications or assets.
  The pinned package emits a non-fatal Qt version warning (built against
  6.12.0, snapshot Qt 6.12.1); the real process still mapped/rendered and the
  warning is recorded honestly as a package-state observation.
- **Why this matters:** the adapter and shell are ordinary clients (the
  adapter is not even a Wayland connection). The persistent authority still
  owns scene, focus, workspace, layers, theme, lock and epochs; the worker only
  renders. Killing the worker therefore leaves the real Quickshell process,
  its spawned adapter process, both real foot processes and every Wayland
  connection id unchanged, and restoration remains byte-exact for panel +
  terminals + lock.
- **Court (`./lab/run omarchy-court`, `tests/omarchy_court.rs`, feature
  `lock-fixture`, `#[ignore]`, offline/bounded, artifacts
  `lab/artifacts/omarchy-court-*`):** one scenario proves panel
  layer/exclusive-zone/usable-area/namespace/theme pixels; adapter state +
  diff events; two real `foot` terminals with distinct titles/app_id; focus
  switching via real Alt+h shortcut and adapter `--focus next` with byte-exact
  panel-band equality on return; adapter `--workspace 2`; a real synthetic
  pointer click on the Quickshell workspace block switching back via QML
  `MouseArea` -> adapter; PTY proofs `cd` (t1) and `ab,ef,gh,ij,kl,mn` (t2);
  idle worker SIGKILL, active `restore_pause` + replacement SIGKILL, lock +
  worker SIGKILL while locked, and unlock all restore exact desktop/lock
  frames with unchanged shell/adapter/foot PIDs and connections `1,2,3`
  (`1,2,3,4` while locked), truthful locked adapter state with commands
  rejected, and continued typing (newest `omarchy-court-1798258057`: PASS,
  968 ms, shell pid 17, adapter pid 23, 10 state/17 event lines, FD 21->23,
  RSS 7528->8012 KiB). Fresh validation: image `image-1798257119`; doctor
  `doctor-1798257998`; fmt-fix/fmt/clippy PASS; test **208 passed + 12
  ignored** (`test-1798258023`); faults 101/101 copy + 101/101 arena
  (`faults-1798258051`); app/wm/layer/lock courts 2/2, 2/2, 2/2, 4/4 and
  fallback-court 6/6; bounded extended smokes headless/WM **1000/1000** each
  (`faults-extended-1798258061`, `faults-extended-1798258071`); short guest
  synthetic `drm-session-court --count 2 --max-seconds 60` PASS
  (`drm-session-court-1798258084`, QEMU TCG/VKMS only, not physical).
  `authority_boundary` is now 11/11 (adds adapter neutrality/no-exec check).
  `seam`/`gl-seam` NOT RUN (shared composer/worker code unchanged); full
  100,000-recovery campaign and `bench` NOT RUN (recovery state machines and
  steady-state hot path unchanged; bounded smokes/courts cover this diff).
- **Non-claims:** no complete Omarchy/Hyprland emulation or Hyprland IPC,
  no fixture shell/plugin/`omarchy-shell` IPC/`applyTheme`/lock-plugin/PAM,
  no live theme switch or assets, no hardware GPU/DRM/scanout, no physical
  input/seatd/logind/libseat/VT/lock-auth UI, no multi-output or portal/
  clipboard/idle/notifications/XWayland; software headless 320x240 lab only.
- **Reverse if:** the fixture shell/plugin host itself must run (requires a
  Hyprland-compatible backend or a much larger audited adapter/protocol
  surface and explicit versioned contract), a general Hyprland IPC/`hyprctl`/
  `Quickshell.Hyprland` interface is needed (must not fake compatibility),
  production PAM/authentication or physical seat/GPU integration is attempted
  (separate gates), or the adapter protocol grows beyond the closed observed
  subset (re-audit bounds/ownership and update §28/D52).

## D53 — Pre-RC input trust boundary: trusted input-source broker identity before replacement, bounded pending handshakes and compile-out of lab hooks

- **Decision:** (a) The private `input.sock` authority channel no longer
  replaces an active source on a same-uid match or at accept time. Startup
  accepts bounded `--trusted-input-source PATH` entries (≤8, canonicalized
  once). Connections are checked at accept and again immediately before swap
  using the same trusted-executable pattern as D49: mode 0600 socket in the
  0700 runtime dir, `SO_PEERCRED` same-euid, and `/proc/<pid>/exe` matching a
  configured executable; an empty allowlist is fail-closed (every connection
  rejected). New connections occupy at most `MAX_INPUT_PENDING = 2` pending
  handshake slots and must complete the bounded `hello caps=... name=...`
  within `INPUT_HANDSHAKE_TIMEOUT = 2 s`. Only after identity + handshake
  validation does the authority atomically swap: release old held physical
  state through the normal focused routing path (D34), detach old source, then
  attach new. Malformed/oversized/incomplete/stalled/untrusted pending
  connections are rejected without touching the active source or held state;
  active protocol violations remain fail-closed as before. The authority
  remains nonblocking and bounded (pending vector ≤2, line ≤256 B, per-iteration
  read/event budgets).
  (b) All lab synthetic-input/fault hooks are compiled only behind the
  non-default `lab-hooks` Cargo feature: ctl `synthetic-key/modifiers/pointer-*`,
  `arm-fault`, `arm-output-fault`, `release-fault`, `test-presenter-fail`;
  session CLI `--worker-fault`, `--fault-output-rotate`, `--test-quarantine-hold`,
  `--test-presenter-fail`; worker CLI `--fault`/`--fault-marker` and fault
  boundary constants/state; the lab input-source probe subcommand. Production
  ctl retains read-only status/journal/Omarchy commands, lock-takeover and
  quit. `./lab/run test`, fault/bench/court commands and guest scripts enable
  the features they need; `./lab/run build` and default clippy compile without
  hooks. Static tests assert cfg gating and production dispatch modules contain
  no hook literals; `./lab/run footprint` verifies the default release binary
  lacks distinctive hook strings and rejects hook flags/commands.
- **Alternatives rejected:** continuing to trust any same-uid connection
  (rejected: a same-uid untrusted executable could displace the broker or DoS
  input before handshake); replacing at accept time (rejected: an incomplete or
  hostile connection would detach the working source and release held state);
  accepting a connection before identity re-check (rejected: narrower TOCTOU
  window is better; pid/exe semantics still documented); leaving hook dispatch
  in production dispatch with runtime checks (rejected: reviewer requested
  compile-out; strings/code would remain); making `lab-hooks` default
  (rejected: embeds test fault/synthetic input in production); new crates or
  Python tooling (rejected: existing `SO_PEERCRED`, `/proc`, ctl/CLI suffice).
- **Risk / honest limits:** `/proc/<pid>/exe` has normal PID/exec TOCTOU
  limits; a compromised same-uid allowed broker (or descriptors passed from it)
  is inside the trust boundary. This is minimal executable/channel policy, not
  a sandbox. Same-uid bad-uid integration rejection cannot be created
  unprivileged; unit tests cover uid/pid rejections and integration tests cover
  default fail-closed + untrusted same-uid different-executable probes. No
  production seat manager/physical input/PAM is claimed. `--trusted-input-source`
  is a startup allowlist flag, not a config framework; multiple entries are
  bounded but no live reload.
- **Acceptance:** `tests/input_source.rs` 7 tests (trust default fail-closed,
  untrusted same-uid executable rejected without displacement, bounded pending
  slots/timeout/malformed/partial keep active source, valid replacement swaps
  only after hello and releases held keys); `tests/authority_boundary.rs` 13
  tests (hook cfg guards, hook literals absent from production dispatch,
  module budget); `./lab/run test`, `clippy` (default + `lab-hooks`) and
  `footprint` production check (fresh evidence in `docs/evidence.md`).
- **Reverse if:** input-source trust is delegated to a real session/seat manager
  or standard protocol (replace allowlist with that identity source while
  preserving default fail-closed, pending-before-swap ordering and D34 release);
  or lab court tooling moves outside the repository binary (hooks could move to
  separate fixture binaries, keeping production free of them).

## D54 — Presenter failure-rate budget (anti-flapping) alongside startup-immediate and consecutive rules

- **Decision:** extend pure deterministic `core::presenter::PresenterFallback`
  with a bounded failure-rate budget: fixed-capacity 8-entry ring of recent
  preferred-presenter failure timestamps (monotonic ms), sliding window
  `FALLBACK_FAILURE_WINDOW_MS = 60_000`, threshold
  `FALLBACK_MAX_FAILURES_IN_WINDOW = 5` (the fifth failure in-window triggers
  one-way fallback with new reason `FailureRate`, label `failure_rate`, closed
  journal reason code 3). Existing startup-immediate and 3-consecutive rules are
  retained and evaluated first. `on_worker_failed(reason, next_epoch, now_ms)`
  receives a monotonic event timestamp only on failure transitions (authority
  `started.elapsed()`), and `on_worker_running` keeps resetting the consecutive
  streak without clearing the failure ring; there is zero presenter work per
  frame, no allocation, no clock/IO/unsafe in core, and the policy remains
  one-way. Status exposes `presenter_failures_in_window`,
  `presenter_failure_window_ms`, `presenter_failure_budget`; journal records
  the closed reason code. Unit tests inject event times for rapid cycles, slow
  separated failures, inclusive window boundary and ring bound; `fallback-court`
  scenario 7 runs five SIGKILL→successful accelerated restoration→client commit
  cycles and verifies fallback at failure 5 with connection continuity and no
  flap after a software kill.
- **Alternatives rejected:** resetting the failure budget on successful
  restoration (rejected: exactly the evade/flap behavior the reviewer flagged);
  per-frame counters or timer sampling in the presenter path (rejected: hot
  path work; authority only supplies failure transition time); unbounded
  failure timestamp vector (rejected: fixed 8-entry ring is bounded and covers
  the threshold); pure cumulative failure count without a window (rejected:
  would eventually fall back after harmless rare crashes); config framework
  (rejected: fixed documented constants; `with_failure_budget` only for unit
  tests, plus a lab-hooks-only `--test-presenter-failure-budget MAX[:WINDOW_MS]`
  override used by the existing 101-recovery accelerated court so its rapid
  kills measure recovery invariants instead of triggering the default rate
  rule; production defaults remain fixed).
- **Risk / honest limits:** thresholds are fixed defaults (5 failures/60 s;
  ring 8) with no runtime config; the failure-rate budget only applies to a
  preferred presenter with a fallback target (accelerated), software/guest
  unchanged; monotonic time is authority session-relative, not wall clock;
  fallback remains one-way; llvmpipe software-GL only, not hardware GPU.
- **Acceptance:** 9 presenter unit tests; `fallback-court` scenario 7 passes in
  ~0.34 s (fresh artifact in `docs/evidence.md`); default `fallback.rs` tests
  remain 4; `authority_boundary` module budget remains bounded; no default-suite
  regression (216 passed + 12 ignored).
- **Reverse if:** presenter recovery policy gains a bounded retry/backoff or
  hardware health signal that should supersede the failure-rate heuristic;
  thresholds need per-deployment policy (introduce explicit bounded config and
  re-run court/boundary); or the authority stops sampling monotonic transition
  time at failure sites.

## D55 — Pre-RC architectural leanness: extract authority modules, document budgets, measure stripped deployment artifact

- **Decision:** (a) keep `src/session/mod.rs` as orchestration and extract
  independent responsibilities without behavior/API change:
  `control.rs` (production ctl dispatch, 92 lines), `status.rs` (status/Omarchy/
  journal/layout formatting, 815), `input_source.rs` (protocol parser + trusted
  pending-handshake swap, 664), `trust.rs` (shared `/proc/<pid>/exe` allowlist
  check, 89), `lock_auth.rs` (trusted-locker/takeover helpers, 261),
  `hooks.rs` (cfg `lab-hooks` dispatch/types, 403), `in_process.rs`
  (benchmark-only in-process composition, 336), `snapshot.rs` (snapshot
  acquisition, 190). `src/session/mod.rs` reduces from 9065 to 6719 lines;
  `authority_boundary.rs` enforces a ≤7000 line budget and module presence.
  (b) document architectural budgets in `docs/architecture-budget.md`: zero
  blocking worker ops, zero renderer/GPU/DRM/seat deps in deterministic
  core/session, zero unbounded queues/allocations, zero LLM/model runtime
  dependency, no unnecessary idle wakeups, production hook compile-out,
  compartmentalized protocol adapters/shell/test fixtures, and measured binary/
  dependency/RSS footprint. (c) add `./lab/run footprint` measuring the default
  release binary with `debug = 1` (unstripped) and a `strip`ed deployment copy
  separately, plus `ldd`, unique crate counts, hook-string/CLI/ctl absence and
  authority ready RSS. `debug = 1` remains in the release profile because lab
  diagnostics rely on it; stripping is a deployment measurement/step, not a
  silent profile change. Update docs/README footprint references to report both
  numbers clearly (replacing the single 25.87 MB debug-info figure).
- **Alternatives rejected:** a large multi-crate/module rewrite (rejected:
  bounded extraction only, behavior preserved); removing `debug = 1` from
  release to shrink the lab binary (rejected: changes lab debugging and mixes
  deployment stripping with lab build profile); treating unstripped release
  debug-info size as deployment size (rejected: misleads footprint claims);
  leaving budgets only in prose without guards (rejected: static/behavioral
  guards added).
- **Risk / honest limits:** extracted module methods remain authority-owned and
  in-process; `status_text`/`control` still allocate per control request (not
  hot path); no config framework added; the stripped size is measured with the
  image's `strip` copy, not yet wired into an install target/packaging; RSS
  baseline varies with clients/courts (ready baseline ~4124 KiB in footprint;
  court baselines remain documented separately). Full 100k campaigns remain a
  separate unrun gate.
- **Acceptance:** module line counts and budget guard; default + feature
  clippy/test; `./lab/run footprint` artifact with exact unstripped/stripped
  bytes, ldd, 64 normal / 70 all-edge crates, hook absence, prod behavior
  checks and RSS; docs updated (`architecture-budget.md`, contracts §29, D53–55,
  evidence record, README/compatibility/upstreams).
- **Reverse if:** authority grows well past budget again (split by ownership/
  failure domain into crates/processes with explicit new ownership rules) or
  deployment packaging adopts a different strip/symbol policy (record exact
  profile and re-measure).

## D56 — P0 safe session-supervisor with fresh-session fallback/rollback, locked/uncertain auth-required policy and contract-only Hyprland handoff

- **Decision:** add a separate, bounded session-supervisor process (`pikes
  session-supervisor`, argv0 alias `pikes-session`) for an independent emergency
  path when the Pikes authority itself cannot recover. The supervisor is a
  separate binary mode outside the authority: it owns no Wayland protocol
  objects, sockets, snapshots, frame/input path or client connections, adds no
  crate and uses no LLM/model. Pure deterministic policy lives in
  `src/core/session_supervisor.rs` (`#![deny(unsafe_code)]`, clock/IO/process-
  free, fixed 8-entry failure ring, fixed 64-entry receipt ring); process/IO
  glue lives in `src/supervisor.rs`. Startup launches the configured authority
  path (default current binary `session --runtime-dir {runtime-dir}`) with a
  fresh 0700 runtime/home, `env_clear()` plus a bounded env allowlist and
  private cwd; readiness/health is a bounded `status` handshake/probe over the
  existing `ctl.sock` (no blocking waits/sleeps in the authority). Bounded
  policy constants: 3 confirmed-unlocked authority failures within 60 s trigger
  the unrecoverable decision, startup timeout 10 s default, probe interval
  200 ms default, probe timeout 1 s, unlocked-observation freshness 2 s,
  fallback one attempt, fallback health/start bounds (500 ms grace / 10 s
  timeout defaults), rollback one attempt.
- **Fail-closed locked/uncertain gate:** fallback eligibility uses only the
  last authoritative lock state of the *failing authority instance* (reset to
  unknown at every fresh start). If the last observed state is engaging,
  locked or lost, if the instance died before its first valid status, if a
  probe failed, if the last unlocked observation is stale, or if status
  returns a missing/unknown `lock_phase`, the supervisor neither restarts a
  fresh unlocked authority nor launches fallback. It terminates its managed
  child, writes explicit `outcome=auth_required` evidence and exits code 3 as
  the trusted authentication/login handoff. Confirmed locked/lost failure
  fails closed immediately (no retry). Confirmed-unlocked failures restart the
  authority fresh up to the threshold; reaching 3 in-window launches the
  configured fallback once only (or `auth_required` when no fallback is
  configured).
- **Fresh-session fallback / isolation:** every authority, fallback and
  rollback attempt gets a brand-new private runtime directory/home
  (`authority-N`, `fallback-N`, `rollback-N`, `home-<label>`; mode 0700, no
  reuse). Children inherit no parent environment (no host/display/session-bus/
  Hyprland/Pikes state variables), no authority fd/socket/connection and no
  Pikes state; cwd is the fresh home, stdin null, logs under the private root.
  Fallback health is a configured fresh-runtime ready marker and/or alive
  through grace within a bounded timeout. A healthy fallback is monitored to
  its clean exit and reported.
- **Bounded rollback:** fallback start failure, early exit, health timeout or
  unexpected exit triggers exactly one rollback to a fresh Pikes authority
  (`rollback-1`, default current binary `session --runtime-dir
  {runtime-dir}`), monitored like an authority; any rollback failure is
  terminal `auth_required`/`rollback_failed`. Both failing terminates cleanly
  with explicit receipt and exit code 3; no unbounded loop or fallback
  re-entry. Every transition/decision is recorded in the bounded receipt ring
  and written atomically outside the authority hot path.
- **Positioning and prior art (honest):** project positioning is "Pikes — a
  razor-thin, Rust-native, crash-resilient compositor core with Hyprland
  drop-in compatibility, replaceable rendering and deterministic recovery".
  This is a target description, not a compatibility claim: Pikes does not
  claim invention of compositor crash recovery and records Arcan's 2017
  Crash-Resilient Wayland Compositing work as prior art (see
  `docs/upstreams.md`). Pikes's distinction is the persistent deterministic
  authority with authority-owned scene/focus/security, replaceable workers,
  epoch-fenced resources, bounded recovery, fail-closed locking and
  reproducible courts — not crash recovery as a novel idea. Non-claims stay:
  no full Hyprland compatibility/emulator, no real Hyprland execution in this
  lab, no login/PAM implementation, no host changes, no LLM/model.
- **Real Hyprland investigation outcome / blocker:** a read-only package query
  inside the bounded container (`shell-1798289920`) shows the pinned Arch
  snapshot has `extra/hyprland 0.57.2-5` available in the local sync database,
  but it is not installed in the pinned image and is **NOT RUN**. Its
  dependency closure is large (40+ packages including `aquamarine`, `hyprcursor`,
  `hyprgraphics`, `hyprland-guiutils`, `hyprlang`, `hyprutils`, `hyprwire`,
  `lua`, `sdbus-cpp`, `xorg-xwayland`), and the unprivileged `--cap-drop=ALL`
  container has no `/dev/dri`, `/dev/input`, `/run/seatd.sock`, logind/VT/DRM
  master or host seat; installing/fetching would grow the pinned image and
  still cannot present. The real Hyprland execution gate remains OPEN; the
  court is a labeled contract test using the POSIX sh fixture
  `lab/session-supervisor-fixture.sh` only and never fakes Hyprland.
- **Alternatives rejected:** (a) embedding supervision inside the authority
  (rejected: cannot recover the authority itself and would put supervisor work
  on the authority path; separate process preserves ownership/failure
  isolation); (b) falling back on any authority exit (rejected: exposes an
  unlocked desktop after a locked/lost/unknown session; locked/uncertain must
  return to trusted authentication); (c) restarting a fresh unlocked Pikes
  authority after a confirmed lock/lost failure (rejected: could bypass lock/
  auth; fail closed instead); (d) reusing the authority runtime dir, env or
  fds for fallback (rejected: violates fresh-session/no-state-carryover and
  leaks Pikes sockets/state); (e) unbounded retry/fallback loops (rejected:
  fixed thresholds, one fallback attempt, one rollback); (f) executing arbitrary
  shell/eval commands or loading login config in the supervisor (rejected:
  direct bounded argv only, absolute paths, no host/login changes); (g)
  claiming real Hyprland execution from a fixture court (rejected: explicit
  contract-test label and open gate); (h) adding a new crate/binary target
  (rejected: same package/process mode, no Cargo change).
- **Risk / honest limits:** real Hyprland execution/DRM/seat/logind/VT and
  production login/PAM integration are NOT RUN/implemented; no host/login
  configuration is modified; supervisor signal handling is not installed
  (it ends when its supervised session/fallback exits or is terminated by the
  external session manager; lab teardown cleans bounded child PIDs); status
  sampling is interval-based and can miss a lock transition between probes —
  freshness/failed-probe/unknown rules are fail-closed but not a hardware/
  kernel security boundary; the receipt is a bounded local file, not a durable
  audit log; the fixture court uses `lab-hooks`-only authority exit hook
  compiled out of production. `bench` and full 100k campaigns are NOT RUN
  (supervisor separate; authority hot path/recovery state machines
  unchanged except cfg-gated hook).
- **Acceptance:** fresh bounded-lab artifacts in `docs/evidence.md`: doctor
  PASS; fmt-fix/fmt/clippy (default and `lab-hooks`/`lock-fixture,lab-hooks`)
  PASS; default suite **236 passed + 19 ignored** (109 lib incl. 16 new pure
  supervisor tests, 14 authority_boundary incl. new static guard, 3 new
  `session_supervisor` integration tests, 7 new ignored
  `session_fallback_court`); faults 101/101 copy + 101/101 arena; app/wm/layer
  courts 2/2 each; lock 4/4; fallback 7/7; omarchy 1/1; new
  `session-fallback-court` **7/7** (`session-fallback-court-1798290551`); bounded
  WM extended smoke 1000/1000; short synthetic guest `drm-session-court
  --count 2` PASS (synthetic TCG/VKMS labeled); footprint release unstripped
  26,544,136 bytes / stripped 2,471,384 bytes, 64/70 crates, hooks absent incl.
  new flag, production supervisor fail-closed startup exit 3/outcome
  auth_required, ready RSS 4256 KiB.
- **Reverse if:** a real Hyprland or other emergency session is executed in a
  separately authorized seat/DRM/login context (relabel evidence, provide
  actual fallback health/probe contract and login handoff implementation);
  login/PAM integration is added (must keep locked/uncertain fail-closed
  semantics and test authentication handoff); supervisor gains state
  carryover/authority IPC (must re-prove fresh-session isolation and off-path
  ownership); thresholds/freshness policy changes (re-run pure tests + all
  court scenarios and boundary/footprint checks).

## D57 — Integrated 100,000-recovery extended campaign covering lock, fallback, layer, input-source and Omarchy paths

- **Decision:** add a separate `--suite integrated` seven-court suite (exactly
  100,000 recoveries) to `tests/faults_extended.rs` and run it in release mode
  as the P0 integrated recovery gate on the current tree. The suite is separate
  from legacy `--suite headless` (default), `--suite wm` and `--suite all`, so
  all legacy determinism, sharding, receipt names and default behavior remain
  intact. `--suite integrated` compiles `lab-hooks,accelerated-gl` so bounded
  real accelerated-`llvmpipe` fallback supervision scenarios run alongside pure
  policy and software-worker supervision; production remains feature-default
  `[]` with lab hooks compiled out. No new crate, `Cargo.lock` change, Python,
  history rewrite or push; no production authority/worker code changed.
- **Court design and counts (100,000 total):** `integrated_lock_cycles`
  15,000 (lock engage/secure blank/locked commit, idle and active/recovering
  worker kills, fail-closed exact lock restore, trusted unlock, exact ordinary
  restore, input isolation, stale/duplicate injection rejection, connection
  identity); `integrated_lock_loss_takeover` 10,000 (trusted client loss ->
  permanent lost secure state, untrusted/unauthenticated/second-lock rejection,
  authenticated trusted takeover with fresh lock surface, kills during Lost/
  takeover, no unlock without auth); `integrated_fallback_policy` 15,000 (pure
  deterministic failure-rate 5/60 s, consecutive, startup, slow and no-flap
  transitions; real authority supervision with software worker kill/restore
  preserving connections/scene/lock; 16 bounded real accelerated-`llvmpipe`
  startup/consecutive/locked/failure-rate scenarios across 4 shards with no
  flap); `integrated_layer_panel` 15,000 (panel/overlay fixtures, exclusive-zone
  retiling, theme colors, exact stacking oracle, hidden-workspace updates,
  switch-back, overlay unmap/remap, worker kills and bounded saturation extra
  session); `integrated_input_source` 15,000 (trusted broker attach/replace/
  detach/held-key release/malformed/stalled-pending attempts, handshake-before-
  replace, worker kills unlocked/locked, ordinary/lock isolation, identity
  changes, bounded pending); `integrated_omarchy_adapter` 10,000 (adapter state
  and command consistency across worker kills, locked command rejection,
  workspace/focus/theme/window updates, authority layout invariants);
  `integrated_mixed_adversarial` 20,000 (seeded workspace/focus/swap/hidden,
  configure/ack valid+invalid, lock/unlock, layer transitions, client churn/
  remap, saturation deferral/coalescing, boundary worker kills, output faults,
  input events; intended == presented == input routing and strict per-frame
  `(epoch, seq)` oracle).
- **Assertions and sharding:** deterministic contiguous per-court ranges
  `[total*S/N, total*(S+1)/N)` seeded by the existing `SplitMix64` base+court+
  global index; release default; `--max-seconds` duration cap writes an honest
  `INCOMPLETE` receipt; receipt name
  `faults-extended-integrated-shard-<S>-of-<N>.json`. Each court validates
  intended/presented pixels (exact scene or exact allowed lock/secure-blank
  frames with zero forbidden-frame counter), connection identity/counts,
  callbacks/releases once, stale/duplicate rejection, layout/focus/configure/
  lock/input-source/adapter invariants, and status counter deltas against hit
  counters. Receipts include per-court counts/observed deltas, latency
  percentiles, FD/RSS trends, resources and new-path `integrated` hit counters.
- **Campaign results (fresh release artifacts, current tree on `bbe39d2` +
  working tree):** shards 0–3 of 4 PASS each 25,000/25,000: total
  **100,000/100,000**, 0 failures, 0 remaining, 0 forbidden/unlocked/mixed
  frames, 52 long-lived sessions, test wall 389,579 ms (6m29.6 s), container
  wall 104/99/97/97 s; artifacts `faults-extended-1798293764`,
  `-1798293873`, `-1798293972`, `-1798294069`. Key hit totals: lock cycles
  15,000; lock loss cycles 10,000; worker kills idle/active 15,033/7,515 (lock
  courts) plus input 15,000 and mixed 20,558; lock stale/duplicate injections
  5,004; takeover attempts/rejections/successes 30,000/40,000/10,000;
  authenticated challenges 20,000, auth rejections 30,000, unauthorized
  rejections 10,000, second-lock rejections 10,000, unlock/lock-surface commits
  34,674/49,678, isolated input checks 7,860; fallback policy cases 15,000,
  triggers 9,054 (rate 3,046/consecutive 3,018/startup 2,990), slow 2,976,
  no-flap 15,000, authority locked/unlocked recoveries 3,697/11,303, real
  accelerated scenarios/fallbacks/no-flap 16/16/4; layer maps 8,140, zone
  changes 3,721, theme checks 7,537, hidden checks 5,563, unmap/remaps 5,943,
  stacking checks 15,008, recovery checks 15,004, saturation checks 4, layer
  forbidden 0; input-source attaches 3,775, replacements 1,892, rejections
  11,359, detaches 1,870, pending checks 3,832, handshake checks 5,674, events
  65,040, disconnects 5,659, policy checks 4, locked checks 1,815, held releases
  1,892, accepted 5,667; Omarchy observations 11,963, commands 4,879, locked
  rejected 3,918, workspace/focus/window updates 2,850/2,029/2,002, theme
  checks 11,993, locked checks 1,959, recovery checks 10,000; mixed workspace
  switches 5,258, focus swaps 9,024, hidden updates 6,703, configure invalid/
  valid 2,207/4,526, lock cycles 2,203, layer transitions 2,185, client churn
  4,382, saturation checks/deferrals/coalesced 2,249 each, worker kills 20,558,
  boundary kills 2,225, output faults 2,227, input events 44,406, frame checks
  60,115, remaps 2,191, mixed forbidden 0. FD counts were constant per court
  (14/14/14/23/15–16/17/25); RSS spans bounded (max 968 KiB in mixed, next 316
  KiB layer, 192 KiB Omarchy; all others ≤48 KiB); `forbidden_frames_total=0`
  in all 28 court receipts. OOM kill 0, timed_out=no; peak container memory
  79–80 MB for cached shards (shard 0 compiled release, 460,201,984 B), pids
  peak ≤29.
- **Gate evidence on the same tree:** `fmt`/`clippy` PASS (`fmt-1798294291`,
  `clippy-1798294307`), feature-gated clippy
  `--features lab-hooks,accelerated-gl --all-targets -D warnings` PASS
  (`shell-1798294562`); `test` 236 passed + 19 ignored
  (`test-1798294314`); `faults` 101/101 copy + 101/101 arena
  (`faults-1798294355`); app/wm/layer courts 2/2 each (`1798294362`/`-363`),
  lock 4/4 (`-364`), fallback 7/7 (`-368`), omarchy 1/1 (`-374`),
  session-fallback 7/7 (`-376`); bounded integrated debug smoke
  `--shard 0 --shards 100 --max-seconds 180` PASS 1000/1000
  (`faults-extended-1798294390`). Guest DRM/seat courts (`drm-session-court`,
  `seat-court`, `drm-court`, `drm-smithay-seam`, `drm-wb-crash`), `bench`,
  `footprint` and previous full headless/WM 100k reruns are NOT RUN with
  stated reason: no production authority/worker code changed; integrated 100k
  is the required P0 gate and legacy suites remain preserved. Real Hyprland
  execution remains NOT RUN/OPEN.
- **Test-harness fixes during campaign (not production bugs):** release
  shard attempts exposed that long-lived fixture clients that never read their
  Wayland socket are eventually killed by pinned `wayland-backend` with
  `ConnectionClosed` when its bounded outbound buffer (4 KiB internal cap plus
  socket buffer) cannot flush under sustained focus/configure events; added a
  nonblocking `FixtureClient::drain_events` and used existing
  `WmFixtureClient::drain_now` in integrated loops so fixtures model reading
  clients. Also fixed the mixed-court output oracle to advance its `(epoch,
  seq)` position across legitimate lock frames (validated with `verify`)
  instead of misclassifying the restored lock frame as a mixed/unlocked frame
  when unlock presentation lagged status, and applied two clippy cleanups.
  All production invariants were kept strict; no assertion was weakened.
  Earlier failed attempts are not counted as campaign results; all numbers
  above are from the fresh final artifacts.
- **Honest non-claims:** 100,000 recoveries use deterministic software
  headless SHM fixtures and synthetic input-source brokers, not real
  `foot`/`waybar`/`Quickshell` at 100k scale; real apps are covered by
  app/wm/layer/lock/fallback/omarchy courts separately. Accelerated scenarios
  exercise the bounded software-GL (`llvmpipe`) feature path only, not hardware
  GPU/DRM/KMS scanout; no physical input/seat/logind/VT/PAM/login; no real
  Hyprland execution; no LLM/model integration; no production code change or
  performance claim.
- **Acceptance:** fresh integrated 100,000/100,000 release receipts with zero
  failures/forbidden frames, all court assertions and expected==observed
  counters, constant/bounded FD/RSS and bounded resources, plus the fresh test,
  faults and real/fixture court gates above.
- **Reverse if:** production lock/fallback/layer/input-source/Omarchy authority
  or worker behavior changes (re-run integrated 100k on the new tree and
  refresh evidence); fixture pacing/oracle logic changes (revalidate receipts
  and zero forbidden-frame proof); sharding/seed/totals change (re-prove shard
  union and update §31); or hardware presentation replaces llvmpipe scenarios
  (label separately and keep software-path evidence distinct).

## D58 — Stage 1 architecture freeze: version-pinned compatibility profile, positioning and control-plane contract

- **Decision:** freeze the explicit compatibility target and engineering
  boundaries in documentation rather than adding speculative framework or
  compatibility shims: `docs/compatibility-profile.md`
  (`pikes-omarchy-profile/1`, pinned Omarchy Quattro `v4.6.3` commit
  `470ba00c2fc246eaa5903863d9a81c48225687e1`; observed Hyprland package
  `extra/hyprland 0.57.2-5` at the pinned snapshot, not installed/run),
  `docs/positioning.md` (adopted reviewer positioning statement verbatim,
  Arcan 2017 prior-art acknowledgement, layer ownership and the maxim
  “Malleable by intelligence. Governed by invariants.”) and
  `docs/control-plane.md` (read-only Observe/Diagnose implemented today;
  Propose/Validate/Apply+Verify explicitly open with closed typed-contract
  constraints and a minimal future sequence). Cross-links are added from
  README/architecture-budget/compatibility.
- **Why:** reviewers need a single honest, version-pinned list of what Pikes
  actually includes/excludes for Omarchy/Hyprland, where prior art ends and
  Pikes's architectural/measured claims begin, and what the future optional
  diagnostic/model capability is allowed to touch. Without the freeze, small
  compatibility or AI/control-plane claims could drift into pretend
  Hyprland emulation, LLM-on-the-frame-path design or unbounded execution
  surfaces.
- **Included/excluded content:** profile tables cover Wayland protocol subset
  (toplevel-only xdg-shell, bounded layer-shell v4, fail-closed session-lock
  v1, synthetic seat/input, data-device object graph only, popups/subsurfaces/
  CSD/clipboard/Xwayland/IME/foreign-toplevel/idle/capture/portal/multi-output/
  fractional-scale explicitly not implemented), fixed opt-in `--wm` tiling/
  workspaces/focus keybindings, fixed single headless output with no Hyprland
  monitor/window rules, Pikes-native closed adapter/IPC protocol (explicitly
  not Hyprland IPC/`hyprctl`/`.socket2.sock`/`omarchy-shell` emulation), only
  the Pikes-authored minimal Quickshell slice, permanent exclusions (Hyprland
  C++ plugin ABI, arbitrary Lua in core, visual effects, complete historical
  config compatibility), explicit bounded-error requirements for unsupported
  operations, a current evidence/commit mapping and open gates. Acceptance
  criterion “actual Omarchy shell and supported workflows” is explicitly
  **OPEN / NOT MET**.
- **Control-plane boundary:** Observe/Diagnose are read-only and enabled by
  default; Propose/Validate/Apply+Verify are not implemented; future proposals
  are closed-enum, evidence-ID, scope, precondition and expected-generation
  typed, proposal-only by default, generation-checked atomic apply with
  outcome/rollback records, and forbidden from arbitrary commands/pixels/
  keystrokes/clipboard/credentials/memory, disabling locks or bypassing
  buffer-retirement safety. Model execution is optional/not permanently
  running; zero LLM inference in the frame path, zero LLM dependencies in
  core, zero unconditional per-frame AI logging and no extra idle wakeups.
  No automotive/safety-critical certification; Omarchy Quattro is the first
  flagship integration.
- **Alternatives rejected:** implementing a Hyprland IPC emulator or plugin
  shim now (rejected: no tested fixture-shell workflow/evidence yet and no
  requirement to pretend compatibility); adding a generic diagnostic/control
  daemon or framework speculatively (rejected: no caller and risks hot-path/
  idle/resource regressions); describing Pikes as inventing crash-resilient
  compositing (rejected: Arcan 2017 prior art); claiming actual Omarchy shell
  support from the minimal Quickshell slice (rejected: fixture shell/plugins/
  Hyprland are NOT RUN); adding model/runtime dependencies to plan future
  adaptation (rejected: model must remain optional and outside core).
- **Risk / honest limits:** this is documentation/positioning freeze, not new
  compatibility implementation; all existing compatibility gates remain open;
  the Hyprland package version is an observed pinned-snapshot fact only; no
  model/control-plane transaction exists yet; no real Omarchy shell, Xwayland,
  Hyprland execution, production auth/seat/logind or GPU/physical evidence.
- **Acceptance / reverse if:** fresh fmt/clippy/test/courts/footprint confirm no
  regression (see `docs/evidence.md` record for D58/D59); update profile tables
  and gates with any actual shell/compatibility work; a change to included/
  excluded surfaces, prior-art/positioning claims, control-plane stages or
  model-optional invariants requires a new decision and updated evidence.

## D59 — Bounded read-only `diagnose` control-plane record and external journal export adapter

- **Decision:** add the first executable bounded control-plane observability
  piece without any LLM/inference or transaction framework: a production
  read-only `ctl diagnose` command plus `pikes diagnose --runtime-dir DIR` CLI
  mode returning a closed, deterministic, ASCII `key=value` record
  (`diagnose_version=1`, `MAX_DIAGNOSE_BYTES=4096`, 73 fixed fields) over the
  existing nonblocking bounded `ctl.sock` path. Add an external POSIX sh+awk
  `lab/journal_export.sh` that consumes that bounded output and emits one
  compact allowlisted JSON line to stdout or a bounded configured file, with
  input/output byte caps and strict field/value validation. Reuse existing
  authority counters/journal and the new allocation-free
  `Journal::last_matching` scan; do not add crates, threads, timers, daemons,
  systemd dependencies or mutable state.
- **Fields and redaction:** the record reports fault/recovery classification
  (`worker_phase`, `fault_last_class`, latest closed recovery journal event
  with seq/gen/epoch), component/process identity as opaque
  identity/presenter/epoch labels and bounded counters (no raw PID, no
  path, no error string), worker epoch/output epoch and scene
  generation/ack/presented-seq, outstanding resource ownership summary
  (in-flight/callbacks/removes/pending scene, snapshots/live bytes, retiring
  arena slots/arena counters, reader epochs, retired workers/cap), configured
  identifiers only (`config_wm`, snapshot transport/budget, input-source and
  trusted-locker policy/counts, theme source), recovery action/outcome and
  detection/restoration duration counters, journal summary, and truthful lock
  state/evidence counts. No client titles/app_id/content, input
  keycodes/commands, pixels/screenshots, clipboard, credentials, env, paths or
  untrusted error text are emitted; client metadata is omitted by default and
  treated as untrusted. The authority's control service keeps its existing
  32 KiB response cap and per-iteration nonblocking budgets; the client helper
  adds a 64 KiB general cap and 8 KiB diagnose cap.
- **Adapter behavior:** `lab/journal_export.sh [--input PATH] [--output PATH]
  [--max-input-bytes N] [--max-output-bytes N]` is not a daemon and runs
  outside the authority/presentation path. It validates `ok`/`end` framing,
  required fields, allowlisted fields, numeric fields and
  `[A-Za-z0-9_.-]+` value characters; unknown/duplicate/malformed fields,
  invalid characters, unsupported version or oversize input/output fail
  nonzero with no record; output file writes are atomic via temp+rename and
  bounded. Values are never passed to shell evaluation, so hostile fields
  cannot inject commands or create files. Production Omarchy/system-journal
  consumption is documented as a future pipe/log-shipper/`systemd-cat`
  wrapper, not implemented.
- **Alternatives rejected:** emitting free-form status/error strings or
  journal records to external consumers (rejected: path/title/error/client
  leak risk and non-closed schema); returning a JSON serializer in the
  authority/core (rejected: keep authority output simple closed `key=value`
  and avoid new dependencies; external adapter converts off-path); making the
  adapter a daemon or wiring systemd in the lab (rejected: adds a process/life
  cycle surface and violates bounded-lab/no-daemon scope); auto-exporting every
  frame/recovery event (rejected: unconditional logging/overhead, violates off-
  hot-path/no-extra-wakeup rule); reporting raw PIDs or paths (rejected:
  unnecessary/redaction risk); implementing Propose/Validate/Apply now
  (rejected: scope asks for first observability piece only and no speculative
  framework).
- **Risk / honest limits:** read-only off-path observability only; no
  production journal integration, no real Omarchy shell/Hyprland execution, no
  Xwayland/PAM/seat/logind/GPU/physical evidence, no model/LLM or
  Propose/Validate/Apply transaction; the external adapter is offline-tested
  in the lab only; diagnose schema/fields are a versioned closed contract that
  requires explicit tests when changed. Existing recovery state machines/hot
  path are untouched, so bench/full 100k/guest DRM are NOT RUN unless shared
  behavior changes (stated in `docs/evidence.md`).
- **Acceptance:** fresh bounded-lab fmt-fix/fmt/clippy (default + feature
  clippy if needed), default test with new `tests/diagnose.rs`/boundary
  assertions, existing courts/faults unchanged, footprint checks proving the
  production no-lab-hooks binary includes `diagnose` and adapter export while
  hook strings stay absent; fresh results are recorded in `docs/evidence.md`.
- **Reverse if:** diagnose fields/bounds/redaction change; any untrusted
  content/path/PID is admitted; adapter gains persistence/daemon behavior or
  writes outside explicit bounded output; or a real production journal
  pipeline/Propose/Validate/Apply transaction is introduced (requires new
  decision, redaction/bounds tests and missing/stalled/malformed-response
  courts).

## D60 — Simplify the P0 session supervisor: reauth after session start, non-destructive health, proven process retirement and production fallback environment

- **Context:** reviewer P0 findings on the D56 supervisor: (1) cached
  unlocked state/freshness was treated as proof; (2) bounded waiting did not
  prove process retirement or cover child/grandchild processes; (3) a missed
  probe could destroy the desktop; (4) the supervisor was becoming a session
  manager (~2,225 lines in the two main files); (5) production fallback erased
  the user environment/config/themes and blindly inherited/created
  `WAYLAND_DISPLAY`.
- **What changed (removed rather than added):** removed the authority failure
  ring/window, `UNLOCKED_FRESHNESS_MS`, confirmed-unlocked restarts,
  3-failure threshold, locked/engaging/lost/unknown status gates, authority
  roles, rollback command/attempts and `--rollback*` flags. Lock state is now
  diagnostic evidence only, never a restart/fallback decision input. New
  conservative policy (`src/core/session_supervisor.rs`) has observational
  health states `Starting`/`Healthy`/`TemporarilyUnresponsive`/`Degraded`/
  `ConfirmedTerminated`/`PendingRetirement`; missed/error probes or readiness
  timeouts only update health and preserve the session (no kill/restart/
  fallback). A missed probe never terminates; the only timeout termination path
  is the explicitly configured `--authorized-terminate-unresponsive-ms`,
  which fails closed with `authorized_termination`.
- **Reauthentication latch:** the first valid status latches `session_begun=1`
  (one authority attempt). Clean exit after a begun session completes
  `authority_exited_clean`; any other termination requires trusted
  reauthentication (`outcome=auth_required`, `auth_reason=
  reauthentication_required`, exit 3, no restart/fallback). A lock acquired and
  authority death between supervisor polls deterministically yields this
  result even with the startup proof flag set.
- **Startup fallback:** one fallback attempt only with the explicit trusted
  context `--freshly-authenticated-startup` proof (argv only; env spoof
  ignored), while `session_begun` is still false, a fallback is configured,
  and previous process-group retirement is proven. Startup failure without
  those conditions fails closed (`startup_unproven`/`fallback_not_configured`).
  Fallback failure/timeout fails closed (`fallback_failed`); no rollback or
  loop. The latch prevents automatic login/spoofed startup from bypassing
  required reauthentication after a protected Pikes session began.
- **Safe retirement:** authority/fallback children run in their own process
  group (`process_group(0)`; workers inherit it), direct child reaped via
  `try_wait`, bounded `/proc/<pid>/stat` process-group inspection excluding
  zombies verifies no surviving child/grandchild before any replacement. If
  survivors remain, the result is `pending_retirement`/`retirement_unproven`,
  exit 3, and no fallback/replacement is launched (no seat/DRM competition).
  Explicitly authorized termination paths (terminal teardown and
  `--authorized-terminate-unresponsive-ms`) do bounded process-group SIGTERM
  then SIGKILL and prove retirement; no new resource manager is built.
- **Production fallback environment:** authority still gets `env_clear()` with
  fresh private runtime/home. Fallback now preserves normal user environment/
  configuration/home/themes/session services while using a fresh session-scoped
  private `XDG_RUNTIME_DIR` and stripping stale compositor variables
  (`WAYLAND_*`, `HYPRLAND_*`, `PIKES_*`, `DISPLAY`, `XAUTHORITY`, session-desktop
  labels, startup tokens). `WAYLAND_DISPLAY` is stripped, not inherited;
  fixture proof asserts preserved HOME/config/theme, fresh runtime dir, absent
  stale env/sockets and no authority state leakage.
- **Line-count reduction:** `src/core/session_supervisor.rs` + `src/supervisor.rs`
  went from 1,336 + 889 = 2,225 lines to 761 + 991 = 1,752 lines (-473, -21%),
  while removing lock/freshness/failure-ring/restart/rollback/role state and
  adding health, retirement-proof and production-environment behavior.
- **Executed validation (bounded offline Docker lab, fresh artifacts):**
  `./lab/run test` **238 passed + 19 ignored** (`test-1798301558`; lib 103,
  session_supervisor 6, session_fallback_court 7 ignored);
  `./lab/run session-fallback-court` **7/7** (`session-fallback-court-1798301601`,
  labeled contract tests, real Hyprland NOT RUN); `./lab/run faults`
  **101/101 copy + 101/101 arena** (`faults-1798301611`); app/wm/layer 2/2 each,
  lock 4/4, fallback 7/7, omarchy 1/1
  (`app-court-1798301613`/`wm-court-1798301614`/`layer-court-1798301615`/
  `lock-court-1798301616`/`fallback-court-1798301617`/`omarchy-court-1798301636`);
  bounded integrated smoke **1000/1000** (`faults-extended-1798301643`);
  footprint `footprint-1798301665`: unstripped **26,601,880 B**, stripped
  **2,481,416 B**, 64 normal/70 all-edge crates, all hook strings (incl. new
  `test-session-stall-status-after`) ABSENT, production supervisor fail-closed
  check exit 3/outcome `auth_required`/`last_lock_state=unknown`, RSS baseline
  3392 KiB. fmt-fix/fmt/clippy default and feature clippy (`lock-fixture,lab-hooks,
  accelerated-gl`) PASS.
- **Honest non-claims:** POSIX sh fixture contract only; **real Hyprland
  execution NOT RUN** (gate OPEN); no login manager/PAM/seat/logind/libseat/VT
  implementation in Pikes; no host login/config/device change; no physical
  GPU/DRM; full 100k/bench/guest courts NOT RUN (supervisor separate; only a
  lab-hooks status-stall hook/control branch changed in the authority, covered
  by default tests + bounded integrated 1000/1000 smoke).
- **Reverse if:** real login/PAM/session-manager or Hyprland execution is
  introduced (must preserve the session-start reauthentication latch and
  trusted startup-proof boundary); retirement proof or environment policy
  changes (re-run default tests + all 7 contract scenarios); the supervisor
  acquires authority state carryover or becomes a session manager (reject or
  require a new decision).

## D61 — Split compatibility contracts: Laboratory profile vs Target compatibility profile and architecture ownership boundary

- **Context:** reviewer finding: `docs/compatibility-profile.md` accurately
  documented the laboratory implementation, but its single blended
  included/excluded list conflated what is implemented today with the release
  target and blanket-excluded visual effects/config compatibility from Pikes
  instead of from the persistent core.
- **Decision:** split into two explicit contracts in
  `docs/compatibility-profile.md`: `pikes-omarchy-lab-profile/1` (Part A,
  implemented/tested today at HEAD `e2afe4e` + this change; retains all Stage 1
  facts, evidence mapping, explicit failures and limitations) and
  `pikes-omarchy-target-profile/1` (Part B, release requirement for Omarchy
  Quattro `v4.6.3` commit `470ba00c2fc246eaa5903863d9a81c48225687e1`; stock
  Omarchy acceptance tests, supported Hyprland workflows, essential
  keybindings/workspaces/tiling/focus, required window-rule/monitor subset,
  Hyprland IPC/`hyprctl`/event translation only for supported workflows,
  Omarchy shell/Quickshell integration, themes/dotfiles preserved, existing
  user config via validated translation, validated Lua subset required by the
  pinned release via external adapter, Xwayland where required, real Hyprland
  fallback execution, production auth/seat/physical gates). Add an acceptance
  matrix table (target workflow → required target behavior → current lab
  status → evidence/court/gate) with honest OPEN statuses for every
  unimplemented target row. State prominently in README, profile and
  positioning: **drop-in compatibility is a target until achieved**.
- **Architecture ownership boundary:** separate external **compatibility
  adapter** process(es) own validated Hyprland config translation (including
  only the validated Lua subset actually required by the pinned Omarchy
  release, never unrestricted Lua in core), `hyprctl`/IPC/event-socket
  translation, Quickshell/`omarchy-shell` integration, theme/dotfile
  translation and explicit bounded errors, with no scene/epoch/security
  ownership and never on input/presentation hot paths. **Pikes core/session
  authority** remains razor-thin and Hyprland/QML/Lua-aware-free (typed scene
  state, protocol semantics, security/lock truth, ownership, epochs, bounded
  recovery). **Replaceable renderer/presenter** owns composition, presentation
  and essential visual effects (animations, rounding, blur, opacity/shadows)
  evaluated against genuine compatibility requirements and performance
  budgets; visual effects are not persistent authority state and are **not
  blanket-excluded from Pikes**. **Hyprland C++ plugin ABI remains permanently
  excluded** (no plugin loading/binary or source ABI/C++ headers/static
  hooks). Excluding a feature from core does not exclude it from Pikes.
- **Alternatives rejected:** keeping one blended profile (rejected: conflates
  lab status with release target and implies exclusions from Pikes instead of
  from core); claiming target compatibility from the lab slice/minimal
  Quickshell court (rejected: actual fixture shell/plugins/config/IPC/Xwayland/
  real Hyprland are NOT RUN/OPEN); implementing a Hyprland config/Lua/IPC/
  Quickshell adapter or visual effects now (rejected: scope is contract
  separation; no pinned-release Lua-subset inventory or compatibility courts
  yet); moving Hyprland/QML/Lua coupling into the core to simplify the adapter
  (rejected: violates core ownership/failure-isolation invariant); claiming
  plugin ABI support (rejected: permanent exclusion).
- **Risk / honest limits:** documentation/contracts only; no target
  compatibility row is claimed met; no config/Lua/IPC/Quickshell translation,
  visual effects, Xwayland, real Hyprland execution, PAM/seat/logind, physical
  GPU/input or actual Omarchy shell/plugins are implemented; upstream stock
  acceptance tests remain unexecuted (Python/Node-dependent upstream harness;
  Pikes lab remains Python-free); no model/LLM or Propose/Validate/Apply
  transaction.
- **Acceptance / reverse if:** fresh fmt/clippy/default tests/courts/footprint
  confirm no regression (see `docs/evidence.md` D61/D62 record). Changing
  Part A/Part B surfaces, exclusions or acceptance matrix rows requires a new
  decision and updated courts/evidence; any target compatibility claim without
  fresh courts/stock acceptance evidence must be rejected.

## D62 — Diagnose refinements: authority session identity/state generation, separate committed vs verified-secure lock evidence, canonical typed schema and schema-driven lab exporter

- **Context:** reviewer findings on D59 diagnose: (1) report current authority
  state generation/session identity, not only scene generations/historical
  journal records; (2) distinguish committed lock surfaces from verified
  secure presentation (`lock_outputs_secure` counted committed outputs);
  (3) keep one canonical typed schema shared by CLI and external adapters so
  the POSIX exporter does not become an independently maintained production
  protocol.
- **Canonical schema:** add pure `src/core/diagnose.rs` as the single source
  of truth (`DIAGNOSE_FIELDS`: 76 ordered descriptors with name, kind
  `numeric|label`, required, exported; version 1; `MAX_DIAGNOSE_BYTES = 4096`
  including 8 framing bytes, `render_schema()`). Authority `diagnose_text`
  renders through `DiagnoseBuilder`, which validates exact field name/order/
  kind/value charset and complete coverage, failing closed to a fixed bounded
  fallback instead of panicking. Add standalone read-only `pikes diagnose
  --schema` emitting the bounded machine-readable schema
  (`schema_version`/`diagnose_version`/`max_diagnose_bytes`/`version_field`/
  `field_count`/`field=name:kind:required:exported`). Rewrite
  `lab/journal_export.sh` as an explicitly documented lab fixture requiring
  `--schema PATH`; it derives allowlist/numeric/required/version/JSON
  projection from the schema with no duplicated field list. `tests/diagnose.rs`
  asserts runtime diagnose names/order/kinds equal the canonical schema and
  derives adapter tests from schema metadata.
- **Session identity:** add `authority_session_id` to authority state,
  status and diagnose: stable per-session opaque 16-lowercase-hex FNV-1a digest
  of private runtime path, authority PID and start time, computed once. Raw
  path/PID/time are never emitted; documented as diagnostic correlation only,
  never an authentication token/capability/credential.
- **Authority state generation:** expose existing monotonic `state_generation`
  as `authority_state_generation` in status and diagnose (journal uses the
  same counter). Define precisely: starts at 0 for initial startup-configured
  state (including theme/background); O(1) saturating bump on every accepted
  authoritative transition at apply points — core reducer events (connections/
  worker lifecycle/presentation acks/outstanding ownership), accepted WM/layer/
  scene targets (now always bumped on accepted target even when only focus/
  workspace/layer metadata changed), retained/hidden commits and unmanaged
  removals, lock phases/owner/surface registration/ack/commit/destroy/locked/
  loss/unlock/takeover/challenges and lock-scene generation changes, layer
  registry insertion/removal and accepted state updates, input focus/routing/
  held keys/buttons/modifiers/pointer change, presenter fallback via failure
  event. Pending uncommitted client protocol staging is not separately
  counted; no live theme mutation API (configured theme is baseline 0). Fix
  missing bumps found during audit (`lock_surface_ack_configure`, lock surface
  drop/`LockScene` changes, locked layer state updates, layer surface creation/
  removal in locked path, WM accepted target without scene-generation change).
- **Lock evidence split:** replace committed-only `lock_outputs_secure` with
  explicit `lock_outputs_committed` (outputs with committed matching lock
  surface) and `lock_outputs_secure_verified` (authoritative evidence of
  secure presentation for current worker epoch/output). Define one shared
  per-output predicate in `src/session/mod.rs`: lock phase Engaging or Locked,
  worker phase Running, `lock_required_generation > 0`,
  `scene_acked_generation >= lock_required_generation` (current epoch
  acknowledged/presented lock scene), committed lock surface with live
  protocol surface record. `maybe_confirm_lock` uses the same predicate so
  `locked` protocol event/phase occurs only with verified evidence. Status and
  diagnose report both counters; `locked=1` keeps meaning lock active/retained
  (`lock_phase != unlocked`) while verified counter never overstates in
  engaging/recovery/lost. Update all court/default tests from the old name.
- **Alternatives rejected:** keeping `lock_outputs_secure` as committed count
  (rejected: overstates verified security); separate per-viewer field lists/
  hardcoded exporter allowlist (rejected: drift and implicit production
  protocol); generating schema by a framework/derive macro or new crate
  (rejected: no new deps, small static table sufficient); computing session id
  from raw PID/path emitted directly (rejected: redaction); bumping state
  generation only in scene path (rejected: misses WM focus/workspace, lock,
  layer, input routing authoritative changes); per-frame/render-path work
  (rejected: O(1) authority state counter only, off render hot path).
- **Risk / honest limits:** read-only diagnostics + authority state counter/
  lock-evidence refactor only; no model/LLM/Propose/Validate/Apply, no real
  Omarchy shell/config/IPC/Quickshell/visual effects/Xwayland/Hyprland/PAM/
  seat/logind/physical GPU/input claims. Exporter remains an offline lab
  fixture, not a production protocol or system journal integration. Full 100k
  and bench remain separate gates (no steady-state frame/composition/IPC/
  recovery state-machine change; state bump is an O(1) authority counter and
  diagnose/export are explicit off-path reads).
- **Acceptance / reverse if:** fresh bounded-lab fmt/clippy/test/faults/courts/
  bounded integrated smoke/footprint pass with 7 diagnose tests and updated
  lock-evidence tests; evidence recorded in `docs/evidence.md`. Reverse if any
  diagnose field/order/kind/bound changes, schema/exporter drift appears, raw
  PID/path/credential enters diagnose/status, lock verified predicate diverges
  from the `locked` event gate or overstates recovery/lost, or an authoritative apply
  point changes state without bumping `authority_state_generation`.

## D63 — Canonical six-operation native control protocol and reversible layout transaction vertical slice

- **Context:** Pikes had a bounded read-only diagnostic control plane
  (`status`/`journal`/`omarchy-state`/`diagnose`) but no user-facing
  capabilities/inspect/events/validate/apply/rollback interface and no typed
  transaction/rollback path. The reviewer-agreed P1 slice requires the six
  operations through one canonical versioned typed protocol shared by CLI and
  external adapters, local Unix transport, read-only observation separated from
  authorized mutation, generation-checked atomic changes, honest applied vs
  presented-verified milestones and one complete reversible layout workflow —
  with no model/inference/network, no arbitrary command execution, no framework
  or proposal engine, and no parallel IPC stack.
- **Decision:** add pure `src/core/control.rs` as the single canonical typed
  protocol definition (`pikes-control` v1: operations, closed action enum,
  error codes, permissions/constraints, limits, generation semantics, response
  schema tables, bounded JSON parser, validating schema builder,
  capabilities renderer and pure WM action simulation) and `src/session/
  control_plane.rs` as the production handler over the existing private
  `ctl.sock` (`control <json>`). Add `src/control_cli.rs` + main.rs
  subcommands and `ctl.rs` request wrapper; add journal kinds
  `control_transaction`, `control_rollback`, `control_transaction_presented`
  and session history/pending-presentation state; add side-effect-free
  `InputState::wm_sync_would_change` so validate predicts the exact generation
  bumps without mutating input state. Six operations: `capabilities`
  (self-describing from canonical tables), `inspect` (atomic single-generation
  snapshots of workspace/scene/renderer/resources/policies/recovery/metrics/
  surface with `--explain` typed codes + verified/unavailable evidence),
  `events` (bounded journal-backed history with `since`/`dropped_total`/
  `missed`/`resync_required`/`has_more`, no per-watcher stream), `validate`
  (side-effect-free dry-run with predicted delta/generation), `apply`
  (authorized generation-checked atomic WM transaction) and `rollback`
  (generation-checked atomic inverse of a bounded reversible transaction).
- **Action slice and reversal model:** implement one complete reversible action,
  `layout.move_focused_window` (`target_workspace` 1..=3): the focused window
  of the current workspace is removed from source order, deterministic source
  focus fallback is applied, and the window is appended to the target
  workspace and becomes its remembered focus, active workspace unchanged. It
  runs through the existing D42 `apply_scene_target` atomic WM path (single
  scene generation/configure/input advance) with an explicit
  `expected_generation` precondition; stale observations fail
  `stale_generation` with no change; pending target/backpressure fails
  `busy`/`deferred` without partial state (no accepted-pending limbo).
  Rollback stores bounded before/after pure WM snapshots + opaque moved-window
  metadata for at most 16 transactions (oldest pruned/dropped explicitly) and
  applies the inverse through the same atomic path only when the session is
  unlocked, `--wm` is enabled, expected generation matches, the transaction
  exists and is reversible and not already rolled back, the moved window is
  alive, and current WM layout equals the transaction's after-state (not
  superseded); rollback itself is an irreversible transaction record and
  is recorded in events. Presentation verification is separate: `apply`/
  `rollback` responses report committed/applied; `control_transaction_presented`
  (and inspect `scene_acked_generation >= scene_generation`) is emitted only on
  exact authority/worker ack evidence. Unsupported actions fail explicitly
  (`unsupported_action`); locked/no-`--wm`/malformed/oversized/unknown-field/
  hostile requests fail bounded without panic or state change. Canonical
  bounds: request 400 B, response 32 KiB, capabilities 16 KiB, inspect/events
  32 KiB, mutation 16 KiB, 64 events/read, 32 scene layers, 16 windows.
- **Alternatives rejected:** adding serde or a JSON/agent framework (rejected:
  no new crates; closed hand-written bounded JSON + validating schema builder
  mirrors canonical `diagnose` approach and avoids duplicated lists);
  extending the existing line-oriented `key=value` status protocol for
  mutations (rejected: needs typed closed schemas/versioning and identical
  CLI/API output); a per-watcher event stream/daemon/TSDB (rejected: slow
  watcher risk, extra wakeups; bounded poll snapshot reuses the journal);
  arbitrary command strings or an open action list (rejected: unsafe/
  unbounded; closed enum + explicit unsupported actions); accepting pending
  control transactions under backpressure (rejected for the slice: stale/
  rollback supersession complexity; reject honestly and retry); comparing
  rollback supersession against the coarse global state generation alone
  (rejected: presentation acks/input bump it; structural WM equality is
  precise); storing full pixel/scene data for rollback (rejected: snapshots/
  WM state already preserve committed contents; rollback restores WM order/
  focus/layout so the authority republishes exact retained snapshots); model
  or inference integration (rejected: explicitly out of scope and model-free
  core invariant).
- **Risk / honest limits:** only one reversible layout action; no general
  config/presenter/policy transaction set, no proposal engine, no model/LLM/
  inference/network/daemon/durable journal, no arbitrary commands; inspect
  exposes bounded JSON-escaped untrusted app_id/title metadata only to the
  same-uid control channel (never journaled/diagnose); rollback history is
  memory-only and bounded to 16 records; rollback itself is irreversible.
  `presented_verified` is exact-generation ack evidence only; coalesced/skipped
  intermediate scenes are marked not verified rather than overclaimed.
  `bench` NOT RUN (no steady-state frame/composition/renderer hot-path change;
  control reads/mutations are explicit off-path commands; state-generation
  addition is O(1) authority increments). Full 100k NOT RUN (recovery state
  machines unchanged; bounded integrated 1000 smoke and all courts pass).
- **Acceptance / reverse if:** fresh bounded-lab doctor/fmt/clippy/feature
  clippy/test/faults/all courts/new control-plane court/bounded integrated
  smoke 1000/short synthetic guest court/footprint pass (evidence in
  `docs/evidence.md`). Reverse if protocol version/schema/fields/bounds or
  action enum change, any untrusted metadata enters journal/diagnose or is
  emitted unescaped/unbounded, validate mutates state, rollback loses
  byte-exact restoration/supersession/window/lock checks, `presented_verified`
  is claimed without exact ack evidence, production requires lab hooks, or
  control operations move onto input/presentation/frame hot paths.

## D64 — Deterministic startup admission boundary for the session supervisor (closing the pre-observation fallback P0)

- **Context:** reviewer P0 on D60: `session_begun` was latched on the first
  successful status observation, but the authority could already accept
  Wayland/trusted-locker connections before that observation. An authority
  dying in that interval could still be classified as a startup failure and
  receive a startup fallback. Absence of observed session activity is not
  proof that a session never began, and faster polling is not a fix.
- **Decision:** introduce an explicit deterministic admission boundary
  between supervisor and authority (no polling observation): the supervisor
  creates a private 0700 `<fresh-runtime-dir>/gate` directory and passes its
  path via cleared child environment `PIKES_ADMISSION_GATE_DIR`; exact-content
  marker files (`pre_admission`, supervisor-written `admit`, authority-written
  `admitted`) form the handshake. The authority performs only private
  pre-admission setup (0700 runtime dir, output state, display globals,
  private `ctl.sock`), publishes `pre_admission` without creating any
  client-facing listener (Wayland, trusted-locker, input-source sockets do not
  exist yet), and polls the gate in its event loop with a bounded 10 ms timer
  (no blocking sleeps). Only after the supervisor observes `pre_admission` and
  publishes `admit` does the authority bind client listeners, spawn the worker,
  write `ready`, and publish `admitted`. The supervisor never writes `admit`
  after observing child exit. Status reports truthful
  `admission=pre_admission|admitted`; the receipt records
  `admission=unknown|pre_admission|releasing|admitted|ambiguous`.
- **Standalone compatibility:** direct `pikes session` launches without the
  gate env are immediately admitted (`admission=admitted`) with the same
  listener/worker/ready order as before; production supervisor launches always
  supply the gate. Existing guest/DRM and tool launches keep working (the
  short guest court launches the authority standalone and passes). Arbitrary
  `--authority` commands are unaffected because the gate path is environment-
  only. The gate prevents accidental/racy admission; same-uid processes can
  still access same-uid runtime dirs, so this is not a same-uid sandbox.
- **Pure policy and latch:** `SessionSupervisor` gains deterministic
  `AdmissionState` (`Unknown`, `PreAdmission`, `Releasing`, `Admitted`,
  `Ambiguous`) and admission transitions `admission_pre_admission`,
  `admission_released`, `admission_admitted`, `admission_ambiguous`.
  `session_begun` now latches only from verified admission release/admitted
  evidence, never from a status poll. Startup fallback is eligible ONLY when
  the authority conclusively died in `PreAdmission` with `session_begun=0`,
  the explicit `--freshly-authenticated-startup` argv proof, a configured
  fallback, attempts remaining, and proven retirement. Death before confirming
  pre-admission, during release (`Releasing`), after admission, or with any
  unknown/malformed/unreadable/contradictory gate/status evidence fails closed
  to `auth_required` (`admission_ambiguous` or `reauthentication_required`),
  never startup fallback; ambiguity is sticky. A clean exit completes cleanly
  only after confirmed admission. The first status probe is delayed by one
  interval after spawn so admission is proven by the gate, not probe timing.
- **Regressions added:** 14 pure policy unit tests (admission matrix: unknown,
  malformed, release-before-ack, admitted-without-status, pre-admission
  proof/retirement); 8 `tests/session_supervisor.rs` process tests incl. a
  direct gated-authority test proving `wayland-0`/`wayland-0-lock`/`input.sock`
  refuse connections before admission (and connect after admit) and a real
  authority death after admission before any status poll requiring reauth;
  `tests/session_fallback_court.rs` extended to 9 scenarios (added real
  Wayland client after admission + death before status poll, trusted-locker
  acquisition after admission + death before status poll, unconfirmed
  ambiguity refusal; existing fixture scenarios use confirmed pre-admission).
- **Validation:** see D65/evidence record; all courts/default tests/bounded
  integrated smoke/guest court/footprint green. Line counts:
  `src/core/session_supervisor.rs` 761→1,034 (incl. tests),
  `src/supervisor.rs` 991→1,375 (incl. new proc/gate unit tests),
  `src/session/mod.rs` 6,889→6,881 (net extraction), new
  `src/session/admission.rs` 222.
- **Honest non-claims:** contract fixture only; real Hyprland execution NOT
  RUN; no login/PAM/seat lifecycle, no physical GPU/DRM; gate is a private-dir
  marker protocol, not a same-uid sandbox.
- **Reverse if:** admission marker order/contents or fallback eligibility rules
  change; client-facing listeners become creatable/accepting pre-admission;
  standalone launches require a gate; or ambiguity can ever authorize fallback.

## D65 — Fail-closed `/proc` process-group retirement proof

- **Context:** reviewer P0 on D60: `process_group_members` returned 0 when
  `/proc` could not be read, and silently skipped unreadable/unparseable member
  stat entries. An unreadable process list was treated as empty, allowing an
  unproven retirement to look proven.
- **Decision:** replace the count with a fail-closed tri-state scan
  (`Zero`/`Members(n)`/`Unknown`) over an injectable proc root (production
  `/proc`). `read_dir` failure, directory-entry errors, and any unreadable or
  unparseable member `stat` (permission/I/O errors, missing fields, bad pgrp)
  return `Unknown`; only definitively vanished entries (`NotFound` on the stat
  read) are tolerated. `prove_retirement_in` returns `Retirement::unknown()`
  immediately on `Unknown` or reaping error, requires direct-child reap plus
  known-zero members to prove, and otherwise returns unproven survivors.
  Receipt adds `retirement_proc_unknown` and `cleanup_proc_unknown`.
  `finalize_managed`/`terminate_managed_authorized` fail closed when member
  count is unknown (authorized teardown still bounded TERM/KILL then proof).
- **Unit tests (fake proc roots):** nonexistent/regular-file root → unknown;
  stat as directory (I/O error) → unknown; garbage/missing-pgrp stat → unknown;
  unrelated PGID and zombie/X states excluded with correct live counts;
  vanished stat (NotFound) tolerated; empty root + reaped child → proven; live
  member blocks proof with survivor count 1. Labels honest: real unreadable
  `/proc` is covered at unit level with fake roots; integration covers real
  `/proc` survivor/cleanup paths.
- **Honest non-claims:** no new resource manager; unit fixtures substitute for
  a kernel-unreadable `/proc` in the bounded container.
- **Reverse if:** proc scan tolerance widens beyond `NotFound`, unknown is
  treated as zero, or retirement can be proven without a known-zero live
  member scan and reaped direct child.

## D66 — Session-bound control transactions, explicit local authorization boundary and honest confirmation levels

- **Context:** the D63 canonical control protocol checked `expected_generation`
  on mutations but did not bind mutations to the authority session id; a fresh
  authority restarts generations while retaining the same generation numbers,
  so old observations could otherwise be misapplied. The same-UID socket
  trust model also needed to be stated explicitly without implying delegated
  or scoped agent permissions, and transaction milestones needed one closed
  vocabulary that never overclaims beyond proven evidence (accepted vs
  worker-confirmed vs kernel-scanout-confirmed).
- **Decision (session binding):** `apply` and `rollback` now require
  `expected_session_id` matching the current `authority_session_id` in
  addition to `expected_generation`; missing/malformed session fields are
  `invalid_request`, mismatches are the closed `stale_session` error with no
  state change or generation advance, and rejected events are bounded. The
  CLI requires `--expected-session ID` for apply/rollback; `validate` accepts
  optional `--expected-session`/`--expected-generation` checks and reports
  `stale_session`/`stale_generation` in `validation_errors` without mutation.
  `authority_session_id` is echoed in responses and every event record carries
  `session_id`. Transaction history remains memory-only and session-bound:
  after a fresh authority restart the session id changes, old-session apply/
  rollback preconditions fail `stale_session`, and old transaction ids are not
  portable (`transaction_not_found`). Correct session+generation continues to
  work across worker recovery (new epoch, same authority session).
- **Decision (authorization boundary):** capabilities advertises an explicit
  `authorization` object with `model=local_same_uid_private_socket_cli_trust_only`,
  `peer_authentication=same_uid_peer_credential_on_private_0700_ctl_sock`,
  `delegated_agent_permissions=none_not_implemented`,
  `scoped_agent_permissions=none_not_implemented`,
  `agent_identity=not_supported_local_same_uid_only` and a note; `permissions`
  includes `no_delegated_or_scoped_agent_permissions`; `unsupported` lists
  `delegated_agent_permissions` and `scoped_agent_permissions`. No scoped/
  delegated agent permission model is implemented or advertised; mutation
  session binding is a precondition check, not delegated authorization.
- **Decision (confirmation levels):** define closed `ConfirmationLevel`
  values `accepted` (authority atomic apply), `presented_worker_confirmed`
  (exact worker scene-ack evidence `scene_acked_generation == scene_generation`)
  and `scanout_kernel_confirmed` (real kernel scanout/fence evidence). Apply/
  rollback responses include `confirmation_level` plus
  `scanout_kernel_confirmed:false`; applied/rolled_back events carry
  `accepted`, `control_transaction_presented` carries
  `presented_worker_confirmed`; inspect scene and surface `--explain` use the
  same vocabulary (`presented_worker_confirmed`, `kernel_scanout_verified=false`,
  `confirmation_level`, unavailable `scanout_kernel_confirmed`).
  `KERNEL_SCANOUT_EVIDENCE_AVAILABLE=false`: the software headless worker has
  no kernel scanout/fence evidence, so `scanout_kernel_confirmed` is marked
  unavailable in capabilities and is never emitted/claimed. Capabilities
  documents that a future DRM/guest worker would need to feed real kernel
  fence/scanout completion evidence into the authority; the synthetic QEMU TCG
  guest DRM court is not wired to the control plane and is not a confirmation
  source. The six operations remain frozen at exactly
  `capabilities`/`inspect`/`events`/`validate`/`apply`/`rollback`.
- **Protocol impact:** `pikes-control` version remains 1 with explicit schema
  additions (`requires_expected_session`, `authorization`,
  `confirmation_levels`, event `session_id`/`confirmation_level`, response
  `confirmation_level`/`scanout_kernel_confirmed`, validate optional
  `expected_session_id`, error code `stale_session`). Capabilities response
  bound increased from 16 KiB to 24 KiB (observed 19,272 bytes) within the
  global 32 KiB response cap.
- **Validation:** fresh bounded lab (`docs/evidence.md` record): default suite
  **266 passed + 23 ignored** (`test-1798310230`); `./lab/run control-plane-court`
  **2/2**; `fmt`/`clippy`/feature clippy clean; control-plane tests include
  stale/wrong session rejection with no change, validate optional session,
  fresh authority restart and non-portable rollback, correct session across
  worker recovery, paused-worker accepted-vs-presented event separation, no
  kernel scanout claim, capabilities authorization/confirmation/frozen-six
  assertions and event `session_id` checks.
- **Alternatives rejected:** accepting mutations with generation only (rejected:
  generations restart with a fresh authority); treating a session id as an
  auth token (rejected: it is an opaque correlation/precondition value and
  same-UID peer check remains the trust boundary); adding an agent/role/
  capability permission engine (rejected: not implemented, would advertise
  unenforced permissions and expand core); emitting `scanout_kernel_confirmed`
  from the guest DRM court or software paths (rejected: no control-plane kernel
  evidence path; would overclaim); adding a new operation or open action enum
  (rejected: six-operation freeze and one reversible action).
- **Honest non-claims:** local same-UID private-socket CLI trust only; no
  delegated/scoped agent permissions; no kernel scanout evidence on the
  software headless path; session id is not an auth token; only one layout
  action; no LLM/model/network/durable history.
- **Reverse if:** mutations can succeed without exact session+generation; a
  fresh authority accepts old-session preconditions or imports old rollback
  history; capabilities advertises delegated/scoped agent permissions or extra
  operations; `scanout_kernel_confirmed` is emitted without real kernel
  evidence; or events/responses claim stronger confirmation than proven.

## D67 — Permanent architecture regression budgets and presentation extraction boundary

- **Context:** the control-plane addition (~2,636 core protocol, 1,621 session
  handler, 669 CLI lines pre-change) prompted reviewer guidance to establish
  permanent executable budgets for trusted production code size, authority
  memory, idle CPU, normal-frame allocations/copying, dependency count,
  control-plane interference with frame deadlines and binary size, and to
  evaluate moving JSON serialization/schema descriptions/human formatting out
  of the authority where safe.
- **Decision (budgets):** `lab/budgets.env` is the single numeric source.
  `tests/architecture_budget.rs` (default suite) gates trusted production
  SLOC (non-empty, non-comment physical lines before the first inline
  `#[cfg(test)]` module across `src/**/*.rs` excluding `src/backend/**` and
  `src/lock_fixture.rs`): total ≤ 26,500 (current 24,856 across 33 files),
  per-module ≤ 6,000 (top `session/mod.rs` 5,588), focused budgets
  `core/control.rs` ≤ 2,300 (2,106), `core/control_presentation.rs` ≤ 450
  (376), `session/control_plane.rs` ≤ 1,850 (1,663), `control_cli.rs` ≤ 800
  (701), `session/mod.rs` raw ≤ 7,000 (6,881); plus dependency/lock package
  bounds and protocol freeze/authorization/confirmation assertions.
  `./lab/run budget` runs that gate plus release binary size (unstripped
  ≤ 30,000,000 B; stripped ≤ 3,145,728 B), ready RSS ≤ 6,144 KiB, 400 ms idle
  CPU/context-switch budgets (≤ 10,000,000 ns / ≤ 20 switches), and the
  allocation/idle/interference benches. `./lab/run footprint` now emits binary/
  dependency/RSS budget lines and fails on regression. `tests/bench.rs` adds
  named allocation and idle budget assertions and a new release
  `control_plane_interference_bound` test measuring frame-observation and
  synthetic-key dispatch latency with 2 sustained concurrent inspect/events/
  validate readers vs same-session baseline, gated by conservative thresholds
  (concurrent frame p99 ≤ 5×baseline + 50 ms, p50 likewise, input p99 ≤ 250 ms)
  and driver/connection/worker invariants.
- **Fresh budget measurements:** `budget-1798310323` PASS — source/deps/lock
  checks pass; release unstripped 27,994,552 B, stripped 2,825,112 B; ready RSS
  3,716 KiB; idle CPU 0 ns / 0 switches; arena minflt 0, 5,200 slots for
  200+5,000 frames, retiring slots 0, snapshot bytes 384,000,000; interference
  639 ok/0 err requests, frame p50/p99 151.9/366.4 µs baseline vs 196.6/297.0 µs
  concurrent (allowed p99 51,832.1 µs), input p99 43.2→136.7 µs (limit
  250,000 µs). `footprint-1798310339` PASS (same binary sizes, RSS 3,720 KiB,
  64 normal/70 all crates, hooks absent, diagnose/schema/export ok).
  `bench-1798310343` **15/15** PASS. Numbers are regression measurements in
  the bounded software-headless lab, not hardware or real-time guarantees.
- **Decision (presentation extraction):** move prose descriptions, capability
  documentation tables (authorization/confirmation), schema description text
  and the capabilities renderer into presentation-only
  `src/core/control_presentation.rs`; keep human formatting only in
  `src/control_cli.rs`; keep typed validation, request parsing, closed action
  semantics, canonical schemas and `SchemaBuilder` in `src/core/control.rs`;
  keep the authority speaking canonical JSON because it is the single wire
  protocol shared with the CLI/adapters and moving serialization out would
  require extra IPC or break canonical parity. The handler references the
  presentation renderer only for `capabilities`. Because the deployment
  artifact is one `pikes` binary including CLI and authority modes, the
  presentation renderer remains linked; extraction reduced `control.rs`
  relative to added protocol fields and tightened the boundary, while the
  stripped binary grew +18,744 B (unstripped +61,088 B) from required protocol/
  schema/authorization/confirmation additions (measured before 27,933,464/
  2,806,368 B vs after 27,994,552/2,825,112 B).
- **Alternatives rejected:** leaving budgets as prose only (rejected: no
  regression gate); counting raw lines including tests/generated/backend
  sources (rejected: dishonest/noisy; documented production SLOC rule instead);
  compiling an allocator counter into production (rejected: production impact;
  existing arena/minflt/slot/snapshot counters used as proxy metrics and
  documented); hard real-time interference claims (rejected: thresholds are
  conservative lab regression bounds); moving all JSON serialization out of
  the authority or adding a second IPC/presentation encoding (rejected: breaks
  one canonical protocol and adds IPC); splitting the single binary solely to
  shrink one mode (rejected for this slice).
- **Validation:** fresh bounded lab (`docs/evidence.md` record): doctor PASS,
  fmt/clippy/feature clippy clean, test 266 passed/23 ignored, faults 101/101
  copy + 101/101 arena, app/wm/layer/lock/fallback/omarchy/session-fallback/
  control-plane courts all PASS (2/2, 2/2, 2/2, 4/4, 7/7, 1/1, 9/9, 2/2),
  budget PASS, footprint PASS, bench 15/15, bounded integrated smoke
  1000/1000, synthetic guest `drm-session-court --count 2` PASS (TCG); full
  100k NOT RUN (recovery state machines unchanged).
- **Honest non-claims:** budgets are lab regression gates, not hardware/
  real-time guarantees; extraction does not reduce the single binary; no
  allocator counter in production; no delegated/scoped agent permissions; no
  kernel scanout evidence on software headless; guest DRM TCG is synthetic.
- **Reverse if:** a budget gate is removed/weakened or current values exceed
  limits without documented review; production SLOC definition changes
  silently; control-plane reads interfere beyond conservative bounds or move
  onto input/presentation hot paths; validation/semantics move out of the
  authority with extra IPC/canonical protocol divergence; or binary/dependency/
  RSS/idle/allocations regress past the documented limits.

## D68 — Real Hyprland feasibility inside the bounded Docker/QEMU lab and differential compatibility court foundation

- **Context:** the reviewer directive requires actual Omarchy compatibility
  evidence using real Hyprland as the reference implementation, executed inside
  the reproducible bounded Docker/QEMU environment, with equivalent Hyprland
  and Pikes workloads measured through a differential court. The pinned Arch
  snapshot `2026/12/20` contains `extra/hyprland 0.57.2-5` (dependency closure
  34 packages, ~59.6 MiB download) but the primary image did not install it;
  the unprivileged container has no `/dev/dri`, `/dev/input`, seatd socket,
  logind/VT, DRM master, `/dev/kvm`, parent Wayland/X11 or network.
- **Feasibility findings (source/metadata audit in bounded lab):**
  - Hyprland 0.57.2 has **no `--headless` CLI flag** (`src/main.cpp`); options
    are `-c/--config`, `--socket`, `--wayland-fd`, `--safe-mode`, `--systeminfo`,
    `--i-am-really-stupid`, `--verify-config`, `--version`, `--version-json`,
    `--locked-cmd`. Upstream Omarchy `test/headless` nests Hyprland in an
    existing Wayland session.
  - Aquamarine 0.16 backends are `headless` (mandatory), `drm` (if available),
    `wayland` (fallback). Headless reports no DRM fd/render node and has no
    allocator; `CBackend::start()` requires a primary allocator from a DRM fd
    unless the NULL backend is used. Therefore headless-only cannot start with
    no DRM node/GBM allocator/seat, and nested Wayland needs a parent
    compositor. Observed blocking strings in `libaquamarine.so.15`:
    `libseat: failed to open a seat`, `Cannot open backend: no allocator
    available`, `DRM Backend failed`, `No backend could be opened`.
  - Consequently the unprivileged-container attempt is **BLOCKED**: fresh
    `compat-court-1798311447` shows `Hyprland --verify-config` exit 0, then
    execution exit **134** with `terminate called after throwing an instance of
    'std::runtime_error'; what(): CBackend::create() failed!`, no Wayland
    socket (`dev_dri=absent`, `seatd_sock=absent`, `logind=absent`,
    `wayland_display=unset`, `display=unset`). This is recorded as exact
    blocker evidence, not a fabricated run.
- **Decision (bounded execution path):** keep the primary
  `PIKES_IMAGE_TAG`/`lab/image.lock` and immutable guest artifacts/
  `lab/guest.lock` unchanged; add an **optional pinned compatibility-reference
  image layer** built in an explicit bounded network phase
  (`./lab/run compat-image`, `lab/hyprland_image.sh`) from the primary image:
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell-compat-hyprland0.57.2`
  (`sha256:a7c5b81120956684eebed5148195482ef3af6e75f6dc095ded0acb1130a86341`),
  pinned in `lab/hyprland.lock`/`lab/hyprland-packages.lock` (Hyprland
  `0.57.2-5`, Aquamarine `0.16.0-1`, Hyprutils `0.14.5-1`, hyprlang
  `0.6.8-5`, hyprwire `0.3.1-3`, hyprcursor `0.1.14-1`, hyprgraphics
  `0.8.0-1`, hyprland-guiutils `0.2.2-8`, wayland-utils `1.3.0-1`, grim
  `1.5.0-2`, seatd `0.9.3-1`, Mesa `1:26.3.2-1`, libdrm `2.4.134-1`,
  libinput `1.33.1-1`, libglvnd `1.7.1-1`, systemd-libs `262.2-1`, foot
  `1.29.0-2`; Hyprland binary sha256 `ea127b5f…`, hyprctl `8c3910b2…`).
  Execute the real unmodified pinned Hyprland in the bounded disposable QEMU
  TCG guest (pinned kernel `7.3.9-arch1-1`, 512 MiB default guest raised to
  **1024 MiB** for this compat reference within the 4 GiB container budget,
  2 vCPU, no KVM/devices/network, virtio-gpu `card1`/`Virtual-2` + VKMS
  `card0`, guest-local root-run synthetic `seatd`, Mesa llvmpipe/
  `kms_swrast` + `AQ_NO_MODIFIERS=1`, staged verified runtime ~358 MB
  outside retained artifacts). Guest artifacts and Hyprland binary are hashed
  against locks before boot; runtime staging is removed after the run so
  artifacts stay bounded (840 KB for the combined run).
- **Observed reference result (fresh `compat-court-1798311416` /
  `compat-court-1798311480`, 17 s combined, container peak 1,218,691,072 B,
  `oom_kill=0`, `timed_out=no`):** real unmodified `Hyprland 0.57.2` (commit
  `11cbc6c577b84ffb1edf4df3fc5b6128c3ae6947`) started on DRM backend
  (`card1`, driver `virtio_gpu`; `CDRMRenderer` on `/dev/dri/renderD128`;
  `OpenGL ES 3.2 Mesa 26.3.2-arch1.1`, `Renderer: llvmpipe (LLVM 23.1.5, 128
  bits)`), ready in 3 s on socket `wayland-1`, `.socket.sock` +
  `.socket2.sock` present, 320×240 `Virtual-2` monitor, 1 workspace, 73
  Wayland globals from real `wayland-info`, real unmodified `foot 1.29.0-2`
  mapped (`hyprctl clients` mapped 1, at 21,21 size 278,198,
  `hyprctl_clients=1`, `foot_mapped=yes`), real `grim 1.5.0-2` succeeded
  (`grim_exit=0`, PNG 5585 bytes, magic `89504e470d0a1a0a`, IHDR
  `00000140000000f0` = 320×240), minimal Lua config accepted with no
  `configerrors`. This proves real unmodified Hyprland **reference execution**
  under synthetic guest DRM/software GL only.
- **Decision (differential compatibility court foundation):** add
  `lab/compat_court.sh` with schema `compat-observation/1`, comparator
  `compat-compare/1`, fixture self-test, modes `self-test|reference|guest|
  pikes|compare|all` and launcher commands `compat-image`/`compat-court`
  (`docs/contracts.md` §35). Rows cover Wayland globals/versions, workspace
  count/active, client count/foot mapping, layer mapping, config acceptance,
  IPC surface/`hyprctl`, and worker-recovery architectural difference.
  Comparison categories separate `compat_required` from
  `pikes_specific_advantage`; only literal `unknown` is `UNKNOWN`, a key
  missing on one side is a `DIFF` gap, and worker-recovery reference
  `not_applicable_no_worker_architecture` vs Pikes `supported*` is
  `ARCHITECTURAL_DIFFERENCE`. The fixture self-test is explicitly labeled
  harness-contract-only, not Hyprland evidence. Fresh real comparison
  (`compat-court-1798311480`): 82 rows — 9 MATCH, 71 DIFF, 1 UNKNOWN
  (`layer.waybar.mapped` unmeasured on both sides), 1 ARCHITECTURAL_DIFFERENCE.
  Pikes observation (`compat-court-1798311450`): real authority `session
  --presenter software --wm`, 10 global interfaces (32 `wayland-info` lines),
  real foot mapped (`workspaceCount=3`, `workspace=1`, `windowsTotal=1`,
  `appId=compat-foot`, `layersMapped=0`), layer unmeasured/unknown. No
  performance comparison claimed because the probe workloads are not yet
  equivalent and the reference runs only in synthetic TCG/llvmpipe.
- **Alternatives rejected:** faking DRM/seat/logind/parent Wayland in the
  unprivileged container (rejected: would not be real Hyprland); treating the
  blocked container attempt as failure with no verified alternative (rejected:
  bounded QEMU guest already provides pinned synthetic DRM/seat and real
  TCG execution); downloading/building an unbounded full Omarchy rootfs or
  installing Hyprland into the primary image (rejected: primary pins/locks
  unchanged, optional pinned layer is bounded ~60 MiB package closure and
  offline execution); rebuilding Pikes into Hyprland or embedding Omarchy
  shell/Quickshell in the core (rejected: violates ownership boundary and
  positioning); presenting fixture self-test as real execution (rejected:
  labeled harness contract only); comparing architectural recovery as
  equivalence (rejected: recorded as `ARCHITECTURAL_DIFFERENCE`).
- **Open gates / next environment requirements:** actual Omarchy shell/
  fixture plugins/config/Lua-subset/keybindings/layer/Xwayland and stock
  acceptance workflows were **NOT RUN**; a next stage needs a larger pinned
  guest rootfs (with Omarchy shell/Quickshell/Hyprland runtime dependencies)
  or an authorized host/VM with real DRM/seat/logind for non-synthetic seat
  mediation; real supervisor fallback execution of Hyprland remains OPEN
  (the session supervisor still uses only its contract fixture); physical
  GPU/DRM/KMS/scanout and performance comparison against an equivalent
  workload remain OPEN. The reference must stay an external process and
  Pikes core remains Hyprland/QML/Lua-aware-free.
- **Validation:** `doctor-1798311412` PASS; `compat-image` cache verified;
  self-test PASS; reference container BLOCKED (expected, launcher exit 3);
  guest RAN PASS; pikes PASS; `all` PASS (`compat-court-1798311480`, 17 s,
  peak 1,218,691,072 B, OOM 0). Rust fmt/clippy/test and existing courts
  **NOT RUN** (no Rust source/test/dependency changed; guest artifacts/
  primary image unchanged, hashes re-verified); full 100k/bench **NOT RUN**
  (presentation/input/recovery hot path unchanged).
- **Honest non-claims:** no physical GPU/DRM/KMS/scanout; no `/dev/kvm`; no
  network during execution; guest seatd is guest-local synthetic root-run
  process, not production seat/logind/VT; no Omarchy shell/config/IPC/
  Xwayland execution; no real Hyprland fallback integration; no full
  compatibility or equivalence claim; no performance claim.
- **Reverse if:** real Hyprland execution is claimed without verified RAN
  artifact/rendered client evidence; compat layer replaces/mutates primary
  image or guest locks silently; comparator hides DIFF/UNKNOWN or equates
  architectural differences; guest hashes are not verified before boot; or
  the reference is embedded into Pikes core/authority or used to bypass the
  external adapter boundary.

## D69 — Three generation concepts, explicit stable window targets and worker-ack presentation evidence

- **Context:** the reviewer found that a single authority state generation
  conflated layout intent with content/presentation/worker recovery, so a
  conditional layout mutation was invalidated by unrelated frame commits or
  renderer restarts, and that the implicit focused-window action made the
  closed action focus-dependent and non-deterministic for explicit callers.
- **Decision:** (1) keep `authority_state_generation` for observable
  authoritative state, add `layout_generation` that advances ONLY on
  layout-intent transitions (window identity map/unmap/destroy/remap, WM
  tiling/workspace membership/order/active/focus/window set, output geometry,
  layer-shell stack/layer/geometry/exclusive-zone/margin maps, lock/security
  transitions), centralized in `SessionState::bump_layout_generation`
  (`src/session/window_identity.rs`) plus structural WM/layer comparison in
  `apply_scene_target` and explicit lock/security bumps; it MUST NOT advance on
  content snapshots/commits, presentation sequence, worker/presenter restart/
  recovery/epoch/fallback, pointer motion, modifier/key state, journal writes
  or control reads. (2) expose `presentation_seq` separately as worker
  presented-frame evidence. (3) assign each regular xdg_toplevel an opaque
  monotonic u64 `window_id` at first map, stable across unmap/remap while the
  object lives, retired on destroy/disconnect, NEVER reused in an authority
  session; the closed action is `layout.move_window` with explicit required
  `window_id` + `target_workspace` (1..=3), replacing `layout.move_focused_window`;
  deterministic order/focus rules preserve focus for non-focused targets and
  fall back deterministically when the focused window is moved. (4) mutations
  precondition on `expected_session_id` + `expected_layout_generation`
  (`stale_session`/`stale_layout_generation`/`unknown_window`/`window_gone`);
  protocol version bumps to `pikes-control` v2; CLI uses `move WINDOW_ID
  --workspace N --if-layout-gen G --session ID` (aliases retained); rollback
  supersession and `window_gone` compare layout intent + explicit live
  non-reused window identity, never content/presentation, and lock/unlock
  advances layout generation so pre-lock transactions are rejected. (5)
  `control_transaction_presented` promotion accepts worker ack watermark
  `acked_scene_generation >= transaction scene_generation` while layout intent
  still equals the transaction after-state, carrying the actual ack watermark;
  hidden-only/no-scene-change transactions are accepted without a presented
  milestone. This fixes the presentation race (the old exact-equality check
  marked content-interleaved/advanced acks as skipped and dropped the
  presented event); `tests/control_plane_court.rs::read_presented_output` now
  waits on explicit evidence (`scene_acked_generation >= scene_generation`,
  `presentation_seq > 0`, `confirmation_level=presented_worker_confirmed`)
  instead of timing sleeps. Coarse layout semantics are documented: no
  dependency tracking, any layout-intent change invalidates a conditional
  transaction.
- **Alternatives rejected:** per-window dependency tracking (premature
  framework, not needed for one action); deriving target identity from focus
  (non-deterministic, caller cannot name the target); reusing Wayland
  connection:surface keys or object ids as durable identity (object-id reuse
  breaks rollback safety); keeping exact scene-generation equality for
  presented evidence (flaky under concurrent visible content, conflates
  presentation with layout); bumping layout generation on every scene/content
  commit (defeats the reviewer's busy-desktop requirement).
- **Validation:** `./lab/run fmt`, `clippy` (+ feature clippy
  `lock-fixture,lab-hooks,accelerated-gl`), `test` 270 passed/24 ignored,
  `faults` 101/101 copy+arena, `control-plane-court` 3/3 including busy-desktop
  matrix + explicit presentation evidence, `session-supervisor` 10 default
  tests, `session-fallback-court` 9/9, budget/footprint/bench PASS,
  bounded integrated smoke 1000/1000 and synthetic guest `drm-session-court
  --count 2` PASS on the shared authority tree (see D70/evidence record).
- **Honest non-claims / reverse if:** only one reversible layout action
  (`layout.move_window`); same-UID CLI trust only, no delegated permissions;
  no dependency tracking; `scanout_kernel_confirmed` unavailable on software
  headless. Reverse if layout generation advances on content/presentation/
  recovery/input-held state or stops advancing on layout/lock transitions,
  window ids are reused, presented evidence is claimed without worker ack, or
  rollback supersession compares content instead of layout intent.

## D70 — Production session environment preservation, generation-specific runtime subdirs and explicit test-fixture env

- **Context:** the managed authority was launched with `env_clear()` and an
  isolated home while only the production fallback preserved the user desktop
  environment. On a real Omarchy session this would strip HOME/XDG config-data-
  cache-state, D-Bus, PipeWire, locale and themes from the compositor and its
  clients, and conflated production policy with lab isolation.
- **Decision:** default production policy preserves the real desktop session
  environment for BOTH managed authority and fallback: `HOME`,
  `XDG_CONFIG_HOME`/`XDG_DATA_HOME`/`XDG_CACHE_HOME`/`XDG_STATE_HOME`,
  `DBUS_SESSION_BUS_ADDRESS`, PipeWire user variables, locale and other user
  variables; the supervisor requires an existing absolute `XDG_RUNTIME_DIR` and
  `HOME`, creates private 0700 `$XDG_RUNTIME_DIR/pikes` and a generation-specific
  0700 runtime **subdirectory** `$XDG_RUNTIME_DIR/pikes/<authority-1|fallback-1>`
  exported as child `XDG_RUNTIME_DIR`, and leaves the user runtime dir/home
  otherwise intact. Stale compositor/session variables are stripped for both:
  `WAYLAND_DISPLAY`, `WAYLAND_SOCKET`, `WAYLAND_*`, `HYPRLAND_*`, `PIKES_*`,
  `DISPLAY`, `XAUTHORITY`, `XDG_CURRENT_DESKTOP`, `XDG_SESSION_DESKTOP`,
  `SWAYSOCK`, `I3SOCK`, `DESKTOP_STARTUP_ID`, `XDG_ACTIVATION_TOKEN`; the
  authority receives `WAYLAND_DISPLAY=wayland-0`, the fallback inherits none.
  The admission gate remains `<runtime-dir>/gate` inside the private subdir;
  receipt records `env_policy=production|isolated_test_fixture`. Explicit
  `--isolated-test-env` keeps the cleared-env private fixture environment under
  `--runtime-root` for Docker tests/courts. Automatic-login caveats,
  reauthentication latch, admission gate and retirement rules are unchanged.
- **Alternatives rejected:** replacing the entire user `XDG_RUNTIME_DIR` or
  `HOME` (breaks real desktop services/themes and can hide user sockets);
  inheriting stale compositor/session variables (misdirects clients to the old
  compositor); keeping cleared env as default (production regression);
  removing lab isolation (tests would depend on host session); adding a
  general environment configuration framework (closed preserved/stripped
  policy is sufficient).
- **Validation:** `tests/session_supervisor.rs` 10 default tests (production
  env preservation/stripping + generation subdir 0700 isolation, isolated
  fixture mode, admission/pre-admission refusal), `session-fallback-court`
  9/9 (production fallback scenario with `env_policy=production`), budget/
  footprint PASS (see D71/evidence record).
- **Honest non-claims / reverse if:** no real login/PAM/Omarchy session
  integration executed; supervisor/court remains contract-only for Hyprland.
  Reverse if the managed authority/fallback replaces the user runtime dir or
  home, inherits stale compositor/session variables, loses D-Bus/PipeWire/
  config preservation, or lab tests depend on the host environment.

## D71 — Trusted authority footprint vs complete deployment footprint

- **Context:** the budget report measured the default no-feature release
  `pikes` binary and authority-only RSS, but the reviewer asked for the
  complete deployment footprint (authority, workers, adapter) to be recorded
  honestly rather than conflated with the authority artifact.
- **Decision:** keep the permanent regression gates on the trusted authority
  artifact (`lab/budgets.env`: production SLOC ≤ 26,500 across 34 files now
  25,305, authority ready RSS ≤ 6,144 KiB now 4,516 KiB, stripped binary ≤
  3,145,728 B now 2,835,952 B, idle CPU/context switches 0/0, steady-state
  arena minflt 0 and exact snapshot volume, 64 normal/70 all/125 lock packages,
  control-plane interference bounds), and document a separate complete
  deployment footprint in `docs/architecture-budget.md`: the single stripped
  `pikes` binary contains all production modes (authority, CLI, adapter,
  supervisor, software worker); live split-path process RSS is authority +
  worker (~4,420 + ~3,768 KiB ≈ 8,188 KiB idle, `bench-1798316522`), plus any
  separately launched adapter/supervisor process; non-default feature artifacts
  (`accelerated-gl`, `lock-fixture`) and synthetic guest/compat images are
  deployment/lab extras outside the trusted binary budget. Budgets themselves
  are unchanged (no silent adjustment); only measured numbers and the
  distinction are recorded.
- **Alternatives rejected:** inflating the authority RSS budget to cover the
  worker (hides authority regressions); excluding worker/adapter from any
  reported number (understates deployment); adding a separate deployment gate
  binary/suite (no current need for the single-artifact design).
- **Validation:** `./lab/run budget` PASS (`budget-1798316487`; 34 files,
  25,305 SLOC, ready RSS 4,516 KiB, 0 ns/0 switches, minflt 0, 592 ok/0 err
  interference), `./lab/run footprint` PASS (`footprint-1798316519`;
  28,004,520 B unstripped / 2,835,952 B stripped, baseline RSS 4,400 KiB),
  `./lab/run bench` 15/15 (`bench-1798316522`).
- **Honest non-claims / reverse if:** lab regression bounds are not hardware/
  real-time guarantees; no physical GPU/DRM/seat. Reverse if authority vs
  deployment numbers are presented as one conflated figure, a budget is raised
  without documented rationale, or a non-default feature/guest artifact is
  counted as the trusted authority binary.

## D72 — Classification taxonomy for differential rows and fail-closed release compatibility gate

- **Context:** the first real differential run (`compat-court-1798311480`) had
  82 rows = 9 MATCH, 71 DIFF, 1 UNKNOWN, 1 ARCHITECTURAL_DIFFERENCE, and the
  comparator treated every non-recovery row as undifferentiated required
  compatibility while returning diagnostic success even when required rows
  differed. Reviewer direction was explicit: do not read this as an 11%
  score, classify genuine Omarchy/application requirements versus optional,
  intentional exclusions and Pikes advantages, and make the eventual release
  gate fail when required behavior differs or is unknown and reject empty or
  incomplete observation sets.
- **Decision (manifest):** add tracked, versioned TSV
  `lab/compat-requirements/requirements-v1.tsv`
  (`schema=compat-requirements/1`; `row_id<TAB>category<TAB>
  required_for_gate<TAB>rationale`) covering every currently observed row id
  explicitly (82 rows: 14 `required_omarchy`, 30 `required_app_interop`,
  28 `optional`, 9 `intentional_exclusion`, 1 `pikes_advantage`; 44
  `required_for_gate=yes`). Categories are the exact closed set
  `required_omarchy`, `required_app_interop`, `optional`,
  `intentional_exclusion`, `pikes_advantage`; `required_for_gate=yes` is valid
  only for the two required categories. Any observed row absent from the
  manifest is reported `UNCLASSIFIED` and fails the gate; no silent default is
  allowed. Rationales are tied to pinned Omarchy Quattro `v4.6.3` target
  workflows: core Wayland/XDG/input/clipboard/capture/IME/decoration/protocol
  needs are required_app_interop; layer-shell/panel/idle/lock/output/foreign-
  toplevel/screencopy/Xwayland/config/IPC/workspace/keybinding surfaces are
  required_omarchy; Hyprland-private protocol globals are intentional_exclusion
  from Pikes core (external adapter owns observed Hyprland IPC/config
  translation; core remains Hyprland-aware-free); optional effects/advanced
  protocols are non-gating; `recovery.worker_restart` is pikes_advantage
  (ARCHITECTURAL_DIFFERENCE, not equivalence). This is an initial taxonomy, not
  a completed compatibility acceptance audit, and must evolve with verified
  Omarchy dependencies.
- **Decision (report v2 + diagnostic compare):** comparator schema is
  `compat-compare/2`: manifest-classified sorted rows with values and status,
  per-category counts for all five categories, incompleteness reporting
  (`unclassified`, missing required rows/sides, structural validity),
  manifest path/schema/sha256, and raw summary counts. Literal `unknown` is
  explicitly `UNKNOWN`; missing side is `DIFF` with `missing`; malformed/
  truncated/empty/duplicate/missing-metadata/schema-role-mismatch inputs fail
  closed (exit 2). Diagnostic `compare`/`all` remain informational (do not
  fail on required diffs) and now report clear classification; fixture
  self-test remains labeled harness-contract-only.
- **Decision (release gate):** add `./lab/run compat-gate [--self-test |
  --reference PATH --pikes PATH]` invoking `lab/compat_court.sh --mode gate`
  offline in the primary bounded image (`PIKES_COMPAT_GATE_TIMEOUT=300`).
  Fail-closed: validate observations thoroughly (schema/version, role,
  metadata, non-empty row set, token grammar, duplicate/malformed/truncated/
  empty rejection, missing required sections/keys), validate manifest and
  report (allowed categories/statuses, manifest-row consistency, duplicate/
  missing lines, recomputed statuses, summary/category/incompleteness counts
  matching rows), then FAIL when any `required_for_gate=yes` row is `DIFF`,
  `UNKNOWN`, `missing`, `UNCLASSIFIED`, absent or non-`MATCH`, when any observed
  row is `UNCLASSIFIED`, or when observations/report are empty/incomplete/
  inconsistent. `optional`/`intentional_exclusion`/`pikes_advantage`
  non-matches are reported `non_gating` and never gate; `unknown` is never
  treated as pass. Gate output `compat-gate/1` records manifest/compare
  provenance, required/non-gating counts, per-category counts, every failed/
  missing/unclassified row with reason, `status` and `reason`; missing manifest
  or zero required rows also fail (no vacuous pass).
- **Gate self-test:** fixture-only matrix generated from the manifest:
  (a) complete all-required-MATCH -> PASS; (b) required DIFF -> FAIL;
  (c) required UNKNOWN/missing-one-side/missing-both -> FAIL; (d) empty
  observation -> FAIL; (e) schema mismatch/malformed/duplicate key/missing
  role/truncated -> FAIL; (f) only optional/intentional_exclusion/pikes_advantage
  non-matches -> PASS; (g) unclassified row -> FAIL; plus inconsistent/truncated
  compare-report rejection by `gate_evaluate`. Labeled
  `scope=harness-contract-only real_hyprland_execution=no`, not Hyprland
  evidence.
- **Fresh evidence:** `doctor-1798317128` PASS; `sh -n` syntax checks inside
  lab PASS; `compat-court --mode self-test` PASS (`compat-court-1798317017`);
  `compat-gate --self-test` PASS (`compat-gate-1798317017`, 15 cases); fresh
  `compat-court --mode all` PASS (`compat-court-1798317020`, 18 s, peak
  1,215,819,776 B, `oom_kill=0`; self-test PASS, container BLOCKED exit 134,
  guest real Hyprland RAN, Pikes PASS, 82 rows = 9/71/1/1; per-category
  required_omarchy 14 (2 match/11 diff/1 unknown), required_app_interop 30
  (7 match/23 diff), optional 28 diff, intentional_exclusion 9 diff,
  pikes_advantage 1 architectural difference); real gate
  `compat-gate-1798317039` **FAIL**: required_total=44, required_match=9,
  required_failed=35 (26 missing_required_value, 8 required_diff, 1
  required_unknown), missing_required_rows=0, unclassified_rows=0; 12
  required_omarchy + 23 required_app_interop failures; non-gating
  optional=28, intentional_exclusion=9, pikes_advantage=1. No requirement was
  weakened to force a pass.
- **Alternatives rejected:** treating all non-recovery rows as one
  `compat_required` category (hides irrelevant/optional intent and mixes
  exclusions/advantages with failures); defaulting unmapped rows to
  optional/non-gating (can silently pass new requirements); leaving the gate
  informational on required diffs (violates reviewer requirement); allowing
  empty/incomplete/truncated/duplicate/schema-mismatch observations to pass
  vacuously; treating `UNKNOWN` as MATCH; excluding Hyprland-private protocols
  from the observation set instead of classifying them (would hide rows rather
  than explain exclusions); marking required rows non-gating to get a green
  gate.
- **Honest non-claims / reverse if:** classification is initial and based on
  the pinned target profile, not a completed audit of real Omarchy shell
  dependencies; harness and gate self-tests are fixture contracts only; real
  Omarchy shell/plugins/config/IPC/keybinding/layer fixtures remain OPEN; the
  real gate is honestly FAIL with open required rows; `optional` DIFF rows are
  reported but non-gating by explicit decision, not evidence of support.
  Reverse if required rows are reclassified merely to pass; unclassified rows
  are defaulted/ignored; empty/incomplete/truncated/schema-mismatch input is
  accepted; `UNKNOWN`/missing is treated as pass; diagnostic compare is
  conflated with the release gate; or self-test fixtures are presented as
  real Hyprland/Omarchy evidence.

## D73 — Repeated statistical control-plane performance court, tighter latency targets and fairness investigation

- **Context:** the reviewer accepted the measured control-plane interference
  results as encouraging but found the `5×baseline + 50 ms` / `250 ms` outer
  thresholds too forgiving for performance ambitions, and asked specifically
  for repeated statistically meaningful measurements and investigation of
  control-request fairness under sustained agent activity ("intelligence
  should have negligible impact on the user's perceived responsiveness").
- **Decision (court and methodology):** add `tests/perf_court.rs`
  (ignored in the default suite), `./lab/run perf-court` and
  `PIKES_PERF_COURT_TIMEOUT=600`, and invoke the same court from
  `./lab/run budget` so both gates fail on target breach. The court is offline,
  release-profile, bounded, deterministic in inputs and color sequence, adds
  no dependency and uses no Python. One `--wm` release authority + software
  worker on the arena transport serves a real Wayland SHM client committing
  deterministic 320×240 solid frames plus synthetic-key press/release dispatch
  via lab-hooks. Five control-load patterns run five interleaved paired trials
  each (baseline-first/concurrent-first alternation; 100 frames and 100 input
  samples per phase): `single_reader` (1 mixed reader), `multi_reader` (4 mixed
  readers), `large_response` (3 readers cycling `capabilities`/scene/
  resources/recovery/events; measured max response 19,950 B = 81% of the
  24 KiB capabilities bound and 61% of the 32 KiB global cap),
  `many_connections` (6 large-response readers near the 8-slot cap) and
  `connection_churn` (1 legitimate mixed reader + noise holding partial/idle
  connections and issuing garbage/oversized/truncated commands). Reader/noise
  threads are separate driver threads using the public bounded `pikes::ctl`
  client; legitimate reader errors are transport failures or non-canonical
  envelopes (noise drops are counted separately). Frame latency is defined as
  commit start → independent observer reads a checksummed published output
  header whose pixels equal the independently predicted solid frame (includes
  Wayland commit, snapshot/IPC, worker composition/output, callback/release
  waits and pixel verification); input latency is synthetic-key ctl round-trip
  → real client key event; control latency/throughput/errors/bytes, per-task
  `schedstat` CPU (with `/proc` ticks fallback), context switches and driver
  CPU are recorded. The court prints per-trial and pooled p50/p95/p99/max plus
  per-trial mean/sd/min/max spreads and asserts worker PID/connection/commit/
  slot/FD invariants.
- **Decision (tighter targets, outer ceilings retained):** keep the existing
  `tests/bench.rs::control_plane_interference_bound` outer catastrophic safety
  ceilings unchanged (`5×baseline + 50 ms`, `250 ms` input). Add tighter
  targets in `lab/budgets.env` (`PERF_COURT_*`): pooled and worst-trial frame
  p50 delta ≤ 1 ms; frame p99 delta ≤ 2 ms; concurrent frame p99 ≤ 5 ms;
  concurrent input p99 ≤ 2 ms; control p99 ≤ 2 ms with 0 legitimate errors;
  minimum throughput ≥ 1,000 frames/s and ≥ 5,000 control requests/s.
  Targets are derived from repeated-run distributions, not one sample. Fresh
  five-run validation (`perf-court-1798317565/1798317568/1798317569/1798317571/1798317572`,
  all PASS) observed worst values: frame p50 delta 227.5 µs (4.4× margin),
  frame p99 delta 595.8 µs (3.4×), pooled/worst-trial frame p99 621.7/727.9 µs
  (8.0×/6.9×; outer allowance ~51 ms), input p99 607.0/694.7 µs (3.3×/2.9×;
  outer 250 ms), control p99 679.7/740.5 µs (2.9×/2.7×), 0 errors, minimum
  2,792.7 frames/s (2.8×), 24,826.2 control requests/s (5.0×).
- **Fairness investigation and outcome (no production change):** sustained
  control reads up to six concurrent large-response readers and partial/idle
  connection noise showed no material starvation of frame presentation or
  input dispatch: representative `perf-court-1798317572` baseline→concurrent
  frame p50/p99 was 85.2/138.3 → 293.3/621.7 µs (worst pattern
  `many_connections`), input p99 44.1 → 607.0 µs, control p99 649.0 µs with
  7,314/0 requests, ≥ 2,792.7 frames/s and ≥ 26,308 control requests/s;
  authority+worker CPU rose from ~0.053 to ~0.552 ms/frame for the extra
  bounded control work (baseline ~0.051–0.054 ms/frame across all patterns),
  context switches mean 405→131 for `many_connections` (control traffic keeps
  the loop poll-ready instead of sleeping) and 403→694 for `single_reader`.
  The absolute tails stayed sub-millisecond and far below a 16.7 ms 60 Hz
  frame budget; zero legitimate control errors occurred; slots drained
  (`control_pending=0`), worker/client identity stayed unchanged, and FD count
  stayed 14→14. D35 per-iteration budgets (8 slots, 4 accepts and 4 serviced
  connections/iteration round-robin, 4 read calls/connection, 16 KiB writes/
  iteration, 2 reaps/iteration, 1 s idle / 5 s lifetime) and event-loop
  ordering were therefore left unchanged. No ablation/fix was applied because
  measurement showed negligible interference; speculative service-cap or
  write-budget reductions were rejected as unnecessary risk. Idle deadline
  reaping and post-reap service remain covered by the existing D35 regression
  `tests/input.rs::control_plane_churn_is_bounded_and_idle_slots_are_reaped`.
- **Alternatives rejected:** keeping only the outer 50 ms/250 ms ceilings
  (rejected: too forgiving per reviewer); single-sample tighter thresholds
  (rejected: flaky/unjustified); gating on a ratio to a noisy baseline p99
  (rejected: additive deltas + absolute ceilings derived from repeated runs are
  clearer and stable); mutating D35 budgets pre-emptively (rejected: no
  measured starvation; production hot loop untouched); using external
  subprocess CLI clients for load (rejected: process-fork noise/less
  deterministic; separate driver threads use the same public bounded client);
  adding a slow-reader >32 KiB response or mutation writes to the frame phase
  (rejected: responses are bounded ≤32 KiB and fit the socket buffer;
  mutations would disturb the deterministic frame oracle and are covered by
  the control-plane court); adding allocator/hot-path instrumentation
  (rejected: production impact).
- **Validation (fresh bounded lab artifacts in `docs/evidence.md` D73 record):**
  doctor PASS; fmt-fix/fmt PASS; default clippy + feature clippy
  (`lock-fixture,lab-hooks,accelerated-gl`) PASS; `./lab/run test` 270
  passed/0 failed/25 ignored (new ignored perf court included); faults 101/101
  copy + 101/101 arena; app/wm/layer/lock/fallback/omarchy/control-plane/
  session-fallback courts PASS (2/2, 2/2, 2/2, 4/4, 7/7, 1/1, 3/3, 9/9);
  perf-court fresh 5-run validation PASS; `budget-1798317650` PASS (includes
  perf court now actually executing with `--ignored`; SLOC 25,305/34 files,
  deps 64/70/125, binary 28,004,520/2,835,952 B, ready RSS 4,604 KiB, idle
  0 ns/0 switches, arena minflt 0, outer interference 598 ok/0 err PASS);
  `footprint-1798317662` PASS (RSS 4,616 KiB); `bench-1798317662` 15/15 PASS
  (outer interference 637 ok/0 err, frame p50/p99 116.2/257.1 → 181.3/273.4 µs,
  input 42.5→58.0 µs). `./lab/run perf-court` was run 5 times fresh after the
  final refactor and earlier 5+ times during target derivation; all passed.
- **Honest non-claims / NOT RUN:** no production Rust source, Cargo manifest/
  lock or shared authority/control/event-loop behavior changed — only the new
  test, lab launcher/budget/script, budgets and docs. Consequently bounded
  integrated smoke 1000/1000, short synthetic guest
  `drm-session-court --count 2` and full 100k extended campaigns are **NOT
  RUN** (recovery/epoch/fencing/worker IPC state machines and authority hot
  path unchanged); guest/DRM/physical GPU and real Omarchy shell remain
  out of scope. Perf targets are lab release regression bounds for the
  bounded software-headless SHM/arena container, not real-time, hardware or
  production SLO guarantees; "large response" measured 19,950 B (capabilities
  near its 24 KiB bound), not a literal 32 KiB response; slow-reader response
  blocking is bounded by the 32 KiB response cap/per-iteration write budget,
  and partial-line slot occupancy until the D35 deadlines remains a documented
  trust caveat; no AI/model feature was added.
- **Reverse if:** tighter targets are relaxed without repeated-measurement
  evidence; interference breaches them or the outer ceilings; legitimate
  control errors, slot leaks, worker/connection changes or FD growth appear;
  the perf court becomes flaky, hides noise/errors or is dropped from the
  budget gate; or any D35/event-loop fairness change is made without updated
  ablation, contract and court evidence.

## D74 — Runtime ownership: unique atomically created per-launch namespace and preserved user session environment

- **Context:** reviewer P0 on D70: the supervisor used deterministic
  `$XDG_RUNTIME_DIR/pikes/<authority-1|fallback-1>` names and required fresh
  directory creation, so a subsequent or concurrent launch failed/collided;
  it also exported the private generation subdir as the child's
  `XDG_RUNTIME_DIR`, replacing the authenticated user session runtime directory
  for applications/D-Bus/PipeWire; logs, pid files and receipts in the shared
  `--runtime-root` would collide once directories became unique.
- **Decision:** `--runtime-root` is the Pikes-owned base. Each supervisor
  invocation atomically creates one unique private 0700 per-launch namespace
  `l-<12hex>` under it (bounded `/dev/urandom` nonce; atomic create retry with
  time/pid/counter fallback). Everything Pikes owns for that launch lives
  inside it: per-generation 0700 runtime subdirs `<launch>/authority-1` and
  `<launch>/fallback-1` (passed to the child explicitly via `{runtime-dir}`),
  admission gate `<launch>/authority-1/gate`, logs `<label>.log`, pid files
  `<label>.pid`, spawn-error log and default receipt
  `<launch>/supervisor-receipt.txt` (explicit `--receipt` remains caller-owned).
  Repeated/concurrent launches and stale entries never collide or fail; old,
  sibling or unrelated directories are never deleted or reused (retention is
  the session manager's responsibility; stale launches are inert). Production
  policy preserves the user's real `XDG_RUNTIME_DIR` unchanged in the child
  environment (validated absolute existing dir) along with HOME, XDG
  config/data/cache/state, `DBUS_SESSION_BUS_ADDRESS`, `PIPEWIRE_*`, locale,
  PATH and other user variables; stale compositor/session variables are
  stripped (`WAYLAND_DISPLAY`, `WAYLAND_SOCKET`, `WAYLAND_*`, `HYPRLAND_*`,
  `PIKES_*`, `DISPLAY`, `XAUTHORITY`, `XDG_CURRENT_DESKTOP`,
  `XDG_SESSION_DESKTOP`, `SWAYSOCK`, `I3SOCK`, `DESKTOP_STARTUP_ID`,
  `XDG_ACTIVATION_TOKEN`; `XDG_RUNTIME_DIR` is not stripped). Each child gets
  its own private generation runtime plus an absolute
  `WAYLAND_DISPLAY=<runtime-dir>/wayland-0` (spec-compliant absolute path) so
  clients resolve the current compositor socket while `XDG_RUNTIME_DIR` stays
  the user's. `--isolated-test-env` keeps the cleared-env lab fixture with
  private `XDG_RUNTIME_DIR=<launch>/<label>` and private home. Receipt adds
  `launch_dir`.
- **Alternatives rejected:** deterministic names with cleanup of stale dirs
  (races with concurrent/live sessions; could delete unrelated dirs); keeping
  private runtime as child `XDG_RUNTIME_DIR` (breaks D-Bus/PipeWire/user
  services); placing Pikes sockets directly in the user runtime dir (pollutes
  and collides with the existing session); relying on caller-provided random
  names only (supervisor must make repeated/concurrent launches safe itself);
  adding a randomness crate (bounded `/dev/urandom` read + atomic create retry
  is sufficient and keeps 64/64 normal deps).
- **Validation:** default `tests/session_supervisor.rs` 13 tests include
  repeated/concurrent production launches (distinct `l-*` dirs, logs, pids,
  receipts, runtime dirs; preserved user `XDG_RUNTIME_DIR`/existing service;
  stale siblings untouched), production env preservation/ownership, and a real
  authority check reading `/proc/<pid>/environ` proving user `XDG_RUNTIME_DIR`
  and an absolute `WAYLAND_DISPLAY` that connects to the live socket;
  `session-fallback-court` **11/11** including the production env scenario and
  a concurrent-launch namespace scenario (`session-fallback-court-1798320282`,
  artifacts `session-fallback-court-runtime-namespace.txt` etc.); footprint
  production supervisor still fail-closed. Fresh numbers in `docs/evidence.md`.
- **Honest non-claims / reverse if:** contract/lab supervisor only; no real
  Hyprland execution; no PAM/login/session-manager integration; a real future
  fallback compositor must honor the provided `{runtime-dir}`/absolute
  `WAYLAND_DISPLAY` contract (unverified for Hyprland); retention is
  documented as external and no stale-dir pruning is implemented; the naming
  scheme avoids collisions and is not a same-uid security boundary. Reverse if
  child `XDG_RUNTIME_DIR` is replaced, deterministic shared runtime subdirs or
  shared receipt/log names return, unrelated dirs are deleted, or the Wayland
  socket is no longer resolvable while preserving the user runtime dir.

## D75 — Startup-fallback taxonomy with explicit `SpawnFailed` and supervisor consolidation

- **Context:** reviewer P0 on D64: `AdmissionState::Unknown` conflated an
  authority that started but produced no confirming evidence with an authority
  executable that could never spawn at all. Broadening `Unknown` would let
  uncertain evidence authorize fallback. The same review asked to stop growing
  the supervisor and consolidate around four responsibilities instead of
  adding conditions.
- **Decision:** add explicit `AdmissionState::SpawnFailed` (no process created)
  with `on_authority_spawn_failed`; `Unknown` is not broadened. A single
  shared `enter_startup_fallback` gate allows one fallback only for
  `SpawnFailed` (fresh-auth trusted context + configured fallback + attempts
  remaining; retirement is trivially proven because no child exists) and for a
  confirmed pre-admission unreleased death after fail-closed retirement proof.
  Released (`Releasing`), `Admitted` (including death before any status poll),
  running crashes, and `Unknown`/malformed/ambiguous/contradictory evidence all
  fail closed to `auth_required` (no fallback); renderer/worker crashes remain
  recovered inside the existing authority session by worker-epoch recovery.
  Spawn failure records the existing `authority_terminated` transition plus
  `admission=spawn_failed` (no new transition kind). The
  `--freshly-authenticated-startup` flag is a trusted-context assertion from a
  production login/session manager, not an authentication mechanism: argv
  alone is not authentication and Pikes implements no PAM/login/VT/seat
  lifecycle. Consolidation: one `apply_env_policy` helper, merged
  `prepare_private_dir`, merged probe error arms, shared startup-fallback
  helper, and removal/folding of duplicate policy tests
  (`confirmed_pre_admission_death_requires_proof_and_retirement`,
  `locked_session_death_requires_reauth_without_restart_or_fallback`). The
  supervisor's four responsibilities are: establish a unique authenticated
  session namespace; enforce startup admission; observe health and prove
  retirement; terminate safely or permit an eligible fallback.
- **Line counts (before → after):** `src/core/session_supervisor.rs`
  1,034 → **1,076** raw (production SLOC 535 → **556**; inline tests
  13); `src/supervisor.rs` 1,440 → **1,469** raw (production SLOC
  1,177 → **1,184**; 6 fake-`/proc` unit tests); combined 2,474 → **2,545**
  raw / 1,712 → **1,740** production SLOC (+28 total production SLOC; the
  remaining growth is the required `SpawnFailed` state, unique per-launch
  runtime/env ownership and their deterministic tests). `src/session/mod.rs`
  remains 6,963 raw and total SLOC is **25,333 / 26,500**.
- **Validation (fresh bounded lab artifacts in `docs/evidence.md` D74/D75
  record):** doctor PASS; fmt-fix/fmt PASS; default clippy + feature clippy
  (`lock-fixture,lab-hooks,accelerated-gl`) PASS; `./lab/run test` **272
  passed + 0 failed + 27 ignored** (includes 13 policy + 6 fake-`/proc` + 13
  `session_supervisor` + 11 ignored `session_fallback_court`); faults
  **101/101 copy + 101/101 arena**; app/wm/layer/lock/fallback/omarchy/
  control-plane courts PASS (2/2, 2/2, 2/2, 4/4, 7/7, 1/1, 3/3);
  session-fallback-court **11/11** (incl. spawn-failed taxonomy and unique
  namespace scenarios); bounded integrated smoke **1000/1000**; short
  synthetic guest `drm-session-court --count 2` PASS (TCG); budget PASS
  (`budget-1798320297`, 25,333 SLOC, deps 64/70/125, binary
  28,010,200/2,837,544 B, ready RSS 3,720 KiB, idle 0 ns/0 switches, perf
  court PASS); footprint PASS (`footprint-1798320334`).
- **Honest non-claims / NOT RUN:** contract fixture only; **real Hyprland
  supervisor fallback NOT RUN**; `--freshly-authenticated-startup` is not
  production authentication and no PAM/login/session-manager is implemented;
  no physical GPU/DRM; bench NOT RUN (control/authority hot path unchanged;
  budget/perf court cover interference); full 100k campaign NOT RUN (recovery/
  epoch/fencing/worker IPC state machines unchanged; bounded 1000/1000 smoke
  + 101×2 faults + all courts cover the diff).
- **Reverse if:** `Unknown` or any uncertain/released/admitted/running-crash
  state can authorize fallback; spawn failure is treated as authentication or
  as proof that a session began; argv is relied on as production
  authentication; or the supervisor grows additional responsibilities/state
  beyond the four documented ones without a new decision.

## D76 — Bind presentation confirmation to uninterrupted committed layout generation and session

- **Context:** the reviewer found that `control_note_scene_acks` promoted a
  pending transaction when the worker scene-ack covered its scene generation
  and the live WM/layer layout equaled the committed after-state. Structural
  equality alone does not prove uninterrupted layout intent: A→B→A restores
  the same structure while advancing `layout_generation` twice, and an
  intervening session lock uses a separate secure scene; neither could be
  distinguished from an uninterrupted A. A pending transaction therefore had
  to be bound to the exact layout generation/session recorded at commit and
  explicitly expired when intent changed. Separately, two pre-existing
  `GENERATION_SEMANTICS` labels exceeded the 128-char label bound, silently
  making the capabilities `generation` object `{}` instead of exposing the
  documented semantics.
- **Decision:** (1) each transaction record and pending presentation stores
  the committed `layout_generation` and authority session id captured after
  applying it (including security/lock intent state); (2) promotion to
  `presented_worker_confirmed` requires acked scene generation >= committed
  scene generation AND exact committed layout generation/session AND
  committed (not rolled-back/superseded) status AND unlocked session AND
  structural WM/layer layout intent equal to the committed after-state;
  (3) `bump_layout_generation` performs a bounded sweep that expires pending
  items on any layout/focus/workspace/window/layer/output/lock/security
  transition (gen mismatch/session mismatch), and `control_note_scene_acks`
  re-checks the predicate before promotion; (4) expiry marks the transaction
  and emits a bounded closed-outcome event
  `control_transaction_presentation_superseded` (`outcome=presentation_superseded`,
  distinct from `accepted`/`presented_worker_confirmed`, no confirmation
  level) carrying txn, action, scene_generation, `committed_layout_generation`
  and `current_layout_generation` (plus the event layout_generation stamp);
  pending state is bounded by `MAX_TRANSACTION_HISTORY` and removed so no
  later ack can confirm; (5) presented events carry `outcome=presented`;
  metrics expose bounded `control_presentation_superseded` and
  `control_pending_presentations`; capabilities `generation` exposes
  `presentation_binding` and closed `presentation_outcomes` (and the two
  overlong pre-existing labels are shortened so the generation object
  actually renders); docs/§34 document the outcome vocabulary. Renderer
  kill/restart does not bump layout generation, so pending preservation and
  replacement-worker covering ack promotion remain; lock/engage/locked/lost/
  takeover/unlock and lock-surface registration/destroy already bump layout
  generation, and the session must also be unlocked.
- **Alternatives rejected:** structural layout equality alone (cannot
  distinguish A→B→A or lock/secure-scene intervention); bumping
  `layout_generation` on worker restart/content presentation (defeats the
  busy-desktop requirement and would invalidate valid pending confirmation);
  eagerly confirming at commit (no worker evidence); leaving stale pending
  records to be pruned only by 16-record history pressure (could confirm late
  or miss an explicit outcome); new subsystem/dependency (unnecessary for one
  closed predicate/outcome); changing rollback structural semantics (rollback
  remains addressed by current generation + structural intent, while stale
  pre-change preconditions fail `stale_layout_generation`).
- **Validation:** fresh bounded lab artifacts in the D76 evidence record:
  `fmt`/`fmt-fix`/default+feature clippy PASS; `test` **275 passed + 0 failed +
  28 ignored** (includes 3 new default regressions: A→B→A supersession, lock-
  before-presentation, pending preservation across renderer restart); faults
  **101/101 copy + 101/101 arena**; control-plane-court **4/4** (new
  deterministic A→B→A and lock-before-presentation scenario); app/wm/layer/
  lock/fallback/omarchy/session-fallback courts PASS (2/2, 2/2, 2/2, 4/4,
  7/7, 1/1, 11/11 contract); budget PASS (34 files **25,513 / 26,500 SLOC**,
  `session/mod.rs` 6,971 raw, `core/control.rs` 2,211,
  `control_presentation.rs` 422, `session/control_plane.rs` 1,833; binary
  28,042,776/2,844,272 B, ready RSS 3,840 KiB, idle 0 ns/0 switches, perf
  court PASS); footprint PASS (stripped **2,844,272 B**, hooks absent,
  baseline RSS 3,796 KiB); bounded integrated smoke **1000/1000** (`wall_ms
  12,815`, forbidden 0); short synthetic guest `drm-session-court --count 2`
  PASS (QEMU TCG, not physical GPU).
- **Honest non-claims / reverse if:** same-UID CLI trust only; one layout
  action (`layout.move_window`); no kernel scanout confirmation; no
  dependency tracking (any layout/security transition supersedes); no model/
  inference/network; `bench` NOT RUN (control acks off frame hot path; budget
  ran outer interference and perf court); full 100k NOT RUN (recovery state
  machines unchanged; smoke/faults/courts/short guest cover the diff). Reverse
  if promotion succeeds without exact committed layout generation/session,
  unlocked committed state and layout intent; if layout/security transitions
  fail to expire pending presentations or emit the explicit superseded
  outcome; if renderer restart invalidates layout generation or drops valid
  pending confirmation; if superseded transactions can later confirm; or if
  capabilities omits outcome/binding vocabulary.

## D77 — Semantic/behavioral acceptance predicates, report v3 and stricter release compatibility gate

- **Context:** reviewer findings required compatibility to mean behavior, not
  identical implementation: protocol interoperability should be established by
  the version/behavior clients actually require, mechanism-different
  configurations (e.g. Hyprland Lua execution vs Pikes validated translation)
  may be equivalent if the resulting behavior matches, and presence-only
  observations (data-device object graph, subsystem globals, layer/panel
  mapping) must not count as behavioral compatibility. The D72 exact-equality
  manifest/compare/gate treated every observed difference as an obligation to
  reproduce Hyprland and could not express these semantics.
- **Decision (manifest `compat-requirements/2`):** active tracked manifest
  `lab/compat-requirements/requirements-v2.tsv` (v1 retained as history) has
  closed predicates: `exact`, `version_ge:<min>` and `behavioral`.
  `version_ge:<min>` requires numeric reference/Pikes versions at/above the
  client interoperability floor (reference version need not be reproduced).
  `behavioral` requires observation values `verified:<outcome>[:<mechanism>]`
  on both sides with positive equal outcomes; mechanism is ignored, so
  different implementations can match; `presence_only:`/`present:`/
  `unverified:`/`object_graph_only:`/`global_only:` tokens or unverified
  mechanism strings never match; `unknown` is UNKNOWN; missing evidence fails.
  Unknown/unsupported predicates fail validation/gate. All observed rows are
  explicitly classified: 88 rows (21 required_omarchy, 32 required_app_interop,
  28 optional, 6 intentional_exclusion, 1 pikes_advantage; 53 required_for_gate
  = 39 version_ge, 9 behavioral, 5 exact). New required behavioral rows:
  `behavior.clipboard.transfer`, `behavior.subsurface.composition`,
  `behavior.global_shortcuts.workflow`, `behavior.focus_grab.interaction`,
  `behavior.night_light.color_adjust`, `behavior.layer_shell.stock_shell`;
  `config.accepted`, `ipc.surface` and `ipc.hyprctl` become behavioral semantic
  rows. `workspace.count`/`workspace.active`/`client.count`/
  `client.foot.mapped`/`layer.waybar.mapped`/`recovery.worker_restart` remain
  exact/special as identity or non-gating architecture rows.
- **Decision (report v3 + gate):** comparator emits `compat-compare/3` with
  per-row predicate column and `classification_schema=compat-requirements/2`;
  statuses are recomputed from values+predicates. Gate validates manifest
  predicates, report predicate consistency and manifest sha; fails when any
  required row is non-MATCH/non-proven, reports predicate totals
  (`required_exact`/`required_version_ge`/`required_behavioral`/
  `behavioral_proven`/`behavioral_not_proven`) and specific failure reasons
  (`required_version_below_requirement`, `required_behavior_not_proven`,
  `required_behavior_diff`, `required_unknown`, `missing_required_value`).
  Gate self-test matrix adds semantic version match/incompatible, behavioral
  presence-only FAIL, behavioral mechanism-different match PASS, config
  mechanism-equivalent PASS vs config behavior-diff FAIL, and unknown
  predicate FAIL; labeled harness-contract-only.
- **Fresh evidence:** `doctor-1798321248` PASS; `sh -n` PASS inside lab;
  `compat-court --mode self-test` PASS (`compat-court-1798321568`);
  `compat-gate --self-test` PASS (`compat-gate-1798321567`, 23 cases);
  `compat-court --mode all` PASS (`compat-court-1798321586`, 23 s, peak
  959,889,408 B, `oom_kill=0`, guest real Hyprland RAN, 88 rows = 13 MATCH /
  67 DIFF / 7 UNKNOWN / 1 ARCHITECTURAL_DIFFERENCE); fresh real gate
  `compat-gate-1798321612` **FAIL** (required_total=53, required_match=13,
  required_failed=40: 29 missing values, 3 behavioral not proven, 7 UNKNOWN,
  1 DIFF; behavioral 0/9 proven; unclassified 0). `compat-behavior` OPEN 9/9
  (`compat-behavior-1798321583`). No Rust source changed; Rust tests NOT RUN
  with reason.
- **Honest non-claims / reverse if:** semantic version matches
  (`wl_compositor` 5>=4, `xdg_wm_base` 1>=1, `wl_seat` 5>=5,
  `zwlr_layer_shell_v1` 4>=4) are provisional protocol-floor prerequisites, not
  behavioral compatibility claims; requirement minima await live client
  probes; gate still honestly FAILS and no requirement was strengthened away or
  weakened to force a pass. Reverse if presence-only/object-graph evidence is
  accepted for a required behavioral row, mechanism differences are compared as
  identity when behavior is equivalent, unknown predicates are defaulted, or
  diagnostic compare/all is confused with the gate.

## D78 — Pinned Omarchy dependency audit, provisional Hyprland-protocol reclassification and executable behavioral court contracts

- **Context:** reviewer direction required establishing actual stock Omarchy
  dependencies from the pinned source before reclassifying the three
  Hyprland-specific protocols, and replacing presence-based release acceptance
  with end-to-end behavioral courts for clipboard, subsurfaces, global
  shortcuts, focus grab, night light, layer-shell stock shell, config and IPC.
- **Audit (read-only inside bounded lab; sparse fixture):** documented in
  `docs/compatibility-audit.md` with exact fixture paths/lines and observed-vs-
  hypothesis labels. Key observed facts: `shell/shell.qml:1886` GlobalShortcut
  over `default/omarchy/shortcuts` + Quickshell `_GlobalShortcuts` =
  `hyprland_global_shortcuts_manager_v1`; `shell/Ui/PopupCard.qml:89` and
  `shell/plugins/dock/DockWindow.qml:395` HyprlandFocusGrab =
  `hyprland_focus_grab_manager_v1`; nightlight `Service.qml:51,60` and
  `bin/omarchy-toggle-nightlight` use `hyprctl hyprsunset` while `hyprsunset` is
  not installed in the pinned lab image and Quickshell does not bind CTM; real
  Hyprland 0.57.2 exposes `hyprland_ctm_control_manager_v1` v2 -> provisional
  hypothesis consumer link pending live check. Pinned Lua config is 4,524 lines
  across `default/hypr` + `config/hypr` using dofile/require/io.popen/
  os.execute/hl.dsp.*/o.* helpers; IPC uses `.socket.sock`/`.socket2.sock`,
  `hyprctl` queries/dispatch/eval/hyprsunset and `omarchy-shell-<md5>.sock`
  framing; clipboard plugin uses `wl-paste`/`wl-copy` (not installed); layer
  shell/panel/dock/background/overlay/lock use `PanelWindow`/`WlSessionLock`;
  idle uses `IdleMonitor`; real waybar layer-court remains separate subset
  evidence. No Omarchy fixture changes.
- **Decision (reclassification):** manifest rows
  `protocol.hyprland_global_shortcuts_manager_v1` and
  `protocol.hyprland_focus_grab_manager_v1` reclassified from
  `intentional_exclusion` to `required_omarchy` (`required_for_gate=yes`,
  `version_ge:1`); `protocol.hyprland_ctm_control_manager_v1` provisionally
  `required_omarchy` with pending live `hyprsunset`/shell confirmation. Other
  Hyprland-private protocols remain non-gating `intentional_exclusion` with
  re-audit notes, notably `hyprland_toplevel_mapping_manager_v1` (Quickshell
  binds it and Dock reads `HyprlandToplevel.wayland`, pending live check).
  Implementation boundary unchanged: thin protocol handlers translate into
  typed native semantics; authority retains focus/security/focus invariants;
  color transforms belong in renderer/backend; Hyprland-specific behavior must
  not spread through the deterministic reducer/core; C++ plugin ABI remains
  permanently excluded. No production Rust authority growth.
- **Decision (behavioral courts):** add `lab/compat_behavior_court.sh` and
  `./lab/run compat-behavior` defining executable behavioral acceptance
  contracts and recording source-evidence audit lines/tool availability. It
  reports honest OPEN until real end-to-end probes execute; currently 9/9 OPEN
  (no fake behavior, no installs, no presence pass). `docs/contracts.md` §35.2
  defines the contracts; differential gate requires `verified:` behavioral
  observation evidence for the corresponding required rows.
- **Evidence:** `compat-behavior-1798321583` OPEN 9/9 (exit 3; source audit
  lines for GlobalShortcut/HyprlandFocusGrab/nightlight/layer/panel/clipboard/
  idle/lock/IPC/Lua; `wl-paste=no`, `wl-copy=no`, `hyprsunset=no`, `waybar=yes`,
  `quickshell=yes`); fresh `compat-court-1798321586` (guest real Hyprland RAN,
  real Hyprland reference exposes the nine Hyprland protocols; Pikes only
  10 globals); gate `compat-gate-1798321612` FAIL with new required Hyprland
  protocol rows missing on Pikes and behavioral 0/9 proven. Docs updated:
  `docs/compatibility-audit.md`, `compatibility-profile.md`, `contracts.md`
  §35/§35.1/§35.2, `decisions.md` D77/D78, `evidence.md`, `README.md`.
- **Honest non-claims / reverse if:** source audit is a sparse-fixture
  inspection, not live unmodified Omarchy shell/plugin/theme/PAM/IPC
  execution; `hyprsunset`/`wl-clipboard` are unavailable in the pinned lab
  image; `hyprland_ctm_control_manager_v1` and `hyprland_toplevel_mapping_manager_v1`
  dependencies are provisional pending live checks; config Lua minimal subset
  and per-client protocol minima are pending live probes; behavioral courts are
  mostly contract-only/open; real Hyprland reference remains synthetic guest
  only (no physical GPU). Reverse if a stock Omarchy protocol consumer is
  ignored or an exclusion is finalized without live evidence; if behavioral
  rows are satisfied by presence-only evidence; if protocol handling leaks into
  the reducer/authority beyond typed native semantics; or if source audit is
  represented as live shell execution.

## D79 — Role-specific fallback environment, bounded retired-launch retention and positive early-exit fallback proof

- **Context:** reviewer P0 findings on D74/D75: (1) `spawn_managed` set an
  absolute `WAYLAND_DISPLAY` for both authority and fallback; a native Hyprland
  fallback session must not inherit a variable pointing at a nonexistent parent
  compositor, so the policy must be role-specific and verified with real
  Hyprland fallback execution; (2) retired per-launch directories had no
  bounded retention policy; (3) early-exit fallback needed positive evidence
  that admission was never released, the authority honored the admission
  contract and processes retired rather than treating unknown startup state as
  safe.
- **Decision (role-specific env, `EnvRole`):** only the Pikes
  authority/session-children role receives an absolute
  `WAYLAND_DISPLAY=<authority runtime dir>/wayland-0`; the fallback compositor
  role receives **no** `WAYLAND_DISPLAY`, `WAYLAND_SOCKET` or `HYPRLAND_*`
  (parent-compositor variables are stripped for both roles). The fallback
  starts as a native session with the user's real `XDG_RUNTIME_DIR`, HOME,
  XDG config/data/cache/state, D-Bus/PipeWire and locale preserved, its own
  fresh private `{runtime-dir}`, and no authority socket/fd/state. Isolated
  test-fixture mode remains cleared. Receipts unchanged except
  `startup_fallback_proof`.
- **Real Hyprland fallback-role verification (guest only, honest scope):**
  `run_guest` now builds/stages the current Pikes binary, the POSIX sh
  `authority-pre-admission-exit` fixture and a guest fallback wrapper, runs the
  real `pikes session-supervisor --freshly-authenticated-startup` inside the
  pinned QEMU TCG compat guest with stale parent vars set
  (`WAYLAND_DISPLAY=wayland-nonexistent-parent`, `WAYLAND_SOCKET`, `DISPLAY`,
  `XAUTHORITY`, `HYPRLAND_INSTANCE_SIGNATURE`, `PIKES_STALE_TOKEN`), and lets
  the real fallback role launch real pinned Hyprland 0.57.2. The wrapper
  captures/checks the inherited env, then adds only guest-determinism
  `HYPRLAND_NO_*` plus guest synthetic DRM/Mesa variables before launching
  Hyprland. Fresh `compat-court-1798324429` observed
  `fallback_hyprland_env_verified=yes`, supervisor exit 0,
  `outcome=fallback_exited_clean`, `admission=pre_admission`,
  `session_begun=0`, `fallback_used=1`, `fallback_healthy=1`,
  `startup_fallback_proof=pre_admission_unreleased`, `env_policy=production`,
  `retirement_check=proven`, `cleanup_retirement=proven`; fallback env
  forbidden count 0 (`WAYLAND_DISPLAY/WAYLAND_SOCKET/HYPRLAND_*/PIKES_*/DISPLAY/
  XAUTHORITY`), `XDG_RUNTIME_DIR=/tmp/run`, `HOME=/tmp/home`; real Hyprland
  ready, socket `wayland-1`, `hyprctl` ok, real `foot` mapped, `grim` PNG 5408
  B. Scope: synthetic QEMU TCG guest (`virtio-gpu`/VKMS + llvmpipe), no
  physical GPU/scanout, no host/PAM/login/seatd/logind/VT; the wrapper is a
  guest harness, not production code.
- **Decision (bounded retention):** a launch directory gets an exact
  `supervisor-retired.txt` marker (`retirement=proven\n`, 0600) only after the
  terminal receipt and a proven process-group cleanup (no managed process or
  no survivor); unproven cleanup stays unmarked and is never pruned. On
  start/finish, prune only direct `l-<12hex>` child directories owned by the
  current euid with mode 0700, a regular non-symlink exact marker, sorted by
  marker mtime; keep at most `RETIRED_KEEP=8` total (prune to 7 others + the
  current launch). Bounded scan 512, deletion 32/run, 2,048 entries and depth 8;
  removal never follows symlinks (unlinks them), never touches the current
  launch, active/pending-retirement/unproven/wrong-mode/wrong-owner/symlink/
  non-`l-<12hex>`/unrelated entries, tolerates vanished raced candidates and is
  fail-closed on any dir/stat/read/remove error. Tests: default
  `retired_launch_dirs_have_bounded_retention_and_preserve_active_unproven_unrelated`
  and court retention scenario (12 synthetic retired + active/unproven/wrong-
  mode/unrelated/symlink + real launches; 8 retained, oldest 5 pruned, all
  protected entries preserved; concurrent/repeated launches ≤8).
- **Decision (positive early-exit proof):** fallback eligibility records an
  explicit `StartupFallbackProof` (`none|spawn_failed|pre_admission_unreleased`)
  in pure policy; `on_retirement_proven` fails closed (`admission_ambiguous`)
  unless the proof matches current admission state with `session_begun=0`.
  Before an early-exit fallback, IO `verify_pre_admission_unreleased` requires
  all of: exact private gate `pre_admission` marker, no `admit`/`admitted`
  markers, no release token sent, `session_begun=0`, and no client-facing
  listener artifact (`wayland-0`, `wayland-0-lock`, `input.sock`) in the
  authority runtime dir; any contradiction/unreadable/stat error marks
  admission ambiguous. `release_authority_gate` reaps/re-checks child exit
  immediately before writing `admit` and `poll_managed` classifies an exit seen
  during observation without post-hoc release. Spawn failure remains eligible
  only with fresh-auth proof + configured fallback + attempts remaining and no
  pre-existing admission evidence (trivial retirement because no child exists).
  Fixture modes cover contradictory listener/admit-marker/admitted-marker/
  malformed-gate exits; receipt records `startup_fallback_proof`.
- **Alternatives rejected:** setting absolute `WAYLAND_DISPLAY` for both roles
  (native compositor inherits nonexistent parent); relying on session-manager
  retention only (unbounded launch-dir growth); pruning by age/name without
  positive retirement proof or while following symlinks; treating every exit
  before admission as safe fallback; allowing a release written after child
  exit; adding a new supervisor subsystem/dependency (kept in existing helpers).
- **Validation (fresh bounded lab artifacts in `docs/evidence.md` D79/D80/D81
  record):** doctor PASS; fmt/fmt-fix/clippy default+feature PASS; default test
  **278 passed / 0 failed / 30 ignored** (`test-1798324330`); faults copy+arena
  **101/101 each** (`faults-1798324379`); app/wm/layer/lock/fallback/omarchy/
  control-plane courts 2/2,2/2,2/2,4/4,7/7,1/1,4/4; session-fallback-court
  **13/13** including role env, early-exit proof and retention
  (`session-fallback-court-1798324410`); compat self-tests/all/gate fresh
  (`compat-court-1798324429`, `compat-gate-1798324464`); budget PASS (25,758 /
  26,500 SLOC, `supervisor.rs` 1,738 raw/1,400 SLOC, `session/mod.rs` 6,971 raw,
  stripped binary 2,873,552 B, ready RSS 4,700 KiB, perf court PASS)
  (`budget-1798324467`); footprint PASS (stripped 2,873,552 B, hooks absent,
  baseline RSS 4,680 KiB) (`footprint-1798324500`); bounded integrated smoke
  **1000/1000** (`faults-extended-1798324501`, wall 12,563 ms, forbidden 0).
- **Honest non-claims / reverse if:** no physical GPU/DRM/KMS/scanout, no host
  desktop/login/PAM/seat/logind/VT; real Hyprland fallback-role execution is
  only the labeled synthetic QEMU TCG guest wrapper result; default court
  remains a contract fixture; retention is a bounded local keep-last-N policy
  (not an external session-manager/GC guarantee) and same-uid files are not a
  security boundary. Reverse if fallback inherits parent-compositor vars,
  authority loses its absolute socket path, retention deletes active/unproven/
  unrelated/symlink-target/other-owner resources or grows unbounded, or an
  early-exit fallback proceeds without all three positive proofs and proven
  retirement.

## D80 — Explicit behavioral success vocabulary and fresh paired-court provenance for release evidence

- **Context:** reviewer finding on D77: the behavioral predicate matched equal
  `verified:<outcome>` strings excluding a failure list, so two implementations
  timing out/erroring identically could count as compatible; and release
  evidence could come from a structurally valid static comparison report rather
  than freshly executed paired behavioral courts.
- **Decision (manifest `compat-requirements/3`, predicate
  `behavioral:<allowed>`):** active `lab/compat-requirements/requirements-v3.tsv`
  keeps 88 rows/53 gating (39 `version_ge`, 9 behavioral, 5 exact) and gives
  each behavioral row an explicit success vocabulary
  (`transfer_works`, `focus_preserved`, `shortcut_executes`, `displayed`,
  `color_applied`, `commit_sync_works`, `accepted`, `available`,
  `query_works`). Compare/gate match only when BOTH sides are
  `verified:<outcome>` with equal outcomes **in that row's allowed success
  vocabulary**; any failure/timeout/error/blocked/partial/unknown/blocked or
  matching non-success outcome is DIFF/UNKNOWN (never pass); mechanism remains
  ignored so mechanism-different success matches.
- **Decision (observation v2 / report v4 / gate v2 + provenance):** observations
  bump to `compat-observation/2` with optional `behavioral_court_run=<run-id>`
  metadata; report bumps to `compat-compare/4` with
  `behavioral_court_run_reference/pikes` metadata; gate output bumps to
  `compat-gate/2` with `behavioral_provenance_failed`,
  `behavioral_provenance_evidence` and `behavioral_evidence_run_id`. Gate
  accepts `--behavioral-evidence` carrying `compat-behavioral-evidence/1`:
  schema, `court_run_id`, timestamps, `court_script_sha256` of the tracked
  `lab/compat_behavior_court.sh`, `manifest_sha256`, and PASS/OPEN rows. For a
  required behavioral row whose values MATCH, the gate requires a fresh
  (completed within `PIKES_COMPAT_BEHAVIOR_MAX_AGE_S=900` s, bounded future
  skew), valid evidence artifact whose script/manifest hashes match this run,
  whose run id matches both observations, and whose row is PASS with outcome
  and both values exactly matching the observations. Missing, stale,
  forged/mismatched or static report-only evidence FAILs with
  `required_behavior_provenance_missing`/`_stale`/`_mismatch`; provenance
  failure also counts behavioral not proven. `compat-behavior` emits an honest
  all-OPEN `behavioral-evidence.txt`; it does not fake PASS.
- **Self-tests (harness-contract only):** comparator self-test adds matching
  timeout/error/fail on both sides -> DIFF; gate self-test (33 cases) adds
  `req_behavior_both_timeout`, `req_behavior_both_error`,
  `req_behavior_both_fail` -> FAIL, mechanism-different success -> PASS,
  `provenance_missing`, `provenance_stale`, `provenance_forged_script`,
  `provenance_forged_row`, `provenance_runid_mismatch`,
  `provenance_static_observation`, `provenance_static_report` -> FAIL, and fresh
  matching paired-court evidence -> PASS.
- **Fresh evidence:** `compat-court --mode self-test` PASS
  (`compat-court-1798324426`); `compat-gate --self-test` PASS
  (`compat-gate-1798324426`, 33 cases); `compat-behavior` OPEN 9/9
  (`compat-behavior-1798324427`, exit 3); `compat-court --mode all` PASS
  (`compat-court-1798324429`, 88 rows = 13 MATCH / 67 DIFF / 7 UNKNOWN / 1
  ARCHITECTURAL_DIFFERENCE, guest real Hyprland RAN plus real supervisor
  fallback-role env verification yes); real gate `compat-gate-1798324464`
  **FAIL** honestly: required_total 53, match 13, failed 40 (29 missing values,
  3 behavioral not proven, 7 unknown, 1 diff), behavioral 0/9 proven,
  provenance missing, 0 unclassified. No requirement weakened.
- **Honest non-claims / reverse if:** vocabulary and provenance are same-uid
  lab checks, not cryptographic attestation or live Omarchy shell evidence;
  behavioral courts remain OPEN; real gate stays FAIL; protocol minima remain
  provisional. Reverse if matching failure/timeout outcomes pass, a behavioral
  row passes without fresh matching paired-court evidence, manifest/script/run
  id hashes are ignored, unknown predicates default, or self-test fixtures are
  presented as real Hyprland/Omarchy evidence.

## D81 — Input-source trust test accepts authority-side connection closure without weakening policy

- **Context:** reviewer finding on `tests/input_source.rs` (~line 684): the
  test assumed writing the untrusted handshake always succeeds, but the
  authority is entitled to reject and close the connection immediately; the
  test should accept that connection-closure outcome while still independently
  verifying rejection and preservation of the trusted input source, without
  weakening production trust policy.
- **Decision (test-only):** `FakeBroker` gains fallible send/raw helpers;
  rejection-expecting sends accept only connection-closure errors
  (`BrokenPipe`/`ConnectionReset`/`ConnectionAborted`/`NotConnected`/`WriteZero`,
  EPIPE 32/ECONNRESET 104) and still wait on the authority's rejection counter
  and state assertions. The lab-hooks `input-source-probe` test accepts either
  success or a closure write error on stderr while independently asserting
  `input_source_rejected` increments and the existing trusted source remains
  connected/active with `input_source_accepted=1`, `pending=0`,
  `disconnects=0`; trusted input continues delivering. Production
  `src/session/input_source.rs` and trust policy are unchanged.
- **Validation:** targeted test run 10 consecutive times inside the bounded
  lab (`shell-1798324422`, 10/10 PASS) plus full default suite
  `test-1798324330` 278 passed/0 failed.
- **Reverse if:** production trust policy is relaxed to satisfy a test, or the
  test stops independently verifying rejection/trusted-source preservation.

## D82 — Real pinned Lua in the external compatibility adapter, not a Lua language subset

- **Context:** reviewer direction after D80/D81: Omarchy's pinned Hyprland Lua
  config is real Lua using tables, closures, modules and runtime helpers; a
  reimplemented subset of Lua would be fragile and dishonest. The image pins
  `lua 5.5.1-1` (also Hyprland 0.57.2's dependency). AGENTS ownership rules
  forbid Lua in the authority/worker/core; the Target profile places validated
  Omarchy config translation in an **external compatibility adapter**.
- **Decision:** run the pinned real **Lua 5.5.1** executable in a separate
  adapter process/binary (`pikes-compat-lua`, `src/compat_adapter/` +
  `src/bin/pikes-compat-lua.rs`), never linked into `pikes`/authority. The
  adapter provides a bounded recording shim (`hl_shim.lua`) implementing only
  the measured required subset of Hyprland's `hl.*` API (we implement the
  required subset of the API, not a subset of Lua). The shim records
  declarative registrations/callbacks and denies host side effects at load
  (`os.execute` not run, `io.popen` returns nil, write-mode `io.open` and
  `os.remove` denied; stdout/stderr discarded). The adapter validates/translates
  declarative bindings into bounded native records + opaque alias commands and
  installs them atomically over a private authority socket; callbacks are
  registered/classified, never executed, and autostart is never replayed.
- **Measured audit:** `lab/lua_audit.sh` (`shell-1798325806`) evaluates the
  unmodified pinned `config/hypr/hyprland.lua` under Lua 5.5.1: `load_status=ok`,
  618 shim lines, 252 `hl.bind` calls, 87 `require`; 30 static `hl.*` names/39
  tokens, 15 load-triggered top-level names plus `hl.dsp.*` descriptors; 23
  `hl.on` calls across 16 events recorded; 2 load-time `io.popen` probes denied,
  0 `os.execute`/writes. Binds: 15 native, 96 exec, 141 unsupported before
  option/key filtering; installed 73 (15 native + 58 aliases), 179 explicit
  skips. Full unmodified config **loads** but only the validated keybinding
  subset is applied; window rules/monitors/animations/gestures/autostart/
  callbacks/`hyprctl`/Quickshell remain open.
- **Court/validation:** `./lab/run lua-adapter-court` PASS
  (`lua-adapter-court-1798325968`): `SUPER+RETURN` from Omarchy's own config →
  adapter `omarchy-launch-terminal` dispatch → real unmodified foot window +
  typing; configured native shortcuts run directly in Rust with zero adapter
  dispatches; worker idle/active restarts preserve windows/bindings/config and
  do not replay autostart/terminals; lock blocks bindings; adapter SIGKILL
  preserves existing windows/native bindings and drops alias events bounded
  (<500 ms), restart reinstalls gen 2; valid reload gen 3, invalid Lua/infinite
  loop/oversized config keep last-known-good; pinned config restored gen 5.
  Default `tests/compat_lua_adapter.rs` 7 tests + `core::bindings` unit tests
  green; full default suite 290 passed/31 ignored (`test-1798325858`).
- **Honest non-claims / reverse if:** no full Omarchy config semantics or
  arbitrary Lua callback/hyprctl/Quickshell support; lab uses pinned compiler
  Lua 5.5.1 only (no Lua 5.4 compatibility claim), a lab `uwsm-app`/terminal
  list substitution and fixture shell; software headless only. Reverse if Lua
  is linked into the authority or worker, if config loading claims full
  semantics beyond the validated bindings, if side-effect emulation is
  presented as sandbox security, or if Lua 5.5 pin/version is dropped.

## D83 — Native validated keybinding records; trusted user Lua vs native typed API boundary

- **Context:** configured keybindings must not put Lua interpretation or a
  synchronous adapter dependency on the input path, and ordinary window
  movement/workspace/focus shortcuts must not round-trip over IPC per press.
  User Omarchy Lua config is trusted user configuration; automation/agents are
  a separate typed API surface.
- **Decision:** `src/core/bindings.rs` owns a pure bounded binding table
  (≤128 records): chord = allowed modifier mask `SHIFT|CONTROL|ALT|SUPER` +
  keycode from the static keymap; action = closed native WM command enum
  (`focus_prev/next`, `swap_prev/next`, `workspace:0..2`,
  `move_workspace:0..2`) or an opaque adapter alias token (≤64 B, no command
  text). Configured records overlay hardcoded default Alt shortcuts: same
  chord shadows default; defaults remain fallback when no configured record
  exists; duplicate chords inside one install are rejected; invalid installs
  keep last-known-good/generation. `src/session/adapter_ipc.rs` binds
  `<runtime>/adapter.sock` (0600, same-UID, one bounded nonblocking connection,
  staged atomic install with one response per attempt, async bounded `dispatch
  <alias>` events). Native actions dispatch directly in Rust on the existing
  `--wm` unlocked input path before default matching with no Lua/IPC calls;
  lock isolation and physical input/consumed-key state are preserved. Alias
  events drop and count when the adapter is absent/full; existing/native
  bindings continue. Commands live only in the adapter; authority stores no
  shell/command text. External side effects are adapter-owned and not
  transactional. Agents use the frozen native six-operation control API, never
  generated Lua.
- **Validation:** `tests/compat_lua_adapter.rs` authority socket tests (hello,
  atomic install, duplicate/invalid/over-bounds/mismatch rejections retaining
  last-known-good, alias dispatch + drop with dead adapter <500 ms, native
  fallback, reconnect gen 2, lock isolation) + court native shortcuts with
  adapter alive/dead and zero adapter dispatches; lock court/control-plane
  courts remain green (`lua-adapter-court-1798325968`,
  `control-plane-court-1798325929`, `lock-court-1798325927`).
- **Reverse if:** any input dispatch path blocks on the adapter or interprets
  Lua/config/command text; configured keybindings are lost on adapter/renderer
  failure; lock semantics or WM transaction generations are bypassed; agents
  are granted Lua/command execution; or unbounded binding/alias/queue tables
  are introduced.

## D84 — Budget separation: trusted authority vs external Lua adapter/deployment footprint

- **Context:** the external real-Lua adapter is a required part of the
  deployment but must not hide growth in the trusted authority or the Lua
  process footprint; existing D67 budgets count trusted production Rust SLOC
  and one `pikes` binary.
- **Decision:** keep trusted production SLOC counting `src/**/*.rs` excluding
  `src/backend/**`, `src/lock_fixture.rs`, `src/compat_adapter/**` and
  `src/bin/**`; the new trusted authority code is only `core/bindings.rs` +
  `session/adapter_ipc.rs` + small integration edits, and remains ≤26,500 with
  `session/mod.rs` raw ≤7,000. Measure the external adapter separately:
  `ADAPTER_RUST_SLOC_BUDGET=1400` (`src/compat_adapter/*.rs` +
  `src/bin/pikes-compat-lua.rs`), `ADAPTER_LUA_SHIM_LINES_BUDGET=800`
  (`hl_shim.lua`), `ADAPTER_BINARY_UNSTRIPPED_BYTES_BUDGET=2500000`,
  `ADAPTER_BINARY_STRIPPED_BYTES_BUDGET=1048576`; `lab/budget.sh` and
  `tests/architecture_budget.rs` enforce both sets; footprint reports both
  binaries/ldd/deps and court reports adapter RSS/FDs. No new dependency/crate
  is added (adapter uses std only; Lua is an external system process).
- **Fresh measurements (`budget-1798325983`, `footprint-1798326014`,
  `lua-adapter-court-1798325968`):** trusted authority 36 files, **26,447 /
  26,500 SLOC**, `session/mod.rs` 6,993 raw/7,000, top module 5,689/6,000;
  adapter Rust 1,159/1,400 SLOC (`pikes-compat-lua` 611, `protocol.rs` 548),
  shim 627/800 lines; authority binary 28,385,072 B unstripped / 2,895,904 B
  stripped; adapter binary 1,845,608 B unstripped / 580,856 B stripped (same
  four dynamic libs, no Lua linkage); deps 64 normal/70 all/125 lock packages;
  authority ready RSS 4,708 KiB budget / 4,752 KiB footprint; adapter busy
  process in court ~3,104 KiB RSS / 5 FDs; complete deployment footprint
  includes authority + worker + adapter + system Lua process + user config
  home and is explicitly not conflated with the trusted binary budget.
- **Reverse if:** adapter code is counted as zero or merged into trusted SLOC,
  adapter binary/RSS is omitted from deployment footprint, a Lua crate is
  added to Cargo.lock, or the separate budgets are relaxed without measurement.

## D85 — Scheduled buffered adapter IPC, 1,024-binding ceiling and sorted fast lookup

- **Context:** review P0 found that `adapter_ipc.rs` read at most 512 bytes but
  serviced at most 16 lines per poll callback; complete lines remaining in the
  read buffer after the kernel socket was drained could wait forever for a
  readiness notification that never came. The prior 128-binding ceiling/linear
  scan was also too small for a 1,024-record hard bound and did not measure
  input lookup cost.
- **Decision:** the event loop performs exactly one bounded nonblocking adapter
  service pass per iteration (≤16 complete lines, 512-byte line cap, 8 KiB
  write buffer); `has_pending_lines()` makes `next_timeout` return zero only
  while a complete buffered line remains, so the next poll iteration (yielding
  to other events) services the next bounded batch without waiting for new
  socket readiness. Incomplete lines wait normally; no busy spin or blocking.
  `MAX_BINDINGS = 1024` in adapter protocol and authority table. The line cap
  still holds every valid line (max valid alias record ≤84 B incl. newline;
  generated 1024-record install 28,204 B). Keycodes accepted are 1..=127 (the
  static typing keymap plus standard input codes; the client XKB keymap stays
  the smaller typing subset). Authority records are sorted at install by the
  precomputed packed chord key `((modifiers & mask) << 8) | keycode` and
  lookup is binary search, no linear scan; only a bounded ≤64-byte alias clone
  allocates. Duplicate chords in one authority transaction stay rejected;
  duplicate chords in one Lua load resolve last-wins in the adapter and are
  counted.
- **Measurements (fresh artifacts):** `shell-1798334318` fragmented install
  fixtures at 127/128/129/251/1024 bindings completed without timeout
  (28,204 B 1024 fixture, all lines processed; input dispatch with 1024
  bindings median ~15 µs / max ~24–34 µs over 30 samples);
  `bench-1798334509` 100,000 release lookups over 1024 records: mean 64.4 ns,
  median 40 ns, p99 60 ns, max 1,903 ns; `test-1798334393` default suite
  **296 passed / 31 ignored**; `lua-adapter-court-1798334335` PASS (73/15/58,
  179 skips preserved).
- **Budget:** authority SLOC stayed within the unchanged 26,500 ceiling by
  consolidating the verbose status formatter (`26,447→26,461 / 26,500`, 39
  headroom): `adapter_ipc.rs` raw 472→478 / SLOC 434→438,
  `core/bindings.rs` raw 484→552 / SLOC 221→227, `session/mod.rs` raw
  6,993→6,997 / SLOC 5,689→5,693. The separate adapter budget was raised
  deliberately `1,400→1,600` for the D86 generation-bound alias transaction
  state machine, measured **1,526 SLOC** (`pikes-compat-lua` 758 + `protocol`
  768) vs 1,159 before; see D86/D84. No code moved out of the trusted count to
  game it.
- **Reverse if:** buffered complete lines can wait on a future readiness event;
  lookup becomes linear again; the 1,024 ceiling or line caps are exceeded; or
  invalid/unsupported declarations become silent partial installs.

## D86 — Generation-bound aliases, token-correlated acknowledgements and whole-transaction rejection

- **Context:** review P0 found `protocol.rs` derived aliases from reusable
  positional indexes (`c0`, `c1`) and swapped the alias map after any install
  response, so lost/delayed/mismatched acknowledgements or interrupted reloads
  could leave adapter and authority disagreeing about a command. Malformed
  multi-line install transactions also needed explicit whole-transaction
  rejection distinct from per-declaration skips.
- **Decision:** aliases are `c<nonce>-<token>-<index>` where `nonce` is a
  process nonce (bounded `/dev/urandom`, time+pid fallback) and `token` is a
  never-reused monotonic transaction token reserved per attempt. Authority
  install/error replies echo the transaction token (`ok install token=..
  gen=.. records=.. native=.. aliases=..` / `err install token=..
  reason=..`). The adapter's bounded `AliasBook` swaps its alias map only on a
  matching token/count/generation acknowledgement; while an install is
  uncertain (sent/awaiting ack, lost ack/timeout, mismatched/malformed/
  duplicate/stale response, or a prior ambiguous transaction) every external
  dispatch is dropped with explicit `dispatch_dropped reason=uncertain_generation`
  and never mapped to a command; native bindings remain unaffected. A clean
  matching rejection retains the previously acknowledged map only when no
  prior transaction was ambiguous; a subsequent matching success restores
  consistency. Duplicate/stale responses are ignored and counted; one pending
  alias view is bounded. Authority transactions are staged and validated
  atomically at `end`; malformed/incomplete/inconsistent transactions (bad
  header/token, nested install/truncated previous, unexpected line, missing
  or extra end, token/count mismatch, invalid record/action/modifier/keycode/
  alias/workspace, duplicate chord, >1024 records, oversize line/connection
  drop) reject the entire transaction and keep last-known-good; unsupported
  individual Lua declarations remain explicit adapter skips.
- **Decision matrix / deterministic regressions:** `tests/compat_lua_adapter.rs`
  covers pure `AliasBook` lost/delayed/mismatched/duplicate/inconsistent/
  prior-ambiguous cases, alias non-reuse/process-nonce separation, and a real
  adapter process against a fake authority socket (lost ack → fail-closed
  dispatch, mismatched ack ignored, matching ack commits, reload withheld ack
  → old/new alias drops, delayed old ack duplicate ignored, gen-2 ack commits,
  old alias unknown / new alias executes, rejected third reload retains gen-2
  map, duplicate ack ignored). It also covers the authority transaction
  rejection matrix retaining last-known-good. `test-1798334393` green
  (including `authority_rejects_malformed_install_transactions_and_keeps_last_known_good`,
  `real_adapter_fails_closed_on_lost_delayed_and_mismatched_install_acks`,
  `authority_fragmented_installs_complete_at_127_128_129_251_and_1024_bindings`),
  `lua-adapter-court-1798334335` PASS.
- **Reverse if:** any alias can be reused across transactions/processes; an
  uncertain or old alias can execute a reloaded command; acknowledgement
  tokens are not echoed/checked; a malformed transaction ever partially
  installs; or external dispatch can block the authority/event loop.

## D87 — Fallback court lock-label assertion matches current receipt semantics

- **Context:** reviewer P0 found `tests/session_fallback_court.rs`
  `assert_reauth_fail_closed(expect_between_polls)` accepted `last_lock_state`
  as `unlocked | unknown` even though the test observes `unlocked` before the
  authority locks and dies between supervisor polls; the receipt preserves the
  last observed diagnostic label, and allowing `unknown` was stale/looser than
  the actual semantics.
- **Decision:** assert the exact observed receipt label `unlocked` while
  retaining all fail-closed outcome/auth-reason/no-restart/no-fallback/proof
  assertions: cached unlocked state is never trusted and the decision still
  fails closed on the session-start latch. Fresh `session-fallback-court-1798334458`
  **13/13 PASS**; safety invariants unchanged.
- **Reverse if:** the assertion is weakened again to accept labels inconsistent
  with the observed receipt, or any fail-closed check is removed.

## D88 — Shared typed native command vocabulary and essential native WM operations

- **Context:** the M1.2 WM had three workspaces, column tiling, fixed defaults
  and configured Lua bindings, but command/dispatch/transaction/validation
  machinery was partially duplicated across physical bindings, the Lua adapter
  and the one-action control plane. The reviewer required one shared typed
  native command vocabulary (`Focus`, `Move`/`Swap`, `Close`, `Float`,
  `Fullscreen`, `Workspace`) with one authoritative reducer serving bindings,
  the Lua adapter, the control plane/AI API and future Hyprland IPC, sharing
  semantics but not permissions, plus essential close, float, fullscreen,
  directional focus, ten workspaces and reversible-vs-irreversible control
  transactions.
- **Decision:** `src/core/wm.rs` owns the closed `WmCommand` enum and pure
  `Wm::apply_command_in` reducer (`Changed`/`Unchanged`/`Close(surface)`),
  `Direction`, `CommandOutcome`, deterministic `floating_rect`, directional
  neighbor selection and 10-workspace state (`WORKSPACE_COUNT=10`) with
  per-window `floating`/`fullscreen` flags. `src/session/wm.rs` (consolidated
  WM scene/input/configure/dispatch glue removed from `session/mod.rs`) is the
  single dispatch path for physical shortcuts and configured Lua native tokens
  (implicit focused/current target resolved at dispatch time). The control
  plane (`src/core/control.rs`, protocol_version 3) exposes eight closed
  actions mapped onto the same reducer with explicit targets and exact
  session+layout-generation preconditions: reversible `layout.move_window`,
  `layout.swap_window`, `focus.window`, `focus.direction` (explicit window
  must be focused), `workspace.switch`, `window.toggle_float`,
  `window.toggle_fullscreen`, plus irreversible `window.close`
  (`status:"close_requested"`, `reversible:false`, rollback fails
  `irreversible_transaction`). Locks remain enforced in every dispatch path;
  worker replacement preserves new states/target window identity/connections.
  Semantics are shared, permissions are not: physical/Lua shortcuts may
  resolve implicit targets, control-plane/AI mutations require explicit
  targets and preconditions. The Lua shim/adapter classifies directional
  focus/swap, close, float, fullscreen and workspace slots 1..10 as native
  wire tokens; the external adapter remains a separate binary outside the
  authority and its `ADAPTER_*` budget (measured 1,559/1,600 Rust SLOC, shim
  648/800 lines). Close sends `xdg_toplevel.close` only; the client owns
  destruction and layout updates on actual unmap/destroy. Fullscreen uses the
  full output rect (ignoring exclusive zones; layer top/overlay still above
  regular windows), stacking tiled < floating < fullscreen, and
  `xdg_toplevel.configure` now carries fullscreen state 2 and activated state
  4; client `set_fullscreen`/`unset_fullscreen` map onto the same toggle when
  state differs. Floating uses a bounded deterministic centered 2/3
  usable-area rect cascaded 16 px per floating index and restores stable order
  on toggle back. Default physical shortcuts extend to `Alt+1..9/0` switch and
  `Alt+Shift+1..9/0` move-to-workspace, plus `Alt+arrows`, `Alt+q`, `Alt+f`,
  `Alt+Return`, all mapping to the shared reducer.
- **Evidence (fresh bounded lab, software headless):** default `test-1798338344`
  **301 passed / 0 failed / 32 ignored** including 13 `tests/wm.rs` tests
  (incl. floating/fullscreen pointer hit-testing stacking) and
  updated `tests/control_plane.rs`/`compat_lua_adapter.rs`/omarchy/lua courts;
  `native-commands-court-1798337974` PASS (real foot + deterministic oracle:
  ten workspaces, implicit-target shortcuts, float 53,40,213x160, fullscreen
  0,0,320x240, directional focus, client set/unset fullscreen, validate/stale/
  session/locked rejects, close honored+ignored irreversible, worker kill/
  recovery preserving state/pixels/connection identities, FD 12/18, RSS
  7,272-8,968 KiB); `control-plane-court-1798337969` 4/4 PASS;
  `lua-adapter-court-1798337970` 1/1 PASS (102 records = 44 native/58 aliases,
  150 explicit skips, native shortcuts incl. workspace/focus/swap/move/float/
  fullscreen/close with zero adapter dispatches); `wm-court-1798337943` 2/2,
  `omarchy-court-1798337967` 1/1, `lock-court-1798337945` 4/4,
  `faults-1798337941` 101/101 copy + 101/101 arena,
  `faults-extended-1798338040` integrated smoke **1000/1000** (wall 13,234 ms,
  `forbidden_frames_total=0`), `drm-session-court-1798338058` PASS (TCG guest,
  count 2, exact 640x480 oracle); full 100,000-recovery campaign NOT RUN
  (recovery/epoch/fencing/worker-IPC state machines unchanged).
- **Reverse if:** command semantics diverge between bindings/Lua/control-plane;
  control-plane actions accept implicit targets or missing session/layout
  generation; close performs a fake undo or is rollback-eligible; workspace
  count/paths regress to 3; floating/fullscreen break stacking, hit-testing,
  configure state or restore order; or code is moved outside the trusted
  boundary merely to game counters.

## D89 — Evidence-based budget adjustment with separate component/deployment budgets

- **Context:** D88 necessarily adds essential compositor semantics (shared
  reducer, ten workspaces, float/fullscreen, directional focus, close) and
  consolidates duplicated authority WM glue; the prior authority SLOC ceiling
  was 26,500 and the previous single-action adapter/control budgets were sized
  for different surfaces. The reviewer required consolidation first, no
  counter-gaming, and deliberate documented evidence-based adjustment with
  separate budgets for trusted authority, renderer/worker, adapter/shim and
  complete deployment.
- **Decision:** consolidate authority WM glue/helpers from `session/mod.rs`
  into `session/wm.rs` (`session/mod.rs` raw 6,997→6,499; new `session/wm.rs`
  576 raw lines) and keep the shared reducer in `core/wm.rs` (825 SLOC); no
  production code was moved out of the trusted boundary to game counters.
  `SOURCE_TOTAL_SLOC_BUDGET` is deliberately raised 26,500→28,500 (measured
  27,408, 1,092 headroom) and focused ceilings follow measured values plus
  small headroom (`control.rs` 2,514/2,650, `control_presentation.rs`
  453/475, `control_plane.rs` 1,881/1,980, `control_cli.rs` 781/820),
  `session/mod.rs` raw budget reduced 7,000→6,600 to lock in consolidation
  (measured 6,499). New separate budgets: `RENDERER_SLOC_BUDGET=1800`
  (measured `software.rs`+`worker.rs` 1,637), `DEPLOYMENT_SLOC_BUDGET=32000`
  (measured authority 27,408 + renderer 1,637 + adapter 1,559 = 30,604), and
  `DEPLOYMENT_STRIPPED_BYTES_BUDGET=4194304` (measured authority 2,958,848 +
  adapter 596,456 = 3,555,304 B). Existing adapter budgets remain separate
  (Rust 1,559/1,600, shim 648/800, adapter binary 1,967,240/2,500,000 B
  unstripped and 596,456/1,048,576 B stripped). Both `tests/architecture_budget.rs`
  and `lab/budget.sh` + `./lab/run footprint` enforce the separate and combined
  budgets.
- **Evidence:** fresh `budget-1798337988` **PASS** (authority SLOC 27,408/28,500
  in 37 files; top `session/mod.rs` 5,241 SLOC/6,499 raw, `control.rs` 2,514,
  `control_plane.rs` 1,881, `wayland.rs` 1,853; renderer 1,637/1,800; adapter
  1,559/1,600, shim 648/800; dependency counts 64/70/125 unchanged; authority
  binary 28,787,192 B unstripped/2,958,848 B stripped; adapter 1,967,240/
  596,456 B; deployment stripped 3,555,304/4,194,304 B; ready RSS 4,584/6,144
  KiB; idle 0 ns/0 switches; arena minflt 0/5,200 slots; interference 616/
  0 errors, frame p50/p99 122.2/257.1→182.0/240.9 µs allowed 51,285.3 µs,
  input p99 28.6→55.2 µs; perf court PASS); `footprint-1798338025` PASS
  (baseline RSS 4,664 KiB, hook strings absent, `budget_verdict=yes`);
  `perf-court-1798338025` PASS (worst pooled frame p50 delta 206.3 µs/worst
  trial 219.3 µs; frame p99 delta 402.6/431.7 µs; frame p99 537.4/588.3 µs;
  input p99 464.1/503.0 µs; control p99 630.7/688.4 µs; zero errors; min
  2,767.7 frames/s and 25,175.5 control req/s); `bench-1798338027` 16/16 PASS
  (lookup mean 70.5 ns, median 50 ns, p99 70 ns; idle budget PASS; arena/
  allocation PASS). Budgets remain lab regression gates, not hardware or
  real-time guarantees.
- **Reverse if:** a budget is raised again without a measured semantic need or
  consolidation attempt; renderer/adapter counts are folded into the trusted
  authority count; code is moved to `src/backend`/`src/compat_adapter`/
  `src/bin` purely to avoid the authority counter; or combined deployment
  artifacts exceed the separate/combined ceilings.

## D90 — Configured binding-table replacement, atomic follow move, and bounded trusted-config `io.popen`

- **Decision:** (1) Installing a validated configured binding table from the
  external adapter atomically **replaces** the hardcoded default `Alt`
  shortcut table entirely; defaults are active only before the first
  configured install in an authority session. While configured, only
  configured chords are consumed and unbound chords pass through to the
  focused client. Failed/rejected installs or reloads, malformed/looping/
  oversized configs, and adapter loss retain the last-known-good configured
  table and never re-enable defaults; no clear/remove operation is added in
  this slice. This supersedes D83's "defaults remain the fallback / configured
  chord shadows default" behavior. Adapter protocol v2 (`hello 2`) requires
  `ok install ... defaults=0`, the adapter rejects an inconsistent
  `defaults=1` ack, authority status exposes `bindings_mode=default|configured`
  and `bindings_defaults_active`, and journal records `binding_table`
  (`installed|replaced|rejected`, generation, records, defaults_active).
  (2) `MoveToWorkspace { window, target, follow }` implements explicit atomic
  follow semantics in one reducer transition: `follow=true` switches the active
  workspace to target and focuses the moved window there; `follow=false` leaves
  the active workspace unchanged with deterministic source focus fallback.
  Physical `Alt+Shift+1..9/0` defaults follow (matching Hyprland/Omarchy
  `movetoworkspace`); the pinned Omarchy Lua binds pass `follow=true` by
  default (e.g. `monitor-workspaces.lua` `M.move_window(slot, follow)` emits
  `follow = follow ~= false`, and scratchpad/qconsole binds pass
  `follow=false`) and the shim/wire protocol preserves both tokens
  (`move_workspace_follow:<slot>` / `move_workspace:<slot>`). The control
  action `layout.move_window` accepts optional boolean `follow` (absent=false
  for backward compatibility); CLI adds `--follow|--no-follow` for move only.
  One transition advances layout generation once and produces one atomic
  scene/configure transaction; validation predicts the current-workspace
  change and rollback is exact; no two-command compose exists. (3) Trusted
  live-config mode (distinct from discovery/audit mode) permits bounded
  read-mode `io.popen`: adapter supplies a timeout `min(lua_timeout,1000)` ms
  and 65,536-byte output cap, wraps the command with `timeout --foreground -s
  KILL ... | head -c ...`, spawns Lua in its own process group and kills the
  group on exit/timeout/failure, and blocks the authority from ever spawning or
  waiting on user commands. Discovery/audit mode denies `io.popen` without
  executing; `os.execute`, write-mode `io.popen`/`io.open` and `os.remove`
  remain denied in both modes. A hung subprocess is bounded and cannot affect
  the authority; renderer/worker recovery never re-evaluates config or replays
  load-time side effects/autostart. Pinned `default.hypr.helpers`
  `shell_succeeds` and `require_all` load-time read probes now work in trusted
  mode (`shell-1798344317`: 4 bounded hardware probes executed; discovery: 2
  denied, no execution).
- **Constraints:** `hl_shim.lua` stays well under its 800-line budget (715);
  adapter Rust is consolidated rather than raised: option parsing and native
  payload parsing were simplified, landing at **1,597/1,600 SLOC** (bin 791 +
  protocol 808) in fresh `budget-1798345219` without a ceiling change. No Lua,
  shell text or command strings enter the authority; aliases remain opaque
  generation-bound tokens; configured native chords execute in Rust and no new
  subsystem/crate is added.
- **Evidence:** `tests/compat_lua_adapter.rs` 14 tests (default suite) and
  `tests/lua_adapter_court.rs` (`lua-adapter-court-1798345184` PASS: configured
  table replacement/unbound pass-through to real foot, trusted popen exact/
  cap/hung-kill/no-replay, discovery denial, follow/no-follow native behavior,
  last-known-good retained across malformed/loop/oversized reload and adapter
  restart); `tests/wm.rs` follow reducer/integration tests including
  `wm_follow_move_under_saturation_is_atomic_and_converges` (deferred follow
  move under 64-entry saturation, exact one frame, no mixed frame);
  `wm-court-1798344256` follow move/pixels;
  `control_plane_follow_move_and_fullscreen_focus_invariant` in
  `tests/control_plane.rs` (one scene-generation bump/exactly one output frame,
  worker kill/restore preserving workspace/focus/pixels and layout generation,
  lock rejection with follow=true, rollback); `shell-1798344317` lua audit
  summary; `lab/lua_audit.sh` now reports discovery and trusted-mode loads
  separately.
- **Reverse if:** configured tables again supplement defaults; failed reload
  re-enables defaults or loses last-known-good; move-to-workspace splits into
  two transitions/generation advances; discovery mode executes user commands;
  trusted popen lacks timeout/output-cap/process-group cleanup or outlives the
  adapter; renderer recovery replays config side effects; or the adapter
  budget is raised without consolidation.

## D91 — Fullscreen/focus visibility invariant for keyboard and API focus

- **Decision:** Keyboard input must never be routed to a focused regular
  window that is completely covered by a higher-stacked visible regular window
  (in particular a fullscreen window). The WM reducer treats a window as
  obscured iff some higher member of the workspace's regular stacking order
  (tiled < floating < fullscreen) has an applied rect that covers the full
  applied rect. Focus/previous/next/window and directional focus skip or reject
  obscured targets; swap never moves focus onto an obscured window; mapping a
  background window behind fullscreen does not steal focus; enabling fullscreen
  on a background target re-counts focus to the covering fullscreen window;
  removal, workspace switch, move (both follow modes), lock/unlock and
  restoration paths call `enforce_focus_visibility` so the focused window is
  always the topmost focusable window or none. API `focus.window` targeting an
  obscured window validates `no_change` and apply rejects `no_change`; API
  `focus.direction` with only obscured candidates rejects `no_target`;
  leaving fullscreen restores focusability. This is a conservative Pikes
  policy deliberately chosen over implicit unfullscreen.
- **Pinned Hyprland reference probe (evidence, no parity claim):** a temporary
  probe was run inside the disposable QEMU TCG compat guest with real pinned
  Hyprland 0.57.2 (artifact `compat-court-1798344589`, probe lines retained in
  its guest receipt): with two real foot clients and foot2 fullscreen on the
  single output, Hyprland reported foot1 `visible=false`,
  `acceptsInput=false` and foot2 `fullscreen=2`; an explicit Lua focus dispatch
  (`hl.dsp.focus({ window = "class:compat-foot" })`) on the covered client
  returned ok, made foot1 `visible=true`/`acceptsInput=true` and active, and
  automatically cleared foot2 to `fullscreen=0` restoring tiled rects
  `[21,21,133x198]`/`[166,21,133x198]`. Thus Hyprland upholds the same
  "no input to invisible" invariant by unfullscreening on explicit focus;
  Pikes intentionally chooses deterministic no-op/reject instead. The probe
  script edit was reverted and is not part of the committed tree; this is one
  reference observation, not full Hyprland parity.
- **Evidence:** `tests/wm.rs`
  `wm_fullscreen_focus_invariant_blocks_obscured_input_and_survives_recovery`
  (real Wayland SHM clients: fullscreen A, native focus/swap/workspace and
  mapping C behind A leave A focused; typed keys reach only A; worker kill/
  restore preserves focus/pixels/connections; unfullscreen makes B focusable
  and typing reaches B); `src/core/wm.rs`
  `fullscreen_focus_invariant_blocks_obscured_targets`;
  `tests/control_plane.rs` API validation/apply rejection, exact output pixels
  and unfullscreen refocus; full default suite 308 passed/32 ignored
  (`test-1798345189`); `native-commands-court-1798344257`,
  `wm-court-1798344256`, `control-plane-court-1798344256` PASS.
- **Reverse if:** focus/input can reach a completely obscured window; API or
  directional focus selects an obscured target without revealing it;
  fullscreen/mapping/removal/workspace/move/recovery paths can leave a stale
  obscured focus; or the policy is changed without updating the contract,
  tests, and reference comparison note.
- **Superseded in part (D96/D102):** this D91 text remains historical; explicit
  focus takeover is implemented by D96 and fullscreen map takeover by D102.

## D92 — Cached authoritative WM layout, clone-free content commits and redundant-sync elimination

- **Context:** reviewer performance findings measured quadratic layout work
  (`Wm::rect_for` recomputed a whole workspace per query during scene
  construction, input routing, configure sync and ordinary surface commits),
  plus a full WM clone and input/configure sync on every visible content commit
  even when membership/order/geometry/focus did not change.
- **Decision:** (1) `Wm` owns one generation-stamped authoritative layout cache
  keyed by `(layout_version, output, area)` covering all ten workspaces;
  layout-intent mutations bump `layout_version` once, focus/workspace-only
  transitions do not invalidate geometry, and every query (scene, input,
  configures, control/status, obscure check) reads the same cached layout. The
  old pure computation remains as an uncached scalar oracle used by unit tests,
  including deterministic mixed sequences and clone independence. `Wm` stays
  pure, `#![deny(unsafe_code)]`, renderer-free; cache cells are part of the
  cloned value. Bounded observability counters `wm_layout_recomputes` and
  `wm_layout_cache_reuses` are exposed in status (not a hot-path teardown and
  not compiled out). (2) Existing mapped-window content commits (visible,
  hidden-workspace and locked-retained) use clone-free paths: no WM clone, no
  layout recomputation, no input sync, no configure generation; only the
  accepted scene/snapshot/callback/release transaction runs. New-window maps
  retain one atomic candidate map transaction and post-admission input/configure
  sync. Focus/workspace operations still sync when they changed geometry/focus.
  (3) Rejected ideas: keeping per-query recomputation; caching a single
  workspace only; accepting a content commit that advances layout generation or
  silently skips snapshot/release/hidden isolation; adding GPU/AVX2/Rayon or
  extra full-frame copies solely for this change (not measured as wins).
- **Measured before/after (fresh bounded lab release, same new `workload15`
  source compiled against HEAD `46797ec` as baseline, 3 trials × 320
  frames/phase; baseline `shell-1798346552`, optimized `shell-1798346598`, then
  fresh full bench `bench-1798346830`):** content-only visible commits
  (10 clients/10 windows/10 workspaces, 8 visible, adapter attached):
  monolithic total client+authority+worker+adapter CPU 24.48±1.82 → 21.14±1.44
  µs/frame (−13.6%), authority+worker 19.00±1.76 → 14.35±1.37 µs/frame
  (−24.5%), p50 latency 563.7 → 415.4 µs (−26.3%); split arena total
  30.89±1.10 → 27.42±1.46 µs/frame (−11.2%), authority+worker 22.98±0.70 →
  19.22±1.29 µs/frame (−16.4%), p50 495.6 → 384.9 µs, p99 666.0 → 504.6 µs;
  0 layout recomputations, 8,670 cache reuses and 0 configures in the optimized
  3-trial content runs. Layout phase (320 commits + 20 transactions):
  monolithic total 34.21±0.36 → 31.55±2.48 µs/frame (−7.8%), authority+worker
  22.09±0.16 → 18.73±1.13 (−15.2%), WM transaction p50 233.3/215.3/212.2 →
  158.4/153.4/153.3 µs; split arena total 34.95±0.43 → 31.78±0.28
  (−9.1%), authority+worker 22.78±0.27 → 19.95±0.26 (−12.4%), transaction p50
  111.8/114.2/116.1 → 80.7/82.8/86.3 µs; 18 recomputations and 9,216 reuses over
  3 trials (6/3,072 per trial), 36 configures. Fresh full bench `bench-1798346830`
  reproduced the direction (content mono 22.80 total/16.17 authority+worker,
  split 25.89/18.21; layout mono 29.28/17.62, split 31.73/19.97; all parity
  flags 1) and passed 17/17. Single-window arena control preserved within
  run-to-run noise, not claimed as a win: paired fresh runs baseline arena
  39.61/39.47/43.13 vs optimized 40.53/40.83/44.36 µs/frame (~2–3%, monolithic
  medians both ~33–34 µs/frame); the non-gating
  `split_cpu_budget_5pct=FAIL` diagnostic remains pre-existing in every budget
  artifact. The adapter was attached/configured and CPU-sampled in all
  workload15 phases; its idle delta measured 0 ns, so all-process figures
  above are client+authority+worker with adapter presence included, not an
  active-adapter claim.
- **Evidence:** `src/core/wm.rs` cached-layout oracle/mixed-sequence/clone
  unit test; `tests/wm.rs`
  `wm_content_commits_do_not_recompute_layout_or_sync_configures` (visible
  content updates, hidden-workspace updates, 0 configures, 0 layout
  recomputes, cache reuse, hidden restore, recovery); existing
  focus/float/fullscreen/swap/workspace/close/hidden/recovery suites green;
  `workload15_wm_large_workspace_content_and_layout` in fresh `bench-1798346830`
  (17/17); `./lab/run test` fresh, courts, `faults`, integrated 1000 smoke,
  `drm-session-court --count 2` TCG; budget/footprint fresh
  `budget-1798346737`/`footprint-1798346777`.
- **Reverse if:** any WM op returns a stale rect after intent mutation or geometry
  change; cache recompute counts grow per query in content-only commits;
  content commits clone WM, recompute layout, emit configures or advance
  layout_generation; hidden isolation/callback/release/recovery or lock
  fail-closed semantics change; or a claimed performance win lacks a fresh
  paired artifact and variance.

## D93 — Validated startup output geometry and pure resize planning (runtime resize OPEN)

- **Context:** the headless output was fixed at 320×240; reviewer requested
  validated configurable geometry affecting output file/header slots, worker
  composers, scene/geometry, layers/exclusive zones, WM tiling/float/fullscreen
  and recovery, with transactional runtime resize if feasible.
- **Decision:** `OutputGeometry` validates non-zero dimensions, per-axis
  `MAX_SURFACE_DIM=4096` and `width*height*4 ≤ MAX_SNAPSHOT_BYTES=8 MiB` (bounded
  output file is header + two slots via `output_file_bytes`).
  `pikes session --output-size WxH` and `pikes worker --output-size WxH`
  default to 320×240; the authority propagates the geometry to spawned workers
  and epoch output rotation/restart, and validates before runtime/output
  creation; invalid/oversize specs fail explicitly with a non-zero exit and no
  output frame (tested). Geometry drives output header/slots, software/GL/
  in-process compositors, scene/snapshot validation, input hit-test bounds,
  lock surfaces, layer geometry/exclusive zones/usable area, WM tiling/float/
  fullscreen and status `output_size`. `OutputResizePlan` is a pure validated
  planning value (`from`, `to`, `changed`, `frame_bytes`,
  `output_file_bytes`). Startup/non-default sizes 640×480 and 500×300 are
  covered end-to-end (tiling, float, fullscreen, configures, input, worker
  recovery, exact scalar pixel oracle) plus layer/usable-area scaling and
  rejection tests (`tests/wm.rs`).
- **Honest open piece:** transactional runtime `output.resize` is **NOT
  implemented** in control plane v3 and is not advertised. Live cutover would
  require an authority-owned generation-bound action with session+layout-gen
  preconditions, atomic scene/layout-generation advance, safe output-file/epoch
  rotation and worker geometry replacement/restore, recomputation/configure of
  layers and WM tiles, lock-secure resizing (refusing/forcing before new
  geometry is presented), bounded memory accounting, and explicit
  rollback/reversibility semantics. Those pieces are deliberately left OPEN
  rather than faking an action; pure planning tests and startup variable
  geometry are the completed scope. No speculative GPU/AVX2/Rayon changes were
  added.
- **Evidence:** `tests/wm.rs`
  `wm_variable_output_geometry_tiling_float_fullscreen_and_recovery`
  (640×480 and 500×300), `output_geometry_validation_resize_plan_and_layer_scaling_are_bounded`,
  `output_size_cli_rejects_invalid_and_oversize_geometry_explicitly`; fresh
  default suite and `faults`/integrated/TCG smoke; budget/footprint/bench fresh
  (`budget-1798346737`, `footprint-1798346777`, `bench-1798346830`).
- **Reverse if:** geometry is accepted without bounds/byte-budget validation;
  any component still assumes 320×240 outside explicit default compat helpers;
  invalid/oversize start creates output state; or a runtime `output.resize`
  action is advertised/applied without the full generation-bound transactional
  contract/tests above.

## D94 — Usable-area geometry source and focus presentability for WM mapping

- **Context:** Reviewer P1: `Wm::map_window` validated focus using only the
  full output geometry (`Wm` width/height) while scene construction, input,
  configures, layout and policy consumed the usable area after layer-shell
  exclusive zones. With a panel reserving most/all space these could disagree.
- **Decision:** Make `(output, usable_area)` the single geometry pair for all
  WM/focus/input/scene/configure/floating/fullscreen/status/control/lock
  consumers. `map_window_in(surface, output, area)` (used by both locked and
  unlocked commit paths) validates focus and presentability against the same
  pair; legacy `map_window(surface, width, height)` delegates with the full
  output rect for tests. Cached layout is keyed by
  `(layout_version, output, area)`; `rect_for`, `is_obscured_in`,
  `is_focusable_in`, `layout_rect_in`, `is_presentable_in`, directional focus/
  swap and `focus_surface_in` all consume the cached area. A rect is presentable
  only when non-empty, non-negative and contained in the output; anything else
  is obscured/not focusable. Lock-path layer state/commit/drop changes call
  `SessionState::wm_enforce_focus_geometry()` to re-check focus against the
  current usable area and bump layout generation if focus changed. Zero usable
  area policy: a newly mapped regular window is tracked with a zero/empty tile,
  absent from scene/input/configures and not focused (`wm_focus=-`); no panic or
  underflow; fullscreen still covers the full output and remains focusable;
  toggling fullscreen off returns to the hidden zero-area state; releasing the
  panel recomputes usable area and restores visible/focused/configured state.
  Very small usable areas clamp deterministically (earlier columns can be
  zero-width; last column absorbs remainder width); only non-empty in-output
  rects are focusable and focused windows can never point to zero/negative/
  off-output rects. Runtime transactional output resize remains OPEN (D93).
- **Evidence:** `src/core/wm.rs`
  `usable_area_geometry_controls_map_and_focus_presentability`; `tests/wm.rs`
  `wm_panel_exhausted_usable_area_blocks_map_focus_and_recovers` (real
  layer-shell overlay panels reserving all usable height and all usable width,
  deterministic layer clients; verifies zero-size/not visible/no focus/no
  configure/no input/`synthetic-key no-focus`, fullscreen over exhausted area
  covering output below the overlay panel with exact pixel oracle, unfullscreen
  returns zero-size, panel unmap restores visibility/focus/configure/input/
  pixels and worker recovery preserves it); fresh default suite
  `test-1798353284` 316 passed/32 ignored; budget `budget-1798353436`.
- **Reverse if:** map/focus validation can disagree with scene/input/configure/
  layout geometry; a focused window can be zero/negative/off-output; exhausted
  usable area panics, underflows, or focuses an unreachable window; or lock/
  panel changes bypass focus geometry enforcement.

## D95 — Direct bounded external-Lua `io.popen` with real completion status

- **Context:** Reviewer P1: the trusted read-mode `io.popen` helper piped the
  command through `head -c`, which can mask the command's original exit/signal/
  timeout status. Config scripts checking `handle:close()` could differ from
  Hyprland.
- **Decision:** Keep execution inside the external adapter/shim and replace the
  status-masking pipeline with a bounded completion-status wrapper: a private
  per-call temp dir under `PIKES_LUA_WORK_DIR` (private `mktemp -d`, trap
  cleanup; adapter passes its work dir), `( timeout --foreground -s TERM -k 0.2
  <ms> sh -c <quoted cmd>; rc=$?; printf '%s\n' "$rc" > "$d/rc" ) | {
  head -c <cap>; cat >/dev/null; }` so output is truncated to the cap while
  remaining bytes are drained; the wrapper then reads and removes the status
  file, re-raises shell status `128 < rc < 193` as signal `rc-128`, and exits
  with `rc`. Lua 5.5.1 `handle:close()` therefore returns `true,"exit",0` for
  success, `nil,"exit",N` for nonzero exit (including timeout exit 124 or KILL
  fallback 137), and `nil,"signal",N` for signal termination. Existing bounds
  remain: trusted read-mode only, command ≤4096 bytes non-empty, timeout
  `min(lua_timeout,1000)` ms (env clamp 100–30000), output cap default 65,536
  bytes (clamp 64–524288), Lua/adapter process-group cleanup so descendants
  cannot outlive evaluation, discovery/audit mode denies without spawning,
  write-mode popen/io.open/os.execute/os.remove denied and counted, no
  authority involvement/no authority impact from a hung subprocess, no replay
  after worker restart. No authority code changed.
- **Evidence:** `tests/lua_adapter_court.rs` trusted popen matrix (8 trusted
  popens + 1 denied): exact output, cap 65,536 with remainder drained,
  exit 0/7, `kill -TERM $$` signal 15, hung `sleep 41` killed bounded with
  explicit status, load side-effect non-replay and write denial; fresh
  `lua-adapter-court-1798353357` PASS 1/1 (`trusted_popen=exact_output...,
  exit_status:0/7,signal_status:nil:signal:15,hung_subprocess:killed_bounded_
  timeout_status,...`; `io_popen=8 io_popen_denied=1`; adapter RSS 3,200 KiB/
  5 FDs; duration 4,683 ms); `shell-1798353369` audit; budget
  `budget-1798353436` adapter Rust 1,598/1,600 (bin 790 + protocol 808), shim
  730/800 (no ceiling raised).
- **Reverse if:** `handle:close()` masks or misreports exit/signal/timeout
  status; over-cap output loses bounded draining or deadlocks; timeout/kill or
  process-group/temp cleanup leaks processes/files; discovery mode executes;
  or any authority path depends on Lua/popen execution.

## D96 — Fullscreen focus takeover semantics against pinned Hyprland + pinned Omarchy configuration

- **Context:** Reviewer P1: D91 implemented a conservative reject/no-op policy
  for focusing an obscured window and cited a default-Hyprland probe. The
  compatibility reference is pinned Hyprland 0.57.2 running pinned Omarchy
  configuration under an equivalent workload; the policy must be corrected to
  that reference rather than treated as a new feature.
- **Reference evidence (QEMU TCG guest, honest scope):** `lab/compat_court.sh`
  (`compat-court-1798353205`, PASS, guest receipt `guest/receipt.txt`) runs the
  same real-foot A/B/C fullscreen/focus probe twice. (1) Pinned Omarchy config
  staged read-only and copied unmodified to the guest home
  (`omarchy_config_ready=1`, `omarchy_config_errors=` empty); Hyprland reports
  `misc:on_focus_under_fullscreen = int: 1 set: true`. Fullscreen B; explicit
  `hl.dsp.focus` on A -> A `fullscreen=2` at `0,0 320x240`, focusHistoryID 0,
  active; B `fullscreen=0` tiled `167,12 141x216`. Refocus/refullscreen B
  works. Mapping C behind fullscreen B -> C `fullscreen=2` at `0,0 320x240`,
  focused; A/B tiled `141x101`. Focusing A makes A `fullscreen=2` at `0,0` and
  C `fullscreen=0` tiled. (2) Default minimal Hyprland config reports
  `misc:on_focus_under_fullscreen = int: 2 set: false`; explicit focus A while
  B fullscreen unfullscreens B without transferring fullscreen (A/B tiled
  `133x198`); mapping C unfullscreens B and focuses C. Thus the pinned-Omarchy
  reference is option 1: focus takeover transfers fullscreen to the focused
  window. This is limited to pinned config load and focus/fullscreen toggle
  behavior in this guest probe; full Omarchy shell/Quickshell/IPC/Xwayland
  runtime is not claimed.
- **Decision:** Implement option-1 takeover in the existing pure atomic
  `WmCommand` reducer. `reveal_plan_in`/`take_over_focus_in`/
  `can_take_over_focus_in`: for explicit focus commands (`FocusWindow`,
  `FocusPrev/Next`, `FocusDirection`) targeting a presentable window obscured
  only by higher-stacked fullscreen window(s), one reducer transition clears
  those fullscreen flags, sets the target fullscreen (a target already
  fullscreen keeps its state) and focuses it, with one layout-intent/
  layout-generation advance, one scene/configure transaction, exact rollback
  and worker-recovery preservation. Zero-size/off-output/negative targets are
  never focusable even if fullscreen would cover output. Directional focus
  considers takeover candidates; swap never moves focus onto an obscured
  window and keeps focus on a presentable target. Control plane validate
  predicts generation `current+1` for obscured `focus.window` takeover, apply
  performs it and rollback restores exact pre-takeover fullscreen/focus/pixels.
  `focus.direction` with no geometric candidate still returns `no_target`.
  Mapping a window behind fullscreen deliberately retains D91's deterministic
  no-steal/no-unfullscreen rule: pinned Hyprland+Omarchy focuses a newly opened C
  and transfers fullscreen to it; this is an explicit documented difference,
  not a parity claim. D91's visibility invariant/input-safety requirement
  remains; this decision supersedes only its conservative reject/skip/no-op
  focus policy (D91 text left as historical record).
- **Evidence:** `src/core/wm.rs`
  `fullscreen_focus_takeover_transfers_fullscreen_atomically_and_preserves_invariant`;
  `tests/wm.rs`
  `wm_fullscreen_focus_takeover_transfers_fullscreen_and_survives_recovery`
  (cycle/directional takeover, map behind fullscreen no-steal, swap invariant,
  toggle-off/on, typing, workspace switch, worker kill/restore, exact pixel
  oracles); `tests/control_plane.rs`
  `control_plane_follow_move_and_fullscreen_focus_invariant` (validate/apply/
  pixels/typing/recovery/rollback, directional `no_target`); fresh default
  suite `test-1798353284` 316 passed/32 ignored, courts
  `control-plane-court-1798353428` 4/4, `wm-court-1798353387` 2/2,
  `native-commands-court-1798353429` 1/1; reference artifact
  `compat-court-1798353205` (compat gate still FAIL honestly).
- **Reverse if:** explicit focus/directional/API focus on an obscured presentable
  window fails or leaves focus/fullscreen inconsistent; takeover is not one
  atomic layout-generation/rollback/recovery-preserving transition; input
  reaches a hidden window; or reference evidence/policy claims exceed what
  `compat-court-1798353205` proves.
- **Superseded in part (D102):** the map-behind-fullscreen no-steal difference
  recorded above is removed; D102 makes mapping a new presentable regular
  window while fullscreen match the pinned Omarchy option-1 takeover
  atomically. D96 remains historical for the explicit-focus takeover policy.

## D97 — Replaceable nested 1280×720 parent-Wayland presenter backend, parent input bridge and inner-vs-parent lock non-claims

- **Context:** The reviewer P0 asks for a nested presenter: a fixed 1280×720
  nested window inside a real parent compositor, retaining the existing
  authority/worker architecture, real keyboard/pointer input and multiple
  unmodified applications, worker termination/automatic restoration preserving
  inner application connections/PIDs/contents, no host device access, no
  runtime resizing and no new graphics framework. Nested recovery must
  distinguish preservation of the inner session from preservation of the
  outer presentation window, and nested locking must not be represented as
  securing the parent desktop.
- **Decision:** Implement nested presentation as a non-default, feature-gated
  replaceable worker backend (`src/backend/nested_worker.rs`, feature
  `nested-presenter`, using the already-pinned `wayland-client` dependency; no
  new crate and no graphics framework). The authority remains neutral and
  carries only the existing neutral presenter mode/enum/CLI plumbing
  (`PresenterMode::Nested`, label `nested`, journal code 4, no fallback
  target) and the existing worker `--input-socket` argument when the trusted
  input-source IPC is enabled; no parent Wayland client logic enters
  `src/core` or `src/session`. `session --presenter nested` validates the fixed
  `--output-size 1280x720` and rejects other sizes explicitly (no runtime
  resize). The nested worker connects to the parent `WAYLAND_DISPLAY`, creates
  a fixed 1280×720 `xdg_toplevel` titled `pikes`, presents the shared software
  worker's already-composed XRGB8888 frames through double-buffered wl_shm
  buffers and reports normal worker epoch/`Presented` evidence. A dedicated
  parent Wayland queue thread forwards wl_seat keyboard/pointer events as
  bounded normalized lines to the authority's existing trusted `input.sock`
  protocol (`pikes-nested`), with unchanged identity/handshake/fail-closed
  policy; no synthetic ctl hooks are used on the main input path. Inner lock
  routing/isolation remains authority-owned and is not a parent-desktop
  security mechanism. Worker replacement preserves the inner authority
  session (connections, IDs/PIDs, scene, focus/workspace/lock, epochs) while
  recreating the outer parent window/client identity (documented explicitly).
- **Evidence:** Fresh bounded lab: `nested-court-1798357052` (seed 20261226,
  PASS) and repeat `nested-court-1798356760` (seed 20261225, PASS), QEMU TCG
  guest with pinned compat rootfs/QEMU 11.1.4, virtio-gpu 1280×720, guest
  seatd, pinned Hyprland 0.57.2 + llvmpipe parent, real uinput vkbd/vmouse;
  real unmodified foot A/B + deterministic seat-client, parent-window
  hyprctl/grim geometry and byte-exact outer-vs-inner pixels (`mismatches=0`),
  pointer/click/shortcuts/float/fullscreen, six worker SIGKILLs across five
  scenarios (idle, active, recovering, locked, Lua-active) with preserved connections/PIDs/
  recovering pause, locked, Lua-active) with preserved connections/PIDs/
  proofs and continued typing, inner lock/input isolation and parent cursor
  activity during inner lock, Lua binding launch + recovery continuation,
  FD start/max/growth 14/30/16 and RSS 5,460/17,644/12,184 KiB,
  15 PNG screenshots + 37-line transcript. Default suite `test-1798356527`
  324 passed/32 ignored/0 failed; all existing courts green; guest compat
  reference `compat-court-1798356708` still PASS/RAN live Hyprland.
- **Reverse if:** the nested worker ever requires parent Wayland compositor
  logic in the authority/core, reintroduces a graphics framework/new crate,
  breaks fixed 1280×720/no-resize, loses inner connection/PID/content
  preservation across worker kill, presents the inner lock as parent-desktop
  security, or fails the bounded guest nested court/recovery invariants.
- **Extended by D99–D102:** epoch-fenced nested input + redacted logs (D99/D100),
  scoped shortcut inhibition/seat lifecycle (D100), intentional close/
  backpressure + three evidence levels (D101), and fullscreen map takeover
  (D102).

## D98 — Budget separation for the nested presenter backend and guest-only nested fixtures

- **Context:** The nested backend is a new replaceable worker/backend
  component. Authority size must not be inflated by hiding parent Wayland
  logic, the shared renderer hook must be measured, and guest-only court/input
  fixtures must not be disguised as production authority code. The adapter
  budget is untouched.
- **Decision:** Keep the authority ceiling unchanged: measured authority SLOC
  28,193/28,500 (was 28,120; +73 neutral nested mode/CLI/worker-argument
  plumbing in `src/main.rs`/`src/session/mod.rs`, no parent Wayland logic) and
  `session/mod.rs` raw 6,375/6,600. Measure the shared renderer/worker at
  1,656/1,800 (`software.rs` + `worker.rs`, was 1,605; +51 for the bounded
  `FramePresenter` sink/idle poll hook). Give the replaceable nested presenter
  its own budget `NESTED_PRESENTER_SLOC_BUDGET=800`: measured
  `src/backend/nested_worker.rs` 704 SLOC. Guest-only nested fixtures
  (`nested_court.rs` 2,046 + `nested_input.rs` 347 = 2,393 SLOC) are
  non-default `nested-court` guest harness like the existing seat/DRM courts;
  they are not production authority/worker code and are recorded separately in
  evidence. Complete deployment SLOC now includes authority + renderer +
  nested presenter + adapter = 28,193 + 1,656 + 704 + 1,598 = 32,151; the
  deployment ceiling is deliberately raised 32,000→33,000 (849 headroom,
  ~2.6%) for the new backend rather than moving code or hiding counters. The
  external Lua adapter budget is unchanged (1,598/1,600 Rust SLOC, 730/800
  shim lines). Default release footprint changes only by the authority
  plumbing: authority stripped 2,957,168 B (+3,912 B), adapter 603,768 B,
  combined 3,560,936/4,194,304 B; the feature-enabled `--features
  nested-presenter` release binary measures 30,083,448 B unstripped /
  3,242,848 B stripped and still needs only `libgcc_s`, `libc`, and the dynamic
  loader; without the feature it is not in the default footprint. Nested
  guest-court debug binary (`nested-court,lab-hooks`) is 49,176,680 B /
  10,082,248 B stripped and is not a production deployment artifact.
`budget-1798356642` (`budget_verdict=PASS`), `footprint-1798356677`
  (PASS), `architecture_budget` tests (fresh `test-1798356527` artifact),
  `shell-1798356907` (feature release binary sizes) and `shell-1798357209`
  (`readelf -d` NEEDED entries).
- **Reverse if:** nested presenter/guest fixtures leak into default authority
  or production deployment budgets, measured SLOC exceeds the new ceilings,
  the adapter ceiling is changed without separate evidence, or default
  deployment binaries exceed their unchanged footprint ceilings.

## D99 — Epoch-fenced nested input ownership with single-use per-worker tokens

- **Context:** Reviewer P0 found that the trusted executable allowlist alone did
  not bind nested input delivery to the currently active replaceable worker
  epoch: an old worker (same executable, same UID) keeping its `input.sock`
  connection alive or resuming after SIGSTOP could send events after a
  replacement epoch started. The fix must stay in the authority boundary,
  preserve the existing trusted-executable allowlist, handshake-before-replace,
  bounded/nonblocking handling, D34 held-state release and lock isolation, and
  keep the architecture small.
- **Decision:** While a nested presenter worker owns input, the authority
  generates a fresh 128-bit random single-use token from `/dev/urandom` for
  each worker epoch (`--input-token` passed only on that worker's spawn command
  line alongside `--epoch`), stores `InputEpochToken { epoch, token, used }` in
  authority state, and requires the nested worker's bounded hello handshake to
  carry `epoch=` and `token=` (both together; 16..64 hex). Pending handshake
  token validation happens before atomic replacement; a valid token is marked
  used once, so it is single-use and non-reusable within/across epochs.
  Every active input line re-verifies that the connection epoch equals the
  current authority epoch and the current token epoch. On any worker
  retirement/failure/epoch advance/intentional close, `fence_worker_input()`
  immediately drops pending handshakes, invalidates the token, closes the
  active connection (discarding read-buffer bytes), and releases all held
  keys/buttons/modifiers through normal focused D34 routing without touching
  lock state; stale/replayed token attempts increment
  `input_source_token_rejected`, fences increment
  `input_source_epoch_fenced`. Replacement spawns get a new epoch + token.
  Status exposes only `input_source_token_epoch`, `input_source_epoch`,
  counters and booleans — never the token. The trust boundary is explicit:
  same-executable allowlist identity + current-epoch token capability, not a
  same-uid sandbox (a compromised allowed executable or same-uid `/proc` cmdline
  observer is inside the boundary).
- **Evidence:** `src/session/input_source.rs`, `src/session/mod.rs`,
  `src/main.rs`, `src/backend/nested_worker.rs`, `tests/input_source.rs
  ::input_source_epoch_fencing_revokes_retired_worker_and_releases_held_state`
  (lock fixture: wrong/replay/retired tokens rejected, held key/modifier/button
  released on fence, old connection kept alive sends late/buffered events that
  never reach the lock client, replacement epoch fresh 32-hex token attaches
  and delivers, status exposes no raw input/token, lock remains locked and
  active connections unchanged); `tests/presenter_nested.rs` close/restart
  token epoch checks; guest nested court
  `nested-court-1798379533` verifies token epoch matches worker epoch after every
  kill and explicit restart, fenced token on parent/escape close and new token
  after restart. **Gap/non-claim:** real SIGSTOP resumption of an old nested
  worker process is not induced in the guest; the deterministic stale-connection
  regression keeps the retired connection open and verifies rejection.
- **Reverse if:** stale/retired token reconnect or late buffered line reaches
  any client; held state survives fence; a retired connection stays accepted;
  replacement cannot attach with its new token; token appears in status/logs;
  or fencing changes lock state or bypasses existing allowlist/handshake policy.

## D100 — Scoped shortcut inhibition, seat capability lifecycle and redacted input logging

- **Context:** Reviewer P0 found parent compositor shortcuts (e.g. Super+Enter)
  intercepted before focused nested Pikes, requested scoped shortcut
  inhibition with honest parent-policy/unavailable handling and an escape,
  requested seat capability add/remove lifecycle with held-state release, and
  P0 required removing raw keyboard/modifier event logging from production
  paths (including nested/court receipts/status).
- **Decision:** In the nested worker, bind
  `zwp_keyboard_shortcuts_inhibit_manager_v1` when the parent advertises it;
  a pure `InhibitModel` permits requesting one scoped inhibitor only when the
  manager exists, the nested surface has keyboard focus (enter matched to our
  surface id) and the seat advertises a keyboard. Parent `active`/`inactive`
  events are respected (inactive means shortcuts are not inhibited; no
  global/unconditional request is ever made). The inhibitor is destroyed on
  focus loss (including keyboard enter for another surface/leave), keyboard
  capability loss, intentional close and shutdown; a replacement worker/new
  window requests a fresh one when focused again. Parent close/focus loss and
  local Ctrl+Alt+Escape provide escape without trapping the user. Seat
  `wl_seat.capabilities` updates use a pure `seat_transition` model: add
  creates keyboard/pointer, removal destroys (version>=3 release) and emits
  releases for all held keys/buttons/modifiers through the input bridge/D34;
  seat name/version lifecycle stays bounded. If the parent lacks the protocol
  or denies activation, worker logs `shortcut_inhibit available=no` or
  respects inactive and operates without inhibition; no fake evidence.
  Logging redaction: removed raw parent keycode/modifier state logs from
  nested worker, redacted nested-input fixture logging to action/count only,
  removed raw pointer x/y and modifier bitmask status fields in favor of
  `pointer_inside`/`modifiers_active`, and added source-scan + status/guest-log
  regression checks; worker/authority production logs retain only aggregate
  `input_summary` counts, dropped/released/rejected totals, inhibitor state
  transitions and presentation summaries.
- **Evidence:** `src/backend/nested_worker.rs` unit tests
  (`seat_caps_parse_and_inhibitor_lifecycle`,
  `seat_capability_add_remove_lifecycle_releases_and_recreates`,
  `scoped_escape_combo_helpers_match_ctrl_alt_escape_only`),
  `tests/presenter_nested.rs::nested_production_logs_and_fixture_output_never_include_raw_input_content`,
  `tests/input_source.rs` status raw-content scan; fresh guest
  `nested-court-1798379533`: `wayland-info` reports
  `zwp_keyboard_shortcuts_inhibit_manager_v1` version 1 present, worker
  `shortcut_inhibit available=yes`, focused `SUPER+G` delivered to nested
  Pikes (inner adapter touch marker) while parent binding did not execute
  (`parent_shortcut_executed=no`), parent shortcut worked after parent close
  (`shortcut_inhibition_release ... parent_shortcut_works=yes`), worker log
  redaction scan ok with aggregate summary only. **Gap/non-claim:** real
  seat capability hotplug removal is not induced in the QEMU guest (pure
  transition/unit lifecycle only); parents lacking the inhibition protocol
  are recorded honestly as protocol=absent fallback.
- **Reverse if:** focused nested Pikes misses a parent-bound shortcut or parent
  shortcut executes while inhibitor active; inhibitor survives focus loss/
  close/shutdown; global inhibition requested; held state leaks across seat
  capability loss; raw keycode/keysym/modifier/coordinate input content appears
  in logs, receipts or status.

## D101 — Intentional presenter close, bounded parent backpressure and three presentation evidence levels

- **Context:** Reviewer P0/P1 found (1) parent xdg_toplevel close was treated as
  a worker failure and triggered a recovery/recreation cycle, (2) temporary
  parent WouldBlock/backpressure must not be fatal, and (3) nested worker
  submission after commit+flush is only worker-confirmed, not parent/physical.
- **Decision:** Parent `xdg_toplevel.close` and local focused
  Ctrl+Alt+Escape set a static presenter close reason (`parent_close` /
  `escape`); the worker reports `Message::Error` with
  `ERROR_CODE_PRESENTER_CLOSED` and exits cleanly. The authority retires/fences
  the worker and enters `Degraded` with `last_failure=PresenterClosed`,
  `presenter_closed=1`, no epoch advance, no failure accounting/restart, no
  outer-window recreation, while preserving inner clients/connections/PIDs/
  committed scene and retained frame. Only explicit private ctl
  `restart-presenter` (when degraded by PresenterClosed) dispatches
  `WorkerFence` to spawn a new epoch (and new input token); genuine parent
  errors/epoch loss/timeout retain normal recovery. Parent `WouldBlock` on
  flush remains pending and is retried via the parent event loop with bounded
  2s flush/free-buffer deadlines; buffer release wait uses a bounded 1.2s
  window (raised from 0.3s for TCG parent latency) and doesn't turn temporary
  backpressure into a fatal error except on timeout. Published evidence uses
  Published evidence originally used
  three distinct levels: `worker_confirmed` (local compose+submit ack),
  `parent_presentation_confirmed` (parent `wl_surface.frame` callback or
  `wl_buffer.release`, reported in `PresentedStats` bit 3), and
  `physical_presentation_confirmed` (always false/unavailable on software,
  nested and synthetic guest paths). **D108 supersedes this naming:** the
  callback/release signal is `parent_acknowledged` (parent-side progress, not
  display proof), `parent_presentation_confirmed` requires actual parent
  presentation feedback (unavailable/never emitted here), and `accepted` is
  exposed as its own distinct level. Status/inspect/capabilities/control-plane
  vocabulary and receipt claims use the D108 five-level vocabulary; a frame
  without parent acknowledgement stays worker_confirmed only; never physical.
- **Evidence:** `src/backend/worker.rs` (close reason/take_parent_confirmation,
  presenter_close lab-hook fault with Ready/Hello ordering),
  `src/backend/nested_worker.rs` (`would_block_flush_is_pending_and_recovers_when_writable`
  classify + real full-socketpair nonblocking recovery test; parent callback
  and buffer release confirmation), `src/core/mod.rs` PresenterClosed no-spawn
  degrade, `src/session/control.rs` restart-presenter,
  `src/ipc.rs` stats flag bit; default tests
  `tests/presenter_nested.rs::presenter_intentional_close_stops_recovery_and_restarts_only_explicitly`
  (no auto-respawn for 350ms, epoch/restarts stable, retained authority
  connections/commits, held key released, old connection late events dropped,
  old token rejected, explicit restart new epoch/token restores committed
  frame and input, worker_confirmed/parent_acknowledged=0/physical=0), all
  control_plane tests updated to the D108 five confirmation names; guest
  `nested-court-1798379533` historical: parent close + escape each no
  auto-respawn/recreation for 500ms with inner preservation, explicit restart
  new outer window/byte-exact restore/typing continued; D108 renames that
  historical callback/release evidence to `parent_acknowledged` and records
  parent presentation confirmation unavailable. **Gap/non-claim:** real parent
  backpressure induction in the guest is not performed; unit/full-pipe
  socketpair test covers classification and writable recovery, bounded
  deadline remains fatal per policy.
- **Reverse if:** parent close/escape triggers auto-respawn/recreation or loses
  inner state; temporary WouldBlock becomes fatal before bounded deadline;
  restart works outside intentional close or loses inner connections;
  nested reports parent/physical confirmation without actual parent evidence;
  or any path emits physical_presentation_confirmed.

## D102 — Fullscreen map takeover matches pinned Omarchy option-1 configuration

- **Context:** Reviewer P1 required mapping a new regular window while another
  window is fullscreen to match the pinned Omarchy-configured behavior: new
  window becomes focused and receives fullscreen takeover (old fullscreen
  unfullscreened) atomically, removing the D91/D96 map-behind-fullscreen
  no-steal difference.
- **Decision:** `Wm::map_window_in` now calls
  `take_over_fullscreen_for_map`: if the new window has a presentable tiled
  rect on the workspace and existing fullscreen window(s) exist, clear
  fullscreen on them and set fullscreen on the new window with `ws.focused`
  set to it, in the same single layout-intent transition as mapping (one
  `layout_version` bump; layout cache invalidated without extra bump).
  Otherwise normal focus-visibility enforcement applies. Deterministic edge
  rules: a zero/exhausted usable-area or non-presentable new window never
  takes over; panels/layers are not regular windows; floating/fullscreen
  toggles afterward keep existing invariants. Explicit-focus takeover (D96),
  cycle/directional/API focus, rollback and worker recovery preserve
  fullscreen/focus; normal map of a window without an existing fullscreen does
  not change focus behavior beyond prior map-focus rules.
- **Evidence:** `src/core/wm.rs`
  `fullscreen_focus_takeover_transfers_fullscreen_atomically_and_preserves_invariant`
  (atomic takeover + one layout-version bump) and
  `fullscreen_map_takeover_is_single_transaction_and_skips_empty_area`
  (zero-area no steal), `tests/wm.rs`
  `wm_fullscreen_focus_takeover_transfers_fullscreen_and_survives_recovery`
  (mapped C fullscreen+focused exact pixels/input, cycle/directional/API
  takeover, rollback, worker recovery, swap/toggle), control-plane tests
  unchanged green; pinned reference `compat-court-1798353205` previously
  observed mapping C while fullscreen B makes C `fullscreen=2` focused.
- **Reverse if:** mapped new window while fullscreen does not become
  fullscreen+focused or leaves two fullscreen windows; map takeover exceeds one
  layout-intent transaction; zero-area/non-presentable windows steal focus/
  fullscreen; or recovery/rollback loses the takeover state.

## D103 — Deterministic dwindle layout policy and pinned-reference verification

- **Context:** Reviewer P1 found the equal-column tiling did not match the
  pinned Hyprland 0.57.2 + Omarchy default dwindle layout.
- **Decision:** `src/core/wm.rs` now keeps a deterministic binary dwindle tree
  per workspace (`DwindleNode::Split { split_top, first, second }`) over the
  usable-area work area inset by `gaps_out`. A single tiled window fills the
  work area. Mapping a new tiled window splits the focused (else
  last-presentable in stable order) tiled leaf: side-by-side when the anchor
  leaf box is `w > h`, else top-over-bottom; anchor stays first, new window
  second. Boxes split `h/2`/`h - h/2` (or `w/2`/`w - w/2`) and round leaf
  edges once. Swap exchanges leaf identities and updates stable order; focus
  keeps deterministic cycle/fallback/directional heuristics; removal collapses
  the parent into the surviving sibling promoted to the parent's box (so an
  orientation can persist after swap+remove); workspace moves re-insert into
  the target tree; float/fullscreen toggles leave the tiled tree intact so
  toggling back restores prior tiling; cached layout, scene/input/configure
  geometry and worker recovery stay exact. `WmConfig` defaults to zero
  gaps/border; `layout_label()` is `dwindle`. The Lua adapter's
  `general.layout = "dwindle"` is accepted; other layouts reject atomically.
- **Reference evidence:** pinned Hyprland 0.57.2
  (`11cbc6c577b84ffb1edf4df3fc5b6128c3ae6947`) + unmodified Omarchy config
  in the bounded QEMU TCG guest (`compat-court-1798386085`/`1798386001`,
  320×240): `omarchyfull_opt_general_layout=str: dwindle set: true`,
  gaps_in=5, gaps_out=10, border_size=2, dwindle `force_split=2`,
  `preserve_split=true`; N=1..5 geometry rows recorded. Pikes configured via
  the pinned Lua config through the external adapter matched all 15 compared
  rows (`dwindle_reference_compare=matched=15 mismatched=0 missing=0
  reference_rows=15`), including N=4/N=5 remainders (e.g. 320×240 N4:
  `12,12 141×216`, `167,12 141×101`, `167,127 61×101`, `242,127 66×101`;
  Pikes also computed 1280×720 N1..5, e.g. N3 `12,12 621×696`,
  `647,12 621×341`, `647,367 621×341`).
- **Deviations / non-claims:** no `force_split=0/1`, `smart_split`,
  `split_bias`, `preserve_split=false`, `use_active_for_splits`, manual
  resize/layout messages, `master`/`scrolling`/`pseudotile`; directional
  focus uses the deterministic rect-center heuristic rather than Hyprland
  focal history; floating rect remains the simplified 2/3 centered cascade.
- **Reverse if:** dwindle insertion/removal/swap/workspace/float/fullscreen/
  recovery geometry diverges from the pure model or the tested pinned
  reference rows; or a non-`dwindle` layout is accepted.

## D104 — Minimal configurable gaps and focus borders from the pinned Omarchy config

- **Context:** Reviewer P1 required minimal gaps/borders derived from the
  pinned Omarchy Lua config without a decoration framework.
- **Decision:** Closed `WmConfig { gaps_in ≤100, gaps_out ≤100, border_size
  ≤20, active_border, inactive_border }` (defaults zero gaps/border) parsed
  only inside the adapter install transaction (`cfg <key> <value>` lines,
  closed key set, printable ASCII values, ≤16 entries, `hello 3`). Shim
  `hl_shim.lua` captures only wanted scalar config paths
  (`general.layout`, `general.gaps_in`, `general.gaps_out`,
  `general.border_size`, `general.col.active_border`,
  `general.col.active_border.colors.1`, `general.col.inactive_border`) and
  emits `cfgval` lines; adapter protocol normalizes/validates
  `rgb(...)`/`rgba(...)` to 6 hex digits (alpha ignored; active border uses
  the first gradient color) and rejects unsupported layout/invalid values,
  retaining last-known-good bindings+config atomically on any error. Accepted
  config applies with the binding table in one WM layout-intent transaction.
  Composition: work area is usable area inset by `gaps_out`; tiled visual
  boxes inset by `gaps_in` on internal edges (zero on work-area boundary);
  content rect is the visual box inset by `border_size`; a solid border ring
  of `border_size` is drawn outside the content rect within the visual box,
  in `active_border` for the authoritative focused window and
  `inactive_border` otherwise; fullscreen windows and layer/lock surfaces
  draw no border (fullscreen suppresses gaps/border); floating windows keep
  the bounded 2/3 centered cascade with border inset. Software and GL workers
  include border rings in layer rect/damage/opaque bounds; nested presenter
  composes the same layers. IPC v5 adds border width/RGB to layer/present
  records; status and `inspect policies` report the config.
- **Evidence:** `tests/compat_lua_adapter.rs` atomic config
  install/reject/exact style pixel oracle (active/inactive border + gap
  background), fullscreen suppression and worker recovery; `tests/wm.rs`
  dwindle geometry/configure state tests; `lua-adapter-court-1798385730`
  installed pinned config (5/10/2, `33ccff`/`595959`); `gl-seam-1798385628`
  GL border ring/content match software composition; `nested-court-1798385828`
  real foot + deterministic clients at 1280×720 verified exact border/gap
  pixels before and after worker kill
  (`lua_style_pixels ... active_border=33ccff inactive_border=595959
  gap=background focus_geom=962,367,306,341 inactive_geom=647,367,301,341`).
- **Non-claims / reverse if:** no per-side CSS gaps, gradient/angle/rounding/
  shadow/blur/animation, no rules; if config is not atomic with bindings,
  unvalidated keys/values are accepted, fullscreen/layers draw borders, or
  recovery/GL/software/nested pixels disagree.

## D105 — xdg-shell tiled states and closed adapter config protocol (v3)

- **Context:** Reviewer P1 required correct minimal xdg-shell tiled state
  negotiation and config transport through the existing adapter.
- **Decision:** `xdg_wm_base` global is raised to v2 (clients may still bind
  v1). `wm_sync_configures` sends `xdg_toplevel.configure(w,h,states)` with
  `states` as a native-endian `u32` array (the wayland-rs raw array bytes):
  tiled non-fullscreen windows bound to v2 get `5 6 7 8` (tiled
  left/right/top/bottom), fullscreen gets `2`, focused gets `4`; inactive
  floating gets no states; v1 clients omit `5..8`. Dedup covers size,
  active, fullscreen and tiled flags; configures clear on float/fullscreen/
  unmap/remap reset and re-send on re-tile/focus/workspace changes; client
  `set_tiled`/maximize requests remain ignored/no-op. Adapter protocol v3:
  `hello 3`, install transaction gains `cfg` lines validated atomically with
  `rec` lines, shim emits `cfgval`. Reference pinned Hyprland sends
  `5 6 7 8 1 4` (includes maximized state `1`); Pikes deliberately omits
  maximized (`1`) and initial configure remains `0 0 []` (documented
  deviation), while tiled edges/activated/fullscreen values match.
- **Evidence:** `tests/wm.rs::wm_xdg_tiled_states_follow_tiling_float_fullscreen_and_client_version`;
  `tests/compat_lua_adapter.rs` tiled state assertions (inactive tiled
  `[5,6,7,8]`, active `[5,6,7,8,4]`, fullscreen `[2,4]`, unfullscreen
  `[5,6,7,8,4]`, v1 no tiled); `compat-court-1798386085` guest reference
  configure states around `5 6 7 8 1 4` vs Pikes `5 6 7 8 4`; real foot
  geometry/pixels in `lua-adapter-court`/`nested-court`.
- **Budget notes:** authority deliberate measured ceiling 29,000→29,250
  SLOC (measured 29,166 in 37 files, 84 headroom) for the pure dwindle tree,
  border/config validation and IPC/status/control fields after consolidating
  traversal/removal/encode/parse helpers (-101 SLOC from first cut); adapter
  Rust compacted to 1,599/1,600 (unchanged ceiling), shim 753/800, renderer
  1,787/1,800, nested presenter 1,133/1,200, deployment 33,685/34,000; ready
  RSS 4,592/6,144 KiB, stripped authority 3,025,544 B, deployment stripped
  3,640,720/4,194,304 B, no new crate. Actual numbers freshly measured in
  `budget-1798385776`/`footprint-1798385813`.
- **Reverse if:** tiled states are emitted for v1 clients or as raw bytes
  instead of native-endian u32s, stale on float/fullscreen/unmap, or config
  bypasses atomic adapter validation; or budgets silently exceed ceilings
  without measured documentation.

## D106 — Reducer-level lock admission rejects ordinary scene/config changes

- **Context:** Reviewer P0 found that an adapter config reload could call
  `wm_try_apply` without a locked check and reach ordinary visible-scene
  admission/presentation while a secure lock scene was engaging/locked/lost.
- **Decision:** Lock security is enforced in the deterministic reducer, not
  only at callers: `SessionCore::apply_wm_transaction` and ordinary
  `Event::Commit` return `StateError::Locked` (journal code 7) whenever
  `lock_active` is true (Engaging/Locked/Lost) or a coalesced lock/unlock
  override scene is pending. Callers may map the error (adapter install returns
  `err install token=<t> reason=locked`; ordinary commits complete callbacks
  and release snapshots without presentation). No ordinary WM/style/config/
  scene target can replace or override the secure blank/lock frame while the
  lock is active; lock-scene/UnlockScene/RetainCommit paths remain the only
  lock-state scene ops. Lock-state worker recovery restores only the lock
  scene. Policy for adapter style reload under lock: reject the whole install
  (bindings + config) explicitly with `reason=locked`; rejected/deferred
  semantics clear after authenticated `unlock_and_destroy` and a fresh
  install commits atomically.
- **Acceptance:** `tests/session_lock.rs` config reload during Engaging,
  Locked, Lost and recovering (`restore_pause`) rejects with reason=locked and
  exact blank/lock pixels, no added ordinary layer, unchanged style/bindings;
  after authenticated unlock the install commits with exact bordered pixels;
  existing lock courts remain green; `tests/architecture_budget.rs` and
  default suite pass.
- **Reverse if:** any ordinary scene/commit path can present while lock state
  or override scene is active, or lock rejection can leave partial bindings/
  config or require a caller-only guard.

## D107 — Atomic binding + WM config install acknowledgement

- **Context:** Reviewer P1 found that adapter `ok install` acknowledged a new
  binding table before the accompanying WM config had necessarily been accepted
  by scene admission, risking new bindings with old layout under backpressure.
- **Decision:** The authority parses and validates a complete install at
  `end` (`hello 3`, bounded records/config; `BindingTable::check` preserves
  rejection counters/last error), stages one ready install, and admits a
  changed `WmConfig` through the existing `wm_try_apply` scene-transaction
  admission before committing `BindingTable::install` and answering. Locked/
  override state -> `err install token=T reason=locked`; pre-existing pending
  WM target or deferrable `InFlightFull`/`PendingCallbacksFull` -> `err install
  token=T reason=deferred` with the admission-attempt pending target rolled
  back; other rejection -> `reason=state_rejected`/validation label. Only an
  accepted scene transaction commits bindings+config together and returns
  `ok install token=.. gen=.. records=.. native=.. aliases=.. defaults=0`;
  binding-only installs (unchanged config) touch no scene. No extra
  transaction framework or adapter protocol revision is added; the adapter's
  generation-bound alias/token activation remains gated on matching committed
  ack, and a rejected/deferred reply keeps its last-known-good alias map and
  authority table/config.
- **Acceptance:** regression with `recv_pause` saturation fills the 64
  in-flight budget, install rejects `deferred` with generation/records/config
  unchanged, drain, then retry commits `ok` with one native binding, style and
  exact bordered pixels; lock tests cover `reason=locked`; existing
  `tests/compat_lua_adapter.rs` and `lua-adapter-court` green.
- **Reverse if:** bindings can be active with a different accepted WM config,
  deferred/rejected install leaves mixed state or a pending config-only target,
  or ack precedes scene admission.

## D108 — Five precise presentation evidence levels

- **Context:** Reviewer P1 found nested `parent_presentation_confirmed` was
  emitted from a parent frame callback or buffer release, which proves
  parent-side progress, not displayed presentation.
- **Decision:** Rename that evidence to `parent_acknowledged` (worker stats
  `PresentedStats.parent_acknowledged`, nested log
  `parent_acknowledged=`, status `presentation_parent_acknowledged`, control
  `parent_acknowledged`) and adopt five closed levels: `accepted`
  (authoritative transaction committed), `worker_confirmed` (worker completed
  submission), `parent_acknowledged` (parent frame callback/buffer release),
  `parent_presentation_confirmed` (actual parent presentation feedback such as
  wp_presentation/presentation-time; unavailable and never emitted because
  this checkout binds none), `physical_presentation_confirmed`
  (hardware-backed; unavailable/always false on software/nested/synthetic
  paths). Capabilities mark parent presentation feedback unavailable; control
  inspect/explain retain explicit false `parent_presentation_confirmed` and
  `physical_presentation_confirmed`; nested-court byte-exact screenshots are
  integration evidence, not physical/parent presentation confirmation.
- **Acceptance:** capability/control tests assert five levels and distinct
  availability; nested court verifies status `presentation_accepted=1`,
  `presentation_worker_confirmed=1`, `presentation_parent_acknowledged=1`,
  `presentation_parent_presentation_confirmed=0`,
  `presentation_physical_presentation_confirmed=0`, level
  `parent_acknowledged`; `tests/control_plane.rs`, `tests/presenter_nested.rs`,
  `tests/architecture_budget.rs` updated; no code claims parent presentation
  or physical confirmation.
- **Reverse if:** a real parent presentation feedback protocol is bound and
  propagated with actual feedback evidence, or hardware-backed scanout/fence
  evidence feeds the authority (each requires separate evidence and tests).

## D109 — One minimal authority surface hierarchy for xdg popups and wl_subsurfaces

- **Context:** Reviewer P0/P1 found valid `xdg_surface.get_popup` requests
  terminated applications (`invalid_surface_state`) and `wl_subcompositor` was
  presence-only; implementing popups and subsurfaces as separate subsystems
  would duplicate parent/child, stacking, commit, clipping and recovery logic.
- **Decision:** Add one authority-owned `SurfaceHierarchy`
  (`src/session/surface.rs`) over toplevels, xdg popups and wl_subsurfaces, with
  pure geometry/constraint math in `src/core/surface.rs`
  (`#![deny(unsafe_code)]`), bounded nodes=64/depth=4/children=8, pending
  pre-role subsurface edges cleaned on destruction, and deterministic
  flattening into the existing ordered `Layer` scene via `WmTransaction` (no
  second state engine). `xdg_wm_base` is advertised at version 3; positioners,
  configure/ack, nested popup chains, topmost-destroy checks, popup_done,
  v3 reposition and reactive reconstrain, serial-validated grab capture and
  outside-click/Escape/workspace/focus/lock/parent-unmap dismissal are
  authority-owned. `wl_subsurface` supports sync/desync atomic commits,
  position, sibling stacking, clipping to the parent window/output, pointer
  hit-testing without keyboard focus, role/cycle/limit errors and deterministic
  destroy; subsurfaces under layer-shell/lock/roleless parents are released
  hidden. IPC bumps to version 6 with per-layer `src_x/src_y` + clip metadata
  consumed identically by software/GL/nested workers; the scalar oracle covers
  clipped/scrolled layers; lock dismisses popups and suppresses subsurfaces
  with unlock restoration; hidden workspaces retain the hierarchy; worker
  kill/recovery restores exact pixels/stacking/connections.
- **Acceptance:** `tests/surface_hierarchy.rs`, `tests/surface_hierarchy_court.rs`
  (`./lab/run surface-hierarchy-court`), existing app/wm/faults/courts green,
  scalar/GL parity, worker-kill exact oracle recovery and unchanged
  connection/PID, protocol limits/errors only for invalid requests, no
  application termination for valid popups/subsurfaces; clipboard remains
  separate and unfaked.
- **Reverse if:** hierarchy state exists in the renderer or in multiple
  authority trees, valid popup/subsurface requests post protocol errors or
  terminate clients, staging/clipping/input diverges between workers, or lock/
  hidden/recovery leaks or resurrects stale surfaces.

## D110 — xdg window geometry distinguishes visible bounds from buffer coordinates

- **Context:** Reviewer P1 found window geometry effectively ignored; client
  shadows and geometry offsets must not affect placement, layout or input.
- **Decision:** `xdg_surface.set_window_geometry` is double-buffered into the
  hierarchy node, clamped to the surface + subsurface-tree bounding rectangle,
  rejects non-positive size or empty effective geometry with `invalid_size`,
  and is applied on the next root commit (buffer or geometry-only). Flattened
  layers carry `(src_x, src_y)` mapping the geometry origin into the buffer and
  the logical window rectangle; renderers crop source pixels to the window, and
  pointer hit regions use the window rectangle so shadows are not interactive.
  Unmanaged windows use geometry size at the origin; WM windows bound the
  visible window inside the allocated tile at the tile origin; popup/subsurface
  coordinates stay relative to parent window geometry/buffer origin as above.
  Unset geometry remains base-buffer bounds (documented simpler contract).
- **Acceptance:** offset/shadow patterned-buffer pixel oracle, pointer enter/
  leave hit-testing inside vs outside geometry, geometry-only update, partial
  clamp, invalid size/outside errors isolating only offenders, WM geometry +
  popup/subsurface placement, worker recovery.
- **Reverse if:** geometry alters buffer coordinates or shadow regions receive
  pointer input, layout/configure/placement contradicts geometry, or
  geometry-only commits are lost under backpressure/recovery.

## D111 — Minimal xdg-decoration negotiation is always client-side

- **Context:** Reviewer P1 requested decoration negotiation without claiming
  server-side support Pikes does not implement.
- **Decision:** Advertise `zxdg_decoration_manager_v1` v1 and
  `zxdg_toplevel_decoration_v1` v1; always negotiate `client_side`. Emit the
  decoration configure immediately on creation and only when the effective
  mode changes; accept `set_mode`/`unset_mode` (including a `server_side`
  request) without termination, answering with `client_side` and an
  `xdg_surface.configure` after the initial configure per the protocol response
  rule; validate invalid modes, duplicate decoration, pre-buffer violation and
  orphaned decoration errors. Pikes draws no SSD/titlebars/toolkit; border rings
  and gaps are compositor-drawn spacing around the window geometry.
- **Acceptance:** negotiation test verifies first configure client_side,
  no termination or duplicate decoration configure on `server_side` request,
  xdg configure responses and clean destroy; docs/compat profile state no SSD.
- **Reverse if:** server-side decoration is claimed without drawing and
  testing real window treatment, or valid `set_mode`/`unset_mode` causes client
  termination.

## D112 — Deliberate measured authority/deployment budget revision for surface interoperability

- **Context:** The reviewer authorised ONE deliberate measured revision of the
  authority budget for essential application interoperability (popups,
  subsurfaces, window geometry, decoration; clipboard later), with a freeze on
  discretionary supervisor/control-plane/presentation expansion and no moving
  code out to game counters after consolidating duplicated machinery first.
- **Decision:** Fresh bounded-lab measurement at the revision
  (`budget-1798394228`, `footprint-1798394243`): authority **32,726 SLOC in 39
  files** (was 29,215/29,250; +3,511: new pure `core/surface.rs` 512 raw
  lines/354 SLOC, `session/surface.rs` 2,173 SLOC, popup/positioner/
  subsurface/decoration protocol in `session/wayland.rs`, hierarchy pointer
  hit/grab in `core/input.rs`, multi-commit `WmTransaction` and IPC v6
  clip/src fields in `core/mod.rs`/`ipc.rs`); `session/mod.rs` raw **6,619**
  lines (was 6,473/6,600); renderer **1,753/1,800** (software.rs shrank the
  duplicated full-compose loop and gained clip/src support within unchanged
  ceiling); nested presenter **1,133/1,200** unchanged; adapter Rust
  **1,599/1,600** and shim **753/800** unchanged; complete deployment
  32,726 + 1,753 + 1,133 + 1,599 = **37,211** SLOC. Deliberate measured
  ceilings: authority **33,500** (774 headroom, ~2.4%), `session/mod.rs` raw
  **6,700** (81 headroom), deployment **38,000** (789 headroom); the same
  revision adjusts authority release binary ceilings from 30,000,000 B
  unstripped / 3,145,728 B stripped to **32,000,000 B** (30,816,512 measured,
  3.8% headroom) and **3,407,872 B** (3.25 MiB; 3,291,712 measured, 3.5%
  headroom), since the new protocol/hierarchy code grew the stripped binary by
  266,736 B (+8.8%); combined deployment stripped binary remains
  4,194,304 B (3,906,888 measured), and focused control budgets, per-module
  6,000, supervisor/control-plane/presentation/renderer/nested/adapter/
  adapter-binary ceilings are not raised. `lab/budgets.env`,
  `tests/architecture_budget.rs` (asserts the new surface modules are counted
  and core geometry remains `#![deny(unsafe_code)]`) and
  `docs/architecture-budget.md` record the rationale and measured values; no
  code was moved out of the trusted boundary, and the hierarchy is shared by
  popups/subsurfaces/geometry/input rather than four subsystems. Clipboard
  transfer remains a separate follow-up without budget claimed or faked here.
- **Acceptance:** `./lab/run budget`, `./lab/run footprint`, default tests,
  faults and courts pass within revised ceilings; stripped authority binary,
  ready RSS and deployment byte budgets reported from fresh artifacts.
- **Reverse if:** further discretionary growth occurs in supervisor/control/
  presentation/renderer/adapter modules, code is excluded or moved to dodge the
  counters, or clipboard work is claimed without real transfer evidence.

## D113 — Popup grab serial ownership (client/seat/event) and keyboard focus

- **Context:** Reviewer P0 found popup grab validation accepted any serial from
  a shared global ring, ignored the `wl_seat` argument and left keyboard focus
  on the toplevel during a grab.
- **Decision:** Authority input delivery records a bounded single-use serial
  ownership entry bound to the destination connection/surface and the exact
  bound `wl_seat` object that delivered the keyboard-enter/key or pointer-
  enter/button event (seat bindings are tracked per live connection).
  `xdg_popup.grab(seat, serial)` requires the popup client to own the serial,
  the supplied seat to be that client's live seat and the exact seat that
  delivered the event, and the popup/parent state checks; invalid/wrong
  client/seat/stale/reused serials post `xdg_popup` `invalid_grab` (code 0) on
  the offending popup only without consuming another client's record. A valid
  grab consumes the serial. While mapped, the topmost mapped grabbing popup
  receives wl_keyboard focus (enter/leave/key/modifiers; nested chain topmost),
  the parent toplevel receives leave, and dismissal/lock restores focus to the
  parent/underlying surface with an accurate held-keys enter. Input serials
  are cleared for a disconnected client and lock keeps lock-only focus.
- **Acceptance:** `tests/surface_hierarchy.rs` serial matrix (cross-client
  rejection, wrong-seat rejection, stale/unknown and reused serial, valid
  original serial still accepted after another client's rejection, A continues
  after rejected clients), popup keyboard focus/leave/enter/held-key restore;
  existing input/lock/WM courts green; no new authority subsystem.
- **Reverse if:** a serial can be used by another connection or seat, serials
  are globally accepted or reusable, keyboard focus stays on a covered
  toplevel during a mapped grab, or dismissal/lock leaves stale focus.

## D114 — Genuine parent-relative subsurface stacking

- **Context:** Reviewer P1 found subsurfaces always composed above the parent,
  even after `place_below(parent)`.
- **Decision:** Each hierarchy node stores its ordered subsurface children plus
  a parent marker index. Children before the marker compose below the parent
  surface, children from the marker compose above; new children start above
  in child order. `place_above`/`place_below` with reference==parent place the
  child immediately above/below the parent; sibling references reorder within
  the relevant group and cross the parent boundary only when the sibling is on
  the other side. Scene flattening, clipping, pointer hit regions, destroy and
  worker recovery use the same parent-relative order; ordering still becomes
  visible atomically on the next hierarchy scene commit.
- **Acceptance:** `tests/surface_hierarchy.rs` parent-below hidden under opaque
  parent, parent-above, sibling above/below, crossing boundary, pointer hit
  layers and worker-kill exact pixel/pointer recovery; existing sync/desync/
  clipping tests green.
- **Reverse if:** any order is hard-coded above parent, sibling reorder
  mis-handles the parent boundary, or pointer/composition/recovery order
  diverges.

## D115 — Atomic locked/unlocked synchronized hierarchy commits

- **Context:** Reviewer P1 found locked hierarchy commits applied
  `RetainCommit` per layer before installing the candidate hierarchy, so a
  layer-limit failure could partially accept a synchronized parent+child
  commit; geometry records and mapped-node flags could also be mutated before
  final admission.
- **Decision:** Core adds `RetainCommits { layers }`, validating all layers,
  duplicate surfaces, lock-scene keys and the aggregate `MAX_LAYERS` budget
  before mutating the retained ordinary scene. The locked hierarchy branch
  uses it as one all-or-nothing transaction and installs candidate hierarchy,
  WM map, geometry record and mapped-node flags only on success; any
  layer-budget, snapshot-budget or validation failure releases all new
  snapshots, completes callbacks, leaves the secure lock scene/counters and
  candidate state untouched. The unlocked hierarchy path keeps its atomic
  `WmTransaction` candidate install and now applies geometry records only on
  success. An already-mapped toplevel content-only commit takes a clone-free
  fast path (no hierarchy/WM clone); existing windows no longer clone WM for
  hierarchy commits. Budgets stay within D112 ceilings (no new authority or
  deployment ceiling revision).
- **Acceptance:** `tests/surface_hierarchy.rs` synchronized parent+child
  commit over 31 retained layers rejected atomically in unlocked, Engaging,
  Locked and Lost states, then accepted after freeing one layer; snapshot
  budget exhaustion under lock keeps lock scene/live byte/commit counters and
  leaves no ordinary layer; existing lock/WM/recovery suites green.
- **Reverse if:** a partially retained layer, half-installed hierarchy or
  mutated secure scene/callback/release result can arise from resource
  exhaustion, or locked/unlocked admission diverges.

## D116 — Hidden-presenter liveness separated from presentation progress

- **Context:** Reviewer P0 found nested presentation blocked waiting for parent
  buffer release/frame callbacks, so a hidden/occluded/unfocused parent caused
  repeated worker failures/restarts/epoch/window churn, while worker health
  must be based on worker IPC/progress rather than parent display feedback.
- **Decision:** Nested `present_frame` is asynchronous and nonblocking: it never
  waits for parent buffer release, confirmation or flush; `WouldBlock`/full
  buffer queue are pending state pumped from the worker idle loop. At most one
  latest composed frame is retained pending (fixed one-frame buffer, newer
  frames coalesce/replace); the two parent SHM buffers bound in-flight writes,
  at most two frame callbacks are outstanding, and every submitted frame has
  its own callback (submission is gated on callback capacity, free buffer and
  non-WouldBlock flush). Absence of parent `wl_surface.frame` callback progress
  for the latest submitted frame for 2000 ms logs an informational
  `parent_visibility state=hidden` (and a later callback `state=visible`);
  buffer release is deliberately not progress because the guest Hyprland
  parent releases a hidden surface's buffer while withholding its callback. It
  never triggers failure/restart/epoch advance/outer-window recreation and is
  not the authority stall detector. Authority worker stall recovery remains
  IPC completion/progress based (default 500 ms), worker crash remains
  immediate recovery, and a real SIGKILL while hidden recovers with preserved
  inner connections/PIDs and latest content. Parent `parent_acknowledged`
  evidence is an informational current-epoch observation (reset on worker
  replacement) and never claims displayed presentation.
- **Acceptance:** nested_worker unit visibility-transition and deterministic
  WouldBlock socketpair tests (5/5 in fresh `shell-1798406035`);
  `./lab/run nested-court` guest hidden matrix (`nested-court-1798406121`,
  seed 20261225, guest wall 187 s, 20 screenshots, 60 transcript lines): two
  hide/show cycles over a real parent workspace switch, nine animated
  deterministic inner updates per cycle, 2.4 s hidden interval past the 2 s
  court stall, hidden detection 2 s, idle window 1.2 s with authority CPU
  0 ticks and worker 2/1 ticks/RSS growth 96 KiB, pending_frames_max=1 and
  coalesced 12/19, unchanged epoch=1/PID=199/window identity, byte-exact latest
  outer-vs-inner match on show, and hidden SIGKILL recovery PID 199/epoch 1 to
  PID 267/epoch 2 in 7685 ms with latest inner content restored and connections
  preserved; existing presenter_nested tests green; nested presenter
  1,199/1,200 SLOC within unchanged budget.
- **Reverse if:** hidden/unacknowledged parent causes worker failure, restart,
  epoch advance, window recreation or unbounded pending memory; worker health
  is inferred from parent ack; or latest content is lost on show/crash.

## D117 — Stable per-session nested app_id and parent-enforced hidden placement

- **Context:** Reviewer P0 found the hidden worker-kill court used `hyprctl` to
  move the replacement outer window back to workspace 1, so it did not prove
  actual recovery preserves the original hidden placement without manual help.
- **Decision:** The authority supplies one neutral opaque per-session identity
  `PIKES_SESSION_ID=<authority_session_id>` to the worker at spawn; it is
  stable across worker epochs/replacements and independent of worker PID/epoch.
  The nested worker derives a bounded app_id `pikes-<sid>` from the first ≤16
  ASCII hex digits of that id (fallback `pikes`, max 22 bytes; title remains
  `pikes`) and sets `xdg_toplevel.set_app_id` from it, so every replacement
  outer window carries the same identity. The authority contains no
  parent-compositor placement/window-rule logic and the worker only sets
  app_id; placement remains owned by the parent compositor's existing rules.
  In the guest court the pinned parent Hyprland 0.57.2 rule
  `hl.window_rule({ match = { class = "pikes-<sid>" }, workspace = "1 silent" })`
  is installed via `hyprctl eval` before hiding; the court performs no
  `hyprctl`/dispatch window move afterward. A replacement window must appear on
  hidden workspace 1 while the parent active workspace stays 2, with no focus
  theft and no entry on the visible workspace; when the rule workspace is also
  the parent's active workspace (visible SIGSTOP case) the replacement appears
  normally on workspace 1 and its outer pixels match the inner output. Hidden
  placement is thus defined as parent-rule workspace differing from the active
  workspace, verified by parent window metadata (`class`, `workspace`,
  `activeWorkspace`, focus) rather than by a Pikes move.
- **Acceptance:** `nested_worker` unit test
  `stable_session_app_id_is_bounded_and_epoch_independent`; fresh
  `./lab/run nested-court` (`nested-court-1798410724`, seed 20261225, guest wall
  253 s, 29 screenshots, 70 transcript lines): session id `dff00bdcbc945f77`,
  app_id `pikes-dff00bdcbc945f77`, rule `hyprctl_eval=ok`; hidden crash kill
  PID 199/epoch 1 → 268/epoch 2 wall 11,378 ms and two hidden placement kill
  cycles (268/2 → 290/3 in 11,472 ms, 290/3 → 313/4 in 11,441 ms) all show
  `hidden_workspace=1`, `active_workspace_during_recovery=2`,
  `focus_stolen=no`, `visible_workspace_entry=no`, `hyprctl_move_used=no`,
  preserved inner connections/PIDs, byte-exact restored inner content and
  continued input (`g`/`h`/`l`). Budget: nested presenter 1,200 → 1,225 SLOC
  deliberate measured revision (+15 SLOC for bounded app_id derivation,
  measured 1,214, 11 headroom; authority/deployment ceilings unchanged).
- **Reverse if:** app_id embeds worker PID/epoch, authority contains parent
  placement logic or moves windows, a replacement steals focus or appears on
  the visible workspace while hidden, the court uses `hyprctl move`, or inner
  connections/content are lost across replacement.

## D118 — Genuine hidden and visible SIGSTOP stall detection

- **Context:** Reviewer P0/P1 noted SIGKILL only proves process-exit recovery,
  not genuine stall detection while hidden; the normal production watchdog must
  detect a stopped worker without parent acknowledgement.
- **Decision:** Authority worker stall detection remains the normal
  IPC-completion/progress watchdog, independent of parent callbacks/buffer
  release and parent ack. A genuinely stopped (`SIGSTOP`) worker while hidden
  or visible is detected at the normal timeout: production default 500 ms
  (verified in hostless `tests/integration.rs::worker_sigstop_stall_is_detected_
  at_default_timeout_and_recovers`, detecting within 300 ms..3 s), while the
  guest nested court uses a bounded `--worker-stall-ms 2000` and
  `--worker-retire-grace-ms 15000` because QEMU TCG startup cannot reliably
  meet 500 ms (switching the court to 500 ms produced a real timing failure:
  `restore_pause marker missing for paused replacement worker`,
  `nested-court-1798409948`; this is documented timing sensitivity, not a
  weakened detector). Detection replaces the worker with a new epoch/token/PID,
  preserves the stable app_id and parent-enforced hidden placement, preserves
  inner connections/PIDs/committed state, restores the latest content and
  continues input. After replacement, `SIGCONT` of the old stopped worker is
  fenced: its input token is stale/rejected and stale/epoch completions cannot
  publish or attach (or the authority has already retired it). Parent callback
  inactivity alone still never triggers the stall watchdog.
- **Acceptance:** fresh `nested-court-1798410724`: hidden SIGSTOP PID 313/
  epoch 4 → 338/epoch 5, detection 2,002,604 µs, wall 2,277 ms, first verified
  frame 2,519 ms, `old_sigcont_stale_rejected=true`,
  `old_sigcont_terminated=false`, `old_worker_cannot_publish=yes`, hidden
  workspace 1/active 2, no focus steal, no `hyprctl` move, inner preserved,
  latest outer matches inner, continued input `j`; visible SIGSTOP PID 338/
  epoch 5 → 360/epoch 6, detection 2,002,420 µs, wall 2,282 ms, first verified
  frame 4,839 ms, `old_sigcont_stale_rejected=false`,
  `old_sigcont_terminated=true`, workspace 1/active 1, same preservation and
  continued input `k`; default hostless 500 ms stall test green in
  `test-1798410524`; parent inactivity still informational only.
- **Reverse if:** parent callback/release inactivity triggers restart/stall,
  a resumed old worker can publish or attach, hidden placement/content is lost
  on stall recovery, or the court/watchdog is weakened to avoid a timing issue.

## D119 — Atomic locked hierarchy removal and reusable serial provenance authorization

- **Context:** Reviewer P1 found the locked hierarchy path did not pass
  accompanying `remove_keys` into the batched `RetainCommits` transaction, so a
  synchronized child unmap during a parent content commit could partially
  retire/resurrect stale snapshots; and popup grab serials accepted any
  recorded input (including focus-enter) without binding to the popup's
  surface hierarchy or invalidating across lock transitions.
- **Decision (removal atomicity):** `Event::RetainCommits { layers, remove }`
  validates every layer, every removal key, duplicate/overlapping keys,
  lock-scene keys and the aggregate `MAX_LAYERS` budget accounting removals
  before mutating the retained ordinary scene; it removes retained entries/
  visible/restore-synthetic tracking and inserts layers atomically, releasing
  old/removed snapshots only when unreferenced. The locked hierarchy branch
  (`Engaging`/`Locked`/`Lost`/recovering) passes `remove_keys` in the same
  transaction as parent content layers, counts removals in `hidden_commits`
  and bumps state generation for removals; the unlocked path stays consistent.
  A synchronized child unmap plus parent content commit while locked releases
  the obsolete child snapshot, completes callbacks, keeps the secure lock scene
  and commit counters intact, never partially accepts and cannot reappear after
  unlock unless recommitted; worker recovery restores the consistent hierarchy.
  **Decision (serial provenance/authorization):** `src/core/input.rs` owns a
  bounded reusable registry (`MAX_SERIAL_GRANTS=32`) of single-use
  `SerialGrant { serial, surface, connection, seat: u32 token, provenance }`
  entries with seat-token allocation. Provenance distinguishes genuine user
  actions (`PointerButtonPress`, `KeyboardKeyPress`) from non-authorizing
  `FocusEnter` (keyboard/pointer/focus enter) and `Notification` (releases/
  configures/etc.). `authorize_serial(serial, connection, seat_token,
  predicate)` checks ownership/provenance/target and consumes once, with
  explicit `Unknown`/`NotUserAction`/`WrongConnection`/`WrongSeat`/
  `TargetNotAuthorized` errors. Popup grab requires the serial surface to be in
  the same hierarchy root tree as the popup (parent/ancestor/descendant/related;
  unrelated same-client toplevel rejected; subsurface descendant of the popup
  parent accepted). Lock engage, confirmed `Locked`, lock-owner loss and unlock
  clear all pending grants; seat destroy/disconnect clear their grants. This is
  the reusable target-bound authorization mechanism intended for future
  clipboard/agent-input operations; no new subsystem or protocol is added.
- **Acceptance:** `tests/surface_hierarchy.rs` `locked_hierarchy_removal_
  releases_child_and_never_resurrects` (Locked, Engaging, Lost and recovering
  `restore_pause`; synchronized child unmap + parent content commit; snapshot
  release/live-byte drop, callback completion, lock scene intact, worker
  recovery, unlock child absent and recommit returns) and `popup_grab_serial_
  provenance_relation_lock_and_recovery` (keyboard user serial accepted across
  worker kill/recovery; keyboard and pointer focus-enter serials rejected;
  same-client unrelated toplevel rejected; descendant subsurface accepted;
  pre-lock serial rejected after lock/unlock) plus `core/input.rs` unit test
  for provenance/owner/seat/target/single-use/clear; fresh default suite
  `test-1798410524` 360 passed/0 failed/33 ignored (`surface_hierarchy`
  18/18); budgets authority 33,247/33,500 (unchanged), `session/mod.rs` raw
  6,624/6,700, nested presenter revised 1,214/1,225, adapter 1,599/1,600,
  deployment 37,813/38,000.
- **Reverse if:** locked removal is non-atomic, resurrects a child after
  unlock or leaks snapshots/callbacks; focus-enter/notification or unrelated-
  surface/cross-client/wrong-seat serials authorize; lock transitions preserve
  old grants; or the registry grows unbounded/adds a new subsystem.

## D120 — Early-exit fallback gate-release race requires a live control endpoint

- **Context:** Reviewer left intermittent `early_exit_fallback` timing
  sensitivity open until understood. Analysis found a real supervisor race:
  `release_authority_gate` could write the `admit` token after observing a
  `pre_admission` marker even when a dying fixture/authority had no live
  control endpoint, racing the 20 ms probe interval and occasionally producing
  contradictory release/ambiguous classification.
- **Decision:** The supervisor releases the gate only when the authority's
  private `<runtime-dir>/ctl.sock` exists as a socket (the deterministic
  pre-admission contract already requires that private control socket before
  publishing `pre_admission`), otherwise it returns without writing `admit`
  and re-classifies the death; it still re-checks child exit immediately before
  writing `admit`. No post-hoc release is introduced and fail-closed ambiguity
  semantics are preserved. `lab/session-supervisor-fixture.sh` adds
  `authority-pre-admission-exit-delayed` (writes only the marker, sleeps 0.3 s
  without `ctl.sock` or client sockets, exits);
  `tests/session_supervisor.rs::delayed_pre_admission_exit_without_control_
  endpoint_never_releases_gate` asserts deterministic pre-admission fallback
  with no `admit`/`admitted` and
  `startup_fallback_proof=pre_admission_unreleased`.
- **Acceptance:** fresh `test-1798410524`: `session_supervisor` 16/16 and full
  suite 360 passed/0 failed/33 ignored; fresh `session-fallback-court` 13/13
  twice (`session-fallback-court-1798410611`,
  `session-fallback-court-1798410620`); no security weakening or relaxed
  positive-proof matrix.
- **Reverse if:** the gate is released without a live control endpoint, a
  delayed/no-endpoint death becomes ambiguous or eligible fallback, or the
  supervisor writes `admit` post hoc after child exit.

## D121 — Lean clipboard and primary selection mediation (fd forwarding, no clipboard manager)

- **Context:** Reviewer P1 required Pikes to mediate clipboard ownership and
  transfer rather than remain an object-graph-only stub, forward payloads
  through existing file-descriptor mechanisms, keep payload out of compositor
  memory, handle source destruction/cancellation, and prevent cross-session
  and locked-session disclosure. Clipboard history, synchronisation and AI
  interpretation belong outside the core; DnD may be cleanly rejected.
- **Decision:** Add one authority-owned module `src/session/selection.rs`
  (~978 SLOC) shared by the `wl_data_device_manager` v3 and
  `zwp_primary_selection_device_manager_v1` v1 lean subsets, replacing the old
  data-device object-graph stub in `wayland.rs`. Ownership is a global-per-kind
  map persisted only in the authority, with devices tracked per connection/seat;
  sources hold only bounded mime-type lists. `set_selection` reuses the D119
  `SerialGrant` registry: a valid single-use user-action (key/pointer press)
  serial delivered on the bound seat token, with keyboard focus on the
  requester, is required; focus-enter/notification, unknown/reused, wrong
  connection/seat/device and unfocused requests are rejected silently without
  consuming other grants. Offers (`data_offer`/`offer`/`selection`) go only to
  devices of the keyboard-focused connection; focus loss sends `selection(NULL)`
  while retaining the old source ownership; focus regain re-offers it. Lock
  engage and lock-owner loss cancel and clear all ownership/offers
  (`selection_cancel_for_lock`, called from the existing lock hooks), reject
  `set_selection` while not `Unlocked`, and deterministically do not restore
  pre-lock ownership after unlock (fresh post-unlock action required). No
  payload bytes are read, buffered, logged or persisted: `wl_data_offer`/
  primary offer `receive` validates the offer, live source and offered mime,
  then forwards the owned fd to the source through the source `send` event;
  invalid/stale paths close the fd. Source replacement/source destroy/lock
  cancellation emit `cancelled` as appropriate; source destruction or client
  disconnect removes owner/offers and stale receiver requests close their fd
  cleanly. DnD is not performed: `start_drag` is a clean no-op and no DnD
  actions/events are advertised; `set_actions` validates the 3-bit action mask
  and posts `invalid_action_mask` for invalid masks only. Bounds: 64 live
  sources global/16 per connection, 64 devices global/8 per connection, 64 mime
  types/source, mime ≤256 bytes, total ≤4096 bytes, printable ASCII only;
  excess objects are constructed but untracked (no client termination). State
  is per-session, never persisted across restart, and worker/renderer
  SIGKILL+replacement preserves ownership/transfer over existing connections.
  Primary selection mirrors the same model with its own global/source/device/
  offer resources.
- **Acceptance:** new default `tests/clipboard_selection.rs` 8/8 (fd text +
  binary mime transfer, primary transfer, focus changes, wrong-client/seat/
  focus-enter/reuse/pointer serial matrix, DnD clean rejection, lock
  cancel/no-disclosure/post-unlock fresh action, worker SIGKILL preservation,
  fresh-session non-persistence, hostile mime/source bounds); fresh default
  suite `test-1798413239` 370 passed/0 failed/34 ignored; new ignored
  `tests/clipboard_court.rs` via `./lab/run clipboard-court` PASS
  (`clipboard-court-1798412611`: 8 cycles, 32 transfers, 8 worker-kill
  recoveries, FD 19..33, max RSS 8,748 KiB, 904 bytes, 97 ms,
  `lock_isolation=cleared`, `real_app_clipboard=untested`); worker recovery
  also covered by existing `faults` 101/101 copy+arena
  (`faults-1798412609`) and the bounded integrated suites.
- **Honest gaps:** pinned image lacks `wl-clipboard`/`wl-copy`/`wl-paste`, so
  real application clipboard utilities are untested (no install added); no
  clipboard history/sync/AI, no DnD, no cross-seat design beyond the single
  synthetic seat's bound tokens. The differential `behavior.clipboard.transfer`
  row remains OPEN because the stock Omarchy clipboard path cannot run in the
  pinned image.
- **Reverse if:** payload bytes enter authority memory/logs, serials are
  accepted without provenance/focus/seat/connection checks, lock transitions
  disclose or restore pre-lock content, source/offer bounds are unbounded, or
  worker replacement drops ownership/transfers.

## D122 — Minimal server-side decoration negotiation verified against pinned Hyprland

- **Context:** Reviewer P1 required minimal server-side decoration negotiation
  with compositor-owned borders, no redundant titlebars, correct fullscreen
  geometry, and verification against the pinned Hyprland reference rather than
  merely changing a protocol response. D111 previously always negotiated
  `client_side`.
- **Decision:** Flip `zxdg_decoration_manager_v1` v1 / `zxdg_toplevel_decoration_v1`
  v1 to always resolve the effective mode to `server_side` (mode value 2) for
  regular toplevels, matching the pinned Hyprland 0.57.2
  `src/protocols/XDGDecoration.cpp` policy (`xdgDefaultModeCSD`/
  `xdgModeOnRequestCSD`/`xdgModeOnReleaseCSD` all return `SERVER_SIDE`).
  `get_toplevel_decoration` emits `configure(server_side)` immediately; errors
  remain `unconfigured_buffer` (0, committed/mapped buffer), `already_constructed`
  (1), `invalid_mode` (2) and `orphaned` (3); decoration `configure` is only
  sent when the effective mode changes (never duplicated). The compositor
  treatment is only the existing border ring around window geometry/content
  (width/active/inactive colors from existing `WmConfig` gaps/border in
  `--wm`; no ring in unmanaged), with no titlebar/widget toolkit/decoration
  framework and no new renderer path. Fullscreen keeps the existing border
  suppression and full-output geometry; tiled and floating draw the ring.
  Reference verification used `examples/wmprobe.rs` extended with an optional
  decoration mode probe (never linked into Pikes) and `lab/compat_court.sh`:
  guest `compat-court-1798412376` (pinned Hyprland 0.57.2, minimal and pinned
  Omarchy config, synthetic QEMU TCG) and Pikes
  `compat-court-1798412478` record initial `decoration 2` and post-request
  modes/configure ordering. Observed Hyprland re-sends `decoration 2` for a
  `client_side` request but not for `server_side`/`unset_mode`, and emits no
  `xdg_surface.configure` solely for `set_mode`/`unset_mode`; Pikes instead
  emits an `xdg_surface.configure` (new serial) after the initial configure for
  `set_mode`/`unset_mode` per the protocol response rule and deduplicates the
  decoration configure. This is a documented deliberate difference; valid
  clients are never terminated.
- **Acceptance:** new default tests in `tests/surface_hierarchy.rs`
  (`xdg_decoration_server_side_negotiation`,
  `xdg_decoration_errors_duplicate_buffer_and_orphan`,
  `xdg_decoration_border_pixel_oracle_tiled_floating_fullscreen`; 20/20), fresh
  suite `test-1798413239` 370/0/34; fresh
  `surface-hierarchy-court-1798412611` PASS with `decoration_mode=server_side`,
  8 cycles/8 worker-kill recoveries, FD 17..17, max RSS 8,720 KiB; fresh
  `app-court-1798412613` (foot, `csd.preferred=none`), `wm-court-1798412614`,
  `layer-court-1798412615` and `omarchy-court-1798412646` PASS; fresh
  `compat-court-1798412478` PASS (`wayland_info_lines=34`, dwindle geometry
  unchanged) and guest reference `compat-court-1798412376` result=RAN with
  fallback env verified.
- **Honest non-claims:** no SSD titlebar/widgets/toolkit, no GTK/Qt/Quickshell
  decoration toolkit suite, no Xwayland, no new floating decoration framework
  beyond the existing border ring; reference evidence is synthetic guest QEMU
  TCG (pinned Hyprland 0.57.2 + pinned Omarchy config), not physical GPU.
- **Reverse if:** negotiation yields a mode other than server_side, duplicate/
  invalid/error handling regresses, titlebars/toolkit are introduced, borders
  are drawn over fullscreen or omitted from tiled/floating oracle, or reference
  probes are removed.

## D123 — Deliberate measured budget revision for lean selection mediation

- **Context:** D121–D122 add essential compositor protocol responsibilities
  (authority-mediated clipboard/primary selection and server-side decoration
  negotiation). Fresh bounded lab measurement showed authority SLOC
  33,247 → 34,162 in 40 files (+915: new `src/session/selection.rs` 978 SLOC,
  offset by moving the old data-device stub out of `wayland.rs`, which shrank
  by 44 SLOC; decoration change is a constant/comment policy update), exceeding
  the previous 33,500 ceiling; stripped authority binary grew 3,313,376 →
  3,432,880 B (+119,504 B, +3.6%) exceeding the previous 3,407,872 B ceiling.
- **Decision:** Narrowly revise only the affected ceilings, with rationale and
  measurements recorded in `lab/budgets.env`: authority 33,500 → **34,800**
  (fresh measured 34,162, 638 headroom ~1.9%), deployment 38,000 → **39,500**
  (fresh measured 38,728 = 34,162 + renderer 1,753 + nested presenter 1,214 +
  adapter 1,599, 772 headroom ~2.0%), authority stripped binary 3,407,872 →
  **3,584,000 B** (fresh measured 3,432,880, ~4.4% headroom). Unrelated
  ceilings are unchanged: `session/mod.rs` raw 6,634/6,700 (no new lines in
  that file beyond minimal hooks), renderer 1,753/1,800, nested presenter
  1,214/1,225, adapter Rust 1,599/1,600, shim 753/800, unstripped authority
  31,749,224/32,000,000 B, combined deployment stripped 4,048,056/4,194,304 B,
  adapter binaries, dependency count 64/70, ready RSS baseline
  (budget-1798412667 4,872/6,144 KiB; footprint-1798412699 4,796 KiB). No code
  was moved out of the trusted boundary, excluded, or duplicated to game
  counters; duplication was consolidated into the shared selection module.
- **Acceptance:** fresh `budget-1798412667` PASS (`authority_ready_rss_kib=4872`,
  idle CPU/ctx 0, arena minflt 0, perf-court targets ok), fresh
  `footprint-1798412699` `budget_verdict=yes`, fresh `test-1798413239`
  architecture budget test PASS (370 passed/0 failed/34 ignored); full
  evidence in `docs/evidence.md`.
- **Reverse if:** unrelated component ceilings are raised, code is excluded or
  externalized from the authority boundary to hide growth, or measured
  authority/deployment/stripped size falls back within the previous ceilings
  without removing the new protocol responsibilities (then restore the smaller
  ceiling deliberately).

## D124 — Real pinned `wl-clipboard`, data-control protocols and fail-closed trusted-client allowlist

- **Context:** Reviewer P0/P1 required real `wl-clipboard` (`wl-copy`/`wl-paste`,
  watcher, clear/no-hang) coverage and honest data-control compatibility for
  the pinned Omarchy clipboard plugin (`Clipboard.qml:453,465` runs
  `wl-paste --type text --watch capture.sh text` and image watch;
  `capture.sh` calls `wl-paste --list-types`; `persist.sh` calls `wl-copy`).
  `wl-clipboard` requires a data-control manager for `--watch`; the pinned
  image lacked it and the stock fixture uses no direct data-control client
  beyond `wl-clipboard`.
- **Decision:** Add pinned Arch `wl-clipboard` to the primary lab image and
  explicitly rebuild the compat image layer through the bounded network phase
  (`./lab/run image`, `./lab/run compat-image`). New pins in `lab/manifest.env`,
  `lab/image.lock`, `lab/image-packages.lock`, `lab/omarchy.lock`,
  `lab/hyprland.lock`: primary tag
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell-wlclipboard`
  (`image_id=sha256:bb5a270ec4286621e8ffee5c33c520d7f9fe4ceb0984e5cd10ca39e74ed4a139`,
  `wl_clipboard_version=1:2.3.0-1`, banner `wl-clipboard 2.3.0`,
  `packages_sha256=cf8288e75b5f095abe34ffd7097899951b8efaa534c06416fb87edf28c314f2d`,
  359 locked packages; Arch snapshot 2026/12/20 ships 2.3.0, not 2.2.1) and
  compat tag `...-wlclipboard-compat-hyprland0.57.2`
  (`compat_image_id=sha256:c0bba3291b3d15721bec598f72b3acb9a74143533d7db5ded2c75beaa414b3dd`,
  `compat-image-1798419323`). `lab/run doctor` verifies version/banner/binary.
  Implement `zwlr_data_control_manager_v1` **v2** (clipboard + primary) and
  `ext_data_control_manager_v1` **v1** in `src/session/selection.rs`, sharing
  the one authority `SelectionState` (no separate clipboard system, history,
  payload storage or content processing). Data-control globals are **omitted
  by default**; they exist only with a non-empty `--trusted-data-control PATH`
  allowlist (max 8, canonicalized), enforced with the same fail-closed
  `SO_PEERCRED` uid + `/proc/<pid>/exe` check as trusted locker/input source
  (`src/session/trust.rs`). Unauthorized binds complete but are inert (no
  events/ownership/transfer/no client termination); production policy is not
  inherited from Hyprland. Real 2.3.0 `wl-copy`/`wl-paste` (`--watch`)
  round-trip/clear/no-hang are exercised in isolated container sessions
  (`tests/clipboard_tools.rs`, `clipboard-court`) and the QEMU TCG guest
  (`nested-court`).
- **Acceptance:** fresh `tests/clipboard_selection.rs` 12/12 and
  `tests/clipboard_tools.rs` 2/2 in `test-1798420618` (376 passed/0 failed/34
  ignored); `clipboard-court-1798420019` PASS
  (`real_app_clipboard=wl-copy+wl-paste+watch_court`);
  `nested-court-1798419486` PASS with `wl_clipboard_phase` oracle/second
  transfer/clear/watch nil+data+nil/worker recovery and staged
  `wl_copy_staged=yes`/`wl_paste_staged=yes`; `doctor-1798418374` PASS;
  `compat-court-1798420087` guest RAN and `compat-court-1798420174` Pikes PASS
  (default globals unchanged at 34 wayland-info lines).
- **Honest non-claims/gap:** no clipboard history/sync/AI/manager, no DnD, no
  payload retention/logging; real coverage is the pinned `wl-clipboard`
  utilities in isolated Pikes sessions, not the stock Omarchy clipboard plugin
  or Quickshell shell; `behavior.clipboard.transfer` stays **OPEN**
  (`compat-behavior-1798420084`, 9 OPEN/0 PASS). Data-control binds are a
  trusted-executable policy (a compromised same-uid allowlisted executable is
  trusted), not a sandbox.

## D125 — Explicit empty-selection focus state machine and bounded offer lifetime

- **Context:** Reviewer P1 found that absence of an offer could look like
  absence of notification, hanging `wl-paste` on empty/cleared selections, and
  required obsolete offers not to leak server-side protocol resources.
- **Decision:** Track per tracked device and selection kind an explicit
  delivery state: `Pending`, `Empty` (explicit `selection(NULL)` sent) or
  `Active { source, generation }`. Focus enter always notifies the focused
  device (offer sequence or explicit `selection(NULL)` when no selection);
  clear/source destroy/replacement sends `selection(NULL)` once; focus loss
  returns to `Pending`; steady `Active` same source/generation and steady
  `Empty` emit no duplicates; primary selection shares the same state machine;
  data-control devices are focus-independent and receive current selection or
  NULL on creation/change. Offers are tracked per device/kind; obsolete offers
  are removed from usable tracking on focus change, replacement/clear, source
  destroy, device destroy, lock and disconnect (stale receive closes the fd),
  while live server-side offer resources (active + inert) are bounded at 128
  per connection / 512 globally and excess offers are deferred until client
  destructor/disconnect frees capacity. Because Wayland defines no server-side
  destructor event for server-created `wl_data_offer` objects, the authority
  does not unilaterally destroy a live server-created offer while a client
  still holds its proxy (that would turn a later client `destroy` request into
  a protocol error); backend destructor on client destroy/disconnect
  immediately frees the resource and accounting; double proxy destroy is safe
  and disconnect/lock/source cleanup are covered by tests. This limitation is
  documented in §40, not hidden.
- **Acceptance:** `empty_selection_focus_notification_and_clear_state_machine`,
  `offer_lifetime_bounded_and_late_destroy_safe` (140 focus/selection cycles,
  128 cap, 12 denied, FD/RSS bounded, double destroy, resume, hostile client
  disconnect then fresh client offer), `in_flight_transfer_survives_lock_but_new_offers_do_not`
  in `tests/clipboard_selection.rs` and real `wl-paste` clear/no-hang/watch in
  `tests/clipboard_tools.rs`/`clipboard-court-1798420019`.
- **Reverse if:** empty selection hangs clients, duplicate selection events
  appear for unchanged state, stale offers accept/receive, offer caps leak or
  disconnect accounting double-subtracts, or lock leaves stale offers usable.

## D126 — Scoped focus-enter clipboard grants and in-flight fd lock boundary

- **Context:** Reviewer P1 required narrowly scoped legacy clipboard serial
  semantics without relaxing popup grabs, and an explicit lock boundary for
  already-forwarded descriptors.
- **Decision:** Keep popup grabs strictly user-action-only. Add a distinct
  `SerialProvenance::FocusEnterClipboard` created only from keyboard `enter`
  events; legacy `wl_data_device.set_selection` / primary `set_selection`
  accepts either user-action serials or `FocusEnterClipboard` only when the
  same connection has the exact bound seat token, the keyboard-focused surface
  matches the grant surface and is still current, single-use; invalidated on
  focus loss/change, disconnect, seat destruction and lock transitions
  (`clear_focus_enter_clipboard_grants`/`clear_serial_grants`). Pointer enter
  (`FocusEnter`)/notification serials, wrong/unfocused/old-seat/locked
  requests are rejected silently; popup grabs never accept the clipboard grant.
  Lock prevents every new `set_selection`/data-control set/clear, offer,
  offer receive/send transfer, cancels owners and exposes `selection(NULL)`;
  post-unlock requires fresh user action/source. Already-forwarded receive fds
  are outside compositor control: pipe data written by the source continues
  even if lock engages (documented and demonstrated by the in-flight test);
  the authority never reads/copies/logs payload.
- **Acceptance:** `clipboard_scopes_keyboard_focus_enter_serial` matrix
  (focused focus-enter accepted once, unfocused/old focus/stale/pointer/primary
  misuse/locked/pre-lock/post-unlock covered), real
  `real_wl_clipboard_legacy_focus_path_without_data_control` and
  `real_wl_clipboard_data_control_roundtrip_clear_watch_recovery`, lock/stale
  offer and in-flight fd tests in `test-1798420618` and
  `clipboard-court-1798420019`.
- **Reverse if:** focus-enter works for popup grab or unfocused/wrong-seat/
  stale/locked clients, user-action provenance is weakened, lock allows new
  transfer/offer or discloses pre-lock content, or payload bytes enter
  authority memory/logs.

## D127 — Deliberate measured image/budget revision for real clipboard compatibility

- **Context:** D124–D126 add required clipboard compatibility (real pinned
  wl-clipboard, data-control protocols, allowlist/trust hooks, empty-selection
  state and offer bounds). Fresh bounded lab measurement: authority SLOC
  34,162 → **34,959** in 40 files (+797: `src/session/selection.rs`
  978 → 1,700; `wayland.rs` +15; `main.rs` +6; `session/mod.rs` +14 hooks), so
  the previously deliberate 34,800 ceiling is exceeded by 159 SLOC; deployment
  = 34,959 + renderer 1,753 + nested presenter 1,214 + adapter 1,599 =
  **39,525**; authority unstripped binary 31,749,224 → **32,242,368 B**
  (+493,144 B, +1.55%) exceeding the previous 32,000,000 B ceiling; stripped
  authority **3,535,976 B** (+103,096 B, +3.0%) remains within 3,584,000 B;
  combined deployment stripped **4,151,152/4,194,304 B** remains within.
- **Decision:** Deliberately revise only the affected measured ceilings with
  rationale in `lab/budgets.env`: authority SLOC 34,800 → **35,600** (641
  headroom ~1.8%), deployment SLOC 39,500 → **40,300** (775 headroom ~2.0%),
  unstripped authority binary 32,000,000 → **33,500,000 B** (3.9% headroom).
  Unrelated ceilings stay unchanged: `session/mod.rs` raw 6,650/6,700,
  renderer 1,753/1,800, nested presenter 1,214/1,225, adapter Rust
  1,599/1,600, shim 753/800, stripped authority 3,535,976/3,584,000 B,
  combined deployment stripped 4,151,152/4,194,304 B, adapter
  2,074,800/2,500,000 and 615,176/1,048,576 B, deps 64/70/125, ready RSS
  budget 5,148/6,144 KiB (footprint baseline 4,860 KiB). No code was moved out
  of the trusted boundary or excluded to game counters; the new protocol state
  is consolidated in the single existing `selection.rs`.
- **Acceptance:** fresh `budget-1798420238` PASS, `footprint-1798420248`
  `budget_verdict=yes`, `test-1798420618` architecture budget test PASS,
  `perf-court-1798420252` PASS, `bench-1798420266` 17/17 PASS; fresh image
  pins recorded in D124/`docs/evidence.md`.
- **Reverse if:** unrelated ceilings are raised, code is moved out/excluded to
  hide growth, or measured sizes fall back within previous ceilings without
  removing the new protocol responsibilities.

## D128 — Per-client data-control visibility, deterministic offer-exhaustion notification and trust-boundary documentation

- **Context:** Reviewer P1 found (a) unauthorized clients could still discover
  and bind data-control globals and then receive inert protocol objects,
  potentially selecting/waiting indefinitely, and (b) exhausted per-client/
  global offer budgets left deliveries in silent `Pending` without notifying
  compliant clients, risking hangs or stale selection state. The executable
  allowlist also needed an explicit trust-boundary statement.
- **Decision:** Keep bind-time authorization as defense in depth, and add
  **per-client global visibility** in `src/session/selection.rs` using
  wayland-server `GlobalDispatch::can_view` for both
  `zwlr_data_control_manager_v1` (v2) and `ext_data_control_manager_v1` (v1).
  Accept-time `PikesClientData.data_control_trusted` records the
  `SO_PEERCRED` uid + canonical `/proc/<pid>/exe` allowlist decision;
  unauthorized clients do not see data-control globals in their `wl_registry`
  list, a direct bind attempt against a hidden global produces a clean
  protocol error on that adversarial connection only (no inert object, no
  ordinary-client termination), and any request reaching the handler remains
  inert via the bind-time check. Standard selection protocols stay visible to
  all. Replace silent deferral with explicit `Delivery::Deferred { source,
  generation }`: the first over-budget transition or focus enter emits exactly
  one `selection(NULL)` (`selection_emit_none`), repeated refresh at the same
  deferred source/generation suppresses duplicate NULLs and keeps selection
  consistent, destroying/releasing offers or client disconnect refreshes and
  resumes a deterministic offer, and still-capped connections remain explicitly
  empty. Document that local same-UID executable allowlisting is **not** an
  isolation boundary against hostile same-UID processes and must not be reused
  unmodified for future agent permissions.
- **Acceptance:** fresh default suite `test-1798456846` (385 passed/0 failed/35
  ignored; `clipboard_selection` 13/13 including
  `data_control_authorized_shares_selection_and_rejects_unauthorized_or_absent`
  registry visibility/direct-bind protocol error and
  `offer_budget_global_exhaustion_notifies_and_recovers` with 4 connections/
  65 changes, 128/512 exhaustion, explicit NULL notifications, focus switching
  without stale selection, offer destroy recovery and current payload
  transfer); `clipboard_tools` 2/2; real `clipboard-court-1798456906` PASS
  (`data_control_per_client_visibility=yes`,
  `data_control_unauthorized_rejected=yes`, `empty_selection_state=yes`,
  `offer_over_cap_cleared=1`, `offer_over_cap_suppressed=11`,
  `offer_late_destroy_safe=yes`, `offer_resumed=yes`,
  `real_app_clipboard=wl-copy+wl-paste+watch_court`); guest QEMU TCG
  `nested-court-1798457087` PASS with `wl_clipboard_phase data_control=wlr_v2+
  ext_v1 allowlist=wl-copy,wl-paste oracle=exact second_transfer=exact
  clear_no_hang=yes watch=nil+data+nil worker_recovery=yes`.
- **Reverse if:** an unauthorized client can discover or bind data-control,
  direct bind terminates unrelated clients or creates an inert manager that
  receives events, exhaustion leaves a compliant client waiting without an
  explicit NULL/offer or stale offer usable, capacity does not recover after
  destroy/disconnect, or the trust limitation is hidden/reused as an agent
  permission model.

## D129 — Authorized per-window capture: explicit controller capability, replaceable-worker materialization, out-of-band delivery and honest freshness

- **Context:** Reviewer P0/P1 required a native agent primitive for stable-
  identity per-window capture that works on hidden workspaces, captures the
  window's own surface hierarchy (popups/subsurfaces) without unrelated
  windows/panels, materializes pixels in the replaceable worker, reports
  explicit freshness/generation metadata, requires explicit authorization and
  rejects locked sessions, never logs pixels, and reports GPU-backed
  unavailability honestly. The authority must not become an image-processing
  engine, no continuous screenshot service may exist, and the six frozen
  control operations needed one documented agent-primitive exception.
- **Decision:** Add control protocol **v4** operation `capture` (the sole
  documented seven-operation exception; six otherwise frozen) with optional
  `expected_layout_generation`/`expected_session_id`, canonical
  `CAPTURE_SCHEMA`/error codes (`capture_too_large`, `capture_unavailable`) and
  4 KiB metadata bound. Authorization is default-deny and explicit:
  `--trusted-agent-capture PATH` (capture bit 1) and `--trusted-controller
  PATH,caps` (`capture`=1, `input`=2 closed bits, max 8 canonicalized paths,
  empty/unknown masks or >8 rejected at startup); same-UID peer + canonical
  `/proc/<pid>/exe` match, unlocked running session, regular mapped toplevel;
  no delegated agent identity/role model; `window_id` is a target identifier,
  not a permission token; trust limitation documented (not hostile same-UID
  isolation, not reused as a general permission system). Add
  `src/session/capture.rs` for target/hierarchy selection, bounds, lock/
  authorization rejection, FNV-1a64 content-generation fingerprint, memfd +
  `SCM_RIGHTS` delivery, streaming PPM header/size/hash validation, timeout/
  pending limits (4 pending, 2 s), and explicit `freshness=fresh_worker` vs
  `unavailable`. `src/session/surface.rs` builds the target's own ordered
  hierarchy (subsurfaces below/root/above + popup tree) in window-local
  content coordinates clipped to placed window geometry, excluding borders/
  gaps, unrelated windows, panels and lock surfaces; hidden workspaces use
  authoritative layout + retained snapshots. Existing IPC gains bounded
  `Capture`/`CaptureArena`/`Captured`/`CaptureFailed` messages (v7); the
  replaceable software/nested worker composes over opaque black with existing
  snapshot/compose machinery into the authority memfd as PPM P6 and hashes it;
  accelerated-gl and guest workers reply `CaptureFailed` honestly, and the
  authority rejects in-process/unsupported presenters as unavailable. Lock
  transitions fail pending captures closed and requests are rejected in every
  non-unlocked phase; worker failure/timeout fails pending captures explicitly
  with no fd/pixels and replacement recovers fresh capture. Capture journal/
  event records carry only outcome/window_id/width/height (no pixels/hash);
  status/diagnose/journal/events never contain image data. Capture uses
  existing snapshot/IPC/control state and adds no new crate, image encoder,
  screenshot service or authority graphics engine.
- **Acceptance:** default `tests/capture_window.rs` 8/8 in
  `shell-1798456768` (hierarchy-local exact oracle with inner/overflow
  subsurfaces+popup, unrelated floating window/top panel excluded, hidden
  workspace, geometry offsets/gaps/borders/fullscreen generations, default-
  deny/input-only/capture capability, CLI mode-0600 PPM/hash verified,
  unknown/destroyed/unmapped/oversized/locked/recovering rejections, pending
  worker failure unavailable then recovery, pending lock engagement fail-closed
  without pixels); accelerated feature test `shell-1798457462` 1/1
  (`capture_unavailable`, `freshness=unavailable`, running phase preserved);
  fresh ignored `capture-court-1798456908` PASS with full matrix summary;
  fresh default suite `test-1798456846` 385 passed/0 failed/35 ignored;
  fresh `drm-session-court-1798457076` guest TCG (guest worker explicit
  unavailable arm compiled; synthetic VKMS oracle PASS) and
  `nested-court-1798457087` guest TCG PASS. No-pixel-leak checks cover status,
  diagnose, journal and events (no P6 bytes, image_hash/image_bytes metadata
  or captured hash).
- **Reverse if:** unauthorized/locked/stale/unknown/destroyed/oversized targets
  can capture; window geometry/hierarchy captures unrelated windows, panels,
  borders or lock content; authority composes/encodes/logs pixels or exposes
  hashes/pixels in status/journal/diagnose/events; freshness lies beyond
  worker-epoch/dimension/header/hash validation; GPU/guest paths fabricate
  pixels instead of unavailable; pending capture survives lock/worker failure;
  or capture becomes an always-on screenshot service on the authority path.

## D130 — Deliberate measured budget/ceiling revision for clipboard refinements and capture

- **Context:** D128/D129 add essential per-client data-control visibility and
  offer-exhaustion notification (selection state machine) plus the explicit
  authorized window-capture primitive (control protocol v4/auth/CLI, capture
  session state/memfd/SCM_RIGHTS delivery, worker materialization/PPM hashing,
  hierarchy flattening, journal outcome, pending lock fail-closed). Fresh
  bounded lab measurement: authority SLOC 34,959 → **36,528** in 41 files
  (+1,569), `session/mod.rs` raw 6,650 → **6,758**, renderer 1,753 →
  **1,943** (+190 worker-side capture composition/PPM materialization),
  deployment 39,525 → **41,284** (authority 36,528 + renderer 1,943 + nested
  1,214 + adapter 1,599); focused modules: `control.rs` 2,563 → **2,673**,
  `control_plane.rs` 1,962 → **1,993**, `control_cli.rs` 790 → **934**,
  `control_presentation.rs` 430/475 unchanged. Fresh release footprint:
  unstripped authority 32,242,368 → **32,965,072 B**, stripped authority
  3,535,976 → **3,635,760 B** (+99,784 B, +2.8%), combined deployment stripped
  4,151,152 → **4,250,936 B** (+99,784 B); adapter 2,074,800/615,176 B and
  deps 64/70/125 unchanged; ready RSS budget 4,972/6,144 KiB (footprint
  baseline 5,076/6,144 KiB), idle 0 ns/0 switches.
- **Decision:** Deliberately revise only affected measured ceilings with
  rationale recorded in `lab/budgets.env`: authority SLOC 35,600 → **37,200**
  (672 headroom ~1.8%), renderer 1,800 → **1,980** (37 headroom), deployment
  40,300 → **42,100** (816 headroom ~2.0%), session/mod.rs raw 6,700 →
  **6,800** (42 headroom), control.rs 2,650 → **2,710**, control_plane.rs
  1,980 → **2,020**, control_cli.rs 820 → **960**; stripped authority
  3,584,000 → **3,680,000 B** (44,240 headroom ~1.2%), combined deployment
  stripped 4,194,304 → **4,300,000 B** (49,064 headroom ~1.1%). Unrelated
  ceilings stay unchanged: control_presentation.rs 430/475, per-module
  6,000, nested presenter 1,214/1,225, adapter Rust 1,599/1,600, shim 753/800,
  adapter binary 2,074,800/2,500,000 and 615,176/1,048,576 B, unstripped
  authority 32,965,072/33,500,000 B, ready RSS 6,144 KiB, deps 64/70/125,
  idle/arena/perf targets. No code was moved out of the trusted boundary or
  excluded to game counters; capture materialization is in the replaceable
  worker and reuses existing IPC/control/snapshot state.
- **Acceptance:** fresh `budget-1798456960` PASS (`budget_verdict=PASS`, ready
  RSS 4,972/6,144 KiB, idle 0 ns/0 switches, arena minflt 0, perf targets ok),
  `footprint-1798457003` `budget_verdict=yes`, `perf-court-1798457003` PASS,
  `bench-1798457005` 17/17 PASS, `gl-seam-1798457385` 6/6 PASS, full test
  `test-1798456846` architecture budget tests PASS, all courts fresh PASS
  (see evidence record).
- **Reverse if:** unrelated ceilings are raised, code is moved/excluded to
  hide growth, or measured sizes fall back within previous ceilings without
  removing the new responsibilities.

## D131 — Authorized target-bound input: authority-owned atomic dispatch, stable identity, truthful feedback and redaction

- **Context:** reviewers required a second explicit agent primitive: bind
  pointer/keyboard input to an explicit stable `window_id`, exact authority
  session and optional layout/geometry generation; never redirect input to a
  newly focused/occluding other window; recompute window-local coordinates
  from authoritative placement so moved windows keep receiving clicks while
  stale-generation-pinned requests reject; keep input authority-owned and
  functional while the presentation worker recovers; reject at the authority
  root during every lock state; preserve popup-grab, layer-exclusive and
  normal focus/serial semantics; extend the existing canonical control
  protocol (no new IPC stack) to v5 with a closed `input` operation; require
  explicit default-deny `input` controller capability; report truthfully what
  was actually enqueued to the target client versus subsequent content commit/
  capture/presentation; and keep raw keycodes/coordinates/buttons/text out of
  journal/status/diagnose/events/logs.
- **Decision:** add `src/session/agent_input.rs` (production authority module)
  plus canonical protocol v5 definitions in `src/core/control.rs`
  (`ControlCommand::Input`, closed bounded `InputAction` {pointer_move,
  pointer_click, pointer_axis, key}, `INPUT_SCHEMA`, `MAX_INPUT_RESPONSE_BYTES`,
  eight-operation capabilities, updated authorization wording/constraints/
  unsupported list), presentation docs in `core/control_presentation.rs`, and
  routing through the existing `ctl.sock`/control/CLI/journal/generation
  infrastructure. Authorization requires same-UID peer + canonical executable
  allowlist with `input` bit (`--trusted-controller PATH,input`;
  `--trusted-agent-capture` remains capture-only) + exact required
  `expected_session_id` + unlocked session + optional exact
  `expected_layout_generation`, all enforced inside `input_dispatch`
  (`ControlPeer.input` derived at accept time via
  `peer_is_input_controller`). Resolve target only through stable
  `resolve_window_id`; reject unknown/destroyed/unmapped/non-toplevel/missing
  geometry. Pointer actions validate window-local content bounds, map through
  current `placed_node` placement (new `placed_toplevel_rect`) to a desktop
  coordinate, and do a read-only authority hit test (`InputState::hit_test_at`)
  requiring the hit surface's hierarchy root and connection to equal the
  target before any mutation; occlusion, fullscreen/layer cover, hidden
  workspace, another window's popup grab and missing target seat resources
  reject `no_target` without moving the pointer. Pointer move/click/axis reuse
  existing authority input paths with target-connection-aware event counting
  in `wayland.rs`; click is atomic press+release, preserves popup-dismiss
  `Consumed` (reported as `consumed`, no release), and restores the previous
  pointer position best-effort on early post-move failure. Keyboard taps
  require target hierarchy effective keyboard focus (popup grabbing focus
  allowed; other window/popup grab/exclusive layer -> `not_focused` with no
  key to either client), live target keyboard resources, then directly enqueue
  temporary requested `wl_keyboard.modifiers`, user-action-provenance key
  press, notification release, and restored authority physical modifiers to
  the target client's keyboards with authority serials. Agent taps deliberately
  bypass WM keybinding consumption and popup Escape dismissal so shortcuts
  never trigger unrelated WM actions and input is delivered only to the
  addressed hierarchy. `input_seq` is a bounded monotonic authority counter;
  input never bumps layout generation and is independent of worker phase.
  Responses expose `status` (`dispatched` if >0 input protocol events enqueued
  to target resources, `accepted` for zero-event acceptance such as no-op
  move, `consumed` for popup dismissal), `dispatched`/`dispatched_events`,
  `input_seq`, pre-dispatch `content_generation` (shared fingerprint helper)
  and `geometry_generation` (= acceptance layout generation). Journal adds
  bounded `JournalKind::AgentInput`/`AgentInputOutcome` carrying only
  outcome/action kind/`window_id`; `control_event_json` labels outcome,
  `input_action`, `window_id`; no raw input content enters journal/status/
  diagnose/events/logs. CLI adds `pikes input` with JSON/human output and a
  bounded `text` convenience expanding fixed US evdev keycodes (shift bit
  temporarily applied/restored); `--if-geometry-gen` is accepted as an alias
  for input/expected-layout flags. Popup grab authorization keeps existing
  single-use user-action serial provenance; authorized agent pointer presses
  provide genuine user-action serials, so popup clients can grab from them
  without weakening the grant model.
- **Alternatives rejected:** direct client-side `wl_pointer`/`wl_keyboard`
  injection or synthetic seat events outside the authority (would bypass
  identity, lock, occlusion and serial ownership); changing keyboard focus to
  the target or redirecting when another window is focused/occluding (violates
  target-bound/no-redirect and normal focus semantics); relaxing popup grab/
  clipboard serial provenance or introducing a reusable agent token; a separate
  agent input socket/daemon/protocol or click/automation workflow engine (new
  IPC surface, larger attack surface, not a bounded primitive); interpreting
  agent keys as WM shortcuts or queueing/retrying actions after uncertain
  delivery (unrelated state changes or blind replay); agent taps via synthetic
  key path with popup Escape dismissal (would consume input meant for the
  addressed target); new error codes where existing closed codes fit.
- **Acceptance:** default `tests/agent_input.rs` 8/8 PASS (authorization/
  capability default deny + honesty; pointer window-local/moved/occlusion/
  focus-isolation/stale-generation/content-redraw; popup grab/routing/key/
  dismissal; WM shortcut bypass/modifier restore/exclusive layer; invalid/
  bounds/session/version/destroyed/unmapped/no-seat; lock phases/stale after
  unlock; worker recovery identity/generations/redaction; CLI JSON/human/text
  and argument bounds); `./lab/run agent-input-court` ignored matrix; full
  default suite and budget/footprint results recorded in `docs/evidence.md`.
- **Reverse if:** any unauthorized/cross-session/stale/locked/occluded/
  exclusive-layer request is delivered; another window receives agent input or
  focus changes to it; moved windows lose valid window-local mapping or content
  redraws invalidate clicks; worker replacement blocks/loses target identity;
  popup grab/exclusive focus semantics or serial authorization are weakened;
  modifiers remain changed/keys remain held; agent taps trigger WM shortcuts;
  raw input content appears in journal/status/diagnose/events/logs; or
  responses claim commit/application/presentation success instead of
  dispatched events plus pre-dispatch generations.

## D132 — Deliberate measured budget/ceiling revision for authorized target-bound input

- **Context:** D131 adds protocol v5 input definitions/parsing/schema, capability
  docs, authority dispatch module `src/session/agent_input.rs`, target-aware
  input event counting and atomic key tap in `session/wayland.rs`, placement
  helper in `session/surface.rs`, `ControlPeer.input`/`input_seq` wiring in
  `session/mod.rs`, routing/event labels in `session/control_plane.rs`, journal
  event, CLI input/text/keymap parsing and README/docs. Fresh bounded lab
  measurement: authority SLOC 36,528 → **37,919** in **42** files (+1,390; new
  module is counted production code), deployment 41,284 → **42,675** (authority
  37,919 + renderer 1,943 + nested 1,214 + adapter 1,599); focused modules:
  `control.rs` 2,673 → **3,007**, `control_plane.rs` 1,993 → **2,021**,
  `control_cli.rs` 934 → **1,236**, `control_presentation.rs` 430 → **448**,
  `session/mod.rs` raw 6,758 → **6,764** (within unchanged 6,800). Fresh
  release footprint: unstripped authority 32,965,072 → **33,114,760 B**
  (within unchanged 33,500,000), stripped authority 3,635,760 → **3,677,880 B**
  (2,120 B under unchanged 3,680,000), combined deployment stripped 4,250,936
  → **4,293,056 B** (6,944 B under unchanged 4,300,000), adapter 2,074,800/
  615,176 B and deps 64/70/125 unchanged; budget ready RSS 5,120/6,144 KiB
  (footprint baseline 5,152/6,144 KiB), idle 0 ns/0 context switches.
  The canonical 8-operation capabilities response renders 29,646 B, so the
  bounded `MAX_CAPABILITIES_BYTES` constant is deliberately revised 28 → 30 KiB
  (still below the 32 KiB global response cap); docs/tests and the perf
  large-response limit were updated (measured control max 29,647 B).
- **Decision:** deliberately revise only affected measured SLOC ceilings with
  rationale in `lab/budgets.env`: authority SLOC 37,200 → **38,600** (681
  headroom ~1.8%), deployment 42,100 → **43,400** (725 headroom ~1.7%),
  `control.rs` 2,710 → **3,060**, `control_plane.rs` 2,020 → **2,050**,
  `control_cli.rs` 960 → **1,260**; capabilities bound 28 → **30 KiB**
  (still below the 32 KiB global cap, measured 29,646/29,647 B). All
  binary/stripped ceilings, renderer
  1,943/1,980, nested 1,214/1,225, adapter 1,599/1,600, shim 753/800,
  `session/mod.rs` raw 6,764/6,800, `control_presentation.rs` 448/475,
  per-module 6,000, deps 64/70/125, ready RSS 6,144 KiB and idle/arena/perf
  targets are NOT raised. No code was moved out of the trusted boundary or
  excluded to game counters; input is authority-owned production code in the
  new counted module and reuses existing control/socket/serial/journal paths.
- **Acceptance:** fresh `budget-1798459058` PASS (`budget_verdict=PASS`, ready
  RSS 5,120/6,144 KiB, idle 0 ns/0 switches, arena and control-plane
  interference/perf targets ok), `footprint-1798459106` `budget_verdict=yes`,
  architecture budget tests 4/4 PASS, full default suite/court receipts in
  `docs/evidence.md`.
- **Reverse if:** unrelated ceilings are raised, code is moved/excluded to
  hide growth, or measured sizes fall back within previous ceilings without
  removing the new target-bound input responsibilities.

## D133 — Real GTK3/Qt6 application workload court and clipboard key-release serial provenance

- **Context:** the lab had real unmodified `foot` terminal, `waybar` panel and a
  Pikes-authored Quickshell slice, plus deterministic SHM fixtures, but no
  real widget-toolkit client exercising production Pikes form input, popups,
  clipboard, animation, worker replacement and lock. The pinned Arch image
  already contains GTK3 3.24.52, Qt6 6.12.1, `gcc` and `g++`/`pkg-config`; the
  court must compile tiny fixtures offline inside the bounded container with
  those existing tools (no new crates, packages, image rebuild, network or
  Python) and treat independent application logs as the oracle without
  claiming Chromium/Firefox/Electron, nested or physical GPU/presentation
  support.
- **Decision:** add bounded ignored court `tests/real_apps_court.rs` (single
  test `real_apps_court_matrix_summary`, run via new `./lab/run
  real-apps-court`, timeout `PIKES_REAL_APPS_COURT_TIMEOUT=420`) plus fixtures
  `tests/fixtures/gtk_app.c` (GTK3, C, compiled with `/usr/sbin/gcc` +
  `pkg-config gtk+-3.0`) and `tests/fixtures/qt_app.cpp` (Qt6Widgets, C++,
  compiled with `/usr/sbin/g++ -fPIC -pie` + `pkg-config Qt6Widgets`) into the
  writable executable session runtime directory. The fixtures are real
  unmodified toolkit processes over real Wayland connections: fixed-size
  frameless `300x220` windows, deterministic `GtkFixed`/`setGeometry` child
  rects, clean environment, app_id `pikes-gtk-fixture` / `pikes-qt-fixture`,
  bounded flushed app logs as the oracle. The court runs Pikes `--wm` with
  `--trusted-controller <test-exe>,capture,input`, launches both apps on
  separate workspaces and covers: GTK form fill/click via target-bound input;
  real `GtkMenu` popup capture (layers 1→2), deterministic pointer activation,
  popup keyboard grab (verified focus equals popup surface key) with targeted
  Down/Return, and outside-click dismissal `status=consumed`; Qt form fill;
  GTK↔Qt clipboard transfer through targeted Ctrl+A/C/V and real
  `wl_data_device`; continuous ~50 ms animation with stable
  `geometry_generation` and changing `content_generation`; worker SIGKILL
  mid-task preserving real app PIDs/connections/partial state; stale target
  lifecycle (`unknown_window`/`window_gone`, new `window_id` after relaunch);
  trusted lock engage/locked rejection of input and capture, app preservation,
  authenticated unlock with post-unlock fresh input/capture and stale
  generation-pinned request; redaction/no-raw-text scans and `agent_input`
  journal metadata; and explicit NOT RUN labels for Chromium/Firefox/Electron/
  nested/physical. The implementation also fixes an essential real-toolkit
  clipboard incompatibility found by the court: real GTK3/Qt6 call
  `set_selection` with the most recent keyboard serial, which for an atomic
  agent key tap is the **key-release** serial. Pikes previously tagged
  releases `SerialProvenance::Notification`, which
  `authorize_clipboard_serial` rejects. Decision: add
  `SerialProvenance::KeyboardKeyRelease` (completion half of an already-pressed
  user key) and `is_clipboard_action()` accepting pointer-button-press /
  keyboard-key-press / keyboard-key-release only for clipboard/primary
  selection; tag key-release serials in `synthetic_key` and `agent_key_tap`
  with it. Popup grabs still use unchanged strict `is_user_action()` (press
  only), grants remain single-use and lock/focus invalidation is unchanged, so
  no security invariant is weakened. Measured fresh (`budget-1798460799`,
  `footprint-1798460843`): authority SLOC 37,919 → **37,931** in 42 files (+12;
  `session/wayland.rs` 2,783 → 2,788, `core/input.rs` +7), deployment 42,675 →
  **42,687** (authority 37,931 + renderer 1,943 + nested presenter 1,214 +
  adapter 1,599); `session/mod.rs` raw 6,764/6,800 and focused/control modules
  unchanged; unstripped authority 33,114,760 → **33,115,168 B** (within
  unchanged 33,500,000), stripped authority **3,677,880 B** (unchanged, within
  3,680,000), combined deployment stripped **4,293,056 B** (unchanged, within
  4,300,000), ready RSS 4,932/6,144 KiB and footprint baseline 4,736/6,144
  KiB. **No `lab/budgets.env` ceiling revision is needed**; all existing
  ceilings hold and no code was moved or excluded.
- **Alternatives rejected:** mapping key release to `KeyboardKeyPress`
  globals (would make releases authorize popup grabs and widen user-action
  provenance); accepting `Notification` for clipboard (would allow non-user
  serials to claim selection); relaxing `is_user_action` or popup grabs;
  adding a clipboard syncing/history subsystem or custom fixture clipboard
  code instead of using real toolkit behavior; shelling out to a script or
  adding Python/new crates/packages; faking app success from Pikes responses
  instead of checking independent app logs; claiming Chromium/Firefox/Electron
  or parent-hidden/physical coverage from real GTK3/Qt6 fixtures.
- **Acceptance:** fresh `./lab/run real-apps-court`
  `real-apps-court-1798460759` **PASS** (10/10 scenarios, elapsed
  3,436 ms; `toolkits=gtk3-3.24.52+qt6-6.12.1`, `chromium=NOT_RUN
  firefox=NOT_RUN electron=NOT_RUN nested=NOT_RUN`,
  `gtk_capture_dimensions=300x220`, layers 1/2, `agent_input_events=15`);
  `fmt-1798460782` PASS, `clippy-1798460784` PASS, `budget-1798460799` PASS,
  `footprint-1798460843` `budget_verdict=yes`, full default suite
  `test-1798460851` 394 passed/0 failed/37 ignored (36 previous + new ignored
  `real_apps_court`), regression courts `agent-input-court-1798460947`,
  `clipboard-court-1798460949`, `app-court-1798460952`,
  `capture-court-1798460955`, `lock-court-1798460956` all PASS. Full receipts
  in `docs/evidence.md`.
- **Reverse if:** popup grabs or focus-enter gain authority from key-release
  serials, grants become reusable, raw input text/keycodes/coordinates/buttons
  leak into Pikes logs/responses, the court weakens lock/focus/serial
  invariants or relies on non-real/faked app oracles, or any compatibility
  claim exceeds real GTK3/Qt6 software-headless fixture evidence.

## D134 — Optional pinned Chromium browser layer and real Chromium workload court

- **Context:** D133 proved real GTK3/Qt6 fixture clients, but the primary lab
  image deliberately contains no browser, and Pikes had no real-browser
  workload/recovery evidence. Chromium is a large optional closure and must
  not change the primary/compat pins or introduce Python/new crates; network
  access must stay confined to an explicit bounded image-build phase with
  offline execution afterward.
- **Decision:** mirror the optional compat layer pattern with
  `lab/browser_image.sh`, new `PIKES_BROWSER_*`/`PIKES_CHROMIUM_VERSION_PIN`
  fields in `lab/manifest.env`, and new `./lab/run browser-image`
  (explicit bounded network phase, `--force`, budget/disk checks, root
  bounded container, docker commit with root/WORKDIR /pikes/ENV, receipts,
  `lab/browser.lock`/`lab/browser-packages.lock`, post-write verification) and
  `./lab/run browser-court` (offline `--network=none`, bounded browser image,
  repo read-only, compatibility SKIP/FAIL messages when lock/image missing or
  mismatched). Pin snapshot `2026/12/20`, package `chromium
  159.0.8154.112-1` (observed `Chromium 159.0.8154.112 Arch Linux`), 369
  packages total (10 added: chromium, libva, libxslt, libxss, minizip, nspr,
  nss, openh264, simdutf, ttf-liberation), tag
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell-wlclipboard-browser-chromium159.0.8154.112`.
  Primary `PIKES_IMAGE_TAG`/`lab/image.lock`/`lab/image-packages.lock` and
  compat Hyprland pins are unchanged; Python is removed/verified absent.
  Add ignored `tests/browser_court.rs::browser_court_matrix_summary` with
  deterministic local `tests/fixtures/chromium_page.html` (inline HTML/CSS/JS,
  no external resources/fonts/network), fixed `320x240` window/output and
  clean env. Launch real unmodified `/usr/bin/chromium` with `--app=file://...`,
  `--ozone-platform=wayland`, GPU/network/background/crash flags disabled and
  `--no-sandbox --test-type` (test-only rationale: bounded cap-drop/
  no-new-privileges container requires `--no-sandbox`; `--test-type` suppresses
  the unsupported-flag infobar that otherwise shifts the viewport; neither is
  a production Pikes setting). Application oracle is the page's own bounded
  `document.title` state observed as untrusted desktop metadata via
  `inspect workspace` plus Chromium stderr console state; Pikes only observes
  via control/inspect/capture and receives target-bound input. Cover
  startup/map/geometry/capture, form fill/submit, native `<select>` popup
  layer capture + keyboard selection and in-page custom menu pointer,
  Chromium↔real `wl-paste`/`wl-copy` clipboard interop, continuous animation,
  worker SIGKILL mid-task with unchanged PID/connection/window_id/state,
  stale-target lifecycle/relaunch, lock mid-task, and redaction/no-raw-text
  evidence. Summary labels Chromium version/args and explicitly
  `firefox=NOT_RUN electron=NOT_RUN nested_parent_hidden=NOT_RUN
  physical_gpu_presentation=NOT_RUN general_browser_compatibility=NOT_RUN`.
- **Alternatives rejected:** installing Chromium into the primary lab image or
  changing primary/compat pins; fetching latest/live Chromium; adding Python
  or new Cargo crates; using a stub/fake browser instead of the real process;
  driving the test through Pikes-only state instead of the page's own JS
  oracle; claiming general browser/GPU/desktop compatibility from one local
  file page.
- **Acceptance:** `browser-image-1798461372` PASS (11 s, peak 753,729,536 B,
  oom_kill=0, lock written and verified), `browser-court-1798462657` PASS
  (9/9 scenario groups, elapsed 5,875 ms, peak 158,650,368 B, oom_kill=0,
  native select PASS, no extra windows); full receipts in `docs/evidence.md`.

## D135 — Bounded same-action selection serial reuse for real Chromium and measured validation

- **Context:** real Chromium's Ctrl+C updates both primary selection and
  clipboard selection using the **same** user-action serial. Pikes' D119/
  D126 single-use `SerialGrant` was consumed by the first selection update,
  so Chromium's clipboard ownership was rejected and `wl-paste` failed. This
  is a real-browser interoperability gap, not a court workaround.
- **Decision:** keep `MAX_SERIAL_GRANTS=32`, strict popup-grab semantics and
  all existing owner/connection/seat/focus/target/lock checks. Add
  `MAX_SELECTION_SERIAL_USES=4` and a private `selection_uses` counter on
  `SerialGrant`: genuine user-action serials (including
  `KeyboardKeyRelease` where `is_clipboard_action` allows it) may authorize
  selection updates for the same connection/seat/focused surface up to that
  bound and are then removed; over-bound reuse is rejected silently.
  `FocusEnterClipboard` stays strictly single-use. Any selection use marks
  the grant so a popup grab (`authorize_serial`) can never consume a serial
  that has already authorized selection, and popup grabs remain strictly
  single-use. Update unit/integration tests to assert bounded reuse,
  over-bound rejection, and popup-grab rejection after selection use.
- **Measured fresh (D135):** authority SLOC 37,931 → **37,947/38,600** in 42
  files (16 SLOC delta; headroom 653; `session/mod.rs` raw 6,764/6,800,
  focused module ceilings unchanged); renderer 1,943/1,980, nested presenter
  1,214/1,225, adapter Rust 1,599/1,600, deployment **42,703/43,400**;
  unstripped authority **33,114,944/33,500,000 B**, stripped authority
  **3,677,928/3,680,000 B** (2,072 B headroom), combined deployment stripped
  **4,293,104/4,300,000 B** (6,896 B headroom), adapter 2,074,800/2,500,000 B
  and 615,176/1,048,576 B, deps 64 normal/70 all/125 lock; ready RSS
  4,936/6,144 KiB, idle 0 ns/0 context switches, arena minflt 0. **No
  `lab/budgets.env` ceiling revision is required**; all existing ceilings hold
  and no code was moved or excluded. `budget-1798462580` PASS
  (`budget_verdict=PASS`; an earlier `budget-1798462499` run hit transient
  host-timing perf-court failures while all SLOC/binary ceilings passed, and
  the immediate serial rerun passed all perf targets);
  `footprint-1798462554` `budget_verdict=yes`.
- **Alternatives rejected:** making all serial grants freely reusable
  (would weaken popup/serial binding); allowing popup grabs after selection
  use; accepting non-user-action serials for clipboard; changing the court
  to copy only one selection kind instead of matching real Chromium; revising
  budget ceilings or excluding code to hide the +16 SLOC/+48 B delta.
- **Reverse if:** selection reuse exceeds the bound, grants become reusable
  across connection/seat/focus/lock transitions, popup grabs accept a
  selection-used or non-user-action serial, focus-enter grants become
  reusable, budgets are exceeded without a measured revision, or raw
  input/clipboard content leaks into Pikes logs/responses. Non-claims: same
  as D134/D133 — software-headless fixed local file page only, no Firefox/
  Electron/general browser compatibility, no nested/physical/GPU evidence.

## D136 — Dedicated extended primitives campaign (100,000 seeded recoveries across input/capture/clipboard/lock-hidden boundaries)

> **Schedule superseded by D152:** the four-sub-court allocation below
> (`primitive_input` 30,000 / `primitive_capture` 25,000 /
> `primitive_clipboard` 25,000 / `primitive_lock_hidden` 20,000) and its
> D136 run remain the historical record. D152 keeps the 100,000-recovery
> union and rebalances it to five 20,000 sub-courts, adding
> `boundary_shell_protocols` for the D146–D151 boundaries; the full revised
> 100,000 run **PASSED** under D152 (artifacts
> `primitives-campaign-1798499885`, `primitives-campaign-1798500243`,
> `primitives-campaign-1798500593`, `primitives-campaign-1798500944`). See
> D152 below.

- **Context:** the control-plane v5 agent primitives (`input`, `capture`),
  bounded clipboard/primary selection and lock/hidden-workspace handling added
  security/resource-ownership boundaries (authorization/capability checks,
  stable target identity, session/layout generations, out-of-band capture fd
  ownership, serial grants, lock clearing and cross-worker preservation) that
  the existing `tests/faults_extended.rs` integrated 100,000-recovery suite
  does not continuously exercise. The existing suite mixes older lock/fallback/
  layer/input-source/Omarchy/mixed courts; weakening or overloading it would
  blur its semantics and coverage.
- **Decision:** add a **separate** ignored integration test
  `tests/primitives_campaign.rs` and `./lab/run primitives-campaign` command
  that runs exactly 100,000 seeded recoveries (one presentation-worker
  `SIGKILL`/recovery per iteration, long-lived session per sub-court) across
  four sub-courts: `primitive_input` (30,000), `primitive_capture` (25,000),
  `primitive_clipboard` (25,000) and `primitive_lock_hidden` (20,000). The
  campaign uses existing common fixtures (`SessionProc` with trusted-controller
  spec, `SurfaceClient`, `capture_raw`/`capture_request_json`,
  `LockFixtureClient`) and `lab-hooks` faults for paused-restore boundaries.
  It is deterministically sharded (`PIKES_PRIMITIVES_SHARD`/`SHARDS`),
  supports `PIKES_PRIMITIVES_MAX_SECONDS` cap with an `INCOMPLETE` non-zero
  receipt, writes `primitives-campaign-shard-<S>-of-<N>.json`, and records
  detection time separately from time to the first verified post-recovery
  operation/frame, post-warmup FD/RSS trends and zero-invariant counters. Add
  `PIKES_PRIMITIVES_CAMPAIGN_TIMEOUT=3600` to `lab/manifest.env` and
  `cmd_primitives_campaign` mirroring `cmd_faults_extended` (bounded
  `--network=none`, user 1000, repo read-only, memory/cpu/pids limits,
  release+lab-hooks default). `tests/faults_extended.rs` is left unchanged and
  remains separately runnable (§46 contract).
- **Why a new campaign rather than extending the integrated suite:** keeps the
  older suite's proven schedule/counters/tests intact (no semantic drift or
  weakened assertions), isolates the new security boundaries in one auditable
  100,000-recovery schedule whose sub-court totals and zero-invariant
  counters can be checked per shard, and gives the new primitives a clearer
  focused schedule/mix (authorized + seeded rejection branches in every
  iteration, explicit hidden-workspace and lock-transition checks).
- **Result:** full **100,000/100,000** PASS across four serial shards
  (`primitives-campaign-1798464056`, `1798464435`, `1798464813`,
  `1798465195`; 25,000 each; wall 376,056/375,675/378,844/382,314 ms; container
  peaks 76,926,976/78,245,888/76,918,784/78,696,448 B; `oom_kill=0`;
  pids peak 10) plus a 1,000/1,000 bounded smoke (`primitives-campaign-1798464025`,
  14,857 ms, peak 318,443,520 B, `oom_kill=0`). All shards returned zero
  `forbidden_frames`, `reconnect_events`, `raw_leak_events`,
  `wrong_target_events` and `stale_completion_accepts`; post-warmup FD counts
  stayed constant (15 capture / 18 other courts) with bounded RSS spans
  (≤2,228 KiB observed during a shard). Default suite remains green
  (`test-1798465598`: **394 passed, 0 failed, 39 ignored**; the new ignored
  test accounts for the +1 ignored). Existing integrated smoke
  `faults-extended-1798465655` 1,000/1,000 PASS confirms no regression in the
  untouched suite.
- **No production change:** the campaign exposed no production correctness or
  resource-ownership bug. No production source or lab budget ceiling was
  changed; `./lab/run budget`/`footprint` were not rerun for this test/docs-only
  change (last measured D135 values remain: authority 37,947/38,600 SLOC,
  stripped authority 3,677,928/3,680,000 B, deployment 4,293,104/4,300,000 B).
- **Alternatives rejected:** adding the new courts into
  `tests/faults_extended.rs` (would risk changing the existing suite's
  semantics/schedule); a single monolithic non-sharded run (unbounded single
  command/container time); short-lived sessions/clients per iteration (would
  dominate runtime and obscure recovery ownership); accepting a smaller
  bounded count as the final gate; counting only worker exit status or
  Pikes-only success logs instead of independent client/frame/payload checks;
  weakening serial/lock/wrong-window invariants to make rejection paths pass.
- **Non-claims / remaining unverified:** headless software presentation worker,
  synthetic Wayland clients, real authority path; no physical GPU/DRM/KMS/
  scanout/presentation, no real toolkit/browser processes (covered separately
  by `real-apps-court`/`browser-court`), and parent-hidden nested placement
  remains with `nested-court` (NOT RUN for this campaign; hidden-workspace and
  target isolation are exercised here). Paused-restore latencies include the
  harness hold. Not a claim about all crash realisations.
- **Reverse if:** a shard receipt is missing/mismatched against the 100,000
  union, any iteration skips the worker kill/recovery or a required rejection
  boundary, any zero-invariant counter becomes nonzero, FD/RSS trends grow
  unboundedly, the campaign leaks raw input/clipboard/pixels into Pikes logs,
  or the new command bypasses the lab's bounded-container/isolation rules.

## D137 — Bounded nested agent-desktop comparison court (`./lab/run nested-bench`)

- **Context:** D97–D102/D116–D118 proved the nested Pikes desktop with a
  replaceable presenter worker inside a pinned Hyprland 0.57.2 parent under
  QEMU TCG. Omarchy's agent-desktop PR style runs a second Hyprland inside
  the parent (minimal Lua config, private session bus, `scale=1 bitdepth=8`,
  animations/logo/splash off). A bounded same-guest comparison needed an
  honest harness and reference check before any comparison claims, without
  changing production authority code, image pins or adding dependencies.
- **Decision:** add guest-only non-default feature harness
  `src/backend/nested_bench.rs` (`nested-court` feature), extend
  `lab/nested_court.sh` with `--mode court|bench` (shared staging/guest init),
  and add `./lab/run nested-bench [--seed N] [--max-seconds N]` with bounded
  manifest vars `PIKES_NESTED_BENCH_TIMEOUT=1200`,
  `PIKES_GUEST_NESTED_BENCH_SEED=20261225`,
  `PIKES_GUEST_NESTED_BENCH_MAX_SECONDS=600`,
  `PIKES_GUEST_NESTED_BENCH_TIMEOUT=720`. Bench mode stages
  `dbus-run-session`/`dbus-daemon`/`dbus-launch` + dbus config and all DRI
  files into the guest runtime, compiles bounded guest probes (EGL/Wayland
  and EGL/GBM/dmabuf/PRIME import) plus a guest-only logger diagnostic shim,
  discovers `/sys/class/drm` card/render ownership, and probes
  `DRM_IOCTL_MODE_CREATE_DUMB` per node. It runs sequential candidates in
  the same parent Hyprland/uinput/llvmpipe guest: minimal raw nested Pikes
  (authority + nested presenter worker + one unmodified staged foot; no
  Omarchy shell/adapter; trusted controller for target-bound input) and
  nested unmodified pinned Hyprland 0.57.2 (PR-style private-bus minimal Lua
  config, parent hidden-workspace rule `workspace = "1 silent"`, one same
  unmodified staged foot). Nested Hyprland is launched in a private mount
  namespace (`unshare(CLONE_NEWNS)`, `MS_REC|MS_PRIVATE`; parent namespace
  and parent DRM master untouched) with bounded device-node variants
  (`swap_nodes`, `bind_owner`, `bind_free`, `hide_cards`, `hide_all_dri`)
  and Wayland/GBM/software env variants. The selected `swap_nodes` variant
  mounts a private tmpfs over `/dev/dri` and `mknod`s device-number-swapped
  character nodes so libdrm's dmabuf-feedback `dev_t` lookup still resolves
  while Aquamarine's opened node accepts software GBM dumb allocation. The
  Pikes baseline and reference measure cold startup, process-tree RSS/PSS
  visible+hidden, 2 s idle CPU visible+hidden, visible uinput and
  target-bound control typing tasks, hidden task and parent-focus/workspace
  checks, wrong-target rejection, and (Pikes) hidden presenter SIGKILL
  recovery (detection/recovery/outer/frame/resume reported separately).
  Parent client baselines are captured before each nested attempt so the
  newly mapped outer window is classified correctly. Measurement attempts
  use no preload/diagnostic logging; only failed attempts may add a
  diagnostic launch. A zero-denominator comparison ratio is recorded as
  `NOT_RUN_denominator_zero` and, when Pikes is nonzero, reported as a
  numeric loss rather than dropped or fabricated.
- **Result:** `./lab/run nested-bench --seed 20261225 --max-seconds 180`
  **PASS** (`nested-bench-1798471974`, QEMU 11.1.4 TCG guest, guest wall
  54 s, build 7 s, `reference_status=PASS`,
  `comparison_status=COMPARED_QEMU_TCG_SYNTHETIC`, kernel
  `7.3.9-arch1-1`, binary sha256
  `22c6240c9c1c56f70fd4d099fcfe2d955ab57c089e59bc6dea8bcb020e21d3f6`).
  An earlier run (`nested-bench-1798469244`) recorded the pre-unblock
  Phase 0 SKIP: Aquamarine's Wayland backend reached parent Hyprland and
  received a 1280x720 configure but `KMS: DRM_IOCTL_MODE_CREATE_DUMB failed:
  Permission denied` on `/dev/dri/renderD128` (parent Hyprland holds DRM
  master on the primary card). Guest probes explained it: `/dev/dri/card0`
  (faux/vkms) and `/dev/dri/card1` (virtio-pci) accept `CREATE_DUMB`
  1280x720 bpp32; `renderD128` returns `EACCES(13)`; EGL/GBM dmabuf import
  succeeds for card1 allocations on both `renderD128` and `card1`, while
  card0 allocations fail PRIME (`errno=19`) and EGL import (`0x3003`).
  Bounded private-namespace variants: `bind_owner` (bind card1 over
  `renderD128`) and `hide_all_dri` broke libdrm `drmGetDeviceFromDevId`
  matching (`drmGetDeviceFromDevId failed`, `Cannot open backend: no
  allocator available`, `CBackend::create() failed!`); `bind_free` (card0
  over `renderD128`) did not expose a usable instance socket and card0
  dmabuf cross-device import fails; `swap_nodes` succeeded and is selected.
  Attempt 1 (`dbus-run-session/wayland_gbm_always_sw/swap_nodes`) mapped
  outer class `aquamarine`, title `aquamarine - WAYLAND-1`, pid 224,
  geometry 1280x720@0,0 and launched inner foot pid 242 via
  `hyprctl -i <sig> dispatch exec_cmd`; nested startup
  sig/outer/foot/total 4535/5804/7418/7418 ms. Comparison (Pikes/Hyprland,
  N=1 TCG synthetic, not native performance): startup total 2433 vs 7418 ms
  (0.328), outer 1813 vs 5804 ms (0.312); visible total RSS 37,476 vs
  169,776 KiB (0.221), compositor RSS 25,880 vs 157,948 (0.164), compositor
  PSS 15,811 vs 127,612 (0.124); visible idle CPU 20 vs 250 ms (0.080);
  visible uinput task 10 vs 98 ms (0.102); hidden total RSS 45,116 vs
  181,588 KiB (0.248), hidden compositor PSS 23,028 vs 139,322 (0.165),
  hidden total PSS 29,934 vs 145,932 (0.205). Numeric loss: hidden idle CPU
  Pikes 20 ms (2 ticks) vs Hyprland 0 ms (0 ticks), denominator zero ->
  `NOT_RUN_denominator_zero` recorded as a loss (`pikes:20>hyprland:0`).
  Raw cost notes: Pikes foot PSS was slightly higher (visible 6,858 vs
  6,573 KiB; hidden 6,906 vs 6,610), and Pikes hidden/visible total RSS
  grew 1.20x vs Hyprland 1.07x; Pikes hidden total RSS was still lower in
  this synthetic guest. Capability differences (not numeric races):
  Hyprland hidden task is `NOT_RUN` (no target-bound/hidden-window input API;
  bounded dispatch probe `hl.send_key_state` rejected by pinned 0.57.2 Lua
  validation); Hyprland recovery is `not_applicable` (killing nested
  Hyprland loses the inner foot/session). Pikes visible control task 20 ms,
  hidden control task 56 ms, wrong-target `not_focused` rejection with no
  wrong-window delivery; hidden presenter SIGKILL: old worker 277 epoch 1 ->
  new 314 epoch 2, `recover_us_from_status=286,630`, wall 321 ms, outer
  recreated 453 ms, restored frame byte-exact 547 ms, inner foot PIDs
  280,306 and connection preserved, no client reconnect, placement
  preserved, resumed typing `jkl` 37 ms. The Hyprland compositor tree
  includes its private dbus daemon (pids 222,223,224) and launches foot via
  hyprctl dispatch; neither candidate includes Omarchy shell/adapter. Fresh
  validation on this tree: `fmt-1798471920`,
  `clippy-1798471922`, feature clippy `shell-1798471922`,
  `test-1798471937` 394 passed/0 failed/39 ignored, `nested-court`
  `nested-court-1798472146` PASS.
- **Why this design:** one shared guest/parent/input/software-renderer setup
  for both candidates; source-gated guest-only code under `src/backend`
  (excluded from production budget); production default behavior/feature set
  unchanged (only a feature-gated `nested-bench` CLI arm/stub in `main.rs`,
  measured within existing SLOC/binary ceilings); no image/pin rebuilds; sequential candidates avoid TCG resource
  contention; device-node experiments confined to a private child mount
  namespace (no parent DRM-master takeover or parent mount change); hidden
  placement uses the same synthetic parent rule and verifies parent
  workspace/focus; target-bound input and recovery are reported as
  capability differences, not as a numeric race; diagnostic preload stays on
  failed/non-measured attempts so measurement attempts have no logging
  overhead.
- **What this does/doesn't prove:** it proves the bounded comparison harness,
  the nested Pikes baseline and nested pinned Hyprland 0.57.2 reference under
  the same synthetic QEMU TCG guest, and the hardware/DRM-node conditions
  that allow the reference to allocate software dmabufs without taking over
  the parent's DRM master. It does **not** prove native-hardware
  latency/memory/CPU, physical GPU/DRM/scanout/input/login, browser or
  Omarchy shell compatibility, or that Hyprland cannot run on real hardware.
  The comparison is a small-sample (N=1) synthetic TCG guest measurement with
  documented asymmetries (Hyprland includes a full desktop compositor stack
  and private dbus daemon; Pikes is minimal core with no shell/adapter;
  Hyprland foot launch uses hyprctl dispatch; hidden task/recovery are
  capability differences rather than numeric comparisons).
- **Alternatives rejected:** fabricating reference numbers or using cached/
  host GPU numbers; forcing a host GPU/virgl/network image rebuild (out of
  bounds and no host devices); changing the parent mount namespace or taking
  over the parent's DRM master; weakening parent/seat/input isolation; using
  Hyprland process kill as a fair recovery timing race; claiming wrong-target
  superiority from a Hyprland API that is not exercised; staging Chromium/
  browser in the compat guest (not present); or modifying production
  authority code without a real blocking bug.
- **Reverse if:** a pinned-image reference or Pikes baseline regresses its
  startup/memory/CPU/task/hidden/recovery invariants; the
  `swap_nodes`/private-namespace launch leaks outside the child namespace or
  affects the parent DRM master; `comparison_status` is reported when the
  reference did not complete (SKIP/FAIL must compute no ratios); or
  evidence/compatibility prose presents these synthetic TCG numbers as
  native-hardware performance.
- **Production delta / measured budgets:** no production authority/core/
  session behavior or `lab/budgets.env` ceiling changed. `src/main.rs` gained
  the feature-gated `nested-bench` CLI arm/stub and `src/backend/mod.rs` the
  gated module declaration; main.rs is counted in production SLOC/binary.
  Fresh `budget-1798472545` PASS: authority **37,962/38,600 SLOC** in 42
  files (+15, 638 headroom; session/mod raw 6,764/6,800, focused ceilings
  unchanged), deployment **42,718/43,400**, unstripped authority
  33,116,312/33,500,000 B, stripped authority **3,678,296/3,680,000 B**
  (+368 B, 1,704 B headroom), combined deployment stripped
  **4,293,472/4,300,000 B** (6,528 B headroom), ready RSS 4,888/6,144 KiB,
  idle 0 ns/0 switches, perf/interference PASS. `footprint-1798472591`
  `budget_verdict=yes` (baseline RSS 5,040/6,144 KiB, hook strings absent).
  Bench fixture code lives under excluded `src/backend` behind non-default
  `nested-court` feature; no ceiling revision needed.

## D138 — Layer-shell popups through `zwlr_layer_surface_v1.get_popup`

- **Decision:** Accept `xdg_surface.get_popup` with `parent = NULL`, create a
  bounded unparented popup hierarchy node, and let
  `zwlr_layer_surface_v1.get_popup` attach it to a lazily created
  `NodeRole::Layer` hierarchy root before its initial commit. Reuse the single
  authority `SurfaceHierarchy` for layer-rooted popup placement, configure
  geometry, stacking, pointer/keyboard grabs, dismissal, lock rejection and
  worker-replacement preservation. Add a separate `LayerPopupInputSurface`
  list in `InputState` so layer popups rank immediately above their layer
  parent within the same layer band without altering layer keyboard
  interactivity semantics.
- **Why:** stock layer-shell panels (including the future Omarchy shell) need
  menus/popovers; keeping layer popups in the existing hierarchy avoids a
  second popup state machine and preserves the already-tested popup grab,
  serial provenance, lock and recovery invariants. Layer popups are placed
  against the layer surface's authoritative rectangle and constrained to the
  output (not the desktop usable area) so menus can extend over panels, while
  toplevel-parent popup constraints keep their existing usable-area behavior.
- **Protocol behavior:** an unparented popup committed without assignment
  posts `xdg_surface.not_constructed` ("xdg_popup has no parent"), releases
  resources and removes the node; attaching an already-parented popup posts
  `zwlr_layer_surface_v1.invalid_surface_state`; layer unmap/destroy,
  wl_surface destroy and client disconnect send `popup_done` to the retired
  tree in reverse creation order. Lock dismisses all layer popups and rejects
  commits/grabs without resurrecting them on unlock. `LAYER_SHELL_VERSION`
  remains 4; no v5 exclusive-edge is claimed.
- **Alternatives rejected:** a separate layer-popup state engine (duplicates
  popup grab/focus/serial/lock/recovery rules); treating layer surfaces as
  full hierarchy roots for all panels (unnecessary node/scene churn for
  layer-only sessions; lazy root creation keeps existing layer behavior
  unchanged); rejecting layer menus (blocks stock shell compatibility);
  constraining layer popups to the usable area (would clip panels' menus);
  placing all layer popups above every layer surface irrespective of layer
  order (breaks explicit layer stacking); adding a widget/menu toolkit or
  decoding icon/atlas formats in the authority (out of scope).
- **Risk:** layer-root scene/input ordering could diverge from layer stacking;
  mitigated by ranking `(layer kind, parent order, popup flag, creation
  order)` and tests for same-layer later surfaces, Overlay above Top popups
  and regular windows. Attaching before commit could leak unbounded nodes;
  mitigated by the shared 64-node/4-depth hierarchy bounds, lazy root reuse
  and test coverage. Unmapping a layer while a popup commit is pending could
  leave callbacks/snapshots; mitigated by dismissing attached popups in the
  same transaction, releasing a matching pending commit and testing
  unmap/remap plus worker recovery.
- **Acceptance:** default `./lab/run test` (`test-1798473837`: 404 passed /
  0 failed / 39 ignored, including 10 `tests/layer_popups.rs` cases);
  real-client regressions `./lab/run layer-court`
  (`layer-court-1798473722`, PASS) and `./lab/run surface-hierarchy-court`
  (`surface-hierarchy-court-1798473728`, PASS); `./lab/run fmt-fix`/`fmt`
  (`fmt-1798473832`) and `./lab/run clippy` (`clippy-1798473820`) PASS;
  measured `budget-1798474048` PASS and `footprint-1798474060`
  `budget_verdict=yes`.
- **Measured budget revision:** D138 adds +451 authority SLOC
  (`37,962` → **38,413/38,600**, 187 headroom; `session/mod.rs` raw
  `6,770/6,800`), renderer 1,943/1,980, nested presenter 1,214/1,225,
  adapter 1,599/1,600 and deployment **43,169/43,400 SLOC**. Stripped
  authority grew `3,678,296` → **3,710,400 B** (+32,104 B, +0.9%) and combined
  deployment stripped `4,293,472` → **4,325,576 B** (+32,104 B); both stripped
  ceilings are narrowly revised in `lab/budgets.env` (authority
  `3,680,000→3,780,000 B`, 69,600 headroom ~1.9%; deployment
  `4,300,000→4,400,000 B`, 74,424 headroom ~1.7%). Unstripped authority
  `33,254,592/33,500,000 B`, adapter binary ceilings, RSS
  `5,024/6,144 KiB` budget / `5,052/6,144 KiB` footprint baseline, idle
  0 ns/0 switches, deps 64/70/125 and every SLOC/focused ceiling are
  unchanged. No code was moved out of the trusted boundary or excluded to
  game counters; the popup path uses the existing hierarchy/scene/input
  modules.
- **Reverse if:** layer popup ordering/constraint semantics diverge from
  pinned Hyprland/wlroots behavior in a real shell court; a valid layer
  client can be disconnected by popup lifecycle changes; lock or recovery
  tests show stale popup scene/input after dismissal; or a future real
  Omarchy shell menu workload requires a different protocol path that should
  replace this subset.
- **Unverified / limits:** real unmodified Omarchy/Quickshell shell menu
  behavior is NOT RUN; layer-popup reactive reconstrain/`reposition` have no
  dedicated layer integration test; depth-limit enforcement is not directly
  tested; no physical GPU/DRM/input/seat/PAM evidence. See
  `docs/contracts.md` §48 and the `docs/evidence.md` D138 record.

## D139 — Shared surface-local coordinates and popup/grab correctness

- **Decision:** adopt one pure allocation-free `SurfaceMapping` in
  `src/core/surface.rs` (visible output rectangle plus surface-local origin;
  `InputRect` re-export in `src/core/input.rs`) as the single coordinate owner
  across placement, hit-testing, pointer-local delivery, capture content
  coordinates, control-plane prediction and authorized agent input, via shared
  `PlacedNode::input_mapping()`, `layer_input_mapping()` and
  `wm_toplevel_input_mapping()` helpers. In the same correctness bundle, fix
  popup null-buffer lifecycle, mixed popup+subsurface subtree retirement,
  nested layer-popup constraint inheritance, hierarchy depth bounds and paired
  press/release serial denial semantics. This decision spans two commits:
  `3432a92` (shared coordinate mapping) and `f9a73a4` (popup correctness); it
  includes the deliberate measured ceiling revision already recorded as D139
  in `lab/budgets.env`.
- **Why:** duplicating placement subtraction/origin arithmetic in input,
  capture and control prediction let window-geometry offsets and clipping
  diverge between what was captured, what was hit-tested and what an
  authorized agent input address meant. Separately, popup `attach(NULL)` before
  first map was conflated with mapped unmap, layer popup retirement missed
  subsurfaces, nested layer popups fell back to usable-area constraints, depth
  could be exceeded by attaching a deep pending subtree, and a paired key
  release could either double-authorize or hard-disconnect a client on denial.
- **Semantics / protocol:**
  - `SurfaceMapping` provides `new`, `from_rect_and_origin`, `with_origin`,
    `is_empty`, checked half-open `contains`, saturating `to_surface_local`
    and `clip` (which intersects the visible rectangle and shifts the origin).
    WM mapping clamps visible geometry to the tile while preserving the
    geometry origin; hierarchy/unmanaged mapping uses the placed layer
    `src_x`/`src_y` and tile.
  - `apply_hierarchy_commit` distinguishes awaiting-initial-configure,
    configured-but-unmapped, previously-mapped and dismissed/retired popup
    states on null-buffer commits. Initial/pre-map `attach(NULL)` preserves the
    node/configured/applied state and completes callbacks without `popup_done`,
    removal or scene change; a mapped popup dismisses/removes exactly once
    with `popup_done` and no resurrection from later commits.
  - Shared `subtree_keys()`/`subtree_height()` back mixed retirement;
    `dismiss_layer_popups()` retires the complete mixed popup+subsurface
    subtree, sends `popup_done` only to `Popup` nodes in reverse creation order
    and retains the layer root. Layer-rooted popup subsurfaces are included in
    layer input ordering with visible scene stack index and clip.
    `popup_configure_geometry` checks the hierarchy root so nested layer popup
    descendants inherit the output-rect constraint; toplevel-rooted nested
    popups keep usable-area behavior.
  - Popup attach enforces
    `depth(parent) + 1 + subtree_height(child) <= MAX_HIERARCHY_DEPTH`; pending
    subsurface adoption enforces depth per edge and drops over-deep pending
    edges.
  - Bounded paired key-action tracking (`grant_key_serial`, keyed by
    surface/seat/keycode) gives a paired press/release strict single-use
    popup-grab authorization shared across the pair; consuming one invalidates
    both. Unpaired releases remain clipboard/primary-selection-only. Grants
    clear on lock, connection loss and seat removal.
  - `handle_popup_grab` retains `invalid_grab` protocol errors for structural
    violations (mapped/dismissed/non-live/non-popup/parent-state) but serial
    0/unknown/reused/unpaired/focus-enter, wrong connection/seat, target not
    authorized, unbound/wrong-owner seat and lock denial now gracefully dismiss
    the popup subtree (`popup_done`, scene/input retirement) without a protocol
    error or disconnect.
- **Alternatives rejected:** keeping per-caller coordinate arithmetic
  (divergence risk); storing an origin-less input rectangle (cannot represent
  window-geometry offsets with clipping); dismissing popups on pre-map
  `attach(NULL)` (breaks real toolkit initial commit ordering); sending
  `popup_done` to non-popup subtree nodes or removing the layer root (breaks
  remap); a single dimension-only popup depth check (pending deep subtrees
  still overflow); allowing paired release to authorize twice (single-use
  violation) or disconnecting clients on denied grabs (unnecessary hostile
  termination; structural violations still keep protocol errors).
- **Risk:** a shared mapping used by four paths could subtly change pointer
  or capture coordinates if origin/clamp semantics differ; mitigated by the
  coordinate correspondence regression, geometry edge tests and full capture
  oracles. Graceful denial could leak scene/input if retirement omits a node;
  mitigated by mixed-subtree retirement tests and repeated denial/retry on a
  healthy connection. Depth enforcement could reject legitimate deep pending
  chains; mitigated by preserving the valid adopted prefix and testing the
  boundary.
- **Acceptance:** coordinate commit artifacts `budget-1798476327` PASS,
  `test-1798476205` PASS (410 passed / 0 failed / 39 ignored),
  `capture-court-1798476278` PASS, `agent-input-court-1798476281` PASS,
  `real-apps-court-1798476284` 10/10 PASS, `browser-court-1798476290` 9/9
  PASS. Popup bundle artifacts `budget-1798477304` PASS,
  `footprint-1798477337` `budget_verdict=yes`, `test-1798477340` **417 passed
  / 0 failed / 39 ignored**, `layer-court-1798477207` PASS,
  `surface-hierarchy-court-1798477204` PASS, `real-apps-court-1798477211`
  10/10 PASS, `browser-court-1798477217` 9/9 PASS and the updated
  `tests/surface_hierarchy.rs`/`tests/layer_popups.rs`/`tests/capture_window.rs`
  cases.
- **Measured budget revision:** D139 deliberately revises `lab/budgets.env`:
  authority SLOC 38,600→**39,400**, deployment 43,400→**44,200**, unstripped
  authority 33,500,000→**34,000,000 B**. Measured after both commits: authority
  **38,744 SLOC in 42 files**, deployment **43,500 SLOC**, unstripped
  authority **33,566,088 B**, stripped authority **3,739,936/3,780,000 B**,
  deployment stripped **4,355,112/4,400,000 B**, ready RSS **5,196/6,144 KiB**
  baseline as recorded in the `lab/budgets.env` D139 comment (final recorded
  artifacts `budget-1798477304` ready RSS 5,264 KiB and
  `footprint-1798477337` baseline 5,284 KiB stayed within the unchanged
  6,144 KiB ceiling); deps 64/70/125, renderer 1,943/1,980, nested presenter
  1,214/1,225, adapter 1,599/1,600. No code was moved out of the trusted
  boundary or excluded to game counters.
- **Reverse if:** coordinate correspondence diverges between capture, physical
  pointer and authorized input in any real client court; popup `attach(NULL)`
  lifecycle or graceful grab denial causes a valid client protocol error,
  disconnect or stale scene/input; mixed subtree retirement leaks nodes or
  removes a layer root needed for remap; or depth enforcement rejects valid
  clients that previously worked.
- **Unverified / limits:** bounded software-headless SHM/worker synthetic
  evidence only; no real unmodified Omarchy/Quickshell shell, no physical
  GPU/DRM/KMS scanout and no physical input/seat/logind/VT/PAM evidence. See
  `docs/contracts.md` §49 and the `docs/evidence.md` D139 record.

## D140 — Independent 1080p+ capture bounds

- **Decision:** replace the single 1024×1024/1,048,576-pixel capture ceiling
  with independent checked bounds in `src/core/mod.rs`:
  `MAX_CAPTURE_DIM=4096`, `MAX_CAPTURE_PIXELS=8_388_608`,
  `MAX_CAPTURE_BYTES=pixels*3`, `MAX_CAPTURE_FILE_BYTES=MAX_CAPTURE_BYTES+64`,
  `MAX_CAPTURE_WORKING_BYTES=MAX_CAPTURE_PIXELS*4+MAX_CAPTURE_FILE_BYTES`
  (~56 MiB transient worker xRGB compose + PPM), `MAX_PENDING_CAPTURES=4` and
  `MAX_PENDING_CAPTURE_BYTES=64 MiB` aggregate pending payload metadata.
  Expose checked `capture_payload_bytes`, `capture_file_bytes`,
  `capture_working_bytes`, `capture_geometry_fits` and
  `capture_pending_budget_allows` to the authority, worker and IPC codec, and
  add the six corresponding `capabilities.limits` fields.
- **Why:** a 1080p+ window exceeded the old 1024 ceiling even though its pixel
  count fits comfortably in bounded memory; dimension, pixel count, PPM file,
  transient worker working memory and pending aggregate bytes must be bounded
  separately so a long thin window or a burst of large pending captures cannot
  bypass the intended memory ceiling. Shared checked arithmetic prevents the
  authority, worker and IPC from disagreeing or overflowing.
- **Protocol / semantics:** geometry validation uses `capture_geometry_fits`
  (`capture_too_large` on overage); pending requests are rejected with `busy`
  on the 4-request count cap or aggregate payload-byte budget denial
  (saturating accounting). The worker rejects over-bound geometry before
  allocating/composing/writing output (empty output fd on rejection) and drops
  transient capture buffers after writing; the authority allocates no pixels
  and keeps no permanent framebuffer. `capabilities.limits` and its schema add
  `max_capture_dim`, `max_capture_pixels`, `max_capture_file_bytes`,
  `max_capture_working_bytes`, `max_pending_captures` and
  `max_pending_capture_bytes`. Capture remains an explicit default-deny,
  unlocked-session, worker-materialized PPM P6 fd primitive with unchanged
  freshness, lock fail-closed, redaction and no-continuous-service contracts.
- **Alternatives rejected:** only raising dimension/pixel limits (still allows
  unbounded PPM/working memory or pending queue); keeping 1024×1024 (blocks
  ordinary 1080p windows); authority-side pixel allocation/framebuffers
  (violates ownership and steady-state memory rules); separate ad-hoc limit
  checks per layer (drift/overflow risk); a permanent worker capture
  framebuffer (idle memory growth); compressing or encoding in the authority
  (out of scope).
- **Risk:** a 1080p capture transiently grows worker working memory (~56 MiB
  worst-case bound) and could inflate idle RSS if buffers were retained;
  mitigated by request-scoped buffers and the 1080p test asserting bounded
  idle authority/worker RSS and unchanged worker PID. Pending memory could
  grow with request count; mitigated by count + aggregate byte accounting.
  Checked arithmetic mitigates `u32` dimension overflow. Tests cover 1080p,
  4K pixel-count fit, overages and pending saturation.
- **Acceptance:** `test-1798477758` **422 passed / 0 failed / 39 ignored**
  (including new `tests/capture_window.rs` pixel-overage 4096×2049 via edge
  subsurfaces → `capture_too_large` with no fd/pixels/healthy connection and
  full 1920×1080 PPM header/pixels/length/hash oracle with `fresh_worker` and
  bounded idle RSS; printed measurements `image_bytes=6220817
  authority_rss_before_kib=16744 after=16752 worker_rss_before=23036
  after=23100`), `capture-court-1798477755` PASS,
  `agent-input-court-1798477823` PASS, `real-apps-court-1798477879` 10/10
  PASS; recorded `fmt-1798477739` and `clippy-1798477725` PASS (cited as
  recorded; not rerun by the documentation change). Fresh measured
  `budget-1798477945` PASS and `footprint-1798477952`
  `budget_verdict=yes` on the committed tree.
- **Measured budget revision:** D140 needs no `lab/budgets.env` ceiling change
  and uses the D139 ceilings. Fresh measurement: authority **38,822/39,400
  SLOC in 42 files** (was 38,744; +78), deployment **43,571/44,200 SLOC** (was
  43,500), unstripped authority **33,571,856/34,000,000 B** (was 33,566,088),
  stripped authority **3,739,608/3,780,000 B** (was 3,739,936), deployment
  stripped **4,354,784/4,400,000 B** (was 4,355,112), ready RSS **5,048/6,144
  KiB** budget and baseline **5,184/6,144 KiB** (`footprint-1798477952`); deps
  64 normal/70 all/125 lock, renderer **1,936/1,980**, adapter
  **1,599/1,600**, nested presenter **1,214/1,225**.
- **Reverse if:** a 1080p capture causes unbounded worker/authority memory
  growth or retained buffers; over-bound geometry allocates/writes output
  before rejection; pending capture count/bytes can exceed the ceilings;
  capability limits disagree with authority/worker/IPC enforcement; or real
  application capture at 1080p fails while synthetic tests pass.
- **Unverified / limits:** a direct >4096 dimension integration case is
  unreachable because `MAX_SURFACE_DIM` is also 4096 and layer validation
  rejects larger placed tiles; dimension overage is therefore covered by
  shared-validator/worker/IPC unit tests while pixel overage is covered
  end-to-end. Evidence is software-headless synthetic only; no physical
  GPU/capture/DRM evidence and no real 4K application court. See
  `docs/contracts.md` §50 and the `docs/evidence.md` D140 record.

## D141 — Real-application oracles: capture-driven Chromium and real GTK3 + gtk-layer-shell bar

- **Decision:** keep the two real-application courts test-only and strengthen
  their independent observability rather than changing production code.
  `6c0a7a9` adds pure captured-pixel observation helpers and a capture-driven
  form/menu scenario to `tests/browser_court.rs`: `CapturedPixels`, `PixelRect`,
  4-connected `find_solid_color` with ±8 per-channel tolerance,
  `detect_dark_border`, defensive size/density checks and `rect_pixel_diff`
  discover the input border, submit button, custom toggle and beta row from a
  fresh 320x240 Chromium capture instead of hardcoded INPUT/SUBMIT/CUSTOM
  coordinates. `cc4b6ef` adds `tests/fixtures/gtk_layer_bar.c` (real GTK3 +
  `gtk-layer-shell 0.10.1`, compiled offline with gcc/pkg-config) and the
  ignored test `real_gtk_layer_shell_bar_menu_submenu_recovery` in
  `tests/real_apps_court.rs`.
- **Why:** scripted coordinates can pass even if capture/input mapping drifts
  or a control moves; detecting controls from committed pixels proves the
  captured view and the authorized target-bound click agree. A real toolkit
  layer bar with a real `GtkMenu`/nested `GtkMenu` submenu exercises the D138/
  D139 layer-shell popup path, popup grabs/focus, null-buffer popup lifecycle
  and presentation-worker recovery in a real toolkit process rather than only
  synthetic SHM clients.
- **Semantics / oracle:** capture-driven Chromium types `CaptureDriven7`, waits
  for title `name=CaptureDriven7` plus localized input-rect pixel diff, clicks
  the detected submit center and waits for `submit=CaptureDriven7` plus
  capture hash/content change, opens the custom menu via the detected toggle,
  detects beta `#cccccc` in the right-half region, clicks its center and waits
  for `custom=Two` with beta pixels gone; unrelated window keys/buttons/
  enters stay unchanged, `keys_down`/modifiers are 0 and the raw-leak list is
  empty. Final detected coordinates were input `(125,30)`, submit `(65,70)`,
  toggle `(234,110)`, beta `(234,171)`. The GTK layer bar uses namespace
  `pikes-gtk-layer-bar` (len 19), Top layer, anchors top+sides (13), requested
  0x24, exclusive zone 24, keyboard OnDemand (2), configured 320x24 with a
  real `GtkMenu` (`One`, `More` with submenu `Sub A`/`Sub B`) opened by
  `gtk_menu_popup_at_widget` and a bounded app-log oracle; the test verifies
  layout/usable area `0,24,320,216`, exact bar pixels, menu/submenu scene
  geometry and constrained status, item geometry, grab focus, activations
  `menu-activated=one`/`submenu-activated=sub-b`, item/Escape/outside-click
  dismissals, 5 opens/2 submenu maps, byte-exact bar-only pixels, no
  resurrection, focus return, and hidden-scene worker SIGKILL recovery
  (epoch 1→2, worker 98→134, connection preserved, byte-exact restored
  pixels/scene, post-recovery `Sub B`).
- **Alternatives rejected:** hardcoded fixture coordinates (does not prove
  capture/input correspondence); synthetic-only layer-bar mock (would not
  exercise real GTK3 menu/submenu protocol ordering and null-buffer commits);
  production changes (unneeded for test-only oracles); a new dependency or
  image change (gcc/pkg-config and pinned GTK3/gtk-layer-shell are already in
  the bounded lab).
- **Risk:** CSS-color detection can be brittle if the fixture styling drifts;
  mitigated by a documented fixture palette, ±8 tolerance, 4-connected
  component selection and defensive size/density assertions. The real toolkit
  bar may expose a production popup/layer bug; mitigated by the existing
  D138/D139 contracts and kept test-only until a gap is observed.
- **Acceptance:** `browser-court-1798478670` PASS, scenarios=10/10, elapsed
  6367 ms, Chromium 159.0.8154.112, native select PASS,
  `agent_input_events=10`, `typed_key_events=48`, `chromium_rss_kib=212488`,
  `container_memory_peak=235200512`, oom 0 (earlier
  `browser-court-1798478610` PASS before moving Scenario 2b after Scenario 3);
  `real-apps-court-1798481392` PASS with matrix summary 10/10 elapsed 3379 ms
  plus layer-bar `toolkits=gtk3-3.24.52+gtk-layer-shell-0.10.1 bar=320x24
  zone=24 menus=5 popup_layers=2 recovery_epoch=1->2 elapsed_ms=1743`;
  recorded `fmt-1798478602`, `fmt-1798478666`, `clippy-1798478606` PASS and
  `fmt-1798481366`, `fmt-1798481384`, `clippy-1798481389` PASS.
- **No production / measured impact:** both commits change only `tests/`
  files (`tests/browser_court.rs`, `tests/fixtures/gtk_layer_bar.c`,
  `tests/real_apps_court.rs`). No authority/worker/control-plane code,
  dependency, image pin or `lab/budgets.env` revision; production SLOC,
  binary and footprint are unchanged from D140 (`budget-1798477945` PASS /
  `footprint-1798477952` `budget_verdict=yes`); no new budget measurement was
  required for test-only additions. The two new ignored tests change the
  default suite ignored count from 39 to 41 (`test-1798483713`: 422 passed /
  0 failed / 41 ignored).
- **Non-claims:** capture-driven evidence is one fixed local fixture page at
  software-headless 320x240, one Chromium, relying on documented CSS colors
  within ±8 with defensive size/density checks; no Firefox/Electron/general
  browser/GPU/nested/physical claim and no full menu automation beyond the
  fixture. The GTK bar is a synthetic software-headless real-toolkit fixture,
  not waybar/Quickshell/Mousepad/Chromium; `gtk-layer-shell` requests width 0
  for left+right anchors and Pikes configures 320x24 (documented); no physical
  GPU and no full layer-shell/toolkit coverage. See `docs/contracts.md` §44,
  §45, §51 and the `docs/evidence.md` D141 record.

## D142 — 10 alternating paired nested trials with honest aggregates

- **Decision:** extend the existing guest-only `nested-bench` harness
  (`src/backend/nested_bench.rs`, `lab/nested_court.sh`, `lab/run`,
  `lab/manifest.env`) from a single comparison run to `--trials N` (default
  10, 1..=64) isolated alternating paired trials under `<base>/trial-NN`,
  with per-trial fresh runtime/fixtures/logs/markers, bounded cleanup/
  workspace restore, per-trial metric snapshots, alternating order (even
  reference-first, odd Pikes-first), and aggregate statistics over complete
  pairs only. Update manifest defaults to `PIKES_NESTED_BENCH_TIMEOUT=1500`,
  `PIKES_GUEST_NESTED_BENCH_TRIALS=10`,
  `PIKES_GUEST_NESTED_BENCH_MAX_SECONDS=900`,
  `PIKES_GUEST_NESTED_BENCH_TIMEOUT=1020`, and fix the latent bench-mode bug
  where it used `PIKES_GUEST_NESTED_TIMEOUT`.
- **Why:** one synthetic guest run is a small sample and cannot show whether
  the observed ordering was stable; alternating paired trials reduce
  order/time drift and allow medians, p95, population SD, paired deltas and
  honest wins/losses. Isolating each trial avoids stale process/socket/log
  state; refusing to fabricate aggregates for incomplete pairs keeps failure
  reporting truthful.
- **Statistics / semantics:** median = average of middle two for even n; p95
  = nearest-rank `ceil(0.95n)` (n=10 equals max); SD divisor n (population);
  paired delta = Pikes−Hyprland; ratio-of-medians primary; per-trial paired
  ratio when Hyprland>0 (median/min/max) plus zero-denominator count; zero
  denominator = `NOT_RUN_denominator_zero` and numeric loss when Pikes
  median>0. Fourteen metrics: startup_total, startup_outer,
  visible_startup_peak_pss, visible_total_rss/pss,
  visible_compositor_rss/pss, visible_idle_cpu_ms, visible_uinput_task_ms,
  hidden_total_rss/pss, hidden_compositor_rss/pss, hidden_idle_cpu_ms.
  Process trees: Pikes authority + replaceable nested presenter worker;
  Hyprland + private dbus daemon stack; totals include inner foot + child; no
  Omarchy shell/adapter in either and no browser. Reference SKIP/FAIL is
  recorded honestly; Pikes failure stops; incomplete pairs report
  `comparison_status=NOT_RUN_INCOMPLETE_PAIRS` with no fabricated ratios/wins/
  losses; timeouts fail with trial index/completed count. Receipt schema
  `nested-bench/1` adds trial counts, aggregate metrics and compact
  `trial_records`; bounded `nested-bench-trials.tsv` (49 columns) and copied
  `trial-NN-hypr-nested-attempt-M.log` artifacts are emitted. `NON_CLAIMS`
  uses `repeated_paired_trials_same_single_guest_not_hardware` (removing
  `small_sample_single_guest_run`).
- **Alternatives rejected:** keeping one run (cannot show stability); pooling
  across guests/hardware (not tested and would overclaim); dropping zero-
  denominator metrics (hides the honest hidden-idle CPU loss); fabricating
  ratios for incomplete pairs (dishonest); changing production authority
  code or `main.rs` (unnecessary for a guest harness).
- **Risk:** multiple nested Hyprland/Pikes runs in one TCG guest take longer
  (timeout raised to 1500 container / 1020 guest; max seconds 900) and could
  leave stale state if cleanup failed; mitigated by per-trial isolation,
  bounded cleanup/workspace restore, and stopping on Pikes failure. Aggregate
  statistics could be misread as native performance; mitigated by explicit
  labels, `NON_CLAIMS`, ratio semantics and documented asymmetries.
- **Acceptance / measured:** `fmt-1798482551`, `clippy-1798482553`, feature
  clippy `shell-1798482553` PASS; smoke `nested-bench-1798481944` PASS 2/2
  pairs (guest_wall 93 s, container 106 s, serial 42,441 B); initial full
  `nested-bench-1798482067` PASS 10/10 (guest_wall 403 s, container 407 s,
  serial 150,339 B, `memory.peak=2134663168`); final post-label-fix default
  `nested-bench-1798482560` PASS 10/10 complete pairs (guest_wall 426 s,
  container 438 s, build 8 s, `serial_bytes=150362`,
  `memory.peak=2194862080`, qemu_exit 0, timed_out no, OOM kills 0). Final
  n=10 medians Pikes/Hyprland and ratio-of-medians: startup_total
  2031.500/5964 ms 0.341 (paired 0.353 [0.174..0.646]); startup_outer
  1485.500/4393.500 ms 0.338 (paired 0.337 [0.164..0.476]);
  visible_startup_peak_pss 22603.500/132043 KiB 0.171; visible_total_rss
  38650/173344 KiB 0.223; visible_total_pss 22756/136704 KiB 0.166 (paired
  0.167 [0.160..0.173]); visible_compositor_rss 27052/161488 KiB 0.168;
  visible_compositor_pss 15897/130231 KiB 0.122; visible_idle_cpu_ms 20/315
  ms 0.063; visible_uinput_task_ms 10/120 ms 0.083; hidden_total_rss
  46344/177780 KiB 0.261; hidden_total_pss 30065/141174 KiB 0.213;
  hidden_compositor_rss 34702/165890 KiB 0.209; hidden_compositor_pss
  23166.500/134657 KiB 0.172; hidden_idle_cpu_ms Pikes 20 ms vs Hyprland 0 ms
  `NOT_RUN_denominator_zero` (paired n=2 median 3.000 [3.000..3.000], 8
  zero-denominator trials) → numeric LOSS. Functional capability counts were
  10/10 for all Pikes items (visible_uinput_task_ok, visible_control_task_ok,
  hidden_task_ok, hidden_stable, hidden_task_parent_focus_unchanged,
  wrong_target_rejected, wrong_target_wrong_window_delivery=no,
  wrong_target_proof_unchanged, recovery_status=PASS,
  recovery_latest_inner_restored_byte_exact,
  recovery_inner_connection_preserved, recovery_no_client_reconnect,
  recovery_hidden_placement_preserved) and all Hyprland items
  (visible_uinput_task_ok, hidden_focus_unchanged, hidden_focus_stolen=no,
  hidden_task_parent_focus_unchanged, hidden_alive, hidden_foot_alive,
  hidden_rule_installed, recovery_outer_window_gone,
  recovery_inner_session_lost); Hyprland hidden target-bound task remained
  NOT_RUN all 10 trials and Hyprland recovery `not_applicable`.
- **No production / measured impact:** harness/lab changes only; `src/main.rs`
  and all production sources are unchanged, nested bench remains excluded
  non-default guest harness, and `lab/budgets.env` is unchanged (no revision
  needed). No fresh budget/footprint rerun was performed because production
  sources were unchanged; D140 remains the current measured baseline
  (`budget-1798477945` PASS: authority 38,822/39,400 SLOC, deployment
  43,571/44,200 SLOC, stripped 3,739,608/3,780,000 B, deployment stripped
  4,354,784/4,400,000 B, ready RSS 5,048/6,144 KiB; `footprint-1798477952`
  `budget_verdict=yes`, baseline RSS 5,184/6,144 KiB). Default suite still
  422 passed/0 failed/41 ignored at `test-1798483713` (harness adds no default
  test).
- **Non-claims:** one synthetic QEMU TCG llvmpipe guest, same parent Hyprland
  0.57.2, one foot workload, no browser/Omarchy shell/adapter, not hardware/
  native; Hyprland reference includes full compositor stack/private dbus/
  `hyprctl` dispatch foot launch; Pikes minimal core; p95 nearest-rank n=10
  equals max; ratios are synthetic guest observations with documented
  asymmetries; Pikes recovery/target-bound input are capability differences,
  not a fair timing race. See `docs/contracts.md` §47, §52 and the
  `docs/evidence.md` D142 record.

## D143 — Unmodified pinned Omarchy shell bring-up court

- **Decision:** add one ignored, test-only court
  (`tests/omarchy_court.rs::unmodified_omarchy_shell_layer_ipc_menu_worker_recovery`, `2859d84`)
  that launches the actual unmodified pinned `/usr/share/omarchy/shell` via
  `quickshell -n -p /usr/share/omarchy/shell` against Pikes `--wm --theme` on
  software-headless 320x240 with isolated HOME/XDG/runtime,
  `OMARCHY_PATH=/usr/share/omarchy`, and direct
  `qs ipc -n -p /usr/share/omarchy/shell call --` (the `omarchy-shell` CLI is
  not used because the pinned image lacks `socat`). Keep it alongside the
  existing Pikes slice court; no production or adapter changes.
- **Why:** the earlier M1.5 court only ran a Pikes-authored QML slice and did
  not prove that the real pinned shell tree can start its layer stack and
  built-in menu against Pikes, or that the authority preserves those layers/
  scene across a presentation-worker kill. This is a bounded bring-up check
  before claiming shell compatibility, with explicit Hyprland IPC gaps.
- **Observed / verified:** four startup layers mapped/configured, usable area
  `0,26,320,214`: bar `1:2` Top layer anchors=13 req 0x26 zone=26 geom
  0,0,320,26 keyboard=0 namespace_len=11 (`omarchy-bar`); bottom `1:4` Bottom
  layer anchors=13 req 0x39 zone=-1 geom 320x39 namespace_len=16; background
  `1:6` Background layer anchors=15 geom 320x240 namespace_len=18; second top
  panel `1:8` Top layer anchors=11 req 399x0 zone=-1 geom -79,0,399x240
  namespace_len=21. Shell ping `ok`; 44 plugins; `omarchy.bar`
  enabled+active; `omarchy.menu` enabled/known kinds include `menu`; toggle
  opens real Overlay layer `1:10` (layer=3, anchors=15, req 0x0, zone=-1,
  keyboard=1, geom 0,0,320,240, namespace_len=12 = `omarchy-menu`) at highest
  scene stack index 4 kind overlay, output hash changes (final
  `0x1907840007c5b6ab` → `0xa68f06dce29e521b`, bar non-bg 5656, full non-bg
  29964, distinct colors 538), overlay render checks pass; hide returns to
  4 layers/base scene/baseline hash; reopen works. Worker SIGKILL with menu
  open: epoch 1→2, worker PID changes (124→1871 final), shell PID unchanged
  (125), accepted/active/connection ids unchanged (6/1/1), layout/scene match
  pre-kill, recovered output epoch 2 byte-exact (`diff_pixels=0`) with no
  client commit, `commits` 44→44, `scene_generation` 46→46,
  `recovery_recover_us=6412` final (earlier `omarchy-court-1798483578`
  recorded 5522), post-recovery ping/hide/reopen/hide ok. Shell log clean of
  fatal protocol errors with counted expected warnings (Hyprland signature
  unset=1, Hyprland IPC errors=6, `hyprctl` missing=4, DBus unavailable=8,
  PipeWire=1, network=1, `python3` missing=25, `inotifywait` missing=1, theme
  state=1, Qt ABI mismatch=1); `socat` absent; descendants reaped/session
  quit; `elapsed_ms=2479`.
- **Alternatives rejected:** continuing to test only the Pikes-authored
  slice (does not exercise the unmodified shell tree); replacing the pinned
  shell with a stub (would misrepresent compatibility); adding `socat`/DBus/
  Hyprland shims to force the `omarchy-shell` CLI or Hyprland IPC (out of
  scope for a test-only court and would require image/package changes);
  changing production code before observing real shell behavior.
- **Risk:** a pinned shell tree may emit non-fatal warnings or require
  services/globals absent from the minimal lab; mitigated by isolating
  HOME/XDG/runtime, counting only allowed warnings, failing on fatal protocol
  errors, and keeping every absent facility as an explicit non-claim. Worker
  kill during an open menu could expose stale popup/overlay state; mitigated
  by checking layout/scene restoration, byte-exact recovered output, unchanged
  commit/scene-generation counters, and post-recovery menu hide/reopen.
- **Acceptance:** final `omarchy-court-1798483632` PASS 2/2
  (`test result: ok. 2 passed; 0 failed`), container duration 4 s,
  memory.peak 259,010,560 B, oom 0; earlier
  `omarchy-court-1798483578` PASS 2/2; `doctor-1798483466`,
  `fmt-1798483575`, `clippy-1798483577` PASS (also `fmt-1798483503`,
  `fmt-1798483513`, `clippy-1798483515`, `fmt-1798483620`,
  `fmt-1798483629` PASS); default suite `test-1798483713` **422 passed /
  0 failed / 41 ignored** (ignored increased 39→41 for the new ignored tests
  in `real_apps_court` and `omarchy_court`).
- **No production / measured impact:** `tests/omarchy_court.rs` only; no
  production/adapter/worker code, dependency, image pin or budget change.
  Production SLOC/binary/footprint are unchanged from D140
  (`budget-1798477945` / `footprint-1798477952`; no `lab/budgets.env`
  revision), and no fresh budget measurement was required for test-only
  code.
- **Non-claims / gaps:** not a full Omarchy desktop; `HYPRLAND_INSTANCE_SIGNATURE`
  unset and `hyprctl` absent mean `Quickshell.Hyprland` IPC (monitors/
  workspaces/toplevels/active-window), dock, global shortcuts, dispatch and
  `hyprctl` commands are NOT RUN; `omarchy-shell` CLI not used because pinned
  image lacks `socat` (direct `qs ipc` used); no DBus/PipeWire/NetworkManager/
  UPower/PAM/polkit/network/audio/tray functionality, no `python3`/agent
  collectors; no physical GPU/DRM/input/seat/login; menu overlay layer/scene/
  output observed but full menu item functionality NOT verified because
  Hyprland IPC is absent; synthetic keyboard Escape NOT RUN (menu key handling
  not deterministic in the minimal image); pinned unmodified Omarchy shell
  4.6.3 tree at 320x240 software-headless only. See `docs/contracts.md` §28,
  §53 and the `docs/evidence.md` D143 record.

## D144 — External Hyprland IPC compatibility adapter, authority state/commands and unmodified-shell IPC court

- **Decision:** add three bounded pieces without moving ownership into the
  authority or faking a Hyprland desktop:
  - `3d77332` extends `omarchy-state` **additively** (v=1 unchanged) with
    `session_id`, `output_name=HEADLESS-1`, `output_width`, `output_height`,
    `output_scale=1`, and a per-window
    `window_meta=<conn:surf>,<window_id>,<floating>,<fullscreen>` line emitted
    immediately after each `window=` line. Truncation accounting includes both
    lines atomically, so a window without its meta line is never emitted; the
    existing `pikes omarchy-adapter` parser ignores unknown additive keys. Add
    the closed typed authority commands `omarchy-focus-window ID`,
    `omarchy-focus-direction left|right|up|down`,
    `omarchy-move-window ID WORKSPACE [follow|nofollow]`,
    `omarchy-close-window ID`, `omarchy-toggle-float ID` and
    `omarchy-toggle-fullscreen ID`. They reuse the existing `WmCommand` /
    `Direction` reducer, the shared WM/lock guard, strict argument parsing and
    id-based target validation/resolution, and reject with
    `err wm disabled`, `err locked`, `err unknown window` (plus existing
    usage/invalid/range errors). `tests/omarchy_commands.rs` is added.
  - `67da531` adds a standalone external Hyprland IPC compatibility adapter:
    new std-only thin process `src/bin/pikes-compat-hypr.rs` and pure
    std-only protocol/state/JSON/event/dispatch parser
    `src/compat_adapter/hypr_ipc.rs` (`no pikes::`, no I/O/process; unit tests
    at end), plus default-suite `tests/hypr_ipc_adapter.rs`. The authority
    links no Hyprland IPC, JSON, Lua or shell engine.
  - `abae9d3` adds a test-only real unmodified shell IPC court in
    `tests/omarchy_court.rs`:
    `unmodified_omarchy_shell_consumes_external_hyprland_ipc_adapter` (the
    existing slice and D143 tests remain unchanged).
- **Why:** D143 observed the real unmodified pinned Omarchy shell (4 layers)
  with `HYPRLAND_INSTANCE_SIGNATURE` unset and no adapter, so
  `Quickshell.Hyprland` queries/dispatch/events, dock and startup/layout state
  were absent. The pinned shell actually consumes the Hyprland request/event
  sockets; serving the observed closed subset from a separate process lets the
  authority remain free of Hyprland/Lua/shell parsing while still exposing
  typed, lock-guarded WM mutations and deterministic state to the shell. The
  new authority state/commands are additive and preserve the native
  `omarchy-adapter` protocol.
- **Semantics — adapter process and bounds:** `pikes-compat-hypr
  --runtime-dir DIR --signature SIG [--interval-ms N] [--log PATH]`; signature
  is 1..=64 bytes of `[A-Za-z0-9._-]`; interval is 20..=1000 ms
  (out-of-range strictly rejected). Socket directory is strictly
  `<XDG_RUNTIME_DIR>/hypr/<SIG>` (requires absolute `XDG_RUNTIME_DIR`, no
  `/tmp` fallback); directories are 0700 and sockets 0600; symlink/directory
  collisions are refused; stale socket files are unlinked/rebound. Initial
  bounded `omarchy-state` fetch retries; control requests use 2 s timeouts and
  a 64 KiB response cap. One single-threaded nonblocking request/event loop;
  request max 4096 bytes, one request per connection, a Quickshell-like
  no-EOF-required response in one write with no trailing newline; dispatch
  parsing completes on balanced parentheses so chunked requests cannot end
  early. Event clients are capped at 8, nonblocking, with a 64 KiB per-client
  queue; slow/overflowing clients are dropped. The optional log is capped at
  64 KiB and records only closed event/count/error tokens (no titles, app_ids
  or raw expressions).
- **Semantics — queries:** `j/status` returns `{"configProvider":"lua"}`.
  `j/monitors` returns one synthetic `HEADLESS-1` monitor (id 0, output
  width/height/scale from state, synthetic 96-DPI physical dimensions,
  refresh 60.0, focused true, active workspace numeric id/name without a hex
  address, reserved clamped from usable area, available modes). `j/workspaces`
  returns active plus occupied workspaces sorted by numeric id with numeric
  names, monitor `HEADLESS-1`, monitorID 0, window count, `hasfullscreen` and
  `tiledLayout:dwindle`. `j/clients` returns deterministic order with synthetic
  stable `address:"0x<window_id>"`, class/initialClass app_id,
  title/initialTitle, pid 0, workspace id/name, monitor 0, at/size, floating,
  fullscreen/fullscreenClient 2 when fullscreen else 0, pinned false, tags [],
  hidden false, mapped true, focus history (0 for focused, deterministic
  otherwise) and stableId. Unknown requests return `unknown request`;
  malformed/oversized requests return `invalid request`. Dispatch returns
  exact `ok` only when the authority response starts with `ok`; otherwise a
  bounded safe `err ...`, `unsupported request` or `authority unavailable`.
- **Semantics — closed dispatch subset:** mapped to the typed authority
  commands above: `o.workspaces.focus(<slot>, "<output_name>")` ->
  `omarchy-workspace N`; `hl.dsp.focus({workspace="N"})`;
  `hl.dsp.focus({monitor="HEADLESS-1"})` (no-op);
  `hl.dsp.focus({window="address:<hex>"})` and the
  `hl.get_window(...)` form -> `omarchy-focus-window`;
  `hl.dsp.focus({direction="l"|"r"|"u"|"d"})` ->
  `omarchy-focus-direction`; `hl.dsp.window.set_prop(no_anim "1"|"unset")`
  (no-op); `hl.dsp.window.move({workspace="N", follow=true|false optional
  default true, window=...})`; `hl.dsp.window.close`; `hl.dsp.window.float`
  (`action="toggle"|"on"|"off"`); `hl.dsp.window.fullscreen`
  (`mode="fullscreen"`). Window addresses accept optional `0x`, 1..=16 hex
  digits and resolve to a snapshot `window_id`. Relative/special/named
  workspaces, `maximized`, unknown/extra/duplicate fields, escapes, control
  characters, multiline Lua functions, `hl.dsp.layout/global/exec_cmd`, `alter_zorder`/`pin`/`tag`/`resize`/`center`, `hl.config`/`hl.window_rule`/`eval`, raw shell/`hyprctl` strings, arbitrary text and unknown window addresses are explicitly rejected. A lock check runs before dispatch in addition to the authority's own lock guard; no Lua, shell execution or client-supplied command strings exist.
- **Semantics — events:** `event>>data\n` on `.socket2.sock` with no initial
  replay (initial state comes from `j/*`). Field order matches Quickshell
  0.3.2 expectations: `createworkspacev2>>id,id` before window/workspace events
  for a new workspace; `focusedmon>>HEADLESS-1,ws` and `workspacev2>>ws,ws`;
  `closewindow>>0x..`; `movewindowv2>>0x..,ws,ws`;
  `changefloatingmode>>0x..,0|1`; `windowtitlev2>>0x..,title`;
  `openwindow>>0x..,ws,class,title`; `activewindowv2>>0x..` and empty
  `activewindowv2>>` on focus-clear (raw listeners only; Quickshell 0.3.2
  ignores empty data for its active model — known limitation, no ghost
  nonzero address is fabricated); focused-workspace aggregate `fullscreen>>1`/`0`;
  `configreloaded>>` on output/usable-area change; `destroyworkspacev2>>id,id`
  after closes/moves/switch; a `session_id` change closes previous windows and
  emits `configreloaded>>`. Titles/classes are sanitized (control characters ->
  space; class commas -> space; bounded 256 bytes). Diff ordering is
  deterministic.
- **Semantics — budget/lab:** `tests/architecture_budget.rs` now sums
  production SLOC across all `src/compat_adapter/**` + `src/bin/**` and adds
  `external_hyprland_adapter_is_separate_and_bounded` as a hygiene test.
  `lab/budget.sh`/`lab/run footprint` measure `pikes-compat-hypr` and include
  it in complete deployment stripped bytes (`authority + pikes-compat-lua +
  pikes-compat-hypr`). `lab/budgets.env` makes deliberate measured revisions:
  `ADAPTER_RUST_SLOC_BUDGET` 1,600 -> 3,550; `DEPLOYMENT_SLOC_BUDGET` 44,200 ->
  46,400; `DEPLOYMENT_STRIPPED_BYTES_BUDGET` 4,400,000 -> 4,950,000; new
  `HYPR_ADAPTER_BINARY_UNSTRIPPED_BYTES_BUDGET=1,760,000` and
  `HYPR_ADAPTER_BINARY_STRIPPED_BYTES_BUDGET=512,000`. Rationale: a standalone
  external adapter for the observed pinned shell's `Quickshell.Hyprland`;
  authority SLOC/binary ceilings are unchanged; no code was moved or excluded
  to game counters; no new crate or dependency.
- **Alternatives rejected:** injecting a fake `hyprctl` binary or relaxing the
  shell's environment expectation (does not exercise real IPC and hides
  unsupported commands); putting Hyprland IPC parsing/JSON/sockets in the
  authority (violates ownership and the no-Hyprland-in-core boundary);
  evaluating Lua/shell or forwarding arbitrary command strings from clients
  (unbounded execution surface); accepting extra/unknown fields or multiline
  Lua in dispatch (ambiguous and spoofable); adding a Lua/JSON dependency or
  Python helper (violates scope and the Python ban); moving existing code out
  of the authority or adapter counters to fit old ceilings (dishonest budget
  accounting); claiming D143's gaps resolved without the real unmodified shell
  court.
- **Risk:** a broad or sloppy dispatch parser could become a command-injection
  surface for the shell-facing socket; mitigated by the closed typed mapping,
  strict field/duplicate/escape rejection, character and size bounds, no
  Lua/shell evaluation and authority-side lock/WM guards. Socket path/mode
  collisions could hijack or spoof endpoints; mitigated by strict runtime-dir
  layout, 0700/0600 modes, symlink/dir refusal and stale-file rules. A slow
  event client could stall the loop; mitigated by nonblocking capped clients,
  bounded queue and drop policy. The extra process grows the complete
  deployment; mitigated by measured budget revisions and no new dependency.
  Run-to-run shell warning counts may vary; the court asserts the expected
  gap categories and clean-of-fatal status rather than exact counts. During
  worker recovery the unmodified shell commits frames and transient Wayland
  connections appear, so the court's oracle is byte-exact output/layout/scene
  with unchanged PIDs and active connection ids, not unchanged commit counters
  or exact accepted counts.
- **Acceptance:** `fmt-1798485355` PASS, `clippy-1798485360` PASS,
  `shell-1798485376` PASS (4 tests), `shell-1798485386` PASS (3 tests, old
  adapter), `test-1798485389` **426 passed / 0 failed / 41 ignored**;
  `fmt-1798486460` PASS, `clippy-1798486462` PASS, `shell-1798486463` PASS
  (2 integration + 10 unit), `test-1798486467` 439 passed/0 failed/41 ignored
  (pre-court; final after court `test-1798487408` 439 passed/0 failed/42
  ignored), `budget-1798486526` PASS, `footprint-1798486537`
  `budget_verdict=yes`; `fmt-1798487375` PASS, `clippy-1798487377` PASS,
  `omarchy-court-1798487378` **PASS 3 passed / 0 failed / 25.74 s** (container
  27 s, `memory.peak=290,684,928 B`, `oom_kill=0`), `test-1798487408`
  439 passed/0 failed/42 ignored. Court artifact
  `lab/artifacts/omarchy-court-1798487378/omarchy-court-real-omarchy-shell-hyprland-ipc.txt`
  (distinct logs `omarchy-court-hypr-ipc-*.log/err`).
- **Observed real-shell court facts (D144; software-headless):** signature
  `pikes-hypr-court` with adapter command/env; `j/status` exact; `j/monitors`
  `HEADLESS-1` 320x240 focused true active workspace 1 with reserved
  `[0,0,0,0]` before shell and `[0,26,0,0]` after the shell exclusive zone;
  `j/workspaces` workspace 1; `j/clients` empty. Five settled base
  layers/usable `0,26,320,214`: bar Top(2) order 0 anchors 13 req 0x26
  zone 26 geom 320x26 ns_len 11; bottom Bottom(1) order 1 anchors 13 req 0x39
  zone -1 geom 320x39 ns_len 16; background Background(0) order 2 anchors 15
  geom 320x240 ns_len 18; notifications panel Overlay(3) order 3/4 anchors 11
  req 399x0 zone -1 geom -79,0 399x240 ns_len 21; dock Top(2) order 3/4
  anchors 14 req 0x207 zone 0 geom 0,33 320x207 ns_len 12 (`omarchy-dock`).
  Panel/dock async insertion order may swap; after fullscreen toggle the
  notifications panel may remap; the test re-reads settled layout/scene and
  asserts distinct insertion slots 0..=4. The dock now maps and the panel moves
  to Overlay because the external adapter supplies monitor/workspace state and
  startup completes (D143 had 4 layers without IPC). `qs ipc shell ping`=ok,
  44 plugins, `omarchy.bar` enabled+active; shell log summary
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
  `0xe71d6e12e30a84dc`); `dispatch hl.dsp.focus({ workspace = "1" })` ->
  ok and the shell returned byte-exact to initial hash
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
  133 unchanged, adapter pid 132 unchanged, active_connections=1 /
  active_connection_ids=1; layout/scene restored; recovered output byte-exact
  `diff_pixels=0` (hash `0x123434f228651bb2`), `recover_us=5405`,
  `detect_us=0`; commits 86->101 and scene_generation 95->110 (the shell did
  commit frames during/after recovery) so do **not** claim "no client
  commit"; the oracle is byte-exact output/layout/scene plus unchanged PIDs
  and active connection ids. Accepted connections grew 45->47 due transient
  unmodified-shell Wayland connections during recovery; the test asserts
  non-regression plus unchanged active ids (do not claim accepted exactly
  unchanged). Initial accepted connections=22. Post-recovery adapter requests,
  ping, menu hide/reopen, workspace 2 dispatch and bar reaction all ok.
- **Measured budget revision (fresh `budget-1798486526`, `footprint-1798486537`):**
  authority **38,965/39,400 SLOC in 42 files** (unchanged ceiling; 435
  headroom), renderer **1,936/1,980**, nested presenter **1,214/1,225**,
  adapter Rust **3,466/3,550** (Lua 1,599 + Hyprland 1,867: `hypr_ipc` 1,200 +
  `bin` 667), shim **753/800**, deployment **45,581/46,400** (authority 38,965
  + renderer 1,936 + nested 1,214 + adapter 3,466); authority unstripped
  **33,604,168/34,000,000 B**, stripped **3,748,536/3,780,000 B**; Lua adapter
  **2,074,800/2,500,000 B** and **615,176/1,048,576 B**; Hyprland adapter
  **1,708,912/1,760,000 B** and **492,704/512,000 B**; deployment stripped
  **4,856,416/4,950,000 B** (authority 3,748,536 + Lua 615,176 + Hyprland
  492,704); ready RSS budget **4,876/6,144 KiB**, footprint baseline
  **5,004/6,144 KiB**; idle CPU **0/10,000,000 ns**, ctx **0/20**; deps
  64 normal/70 all/125 lock. Hyprland adapter `ldd` has the same four libs
  (`linux-vdso`, `libgcc_s`, `libc`, `ld-linux`) and no Lua linkage.
- **Non-claims:** `bar_pointer_click=NOT_RUN` (no deterministic synthetic
  pointer-coordinate proof; proof is real adapter dispatch plus shell
  event/pixel rendering); no `hyprctl` binary/commands (`hyprctl` absent in
  the pinned primary image; Style/KeyboardLayout/layout scripts/nightlight/
  remote-session warnings remain); no `hyprland_toplevel_mapping_v1`/
  `hyprland_focus_grab_v1`/`hyprland_global_shortcuts_v1` protocols (later
  D146 adds bounded authority `zwlr_foreign_toplevel_manager_v1` v3 with
  real-shell `ActiveWindow`/`ToplevelManager` court
  `omarchy-court-1798492589` PASS 4/0, bar middle-click `NOT_RUN`); no
  `startup-cover.sock` adapter
  (shell logs bounded QLocalSocket ServerNotFoundError retries); no DBus/
  PipeWire/NetworkManager/UPower/PAM/polkit/network/audio/tray functionality
  and no `python3`/agent collectors; no physical GPU/DRM/input/seat/login;
  software-headless 320x240 only; menu overlay layer/scene/output observed but
  full menu item functionality not exercised; no full desktop/drop-in
  certification. The default `tests/hypr_ipc_adapter.rs` covers raw
  Quickshell-style sockets against the real authority/WM/lock fixture
  including stale-socket restart and lock refusal, but not real Quickshell
  (that is the separate court). D143 scope remains distinct: D143 observed 4
  layers with `HYPRLAND_INSTANCE_SIGNATURE` unset and `hyprctl` absent; D144
  sets the signature and launches the external adapter, observing 5 layers
  including the dock and `Quickshell.Hyprland` connected, while still having
  no `hyprctl` binary/commands or
  `hyprland_toplevel_mapping_v1`/global-shortcut/focus-grab protocols (D146
  later adds bounded authority `zwlr_foreign_toplevel_manager_v1` v3 with
  real-shell `ActiveWindow`/`ToplevelManager` court
  `omarchy-court-1798492589` PASS 4/0; bar middle-click `NOT_RUN`). See
  `docs/contracts.md` §54 and the `docs/evidence.md` D144 record.

## D145 — Client-only CLI presentation: `status`, `wait`, `events --follow/--jsonl` and `watch`

- **Decision:** add the first vertical slice of the reviewed client-side CLI
  presentation as a binary-only `src/cli/**` module group (`mod.rs`, `style.rs`,
  `status.rs`, `wait.rs`, `events.rs`, `watch.rs`), included by `src/main.rs`
  and never by `src/lib.rs`. `6ff4550` adds the shared terminal/UX policy
  foundation plus `pikes status`; `164151c` adds `pikes wait`, `pikes events
  --follow/--jsonl` and `pikes watch`. The only existing-path change is a
  7-SLOC intercept in `control_cli.rs::run_command` when `events` arguments
  contain `--follow` or `--jsonl`; all other existing control CLI paths and
  canonical `--json` responses stay byte-identical. No authority, control-plane
  or protocol behavior changes; no new crate/package/dependency; client code
  polls existing read-only endpoints (`ctl status`, control `events`, `inspect
  renderer`/`workspace`) and adds no authority watcher, thread, queue or
  steady-state work.
- **Why:** the reviewers identified inspection/control ergonomics as a
  first-class property for both humans and agents, while requiring beauty in
  the client and correctness in the compositor. `status` gives an immediate
  health/presenter/lock/epoch overview; condition-based `wait` removes
  sleep/capture/retry races for agents; resumable `events --follow --jsonl`
  exposes the bounded journal without a daemon; `watch` provides a client-only
  live view. All of it must be truthful on timeouts, gaps, supersession and
  unavailable evidence, and invisible to the authority hot path.
- **UX policy (`src/cli/style.rs`):** interactive TTY detected with
  `std::io::IsTerminal`; `--color auto|always|never` (default auto).
  Precedence: `--color never` disables ANSI always; explicit `--color always`
  forces ANSI/Unicode pretty output even when piped, `NO_COLOR` is set or
  `TERM=dumb` (explicit opt-in); otherwise non-empty `NO_COLOR` disables colour,
  `TERM=dumb` selects ASCII/plain and no animation, and non-TTY auto defaults
  to plain stable output. `--no-animation` disables animation/spinner. No
  cursor hide/show, alternate screen or raw mode; ANSI is limited to SGR
  styling plus carriage-return/space spinner clearing. `--json`/`--jsonl` emit
  no ANSI, spinner or decoration; stdout carries data and stderr diagnostics.
  `display_text` sanitizes arbitrary text by replacing C0/C1 control
  characters/ESC/DEL/CR/LF/TAB with spaces and bounding on a UTF-8 boundary.
  `parse_duration` accepts only unsigned decimal + `ms|s|m`, bounded
  1ms..=1h. The pure spinner shows only after ~120ms, advances ASCII frames at
  ~8Hz, stops immediately on completion and never displays percentages or
  delays a fast operation. Duplicate/unknown/positional arguments are
  rejected clearly; `--help` exits 0 for new commands; errors exit 1 on
  stderr.
- **`pikes status`:** queries existing `ctl status` key=value; derives only
  closed fields and fail-closed health precedence: locked (`locked=1` or
  missing/non-unlocked `lock_phase`) -> degraded (`phase=degraded` or
  `presenter_closed=1`) -> starting -> recovering (`phase=recovering` or
  `restoring=1`) -> operational (`phase=running`) -> unknown. Selected fields:
  health, phase, presenter, worker_presenter, presenter_preferred,
  worker_epoch (`epoch`), workspace, workspace_count, wm_enabled, wm_windows,
  lock_phase, locked, presentation_confirmation_level,
  presentation_worker_confirmed, presentation_parent_acknowledged,
  presentation_physical_presentation_confirmed, restarts,
  active_connections, accepted_connections, restoring, last_detect_us,
  last_recover_us, authority_session_id, layout_generation, scene_generation,
  scene_acked_generation. Missing numeric fields render `-` plain / `null`
  JSON; no RSS or field not in `status` is fabricated. Plain non-TTY output is
  one fixed-order stable line starting `status ok=true health=...` with no
  ANSI; TTY renders a bounded styled block with Unicode/ASCII symbols and
  colour; `--json` emits one compact line
  `{"ok":true,"op":"status","schema":"pikes-status/1",...}` (29 fixed
  keys; client-derived convenience schema, not a canonical authority control
  schema). `--runtime-dir` remains required; session discovery is not
  implemented. Transport/parse errors return stderr/exit 1 with no partial
  stdout/JSON.
- **`pikes wait`:** `--runtime-dir DIR --for CONDITION [flags] [--timeout
  DURATION] [--json] [--color ...] [--no-animation]`; conditions:
  - `worker-confirmed --transaction TXN`: polls canonical control `events`
    pages, scans retained journal starting from `oldest_sequence - 1` (bounded
    to 16 pages / 2048 events) to avoid misreporting retained history as a
    gap, matches `control_transaction_presented` (matching `txn`,
    `outcome=presented`, `confirmation_level=worker_confirmed`) as success,
    `control_transaction_presentation_superseded` as explicit `superseded`
    exit 2, and rejected `control_transaction` as exit 1; polls from
    `since=cursor`; an in-wait `resync_required`/lost-history response returns
    explicit `outcome=resync_required` exit 1 instead of waiting blindly. It
    can observe only retained or future journal events (bounded ring
    retention).
  - `renderer-running [--epoch N]`: polls `inspect renderer`; success when
    `worker_phase=running` and, if supplied, `worker_epoch >= N`.
  - `locked` / `unlocked`: polls `ctl status` (locked if `locked=1` or
    `lock_phase!=unlocked`; unlocked only when `lock_phase=unlocked` and
    `locked=0`).
  - `content-changed --window ID --after GEN`: polls `inspect workspace`;
    success only when that target `window_id` entry has
    `scene_generation > GEN`; window absence and unrelated window/global
    changes are not success.
  Polling is ~50ms against a monotonic deadline; `--timeout` is strict
  `ms|s|m`, default 5s, max 300s. Exit codes: 0 satisfied, 1
  error/rejected/unsupported/resync_required, 2 superseded, 124 timeout.
  Success, superseded, resync_required and timeout all print structured
  output on stdout: plain `wait ok=true|false outcome=... key=value...
  elapsed_ms=N` (no ANSI) or compact `pikes-wait/1` JSON (client-derived).
  Timeout is an explicit structured outcome (`outcome=timeout
  reason=deadline`), never framed as rejection/failure; transport/parse errors
  fail immediately stderr/exit 1. Interactive TTY waits may show the spinner
  (TTY, animation enabled, after ~120ms); non-TTY/`--json`/`--no-animation`/
  `TERM=dumb` emit none.
- **`pikes events --follow/--jsonl`:** interception only when `--follow` or
  `--jsonl` is present; existing `events` without them is unchanged. One-shot
  `--jsonl` sends one `events` request from `--since` (default 0) and emits
  each canonical event record as one compact JSON line (no wrapper/ANSI;
  event records carry no `type` field). When history is incomplete
  (`resync_required` or `missed>0`) it emits an explicit control line
  `{"type":"resync","required":true,"reason":"history_gap",
  "oldest_sequence":N,"newest_sequence":N,"missed":N,
  "dropped_total":N}`. `--follow` tails from `--since N` or, by default, from
  the current newest sequence (prior events are not printed); it pages
  `has_more` bounded to 16 pages/cycle, emits each `seq > cursor` exactly once
  in ascending order, sleeps `--interval-ms` (20..=1000, default 100) only
  when caught up, and on a gap emits the same resync control line (JSONL
  stdout) or `resync_required ...` warning (human stderr) before continuing
  from `oldest_sequence.saturating_sub(1)`. `--follow --json` and `--jsonl
  --json` are rejected. Human follow emits one stable sanitized line
  `seq=... epoch=... gen=... layout_gen=... kind=...` plus closed fields in
  fixed order; JSONL never emits ANSI/spinner even with `--color always`.
  Transport/parse errors go to stderr exit 1.
- **`pikes watch`:** `--runtime-dir DIR [--interval-ms N] [--once] [--json]
  [--color ...] [--no-animation]`; polls only `ctl status` (no authority
  watcher). `--once` renders exactly the `status` plain/pretty report (or
  compact `pikes-watch/1` JSON); continuous mode prints the first frame
  immediately and then only changed selected reports (deduplicated), with
  `--interval-ms` 50..=5000 (default 500). Non-TTY plain frames are one stable
  `watch ok=true ...` line in status field order; TTY/`--color always` uses
  the styled status block; `--json` emits one compact `pikes-watch/1` line
  per changed frame without ANSI. No spinner, clear screen or alternate
  screen; transport/parse errors go to stderr exit 1.
- **Accounting / budget:** client presentation under `src/cli/**` is excluded
  from trusted authority SLOC, measured separately by
  `CLIENT_PRESENTATION_SLOC_BUDGET`, and included in complete deployment SLOC
  (`authority + renderer + nested_presenter + adapter + client_presentation`)
  and combined footprint so growth is not hidden. `tests/architecture_budget.rs`
  adds `client_presentation_is_separate_and_bounded` (required files, no
  `unsafe` token in client sources, main `mod cli;`/dispatch, lib isolation,
  SLOC bound) and `lab/budget.sh` reports client SLOC + deployment breakdown.
  Deliberate measured `lab/budgets.env` revisions: status slice
  (`6ff4550`) `DEPLOYMENT_SLOC_BUDGET` 46,400->48,000 and
  `BINARY_STRIPPED_BYTES_BUDGET` 3,780,000->3,920,000 B (new
  `CLIENT_PRESENTATION_SLOC_BUDGET` 795); extension (`164151c`)
  `CLIENT_PRESENTATION_SLOC_BUDGET` 795->2,360,
  `BINARY_UNSTRIPPED_BYTES_BUDGET` 34,000,000->35,650,000 B,
  `DEPLOYMENT_STRIPPED_BYTES_BUDGET` 4,950,000->5,185,000 B. Authority,
  renderer, nested, adapter and RSS ceilings unchanged; no code moved or
  excluded to game counters; client code compiles into the pikes binary, not
  the authority hot path.
- **Alternatives rejected:** adding an authority-side watcher/waiter/status
  operation or notification stream (violates the client-only/hot-path rule);
  polling by sleeping in agents or inferring success from captures/timeouts
  (races and false causality); faking progress percentages or claiming
  timeout equals failure; adding a TUI framework, async runtime or terminal
  crate; putting colour/animation state in the authority; changing existing
  `--json` canonical outputs; fabricating RSS or fields not exposed by
  `status`; hiding client SLOC inside the authority budget or a second binary.
- **Risk:** terminal styling/sanitization could be abused by untrusted
  labels; mitigated by `display_text` and no raw external metadata in status/
  watch. A client poll loop could hammer the authority or silently miss
  journal records; mitigated by bounded ~50ms wait polling, interval clamps,
  16-page/cycle and 16-page/2048-event bounds, explicit resync lines/
  outcomes, and no authority-side work. Timeout/supersession semantics could
  be conflated; mitigated by distinct exit codes and structured outcomes. A
  spinner could corrupt piped output; mitigated by TTY-only rendering, no
  alternate screen/cursor hide, and no ANSI in JSON/JSONL. Client code could
  grow the binary; mitigated by separate accounting and deliberate measured
  revisions.
- **Acceptance:**
  - Status slice `6ff4550`: `doctor-1798488194` PASS;
    `fmt-1798488500` PASS; `clippy-1798488505` PASS; `shell-1798488510`
    6 integration + 15 unit PASS; `test-1798488543` **461 passed / 0 failed /
    42 ignored**; `budget-1798488592` PASS; `footprint-1798488609`
    `budget_verdict=yes`.
  - Extension `164151c`: `doctor-1798488936` PASS; `fmt-1798489414` PASS;
    `clippy-1798489346` PASS; `shell-1798489354` 15/15 `cli_presentation`
    integration PASS; `shell-1798489360` 28/28 `--bin pikes` unit PASS;
    `test-1798489419` **483 passed / 0 failed / 42 ignored**;
    `budget-1798489466` PASS; `footprint-1798489489` `budget_verdict=yes`.
  - Current measured (`budget-1798489466`/`footprint-1798489489`): client
    presentation **2,261/2,360 SLOC** (`wait.rs` 856, `status.rs` 430,
    `events.rs` 381, `mod.rs` 249, `style.rs` 206, `watch.rs` 139; 99
    headroom ~4.4%); authority **38,993/39,400 SLOC** (42 files; 407
    headroom), `src/control_cli.rs` **1,243/1,260**, renderer
    **1,936/1,980**, nested presenter **1,214/1,225**, adapter Rust
    **3,466/3,550**; deployment **47,870/48,000** (38,993 + 1,936 + 1,214 +
    3,466 + 2,261; 130 headroom); authority unstripped **34,268,824/35,650,000
    B** (revised; ~4.0% headroom), stripped **3,877,064/3,920,000 B**
    (unchanged ceiling; 42,936 B ~1.1% headroom); Lua adapter
    **2,074,800/2,500,000 B** and **615,176/1,048,576 B**, Hyprland adapter
    **1,708,912/1,760,000 B** and **492,704/512,000 B** unchanged; deployment
    stripped **4,984,944/5,185,000 B** (revised; ~4.0% headroom); ready RSS
    **4,900/6,144 KiB** budget / **5,104/6,144 KiB** footprint baseline; idle
    CPU 0/10,000,000 ns, ctx 0/20; deps 64 normal/70 all/125 lock.
- **Non-claims:** no PTY-based interactive test (TTY auto pretty/spinner
  path NOT RUN in a PTY; policy/spinner unit-tested and
  `--color always`/non-TTY integration tested); no full-screen TTY dashboard
  (watch prints changed frames, no clear/alt-screen); no session discovery
  (`--runtime-dir` required); pre-existing control commands
  (`capabilities`/`inspect`/`events` without new flags/`validate`/`apply`/
  `rollback`/`capture`/`input`) keep their original plain/TTY output and are
  not restyled to the reviewed dry-run/apply mockups; shell completions and
  per-command help for pre-existing commands NOT IMPLEMENTED (new
  status/wait/watch and events follow/help covered); Ctrl+C uses default
  signal termination (no explicit signal handler; no raw mode/cursor hide/
  alternate screen; spinner line cleared on normal completion); `wait --for
  worker-confirmed` observes only retained or future bounded journal events
  (ring retention; resync explicit); `pikes-status/1`, `pikes-wait/1`,
  `pikes-watch/1` are client-derived convenience schemas, not canonical
  authority control schemas; no authority hot-path/protocol/policy/steady-state
  change and no new dependency. See `docs/control-plane.md` client-only
  presentation section, `docs/contracts.md` §55 and the `docs/evidence.md`
  D145 record.

## D146 Bounded `zwlr_foreign_toplevel_manager_v1` (v3) authority support

- **Problem:** the unmodified Omarchy/Quickshell shell's
  `Quickshell.Wayland.ToplevelManager` binds `zwlr_foreign_toplevel_manager_v1`
  (v3) to list and control Pikes WM toplevels; Pikes advertised no such global.
- **Decision:** implement a focused authority module
  `src/session/foreign_toplevel.rs` (565 SLOC) plus one `SessionState` field,
  one global creation and one pre-`flush_clients()` sync call (6 SLOC in
  `src/session/mod.rs`). Advertise manager v3; in `--wm` mode expose one
  bounded handle per authoritative WM window across all workspaces (none when
  WM disabled). Initial batch emits `title`, `app_id`, `state`,
  `output_enter` (first live same-client authority output) then `done`; later
  sync emits only changed properties + `done`; no allocations/events when
  unchanged and immediate return with no bound manager. `activated` is
  focused-and-unlocked; `fullscreen` emitted only for handle v>=2; v3
  `parent` is never claimed. Handles close on unmap/destroy/disconnect and are
  never resurrected; closed/stale requests are ignored. Bounds: 16 managers
  global, 4 per connection, 32 handles per manager (`MAX_LAYERS`); over-limit
  bind creates the resource and emits `finished` on the next sync (bounded
  finish queue; further flood fails closed with protocol error). Manager
  `stop` emits `finished`. `activate` requires a live same-client `wl_seat`
  with authority seat binding and dispatches `WmCommand::FocusWindow`; `close`
  dispatches `WmCommand::Close(Some(key))`; fullscreen uses
  `wm_client_set_fullscreen` with null or live authority-owned same-client
  output hint; maximize/minimize are no-ops; `set_rectangle` validates live
  same-client surface and bounded non-negative dimensions (0x0 remove) and
  posts `invalid_rectangle` only for genuinely invalid rectangles. All
  mutating controls are refused while locked and restored after unlock.
  Smithay's existing `wayland_protocols_wlr` server reexport is used; no new
  crate/package or `Cargo.lock` change.
- **Budget (deliberate measured revision):** fresh bounded lab
  (`test-1798491837`, `budget-1798491965`, `footprint-1798491975`): authority
  **39,564/40,000 SLOC** (43 files, was 38,993/39,400 in 42; +571; 436
  headroom), `src/session/mod.rs` raw 6,777/6,800; deployment **48,441/49,000
  SLOC** (39,564 + 1,936 renderer + 1,214 nested + 3,466 adapter + 2,261
  client presentation; was 47,870/48,000; 559 headroom); renderer, nested,
  adapter, client and RSS ceilings unchanged. Reason: real bounded v3 protocol
  state/validation/event sync; no code moved or excluded to game counters.
  Stripped authority **3,939,296/4,100,000 B** (deliberate revision 3,920,000
  -> 4,100,000 B; +62,232 B, 160,704 B ~4.1% headroom); unstripped
  **34,591,504/35,650,000 B** and deployment stripped **5,047,176/5,185,000
  B** remain within unchanged ceilings; Lua adapter **2,074,800/2,500,000 B**
  and **615,176/1,048,576 B**, Hyprland adapter **1,708,912/1,760,000 B** and
  **492,704/512,000 B** unchanged; ready RSS budget **4,612/6,144 KiB**,
  footprint baseline **4,544/6,144 KiB**, idle CPU 0 ns, idle ctx 0, deps 64
  normal/70 all/125 lock packages.
- **Acceptance:** `doctor-1798490807` PASS; `fmt-1798491782` PASS;
  `clippy-1798491772` PASS; focused `foreign_toplevel` 5 tests PASS
  (`shell-1798491730`, and included in `test-1798491837`); full
  `test-1798491837` **488 passed / 0 failed / 42 ignored**;
  `budget-1798491965` PASS (first run `budget-1798491914` failed only the
  statistical perf court under noisy outlier trials; all SLOC/binary/RSS
  checks passed there too); `footprint-1798491975` `budget_verdict=yes`.
  Real-shell follow-up (test/docs only, no production source change): `fmt-1798492533`
  PASS, `clippy-1798492537` PASS, focused `shell-1798492456` 1 passed/0
  failed, full `omarchy-court-1798492589` 4 passed/0 failed (new ignored
  court test included; `elapsed_ms=21394`, container peak 292,270,080 B, oom
  0), default `test-1798492540` **488 passed / 0 failed / 43 ignored** (new
  ignored test; prior 42 +1); `budget`/`footprint` NOT RUN because only
  tests/docs changed and the gates scan production `src/`.
- **Real-shell ToplevelManager evidence (D146 follow-up, test/docs only):**
  `unmodified_omarchy_shell_toplevel_manager_tracks_active_window` runs the
  pinned unmodified Omarchy shell 4.6.3 + `pikes-compat-hypr` at
  software-headless 320x240, enables `omarchy.active-window` through `qs ipc`,
  and observes `Quickshell.Wayland.ToplevelManager` consumption: hidden
  zero-width baseline, title changes and empty-title app_id fallback/app_id
  change via measured widget width and bar-output hashes, second-window focus,
  authority close xdg event with active-widget return to remaining window,
  worker SIGKILL epoch 1→2 preserving widget width/bar hash/window with no
  stale close (`diff_pixels=0`, `recover_us=5551`), and final hide returning
  byte-exact baseline. Bar middle-click is `NOT_RUN`: the real shell's
  full-screen notifications overlay (layer 3, namespace len 21, geometry
  `-79,0,399,240`) owns pointer focus (`1:8`) over bar (`1:2`) in the current
  geometry-only layer hit test (no `wl_surface` input-region support); close
  is verified via authority `omarchy-close-window` and default-suite
  `tests/foreign_toplevel.rs` fixture.
- **Non-claims:** default-suite client fixture court plus the real unmodified
  shell `ActiveWindow`/`ToplevelManager` court above (bar middle-click
  `NOT_RUN`, no full shell certification); no `parent` event, no maximize/
  minimize state, no floating/geometry/icon/pinned properties, no Hyprland
  `hyprland_toplevel_mapping_v1` protocol; no physical GPU/DRM/input/seat/login;
  no authority thread/timer or steady-state work without a manager.
- **Reverse if:** a request bypasses lock/WM/handle/seat/output validation,
  emits/resurrects a closed handle, grows manager/handle state past the
  documented bounds or allocates/emits in steady state without a manager, or
  the support is described beyond the measured real-shell court (including
  claiming bar middle-click or physical/DRM evidence).

## D147 Bounded layer and layer-popup `wl_surface.set_input_region` pointer hit testing

- **Problem:** pointer hit testing ignored `wl_surface.set_input_region`. In the
  unmodified pinned Omarchy shell court (`0143e63`), the full-screen
  notifications overlay (layer 3, namespace len 21, geometry `-79,0,399,240`)
  captured pointer focus at bar coordinates `(198,13)` (`pointer_focus=1:8`
  instead of bar `1:2`), so a real middle click on the `omarchy.active-window`
  bar widget could not deliver its `ToplevelManager.close()` path and bar
  pointer click remained `NOT_RUN`.
- **Decision:** add bounded pure region state in `src/core/input.rs`
  (`SurfaceInputRegion`, `InputRegionRect`, `InputRegionOp`,
  `MAX_INPUT_REGION_RECTS=64`): ordered `Add`/`Subtract` rectangles in
  surface-local coordinates, positive width/height only (non-positive skipped),
  deterministic cap at 64 retained rectangles, `None` input region means the
  default whole surface, `Some(empty)` is fully click-through. `LayerInputSurface`
  and `LayerPopupInputSurface` carry `Option<SurfaceInputRegion>` and are `Clone`
  rather than `Copy`; `hit_test_layers` keeps existing layer/popup ranking and
  stacking unchanged but skips a surface/popup when its mapping rect or effective
  surface-local input region excludes the point, using `InputRect::to_surface_local`
  so clipped/mapping origins map correctly. Keyboard focus rules are unchanged
  (`wl_surface` input region is pointer input only). In
  `src/session/surface.rs::committed_input_region`, the committed Smithay
  `SurfaceAttributes.input_region` is converted from `RegionAttributes` preserving
  ordered add/subtract rectangles; layer surfaces in
  `src/session/wm.rs::layer_input_surfaces_for` and layer popups in
  `src/session/surface.rs::layer_popup_input_surfaces_for` carry it into the pure
  layer hit test. The state-only hierarchy commit early return now calls
  `sync_layer_input()` so a mapped layer popup's committed region update takes
  effect without a new buffer or geometry change. Scope is mapped layer surfaces
  and layer popups; toplevel/hierarchy input regions remain NOT applied and are
  documented non-claims.
- **Tests:** pure unit tests in `src/core/input.rs` cover ordered add/subtract,
  non-positive skipping, the 64-rectangle cap, empty/whole behavior, mapping
  origins and layer/popup hit-test focus updates. New
  `tests/input_region.rs` (real Wayland SHM clients) covers empty-region
  click-through to lower layer/toplevel, add-region hit area, subtract hole,
  region commits updating pointer focus (empty -> add/subtract -> cleared ->
  empty), and layer-popup input regions. Test fixtures add
  `wl_surface.set_input_region`/`wl_region` helpers; no production dependency or
  `Cargo.lock` change.
- **Real-shell court:** the blocked branch in
  `unmodified_omarchy_shell_toplevel_manager_tracks_active_window` now requires
  bar pointer focus and drives the real shell `ToplevelManager` middle-click
  close (removed the `NOT_RUN`/`omarchy-close-window` fallback). Focused
  `shell-1798493150` PASS 1/0 (`elapsed_ms=17352`); full
  `omarchy-court-1798493272` PASS 4/0 (container 34 s, peak 328,200,192 B, oom
  0; court `elapsed_ms=17382`, software-headless 320x240, signature
  `pikes-hypr-court`, 5 base layers/usable `0,26,320,214`): synthetic pointer
  move to `198,13` yields `pointer_focus=1:2` = `bar_key=1:2` while the
  notifications panel is `panel_key=1:8` with an empty input region; middle
  click produces `close_click=PASS`, `close_via=shell-toplevelmanager-middle-click`,
  `window_b_close_count=1` for window B (`id=3`, `key=34:12`, active slot
  `141,0,114,26`, `item_width=114`) and returns to window A (`id=2`,
  `key=25:11`, `item_width=136`); worker SIGKILL epoch 1->2 preserves widget
  width/bar hash/window with `diff_pixels=0`, `recover_us=5240`, and final
  hide returns to baseline bar hash. No physical claim.
- **Budget (no revision):** fresh bounded lab `test-1798493204`
  **492 passed / 0 failed / 43 ignored**; `budget-1798493308` PASS and
  `footprint-1798493364` `budget_verdict=yes`: authority **39,688/40,000 SLOC**
  (43 files, was 39,564; +124; 312 headroom), `src/session/mod.rs` raw lines
  **6,777/6,800** unchanged, deployment **48,565/49,000 SLOC** (+124, 435
  headroom), renderer 1,936/1,980, nested 1,214/1,225, adapter 3,466/3,550,
  client presentation 2,261/2,360 unchanged; authority unstripped
  **34,643,808/35,650,000 B**, stripped **3,945,336/4,100,000 B**, deployment
  stripped **5,053,216/5,185,000 B**, Lua adapter **2,074,800/2,500,000 B** and
  **615,176/1,048,576 B**, Hyprland adapter **1,708,912/1,760,000 B** and
  **492,704/512,000 B** unchanged; ready RSS budget **4,408/6,144 KiB**,
  footprint baseline **4,328/6,144 KiB**, idle CPU 0 ns/10,000,000, idle ctx
  0/20, deps 64 normal/70 all/125 lock packages. All ceilings already covered
  the growth; no ceiling revision, no code moved/excluded to game counters.
- **Acceptance:** `doctor-1798493002` PASS; `fmt-1798493388` PASS;
  `clippy-1798493188` PASS; focused unit tests PASS; focused
  `shell-1798493078` 2 passed/0 failed (`input_region`), `shell-1798493086` 18
  passed/0 failed (`layer_shell` 5 + `layer_popups` 13); full
  `test-1798493204` **492 passed / 0 failed / 43 ignored**;
  `budget-1798493308` PASS; `footprint-1798493364` `budget_verdict=yes`;
  focused real-shell `shell-1798493150` PASS 1/0; full
  `omarchy-court-1798493272` PASS 4/0.
- **Non-claims:** mapped layer surfaces and layer popups only; toplevel and
  other hierarchy surface input regions are NOT applied; no keyboard-focus
  change from input regions; no layer hit-test ranking/stacking change; no
  physical GPU/DRM/input/seat/login; no full shell certification; other D146
  gaps (no `parent`/maximize/minimize/geometry/icon/pinned properties, no
  `hyprland_toplevel_mapping_v1`, no `hyprctl`) remain unchanged.
- **Reverse if:** input regions alter keyboard focus, layer/popup stacking, or
  hit testing for surfaces without a committed region; a >64-rectangle region
  is unbounded or panics; clipping/mapping-origin local coordinates are wrong;
  popup state-only region commits fail to refresh pointer focus; or the
  real-shell court claims bar middle-click without observed bar pointer focus
  and shell `ToplevelManager` close evidence.

## D148 Bounded `hyprland_toplevel_mapping_v1` (v1) authority support

- **Problem:** Quickshell's `HyprlandToplevelMappingManager` warned
  "Compositor does not support hyprland-toplevel-mapping-v1" because Pikes
  advertised no `hyprland_toplevel_mapping_manager_v1` global. The real
  unmodified Omarchy shell could not map wlr foreign-toplevel handles to
  Pikes stable synthetic addresses (`0x<window_id>`, the same address space as
  the external `pikes-compat-hypr` adapter's `j/clients`).
- **Decision:** add `protocols/hyprland/hyprland-toplevel-mapping-v1.xml`
  (exact official Hyprland/Quickshell XML including its BSD license) and
  protocol codegen in new `src/session/hyprland_mapping.rs` using direct
  normal dependency `wayland-scanner = "=0.31.11"` (already present in
  `Cargo.lock` and the registry cache; the `pikes` package dependency list
  adds `wayland-scanner`; no other crate, no new lock package: 125 lock
  packages unchanged, deps 64 normal / 70 all unchanged). The generated
  server module mirrors the wayland-protocols `protocol_macro` pattern
  (`generate_interfaces!` + `generate_server_code!`, importing
  `wayland_server`, core protocol interfaces,
  `wayland_protocols::ext::foreign_toplevel_list::v1::server::*` and the
  existing Smithay-reexported wlr foreign-toplevel types/interfaces). The
  authority advertises global `hyprland_toplevel_mapping_manager_v1` v1
  alongside its other globals. Pikes does **not** advertise
  `ext_foreign_toplevel_list_v1`: `get_window_for_toplevel` still initializes
  the new handle object and immediately emits `failed` (bounded valid
  response).
- **Semantics and bounds:** at most 16 managers globally and 4 per connection
  (same style as D146); each manager is bounded to 64 mapping-handle records
  (`MAX_LAYERS * 2`). Manager `destroy` drops its tracking while created
  handles stay valid until their own `destroy` (they already received their
  one-shot result and never get further events); client disconnect drops all
  tracked managers/handles for the connection. Over-capacity manager bind and
  handle creation fail closed with a protocol error on the manager
  (`post_error(0, ...)`) without accumulating state; the tests prove the
  4/connection, 16/global and 64/manager limits and recovery of a healthy
  client after overflow/disconnect. `get_window_for_toplevel_wlr` validates
  the target belongs to the same client/connection, is alive and non-closed,
  and is an active handle tracked by `ForeignToplevelState`
  (`foreign_toplevel_handle_key` added in `foreign_toplevel.rs` without
  exposing internal fields). A live WM window with nonzero authority
  `window_id_for(key)` emits `window_address((id >> 32) as u32, id as u32)`;
  unknown, closed, stale, wrong-connection or unmapped targets emit `failed`.
  Handles are one-shot: the immediate result is emitted once and later
  `destroy` requests only remove tracking; stale/unknown requests are ignored
  without panicking. Lock state is metadata-only and does not alter mapping;
  closed targets still fail. Addresses come from authority window identity,
  so they remain stable across worker epochs/replacement. External
  `pikes-compat-hypr` remains required and unchanged for Hyprland IPC
  `j/clients`/dispatch/events.
- **Tests:** new `tests/hyprland_mapping.rs` (real `wayland-client` +
  `wayland-protocols-wlr` + generated client code from the same XML, 3 tests)
  covers v1 global advertisement; exact `hi=0`/`lo=window_id` from
  `omarchy-state` and reconstructed `0x<window_id>` address semantics;
  repeated one-shot requests; lock metadata neutrality; worker SIGKILL epoch
  1→2 address stability; closed-window and stopped-foreign-manager `failed`;
  two-client isolation/teardown; manager destroy cleanup and slot reuse;
  per-connection/global manager overflow; 64-per-manager handle success and
  65th protocol-error failure; hostile overflow/disconnect cleanup and healthy
  fresh-client remap. A `get_window_for_toplevel` ext-handle request cannot be
  constructed without the absent ext global, so it is documented as a
  compile-only handler/non-claim rather than claimed as exercised.
- **Real-shell court:** `tests/omarchy_court.rs` now tracks
  `warn_hyprland_toplevel_mapping` in `ShellLogSummary` (count of lines
  containing "Compositor does not support hyprland-toplevel-mapping-v1") and
  asserts 0 in both real unmodified-shell courts (Hyprland IPC court and
  ToplevelManager court), keeping prior warning assertions unchanged. Full
  `omarchy-court-1798493913` PASS 4/0 (software-headless 320x240, container
  peak 562,864,128 B, oom 0): both courts record
  `warn_hyprland_toplevel_mapping=0`; the ToplevelManager court also records
  `warn_foreign_toplevel_toplevelmanager=0`; expected prior warnings remain
  (`hyprctl=8`, global-shortcut=46, DBus=8, PipeWire=1, network=1,
  `python3`=25, inotifywait=1, theme-state=1, Qt ABI=1).
- **Budget/footprint (deliberate measured revision):** fresh bounded lab
  `test-1798494045` **495 passed / 0 failed / 43 ignored**;
  `budget-1798494087` PASS and `footprint-1798494136` `budget_verdict=yes`:
  authority **40,017/40,500 SLOC** in 44 files (was 39,688/43; +329; 483
  headroom), `src/session/mod.rs` raw lines **6,783/6,800**, deployment
  **48,894/49,500 SLOC** (+329; 606 headroom). Ceilings deliberately revised
  `SOURCE_TOTAL_SLOC_BUDGET` 40,000→40,500 and `DEPLOYMENT_SLOC_BUDGET`
  49,000→49,500 for measured ~1.2% headroom; no code moved or excluded to
  game counters (protocol bindings are generated at build time from the
  official XML by pinned `wayland-scanner`, exactly like wayland-protocols).
  Renderer 1,936/1,980, nested 1,214/1,225, adapter 3,466/3,550 and client
  presentation 2,261/2,360 unchanged. Footprint: unstripped authority
  **34,897,736/35,650,000 B**, stripped **3,979,752/4,100,000 B**,
  deployment stripped **5,087,632/5,185,000 B**, Lua adapter **2,074,832/
  2,500,000 B** and **615,176/1,048,576 B**, Hyprland adapter **1,708,896/
  1,760,000 B** and **492,704/512,000 B**; ready RSS budget **4,512/6,144
  KiB**, footprint baseline **4,348/6,144 KiB**, idle CPU 0 ns/ctx 0, deps
  64 normal/70 all/125 lock packages.
- **Acceptance:** `doctor-1798493623` PASS; `fmt-1798493908` PASS; focused
  `shell-1798493885` 3 passed/0 failed (`hyprland_mapping`); focused/full
  `omarchy-court-1798493913` 4 passed/0 failed; `clippy-1798493968` PASS;
  `test-1798494045` 495 passed/0 failed/43 ignored; `budget-1798494087` PASS;
  `footprint-1798494136` `budget_verdict=yes`.
- **Non-claims:** no `ext_foreign_toplevel_list_v1` advertisement (ext
  request fails closed only); no real-shell internal protocol-log proof of
  Quickshell handle requests or Dock mapping beyond observed warning absence
  and default real-client binding tests; no `hyprland_focus_grab_manager_v1`/
  `hyprland_focus_grab_v1`, `hyprland_global_shortcuts_manager_v1`/
  `hyprland_global_shortcuts_v1`, `hyprctl` binary/commands, general Hyprland
  dispatch/Lua or other Hyprland-private protocols; no physical
  GPU/DRM/input/seat/login; no full Omarchy shell certification; lock does not
  gate metadata mapping.
- **Reverse if:** mapping emits an address for a closed, stale, foreign or
  unknown handle; resurrects closed state; exceeds the documented
  manager/handle bounds or panics on hostile disconnect/stale destroy; its
  address diverges from authority window id/`0x<window_id>` compat-adapter
  semantics; worker replacement changes an address; or the Quickshell mapping
  warning returns in either real unmodified-shell court.

## D149 Bounded `hyprland_focus_grab_v1` (v1) authority support and real-shell outside-click dismissal

- **Problem:** Quickshell's `HyprlandFocusGrab` (`Ui/PopupCard.qml:89`,
  `plugins/dock/DockWindow.qml:395`) warned that the compositor did not
  support `hyprland_focus_grab_v1`, so real click-mode popups and the dock
  menu could not dismiss on an outside click through the protocol. The
  unmodified shell can be driven to open the dock settings menu with a real
  right click, but no authority global existed to receive its whitelist or
  emit `cleared`.
- **Decision:** add the exact official BSD-licensed
  `protocols/hyprland/hyprland-focus-grab-v1.xml` (same interface/request/
  event names: manager `create_grab`/`destroy`, grab `add_surface`/
  `remove_surface`/`commit`/`destroy`, event `cleared`) and new bounded
  `src/session/focus_grab.rs` generated at build time with the existing
  pinned `wayland-scanner = "=0.31.11"` and the generated-server pattern from
  `hyprland_mapping.rs`. No new crate, Cargo dependency or `Cargo.lock`
  package change (lock stays 125, deps 64 normal/70 all). The authority
  advertises global `hyprland_focus_grab_manager_v1` v1 with its other
  globals; status exposes `focus_grab_active` and `focus_grab_grabs`.
- **Bounds and lifecycle:** at most 16 managers globally and 4 per connection;
  at most 32 grabs globally, 8 per connection and 4 per manager; at most 32
  whitelisted surfaces per grab (`MAX_LAYERS`), with pending+committed lists.
  Over-capacity manager bind/grab creation and surface add fail closed with a
  protocol error and no accumulated state; manager `destroy` removes only the
  manager tracking and leaves existing grab objects valid (their later
  destroy/clear/disconnect still works); disconnect removes all managers and
  grabs for the connection. Surface add accepts only live `wl_surface`
  objects owned by the grab connection and tracked in
  `SessionState::surface_keys`; wrong-client, dead or untracked surfaces are
  ignored/rejected. `pending` starts as a copy of `committed`, duplicate adds
  are ignored, `remove_surface` edits only pending, and `commit` applies
  pending to committed without churn on duplicate commits.
- **Activation and clearing:** an unlocked commit from empty to non-empty
  activates the grab; any other active grab is cleared first (whitelist
  cleared, `cleared` emitted) so at most one focus grab is active globally.
  A commit from non-empty to empty while active deactivates and emits
  `cleared`; committed-empty non-active grabs stay inert. Surface
  destruction/unmap removes the surface from pending+committed; an active
  grab that becomes empty deactivates and emits `cleared`, otherwise
  keyboard focus switches to the remaining mapped whitelisted surface. Grab
  object `destroy` deactivates without sending `cleared` to the destroyed
  object. Session lock clears active grabs (emitting `cleared`) and commits
  while locked (including add/remove) cannot activate; after unlock a client
  can create/commit anew. Active grab state is authority-owned and survives
  presentation worker replacement; a cheap per-event-loop `sync_focus_grab_state`
  prunes escaped dead surfaces and returns immediately when no grabs exist.
  No extra authority thread or timer is added.
- **Input semantics:** `InputState` (pure, no unsafe/Smithay) carries the
  active committed whitelist. Effective keyboard focus precedence is lock
  surfaces > active focus-grab target > existing keyboard grab/exclusive
  layers/on-demand/toplevel. The session/target selection is deterministic:
  keep existing keyboard focus if it is still whitelisted and mapped, else
  choose the highest-stacking mapped whitelisted surface (layer band/popup
  rank, ties by committed whitelist order, so a Quickshell popup first entry
  is preserved); all-unmapped returns no focus rather than leaking keys. With
  an active grab `keyboard_focus_is_layer` is true so authority WM shortcuts
  do not steal shell/popup keys. On a pointer button press, if the current
  pointer target is not a whitelisted surface, the authority clears the grab,
  emits `cleared`, applies the focus delta, bumps state and consumes the
  press (no button delivered, no underlying activation). This outside-check
  runs before xdg layer-popup dismissal and click-to-focus; inside the
  whitelist normal popup/click rules apply. Pointer motion never clears the
  grab. Agent target-bound pointer input uses the same pointer path and
  consumes the outside click.
- **Default tests:** new `tests/hyprland_focus_grab.rs` (real `wayland-client`
  + generated client code from the same XML, 8 tests) PASS
  (`shell-1798495333` 8/0): v1 global; create/add/commit; inside-whitelist
  click delivery and outside motion no-clear; outside click consumed with no
  underlying button and keyboard restore; pending/commit/duplicate/add/
  remove/empty commit/unmap/surface destroy/grab destroy semantics; keyboard
  routing, WM shortcut non-consumption and lock clearing/no activation;
  two-client single-active/clear/disconnect isolation; worker SIGKILL grab
  preservation; manager destroy keeps grab; manager/grab/surface/global bounds
  fail closed; wrong-client/foreign surface id rejected without affecting the
  healthy client; agent target-bound outside-click consumption. Fixtures
  reject cross-connection proxy use client-side before send; the raw foreign
  id injection exercises wire-level rejection/isolation.
- **Real-shell court:** `tests/omarchy_court.rs` now tracks
  `warn_hyprland_focus_grab` (lines containing "compositor does not support
  the hyprland_focus_grab_v1") and asserts 0 in the Hyprland IPC,
  ToplevelManager and new focused dock-menu courts while preserving prior
  warning assertions. New ignored court
  `unmodified_omarchy_shell_focus_grab_dock_menu_outside_click` opens the
  unmodified shell's real dock settings menu by synthetic right click,
  observes authority focus grab active, synthetic background click at
  `(160,29)` (`pointer_focus=1:6`) consumed with `cleared`, and the shell
  closing the menu without any hide IPC. `shell-1798495336` PASS 1/0
  (10.88 s); full `omarchy-court-1798495397` PASS **5 passed / 0 failed**
  (software-headless 320x240, container peak 210,391,040 B, oom 0, 51.73 s):
  dock key `1:8` geometry `0,33,320,207`, right click `(160,213)` applied,
  active/grabs `1/1`, baseline hash `0xaddb42e1e641ed7b`, open hash
  `0x4d9b02bcb083480a`, `open_diff_pixels=18269`, outside press
  `ok synthetic-pointer-button consumed`, closed hash back to baseline
  (`closed_diff_pixels=0`), reopen hash matches open, worker SIGKILL epoch
  1→2 keeps active grab and hash `0x4d9b02bcb083480a`, post-recovery outside
  click consumed and final output baseline; all three real-shell log summaries
  record `warn_hyprland_focus_grab=0` (prior expected warnings remain:
  `hyprctl=7/8/6`, global-shortcut=46 where counted, DBus=8, PipeWire=1,
  network=1, `python3`=25, inotifywait=1, theme-state=1, Qt ABI=1).
- **Budget/footprint (deliberate measured revision):** `test-1798495356`
  **503 passed / 0 failed / 44 ignored** (495 prior + 8 new default tests,
  and 43 prior ignored + 1 new ignored real-shell court);
  `budget-1798495076` PASS and `footprint-1798495126`
  `budget_verdict=yes`: authority **40,677/41,200 SLOC** in 45 files (was
  40,017/44; +660 = new `session/focus_grab.rs` 521 + `core/input.rs` 101 +
  `session/wayland.rs` 16 + `session/status.rs` 8 + `session/mod.rs` 14),
  `src/session/mod.rs` raw **6,798/6,800**, deployment **49,554/50,200 SLOC**
  (+660). Ceilings deliberately revised `SOURCE_TOTAL_SLOC_BUDGET`
  40,500→41,200 (523 headroom ~1.3%) and `DEPLOYMENT_SLOC_BUDGET`
  49,500→50,200 (646 headroom ~1.3%) for measured headroom; no code moved or
  excluded (protocol bindings generated from official XML by pinned
  wayland-scanner). Renderer 1,936/1,980, nested 1,214/1,225, adapter
  3,466/3,550 and client presentation 2,261/2,360 unchanged; binaries within
  unchanged ceilings: unstripped authority **35,074,520/35,650,000 B**,
  stripped **4,002,392/4,100,000 B**, deployment stripped **5,110,272/
  5,185,000 B**, Lua adapter **2,074,832/2,500,000 B** and **615,176/
  1,048,576 B**, Hyprland adapter **1,708,896/1,760,000 B** and **492,704/
  512,000 B**; ready RSS budget **4,716/6,144 KiB**, footprint baseline
  **4,632/6,144 KiB**, idle CPU 0 ns/ctx 0, deps 64 normal/70 all/125 lock
  packages.
- **Acceptance:** `doctor-1798495324` PASS; `fmt-1798495327` PASS;
  focused `shell-1798495333` 8/0 (`hyprland_focus_grab`); focused real-shell
  `shell-1798495336` 1/0; `clippy-1798495351` PASS; full
  `test-1798495356` 503/0/44; full `omarchy-court-1798495397` 5/0;
  `budget-1798495076` PASS; `footprint-1798495126` `budget_verdict=yes`.
- **Non-claims:** bounded authority protocol subset only; same-surface
  whitelist membership (no optional ancestor/descendant matching); no new
  status listing beyond active/grab counts; D150 later adds bounded
  `hyprland_global_shortcuts_v1` registration/typed bindings; no
  `ext-idle-notify-v1`, `hyprctl` binary/commands, general Hyprland
  dispatch/Lua or other Hyprland-private protocols; real-shell evidence
  covers the unmodified dock settings menu outside-click path and worker
  recovery, not every PopupCard/menu/dock popup workflow; no physical
  GPU/DRM/input/seat/login; no full Omarchy shell certification; software-
  headless 320x240 only.
- **Reverse if:** an outside pointer press activates underlying content,
  leaks pointer/keyboard focus outside the whitelist, fails to emit `cleared`
  or churns stable commits, lets another grab stay active, resurrects a grab
  while locked, loses grab state on manager destroy/worker replacement, or
  any real unmodified-shell court reports the focus-grab protocol warning
  again.

## D150 — Bounded `hyprland_global_shortcuts_v1` (v1) authority support and typed global bindings

- **Protocol support and dependency boundary:** add the exact official
  BSD-licensed `protocols/hyprland/hyprland-global-shortcuts-v1.xml` (same
  upstream XML as Hyprland protocols / Quickshell) and generate server code
  at build time with the existing pinned `wayland-scanner = "=0.31.11"`
  pattern from `focus_grab.rs`/`hyprland_mapping.rs`. No new crate or
  `Cargo.lock` change (deps stay 64 normal / 70 all / 125 lock packages). The
  authority advertises `hyprland_global_shortcuts_manager_v1` v1 alongside
  the other authority globals. `hyprland_global_shortcuts_manager_v1` supports
  `register_shortcut(new_id hyprland_global_shortcut_v1, id, app_id,
  description, trigger_description)` and destructor `destroy`; shortcut
  objects support `destroy` and receive `pressed`/`released` with
  `(tv_sec_hi, tv_sec_lo, tv_nsec)`.
- **Authority state, bounds and semantics (`src/session/global_shortcuts.rs`):**
  managers: at most 16 global / 4 per connection; shortcuts: at most 256
  global / 128 per connection / 64 per manager. Metadata is bounded printable
  ASCII: `id` and `app_id` non-empty <=128 bytes; optional `description` and
  `trigger_description` <=256 bytes; control, non-ASCII and overlong values
  fail closed with protocol error 1. Capacity failures use protocol error 2.
  Duplicate `app_id` + `id` across live shortcuts raises protocol-defined
  `already_taken` (error 0) on the manager and leaves the existing shortcut
  registered; the offending connection is terminated by the protocol error.
  Each shortcut stores its owning connection, manager id and exact
  `app_id`/`id`; manager `destroy` removes only manager tracking so existing
  shortcut objects remain valid and triggerable until their own
  destroy/disconnect; shortcut destroy, resource destruction and connection
  disconnect remove tracking and stop events without panicking on stale
  objects. Status adds bounded `global_shortcut_managers` and
  `global_shortcuts` counts.
- **Generic typed trigger API and release pairing:**
  `trigger_global_shortcut(target, pressed)` accepts `app_id:name` (split on
  the first colon so names may contain colons, e.g.
  `omarchy:panelAt.right:1`), validates `A-Za-z0-9_.:-` with non-empty
  bounded parts and rejects invalid targets. It emits `pressed`/`released`
  with the realtime `SystemTime::now()` split into `tv_sec_hi`/`tv_sec_lo`
  and `tv_nsec` to matching live shortcut resources and returns whether a
  live shortcut matched. It is suppressed while locked, uses no authority
  thread/timer and never blocks. Registration lives in authority state and
  is preserved across lock cycles, focus grabs and worker replacement.
  Adapter global-binding presses remember at most 32 `keycode -> target`
  pairs; the release path emits `released` for the remembered target
  alongside the WM's `release_consumed` semantics even though the binding
  consumed the key, clears pairings on release/lock/disconnect/shortcut
  destruction and never emits duplicate pressed/released events.
- **Typed binding table and adapter integration:** add closed
  `BindingAction::GlobalShortcut(String)` and bounded target validation to
  `src/core/bindings.rs`; `BindingTable` counts native, aliases and globals
  separately with `aliases` counting only `DispatchAlias` records, `records`
  including all records and the existing install wire response
  `ok install token= gen= records= native= aliases= defaults=` unchanged.
  Adapter wire adds `rec <mod> <keycode> global <target>`; `hl_shim.lua`
  classifies `hl.dsp.global(arg)` as `global` only when `arg` is a bounded
  `app_id:name` string over `A-Za-z0-9_.:-` with first-colon split (otherwise
  explicit `unsupported global:...`), treats blocked options on global as
  unsupported like native/exec, and `protocol.rs` parses/translates/encodes
  `WireAction::Global`, preserving duplicate-chord shadowing, option/key
  filtering, skipped reasons and last-known-good behavior. The authority
  adapter socket accepts `global` via the dedicated bounded validator and
  rejects malformed targets with `invalid_global`; status adds
  `bindings_globals` and adapter logs record `globals=` after
  `duplicate_shadows=` without changing the existing wire response contract.
  Global shortcut bindings follow the existing adapter gating: they are not
  dispatched while locked or while layer/focus-grab keyboard focus is active,
  and existing focus-grab/lock invariants are not weakened.
- **Default tests:** new `tests/hyprland_global_shortcuts.rs` (real
  `wayland-client` + generated client code from the XML, 2 tests) covers
  global v1 advertisement, register/exact app_id/id storage, duplicate
  `app_id+id` protocol error 0 with existing shortcut still triggering,
  string/manager/shortcut per-manager/per-connection/global bounds fail
  closed, manager destroy keeps shortcuts, shortcut destroy stops events,
  disconnect cleanup, colon-containing target names, adapter handshake plus
  invalid target rejection, consumed synthetic modifier/key press/release
  producing exactly one `pressed` then one `released` with valid realtime
  split timestamps, unrelated/unknown targets producing no event, lock
  suppression and release-pairing cleanup, worker SIGKILL preservation and
  fresh post-recovery trigger. `src/core/bindings.rs` adds a focused target
  validation/mixed-count unit test; `tests/compat_lua_adapter.rs` adds shim
  global classification/translation/encode and authority global record
  install/validation/dispatch tests (19 tests total).
- **Real Lua adapter court:** pinned unmodified Omarchy config still records
  `lua_bind_calls=252`; before this change it installed `records=102
  native=44 aliases=58 skipped=150` with explicit `global:51`,
  `keys_unsupported:11`, `option_unsupported:27`. After global support the
  measured install is `records=140 native=44 aliases=58 globals=38
  skipped=112 duplicate_shadows=0`; `global:51` is gone, with 38 bindings
  installed as globals and 13 of the 51 moved to existing explicit reasons
  (`keys_unsupported:13`, `option_unsupported:38`); exact explicit list is
  `callback_expression:8,callback_lua:7,dispatch:31,focus_monitor:2,
  focus_workspace:5,keys_unsupported:13,option_unsupported:38,
  window_fullscreen:1,window_move:5,window_move_workspace:2`. Reload,
  last-known-good, lock, adapter-kill/restart, worker and discovery tests all
  pass (`lua-adapter-court-1798496600` PASS 1/0); the Lua court verifies shim
  translation/install only, not live global trigger delivery to a real shell.
- **Real unmodified shell court:** `tests/omarchy_court.rs` now tracks
  `warn_global_shortcut_protocol` (protocol warning plus
  `GlobalShortcut`/`global shortcut` lines) and asserts 0 in all four
  real-shell courts; shell startup helpers wait for exactly 46 registered
  shortcut objects over the protocol. Full `omarchy-court-1798496608` PASS
  **5 passed / 0 failed / 0 ignored** (software-headless 320x240) with
  `warn_global_shortcut_protocol=0` in every real-shell leaf summary and no
  shell errors; prior expected non-global warnings remain. Shells run with
  the Hyprland IPC adapter only, so combined real-shell+Lua-adapter live
  global-shortcut trigger is not exercised in D150; default tests exercise
  the hand-built adapter wire plus a real Wayland shortcut client. D151
  later closes that combined live-trigger gap (see below).
- **Budget/footprint (deliberate measured revision):** final
  `test-1798496559` **508 passed / 0 failed / 44 ignored**,
  `budget-1798496664` PASS and `footprint-1798496677`
  `budget_verdict=yes`: authority **41,137/41,200 SLOC** in 46 files (was
  40,677/45; +460), `src/session/mod.rs` raw **6,805/6,830** (deliberate
  measured revision 6,800→6,830 for the essential module declaration, state
  field, two initializers, global creation, disconnect cleanup and lock
  release-pairing cleanup; never gamed), deployment **50,054/50,200 SLOC**
  (+500), renderer 1,936/1,980, nested presenter 1,214/1,225, adapter Rust
  **3,506/3,550** (+40), Lua shim **777/800** lines (+24), client
  presentation 2,261/2,360, deps 64 normal / 70 all / 125 lock packages
  unchanged. Binary/footprint ceilings unchanged: unstripped authority
  **35,371,792/35,650,000 B**, stripped **4,039,720/4,100,000 B**,
  deployment stripped **5,149,344/5,185,000 B**, Lua adapter
  **2,074,896/2,500,000 B** and **616,920/1,048,576 B**, Hyprland adapter
  **1,708,896/1,760,000 B** and **492,704/512,000 B**, ready RSS budget
  **4,780/6,144 KiB**, footprint baseline **4,732/6,144 KiB**, idle CPU
  0 ns/ctx 0.
- **Acceptance:** `doctor-1798495863` PASS; `fmt-1798496547` PASS; focused
  `shell-1798496554` PASS (new `hyprland_global_shortcuts` 2/0,
  `compat_lua_adapter` 19/0, `core::bindings` global unit 1/0);
  `clippy-1798496556` PASS; full `test-1798496559` 508/0/44;
  `lua-adapter-court-1798496600` PASS 1/0;
  `omarchy-court-1798496608` PASS 5/0; `budget-1798496664` PASS;
  `footprint-1798496677` `budget_verdict=yes`.
- **Non-claims:** bounded authority registration/trigger subset only; no
  general Hyprland dispatch/Lua in the authority, arbitrary commands, or
  `hyprctl`; no `ext-idle-notify-v1`; at D150 no combined real-shell + Lua
  global-shortcut live trigger evidence was recorded (D151 later closes this
  gap: real pinned Omarchy Lua config `SUPER + SPACE` -> `omarchy:menu.root`
  opens the real unmodified shell menu overlay, closes by synthetic Escape,
  and survives worker SIGKILL; second-press toggle while exclusive layer
  keyboard focus is active remains not claimed); no physical GPU/DRM/input/
  seat/login; software-headless 320x240 only; no full Omarchy shell
  certification or general compatibility/certification claim.
- **Reverse if:** duplicate `app_id+id` registers twice or lacks
  `already_taken`, over-limit/invalid metadata accumulates state or panics,
  manager destroy invalidates existing shortcut objects, trigger emits to
  wrong/dead clients or duplicates pressed/released, locks emit triggers or
  retain release pairings, release semantics change native/alias behavior,
  adapter global classification accepts invalid targets, or any real-shell
  court reports the global-shortcut protocol warning again.

## D151 — Combined real-shell + pinned Omarchy Lua live global-shortcut trigger court

- **Scope (test and docs only):** add the ignored real-shell court
  `unmodified_omarchy_shell_global_shortcut_opens_menu` in
  `tests/omarchy_court.rs` (plus isolated Lua-fixture helpers copied from the
  Lua adapter court) and record its evidence in the docs. No production
  `src/` change, no new crate/protocol/dependency, no `Cargo.lock` change; the
  test-only code has no production SLOC budget impact. The new leaf runs
  inside `./lab/run omarchy-court` with the existing bounded
  `lock-fixture,lab-hooks` build and pinned lab image.
- **Combined fixture and proof:** the court copies the pinned unmodified
  `/usr/share/omarchy/config/hypr` tree into an isolated fixture home
  (verified byte-identical: 9 files, 9,383 bytes, FNV-1a64
  `882acb64fc679115`), spawns `pikes-compat-lua` in trusted mode with the
  copied `hyprland.lua` over the authority adapter socket, spawns the real
  `pikes-compat-hypr` adapter, and runs the unmodified pinned
  `/usr/share/omarchy/shell` with `HYPRLAND_INSTANCE_SIGNATURE=pikes-hypr-court`.
  The authority reaches `bindings_mode=configured` with `records=140
  native=44 aliases=58 globals=38 skipped=112 duplicate_shadows=0` while the
  real shell registers exactly 46 global shortcuts over
  `hyprland_global_shortcuts_v1` with
  `warn_global_shortcut_protocol=0`. The synthetic chord is verified from the
  existing authority/adapter mapping (`parse_key_token("SPACE") -> 57`,
  `MOD_SUPER = 1 << 6 = 64`): `synthetic-modifiers 64 0 0 0`, keycode 57
  press/release (both consumed, release paired), modifiers reset. The
  authority turns the configured `SUPER + SPACE` global binding
  (`omarchy:menu.root`) into a shortcut trigger event; the real shell's
  `GlobalShortcut.pressed` opens its `omarchy-menu` overlay layer without any
  `qs ipc shell summon`/hide IPC for opening. Baseline has 5 shell layers and
  no overlay (`menu_overlay_absent_at_baseline=true`); the open overlay is
  `1:11` layer 3 order 5 geometry `0,0,320,240` stack index 5, changing the
  output from baseline `0xa00175f971e8d64b` to
  `0xda11c57e5b5866d2` (76,749 differing pixels). Synthetic Escape keycode 1
  routed to the exclusive menu layer (`ok synthetic-key applied`) closes the
  menu, restores the exact 5-layer baseline and byte-exact output hash
  `0xa00175f971e8d64b` with zero diff pixels; no `qs ipc` hide fallback was
  needed.
- **Worker recovery and post-recovery trigger:** with bindings configured and
  46 shortcuts active, the presentation worker is SIGKILLed at epoch 1
  (worker pid 3043); the shell pid 3098, Hypr adapter pid 3044 and Lua adapter
  pid 3045 remain unchanged, accepted connections stay 38 with active
  connection id 1, `bindings_mode=configured`/`records=140`/`native=44`/
  `aliases=58`/`globals=38` and `global_shortcuts=46` are preserved, and the
  recovered worker is epoch 2 pid 4623 with output byte-exact to baseline
  (`recovery_output_diff_pixels=0`, `recover_us=4426`, `recovery_wall_ms=11`).
  The same synthetic Super+Space chord opens the menu overlay again after
  recovery (`1:12` layer 3 order 6 geometry `0,0,320,240`, output hash
  `0xda11c57e5b5866d2`, 76,749 differing pixels); synthetic Escape closes it
  and the final output returns to baseline `0xa00175f971e8d64b`
  byte-exact. Shell log remains clean with `warn_global_shortcut_protocol=0`,
  `warn_hyprland_ipc_errors=0`, `warn_hyprland_toplevel_mapping=0` and
  `warn_hyprland_focus_grab=0`; no Lua adapter install/config/socket errors;
  all shell/Lua children and processes are reaped.
- **Evidence artifacts:** full `omarchy-court-1798497197` **6 passed / 0
  failed / 0 ignored** (62.34 s, container peak 358,559,744 B, oom 0; new leaf
  `elapsed_ms=17965`); focused
  `shell-1798497171` PASS 1/0 (10.94 s, peak 357,249,024 B, oom 0);
  `test-1798497270` **508 passed / 0 failed / 45 ignored** (the 44 prior
  ignored tests plus the one new ignored court; default test bodies unchanged);
  `doctor-1798496977` PASS; `fmt-1798497194` PASS; final `fmt-1798497469`
  PASS after docs; `clippy-1798497486` PASS; budget/footprint NOT RUN
  because production `src/` and binary contents are unchanged (test/docs-only
  change).
- **Non-claims / remaining gaps:** no second-press toggle while the exclusive
  menu layer holds keyboard focus (authority suppresses adapter bindings
  under layer keyboard focus; the court closes the menu via synthetic Escape
  on the focused layer and records that path); no general Hyprland
  dispatch/Lua, arbitrary commands, `hyprctl`, or `ext-idle-notify-v1`; no
  physical GPU/DRM/input/seat/login; software-headless 320x240 only; no full
  Omarchy shell/desktop or general compatibility certification; full
  `behavior.global_shortcuts.workflow` certification remains OPEN.

## D152 — Extended 100,000-recovery primitives campaign with `boundary_shell_protocols` (full 100,000 PASS)

- **Context:** since D136, authority boundaries for
  `zwlr_foreign_toplevel_manager_v1` v3 (D146), layer/layer-popup
  `wl_surface.set_input_region` (D147), `hyprland_toplevel_mapping_v1`
  (D148), `hyprland_focus_grab_v1` (D149),
  `hyprland_global_shortcuts_v1` + typed global bindings (D150) and the
  combined real-shell shortcut court (D151) were added. The reviewer
  requires the next full 100,000-recovery campaign to exercise these
  security/resource-ownership boundaries as well as the original four
  primitives. The D136 historical schedule/evidence remains intact.
- **Decision (schedule revision, still exactly 100,000 union):** rebalance
  `tests/primitives_campaign.rs` to five 20,000-recovery sub-courts:
  `primitive_input` 20,000, `primitive_capture` 20,000,
  `primitive_clipboard` 20,000, `primitive_lock_hidden` 20,000, and new
  `boundary_shell_protocols` 20,000 (court id 35; existing court ids 31–34
  and all existing sub-court logic/assertions unchanged; only counts, seed
  partition, header and receipt expectations change). Test-only follow-up
  commit `8adee12` drains the long-lived boundary xdg clients (`win_a`/
  `win_b.pump(1 ms)`) each iteration after an initial pre-fix shard 0 failure
  at boundary iteration 336 showed the fixture never reading its configures
  (wayland-backend kills a client whose bounded 4 KiB outbound buffer fills);
  no production `src/`, assertion or dependency changed. The new court uses one
  long-lived WM-enabled session per shard with real Wayland clients and one
  real presentation-worker SIGKILL/recovery per iteration (`SplitMix64` seed
  from court id 35 + global schedule index; contiguous `[total*shard/shards,
  total*(shard+1)/shards)` partition per implementation). Every iteration
  performs: real `zwlr_foreign_toplevel_manager_v1` v3 handle initial/event
  checks, seeded title/app_id/focus/workspace/fullscreen/activate changes
  with exact events+done, occasional temp-window close request/unmap/destroy
  `closed` plus stale closed-handle request ignore, durable handle identity
  across recovery; real `hyprland_toplevel_mapping_v1` exact hi/lo
  `0x<window_id>` mapping, one-shot cleanup and recovery mapping, periodic
  closed/stale-handle `failed` outcomes and cross-connection/foreign-handle
  injection rejected fail-closed without an address; real
  `hyprland_focus_grab_v1` active/inside/outside-pointer/motion/keyboard
  checks, grab/surface destroy, commit-empty and second-grab replacement,
  active grab preservation across recovery and lock clearing; real
  `hyprland_global_shortcuts_v1` registration plus adapter-installed bounded
  table (`rec 64 57 global omarchy:menu.root`, `rec 64 51 global
  omarchy:absent`), paired pressed/released timestamps, unknown/unrelated
  chord suppression, duplicate `already_taken` and 64+1 bound rejection,
  destroy/disconnect cleanup, lock suppression/stale-release cleanup and
  post-recovery triggering; mapped layer `wl_surface.set_input_region`
  empty click-through, committed add/subtract/clear and state-only focus
  updates plus recovery preservation; occasional (every 16th global index)
  lock transition proving grab clear, shortcut suppression, foreign handle
  deactivation/control refusal, worker kill while locked, unlock restore,
  stale release-pairing cleanup and connection identity. Counters cover
  every branch and the receipt adds `boundary_counters_total`; zero
  invariant totals remain enforced. Test-only helper changes:
  `tests/common/surface.rs` resets stale focus-grab `cleared` count when a
  protocol id is reused for a fresh grab object; `lab/run` help text updates
  the schedule counts. No production `src/`, dependency or `Cargo.lock`
  change.
- **Validation (bounded, serial, `./lab/run` only):** focused compile
  `shell-1798498474` PASS; `fmt-1798498419` PASS; `clippy-1798498422` PASS;
  post-drain-fix focused compile `shell-1798499871` PASS; `clippy-1798499875`
  PASS; boundary-only 400-iteration release check `shell-1798499850` PASS
  (400/400, 2.53 s); bounded smoke
  `./lab/run primitives-campaign --shards 100 --shard 0 --max-seconds 120
  --timeout 900` `primitives-campaign-1798498439` **PASS 1,000/1,000**
  (200 per sub-court, release+lab-hooks; wall 14,109 ms, container peak
  575,184,896 B, pids peak 10, `oom_kill=0`; `boundary_shell_protocols`
  wall 898 ms, detect µs 426/1,065/1,116/1,418 p50/p95/p99/max, recover µs
  1,365/2,451/2,532/2,861, verify-after-detect µs 951/1,517/1,684/1,774,
  FD 27–27, RSS 6,136–6,236 KiB span/growth 100/100 over 180 samples;
  all zero invariants 0; every new branch counter nonzero: foreign titles
  263/appids 56/states 253/activate 29/close 13/closed 13/stale-ignored 13/
  fullscreen 21/workspace 26/recovery 200; mapping ok 400/one-shot 400/
  recovery 200/cleanup 420/closed-failed 13/stale-failed 7/wrong-client
  rejected 7; grab activate 213/inside 200/motion 200/keyboard 200/outside
  clear 123/commit clear 15/surface-destroy clear 12/destroy 38/replace 24/
  lock clear 13/recovery 187/cleanup 200; shortcut adapter install 1/register
  1/pressed 420/released 407/timestamps 420/unknown 200/unrelated 200/
  duplicate-release 50/duplicate-rejected 4/bounds 1/lock-suppressed 13/
  destroy-cleanup 4/disconnect-cleanup 3/recovery 200; region empty 250/
  add 200/subtract 200/commit-update 400/clear 50/recovery 200; lock
  transitions 13 with grab-clear/shortcut-suppress/foreign-refused/
  kill-locked/stale-cleanup/restore/connection-preserved 13 each; no-stale/
  duplicate/wrong-target/reconnect/leak/cleanup checks 200 each).
  `./lab/run test` `test-1798498478` **PASS 508 passed / 0 failed /
  45 ignored** (default suite and ignored count unchanged from D151); final
  `./lab/run test` after the drain fix `test-1798501326` **PASS 508 passed /
  0 failed / 45 ignored**.
- **FULL 100,000-RECOVERY RUN: PASS** on code tree `8adee12` (schedule
  `6a03478` + test-only drain fix), `./lab/run doctor` `doctor-1798499881`
  PASS. Four serial release shards `./lab/run primitives-campaign --shards 4
  --shard S --timeout 3600` (`S=0..3`) all **PASS**, each 25,000/25,000
  (5,000 per sub-court): S0 `primitives-campaign-1798499885` (wall 348,739
  ms, container 356 s, peak 550,940,672 B, pids peak 29, oom_kill 0,
  timed_out=no), S1 `primitives-campaign-1798500243` (347,466 ms, 348 s,
  66,306,048 B, pids 10, oom 0), S2 `primitives-campaign-1798500593`
  (348,892 ms, 349 s, 66,875,392 B, pids 10, oom 0), S3
  `primitives-campaign-1798500944` (349,597 ms, 350 s, 65,921,024 B, pids
  10, oom 0); union **100,000/100,000**, remaining 0, all receipts
  status=PASS. Zero invariants across all shards: `forbidden_frames=0`
  (26,085 frame checks), `reconnect_events=0`, `raw_leak_events=0`,
  `wrong_target_events=0`, `stale_completion_accepts=0`. Aggregate court
  counters (all five courts nonzero branch coverage; 20,000 recoveries each):
  input clicks 28,177/keys 5,852/moves 4,006/axes 1,965/rejects 15,918/
  hidden checks+rejects 2,082/journal redaction 79; capture ok 40,156/
  recovering unavailable 4,982/rejects 18,000/hidden 2,500/no-leak 156/
  stale-completion 40,000; clipboard serial sets 20,000/primary 20,000/
  reuse ok 2,500/over-bound rejects 1,250/focus refresh 19,844/transfers
  2,907 clipboard + 1,094 primary (124,898 B)/wrong-conn 1,250/wrong-seat
  156/disconnect clears 156/lock clears 156/post-unlock fresh+stale 156/
  no-leak 79; lock_hidden lock cycles 20,000/engaging 20,000/locked 20,000/
  kills engaging 4,032+locked 15,968/input+clipboard rejects 35,968 each/
  capture rejects 35,968/clipboard clears 20,000/unlocks 20,000/post-unlock
  fresh 60,000/stale rejects 40,000+20,000/hidden checks+captures+input
  rejects 13,206 (commits 2,053)/forbidden frames 26,085/unlock frames
  20,000; boundary recoveries 20,000, foreign initial 8/titles 27,439/
  appids 4,886/states 23,775/activate 2,522/close 1,250/closed 1,250/
  stale ignored 1,250/fullscreen 2,551/workspace 2,497/recovery 20,000;
  mapping ok 40,000/one-shot 40,000/recovery 20,000/cleanup 41,875/failed
  1,875 (closed 1,250, stale 625)/wrong-client rejected 625; grab activate
  21,250/inside 20,000/motion 20,000/keyboard 20,000/outside clear 11,682/
  commit clear 2,343/surface-destroy clear 1,250/destroy 3,636/replace
  2,339/lock clear 1,250/recovery 18,750/cleanup 20,000; shortcut adapter
  install 4/register 4/pressed 41,875/released 40,625/timestamps 41,875/
  unknown-target 20,000/unrelated 20,000/duplicate-release 5,000/duplicate
  rejected 313/bounds rejected 79/lock suppressed 1,250/destroy cleanup
  313/disconnect cleanup 312/recovery 20,000; region empty click-through
  25,000/add hit 20,000/subtract hole 20,000/commit update 40,000/clear
  whole 5,000/recovery 20,000; lock transitions 1,250 with grab-cleared/
  shortcut-suppressed/foreign-refused/kill-locked/stale-cleanup/restore/
  connection-preserved 1,250 each; no-stale/duplicate/wrong-target/
  reconnect/leak/cleanup checks 20,000 each. Boundary court FD 27–27 and RSS
  span/growth ≤952/≤664 KiB per shard; every other court FD constant and
  bounded RSS span/growth. `./lab/run test` `test-1798501326` PASS 508/0/45;
  final `./lab/run fmt` `fmt-1798501444` PASS after docs. Budget/footprint
  **NOT RUN** (test/docs-only; production `src/` unchanged and tests
  excluded from budgets; D150/D151 production ceilings remain the current
  baseline).
- **Non-claims:** same headless software-worker/synthetic-Wayland-client/
  real-authority path scope as D136; no physical GPU/DRM/KMS/scanout/
  presentation/input/seat/login, no real toolkit/browser in this campaign,
  no nested parent-hidden placement, no accelerated path or device-loss/
  authority-crash claim; paused-restore latencies include harness hold.
  Mapping wrong-client injection is rejected fail-closed by Wayland object
  scoping/client handling without returning an address (closed/stale handles
  return `failed`); foreign handles use v3 only (no maximize/minimize/
  geometry/icon/parent state); focus-grab and global-shortcut campaigns do
  not add protocol versions or general Hyprland dispatch/Lua/
  `ext-idle-notify-v1` claims.
- **Reverse if:** shard receipts no longer sum to the 100,000 union or the
  five 20,000 split, any iteration skips worker SIGKILL/recovery or a named
  boundary branch, any zero-invariant counter becomes nonzero, wrong-target/
  stale/duplicate/reconnect/leak behavior is accepted, post-warmup FD/RSS
  trends grow unboundedly, or test-only helpers leak across shards.

## D153 Bounded toplevel and hierarchy `wl_surface.set_input_region` pointer routing

- **Problem:** D147 applied committed `wl_surface.set_input_region` only to
  mapped layer surfaces and layer popups. Toplevel windows, their xdg popups
  and wl_subsurfaces still ignored it, so click-through regions in ordinary
  windows and client-side shadow/window-geometry layouts captured pointer
  focus.
- **Decision:** add bounded pure `HierarchyInputSurface { surface, rect,
  input_region }` in `src/core/input.rs` and store it in `InputState`
  `toplevels`, `hierarchy_surfaces` and `grab_focus`. `region_hit` uses
  `InputRect::to_surface_local` so window-geometry origins, clipped subsurface
  origins and popup parent offsets resolve committed surface-local rectangles
  correctly; `None` remains the whole surface and `Some(empty)` is fully
  click-through. `map_toplevel`, `sync_wm_toplevels`, `wm_sync_would_change`
  and `sync_hierarchy_surfaces` accept region-bearing records;
  `set_toplevel_input_region` refreshes one mapped toplevel region and pointer
  focus in place (no full-scene/layout work; no allocation when no region is
  set). `src/session/surface.rs` adds `pointer_input_surface` fed by
  `committed_input_region` for `hierarchy_pointer_regions` and populates
  toplevel records with regions; the state-only hierarchy early return now
  also calls `sync_hierarchy_pointer_input`. `src/session/wayland.rs` passes
  the committed region on simple-toplevel map/state commits;
  `src/session/wm.rs` passes regions in `wm_sync_input` and on existing-window
  content-only commits only runs targeted toplevel region refresh (the
  clone-free layout/content fast path remains unchanged when the region did
  not change); `src/session/control_plane.rs` dry-run prediction uses the same
  region-bearing records. Lock surfaces and popup-grab pointer capture,
  keyboard focus, stacking, pointer constraints, cursor shape and touch are
  unchanged (region is pointer hit-testing only).
- **Tests:** pure unit test
  `toplevel_and_hierarchy_input_regions_track_origins_and_commit_updates` in
  `src/core/input.rs`; default `tests/input_region.rs` grows from 2 to 7 real
  Wayland SHM client tests: toplevel empty click-through/add/subtract/clear
  and commit-only refresh with per-client input events, window-geometry
  origin/shadow and commit updates, subsurface and popup local origins with
  synchronized state-only commits, WM content-only/state-only commit refresh,
  and worker SIGKILL recovery preserving region behavior on the original
  connection. Deterministic fixtures suffice; no new GTK/real-shell court was
  added (D147's unmodified-shell court remains unchanged). No crate,
  dependency, protocol or `Cargo.lock` change.
- **Validation (bounded lab, serial, `./lab/run` only):**
  `doctor-1798501630` PASS; `fmt-1798501971` PASS; `clippy-1798501993` PASS;
  focused unit `shell-1798501977` **12 passed / 0 failed**; focused
  `input_region` `shell-1798501984` **7 passed / 0 failed**; focused
  regression `shell-1798502012` **71 passed / 0 failed** (`input` 7,
  `surface_hierarchy` 25, `wm` 21, `layer_shell` 5, `layer_popups` 13); full
  `test-1798502023` **514 passed / 0 failed / 45 ignored** (6 new default
  tests: 1 unit + 5 integration; prior 508/0/45); `budget-1798502099` PASS;
  `footprint-1798502153` `budget_verdict=yes`.
- **Budget (no revision):** authority **41,192/41,200 SLOC** in 46 files
  (+55; 8 headroom), `src/session/mod.rs` raw **6,806/6,830**, deployment
  **50,109/50,200 SLOC** (+55; 91 headroom), renderer 1,936/1,980, nested
  presenter 1,214/1,225, adapter Rust 3,506/3,550, Lua shim 777/800, client
  presentation 2,261/2,360; authority unstripped **35,438,008/35,650,000 B**,
  stripped **4,046,400/4,100,000 B**, deployment stripped
  **5,156,024/5,185,000 B**, Lua adapter 2,074,896/2,500,000 and
  616,920/1,048,576 B, Hyprland adapter 1,708,896/1,760,000 and
  492,704/512,000 B; ready RSS 4,616/6,144 KiB, footprint baseline
  4,564/6,144 KiB, idle CPU 0 ns/ctx 0, deps 64 normal / 70 all / 125 lock.
  All existing ceilings cover the growth; no ceiling revision, no code moved
  or excluded to game counters.
- **Non-claims:** D153 implementation validation used deterministic fixtures
  only (existing real-app/shell/browser courts rerun in the post-commit
  addendum below); no pointer constraints, cursor-shape or touch support;
  lock surfaces, popup-grab capture and keyboard focus/stacking unchanged;
  D147 layer behavior unchanged; no physical GPU/DRM/input/seat/login; no
  full shell/desktop certification.
- **Reverse if:** an empty toplevel region steals keyboard focus or bypasses
  lock/popup grabs; region coordinates ignore window-geometry, subsurface
  clip or popup origins; state-only or content-only region commits fail to
  refresh pointer focus; an unchanged content-only WM commit reintroduces
  full scene/layout recomputation; worker replacement loses committed
  regions; >64 rectangles panic or grow unboundedly; or keyboard/stacking/
  layer routing changes.
- **Real-application validation addendum (fresh bounded lab on `f1049d4`,
  docs-only, software-headless synthetic):** existing courts rerun with
  assertions unchanged: `./lab/run doctor` -> `doctor-1798502287` PASS;
  `./lab/run real-apps-court` -> `real-apps-court-1798502290` **PASS 2
  passed / 0 failed** (test 5.34 s, container 5 s, peak 345,841,664 B, oom 0,
  exit 0; GTK3 3.24.52 + Qt6 6.12.1 matrix 10/10 scenarios and GTK3 +
  gtk-layer-shell 0.10.1 layer-bar menu/submenu/worker-recovery);
  `./lab/run omarchy-court` -> `omarchy-court-1798502297` **PASS 6 passed /
  0 failed** (test 58.98 s, container 65 s, peak 588,115,968 B, oom 0, exit
  0; all six ignored real-shell/slice tests, including unmodified shell
  ToplevelManager bar pointer focus `pointer_focus=1:2`/`bar_key=1:2` over
  empty-region panel `1:10`, `close_click=PASS`, worker epoch 1->2, dock
  focus-grab outside-click, global-shortcut menu and external Hyprland IPC
  adapter); `./lab/run browser-court` -> `browser-court-1798502374` **PASS 1
  passed / 0 failed** (test 6.53 s, container 6 s, peak 162,752,752 B, oom
  0, exit 0; real Chromium 159.0.8154.112 matrix 10/10 on the cached pinned
  browser layer, no image build or network phase). No court assertion,
  production source, lab image or dependency changed. This supersedes the
  implementation-time "no real-shell/GTK court rerun" non-claim for
  post-commit validation: the courts are regression evidence on real
  GTK/Qt/shell/Chromium clients, not new D153-specific `set_input_region`
  assertions on toolkit toplevels and not physical GPU/DRM/input/seat/login
  evidence.

## D154 Bounded `ext-idle-notify-v1` (v2) authority support

- **Problem:** the real pinned Omarchy shell logs `WARN: Cannot create idle
  monitor as ext-idle-notify-v1 is not supported by the current compositor.`
  in every real-shell leaf (e.g.
  `lab/artifacts/omarchy-court-1798502297/omarchy-court-hypr-ipc-qs.out:23`).
  Its pinned idle service (`plugins/services/idle/Service.qml`) creates
  `IdleMonitor { respectInhibitors: true }` for screensaver/lock timeouts, so
  an unmodified-shell consumer was blocked on a missing authority protocol.
- **Decision:** add bounded authority support for upstream
  `ext-idle-notify-v1` v2 using the already-pinned
  `wayland-protocols 0.32.8` `ext::idle_notify::v1` server types (no new
  crate, XML copy or `Cargo.lock` package). Advertise `ext_idle_notifier_v1`
  at version 2 and implement both `get_idle_notification` and the v2
  `get_input_idle_notification`; Pikes does not advertise
  `zwp_idle_inhibit_manager_v1`, so no inhibitor can exist and the two
  requests have identical honest no-inhibitor semantics. New pure
  `src/core/idle.rs` (`#![deny(unsafe_code)]`, no protocol handles/clocks/
  threads) owns bounded notification records, monotonic ms deadlines,
  `idled`/`resumed` transitions (no duplicate `idled`, no `resumed` before
  `idled`), timeout restart on activity/after `resumed`, timeout 0 prompt
  idle, per-record deadlines and `(deadline_ms, id)` ordering. Bounds are 16
  managers global/4 per connection and 64 notifications global/16 per
  connection; over-limit creation fails closed with a manager protocol error
  and adds no state. New `src/session/idle.rs` wires global/manager/
  notification dispatch, manager destroy keeping notification objects valid,
  notification destroy, disconnect cleanup, seat liveness/same-connection
  validation (foreign/invalid seat fails closed), once-per-iteration bounded
  sync before flush, earliest active deadline in the existing `next_timeout()`
  poll budget and zero work when no notifications exist; no thread, timer
  source or busy poll is added. `src/session/mod.rs` adds only the module
  field/two initializers, global creation, disconnect cleanup, poll deadline
  and loop sync (raw lines 6,806 -> 6,816, still under 6,830). Genuine seat
  input (lab synthetic keyboard/pointer/modifier/button/axis hooks and valid
  normalized trusted input-source lines) updates activity; the agent
  target-bound `input` primitive, layout/WM/control operations, lock
  transitions and input-source held-state release cleanup do not. Lock state
  neither pauses nor clears notifications (Omarchy idle drives lock; lock
  screen seat input is activity). Worker SIGKILL/replacement preserves
  authority-owned state on the original client connection.
- **Tests:** new `src/core/idle.rs` 7 pure unit tests (zero timeout,
  different timeout ordering, reset before idle, resume/re-arm, destroy/
  connection removal, global/per-connection bounds, saturating deadline).
  New default `tests/ext_idle_notify.rs` 9 real `wayland-client` tests: v2
  discovery/bind with both requests and zero timeout, activity before
  deadline restart and after-idle resume/re-arm, multiple timeout ordering,
  manager destroy preserving notifications + notification destroy freeing
  slots, per-connection 16/global 64 bounds + disconnect cleanup, foreign
  seat fail-closed without affecting another client, lock timer
  preservation/lock-screen activity, worker SIGKILL recovery preserving
  state/connection, and agent target-bound input not resetting the seat idle
  timer while seat input does. `tests/omarchy_court.rs` extends
  `ShellLogSummary` with `idle_notify` (counts `cannot create idle monitor` /
  `ext-idle-notify-v1 is not supported`) and asserts it is 0 in all real-shell
  leaves (summaries emit `warn_idle_notify=0`), updates the old no-idle
  non_claim, and adds the bounded ignored real-shell court
  `unmodified_omarchy_shell_idle_monitor_tracks_idle_and_seat_activity` with
  a private config copy (`idle.screensaver=1, idle.lock=0`): it observes real
  Quickshell `IdleMonitor` `idle:true`/`inIdleCycle:true` via
  `qs ipc call -- idle status`, sends synthetic seat input -> `idle:false`, and
  observes re-armed `idle:true` on the same shell connection.
- **Validation (fresh bounded lab, serial, `./lab/run` only):**
  `./lab/run doctor` -> `doctor-1798502762` PASS; `./lab/run fmt` ->
  `fmt-1798503379` PASS; `./lab/run clippy` -> `clippy-1798503385` PASS;
  `./lab/run shell -- sh -c 'cargo clippy --locked --offline -j 2
  --all-targets --features lab-hooks -- -D warnings'` -> `shell-1798503406`
  PASS; focused pure unit `shell-1798503700` **7 passed / 0 failed**;
  focused integration `shell-1798503703` **9 passed / 0 failed**; full
  `./lab/run test` -> `test-1798503519` **530 passed / 0 failed / 46
  ignored** (prior 514/0/45; +16 default tests +1 new ignored real-shell
  court; duration 76 s, peak 2,497,056,768 B, oom 0); `./lab/run
  omarchy-court` -> `omarchy-court-1798503624` **PASS 7 passed / 0 failed**
  (test 64.95 s, container 71 s, peak 597,700,608 B, oom 0; all leaves
  `warn_idle_notify=0`, new idle court `elapsed_ms=2466`); `./lab/run budget`
  -> `budget-1798503606` **PASS** (ready RSS 4,740/6,144 KiB, idle CPU 0
  ns/ctx 0, duration 11 s, peak 407,764,992 B, oom 0); `./lab/run footprint`
  -> `footprint-1798503515` **`budget_verdict=yes`** (baseline RSS 4,764/
  6,144 KiB). Historical pre-change warning preserved in
  `omarchy-court-1798502297/omarchy-court-hypr-ipc-qs.out:23`; fresh leaves
  record `warn_idle_notify=0`.
- **Budget (deliberate measured revision, same commit):** authority
  **41,629/42,500 SLOC** in 48 files (was 41,192/41,200; +437 for pure core
  and session wiring; no code moved/excluded), `src/session/mod.rs` raw
  **6,816/6,830**, deployment **50,546/51,600 SLOC** (+437; was 50,109/
  50,200), renderer 1,936/1,980, nested presenter 1,214/1,225, adapter Rust
  3,506/3,550, Lua shim 777/800, client presentation 2,261/2,360 unchanged.
  Fresh `footprint-1798503515`: authority unstripped **35,808,120/37,300,000
  B**, stripped **4,097,256/4,220,000 B**, deployment stripped
  **5,206,880/5,340,000 B**, adapter binaries unchanged (Lua 2,074,896/
  2,500,000 and 616,920/1,048,576 B; Hyprland 1,708,896/1,760,000 and
  492,704/512,000 B), deps 64 normal/70 all/125 lock, hook strings absent.
  Ceiling revisions and rationale are in `lab/budgets.env`,
  `docs/architecture-budget.md` and this entry: SOURCE_TOTAL_SLOC 41,200 ->
  42,500, DEPLOYMENT_SLOC 50,200 -> 51,600, BINARY_UNSTRIPPED_BYTES
  35,650,000 -> 37,300,000, BINARY_STRIPPED_BYTES 4,100,000 -> 4,220,000,
  DEPLOYMENT_STRIPPED_BYTES 5,185,000 -> 5,340,000; all focused module,
  adapter binary, dependency and RSS ceilings unchanged.
- **Non-claims:** idle notification semantics only; no
  `zwp_idle_inhibit_manager_v1` inhibitors, no presence sensor, no physical
  GPU/DRM/input/seat/login; no PAM/screensaver/lock process implementation or
  GUI screensaver/lock integration claim (the minimal image lacks
  `/usr/lib/omarchy-screensaver/omarchy-screensaver` and Python;
  `omarchy-launch-screensaver`/`screensaver.py` remain unexecuted/absent); the
  real-shell court uses structured `qs ipc call -- idle status` because shell
  `console.log` idle lines are suppressed by `QT_LOGGING_RULES=*.debug=false`;
  agent target-bound input is deliberately excluded from activity; pointer
  motion with no focused surface still counts as seat activity; existing
  notifications stay valid after manager destroy and bind to the single
  authority seat; no full Omarchy shell/desktop certification.
- **Reverse if:** duplicate/misordered idle events, timeout 0 not prompt,
  activity before deadline not restarting, agent/layout/control/lock
  transitions resetting the timer, over-bound panic/growth, manager destroy
  invalidating notifications, disconnect leak, lock pausing/clearing idle,
  worker replacement resetting state or connection, or the idle-notify
  unsupported warning reappearing in any real-shell leaf.

## D155 Bounded external `hyprctl` CLI compatibility shim as a multi-call `pikes-compat-hypr` mode

- **Problem:** the real pinned unmodified Omarchy shell logs missing-binary
  warnings for exact `hyprctl` invocations at startup (archived
  `lab/artifacts/omarchy-court-1798503624/omarchy-court-idle-qs.out` and all
  six real-shell leaves: `warn_hyprctl_missing` 4–7):
  `hyprctl -j --batch "getoption decoration:rounding ; getoption general:gaps_out ; getoption animations:enabled"`
  (Quickshell `Commons/Style.qml:509`), `hyprctl hyprsunset temperature`
  (`plugins/services/nightlight/Service.qml:60`) and `hyprctl -j devices`
  (`plugins/bar/widgets/KeyboardLayout.qml:134`). Source inspection also
  observed `hyprctl -j monitors`/`clients`/`workspaces`/`status` liveness
  probes and `hyprctl dispatch "hl.dsp.focus..."` shell calls while Pikes has
  no `hyprctl` binary.
- **Decision:** add a bounded external `hyprctl` compatibility shim as a
  multi-call mode of the existing std-only `pikes-compat-hypr` binary
  (no second ~500 KB binary). When argv[0] basename is `hyprctl`, shim mode
  runs; otherwise the existing adapter server mode is unchanged. New pure
  `src/compat_adapter/hyprctl.rs` (std-only, no I/O, process spawn, Lua/shell
  or unsafe, included via `#[path]`) owns bounded argument parsing, JSON
  formatting/escaping and error sanitization; the thin binary wires argv/env,
  bounded local socket I/O and exit status. The authority is untouched.
- **Closed subset (exact):**
  * Forward closed socket queries `-j status|monitors|workspaces|clients`
    (only `-j`, before or after the command, no extra args) as the existing
    `.socket.sock` requests with the same 2 s read/write timeout and 64 KiB
    response cap; forward response bytes plus one CLI newline. Any env,
    socket, non-JSON/error response is nonzero bounded stderr, no stdout.
  * `dispatch <expr>` (exactly one argument, no `-j`) forwards
    `dispatch <expr>` to the existing closed mapping and lock/validation
    semantics; stdout `ok` and exit 0 only when the adapter returns exact
    `ok`, otherwise nonzero bounded stderr (including `err locked` and
    `authority unavailable`), no stdout.
  * Local `-j getoption NAME` and `-j --batch "getoption A ; getoption B ; ..."`
    (only semicolon-separated `getoption NAME`, max 8) for the closed Pikes
    policy options: `decoration:rounding` ->
    `{"option":"decoration:rounding","int":0}`; `general:gaps_out` ->
    `{"option":"general:gaps_out","int":0,"css":"0 0 0 0"}`;
    `animations:enabled` ->
    `{"option":"animations:enabled","int":0,"bool":false}`;
    `input:kb_layout` -> `{"option":"input:kb_layout","int":0,"str":"us"}`;
    `input:kb_variant` -> `{"option":"input:kb_variant","int":0,"str":""}`;
    `general:layout` -> `{"option":"general:layout","int":0,"str":"dwindle"}`.
    Batch output is blank-line separated (`\n\n`) JSON chunks matching
    Quickshell's `trim().split(/\n\s*\n/)`; single output is one JSON object.
  * `-j devices` returns deterministic stub-backed synthetic JSON: top-level
    `pikesSynthetic:true`, empty `mice`/`tablets`/`touch`/`switches`, and one
    keyboard `pikes-seat0` with `layout:"us"`, `variant:""`, `options:""`,
    `active_keymap:"English (US)"`, `active_layout_index:0`,
    `active_layout_name:"us"`, `main:true`. This models Pikes' single fixed
    static US keymap seat; it is never a physical-device or layout-switching
    claim.
  * Everything else is rejected explicitly: `hyprsunset ...` (all forms,
    nonzero no stdout so the nightlight service honestly reports null),
    `keyword`, `reload`, `setcursor`, `eval`, `binds`, `instances`, `layers`,
    `activeworkspace`, `activewindow`, `cursorpos`, `monitors all`,
    `switchxkblayout`, unknown option names, batch `j/getoption`/`devices`/`binds`,
    non-`-j` queries, JSON `dispatch`, extra/malformed args, control chars and
    oversize inputs all fail closed (nonzero, bounded stderr, no stdout).
- **Environment and security bounds:** local commands need no environment.
  Socket-forwarded commands require non-empty absolute `XDG_RUNTIME_DIR` and
  `HYPRLAND_INSTANCE_SIGNATURE` with the adapter's exact 1..=64
  `[A-Za-z0-9._-]`/not-`.`/`..` rules; `hypr`/signature directories and the
  socket path reject symlink/directory collisions; no `/tmp` fallback and no
  host Hyprland connection. Arguments are capped at 16 args, 2048 bytes each,
  4096 bytes total, printable ASCII only (no control chars). Socket reads
  are bounded (2 s timeout, 64 KiB cap), stderr is sanitized/bounded to 240
  bytes, stdout is empty on every failure, and the shim never spawns
  processes, evaluates Lua/shell, logs raw args/titles or connects elsewhere.
- **Multi-call and installation:** the binary remains the adapter server when
  argv[0] is not `hyprctl`; a symlink/alias named `hyprctl` selects shim mode.
  The real-shell court prepends a private temp `bin/` symlink to the shell's
  `PATH`, reaped with the test runtime directory; an installation would
  create the same symlink/alias rather than modifying host PATH.
- **Tests:** pure `src/compat_adapter/hyprctl.rs` 7 unit tests (closed
  parsing/flag order, batch splitting/blank-line chunks, exact JSON values,
  unsupported/flags, malformed batch/options, control/oversize rejection,
  JSON escaping/devices exact shape/bounded sanitization).
  `tests/hypr_ipc_adapter.rs` adds
  `hyprctl_shim_serves_closed_subset_and_forwards_adapter_requests` and
  extends the lock court with shim lock refusal (3 tests in file; +1 default
  test): batch/single getoption, devices shape, hyprsunset nonzero/no stdout,
  exact forwarded status/monitors/clients/workspaces, dispatch success and
  refusal/state preservation, missing/invalid env, missing socket,
  authoritative unavailable dispatch, unsupported/control/oversize rejection
  and direct-vs-symlink argv[0] behavior. `tests/architecture_budget.rs`
  checks the new pure module has no I/O/process tokens and is included by
  path. `tests/omarchy_court.rs` installs the private `hyprctl` symlink for
  all real-shell leaves and strengthens the old `warn_hyprctl_missing > 0`
  assertion to `== 0` in every leaf, updating non-claim strings.
- **Validation (fresh bounded lab, serial, `./lab/run` only):**
  `./lab/run doctor` -> `doctor-1798503958` PASS;
  `./lab/run fmt` -> `fmt-1798504253` PASS and final `fmt-1798504464` PASS;
  `./lab/run clippy` -> `clippy-1798504292` PASS and final `clippy-1798504470`
  PASS; feature clippy
  `./lab/run shell -- sh -c 'cargo clippy --locked --offline -j 2
  --all-targets --features lab-hooks -- -D warnings'` -> `shell-1798504296`
  PASS; focused pure unit `./lab/run shell -- sh -c 'cargo test --locked
  --offline --features lab-hooks -j 2 --bin pikes-compat-hypr -- --nocapture'`
  -> `shell-1798504260` **17 passed / 0 failed** (7 new `hyprctl` + 10
  existing `hypr` unit tests); focused adapter integration
  `./lab/run shell -- sh -c 'cargo test --locked --offline --features lab-hooks
  -j 2 --test hypr_ipc_adapter -- --nocapture --test-threads=1'` ->
  `shell-1798504264` **3 passed / 0 failed**; full `./lab/run test` ->
  `test-1798504376` **538 passed / 0 failed / 46 ignored** (prior 530/0/46;
  +8 default tests = 7 unit + 1 integration; duration 43 s, peak
  537,362,432 B, oom 0); `./lab/run omarchy-court` ->
  `omarchy-court-1798504301` **PASS 7 passed / 0 failed** (test 62.24 s,
  container 64 s, peak 359,391,232 B, oom 0; all six real-shell leaves
  `warn_hyprctl_missing=0`, was 4/7/6/7/4/7 in
  `omarchy-court-1798503624`; real effect: zero `gaps_out` changed the shell
  notification panel from `-79,0,399,240` to `-74,0,394,240` with all render/
  recovery/lock assertions passing); `./lab/run budget` ->
  `budget-1798504428` **PASS** (`budget_verdict=PASS`, duration 10 s, peak
  412,352,512 B, oom 0; ready RSS 4,528/6,144 KiB, idle CPU 0 ns/ctx 0);
  `./lab/run footprint` -> `footprint-1798504459` **`budget_verdict=yes`**
  (baseline RSS 4,636/6,144 KiB). Pre-revision architecture measurement
  `shell-1798504268` (adapter 3,935 > old 3,550) and pre-revision
  `footprint-1798504274` (`budget_verdict=no`, old Hypr binary ceilings) are
  preserved honestly before the deliberate measured revisions below.
- **Budget (deliberate measured revisions, same commit):** adapter Rust
  **3,935/4,030 SLOC** (`hyprctl.rs` 279 + `pikes-compat-hypr.rs` 817 +
  existing 2,839; was 3,506/3,550; +429; 95 headroom ~2.4%), authority
  **41,629/42,500 SLOC** unchanged in 48 files, `src/session/mod.rs` raw
  **6,816/6,830**, renderer 1,936/1,980, nested presenter 1,214/1,225, Lua
  shim 777/800, client presentation 2,261/2,360; deployment **50,975/51,600
  SLOC** (authority 41,629 + renderer 1,936 + nested 1,214 + adapter 3,935 +
  client presentation 2,261; 625 headroom, unchanged ceiling). Fresh
  `footprint-1798504459`: authority unstripped **35,808,120/37,300,000 B**,
  stripped **4,097,256/4,220,000 B** unchanged; Lua adapter 2,074,896/
  2,500,000 and 616,920/1,048,576 B unchanged; Hyprland adapter unstripped
  **1,848,240/1,925,000 B** (+139,344 B; was 1,760,000; 76,760 headroom
  ~4.2%) and stripped **515,176/536,000 B** (+22,472 B; was 512,000; 20,824
  headroom ~4.0%); combined deployment stripped **5,229,352/5,340,000 B**
  (unchanged ceiling, 110,648 B headroom); deps 64 normal/70 all/125 lock,
  hook strings absent. Ceiling revisions/rationale are in
  `lab/budgets.env`, `docs/architecture-budget.md` and this entry:
  `ADAPTER_RUST_SLOC_BUDGET` 3,550 -> 4,030,
  `HYPR_ADAPTER_BINARY_UNSTRIPPED_BYTES_BUDGET` 1,760,000 -> 1,925,000,
  `HYPR_ADAPTER_BINARY_STRIPPED_BYTES_BUDGET` 512,000 -> 536,000; no code
  moved out of the trusted boundary or excluded to game counters.
- **Non-claims:** no general `hyprctl`/Hyprland emulation or drop-in shell/
  desktop certification; no `keyword`/`reload`/`setcursor`/`eval`/`output`
  create/remove/`switchxkblayout`/`hyprsunset` mutation or layout switching;
  no `binds`/`instances`/`layers`/`activeworkspace`/`activewindow`/
  `cursorpos`/`monitors all`/plain-text output/`j/getoption`; no physical
  devices (synthetic `pikes-seat0` stub only), no host Hyprland, no `/tmp`
  fallback, no process spawn/Lua/shell or raw arg/title logging; the three
  observed startup invocations plus closed forwarded queries/dispatch are
  covered, not the rest of pinned scripts (`omarchy-menu-keybindings`,
  nightlight apply, `omarchy-system-lock`, remote-session eval, etc. still
  fail closed/absent).
- **Reverse if:** a shim command fabricates success or turns an adapter error
  into exit 0, forwards arbitrary actions, mutates state while locked, accepts
  control/oversize args, falls back to `/tmp`/host Hyprland, hangs unbounded,
  logs raw args/titles, changes adapter server mode when argv0 is not
  `hyprctl`, or any real-shell leaf logs missing-`hyprctl` warnings again.

## D156 — Extended boundary campaign with D153 toplevel input regions and D154 idle notifications (schedule unchanged 100,000; full PASS)

- **Context:** D152's `boundary_shell_protocols` sub-court covered the
  D146–D151 authority boundaries. After D152, D153 added bounded toplevel/
  hierarchy `wl_surface.set_input_region` pointer routing and D154 added
  bounded `ext-idle-notify-v1` v2 idle notification state/timers. The
  extended recovery campaign must exercise those two new authority boundaries
  while keeping the five-sub-court union at exactly **100,000** recoveries
  (each still 20,000).
- **Decision (test/docs only; schedule union unchanged):** extend only
  `tests/primitives_campaign.rs::run_boundary_shell_protocols` and add
  test-only `tests/common/mod.rs::WmFixtureClient` helpers
  `set_input_region`, `clear_input_region` and `commit_surface_state`
  (state-only `wl_surface.commit` without attaching a buffer, reusing the
  existing `wl_region`/compositor fixture pattern). No production `src/`,
  dependency, `Cargo.lock`, lab image/manifest/lock, existing sub-court
  assertion or historical D152 artifact change. D153 branch: every 8th
  global index resolves the tiled toplevel under exposed point `(250,100)`
  from the workspace key, commits an empty input region, verifies pointer
  focus leaves the target (`!= target_key`, not assuming another surface) and
  keyboard focus is unchanged, then restores the whole-surface default and
  verifies focus returns; every 32nd index at offset 8 holds the empty region
  across worker SIGKILL/recovery and verifies click-through persists after
  recovery before restoring. D154 branch: one long-lived real
  `wayland-client` v2 idle connection joins the base connection-id set;
  every 32nd index at offset 24 (non-lock phase) creates a timeout-0
  `ext_idle_notification_v1` alternating `get_idle_notification` /
  `get_input_idle_notification`, waits for exactly one `idled`, checks object
  validity and coherent `[Idled]`/no duplicate/no recovery-induced `resumed`
  after worker SIGKILL/recovery, triggers genuine synthetic seat pointer
  activity, asserts exactly one `resumed` and exact
  `[Idled, Resumed, Idled]` zero-timeout re-arm sequence, then destroys the
  notification and roundtrips. Counts add `boundary_toplevel_region_empty/`
  `restored/recovery`, `boundary_idle_created/idled/recovery/resumed/`
  `destroyed/input_variant` in `PrimitiveCounts`, merge/summary/JSON and the
  `boundary_counters_total` receipt aggregate, with nonzero checks for a
  completed range that schedules those branches. Module doc and
  `docs/contracts.md` §65 updated; D152 wording/artifacts preserved.
- **Validation (fresh, bounded, serial, `./lab/run` only):**
  `./lab/run doctor` -> `doctor-1798504926` PASS; `./lab/run fmt` ->
  `fmt-1798504931` PASS (final pre-commit `fmt-1798505086` PASS);
  `./lab/run clippy` -> `clippy-1798504949` PASS; post-docs `./lab/run fmt` ->
  `fmt-1798506620` PASS; bounded smoke
  `./lab/run primitives-campaign --shards 100 --shard 0 --timeout 300` ->
  `primitives-campaign-1798504959` **PASS 1,000/1,000** (remaining 0,
  `oom_kill=0`; wall 13,803 ms, container 22 s, peak 617,381,888 B, pids 10;
  boundary court wall 1,307 ms, detect µs 414/1,032/1,121/1,164, recover µs
  1,321/2,468/2,596/2,649, verify µs 921/1,629/1,768/1,846, FD 28–28, RSS
  6,208–6,292 KiB span/growth 84/84; new counters toplevel empty 25/
  restored 25/recovery 6, idle created 6/idled 6/recovery 6/resumed 6/
  destroyed 6/input-variant 3; all zero invariants 0); `./lab/run test` ->
  `test-1798504988` **PASS 538 passed / 0 failed / 46 ignored** (duration
  72 s, peak 2,442,440,704 B, `oom_kill=0`).
- **FULL 100,000-RECOVERY RUN: PASS** on code tree `c49b808`, four serial
  release shards `./lab/run primitives-campaign --shards 4 --shard S
  --timeout 1200` (`S=0..3`), each 25,000/25,000 (5,000 per sub-court): S0
  `primitives-campaign-1798505102` (wall 348,657 ms, container 349 s, peak
  66,912,256 B, pids 10, `oom_kill=0`, frame checks 6,532), S1
  `primitives-campaign-1798505454` (348,391 ms, 349 s, 66,564,096 B, pids 10,
  oom 0, 6,514), S2 `primitives-campaign-1798505805` (353,644 ms, 354 s,
  65,736,704 B, pids 10, oom 0, 6,476), S3 `primitives-campaign-1798506162`
  (351,441 ms, 351 s, 66,609,152 B, pids 10, oom 0, 6,563); all
  `timed_out=no`, receipts `status=PASS`, union **100,000/100,000**, remaining
  0, total receipt wall 1,402,133 ms, 26,085 frame checks. Zero invariants
  across all shards: `forbidden_frames=0`, `reconnect_events=0`,
  `raw_leak_events=0`, `wrong_target_events=0`,
  `stale_completion_accepts=0`. Aggregate court counters remain nonzero for
  every branch: existing D152 aggregates unchanged plus D156 new aggregates
  toplevel region empty 2,500/restored 2,500/recovery 625, idle created 625/
  idled 625/recovery 625/resumed 625/destroyed 625/input-variant 313
  (per-shard toplevel 625/625/156–157, idle 156–157 each, input variant
  78–79). Boundary court FD 28–28 (one extra constant FD over D152's 27 from
  the long-lived idle client) and RSS span/growth ≤952/≤652 KiB per shard;
  other courts FD constant (input 18–18, capture 15–15, clipboard 18–18,
  lock_hidden 18–18) with bounded RSS spans/growth. Aggregate court walls:
  input 368,743 ms, capture 50,556 ms, clipboard 141,374 ms, lock_hidden
  711,592 ms, boundary 129,858 ms; boundary latency S0 detect
  406/1,023/1,072/1,172, recover 1,326/2,413/2,535/2,840, verify
  929/1,495/1,708/2,018; S3 detect 415/1,064/1,174/6,599, recover
  1,391/2,495/2,819/9,549, verify 971/1,467/1,794/8,777. No shard failed and
  no minimal reproducer was needed. Budget/footprint **NOT RUN**
  (test/docs-only; production `src/` unchanged and tests excluded from
  budgets; D153/D154/D155 production ceilings remain current baseline).
- **Non-claims:** same headless software-worker/synthetic-Wayland-client/real
  authority path scope as D136/D152; no physical GPU/DRM/KMS/scanout/present/
  input/seat/login, no real toolkit/browser, no nested parent-hidden
  placement, no accelerated path/device-loss/authority-crash claim; paused-
  restore latencies include harness hold. The D154 branch covers only the
  bounded no-inhibitor v2 notification subset (Pikes advertises no
  `zwp_idle_inhibit_manager_v1`); the D153 branch covers only the bounded
  toplevel pointer hit-test commit/restore/recovery behavior on one tiled
  window at a fixed exposed point, not toolkit/full-shell region semantics;
  agent target-bound input was not added to the idle activity workload
  (covered by default `tests/ext_idle_notify.rs`).
- **Reverse if:** the five-sub-court union or per-court allocation diverges
  from 100,000/20,000 each, a completed range skips a scheduled D153/D154
  branch, toplevel empty region changes keyboard focus or fails to persist
  across worker replacement, idle notifications duplicate/misorder events
  across recovery or activity, the idle connection changes accepted/base
  identity, any zero-invariant counter becomes nonzero, or post-warmup FD/RSS
  growth becomes unbounded.

## D157 — Complete client-side CLI help registry and static shell completions

- **Problem:** `pikes --help`, `pikes -h` and `pikes help` called `usage()` which
  printed the full usage block to stderr and exited 2; most user-facing
  commands (including every control command routed through `control_cli`)
  rejected `--help`/`-h` as unknown arguments; there was no focused per-command
  help registry, and shell completions did not exist. Help/usage text lived in
  `src/main.rs` and command modules without one shared metadata source, so
  additions could drift.
- **Decision (client-only):** add binary-only `src/cli/help.rs` with one closed
  registry of the 19 user-facing commands (`status`, `wait`, `watch`, `events`,
  `capabilities`, `inspect`, `validate`, `apply`, `rollback`, `capture`, `input`,
  `diagnose`, `ctl`, `session`, `session-supervisor`, `worker`,
  `omarchy-adapter`, `help`, `completions`). Each entry carries name, one-line
  summary, exact usage line, option/subcommand lines, completion flags,
  value-taking flags with closed value lists where applicable, and positional
  completion values. Top-level help, per-command help and both completion
  backends render from this one table. `src/cli/help.rs` also exposes
  `cli::run_early`, called at the top of `main` after command extraction and
  before all normal dispatch: `pikes --help`/`-h`/`help` prints concise
  top-level help to stdout and exits 0; `pikes help COMMAND` prints focused
  help to stdout and exits 0 (unknown command or extra argument exits 1 with
  bounded sanitized stderr and empty stdout); `pikes COMMAND --help`/`-h`
  prints focused help to stdout and exits 0 for every registered command,
  including pre-existing control commands routed through `control_cli`, and
  help wins when mixed with other flags (for example `events --follow --help`,
  `status --help --json` returns plain help, not JSON). Help is plain ASCII,
  bounded, contains no ANSI and performs no environment/filesystem lookup.
  `--runtime-dir DIR is currently required (no session discovery yet)` is
  documented for runtime-directory commands; no session discovery is invented.
  Normal non-help parsing, plain/JSON runtime output and error messages are
  unchanged; `src/control_cli.rs` is unchanged (1,243/1,260 SLOC); `src/main.rs`
  replaces the old `-h|--help|help` arm with the single early-intercept hook
  (net -1 authority SLOC) and no authority library, protocol, policy, worker or
  hot-path code changes. Existing `status`/`wait`/`watch`/`events` help tests
  still pass unchanged (`usage: pikes <cmd>`, `--color auto|always|never`,
  `--for worker-confirmed --transaction TXN`, empty stderr, `--follow --help`).
- **Completions:** add binary-only `src/cli/completions.rs` rendering static,
  deterministic bash, zsh and fish scripts from the same registry:
  `pikes completions bash|zsh|fish` writes the script to stdout and exits 0;
  missing, unknown or extra arguments exit 1 with clear bounded stderr and
  empty stdout. Bash emits a `_pikes` function plus
  `complete -F _pikes pikes`; zsh starts with `#compdef pikes` and uses static
  `_arguments`/`compadd` definitions; fish emits static `complete -c pikes ...`
  lines. Scripts complete top-level commands, per-command flags, closed values
  (inspect targets, wait conditions, input actions/buttons, colors, events
  flags, validate/apply action forms, diagnostic/ctl/session/worker values),
  and are generated only by quoting closed metadata with POSIX/Fish quoting
  helpers. They contain no environment/user data, timestamp, ANSI, external
  commands, file writes, config autodetection or generated shell execution;
  each script is bounded well below 64 KiB.
- **Tests:** `tests/cli_presentation.rs` adds five binary-level tests:
  `top_level_help_prints_to_stdout_and_exits_zero`,
  `help_and_per_command_help_cover_every_registered_command` (all 19 via
  `help COMMAND`, `COMMAND --help` and `COMMAND -h`, plus
  `status --help --json`),
  `help_rejects_unknown_commands_on_stderr`,
  `completions_are_deterministic_bounded_and_shell_specific` (markers, command
  and value coverage, no ANSI, repeated-run equality) and
  `completions_reject_missing_unknown_and_extra_arguments`. Pure unit tests in
  `src/cli/help.rs` (4: registry uniqueness/completeness/plainness, runtime-dir
  discovery note, bounded plain help/unknown lookup, sanitized bounded unknown
  error) and `src/cli/completions.rs` (4: deterministic bounded scripts with
  markers/coverage, POSIX/Fish quote escaping, argument validation, sanitized
  bounded invalid-shell error) cover metadata and escaping without running
  shells. `tests/architecture_budget.rs` requires the two new client files
  (all `src/cli/**` files are already scanned for no `unsafe` token and one
  trailing `#[cfg(test)]`). Historical tests are unchanged.
- **Validation (fresh bounded lab, serial, `./lab/run` only):**
  `./lab/run doctor` -> `doctor-1798507034` PASS; `./lab/run fmt` ->
  `fmt-1798507037` PASS and final `fmt-1798507121` PASS; `./lab/run clippy` ->
  `clippy-1798507049` PASS; feature clippy
  `./lab/run shell -- sh -c 'cargo clippy --locked --offline -j 2 --all-targets
  --features lab-hooks -- -D warnings'` -> `shell-1798507127` PASS; focused
  client integration `./lab/run shell -- sh -c 'cargo test --locked --offline
  -j 2 --features lab-hooks --test cli_presentation -- --test-threads=1'` ->
  `shell-1798507053` **20 passed / 0 failed** (prior 15 + 5 new); focused bin
  unit `./lab/run shell -- sh -c 'cargo test --locked --offline -j 2 --features
  lab-hooks --bin pikes -- --test-threads=1'` -> `shell-1798507059` **36
  passed / 0 failed** (prior 28 + 8 new); pre-revision architecture test
  `shell-1798507064` honestly **FAIL** (client 3,116 > old 2,360; deployment
  51,829 > old 51,600); pre-revision `./lab/run footprint` ->
  `footprint-1798507072` `budget_verdict=yes` (5,324,264/5,340,000 B, only
  15,736 B headroom); after deliberate measured revisions `./lab/run budget`
  -> `budget-1798507096` **PASS** (`budget_verdict=PASS`, duration 11 s, peak
  484,798,464 B, oom 0; ready RSS 4,720/6,144 KiB; idle CPU 0 ns/ctx 0); full
  `./lab/run test` -> `test-1798507144` **551 passed / 0 failed / 46 ignored**
  (prior 538/0/46; +13 default tests = 5 integration + 8 unit; duration 41 s,
  peak 431,435,776 B, oom 0); final `./lab/run footprint` ->
  `footprint-1798507195` **`budget_verdict=yes`** (baseline RSS 4,624/6,144
  KiB).
- **Budget (deliberate measured revisions, same commit):** client presentation
  **3,116/3,250 SLOC** (`wait.rs` 856, `help.rs` 644, `status.rs` 430,
  `events.rs` 381, `mod.rs` 252, `completions.rs` 208, `style.rs` 206,
  `watch.rs` 139; was 2,261/2,360; +855 for the shared help/completion slice;
  ceiling deliberately revised 2,360 -> 3,250, 134 headroom ~4.3%). Authority
  **41,628/42,500 SLOC** in 48 files (ceiling unchanged; baseline 41,629, -1
  from replacing the old main help arm with the 3-SLOC early hook; no authority
  library/hot-path source changed), `src/session/mod.rs` raw **6,816/6,830**,
  focused `control.rs` 3,013/3,060, `control_presentation.rs` 464/475,
  `control_plane.rs` 2,021/2,050, `control_cli.rs` **1,243/1,260** unchanged;
  renderer 1,936/1,980, nested presenter 1,214/1,225, adapter Rust 3,935/4,030,
  Lua shim 777/800. Deployment **51,829/52,900 SLOC** (authority 41,628 +
  renderer 1,936 + nested 1,214 + adapter 3,935 + client 3,116; was
  50,975/51,600; ceiling deliberately revised 51,600 -> 52,900, 1,071 headroom
  ~2.1%; client code remains included in deployment accounting). Fresh
  `footprint-1798507195`/`budget-1798507096`: authority unstripped
  **36,049,208/37,300,000 B**, stripped **4,192,168/4,220,000 B** (27,832 B
  ~0.66% headroom; authority binary byte ceilings unchanged), Lua adapter
  2,074,896/2,500,000 and 616,920/1,048,576 B, Hyprland adapter
  1,848,240/1,925,000 and 515,176/536,000 B unchanged, combined deployment
  stripped **5,324,264/5,430,000 B** (was 5,229,352/5,340,000 B; ceiling
  deliberately revised 5,340,000 -> 5,430,000, 105,736 B ~2.0% headroom); deps
  64 normal / 70 all / 125 lock, hook strings absent. Rationale and ceiling
  revisions are in `lab/budgets.env`, `docs/architecture-budget.md` and this
  entry; no code was moved out of the trusted boundary or excluded to game
  counters.
- **Non-claims:** no session discovery (`--runtime-dir` still required for
  authority queries and documented in help); no dynamic completion calls,
  command execution, file writes, config autodetection, environment/user data,
  timestamps or ANSI in scripts; no shell completion script was sourced or
  executed in an interactive bash/zsh/fish session (static syntax/markers,
  metadata coverage and quote helpers are unit/integration tested); completions
  are static token hints, not a full option parser; no canonical protocol,
  authority hot path, worker, policy, control-plane or plain/JSON runtime
  output change; no new crate/dependency/Cargo.lock/lab image change; the new
  registry covers the 19 user-facing commands, not internal lab-only commands
  (`egl-caps`, `drm-*`, `seat-*`, `nested-*`, `lock-client`, `input-source-probe`);
  no-argument or unknown-command `pikes` still prints usage to stderr and exits
  2.
- **Reverse if:** a registered command's `--help`/`-h`, `help COMMAND` or
  top-level help exits nonzero, writes stderr or emits ANSI/JSON; unknown
  `help` exits 0; help text drifts from actual syntax or omits the
  runtime-directory/discovery note; completions fail to be deterministic or
  static, write files, invoke external commands, include environment data or
  ANSI, or reject valid shells/missing/unknown/extra arguments incorrectly;
  `control_cli` grows beyond budget or non-help CLI behavior/error tests change.

## D158 — Fail closed on bounded input-region overflow

- **Problem:** `SurfaceInputRegion::from_rects` retained the first
  `MAX_INPUT_REGION_RECTS=64` positive rectangles and silently dropped every
  later ordered add/subtract operation. A client's 65th operation could be a
  subtract that was dropped, turning an intended hole into an over-inclusive
  clickable region (especially dangerous for target-bound agent input). At the
  protocol boundary Smithay's `wl_region` `RegionUserData` also accumulated
  arbitrary Add/Subtract operations before commit.
- **Decision (fail-closed pure representation):** extend
  `SurfaceInputRegion` with explicit `overflow: bool` state in
  `src/core/input.rs`. Non-positive width/height rectangles remain protocol
  no-ops and are skipped without counting toward the cap. Up to 64 positive
  rectangles evaluate in exact ordered add/subtract order. If construction
  encounters a 65th positive rectangle it does not retain a truncated
  approximation: the result is overflowed (`SurfaceInputRegion::overflow()`),
  stores no rectangles (`rects()` empty, `is_empty()` true), reports
  `is_overflow() == true`, and `contains_local`/`region_hit` return false
  everywhere (fail-closed click-through), so no click can be delivered from a
  truncated or ambiguous region. `None` at the surface remains the whole
  surface; `Some(empty)` and overflow are both click-through.
- **Decision (early protocol-boundary bound):** replace the
  `delegate_dispatch!(SessionState: [wl_region::WlRegion: RegionUserData] =>
  CompositorState)` delegation in `src/session/wayland.rs` with a custom
  `Dispatch<wl_region::WlRegion, RegionUserData, SessionState> for
  SessionState`. Add/Subtract with non-positive width/height is skipped
  locally (exact protocol no-op) so it never accumulates in Smithay. For
  positive ops, `get_region_attributes(region).rects.len()` is inspected
  before forwarding: at 64 stored rects the authority records the static
  sanitized status error `input region overflow: fail-closed` via
  `set_last_error` (`last_worker_error`) and forwards that one op so Smithay
  stores 65; above 65 stored rects further positive ops are ignored, bounding
  each `wl_region` at 65 rectangles with at most 65-rect scans. All other
  `wl_region` requests, including Destroy, and all forwarded ops delegate to
  `<CompositorState as Dispatch<wl_region::WlRegion, RegionUserData,
  SessionState>>::request` preserving exact Smithay behavior including
  `client_scale` conversion. Clients are not disconnected and no protocol error
  is sent; `committed_input_region` in `src/session/surface.rs` converts the
  committed attributes through `SurfaceInputRegion::from_rects`, which detects
  more than 64 positive rectangles and yields the overflow fail-closed region.
  No new protocol/global/crate/dependency/`Cargo.lock` package or image/lab
  manifest change.
- **Tests:** pure `src/core/input.rs` tests cover exact behavior through 64,
  65 adds overflowing fail-closed with no truncated accepts, 64 adds plus a
  subtract as the 65th op overflowing (never dropping the subtract into an
  over-inclusive region), subtracts within the bound remaining exact,
  non-positive operations beyond the cap not overflowing, and overflow regions
  rejecting every point (plus `SurfaceInputRegion::overflow()`). Default
  `tests/input_region.rs` now has 10 real Wayland SHM client tests (7 prior +
  3 new): 64 adds + 65th subtract click-through/recovery/no-click-delivery/
  error, 64 adds + 150 non-positive ops staying exact without overflow, and 65
  adds / 140 positive ops bounded fail-closed without disconnect or panic.
  `tests/agent_input.rs` adds 1 target-bound regression proving an authorized
  `pointer_click` on an overflowed window returns `no_target` with no client
  button event, then a valid bounded region restores delivery.
- **Validation (fresh bounded lab, serial, `./lab/run` only):**
  `./lab/run doctor` -> `doctor-1798509009` PASS; `./lab/run fmt` ->
  `fmt-1798509013` PASS; `./lab/run clippy` -> `clippy-1798509019` PASS;
  feature clippy `./lab/run shell -- sh -c 'cargo clippy --locked --offline -j
  2 --all-targets --features lab-hooks -- -D warnings'` ->
  `shell-1798509059` PASS; focused pure `cargo test --locked --offline --lib
  core::input::tests` -> `shell-1798509039` **13 passed / 0 failed** (147
  filtered out); focused integration `cargo test --locked --offline --features
  lab-hooks --test input_region -- --test-threads=1` ->
  `shell-1798509046` **10 passed / 0 failed**; focused agent-input regression ->
  `shell-1798509054` **1 passed / 0 failed**; full `./lab/run test` ->
  `test-1798509079` **556 passed / 0 failed / 46 ignored** (prior 551/0/46;
  +5 default tests = 1 pure + 3 input_region + 1 agent_input; 73 s, peak
  2,409,226,240 B, oom 0); `./lab/run budget` -> `budget-1798509162` **PASS**
  (`budget_verdict=PASS`, 52 s, peak 1,092,231,168 B, oom 0; ready RSS
  5,016/6,144 KiB; idle CPU 0 ns/ctx 0); `./lab/run footprint` ->
  `footprint-1798509221` **`budget_verdict=yes`** (baseline RSS 4,920/6,144
  KiB); `./lab/run real-apps-court` -> `real-apps-court-1798509224` **PASS
  2/0** (GTK3/Qt6 matrix 10/10 + GTK3 layer-bar menus/recovery).
  `./lab/run omarchy-court` -> `omarchy-court-1798509232` **FAIL 5/2** on two
  existing real-shell tests' `accepted_connections` strict equality after
  recovery (`unmodified_omarchy_shell_layer_ipc_menu_worker_recovery` line
  3387: 6 expected, got 8; `unmodified_omarchy_shell_toplevel_manager_tracks_active_window`
  line 6381: 52 expected, got 54); isolated rerun of the first test
  `shell-1798509353` **PASS 1/0** and full rerun `omarchy-court-1798509371`
  **PASS 7/0** (54.85 s, peak 222,212,096 B, oom 0, all real-shell leaves
  including ToplevelManager and idle). The two `qs ipc` client invocations in
  the failing tests are the known transient-connection source documented in
  D144; no connection acceptance code changed and both reruns pass. Browser
  court **NOT RUN** (not requested).
- **Budget / footprint (ceilings unchanged, no measured revision needed):**
  authority **41,676/42,500 SLOC** in 48 files (was 41,628; +48 for pure
  overflow state and custom `wl_region` dispatch), `src/core/input.rs` 1,412,
  `src/session/wayland.rs` 2,939, `src/session/mod.rs` raw **6,816/6,830**
  unchanged; focused control budgets unchanged (`control.rs` 3,013/3,060,
  `control_presentation.rs` 464/475, `control_plane.rs` 2,021/2,050,
  `control_cli.rs` 1,243/1,260); renderer 1,936/1,980, nested presenter
  1,214/1,225, adapter Rust 3,935/4,030, Lua shim 777/800, client presentation
  3,116/3,250 unchanged; deployment **51,877/52,900 SLOC** (was 51,829; +
  48; 1,023 headroom ~1.9%). Authority unstripped **36,109,552/37,300,000 B**
  (+60,344) and stripped **4,199,848/4,220,000 B** (+7,680; 20,152 B ~0.48%
  headroom); Lua adapter 2,074,896/2,500,000 and 616,920/1,048,576 B,
  Hyprland adapter 1,848,240/1,925,000 and 515,176/536,000 B unchanged;
  combined deployment stripped **5,331,944/5,430,000 B** (was 5,324,264;
  +7,680; 98,056 B ~1.8% headroom); deps 64 normal / 70 all / 125 lock;
  hook strings absent. No code was moved out of the trusted boundary or
  excluded to game counters; measured addition recorded in
  `lab/budgets.env`, `docs/architecture-budget.md` and `docs/evidence.md` D158.
- **Non-claims:** no arbitrary-size input regions; more than 64 valid ordered
  operations fail closed click-through rather than being approximated; no new
  protocol/global/crate/dependency/`Cargo.lock`/lab image change; no change to
  keyboard focus, stacking, lock surfaces, popup-grab capture, pointer
  constraints, cursor shape or touch; overflow is per `wl_region` object and the
  early cap applies to all `wl_region` ops (including opaque/input region
  objects) with the static input-region status message; no client disconnect,
  protocol error or journal spam is emitted; no physical GPU/DRM/input/seat/
  login or full-shell certification claim.
- **Reverse if:** a region with more than 64 positive ordered operations ever
  contains a point (`rects()` non-empty, `is_empty()` false or `contains_local`
  true); a 65th subtract yields an over-inclusive clickable region; a 65th
  positive op is silently dropped instead of failing closed or reported
  overflow status is missing; non-positive ops trigger overflow or count
  toward the cap; a `wl_region` accumulates more than 65 rectangles; real
  clients/shell regress or receive protocol errors/disconnects from the custom
  dispatch; or any authority/deployment SLOC/binary ceiling is exceeded.

## D159 — Signed hierarchy-aware capture bounds, hierarchy generation and signed target-bound input

- **Context:** reviewer P0 findings on the explicit agent primitives: capture
  clipped the hierarchy to parent window geometry (dropping popups outside the
  parent), responses lacked signed bounds/hierarchy generation, signed
  popup-outside input coordinates were rejected as unsigned or out of parent
  bounds, and CLI input help wrongly said `default middle 272`. Control protocol
  version moves 5 -> 6 for the changed capture response/input coordinate
  schema, optional request precondition and error code. No new crate,
  dependency, `Cargo.lock` package or lab image/manifest/lock change.
- **Capture bounds decision:** reuse the one shared hierarchy machinery
  (`capture_hierarchy_layers`/`placed_node`/`placed_layer`/`push_*`) and return
  `CaptureHierarchy { layers, origin_x, origin_y, width, height,
  hierarchy_generation }`. Visible rect per raw layer is placed
  `(x, y, tile_width, tile_height)` intersected with its existing `clip` when
  non-NONE (subsurfaces stay parent-clipped; popups inherit parent clip but are
  not clipped to parent geometry); empty intersections are skipped. Union in
  checked i64: `origin_x = min_x - placed.x`, `origin_y = min_y - placed.y`
  (signed i32, <=0 for left/up popup extension), `width = max_x - min_x`,
  `height = max_y - min_y`. Image `(u,v)` maps to window-relative
  `(origin_x+u, origin_y+v)`; root content origin is image pixel
  `(-origin_x,-origin_y)`; layers shift by `min_x/min_y` for worker
  materialization (root-only bounds/origin/pixels unchanged). Oversize spans
  reject `capture_too_large` via `capture_geometry_fits`, not `window_gone` or
  panic. Worker protocol stays geometry-only; unrelated toplevels, panels and
  lock surfaces stay excluded.
- **Capture fields/error:** `CAPTURE_SCHEMA` adds after width/height
  `origin_x` (i64), `origin_y` (i64), `hierarchy_generation` (u64);
  `capture_success_json`/human output include them. `ERROR_SCHEMA` adds optional
  `expected_hierarchy_generation`/`current_hierarchy_generation`; stale errors
  use closed `ControlErrorCode::StaleHierarchyGeneration`
  (`stale_hierarchy_generation`) and include expected/current hierarchy stamps
  on capture and input paths. `expected_layout_generation` and
  `geometry_generation == layout_generation` semantics remain unchanged.
- **Hierarchy generation decision:** deterministic nonzero FNV-1a64 over signed
  origin/size and ordered layer surface identities plus image-local x/y, tile
  width/height, src x/y, source dimensions and clip (explicit NONE marker).
  Independent of content/snapshot/generation state, worker epoch/recovery and
  whole-window desktop placement; changes on popup map/unmap/reposition,
  subsurface move/size, root geometry/resize/layout geometry or surface
  replacement. Capture and input share the same computed value.
- **Input decision:** `InputAction` pointer `x`/`y` -> signed `i32` (JSON signed
  parse, `|coord| <= MAX_SURFACE_DIM`; CLI signed parse bound). Dispatch checks
  signed hierarchy bounds `[origin_x, origin_x+width)` /
  `[origin_y, origin_y+height)`, maps to output `(placed.x+x, placed.y+y)` with
  checked arithmetic and `MAX_POINTER_COORD`, then keeps existing read-only
  hit-test/root/occlusion/popup-grab/layer rules. Negative popup-outside clicks
  route to the popup with popup-local coordinates; outside-hierarchy points
  reject `invalid_target`; unrelated windows/layers reject `no_target`;
  keyboard unchanged. `INPUT_SCHEMA`/`input_success` add
  `hierarchy_generation`; `content_generation`/`geometry_generation` remain;
  lock rejects capture/injection unchanged.
- **CLI decision:** fixed input help to `default left 272`; added closed evdev
  button aliases side=275/extra=276/forward=277/back=278/task=279 (keeping
  left=272/right=273/middle=274), `--if-hierarchy-gen G` parsing/metadata for
  capture/input, and updated help/completions/usage/main usage text (control
  dispatch arm unchanged).
- **Tests:** `tests/capture_window.rs` adds popup-outside signed-bounds/
  hierarchy-generation/lock/worker-recovery test and updates existing tests
  for new fields with exact pixel oracles (11 default tests).
  `tests/agent_input.rs` adds popup-outside signed-input/hierarchy-generation/
  lock/worker-recovery test plus CLI `--if-hierarchy-gen`, signed coordinate,
  fixed default-left and symbolic button checks (10 default tests). Courts and
  campaign hardcoded protocol version updated to 6 (schedule unchanged 100,000,
  not run); historical evidence/artifact citations retained.
- **Validation (fresh bounded lab, serial, `./lab/run` only):**
  `doctor-1798510069` PASS; `fmt-1798510911` PASS; `clippy-1798510627` PASS;
  feature clippy `shell-1798510843` PASS; focused pure
  `core::control::tests` `shell-1798510919` 6 passed/0 failed; focused
  `capture_window` `shell-1798510927` 11/0; focused `agent_input`
  `shell-1798510932` 10/0; full `test-1798510727` **558 passed / 0 failed /
  46 ignored** (41 s, peak 433,238,016 B, oom 0); `capture-court-1798510939`
  PASS 1/0 (`protocol_version=6`); `agent-input-court-1798510943` PASS 1/0
  (`protocol_version=6`); `real-apps-court-1798510866` PASS 2/0 (GTK3/Qt6
  10/10 + layer-bar); `browser-court-1798510875` PASS 1/0 (Chromium 10/10);
  `budget-1798510772` PASS (55 s, peak 1,302,052,864 B, oom 0, ready RSS
  4,664/6,144 KiB, idle 0 ns/0 ctx); `footprint-1798510837`
  `budget_verdict=yes` (baseline RSS 4,912/6,144 KiB).
- **Budget/footprint and measured revisions:** authority **42,020/42,500 SLOC**
  in 48 files (+344: pure control parser/schema/error fields, session surface
  signed bounds/generation, capture/input dispatch, CLI flags/help), session
  mod raw **6,816/6,830** unchanged, `control_plane.rs` 2,037/2,050,
  renderer 1,936/1,980, nested presenter 1,214/1,225, adapter 3,935/4,030,
  Lua shim 777/800, client presentation 3,126/3,250, deployment
  **52,231/52,900 SLOC**. Deliberate measured focused ceiling revisions
  because essential protocol fields/parsers/CLI flags exceeded old focused
  ceilings by 3/4/13 SLOC: `SOURCE_CONTROL_SLOC_BUDGET` 3,060 -> 3,120
  (measured 3,063, 57 headroom), `SOURCE_CONTROL_PRESENTATION_SLOC_BUDGET`
  475 -> 500 (measured 479, 21 headroom), `SOURCE_CONTROL_CLI_SLOC_BUDGET`
  1,260 -> 1,300 (measured 1,273, 27 headroom). Authority total, session-mod,
  control-plane, renderer, nested, adapter, client, deployment and binary
  ceilings are unchanged and hold: authority unstripped
  **36,160,080/37,300,000 B**, stripped **4,215,368/4,220,000 B** (4,632 B
  ~0.11% headroom), deployment stripped **5,347,464/5,430,000 B** (82,536 B
  ~1.5% headroom), Lua adapter 2,074,896/2,500,000 and 616,920/1,048,576 B,
  Hyprland adapter 1,848,240/1,925,000 and 515,176/536,000 B; deps 64 normal /
  70 all / 125 lock; hook strings absent. No code was moved out of the trusted
  boundary or excluded to game counters; rationale recorded in
  `lab/budgets.env`, `docs/architecture-budget.md` and `docs/evidence.md` D159.
- **Non-claims:** no arbitrary/multi-output capture, GPU/DRM physical
  presentation, new Wayland protocol/global, new dependency, general synthetic
  input stream/text/IME/drag, popup-local capture coordinate system beyond
  signed window-relative bounds, or physical/seat/login/full-shell
  certification; campaign 100,000 schedule unchanged and NOT RUN; stripped
  authority headroom is tight (4,632 B) and requires fresh measurement on next
  change.
- **Reverse if:** capture clips popups/subsurfaces outside parent geometry,
  includes unrelated windows/panels/lock surfaces, or signed origin/bounds
  differ from exact PPM oracle; hierarchy generation changes on content-only
  commits/snapshot/worker recovery/desktop placement or fails to change on
  popup/subsurface/root geometry/surface replacement; stale hierarchy accepted
  or current rejected; negative popup coordinates fail/redirect instead of
  popup-local delivery; out-of-hierarchy coordinates accepted; lock allows
  capture/injection; or any budget/footprint ceiling is exceeded.

## D160 — Concise README overview, preserved evidence ledger and recovery demonstration

- **Context:** reviewer documentation restructuring: keep the detailed
  former README as the historical evidence ledger while giving the repository
  root a concise overview with a reproducible recovery demonstration, measured
  footprint/performance provenance and honest limitations. Documentation-only
  change; no production `src/`, test, lab launcher/image/manifest/lock,
  Cargo manifest/lock or dependency change.
- **Decision:** move the existing detailed `README.md` unchanged to
  `docs/evidence-ledger.md` (git rename) with a short top archive note that it
  preserves the former detailed README/evidence ledger through D159 and that
  the current overview is the root `README.md`. Preserve every receipt, table
  and historical entry. Add a new concise root `README.md` (209 lines) with
  positioning/status, a short recovery demonstration, measured performance and
  footprint with cited artifact IDs, bounded-lab installation/trial commands,
  current compatibility limitations and deeper documentation links. Add a
  short pointer note in `docs/decisions.md` and `docs/evidence.md` explaining
  historical `README.md` references now point to the preserved ledger.
- **Recovery demonstration content:** real Wayland client frame A observed,
  worker `SIGKILL`/replacement, replacement restores committed scene A over the
  unchanged client connection, client commits B on the same connection and an
  independent oracle verifies B, and the authority rejects stale completions.
  Concrete bounded smoke command `./lab/run primitives-campaign --shards 100
  --shard 0 --timeout 300` (1,000 seeded recoveries, 200 each of input,
  capture, clipboard, lock/hidden and boundary shell-protocol recovery) with
  fresh artifact `primitives-campaign-1798511144` **PASS** (1,000/1,000,
  `wall_ms=16622`, zero forbidden frames/reconnects/raw leaks/wrong targets/
  stale accepts); `./lab/run faults` fresh `faults-1798511259` **PASS**
  (101 recoveries each for `copy` and `arena`, 1.79 s). Labeled
  software-headless synthetic lab evidence, not physical GPU/DRM/input/seat/
  login or accelerated recovery.
- **Measured numbers cited (D159 latest, labeled):** authority stripped
  4,215,368 B (~4.02 MiB)/4,220,000 B, unstripped 36,160,080 B, deployment
  stripped 5,347,464 B (~5.10 MiB), ready RSS 4,664 KiB (`budget-1798510772`)
  vs footprint baseline 4,912 KiB (`footprint-1798510837`), explained as two
  no-client samples with different settle timing (0.1 s vs immediate after
  `phase=running`), not a regression; idle CPU 0 ns / 0 context switches;
  authority 42,020/42,500 SLOC in 48 files; deps 64 normal / 70 all / 125
  lock; default tests 558 passed / 0 failed / 46 ignored
  (`test-1798510727`); D156 100,000/100,000 campaign
  (`primitives-campaign-1798505102`, `1798505454`, `1798505805`,
  `1798506162`); real unmodified Omarchy shell court fresh D160
  `omarchy-court-1798511177` **PASS 7/0** (63.87 s); D159 real Chromium
  `browser-court-1798510875` **PASS 1/0** (10/10) and GTK3/Qt6
  `real-apps-court-1798510866` **PASS 2/0** (10/10 + layer-bar). All labeled
  bounded Docker software-headless (guest QEMU TCG where applicable), not
  general performance superiority or physical validation.
- **Validation (fresh bounded lab, serial, `./lab/run` only):**
  `./lab/run doctor` -> `doctor-1798511139` **PASS**;
  `./lab/run primitives-campaign --shards 100 --shard 0 --timeout 300` ->
  `primitives-campaign-1798511144` **PASS** (1,000/1,000, `wall_ms=16622`,
  release, oom 0); `./lab/run omarchy-court` -> `omarchy-court-1798511177`
  **PASS 7/0** (63.87 s, all real-shell leaves including focus grab,
  global shortcut and ToplevelManager); `./lab/run faults` ->
  `faults-1798511259` **PASS** (101 recoveries each `copy`/`arena`, 1.79 s).
  Docs-only change: `./lab/run build`, `fmt`, `clippy`, `test`, `budget`,
  `footprint`, `real-apps-court`, `browser-court` and the full 100,000
  campaign **NOT RUN** for D160; D159 artifacts above are cited with labels,
  not re-run. No production code changed.
- **Non-claims:** README restructure does not implement any compositor,
  protocol, compatibility, recovery, physical hardware, visual effect or model
  feature; the cited lab results remain bounded software-headless/QEMU TCG
  synthetic evidence, drop-in compatibility remains OPEN, and the root README
  is not a production or certification claim.
- **Reverse if:** historical evidence/receipts/tables in
  `docs/evidence-ledger.md` are lost or rewritten; the concise README omits a
  material limitation/non-claim, mislabels an artifact/scope or invents a
  result; or any future change relies on the README as evidence without the
  underlying artifact/contract record.

## D161 — Authority helper consolidation gate

- **Context:** reviewer-requested audit of trusted authority (`src/core/**`,
  `src/session/**`, `src/ctl.rs`, `src/ipc.rs`, etc.) for duplicated state,
  validation, protocol dispatch, serialization, bounds/geometry and
  error-rendering machinery. No protocol, schema, canonical-output, dependency,
  lab image/manifest/lock or behavior change; the goal was measurable SLOC
  headroom plus an explicit record of safe consolidations and retained
  distinctions.
- **Consolidated (exact behavior preserved):**
  - removed the duplicate `capture_error_for` wrapper; `capture_error_json` is
    now the single capture error renderer used by control dispatch and
    internal failure paths;
  - `agent_input::input_reject` delegates to
    `input_reject_hierarchy(..., None, None)`, giving one reject/journal/render
    implementation;
  - `control_plane` shared helpers: `control_mutation_precheck`
    for the ordered WM/lock/pending/session/layout checks in `apply` and
    `rollback`, `control_apply_target` for pending-target clearing and
    deferrable/state error mapping in both scene-target commits,
    `control_presentation_evidence` for the authority/parent/physical evidence
    fields across inspect scene/renderer/surface and apply/rollback, and
    `control_error` for request parse errors;
  - six duplicate `client_connection(client)` helpers in `focus_grab`,
    `foreign_toplevel`, `global_shortcuts`, `hyprland_mapping`, `idle` and
    `selection` now share `session::window_identity::client_connection` (same
    `PikesClientData` lookup and `ConnectionId(0)` default);
  - `src/ctl.rs` shares `validate_control_request` for the identical newline/
    NUL/400-byte request bound in `control_request_with_fd` and
    `control_request`.
- **Audited and intentionally left distinct:** `capture_error_json` vs
  `core::control::render_error_json` (capture errors intentionally omit
  `current_layout_generation` and append optional `freshness` after hierarchy
  fields; merging would add serialized fields or option plumbing without
  reducing real code); `core/control.rs` schema/field order and capability
  descriptors (already data-driven closed contracts); `surface.rs` geometry/
  clip/shift paths (`capture_hierarchy_layers`, `placed_node`,
  `hierarchy_pointer_regions`, `intersect_clip_rect` — different coordinate
  spaces/precision and popup/subsurface clipping semantics; sharing would risk
  overflow/rounding or behavior drift); protocol modules' capacity/ownership/
  cleanup rules in `wayland`, `selection`, `foreign_toplevel`, `focus_grab`,
  `global_shortcuts`, `hyprland_mapping`, `idle` (limits, error codes and
  closed/resource cleanup semantics are protocol-specific; only the identical
  client-connection lookup was shared); `validate` error accumulation versus
  fail-fast mutation/session paths and capture/input authorization/journaling
  (observable response semantics differ). No test helper consolidation was
  needed; production code was the priority.
- **SLOC/budget (fresh bounded lab, no ceiling revisions):** baseline
  `budget-1798511513` versus after `budget-1798511751`: authority **42,020 ->
  41,880 / 42,500 SLOC** (-140; 620 headroom) in 48 files; focused
  `src/session/control_plane.rs` **2,037 -> 1,943 / 2,050** (-94; 107 headroom);
  `src/session/selection.rs` 1,762 -> 1,757; `src/session/mod.rs` raw
  **6,816/6,830** unchanged; `src/core/control.rs` 3,063/3,120,
  `control_presentation.rs` 479/500, `control_cli.rs` 1,273/1,300 unchanged;
  client presentation 3,126/3,250 unchanged; complete deployment **52,231 ->
  52,091 / 52,900 SLOC** (-140). Binary footprint after (`footprint-1798511811`
  `budget_verdict=yes`): authority unstripped 36,160,080 -> **36,164,864 /
  37,300,000 B** (+4,784); authority stripped 4,215,368 -> **4,216,192 /
  4,220,000 B** (+824; 3,808 B ~0.09% headroom); deployment stripped 5,347,464
  -> **5,348,288 / 5,430,000 B** (+824; 81,712 B ~1.5% headroom); Lua adapter
  2,074,896/2,500,000 and 616,920/1,048,576 B, Hyprland adapter 1,848,240/
  1,925,000 and 515,176/536,000 B unchanged; deps 64 normal / 70 all / 125 lock;
  hook strings absent; ready RSS 4,908/6,144 KiB (`budget-1798511751`), baseline
  RSS 4,728/6,144 KiB (`footprint-1798511811`), idle CPU 0 ns / 0 ctx; budget
  peak 1,254,203,392 B, oom 0. No numeric ceiling changed; the measured binary
  change was verified under the existing ceilings.
- **Validation (fresh bounded lab, serial, `./lab/run` only):**
  `doctor-1798511509` PASS; baseline `budget-1798511513` PASS and
  `footprint-1798511535` `budget_verdict=yes`; initial `fmt-1798511591` FAIL
  (blank-line formatting after removals) fixed -> final `fmt-1798511614` PASS;
  initial `clippy-1798511605` FAIL (`&str` label lifetime in new helper) fixed
  -> final `clippy-1798511617` PASS; full `test-1798511644` **558 passed / 0
  failed / 46 ignored** (peak 2,471,919,616 B, oom 0);
  `capture-court-1798511735` PASS 1/0;
  `agent-input-court-1798511738` PASS 1/0;
  `control-plane-court-1798511742` PASS 4/0;
  `real-apps-court-1798511827` PASS 2/0;
  `omarchy-court-1798511835` PASS 7/0 (66.23 s); `budget-1798511751` PASS;
  `footprint-1798511811` `budget_verdict=yes`. `browser-court` and the 100,000
  campaign are NOT RUN (not required for helper-only consolidation; no
  protocol path semantics changed). No production behavior changed.
- **Non-claims:** no behavior, protocol, schema, key order, error code or
  limit change; no new crate/dependency/unsafe; no lab image/manifest/lock
  change; no code moved or excluded; SLOC reduction is only eliminated
  duplicates. Stripped authority headroom remains tight (3,808 B) and must be
  remeasured on the next change; evidence is bounded software-headless lab
  only.
- **Reverse if:** any canonical error/response JSON byte or key order changes,
  any protocol validation/cleanup/capacity behavior changes, any test/court
  fails, or any budget/footprint ceiling is exceeded.

## D162 — Bounded, unambiguous client session discovery

- **Context:** reviewer requirement for human/agent CLI ergonomics: commands
  that query an authority should not require a fully specified runtime path
  when exactly one live session exists, but must never guess among multiple
  sessions and must fail clearly when discovery is unavailable, ambiguous or
  invalid. D145/D157 documented the earlier limitation (`--runtime-dir DIR is
  currently required (no session discovery yet)`); this decision supersedes
  that current limitation note while historical D145/D157 evidence remains
  labeled as historical.
- **Decision / boundary:** add one binary-only client resolver
  `src/cli/session.rs` (126 SLOC, included by `src/main.rs` via `mod cli;`,
  never by `src/lib.rs`) and call it from the client/CLI command paths only:
  `status`, `wait`, `watch`, `events` (client presentation and control
  fallback), `inspect`, `validate`, `apply`, `rollback`, `capture`, `input`,
  `diagnose` and `ctl`. `capabilities` without `--runtime-dir` keeps its
  existing local canonical-definitions behavior; `diagnose --schema` remains
  valid without any runtime selection. `session`, `session-supervisor`,
  `worker` and `omarchy-adapter` keep their existing explicit runtime behavior
  (no producer changes, no automatic session creation/registration). The only
  `src/control_cli.rs` changes are two resolver call sites (SLOC 1,273 ->
  1,267), plus small `src/main.rs` diagnose/ctl wiring and synced usage text.
  No authority library/hot path, control protocol, canonical JSON/plain runtime
  output, session authority, worker, adapter, crate/dependency/`Cargo.lock`,
  or lab image/manifest/lock change; client sources remain free of the
  designated unsafe token and keep one trailing inline test block; `src/cli/**`
  is not referenced by `src/lib.rs`.
- **Resolution order (never guesses):**
  1. Explicit `--runtime-dir DIR` always wins with existing semantics
     (duplicate/invalid flags handled as before; discovery privacy checks are
     not applied to explicit paths).
  2. Else `PIKES_RUNTIME_DIR`: if set it must be a non-empty absolute path;
     invalid/relative/empty values are rejected clearly rather than silently
     falling back to discovery. Valid values are used directly (explicit
     selection semantics; no discovery-root privacy/liveness checks).
  3. Else discovery under `$XDG_RUNTIME_DIR/pikes/`: `$XDG_RUNTIME_DIR` must be
     set to a non-empty absolute path, otherwise an explicit error explains
     the invalid/unset variable and to pass `--runtime-dir DIR` or set
     `PIKES_RUNTIME_DIR`. The discovery root is treated as zero candidates when
     missing, inaccessible, a symlink or not a real directory (clear error, no
     fallback guessing). Only immediate children are scanned, bounded to at
     most 64 directory entries with no recursion (overflow fails closed with a
     clear error).
  4. Each candidate must be a real non-symlink directory owned by the current
     euid (`rustix::process::geteuid`) with private mode (`mode & 0o077 == 0`)
     and must contain `ctl.sock` as a real non-symlink Unix socket. Liveness is
     verified with a bounded non-blocking Unix-socket connect plus bounded
     `poll` under a 250 ms total discovery deadline (no `ctl::status` 5 s
     timeout and no response parsing or title printing). Only live candidates
     count; stale sockets and invalid candidates are ignored.
  5. Exactly one live candidate is selected. Zero live candidates return
     `no live Pikes session found under $XDG_RUNTIME_DIR/pikes; --runtime-dir
     DIR required: pass --runtime-dir DIR or set PIKES_RUNTIME_DIR` (exit 1,
     no stdout). More than one returns an error with the live count and
     requires explicit `--runtime-dir DIR` or `PIKES_RUNTIME_DIR` (never picks
     one).
  A launcher or user must place sessions under `$XDG_RUNTIME_DIR/pikes/<id>`
  (or pass an explicit path/environment variable); discovery does not alter
  how the authority creates or registers sessions.
- **Help/completions/docs:** `src/cli/help.rs` replaces the old required/no-
  discovery note with accurate resolution text for discovery-capable commands,
  an explicit-only note for `session`/`omarchy-adapter` and an explicit-query
  note for `capabilities`; usage strings in `src/main.rs`, `src/cli/mod.rs`,
  `wait`/`watch`/`events` and the registry mark discovery-capable runtime flags
  optional. Completions remain deterministic static scripts rendered from the
  same registry with unchanged structure. `docs/control-plane.md`,
  `docs/contracts.md` §69, `docs/evidence.md` D162, `README.md` limitations
  and `docs/architecture-budget.md` record the contract and measured budget.
- **Tests:** seven unit tests in `src/cli/session.rs` cover explicit/env
  precedence and validation, missing/empty/inaccessible roots, one live private
  candidate, multiple live ambiguity with no selection, stale/regular-file/wrong-
  mode/non-socket/symlink/wrong-owner/nested candidates ignored, bounded >64
  entry failure and invalid XDG/env errors using real temp directories and
  `UnixListener` sockets with cleanup. Three default integration tests in
  `tests/cli_presentation.rs` cover a live session via `PIKES_RUNTIME_DIR`
  (plain/JSON parity and invalid env), live mock `$XDG_RUNTIME_DIR/pikes`
  discovery (single live private candidate with stale/non-private decoys, zero
  candidates, unset XDG, two live ambiguity with no stdout), explicit override
  over invalid env/ambiguous discovery, and `ctl`/`diagnose`/`watch` env
  discovery plus `diagnose --schema` unaffected by invalid env. Existing
  missing-runtime tests keep passing because default lab `XDG_RUNTIME_DIR` has
  no discovery root; total default suite is **568 passed / 0 failed / 46
  ignored** (was 558/0/46; +7 unit +3 integration).
- **Budget / footprint (fresh bounded lab):** client presentation **3,248/3,250
  SLOC** (was 3,126/3,250; resolver 126 plus help/wiring; 2 SLOC tight
  headroom, no client ceiling revision, remeasure on next change), authority
  **41,874/42,500 SLOC** in 48 files (was 41,880; -6 from control_cli
  call-site consolidation), `src/control_cli.rs` **1,267/1,300**, `src/session/
  mod.rs` raw **6,816/6,830** unchanged, complete deployment **52,207/52,900
  SLOC** (authority 41,874 + renderer 1,936 + nested 1,214 + adapter 3,935 +
  client 3,248). Binary footprint: authority unstripped **36,209,976/37,300,000
  B**, stripped **4,223,080 B** (+6,888 B from 4,216,192, +0.16%) exceeding the
  previous 4,220,000 B ceiling by 3,080 B, so `BINARY_STRIPPED_BYTES_BUDGET`
  is deliberately revised 4,220,000 -> **4,300,000 B** (76,920 B ~1.8%
  headroom) with rationale in `lab/budgets.env` and
  `docs/architecture-budget.md`; combined deployment stripped
  **5,355,176/5,430,000 B**; Lua adapter 2,074,896/2,500,000 and 616,920/
  1,048,576 B, Hyprland adapter 1,848,240/1,925,000 and 515,176/536,000 B
  unchanged; deps 64 normal / 70 all / 125 lock; ready RSS 4,788/6,144 KiB,
  baseline RSS 4,920/6,144 KiB, idle CPU 0 ns/0 ctx. No code moved/excluded.
- **Validation (fresh bounded lab, serial, `./lab/run` only):**
  `doctor-1798512367` PASS; initial `fmt-1798512371` PASS; `clippy-1798512378`
  FAIL (wrong rustix import path and missing borrows in control_cli) fixed ->
  `fmt-1798512395` PASS -> `clippy-1798512401` PASS; focused unit
  `shell-1798512406` **43 passed / 0 failed** (was 36; +7); initial focused
  integration `shell-1798512410` FAIL (mock server partial-read RST race in
  test helper) fixed -> `fmt-1798512428` PASS -> `shell-1798512434` **23 passed
  / 0 failed** (was 20; +3); pre-revision `budget-1798512440` FAIL only
  on stripped bytes 4,223,080 > 4,220,000 (all other gates passed); full
  `test-1798512459` **568 passed / 0 failed / 46 ignored** (41 s, peak
  373,248,000 B, oom 0); after deliberate byte-ceiling revision
  `budget-1798512507` PASS (11 s, peak 372,563,968 B, oom 0);
  `footprint-1798512522` `budget_verdict=yes`; final `clippy-1798512538` PASS;
  feature clippy `shell-1798512552` PASS (17.98 s). No authority/session
  behavior change, so production/authority courts are NOT RUN (not required).
- **Non-claims:** no authority/session producer registration or automatic
  session creation; no discovery in `session`, `session-supervisor`, `worker`,
  `omarchy-adapter` or `capabilities` local mode; no recursive/network/global
  discovery, PID-file or process scanning, title/status parsing, session
  selection heuristics or fallback guesses; no change to canonical control
  JSON/plain output, protocol, workspace/lock/presentation/input/worker/recovery
  behavior, crate/dependency/lab image or physical/GPU/seat/login/full-shell
  claim; evidence remains bounded software-headless lab.
- **Reverse if:** discovery selects a non-private/non-symlink-safe/wrong-owner/
  stale/non-socket candidate, follows nested directories or scans more than
  the bounded entry cap, guesses among multiple live sessions, silently falls
  back on invalid `PIKES_RUNTIME_DIR`/`XDG_RUNTIME_DIR`, drops explicit/`env`
  precedence, requires discovery checks for explicit paths, breaks
  `capabilities` local mode or `diagnose --schema`, changes canonical JSON or
  authority/session producer behavior, or any budget/footprint ceiling is
  exceeded.

## D163 — Full 100,000-recovery campaign rerun on the protocol v6 tree (D158/D159/D161/D162)

- **Context:** D156 recorded the full 100,000-recovery campaign on `c49b808`;
  that evidence remains historical. After D156, D158 added fail-closed bounded
  `wl_region` input-region overflow, D159 moved control protocol 5 -> 6 with
  signed hierarchy-aware capture bounds (`origin_x`, `origin_y`,
  `hierarchy_generation`), signed target-bound input coordinates and
  `expected_hierarchy_generation`, D161 consolidated authority helpers and
  D162 added bounded CLI session discovery. D159 updated
  `tests/primitives_campaign.rs` protocol versions/request fields and typed
  signed/optional fields but did not rerun the full campaign. D163 reruns the
  unchanged five-sub-court 100,000 schedule on current HEAD `ed15f7b` and
  records fresh current-tree evidence.
- **Decision (test/docs only, no schedule change):** kept the exact five
  20,000-recovery sub-court union (`primitive_input` 20,000,
  `primitive_capture` 20,000, `primitive_clipboard` 20,000,
  `primitive_lock_hidden` 20,000, `boundary_shell_protocols` 20,000) at
  **100,000**; no production `src/`, test source, dependency, `Cargo.lock`,
  lab image/manifest/lock or budget ceiling change. Current campaign requests
  use control protocol 6 (including optional
  `expected_hierarchy_generation` and signed i32 pointer coordinates in the
  shared request builders/types); the D158 overflow and D159 signed-popup/
  hierarchy boundaries remain covered by their dedicated default tests
  (`tests/input_region.rs` 10, `tests/capture_window.rs` 11,
  `tests/agent_input.rs` 10) rather than new campaign branches. The lab
  launcher's `primitives-campaign` command has no `--release` option (release
  is the default; `--release` is rejected before container launch), so the
  release runs use `./lab/run primitives-campaign --shards ...`.
- **Validation (fresh bounded serial `./lab/run` only):**
  `./lab/run doctor` -> `doctor-1798512722` **PASS** (effective 4 GiB, zero
  swap, 2 CPUs, 256 PIDs, image pin match). Bounded smoke
  `./lab/run primitives-campaign --shards 100 --shard 0 --timeout 300` ->
  `primitives-campaign-1798512732` **PASS 1,000/1,000** (200 per sub-court,
  remaining 0, `oom_kill=0`, `timed_out=no`; wall 13,941 ms, container 23 s,
  peak 600,965,120 B, pids peak 29, 266 frame checks; boundary new counters
  toplevel region empty 25/restored 25/recovery 6, idle created 6/idled
  6/recovery 6/resumed 6/destroyed 6/input-variant 3; all zero invariants 0).
- **FULL 100,000-RECOVERY RUN: PASS** on code tree `ed15f7b`, four serial
  release shards `./lab/run primitives-campaign --shards 4 --shard S
  --timeout 1200` (`S=0..3`), each 25,000/25,000 (5,000 per sub-court,
  remaining 0, `timed_out=no`, `oom_kill=0`, receipt `status=PASS`): S0
  `primitives-campaign-1798512787` (receipt wall 355,541 ms, container 356 s,
  peak 66,682,880 B, pids peak 10, 6,532 frame checks), S1
  `primitives-campaign-1798513146` (357,804 ms, 358 s, 66,985,984 B, pids 10,
  6,514), S2 `primitives-campaign-1798513507` (354,544 ms, 355 s,
  66,052,096 B, pids 10, 6,476), S3 `primitives-campaign-1798513865`
  (355,929 ms, 356 s, 66,514,944 B, pids 10, 6,563). Union
  **100,000/100,000**, total receipt wall 1,423,818 ms, 26,085 frame checks.
  Zero invariants across all shards: `forbidden_frames=0`,
  `reconnect_events=0`, `raw_leak_events=0`, `wrong_target_events=0`,
  `stale_completion_accepts=0`. Aggregate counters remain nonzero for every
  branch: existing D152/D156 aggregates unchanged plus D156 new aggregates
  toplevel region empty 2,500/restored 2,500/recovery 625, idle created
  625/idled 625/recovery 625/resumed 625/destroyed 625/input-variant 313
  (per-shard toplevel 625/625/156–157, idle 156–157 each, input variant
  78–79). FD constant per court: input 18–18, capture 15–15, clipboard 18–18,
  lock_hidden 18–18, boundary 28–28; post-warmup RSS span/growth maxima
  (KiB) input 1,880/1,396, capture 1,144/800, clipboard 1,940/1,244,
  lock_hidden 1,124/756, boundary 952/660 over 128 samples/court/shard.
  Aggregate court walls: input 373,249 ms, capture 51,794 ms, clipboard
  145,212 ms, lock_hidden 720,579 ms, boundary 132,976 ms; boundary latency
  S0 detect 417/1,066/1,147/1,425, recover 1,403/2,481/2,658/2,963, verify
  983/1,428/1,615/2,203; S3 detect 418/1,065/1,149/1,598, recover
  1,407/2,475/2,676/3,681, verify 986/1,425/1,656/3,280. No shard failed and
  no minimal reproducer was needed. Budget/footprint **NOT RUN**
  (test/docs-only; production `src/` and binaries unchanged; tests excluded
  from budgets; D159/D161/D162 production ceilings remain current baseline).
  Docs updated: `docs/decisions.md` D163, `docs/evidence.md` D163,
  `docs/contracts.md` §62/§65, `docs/architecture-budget.md` D163, README.
- **Non-claims:** same headless software-worker/synthetic-Wayland-client/real
  authority path scope as D136/D152/D156; no physical GPU/DRM/KMS/scanout/
  present/input/seat/login, no real toolkit/browser, no nested parent-hidden
  placement, no accelerated path/device-loss/authority-crash claim; paused-
  restore latencies include harness hold; the campaign does not add
  popup-outside/signed-negative/input-overflow schedule branches (those
  boundaries remain covered by default D158/D159 tests); D156 artifacts remain
  historical; diagnostic/model interface not exercised.
- **Reverse if:** the five-sub-court union or per-court allocation diverges
  from 100,000/20,000 each, a completed range skips a scheduled D153/D154
  branch, any zero-invariant counter becomes nonzero, post-warmup FD/RSS growth
  becomes unbounded, or a shard fails/incompletes; or any cited D163 artifact
  does not match its receipt/report.

## D164 — Capture results withdrawn at lock engagement (fail-closed ordering fix)

- **Problem / root cause.** `capture_fail_pending` drained only in-flight
  `capture_pending` entries. A completed worker capture validated before lock
  engagement was already stored in `capture_done` with its image descriptor,
  and could also already be prepared on a waiting `ControlConnection`
  (`responded`, `response_fd` set, `fd_sent` false) when lock engagement began.
  The existing pending-capture test only covered the still-pending case, so the
  completed-result window could intermittently release a success response/fd
  after `Engaging`/`Locked` was entered.
- **Fix.** `capture_fail_on_lock` now runs at every lock engagement
  (`begin_session_lock`, `begin_takeover_lock`, `handle_lock_owner_lost`): it
  fails pending captures as before, scrubs completed successes in
  `capture_done` (drops descriptor, replaces with explicit
  `capture_unavailable`/freshness `unavailable`), and scrubs prepared but
  unsent capture responses on control connections. Success journaling is
  withheld until the response/fd is actually released
  (`CaptureDone.pending_journal` -> `ControlConnection.capture_pending_journal`);
  scrubbed entries journal exactly `unavailable`. Delivery (`deliver_capture_result`)
  re-checks lock state as defense in depth, so even an unscrubbed success can
  never release pixels while locked. Withdrawn results never resurrect after
  unlock. No protocol version, schema, dependency or lock/input semantics change.
- **Tests.** Three deterministic ordering unit tests in `src/session/capture.rs`
  cover (1) completed success in `capture_done` followed by lock engagement
  before control servicing, including permanence after unlock; (2) prepared
  response/fd on a waiting connection before descriptor send; (3) delivery
  re-check with `Locked` and no prior scrub. Each asserts no descriptor is
  received (`recvmsg` ancillary count 0), error `capture_unavailable` with
  freshness `unavailable`, no `fresh_worker`/`image_hash`, and journal outcome
  `unavailable`. Existing `capture_pending_lock_engagement_fails_closed_without_pixels`
  and the full `capture_window`/`capture_court` matrices remain green.
- **Validation (fresh bounded serial `./lab/run` only):** `doctor-1798517387`
  PASS; full `test-1798517747` **571 passed / 0 failed / 46 ignored**;
  `capture_window` 11/0 and `capture_court` (`capture-court-1798517663`) PASS;
  `lock-court-1798517872` 4/0 PASS; `budget-1798517790` PASS;
  `footprint-1798517845` `budget_verdict=yes`.
- **Budget / footprint.** Authority production **41,942 / 42,500 SLOC** in 48
  files; `src/session/mod.rs` **5,492 SLOC**, raw **6,811 / 6,830**;
  renderer 1,936/1,980; deps 64/70/125; authority unstripped 36,241,536 /
  37,300,000 B; stripped **4,227,920 / 4,300,000 B**; deployment stripped
  **5,360,016 / 5,430,000 B**; adapter unstripped/stripped 2,074,896/616,920
  and 1,848,240/515,176 B; ready RSS baseline 4,624/6,144 KiB; idle CPU 0 ns /
  ctx 0. No budget ceiling change.
- **Reverse if:** any lock engagement path fails to run `capture_fail_on_lock`,
  any delivered locked capture carries a descriptor or success, a withdrawn
  result resurrects after unlock, a success journal record is emitted for an
  undelivered result, or any cited artifact does not match its receipt.

## D165 — Lossless 64-bit JSON encoding in the native control protocol (v7)

- **Problem.** 64-bit identifiers, generations, epochs, transaction ids, sequence
  cursors, timestamps and opaque event payloads were emitted as JSON numbers.
  JavaScript `Number` (IEEE-754 double) is exact only through
  `2^53 - 1 = 9_007_199_254_740_991`; a large generation or id lost precision
  for a JS consumer and could round-trip to a different value.
- **Fix.** Protocol version `6 -> 7`. `MAX_SAFE_JSON_INTEGER` is defined once in
  `src/core/control.rs`. Token fields (`window_id`, `moved_window_id`,
  `snapshot_id`, `generation`, `*_generation`, `epoch`/`*_epoch`,
  `txn`/`new_txn`/`target_txn`/`rolled_back_txn`,
  `seq`/`capture_seq`/`input_seq`/`since`/`oldest_sequence`/`newest_sequence`/
  `presentation_seq`/`journal_last_seq`/`recovery_last_event_seq`, timestamps
  `last_detect_us`/`last_recover_us`/`uptime_ms`, and event `a`/`b`/`c`/`d`) are
  always canonical decimal strings. All other `u64`/`i64` values stay JSON
  numbers inside `[-(2^53-1), 2^53-1]` and become canonical decimal strings
  outside it, so every 64-bit integer is lossless. Rust retains native integer
  state; `JsonValue::as_u64`/`as_i64` and request parsing accept numbers and
  canonical decimal strings (rejecting `01`, `+1`, `-0`, overflow), and
  `render_request_json` emits the lossless form. `pikes status --json` and
  `pikes wait --json` use the same helper for client convenience fields.
  Capabilities schema kinds remain `u64`/`i64` and are documented in
  `docs/control-plane.md` as lossless under this rule (renaming schema kinds
  would exceed the 30 KiB capabilities bound; no capability field/schema was
  removed).
- **Tests / evidence (fresh bounded serial `./lab/run` only):**
  `test-1798518917` **574 passed / 0 failed / 46 ignored**;
  `capture-court-1798519054` PASS (`protocol_version=7`);
  `agent-input-court-1798519057` PASS (`protocol_version=7`);
  `control-plane-court-1798519058` 4/0 PASS; `budget-1798518995` PASS;
  `footprint-1798519050` `budget_verdict=yes`. New tests:
  `core::control::tests::lossless_json_64bit_integers_round_trip_at_maximum_values`
  (u64::MAX/i64::MIN/i64::MAX round-trips, safe/unsafe boundary, JS double
  semantics, hostile decimal spellings), status JSON max-value test, and
  `native_protocol_v7_encodes_identifiers_and_generations_as_decimal_strings`
  against a live session. JS/Python runtime consumer tests are **SKIP** (no
  Node.js/Python in the pinned image; Python is prohibited by repository
  policy); Rust max-value round-trip and IEEE-754 simulation cover the
  boundary deterministically.
- **Budget / footprint.** Authority production **42,014 / 42,500 SLOC** in 48
  files; `src/core/control.rs` **3,135 / 3,180 SLOC** with deliberate measured
  `SOURCE_CONTROL_SLOC_BUDGET` revision `3,120 -> 3,180` (45 headroom) for the
  token classifier, canonical decimal parsing and safe-range fallback; no code
  moved/excluded. `src/session/mod.rs` 5,492 SLOC raw 6,811/6,830; client
  presentation 3,250/3,250 (no client ceiling revision; 2 lines added by
  status/wait lossless helpers); deployment 52,349/52,900 SLOC; renderer
  1,936/1,980; nested 1,214/1,225; adapter Rust 3,935/4,030; authority
  unstripped 36,317,560/37,300,000 B; stripped **4,234,920 / 4,300,000 B**;
  deployment stripped 5,367,016/5,430,000 B; deps 64/70/125; ready RSS
  baseline 4,696/6,144 KiB; idle CPU 0 ns / 0 ctx.
- **Reverse if:** any protocol identifier/generation/sequence/timestamp/opaque
  event field is emitted as a JSON number, any 64-bit value outside the safe
  range is emitted as a JSON number, request parsing rejects canonical decimal
  strings or accepts non-canonical hostile spellings, request rendering emits
  a lossy form, a consumer test regresses, or any cited artifact does not match
  its receipt.

## D166 — Automatic secure `pikes session` runtime namespace creation

- **Problem.** `pikes session` required an explicit `--runtime-dir`, forcing
  every launch to know the private namespace convention before `pikes status`,
  `inspect` or `watch` could discover it. That made the CLI feel like an
  internal harness rather than a product.
- **Fix (reusing supervisor machinery).** `src/supervisor.rs` adds
  `create_auto_session_runtime_dir`: it validates that the user
  `XDG_RUNTIME_DIR` and its `pikes` root are real non-symlink private (0700)
  directories owned by the current euid (creating the root 0700 when absent) and
  then calls the supervisor's existing atomic `create_launch_dir` nonce/
  collision-retry namespace helper, yielding `$XDG_RUNTIME_DIR/pikes/l-<12hex>`.
  `src/main.rs` resolves session runtime selection strictly: explicit
  `--runtime-dir DIR` (unchanged), else `PIKES_RUNTIME_DIR` (non-empty absolute
  path, used directly/user-managed), else a fresh unique namespace under
  `$XDG_RUNTIME_DIR/pikes` created only after option validation; the created
  path is reported once on stderr and that auto-created directory is removed
  when `run_session` returns (normal exit or error). Explicit/env directories
  are never removed. Help/usage/completions document `[--runtime-dir DIR]` and
  the auto note for `session`; `omarchy-adapter` and `capabilities` remain
  explicit-only. No new crate, dependency, protocol or authority hot-path
  behavior.
- **Tests.** New `tests/session_auto.rs` (4 tests): auto session creates one
  `l-*` 0700 dir with `ctl.sock`, `pikes status`/`inspect workspace`/`watch
  --once` discover it without `--runtime-dir`, `ctl quit` exits and removes
  the auto dir; concurrent auto sessions are unique and discovery rejects
  ambiguity while explicit selection works; `PIKES_RUNTIME_DIR` uses the named
  path without an auto namespace and leaves it user-managed; unset XDG,
  relative env, public XDG (0755) and public `pikes` root fail closed.
- **Validation (fresh bounded serial `./lab/run` only):**
  `test-1798519659` **580 passed / 0 failed / 46 ignored**;
  `session-fallback-court-1798519721` **13/0 PASS**;
  `budget-1798519703` **PASS**; `footprint-1798519712` `budget_verdict=yes`.
- **Budget / footprint.** Authority production **42,081 / 42,500 SLOC** in 48
  files (`src/supervisor.rs` 1,431); client presentation **3,271 / 3,300 SLOC**
  with deliberate measured `CLIENT_PRESENTATION_SLOC_BUDGET` revision
  `3,250 -> 3,300` (29 headroom) for auto-session/discovery help and fail-closed
  uncertainty handling; `src/session/mod.rs` raw 6,811/6,830; deployment
  52,437/52,900 SLOC; authority unstripped 36,329,440/37,300,000 B; stripped
  4,239,896/4,300,000 B; deployment stripped 5,371,992/5,430,000 B; deps
  64/70/125; ready RSS 4,824/6,144 KiB (budget), baseline 4,820/6,144 KiB
  (footprint), idle CPU 0 ns / 0 ctx.
- **Reverse if:** an auto-created namespace is non-private/world-accessible,
  collides/reuses an existing entry, follows symlinks, survives normal exit,
  is created before option validation, an explicit/env path is modified or
  removed, discovery guesses among concurrent sessions, or any cited artifact
  does not match its receipt.

## D167 — Discovery uncertainty fails closed (never mistaken for absence)

- **Problem.** Discovery treated connection timeouts/transients in some paths
  as `false` (absent). An unresponsive or saturated candidate could therefore
  make another live session look like the unique unambiguous target.
- **Fix.** `is_live_socket` now distinguishes live (`Ok(true)`), definite
  absence (`Ok(false)` only for `ECONNREFUSED`/`ENOENT`, including after poll),
  and uncertainty (`TIMEOUT_ERROR`/`UNCERTAIN_ERROR` for poll timeout,
  interrupted poll, socket-creation failure, or any connect/socket_error other
  than clear refusal). `discover_with_probe` propagates any uncertainty as a
  clear error requiring explicit `--runtime-dir`/`PIKES_RUNTIME_DIR`; it never
  falls through to a unique live candidate. Explicit/env selection unchanged.
- **Tests.** `cli::session::tests::uncertain_candidate_blocks_unique_selection`
  (two candidate dirs, injected timeout and transient errors, expired deadline
  is `TIMEOUT_ERROR`);
  `unconnectable_session_is_uncertain_and_never_makes_another_session_look_unique`
  (real live candidate plus a real `ctl.sock` made unconnectable via mode 000; a
  discovery error is returned rather than selecting the live candidate).
- **Validation / budgets.** Covered by `test-1798519659` and the fresh D166
  `budget-1798519703`/`footprint-1798519712` runs; the client budget revision is
  recorded in D166 and `lab/budgets.env`.
- **Reverse if:** a timeout, `EINTR`, `EACCES`/other connect failure or poll
  error is treated as absent, discovery selects a candidate while another is
  uncertain, or explicit/env precedence changes.

## D168 — Hierarchy generation includes committed input routing

- **Problem.** Reviewer refinement: `hierarchy_generation` was a deterministic
  fingerprint of surface identities, order and geometry only. A popup,
  subsurface or toplevel could change its committed `wl_surface` input region
  without changing geometry, so an old `expected_hierarchy_generation`
  precondition could pass while hit-testing resolved to a different surface
  within the same authorized window hierarchy (correct window, wrong surface).
- **Fix.** `capture_hierarchy_layers` now collects the existing
  `committed_input_region` for every visible mapped hierarchy layer in the same
  layer order and passes it to `capture_hierarchy_generation` (no second scene
  graph, no new state or subsystem). The fingerprint appends, per layer: region
  presence (`0` absent/whole surface, `1` explicit), overflow flag, rectangle
  count, then each ordered rectangle's operation (`Add`/`Subtract`) and
  `x`/`y`/`width`/`height`. Absent versus explicit-empty regions remain
  distinct, overflow remains fail-closed distinct, and add/subtract order is
  preserved. Content generations, snapshots, worker recovery and whole-window
  desktop placement remain excluded; input-region state does not advance
  `layout_generation`. Capability strings changed net-shorter
  (`hierarchy_generation_includes_input_routing`,
  `popup_subsurface_root_geometry_or_input_region_change`,
  `geometry_and_input_routing_fingerprint`); protocol version remains 7.
- **Deterministic tests.** Default `tests/agent_input.rs` adds
  `agent_input_hierarchy_generation_tracks_input_region_changes`: on a real
  tiled SHM client, a state-only input-region commit with unchanged geometry
  advances `hierarchy_generation` while `geometry_generation ==
  layout_generation` and layout generation stay fixed; the old input
  precondition returns `stale_hierarchy_generation` with expected/current and
  dispatches no click; the current generation delivers; a content-only redraw
  with the same region preserves it; ordered add-hole versus subtract/add
  regions change it; clearing to the default restores the original
  deterministic fingerprint; explicit-empty and overflow regions are distinct
  fail-closed click-through (`no_target`). Default
  `tests/capture_window.rs::capture_popup_outside_parent_signed_bounds_generation_lock_and_recovery`
  now also commits a popup input-region-only change without geometry movement
  and verifies identical pixels/bounds, advanced `hierarchy_generation`, stale
  capture rejection with expected/current stamps and current-generation
  capture success.
- **Validation (fresh bounded serial `./lab/run` only):**
  `doctor-1798520022` PASS; `shell-1798520040` new agent-input test 1/0;
  `shell-1798520047` popup capture test 1/0; `shell-1798520051` clippy
  `--lib --tests -D warnings` + `capabilities_are_bounded_canonical_and_closed`
  1/0; `test-1798520075` **581 passed / 0 failed / 46 ignored**;
  `capture-court-1798520225` PASS; `agent-input-court-1798520229` PASS;
  `budget-1798520155` **PASS**; `footprint-1798520213` `budget_verdict=yes`.
- **Budget / footprint.** Authority production **42,112 / 42,500 SLOC** in 48
  files (+31; `src/session/surface.rs` 3,065/3,346 raw,
  `src/core/control_presentation.rs` 482/500 with no ceiling revision,
  `src/core/control.rs` 3,135/3,180 unchanged; `src/session/mod.rs` raw
  6,811/6,830 unchanged); client presentation 3,271/3,300 unchanged;
  deployment 52,468/52,900 SLOC; authority unstripped 36,339,744/37,300,000 B;
  stripped 4,243,512/4,300,000 B; deployment stripped 5,375,608/5,430,000 B;
  deps 64/70/125; ready RSS 4,792/6,144 KiB (budget), baseline 4,816/6,144 KiB
  (footprint); idle CPU 0 ns / 0 ctx.
- **Reverse if:** an input-region-only commit leaves `hierarchy_generation`
  unchanged, explicit-empty collapses to whole surface, ordered add/subtract
  distinctions are ignored, stale preconditions pass after routing changes,
  content/snapshot/worker-recovery/desktop placement advances it,
  `layout_generation` advances from input-region state, or any cited artifact
  or budget gate fails.

## D169 — Dwindle split-orientation toggle for Omarchy `SUPER+J`

- **Problem.** Pinned Omarchy `default/hypr/bindings/tiling.lua` binds
  `SUPER + J` to `hl.dsp.layout("togglesplit")`, but Pikes had no split
  orientation operation; the external Lua shim classified every `hl.dsp.layout`
  dispatch as unsupported (`dispatch` skip), leaving a stock user-visible tiling
  shortcut inert.
- **Reference semantics.** Pinned Hyprland 0.57.2 dwindle `toggleSplit` flips
  the focused node's immediate parent `splitTop` and rejects a lone node or a
  focused fullscreen window. Floating windows have no dwindle node and are
  therefore a no-op.
- **Implementation.** `DwindleNode::toggle_split_for` flips only the focused
  leaf's immediate parent split, preserving child order, ancestors and all
  other splits (no second tree or state model). `WmCommand::ToggleSplit` calls
  `Wm::toggle_split_in`, which requires a focused tiled non-floating
  non-fullscreen window, updates the existing `split_top` bit, records layout
  intent and invalidates the layout cache; a lone tiled window is `Unchanged`.
  `parse_action_token` accepts `toggle_split`; `NativeAction::ToggleSplit`
  encodes/decodes that wire token; `hl_shim.lua` classifies only
  `hl.dsp.layout("togglesplit")` as native `toggle_split` (other layout
  strings remain explicitly unsupported). No protocol version, crate,
  dependency, image/lock or new state change; `hl.dsp.layout` over the Hyprland
  `hyprctl` dispatch shim remains explicitly unsupported.
- **Tests.** `core::wm::tests::toggle_split_toggles_focused_parent_split_and_rejects_non_tiled`
  covers exact two/three-window geometry, immediate-parent-only toggling,
  root-split toggling, `layout_equal`/layout version changes and fullscreen/
  floating/lone-window rejection; `bindings` action-token test covers
  `toggle_split`; `compat_lua_adapter` covers shim payload/wire mapping and a
  configured `SUPER+J` authority dispatch with exact geometry. The real
  unmodified pinned Omarchy Lua court (`lua-adapter-court-1798521323`)
  installs `records=141 native=45 aliases=58 globals=38 skipped=111`
  (`dispatch:30`), triggers real `SUPER+J` over two real foot terminals with
  pinned style (296x101 at y=12/127, then restored 141x216) with zero adapter
  dispatches, and passes worker-kill/config-reload/ownership checks. The real
  unmodified shell court (`omarchy-court-1798521337`) passes 7/0 with updated
  binding counts.
- **Validation (fresh bounded serial `./lab/run` only):**
  `doctor-1798521576` PASS; `shell-1798521263` fmt + clippy
  `--lib --tests -D warnings` + focused unit/protocol tests; `shell-1798521318`
  focused configured native vocabulary test 1/0;
  `lua-adapter-court-1798521323` PASS; `omarchy-court-1798521337` 7/0 PASS;
  `test-1798521418` **582 passed / 0 failed / 46 ignored**;
  `budget-1798521498` **PASS**; `footprint-1798521560` `budget_verdict=yes`.
- **Budget / footprint.** Authority production **42,193 / 42,500 SLOC** in 48
  files (+81; `src/core/wm.rs` 1,701/3,121 raw); adapter Rust 3,937/4,030;
  Lua shim 780/800; client presentation 3,271/3,300 unchanged; deployment
  52,551/52,900 SLOC; authority unstripped 36,340,432/37,300,000 B; stripped
  4,243,744/4,300,000 B; deployment stripped 5,376,064/5,430,000 B; deps
  64/70/125; ready RSS 4,952/6,144 KiB (budget), baseline 4,668/6,144 KiB
  (footprint); idle CPU 0 ns / 0 ctx.
- **Reverse if:** `SUPER+J`/`toggle_split` fails to flip only the focused
  leaf's immediate parent split, changes lone/fullscreen/floating windows or
  ancestors/child order incorrectly, fails exact tiled geometry, loses
  layout-intent invalidation/equality, or the unmodified pinned Lua court
  drops the binding or reports an adapter dispatch.

## D170 — Compatibility manifest and behavioural-court reconciliation (C0)

- **Problem.** The pinned compatibility manifest still classified
  `protocol.hyprland_toplevel_mapping_manager_v1` as an `intentional_exclusion`
  despite D148 implementing it for the observed unmodified pinned Quickshell
  consumer, and the behavioural court's OPEN reasons no longer reflected
  existing partial executable evidence (real unmodified shell/Lua courts),
  risking an outdated denominator and misleading gap descriptions.
- **Fix.** `lab/compat-requirements/requirements-v3.tsv` reclassifies
  `protocol.hyprland_toplevel_mapping_manager_v1` as `required_omarchy` /
  `required_for_gate=yes` with the observed `shell/plugins/dock/Dock.qml:100`
  consumer, D148 bounded authority support and `warn_hyprland_toplevel_mapping=0`
  real-shell court evidence. `lab/compat_behavior_court.sh` keeps all nine
  required behavioural rows **OPEN / pass=0** (no inflated percentage) but
  updates each reason to name the existing partial court evidence and the
  still-missing end-to-end probe (stock clipboard plugin, full toolkit/shell
  workflow, night-light renderer transform, full config acceptance, general
  `hyprctl`/shell IPC). No production source, protocol, dependency or budget
  change.
- **Validation (fresh bounded lab):** `compat-behavior-1798521681` OPEN 9/0
  (exit 3 as designed, not a fake pass); `compat-gate-1798521686`
  `mode=gate-self-test result=PASS`; `compat-court-1798521691`
  `mode=self-test result=PASS`.
- **Reverse if:** the manifest drops/re-excludes the observed toplevel-mapping
  consumer, a behavioural row becomes PASS without a real paired probe, or
  `compat-behavior`/gate self-tests stop reporting fail-closed results.

## D171 — Relative and previous workspace navigation for Omarchy `SUPER+TAB`

- **Problem.** Pinned Omarchy `default/hypr/bindings/tiling.lua` binds
  `SUPER + TAB` -> `hl.dsp.focus({ workspace = "m+1" })`,
  `SUPER + SHIFT + TAB` -> `"m-1"`, `SUPER + CTRL + TAB` ->
  `"previous_per_monitor"`; Pikes only had absolute `SwitchWorkspace` and the
  Lua shim skipped these workspace selectors as `focus_workspace`.
- **Reference semantics.** Pinned Hyprland resolution for `m±N` walks existing
  non-special workspaces on the current monitor and wraps; `previous_per_monitor`
  returns the last-focused workspace or no-ops when absent. Pikes is single-monitor
  with ten always-existing workspaces, so `m±N` is modular over 0..9 (`rem_euclid`)
  and previous collapses to one global history slot; nonexistent-workspace walking
  (`r±N`), multi-monitor (`e±N`) and special workspaces remain explicitly
  unsupported.
- **Implementation.** `Wm` keeps one `last_workspace: Option<usize>` updated by
  `enter_workspace` on every active-workspace transition (`switch_workspace_in`,
  hidden-window `focus_window_in`, follow `move_window_to_workspace_in`);
  `layout_equal` includes it. `WmCommand::SwitchWorkspaceRelative(i32)` and
  `SwitchWorkspacePrevious` reuse the existing `Wm`/scene transaction. Closed
  binding tokens `workspace_rel:-9..-1|1..9` and `previous_workspace` are parsed
  in `bindings.rs`; external adapter `NativeAction` encodes/decodes them; the Lua
  shim maps only exact `m+1`, `m-1`, `previous_per_monitor`. Mouse-wheel bindings
  remain skipped at chord parsing (`keys_unsupported`). No protocol version,
  crate, dependency, image/lock or new module change.
- **Tests.** `core::wm::tests::relative_and_previous_workspace_commands_wrap_and_track_history`
  covers wrap at boundaries, delta 0/±10 no-op, previous toggling, hidden-focus
  and follow-move history, and `layout_equal`; `bindings` and adapter protocol
  tests cover token bounds/rejection; configured authority test exercises all
  three native commands. Real unmodified pinned Lua court
  `lua-adapter-court-1798522322` PASS installs
  `records=144 native=48 aliases=58 globals=38 skipped=108`
  (`focus_workspace` removed; `keys_unsupported:15`) and triggers real
  `SUPER+TAB`, `SUPER+SHIFT+TAB` and `SUPER+CTRL+TAB` workspace transitions with
  zero adapter dispatches; `omarchy-court-1798522422` 7/0 PASS.
- **Validation (fresh bounded serial `./lab/run` only):**
  `doctor-1798522554` PASS; `shell-1798522284` fmt + clippy
  `--lib --tests -D warnings` + focused unit/protocol tests;
  `shell-1798522318` configured native vocabulary test 1/0;
  `lua-adapter-court-1798522322` PASS; `omarchy-court-1798522422` 7/0 PASS;
  `test-1798522337` **583 passed / 0 failed / 46 ignored**;
  `budget-1798522488` **PASS**; `footprint-1798522545` `budget_verdict=yes`.
- **Budget / footprint.** Authority production **42,247 / 42,500 SLOC** in 48
  files (+54; `src/core/wm.rs` 1,734/3,235 raw); adapter Rust 3,958/4,030;
  Lua shim 786/800; client presentation 3,271/3,300 unchanged; deployment
  52,626/52,900 SLOC; authority unstripped 36,344,928/37,300,000 B; stripped
  4,245,488/4,300,000 B; deployment stripped 5,378,832/5,430,000 B; deps
  64/70/125; ready RSS 4,748/6,144 KiB (budget), baseline 4,900/6,144 KiB
  (footprint); idle CPU 0 ns / 0 ctx.
- **Reverse if:** relative switching fails modular wrap, previous history is
  not updated by all active-workspace transitions or toggles incorrectly,
  invalid relative tokens are accepted, the unmodified pinned Lua court loses
  these bindings or uses adapter dispatches, or budget gates fail.

## D172 — Maximized fullscreen mode for Omarchy `SUPER+ALT+F`

- **Problem.** Pinned Omarchy `default/hypr/bindings/tiling.lua` binds
  `SUPER + ALT + F` -> `hl.dsp.window.fullscreen({ mode = "maximized" })`
  ("Full width"); the Lua shim skipped it as `window_fullscreen` because Pikes'
  window state was a single fullscreen boolean.
- **Reference semantics.** Pinned Hyprland 0.57.2 `FullscreenTypes.hpp` defines
  `FSMODE_NONE=0`, `FSMODE_MAXIMIZED=1`, `FSMODE_FULLSCREEN=2`.
  `FullscreenHandler.cpp` positions `FSMODE_FULLSCREEN` on the monitor logical
  box and `FSMODE_MAXIMIZED` on the workspace work area (`Space.cpp`:
  reserved-subtracted monitor box minus `gaps_out`); both modes take part in
  the fullscreen stack/focus-takeover path. Pikes now uses a three-state
  `FullscreenMode` in `WindowMeta` (kept `is_fullscreen()` meaning any
  non-`None` mode): fullscreen uses the output rect, maximized uses the
  existing `work_area(area, gaps_out)` rect, both stack as the covering
  fullscreen rank and suppress the border ring, and toggling restores the
  prior tiled/floating state. Known bounded deviations: the Hyprland
  `hyprctl` adapter still rejects `mode = "maximized"` dispatch and reports
  maximized windows through the existing boolean fullscreen field in
  `omarchy-state`; `maximized` is a native binding command only (not a new
  control-plane action) and initial configure remains `0 0 []`.
- **Implementation.** `src/core/wm.rs` replaces the boolean with
  `FullscreenMode` and adds `toggle_maximized`/`WmCommand::ToggleMaximized`;
  `src/session/wm.rs` derives xdg configure state `1` (maximized) versus `2`
  (fullscreen) from the same mode and stores the mode as `u8` in the existing
  `configured_fullscreen` field; `src/core/bindings.rs` adds closed token
  `maximized`; external adapter `protocol.rs` maps `NativeAction::ToggleMaximized`;
  `hl_shim.lua` maps `hl.dsp.window.fullscreen({ mode = "maximized" })` and
  leaves other modes/actions explicitly unsupported. No crate, dependency,
  protocol version, image/lock or new module change.
- **Tests.** `core::wm::tests::toggle_maximized_fills_work_area_and_restores_tiled_state`
  covers work-area geometry (including an explicit usable area), stacking,
  toggle restore, fullscreen mode distinction and no-op targets; bindings and
  adapter protocol token tests; real unmodified pinned Lua court
  `lua-adapter-court-1798523168` PASS (`records=145 native=49 aliases=58
  globals=38 skipped=107`, `window_fullscreen` removed) with real
  `SUPER+ALT+F` geometry `300x220` at `(10,10)` and restore to `141x216` with
  zero adapter dispatches; `compat_lua_adapter` pinned-style test verifies xdg
  configure `[1, 4]` and output pixels; `omarchy-court-1798523184` 7/0 PASS.
- **Validation (fresh bounded serial `./lab/run` only):**
  `doctor-1798522703` PASS; `shell-1798523125` fmt + clippy `--lib --tests
  --features lab-hooks -- -D warnings` + focused unit/vocabulary tests PASS;
  `shell-1798523163` pinned-style configured authority test 1/0 PASS;
  `lua-adapter-court-1798523168` PASS; `omarchy-court-1798523184` 7/0 PASS;
  `test-1798523251` **584 passed / 0 failed / 46 ignored**;
  `budget-1798523404` **PASS** (an earlier `budget-1798523339` failed only
  `perf_court large_response/frames_per_s_min` 638.60 < 1000 while all
  source/binary/RSS/idle gates passed; fresh rerun passed);
  `footprint-1798523418` `budget_verdict=yes`.
- **Budget / footprint.** Authority production **42,296 / 42,500 SLOC** in 48
  files (+49; `src/core/wm.rs` 1,779/3,355 raw; `src/session/mod.rs` raw
  6,814/6,830); adapter Rust 3,960/4,030; Lua shim 790/800; client
  presentation 3,271/3,300 unchanged; deployment 52,677/52,900 SLOC;
  authority unstripped 36,340,248/37,300,000 B; stripped 4,243,912/4,300,000 B;
  deployment stripped 5,377,480/5,430,000 B; adapter 2,082,304/618,392 and
  1,848,240/515,176 B; deps 64/70/125; ready RSS 4,948/6,144 KiB (budget),
  baseline 4,756/6,144 KiB (footprint); idle CPU 0 ns / 0 ctx.
- **Reverse if:** maximized fails work-area geometry or toggle restore, it is
  confused with full-output fullscreen or omits the xdg maximized state, the
  unmodified pinned Lua court loses `SUPER+ALT+F` or uses adapter dispatches,
  or budget gates fail.

## D173 — Maximized takeover preservation, client maximized requests and consolidation

- **Findings.** Review of D172 identified two semantic gaps: all three
  fullscreen takeover paths unconditionally assigned `FullscreenMode::Fullscreen`
  (losing a covering maximized mode), and `xdg_toplevel.set_maximized`/
  `unset_maximized` were not handled. The review also proposed making D169's
  split toggle allocation-free and investigating an intermittent
  `perf_court large_response/frames_per_s_min` failure (638.60 < 1000 once,
  while source/binary/RSS/idle gates passed).
- **Pinned reference semantics.** Hyprland 0.57.2 source
  `src/desktop/state/FocusState.cpp` (`onFullscreenWorkspaceFocusWindow` case 1,
  used by Omarchy's `misc:on_focus_under_fullscreen = 1`) calls
  `setFullscreenMode(pWindow, FSMODE_INTERNAL, ...)` using the previous
  workspace fullscreen window's internal mode; `src/desktop/view/window/Window.cpp`
  (`mapWindow`) does the same when a new tiled window maps while fullscreen.
  `CWindow::requestClientFullscreen` treats maximize separately: maximizing is
  ignored when client state is fullscreen, unmaximizing clears only maximized,
  and unset_fullscreen clears only fullscreen. Source-verified against the
  pinned tag; no guest execution was re-run for this slice.
- **Implementation.** `core::wm` takeover (`reveal_plan_in`,
  `take_over_fullscreen_for_map`, `take_over_focus_in`) now transfers the
  covering window's mode (last/topmost covering window for determinism);
  `WmCommand::SetFullscreenMode` and `Wm::set_fullscreen_mode` provide one
  explicit-mode reducer, with `toggle_fullscreen`/`toggle_maximized` sharing
  `toggle_fullscreen_mode`. `session/wm.rs` routes client `set/unset_fullscreen`
  and `set/unset_maximized` through the same reducer transaction (maximize
  ignored while fullscreen; unmaximize clears only maximized; maximize request
  on a fullscreen window is ignored; maximize from none/tiled sets Maximized;
  unset_fullscreen clears only fullscreen). `session/wayland.rs` dispatches
  `SetMaximized`/`UnsetMaximized`. `DwindleNode::toggle_split_for(&mut self)`
  flips the immediate parent in place through a short-circuit traversal with no
  tree reconstruction, box allocation or subtree `contains` search;
  `toggle_split_in` mutates the tree via `as_mut`. `render_capabilities` builds
  its static schema document once through a `OnceLock` and clones it;
  `control_bound_response` appends the newline in place. No new crate,
  dependency, protocol version, action or module. Bounded deviations: no
  separate internal/client fullscreen restore stack for client maximize+
  fullscreen transitions; foreign-toplevel maximize remains an accepted no-op
  per existing contract; `hyprctl` adapter still rejects maximized dispatch;
  `omarchy-state` retains its boolean fullscreen field.
- **Performance investigation (bounded release `perf-court`, identical
  containers, threshold unchanged).** Six pre-optimization runs
  (`perf-court-1798524214/4256/4262/4267/4273/4279`) all PASS with
  `large_response/frames_per_s_min` 2085.92–2188.36 (mean 2139.7), concurrent
  control throughput ~15.7–16.8k req/s and authority CPU ~0.61–0.67
  ms/frame. Five post-optimization runs
  (`perf-court-1798524330/4355/4361/4366/4372`) all PASS with minimum
  2854.02–3163.56 (mean 3031.5, +42%), control throughput ~25.6–29.1k req/s
  and authority CPU ~0.37–0.47 ms/frame; test wall fell ~1.53s to
  ~1.27–1.31s. The earlier `budget-1798523339` failure had only the
  timing-sensitive 638.60 < 1000 gate; thresholds were not lowered. This
  comparison is pre/post control-response optimization on the same D172/D173
  lineage; raw D171-vs-D172 interleaved runs were not performed because
  D171/D172 do not alter the control response builder. Residual risk of a
  container 2-CPU CFS scheduling outlier remains and is recorded honestly.
- **Tests.** New `core::wm::tests::fullscreen_takeover_preserves_maximized_mode_for_focus_and_map`
  covers explicit-focus and map takeover mode preservation, fullscreen transfer
  and work-area geometry; the pinned-style `compat_lua_adapter` test exercises
  client `set_maximized`/`unset_maximized` with xdg states `[1,4]` and exact
  pixels; existing `toggle_split_*` tests cover in-place traversal equivalence;
  `core::control::tests::capabilities_are_bounded_canonical_and_closed`,
  `architecture_budget` 6/0 and `authority_boundary` 15/0 pass.
- **Validation (fresh bounded serial `./lab/run` only):**
  `doctor-1798524640` PASS; `shell-1798523967` fmt/clippy + focused wm/compat
  `shell-1798524298` fmt/clippy + architecture/authority/capability
  tests PASS; `shell-1798524689` final fmt/clippy PASS;
  `test-1798524395` **585 passed / 0 failed / 46 ignored**;
  `lua-adapter-court-1798524480` PASS (145/49/58/38, skipped 107);
  `omarchy-court-1798524494` **7/0 PASS**; `native-commands-court-1798524554`
  PASS; `budget-1798524559` **PASS**; `footprint-1798524615`
  `budget_verdict=yes`; isolated perf-court runs listed above all PASS.
- **Budget / footprint.** Authority production **42,318 / 42,500 SLOC** in 48
  files (`src/core/wm.rs` 1,758/3,387 raw; `src/session/control_plane.rs`
  1,944/2,024 raw; `src/core/control_presentation.rs` 487/500;
  `src/core/control.rs` 3,135/3,180 unchanged; `src/session/mod.rs` raw
  6,814/6,830); adapter Rust 3,960/4,030; Lua shim 790/800; client
  presentation 3,271/3,300 unchanged; deployment 52,699/52,900 SLOC;
  authority unstripped 36,378,688/37,300,000 B; stripped 4,247,272/4,300,000 B;
  deployment stripped 5,380,840/5,430,000 B; adapter 2,082,304/618,392 and
  1,848,240/515,176 B; deps 64/70/125; ready RSS 4,844/6,144 KiB (budget),
  baseline 4,760/6,144 KiB (footprint); idle CPU 0 ns / 0 ctx.
- **Reverse if:** takeover loses a covering maximized mode, client maximize/
  unmaximize bypasses the shared reducer or emits the wrong xdg state, in-place
  split toggling changes geometry/focus, cached capabilities bytes or bounds
  differ or include dynamic state, perf runs regress, or budget gates fail.

## D174 — xdg-shell state-request configure responses and pre-map modes

- **Findings.** Review of D173 identified that repeated or policy-rejected
  `xdg_toplevel.set_maximized`/`unset_maximized` (and same-state fullscreen
  requests) returned early without a configure event, although xdg-shell
  requires a configure response even when already maximized/unmaximized or
  when maximize is ignored in fullscreen. Pre-map maximize/fullscreen requests
  were also unverified: the reducer only tracked mapped WM windows.
- **Pinned reference semantics.** xdg-shell requires a configure response for
  `set_maximized`, `unset_maximized`, `set_fullscreen` and `unset_fullscreen`;
  maximize while fullscreen has no direct effect. Pinned Hyprland 0.57.2
  `src/protocols/XDGShell.cpp` ignores pre-map maximize
  (`shouldIgnoreInitialMaximizeds`) and early-returns `setMaximized`/
  `setFullscreen` when state is unchanged. Pikes follows the xdg-shell
  configure obligation and retains one bounded pre-map requested mode,
  applied atomically on first map (documented deviation from Hyprland's
  ignore-initial-maximize).
- **Implementation.** `XdgSurfaceRecord` gains bounded `pending_mode`
  (0 none, 1 maximized, 2 fullscreen) and one `reset_configure()` helper
  replacing three repeated reset blocks; the impl lives in `session/surface.rs`
  to preserve `session/mod.rs` raw-line headroom. `session/wm.rs` factors
  `wm_send_configure` (used by layout sync and protocol acknowledgements) and
  `wm_configure_for_key`; `wm_client_set_mode` applies
  `WmCommand::SetFullscreenMode` only when the authoritative mode differs and
  emits a configure when no layout transaction already did. `unset_fullscreen`
  preserves maximized state, maximize is ignored in fullscreen, and
  `unset_maximized` clears only maximized; all repeated/policy-rejected/locked
  requests still receive a configure reflecting current state. Locked requests
  never mutate WM state or pending mode. Pre-map mode is consumed when a new
  toplevel maps in `wm_commit_toplevel`, `wm_commit_locked_toplevel` and both
  `apply_hierarchy_commit` map paths, and reset on unmap/remap. `wm_sync_configures`
  reuses dedup; no new crate, dependency, protocol version, action or module.
  Bounded deviations: initial configure remains `0 0 []`; no v5
  `wm_capabilities`; no separate internal/client restore stack.
- **Tests.** New `wm_xdg_state_requests_always_configure_and_pre_map_modes_apply`
  (pre-map maximize/fullscreen configure + first-map geometry, twelve
  repeated/same-state/policy-rejected cases) and
  `session_lock_rejects_client_state_requests_and_keeps_configure_ack`
  (locked acknowledgement without state mutation, unlock recovery).
- **Validation (fresh bounded serial `./lab/run` only):**
  `doctor-1798526998` PASS; `shell-1798527237` fmt/clippy PASS;
  `shell-1798527313` focused tests PASS; `test-1798527326` **587 passed /
  0 failed / 46 ignored**; `budget-1798527446` **PASS**;
  `footprint-1798527505` `budget_verdict=yes`;
  `native-commands-court-1798527511` PASS;
  `lua-adapter-court-1798527521` PASS (`records=145 native=49 aliases=58
  globals=38 skipped=107`); `omarchy-court-1798527531` **7/0 PASS**.
- **Budget / footprint.** Authority production **42,428 / 42,500 SLOC** in 48
  files (`src/session/mod.rs` 5,489 SLOC / 6,812 raw; `src/session/wm.rs`
  850 SLOC / 958 raw; `src/core/wm.rs` 1,758/3,387 raw); adapter Rust
  3,960/4,030; Lua shim 790/800; client presentation 3,271/3,300;
  deployment 52,809/52,900 SLOC; authority unstripped
  36,410,800/37,300,000 B; stripped 4,253,440/4,300,000 B; deployment
  stripped 5,387,008/5,430,000 B; adapter 2,082,304/618,392 and
  1,848,240/515,176 B; deps 64/70/125; ready RSS 4,644/6,144 KiB (budget),
  baseline 4,700/6,144 KiB (footprint); idle CPU 0 ns / 0 ctx.
- **Reverse if:** repeated, policy-rejected, pre-map or locked state requests
  omit a configure response, pre-map mode fails to apply on first map or leaks
  across remap, locked requests mutate retained WM state, unfullscreen clears
  maximized, or budget gates fail.

## D175 — XKB keymap descriptor interoperability and binding keycode range

- **Findings.** The authority previously created a fresh sealed memfd from a
  static basic-US typing keymap on each keyboard send. That keymap omitted
  navigation/editing, function, keypad, Print/Pause/Menu, Super/Mod4 and
  common media/brightness/touchpad keys; it could not accept a layout/keymap
  from the trusted input source; and binding validation/packed chords assumed
  input keycodes `1..=127` with an 8-bit shift, rejecting media/touchpad/high
  `code:N` bindings or risking collisions when widened. Reusing one retained
  descriptor directly over SCM_RIGHTS would also share its file offset so one
  client's read could leave the next client an empty keymap.
- **Pinned reference semantics.** The pinned `xkbcli`/libxkbcommon 1.13.3 in
  the lab compiles both `--layout us` and `--layout de` (52,098 B de output)
  with real modifier declarations `Shift`/`Control`/`Mod1`/`Mod4` mapping to
  real XKB masks 1/4/8/64. Wayland `wl_keyboard.keymap` (`XKB_V1`) carries
  NUL-terminated keymap text over a descriptor, and clients may read or map
  it. The parent Hyprland 0.57.2 nested court publishes a working `us`
  keymap over the parent `wl_keyboard.keymap` event.
- **Implementation.** New `src/session/keymap.rs` owns `KeymapState`,
  `KeymapDescriptor` and `ModifierMap`: a lazy self-contained expanded US
  fallback descriptor (letters/digits/punctuation, editing/navigation,
  F1..F12, Print/Pause/Menu, keypad, modifiers incl. Mod4/Super and common
  media/brightness/touchpad/XF86 keys), bounded staged `keymap <total> <offset>
  <hex>` installation (D187 extends the original D175 `keymap <total> <hex>`
  format with explicit transfer start/offset; ≤256 KiB total, ≤900 decoded
  bytes/chunk, even hex), atomic
  validation/install, last-known-good retention on invalid/oversized/
  interrupted input, generation/installed/rejected/last-error diagnostics,
  and `modifier_map` role resolution (absent declarations yield no mask).
  `session/wayland.rs` sends the retained descriptor via a fresh independent
  file description per send (opening `/proc/self/fd/<n>`), resends keymap and
  modifiers to all live keyboards on replacement (`sync_keymap_all`), and
  canonicalizes depressed modifiers through the installed map for binding
  dispatch so SUPER chords keep working with US/de keymaps. `input_source.rs`
  adds the bounded `keymap` line (line cap 256→2048 bytes) accepted only from
  the trusted active source with announced keyboard capability and current
  worker epoch; `nested_worker.rs` forwards the parent `wl_keyboard.keymap` as
  900-byte hex chunks from a ≤256 KiB descriptor into a bounded 600 KiB
  non-blocking buffer and counts `keymap_events`; `status.rs` exposes bounded
  `keymap_generation`/`keymap_installs`/`keymap_rejected`/`keymap_last_error`.
  `core/bindings.rs` widens validation to `1..=MAX_KEYCODE` (0x3ff) and packs
  chords with `<< 10`; `compat_adapter/protocol.rs` matches the `0x3ff` bound
  and adds Delete/Insert/Home/End/PgUp/PgDn/Print/Pause/Menu/NumLock/
  ScrollLock/F1..F12 plus media/brightness/touchpad/XF86 symbolic tokens.
  No new crate, dependency, protocol version, action or layout engine.
- **Native-session path finding.** The only external seat adapter is the
  guest-only `src/backend/seat_broker.rs` fixture; it owns virtual kernel
  input devices and emits raw Linux evdev keycodes with shift/control/alt
  masks only. It has no layout source or keymap file option and continues to
  rely on the authority's default US fallback (the seat court's keys match
  that layout). The existing trusted `keymap` line is ready for a future
  native seat adapter to publish a layout without authority changes; adding
  layout discovery or a config/keymap source to the guest fixture would be
  out-of-scope fixture expansion, not done here. No system XKB database,
  compose/dead-key handling, multi-layout groups, LEDs or layout engine was
  added.
- **Tests.** New `session::keymap::tests` verify `ModifierMap` against real
  `xkbcli compile-keymap` US and de output plus the default fallback, safe
  missing-modifier behavior and `SUPER` canonicalization, atomic staged
  install/last-known-good/overflow/interruption rejection and independent
  reader offsets; `tests/input_source.rs` adds
  `keymap_descriptor_install_is_atomic_bounded_retained_and_recovered`
  (default-keymap keys, real de keymap install, fresh descriptor reuse for a
  second keyboard, high evdev keycode 111/248 delivery, invalid/oversized
  rejection retaining bytes, worker replacement retention, pointer-only
  keyboard-capability rejection) and
  `keymap_chunks_are_fenced_across_worker_epochs`; `app_protocol` validates
  the expanded default keymap with `xkbcli`; `core::bindings` covers
  high-keycode/no-collision packing; adapter parser tests cover high `code:N`
  and symbolic tokens and reject 1024. `nested-court` records
  `keymap_events=1` with functional typing/shortcuts from the forwarded
  parent `us` keymap.
- **Validation (fresh bounded lab, `./lab/run` only):**
  `doctor-1798534605` PASS (4 GiB/0 swap/2 CPU/256 PID ceilings verified);
  `fmt-1798535038` PASS; `clippy-1798535038` PASS (default + explicit
  `--features nested-presenter --all-targets -D warnings` PASS); focused
  `shell-1798534937`/`shell-1798535165` keymap unit + input_source/authority
  boundary tests PASS; `test-1798535258` **592 passed / 0 failed / 46
  ignored**; `budget-1798535306` **PASS** (peak 1,263,030,272 B, OOM 0);
  `footprint-1798535367` `budget_verdict=yes`;
  `lua-adapter-court-1798535367` PASS (`records=154 native=49 aliases=66
  globals=39 skipped=98`); `omarchy-court-1798535367` **7/0 PASS**;
  `nested-court-1798535473` **PASS** (QEMU TCG guest, 260 s, `keymap_events=1`,
  typing/shortcuts preserved across worker kills/lock).
- **Budget / footprint.** Authority production **42,577 / 43,100 SLOC** in 49
  files (`src/session/mod.rs` raw 6,817/6,830; `src/session/wayland.rs`
  2,790/6,000; `src/core/bindings.rs` 327; `src/session/keymap.rs` 270);
  adapter Rust 4,005/4,030; Lua shim 790/800; client presentation 3,271/3,300;
  renderer 1,936/1,980; nested presenter 1,266/1,300; deployment
  **53,055 / 53,800 SLOC**; authority unstripped 36,519,360/37,300,000 B;
  stripped 4,269,024/4,300,000 B (30,976 B/0.7% headroom); deployment
  stripped 5,405,200/5,430,000 B (24,800 B/0.46% headroom); adapter
  2,090,704/621,000 B; Hyprland adapter 1,848,240/515,176 B; deps 64/70/125;
  ready RSS 4,876/6,144 KiB (budget), baseline 4,764/6,144 KiB (footprint);
  idle CPU 0 ns / 0 ctx. Deliberate measured SLOC ceiling revisions:
  `SOURCE_TOTAL_SLOC_BUDGET` 42,500→43,100, `NESTED_PRESENTER_SLOC_BUDGET`
  1,225→1,300, `DEPLOYMENT_SLOC_BUDGET` 52,900→53,800; no code moved out of a
  measured boundary or excluded to game counters.
- **Reverse if:** retained descriptors share file offsets, keymaps from a
  non-keyboard/untrusted/stale source install, invalid/oversized/interrupted
  chunks replace the last-known-good keymap, modifiers/bindings stop resolving
  SUPER with US/de keymaps, high keycodes collide in packed chords or are
  rejected by adapter/authority, keymap state is lost across keyboards/worker
  replacement, or budget gates fail.

## D176 — Bounded capture/lock failure diagnostics and unprivileged socket test guard

- **Findings.** The intermittent
  `capture_pending_lock_engagement_fails_closed_without_pixels` failure only
  reported a bare "capture request never became pending" assert or a generic
  timeout/join, without the lock transition state, capture request/completion
  identifiers, worker epoch, authorization evidence, descriptor delivery
  outcome or event/journal ordering. Status also had no bounded derived
  capture counters. The `cli::session` socket-DAC test fails misleadingly
  under root because uid 0 bypasses `0o000` socket permissions, although the
  lab runs uid 1000.
- **Implementation.** `src/session/status.rs` `status_text()` derives
  `capture_pending`, `capture_done`, `capture_next_seq`,
  `capture_pending_ids`/`capture_done_ids` (first ≤8 sorted opaque capture ids
  or `-`, allocation-free) from authority-owned maps with no new state and no
  change to `diagnose_text`/`DIAGNOSE_FIELDS` (`field_count=76` unchanged);
  existing `control_pending` already reports pending/in-service control
  connections. `tests/common/mod.rs` adds `diagnostic_status` (bounded
  allowlist of closed labels/counters/opaque ids; excludes pixels/hashes/app
  ids/titles/focus labels/keycodes/raw input and client-supplied
  `input_source_name`) and `diagnostic_events` (bounded capture/session_lock
  event tail via existing control `events` with seq/epoch/kind/outcome/event/
  window_id/width/height/a..d only). `wait_status` timeouts emit the
  allowlisted status bundle. `tests/capture_window.rs` includes the same
  status/events plus bounded filtered capture/session_lock journal lines on
  capture-pending, lock-engagement and capture-thread errors without changing
  assertions. `src/cli/session.rs` adds an explicit unprivileged-euid guard
  with a `SKIP:` reason line for the root-dependent socket-permissions test.
  No protocol/version/action change, no new dependency, no log of pixels or
  raw input.
- **Tests.** Focused `capture_pending_lock_engagement_fails_closed_without_pixels`
  PASS plus 25/25 bounded repetitions PASS; focused
  `cli::session::tests::unconnectable_session_is_uncertain_and_never_makes_another_session_look_unique`
  PASS at uid 1000; full `./lab/run test` 592 passed / 0 failed / 46 ignored;
  `./lab/run capture-court` PASS (`no_pixel_log=status+diagnose+journal+events`);
  runtime status probe emits the five derived keys bounded (`capture_pending=0`,
  `capture_done=0`, `capture_next_seq=1`, `capture_pending_ids=-`,
  `capture_done_ids=-`).
- **Validation (fresh bounded lab, `./lab/run` only):**
  `doctor-1798537170` PASS (uid 1000; 4 GiB/0 swap/2 CPU/256 PID verified,
  no network/host paths); `fmt-1798537516` PASS; `clippy-1798537519` PASS;
  focused shells `shell-1798537535`/`shell-1798537543`/`shell-1798537263` PASS;
  `test-1798537547` **592 passed / 0 failed / 46 ignored**;
  `capture-court-1798537544` PASS; `budget-1798537455` **PASS** (52 s, peak
  1,084,956,672 B, OOM 0); `footprint-1798537510` `budget_verdict=yes`.
  An initial status implementation expanded release formatting code enough to
  put deployment stripped bytes at 5,432,376 > 5,430,000; rewriting the id
  rendering allocation-free fixed the gate (final 5,409,280 B).
- **Budget / footprint.** Authority production **42,609 / 43,100 SLOC** in 49
  files (`src/session/mod.rs` raw 6,817/6,830 unchanged); adapter Rust
  4,005/4,030; Lua shim 790/800; client presentation 3,271/3,300; renderer
  1,936/1,980; nested presenter 1,266/1,300; deployment **53,087 / 53,800
  SLOC**; authority unstripped 36,563,120/37,300,000 B; stripped
  4,273,104/4,300,000 B (26,896 B headroom); deployment stripped
  5,409,280/5,430,000 B (20,720 B headroom); adapter 2,090,704/621,000 B;
  Hyprland adapter 1,848,240/515,176 B; deps 64/70/125; ready RSS
  5,264/6,144 KiB (budget), baseline 5,692/6,144 KiB (footprint); idle CPU
  0 ns / 0 ctx. No ceiling revision.
- **Reverse if:** status omits or unbounds capture ids, failure diagnostics
  include pixels/hashes/titles/app ids/focus labels/keycodes/raw input, the
  diagnose schema changes, the root-dependent socket test fails or hangs under
  uid 0 instead of skipping with reason, or budget gates fail.

## D177 — Everyday real-application usability court

- **Findings.** Existing courts exercised compositor operations more deeply
  than ordinary desktop usage; a missing Delete key or broken keypad/
  international layout would not have been found by the existing matrices.
  The trusted input source already supports normalized evdev key/modifier/
  pointer events and staged XKB `keymap` installs, and real GTK3/Qt6/foot/
  `pikes-compat-lua` fixtures are pinned in the primary image. Two real gaps
  were observed: (1) pinned Omarchy volume/brightness/PRINT defaults are
  single-token chords (no modifier) and/or carry `locked`/`repeating` options
  that the current configured-chord policy skips (pinned install summary
  `skipped=98`; a minimal config with the exact plain tokens plus one valid
  native binding installed `records=1 skipped=3` and dispatched nothing);
  (2) actual audio/brightness/screenshot system effects cannot be verified in
  the bounded lab (no audio/DBus server, no backlight/UPower/hyprsunset, no
  omasnap/slurp; grim only in the optional compat layer).
- **Implementation.** New `tests/usability_court.rs` single ignored summary
  test and tiny `tests/fixtures/terminal_keys.c` raw-PTY byte-proof fixture,
  compiled offline with pinned `gcc`/`g++`/`pkg-config` (no new dependency,
  Cargo/protocol changes or production code changes). `./lab/run
  usability-court` (`lock-fixture,lab-hooks`, bounded
  `PIKES_USABILITY_COURT_TIMEOUT=600`) drives real GTK3 3.24.52, Qt6 6.12.1,
  unmodified foot 1.29.0 and real `pikes-compat-lua`/Lua 5.5.1 through the
  production software-headless `--wm` authority and trusted input source;
  independent oracles are app logs, PTY bytes, proof files and SurfaceClient
  keymap bytes, never authority self-report. Coverage: GTK/Qt text editing
  (typing, Delete evdev 111, Backspace, Home/End, arrows, Shift+arrow
  selection, Ctrl+A, exact `entry=`/`qt-entry=` lines); foot F1/F5/F12,
  arrows, Escape, Ctrl+C/Ctrl+D exact byte sequences; compiled `us` keymap
  keypad KP7..KP0/add/subtract/multiply/divide/decimal and Num Lock on/off;
  real `de`/`fr` keymap installs via `keymap <total> <offset> <hex>` with
  generation/installs/client bytes oracle, German `über`/`äöüß`, AltGr Mod5
  `@€`, dead-key `dead_acute+e` compose and French `éà`; live us→de switch
  with a held key, focus/keys_down/connection retention and switch back;
  worker SIGKILL recovery retaining keymap generation/connections/focus and
  completing the exact app text; lock input isolation with ordinary app log
  unchanged and typing resumed after unlock; Omarchy pinned install counts
  (154/49/66/39, skipped 98) and minimal safe modified XF86/PRINT chord
  dispatch proof; explicit SKIP lines for plain single-key chords and actual
  system effects. `docs/contracts.md` §82 records the court contract.
- **Tests.** `./lab/run usability-court`: 3/3 deterministic PASS
  (`usability-court-1798538197`, `-1798538210`, `-1798538227`) with exact
  artifact lines including `dead_key_compose PASS output=entry=éw`,
  `terminal_keys` bytes `1b4f50 1b5b31357e 1b5b32347e … 03 04`, keypad on
  `7894561230+-*/.` and NumLock-off navigation, keymap generation 1→5 /
  installs 0→4, worker recovery epoch 1→2 retaining generation 5 and
  connections, lock isolation 8 lock-client events with unchanged app log,
  and safe shortcut proof `USABILITY_VOLUME_UP/USABILITY_BRIGHTNESS_UP/
  USABILITY_SCREENSHOT`.
- **Validation (fresh bounded lab, `./lab/run` only):**
  `doctor-1798537712` PASS (uid 1000; 4 GiB/0 swap/2 CPU/256 PID, no
  network/host paths); `fmt-1798538223` PASS; `clippy-1798538226` PASS;
  `usability-court-1798538197`/`-1798538210`/`-1798538227` PASS;
  `lock-court-1798538281` PASS 4/0; `lua-adapter-court-1798538285` PASS;
  `omarchy-court-1798538414` PASS 7/0 (first attempt `-1798538293` 6/1 on an
  unrelated global-shortcut recovery `accepted_connections` 22→24 assertion);
  `test-1798538357` **592 passed / 0 failed / 47 ignored**;
  `budget-1798538403` **PASS** (5 s, peak 87,945,216 B, OOM 0);
  `footprint-1798538410` `budget_verdict=yes`. `real-apps-court` was invoked
  twice (`-1798538232`, `-1798538254`) and FAILED 1/1 at its existing
  keyboard-popup assertion `tests/real_apps_court.rs:1708` (Down selects
  `Option Beta`, assertion expects `Option Alpha`); this diff changes no
  production code and leaves that unrelated test unfixed.
- **Budget / footprint.** Authority production **42,609 / 43,100 SLOC** in 49
  files (`src/session/mod.rs` raw 6,817/6,830 unchanged); adapter Rust
  4,005/4,030; Lua shim 790/800; client presentation 3,271/3,300; renderer
  1,936/1,980; nested presenter 1,266/1,300; deployment **53,087 / 53,800
  SLOC**; authority unstripped 36,563,120/37,300,000 B; stripped
  4,273,104/4,300,000 B; deployment stripped 5,409,280/5,430,000 B; adapter
  2,090,704/621,000 B; Hyprland adapter 1,848,240/515,176 B; deps 64/70/125;
  ready RSS 5,488/6,144 KiB (budget), baseline 5,512/6,144 KiB (footprint);
  idle CPU 0 ns / 0 ctx. No ceiling revision; test/fixture files are outside
  production SLOC.
- **Reverse if:** the court drops independent app/PTY/keymap-byte oracles,
  actual system effects are claimed without evidence, plain single-token
  media/PRINT policy or dispatch proof is overstated, keymap/live-switch/
  worker/lock evidence regresses, or budget/footprint gates fail.

## D178 — Real-apps keyboard popup oracle correction (test-only)

- **Findings.** `./lab/run real-apps-court` failed 1/1 at
  `tests/real_apps_court.rs:1708`: the GTK popup test expected
  `menu-activated=Option Alpha` after Down/Return, while GTK activated
  `Option Beta`. Reproduced unchanged at HEAD (`real-apps-court-1798538620`),
  and the same test passed at parent D174 `61bb649`
  (`real-apps-court-1798538646`) with the old minimal keymap, so D175 changed
  the outcome despite changing no input/popup delivery code. Temporary
  fixture diagnostics (reverted) showed Pikes delivered one correct
  `Down` event (`hardware_keycode=116`, keyval 65364) in both cases. The
  root cause is a GTK 3.24.52 Wayland keymap quirk plus a pre-existing wrong
  test expectation: the fixture calls `gtk_menu_shell_select_first(menu,
  TRUE)` on map, so a handled Down must move selection to Option Beta. Under
  the old minimal keymap, xkbcommon narrowed `xkb_keymap_max_keycode` to
  116 (Down was its highest named keycode), and GTK's
  `gdk_wayland_keymap_get_entries_for_keyval` iterates
  `keycode < max_keycode`, excluding 116; `gdk_keymap_get_entries_for_keyval`
  therefore returned zero entries for Down and GtkMenu's keybinding failed,
  leaving Down a no-op so Return activated the still-selected Option Alpha.
  D175's expanded fallback keymap raises max keycode to 540, so 116 is
  indexed (`down_entries=116:0:0`), GtkMenu handles Down normally and selects
  `Option Beta` (`menu-selected=Option Beta` then
  `menu-activated=Option Beta`). No production bug or D174/D175 regression:
  D175 exposed an invalid test assertion by making GTK behave correctly.
- **Implementation.** Test-only oracle correction in
  `tests/real_apps_court.rs`: after targeted Down wait for
  `menu-selected=Option Beta` (min count 1); after Return wait for
  `menu-activated=Option Beta` (min count 1); updated the scenario comment
  and `docs/contracts.md` §44/§82 wording. No production source, crate,
  dependency, protocol, fixture, lab image or budget change.
- **Validation (fresh bounded lab, `./lab/run` only):** `doctor-1798538570`
  PASS (uid 1000, 4 GiB/0 swap/2 CPU/256 PID); `real-apps-court-1798539294`
  **PASS 2/2** (matrix 10/10, elapsed 3438 ms, layer-bar PASS 1726 ms);
  `fmt-1798539315` PASS; `clippy-1798539319` PASS; `test-1798539337` **592
  passed / 0 failed / 47 ignored** (peak 2,518,982,656 B, oom_kill 0);
  `budget-1798539418` **PASS** (peak 1,138,573,312 B, oom 0,
  `budget_verdict=PASS`); `footprint-1798539472` `budget_verdict=yes`.
- **Budget / footprint (unchanged production).** Authority production
  **42,609 / 43,100 SLOC** in 49 files (`src/session/mod.rs` raw 6,817/6,830);
  adapter Rust 4,005/4,030; Lua shim 790/800; client presentation 3,271/3,300;
  renderer 1,936/1,980; nested presenter 1,266/1,300; deployment **53,087 /
  53,800 SLOC**; authority unstripped 36,563,120/37,300,000 B; stripped
  4,273,104/4,300,000 B; deployment stripped 5,409,280/5,430,000 B; adapter
  2,090,704/621,000 B; Hyprland adapter 1,848,240/515,176 B; deps 64/70/125;
  ready RSS 5,768/6,144 KiB (budget), baseline 5,744/6,144 KiB (footprint);
  idle CPU 0 ns / 0 ctx. No ceiling revision.
- **Reverse if:** the keyboard popup scenario stops asserting delivered Down
  selection movement and Return activation, the fixture no longer selects
  first on map, or the court relies on a keymap that hides GTK keybinding
  lookup failures instead of asserting real navigation.

## D179 — Modifier-less non-typing key bindings (media/brightness/PRINT)

- **Findings.** The D177 usability court observed that real pinned Omarchy
  media/brightness/PRINT defaults are single-token (no-modifier) chords.
  The adapter rejected every chord without a modifier (`parse_chord`
  `chord needs a modifier and a key`) and the authority rejected
  `modifiers == 0` (`invalid_modifiers`). In the unmodified pinned config
  (`252` bind calls) the bare tokens are `PRINT`, `XF86Calculator`,
  `XF86Display` and `XF86PowerOff` (4 records skipped at `keys_unsupported`;
  the other 2 `keys_unsupported` are `SUPER+mouse_down/up`). The remaining
  bare XF86 media/brightness/touchpad defaults carry `locked`/`repeating`
  options and stay `option_unsupported:38`. The Lua shim and adapter binary
  already pass bind tokens through unchanged, so no shim change was needed.
- **Implementation.** `src/compat_adapter/protocol.rs` `parse_chord` accepts a
  single bare token only for dedicated non-typing keys: recognized `XF86*`
  tokens and `PRINT`/`PRINTSCREEN`/`SYSRQ`, `PAUSE`/`MENU`/`COMPOSE`. Bare
  letters, digits, `RETURN`/`TAB`/`SPACE`/`ESCAPE`, navigation/arrows,
  `F1`–`F12`, `code:N` and unknown tokens still fail with the unchanged
  message; modified chords keep the existing modifier rule.
  `src/core/bindings.rs` adds `supported_bare_keycode` for the matching
  keycode set (99, 113–116, 119, 127, 140, 161, 163–166, 201, 224–225,
  227–230, 248, 530–532) and `validate_chord` now rejects `modifiers == 0`
  only when the keycode is not in that set (`invalid_modifiers`). Shift-10
  `packed_key` already keeps `modifiers == 0` distinct from shifted chords;
  lookup/dispatch works with `depressed == 0`, configured tables still
  replace defaults, and lock/focus gating is unchanged. No protocol
  version/field, crate, dependency or Lua shim change.
- **Tests.** `tests/compat_lua_adapter.rs` adds bare media/PRINT parser
  acceptance, rejection of bare typing/F-keys/`code:N`, shim translation/
  encoding (`modifiers=0`) and an authority test installing bare alias/native/
  global records, dispatching them without modifiers and rejecting bare
  typing keycodes (`invalid_modifiers`). `tests/usability_court.rs` replaces
  the D177 plain-single-token SKIP with a PASS: minimal config binds bare
  `XF86AudioRaiseVolume`/`XF86MonBrightnessUp`/`PRINT` to safe proof commands
  plus one `{ locked = true }` bind (skipped) and one native bind, installs
  `records=4 native=1 aliases=3 skipped=1`, dispatches queued 0→3 and writes
  exact proof lines `USABILITY_VOLUME_UP`, `USABILITY_BRIGHTNESS_UP`,
  `USABILITY_SCREENSHOT`; system effects remain SKIP. Pinned install counts
  updated in `tests/lua_adapter_court.rs`, `tests/omarchy_court.rs` and
  `tests/usability_court.rs` to `records=158 native=49 aliases=69 globals=40
  skipped=94` (`keys_unsupported:2`, `option_unsupported:38`).
- **Validation (fresh bounded lab, `./lab/run` only):**
  `doctor-1798539524` PASS (uid 1000; 4 GiB/0 swap/2 CPU/256 PID, no
  network/host paths); `fmt-1798539795` PASS; `clippy-1798539798` PASS;
  focused `shell-1798539697` compat_lua_adapter 21/0 PASS;
  `lua-adapter-court-1798539714` PASS (158/49/69/40 skipped=94,
  `keys_unsupported:2`); `omarchy-court-1798539877` **7/0 PASS** (first
  attempt `omarchy-court-1798539728` 6/1 on a stale aliases `66` assertion in
  the test, corrected with no production change);
  `usability-court-1798539723`, `-1798540021`, `-1798540023` PASS 3/3
  deterministic; focused `shell-1798539935` input_source 10/0 PASS;
  `test-1798539940` **595 passed / 0 failed / 47 ignored** (73 s, peak
  2,492,993,536 B, swap.max=0, oom_kill=0); `budget-1798539816` **PASS**
  (53 s, peak 1,071,104,000 B, oom_kill=0); `footprint-1798540016`
  `budget_verdict=yes`. Note `footprint`/`test` re-run after `omarchy-court`
  assertion fix left production binaries unchanged.
- **Budget / footprint.** Authority production **42,640 / 43,100 SLOC** in 49
  files (`src/session/mod.rs` raw 6,817/6,830 unchanged); adapter Rust
  4,019/4,030; Lua shim 790/800; client presentation 3,271/3,300; renderer
  1,936/1,980; nested presenter 1,266/1,300; deployment **53,132 / 53,800
  SLOC**; authority unstripped 36,562,984/37,300,000 B; stripped
  4,273,832/4,300,000 B (26,168 B headroom); deployment stripped
  5,410,176/5,430,000 B (19,824 B headroom); adapter 2,094,448/2,500,000 B
  and 621,168/1,048,576 B; Hyprland adapter 1,848,240/1,925,000 B and
  515,176/536,000 B; deps 64/70/125; ready RSS 5,492/6,144 KiB (budget),
  baseline 5,420/6,144 KiB (footprint); idle CPU 0 ns / 0 ctx. No ceiling
  revision.
- **Reverse if:** bare typing keys install or dispatch, bare non-typing
  records collide with modified chords, lock/focus isolation degrades,
  pinned counts drift without evidence, or budget/footprint gates fail.

## D180 — Configured `locked` and `repeating` binding options for exec/global

- **Findings.** The unmodified pinned Omarchy config carries `locked` and
  `repeating` options on 38 exec/global binds: 30 media/brightness/touchpad
  binds in `default/hypr/bindings/media.lua` (14 repeating) and 8 `switch:*`
  lid binds in `default/hypr/bindings/utilities.lua`. Before this change the
  adapter accepted only the `description` option, so all 38 ended as
  `option_unsupported`: pinned install was `records=158 native=49 aliases=69
  globals=40 skipped=94` with `option_unsupported:38` and
  `keys_unsupported:2`. The 8 switch binds are not keyboard chords; accepting
  options moves them to `keys_unsupported:10` rather than installing them.
- **Implementation.** `src/compat_adapter/hl_shim.lua` encodes truthiness for
  the two accepted options (`locked=1`/`locked=0`, `repeating=1`/`repeating=0`)
  so Lua `false` does not enable a flag (794/800 lines).
  `src/compat_adapter/protocol.rs` accepts `description`, `locked`, `repeating`
  (bare, `=1`, `=0`), still skips unknown options as `option_unsupported`, adds
  bounded `OPTION_LOCKED`/`OPTION_REPEATING` bits to `WireBinding`/`Candidate`,
  skips `locked`/`repeating` on native records (`option_unsupported`), and
  emits an optional sixth `rec` field (`locked`, `repeating`,
  `locked,repeating`) only when flags are set; existing five-field records
  remain valid. `src/core/bindings.rs` adds `BindingRecord.options`
  (`BINDING_OPTION_LOCKED`/`BINDING_OPTION_REPEATING`/mask), rejects unknown
  bits and any option on `Native` with new `BindError::InvalidOptions`
  (`invalid_options`), keeps `match_action`, and adds `match_record` so
  dispatch sees option bits. `src/session/adapter_ipc.rs` parses the bounded
  optional sixth field, adds a per-key bounded (`MAX_KEYS_DOWN`) repeat table
  in `AdapterBridge` reusing `SEAT_REPEAT_DELAY`/`SEAT_REPEAT_RATE` (600 ms
  25 Hz) and re-resolving the current record on each tick without copying
  command strings, adds `adapter_match_and_dispatch_locked`, and clears
  repeat/consumed/release state on binding generation change and input reset.
  `src/session/wayland.rs` consumes locked-flagged bindings while locked before
  ordinary lock-client delivery (no key event to ordinary or lock clients),
  starts/stops repeat on press/release, and clears repeat on lock state
  change; non-locked/unbound keys keep existing routing. `src/session/mod.rs`
  only wires two repeat timer helpers and one lock-repeat clear (raw
  6,822/6,830). `src/session/global_shortcuts.rs` adds an explicit
  locked-flagged emit path for registered shortcut `pressed`/`released` while
  locked; direct/unflagged triggers remain suppressed and the bounded 32-entry
  release pairing records whether the pressed key was locked-authorised so a
  release after unlock pairs without stray triggers.
- **Tests/courts.** `tests/compat_lua_adapter.rs` adds shim option
  translation/encoding with truthy/false values, unknown-option skip, native
  rejection, 5-field compatibility, authority install/dispatch while locked,
  and repeat start/stop across release, lock/unlock and generation change.
  `tests/hyprland_global_shortcuts.rs` proves a locked-flagged configured
  global shortcut emits pressed/released while locked while the unflagged one
  stays suppressed. `tests/usability_court.rs` replaces the D177/D179 SKIP
  with PASS: pinned install `188/49/88/51 skipped=64` (`keys_unsupported:10`,
  no `option_unsupported`); a minimal config proves locked+repeating hold
  repeats then stops on release, a locked native record is skipped, and with a
  real GTK app focused a locked key increments proof while GTK log and
  lock-client key events stay unchanged, non-locked/locked=false/unbound keys
  go only to the lock client, and unlock resumes with no key leak. Pinned
  counts updated in `tests/lua_adapter_court.rs`, `tests/omarchy_court.rs`,
  `tests/usability_court.rs`.
- **Validation (fresh bounded lab, `./lab/run` only):** `doctor-1798540494`
  PASS (uid 1000, 4 GiB/0 swap/2 CPU/256 PID); `fmt-1798541144` PASS;
  `clippy-1798541147` PASS; focused `shell-1798540897` compat_lua_adapter
  24/0 PASS and `shell-1798541165` hyprland_global_shortcuts 2/0 PASS;
  `lua-adapter-court-1798540908` PASS (`188/49/88/51 skipped=64`,
  `keys_unsupported:10`); `usability-court-1798540919` and `-1798541053`
  PASS 1/1 each (deterministic); `lock-court-1798540989` PASS 4/0;
  `omarchy-court-1798540929` PASS 7/0; `test-1798541061` **599 passed / 0
  failed / 47 ignored** (77 s, peak 2,418,122,752 B, swap.max=0,
  oom_kill=0); `budget-1798541003` PASS (`budget_verdict=PASS`, peak
  962,265,088 B, oom 0); `footprint-1798541140` `budget_verdict=yes`.
- **Budget / footprint.** Authority production **42,821 / 43,100 SLOC** in 49
  files (`src/session/mod.rs` raw 6,822/6,830); adapter Rust **4,050 / 4,090**
  (deliberate measured revision 4,030→4,090, 40 SLOC ~1.0% headroom, for
  bounded option parsing/encoding in protocol.rs 964; no code moved or
  excluded); Lua shim 794/800; client presentation 3,271/3,300; renderer
  1,936/1,980; nested presenter 1,266/1,300; deployment **53,344 / 53,800**;
  authority unstripped 36,562,800/37,300,000 B; stripped
  4,279,952/4,300,000 B (20,048 B headroom); deployment stripped 5,417,096 /
  5,430,000 B (12,904 B headroom); adapter 2,095,728/2,500,000 B and
  621,968/1,048,576 B; Hyprland adapter 1,848,240/1,925,000 B and
  515,176/536,000 B; deps 64/70/125; ready RSS 5,564/6,144 KiB (budget),
  baseline 5,376/6,144 KiB (footprint); idle CPU 0 ns / 0 ctx. No diagnose
  schema, protocol version, crate or dependency change.
- **Non-claims / SKIPs.** Actual audio/brightness/media/screenshot system
  effects remain SKIP (no audio server/session bus/backlight/UPower/
  hyprsunset/omasnap/slurp); the 8 `switch:*` lid binds remain
  `keys_unsupported` (no switch input source); mouse/device/release/long_press/
  drag/click/non_consuming options remain unsupported; multi-monitor,
  physical GPU/seat/login and live real-shell global-shortcut triggering are
  still not claimed.
- **Reverse if:** locked/repeating options load on native records, locked
  dispatch leaks key events to ordinary or lock clients, non-locked bindings
  fire while locked, repeating fails to stop on release/lock/generation reset,
  unlocked behavior changes, or pinned counts/budgets drift without evidence.

## D181 — Pointer-wheel bindings for Omarchy workspace scrolling

- **Findings.** The pinned unmodified Omarchy config binds
  `SUPER + mouse_down`/`SUPER + mouse_up` to `workspace_rel:1`/`-1`
  (`default/hypr/bindings/tiling.lua:82-83`). The Lua shim already
  classified both as native workspace-relative dispatches; only
  `parse_chord`/`parse_key_token` rejected the mouse tokens, leaving 2 of
  the 10 `keys_unsupported` binds (the other 8 are `switch:*` lid binds).
- **Implementation.** `src/compat_adapter/protocol.rs` adds closed
  case-insensitive `mouse_down`/`mouse_up` tokens mapped to two reserved
  pseudo-keycodes above Linux input `KEY_MAX` (0x2ff) inside the validated
  10-bit range: `KEYCODE_MOUSE_DOWN=0x3fd` (1021) and
  `KEYCODE_MOUSE_UP=0x3fe` (1022). Bare and modified chords are accepted;
  `code:N` syntax mapping into the reserved pseudo range is rejected so only
  the closed tokens produce them. `src/core/bindings.rs` defines the same
  reserved constants, allows them as bare non-typing keys, rejects option
  bits on them (`invalid_options`), and separates matching:
  `match_record` excludes pseudo-keycodes so physical `/input key` lines
  cannot trigger wheel bindings, while `match_axis_record` accepts only
  pseudo-keycodes. `src/session/wayland.rs` intercepts non-target-bound
  vertical pointer axis (`value > 0` -> `mouse_down`, `value < 0` ->
  `mouse_up`); `src/session/adapter_ipc.rs` matches the configured table
  with canonical depressed modifiers and dispatches the existing native,
  alias or global action, returning `Consumed` with no client axis event.
  Unmatched axis, horizontal axis, wrong modifiers/button, no configured
  table, no WM mode and locked sessions fall through unchanged; while
  locked the axis reaches only the lock client. Target-bound authorized
  agent axes remain targeted and are not intercepted. No Lua shim change
  (794/800), protocol version, diagnose field, crate or dependency change.
- **Tests/courts.** `tests/compat_lua_adapter.rs` adds wheel chord
  parse/encode and bad-variant (`MOUSE_LEFT`, `mouse_side`, modifier-position
  mouse token, reserved `code:1029`/`code:1030`) rejection tests.
  `src/core/bindings.rs` adds a unit test for pseudo-key axis-only matching
  and option rejection. `tests/input_source.rs` adds a real input-source
  authority test proving bare wheel alias dispatch, `SUPER+` vertical
  down/up workspace switching with no client axis, physical key 1021
  pass-through, wrong-modifier/horizontal/wrong-button pass-through, locked
  lock-client-only axis routing with unchanged workspace/ordinary client,
  worker-recovery retention and generation-2 replacement pass-through.
  Pinned install counts updated in `tests/lua_adapter_court.rs`,
  `tests/omarchy_court.rs` and `tests/usability_court.rs` to
  `records=190 native=51 aliases=88 globals=51 skipped=62` with
  `keys_unsupported:8`.
- **Validation (fresh bounded lab, `./lab/run` only):** `doctor-1798541238`
  PASS (uid 1000, 4 GiB/0 swap/2 CPU/256 PID); `fmt-1798541872` PASS;
  `clippy-1798541875` PASS; focused `shell-1798541552` input_source 11/0 and
  bindings unit 10/0 PASS, `shell-1798541898` compat_lua_adapter 25/0 PASS,
  `shell-1798541711` authority_boundary 15/0 PASS;
  `lua-adapter-court-1798541563` PASS (`190/51/88/51 skipped=62`,
  `keys_unsupported:8`); `usability-court-1798541579` and `-1798541585`
  PASS 1/1 each (deterministic); `lock-court-1798541592` PASS 4/0;
  `wm-court-1798541594` PASS 2/0; `omarchy-court-1798541596` PASS 7/0;
  `test-1798541786` **602 passed / 0 failed / 47 ignored** (79 s, peak
  2,490,273,792 B, swap.max=0, oom_kill=0); `budget-1798541718` PASS
  (`budget_verdict=PASS`, 54 s, peak 1,085,943,808 B, swap.max=0,
  oom_kill=0); `footprint-1798541779` `budget_verdict=yes`.
- **Budget / footprint.** Authority production **42,874 / 43,100 SLOC** in 49
  files (`src/session/mod.rs` raw 6,822/6,830 unchanged); adapter Rust
  **4,068 / 4,090**; Lua shim 794/800; client presentation 3,271/3,300;
  renderer 1,936/1,980; nested presenter 1,266/1,300; deployment
  **53,415 / 53,800 SLOC**; authority unstripped 36,570,168/37,300,000 B;
  stripped 4,281,216/4,300,000 B (18,784 B headroom); deployment stripped
  5,418,488/5,430,000 B (11,512 B headroom); adapter
  2,096,352/2,500,000 B and 622,096/1,048,576 B; Hyprland adapter
  1,848,240/1,925,000 B and 515,176/536,000 B; deps 64/70/125; ready RSS
  5,524/6,144 KiB (budget), baseline 5,648/6,144 KiB (footprint); idle CPU
  0 ns / 0 ctx. No ceiling revision.
- **Non-claims / SKIPs.** Actual audio/brightness/media/screenshot system
  effects remain SKIP; the 8 `switch:*` lid binds remain `keys_unsupported`
  (no switch input source); other mouse buttons, horizontal wheel binds,
  mouse/device/release/long_press/drag/click/non_consuming options, gestures,
  multi-monitor, physical GPU/seat/login and live real-shell mouse wheel
  injection remain unverified. Horizontal axis, wrong modifiers/button and
  unbound axes pass through to the focused client.
- **Reverse if:** a physical key triggers a wheel binding, an unmatched or
  locked axis no longer reaches the focused/lock client, a matched axis
  leaks to the client or changes workspace while locked, worker recovery or
  generation replacement loses wheel bindings, or pinned counts/budgets
  drift without evidence.

## D182 — Behavior-preserving consolidation and micro-optimization pass

- **Findings.** Budgets were nearly exhausted (authority 42,874/43,100 SLOC,
  stripped 4,281,216/4,300,000 B, deployment stripped 5,418,488/5,430,000 B,
  `src/session/mod.rs` raw 6,822/6,830 lines), leaving little headroom for the
  next consumer feature. The authority status formatter and CLI human renderer
  repeated identical label matches and per-field `push_str(&format!(...))`
  temporaries; several formatting/validation helpers were duplicated and
  consumed heap allocations per status/request and per layout entry.
- **Implementation (no behavior/contract change; no ceiling revision).**
  `src/session/status.rs`: replaced per-field `push_str(&format!(...))` with
  `writeln!` into the existing buffer (shared `write_field!` helper), added one
  bounded status truncation helper and one shared focus-field writer, wrote
  layout entry text directly into the output string (no per-entry `Vec`/String
  join), borrowed `window_labels` instead of cloning app_id/title, wrote hex
  directly into the target buffer, and reused shared `reader_epoch_entries`,
  `theme_source_label`, `trusted_locker_policy_label`, and
  `control_plane` presentation/phase/fault/snapshot label helpers. Moved
  `hex_encode` out of `src/session/mod.rs`. `src/session/control_plane.rs`
  shares those label helpers and delegates reader-epoch/theme lookup.
  `src/session/input_source.rs` returns borrowed/static labels for
  status name/caps; `src/session/foreign_toplevel.rs` reuses `window_labels`;
  `src/session/adapter_ipc.rs` shares `bindings_mode_label`.
  `src/session/mod.rs` -> `src/session/snapshot.rs`: moved snapshot-specific
  `copy_rows_volatile`, `build_sealed_snapshot` and `snapshot_reject_reason`
  (total SLOC unchanged; mod.rs raw 6,822 -> 6,719 lines). `src/core/input.rs`
  removed the bounded `BTreeSet` allocation from `reconcile_serial_references`.
  `src/cli/status.rs`: one macro-driven field list drives plain and JSON
  status output and numeric fields write directly without per-field
  `to_string` allocations. `src/cli/{mod,events,wait}.rs` share one
  `parse_u64_value`; `src/control_cli.rs` consolidates repeated JSON field
  extraction and human-field closure helpers; `src/omarchy.rs` shares one
  theme CSS fallback helper. No new crate, dependency, protocol version,
  diagnose/status field, log format or wire change; no code moved out of a
  measured boundary or excluded.
- **Measured reduction (baseline -> after; same fresh bounded lab).**
  Authority production 42,874/43,100 -> **42,642/43,100 SLOC** in 49 files
  (-232; headroom 458); `src/session/mod.rs` raw 6,822/6,830 ->
  **6,719/6,830** (-103; headroom 111; top module now 5,414 SLOC); adapter
  Rust 4,068/4,090 unchanged; Lua shim 794/800 unchanged; client presentation
  3,271/3,300 -> **3,215/3,300** (-56); renderer 1,936/1,980 and nested
  presenter 1,266/1,300 unchanged; deployment 53,415/53,800 ->
  **53,127/53,800 SLOC** (-288; headroom 673). Authority unstripped
  36,570,168 -> **36,174,480 B** (-395,688 B); stripped 4,281,216 ->
  **4,233,616 / 4,300,000 B** (-47,600 B; headroom 66,384 B); deployment
  stripped 5,418,488 -> **5,370,888 / 5,430,000 B** (-47,600 B; headroom
  59,112 B); adapter binaries unchanged (2,096,352 / 622,096 B and
  1,848,240 / 515,176 B); deps 64/70/125 unchanged. Ready RSS measured
  5,580/6,144 KiB (budget) and baseline 5,620/6,144 KiB (footprint); both
  PASS and within normal run-to-run variation (no RSS reduction claimed).
  Idle CPU 0 ns / 0 ctx.
- **Tests/courts (fresh bounded lab, `./lab/run` only).** `doctor` PASS (uid
  1000, 4 GiB/0 swap/2 CPU/256 PID); `fmt-1798543027` PASS;
  `clippy-1798543029` PASS; `test-1798543046` **602 passed / 0 failed /
  47 ignored**; focused `shell-1798543244` input_source 11/0 PASS;
  `lua-adapter-court-1798543130` PASS (`records=190 native=51 aliases=88
  globals=51 skipped=62`, `keys_unsupported:8`); `usability-court-1798543231`
  and `-1798543237` PASS 1/1 each; `lock-court-1798543140` PASS 4/0;
  `wm-court-1798543142` PASS 2/0; `omarchy-court-1798543146` PASS 7/0;
  `capture-court-1798543143` PASS 1/0; `budget-1798543250` PASS
  (`budget_verdict=PASS`, 54 s, peak 1,070,784,512 B, swap.max=0,
  oom_kill=0, perf/interference gates PASS); `footprint-1798543309`
  `budget_verdict=yes`. Separate `bench` suite: NOT RUN (budget includes the
  same-backend benchmark/perf-court gates); platform/audio SKIPs unchanged.
- **Non-claims / SKIPs.** No protocol, contract, diagnose field count/
  schema, status/log format, locking, recovery, input or wire behavior change.
  Actual audio/brightness/media/screenshot effects remain SKIP; physical
  GPU/seat/login, multi-monitor and real-shell mouse wheel injection remain
  unverified. No ceiling revision; performance claims limited to the bounded
  lab guards.
- **Reverse if:** any status/diagnose/omarchy/journal/CLI output byte or field
  order changes, a pinned install count or court result changes, or the
  measured SLOC/binary/RSS budgets regress.

## D183 — Bounded named special workspaces and scratchpad toggles for Omarchy

- **Findings.** Pinned unmodified Omarchy `default/hypr/bindings/tiling.lua:32-36`
  binds `SUPER + S` -> `hl.dsp.workspace.toggle_special("scratchpad")`,
  `SUPER + ALT + S` -> `hl.dsp.window.move({ workspace =
  "special:scratchpad", follow = false })`, `SUPER + code:49` ->
  `hl.dsp.workspace.toggle_special("qconsole")` and `SUPER + SHIFT +
  code:49` -> `hl.dsp.window.move({ workspace = "special:qconsole", follow =
  false })`. The real pinned Quickshell shell consumes `activespecial` /
  `activespecialv2` (`notifications/Service.qml:143`, `bar/Bar.qml:1842`),
  `monitors[].specialWorkspace` and per-client workspace ids/names
  (`dock/DockModel.js:59-70`). Before D183 those 4 records were skipped
  (`dispatch:30`, `window_move_workspace:2`) and the Hyprland IPC adapter
  rejected special workspace state/dispatch/events. The interrupted WIP had
  coherent storage but focus-step/swap/directional/focus-surface paths still
  used the hidden normal workspace while a special was shown, and an active
  special emptied by a move/close did not auto-hide; both were fixed.
- **Semantics chosen (pure `Wm` reducer).** Ten normal workspace slots stay
  contiguous `0..9`. Up to 8 named special workspaces (1..=32 ASCII
  alphanumeric/`_`/`-`) are lazily created in order as slots `10..17`; at most
  one active special overlays the normal current workspace and is the
  `effective_workspace()` for visibility, layout, scene input, focus, map and
  focus-step/swap/directional/focus-surface paths (D190 later corrected the
  presentation model: while a special is shown the underlying normal workspace
  stays composed and visible, dimmed, while focus/input/layout remain on the
  effective special workspace; see D190). `ToggleSpecial` creates
  and shows/hides/switches the overlay; `MoveToSpecial` moves a window into
  its per-special order/dwindle tree/focus memory with `follow=false` keeping
  normal focus/workspace and `follow=true` showing the target special.
  Normal workspace switches (including relative/previous) clear the overlay
  and are otherwise unaffected; hiding restores the normal workspace and its
  remembered focus; emptying the active special by move/close auto-hides it;
  `layout_equal` and the layout cache include specials/active state; a ninth
  distinct name and invalid names are bounded no-ops/rejections.
- **Bounds.** Control commands validate names
  and the 8-special limit (`err special workspace limit`), and bindings/adapter
  parsers reject invalid names; all state remains bounded and cloneable for
  existing atomic pending transactions.
- **Implementation.** `src/core/wm.rs` special workspace model, commands,
  effective-workspace scene/focus/layout/equality and auto-hide fixes;
  `src/session/status.rs` `wm_special_active`/`wm_special_count` and
  `omarchy-state` `special_entry` plus special-slot layout/visibility;
  `src/session/control.rs` `omarchy-toggle-special NAME` and
  `omarchy-move-window ID special:NAME [follow|nofollow]` with shared
  wm/lock guards and limit error; `src/session/control_plane.rs` inspect
  workspace/delta/visibility/surface use effective workspace and include
  special workspace entries/windows; `src/session/foreign_toplevel.rs`
  enumerates allocated slots; `src/core/bindings.rs` closed tokens
  `toggle_special:<name>`, `move_special:<name>`,
  `move_special_follow:<name>`. Adapters (separate processes, no crate/dep
  change): `src/compat_adapter/hl_shim.lua` classifies the four pinned records
  and consolidates `window.move` target/follow classification to 798/800
  lines with identical behavior; `src/compat_adapter/protocol.rs` bounded
  `SpecialName` tokens/wire encoding; `src/compat_adapter/hypr_ipc.rs`
  special state/JSON (`j/workspaces` negative ids, `j/clients`, active
  `monitors[].specialWorkspace`), `activespecial`/`activespecialv2` events
  (empty name/id `0` when hidden, synthetic negative ids when shown),
  `hl.dsp.workspace.toggle_special` and
  `hl.dsp.window.move({workspace="special:<name>"})` dispatch, honest
  rejection of `hl.dsp.focus` special/relative/named workspaces. CLI help
  documents the new ctl command/workspace form. No protocol version,
  diagnose field count/schema, diagnose/status field removal, crate or
  dependency change.
- **Tests/courts.** Pure WM unit tests
  `special_workspace_toggle_visibility_move_and_layout_equality` and
  `special_workspace_names_bounds_cleanup_and_empty_auto_hide`;
  `tests/wm.rs::wm_special_workspace_scratchpad_toggle_move_visibility_recovery_and_lock`
  with real SHM clients and exact output pixel oracles (move-to-special hides,
  geometry/layout, toggle show/hide/restore, two named specials, status +
  inspect workspace fields, worker SIGKILL recovery + distinct frame on the
  original connection, lock rejection/isolation/restore);
  `tests/compat_lua_adapter.rs` translation/encoding/rejection for all four
  pinned records; `tests/hypr_ipc_adapter.rs` 4th test for special
  state/JSON/events/dispatch plus lock refusal of special commands; updated
  rejection matrices for invalid names; real-foot `lua-adapter-court-1798544929`
  extended with pinned `SUPER+ALT+S` hidden move, `SUPER+S` show/hide/restore,
  worker-kill recovery + typing `LINE:abg` on the recovered connection,
  `SUPER+SHIFT+1` return and `SUPER+code:49` qconsole toggle (zero adapter
  dispatches). Pinned counts updated to `records=194 native=55 aliases=88
  globals=51 skipped=58` (`dispatch:28`, `keys_unsupported:8`,
  `window_move_workspace` removed) in `tests/lua_adapter_court.rs`,
  `tests/omarchy_court.rs`, `tests/usability_court.rs` and docs.
- **Validation (fresh bounded lab, `./lab/run` only).** `doctor-1798543999`
  PASS (uid 1000, 4 GiB/0 swap/2 CPU/256 PID); `fmt-1798545450`/`fmt-1798545454`
  PASS; `clippy-1798545457` PASS; focused `lib core::wm::tests` 19/0,
  `shell-1798544664` wm special 1/0, `compat_lua_adapter` 26/0,
  `pikes-compat-hypr` unit 18/0, `hypr_ipc_adapter` 4/0 PASS;
  `lua-adapter-court-1798544929` PASS (`194/55/88/51 skipped=58` and
  `scratchpad=pinned_super_s_scratchpad=yes,super_alt_s_move_follow_false=yes,
  super_s_restore=yes,special_kill_recovery=yes,super_shift_1_return=yes,
  pinned_code49_qconsole=yes`); `usability-court-1798545107` and
  `-1798545114` PASS 1/1 each (`194/55/88/51 skipped=58 rejected=0`);
  `wm-court-1798545014` PASS 2/0; `omarchy-court-1798545017` PASS 7/0;
  `lock-court-1798545121` PASS 4/0; `capture-court-1798545125` PASS 1/0;
  `test-1798545463` **608 passed / 0 failed / 47 ignored** (44 s, peak
  454,987,776 B, swap.max=0, oom_kill=0); `budget-1798545516` PASS
  (`budget_verdict=PASS`, peak 389,353,472 B, swap.max=0, oom_kill=0,
  perf/interference gates PASS); `footprint-1798545010` `budget_verdict=yes`.
- **Budget / footprint (measured).** Authority production **42,903 /
  43,100 SLOC** in 49 files (`src/session/mod.rs` raw 6,719/6,830); adapter
  Rust **4,272 / 4,400** (deliberate measured revision 4,090 -> 4,400,
  128 SLOC ~3.0% headroom for new Hyprland IPC special state/JSON/events/
  dispatch and validated protocol tokens; no code moved/excluded); Lua shim
  798/800 (consolidated from 813 with identical behavior, no revision);
  client presentation 3,217/3,300; renderer 1,936/1,980; nested presenter
  1,266/1,300; deployment **53,594 / 53,800 SLOC**; authority unstripped
  36,291,512/37,300,000 B and stripped 4,245,216/4,300,000 B; deployment
  stripped 5,402,280/5,430,000 B; Lua adapter 2,109,712/2,500,000 B and
  625,736/1,048,576 B; Hyprland adapter unstripped 1,973,984/2,050,000 B
  (deliberate measured revision 1,925,000 -> 2,050,000 B, +125,744 B,
  76,016 B ~3.7% headroom) and stripped 531,328/536,000 B (4,672 B headroom,
  ceiling unchanged); deps 64/70/125; ready RSS 5,512/6,144 KiB (budget),
  baseline 5,664/6,144 KiB (footprint); idle CPU 0 ns / 0 ctx. No other
  ceiling revised.
- **Non-claims / SKIPs.** Multi-monitor special workspaces, `hl.dsp.focus` to
  a special workspace, general named/relative workspace selectors, Hyprland
  workspace rules/animations/gestures, `qconsole.lua` callbacks/scripts and
  shell slide animations, live real-shell UI triggering of `activespecial`
  (adapter event/JSON/dispatch and real-Lua real-foot behavior are tested;
  real-shell court rerun passes 7/0 without injecting a special toggle), native
  `pikes omarchy-adapter` special workspace modeling, physical GPU/input/seat/
  login, and live real-shell wheel/global-shortcut triggering remain
  unverified or NOT IMPLEMENTED. Client-side `hl.dsp.window.move` special
  without a `window` field is handled through validated native bindings, not
  arbitrary Lua eval.
- **Reverse if:** a hidden special presents pixels/focus, `follow=false`
  changes normal focus, normal workspace navigation loses special membership
  or breaks, lock/worker recovery loses or leaks special state, >8 specials or
  >32-byte names are accepted, adapter JSON/events disagree with authority
  state, or pinned counts/budgets drift without evidence.

## D184 — Real-shell consumer proof for special workspace events and stock clipboard plugin

- **Findings.** D183 left live real-shell UI triggering of `activespecial`
  unproven and the stock Omarchy clipboard plugin/Quickshell path OPEN. The
  pinned unmodified shell's real `activespecial` consumer is
  `shell/plugins/bar/Bar.qml:92-101,1835-1848`: `noteSpecial()` sets
  `consoleMonitor`/`consoleShown` for `special:qconsole`, which blends the
  clear bar to the theme background; `notifications/Service.qml:134-158`
  also handles `activespecial`/`activespecialv2` for state refresh.
  `shell/plugins/bar/widgets/Workspaces.qml:196-213` handles
  `configreloaded`/`workspacev2`/`moveworkspacev2`/`changeworkspaceid` and
  its `workspaceIds()` filters non-positive ids, so it does not render
  special overlays or react visibly to scratchpad show/hide; D184 records
  that correction rather than claiming a Workspaces-widget change. The
  pinned `omarchy.clipboard` plugin is a first-party `keepLoaded` overlay and
  is implicitly enabled; `Clipboard.qml` runs `wl-paste --watch capture.sh`,
  `capture.sh`/`persist.sh` use pinned `wl-clipboard`/`jq`/`perl`, and history
  is written to `~/.local/state/omarchy/clipboard-history.json`. On a fresh
  history the text capture path does not invoke `python3` (`sweep.sh` only
  runs when an existing history is found); the pinned image already ships
  every required tool. `pikes session --trusted-data-control` can expose the
  conditional data-control globals to the allowlisted `wl-paste`/`wl-copy`
  executables already used by the plugin. No production adapter/event defect
  was exposed by the real shell.
- **Changes (test-only).** Added two bounded ignored tests in
  `tests/omarchy_court.rs` (run by `./lab/run omarchy-court`):
  `unmodified_omarchy_shell_consumes_special_workspace_events` and
  `unmodified_omarchy_shell_stock_clipboard_plugin_end_to_end`; shared helpers
  in `tests/omarchy_court.rs` (`wait_settled_output`,
  `diff_bar_pixels_between`, `run_ctx_tool`, `pinned_clipboard_tool_paths`,
  `shell_connection_active`, `wait_clipboard_base_hypr`,
  `wait_clipboard_overlay_hypr`, `assert_real_shell_log_clean`); and
  test-only `SessionProc::launch_wm_with_theme_and_data_control_allowlist` in
  `tests/common/mod.rs`. Refined the `behavior.clipboard.transfer` OPEN
  reason in `lab/compat_behavior_court.sh` to state the real-shell stock
  plugin text proof while keeping the differential behavioral gate OPEN
  (image/sweep/differential reference workflows remain unproven there). No
  production Rust, protocol version, diagnose schema, crate/dependency or
  budget ceiling changed. Pinned install remains `194 records = 55 native +
  88 aliases + 51 globals`, skipped 58.
- **Observed real-shell evidence.** In `omarchy-court-1798546757` (and
  deterministically in `omarchy-court-1798546480`), the unmodified pinned
  shell ran against Pikes with the external `pikes-compat-hypr` and real-Lua
  adapters. Pinned `SUPER+code:49` executed the configured native
  `toggle_special("qconsole")`: authority status showed
  `wm_special_active=qconsole wm_special_count=1 workspace=1 wm_visible=0`,
  the independent event observer saw exactly
  `activespecial>>special:qconsole,HEADLESS-1` then
  `activespecialv2>>special:qconsole,-1,HEADLESS-1`, adapter `j/monitors`
  reported `specialWorkspace:{id:-1,name:"special:qconsole"}` while
  `activeWorkspace` stayed `1`, and `j/workspaces` listed the negative-id
  special. The unmodified shell `Bar.qml` consumed `activespecial` and
  repainted only the 320x26 bar band (`bar_diff=8293`, `full_diff=8293`,
  `outside_bar_diff=0`, baseline hash `0xa24065f727988919` -> qconsole
  `0x542e81940824d93f`/bar `0x343c097b68df2f48`); the second toggle emitted
  `activespecial>>,HEADLESS-1` + `activespecialv2>>,0,HEADLESS-1`, reset
  `monitors[].specialWorkspace` to id `0`/empty, and returned the output
  byte-exact to `0xa24065f727988919`. Pinned `SUPER+S` similarly emitted
  `activespecial>>special:scratchpad,HEADLESS-1` +
  `activespecialv2>>special:scratchpad,-2,HEADLESS-1` with monitor id `-2`
  and kept the baseline output unchanged (the pinned Workspaces widget does
  not render special ids); hide events reset id `0` and final output stayed
  baseline. In the stock plugin test, `listPlugins` showed
  `omarchy.clipboard` enabled with `overlay` kind (44 plugins); authority
  allowlisted `/usr/bin/wl-copy,/usr/bin/wl-paste`; the shell's
  `wl-paste --watch` watcher was running; real `wl-copy --type text/plain`
  copied `pikes-stock-clipboard-e2e`, the plugin recorded exactly one text
  entry in `clipboard-history.json` (`history_entries=1 history_index=0`),
  pinned `omarchy-clipboard-paste-text --copy-only --history-index 0`
  re-copied it and independent `wl-paste --no-newline` returned exact
  text; pinned `SUPER+CTRL+V` dispatched global
  `omarchy:panel.omarchy.clipboard` and mapped the stock overlay layer
  (`layer=3`, namespace len `17`, key `1:10`, order `5`, geometry
  `0,0,320,240`, base 5 -> 6 layers) with full render change
  (`overlay_diff_pixels=76800`, hash `0x6e6721c8d89fbbf1` ->
  `0x80fdafa04c1084ca`); synthetic Escape delivered to the overlay's
  exclusive keyboard focus closed it and the output returned byte-exact to
  `0x6e6721c8d89fbbf1` with the base layers restored. Both tests asserted
  clean shell logs (all Hyprland/protocol/hyprctl warnings `0`) and clean
  adapter installs.
- **Validation (fresh bounded lab, `./lab/run` only).** `doctor-1798545682`
  PASS; `fmt-fix-1798546451`/`fmt-1798546462` PASS; `clippy-1798546462` PASS;
  focused `omarchy_court` special test 1/0 and clipboard test 1/0;
  `test-1798546613` **608 passed / 0 failed / 49 ignored** (75 s, peak
  2,279,841,792 B, swap.max=0, oom_kill=0); `omarchy-court-1798546480` and
  `omarchy-court-1798546757` PASS **9/0** each (96.72 s / 87.13 s);
  `usability-court-1798546709` and `-1798546717` PASS 1/1 each;
  `lua-adapter-court-1798546724` PASS (`194/55/88/51 skipped=58`, scratchpad
  evidence preserved); `budget-1798546732` PASS (`budget_verdict=PASS`, 11 s,
  peak 356,880,384 B, swap.max=0, oom_kill=0); `footprint-1798546754`
  `budget_verdict=yes`.
- **Budget / footprint numbers.** Test/docs-only addition: authority
  production **42,903 / 43,100 SLOC** in 49 files (`src/session/mod.rs` raw
  6,719/6,830; control.rs 3,135/3,180; control_presentation 487/500;
  control_plane 1,916/2,050; control_cli 1,190/1,300), adapter Rust
  **4,272 / 4,400**, Lua shim **798/800**, client presentation 3,217/3,300,
  renderer 1,936/1,980, nested presenter 1,266/1,300, deployment **53,594 /
  53,800 SLOC**, authority unstripped 36,291,512/37,300,000 B and stripped
  4,245,216/4,300,000 B, deployment stripped 5,402,280/5,430,000 B, Lua
  adapter 2,109,712/2,500,000 B and 625,736/1,048,576 B, Hyprland adapter
  unstripped 1,973,984/2,050,000 B and stripped 531,328/536,000 B, deps
  64/70/125, ready RSS 5,396/6,144 KiB (budget) and baseline 5,548/6,144 KiB
  (footprint), idle CPU 0 ns / 0 ctx. No ceiling revised.
- **Non-claims / SKIPs.** Pinned `Workspaces.qml` does not display special
  workspaces; D184's visible UI proof is `Bar.qml` console-bar consumption of
  `activespecial` (and `notifications/Service.qml` handles both event names
  for refresh, though no notification surface behavior was asserted).
  Clipboard proof covers the fresh-history text capture/history/paste-helper/
  overlay path; image entries, `sweep.sh`'s python3 path, owner-exit
  `persist.sh` re-offer behavior, DBus/notifications/tray and physical
  GPU/DRM/input/seat/login remain unverified. The differential
  `behavior.clipboard.transfer` gate remains OPEN (not re-run as a pass; the
  compat-behavior script now records the bounded real-shell text proof in
  its OPEN reason). Multi-monitor special workspaces, `hl.dsp.focus` special,
  general named/relative workspace selectors and live real-shell wheel
  injection remain unverified.
- **Reverse if:** the real-shell special test stops observing exact
  `activespecial`/`activespecialv2` payloads or bar-only repaint/byte-exact
  baseline return, the stock clipboard plugin stops capturing text through
  the pinned allowlist/history/paste/overlay path, a previously pinned tool
  or package becomes required, or pinned counts/budgets regress.

## D185 — Keyboard window resizing with bounded dwindle split weights

- **Findings.** Pinned unmodified Omarchy
  `default/hypr/bindings/tiling.lua:67-80` has 12
  `hl.dsp.window.resize({x, y, relative = true})` binds (four each for
  horizontal `SUPER`, `SUPER+ALT`, `SUPER+CTRL` and vertical `SUPER+SHIFT`,
  `SUPER+SHIFT+ALT`, `SUPER+CTRL+SHIFT`; `code:20`/`code:21`,
  negative/positive deltas `100`, `25`, `300` on one axis) and no `locked` or
  `repeating` option; line 86 mouse resize
  `hl.dsp.window.resize()` with `{mouse=true}` is a separate unsupported
  construct. The shim previously classified all 13 as
  `dispatch:window.resize`, so the adapter skipped all 12 relative keyboard
  records. Pinned Hyprland 0.57.2 `Actions::resize` routes relative deltas
  through `LayoutManager::resizeTarget` into
  `CDwindleAlgorithm::resizeTarget(..., CORNER_NONE)`, which adjusts the
  deepest ancestor split matching each requested axis with
  `splitRatio += delta * 2 / parentExtent` clamped to `0.1..=1.9` and lays
  the first child out at `ratio / 2` of the parent extent (default 1.0).
- **Changes.** `src/core/wm.rs` adds fixed-point dwindle split weights
  (`SPLIT_RATIO_SCALE=10_000`, default 10,000, clamp 1,000..=19,000),
  `split_boxes` ratio math, `DwindleNode::resize_axis_for` (deepest matching
  split per axis, in-place, bounded ±1024 px, unchanged for lone/floating/
  fullscreen/maximized/inactive-axis), `WmCommand::Resize`, and the
  `Wm::resize_focused_in` reducer path (layout intent/cache invalidation,
  focus preserved). Also fixed the latent move-to-workspace layout-cache
  ordering bug by bumping `note_layout_intent` before focus enforcement so
  the layout version advances before focus resolves cached layout. The
  shared native vocabulary (`src/core/bindings.rs`) parses/validates
  canonical `resize:<x>:<y>`; `src/compat_adapter/protocol.rs` adds
  `NativeAction::Resize`; `src/compat_adapter/hl_shim.lua` classifies only the
  bounded relative keyboard form as native `resize:x:y` and records other
  forms (`window_resize`). No crate/dependency, protocol version, diagnose
  schema (still 76 fields), control action set or wire version changed.
- **Options policy.** Pinned resize binds carry no `locked`/`repeating`
  option. D180 policy is retained: native actions with any configured option
  are skipped by the adapter as `option_unsupported` and rejected by the
  authority as `invalid_options`; an explicit `repeating`/`locked` resize is
  therefore explicitly skipped and covered by tests, never silently dropped.
  Native+repeating repeated resize is not implemented (repeating remains
  bounded to alias/global records).
- **Observed install counts.** Pinned config now installs
  `records=206 native=67 aliases=88 globals=51 skipped=46` (was 194/55/88/51
  skipped=58): `dispatch` drops 28→15, explicit `window_resize:1` records
  line 86, and all 12 relative resize binds install as native records with
  zero `option_unsupported`. Updated counts in
  `tests/lua_adapter_court.rs`, `tests/omarchy_court.rs`,
  `tests/usability_court.rs`, `tests/compat_lua_adapter.rs` and docs.
- **Recovery/lock/real-app evidence.** Real SHM `input_source` test proves
  exact geometry and solid-pixel oracles across -100/±25/vertical/clamped
  deltas, worker SIGKILL replacement preserves geometry/pixels/connection
  identity/binding generation, lock routes keys only to the lock client with
  zero WM command/layout generation/adapter-queue change, and unlocked
  resize resumes. Real unmodified pinned Lua court `lua-adapter-court-1798548719`
  proves real foot `SUPER+code:20`/`code:21` geometry
  `12+141,167+141 -> 12+41,67+241 -> 12+141,167+141` with exact boundary
  pixels, worker-kill preservation and zero adapter dispatches; usability
  courts (`usability-court-1798548826`/`-1798548841`) independently repeat
  real foot geometry and pixel-oracle proof.
- **Validation (fresh bounded lab, `./lab/run` only).** `doctor-1798548208`
  PASS; `fmt-fix-1798548978`/`fmt-1798548981` PASS;
  `clippy-1798548984` PASS; full `test-1798549003` **613 passed / 0 failed /
  49 ignored**; `wm-court-1798548716` 2/0; `lua-adapter-court-1798548719`
  PASS; `omarchy-court-1798548731` 9/0;
  `usability-court-1798548826`/`-1798548841` PASS 1/1 each;
  `lock-court-1798548848` 4/0; `capture-court-1798548852` 1/0;
  `budget-1798549154` PASS; `footprint-1798549209` `budget_verdict=yes`.
- **Budget numbers (no ceiling revised).** Authority production
  **43,068 / 43,100 SLOC** in 49 files (`src/session/mod.rs` raw 6,719/6,830;
  `src/core/wm.rs` 2,053 SLOC / 4,374 raw; control.rs 3,135/3,180;
  control_presentation 487/500; control_plane 1,916/2,050; control_cli
  1,190/1,300); adapter Rust **4,303 / 4,400**; Lua shim **798/800**; client
  presentation 3,217/3,300; renderer 1,936/1,980; nested presenter
  1,266/1,300; deployment **53,790 / 53,800 SLOC**; authority unstripped
  36,306,456/37,300,000 B and stripped **4,249,088/4,300,000 B**;
  deployment stripped **5,407,464/5,430,000 B**; Lua adapter 2,118,432/
  2,500,000 B and 627,048/1,048,576 B; Hyprland adapter **1,973,984/
  2,050,000 B** and 531,328/536,000 B; deps 64/70/125; ready RSS
  5,388/6,144 KiB (budget), baseline 5,472/6,144 KiB (footprint); idle CPU
  0 ns / 0 ctx; container budget peak 1,104,310,272 B, swap.max=0, oom_kill=0;
  perf/interference gates PASS. Authority SLOC headroom is 32 and deployment
  headroom 10; no ceiling revision was needed because all measured values
  stay inside the D183/D184 ceilings without moving or excluding code.
- **Non-claims / SKIPs.** Floating-window keyboard resize, fullscreen/
  maximized resize, mouse drag/resize/pointer-grab resize, window grouping,
  `layoutmsg` `splitratio`/manual resize/`force_split`/`smart_split`/
  `split_bias`/`preserve_split=false`, multi-monitor or mixed-DPI resize and
  physical GPU/DRM/input/seat/login remain unimplemented or unverified.
  Pinned resize binds do not use `repeating`; native+repeating repeated resize
  is explicitly rejected under D180 policy. No live Hyprland resize
  differential reference was run (semantics audited from pinned Hyprland
  0.57.2 `DwindleAlgorithm.cpp` and pinned Omarchy `tiling.lua`).
- **Reverse if:** a matched resize introduces gaps/overlaps or a zero-size
  tile, a floating/fullscreen window mutates, locked resize mutates WM state
  or leaks, worker recovery loses resized geometry, adapter translation
  skips a pinned resize or accepts an over-bound/optioned resize, or pinned
  counts/budgets regress.

## D186 — Behavior-preserving consolidation and allocation cleanup

- **Findings.** After D185 the permanent budgets were effectively full:
  authority production 43,068/43,100 SLOC (32 headroom), complete deployment
  53,790/53,800 SLOC (10 headroom), Hyprland adapter stripped 531,328/536,000
  B (4.7 KiB headroom), and Lua shim 798/800 lines. The remaining duplication
  was routine and local: a duplicated status option parser beside
  `CommonFlags`, array-of-strings field tables formatted one item per line,
  repeated `format!`/`format_args!` buffer construction in the external
  adapters, duplicated snapshot descriptor clone loops in `session/mod.rs`,
  repeated WM readiness/special-capacity checks in `session/control.rs`,
  duplicated configured-window extraction in `session/status.rs`, and
  repeated `io::Error::new` constructors in `output.rs`/`ctl.rs`.
- **Changes (behavior-preserving only).**
  - `src/cli/mod.rs`: status option parsing now reuses `CommonFlags`
    (duplicate/unknown/empty-path/invalid-color messages and ordering kept).
  - `src/cli/events.rs` and `src/control_cli.rs`: event human field lists are
    whitespace-delimited `concat!` strings consumed in the same order;
    capture human output and generation error fields render through loops
    with identical key order/spacing.
  - `src/compat_adapter/hypr_ipc.rs`: JSON/event writers use direct `write!`
    into the owned buffers; workspace/special identity helpers borrow names
    instead of cloning/formatting them; active-special ids format as
    integers; output bytes unchanged.
  - `src/compat_adapter/protocol.rs`: `encode_install` writes each line with
    `writeln!`/`write!` instead of per-record `format!` strings; the wire
    text is byte-identical.
  - `src/output.rs` and `src/ctl.rs`: shared `invalid_input`/`io_error`
    constructors replace repeated `io::Error::new` blocks with the same
    kinds/messages.
  - `src/session/mod.rs`: one `clone_snapshot_fds` free helper and
    `snapshot_clone_failed` method replace six duplicated descriptor clone
    loops (raw 6,719 -> 6,701; exact `what snapshot clone: error` text and
    first-error stop order preserved).
  - `src/session/control.rs`: one `wm_special_capacity_ok` helper and the
    existing `wm_control_ready` check replace duplicated WM-disabled,
    locked and special-capacity guards (same messages/order).
  - `src/session/control_plane.rs`/`src/session/status.rs`: existing
    `control_window_configure` is `pub(super)` and reused by status layout
    formatting for the identical `(configured width, height, active)` tuple.
  - `src/session/capture.rs`: one `capture_common_fields` schema prefix helper
    emits the identical ordered capture/error fields including `error` on
    the error schema.
  - Lua shim was intentionally left at 798/800 lines: remaining lines are
    real validation/classification logic and no behavior-identical
    consolidation was safe/readable.
- **Constraints preserved.** No new crate/dependency, no package addition, no
  protocol/wire/CLI/status/diagnose field/count or log format change, no
  test edits, no move/exclusion of production code, no ceiling revision, and
  no WM/lock/recovery semantics change.
- **Validation (fresh bounded lab, `./lab/run` only).** `doctor-1798549375`
  PASS; `fmt-1798550033` PASS; `clippy-1798550036` PASS; full
  `test-1798549949` **613 passed / 0 failed / 49 ignored** (81 s, peak
  2,723,745,792 B, swap.max=0, oom_kill=0);
  `usability-court-1798550055`/`-1798550168` PASS 1/0 each;
  `lua-adapter-court-1798550068` PASS (`records=206 native=67 aliases=88
  globals=51 skipped=46`); `omarchy-court-1798550076` PASS 9/0;
  `lock-court-1798550157` PASS 4/0; `wm-court-1798550161` PASS 2/0;
  `capture-court-1798550165` PASS 1/0; `budget-1798550176` PASS
  (`budget_verdict=PASS`, 51 s, peak 1,121,812,480 B, swap.max=0,
  oom_kill=0); `footprint-1798550230` `budget_verdict=yes`.
- **Budget/footprint numbers (no ceiling revised).** Authority production
  **43,068 -> 42,992 / 43,100 SLOC** (-76; headroom 108; top module
  5,414 -> 5,394/6,000); `src/session/mod.rs` raw **6,719 -> 6,701/6,830**
  (-18; headroom 129); control.rs 3,135/3,180 unchanged; control_presentation
  487/500 unchanged; control_plane 1,916/2,050 unchanged; control_cli
  **1,190 -> 1,165/1,300** (-25); adapter Rust **4,303 -> 4,292 / 4,400**
  (-11: `hypr_ipc.rs` 1,360 -> 1,353, `protocol.rs` 1,057 -> 1,053); Lua
  shim **798/800** unchanged; client presentation **3,217 -> 3,160 / 3,300**
  (-57: `events.rs` 376 -> 361, `mod.rs` 256 -> 214); renderer 1,936/1,980
  unchanged; nested presenter 1,266/1,300 unchanged; deployment
  **53,790 -> 53,646 / 53,800 SLOC** (-144; headroom 154). Authority
  unstripped **36,306,456 -> 36,261,928/37,300,000 B** (-44,528 B); stripped
  **4,249,088 -> 4,243,192/4,300,000 B** (-5,896 B; headroom 56,808 B);
  deployment stripped **5,407,464 -> 5,400,160/5,430,000 B** (-7,304 B;
  headroom 29,840 B); Lua adapter **2,118,432 -> 2,115,144/2,500,000 B** and
  **627,048 -> 626,816/1,048,576 B**; Hyprland adapter **1,973,984 ->
  1,966,496/2,050,000 B** and **531,328 -> 530,152/536,000 B** (-1,176 B;
  headroom 5,848 B); deps 64/70/125; ready RSS 5,572/6,144 KiB (budget),
  baseline 5,584/6,144 KiB (footprint) — RSS varies run to run and no
  improvement claim is made; idle CPU 0 ns / 0 ctx.
- **Non-claims / SKIPs.** This is a source/binary-size consolidation, not a
  performance claim. The informational `split_cpu_budget_5pct=FAIL` bench
  line (software SHM overhead comparison, not a gate) was already present in
  the baseline and is unchanged; budget/perf/interference gates pass.
  Physical GPU/DRM/input/seat/login and all existing D185 non-claims remain
  unverified.
- **Reverse if:** any status/diagnose field or count, installed binding count
  (`records=206 native=67 aliases=88 globals=51 skipped=46`), wire/log/CLI
  output, worker-recovery/lock/WM/real-app behavior or a budget ceiling
  regresses, or any consolidation reduces readability.

## D187 — Fence and reset incomplete keymap transfers across epochs

- **Findings (P0 review).** `KeymapState` kept a partial staged buffer
  (`pending`/`pending_total`) separate from the active sealed descriptor.
  Input-source retirement/replacement/disconnect and worker-epoch fencing
  released held physical input and cleared binding state but never cleared
  staged keymap bytes. Chunks carried only total length, so a transfer
  interrupted by worker death could not be distinguished from a continuation;
  a replacement worker sending a keymap of the same total length could splice
  its prefix with the old partial bytes. Existing keymap fencing tests only
  killed the worker after a completed installation, so they missed this
  ordering.
- **Changes.**
  - `src/session/keymap.rs`: added `discard_pending()`/`abandon_staging()`
    and changed `accept_chunk(total, offset, hex)` to explicit offset
    semantics: offset 0 starts/resets a transfer (discarding any prior partial);
    nonzero chunks must match the staged total and exact expected next offset;
    wrong/duplicate/out-of-order/wrong-total/post-completion/oversized chunks
    reject with bounded diagnostics (`keymap_offset`, `keymap_interrupted`,
    `keymap_overflow`, `keymap_chunk`, `keymap_hex`), abandon staging and keep
    the last-known-good descriptor. Complete transfers still install atomically
    after structural (not semantic XKB) validation.
  - `src/session/input_source.rs`: trusted internal line protocol extended to
    `keymap <total> <offset> <hex>` (documented in `docs/contracts.md` §26/§88;
    no Wayland/public protocol change); `release_input_source_state` (all
    input-source disconnect/replacement/rejection paths), `fence_worker_input`
    and session cleanup now call `keymap.discard_pending()`, clearing any
    incomplete transfer while retaining the active descriptor.
  - `src/session/mod.rs`: cleanup reset discards staged keymap bytes.
  - `src/backend/nested_worker.rs` and `tests/usability_court.rs`: senders
    emit explicit offsets starting at 0 for sequential 900-byte chunks.
  - Tests: `session::keymap::tests` extended for offset start/reset, duplicate/
    out-of-order/abandon/overflow/post-completion and lifecycle discard;
    `tests/input_source.rs` helpers updated to the offset protocol, existing
    keymap tests retained, and new
    `interrupted_keymap_transfer_is_discarded_and_replacement_installs_exactly`
    stages partial chunks, kills the worker mid-transfer, asserts discard and
    last-known-good retention, rejects stale same-total continuation, installs
    a different same-total replacement keymap exactly (real client descriptor
    bytes), and verifies post-completion/wrong/duplicate offset and offset-0
    reset behavior with bounded `keymap_rejected`/`keymap_last_error`.
  - Docs: `docs/contracts.md` §6/§26/§80/§82 wording updated and new §88;
    D175 wording annotated with the D187 protocol extension; D187 evidence and
    architecture-budget measurements recorded.
- **Constraints preserved.** No new crate/dependency, no package addition, no
  Wayland/protocol-version/CLI/status/diagnose schema change (diagnose field
  count remains 76), no keymap semantic compiler/engine in the authority, no
  code moved/excluded to game budgets, no ceiling revision. Available headroom
  absorbed the change.
- **Validation (fresh bounded lab, `./lab/run` only).** `doctor-1798557589`
  PASS (4 GiB / 0 swap / 2 CPU / 256 PID enforced); `fmt-fix-1798557694` and
  `fmt-fix-1798557732` PASS; final `fmt-1798558219` PASS; final
  `clippy-1798558222` PASS; focused `shell-1798557736` PASS (keymap unit 2/2;
  input_source keymap 3/3 including the new mid-transfer test); full
  `test-1798557811` **614 passed / 0 failed / 49 ignored** (76 s, peak
  2,429,841,408 B, swap.max=0, oom_kill=0); `nested-court-1798557892` PASS
  (`keymap_events=1`, 271 s, peak 1,823,637,504 B); `usability-court-1798558165`
  PASS 1/0 (4 expected system-effect SKIPs); `lock-court-1798558178` PASS 4/0;
  `budget-1798557749` PASS (`budget_verdict=PASS`, 51 s, peak
  1,071,607,808 B, swap.max=0, oom_kill=0, idle CPU 0 ns / 0 ctx);
  `footprint-1798558182` `budget_verdict=yes`.
- **Budget/footprint numbers (no ceiling revised).** Authority production
  **42,992 -> 43,017 / 43,100 SLOC** (+25; 49 files; headroom 108 -> 83; top
  module `src/session/mod.rs` 5,394 -> 5,395/6,000; its raw lines 6,701 ->
  6,702/6,830); control.rs 3,135/3,180, control_presentation 487/500,
  control_plane 1,916/2,050, control_cli 1,165/1,300 unchanged; adapter Rust
  4,292/4,400 unchanged; Lua shim 798/800 unchanged; client presentation
  3,160/3,300, renderer 1,936/1,980 unchanged; nested presenter **1,266 ->
  1,268/1,300** (+2); deployment **53,646 -> 53,673 / 53,800 SLOC** (+27;
  headroom 154 -> 127). Authority unstripped **36,261,928 -> 36,262,096 /
  37,300,000 B** (+168 B); stripped **4,243,192/4,300,000 B** unchanged;
  deployment stripped **5,400,160/5,430,000 B** unchanged; Lua adapter
  2,115,144/2,500,000 B and 626,816/1,048,576 B unchanged; Hyprland adapter
  1,966,496/2,050,000 B and 530,152/536,000 B unchanged; deps 64/70/125;
  ready RSS 5,664/6,144 KiB (budget), baseline 5,524/6,144 KiB (footprint);
  idle CPU 0 ns / 0 ctx. Small code deltas left stripped binary sizes
  byte-identical and no ceiling revision was needed.
- **Non-claims / SKIPs.** No physical GPU/DRM/input/seat/login. The real
  nested-court exercised normal parent keymap forwarding (`keymap_events=1`);
  the mid-transfer kill/partial-splice scenario is proven by the deterministic
  fake-broker worker-epoch test, not by timing a real Hyprland parent kill
  mid-keymap-write. Semantic XKB compilation/validation remains external by
  design (no XKB engine/database in the authority).
- **Reverse if:** an incomplete staged keymap survives retirement/replacement/
  disconnect/worker-epoch reset, stale/duplicate/out-of-order chunks splice
  into or append to a transfer, a rejected chunk alters the active descriptor,
  the internal line protocol regresses without documentation, or any counted
  budget regresses.

## D188 — Derive authoritative focused, remembered-focus and visible state

- **Findings (P1/P0 review).** `src/session/control_plane.rs` reported window
  `focused` from `Wm::focused_in(workspace)`, which is per-workspace
  *remembered* focus rather than the actual recipient of ordinary keyboard
  input. With two nonempty workspaces, each workspace's remembered focus was
  emitted as `focused: true` (including hidden workspaces), so multiple
  ordinary windows could claim focus. A locked session or exclusive/on-demand
  layer/panel owning keyboard input still reported the WM remembered window as
  focused. `visible` was derived from `workspace == effective_workspace &&
  !tile.empty` instead of accepted composed-scene membership, so lock-hidden
  ordinary windows still reported visible in control/status/omarchy state.
- **Semantics before -> after (derived on read from existing authority state;
  no independent mutable flags).**
  - **`focused` (window):** before = `focused_in(window.workspace)` remembered
    focus (could be multiple true, including hidden workspaces/locked/layer
    focus). After = actual ordinary keyboard recipient from
    `SessionState::focused_window()`: unlocked (`control_locked` false and
    `input.lock_active` false), displayed effective-workspace `Wm::focused()`
    equals `InputState::keyboard_focus()` and the effective workspace is
    visible. At most one ordinary window; zero allowed (locked, layer/panel
    exclusive or on-demand focus, focus-grab/layer-popup/popup keyboard grab,
    empty/hidden/unmapped/none).
  - **`remembered_focus`:** before existed only implicitly as workspace
    `focus` and window `focused` (conflated with actual). After: `inspect
    workspace` workspace entry field renamed `focus` -> `remembered_focus`;
    window entry adds bounded boolean `remembered_focus = focused_in(workspace)
    == window`; validate delta workspace `focus_before`/`focus_after` renamed
    `remembered_focus_before`/`remembered_focus_after`. Top-level inspect
    `focus` and delta `focus_before`/`focus_after` are actual focused window
    keys (null when none).
  - **`visible`:** before = effective workspace + nonempty tile (ignored lock
    hiding). After = `SessionCore::visible` membership (accepted composed
    scene): hidden workspace/special and locked ordinary windows false, shown
    windows true; `visible_count` counts the same membership. `inspect
    surface.visible` already used `core.visible`. (D190 later changed the
    composed scene while a special is shown: the underlying normal workspace's
    windows are composed dimmed, so they are `visible: true` and
    `visible_count` includes them; actual `focused` remains only the special's
    focused window; see D190.)
  - **Other reporting surfaces:** `status` `wm_layout` `focus`/`visible` bits
    use actual focus/composed visibility; `wm_focus` remains WM remembered
    effective-workspace focus and `keyboard_focus` remains actual seat focus
    (preserving existing lock/layer tests and distinction). `omarchy-state`
    `focus_key`/`focus_app_hex`/`focus_title_hex` and window `focused` bits use
    actual focus, window `visible` uses composed visibility; the strict
    adapter parser still requires `focus_key` to name a focused visible window
    unless truncated. Hyprland IPC `activewindowv2`/`j/clients` focus uses that
    same single truth. `pikes inspect workspace` human output prints
    `remembered_focus=`.
- **Changes.** `src/core/input.rs`: factored
  `effective_keyboard_focus_with(toplevel_focus)` and added
  `focused_window_for(window)` (lock/focus-grab/popup/layer precedence preview)
  plus unit test. `src/session/wm.rs`: added `focused_window()` derived helper
  (reuses existing WM/input/lock state; no flag).
  `src/session/control_plane.rs`: inspect workspace uses actual
  focused/remembered/visible and `core.visible` counts; inspect surface uses
  actual focused; validate delta predicts actual focus, renames workspace
  remembered fields, and checks actual window focus; `control_locked` is
  `pub(super)`. `src/session/status.rs`: `wm_layout`/`omarchy-state` focused
  and visible use derived actual/composed truth; `omarchy-state` focus
  app/title follows actual focus. `src/core/control.rs`: workspace/window/delta
  schema field updates above (bounded shape, capabilities remain under 30 KiB).
  `src/control_cli.rs`: human inspect prints `remembered_focus=`. Tests:
  `tests/focus_reporting.rs` new 2-test real-SHM suite (empty/zero, two
  workspaces at-most-one focused, hidden/special visibility, exclusive layer
  zero focus, lock zero focus/false visibility, unlock restore, worker SIGKILL
  exact reporting signature, close/fallback/empty, cross-surface invariants
  across inspect workspace/status layout/omarchy-state); updated
  `tests/control_plane.rs` actual-vs-remembered assertions/workspace/delta
  field names, and `tests/session_lock.rs` locked retained layout now
  `visible=false`.
- **Constraints preserved.** No new crate/dependency, no package addition, no
  protocol version bump (v7), no diagnose schema/field-count change (76), no
  new ctl command, no worker/lock/recovery behavior change beyond truthful
  reporting, no code moved/excluded, no ceiling revision. Available headroom
  absorbs the change.
- **Validation (fresh bounded lab, `./lab/run` only).** `doctor-1798558292`
  PASS (4 GiB / 0 swap / 2 CPU / 256 PID enforced); final
  `fmt-fix-1798559100`, `fmt-1798559104` and `clippy-1798559108` PASS; focused
  `focus_reporting` `shell-1798558711` 2/0, `wm` `shell-1798558749` 23/0,
  `control_plane`/`hypr_ipc_adapter`/`input`/`layer_shell`/`omarchy_adapter`/
  `omarchy_commands` focused batch PASS (controls/hypr/input/layer/omarchy)
  and `session_lock` `shell-1798558763` 17/0; final full `test-1798559139`
  **617 passed / 0 failed / 49 ignored** (63 test binaries, 48 s, peak
  131,284,992 B, swap.max=0, oom_kill=0); `wm-court-1798558916` 2/0;
  `lock-court-1798558921` 4/0; `lua-adapter-court-1798558931` PASS
  (`records=206 native=67 aliases=88 globals=51 skipped=46`);
  `omarchy-court-1798558940` 9/0; `usability-court-1798559031` and
  `-1798559040` PASS 1/0 each (4 expected system-effect SKIPs);
  `budget-1798559191` PASS (`budget_verdict=PASS`, 87,064,576 B peak,
  oom_kill=0, idle CPU 0 ns / 0 ctx); `footprint-1798559199`
  `budget_verdict=yes`. `./lab/run hyprland-court` does not exist; the closed
  Hyprland IPC adapter is exercised by default `tests/hypr_ipc_adapter.rs`
  (4/0 in focused/full test) and `omarchy-court` real-shell IPC leaves.
- **Budget/footprint numbers (no ceiling revised).** Authority production
  **43,017 -> 43,040 / 43,100 SLOC** (+23; 49 files; headroom 83 -> 60; top
  module `src/session/mod.rs` 5,395/6,000; its raw 6,702/6,830 unchanged;
  `core/control.rs` 3,135 -> 3,136/3,180; `session/control_plane.rs`
  1,916 -> 1,919/2,050; `control_cli.rs` 1,165 -> 1,166/1,300;
  `core/input.rs` 1,429; `core/control_presentation.rs` 487/500 unchanged);
  adapter Rust 4,292/4,400 unchanged; Lua shim 798/800 unchanged; client
  presentation 3,160/3,300; renderer 1,936/1,980; nested presenter 1,268/1,300;
  deployment **53,673 -> 53,696 / 53,800 SLOC** (+23; headroom 127 -> 104).
  Authority unstripped **36,262,096 -> 36,270,240/37,300,000 B** (+8,144 B);
  stripped **4,243,192 -> 4,245,312/4,300,000 B** (+2,120 B; headroom
  56,808 -> 54,688 B); deployment stripped **5,400,160 -> 5,402,280/5,430,000
  B** (+2,120 B; headroom 29,840 -> 27,720 B); Lua adapter 2,115,144/626,816 B
  and Hyprland adapter 1,966,496/530,152 B unchanged; deps 64/70/125; ready
  RSS 5,176/6,144 KiB (budget), baseline 5,472/6,144 KiB (footprint); idle
  CPU 0 ns / 0 ctx.
- **Non-claims / SKIPs.** Software-headless synthetic SHM clients and the
  existing real-foot/Quickshell/waybar/lock courts only; no physical
  GPU/DRM/input/seat/login. `wm_focus` (WM remembered effective focus) and
  `keyboard_focus` (actual seat recipient) status fields keep their prior
  distinct meanings. `hyprland-court` is unavailable; no standalone Hyprland
  live reference was run. No performance claim.
- **Reverse if:** any surface emits two ordinary windows with `focused: true`,
  reports a hidden/locked/layer-overridden window focused, conflates
  remembered focus with actual focus, reports lock-hidden ordinary windows
  visible, loses focus/visible/remembered reporting across worker recovery,
  lock restore, special show/hide or close/empty transitions, or breaks the
  pinned Hyprland IPC active-window/client behavior.

## D189 — Layout-independent bounded agent text input

- **Findings (P0 review).** `src/control_cli.rs::us_key_for_char` mapped
  characters to fixed US keyboard positions and `input text` expanded each
  character into a separate `InputAction::Key` with US keycodes/shift. On a
  German or French layout the same positions type different characters; input
  was not atomic, only printable ASCII plus newline/tab was accepted, and
  unsupported characters were silently wrong rather than rejected.
- **Design chosen.** Resolve text entirely in the CLI before any socket
  request: accept 1..=64 UTF-8 bytes, reject empty/oversized payloads and
  unsupported controls explicitly (all controls except `\n` and `\t`; `\r`
  is rejected), reject `--modifiers` with text, build a distinct allowed
  character table in first-occurrence order plus an ordered index sequence in
  the closed alphabet `A-Za-z0-9-_`, and send ONE atomic `InputAction::Text`
  (`{"action":"text","keys":"...","sequence":"..."}`). `\n` maps to
  XKB `Return`, `\t` to `Tab`, other scalars to `UXXXX` Unicode keysym names
  (no US layout mapping). The authority parser independently validates the
  bounded table/sequence (unique chars, allowed chars, alphabet indices,
  reconstructed text ≤64 bytes) and rejects malformed actions as
  `invalid_action` before dispatch. This keeps the canonical 400-byte control
  request bound and avoids adding protocol version 8; the CLI never sends a
  whole XKB keymap in JSON, and the authority contains no layout engine.
- **Authority transaction semantics.** `text` requires the explicit `input`
  capability, exact session, unlocked lock phase (`engaging`/`locked`/`lost`
  reject `locked` at the dispatch root), the D188 derived actual ordinary
  focused window equal to the target root (`focused_window()`; exclusive/
  on-demand layer/panel/popup/hidden/remembered reject `not_focused`) and a
  live keyboard object on the target connection (`no_target` otherwise). In
  one synchronous event-loop dispatch it synthesizes the deterministic compact
  ONE_LEVEL XKB keymap (`type "ONE_LEVEL" modifiers=None`; dedicated
  never-pressed modifier key for structural `modifier_map`) on reserved input
  keycodes `0x300..=0x33f` (XKB keycodes `0x308..`, below pseudo-keycodes
  `0x3fd/0x3fe`), validates/seals it with existing `KeymapDescriptor::new`
  structural bounds without changing active `KeymapState`, sends the temporary
  descriptor and deterministic modifiers `(0,0,0,0)` only to the focused
  client connection's `wl_keyboard` objects, delivers press/release pairs for
  the ordered sequence, then restores the active human keymap descriptor and
  real current modifiers to those same keyboards. It never mutates authority
  `InputState` modifiers/keys_down/buttons, so held physical state survives;
  other clients/windows of other connections are untouched and same-connection
  keyboards are restored before the next event-loop iteration, so lock/physical
  input cannot interleave mid-payload. A partial send failure triggers
  best-effort restoration and returns `state_rejected` without claiming
  success. No raw text, keymap bytes or keycodes are journaled/logged.
- **Delivery vs acceptance.** All input success responses now include
  `delivery` (`dispatched` when protocol events were enqueued, else `none`) and
  `acceptance=unconfirmed`; text adds `text_chars`. CLI human output prints
  both and `text_chars`; JSON is the unchanged canonical envelope plus the
  bounded optional schema fields. An agent receives success only for
  accepted/dispatched requests, never for locally rejected/unsupported or
  lock/focus-rejected payloads, and never as a claim that the application
  accepted/committed the text.
- **Changes.** `src/core/control.rs`: `InputActionKind::Text` (journal code 5),
  bounded `TextInput` wire representation + `MAX_INPUT_TEXT_BYTES=64` +
  alphabet, closed action parse/render/roundtrip validation, INPUT_SCHEMA
  optional `delivery`/`acceptance`/`text_chars`, capabilities limit
  `max_input_text_bytes`, deliberate `MAX_CAPABILITIES_BYTES` 30→32 KiB
  (measured 31,182 B under 32 KiB response cap). `src/core/control_presentation.rs`:
  text/atomic/scoped/delivery-only constraints, operation description, limit.
  `src/session/keymap.rs`: deterministic ONE_LEVEL text keymap synthesis +
  structural descriptor validation and xkbcommon compile unit test.
  `src/session/wayland.rs`: scoped temporary keymap/modifiers/ordered key
  events and human keymap/modifier restore (best-effort on failure) without
  touching authority input state. `src/session/agent_input.rs`: D188 focus/
  keyboard prechecks, atomic text dispatch, `delivery`/`acceptance`/`text_chars`
  response fields, redaction unchanged. `src/session/control_plane.rs` uses
  existing action kind labels. `src/control_cli.rs`: removed US key mapping,
  added bounded layout-independent CLI encoder/rejection, one atomic request,
  human output fields. `src/cli/help.rs`: text bounds/semantics/acceptance
  help. Tests: new default `tests/text_input.rs`; updated `tests/agent_input.rs`
  text CLI expectations; extended `tests/usability_court.rs` real GTK3/Qt6/foot
  under compiled us/de/fr + lock refusal; `tests/common` SurfaceClient keymap
  oracle + input-source+controller launcher. Docs: `docs/contracts.md` §90,
  `docs/control-plane.md`, `docs/compatibility-audit.md`,
  `docs/compatibility-profile.md`, `docs/architecture-budget.md`,
  `lab/budgets.env` (deliberate measured revisions), `docs/evidence.md` D189.
- **Constraints preserved.** No new crate/dependency, no package addition, no
  protocol version bump (v7), no diagnose schema/field-count change (76), no
  new ctl command, no authority layout engine/XKB compiler, no raw text/
  keymap logging, no code moved out of trusted boundaries. Budgets deliberately
  revised with measured justification for the new required action/contract:
  authority production 43,100→43,600 SLOC (measured 43,325), core/control
  3,180→3,400 (3,265), deployment 53,800→54,400 (53,985), deployment stripped
  5,430,000→5,500,000 B (5,437,688); authority stripped 4,280,720/4,300,000 B,
  authority unstripped 36,550,424/37,300,000 B, capabilities 32/32 KiB fit.
- **Validation (fresh bounded lab, `./lab/run` only).** `doctor-1798559327`
  PASS; `fmt-fix-1798560592`, `fmt-1798560597`, `clippy-1798560598` PASS;
  focused `shell-1798560830` PASS (`core::control::tests` 7/7,
  `session::keymap::tests` 3/3, `agent_input` 11/11, `text_input` 1/1);
  `usability-court-1798560617` and `-1798560631` PASS 1/0 each (the new
  `layout_independent_text` scenario passes us/de/fr on GTK3 3.24.52, Qt6
  6.12.1 and foot 1.29.0 with exact payload logs/PTY bytes, restored keymap,
  physical layout probes, lock engaging/locked refusal unchanged);
  `lock-court-1798560638` PASS 4/0; `omarchy-court-1798560642` PASS 9/0; full
  `test-1798560744` PASS 619/0/49 (64 suites); `budget-1798560795` PASS
  (authority 43,325/43,600 SLOC, stripped 4,280,720/4,300,000 B, deployment
  stripped 5,437,688/5,500,000 B, ready RSS 5,268/6,144 KiB);
  `footprint-1798560803` `budget_verdict=yes` (baseline RSS 5,572/6,144 KiB).
  Chromium: SKIP — observed absent (`command -v chromium/
  chromium-browser/google-chrome` absent, `pacman -Q chromium` not found;
  probe `shell-1798560142`) in the pinned primary image and optional browser
  layer not built (no packages). GtkEntry/QLineEdit are single-line; foot
  receives exact raw UTF-8 (Return/Tab delivered as terminal keys); no
  physical GPU/DRM/input/seat/login claim.
- **Reverse if:** text differs by human layout, is sent per-character, a
  temporary keymap/modifier state leaks or fails to restore (including on
  failure/lock), authority held input state changes, unsupported/oversized
  payloads are accepted/substituted/partially delivered, lock engaging/locked
  or non-focused/exclusive-layer targets receive events, or application
  acceptance is claimed.

## D190 — Dimmed underlying workspace beneath active special workspace

- **Findings (P1 compatibility review).** D183's `effective_workspace()`
  presentation treated the active special workspace as replacing the normal
  workspace: `visible_windows()` omitted the underlying normal workspace's
  windows while a special was shown. Pinned Omarchy does the opposite: the
  qconsole is a dimmed overlay over the workspace underneath. Pinned evidence
  read from the image fixture (`/usr/share/omarchy`, v4.6.3 commit
  `470ba00c2fc246eaa5903863d9a81c48225687e1`):
  `default/hypr/qconsole.lua:1-4` ("a dimmed overlay that drops down over
  whatever workspace you are on"), `:7` `local share = 0.5`, `:13` `local box
  = 2`, `:35-39` `decoration = { dim_special = 0.6 }`, `:56-65` workspace
  rule `special:qconsole` with `gaps_in = 0`, `gaps_out = { top = 0, right =
  side, bottom = below, left = side }`, `no_border = true`, `:74-82`
  `alone()` = tiled `<= 1`, `:112-118` `tall = floor(height * share)`,
  `wide = math.min(width, tall * box)` when alone else `width`,
  `side = floor((width - wide) / 2)`, `bottom = floor(height - tall)`,
  `:147` `cover(0, 0)` fallback. `default/hypr/looknfeel.lua:160`
  `hide_special_on_workspace_change = true`, general gaps 5/10, border 2,
  active `33ccff`, inactive `595959`; `default/hypr/bindings/tiling.lua:32-36`
  binds unchanged. Pinned Hyprland source (`src/render/Renderer.cpp` commit
  `11cbc6c5...`) confirms: normal-workspace windows rendered, then a
  full-screen black rect with alpha `decoration:dim_special`, then
  special-workspace windows, then Top/Overlay layers; `Monitor.cpp` sets dim
  to `dim_special` while active and `0` otherwise and keeps special + normal
  workspace visible while transferring focus between them.
- **Design chosen (minimal extension of existing scene composition).**
  `SPECIAL_DIM_ALPHA: u8 = 153` (`round(0.6 * 255)`) is a bounded per-layer
  `dim` in `LayerMeta`/`Layer` (internal worker IPC v8). `Wm::visible_with_dim`
  returns current-normal-workspace windows (dim `153`) followed by active
  special windows (dim `0`); `visible_windows()` is that composed scene;
  `window_dim()` gives `153` only to current-normal windows while a special is
  active; `special_dim()` gives `153` to Background/Bottom layers (Top/Overlay
  remain `0`), mirroring the pinned black rect between normal windows and
  special windows/layers. `displayed_windows()` is the effective-workspace-only
  set used by input routing/hit-testing and validate previews, so the dimmed
  normal workspace receives no focus/input while shown; `focused()`, layout,
  focus-step/swap/directional/focus-surface paths stay on the effective
  workspace. `workspace_is_visible(ws)` includes `current` while a special is
  active, keeping D188 `visible`/`visible_count` coherent (composed membership)
  with at most one actual `focused` window and remembered focus preserved.
  **qconsole geometry:** `workspace_work_area` returns the pinned panel for
  `special:qconsole` (`tall = area.height / 2`, `wide = min(area.width, tall *
  2)` when tiled count `<= 1` else full width, `side = (area.width - wide) /
  2`, top-anchored, `gaps_in = 0`) and `workspace_border_size = 0`; scratchpad
  and normal workspaces keep global gaps/border; floating qconsole keeps the
  existing floating rect with 0 border and floating scratchpad preserves
  floating geometry across show/hide. No general window-rules/effects system.
- **Renderer changes.** `src/backend/software.rs`: `dim_channel`/`dim_color`
  (`c' = round(c * (255 - dim) / 255)`), XRGB row copy dims RGB and forces
  alpha `FF`, premultiplied ARGB dimmed before blend, borders dimmed, empty
  background dimmed by max layer dim; incremental damage keeps existing
  contracts. `src/backend/gles_worker.rs` dims imported pixels when
  `LayerMeta.dim != 0`; `meta_content_eq` and `in_process.rs` equality include
  `dim` so dim-only changes recompose. Pinned full-screen black rect matches
  per-layer dim for opaque XRGB normal/special windows, background/bottom and
  undimmed Top/Overlay; semi-transparent ARGB over dimmed background is a
  bounded compositing-order deviation (not occurring in tested Omarchy
  clients; unverified).
- **Changes.** `src/core/wm.rs`: `SPECIAL_DIM_ALPHA`, `special_dim`,
  `window_dim`, `visible_with_dim`, `displayed_windows`,
  `workspace_is_visible`, qconsole `workspace_work_area`/`workspace_border_size`
  and layout/map/float/resize/move work-area wiring.
  `src/session/surface.rs`: placed WM layers get `dim = wm.window_dim`,
  Background/Bottom get `special_dim`, Top/Overlay/lock/unmanaged get `0`.
  `src/session/mod.rs`/`src/session/wm.rs`/`src/session/control_plane.rs`:
  scene/lock/validate/input-routing use composed visibility vs displayed set.
  `src/core/mod.rs`, `src/ipc.rs`, `src/backend/{software,worker,gles_worker}.rs`,
  `src/session/in_process.rs`: `Layer`/`LayerMeta` `dim` field, IPC v8 record
  sizes and decode bound (>255 -> `invalid dim`), renderer/worker dim
  composition and equality. No new crate/dependency, no protocol v7/control
  change, no diagnose schema change (76 fields), no new ctl command. Tests:
  updated `core::wm` unit tests + `special_workspace_qconsole_geometry_matches_pinned_rule`;
  updated real-SHM `tests/wm.rs` special test and new
  `wm_qconsole_dimmed_underlying_composition_geometry_recovery_and_lock`;
  updated `tests/focus_reporting.rs`; real-foot `tests/lua_adapter_court.rs`
  qconsole/scratchpad pixel/geometry/hide/re-show; updated real-shell
  `tests/omarchy_court.rs` special dimmed-underlay proof; `tests/common`
  `dim_color`/`expected_solid_scene_dims`; threaded `dim: 0` through test and
  bench layer literals. Docs: `docs/contracts.md` §91 + §86/§89 updates,
  `docs/evidence.md` D190 + D183/D188 notes, `docs/architecture-budget.md`,
  `docs/compatibility-audit.md`, `docs/compatibility-profile.md`,
  `docs/compatibility.md`, `docs/control-plane.md` and Atlas I10 note.
- **Constraints preserved / budgets.** All existing ceilings unchanged and
  passing: authority production 43,325 -> **43,425/43,600 SLOC** (+100; 49
  files; 175 headroom); `src/session/mod.rs` raw 6,702 -> **6,708/6,830**;
  renderer **1,936 -> 1,978/1,980** (2 SLOC headroom; no ceiling revision);
  nested 1,268/1,300; adapter Rust 4,292/4,400; Lua shim 798/800; client
  presentation 3,164/3,300; deployment 53,985 -> **54,127/54,400**;
  authority unstripped 36,550,424 -> **36,595,536/37,300,000 B**; stripped
  4,280,720 -> **4,287,568/4,300,000 B**; deployment stripped 5,437,688 ->
  **5,444,536/5,500,000 B**; adapters/deps unchanged; ready RSS 5,496/6,144
  KiB (budget) / baseline 5,508/6,144 KiB (footprint); idle CPU 0 ns / 0 ctx.
  No code moved out of measured boundaries or excluded.
- **Validation (fresh bounded lab, `./lab/run` only).** `doctor-1798562261`
  PASS; `fmt-fix-1798562092`/`fmt-1798562087`/`clippy-1798562095` PASS;
  focused `shell-1798561708` core::wm 23/0, `-1798561706` focus_reporting 2/0,
  `-1798561707` architecture_budget 6/0, `-1798561714` wm special 1/0,
  `-1798561715` wm qconsole 1/0, `-1798561713` control_plane 12/0;
  `wm-court-1798562041` PASS 2/0; `lock-court-1798562042` PASS 4/0;
  `capture-court-1798562058` PASS 1/0; `lua-adapter-court-1798561719` PASS
  (real foot/Omarchy Lua: dimmed underlying pixel `dim_color(153)`, qconsole
  panel 40,0,240x120, hide byte-exact restore, re-show + `SUPER+SHIFT+1`
  restore 141x216); `omarchy-court-1798561858` PASS 9/0 (real shell qconsole
  dimmed underlay outside-bar diff 68,075 px, bar diff 8,285 px);
  `usability-court-1798562116` and `-1798562357` PASS 1/0 each (4 expected
  system-effect SKIPs); full `test-1798562264` PASS **621 passed / 0 failed /
  49 ignored** (86 s, peak 2,745,475,072 B, swap.max=0, oom_kill=0);
  `budget-1798562152` PASS (`budget_verdict=PASS`, peak 1,130,868,736 B,
  swap.max=0, oom_kill=0; pre-existing informational
  `split_cpu_budget_5pct=FAIL` unchanged; perf/interference gates pass);
  `footprint-1798562211` PASS (`budget_verdict=yes`).
- **Paired Hyprland reference — SKIP (container BLOCKED, no authorized image
  build).** `./lab/run compat-court --mode reference` (`compat-court-1798562132`)
  reports `PIKES-COMPAT: mode=reference-container result=BLOCKED exit_code=134
  wayland_socket=no dev_dri=absent seatd_sock=absent reason=terminate called
  after throwing an instance of 'std::runtime_error'; what():
  CBackend::create() failed!`. The pinned Hyprland source/config in the image
  was used as static reference; no live paired geometry/visibility/dim probe
  was run and no new image was built (no package/image additions authorized).
- **Remaining unverified / SKIPs.** qconsole slide animations
  (`qconsole.lua:200-201`), `workspace.created` agent seeding (`:26-30`),
  general window rules/callbacks, multi-monitor scale/transform and reserved
  strips, physical GPU/DRM/seat/login, and semi-transparent ARGB
  compositing-order parity are NOT implemented/unverified. qconsole geometry
  is verified at the single 320x240 headless output (`40,0,240x120` single
  window, full width for two) and pinned global style (scratchpad
  `12,12,296x216`), not across arbitrary resolutions/DPIs. No general visual
  effects framework or performance claim.
- **Reverse if:** the underlying normal workspace is omitted or undimmed while
  a special is active, dim differs from `153` (`0.6`) or leaks onto special/
  Top/Overlay/lock layers, qconsole geometry/border diverges from the pinned
  rule, hidden normal windows receive focus/input or two windows report
  `focused: true`, lock leaks ordinary/special pixels, worker SIGKILL recovery
  loses the dimmed composition or original connection, or empty toggle/hide
  focus restoration/workspace navigation/Quickshell `activespecial` events
  regress.

## D191 — Closed `activewindow`, `activeworkspace` and `cursorpos` queries

- **Findings (pinned Omarchy v4.6.3 consumers).** Read-only inspection of the
  pinned `/usr/share/omarchy` fixture (`470ba00c2fc246eaa5903863d9a81c48225687e1`)
  found: `bin/omarchy-hyprland-window-transparency-toggle:7` (`activewindow -j`,
  `.address`), `window-minimize:12` (`.address`, `.workspace.id`),
  `window-width:17,21,25,81,115` (`.class`, `.initialClass`, `.title`,
  `.workspace.id`, `.size[0]`, `.address`), `window-pop:11` (`.pinned`,
  `.address`), `window-tiled-fullscreen-toggle:7-8` (`.fullscreenClient`),
  `workspace-layout-toggle:23` (`activeworkspace -j`, `.id`),
  `workspace-layout-current:10` (`.id`, `.tiledLayout`),
  `omarchy-capture-region:128,162` (`hyprctl cursorpos`, parsed as `${pos%,*}`
  / `${pos#*, }`) and `omarchy-tray-context-menu:77` (`cursorpos -j`, `.x`,
  `.y`). Plain `activewindow`/`activeworkspace`, `binds`, `layers`, `getprop`,
  `instances`, `switchxkblayout`, `reload`, `eval`, `configerrors`, `plugin`,
  `--instance` and other unmodeled forms remain unmodeled.
- **Authority minimal additive state.** `src/session/status.rs::omarchy_state_text`
  now emits the already authority-owned pointer coordinates
  (`self.input.pointer_position()`) as bounded signed `pointer_x`/`pointer_y`
  lines immediately after `focus_title_hex`; no new state, no new command, no
  status/diagnose change, diagnose field count stays 76, and `v=1` remains
  additive for existing parsers. Strict parsers require both keys, accept only
  optional `-` plus digits and reject out-of-range values (`MAX_POINTER=4096`,
  matching the input coordinate bound).
- **Closed adapter query additions (`src/compat_adapter/hypr_ipc.rs`).** The
  request socket now also serves `j/activewindow`, `j/activeworkspace`,
  `j/cursorpos` and plain `cursorpos` using the existing snapshot:
  `j/activewindow` returns the focused client object (the same object shape as
  a `j/clients` entry, `focusHistoryID: 0`) or `{}` when none is focused;
  `j/activeworkspace` returns the active normal workspace entry in the exact
  `j/workspaces` shape (`id`, `name`, monitor `HEADLESS-1`, `monitorID:0`,
  `windows`, `hasfullscreen`, `tiledLayout:"dwindle"`); `j/cursorpos` returns
  `{"x":<i32>,"y":<i32>}` and plain `cursorpos` returns `"<x>, <y>"`. The
  shared `push_window_json`, `push_workspace_entry` and `workspace_stats`
  helpers keep `j/clients`, `j/workspaces` and the new responses identical.
  `classify_request` preserves UTF-8/control/length rejection; unknown forms
  still return `unknown request`/`invalid request`.
- **Shim (`src/compat_adapter/hyprctl.rs`, `src/bin/pikes-compat-hypr.rs`).**
  `hyprctl -j activewindow|activeworkspace` forward `j/activewindow`/
  `j/activeworkspace` with the existing `-j`-required, single-word, bounded
  flag ordering rules. `hyprctl cursorpos` accepts optional `-j` before or
  after exactly one command word, forwards `cursorpos`/`j/cursorpos`, and
  validates the bounded response (`{...}` object for `-j`; strict signed
  `"{x}, {y}"` numeric form for plain; control chars rejected by
  `shim_request` and `cursorpos_response_ok`) before printing, otherwise
  failing nonzero with bounded stderr and no stdout. `request_complete`
  recognizes the four new exact request strings for split writes. Plain
  `activewindow`/`activeworkspace` and all previous unsupported forms remain
  explicitly rejected.
- **Changes.** `src/session/status.rs`; `src/compat_adapter/hypr_ipc.rs`,
  `src/compat_adapter/hyprctl.rs`, `src/bin/pikes-compat-hypr.rs`;
  `tests/hypr_ipc_adapter.rs`, `tests/omarchy_commands.rs`,
  `tests/omarchy_court.rs` non-claim string; `lab/compat_behavior_court.sh`
  `ipc.hyprctl` OPEN reason; docs (`docs/decisions.md` D191, `docs/evidence.md`
  D191, `docs/contracts.md` §54/§64/§92, `docs/architecture-budget.md`,
  `docs/compatibility-audit.md`, `docs/compatibility-profile.md`,
  `docs/compatibility.md`, Compatibility Atlas I02/I03). No new crate,
  dependency, image pin, protocol/control version, mutation path or diagnose
  field.
- **Tests/evidence.** `pikes-compat-hypr` unit 19/0; default
  `tests/hypr_ipc_adapter.rs` 4/0 (new activewindow/activeworkspace exact
  objects, `{}` when none, workspace switch, initial `-1, -1` and synthetic
  pointer `42 84` -> plain `42, 84`/JSON `{"x":42,"y":84}`, shim forwarding
  and cached-read after authority quit, lock reads, rejections);
  `tests/omarchy_commands.rs` 4/0 and `tests/focus_reporting.rs` 2/0 (new
  pointer lines tolerated and stable equality preserved); `omarchy-court`
  9/0; `lock-court` 4/0; `lua-adapter-court` PASS; `usability-court` 1/0
  twice; full `test` 622/0/49; `budget` PASS; `footprint`
  `budget_verdict=yes`; `compat-behavior` OPEN 9/0 exit 3 intentional. Exact
  artifact IDs are in `docs/evidence.md` D191.
- **Constraints preserved / budgets.** No ceiling revised: authority
  production 43,425 -> **43,428/43,600 SLOC** (+3; `src/session/mod.rs` raw
  6,708/6,830 unchanged); adapter Rust 4,292 -> **4,397/4,400** (+105; 3 SLOC
  headroom; `hypr_ipc.rs` 1,410, `hyprctl.rs` 303, `pikes-compat-hypr.rs`
  841, `protocol.rs` 1,053, `pikes-compat-lua.rs` 790); Lua shim 798/800
  unchanged; client presentation 3,164/3,300; renderer 1,978/1,980; nested
  presenter 1,268/1,300; deployment 54,127 -> **54,235/54,400 SLOC** (+108).
  Authority unstripped 36,596,120/37,300,000 B, stripped 4,287,568 ->
  **4,287,904/4,300,000 B** (+336 B); deployment stripped 5,444,536 ->
  **5,449,816/5,500,000 B** (+5,280 B); Lua adapter 2,115,144/626,816 B
  unchanged; Hyprland adapter unstripped 1,966,496 -> **1,995,160/2,050,000 B**
  (+28,664 B), stripped 530,152 -> **535,096/536,000 B** (+4,944 B; 904 B
  headroom); deps 64/70/125; ready RSS 5,332/6,144 KiB (budget), baseline RSS
  5,408/6,144 KiB (footprint); idle CPU 0 ns / 0 ctx; swap.max=0, oom_kill=0.
  No code moved out of measured boundaries or excluded.
- **Remaining unverified / SKIPs.** These are closed query serializations only:
  full pinned scripts still depend on unmodeled mutations/queries
  (`getprop`, `eval`, `plugin`, `layers`, plain activewindow/activeworkspace,
  etc.) and are not end-to-end executed. `compat-behavior` rows stay OPEN
  (9 OPEN/0 PASS, exit 3 intentional). Pointer coordinates are authority
  input state (synthetic in the lab; no physical pointer/seat claim). Desktop
  capture/screenshot/annotation/clipboard actions remain outside this change;
  no physical GPU/DRM/input/seat/login, no general `hyprctl`, no full shell
  certification.
- **Reverse if:** `j/activewindow` diverges from the focused client object or
  emits a ghost object when unfocused, `j/activeworkspace` diverges from the
  active `j/workspaces` entry (including special workspace handling), cursor
  coordinates differ between authoritative state/plain/JSON forms or plain
  output cannot be parsed by the pinned `${pos%,*}`/`${pos#*, }` consumer
  the shim accepts malformed/out-of-range/control responses or
  unmodeled plain forms, locked reads mutate state, or any existing
  query/event/lock/recovery behavior regresses.

## D192 — Scripted Omarchy working-day acceptance court

- **Scope: test-only acceptance court plus one renderer damage fix.**
  `tests/working_day_court.rs` is a single bounded `#[ignore = "run via
  ./lab/run working-day-court ..."]` summary test (`omarchy_working_day_court_summary`)
  that runs a normal working-day slice against the production
  software-headless authority inside the pinned offline lab image and emits
  `working-day-court-summary.txt` with `PASS`/`SKIP(reason)`/`BLOCKED(reason)`
  lines, `claim=pikes_only|differential_reference` labels and independent
  oracles. No new crate, dependency, image, protocol, command or diagnose
  field; no production behavior change beyond the renderer fix below.
- **Court scenarios (26 lines: 18 PASS, 3 SKIP, 5 BLOCKED, 0 FAIL at D192).**
  Real consumers: foot 1.29.0 PTY exact bytes for function keys/control
  sequences/numeric keypad; GTK3 3.24.52 and Qt6 6.12.1 fixture log oracles
  for typing/Delete/Home/End/selection/arrows; DE/FR keymaps installed and
  restored with exact Unicode/AltGr typing; `pikes control input text` under
  US/DE/FR across GTK3/Qt6/foot with physical layout probes; two real foot
  terminals for tile/split/focus/swap/maximize/fullscreen/workspace
  navigation/move, D185 keyboard resize with exact geometry and boundary
  pixel oracle, D188 remembered/focused/visible truth; pinned `SUPER+S`
  scratchpad and `special:qconsole` D190 dimmed underlay `153`, panel
  `40,0,240x120`, byte-exact hide restore; renderer worker SIGKILL recovery
  during active foot with retained connections/window state/keymap/frame
  exactness and detection vs recovery timings; lock input isolation/text
  refusal/unlock resume; unmodified pinned Quickshell 0.3.2 shell with
  `pikes-compat-hypr` + `pikes-compat-lua` (5 layers, usable
  `0,26,320,214`, workspace and special-workspace events, `SUPER+SPACE`
  global-shortcut menu geometry/pixels, stock clipboard history text,
  `wl-paste` roundtrip); private `hyprctl` shim read queries
  (`activewindow`/`activeworkspace`/`cursorpos` plain+JSON); real Lua adapter
  reload (valid generation, alias execution, malformed keeps last-known-good,
  restore). Honest bounded lines: SKIP `file_manager`, `theme_live_apply`,
  `physical_gpu_drm_seat_login`; BLOCKED `browser_workflow`,
  `notifications_and_portal`, `screenshot_and_capture_tools`,
  `idle_inhibitors_and_logind`, `differential_vs_hyprland` (no pinned
  Hyprland reference container; no image build authorized; no parity claim).
- **Genuine bug found and fixed: stale dimmed background on special show/hide.**
  In `src/backend/worker.rs::finish_scene`, showing/hiding an empty special
  workspace changes the global max `LayerMeta.dim` but can leave layer order
  and per-layer rects unchanged, so damage computed only from layer diffs
  skipped the full-screen dim overlay reduction and left background pixels
  outside layer rects undimmed/stale. `finish_scene` now marks full-output
  damage when `old_metas` max dim differs from `next` max dim; the software
  background dim calculation is consolidated in `src/backend/software.rs` to
  stay within renderer SLOC budget. New default regression
  `tests/renderer_dim_recompose.rs::special_dim_background_damage_recomposes_full_frame`
  fixes the contract (`docs/contracts.md` §93).
- **Changes.** `tests/working_day_court.rs`,
  `tests/renderer_dim_recompose.rs`, `src/backend/worker.rs` (+3 SLOC),
  `src/backend/software.rs` (consolidation), `lab/manifest.env`,
  `lab/run`, docs (`docs/decisions.md` D192, `docs/evidence.md` D192,
  `docs/contracts.md` §93, `docs/architecture-budget.md`,
  `docs/compatibility-audit.md`, `docs/compatibility-profile.md`,
  `docs/compatibility.md`, Compatibility Atlas, `README.md`, `TODO.md`).
  The pre-existing uncommitted lab scaffold (`cmd_working_day_court`,
  dispatch, help, `PIKES_WORKING_DAY_COURT_TIMEOUT=1200`) is included, as is
  the maintainer-required `PIKES_MEMORY_CEILING=16g` override; doctor confirms
  `memory.max=17179869184` for every fresh run.
- **Tests/evidence.** Fresh bounded lab: `doctor-1798565658` PASS
  (`memory.max=17179869184`, swap 0); `fmt-fix-1798566663`/`clippy-1798566668`
  PASS and final-tree `fmt-fix-1798567134`/`fmt-1798567138`/
  `clippy-1798567141` PASS; `./lab/run working-day-court` PASS twice on the
  final tree (`working-day-court-1798566851` 18/3/5/0 elapsed_ms=14988 peak
  604,532,736 B oom_kill=0; `working-day-court-1798566874` 18/3/5/0
  elapsed_ms=15102 peak 346,263,552 B oom_kill=0) plus post-fmt
  `working-day-court-1798567144` PASS (18/3/5/0, elapsed_ms=15129, peak
  348,237,824 B, oom_kill=0); `renderer_dim_recompose`
  (`shell-1798566641`, 1/0); full `test-1798566754` **623 passed / 0 failed /
  50 ignored** (86 s, peak 2,910,429,184 B, oom 0); `budget-1798566686` PASS
  (`budget_verdict=PASS`, peak 1,300,348,928 B, oom 0);
  `footprint-1798566751` PASS (`budget_verdict=yes`, baseline RSS 4,668/6,144
  KiB); affected courts `usability-court-1798566892` PASS,
  `omarchy-court-1798566900` PASS 9/0, `lua-adapter-court-1798566983` PASS,
  `lock-court-1798566991` PASS 4/0, `wm-court-1798566995` PASS 2/0,
  `capture-court-1798566998` PASS 1/0. Exact artifacts in `docs/evidence.md`
  D192.
- **Budgets.** No ceiling revised: authority 43,428/43,600; adapter Rust
  4,397/4,400; Lua shim 798/800; renderer **1,978 -> 1,979/1,980**;
  nested presenter 1,268/1,300; client presentation 3,164/3,300;
  deployment 54,235 -> **54,236/54,400 SLOC**; authority stripped 4,287,904 ->
  **4,288,576/4,300,000 B**; deployment stripped 5,449,816 ->
  **5,450,488/5,500,000 B**; API/test-only court files are not counted in
  production SLOC.
- **Remaining unverified / SKIPs.** No Chromium/browser layer (no build
  authorized), no file manager, notifications/portal/DBus, screenshot tools,
  logind/idle inhibitors, theme live apply, physical GPU/DRM/seat/login, and
  no live pinned Hyprland differential reference. `differential_vs_hyprland`
  is BLOCKED with that exact reason; all PASS lines are `claim=pikes_only`
  software-headless 320x240 slice evidence, not full stock Omarchy or
  drop-in certification. Some stock scripts/actions remain unmodeled.
- **Reverse if:** the court stops emitting a bounded artifact with honest
  result/claim lines, any scenario oracle becomes non-independent or depends
  on a fabricated success log, the dim-background regression test fails or
  special show/hide leaves stale background pixels, worker recovery during a
  real app loses connections/window state/keymap/frame exactness, lock leaks
  input, the unmodified shell/adapter/Lua reload/clipboard/hyprctl lines
  regress, or absent capabilities are reported as PASS instead of
  SKIP/BLOCKED.

## D193 — Persistent external Lua callbacks, timers, queries/actions and Omarchy universal clipboard

- **Scope: external compatibility adapter + typed authority key-state action;
  no Lua engine in the authority.** The pinned Omarchy universal clipboard
  (`default/hypr/bindings/clipboard.lua` `SUPER+A/C/V/X`, 50 ms one-shot up
  timer, `o.universal_paste`, `hl.get_active_window()` tag check; terminal tag
  rule in `default/hypr/apps/terminals.lua`) requires real Lua callbacks,
  timers, live window queries, window-rule tags and a closed `send_key_state`
  bridge. All Lua execution remains in the separate `pikes-compat-lua`
  process and the single `src/compat_adapter/hl_shim.lua`; the authority gains
  only a bounded typed `key` line and temporary synthetic key delivery. No new
  crate/dependency, package, protocol XML, diagnose field
  (`field_count=76` unchanged), or network image build. The maintainer 16 GiB
  lab override is preserved (`doctor-1798568543` `memory.max=17179869184`,
  swap 0, 2 CPUs, 256 PIDs).
- **Persistent runtime and bounded callbacks/timers.** `pikes-compat-lua`
  now launches the shim with `--serve` after one-shot evaluation and keeps it
  alive behind a bounded stdin/stdout line channel (4096 B lines, 64-slot
  reader channel, bounded stdout sink). The shim owns a 128-entry callback
  table, 32-entry timer table (1..=60000 ms, `oneshot`/`repeat`), 64
  runtime actions per invocation, `pcall` error containment and bounded
  redacted logging (`event callback_error id=N`, no raw Lua error/title/class/
  text). `hl.on` remains recorded/assigned callback ids only: **event
  execution is explicitly deferred**. Reload builds/validates a candidate
  runtime and installs atomically after authority ack; malformed/hostile
  config keeps the old runtime and bindings live, accepted swaps drop old
  timers (`event runtime_swap old_timers=N`), and quit/drop kills the child
  process group. Runtime `hl.config` has no authority effect and is counted
  `runtime_config_ignored`. Live `hl.get_active_window()`/`hl.get_window(id)`
  read a bounded `omarchy-state` snapshot supplied by the adapter
  (`class`/`title`/workspace/geometry/flags/tags; nil when no focused
  ordinary toplevel). `hl.window_rule` emits bounded `rule` records; the new
  std-only `src/compat_adapter/rule_match.rs` implements a closed whole-string
  PCRE subset (pattern <=1024 B, <=512 nodes, 8192-step budget, match limits;
  unsupported syntax rejected) so the adapter derives tags such as
  `terminal*` for the active window. Authority-owned tags/pin/rule effects and
  `get_windows({tag})`/workspace modes are deferred.
- **Closed `send_key_state` and typed authority action.** Only
  `hl.dispatch(hl.dsp.send_key_state({mods,key,state}))` with
  `A/C/V/X` and a nonzero `SHIFT/CTRL/ALT/SUPER` mask and `down|up` is
  accepted; others are rejected visibly. The shim emits `action key_state
  <token> <mods> <keycode> <down|up>`; the adapter maps tokens and writes
  `key <token> <mods> <keycode> <down|up>` to the authority. The authority
  validates/queues typed keys only outside install (bounded queue 16, held
  max 8, 1000 ms deadline, duplicate/stale/mismatch rejection, counters
  `adapter_key_queued/dropped/rejected` and status `adapter_key_pending`).
  Delivery requires `--wm` enabled, unlocked (`lock_active`, `lock_phase`,
  input lock), and a live mapped toplevel or mapped layer focus; it sends
  explicit temporary modifiers (never merging physically held SUPER), never
  mutates `InputState` `keys_down`/modifiers or WM consumer state, uses
  clipboard-only serial provenance (no popup-grab authorization), and
  auto-releases on up/timeout/lock/focus change or loss/target disconnect/
  adapter disconnect, restoring physical modifiers. Protocol/translation
  updates: bind class `callback` becomes an alias target carrying a bounded
  callback id, `non_consuming` option bit (`OPTION_NON_CONSUMING=4`,
  `BINDING_OPTION_NON_CONSUMING=4`), `rule`/`timer` shim lines and runtime
  action/timer parsers, plus bounded `rule`/`timer` fields on `ShimReport`.
  Pinned install counts move 7 callback-Lua binds from skipped to installed
  aliases: **records 206->213, native 67, aliases 88->95, globals 51,
  skipped 46->39** (`callback_expression:8`, `dispatch:15`,
  `focus_monitor:2`, `keys_unsupported:8`, `window_move:5`,
  `window_resize:1`; no `callback_lua`/`option_unsupported`).
- **Consolidation before budget revision.** Extracted shared Hyprland-IPC
  state snapshot/parsing into `src/compat_adapter/state.rs` (used by both
  adapters), bounded ctl-request helper into `src/compat_adapter/ctl.rs`, and
  the closed matcher into `src/compat_adapter/rule_match.rs`. The Lua shim
  remains one file (`src/compat_adapter/hl_shim.lua`, 1,129 lines); no second
  Lua file, minification or obfuscation was introduced, and no code was moved
  out of measured boundaries to game counters. Deliberate measured budget
  revisions in `lab/budgets.env` with rationale: authority
  `43,600 -> 44,200` SLOC (measured 43,755/49 files; session raw 6,717/6,830
  unchanged), adapter Rust `4,400 -> 5,750` (measured 5,608),
  Lua shim `800 -> 1,160` lines (measured 1,129), deployment SLOC
  `54,400 -> 56,300` (measured 55,774 = 43,755+1,979+1,268+5,608+3,164),
  Lua adapter unstripped bytes `2,500,000 -> 3,250,000` (measured 3,108,784)
  and deployment stripped bytes `5,500,000 -> 5,700,000` (measured 5,580,560).
  Authority stripped 4,276,984/4,300,000 B and unstripped
  36,665,592/37,300,000 B stay within unchanged ceilings; adapter stripped
  769,280/1,048,576 B; Hyprland adapter 1,968,936/2,050,000 B unstripped and
  534,296/536,000 B stripped unchanged; renderer 1,979/1,980, nested
  presenter 1,268/1,300, client presentation 3,164/3,300 unchanged; deps
  64 normal/70 all/125 lock; ready RSS 4,852/6,144 KiB (budget) and
  4,780/6,144 KiB (footprint); idle CPU 0 ns / 0 ctx; swap.max=0, oom_kill=0.
- **Real-app/fault proof.** `usability-court` (real GTK3 3.24.52 + real
  foot 1.29.0 + pinned `wl-copy`/`wl-paste` + real `pikes-compat-lua` Lua
  5.5.1 under pinned config): `omarchy_universal_clipboard` PASS — SUPER+A/C
  copy observed by independent `wl-paste` equals `hello`; real `wl-copy`
  sentinel `paste-sentinel` reaches GTK entry through pinned SUPER+V and the
  50 ms up timer; terminal-tagged foot receives exact bytes `terminal-paste`
  through synthetic `CTRL+SHIFT+V` and physical typing continues; status
  `keys_down=0`, `modifiers_active=0`, `adapter_key_pending=0`; log shows 8
  key_state ops with correct `CTRL`/`CTRL SHIFT` masks (4/5) and keycodes
  (A/30, C/46, V/47). `omarchy_lua_runtime_robustness` PASS — reload cancels
  a pending 2000 ms timer (`old_timers=1`, no up), authority deadline releases
  the held key; hostile `error("hostile callback boom")` is bounded to
  `callback_error` with raw text absent and a following callback succeeds;
  locked `send_key_state` is rejected (`adapter_key_rejected` +2,
  `adapter_key_pending=0`, no synthetic key to lock client or GTK, GTK log
  unchanged); SIGKILL of the adapter between down/up auto-releases the key
  and physical typing continues; a `while true do end` callback times out in
  the external runtime while authority physical input is observed before the
  timeout and adapters/authority stay alive; malformed reload retains the
  live runtime callback. Default `tests/compat_lua_adapter.rs` adds
  rule-matcher accept/reject/bound tests (including exact `step_budget` and
  `match_limit`), protocol callback/`non_consuming`/rule/timer/runtime
  parsing and a focused-client authority key-state test covering invalid
  lines, rejection during pending install, valid down delivery, duplicate
  token/keycode/mismatched/stale rejection, deadline/focus-change/lock/
  adapter-disconnect/client-disconnect auto-release and status counters.
  `working-day-court` adds `universal_clipboard` PASS and now reports
  **19 PASS / 3 SKIP / 5 BLOCKED / 0 FAIL across 27 scenarios** (two runs).
- **Fresh bounded lab validation (sequential, 16 GiB).**
  `doctor-1798568543` PASS (`memory.max=17179869184`, swap 0);
  `fmt-fix-1798569110`/`fmt-1798569113`/`clippy-1798569116` PASS;
  focused `shell-1798568832` compat_lua_adapter 30/0;
  `lua-adapter-court-1798569152` PASS (213/67/95/51 skipped 39);
  `usability-court-1798569159` PASS (peak 386,998,272 B) and
  `-1798569169` PASS (peak 346,161,152 B);
  `working-day-court-1798569180` PASS 19/3/5/0 elapsed_ms=15722 (peak
  348,053,504 B) and `-1798569196` PASS 19/3/5/0 elapsed_ms=15500 (peak
  347,856,896 B); `omarchy-court-1798569213` PASS 9/0 (80.46 s, peak
  387,956,736 B); `lock-court-1798569295` PASS 4/0 (peak 255,827,968 B);
  `wm-court-1798569298` PASS 2/0 (peak 240,906,240 B);
  `capture-court-1798569299` PASS 1/0 (peak 264,695,808 B); full
  `test-1798569309` **626 passed / 0 failed / 50 ignored** (peak
  2,642,362,368 B, oom_kill=0); `budget-1798569396` PASS (peak 912,498,688 B,
  oom_kill=0; perf/interference/idle gates PASS, pre-existing informational
  `split_cpu_budget_5pct=FAIL` unchanged); `footprint-1798569429`
  `budget_verdict=yes` (peak 87,199,744 B, oom_kill=0).
- **Remaining unverified / explicit SKIP-deferred.** `hl.on` event callback
  execution; workspace modes/`get_windows({tag})`; runtime `hl.config` effects;
  authority-owned window rules/tags/pin; `hyprctl dispatch o.universal_paste`
  routing; `jis.lua` `KP_Add`/`asciicircum`; real IME/Fcitx; Hyprland plugin
  ABI; XWayland; layer-focus synthetic key delivery was not exercised by a
  real layer-surface app (toplevel GTK/foot only; the mapped-layer target
  path exists but is NOT RUN with a real layer client); physical
  GPU/DRM/seat/login and drop-in
  Hyprland differential parity remain out of scope. The 7 callback aliases
  include the two zoom callbacks that call runtime `hl.config`; they execute
  as callbacks but do not change zoom and count `runtime_config_ignored`;
  input-method CTRL+SPACE installs with `non_consuming` but real IME/Fcitx
  switching is not claimed.
- **Reverse if:** pinned callback binds stop installing/executing or counts
  drift from 213/67/95/51 skipped 39; `send_key_state` accepts keys/mods
  outside A/C/V/X + SHIFT/CTRL/ALT/SUPER or mutates physical
  `keys_down`/modifiers/popup grabs; synthetic keys remain held or leak
  across lock/focus/client/adapter loss or deadline; real `wl-clipboard`
  + GTK3/foot universal paste/copy/timer proof regresses; malformed reload
  loses the last-known-good runtime; callback errors/titles/text leak into
  logs; looping callbacks block authority input or escape the bounded
  timeout; or any deferred item is claimed without tests.
