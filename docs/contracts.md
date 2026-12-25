# Pikes contracts (M0, executed subset only)

These are the contracts the current checkout implements and tests. Anything
not listed here is `NOT IMPLEMENTED` (see `docs/compatibility.md`). Statuses
refer to the bounded Docker lab only; no hardware/GPU, lock, input or shell
claim is made.

## 1. Process and ownership model

| Process | Owns | Does not own |
|---|---|---|
| Session authority (`pikes session`) | Wayland display + listener, accepted connections and protocol objects, xdg configure serials and acks, committed scene metadata, snapshot resources (sealed memfds and/or slots in the persistent snapshot arena), outstanding presentation uses, frame callback objects, worker epochs/supervision, per-epoch output establishment and published-generation symlink (`headless-0.frame` → current epoch file), reusable send/recv IPC buffers, private `ctl.sock` | Pixel composition, worker output writes (each worker writes only its inherited per-epoch fd) |
| Presentation worker (`pikes worker`) | Imported snapshot descriptors (sealed read-only; mapped or read into reusable buffer) or a read-only mapping of the authority arena (mapped once), composition into a reusable frame buffer, writes only its authority-created epoch output descriptor, completion reports for its epoch, reusable send/recv IPC buffers | Client connections, protocol objects, resource release decisions, epochs, output publication |
| Test/client process | Its own Wayland connection, SHM pool/buffers, callbacks, connection lifetime | Session state |

- The authority is the single writer of session state. The core reducer
  (`src/core/mod.rs`) is pure: no I/O, no protocol handles, no unsafe, no
  clocks; checked arithmetic and explicit limits.
- The worker is replaceable. A replacement gets a new monotonic `WorkerEpoch`
  and never inherits the previous worker's socket or completion authority.
- The client is never asked to reconnect or replay messages. Its accepted
  connection and protocol object graph persist across worker replacement.

## 2. Wayland surface/buffer contract

- Global `wl_compositor` v5 (from `CompositorState::new`), `wl_shm` with only
  the mandatory `ARGB8888`/`XRGB8888` formats advertised, `wl_output`
  `HEADLESS-1` at 320×240 scale 1, and `xdg_wm_base` version 1.
- `wl_compositor`/`wl_shm`/`wl_output` semantics come from Smithay; see
  `docs/upstreams.md` for the inspected commit/buffer/SIGBUS paths.
- **Minimal xdg-shell v1 toplevel subset:**
  - On the first `wl_surface.commit` for an xdg toplevel, the authority sends
    `xdg_toplevel.configure(0, 0, [])` and `xdg_surface.configure(serial)`
    with a monotonically increasing nonzero serial.
  - `xdg_surface.ack_configure(serial)` is accepted; only a matching current
    serial is recorded as acked. The authority does not change behavior on
    missing/mismatched acks in M0.
  - `xdg_surface.get_popup` is rejected with `xdg_wm_base` error
    `invalid_surface_state` ("popups unsupported in M0"). No popup success is
    ever reported.
  - `xdg_toplevel` title/app_id/move/resize/state requests are accepted and
    ignored; destruction removes the role record. Destroying an `xdg_surface`
    while its toplevel role record still exists posts the `xdg_surface`
    `defunct_role_object` error on that xdg_surface (a tested client destroys
    the toplevel first). Surface destruction removes the scene layer and
    retires its snapshot once unreferenced.
- **Commit path:** at `CompositorHandler::commit`, the authority takes the
  committed buffer assignment and frame callbacks from the surface's current
  state:
  - A new SHM buffer is validated (`ARGB8888`/`XRGB8888`, positive
    dimensions, each ≤ 4096, `row = width*4` checked, stride ≥ row, offset and
    stride*height checked and inside the mapped pool, snapshot ≤ 8 MiB) and
    copied into authority-owned storage: a sealed memfd for the `copy`/`mapped`
    transports, or a page-aligned slot in the persistent snapshot arena for the
    `arena` transport (§3). **All checks occur before pixel copying or snapshot
    allocation.**
  - The client `wl_buffer` is released once the committed contents have been
    copied, regardless of whether the commit was accepted or rejected. A
    release only tells the client it may reuse/overwrite memory; it does not
    make that memory a durable image.
  - An empty commit (no new buffer) completes callbacks; `BufferAssignment::Removed`
    removes the surface layer/scene entry and completes callbacks. Surface
    destruction and client disconnect also remove the scene entry, retire the
    snapshot when unreferenced, and complete pending callbacks per §4.
  - A rejected buffer/commit completes its callbacks immediately, releases the
    buffer, increments `rejected_commits`, leaves the previous scene intact,
    and keeps the connection alive.
- **Frame callbacks:** one `wl_callback` is completed at most once.
  - A normal commit's callbacks complete only when the authority receives a
    worker completion matching `(current epoch, commit seq)` — i.e., after the
    worker reports presentation/completion for that scene update. A callback
    is a pacing permission, not physical scanout proof.
  - During recovery, a `Hello` captures the current scene and a restoration
    watermark (the highest commit sequence allocated before that `Hello` was
    sent). When the replacement worker reports the restored frame
    (`WorkerPresented` for the restore sequence), **only uncompleted callbacks
    with `seq <= watermark`** complete; they are the commits contained in the
    restored frame. Commits accepted after that `Hello` while restoration is in
    flight are queued (`restore_commits`), their callbacks stay pending, and
    the worker presents them after restoration completes. Removals during
    restoration are recorded (`restore_removes`) and reconciled after restore,
    emitting `Remove` only for surfaces still absent from the current scene.
    A fresh `Hello` supersedes earlier queued restoration commits/removals and
    releases superseded snapshot references.
  - `pending_removes` tracks sent `Remove` messages. The worker's `Presented`
    acknowledgement for a remove sequence advances `presented_seq` (the worker
    acknowledgement watermark) and is not counted as a duplicate. Duplicate,
    unknown or out-of-order completion sequences are ignored (counter
    `duplicates_ignored`); stale-epoch completions are rejected
    (`stale_rejected`) and never retire current resources.
- **No advertised unsupported features:** no `wl_seat`, no popups, no
  subsurfaces (beyond Smithay's `wl_subcompositor` global existing; synchronized
  subsurface semantics are not implemented/tested), no damage semantics beyond
  consuming the attribute, no presentation-time, no session-lock, no DMA-BUF.
  The `wl_subcompositor` global currently comes from `CompositorState::new`;
  clients using it are outside the tested contract.

## 3. Snapshot resource lifetime

- A snapshot (`SnapshotEntry`) contains tightly packed pixels
  (`width*height*4` bytes, row=width*4) and has identity `SnapshotId`. Its
  storage depends on the selected transport:
  - `copy` (default) and `mapped` (ablation): a sealed memfd
    (`F_SEAL_SHRINK|GROW|WRITE|SEAL`).
  - `arena` (`--snapshot-transport arena`): one page-aligned slot in the
    authority-owned persistent snapshot arena (`src/arena.rs`). The arena is a
    single anonymous memfd created at session start, sized
    `arena_capacity(snapshot_budget_bytes)` (page-rounded, capped at
    `MAX_ARENA_BYTES = 64 MiB`), sealed with `F_SEAL_SHRINK|F_SEAL_GROW` only
    (`F_SEAL_WRITE` is intentionally omitted; see below). The authority maps it
    writable once, copies each committed frame directly into a page-aligned
    slot from a deterministic first-fit coalescing free list, and passes
    `(offset, len)` in `HelloArena`/`PresentArena` with zero descriptors. Each
    worker inherits the arena descriptor (`--arena-fd`) and maps it read-only
    once.
- A snapshot is referenced by at most the scene layer for its surface and/or
  an in-flight presentation use for the current epoch.
- **Arena slot retirement and quarantine:** a published slot is immutable
  until explicitly retired. Each `SnapshotEntry` records
  `sent_epochs: BTreeSet<u64>` — every worker epoch to which a message
  referencing the slot was successfully sent (not just the last publication).
  Releasing a published arena snapshot records
  `ArenaRetire { offset, alloc_len, reader_epochs }`. A slot is reusable only
  when every reader epoch is either (a) the current epoch and the authority's
  `WorkerSceneShadow` no longer references the slot's offset, or (b) a
  superseded epoch with no live entry in `worker.retired` (its worker process
  was reaped/killed). Never-sent snapshots (empty `sent_epochs`) free
  immediately. Acknowledging the original publication alone is not
  sufficient: the worker may still hold the slot in a composed layer map.
  The shadow tracks the current epoch's applied worker layer map
  (surface → offset) and pending sent layer-affecting ops (`Hello` full offset
  map, `Present` surface → offset, arena `Remove`) with their `seq`. On a
  valid `Presented { epoch, seq }` for the current epoch (verified by core
  `awaits_completion`), pending ops with `op.seq <= seq` are applied in FIFO
  order **before** core dispatch, so `ReleaseSnapshot` effects see the
  updated worker state; stale, duplicate or unknown acknowledgements do not
  touch the shadow. The shadow is cleared when the current worker ends; older
  epochs remain conservatively quarantined through `worker.retired` until
  reaped. Otherwise the slot stays quarantined (`arena_retiring_slots`, the
  count of slots awaiting superseding acknowledgement or worker reap).
  Published-slot immutability is therefore enforced by this ownership state
  machine rather than `F_SEAL_WRITE`; a slot allocation failure follows the
  normal commit rejection path. There is no IPC or protocol change.
- Release rule: a snapshot is released (removed from the authority map and
  its fd dropped) only when no scene layer and no in-flight use references it.
  This includes replacement of a surface layer by a newer commit, surface
  removal, disconnect, rejected commits (never inserted), and retirement of
  an in-flight use after worker failure/restoration. The worker therefore
  never receives a descriptor for storage the authority is about to release,
  and the authority never reads client storage to reconstruct old state.
- On worker failure, the scene's snapshots are retained for restoration;
  in-flight-only snapshots are released if unreferenced. A replacement worker
  receives a `Hello` containing metadata for the current scene and one fd per
  snapshot (descriptor transferred once per restore, not once per draw).
- Aggregate snapshot budget: before copying or allocating a new snapshot the
  authority checks `live_snapshot_bytes + new_snapshot_bytes <= snapshot_budget_bytes`
  (default 64 MiB; override with `--snapshot-budget-bytes N`). The check is
  conservative: it counts all currently live snapshots without crediting a
  snapshot that this commit might release afterwards, so the transient peak
  never exceeds the budget. Rejection happens before `vec` allocation or
  memfd creation; the client buffer is released, callbacks complete, the
  previous scene stays displayed, and `rejected_commits` increments.
- Size/accounting counters exposed in status: `snapshots` (live count),
  `snapshot_budget_bytes`, `live_snapshot_bytes`, `snapshot_bytes_copied`,
  `snapshots_created`; for the arena: `arena_bytes`, `arena_free_bytes`,
  `arena_allocations`, `arena_retiring_slots` (zero and `arena_bytes=0` when
  the arena transport is not selected). Per-commit copy is `width*height*4`
  bytes; a fixture frame is 76,800 bytes (77,824 bytes as a page-rounded arena
  slot).

## 4. Recovery state machine and evidence

Phases (single authoritative field in the core): `Starting`, `Running`,
`Recovering`, `Degraded`. Lock state does not exist at M0 (so no lock
invariant is claimed yet).

- **Failure detection:** worker socket `POLLHUP/ERR`/EOF while running or
  outstanding; process exit observed by the authority's event loop/child wait
  paths; or stall timeout while the worker is busy (starting, restoring or
  with outstanding submissions) after `worker_stall_ms` without progress.
  Detection produces `WorkerFailed { epoch, reason }`; stale epochs are
  rejected without effects.
- **On failure of the current epoch:**
  1. `restore_seq` is cleared; in-flight uses are dropped; unreferenced
     snapshots are released; output is invalidated for the next epoch (writes
     an invalid header with `seq=0`).
  2. `epoch` increments; failure counters/backoff update; a spawn is scheduled
     or the phase becomes `Degraded` after `MAX_RESTART_ATTEMPTS = 4`
     (5 consecutive failures).
  3. **Output-establishment guard:** a worker is spawned only after the
     authority has successfully created, initialized and published the output
     generation for that exact epoch (`output_epoch == epoch.0` and matching
     epoch path). Any rotation failure (`create`, `invalidate`, `publish`)
     removes the partial new file, leaves the previous published generation
     last-known-good, clears `output_epoch` to `0`, and increments
     `output_failures`; `spawn_worker` refuses (`spawn_refusals`, never
     `workers_spawned`) rather than handing a new epoch a stale generation.
     The next epoch retries rotation through the normal bounded backoff;
     persistent failure reaches `Degraded` with `output_epoch=0`,
     `worker_pid=0`, unchanged `workers_spawned`, and the last established
     output still readable (never given to a new worker). Deterministic lab
     injection: `--fault-output-rotate create|invalidate|publish[:COUNT|always]`.
  3. A stalled still-alive worker is moved to a bounded `retired` list with
     its socket readable for up to `worker_retire_grace_ms`; completions on a
     retired socket are drained and validated (stale epoch/seq rejected), and
     they never execute effects. It is killed and reaped at the deadline or
     after it exits and its socket closes. Fatal/exited workers are killed and
     reaped immediately; their sockets are dropped.
- **Replacement:** the authority spawns exactly one worker per epoch with a
  fresh `SEQPACKET` socketpair and inherited child fd (CLOEXEC cleared only
  for that spawn; the arena transport also passes the arena fd via
  `--arena-fd`). A worker sends `Ready { epoch }`; the authority replies
  `Hello { epoch, seq, layers }` with one sealed fd per scene layer (or
  `HelloArena { epoch, seq, layers }` with `(offset, len)` per layer and zero
  fds); the worker imports each snapshot or borrows the arena slice (validating
  length/bounds), composes, writes the output frame for the new epoch, and
  sends `Presented { epoch, seq }` for the restore sequence. The core records
  `Restoration { seq, watermark }`; the core moves to `Running` only on that
  restore completion, completing callbacks only up to the watermark and
  presenting/reconciling intervening commits and removals afterwards (§2). The
  `restore_pause` worker fault pauses deterministically at restore completion.
- **Recovery completion evidence:** tests require a *verified output frame*:
  exact expected pixels, output header `epoch >= new epoch`, `pid == current
  worker pid`, exact header epoch equality at the restore point, plus the
  client's original connection id unchanged and accepted count = 1. A live
  PID or a completion log is not accepted as evidence.
- **Bounded restart policy:** `restart_attempts` stops at 4; `phase=degraded`,
  `worker_pid=0`; the authority keeps existing connections/state and does not
  spawn further workers. Degraded commits update scene state without
  presentation and complete callbacks immediately (no phantom frames). Status
  exposes `workers_spawned` (successful child spawns only), `spawn_refusals`,
  `output_failures`, `restoring`, `restore_watermark`,
  `pending_restore_commits` and `pending_removes`.
- **No lock/input claims:** there is no input routing, focus, seat, grab or
  lock state at M0; none can be leaked or preserved. These remain mandatory
  before any production/login claim.

## 5. Authority ↔ worker IPC contract (`src/ipc.rs`)

- Transport: `SOCK_SEQPACKET` Unix socketpair, one per worker epoch.
- Framing: 64-byte little-endian header + bounded payload ≤ 64 KiB; max 17
  descriptors per message. Fields include magic, version, kind, payload
  length, epoch, seq, and typed fields. Decoding rejects bad magic/version,
  declared lengths over the cap, mismatched payload lengths, reserved/nonzero
  fields, and any fd count that does not exactly match the message kind's
  expected count. Unknown message kinds are rejected. Unexpected fds are
  closed with the received fd vector; all received descriptors are `OwnedFd`.
- **Reusable buffer contract:** `encode_message_into(msg, &mut Vec<u8>)`,
  `send_message_into(socket, msg, fds, &mut Vec<u8>)` and
  `recv_message_into(socket, nonblocking, &mut Vec<u8>)` reuse caller-owned
  buffers. The authority and each worker keep one send buffer and one receive
  buffer (retired workers drain through a separate reused receive buffer), so
  steady-state frames do not allocate a fresh 64 KiB receive buffer. Decode
  trusts only the declared, validated length within the 64 KiB cap; stale
  buffer contents are never interpreted, and buffers remain bounded.
- Message kinds (M0):
  - authority → worker: `Hello { epoch, seq, layers }` (+ one sealed fd per
    layer), `Present { epoch, seq, layer }` (+ exactly one snapshot fd),
    `HelloArena { epoch, seq, layers }` (zero fds; each layer carries
    `(offset, len)`), `PresentArena { epoch, seq, layer, offset, len }` (zero
    fds), `Remove { epoch, seq, surface, generation }`, `Shutdown { epoch }`.
  - worker → authority: `Ready { epoch }`, `Presented { epoch, seq, frame_seq,
    timestamp_ns }`, `Error { epoch, code, detail }`.
  - Geometry/dimension/format fields are validated against checked bounds on
    encode/decode; malformed fields are rejected before state use.
- **Arena message bounds:** `HelloArena` carries at most `MAX_LAYERS = 16`
  layers (64-byte arena records; payload stays ≤ 64 KiB); `PresentArena` has a
  fixed 40-byte payload. For each arena slice, `len` must equal the layer's
  exact pixel length (`width*height*4`, ≤ 8 MiB), `offset` must be a multiple
  of `ARENA_PAGE = 4096`, `offset + len` must not overflow and must be ≤
  `MAX_ARENA_BYTES` (64 MiB). Arena messages must carry exactly zero
  descriptors; any passed descriptor is rejected and closed.
- The authority sends `Present`/`Remove`/`Hello` with bounded sequence
  numbers; worker send/receive loops have a 2-second deadline on would-block
  send/receive stalls and exit with an error (which triggers worker failure
  handling), so a wedged worker cannot indefinitely backpressure the
  authority's input/control/Wayland paths. A worker that violates the IPC
  contract is treated as a failed worker for its epoch; descriptors are closed
  with the socket.
- `ipc_messages`/`ipc_fds_passed` in status count authority→worker sends and
  fds passed. One healthy frame with one layer transfers: `Present` (+1 fd)
  and receives `Presented` (0 fds).

## 6. Control socket contract (`src/ctl.rs`, `ctl.sock`)

- Private `ctl.sock` inside the private 0700 runtime directory.
- Line commands: `status`, `arm-fault NAME|none`, `release-fault`, `quit`.
  Responses are `ok...` or `err ...`. `status` is `ok\nkey=value...end\n`.
- `arm-fault` accepts only the compiled fault-name list (including
  `restore_pause`); it applies to the next spawned worker and is consumed on
  spawn. Unknown names are rejected.
- Status keys added with the correctness/performance batches:
  `output_epoch`, `output_failures`, `workers_spawned`, `spawn_refusals`,
  `restoring`, `restore_watermark`, `pending_restore_commits`, `pending_removes`,
  `arena_bytes`, `arena_free_bytes`, `arena_allocations`,
  `arena_retiring_slots` (slots quarantined until every reader epoch
  acknowledges a superseding operation or its worker is reaped; plus existing
  `output_path`, `ipc_messages`,
  `ipc_fds_passed`, `presented_seq`, `duplicates_ignored`, `stale_rejected`,
  snapshot/supervision counters).
- This socket is trusted-local harness control, not a public API and not a
  sandbox boundary against same-UID processes in the same runtime dir; it
  does not accept shell/Lua or arbitrary commands.

## 7. Headless output contract (`src/output.rs`)

- Published path: `<private runtime dir>/headless-0.frame` is an atomically
  replaced symlink to `<private runtime dir>/headless-0.epoch-<N>.frame` (0600).
  The authority creates each epoch's file (invalid `seq=0` header with that
  epoch) before spawning its worker, rotates the symlink on epoch change and
  unlinks the previous epoch path; the worker receives its epoch file as an
  inherited descriptor via `--output-fd` and cannot write any other
  generation. Observers open `headless-0.frame` per read. `output_epoch` in
  status reports the established published generation (`0` when no current
  generation is established).
- Establishment guard: creation, header initialization and symlink publication
  must all succeed before any worker for that epoch is spawned. A failure at
  any stage removes the partial file, keeps the previous generation published
  as last-known-good, clears `output_epoch`, increments `output_failures` and
  causes `spawn_worker` to refuse (`spawn_refusals`). Deterministic injection
  for tests: `--fault-output-rotate create|invalidate|publish[:COUNT|always]`.
- Version 2 layout: a 64-byte checksummed header followed by **two** fixed
  pixel slots (`width*height*4` bytes each). Header fields: magic `PIKO`,
  version 2, format 1 (XRGB8888), width/height, epoch, seq, writer pid, active
  slot (0/1), reserved zeros, and a FNV-1a 64 checksum over the header with
  the checksum bytes zeroed. Pixels are `width*height*4` bytes (B,G,R,X;
  X forced opaque on output).
- Publication: a single writer writes the new pixels into the pixel slot
  **not** referenced by the currently published header, then writes the new
  checksummed header pointing at that slot. The reader reads a checksum-valid
  header, copies the indicated slot, invokes its (test-only) post-pixel hook,
  re-reads the header, and accepts only when both header reads are valid and
  identical in all fields and slot. A mismatch or checksum failure is retried
  (up to 64 attempts) and otherwise returns `None`. Therefore a reader cannot
  observe the next frame's pixels under the previous header; checksum failure
  rejects a torn header write, and `seq=0` means no valid frame for the epoch.
  The worker is the only writer; the authority only invalidates to `seq=0`
  for a new epoch.
- Deterministic regression tests (`src/output.rs` unit tests): a writer hook
  pauses after pixel write but before header publication and asserts a
  concurrent reader still sees the whole previous frame; a reader hook lets a
  writer publish mid-read and asserts retry returns the new whole frame;
  corrupted checksum/out-of-range slot are rejected; geometry/pixel-length/
  reserved `seq=0` writes and geometry mismatches are rejected. Cross-epoch
  ownership is covered by
  `tests/integration.rs::retired_worker_cannot_corrupt_published_output`.
- Composition (software worker, `src/backend/software.rs`): fill background
  `[0x20,0x18,0x10,0xFF]`; draw scene layers in `SurfaceKey` order (connection,
  then surface), clipping to output; XRGB copies RGB and sets alpha 255; ARGB
  with alpha 0 skips, alpha 255 copies, otherwise premultiplied blend
  `src + dst*(255-a)/255` rounded with `+127`. Malformed layer buffers
  (wrong length/zero dims) are ignored.

## 8. Memory/resource bounds (current actual limits)

| Bound | Value | Enforcement point |
|---|---|---|
| Output | 320×240 fixed | core constants |
| Surface dimension | ≤ 4096 per axis | snapshot validation + `Layer::validate` |
| Snapshot bytes (per snapshot) | ≤ 8 MiB (checked before allocation/copy) | snapshot validation |
| Aggregate live snapshot bytes | ≤ 64 MiB default, configurable `--snapshot-budget-bytes` (checked before allocation/copy, conservative no-release-credit) | commit preflight in authority |
| Layers (scene surfaces) | ≤ 16 | core reduce |
| In-flight commits (Running) | ≤ 64 | core reduce; rejection allowed under backpressure |
| Pending callbacks | ≤ 128 | core reduce |
| IPC payload | ≤ 64 KiB; ≤ 17 fds; header 64 bytes | ipc encode/decode |
| Reusable IPC buffers | one send + one receive buffer per process (plus one retired-drain receive buffer on the authority), each bounded ≤ 64 KiB | authority/worker IPC loops |
| Snapshot arena capacity | page-rounded `snapshot_budget_bytes`, capped at `MAX_ARENA_BYTES = 64 MiB`; fixed, non-growing | `arena_capacity` / `AuthorityArena::create` |
| Arena slot | page-rounded snapshot bytes (fixture 76,800 B → 77,824 B slot), page-aligned offset, within arena; allocation failure rejects commit | allocator + IPC `validate_arena_slice` |
| Arena seals | `F_SEAL_SHRINK` + `F_SEAL_GROW` only; `F_SEAL_WRITE` intentionally omitted; published-slot immutability enforced by explicit retirement/shadow/quarantine | `src/arena.rs` + session retirement and shadow state |
| Restart attempts | 4, then `Degraded` | core reducer |
| Worker stall deadline | 500 ms default (`--worker-stall-ms`) | authority timers |
| Retired stalled worker grace | 3000 ms default (`--worker-retire-grace-ms`) | authority timers |
| Worker send/recv would-block deadline | 2 s | worker IPC helpers |
| Worker queue/ring 4 MiB / 256 msgs | **NOT IMPLEMENTED as a ring**; bounded indirectly by above counters and synchronous per-message sends | — |

Remaining gap: the aggregate snapshot byte budget is enforced conservatively
at commit time, but there is still no IPC ring byte budget; synchronous SHM
snapshot copying happens inside Wayland dispatch within the per-surface and
aggregate budgets. The arena path removes per-frame memfd creation, sealing,
fd transfer and remapping, but its published-slot immutability depends on the
explicit retirement/shadow/quarantine state machine rather than
`F_SEAL_WRITE`.
Stress measurements are still required before increasing protocol scope.

## 8.1 Benchmark-only in-process presenter (not a session mode)

`session --bench-in-process-presenter` (equivalently
`SessionConfig.in_process_presenter`) is a lab-benchmark control used only by
`tests/bench.rs` to provide an equivalent monolithic Wayland baseline. It
keeps the same authority protocol handlers, snapshot validation/copy,
aggregate budget, scene/reducer, callbacks and output writer, but stores
snapshots in memory (`SnapshotStorage::Memory`), composes from them directly
into a reusable frame buffer (`compose_views_into`) and never spawns a worker,
creates memfds or passes fds. The benchmark exercises five release paths:
direct loop, equivalent monolithic Wayland baseline, split `copy`, split
`mapped` (ablation), and split `arena`. Transports are selectable with
`--snapshot-transport copy|mapped|arena` (worker `--import-transport` and
`--arena-fd`): `copy` (default; copy rows to a Vec, write the memfd, worker
reads into a reusable Vec), `mapped` (direct mapped memfd copy plus read-only
worker mappings), and `arena` (persistent authority arena, one copy into a
page-aligned slot, worker mapped once, `(offset, len)` slices, zero per-frame
memfd/mapping/fd). Mapped is measured slower at the 76.8 KiB fixture; copy
remains the default. Benchmark assertions require arena
`arena_allocations = WARMUP+FRAMES = 5200`, `ipc_fds=0` and
`arena_retiring_slots=0`.
Status reports `presenter=in-process` (normal sessions report
`presenter=worker`). It performs no recovery and must not be described or
advertised as a supported session or recovery mode.

## 9. Safety / FFI / unsafe contract

- `src/core/mod.rs` and `src/backend/software.rs` deny unsafe.
- The only production `unsafe` blocks in M0:
  1. **SHM snapshot copy** (`src/session/mod.rs::copy_rows_volatile` and
     `src/arena.rs::AuthorityArena::copy_rows_volatile`, called from
     `create_snapshot`): source pointer and length come from Smithay's
     `with_buffer_contents` closure contract and are valid only inside the
     closure; bounds are checked first; byte-wise
     `read_volatile`/`write_volatile` copies client rows into a private `Vec`, a
     fresh writable memfd mapping, or an allocated arena slot whose destination
     bounds are checked and which is not published while written; no
     slice/reference into client memory is created and no pointer is stored.
     `build_sealed_snapshot` maps a fresh memfd RW, copies, unmaps, then
     applies SHRINK|GROW|WRITE|SEAL; no writable mapping remains when sealing.
     `AuthorityArena` owns one RW `MAP_SHARED` mapping of its fixed-size memfd
     and unmaps once in `Drop`; its raw pointer is only used through checked
     copy methods on `&self`.
  2. **Worker snapshot mapping** (`src/backend/worker.rs::MappedPixels` and
     `src/arena.rs::WorkerArenaMap`): in mapped transport only, the worker
     verifies the inherited snapshot has all four seals and length ≥ geometry,
     maps it `PROT_READ`/`MAP_SHARED`, exposes a slice for the mapping's
     lifetime, and unmaps once in `Drop`. In arena transport, the worker
     verifies the inherited arena has `F_SEAL_SHRINK|F_SEAL_GROW`, is page-sized
     and ≤ `MAX_ARENA_BYTES`, maps it `PROT_READ`/`MAP_SHARED` once, and
     `slice(offset, len)` returns a bounds-checked borrow valid for the mapping
     lifetime; no concurrent write to a published slot can occur because the
     authority reuses a slot only when every reader epoch has acknowledged a
     superseding operation that no longer references it or that epoch's worker
     process has been reaped (explicit shadow/quarantine contract above). An
     `mmap` error is rejected before use.
  3. **Worker IPC/output/arena fd takeover** (`src/backend/worker.rs::run_worker`):
     descriptors are inherited from the authority at exec, are open, and
     ownership is transferred exactly once into `OwnedFd`/`File`. The
     authority clears CLOEXEC on only the child ends for that spawn and drops
     its copies immediately. The output fd is the epoch-specific file created
     by the authority; the arena fd (arena transport only) is the
     authority-created arena memfd.
- Descriptors are `OwnedFd`/closed at drop; path/runtime directories are 0700
  and files 0600. No manual unsafe is used for speculative performance.

## 10. Reproducible test contracts (what each suite proves)

| Suite | Proves | Does not prove |
|---|---|---|
| `src` unit tests (29) | Pure reducer transitions: commit/present/callback once, snapshot restore/new-commit release, remove surface release, stale epoch rejection, crash-loop degrade; restoration watermark (intervening commit queued and not completed by restored frame), remove reconciliation during restore, fresh `Hello` supersession; seeded property test (32 seeds × 400 random events) checking snapshot release only when unreferenced, no double release callback, in-flight/pending model equality, stale rejection without effects and bounds; bounded deterministic decoder fuzz (≤20,000 iterations / 250 ms) over mutated corpus frames and random bytes asserting no panic, fd-count enforcement and round-trip of accepted frames; IPC framing/fd-count rejection and `arena_messages_roundtrip_and_validate_slices`; arena unit tests (page-rounded capped capacity, allocator alignment/coalescing/exhaustion, authority copy + worker read-only slice, rejection of unsealed arena); session unit test `arena_slot_retirement_requires_superseding_ack_or_reaped_worker` (worker scene shadow ops, superseding-ack/reap rules, never-sent immediate free, stale/duplicate acks, shadow clear); 5 output tests (roundtrip/invalidate, deterministic writer-hook and reader-hook torn-frame race regressions, checksum/slot rejection, geometry/pixel-length rejection); software compose determinism/blend | Coverage-guided fuzzing, real protocol connections |
| `tests/integration.rs` (17) | Real SHM client connection survives worker kills at running/recv/after-import/before-completion/after-completion/startup; frame A restored after uncommitted client overwrite; frame B over same connection; callback/release legality; second client progress while first stalled; disconnect during recovery; duplicate/stale epoch/stale seq/superseded worker completion rejection; crash loop degrades bounded; retired worker resumed after replacement cannot corrupt published output; mapped snapshot transport recovers after worker kill; output rotation failure blocks spawn until a fresh generation is established; persistent rotation failure degrades without spawning on stale output; commit during restoration is presented after watermark callbacks; surface destroy during restore is reconciled; arena transport recovers and reuses slots (200,704 B arena, two 77,824 B slots, 60 frames, zero fds), recovers at submission boundaries, and quarantines a slot until the restoration `Hello` is acknowledged while restored frame A remains visible; adversarial multi-client slot reuse waits for superseding ack (5-slot arena, two clients, paused worker: `snapshots=3`, `retiring=2`, `free=8192`, output frame 2 then 4, post-destroy 5, IDs unchanged); retired worker pins slots across epochs until reaped (retired epoch 2 blocks S1 slot after epoch 3 replacement through pressure commits, stale completion rejected, slot freed and free space recovers after reap) | Second output/scanout/GPU, lock/input, reconnect-free other toolkits |
| `tests/hostile.rs` (8) | Oversized dims & 64 MiB per-snapshot over-budget buffer rejected without copy; aggregate live-snapshot budget (160,000 B test config) rejects third 76,800 B snapshot before copy/allocation, frees on disconnect and accepts replacement; truncated pool SIGBUS contained; malformed stride/unsupported format disconnect only offender; xdg role errors (`xdg_surface.defunct_role_object` for early destroy, explicit unsupported-popup rejection) hit only the offending connection; commit while worker unavailable restored; surface destroy during recovery retires snapshot and new surface works on same connection | Arbitrary malformed binary protocol/fuzz coverage |
| `tests/faults.rs` (1, 101 seeded recoveries × copy and arena) | Repeated worker kills across boundaries with one persistent client: connection id accepted once/active, pixel/epoch/PID oracle, callbacks once, no stale/duplicates, FD constant, RSS bounded post-warmup; detection vs kill→verified timings; arena transport asserts zero per-frame fds and `arena_retiring_slots=0` | All interleavings, physical presentation, GPU fences |
| `tests/bench.rs` (1) | Five-path release benchmark: direct loop, equivalent monolithic Wayland baseline (real client + same authority/protocol/snapshot/compose/output, benchmark-only in-process presenter), split copy, split mapped (ablation), split arena; pixel oracle + accounting assertions (monolithic 0 IPC/fds; copy/mapped 1 Present/1 fd/frame; arena 1 Present/0 fds, `arena_allocations = WARMUP+FRAMES = 5200`, `arena_retiring_slots=0`; all 1 snapshot copy/frame); high-resolution server CPU from `/proc/<pid>/task/*/schedstat` plus 10 ms ticks cross-check, minor faults and context switches | Production SLO, GPU path, multi-run uncertainty |
| `./lab/run oom-court` | Tiny 64 MiB container OOM classification (exit 137, cgroup oom_kill=1, Docker OOMKilled=true), no retry | Authority/agent OOM isolation (no agent yet); host OOM |
| `./lab/run doctor` | Effective cgroup limits, isolation, pins, no Python | Physical hardware behavior |
