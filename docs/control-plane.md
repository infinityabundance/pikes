# Pikes native control-plane capability contract

Pikes separates **execution** (deterministic session authority + replaceable
presentation workers) from **control-plane observation/adaptation**. The
control plane is native Rust and typed; it is not a general remote-execution
channel and never sits on the frame/input hot path. Rendering and recovery
work with any model offline. There is **no LLM, inference runtime, network
transport or arbitrary command execution** anywhere in the control plane.

## Capability stages (model optional, local-only)

| Stage | Purpose | Current status in this checkout |
|---|---|---|
| **Observe** | Read bounded authority-owned state and counters without side effects | **IMPLEMENTED (read-only):** private `ctl.sock` commands `status`, `diagnose`, `journal`, `omarchy-state` plus the canonical control protocol `control {"op":"capabilities"\|"inspect"\|"events"}` and the `pikes capabilities`/`inspect`/`events` CLI. Every inspect snapshot is atomically stamped with one `authority_session_id`, `authority_state_generation`, `layout_generation` and `presentation_seq`; windows carry a stable authority-assigned `window_id`. |
| **Diagnose** | Produce bounded structured fault/recovery records from existing counters/journal; external export fixture off the presentation path | **IMPLEMENTED (read-only):** `ctl diagnose` / `pikes diagnose [--runtime-dir DIR]` returns the fixed canonical 76-field closed schema (`src/core/diagnose.rs`, D59/D62); `pikes diagnose --schema` emits the machine-readable schema; `lab/journal_export.sh` is a schema-consuming offline lab fixture. |
| **Validate** | Authority checks a closed typed action, preconditions and optional expected session/layout generation against current state without mutating | **IMPLEMENTED (dry-run):** `control {"op":"validate",...}` / `pikes validate` returns predicted workspace/order/focus/visibility/configure/layout delta + predicted layout/authority/scene generations (`presentation_independent=true`), or explicit validation errors (`stale_session`/`stale_layout_generation`/`unknown_window` when applicable). Pure WM simulation; no side effects. |
| **Apply + Verify** | Session-and-layout-generation-checked atomic apply of an explicit window/workspace target through the shared native command reducer and WM transaction path, bounded outcome record, separate accepted / worker-confirmed / parent-acknowledged / parent-presentation-confirmed / physical-presentation-confirmed milestones | **IMPLEMENTED (closed action set):** `control {"op":"apply",...}` / `pikes apply` supports the eight closed actions below (`layout.move_window`, `layout.swap_window`, `focus.window`, `focus.direction`, `workspace.switch`, `window.toggle_float`, `window.toggle_fullscreen`, `window.close`) with explicit `window_id`/`target_workspace` where applicable, requiring `--wm`, unlocked session, exact `expected_session_id`, exact `expected_layout_generation` and no pending WM target/backpressure. Control-plane actions validate/apply through the same pure `WmCommand` reducer used by physical bindings and the Lua adapter. Responses/events distinguish `accepted` from `worker_confirmed` (exact worker scene-ack watermark >= transaction scene generation with unchanged layout intent), `parent_acknowledged` (only when the nested parent-Wayland presenter actually received a parent frame callback/buffer release; available only with the non-default `nested-presenter` feature; parent-side progress, not display proof), `parent_presentation_confirmed` (only actual parent presentation feedback protocol evidence; unavailable and never emitted because this checkout binds none) and `physical_presentation_confirmed` (never emitted/claimed on software, nested or synthetic guest paths). `window.close` returns `status:"close_requested"` and is irreversible. |
| **Rollback** | Session-and-layout-generation-checked atomic inverse of a bounded reversible transaction | **IMPLEMENTED (bounded history):** `control {"op":"rollback",...}` / `pikes rollback TXN` requires the current `expected_session_id` and `expected_layout_generation`, and reverts a committed reversible transaction (`layout.move_window`, `layout.swap_window`, `focus.window`, `focus.direction`, `workspace.switch`, `window.toggle_float`, `window.toggle_fullscreen`) when target windows are still live/non-reused, current layout intent (WM/layer) matches the after-state, and the session is unlocked. `window.close` transactions and rollback records are irreversible and rejected with `irreversible_transaction` (no fake undo). History is bounded (16 records), NOT portable across authority sessions, and rollback itself is recorded as a transaction/event. |
| **Capture (agent primitive)** | Explicit authorized on-demand capture of one regular toplevel window's complete mapped hierarchy (toplevel + mapped popups + mapped subsurfaces) with signed window-relative bounds, hierarchy generation/freshness and out-of-band image fd | **IMPLEMENTED (explicit default-deny capability, D129/§42; D159/§68; D168/§74):** `control {"op":"capture","window_id":N,"expected_hierarchy_generation":H?,"expected_layout_generation":G?,"expected_session_id":S?}` / `pikes capture --window ID [--output PATH] [--if-hierarchy-gen H]`; requires same-UID peer + configured `--trusted-agent-capture PATH`/`--trusted-controller PATH,caps` capture capability + unlocked running session; rejects unauthorized/locked/busy/stale-session/stale-layout/stale-hierarchy/unknown/destroyed/unmapped/oversized targets; bounds cover the union of root and mapped popup/subsurface visible rects with signed `origin_x/origin_y` (popups may extend left/up/right/down of the parent; subsurfaces stay parent-clipped; unrelated windows/panels/lock surfaces excluded); response carries `origin_x`, `origin_y`, `width`, `height`, `hierarchy_generation` (deterministic nonzero window-relative geometry plus committed input-routing fingerprint stable across content-only commits, snapshot/generation, worker recovery and whole-window desktop placement, changing on popup map/unmap/reposition, subsurface move/size, root geometry/resize/layout geometry, surface replacement or ordered input-region presence/overflow/rectangle change) plus `content_generation`/`geometry_generation=layout_generation`; stale hierarchy errors include expected/current hierarchy stamps; software/nested worker materializes over existing snapshots/IPC into an authority memfd as PPM P6 and hashes it; GPU/guest/in-process report `capture_unavailable` honestly; metadata ≤4 KiB + `SCM_RIGHTS` fd, max 4096 per axis / 8,388,608 px / PPM ≤25,165,888 B (~24 MiB) / worker working ≤~56 MiB, 4 pending / 64 MiB aggregate pending payload metadata / 2 s (D140/§50; capabilities limits expose the six new capture fields); hidden workspaces supported; no pixel/hash in status/journal/diagnose/events/logs and no continuous screenshot service or authority encoder. |
| **Target-bound input (agent primitive)** | Explicit authorized atomic pointer/key/text input bound to one stable `window_id`, exact authority session and optional layout/geometry/hierarchy generation | **IMPLEMENTED (explicit default-deny capability, D131/§43; D159/§68; D168/§74; D189/§90; D204/§105):** `control {"op":"input","window_id":N,"expected_session_id":S,"expected_layout_generation":G?,"expected_hierarchy_generation":H?,"action":{...}}` / `pikes input`; requires same-UID peer + configured `--trusted-controller PATH,input` capability + unlocked session; pointer actions use **signed window-relative hierarchy coordinates** (`x: i32`, `y: i32`; `|coord| <= MAX_SURFACE_DIM`) validated against the same `capture_hierarchy_layers` signed bounds and mapped to output `(placed.x + x, placed.y + y)`, so negative coordinates on a popup extending left/up route to the popup with popup-local coordinates while points outside the hierarchy reject `invalid_target`; unrelated windows/layers/grabs reject `no_target` instead of redirecting; keyboard taps require target hierarchy effective focus, bypass WM shortcut consumption, temporarily apply/restore modifiers and preserve popup-grab focus; D204 `text` is one atomic layout-independent request: CLI resolves 1..=1024 UTF-8 bytes outside the authority into a distinct character table (≤432) + bounded index sequence (rejecting controls except newline/tab, empty/oversized/overflow and `--modifiers`; newline→reserved Return input 28/XKB 36, tab→reserved Tab input 15/XKB 23), authority requires unlocked D188 actual ordinary focused target + keyboard object, builds/structurally validates up to 9 ONE_LEVEL phase keymaps over a 48-key ordinary input pool (XKB 10..=65, excluding structural/modifier keys), sends each phase keymap plus zero modifiers only to the focused client connection's keyboards, delivers ordered press/release pairs directly through `keyboard.key` bypassing configured binding/global-shortcut/adapter/WM dispatch, and restores the active human keymap and real modifiers/held state without mutating authority input state; responses add `delivery` (`dispatched`/`none`), `acceptance=unconfirmed` and `text_chars`; works while worker recovers; truthful `dispatched`/`accepted`/`consumed` status + event counts + pre-dispatch content/geometry/hierarchy generation; journal records only action kind/outcome/`window_id` (never raw input/keymap text); CLI default button left=272 with closed aliases left/right/middle/side/extra/forward/back/task. |
| **Propose** | Optional external diagnostic process/model reads bounded redacted evidence and returns a typed proposal | **NOT IMPLEMENTED — open gate.** No diagnostic/model process, proposal schema, LLM/model runtime or provider integration exists. |

All stages are **model-optional**: deterministic recovery, lock/unlock,
presentation and courts never wait for a model or control-plane transaction.
Interfaces are local Unix-socket only (`ctl.sock` in the private 0700 runtime
dir, same-uid peer check); there is no network transport and no daemon.
Authorization is **local same-UID private-socket CLI trust only** for
observation and layout mutations: no delegated, per-agent or role-based
permission model is implemented. Capture and input are the narrow explicit
scoped capabilities (`scoped_agent_permissions =
explicit_trusted_controller_exe_capabilities_capture_and_input`): an explicit
trusted-controller executable allowlist + per-capability bit + unlocked
session, default deny; executable trust is not hostile same-UID isolation and
no delegated agent identity exists (`capabilities.authorization` states this
explicitly and marks general scoped/delegated agent permissions unsupported).
The six layout/observation operations remain frozen; `capture` and `input`
are the two documented agent-primitive exceptions (D129/§42, D131/§43).

## Canonical protocol (single source: `src/core/control.rs`)

One versioned, typed protocol is shared by the authority, the CLI and external
local adapters:

- **Protocol:** `pikes-control`, `protocol_version = 6` (D159 added signed
  hierarchy capture bounds/fields, hierarchy generation/precondition/error and
  signed input coordinates; D131 added explicit target-bound `input`; D129
  added explicit `capture`; D88 added the closed action set/shared WM
  vocabulary fields; version 2 was the single `layout.move_window` slice),
  one bounded JSON request/response object per
  newline-delimited `ctl.sock` command (`control <json>`). Requests are limited
  to 400 bytes JSON (within the existing 512-byte control line bound);
  responses are capped at 32 KiB globally (`MAX_CONTROL_RESPONSE_BYTES`) with
  per-operation bounds (capabilities ≤32 KiB, inspect ≤32 KiB, events ≤32 KiB,
  validate/apply/rollback ≤16 KiB, capture metadata ≤4 KiB with pixels only
  out-of-band, input metadata ≤4 KiB).
- **Canonical definitions:** `src/core/control.rs` is the single source of
  truth for operation names/permissions, the closed action enum, error codes,
  limits, session/generation semantics, request parsing, pure simulation and
  every response schema (field names, kinds, required flags, bounds). Prose
  descriptions, capability documentation tables and the capabilities renderer
  live in the presentation-only `src/core/control_presentation.rs`; human CLI
  formatting lives only in `src/control_cli.rs`. Typed validation/semantics
  and canonical JSON remain in the authority (the wire protocol); the
  authority renders every response through a validating `SchemaBuilder` that
  enforces canonical field order/kind/required coverage and fails closed on
  internal mismatch. `capabilities` is generated from the definitions,
  including machine-readable schema descriptors.
- **Requests are closed:** unknown fields, duplicate keys, wrong types,
  non-integer numbers, unsupported protocol versions, malformed action JSON,
  malformed/missing required `expected_session_id` on mutations and over-bound
  requests are rejected with a canonical `ok:false` error response
  (`invalid_request`, `unsupported_version`, `invalid_action`,
  `unsupported_action`, `invalid_target`, `stale_session`,
  `stale_layout_generation`, `stale_hierarchy_generation`, `unknown_window`,
  `window_gone`, `not_focused`, `no_target`, `state_rejected`, `unauthorized`,
  `locked`, `busy`, `capture_too_large`, `capture_unavailable`, ...) without
  state change or panic.
- **Response envelope:** `{"ok":true|false,"protocol":"pikes-control",
  "protocol_version":7,"op":"...",...}`; success responses include
  `authority_session_id`, `authority_state_generation`, `layout_generation` and
  `presentation_seq` (capabilities is static/self-describing). Errors include a
  closed `error` code plus `expected_layout_generation`/`current_layout_generation`
  and `expected_hierarchy_generation`/`current_hierarchy_generation` where
  relevant and the same current stamps.
- **Lossless 64-bit integers (D165, protocol v7):** the largest integer that a
  JavaScript `Number` (IEEE-754 double) represents exactly is
  `MAX_SAFE_JSON_INTEGER = 9_007_199_254_740_991` (`2^53 - 1`). Identifier,
  generation, epoch, transaction, sequence, timestamp and opaque event-payload
  fields (`window_id`, `moved_window_id`, `snapshot_id`, `*_generation`,
  `generation`, `epoch`/`*_epoch`, `txn`/`new_txn`/`target_txn`/`rolled_back_txn`,
  `seq`/`capture_seq`/`input_seq`/`since`/`oldest_sequence`/`newest_sequence`,
  `presentation_seq`, `journal_last_seq`, `recovery_last_event_seq`, timestamps
  and event fields `a`/`b`/`c`/`d`) are emitted as canonical decimal JSON
  strings regardless of magnitude. All other `u64`/`i64` fields stay JSON
  numbers while within `[-(2^53 - 1), 2^53 - 1]` and are emitted as canonical
  decimal strings above that range, so no JSON consumer can lose precision.
  Rust keeps native integers internally; `JsonValue::as_u64`/`as_i64` and request
  parsing accept both JSON numbers and canonical decimal strings (rejecting
  leading-zero/plus/-0/overflow spellings), while `render_request_json` emits
  the lossless form. The native `u64`/`i64` schema kinds therefore mean lossless
  integers under this rule; bounded dimensions/limits/counts remain safe JSON
  numbers. `pikes status --json` and `pikes wait --json` apply the same helper to
  their client-side convenience fields. Rust max-value round-trips and IEEE-754
  boundary semantics are tested in `src/core/control.rs`; Node.js and Python
  runtimes are not present in the pinned image (and no Python is permitted in
  this repository), so those consumer runtime checks are SKIP, not claimed.
- **Operations (8):** `capabilities`, `inspect`, `events` (read-only);
  `validate` (dry-run read); `capture` (authorized read-only materialization
  with explicit controller capability, §42); `input` (authorized target-bound
  atomic pointer/key dispatch with explicit controller capability, §43);
  `apply`, `rollback` (authorize/mutate). `input` is side-effecting
  (`read_only:false`) but never mutates layout; it requires
  `expected_session_id` and accepts optional `expected_layout_generation`.
  The CLI `--json` output is the exact canonical response; local
  `pikes capabilities` renders the same canonical document from the shared
  module.
- **No hooks required in production:** the control plane is production code
  (not feature-gated by `lab-hooks`); `lab-hooks` remains non-default and
  absent from production builds.

### CLI syntax

```sh
pikes capabilities [--runtime-dir DIR] [--json]
pikes inspect <workspace|scene|renderer|resources|policies|recovery|metrics|surface KEY> \
    [--runtime-dir DIR] [--explain] [--json]
pikes status [--runtime-dir DIR] [--json] [--color auto|always|never] [--no-animation]
pikes events [--runtime-dir DIR] [--since N] [--json] [--follow] [--jsonl] [--interval-ms N]
pikes wait [--runtime-dir DIR] --for CONDITION [CONDITION FLAGS] [--timeout DURATION] [--json] [--color auto|always|never] [--no-animation]
pikes watch [--runtime-dir DIR] [--interval-ms N] [--once] [--json] [--color auto|always|never] [--no-animation]
pikes validate (move WINDOW_ID --workspace N | swap WINDOW_ID --direction D |
    focus WINDOW_ID | focus-direction WINDOW_ID --direction D |
    workspace N | float WINDOW_ID | fullscreen WINDOW_ID | close WINDOW_ID |
    layout.move_window WINDOW_ID --workspace N | ACTION_JSON | --action-json JSON) \
    [--session ID] [--if-layout-gen G] [--runtime-dir DIR] [--json]
pikes apply (same action forms) --session ID --if-layout-gen G [--runtime-dir DIR] [--json]
pikes rollback TXN --session ID --if-layout-gen G [--runtime-dir DIR] [--json]
pikes capture --window WINDOW_ID [--output PATH] [--session ID] [--if-layout-gen G] \
    [--if-hierarchy-gen G] [--runtime-dir DIR] [--json]
pikes input --window WINDOW_ID --session ID [--if-geometry-gen G|--if-layout-gen G] \
    [--if-hierarchy-gen G] [--runtime-dir DIR] [--json] (move X Y | click X Y \
    [--button left|right|middle|side|extra|forward|back|task|CODE] |
    axis X Y vertical|horizontal VALUE | key KEYCODE [tap] [--modifiers MASK] |
    text STRING)
pikes diagnose [--runtime-dir DIR] | pikes diagnose --schema
pikes ctl [--runtime-dir DIR] <status|diagnose|journal|omarchy-state|...|quit>
```

**Runtime-directory selection (D162/D166/D167, client-only):** these
client/control commands resolve the authority runtime directory in strict order: explicit
`--runtime-dir DIR` (always wins; existing duplicate/invalid semantics and no
privacy checks), else `PIKES_RUNTIME_DIR` (must be a non-empty absolute path;
invalid values are rejected clearly), else bounded discovery under
`$XDG_RUNTIME_DIR/pikes/` (requires non-empty absolute `XDG_RUNTIME_DIR`;
immediate children only, bounded to 64 entries, no recursion; candidate must be
a real non-symlink private directory owned by the current euid containing a
real non-symlink `ctl.sock` Unix socket; liveness uses a bounded non-blocking
connect/poll under a 250 ms total deadline; exactly one live candidate is used,
zero returns a clear error with `--runtime-dir`/`PIKES_RUNTIME_DIR` guidance,
and more than one returns the live count and requires explicit selection,
never guessing). A liveness probe that times out or fails transiently (not a
clear `ECONNREFUSED`/`ENOENT` absence) fails closed as uncertainty and is never
treated as an absent session that would make another session look unique.
`pikes session` without `--runtime-dir`/`PIKES_RUNTIME_DIR` automatically
creates a unique private 0700 namespace under `$XDG_RUNTIME_DIR/pikes/l-<id>`
using the supervisor's atomic per-launch namespace machinery (validating that
both `XDG_RUNTIME_DIR` and the `pikes` root are real private directories owned
by the current user), prints the created runtime path on stderr, and removes
that auto-created namespace when the session exits. `PIKES_RUNTIME_DIR`
selected runtime directories are user-managed and never removed. `capabilities`
without `--runtime-dir` still renders the local canonical definitions,
`diagnose --schema` remains runtime-free, and `session-supervisor`/`worker`/
`omarchy-adapter` keep their existing explicit runtime behavior.

Without `--json`, the CLI prints a concise human summary derived from the
canonical response; `--json` emits the canonical authority JSON unchanged
(`capabilities` without `--runtime-dir` uses the shared canonical definitions
locally and produces the identical document). Exit status is 0 for `ok:true`
and 1 for `ok:false`/transport failure; `validate` reports `valid:false` with
`ok:true` so scripts inspect `valid`/`validation_errors`.

### Client-only presentation commands (binary-only, not authority protocol)

`pikes wait`, `pikes events --follow/--jsonl`, `pikes watch`, the shared help
registry, static shell completions and bounded session discovery live only in
the `pikes` binary (`src/cli/**`, excluded from trusted authority SLOC and
absent from `pikes::*`). They poll the existing read-only `events`, `inspect`
and `status` endpoints or render static client metadata; they add no authority
protocol, watcher, thread, queue or policy behavior. Client-derived schemas
(`pikes-wait/1`, `pikes-watch/1`, `pikes-status/1`) are convenience envelopes,
not canonical authority control schemas. Session discovery (D162/D167) resolves
explicit `--runtime-dir`, then `PIKES_RUNTIME_DIR`, then exactly one unambiguous
live private session under `$XDG_RUNTIME_DIR/pikes/`; zero/multiple candidates
fail clearly and are never guessed, and transient/timeout liveness uncertainty
fails closed instead of treating that candidate as absent. Automatic `pikes
session` namespace creation (D166) is an `src/main.rs` + `src/supervisor.rs`
helper reusing the same private per-launch namespace machinery; it adds no
authority protocol change.

- `pikes wait [--runtime-dir DIR] --for worker-confirmed --transaction TXN |
  renderer-running [--epoch N] | locked | unlocked | content-changed --window ID
  --after GEN [--timeout DURATION] [--json] [--color auto|always|never]
  [--no-animation]`: polls at ~50 ms with a monotonic deadline (strict
  `ms|s|m`, default `5s`, max `300000ms`). Success exit 0; rejected,
  unsupported or `resync_required` exit 1; `superseded` exit 2; deadline
  timeout exit 124 with a structured `outcome=timeout reason=deadline` (not a
  rejection/failure claim). Plain output is one stable `wait ok=... outcome=...
  key=value... elapsed_ms=N` line; `--json` is one compact `pikes-wait/1` line
  with no ANSI. `worker-confirmed` scans retained journal pages (bounded to 16
  pages / 2048 events) starting from `oldest_sequence - 1` so retained history
  is not misreported as a gap, then polls `since=cursor`; an in-wait
  `resync_required`/lost-history response returns explicit `resync_required`
  exit 1 instead of waiting blindly. It can only observe retained or future
  journal events (ring retention limit). `content-changed` matches only the
  target `window_id` entry's `scene_generation > GEN`; window absence is not
  success. Interactive TTY waits may show an ASCII spinner only after ~120 ms
  at ~8 Hz, cleared with carriage-return/spaces (never percentages or delay of
  fast completion); non-TTY, `--json`, `--no-animation` and `TERM=dumb` emit no
  spinner.
- `pikes events [--runtime-dir DIR] [--since N] [--follow] [--jsonl] [--json]
  [--interval-ms N] [--color ...] [--no-animation]`: without
  `--follow/--jsonl`, existing canonical behavior is unchanged. One-shot
  `--jsonl` sends one `events` request from `--since` (default 0) and prints
  each canonical event record as one compact JSON line (no wrapper/ANSI); event
  records have no `type` field. When history is incomplete (`resync_required`
  or `missed > 0`) it emits an explicit control line
  `{"type":"resync","required":true,"reason":"history_gap",
  "oldest_sequence":N,"newest_sequence":N,"missed":N,"dropped_total":N}`.
  `--follow` tails from `--since N` or, by default, from the current
  `newest_sequence` (tail semantics, prior events not printed); it pages
  `has_more` bounded to 16 pages per cycle, emits each `seq > cursor` exactly
  once in ascending order, sleeps `--interval-ms` (20..=1000, default 100)
  only when caught up, and emits the same explicit resync control line (JSONL
  stdout) or `resync_required ...` warning (human stderr) before continuing
  from `oldest_sequence.saturating_sub(1)`. Human follow prints one stable
  `seq=... epoch=... gen=... layout_gen=... kind=...` line per event with
  closed fields in fixed order and `display_text` sanitization. Transport or
  parse errors go to stderr with exit 1; JSONL never emits ANSI/spinner even
  with `--color always`.
- `pikes watch [--runtime-dir DIR] [--interval-ms N] [--once] [--json]
  [--color ...] [--no-animation]`: client polling of `ctl status` only (no
  authority watcher). `--once` renders exactly the `status` plain/pretty output
  (or compact `pikes-watch/1` JSON with `--json`); continuous mode prints the
  first frame immediately, then only changed selected reports (deduplicated),
  with `--interval-ms` 50..=5000 (default 500). Non-TTY plain frames are one
  stable `watch ok=true ...` line in status field order; TTY/`--color always`
  uses the styled status block; `--json` is one compact `pikes-watch/1` line
  per changed frame with no ANSI. No spinner, clear screen or alternate
  screen; transport/parse errors exit 1.
- **Help and completions (D157, client-only):** `src/cli/help.rs` is one closed
  registry for the 19 user-facing commands (`status`, `wait`, `watch`, `events`,
  `capabilities`, `inspect`, `validate`, `apply`, `rollback`, `capture`,
  `input`, `diagnose`, `ctl`, `session`, `session-supervisor`, `worker`,
  `omarchy-adapter`, `help`, `completions`) used by top-level help,
  per-command help and completions. `pikes --help`/`-h`/`help` prints concise
  top-level help to stdout and exits 0; `pikes help COMMAND` and
  `pikes COMMAND --help`/`-h` print focused plain help (including
  `usage: pikes <cmd>`) to stdout and exit 0 for every registered command,
  with help winning over other flags (`events --follow --help`,
  `status --help --json` stays plain help). Unknown help exits 1 with bounded
  sanitized stderr and empty stdout; normal plain/JSON runtime output and error
  parsing are unchanged and `src/control_cli.rs` changes only two resolver call
  sites (D162). Commands taking `--runtime-dir DIR` document accurate session
  selection: explicit/env/one-unambiguous-live-discovery for `status`,
  `wait`, `watch`, `events`, `inspect`, `validate`, `apply`, `rollback`,
  `capture`, `input`, `diagnose` and `ctl`; explicit-only for `session` and
  `omarchy-adapter`; explicit-query-only for `capabilities`. `src/cli/completions.rs` renders static,
  deterministic, bounded (below 64 KiB) bash (`_pikes` +
  `complete -F _pikes pikes`), zsh (`#compdef pikes`, `_arguments`/`compadd`)
  and fish (`complete -c pikes ...`) scripts from the same registry: `pikes
  completions bash|zsh|fish` writes to stdout and exits 0; missing, unknown or
  extra arguments exit 1 with clear stderr and empty stdout. Scripts contain no
  environment/user data, timestamps, ANSI, file writes, config autodetection or
  command execution; no completion is executed by the service and no new crate
  or authority behavior is added.

### `capabilities`

Self-describing interface generated from the canonical tables and
presentation-only documentation: protocol version (6); the eight operations
(six frozen plus explicit `capture` and `input`) with permission (`read` vs
`authorize_mutate` vs `authorize_capture` vs `authorize_input`), read-only flag,
expected-layout-generation and expected-session requirements, transport and response
bound; supported actions with reversibility, `requires_window_id`,
target-workspace range, preconditions and reverse action; explicit `unsupported_actions` (`config.set`,
`presenter.set_preference`, `lock.takeover`, `input.inject`,
`layout.swap_focused`, `arbitrary_command`); permissions, an explicit
`authorization` object (local same-UID private-socket CLI trust only;
`delegated_agent_permissions=none_not_implemented`;
`scoped_agent_permissions=explicit_trusted_controller_exe_capabilities_capture_and_input`;
`agent_identity=not_supported_local_same_uid_only`; no general per-agent/role/
scoped model), constraints, limits
(request/response/inspect/events/mutation/event-record/history/scene/window
cap plus `max_capture_response_bytes`, `max_capture_dim`, `max_capture_pixels`, `max_capture_file_bytes`, `max_capture_working_bytes`, `max_pending_captures`, `max_pending_capture_bytes`, `max_input_response_bytes`, `max_input_text_bytes=1024` and `max_request_bytes=4096`),
three-counter generation/session semantics (authority state, layout intent,
presentation sequence; window identity scheme; `presentation_binding` and
closed `presentation_outcomes=presented_or_presentation_superseded`),
`confirmation_levels` (`accepted`/`worker_confirmed` available;
`worker_confirmed` requires worker scene-ack at or beyond the
committed scene generation with unchanged committed layout generation/session/
layout intent; `parent_acknowledged` available only when built with
`nested-presenter`, evidence is actual parent frame callback/wl_buffer release;
`parent_presentation_confirmed` unavailable with
`evidence=not_available_parent_presentation_feedback_protocol_not_bound`;
`physical_presentation_confirmed` unavailable on software/nested/synthetic
guest paths with `evidence=not_available_software_nested_guest_paths`), every response schema
descriptor and explicit `unsupported` capabilities (including
`delegated_agent_permissions`, general `scoped_agent_permissions` (the bounded
capture/input controller capabilities are explicit),
`unbounded_input_injection_or_general_agent_access`,
`application_level_input_success_confirmation`, `continuous_screenshot_service`,
`gpu_backed_capture`, `clipboard_history_or_sync`,
`physical_presentation_confirmed_unavailable_software_nested_guest`, LLM inference, network
transport, arbitrary command execution, general config transactions, agent
proposal engine, control-protocol lock takeover/input injection, shell
evaluation).

### `inspect <target>`

All targets are read atomically in one authority dispatch and stamped with the
same `authority_session_id`, `authority_state_generation`,
`layout_generation` and `presentation_seq`:

- `workspace`/`workspaces`: 10 workspaces, active workspace, top-level
  `focus` = actual ordinary keyboard recipient or null, usable area, ordered
  windows with opaque key (`connection:surface`), stable authority-assigned
  `window_id`, index, tile/float/fullscreen rect, source/configured geometry,
  configured-active/focused/remembered_focus/floating/fullscreen/visible
  flags, scene presence/generation, bounded app_id/title metadata. D188/§89:
  `focused` is actual ordinary keyboard focus (at most one window, zero while
  locked or when a layer/panel/popup owns input); per-workspace
  `remembered_focus` is distinct workspace focus memory (renamed from the
  former workspace `focus` field and also exposed as a window boolean);
  `visible` is accepted composed-scene membership (hidden workspace/special
  and locked ordinary windows false; D190/§91: while a named special is shown,
  the current normal workspace remains composed dimmed beneath it, so its
  windows are `visible: true`/counted but receive no input and stay unfocused).
  Floating windows use deterministic bounded 2/3 usable-area rects,
  fullscreen uses the full output rect, and the D172 native maximized mode
  uses the workspace work area (usable area minus `gaps_out`); all are
  excluded from dwindle tiling and stack above tiled windows within the
  regular layer (tiled < floating < fullscreen/maximized < layer
  top/overlay). Metadata is
  explicitly `untrusted_desktop_metadata`: bounded, control-stripped,
  JSON-escaped and never journaled.
- `scene`: visible layers bottom→top with stack index, surface, optional
  `window_id` for window layers, kind
  (`background|bottom|toplevel|top|overlay`), tile/source rects, content
  generation, opaque snapshot id, visibility; scene/acked generations,
  `confirmation_level` (`worker_confirmed` only when the running
  worker acked the current scene generation, else `unavailable`),
  `physical_presentation_confirmed` (false on software headless, nested and synthetic guest paths), visible/
  retained/hidden counts, locked flag and truncation flag
  (≤32 layers reported).
- `renderer`: presentation mode (worker/in-process), current/preferred
  presenter, worker phase/epoch/output epoch, spawns/refusals/restarts/
  consecutive failures/retired/retired cap, presenter transitions/failures,
  fallback used/reason/epoch/threshold/window/budget/in-window count, WM
  enable flag, scene/acked generations.
- `resources`: snapshots/live bytes/budget/transport, in-flight, pending
  callbacks/removes/scene-callbacks, scene-pending/restoring, arena bytes/free/
  allocations/reuses/retiring slots/quarantine+direct reclaims, reader-epoch
  entries, accepted/active connections, retired workers/quarantine requests/
  hold.
- `policies`: WM enabled/workspace count, snapshot transport/budget, fallback
  thresholds/budget, lock phase/locked/lock output counts (committed vs
  verified-secure)/required generation/trusted-locker policy+count, input
  source policy/enabled/trusted count, theme source, binding-table mode
  (`default`|`configured`)/generation/records/defaults_active (D90), and
  minimal WM style config `wm_layout_policy` (`dwindle`), `wm_gaps_in`,
  `wm_gaps_out`, `wm_border_size`, `wm_col_active_border`,
  `wm_col_inactive_border` (D103–D105). No
  secrets, env or paths.
- `recovery`: worker/output epochs, last fault class, recovery in progress,
  last recovery journal event/seq/gen/epoch, last detect/recover durations,
  restore watermark, presenter transitions/failures/fallback, journal summary.
- `metrics`: bounded counters/durations (uptime, commits/rejects/stale/
  duplicate, connections, worker stats, WM command/transaction counters,
  hidden commits, IPC counters, snapshot counters, control accepted/reaped/
  pending/applied/rejected/rolled_back/rollback_rejected/presented/
  presentation_superseded/pending_presentations/history).
- `surface KEY [--explain]`: tracked flag, optional stable `window_id`, WM geometry/order/focus/visibility,
  scene presence/generation/stack index, configure state, bounded metadata.
  With `--explain`, typed `decision_codes` plus evidence fields with explicit
  `*_verified` flags (`hidden_workspace`, `locked_override`, `not_mapped`,
  `tile_rect`, `stacking_order`, `focus_reason`, `configure_state`,
  `buffer_transport`, `present_verified`, `hidden_reason`) using the same
  confirmation vocabulary (`worker_confirmed`, `parent_acknowledged`,
  `parent_presentation_confirmed=false`, `physical_presentation_confirmed=false`,
  `confirmation_level`) and an explicit `unavailable` list
  (`client_pixel_content`, `layer_opacity_occlusion`,
  `worker_internal_frame_state`, `parent_presentation_confirmed`,
  `physical_presentation_confirmed`). Reasons are
  never fabricated: unavailable evidence is reported as unavailable,
  `present_verified`/`worker_confirmed` are true only when the
  current scene generation has been acknowledged by the running worker, and
  physical presentation/scanout confirmation is never claimed on software headless, nested or synthetic guest paths.

**Redaction/privacy:** all untrusted metadata is bounded JSON-escaped text
(app_id ≤64 bytes, title ≤128 bytes, control characters stripped before
storage); no pixels, clipboard, keystrokes/keycodes, credentials, environment
variables, runtime/output paths or raw worker error text are emitted. Raw
PIDs and `last_worker_error` are never exposed.

### `events [since N]`

Bounded monotonic history backed by the existing in-memory journal (128-entry
ring, at most 64 records per read; **no separate TSDB, no per-watcher stream** —
poll-based snapshot only so a slow watcher cannot block input/presentation).
Response includes `authority_session_id`, `since`, `capacity`,
`oldest_sequence`, `newest_sequence`, `dropped_total`, `missed`,
`resync_required`, `has_more`, `returned` and `events` (plus the common
`layout_generation`/`presentation_seq` stamps). Each event carries `seq`,
`epoch`, `generation`, `layout_generation`, `presentation_seq`, `session_id`,
closed `kind`, scalar fields `a..d`, typed closed detail where applicable
(`action`, `outcome`, `event`, `txn`, `target_txn`, `new_txn`,
`scene_generation`, optional `acked_scene_generation`, `from`, `to`, `reason`)
and `confirmation_level` where a milestone proves one (`accepted` for
applied/rolled_back; `worker_confirmed` only for exact worker
scene-ack evidence).

Event kinds include existing client/worker/recovery/lock/input/presenter-
fallback/WM-transaction records plus new bounded control-plane kinds:
`control_transaction` (applied/rejected with closed action code, transaction
id, generation and `confirmation_level=accepted` for applied), `control_rollback`
(rolled_back/rejected with target/new transaction ids and
`confirmation_level=accepted` for rolled_back),
`control_transaction_presented` (emitted when the authority observes worker
scene-ack evidence `scene_acked_generation >= transaction scene_generation`
while the transaction's committed `layout_generation`, session id, committed
status and WM/layer layout intent are unchanged and the session is unlocked;
the event reports `outcome=presented`, the transaction `scene_generation` and
the actual `acked_scene_generation`, with
`confirmation_level=worker_confirmed`) and
`control_transaction_presentation_superseded` (bounded closed outcome
`presentation_superseded`, distinct from `accepted` and
`worker_confirmed`, with no `confirmation_level`; emitted with the
transaction `scene_generation`, `committed_layout_generation` and
`current_layout_generation` — plus the event's `layout_generation` stamp —
when any layout/focus/workspace/window/layer/output/lock/security transition
changes `layout_generation` before the pending ack, or when the session
mismatches or the transaction is no longer committed. Pending presentation is
swept eagerly on every `layout_generation` bump and removed boundedly so a
superseded transaction can never confirm later, including when a later layout
structurally equals an earlier one (A→B→A advances the monotonic generation).
Content-only commits that advance scene generation before the ack do not lose
this milestone; worker kill/restart with unchanged layout generation preserves
pending eligibility and a replacement worker's covering ack can promote it.
no event ever emits `parent_presentation_confirmed` or
`physical_presentation_confirmed` on software headless, nested or synthetic
guest paths; a transaction's `applied` milestone never implies presentation.
The bounded `capture` event kind records only outcome
(`requested`/`fresh_worker`/`unavailable`/`rejected`), `window_id`, `width`
and `height` (dims zero on rejected requests); it never includes pixels, image
hash, image bytes, output paths or a presentation-success claim. The bounded
`agent_input` event kind records only outcome
(`dispatched`/`accepted`/`consumed`/`rejected`), closed `input_action` kind and
`window_id`; it never includes raw keycodes, coordinates, buttons, modifiers,
text or request payloads.
The five levels are defined in `capabilities.confirmation_levels`: `accepted`
(authority atomic apply), `worker_confirmed` (exact worker scene ack),
`parent_acknowledged` (parent frame callback/buffer release; not display
proof), `parent_presentation_confirmed` (actual parent presentation feedback
protocol; unavailable/never emitted in this checkout), and
`physical_presentation_confirmed` (future real kernel DRM scanout/fence
completion evidence only; not available in this checkout).
`resync_required` is true when `since` predates still-retained history (records
were dropped); `missed` reports gap + records omitted by the read bound;
`has_more` reports retained records beyond the returned bound.

### Three generation concepts (do not conflate)

- **Authority state generation** (`authority_state_generation`, existing):
  monotonic counter advanced on every observable authority state transition
  (accepted events, WorkerPresented/restarts, lock transitions, etc.). It is
  the diagnostic/inspect stamp, not the layout precondition.
- **Layout generation** (`layout_generation`, new): advances ONLY on
  layout-intent-relevant changes. Exact increment sites are centralized in
  `SessionState::bump_layout_generation` (`src/session/window_identity.rs`):
  stable window identity map/unmap/destroy/remap; WM/workspace membership,
  order, active workspace, focus or window set changes; output geometry
  changes (fixed headless geometry in this slice); layer-shell map/unmap,
  layer, anchor, requested size, exclusive zone, margins or stack-order changes;
  and security-relevant state changes (lock phase engaging/locked/lost/takeover/
  unlock and lock-surface registration/destroy). It MUST NOT advance on
  content-only changes: snapshot commits/content updates (visible or hidden),
  frame/presentation sequence, worker/presenter restart/recovery/epoch/
  fallback, pointer motion, modifier/key held state, journal writes or
  control-plane reads. Any layout-gen increment invalidates a conditional
  layout request (coarse semantics; no dependency tracking).
- **Presentation sequence** (`presentation_seq`, existing worker presented
  watermark; also `presented_seq` in status/diagnose): advances when new worker
  frames are acknowledged/presented; reported separately in inspect/events and
  never conflated with `layout_generation`. `validate` predictions are
  presentation-independent (`presentation_independent:true`).
- **Capture hierarchy bounds/generation (D159/§68):** `capture` bounds cover
  the union of the target's root toplevel and mapped popup/subsurface visible
  rects with signed window-relative `origin_x`/`origin_y` (i64) and
  `hierarchy_generation` (u64). Image pixel `(u,v)` corresponds to
  window-relative `(origin_x+u, origin_y+v)`; root content origin maps to image
  pixel `(-origin_x, -origin_y)`. `hierarchy_generation` hashes ordered layer
  surface identities and image-local geometry/src/clip/source dimensions; it
  excludes content generations/snapshots, worker recovery and desktop
  placement changes but changes on popup map/unmap/reposition, subsurface
  move/size, root geometry/resize/layout geometry or surface replacement.
  `capture` and `input` accept optional `expected_hierarchy_generation`;
  mismatch rejects `stale_hierarchy_generation` with expected/current stamps.
  `input` `x`/`y` are signed i32 in the same window-relative hierarchy frame;
  popup-outside-parent clicks at negative coordinates route to the popup with
  popup-local coordinates, out-of-hierarchy coordinates reject `invalid_target`,
  and unrelated windows/layers still reject `no_target`.
- **Capture generations/freshness (D129/§42):** `capture` responses carry
  `content_generation` (opaque hierarchy content fingerprint, independent of
  layout placement), `geometry_generation` (= `layout_generation` at request),
  `worker_epoch`, monotonic `capture_seq`, and `freshness=fresh_worker` only
  after epoch-matched worker success + validated PPM header/size/hash, else
  `unavailable`; these are capture metadata, not user-presentation proof.
- **Capture independent bounds (D140/§50):** capture geometry is bounded
  independently by max dimension 4096 per axis, 8,388,608 pixels, PPM file
  ≤25,165,888 B (3·pixels+64, ~24 MiB), worker transient working memory
  ≤~56 MiB (xRGB compose + PPM), 4 pending requests and 64 MiB aggregate
  pending payload metadata. Checked `capture_geometry_fits` (overage →
  `capture_too_large`) and `capture_pending_budget_allows` (count/aggregate
  overage → `busy`) are shared by authority, worker and IPC; the worker rejects
  over-bound geometry before allocating/composing/writing output and retains
  no permanent framebuffer. `capabilities.limits` and its schema expose
  `max_capture_dim`, `max_capture_pixels`, `max_capture_file_bytes`,
  `max_capture_working_bytes`, `max_pending_captures` and
  `max_pending_capture_bytes`.
- **Input generations/truthful feedback (D131/§43):** `input` responses stamp
  pre-dispatch target `content_generation` and `geometry_generation` (=
  `layout_generation` at acceptance) plus monotonic `input_seq`, `status`
  (`dispatched` when input protocol events were enqueued to the target client's
  resources, `accepted` for authority acceptance with zero client events,
  `consumed` for popup-dismiss consumption without button delivery),
  `dispatched` bool and `dispatched_events` count, plus explicit `delivery`
  (`dispatched`/`none`) and `acceptance=unconfirmed` (and `text_chars` for
  `text`). They never claim the client committed content, application success
  or presentation; callers check later with `capture`/`inspect`/`events`.

Worked rule: a conditional layout transaction is invalidated by user layout/
window/focus/workspace changes or lock/unlock, but NOT by a video/animation
advancing frames or by a renderer restart. Presentation confirmation is bound
to the exact committed `layout_generation` and authority session id: it is
promoted only while that generation is still current (so A→B→A supersedes the
first A because the generation advanced twice), the transaction remains
committed and unlocked, and WM/layer layout intent still equals the committed
after-state; otherwise an explicit `presentation_superseded` event expires the
pending record. Lock/security transitions bump layout generation immediately
(engage/locked/lost/takeover/unlock and lock-surface register/destroy), so a
pre-lock pending transaction is superseded before lock acknowledgement and can
never confirm during lock or after unlock. Renderer restart/recovery does not
bump layout generation, so a pending transaction remains eligible and a new
epoch's ack covering its scene generation promotes it normally.

### Shared typed native command vocabulary and closed action set (D88)

One closed native command reducer (`src/core/wm.rs::WmCommand` +
`Wm::apply_command_in`) serves physical bindings, configured native Lua
tokens, the control plane and the future Hyprland IPC path. Commands are
`FocusPrev`/`FocusNext`/`FocusDirection(Left|Right|Up|Down)`/`FocusWindow`,
`SwapPrev`/`SwapNext`/`SwapDirection`,
`SwitchWorkspace(0..10)`/`SwitchWorkspaceRelative(i32)`/
`SwitchWorkspacePrevious`/`MoveToWorkspace { window, target, follow }`, `Close`,
`ToggleFloat`, `ToggleFullscreen`, `ToggleSplit` (D90 atomic follow; D91 focus-visibility
invariant rejects/skips obscured targets so keyboard input never reaches a
completely covered window). Semantics are shared; permissions are not:
physical/Lua shortcuts may resolve an implicit focused/current target at
dispatch time, while control-plane actions require explicit stable targets
plus exact session and layout-generation preconditions.

The control plane exposes eight closed actions (`src/core/control.rs::ACTIONS`),
all requiring `--wm`, unlocked session, exact `expected_session_id`, exact
`expected_layout_generation`, and valid admission:

| Action | Target fields | Reversible | Semantics |
|---|---|---|---|
| `layout.move_window` | `window_id`, `target_workspace` `1..=10`, optional boolean `follow` (absent=false) | yes | one atomic transition: append explicit window to target workspace tail with deterministic source/target focus; `follow=true` also switches active workspace to target and focuses the moved window in the same transaction/layout-generation advance; CLI `--follow|--no-follow` (move only, default no-follow) |
| `layout.swap_window` | `window_id`, `direction` | yes | swap explicit window with directional neighbor in stable order |
| `focus.window` | `window_id` | yes | focus explicit tracked window (switches to its workspace if hidden); obscured target validates/applies `no_change` |
| `focus.direction` | `window_id`, `direction` | yes | explicit window must currently be focused; focus nearest non-obscured directional neighbor on its workspace (`no_target` if only obscured candidates) |
| `workspace.switch` | `target_workspace` `1..=10` | yes | switch active workspace, restoring remembered focus |
| `window.toggle_float` | `window_id` | yes | toggle deterministic 2/3 usable-area centered/cascaded floating rect; excluded from tiling; stacks above tiled |
| `window.toggle_fullscreen` | `window_id` | yes | toggle full-output rect (covers exclusive zones; layer top/overlay still above); restore prior state/order |
| `window.close` | `window_id` | **no** | send `xdg_toplevel.close`; client may ignore; window stays tracked until actual unmap/destroy; `status:"close_requested"` |

Example canonical action:
`{"action":"layout.move_window","window_id":5,"target_workspace":10,"follow":true}`
(`follow` optional, absent=false). Schema: `action` label (closed enum) +
`window_id` (monotonic opaque `u64` decimal, never 0/reused) and/or `direction`
(`left|right|up|down`), `target_workspace` integer `1..=10`, and optional
boolean `follow` only for `layout.move_window`. Window ids are assigned by the authority
on first map, stable for the window's lifetime including unmap/remap while
protocol objects live, and NEVER reused within an authority session even
after destroy/disconnect (monotonic counter plus retired id removal; protects
against Wayland object-id reuse). Unknown, retired, destroyed or other-session
targets fail `unknown_window` (rollback targets fail `window_gone`). CLI
examples: `pikes validate move 5 --workspace 10 --if-layout-gen 4812 --session <ID>`
(or `--follow`/`--no-follow`), or `pikes apply focus-direction 5 --direction left --session <ID> --if-layout-gen G`.
Unknown actions (including the explicit `unsupported_actions` list) return
`unsupported_action` with `supported_actions`; malformed/out-of-range fields
return `invalid_action`/`invalid_target`. Close transactions are irreversible;
rollback of a close transaction fails `irreversible_transaction` and never
fakes a reopen.

`validate` performs pure WM simulation on a clone of authoritative WM state
through the shared command reducer: it checks `--wm` enabled, unlocked
session, no pending WM target, optional `expected_session_id` match
(`stale_session` as a validation error when supplied and mismatched), optional
`expected_layout_generation` match (`stale_layout_generation`), explicit
target window exists and is mapped (`unknown_window`), action-specific
preconditions (`same_workspace`, `not_focused`, `no_target`, `no_change`),
and current WM admission availability. It returns `valid`, `would_apply`,
`presentation_independent:true`, `current_layout_generation`, optional
`expected_layout_generation`, optional echoed `expected_session_id`,
`predicted_layout_generation` (current+1 only when the WM layout intent
changes; unchanged for `window.close`),
`predicted_authority_state_generation` (exact state-generation bumps from the
accepted WM target plus predicted input-routing change via side-effect-free
`InputState::wm_sync_would_change`), `predicted_scene_generation`, echoed
`action`, `validation_errors` (closed codes) and, when valid, `delta` (moved
window key + `moved_window_id`, source/target workspace, source/target indices,
focus before/after, visible windows after, per-workspace order/focus before/
after and resulting layout/configure rectangles with stable window ids).
Rejected validation has no delta and no predicted generation.

`apply` requires an explicit `expected_session_id` (matching the current
`authority_session_id`) and explicit `expected_layout_generation`. Preconditions
are checked in order: `--wm` enabled (`wm_disabled`), unlocked (`locked`), no
pending WM target (`busy`), exact session (`stale_session`, no state change/
layout advance), exact layout generation (`stale_layout_generation`, no
change), valid action simulation (`unknown_window`, `same_workspace`,
`not_focused`, `no_target`, `no_change`, `invalid_target`), and admission
availability (`deferred` under in-flight backpressure — rejected without
partial state; no accepted-pending limbo transaction). Reversible actions
apply the candidate WM state through the existing D42 atomic WM scene
transaction path (single scene target/generation and configure/input
advance), producing `txn`, `status:"committed"`, `action`,
`committed_authority_state_generation`, `committed_layout_generation`,
`scene_generation`, `confirmation_level` (`accepted`, or
`worker_confirmed` only if exact worker ack evidence is already
present), `physical_presentation_confirmed:false`, `presented_verified`,
`reversible:true` and bounded history counts. `window.close` sends only the
`xdg_toplevel.close` request: no WM state, layout generation, scene generation
or configure changes occur; the response is `status:"close_requested"`,
`reversible:false`, and the client remains authoritative over destruction
then the layout updates on actual unmap/destroy. Deterministic order/focus
rules: the explicit target window is removed from its source workspace order;
if it was the source workspace's focused window, source focus falls back to
the window now at the same index (last remaining, or none), otherwise source
focus is preserved; it is appended to the target workspace's order and
remembered as that workspace's focus when the target had no focus or the moved
window was the current focused window, otherwise the target's remembered focus
is preserved; `current_workspace` is unchanged. Floating/fullscreen toggles
preserve stable order and restore the previous geometry state on toggle back;
configure updates include `xdg_toplevel` state `fullscreen` (2) while
fullscreen, `maximized` (1) for the D172 native maximized binding,
`activated` (4) for focus, and client-requested
`set_fullscreen`/`unset_fullscreen` map onto the same reducer when state
differs. D173 maps client `set_fullscreen`/`unset_fullscreen` and
`set_maximized`/`unset_maximized` onto the same explicit-mode reducer (maximize
ignored while fullscreen; unmaximize clears only maximized; unset_fullscreen
clears only fullscreen) and preserves the covering mode on focus/map
takeover. The native `maximized` binding is not a new control-plane action;
control-plane `window.toggle_fullscreen` remains the full-output mode.
The capabilities document is derived only from static protocol descriptors and
is built once then reused; response bounds and canonical bytes are unchanged. A rejected `apply` records a bounded `control_transaction` rejected
event and never mutates WM/scene/input/configure state or advances generation.
A hidden-only change that produces no visible scene generation change is
`accepted` but has no `worker_confirmed` milestone (no new frame to
confirm).

### `rollback` semantics and reversibility limits

Rollback is addressed by transaction id (`txn`, numeric) and requires explicit
`expected_session_id` and `expected_layout_generation`. The authority stores
bounded before/after pure WM snapshots, after layer-layout state plus explicit
target `window_id`/window metadata for at most `MAX_TRANSACTION_HISTORY = 16`
transactions (oldest pruned, `history_dropped` reported). Transaction history
is memory-only and bound to one authority session: after a fresh authority
restart the session id changes and rollback/apply preconditions carrying the
old session id fail `stale_session`, while old transaction ids are not found.
Preconditions, in order: `--wm` enabled, unlocked, no pending WM target, exact
expected session (`stale_session`), exact expected layout generation
(`stale_layout_generation`), transaction exists (`transaction_not_found`),
not already rolled back (`already_rolled_back`), transaction reversible
(`irreversible_transaction` — `window.close` transactions and rollback
records themselves are irreversible/no fake undo), targeted window id still
resolves to the same live mapped window (`window_gone`; destroyed/reused id
rejected), and current layout intent (WM structure plus layer layout intent)
equal to the transaction's after-state (`transaction_superseded`, ignoring live
consumed-key tracking and all content/presentation changes). When valid, the
inverse is applied atomically through the same shared WM command/transaction
path (restoring workspace/order/focus/floating/fullscreen state, so layout,
visibility, configures and output pixels return to the original scene),
creating a new rollback transaction record with `confirmation_level`
(`accepted` unless exact ack evidence is already present; never
`physical_presentation_confirmed`), marking the original rolled back with
`rolled_back_by`, and recording `control_rollback` + presented-verified events.
Rejections are explicit, recorded as `control_rollback` rejected events and
never partially change state. Reversibility is documented per action in
`ACTIONS`/capabilities: move/swap/focus/workspace/float/fullscreen are
reversible; close is irreversible. Rollback correctness is verified by
byte-exact output-pixel oracles across all reversible actions, including after
worker kill/recovery, in `tests/control_plane.rs`,
`tests/native_commands_court.rs` and the control-plane/native-commands courts.

### Permissions / authorization boundary

- **Local same-UID private-socket CLI trust + explicit capture/input
  capabilities.** The runtime directory is `0700` and `ctl.sock` is private;
  the authority verifies the same-uid peer credential on every canonical
  control request (`unauthorized` otherwise). There is no network socket, no
  shell evaluation, no arbitrary command execution and **no delegated,
  per-agent or role-based permission model**: capabilities advertises this
  explicitly and lists `delegated_agent_permissions`/general
  `scoped_agent_permissions` as unsupported. Do not treat any response as
  evidence of delegated agent identity. The scoped capabilities are
  `scoped_agent_permissions=explicit_trusted_controller_exe_capabilities_capture_and_input`,
  requiring the peer executable to match an explicit per-capability controller
  grant: `--trusted-agent-capture PATH` (capture bit only) or
  `--trusted-controller PATH,caps` (`capture`=1/`input`=2, max 8 canonicalized
  paths; default deny) in an unlocked session; executable allowlisting among
  same-UID processes is not hostile same-UID isolation and is not a general
  agent permission system.
- Read operations need only the same-uid private channel; mutations (`apply`,
  `rollback`) additionally require enabled authority semantics (`--wm` for
  layout actions), an unlocked session, an exact expected session id
  (`stale_session` on mismatch, including after a fresh authority restart), an
  exact expected layout generation (`stale_layout_generation`), and no
  conflicting pending target. Locked sessions fail closed (`locked`).
- `capture` additionally requires the explicit controller capability above, a
  regular mapped toplevel target, an unlocked running session, optional exact
  session/layout preconditions when supplied, and the independent D140/§50
  bounds (dimension ≤4096, ≤8,388,608 pixels, PPM ≤25,165,888 B, worker
  working ≤~56 MiB, ≤4 pending / 64 MiB aggregate pending payload metadata);
  it rejects `unauthorized`, `locked`, `busy`, `stale_session`,
  `stale_layout_generation`, `unknown_window`, `invalid_target`, `window_gone`,
  `capture_too_large` and honest unavailable states. A `window_id` is a target
  identifier, not a permission token. Pending captures fail closed on lock and
  worker failure; no pre-lock pixels are delivered under lock. The authority
  does not compose/encode/log pixels; only the explicitly authorized controller
  receives the worker-materialized image fd.
- `input` additionally requires the explicit `input` capability above, the
  exact `expected_session_id`, an unlocked session (every engaging/locked/
  lost/recovering lock state rejects `locked` at the authority dispatch root),
  optional exact `expected_layout_generation`, and a live mapped regular
  toplevel target; it rejects `unauthorized`, `stale_session`, `locked`,
  `stale_layout_generation`, `unknown_window`, `invalid_target`, `window_gone`,
  `not_focused`, `no_target`, `invalid_action`, `state_rejected`. A `window_id`
  is a stable target identifier, not a permission token; a focused other
  window never receives redirected input, occlusion/layer/exclusive-focus
  states reject instead of bypassing, and worker recovery does not gate
  authority-owned input.
- The authority remains the sole owner of validation and application; the
  control plane cannot execute arbitrary commands, read clipboard, change lock
  policy, expose pixels in observation/status/journal/diagnose/events or
  bypass buffer-retirement/epoch safety. The only pixel-bearing path is
  explicit authorized `capture` delivering a bounded worker-materialized PPM
  fd; the only input-injection path is explicit authorized target-bound
  `input` with bounded closed actions and redacted journal metadata.

### Confirmation levels (honest evidence vocabulary)

Five closed levels are defined in `capabilities.confirmation_levels` and used
consistently by responses, events, inspect scene and surface `--explain`:

| Level | Evidence required | Availability in this checkout |
|---|---|---|
| `accepted` | Authority validated and atomically applied the closed action in its WM transaction path (or committed a scene transaction); no presentation claim. | Available. Apply/rollback responses, applied/rolled_back events, paused-worker inspect scene, status `presentation_accepted`. |
| `worker_confirmed` | Worker scene-ack watermark `scene_acked_generation >= transaction scene_generation` while the committed `layout_generation` and session id are unchanged, the transaction is still committed and unlocked, and layout intent still equals the transaction after-state; otherwise `control_transaction_presentation_superseded` (`outcome=presentation_superseded`) expires it. | Available on the software headless worker (`control_transaction_presented` with `outcome=presented`, inspect scene/surface explain). |
| `parent_acknowledged` | The replaceable parent-Wayland nested presenter actually received a parent `wl_surface.frame` callback or `wl_buffer.release` for the submitted frame and reported it with the worker completion; parent-side progress only, never inferred from commit/flush and never display/physical proof. | Available only in builds with `nested-presenter` (`available:true`, evidence `worker_reported_parent_compositor_acknowledgement_for_submission`); nested court receipt verifies status `presentation_parent_acknowledged=1` and level `parent_acknowledged`; absent when no parent evidence arrives (stays `worker_confirmed`). |
| `parent_presentation_confirmed` | Actual parent presentation feedback (for example wp_presentation/presentation-time) where the parent supports it. | **NOT AVAILABLE** (`available:false`, evidence `not_available_parent_presentation_feedback_protocol_not_bound`, `PARENT_PRESENTATION_EVIDENCE_AVAILABLE=false`); this checkout binds no parent feedback protocol, so never emitted. |
| `physical_presentation_confirmed` | Real hardware-backed physical presentation/kernel scanout or fence completion evidence from a worker. | **NOT AVAILABLE** on software headless, nested and synthetic guest paths (`available:false`, `evidence=not_available_software_nested_guest_paths`, `PHYSICAL_PRESENTATION_EVIDENCE_AVAILABLE=false`); never emitted or claimed. A future hardware-backed worker would need to feed real kernel fence/scanout completion evidence into the authority before this level can be emitted; the QEMU TCG guest nested/drm courts are not physical presentation sources. |

A response/event must never claim a stronger level than the evidence held. An
accepted transaction remains `accepted` while the worker is paused/killed; only
worker scene-ack evidence at or beyond the transaction scene generation, with
the exact committed layout generation and session unchanged, the transaction
still committed/unlocked and layout intent unchanged (content/presentation
commits and renderer restart do not invalidate it), promotes it to
`worker_confirmed`. The event records the actual
`acked_scene_generation`. Any intervening layout/focus/workspace/window/layer/
output/lock/security transition or session mismatch instead records a bounded
`control_transaction_presentation_superseded` event with
`outcome=presentation_superseded`, `committed_layout_generation` and
`current_layout_generation` and clears the pending record; it is never
`accepted` or `worker_confirmed` and never confirms later.

### Transaction lifecycle and bounds

`validate` (no journal mutation beyond the read) → `apply` rejected/accepted
(session + layout generation/precondition checks + atomic WM transaction) →
`applied` event/ledger record (`accepted`) → `worker_confirmed`
milestone/event only after worker scene ack at or beyond the transaction scene
generation with the committed layout generation/session/layout intent still
current (or explicit bounded `presentation_superseded` outcome when any
layout/security transition or session mismatch intervenes; pending state is
cleared) → optional `rollback` (session + layout generation/precondition checks
+ atomic inverse) → `rolled_back` event + rollback ledger record (`accepted`)
→ `worker_confirmed` for the rollback transaction.
`physical_presentation_confirmed` is never emitted on software headless, nested or synthetic guest paths. Responses carry the common stamps
`authority_session_id`, `authority_state_generation`, `layout_generation`,
`presentation_seq`; events include per-record `session_id`, `layout_generation`,
`presentation_seq` and optional `acked_scene_generation`.
Response/record bounds: request 400 B, response 32 KiB, capabilities 32 KiB,
inspect 32 KiB, events 32 KiB/64 records, mutation 16 KiB, capture metadata
4 KiB (+ image descriptor out-of-band; max 4096 per axis / 8,388,608 px, PPM
file ≤25,165,888 B (~24 MiB), worker working ≤~56 MiB, max 4 pending captures
/ 64 MiB aggregate pending payload metadata, 2 s pending timeout), input metadata
4 KiB, history 16 transactions, scene layers 32 reported, windows 16 reported.

### Performance and fairness (D73, §36)

The control plane remains off the frame/input hot path and nonblocking. D73
adds a repeated statistical court (`./lab/run perf-court`, also run by
`./lab/run budget`; `tests/perf_court.rs`, artifacts
`lab/artifacts/perf-court-*`) that compares baseline vs sustained control
reader/large-response/connection-churn patterns over five interleaved paired
trials each on the same release software-headless arena session. Tighter
regression targets (frame p50/p99 delta, absolute frame/input/control p99,
zero legitimate errors, minimum throughput) are in `lab/budgets.env`
(`PERF_COURT_*`); the original `5×baseline + 50 ms` / `250 ms` bench bounds
remain outer safety ceilings. Measured interference was negligible (worst
pattern `many_connections`: six concurrent large-response readers, frame p99
~0.62 ms, input p99 ~0.61 ms, control p99 ~0.65 ms, zero errors across fresh
runs), so the D35 per-iteration budgets and event-loop ordering were left
unchanged rather than applying a speculative fairness change; worker/client
identity, slot drain and FD invariants held. This is bounded lab release
regression evidence for the software-headless path only — not a real-time,
hardware or production SLO guarantee, and not a security boundary against a
compromised same-UID process.

## Invariants enforced today (and required to remain)

- Zero LLM/model inference in the frame path; zero LLM crates/runtime
  dependencies in `Cargo.toml`/`Cargo.lock`/the core/authority/worker.
- Zero unconditional per-frame AI/control-plane logging; diagnostic/control
  records are produced only on explicit bounded read/control commands, off the
  input/presentation hot path (existing nonblocking budgeted control path).
- No extra idle wakeups (existing timer/deadline behavior unchanged).
- Deterministic worker recovery and fail-closed locking complete immediately
  and independently of any model or control-plane proposal/transaction.
- `diagnose` and the journal remain bounded/redacted: no client title/app_id
  in the journal/diagnose record, no input keycodes/patterns, no pixels/
  screenshots, no clipboard, no credentials, no environment, no untrusted
  paths, no raw PIDs; `authority_session_id` is an opaque correlation label,
  never an auth token or capability. Mutations are session-bound as a
  precondition check, not delegated authorization.
- Inspect exposes bounded untrusted desktop metadata (app_id/title) only to
  the same-uid control channel, JSON-escaped and documented as untrusted; it is
  never journaled.
- The authority retains sole ownership of validation/application and cannot be
  asked through the control/diagnostic interface to execute arbitrary
  commands, read clipboard, disable locks or bypass retirement. Unsupported
  actions fail explicitly (`unsupported_action`). Capture is the bounded
  explicit-capability pixel path returning a worker-materialized image fd to an
  authorized controller; pixels/hashes never enter status, diagnose, journal,
  events or authority logs, and no continuous screenshot service exists.
  Target-bound `input` is the bounded explicit-capability input path: closed
  atomic pointer/key/text actions only, no arbitrary commands, no raw keycodes/
  keymap bytes/coordinates/buttons/text in journal/status/diagnose/events, no blind replay,
  no focus changes to other windows and no reliance on the presentation
  worker.

## Non-claims / remaining open gates

The frozen six-operation protocol (plus the explicit `capture` and
`input` agent-primitive exceptions, eight total) implements the eight closed actions above through the
shared native command reducer: reversible move/swap/focus/workspace/float/
fullscreen plus irreversible `window.close`. This is still a **minimal** WM
semantics surface: deterministic dwindle tiling, ten workspaces, minimal closed
gaps/focus borders, deterministic floating/fullscreen geometry and directional
focus only — no full layout/decoration/monitor/visual effects/popups/CSD
config rules, no full Hyprland config/Lua semantics/IPC, and no Omarchy shell
integration. There is **no** general configuration transaction system,
presenter/policy mutation action, delegated/general scoped agent permission
model or agent identity, agent proposal engine, LLM/inference/model runtime or
provider integration, no network transport, no durable/system-journal
pipeline, no real Omarchy shell/Hyprland execution/Xwayland, no PAM/seat/
logind/VT, and no physical GPU/DRM/KMS scanout. Capture is on-demand and
bounded only: no continuous screenshot service, no clipboard history/sync, no
GPU-backed capture (honest `capture_unavailable`), and no authority image
encoder. The software headless worker has no kernel scanout/fence evidence, so
`physical_presentation_confirmed` is explicitly unavailable and never emitted.
Authorization is local same-UID private-socket CLI trust only plus the narrow
explicit capture/input controller capabilities; permissions and confirmation
levels are lab contracts, not hardware security or real-time guarantees.
Target-bound input covers only five closed atomic actions (pointer move,
click, axis, key tap, bounded layout-independent text), not general synthetic
input streams, IME/composition, drag or
application-level delivery confirmation. The external `lab/journal_export.sh` remains an offline lab
fixture. Additional actions require a versioned canonical schema change with
focused tests/courts; general config transactions and optional external
proposal/model diagnostics remain open gates. Propose (including
missing/stalled/malformed model response courts) is not implemented and is not
part of this slice.
