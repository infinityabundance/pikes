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
  snapshot lifetimes, worker epochs, bounded restart/backoff to `Degraded`.
- Persistent session authority (`pikes session`) with real Wayland/SHM clients
  on a fixed headless `HEADLESS-1` output (320×240): `wl_compositor`,
  `wl_surface`, `wl_shm` (ARGB8888/XRGB8888), `wl_output`, and a minimal direct
  `xdg-shell` v1 toplevel subset (popups explicitly rejected).
- Replaceable software worker (`pikes worker`) over bounded `SOCK_SEQPACKET` +
  `SCM_RIGHTS` IPC. Client SHM is validated, copied into a sealed memfd
  authority snapshot at commit, the client buffer is released immediately, and
  restores read only the authority snapshot — never released/overwritten client
  memory.
- Recovery evidence: one real client connection survives kills at running,
  recv, after-import, before-completion, after-completion and startup
  boundaries; restored output is verified by exact pixels + header epoch/PID;
  duplicate/stale/superseded completions are rejected; second clients keep
  progressing; 101 seeded recoveries run in the fault court with constant FD
  count and bounded RSS.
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
  with memory snapshots), the split authority+worker pipeline (default copy
  transport) measured **79.7–80.2 µs CPU/frame vs 57.0–59.1 µs monolithic**
  across three release runs (**+34.8% to +40.4%**; p50 latency 70.1–72.5 vs
  56.2–57.7 µs). Reusable composition buffers and worker import-buffer reuse
  lowered both absolute costs (split was 84.2–85.7 µs, monolithic 63.0–63.1 µs
  before). The mapped-memfd/read-only-mapping transport is slower at this
  76.8 KiB fixture (95.9–101.5 µs, +62% to +76%) and remains selectable for
  ablation only. The remaining gap is memfd create/write/seal, descriptor
  pass, worker process and IPC round trip. The provisional 5% split CPU budget
  is recorded as **FAIL**; accelerated-path measurement is future work. See
  `docs/evidence.md` and D12/D16 in `docs/decisions.md`.

## Lab usage

Everything builds/tests inside the bounded Docker lab; do not run Cargo on the
host. There is no Python anywhere.

```sh
./lab/run doctor     # verify Docker, cgroup limits, host reserve, pins, isolation
./lab/run build      # cargo build --locked --offline (bounded, network disabled)
./lab/run test       # unit + integration + hostile + faults tests
./lab/run faults     # seeded 100+ recovery court (same as faults test target)
./lab/run bench      # release monolithic vs split-worker benchmark
./lab/run oom-court  # disposable 64 MiB cgroup OOM classification court
./lab/run reserve-selftest  # budget/headroom formula with mocked small hosts
./lab/run fmt        # cargo fmt --check
./lab/run fmt-fix    # cargo fmt --all in the bounded container (repo writable)
./lab/run clippy     # cargo clippy --all-targets -- -D warnings
./lab/run omarchy    # SKIP: no pinned shell fixture court at M0
./lab/run shell -- sh -c '...'   # read-only command inside the bounded container
./lab/run clean [--image] [--target] [--cargo]
```

`./lab/run image` and `./lab/run fetch` are the explicit limited-network phases;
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
  ipc.rs                 # bounded SEQPACKET + SCM_RIGHTS framing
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
