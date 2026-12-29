![Pikes](docs/pikes.png)

# Pikes

**Pikes — a razor-thin, Rust-native, crash-resilient compositor core with
Hyprland drop-in compatibility, replaceable rendering and deterministic
recovery.**

**Development status: drop-in compatibility is a target until achieved.**
The current checkout is a bounded, headless laboratory implementation, not a
production or complete compositor. One **compositor core** (a persistent
session authority plus replaceable presentation workers) is the architectural
unit; Hyprland configuration/IPC/Lua and Quickshell integration belong to
external compatibility adapters, and composition/visual effects belong to the
replaceable renderer/presenter. There is no AI runtime, Lua interpreter or LLM
in the session authority, and Pikes is not a graphics driver or a desktop
environment. Pikes is an independent native-Rust display system being
developed for Omarchy Quattro; it is not a fork, plugin or emulator of
Hyprland. Drop-in compatibility, the Target compatibility profile and all open
gates are tracked in `docs/compatibility-profile.md` and remain **OPEN / NOT
MET**; the separate Laboratory profile records what is implemented and tested
today. D195 closes `hyprctl dispatch 'o.universal_paste'` end-to-end through
the installed closed Lua callback action (shim `symbol universal_paste <id>`,
protocol v4 `hello 4`, bounded `action universal_paste <alias>` + `action=1`
ack, authority `omarchy-adapter-action universal_paste`), proven with the
real unmodified pinned `bin/omarchy-clipboard-paste-text --universal` and
real GTK3/foot/direct Hyprland IPC consumers. D194 adds the closed pinned
Omarchy window-script dispatch closure (focused-window omission,
`fullscreen_state`/legacy `fullscreenstate` and focused-target bounded
relative resize) proven with real unmodified
`omarchy-hyprland-focus-app`, `window-tile`, `window-tiled-fullscreen-toggle`
and `window-width` geometry scripts through the external `hyprctl` shim.
D193 adds the persistent external-Lua callback/timer/window-query/rule tag
core and typed authority `key_state` delivery, proven end-to-end with the
pinned Omarchy universal clipboard (`SUPER+A/C/V/X`) and real
`wl-clipboard`/GTK3/foot; all Lua remains outside the authority. Pikes does not claim invention of compositor crash recovery; Arcan's
2017 *Crash-Resilient Wayland Compositing* is acknowledged as prior art
(`docs/upstreams.md` §3.1). The distinction is the persistent deterministic
authority with authority-owned scene/focus/security, replaceable workers,
epoch-fenced resources, bounded recovery, fail-closed locking and reproducible
courts.

## Short recovery demonstration

Pikes keeps the accepted Wayland client connection in the persistent session
authority while the presentation worker is a separately killable process. In
the essential flow:

1. A real Wayland client commits a predictable frame **A**, which is observed
   at the headless output.
2. The presentation worker is killed (`SIGKILL`) during a commit or at an idle
   boundary and replaced by a new worker epoch.
3. The replacement worker restores the authority-owned committed scene **A**
   byte-exactly while the client keeps its original connection (no reconnect,
   no client re-commit).
4. The client commits a distinct frame **B** over the same connection and the
   independent output oracle verifies **B**.
5. The authority owns connections, protocol objects, scene/focus/lock state
   and worker epochs; completions from retired epochs are rejected as stale
   rather than retiring current resources early.

A concrete reproducible lab command (bounded, offline, software-headless):

```sh
./lab/run primitives-campaign --shards 100 --shard 0 --timeout 300
```

Each shard runs 1,000 seeded `SIGKILL` recoveries from the deterministic
100-shard / 100,000-recovery schedule (200 each of authorized input, capture,
clipboard, lock/hidden-workspace and boundary shell-protocol recovery). Fresh
D163 run `primitives-campaign-1798512732` **PASS**: `expected=1000
completed=1000 remaining=0`, `wall_ms=13941`, `forbidden_frames=0`,
`reconnect_events=0`, `raw_leak_events=0`, `wrong_target_events=0`,
`stale_completion_accepts=0`. `./lab/run faults` fresh D160 run
`faults-1798511259` **PASS** for both `copy` and `arena` transports (101
seeded recoveries each, 1.79 s test). The full D163 100,000/100,000 campaign
on the protocol v6 tree is recorded in `docs/evidence.md`
(`primitives-campaign-1798512787`, `1798513146`, `1798513507`,
`1798513865`); D156 artifacts remain historical.

This is **software-headless synthetic lab evidence** with synthetic Wayland
clients and software workers, not physical GPU/DRM/input/seat/login or
accelerated-recovery proof. Detailed recovery contracts and limits are in
`docs/contracts.md` §4, §27, §31, `docs/evidence.md` and the preserved ledger
`docs/evidence-ledger.md`.

## Measured performance and footprint

All measurements below were taken in the bounded Docker lab (software-headless
unless labeled guest QEMU TCG synthetic), under the maintainer-required
**16 GiB RAM ceiling** (`PIKES_MEMORY_CEILING=16g`, `memory.max=17179869184`) /
zero swap / 2 CPUs / 256 PIDs. They are bounded lab regression readings, not
general performance superiority, hardware/native SLOs or physical validation.
The 16 GiB ceiling is an OOM-headroom override only; CPU, PIDs, Cargo jobs and
network isolation are unchanged.

| Metric | Latest measured value | Source |
|---|---|---|
| Authority binary, stripped | **4,283,752 B** (~4.09 MiB), ceiling 4,300,000 B | D195 `budget-1798571535` / `footprint-1798571811` |
| Authority binary, unstripped | **36,704,600 B**, ceiling 37,300,000 B | D195 same |
| Complete stripped deployment | **5,597,816 B** (~5.34 MiB), ceiling 5,700,000 B | D195 same |
| Authority ready RSS (no clients) | **4,692 KiB** (`budget`, 0.1 s settle); **4,716 KiB** (`footprint`, immediate `phase=running` sample); ceiling 6,144 KiB | D195 `budget-1798571535` / `footprint-1798571811` |
| Idle CPU / context switches | **0 ns / 0** over the idle window | D195 `budget-1798571535` |
| Production authority size | **43,951 / 44,200 SLOC** in 49 files | D195 `budget-1798571535` |
| Adapter / renderer / deployment SLOC | **5,834/5,950** adapter Rust (documented measured ceiling revision 5,750 -> 5,950), **1,979/1,980** renderer, **56,196/56,300** deployment | D195 `budget-1798571535` |
| Dependencies | **64 normal / 70 all / 125 lock** unique packages | D195 `footprint-1798571811` |
| Default test suite | **633 passed / 0 failed / 50 ignored** (peak 294,195,200 B, oom 0) | D195 `test-1798571930` |
| Scripted working-day court | **PASS 21/0** (3 SKIP, 6 BLOCKED; 30 scenarios, two deterministic runs; peaks 390,852,608 B / 347,975,680 B, oom 0) | D195 `working-day-court-1798571887` / `-1798571907` |
| Extended 100,000-recovery campaign | **100,000 / 100,000**, zero forbidden frames/reconnects/stale accepts (4 × 25,000 shards) | D163 `primitives-campaign-1798512787`, `1798513146`, `1798513507`, `1798513865` |
| Real unmodified Omarchy shell court | **PASS 9/0** (real shell + IPC/workspace/special/focus-grab/global-shortcut/toplevel-manager/clipboard; 87.22 s, peak 378,806,272 B) | D195 `omarchy-court-1798571595` |
| Real Chromium court | **PASS 1/0**, Chromium 159 matrix **10/10** (optional browser layer; not built in primary image) | D159 `browser-court-1798510875` |
| Real GTK3/Qt6 court | **PASS 2/0**, GTK3/Qt6 matrix **10/10** + layer-bar (historical) | D159 `real-apps-court-1798510866` |
| Seeded faults court | **PASS**, 101 recoveries each for `copy` and `arena` (1.79 s) | D160 `faults-1798511259` |
| Lab environment check | **PASS** (`memory.max=17179869184`, swap 0) | D195 `doctor-1798571873` |

The two RSS figures are independent no-client ready-state samples under the
same 6,144 KiB ceiling: `budget` waits 0.1 s after `phase=running` before
reading `/proc/<pid>/status`, while `footprint` reads immediately after
`phase=running`; the difference is measurement timing/variance, not a
regression or a second baseline. D195 changed production compatibility code
(closed `o.universal_paste` shim symbol, protocol v4 action alias/ack,
authority stored action + bounded queueing, closed control/Hyprland command)
and the table cites its fresh budget/footprint, working-day, omarchy-court
and test artifacts; the 100,000-recovery campaign, real-apps and browser
courts are cited from D163/D160/D159 because these increments did not alter
the campaign schedule, browser layer or toolkit fixture paths. QEMU TCG guest DRM/seat experiments remain synthetic guest
evidence, not physical GPU/DRM/seat/login validation. See
`docs/architecture-budget.md` for ceilings, historical measurements and
non-claims; the remaining programme is in `TODO.md`.

## Installation and trial (bounded lab only)

Pikes is developed and tested **only inside the bounded Docker lab**. Do not
run or test Pikes on the host or on a live desktop session.

- **Prerequisites:** Docker on the host and the pinned lab image lock
  `lab/image.lock` (plus `lab/manifest.env` toolchain/pins). The lab container
  is unprivileged and network-disabled, has no host display/input/bus/device
  or Docker-socket access, and enforces the 16 GiB memory ceiling / zero
  added swap / 2 CPUs / 256 PIDs limits (reduced automatically if needed to
  preserve host reserve). See `AGENTS.md` for the full lab safety contract.
- **First check (always first):** `./lab/run doctor` verifies Docker, cgroup
  limits, host reserve, image pin and isolation. Fresh D195 result:
  **PASS** (`doctor-1798571873`, `memory.max=17179869184`).
- **Build and default tests:**

  ```sh
  ./lab/run build
  ./lab/run test
  ./lab/run faults
  ```

- **Short recovery smoke campaign:**

  ```sh
  ./lab/run primitives-campaign --shards 100 --shard 0 --timeout 300
  ```

- **Real application and shell courts (execution is offline):**

  ```sh
  ./lab/run real-apps-court
  ./lab/run browser-court        # optional cached Chromium browser layer
  ./lab/run omarchy-court
  ./lab/run usability-court
  ./lab/run working-day-court    # scripted real-consumer working day (D192/D193/D194/D195)
  ```

  `browser-court` skips cleanly when the optional pinned browser layer has not
  been built; no network phase is run unless explicitly authorized. Fresh D195
  `./lab/run omarchy-court` result: **PASS 9/0**
  (`omarchy-court-1798571595`). `./lab/run working-day-court`
  (`D192/D193/D194/D195`) runs the scripted real-consumer working day offline, writes and
  prints `working-day-court-summary.txt` under `lab/artifacts/<run>/`, and
  reports **PASS 21 / SKIP 3 / BLOCKED 6 / FAIL 0** across 30 scenarios: real
  foot/GTK3/Qt6 editing and terminal keys, DE/FR layouts, agent text input,
  universal clipboard (pinned SUPER+A/C/V/X callbacks with real GTK3/foot and
  `wl-clipboard`), real pinned `omarchy-clipboard-paste-text --universal`
  dispatch through the installed closed callback action (D195; exact GTK3/
  foot/direct-IPC bytes, lock refusal, worker-SIGKILL preservation), window
  management/keyboard resize/special workspace/qconsole pixels (D190),
  pinned window-script focus/tile/split/fullscreen/maximized/width-restore
  dispatch (D194), renderer-worker SIGKILL recovery, lock input isolation,
  unmodified pinned Quickshell shell baseline/events/global-shortcut menu/
  stock clipboard history, closed `hyprctl` reads and real Lua adapter
  reload. SKIP/BLOCKED lines honestly record absent capabilities (browser
  layer not built, file manager, notifications/portal and
  `window_width_notification`, screenshot tools, logind/idle inhibitors,
  live theme apply, physical GPU/DRM/seat/login, plain/`--shift-insert`
  `wtype` path not separately claimed, and live differential Hyprland
  reference — no parity is claimed). See `docs/evidence.md` D195 and
  `docs/contracts.md` §96.

- **Explicit network phases are separate:** `image`, `fetch`, `browser-image`
  and `compat-image` build/fetch pinned artifacts or dependencies and require
  explicit authorization. Normal build, tests, courts and campaigns run
  offline with `--network=none`; artifacts are written under
  `lab/artifacts/<run>/` (gitignored). Commands are serialized and bounded.

Never run cargo, tests, Docker or QEMU directly on the host; see `AGENTS.md`
and `./lab/run help`.

## Current compatibility limitations

- **Drop-in compatibility is OPEN / NOT MET** and the current checkout is a
  bounded, headless software-only laboratory implementation.
- No physical GPU/DRM/KMS/scanout, physical input/seat/logind/VT/PAM/login;
  guest DRM/seat courts are synthetic QEMU TCG evidence only.
- No full Hyprland config/window-rule/monitor/multi-output/fractional-scaling/
  IME/Xwayland support. Only a bounded external real-Lua
  adapter and a closed Hyprland IPC/`hyprctl` subset exist, and the Hyprland
  C++ plugin ABI is permanently excluded. D195 closes `hyprctl dispatch
  o.universal_paste` through the installed closed Lua callback action alias
  (only closed shim `symbol universal_paste <id>`, protocol v4 `hello 4`
  staged `action universal_paste <alias>` + `action=1` ack, authority
  `omarchy-adapter-action universal_paste`), proven with the real pinned
  `bin/omarchy-clipboard-paste-text --universal` and real GTK3/foot/direct
  Hyprland IPC consumers (plain/`--shift-insert` paths still use absent
  `wtype` and remain BLOCKED/SKIP). D194 closes the pinned window-script
  dispatch paths (`omarchy-hyprland-focus-app`/`window-tile`/
  `window-tiled-fullscreen-toggle`/`window-width` geometry restore) with
  focused-window omission, `fullscreen_state`/legacy `fullscreenstate` and
  bounded focused-target relative resize (notification effects remain
  BLOCKED; legacy `resizeactive`/unquoted multiword dispatch and non-focused/
  absolute/floating resize remain rejected). D193 adds persistent external
  Lua callback/timer/window-query/tag-rule execution and the closed
  `send_key_state` path for pinned universal clipboard `SUPER+A/C/V/X` (proven
  with real `wl-copy`/`wl-paste`, GTK3 and foot); `hl.on` event callbacks,
  workspace modes/`get_windows({tag})`, runtime `hl.config`, authority-owned
  window tags/pin, arbitrary script symbols/actions, clipboard image/sweep/
  persist, `jis.lua` `KP_Add`/`asciicircum`, real IME/Fcitx and XWayland
  remain explicitly unimplemented/deferred.
- No general Quickshell plugin support, `omarchy-shell` CLI IPC, `applyTheme`
  or full menu-item functionality; the real-shell courts cover the documented
  pinned subset only.
- No Firefox, Electron or general browser compatibility; Chromium is a single
  pinned optional layer for the bounded court. Mousepad is absent / NOT RUN.
- No visual effects implementation (animations/rounding/blur are renderer-owned
  and not implemented).
- **CLI session discovery is bounded and local only:** client commands use an
  explicit `--runtime-dir DIR`, then `PIKES_RUNTIME_DIR`, then exactly one
  unambiguous live private session under `$XDG_RUNTIME_DIR/pikes/<id>` (zero
  or multiple live sessions return a clear error and are never guessed;
  transient/timeout liveness uncertainty fails closed rather than treating a
  session as absent). `pikes session` without `--runtime-dir`/
  `PIKES_RUNTIME_DIR` automatically creates a unique private 0700 namespace
  under `$XDG_RUNTIME_DIR/pikes/` (with cleanup on exit); there is no
  recursive/network discovery or daemon.
- No model runtime or LLM inference; the optional local Propose/diagnostic
  stage and general config transactions are NOT IMPLEMENTED.
- No physical, accelerated or hardware recovery claim; only software-headless
  and labeled synthetic guest evidence exists.

## Documentation

- `TODO.md` — concise remaining programme (P0/P1/P2) linked to the
  Compatibility Atlas, contracts and gates (post-D195).
- `docs/Compatibility Atlas/Pikes-D186-Omarchy-Compatibility-Atlas.md` —
  source-derived Omarchy consumer matrix and phased roadmap.
- `docs/positioning.md` — positioning, Arcan prior art, layer ownership and
  non-claims.
- `docs/compatibility-profile.md` — Laboratory vs Target compatibility
  contracts, acceptance matrix and open gates.
- `docs/compatibility.md` and `docs/compatibility-audit.md` — audited pinned
  Omarchy/Hyprland surface and sparse-fixture limits.
- `docs/contracts.md` — executed protocol, recovery, lock, control-plane and
  court contracts.
- `docs/control-plane.md` — native typed Observe/Diagnose/Validate/Apply
  capability contract and agent primitives.
- `docs/architecture-budget.md` — budgets, module map and measured footprint.
- `docs/evidence.md` — commands, results, artifacts and known losses (D160
  records this README restructure).
- `docs/decisions.md` — numbered decisions, risks and reversal conditions.
- `docs/evidence-ledger.md` — preserved former detailed README and evidence
  ledger through D159.
- `docs/upstreams.md` — pinned sources and provenance.
- `docs/m2-hardware-plan.md` — bounded BLOCKED M2 hardware/DRM plan and
  authorization procedure.
- `docs/accelerated-recovery.md` — cited accelerated-recovery research.
- `docs/smithay-seam.md` — Smithay seam source audit.

## License

Apache-2.0 (see `LICENSE`). Upstream pins and provenance are recorded in
`docs/upstreams.md`.
