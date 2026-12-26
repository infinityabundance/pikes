# Pikes architectural budgets (pre-RC)

This document records the architectural invariants and permanent regression
budgets the bounded lab tests guard, plus the empirical footprint measurements
required by the pre-RC review. It describes the current checkout; it does not
claim production seat/login/GPU integration. Budgets are **lab regression
gates, not hardware, performance or real-time guarantees**.

Single source for numeric budgets: `lab/budgets.env`. Default-suite gates:
`tests/architecture_budget.rs`, `tests/authority_boundary.rs`,
`tests/control_plane.rs`, `tests/bench.rs`. Lab gates: `./lab/run budget`,
`./lab/run footprint`, `./lab/run bench`.

## Permanent budgets

| Budget | Requirement | Guard / evidence |
|---|---|---|
| Blocking worker/process operations | Zero blocking waits, sleeps or `waitpid`/`.wait()`/`.output()`/`.status()` on authority/core paths | `tests/authority_boundary.rs::authority_has_no_blocking_process_wait_or_sleep` scans `src/core`, `src/session`, `src/ipc.rs`, `src/output.rs`, `src/ctl.rs` |
| Renderer/GPU/DRM/seat dependencies in deterministic core | Zero renderer/DRM/EGL/GBM/libseat/evdev/uinput/libinput/udev/seatd/logind tokens in `src/core`, `src/session`, `src/ipc.rs`, `src/output.rs`, `src/ctl.rs`, `src/omarchy.rs` | `tests/authority_boundary.rs::authority_modules_reference_no_renderer_or_drm_types` and adapter neutrality test |
| Unbounded queues/allocations | All authority queues/tables/rings bounded; no per-frame allocation on the presenter policy path | Existing bounds (`MAX_LAYERS`, `MAX_LOCK_SURFACES=4`, `MAX_OUTBOUND_WORKER_MESSAGES=256`, journal 128, control 8/512/512-byte line/24 KiB capabilities/32 KiB response, arena 64 MiB) plus `MAX_INPUT_PENDING=2`, `MAX_TRUSTED_INPUT_SOURCES=8`, `FALLBACK_FAILURE_RING_CAPACITY=8` fixed array; no `Vec`/`Instant`/`std::time` in `core::presenter` failure budget (`authority_modularization_budget_is_bounded`) |
| LLM/diagnostic model dependency | Zero LLM/model runtime dependency in the authority/compositor binary; diagnostic process remains future/proposal-only | No crate in `Cargo.toml`/`Cargo.lock`; default release binary strings footprint check; boundary tests |
| Trusted production code size | Non-empty, non-comment physical source lines before the first inline `#[cfg(test)]` module across `src/**/*.rs`, excluding `src/backend/**` (feature-gated workers/probes/courts) and `src/lock_fixture.rs` (non-default fixture). **Total ≤ 26,500 SLOC; each module ≤ 6,000 SLOC**; focused control budgets: `src/core/control.rs ≤ 2,300`, `src/core/control_presentation.rs ≤ 450`, `src/session/control_plane.rs ≤ 1,850`, `src/control_cli.rs ≤ 800`; `src/session/mod.rs` raw ≤ 7,000 lines | `tests/architecture_budget.rs::production_source_size_budgets_hold` (prints per-file top contributors); `./lab/run budget` (same awk rule). Current: 34 files, **25,305 SLOC** (top: `session/mod.rs` 5,662, `core/control.rs` 2,183, `session/wayland.rs` 1,829, `session/control_plane.rs` 1,728, `core/mod.rs` 1,443); `src/session/mod.rs` 6,963 raw |
| Authority memory consumption | Default release authority ready RSS ≤ **6,144 KiB** (worker running, no clients); idle RSS stable over the window | `./lab/run budget` (`AUTHORITY_READY_RSS_KIB_BUDGET`) and `./lab/run footprint` budget lines. Fresh: **4,516 KiB** ready (`budget-1798316487`) / **4,400 KiB** baseline (`footprint-1798316519`); existing idle RSS no-growth assertions in `tests/bench.rs` |
| Idle CPU consumption | Over a 400 ms idle window: authority CPU ≤ **10,000,000 ns** and ≤ **20** context switches (libtest bench: server+worker ≤ 10 ms/≤20 switches, same values); observed quiescent value is 0 | `./lab/run budget` ready-idle measurement and `tests/bench.rs::workload5_static_desktop_idle` + `workload14_wm_static_multi_window_idle` with `bench: idle_cpu_budget ... budget=PASS`. Fresh: **0 ns / 0 switches** in both monolithic and split runs (`budget-1798316487`, `bench-1798316522`) |
| Normal-frame allocations and copying | Serial arena steady-state path: **minflt = 0**, one arena slot allocation per frame including warmup (`arena_allocations == warmup + frames`), **zero retiring/quarantined slots**, snapshot copy volume exactly one snapshot per frame (`SNAPSHOT_BYTES = 76,800` bytes/frame), damage recomposition/reuse stats asserted by WM workloads. No allocator counter is compiled into production; these counters + `/proc` minor faults are the documented allocation-copy proxy metrics. `copy`/`mapped` minor faults are known non-arena costs recorded, not hidden | `tests/bench.rs::monolithic_vs_split_worker_same_backend` asserts `STEADY_STATE_MINFLT_ARENA_BUDGET` and existing slot/retiring/snapshot assertions and prints `bench: steady_state_allocation_budget ... PASS`. Fresh: arena `minflt=0`, `arena_allocations=5200` (=200+5000), `arena_retiring_slots=0`, `snapshot_bytes=384,000,000` (=5000×76,800); mapped known loss `minflt=105,000` (`budget-1798316487`, `bench-1798316522`) |
| Dependency count | Unique normal-edge crates ≤ **64**; all-edge crates ≤ **70**; `Cargo.lock` packages ≤ **130**; no new direct dependency in this change | `./lab/run budget` (`cargo tree --edges normal/all`, lock count) and `tests/architecture_budget.rs::dependency_and_protocol_freeze_budgets_hold`. Fresh: **64 normal / 70 all / 125 lock packages** |
| Binary size | Default no-feature release (`debug = 1` retained for lab): unstripped ≤ **30,000,000 B**; stripped deployment copy ≤ **3,145,728 B** (3 MiB) | `./lab/run footprint` and `./lab/run budget` budget checks. Fresh: unstripped **28,004,520 B** (26.71 MiB), stripped **2,835,952 B** (2.70 MiB), strip savings 25,168,568 B (`footprint-1798316519`, `budget-1798316487`). Previous checkout: 27,994,552 / 2,825,112 B (+9,968 / +10,840 B this change for layout-generation stamps, explicit window-id fields/action schema and production env-policy handling; see extraction note) |
| Control-plane interference with frame deadlines | Sustained concurrent control-plane reads (`inspect` workspace/scene/metrics, `events`, `validate`) over the private socket must not stall frame observation or input dispatch beyond conservative lab thresholds: concurrent frame p99 ≤ `5 × baseline p99 + 50 ms`, concurrent frame p50 ≤ `5 × baseline p50 + 50 ms`, concurrent synthetic-key dispatch p99 ≤ `250 ms`; worker/connection identity unchanged, zero stale/duplicate/rejected commits, readers make progress | `tests/bench.rs::control_plane_interference_bound` (release; 60 sequential frames/phase on the same session/arena backend, 2 reader threads, 5 input samples). Fresh release: 592 ok/0 error control requests; base frame p50/p99 116.7/283.7 µs, concurrent 176.0/292.3 µs (allowed p99 51,418.7 µs); input p99 45.6→53.8 µs (limit 250,000 µs); PASS (`budget-1798316487`, full bench `bench-1798316522`: 592 ok/0 err, base 115.5/289.2 µs, concurrent 179.5/291.1 µs, input 41.9→54.2 µs). Conservative regression bound, not a hard real-time claim |
| Idle wakeups | Timer wakeups only for real deadlines (pending spawn, stall, quarantine reap, control idle/lifetime, input pending handshake); presenter policy work occurs only on failure and verified-restoration transitions, never per frame | `next_timeout` computes earliest deadline; `monotonic_ms()` sampled on transitions/status only; `on_worker_failed`/`on_worker_running` transition calls; idle CPU budget above |
| Production hook compile-out | Synthetic input/fault-injection commands and test-only flags are not compiled into default/production builds; no hook strings in the production binary | `Cargo.toml` `default = []`, non-default `lab-hooks`; `tests/authority_boundary.rs::lab_hooks_are_feature_gated_and_absent_from_production_dispatch`; `./lab/run footprint` checks `grep -aqF` against the default release binary |
| Protocol adapters and fixtures compartmentalized | Authority orchestration stays in `src/session/mod.rs`; control protocol/status/input-source/lock-auth/trust/hooks/snapshot/in-process composition are focused modules; shell adapter is separate `pikes omarchy-adapter`; replaceable workers/fixtures stay under `src/backend` behind non-default features | `authority_modularization_budget_is_bounded` requires `src/session/mod.rs <= 7000` lines and focused modules present |
| Session-supervisor policy purity and process separation | Pure decision state in `src/core/session_supervisor.rs` (`#![deny(unsafe_code)]`, no clocks/IO/process handles/Vec, fixed 64-entry receipt ring, admission state machine, no failure ring/freshness/rollback); separate `src/supervisor.rs` process with no authority protocol linkage (`crate::session`, `wayland_server`, `smithay`, `sh -c`, `unsafe`) | `tests/authority_boundary.rs::session_supervisor_policy_is_pure_and_process_separate`; 14 default pure policy unit tests |
| Fallback isolation, deterministic admission, reauth latch, retirement proof and environment | Production default preserves real desktop env/config/home/themes (HOME, XDG config/data/cache/state, DBus, PipeWire, locale) for both managed authority and fallback, creates private generation-specific 0700 runtime **subdirs** `$XDG_RUNTIME_DIR/pikes/<authority-1|fallback-1>` (never replacing the user runtime dir/home), strips stale compositor/session vars (`WAYLAND_*`/`HYPRLAND_*`/`PIKES_*`/`DISPLAY`/`XAUTHORITY`/desktop/session/startup), gives authority `WAYLAND_DISPLAY=wayland-0` and fallback none; explicit `--isolated-test-env` keeps cleared-env private fixture mode for lab tests/courts; private supervisor gate (`<runtime-dir>/gate`, `PIKES_ADMISSION_GATE_DIR`) keeps all client-facing listeners absent until deterministic admit; standalone launches admitted immediately; one startup fallback only with explicit fresh-auth proof, confirmed pre-admission death and proven process-group retirement; death before/during/after admission or unknown/malformed/unreadable evidence fails closed `auth_required`; after admission termination fails closed `reauthentication_required`; missed probes preserve session; `/proc` retirement scan fails closed `Unknown`/unproven on unreadable/unparseable data | `tests/session_supervisor.rs` 10 default process regressions (incl. production env/subdir and isolated-env fixture tests); 6 fake-proc-root unit tests in `src/supervisor.rs`; `tests/session_fallback_court.rs` 9/9 contract scenarios; `lab/session-supervisor-fixture.sh` is contract-only |
| Read-only diagnostic control plane bounds | `diagnose` payload ≤ `MAX_DIAGNOSE_BYTES = 4096` (76 ordered closed fields from single canonical `src/core/diagnose.rs` schema rendered through a validating builder; ASCII numeric/closed labels only; includes opaque `authority_session_id`, monotonic `authority_state_generation`, separate `lock_outputs_committed` vs `lock_outputs_secure_verified`), deterministic/redacted (no titles/app_id/content/input/pixels/clipboard/credentials/env/paths/PIDs/error text), existing nonblocking 32 KiB control path; client caps 64 KiB general/8 KiB diagnose; `pikes diagnose --schema` bounded machine-readable canonical schema; external `lab/journal_export.sh` is POSIX sh+awk **lab fixture** (not production protocol) requiring `--schema PATH` with no duplicated field list, default input ≤8192/output ≤4096 bytes, rejects schema/unknown/malformed/oversized/hostile values, never a daemon/systemd dependency | `tests/diagnose.rs` (7 default tests); `src/core/diagnose.rs` pure unit tests; `tests/authority_boundary.rs` unconditional production-dispatch assertions; `./lab/run footprint` production `diagnose`/`--schema`/export checks |
| Control-plane protocol freeze and authorization/confirmation semantics | Exactly six operations (`capabilities`, `inspect`, `events`, `validate`, `apply`, `rollback`), one reversible action (`layout.move_window` with explicit never-reused `window_id`); mutations require `expected_session_id` + `expected_layout_generation`; layout generation advances only on layout/security intent (never content/presentation/worker recovery/input-held state); capabilities advertises local same-UID private-socket CLI trust only and no delegated/scoped agent permissions; confirmation vocabulary is `accepted` / `presented_worker_confirmed` / `scanout_kernel_confirmed`, with `scanout_kernel_confirmed` unavailable and never emitted on the software headless worker | `tests/architecture_budget.rs::dependency_and_protocol_freeze_budgets_hold`, `tests/control_plane.rs` (6 tests incl. busy-desktop matrix, renderer restart, stale/wrong session/layout, fresh restart non-portable rollback, paused-worker accepted-vs-presented, no kernel scanout claim), `src/core/control.rs` unit tests, `docs/control-plane.md`, `docs/contracts.md` §34 |

## Budget measurement commands

```sh
./lab/run budget      # source/deps/size/RSS/idle gates + allocation/idle/interference benches
./lab/run footprint   # release default no-hooks binary/deps/hooks/RSS/diagnose + budget lines
./lab/run bench       # full same-backend benchmark suite incl. allocation, idle, interference
./lab/run test        # default suite incl. tests/architecture_budget.rs and control-plane tests
./lab/run shell -- cargo test --locked --offline --test architecture_budget -- --nocapture
```

`lab/budgets.env` holds every numeric limit. `tests/architecture_budget.rs`
reads it via `include_str!`; `./lab/run budget`, `./lab/run footprint` and
`tests/bench.rs` source/parse the same file. A regression fails the gate; the
numbers are regression bounds for the bounded software-headless lab only.
The differential compatibility release gate is separate lab tooling (not a
budget/hardware claim): `./lab/run compat-gate --reference PATH --pikes PATH`
(or `--self-test`, fixture-only) is specified in `docs/contracts.md` §35.1
and currently FAILS honestly on required rows; it does not alter these
architecture budgets or assert physical GPU/real-time compatibility.

## Module extraction map (`src/session/` and control modules)

| Module | Responsibility | Raw lines / production SLOC |
|---|---|---|
| `session/mod.rs` | Authority event loop orchestration, Wayland state glue, worker supervision, snapshot retention; authority session id, state/layout generations and shared lock-evidence predicate | 6,963 raw / 5,662 SLOC (budget 7,000 raw) |
| `session/window_identity.rs` | Central layout-generation bump helper and stable monotonic never-reused window-id assignment/retirement helpers | 68 raw / 43 SLOC |
| `session/wayland.rs` | Smithay/Wayland protocol handlers | 1,993 raw / 1,829 SLOC |
| `session/status.rs` | Bounded status/Omarchy-state/journal/layout/diagnose text formatting | 1,068 raw / 1,038 SLOC |
| `session/admission.rs` | Deterministic startup admission gate validation/markers, pre-admission phase, deferred client-listener binding | 222 raw / 165 SLOC |
| `session/input_source.rs` | Private input-source protocol parser, trusted-broker policy, bounded pending handshake and atomic D34 swap | ~664 raw / 586 SLOC |
| `session/hooks.rs` | Lab-only (`lab-hooks`) synthetic input and fault-injection control dispatch/types | 493 raw / 438 SLOC |
| `session/in_process.rs` | Benchmark-only in-process presenter composition | 339 raw / 325 SLOC |
| `session/lock_auth.rs` | Trusted-locker identity/takeover authorization helpers | 261 raw / 240 SLOC |
| `session/snapshot.rs` | Authority snapshot acquisition (copy/mapped/arena/in-memory) | 190 raw / 173 SLOC |
| `session/control.rs` | Private control-socket production command dispatch (incl. read-only `diagnose` and `control`) | 113 raw / 105 SLOC |
| `session/trust.rs` | Shared trusted-executable `/proc/<pid>/exe` identity check | 89 raw / 26 SLOC |
| `session/control_plane.rs` | Production canonical control-protocol handler: sessions/layout generations, inspect/events/validate/apply/rollback, confirmation levels | 1,792 raw / 1,728 SLOC (budget 1,850) |
| `core/control.rs` | Pure canonical typed protocol: operations/actions, closed schemas, bounded JSON parser, `SchemaBuilder`, pure WM simulation, session/layout-generation/confirmation semantics | 2,752 raw / 2,183 SLOC (budget 2,300) |
| `core/control_presentation.rs` | Presentation-only prose/schema descriptions, generation semantics, capabilities documentation (authorization/confirmation tables) and capabilities renderer; not used by validation/mutation paths | 432 raw / 407 SLOC (budget 450) |
| `control_cli.rs` | CLI flag/action parsing and human-facing formatting only; `--json` emits the canonical response unchanged | 754 raw / 725 SLOC (budget 800) |

Before extraction `src/session/mod.rs` was 9,065 lines. The control-plane
extraction keeps typed validation, request parsing, canonical schema
definitions and `SchemaBuilder` in `src/core/control.rs` (the authority still
speaks canonical JSON as the wire protocol), moves prose documentation,
capabilities self-description tables and the capabilities renderer to
`src/core/control_presentation.rs`, and keeps human formatting in
`src/control_cli.rs`. Moving canonical JSON serialization out of the authority
would require extra IPC or break the single-canonical-protocol/CLI parity
requirement, so it stays inside the authority. Because the deployment artifact
is one `pikes` binary containing both authority and CLI modes, the capability
renderer remains linked even though only the `capabilities` operation and CLI
use it; the extraction tightened the authority/handler dependency boundary and
cut `control.rs` rather than shrinking the single binary. The stripped binary
grew by 10,840 B in this change due to layout-generation/presentation stamps,
explicit `window_id` schema/action fields and production environment-policy
handling (measured before and after in `footprint-1798316519`).

## Measured production artifact (default no-feature release build)

Commands: `./lab/run footprint` and `./lab/run budget` (bounded container,
offline, release profile with `debug = 1` as retained in `Cargo.toml`; a copy
is stripped with `strip`). Fresh result in
`lab/artifacts/footprint-1798316519/footprint.txt` and
`lab/artifacts/budget-1798316487/console.log`:

| Measurement | Value |
|---|---|
| Unstripped release binary (`debug = 1`) | **28,004,520 bytes** (26.71 MiB) |
| Stripped deployment copy (`strip`) | **2,835,952 bytes** (2.70 MiB) |
| Strip savings | 25,168,568 bytes |
| Binary budgets | unstripped ≤ 30,000,000; stripped ≤ 3,145,728 — PASS |
| Dynamic libraries (`ldd`) | `linux-vdso.so.1`, `libgcc_s.so.1`, `libc.so.6`, `ld-linux-x86-64.so.2` only |
| Unique Rust crates (`cargo tree --edges normal`, name-only) | 64 (budget ≤ 64) |
| Unique Rust crates (`cargo tree --edges all`, name-only) | 70 (budget ≤ 70) |
| `Cargo.lock` packages | 125 (budget ≤ 130) |
| Production hook strings (`grep -aqF` for synthetic/fault commands incl. `test-session-exit-after-status`, `test-session-stall-status-after`) | absent |
| Production hook CLI flags (`--test-presenter-fail`, `--test-session-exit-after-status`) | both rejected as unknown session arguments |
| Production ctl hook (`synthetic-key`) | `err unknown command` |
| Production read-only `diagnose` | `prod_diagnose=yes`, payload **1815 bytes** (`≤4096`) |
| Production read-only canonical schema | `prod_diagnose_schema=yes` (`pikes diagnose --schema`, 76 fields) |
| Production export fixture on `diagnose` + schema output | `prod_diagnose_export=yes` (`lab/journal_export.sh --schema ...`; lab fixture, not production protocol) |
| Production supervisor fail-closed check (`--authority /bin/false`) | exit 3, `outcome=auth_required`, `last_lock_state=unknown` |
| Authority baseline RSS (ready, worker running, no clients) | **4,400 KiB** (`VmRSS`, footprint) / **4,516 KiB** (budget ready gate); budget ≤ 6,144 KiB |
| Idle authority CPU/context switches (400 ms) | 0 ns CPU, 0 context switches (`budget-1798316487`, `bench-1798316522`) |
| Steady-state normal-frame allocation/copy budget | arena minflt 0, 5,200 arena slots for 200 warmup + 5,000 frames, 0 retiring slots, 384,000,000 snapshot bytes (5,000 × 76,800) — PASS (`budget-1798316487`, `bench-1798316522`) |
| Control-plane interference (release) | 2 concurrent inspect/events/validate readers, 60 frames/phase: 592 ok/0 err; frame p50/p99 116.7/283.7 µs → 176.0/292.3 µs (allowed p99 51,418.7 µs); input p99 45.6 → 53.8 µs (limit 250,000 µs) — PASS (`budget-1798316487`; full bench `bench-1798316522`: 592 ok/0 err, 115.5/289.2 → 179.5/291.1 µs, input 41.9 → 54.2 µs) |
| Full bench suite | **15/15** release tests, 4 s, peak 30,662,656 B, `oom_kill=0` (`bench-1798316522`) |

Fresh measurement `footprint-1798316519` / `budget-1798316487` / `bench-1798316522`
(D66/D67/D71; supersedes `footprint-1798310339` and earlier numbers; historical
numbers are retained in `docs/evidence.md`). Release debug information is
deliberately retained for the lab (`debug = 1`); stripping is a deployment step
rather than a change to the lab release profile.

### Trusted authority footprint vs complete deployment footprint (D71)

The numbers above measure the **trusted authority artifact**: the default
no-feature release `pikes` binary (single artifact, no `lab-hooks`, no
`accelerated-gl` worker feature; software workers are spawned from the same
binary/protocol) and its ready RSS with no clients. The **complete deployment
footprint** is larger and recorded separately rather than conflated: one
stripped `pikes` binary (2,835,952 B) contains all production modes
(authority, CLI, adapter, supervisor, software worker), plus the live
processes. Measured deployment-process RSS in the split software path is the
authority + presentation worker (bench `split_arena`: ~4,420 KiB authority +
~3,768 KiB worker ≈ 8,188 KiB combined at idle; `bench-1798316522`), plus any
separately launched `omarchy-adapter`/supervisor process. Non-default feature
artifacts (`accelerated-gl` llvmpipe worker, `lock-fixture`) and the synthetic
QEMU guest/compat images are lab/deployment extras, not part of the trusted
authority binary budget. No omitted adapter/worker component is counted as
zero.

## Non-claims

Software headless output only; accelerated presenter is llvmpipe software-GL
only (no hardware GPU/DRM/KMS/physical scanout); no physical input/seatd/
logind/libseat/VT or production seat manager; no PAM/password handling in the
authority; no login/PAM/session-manager implementation or host/login config
change; the session-supervisor fallback court is a labeled POSIX sh contract
test with no real Hyprland execution; no full Hyprland compatibility/emulator;
no runtime LLM/model integration; no actual Omarchy shell or Xwayland; no
production journal integration and no delegated/scoped agent permission model
in the control plane; `scanout_kernel_confirmed` is unavailable and never
emitted on the software headless path (future DRM/guest worker evidence
required; synthetic guest DRM court is not wired to the control plane); guest
DRM/seat courts are synthetic QEMU TCG fixtures. The D68 differential
compatibility court (`lab/compat_court.sh`, `lab/hyprland_image.sh`, compat
fixtures) is lab-only tooling outside trusted production code: these budgets,
production SLOC and dependency counts are unchanged, and the real pinned
Hyprland 0.57.2 reference executes only in the bounded synthetic QEMU TCG
guest (not in the authority/production path or physical GPU). Drop-in compatibility is a
target until achieved: the Laboratory profile is implemented/tested today, the
Target compatibility profile (stock Omarchy acceptance tests, Hyprland config/
validated Lua subset/`hyprctl`/IPC/event translation via an external adapter,
Quickshell integration, renderer-owned visual effects) remains OPEN. These
budgets are regression gates for the bounded lab, not hardware or real-time
guarantees. See `docs/contracts.md` §30/§32/§33/§34, `docs/decisions.md`
D56/D58/D59/D61/D62/D63/D64/D65/D66/D67/D68, `docs/evidence.md` and `README.md`.
