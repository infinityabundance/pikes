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
today. D200 executes persistent pinned allowlisted `hl.on` event callbacks
(with bounded live window/workspace/monitor queries and closed callback
window/focus dispatch through existing closed authority commands) in the
external real-Lua adapter, proven with real pinned config, real GTK3/Qt6/foot
windows, reload/lock/worker-SIGKILL and hostile-callback oracles; multi-output
monitor focus/removed and runtime workspace rules/config remain explicitly
deferred/counted. D215 adds bounded startup/session hooks, `layer.opened`/
`layer.closed`, `monitor.added`/`monitor.layout_changed`/`monitor.focused`/
`monitor.removed` and `workspace.move_to_monitor` support with once-only
initial `monitor.added` then `hyprland.start`, applies validated bounded
`hl.env` entries to adapter-spawned commands with atomic reload swap, and
executes bounded runtime `hl.exec_cmd`/`hl.dispatch(hl.dsp.exec_cmd(...))`
children with lock/child-limit/process-group/env/bounded-log handling; real
pinned autostart runs through private recording stubs for the startup command
names so composite courts never launch a duplicate shell, with real command
and env execution proven by custom configs. D217 adds the first executable
Performance Atlas slice (`./lab/run perf-baseline`, Pikes-only
software-headless 320x240): it verifies config/adapter/geometry/frame/input/
reload/capture/pixel-traffic oracles on a real pinned-config deployment
(authority + worker + real external Lua/Hyprland adapters + real GTK3/foot
clients), then measures the verified same-session process-tree PSS/RSS/USS/
shared/private, 1000 ms idle CPU/context switches, startup/window/first-frame/
frame/input/capture/reload latency distributions and the partial-damage vs
full-frame pixel-traffic baseline; paired Hyprland comparison remains BLOCKED
(no authorized pinned reference image) and no physical/input-to-photon claim
is made. D219 replaces count-based working-day assertions with the versioned
monotonic acceptance manifest (`lab/compat-requirements/working-day-manifest.tsv`,
52 scenarios; exact set/minimum-rank/reason/summary validation), fixes the
intermittent real-shell dock disappearance at the external Hyprland adapter
boundary (bounded deferred request writes + watch-before-request ordering +
250 ms response-drain event-flush gate; root cause was Quickshell parsing a
stale `j/clients` response after `closewindow`, resurrecting a transient
toplevel that tucked the stock dock), and corrects whole-deployment perf
accounting with dynamic descendant discovery including the persistent Lua
interpreter and three nested boundaries (Authority, Complete compositor,
Complete desktop workload clients) plus cgroup reconciliation. No authority/
renderer change, no new dependency/budget revision/schema field; paired
Hyprland comparison remains BLOCKED. D221 replaces the D219 global response-drain starvation barrier in the external Hyprland IPC adapter with fully nonblocking `poll(2)` POLLIN/POLLOUT request/event state machines, bounded fairness budgets/queues and explicit deadlines (500 ms receive/admission, 40 ms unknown-request settle, no 2 s wait, 1000 ms response write, 250 ms post-write drain, 4 KiB accepted-socket `SO_SNDBUF`), explicit overload rejection/eviction at the 16-request ceiling, stalled-client disconnect, bounded 8-event-subscriber queues with drop/reject accounting and recovery, and a narrow per-`SO_PEERCRED`-pid fixed 250 ms consistency hold that overlapping requests never extend and that never holds another process (closure is a bounded proxy, not a protocol ack). Under two overlapping slow readers unrelated event latency is baseline median 117 us/worst 161 us vs stress median **243 us**/worst **395 us** with 5/5 events delivered during the 420 ms storm (pre-fix D219 baseline 99/121 us vs stress 340,002/340,025 us, 0/5); three consecutive `omarchy-court` runs remain 9/0 PASS. The working-day manifest is now v2 with seven-way classification (`verified_parity=0 implemented=34 partial=3 missing=5 environment_blocked=8 unverified=2 not_applicable=0` across 52; `theme_live_apply` = Missing implementation + Environment blocked), orthogonal implementation/environment fields, a monotonic promotion/regression gate and no real-manifest non-PASS assertion (target: entirely green manifest). Perf accounting renames the third boundary to **Compositor + application workload** (Quickshell/Omarchy services not launched), labels sums as a conservative aggregate of per-role maxima with a separate single-pass sample, and keeps cgroup reconciliation side by side; unstripped binary sizes are demoted to non-gating diagnostic metrics. No authority/renderer/worker/Lua-adapter/dependency/image/diagnose-schema change; paired Hyprland comparison remains BLOCKED. D201 adds authority-owned per-window active/inactive opacity
thousandths and an independent opaque override from the pinned
`o.transparent_window`/`window-opaque` rules, exact renderer/worker alpha
composition (dim/border/ARGB/damage/recompose) surviving worker SIGKILL and
lock/unlock, bounded tag-triggered rule re-evaluation, and closed `getprop`
opacity / `set_prop opaque` + real pinned
`omarchy-hyprland-window-transparency-toggle` proof; blur/glassy effects remain
unrendered and explicitly SKIPped. D202 closes the next pinned `hyprctl`
consumer set through the external shim: truthful `layers -j` (nested
monitor/levels JSON from authority `LayerRegistry`, `pid:0` honest unknown,
geometry/onscreen/order, locked/unmap truth), single truthful `instances -j`
(authority pid/wl_socket/session time + adapter signature), `plugin list -j`
`[]`, bounded `--instance <name>`/`0` current-instance matching, four extended
boolean getoptions (truthful false), and additive bounded `omarchy-state`
layer/pid/socket/time lines, proven with a real layer client, real
unmodified-shell pinned-jq queries and strict malformed/wrong-instance
rejections (reload/restart/theme side effects honestly SKIPped). D203 closes bounded `hyprctl reload` (and `--instance` matching) as a single-flight authority/Lua-adapter transaction with a 4000 ms deadline, atomic candidate swap, last-known-good retention on rejection/timeout/malformed/hostile config, old timer/callback cancellation, once-only `config.reloaded`, lock reject/isolation and worker-recovery/disconnect cancellation, plus truthful plain `configerrors` (clean empty or bounded `config error: <code>`, no config contents/secrets), proven through the real Lua 5.5.1 adapter, real pinned config, private-PATH `hyprctl` shim, real foot rule/tag/input, real unmodified shell startup `omarchy-restart-hyprctl` reloads, lock/worker-SIGKILL/hostile-loop evidence; reload-guard eval side effects and the Python typing helper remain honestly SKIP/blocked. D204 replaces the D189 temporary text keycode scheme with a bounded 48-key ordinary input pool (XKB 10..=65, excluding structural/modifier keys), reserved Return/Tab keycodes with real keysyms, and up to 9 ONE_LEVEL keymap phases inside one atomic authority transaction (≤1024 UTF-8 bytes, ≤432 distinct, explicit rejection before any delivery), delivering ordered press/release pairs directly through `keyboard.key` so configured bindings/global shortcuts never fire, then restoring the human keymap and real modifiers/held state without mutating authority input state. Real read-back proves exact multiline/Unicode/punctuation payloads under compiled `us`/`de`/`fr` in GTK3, GTK3 multiline TextView, Qt6, foot and unmodified Chromium 159 (Chromium non-BMP emoji honestly SKIP due to an observed Chromium host converter limitation); lock/focus/no-target refusal, worker-SIGKILL recovery, redaction and `delivery=dispatched`/`acceptance=unconfirmed` are preserved. D205 fixes reviewer P0 truthfulness findings in the external `hyprctl`/`hypr_ipc` adapter: live per-request `monitors -j` lock fields (`locked`/`lockPhase`, bounded `err monitors unavailable` when authority is lost, never a stale cached lock answer), accept-time `SO_PEERCRED` verified pids for `clients`/`activewindow`/`layers`/state (`pid:0` only for mock/unverifiable peers), live authority-backed closed `getoption` values (effective `general:gaps_out` int+css, WM layout, installed keymap layout/variant, truthful booleans/rounding; unknown values refused) and installed-keymap `devices -j` (default US, real input-source compiled de(nodeadkeys)/fr, unknown honest empty), and exact `fullscreen`/`fullscreenClient` 0=None/1=Maximized/2=Fullscreen through JSON/state/Lua. Real unmodified shell Style now applies live authority gaps (pinned config 10 -> panel 399 px/x=-79; default 0 -> 394/-74), verified in GTK3/Qt6/foot/unmodified-shell courts plus lock/wm/capture/lua-adapter courts and full/budget/footprint checks; lock court passes 4/0 with no lock failure reproduced, and an unrelated cumulative-accepted race in omarchy court was corrected to non-regression with unchanged active connection ids. D206 makes reload commit and adapter runtime activation explicit protocol v5 boundaries: authority validates/stages candidates without activating (`ok stage`), commits atomically only on adapter `activate` (rolling back all pre-commit failures to last-known-good), adapter swaps/cancels old runtime and emits `config.reloaded` once then acknowledges `active I R`, success is explicit `ok reload activated gen=G`, and post-commit activation-ack loss is explicit `committed_activation_failed` in ctl result/status/configerrors/hyprctl rather than a plain rejection; deterministic fake-adapter and real Lua lab-hook faults cover prepare/staged/committed boundaries, worker SIGKILL (pre-commit rollback, committed completion), disconnect, lock, malformed/hostile candidates, reconnect convergence, with two passing working-day runs and a passing lua-adapter 4/0/full/budget/footprint 16 GiB lab 673/0/53. D207 moves the external Hyprland IPC adapter's `hyprctl reload` off the blocking request path into one bounded pending transaction using existing D206 authority reload semantics: while a slow/hostile reload is pending, real `hyprctl` status/workspaces/clients/monitors queries, duplicate `err reload busy`, dispatch, ordered event-socket events and polling continue promptly (measured 3–5 ms in the real Lua+Hyprland+shim court and 5–6 ms in the default adapter suite), client disconnect clears pending and ignores late outcomes, authority timeout remains bounded, and protocol/diagnose schema are unchanged. D208 replaces the 100 ms `omarchy-state` polling in both external adapters with a bounded generation-stamped native `omarchy-watch <known_generation> <timeout_ms>` long-poll feed on the private ctl socket (50..=2000 ms, one pending watch per connection, 8-connection cap, timer-hook deadline, generation-change immediate wake, full-close cancel, unchanged 32 KiB cap, byte-compatible `omarchy-state`, `state_generation=N` on watch responses; title/app_id/pointer generation coverage added), makes the Hyprland IPC adapter event-driven `poll(2)` with pending watch/reload and bounded reconnect backoff, and makes the Lua adapter watch only while callbacks are registered. Same-test pre/post measurements show Hyprland open/title event latency 95/101 ms → 2/5 ms with idle adapter CPU/context switches 1,570,773 ns / 348 → 0 / 0 per 1000 ms (authority 1,238,768 ns / 10 → 0 / 0), and Lua adapter+Lua-child callback 101 ms → 2 ms with idle CPU 1,897,977 ns → 149,582 ns and switches 47 → 20 per 1000 ms; no-callback Lua opens no watch (`control_accepted_delta=1` over 2300 ms). D209 adds bounded monitor/window-relative window-rule `size`/`move` expression evaluation to the external Lua adapter (closed arithmetic grammar, deterministic round-half-away-from-zero pending a live differential reference, size-before-move `window_w`/`window_h`, 20-field rule line with legacy 6/16/17/19 parsing, explicit monitor dimensions in 8/9-field policy requests with legacy 6/7 fail-closed, and 15-field policy results with `pinned`), applies authority rule `pin=true` only to floating windows (visible across workspaces, preserved across worker SIGKILL), and proves the real unmodified pinned `WebcamOverlay-small` rule through real Lua 5.5.1 + Hyprland adapter + GTK3/foot fixtures (`242,157,38x43` outer / `244,159,34x39` inner with pinned border 2, `pinned:true`, `no_initial_focus`, workspace-2 visibility/pixels, worker recovery); pinned base `rule_unsupported` drops **47 -> 36** with the remaining deferred fields honestly SKIPped. D210 runs the unmodified pinned floating workspace layout end-to-end through the persistent external Lua runtime: a validated private `lua-eval.sock` accepts the strict `workspace_mode <1..10> <dwindle|floating|scrolling>` request with same-uid peer check and bounded 1000 ms invoke, the `hyprctl` shim accepts only the exact pinned `o.workspace_mode({ workspace = "N", mode = "M" })` template (focus template unchanged), runtime `hl.on`/`hl.workspace_rule` closed dwindle no-op and relative/absolute window moves execute, and a new closed `omarchy-float-move-rel` moves floating windows from the effective outer rect; real `omarchy-hyprland-workspace-layout-toggle floating/current/default` save/reload and float/tag the existing foot (`58,38,204x163` outer / `60,40,200x159` inner), a new window is arranged by the runtime `window.open` callback, toggling back to dwindle restores exact tiled split geometry/tags, and locked/scrolling/malformed refusals, worker-SIGKILL preservation and focus-template coexistence are proven; scrolling/other non-dwindle layouts, dynamic open/runtime window rules, first-frame cascade and titlebars/visual effects remain honestly SKIPped/deferred. D212 fixes four reviewer-confirmed interaction defaults: the external Hyprland adapter now reports truthful `solitaryBlockedBy` (`["LOCK"]` for locked/engaging/lost, `[]` unlocked) from the live authority snapshot so the unmodified pinned `omarchy-hyprland-session-locked` exits 1/0/1/0 across unlocked/locked/unlock/lost (including worker recovery); pointer clicks and stock `input:follow_mouse=1` hover focus ordinary tiled/floating windows through the existing atomic WM focus transition without stealing layer/popup/grab/lock focus; `wl_keyboard.repeat_info` and the repeating-binding scheduler share stock `repeat_rate=40`/`repeat_delay=250` with no duplicate app key events; and locked Num Lock now defaults on from the installed keymap's own Num_Lock modifier mapping across startup, keymap installs and new keyboards with explicit modifier overrides preserved. Real pinned proof: working-day court **32 PASS / 12 SKIP / 6 BLOCKED / 0 FAIL across 50** (`lock_reporting` exits 1/0/1/0, `pointer_focus` real typed `abcdf`, `numeric_keypad default_numlock=on` exact bytes), default suite 690/0/55, usability/layer/lock/lua-adapter/omarchy courts pass, and budgets pass with no ceiling revision. D213 fixes three reviewer-confirmed P0/P1 truthfulness gaps: the external Lua adapter now accounts per-invocation operation outcomes (`accepted`/`rejected`/`uncertain`) and returns only a closed truthful eval token (`ok`, `err rejected`, `err partial`, `err lua_error`, `err uncertain`, `err partial_uncertain`, `err timeout_uncertain`, `err cancelled`, plus existing setup/refusal tokens) so a successful `pcall` can never report false success and `hyprctl eval` succeeds only on exact `ok` (the stock workspace layout toggle saves no mode file on rejected/partial/uncertain/timeout/cancelled eval, and no atomic rollback is claimed); it adds a 300 ms accept-to-complete eval-socket receive deadline with no busy-spin and clean timeout/disconnect cleanup; and bounded rule expressions now treat unknown `window_w`/`window_h` as a typed error rather than zero, carry real inner logical window dimensions in post-map/tag/deferred policy requests, and schedule one bounded deferred post-map re-evaluation/placement with explicit unsupported accounting on lock/destroy/move-away/stale outcomes (legacy wire accepted; differential rounding against live Hyprland remains unverified). Real pinned proof: working-day court **34 PASS / 12 SKIP / 6 BLOCKED / 0 FAIL across 52** (`window_rule_deferred` final geometry `67,10,213x160` after pre-map unknown `deferred=1` and post-map `213x160`, `workspace_mode_ack_truthful` invalid action `err rejected` with bounded eval failure and no saved mode file), default suite 694/0/55, usability/layer/lock/lua-adapter/omarchy courts pass, and budgets pass with deliberate measured authority/adapter SLOC ceiling revisions and no other ceiling change. D214 completes the pinned `workspace-modes.lua` open-rule workflow in the bounded external adapter: closed `workspace` (`1..=10` exact or `r<a-b>`) and `modal` match keys, `negative:` class/title patterns over bounded non-capturing groups, named rule identity with same-name replacement and `enabled=false` disable/removal, a legacy-compatible 26-field rule line, string `size`/`move` expression pairs parsed/evaluated by the existing deterministic engine, and runtime named rule updates with anonymous runtime `o.window` calls counted/ignored; no authority message or rollback is claimed. Real pinned proof: working-day court **34 PASS / 12 SKIP / 6 BLOCKED / 0 FAIL across 52** (`workspace_modes_runtime`: first newly opened foot floats on its first frame at rule outer `58,38,205x163`/inner+configured `60,40,201x159` with `omarchy-mode-opened*`+floated+workspace tags, cascade-1 outer `94,74,205x163`/inner `96,76,201x159`, runtime rule replaced then dwindle disabled with a post-dwindle window tiled, reload cascade reset documented, worker/lock/malformed intact), default suite 700/0/55, all required courts pass, and budgets pass with measured adapter Rust 11,497/11,800 and Lua shim 2,022/2,100 ceiling revisions only. D215 delivers the reviewer P1 startup-hook and event compatibility slice in the external Lua adapter: the closed event allowlist/registration/argument shapes now cover `hyprland.start`, `layer.opened`/`layer.closed`, `monitor.added`/`monitor.removed`/`monitor.layout_changed`/`monitor.focused` and `workspace.move_to_monitor` (truthful snapshot monitor objects, layer namespace/key objects, never fabricated single-output focus/move transitions); the pure state diff emits bounded layer opened/closed and monitor layout/removed/added events; one initial `monitor.added` is enqueued before `hyprland.start` exactly once after the first successful install and snapshot (reload fires only `config.reloaded`; a reconnecting adapter is a fresh config load); bounded validated `hl.env` entries are reported at load/runtime, applied via explicit `Command::envs` to dispatch alias and runtime `exec_cmd` children with atomic reload swap and last-known-good retention, values never logged; and bounded printable runtime `hl.exec_cmd`/`hl.dispatch(hl.dsp.exec_cmd(...))` commands spawn through one `/bin/sh -c` path with lock refusal, `MAX_CHILDREN=16`, process groups, null stdio, bounded logs and kill-on-exit/`Drop`, while load-time `hl.exec_cmd` stays recorded-only and non-empty options (qconsole workspace placement) are rejected/counted rather than approximated. Real pinned autostart proof uses a private Omarchy mirror with recording stubs only for the pinned command names (stock files untouched; `sleep` intercepts only exact `sleep 2`), verifying 9 autostart commands in order, 14 stub invocations as a multiset, 19 applied envs with zero rejections, and no replay on reload; custom configs prove real command execution, env propagation, reload env swap/rejected retention, lock/invalid/options/child-limit refusals, 16-child process-group cleanup, and real layer/monitor event args. Real pinned proof: working-day court **34 PASS / 12 SKIP / 6 BLOCKED / 0 FAIL across 52**, default suite 706/0/56, lua-adapter court 7/0, all required courts pass, and budgets pass with deliberate measured adapter Rust 11,827/12,200, Lua shim 2,129/2,200, deployment 65,914/67,500 SLOC/line and measured Lua adapter/deployment binary ceiling revisions only. D199 closes the pinned stock `omarchy-hyprland-window-pop` workflow:
floating-only authority pin state (visible on every workspace above regular
layers, undimmed over active specials, preserved across worker SIGKILL/lock),
checked/clamped absolute floating resize/move/center, floating `alter_zorder
top|bottom`, truthful `window_pin`/Hypr JSON `pinned`, closed `hl.dsp.window`
pin/geometry/z-order dispatch and bounded non-JSON `hyprctl --batch` dispatch,
proven with the real pinned script, real foot geometry/pixel/workspace/
worker-SIGKILL/lock oracles. D197 closes the pinned Omarchy minimize-to-dock/dock-restore path
(`omarchy-hyprland-window-minimize` + `omarchy-dock`): closed
`hl.dsp.window.tag` -> authority `omarchy-tag-window` (D196-bounded tags,
idempotent add/remove, overflow error), explicit-address `special:minimized`
move `follow=false`, exact pinned `hyprctl eval` focus-template translation
to closed `hl.dsp.focus({ workspace })` without Lua/pointer warp, truthful
tags/workspace JSON and special-workspace `createworkspacev2` ordering,
proven with the real pinned scripts, worker SIGKILL, lock/malformed refusal
and exact geometry/pixel restore. D196 adds authority-owned window tags and a bounded pre-map window
placement policy evaluated by the external Lua adapter from pinned Omarchy
rules (closed `+/-tag`, `float`, `center`, literal `size`/`move`,
`border_size=0..20`, `fullscreen`, `maximize`, `tile=true`, `no_initial_focus`
slice; 74 pinned rule records, 51 unsupported properties counted, 200 ms /
4-pending pending-map fallback), proven with the real pinned config plus real
GTK3/foot exact-geometry/pixel/configure and worker-SIGKILL oracles. D195
closes `hyprctl dispatch 'o.universal_paste'` end-to-end through
the installed closed Lua callback action (shim `symbol universal_paste <id>`,
protocol v5 `hello 5` since D206 (v4 `hello 4` at D195), bounded `action universal_paste <alias>` + `action=1`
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
| Authority binary, stripped | **4,446,904 B** (~4.24 MiB), ceiling 4,470,000 B | D221 `budget-1798658241` / `footprint-1798658256` (unchanged) |
| Authority binary, unstripped (diagnostic only) | **37,712,792 B** diagnostic reference 38,100,000 B (non-gating; stripped size is the strict budget) | D221 same |
| Complete stripped deployment | **6,288,568 B** (~6.00 MiB), ceiling 6,390,000 B | D221 `footprint-1798658256` |
| Authority ready RSS (no clients) | **5,048 KiB** (`budget`, 0.1 s settle); **5,044 KiB** (`footprint`, immediate `phase=running` baseline); ceiling 6,144 KiB | D221 `budget-1798658241` / `footprint-1798658256` |
| Idle CPU / context switches | **0 ns / 0** over the 400 ms authority idle window | D221 `budget-1798658241` |
| Production authority size | **47,621 / 48,500 SLOC** in 49 files (`session/mod.rs` raw 6,911/6,920; `core/wm.rs` 3,044) | D221 `budget-1798658241` |
| Adapter / renderer / deployment SLOC | **12,593/12,850** adapter Rust (`pikes-compat-lua.rs` 3,070, `protocol.rs` 2,835, `pikes-compat-hypr.rs` 2,206, `hyprctl.rs` 580, `hypr_ipc.rs` 1,459, `state.rs` 1,144, `policy.rs` 424, `rule_match.rs` 393), **2,032/2,075** renderer, **66,680/68,000** deployment; Lua shim **2,129/2,200** lines in the single file; D221 deliberate measured ceiling revisions (~2% headroom, unstripped diagnostic reference only): adapter Rust 12,200->12,850, deployment 67,500->68,000, Hyprland adapter stripped 660,000->697,000 B (unstripped reference 2,650,000->3,035,000 B); Hyprland adapter binary **683,368/697,000 B** stripped / **2,972,032 B** unstripped diagnostic | D221 `budget-1798658241` / `footprint-1798658256` |
| Dependencies | **64 normal / 70 all / 125 lock** unique packages | D221 `footprint-1798658256` |
| Default test suite | **888 passed / 0 failed / 57 ignored** executions (duration 105 s, oom 0; **780 unique contracts** = 723 unique passed + 57 unique ignored; 3 shared pure `tests/common/perf.rs` tests execute in each of 56 integration targets, accounting for the aggregate/unique difference; all lib tests and courts pass) | D221 `test-1798658295` |
| Nonblocking reload latency | **query max 0 ms / dispatch 0 ms / ordered event 2 ms / restore 2 ms** during hostile real-Lua reload (pending_after=yes); default adapter suite pending summary query max 5 ms, event 6 ms, total pending 17 ms; disconnect/timeout cleanup 4006 ms bounded | D208 `lua-adapter-court-1798597598`, `test-1798598032` |
| Adapter watch feed latency / idle | Hyprland open/title **95/101 ms → 2/5 ms**, idle adapter **1,570,773 ns / 348 ctx → 0 / 0** per 1000 ms (authority 1,238,768 ns / 10 → 0 / 0); Lua adapter+child callback **101 ms → 2 ms**, idle **1,897,977 ns / 47 ctx → 149,582 ns / 20 ctx** per 1000 ms; no-callback Lua no watch (`control_accepted_delta=1` over 2300 ms) | D208 pre-change `shell-1798596891`/`-1798596898`, post `test-1798598032`/`lua-adapter-court-1798597598` |
| Hyprland IPC event latency under slow readers | Separate-process event subscriber while 2 overlapping slow `j/clients` readers leave responses unread for 420 ms: D221 baseline median 117 us / p95 161 / worst 161 us vs stress median **243 us** / p95 395 / worst **395 us** (5/5 delivered during storm); pre-fix D219 barrier baseline 99/121 us vs stress 340,002/340,025 us (0/5; intentionally failing `shell-1798657220`). Stress worst 861x lower; unrelated event delivery independent of slow readers | D221 `test-1798658295` (`d221-ipc-latency-summary.txt`), pre-fix `shell-1798657220`, intermediates `shell-1798657361`/`shell-1798657648` |
| Scripted working-day court | **PASS 34/12/6/0** (34 PASS, 12 SKIP, 6 BLOCKED, 0 FAIL across 52 scenarios) under monotonic manifest **v2** with seven-way classification (`verified_parity=0 implemented=34 partial=3 missing=5 environment_blocked=8 unverified=2 not_applicable=0`; `theme_live_apply` = Missing implementation + Environment blocked) and orthogonal implementation/environment fields; promotion/regression gate enforced (PASS under SKIP/BLOCKED minimum rejected), no non-PASS real-manifest assertion (long-term target entirely green); two fresh runs | D221 `working-day-court-1798657901` / `-1798657933` |
| Whole-deployment baseline (Pikes-only, release, three boundaries: Authority / Complete compositor / **Compositor + application workload**) | Two runs PASS with dynamic descendant discovery including persistent Lua interpreter (8 verified pids); role/boundary sums are a **conservative aggregate of independently observed per-role maxima** (never a simultaneous deployment peak) reported with a **separate single-pass all-live-PID sample** (equal in these runs) and cgroup side by side: **Authority** PSS/RSS/USS 4,181/6,332/3,116 and 4,187/6,360/3,112 KiB; **Complete compositor** (5 processes) 10,767/18,572/8,384 and 10,648/18,420/8,256 KiB; **Compositor + application workload** (8 processes; workload clients only, Quickshell/Omarchy services not launched) 34,516/49,908/27,892 and 34,424/49,704/27,876 KiB. Idle 1000 ms: complete compositor 393,826 ns/20 ctx and 355,339 ns/20 ctx, compositor+application workload 661,355/40 and 633,715/40 (Lua interpreter 0/0 both). Run-2 medians: startup authority 2.33 ms / Lua 52.03 ms / Hypr 5.22 ms / deployment 78.30 ms, map 10.39 ms, first frame 10.44 ms, frame present 90.9 us, broker/ctl/agent 25.3/58.2/53.7 us, capture 345.9 us, reload 58.55 ms; cgroup sampled current peaks 81,326,080/42,098,688 B, memory.peak deltas 0/67,883,008 B, oom_kill 0 | D221 `perf-baseline-1798657962` / `-1798657972`, `docs/performance-atlas.md` §9 |
| Pixel-traffic baseline | Deterministic 40x30 update: 4,800 B changed/snapshot payload, worker damage rectangle **15,225 px / 60,900 B**, full output frame **76,800 px / 307,200 B** (+64 B header = 307,264 B written per present; ratio **5.044x**); output file 614,464 B; nested-presenter bytes `NOT_MEASURED` (software-headless baseline) | D221 `perf-baseline-1798657962` / `-1798657972` |
| Extended 100,000-recovery campaign | **100,000 / 100,000**, zero forbidden frames/reconnects/stale accepts (4 × 25,000 shards) | D163 `primitives-campaign-1798512787`, `1798513146`, `1798513507`, `1798513865` |
| Real unmodified Omarchy shell court | **PASS 9/0** three consecutive final runs after replacing the D219 global response-drain barrier with a bounded fair nonblocking reactor and narrow per-peer-pid consistency hold (strict pixel/focus oracles retained; the real-shell race fix is retained without a starvation barrier) | D221 `omarchy-court-1798657978`, `-1798658061`, `-1798658147` |
| Real Chromium court | **PASS 11/11 scenarios**, Chromium 159.0.8154.112 agent text `us,de,fr` + 130-char multi-phase exact; non-BMP emoji explicit SKIP (optional browser layer; peak 247,734,272 B) | D204 `browser-court-1798589917` |
| Real GTK3/Qt6/foot courts | **PASS** usability court with real client pids, startup autostart stubs asserted once, lock/monitors `solitaryBlockedBy` truth, de/fr devices/getoption, maximize/fullscreen exact 1/2/0, `us,de,fr` multiline/multi-phase text, `key_repeat` 40/250 first repeat 250 ms and `numeric_keypad default_numlock=on` exact bytes (`gtk3`, `gtk3-multiline`, `qt6`, `foot`); lock-court 4/0; lua-adapter-court 7/0 | D221 `usability-court-1798658259`, `lock-court-1798658271`, `lua-adapter-court-1798658276` |
| Seeded faults court | **PASS**, 101 recoveries each for `copy` and `arena` (1.79 s) | D160 `faults-1798511259` |
| Lab environment check | **PASS** (requested 16 GiB ceiling; effective `memory.max=17,179,869,184`, swap 0, oom_kill=0) | D221 `doctor-1798656805` |

The two RSS figures are independent no-client ready-state samples under the
same 6,144 KiB ceiling: `budget` waits 0.1 s after `phase=running` before
reading `/proc/<pid>/status`, while `footprint` reads immediately after
`phase=running`; the difference is measurement timing/variance, not a
regression or a second baseline. D221 changed only the external Hyprland IPC adapter (`src/bin/pikes-compat-hypr.rs`: fully nonblocking bounded fair request/event reactor with explicit deadlines, overload/stall policy, per-peer-pid fixed consistency hold and removed global response-drain barrier), its stress/regression tests, the working-day manifest v2/validator, test-only perf accounting labels/aggregation, non-gating unstripped diagnostic metrics, deliberate measured ceiling revisions (adapter Rust 12,593/12,850, deployment 66,680/68,000, Hyprland stripped 683,368/697,000 B; unstripped reference 3,035,000 B diagnostic) and docs; no authority/renderer/worker/Lua-adapter/dependency/image/diagnose-schema change, and three consecutive `omarchy-court` runs are 9/9 PASS. D219 changed the external Hyprland IPC adapter (`src/bin/pikes-compat-hypr.rs`: bounded deferred request queue, watch-before-request ordering and response-drain event-flush gate), tests and docs: it adds the monotonic working-day manifest/validator, deterministic adapter ordering regression tests, corrected dynamic three-boundary perf accounting including the Lua interpreter, and no authority/renderer/dependency/budget-revision/diagnose-schema change; five consecutive `omarchy-court` runs are 9/9 PASS and the real-shell root cause is documented in `docs/evidence.md` D219. D217 added the Pikes-only whole-deployment baseline court and pure measurement helpers; its original two `omarchy-court` 8/9 timing failures are superseded by the D219 root-cause fix. D215 changed only the external Lua adapter protocol/state/shim/binary and corresponding tests/docs (no authority, renderer or presentation path change); D214 changed only the external Lua adapter rule engine/wire and corresponding tests/docs (no authority, renderer or presentation path change); D213 changed only the external Lua adapter truthful eval/action accounting and eval receive deadline, the bounded rule expression/policy wire with authority deferred placement, and corresponding tests/docs (no renderer/presentation path change); D212 changed only the external Hyprland adapter lock projection/pointer focus, seat repeat constants and locked Num Lock default; D209 changed only the external Lua adapter rule expression/policy wire and authority rule-pin application (no renderer/presentation path change); D208 changed the authority watch primitive and both external adapters (no renderer/authority presentation path change); D207 changed only the external Hyprland IPC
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
  limits, host reserve, image pin and isolation. Fresh D202 result:
  **PASS** (`doctor-1798589766`, `memory.max=17179869184`).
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
  `./lab/run working-day-court` (`D192-D221`) runs the scripted real-consumer
  working day offline, writes and prints `working-day-court-summary.txt` under
  `lab/artifacts/<run>/`, and validates manifest v2 while reporting **PASS 34 /
  SKIP 12 / BLOCKED 6 / FAIL 0** across 52 scenarios
  (`classification_counts=verified_parity=0 implemented=34 partial=3 missing=5
  environment_blocked=8 unverified=2 not_applicable=0`)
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
  `rules=81`), real pinned `omarchy-hyprland-window-minimize`/`omarchy-dock`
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
  bounded, headless software-only laboratory implementation.
- No physical GPU/DRM/KMS/scanout, physical input/seat/logind/VT/PAM/login;
  guest DRM/seat courts are synthetic QEMU TCG evidence only.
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
- No visual effects implementation (animations/rounding/blur/frosted glass
  are renderer-owned and not implemented; D201 renders bounded per-window
  opacity alpha composition only).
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
  Compatibility Atlas, contracts and gates (post-D215).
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
