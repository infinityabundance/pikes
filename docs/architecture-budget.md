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
| Session authority module size | `src/session/mod.rs` target budget ≤ 7000 lines (regression guard) | `tests/authority_boundary.rs::authority_modularization_budget_is_bounded` (current 6719 lines; was 9065) |

## Module extraction map (`src/session/`)

| Module | Responsibility | Lines |
|---|---|---:|
| `mod.rs` | Authority event loop orchestration, Wayland state glue, worker supervision, snapshot retention | 6719 |
| `wayland.rs` | Smithay/Wayland protocol handlers | 1992 |
| `status.rs` | Bounded status/Omarchy-state/journal/layout text formatting | 815 |
| `input_source.rs` | Private input-source protocol parser, trusted-broker policy, bounded pending handshake and atomic D34 swap | 664 |
| `hooks.rs` | Lab-only (`lab-hooks`) synthetic input and fault-injection control dispatch/types | 403 |
| `in_process.rs` | Benchmark-only in-process presenter composition | 339 |
| `lock_auth.rs` | Trusted-locker identity/takeover authorization helpers | 261 |
| `snapshot.rs` | Authority snapshot acquisition (copy/mapped/arena/in-memory) | 190 |
| `control.rs` | Private control-socket production command dispatch | 92 |
| `trust.rs` | Shared trusted-executable `/proc/<pid>/exe` identity check | 89 |

Before extraction: `src/session/mod.rs` was 9065 lines. No behavior or public
API was changed by extraction.

## Measured production artifact (default no-feature release build)

Commands: `./lab/run footprint` (bounded container, offline, release profile
with `debug = 1` as retained in `Cargo.toml`; a copy is stripped with
`strip`). Fresh result in `lab/artifacts/footprint-*` (`footprint.txt`):

| Measurement | Value |
|---|---|
| Unstripped release binary (`debug = 1`) | **26,236,808 bytes** (25.02 MiB) |
| Stripped deployment copy (`strip`) | **2,395,000 bytes** (2.28 MiB) |
| Strip savings | 23,841,808 bytes |
| Dynamic libraries (`ldd`) | `linux-vdso.so.1`, `libgcc_s.so.1`, `libc.so.6`, `ld-linux-x86-64.so.2` only |
| Unique Rust crates (`cargo tree --edges normal`, name-only) | 64 |
| Unique Rust crates (`cargo tree --edges all`, name-only) | 70 |
| Production hook strings (`grep -aqF` for synthetic/fault commands) | absent |
| Production hook CLI flag (`--test-presenter-fail`) | rejected as unknown session argument |
| Production ctl hook (`synthetic-key`) | `err unknown command` |
| Authority baseline RSS (ready, worker running, no clients) | 4124 KiB (`VmRSS`) |

The 25.87 MB figure in older evidence was the unstripped release binary with
`debug = 1` (then 25,866,096 bytes). It should not be used as the deployment
artifact size; the stripped deployment copy is ~2.40 MB. Release debug
information is deliberately retained for the lab (`debug = 1`); stripping is a
deployment step (`./lab/run footprint` demonstrates it) rather than a change to
the lab release profile.

## Non-claims

Software headless output only; accelerated presenter is llvmpipe software-GL
only (no hardware GPU/DRM/KMS/physical scanout); no physical input/seatd/
logind/libseat/VT or production seat manager; no PAM/password handling in the
authority; no Omarchy/Hyprland shell or runtime LLM/model integration; guest
DRM/seat courts are synthetic QEMU TCG fixtures. See `docs/contracts.md`,
`docs/decisions.md`, `docs/evidence.md` and `README.md`.
