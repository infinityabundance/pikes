# Pikes architectural budgets (pre-RC)

This document records the architectural invariants the bounded lab tests guard
and the empirical footprint measurements required by the pre-RC review. It is
descriptive of the current checkout; it does not claim production seat/login/
GPU integration.

## Budgets

| Budget | Requirement | Guard / evidence |
|---|---|---|
| Blocking worker/process operations | Zero blocking waits, sleeps or `waitpid`/`.wait()`/`.output()`/`.status()` on authority/core paths | `tests/authority_boundary.rs::authority_has_no_blocking_process_wait_or_sleep` scans `src/core`, `src/session`, `src/ipc.rs`, `src/output.rs`, `src/ctl.rs` |
| Renderer/GPU/DRM/seat dependencies in deterministic core | Zero renderer/DRM/EGL/GBM/libseat/evdev/uinput/libinput/udev/seatd/logind tokens in `src/core`, `src/session`, `src/ipc.rs`, `src/output.rs`, `src/ctl.rs`, `src/omarchy.rs` | `tests/authority_boundary.rs::authority_modules_reference_no_renderer_or_drm_types` and adapter neutrality test |
| Unbounded queues/allocations | All authority queues/tables/rings bounded; no per-frame allocation on the presenter policy path | Existing bounds (`MAX_LAYERS`, `MAX_LOCK_SURFACES=4`, `MAX_OUTBOUND_WORKER_MESSAGES=256`, journal 128, control 8/512/32 KiB, arena 64 MiB) plus `MAX_INPUT_PENDING=2`, `MAX_TRUSTED_INPUT_SOURCES=8`, `FALLBACK_FAILURE_RING_CAPACITY=8` fixed array; no `Vec`/`Instant`/`std::time` in `core::presenter` failure budget (`authority_modularization_budget_is_bounded`) |
| LLM/diagnostic model dependency | Zero LLM/model runtime dependency in the authority/compositor binary; diagnostic process remains future/proposal-only | No crate in `Cargo.toml`/`Cargo.lock`; default release binary strings footprint check; boundary tests |
| Idle wakeups | Timer wakeups only for real deadlines (pending spawn, stall, quarantine reap, control idle/lifetime, input pending handshake); presenter policy work occurs only on failure and verified-restoration transitions, never per frame | `next_timeout` computes earliest deadline; `monotonic_ms()` sampled on transitions/status only; `on_worker_failed`/`on_worker_running` transition calls |
| Production hook compile-out | Synthetic input/fault-injection commands and test-only flags are not compiled into default/production builds; no hook strings in the production binary | `Cargo.toml` `default = []`, non-default `lab-hooks`; `tests/authority_boundary.rs::lab_hooks_are_feature_gated_and_absent_from_production_dispatch`; `./lab/run footprint` checks `grep -aqF` against the default release binary |
| Protocol adapters and fixtures compartmentalized | Authority orchestration stays in `src/session/mod.rs`; control protocol/status/input-source/lock-auth/trust/hooks/snapshot/in-process composition are focused modules; shell adapter is separate `pikes omarchy-adapter`; replaceable workers/fixtures stay under `src/backend` behind non-default features | `authority_modularization_budget_is_bounded` requires `src/session/mod.rs <= 7000` lines and focused modules present |
| Session authority module size | `src/session/mod.rs` target budget ≤ 7000 lines (regression guard) | `tests/authority_boundary.rs::authority_modularization_budget_is_bounded` (current 6825 lines; was 9065) |
| Session-supervisor policy purity and process separation | Pure decision state in `src/core/session_supervisor.rs` (`#![deny(unsafe_code)]`, no clocks/IO/process handles/Vec, fixed 64-entry receipt ring, admission state machine, no failure ring/freshness/rollback); separate `src/supervisor.rs` process with no authority protocol linkage (`crate::session`, `wayland_server`, `smithay`, `sh -c`, `unsafe`) | `tests/authority_boundary.rs::session_supervisor_policy_is_pure_and_process_separate`; 14 default pure policy unit tests |
| Fallback isolation, deterministic admission, reauth latch, retirement proof and environment | Authority gets fresh 0700 runtime+home and cleared env; private supervisor gate (`<runtime-dir>/gate`, `PIKES_ADMISSION_GATE_DIR`) keeps all client-facing listeners absent until deterministic admit; standalone launches admitted immediately; production fallback preserves user env/config/home/themes with fresh session runtime and stripped stale compositor vars (`WAYLAND_DISPLAY` never inherited); one startup fallback only with explicit fresh-auth proof, confirmed pre-admission death and proven process-group retirement; death before/during/after admission or unknown/malformed/unreadable evidence fails closed `auth_required`; after admission termination fails closed `reauthentication_required`; missed probes preserve session; `/proc` retirement scan fails closed `Unknown`/unproven on unreadable/unparseable data | `tests/session_supervisor.rs` 8 default process regressions (incl. pre-admission listener refusal); 6 fake-proc-root unit tests in `src/supervisor.rs`; `tests/session_fallback_court.rs` 9/9 contract scenarios (env/fd/runtime, between-poll lock death, client/locker after admission before status poll, missed probe, ambiguous refusal, stubborn grandchild retirement, fallback failure bounded, authorized hung termination); `lab/session-supervisor-fixture.sh` is contract-only |
| Read-only diagnostic control plane bounds | `diagnose` payload ≤ `MAX_DIAGNOSE_BYTES = 4096` (76 ordered closed fields from single canonical `src/core/diagnose.rs` schema rendered through a validating builder; ASCII numeric/closed labels only; includes opaque `authority_session_id`, monotonic `authority_state_generation`, separate `lock_outputs_committed` vs `lock_outputs_secure_verified`), deterministic/redacted (no titles/app_id/content/input/pixels/clipboard/credentials/env/paths/PIDs/error text), existing nonblocking 32 KiB control path; client caps 64 KiB general/8 KiB diagnose; `pikes diagnose --schema` bounded machine-readable canonical schema; external `lab/journal_export.sh` is POSIX sh+awk **lab fixture** (not production protocol) requiring `--schema PATH` with no duplicated field list, default input ≤8192/output ≤4096 bytes, rejects schema/unknown/malformed/oversized/hostile values, never a daemon/systemd dependency | `tests/diagnose.rs` (7 default tests: canonical schema/bounds, schema alignment/session-id/state-generation/redaction/determinism, locked truth, committed-vs-verified lock evidence across engaging/recovery/lost, recovery counters, stalled-control responsiveness, schema-derived adapter bounds/injection); `src/core/diagnose.rs` pure unit tests; `tests/authority_boundary.rs` unconditional production-dispatch assertions; `./lab/run footprint` production `diagnose`/`--schema`/export checks |

## Module extraction map (`src/session/`)

| Module | Responsibility | Lines |
|---|---|---:|
| `mod.rs` | Authority event loop orchestration, Wayland state glue, worker supervision, snapshot retention; authority session id, state generation and shared lock-evidence predicate | 6881 |
| `wayland.rs` | Smithay/Wayland protocol handlers | 1992 |
| `status.rs` | Bounded status/Omarchy-state/journal/layout/diagnose text formatting (diagnose rendered through canonical `core::diagnose::DiagnoseBuilder`, truthful `admission=` field) | 1068 |
| `admission.rs` | Deterministic startup admission gate validation/markers, pre-admission phase, deferred client-listener binding | 222 |
| `input_source.rs` | Private input-source protocol parser, trusted-broker policy, bounded pending handshake and atomic D34 swap | 664 |
| `hooks.rs` | Lab-only (`lab-hooks`) synthetic input and fault-injection control dispatch/types | 403 |
| `in_process.rs` | Benchmark-only in-process presenter composition | 339 |
| `lock_auth.rs` | Trusted-locker identity/takeover authorization helpers | 261 |
| `snapshot.rs` | Authority snapshot acquisition (copy/mapped/arena/in-memory) | 190 |
| `control.rs` | Private control-socket production command dispatch (incl. read-only `diagnose`) | 107 |
| `trust.rs` | Shared trusted-executable `/proc/<pid>/exe` identity check | 89 |

Before extraction: `src/session/mod.rs` was 9065 lines. No behavior or public
API was changed by extraction.

## Separate supervisor component map (`src/core/session_supervisor.rs`, `src/supervisor.rs`)

| Module | Responsibility | Lines |
|---|---|---:|
| `src/core/session_supervisor.rs` | Pure deterministic supervisor decision/receipt state (no IO/clocks/process; health states, deterministic admission state machine, session-start reauth latch, fresh-auth startup fallback eligibility/ambiguity, retirement gate) | 1,034 (incl. 14 unit tests) |
| `src/core/diagnose.rs` | Canonical typed diagnose schema (76 fields/version/bounds/kinds/required/exported), validating builder, bounded `--schema` renderer | 326 (incl. 2 unit tests) |
| `src/supervisor.rs` | Separate `pikes session-supervisor` / `pikes-session` process: private admission gate, fresh authority env / production fallback env, non-destructive probes, fail-closed injectable `/proc` process-group retirement proof, receipt writer | 1,375 (incl. 6 fake-proc unit tests) |
| `tests/session_fallback_court.rs` | Ignored executable 9-scenario contract court (POSIX sh fixture fallback) | 1,181 |
| `tests/session_supervisor.rs` | Default-suite deterministic supervisor regressions (admission ambiguity, startup fallback proof/env, reauth after session start/admission, pre-admission listener refusal, retirement fail-closed, fallback failure bounded, argv0 alias) | 710 |
| `lab/session-supervisor-fixture.sh` | POSIX sh contract fixture incl. pre-admission confirmation mode and stubborn process-group survivor (not real Hyprland, no host effect) | 162 |

## Measured production artifact (default no-feature release build)

Commands: `./lab/run footprint` (bounded container, offline, release profile
with `debug = 1` as retained in `Cargo.toml`; a copy is stripped with
`strip`). Fresh result in `lab/artifacts/footprint-*` (`footprint.txt`):

| Measurement | Value |
|---|---|
| Unstripped release binary (`debug = 1`) | **27,933,464 bytes** (26.64 MiB) |
| Stripped deployment copy (`strip`) | **2,806,368 bytes** (2.68 MiB) |
| Strip savings | 25,127,096 bytes |
| Dynamic libraries (`ldd`) | `linux-vdso.so.1`, `libgcc_s.so.1`, `libc.so.6`, `ld-linux-x86-64.so.2` only |
| Unique Rust crates (`cargo tree --edges normal`, name-only) | 64 |
| Unique Rust crates (`cargo tree --edges all`, name-only) | 70 |
| Production hook strings (`grep -aqF` for synthetic/fault commands incl. `test-session-exit-after-status`, `test-session-stall-status-after`) | absent |
| Production hook CLI flags (`--test-presenter-fail`, `--test-session-exit-after-status`) | both rejected as unknown session arguments |
| Production ctl hook (`synthetic-key`) | `err unknown command` |
| Production read-only `diagnose` | `prod_diagnose=yes`, payload **1815 bytes** (`≤4096`) |
| Production read-only canonical schema | `prod_diagnose_schema=yes` (`pikes diagnose --schema`, 76 fields) |
| Production export fixture on `diagnose` + schema output | `prod_diagnose_export=yes` (`lab/journal_export.sh --schema ...`; lab fixture, not production protocol) |
| Production supervisor fail-closed check (`--authority /bin/false`) | exit 3, `outcome=auth_required`, `last_lock_state=unknown` |
| Authority baseline RSS (ready, worker running, no clients) | 3812 KiB (`VmRSS`) |

Fresh measurement `footprint-1798309488` (D64/D65; supersedes
`footprint-1798302826` and earlier 26,645,712/2,492,712 etc.; historical
numbers retained in evidence).
Release debug information is deliberately retained for the lab (`debug = 1`);
stripping is a deployment step (`./lab/run footprint` demonstrates it) rather
than a change to the lab release profile.

## Non-claims

Software headless output only; accelerated presenter is llvmpipe software-GL
only (no hardware GPU/DRM/KMS/physical scanout); no physical input/seatd/
logind/libseat/VT or production seat manager; no PAM/password handling in the
authority; no login/PAM/session-manager implementation or host/login config
change; the session-supervisor fallback court is a labeled POSIX sh contract
test with no real Hyprland execution (package available at the pinned snapshot
but not installed/run; no `/dev/dri`/`/dev/input`/seatd/logind/VT in the
unprivileged container); no full Hyprland compatibility/emulator; no runtime
LLM/model integration; no actual Omarchy shell or Xwayland; no production
journal integration and no Propose/Validate/Apply control-plane transaction
(`docs/control-plane.md`, `docs/compatibility-profile.md`); guest DRM/seat
courts are synthetic QEMU TCG fixtures. Drop-in compatibility is a target
until achieved: the Laboratory profile is implemented/tested today, the
Target compatibility profile (stock Omarchy acceptance tests, Hyprland config/
validated Lua subset/`hyprctl`/IPC/event translation via an external adapter,
Quickshell integration, renderer-owned visual effects) remains OPEN. See
`docs/contracts.md` §30/§32/§33, `docs/decisions.md` D56/D58/D59/D61/D62/D64/D65,
`docs/evidence.md` and `README.md`.
