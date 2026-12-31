# Pikes ↔ Omarchy Quattro integration compatibility (M0 audit)

> **Version-pinned compatibility contracts:** the separate **Laboratory
> profile** (`pikes-omarchy-lab-profile/1`, what is implemented/tested today)
> and **Target compatibility profile** (`pikes-omarchy-target-profile/1`,
> release requirement, acceptance matrix and open gates; **drop-in
> compatibility is a target until achieved**) are in
> `docs/compatibility-profile.md` (D58/D61). This document remains the source
> audit of observed Omarchy calls/protocols/integration points.

- **Omarchy pin:** tag `v4.6.3`, commit `470ba00c2fc246eaa5903863d9a81c48225687e1` (`lab/omarchy.lock`).
- **Fixture path in lab:** `/usr/share/omarchy`.
- **Lab image (M1.5):** `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell` (`lab/image.lock`; id `sha256:6d8af2364b78cb2f99ea2b384d88fe053f212f5201ff28bfe2a16c8109ad9356`; Arch snapshot `2026/12/20`; 358 packages, no Python; adds M1.5 real `quickshell 0.3.2-1` + Qt6 `6.12.1` runtime/QML modules + PAM/polkit libraries; supersedes M1.3 `-m3-layer` (`dced8cf0…`, 334 packages, waybar 0.16.0-3), M1.1 `-m3-app` (`foot 1.29.0-2` + `ttf-dejavu`); `yambar` unavailable at snapshot).
- **Audit date:** `2026-12-25`.
- **Fixture completeness:** this is a **sparse checkout**, not the full Omarchy repository and not a full shell install. The checkout contains only `/bin /default /config /shell /test /docs /agents /migrations /manual /themes/*/colors.toml`. Root `/usr/share/omarchy/AGENTS.md`, `install/`, `.github/`, root `README.md`, `omarchy-pkgs/`, `bin/omasnap`, and all theme files other than `colors.toml` are absent; see “Missing/unavailable in the sparse fixture”.

All Omarchy source paths in the matrices are relative to `/usr/share/omarchy/` unless prefixed with `src/`, `tests/`, `lab/`, or `docs/` (which are Pikes repository paths). Every inspection command was run read-only inside `./lab/run shell -- sh -c '...'` (network disabled, repository mounted read-only at `/pikes`). No builds or tests were run, no Python was created or executed, and no host session was touched. Upstream Python usage is reported only as an observed fact.

## Pikes baseline (M0 audit + M1 seat/input + M1.1 app-court + M1.2 WM-court + M1.3 layer-panel + M1.4 fail-closed session-lock + M1.5 native adapter/Quickshell-slice calibration)

Verified by read-only source inspection of `/pikes` (commands in the final section)
plus the M1 authority-owned synthetic seat/input subset (`docs/contracts.md` §17;
tests in `tests/input.rs`, receipts in `docs/evidence.md`), the M1.1 real
terminal application court (`docs/contracts.md` §20; `tests/app_terminal.rs`,
`tests/app_protocol.rs`, receipts in `docs/evidence.md`) and the M1.2 opt-in
minimal WM court (`docs/contracts.md` §21; `tests/wm.rs`, `tests/wm_court.rs`,
receipts in `docs/evidence.md`) and the M1.3 layer-shell panel/theme court
(`docs/contracts.md` §23; `tests/layer_shell.rs`, `tests/layer_court.rs`,
receipts in `docs/evidence.md`) and the M1.4 fail-closed session-lock subset
(`docs/contracts.md` §25; `tests/session_lock.rs`, `tests/lock_court.rs`,
receipts in `docs/evidence.md`):

**M1.1 real-application status:** one real, unmodified Wayland terminal
application (`foot 1.29.0-2`) runs under the production Pikes authority on the
headless software output, executes a shell in its real PTY with synthetic
`wl_keyboard` input, and keeps its process/connection/scene/state across
presentation-worker kills (idle and active before-restore-ack) with exact
restored pixels. This proves **only that one terminal app** in the bounded
headless lab; there is **no broad application compatibility claim**, no
GPU/DRM/physical input/seat (session lock only as the bounded §25 subset); the
M1.1 court fixture itself does not exercise clipboard/primary selection or
popups/subsurfaces/CSD, while minimal deterministic xdg-shell v3 popups,
wl_subsurfaces, xdg window geometry and server-side border-ring decoration
plus lean clipboard/primary selection fd mediation are implemented and tested
separately (D109–D112, D121–D122/D124–D127, `docs/contracts.md` §39–§41; no
clipboard history/sync/AI, no DnD, no SSD titlebar/toolkit; the pinned image
now ships `wl-clipboard 1:2.3.0-1` and real `wl-copy`/`wl-paste`/`--watch` are
exercised in isolated Pikes container and QEMU TCG guest sessions; D184
`omarchy-court-1798546757` PASS 9/0 additionally exercises the stock
`omarchy.clipboard` plugin text path in the unmodified pinned shell with an
explicit trusted data-control allowlist and proves special-workspace
`activespecial`/`activespecialv2` consumption through bar-only repaint;
image/sweep/persist paths and the differential clipboard gate remain OPEN;
D193 additionally executes the pinned `clipboard.lua` universal
`SUPER+A/C/V/X` callbacks through the persistent external Lua runtime and
typed authority `send_key_state` actions with real `wl-copy`/`wl-paste`,
GTK3 and foot (`Ctrl+Shift+V` for terminal-tagged windows); D195 closes
`hyprctl dispatch o.universal_paste` through the installed closed callback
alias (shim `symbol universal_paste <id>`, protocol v5 `hello 5` since D206
(v4 `hello 4` at D195), authority
`omarchy-adapter-action universal_paste`, real pinned
`omarchy-clipboard-paste-text --universal` GTK3/foot/direct-IPC proof), while
clipboard image paths and the differential clipboard gate remain OPEN; other
Omarchy/Hyprland-specific shell functionality remains unimplemented).

**M1.2 minimal WM status (D88, D103–D105):** an opt-in `--wm` authority mode adds ten
workspaces, a deterministic pure dwindle binary-tree tiling policy with
minimal closed gaps/focus-border config from the pinned Omarchy Lua adapter (defaults zero),
deterministic bounded floating/fullscreen geometry/stacking, directional
focus/swap, close request, shared typed `WmCommand` reducer, authority-owned
`Alt+h/l`, `Alt+Shift+h/l`, `Alt+arrows`, `Alt+Shift+arrows`,
`Alt+1..9/0`, `Alt+Shift+1..9/0`, `Alt+q`, `Alt+f`, `Alt+Return` shortcuts,
D185 bounded keyboard relative resize (`resize:<x>:<y>`, §87) adjusting
dwindle split ratios with no gaps/overlaps, D190 bounded named special
workspaces with pinned dimmed underlying-workspace composition and qconsole
panel geometry (§91),
xdg_toplevel tile/float/fullscreen geometry and native-endian `u32` tiled-edge
`5 6 7 8` (v2 clients)/`activated`/`fullscreen` configures with normative
xdg-shell configure/ack enforcement (initial ack required before buffer commit;
`unconfigured_buffer`/`invalid_serial` protocol errors), destination tile
clipping metadata, atomic all-or-nothing scene transactions over IPC v5
(`Scene`/`SceneArena`) with bounded coalesced retry under in-flight
backpressure, hidden-animation isolation (no repaint/IPC for hidden-only
commits), and hidden-workspace snapshot retention that survives
presentation-worker kills. D45 separates surface unmap from destroy so a
client can unmap and remap an `xdg_toplevel` on the same protocol objects with
normative xdg-shell remap configure/ack and consumed-serial-watermark
enforcement; IPC layer vectors are the authority's explicit bottom→top
stacking order (`LayerMeta.stack`, worker/GL/guest ordered layers), unchanged
layers reuse their worker import without reimport, and content-only updates
recompose only the clipped damage union (full recompose on order/membership
change or `Hello`; identical/covered updates skip publication). The court covers two real unmodified `foot`
terminals plus deterministic SHM clients in the headless software lab. This
is **minimal keyboard tiling/focus/workspaces/resize only**: there is no
floating layout, mouse-driven interactive move/resize, gaps setting, user keybinding config, full WM config, complete
layer-shell/panel management (M1.3 adds only the bounded subset below),
lock/seat/login, physical GPU/input, popups/subsurfaces/CSD,
multi-output/hotplug, or broad Hyprland/Quickshell compatibility (lean
clipboard/primary selection mediation and server-side border-ring decoration
are separate D121–D122/D124–D127 additions, not exercised by this court; no
clipboard history/sync/AI or DnD); `--wm` is not the default session mode and
Pikes is not a production WM.

**M1.3 layer-shell panel/theme status (minimal):** the production authority
advertises `zwlr_layer_shell_v1` **v4 only** with a small
`zwlr_layer_surface_v1` subset (background/bottom/top/overlay, `set_layer`,
`destroy`, `on_demand`; no v5 `set_exclusive_edge`/IME/input-method; D138
adds the bounded layer-rooted `get_popup` popup subset described in
`docs/contracts.md` §48)
and `zxdg_output_manager_v1` v3 (needed by real waybar output detection). A
real, unmodified **waybar 0.16.0-3** panel maps on the fixed headless output
with configure/ack, a 24 px top exclusive zone, `usable_area=0,24,320,216`,
stable authority insertion order inside each layer, and explicit stacking
background < bottom < regular toplevels < top < overlay integrated into IPC v5
`LayerMeta.stack`/worker order and verified against an independent scalar
oracle. Pointer/keyboard routing follows hit-testing and layer keyboard
interactivity (`none`/`exclusive`/`on_demand`) with focus restoration to
regular windows. Exclusive zones reserve only for normative single-edge
anchors, combine per edge by max and clamp; panel map/state/unmap/destroy
re-tiles regular windows atomically in the D42 transaction path and persists
across WM workspace switches. Minimal Omarchy theme integration reads only
three exact `#RRGGBB` keys (`background`, `foreground`, `accent`) from the
pinned `/usr/share/omarchy/themes/tokyo-night/colors.toml` via a bounded
parser (`--theme`) and POSIX `sh`+`awk` panel config adapter; exact pixel
checks cover theme-colored panel background/accent/foreground regions and
theme root background. `./lab/run layer-court` (2/2) runs real waybar + real
unmodified foot, exact stacking/input oracle, workspace retention and idle +
active worker SIGKILL byte-exact recovery with unchanged panel/terminal
PIDs/connections and post-recovery typed PTY proofs. This is a **minimal
layer-shell panel subset** (D138 later adds bounded layer-rooted `get_popup`
popups, §48; still no full layer shell/IME/input-method, layer v5/exclusive-edge, output selection/removal or `closed`, subsurface/CSD
composition, GTK/Quickshell shell, full Omarchy theme/session, multi-output/
hotplug, physical GPU/seat/logind or broad Hyprland compatibility (the
bounded M1.4 lock subset is §25). The
full layer-shell protocol and every Omarchy shell/theme capability below
remain NOT IMPLEMENTED.

**D139 surface-local coordinate and popup/grab correctness status (minimal,
software-headless synthetic):** one shared allocation-free `SurfaceMapping`
(visible output rect + surface-local origin, `InputRect` re-export) now drives
placement, hit-testing, pointer-local delivery, capture content coordinates
and authorized agent input, with capture pixel ↔ physical/authorized-input
correspondence regression coverage (`3432a92`, §49). Popup null-buffer
`attach(NULL)` distinguishes awaiting-initial-configure/configured-unmapped/
previously-mapped/dismissed states (pre-map preserves node/configured/applied
state without `popup_done`; mapped unmap dismisses exactly once with no
resurrection), mixed popup+subsurface subtrees retire completely while
retaining the layer root, layer-rooted nested popups inherit the output-rect
constraint, hierarchy attach/pending-edge depths are bounded, and paired
keyboard press/release serials share strict single-use popup-grab
authorization with graceful denied-grab popup dismissal (structural violations
keep `invalid_grab`) (`f9a73a4`, §49). Recorded artifacts: `budget-1798477304`
PASS, `footprint-1798477337` `budget_verdict=yes`, `test-1798477340` 417
passed/0 failed/39 ignored, `layer-court-1798477207` PASS,
`surface-hierarchy-court-1798477204` PASS, `real-apps-court-1798477211` 10/10,
`browser-court-1798477217` 9/9 (coordinate commit artifacts
`budget-1798476327`, `test-1798476205` 410 passed/0 failed/39 ignored,
`capture-court-1798476278`, `agent-input-court-1798476281`,
`real-apps-court-1798476284` 10/10, `browser-court-1798476290` 9/9). D139
deliberately revises `lab/budgets.env` ceilings (authority 38,600→39,400,
deployment 43,400→44,200, unstripped 33,500,000→34,000,000 B).

**D140 independent 1080p+ capture bounds status (minimal, software-headless
synthetic):** authorized window capture now supports 1080p+ with independent
limits (`MAX_CAPTURE_DIM=4096`, `MAX_CAPTURE_PIXELS=8_388_608`, PPM file
≤25,165,888 B / ~24 MiB, worker transient working memory ≤~56 MiB, 4 pending /
64 MiB aggregate pending payload metadata, 2 s timeout), checked helpers shared
by authority/worker/IPC, `capture_too_large`/`busy` denial, no authority pixel
allocation or permanent framebuffer, and six new `capabilities.limits` fields
(`5d4014a`, §50). Fresh `budget-1798477945` PASS (`footprint-1798477952`
`budget_verdict=yes`), `test-1798477758` 422 passed/0 failed/39 ignored,
`capture-court-1798477755` PASS, `agent-input-court-1798477823` PASS,
`real-apps-court-1798477879` 10/10 PASS; recorded `fmt-1798477739` and
`clippy-1798477725` PASS. Non-claims: software-headless synthetic only; no
real unmodified Omarchy/Quickshell shell, no real 4K application court and no
physical GPU/capture/DRM/input/seat evidence.

**D141 real-application oracle status (test-only, software-headless
synthetic):** `6c0a7a9` adds capture-driven Chromium control detection to
`tests/browser_court.rs`: pure pixel helpers (`CapturedPixels`, `PixelRect`,
4-connected `find_solid_color` with ±8 color tolerance, `detect_dark_border`,
size/density checks, `rect_pixel_diff`) discover the input/submit/toggle/beta
controls from a fresh 320x240 capture, verify localized input-rect diff,
submit hash/content change, custom menu activation and beta disappearance,
unrelated window state/keys/raw-leak checks. Final `browser-court-1798478670`
PASS 10/10 (`elapsed_ms=6367`, Chromium 159.0.8154.112, native select PASS,
`agent_input_events=10`, `typed_key_events=48`, `chromium_rss_kib=212488`,
peak 235,200,512 B, oom 0; detected `input=(125,30) submit=(65,70)
toggle=(234,110) beta=(234,171)`); earlier `browser-court-1798478610` PASS;
recorded `fmt-1798478602`, `fmt-1798478666`, `clippy-1798478606` PASS.
`cc4b6ef` adds `tests/fixtures/gtk_layer_bar.c` (real GTK3 3.24.52 +
`gtk-layer-shell 0.10.1`, offline gcc/pkg-config) and ignored
`real_gtk_layer_shell_bar_menu_submenu_recovery` in `tests/real_apps_court.rs`:
real Top layer namespace `pikes-gtk-layer-bar` 320x24, zone 24, keyboard
OnDemand, real `GtkMenu` (`One`, `More` with real submenu `Sub A`/`Sub B`),
layout/usable `0,24,320,216`, exact bar pixels `#203040`/button `#2e7d32`,
menu/submenu scene geometry and constraints, item/Escape/outside-click
dismissals, 5 menu opens/2 submenu maps, byte-exact bar-only pixels, no
resurrection, focus return and hidden-scene worker SIGKILL recovery
(`epoch 1->2`, worker 98->134, connection preserved, post-recovery `Sub B`).
Final `real-apps-court-1798481392` PASS 2/2: matrix summary 10/10 3379 ms plus
layer-bar 1743 ms (`toolkits=gtk3-3.24.52+gtk-layer-shell-0.10.1 bar=320x24
zone=24 menus=5 popup_layers=2 recovery_epoch=1->2`); recorded
`fmt-1798481366`, `fmt-1798481384`, `clippy-1798481389` PASS. Test-only: no
production code/dependency/budget change; at D141 time the default suite was
`test-1798483713` 422 passed/0 failed/41 ignored (two new ignored tests);
current D144 final default suite is `test-1798487408` 439 passed/0 failed/42
ignored.
Non-claims: fixed local fixture page/320x240/one Chromium with CSS-color
within ±8 detection; GTK fixture is not waybar/Quickshell/Mousepad/Chromium;
`gtk-layer-shell` requests width 0 for left+right anchors and Pikes configures
320x24; no Firefox/Electron/general browser/GPU/nested/physical or full
layer-shell/toolkit coverage.

**D142 repeated alternating paired nested comparison (guest harness-only,
synthetic):** `5582694` extends the guest-only `nested-bench` harness
(`src/backend/nested_bench.rs`, `lab/nested_court.sh`, `lab/run`,
`lab/manifest.env`) to `--trials N` default 10 (1..=64) isolated alternating
paired trials under `<base>/trial-NN` with fresh runtime/fixtures/logs/markers,
bounded cleanup/workspace restore, per-trial metric snapshots and aggregate
statistics over complete pairs only (median average of middle two for even n;
p95 nearest-rank `ceil(0.95n)`, n=10=max; population SD divisor n; paired
delta Pikes−Hyprland; ratio-of-medians primary; per-trial paired ratio when
Hyprland>0 with zero-denominator count). Reference SKIP/FAIL is recorded
honestly; Pikes failure stops; incomplete pairs yield
`comparison_status=NOT_RUN_INCOMPLETE_PAIRS` with no fabricated ratios/wins/
losses; timeout fails with trial index/completed count. Manifest defaults:
`PIKES_NESTED_BENCH_TIMEOUT=1500`, `PIKES_GUEST_NESTED_BENCH_TRIALS=10`,
`PIKES_GUEST_NESTED_BENCH_MAX_SECONDS=900`,
`PIKES_GUEST_NESTED_BENCH_TIMEOUT=1020`; bench-mode timeout bug fixed;
receipt schema `nested-bench/1` extended with trial counts/aggregate metrics/
`trial_records`; bounded 49-column `nested-bench-trials.tsv` and copied
`trial-NN-hypr-nested-attempt-M.log`; `NON_CLAIMS` now
`repeated_paired_trials_same_single_guest_not_hardware`. Final
`nested-bench-1798482560` PASS 10/10 complete pairs (guest_wall 426 s,
container 438 s, build 8 s, serial 150,362 B, `memory.peak=2194862080 B`,
qemu_exit 0, timed_out no, OOM 0; `fmt-1798482551`,
`clippy-1798482553`, `shell-1798482553` PASS; smoke `nested-bench-1798481944`
PASS 2/2, initial full `nested-bench-1798482067` PASS 10/10). Aggregate n=10:
startup_total Pikes median 2031.500 vs Hyprland 5964 ms ratio 0.341 (paired
0.353 [0.174..0.646]); startup_outer 1485.500 vs 4393.500 ratio 0.338;
visible_startup_peak_pss 22603.500 vs 132043 KiB ratio 0.171;
visible_total_rss 38650 vs 173344 ratio 0.223; visible_total_pss 22756 vs
136704 ratio 0.166; visible_compositor_rss 27052 vs 161488 ratio 0.168;
visible_compositor_pss 15897 vs 130231 ratio 0.122; visible_idle_cpu_ms 20 vs
315 ratio 0.063; visible_uinput_task_ms 10 vs 120 ratio 0.083; hidden_total_rss
46344 vs 177780 ratio 0.261; hidden_total_pss 30065 vs 141174 ratio 0.213;
hidden_compositor_rss 34702 vs 165890 ratio 0.209; hidden_compositor_pss
23166.500 vs 134657 ratio 0.172; hidden_idle_cpu_ms Pikes 20 vs Hyprland 0 ms
ratio `NOT_RUN_denominator_zero` (paired n=2 median 3.000 [3.000..3.000], 8
zero-denom trials) → honest numeric LOSS. Functional counts all 10/10 include
Pikes visible/hidden/target-bound tasks, hidden stability, wrong-target
rejection/no wrong delivery/proof unchanged, recovery PASS/restored byte-
exact/connection preserved/no reconnect/hidden placement preserved; Hyprland
visible uinput task, hidden focus unchanged/stolen=no, task parent focus
unchanged, alive/foot alive/rule installed, recovery outer window gone/inner
session lost; Hyprland hidden target-bound task NOT_RUN all trials and
Hyprland recovery `not_applicable`. No production/`src/main.rs`/budget change
(production baseline D140 unchanged); no default-suite test added. Non-claims:
one synthetic QEMU TCG llvmpipe guest, same parent Hyprland 0.57.2, one foot
workload, no browser/Omarchy shell/adapter, not hardware/native; Hyprland
reference includes full desktop compositor stack/private dbus/`hyprctl` foot
dispatch while Pikes is minimal core; p95 n=10=max; documented asymmetries.

**D143 unmodified pinned Omarchy shell bring-up status (test-only,
software-headless):** `2859d84` adds ignored
`tests/omarchy_court.rs::unmodified_omarchy_shell_layer_ipc_menu_worker_recovery`
(run by `./lab/run omarchy-court`) launching the actual unmodified pinned
`/usr/share/omarchy/shell` via `quickshell -n -p /usr/share/omarchy/shell`
against Pikes `--wm --theme` at 320x240 with isolated HOME/XDG/runtime,
`OMARCHY_PATH=/usr/share/omarchy`, and direct
`qs ipc -n -p /usr/share/omarchy/shell call --` (not `omarchy-shell` CLI
because pinned image lacks `socat`). Verified: four startup layers with
usable `0,26,320,214` (bar `1:2` Top anchors=13 req 0x26 zone=26 geom
0,0,320,26 keyboard=0 ns_len=11 `omarchy-bar`; bottom `1:4` Bottom anchors=13
req 0x39 zone=-1 geom 320x39 ns_len=16; background `1:6` Background anchors=15
geom 320x240 ns_len=18; panel `1:8` Top anchors=11 req 399x0 zone=-1 geom
-79,0,399x240 ns_len=21); ping `ok`, 44 plugins, `omarchy.bar`
enabled+active, `omarchy.menu` enabled/known kind `menu`; toggle opens real
Overlay layer `1:10` (layer=3, anchors=15, req 0x0, zone=-1, keyboard=1, geom
0,0,320,240, ns_len=12 `omarchy-menu`) at highest scene stack index 4 kind
overlay, output hash changes (`0x1907840007c5b6ab` → `0xa68f06dce29e521b`, bar
non-bg 5656, full non-bg 29964, distinct colors 538), render checks pass; hide
returns to 4 layers/base scene/baseline hash; reopen works. Worker SIGKILL
with menu open: epoch 1→2, worker PID 124→1871, shell PID 125 unchanged,
accepted/active/connection ids 6/1/1 unchanged, layout/scene match pre-kill,
recovered output epoch 2 byte-exact `diff_pixels=0` with no client commit,
`commits` 44→44, `scene_generation` 46→46, `recovery_recover_us=6412`, post-
recovery ping/hide/reopen/hide ok. Shell log clean of fatal errors; counted
expected warnings: Hyprland signature unset=1, Hyprland IPC errors=6,
`hyprctl` missing=4, DBus unavailable=8, PipeWire=1, network=1, `python3`
missing=25, `inotifywait` missing=1, theme state=1, Qt ABI mismatch=1;
`socat_present=false`, `omarchy_shell_cli_used=false`, descendants reaped,
session quit, `elapsed_ms=2479`. Final `omarchy-court-1798483632` PASS 2/2,
container 4 s, peak 259,010,560 B, oom 0; earlier
`omarchy-court-1798483578` PASS 2/2; `doctor-1798483466`,
`fmt-1798483575`, `clippy-1798483577`, `fmt-1798483620`,
`fmt-1798483629` PASS; default suite `test-1798483713` 422 passed/0 failed/41
ignored. No production code/dependency/budget change. Explicit gaps/non-claims:
not a full Omarchy desktop; `HYPRLAND_INSTANCE_SIGNATURE` unset and `hyprctl`
absent so `Quickshell.Hyprland` monitors/workspaces/toplevels/active-window,
dock, global shortcuts, dispatch and `hyprctl` commands NOT RUN;
`omarchy-shell` CLI not used (no `socat`, direct `qs ipc`); no DBus/PipeWire/
NetworkManager/UPower/PAM/polkit/network/audio/tray, no `python3`/agent
collectors; no physical GPU/DRM/input/seat/login; menu overlay layer/scene/
output observed but full menu item functionality NOT verified; synthetic
keyboard Escape NOT RUN; pinned unmodified Omarchy shell 4.6.3 tree at 320x240
software-headless only.

**D144 external Hyprland IPC adapter + authority state/commands + real-shell IPC
court status (commits `3d77332`, `67da531`, `abae9d3`; software-headless):**
`3d77332` extends `omarchy-state` additively (v=1 unchanged: `session_id`,
`output_name=HEADLESS-1`, `output_width`, `output_height`, `output_scale=1`,
per-window `window_meta=<conn:surf>,<window_id>,<floating>,<fullscreen>`
immediately after each `window=` line with atomic truncation; old adapter
parser ignores additive keys) and adds closed typed ctl commands
`omarchy-focus-window ID`, `omarchy-focus-direction left|right|up|down`,
`omarchy-move-window ID WORKSPACE [follow|nofollow]`,
`omarchy-close-window ID`, `omarchy-toggle-float ID`,
`omarchy-toggle-fullscreen ID` reusing `WmCommand`/`Direction`, shared WM/lock
guard, strict parsing and unknown/non-WM/id-based rejection (`err wm
disabled`/`err locked`/`err unknown window`; `tests/omarchy_commands.rs`).
`67da531` adds standalone std-only external `pikes-compat-hypr`
(`src/bin/pikes-compat-hypr.rs` + pure `src/compat_adapter/hypr_ipc.rs`; no
`pikes::`, I/O/process, Lua or shell execution) serving only the closed
`.socket.sock` queries (`j/status` -> `{"configProvider":"lua"}`,
`j/monitors` single synthetic `HEADLESS-1` from state, `j/workspaces`
active+occupied numeric, `j/clients` deterministic stable
`address:"0x<window_id>"`), closed dispatch mapping (`o.workspaces.focus`,
`hl.dsp.focus` workspace/monitor/window/direction, `hl.dsp.window.set_prop`
no-op/move/close/float/fullscreen, and D183 bounded
`hl.dsp.workspace.toggle_special("<name>")` /
`hl.dsp.window.move({ workspace = "special:<name>", follow, window })`) over
the authority commands, and bounded
`.socket2.sock` events (no initial replay; deterministic ordering; sanitized
titles/classes; `createworkspacev2`/`focusedmon`/`workspacev2`/`closewindow`/
`movewindowv2`/`changefloatingmode`/`windowtitlev2`/`openwindow`/
`activewindowv2` incl. empty focus-clear/`activespecial`/`activespecialv2`
(empty name/id `0` when hidden)/`fullscreen`/`configreloaded`/
`destroyworkspacev2`) with strict request/signature/interval/socket/layout/
queue/log bounds, lock check + authority guard, and explicit rejection of
relative/named workspaces (`special:<name>` only in `toggle_special` and
`window.move`; `hl.dsp.focus` special still rejected), `maximized`,
unknown/extra/duplicate fields, escapes, control chars, multiline Lua
functions, `hl.dsp.layout/global/
exec_cmd`, `alter_zorder/pin/tag/resize/center`, `hl.config/hl.window_rule/
eval`, raw shell/`hyprctl` strings and unknown addresses; default
`tests/hypr_ipc_adapter.rs`. `abae9d3` adds ignored real-shell court
`tests/omarchy_court.rs::unmodified_omarchy_shell_consumes_external_hyprland_ipc_adapter`
(real unmodified pinned shell + `Quickshell.Hyprland`): signature
`pikes-hypr-court`, 5 settled base layers/usable `0,26,320,214` incl dock
`omarchy-dock` and notifications panel Overlay, ping ok/44 plugins,
`warn_hyprland_instance_signature_unset=0`/`warn_hyprland_ipc_errors=0`/
missing-socket warning 0, workspace dispatch/events/byte-exact return, real
window focus/move/float/fullscreen/close/refusals with exact 68,480 px diff,
lock refusal, menu overlay, worker SIGKILL epoch 1->2 with unchanged
shell/adapter PIDs/active connection ids and recovered output `diff_pixels=0`
(commits 86->101 and scene_generation 95->110 advanced; accepted connections
45->47 due transient shell connections), post-recovery requests/ping/menu/
workspace reaction. Final `omarchy-court-1798487378` PASS 3/0 (25.74 s,
container 27 s, peak 290,684,928 B, oom 0); `fmt-1798485355`/
`clippy-1798485360`/`shell-1798485376`/`shell-1798485386`/`test-1798485389`
426/0/41; `fmt-1798486460`/`clippy-1798486462`/`shell-1798486463`/
`test-1798486467` 439/0/41 pre-court; `budget-1798486526` PASS,
`footprint-1798486537` `budget_verdict=yes`; `fmt-1798487375`/
`clippy-1798487377` PASS; final `test-1798487408` 439/0/42. D143 scope remains
distinct (4 layers, `HYPRLAND_INSTANCE_SIGNATURE` unset, no adapter).
Non-claims: `bar_pointer_click=NOT_RUN` at D144 (D147 later applies layer/layer-popup input regions and records real bar middle-click PASS via shell ToplevelManager in `omarchy-court-1798493272`); no `hyprctl` binary/commands; no
`hyprland_global_shortcuts_v1` protocol at D144 (D150 implements bounded `hyprland_global_shortcuts_manager_v1` v1 registration/trigger, `warn_global_shortcut_protocol=0` in all four real-shell leaves of `omarchy-court-1798496608` PASS 5/0, 46 registered shortcuts, default `tests/hyprland_global_shortcuts.rs` 2 tests; D151 combined real-shell+Lua live trigger court `omarchy-court-1798497197` PASS 6/0; authority `zwlr_foreign_toplevel_manager_v1`
v3 D146 has real-shell `ToplevelManager`/ActiveWindow court
`omarchy-court-1798492589` PASS 4/0; D147 applies committed layer/popup
`wl_surface` input regions so the empty-region notifications overlay is
click-through and real bar middle-click closes via shell `ToplevelManager`:
`omarchy-court-1798493272` PASS 4/0, `pointer_focus=1:2`/`bar_key=1:2`,
`close_click=PASS`, panel `1:8`; D148 implements bounded authority
`hyprland_toplevel_mapping_manager_v1` v1 with default 3-test binding coverage
and `warn_hyprland_toplevel_mapping=0` in both unmodified-shell courts
`omarchy-court-1798493913` PASS 4/0; D149 implements bounded authority
`hyprland_focus_grab_manager_v1` v1, default 8-test binding coverage
(`tests/hyprland_focus_grab.rs`) and `warn_hyprland_focus_grab=0` in all three
real-shell leaf summaries of `omarchy-court-1798495397` PASS 5/0, including
real dock-settings-menu outside-click dismissal
(`unmodified_omarchy_shell_focus_grab_dock_menu_outside_click`); D150
implements bounded authority `hyprland_global_shortcuts_manager_v1` v1,
default 2-test coverage (`tests/hyprland_global_shortcuts.rs`), 46 registered
shortcuts and `warn_global_shortcut_protocol=0` in all four real-shell leaves
of `omarchy-court-1798496608` PASS 5/0; D151 combined real-shell+Lua live
 trigger court `omarchy-court-1798497197` PASS 6/0 closes the combined
 live-trigger gap; no physical
claim); no
`startup-cover.sock`; no DBus/PipeWire/NetworkManager/UPower/PAM/polkit/
network/audio/tray, no `python3`/agent collectors; no physical GPU/DRM/input/
seat/login; menu overlay layer/scene/output observed but full menu item
functionality not exercised; no full desktop/drop-in certification.

**M1.4 fail-closed session-lock status (minimal):** the production authority
advertises `ext_session_lock_manager_v1` v1 and implements the v1
`ext_session_lock_v1`/`ext_session_lock_surface_v1` configure/ack/commit
handshake with an authority-owned lock state machine (`Unlocked`/`Engaging`/`Locked`/`Lost`),
per-output committed evidence, an opaque authority secure blank, lock-only
visible scene precedence above all WM/layer/panel content, input isolation
(ordinary focus cleared; lock-only key/modifier/pointer routing; D34 held
release consistent), retained ordinary/layout state for unlock, fail-closed
client-loss policy (never auto-unlock), non-blocking worker fence/retirement
quarantine with stale/duplicate completion rejection, default-fail-closed
trusted-locker identity policy (private trusted-locker socket + SO_PEERCRED
same-uid + configured executable allowlist), and delegated-authenticated
one-shot takeover recovery of a `Lost` lock by a new trusted locker (the
authority delegates real authentication to the trusted locker; the lab
fixture uses a test-only credential file). Default `tests/session_lock.rs`
(13 tests) and `./lab/run lock-court` (4/4: real foot + waybar behind a lock
client, real `pikes lock-client` process SIGKILL, worker
kills/stale/duplicate/saturation, authenticated takeover + quarantine
fence) prove these in the bounded headless software lab. This remains a
**bounded fail-closed lock-state subset only**: no PAM/password/credential
implementation in the authority (delegated to the trusted locker; the test
credential file is fixture-only), no physical input, no seatd/logind/libseat/
VT switching; the guest-local seat broker/virtual-device input in
`docs/contracts.md` §26 (D50) is a **guest-only uinput/evdev seat fixture**
(not a production seat manager, no host/physical device), and no
session-termination command beyond external
process termination, no multi-output evidence and no GPU/DRM/physical
presentation claim. The Omarchy Quickshell lock plugin/PAM flows remain NOT
IMPLEMENTED.

**Accelerated-to-software presenter fallback status (D51, minimal):** the
production authority supports starting with preferred `--presenter
accelerated` (Mesa llvmpipe/surfaceless-EGL software-GL worker, still **not
hardware acceleration**; `--presenter auto` resolves accelerated only when the
non-default `accelerated-gl` feature is compiled, otherwise software) and
falling back once to the software worker on immediate startup/readiness
failure or three consecutive runtime failures without a verified restoration.
The pure deterministic policy lives in `src/core/presenter.rs`; fallback runs
through the existing failure/epoch/output/`Hello` restoration path so accepted
client connections/IDs/PIDs, exact scene pixels, WM/workspace/focus,
layer/panel/exclusive-zone/theme state, callbacks/releases, stale-epoch
rejection and fail-closed authority-owned lock state are preserved; no
automatic re-promotion and no flapping. The accelerated worker now also handles
whole-scene `Scene`/`SceneArena` transactions and the theme background for
byte-exact accelerated/software parity in lock/WM/theme scenes. Covered by 6
default presenter unit tests + 4 default `tests/fallback.rs` tests + 6-scenario
`./lab/run fallback-court` (real foot/waybar; startup/replacement startup,
runtime/recovery, locked/unlock, locked software degradation, lock-engagement
fail-closed) and fresh unchanged `gl-seam` 101-recovery court. Honest limits:
llvmpipe software-GL only (no physical GPU/DRM/scanout/R2/R3), no automatic
re-promotion, guest presenter has no fallback target, and no Hyprland fallback.

**P0 simplified session-supervisor contract status (D60, minimal,
contract-only):** a separate bounded process (`pikes session-supervisor`,
argv0 alias `pikes-session`, pure policy `src/core/session_supervisor.rs`,
IO glue `src/supervisor.rs`) provides authority health/termination reporting,
verified fallback, safe retirement and startup-failure reporting. It is not a
login manager/authentication system/seat/session orchestrator. The first valid
status latches a begun Pikes session; any later authority termination requires
trusted reauthentication (`auth_required`/`reauthentication_required`, exit 3,
no restart/fallback) regardless of cached unlocked state, a lock acquired
between polls, or the startup proof flag. A missed/error probe only updates
observational health (`temporarily_unresponsive` → `degraded`) and never kills
or restarts; only an explicitly configured `--authorized-terminate-unresponsive-ms`
path may terminate a hung authority and still fails closed. One startup
fallback is allowed only with the explicit trusted `--freshly-authenticated-startup`
proof (argv only; env spoof ignored), before any Pikes session has begun, and
after bounded process-group retirement proof (direct child reaped plus `/proc`
pgrp scan; stubborn child/grandchild blocks fallback fail-closed). Production
fallback preserves user HOME/config/data/cache/themes/session services, uses a
fresh session runtime dir and strips stale `WAYLAND_*`/`HYPRLAND_*`/`PIKES_*`/
`DISPLAY` variables (including `WAYLAND_DISPLAY`, never blindly inherited).
Fallback failure fails closed (no rollback/loop). The `./lab/run
session-fallback-court` contracts (7/7, artifacts
`lab/artifacts/session-fallback-court-*`) are **labeled POSIX sh fixture
contract tests** using `lab/session-supervisor-fixture.sh`; **real Hyprland
execution is NOT RUN** (pinned snapshot has `extra/hyprland 0.57.2-5` in the
sync database, not installed in the image; dependency closure absent and the
unprivileged `--cap-drop=ALL` container has no `/dev/dri`, `/dev/input`,
`/run/seatd.sock`, logind/VT/DRM master/host seat). This is not a full Hyprland
compatibility layer/emulator, not a real Hyprland drop-in session, no login/PAM
implementation and no host/login configuration change; the existing Hyprland
login option is preserved untouched (documented handoff contract only). The
real Hyprland fallback execution gate remains OPEN; Pikes positioning uses the
razor-thin Rust-native crash-resilient compositor-core target with drop-in
compatibility, replaceable rendering and deterministic recovery, acknowledging
Arcan's 2017 Crash-Resilient Wayland Compositing prior art (`docs/upstreams.md`).

**M1.5 native adapter + real Quickshell slice status (minimal):** the pinned
Arch snapshot contains real `quickshell 0.3.2-1`, now added to the pinned lab
image (`m1.5-quickshell`, 358 packages, no Python). A Pikes-authored minimal
QML slice (`lab/omarchy-slice/shell.qml`) runs in a real unmodified Quickshell
process on the headless software output as a top layer-shell panel
(`namespace=pikes-omarchy-slice`, 24 px exclusive zone, theme-colored from the
pinned tokyo-night `colors.toml` three-key parser). A separate
production-neutral native adapter process (`pikes omarchy-adapter`, newline
JSON state/event protocol) reads a bounded authority `omarchy-state` snapshot
and submits only typed `omarchy-workspace N` / `omarchy-focus next|prev` ctl
commands (rejected while locked or without `--wm`); the authority now also
exposes bounded `title`/`app_id` display labels and `theme_foreground`/
`theme_accent`. `./lab/run omarchy-court` (1/1, artifacts
`lab/artifacts/omarchy-court-*`) runs real Quickshell + adapter + two real
unmodified `foot` terminals + a real lock fixture, verifies themed panel pixel
bands, workspace/focus switching (including a synthetic pointer click on the
Quickshell QML workspace block driving QML `MouseArea` -> `execDetached` ->
adapter -> authority), workspace-2 root theme, PTY typing, and byte-exact
desktop/lock restoration across idle, active `restore_pause`, locked worker
SIGKILL and unlock with unchanged Quickshell/adapter/foot PIDs and all Wayland
connection ids. This M1.5 slice is still **only the bounded adapter subset and
one Pikes-authored QML slice**: the fixture `shell/shell.qml`, plugins, plugin
manifest registry, `omarchy-shell` Unix-socket IPC (`ping`/`applyTheme`/bar
widgets/etc.), general `Quickshell.Hyprland`/Hyprland IPC/`hyprctl`/Lua
dispatch compatibility, lock plugin/PAM flows, theme assets/live apply,
portals/notifications/tray/clipboard-plugin/IME, multi-output, and physical
GPU/input/seatd/logind/VT remain `NOT IMPLEMENTED`/unverified (bounded
`ext-idle-notify-v1` v2 idle timing/lock-screen activity and standard
`zwp_idle_inhibit_manager_v1` v1 surface-bound idle inhibition are implemented
per D154/D233 within their own protocol scopes, and D234 adds native
authority window-rule `idle_inhibit` (`always`/`focus`/`fullscreen`) window
inhibitors sharing the same suppression/fresh-re-arm semantics; logind/PAM
inhibitor, sleep
and lock-authentication integration remain **Missing** and
environment-blocked, and native idle notification is not logind/PAM
compatibility) (lean selection
mediation D121/D124–D127 is tested separately with deterministic clients and
real pinned `wl-clipboard 2.3.0` in isolated Pikes container/guest sessions;
D184 executes the stock `omarchy.clipboard` plugin fresh-history text path in
the unmodified pinned shell (`omarchy-court-1798546757` PASS 9/0), while image/
sweep/persist paths and the differential behavioral gate remain OPEN).
D143 later adds bounded real unmodified-shell 4-layer bring-up and D144 adds
the separate external closed Hyprland IPC adapter/real-shell 5-layer court
(`omarchy-court-1798487378`: `Quickshell.Hyprland` connected via closed
`j/status`/`j/monitors`/`j/workspaces`/`j/clients`, closed dispatch mapping and
bounded `.socket2.sock` events; D155 adds a bounded external multi-call `hyprctl` shim (closed local/forwarded subset only, no general `hyprctl`), focus-
grab/global-shortcut protocols, `startup-cover.sock`,
DBus/PipeWire/services or full menu-item functionality; D146 adds bounded
`zwlr_foreign_toplevel_manager_v1` v3 and D148 adds bounded
`hyprland_toplevel_mapping_manager_v1` v1 with warning=0 in both real-shell
courts `omarchy-court-1798493913`; D149 adds bounded `hyprland_focus_grab_v1`
v1 with `warn_hyprland_focus_grab=0` in all real-shell leaves of
`omarchy-court-1798495397` PASS 5/0, including real dock-settings-menu
outside-click dismissal via `cleared`; D150 adds bounded
`hyprland_global_shortcuts_v1` v1 registration/typed global bindings with
`warn_global_shortcut_protocol=0` in all real-shell leaves of
`omarchy-court-1798496608` PASS 5/0 and Lua adapter global classification
`records=140 native=44 aliases=58 globals=38 skipped=112` removing
`global:51`). A real Quickshell
package warning (built against Qt 6.12.0, snapshot Qt 6.12.1) was observed and
is non-fatal in the slice court. Gate G4 remains open for real Omarchy shell
integration.

| Capability | Evidence in Pikes checkout | True limits |
|---|---|---|
| Core Wayland protocol | `src/session/mod.rs` (`CompositorState`, `ShmState`); `src/session/wayland.rs` (`wl_compositor`/`wl_surface`, `wl_shm`, M1 synthetic `wl_seat` v5 + `wl_keyboard`/`wl_pointer`, D121/D124 conditional `wl_data_device_manager` v3 + `zwp_primary_selection_device_manager_v1` v1 + trusted `zwlr_data_control_manager_v1` v2/`ext_data_control_manager_v1` v1 lean selection mediation with `src/session/selection.rs`, expanded basic-US static keymap, M1.5 bounded toplevel title/app_id labels); `src/core/input.rs` (pure focus/serials, scoped focus-enter clipboard grants); real unmodified `foot 1.29.0-2` court (`tests/app_terminal.rs`); M1.2 opt-in tile configures/visibility; M1.5 real `quickshell 0.3.2-1` slice court (`tests/omarchy_court.rs`, custom QML slice only) | M1/M1.1 add only synthetic headless `wl_seat` v5 keyboard/pointer (pointer+keyboard capabilities, no touch), static basic-US keymap subset, and (D121/D124–D126) lean serial-authorized selection ownership/focus-scoped offers/empty-selection state/fd forwarding with primary selection, lock cancellation/no disclosure, fresh-session isolation, bounded sources/devices/mimes/offers and clean DnD rejection (`start_drag` no-op; no DnD, no payload storage, no history/sync/AI; privileged data-control omitted by default behind `--trusted-data-control` `SO_PEERCRED`+`/proc/<pid>/exe` allowlist; real pinned `wl-clipboard 2.3.0` utility court in container/guest, stock Omarchy plugin/Quickshell shell untested); M1.2 adds no globals, only opt-in `--wm` tile-size/`activated` toplevel configures on the existing xdg-shell path; M1.3 adds only `zwlr_layer_shell_v1` v4 (minimal panel subset; D138 adds bounded layer-rooted `get_popup` popups, §48) and `zxdg_output_manager_v1` v3; M1.4 adds only the bounded fail-closed `ext-session-lock-v1` subset; M1.5 adds no Wayland globals, only bounded title/app_id display tracking and a separate native adapter process; D109–D112/D121–D122 add minimal xdg-shell v3 popups/positioners, wl_subsurface, xdg window geometry and minimal server-side xdg-decoration negotiation (existing compositor border ring only, no titlebar/toolkit; pinned Hyprland 0.57.2 reference-probed) over one authority surface hierarchy (IPC v6 scene src/clip); no physical input/hotplug, full XKB layout database, full desktop menu/decoration toolkit or cursor rendering; no SSD/toolkit, full layer-shell beyond the D138 `get_popup` subset, IME, idle, screencopy, portals, Xwayland; real apps tested are foot, waybar, a Pikes-authored Quickshell QML slice, and (D143/D144 bounded bring-up) the unmodified pinned Omarchy shell tree with the external closed Hyprland IPC adapter subset (§54); full stock shell/menu-item functionality is not claimed. |
| `wl_output` global | `src/session/mod.rs:1259-1279` (`HEADLESS-1`, `wl_output` global at `1268`, scale `Integer(1)` at `1276`); `src/core/mod.rs:10-12` (`OUTPUT_WIDTH=320`, `OUTPUT_HEIGHT=240`) | One fixed headless output only; no hotplug, topology, rotation, fractional/hiDPI scale, or per-output state. |
| Minimal xdg-shell subset (`xdg_wm_base` v3 global, D109–D112, D121–D122) | `src/session/wayland.rs`; `src/session/mod.rs`; `src/session/surface.rs`; `src/session/selection.rs`; `src/core/surface.rs` | Toplevel configures/acks, tile-size/`activated`/fullscreen/tiled v2 states, unmap/remap; minimal xdg_popup/positioner v3 subset (anchor/gravity/offset, deterministic flip/slide/resize constraints, configure/ack, grab pointer capture/outside-click/Escape/parent-unmap dismissal, nested chains, popup_done, v3 reposition, reactive reconstrain, topmost-destroy check, serial-validated grab), `set_window_geometry` separating visible bounds from buffer/shadows, `wl_subcompositor`/`wl_subsurface` sync/desync/position/stacking/clipping/input, and minimal server-side `zxdg_decoration_manager_v1` negotiation (always `server_side`; existing border ring only, no titlebar/content inset/toolkit; `set_mode`/`unset_mode` answer `server_side` with xdg-configure ordering per §41), plus lean clipboard/primary selection mediation in `src/session/selection.rs` (§40). Still omitted: pointer-driven interactive move/resize (D185 adds bounded keyboard relative resize of tiled dwindle split ratios through authority configures, §87; floating/fullscreen/maximized and mouse drag remain unchanged), maximize state `1`, full state handling, full desktop menu framework, dynamic parent-size reflow, layer-shell popups beyond the D138 `get_popup` subset, SSD/titlebars/toolkit. Default input focus is the M1 synthetic deterministic policy; opt-in `--wm` sends dwindle tile-size + tiled-edge `5 6 7 8` (v2 clients)/`activated`/`fullscreen` configures over the serial/ack path, with normative initial-configure ack enforcement (`unconfigured_buffer`) and monotonic ack serial validation (`invalid_serial`, multiple configures, destroy-before-ack cleanup). D45 separates null-buffer unmap (presentation/WM removal, per-mapping configure-state reset, connection/protocol identity kept, remap requires a fresh bufferless initial commit + configure + ack) from protocol destroy/disconnect (identity/resources retired); roleless surfaces are not destroyed by a null commit. Pikes omits maximize state `1` and keeps initial `0 0 []` (documented deviations); deviations/limits are in `docs/contracts.md` §39. |
| Persistent authority + replaceable software SHM worker + snapshot restore | `src/session/mod.rs:444-503` (worker spawn), `:872-945` (snapshot copy/seal), `:1008-1047` (worker retire/stall handling), `src/backend/worker.rs`, `src/backend/gles_worker.rs`, `src/output.rs`, `src/core/presenter.rs` (neutral presenter/fallback policy), D51 `fallback-court`, M1.5 `src/omarchy.rs` adapter + `tests/omarchy_court.rs`; fixtures in `tests/integration.rs`, `tests/faults.rs`, `tests/hostile.rs`, `tests/fallback.rs`, `tests/fallback_court.rs`; M1.2 opt-in WM state in `src/core/wm.rs`, M1.3 layer state in `src/core/layer.rs` and their courts | Headless software XRGB8888 only; no GPU/DRM backend, no full shell/desktop or broad WM/Hyprland/Quickshell integration; accelerated presenter is llvmpipe software-GL only with bounded one-way fallback to software, no hardware acceleration or automatic re-promotion. M1.2 adds only opt-in (`--wm`) deterministic dwindle tiling/focus/workspace management with minimal closed gaps/focus-border config; M1.3 adds only the bounded layer-shell panel subset and three-color theme/root background; M1.4 adds bounded fail-closed lock; M1.5 adds bounded title/app_id labels, foreground/accent status fields, and the closed native adapter state/focus/workspace subset (no scene/lock/epoch ownership in the adapter, no arbitrary command execution); D45 adds explicit authority scene order end-to-end, unchanged-layer import reuse and damage-limited recomposition. Internal control is `ctl.sock` and worker IPC, not Omarchy’s `omarchy-shell`/Hyprland sockets; D144 adds a separate external `pikes-compat-hypr` process serving only the closed Hyprland IPC subset (§54), while the authority still links no Hyprland IPC/JSON/Lua/shell engine. |

At the M0 audit a source grep inside the lab for `wl_seat`, `wp_fractional`, `zwlr_layer`, `ext_session_lock`, `ext_idle`, `screencopy`, `foreign_toplevel`, `wl_data_device`, `text_input`, `zwp_`, `zwlr_`, `xwayland`, `xdg_output`, `hyprctl`, `quickshell`, `layer_shell`, and `subcompositor` over `/pikes/src` returned no matches. M1 now adds only `wl_seat` v5 with `wl_keyboard`/`wl_pointer` (synthetic headless, no touch), and M1.1 adds only a minimal `wl_data_device_manager` v3 object graph (no clipboard/DnD transfer), an expanded basic-US static keymap and toplevel-only scene role handling. M1.2 adds no new Wayland globals; it adds only opt-in `--wm` authority-owned layout/focus/workspace policy and tile-size/`activated` configures on the existing xdg-shell path. M1.3 adds only `zwlr_layer_shell_v1` v4 (minimal panel subset), `wl_output` companion `zxdg_output_manager_v1` v3 and direct `smithay` reexports of wlr layer-shell server types. M1.4 adds only `ext-session-lock-v1` v1 (pinned wayland-protocols staging XML, bounded fail-closed subset in §25; no auth/PAM UI, no physical input, no seatd/logind/libseat/VT or production seat manager); the §26 guest-local seat broker/virtual-device input is a **guest-only uinput/evdev seat fixture** (D50) inside the disposable QEMU guest, not a production seat manager or host/physical device; D109–D112 add minimal `xdg_wm_base` v3 popups/positioners, `wl_subcompositor`/`wl_subsurface`, xdg window geometry and decoration negotiation; D121–D122 update decoration to minimal server-side border-ring negotiation (no titlebar/toolkit) and add lean `wl_data_device_manager` v3 + `zwp_primary_selection_device_manager_v1` v1 clipboard/primary selection mediation over existing fds (no payload storage/history/sync/AI, no DnD); D124–D127 add real pinned `wl-clipboard 2.3.0` container/guest utility tests, conditional trusted `zwlr_data_control_manager_v1` v2/`ext_data_control_manager_v1` v1 behind an explicit executable allowlist, scoped keyboard focus-enter grants, explicit empty-selection state and bounded offer lifetime (stock Omarchy clipboard plugin/Quickshell shell untested); not full desktop/toolkit behavior; no layer-shell popups beyond the D138 `get_popup` subset, no IME/input-method/v5, output selection/removal/`closed`, Quickshell/Hyprland, GTK shell or full theme engine. D146 adds only bounded `zwlr_foreign_toplevel_manager_v1` v3 (authority-level handles/controls per `docs/contracts.md` §56; real unmodified-shell `ActiveWindow`/`ToplevelManager` court `omarchy-court-1798492589` PASS 4/0 at software-headless 320x240 tracks title/app_id/active focus/close/hide and worker epoch 1→2; D147 applies committed layer/layer-popup `wl_surface` input regions per `docs/contracts.md` §57, making the empty-region notifications overlay click-through so real bar middle-click closes via shell `ToplevelManager` in `omarchy-court-1798493272` PASS 4/0 with `pointer_focus=1:2`/`bar_key=1:2`, panel `1:8`, `close_click=PASS`; D153 extends the same bounded hit-testing to toplevels/xdg popups/subsurfaces with deterministic fixtures; post-commit existing real-app/shell/browser courts PASS `real-apps-court-1798502290` 2/0, `omarchy-court-1798502297` 6/0, `browser-court-1798502374` 1/0; D158 makes more than 64 positive ordered input-region operations fail closed click-through with explicit overflow (never truncating a 65th subtract into an over-inclusive region), bounds each `wl_region` at 65 positive ops in custom dispatch with status `input region overflow: fail-closed`, and validates with `tests/input_region.rs` 10/0, a target-bound `tests/agent_input.rs` regression, full `test-1798509079` 556/0/46, `real-apps-court-1798509224` 2/0 and omarchy rerun `omarchy-court-1798509371` 7/0 after initial transient `omarchy-court-1798509232` 5/2 connection-count failures (see `docs/contracts.md` §67); software-headless synthetic, no physical claim). D148 adds only bounded `hyprland_toplevel_mapping_manager_v1` v1 (same-connection active wlr foreign handles map to authority `0x<window_id>`; 16/4 managers, 64 handles/manager; `ext_foreign_toplevel_list_v1` is not advertised so ext request fails closed; per `docs/contracts.md` §58; default `tests/hyprland_mapping.rs` 3 tests and `warn_hyprland_toplevel_mapping=0` in both real unmodified-shell courts of `omarchy-court-1798493913` PASS 4/0; D149 adds only bounded `hyprland_focus_grab_manager_v1` v1 per `docs/contracts.md` §59: 16/4 managers, 32 global/8 conn/4 per-manager grabs, 32 pending+committed surface whitelist per grab limited to same-connection live `wl_surface` keys, empty/non-empty commit activation/deactivation, single global active grab with `cleared` to the previous owner, grab destroy deactivates without `cleared`, manager destroy keeps grab objects valid, surface destroy/unmap removal with keyboard target switch, lock clears active grabs and blocks activation, keyboard precedence lock > active grab target > existing focus, pointer outside-whitelist button press clears grab and consumes the press (motion does not), whitelist surfaces same surface only; default `tests/hyprland_focus_grab.rs` 8 tests and all three real-shell leaf summaries report `warn_hyprland_focus_grab=0` in `omarchy-court-1798495397` PASS 5/0 including real dock-settings-menu outside-click dismissal; `hyprland_global_shortcuts_v1` now has the bounded D150 registration/trigger subset with `warn_global_shortcut_protocol=0` in all four real-shell leaves of `omarchy-court-1798496608` PASS 5/0 and 46 registered shortcuts; D151 combined real-shell+Lua live trigger court `omarchy-court-1798497197` PASS 6/0; not general dispatch/Lua). D154 adds only bounded authority `ext-idle-notify-v1` v2 idle notification semantics (no presence sensor, no physical/PAM/screensaver/lock-process claim); D233 later adds bounded standard `zwp_idle_inhibit_manager_v1` v1 surface-bound idle inhibition (§129), while logind/PAM inhibitor, sleep and lock-authentication integration remain Missing and environment-blocked. All other listed protocol names remain unimplemented/absent. Nothing below is marked implemented unless it is in the table above or `docs/contracts.md` §17/§20/§21/§23/§25/§26/§39/§63; D155 adds only the bounded external `hyprctl` multi-call CLI shim in §64.

## 1. Session, launch, config, bindings, theme, workspace and monitor controls

| Capability | Source path:line | Observed fact | Pikes M0 status | How it would be tested later |
|---|---|---|---|---|
| Session entry / login / environment import | `default/wayland-sessions/omarchy.desktop:1-6`; `default/uwsm/env.d/10-omarchy:3-9`; `default/uwsm/default:1-36` | Desktop entry runs `uwsm start -g -1 -e -D Hyprland hyprland.desktop`. UWSM env.d sources `/usr/share/omarchy/default/bash/env-bootstrap` and `default/uwsm/default` (with `OMARCHY_PATH` fallback); it exports `TERMINAL`, `EDITOR`, `HYPRLAND_NO_RT=1`, hardware/cache variables. | `NOT IMPLEMENTED` | Disposable-session contract test with stub `uwsm`/`hyprland.desktop`; assert environment and ordering are imported without using the host session. |
| Hyprland config/module bootstrap | `config/hypr/hyprland.lua:4,17,22-29`; `default/hypr/omarchy.lua:3-37`; `default/hypr/bootstrap.lua:31-39`; `default/hypr/paths.lua:17-22` | User config calls `dofile($OMARCHY_PATH/default/hypr/bootstrap.lua)`, requires `default.hypr.omarchy`, then loads user modules (`hypr.monitors/input/bindings/looknfeel/autostart`). Defaults load autostart, wide-gamut, monitors, monitor-workspaces, bindings, envs, looknfeel, qconsole, input, windows, pop, dictation, theme overrides and software-rendering. Bootstrap prepends `~/.local/state`, `~/.config`, and `$OMARCHY_PATH` Lua paths. | `NOT IMPLEMENTED` | Static config/module-graph contract test; later a Pikes config adapter test with the pinned checkout mounted read-only; no host Hyprland. |
| Compositor autostart and shell supervision | `default/hypr/autostart.lua:1-23`; `bin/omarchy-launch-shell:27-33,51-60,96-99`; `docs/omarchy-shell.md:5-10`; `shell/services/BackgroundIntro.qml:17,95` | `hyprland.start` hook runs `dbus-update-activation-environment --systemd --all`, `omarchy-launch-shell`, provisioning, power-profile init, software-rendering, and `omarchy-hyprland-monitor-watch`. Launcher runs `quickshell -n -p $OMARCHY_PATH/shell` under `systemd-cat`, probes `hyprctl -j monitors` before relaunch, and starts `shell/startup-cover.qml`. | `NOT IMPLEMENTED` | Stub-launch contract test in the bounded lab; later a real headless/nested session gate; no fallback to the live desktop. |
| Environment for Wayland/GTK/Qt/XWayland | `default/hypr/envs.lua:8-28,41-49`; `default/environment.d/10-omarchy-fcitx.conf:1-4`; `default/uwsm/default:13-18` | Sets cursor sizes, `GDK_BACKEND=wayland,x11,*`, `QT_QPA_PLATFORM=wayland;xcb`, `QT_QPA_PLATFORMTHEME`, `MOZ_ENABLE_WAYLAND`, Electron/Ozone hints, `XDG_SESSION_TYPE=wayland`, `XDG_CURRENT_DESKTOP=Hyprland`, `XDG_SESSION_DESKTOP=Hyprland`, `XCOMPOSEFILE`, `OMARCHY_PATH`, `PATH`; sets `xwayland.force_zero_scaling=true`; Fcitx env sets `INPUT_METHOD`, `QT_IM_MODULE`, `XMODIFIERS`, `SDL_IM_MODULE`. | `NOT IMPLEMENTED` | Env-import contract test; later login-session integration with environment snapshot assertions. |
| Bindings / keybindings / config controls | `config/hypr/bindings.lua:1-28`; `default/hypr/bindings/tiling.lua:3-117`; `default/hypr/bindings/utilities.lua:51-60,91-112`; `default/hypr/bindings/clipboard.lua:46-51`; `default/hypr/bindings/input-method.lua:17-29`; `bin/omarchy-bar:324,429,461,492`; `bin/omarchy-menu-keybindings:425,715,799,813,833,848-855` | Bindings use `o.bind`/`o.rebind` Lua helpers for window, tiling, workspace, monitor, scaling, media, capture, clipboard, input-method and utility actions. The keybindings menu reads `hyprctl binds`, `--batch`, `getoption`, and dispatches Lua/legacy dispatchers. `omarchy-bar` drives the shell with `omarchy-shell shell putBarWidget/moveBarWidget/setBarWidget/use`. | `PARTIAL` (opt-in `--wm` has a fixed closed shortcut set including ten-workspace/directional/float/fullscreen/close plus validated native/alias/global records from the external real-Lua adapter; D193 installed `records=230 native=84 aliases=95 globals=51 skipped=22` (D227 current truth is `records=232 native=86 aliases=95 globals=51 skipped=20` with exact stock `{mouse=true}` `window.drag()`/`window.resize()` native and interactive floating drag/resize; tiled refusal bounded) including the pinned callback aliases, executes bounded persistent callbacks/timers/live window queries/tag derivation and closed `send_key_state` universal clipboard actions; D195 adds protocol v4 `hello 4` closed `symbol universal_paste <id>`/staged `action universal_paste <alias>` and closes `hyprctl dispatch o.universal_paste` routing through the installed callback alias (`omarchy-adapter-action universal_paste`); `hl.on` events, workspace modes, runtime `hl.config`, remaining window-rule expression/pin/idle/titlebar effects (D196 closes the bounded authority placement/tag slice; D201 closes opacity/opaque rules and stock transparency toggle), arbitrary Hyprland dispatch/mousebinds remain deferred) | Static binding-config contract test; real input-fixture dispatch: `lua-adapter-court-1798569152` PASS, `usability-court-1798569159`/`-1798569169` universal clipboard + lock/adapter-loss/timeout/runtime robustness, `working-day-court-1798569180`/`-1798569196` universal clipboard; `docs/contracts.md` §94. |
| Theme pipeline and shell defaults | `bin/omarchy-theme-set:527-538`; `shell/shell.qml:2047-2066`; `config/omarchy/shell.json:1-92`; `default/themed/shell.toml.tpl`; `themes/*/colors.toml` (24 themes, 0 non-`colors.toml` files) | `omarchy-theme-set` base64-encodes `colors.toml` and optional `shell.toml` and calls `omarchy-shell shell applyTheme`; `shell.qml` accepts `applyTheme(colorsB64, shellB64)`. Default `shell.json` has `idle.screensaver=150`, `idle.lock=300`, and a full bar layout. Theme fixture contains only `colors.toml`; theme `shell.toml` and asset files are missing from the sparse checkout. | `NOT IMPLEMENTED` as full pipeline (`PARTIAL` M1.3: bounded three-key `background/foreground/accent` read from a pinned `colors.toml` for authority `--theme` root background + static waybar config; M1.5 exposes all three colors in authority status/`omarchy-state` and the real Quickshell QML slice colors its panel from them; still no `applyTheme` IPC, shell.toml, live theme switch, assets, font/icon/theme database or arbitrary shell evaluation) | Theme-apply IPC contract test and deterministic palette snapshot test; record missing theme assets as `OUT OF SCOPE/UNVERIFIED` until a full fixture is approved. |
| Workspace and monitor controls | `config/hypr/monitors.lua:1-9,18-37`; `default/hypr/bindings/tiling.lua:24-50,109-111`; `default/hypr/workspace-modes.lua:1-19,48-58`; `bin/omarchy-hyprland-workspace-layout-current:8-10`; `bin/omarchy-hyprland-monitor-scaling:109`; `bin/omarchy-hyprland-monitor-watch:22,298-343`; `shell/plugins/bar/widgets/Workspaces.qml:22,70,85,103,183,198-210`; `shell/plugins/bar/Bar.qml:807-810` | Monitors are configured through `hyprctl eval "hl.monitor({...})"` and persisted state; `omarchy-hyprland-monitor-watch` subscribes to `.socket2.sock` for `monitoradded*`, `monitorremoved*`, `configreloaded`. Workspaces are per-monitor (1–10); floating workspace mode is emulated with window tags and Lua; the bar reads `Hyprland.monitors/workspaces` and dispatches focus. Pikes has one fixed output; M1.2/D88 adds opt-in ten-workspace dwindle tiling plus minimal closed gaps/border config and minimal per-window floating/fullscreen on that single output, with no monitor configuration, per-workspace floating mode, tags or bar state. D183 adds bounded named special workspaces (scratchpad/qconsole, max 8, 32-byte names) with per-special tree/layout/focus, toggle/move-follow-false, auto-hide when emptied, worker recovery and lock isolation (`SUPER+S`, `SUPER+ALT+S`, `SUPER+code:49`); D190 composes the underlying normal workspace beneath an active special dimmed by pinned `decoration.dim_special=0.6` (`qconsole.lua:35-39`, per-layer alpha 153) with active special windows undimmed above, applies the pinned `special:qconsole` panel geometry/no-border/gaps rule (`qconsole.lua:7,13,56-65,112-118`), keeps actual focus/input on the special workspace, and preserves empty toggle/hide focus restore/Quickshell events/recovery/lock (`docs/contracts.md` §91; paired Hyprland reference probe SKIP/BLOCKED, no authorized image build). | `PARTIAL` (fixed ten workspaces/dwindle + minimal float/fullscreen + D183 bounded named special overlays only under `--wm`) | Multi-output/hotplug fixture using headless outputs in the lab; workspace/tiling state tests against Pikes scene; verify no host display access. |
| XWayland | `default/hypr/windows.lua:5-16`; `default/hypr/envs.lua:41-44`; `config/hypr/monitors.lua:21-23`; `default/hypr/monitor-settings.lua:93-96`; `default/uwsm/default:13-16`; `default/splash/sway.conf:22` | Default window rule targets XWayland empty class/title; `xwayland { force_zero_scaling = true }`; comments document `GDK_SCALE`/XWayland whole-number scaling; UWSM mentions XWayland busy game for `HYPRLAND_NO_RT`; splash Sway config disables XWayland (splash only). | `NOT IMPLEMENTED` | Only if XWayland is added: run an X11 fixture under the bounded lab and verify mapping, scaling and rules; otherwise `NOT RUN`. |

## 2. Hyprland control plane and IPC

Fixture-wide text search observed 706 `hyprctl` matching lines across 233 files in the sparse tree (includes docs/manual/tests/default/config/shell/bin). The concrete integration uses below are the load-bearing ones.

| Capability | Source path:line | Observed fact | Pikes M0 status | How it would be tested later |
|---|---|---|---|---|
| `hyprctl` query subcommands (D202 closes `layers -j`/`instances -j`/`plugin list -j`/`--instance`/extended boolean getoptions; D203 closes plain `configerrors`) | `shell/plugins/bar/Bar.qml:807-810`; `shell/plugins/bar/widgets/KeyboardLayout.qml:134`; `bin/omarchy-monitor-state:8`; `bin/omarchy-hyprland-session-locked:14`; `bin/omarchy-capture-region:46,53,58,67,128,162,368`; `bin/omarchy-launch-or-focus:12`; `bin/omarchy-runs-browser:10`; `bin/omarchy-hyprland-workspace-layout-toggle:23`; `bin/omarchy-hyprland-workspace-layout-current:8,10`; `bin/omarchy-menu-keybindings:425,715,737`; `bin/omarchy-debug-idle:42,50`; `bin/omarchy-tray-context-menu:77`; `bin/omarchy-windows-vm:1465`; `test/shell.d/base-test.sh:93`; `test/headless:135,144-157` | Observed invocations: `monitors`, `-j monitors`, `monitors all`, `clients -j`, `workspaces -j`, `activeworkspace -j`, `activewindow -j`, `devices`, `binds`, `-j binds`, `layers -j`, `instances -j`, `cursorpos`, `cursorpos -j`, `getoption`, and `--batch` combinations. Tests use `hyprctl -j monitors` as the compositor liveness probe and `hyprctl output create headless HEADLESS-1` / `hyprctl output remove` for isolation. | **PARTIAL closed external subset (D144/D155/D191/D202)** — external `pikes-compat-hypr` serves `.socket.sock` queries `j/status`/`j/monitors`/`j/workspaces`/`j/clients`/`j/activewindow`/`j/activeworkspace`/`j/layers`/`j/instances`/`j/cursorpos`/`cursorpos` and bounded events; D155/D191/D202 add multi-call `hyprctl` mode forwarding closed `-j status|monitors|workspaces|clients|activewindow|activeworkspace|layers|instances` and `cursorpos [-j]` (strict response validation), closed local `-j getoption`/`--batch` (six existing + four D202 boolean options with pinned dotted aliases, all truthful), `plugin list -j` `[]`, bounded `--instance <name>`/`0` current-instance matching, synthetic `-j devices`, and `dispatch <expr>`; D202 `j/layers` uses nested monitor/levels shape from authority `LayerRegistry` (mapped only, namespace/pid:0/x/y/w/h/monitor/monitorName/mapped/onscreen/order) and `j/instances` returns the single truthful authority pid/wl_socket/session-time + adapter signature entry; D203 adds exact plain `configerrors` (empty stdout exit 0 on clean install, one bounded `config error: <code>` line on last rejected reload/install, no raw config/secrets, `-j`/extra args rejected) backed by authority last-outcome state; other query subcommands (`monitors all`, `binds`, `getprop` outside closed opacity subset, `output create/remove`, plain `activewindow`/`activeworkspace`, other plain-text forms) remain explicitly rejected/absent in the pinned image | Default `tests/hypr_ipc_adapter.rs` 11 tests and `pikes-compat-hypr` unit 27/0; D202 adds real layer-client/instances/plugin/options forwarding (`working-day-court-1798583736`/`-1798584015`), D203 adds `hyprctl_reload_and_configerrors_forward_typed_transaction` and real-shell `hyprctl_reload`/`configerrors` proof (`working-day-court-1798585952`/`-1798585991`, 28/12/6/0 across 46; `lua-adapter-court-1798585357` PASS 3/0 with real Lua 5.5.1 + real pinned shim, clean/rejected `configerrors`, last-known-good, locked/worker-recovery isolation); `omarchy-court-1798586019` 9/0 observes `warn_hyprctl_missing=0`; `docs/contracts.md` §64/§92/§103/§104/D155/D191/D202/D203. |
| `hyprctl` mutating subcommands | `shell/plugins/dock/DockWindow.qml:268`; `shell/plugins/bar/widgets/Workspaces.qml:183`; `shell/plugins/services/nightlight/Service.qml:52,54,60`; `bin/omarchy-restart-shell:174`; `bin/omarchy-restart-hyprctl:45`; `bin/omarchy-system-lock:11,42`; `bin/omarchy-toggle-input-device:48`; `bin/omarchy-locale-session:68`; `bin/omarchy-capture-region:274`; `bin/omarchy-hyprland-monitor-scaling:109`, `bin/omarchy-hyprland-monitor-rotate:91`, `bin/omarchy-hyprland-monitor-resolution:100`, `bin/omarchy-hyprland-monitor-layout:124`, `bin/omarchy-hyprland-monitor-clamshell:247`; `bin/omarchy-hyprland-window-close-all:28`; `bin/omarchy-upgrade-to-quattro:1235-1237` | Observed `hyprctl dispatch` (Lua `hl.dsp.*`, `focuswindow`, `workspace`, `exec`, `sendshortcut`, `o.workspaces.focus`), `hyprctl eval` (Lua `hl.monitor`, `hl.env`, `hl.device`, `hl.config`, `hl.window_rule`), `hyprctl keyword` fallback (`cursor:invisible false`), `hyprctl switchxkblayout all 0`, `hyprctl hyprsunset temperature/identity`, `hyprctl reload`, and instance-qualified calls (`hyprctl "${instance[@]}" ...`). | **PARTIAL closed external dispatch subset (D144/D155)** — external `pikes-compat-hypr` maps only `o.workspaces.focus`, `hl.dsp.focus` workspace/monitor/window/direction, `hl.dsp.window.set_prop(no_anim)` no-op/move/close/float/fullscreen, D201 `set_prop opaque true/false/toggle` -> `omarchy-set-window-opaque` and closed address-only `getprop opacity` or `opacity_inactive`, D194 `hl.dsp.window.fullscreen_state`/legacy `fullscreenstate`/focused relative `hl.dsp.window.resize` and D195 exact `o.universal_paste` -> `omarchy-adapter-action universal_paste` to typed authority commands; D155 multi-call `hyprctl dispatch <expr>` forwards the same closed mapping (nonzero on adapter error/lock/authority refusal); D203 closes `hyprctl reload` (and D202 `--instance 0`/matching) as a bounded single-flight authority/Lua-adapter transaction with closed `reload <token>`/`reload_ok`/`reload_error <reason>`, 4000 ms deadline, atomic candidate swap, last-known-good retention, old timer/callback cancellation, once-only `config.reloaded`, lock reject/isolation and worker-recovery/disconnect cancellation, plus truthful plain `configerrors`; `hyprsunset ...` is explicitly rejected nonzero with no stdout, and `keyword`/`setcursor`/`eval`/`switchxkblayout`/arbitrary Lua or shell execution remain rejected/absent. | Default `tests/hypr_ipc_adapter.rs` 11 tests (shim dispatch success/refusal/lock/authority unavailable, D194 fullscreen_state/resize, D195 closed `o.universal_paste` mapping, D201 getprop/set_prop, D202 layers/instances/plugin/options, D203 typed reload/configerrors forwarding, raw socket dispatch/events) and real-shell court `omarchy-court-1798586019` PASS 9/0 (`warn_hyprctl_missing=0`); D203 adds real pinned `hyprctl reload`/`configerrors` proof in `working-day-court-1798585952`/`-1798585991` (28/12/6/0 across 46, startup `omarchy-restart-hyprctl` reloads, valid/malformed/restore, last-known-good, `--instance` match/wrong reject, real foot alias/timer/cancel/lock/worker-SIGKILL in `lua-adapter-court-1798585357`); `keyword`/`eval`/`setcursor`/`switchxkblayout`/arbitrary Lua or shell execution and `hyprsunset` remain rejected; reload-guard eval/state side effects honestly SKIP; never run against host Hyprland. |
| Hyprland IPC event socket | `bin/omarchy-hyprland-monitor-watch:22,298,314-343`; `bin/omarchy-upgrade-to-quattro:295`; `test/headless:89`; `test/shell.d/shell-idle-spawn-test.sh:315`; `default/agents/skills/omarchy-make-app/templates.md:372` | Socket path is `$XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE/.socket2.sock`; monitor-watch connects with `socat -U - "UNIX-CONNECT:$SOCKET"` and parses event lines `monitoradded>...`, `monitoraddedv2>...`, `monitorremoved>...`, `monitorremovedv2>...`, `configreloaded>...`. Tests and upgrade code also reference `.socket.sock` and `.socket2.sock`. | **PARTIAL closed external event socket (D144)** — external `pikes-compat-hypr` binds `.socket2.sock` only for the closed event subset in §54 (no initial replay; max 8 nonblocking clients/64 KiB queue; slow/overflow dropped; deterministic ordering); `monitoradded*`/`monitorremoved*` are NOT implemented; `configreloaded` is emitted on output/usable change | Default `tests/hypr_ipc_adapter.rs` (raw Quickshell-style sockets, stale-socket restart) and real-shell court `omarchy-court-1798487378` (workspace/window/lock/menu/recovery events); no `socat`/`omarchy-hyprland-monitor-watch` end-to-end monitor-watch claim; later real nested Hyprland only in disposable/nested session. |
| Hyprland events consumed by Quickshell | `shell/plugins/notifications/Service.qml:134-158`; `shell/plugins/bar/Bar.qml:92-101,1833-1849`; `shell/Commons/Style.qml:522-529`; `shell/plugins/menu/Menu.qml:1319-1322`; `shell/plugins/bar/widgets/KeyboardLayout.qml:115-128`; `shell/plugins/dock/Dock.qml:430-433`; `shell/plugins/bar/widgets/Workspaces.qml:198-201`; `shell/plugins/services/remote-session/Service.qml:63-71`; `shell/plugins/services/remote-session/RemoteSessionModel.js:1-8` | `Connections { target: Hyprland; function onRawEvent(event) { ... } }` observed event names: `urgent`, `fullscreen`, `openwindow`, `closewindow`, `movewindowv2`, `activewindowv2`, `workspacev2`, `focusedmonv2`, `changefloatingmode`, `activespecial`, `activespecialv2`, `moveworkspacev2`, `configreloaded`, `activelayout`, `screencast`; `RemoteSessionModel.js:4` notes a matching `screencastv2` is left alone. `Bar.qml` `noteSpecial` consumes `activespecial` for `special:qconsole`/`consoleMonitor`; `notifications/Service.qml` handles both `activespecial`/`activespecialv2`; pinned `Workspaces.qml` filters non-positive ids and does not render specials. | **PARTIAL closed event subset (D144/D183/D184)** — served: `createworkspacev2`, `focusedmon`, `workspacev2`, `closewindow`, `movewindowv2`, `changefloatingmode`, `windowtitlev2`, `openwindow`, `activewindowv2` (empty on focus-clear; raw listeners only; Quickshell 0.3.2 ignores empty data for active model), D183 `activespecial>>name,monitor` and `activespecialv2>>name,id,monitor` (empty name/id `0` when none; synthetic negative special ids), focused-workspace aggregate `fullscreen`, `configreloaded`, `destroyworkspacev2`; **not served:** `urgent`, `moveworkspacev2`, `activelayout`, `screencast`, `focusedmonv2` (closed subset emits `focusedmon>>HEADLESS-1,ws`) or general event compatibility | Real-shell courts `omarchy-court-1798487378`/`-1798545017` consume the closed subset; D184 `omarchy-court-1798546757` PASS 9/0 proves real-shell pinned `SUPER+code:49`/`SUPER+S` `activespecial`/`activespecialv2` delivery with exact monitor/workspace JSON and Bar.qml bar-only repaint (8293 px) + byte-exact hide (Workspaces.qml filters specials); D183 default `tests/hypr_ipc_adapter.rs` special state/JSON/events/dispatch; remaining events NOT IMPLEMENTED. |
| Quickshell `Quickshell.Hyprland` API usage | `shell/shell.qml:5`; `shell/plugins/services/remote-session/Service.qml:32`; `shell/plugins/bar/widgets/Workspaces.qml:70,85,103,183,198-210`; `shell/plugins/dock/Dock.qml:98,227,253,277,391,397,436-437`; `shell/plugins/notifications/Service.qml:33,106,113,152,1075,1192`; `shell/services/AppLibrary.qml:279,285,403,408`; `shell/services/ShutdownCover.qml:66`; `shell/Ui/OverlayWindow.qml:39,131-133` | `import Quickshell.Hyprland` appears in 16 QML files. Shell uses `Hyprland.monitors/workspaces/toplevels/focusedMonitor/monitorFor`, `Hyprland.dispatch(...)` with Lua expressions, `Hyprland.refreshMonitors/Workspaces/Toplevels()`, and `Hyprland.rawEvent`. Some state/control still shells out via `Quickshell.execDetached(["hyprctl", "eval", ...])` (`remote-session/Service.qml:32`). | **PARTIAL closed subset (D144)** — the external `pikes-compat-hypr` serves `Quickshell.Hyprland` `.socket.sock` `j/status`/`j/monitors`/`j/workspaces`/`j/clients`, closed dispatch mapping and `.socket2.sock` events over authority state/typed commands; real unmodified shell court `omarchy-court-1798487378` observes `Quickshell.Hyprland` connected (5 layers incl dock, workspace/window/lock/recovery; `warn_hyprland_instance_signature_unset=0`/`warn_hyprland_ipc_errors=0`). M1.5's `pikes omarchy-adapter` remains native slice-only. **Not implemented:** no general `hyprctl` (D155 adds only the bounded external multi-call shim local/forwarded subset in §64), no `refreshMonitors/Workspaces/Toplevels` general behavior, no Lua dispatch/eval, no Hyprland global-shortcut protocol (D149 implements bounded authority `hyprland_focus_grab_manager_v1` v1 and removes the `hyprland_focus_grab_v1` warning in all real-shell leaves of `omarchy-court-1798495397` PASS 5/0, including real dock-settings-menu outside-click dismissal; D146 authority `zwlr_foreign_toplevel_manager_v1` v3 has real-shell `ActiveWindow` court `omarchy-court-1798492589` PASS 4/0; D147 applies layer/layer-popup input regions and real bar middle-click closes via shell ToplevelManager in `omarchy-court-1798493272` PASS 4/0, `pointer_focus=1:2`/`bar_key=1:2`, panel `1:8`, `close_click=PASS`; D148 implements bounded authority `hyprland_toplevel_mapping_manager_v1` v1 and removes the Quickshell mapping warning in `omarchy-court-1798493913` PASS 4/0), no full shell | Default `tests/hypr_ipc_adapter.rs` (raw Quickshell-style sockets, stale-socket restart, lock refusal) and real-shell court `omarchy-court-1798487378`; `hyprctl` query/command gaps remain NOT RUN. |

## 3. Quickshell shell structure and IPC

| Capability | Source path:line | Observed fact | Pikes M0 status | How it would be tested later |
|---|---|---|---|---|
| Real Quickshell host with bounded Pikes QML slice (M1.5) | Pikes `lab/omarchy-slice/shell.qml`, `src/omarchy.rs`, `tests/omarchy_court.rs`; upstream `shell/shell.qml` not used | Real `quickshell 0.3.2-1` (Qt6 Wayland client, software Qt Quick backend) runs a minimal `ShellRoot`/`PanelWindow` (`WlrLayershell`, namespace `pikes-omarchy-slice`, top, 24 px exclusive zone) against Pikes, reading authority workspace/focus/lock/theme state via the native adapter and switching workspace via QML `MouseArea` -> adapter command; no plugins/services/Hyprland import. | `PARTIAL/SUPPORTED (M1.5 bounded slice only)`: real Quickshell host + Pikes-authored QML slice + native adapter; D143 adds bounded unmodified pinned shell 4-layer bring-up and D144 adds separate external closed Hyprland IPC adapter/5-layer real-shell court (`omarchy-court-1798487378`; `Quickshell.Hyprland` connected, dock `omarchy-dock`, notifications panel Overlay, workspace/window/lock/menu/worker-recovery) while D155 adds bounded external multi-call `hyprctl` shim via private PATH symlink (no general `hyprctl`); bounded D150 `hyprland_global_shortcuts_v1` registration/typed bindings implemented (46 registered shortcuts, `warn_global_shortcut_protocol=0` in all four real-shell leaves of `omarchy-court-1798496608` PASS 5/0; D151 combined real-shell+Lua live trigger court `omarchy-court-1798497197` PASS 6/0) (D149 implements bounded authority `hyprland_focus_grab_manager_v1` v1 with `warn_hyprland_focus_grab=0` in all real-shell leaves of `omarchy-court-1798495397` PASS 5/0 including real dock-settings-menu outside-click dismissal; authority `zwlr_foreign_toplevel_manager_v1` v3 D146 has real-shell ActiveWindow court `omarchy-court-1798492589` PASS 4/0; D147 applies layer/layer-popup input regions so real bar middle-click closes via shell ToplevelManager in `omarchy-court-1798493272` PASS 4/0; D148 implements bounded authority `hyprland_toplevel_mapping_manager_v1` v1 with `warn_hyprland_toplevel_mapping=0` in `omarchy-court-1798493913` PASS 4/0), startup-cover, DBus/PipeWire/services or full shell; fixture `shell/shell.qml`, plugin host, `omarchy-shell` IPC, assets/theme apply remain `NOT IMPLEMENTED` | `tests/omarchy_court.rs` (`./lab/run omarchy-court`) proves layer map, theme/focus/workspace pixels, pointer click->workspace, two real foot terminals, idle/active/locked worker SIGKILL byte-exact restore with unchanged PIDs/connections; upstream shell test entry points remain out of scope (need Hyprland/Python/Node). |
| Shell host and plugin host structure | `shell/README.md:1-9`; `shell/shell.qml:1-39,153-182`; `shell/plugins/README.md:3-49`; `shell/services/PluginRegistry.qml:11,55-89,638-650,807`; `shell/shell.qml:1000-1043`; `shell/qml` inventory (156 QML, 49 JS, 37 `manifest.json` files) | One long-lived Quickshell process (`ShellRoot`) hosts bar, panels, overlays, menus and services as plugins. Plugin manifests declare `schemaVersion`, `id`, `name`, `version`, `kinds`, `entryPoints`; first-party plugins live at `$OMARCHY_PATH/shell/plugins`, third-party under `~/.config/omarchy/plugins`. Observed plugin IDs/kinds include `omarchy.bar` (`bar`), `omarchy.background`/`omarchy.lock`/`omarchy.notifications`/`omarchy.idle`/`omarchy.dock`/`omarchy.polkit` (`service`), `omarchy.clipboard`/`omarchy.emojis`/`omarchy.image-picker`/`omarchy.reminders` (`overlay`), `omarchy.menu` (`menu`,`bar-widget`), `omarchy.osd`/`omarchy.dev-gallery`/panels (`panel`/`bar-widget`). Services are loaded at startup; panels/overlays/menus on demand; `keepLoaded` persists services; authentication services are kept out of `ShellRoot._services` (AuthServiceStore). Default config is `config/omarchy/shell.json`; user config `~/.config/omarchy/shell.json`. | `NOT IMPLEMENTED` | Rust/JSON contract tests for manifest validation and kind/entry-point rules (no QML execution); later Quickshell startup test on a compositor with layer-shell/seat/Hyprland prerequisites. |
| `omarchy-shell` IPC transport and targets | `bin/omarchy-shell:43-76,86,99-114`; `shell/shell.qml:1897-1929,1938-1986,1990-2235`; `shell/Commons/ShellIpc.qml:4-22`; `shell/Commons/IpcRegistry.qml:6-23`; `docs/omarchy-shell.md:117-151`; `agents/skills/shell-dev.md:33-42` | `omarchy-shell` derives `$XDG_RUNTIME_DIR/omarchy-shell-<first16(md5(OMARCHY_PATH/shell + "\\n" + WAYLAND_DISPLAY))>.sock`, sends target/method/args with unit (`0x1f`) and record (`0x1e`) separators via `socat`, then falls back to `qs ipc -n -p $OMARCHY_PATH/shell call -- ...`, bounded by `OMARCHY_SHELL_IPC_TIMEOUT` (default 2s). Shell `SocketServer` answers `OK`/`SKIP`. `shell` target methods observed in `shell.qml`: `ping`, `desktopReady`, `applyTheme`, `cycleInput`, `rescanPlugins`, `reloadPlugins`, `reloadConfig`, `toggleBarTransparency`, `setPluginEnabled`, `enablePlugin`, `putBarWidget`, `moveBarWidget`, `setBarWidget`, `listPlugins`, `listShellConfig`, `debugBarGeometry`, `debugBarWidgetSpans`, `summon`, `hide`, `hideAll`, `toggle`, `togglePanelAt`, `call`, plus theme-intro/background/shutdown-cover helpers. `image-selector` target exposes `open`, `preload`, `cancel`, `ping`. Docs list plugin targets `background`, `osd`, `media`, `notifications`, per-widget targets (`omarchy.clock`, `omarchy.power`, …) and state there is **no `bar` target**. | `NOT IMPLEMENTED` | Fake Unix socket contract tests for framing, separator escaping, timeout and `SKIP` fallback; later run `omarchy-shell` CLI against a Pikes-hosted Quickshell once the compositor prerequisites exist. Pikes’ `ctl.sock` is unrelated and not compatible. |
| Plugin IPC targets and example methods | `shell/plugins/lock/Service.qml:987-1036`; `shell/plugins/services/idle/Service.qml:395-417`; `shell/plugins/background/Background.qml:376-405`; `shell/plugins/notifications/Service.qml:1556-1584,1612`; `shell/plugins/polkit/PolkitAgent.qml:104-114`; `shell/plugins/osd/Osd.qml:119-133`; `shell/plugins/bar/Bar.qml:1822-1831`; `shell/plugins/panels/clock/BarWidget.qml:149-160`; `shell/plugins/bar/widgets/Workspaces.qml:236-247`; `docs/omarchy-shell.md:109-111`; `shell/shell.qml:1850` | Observed plugin targets and sample methods: `lock` (`lock`, `isLocked`, `wake`, `status`, `preview`, `hidePreview`); `idle` (`status`, `debug`, `enable`, `disable`, `toggle`); `background` (`refresh`, `set`, `setInstant`, `setSuspended`, `transition`, `themeTransition`, `prepare`, …); `notifications` (`ping`, `dismissOne`, `dismissAll`, `dismiss`); `omarchy.polkit` (`expect`, `unlockDrive`); `omarchy.bar` (`syncHidden`); `omarchy.clock` (`resync`/refresh); `omarchy.indicators` (`refresh`). Plugin targets are registered via `ShellIpc`/`IpcHandler`; bar copies use `IpcRegistry.leads` so only the first live copy answers. | `NOT IMPLEMENTED` | Fake IPC dispatcher tests per target/method and argument error handling; later Quickshell fixture on Pikes. |
| Shell startup/restart cover sockets and restart path | `docs/omarchy-shell.md:7-10`; `shell/startup-cover.qml:215-217`; `shell/restart-cover.qml:59-61`; `shell/services/BackgroundIntro.qml:95`; `bin/omarchy-launch-shell:96-99`; `bin/omarchy-restart-shell:174` | Covers use private Unix sockets at `$XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE/{startup-cover,restart-cover}.sock`. `omarchy-restart-shell` restarts via `hyprctl dispatch 'hl.dsp.exec_cmd("omarchy-launch-shell")'`; the restart cover fades after `desktopReady`. | `NOT IMPLEMENTED` | Fake cover socket/restart lifecycle test; later crash/restart recovery test under the lab with real Quickshell process if available. |
| Shell configuration contract (`shell.json`) | `config/omarchy/shell.json:1-92`; `docs/omarchy-shell.md:153-204`; `shell/shell.qml:38-39,93-110,153-166` | `version: 1` required; `idle.screensaver/lock` seconds; bar layout sections `left`, `centerBegin`, `center`, `centerEnd`, `tray`, `right`; defaults and user config are not deep-merged; theme tokens live in `shell.toml`, not `shell.json`. | `NOT IMPLEMENTED` | Pure Rust config parser/validator contract tests against the pinned JSON and rule list; later IPC `listShellConfig`/`reloadConfig` integration. |

## 4. Wayland globals, protocols and other integration surfaces

| Capability | Source path:line | Observed fact | Pikes M0 status | How it would be tested later |
|---|---|---|---|---|
| Core Wayland (`wl_compositor`/`wl_surface`/`wl_shm`) and xdg-shell toplevel for ordinary clients | `bin/omarchy-launch-shell:33`; `bin/omarchy-shell:51-60`; `test/shell.d/base-test.sh:74-79`; `docs/testing.md:82-96`; `shell/plugins/clipboard/Clipboard.qml:453,465` (Wayland client tools) | Omarchy/Quickshell and its CLI tools discover the compositor via `WAYLAND_DISPLAY`/`XDG_RUNTIME_DIR`; Quickshell requires a live compositor. No explicit `xdg_shell` string appears in Omarchy source; standard Wayland clients are assumed (inference). | `PARTIAL — one real app court passes` (M0 subset + M1 synthetic seat + M1.1 unmodified foot terminal on headless software output + M1.2 opt-in minimal WM court + D109–D112 minimal popups/subsurfaces/window geometry/client-side decoration with deterministic real-SHM-client tests; no broad real-toolkit/app compatibility, no layer-shell popups beyond the D138 `get_popup` subset or layer-shell subsurfaces, no physical input/lock/layer-shell) | Pikes’ real-client fixture exercises commit, configure, frame callback, buffer release, worker replacement and pixel oracle (`tests/integration.rs`, `tests/faults.rs`), synthetic seat input/focus (`tests/input.rs`), the M1.1 unmodified `foot` terminal/PTY + worker-kill state-preservation court (`tests/app_terminal.rs`), and the M1.2 minimal tiling/focus/workspace + worker-kill court (`tests/wm.rs`, `tests/wm_court.rs`). Later add other apps and missing protocol/feature gates before any compatibility claim. |
| `wl_output` global and output metadata | `src/session/mod.rs:1259-1279` (Pikes); `shell/plugins/bar/Bar.qml:807-810`; `default/hypr/monitor-settings.lua:89-114`; `docs/omarchy-shell.md:422-430`; `test/headless:144-157` | Omarchy reads output name/mode/scale through `hyprctl monitors`, Hyprland config, and Quickshell screens; the bar notch logic matches a `hyprctl monitors` mode against platform cutouts. Pikes exposes one `wl_output` (`HEADLESS-1`) fixed at 320×240, scale 1. | `SUPPORTED (M0 subset)` (single fixed output only) | Pikes tests observe `wl_output` through real client; later multi-output/hotplug, mode/transform/scale metadata and bar/output placement tests in lab. |
| Layer-shell (`zwlr_layer_shell_v1`) | `default/hypr/apps/omarchy-shell.lua:1-2,5-23`; `shell/plugins/bar/Bar.qml:1935-1937,2142-2143,2381-2383,2575-2577`; `shell/plugins/background/Background.qml:519-521,643-645`; `shell/plugins/lock/Service.qml:569-571`; `shell/plugins/notifications/Service.qml:1671-1676`; `shell/plugins/polkit/PolkitAgent.qml:425-427`; `shell/plugins/osd/Osd.qml:132-133`; `shell/startup-cover.qml:147-149`; `shell/services/ShutdownCover.qml:137-139` | Comments state “shell-wide bar / menu / popouts are layer-shell”; many QML surfaces set `WlrLayershell.namespace`, `WlrLayershell.layer` (`Background`, `Bottom`, `Top`, `Overlay`) and `WlrLayershell.keyboardFocus` (`None`, `Exclusive`). Hyprland layer rules match namespaces `omarchy-bar`, `omarchy-menu`, `omarchy-notifications`, `omarchy-osd`, `omarchy-polkit`, `omarchy-clipboard`, etc. | `PARTIAL` — bounded M1.3 layer-shell v4 panel subset and M1.5 real Quickshell `PanelWindow` minimal slice (top panel, namespace `pikes-omarchy-slice`, 24 px exclusive zone, keyboardFocus None, pointer click) work; D143/D144 real unmodified shell courts observe 4/5 startup layers (D144 includes dock `omarchy-dock`, notifications panel Overlay, menu overlay `1:10`, usable `0,26,320,214`; `omarchy-court-1798487378` PASS 3/0); full fixture layer-shell namespaces/popups/IME/v5 and Omarchy layer rules remain `NOT IMPLEMENTED` | `tests/layer_shell.rs`/`layer_court.rs` + `tests/omarchy_court.rs` cover the subset; later fixture shell/PanelWindow tests require omitted protocols/features. Must not block input dispatch while worker stalls. |
| `wl_seat` / pointer / keyboard / touch input | `shell/plugins/bar/widgets/ActiveWindow.qml:46-62`; `shell/plugins/bar/widgets/KeyboardLayout.qml:107,134,244-267`; `shell/Commons/InputDevices.qml:1-11,42-80`; `shell/Ui/KeyboardPanel.qml`; `default/hypr/bindings/tiling.lua:82-86`; `shell/plugins/lock/Service.qml:569-571`; `test/headless:97-107` | Shell surfaces consume mouse/keyboard input (QML `MouseArea`, keyboard panels, `WlrKeyboardFocus.Exclusive`); shell reads `/dev/input`/udev via `inotifywait`; Hyprland handles global keybindings and mouse binds. M1 adds only a synthetic headless `wl_seat` v5 (keyboard+pointer, static minimal keymap, control-socket injection); M1.2 additionally consumes a fixed Alt shortcut set authority-side under opt-in `--wm` before focused-client dispatch; no physical devices/touch or shell input stack. | `PARTIAL (M1 synthetic headless subset; M1.2 fixed authority shortcuts under --wm; §26 guest-only uinput/evdev seat fixture; no production seat manager)`; shell/desktop input `NOT IMPLEMENTED` | `tests/input.rs` already exercises synthetic key/pointer/modifier events, focus changes, disconnect cleanup, worker-stall responsiveness and recovery preservation (`docs/contracts.md` §17); `tests/input_source.rs` (7 tests under lab-hooks) exercises the neutral authority input-source IPC (bounded messages, capabilities, translation, lock/focus isolation, broker disconnect/stall/restart, held-state release, default fail-closed executable trust policy, untrusted same-uid executable rejection and bounded pending-handshake replacement ordering); `tests/wm.rs`/`tests/wm_court.rs` exercise shortcut consumption, focused-client routing and tile hit-testing (`docs/contracts.md` §21); `./lab/run seat-court` runs the §26 guest-only uinput/evdev seat fixture court. Later: physical device/logind/seatd ownership (separate authorized path), production seat manager, touch/gestures, full keymap/key-repeat and shell/IME integration; lab fixture must stay inside container. |
| `ext-session-lock` (Quickshell `WlSessionLock`) | `shell/plugins/lock/Service.qml:4-5,124-129,492-558,889-902,987-1036`; `shell/plugins/README.md:90-99`; `shell/plugins/lock/manifest.json:8-18`; `bin/omarchy-hyprland-session-locked:6-14`; `bin/omarchy-system-sleep-lock:1-14,62-70` | Lock plugin imports `Quickshell.Services.Pam`; uses `WlSessionLock`/`WlSessionLockSurface`; comment explicitly says `ext-session-lock` outlives its client and restart carries no lock over. Separate password/fingerprint PAM flows; lock preview uses layer-shell overlay; `lock` IPC target; Hyprland is queried for `LOCK` in `solitaryBlockedBy`; sleep path waits for secure lock; M1.4 implements only the bounded authority fail-closed subset in `docs/contracts.md` §25. | `PARTIAL — bounded fail-closed ext-session-lock-v1 subset` (`ext_session_lock_manager_v1` v1, lock/lock-surface v1, authority-owned `Unlocked`/`Engaging`/`Locked`/`Lost`, secure blank, per-output evidence, input isolation, fail-closed client-loss lock, non-blocking worker retirement/quarantine, trusted-locker executable/channel policy, delegated-auth one-shot takeover of Lost, worker recovery/stale rejection, unlock restoration; no PAM implementation/UI in authority, no physical input or seat/logind/VT; only one headless output) | `tests/session_lock.rs` (13 default tests) and `./lab/run lock-court` (4/4 real foot/waybar + lock-client process SIGKILL + worker recovery/stale/saturation + authenticated takeover/quarantine fence) establish the subset; real PAM authentication, sleep-lock logind budget, multi-output/new-output and physical session integration remain unimplemented and untested (use disposable VM/headless lab). |
| Idle detection (`IdleMonitor`; idle-notify assumed) | `shell/plugins/services/idle/Service.qml:17-29,85-128,273-281,395-417`; `shell/plugins/lock/Service.qml:889-902`; `shell/plugins/services/idle/screensaver.py:1-11,28-50`; `config/omarchy/shell.json:3-6` | Idle service creates `IdleMonitor` with `respectInhibitors: true`, uses configured timeouts (default screensaver 150s, lock 300s), runs `omarchy-launch-screensaver` / `omarchy-system-lock` / `omarchy-system-wake`, and runs `screensaver.py` owning `org.freedesktop.ScreenSaver`. No literal `ext-idle-notify-v1` interface name in inspected tree; Quickshell `IdleMonitor` mapping is inferred. | `IMPLEMENTED bounded authority subset (D154/D233/D234)` — `ext_idle_notifier_v1` v2 with `get_idle_notification` and `get_input_idle_notification` (input-only ignores inhibitors), standard `zwp_idle_inhibit_manager_v1` v1 surface-bound inhibitors that suppress idle while the surface is alive/visible and re-arm a fresh full timeout on release, bounded 64/16 notification records, 16/4 notifier managers, 64/16 inhibitors and 16/4 inhibit managers, pure deadlines/idled/resumed/no duplicates, seat/surface validation, manager/notification/inhibitor destroy, surface-destroy and disconnect cleanup, genuine-seat-input activity only (not agent target-bound input/layout/control/lock transitions), lock visibility/record preservation, worker recovery preservation; D234 adds authority window-rule `idle_inhibit` (`always`/`focus`/`fullscreen`) visible-window inhibitors sharing the same suppression/fresh-re-arm/count semantics and `idle_window_inhibitors` status (real-court `always`; focus/fullscreen state/sync tested); default `tests/ext_idle_notify.rs` 21 tests (18 idle + 3 common perf) + 16 core unit tests; real unmodified shell `IdleMonitor` idle/active/re-arm via `qs ipc call -- idle status` in `omarchy-court-1798503624` PASS 7/0 with `warn_idle_notify=0` in all leaves (`docs/contracts.md` §63, §129, §130). No stock screensaver/lock process or GUI integration claim. | Remaining: logind/PAM inhibitor, sleep, screensaver/lock process orchestration and `screensaver.py` DBus ScreenSaver requests remain Missing and environment-blocked; current court uses short isolated `shell.json` config and structured `qs ipc idle status` (shell `console.log` idle lines suppressed by `QT_LOGGING_RULES=*.debug=false`). |
| Foreign-toplevel / window list (`ToplevelManager`, Hyprland toplevels) | `shell/services/AppLibrary.qml:4,279,285,303,403,408`; `shell/plugins/bar/widgets/ActiveWindow.qml:2,12-13,54-60`; `shell/plugins/dock/Dock.qml:98,227,253,277,391,397,436-437`; `shell/plugins/notifications/Service.qml:113,1075,1192`; `shell/plugins/bar/widgets/Workspaces.qml:22,70,85,103,183,198-210` | `import Quickshell.Wayland`; uses `ToplevelManager.activeToplevel/toplevels` (activate/close in ActiveWindow), `Hyprland.toplevels.values`, `Hyprland.monitors/workspaces/focusedMonitor`, and `Hyprland.dispatch`. Exact foreign-toplevel wire protocol is not named in the fixture; Quickshell `ToplevelManager`/Hyprland backend mapping is inferred. | `PARTIAL (authority protocol implemented, D146; real-shell ActiveWindow evidence)` — bounded `zwlr_foreign_toplevel_manager_v1` v3 is advertised and serves one handle per authoritative WM window (title/app_id/activated/fullscreen/output enter-leave/done/closed, activate/close/fullscreen controls, lock refusal, bounded manager/handle lifecycle; real unmodified-shell `omarchy.active-window` widget enabled through shell IPC tracks `ToplevelManager.activeToplevel` title/app_id changes, focus changes, close/hide and worker epoch 1→2 in `omarchy-court-1798492589` PASS 4/0; D147 applies committed layer/layer-popup `wl_surface` input regions, so the empty-region notifications overlay is click-through and real bar middle-click closes via shell ToplevelManager in `omarchy-court-1798493272` PASS 4/0 (`pointer_focus=1:2`/`bar_key=1:2`, panel `1:8`, `close_click=PASS`); no `parent`, maximize/minimize, geometry or physical claims; contract in `docs/contracts.md` §56). D144's external `pikes-compat-hypr` still serves only closed Hyprland IPC `j/clients`; D148 adds bounded authority `hyprland_toplevel_mapping_manager_v1` v1 (same-connection active wlr handles -> authority `0x<window_id>`, 16/4 managers, 64 handles/manager, ext request fails closed; contract `docs/contracts.md` §58) and removes the Quickshell mapping warning in both unmodified-shell courts `omarchy-court-1798493913` PASS 4/0 (`warn_hyprland_toplevel_mapping=0`); D149 adds bounded authority `hyprland_focus_grab_manager_v1` v1 (single global active grab, same-connection live wl_surface whitelist, commit activation/deactivation, lock/pointer/keyboard integration; contract `docs/contracts.md` §59) with default `tests/hyprland_focus_grab.rs` 8 tests, `warn_hyprland_focus_grab=0` in all real-shell leaves of `omarchy-court-1798495397` PASS 5/0 and real dock-settings-menu outside-click dismissal (`omarchy.active-window` evidence remains D146/D147; dock menu geometry `0,33,320,207`, open click `(160,213)`, outside click `(160,29)` -> `pointer_focus=1:6` consumed, opened hash `0x4d9b02bcb083480a`/`open_diff_pixels=18269`, closed hash returns baseline `0xaddb42e1e641ed7b`/`closed_diff_pixels=0`, reopen matches open, worker epoch 1→2 preserves grab and post-recovery outside click closes); bounded D150 `hyprland_global_shortcuts_v1` registration/typed bindings implemented (46 registered shortcuts and `warn_global_shortcut_protocol=0` in all four real-shell leaves of `omarchy-court-1798496608` PASS 5/0; D151 combined real-shell+Lua live trigger court `omarchy-court-1798497197` PASS 6/0) | Default `tests/foreign_toplevel.rs` (real `wayland-client` + `wayland-protocols-wlr`, WmFixture/lock fixtures, 5 tests) covers list/state/activate/close/fullscreen/rectangle/stale-closed/stop/limit/hostile/lock/worker-epoch; real unmodified-shell `ActiveWindow`/`ToplevelManager` court `omarchy-court-1798492589` PASS 4/0 covers widget enable/hidden baseline, title change/empty-title app_id fallback/app_id change, second-window focus, authority close xdg event, worker SIGKILL recovery with unchanged widget width/bar hash and no stale close, final hide; D147 real bar middle-click PASS through shell ToplevelManager (`omarchy-court-1798493272`, `pointer_focus=1:2`/`bar_key=1:2`, panel `1:8` empty-region overlay skipped, `close_click=PASS`) and default-suite close remains covered; D148 default `tests/hyprland_mapping.rs` (real `wayland-client` + generated client code from official XML, 3 tests) covers v1 global, exact `hi=0`/`lo=window_id` and `0x<window_id>` address, one-shot repeat, closed/stale/stopped `failed`, lock metadata neutrality, worker epoch 1→2 stability, two-client isolation, manager 4/conn+16/global and handle 64/manager overflow/disconnect cleanup and fresh-client remap; real-shell warning absence in both courts `omarchy-court-1798493913` PASS 4/0; D149 default `tests/hyprland_focus_grab.rs` (real `wayland-client` + generated client code from official XML, 8 tests) covers v1 global, inside/outside/motion pointer behavior with press consumption, pending/committed/duplicate/destroy/unmap semantics, keyboard enter/restore/WM-shortcut non-consumption/lock clearing, surface/grab/manager destruction, two-client single-active/isolation/disconnect, worker SIGKILL grab preservation, agent target-bound outside click, manager/grab/surface/connection/global bounds and wrong-client wire rejection; real-shell `warn_hyprland_focus_grab=0` in all three leaves of `omarchy-court-1798495397` PASS 5/0 including real dock-settings-menu outside-click dismissal. |
| Screencopy / `ext-image-copy-capture` | `shell/plugins/services/remote-session/Service.qml:59-70`; `shell/plugins/services/remote-session/RemoteSessionModel.js:1-8`; `config/hypr/xdph.conf:1-4`; `bin/omarchy-capture-screenrecording:9-15,21-26,243`; `bin/omarchy-capture-region:40-70,128,274,297,368`; `bin/omarchy-capture-screenshot:1-27` | `remote-session` comments say gliff-server captures through `ext-image-copy-capture` and Hyprland emits `screencast`; `xdph.conf` enables `screencopy { allow_token_by_default = true; custom_picker_binary = hyprland-preview-share-picker }`. Recording uses `gpu-screen-recorder` then `wf-recorder` (portal backend optional via `OMARCHY_SCREENRECORD_USE_PORTAL=true`); region capture uses `slurp` and `hyprctl`; screenshot delegates to external `omasnap` (absent from fixture). | `NOT IMPLEMENTED` | Add screencopy/`ext-image-copy-capture` only with bounded frame/region policy; test screenshot/region/recorder stubs and frame pixel oracle in lab; portal capture path separately. |
| `xdg-output` | No literal `xdg-output`/`xdg_output` matches in `/shell /config /default /bin /docs`; output info comes from `Quickshell.screens` and `hyprctl monitors` (`shell/plugins/bar/Bar.qml:807-810`; `config/hypr/monitors.lua:1-9`) | No direct source requirement for `xdg-output` was observed in the sparse fixture; output names/descriptions/modes are sourced via Hyprland/Quickshell instead. | `OUT OF SCOPE/UNVERIFIED` | If a client/shell needs output logical geometry/name via protocol, implement and test `xdg-output` client (name/description/logical position/size) in headless lab; currently no observed consumer. |
| Fractional scaling | `config/hypr/monitors.lua:18-23`; `default/hypr/monitor-settings.lua:93-113`; `shell/plugins/bar/BarModel.js:580,631,669`; `shell/plugins/bar/Bar.qml:807-810,2217`; `shell/Commons/Style.qml:212`; `default/firefox/policies.json:22-25` | Monitors use Hyprland `scale` (including fractional examples 1.5/1.6), `GDK_SCALE` follows lowest monitor scale, comments discuss Qt whole-number `devicePixelRatio` vs fractional output scale, and Firefox policy enables `widget.wayland.fractional-scale.enabled`. No literal `wp_fractional_scale_v1`/viewporter name observed; protocol mapping is inferred. Pikes fixes output scale to `Integer(1)` (`src/session/mod.rs:1276`). | `NOT IMPLEMENTED` | Test with output scale 1.5: `wp_fractional_scale_v1` + `wp_viewporter` client if implemented, shell/Bar geometry calculation, input coordinate mapping; require pixel oracle. |
| `xdg-desktop-portal` and screen-sharing portal | `config/xdg-desktop-portal/hyprland-portals.conf:1-4`; `config/hypr/xdph.conf:1-4`; `config/hyprland-preview-share-picker/config.yaml:1-6,63-66`; `default/hypr/apps/system.lua:13-16`; `bin/omarchy-file-select:74-112`; `bin/omarchy-realtime-repair:131-153`; `bin/omarchy-capture-screenrecording:9-15` | Portal config selects `default=hyprland;gtk`, `FileChooser=folio;gtk`, `Secret=gnome-keyring`; xdph config selects custom share picker; portal windows are tagged floating; `omarchy-file-select` calls `org.freedesktop.portal.FileChooser`; realtime repair checks `org.freedesktop.portal.Realtime` and restarts `xdg-desktop-portal.service`; recording has optional portal backend. No portal implementation exists in Pikes. | `NOT IMPLEMENTED` | Contract test against fake D-Bus portal service to verify request path; later Pikes portal backend (or explicit out-of-scope label) tested with file chooser and screencast/remote-desktop sessions in lab. Never send screen contents outside the bounded session. |
| `wl_data_device` / clipboard / primary selection / data-control | `default/hypr/bindings/clipboard.lua:46-51`; `shell/plugins/clipboard/Clipboard.qml:453,465,507`; `shell/plugins/clipboard/capture.sh:3-5,32,137,143`; `shell/plugins/clipboard/persist.sh:10,17,24`; `bin/omarchy-clipboard-paste-text:52,63,75`; `bin/omarchy-menu-share:17-20`; `shell/plugins/clipboard/manifest.json:1-15` | Clipboard plugin watches `wl-paste --type text/image --watch capture.sh` (requiring data-control), stores history/images under `~/.local/state/omarchy`, restores with `wl-copy` only when live selection is empty (`persist.sh`), and emits `wl-copy` for paste; universal `Super+C/V` bindings dispatch through Hyprland; clipboard overlay uses layer-shell. Pinned image now ships `wl-clipboard 1:2.3.0-1`; no direct stock-shell data-control client beyond wl-clipboard was observed. | `IMPLEMENTED lean mediation/real utility subset (D121/D124–D127)` — `wl_data_device_manager` v3 + primary selection serial-authorized ownership (scoped keyboard focus-enter grant), empty-selection notification state machine, focus offers/fd forwarding, source destroy/cancel, lock fail-closed clear/cancel and in-flight fd boundary, bounded offers (128/conn, 512 global), conditional trusted wlr v2/ext v1 data-control sharing the same state, clean DnD no-op; real `wl-copy`/`wl-paste`/`--watch` container + guest tests (`clipboard-court-1798420019`, `nested-court-1798419486`). D184 test-only real-shell court `omarchy-court-1798546757` PASS 9/0 executes the stock keepLoaded `omarchy.clipboard` plugin text path in the unmodified pinned shell with explicit `/usr/bin/wl-copy,/usr/bin/wl-paste` allowlist (watcher capture into 1-entry history JSON, paste-helper roundtrip observed by `wl-paste`, pinned `SUPER+CTRL+V` overlay layer open/76,800 px render/Escape byte-exact close); differential `behavior.clipboard.transfer` remains **OPEN** (image/sweep/persist/DBus unverified); no history/sync/AI/payload storage; DnD not implemented. |
| Text-input / IME | `default/environment.d/10-omarchy-fcitx.conf:1-4`; `config/fcitx5/config:1-21`; `config/fcitx5/conf/wayland.conf:1`; `default/hypr/bindings/input-method.lua:17-29`; `bin/omarchy-input-method:9-21`; `shell/Commons/InputMethodState.qml:57-66,84-108`; `shell/shell.qml:2067-2068`; `shell/Ui/FilterInput.qml:4-5`; `shell/plugins/bar/widgets/KeyboardLayout.qml:107,134`; `default/hypr/keyboard.lua:47,92,106` | Fcitx5 env vars and config; `Super+I`/`Super+Shift+I` run `omarchy-input-method cycle`, which calls `omarchy-shell shell cycleInput`; shell watches `org.fcitx.Fcitx5` via `dbus-monitor` and runs `fcitx5-remote --check -c`; keyboard widget calls `hyprctl switchxkblayout` and `hyprctl -j devices`; `FilterInput` comment notes input-method text is delivered only to text-input items. Its binding runs `/usr/bin/python3 default/input-methods/configure.py` (upstream Python, observed not executed). No literal `zwp_text_input`/`text-input` protocol name observed beyond a Qt comment; protocol mapping is inferred. | `NOT IMPLEMENTED` | Add text-input-v3/v2 compatibility and a fake IME client; test commit/preedit/candidate positioning, layout switching and focus loss; verify no IME text leaks to diagnostic interface; never run upstream Python. |
| Pointer constraints / relative-pointer | No literal matches for `relative-pointer`, `relative_pointer`, `pointer-constraint`, `pointer_constraint`, `zwp_` in `/shell /config /default /bin /docs`. Related pointer behavior: `bin/omarchy-capture-region:128,274` (`hyprctl cursorpos`, `hl.dsp.cursor.move`); `bin/omarchy-system-lock:42` (cursor visible config); `shell/plugins/bar/widgets/ActiveWindow.qml:46-62` (QML `MouseArea`). | No observed use of pointer-constraints or relative-pointer protocols in the sparse fixture; pointer warping/cursor visibility is handled by Hyprland/`hyprctl` and ordinary QML pointer input. | `OUT OF SCOPE/UNVERIFIED` | Only if an accepted shell/game use case appears: add a protocol client test for pointer constraints/lock and relative motion, keeping motion coordinates inside the lab. |
| Accessibility / AT-SPI | Search for `accessib`, `at-spi`, `a11y` found only unrelated strings (`shell/plugins/emojis/emojis.json:1` keyword, `config/btop/btop.conf:24` comment, `bin/omarchy-update-aur-pkgs:121` command name); no accessibility protocol or D-Bus AT-SPI usage observed. | No observed accessibility integration requirement in the fixture. | `OUT OF SCOPE/UNVERIFIED` | If required later, inspect AT-SPI D-Bus tree of a Quickshell/GTK app under the lab and verify focus/name/action exposure; currently not a Pikes M0 gate. |

## 5. Lock, idle, power, notifications, capture, screen-sharing and portal service points

| Capability | Source path:line | Observed fact | Pikes M0 status | How it would be tested later |
|---|---|---|---|---|
| Lock orchestration and session-lock state | `shell/plugins/lock/Service.qml:1-8,66-79,124-129,492-558,889-902,987-1036`; `shell/plugins/lock/manifest.json:1-20`; `shell/plugins/README.md:90-99`; `bin/omarchy-system-lock:8-11,42`; `bin/omarchy-hyprland-session-locked:3-29`; `bin/omarchy-restart-shell:49`; `shell/shell.qml:71,1014-1024`; `shell/plugins/bar/Bar.qml:45,285` | Lock service owns `WlSessionLock`/`WlSessionLockSurface`, separate PAM services for password/fingerprint, `lock` IPC target, layer-shell lock preview, IdleMonitor display blanking, lock pre-suspend handling; `omarchy-system-lock` calls `omarchy-shell lock lock`, resets `switchxkblayout all 0`, locks 1Password, stops screensaver. `omarchy-hyprland-session-locked` detects Hyprland’s `LOCK` in `solitaryBlockedBy` from `hyprctl -j monitors`. `omarchy-restart-shell` checks lock state before restart. Shell publishes `sessionLocked` and bar hides under lock. M1.4 implements only the underlying authority `ext-session-lock-v1` subset and fail-closed state (§25), not the Quickshell/PAM orchestration. | `PARTIAL — protocol/authority lock state only` (bounded §25 subset; no Quickshell `WlSessionLock`/PAM/fingerprint UI, no `lock` IPC target, no Hyprland `LOCK` query, no logind/idle/sleep orchestration) | Retained gate before session/login integration: authentication/PAM UI, all-output/new-output evidence, physical seat/logind/VT lock orchestration and sleep-lock budget in a disposable VM; the headless subset already proves secure-before-unlock, input blocking, worker replacement while locked, client loss and exact restore. |
| Idle timeouts and screensaver | `shell/plugins/services/idle/Service.qml:17-29,85-128,273-281,395-417`; `shell/plugins/services/idle/screensaver.py:1-11,28-50`; `config/omarchy/shell.json:3-6`; `bin/omarchy-system-lock:37-42` | Defaults `screensaver=150s`, `lock=300s`; idle cycle launches `omarchy-launch-screensaver`, then `omarchy-system-lock`; `IdleMonitor` respects inhibitors; `screensaver.py` owns `org.freedesktop.ScreenSaver` and forwards inhibit state to QML; wake runs `omarchy-system-wake`. | `PARTIAL — IdleMonitor protocol/authority timing and surface-bound/window-rule inhibit only (D154/D233/D234)` — bounded `ext-idle-notify-v1` v2 idle/resume/re-arm, `zwp_idle_inhibit_manager_v1` v1 surface visibility/release semantics and D234 authority window-rule `idle_inhibit` (`always`/`focus`/`fullscreen`) inhibitors plus isolated `screensaver=1 lock=0` shell court PASS; `omarchy-launch-screensaver`/`omarchy-system-lock`/`screensaver.py` process and logind/PAM inhibitor orchestration remain **NOT IMPLEMENTED** in the minimal image (missing screensaver binary/Python, no system bus/logind/PAM) | Retained: stub screensaver/lock/wake commands and logind/PAM inhibitor integration in an authorized environment; verify timeouts, DBus ScreenSaver/logind inhibitor suppression, wake and lock timing without polling input path. |
| Power / logind / lid events | `shell/plugins/services/battery/Service.qml:197,205,224,243`; `bin/omarchy-system-sleep-lock:1-14,23-38,62-70`; `bin/omarchy-hyprland-monitor-watch:147,169-171,205-210,246-278`; `bin/omarchy-system-lid-inhibit:55`; `bin/omarchy-powerprofiles-floor`, `bin/omarchy-powerprofiles-init`, `bin/omarchy-powerprofiles-set` (present in `bin/`) | Battery service consumes `PowerProfiles`/`UPower`; monitor-watch monitors `org.freedesktop.login1` `LidClosed`/`PrepareForSleep` and `InhibitDelayMaxUSec`; sleep-lock bounds lock wait and derives logind delay budget; lid-inhibit reads `hyprctl monitors all -j`; power-profile commands exist. | `NOT IMPLEMENTED` | Fake logind/UPower D-Bus services in lab; lid/suspend events; assert lock-secure-before-sleep and lid inhibitor behavior; later disposable VM for real logind integration. |
| Notifications | `shell/plugins/notifications/Service.qml:1-12,134-146,1513,1556-1584,1612,1671-1676`; `shell/plugins/notifications/manifest.json:1-15`; `bin/omarchy-notification-send:281-303` | Service comment states Quickshell `NotificationServer` owns `org.freedesktop.Notifications`; `omarchy-notification-send` calls `org.freedesktop.Notifications.Notify` directly with `busctl --user` (explicitly never `notify-send`). Service consumes Hyprland events, exposes `notifications` IPC target (`ping`, `dismissOne`, `dismissAll`, `dismiss`), renders layer-shell surfaces. | `NOT IMPLEMENTED` | D-Bus `Notify`/CloseNotification/actions test against fake/real notification service; toast placement/fullscreen/bar clearance; verify notification text never enters clipboard history or diagnostic payloads. |
| Polkit agent | `shell/plugins/polkit/PolkitAgent.qml:4,104-114,367-369,425-427`; `shell/plugins/polkit/manifest.json` (present) | Uses `Quickshell.Services.Polkit.PolkitAgent` with path `/org/omarchy/PolkitAgent`; registers IPC target `omarchy.polkit` with `expect`/`unlockDrive`; renders as layer-shell overlay with exclusive keyboard focus; authentication handled in-process. | `NOT IMPLEMENTED` | Fake D-Bus polkit authority/requester requests; assert prompt/response/cancel flows, IPC methods, overlay keyboard focus and no credential leakage; later disposable VM service test. |
| Capture (screenshot / region / recording) | `bin/omarchy-capture-screenshot:1-27`; `bin/omarchy-capture-region:40-70,128,274,297,368`; `bin/omarchy-capture-screenrecording:9-26,243`; `default/hypr/bindings/utilities.lua:51-60,91,112`; `default/hypr/apps/screenshot-selection.lua:4`; `bin/omasnap` | Screenshot script execs `omasnap` (no `bin/omasnap` in sparse fixture). Region capture uses `slurp` plus `hyprctl monitors/clients/cursorpos/eval`; screen recording selects `gpu-screen-recorder` or `wf-recorder`, with optional `OMARCHY_SCREENRECORD_USE_PORTAL=true` portal backend. Bindings: `PRINT`, `Super+Ctrl+Alt+C`, `Super+Shift+Ctrl+Alt+C`, `Alt+PRINT`, OCR `Super+Ctrl+PRINT`, capture menu `Super+Ctrl+C`, share menu `Super+Ctrl+S`. | `NOT IMPLEMENTED` | Stub `omasnap`/`slurp`/`gpu-screen-recorder`/`wf-recorder` and provide screencopy client; verify region geometry, frame pixel oracle, start/stop, no capture when unauthorized; portal path separate. |
| Screen sharing / remote session | `shell/plugins/services/remote-session/Service.qml:27-32,59-71,91-100`; `shell/plugins/services/remote-session/RemoteSessionModel.js:1-8`; `shell/plugins/services/remote-session/probe.sh:3-8`; `config/hypr/xdph.conf:1-4`; `config/hyprland-preview-share-picker/config.yaml:1-6,63-66`; `config/xdg-desktop-portal/hyprland-portals.conf:1-4`; `default/hypr/apps/system.lua:13-16`; `bin/omarchy-capture-screenrecording:9-15` | Remote-session service probes for `gliff-server` processes (`pgrep`), toggles Hyprland window rule `no_screen_share=false` while active, consumes `screencast`/`configreloaded` events, and reads `ext-image-copy-capture` comments; portal config chooses `hyprland` provider and custom preview share picker; portal windows are floating. | `PARTIAL — native per-window no_screen_share capture denial implemented (D234); remote-session service/portal/screencopy remains NOT IMPLEMENTED` — authority window-rule `no_screen_share` blocks only native Pikes per-window capture through the existing bounded `CaptureUnavailable` path (no pixels/worker/fd; ordinary rendering/input unaffected) and survives rule/tag/lock/worker recovery; no `gliff-server` probe, `ext-image-copy-capture`/`wlr-screencopy`, portal, screencast event, whole-output capture or agent-input effect is implemented or claimed. | Test with fake screencopy/portal client and stub gliff-server probe; assert indicator state, override rule, start/stop event handling and capture isolation; no real network sharing. |
| Portal integration (file chooser, secret, realtime) | `config/xdg-desktop-portal/hyprland-portals.conf:1-4`; `config/hypr/xdph.conf:1-4`; `bin/omarchy-file-select:74-112`; `bin/omarchy-realtime-repair:131-153`; `default/hypr/apps/system.lua:13-16` | Observed portal configuration and D-Bus consumers: `org.freedesktop.portal.FileChooser` via `omarchy-file-select`; realtime repair inspects `org.freedesktop.portal.Realtime.RTTimeUSecMax` and restarts `xdg-desktop-portal.service`; screen-share portal via xdph config/picker. | `NOT IMPLEMENTED` | Fake D-Bus portal service contract tests for requests/responses; later portal backend implementation or explicit compatibility shim tested against file chooser and screencast/remote desktop in the lab. |

## 6. Upstream tests, isolation and Python

| Capability | Source path:line | Observed fact | Pikes M0 status | How it would be tested later |
|---|---|---|---|---|
| Upstream test entry points and commands | `docs/testing.md:9-35`; `test/all:17-39`; `test/shell:23-36,49-60`; `test/headless:1-17,166-175`; `test/acceptance:1-8,41-65`; `test/ci-vm:1-16,83-96`; `agents/skills/acceptance-tests.md:1-21` | `./test/all` runs `test/cli` then `test/shell` (continuing after suite failure); `test/shell` runs `test/shell.d/*-test.sh` except `base-test.sh`, supports `--group` (`all`, `noncomp`, `comp`, `exclusive`) and `--shard K/N`; `./test/headless <cmd>` starts a private nested Hyprland on `HEADLESS-1` 1920×1080; acceptance (`test/acceptance`) is excluded from `test/all` and runs in a live/disposable VM; `test/ci-vm <image_dir> <sources_dir> <out_dir>` boots a QEMU VM image and runs `./test/all` in its desktop session. Upstream acceptance docs require a disposable VM through `omarchy-iso`. | `OUT OF SCOPE/UNVERIFIED` (not executed; Pikes has no Hyprland or fixture shell session—M1.5 has only a bounded Pikes QML slice in real Quickshell) | Adopt only tests applicable to Pikes contracts; run inside bounded lab/disposable VM, never on host; report unavailable commands explicitly and keep heavyweight suites local until a gate is enabled. |
| Upstream test isolation notes | `docs/testing.md:31,49-76,80-100`; `test/headless:11-17,56-158`; `test/shell:213-225,242-252`; `test/shell.d/base-test.sh:68-127`; `test/acceptance:18-34`; `test/ci-vm:14-16,56-62` | Shell tests use fake `$HOME`, unsets `XDG_CONFIG_HOME`/`XDG_CACHE_HOME`/`XDG_DATA_HOME`/`XDG_STATE_HOME`, stub `bin/` on `PATH`, real `OMARCHY_PATH=$ROOT`, and `require_compositor`/`require_quickshell` skip without a reachable compositor/Quickshell. `test/shell` sources `test/headless`, starts nested Hyprland on a short `/tmp/oh.XXXXXX` runtime path, creates `HEADLESS-1`, removes host-backed `WAYLAND-*` outputs, fails closed if it cannot isolate, and supports `OMARCHY_TEST_USE_LIVE_COMPOSITOR=1` only in a disposable VM. `compositor_reachable` checks the Wayland socket and `hyprctl -j monitors` (with `HYPRLAND_INSTANCE_SIGNATURE`) and sets `ulimit -c 0`. CI VM records kernel/oomd logs. | `OUT OF SCOPE/UNVERIFIED` | Mirror these isolation rules in the Pikes lab: private runtime/home, network disabled, resource limits, no host sockets; use a disposable VM/nested compositor for real login/DRM tests; record failure/oom evidence, not exit code alone. |
| Upstream Python usage | `default/input-methods/configure.py`, `default/input-methods/indicator.py:52,88`, `default/input-methods/typing_setup.py:54-55,198-231`, `default/nautilus-python/extensions/localsend.py`, `default/nautilus-python/extensions/transcode.py`, `shell/plugins/agents/collectors.py`, `shell/plugins/panels/dropbox/status.py`, `shell/plugins/polkit/requester.py`, `shell/plugins/services/idle/screensaver.py:1-50`, `test/acceptance.d/input-method-notifications.py`, `test/acceptance.d/input-method-state.py`, `test/shell.d/agent_usage_fixtures.py`, `test/shell.d/input-acceptance-checks.py`, `test/shell.d/input-method-checks.py`, `test/shell.d/qml-text-format-scan.py`, `test/shell.d/typing-setup-checks.py`, `test/shell.d/fixtures/network-captive-dns/test_captive_dns.py`, `test/shell.d/fixtures/tray-menu-activation/mock-sni.py` | Observed 18 `.py` files in the fixture (all listed in the source column), covering runtime collectors/idle/input-method/Nautilus scripts plus acceptance and shell test helpers; `docs/testing.md:53,57,64` also documents Python fixtures, and many `python3` invocations appear in `test/shell.d/*` (e.g. `update-lock-test.sh:442`, `network-test.sh:385,754`, `qml-text-format-test.sh:31,35`, `polkit-test.sh:312`). `shell/Commons/InputMethodState.qml:84` invokes the Python `default/input-methods/indicator.py`. | `OUT OF SCOPE/UNVERIFIED` — observed upstream fact only; Pikes forbids Python and does not execute these | Do not run upstream Python in Pikes work; if a test behavior must be ported, implement it in Rust/POSIX sh with an explicit reason, or skip with a recorded reason. |
| Upstream shell JS/Node unit tests | `docs/testing.md:121-147`; `test/shell.d/base-test.sh:566` (`require_command node`) | Shell keeps pure logic in `.js` modules (CommonJS guarded exports) and `run_node_test` pipes a prelude/heredoc to `node`; roughly a quarter of shell tests use this. Upstream also uses `node` for the shell tests; Pikes has no Node dependency. | `OUT OF SCOPE/UNVERIFIED` | Only if JS model contracts are ported to Rust; otherwise record SKIP with reason. |
| Upstream `AGENTS.md` | `/usr/share/omarchy/AGENTS.md` absent; `find` found `agents/skills/*.md` only; `docs/testing.md:3-7` references `agents/skills/acceptance-tests.md`; `default/agents/skills/omarchy-make-app/SKILL.md:62` refers to “Omarchy’s AGENTS.md” | The root `AGENTS.md` is **not present** in the sparse fixture (root file count is 0; `wc` on it failed). Upstream agent guidance present is limited to `agents/skills/*.md`. | `OUT OF SCOPE/UNVERIFIED` | To audit `AGENTS.md`, fetch the full pinned repo at commit `470ba00c...` in a separately approved, network-enabled step; do not infer its contents from other files. |

## Missing / unavailable in the sparse fixture

- `/usr/share/omarchy/AGENTS.md` is absent; the root contains zero files and only directories.
- Sparse checkout paths outside `/bin /default /config /shell /test /docs /agents /migrations /manual /themes/*/colors.toml` are absent: `install/`, `.github/`, root `README.md`, and `omarchy-pkgs/` were not present. Tests referencing `install/provisioning/console-font.py` (`test/shell.d/provision-owner-keyboard-test.sh:906`) therefore cannot resolve in this fixture.
- Themes contain 24 files, all `colors.toml`; **0** `shell.toml`, `hyprland.lua`, or image/wallpaper assets exist under `themes/`, so theme overrides and assets are unverified. `default/themed/*.tpl` templates are present.
- `bin/omasnap` is absent (`find` returned 0), while `bin/omarchy-capture-screenshot:27` execs `omasnap`; the command is an external dependency in this fixture.
- External executables referenced by Omarchy scripts (for example `quickshell`, `Hyprland`, `hyprctl`, `slurp`, `gpu-screen-recorder`, `wf-recorder`, `fcitx5`, `socat`, `psql`/`jq`, Python, Node) are outside the repository fixture and were **not executed** during this M0 audit. M1.5 later added the pinned Arch `quickshell 0.3.2-1` package to the lab image and ran it with a Pikes-authored QML slice (see M1.5 status above); D143/D144 later ran the real unmodified shell (`quickshell`) and a new external `pikes-compat-hypr` adapter in bounded courts; D155 adds a bounded external `hyprctl` multi-call shim via a private temp PATH symlink in the real-shell court (the `hyprctl` package and general `hyprctl` stay absent/NOT RUN, and `socat` remains absent); the other executables and all fixture Python/Node tests remain unexecuted.
- The fixture is a sparse checkout by design (`lab/omarchy.lock:4`); counts quoted here (for example 706 `hyprctl` matching lines in 233 files, 156 QML, 49 JS, 37 manifests, 698 `bin/` entries, 1245 files within depth 2) describe only the fixture, not the full Omarchy repository.

## Observed facts vs hypotheses

**Directly observed (source or file presence checked in the container):**

- The pinned fixture is sparse (`lab/omarchy.lock:4`; root listing), `/usr/share/omarchy/AGENTS.md` is missing, themes contain only 24 `colors.toml` files, and `bin/omasnap` is absent.
- Omarchy’s desktop is a single long-lived Quickshell process (`shell/README.md:3`; `shell/shell.qml:1-37`) hosting plugins with manifests (`shell/plugins/README.md:3-49`; 37 `manifest.json` files) and a custom Unix socket IPC transport (`shell/shell.qml:1897-1929`; `bin/omarchy-shell:66-76,86,114`) plus `qs ipc` fallback.
- The shell exposes `shell` and `image-selector` targets, many plugin targets, and methods including `ping`, `desktopReady`, `summon`, `hide`, `toggle`, `call`, `rescanPlugins`, `reloadConfig`, and `applyTheme` (`shell/shell.qml:1938-2235`; `docs/omarchy-shell.md:117-151`).
- Hyprland integration is both command-line (`hyprctl` query/mutate commands, 706 matching lines/233 files observed in the sparse fixture) and event/socket based: `.socket2.sock` is consumed directly by `omarchy-hyprland-monitor-watch` with `socat` (`bin/omarchy-hyprland-monitor-watch:22,298,314-343`) and referenced by tests/tools; Quickshell consumes `Hyprland` raw events such as `configreloaded`, `screencast`, `activelayout`, `fullscreen`, `activewindowv2`, `workspacev2`, etc. (`shell/plugins/notifications/Service.qml:134-146`; `shell/plugins/services/remote-session/Service.qml:63-71`; `shell/Commons/Style.qml:524-529`; list above).
- Shell/config explicitly uses layer-shell (`WlrLayershell` namespaces/layers/keyboard focus in many QML files; `default/hypr/apps/omarchy-shell.lua:1-2` says bar/menu/popouts are layer-shell), `ext-session-lock` (`shell/plugins/lock/Service.qml:124-129,492-558`), `IdleMonitor` (`shell/plugins/services/idle/Service.qml:273-281`), `ToplevelManager` (`shell/services/AppLibrary.qml:4,279,285,403,408`; `shell/plugins/bar/widgets/ActiveWindow.qml:2,12`), and `ext-image-copy-capture`/screencopy references (`shell/plugins/services/remote-session/Service.qml:59-70`; `RemoteSessionModel.js:1-8`; `config/hypr/xdph.conf:1-4`).
- Portal configuration (`config/xdg-desktop-portal/hyprland-portals.conf:1-4`; `config/hypr/xdph.conf:1-4`), screen-share preview picker config (`config/hyprland-preview-share-picker/config.yaml:1-6,63-66`), and portal consumers (`bin/omarchy-file-select:74-112`; `bin/omarchy-realtime-repair:131-153`) are present.
- Fcitx5 environment/config and DBus/IPC switching are present (`default/environment.d/10-omarchy-fcitx.conf:1-4`; `config/fcitx5/config:1-21`; `shell/Commons/InputMethodState.qml:57-66`; `bin/omarchy-input-method:9-21`), including an upstream `/usr/bin/python3 default/input-methods/configure.py` call at `bin/omarchy-input-method:21`.
- Clipboard uses `wl-paste`/`wl-copy` (`shell/plugins/clipboard/Clipboard.qml:453,465`; `capture.sh:32,137,143`; `persist.sh:10,17,24`); XWayland is configured (`default/hypr/windows.lua:5-16`; `default/hypr/envs.lua:42-44`); no literal occurrences of pointer-constraint/relative-pointer, `xdg-output`, or accessibility protocols were found in the inspected paths.
- Upstream tests use bash and Python extensively: 18 `.py` files under the fixture; many `python3` invocations/heredocs in `test/shell.d/*`; `docs/testing.md:53,57,64` documents Python fixtures; `screensaver.py` owns `org.freedesktop.ScreenSaver`; `base-test.sh:566` requires Node for JS unit tests; `test/shell` uses nested headless Hyprland isolation (`test/headless:1-17,89-158`; `test/shell:213-225`). `AGENTS.md` is missing.
- M1.1 lab observation (not the Omarchy fixture source): unmodified `foot 1.29.0-2` starts under Pikes headless software output once a minimal `wl_data_device_manager` v3 global, compositor v5/seat v5/subcompositor presence, xdg-shell v1 toplevel handling and a basic-US static keymap exist; foot logs non-fatal warnings for optional globals it does not find (primary selection, XDG activation, fractional scaling, server-side cursors, toplevel icon, text input/IME). At M1.1 foot required `wl_data_device_manager` at startup even though Pikes then implemented no clipboard data transfer; D121/D124–D127 implement the lean serial-authorized selection/primary mediation subset with deterministic clients and real pinned `wl-clipboard 2.3.0` (`wl-copy`/`wl-paste`/`--watch`) in isolated container/guest sessions; D184 adds the stock Omarchy clipboard plugin text path in the real unmodified shell (`omarchy-court-1798546757` PASS 9/0) while image/sweep/persist/differential gate remain OPEN. Only foot is tested; the Omarchy shell still needs layer-shell, physical/login seat, Hyprland/Quickshell integration and many missing protocols.
- M1.2 lab observation (not the Omarchy fixture source): under opt-in `--wm`, two unmodified `foot 1.29.0-2` terminals receive tile-size/`activated` xdg_toplevel configures (160×240 columns) and round their committed buffers to their cell grid (observed 156×234); real PTY proof files show `ab`/`cd` routed to the focused terminal through authority-consumed Alt shortcuts, and idle/active worker kills restore byte-exact layout/workspace/focus pixels with hidden-workspace snapshots retained. D185 adds bounded keyboard resize of tiled windows (pinned `SUPER+code:20/21` relative binds; real foot 1.29.0 geometry `12+141,167+141 -> 12+41,67+241 -> 12+141,167+141` with boundary pixel oracle, worker-kill preservation and lock suppression, `usability-court-1798548826`/`-1798548841` PASS 1/1). This is minimal keyboard tiling/focus/workspaces/resize in the bounded headless lab, not Omarchy/Hyprland/Quickshell compatibility or a production WM.
- M1.5 lab observation (not the Omarchy fixture source): real unmodified `quickshell 0.3.2-1` (pinned Arch package, Qt6 6.12.1 runtime, software Qt Quick backend) runs a Pikes-authored minimal `ShellRoot`/`PanelWindow` QML slice on the headless output as a 24 px top layer-shell bar (namespace `pikes-omarchy-slice`, usable area `(0,24,320,216)`), reading workspace/focus/lock/theme state from `pikes omarchy-adapter --watch` and switching workspace from a QML `MouseArea` click. With two unmodified `foot 1.29.0-2` terminals and the authority's fail-closed lock fixture, idle/active/locked presentation-worker SIGKILLs restore byte-exact desktop/lock frames and keep Quickshell/adapter/foot PIDs and all Wayland connections unchanged while typing continues. A non-fatal Quickshell package warning (built against Qt 6.12.0, system 6.12.1) was observed. This proves only the closed adapter subset + minimal slice, not the fixture Omarchy shell/plugin/IPC/Hyprland stack.
- D150 lab observation (not the Omarchy fixture source): the authority advertises bounded
  `hyprland_global_shortcuts_manager_v1` v1 from the official XML; the real
  unmodified shell registers exactly 46 shortcuts over the protocol with
  `warn_global_shortcut_protocol=0` in all four real-shell leaves of
  `omarchy-court-1798496608` PASS 5/0 and no shell errors. Default
  `tests/hyprland_global_shortcuts.rs` (2 tests) verifies duplicate
  `already_taken`, bounds, manager/shortcut destroy, disconnect, lock
  suppression/release cleanup, worker preservation and adapter global-wire
  trigger with exact pressed/released split realtime timestamps. The real Lua
  adapter court `lua-adapter-court-1798496600` PASS 1/0 installs the pinned
  unmodified Omarchy config's global binds (`records=140 native=44 aliases=58
  globals=38 skipped=112`, `global:51` gone; `keys_unsupported:13`,
  `option_unsupported:38`). At D150 shells ran with the Hypr IPC adapter only,
  so a combined real-shell+Lua live global-shortcut trigger was not exercised;
  D151 closes this below. No general Hyprland dispatch/Lua, `hyprctl`,
  `ext-idle-notify-v1` or physical claim.
- D151 lab observation (not the Omarchy fixture source): the combined
  real-shell + pinned Omarchy Lua live global-shortcut court
  `unmodified_omarchy_shell_global_shortcut_opens_menu` runs the isolated
  byte-verified pinned config copy (9 files/9,383 B/FNV-1a64
  `882acb64fc679115`) through external trusted `pikes-compat-lua`, the Hypr
  IPC adapter and the unmodified pinned shell. `bindings_mode=configured`
  (`records=140 native=44 aliases=58 globals=38 skipped=112`), 46 registered
  shortcuts and `warn_global_shortcut_protocol=0`; synthetic `SUPER + SPACE`
  (modifiers 64, keycode 57, press/release consumed, no `qs ipc` summon/hide
  for opening) fires the real shell `GlobalShortcut.pressed`, opening menu
  overlay `1:11` order 5 geometry `0,0,320,240` at output hash
  `0xda11c57e5b5866d2` (baseline `0xa00175f971e8d64b`, 76,749 px diff);
  synthetic Escape on the exclusive menu layer closes it byte-exact (0 diff).
  Worker SIGKILL epoch 1→2 preserves shell/Lua/Hypr adapter PIDs, accepted
  connections 38 / active id 1, `bindings_mode=configured`/`global_shortcuts=46`,
  and recovered baseline output (`recover_us=4426`, `recovery_wall_ms=11`);
  post-recovery `SUPER + SPACE` opens overlay `1:12` order 6 same hash/diff
  and Escape returns final baseline byte-exact. `omarchy-court-1798497197`
  PASS **6 passed / 0 failed** (62.34 s, peak 358,559,744 B, oom 0, new leaf
  `elapsed_ms=17965`); focused `shell-1798497171` PASS 1/0;
  `test-1798497270` 508 passed / 0 failed / 45 ignored (44 prior + new
  ignored court); `doctor-1798496977` PASS; `fmt-1798497194` PASS; final
  `fmt-1798497469` PASS after docs; `clippy-1798497486` PASS; budget/
  footprint NOT RUN (production `src/` unchanged). Remaining non-claims:
  second-press toggle under exclusive layer keyboard focus, general Hyprland
  dispatch/Lua, `hyprctl`, `ext-idle-notify-v1`, physical GPU/DRM/input/seat/
  login, software-headless 320x240 only, no full shell/desktop or general
  certification.
- D154/D233 lab observation (not the Omarchy fixture source): the authority
  advertises bounded `ext_idle_notifier_v1` v2 implementing both
  `get_idle_notification` and `get_input_idle_notification`, plus standard
  `zwp_idle_inhibit_manager_v1` v1 surface-bound inhibitors (D233) that
  suppress inhibit-aware idle while the surface is alive/visible, ignore
  input-only notifications, survive visibility/lock/worker-recovery changes,
  and re-arm a fresh full timeout when the last honored inhibitor releases.
  The real unmodified shell's idle service `IdleMonitor` is observed through
  `qs ipc call -- idle status` in `omarchy-court-1798503624` PASS 7/0:
  isolated config copy `screensaver=1 lock=0` yields `idle:true`/
  `inIdleCycle:true`, synthetic seat input yields `idle:false`, and the
  timeout re-arms to `idle:true` on the same shell connection; all real-shell
  leaves record `warn_idle_notify=0`. Default `tests/ext_idle_notify.rs`
  (17 tests) covers zero timeout, activity reset/resume/re-arm, multiple
  timeouts, bounds, destroy semantics, disconnect cleanup, foreign-seat
  fail-closed, lock behavior, worker SIGKILL state preservation, agent
  target-bound input exclusion and D233 inhibitor suppression/visibility/
  multi-inhibitor/limit/surface-destroy/disconnect/lock/recovery/no-wakeup
  semantics. This supersedes historical D150/D151/D144 non-claims that
  `ext-idle-notify-v1` was absent; logind/PAM inhibitor, sleep, screen saver/
  lock process orchestration and `screensaver.py` remain out of scope.
- D144 lab observation (not the Omarchy fixture source): the real unmodified pinned `/usr/share/omarchy/shell` consumes the separate external closed `pikes-compat-hypr` adapter (signature `pikes-hypr-court`) at software-headless 320x240. `Quickshell.Hyprland` connects (`warn_hyprland_instance_signature_unset=0`, `warn_hyprland_ipc_errors=0`, missing-socket warning 0); 5 settled base layers/usable `0,26,320,214` include dock `omarchy-dock` and notifications panel Overlay; workspace `o.workspaces.focus(2, "HEADLESS-1")` and `hl.dsp.focus({ workspace = "1" })` drive authority state with events/bar/output hash changes and byte-exact return; a real window fixture exercises focus/move/float/fullscreen/close with exact 68,480 px diff and refusals; lock refuses mutating dispatch; menu overlay and worker SIGKILL recovery restore byte-exact output (`diff_pixels=0`) with unchanged shell/adapter PIDs/active connection ids (commits 86->101/scene_generation 95->110 advanced; accepted connections 45->47 due transient shell connections). `omarchy-court-1798487378` PASS 3/0, 25.74 s, container 27 s, peak 290,684,928 B, oom 0. Closed subset only at D144: `bar_pointer_click=NOT_RUN` then (D147 later applies layer/layer-popup input regions and records real bar middle-click PASS via shell ToplevelManager in `omarchy-court-1798493272`), no `hyprctl` binary/commands; bounded D150 `hyprland_global_shortcuts_v1` registration/typed bindings implemented (46 registered shortcuts, `warn_global_shortcut_protocol=0` in all four real-shell leaves of `omarchy-court-1798496608` PASS 5/0; D151 combined real-shell+Lua live trigger court `omarchy-court-1798497197` PASS 6/0) (D149 implements bounded authority `hyprland_focus_grab_manager_v1` v1 with default `tests/hyprland_focus_grab.rs` 8 tests and `warn_hyprland_focus_grab=0` in all three real unmodified-shell leaves of `omarchy-court-1798495397` PASS 5/0, including real dock-settings-menu outside-click dismissal: dock key `1:8` geometry `0,33,320,207`, open click `(160,213)`, outside click `(160,29)` -> `pointer_focus=1:6` consumed, opened hash `0x4d9b02bcb083480a`/`open_diff_pixels=18269`, closed hash returns baseline `0xaddb42e1e641ed7b`/`closed_diff_pixels=0`, reopen matches open, worker epoch 1→2 preserves grab and post-recovery outside click closes; authority `zwlr_foreign_toplevel_manager_v1` v3 D146 real-shell `ToplevelManager`/ActiveWindow court `omarchy-court-1798492589` PASS 4/0; D147 resolves bar middle-click PASS via shell ToplevelManager in `omarchy-court-1798493272`; D148 implements bounded authority `hyprland_toplevel_mapping_manager_v1` v1 with `warn_hyprland_toplevel_mapping=0` in both real unmodified-shell courts `omarchy-court-1798493913` PASS 4/0; `warn_hyprland_focus_grab=0` in all leaves of `omarchy-court-1798495397`), no `startup-cover.sock`, no DBus/PipeWire/services or full menu item functionality, no physical GPU/DRM/input/seat/login, no full desktop/drop-in certification.

**Inferences / hypotheses (not directly proven by fixture text):**

- `Quickshell.Wayland` classes map to specific wire protocols: `WlrLayershell` → `zwlr_layer_shell_v1`, `WlSessionLock` → `ext-session-lock-v1`, `IdleMonitor` → `ext-idle-notify-v1`, `ToplevelManager` → foreign-toplevel management (or a Hyprland-provided equivalent). The fixture names the Quickshell APIs/comments, not all wire protocol strings.
- `Quickshell.Hyprland` state/events likely come from Hyprland’s IPC sockets (`.socket2.sock` and request socket), while several scripts also call `hyprctl` directly; the exact split inside Quickshell is not visible in this checkout.
- Ordinary applications and the shell assume standard `wl_compositor`/`xdg-shell` and `wl_seat` semantics; no explicit `xdg-shell` or `wl_seat` spelling was found in the inspected Omarchy files.
- Fractional scaling is desired by configuration and policy (`config/hypr/monitors.lua:18-23`; `default/firefox/policies.json:22-25`) and `wp_fractional_scale_v1`/viewporter is a likely future requirement, but those protocol names are not present in the fixture.
- `omasnap`, `gpu-screen-recorder`, `wf-recorder`, `slurp`, Quickshell, and Hyprland are external runtime dependencies; their actual availability/behavior was not tested here because only source inspection was performed and the lab image packages are pinned minimal.
- Pikes hosts the unmodified Omarchy shell only in bounded software-headless courts: D143 observes 4 layers and D144 (with the separate external closed Hyprland IPC subset in §54) observes 5 layers including dock and `Quickshell.Hyprland` connected (`omarchy-court-1798487378` PASS 3/0), but the shell still needs a physical/login seat/input stack, `hyprctl` binary/commands (D149 implements bounded authority `hyprland_focus_grab_manager_v1` v1 with `warn_hyprland_focus_grab=0` in all real-shell leaves of `omarchy-court-1798495397` PASS 5/0 including real dock-settings-menu outside-click dismissal; D150 implements bounded authority `hyprland_global_shortcuts_manager_v1` v1 with 46 registered shortcuts and `warn_global_shortcut_protocol=0` in all four real-shell leaves of `omarchy-court-1798496608` PASS 5/0; D151 combined real-shell+Lua live trigger court `omarchy-court-1798497197` PASS 6/0; authority-level wlr foreign-toplevel v3 has real unmodified-shell `ToplevelManager`/ActiveWindow evidence `omarchy-court-1798492589` PASS 4/0; D147 resolves bar middle-click PASS via shell ToplevelManager in `omarchy-court-1798493272`; D148 implements bounded authority `hyprland_toplevel_mapping_manager_v1` v1 with `warn_hyprland_toplevel_mapping=0` in `omarchy-court-1798493913` PASS 4/0), startup-cover, DBus/PipeWire/services, full menu item functionality and many other protocols; the matrix records those as `NOT IMPLEMENTED` rather than implying compatibility. The M1 seat is synthetic/headless (temporary control-socket injection, minimal static keymap, minimal deterministic focus) and makes no physical input or lock claim.

## Commands used for this audit

All container inspection commands were run from the repository root as `./lab/run shell -- sh -c '...'` (read-only, network disabled). Host-side reads were limited to `lab/run`, `lab/omarchy.lock`, `lab/image.lock`, `lab/manifest.env`, `Cargo.toml`, and Pikes source files via the editor; Pikes source checks were repeated inside the container (`/pikes`) as listed below.

```sh
./lab/run shell -- sh -c 'echo OK; ls -la /usr/share/omarchy; find /usr/share/omarchy -maxdepth 2 -type f | wc -l; cat /etc/pikes-lab-omarchy 2>/dev/null || true'
./lab/run shell -- sh -c 'find /usr/share/omarchy -maxdepth 2 -type d | sort; echo "=== shell ==="; find /usr/share/omarchy/shell -maxdepth 4 -type f | sort; echo "=== docs ==="; wc -l /usr/share/omarchy/docs/* 2>/dev/null | sort -n'
./lab/run shell -- sh -c 'echo "=== bin count ==="; find /usr/share/omarchy/bin -maxdepth 1 -type f | wc -l; find /usr/share/omarchy/bin -maxdepth 1 -type f -printf "%f\n" | sort; echo "=== default ==="; find /usr/share/omarchy/default -maxdepth 2 -type f | sort | head -120'
./lab/run shell -- sh -c 'ls -l /usr/share/omarchy/docs /usr/share/omarchy/test /usr/share/omarchy/test/* /usr/share/omarchy/agents /usr/share/omarchy/shell 2>&1; echo ===; wc -l /usr/share/omarchy/docs/* /usr/share/omarchy/AGENTS.md /usr/share/omarchy/shell/README.md /usr/share/omarchy/shell/plugins/README.md 2>&1'
./lab/run shell -- sh -c 'echo "=== grep hyprctl counts ==="; grep -rl "hyprctl" /usr/share/omarchy 2>/dev/null | wc -l; grep -rn "hyprctl" /usr/share/omarchy --include="*" 2>/dev/null | wc -l; echo "=== top dirs ==="; grep -rl "hyprctl" /usr/share/omarchy 2>/dev/null | awk -F/ "{print \$5}" | sort | uniq -c | sort -rn'
./lab/run shell -- sh -c 'for f in /usr/share/omarchy/AGENTS.md /usr/share/omarchy/shell/README.md /usr/share/omarchy/shell/plugins/README.md /usr/share/omarchy/docs/testing.md /usr/share/omarchy/docs/omarchy-shell.md; do if [ -f "$f" ]; then echo "PRESENT $f $(wc -l < "$f") lines"; else echo "MISSING $f"; fi; done; echo "=== root files ==="; ls -la /usr/share/omarchy; echo "=== shell/services ==="; ls -la /usr/share/omarchy/shell/services; echo "=== plugins dirs ==="; find /usr/share/omarchy/shell/plugins -maxdepth 1 -mindepth 1 -type d -printf "%f\n" | sort'
./lab/run shell -- sh -c 'echo "=== AGENTS search ==="; find /usr/share/omarchy -maxdepth 3 -iname "AGENTS*" -o -iname "*.md" | sort; echo "=== agents dir ==="; find /usr/share/omarchy/agents -type f | sort'
./lab/run shell -- sh -c 'sed -n "1,100p" /usr/share/omarchy/docs/testing.md | cat -n'
./lab/run shell -- sh -c 'sed -n "101,191p" /usr/share/omarchy/docs/testing.md | cat -n | sed "s/^/L+100 /"'
./lab/run shell -- sh -c 'echo "=== shell/README ==="; cat -n /usr/share/omarchy/shell/README.md; echo "=== plugins/README 1-80 ==="; sed -n "1,80p" /usr/share/omarchy/shell/plugins/README.md | cat -n'
./lab/run shell -- sh -c 'sed -n "81,138p" /usr/share/omarchy/shell/plugins/README.md | cat -n | sed "s/^/L+80 /"'
./lab/run shell -- sh -c 'sed -n "1,150p" /usr/share/omarchy/docs/omarchy-shell.md | cat -n'
./lab/run shell -- sh -c 'sed -n "151,300p" /usr/share/omarchy/docs/omarchy-shell.md | awk "{printf \"%d\t%s\n\", NR+150, \$0}"'
./lab/run shell -- sh -c 'sed -n "301,468p" /usr/share/omarchy/docs/omarchy-shell.md | awk "{printf \"%d\t%s\n\", NR+300, \$0}"'
./lab/run shell -- sh -c 'echo "=== shell.qml first 120 ==="; sed -n "1,120p" /usr/share/omarchy/shell/shell.qml | cat -n'
./lab/run shell -- sh -c 'echo "=== shell/config/default hyprctl matches ==="; grep -rn "hyprctl" /usr/share/omarchy/shell /usr/share/omarchy/config /usr/share/omarchy/default /usr/share/omarchy/agents 2>/dev/null | wc -l; grep -rn "hyprctl" /usr/share/omarchy/shell /usr/share/omarchy/config /usr/share/omarchy/default /usr/share/omarchy/agents 2>/dev/null'
./lab/run shell -- sh -c 'echo "=== hyprctl subcommand frequency across fixture ==="; grep -rhoE "hyprctl[[:space:]]+(-j[[:space:]]+)?[a-z-]+" /usr/share/omarchy 2>/dev/null | sed -E "s/[[:space:]]+/ /g" | sort | uniq -c | sort -rn | head -60'
./lab/run shell -- sh -c 'echo "=== config/hypr ==="; find /usr/share/omarchy/config/hypr -type f | sort; echo "=== default/hypr ==="; find /usr/share/omarchy/default/hypr -maxdepth 2 -type f | sort; echo "=== config/omarchy ==="; find /usr/share/omarchy/config/omarchy -maxdepth 2 -type f | sort; echo "=== default/omarchy ==="; find /usr/share/omarchy/default/omarchy -maxdepth 2 -type f | sort'
./lab/run shell -- sh -c 'echo "=== bin hyprctl files ==="; grep -rl "hyprctl" /usr/share/omarchy/bin | sort; echo "=== sample bin hyprctl lines ==="; grep -rn "hyprctl" /usr/share/omarchy/bin | grep -E "monitors|dispatch|clients|reload|getoption|keyword|workspaces|activeworkspace|devices|layers|binds|output|eval|setenv|configerrors|switchxkblayout" | head -60'
./lab/run shell -- sh -c 'echo "=== Hyprland API/IPC in shell ==="; grep -rnE "Hyprland\.|HyprlandConnection|socket2|HYPRLAND_INSTANCE_SIGNATURE|\.socket|hyprland/" /usr/share/omarchy/shell 2>/dev/null | head -80'
./lab/run shell -- sh -c 'echo "=== protocol/global keywords in shell+config+default ==="; grep -rnE "layer-shell|LayerShell|WlSessionLock|wlr-|xdg-output|fractional|screencopy|ext-session|ext-session-lock|idle-inhibit|idle-notify|foreign-toplevel|wlr-foreign|xdg-desktop-portal|portal|gamma|wlr-gamma|virtual-keyboard|input-method|text-input|data-device|clipboard|primary-selection|relative-pointer|pointer-constraint|xwayland|Xwayland" /usr/share/omarchy/shell /usr/share/omarchy/config /usr/share/omarchy/default /usr/share/omarchy/bin 2>/dev/null | wc -l'
./lab/run shell -- sh -c 'echo "=== Quickshell imports ==="; grep -rhoE "import Quickshell[A-Za-z0-9_.]*" /usr/share/omarchy/shell | sort | uniq -c | sort -rn; echo "=== WlSessionLock / layer refs ==="; grep -rnE "WlSessionLock|LayerShell|Wlr|layerShell|wlr-layer|Quickshell\.Wayland" /usr/share/omarchy/shell 2>/dev/null | head -40'
./lab/run shell -- sh -c 'echo "=== shell.qml IpcHandler ==="; grep -nE "IpcHandler|IpcTarget|target:|function (ping|desktopReady|summon|hide|toggle|call|rescanPlugins|reloadConfig|applyTheme|cycleInput|setPluginEnabled|listPlugins|listShellConfig|debugBarGeometry)" /usr/share/omarchy/shell/shell.qml | head -80; echo "=== ShellIpc/IpcRegistry ==="; cat -n /usr/share/omarchy/shell/Commons/ShellIpc.qml | head -80; echo "=== IpcRegistry ==="; cat -n /usr/share/omarchy/shell/Commons/IpcRegistry.qml | head -80'
./lab/run shell -- sh -c 'echo "=== lock Service ==="; grep -nE "WlSessionLock|SessionLock|ext-session|Pam|lock|Hyprland\.dispatch|wlr" /usr/share/omarchy/shell/plugins/lock/Service.qml | head -60; echo "=== lock manifest ==="; cat -n /usr/share/omarchy/shell/plugins/lock/manifest.json; echo "=== idle service ==="; find /usr/share/omarchy/shell/plugins/services -maxdepth 2 -type f | sort | head -60'
./lab/run shell -- sh -c 'echo "=== shell plugins manifest summary ==="; for f in $(find /usr/share/omarchy/shell/plugins -maxdepth 2 -name manifest.json | sort); do printf "%s: " "$f"; tr -d "\n" < "$f" | sed -E "s/[[:space:]]+/ /g" | cut -c1-200; echo; done | head -50'
./lab/run shell -- sh -c 'echo "=== WlSessionLock refs ==="; grep -rn "WlSessionLock" /usr/share/omarchy/shell; echo "=== lock Service.qml lines 1-90 ==="; sed -n "1,90p" /usr/share/omarchy/shell/plugins/lock/Service.qml | cat -n'
./lab/run shell -- sh -c 'echo "=== idle Service ==="; cat -n /usr/share/omarchy/shell/plugins/services/idle/Service.qml | head -140; echo "=== idle manifest ==="; cat -n /usr/share/omarchy/shell/plugins/services/idle/manifest.json'
./lab/run shell -- sh -c 'echo "=== config/xdg-desktop-portal ==="; find /usr/share/omarchy/config/xdg-desktop-portal -type f | sort; for f in $(find /usr/share/omarchy/config/xdg-desktop-portal -type f | sort); do echo "--- $f"; cat -n "$f"; done; echo "=== preview-share-picker ==="; find /usr/share/omarchy/config/hyprland-preview-share-picker -type f | sort; echo "=== xdph ==="; cat -n /usr/share/omarchy/config/hypr/xdph.conf'
./lab/run shell -- sh -c 'echo "=== portal/screencopy/capture refs ==="; grep -rnE "xdg-desktop-portal|portal|screencopy|wlr-screencopy|grim|slurp|wf-recorder|gpu-screen-recorder|screenrecord|pipewire|ScreenCast|org.freedesktop.portal|RemoteDesktop" /usr/share/omarchy/shell /usr/share/omarchy/config /usr/share/omarchy/default /usr/share/omarchy/bin 2>/dev/null | head -90'
./lab/run shell -- sh -c 'echo "=== xwayland refs ==="; grep -rniE "xwayland" /usr/share/omarchy/config /usr/share/omarchy/default /usr/share/omarchy/shell /usr/share/omarchy/bin 2>/dev/null | head -40; echo "=== input-method / fcitx refs ==="; grep -rniE "fcitx|input-method|text-input|virtual-keyboard|ime" /usr/share/omarchy/config /usr/share/omarchy/default/hypr /usr/share/omarchy/default/input-methods /usr/share/omarchy/bin/omarchy-input-method 2>/dev/null | head -60'
./lab/run shell -- sh -c 'echo "=== relative-pointer / pointer constraints / cursor ==="; grep -rniE "relative-pointer|relative_pointer|pointer-constraint|pointer_constraint|zwp_|zwlr_|ext_|wl_data|data-device|primary-selection|wl-clipboard|cliphist|clipboard" /usr/share/omarchy/config /usr/share/omarchy/default/hypr /usr/share/omarchy/shell /usr/share/omarchy/bin 2>/dev/null | head -80'
./lab/run shell -- sh -c 'echo "=== capture scripts refs ==="; for f in /usr/share/omarchy/bin/omarchy-capture-screenshot /usr/share/omarchy/bin/omarchy-capture-region /usr/share/omarchy/bin/omarchy-capture-screenrecording /usr/share/omarchy/bin/omarchy-clipboard-paste-text /usr/share/omarchy/bin/omarchy-clipboard-open; do echo "--- $f"; grep -nE "grim|slurp|wf-recorder|gpu-screen|wl-copy|wl-paste|hyprctl|omarchy-shell|screencopy|satty|swappy|ffmpeg|pipewire" "$f" | head -25; done'
./lab/run shell -- sh -c 'echo "=== remote-session ==="; cat -n /usr/share/omarchy/shell/plugins/services/remote-session/Service.qml | head -100; echo "=== preview share picker config ==="; cat -n /usr/share/omarchy/config/hyprland-preview-share-picker/config.yaml; echo "=== share bindings ==="; grep -rnE "share|screenrecord|screenshot|capture" /usr/share/omarchy/default/hypr/bindings.lua /usr/share/omarchy/default/hypr/bindings/*.lua /usr/share/omarchy/config/hypr/bindings.lua | head -50'
./lab/run shell -- sh -c 'echo "=== uwsm ==="; find /usr/share/omarchy/default/uwsm -type f | sort; for f in $(find /usr/share/omarchy/default/uwsm -type f | sort); do echo "--- $f"; cat -n "$f" | head -80; done; echo "=== wayland-sessions ==="; find /usr/share/omarchy/default/wayland-sessions -type f | sort; for f in $(find /usr/share/omarchy/default/wayland-sessions -type f | sort); do echo "--- $f"; cat -n "$f"; done; echo "=== environment.d ==="; find /usr/share/omarchy/default/environment.d -type f | sort; for f in $(find /usr/share/omarchy/default/environment.d -type f | sort); do echo "--- $f"; cat -n "$f"; done'
./lab/run shell -- sh -c 'echo "=== config/hypr/autostart.lua ==="; cat -n /usr/share/omarchy/config/hypr/autostart.lua; echo "=== config/hypr/hyprland.lua ==="; cat -n /usr/share/omarchy/config/hypr/hyprland.lua; echo "=== config/hypr/bindings.lua (first 40) ==="; cat -n /usr/share/omarchy/config/hypr/bindings.lua | head -40; echo "=== default/hypr/autostart.lua ==="; cat -n /usr/share/omarchy/default/hypr/autostart.lua | head -120'
./lab/run shell -- sh -c 'echo "=== omarchy-launch-shell ==="; cat -n /usr/share/omarchy/bin/omarchy-launch-shell; echo "=== omarchy-shell (first 160) ==="; cat -n /usr/share/omarchy/bin/omarchy-shell | head -160'
./lab/run shell -- sh -c 'echo "=== omarchy-shell socket/ipc refs ==="; grep -nE "sock|socket|ipc|IPC|XDG_RUNTIME_DIR|OMARCHY_SHELL_IPC|qs ipc|ncat|socat" /usr/share/omarchy/bin/omarchy-shell | head -80; echo "=== default/hypr/omarchy.lua ==="; cat -n /usr/share/omarchy/default/hypr/omarchy.lua | head -120'
./lab/run shell -- sh -c 'echo "=== ShellIpc targets ==="; grep -rn "ShellIpc {" /usr/share/omarchy/shell | head -60; echo "=== target: lines ==="; grep -rn "target:" /usr/share/omarchy/shell | head -80'
./lab/run shell -- sh -c 'echo "=== Wayland protocol API symbols ==="; grep -rnE "IdleMonitor|WlSessionLockSurface|WlSessionLock|WlrLayershell|Screencopy|ScreencopyView|WlrLayer|WlrKeyboardFocus|Quickshell\.Wayland" /usr/share/omarchy/shell/shell.qml /usr/share/omarchy/shell/plugins/services/idle/Service.qml /usr/share/omarchy/shell/plugins/lock/Service.qml /usr/share/omarchy/shell/plugins/bar/Bar.qml /usr/share/omarchy/shell/plugins/background/Background.qml 2>/dev/null | head -80'
./lab/run shell -- sh -c 'echo "=== notifications Service key lines ==="; grep -nE "NotificationServer|Notifications|org\.freedesktop\.Notifications|Quickshell\.Services\.Notifications|ShellIpc|target:|function (ping|dismiss|clear|refresh)" /usr/share/omarchy/shell/plugins/notifications/Service.qml | head -60; echo "=== notifications manifest ==="; cat -n /usr/share/omarchy/shell/plugins/notifications/manifest.json; echo "=== polkit ==="; grep -nE "PolkitAgent|Quickshell.Services.Polkit|WlrLayershell|ShellIpc|target:|function " /usr/share/omarchy/shell/plugins/polkit/PolkitAgent.qml | head -50'
./lab/run shell -- sh -c 'echo "=== raw events & socket refs ==="; grep -rnE "onRawEvent|event\.name|rawEvent|configreloaded|screencast|hyprland.*sock|socket2|\.socket|startup-cover\.sock|restart-cover\.sock" /usr/share/omarchy/shell /usr/share/omarchy/docs /usr/share/omarchy/default/hypr 2>/dev/null | head -80; echo "=== RemoteSessionModel ==="; cat -n /usr/share/omarchy/shell/plugins/services/remote-session/RemoteSessionModel.js | head -80'
./lab/run shell -- sh -c 'echo "=== notify raw events 130-160 ==="; sed -n "130,160p" /usr/share/omarchy/shell/plugins/notifications/Service.qml | awk "{printf \"%d\t%s\n\", NR+129, \$0}"; echo "=== bar raw events 1820-1860 ==="; sed -n "1820,1860p" /usr/share/omarchy/shell/plugins/bar/Bar.qml | awk "{printf \"%d\t%s\n\", NR+1819, \$0}"; echo "=== style raw events 500-545 ==="; sed -n "500,545p" /usr/share/omarchy/shell/Commons/Style.qml | awk "{printf \"%d\t%s\n\", NR+499, \$0}"'
./lab/run shell -- sh -c 'echo "=== lock shellipc 980-1040 ==="; sed -n "980,1040p" /usr/share/omarchy/shell/plugins/lock/Service.qml | awk "{printf \"%d\t%s\n\", NR+979, \$0}"; echo "=== idle shellipc 390-430 ==="; sed -n "390,430p" /usr/share/omarchy/shell/plugins/services/idle/Service.qml | awk "{printf \"%d\t%s\n\", NR+389, \$0}"; echo "=== background shellipc 370-405 ==="; sed -n "370,405p" /usr/share/omarchy/shell/plugins/background/Background.qml | awk "{printf \"%d\t%s\n\", NR+369, \$0}"'
./lab/run shell -- sh -c 'echo "=== keyword/workspaces/layers/output/configerrors/eval lines ==="; grep -rnE "hyprctl[^#\n]*(keyword|workspaces|layers|output|configerrors|eval|activeworkspace|activewindow)" /usr/share/omarchy/bin /usr/share/omarchy/default /usr/share/omarchy/shell /usr/share/omarchy/config 2>/dev/null | head -70'
./lab/run shell -- sh -c 'echo "=== capture screenshot script ==="; cat -n /usr/share/omarchy/bin/omarchy-capture-screenshot | head -120; echo "=== screenrecord portal lines ==="; sed -n "1,40p" /usr/share/omarchy/bin/omarchy-capture-screenrecording | cat -n'
./lab/run shell -- sh -c 'echo "=== test/all ==="; cat -n /usr/share/omarchy/test/all; echo "=== test/headless (1-130) ==="; cat -n /usr/share/omarchy/test/headless | head -130'
./lab/run shell -- sh -c 'echo "=== test/shell (1-140) ==="; cat -n /usr/share/omarchy/test/shell | head -140; echo "=== test/acceptance (1-90) ==="; cat -n /usr/share/omarchy/test/acceptance | head -90'
./lab/run shell -- sh -c 'echo "=== base-test key lines ==="; grep -nE "require_quickshell|require_compositor|compositor_reachable|hyprctl|python|PYTHON|run_qml_fixture|setup_scratch_shell|OMARCHY_TEST_USE_LIVE_COMPOSITOR|HEADLESS|skip \"|require_command" /usr/share/omarchy/test/shell.d/base-test.sh | head -100; echo "=== python files count/list ==="; find /usr/share/omarchy -name "*.py" -type f | wc -l; find /usr/share/omarchy/test /usr/share/omarchy/shell /usr/share/omarchy/default/input-methods -name "*.py" -type f | sort | head -80; echo "=== python3 refs in test ==="; grep -rn "python3" /usr/share/omarchy/test /usr/share/omarchy/agents/skills 2>/dev/null | head -50'
./lab/run shell -- sh -c 'find /usr/share/omarchy -name "*.py" -type f | sort'
./lab/run shell -- sh -c 'echo "=== shell services/idle screensaver.py (1-80) ==="; cat -n /usr/share/omarchy/shell/plugins/services/idle/screensaver.py | head -80; echo "=== lock Service 480-590 ==="; sed -n "480,590p" /usr/share/omarchy/shell/plugins/lock/Service.qml | awk "{printf \"%d\t%s\n\", NR+479, \$0}"'
./lab/run shell -- sh -c 'echo "=== idle IdleMonitor 265-310 ==="; sed -n "265,310p" /usr/share/omarchy/shell/plugins/services/idle/Service.qml | awk "{printf \"%d\t%s\n\", NR+264, \$0}"; echo "=== lock 120-140 / 865-905 ==="; sed -n "120,140p" /usr/share/omarchy/shell/plugins/lock/Service.qml | awk "{printf \"%d\t%s\n\", NR+119, \$0}"; sed -n "865,905p" /usr/share/omarchy/shell/plugins/lock/Service.qml | awk "{printf \"%d\t%s\n\", NR+864, \$0}"'
./lab/run shell -- sh -c 'echo "=== input method refs ==="; find /usr/share/omarchy/config/fcitx5 -type f | sort; for f in $(find /usr/share/omarchy/config/fcitx5 -type f | sort); do echo "--- $f"; cat -n "$f" | head -60; done; echo "=== bindings input-method ==="; cat -n /usr/share/omarchy/default/hypr/bindings/input-method.lua | head -100; echo "=== bin omarchy-input-method ==="; cat -n /usr/share/omarchy/bin/omarchy-input-method | head -120'
./lab/run shell -- sh -c 'echo "=== fcitx/ime in shell ==="; grep -rnE "fcitx|InputMethod|inputMethod|keyboardLayout|KeyboardLayout|switchxkblayout" /usr/share/omarchy/shell | head -70; echo "=== InputMethodState ==="; cat -n /usr/share/omarchy/shell/Commons/InputMethodState.qml | head -80; echo "=== InputDevices ==="; cat -n /usr/share/omarchy/shell/Commons/InputDevices.qml | head -80'
./lab/run shell -- sh -c 'echo "=== clipboard plugin ==="; grep -rnE "wl-copy|wl-paste|clipboard|Clipboard|data-device|selection" /usr/share/omarchy/shell/plugins/clipboard /usr/share/omarchy/default/hypr/bindings/clipboard.lua | head -80; echo "=== capture.sh ==="; cat -n /usr/share/omarchy/shell/plugins/clipboard/capture.sh | head -80; echo "=== clipboard manifest ==="; cat -n /usr/share/omarchy/shell/plugins/clipboard/manifest.json'
./lab/run shell -- sh -c 'echo "=== theme files ==="; find /usr/share/omarchy/themes -type f | head -30; echo "theme file count: $(find /usr/share/omarchy/themes -type f | wc -l)"; echo "themes: $(find /usr/share/omarchy/themes -mindepth 1 -maxdepth 1 -type d | wc -l)"; echo "non-colors files: $(find /usr/share/omarchy/themes -type f ! -name colors.toml | wc -l)"; echo "=== default/themed ==="; find /usr/share/omarchy/default/themed -maxdepth 2 -type f | sort; echo "=== config/omarchy/shell.json ==="; cat -n /usr/share/omarchy/config/omarchy/shell.json'
./lab/run shell -- sh -c 'echo "=== config/hypr/monitors.lua ==="; cat -n /usr/share/omarchy/config/hypr/monitors.lua | head -120; echo "=== config/hypr/input.lua ==="; cat -n /usr/share/omarchy/config/hypr/input.lua | head -120; echo "=== config/hypr/looknfeel.lua ==="; cat -n /usr/share/omarchy/config/hypr/looknfeel.lua | head -100'
./lab/run shell -- sh -c 'echo "=== theme set refs ==="; grep -nE "omarchy-shell|applyTheme|hyprctl|hyprland|restart-hyprctl|shell\.toml|colors\.toml" /usr/share/omarchy/bin/omarchy-theme-set | head -80; echo "=== bar IPC refs ==="; grep -nE "omarchy-shell|shell (summon|hide|toggle|call|listPlugins|listShellConfig|putBarWidget|moveBarWidget|setBarWidget|enablePlugin|setPluginEnabled)|omarchy\.bar" /usr/share/omarchy/bin/omarchy-bar | head -70'
./lab/run shell -- sh -c 'echo "=== socket2 refs ==="; grep -rn "socket2" /usr/share/omarchy/test /usr/share/omarchy/docs /usr/share/omarchy/default /usr/share/omarchy/bin /usr/share/omarchy/shell /usr/share/omarchy/agents 2>/dev/null | head -40; echo "=== HYPRLAND_INSTANCE_SIGNATURE refs (sample) ==="; grep -rn "HYPRLAND_INSTANCE_SIGNATURE" /usr/share/omarchy/test /usr/share/omarchy/docs /usr/share/omarchy/default /usr/share/omarchy/bin /usr/share/omarchy/shell 2>/dev/null | head -60'
./lab/run shell -- sh -c 'echo "=== monitor-watch ==="; cat -n /usr/share/omarchy/bin/omarchy-hyprland-monitor-watch | head -140; echo "=== session-locked ==="; cat -n /usr/share/omarchy/bin/omarchy-hyprland-session-locked | head -80; echo "=== system-lock ==="; cat -n /usr/share/omarchy/bin/omarchy-system-lock | head -90'
./lab/run shell -- sh -c 'echo "=== sessionLocked refs ==="; grep -rnE "sessionLocked|publishSessionLocked|omarchy-hyprland-session-locked|session-locked" /usr/share/omarchy/shell /usr/share/omarchy/bin /usr/share/omarchy/default/hypr /usr/share/omarchy/config/hypr 2>/dev/null | head -70; echo "=== apps/omarchy-shell.lua ==="; cat -n /usr/share/omarchy/default/hypr/apps/omarchy-shell.lua | head -80; echo "=== window-glassy ==="; cat -n /usr/share/omarchy/default/hypr/toggles/window-glassy.lua'
./lab/run shell -- sh -c 'echo "=== windows.lua 1-40 ==="; sed -n "1,40p" /usr/share/omarchy/default/hypr/windows.lua | cat -n; echo "=== envs.lua 1-80 ==="; sed -n "1,80p" /usr/share/omarchy/default/hypr/envs.lua | cat -n; echo "=== monitor-settings 85-115 ==="; sed -n "85,115p" /usr/share/omarchy/default/hypr/monitor-settings.lua | awk "{printf \"%d\t%s\n\", NR+84, \$0}"'
./lab/run shell -- sh -c 'echo "=== bindings tiling ==="; cat -n /usr/share/omarchy/default/hypr/bindings/tiling.lua | head -120; echo "=== workspace/layout comments ==="; sed -n "1,60p" /usr/share/omarchy/default/hypr/workspace-modes.lua | cat -n; echo "=== workspace-layouts ==="; sed -n "1,60p" /usr/share/omarchy/default/hypr/workspace-layouts.lua | cat -n'
./lab/run shell -- sh -c 'echo "=== protocol literal searches ==="; for p in "ext-idle" "idle-notify" "IdleInhibitor" "fractional" "xdg-output" "xdg_output" "foreign-toplevel" "foreign_toplevel" "zwlr" "zwp_" "ext_" "wlr-screencopy" "screencopy" "ext-image-copy" "text-input" "text_input" "virtual-keyboard" "virtual_keyboard" "relative-pointer" "relative_pointer" "pointer-constraint" "pointer_constraint" "data-device" "data_device" "primary-selection" "primary_selection" "accessib" "at-spi" "a11y"; do n=$(grep -rli "$p" /usr/share/omarchy/shell /usr/share/omarchy/config /usr/share/omarchy/default /usr/share/omarchy/bin /usr/share/omarchy/docs 2>/dev/null | wc -l); printf "%-26s %s files\n" "$p" "$n"; done'
./lab/run shell -- sh -c 'echo "=== actual protocol hits ==="; grep -rnE "ext-idle|idle-notify|IdleInhibitor|fractional|xdg-output|xdg_output|foreign-toplevel|foreign_toplevel|zwlr|zwp_|wlr-screencopy|ext-image-copy|text-input|text_input|virtual-keyboard|relative-pointer|pointer-constraint|data-device|primary-selection|accessib|at-spi" /usr/share/omarchy/shell /usr/share/omarchy/config /usr/share/omarchy/default /usr/share/omarchy/bin /usr/share/omarchy/docs 2>/dev/null | head -80'
./lab/run shell -- sh -c 'echo "=== shell.qml IPC methods/targets ==="; awk "NR>=1930 && NR<=2250" /usr/share/omarchy/shell/shell.qml | awk "{n=NR+1929; if (\$0 ~ /ShellIpc|target:|function /) printf \"%d\t%s\n\", n, \$0}"; echo "=== image-selector target block 1935-1990 ==="; sed -n "1935,1990p" /usr/share/omarchy/shell/shell.qml | awk "{printf \"%d\t%s\n\", NR+1934, \$0}"'
./lab/run shell -- sh -c 'echo "=== ToplevelManager / AppLibrary ==="; grep -nE "Quickshell.Wayland|ToplevelManager|Hyprland\.toplevels|Hyprland\.monitors|Hyprland\.workspaces|focusedMonitor|refreshToplevels" /usr/share/omarchy/shell/services/AppLibrary.qml /usr/share/omarchy/shell/plugins/bar/widgets/ActiveWindow.qml /usr/share/omarchy/shell/plugins/dock/Dock.qml /usr/share/omarchy/shell/plugins/notifications/Service.qml 2>/dev/null | head -70; echo "=== ActiveWindow.qml ==="; cat -n /usr/share/omarchy/shell/plugins/bar/widgets/ActiveWindow.qml | head -80'
./lab/run shell -- sh -c 'for p in "fractional" "text-input" "virtual-keyboard" "accessib" "ext_"; do echo "=== $p ==="; grep -rn "$p" /usr/share/omarchy/shell /usr/share/omarchy/config /usr/share/omarchy/default /usr/share/omarchy/bin /usr/share/omarchy/docs 2>/dev/null | cut -c1-220 | head -25; done'
./lab/run shell -- sh -c 'echo "=== monitor-watch socket/event code ==="; sed -n "140,300p" /usr/share/omarchy/bin/omarchy-hyprland-monitor-watch | awk "{printf \"%d\t%s\n\", NR+139, \$0}" | head -170'
./lab/run shell -- sh -c 'echo "=== all manifests id/kinds ==="; for f in $(find /usr/share/omarchy/shell/plugins -name manifest.json | sort); do id=$(jq -r ".id // \"-\"" "$f"); kinds=$(jq -r "(.kinds // []) | join(\",\")" "$f"); printf "%s | %s | %s\n" "${f#/usr/share/omarchy/shell/plugins/}" "$id" "$kinds"; done | head -100; echo "manifest count: $(find /usr/share/omarchy/shell/plugins -name manifest.json | wc -l)"; echo "shell qml count: $(find /usr/share/omarchy/shell -name "*.qml" | wc -l), js: $(find /usr/share/omarchy/shell -name "*.js" | wc -l)"'
./lab/run shell -- sh -c 'echo "=== shell plugin registry dirs/loading ==="; grep -nE "firstPartyPluginsDir|userPlugin|pluginsDir|manifest.json|entryPoints|kinds|omarchy-shell|ipc" /usr/share/omarchy/shell/services/PluginRegistry.qml | head -80; echo "=== shell.qml 1000-1050 (service loading/session lock bridge) ==="; sed -n "1000,1050p" /usr/share/omarchy/shell/shell.qml | awk "{printf \"%d\t%s\n\", NR+999, \$0}"'
./lab/run shell -- sh -c 'echo "=== monitor-watch 298-380 ==="; sed -n "298,380p" /usr/share/omarchy/bin/omarchy-hyprland-monitor-watch | awk "{printf \"%d\t%s\n\", NR+297, \$0}"; echo "=== base-test 60-140 ==="; sed -n "60,140p" /usr/share/omarchy/test/shell.d/base-test.sh | awk "{printf \"%d\t%s\n\", NR+59, \$0}"'
./lab/run shell -- sh -c 'echo "=== test/shell 190-330 ==="; sed -n "190,330p" /usr/share/omarchy/test/shell | awk "{printf \"%d\t%s\n\", NR+189, \$0}"'
./lab/run shell -- sh -c 'echo "=== test/ci-vm 1-100 ==="; sed -n "1,100p" /usr/share/omarchy/test/ci-vm | cat -n; echo "=== agents/skills/acceptance-tests.md 1-120 ==="; sed -n "1,120p" /usr/share/omarchy/agents/skills/acceptance-tests.md | cat -n'
./lab/run shell -- sh -c 'echo "=== shell-dev.md tests/isolation ==="; grep -nE "test/|test/shell|headless|compositor|quickshell|python|isolation|scratch|run_qml" /usr/share/omarchy/agents/skills/shell-dev.md | head -80; echo "=== prompt shell-dev first 120 ==="; sed -n "1,120p" /usr/share/omarchy/agents/skills/shell-dev.md | cat -n'
./lab/run shell -- sh -c 'echo "=== portal/xdph/no_screen_share ==="; grep -rnE "xdg-desktop-portal|org\.freedesktop\.impl\.portal|org\.freedesktop\.portal|xdg-desktop-portal-hyprland|xdph|no_screen_share|screen_share|screen-share|screen share|gliff" /usr/share/omarchy/shell /usr/share/omarchy/config /usr/share/omarchy/default /usr/share/omarchy/bin 2>/dev/null | cut -c1-220 | head -80; echo "=== menu-share ==="; cat -n /usr/share/omarchy/bin/omarchy-menu-share | head -80'
./lab/run shell -- sh -c 'echo "=== bootstrap.lua ==="; cat -n /usr/share/omarchy/default/hypr/bootstrap.lua | head -100; echo "=== paths.lua ==="; cat -n /usr/share/omarchy/default/hypr/paths.lua | head -100; echo "=== notification-send ==="; cat -n /usr/share/omarchy/bin/omarchy-notification-send | head -100'
./lab/run shell -- sh -c 'echo "=== shell IpcServer/socket refs ==="; grep -rnE "IpcServer|IpcHandler|IpcRegistry|SocketServer|UNIX-CONNECT|socat|omarchy-shell-" /usr/share/omarchy/shell 2>/dev/null | cut -c1-200 | head -80; echo "=== target names from ShellIpc blocks ==="; grep -A3 "ShellIpc {" /usr/share/omarchy/shell/plugins /usr/share/omarchy/shell/shell.qml 2>/dev/null | grep -E "target:" | sort -u'
./lab/run shell -- sh -c 'echo "=== shell.qml socket 1890-1935 ==="; sed -n "1890,1935p" /usr/share/omarchy/shell/shell.qml | awk "{printf \"%d\t%s\n\", NR+1889, \$0}"; echo "=== test/headless 130-175 ==="; sed -n "130,175p" /usr/share/omarchy/test/headless | awk "{printf \"%d\t%s\n\", NR+129, \$0}"'
./lab/run shell -- sh -c 'echo "=== notify-send/gdbus in notification-send ==="; grep -nE "notify-send|gdbus|busctl|dbus-send|Notification|org.freedesktop" /usr/share/omarchy/bin/omarchy-notification-send | head -50; echo "=== omasnap present? ==="; find /usr/share/omarchy/bin -maxdepth 1 -name "*omasnap*" -o -name "omasnap" | wc -l; echo "=== apps/system.lua 1-30 ==="; sed -n "1,30p" /usr/share/omarchy/default/hypr/apps/system.lua | cat -n; echo "=== firefox policies fractional ==="; sed -n "15,30p" /usr/share/omarchy/default/firefox/policies.json | awk "{printf \"%d\t%s\n\", NR+14, \$0}"'
./lab/run shell -- sh -c 'echo "=== ShellIpc targets ==="; for f in $(grep -rl "ShellIpc {" /usr/share/omarchy/shell | sort); do awk "/ShellIpc \\{/{found=1; next} found && /target:/{gsub(/^[[:space:]]+/, \"\"); print FILENAME \":\" FNR \": \" \$0; found=0} found && /}/{found=0}" "$f"; done | head -80; echo "=== shell qml plugin loading dirs ==="; grep -nE "firstPartyPluginsDir|userConfigPath|defaultsPath|pluginsDir|firstPartyDir" /usr/share/omarchy/shell/shell.qml /usr/share/omarchy/shell/services/PluginRegistry.qml | head -40'
./lab/run shell -- sh -c 'echo "=== default/hypr/keyboard.lua 35-125 ==="; sed -n "35,125p" /usr/share/omarchy/default/hypr/keyboard.lua | awk "{printf \"%d\t%s\n\", NR+34, \$0}"; echo "=== bin/omarchy-system-sleep-lock ==="; cat -n /usr/share/omarchy/bin/omarchy-system-sleep-lock | head -70'
./lab/run shell -- sh -c 'for p in /usr/share/omarchy/AGENTS.md /usr/share/omarchy/install /usr/share/omarchy/.github /usr/share/omarchy/README.md /usr/share/omarchy/omarchy-pkgs /usr/share/omarchy/bin/omasnap; do if [ -e "$p" ]; then echo "PRESENT $p"; else echo "ABSENT $p"; fi; done; echo "root file count: $(find /usr/share/omarchy -maxdepth 1 -type f | wc -l)"; echo "top dirs: $(find /usr/share/omarchy -maxdepth 1 -mindepth 1 -type d -printf "%f " | sort)"'
./lab/run shell -- sh -c 'echo "=== pikes manifest ==="; cat /pikes/Cargo.toml; echo "=== pikes wayland globals ==="; sed -n "1248,1282p" /pikes/src/session/mod.rs | awk "{printf \"%d\t%s\n\", NR+1247, \$0}"; echo "=== pikes constants ==="; sed -n "1,30p" /pikes/src/core/mod.rs | cat -n; echo "=== pikes xdg/popups ==="; sed -n "1,10p" /pikes/src/session/wayland.rs | cat -n; sed -n "193,242p" /pikes/src/session/wayland.rs | awk "{printf \"%d\t%s\n\", NR+192, \$0}"'
./lab/run shell -- sh -c 'echo "=== pikes absence greps ==="; grep -rnE "wl_seat|wp_fractional|zwlr_layer|ext_session_lock|ext_idle|screencopy|foreign_toplevel|wl_data_device|text_input|zwp_|zwlr_|xwayland|xdg_output|hyprctl|quickshell|layer_shell|subcompositor" /pikes/src 2>/dev/null | cut -c1-200 | head -60; echo "=== pikes session configure/socket/worker ==="; sed -n "753,768p" /pikes/src/session/mod.rs | awk "{printf \"%d\t%s\n\", NR+752, \$0}"; sed -n "1230,1251p" /pikes/src/session/mod.rs | awk "{printf \"%d\t%s\n\", NR+1229, \$0}"; echo "=== pikes tests names ==="; grep -rn "^fn \|^pub fn " /pikes/tests/integration.rs /pikes/tests/faults.rs /pikes/tests/hostile.rs | head -60'
```

## D192 working-day court snapshot

`./lab/run working-day-court` (`tests/working_day_court.rs`) now records a bounded scripted working day against real unmodified consumers and writes `working-day-court-summary.txt`: 26 scenarios = **18 PASS / 3 SKIP / 5 BLOCKED / 0 FAIL** (`working-day-court-1798566851`/`-1798566874`, both `claim=pikes_only` PASS lines, software-headless 320x240). PASS lines cover foot PTY keys/numpad, GTK3/Qt6 editing, DE/FR keymaps, agent text, two-foot WM/resize/focus/special-workspace D190 dim/qconsole, worker SIGKILL recovery, lock input isolation, unmodified pinned Quickshell 0.3.2 shell baseline/events/`SUPER+SPACE` menu/stock clipboard history, `hyprctl` read queries (`activewindow`/`activeworkspace`/`cursorpos`), and real Lua adapter reload. SKIP: file manager, live theme apply, physical GPU/DRM/seat/login. BLOCKED: browser workflow, notifications/portal, screenshot/capture tools, idle inhibitors/logind, and `differential_vs_hyprland` (no live pinned Hyprland reference; no image build authorized; no parity claim). D192 also fixed a genuine renderer dim-background full-output damage defect (`src/backend/worker.rs::finish_scene`, regression `tests/renderer_dim_recompose.rs`). The lab memory ceiling is the maintainer-required `16g` (`memory.max=17179869184`). See `docs/decisions.md` D192, `docs/evidence.md` D192 and `docs/contracts.md` §93; remaining programme items are in `TODO.md`.

## D194 pinned window-script dispatch snapshot

The closed external Hyprland IPC adapter now executes the pinned Omarchy
window-script dispatch paths observed in
`bin/omarchy-hyprland-focus-app:21-34`,
`bin/omarchy-hyprland-window-tile:8-12`,
`bin/omarchy-hyprland-window-tiled-fullscreen-toggle:7-15` and
`bin/omarchy-hyprland-window-width:16-18,53-70` without adding window-rule/tag
state: omitted `window` resolves to the snapshot focused window;
`hl.dsp.window.fullscreen_state({ internal = 0, client = 0|1|2[, window] })`
and legacy `fullscreenstate 0 0|1|2` map to authority
`omarchy-set-fullscreen <id> none|maximized|fullscreen`;
`hl.dsp.window.resize({ x, y, relative = true[, window] })` accepts only
nonzero ±1024 focused-target relative deltas with checked signed integer
fields and maps to `omarchy-resize-window <id> dx dy`; resize rejects
absolute/float/non-focused/unknown/bounds, and both commands reject no-WM,
locked and invalid input without mutation. `WmCommand::ResizeWindow` reuses
the D185 split-ratio reducer; fullscreen reuses `SetFullscreenMode`.
`hyprctl.rs` remains a single-bound-expression forwarder (`-i`/`--instance`,
`-j dispatch`, extra args and unquoted multiword legacy dispatch rejected).
`working-day-court` real unmodified scripts prove focus-app moving focus to
`foot-two` (`focusHistoryID=0`), window-tile omitted/explicit restoring exact
tiled geometry, fullscreen toggle `0,0,320x240`/`fullscreenClient=2`
surviving worker SIGKILL recovery and restoring geometry/pixels, maximized
`10,36,300x194` via `fullscreen_state` client 1, and window-width save
writing the `141` state file then failing only at unavailable
notification/D-Bus while restore exits 0 and restores width/geometry `141`.
Notification effects are recorded as an explicit BLOCKED
`window_width_notification` line. Fresh `working-day-court-1798570375` /
`-1798570394` report **20 PASS / 3 SKIP / 6 BLOCKED / 0 FAIL across 29
scenarios**; default `test-1798570531` 629/0/50; `budget-1798570616` PASS
(authority 43,848/44,200; adapter 5,733/5,750; deployment 55,992/56,300;
Hyprland stripped 539,856/550,000 B with documented measured revision);
`footprint-1798570631` `budget_verdict=yes`. No diagnose schema change
(`field_count=76`), no legacy `resizeactive`/unquoted multiword hyprctl,
no absolute/floating/fullscreen/maximized or non-focused resize, no
notification effect and no differential Hyprland parity claim. See
`docs/decisions.md` D194, `docs/evidence.md` D194 and `docs/contracts.md`
§95.

## D195 closed universal-paste dispatch snapshot

Pinned `bin/omarchy-clipboard-paste-text:70-75` uses
`hyprctl dispatch 'o.universal_paste'` for the `--universal` path (plain/
`--shift-insert` call absent `wtype`, BLOCKED/SKIP). The external Lua shim
now interns only `o.universal_paste` when it is a function as one closed
record `symbol\tuniversal_paste\t<id>`; private adapter protocol v4 at D195
(`hello 4`; v3 rejected; D206 bumps current protocol to v5 `hello 5` and
rejects v4) parses it strictly, translates it to closed alias
`<prefix>-u` -> callback target, emits staged `action universal_paste
<alias>` before `end` and accepts optional ack `action=0|1` (mismatch
`Inconsistent`). `AliasBook` and the authority swap the alias only on
matching accepted install, retain last-known-good on rejected install/ack,
clear on accepted install without a symbol or on disconnect/replacement,
block lookup while uncertain and expose `adapter_action_installed=0|1`.
Authority control adds closed `omarchy-adapter-action universal_paste`
(malformed -> `err usage`, other action -> `err invalid adapter action`,
`wm_control_ready()` -> `err wm disabled`/`err locked`, then
`ok adapter-action universal_paste` or bounded `err adapter action
unavailable`/`adapter disconnected`/`adapter busy`), and Hyprland IPC accepts
only exact trimmed `o.universal_paste` -> that line (`o.universal_paste()`,
extra text, `o.universal_paste2`, `hl.dsp.send_key_state(...)` rejected);
`hyprctl.rs` parser is unchanged. Real pinned script proof in
`working-day-court` scenario `universal_paste_script` PASS
(`working-day-court-1798571887`/`-1798571907`, **21 PASS / 3 SKIP /
6 BLOCKED / 0 FAIL across 30 scenarios**): real GTK3 entry exact
`script-gtk-text`, locked script exit 0 with unchanged GTK log/no callback/
no queued dispatch/no lock-client keys and unlock focus restore, worker
SIGKILL preserving `adapter_connected=1`/`adapter_action_installed=1`/
`bindings_generation=1`/records 213/connections, real foot exact
`script-foot-text`, direct real Hyprland IPC `dispatch o.universal_paste`
-> `ok` exact `ipc-foot-text`, physical `z` appends, measured
`key_state_ops=6`, no stuck modifiers. Default `test-1798571930` 633/0/50;
`lua-adapter-court-1798571435` PASS (213/67/95/51 skipped 39);
`usability-court-1798571476`/`-1798571696`, `omarchy-court-1798571595` 9/0,
`lock-court-1798571689` 4/0, `wm-court-1798571691` 2/0,
`capture-court-1798571692` 1/0; `budget-1798571535` PASS (authority
43,951/44,200; adapter Rust 5,834/5,950 with documented measured revision
5,750 -> 5,950; Lua shim 1,144/1,160; deployment 56,196/56,300) and
`footprint-1798571811` `budget_verdict=yes`, all oom_kill=0. No arbitrary
symbol/action/alias/name, no clipboard image/sweep/persist, no `jis.lua`/
IME, no diagnose schema change (`field_count=76`), and no differential
Hyprland/physical/full-certification claim. See `docs/decisions.md` D195,
`docs/evidence.md` D195 and `docs/contracts.md` §96.

## D196 authority window-tags and pre-map placement policy snapshot

Pinned Omarchy v4.6.3 window rules (76 load-time `o.window`/`hl.window_rule`
records across `default/hypr/apps/*.lua`, `windows.lua` and `qconsole.lua`;
74 emitted rule records, 51 unsupported properties counted with reasons) are
now evaluated pre-map by the external Lua adapter from a closed property
allowlist: tags (`+name`/`-name`), `float`, `center`, literal `size`/`move`,
`fullscreen`, `maximize`, `border_size=0..20`, `no_initial_focus`, `tile=true`;
unsupported expressions/pin/idle/opacity/rounding/no_shadow/no_anim/
keep_aspect_ratio/no_screen_share/no_focus/xwayland/content/workspace/titlebar
fields are counted by closed reason and never approximated (honest
`window_rule_unsupported` SKIP line). Ordered evaluation uses the existing
bounded `rule_match.rs` matcher (tags accumulate; `tile=true` forces tiled;
per-property last matching rule wins); the authority stages at most 4 bounded
pending maps with a 200 ms deadline, validates token/generation/unlocked/
connected state, applies tags/explicit floating rect (size clamped to usable
area, move clamped inside, center), per-window border override/ring and initial
fullscreen/maximized mode atomically, and falls back to default tiled/focused
on no adapter/rules, malformed/stale/timeout/disconnect/reload/full/queue-full/
client-cancel/lock without blocking input/lock/responses. `omarchy-state` adds
optional `window_tags` (4-field `window_meta` unchanged); adapter state uses
authority tags; Hyprland clients/activewindow JSON carries truthful `tags`
and `pinned:false`. Real pinned-config + 7 closed test rules proof in
`working-day-court` scenario `window_rule_policy` PASS
(`working-day-court-1798573302`/`-1798573711`, **22 PASS / 4 SKIP / 6 BLOCKED
/ 0 FAIL across 32 scenarios**, `rules=81`, `rule_unsupported total=56`): real
GTK3 float+center+size `200x120`+border0 -> `60,60,200x120`; real foot
move+size `20,30,180x100`; `float` then `tile=true` -> tiled `12,12,296x216`;
fullscreen -> `0,0,320x240`; maximize -> `10,10,300x220`; exact configures,
authority tags and pixel oracles; tags/floating rect/fullscreen/border/frame
survive presentation-worker SIGKILL. Default `test-1798573611` 639/0/50;
`lua-adapter-court-1798573481` PASS (`adapter_rules=74`, pinned
213/67/95/51 skipped 39); `usability-court-1798573598`/`-1798573701`,
`omarchy-court-1798573494` 9/0, `lock-court-1798573583` 4/0,
`wm-court-1798573587` 2/0, `capture-court-1798573596` 1/0;
`budget-1798573445` PASS (authority 44,817/45,700; adapter Rust 6,430/6,560;
Lua shim 1,237/1,270; deployment 57,658/58,900; stripped authority
4,328,560/4,420,000 B; Lua adapter unstripped 3,347,664/3,420,000 B) and
`footprint-1798573479` `budget_verdict=yes`, all oom_kill=0. No monitor-
relative expressions, pin/idle/opacity/titlebar semantics, dynamic workspace
modes, `get_windows({tag})`, diagnose schema change (`field_count=76`) or
differential Hyprland/physical/full-certification claim. See
`docs/decisions.md` D196, `docs/evidence.md` D196 and `docs/contracts.md` §97.

## D197 stock minimize-to-dock and dock restore snapshot

Pinned `bin/omarchy-hyprland-window-minimize` (bound to Super+M at
`default/hypr/bindings/tiling.lua:35`) and `bin/omarchy-dock`
`restore_minimized` now run through the closed compatibility surface.
`hl.dsp.window.tag({ tag = "+name"|"-name", window = <window ref> })`
requires a bounded valid tag (1..=32 `[A-Za-z0-9_.*-]`, optional focused
window), maps to `omarchy-tag-window <id> +|-name`, and the authority
`WmCommand::TagWindow` reducer enforces D196 bounds (8 tags/32 per tag/120
total), idempotent add/absent remove, explicit overflow error and no
geometry/focus change, with truthful `window_tags`/clients/activewindow tags.
Existing explicit-address `window.move` normal/`special:<name>` with `follow`
reuses the D183/D196 reducer for `special:minimized` hide/restore.
`hyprctl.rs` accepts only the exact normalized pinned 10-line focus-without-
warp eval template (one digits-only non-zero workspace id, <=512 bytes) and
translates it to existing `hl.dsp.focus({ workspace = "N" })`; all other
eval inputs and raw socket eval fail closed with bounded errors, no Lua is
evaluated and Pikes has no pointer warp. Newly occupied named special
workspaces emit `createworkspacev2>>-<id>,special:<name>` before move events
so real Quickshell tracks `special:minimized`. Real pinned-script proof in
`working-day-court` scenario `minimize_dock_restore` PASS
(`working-day-court-1798575045`/`-1798575219`, **23 PASS / 5 SKIP / 6 BLOCKED
/ 0 FAIL across 34 scenarios**): tag/workspace hidden/restored geometry
`12,38,296x190` and interior pixels, eval focus return, worker-SIGKILL
preservation, multi-window exact restore, workspace-2 second minimize
replacing the old tag with `omarchy-minimized-from-2`, lock/malformed bounded
refusal; `dock_glass_sync` SKIP for external glass/restart side effect.
Default `test-1798575248` 643/0/50; `lua-adapter-court-1798575068`,
`usability-court-1798574981`/`-1798574997`, `omarchy-court-1798575076` 9/0,
`lock-court-1798575167` 4/0, `wm-court-1798575172` 2/0,
`capture-court-1798575175` 1/0; `budget-1798575297` PASS (authority
44,914/45,700; adapter Rust 6,508/6,560; Lua shim 1,237/1,270; deployment
57,834/58,900; Hyprland adapter unstripped 2,087,720/2,130,000 B, stripped
550,248/562,000 B; deployment stripped 5,698,520/5,820,000 B with documented
measured revisions) and `footprint-1798575358` `budget_verdict=yes`, all
`oom_kill=0`. No general eval/Lua, pointer warp, dock glass/restart side
effect, window-pop/transparency/group/titlebar, diagnose schema change
(`field_count=76`) or differential/physical/full-certification claim. See
`docs/decisions.md` D197, `docs/evidence.md` D197 and `docs/contracts.md` §98.

## D198 bounded window grouping snapshot

Pinned `default/hypr/bindings/tiling.lua:88-106` binds real stock window
grouping (no options) and now classify closed native through the shim/
protocol/bindings:
`hl.dsp.group.toggle()` (1), `window.move({out_of_group=true})` (1),
`window.move({into_group="l"|"r"|"u"|"d"})` (4), `group.next()` (3),
`group.prev()` (3), `group.active({index=1..5})` (5). Tokens are
`group_toggle`, `group_next`, `group_prev`, `group_move_out`,
`group_active:<1..8>` and `move_into_group:<left|right|up|down>`; malformed/
leading-zero/out-of-range/extra/options fail closed, runtime `hyprctl`/Lua
group dispatch remains unsupported (not needed by pinned consumers). Pinned
At D198 pinned install was **230 records = 84 native + 95 aliases + 51
globals, 22 skipped** (`callback_expression:8,dispatch:3,focus_monitor:2,
keys_unsupported:8,window_resize:1`), removing all 12 group dispatch and 5
`window_move` skips. **D227 current truth:** pinned install is **232 records =
86 native + 95 aliases + 51 globals, 20 skipped**
(`callback_expression:8,dispatch:2,focus_monitor:2,keys_unsupported:8`; no
`window_resize` skip): exact stock `SUPER+mouse:272/273`
`window.drag()`/`window.resize()` with `{mouse=true}` install natively and
interactive floating drag/resize is implemented with pinned border-grab,
threshold and clamp semantics; D245 adds bounded tiled drag/reorder (atomic
`SwapWindow` on release over an eligible tiled drop target) and pointer/border
tiled split-ratio resize reusing `ResizeWindow`, plus canonical outer geometry
(`docs/decisions.md` D227/D245 and `docs/contracts.md` §123/§140).
Pure `src/core/wm.rs` owns bounded ordered per-workspace groups (8 groups/
workspace, 8 members/group, tiled-only) with one dwindle cell represented by
the active member; inactive members are hidden from compose/configure/input/
focus while retaining order/metadata; toggle create/disassemble, active-group
map join, next/prev wrap, bounded active index, directional move-in,
move-out, collapse at <=1, detach on float/workspace move/close, special
workspace slots, layout equality and worker-SIGKILL/lock invariants are
implemented and tested. Real evidence: `tests/wm.rs` real SHM configured-
binding test (exact `320x240` group cell vs `160+160` split solid pixels,
hidden/config/focus, recovery, lock key routing);
`usability-court-1798576301`/`-1798576682` and
`working-day-court-1798576313`/`-1798576691` (24/6/6/0 across 36) real foot +
real pinned Lua adapter group scenarios exact `12,12,296x216` vs
`12+141,167+141` geometry, background-gap pixels, typed PTY active-member
focus, worker-SIGKILL preservation and `window_grouping_visual` SKIP.
`lua-adapter-court-1798576860` PASS, `omarchy-court-1798576969` 9/0,
`lock-court-1798577062` 4/0, `wm-court-1798577063` 2/0,
`capture-court-1798577064` 1/0, `test-1798576715` 647/0/50,
`budget-1798576775` PASS (authority 45,296/45,700; adapter Rust 6,536/6,560;
Lua shim 1,269/1,270; deployment 58,244/58,900; all binary ceilings
unchanged) and `footprint-1798576786` `budget_verdict=yes`, all oom_kill=0.
No group visual titlebar/groupbar/animations/plugins, runtime group dispatch,
drag/mouse group visuals, multi-monitor/workspace-mode grouping, diagnose
schema change (`field_count=76`) or differential/physical/full claim. See
`docs/decisions.md` D198, `docs/evidence.md` D198 and `docs/contracts.md`
§99.

## D199 bounded pop-out window workflow snapshot

Pinned `bin/omarchy-hyprland-window-pop` now runs end-to-end through the
private `hyprctl` shim: authority `core/wm.rs` owns bounded floating-only pin
state (visible on every workspace above regular layers, undimmed over active
special, preserved across worker SIGKILL/lock), checked/clamped absolute
floating resize/move (1..=16384, |coord|<=16384) reusing D196 floating rect
overrides, usable-area center and floating `alter_zorder top|bottom`;
`session/control.rs` adds closed lock/no-WM/bounds-checked
`omarchy-pin-window`/`omarchy-float-resize`/`omarchy-float-move`/
`omarchy-float-center`/`omarchy-alter-zorder`; `omarchy-state` adds
forward-compatible `window_pin=KEY,0|1` (4-field `window_meta` unchanged)
and Hypr JSON emits truthful `pinned:true|false`. Adapter `hypr_ipc.rs`
accepts only closed pin/absolute geometry/center/alter_zorder forms;
`hyprctl` shim adds bounded non-JSON `--batch` dispatch (<=16 chunks, one
`ok`/bounded error line per command, structural/mixed/oversized/too-many
rejected) preserving `-j --batch getoption`; Lua shim unchanged. Real
pinned-script proof in `working-day-court` `window_pop`
(`working-day-court-1798577966`/`-1798578295`, **25 PASS / 7 SKIP / 6
BLOCKED / 0 FAIL across 38**): batch `6/6 ok`, default `2,28,316x210`,
explicit `42,62,196x116`, pin/tag/floating/JSON truth, workspace-2 visibility
and exact pixels, worker-SIGKILL frame/state recovery, exact unpin restore,
lock refusal and bounded malformed batch with honest
`window_pop_legacy_fallback` SKIP. `test-1798578080` 651/0/50;
`usability-court-1798578172`/`-1798578182` PASS; `lua-adapter-court-
1798578193` PASS; `omarchy-court-1798578199` 9/0; `lock-court-1798578292`
4/0; `wm-court-1798578294` 2/0; `capture-court-1798578295` 1/0;
`budget-1798578355` PASS (authority 45,668/46,600; adapter Rust
6,732/6,870; Lua shim 1,269/1,270; deployment 58,812/60,000; Hyprland
adapter 2,126,000/2,170,000 B unstripped and 557,952/570,000 B stripped;
documented measured revisions) and `footprint-1798578353`
`budget_verdict=yes`, all oom_kill=0. No stock legacy fallback dispatch,
rule `pin=true`, visual decoration/animations, pointer drag/resize,
multi-monitor pinned coordinates, diagnose schema change (`field_count=76`)
or differential/physical/full claim. See `docs/decisions.md` D199,
`docs/evidence.md` D199 and `docs/contracts.md` §100.

## D200 persistent Lua event callbacks, live queries and closed dispatch snapshot

The external real-Lua adapter now executes pinned allowlisted `hl.on`
callbacks (`window.open`, `window.destroy`, `window.move_to_workspace`,
`window.update_rules`, `window.active`, `window.fullscreen`,
`workspace.special_active`, `workspace.created`, `config.reloaded`; pinned
`unique_events=8 registrations=12`, 11 monitor/layer/startup registrations
deferred/counted with reasons) with bounded registrations/callbacks,
pcall-redacted errors and marshalled window/workspace argument objects. Live
bounded queries cover `get_active_window`, `get_window`,
`get_windows({tag|class|title})`, `get_workspace`, `get_workspace_windows`,
`get_workspaces`, `get_active_workspace`, `get_active_monitor`,
`get_monitors` and `get_monitor` (truthful empty/nil when locked/no-WM/
absent; single `HEADLESS-1` only; unsupported filter keys counted). Events
come from a shared bounded `omarchy-state` diff driven by the D208
`omarchy-watch` generation-stamped long-poll feed only while callbacks are
registered (no polling without callbacks), with ordered bounded queues (64 events/poll,
64 pending callbacks, 16-entry arrival FIFO), baseline on first snapshot,
lock suppression, reload swap/old-callback cancellation plus one
`config.reloaded`, and worker-SIGKILL baseline/state preservation. Closed
callback dispatch adds `focus` and `window.tag/center/move/resize/float/
fullscreen` (max 64 actions/callback) mapped to existing closed authority ctl
commands with bounded lock/no-WM/unknown-window refusal; runtime
`hl.exec_cmd`/`hl.workspace_rule`/`hl.animation` are counted ignored and
`hl.config` stays `runtime_config_ignored`. Real proof:
`lua-adapter-court-1798579868` PASS 2/2 (pinned qconsole/pop callbacks ok,
real GTK3/Qt6/foot geometry/tags/pixels, reload/reload-cancel, lock,
worker-SIGKILL, hostile redacted) and `working-day-court-1798579825`/
`-1798580033` **26 PASS / 8 SKIP / 6 BLOCKED / 0 FAIL across 40**
(`lua_event_callbacks` PASS with `40,50,200x120`/`60,60,200x120`/timer
`70,70,180x100` geometry and tags `d200-gtk,d200-qt,moved2,special,
fullscreen,unfull`; `workspace_modes_callbacks` SKIP). `test-1798579976`
657/0/51; `usability-court-1798579814`/`-1798580056` PASS;
`omarchy-court-1798579879` 9/0; `lock-court-1798579968` 4/0;
`wm-court-1798579971` 2/0; `capture-court-1798579974` 1/0;
`budget-1798580079` PASS (adapter Rust 7,747/7,920; Lua shim 1,768/1,810;
deployment 59,827/61,100; Lua adapter 4,365,272/4,460,000 B unstripped and
925,488/1,048,576 B stripped; deployment stripped 5,847,760/5,980,000 B;
documented measured revisions) and `footprint-1798580099`
`budget_verdict=yes`, all oom_kill=0. No monitor/layer/startup multi-output
movement events, workspace-mode runtime rules/config/`exec_cmd`/animation
effects, arbitrary Lua/commands/eval in authority, diagnose schema change
(`field_count=76`) or differential/physical/full claim. See
`docs/decisions.md` D200, `docs/evidence.md` D200 and `docs/contracts.md`
§101.

## D201 per-window opacity rules and stock transparency toggle snapshot

Pinned Omarchy v4.6.3 opacity consumers are now covered by the closed
compatibility surface: `o.transparent_window` (`default/hypr/helpers.lua:
412-414`, default `"0.985 0.96"` + `+transparent-window` tag),
`default/hypr/windows.lua:22-26`, `default/hypr/toggles/window-opaque.lua`
(`"1 1"` for `tag = "transparent-window"`), `default/hypr/toggles/
window-glassy.lua:9` (`"0.75 0.75"` plus unrendered glass/blur),
`default/hypr/workspace-modes.lua:620` (`"1.0 override 1.0 override"`), and
real `bin/omarchy-hyprland-window-transparency-toggle` (`activewindow -j`,
`getprop address:... opacity|opacity_inactive`, tag `+transparent`, `set_prop
opaque false|toggle`). Pinned base install is **74 rules, rule_unsupported
47** (opacity supported, no opacity reason; D196 was 51); adding `window-
opaque.lua` is **75 rules/47 unsupported**. Rule parsing is exact
thousandths with optional `override` markers and `override` precedence;
malformed values count `opacity` unsupported. Authority `core/wm.rs` owns
per-window active/inactive opacity in thousandths, independent `opaque`
override (effective 1000/1000, rule pair preserved) and bounded post-map tag
re-evaluation (max 4 pending, generation/token/unlocked/window checks,
preserves tag order/dynamic tags, recomputes rule tags/opacity, rejects
overflow, no feedback loops). Active/inactive follows D188 ordinary focus
truth (lock/control-lock inactive, unlock preview); IPC v9/software/GL/
worker compose XRGB dim+opacity/border/premultiplied ARGB, damage recompose,
reuse equality and opaque occlusion only at 1000, preserving exact frames
across worker SIGKILL; lock hides ordinary windows and restores exact
pre-lock opacity/frame. Closed adapter surfaces add address-only `getprop`
for `opacity`/`opacity_inactive` with exact `1`/`0`/trimmed decimal output,
`set_prop` `opaque` `true|false|toggle` -> `omarchy-set-window-opaque`,
`window_opacity` state and `window.update_rules` events. Real pinned-script
proof in `working-day-court` `window_transparency_toggle`
(`working-day-court-1798582997`/`-1798583024`, **27 PASS / 10 SKIP / 6
BLOCKED / 0 FAIL across 43**): getprop 0.985/0.96 -> 1/1 -> 0.985/0.96,
active 985/inactive 960/opaque-source exact pixels, GTK tag re-eval, toggle
cycles, pin/special dim/group exact interactions, worker SIGKILL, exact
opaque lock frame/locked script no-op/locked dispatch refusal/exact unlock
restore; honest `window_blur`/`window_glassy_toggle` SKIP (blur/frosted
glass not rendered). `test-1798582877` 665/0/51; `budget-1798582927` PASS
(authority 46,129/47,050; adapter Rust 8,181/8,350; Lua shim 1,797/1,835;
deployment 60,775/62,000; documented measured revisions) and
`footprint-1798582963` `budget_verdict=yes`, all oom_kill=0. No
monitor-relative/pin/idle/rounding/titlebar rules, arbitrary Lua/commands/
eval in authority, diagnose schema change (`field_count=76`) or
differential/physical/full claim. See `docs/decisions.md` D201,
`docs/evidence.md` D201 and `docs/contracts.md` §102.

## D203 bounded `hyprctl reload` transaction and truthful `configerrors` snapshot

Pinned `bin/omarchy-restart-hyprctl:20-28,45`
(`hyprctl "${instance[@]}" reload >/dev/null 2>&1 || true`, `--instance 0`
outside a session), its bar/dock `sync_glass` callers
(`bin/omarchy-bar:286-299`, `bin/omarchy-dock:131-148,164,171`, shell
`Bar.qml`/`Dock.qml` startup), and pinned agent/docs expectations for plain
`hyprctl reload` then `hyprctl configerrors` are now served through the
existing external Hyprland adapter/`hyprctl` shim without a new crate,
daemon or diagnose schema field (`field_count=76`); D206 later bumps the
private adapter protocol to v5 with explicit staged/commit/activation
boundaries (the D203 snapshot below predates that bump).
The authority `omarchy-reload` transaction is single-flight (`busy` on
concurrent), bounded by a 4000 ms adapter deadline (5000 ms ctl waiter),
asynchronous without blocking input/presentation/lock, rejects while locked
while preserving lock state/isolation, requires a connected adapter with
installed bindings, cancels on worker recovery/disconnect/replacement, and
rejects stale/malformed/late outcomes. The external real-Lua adapter runs
the bounded candidate prepare/validate path for `reload <token>`; as amended
by D206, the adapter sends `install I N reload R`, receives authority
`ok stage`, requests `activate I`, receives authority commit `ok install`,
swaps atomically (binding generation/count updates, old timers/callbacks
cancelled, `config.reloaded` once) and sends `active I R`; pre-commit
rejections/timeouts/malformed/hostile config keep last-known-good, and
post-commit missing activation ack reports explicit
`committed_activation_failed` instead of plain rejection. Plain `configerrors` is truthful and
bounded: empty stdout exit 0 when clean, one `config error: <code>` line
when the last reload/install failed, no config contents/secrets; `-j` and
extra arguments are rejected; `--instance` mismatch/malformed/extra fails
closed bounded nonzero with empty stdout. Real proof:
`lua-adapter-court-1798585357` PASS 3/0 (real Lua 5.5.1 + real pinned
config + real private-PATH shim + real foot rule/tag/input; valid reload
gen 2/records 3/rule 1, malformed `lua_error`, hostile `lua_timeout` with
2 ms authority input, old timer/callback cancellation, worker SIGKILL
preservation, locked reload reject with exact lock/input isolation,
post-unlock gen 4); `working-day-court-1798585952`/`-1798585991` PASS
**28 PASS / 12 SKIP / 6 BLOCKED / 0 FAIL across 46** (`hyprctl_reload`
PASS: real pinned shim `--instance 0`/match/wrong reject, valid gen 6
records 3 alias executed, malformed bounded nonzero + last-known-good,
`configerrors` clean then `config error: lua_error`, restore gen 7
records 230/84/95/51; real unmodified shell startup `sync-glass` invokes
the pinned reload transaction; `reload_guard_script_side_effects` honest
SKIP; `typing_setup.py` blocked/not run). `omarchy-court-1798586019` 9/0,
`usability-court-1798585407`/`-1798585419` PASS, `lock-court-1798585836`
4/0, `wm-court-1798585841` 2/0, `capture-court-1798585844` 1/0,
`test-1798586121` 669/0/52, `budget-1798586206` PASS (authority
46,480/47,050; adapter Rust 8,710/8,890 after measured revision;
deployment 61,655/62,000; Lua adapter 4,515,168/4,610,000 B unstripped
after measured revision), `footprint-1798586242` `budget_verdict=yes`, all
`oom_kill=0`. Non-claims: no `hyprctl eval`/`keyword`/arbitrary Lua or
commands in authority; reload-guard eval pause/resume side effects and
Python typing helper not run; no physical GPU/DRM/seat/login, multi-instance,
multi-output or differential/full certification. See `docs/decisions.md`
D203, `docs/evidence.md` D203 and `docs/contracts.md` §104.

### D206 — explicit reload commit and adapter activation boundaries

D203's authority committed new bindings/config before the adapter swapped
runtime and reported completion; a worker failure/adapter disconnect/
deadline in that window could report a plain rejected reload after new
configuration was active. D206 separates `validated/staged`, authority
`committed`, adapter runtime `activated` and settled boundaries with
protocol v5 (`hello 5`): candidate `install I N reload R` -> authority
`ok stage` (no active mutation) -> adapter `activate I` -> authority
rechecks lock/override/deferred/WM admission and commits atomically ->
`ok install token=I gen=G` -> adapter swaps/cancels old runtime and emits
`config.reloaded` exactly once -> `active I R`. Success ctl result is
`ok reload activated gen=G`. All pre-commit failures/staged worker SIGKILL/
disconnects/timeouts roll back with last-known-good bindings/config; a
post-commit deadline/disconnect/adapter error reports explicit
`err reload committed_activation_failed`, `config_error=committed_activation_failed`,
`adapter_reload_partial=1` and bounded cause. Status exposes reload phase and
staged/committed/activated/partial/rolled-back counters; local stdin reloads
share the same handshake with token 0. Deterministic fake-adapter boundary
matrix plus real Lua lab-hook fault tests (`prepare_error`, `staged_error`,
`staged_exit`, `committed_exit`) prove last-known-good rollback, no
`config.reloaded` on rejection, explicit partial on post-commit disconnect,
hyprctl/configerrors truth and reconnect convergence. Fresh 16 GiB lab:
`lua-adapter-court-1798594033` 4/0, `working-day-court-1798594123`/
`-1798594358` 28/12/6/0, `omarchy-court-1798594242` 9/0, `lock-court` 4/0,
`wm-court` 2/0, `capture-court` 1/0, `usability-court` ×2, full
`test-1798593965` 673/0/53, `budget-1798594389` PASS, `footprint-1798594457`
`budget_verdict=yes`, all oom_kill=0. See `docs/contracts.md` §107,
`docs/decisions.md` D206 and `docs/evidence.md` D206.

### D204 — ordinary keycode pool and multi-phase agent text injection

Review found D189's temporary text keymap used input keycodes `0x300+index`
(XKB `0x308`+, above the conventional ≤255 range accepted by constrained
clients such as Chromium) with one 64-character phase and no explicit
structural-key reservation. D204 allocates from a **48-key ordinary typing
pool** (`2..=13`,`16..=27`,`30..=41`,`43`,`44..=53`,`57`; XKB `10..=65`),
reserves Return input 28/XKB 36 (`<RTRN>`) and Tab input 15/XKB 23 (`<TAB>`)
with real Return/Tab keysyms in every phase keymap, and uses up to **9**
ONE_LEVEL phases (48 × 9 = 432 distinct) inside one atomic authority
operation. `MAX_INPUT_TEXT_BYTES` 64 -> 1024, `MAX_CONTROL_REQUEST_BYTES`
400 -> 4096 (line 4112), sequence indices ≥64 use `~` + two alphabet chars;
unsupported controls/oversize/>432-unique reject explicitly before any
delivery. Injection sends per-phase keymap + zero modifiers only to the
focused connection's keyboards, delivers ordered press/release directly
through `keyboard.key` (bypassing configured binding/global-shortcut/adapter/
WM dispatch without mutating authority `InputState`), and restores the human
keymap descriptor and real modifiers/held state after success/failure;
lock/focus/no-target checks, worker-SIGKILL recovery and redaction are
preserved, and responses keep `delivery=dispatched|none`,
`acceptance=unconfirmed`, `text_chars` without claiming application
acceptance. Real read-back: `usability-court-1798590010` PASS
(`layouts=us,de,fr multiline=true multi_phase=130`) with real GTK3 3.24.52,
real GTK3 multiline `GtkTextView` (`tests/fixtures/gtk_multiline.c`), Qt6
6.12.1 and foot 1.29.0; `working-day-court-1798589973` PASS 28/12/6/0 across
46; real unmodified Chromium 159.0.8154.112 `browser-court-1798589917` PASS
11/11 (`agent_text_layouts=us,de,fr`, `agent_text_multi_phase=130`), with
Chromium non-BMP emoji explicit SKIP (Chromium 159 host key-event converter
`U1F600` mismatch; not claimed). `test-1798590055` 670/0/52,
`budget-1798590143` PASS, `footprint-1798590205` `budget_verdict=yes`; no
new crate/dependency/package, no protocol v7 or diagnose-schema change
(`field_count=76`), and no budget ceiling revision. See `docs/decisions.md`
D204, `docs/evidence.md` D204 and `docs/contracts.md` §105.

### D205 — truthful lock, pid, config, devices and fullscreen state

Review found the bounded external `hyprctl` adapter still reported stale or
unverified values: lock-sensitive `monitors -j` could come from the adapter
cache and omitted lock state; `clients`/`activewindow` hardcoded `pid:0`;
`getoption`/`devices` returned fixed zero/US constants; fullscreen flattened
maximized (1) into 0/2. D205 keeps the closed subset but makes state
truthful without adding a crate/dependency, Lua file, protocol bump or
diagnose schema change (`field_count=76`). Authority `omarchy-state` adds
live lock phase, effective WM config, installed keymap layout/variant,
accept-time `SO_PEERCRED` connection pids (`layer_pid`/`window_pid`) and exact
`window_meta` fullscreen 0/1/2. `monitors -j` performs a bounded live
`omarchy-state` read per request, emits `locked`/`lockPhase`, and returns
`err monitors unavailable` when authority is unreachable (never cached lock
values). Real GTK3/Qt6/foot clients and the unmodified Quickshell shell assert
actual pids in `clients -j`/`activewindow -j`/`layers -j` and state
(`pid:0` only for mock/unverifiable peers). `getoption` reads live authority
values (effective `general:gaps_out` int+css, layout, keymap layout/variant,
truthful booleans/rounding; unknown option/layout/variant refused); `devices
-j` reports the installed keymap layout/variant/active_keymap (default
`us`=`English (US)`, real input-source compiled `de(nodeadkeys)`/`fr` reported
truthfully, unknown keymap honest empty, never fabricated US). Both
`fullscreen` and `fullscreenClient` preserve 0=None/1=Maximized/2=Fullscreen
through JSON, state and Lua. The real shell Style batch refresh now applies
live authority gaps (pinned Omarchy config `gaps_out=10` -> notification panel
399 px/x=-79; default 0 -> 394/-74). Fresh validation in the 16 GiB lab
(`doctor-1798591200` PASS `memory.max=17179869184`, all `oom_kill=0`):
`hypr_ipc_adapter` 12/12, `usability-court-1798591244`/`-1798591262`/
`-1798591271` PASS, `working-day-court-1798591712`/`-1798592325` PASS
28/12/6/0 across 46, `lua-adapter-court-1798592196` 3/0,
`omarchy-court-1798592113` 9/0, `lock-court-1798592213` 4/0,
`wm-court-1798592217` 2/0, `capture-court-1798592221` 1/0,
`test-1798592628` 672/0/52, `budget-1798592486` PASS and
`footprint-1798592522` `budget_verdict=yes` with documented deliberate
measured ~2% ceiling revisions (adapter Rust 9,003/9,190; deployment
62,150/63,400 SLOC; adapter/Hyprland/deployment bytes). Lock court passes
4/0 with no lock failure reproduced; an unrelated cumulative-accepted race
in `omarchy_court` was corrected to non-regression with unchanged active
connection ids. Non-claims: no physical device enumeration/layout switching
(`pikesSynthetic:true` stub markers remain), keymap recognition limited to
compiled `pc_<layout>(<variant>)_inet` markers and default Pikes keymap,
device labels are bounded app-level descriptions, cached `clients`/`layers`/
`workspaces` are not lock evidence, no full shell or drop-in certification.
See `docs/decisions.md` D205, `docs/evidence.md` D205 and
`docs/contracts.md` §106.

**D208 watch feed update:** both external adapters now consume the bounded
authority `omarchy-watch <known_generation> <timeout_ms>` long-poll feed
(50..=2000 ms, one pending watch per control connection, 8-connection cap,
immediate generation wake, disconnect cancel, unchanged 32 KiB cap) instead
of 100 ms `omarchy-state` polling; `omarchy-state` remains byte-compatible and
watch responses carry `state_generation=N`. The Hyprland IPC adapter is
event-driven with pending watch/reload and bounded reconnect backoff; the Lua
adapter arms watches only while callbacks are registered. Same-test pre/post
measurements at D207 HEAD: Hyprland open/title 95/101 ms → 2/5 ms, idle adapter
CPU/context switches 1,570,773 ns / 348 → 0 / 0 per 1000 ms (authority
1,238,768 ns / 10 → 0 / 0); Lua adapter+child callback 101 ms → 2 ms, idle
CPU 1,897,977 ns → 149,582 ns and context switches 47 → 20 per 1000 ms; no-
callback control `control_accepted_delta=1` over 2300 ms. Fresh 16 GiB lab:
`test-1798598032` 679/0/55, `lua-adapter-court-1798597598` 6/0, usability ×2,
working-day ×2 28/12/6/0, omarchy 9/0, lock 4/0, wm 2/0, capture 1/0,
`budget-1798598129` PASS, `footprint-1798598196` `budget_verdict=yes`, all
oom_kill=0, `field_count=76`. See `docs/decisions.md` D208,
`docs/evidence.md` D208 and `docs/contracts.md` §109.

**D209 bounded window-rule expression and pin update:** the closed shim rule
line is now 20 fields (6/16/17/19 legacy accepted): integer `size`/`move`
pairs stay literal; other components must be in-range integers or 1..=64-byte
strings over `[0-9A-Za-z_ . + - * / ( ) ,]` (no control/tab), emitted as
`exprA|exprB`; malformed shapes/chars/lengths keep the `size_expression`/
`move_expression`/`_invalid` counters and non-boolean pin counts `pin`. The
pure adapter `rule_expr.rs` recursive-descent evaluator supports only numbers
(≤9+9 digits, no exponent/sign literal), `monitor_w/h`, `window_w/h`, `min`,
`max`, `+ - * /`, unary signs and parentheses (≤64 bytes/≤64 tokens/nesting
≤16; division by zero/non-finite/overflow fail closed), with deterministic
round-half-away-from-zero (documented approximation pending a live
differential reference) bounded to 1..=4096 (size) and ±16384 (move). Policy
evaluation resolves the winning size before move, gives move `window_w/h` from
that resolved size (0/0 absent), keeps last-matching-rule-wins for every
property including boolean `pin`, and counts an invalid winning expression as
one unsupported while ignoring only that property. Authority policy requests
now carry explicit logical monitor dimensions 1..=16384 on 8/9 fields
(authority always emits 8/9); legacy 6/7 parse with `monitor=None` and fail
closed (`event policy_request_rejected ... reason=missing_monitor`, no
reply). Policy results emit 15 fields with final `pinned` (legacy 12/14 default
false); authority `WindowPolicy.pinned` applies as `pinned && floating`
(D199 floating-only semantics). Real pinned proof in
`working-day-court-1798600137`/`-1798600167` PASS **29/12/6/0 across 47**
(new `window_rule_expressions`: unmodified pinned config through real Lua
5.5.1 + external Hyprland adapter + real GTK3/foot; focused foot then
`WebcamOverlay-small`/`WebcamOverlay` gives outer rule geometry
`242,157,38x43` (pinned border 2 inner `244,159,34x39`), `pinned:true` and
`floating:true` via `hyprctl clients -j`, `no_initial_focus` focus retention,
pinned workspace-2 visibility with exact pixels while foot hides, and
worker-SIGKILL preservation). Fresh pinned base is **74 rules/36 unsupported**
(was 47; full reason list in `docs/contracts.md` §110), pinned+7 closed rules
38 with no pin/expression/opacity reason; remaining idle/keep_aspect_ratio/
no_dim/no_anim/no_blur/no_shadow/no_screen_share/no_focus/rounding/
stay_focused/suppress_event/workspace/xwayland/content/float/fullscreen/pin
matches/workspace modes/titlebar/plugin fields stay counted and honestly
SKIPped. Evidence: `test-1798600265` 684/0/55,
`lua-adapter-court-1798600022` 6/0, `omarchy-court-1798600043` 9/0,
`budget-1798599934` PASS, `footprint-1798600197` `budget_verdict=yes`, all
oom_kill=0, `field_count=76`, deliberate measured adapter Rust ceiling
9,900 -> 10,400 (10,206 measured). Non-claims: no live differential
reference, multi-output/scaling, workspace modes, arbitrary Lua/eval in
authority, physical GPU/DRM/seat/login or drop-in certification. See
`docs/decisions.md` D209, `docs/evidence.md` D209 and `docs/contracts.md`
§110.

**D210 floating workspace layout mode and eval-socket update:** the external
Lua adapter binds validated private `<runtime_dir>/lua-eval.sock` (absolute
real euid-owned owner-only runtime directory, stale same-uid socket unlink
with symlink/dir/non-socket checks, `0600`, same-uid `SO_PEERCRED`, one
bounded connection, ≤128 printable ASCII request line, bounded control-free
replies, clean-exit/`Drop` removal) and accepts only `workspace_mode <1..10>
<dwindle|floating|scrolling>`. It rejects scrolling before invoke with bounded
`err unsupported_layout`, locked/no-WM/missing snapshot as `err locked`,
pending work `err busy`, malformed input `err malformed`, missing runtime
`err runtime_unavailable`, absent function `err unavailable`, invoke error
`err rejected`, 1000 ms timeout `err timeout` (killing the runtime), runtime
death `err runtime_ended` and reload cancel `err reload`. The Lua shim captures
`o.workspace_mode`, executes strict `invoke <seq> workspace_mode <ws> <mode>`
under `in_callback=true`/action count 0/`pcall` with redacted `invoked <seq>
ok|error|unavailable`, permits allowlisted runtime `hl.on` registration
(`on <event> <id>`, feeding the D208 watch stream), accepts only the closed
pinned `{workspace="1..10",layout="dwindle"}` runtime `hl.workspace_rule`
no-op (`workspace_rule_dwindle`), and accepts `relative=false` absolute
resize/move plus relative `move` (`action window move_rel`, ±1024, `(0,0)`
skipped). New closed authority `omarchy-float-move-rel WINDOW_ID DX DY`
validates WM/unlocked/id/floating/non-fullscreen/±1024, treats `(0,0)` as
unchanged `ok`, reconstructs the effective outer floating rect through
`Wm::floating_outer_rect_for` (`rect_for` + per-window border), adds checked
±16384 bounds and reuses clamped `SetFloatPosition`. The `hyprctl` shim
accepts the exact pinned single-line
`o.workspace_mode({ workspace = "N", mode = "M" })` template (the focus
template remains accepted and checked first), validates the absolute runtime
dir/socket, forwards over a 1500 ms bounded transaction to the eval socket,
returns exit 0/empty stdout on `ok` and bounded `eval rejected: ...`
otherwise; no Lua/shell evaluation or spawn and no `.socket.sock` protocol
change. Real pinned proof: `workspace_modes_runtime` in
`working-day-court-1798602249`/`-1798602725` **30/12/6/0 across 48** proves
real `omarchy-hyprland-workspace-layout-toggle floating/current/default`,
exact saved `1.lua`, reload gen 6->7 with `reload_ok`, existing foot outer
`58,38,204x163`/inner `60,40,200x159` (usable area 320x240, `204`/`163`
comfortable, centered) with both mode tags/floating in `clients -j`, second
real foot floated/tagged/arranged by the runtime `window.open` callback at
the same inner geometry (cascade resets on reload), worker-SIGKILL
preservation, locked/scrolling/malformed bounded refusals with no mode file
or state change, unlock resume, and `toggle dwindle` removing the mode file,
clearing mode tags and restoring exact tiled split `12,12,141x216` +
`167,12,141x216`. Honest `workspace_modes_scrolling` SKIP: scrolling/other
non-dwindle tiled layouts are not implemented and no layout is faked; dynamic
runtime window rules, first-frame open rules/cascade, runtime
`hl.config`/shadow/opacity effects and titlebars remain deferred/ignored.
Fresh bounded lab: `test-1798602798` 690/0/55, `lua-adapter-court-1798602859`
6/0, `omarchy-court-1798602878` 9/0, `budget-1798602668` PASS,
`footprint-1798602720` `budget_verdict=yes`, all oom_kill=0,
`field_count=76`; deliberate measured revisions adapter Rust 10,400 -> 11,050,
Lua shim 1,835 -> 1,935, deployment 64,700 -> 66,000 and Lua adapter binaries
5,800,000/1,048,576 -> 6,080,000/1,100,000 B. No new crate/dependency/schema.
See `docs/contracts.md` §111, `docs/decisions.md` D210 and
`docs/evidence.md` D210.

**D212 stock interaction defaults update:** the external Hyprland adapter now
reports truthful `solitaryBlockedBy` in `j/monitors` (`["LOCK"]` for
engaging/locked/lost lock phases, `[]` unlocked) from a fresh live authority
snapshot while keeping private `locked`/`lockPhase`; the unmodified pinned
`omarchy-hyprland-session-locked` script through the real private-path
`hyprctl` shim and adapter exits 1 unlocked, 0 locked, 1 after unlock, 0 after
a real lock-client SIGKILL (phase `lost`) and 0 after worker SIGKILL recovery.
Ordinary tiled/floating pointer click and stock `input:follow_mouse=1` hover
now move authoritative WM focus through the existing atomic
`WmCommand::FocusWindow` transition without stealing focus from exclusive/
on-demand layers, grabs, popups, drags or a locked session, preserving layer
click-focus/restore and target-bound input. Seat repeat uses the pinned stock
`repeat_rate=40`/`repeat_delay=250` for both `wl_keyboard.repeat_info` and the
repeating-binding scheduler, with client-owned app repeat, one authority
press/release for unbound keys and no duplicate/leaked events for repeating
bindings. Locked Num Lock defaults on from the installed keymap's own Num_Lock
`modifier_map` (standard Mod2=16; no layout database) at startup, on accepted
keymap syncs and for new keyboards, while explicit broker/input-source
modifier updates still own the full state and can toggle it off/on. Real
pinned proof: `working-day-court-1798613780`/`-1798614019` PASS
**32/12/6/0 across 50** (`lock_reporting` exits 1/0/1/0, `pointer_focus` real
typed `abcdf`, `numeric_keypad default_numlock=on` exact bytes);
`usability-court-1798613767` PASS (`key_repeat` first repeat 251 ms, 6
repeated bytes, stop on release); `layer-court-1798613812` 2/0;
`lock-court-1798613815` 4/0; `lua-adapter-court-1798613819` 6/0;
`omarchy-court-1798613839` 9/0; `test-1798614358` 690/0/55;
`budget-1798613928` PASS; `footprint-1798614016` `budget_verdict=yes`; all
oom_kill=0, `field_count=76`, deps
64/70/125, no budget ceiling revision. Non-claims/remaining gaps: no
differential Hyprland reference, physical GPU/DRM/seat/login, drop-in
certification, non-stock `follow_mouse`/`mouse_refocus` values, runtime
`numlock_by_default` configuration, mouse drag/border, cursor policy, layout
metadata/`switchxkblayout`, scrolling layouts or multi-output. See
`docs/contracts.md` §112, `docs/decisions.md` D212 and `docs/evidence.md`
D212.

**D213 truthful Lua acknowledgements, eval deadline and rule dimension update:** the external Lua adapter now accounts per-invocation action outcomes (`accepted`/`rejected`/`uncertain`) and returns only a closed truthful eval token: `ok`, `err rejected`, `err partial`, `err lua_error`, `err uncertain`, `err partial_uncertain`, `err timeout_uncertain`, `err cancelled`, plus existing `err busy`, `err locked`, `err unsupported_layout`, `err runtime_unavailable`, `err runtime_ended`, `err unavailable`, `err malformed` and `err timeout`. A successful `pcall` no longer implies success; the `hyprctl` eval shim succeeds only on exact `ok`, so the unmodified pinned workspace layout toggle writes no mode file on rejected/partial/uncertain/timeout/cancelled eval. No atomic rollback of already-applied operations or external Lua filesystem effects is claimed. One eval client now carries a 300 ms accept-to-complete receive deadline checked in the poll loop (`next_poll_timeout`), logging `eval_request_rejected reason=receive_timeout`, best-effort `err timeout` and clean close/clear (EOF/disconnect `reason=disconnect` clean; no idle wakeup). `rule_expr::ExprVars` stores typed optional window dimensions and reading `window_w`/`window_h` while unknown returns `WINDOW_SIZE_UNKNOWN` instead of zero; policy results add an optional 16th `deferred` flag and requests accept 10/11-field strict window dimensions (`- -` unknown, legacy 8/9 accepted as unknown), with post-map/tag/deferred eval carrying real inner logical dimensions from `Wm::rect_for` and one bounded deferred post-map placement via `Wm::apply_window_rule_placement` gated on presence/unlocked/generation/connection/workspace and explicit `adapter_policy_unsupported` otherwise. Real pinned proof: `working-day-court-1798615765`/`-1798615805` PASS **34/12/6/0 across 52** (`window_rule_deferred` pre-map `deferred=1 window=-`, post-map `deferred=0 window=213x160`, final geometry `67,10,213x160`, configured `213x160`, zero-window coordinate absent, worker SIGKILL preserved; `workspace_mode_ack_truthful` invalid action `err rejected` bounded, stock toggle saves no mode file); `lua-adapter-court-1798615470` 6/0; `usability-court-1798615485` PASS; `omarchy-court-1798615615` 9/0; `lock-court-1798615702` 4/0; `test-1798615918` 694/0/55; `budget-1798615837` PASS; `footprint-1798615906` `budget_verdict=yes`; all oom_kill=0, `field_count=76`, deps 64/70/125, deliberate measured authority 47,621/48,500 and adapter Rust 11,154/11,400 SLOC ceiling revisions with no other ceiling change. Non-claims/remaining gaps: no atomic rollback, no live differential Hyprland geometry/rounding reference, no dynamic runtime window rules/open rules, scrolling/non-dwindle layouts, multi-output or physical/drop-in certification. See `docs/contracts.md` §113, `docs/decisions.md` D213 and `docs/evidence.md` D213.

**D214 runtime named window rules and stock floating open-rule update:** the external Lua compatibility adapter (never the authority) now supports closed `workspace` match (`1..=10` exact slots or `r<a-b>` with `1..=10` endpoints; special/named workspaces and out-of-range/large ranges rejected/counted), `modal` boolean match (`false` matches ordinary toplevels truthfully, `true` matches nothing because Pikes has no modal state), `negative:` class/title/initial_title patterns with bounded non-capturing groups and a bounded 2,048-node rule compile limit, named rule identity with same-name replacement and `enabled=false` disable/removal, and a backward-compatible 26-field shim rule line (legacy 6/16/17/19/20 accepted). String `size`/`move` pairs (`min(1100,monitor_w*0.64) min(760,monitor_h*0.68)`, `(monitor_w-min(...))/2+(0) (monitor_h-min(...))/2+(0)`) are parsed as two bounded expressions by `rule_expr::parse_expression_pair` and evaluated with the existing monitor/window expression engine and deterministic round-half-away-from-zero. Runtime `hl.window_rule` in callback/loaded accepts only named add/replace/`enabled=false` operations through the same closed rule encoding and updates the adapter's in-memory compiled rule set by name (bound 512; malformed/overflow rejected/logged); anonymous runtime `o.window` calls (e.g. floating shadow/opacity setup) remain counted/ignored and never add rules, with no authority message or rollback claim. Real pinned proof in `working-day-court-1798632147`/`-1798632175` **34/12/6/0 across 52** (`workspace_modes_runtime`: first newly opened window floats on its first frame at rule outer `58,38,205x163`/inner+configured `60,40,201x159` with `omarchy-mode-opened*`+floated+workspace tags, cascade-1 outer `94,74,205x163`/inner `96,76,201x159`, runtime rule replaced then dwindle disabled with post-dwindle window tiled, reload cascade reset documented, worker/lock/malformed intact). Fresh bounded lab: `doctor-1798632063` PASS `memory.max=17179869184`; `test-1798632073` 700/0/55; `lua-adapter-court-1798632129` 6/0; `usability-court-1798632203` PASS; `omarchy-court-1798632215` 9/0; `lock-court-1798632309` 4/0; `budget-1798632314` PASS; `footprint-1798632322` `budget_verdict=yes`; all `oom_kill=0`, `field_count=76`, deps 64/70/125; deliberate measured adapter Rust 11,497/11,800 and Lua shim 2,022/2,100 ceilings with others unchanged. Remaining rule properties/match keys, special workspaces/large ranges, runtime config/shadow/opacity/titlebars, scrolling/non-dwindle layouts, live differential rounding reference, multi-output and physical/drop-in certification remain OPEN/not claimed. See `docs/contracts.md` §114, `docs/decisions.md` D214 and `docs/evidence.md` D214.

**D215 startup hooks, bounded events, applied `hl.env` and runtime `exec_cmd` update:** the external Lua adapter allowlist/registration/arguments now include `hyprland.start`, `layer.opened`/`layer.closed`, `monitor.added`/`monitor.removed`/`monitor.layout_changed`/`monitor.focused` and `workspace.move_to_monitor`. The pure snapshot diff emits bounded layer opened/closed (`ns=<hex> key=<hex>`) and monitor layout/output-change removed/added events; the adapter enqueues exactly one initial `monitor.added` followed by `hyprland.start` after the first successful install and available snapshot, and never on reload (a reconnecting adapter is a fresh config load, documented). Layer callbacks receive truthful `{ namespace, key }` objects, monitor callbacks receive the live snapshot monitor object (or `{ name, description }` for removed), and single-output `monitor.focused`/`workspace.move_to_monitor` are supported in protocol/shim but never synthesized without a real transition. Bounded validated `hl.env` entries (names `[A-Za-z_][A-Za-z0-9_]*` <=64, printable values <=512, <=64 entries/4096 bytes, duplicate replace, invalid counted without install failure) are reported at load/runtime and applied via explicit `Command::envs` to every adapter-spawned dispatch-alias and runtime `exec_cmd` child; reload swaps atomically, rejected installs retain last-known-good, adapter/authority/worker environments are untouched, and values are never logged. Load-time `hl.exec_cmd` remains recorded-only; runtime `hl.exec_cmd` and `hl.dispatch(hl.dsp.exec_cmd(...))` accept a closed printable 1..=1024-byte command, emit bounded `action exec_cmd <hex>`, reject non-empty placement options and invalid/control commands, and spawn through one `/bin/sh -c` path with state/lock refusal, `MAX_CHILDREN=16`, process groups, null stdio, installed env and bounded outcome logs without command contents; all adapter children are reaped and killed on graceful exit/`Drop`. Real pinned autostart proof uses a private Omarchy root mirror with recording stubs only for the pinned command names (stock files untouched; `sleep` intercepts only exact `sleep 2`), verifying 9 autostart commands in emission order, 14 stub invocations as a multiset, 19 applied envs, zero rejections and no replay on reload; composite working-day scenarios assert the stubs run once and never launch a duplicate shell. Fresh bounded lab: `doctor-1798633687` PASS; `test-1798633697` 706/0/56; `lua-adapter-court-1798633763` 7/0; `working-day-court-1798633781`/`-1798633811` **34/12/6/0 across 52**; `usability-court-1798633840` PASS; `omarchy-court-1798633851` 9/0; `lock-court-1798633940` 4/0; `budget-1798633944` PASS; `footprint-1798633949` `budget_verdict=yes`; all `oom_kill=0`, `field_count=76`; deliberate measured adapter Rust 11,827/12,200, Lua shim 2,129/2,200, deployment 65,914/67,500 SLOC/line and Lua-adapter/deployment binary ceiling revisions with all other ceilings unchanged. Remaining open: multi-output monitor focus/removed/workspace.move_to_monitor transitions, authority-end monitor removal, `exec_cmd` placement options, runtime workspace_rule/config/animation effects, arbitrary Lua/commands in authority, physical/drop-in and differential certification. See `docs/contracts.md` §115, `docs/decisions.md` D215 and `docs/evidence.md` D215.

**D217 Performance Atlas baseline update:** `./lab/run perf-baseline`
(`perf-baseline-1798635120`/`-1798635125`, both PASS) adds the first Pikes-only
whole-deployment measurement court over the real pinned Omarchy config through
external Lua/Hyprland adapters and real GTK3/foot clients, with correctness
oracles before measurement, verified same-session process-tree PSS/RSS/USS
(totals 32,985/46,888/26,572 and 32,684/46,972/25,956 KiB), 1000 ms idle
661,467/20 and 793,056/20 ns/ctx, startup/window/first-frame/frame/input/
agent/capture/reload distributions and the 4,800 B changed vs 60,900 B damage
vs 307,264 B full-frame-write pixel baseline. No compatibility behaviour or
budget changed; paired Hyprland comparison is BLOCKED (no authorized pinned
reference image) and no physical/input-to-photon claim is made. `test-
1798635061` 711/0/57, `working-day-court-1798635132` 34/12/6/0 across 52,
`lua-adapter-court-1798635163` 7/0, `budget-1798635401` PASS,
`footprint-1798635414` `budget_verdict=yes`; `omarchy-court-1798635180`/
`-1798635297` 8/9 with different pre-existing timing-sensitive real-shell
failures reported honestly. See `docs/contracts.md` §116, `docs/decisions.md`
D217, `docs/evidence.md` D217 and `docs/performance-atlas.md` §7.

**D219 monotonic acceptance manifest, Hyprland IPC ordering and three-boundary
performance baseline update:** `working-day-court` now validates the compile-
time versioned manifest `lab/compat-requirements/working-day-manifest.tsv`
(52 sorted scenarios: 34 required PASS, 12 SKIP, 6 BLOCKED; exact set, no
duplicate/unknown/missing, rank `FAIL < BLOCKED < SKIP < PASS`, mandatory
required-PASS, honest non-PASS reasons, `fail==0`, summary consistency and
bounded duration; no count-based incompleteness assertions) with a pure
monotonic parser/validator test. The intermittent real-shell dock disappearance
was root-caused to Quickshell parsing a stale `j/clients` response after
`closewindow`, recreating a transient wl-clipboard toplevel that made the
stock dock's `occupied` predicate tuck it off-screen; fixed in the external
Hyprland adapter only with bounded deferred request writes, watch-before-
request ordering and a bounded 250 ms response-drain event-flush gate (strict
real-shell oracles retained). Deterministic adapter tests cover delayed/
concurrent request writes and the unconsumed-response event barrier; focused
special-workspace loop 8/8 final (12/12 earlier barrier) and five consecutive
full `omarchy-court` runs (`1798652048`, `1798652136`, `1798652229`,
`1798652320`, `1798652420`) are **9/0 PASS**. `perf-baseline` now dynamically
discovers/classifies all descendants including the persistent Lua interpreter
and reports corrected three nested boundaries (Authority; Complete compositor
including Lua interpreter/helpers; Complete desktop workload clients — no
Quickshell/Omarchy services claimed), idle totals and cgroup reconciliation
without equality claims: `perf-baseline-1798651966`/`-1798651975` PASS,
Authority PSS/RSS/USS 4,165/6,348/3,064 and 4,188/6,336/3,120 KiB, Complete
compositor 10,588/18,380/8,140 and 10,774/18,636/8,372 KiB, Complete desktop
34,253/49,672/27,556 and 34,434/49,856/27,780 KiB; Lua interpreter 1,519/
2,828/1,352 and 1,521/2,820/1,352 KiB; idle complete compositor 238,874/20
and 222,807/21 ns/ctx; cgroup sampled peaks 41,926,656/42,520,576 B, oom_kill 0;
`test-1798651900` 826/0/57; `working-day-court-1798651983`/`-1798652012`
34/12/6/0; `usability-court-1798652617` PASS; `lock-court-1798652626` 4/0;
`lua-adapter-court-1798652627` 7/0; `budget-1798651878` PASS (Hyprland adapter
2,649,024/2,650,000 B unstripped, 652,280/660,000 B stripped, no ceiling
revision); `footprint-1798652608` `budget_verdict=yes`, deps 64/70/125,
`field_count=76`. Paired Hyprland comparison remains BLOCKED and no physical/
input-to-photon or drop-in claim is made. See `docs/contracts.md` §117,
`docs/decisions.md` D219, `docs/evidence.md` D219 and
`docs/performance-atlas.md` §8.

**D221 bounded fair Hyprland IPC reactor, seven-way manifest and accounting
refinement update:** the external Hyprland IPC adapter (`src/bin/pikes-compat-hypr.rs`
only) now runs fully nonblocking per-connection request/event state machines
driven by `poll(2)` POLLIN/POLLOUT readiness with bounded fairness budgets,
nonblocking writes (no 500 ms write-timeout stall), bounded 64 KiB event
queues and drop/ceiling accounting, a 4 KiB accepted-socket `SO_SNDBUF`
target, a 500 ms receive/admission deadline, 40 ms settle for requests missed
by the completeness detector (no artificial 2 s wait), a 1000 ms response-write
deadline and a 250 ms post-write drain deadline. Stalled silent/partial
clients are disconnected; at the 16-request ceiling the oldest `Reading`
connection (then oldest `Draining`) may be evicted or the new request explicitly
rejected with `err overloaded`; event subscribers (ceiling 8) are
POLLOUT-monitored and slow/full subscribers are dropped only themselves while
healthy subscribers and reconnects continue. The D219 global 250 ms
response-drain event barrier is removed: the Quickshell phantom-toplevel
consistency is preserved by a narrow per-`SO_PEERCRED`-pid hold with a fixed
250 ms deadline anchored at first hold that overlapping requests never extend
and that never holds a different process's event subscriber; held state clears
only when queued events are flushed. Socket closure/expiry is a bounded proxy,
not proof of response application (same-pid correlation limitation
documented; no protocol ack claimed). Measured event latency under two
overlapping slow readers (420 ms storm, separate-process event subscriber):
pre-fix D219 barrier baseline median 99 us/worst 121 us vs stress median
340,002 us/worst 340,025 us (0/5 delivered during storm); D221 final baseline
median 117 us/worst 161 us vs stress median **243 us**/worst **395 us** (5/5
delivered during storm; `test-1798658295`, pre-fix `shell-1798657220`,
intermediates `shell-1798657361`/`shell-1798657648`). Adapter suite
`tests/hypr_ipc_adapter.rs` 27/0 covers stalled/fragmented/half-closed/
large-response/overload/event-saturation cases and retains D219 race
regressions; `omarchy-court-1798657978`/`-1798658061`/`-1798658147` three
consecutive 9/0 PASS across the full pipeline (real-shell pixel/focus oracles
unchanged). `working-day-manifest.tsv` is now v2 with explicit
`classification`/`implementation`/`environment` columns and the seven-way
classification (`verified_parity=0 implemented=34 partial=3 missing=5
environment_blocked=8 unverified=2 not_applicable=0` across 52;
`theme_live_apply` = `Missing` implementation + `Environment blocked`);
`working-day-court` enforces a monotonic promotion gate rejecting PASS under
SKIP/BLOCKED minima, unknown/inconsistent classifications and regressions, and
the old assertion requiring a non-PASS row is removed (target: entirely green
manifest); `working-day-court-1798657901`/`-1798657933` PASS 34/12/6/0 across
52. Perf accounting now labels the third boundary **Compositor + application
workload** (Quickshell/Omarchy services not launched), reports role/boundary
sums explicitly as a conservative aggregate of independently observed per-role
maxima plus a separate single-pass all-live-PID sample, and keeps cgroup
reconciliation side by side with no equality claim (`perf-baseline-1798657962`/
`-1798657972` PASS; workload boundary PSS/RSS/USS 34,516/49,908/27,892 and
34,424/49,704/27,876 KiB). Unstripped binary sizes are demoted to non-gating
diagnostic metrics; stripped deployment/executable size, SLOC, dependencies,
RSS/PSS, idle CPU/context switches, allocations, pixel movement and latency
remain strict budgets (deliberate measured ceiling revisions: adapter Rust
12,593/12,850, deployment 66,680/68,000, Hyprland adapter stripped
683,368/697,000 B, unstripped diagnostic reference 3,035,000 B; authority
47,621/48,500 unchanged). Fresh bounded lab: `test-1798658295` 888 passed / 0
failed / 57 ignored executions (780 unique contracts: 723 passed + 57 ignored;
3 shared `tests/common/perf.rs` tests execute in each of 56 targets),
`usability-court-1798658259` PASS, `lock-court-1798658271` 4/0,
`lua-adapter-court-1798658276` 7/0, `budget-1798658241` PASS,
`footprint-1798658256` `budget_verdict=yes`, deps 64/70/125,
`field_count=76`, all oom_kill=0. No authority/renderer/worker/Lua-adapter/
dependency/image/diagnose-schema change; paired Hyprland differential oracle
remains BLOCKED and no physical/input-to-photon/drop-in claim is made. See
`docs/contracts.md` §119, `docs/decisions.md` D223, `docs/evidence.md` D223 and
`docs/performance-atlas.md` §10.

**D224 protocol-level classification and IPC coverage update:** native Pikes
functionality is no longer conflated with upstream protocol compatibility.
The working-day manifest records `idle_inhibitors_and_logind` as `Partial` /
`Partial` / `Environment blocked` (native `ext-idle-notify-v1` v2 and, since
D233, standard `zwp_idle_inhibit_manager_v1` v1 surface-bound idle inhibition
Implemented in their own protocol scopes; logind/PAM inhibitor/sleep/
authentication integration remains Missing),
`screenshot_and_capture_tools` as `Missing` / `Missing` / `Environment blocked`
(standard `wlr-screencopy`/`ext-image-copy-capture` protocol compatibility and
the stock screenshot workflow Missing; native Pikes capture is Implemented only
within its native API scope and is never upstream protocol compatibility; tools
and assets absent), and `physical_gpu_drm_seat_login` as `Missing` / `Missing` /
`Environment blocked` (production seat/login and full logind/PAM integration
Missing, not merely a hardware verification gap). Disabled-by-default but
stock-selectable capabilities (`window_blur`, `window_glassy_toggle`,
`workspace_modes_scrolling`, `dock_glass_sync`) remain required deferred
capabilities, never `Not applicable`. `requirements-v3.tsv` reclassifies
`protocol.hyprland_toplevel_export_manager_v1` (picker source via
`config/hypr/xdph.conf`) and `protocol.zwlr_virtual_pointer_manager_v1`
(Omasnap scroll-inject source) to `required_app_interop` with pinned package
confirmation still pending; the full ~244-exclusion re-audit remains open.
IPC request coverage is tracked in
`lab/compat-requirements/ipc-request-coverage.tsv`: reviewer-audit baseline at
D221 is 36/65 answered (55.4%, 29 remaining) with request acceptance explicitly
not behavioural parity; independently verified pinned Hyprland 0.57.2 socket1
inventory is 38 builtins (10 answered / 4 partial / 24 not answered) with a
consistency test. Lock-test configure synchronisation, protocol classification
and validation evidence (`doctor-1798661317`, `fmt-fix-1798661513`,
`fmt-1798661519`, `clippy-1798661526`, focused 25/25 `shell-1798661560`,
`test-1798661574` 893/0/57, `working-day-court-1798661688`/`-1798661720`
34/12/6/0, `omarchy-court-1798661752`/`-1798661844`/`-1798661930` 9/0 each,
`usability-court-1798662023` PASS, `lock-court-1798662036` 4/0,
`lua-adapter-court-1798662041` 7/0, `budget-1798662060` PASS,
`footprint-1798662078` `budget_verdict=yes`, all `oom_kill=0`) are recorded in
`docs/decisions.md` D224, `docs/evidence.md` D224 and `docs/contracts.md` §120.

**D223 Hyprland-faithful request framing and bounded burst admission (D222 §A)
update:** the external Hyprland adapter now drains request bytes to `EAGAIN`/EOF
and treats the accumulated bytes as the request (pinned `CUnixPeer::readRequest()`
semantics), deleting the speculative completeness tables/helpers and 40 ms
settle timer (~204 lines) while retaining bounded nonblocking reads (1 KiB/
iteration), 4096-byte request cap, 500 ms admission deadline, 1000 ms write and
250 ms drain deadlines. Paused partial writes are classified at drained `EAGAIN`,
not guessed command boundaries; half-closed/large/oversized payloads remain
bounded. Burst admission uses explicit kernel listen backlogs (256 request /
32 event) and 128 active request slots with fair `<=8` accepts / `<=4` handlers
per iteration: 80 legitimate requests are served idle/under CPU contention
(857/809 us), silent clients disconnect at the measured 500 ms admission
deadline under contention (not a guessed 50 ms), and explicit `err overloaded`
is only for genuine active-slot exhaustion (128 slow `Writing` readers) with
recovery. Overlapping same-peer requests plus own event subscription regression
proves unrelated delivery (674 us), fixed 250 ms hold not extended by overlap,
and queued event delivery (~230,029 us) while both requests stay open. Residual
synchronous authority handlers (`fetch_snapshot`/`ctl_request_bounded`,
`CTL_TIMEOUT=2 s`) are explicitly tested (authority SIGSTOP: `j/monitors`
2,050 ms bounded, unrelated cached `j/status` 1,750 ms, recovery after
SIGCONT) and not claimed fully nonblocking. D221 statistics corrected: 8
baseline / 5 contention samples, p95=max at n=5, assertion worst<150 ms,
median-to-median ~1,399x (not 861x median-to-max). Fresh lab:
`doctor-1798660623`, `fmt-fix-1798660623`/`fmt-1798660627`/
`clippy-1798660631`, focused `shell-1798660635` 32/0, `test-1798660649`
892/0/57, `working-day-court-1798660719`/`-1798660746` 34/12/6/0 across 52,
`omarchy-court-1798660780`/`-1798660879`/`-1798660966` 9/0 each,
`usability-court-1798661063` PASS, `lock-court-1798661072` 4/0,
`lua-adapter-court-1798661073` 7/0, `budget-1798661089` PASS,
`footprint-1798661102` `budget_verdict=yes`; adapter Rust 12,401/12,650,
deployment 66,488/67,800, Hyprland stripped 682,168/695,800 B, deployment
stripped 6,287,368/6,388,800 B, authority 47,621/48,500 unchanged, all
oom_kill=0, `field_count=76`, deps 64/70/125. No authority/renderer/worker/Lua-
adapter/dependency/image/wire/schema change; D222 §B lock/Atlas items remain
open; paired Hyprland comparison remains BLOCKED. See `docs/contracts.md` §119,
`docs/decisions.md` D223, `docs/evidence.md` D223 and
`docs/performance-atlas.md` §10.

**D225 session-owned application launch/startup lifecycle update:** lifecycle
ownership is corrected from the D215 adapter-owned description: the session
authority now owns application children through generic bound
`session-exec`/`session-env` control primitives (up to 128 live `sh -c`
children, null stdio, process group 0, nonblocking reap, explicit
`err exec full|spawn_failed|locked`, applied env overlay committed only on
accepted activation, per-session startup-index deduplication and clean
authority-shutdown TERM/KILL cleanup). The external Lua adapter no longer owns
`MAX_CHILDREN=16` children or kills them on exit/`Drop`; adapter exit,
replacement or reload never kills desktop applications or repeats startup
programs, while runtime `exec_cmd`/alias dispatch remain repeatable and a new
authority session runs startup again. Applied `hl.env` values (bounded
64 entries/4,096 bytes combined, values never logged) reach launched children
via the session env store and install/reload transaction. Rejections/full/
spawn failures are explicit bounded logs without raw commands. Bounded lab
`doctor-1798664347` PASS; `fmt-fix-1798664350`/`fmt-1798664354`/
`clippy-1798664358` PASS; focused `compat_lua_adapter` `shell-1798664402`
76/0; `test-1798664417` 897/0/57; `working-day-court-1798664534`/
`-1798664571` 34/12/6/0 across 52; `omarchy-court-1798664599` 8/1 on the
pre-existing shell-owned notifications-layer remap race then
`-1798664691`/`-1798664780`/`-1798664868` three consecutive 9/0;
`usability-court-1798664960` PASS; `lock-court-1798664972` 4/0;
`lua-adapter-court-1798664975` 7/0; `budget-1798664994` PASS;
`footprint-1798665066` `budget_verdict=yes`; all oom_kill=0, `field_count=76`,
deps 64/70/125, no new crate/image/daemon. See `docs/contracts.md` §121,
`docs/decisions.md` D225 and `docs/evidence.md` D225.

**D227 mouse drag/resize binding and interactive floating drag/resize update:**
the external Lua shim/protocol accepts exact `mouse:272`/`mouse:273` chords
(reserved pointer pseudo-keycodes `0x3fb`/`0x3fc` above `KEY_MAX`, excluded
from physical keyboard/agent input paths), exact `{mouse=true}` as
`mouse`/`OPTION_MOUSE`, and exact no-argument `hl.dsp.window.drag()`/
`hl.dsp.window.resize()` as native `window_drag`/`window_resize`; arguments,
other/unknown options, malformed mouse tokens and non-interactive mouse use
are rejected/counted without raw leakage. Pinned install is now **232 records
= 86 native + 95 aliases + 51 globals, 20 skipped**
(`callback_expression:8,dispatch:2,focus_monitor:2,keys_unsupported:8`). The
session authority dispatches physical synthetic-seat pointer presses with
canonical configured modifiers to interactive floating drag/resize (transactional
`SetFloatPosition`/`SetFloatGeometry`, pinned corner-quadrant edges,
`resize_on_border` + `extend_border_grab_area` border-only grab, default-0
`drag_threshold`, bounded clamps, consumed press/release, lock/client-loss/
removal cancellation, worker-SIGKILL mid-drag geometry preservation). D245
closes the earlier tiled refusal for a bounded slice: tiled drag/reorder
commits one atomic `SwapWindow` through existing `swap_placed_in` on release
over an eligible same-workspace visible tiled non-floating/fullscreen/grouped
target (no temporary float, live preview or edge insertion), and tiled
pointer/border-only resize adjusts the deepest split ratio through existing
`ResizeWindow`; `outer_rect_from_content`/`Wm::outer_rect_for` is the shared
content-vs-outer conversion for hit testing/drop targets/borders and floating
outer reconstruction. `hover_icon_on_border` cursor icon is not rendered and
no live differential reference is claimed (`pikes_only`, software-headless
320x240). Bounded lab: `compat_lua_adapter` `shell-1798670234` 82/0,
`test-1798671192` 910/0/59, `working-day-court-1798670364`/`-1798670408`
34/12/6/0 across 52, `omarchy-court-1798670543`/`-1798670628`/`-1798670718`
three 10/0 passes after the known remap-race failure `-1798670437`,
`usability-court-1798670810` PASS, `lock-court-1798670823` 4/0,
`lua-adapter-court-1798670869` 7/0, `budget-1798671271` PASS,
`footprint-1798671284` `budget_verdict=yes` (all oom_kill=0,
`field_count=76`, deps 64/70/125; measured SLOC ceiling revisions
48,500->49,650 and 67,800->69,000). See `docs/contracts.md` §123,
`docs/decisions.md` D227 and `docs/evidence.md` D227.

**D232 truthful stock scrolling workspace layout:** the earlier scrolling
refusal and honest SKIP are superseded for the bounded stock-selectable flow.
The authority now owns generic per-workspace `dwindle`/`scrolling` layout and a
bounded `scrolling.column_width` (default 0.49; config 0.10..=1.00), with
deterministic columns/stacking, fullscreen-on-one-column, centering/fit camera
offset, horizontal-primary gaps/border rounding, focus left/right wrap/fit,
up/down within-column, directional swap, stock keyboard relative resize,
fullscreen/maximized/floating/group/special interactions, and deterministic
switches back to dwindle. Typed control commands
`omarchy-workspace-layout N dwindle|scrolling` and
`omarchy-default-layout dwindle|scrolling`; closed shim runtime
`hl.workspace_rule` layout and exact `hl.config({general={layout=...}})`,
load-time saved layout records, atomic adapter `wl`+config install/reset and
truthful action counts/`ok`; truthful fourth `workspace_entry` layout field,
Hypr `tiledLayout`/`getoption general:layout`, status `wm_layout_policy`/
`wm_default_layout`/`wm_scrolling_column_width` and signed window coordinates.
Real unmodified pinned config + Lua 5.5.1 + Hypr shim + real GTK3/Qt6/foot
`workspace_modes_scrolling` PASS in `working-day-court` proves stock toggle
scrolling/dwindle/floating, exact 320x240 geometries (1=`17,12,286x216`,
2=`20,12,133x216`+`167,12,133x216`, 3=`-124,12,133x216`+`23,12,133x216`+
`170,12,133x216`), resize/fullscreen/maximized/floating/group/special,
worker-SIGKILL/lock/reload retention/reset and truthful `tiledLayout`.
Non-claims/remaining gaps: no live Hyprland differential reference; gestures,
layoutmsg consume/expel/promote/colresize, explicit column-width lists,
follow/focus-fit/row-height/direction/animation options, tiled pointer
drag-resize and non-covering fullscreen strip geometry remain open; full
Hyprland scrolling parity is not claimed. Remaining runtime config/shadow/
opacity/titlebar effects and other independent gaps are unchanged. See
`docs/contracts.md` §128, `docs/decisions.md` D232 and `docs/evidence.md`
D232.

**D234 bounded window-rule enforcement:** the external Lua compatibility
adapter and authority now implement five pinned stock window-rule properties
behaviorally (not as parse-only metadata): `no_follow_mouse` (hover motion
does not change `wm_focus`, while explicit click/focus/commands still work),
`no_dim` (special-workspace `dim_special` alpha 153 excludes the flagged
window), `idle_inhibit` (`none`/`always`/`focus`/`fullscreen`; visible live-
surface windows feed the D233 idle state, suppress `get_idle_notification`
without affecting input-idle, release/re-arm a fresh timeout on
close/hide/lock/disconnect and add no wakeups), `keep_aspect_ratio`
(deterministic content-box aspect on absolute and pointer floating resize,
usable-area clamp, no tiled/fullscreen effect; floating keyboard relative
resize remains unimplemented) and `no_screen_share` (native per-window capture
fails explicitly with the existing bounded `CaptureUnavailable`; capture-only,
no protocol/portal/remote-session/agent-input claim). Closed rule records stay
legacy 6/16/17/19/20/26-compatible with 31 fields when any D234 key is present;
policy results stay legacy 12/14/15/16-compatible with 21 fields only when a
D234 option is specified; invalid bool/idle forms reject fail-closed. Accepted
reloads with changed rule signatures (including empty configs) send bounded
`rules_changed reload`, runtime named rule updates send full `rules_changed`,
initial install is unchanged, and re-evaluation is bounded by
`MAX_PENDING_EVALS=4`. Status exposes `wm_no_follow_mouse`,
`wm_no_follow_mouse_keys`, `wm_no_dim`, `wm_idle_inhibit`,
`wm_keep_aspect_ratio`, `wm_no_screen_share` and `idle_window_inhibitors`;
diagnose schema stays `field_count=76` and no stock file/dependency/Lua split/
minification changed. Pinned install stays 232 records (86/95/51, 20 skipped);
pinned `rule_unsupported` drops 36 -> 22 with exact remaining reasons
`decorate:1,focus_on_activate:1,match_content:1,match_float:1,
match_fullscreen:1,match_pin:1,match_xwayland:1,no_anim:1,no_blur:1,
no_shadow:1,rounding:1,scroll_touchpad:6,stay_focused:2,suppress_event:2,
workspace:1` (still honestly SKIP/Partial/Partial; rounding/no_shadow/no_anim/
no_blur/no_glow/no_wobble/no_focus/decorate/focus_on_activate/stay_focused/
suppress_event/scroll_touchpad/xwayland/content/float/fullscreen/pin match
keys/workspace/titlebar/hyprbars remain counted and unsupported). Real pinned
generic config + Lua 5.5.1 + GTK3/foot `window_rule_enforcement` PASS
(`no_follow_mouse` hover-refusal/click/tag/worker-kill, exact 153-alpha
`no_dim` oracle/tag/lock/worker-kill, idle status/tag/lock/worker-kill,
`keep_aspect_ratio` absolute `180x108`, tag-disabled `180x100`, pointer
`190x114`, capture allow/deny/lock/worker-kill), `window_rule_enforcement_
usability` PASS (hot reload onto existing GTK, `180x108`, hover/click, tag
toggle, empty reload clears all flags/inhibitor), focused tests, full suite
971/0/60, working-day 36/11/6/0 across 53 twice, three consecutive omarchy
10/0 after one known shell-layer remap transient, lock 4/0, lua-adapter 7/0,
budget/footprint PASS with deliberate measured Lua shim 2,200 -> 2,250 and
Lua adapter stripped 1,185,000 -> 1,220,000 B revisions. Remaining gaps:
no live differential Hyprland reference; idle real court covers `always`
(focus/fullscreen state/sync); fullscreen includes maximized; no floating
keyboard relative resize; `no_screen_share` capture-only; bounded software-
headless 320x240 only. See `docs/contracts.md` §130, `docs/decisions.md` D234,
`docs/evidence.md` D234 and `docs/performance-atlas.md` §20.

**D237 protected session launch environment and identity update:** launched
session children now receive protected identity after all base/config overlays
in `src/session/exec.rs`: absolute canonical session `WAYLAND_DISPLAY`,
canonical session `XDG_RUNTIME_DIR`, removed `WAYLAND_SOCKET`/`DISPLAY`,
session-registered `HYPRLAND_INSTANCE_SIGNATURE` via idempotent/conflict-safe
`session-identity signature <sig>` (real `pikes-compat-hypr` registers once at
startup), and explicitly configured `--session-bus-address` or removed
inherited `DBUS_SESSION_BUS_ADDRESS`; authority env is never mutated and
overlay values cannot win. PGID shutdown records and validates
`/proc/<pid>/stat` start time + pgid before TERM/KILL; duplicate startup
replies report `accepted_once=1 service_initialized=unknown` with matching
status field. Real two-session foot/GTK isolation proof, full suite 981/0/60,
working-day 36/11/6/0 twice, omarchy 10/0 thrice after one known remap
transient, usability/lock/lua-adapter/budget/footprint pass, authority
51,984/52,250 SLOC held firm, no diagnose field change (`field_count=76`).
Remaining: no DBus/X11 service deployment, no forced kernel PID reuse test,
unverifiable detached descendants preserved, 50 ms reaper timer remains. See
`docs/contracts.md` §132, `docs/decisions.md` D237 and `docs/evidence.md`
D237.

**D238 proportional full-resolution clients, layers and capture update:** client
and layer surfaces now admit real full-resolution workloads rather than the
historical 4096/8 MiB cap: `MAX_SURFACE_DIM = MAX_OUTPUT_DIM = 8192`, per-surface
envelope 128 MiB, default aggregate client budget `max(64 MiB, 4 * output_frame
bytes)` capped at 256 MiB (override preserved), independent 64 MiB output
frame/192 MiB output-snapshot classes and 448 MiB arena bound. Capture bounds
derive from the output frame class (8192 dim, 16,777,216 pixels, 50,331,712 B
file, 117,440,576 B working, 201,326,592 B pending metadata). `./lab/run
resolution-court` now runs a real full-resolution court in addition to the
320x240 baseline: real full-screen GTK3/Qt6/foot, full-resolution wallpaper
and overlay layer surfaces, multiple full-size tiled windows, maximize/
fullscreen transitions, exact full-window PPM capture at 1440p/4K/5K,
lock/unlock and worker SIGKILL recovery; 4/0 fullres + 5/0 baseline
(`resolution-court-1798695533`). Full suite 982/0/61; working-day 36/11/6/0
twice; omarchy 10/0 thrice after documented pre-existing notifications remap
transients; usability/lock/lua-adapter/budget/footprint pass; authority
51,993/52,250 SLOC held firm. Chromium/authorized browser layer, real stock
wallpaper assets, physical GPU/DRM/seat and Hyprland differential remain
BLOCKED/SKIP/non-claims. See `docs/contracts.md` §133, `docs/decisions.md`
D238, `docs/evidence.md` D238 and `docs/performance-atlas.md` §22.

**D239 damage-proportional retained snapshots update:** internal
retention/transport optimisation only; no client-visible Wayland protocol,
configuration, appearance, input or IPC compatibility contract changes.
Ordinary client snapshots in the default copy transport are retained in an
authority-owned mutable master and updated only for validated partial surface
damage under a strict reader gate (full fallback and fresh `SnapshotId`
otherwise). Internal authority↔worker `IPC_VERSION` moves 11→12 to carry
bounded surface-local `snapshot_damage` for the software worker copy-import
partial read; mapped/arena/GL/guest/Scene/Hello paths remain full. Measured
copy ratio (Pikes-only software-headless 320x240, 40x30 fixture, 20x15 partial
at (5,4)): 1,200 B vs historical 4,800 B (4.00x), composition 1.00x,
publication 1,264 B (243.09x). Full suite 992/0/61; working-day/omarchy/
usability/lock/lua-adapter/resolution courts pass; authority 52,234/52,250
SLOC held firm; diagnose `field_count=76`. Compatibility Atlas entries are
unchanged and no physical/GPU/Hyprland differential or 1080p reviewer claim is
made. See `docs/contracts.md` §134, `docs/decisions.md` D239,
`docs/evidence.md` D239 and `docs/performance-atlas.md` §23.
