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
| **Observe** | Read bounded authority-owned state and counters without side effects | **IMPLEMENTED (read-only):** private `ctl.sock` commands `status`, `diagnose`, `journal`, `omarchy-state` plus the canonical control protocol `control {"op":"capabilities"\|"inspect"\|"events"}` and the `pikes capabilities`/`inspect`/`events` CLI. Every inspect snapshot is atomically stamped with one `authority_session_id` + `authority_state_generation`. |
| **Diagnose** | Produce bounded structured fault/recovery records from existing counters/journal; external export fixture off the presentation path | **IMPLEMENTED (read-only):** `ctl diagnose` / `pikes diagnose --runtime-dir DIR` returns the fixed canonical 76-field closed schema (`src/core/diagnose.rs`, D59/D62); `pikes diagnose --schema` emits the machine-readable schema; `lab/journal_export.sh` is a schema-consuming offline lab fixture. |
| **Validate** | Authority checks a closed typed action, preconditions and optional expected session/generation against current state without mutating | **IMPLEMENTED (dry-run):** `control {"op":"validate",...}` / `pikes validate` returns predicted workspace/order/focus/visibility/configure/layout delta + predicted generation, or explicit validation errors (`stale_session`/`stale_generation` when supplied and mismatched). Pure WM simulation; no side effects. |
| **Apply + Verify** | Session-and-generation-checked atomic apply through the existing WM transaction path, bounded outcome record, separate accepted / presented-worker-confirmed / kernel-scanout-confirmed milestones | **IMPLEMENTED (one reversible vertical-slice action):** `control {"op":"apply",...}` / `pikes apply` supports `layout.move_focused_window` only, requiring `--wm`, unlocked session, exact `expected_session_id` matching the current authority session and exact `expected_generation`, no pending WM target/backpressure. Responses/events distinguish `accepted` from `presented_worker_confirmed` (exact worker scene-ack evidence); `scanout_kernel_confirmed` is never emitted/claimed on the software headless path. |
| **Rollback** | Session-and-generation-checked atomic inverse of a bounded reversible transaction | **IMPLEMENTED (slice history):** `control {"op":"rollback",...}` / `pikes rollback TXN` requires the current `expected_session_id` and `expected_generation`, and reverts a committed `layout.move_focused_window` transaction when the moved window is alive, the WM layout is unchanged (not superseded), and the session is unlocked; rollback history is bounded (16 records), is NOT portable across authority sessions, and rollback itself is recorded as a transaction/event. |
| **Propose** | Optional external diagnostic process/model reads bounded redacted evidence and returns a typed proposal | **NOT IMPLEMENTED — open gate.** No diagnostic/model process, proposal schema, LLM/model runtime or provider integration exists. |

All stages are **model-optional**: deterministic recovery, lock/unlock,
presentation and courts never wait for a model or control-plane transaction.
Interfaces are local Unix-socket only (`ctl.sock` in the private 0700 runtime
dir, same-uid peer check); there is no network transport and no daemon.
Authorization is **local same-UID private-socket CLI trust only**: no
delegated, scoped, per-agent or role-based permission model is implemented or
advertised (`capabilities.authorization` states this explicitly and marks
delegated/scoped agent permissions unsupported). The six operations are frozen
(`capabilities`, `inspect`, `events`, `validate`, `apply`, `rollback`).

## Canonical protocol (single source: `src/core/control.rs`)

One versioned, typed protocol is shared by the authority, the CLI and external
local adapters:

- **Protocol:** `pikes-control`, `protocol_version = 1`, one bounded JSON
  request/response object per newline-delimited `ctl.sock` command
  (`control <json>`). Requests are limited to 400 bytes JSON (within the
  existing 512-byte control line bound); responses are capped at 32 KiB
  globally (`MAX_CONTROL_RESPONSE_BYTES`) with per-operation bounds
  (capabilities ≤24 KiB, inspect ≤32 KiB, events ≤32 KiB, validate/apply/
  rollback ≤16 KiB).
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
  `stale_generation`, `unauthorized`, ...) without state change or panic.
- **Response envelope:** `{"ok":true|false,"protocol":"pikes-control",
  "protocol_version":1,"op":"...",...}`; success responses include
  `authority_session_id` and `authority_state_generation` (capabilities is
  static/self-describing). Errors include a closed `error` code plus
  `expected_generation`/`current_generation` where relevant and the current
  `authority_session_id`/`authority_state_generation`.
- **Operations (6):** `capabilities`, `inspect`, `events` (read-only);
  `validate` (dry-run read); `apply`, `rollback` (authorize/mutate). The CLI
  `--json` output is the exact canonical response; local `pikes capabilities`
  renders the same canonical document from the shared module.
- **No hooks required in production:** the control plane is production code
  (not feature-gated by `lab-hooks`); `lab-hooks` remains non-default and
  absent from production builds.

### CLI syntax

```sh
pikes capabilities [--runtime-dir DIR] [--json]
pikes inspect <workspace|scene|renderer|resources|policies|recovery|metrics|surface KEY> \
    --runtime-dir DIR [--explain] [--json]
pikes events --runtime-dir DIR [--since N] [--json]
pikes validate (layout.move_focused_window --to-workspace N | '{"action":"layout.move_focused_window","target_workspace":N}' | --action-json JSON) \
    [--expected-session ID] [--expected-generation G] --runtime-dir DIR [--json]
pikes apply (same action forms) --expected-session ID --expected-generation G --runtime-dir DIR [--json]
pikes rollback TXN --expected-session ID --expected-generation G --runtime-dir DIR [--json]
```

Without `--json`, the CLI prints a concise human summary derived from the
canonical response; `--json` emits the canonical authority JSON unchanged
(`capabilities` without `--runtime-dir` uses the shared canonical definitions
locally and produces the identical document). Exit status is 0 for `ok:true`
and 1 for `ok:false`/transport failure; `validate` reports `valid:false` with
`ok:true` so scripts inspect `valid`/`validation_errors`.

### `capabilities`

Self-describing interface generated from the canonical tables and
presentation-only documentation: protocol version; the frozen six operations
with permission (`read` vs `authorize_mutate`), read-only flag,
expected-generation and expected-session requirements, transport and response
bound; supported actions with reversibility, target-workspace range,
preconditions and reverse action; explicit `unsupported_actions` (`config.set`,
`presenter.set_preference`, `lock.takeover`, `input.inject`,
`layout.swap_focused`, `arbitrary_command`); permissions, an explicit
`authorization` object (local same-UID private-socket CLI trust only; no
delegated/scoped/per-agent/role-based permissions), constraints, limits
(request/response/inspect/events/mutation/event-record/history/scene/window
caps), generation/session semantics, `confirmation_levels`
(`accepted`/`presented_worker_confirmed` available;
`scanout_kernel_confirmed` unavailable on the software headless worker with
`evidence=not_available_software_headless_worker`), every response schema
descriptor and explicit `unsupported` capabilities (including
`delegated_agent_permissions`, `scoped_agent_permissions`,
`scanout_kernel_confirmed_software_headless`, LLM inference, network
transport, arbitrary command execution, general config transactions, agent
proposal engine, control-protocol lock takeover/input injection,
pixel/clipboard access, shell evaluation).

### `inspect <target>`

All targets are read atomically in one authority dispatch and stamped with the
same `authority_session_id` and `authority_state_generation`:

- `workspace`/`workspaces`: 3 workspaces, active workspace, focus, usable
  area, ordered tiled windows with opaque key (`connection:surface`), index,
  tile rect, source/configured geometry, configured-active/focused/visible
  flags, scene presence/generation, bounded app_id/title metadata. Metadata is
  explicitly `untrusted_desktop_metadata`: bounded, control-stripped,
  JSON-escaped and never journaled.
- `scene`: visible layers bottom→top with stack index, surface, kind
  (`background|bottom|toplevel|top|overlay`), tile/source rects, content
  generation, opaque snapshot id, visibility; scene/acked generations,
  `confirmation_level` (`presented_worker_confirmed` only when the running
  worker acked the current scene generation, else `unavailable`),
  `kernel_scanout_confirmed` (false on the software headless path), presented
  sequence, visible/retained/hidden counts, locked flag and truncation flag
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
  source policy/enabled/trusted count, theme source. No secrets, env or paths.
- `recovery`: worker/output epochs, last fault class, recovery in progress,
  last recovery journal event/seq/gen/epoch, last detect/recover durations,
  restore watermark, presenter transitions/failures/fallback, journal summary.
- `metrics`: bounded counters/durations (uptime, commits/rejects/stale/
  duplicate, connections, worker stats, WM command/transaction counters,
  hidden commits, IPC counters, snapshot counters, control accepted/reaped/
  pending/applied/rejected/rolled_back/rollback_rejected/presented/history).
- `surface KEY [--explain]`: tracked flag, WM geometry/order/focus/visibility,
  scene presence/generation/stack index, configure state, bounded metadata.
  With `--explain`, typed `decision_codes` plus evidence fields with explicit
  `*_verified` flags (`hidden_workspace`, `locked_override`, `not_mapped`,
  `tile_rect`, `stacking_order`, `focus_reason`, `configure_state`,
  `buffer_transport`, `present_verified`, `hidden_reason`) using the same
  confirmation vocabulary (`presented_worker_confirmed`,
  `kernel_scanout_verified=false`, `confirmation_level`) and an explicit
  `unavailable` list (`client_pixel_content`, `layer_opacity_occlusion`,
  `worker_internal_frame_state`, `scanout_kernel_confirmed`). Reasons are
  never fabricated: unavailable evidence is reported as unavailable,
  `present_verified`/`presented_worker_confirmed` are true only when the
  current scene generation has been acknowledged by the running worker, and
  kernel scanout confirmation is never claimed on the software headless path.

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
`resync_required`, `has_more`, `returned` and `events`. Each event carries
`seq`, `epoch`, `generation`, `session_id`, closed `kind`, scalar fields
`a..d`, typed closed detail where applicable (`action`, `outcome`, `event`,
`txn`, `target_txn`, `new_txn`, `scene_generation`, `from`, `to`, `reason`) and
`confirmation_level` where a milestone proves one (`accepted` for
applied/rolled_back; `presented_worker_confirmed` only for exact worker
scene-ack evidence).

Event kinds include existing client/worker/recovery/lock/input/presenter-
fallback/WM-transaction records plus new bounded control-plane kinds:
`control_transaction` (applied/rejected with closed action code, transaction
id, generation and `confirmation_level=accepted` for applied), `control_rollback`
(rolled_back/rejected with target/new transaction ids and
`confirmation_level=accepted` for rolled_back) and
`control_transaction_presented` (emitted only when the authority observes
exact worker scene-ack evidence `scene_acked_generation == scene_generation`
for that transaction, with `confirmation_level=presented_worker_confirmed`).
No event ever emits `scanout_kernel_confirmed` on the software headless path;
a transaction's `applied` milestone never implies presentation. The three
levels are defined in `capabilities.confirmation_levels`: `accepted`
(authority atomic apply), `presented_worker_confirmed` (exact worker scene
ack), and `scanout_kernel_confirmed` (future real kernel DRM scanout/fence
completion evidence only; not available in this checkout).
`resync_required` is true when `since` predates still-retained history (records
were dropped); `missed` reports gap + records omitted by the read bound;
`has_more` reports retained records beyond the returned bound.

### `validate` and `apply` (closed action slice)

The initial vertical slice implements exactly one reversible action:

```json
{"action":"layout.move_focused_window","target_workspace":2}
```

Schema: `action` label (closed enum) + required `target_workspace` integer
`1..=3`. Unknown actions (including the explicit `unsupported_actions` list)
return `unsupported_action` with `supported_actions`; malformed/out-of-range
fields return `invalid_action`/`invalid_target`.

`validate` performs pure WM simulation on a clone of authoritative WM state:
it checks `--wm` enabled, unlocked session, no pending WM target, optional
`expected_session_id` match (`stale_session` as a validation error when
supplied and mismatched), optional `expected_generation` match
(`stale_generation`), focused window exists, target differs from the current
workspace, and current WM admission availability. It returns `valid`,
`would_apply`, `current_generation`, optional `expected_generation`, optional
echoed `expected_session_id`,
predicted `predicted_generation` (including the exact state-generation bumps
from accepted WM target plus input-routing change predicted without mutation),
`predicted_scene_generation`, echoed `action`, `validation_errors` (closed
codes) and, when valid, `delta` (moved window, source/target workspace, source/
target indices, focus before/after, visible windows after, per-workspace order/
focus before/after and resulting layout/configure rectangles). Rejected
validation has no delta and no predicted generation.

`apply` requires an explicit `expected_session_id` (matching the current
`authority_session_id`; required in the request and CLI) and
explicit `expected_generation`. Preconditions are checked in order: `--wm`
enabled (`wm_disabled`), unlocked (`locked`), no pending WM target (`busy`),
exact session (`stale_session`, no state change/generation advance), exact
generation (`stale_generation`, no change), valid action simulation
(`no_focused_window`, `same_workspace`, `invalid_target`), and admission
availability (`deferred` under in-flight backpressure — rejected without
partial state; no accepted-pending limbo transaction). On success the
candidate WM state is applied through the existing D42 atomic WM scene
transaction path (single scene target/generation and configure/input advance),
producing `txn`, `status:"committed"`, `action`, `committed_generation`,
`scene_generation`, `confirmation_level` (`accepted`, or
`presented_worker_confirmed` only if exact worker ack evidence is already
present), `scanout_kernel_confirmed:false`, `presented_verified`,
`reversible:true` and bounded history counts. The action is deterministic: the focused window of the current
workspace is removed from its source order, source focus falls back
deterministically to the window now at the same index (or the last remaining
window, or none), the window is appended to the target workspace's order and
becomes that workspace's remembered focus; `current_workspace` is unchanged.
A rejected `apply` records a bounded `control_transaction` rejected event and
never mutates WM/scene/input/configure state or advances generation.

### `rollback` semantics and reversibility limits

Rollback is addressed by transaction id (`txn`, numeric) and requires explicit
`expected_session_id` and `expected_generation`. The authority stores bounded
before/after pure WM snapshots plus opaque moved-window key/workspace/index
metadata for at most `MAX_TRANSACTION_HISTORY = 16` transactions (oldest
pruned, `history_dropped` reported). Transaction history is memory-only and
bound to one authority session: after a fresh authority restart the session id
changes and rollback/apply preconditions carrying the old session id fail
`stale_session`, while old transaction ids are not found. Preconditions, in
order: `--wm` enabled, unlocked, no pending WM target, exact expected session
(`stale_session`), exact expected generation (`stale_generation`), transaction
exists (`transaction_not_found`), not already rolled back
(`already_rolled_back`),
reversible (`irreversible_transaction` — rollback transactions themselves are
irreversible/no redo), moved window still tracked/alive (`window_gone`), and
current WM layout structurally equal to the transaction's after-state
(`transaction_superseded`, ignoring live consumed-key tracking). When valid,
the inverse is applied atomically through the same WM transaction path
(restoring source/target workspace order and remembered focus, so layout,
visibility, configures and output pixels return to the original scene),
creating a new rollback transaction record with `confirmation_level`
(`accepted` unless exact ack evidence is already present; never
`scanout_kernel_confirmed`), marking the original rolled back with
`rolled_back_by`, and recording `control_rollback` + presented-verified events.
Rejections are explicit, recorded as `control_rollback` rejected events and
never partially change state. Rollback correctness is verified by
byte-exact output-pixel oracles, including after worker kill/recovery, in
`tests/control_plane.rs` and `./lab/run control-plane-court`.

### Permissions / authorization boundary

- **Local same-UID private-socket CLI trust only.** The runtime directory is
  `0700` and `ctl.sock` is private; the authority verifies the same-uid peer
  credential on every canonical control request (`unauthorized` otherwise).
  There is no network socket, no shell evaluation, no arbitrary command
  execution and **no delegated, scoped, per-agent or role-based permission
  model**: capabilities advertises this explicitly and lists
  `delegated_agent_permissions`/`scoped_agent_permissions` as unsupported.
  Do not treat any response as evidence of scoped agent authorization.
- Read operations need only the same-uid private channel; mutations (`apply`,
  `rollback`) additionally require enabled authority semantics (`--wm` for
  layout actions), an unlocked session, an exact expected session id
  (`stale_session` on mismatch, including after a fresh authority restart), an
  exact expected generation (`stale_generation`), and no conflicting pending
  target. Locked sessions fail closed (`locked`).
- The authority remains the sole owner of validation and application; the
  control plane cannot inject input, read pixels/clipboard, change lock policy
  or bypass buffer-retirement/epoch safety.

### Confirmation levels (honest evidence vocabulary)

Three closed levels are defined in `capabilities.confirmation_levels` and used
consistently by responses, events, inspect scene and surface `--explain`:

| Level | Evidence required | Availability in this checkout |
|---|---|---|
| `accepted` | Authority validated and atomically applied the closed action in its WM transaction path; no presentation claim. | Available. Apply/rollback responses, applied/rolled_back events. |
| `presented_worker_confirmed` | Exact worker scene-ack evidence (`scene_acked_generation == scene_generation`) for that transaction/current scene. | Available on the software headless worker (`control_transaction_presented`, inspect scene/surface explain). |
| `scanout_kernel_confirmed` | Real kernel DRM/KMS scanout or fence completion evidence from a worker. | **NOT AVAILABLE** on the software headless path (`available:false`, `evidence=not_available_software_headless_worker`, `KERNEL_SCANOUT_EVIDENCE_AVAILABLE=false`); never emitted or claimed. A future DRM/guest worker would need to feed real kernel fence/scanout completion evidence into the authority before this level can be emitted; the synthetic QEMU TCG guest DRM court is not wired to the control plane and is not a control-plane confirmation source. |

A response/event must never claim a stronger level than the evidence held. An
accepted transaction remains `accepted` while the worker is paused/killed; only
exact worker scene-ack evidence promotes it to `presented_worker_confirmed`.

### Transaction lifecycle and bounds

`validate` (no journal mutation beyond the read) → `apply` rejected/accepted
(session/generation/precondition checks + atomic WM transaction) → `applied`
event/ledger record (`accepted`) → `presented_worker_confirmed`
milestone/event only after exact worker scene ack → optional `rollback`
(session/generation/precondition checks + atomic inverse) → `rolled_back`
event + rollback ledger record (`accepted`) → `presented_worker_confirmed`
for the rollback transaction. `scanout_kernel_confirmed` is never emitted on
this software headless path. Responses include `authority_session_id` and
`authority_state_generation`; events include per-record `session_id`.
Response/record bounds: request 400 B, response 32 KiB, capabilities 24 KiB,
inspect 32 KiB, events 32 KiB/64 records, mutation 16 KiB, history 16
transactions, scene layers 32 reported, windows 16 reported.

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
  commands, inject input, read pixels/clipboard, disable locks or bypass
  retirement. Unsupported actions fail explicitly (`unsupported_action`).

## Non-claims / remaining open gates

Only **one reversible layout action** (`layout.move_focused_window`) is
implemented through the frozen six-operation protocol. There is **no** general
configuration transaction system, presenter/policy mutation action, delegated/
scoped agent permission model, agent proposal engine, LLM/inference/model
runtime or provider integration, no network transport, no durable/system-
journal pipeline, no real Omarchy shell/Hyprland execution/Xwayland, no
PAM/seat/logind/VT, and no physical GPU/DRM/KMS scanout. The software headless
worker has no kernel scanout/fence evidence, so `scanout_kernel_confirmed` is
explicitly unavailable and never emitted. Authorization is local same-UID
private-socket CLI trust only; permissions and confirmation levels are lab
contracts, not hardware security or real-time guarantees. The external `lab/journal_export.sh` remains an offline lab
fixture. Additional actions require a versioned canonical schema change with
focused tests/courts; general config transactions and optional external
proposal/model diagnostics remain open gates. Propose (including
missing/stalled/malformed model response courts) is not implemented and is not
part of this slice.
