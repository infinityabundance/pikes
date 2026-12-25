![Pikes](docs/pikes.png)

# Pikes

Pikes is an independent, recoverable native-Rust display system for Omarchy
Quattro. The target architecture keeps a persistent **session authority**
(owning accepted Wayland connections, protocol objects, committed scene state
and worker epochs) while a separately killable **presentation worker** composes
and presents frames. Clients keep their Wayland connection and do not
reconnect when the worker fails and is replaced.

**Current milestone: M0 vertical slice only.** No GPU/DRM, seat/input,
session-lock, Xwayland, Omarchy shell integration or diagnostic/model process is
implemented. The Omarchy integration matrix in `docs/compatibility.md` is
almost entirely `NOT IMPLEMENTED`; gate G4 is open. This is not a daily-driver
compositor yet.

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
- Snapshot transport selection: `--snapshot-transport copy|mapped|arena`
  (default `copy`; worker `--arena-fd` for arena). The arena transport creates
  one authority memfd sized from the snapshot budget (capped at 64 MiB), maps
  it read-only once in the worker, passes `(offset, len)` with zero per-frame
  descriptors, and retires a published slot only after every reader epoch has
  acknowledged a superseding operation that no longer references it or its
  worker process has been reaped (authority worker-scene shadow + explicit
  quarantine).
- Hostile SHM inputs (oversized geometry, 64 MiB over-budget buffer without
  copying, truncated pool SIGBUS, malformed stride, unsupported format) are
  contained to the offending connection/commit; a good client continues.
- Bounded Docker lab (`lab/`) with a pinned sparse Omarchy v4.6.3 fixture on a
  pinned Arch snapshot, no Python, network disabled for execution, cgroup v2
  limits verified by `doctor`, plus a tiny-budget OOM classification court and
  a split-vs-monolithic benchmark.

## What is not implemented or proven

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
  with memory snapshots), the latest release run (software SHM headless only,
  not GPU/DRM evidence) measured: direct 34.79 µs CPU/frame; monolithic
  57.18 µs/frame (client 15.29 + server 41.89, p50 54.7); **split copy
  78.38 µs/frame** (client 18.03 + authority+worker 60.35, p50 69.3,
  **+37.1%**); **split mapped 96.05 µs/frame** (p50 88.3, **+68.0%**, negative
  at this 76.8 KiB fixture); **split arena 65.31 µs/frame** (client 18.35 +
  authority+worker 46.96, p50 58.2, **+14.2%**, `minflt=0`,
  `ipc_fds=0`, `arena_allocations=5200`, `arena_retiring_slots=0`). Earlier
  runs printed arena 64.66–65.81 (+9.8% to +14.2%) vs copy 78.84–78.96
  (+34.1% to +36.9%) and mapped 93.20–94.84 (+58.3% to +64.6%). Arena
  therefore reduced split-only overhead from **~35–37% to ~10–14%** on this
  workload, but it **still misses the 5% provisional budget and the -20%
  target**; mapped remains negative and copy stays the default. The remaining
  arena gap is IPC round trip, worker process scheduling, composition and
  output writes; all paths still copy 76,800 snapshot bytes per frame. The 5%
  budget is recorded as **FAIL**; accelerated-path measurement is future work.
  See `docs/evidence.md` and D12/D16/D17/D19/D20 in `docs/decisions.md`.

## Lab usage

Everything builds/tests inside the bounded Docker lab; do not run Cargo on the
host. There is no Python anywhere.

```sh
./lab/run doctor     # verify Docker, cgroup limits, host reserve, pins, isolation
./lab/run build      # cargo build --locked --offline (bounded, network disabled)
./lab/run test       # unit + integration + hostile + faults tests
./lab/run faults     # seeded 100+ recovery court (copy and arena transports)
./lab/run bench      # release five-path benchmark (incl. split arena)
./lab/run oom-court  # disposable 64 MiB cgroup OOM classification court
./lab/run reserve-selftest  # budget/headroom formula with mocked small hosts
./lab/run fmt        # cargo fmt --check
./lab/run fmt-fix    # cargo fmt --all in the bounded container (repo writable)
./lab/run clippy     # cargo clippy --all-targets -- -D warnings
./lab/run omarchy    # SKIP: no pinned shell fixture court at M0
./lab/run shell -- sh -c '...'   # read-only command inside the bounded container
./lab/run clean [--image] [--target] [--cargo]
```

Session/worker options include `--snapshot-transport copy|mapped|arena`
(default `copy`) and worker `--arena-fd`; `./lab/run bench` runs all five paths
including `wayland_split_arena`, and `./lab/run faults` runs the seeded court on
copy and arena. `./lab/run image` and `./lab/run fetch` are the explicit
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
  backend/software.rs    # deterministic software composition
  backend/worker.rs      # replaceable worker + controlled lab fault points
  session/mod.rs         # authority event loop, supervision, snapshots
  session/wayland.rs     # Smithay handlers + minimal xdg-shell v1 subset
  ctl.rs                 # private control socket client
tests/
  common/mod.rs          # real wayland-client fixture + session helpers
  integration.rs         # recovery, boundary kills, stale/duplicate completions
  hostile.rs             # malformed SHM, truncation, lifecycle during recovery
  faults.rs              # seeded 100+ recovery court + FD/RSS trends
  bench.rs               # monolithic vs split benchmark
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
