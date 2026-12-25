# Implementation mandate: recoverable adaptive Linux display system

**Deliverable:** a lean, native-Rust display system for Omarchy on Arch Linux and CachyOS, with a deterministic native core, Wayland compatibility and an out-of-band intelligence plane.

**Engineering posture:** evidence first; correctness before cleverness; measure before optimizing; compatibility before claiming replacement. The project is not a new distribution or desktop environment. The working name is deliberately undecided; use the existing repository's name or a neutral development binary name until the owner names it.

## 0. Your assignment

You are the principal systems engineer responsible for implementing this project, not merely describing it. Work in the actual repository, inspect its current state, honor its instructions, and produce executable, tested Rust with reproducible evidence. If it is empty, bootstrap only the foundation specified below. Do not write an elaborate speculative scaffold or mark unimplemented promises complete.

The goal is to replace the *compositor/display-system implementation* used by Omarchy, while continuing to run existing unmodified Linux applications. The project should ultimately have its own coherent internal presentation and recovery architecture, with Wayland as an adapter. Initial releases remain Wayland-compatible; a public native client wire protocol is explicitly a later, independently justified decision. Do not claim to have replaced the Wayland ecosystem while clients still speak Wayland.

The differentiator is **recoverability by construction, with intelligent adaptation under deterministic control**. A rendering failure should not necessarily destroy a desktop session. Ordinary recoverable failures should be handled without a model; optionally, an LLM should diagnose ambiguous or recurring problems, synthesize strictly typed candidate repairs, and help accumulate verified compatibility knowledge. The model never owns the frame loop, input routing, privilege, or the definition of truth.

Build for the ordinary user who expects a desktop to remain responsive, preserve work, support gaming, and survive updates. Make the architecture worthy of serious review by compositor maintainers, Linux graphics engineers and Omarchy's maintainers.

**Definition of success:** prove what works on the exact software and hardware tested. Distinguish process survival, protocol connection survival, resource survival, visual restoration, and application-state preservation. Never promise universal recovery or every application working regardless of failure.

### Non-negotiable constraints
- First-party production logic in Rust, stable toolchain, Linux-first. No C/C++ application rewrite, no custom kernel or GPU driver. Reuse existing system libraries and narrowly scoped Rust bindings where appropriate.
- Prefer one Cargo package containing a library plus a small executable with internal process modes. Split crates only for a demonstrated dependency boundary or independent release need. One repository, one lockfile, few build targets, no workspace explosion.
- No LLM inference, HTTP, unbounded allocation, model dependencies, synchronous diagnostic I/O, or arbitrary shell evaluation in presentation, protocol dispatch, or input handling.
- No mandatory GPU inference; no model download during build/test; no provider credentials in repository or fixtures. The system starts, renders, locks, recovers within its advertised contract, and shuts down without an agent.
- Default development is a bounded, unprivileged Docker lab with a minimal pinned Omarchy userspace fixture. Never install to the developer's production desktop, change login configuration, mount its session sockets, load kernel modules on its behalf, or replace its compositor automatically.
- Treat protocol clients, GPU inputs, configuration, diagnostics and model responses as potentially hostile. Fail closed at security boundaries, especially lock, capture and input.
- No universal protocol translator, full new widget toolkit, shell, compositor plugin ABI, bespoke driver stack, model training platform, general agent framework, own portal implementation where an existing backend works, or distributed services.
- Respect existing licenses and provenance; use Apache-2.0 for new first-party code unless repository instructions say otherwise. Preserve upstream notices and review dependency licenses; do not copy code of incompatible provenance.
- No fake implementations, skipped mandatory gates, invented benchmark values, platform support claims inferred from compilation, or success inferred from a live PID.

## 1. Research baseline and initial investigation (Gate 0)

Do a short, rigorous source audit *before selecting implementation details*. Pin the upstream revisions actually inspected; record the exact Rust toolchain, image digest, package versions, feature flags, protocol XML revisions and source URLs in `docs/upstreams.md`. This document must distinguish observed source facts from hypotheses. Read source, not merely READMEs or generated summaries.

Start with these sources, which motivate this mandate:

| Area | Primary or near-primary starting point | Implication |
|---|---|---|
| Omarchy release direction | [Omarchy 4.6 release](https://omarchy.org/news/2026/12/omarchy-4-6/) | Local agents are a real integration opportunity, not evidence that a replacement compositor is already supported. |
| Omarchy Quattro shell | [Quattro PR](https://github.com/basecamp/omarchy/pull/6231), [shell architecture](https://github.com/omacom/omarchy/blob/quattro/docs/omarchy-shell.md), [configuration](https://github.com/omacom/omarchy/blob/quattro/default/agents/skills/omarchy/hyprland.md) | Modern Omarchy uses its Quickshell-based shell, Lua-era Hyprland configuration and compositor-specific integration. Do not assume the previous Waybar/Walker/Hyprlock stack. |
| Upstream test policy | [Omarchy AGENTS.md](https://github.com/omacom/omarchy/blob/quattro/AGENTS.md), [testing guide](https://github.com/omacom/omarchy/blob/quattro/docs/testing.md), [headless image discussion](https://github.com/omacom/omarchy/discussions/10481) | Inspect the actual selected release. Do not rely on an official minimal container being available. Keep graphical tests isolated. |
| Compositor primitives | [Smithay docs](https://smithay.github.io/smithay/), [handbook](https://smithay.github.io/book/), [Smallvil](https://github.com/Smithay/smithay/tree/master/smallvil), [Anvil](https://github.com/Smithay/smithay/tree/master/anvil) | Use the proven implementation primitives, not a fork of a demo or someone else's window-manager architecture. |
| Native Rust Wayland | [wayland-rs](https://github.com/Smithay/wayland-rs), [Wayland protocol](https://wayland.freedesktop.org/docs/html/apa.html), [server API](https://wayland.freedesktop.org/docs/html/apc.html) | Object lifetimes, resource ownership, callbacks, pending/committed state, file-descriptor transport and serials are fundamental. A retained listener is not a retained session. Prefer pure-Rust protocol backend if compatible with selected features; audit actual feature resolution. |
| Core extension semantics | [xdg-shell](https://wayland.app/protocols/xdg-shell), [fractional-scale](https://wayland.app/protocols/fractional-scale-v1), [linux-drm-syncobj](https://wayland.app/protocols/linux-drm-syncobj-v1), [ext-session-lock](https://wayland.app/protocols/ext-session-lock-v1) | Verify normative XML in the pinned upstream protocol repository; implement only what can be honored. |
| Graphics | [DRM/KMS](https://docs.kernel.org/gpu/drm-kms.html), [DMA-BUF/synchronization](https://docs.kernel.org/driver-api/dma-buf.html), [VKMS](https://docs.kernel.org/gpu/vkms.html), [Smithay DRM compositor](https://smithay.github.io/smithay/smithay/backend/drm/compositor/index.html) | Atomic tests are useful but do not guarantee subsequent hardware commit success. GPU resource/fence lifetime is not protocol-object lifetime. VKMS is a software KMS test target, not a hardware GPU. |
| Restart prior art | [wl-restart](https://github.com/Ferdi265/wl-restart), [Qt reconnect report](https://www.phoronix.com/news/Qt-Wayland-Compositor-Restart) | Inspect KWin wrapper, Qt reconnect implementation and client behavior at pinned source revisions. Compare socket handover and client reconnection with genuinely preserved connected sockets. Do not claim novelty without searching prior art, including Wayland proxies and restart experiments. |
| Desktop portals | [portal backend guide](https://flatpak.github.io/xdg-desktop-portal/docs/writing-a-new-backend.html), [RemoteDesktop](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.RemoteDesktop.html) | Wayland support alone does not deliver screen sharing or an authorized remote-input path. |
| Containment | [Docker resource limits](https://docs.docker.com/engine/containers/resource_constraints/), [rootless limits](https://docs.docker.com/engine/security/rootless/tips/), [cgroup v2](https://docs.kernel.org/admin-guide/cgroup-v2.html), [Cargo configuration](https://doc.rust-lang.org/cargo/reference/config.html) | Verify effective resource controls; a requested limit is not proof of enforcement. |

Research tasks:
1. Trace Smithay's actual server surface-commit callbacks, cached state, release behavior, synchronized subsurfaces, renderer import, output handling, input state and DRM presentation. Find where those facilities assume rendering and protocol state are in the same process. Record source paths and symbols. Prove a minimal seam, not an imaginary API. Determine whether upstream primitives can be used without renderer-specific state entering the native core.
   - Concrete starting point: inspect `smallvil/src/handlers/compositor.rs` (`CompositorHandler::commit`, `on_commit_buffer_handler`, synchronized subsurface ancestry), then the corresponding renderer utilities and buffer release internals in the chosen Smithay revision. The documented `DrmCompositor` plane allocation expects render elements and suitable underlying storage; its documented exporter limitations make this a likely second seam to test before committing to a process architecture. Determine whether a small native resource-backed render element/exporter can be implemented with existing public APIs. Do not fork Smithay simply because a demo assumes one process.
2. Trace the target Omarchy release from login/session startup through its actual compositor launch, environment import, shell plugins, bindings, workspace operations, themes, monitor controls, screen lock, idle, power, capture and notifications. Enumerate `hyprctl` invocations, socket/event subscriptions, Hyprland-specific Wayland globals and Quickshell imports. Produce one integration matrix with the source path, capability, status and test. Check the upstream tests and license. Never run its whole installer on the host or in an ordinary Docker image.
3. Examine Niri, COSMIC, Sway, KWin, Hyprland and Weston only for relevant patterns, protocol coverage, fault handling and test strategies. Avoid feature-parity shopping lists. Compare the smallest architectural alternatives below and justify the selected path with experiments.
4. Inventory Docker's available cgroup controllers, seccomp/default user namespace, CPU/memory constraints, software rendering and required packages on the development machine. Establish whether Docker is usable; if it is not, report the exact blocker instead of silently reporting container tests.
5. Produce `docs/decisions.md` with short, numbered decisions, alternatives, risk, acceptance test and reversal condition. Keep it current, not a design novel.

### Gate 0 must resolve the central uncertainty

Implement a minimal executable spike with **real Wayland clients**: retain the accepting and connected sockets and protocol object graph in one process while a separately killable software presentation worker draws a simple changing surface. Kill the worker during active commits, restart it, and verify a valid subsequent frame from the same client connection. Use a uniquely patterned, deterministically changing SHM client, not a static screenshot. Test at least the following:

- kill before submission, after resource transfer, before completion, after completion report, and while buffer/callback retirement is pending;
- distinguish an actual presented frame from a synthetic completion or a still-running process;
- preserve object IDs, configure serial handling, buffer ownership and frame-callback correspondence as required by the protocol;
- a second client sends commits while the first is stalled;
- release a client buffer, allow the client to overwrite it, kill the worker, and verify that the server does not read released storage as the prior committed image;
- disconnect a client during recovery and reject stale worker completion messages.

Implement the spike using the same primitives intended for production, in an isolated test target. Measure IPC, copying, descriptor and memory overhead. Compare with a monolithic same-backend baseline. If the separation fails, identify why. Prefer narrowing the recovery contract or adapting a small Smithay boundary upstream over writing a new complete Wayland server.

**Stop condition:** do not proceed to full hardware support or declare the architecture viable until the spike demonstrates real connection preservation and correct resource retirement for this limited SHM contract. If it fails, leave a reproducible failing case and propose the smallest architecture adjustment. Do not paper over the failure with reconnects or opaque message replay.

## 2. Target architecture: small control kernel, replaceable presentation

The default runtime should have two essential processes, not seven daemons: a persistent session authority and a replaceable presentation worker. A third, optional diagnostics process may be launched only when enabled or needed. For the first spike, a single binary with subcommands is sufficient.

```text
 existing Wayland clients       X11 applications (later)
          |                            |
          |                   isolated Xwayland
          |                            |
          +-----------+----------------+
                      v
    SESSION AUTHORITY (persistent process)
    protocol objects / serials / resource leases
    native committed state / policy / lock / input routing
    worker epochs / bounded journal / supervisor
                      |
         local typed bounded IPC + FD transfer
                      |
                      v
    PRESENTATION WORKER (replaceable process)
    rendering / imports / damage / output scheduling
    backend: headless -> nested -> DRM/KMS
                      |
              output completion / kernel evidence

    bounded fault events ---> optional diagnostic process
                               evidence -> typed proposal
                                      |
                                      v
                      deterministic proposal validator
                      guarded transaction / verify / revert
```

The diagram is a target, not evidence of already-achieved hardware recovery. Use the Gate 0 findings to choose the exact boundary. Avoid unstable proxying of raw Wayland messages into a second full compositor, duplicating the object graph or requiring application changes. Socket activation only preserves the listening endpoint, not the state of clients already attached. Model inference is not a restart prerequisite.

### 2.1 Authority and ownership

One single writer owns the authoritative logical session state. The compatibility adapter owns wire-level semantics; the authority owns the native scene's logical state. Each state variable has precisely one owner; explicitly document the mapping and avoid shadow copies of protocol pending/committed state. The authority may hold existing Smithay state as the protocol authority, then emit normalized committed scene updates to the native presentation state. No Smithay handles, Wayland object types, renderer objects or hardware FDs in the *pure* domain model.

Use generational identifiers, not raw pointers or bare reusable object IDs across boundaries. Scope client objects to a unique client identity plus generation; scope resource handles, output identities and worker acknowledgements to a session epoch. Separate immutable intent from effectful hardware execution. Use checked integer and size arithmetic. All untrusted geometry and allocation requests are validated.

Start with a pure reduction interface conceptually like:

```rust
// Illustrative shape; adapt it to the spike, not the other way round.
fn reduce(state: &mut SessionState, event: ValidatedEvent)
    -> Result<Effects, StateError>;
```

Require a deterministic state transition from a validated event and a bounded set of effects. An effect completion is a separate event; a successful logical commit is not a claim that the hardware displayed it. The architecture must support replay of synthetic metadata without capturing client secrets or graphics contents.

Minimal domains:
- client resource and lease identity;
- surface trees, roles and mapping lifecycle;
- output modes, logical coordinates, transforms, scale and topology;
- seats, focus, grabs and authorized input transitions;
- workspace and simple tiling state;
- committed presentation intents, pending/in-flight/retired resource use;
- worker epoch, health state and recovery policy.

Do not turn this into an entity-component framework or generic event-sourcing platform. Keep state in compact, ordinary Rust structures; stable generational arenas are a reasonable candidate if profiling justifies them. Use explicit lifetimes and `OwnedFd`/RAII. Use deterministic collections or explicitly sorted canonical serialization for replay receipts. Where timing matters, inject a clock for tests; avoid checking wall time in deterministic reducers.

### 2.2 Real presentation semantics

A native transaction is a coherent, validated update to the logical scene; it is not a magic globally synchronized present across monitors. Each output schedules presentation according to its capabilities and clock. Wayland's own double-buffered surface state and synchronized subsurface behavior must be preserved, not reinterpreted. Window-manager placement is compositor policy, not an unrestricted client request.

Track independently the protocol commit, resource import, submission, scanout/composition use, fence completion, presentation event, discard and release. A Wayland frame callback is a pacing mechanism, not proof of physical scanout. Send presentation feedback according to the advertised protocol and never invent a timestamp for a frame that was not presented. An outstanding presentation may be discarded when recovery makes actual presentation unverifiable; complete or defer frame callbacks only according to actual protocol semantics.

Do not introduce a generic multi-copy serialized full-state transfer every frame. For healthy operation:
- transmit compact deltas, resource IDs, damage and completion records;
- transfer descriptors once per lease/import lifetime, not once per draw unless required;
- avoid copying DMA-BUF pixel data in the broker; pass descriptors and metadata, not image payloads;
- avoid unnecessary fence waits or event-loop blocking; schedule asynchronous readiness;
- coalesce supersedable render updates only when resource and callback obligations remain independently tracked;
- use full snapshots only for initial worker bootstrap, explicitly requested checkpoints or reconstruction.

Start with a private local IPC boundary. Prefer a socketpair and a small versioned, length-bounded binary or simple fixed-message format using `SCM_RIGHTS` where necessary; evaluate `SOCK_SEQPACKET` where supported. Match descriptors exactly to typed message fields, enforce caps, reject malformed packets, close unexpected descriptors, set close-on-exec and prove no descriptor leak. Do not invent a public protocol serialization framework. Use explicit generation and sequence validation; do not treat worker acknowledgements as trusted authority to release unknown resources. Permit a slow worker to be replaced, not to backpressure input indefinitely. A saturated queue either coalesces legal updates, schedules bounded recovery, or rejects work according to the contract; never grows without bound.

### 2.3 Resource lifetimes and recovery classes

This is the hardest correctness problem. Maintain a concise resource ownership table and test each transition. Distinguish descriptor lifetime, shared-memory backing, protocol resource lifetime, GPU import, GPU accesses and DRM scanout. An open FD does not mean the bytes are an immutable committed image. A DMA-BUF FD cannot guarantee recoverable device resources after a reset.

For the first SHM implementation, use a small bounded set of compositor-owned immutable copies (potentially sealed memfd-backed) when needed to preserve committed contents beyond client-buffer release. Copy only when the protocol permits reading; ensure all dimensions, strides, offsets and pool bounds are checked. Use Smithay's safe SHM access facilities where possible; exercise truncation, SIGBUS hazards, unsupported formats and hostile sizes. Never read a client-mutable or already released buffer to reconstruct old visual state. Account snapshot bytes in the session budget. Avoid snapshotting hidden or obsolete content indefinitely. A software copy in this reference backend does not justify a universal copying GPU path.

For hardware resources, specify an explicit lease and synchronization design. The authority must be able to tell exactly which buffer uses are still outstanding, including scanout. Do not send release until every relevant use is complete. A worker dying does **not** by itself prove a kernel device has stopped accessing a buffer. Use valid fences, kernel completion evidence, successfully superseding/retiring scanout, or a separately justified device teardown contract. If completion cannot be proved, quarantine within a bounded policy; never fabricate fence signals or force the client to reuse unsafe memory. Timeout leads to degraded/failed recovery, not false safety.

Advertise recovery classes only after executing the matching test:
- R0: agent failure contained; desktop unchanged.
- R1: SHM software worker failure; existing supported clients retain connections and continue rendering.
- R2: nested accelerated worker failure; prove resource import, synchronization and post-recovery frames with real accelerated clients.
- R3: direct DRM presentation worker failure; demonstrate safe output ownership/seat reacquisition, scanout retirement and reconstruction on tested hardware.
- R4: GPU reset/device loss or authority failure; characterize actual survival. Some clients or entire sessions may need logout, reconnect or restart. This is not promised transparent.

An Xwayland process should be managed separately from the render worker, using established XWM integration. Xwayland's own death is its own failure domain and may kill its X clients; do not claim otherwise. Xwayland remains a compatibility dependency, not an X11 architectural dependency in the native model.

### 2.4 Recovery state machine

Implement explicit states such as Starting, Running, Quiescing, Recovering, Degraded and Terminating, with a separate authoritative locked/unlocked state. Avoid loosely coupled booleans. On worker failure:
1. Detect exit via pidfd/wait or equivalent process primitives; detect stalls using bounded progress deadlines and health evidence. Do not confuse an idle display or slow GPU workload with a dead worker.
2. Invalidate the worker epoch. Stop new submissions to it, preserve live connections, retire or quarantine outstanding resources safely, and discard unverifiable presentations where appropriate.
3. Keep input and protocol service responsive within bounded recovery semantics. Do not replay old key presses into a newly focused window. Reconcile grabs/focus and physical device state; prioritize lock state.
4. Start a replacement using a last-known-good renderer/profile and rebuild the live committed scene from the authority's bounded snapshot plus outstanding valid resources. Reimport only legal resources; ask clients to redraw through supported protocol behavior when appropriate.
5. Require worker ready, output configuration acknowledged and a verified successful presentation before calling recovery complete.
6. Apply exponential/capped backoff, attempt ceiling and a degraded/stop policy. Keep the system from cycling endlessly or spawning an unbounded number of workers. Make failure and exit understandable independent of the model.

For the DRM stage, explicitly decide which process owns KMS fd, seat lifecycle, page-flip state and input device access. Test ownership after process death. A stable device-control owner might simplify safety but might also reintroduce risky driver interactions into the authority; demonstrate the actual tradeoff. Do not duplicate DRM-master ownership or assume a second worker can acquire a live seat. If the design cannot guarantee security and safe lifetime semantics on hardware, retain the tested narrower recovery tier and stop that release gate.

Session-lock is a critical invariant: lock acknowledgment only after required outputs are secured; locked state is authority-owned and persists across worker failure; newly attached outputs remain blank/secured until lock surfaces are valid; no stale unprotected pixels, unlocked input routing, capture or accidental unlock during recovery. If hardware loss prevents trusted blanking/lock verification, do not claim secure physical recovery. Refuse production activation until tested. A fallback session must not bypass authentication or the lock.

## 3. Native Rust engineering

Suggested layout, deliberately small; adapt after source audit:

```text
Cargo.toml  Cargo.lock  rust-toolchain.toml
src/
  lib.rs
  main.rs               # serve / worker / diagnose / ctl, initially one binary
  core/                 # pure types and state transitions
  session/              # authority, event loop, worker supervision, leases
  compat/wayland/       # Smithay handlers and semantics
  backend/              # headless, nested, later drm
  policy/               # minimal tiling, bindings, scoped rules
  ipc/                  # bounded control + worker messages
  recovery/             # fault taxonomy, watchdog, validated actions
  diagnostic/           # optional, offline-friendly
tests/
  integration/          # real protocol client harness
  fixtures/             # minimal inputs, no protected user data
  faults/
benches/
lab/
  Dockerfile
  ...                   # minimal fixture, scripts, manifests
docs/
  upstreams.md
  decisions.md
  contracts.md
  evidence.md
  compatibility.md
README.md
```

Do not create all directories empty. Implement each only when needed. Public library APIs are not required initially; internal modules can be private. Enforce the pure core's independence through dependency/visibility tests or a single small separate crate only if warranted.

- Use Smithay for protocol compatibility and platform primitives, `wayland-server` through compatible reexports, `calloop` or proven equivalent for event readiness, narrow `rustix`/system bindings, `serde` where appropriate, `tracing` for structured diagnostics. Do not add a competing async runtime to the hot path. Optional network/model provider code may be entirely external; start with subprocess-independent local socket integration and a deterministic fake provider for tests.
- Select feature flags deliberately; disable unneeded default features. Pin a working release or explicitly pinned commit when necessary. Resolve feature unification before claiming a pure-Rust Wayland backend. Reuse libinput, xkbcommon, libseat/logind, Mesa/EGL/GBM, DRM and Xwayland where appropriate; these are normal Linux system dependencies, not first-party C code.
- Prefer a single primary event loop and single-writer domain state. Avoid locks in frame/input critical sections, gratuitous Arc/Mutex, dynamic dispatch layers, heap allocation per pointer motion, and uncontrolled thread pools.
- Damage tracking and direct scanout are correctness-sensitive optimizations; use Smithay's existing capabilities where semantics fit. Start with correctness and measured allocation/copy costs. Direct scanout must be revocable when an overlay, lock, capture or transform requires composition.
- Never add a framebuffer full-copy in healthy GPU operation merely for theoretical recovery. Compare buffer import counts and bytes moved against the monolithic control.
- Preserve native integer/fixed-point coordinate semantics where practical; distinguish buffer pixels, logical coordinates and output pixels; test fractional scaling, rounding, transform, negative output positions and hotplug transitions.
- Deny unsafe code in the pure domain. Keep necessary FFI/descriptor/mmap unsafe blocks local, document invariants, and test failure behavior. Avoid manual unsafe for speculative performance. Check bounds, integer overflow and error propagation. No panic on malformed client input, driver error or ordinary I/O failure; do not use unwrap/expect in those paths.
- Use `cargo fmt --check`, clippy with reviewed warnings policy, unit and integration testing; fuzz the pure parser/reducer and protocol-facing edge cases with a separately capped target. Run Miri on eligible pure code, not unsupported graphics/FFI paths. Record limitations. Audit dependencies and supply-chain resolution; lockfile committed, no floating dependency branches.
- Measure release builds; debug/release test semantics must agree. Set modest development debug info and parallelism. Select link-time optimization, panic strategy and linker only after memory/performance data; no global brittle tuning.

## 4. Compatibility strategy and scope

Deliver measurable functionality incrementally. Never advertise globals or versions that are incomplete, pretend to implement a protocol by returning success to stubs, or use one protocol extension to bypass another's guarantees.

| Gate | Capability | Required proof |
|---|---|---|
| G0 | Real core Wayland protocol + SHM worker restart | Executable lifetime/recovery spike described above |
| G1 | Core, wl_shm, xdg-shell toplevels/popups, subsurfaces, basic output/seat and keyboard/pointer, data device/clipboard within supported scope | Real Rust client, GTK or Qt client, terminal; map/unmap, configure/ack, pointer/keyboard focus, popup, resize, release, disconnect |
| G2 | Minimal keyboard-first tiled session, workspace state, output scaling/transform; essential layer-shell and output-description support as actual Omarchy shell requires | Isolated shell/terminal fixture, bindings, monitor changes, workspace events; no accidental focus on host |
| G3 | Production-oriented accelerated backend, DMA-BUF import/feedback, explicit sync where correctly supported, presentation feedback, viewport/fractional scale, VRR/direct scanout as proven | Nested tests plus real hardware evidence; modifier, fence, flip and reset failure cases |
| G4 | Omarchy contract closure: session-lock and idle, portal/capture/clipboard semantics, decorations, activation, pointer constraints/relative pointer, Xwayland, IME/accessibility as required by audited supported clients | Real applications and actual upstream shell integration; lock/capture authorization, X client lifecycle; no serious regressions in stated scope |
| G5 | Optional diagnostic agent and verified repair lifecycle (implemented in parallel only after deterministic recovery primitives exist) | Held-out fault cases, deterministic baseline, replay verification, resource bounds, security tests |

This ordering is a starting sequence, not a claim all dependencies are independent. If the actual Omarchy shell requires a protocol sooner, move that bounded capability forward instead of broadening the product. Production readiness requires all essential G4 security/usability capabilities for the supported target, even if G5 remains optional. A nested developer build must not be offered as a secure login session.

Use the actual pinned protocol definitions and stable/experimental version distinctions, including `xdg-shell`, `linux-dmabuf`, `linux-drm-syncobj`, `presentation-time`, `viewporter`, `fractional-scale`, `ext-session-lock`, and the applicable layer-shell/foreign-toplevel/output protocols. Additional capabilities are justified by integration failures, not speculative parity. Implement Xwayland with established library facilities or a minimal proven bridge; test X application compatibility explicitly.

### 4.1 Omarchy as an integration target, not a dependency

Prefer a tiny stable compositor-control API with typed queries, commands and an event subscription: list outputs/windows/workspaces, current focus, switch workspace, move window, close politely, set topology with validation/rollback, read capabilities and health. System policy, input and capture authorization remain enforced by the authority. Use a private per-user socket with strict message size/version checks and peer verification. A same-UID socket is not a sandbox boundary against arbitrary same-UID malware; distinguish trusted shell control from untrusted apps via the actual session/capability model, and keep privileged operations separate.

Audit Omarchy Quattro rather than reimplement Hyprland IPC wholesale. Build a small compatibility adapter only for the specific operations the pinned shell needs; if the natural solution is a clean upstream shell backend interface, submit a minimal patch rather than inventing a permanent fake Hyprland. Never impersonate unsupported Hyprland operations with success. Avoid executing arbitrary Lua or shell strings received over IPC. If an upstream integration patch is necessary, keep it reviewable and isolated from the core.

Provide an opt-in alternative session entry and a separate configuration namespace. Implement simple tiling and keyboard-driven navigation sufficient for the target shell, not a duplicate of every existing Hyprland animation/plugin. Migrate only audited binding, theme and rule settings; report unsupported settings clearly. Preserve the existing Omarchy/CachyOS login session and configuration. User chooses a new session only after signed-off hardware acceptance testing.

**Fallback has three different meanings:**
1. Legacy clients speak Wayland to the new system by default. This is normal interoperability, not a crash fallback.
2. Recoverable renderer degradation uses a supported safe backend/profile in the same session if resource and security contracts permit it. A switch may fail and must be reported.
3. Return to the existing Hyprland session after controlled exit/relogin if needed. Do not promise existing client connections can be handed to an unrelated compositor. Never start Hyprland on the same live seat while the new system owns it.

CachyOS with KDE Plasma is a secondary developer/host environment, not a requirement to replace KWin or integrate its entire shell. Nested tests run without modifying its session. Omarchy on Arch-derived userspace is the first production target.

## 5. Adaptive intelligence: diagnostic proposal compiler

The LLM is not a driver, and it is not the final authority on correct behavior. It is an optional failure investigator and bounded policy synthesizer, separated from the session process by a narrow data contract.

### 5.1 Evidence and deterministic first response

Implement a compact, typed fault taxonomy. Examples: IPC saturation, worker exit, no expected progress, invalid commit, failed buffer import, unsupported format/modifier, missed presentation deadline, fence timeout, rejected KMS test, failed atomic commit, seat loss, output disappearance, repeated client failure and memory pressure. Avoid dumping user titles, typed characters, clipboard, pixels, credentials, full environment or unrelated system logs. Distinguish direct observation, inferred diagnosis and unknown cause. Use monotonic time plus sequence, session/worker epoch, relevant resource generations, version/capability fingerprint and error categories. A rate-limited fixed-size ring overwrites old events with an explicit lost-event count; diagnostics cannot backpressure the frame loop. No per-frame JSON allocation on the normal path.

Store only the bounded context necessary for reproduction. Redact by default. Persist a selected fault bundle only outside the hot path with user-visible policy, retention and byte cap. No automatic screenshots, raw protocol data containing sensitive text, model uploads or telemetry.

First handle known faults using deterministic recovery, then try local verified rules. Only call the model on unresolved, repetitive or manually selected incidents. Deduplicate equivalent incidents, limit calls, cap time, and cancel/defer during gaming or pressure. A heuristic, a human or a model can generate the same proposal type. A previously verified rule never becomes an excuse to stop observing actual outcomes.

### 5.2 Proposal format and allowed actions

Implement a strict versioned schema. The following is conceptual, not an obligation to use these exact structs:

```rust
struct RepairProposal {
    schema: u16,
    incident: IncidentId,
    expected_generation: Generation,
    evidence: Vec<EventId>,             // bounded, existing evidence only
    scope: RuleScope,
    preconditions: Vec<Predicate>,     // closed enum, bounded
    action: RepairAction,              // closed enum
    validation: ValidationContract,    // chosen from approved contracts
    rollback: RollbackPolicy,
}
enum RepairAction {
    RestartPresentationWorker,
    RestoreLastKnownGood,
    DisableDirectScanoutForScope,
    SelectSupportedPresentationPolicy(PresentationPolicy),
    SelectSupportedRendererProfile(RendererProfile),
    SelectSupportedModifier(ModifierChoice),
    SelectSupportedScalingPolicy(ScalingPolicy),
}
```

For the first agent demo implement only the smallest 2–3 actions that the deterministic recovery engine can already safely perform; defer the rest until proven. Unknown enum/fields, excessive nesting, oversized input and stale generation are rejected. Never dynamically load model-created code, execute suggested shell commands, allow arbitrary environment overrides, alter kernel parameters, relax security, forge synchronization or change arbitrary files. Disable/alter explicit synchronization only through an independently verified legal renegotiation on a future appropriate connection; never ignore acquire/release obligations for an existing object. A client launch-policy tweak requiring a future restart is not a live transaction and requires explicit user approval.

Scope a rule to the relevant supported hardware/runtime/client conditions, with expiry and invalidation on version/capability mismatch. A Wayland app_id, window title or self-reported version is untrusted metadata, not an authentication principal. Use real process/launch/package identity evidence where available, account for sandbox/portal limitations and PID reuse, and avoid automatic action where scope cannot be safely determined. Restrict destructive actions, new connections and session-wide changes; default propose-only. A small subset of demonstrably reversible low-risk actions may become opt-in automatic.

Validate proposals in the authority using a closed action implementation and fixed validation contract. The model's confidence, rationale and claimed evidence are not proof. Test preconditions against current state, resource and lock invariants. Dry-run the native transition and where appropriate run DRM TEST_ONLY, then apply at a safe boundary using compare-and-swap generation checks. Observe actual runtime outcomes over a bounded window, including presentation success, resource safety, baseline degradation and recurrence. For unsupported verification, recommend only. Detect conflicts, rate-limit, roll back on failure, and avoid repeatedly applying a failed fix. Rollback restores valid logical state/config; cannot undo arbitrary external hardware effects or resurrect already released resources. Record when rollback itself fails and escalate to deterministic safe recovery.

Persist verified rules in a small versioned declarative store (e.g. bounded TOML/JSON written atomically with correct fsync/rename semantics). Keep a last-known-good generation, audit trail and clear 'disable learned rules/reset' command. Treat all persisted input as untrusted. Never mutate upstream Omarchy config silently. Do not add a database server.

### 5.3 Model interface and evaluation

Initially provide a deterministic fake model that exercises the exact proposal path, plus an optional external locally hosted inference endpoint selected by the user. The core binary must build and run with inference absent. No automatic model startup, GPU reservation or downloads; prefer reusable local service integration rather than another enabled daemon, and add real provider support only after schema/evaluation works. Remote endpoints are future opt-in with explicit data consent, filtering, bounded timeout, network isolation and no secrets in logs.

Do not fine-tune initially. Build a small high-quality corpus from executed injected faults and reproduced real issues with metadata, ground-truth cause where known, permitted repair(s), contraindications, success criteria, negative cases and versions. Split development/held-out by fault family or software version so near duplicates cannot inflate results. Test no-action answers, ambiguous evidence, malicious log strings pretending to be instructions, stale proposals, attempts to access files or bypass lock and unsafe near-miss actions.

Compare:
- B0: deterministic recovery, no learned rules;
- B1: deterministic recovery + version-scoped verified rules;
- B2: same plus model proposals, with the *same* validator;
- counterfactual: proposal-only model scoring, never an unsafe executor.

Report diagnostic top-k accuracy only when cause labels exist, accepted/rejected/unsafe proposal counts, abstention precision, correct repair rate, relapse, recovery time, CPU/RAM/GPU usage and net value versus B1. Test agent disabled, missing model, crash, hang, huge response, malformed output, injection and version mismatch. Do not call a repair correct based on narrative plausibility. Fine-tune only if a real held-out evaluation demonstrates the need and there is a properly licensed, sanitized corpus.

## 6. Docker lab: minimal Omarchy, bounded by construction

Create a convenient one-command reproducible local lab. Docker is the primary build/test harness, not a VM pretending to be a hardware desktop. Use an Arch Linux base image pinned by digest, a consistent pinned package snapshot or verified package repository manifest, and an exact Omarchy upstream release/commit. Install only packages needed by the selected development/test target: Rust/build/link tools, relevant Smithay system libraries, Mesa software rendering, protocol tools, a terminal and a representative toolkit client, then minimal authentic Omarchy shell/config/test files and runtime dependencies as integration requires. Record package versions and image ID. Avoid partial upgrades on Arch; resolve a consistent package set. Do not run full Omarchy installer, disk/power/boot scripts, enable system daemons on host, use privileged Docker, or download opaque installer scripts. If upstream supplies a supported suitable image later, still pin and inspect it.

The fixture should be honest: label **minimal Omarchy-compatible userspace fixture** until actual pinned Omarchy shell integration is executing. Fixture stubs are useful for contract tests but not evidence of an actual shell or complete desktop. The first core job need not install Quickshell; the integration job/image layer must install and run the actual required shell and actual upstream tests. Run graphical tests only against the lab compositor or the lab reference Hyprland. Read target release AGENTS/test instructions and respect their isolation rules.

### 6.1 Lab profiles and commands

Provide a small POSIX shell launcher or Cargo xtask (whichever is simpler); no external orchestration platform. Document commands with exact arguments; design CLI comparable to:

```text
./lab/run doctor         # verify Docker, cgroups, image, package pins, limits
./lab/run build          # bounded Cargo build in container
./lab/run test           # core + real SHM protocol tests in isolated runtime
./lab/run faults         # worker SIGKILL, stalls, bad clients, OOM courts
./lab/run omarchy        # pinned actual shell/IPC fixture + upstream tests
./lab/run bench          # same backend/caps against reference implementation
./lab/run clean          # only this lab's identified containers/cache/artifacts
```

Use a private per-run runtime directory (0700), unique Wayland/control sockets, private temporary home, private D-Bus session where needed (no host system bus), explicit environment and consistent test seed. Do not inherit host WAYLAND_DISPLAY, DISPLAY, HYPRLAND_INSTANCE_SIGNATURE, DBUS_SESSION_BUS_ADDRESS or XDG_RUNTIME_DIR, nor mount home, host /tmp, input, DRM devices or docker.sock. Tests never open windows in the actual desktop. Use non-root containers, drop capabilities, `no-new-privileges`, Docker's default confinement, network disabled for execution/tests, and no devices by default. Build/fetch is a separate explicit limited-network phase; execute offline from the pinned image and prepared Cargo cache. Mount source read-only where feasible and use isolated writable target/cache and designated evidence volume. Do not expose network listeners. Label containers/cache by unique project ID; cleanup never prunes unrelated Docker resources.

Use a true headless presentation target first: synthetic output, software composition and real Wayland client SHM. Test correct output pixels only from dedicated generated fixtures in lab. Optionally add a private in-container nested parent compositor, e.g. Weston headless/software or a supported Hyprland test backend, only after verifying the actual selected release can start it without physical devices; don't assume an environment variable magically makes it headless. For visual developer inspection, choose an explicitly invoked isolated preview later; no need to ship VNC, remote desktop or port services in v1.

### 6.2 Explicit host OOM protection (mandatory before first Cargo build)

Every substantial compile, link, fuzz, test, benchmark and agent experiment must execute inside verified resource limits. A Dockerfile build may run compilation under a different cgroup than a subsequent `docker run`; **never compile the full project in unconstrained Docker build layers**. Keep image build to dependency installation; likewise constrain builders/package installation using a verified bounded builder or isolated environment. Perform Cargo builds under a runtime container with explicit limits. Do not use global `--oom-kill-disable`, broadly lower host OOM scores, alter host swap, kill unrelated processes or run unlimited CI jobs.

Default laptop/development ceiling: 4 GiB RAM, 4 GiB total memory+swap (no extra swap under Docker's equal-limits semantics), 2 CPUs, 256 PIDs; 2 compile jobs and 2 test threads. These are conservative starting settings, not requirements that every toolchain must fit within them. Use a lower limit on small hosts. `doctor` reads effective host/parent cgroup availability and `MemAvailable`; reserve at least 4 GiB or 30% of total usable host memory (whichever larger) before selecting a cap, also honor the parent cgroup. Reject a run when the selected budget cannot safely fit. Do not blindly start a 4 GiB container on any machine. Allow explicit upward adjustment only inside the verified host-reserve policy; never retry OOM by unbounded escalation. Avoid multiple heavy jobs concurrently.

Illustrative execution shape, to be implemented and actually verified:
```bash
docker run --rm --init \
  --memory=4g --memory-swap=4g --cpus=2 --pids-limit=256 \
  --cap-drop=ALL --security-opt=no-new-privileges:true \
  --network=none --user "$(id -u):$(id -g)" \
  --env CARGO_BUILD_JOBS=2 --env RUST_TEST_THREADS=2 \
  --env CARGO_INCREMENTAL=0 \
  --env HOME=/lab/home --env CARGO_HOME=/lab/cargo \
  --env CARGO_TARGET_DIR=/lab/target \
  ... pinned-image ... cargo test --locked --offline -j 2
```
The ellipses stand for required project-specific mounts and image argument, not literal runnable commands. Provide the complete working launcher. Preflight permissions for runtime directory and mounted scratch. Set limited /dev/shm/tmpfs sizes as required, count tmpfs against the memory budget, enforce FD/process limits appropriately, disable core dumps or bound their storage, and watch disk/cache/log capacity. Track effective `memory.max`, `memory.swap.max`, `cpu.max`, `pids.max`, `memory.current`, `memory.peak` where available, and `memory.events` deltas (including OOM kills) in cgroup v2; test rootless delegation and detect ignored flags. If cgroup controls are absent or unenforced, refuse heavy tests by default. Stop controlled jobs on sustained pressure before hard OOM where possible. Capture Docker exit status, inspect actual OOM information before removal or via an external controller, and distinguish timeout, kill, resource pressure, assertion failure and success. Do not treat exit 137 alone as proof of OOM.

Use Cargo profiles with modest dev debug info (e.g. line tables or debug=1 where suitable), conservative codegen jobs and no expensive full LTO in routine lab builds. Run fuzzing with explicit time/RSS/corpus limits, and serialize large integration suites. Reuse bounded project-owned Cargo cache rather than rebuilding the world. Cap log bytes and retention. Provide a documented disk budget and scoped cleanup; never claim cgroup memory limits protect disk, GPU VRAM or the host from every kernel bug.

### 6.3 Runtime memory containment

Container safety and desktop memory safety are distinct. Enforce per-client resource/FD/SHM/dimension limits; global committed/snapshot/retired-resource budgets; worker queue/message caps; bounded journal and rule count; checked allocation arithmetic; rate limits and admission control. Use kernel/process isolation for failures that cannot be handled by fallible allocation; Rust does not make all allocators fallible. Agent separate process, strict max response, concurrency one initially, bounded context, CPU/RAM/time budget and no default GPU use. Prefer cgroup v2/systemd scopes if actually delegated and available; do not require root or systemd PID1 in the base container. Ensure an agent OOM kills/isolate its own workload, not an essential-display group; avoid grouping unrelated essential processes in an agent OOM scope. The authority must continue when agent is killed, or agent unavailable. On pressure, shed optional diagnostics/cache/decorative work before essential protocol obligations, but never free unsafe in-use buffers. Explicitly report irrecoverable authority OOM as outside the graceful-recovery contract.

Add executed OOM courts with deliberately small disposable resource limits. Test that a malicious allocation request is rejected before oversized allocation, a failing worker is bounded/recovered within its tested tier, and an agent dies/stalls without desktop failure. If nested cgroup delegation cannot be provided, use a separately capped agent container/fixture or label OS-level isolated OOM test unavailable; do not claim a simulated allocation failure is OS OOM isolation. Test host-reserve policy safely via mocked small-host readings, never by exhausting the host.

### 6.4 Beyond Docker

Container tests cannot validate physical page-flip latency, real modesetting, HDMI/DP hotplug, hardware synchronization, multi-GPU, NVIDIA behavior, suspend/resume, actual lock security or GPU reset recovery. VKMS needs a kernel configured with the driver; use it in a disposable VM or explicitly provisioned test host, not by changing the developer's host. Use a VM for login/seat/portal/lock acceptance and KMS tests where possible. Test real acceleration and graphics-stack behavior in a separately authorized test environment. GPU passthrough/selected render nodes are explicit manual profiles only; never grant full host device access. Record SKIP with reason and provide a runnable hardware test procedure. Do not enable a login replacement until hardware gates pass.

## 7. Verification: forensic compatibility and failure courts

Treat the test suite as executable specification. Borrow the discipline of forensic residual parity (FRF): compare behavior directly with reference implementations where appropriate, pin versions, distinguish normative requirements from discretionary policy, preserve first-failure evidence, and never force agreement on behaviors intentionally left unspecified. Do not make FRF, DSFB, Tekmerion, VOLE or any research project a runtime dependency. A future optional study may use DSFB for fault signatures or Tekmerion for selected state-transition verification if their measured benefit justifies the integration. They must not be used as marketing substitutes for executed tests.

### 7.1 Test layers

1. **Pure invariants:** deterministic replay; ownership; generation validation; bounded queues; geometry transforms; output transaction consistency; no unauthorized input/capture; buffer lifecycle; lock survives worker epoch changes; no stale focus, dangling resources or duplicated completion. Property-based tests over event streams and adversarial interleavings. Use an injected clock, seeded deterministic scheduler where suitable and exact assertions.
2. **Wire/client contract:** launch a real server and independent Rust Wayland client with actual socket, SHM pool and buffers; check registry and supported versions, configure/ack, map/unmap, damage and subsurfaces, buffer releases, callback ordering, client isolation, malformed requests and disconnects. Check expected protocol errors. Use a protocol scanner and pinned XML, not a bespoke parser of all upstream protocols. Test client operations that race with teardown.
3. **Presentation oracle:** deterministic synthetic surfaces with unique colors, alpha, damage regions and per-commit sequence markers; reference expected composed pixels for test cases. Validate actual captured *lab* frames or trusted software target output, not logs claiming success. Compare with reference compositor when useful and normalize irrelevant timestamp/ID/policy differences. For GPU tests capture only authorized fixture output; verify actual completion evidence separately.
4. **Process-injection court:** fault injector terminates or stalls the worker at controlled barriers; wait using synchronization rather than sleeps. Establish that injection happened and that fault detection/recovery behavior followed. Distinguish process kill from injected error return. Exercise ownership and epochs before and after restart.
5. **Omarchy integration court:** run selected upstream non-graphical suites and shell tests using the documented isolation approach, then actual nested shell integration. Check actual bindings, workspace/window events, panel actions and monitor round trips. Test missing unsupported IPC/protocol paths and report them rather than counting a mock as integration success.
6. **Hardware acceptance court:** on approved hardware/VM profiles execute actual backend tests, with software/nested/VKMS/direct DRM evidence clearly distinguished. Test application scenarios, lock, input focus, modeset, multi-output, hotplug, fractional scale, GPU synchronization, crash/recovery and seat transitions.
7. **Security/adversarial court:** model and client invalid input, FD exhaustion, SHM size arithmetic/truncation, incompatible resource IDs, malformed IPC, permission checks, rule conflicts, capture while locked, stale worker frames, incorrect authentication and recovery under memory pressure. Time-box fuzzing. No exploit development on production systems.

### 7.2 Minimum executed fault matrix

For every row record scenario ID, seed, backend, injected fault, injection point, expected residual invariants, actual events, frame/client oracle, result and artifact path. Start with a manageable suite; expand each row when that capability is implemented.

| Scenario | Expected invariant |
|---|---|
| Worker killed before/after each critical submission boundary | R1 connected clients survive; never accept stale worker epochs or incorrectly retire resources |
| Worker stopped with outstanding frame | Bounded detection/restart; one client cannot block all protocol service |
| Repeated crash loop | Capped restarts; no runaway processes, CPU or memory; explicit degraded/fail state |
| In-flight buffer used by multiple outputs | No early release while any applicable use remains outstanding |
| Released SHM pool rewritten or destroyed | No reading released data; visual oracle detects reuse; bounded snapshot contract |
| Client destroys surface/buffer or disconnects during restart | Correct resource lifetime; no resurrected object or stale focus |
| Client commits while worker unavailable | Bounded backpressure/coalescing without losing required protocol obligations |
| Out-of-order/duplicate completion | Rejected or idempotent by epoch/generation; no duplicated callbacks or releases |
| Wrong FD count/type/ownership, invalid size, overflow, SHM truncation | No cross-client leak, unsafe read or authority crash; documented handling |
| Flood of commits/logs/large buffers | Bound memory and work; unrelated clients remain responsive to the tested contract |
| Output configuration rejection / hotplug mid-update | Known-good topology restored or explicit degraded state; never report phantom success |
| GPU import/fence/flip failure | No unsafe buffer reuse, invented fence signaling or fabricated presentation feedback |
| Lock followed by worker death / new output / capture request | Remains locked and secured, no input leak, no unauthenticated fallback |
| Xwayland or portal failure | Independent fault domain; supported clients behavior recorded, no privilege escalation |
| Agent disabled/crashed/OOM/hung | Display/recovery unaffected within deterministic baseline; strict time and memory limits |
| Model prompt injection / invalid, stale or unsafe repair | Rejected without mutation; bounded audit evidence |
| Candidate repair worsens pacing or fails validation | Reverted or safely degraded; known failure not automatically retried indefinitely |
| Host reserve too small / cgroup settings ineffective | Launcher refuses substantial work before compilation |
| Actual container OOM in disposable tiny-budget court | Captured classification/evidence; no uncontrolled retry or false pass |

Use quantitative test thresholds configured per backend; do not make test suite flaky by assuming a specific scheduler timing on a loaded laptop. Explicitly record timeout and recovery bounds. As an initial target for the small headless R1 court, execute at least 100 seeded recoveries with no lost advertised client connection, no invariant violations, correct frame restoration and no monotonic FD/RSS growth after warmup. Build toward 1,000 bounded interleavings/regressions without hiding failures; larger stress runs are opt-in, serialized and capped. A hundred passing repeats are not mathematical proof of all interleavings. Provide minimized counterexamples for failures.

Use strict statuses PASS / FAIL / SKIP (with reason) / NOT RUN. Unsupported capability is NOT IMPLEMENTED in compatibility matrix. A mandatory gate with SKIP or NOT RUN remains open. Test harness should propagate nonzero failures and timeouts. Never count fixture/stub results as production validation.

## 8. Performance discipline and acceptance budgets

Make leanness measurable. A frame period is 16.67 ms at 60 Hz, 6.94 ms at 144 Hz and 4.17 ms at 240 Hz; the compositor has only a portion of that budget after accounting for client and GPU work. Zero synchronous model calls per frame and zero required network calls are hard architectural invariants, not benchmark targets.

Select baselines matched to the experiment:
- Same-code monolithic (no cross-process split) and split-worker paths using the same presentation backend and scene workload; build a small disposable baseline harness or alternative path for measurement, not a second production compositor.
- Weston/headless or a known compatible software baseline for real headless workloads where apples-to-apples measurement is possible; reference regular compositor policy may differ.
- Omarchy's pinned Hyprland version as the target session comparison, plus an established Rust compositor such as Niri where useful. Use same hardware, kernel, driver, output, refresh, client versions, scaling, direct-scanout eligibility, power mode and capture state. Record limitations; never compare software headless rendering against accelerated hardware as evidence of superiority.

Measure:
- idle PSS/RSS by process and aggregate without double-counting shared pages; thread/process/FD counts; CPU wakeups and idle CPU/power on hardware;
- per-event and per-frame CPU service time p50/p95/p99, allocations and bytes copied, IPC messages/bytes, import and descriptor-transfer counts; measure with instrumentation both disabled and enabled;
- presentation intervals/jitter, missed deadlines, dropped/discarded frames with definitions, throughput and GPU timing when supported;
- input-to-presentation latency using trustworthy client/output instrumentation where available, clearly label estimated versus physical measurement;
- first usable frame after failure, time to verified recovery, connection survival ratio per client class, resource growth after repeated faults;
- agent CPU/RAM/time cost and disabled/idle versus active compositor latency; optional agent cannot compete unboundedly for resources.

Provisional engineering budgets (revise after baseline with explicit decision and receipt):
- Healthy GPU path: zero additional full pixel copies caused by the authority/worker split; no per-frame duplicate scene serialization; no blocking on agent/disk.
- Small headless metadata/ring budget: start with no more than 4 MiB ring, 256 in-flight control messages per peer and bounded message lengths (start with 64 KiB control limit, resource-specific caps documented separately). Size these against actual stress results, not arbitrary doubling. Cap snapshot and clients' committed buffer memory separately by bytes and resources; initial configurable test budget sized for fixture resolution, checked before allocation.
- R1 recovery target: median under 250 ms and p99 under 1 s from observed failure to verified new valid frame in the controlled SHM lab, measured separately from fault-detection delay. Log both; do not declare a production SLO from synthetic tests.
- Split-worker overhead target: no more than 5% regression in median CPU frame service time and 10% in p99 on equivalent nontrivial workloads, and no new sustained missed deadlines. Use absolute microseconds/milliseconds alongside ratios; near-zero baseline ratios are misleading. Assess idle RSS, CPU and FD costs separately. If overhead is unacceptable, narrow IPC delta scope or revise ownership boundary, not the measurement.
- Diagnostic enabled but idle: no statistically meaningful additional hot-path work beyond measured bounded observability hooks; active agent under its cap must not cause sustained frame-deadline regressions. Disable/throttle on pressure.
- Real hardware target: comparable latency and frame pacing to pinned Hyprland under the same test, no regression attributed to unnecessary copies, no crash-recovery claim without physical tests.

Budgets are hypotheses and release criteria, not measured facts. Report both successes and losses. Use warmup, several repeated runs, randomized/interleaved order where possible, raw samples or histograms, explicit sample counts and uncertainty. Use Linux perf and profiling tools only where permitted; default container may restrict them. Include script, exact command, feature flags, commit, image, package versions, backend, workload, resolution, device/driver, deadline and raw result paths. Never alter host kernel settings to get a benchmark running.

## 9. Native protocol evolution: only when justified

Build a native **internal** presentation/control contract now; do not publish a second desktop wire protocol in the first release. Wayland already provides double-buffered surface transactions and extensible interfaces. A novel wire protocol is not justified by renaming those concepts. Compatibility should normalize actual Wayland committed semantics into the internal model without inserting generic translation layers that cost latency.

After the recoverable architecture, real compatibility and performance gates pass, write a short RFC identifying a concrete limitation that cannot be addressed cleanly by standard Wayland extensions. Demonstrate at least one native client capability with clear benefit (e.g. explicitly recoverable resource intent, capability-scoped coherent presentation transactions, or independently versioned recovery commitments). Compare adding a narrowly scoped Wayland extension versus separate transport. Specify negotiation, ownership, failure semantics, lifetime, synchronization, security, migration, conformance, non-claims and backwards compatibility. Require a working client, an executable conformance suite and measured improvement before adopting a public protocol. Keep existing application adapters independent. If the experiment has no compelling advantage, keep the internal model and Wayland compatibility; the compositor/recovery project still has value.

This protects the long-term objective without requiring a second ecosystem before one compositor works.

## 10. Delivery sequence, definition of done and maintainer workflow

Work in small changes with a runnable vertical slice at every gate. The stages below are ordered acceptance gates; do not spend weeks scaffolding later stages. When asked to continue, inspect the current repository and receipts before selecting the next incomplete gate. The diagnostic work must not delay basic deterministic recovery.

### M0 — Safe lab and risk-retiring spike
**First implementation batch.** Target Omarchy 4.6-era Quattro or a newer release explicitly selected and pinned by the owner; do not assume the mutable upstream branch matches that release. Configure bounded lab, lockfile, CI-independent local tests, source audit and smallest functioning real SHM client/authority/worker. Deliver `lab/run doctor|build|test|faults` (or equivalent documented working commands), basic resource-lifetime tests, controlled kill/restart test and baseline measurement. The executable proof is mandatory. Commit source findings and exact residual risks. If actual Docker/build execution is impossible, document the blocker and run only safe available checks, never label the gate passed.

### M1 — Small useful nested compositor
Implement correct core/xdg-shell state, basic seat/input, output, popups, clipboard within supported scope, basic tiling/workspaces, official minimal fixture and real client integration. Establish responsive behavior, worker-recovery invariant tests and fault journal. No public new protocol, no model integration requirement, no host install. Use the existing Smithay examples as study references and keep new project code original and minimal.

### M2 — Omarchy contract and accelerated presentation
Run the pinned actual shell where possible, test the audited IPC contract, add only required extensions and configuration adapter. Design and prove accelerated/nested resource retirement, then direct KMS/seat integration in approved environments. Validate lock/idle, portals, Xwayland and target applications. Preserve fallback session. Label incomplete hardware/security gates. Keep hardware optimizations independent of the model.

### M3 — Real adaptive recovery
Add deterministic action registry and bounded learned-rule persistence. Demonstrate no-model recovery, fake-provider proposal lifecycle, rejection/rollback, held-out tests and only then opt-in external model. Show the model solving an actual class of ambiguity beyond deterministic rules, or report its lack of incremental value. Demonstrate model failure isolation. Optional provider integration can be deferred rather than blocking compositor delivery.

### M4 — Candidate upstream contribution
Produce an installable *opt-in* package/session on the supported pinned Omarchy version, precise support matrix, clean removal and documentation. Run upstream-relevant tests, production-shaped hardware trials, benchmark and fault court. Prepare a small reviewable Omarchy shell/backend integration patch and a clear proposal. Do not market as first-class Omarchy feature until its maintainers actually adopt it. Prepare a 90-second real demo: normal clients, injected worker failure, same connections, valid recovered frames, typed repair evidence, model disabled, performance comparison with caveats.

### M5 — Optional native client research
Only pursue the protocol RFC and native client experiment under §9 if it produces a meaningful benefit. No migration promise or requirement to rewrite Qt/GTK/Electron.

### Release evidence format

Maintain a single concise `docs/evidence.md` with links to machine-readable per-run records. The record includes:
```text
commit / dirty state / toolchain / image digest / upstream refs
target / backend / hardware+driver / enabled features / workload / seed
effective limits / memory.peak / OOM counter delta / timings / exit status
suite & case IDs / PASS / FAIL / SKIP / NOT RUN
raw artifact paths / first failure / known losses / unsupported behaviors
```
Keep ordinary evidence compact and generated locally. Avoid committing massive binaries/caches, raw recordings or secrets. Do not spend users' CI quota on every push; no automatic heavyweight CI pipeline unless explicitly enabled. Provide locally invoked gates first. Focus on meaningful tests and actual implementation, not README size or a huge collection of generated reports.

At the end of each implementation batch provide:
- exact files/areas changed;
- contracts now proven, how to reproduce them and observed numbers if measured;
- commands actually run and their outcomes (including skipped gates);
- known flaws, unresolved assumptions, safety limitations and next smallest task;
- dependency/footprint change if relevant.

Do not state “world class”, “production-ready”, “secure”, “drop-in”, “zero overhead” or “self-healing” as unqualified achieved facts. Report the specific supported contract and counterexamples. Technical quality is demonstrated through code, tests, performance receipts, a lean interface and operational behavior.

## 11. Begin now

1. Inspect the repository, tool availability and host constraints without modifying the host. Read existing source and instructions. Do not install system packages globally.
2. Pin the minimum relevant upstream source/version set. Audit Smithay's real protocol/render seam and Omarchy's target release. Write the brief decision and compatibility matrix.
3. Implement and verify the resource-limited Docker launcher before heavy Cargo work. Establish a minimal Arch/Omarchy fixture without the full installer; make no claim of official Omarchy container support unless verified.
4. Implement a runnable baseline and the smallest real Wayland SHM session/replaceable software worker vertical slice. Kill the worker during active commits, assert same connection, legal lifecycle and changed recovered frames. Record memory/FD/IPC costs.
5. Iterate on actual failures. If the core hypothesis fails, characterize the boundary and revise the smallest possible design. Keep all later gates explicitly open. Do not invent a successful spike, skip the difficult recovery problem or substitute documentation for working code.

The guiding design principle: **a small deterministic display system with recoverability as a native property, backward compatibility as a deliberate boundary, and intelligence as a bounded optional source of hypotheses and validated policy—not a dependency on displaying a pixel.**
