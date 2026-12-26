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
| **Diagnose** | Produce bounded structured fault/recovery records from existing counters/journal; external export fixture off the presentation path | **IMPLEMENTED (read-only):** `ctl diagnose` / `pikes diagnose --runtime-dir DIR` returns the fixed canonical 76-field closed schema (`src/core/diagnose.rs`, D59/D62); `pikes diagnose --schema` emits the machine-readable schema; `lab/journal_export.sh` is a schema-consuming offline lab fixture. |
| **Validate** | Authority checks a closed typed action, preconditions and optional expected session/layout generation against current state without mutating | **IMPLEMENTED (dry-run):** `control {"op":"validate",...}` / `pikes validate` returns predicted workspace/order/focus/visibility/configure/layout delta + predicted layout/authority/scene generations (`presentation_independent=true`), or explicit validation errors (`stale_session`/`stale_layout_generation`/`unknown_window` when applicable). Pure WM simulation; no side effects. |
| **Apply + Verify** | Session-and-layout-generation-checked atomic apply of an explicit window target through the existing WM transaction path, bounded outcome record, separate accepted / presented-worker-confirmed / kernel-scanout-confirmed milestones | **IMPLEMENTED (one reversible vertical-slice action):** `control {"op":"apply",...}` / `pikes apply` supports `layout.move_window` only with explicit stable `window_id` + `target_workspace`, requiring `--wm`, unlocked session, exact `expected_session_id` matching the current authority session and exact `expected_layout_generation`, no pending WM target/backpressure. Responses/events distinguish `accepted` from `presented_worker_confirmed` (exact worker scene-ack watermark >= transaction scene generation with unchanged layout intent); `scanout_kernel_confirmed` is never emitted/claimed on the software headless path. |
| **Rollback** | Session-and-layout-generation-checked atomic inverse of a bounded reversible transaction | **IMPLEMENTED (slice history):** `control {"op":"rollback",...}` / `pikes rollback TXN` requires the current `expected_session_id` and `expected_layout_generation`, and reverts a committed `layout.move_window` transaction when the same live non-reused window id is mapped, the current layout intent (WM/layer) matches the after-state (not content/presentation), and the session is unlocked; rollback history is bounded (16 records), is NOT portable across authority sessions, and rollback itself is recorded as a transaction/event. |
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

- **Protocol:** `pikes-control`, `protocol_version = 2`, one bounded JSON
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
  `stale_layout_generation`, `unknown_window`, `window_gone`, `unauthorized`, ...) without state change or panic.
- **Response envelope:** `{"ok":true|false,"protocol":"pikes-control",
  "protocol_version":2,"op":"...",...}`; success responses include
  `authority_session_id`, `authority_state_generation`, `layout_generation` and
  `presentation_seq` (capabilities is static/self-describing). Errors include a
  closed `error` code plus `expected_layout_generation`/`current_layout_generation`
  where relevant and the same current stamps.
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
pikes validate (move WINDOW_ID --workspace N | layout.move_window WINDOW_ID --workspace N | ACTION_JSON | --action-json JSON) \
    [--session ID] [--if-layout-gen G] --runtime-dir DIR [--json]
pikes apply (same action forms) --session ID --if-layout-gen G --runtime-dir DIR [--json]
pikes rollback TXN --session ID --if-layout-gen G --runtime-dir DIR [--json]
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
expected-layout-generation and expected-session requirements, transport and response
bound; supported actions with reversibility, `requires_window_id`,
target-workspace range, preconditions and reverse action; explicit `unsupported_actions` (`config.set`,
`presenter.set_preference`, `lock.takeover`, `input.inject`,
`layout.swap_focused`, `arbitrary_command`); permissions, an explicit
`authorization` object (local same-UID private-socket CLI trust only; no
delegated/scoped/per-agent/role-based permissions), constraints, limits
(request/response/inspect/events/mutation/event-record/history/scene/window
cap), three-counter generation/session semantics (authority state, layout intent,
presentation sequence; window identity scheme; `presentation_binding` and
closed `presentation_outcomes=presented_or_presentation_superseded`),
`confirmation_levels` (`accepted`/`presented_worker_confirmed` available;
`presented_worker_confirmed` requires worker scene-ack at or beyond the
committed scene generation with unchanged committed layout generation/session/
layout intent; `scanout_kernel_confirmed` unavailable on the software headless
worker with `evidence=not_available_software_headless_worker`), every response schema
descriptor and explicit `unsupported` capabilities (including
`delegated_agent_permissions`, `scoped_agent_permissions`,
`scanout_kernel_confirmed_software_headless`, LLM inference, network
transport, arbitrary command execution, general config transactions, agent
proposal engine, control-protocol lock takeover/input injection,
pixel/clipboard access, shell evaluation).

### `inspect <target>`

All targets are read atomically in one authority dispatch and stamped with the
same `authority_session_id`, `authority_state_generation`,
`layout_generation` and `presentation_seq`:

- `workspace`/`workspaces`: 3 workspaces, active workspace, focus, usable
  area, ordered tiled windows with opaque key (`connection:surface`), stable
  authority-assigned `window_id`, index, tile rect, source/configured geometry,
  configured-active/focused/visible
  flags, scene presence/generation, bounded app_id/title metadata. Metadata is
  explicitly `untrusted_desktop_metadata`: bounded, control-stripped,
  JSON-escaped and never journaled.
- `scene`: visible layers bottom→top with stack index, surface, optional
  `window_id` for window layers, kind
  (`background|bottom|toplevel|top|overlay`), tile/source rects, content
  generation, opaque snapshot id, visibility; scene/acked generations,
  `confirmation_level` (`presented_worker_confirmed` only when the running
  worker acked the current scene generation, else `unavailable`),
  `kernel_scanout_confirmed` (false on the software headless path), visible/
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
  source policy/enabled/trusted count, theme source. No secrets, env or paths.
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
`resync_required`, `has_more`, `returned` and `events` (plus the common
`layout_generation`/`presentation_seq` stamps). Each event carries `seq`,
`epoch`, `generation`, `layout_generation`, `presentation_seq`, `session_id`,
closed `kind`, scalar fields `a..d`, typed closed detail where applicable
(`action`, `outcome`, `event`, `txn`, `target_txn`, `new_txn`,
`scene_generation`, optional `acked_scene_generation`, `from`, `to`, `reason`)
and `confirmation_level` where a milestone proves one (`accepted` for
applied/rolled_back; `presented_worker_confirmed` only for exact worker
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
`confirmation_level=presented_worker_confirmed`) and
`control_transaction_presentation_superseded` (bounded closed outcome
`presentation_superseded`, distinct from `accepted` and
`presented_worker_confirmed`, with no `confirmation_level`; emitted with the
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
No event ever emits `scanout_kernel_confirmed` on the software headless path;
a transaction's `applied` milestone never implies presentation. The three
levels are defined in `capabilities.confirmation_levels`: `accepted`
(authority atomic apply), `presented_worker_confirmed` (exact worker scene
ack), and `scanout_kernel_confirmed` (future real kernel DRM scanout/fence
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

### `validate` and `apply` (closed action slice)

The initial vertical slice implements exactly one reversible action with an
explicit, stable window target (no implicit focus-dependent target):

```json
{"action":"layout.move_window","window_id":5,"target_workspace":2}
```

Schema: `action` label (closed enum) + required `window_id` (monotonic opaque
`u64` decimal, never 0/reused) + required `target_workspace` integer `1..=3`.
Window ids are assigned by the authority on first map, stable for the window's
lifetime including unmap/remap while protocol objects live, and NEVER reused
within an authority session even after destroy/disconnect (monotonic counter
plus retired id removal; protects against Wayland object-id reuse). Unknown,
retired, destroyed or other-session targets fail `unknown_window` (rollback
targets fail `window_gone`). CLI example:
`pikes validate move 5 --workspace 2 --if-layout-gen 4812 --session <ID>`.
Unknown actions (including the explicit `unsupported_actions` list) return
`unsupported_action` with `supported_actions`; malformed/out-of-range fields
return `invalid_action`/`invalid_target`.

`validate` performs pure WM simulation on a clone of authoritative WM state:
it checks `--wm` enabled, unlocked session, no pending WM target, optional
`expected_session_id` match (`stale_session` as a validation error when
supplied and mismatched), optional `expected_layout_generation` match
(`stale_layout_generation`), explicit target window exists and is mapped
(`unknown_window`), target workspace differs from the window's source
workspace (`same_workspace`), and current WM admission availability. It
returns `valid`, `would_apply`, `presentation_independent:true`,
`current_layout_generation`, optional `expected_layout_generation`, optional
echoed `expected_session_id`, `predicted_layout_generation`=current+1,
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
`invalid_target`), and admission availability (`deferred` under in-flight
backpressure — rejected without partial state; no accepted-pending limbo
transaction). On success the candidate WM state is applied through the
existing D42 atomic WM scene transaction path (single scene target/generation
and configure/input advance), producing `txn`, `status:"committed"`, `action`,
`committed_authority_state_generation`, `committed_layout_generation`,
`scene_generation`, `confirmation_level` (`accepted`, or
`presented_worker_confirmed` only if exact worker ack evidence is already
present), `scanout_kernel_confirmed:false`, `presented_verified`,
`reversible:true` and bounded history counts. Deterministic order/focus rules:
the explicit target window is removed from its source workspace order; if it
was the source workspace's focused window, source focus falls back to the
window now at the same index (last remaining, or none), otherwise source focus
is preserved; it is appended to the target workspace's order and remembered as
that workspace's focus when the target had no focus or the moved window was the
current focused window, otherwise the target's remembered focus is preserved;
`current_workspace` is unchanged. A rejected `apply` records a bounded
`control_transaction` rejected event and never mutates WM/scene/input/configure
state or advances generation. A hidden-only move that produces no visible
scene generation change is `accepted` but has no `presented_worker_confirmed`
milestone (no new frame to confirm).

### `rollback` semantics and reversibility limits

Rollback is addressed by transaction id (`txn`, numeric) and requires explicit
`expected_session_id` and `expected_layout_generation`. The authority stores
bounded before/after pure WM snapshots, after layer-layout state plus explicit
stable `window_id`, moved-window key and workspace metadata for at most
`MAX_TRANSACTION_HISTORY = 16` transactions (oldest
pruned, `history_dropped` reported). Transaction history is memory-only and
bound to one authority session: after a fresh authority restart the session id
changes and rollback/apply preconditions carrying the old session id fail
`stale_session`, while old transaction ids are not found. Preconditions, in
order: `--wm` enabled, unlocked, no pending WM target, exact expected session
(`stale_session`), exact expected layout generation (`stale_layout_generation`),
transaction exists (`transaction_not_found`), not already rolled back
(`already_rolled_back`),
reversible (`irreversible_transaction` — rollback transactions themselves are
irreversible/no redo), moved window id still resolves to the same live mapped
window (`window_gone`; destroyed/reused id rejected), and current layout intent
(WM structure plus layer layout intent) equal to the transaction's after-state
(`transaction_superseded`, ignoring live consumed-key tracking and all
content/presentation changes). When valid,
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
  exact expected layout generation (`stale_layout_generation`), and no
  conflicting pending target. Locked sessions fail closed (`locked`).
- The authority remains the sole owner of validation and application; the
  control plane cannot inject input, read pixels/clipboard, change lock policy
  or bypass buffer-retirement/epoch safety.

### Confirmation levels (honest evidence vocabulary)

Three closed levels are defined in `capabilities.confirmation_levels` and used
consistently by responses, events, inspect scene and surface `--explain`:

| Level | Evidence required | Availability in this checkout |
|---|---|---|
| `accepted` | Authority validated and atomically applied the closed action in its WM transaction path; no presentation claim. | Available. Apply/rollback responses, applied/rolled_back events. |
| `presented_worker_confirmed` | Worker scene-ack watermark `scene_acked_generation >= transaction scene_generation` while the committed `layout_generation` and session id are unchanged, the transaction is still committed and unlocked, and layout intent still equals the transaction after-state; otherwise `control_transaction_presentation_superseded` (`outcome=presentation_superseded`) expires it. | Available on the software headless worker (`control_transaction_presented` with `outcome=presented`, inspect scene/surface explain). |
| `scanout_kernel_confirmed` | Real kernel DRM/KMS scanout or fence completion evidence from a worker. | **NOT AVAILABLE** on the software headless path (`available:false`, `evidence=not_available_software_headless_worker`, `KERNEL_SCANOUT_EVIDENCE_AVAILABLE=false`); never emitted or claimed. A future DRM/guest worker would need to feed real kernel fence/scanout completion evidence into the authority before this level can be emitted; the synthetic QEMU TCG guest DRM court is not wired to the control plane and is not a control-plane confirmation source. |

A response/event must never claim a stronger level than the evidence held. An
accepted transaction remains `accepted` while the worker is paused/killed; only
worker scene-ack evidence at or beyond the transaction scene generation, with
the exact committed layout generation and session unchanged, the transaction
still committed/unlocked and layout intent unchanged (content/presentation
commits and renderer restart do not invalidate it), promotes it to
`presented_worker_confirmed`. The event records the actual
`acked_scene_generation`. Any intervening layout/focus/workspace/window/layer/
output/lock/security transition or session mismatch instead records a bounded
`control_transaction_presentation_superseded` event with
`outcome=presentation_superseded`, `committed_layout_generation` and
`current_layout_generation` and clears the pending record; it is never
`accepted` or `presented_worker_confirmed` and never confirms later.

### Transaction lifecycle and bounds

`validate` (no journal mutation beyond the read) → `apply` rejected/accepted
(session + layout generation/precondition checks + atomic WM transaction) →
`applied` event/ledger record (`accepted`) → `presented_worker_confirmed`
milestone/event only after worker scene ack at or beyond the transaction scene
generation with the committed layout generation/session/layout intent still
current (or explicit bounded `presentation_superseded` outcome when any
layout/security transition or session mismatch intervenes; pending state is
cleared) → optional `rollback` (session + layout generation/precondition checks
+ atomic inverse) → `rolled_back` event + rollback ledger record (`accepted`)
→ `presented_worker_confirmed` for the rollback transaction.
`scanout_kernel_confirmed` is never emitted on this software headless path. Responses carry the common stamps
`authority_session_id`, `authority_state_generation`, `layout_generation`,
`presentation_seq`; events include per-record `session_id`, `layout_generation`,
`presentation_seq` and optional `acked_scene_generation`.
Response/record bounds: request 400 B, response 32 KiB, capabilities 24 KiB,
inspect 32 KiB, events 32 KiB/64 records, mutation 16 KiB, history 16
transactions, scene layers 32 reported, windows 16 reported.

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
  commands, inject input, read pixels/clipboard, disable locks or bypass
  retirement. Unsupported actions fail explicitly (`unsupported_action`).

## Non-claims / remaining open gates

Only **one reversible layout action** (`layout.move_window`) is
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
