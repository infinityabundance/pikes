# Pikes × Omarchy: drop-in compatibility atlas — D186 revision

**Baseline:** Pikes [5db9565](https://github.com/infinityabundance/pikes/tree/5db9565a7178122a49c4c23337eca5023769ac2b), Omarchy [v4.6.3 / 470ba00](https://github.com/omacom/omarchy/tree/470ba00c2fc246eaa5903863d9a81c48225687e1), Hyprland 0.57.2-5 (11cbc6c), Quickshell 0.3.2-1, Arch 2026-12-20. Research date: 2026-12-29. **Source audit, not a certified runtime census. Docker/QEMU lab only; no physical or host validation conducted or proposed in this programme.** All source paths below refer to the exact Omarchy commit unless explicitly identified as Pikes, Quickshell or external upstream.

## Executive contract

Replace Hyprland's *role* in stock Omarchy, not the distribution, desktop shell, package ecosystem, driver ecosystem, app suite or arbitrary third-party Hyprland extensions. Existing user workflows and stock-selectable settings must behave equivalently; the native CLI/API/agent facilities and recovery are additive. Performance gains are measured at equal workload and visual/functionality quality.

**Admission rule:** a pinned stock consumer, an actual supported stock feature, or an ordinary interoperability contract is the justification for implementing an interface. No protocol, C++ plugin ABI, daemon, IPC command or option is added solely because Hyprland implements it. Conversely, an external package dependency is not optional simply because there is no corresponding QML reference. An adapter may implement a consumer-specific interface using existing authoritative typed operations; do not make a parallel desktop-state machine.

The prior atlas at Pikes 42f88e3 was predominantly a targeted source audit. This revision materially extends source coverage and reconciles D175–D186. Its two accompanying TSVs are evidence registers, not a list of mandatory implementation tasks.

## 1. What was actually inspected

| Source | Result |
|---|---|
| Omarchy pinned Git tree | 6,621 tree entries (includes directories); no truncated tree |
| Selected Omarchy runtime, installation, config, service, application and migration source files | 2,004 fetched successfully; 566 broad lexical candidates, 1,438 no selected-keyword hit. 457 migration files scanned separately, 43 candidates. |
| Quickshell upstream v0.3.2 | 139 selected Wayland implementation/XML/build/docs files fetched, 61 lexical candidates; direct IPC code compared with Pikes source |
| Omarchy tests | 50 selected acceptance and helper test files fetched; 42 matched test/interface patterns |
| Stock base package manifest | 181 named packages; 15 exact names present in primary Pikes lab package lock, 166 not. Several are in separate optional layers; most omitted packages are not necessarily compositor dependencies. |
| Pikes implementation | Actual D186 Wayland global registration, Lua shim, hyprctl parser, IPC adapter and compatibility manifests/courts read |
| External package source reconnaissance | xdg-desktop-portal-hyprland, hyprland-preview-share-picker, Omasnap, Omarchy titlebars. Default-branch code inspected; **not pinned installed binaries**. |

Method: exact Git tree enumeration, source selection under bin/, shell/, config/, etc/, install/, applications/, migrations/ and relevant default/ subtrees (source files under 240 KB, common binary assets excluded; first set targeted hand-selected source files), fetch and broad matching for Lua, IPC, sockets, environment, session managers, Wayland/Quickshell types, capture, clipboard, IME, portal and logging. Different initial/secondary/migration match expressions were used to favor recall. A lexical candidate is not a confirmed necessary runtime consumer; a no-hit is not an exclusion. The source-inventory TSV gives each path, evidence locators and candidate families. The package TSV lists the actual stock package names and exact primary-image membership. Neither includes transitive installed-package metadata or traces; those must be generated inside the lab.

**Important limits:** no complete package filesystem census, binary symbol/ABI trace, generated-command reachability, actual D-Bus calls, runtime protocol binds or paired executions were performed by this research. Tests/manuals outside the selected source set and external packages require closure. No Pikes source code modified. No package/network image build authorized. Current reported lab results: 613 passed / 0 failed / 49 ignored; 206 of 252 binding records installed, 46 skipped; 9/0 Omarchy court; 42,992/43,100 authority SLOC and 53,646/53,800 deployment SLOC. These are reported evidence, not newly executed here.

### Verdict notation
- **P**: partial implementation or reported bounded evidence, not full parity.
- **O**: open or unverified against an actual stock consumer.
- **X**: existing external component retained; integration still open.
- **C**: conditional on an installed feature, branch or enabled stock setting.
- **A**: authoritative session semantics and wire protocol lifecycle.
- **B**: external compatibility/session adapter.
- **W**: replaceable renderer/presenter/backend.
- **E**: existing external component; do not recreate.
- **R**: necessary for pinned stock experience. **C**: conditional acceptance when feature is available/enabled. **N**: not required by the pinned profile unless new evidence establishes a consumer.

## 2. Concrete corrections to the current Pikes compatibility gate

1. [requirements-v3.tsv](https://github.com/infinityabundance/pikes/blob/5db9565a7178122a49c4c23337eca5023769ac2b/lab/compat-requirements/requirements-v3.tsv) has 88 data rows (54 required and 34 non-gating); [compat_behavior_court.sh](https://github.com/infinityabundance/pikes/blob/5db9565a7178122a49c4c23337eca5023769ac2b/lab/compat_behavior_court.sh) explicitly emits nine OPEN behavioral contracts. These are *not* percentages of complete stock compatibility. The existing real-shell courts are partial evidence to promote only when paired behavioral oracles pass.
2. [src/compat_adapter/hyprctl.rs](https://github.com/infinityabundance/pikes/blob/5db9565a7178122a49c4c23337eca5023769ac2b/src/compat_adapter/hyprctl.rs#L211) still accepts four JSON queries, six getoption names, one restricted batch form, devices, and closed dispatch. Stock scripts query substantially more fields, call activewindow, activeworkspace, instances, cursorpos, binds, layers, getprop, switchxkblayout, reload, configerrors, eval, and plugin list. Each needs its actual consumer semantics, not an unrestricted parser.
3. [hl_shim.lua](https://github.com/infinityabundance/pikes/blob/5db9565a7178122a49c4c23337eca5023769ac2b/src/compat_adapter/hl_shim.lua#L500) records event/timer/rule calls, returns empty/nil for live queries, and nulls plugin tables. Successful initial load is not runtime Lua compatibility. An event-driven persistent external Lua runtime with bounded typed snapshot/query/actions is necessary for many stock features.
4. [src/session/mod.rs](https://github.com/infinityabundance/pikes/blob/5db9565a7178122a49c4c23337eca5023769ac2b/src/session/mod.rs#L5683) registers a single HEADLESS-1 output, scale 1, fixed refresh, SHM, xdg-shell, layer/decoration/lock, selection, foreign-toplevel, mapping, focus grab, global shortcuts, idle. It does not establish standard output capture, multi-output, accelerated buffer import, or portal capability.
5. The manifest excludes Hyprland toplevel-export and lists virtual pointer as optional. Stock package/config evidence now requires re-evaluation: [config/hypr/xdph.conf](https://github.com/omacom/omarchy/blob/470ba00c2fc246eaa5903863d9a81c48225687e1/config/hypr/xdph.conf) selects the preview picker. Current [picker source](https://github.com/WhySoBad/hyprland-preview-share-picker/blob/HEAD/lib/src/frame.rs) binds Hyprland toplevel export and calls capture_toplevel. Current [Omasnap scroll-inject.cpp](https://github.com/omacom/omasnap/blob/HEAD/src/scroll-inject.cpp) binds virtual pointer, warps and sends wheel axis (with output-aware v2). These are concrete candidate requirements; pin the actual installed versions before adding or relaxing an interface. Do not retain intentional exclusions merely because the sparse QML fixture had no consumer.
6. [PortalManager.cpp](https://github.com/hyprwm/xdg-desktop-portal-hyprland/blob/HEAD/src/core/PortalManager.cpp) upstream reconnaissance shows wlr screencopy, Hyprland toplevel export, input capture v2, global shortcuts, DMA-BUF, mapping, standard image capture and workspace capture. Presence in source does not make every feature mandatory; bind and trace installed backend, test stock-selected capture kinds and decide conditional features based on actual use.
7. Actual stock titlebars package is a native Hyprland plugin with an ABI guard (upstream [main.cpp](https://github.com/omacom/omarchy-hyprland-titlebars/blob/HEAD/main.cpp)). Reproduce only stock titlebar interactions through native bounded geometry/rendering and the external Lua facade; don't load the C++ ABI or claim plugin compatibility.
8. The compatibility adapter [pikes-compat-hypr.rs](https://github.com/infinityabundance/pikes/blob/5db9565a7178122a49c4c23337eca5023769ac2b/src/bin/pikes-compat-hypr.rs#L32) had a default 100 ms authority poll and short idle loop at D186; D208 replaces this with the bounded native generation-stamped `omarchy-watch` long-poll feed and an event-driven loop (same for the Lua adapter while callbacks are registered). Measured D208 pre/post latency/idle evidence covers adapter process groups separately (`open/title 95/101 ms -> 2/5 ms`, idle Hyprland 0 ns/0 ctx, Lua 20 ctx/s) but complete installed shell/stack idle cost and equivalent-workload comparison remain open H07 items.
9. Omarchy's base manifest is much larger than the sparse image. Absent tools such as socat, portal backend, share picker, Omasnap, OWE, Fcitx5, UWSM, greetd, and hyprsunset mean important stock workflows are not exercised. Preserve AGENTS.md restrictions: native Rust Pikes implementation, do not introduce a Python implementation. Existing pinned Omarchy consumers include Python helpers; if their interpreter is prohibited by current lab policy, mark those acceptance branches BLOCKED pending explicit decision rather than rewriting the shell or claiming parity.

## 3. Source-derived contract matrix

Rows group related consumer edges for readability. Each must become individual canonical requirement records (one interface operation/observable contract, not one row per feature name). Paths below are exact source locators, not claims of successful execution.

### A. Session discovery, installation, package and operational compatibility

| ID | Stock consumers / files | Required behaviour and narrow owner | D186 verdict; paired proof |
|---|---|---|---|
| S01 | default/wayland-sessions/omarchy.desktop:4; default/splash/login-session:10; default/uwsm/env.d/10-omarchy | B/E R: correct session executable, UWSM integration and runtime env, desktop identity used by existing consumers | O: fresh guest session, desktopReady, terminal, DBus activation, logout |
| S02 | install/login/greetd.sh; bin/omarchy-system-login; default/splash/greeter:35; greeter.lua:55–56; login-session.env | B/E/A R: greeter launches compositor/config and Quickshell; exit hands control back to greetd; PAM/logind identity and authenticated desktop start | O: disposable virtual guest with test user, correct wrong-password refusal and authenticated handoff; no host login |
| S03 | default/hypr/autostart.lua; config/hypr/autostart.lua; omarchy-launch-shell | B/E R: session-start event once; DBus/systemd env, shell, provision tasks, monitor watcher, drive automount, hooks | P D215 bounded external-adapter startup contract: `hyprland.start` fires exactly once per initial successful install/start after the first live snapshot (initial `monitor.added` precedes it; reload only `config.reloaded`; reconnecting adapter emits its own startup event, but D225 authority per-session startup-index dedup prevents application/startup replay), load-time `hl.env` entries are validated/reported/synchronized to the session env store and applied to authority-spawned children (pinned config 19 envs, 0 rejected), runtime `hl.exec_cmd` executes bounded commands through authority `session-exec` with lock/explicit-full/spawn-failure/process-group/env handling, and the unmodified pinned autostart is proven isolated via private recording stubs (9 commands in order, 14 stub invocations, no reload replay, no duplicate shell in composite working-day/omarchy/usability scenarios); O real session-level DBus/systemd env, provision tasks, monitor watcher, drive automount, hooks, shell and startup side effects complete in a disposable guest; renderer replacement must not rerun startup |
| S04 | bin/omarchy-restart-shell; shell/startup-cover.qml; shell/restart-cover.qml; shell/services/BackgroundIntro.qml | B/E/W R: instance signature, startup/restart-cover.sock, safe capture, readiness and transition, restore shell state | P shell brings up/recovery; O actual restart-cover/stock command workflow |
| S05 | bin/omarchy-shell; shell/shell.qml; docs/omarchy-shell.md | E/B R: retain stock Quickshell IPC methods, plugin messages, applyTheme and readiness; no substitute shell | P direct qs ipc; O actual omarchy-shell utility, all plugins/IPC |
| S06 | default/libalpm/hooks/{10-omarchy-hyprland-reload-pause,90-omarchy-hyprland-reload-resume}.hook; bin/omarchy-hyprland-reload-guard | B R: /usr/bin/hyprctl, --instance, instances pid/signature, options, pause/resume config transaction under correct user identity | O: actual package transaction in disposable bounded guest; no wrong-session mutation |
| S07 | bin/omarchy-restart-hyprctl; bin/omarchy-update-restart; bin/omarchy-upgrade-to-quattro; etc/systemd/user/wayland-wm@hyprland.desktop.service.d/10-keep-shell.conf | B/E R: truthful process/admission/lifecycle; process and /proc checks, reload vs restart, stable sockets, session service name and kill ordering | O: packaged swap, update, reload, uninstall/rollback. Do not impersonate process ID or forge package metadata |
| S08 | bin/omarchy-hyprland-software-rendering; default/hypr/software-rendering.lua; bin/omarchy-toggle-animations | B/W R: runtime software marker, correct option and renderer facts, config reload | P fallback worker; O actual stock software-detection and toggle |
| S09 | bin/omarchy-crash-watch; bin/omarchy-agent-crash; crash service/test fixtures; omarchy-debug-idle | B/E R: real journal/unit/coredump metadata, classify renderer/adapter vs authority failure, logs redacted | P native journal; O stock watcher/diagnostic flow; no synthetic coredump or raw input logging |
| S10 | default/splash/greeter and login-session systemd-cat identifiers; monitor/sleep services | E/B R: meaningful journal identifiers, service failure diagnostics and logs visible to stock tools | O: bounded journal query, no log upload needed |
| S11 | install/omarchy-base.packages; external Omarchy package repo and metadata | B/E R: exact Depends/Provides/Conflicts/Replaces closure; titlebar package may pin Hyprland ABI; support intentional packaging substitution only after solver verification | O: inspect actual package metadata incl migrations; Pikes not allowed to just leave real Hyprland running secretly |
| S12 | 457 historical migrations; 43 source candidates | B/E C: run only migration paths applicable during supported upgrade; preserve fresh-install and upgrade outcomes | O: track migration completion and classifier; don't implement every obsolete command |

### B. IPC, Lua adapter and authoritative WM behaviour

| ID | Stock consumers / files | Required contract / owner | D186 / proof |
|---|---|---|---|
| I01 | Quickshell 0.3.2 connection.cpp; bin/omarchy-hyprland-monitor-watch:22; launch and restart callers | B R: $XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE/{.socket.sock,.socket2.sock}; private session; framing, bounded backpressure, reconnect, truthful stable identity | P closed sockets; P D208 bounded generation-stamped `omarchy-watch` long-poll on the private ctl socket with event-driven adapter reconnect/backoff (no periodic ctl polling; full-close cancel/timeout bounded); P D223 Hyprland-faithful read-until-EAGAIN/EOF request framing (speculative completeness/settle machinery removed, bounded 1 KiB/iteration reads and 4096-byte cap), explicit kernel listen backlog 256/128 active request slots with 80-request burst admission and explicit overload only at genuine active capacity; O complete lifecycle including direct stock calls |
| I02 | omarchy-launch-or-focus:12–15; omarchy-capture-region:46–67; monitor scripts; dock | B/A R: clients / monitors (including all) / workspaces / status, field-level JSON; stable address joins with Wayland, current focus, geometry, monitor metadata | P four queries (D191 also closes `j/activeworkspace`/`cursorpos`; §92); D194 proves exact pinned `omarchy-hyprland-focus-app` `clients -j` join on `class`/`initialClass`/`initialTitle`/`focusHistoryID` driving `hl.dsp.focus({window=...})` through the private `hyprctl` shim (focus moved to `foot-two`, `focusHistoryID=0`); D195 adds no query fields but closes exact `hyprctl dispatch o.universal_paste` routing through the installed callback action alias for pinned `omarchy-clipboard-paste-text --universal` (I15); D197 proves real pinned `omarchy-hyprland-window-minimize`/`omarchy-dock` `clients -j` joins on `address`/`workspace.id`/`workspace.name`/`tags` for `special:minimized` hide/restore and truthful tag truth; D198 keeps `activewindow`/JSON focus truth on the active group member only (inactive members hidden/not active, no extra query fields); D199 makes `activewindow`/`clients` JSON `pinned:true|false` and `at`/`size` geometry truthful for the real `omarchy-hyprland-window-pop` address join; D202 adds truthful `j/layers` nested monitor/levels JSON from authority `LayerRegistry` (mapped surfaces, namespace/pid:0/x/y/w/h/monitor/monitorName/mapped/onscreen/order, synthetic deterministic address, locked onscreen false/unmap filtered) proven with a real SHM layer client and pinned `omarchy-debug-idle` jq shape; D205 makes `monitors -j` carry live authority `locked`/`lockPhase` (bounded `err monitors unavailable` instead of stale cache), `clients`/`activewindow`/`layers` carry verified accept-peer pids (mock/unverifiable honest 0), and fullscreen preserves exact 0=None/1=Maximized/2=Fullscreen; O `monitors all`/field parity, actual device/output state, physical device layout switching |
| I03 | omarchy-hyprland-window-minimize, window-pop, window-width, transparency-toggle; capture-region, tray-context-menu, debug-idle | B/A R: activewindow, activeworkspace, cursorpos, layers, getprop; text/JSON flags used; no approximated stale fields | P D191 `j/activewindow`/`j/activeworkspace`/`cursorpos`(+`-j`) and shim; D194 proves pinned `omarchy-hyprland-window-tile` (omitted/explicit float off), `omarchy-hyprland-window-tiled-fullscreen-toggle` (`fullscreen_state` 0/2 + worker-recovery geometry), `omarchy-hyprland-window-width` geometry path (real relative resize restore `141`, notification effect BLOCKED) and maximized `fullscreen_state` client 1; D201/D202 close `getprop` closed subset and `layers -j`; D197 closes real pinned `omarchy-hyprland-window-minimize` (closed `hl.dsp.window.tag` -> authority `omarchy-tag-window` bounded D196 tags/idempotent remove/overflow; explicit-address `special:minimized` move `follow=false`; exact pinned `hyprctl eval` focus-template translation to closed `hl.dsp.focus({workspace})`, no Lua/pointer warp; hidden/restored pixel/geometry/focus/worker-SIGKILL proof); D199 closes the real pinned `omarchy-hyprland-window-pop` path through private `hyprctl` (`--batch` <=16 closed dispatch chunks producing one `ok`/bounded error line per command, closed pin/absolute resize/absolute move/center/alter_zorder/tag forms, exact `pinned`/`floating`/`at`/`size`/tags truth and lock/malformed refusal); D205 maps exact authority fullscreen mode 0/1/2 to both `fullscreen`/`fullscreenClient` and keeps live monitors lock truth; O plain forms, notification effect, non-focused/relative-vs-absolute legacy fallback dispatch (D201 closes getprop/set_prop opaque, D202 closes layers -j) |
| I04 | omarchy-menu-keybindings:715; shell/Commons/Style.qml:509; KeyboardLayout.qml; restart shell; omarchy-restart-hyprctl:30-31; omarchy-restart-shell:36-37; omarchy-theme-set-herdr-machines:62; omarchy-hyprland-reload-guard:85-86 | B/A R: getoption keys and return types, devices, binds, instances, switchxkblayout; actual live data rather than synthetic keyboard and fixed values; mixed batch syntax | P bounded shim; D202 adds truthful single-entry `instances -j` (authority pid/wl_socket/session time + adapter signature), bounded `--instance <name>`/`0` current-instance matching (env or single-live discovery; wrong/malformed/mismatch fail closed), local `plugin list -j` `[]` for `omarchy-hyprland-workspace-layout-toggle:102-103`, and four closed boolean getoptions (`misc:disable_autoreload`/`debug:suppress_errors` dotted aliases, `decoration:blur:enabled`, `decoration:shadow:enabled`, truthful false) over additive bounded `omarchy-state` pid/wl_socket/session_time; D203 closes `omarchy-restart-hyprctl`'s `hyprctl --instance ... reload` through the bounded reload transaction with `--instance` matching; real-layer/instances/options tests and real-shell pinned jq/reload proof; D205 makes closed `getoption` values reflect live authority config/booleans/rounding/layout/keymap and refuses unknown option/layout/variant, and `devices -j` reports the installed keymap layout/variant/active_keymap truthfully (default us=`English (US)`, real input-source de(nodeadkeys)/fr; unknown keymap honest empty, never fabricated US); O exact batch mix, physical device enumeration/layout switching/IME, every bind surfaced, destructive restart/theme and reload-guard eval side effects |
| I05 | omarchy-hyprland-reload-guard:22-37,72,100–107; theme scripts; agent instructions | B R: reload, configerrors, constrained eval/keyword, atomic validated changes, errors, last-known-good; execution out of authority | P D202 proves the guard's exact `--instance <sig>` option/`instances` queries and extended boolean getoptions through the real shim; P D203 closes bounded `hyprctl reload` as a single-flight authority/Lua-adapter transaction (4000 ms deadline, atomic candidate swap, last-known-good retention on reject/timeout/malformed/hostile config, old timer/callback cancellation, once-only `config.reloaded`, lock reject/isolation, worker/disconnect cancellation, `--instance` matching) and truthful plain `configerrors` (clean empty or bounded `config error: <code>`, no `-j`/contents) with real Lua 5.5.1/pinned shim/foot (`lua-adapter-court-1798585357` 3/0) and real pinned script `working-day-court-1798585952`/`-1798585991` `hyprctl_reload` PASS; P D206 makes reload boundaries explicit at protocol v5 (`ok stage`/`activate`/authority commit/`active`), staging without activation, rolling back every pre-commit failure to last-known-good, and reporting post-commit activation failure explicitly as `committed_activation_failed` (status/configerrors/hyprctl), with deterministic fake-adapter boundary matrix and real Lua hook faults (`prepare_error`/`staged_error`/`staged_exit`/`committed_exit`); O constrained eval/keyword/arbitrary atomic config changes and destructive guard pause/resume eval side effects; implementing unrestricted Lua execution inside authority is prohibited |
| I06 | default/hypr/helpers.lua, require_all.lua, require_optional.lua, autostart.lua; config/hypr/hyprland.lua | B R: persistent real Lua callbacks, timers, event subscriptions, live get_* objects, native dispatch, checked env and rules; deterministic event sequence | P load/bind translation + D193 persistent external `--serve` runtime (bounded callbacks 128/timers 32/live `get_active_window`/`get_window` snapshot, rule-derived tags, closed `send_key_state`, atomic reload/last-known-good, pcall-redacted errors); P D196 bounded platform rule evaluation from the closed shim property allowlist with authority-owned tags/placement/border/mode and pre-map pending policy/fallback (real pinned config 74 rules, 51 unsupported counted; adapter-side duplicate tag derivation retired); P D200 executes allowlisted `hl.on` events (`window.open/destroy/move_to_workspace/update_rules/active/fullscreen`, `workspace.special_active/created`, `config.reloaded`; pinned `unique_events=8 registrations=12`, 11 monitor/layer/startup deferred/counted), bounded live `get_*` queries (window/workspace/monitor, `get_windows({tag|class|title})`, truthful empty/nil under lock/no-WM/absence), shared ordered `omarchy-state` diff driven by D208 generation-stamped bounded `omarchy-watch` long-poll only while callbacks registered (no watch/polling without callbacks; pre/post callback latency 101 ms -> 2 ms, idle wakeups 47 -> 20/s), reload old-callback cancellation + `config.reloaded`, lock suppression, worker-SIGKILL baseline/state, pcall-redacted errors and closed callback window/focus dispatch (max 64 actions/callback); P D203 routes accepted `hyprctl reload` through the same bounded candidate swap (bindings generation/count update, old timer/callback cancellation, once-only `config.reloaded`, last-known-good on rejection); P D206 stages candidate runtime/config before authority commit, fires `config.reloaded` once only on accepted activation, and prevents rollback/rejection paths from cancelling old timers/callbacks or firing events; P D210 runs the unmodified pinned `o.workspace_mode` through a validated private `lua-eval.sock` (strict grammar, same-uid peer, 1000 ms bounded invoke, locked/scrolling/busy/timeout/reload refusals), permits allowlisted runtime `hl.on` registrations (feeding the watch stream), accepts the closed pinned dwindle `hl.workspace_rule` no-op and relative/`relative=false` window dispatch, and proves real floating/dwindle saved-mode toggle/reload/window.open/lock/worker-recovery/focus-template behavior (`working-day-court-1798602249`/`-1798602725` 30/12/6/0 across 48); O multi-output monitor focus/removed and workspace.move_to_monitor emission, scrolling/other non-dwindle workspace modes, runtime `hl.config`/dynamic `workspace_rule`/animation/open-rule/first-frame-cascade effects, `exec_cmd` placement options, remaining idle/keep_aspect_ratio/no_*/rounding/workspace/xwayland/content/titlebar rule fields (D199 runtime pin is authority window state; D201 closes opacity; D209 closes bounded monitor-relative size/move expressions and boolean floating-only rule pin with real pinned webcam/pip proof); **D213 truthful eval/action acknowledgement and receive deadline** (closed per-invocation accepted/rejected/uncertain accounting, closed truthful `ok`/`err rejected`/`err partial`/`err lua_error`/`err uncertain`/`err partial_uncertain`/`err timeout_uncertain`/`err cancelled` plus setup/refusal tokens, `hyprctl eval` succeeds only on exact `ok`, 300 ms eval-socket receive deadline with clean timeout/disconnect recovery and idle CPU), **D214 runtime named window rules/open rules** (closed `name`/`enabled` replace/disable, `workspace`/`modal`/`negative:` match, string `size`/`move` pairs, runtime named rule update with anonymous ignore/count; first-frame open rules/cascade and dwindle disable proven; scrolling/other non-dwindle modes, runtime config/shadow/opacity/titlebars, special workspaces/large ranges and remaining rule properties remain OPEN); **D215 startup hooks, bounded events, applied env and runtime exec** (allowlist/registration/arguments for `hyprland.start`, `layer.opened`/`closed`, `monitor.added`/`removed`/`layout_changed`/`focused`, `workspace.move_to_monitor`; pure diff emits bounded layer opened/closed and monitor layout/output-change events; once-only initial `monitor.added` then `hyprland.start`; bounded validated env map applied to adapter children; bounded runtime `hl.exec_cmd`/dispatch with lock/child/process-group handling; pinned startup contract isolated with recording stubs and 9 commands/14 stubs/19 envs proven; multi-output focus/move/authority-end removal and `exec_cmd` placement options remain OPEN); O general dynamic config |
| I07 | default/hypr/bindings/tiling.lua | A/B R: every installed stock chord, repeat/locked options, mouse wheel, relative/previous workspaces, toggle split, maximize/fullscreen, focus, swap/move follow | P **232/252 installed (86 native + 95 aliases + 51 globals; 20 skipped)** with many real tests; (D227 current truth; D198 baseline was 230/84/95/51 with 22 skipped) D227 closes exact stock `SUPER+mouse:272/273` `window.drag()`/`window.resize()` with `{mouse=true}` as native interactive actions (pointer pseudo-keycodes `0x3fb`/`0x3fc`, exact option/dispatcher acceptance, arguments/unknown options rejected/counted) and implements interactive floating drag/resize with pinned `resize_on_border`+`extend_border_grab_area` border-grab, corner-quadrant edges, `drag_threshold`, bounded clamps, consumed pair, lock/client-loss cancellation and worker-SIGKILL preservation; D245 adds bounded tiled drag/reorder (atomic `SwapWindow` through existing `swap_placed_in` on eligible tiled drop target) and pointer/border tiled split-ratio resize through existing `ResizeWindow`, with canonical `outer_rect_from_content`/`Wm::outer_rect_for` shared by hit testing, drop targets and floating outer reconstruction (temporary-float drag/live preview/edge-insertion handles remain open); `hover_icon_on_border` cursor icon is not rendered; D194 adds exact pinned `window.resize`/`fullscreen_state` dispatch mapping onto authority focused tiled split-ratio resize and explicit fullscreen modes with real-script geometry/worker-recovery proof; D198 closes pinned `group.toggle/next/prev/active` and `window.move` out_of_group/into_group as native tokens (12 group + 5 window_move skips eliminated; remaining skipped `callback_expression:8,dispatch:3,focus_monitor:2,keys_unsupported:8,window_resize:1`) with real pinned configure/foot geometry/pixel/focus/recovery proof; D201 keeps the pinned 230/252 install unchanged while adding closed opacity rule evaluation, bounded tag-triggered rule re-evaluation with preserved tag order, and opaque override; D203 accepted `hyprctl reload` atomically increments bindings generation/installed counts, cancels old timers/callbacks and retains last-known-good bindings on rejection/timeout/hostile config; D206 separates authority commit from adapter runtime activation (`ok stage`/`activate`/`ok install`/`active`) and guarantees rejected reloads keep the prior generation while post-commit activation faults are explicit `committed_activation_failed`; D227 removes the last `window_resize` skip and one `dispatch` skip (remaining 20 skips `callback_expression:8,dispatch:2,focus_monitor:2,keys_unsupported:8`) with real foot drag/border-resize/lock/worker-SIGKILL proof; O differential per binding, remaining 20 skips classification, unquoted multiword legacy dispatch |
| I08 | tiling.lua; workspace-modes.lua; omarchy-hyprland-workspace-layout-toggle | A/B R: floating and other stock-selectable layouts, groups, drag and mouse resize, geometry constraints, window z-order | P dwindle, keyboard resize; **D198 bounded stock window groups** (per-workspace ordered groups, active member one tile cell, toggle create/disassemble, map join, cycle/active, move in/out, collapse <=1, hidden-member compose/focus truth, worker-recovery/lock/special invariants, real SHM + real foot pinned-binding geometry/pixel/focus proof); **D199 bounded floating pin/absolute geometry/z-order** (floating-only pin visible on all workspaces/undimmed/above regular layers, checked/clamped absolute resize/move/center, `alter_zorder top|bottom`, worker-recovery/lock/state/JSON truth, real script geometry `2,28,316x210`/`42,62,196x116` and exact unpin restore); **D200 closed callback window dispatch** (`window.tag/center/move/resize/float/fullscreen` and `focus` mapped to existing closed authority ctl commands with bounded lock/no-WM/unknown-window refusal, real custom-config GTK3/Qt6/foot exact geometry/tags/pixels, max 64 actions/callback); **D210 pinned floating/dwindle workspace layout mode** (private validated `lua-eval.sock` strict `workspace_mode <1..10> <dwindle|floating|scrolling>`, same-uid peer/one-connection/bounded-line/control-free replies, 1000 ms pending invoke with error/timeout/runtime-end/reload outcomes, exact pinned `hyprctl` saved-layout eval template forwarded with bounded 1500 ms/128-byte transaction while the focus template remains accepted, runtime `hl.on`/closed dwindle `hl.workspace_rule`/relative and `relative=false` window primitives, closed authority `omarchy-float-move-rel` from the bordered outer floating rect, real pinned toggle/current/default saved `1.lua`, reload gen 6->7, existing and runtime-`window.open` foot outer `58,38,204x163`/inner `60,40,200x159` with mode tags/floating, lock/scrolling/malformed refusals, worker-SIGKILL preservation and exact dwindle split `12,12,141x216` + `167,12,141x216`; honest scrolling SKIP); D245 bounded tiled pointer drag/reorder (atomic swap on eligible tiled drop target) + pointer/border tiled split-ratio resize via existing `ResizeWindow` + canonical outer geometry, with real-client geometry/pixel/lock/worker-SIGKILL proof; O scrolling/other non-dwindle layouts, visual group chrome/animations/plugins, temporary-float drag/live preview/edge-insertion handles and remaining drag/mouse visuals, multi-monitor/menu, pinned-monitor coordinates; **D201 per-window opacity/opaque** (authority active/inactive thousandths from D188 focus truth, independent opaque override, bounded post-map tag re-evaluation, renderer XRGB dim+opacity/border/premultiplied ARGB alpha and damage/recompose, worker-SIGKILL/lock/unlock exact frames, closed getprop/set_prop opaque, real pinned transparency toggle proof; blur/glass not rendered); **D213 truthful workspace-mode eval results and deferred dimension rules** (stock layout toggle saves no mode file on rejected/partial/uncertain/timeout/cancelled eval, no atomic rollback claimed; bounded deferred post-map rule re-evaluation with real inner window dimensions; no live differential Hyprland rounding reference); **D214 runtime named open rules** (pinned `workspace-modes.lua` `sync_open_rules`/`claim_opened`/cascade and dwindle disable; first-frame rule outer `58,38,205x163`/inner `60,40,201x159`, cascade-1 outer `94,74,205x163`/inner `96,76,201x159`; reload cascade reset documented); **D232 bounded stock scrolling layout** (generic authority per-workspace dwindle/scrolling, config-validated column_width 0.49, deterministic columns/stacking/fit/gaps/rounding, focus wrap/swap/stock keyboard resize, fullscreen/maximized/floating/group/special, truthful `tiledLayout`/status/state/signed coordinates, closed control and shim/config/wire flow, reload retention/reset; real GTK3/Qt6/foot `workspace_modes_scrolling` PASS; remaining advanced scrolling options/gestures/live differential gaps recorded, full parity not claimed) |
| I09 | omarchy-hyprland-window-minimize:10–43; shell/plugins/dock | A/B R: special:minimized, origin tags, restore behavior, accurate dock state and focus | P special workspace; D197 real pinned minimize + `omarchy-dock` `restore_minimized` roundtrip (`omarchy-minimized-from-<n>` tags authority/JSON truth, `special:minimized` hidden/show, exact geometry+pixels+focus, `old_tag_replaced=omarchy-minimized-from-2`, worker-SIGKILL/lock/malformed proof); O dock shell glass/restart side effect (SKIP with background=none fixture), shell-config refresh effect |
| I10 | default/hypr/qconsole.lua:26,56,150–201 | B/A/W R: qconsole workspace sizing, monitor position, show/hide, dim underlying workspace, startup launch and callback rules, slide animation | P toggle/move/recovery; D190 dimmed underlying workspace (`dim_special=0.6` -> per-layer alpha 153), pinned qconsole panel geometry/no border/gaps, focus/lock/recovery/real-foot+real-shell proof; D200 executes pinned qconsole `workspace.created`/`workspace.special_active`/`window.open`/`window.active`/`window.destroy` callbacks with bounded `ok` counters/no errors and keeps D190 qconsole geometry/dim intact (real pinned config `unique_events=8 registrations=12`); D215 extends the pinned event set to 16/23 registrations including `monitor.layout_changed`/`monitor.focused`/`workspace.move_to_monitor` with truthful bounded arguments while qconsole's `exec_cmd` workspace placement option is explicitly rejected/counted, not approximated; D234 authority window-rule `no_dim` excludes a flagged window from the special-workspace dim overlay (other windows keep exact alpha 153; only this genuine dim behavior is implemented, not unrelated `no_shadow` etc.); O slide animation, multi-monitor/scale |
| I11 | default/hypr/apps/*.lua, windows.lua, helpers.lua, pop.lua | A/B/W R: stock app class/title/tags rules, float/center/size/placement, no-focus, opacity, idle inhibit, capture policy, decoration suppression, PiP/webcam | P D196: closed shim property allowlist (`+/-tag`, `float`, `center`, literal `size`/`move`, `fullscreen`, `maximize`, `border_size=0..20`, `no_initial_focus`, `tile=true`; match only `class`/`title`/`initial_title`/`tag`; unsupported expressions/pin/idle/opacity/rounding/no_shadow/no_anim/keep_aspect_ratio/no_screen_share/no_focus/xwayland/content/workspace/titlebar counted by reason, 74 base records + 51 unsupported), ordered adapter evaluation via existing bounded `rule_match.rs` (tags accumulate, tile forces tiled, last property wins), authority-owned tags/explicit floating rect/border/mode state, bounded pre-map policy request/result with 200 ms deadline/4 pending/coalescing and deterministic fallback (`Full`/`QueueFull`/`Malformed`/`Stale`/`Timeout`/`Disconnected`/`Reload`/`Locked`/`Client`), `omarchy-state` optional `window_tags`, truthful Hypr JSON `tags`/runtime `pinned` (D199 adds truthful `pinned:true|false` from authority state; rule `pin=true` remains counted unsupported), worker-SIGKILL/modern lock/recovery preservation; real pinned config + GTK3/foot geometry/pixel/configure proof (`working-day-court-1798573302`/`-1798573711`, 22/4/6/0 across 32, `rules=81`); D200 exposes live `get_windows({tag|class|title})` from the shared bounded adapter state (exact/`name*` tags, unsupported filter keys counted) and closed runtime callback dispatch for tag/move/float/resize/fullscreen/center/focus with real custom-config GTK3/Qt6/foot proof (`lua-event-callbacks` `working-day-court-1798579825`/`-1798580033`), while runtime `hl.workspace_rule` remains counted ignored; **D201 opacity rules** (closed `opacity` forms `0.985 0.96`/`1 1`/`0.75 0.75`/`1.0 override 1.0 override` with override precedence, independent `opaque` override, bounded post-map tag re-evaluation, pinned base 74 rules/47 unsupported and 75 rules/47 unsupported with `window-opaque.lua`, real pinned transparency-toggle/getprop/set_prop/pixel/recovery/lock proof; opacity removed from unsupported count); **D209 size/move expressions + pin** (closed 1..=64-byte envelope + pure recursive-descent evaluator over `monitor_w/h`/`window_w/h` with `min`/`max`, unary, parentheses, ≤64 bytes/≤64 tokens/≤16 depth, deterministic round-half-away-from-zero, size before move with `window_w/h` from resolved size, 1..=4096/±16384 bounds, invalid winning property counted unsupported and ignored; 20-field rules/15-field results with `pinned`, legacy 6/16/17/19 and 12/14 accepted; legacy 6/7 policy requests fail closed; authority floating-only rule pin; real pinned base **74 rules/36 unsupported**, real GTK3/foot webcam `242,157,38x43` outer/`244,159,34x39` inner border 2, `pinned:true`, `no_initial_focus`, workspace-2 pixels, worker SIGKILL in `working-day-court-1798600137`/`-1798600167`); O other monitor-relative/browser keys, idle_inhibit/keep_aspect_ratio/no_dim/no_anim/no_blur/no_shadow/no_screen_share/no_focus/rounding/stay_focused/suppress_event/workspace, xwayland/content/float/fullscreen/pin match keys, remaining dynamic `workspace-modes.lua` properties, plugin/titlebar fields, blur/glassy effects and all other deferred fields (counted, never approximated); **D213 typed unknown window dimensions and bounded deferral** (unknown `window_w`/`window_h` is a distinguishable error, never zero; 10/11-field requests with strict `- -` unknown or real inner logical dims; optional 16th `deferred` result; one bounded post-map deferred placement gated on presence/unlocked/generation/connection/workspace with explicit unsupported otherwise; legacy encodings accepted); **D214 runtime named/open rules** (closed `name`/`enabled` replace/disable, `workspace`/`modal`/`negative:` match, 26-field legacy-compatible wire, string `size`/`move` pair parsing/evaluation, runtime named rule update/ignore/reject; pinned `workspace-modes.lua` open rule first-frame geometry/cascade and dwindle disable proven in `working-day-court-1798632147`/`-1798632175`; remaining rule properties, special workspaces/large ranges, scrolling layouts and runtime config/shadow/opacity/titlebars remain OPEN); **D234 closed rule properties** (`no_follow_mouse`, `no_dim`, `idle_inhibit` `none|always|focus|fullscreen`, `keep_aspect_ratio`, `no_screen_share`): closed 31-field extended records only when used (legacy 6/16/17/19/20/26 and policy 12/14/15/16/21 preserved), authority-owned per-window policy/state with rule/tag/reload re-eval, lock and worker-SIGKILL preservation, hover focus refusal vs explicit click, special-workspace 153-alpha `no_dim` pixel oracle, idle inhibitors sharing D233 suppression/fresh-re-arm and status counters, deterministic content-box floating aspect resize (`180x108` absolute, `190x114` pointer, tag-disable exact `180x100`), native per-window capture denial via bounded `CaptureUnavailable`, status `wm_no_*`/`idle_window_inhibitors`; pinned base now **74 rules/22 unsupported** (`decorate:1,focus_on_activate:1,match_content:1,match_float:1,match_fullscreen:1,match_pin:1,match_xwayland:1,no_anim:1,no_blur:1,no_shadow:1,rounding:1,scroll_touchpad:6,stay_focused:2,suppress_event:2,workspace:1`; remaining rounding/no_shadow/no_anim/no_blur/no_glow/no_wobble/no_focus/decorate/focus_on_activate/stay_focused/suppress_event/scroll_touchpad/xwayland/content/float/fullscreen/pin matches/workspace/titlebar/hyprbars still counted unsupported, never approximated); real pinned GTK3/foot `window_rule_enforcement` + usability hot-reload/empty-reload proof and refresh/lock/worker-recovery; floating keyboard relative resize, live differential rounding, remote-session/portal/screencopy and physical claims remain OPEN |
| I12 | default/hypr/workspace-modes.lua:387–404,419–433,479–548; external titlebars | B/A/W R: stock render titlebar configuration/visibility, minimize/maximize/tile/close, drag-to-restore, button actions, CSD exemptions; contain layout inside scene | O: no Hyprland plugin ABI; native titlebar metadata/renderer and bounded typed hit zones; install real consumer and prove |
| I13 | default/hypr/looknfeel.lua:80–111; toggles; themed/hyprland.lua.tpl | W/B R: stock-visible rounding, animation curves/leaves, opacity, shadows/blur as actually used, startup hold, cursor; no authority animation clock | P gaps/borders; **D201 per-window opacity composition** (closed active/inactive thousandths, separate opaque override, XRGB dim+opacity/border and premultiplied ARGB blending in software/GL worker, damage recompose, worker-SIGKILL/lock/unlock exact frames, pinned transparency-toggle real proof; blur/glassy SKIP); O stock appearance, rounding/animations/shadows/blur/glassy/theme switching/startup hold/cursor/reduced-motion toggle |
| I14 | default/hypr/gestures.lua:11–21; input.lua, disabled-input-device.lua; media bindings | A/B/W R/C: touchpad gestures / workspace and menu actions, device enable, layout, media/print, lid switches | P native editing/keymap, media/repeat/scroll; O complete gestures/lid and actual external effects |
| I15 | omarchy-clipboard-paste-text, bindings/clipboard.lua; bindings/input-method.lua and jis.lua | B/A R: stock callback timers, send_key_state, focus restoration, universal paste, IME switch; input serial and lock semantics | P D193 universal `SUPER+A/C/V/X` callbacks through persistent external Lua + typed authority `key_state` (50 ms up timer, terminal-tag `CTRL+SHIFT+V`, real `wl-clipboard`/GTK3/foot proof, lock refusal, adapter-loss/deadline release); text copy and agent native input; P D195 closes `hyprctl dispatch o.universal_paste` through the installed closed callback alias: shim emits only `symbol universal_paste <id>`, protocol v5 `hello 5` since D206 (v4 `hello 4` at D195) carries staged `action universal_paste <alias>` + `action=1` ack, authority `omarchy-adapter-action universal_paste` queues through bounded alias dispatch with last-known-good/clear/reject semantics; real pinned `omarchy-clipboard-paste-text --universal` delivers exact GTK3 `script-gtk-text`, foot `script-foot-text` and direct IPC `ipc-foot-text`, refuses while locked with no leak, preserves action/connection across worker SIGKILL (`working-day-court-1798571887`/`-1798571907` 21/3/6/0 across 30, `key_state_ops=6`); P D196 moves terminal/transparent tags into authority window state and exposes them truthfully in Lua active-window state and Hyprland clients JSON (`pinned:false`) so terminal-tag clipboard dispatch and `get_active_window().tags` read one authoritative source; plain/`--shift-insert` require absent `wtype` (BLOCKED/SKIP); D200 executes the same bounded persistent callback/timer surface for allowlisted `hl.on` events with live queries/closed window dispatch and pcall-redacted errors while preserving universal paste key-state semantics and lock refusal; O `jis.lua` KP_Add/asciicircum, real IME/Fcitx, focus-restoration parity, multi-output/layer/startup events, workspace-mode runtime rules; current agent non-US text failure must reject/resolve exactly |
| I16 | Quickshell event decoder; monitor watcher and shell remote-session service | A/B R: definitive event names, payload fields, ordering and reconnect; see §4 | P existing events and special events D183; P D208 ordered shared snapshot diff from generation-stamped watch (immediate change wake, timeout re-arm, bounded reconnect, no duplicate/reordered events; real Hypr/Quickshell shell event consumption); O missing required lifecycle and urgency events |
| I17 | Native control snapshot, watch, capture, input; stock shell queries | A/B R: single actual keyboard focus, separate remembered per-workspace focus; identical generation-stamped truth, no focus stealing | P native; O reviewer observed duplicate focused flags with special workspace; bound input/text and lock/capture races. D204 native agent text now uses a 48-key ordinary input pool (XKB 10..=65), reserved Return/Tab, up to 9 phases / 1024 bytes / 432 distinct with explicit rejection, shortcut bypass and exact human-keymap/modifier restore; real GTK3/Qt6/foot multiline and Chromium 159 us/de/fr read-back (`usability-court-1798590010`, `browser-court-1798589917` 11/11, Chromium non-BMP emoji honest SKIP); lock/focus/worker-SIGKILL and shortcut-bypass oracle pass; D205 adds exact fullscreen 0/1/2 and verified client/layer pid truth in the hybrid-state surface without changing native focus/text semantics |

### C. Quickshell and unmodified shell

| ID | Actual consumer | Required integration / owner | D186 / proof |
|---|---|---|---|
| Q01 | shell/plugins/bar/Bar.qml; widgets/Workspaces.qml, ActiveWindow.qml | A/B R: layer shell, output monitor matching, active workspace/window, focus, close, panel/exclusive zones | P stock bar/middle-click/geometry; O all monitor modes and widgets |
| Q02 | shell/plugins/dock/{Dock,DockWindow,DockMovePreview,AppGrid}.qml | A/B R: foreign-toplevel and Hyprland toplevel mapping, focus grab, app grouping, context menu, activation/minimize, floating mode | P mapping/focus-grab/dock popup; O full restore/group/titlebar/multi-monitor |
| Q03 | shell/Ui/{PopupCard,OverlayWindow,PanelKeyCatcher,KeyboardPanel}.qml; menu, emoji/image picker, reminders, OSD | A R: correct layer stacking, input regions, popup/grab, exclusive keyboard modes, monitor-local positioning/dismissal | P real layer/GTK popups; O each stock overlay action, lock and worker fault |
| Q04 | shell/shell.qml GlobalShortcut; default/omarchy/shortcuts | A/B R: all stock global shortcut registrations, press/release, no collisions and correct result | P 46 registered, combined shortcut proof; O all actual workflows |
| Q05 | shell/plugins/notifications/Service.qml; polkit/PolkitAgent.qml, fingerprint panel | E/A/B R: actionable notifications, Quickshell external auth, layer/focus/monitor selection, permission prompts | P generic layer handling; O real DBus service interactions/lock privacy |
| Q06 | shell/plugins/clipboard/{Clipboard.qml,capture.sh,persist.sh,sweep.sh} | A/E R: ordinary clipboard, privileged data-control, MIME text/image, watcher, persist/sweep, restart, permission and lock | P D184 stock text history; O differential image and persistence; existing gate open |
| Q07 | shell/plugins/services/idle/Service.qml, screensaver.py; lock/Service.qml | A/E R: idle notify, inhibitors including DBus ScreenSaver requests, screensaver, PAM lock, surface per output, recovery | P real idle/re-arm, lock isolation, bounded surface-bound `zwp_idle_inhibit_manager_v1` inhibition (D233) and D234 authority window-rule `idle_inhibit` (`always`/`focus`/`fullscreen`) window inhibitors sharing suppression/fresh-re-arm semantics and `idle_window_inhibitors` status; O logind/PAM/DBus ScreenSaver inhibitor, actual auth/sleep semantics and script environment |
| Q08 | shell/plugins/services/nightlight/Service.qml:51,60; bin/omarchy-toggle-nightlight | W/B/E R: hyprsunset identity/temperature and CTM mediation with reference capability | O currently rejects; virtual output color oracle; no claimed physical color |
| Q09 | shell/plugins/panels/monitor/Panel.qml; monitor scripts | A/B/W R: output identity, layout/persist/scale/rotation and correct hotplug events | O: dual virtual output |
| Q10 | shell/plugins/background/Background.qml; services/BackgroundIntro.qml, BackgroundSwitch.qml; startup-cover/restart-cover; OWE | W/E/A R: stock wallpaper/video layer, lock background, cover and capture, visibility and power lifecycle | P general layers; O actual OWE and cover workflow |
| Q11 | shell/plugins/services/remote-session/Service.qml; Gliff | A/B/W/E C: actual remote/share events and scoped capture exception; consent, stop/revoke, no shell-private pixels | O: trace installed package; don't expose global capture or arbitrary input |
| Q12 | shell/services/AppLibrary.qml; plugins/agents/Panel.qml; launchers | A/B/E R: ToplevelManager, app launch/focus, session-scoped identities; agent native API additive | P bounded real app/shell; O stock application/agent panel actions |
| Q13 | KeyboardLayout.qml, Commons/InputMethodState.qml, Commons/InputDevices.qml | A/B/E R: real keyboard group, layout switching, IME state and device queries, change events | P D175 real DE/FR keymap; D205 `devices -j` reflects the authority's installed compiled keymap layout/variant (default us, real de(nodeadkeys)/fr, unknown honest empty) and `input:kb_layout`/`kb_variant` getoptions are authority-backed/refused when unknown; O actual UI switching, physical device enumeration/hotplug and Fcitx workflows |
| Q14 | Panels audio, Bluetooth, network, power, camera, fingerprint, weather, local models, Tailscale, tray, battery, media, system-update, other installed plugins | E/A R or C: retain actual DBus/PipeWire/network/media/UPower/policy services; test panel open/action/close, positioning and external state | X/O: no reimplementation. Some have only indirect shared QML dependency; all enabled plugins need acceptance |
| Q15 | shell/Commons/Style.qml; applyTheme; bin/omarchy-theme-set/refresh; themed templates | B/W/E R: live style options and theme propagation incl correct Qt/QML fonts/icons/colors, borders, rounding and transitions | P limited options and panel geometry; O unmodified complete theme apply |

### D. External packages, app protocol and UI functionality

| ID | Stock consumer/package | Required narrow contract / owner | D186 / proof |
|---|---|---|---|
| E01 | foot, Chrome, GTK/Qt/Electron, stock Omarchy apps | A/W R: xdg toplevels, menus/subsurfaces, window geometry/input regions, configure states, frame callbacks, decoration/activation | P many real toolkit/browser proofs; O ordinary app suite, more popup cases and dynamic sizes |
| E02 | wl-clipboard, toolkit selection, history | A/E R: wl_data_device, primary, wlr/ext data-control, visibility/permission, exact transfer/empty and disconnect handling | P real tools/D184, O differential gate text+image/bounded stress |
| E03 | file manager, Chrome, editor | A R: Wayland DnD offer, actions, drag serial ownership, cancellation/lock | O; clipboard object graph is not DnD |
| E04 | fcitx5, fcitx5-gtk/qt, chewing, mozc, hangul, Chinese/table add-ons | A/E R: actual text-input v1/v3 and input-method v2 where negotiated; preedit/commit, candidate geometry, focus and lock | P human international keymap; O real IME. No IME linguistic engine inside Pikes |
| E05 | wtype, clipboard scripts, stock automation | A/B R: scoped virtual keyboard and authorized text/keys as actually used, user priority, keymap transfer lifetime | O stock wtype. D189/D204 agent native text now cannot report wrong chars as successful: 1024-byte/432-distinct multiline over ordinary XKB≤255 keycodes with reserved Return/Tab, explicit rejection before any delivery, exact read-back across GTK3/Qt6/foot/Chromium us/de/fr, shortcut bypass and restored keymap/modifiers; delivery=dispatched/acceptance=unconfirmed never claims app acceptance; Chromium non-BMP emoji SKIP recorded |
| E06 | grim, slurp, omasnap, bin/omarchy-capture-region, capture-screenshot/text/qr | A/B/W/E R: wlr capture, ext image-copy source/output/window where required, geometry selections, cursorpos, bounded capture permission, screenshot/file/clipboard outcome | P native agent capture, O actual stock screenshot/annotation/selection/region/clipboard |
| E07 | Omasnap scrolling capture | A/E R/C: current source uses wlr virtual pointer v2 output-specific, axis injection; pin package and exercise ordinary scroll capture | O candidate; privileged, bounded and lock-denied. Reuse trusted input, no arbitrary global remote-control path |
| E08 | hyprpicker; freeze-screen capture script | W/A/E R: selected pixel color, freeze buffer interaction, cancel, cursor; trace required protocols | O. No picker GUI in authority |
| E09 | xdg-desktop-portal-hyprland + gtk; Folio; gnome-keyring; portal config | E/B/A/W R: D-Bus backend selection, correct desktop env, file chooser, secrets delegation, screen share lifecycle and consent | X/O: retain real portal backend; adapter only when needed and verified; no portal in authority |
| E10 | hyprland-preview-share-picker; config/hypr/xdph.conf; picker YAML | A/W/E R: real window/output preview selection; current upstream picker binds Hyprland toplevel export and wlr screencopy; pin and prove | O: current exclusion unsafe; use existing capture primitive with protocol-specific bounded wrapper if required |
| E11 | portal backend, PipeWire/WirePlumber, Chrome/Electron/Gliff | A/W/E R/C: actual window/output/region source selection, streaming formats, cursor, capture redaction, cancellation/revoke, lock; optional input/workspace capture only if stock paths need them | O: no native API substitution for portal consent. Trace installed backend and all stock share types |
| E12 | gpu-screen-recorder; wf-recorder fallback; bin/omarchy-capture-screenrecording | A/W/E R/C: real capture/region and optional portal, stream cadence, audio via existing services, webcam overlay, valid file | O: exercise virtual software path where reference supports; GPU-only path BLOCKED under lab-only policy rather than skipped green |
| E13 | Xwayland, X11 tools, xorg-xrandr; games and legacy app rules | A/E/B R: use Xwayland server, bounded XWM integration, X clipboard, input, window state/scaling/environment; no reimplementation of X11 protocol | O: real X11 app and Xwayland lifecycle inside guest |
| E14 | stock toolkit apps and Qt Wayland; Mesa/EGL/Vulkan | A/W R: DMA-BUF/feedback/modifiers, fence lifetime and explicit sync only as necessary, import failures, software fallback; frame/presentation evidence precise | P SHM/GL synthetic, O guest accelerated/real buffer clients; physical claims prohibited |
| E15 | browsers, games, VM clients | A R/C: shortcut inhibit, relative pointer, pointer constraints, cursor shape and output scaling, fractional scale/viewporter | P nested parent-side inhibit not server-wide client protocol; O actual server protocol consumers |
| E16 | input devices/graphics tablet/touchpad/touch | A/W/E C: needed device protocols, libinput mapping, capabilities/gestures and correct virtual output coordinates | O; only profile-enabled device branches; physical device unavailable in lab |
| E17 | hyprsunset, hyprcursor and stock cursor/theme assets, hyprland-guiutils | W/B/E R/C: preserve necessary CTM, cursor themes/size, stock dialogs when actually invoked | O: inventory exact helper calls, do not port unrelated Hyprland UI utilities |
| E18 | Audio/brightness/network/printing/keyring/power packages | E/B R: keep stock services and commands; verify actual effect via guest capability or controlled external-service oracle | X; media/brightness dispatch observed, effects explicitly SKIP. No audio/network/device daemon in Pikes |

### E. Outputs, memory, lifecycle and evidence

| ID | Stock consumer | Required capability / owner | D186 / proof |
|---|---|---|---|
| H01 | default/hypr/monitor-settings.lua; monitor-workspaces.lua (ten-workspace blocks per monitor); monitor-watch and panel | A/B/W R: multi-output geometry, stable connector identity, mode/scale/transform/mirror, per-output workspaces, persistent layout/hotplug migration | O: virtual multi-output and hotplug differential, two outputs with mixed scale |
| H02 | bin/omarchy-hyprland-monitor-clamshell; sleep-monitor; sleep-lock service | A/B/W/E R/C: output disable/enable, lock before sleep, logind inhibitor proof, seat resume and DPMS; lid branches | O: virtual guest simulated/real guest sleep paths as supported; physical outcome unverified |
| H03 | logind/seatd/VT, virtual DRM/KMS/virtio/VKMS, Mesa | A/W/E R: session device ownership, resource retirement, fallback, output recovery and accurate completion semantics | P earlier guest court (synthetic); O integrated full VM session and virtual outputs; no physical claim |
| H04 | 1440p/4K, multiple workspaces/large app buffers | A/W R: bounded resolution-aware memory by actual dimensions, output vs retained snapshots, transactional resize, rejection visible to consumer and no leaked frame | P D228 resolution/lock/output accounting 320x240-5120x2880; P D238 proportional full-resolution court (`resolution-court-1798695533`): real full-screen GTK3/Qt6/foot + full-resolution wallpaper/overlay layers + multiple full-size tiled windows + exact full-window capture + transitions + lock + worker recovery at 320x240/1440p/4K/5K, four full surfaces accepted/fifth rejected before copy, 982/0/61 full suite. O physical/GPU/Hyprland differential, Chromium browser layer and stock wallpaper assets remain BLOCKED/SKIP |
| H05 | all consumers during lock and recovery | A R: no raw leak, stale completion, wrong-target event, forbidden frame, worker fence; no unsafe restart/auto-login | P full bounded 100k earlier, D186 targeted courts; O cross-consumer differential fault campaigns at end |
| H06 | native AI/CLI/API, hidden nested session; later Omarchy agent desktop | B/A/W R for Pikes advantage, C for pinned stock consumer: stable target, capture hierarchy, generation guard, layout-independent text, hidden recovery and no parent focus theft | P hidden Chromium form reviewer and native courts; D204 ordinary-keycode-pool multi-phase text (48-key pool, 9×48=432 distinct, 1024 bytes, reserved Return/Tab, shortcut bypass, keymap/modifier restore, real GTK3/Qt6/foot multiline + Chromium 159 us/de/fr read-back; non-BMP emoji SKIP); O paired benchmark in authorized combined image; newer upstream agent desktop separately pinned |
| H07 | performance and idle footprint of deployed stack | A/B/W/E R: compare entire compositor-required process group, shell equally, not one authority; event-driven adapter, no periodic work if unnecessary | P bounded startup/RSS single terminal evidence; P D208 same-test pre/post event-driven adapters: Hyprland open/title 95/101 ms -> 2/5 ms, idle adapter CPU/ctx 1,570,773 ns/348 -> 0/0 per 1000 ms (authority 1,238,768 ns/10 -> 0/0); Lua adapter+child callback 101 -> 2 ms, idle 1,897,977 ns/47 -> 149,582 ns/20 per 1000 ms; no-callback Lua no watch; O equivalent workload and complete installed stack latency/memory |

## 4. Quickshell-specific source delta (v0.3.2, not guesswork)

[Quickshell exact upstream tag](https://github.com/quickshell-mirror/quickshell/tree/v0.3.2); [connection.cpp](https://github.com/quickshell-mirror/quickshell/blob/v0.3.2/src/wayland/hyprland/ipc/connection.cpp#L288); [Pikes event serialization](https://github.com/infinityabundance/pikes/blob/5db9565a7178122a49c4c23337eca5023769ac2b/src/compat_adapter/hypr_ipc.rs#L928).

The module requests j/status, j/workspaces, j/clients and j/monitors; the existing Pikes request subset matches these names, but not necessarily every field. It decodes events, as shown below. The five missing literal event emitters should be admitted with the underlying state operation, not faked by sending arbitrary notifications.

| Event consumed by Quickshell | Source locator | Pikes emitter |
|---|---|---|
| configreloaded | connection.cpp:288 | present |
| monitoraddedv2 | :292 | not found in serializer |
| monitorremoved | :318 | not found |
| createworkspacev2 | :344 | present |
| destroyworkspacev2 | :365 | present |
| focusedmon | :401 | present |
| workspacev2 | :416 | present |
| moveworkspacev2 | :427 | not found |
| renameworkspace | :438 | not found |
| fullscreen | :455 | present |
| openwindow | :464 | present |
| closewindow | :495 | present |
| movewindowv2 | :525 | present |
| windowtitlev2 | :553 | present |
| activewindowv2 | :571 | present |
| urgent | :582 | not found |

The stock shell additionally consumes special-workspace events (D183/D184 prove the specific event path). Quickshell supports wlr screencopy v3, Hyprland toplevel export v2, and standard image-copy capture; validate its actual selected fallback with pinned build flags, not every compiled module. Toplevel matching depends on stable hex addresses in IPC and mapping protocol handles. A direct event subscription must receive consistent snapshots and ordered changes when adapter restarted. Workspace address is used for identity if supplied, else id; name-based fallback is not a license to send incorrect IDs. Hotplug creates/removes monitor objects and refreshes from IPC. Urgency must reflect actual supported app activation policy, not fake successful focus.

Field-level closure: parse reference JSON and extract keys used by Quickshell monitor/workspace/toplevel implementations and actual jq expressions in shell scripts, including types and null/error/no-window semantics. Add a field manifest; use typed truth only, not constant values to satisfy a widget.

## 5. Pinned upstream acceptance tests: reuse them

The exact tree includes test/acceptance.d/{apps,base,cups,input-methods,menu,monitor-panel,overlay-monitor,panels,security,session,shell-surfaces,system}-test.sh; also input-method-state.py / input-method-notifications.py. Additional focused tests include hyprland-default-config, binding-conflicts, floating-workspaces, workspace-layout, qconsole, pop, monitor-settings, monitor-workspaces, reload-guard, software-rendering, session-lock, shutdown, window-close-all, transparency, keyboard-layout, JIS bindings, capture-picker-binds, screenrecording, idle, lock, sleep, clipboard, dock, remote-session, system-login, crash-capture, restart-hyprctl, theme-staging. Use stock assertions when applicable, distinguish stubs/mocks from real behavior, and port only test drivers/wrappers if the lab restricts their runtime; do not patch unmodified production consumers to green their tests. Source listing and 50 fetched files do not mean these tests were run.

## 6. Turn the atlas into one executable release ledger (not more hand-maintained docs)

Extend the existing lab/compat-requirements manifest (or use a versioned successor with a deterministic converter; preserve IDs and evidence rules). Don't create another competing truth. Each atomic row contains:
- exact stock Omarchy revision; package name/version/arch/build flags and installed file path/hash;
- consumer source, executable, call path, condition, trigger, interface/operation and params/response schema;
- actual reference artifact (exec, socket, bind, D-Bus, file/option/event, consequence);
- required/conditional/excluded/advantage class and rationale; owner A/B/W/E;
- Pikes implementation pointer; explicit known difference and safety/permission contract;
- paired oracle IDs, reference/Pikes commits/image digests, scenario hash, outcome, measured resource cost;
- status observed-source, observed-runtime, partial, proven, blocked, failed, excluded-with-evidence or unknown. Unknown remains non-passing.

Example contract: capture.picker.window_preview / consumer hyprland-preview-share-picker / selected via config/hypr/xdph.conf / upstream-source evidence of Hyprland toplevel export; pinned installed bind version unknown / owner A protocol lifetime, W capture, E picker / oracle browser screen-share select named window, preview correct, consent, stop, lock and worker recovery / verdict OPEN until actual installed version and paired workflow.

### Stage C0 — exhaustive installed-system closure, all inside the bounded lab

Use current repository lab launcher and AGENTS.md resource requirements. No host display, input devices, system bus, runtime, login or compositor launch. A single combined-image network build is **not** authorized by this report. Ask for explicit approval if needed, then pin and build with enforced cgroups and network only for dependency fetch, all subsequent work offline. Prefer existing images to advance current gates. Preserve sparse fast unit/test image; use separate acceptance/profile layer, not new runtime dependencies in authority. Use a disposable guest with actual stock services and unmodified consumers for differential reference.

1. Enumerate pacman -Q, -Qi, -Ql, package dependencies/dependents and executable/library/plugin files, systemd user/system units, desktop entries, DBus service metadata, config, hooks, migrations, theme variants, runtime markers. Include package solver install/remove/update and actual titlebars ABI constraint. Document each root package as direct, indirect client/service, non-consumer, conditional, or unknown. Package inventory must close transitively; no assumption that all 181 need compositor code.
2. Record bounded exec/connect/open/registry/bind and D-Bus observations in guest reference during named scenarios. Include direct protocol clients and scripts using dynamically constructed command strings; follow external package imports and installed library symbols. Record path/interface/action names and sanitized metadata; use test fixtures and hashes, not raw user text/clipboard/pixel logs or real secrets. Never trace host. Separate PID authority/adapter/renderer/service scopes. Keep exact versions and inspect actual protocol XML and object behavior.
3. Map every observed interface/operation to an existing or new row. Reconcile omissions, stale optional classifications, false successes and fields. For installed packages not exercised, mark conditional or blocked, do not silently certify. Use a separate coverage matrix for migrations applicable to this pinned revision; historical files are not current required features.
4. Run equivalent paired workflows. Use real stock mechanism (not native Pikes CLI as replacement for a broken stock consumer). Verify actual consumer result, including expected refusals. For timing/generation differences compare semantics and declared tolerances, not absolute timestamps or synthetic IDs. Re-run only affected courts per slice, then full gate and recovery campaigns.
5. Gate: no required unknown, missing, blocked, failed or mismatched contract can become PASS; classify every observed edge. Optional branch that stock exposes as supported must match or make its profile-specific limitation explicit. A warning disappearing, successful config load, registered global, returned JSON or command success alone never counts.

## 7. Implementation order and scope firewall

Phase 1: fix D186 correctness (layout-independent agent text, one true focus, keymap staging epoch boundary, scratchpad overlay); reconcile existing nine behavioral rows using real differential courts; no new protocol without consumer evidence. Complete stock external IPC and Lua callback/config query behaviour before adding more unrelated authority features. This unlocks many stock scripts at once.

Phase 2: close remaining stock WM operations, rules, minimize/restore/group/drag/layout and stock titlebar facade; full shell plugin and theme/cover/clipboard flows, actual external launch/notification services. Native operations shared by Hyprland adapter and Pikes CLI, no duplicate reducers.

Phase 3: capture family used by actual installed Omasnap/grim/slurp/share-picker/portal, scoped virtual input, IME, DnD, Xwayland, output scale/resize. One capture engine, wrappers for only the negotiated interfaces; no screenshot annotation UI, encoding, portal DBus replacement or IME engine in authority.

Phase 4: virtual multi-output/workspace topology, output scheduling/geometry and actual package/boot/login/update/lock/logout lifecycle inside Docker/QEMU. Physical hardware capability explicitly not verified, not a current work item; separate release label limited to VM profile, not a universal desktop drop-in claim.

Phase 5: exact stock acceptance suite plus long scripted working-day differential, hidden Chromium agent workload in same guest, fault exercises at meaningful boundaries. Record a 30-second demo after representative workflows pass. This is a staged release of the agent desktop first if desired, without changing the full pinned drop-in destination.

### Razor-thin rules
- Preserve authority owned truth for security, protocol objects, layout/focus/lock, output intent, buffer/snapshot lifetime and transactional admission. Reuse typed primitives.
- External adapter owns Hyprland-specific parsing, query serialization, Lua, policy translation, plugin facade, session packaging; worker owns renderer-side animation/color/rendering. Existing daemons (Quickshell, OWE, D-Bus, portals, PipeWire, Fcitx, Xwayland) remain separate.
- Need a named consumer, failing scenario, typed boundary and measured cost for every addition. No arbitrary Hyprland ABI or all global versions. Unsupported unneeded commands refuse explicitly; required commands cannot quietly no-op or lie.
- Keep existing authority, renderer, adapter, deployment, dependency, binary, RSS and idle limits meaningful. At D186 only 108 authority and 154 deployment SLOC headroom remain. Consolidate demonstrable duplication; allow a deliberate measured budget adjustment for required semantics; never minify code or shift counters to hide costs. Track *full deployment* too, not only authority.
- Use event-driven watch/status for adapter and human/agent displays; do not poll compositor unnecessarily or perform presentation animations inside authority. Preserve the Pikes native control API and truthful completion evidence. Do not log secrets or raw user events.
- Distinguish **drop-in verified in pinned virtual profile** from physical GPU/login/display support; no claims about physical latency, scanout, GPU reset, all hardware or unrestricted user/custom plugins. Same visual settings on both systems for perf comparison; exact allowance/tolerance for transitions and capture.

## 8. Performance comparison that proves the value proposition

Same locked image (explicitly authorized combined build if missing), same parent/guest, output count/resolution, renderer capability (software vs software), app build/options, shell/theme, task input and expected application result. Randomize/interleave at least 10 runs each, report median and range (p95 with sufficient sample), cold and warm starts separately. Whole compositor group PSS/RSS/USS where meaningful incl adapter/worker/supervisor; shell and common external services separately and whole session total. Idle hidden and visible CPU/wakeups, steady content update cost, capture/input latency, task wall time, frame evidence at the correct boundary, resource bounds, no reallocation on ordinary transitions. Compare no-fault performance separately from faults. Pikes renderer kill vs monolithic Hyprland kill is an architecture failure-domain comparison, not equivalent physical GPU reset; Pikes authority death a control. Record client connection/PIDs and task success without replay, partial application state, no host focus theft. All results label software/virtual lab, no input-to-photon or physical safety inference.

## 9. Sources and reproduce pointers

- [Pinned Omarchy source](https://github.com/omacom/omarchy/tree/470ba00c2fc246eaa5903863d9a81c48225687e1), [base packages](https://github.com/omacom/omarchy/blob/470ba00c2fc246eaa5903863d9a81c48225687e1/install/omarchy-base.packages), [Quattro tiling config](https://github.com/omacom/omarchy/blob/470ba00c2fc246eaa5903863d9a81c48225687e1/default/hypr/bindings/tiling.lua), [workspace modes](https://github.com/omacom/omarchy/blob/470ba00c2fc246eaa5903863d9a81c48225687e1/default/hypr/workspace-modes.lua), [portal config](https://github.com/omacom/omarchy/blob/470ba00c2fc246eaa5903863d9a81c48225687e1/config/xdg-desktop-portal/hyprland-portals.conf), [acceptance tests](https://github.com/omacom/omarchy/tree/470ba00c2fc246eaa5903863d9a81c48225687e1/test/acceptance.d).
- [Pikes D186 source](https://github.com/infinityabundance/pikes/tree/5db9565a7178122a49c4c23337eca5023769ac2b), [pinned fixture](https://github.com/infinityabundance/pikes/blob/5db9565a7178122a49c4c23337eca5023769ac2b/lab/omarchy.lock), [Hyprland lock](https://github.com/infinityabundance/pikes/blob/5db9565a7178122a49c4c23337eca5023769ac2b/lab/hyprland.lock), [primary package lock](https://github.com/infinityabundance/pikes/blob/5db9565a7178122a49c4c23337eca5023769ac2b/lab/image-packages.lock), [compatibility audit](https://github.com/infinityabundance/pikes/blob/5db9565a7178122a49c4c23337eca5023769ac2b/docs/compatibility-audit.md), [target profile](https://github.com/infinityabundance/pikes/blob/5db9565a7178122a49c4c23337eca5023769ac2b/docs/compatibility-profile.md), [behavior court](https://github.com/infinityabundance/pikes/blob/5db9565a7178122a49c4c23337eca5023769ac2b/lab/compat_behavior_court.sh), [AGENTS.md](https://github.com/infinityabundance/pikes/blob/5db9565a7178122a49c4c23337eca5023769ac2b/AGENTS.md).
- [Quickshell v0.3.2 upstream](https://github.com/quickshell-mirror/quickshell/tree/v0.3.2), exact installed-package build flags still to verify; [Hyprland IPC decoder](https://github.com/quickshell-mirror/quickshell/blob/v0.3.2/src/wayland/hyprland/ipc/connection.cpp), [screencopy manager](https://github.com/quickshell-mirror/quickshell/blob/v0.3.2/src/wayland/screencopy/manager.cpp).
- **External source leads, not pinned package proof:** [picker](https://github.com/WhySoBad/hyprland-preview-share-picker/blob/HEAD/lib/src/frame.rs); [portal backend](https://github.com/hyprwm/xdg-desktop-portal-hyprland/blob/HEAD/src/core/PortalManager.cpp); [Omasnap capture](https://github.com/omacom/omasnap/blob/HEAD/src/surface-capture.cpp), [scroll](https://github.com/omacom/omasnap/blob/HEAD/src/scroll-inject.cpp); [titlebars](https://github.com/omacom/omarchy-hyprland-titlebars/blob/HEAD/README.md).

**Conclusion:** D186 has convincing bounded progress on session recovery and real application/shell behavior. It has not yet closed the installed Omarchy consumer contract. A narrow, executable consumer atlas—not implementing Hyprland feature-for-feature—should be the governing roadmap. The user-facing ideal is unchanged Omarchy with reduced compositor cost, deterministic recovery and native agent capabilities; only actual paired evidence earns that claim.

## 10. D192 working-day court snapshot (2026-12-29)

The bounded scripted working-day court (`tests/working_day_court.rs`, `./lab/run working-day-court`) now provides repeatable real-consumer evidence against the production software-headless authority inside the pinned offline lab image: **18 PASS / 3 SKIP / 5 BLOCKED / 0 FAIL** across 26 scenarios (`working-day-court-1798566851`/`-1798566874`), all PASS lines labeled `claim=pikes_only`. It exercises foot 1.29.0, GTK3 3.24.52, Qt6 6.12.1, DE/FR keymaps, agent text input, two real terminals for WM/resize/focus and D190 special-workspace dim/qconsole pixels, worker SIGKILL recovery, lock input isolation, the unmodified pinned Quickshell 0.3.2 shell with `pikes-compat-hypr` + `pikes-compat-lua` (baseline, workspace/special events, `SUPER+SPACE` menu, stock clipboard history), `hyprctl` closed read queries and real Lua adapter reload. Honest absences are SKIP (`file_manager`, `theme_live_apply`, `physical_gpu_drm_seat_login`) or BLOCKED (`browser_workflow`, `notifications_and_portal`, `screenshot_and_capture_tools`, `idle_inhibitors_and_logind`, `differential_vs_hyprland` because no pinned Hyprland reference container/guest is present and no image build is authorized). This does not close any atlas contract matrix row or gate in §3–§6; Phase 1–5 work remains in `TODO.md`. D192 also fixed a renderer full-output damage defect on max `dim` change (`src/backend/worker.rs`, regression `tests/renderer_dim_recompose.rs`). See `docs/decisions.md` D192, `docs/evidence.md` D192 and `docs/contracts.md` §93.

**D194 pinned window-script update:** the same court now reports **20 PASS /
3 SKIP / 6 BLOCKED / 0 FAIL across 29 scenarios**
(`working-day-court-1798570375`/`-1798570394`) with the new
`pinned_window_scripts` PASS: real unmodified `omarchy-hyprland-focus-app`,
`omarchy-hyprland-window-tile`, `omarchy-hyprland-window-tiled-fullscreen-toggle`
and the `omarchy-hyprland-window-width` geometry path execute through the
private `hyprctl` shim and real `pikes-compat-hypr` with exact focus,
fullscreen/worker-kill/baseline-layout/pixel, maximized `10,36,300x194` and
width `141` restore oracles; `window_width_notification` is an explicit
BLOCKED line (no user D-Bus/notify-send). See `docs/decisions.md` D194,
`docs/evidence.md` D194 and `docs/contracts.md` §95. This does not close any
remaining atlas row or gate.

**D195 closed universal-paste update:** the same court now reports **21 PASS /
3 SKIP / 6 BLOCKED / 0 FAIL across 30 scenarios**
(`working-day-court-1798571887`/`-1798571907`) with new
`universal_paste_script` PASS: real unmodified pinned
`bin/omarchy-clipboard-paste-text --universal` invokes the real private
`hyprctl` shim `dispatch 'o.universal_paste'` -> exact closed Hyprland IPC
mapping -> authority `omarchy-adapter-action universal_paste` -> installed
Lua callback alias; exact GTK3 `script-gtk-text`, foot
`script-foot-text`, direct Hyprland IPC `dispatch o.universal_paste`
`ipc-foot-text`, locked refusal with unchanged GTK log/no callback/no queued
dispatch/no lock-key leak, worker-SIGKILL action/connection preservation,
physical typing afterwards and measured `key_state_ops=6` are proven. Shim
symbols are closed (`symbol universal_paste <id>` only), adapter protocol is
v5 (`hello 5`; v3/v4 rejected; v4 at D195, D206 bump), install carries one bounded `action
universal_paste <alias>` with `action=0|1` ack, alias book/authority swap
only on matching success, retain last-known-good on rejected installs, clear
on accepted no-symbol install/disconnect/replacement and expose
`adapter_action_installed=0|1`. Default `test-1798571930` 633/0/50;
`budget-1798571535` PASS (authority 43,951/44,200; adapter Rust 5,834/5,950
with documented measured revision 5,750 -> 5,950; Lua shim 1,144/1,160;
deployment 56,196/56,300) and `footprint-1798571811` `budget_verdict=yes`.
Plain/`--shift-insert` paths still need absent `wtype` (BLOCKED/SKIP); no
arbitrary symbol/action, clipboard image/sweep/persist, `jis.lua`/IME,
diagnose schema change (`field_count=76`) or differential/physical claim. See
`docs/decisions.md` D195, `docs/evidence.md` D195 and `docs/contracts.md`
§96. This does not close any remaining atlas row or gate.

**D196 authority window-tags and bounded pre-map placement update:** the same
court now reports **22 PASS / 4 SKIP / 6 BLOCKED / 0 FAIL across 32 scenarios**
(`working-day-court-1798573302`/`-1798573711`, peaks 391,294,976 /
390,373,376 B) with new `window_rule_policy` PASS and honest
`window_rule_unsupported` SKIP. The real pinned config plus 7 closed test rules
(authority `adapter_rules=81`, adapter `event rule_unsupported total=56 pin:4`)
run through the real external Lua adapter and prove: real GTK3
float+center+size `200x120`+border0 -> exact `60,60,200x120`, real foot
move+size `20,30,180x100`, `float` then `tile=true` -> tiled `12,12,296x216`,
fullscreen -> `0,0,320x240`, maximize -> `10,10,300x220`, exact configures,
authority tags (`rule-float*`/`rule-move*`/`rule-tile-tag*`/`rule-full-tag*`/
`rule-max-tag*`), pixel oracles and worker-SIGKILL preservation. The shim
property allowlist is closed (`+/-tag`, `float`, `center`, literal size/move,
fullscreen, maximize, border_size 0..20, no_initial_focus, tile=true); ordered
evaluation uses the existing bounded rule matcher (tags accumulate, tile forces
tiled, last property wins); unsupported expressions/pin/idle/opacity/titlebar
fields are counted by reason, never approximated. Authority stages <=4 bounded
pending maps with 200 ms deadline, validates token/generation/unlocked/
connected state, applies tags/floating rect/border/mode atomically and falls
back deterministically to default tiled/focused on no adapter/malformed/stale/
timeout/disconnect/reload/full/queue-full/client-cancel/lock without blocking
input/lock/presentation. `omarchy-state` adds optional `window_tags` (4-field
`window_meta` unchanged); adapter state uses authority tags; Hyprland JSON
carries truthful `tags`/`pinned:false`. Default `test-1798573611` 639/0/50;
`lua-adapter-court-1798573481` PASS (`adapter_rules=74`, 213/67/95/51 skipped
39); `budget-1798573445` PASS (authority 44,817/45,700; adapter Rust 6,430/6,560;
Lua shim 1,237/1,270; deployment 57,658/58,900; stripped authority
4,328,560/4,420,000 B; Lua adapter unstripped 3,347,664/3,420,000 B) and
`footprint-1798573479` `budget_verdict=yes`, all oom_kill=0. Explicit SKIPs:
monitor-relative expressions, pin, idle_inhibit, no_screen_share/no_focus,
opacity/rounding/no_shadow/no_anim/keep_aspect_ratio, xwayland/content/float/
fullscreen/pin match keys, dynamic workspace modes, `get_windows({tag})`,
plugin/titlebar fields, distinct initial-title tracking; no diagnose schema
change (`field_count=76`) and no differential/physical claim. See
`docs/decisions.md` D196, `docs/evidence.md` D196 and `docs/contracts.md`
§97. This does not close any remaining atlas row or gate beyond the bounded
I11/I06/I15 slice annotated above.

**D197 stock minimize-to-dock and dock restore update:** the same court now
reports **23 PASS / 5 SKIP / 6 BLOCKED / 0 FAIL across 34 scenarios**
(`working-day-court-1798575045`/`-1798575219`; earlier passing
`-1798574683`) with new `minimize_dock_restore` PASS and honest
`dock_glass_sync` SKIP. Real pinned `omarchy-hyprland-window-minimize` and
`omarchy-dock visibility off` run through the private `hyprctl` shim under a
private `shell.json` fixture: closed `hl.dsp.window.tag` -> authority
`omarchy-tag-window` (D196 bounds/count/bytes, idempotent add/remove, explicit
overflow, no geometry/focus change, truthful `window_tags`/clients/activewindow
tags), explicit-address `special:minimized` `follow=false` move hiding and
exact `12,38,296x190` geometry + interior-pixel restore with retained tag,
exact pinned eval focus-template translation to closed `hl.dsp.focus({
workspace = "N" })` without Lua or pointer warp, worker-SIGKILL
preservation, multi-window exact restore, second minimize on workspace 2
replacing tag with `omarchy-minimized-from-2`, lock/malformed bounded
refusal, and newly occupied named special `createworkspacev2` ordering so
real Quickshell tracks `special:minimized`. Default `test-1798575248`
643/0/50; `lua-adapter-court-1798575068`, `usability-court-1798574981`/
`-1798574997`, `omarchy-court-1798575076` 9/0, `lock-court-1798575167` 4/0,
`wm-court-1798575172` 2/0, `capture-court-1798575175` 1/0;
`budget-1798575297` PASS (authority 44,914/45,700; adapter Rust 6,508/6,560;
Lua shim 1,237/1,270; deployment 57,834/58,900; Hyprland adapter unstripped
2,087,720/2,130,000 B, stripped 550,248/562,000 B; deployment stripped
5,698,520/5,820,000 B; documented measured revisions) and
`footprint-1798575358` `budget_verdict=yes`, all oom_kill=0. Non-claims:
general eval/Lua/expressions, pointer warp, external dock glass/restart,
shell-config refresh side effect, window-pop/transparency/group/titlebar,
monitor-relative rules, diagnose schema change (`field_count=76`) and
differential/physical/full-certification claim. See `docs/decisions.md`
D197, `docs/evidence.md` D197 and `docs/contracts.md` §98. This does not
close any remaining atlas row or gate beyond the bounded I02/I03/I09 slice
annotated above.

**D198 bounded window-group update:** pinned
`default/hypr/bindings/tiling.lua:88-106` group binds now install as native
records through the closed shim/protocol/binding vocabulary
(`group_toggle/group_next/group_prev/group_move_out`, `group_active:1..8`,
`move_into_group:left|right|up|down`); at D198 pinned install was **230
records = 84 native + 95 aliases + 51 globals, 22 skipped**
(`callback_expression:8,dispatch:3,focus_monitor:2,keys_unsupported:8,
window_resize:1`), removing all 12 group dispatch and 5 `window_move` skips.
**D227 current truth:** pinned install is **232 records = 86 native + 95
aliases + 51 globals, 20 skipped** (`callback_expression:8,dispatch:2,
focus_monitor:2,keys_unsupported:8`; exact stock `SUPER+mouse:272/273`
`window.drag()`/`window.resize()` with `{mouse=true}` now native and
interactive floating drag/resize implemented; D245 adds bounded tiled
drag/reorder via atomic `SwapWindow` on an eligible tiled release target and
pointer/border tiled split-ratio resize via existing `ResizeWindow`, plus
canonical `Wm::outer_rect_for`; temporary-float drag/live preview/edge handles
remain open; see `docs/decisions.md` D227/D245 and `docs/contracts.md`
§123/§140).
The pure authority WM owns bounded ordered per-workspace groups
(8 groups/workspace, 8 members/group, tiled-only) with one dwindle cell per
group represented by the active member; inactive members are hidden from
compose/configure/input/focus while retaining order/metadata, and toggle/
map-join/next/prev/bounded-active/directional-move-in/move-out/float/move/
close/collapse/special/layout-equality/worker-SIGKILL invariants are tested.
Real-client proof: `tests/wm.rs` real SHM + configured bindings + trusted
input exact full-cell/split solid pixels, focus/config/visibility, recovery
and lock isolation; `usability-court-1798576301`/`-1798576682` and
`working-day-court-1798576313`/`-1798576691` (24/6/6/0 across 36) real foot +
real pinned Lua adapter scenarios prove `12,12,296x216` grouped vs
`12+141,167+141` split geometry, background-gap pixels, typed PTY active-
member focus, worker-SIGKILL preservation and honest `window_grouping_visual`
SKIP. `lua-adapter-court-1798576860` PASS, `omarchy-court-1798576969` 9/0,
`lock-court-1798577062` 4/0, `wm-court-1798577063` 2/0,
`capture-court-1798577064` 1/0, `test-1798576715` 647/0/50,
`budget-1798576775` PASS (authority 45,296/45,700; adapter Rust 6,536/6,560;
Lua shim 1,269/1,270; deployment 58,244/58,900; all binary ceilings unchanged
and passing), `footprint-1798576786` `budget_verdict=yes`, all oom_kill=0.
Non-claims: group titlebar/groupbar visuals/animations/plugins, runtime
`hyprctl`/Lua group dispatch, drag/mouse group visuals, multi-monitor/
workspace-mode grouping, differential/physical/full certification; no
diagnose schema change (`field_count=76`). See `docs/decisions.md` D198,
`docs/evidence.md` D198 and `docs/contracts.md` §99. This does not close any
remaining atlas row or gate beyond the bounded I02/I07/I08 slice annotated
above.

**D199 bounded pop-out window update:** pinned
`bin/omarchy-hyprland-window-pop` now runs end-to-end through the private
`hyprctl` shim and closed adapter/authority surface. Authority `core/wm.rs`
owns bounded floating-only pin state (visible on every workspace above
regular layers, undimmed over active specials, preserved across worker
SIGKILL/lock), checked/clamped absolute floating resize/move/center reusing
D196 floating rect overrides, and floating `alter_zorder top|bottom`;
`session/control.rs` exposes closed lock/no-WM/bounds-checked
`omarchy-pin-window`/`omarchy-float-resize`/`omarchy-float-move`/
`omarchy-float-center`/`omarchy-alter-zorder`; `omarchy-state` adds
forward-compatible `window_pin=KEY,0|1` (4-field `window_meta` unchanged)
and Hypr JSON emits truthful `pinned:true|false`. Adapter `hypr_ipc.rs`
accepts only closed pin/absolute geometry/center/alter_zorder forms (optional
focused window, bounds/malformed/extra rejected); `hyprctl` shim adds bounded
non-JSON `--batch` dispatch (<=16 chunks, one `ok`/bounded error line per
command, structural/mixed/oversized/too-many fail nonzero with empty stdout)
while preserving `-j --batch getoption`; Lua shim unchanged. Real proof:
`working-day-court-1798577966`/`-1798578295` (**25 PASS / 7 SKIP / 6 BLOCKED
/ 0 FAIL across 38**) real pinned script + real foot exact default
`2,28,316x210`, explicit `42,62,196x116`, batch `6/6 ok`, pin/tag/floating/
JSON truth, workspace-2 pinned visibility/pixels, worker-SIGKILL
pid/frame/state recovery, exact unpin geometry/pixel restore, lock refusal
with exact frame/state restore, bounded malformed batch and honest
`window_pop_legacy_fallback` SKIP; `tests/hypr_ipc_adapter.rs` real SHM +
shim test and pure WM/adapter unit tests. `test-1798578080` 651/0/50;
`lua-adapter-court-1798578193` PASS; `omarchy-court-1798578199` 9/0;
`lock-court-1798578292` 4/0; `wm-court-1798578294` 2/0;
`capture-court-1798578295` 1/0; `usability-court-1798578172`/`-1798578182`
PASS; `budget-1798578355` PASS (authority 45,668/46,600; adapter Rust
6,732/6,870; Lua shim 1,269/1,270; deployment 58,812/60,000; Hyprland
adapter 2,126,000/2,170,000 B unstripped and 557,952/570,000 B stripped;
documented measured revisions) and `footprint-1798578353`
`budget_verdict=yes`, all oom_kill=0. Non-claims: stock legacy fallback
dispatch forms, rule `pin=true` effects, visual decoration/animations,
pointer drag/resize, multi-monitor pinned coordinates, arbitrary
eval/dispatch, diagnose schema change (`field_count=76`),
differential/physical/full certification. See `docs/decisions.md` D199,
`docs/evidence.md` D199 and `docs/contracts.md` §100. This does not close any
remaining atlas row or gate beyond the bounded I02/I03/I08/I11 slice
annotated above.

**D200 persistent Lua event/query/dispatch update:** the single external
real-Lua shim now executes pinned allowlisted `hl.on` callbacks
(`window.open/destroy/move_to_workspace/update_rules/active/fullscreen`,
`workspace.special_active/created`, `config.reloaded`; pinned
`unique_events=8 registrations=12`, `deferred=11` monitor/layer/startup
registrations counted with reasons), serves bounded live queries
`get_active_window`/`get_window`/`get_windows({tag|class|title})`/
`get_workspace`/`get_workspace_windows`/`get_workspaces`/
`get_active_workspace`/`get_active_monitor`/`get_monitors`/`get_monitor`
(truthful empty/nil under lock/no-WM/absence; single `HEADLESS-1`), and
accepts closed callback dispatch `send_key_state`/`focus`/`window.tag/
center/move/resize/float/fullscreen` (max 64 actions/callback) mapped to
existing closed authority ctl commands with bounded lock/no-WM/unknown-window
refusal. Events come from the shared bounded `omarchy-state` diff driven by
the D208 generation-stamped bounded `omarchy-watch` long-poll only while
callbacks are registered (no polling/watch without callbacks; baseline first snapshot,
ordered 64-event/poll + 64-pending + 16-arrival queues, lock suppression,
reload swap/old-callback cancellation + `config.reloaded`, worker-SIGKILL
baseline/state preservation); runtime `hl.exec_cmd`/`hl.workspace_rule`/
`hl.animation` are counted ignored and `hl.config` remains
`runtime_config_ignored`. Real proof: `lua-adapter-court-1798579868` PASS 2/2
(pinned qconsole/pop callbacks ok; real GTK3/Qt6/foot exact
`center_outer_60_60_200x120_border2_content_62_62_196x116_timer_recenter=
62_62`; tags `moved2`/`special`/`fullscreen+unfull`; lock refusal/destroy
suppression; worker SIGKILL baseline/state; hostile error bounded/redacted)
and `working-day-court-1798579825`/`-1798580033` (**26 PASS / 8 SKIP / 6
BLOCKED / 0 FAIL across 40**; `lua_event_callbacks` PASS with
`40,50,200x120`, `60,60,200x120`, timer `70,70,180x100`, tags `d200-gtk,
d200-qt,moved2,special,fullscreen,unfull`, worker kill, reload cancel;
`workspace_modes_callbacks` SKIP). `test-1798579976` 657/0/51;
`usability-court-1798579814`/`-1798580056` PASS;
`omarchy-court-1798579879` 9/0; `lock-court-1798579968` 4/0;
`wm-court-1798579971` 2/0; `capture-court-1798579974` 1/0;
`budget-1798580079` PASS (authority 45,668/46,600; adapter Rust 7,747/7,920;
Lua shim 1,768/1,810; deployment 59,827/61,100; Lua adapter 4,365,272/
4,460,000 B unstripped and 925,488/1,048,576 B stripped; deployment stripped
5,847,760/5,980,000 B; documented measured revisions) and
`footprint-1798580099` `budget_verdict=yes`, all oom_kill=0. Non-claims:
monitor/layer/startup/multi-output events, workspace-mode callbacks needing
runtime `workspace_rule`, runtime `hl.config`/`exec_cmd`/animation effects,
arbitrary Lua/commands/eval in authority, diagnose schema change
(`field_count=76`), differential/physical/full certification. See
`docs/decisions.md` D200, `docs/evidence.md` D200 and `docs/contracts.md`
§101. This does not close any remaining atlas row or gate beyond the bounded
I06/I08/I10/I11/I15 slice annotated above.

**D201 per-window opacity and stock transparency update:** pinned
`o.transparent_window` (`0.985 0.96`, `+transparent-window` tag), pinned
`windows.lua`/`window-opaque.lua`/`workspace-modes.lua` opacity forms
(including `1 1`, `1.0 override 1.0 override`, `0.75 0.75`) and real
`bin/omarchy-hyprland-window-transparency-toggle` now execute through the
the closed surface. The shim/protocol parse exact thousandths + optional
`override` (override precedence, malformed counted `opacity` unsupported,
17-field rule records at D201; D209 extends to 20-field rules with
`size_expr`/`move_expr`/`pin` and legacy 6/16/17/19 parsing); pinned base is
**74 rules, 47 unsupported** at D201 (D209 **74 rules, 36 unsupported** after
bounded size/move expressions and pin; detail in D209 update below) and adding
`window-opaque.lua` is **75 rules/47 unsupported** at D201 (75/36 at D209).
Authority `core/wm.rs` owns per-window active/inactive
opacity and independent `opaque` override (1000/1000 while preserving rule
values), applies pre-map policy opacity and bounded post-map tag re-eval
(max 4 pending, token/generation/unlocked/window checks, preserved tag
order/dynamic tags, no feedback loops, fallback counters); session scene
build selects active/inactive from D188 ordinary focus truth (lock/control-
lock inactive, unlock preview), `omarchy-set-window-opaque` and
`window_opacity` state are added; IPC v9, software/GL/worker composition
apply exact XRGB dim+opacity/border and premultiplied ARGB alpha with
damage/recompose equality and opacity/dim reuse checks, surviving worker
SIGKILL and lock/unlock exactly. Adapter `hypr_ipc.rs`/`hyprctl.rs` add
closed address-only `getprop opacity|opacity_inactive` (`1`/`0`/trimmed
decimal) and `set_prop opaque true|false|toggle`; `state.rs` parses bounded
`window_opacity` and emits `window.update_rules`. Real pinned-script proof
in `working-day-court-1798582997`/`-1798583024` (**27 PASS / 10 SKIP / 6
BLOCKED / 0 FAIL across 43**) with getprop 0.985/0.96 -> 1/1 -> 0.985/0.96,
active 985/inactive 960/source-equal opaque pixels, GTK tag re-eval, toggle
cycles, pinned inactive/special dim+opacity/group exact frames, worker kill,
exact opaque lock frame/locked no-op/refusal/unlock restore;
`compat_lua_adapter` real-SHM active/inactive/tag-eval/opaque/recovery/lock
test, `hypr_ipc_adapter` getprop/set_prop real-shim test,
`omarchy_commands` bounded control tests; `test-1798582877` 665/0/51;
`budget-1798582927` PASS (authority 46,129/47,050; adapter Rust 8,181/8,350;
Lua shim 1,797/1,835; deployment 60,775/62,000; documented measured
revisions) and `footprint-1798582963` `budget_verdict=yes`, all oom_kill=0.
Non-claims: window/layer blur, backdrop-filter, frosted glass/
`window-glassy.lua` visual effects are not rendered (`window_blur`/
`window_glassy_toggle` SKIP); monitor-relative/pin/idle/rounding/titlebar
rules, arbitrary Lua/commands/eval in authority, diagnose schema change
(`field_count=76`) and differential/physical/full certification remain
unverified. This does not close any remaining atlas row or gate beyond the
bounded I03/I08/I11/I13 slice annotated above. See `docs/decisions.md` D201,
`docs/evidence.md` D201 and `docs/contracts.md` §102.

**D202 hyprctl layers/instances/plugin/options update:** pinned
`omarchy-hyprland-workspace-layout-toggle:102-103` (`plugin list -j` +
`jq -e 'any(.[]?; .name == "hyprbars")'`), `omarchy-debug-idle:42-50`
(`layers -j` namespace/pid/x/y/w/h recursive jq), and the pinned
`instances -j`/`--instance`/extended-getoption consumers are now served by
the same closed external shim without new crates/protocol/diagnose schema
(`field_count=76`): truthful nested `layers` JSON from authority
`LayerRegistry` (mapped only, `pid:0` honest unknown, deterministic
synthetic address, geometry/onscreen/order, locked onscreen false, unmap
filtered), single truthful `instances` entry (authority pid/wl_socket/session
time + adapter signature), local `plugin list -j` `[]`, bounded
`--instance <name>`/`0` current-instance matching (env or single-live
discovery, mismatch/ambiguous/unavailable fail closed), additive bounded
`omarchy-state` `pid`/`wl_socket`/`session_time`/10-field `layer=` lines and
strict shared parser, and four closed boolean getoptions
(`misc:disable_autoreload`/`debug.suppress_errors` with pinned dotted
aliases, `decoration:blur:enabled`, `decoration:shadow:enabled` -> false).
Validation: `working-day-court-1798583736`/`-1798584015` PASS
**27/12/6/0 across 45** with real 5-layer JSON + pinned jq shape,
instances/env-less/`--instance 0`/wrong-reject, plugin `[]` + pinned jq
false, four options false, matching `--instance` getoption and honest
reload-guard/restart-theme SKIPs; `hypr_ipc_adapter` 10/0 with real layer
client/lock/unmap and real authority pid/socket/time; `test-1798584044`
667/0/51; `budget-1798583859` PASS and `footprint-1798583874`
`budget_verdict=yes` (documented measured adapter-Rust 8,476/8,650 and
Hyprland adapter binary 2,279,192/2,330,000 B unstripped,
588,416/600,000 B stripped revisions), all `oom_kill=0`. Non-claims: no
Hyprland plugin ABI/loading, no client layer pids (`pid:0`), no
multi-instance impersonation, no destructive reload/restart/theme side
effects, no physical/differential/full certification. This does not close
any remaining atlas row or gate beyond the bounded
I02/I03/I04/I05 slice annotated above. See `docs/decisions.md` D202,
`docs/evidence.md` D202 and `docs/contracts.md` §103.

**D203 bounded reload/configerrors update:** pinned
`omarchy-restart-hyprctl:20-28,45` (`hyprctl "${instance[@]}" reload`,
`--instance 0` outside a session), its shell bar/dock `sync_glass`
startup callers (`omarchy-bar:286-299`, `omarchy-dock:131-148,164,171`,
`Bar.qml:857-867`, `Dock.qml:32,404`), and pinned agent expectations for
plain `hyprctl reload` then `hyprctl configerrors` are served through the
external Hyprland adapter/`hyprctl` shim with no new crate/daemon/protocol
version (v4) or diagnose schema change (`field_count=76`). Authority
transaction: single-flight (`busy` duplicate), 4000 ms adapter deadline
(5000 ms ctl waiter), asynchronous without blocking input/presentation/
lock, locked reject preserving lock state/isolation, connected+installed
adapter required, worker-recovery `worker_recovering` and disconnect/
replacement `adapter_disconnected`/`reload_cancelled` cancellation,
stale/malformed/late outcome rejection/counting. External real-Lua adapter:
strict `reload <token>` runs existing bounded `prepare_install` +
`install_and_swap`, returns exactly one closed `reload_ok <token>` or
`reload_error <token> <reason>` (closed reasons incl `config_too_large`,
`lua_timeout`, `lua_error`, `config_unavailable`, `shim_overflow`,
`shim_error`, `adapter_error`, `inconsistent_ack`, `install_timeout`,
`reload_failed`, `busy`), swaps atomically on acceptance (generation/
counts update, old timers/callbacks cancelled, `config.reloaded` once) and
keeps last-known-good runtime/bindings on rejection/timeout/malformed/
hostile config. Plain `configerrors`: empty stdout exit 0 clean or one
bounded `config error: <code>` line, no `-j`/extra args, no config contents/
secrets; `--instance` mismatch bounded nonzero. Validation:
`lua-adapter-court-1798585357` PASS 3/0 (real Lua 5.5.1 + real pinned
config + real private-PATH shim + real foot rule/tag/input, malformed
`lua_error`, hostile `lua_timeout` with 2 ms authority input, timer/callback
cancellation, worker SIGKILL preservation, locked reject/input isolation,
post-unlock gen 4); `working-day-court-1798585952`/`-1798585991` PASS
**28 PASS / 12 SKIP / 6 BLOCKED / 0 FAIL across 46** (`hyprctl_reload` PASS
through real pinned shim, startup `sync-glass` real reloads, valid/
malformed/restore, `configerrors` clean/`lua_error`, `--instance 0`/match/
wrong bounded reject, `reload_guard_script_side_effects` honest SKIP,
`typing_setup.py` blocked/not run); `omarchy-court-1798586019` 9/0;
`test-1798586121` 669/0/52; `budget-1798586206` PASS and
`footprint-1798586242` `budget_verdict=yes` (authority 46,480/47,050;
adapter Rust 8,710/8,890 after measured revision; deployment 61,655/62,000;
Lua adapter 4,515,168/4,610,000 B unstripped after measured revision), all
`oom_kill=0`, `memory.max=17179869184`. Non-claims: no `hyprctl eval`/
`keyword`/arbitrary Lua or commands in authority; reload-guard eval
pause/resume side effects and Python typing helper not run; no physical
GPU/DRM/seat/login, multi-instance/multi-output or differential/full
certification. This does not close any remaining atlas row or gate beyond
the bounded I04/I05/I06/I07 notes annotated above. See
`docs/decisions.md` D203, `docs/evidence.md` D203 and `docs/contracts.md`
§104.

**D206 explicit reload commit/activation boundary update:** private adapter
protocol is now **v5** (`hello 5`; v4 rejected) and reload has explicit
staged/committed/activated boundaries. Reload candidates send
`install I N reload R`, authority validates/stages without activating
(`ok stage`), adapter requests `activate I`, authority atomically commits
bindings/config/WM state (`ok install gen=G`), adapter swaps/cancels old
runtime and fires `config.reloaded` once, then sends `active I R`; ctl success
is `ok reload activated gen=G`. All pre-commit failures (invalid/hostile
candidate, lock, worker recovery, staged disconnect/timeout, adapter error)
retain last-known-good bindings/config/runtime; post-commit activation
ack loss/timeout/disconnect/adapter error is explicit
`committed_activation_failed` (`config_error=committed_activation_failed`,
`adapter_reload_partial=1`, bounded cause, status phase/counters), never a
plain rejection. Worker SIGKILL in committed phase does not cancel a commit;
late `active` completes it. Real Lua lab-hook faults (`prepare_error`,
`staged_error`, `staged_exit`, `committed_exit`), controlled fake-adapter
matrix, `lua-adapter-court-1798594033` 4/0, `working-day-court` passes
28/12/6/0, `omarchy-court-1798594242` 9/0, `lock-court` 4/0, `wm-court`
2/0, `capture-court` 1/0, full `test-1798593965` 673/0/53,
`budget-1798594389` PASS and `footprint-1798594457` `budget_verdict=yes`
prove it; see `docs/contracts.md` §107, `docs/decisions.md` D206 and
`docs/evidence.md` D206.

**D205 truthful external hyprctl state update:** prior notes recording
`pid:0` and static/synthetic zero-gap/US getoption/devices values are
superseded for the bounded external adapter. `monitors -j` now emits live
authority `locked`/`lockPhase` per request (bounded `err monitors unavailable`
when authority is lost, never cached lock state); `clients`/`activewindow`/
`layers` emit verified accept-time `SO_PEERCRED` connection pids (`pid:0` only
for mock/unverifiable peers), with real GTK3/Qt6/foot/Quickshell pid equality
proven; `getoption` reads live authority state (effective `general:gaps_out`
int+css, layout, keymap layout/variant, truthful booleans/rounding; unknown
values refused); `devices -j` reports installed keymap layout/variant/
active_keymap with bounded labels and honest empty for unknown keymaps;
`fullscreen`/`fullscreenClient` map exact 0=None/1=Maximized/2=Fullscreen
through JSON/state/Lua. Real shell Style batch refresh applies live authority
gaps (pinned config `gaps_out=10` -> notification panel 399 px/x=-79; default
0 -> 394/-74). Evidence in the 16 GiB lab (`doctor-1798591200` PASS, all
`oom_kill=0`): `hypr_ipc_adapter` 12/12 (`de(nodeadkeys)`/`fr` real compiled
keymaps, gaps=10 getoption, pids/fullscreen, cached-after-quit bounded
errors), `usability-court-1798591244`/`-1798591262`/`-1798591271` PASS,
`working-day-court-1798591712`/`-1798592325` PASS 28/12/6/0 across 46,
`lua-adapter-court-1798592196` 3/0, `omarchy-court-1798592113` 9/0
(real shell layer pid, monitor lock/unlock, gaps geometry), `lock-court-
1798592213` 4/0, `wm-court-1798592217` 2/0, `capture-court-1798592221` 1/0,
`test-1798592628` 672/0/52, `budget-1798592486` PASS and
`footprint-1798592522` `budget_verdict=yes` (deliberate measured ~2%
ceiling revisions for adapter Rust 9,003/9,190, deployment 62,150/63,400
SLOC, adapter/Hyprland/deployment bytes), diagnose schema unchanged
(`field_count=76`). Lock court passed 4/0 with no lock failure reproduced;
an unrelated cumulative-accepted race in `omarchy_court` was corrected to
non-regression with unchanged active connection ids. This advances the
bounded I02/I03/I04/I17/Q13 slice above; physical device enumeration/layout
switching, IME/Fcitx, cached clients/layers/workspaces as lock evidence, full
shell/menu item functionality and drop-in certification remain open/not
claimed. See `docs/decisions.md` D205, `docs/evidence.md` D205 and
`docs/contracts.md` §106.

**D209 bounded window-rule size/move expressions and pin update:** the
external Lua shim now emits 20-field rule records (legacy 6/16/17/19 accepted)
with escaped `size_expr`/`move_expr`/`pin`; a literal integer pair remains the
`WxH`/`XxY` fields, otherwise each component is an integer or a 1..=64-byte
string over `[0-9A-Za-z_ . + - * / ( ) ,]` (no control/tab) and malformed
shapes/chars/lengths stay counted `size_expression`/`move_expression`/
`_invalid` (non-boolean pin counts `pin`). Pure `rule_expr.rs` evaluates only
the closed arithmetic grammar over `monitor_w/h`/`window_w/h` (`+ - * /`,
unary, parentheses, `min`/`max`, ≤9+9-digit decimals, ≤64 bytes/≤64 tokens/
≤16 depth; unknown names/division by zero/non-finite fail closed) with
deterministic round-half-away-from-zero (documented approximation pending a
live differential reference) and 1..=4096 / ±16384 validation. Policy resolves
size before move (`window_w/h` from resolved size, 0/0 absent), keeps
last-matching-rule-wins including boolean `pin`, and ignores only an invalid
winning property while adding one unsupported count. Policy requests carry
explicit logical monitor dimensions on 8/9 fields (strict 1..=16384; legacy
6/7 fail closed with bounded `missing_monitor` rejection), results emit 15
fields with `pinned` (legacy 12/14 default false), and authority
`WindowPolicy.pinned` applies only when floating. Real pinned proof:
`working-day-court-1798600137`/`-1798600167` PASS **29/12/6/0 across 47**
(`window_rule_expressions`: unmodified pinned config + real Lua 5.5.1 +
external Hyprland adapter + real GTK3/foot; focused foot then
`WebcamOverlay-small`/`WebcamOverlay` gives outer `242,157,38x43` (border 2
inner `244,159,34x39`), `pinned:true`/`floating:true` via `hyprctl clients
-j`, `no_initial_focus`, workspace-2 visibility/exact pixels, worker-SIGKILL
preservation); pinned base `rule_unsupported` drops **47 -> 36** with full
reason list in `docs/contracts.md` §110 and remaining fields honestly SKIPped.
Validation: `test-1798600265` 684/0/55, `lua-adapter-court-1798600022` 6/0,
`omarchy-court-1798600043` 9/0, `budget-1798599934` PASS,
`footprint-1798600197` `budget_verdict=yes`, all oom_kill=0,
`field_count=76`; deliberate measured adapter Rust ceiling 9,900 -> 10,400
(10,206 measured) after consolidation. No live differential reference,
multi-output/scaling, workspace modes, arbitrary Lua/eval in authority or
physical/drop-in claim. See `docs/contracts.md` §110,
`docs/decisions.md` D209 and `docs/evidence.md` D209.

**D210 floating workspace layout mode and eval-socket update:** the
persistent external Lua runtime now runs the unmodified pinned
`o.workspace_mode` through validated private `<runtime_dir>/lua-eval.sock`
(absolute real euid-owned owner-only runtime dir, stale same-uid socket
unlink with symlink/dir/non-socket checks, `0600`, same-uid `SO_PEERCRED`,
one bounded connection, ≤128 printable ASCII request line, control-free
bounded replies, clean-exit/`Drop` removal). Strict grammar is
`workspace_mode <1..10> <dwindle|floating|scrolling>`; locked/no-WM/missing
snapshot `err locked`, scrolling `err unsupported_layout` before any invoke,
busy `err busy`, malformed `err malformed`, missing runtime
`err runtime_unavailable`, error `err rejected`, absent function
`err unavailable`, 1000 ms timeout `err timeout` with runtime kill, runtime
death `err runtime_ended`, reload `err reload`. The shim captures
`o.workspace_mode`, executes strict `invoke <seq> workspace_mode <ws> <mode>`
under `in_callback=true`/action count 0/`pcall` with redacted `invoked <seq>
ok|error|unavailable`, allows runtime allowlisted `hl.on` (emitting
`on <event> <id>` and feeding the D208 watch), accepts only the closed pinned
`{workspace="1..10",layout="dwindle"}` runtime `hl.workspace_rule` no-op
(`workspace_rule_dwindle`), and accepts `relative=false` absolute resize/move
plus relative `move` (`action window move_rel`, ±1024, `(0,0)` skipped).
Closed authority `omarchy-float-move-rel` validates WM/unlocked/id/floating/
non-fullscreen/±1024, keeps `(0,0)` a no-op, reconstructs outer floating
coordinates via `Wm::floating_outer_rect_for` (`rect_for` + per-window
border), checks ±16384 and reuses clamped `SetFloatPosition`. The `hyprctl`
shim accepts only the exact pinned saved-layout template (focus template
unchanged and checked first), validates the runtime dir/socket collisions,
forwards with 1500 ms/128-byte bounds, returns exit 0/empty stdout on `ok` and
bounded `eval rejected: ...` otherwise, with no Lua/shell spawn or
`.socket.sock` protocol change. Real pinned proof:
`working-day-court-1798602249`/`-1798602725` PASS **30/12/6/0 across 48**
(`workspace_modes_runtime`: real toggle floating writes exact `1.lua`,
reload gen 6->7 `reload_ok`, existing foot outer `58,38,204x163`/inner
`60,40,200x159` with `omarchy-mode-floated` + `omarchy-floating-workspace`
and `clients -j` truth, second real foot arranged by runtime `window.open`,
lock/scrolling/malformed bounded refusals without file/state mutation, worker
SIGKILL preservation and exact dwindle split `12,12,141x216` +
`167,12,141x216`; honest `workspace_modes_scrolling` SKIP). Fresh bounded
lab: `test-1798602798` 690/0/55, `lua-adapter-court-1798602859` 6/0,
`omarchy-court-1798602878` 9/0, `budget-1798602668` PASS,
`footprint-1798602720` `budget_verdict=yes`, all oom_kill=0,
`field_count=76`; deliberate measured revisions adapter Rust 10,400 -> 11,050,
Lua shim 1,835 -> 1,935, deployment 64,700 -> 66,000 and Lua adapter binaries
5,800,000/1,048,576 -> 6,080,000/1,100,000 B. Scrolling/other non-dwindle
layouts, dynamic runtime window rules/open rules/first-frame cascade, runtime
`hl.config`/shadow/opacity effects, titlebars, default-setter side effects and
multi-output remain deferred/OPEN; no differential, physical or drop-in
claim. See `docs/contracts.md` §111, `docs/decisions.md` D210 and
`docs/evidence.md` D210.

**D212 stock interaction defaults update:** the external Hyprland IPC adapter
projects live authority lock state into Hyprland-compatible `solitaryBlockedBy`
(`["LOCK"]` for engaging/locked/lost, `[]` unlocked; private `locked`/
`lockPhase` kept) so the unmodified pinned
`omarchy-hyprland-session-locked` exits 1/0/1/0 across unlocked/active
lock/unlock/lost-locker (real `pikes lock-client` SIGKILL) and 0 after worker
SIGKILL recovery in `lost`. Pointer button presses on ordinary tiled/floating
windows and stock `input:follow_mouse=1` hover move authoritative WM focus
through the existing atomic `WmCommand::FocusWindow` transition, guarded by
WM enabled/unlocked/no held buttons or drag/no focus grab/no keyboard layer
focus/no grabbing popup/visible WM root; layer click-focus/restore, popup/grab
semantics and target-bound input are unchanged. `wl_keyboard.repeat_info` and
the repeating-binding scheduler share stock `repeat_rate=40`/`repeat_delay=250`;
unbound application keys are delivered once and repeat client-side, repeating
bindings are consumed with no leak and stop on release/lock/unlock/generation.
Locked Num Lock defaults on from the installed keymap's own `Num_Lock`
`modifier_map` (standard Mod2=16, 0 absent; no layout database) at startup, on
accepted keymap install and for new keyboards; explicit broker/input-source
modifier state can toggle it off/on and `modifiers_active` excludes locked
state. Real pinned proof: `working-day-court-1798613780`/`-1798614019` PASS
**32/12/6/0 across 50** (`lock_reporting` exits 1/0/1/0, `pointer_focus` real
typed `abcdf`, `numeric_keypad default_numlock=on` exact bytes);
`usability-court-1798613767` PASS (`key_repeat` first repeat 251 ms, 6
repeated bytes); `layer-court-1798613812` 2/0; `lock-court-1798613815` 4/0;
`lua-adapter-court-1798613819` 6/0; `omarchy-court-1798613839` 9/0;
`test-1798614358` 690/0/55; `budget-1798613928` PASS and
`footprint-1798614016` `budget_verdict=yes` with all ceilings unchanged, oom_kill=0,
`field_count=76`, deps 64/70/125. This updates Atlas interaction rows
(I01/I05 live lock reporting; I17 input/focus/keyboard defaults) without
promoting any gate; non-stock `follow_mouse`/`mouse_refocus`, runtime
`numlock_by_default` configuration, mouse drag/border, cursor policy, keymap
layout metadata/`switchxkblayout`, scrolling layouts, multi-output and
differential/physical/drop-in claims remain OPEN. See `docs/contracts.md`
§112, `docs/decisions.md` D212 and `docs/evidence.md` D212.

**D213 truthful Lua acknowledgements, eval deadline and rule dimension update:** the external Lua adapter now tracks closed per-invocation `ActionCounts` (`accepted`/`rejected`/`uncertain`) on its single pending call and emits only a closed truthful eval token (`ok`, `err rejected`, `err partial`, `err lua_error`, `err uncertain`, `err partial_uncertain`, `err timeout_uncertain`, `err cancelled`, plus existing `err busy`/`err locked`/`err unsupported_layout`/`err runtime_unavailable`/`err runtime_ended`/`err unavailable`/`err malformed`/`err timeout`), so a successful `pcall` can no longer report false success. The `hyprctl` eval shim succeeds only on exact `ok`, so the unmodified pinned workspace layout toggle writes no saved mode file after rejected/partial/uncertain/timeout/cancelled eval; no atomic rollback of applied authority operations or external Lua filesystem effects is claimed and partial application can persist. One eval client now carries a 300 ms accept-to-complete receive deadline checked in the poll loop (`next_poll_timeout`, no busy-spin): expiry logs `eval_request_rejected reason=receive_timeout`, best-effort `err timeout` and clean close/clear; EOF/disconnect logs `reason=disconnect` and clears cleanly; malformed/oversize/trailing remain `err malformed`; idle adapter adds no wakeup. `rule_expr::ExprVars` stores typed optional window dimensions; reading `window_w`/`window_h` while unknown returns `WINDOW_SIZE_UNKNOWN` instead of zero. Policy results add an optional 16th `deferred` flag and requests accept 10/11-field strict window dimensions (`- -` unknown or real inner logical `w h`; legacy 8/9 accepted as unknown, legacy results 12/14/15 accepted). Authority post-map/tag/deferred eval carries real inner logical dimensions from `Wm::rect_for`; a pre-map deferred reply schedules at most one bounded post-map re-evaluation whose resolved floating size/move/center applies only if the window still exists, is unlocked, same generation/connection/workspace, otherwise increments explicit `adapter_policy_unsupported` (no wrong zero-derived coordinate, no loop). Real pinned lab proof: `working-day-court-1798615765`/`-1798615805` PASS **34/12/6/0 across 52** (`window_rule_deferred` pre-map `deferred=1 window=-`, post-map `deferred=0 window=213x160`, final geometry `67,10,213x160`, configured `213x160`, zero-window coordinate absent, worker SIGKILL preserved; `workspace_mode_ack_truthful` invalid action `err rejected` bounded with stock toggle saving no mode file; D209 `window_rule_expressions` and D210 `workspace_modes_runtime` retained); `lua-adapter-court-1798615470` 6/0; `usability-court-1798615485` PASS; `omarchy-court-1798615615` 9/0; `lock-court-1798615702` 4/0; `test-1798615918` 694/0/55; `budget-1798615837` PASS and `footprint-1798615906` `budget_verdict=yes` with deliberate measured authority 47,621/48,500 and adapter Rust 11,154/11,400 SLOC revisions and no other ceiling change, oom_kill=0, `field_count=76`, deps 64/70/125. This updates Atlas rows I06/I08/I11 without promoting any gate; no atomic rollback, live differential Hyprland geometry/rounding reference, dynamic runtime window rules/open rules, scrolling/non-dwindle layouts, multi-output or physical/drop-in claims are made. See `docs/contracts.md` §113, `docs/decisions.md` D213 and `docs/evidence.md` D213.

**D214 runtime named window rules and stock floating open-rule update:** the external Lua adapter rule engine now supports closed `workspace` match (`1..=10` exact slots or `r<a-b>` with `1..=10` endpoints; special/named/large ranges rejected and counted), `modal` boolean match (`false` matches ordinary toplevels, `true` matches nothing), `negative:` class/title/initial_title patterns with bounded non-capturing groups and a rule-specific 2,048-node compile limit, named rule identity (`1..=64` ASCII safe token) with same-name replacement and `enabled=false` disable/removal, backward-compatible 26-field rule lines (legacy 6/16/17/19/20 accepted), and string `size`/`move` expression pairs (<=128 total/<=64 each, two-expression parser, deterministic rounding). Runtime `hl.window_rule` in callback/loaded accepts only named add/replace/disable operations via the same closed rule encoding and updates the adapter in-memory rule set by name (`MAX_WINDOW_RULES=512`, malformed/overflow logged/rejected); anonymous runtime `o.window` calls remain counted/ignored and never add rules, with no authority message or rollback claim. Real pinned `workspace-modes.lua` proof: `working-day-court-1798632147`/`-1798632175` PASS **34/12/6/0 across 52** (`workspace_modes_runtime`: saved `1.lua` load report 78 rules/38 unsupported, first newly opened foot first-frame outer `58,38,205x163`/inner+configured `60,40,201x159` with `omarchy-mode-opened*`+floated+workspace tags, cascade-1 outer `94,74,205x163`/inner `96,76,201x159`, runtime rule replaced/disabled, reload cascade reset documented, post-dwindle window tiled, worker/lock/malformed intact; D209 74 rules/36 unsupported unchanged); `lua-adapter-court-1798632129` 6/0; `usability-court-1798632203` PASS; `omarchy-court-1798632215` 9/0; `lock-court-1798632309` 4/0; `test-1798632073` 700/0/55; `budget-1798632314` PASS; `footprint-1798632322` `budget_verdict=yes`; deliberate measured adapter Rust 11,497/11,800 and Lua shim 2,022/2,100 ceiling revisions with all other ceilings unchanged, oom_kill=0, `field_count=76`, deps 64/70/125. This updates rows I06/I08/I11 without promoting any gate; remaining rule properties/match keys, special workspaces/large ranges, runtime config/shadow/opacity/titlebars, scrolling/non-dwindle layouts, live differential Hyprland rounding reference, multi-output and physical/drop-in claims remain OPEN/not made. See `docs/contracts.md` §114, `docs/decisions.md` D214 and `docs/evidence.md` D214.

**D215 stock startup hooks, bounded monitor/layer events, applied `hl.env` and runtime `exec_cmd` update:** the external Lua shim and protocol allow and register `hyprland.start`, `layer.opened`, `layer.closed`, `monitor.added`, `monitor.removed`, `monitor.layout_changed`, `monitor.focused` and `workspace.move_to_monitor` (pinned config now `unique_events=16`/`registrations=23`/`events_deferred=0`). Arguments are bounded and truthful: `hyprland.start`/`monitor.layout_changed` receive no arguments, layer events receive `{namespace,key}` from bounded hex payloads (no fabricated address), added/focused monitor events receive the live snapshot monitor object, removed receives `{name,description}`, and `workspace.move_to_monitor` receives the existing workspace+monitor; absent single-output focus/move transitions are never synthesized and authority-end removal is not faked. Pure `state::diff_state_events` emits `layer.opened`/`layer.closed` on mapped/unmapped/namespace changes, `monitor.layout_changed` on output geometry/scale/usable-area/mapped-layer-signature changes, `monitor.removed`+`monitor.added` on output-name changes, and closes mapped layers on session change, keeping the 64-entry ordered queue/drop accounting/lock suppression. On the first successful adapter install only, after the first generation-stamped snapshot, the adapter enqueues initial `monitor.added` then `hyprland.start` exactly once; accepted/rejected reloads fire only `config.reloaded` and never replay startup; a reconnecting adapter is a fresh config load, documented. Bounded `hl.env(name,value)` entries (names `[A-Za-z_][A-Za-z0-9_]*` <=64, printable values <=512 without controls/DEL, <=64 entries/4,096 total bytes, duplicate replace; invalid/limit counted without failing install) are reported at load/runtime via hex `env` records, stored with the installed runtime/config, swapped atomically on commit, retained last-known-good on rejected install/reload, cleared at process exit, logged by name only (values never logged), and applied through explicit `Command::envs(...)` to every adapter-spawned dispatch-alias and runtime `exec_cmd` child without mutating adapter/authority/worker environments. Load-time `hl.exec_cmd` stays recorded-only; in callbacks/invokes closed printable 1..=1,024-byte commands emit bounded `action exec_cmd <hex>` (and `hl.dispatch(hl.dsp.exec_cmd(...))` maps to the same action), non-empty options (qconsole workspace placement) and invalid/control/oversize commands are rejected/counted, and the adapter spawns `/bin/sh -c` with state/lock refusal, `MAX_CHILDREN=16`, process group 0, null stdio, installed env, bounded outcome logs without command contents and accepted/rejected action accounting; all children are reaped and process groups killed on graceful exit/`Drop`. Real pinned-config autostart is isolated in court fixtures by a private Omarchy root mirror with recording stubs only for the pinned command names (exit 0, stock files untouched; `sleep` intercepts only exact `sleep 2` and other sleeps use the real binary); composite working-day/omarchy/usability scenarios assert the stubs ran once with no duplicate shell or changed layer/geometry/pixel oracle. Real pinned proof: `lua-adapter-court-1798633763` 7/0 (`d215-startup`: 19 applied envs/0 rejected, 9 autostart commands in verified byte-length order, 14 stub invocations as expected multiset, `reload_replay=no`, values absent from log; updated D200 summary 16/23/0 events and qconsole `exec_cmd_options` rejection); `working-day-court-1798633781`/`-1798633811` PASS **34/12/6/0 across 52**; `usability-court-1798633840` PASS; `omarchy-court-1798633851` 9/0; `lock-court-1798633940` 4/0; `test-1798633697` **706/0/56**; `budget-1798633944` PASS; `footprint-1798633949` `budget_verdict=yes`; all oom_kill=0, `field_count=76`, deps 64/70/125; deliberate measured adapter Rust 11,827/12,200, Lua shim 2,129/2,200 (single file), deployment 65,914/67,500 SLOC/line and Lua-adapter/deployment binary ceiling revisions with all other ceilings unchanged. Remaining open: multi-output `monitor.focused`/`monitor.removed`/`workspace.move_to_monitor` emission, authority-end monitor removal, `exec_cmd` placement options, runtime `workspace_rule`/config/animation effects, arbitrary Lua/commands in authority, physical/drop-in and differential certification. See `docs/contracts.md` §115, `docs/decisions.md` D215 and `docs/evidence.md` D215.

**D217 Performance Atlas baseline update (H07 evidence surface):** `./lab/run
perf-baseline` (`perf-baseline-1798635120`/`-1798635125`, both PASS) establishes
the first executable Pikes-only whole-deployment baseline over the real pinned
Omarchy config + external Lua/Hyprland adapters + real GTK3/foot clients.
Verified same-session process-tree totals are 32,985/46,888/26,572 and
32,684/46,972/25,956 KiB PSS/RSS/USS (authority alone 3969/6304/2724 KiB in
run 2, so authority RSS is never equated with deployment/session cost); 1000 ms
idle authority+worker+adapter is 661,467 ns/20 ctx and 793,056 ns/20 ctx
(authority 0/0, worker 0/0, Hypr adapter 0/0, Lua 20 ctx/s); correctness
oracles cover pinned config 230/84/95/51 as measured at D217 (D227 current truth 232/86/95/51 skipped 20) + 14 startup stubs once, disjoint
geometry, exact frame rect, real GTK input, broker/ctl/agent input, reload
gen 1->4 and `ppm_p6` captures; timing distributions and the measured 4,800 B
changed / 60,900 B damage / 307,264 B full-frame-write pixel baseline are in
`docs/performance-atlas.md` §7. H07 remains partial/open: paired Hyprland
reference is BLOCKED (no authorized pinned reference image), whole installed
stack/identical-services comparison, multi-output/GPU/physical and long-running
stability remain unmeasured. See `docs/contracts.md` §116, `docs/decisions.md`
D217 and `docs/evidence.md` D217.

**D219 acceptance-truth, Hyprland IPC ordering and corrected three-boundary
baseline update:** the working-day court now validates the versioned monotonic
manifest `lab/compat-requirements/working-day-manifest.tsv` (52 scenarios:
34 required PASS, 12 SKIP, 6 BLOCKED; exact scenario set, no duplicates/
unknown/missing, minimum rank `FAIL < BLOCKED < SKIP < PASS`, mandatory
required PASS, honest non-PASS reasons, fail=0, summary consistency, bounded
duration) and no longer requires incompleteness through count assertions;
two fresh runs `working-day-court-1798651983`/`-1798652012` are 34/12/6/0.
The intermittent real-shell 8/9 failures (baseline/dock) were root-caused to
Quickshell parsing a stale `j/clients` response after `closewindow` and
resurrecting a transient wl-clipboard toplevel, making the stock dock's
`occupied` predicate tuck it off-screen; fixed in the external Hyprland
adapter only (bounded deferred request writes, watch-before-request ordering,
250 ms response-drain event-flush gate) with deterministic adapter regression
tests; five consecutive full `omarchy-court` runs (`1798652048`,
`1798652136`, `1798652229`, `1798652320`, `1798652420`) are 9/0 PASS with
strict pixel/focus oracles retained. The baseline court now dynamically
discovers/classifies all descendants including the persistent Lua interpreter
and reports corrected nested boundaries (Authority 4,165/6,348/3,064 and
4,188/6,336/3,120 KiB PSS/RSS/USS; Complete compositor 10,588/18,380/8,140 and
10,774/18,636/8,372 KiB; Complete desktop workload clients only 34,253/49,672/
27,556 and 34,434/49,856/27,780 KiB; Lua interpreter 1,519/2,828/1,352 and
1,521/2,820/1,352 KiB; idle compositor 238,874/20 and 222,807/21 ns/ctx;
cgroup sampled peaks 41,926,656/42,520,576 B, oom_kill 0) with no equality or
Quickshell/Omarchy service claim (`perf-baseline-1798651966`/`-1798651975` PASS,
`docs/performance-atlas.md` §8). Fresh lab: `test-1798651900` 826/0/57,
`usability-court-1798652617` PASS, `lock-court-1798652626` 4/0,
`lua-adapter-court-1798652627` 7/0, `budget-1798651878` PASS (no ceiling
revision; Hyprland adapter 2,649,024/2,650,000 B unstripped, 652,280/660,000 B
stripped), `footprint-1798652608` `budget_verdict=yes`, deps 64/70/125,
`field_count=76`. H07 remains partial/open: paired Hyprland reference BLOCKED,
whole installed stack/Quickshell/Omarchy services, physical/multi-output and
long-running stability remain unmeasured. See `docs/contracts.md` §117,
`docs/decisions.md` D219 and `docs/evidence.md` D219.

**D221 bounded fair Hyprland IPC reactor, seven-way manifest and accounting
refinement update:** the external Hyprland IPC adapter (`src/bin/pikes-compat-hypr.rs`
only) replaces the D219 global 250 ms response-drain barrier with fully
nonblocking `poll(2)` POLLIN/POLLOUT request/event state machines, bounded
fairness budgets/queues and explicit deadlines (500 ms receive/admission,
40 ms unknown-request settle, no artificial 2 s wait, 1000 ms response write,
250 ms post-write drain, 4 KiB accepted-socket `SO_SNDBUF`), explicit overload
rejection/eviction at the 16-request ceiling, stalled-client disconnect and a
bounded 8-subscriber event ceiling with 64 KiB queues, fair POLLOUT flushing
and drop/rejection accounting with recovery. The Quickshell consistency hold is
now narrow per-`SO_PEERCRED`-pid with a fixed 250 ms deadline never extended by
overlapping requests, never holding other processes, cleared only when queued
events are flushed; closure is not claimed as consumption proof. Measured
unrelated event latency under two overlapping 420 ms slow readers is baseline
median 117 us/worst 161 us vs stress median 243 us/worst 395 us with all 5
events delivered during the storm, versus pre-fix D219 baseline 99/121 us vs
stress 340,002/340,025 us (0/5; `test-1798658295` vs `shell-1798657220`).
`tests/hypr_ipc_adapter.rs` 27/0 covers stalled/fragmented/half-closed/
large-response/overload/event-saturation cases and retains D219 race
regressions; three consecutive `omarchy-court` runs
`omarchy-court-1798657978`/`-1798658061`/`-1798658147` are **9/0 PASS** with
strict real-shell oracles unchanged. `working-day-manifest.tsv` v2 adds the
seven-way classification and orthogonal implementation/environment fields
(`verified_parity=0 implemented=34 partial=3 missing=5 environment_blocked=8
unverified=2 not_applicable=0` across 52; `theme_live_apply` = Missing +
Environment blocked) and enforces monotonic promotion/regression gates; the old
requiring-a-non-PASS-row assertion is removed (long-term target: entirely green
manifest); `working-day-court-1798657901`/`-1798657933` PASS 34/12/6/0 across
52. Perf accounting now labels the third boundary **Compositor + application
workload** (Quickshell/Omarchy services not launched), reports a conservative
aggregate of independently observed per-role maxima plus a separate single-pass
sample, and keeps cgroup reconciliation side by side with no equality claim
(`perf-baseline-1798657962`/`-1798657972` PASS; workload boundary PSS/RSS/USS
34,516/49,908/27,892 and 34,424/49,704/27,876 KiB). Unstripped binary sizes
are demoted to non-gating diagnostics; stripped sizes/SLOC/deps/RSS/idle/
allocations/pixel movement/latency remain strict (adapter Rust 12,593/12,850,
deployment 66,680/68,000, Hyprland stripped 683,368/697,000 B, unstripped
diagnostic ref 3,035,000 B; authority 47,621/48,500 unchanged). Fresh lab:
`test-1798658295` 888 passed/0 failed/57 ignored executions (780 unique
contracts = 723 passed + 57 ignored; shared perf tests run in 56 targets),
`usability-court-1798658259` PASS, `lock-court-1798658271` 4/0,
`lua-adapter-court-1798658276` 7/0, `budget-1798658241` PASS,
`footprint-1798658256` `budget_verdict=yes`, deps 64/70/125, `field_count=76`,
all oom_kill=0. No authority/renderer/worker/Lua-adapter/dependency/image/
diagnose-schema change; H07 remains partial/open (paired Hyprland reference
BLOCKED, installed full stack/physical/long-running measurements absent). See
`docs/contracts.md` §118, `docs/decisions.md` D221, `docs/evidence.md` D221
and `docs/performance-atlas.md` §9.

**D223 Hyprland-faithful request framing and bounded burst admission (D222 §A)
update:** the external Hyprland adapter (`src/bin/pikes-compat-hypr.rs` only)
now frames requests exactly as pinned Hyprland 0.57.2 `CUnixPeer::readRequest()`:
drain readable bytes to `EAGAIN`/EOF and treat the accumulated bytes as the
request. Deleted the speculative `request_complete`,
`request_potentially_incomplete`, known-request/option/dispatch tables,
completeness helpers and 40 ms settle timer (~204 lines). Bounded nonblocking
reads (`<=1 KiB`/connection/iteration with pending-byte check at budget),
4096-byte request cap, 500 ms admission deadline, 1000 ms write and 250 ms
drain deadlines remain; paused partial writes are processed at drained `EAGAIN`
(not guessed command boundaries), and half-closed/large/oversized payloads stay
bounded. Burst admission uses explicit kernel listen backlogs
(`REQUEST_LISTEN_BACKLOG=256`, event 32) and 128 active request slots with fair
`<=8` accepts/`<=4` handlers per iteration; 80 legitimate requests are served
idle/under CPU contention (857/809 us), silent clients disconnect at the
measured 500 ms admission deadline under contention (not a guessed 50 ms), and
explicit `err overloaded` occurs only when active slots are genuinely
exhausted (128 slow Writing readers) with recovery. Overlapping-request plus
own-event-subscription regression proves unrelated delivery (674 us), fixed
250 ms same-peer hold not extended by overlap, and queued event delivery
(~230,029 us) while both request slots remain open. The residual synchronous
authority stall is explicitly tested (SIGSTOP authority: `j/monitors` 2,050 ms
bounded, unrelated cached `j/status` delayed 1,750 ms, recovery after SIGCONT)
and not claimed fully nonblocking. D221 statistics are corrected everywhere: 8
baseline / 5 contention samples, p95=max at n=5, assertion worst<150 ms,
median-to-median ~1,399x (not 861x median-to-max); fresh D223 run baseline
147/166/166 us vs stress 382/486/486 us with 5/5 delivered. Budgets tightened
after deletion: adapter Rust 12,401/12,650 (`pikes-compat-hypr.rs` 2,014),
deployment 66,488/67,800, Hyprland stripped 682,168/695,800 B, deployment
stripped 6,287,368/6,388,800 B, authority 47,621/48,500 unchanged. Fresh
bounded lab: `doctor-1798660623` PASS, `fmt-fix-1798660623`/`fmt-1798660627`/
`clippy-1798660631` PASS, focused `shell-1798660635` 32/0, `test-1798660649`
892/0/57, `working-day-court-1798660719`/`-1798660746` 34/12/6/0 across 52,
`omarchy-court-1798660780`/`-1798660879`/`-1798660966` 9/0 each,
`usability-court-1798661063` PASS, `lock-court-1798661072` 4/0,
`lua-adapter-court-1798661073` 7/0, `budget-1798661089` PASS,
`footprint-1798661102` `budget_verdict=yes`, all oom_kill=0, `field_count=76`,
deps 64/70/125. No authority/renderer/worker/Lua-adapter/dependency/image/
wire/diagnose-schema change; D222 §B lock synchronisation/Atlas classifications
remain open; paired pinned Hyprland differential oracle remains BLOCKED. See
`docs/contracts.md` §119, `docs/decisions.md` D223, `docs/evidence.md` D223
and `docs/performance-atlas.md` §10.

## 11. Protocol-level classification and IPC request coverage (D224)

Native Pikes functionality is never credited as compatibility for an unmodified
upstream protocol consumer. The working-day manifest, the Atlas and the
requirements register therefore record protocol/consumer capability separately
from native Pikes API scope:

| Capability | Native Pikes scope | Standard protocol / stock consumer scope | Classification |
|---|---|---|---|
| Screen capture | `capture_window`/hierarchy capture Implemented in the native Pikes API only (`capture-court`), including D234 native per-window `no_screen_share` denial via bounded `CaptureUnavailable` (capture-only; no protocol/portal/agent-input effect) | `wlr-screencopy` (`zwlr_screencopy_manager_v1`) and `ext-image-copy-capture` (`ext_image_copy_capture_manager_v1`, output/window sources) Missing; stock `grim`/`slurp`/`omasnap`/`hyprpicker`/`omarchy-capture-*` workflow Missing required functionality | Missing / Missing / Environment blocked (tools and assets absent from the pinned primary image) |
| Idle notification / inhibition | `ext-idle-notify-v1` v2 idle notification (D154), standard `zwp_idle_inhibit_manager_v1` v1 surface-bound idle inhibition (D233) and D234 authority window-rule `idle_inhibit` (`always`/`focus`/`fullscreen`) window inhibitors Implemented within their own scopes | Logind/PAM inhibitor, sleep and lock-authentication integration Missing (surface-bound protocol inhibition is Implemented; DBus ScreenSaver/logind/PAM inhibition is not) | Partial / Partial / Environment blocked (bounded headless container has no system bus, logind, PAM, seatd or DRM) |
| Physical GPU / DRM / seat / login | Bounded synthetic guest DRM/seat experiments only | Production GPU/DRM/seat ownership and full logind/PAM session/login integration Missing (implementation gap, not merely a hardware verification gap) | Missing / Missing / Environment blocked |
| Theme live apply | Bounded theme palette read/root background only | Complete live `applyTheme` pipeline Missing; sparse fixture lacks wallpaper/font assets | Missing / Missing / Environment blocked |

Disabled-by-default but stock-selectable capabilities remain **required**, not
excluded: `window_blur`, `window_glassy_toggle` (blur/glass),
`workspace_modes_scrolling`, `dock_glass_sync`, and the protocol rows in
`requirements-v3.tsv` are tracked as deferred capabilities with missing
classifications rather than `Not applicable`. D224 reclassified two obvious
source-evidenced exclusions in `requirements-v3.tsv`:
`protocol.hyprland_toplevel_export_manager_v1` -> `required_app_interop`
(`version_ge:1`; stock `config/hypr/xdph.conf` selects
`hyprland-preview-share-picker`, whose upstream `frame.rs` binds toplevel export;
pinned installed picker version still unverified) and
`protocol.zwlr_virtual_pointer_manager_v1` -> `required_app_interop`
(`version_ge:2`; upstream Omasnap `scroll-inject.cpp` uses output-aware virtual
pointer v2; pinned package/oracle still pending). The full ~244-entry
exclusion re-audit from the external parity register remains **open** under
D211; D224 did not fabricate an audit of entries it did not inspect.

**IPC request coverage baseline (tracked, not parity).** The reviewer audit at
D221 (`cdadb78`) recorded **36 of 65 requests answered = 55.4%, 29 remaining**.
That baseline is retained verbatim in
`lab/compat-requirements/ipc-request-coverage.tsv` with its source labelled
honestly; D224 did not independently reconstruct the 65-entry scope. Request
acceptance is **not** demonstrated behavioural parity: each contract still
requires reference behaviour, implementation, independent tests and
differential verification. For an independent pinned-source check, D224 read
Hyprland 0.57.2 commit `11cbc6c577b84ffb1edf4df3fc5b6128c3ae6947`
`src/ipc/s1/Commands.cpp` (`registerBuiltinCommands`) and enumerated its **38**
builtin socket1 requests (22 exact + 16 prefix): **10 answered**, **4 partial**
(closed dispatch/getoption/getprop/monitors forms) and **24 not answered**,
listed with evidence in the coverage TSV. Counts are enforced by
`ipc_request_coverage_baseline_is_internally_consistent` in
`tests/working_day_court.rs`. The 65-request reviewer baseline and the 38-entry
pinned-source inventory use different scopes and are not conflated.

**D224 update:** `tests/session_lock.rs` now synchronises on the committed
tiled configure states/serials before recording baselines (pumping pending
mapping configures without a fixed sleep) and asserts exact serial progression,
one protocol-ack configure for the rejected locked `set_maximized` request, no
retained-state mutation and B's preserved configure state across lock/unlock;
the focused test passed 25 consecutive lab runs (`shell-1798661560` 25/25).
Working-day manifest counts are now `verified_parity=0 implemented=34 partial=4
missing=7 environment_blocked=5 unverified=2 not_applicable=0` across 52, with
manifest assertions pinning the idle/screenshot/logind protocol-level
classifications (`working-day-court-1798661688`/`-1798661720` 34/12/6/0).
Validation: `doctor-1798661317` PASS; `fmt-fix-1798661513`/`fmt-1798661519`/
`clippy-1798661526` PASS; `test-1798661574` 893/0/57; `omarchy-court-
1798661752`/`-1798661844`/`-1798661930` 9/0 each; `usability-court-1798662023`
PASS; `lock-court-1798662036` 4/0; `lua-adapter-court-1798662041` 7/0;
`budget-1798662060` PASS; `footprint-1798662078` `budget_verdict=yes`; all
`oom_kill=0`, no authority/schema/dependency change (`field_count=76`). See
`docs/decisions.md` D224, `docs/evidence.md` D224 and `docs/contracts.md`
§120.

**D225 session-owned application launch and startup lifecycle update:** the
session authority now owns application lifetimes, correcting the D215
adapter-owned-kill and startup-replay semantics. Generic
`session-exec`/`session-env` control primitives (`src/session/exec.rs`,
`control.rs`, `adapter_ipc.rs`) supervise up to 128 live `sh -c` children with
null stdio, process group 0, nonblocking reap, explicit
`err exec full|spawn_failed|invalid|usage|locked`, a bounded session env
overlay committed only on accepted install/reload activation (runtime
`hl.env` updates over `session-env`), per-session startup-index dedup
(1..=4096) so reconnecting/restarted adapters skip completed startup launches
while runtime `exec_cmd`/aliases remain repeatable and a new authority
session runs startup again, and clean authority-shutdown TERM/KILL cleanup.
The external Lua adapter removes `MAX_CHILDREN=16`, child ownership and
kill-on-exit/`Drop`; adapter exit/replacement/reload never kills desktop
applications or repeats startup; rejections/full/spawn failures are explicit
bounded logs without raw command/env values. Bounded lab:
`doctor-1798664347` PASS; `fmt-fix-1798664350`/`fmt-1798664354`/
`clippy-1798664358` PASS; focused `shell-1798664402` 76/0;
`test-1798664417` 897/0/57; `working-day-court-1798664534`/`-1798664571`
34/12/6/0 across 52; `omarchy-court-1798664599` 8/1 pre-existing shell-layer
remap flake then `-1798664691`/`-1798664780`/`-1798664868` three consecutive
9/0; `usability-court-1798664960` PASS; `lock-court-1798664972` 4/0;
`lua-adapter-court-1798664975` 7/0; `budget-1798664994` PASS (authority
48,113/48,500 SLOC, `session/mod.rs` raw 6,920/6,920, adapter 12,474/12,650,
deployment 67,053/67,800, deliberate measured authority binary ceiling
revision 4,470,000 -> 4,610,000 B stripped / 38,100,000 -> 39,000,000 B
diagnostic unstripped); `footprint-1798665066` `budget_verdict=yes`; all
oom_kill=0, `field_count=76`, deps 64/70/125, no new crate/image/daemon. See
`docs/contracts.md` §121, `docs/decisions.md` D225 and `docs/evidence.md`
D225.

**D226 scoped lock-screen provenance update:** the unmodified stock Omarchy
shell lock plugin (`plugins/lock/Service.qml`, Quickshell `WlSessionLock`/
`WlSessionLockSurface` over the ordinary Wayland socket) can be admitted
without broadly trusting arbitrary Quickshell processes. Authority adds a
generic bounded `role locker-launcher` on session-exec children (at most one
live marked process group, cleared on reap/shutdown, `session_locker_group`
status) and accepts an ordinary-socket lock request only when same uid,
allowlisted `/proc/<pid>/exe` (explicit `--trusted-locker`), and peer process
group (`/proc/<pid>/stat` field 5) matching that live marked session child
group all hold; `/proc`/parse errors/stale groups fail closed, the private
trusted-locker channel is unchanged, default empty allowlist remains
fail-closed. Adapters mark only exact trimmed `omarchy-launch-shell` (Lua,
startup+runtime) and exact `hl.dsp.exec_cmd("omarchy-launch-shell")`
(Hyprland IPC; locked dispatch allowed only for that exact action for Lost
recovery); arbitrary exec_cmd remains refused. Takeover challenge/authorize
still requires the explicit allowlist + private control socket. Bounded lab
`omarchy-court` runs the unmodified stock shell as a marked session child
(`qs ipc lock status` -> `passwordPam:false`, `qs ipc lock lock` ->
`missing-pam` because the pinned image lacks `/etc/pam.d/omarchy-lock-password`;
no PAM/stock file modified) and a labeled minimal real Quickshell
`WlSessionLock` harness (same binary/protocol) proving ordinary-socket lock,
exact frame/secure verification, input isolation, capture/agent-input denial,
renderer/locker/adapter failure behavior, Lost retention with no ordinary
frame leak, rejection of a separate allowlisted Quickshell outside the marked
group, and authenticated takeover/unlock restore. `tests/session_lock.rs`
proves the admission policy matrix; `tests/compat_lua_adapter.rs` and
`tests/hypr_ipc_adapter.rs` prove exact launcher marking and `role_busy`.
Validation: `doctor-1798666869` PASS; `fmt-fix-1798667953`/
`fmt-1798667956`/`clippy-1798667960` PASS; `test-1798667313` 903/0/59 across
67 blocks; `working-day-court-1798667379`/`-1798667408` 34/12/6/0 across 52;
`omarchy-court` 10/0 on `-1798667535`/`-1798667627`/`-1798667743` after one
pre-existing shell-layer remap flake (`-1798667437`) and one externally
SIGTERM'd run (`-1798667721`, exit 143, D226 scenario passed);
`usability-court-1798667841` PASS; `lock-court-1798667851` 4/0;
`lua-adapter-court-1798667853` 7/0; `budget-1798667873` PASS (authority
48,185/48,500 SLOC, no ceiling revision); `footprint-1798667949`
`budget_verdict=yes` (`field_count=76`, deps 64/70/125); all oom_kill=0.
Full stock PAM password authentication remains environment-blocked and its
gate stays open. See `docs/contracts.md` §122, `docs/decisions.md` D226 and
`docs/evidence.md` D226.

## 12. D232 bounded stock scrolling workspace layout evidence

D232 replaces the earlier `WorkspaceMode::Scrolling` refusal with a bounded,
truthful authority scrolling layout for the pinned Omarchy stock flow. The
authority owns `WorkspaceLayout::{Dwindle,Scrolling}`, workspace overrides and
bounded `scrolling_column_width` (pinned 0.49), deterministic columns/stacked
targets/fit-centering/gaps/rounding, focus wrap, swap, stock relative resize,
fullscreen/maximized/floating/group/special interactions, and layout switches;
external Lua/Hypr adapters translate closed workspace rules/config/toggle flow
and atomic `wl` layout installs without authority Lua/Hypr syntax. State
`workspace_entry` carries a fourth truthful layout label, window coordinates
are signed for off-screen columns, and Hypr JSON `tiledLayout`/getoption are
truthful. Real unmodified pinned config + Lua 5.5.1 + Hypr shim + real
GTK3/Qt6/foot windows prove stock scrolling/dwindle/floating selection,
reload retention/reset, exact 320x240 geometries, focus/swap/resize,
fullscreen/maximized/floating/group/special, worker-SIGKILL layout/frame
preservation and lock/unlock restore (`workspace_modes_scrolling` PASS;
working-day court 35 PASS / 11 SKIP / 6 BLOCKED / 0 FAIL across 52).
Non-claims: no live Hyprland differential reference; gestures, layoutmsg
consume/expel/promote/colresize, explicit column-width lists, follow/focus-fit/
row-height/direction/animation options, tiled pointer drag-resize and
non-covering fullscreen strip geometry remain open. See `docs/contracts.md`
§128, `docs/decisions.md` D232 and `docs/evidence.md` D232.

## 13. D234 bounded window-rule enforcement evidence

D234 implements five pinned stock window-rule properties behaviorally in the
external Lua adapter and session authority: `no_follow_mouse` (hover motion
cannot change `wm_focus`, explicit click/focus/commands unaffected),
`no_dim` (special-workspace dim overlay alpha 153 excludes the flagged
window), `idle_inhibit` (`none`/`always`/`focus`/`fullscreen`; visible live-
surface windows feed the D233 idle state, suppress `get_idle_notification`
without affecting input-idle, release/re-arm a fresh timeout on close/hide/
lock/disconnect and add no wakeups), `keep_aspect_ratio` (deterministic
content-box ratio on absolute and pointer floating resize, usable-area clamp,
no tiled/fullscreen effect; no floating keyboard relative resize) and
`no_screen_share` (native per-window capture fails explicitly through bounded
`CaptureUnavailable`; capture-only). Closed 31-field rule records (legacy
6/16/17/19/20/26 preserved) and 21-field policy results (legacy 12/14/15/16
preserved) carry the properties only when used; invalid bool/idle values fail
closed. Accepted reloads with changed rule signatures (including zero rules)
re-evaluate D234 properties boundedly (`MAX_PENDING_EVALS=4`), runtime named
rules use full evaluation, and initial install is unchanged. Status exposes
`wm_no_follow_mouse`/`wm_no_follow_mouse_keys`, `wm_no_dim`, `wm_idle_inhibit`,
`wm_keep_aspect_ratio`, `wm_no_screen_share`, `idle_window_inhibitors` and
combined idle counts; diagnose schema stays `field_count=76`. Pinned install
stays 232 records (86 native/95 aliases/51 globals/20 skipped) and pinned
`rule_unsupported` drops 36 -> 22 with exact remaining reasons
`decorate:1,focus_on_activate:1,match_content:1,match_float:1,
match_fullscreen:1,match_pin:1,match_xwayland:1,no_anim:1,no_blur:1,
no_shadow:1,rounding:1,scroll_touchpad:6,stay_focused:2,suppress_event:2,
workspace:1`; `window_rule_unsupported` remains honest SKIP/Partial/Partial.
Real pinned config + Lua 5.5.1 + GTK3/foot `window_rule_enforcement` and
`window_rule_enforcement_usability` PASS (hover vs click, exact 153-alpha dim
pixels, status idle inhibitors, `180x108` absolute/tag-disabled `180x100`/
pointer `190x114` aspect geometry, capture allow/deny/lock/worker-kill, tag
toggles, hot reload onto existing GTK and empty-config reload clearing all
flags); full suite 971 passed/0 failed/60 ignored, working-day 36/11/6/0
across 53, omarchy 10/0, lock/lua-adapter/capture/budget/footprint pass
(see evidence D234 for artifacts). Non-claims: bounded software-headless
320x240; no live differential rounding reference, full Hyprland rule parity,
remote-session/portal/screencopy/gliff implementation, agent-input effect,
floating keyboard relative resize or physical GPU/DRM/seat/login claim.

**D237 protected session launch environment and identity update:** authority
session-owned launches now enforce protected identity after base/config
overlays (`WAYLAND_DISPLAY` absolute canonical session socket,
`XDG_RUNTIME_DIR` canonical session runtime, `WAYLAND_SOCKET`/`DISPLAY`
removed, `HYPRLAND_INSTANCE_SIGNATURE` from bounded idempotent
`session-identity signature <sig>` registered by real `pikes-compat-hypr`,
`DBUS_SESSION_BUS_ADDRESS` explicit `--session-bus-address` or removed), never
mutating the authority env and never allowing overlays to override. Shutdown
validates `/proc/<pgid>/stat` start time+pgid before TERM/KILL (stale/reused
PGIDs never signalled); startup dedup reports `accepted_once=1` and
`service_initialized=unknown`. Default `tests/session_env.rs` proves two
concurrent conflicting-env sessions isolate real unmodified foot and GTK3
clients exclusively per session and refuse cross-session input; full suite
981/0/60, working-day 36/11/6/0 twice, omarchy 10/0 thrice after one known
notifications-layer remap transient, usability/lock/lua-adapter/budget/
footprint pass, authority 51,984/52,250 SLOC held firm, `field_count=76`.
Non-claims: no DBus/X11 service deployment or bus socket, no deterministic
kernel PGID reuse forcing, unverifiable detached descendants preserved, 50 ms
periodic reaping remains. See `docs/contracts.md` §132, `docs/decisions.md`
D237, `docs/evidence.md` D237 and TODO D236 §A.
