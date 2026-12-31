# Reproducible Omarchy/Pikes distribution programme (D216)

This is the final integration and release milestone of the Pikes programme. It
is **dependent on completing the existing TODO and Compatibility Atlas**; it is
not a diversion from them. All current status is **OPEN / NOT MET**.

## Objective

Deliver a complete, reproducible Omarchy desktop distribution in which Pikes
replaces Hyprland as the default compositor: "Omarchy powered by Pikes". The
experience must be indistinguishable from stock Omarchy except for demonstrably
improved performance, latency, resource efficiency, crash resilience and Pikes'
native AI/CLI/API/protocol capabilities. No downgrade in appearance, smoothness,
animations, effects, accessibility, interaction, application compatibility or
workflows. Razor-thin is the implementation, never the experience.

## Distribution architecture

A compositor-substitution distribution derived from upstream Omarchy — **never a
permanent Omarchy fork**, and **never a hidden real Hyprland instance behind
Pikes**. Use pinned upstream Arch package state, pinned Omarchy release/commit,
pinned Hyprland reference version, pinned Quickshell version, stock Omarchy
package ecosystem and unmodified stock production configuration, shell,
themes, applications, scripts and services. Pikes occupies Hyprland's role.
Do not modify upstream consumers to conceal compatibility defects. Any
unavoidable packaging adaptation is narrowly scoped, documented and
reproducibly applied. Packaging must verify dependency resolution and remove
runtime reliance on Hyprland without forging process/package metadata.

## Three independent Docker Compose deployments (D250)

The deployments are **three independent Compose projects**, not profiles or
variants of one project and not one shared runtime image. Only the pinned
Arch base image digest and snapshot package repositories are shared; runtime
images, tags, volumes, sockets, networks and scripts never cross a deployment
boundary.

| Deployment | Path | Purpose | Command |
|---|---|---|---|
| Oracle | `deploy/oracle/compose.yaml` | Complete pinned unmodified Omarchy v4.6.3 + Hyprland 0.57.2-5 reference (engineering infrastructure) | `docker compose -f deploy/oracle/compose.yaml up` |
| Comparison | `deploy/comparison/compose.yaml` | Independent differential laboratory (isolated reference + candidate guests and harness) | `docker compose -f deploy/comparison/compose.yaml up` |
| Pikes | `deploy/pikes/compose.yaml` | Standalone distributable Omarchy powered by Pikes, no Hyprland runtime dependency/hidden instance/oracle coupling | `docker compose -f deploy/pikes/compose.yaml up` |

Each has independent image tags, Compose configuration, lifecycle, runtime
directories, named volumes and resource limits (`deployment.lock`). Reference
and candidate share pinned Omarchy release, packages, applications, initial
user configuration, theme/appearance, virtual hardware, CPU/memory limits,
display resolution/refresh, rendering capabilities and workload state; the
compositor substitution is the principal experimental variable. Pikes viewer
publishes QEMU VNC on `127.0.0.1:5900` by default with explicit external-access
configuration. Provide clear startup/shutdown/reset/logs/diagnostics and
prevent ambiguous session selection.

**D250 status:** the three independent Compose deployments, Dockerfiles,
pinned locks, guest initramfs builders, entrypoint/guest scripts, comparison
workload/harness and `deploy/validate.sh` static contract are implemented and
statically validated inside the bounded lab (`shell-1798741350` PASS=48/0).
Docker/Compose image build and execution, QEMU guest boot, VNC/input paths and
the interactive Pikes desktop are **NOT RUN** in D250 (the bounded lab
container has no Docker socket); Pikes context binaries were not built. No
runtime, interactive, differential, visual or performance result is claimed.
A browser noVNC viewer remains unprovided because pinned `wayvnc` pulls
ffmpeg/vapoursynth/Python; the implemented viewer scaffold is the isolated
QEMU VNC virtual display. See `docs/decisions.md` D250, `docs/contracts.md`
§145 and `docs/evidence.md` D250.

## Absolute laboratory constraints

All Pikes execution, builds, tests, integration and demonstrations occur
exclusively in the bounded Docker VM laboratory: never against the host
desktop, never mounting host Wayland/X11 sockets, never exposing host input,
seat or GPU devices, never privileged containers; preserve memory ceiling,
swap policy, PID/CPU limits, headroom safeguards and OOM protections; respect
network/image-build authorization requirements; never weaken safeguards to get
a passing result. Physical hardware verification remains explicitly out of
scope. The Compose infrastructure reuses the existing laboratory safety
mechanisms rather than bypassing them.

## Complete desktop scope

Every required stock Omarchy workflow must be included and verified: Quickshell
and applicable stock plugins; panels/docks/launchers/menus/overlays; themes and
wallpaper management; animations, opacity, blur, shadows, rounding and gradient
borders; floating workspace titlebars and group bars; dwindle/floating/scrolling
layouts; placement, grouping, resizing, dragging and focus; scratchpads/special
workspaces; keyboard layouts, shortcuts, gestures, cursor themes and input
methods; clipboard, drag-and-drop, screenshots, recording and screen sharing;
notifications, portals and background services; locking/unlocking/idle/session
restoration; startup hooks, reload, shutdown and configuration persistence;
GTK/Qt/Chromium/Firefox/Xwayland and stock applications; virtual multi-output,
scaling and monitor configuration. The exact list derives from the exhaustive
Compatibility Atlas and corrected parity register.

## Optional desktop viewer

Optional polished browser-accessible viewer for the isolated virtual desktop:
genuine compositor output, input via the isolated environment's legitimate
input path, readable validated resolutions, localhost binding by default,
explicit configuration for external access, preserved lock/input isolation, no
dependency on host Wayland. Remote viewing/virtualisation stay external to Pikes
and do not increase production dependencies or trusted authority size.

**D250 implemented scaffold:** isolated QEMU VNC virtual-display viewer with
localhost-default publication (`deploy/pikes` `127.0.0.1:5900`; oracle
`127.0.0.1:5901`), external access only via explicit bind/port env, input via
QEMU virtual keyboard/mouse into the isolated guest, no host display/input/GPU.
Browser-accessible viewer is NOT implemented: pinned `wayvnc` pulls
ffmpeg/vapoursynth/Python (violating the no-Python rule); runtime viewer
access/input is NOT RUN in D250.

## Pikes-native experience

Expose Pikes' additional functionality without changing stock Omarchy: session
discovery, polished status/diagnostics, predictable completion/help, structured
API, canonical JSON, stable window identities, generation-aware capture/input,
event subscriptions, conditional operations, truthful progress/completion
evidence, renderer recovery diagnostics. Human-facing formatting/animations
stay outside the authority core. Agents use the real Pikes API/protocol, never
secret test instrumentation.

## Verification, courts and certification

- Compatibility Atlas becomes the executable release specification with stable
  IDs, pinned provenance, exact consumer, observable semantics, reference
  behaviour, Pikes mapping, reproducible test, evidence, performance
  considerations and honest status. Correct parity-register/checker
  deficiencies before treating it as a certificate; fail on unknown/unsupported/
  blocked/skipped/stale/incomplete mandatory contracts; no equating
  advertisement/parsing/installed bindings/dispatch with behavioural equivalence.
- Differential visual court against pinned Hyprland covering geometry, borders,
  decorations, theme colours/gradients, rounding, shadows, backdrop blur,
  popup/layer composition, animation trajectories/inheritance/duration,
  interrupted transitions, theme switching, full- and reduced-effects profiles
  (explicitly exercise full-effects despite VM defaults), visual recovery after
  renderer failure; exact comparisons where deterministic, predefined
  tolerances otherwise. No visual downgrade for performance.
- Performance certification per [the Performance Atlas](performance-atlas.md):
  complete process-tree memory, idle CPU/wakeups, startup, reload, window
  operations, input dispatch, frame composition/scheduling, frame-time
  distributions, observable memory traffic/copy costs, capture latency, agent
  workflows, concurrency, recovery latency, long-running stability; paired
  interleaved trials; median/p95/p99/worst; publish losses as explicitly as wins.

## Reproducibility and packaging deliverables

Pinned Dockerfiles/Compose; reproducible VM image construction; package and
dependency lock manifests; source commit identities; image digests; build
provenance; unmodified upstream configuration evidence; installation manifests;
dependency/package-solver verification; upgrade/restart/reset procedures;
licence/attribution compliance; honest supported-profile/limitation docs;
verified absence of hidden Hyprland; transparent, identifiable compatibility
packages/aliases/adaptations.

## Demonstrations

Real, verified, reproducible, with saved captures/commands/telemetry/assertions,
polished themes/typography/content, no protocol-test-fixture look, no faked
telemetry, no edited-away recovery interruptions or unsupported features:
everyday Omarchy usage; smooth transitions/floating workspaces/scratchpad
interaction; native Pikes CLI and agent operation; renderer termination followed
by continued application interaction; side-by-side Hyprland/Pikes comparison.

## Final acceptance gate

Complete only when: all mandatory existing TODO requirements are closed with
evidence; the Atlas is exhaustively reconciled against the pinned ecosystem;
all mandatory virtual-profile compatibility contracts pass; full stock-selectable
visual effects/appearance verified; stock Omarchy starts successfully with Pikes
by default; required real applications/services work without consumer
modifications hiding incompatibilities; the Pikes Compose profile works from a
clean authorized environment; the Hyprland profile provides a fair reference;
the comparison profile produces reproducible results; security, lock, recovery
and resource bounds remain intact; the intended performance advantages are
demonstrated or remaining losses explicitly accounted for; architecture and
production footprint remain demonstrably lean; all remaining physical-hardware
verification limitations are explicitly identified.

The ultimate deliverable is a complete experimental Omarchy distribution that
can be tried without replacing the host compositor: same Omarchy, same beauty,
same behaviour — better architecture, lower overhead, improved latency where
established, and native AI/CLI/API/protocol extensions.
