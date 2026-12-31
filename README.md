![Pikes](docs/pikes.png)

# Pikes

**Pikes — a razor-thin, Rust-native, crash-resilient compositor core with
Hyprland drop-in compatibility, replaceable rendering and deterministic
recovery.**


**Development status (D237): drop-in compatibility is a target until achieved.**
The current checkout is a bounded, software-headless laboratory implementation,
not a production or complete compositor, and Pikes is still **not a drop-in
Omarchy replacement**. One **compositor core** (a persistent session authority
plus replaceable presentation workers) is the architectural unit; Hyprland
configuration/IPC/Lua and Quickshell integration belong to external
compatibility adapters, and composition/visual effects belong to the
replaceable renderer/presenter. There is no AI runtime, Lua interpreter or LLM
in the session authority, and Pikes is not a graphics driver or a desktop
environment. Pikes is an independent native-Rust display system being
developed for Omarchy Quattro; it is not a fork, plugin or emulator of Hyprland.
Drop-in compatibility, the Target compatibility profile and all open gates are
tracked in `docs/compatibility-profile.md` and remain **OPEN / NOT MET**; the
separate Laboratory profile records what is implemented and tested today.

Fresh D237 bounded-lab verification: `doctor-1798692811` PASS; full suite
**981 passed / 0 failed / 60 ignored across 69 blocks** (`test-1798693009`);
`working-day-court` **36 PASS / 11 SKIP / 6 BLOCKED / 0 FAIL across 53**
(`working-day-court-1798693546` / `-1798693581`); `omarchy-court` three
consecutive **10 passed / 0 failed** (`-1798693707` / `-1798693811` /
`-1798693898`) after one documented pre-existing notifications-layer remap
transient (`-1798693614` 9/1); `usability-court-1798694003` PASS;
`lock-court-1798694017` 4/0; `lua-adapter-court-1798694023` 7/0; `budget`
PASS (`budget-1798694044`: authority **51,984/52,250** SLOC, `session/mod.rs`
raw 6,997/7,130, adapter Rust **12,878/12,950**, Lua shim **2,201/2,250**,
deployment **71,712/72,150**, stripped deployment **6,544,592/6,576,000 B**,
ready RSS **5,344/6,144 KiB**, idle 0 ns/0 ctx, deps 64/70/125); `footprint`
`budget_verdict=yes` (`footprint-1798694119`, baseline RSS **5,244/6,144
KiB**, `prod_diagnose_bytes=1815`, `field_count=76`). D237 enforces protected
session launch identity after all base/config overlays, registers session-owned
compatibility adapter signatures (`session-identity signature <sig>`), adds
bounded `--session-bus-address`, validates `/proc/<pid>/stat` start-time+pgid
before shutdown signals, and reports startup accepted-once separately from
service readiness (`accepted_once=1`, `service_initialized=unknown`); see
`docs/contracts.md` §132, `docs/decisions.md` D237 and `docs/evidence.md`
D237.

Fresh D235 bounded-lab verification: `doctor-1798689039` PASS; full suite
**971 passed / 0 failed / 60 ignored across 68 blocks** (`test-1798689044`);
`working-day-court` **36 PASS / 11 SKIP / 6 BLOCKED / 0 FAIL across 53**
(`working-day-court-1798689134`; manifest classification `implemented=36
partial=4 missing=6 environment_blocked=5 unverified=2 verified_parity=0
not_applicable=0`); `omarchy-court`
**10 passed / 0 failed** (`omarchy-court-1798689171`); `budget` PASS
(`budget-1798689261`: authority **51,808/52,250** SLOC, adapter Rust
**12,863/12,950**, Lua shim **2,201/2,250**, deployment **71,521/72,150**,
stripped deployment **6,561,224/6,576,000 B**, ready RSS **4,964/6,144 KiB**,
idle 0 ns/0 context switches, deps 64/70/125); `footprint`
`budget_verdict=yes` (baseline RSS **4,980/6,144 KiB**, `field_count=76`);
`perf-baseline` PASS (`perf-baseline-1798689282`); `resolution-court` 5/0
(`resolution-court-1798689293`); `gl-seam` 11/0 (`gl-seam-1798689301`,
101/101 recoveries, llvmpipe `native=no`).

D222–D234 delivered: Hyprland-faithful request framing and bounded burst
admission with the residual synchronous authority-stall limitation recorded
(D223; ~204 speculative lines deleted, burst 80/80); deterministic lock
configure synchronisation and protocol classifications/coverage (D224; lock
25/25); session-owned application launch with bounded 128 children replacing
adapter `MAX_CHILDREN=16` (D225); scoped lock-screen admission with real
unmodified shell `missing-pam` and labeled real Quickshell `WlSessionLock`
harness evidence, stock PAM authentication Environment blocked by absent
`/etc/pam.d/omarchy-lock-password` (D226); pinned mouse drag/resize and 232
binding records (D227); resolution-aware accounting 320x240..5120x2880 (D228);
client damage retention with composition amplification 1.00x (D229);
damage-proportional publication 1,264 B vs 307,264 B full for software and
accelerated llvmpipe (D230/D231; 243.09x, 101/101 recoveries, GL fence
`native=no`); bounded stock scrolling layout (D232, 35th working-day PASS);
standard `zwp_idle_inhibit_manager_v1` (D233); and five pinned window-rule
enforcements with pinned `rule_unsupported` 36→22 (D234). Mandatory
Compatibility Atlas contracts, full visual effects/animations/blur/shadows/
rounding/decorations, complete protocols (screencopy/ext-image-copy-capture,
linux-dmabuf/explicit sync, Xwayland, IME, portals, DnD, notifications,
multi-output, cursor/keymap), PAM/logind/login, physical GPU/DRM/seat, the
pinned differential Hyprland oracle, performance certification and the Docker
Compose distribution remain **OPEN/BLOCKED**; see `TODO.md` D235,
`docs/contracts.md` §131, `docs/decisions.md` D235 and `docs/evidence.md` D235.
No differential Hyprland parity, stock Omarchy certification, physical
GPU/DRM/seat/login or performance-superiority claim is made.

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
| Authority binary, stripped | **4,666,592 B** (~4.45 MiB), ceiling 4,692,000 B | D237 `budget-1798694044` / `footprint-1798694119` |
| Authority binary, unstripped (diagnostic only) | **39,259,648 B** diagnostic reference 39,600,000 B (non-gating; stripped size is the strict budget) | D237 same |
| Complete stripped deployment | **6,544,592 B** (~6.24 MiB), ceiling 6,576,000 B | D237 `budget-1798694044` / `footprint-1798694119` |
| Authority ready RSS (no clients) | **5,344 KiB** (`budget`, 0.1 s settle); **5,244 KiB** (`footprint`, immediate `phase=running` baseline); ceiling 6,144 KiB | D237 `budget-1798694044` / `footprint-1798694119` |
| Idle CPU / context switches | **0 ns / 0** over the 400 ms authority idle window | D237 `budget-1798694044` |
| Production authority size | **51,984 / 52,250 SLOC** in 52 files (`session/mod.rs` raw 6,997/7,130, SLOC 5,624; `core/wm.rs` 4,067; `session/wayland.rs` 3,191) | D237 `budget-1798694044` |
| Adapter / renderer / deployment SLOC | **12,878/12,950** adapter Rust (**Lua shim 2,201/2,250** lines in the single file), **2,345/2,400** renderer, **1,339/1,365** nested presenter, **3,166/3,300** client presentation, **71,712/72,150** deployment; stripped binary ceilings: authority **4,666,592/4,692,000 B**, Lua adapter **1,194,088/1,220,000 B** (unstripped 6,705,840 diagnostic reference 6,850,000), Hyprland adapter **683,912/695,800 B** (unstripped 3,890,336 diagnostic reference 3,960,000); no ceiling revision in D237, no code movement/exclusion/minification | D237 `budget-1798694044` / `footprint-1798694119` |
| Dependencies | **64 normal / 70 all / 125 lock** unique packages | D235 `budget-1798689261` / `footprint-1798689276` |
| Default test suite | **981 passed / 0 failed / 60 ignored across 69 blocks** (D237 sequential bounded-lab run; all tests and courts pass, oom 0) | D237 `test-1798693009` |
| Nonblocking reload latency | **query max 0 ms / dispatch 0 ms / ordered event 2 ms / restore 2 ms** during hostile real-Lua reload (pending_after=yes); default adapter suite pending summary query max 5 ms, event 6 ms, total pending 17 ms; disconnect/timeout cleanup 4006 ms bounded | D208 `lua-adapter-court-1798597598`, `test-1798598032` |
| Adapter watch feed latency / idle | Fresh D235 Hyprland watch summary open/title **4/1 ms**, idle adapter **0 ns / 0 ctx** and authority **0 ns / 0 ctx** per 1000 ms (D208 historical Lua callback 2 ms / idle 149,582 ns / 20 ctx remains in docs) | D235 `test-1798689044` (`d208-hypr-watch-summary.txt`); D208 historical `test-1798598032`/`lua-adapter-court-1798597598` |
| Hyprland IPC event latency under slow readers | Fresh D235 separate-process event subscriber while 2 overlapping slow `j/clients` readers leave responses unread for 420 ms: baseline median **167 us** / p95 **197** / worst **197 us** (8 samples) vs stress median **408 us** / p95 **443** / worst **443 us** (5 samples, p95=max at n=5), 5/5 delivered during storm, assertion worst <150 ms; D223 corrected reporting (median-to-median ~1,399x historical comparison, not 861x median-to-max); diagnostic distribution, not p99 certification | D235 `test-1798689044` (`d221-ipc-latency-summary.txt`); D223 `test-1798660649`; `docs/performance-atlas.md` §10 |
| Scripted working-day court | **PASS 36/11/6/0** (**36 PASS, 11 SKIP, 6 BLOCKED, 0 FAIL across 53 scenarios**) under monotonic manifest **v2** with seven-way classification (`implemented=36 partial=4 missing=6 environment_blocked=5 unverified=2 verified_parity=0 not_applicable=0`; orthogonal implementation `Implemented=36 Partial=7 Missing=8 Not applicable=2`, environment `Environment blocked=9 Not applicable=44`); promotion/regression gate enforced; no non-PASS real-manifest assertion (long-term target entirely green) | D235 `working-day-court-1798689134` |
| Whole-deployment baseline (Pikes-only, release, three boundaries: Authority / Complete compositor / **Compositor + application workload**) | Fresh D235 PASS with dynamic descendant discovery including persistent Lua interpreter; role/boundary sums are a **conservative aggregate of independently observed per-role maxima** (never a simultaneous deployment peak) with a separate single-pass sample and cgroup side by side: **Authority** PSS/RSS/USS 4,230/6,500/3,064 KiB; **Complete compositor** (includes Lua interpreter/helpers) 11,035/18,992/8,464 KiB; **Compositor + application workload** (workload clients only, Quickshell/Omarchy services not launched) 34,743/50,216/28,036 KiB. Idle 1000 ms: complete compositor 151,594 ns / 20 ctx; compositor+application workload 259,247 ns / 40 ctx. Timing medians: startup authority 2.31 ms / Lua 57.30 ms / Hypr 5.41 ms / deployment 79.13 ms; map 10.42 ms; first frame 10.46 ms; frame present 100.8 us; broker/ctl/agent 38.4/54.8/59.8 us; capture 400.5 us; reload 50.10 ms; cgroup sampled peak 191,500,288 B, oom_kill 0; paired Hyprland comparison BLOCKED | D235 `perf-baseline-1798689282`, `docs/performance-atlas.md` §10–§20 |
| Pixel-traffic baseline | Deterministic 40x30 fixture, 20x15 partial update at (5,4): client/composed damage **300/300 px, 1,200 B, composition amplification 1.00x**, authority sealed snapshot 4,800 B, full output frame 76,800 px / 307,200 B; D230/D231 steady publication writes **1,264 B** incl. 64 B header vs 307,264 B full (**243.09x**, partial=1/full=0, slots valid=2) for both software and accelerated llvmpipe; nested-presenter runtime bytes `NOT_MEASURED` | D235 `perf-baseline-1798689282`; D230 `perf-baseline-1798677368`; D231 `gl-seam-1798679360`/`perf-baseline-1798679519` |
| Resolution-aware resource accounting | `resolution-court` **5/0** at 320x240, 1920x1080, 2560x1440, 3840x2160 and 5120x2880; independent output/capture classes, 5120 full-output capture returns explicit `capture_too_large`, worker/authority/adapter PSS, lock snapshots and recovery measured | D235 `resolution-court-1798689293`; D228 `resolution-court-1798673028` |
| Accelerated software-GL slice | `gl-seam` **11/0**, nested Mesa surfaceless llvmpipe worker, **101/101** seeded recoveries, explicit 2 s EGL fence wait with `EGL_KHR_fence_sync native=no`, partial 1,200/1,264 B vs full 307,200/307,264 B (243.09x); no hardware scanout or R2/R3 claim | D235 `gl-seam-1798689301`; D231 `gl-seam-1798679360` |
| Extended 100,000-recovery campaign | **100,000 / 100,000**, zero forbidden frames/reconnects/stale accepts (4 × 25,000 shards) | D163 `primitives-campaign-1798512787`, `1798513146`, `1798513507`, `1798513865` |
| Real unmodified Omarchy shell court | D235 fresh **10 passed / 0 failed** (87.47 s, peak 175,751,168 B); D226 adds scoped lock-screen admission (`missing-pam` + labeled `WlSessionLock` harness), D234 real window-rule enforcement | D235 `omarchy-court-1798689171`; D234 `omarchy-court-1798688307`/`-1798688410`/`-1798688605`; D226 `-1798667535`/`-1798667627`/`-1798667743` |
| Real Chromium court | **PASS 11/11 scenarios**, Chromium 159.0.8154.112 agent text `us,de,fr` + 130-char multi-phase exact; non-BMP emoji explicit SKIP (optional browser layer; peak 247,734,272 B) | D204 `browser-court-1798589917` |
| Real GTK3/Qt6/foot courts | **PASS** usability court with real client pids, startup autostart stubs asserted once, lock/monitors `solitaryBlockedBy` truth, de/fr devices/getoption, maximize/fullscreen exact 1/2/0, `us,de,fr` multiline/multi-phase text, `key_repeat` 40/250 first repeat 250 ms and `numeric_keypad default_numlock=on` exact bytes (`gtk3`, `gtk3-multiline`, `qt6`, `foot`); lock-court 4/0; lua-adapter-court 7/0 | D221 `usability-court-1798658259`, `lock-court-1798658271`, `lua-adapter-court-1798658276` |
| Seeded faults court | **PASS**, 101 recoveries each for `copy` and `arena` (1.79 s) | D160 `faults-1798511259` |
| Lab environment check | **PASS** (requested 16 GiB ceiling; effective `memory.max=17,179,869,184`, swap 0, 2 CPUs, 256 PIDs, oom_kill=0, image matches lock) | D237 `doctor-1798692811` |

The two RSS figures are independent no-client ready-state samples under the
same 6,144 KiB ceiling: `budget` waits 0.1 s after `phase=running` before
reading `/proc/<pid>/status`, while `footprint` reads immediately after
`phase=running`; the difference is measurement timing/variance, not a
regression or a second baseline. The D235 table rows are fresh D235 bounded-lab
artifacts except rows explicitly labelled historical (nonblocking reload
latency, Chromium, seeded faults and usability/lock/lua-adapter courts not
rerun in D235). Historical increment notes: D221 changed only the external Hyprland IPC adapter (`src/bin/pikes-compat-hypr.rs`: fully nonblocking bounded fair request/event reactor with explicit deadlines, overload/stall policy, per-peer-pid fixed consistency hold and removed global response-drain barrier), its stress/regression tests, the working-day manifest v2/validator, test-only perf accounting labels/aggregation, non-gating unstripped diagnostic metrics, deliberate measured ceiling revisions (adapter Rust 12,593/12,850, deployment 66,680/68,000, Hyprland stripped 683,368/697,000 B; unstripped reference 3,035,000 B diagnostic) and docs; no authority/renderer/worker/Lua-adapter/dependency/image/diagnose-schema change, and three consecutive `omarchy-court` runs are 9/9 PASS. D219 changed the external Hyprland IPC adapter (`src/bin/pikes-compat-hypr.rs`: bounded deferred request queue, watch-before-request ordering and response-drain event-flush gate), tests and docs: it adds the monotonic working-day manifest/validator, deterministic adapter ordering regression tests, corrected dynamic three-boundary perf accounting including the Lua interpreter, and no authority/renderer/dependency/budget-revision/diagnose-schema change; five consecutive `omarchy-court` runs are 9/9 PASS and the real-shell root cause is documented in `docs/evidence.md` D219. D217 added the Pikes-only whole-deployment baseline court and pure measurement helpers; its original two `omarchy-court` 8/9 timing failures are superseded by the D219 root-cause fix. D215 changed only the external Lua adapter protocol/state/shim/binary and corresponding tests/docs (no authority, renderer or presentation path change); D214 changed only the external Lua adapter rule engine/wire and corresponding tests/docs (no authority, renderer or presentation path change); D213 changed only the external Lua adapter truthful eval/action accounting and eval receive deadline, the bounded rule expression/policy wire with authority deferred placement, and corresponding tests/docs (no renderer/presentation path change); D212 changed only the external Hyprland adapter lock projection/pointer focus, seat repeat constants and locked Num Lock default; D209 changed only the external Lua adapter rule expression/policy wire and authority rule-pin application (no renderer/presentation path change); D208 changed the authority watch primitive and both external adapters (no renderer/authority presentation path change); D207 changed only the external Hyprland IPC
adapter reload path (nonblocking bounded pending transaction; existing
protocol/status counters and diagnose schema unchanged) and the table cites
its fresh budget/footprint, working-day, omarchy-court, usability-court,
lua-adapter-court and full test artifacts; the Chromium row,
100,000-recovery campaign and seeded faults row are cited from
D204/D163/D160 because this increment did not alter those paths. QEMU TCG guest DRM/seat experiments remain synthetic guest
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
  limits, host reserve, image pin and isolation. Fresh D235 result:
  **PASS** (`doctor-1798689039`, `memory.max=17179869184`, image matches lock).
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
  ./lab/run working-day-court    # scripted real-consumer working day (D192-D221)
  ./lab/run perf-baseline        # Performance Atlas three-boundary baseline (Pikes-only, D221)
  ```

  `browser-court` skips cleanly when the optional pinned browser layer has not
  been built; no network phase is run unless explicitly authorized. Fresh D221
  `./lab/run omarchy-court` result: **PASS 9/0** on three consecutive full runs
  (`omarchy-court-1798657978`, `-1798658061`, `-1798658147`; peaks 217-397 MB)
  with the global response-drain barrier removed and the narrow per-peer-pid
  consistency hold retained; the D217 8/9 timing failures were fixed at the
  external adapter ordering boundary and the strict real-shell oracles were
  retained. `./lab/run perf-baseline` writes `perf-baseline-summary.txt`
  (ordered `key=value`) and `perf-baseline-human.txt` under
  `lab/artifacts/<run>/` and reports the D221 Pikes-only three-boundary
  baseline with dynamic descendant discovery including the persistent Lua
  interpreter (`claim=pikes_only`, software-headless 320x240; paired Hyprland
  reference BLOCKED; the third boundary is **Compositor + application
  workload** covering workload clients only, not Quickshell/Omarchy services;
  sums are a conservative aggregate of per-role maxima with a separate
  single-pass sample and cgroup reconciliation side by side).
  `./lab/run working-day-court` (`D192-D235`) runs the scripted real-consumer
  working day offline, writes and prints `working-day-court-summary.txt` under
  `lab/artifacts/<run>/`, and validates manifest v2 while reporting **PASS 36 /
  SKIP 11 / BLOCKED 6 / FAIL 0** across 53 scenarios
  (`classification_counts=verified_parity=0 implemented=36 partial=4 missing=6
  environment_blocked=5 unverified=2 not_applicable=0`; implementation
  `Implemented=36 Partial=7 Missing=8 Not applicable=2`; environment
  `Environment blocked=9 Not applicable=44`)
  (D215 startup autostart stubs run once and never launch a duplicate shell;
  D214 `workspace_modes_runtime` first-frame open rule `60,40,201x159`/
  cascade `96,76,201x159` and dwindle disable; D213 `window_rule_deferred`
  and `workspace_mode_ack_truthful` retained): real
  foot/GTK3/Qt6 editing and terminal keys, DE/FR layouts, agent text input,
  universal clipboard (pinned SUPER+A/C/V/X callbacks with real GTK3/foot and
  `wl-clipboard`), real pinned `omarchy-clipboard-paste-text --universal`
  dispatch through the installed closed callback action (D195; exact GTK3/
  foot/direct-IPC bytes, lock refusal, worker-SIGKILL preservation), window
  management/keyboard resize/special workspace/qconsole pixels (D190),
  pinned window-script focus/tile/split/fullscreen/maximized/width-restore
  dispatch (D194), authority window tags and pre-map rule placement through
  the real pinned config + 7 closed rules with real GTK3/foot exact geometry/
  tags/pixels/worker-SIGKILL preservation (D196; `window_rule_policy` PASS,
  `rules=91` and 23 unsupported in D235), real pinned `omarchy-hyprland-window-minimize`/`omarchy-dock`
  minimize-tag/`special:minimized` hide/restore with exact geometry/pixels,
  eval focus template, worker-SIGKILL/multi-window/old-tag/lock/malformed
  evidence (D197; `minimize_dock_restore` PASS), D201 real pinned
  `omarchy-hyprland-window-transparency-toggle` with per-window opacity/opaque
  rules, exact active/inactive/opaque/dim/group/pin pixels, tag re-evaluation,
  worker-SIGKILL and lock/unlock exact frames (`window_transparency_toggle`
  PASS; `window_blur`/`window_glassy_toggle` SKIP), D202 closed `hyprctl`
  `layers -j`/`instances -j`/`plugin list -j`/`--instance`/four boolean
  getoptions with real 5-layer pinned-jq and instances/plugin/options/instance
  evidence (`hyprctl_read_queries` extended), D203 real pinned `hyprctl
  reload`/`configerrors` bounded transaction with last-known-good/error
  truth and real unmodified shell startup `omarchy-restart-hyprctl` reloads
  (`hyprctl_reload` PASS; reload-guard/restart-theme side effects honest SKIP),
  renderer-worker SIGKILL recovery, lock input isolation,
  unmodified pinned Quickshell shell baseline/events/global-shortcut menu/
  stock clipboard history, closed `hyprctl` reads and real Lua adapter
  reload. SKIP/BLOCKED lines honestly record absent capabilities (browser
  layer not built, file manager, notifications/portal and
  `window_width_notification`, screenshot tools, logind/idle inhibitors,
  live theme apply, physical GPU/DRM/seat/login, plain/`--shift-insert`
  `wtype` path not separately claimed, live differential Hyprland
  reference, `window_rule_unsupported` deferred expressions/pin/idle/
  rounding/titlebar fields (D201 supports opacity rules and proves the stock
  transparency toggle; blur/glassy effects remain SKIP), `dock_glass_sync` external glass/restart side
  effect, `workspace_modes_scrolling` (D210/D214 prove the pinned
  floating/dwindle modes, named open rules and cascade; scrolling and other
  non-dwindle layouts remain SKIP), multi-output/monitor/layer/startup events
  and runtime `hl.config`/`hl.exec_cmd`/`hl.animation` effects — no parity is
  claimed; D214 adds runtime named window rules, negative/workspace/modal
  match, string size/move pairs and stock first-frame open-rule/cascade
  fidelity, D213 adds truthful Lua action acknowledgement/eval tokens, the
  300 ms eval receive deadline and bounded deferred rule-dimension
  re-evaluation, with differential Hyprland geometry/rounding still
  unverified). See `docs/evidence.md` D203/D213/D214 and
  `docs/contracts.md` §104/§113/§114.

- **D203 bounded `hyprctl reload` and truthful `configerrors` (fresh lab
  evidence):** pinned `omarchy-restart-hyprctl` (`--instance 0` outside a
  session, `hyprctl ... reload`), its shell bar/dock `sync_glass` startup
  callers, and pinned agent `reload`+`configerrors` expectations now have a
  closed external-shim/adapter surface: authority single-flight transaction
  (4000 ms adapter deadline, 5000 ms ctl waiter, locked reject preserving
  lock isolation, connected+installed adapter requirement, worker/disconnect/
  replacement cancellation, bounded stale/malformed outcome rejection);
  external real-Lua adapter `reload <token>` executes the existing bounded
  candidate prepare/validate/atomic-install path and replies exactly one
  closed `reload_ok <token>`/`reload_error <token> <reason>`, atomically
  swapping (generation/counts, old timer/callback cancellation, once-only
  `config.reloaded`) or retaining last-known-good on rejection/timeout/
  malformed/hostile config; plain `configerrors` returns empty stdout exit 0
  clean or one bounded `config error: <code>` line for the last failed
  reload/install without config contents (`-j`/extra args rejected,
  `--instance` mismatch bounded nonzero). Fresh evidence:
  `lua-adapter-court-1798585357` PASS 3/0 (real Lua 5.5.1 + real pinned
  config + real private-PATH shim + real foot `40,50,200x120` rule/tag/input;
  malformed `lua_error`; hostile `lua_timeout` with 2 ms authority input;
  old timer/callback cancellation; worker-SIGKILL preservation; locked
  reject/isolation; post-unlock reload);
  `working-day-court-1798585952`/`-1798585991` **28 PASS / 12 SKIP / 6
  BLOCKED / 0 FAIL across 46** (`hyprctl_reload` PASS with real pinned shim,
  `--instance 0`/match/wrong reject, valid/malformed/restore, `configerrors`
  truth, startup pinned reloads); `test-1798586121` 669/0/52;
  `budget-1798586206` PASS (adapter Rust 8,710/8,890 after measured revision;
  Lua adapter 4,515,168/4,610,000 B unstripped after measured revision; all
  other ceilings unchanged/passing) and `footprint-1798586242`
  `budget_verdict=yes`, all `oom_kill=0`, `memory.max=17179869184`.
  Non-claims: no `hyprctl eval`/`keyword`/arbitrary Lua or commands in
  authority; reload-guard eval side effects and Python typing helper not run;
  no physical GPU/DRM/seat/login, multi-instance or differential/full
  certification. See `docs/evidence.md` D203 and `docs/contracts.md` §104.

- **D202 closed hyprctl layers/instances/plugin-list/extended-options (fresh
  lab evidence):** pinned `omarchy-hyprland-workspace-layout-toggle:102-103`
  (`plugin list -j` + `jq -e 'any(.[]?; .name == "hyprbars")'`),
  `omarchy-debug-idle:42-50` (`layers -j` namespace/pid/x/y/w/h),
  `omarchy-restart-hyprctl`/`omarchy-restart-shell`/`omarchy-theme-set-herdr-
  machines` (`instances -j` instance/pid/wl_socket/time + `--instance`), and
  `omarchy-hyprland-reload-guard` / `omarchy-hyprland-software-rendering`
  boolean getoptions + dotted aliases now have closed truthful support:
  additive `omarchy-state` `pid`/`wl_socket`/`session_time`/10-field
  `layer=` lines (strict shared parser, bounded 32 surfaces, 16 KiB cap
  unchanged), nested monitor/levels `j/layers` from authority `LayerRegistry`
  (mapped only, `pid:0` honest unknown, synthetic deterministic address,
  geometry/onscreen/order, locked onscreen false/unmap filtered), single
  truthful `j/instances` entry, local `plugin list -j` `[]`, bounded
  `--instance <name>`/`0` current-instance matching with fail-closed mismatch/
  malformed/unavailable, and four closed false boolean getoptions. Fresh
  evidence: `working-day-court-1798583736`/`-1798584015` **27 PASS / 12 SKIP /
  6 BLOCKED / 0 FAIL across 45** with real 5-layer JSON + pinned jq shape,
  instances pid/socket/time/env-less/`--instance 0`/wrong reject, plugin `[]`
  + pinned jq false, options false, matching `--instance` getoption and honest
  reload-guard/restart-theme SKIPs; `hypr_ipc_adapter` 10/0 real layer-client +
  authority/state test; `test-1798584044` 667/0/51; `budget-1798583859` PASS
  (authority 46,171/47,050; adapter Rust 8,476/8,650; deployment 61,112/62,000;
  Hyprland adapter 2,279,192/2,330,000 B unstripped and 588,416/600,000 B
  stripped; documented measured revisions) and `footprint-1798583874`
  `budget_verdict=yes`, all `oom_kill=0`. Non-claims: no Hyprland plugin ABI/
  loading, no client layer pids, no destructive script side effects, no
  multi-instance scope, no physical/differential/full certification. See
  `docs/evidence.md` D202 and `docs/contracts.md` §103.

- **D198 bounded window grouping (fresh lab evidence):** pinned stock group
  binds (`tiling.lua:88-106`: `group.toggle` 1, `window.move`
  out_of_group 1/into_group 4, `group.next` 3, `group.prev` 3,
  `group.active` 1..5) now install as closed native records
  (`group_toggle/next/prev/move_out`, `group_active:1..8`,
  `move_into_group:<direction>`); at D198 pinned install was **230 records =
  84 native + 95 aliases + 51 globals, 22 skipped**
  (`callback_expression:8,dispatch:3,focus_monitor:2,keys_unsupported:8,
  window_resize:1`). **D227 raises current install truth to 232 records = 86
  native + 95 aliases + 51 globals, 20 skipped**
  (`callback_expression:8,dispatch:2,focus_monitor:2,keys_unsupported:8`):
  stock `SUPER+mouse:272` drag and `SUPER+mouse:273` resize with exact
  `{mouse=true}` install as native interactive actions and the authority
  implements interactive floating drag/resize with pinned border-grab,
  threshold, clamp, lock-cancel and worker-SIGKILL preservation (tiled
  drag/resize remains an explicit bounded refusal; see `docs/decisions.md`
  D227 and `docs/contracts.md` §123). Pure authority groups
  are bounded (8 groups/workspace, 8 members/group, tiled-only): one tile
  cell, only active member composed/configured/focused, inactive hidden with
  metadata retained; toggle/map-join/cycle/active/move-in/out/collapse/float/
  workspace/special/recovery/lock invariants tested with real SHM configured
  bindings and real foot + real pinned Lua adapter (`usability-court-
  1798576301`/`-1798576682`; `working-day-court-1798576313`/`-1798576691`
  24 PASS / 6 SKIP / 6 BLOCKED / 0 FAIL across 36 with exact
  `12,12,296x216` vs `12+141,167+141` geometry, pixel and typed focus
  oracles, worker SIGKILL and `window_grouping_visual` SKIP).
  `lua-adapter-court-1798576860` PASS, `omarchy-court-1798576969` 9/0,
  `lock-court-1798577062` 4/0, `wm-court-1798577063` 2/0,
  `capture-court-1798577064` 1/0, `test-1798576715` 647/0/50,
  `budget-1798576775`/`footprint-1798576786` PASS (authority 45,296/45,700;
  adapter Rust 6,536/6,560; Lua shim 1,269/1,270; deployment 58,244/58,900;
  all binary ceilings unchanged), all `oom_kill=0`. Group visual chrome/
  animations/plugins, runtime `hyprctl`/Lua group dispatch and drag/mouse
  group visuals remain SKIP/unimplemented. See `docs/evidence.md` D198 and
  `docs/contracts.md` §99.

- **D201 per-window opacity rules and stock transparency toggle (fresh lab
  evidence):** pinned `o.transparent_window` rules (`0.985 0.96`, `1 1`,
  `0.75 0.75`, `1.0 override 1.0 override`, independent `opaque` override)
  now evaluate pre-map and on bounded tag changes in the authority, with
  active/inactive thousandths chosen from D188 ordinary focus truth, exact
  software/GL/worker XRGB dim+opacity/border and premultiplied ARGB alpha
  composition (damage recompose equal, reuse checks include opacity/dim,
  IPC v9), and exact survival of worker SIGKILL and lock/unlock frames.
  Closed Hyprland adapter/`hyprctl` surfaces add address-only `getprop
  opacity|opacity_inactive` (`1`/`0`/trimmed decimal) and `set_prop opaque
  true|false|toggle` -> `omarchy-set-window-opaque`; `omarchy-state` adds
  `window_opacity=KEY,active,inactive,opaque`. Real pinned
  `omarchy-hyprland-window-transparency-toggle` proof in `working-day-court`
  scenario `window_transparency_toggle` (`working-day-court-1798582997`/
  `-1798583024` **27 PASS / 10 SKIP / 6 BLOCKED / 0 FAIL across 43**):
  pinned base **74 rules/47 unsupported** at D201 (D209 now **74/36**;
  opacity supported, no opacity reason) and window-opaque **75 rules/47
  unsupported** at D201 (75/36 at D209), getprop
  0.985/0.96 -> 1/1 -> 0.985/0.96, active 985/inactive 960/opaque-source
  exact pixels, real GTK tag re-evaluation, toggle/pin/special-dim/group
  exact oracles, worker SIGKILL, exact opaque lock frame, locked script
  no-op/dispatch refusal and exact unlock restore; honest `window_blur` and
  `window_glassy_toggle` SKIP (blur/glass not rendered).
  `compat_lua_adapter` real-SHM opacity/recovery/lock test,
  `hypr_ipc_adapter` getprop/set_prop real-shim test, `omarchy_commands`
  bounded control tests; `test-1798582877` 665/0/51,
  `budget-1798582927` PASS, `footprint-1798582963` `budget_verdict=yes`, all
  `oom_kill=0`. See `docs/evidence.md` D201 and `docs/contracts.md` §102.

- **D200 persistent Lua event callbacks, live queries and closed dispatch
  (fresh lab evidence):** the external real-Lua adapter now executes pinned
  allowlisted `hl.on` callbacks (`window.open/destroy/move_to_workspace/
  update_rules/active/fullscreen`, `workspace.special_active/created`,
  `config.reloaded`; pinned `unique_events=8 registrations=12`, 11 monitor/
  layer/startup events deferred/counted), serves bounded live
  `get_active_window`/`get_window`/`get_windows({tag|class|title})`/
  `get_workspace`/`get_workspace_windows`/`get_workspaces`/
  `get_active_workspace`/`get_active_monitor`/`get_monitors`/`get_monitor`
  queries and accepts closed callback `focus`/`window.tag/center/move/resize/
  float/fullscreen` dispatch mapped to existing closed authority ctl commands
  (max 64 actions/callback). Events come from the shared bounded
  `omarchy-state` diff driven by the D208 generation-stamped `omarchy-watch`
  long-poll only while callbacks are registered (no watch/polling without
  callbacks), with ordered bounded queues, lock suppression, reload
  old-callback cancellation + `config.reloaded`, worker-SIGKILL baseline/
  state preservation and pcall-redacted errors; runtime `hl.config`/
  `hl.exec_cmd`/`hl.workspace_rule`/`hl.animation` remain explicitly ignored/
  counted. Real proof: `lua-adapter-court-1798579868` PASS 2/2 (pinned
  qconsole/pop callbacks ok, live queries, real GTK3/Qt6/foot exact geometry/
  tags/pixels, lock, worker kill, hostile redacted) and `working-day-court-
  1798579825`/`-1798580033` **26 PASS / 8 SKIP / 6 BLOCKED / 0 FAIL across
  40** (`lua_event_callbacks` PASS with `40,50,200x120`/`60,60,200x120`/
  timer `70,70,180x100` geometry and tags `d200-gtk,d200-qt,moved2,special,
  fullscreen,unfull`; honest `workspace_modes_callbacks` SKIP).
  `test-1798579976` 657/0/51, `budget-1798580079` PASS,
  `footprint-1798580099` `budget_verdict=yes`, all `oom_kill=0`. See
  `docs/evidence.md` D200 and `docs/contracts.md` §101.

- **D199 bounded pop-out window workflow (fresh lab evidence):** pinned
  `omarchy-hyprland-window-pop` now executes end-to-end through the private
  `hyprctl` shim: bounded floating-only authority pin state visible on every
  workspace above regular layers and undimmed over specials, checked/clamped
  absolute floating resize/move, usable-area center and `alter_zorder
  top|bottom`, truthful `window_pin`/Hypr JSON `pinned`, closed adapter
  pin/geometry/z-order forms and bounded non-JSON `hyprctl --batch` (<=16
  chunks, one `ok`/bounded error line per command). Real foot proof:
  `working-day-court-1798577966`/`-1798578295` (25 PASS / 7 SKIP / 6 BLOCKED /
  0 FAIL across 38; default `2,28,316x210`, explicit `42,62,196x116`, batch
  `6/6 ok`, pin/tag/floating/JSON truth, workspace-2 visibility/pixels,
  worker-SIGKILL frame/state recovery, exact unpin restore, lock refusal,
  bounded malformed batch, `window_pop_legacy_fallback` SKIP).
  `test-1798578080` 651/0/50, `budget-1798578355` PASS,
  `footprint-1798578353` `budget_verdict=yes`, all `oom_kill=0`. Stock legacy
  fallbacks and rule `pin=true` remain SKIP/unimplemented. See
  `docs/evidence.md` D199 and `docs/contracts.md` §100.

- **Explicit network phases are separate:** `image`, `fetch`, `browser-image`
  and `compat-image` build/fetch pinned artifacts or dependencies and require
  explicit authorization. Normal build, tests, courts and campaigns run
  offline with `--network=none`; artifacts are written under
  `lab/artifacts/<run>/` (gitignored). Commands are serialized and bounded.

Never run cargo, tests, Docker or QEMU directly on the host; see `AGENTS.md`
and `./lab/run help`.

## Current compatibility limitations

- **Drop-in compatibility is OPEN / NOT MET** and the current checkout is a
  bounded, headless software-only laboratory implementation; Pikes is still
  not a drop-in Omarchy replacement.
- **D222–D234 status (D235):** delivered bounded slices are Hyprland-faithful
  framing/burst admission (D223; ~204 speculative lines deleted, burst 80/80,
  residual synchronous authority stall 2,050 ms/1,750 ms recorded as open),
  lock configure synchronisation + protocol classifications/coverage (D224;
  lock 25/25, IPC baseline 36/65 and pinned source 38 builtin inventory),
  session-owned app launch (D225; bounded 128 children replacing adapter 16),
  scoped lock-screen admission (D226; real shell `missing-pam` + labeled real
  Quickshell `WlSessionLock` harness; full PAM Environment blocked),
  mouse drag/resize and 232 binding records (D227), resolution accounting
  320x240..5120x2880 (D228), damage composition 1.00x (D229),
  damage-proportional publication 1,264 B vs 307,264 B software and accelerated
  llvmpipe (D230/D231; GL fence `native=no`, 101/101 recoveries), stock
  scrolling layout (D232), standard `zwp_idle_inhibit_manager_v1` (D233) and
  five pinned window-rule enforcements with pinned `rule_unsupported` 36→22
  (D234). Mandatory Compatibility Atlas contracts, full visual
  effects/animations/blur/shadows/rounding/decorations/groupbar, remaining
  window-rule fields and advanced scrolling options, complete protocols
  (screencopy/wlr-screencopy/ext-image-copy-capture, linux-dmabuf/explicit
  sync, Xwayland, IME, portals, DnD, notifications, multi-output/fractional
  scaling, cursor/keymap), PAM/logind, physical GPU/DRM/seat, pinned
  differential Hyprland oracle, performance certification and Docker Compose
  distribution remain OPEN/BLOCKED. No performance superiority or differential
  claim is made.
- No physical GPU/DRM/KMS/scanout, physical input/seat/logind/VT/PAM/login;
  guest DRM/seat courts are synthetic QEMU TCG evidence only. D231 is a
  feature-gated Mesa surfaceless llvmpipe software-GL contract slice only; real
  DMA-BUF import/export, `zwp_linux_dmabuf_v1`, `linux-drm-syncobj-v1`, native
  out-fences, physical scanout and hardware R2/R3 recovery are not implemented.
- No full Hyprland config/window-rule/monitor/multi-output/fractional-scaling/
  IME/Xwayland support. Only a bounded external real-Lua
  adapter and a closed Hyprland IPC/`hyprctl` subset exist, and the Hyprland
  C++ plugin ABI is permanently excluded. D200 executes only the closed
  single-output allowlisted Lua event callbacks/live queries/closed dispatch;
  monitor/layer/startup/multi-output events, workspace-mode runtime rules,
  runtime `hl.config`/`hl.exec_cmd`/`hl.animation` and arbitrary Lua/eval in
  the authority remain explicitly deferred/ignored. D213 makes Lua eval/action
  results truthful (closed `ok`/`err rejected`/`err partial`/`err lua_error`/
  `err uncertain`/`err partial_uncertain`/`err timeout_uncertain`/`err cancelled`
  and existing refusal tokens; no atomic rollback of partial application or
  external Lua filesystem effects is claimed), bounds eval request receive to
  300 ms, and treats unknown `window_w`/`window_h` as a typed error with bounded
  deferred post-map re-evaluation (differential rounding against live Hyprland
  remains unverified). D201 adds closed
  per-window opacity rules/active-inactive/opaque override, exact renderer
  alpha composition (XRGB dim+opacity/border, premultiplied ARGB, damage
  recompose) preserved across worker SIGKILL/lock, bounded tag-triggered
  rule re-evaluation and real pinned transparency-toggle/getprop/set_prop
  proof (base 74 rules/47 unsupported at D201, 74/36 at D209; window-opaque
  75/47 at D201, 75/36 at D209); blur,
  backdrop-filter and frosted glass remain unrendered and explicitly SKIP.
  D199 adds bounded stock pop-out
  window workflow (floating-only pin visible across workspaces/above regular
  layers, absolute clamped resize/move/center, floating z-order, truthful
  JSON pin/geometry and bounded `hyprctl --batch` dispatch; no legacy
  fallback forms, rule `pin=true`, visual decoration/animations or
  multi-monitor pinned coordinates). D198 adds bounded stock window
  grouping (one cell per group, active member only visible/focused, bounded
  toggle/cycle/active/move-in/out, closed native tokens, hidden-member and
  worker-recovery/lock invariants; no visual group chrome/titlebar/plugin or
  runtime group dispatch). D197 adds the closed stock
  minimize-to-dock/dock-restore slice (`hl.dsp.window.tag` ->
  `omarchy-tag-window`, explicit-address `special:minimized` move,
  exact pinned `hyprctl eval` focus-template translation to closed
  `hl.dsp.focus({ workspace })` with no Lua/pointer warp, truthful tags/
  workspace JSON and special `createworkspacev2` ordering; real script,
  worker-SIGKILL, multi-window, lock/malformed and exact geometry/pixel
  proof; general eval/Lua, pointer warp and dock glass/restart remain
  explicitly unimplemented/SKIP). D196 adds authority-owned window
  tags and a bounded pre-map placement policy for the closed pinned slice
  (`+/-tag`, `float`, `center`, literal `size`/`move`, `border_size`,
  `fullscreen`, `maximize`, `tile=true`, `no_initial_focus`; match
  `class`/`title`/`initial_title`/`tag`) evaluated by the external Lua
  adapter from the pinned config (74 base rule records; 51 unsupported
  properties counted in D196, 47 in D201 with opacity supported, 36 in D209
  after size/move expressions and pin; 200 ms/
  4-pending fallback; truthful Hypr JSON `tags`
  and runtime `pinned`), proven with real GTK3/foot/worker-SIGKILL
  oracles. D195 closes `hyprctl dispatch
  o.universal_paste` through the installed closed Lua callback action alias
  (only closed shim `symbol universal_paste <id>`, protocol v5 `hello 5` since D206 (v4 at D195)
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
  workspace modes/`get_windows({tag})`, runtime `hl.config`, monitor-relative
  rule expressions, pin/idle_inhibit/no_screen_share/no_focus/rounding/
  no_shadow/no_anim/keep_aspect_ratio rule effects (D201 closes opacity/
  opaque rules and the stock transparency toggle), dynamic
  workspace-mode rules, titlebar/hyprbars fields, arbitrary script symbols/
  actions, clipboard image/sweep/persist, `jis.lua` `KP_Add`/`asciicircum`,
  real IME/Fcitx and XWayland remain explicitly unimplemented/deferred.
- No general Quickshell plugin support, `omarchy-shell` CLI IPC, `applyTheme`
  or full menu-item functionality; the real-shell courts cover the documented
  pinned subset only.
- No Firefox, Electron or general browser compatibility; Chromium is a single
  pinned optional layer for the bounded court. Mousepad is absent / NOT RUN.
- Visual effects remain unimplemented: animations, rounding, blur,
  backdrop-filter, frosted glass, shadows, glow, wobble, decorations/groupbar
  are renderer-owned and not rendered; D201 renders bounded per-window opacity
  alpha composition, D229–D231 add damage-proportional composition/publication
  on the software and bounded llvmpipe workers only, and D234 implements five
  named window-rule properties with the remaining fields counted unsupported.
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
- No physical, hardware-accelerated or hardware-recovery claim; only
  software-headless, bounded llvmpipe software-GL contract slices and labeled
  synthetic guest evidence exists. All gates remain OPEN/BLOCKED as listed in
  the D235 programme status.

## Documentation

- `TODO.md` — concise remaining programme (P0/P1/P2) linked to the
  Compatibility Atlas, contracts and gates (post-D235), including the D235
  final D222–D234 reconciliation and remaining release gate.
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
