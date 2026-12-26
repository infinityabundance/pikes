# Pikes native control-plane capability contract

Pikes separates **execution** (deterministic session authority + replaceable
presentation workers) from **control-plane observation/adaptation**. The
control plane is native Rust and typed; it is not a general remote-execution
channel and never sits on the frame/input hot path. Rendering and recovery
work with any model offline.

## Capability stages (interfaces enabled by default; model optional)

| Stage | Purpose | Current status in this checkout |
|---|---|---|
| **Observe** | Read bounded authority-owned state and counters without side effects | **IMPLEMENTED (read-only):** private `ctl.sock` commands `status` (≤32 KiB response cap, incl. `authority_session_id` and `authority_state_generation`), `omarchy-state` (≤16 KiB bounded key/hex snapshot), redacted `journal` (≤64 records / ≤16 KiB), and `diagnose` (≤4 KiB closed/redacted record from the canonical 76-field schema in `src/core/diagnose.rs`, D59/D62). `pikes omarchy-adapter --once/--watch` exposes the closed shell-facing state/event projection. |
| **Diagnose** | Produce bounded structured fault/recovery records from existing counters/journal; external export fixture off the presentation path | **IMPLEMENTED (read-only):** `ctl diagnose` / `pikes diagnose --runtime-dir DIR` returns a fixed canonical-schema closed field set of fault/recovery classification, opaque `authority_session_id`, monotonic `authority_state_generation`, component/epoch/scene/last-presentation counters, outstanding resource ownership counts, configured identifiers, recovery action/outcome, duration counters, and separate lock committed vs verified-secure evidence. `pikes diagnose --schema` emits the bounded machine-readable canonical schema. `lab/journal_export.sh` is an offline lab fixture (not a production protocol) that derives its validation/selection from `--schema PATH` and converts one bounded JSON record outside the authority. |
| **Propose** | Optional external diagnostic process/model reads bounded redacted evidence and returns a typed proposal | **NOT IMPLEMENTED — open gate.** No diagnostic/model process, proposal schema implementation, model runtime or provider integration exists. |
| **Validate** | Authority checks proposal schema, evidence IDs, scope, preconditions and expected state generation against current state | **NOT IMPLEMENTED — open gate.** Deterministic recovery itself does not depend on this stage. |
| **Apply + Verify** | Generation-checked atomic apply, bounded outcome record, rollback/failure record, verification of resulting state | **NOT IMPLEMENTED — open gate.** No typed transaction interface or config apply/rollback exists yet. |

All stages are **model-optional**: deterministic recovery, lock/unlock,
presentation and courts never wait for a model or control-plane transaction.
Interfaces are enabled for local trusted control-plane use by default; model
execution is optional and **not permanently running** (no daemon, no idle
wakeups, no inference in the authority/worker/frame path).

## Typed proposal contract (design constraints for the open gate)

When Propose/Validate/Apply are implemented, the smallest honest contract is:

- **Closed action enum** — fixed variants only; no arbitrary command strings,
  shell execution, path lookup, downloads, pixels, keystrokes, clipboard
  contents, credentials, direct memory access, disabling of locks, or bypass
  of buffer-retirement/epoch safety. Adding an action is a versioned schema
  change with focused tests.
- **Evidence IDs** — references to bounded existing records (journal sequence
  numbers, `diagnose` fields, outcome/receipt IDs), never raw client content.
- **Scope** — explicit bounded target (session, worker presenter, one
  component instance, a versioned config key); no wildcard/shell scope.
- **Preconditions** — explicit current-state predicates (phase/epoch/scene
  generation/lock state/presenter mode/resource bounds).
- **Expected state generation** — the proposal targets a specific authority
  state generation; stale proposals are rejected without applying.
- **Proposal-only default** — an external diagnose/model output is recorded
  as a proposal only; no state change unless an authorized Apply path accepts
  it.
- **Generation-checked atomic apply** — the authority re-checks state
  generation and preconditions immediately before applying one bounded
  transition using existing deterministic mechanisms; no partial apply.
- **Outcome / rollback records** — every validation/apply attempt produces a
  bounded record with outcome (`rejected|proposed|applied|rolled_back|failed`),
  reason code, evidence IDs, generation/epoch and rollback or failure note.
- **Declarative versioned configuration** — configuration changes (for
  example presenter preference or bounded policy toggles) are versioned,
  declarative and validated before use; a failed or unsupported change leaves
  the previous valid configuration and records rollback/failure.
- **Higher-risk changes require explicit authorization** — e.g. lock
  takeover, presenter/config changes that alter recovery policy, or anything
  touching session lifecycle must be gated by the existing trusted
  identity/channel checks and explicit authorization; the authority owns all
  validation/application decisions.
- **Compatibility translation stays outside the presentation hot path** — the
  adapter and any future proposal translator run as separate local processes;
  they own no scene/epochs/security state and cannot block input/presentation.
- **Untrusted input handling** — logs, metadata, model output and client
  strings are untrusted: validate lengths, closed enums, numeric ranges and
  descriptor counts; treat malformed/stalled/missing proposals as bounded
  failures; never emit raw untrusted text into diagnostics/logs.

## Minimal bounded sequence for the open stages (not a framework)

This is the smallest sequence to implement later, not an invitation to add a
framework:

1. **Observe/Diagnose (already implemented).** A local external process runs
   `pikes diagnose --runtime-dir DIR` (or reads the bounded `journal`/
   `omarchy-state` via `ctl.sock`) and receives the closed redacted record.
2. **Propose (future).** The external process returns one bounded typed
   proposal referencing evidence IDs, scope, preconditions and expected state
   generation; default is proposal-only, recorded off-path.
3. **Validate (future).** A deterministic pure validator in the authority
   checks schema/closed action, evidence references, current state generation,
   lock/security preconditions and resource bounds; malformed/stale/missing
   proposals are rejected with closed reason codes.
4. **Apply+Verify (future).** Only an explicitly authorized Apply call for a
   low-risk closed action executes one existing deterministic transition,
   verifies the resulting state and writes a bounded outcome/rollback record.
   High-risk operations require explicit trusted authorization; lock and
   buffer-retirement safety invariants can never be waived.
5. **Failure cases always exercised in the lab.** Missing, stalled, oversized
   and malformed proposals/responses must leave presentation, input and
   deterministic recovery unchanged and produce bounded failure records.

## Invariants enforced today (and required to remain)

- Zero LLM/model inference in the frame path; zero LLM crates/runtime
  dependencies in `Cargo.toml`/`Cargo.lock`/the core/authority/worker.
- Zero unconditional per-frame AI/control-plane logging; diagnostic records
  are produced only on explicit bounded read commands.
- No extra idle wakeups (existing timer/deadline behavior unchanged).
- Deterministic worker recovery and fail-closed locking complete immediately
  and independently of any model or control-plane proposal.
- `diagnose` and the journal are bounded and redacted: no client title/app_id
  or content, no input keycodes/patterns, no pixels/screenshots, no clipboard,
  no credentials, no environment, no file paths from untrusted input, no raw
  PIDs (stable opaque/redacted session/epoch/component labels and counters
  only; `authority_session_id` is an opaque diagnostic digest, never an auth
  token).
- The external journal export fixture is not a daemon in the authority/core,
  has no systemd dependency in the lab, has no independently maintained field
  list (it consumes the canonical `--schema` output), has bounded input/output
  sizes and rejects forbidden/malformed/schema-mismatched fields rather than
  logging them.
- The authority retains sole ownership of validation/application and cannot be
  asked through the diagnostic interface to execute arbitrary commands,
  inject input, read pixels/clipboard, disable locks or bypass retirement.

## Non-claims

Propose/Validate/Apply transactions, model integration, external config apply,
authorization flows for adaptive actions, and a production systemd/journal
pipeline are **NOT IMPLEMENTED** in this checkout. The current external
export fixture is offline-tested only and is a lab fixture consuming the
canonical diagnose schema, not a production protocol or real Omarchy system
journal integration.
