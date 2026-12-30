# Working on Pikes

Pikes is an independent Rust display system being developed for Omarchy Quattro. Existing applications connect over Wayland. The engineering goal is to let a presentation worker fail while the session authority keeps clients connected and able to display their next frame. An optional local diagnostic model can propose repairs. Rendering and recovery must work with the model offline.

## Permanent engineering directive

Pikes shall provide complete, behaviourally and visually equivalent replacement of Hyprland's role within the pinned Omarchy ecosystem, including all stock-selectable appearance modes, visual effects, animations, window-management operations, protocols, configuration semantics and external integration contracts.

No required functionality may be omitted in the name of minimalism. Minimalism shall be achieved through architectural decomposition, elimination of duplication, composable primitives, bounded state, efficient execution and reuse of existing ecosystem services.

Every feature must be traced to its real consumer, implemented at the correct architectural boundary, and verified against the pinned reference implementation. The Compatibility Atlas (and the corrected parity register) shall serve as the exhaustive source of truth and executable release contract. Every semantic operation has one implementation; multiple interfaces expose it without reimplementing it.

Pikes must never obtain a performance advantage by silently reducing visual quality, disabling functionality or weakening correctness. Razor-thin describes the implementation, never the experience: zero experiential regression is a release requirement. Performance may be compared only at equivalent visual and functional quality, with full-effects and reduced-effects profiles both tested, and with the complete deployment resource cost measured.

All development verification shall remain exclusively within the authorised bounded Docker VM laboratory. When the layered memory guard refuses heavy work, do not bypass or raise the guard, do not terminate unrelated host processes, and do not move verification outside the Docker laboratory; continue source research, Atlas reconciliation and planning until the lab is usable again.

## Start here

All work and testing must be done inside a docker minimal omarchy vm. do not run or test anything on the local host, ever.

No python anywhere. Native Rust only.

Read the nearest applicable AGENTS.md, the current Cargo manifest, the lab launcher and the tests for the code you will change, where present. Establish which behavior the current checkout actually implements. Use the implementation brief for design intent and the target revisions in the repository for API behavior. Keep the diff focused on the requested task. A roadmap entry alone is insufficient reason to add a crate, daemon, protocol or compatibility shim.

On a new checkout with no implementation, build one vertical slice first. Set up the memory-limited lab. Start a Wayland server, a changing shared-memory (SHM) client and a separate software presentation worker. Kill the worker during a commit and demonstrate the recovery described below. Keep the login session, physical GPU backend and model integration for subsequent milestones.

## Develop inside the bounded lab

- Use the repository's lab launcher. The intended entry points are `./lab/run doctor`, `build`, `test`, `faults`, `omarchy` and `bench`. Check which commands exist. When bootstrapping, implement only those needed for the current gate. Report an unavailable command explicitly.
- Run `doctor` before heavy work. Verify effective cgroup v2 memory, swap, CPU and PID limits inside the actual build or test container. Start with ceilings of 4 GiB RAM, zero additional swap, two CPUs, 256 PIDs, two Cargo jobs and two test threads. Reduce the memory ceiling to preserve the larger of 4 GiB or 30% of usable host RAM as headroom, accounting for available memory and parent cgroup limits. Refuse heavy work if enforcement or headroom cannot be verified.
- Apply limits to package installation, compilation and linking as well as runtime. A limited test container cannot constrain a separate image builder. Serialize heavy jobs. Cap scratch space, logs and stress-test duration. Record peak memory when available and OOM counter deltas. An exit code of 137 alone identifies neither the cause nor the victim.
- Pin the Arch image digest, package snapshot, Omarchy revision, Rust toolchain and Cargo.lock. Separate dependency fetching from offline test execution. Use private runtime and home directories, sockets and a private session bus when needed. Run tests unprivileged with networking disabled. Keep host display sockets, input devices, system bus, home directory and Docker socket outside the test container.
- Preserve the developer's CachyOS or Omarchy session. Run headless or nested in the lab. If nesting fails, report the failure. Use a disposable VM or a separately authorized test machine for login integration, seat handling and direct DRM/KMS. Never use the live desktop as an automatic fallback.

## Keep the implementation small

Start with one Cargo package and ordinary Rust modules. Separate processes where ownership or failure isolation requires it. Use stable Rust, Smithay and wayland-rs for the supported Wayland interfaces, and existing Linux graphics and input facilities. Check the pinned Smithay implementation before assuming a buffer can leave a handler or a renderer can run in another process. Add a dependency or enable a backend feature for a concrete caller.

Keep pure session transitions deterministic, free of unsafe code and independent of renderer handles. Use owned descriptors, checked dimensions and bounded allocations. Document the lifetime and safety contract at each necessary FFI or mapping boundary. Handle client disconnects, invalid input and driver errors without panicking the session authority.

## Preserve these ownership rules

| Owner | Responsibility |
|---|---|
| Session authority | Own accepted client connections, protocol objects, configure serials, committed scene state, outstanding resource uses, input focus, lock state and worker epochs. |
| Presentation worker | Import authorized resources, compose or scan out frames and report completion evidence for its epoch. It can be replaced independently. |
| Diagnostic process | Read bounded, redacted incident metadata and return a bounded typed proposal. The authority owns validation and application. |

- Keep protocol commit, frame callback, actual presentation and buffer release distinct. A callback permits client progress. It does not prove that the user saw a frame.
- A client may overwrite SHM after release. Preserve required committed contents in bounded compositor-owned storage before releasing them. On the accelerated path, account for every outstanding use, including scanout on another output. A worker exit or fence timeout cannot authorize early reuse.
- Validate IPC lengths, descriptor counts, resource generations and worker epochs. Ignore stale completions without retiring current resources. Keep input dispatch responsive when the worker or diagnostic reader stalls. Bound queues and restart attempts.
- Keep steady-state GPU presentation free of extra full-frame copies solely for recovery. Keep inference, disk logging and blocking diagnostic IPC off the input and presentation paths. Measure the split against a same-backend control using the same workload.

## Prove worker recovery

Use a real client connection. Give the fixture a frame sequence whose pixels an independent test can predict. Disable reconnect in the fixture, record the authority's accepted-connection identity and use a barrier to kill the worker at a known point.

1. Observe frame A at the headless output. After buffer release, have the client overwrite its backing memory without committing the overwrite.
2. Kill and replace the worker. Check that the restored scene still shows A. Then commit a distinct frame B over the original connection and verify B at the output.
3. Assert that the authority accepted no replacement connection for that client, retired resources legally and rejected completions from the old worker. Exercise client disconnect during recovery and continued progress by a second client.
4. Repeat across submission and retirement boundaries. For the initial SHM gate, run at least 100 seeded recoveries, recording failures and post-warmup FD and memory trends. Report detection time separately from time to the first verified recovered frame.

A surviving PID, a reopened listener or a worker's own success log cannot establish this result. Label a passing run with its backend and client scope. Accelerated imports, physical presentation, device loss and authority failure each require separate evidence.

## Keep adaptation and compatibility bounded

- Run known deterministic recovery first. Give model proposals a closed action enum, evidence IDs, scope, preconditions and expected state generation. Default to proposal-only. The authority checks current state, validates the effect and records rollback or failure. Exercise missing, stalled and malformed model responses. Keep arbitrary commands, pixels, keystrokes, clipboard contents and credentials out of the diagnostic interface.
- Maintain lock state across worker replacement. Require evidence that every relevant output is secure before acknowledging a lock. Cover newly attached outputs, input routing and capture during recovery before offering a login session.
- Audit the pinned Omarchy shell's actual IPC calls, events and protocol globals. Add the smallest integration needed for an observed use case. Test its effect in the actual shell. Label stub-backed checks as contract tests. Advertise only supported protocol versions. Preserve the existing Hyprland login option.

## Finish a change

Run formatting, applicable Clippy checks, focused tests and the affected integration or fault case inside the lab. For performance claims, include the baseline, backend, workload, build profile, sample count and absolute timings. Keep heavyweight suites locally invoked unless the maintainer enables CI.

Report what changed, the commands actually run, their results and the remaining unverified behavior. Use PASS, FAIL, SKIP with reason, or NOT RUN. Preserve a minimal reproducer for a failed invariant. A mandatory skipped test leaves its gate open.
