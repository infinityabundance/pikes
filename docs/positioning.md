# Pikes positioning, prior art and architecture layers

## Positioning statement (adopted verbatim)

> **“a razor-thin, Rust-native, crash-resilient compositor core with Hyprland
> drop-in compatibility, replaceable rendering and deterministic recovery”**

This is the target direction and engineering positioning for Pikes, not a
claim that Hyprland drop-in compatibility or real Hyprland fallback execution
is complete today. **Drop-in compatibility is a target until achieved.** The
current checkout implements the bounded laboratory subset recorded in
`docs/contracts.md`, the Laboratory part of `docs/compatibility-profile.md`
and `docs/evidence.md`; the Target compatibility contract there is the release
requirement and remains open. Unsupported operations fail explicitly and open
gates are listed there.

Pikes is being developed for **Omarchy Quattro as its first flagship
integration**. Existing applications connect over Wayland. Pikes is an
independent native-Rust display system, not a fork, plugin, emulator or
runtime replacement claim for Hyprland.

## Prior art acknowledgement (Arcan, 2017)

Arcan's 2017 **“Crash-Resilient Wayland Compositing”** work is acknowledged as
honest prior art. Pikes does **not** claim to have invented compositor crash
recovery, and it does not reuse Arcan code, shmif or runtime.

Pikes's narrower claim is architectural and measured:

| Pikes claim | What is claimed | Evidence / limits |
|---|---|---|
| Persistent deterministic authority | Session authority owns accepted client connections, protocol objects, configure serials, committed scene state, input focus and lock state; clients do not reconnect when presentation fails | `src/session`, `src/core`; bounded lab courts and 100k recovery campaign (`69490ae`) |
| Authority-owned scene/focus/security | Lock state, focus, surface ownership and security decisions stay in the authority; worker cannot publish after replacement without epoch/scene completion evidence | fail-closed lock and recovery courts (`6fb5d58`, `7028f38`, D48/D49) |
| Replaceable presentation workers | Worker is killable and replaceable independently; software and bounded accelerated-to-software fallback paths preserve connections/scene/input/lock | `3405a85`, `81a9764`, `docs/contracts.md` §27 |
| Epoch-fenced resources | Worker epochs, completion evidence, snapshot/arena reader epochs and nonblocking retirement quarantine bound reuse and reject stale/duplicate completions | `f65e482`, `7028f38`, `tests/faults.rs`, `tests/integration.rs` |
| Bounded recovery and resources | Bounded queues, snapshot budgets, failure-rate budget, restart limits, nonblocking control plane, bounded journal and diagnostic output | `docs/architecture-budget.md`, `5f08960`, D53–D55 |
| Fail-closed locking across replacement | Authority-owned lock truth survives worker kill/replacement; client loss never unlocks; authenticated takeover only through trusted-locker policy | `6fb5d58`, `7028f38`, `tests/session_lock.rs`, `./lab/run lock-court` |
| Reproducible courts | Deterministic seeds, exact pixel oracles, independent oracles, bounded lab runs and retained receipts | `docs/contracts.md`, `docs/evidence.md`, `./lab/run ...` |

Pikes is **not** claiming invention of crash-resilient compositing,
reconnection-free clients as a general concept, or full Hyprland compatibility.

## Architecture layers

| Layer | Responsibility | Current status / location |
|---|---|---|
| **Pikes core + session authority** (razor-thin) | Deterministic, renderer-neutral typed scene state, protocol semantics, security/lock truth, ownership, epochs, bounded resources and recovery. **Hyprland/QML/Lua-aware-free:** no Hyprland config parser, QML/Quickshell engine, Lua runtime, `hyprctl` emulation or visual-effect logic in the persistent authority | Implemented bounded subset: `src/core/` (pure, `#![deny(unsafe_code)]`), `src/session/`, `src/arena.rs`, `src/ipc.rs`, `src/output.rs`; headless software output only |
| **Replaceable renderer / presenters / workers** | Replaceable processes that import authorized resources, compose or scan out frames, own composition/presentation and **essential visual effects** (animations, rounding, blur, opacity/shadows where required by compatibility and within performance budgets; not blanket-excluded from Pikes, never persistent authority state), reporting completion evidence for their epoch | Implemented: software worker (`src/backend/software.rs`, `worker.rs`); bounded llvmpipe software-GL accelerated worker/fallback (`accelerated-gl`, `src/backend/gles_worker.rs`, D51); visual effects are **NOT IMPLEMENTED**; guest DRM/seat courts are synthetic guest evidence, not production/physical |
| **Compatibility adapter (external; target boundary)** | Separate-process validated translation for Hyprland configuration, including the pinned real Lua 5.5.1 runtime executing unmodified pinned Omarchy Lua through a bounded host-API recording shim (required `hl.*` subset only; no Lua subset reimplementation, no Lua in core), `hyprctl`/IPC/event sockets for supported workflows, Quickshell/`omarchy-shell` integration, themes/dotfiles translation and explicit bounded errors for unsupported operations. Owns no scene/epoch/security state and never blocks input/presentation; external commands/side effects stay adapter-owned and non-transactional | Bounded vertical slice implemented: separate `pikes-compat-lua` process loads unmodified pinned config and installs 73 validated records (15 native/58 aliases, 179 explicit skips) with `SUPER+RETURN` → real foot + typing, worker/lock/adapter-kill/reload court (`./lab/run lua-adapter-court`, D82–D84); plus minimal Pikes-native closed adapter (`src/omarchy.rs`) and Pikes-authored minimal Quickshell 0.3.2 slice (`lab/omarchy-slice/shell.qml`). **No full Omarchy config semantics, arbitrary callbacks, `hyprctl`/IPC/event socket emulation, `omarchy-shell` IPC or fixture Omarchy shell** — target gates OPEN |
| **Hyprland fallback / session supervisor** | Separate emergency session-supervisor contract with fresh-session fallback/rollback and fail-closed locked/uncertain auth-required policy, preserving the existing Hyprland login option | Contract-only implemented (`src/core/session_supervisor.rs`, `src/supervisor.rs`, `./lab/run session-fallback-court` 7/7); **real supervisor/fallback Hyprland integration NOT RUN** (D60/§30), gate OPEN. A real pinned Hyprland 0.57.2 reference now executes only in the bounded synthetic QEMU TCG guest via the separate differential court (D68/§35), not as a supervisor fallback |
| **Optional future diagnostic LLM/model** | Read bounded, redacted incident metadata and return bounded typed proposals; authority owns validation/application; optional and not permanently running | **Not implemented**; only read-only Observe/Diagnose observability exists today (`docs/control-plane.md`); no model code or dependencies in core |

## Principles

- **Maxim:** **“Malleable by intelligence. Governed by invariants.”**
  Intelligence may propose bounded adaptations; deterministic invariants
  (authority ownership, epochs, fail-closed lock, buffer-retirement safety,
  resource bounds) govern what may happen.
- **AI in the control plane, never the execution path:** deterministic
  recovery is immediate and works with the model offline. A model, if present
  in a future integration, only reads bounded redacted evidence and returns
  typed proposals. There is zero LLM inference in the frame path, zero LLM
  crate/runtime dependency in the core/authority/worker, zero unconditional
  per-frame AI logging and no extra idle wakeups for AI.
- **Model-optional:** no model is required to start, render, recover, lock,
  unlock or pass any court. Missing, stalled or malformed model responses must
  leave deterministic behavior unchanged and produce bounded failure records.
- **No automotive or safety-critical certification:** Pikes is a desktop
  display-system engineering effort for Omarchy Quattro; it makes no
  automotive, avionics, medical, industrial or other safety-critical
  certification or functional-safety claim.
- **Omarchy Quattro first:** the first flagship integration target is Omarchy
  Quattro `v4.6.3` (pinned commit and version-pinned compatibility profile in
  `docs/compatibility-profile.md`). Hyprland compatibility is pursued only
  through observed, tested workflows and explicit failures for unsupported
  operations; the existing Hyprland login option is preserved.

## Honest non-claims

- No actual Omarchy shell/plugin integration, full Hyprland config/window-rule/monitor/animation/gesture/autostart semantics, arbitrary Lua callbacks, `hyprctl`/IPC/event-socket translation, Quickshell/fixture shell support, visual effects or real Hyprland execution yet; the external real-Lua 5.5.1 adapter is a bounded config-load/keybinding slice only (`lua-adapter-court-1798325968`); **drop-in compatibility is a target until achieved**.
- Hyprland C++ plugin ABI is permanently excluded; unrestricted Lua stays out of the core (the required `hl.*` API subset runs only in the separate external real-Lua 5.5.1 adapter process; the authority links no Lua).
- No Xwayland, portals, production PAM/login/seat/logind/VT, physical
  input/GPU/DRM/KMS/scanout, multi-output/hotplug or clipboard/IME transfer.
- No model/LLM runtime or inference, Propose/Validate/Apply transaction framework or external provider integration; no `docs/control-plane.md` transaction capability implemented yet beyond read-only Observe/Diagnose.
- No claim of inventing compositor crash recovery (Arcan 2017 prior art).
- No safety-critical or production-readiness certification.
