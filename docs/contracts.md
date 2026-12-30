# Pikes contracts (M0 executed subset + M1 synthetic headless seat/input + M1.1 real terminal app court + M1.2 minimal WM + M1.3 layer panel + M1.4 fail-closed session lock)

These are the contracts the current checkout implements and tests. Anything
not listed here is `NOT IMPLEMENTED` (see `docs/compatibility.md`). Statuses
refer to the bounded Docker lab only; no hardware/GPU, physical input, seat
manager/VT integration or shell claim is made. M1 adds only the synthetic
headless `wl_seat`/keyboard/pointer contract in §17 (authority-owned focus/
serials, control-socket test injection; no physical devices). M1.1 adds only
the real unmodified terminal application court in §20 plus the minimal
protocol additions in §2/§17 (one unmodified `foot` terminal; no broad
application compatibility claim). M1.2 adds only the opt-in `--wm`
authority-owned minimal tiling/focus/workspace mode and its real-`foot` +
deterministic-client court in §21 (the default session mode remains the
M0/M1 unmanaged stacked-toplevel contract; no broad Hyprland/Quickshell
compatibility claim). M1.3 adds the bounded layer-shell panel/theme subset in
§23; M1.4 adds only the bounded fail-closed `ext-session-lock-v1` subset in
§25 (trusted-locker policy and delegated-authenticated takeover, no PAM/
credential handling in the authority, no physical input; the guest-local
seat broker and virtual-device kernel input in §26 are a **guest-only
uinput/evdev seat fixture**, not a production seat manager or host/physical
device). M2 Step 0 adds only the compile-only probe contract in §12; no
runtime accelerated behavior is implemented. The P1 protocol additions are
lean clipboard/primary selection mediation over existing file descriptors in
§40 and minimal server-side xdg-decoration negotiation in §41.

## 1. Process and ownership model

| Process | Owns | Does not own |
|---|---|---|
| Session authority (`pikes session`) | Wayland display + listener, accepted connections and protocol objects, xdg configure serials and acks, committed scene metadata, snapshot resources (sealed memfds and/or slots in the persistent snapshot arena), outstanding presentation uses, frame callback objects, worker epochs/supervision, per-epoch output establishment and published-generation symlink (`headless-0.frame` → current epoch file), authority-owned synthetic seat/input focus, serials and seat state, reusable send/recv IPC buffers, bounded outbound worker queue with owned descriptors, private `ctl.sock` | Pixel composition, worker output writes (each worker writes only its inherited per-epoch fd), physical input devices |
| Presentation worker (`pikes worker`) | Imported snapshot descriptors (sealed read-only; mapped or read into reusable buffer) or a read-only mapping of the authority arena (mapped once), composition into a persistent reusable frame buffer with incremental damage/occlusion and full-frame oracle fallback, writes only its authority-created epoch output descriptor for visible updates, completion reports for its epoch, reusable send/recv IPC buffers | Client connections, protocol objects, resource release decisions, epochs, output publication |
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
  `HEADLESS-1` at 320×240 scale 1, `xdg_wm_base` version 3 (toplevels,
  popups, positioners, window geometry; §39), `zxdg_decoration_manager_v1`
  version 1 (minimal server-side negotiation, existing border ring only; §41),
  implemented `wl_subcompositor` v1 / `wl_subsurface` v1 (D109; §39), the M1
  synthetic `wl_seat` v5 (keyboard + pointer only; contract in §17), and lean
  selection mediation globals `wl_data_device_manager` v3 and
  `zwp_primary_selection_device_manager_v1` v1 (§40): serial-authorized
  ownership, offer events, and file-descriptor forwarding of source→receiver
  payloads without authority payload storage; privileged
  `zwlr_data_control_manager_v1` v2 + `ext_data_control_manager_v1` v1 are
  advertised only with a non-empty `--trusted-data-control` executable
  allowlist and share the same selection state. Drag-and-drop is **not**
  implemented: `start_drag` is a clean no-op and DnD actions are not
  advertised; no clipboard manager/history/sync exists.
- `wl_compositor`/`wl_shm`/`wl_output` semantics come from Smithay; see
  `docs/upstreams.md` for the inspected commit/buffer/SIGBUS paths.
- **Minimal xdg-shell subset (D105/D109/D110/D111; `xdg_wm_base` v3 global):**
  - On the first `wl_surface.commit` for an xdg toplevel, the authority sends
    `xdg_toplevel.configure(0, 0, [])` and `xdg_surface.configure(serial)`
    with a monotonically increasing nonzero serial. In the opt-in `--wm` mode,
    after a toplevel maps and whenever its tile, tiled-edge set or activation
    changes the authority additionally sends tile-size/activated/tiled-edge
    configures per §21; the initial 0×0 configure and ack serial handling
    above are unchanged. Configure `states` are a native-endian `u32` array on
    the wire: clients binding `xdg_wm_base` v2 receive `5 6 7 8` (tiled
    left/right/top/bottom) for tiled windows, `2` for fullscreen and `4` for
    activated; v1 clients receive only `2`/`4` (tiled states gated by the
    client's bound `xdg_wm_base` version).
  - `xdg_surface.ack_configure(serial)` is accepted; only a matching current
    serial is recorded as acked. The authority does not change behavior on
    missing/mismatched acks in M0.
  `xdg_surface.get_popup` / `xdg_positioner` / `xdg_popup` v2-v3 subset,
    `xdg_surface.set_window_geometry`, and minimal server-side
    `zxdg_decoration_manager_v1` negotiation are supported through the single
    authority surface hierarchy in §39/§41; invalid parents/positioners/geometry/grab serials post the
    normative protocol errors only (never terminate clients for valid popups).
    Popup grab serials are owned per connection/seat/surface and single-use;
    grabbing popups take keyboard focus (see §39).
  - `xdg_toplevel` title/app_id/move/resize/state requests are accepted and
    ignored (fullscreen/tiled handling in §21). Destroying an `xdg_surface`
    while its toplevel role record still exists posts the `xdg_surface`
    `defunct_role_object` error on that xdg_surface (a tested client destroys
    the toplevel first).
  - **Unmap vs destroy lifecycle (D45):** attaching a null buffer
    (`BufferAssignment::Removed`) to a mapped `xdg_toplevel` **unmaps** it:
    presentation/WM-layout removal (remaining windows re-tile deterministically,
    focus falls back with proper keyboard/pointer leave/enter, input routing is
    updated), snapshot retirement under the normal unreferenced-ownership rule,
    and reset of per-mapping configure state (`initial_configure_sent=false`,
    `configured=false`, configured size/active cleared). It **keeps** the
    `wl_surface`/`xdg_surface`/`xdg_toplevel` protocol objects, role,
    `xdg_records`, connection identity, generation history and configure/ack
    serial watermark. Per pinned wayland-protocols 0.32.8 normative xdg-shell
    semantics, a newly-unmapped toplevel returns to its post-`get_toplevel`
    state: the client remaps by committing **without a buffer**, waiting for a
    fresh configure serial (strictly greater than all earlier serials), sending
    `ack_configure`, and only then committing a buffer. A buffer commit before
    that new initial configure is sent/acked raises
    `xdg_surface.unconfigured_buffer` (code 3); serial monotonicity and the
    consumed-ack watermark survive unmap, so old/duplicate acks remain
    `invalid_serial` (code 4). **Destroy** (`xdg_toplevel` destroy, `xdg_surface`
    destroy, `wl_surface` destroy or client disconnect) retires the protocol
    identity, xdg records and generations and releases all associated scene/WM/
    snapshot resources as before; `xdg_toplevel` destroy unmaps the role
    immediately. Roleless and cursor surfaces still release buffers and
    complete callbacks immediately (no scene layer) and are never destroyed by
    a null-buffer commit alone; `wl_subsurface` surfaces follow the hierarchy
    commit/staging contract in §39. In `--wm` mode unmap/remap travels through the
    same atomic D42 `WmTransaction` deferral/coalescing path: a deferred unmap
    holds one bounded pending target (accepted WM state/input/configures stay
    untouched until admission), converges to intended==presented==input-routing,
    and preserves identity for remap on the same connection/objects, including
    after worker replace/restore while unmapped.
- **Commit path:** at `CompositorHandler::commit`, the authority takes the
  committed buffer assignment and frame callbacks from the surface's current
  state:
  - Surfaces holding an active `xdg_toplevel`, `xdg_popup` or `wl_subsurface`
    role in the authority hierarchy enter the flattened committed scene (§39);
    a buffer commit on a roleless surface or cursor surface releases the client
    buffer and completes its callbacks immediately without copying a snapshot
    or creating a scene layer. Synchronized/desynchronized subsurface commits
    use the parent transaction as specified in §39 (atomic parent+children).
  - A new SHM buffer is validated (`ARGB8888`/`XRGB8888`, positive
    dimensions, each ≤ 4096, `row = width*4` checked, stride ≥ row, offset and
    stride*height checked and inside the mapped pool, snapshot ≤ 8 MiB) and
    copied into authority-owned storage: a sealed memfd for the `copy`/`mapped`
    transports, or a page-aligned slot in the persistent snapshot arena for the
    `arena` transport (§3). **All checks occur before pixel copying or snapshot
    allocation.** The row copy uses volatile accesses only; aligned rows use
    8/4-byte volatile word copies and unaligned rows fall back to byte copies
    (still volatile; no Rust reference into client memory is created).
    Row copying semantics, bounds and ownership are unchanged.
  - The client `wl_buffer` is released once the committed contents have been
    copied, regardless of whether the commit was accepted or rejected. A
    release only tells the client it may reuse/overwrite memory; it does not
    make that memory a durable image.
  - An empty commit (no new buffer) completes callbacks; `BufferAssignment::Removed`
    completes callbacks and unmaps a mapped xdg_toplevel (see the unmap/destroy
    lifecycle above: scene/WM entry removed while protocol identity and
    configure/ack tracking are preserved for remap). For roleless surfaces a
    null buffer completes callbacks without destroying the `wl_surface` identity.
    Surface destruction and client disconnect retire the role/surface identity,
    remove the scene entry, retire snapshots when unreferenced, and complete
    pending callbacks per §4.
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
- **No advertised unsupported features:** no `wl_touch` capability (or
  `wl_touch` semantics), no layer-shell popups beyond the §48 `get_popup`
  subset, no damage semantics beyond
  consuming the attribute, no presentation-time, no session-lock beyond the §25
  subset, no DMA-BUF, no SSD titlebars/widget toolkit/decoration framework
  (only the existing compositor border ring with server-side negotiation;
  §41). Clipboard/primary selection mediation is the lean fd-forwarding subset
  in §40 (no history/sync/AI, no DnD, no payload retention). Seat/input is the
  synthetic headless subset in §17 only; the real terminal court is §20.
  Surface hierarchy limits and protocol-error contracts are §39.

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
  referencing the slot was pinned at enqueue/direct-send time or successfully
  sent on the socket (not just the last publication). `WorkerStateEffect` is
  applied at enqueue/direct-send via `apply_worker_state_effect` /
  `complete_direct_send`: `PresentArena`, `HelloArena` and arena `Remove`
  record their `sent_epochs` entry and push their shadow op **before** socket
  transmission succeeds, including while the message is queued for
  backpressure. `note_worker_send` only increments `ipc_messages` and
  `ipc_fds_passed` on the actual socket send; draining a queued message does
  not repeat ownership or shadow bookkeeping, and the direct path still
  passes borrowed fds. Clearing the outbound queue marks reader-epoch metadata
  dirty.
  Historical reader epochs are pruned lazily: `live_reader_epochs()` is the
  current core epoch plus every live `worker.retired` epoch plus every epoch
  referenced by a queued outbound message; `prune_reader_epochs()` retains only
  `prune_reader_epochs()` retains only
  those epochs in snapshots' `sent_epochs` and `arena_retire.reader_epochs`;
  `reader_epochs_dirty` is set on epoch/retired/queue changes and pruning runs
  on epoch failure, retired removal/`flush_arena_retire` and before applying a
  worker state effect, so the steady state pays no scan cost. Status exports
  `reader_epoch_entries` = total `sent_epochs` entries across live snapshots
  plus `reader_epochs` entries in `arena_retire`.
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
  an in-flight use after worker failure/restoration. A descriptor queued for
  backpressure (owned by the bounded outbound queue) remains owned until the
  message is actually sent or the queue is cleared at epoch end; an arena
  message queued for backpressure pins its `sent_epochs` entry and shadow op at
  enqueue (above), so a queued arena reference also keeps its slot quarantined
  until drained/acked or reaped. The worker therefore never receives a
  descriptor for storage the authority is about to release, and the authority
  never reads client storage to reconstruct old state.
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
  `snapshots_created`, `reader_epoch_entries`; for the arena: `arena_bytes`,
  `arena_free_bytes`, `arena_allocations`, `arena_reuses`,
  `arena_retiring_slots`, `arena_quarantine_reclaims`,
  `arena_direct_reclaims` (zero and `arena_bytes=0` when the arena transport
  is not selected); outbound queue counters `outbound_queued` and
  `outbound_peak` (0 when no queue activity). Per-commit copy is
  `width*height*4` bytes; a fixture frame is 76,800 bytes (77,824 bytes as a
  page-rounded arena slot).

## 4. Recovery state machine and evidence

Phases (single authoritative field in the core): `Starting`, `Running`,
`Recovering`, `Degraded`. Lock state is authority-owned and orthogonal to
worker epoch/phase; the M1.4 fail-closed lock state machine and recovery
invariants are specified in §25 (not present at M0).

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
  length/bounds), **invalidates composition history and performs a full
  recomposition (including an empty background)**, writes the output frame for
  the new epoch, and sends `Presented { epoch, seq }` for the restore
  sequence. Incremental damage/occlusion applies only after this full
  restoration frame. The core records `Restoration { seq, watermark }`; the
  core moves to `Running` only on that restore completion, completing
  callbacks only up to the watermark and presenting/reconciling intervening
  commits and removals afterwards (§2, §7). The `restore_pause` worker fault
  pauses deterministically at restore completion.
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
- **Lock and physical-input limits:** M1 adds only authority-owned
  synthetic headless seat focus/serial state (§17), which survives worker
  replacement. M1.4 adds the authority-owned fail-closed `ext-session-lock-v1`
  subset (§25), which also survives worker replacement; there is still no
  physical input device, hotplug, grab, seat manager/logind/libseat/VT
  switching, authentication/PAM UI, or login/session integration. Those
  remain mandatory before any production/login claim.

## 5. Authority ↔ worker IPC contract (`src/ipc.rs`)

- Transport: `SOCK_SEQPACKET` Unix socketpair, one per worker epoch.
- Framing: 64-byte little-endian header + bounded payload ≤ 64 KiB; max 33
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
- Message kinds (M0; IPC version 3 added atomic scene transactions; D45 bumps
  to version 4 with explicit stacking metadata, snapshot identity and
  presentation stats; D103–D105 bumps to version 5 with per-layer border
  width/RGB; D109 bumps to version **6** with per-layer window-geometry source
  origin `src_x/src_y` and destination clip `ClipRect` for popups/subsurfaces):
  - authority → worker: `Hello { epoch, seq, layers }` (+ one sealed fd per
    layer), `Present { epoch, seq, layer }` (+ exactly one snapshot fd),
    `HelloArena { epoch, seq, layers }` (zero fds; each layer carries
    `(offset, len)`), `PresentArena { epoch, seq, layer, offset, len }` (zero
    fds), `Scene { epoch, seq, layers }` (+ one sealed fd per layer, ≤32),
    `SceneArena { epoch, seq, layers }` (zero fds; arena slices),
    `Remove { epoch, seq, surface, generation }`, `Shutdown { epoch }`.
  - worker → authority: `Ready { epoch }`, `Presented { epoch, seq, frame_seq,
    timestamp_ns, stats }`, `Error { epoch, code, detail }`.
  - Geometry/dimension/format fields are validated against checked bounds on
    encode/decode; malformed fields are rejected before state use.
- **Atomic scene messages, explicit order and arena bounds (D45):**
  `Scene`/`SceneArena` replace the worker's complete visible layer map
  atomically (`MAX_LAYERS = 32`, payload ≤ 64 KiB; `Scene` carries exactly one
  descriptor per layer, `SceneArena` zero). **Layer order contract:** IPC
  `Scene`/`SceneArena`/`Hello`/`HelloArena` layer vectors are the authority's
  explicit stacking order, lowest (bottom) to highest (top). Each `LayerMeta`
  carries `snapshot: SnapshotId` and `stack: u32`; for scene/hello vectors
  `stack` must equal the vector index (validated by encode and decode), and a
  single `Present`/`PresentArena` carries the layer's target `stack` index so
  the worker inserts/keeps it at the authority's position rather than sorting by
  `SurfaceKey`. The authority sources unmanaged order from the documented
  deterministic ascending-`SurfaceKey` convention and WM order from stable WM
  window order (which may be arbitrary/opposite to surface ids and changes with
  swap/move/workspace). The worker stores layers in an ordered `Vec` (never a
  `BTreeMap` keyed by `SurfaceKey`) and uses that order for composition, damage
  bounds and occlusion/hit-test semantics; `Hello` restoration preserves the
  same explicit order. Any validation/import failure fails the epoch without
  publishing a partial/mixed frame.
  **Wire sizes (IPC version 6; old version-5 frames rejected):**
  `LAYER_RECORD_LEN = 96` (`surface` connection+id, `snapshot` id, generation,
  width/height, tile_width/tile_height, x/y, format, stack, border width + RGB,
  `src_x/src_y`, clip x/y/width/height),
  `ARENA_LAYER_RECORD_LEN = 112` (+ offset/len), `PRESENT_PAYLOAD_LEN = 72`,
  `PRESENT_ARENA_PAYLOAD_LEN = 88`, `PRESENTED_PAYLOAD_LEN = 16` (composed
  pixels, reused layers, full/damage/skipped flags, zero reserved). Layer
  validation bounds `|src_x|/|src_y| <= MAX_SURFACE_DIM`, clip width/height ≤
  `MAX_SURFACE_DIM` and `|clip.x|/|clip.y| <= 4*MAX_SURFACE_DIM`; the flattened
  authority order is rendered identically by software, GL and nested workers
  (source offset maps buffer pixel `(src_x,src_y)` to the tile origin; visible
  content is `tile ∩ source ∩ clip ∩ output`; solid borders remain around the
  logical window rectangle).
  **Snapshot reuse and damage recomposition (D45):** worker layer identity is
  `(surface, snapshot id, generation, geometry/tile/format)` ignoring `stack`,
  which is tracked by the ordered vector. On `Scene`/`SceneArena`/`Hello` an
  unchanged layer keeps its prior import and drops/ignores the incoming
  descriptor (copy/mapped) without reading pixels; arena reuse additionally
  requires the same `(offset, len)` and still validates the incoming slice.
  The authority still includes unchanged layers in the complete `Scene`/`Hello`
  message, so existing arena slot retirement/quarantine, `sent_epochs`,
  `WorkerSceneShadow` and superseding-ack rules are unchanged and no slot can be
  reclaimed while the worker holds it. When the composed order is unchanged,
  the old/new layer sets match, and only content/geometry changed, the worker
  recomposes only the clipped union of old/new rects of changed/added/removed
  layers (with the safe opaque-XRGB occlusion skip); the same rule applies to
  `Present`/`PresentArena` damage. Ordering/membership changes, uninitialized
  history or `Hello` take the full-recompose path. Identical scenes or fully
  occluded/offscreen updates skip composition and output publication entirely
  while still acknowledging `seq`/completing callbacks. `Presented.stats`
  reports bounded scalars (`composed_pixels`, `reused_layers`, full/damage/
  skipped path flags); stale/duplicate/unknown completions do not update them.
  Status exposes cumulative `worker_full_recomposes`, `worker_damage_recomposes`,
  `worker_skipped_composes`, `worker_reused_layers`, `worker_composed_pixels` and
  last-frame `worker_last_reused_layers`/`worker_last_composed_pixels`.
  Layer metadata carries source `width`/`height` plus destination
  `tile_width`/`tile_height` (both >0 and ≤ 4096; unmanaged mode sets tile =
  source). For each arena slice, `len` must equal the layer's exact pixel length
  (`width*height*4`, ≤ 8 MiB), `offset` must be a multiple of
  `ARENA_PAGE = 4096`, `offset + len` must not overflow and must be ≤
  `MAX_ARENA_BYTES` (64 MiB). Arena messages must carry exactly zero
  descriptors; any passed descriptor is rejected and closed.
- **Bounded outbound queue and backpressure (new in `aa95d77`):**
  authority→worker sends are nonblocking. On `WouldBlock` the message and its
  owned descriptors are appended to a FIFO bounded by
  `MAX_OUTBOUND_WORKER_MESSAGES = 256`; `WouldBlock` is backpressure, never a
  protocol failure, and does not restart the epoch. Arena ownership and shadow
  effects (`sent_epochs` pinning, `worker.shadow` ops) are applied at
  enqueue/direct-send time via `apply_worker_state_effect` /
  `complete_direct_send`, before socket transmission succeeds; `note_worker_send`
  only increments `ipc_messages`/`ipc_fds_passed` when the socket send actually
  succeeds, so draining a queued message does not repeat ownership or shadow
  bookkeeping. Clearing the queue marks reader-epoch metadata dirty and epoch
  failure/retirement clears the shadow. The normal immediate path still uses
  borrowed fds with no extra dup/clone per frame; only a queued copy/mapped
  `Present`/`Hello` clones descriptors to owned fds. The authority drains the
  queue at the top and bottom of its event loop and polls `POLLOUT` whenever
  the queue is non-empty; the queue is cleared on epoch retirement/failure and
  cleanup; capacity exhaustion records an error and rejects rather than
  growing without bound. Real send errors (other than `WouldBlock`) still fail
  the epoch as protocol failures. Status exposes `outbound_queued` (current
  queue length) and `outbound_peak` (maximum observed length). The worker
  stall/progress deadline is unchanged (`worker_stall_ms` default 500 ms), and
  the worker send/recv would-block deadline remains 2 s. The lab sysctl
  `net.unix.max_dgram_qlen=10` fills a paused worker's receive queue around
  the 11th authority send; the queue keeps the epoch alive until the worker
  resumes or the stall deadline fires.
- The authority sends `Present`/`Remove`/`Hello` with bounded sequence
  numbers; worker send/receive loops have a 2-second deadline on would-block
  send/receive stalls and exit with an error (which triggers worker failure
  handling). A permanently paused worker is bounded by the authority's
  unchanged stall/progress deadline, so a wedged worker cannot indefinitely
  backpressure the authority's input/control/Wayland paths. A worker that
  violates the IPC contract is treated as a failed worker for its epoch;
  descriptors are closed with the socket (or with the cleared outbound queue
  at epoch end). The authority processes at most one queued worker message per
  level-triggered `poll` wakeup (`drain_current_worker`); any further queued
  message (for example fault-injected duplicate/stale completions) leaves the
  socket readable and is processed on the next event-loop iteration. No
  message is dropped, ordering is preserved, and epoch/sequence validation is
  unchanged; this avoids a second nonblocking receive that returned `EAGAIN`
  on every steady-state frame.
- `ipc_messages`/`ipc_fds_passed` in status count authority→worker sends and
  fds passed. One healthy unmanaged frame with one layer transfers: `Present`
  (+1 fd) and receives `Presented` (0 fds). A WM visible commit or layout
  transaction transfers one `Scene` (one fd per visible layer) or
  `SceneArena` (zero fds) and one `Presented` acknowledgement.

## 6. Control socket contract (`src/ctl.rs`, `ctl.sock`)

- Private `ctl.sock` inside the private 0700 runtime directory.
- Line commands: production `status`, `journal`, `omarchy-state`,
  `omarchy-workspace N`, `omarchy-focus next|prev`,
  `lock-takeover-challenge`, `lock-takeover-authorize NONCE`,
  `restart-presenter` (explicit restart only after intentional presenter close),
  `quit`; lab-only
  (compiled only with the non-default `lab-hooks` feature) `arm-fault NAME|none`,
  `arm-output-fault STAGE[:COUNT|always]`, `release-fault`,
  `synthetic-key KEYCODE pressed|released`,
  `synthetic-modifiers DEPRESSED LATCHED LOCKED GROUP`,
  `synthetic-pointer-move X Y`,
  `synthetic-pointer-button BUTTON pressed|released`,
  `synthetic-pointer-axis AXIS VALUE`, `test-presenter-fail SPEC|none`.
  Responses are `ok...` or `err ...`. `status` is `ok\nkey=value...end\n`;
  `journal` is the bounded structured snapshot in §18. In a production build
  the lab-only commands are compiled out entirely and return
  `err unknown command`; the hook strings are absent from the binary (§29).
  The `synthetic-*` commands are lab injection hooks (no host input devices
  or `/dev/input`); see §17 for bounds and semantics and §29 for gating.
- **Nonblocking bounded control handling:** accepted `ctl.sock` connections
  are set nonblocking and served incrementally from the authority event loop
  with `poll` (bounded pending list `MAX_CONTROL_CONNECTIONS = 8`, read line
  cap `MAX_CONTROL_LINE_BYTES = 512`, response cap
  `MAX_CONTROL_RESPONSE_BYTES = 32 KiB`). A connection that sends a partial
  line, a stalled reader that never drains a response, or an oversized line
  cannot block Wayland/input dispatch or presentation; an oversized line is
  rejected with `err control line too long` without execution and excess
  pending connections are dropped. Responses larger than the cap become
  `err response too large`.
- **Control-plane per-iteration budget and deadlines:** each event-loop
  iteration accepts at most `MAX_CONTROL_ACCEPTS_PER_ITERATION = 4` new control
  connections, services at most
  `MAX_CONTROL_SERVICE_CONNECTIONS_PER_ITERATION = 4` connections round-robin
  (unserviced connections get priority next iteration), performs at most
  `MAX_CONTROL_READ_CALLS_PER_CONNECTION = 4` read calls per service and writes
  at most `MAX_CONTROL_WRITE_BYTES_PER_ITERATION = 16 KiB` of response bytes in
  aggregate; excess work resumes on the next iteration and `poll` wakes on
  pending connection readability/writability or the earliest deadline. Every
  accepted connection has a monotonic authority deadline
  `min(last_progress + CONTROL_IDLE_TIMEOUT (1000 ms), accepted_at +
  CONTROL_MAX_LIFETIME (5000 ms))`; `process_timers` closes at most
  `MAX_CONTROL_REAPS_PER_ITERATION = 2` expired connections per iteration,
  freeing their slots (idle accepted sockets and partial-line readers cannot
  permanently occupy all 8 slots). Status exposes `control_pending`,
  `control_accepted` and `control_reaped`.
- `arm-fault` accepts only the compiled fault-name list (including
  `restore_pause`); it applies to the next spawned worker and is consumed on
  spawn. A fired one-shot worker fault consumes its name (`take_triggered_name`)
  so later frames from the same worker do not replay duplicate/stale completion
  injection; unknown names are rejected.
- `arm-output-fault STAGE[:COUNT|always]` is a test-only hook mirroring the
  session's `--fault-output-rotate` CLI: `STAGE` is `create`, `invalidate` or
  `publish`; omitted count defaults to 1; `always` means unlimited; a count must
  be positive. It arms one deterministic output-establishment failure for the
  next epoch rotation without changing production rotation or the real 25 ms
  second-attempt backoff. Invalid stage/count returns `err ...`.
- Status keys added with the M1 synthetic seat: `keyboard_focus`,
  `pointer_focus` (`<connection>:<surface>` or `-`), `pointer_inside` (0|1,
  pointer inside output bounds without exposing coordinates), `modifiers_active`
  (0|1, no raw modifier mask), `keys_down` (aggregate held key count),
  `pointer_buttons`, `input_serial_next`, `seat_objects`,
  `seat_keyboard_objects`, `seat_pointer_objects`, `synthetic_input_events`,
  `synthetic_input_ignored`, `synthetic_input_rejected`; journal counters
  `journal_capacity`, `journal_total`, `journal_stored`, `journal_dropped`.
- Status keys added with the correctness/performance batches:
  `output_epoch`, `output_failures`, `workers_spawned`, `spawn_refusals`,
  `restoring`, `restore_watermark`, `pending_restore_commits`, `pending_removes`,
  `arena_bytes`, `arena_free_bytes`, `arena_allocations`, `arena_reuses`,
  `arena_retiring_slots` (slots quarantined until every reader epoch
  acknowledges a superseding operation or its worker is reaped),
  `arena_quarantine_reclaims`, `arena_direct_reclaims`, `reader_epoch_entries`
  (total live historical reader-epoch entries), `outbound_queued`,
  `outbound_peak`; plus existing `output_path`, `ipc_messages`,
  `ipc_fds_passed`, `presented_seq`, `duplicates_ignored`, `stale_rejected`,
  snapshot/supervision counters.
- This socket is trusted-local harness control, not a public API and not a
  sandbox boundary against same-UID processes in the same runtime dir; it
  does not accept shell/Lua or arbitrary commands.
- **Optional neutral input-source IPC (`--input-source`, `input.sock`):**
  separate from `ctl.sock`, bound only when the authority is started with
  `--input-source` in the same private 0700 runtime dir as a 0600 socket; one
  active trusted source, replaceable only after broker identity and the bounded
  `hello` handshake succeed (§26/§29; default fail-closed without
  `--trusted-input-source PATH`). It accepts bounded normalized lines (`hello`,
  `key`, `modifiers`, `keymap <total> <offset> <hex>`, `pointer-move`, `pointer-button`,
  `pointer-axis`) and never opens device nodes; see §26 for the protocol,
  bounds, capability checks, keymap staging, held-state release and lock
  isolation. Status keys: `input_source_enabled`, `input_source_connected`,
  `input_source_name`, `input_source_caps`, `input_source_accepted`,
  `input_source_events`, `input_source_rejected`, `input_source_disconnects`,
  `input_source_policy` (`none|configured`), `input_source_trusted_sources`,
  `input_source_pending`, `input_source_token_epoch` (current worker-epoch
  single-use token generation or 0), `input_source_epoch` (attached connection
  epoch or 0), `input_source_epoch_fenced`, `input_source_token_rejected`, plus
  bounded keymap diagnostics `keymap_generation`, `keymap_installs`,
  `keymap_rejected`, `keymap_last_error` (static label or `-`). Status never
  exposes the token, keycodes, keysyms, keymap contents, raw modifier masks or
  pointer coordinates; nested input ownership is fenced per worker epoch.
  Presentation status keys: `presenter_closed` (intentional close without
  recovery), `presentation_accepted` (authoritative scene transaction
  committed), `presentation_worker_confirmed` (worker completed submission),
  `presentation_parent_acknowledged` (parent frame callback or buffer release
  received), `presentation_parent_presentation_confirmed=0` (unavailable:
  no parent presentation-feedback protocol is bound),
  `presentation_physical_presentation_confirmed=0` (unavailable on software,
  nested and synthetic guest paths) and `presentation_confirmation_level`
  (`unavailable|accepted|worker_confirmed|parent_acknowledged`; the stronger
  `parent_presentation_confirmed`/`physical_presentation_confirmed` are never
  emitted in this checkout).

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
  for tests: `--fault-output-rotate create|invalidate|publish[:COUNT|always]`
  at startup or the test-only control command `arm-output-fault
  STAGE[:COUNT|always]`; production rotation and the 25 ms second-attempt
  backoff are unchanged.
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
  for a new epoch. The worker, in-process benchmark presenter and direct control
  use a stateful `FrameWriterState` for the sole writer of a fixed-geometry
  file: it validates geometry, file length and the currently published slot
  once at construction, then alternates slots and writes only the pixel slot
  and the checksummed header (no per-frame `fstat`/header `pread`). The
  stateless `write_frame` path remains for compatibility and tests; the two
  must not be mixed on one live file. Both paths use the same slot-alternation,
  checksum and reader-retry semantics.
- Deterministic regression tests (`src/output.rs` unit tests): a writer hook
  pauses after pixel write but before header publication and asserts a
  concurrent reader still sees the whole previous frame; a reader hook lets a
  writer publish mid-read and asserts retry returns the new whole frame;
  corrupted checksum/out-of-range slot are rejected; geometry/pixel-length/
  reserved `seq=0` writes and geometry mismatches are rejected. Cross-epoch
  ownership is covered by
  `tests/integration.rs::retired_worker_cannot_corrupt_published_output`.
- Composition (software worker, `src/backend/software.rs`): fill background
  `[0x20,0x18,0x10,0xFF]`; draw scene layers in the **authority's explicit
  stacking order** (IPC layer vector order, bottom to top; D45). For the
  unmanaged mode the authority convention remains deterministic ascending
  `SurfaceKey` (connection, then surface) as documented for D32; `--wm` order is
  stable WM window order, which may be opposite to surface ids and changes with
  swap/move. Worker composition, occlusion, damage bounds and the in-process
  control all iterate the ordered layer vector, never a `SurfaceKey` map.
  Clipping to output; XRGB copies RGB and sets alpha 255; ARGB with alpha 0
  skips, alpha 255 copies, otherwise premultiplied blend
  `src + dst*(255-a)/255` rounded with `+127`. Malformed layer buffers
  (wrong length/zero dims) are ignored. The worker and benchmark-only
  in-process control keep a persistent `FrameComposer` buffer. The full-frame
  path (`full()`) delegates to the unchanged oracle
  `compose_views_into`/`compose_views`. The incremental path (`damage()`)
  clips the damage rect to the output, clears background only inside that
  rect (skipping the background entirely when a valid opaque XRGB layer covers
  the whole clipped region, since its pixels overwrite the background), then
  composites all layers clipped to the rect; opaque XRGB rows use a masked
  row-copy fast path (`u128`/`u32` word lanes, forcing the output alpha byte to
  `0xFF` in the same pass) and background fill uses 16/4-byte chunks. The
  full-frame oracle uses the same masked XRGB row path and background fill;
  ARGB blending and malformed-layer rejection are unchanged. Damage is the
  union of the old and new layer rectangles clipped to the output on
  `Present`/`PresentArena` and `Scene`/`SceneArena` content/geometry updates
  when ordering/membership are unchanged, and the old rectangle on `Remove`.
  `Scene` ordering/membership changes (add/remove/reorder) and `Hello` take the
  full-recompose path; identical/fully-occluded/offscreen updates skip
  composition and output publication while still acknowledging completion.
  Unchanged layers (same surface, snapshot id, generation, geometry/tile and
  format) reuse their prior worker import instead of re-reading the descriptor;
  arena reuse also requires the same `(offset, len)` and never bypasses
  authority slot ownership/quarantine.
- **Damage, occlusion and output publication semantics:** an update with empty
  damage, or whose clipped damage is fully covered by a higher valid opaque
  `Xrgb8888` layer (exact pixel length, non-empty rect containing the damaged
  rect; ARGB and malformed layers are never assumed opaque), skips composition
  **and** output write. It still updates the worker's layer map and still
  sends `Presented` completion (with `skipped_compose` stats), and the authority
  still completes the client's callback and releases the buffer normally
  (callbacks/releases occur exactly once; connection IDs and layer state are
  preserved). The published output header `seq` and pixels remain unchanged for
  a fully occluded update, so readers continue to observe the previous frame;
  there is no phantom frame. `Remove` always sends completion, and only writes
  when the removal rect is visible. Output publication remains full-frame for
  every visible update; only composition of the damage region is incremental;
  no partial output publication exists.
- **Full recomposition boundaries:** the first frame, `Hello`, `HelloArena`
  (new worker/epoch recovery), and any uninitialized or invalidated composer
  force a full recomposition including the empty background; `damage()` also
  falls back to `full()` when history is invalidated. Incremental composition
  applies only after a valid full frame in the same worker epoch.
- **Monolithic/direct parity:** the benchmark-only monolithic control uses the
  same `FrameComposer`, damage union/clipping and occlusion rule, and skips
  output publication and frame-sequence increment for fully occluded updates
  (fixed in `aa95d77` to match the worker). The direct benchmark control
  renders a full first frame then per-frame damage and asserts the final
  incremental buffer equals the full-frame oracle.

## 8. Memory/resource bounds (current actual limits)

| Bound | Value | Enforcement point |
|---|---|---|
| Output | 320×240 fixed | core constants |
| Surface dimension | ≤ 4096 per axis | snapshot validation + `Layer::validate` |
| Snapshot bytes (per snapshot) | ≤ 8 MiB (checked before allocation/copy) | snapshot validation |
| Aggregate live snapshot bytes | ≤ 64 MiB default, configurable `--snapshot-budget-bytes` (checked before allocation/copy, conservative no-release-credit) | commit preflight in authority |
| Layers (scene surfaces) | ≤ 32 | core reduce |
| In-flight commits (Running) | ≤ 64 | core reduce; rejection allowed under backpressure |
| Pending callbacks | ≤ 128 | core reduce |
| IPC payload | ≤ 64 KiB; ≤ 33 fds; header 64 bytes | ipc encode/decode |
| Reusable IPC buffers | one send + one receive buffer per process (plus one retired-drain receive buffer on the authority), each bounded ≤ 64 KiB | authority/worker IPC loops |
| Authority outbound worker queue | FIFO, ≤ `MAX_OUTBOUND_WORKER_MESSAGES = 256` messages, owned descriptors held until sent or epoch cleanup; arena `sent_epochs`/shadow effects pinned at enqueue; transmission counters only on actual send; capacity exhaustion rejects with an error; never treated as backpressure failure | session `enqueue_worker_message` / `drain_worker_outbound` |
| Historical reader-epoch metadata | Current epoch plus live retired and queued-message epochs only; pruned lazily when `reader_epochs_dirty`; `reader_epoch_entries` counts retained entries | session `live_reader_epochs` / `prune_reader_epochs` |
| Arena reuse diagnostic | One `bool` per 4096-byte arena page (≤ 16,384 pages at 64 MiB), diagnostic only; allocation order/lifetime unchanged | `SlotAllocator::ever_used` |
| Persistent composition buffer | one 320×240×4 = 307,200 B frame buffer per worker (and per in-process benchmark control) | `FrameComposer` |
| Snapshot arena capacity | page-rounded `snapshot_budget_bytes`, capped at `MAX_ARENA_BYTES = 64 MiB`; fixed, non-growing | `arena_capacity` / `AuthorityArena::create` |
| Arena slot | page-rounded snapshot bytes (fixture 76,800 B → 77,824 B slot), page-aligned offset, within arena; allocation failure rejects commit | allocator + IPC `validate_arena_slice` |
| Arena seals | `F_SEAL_SHRINK` + `F_SEAL_GROW` only; `F_SEAL_WRITE` intentionally omitted; published-slot immutability enforced by explicit retirement/shadow/quarantine | `src/arena.rs` + session retirement and shadow state |
| Restart attempts | 4, then `Degraded` | core reducer |
| Worker stall deadline | 500 ms default (`--worker-stall-ms`) | authority timers |
| Retired stalled worker grace | 3000 ms default (`--worker-retire-grace-ms`) | authority timers |
| Worker send/recv would-block deadline | 2 s | worker IPC helpers |
| Worker queue/ring 4 MiB / 256 msgs | **NOT IMPLEMENTED as a shared-memory ring**; authority→worker backpressure is now a bounded 256-message owned-descriptor FIFO, while worker receive/SHM copy stays bounded indirectly by the counters above and the unchanged stall deadline | — |
| Synthetic seat keyboard/pointer objects | ≤ 16 keyboard + pointer objects per connection (combined per kind); excess returns a `wl_seat` protocol error | `src/session/wayland.rs` seat dispatch |
| Synthetic input state | ≤ 32 keys down, ≤ 16 pointer buttons down, keycode ≤ `0x3ff`, button ≤ `0xffff`, pointer coordinates within `[-4096, 4096]`, axis value finite and `|value| ≤ 4096`, mapped input toplevels ≤ 32 (matches `MAX_LAYERS`) | `src/core/input.rs` |
| Synthetic injection arguments | control line bounded to 512 bytes (`ctl.sock` handler); malformed/out-of-range commands rejected and counted | `src/session/mod.rs` control + §17 |
| Control-plane execution bounds | ≤ 8 pending connections, ≤ 512-byte line, ≤ 32 KiB response; per iteration ≤ 4 accepts, ≤ 4 serviced connections (round-robin), ≤ 4 read calls/connection, ≤ 16 KiB response writes, ≤ 2 deadline reaps; connection deadline 1000 ms idle / 5000 ms lifetime | `src/session/mod.rs` `handle_control` / `service_control` / `reap_expired_control` |

Remaining gap: the aggregate snapshot byte budget is enforced conservatively
at commit time, and there is still no shared-memory IPC ring or IPC ring byte
budget. The authority→worker outbound FIFO (256 messages, owned descriptors)
bounds backpressure without blocking input or failing the epoch, but it does
not replace a ring. Synchronous SHM snapshot copying happens inside Wayland
dispatch within the per-surface and aggregate budgets. The arena path removes
per-frame memfd creation, sealing, fd transfer and remapping, but its
published-slot immutability depends on the explicit
retirement/shadow/quarantine state machine rather than `F_SEAL_WRITE`.
Stress measurements are still required before increasing protocol scope.

## 8.1 Benchmark-only in-process presenter (not a session mode)

`session --bench-in-process-presenter` (equivalently
`SessionConfig.in_process_presenter`) is a lab-benchmark control used only by
`tests/bench.rs` to provide an equivalent monolithic Wayland baseline. It
keeps the same authority protocol handlers, snapshot validation/copy,
aggregate budget, scene/reducer, callbacks and output writer, but stores
snapshots in memory (`SnapshotStorage::Memory`), composes from them directly
into a persistent `FrameComposer` buffer with the same damage/occlusion rules
as the worker (including skipping output publication and frame-sequence
increment for fully occluded updates, matching `aa95d77`, and mirroring the
D45 ordered-layer model, unchanged-layer reuse, clipped damage recomposition,
skip decisions and cumulative `PresentedStats` counters for
`Hello`/`Scene`/`Present`/`Remove`), and never spawns a worker, creates memfds
or passes fds. With `--wm` it is also the equivalent monolithic control for
the multi-window WM/transaction benchmark court (§24): same real Wayland
clients, WM tiling/focus/workspace/configures, atomic `WmTransaction`/`Scene`
reducer and snapshot copies, with composition/output in-process instead of a
worker. The benchmark exercises five release
paths: direct loop, equivalent monolithic Wayland baseline, split `copy`,
split `mapped` (ablation), and split `arena`; the direct control uses a full
first frame then per-frame damage and asserts oracle equality. Transports are
selectable with `--snapshot-transport copy|mapped|arena` (worker
`--import-transport` and `--arena-fd`): `copy` (default; copy rows to a Vec,
write the memfd, worker reads into a reusable Vec), `mapped` (direct mapped
memfd copy plus read-only worker mappings), and `arena` (persistent authority
arena, one copy into a page-aligned slot, worker mapped once, `(offset, len)`
slices, zero per-frame memfd/mapping/fd). Mapped is measured slower at the
76.8 KiB fixture; copy remains the default. Benchmark assertions require arena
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
| `src` unit tests (78) | Pure reducer transitions: commit/present/callback once, snapshot restore/new-commit release, remove surface release, stale epoch rejection, crash-loop degrade; restoration watermark (intervening commit queued and not completed by restored frame), remove reconciliation during restore, fresh `Hello` supersession; seeded property test (32 seeds × 400 random events) checking snapshot release only when unreferenced, no double release callback, in-flight/pending model equality, stale rejection without effects and bounds; bounded deterministic decoder fuzz (≤20,000 iterations / 250 ms) over mutated corpus frames and random bytes asserting no panic, fd-count enforcement and round-trip of accepted frames; IPC framing/fd-count rejection and `arena_messages_roundtrip_and_validate_slices`; arena unit tests (page-rounded capped capacity, allocator alignment/coalescing/exhaustion, authority copy + worker read-only slice, rejection of unsealed arena); session unit tests `arena_slot_retirement_requires_superseding_ack_or_reaped_worker` (worker scene shadow ops, superseding-ack/reap rules, never-sent immediate free, stale/duplicate acks, shadow clear), `reader_epoch_pruning_keeps_current_retired_and_queued_epochs`, and `queued_arena_message_pins_slot_until_drained_acked_or_reaped` (enqueue-time pin, drain without duplicate bookkeeping, ack/reap release); 5 output tests (roundtrip/invalidate, deterministic writer-hook and reader-hook torn-frame race regressions, checksum/slot rejection, geometry/pixel-length rejection); software compose tests including the 5 new damage tests: `rect_helpers_cover_union_intersect_clip_contains_empty`, `occlusion_requires_higher_valid_opaque_xrgb_covering_damage`, `incremental_damage_matches_full_oracle_across_scene_sequence`, `xrgb_row_copy_forces_output_alpha_ff`, `removal_clears_background_only_inside_damage_rect`; 4 pure M1 input tests (`keyboard_focus_follows_mapping_order_and_falls_back`, `pointer_hit_test_is_topmost_bounded_and_geometry_aware`, `keys_buttons_modifiers_are_bounded_and_require_focus`, `serials_are_nonzero_and_increasing`) | Coverage-guided fuzzing, real protocol connections |
| `tests/app_protocol.rs` (10) | Minimal data-device manager v3/compositor/seat minimums; self-contained expanded basic-US keymap validated by `xkbcli compile-keymap`; non-toplevel/roleless commit guard (buffer release/callback completion, no scene layer, null buffer preserves identity); raw non-auto-acking xdg-shell configure/ack matrix: unacked initial buffer commit (`unconfigured_buffer` code 3), ack-then-commit, never-sent/zero/duplicate/stale acks (`invalid_serial` code 4), multiple-configures older/latest ack consumption, destroy-before-ack cleanup; **D45 unmap/remap**: null-buffer unmap keeps `wl_surface`/`xdg_surface`/`xdg_toplevel` alive and releases the snapshot, bufferless remap initial commit gets a fresh higher configure serial, remap buffer commit before that ack raises `unconfigured_buffer`, consumed-ack watermark survives unmap (`invalid_serial`), and destroy-after-remap plus a fresh surface on the same connection succeed | Foot/real-app unmap scenario, popups/subsurfaces, broad protocol conformance |
| `tests/wm.rs` (12) | Opt-in minimal tiling/focus/workspaces/configures/exact solid oracles/pointer hit-testing/recovery plus D42 saturation/restoration/disconnect/hidden-animation and consumed-key fixes; **D45**: unmap/remap same objects (identity/connection preserved, bufferless initial configure/ack required, re-tile/focus fallback/leave/enter/configures exact, callbacks/releases legal); hidden-workspace unmap (no scene generation/output change, snapshot released) then remap after switch and worker replacement; unmap/remap under 64 in-flight saturation (deferred atomic unmap, remap handshake, rejected remap buffer commit, convergence to intended==presented==input-routing, no stale layers/zombie focus); single-window update reuses unchanged layer and damages only the 160×240 tile (`worker_reused_layers=1`, `worker_last_composed_pixels=38400`, full-recompose counter unchanged), reorder/swap takes full recompose (`76800`) for both copy and arena | Broad WM/Hyprland semantics, overlapping tiled windows, physical/GPU presentation |
| `tests/session_lock.rs` (9) | M1.4 default-suite fail-closed ext-session-lock protocol/state court (no real apps): lock flow/configure/ack/commit/update, secure-blank-while-engaging, `locked` only after committed per-output surface + worker ack, exact lock pixels, hidden ordinary commit callbacks/releases and exact unlock restore; 7-case protocol error matrix (commit-before-ack, null buffer, dimensions mismatch, invalid serial, duplicate output, role, already-constructed) all fail closed with no `locked`; second-lock `finished`; `invalid_unlock`/`invalid_destroy`; lock-surface destroy-to-blank fallback still unlocks; input isolation (ordinary leave/no events, lock-only keys/modifiers/pointer/button/axis, WM shortcut not consumed, D34 held release and clean unlock enter, focus/pointer restore); WM+layer/panel precedence with retained tiled/layer scene and focus; worker fence with paused old epoch, stale completion rejection and exact restore; client loss after/before locked (permanent fail-closed, retained lock or blank, second lock rejected, worker recovery, no reconnect, FD/RSS bounds) | Physical input/seat manager, auth/PAM UI, multi-output, GPU/physical presentation |
| `tests/input.rs` (7) | Executable M1 synthetic seat/input court with a real `wl_seat` v5 client: seat capabilities (pointer+keyboard, no touch), synthetic seat name, `XKB_V1` keymap memfd contents/NUL/size, `repeat_info`, keyboard enter+modifiers on mapped xdg_toplevel, synthetic key press/release/modifiers with nonzero increasing serials, duplicate/invalid injection handling, pointer enter/motion/button/axis/frame and leave-outside, focus move with leave-before-enter on a second client and fallback on toplevel destruction, client disconnect cleanup of focus and seat objects; focus/seat state and synthetic input survive a held `before_ready_pause` worker replacement with restored frame A over the same connection and frame B afterwards; synthetic injection stays bounded and reaches the original client while a `recv_pause` worker is stalled and across SIGKILL/recovery | Physical input devices, evdev/libinput, hotplug, touch, full XKB layout database, key repeat timing, cursor rendering, nested/physical presentation, and lock-state behavior (covered by `tests/session_lock.rs`/§25) |
| `tests/journal.rs` (4) | Bounded redacted journal: closed record schema and snapshot shape, ring bounds/overwrite/dropped accounting across repeated recoveries, FD/RSS stability, redaction of client title/app-id, distinctive synthetic keycodes/buttons/pointer coordinates and SHM pixels (strict ASCII numeric schema; no strings), sequence/generation ordering, recovery/duplicate/stale/fault/output/budget event kinds and fields, nonblocking `ctl.sock` behavior with partial/stalled readers and oversized/hostile lines, bounded snapshot/response size | Diagnostic process/diagnostic IPC, model proposals/action enum validation, disk sink, physical/production claims, GPU/DRM behavior |
| `tests/authority_boundary.rs` (8, always-on) | `authority_modules_reference_no_renderer_or_drm_types` scans `src/core`, `src/session`, `src/ipc.rs`, `src/output.rs` and `src/ctl.rs` for forbidden renderer/DRM/EGL/GBM/seat tokens; gating tests verify the exact non-default cfg gate and `src/backend` location for `accelerated_probe`, `accelerated_gl`, `drm_probe`, `drm_court`/`drm_court_worker`, `drm_smithay_seam` and `egl_probe`, plus that no other `src` file references the gated module (the seam module is excluded from the `drm_probe`/`drm_court` reference loops because it imports their guest helpers) | Full type-system isolation (token scan is a heuristic; the non-default feature gate is the compile boundary) |
| `tests/integration.rs` (22) | Real SHM client connection survives worker kills at running/recv/after-import/before-completion/after-completion/startup; frame A restored after uncommitted client overwrite; frame B over same connection; callback/release legality; second client progress while first stalled; disconnect during recovery; duplicate/stale epoch/stale seq/superseded worker completion rejection; crash loop degrades bounded; retired worker resumed after replacement cannot corrupt published output; mapped snapshot transport recovers after worker kill; output rotation failure blocks spawn until a fresh generation is established; persistent rotation failure degrades without spawning on stale output; commit during restoration is presented after watermark callbacks; surface destroy during restore is reconciled; arena transport recovers and reuses slots (200,704 B arena, two 77,824 B slots, 60 frames, zero fds), recovers at submission boundaries, and quarantines a slot until the restoration `Hello` is acknowledged while restored frame A remains visible; adversarial multi-client slot reuse waits for superseding ack (5-slot arena, two clients, paused worker: `snapshots=3`, `retiring=2`, `free=8192`, output frame 2 then 4, post-destroy 5, IDs unchanged); retired worker pins slots across epochs until reaped (retired epoch 2 blocks S1 slot after epoch 3 replacement through pressure commits, stale completion rejected, slot freed and free space recovers after reap); occluded update preserves output and completion then removal reveals (copy and arena); worker recovery full-recomposes occluded scene then incremental damage (copy and arena); persistent arena snapshot reader epochs stay bounded across 24 recoveries (`reader_epoch_entries <= 2`); one-shot completion fault (`before_completion_duplicate`) does not repeat on later frames | Second output/scanout/GPU, lock/input, reconnect-free other toolkits |
| `tests/hostile.rs` (8) | Oversized dims & 64 MiB per-snapshot over-budget buffer rejected without copy; aggregate live-snapshot budget (160,000 B test config) rejects third 76,800 B snapshot before copy/allocation, frees on disconnect and accepts replacement; truncated pool SIGBUS contained; malformed stride/unsupported format disconnect only offender; xdg role errors (`xdg_surface.defunct_role_object` for early destroy, explicit unsupported-popup rejection) hit only the offending connection; commit while worker unavailable restored; surface destroy during recovery retires snapshot and new surface works on same connection | Arbitrary malformed binary protocol/fuzz coverage |
| `tests/faults.rs` (1, 101 seeded recoveries × copy and arena) | Repeated worker kills across boundaries with one persistent client: connection id accepted once/active, pixel/epoch/PID oracle, callbacks once, no stale/duplicates, FD constant, RSS bounded post-warmup; detection vs kill→verified timings; arena transport asserts zero per-frame fds, `arena_retiring_slots=0`, and bounded `reader_epoch_entries <= 2` after verified recovery | All interleavings, physical presentation, GPU fences |
| `tests/faults_extended.rs` (1 ignored extended target; **two separate 100,000-recovery suites**: headless default and WM-enabled `--suite wm`) | Deterministic contiguous shard partition, long-lived sessions. Headless suite: seven courts (static/continuous/multi/retired-arena/backpressure/output/mixed) as before (`667438e`, `d56f290`, `cfac67b`). WM suite: seven M1.2/D42 courts (`wm_static_tiled` 20k, `wm_continuous_switch` 20k, `wm_multi_tiled` 20k, `wm_retired_arena_hidden` 10k, `wm_transaction_backpressure` 10k, `wm_output_fault_switch` 10k, `wm_mixed_adversarial` 10k) with exact solid tiled-scene oracles, intended==presented==input-routing/layout/configures, hidden-commit isolation, atomic coalesced pending transactions, retired-worker quarantine/reuse, output-fault refusal/retry, configure/ack invalid cases, stale/duplicate rejection and FD/RSS bounds; WM coverage counters in receipt/print. Full WM run PASS 100,000/100,000 across shards 0–3 of 4 (D44) | All interleavings, GPU/DRM/accelerated path, physical presentation, production-SLO latency, broad app compatibility |
| `tests/bench.rs` (14) | Five-path release benchmark (monolithic vs split): direct loop, equivalent monolithic Wayland baseline (real client + same authority/protocol/snapshot/compose/output, benchmark-only in-process presenter), split copy, split mapped (ablation), split arena; pixel oracle + accounting assertions (monolithic 0 IPC/fds; copy/mapped 1 Present/1 fd/frame; arena 1 Present/0 fds, `arena_allocations = WARMUP+FRAMES = 5200`, `arena_retiring_slots=0`; all 1 snapshot copy/frame); direct incremental composition equals full-frame oracle; microbenchmarks (full/damage compose, write, combined); workload court (`workload2_multi_client_pipelined`, `workload3_high_frequency_animation`, `workload4_occluded_hidden_updates` with unchanged header seq/pixels and exact callbacks/releases, `workload5_static_desktop_idle`, `workload6_concurrent_recovery_and_rendering`, `saturation_backpressure_bounds_and_worker_stability` copy+arena, `workload8_nanosecond_primitives` isolated metadata primitives); **new D47 multi-window WM/transaction court `workload9`–`workload14`** (§24) with paired monolithic-control/split-arena/split-copy runs, independent solid-scene output oracles, exact output/snapshot/worker-stat/hidden/WM-counter parity assertions; high-resolution server CPU from `/proc/<pid>/task/*/schedstat` plus 10 ms ticks cross-check, minor faults and context switches | Production SLO, GPU path, coalesced/deferred backpressure timing, end-to-end latency from isolated primitives |
| **Total `./lab/run test`** | **189 tests** = 78 unit (incl. 2 `core::lock` and `core::journal` input-source events) + 10 `app_protocol` + 10 authority_boundary + 14 bench + 1 faults + 8 hostile + 7 input + 5 `input_source` + 22 integration + 4 journal + 5 `layer_shell` + 13 `session_lock` + 12 wm; ignored: 2 `app_terminal`, 1 `faults_extended`, 2 `layer_court`, 4 `lock_court`, 2 `wm_court` (11 ignored total; foot/panel/lock courts and extended court are invoked separately). With `--features accelerated-seam`, the lib suite additionally runs 1 probe test (`backend::accelerated_probe::tests::probe_compiles_and_external_ids_are_distinct`). Default `tests/accelerated_gl.rs` runs 0 tests without `accelerated-gl`; `drm-court`/`drm-smithay-seam` tests are feature-gated guest modes. | — |
| `./lab/run oom-court` | Tiny 64 MiB container OOM classification (exit 137, cgroup oom_kill=1, Docker OOMKilled=true), no retry | Authority/agent OOM isolation (no agent yet); host OOM |
| `./lab/run doctor` | Effective cgroup limits, isolation, pins, no Python | Physical hardware behavior |

**D45 executable regression detail:** default-suite lib tests include
`backend::software::tests::explicit_layer_order_overrides_surface_identifier_order`
(full + damage composer order [surface 9 below surface 2] vs the independent
tests-only scalar oracle, reversed order differs),
`backend::worker::tests::scene_preserves_explicit_order_reuses_unchanged_and_damages_only_change`
(Scene/Hello order with opposite surface ids, unchanged-layer reuse with
poisoned descriptor bytes, damage-only 80×60 recompose counter,
identical-scene skipped publication with unchanged header seq, reorder full
recompose), `backend::worker::tests::present_places_layers_at_authority_stack_index_and_skips_identical`
(Present explicit stack placement and identical skip), `ipc::tests::presented_stats_roundtrip_and_stack_order_validation`
(IPC v5 stats/order/border validation), and
`core::tests::explicit_wm_order_is_preserved_across_scene_updates_and_hello`
(WM opposite-id visible order across Scene/Hello/stack index and unmanaged
ascending-SurfaceKey convention). `tests/integration.rs` adds
`explicit_stacking_order_survives_reverse_commits_and_worker_recovery` (copy and
arena: top commits first, bottom second, worker kill/Hello preserves order,
occluded hidden update skipped, removal reveals updated bottom).
`tests/faults_extended.rs --suite wm` bounded smoke is rerun on the changed
shared IPC/worker/scene path for this record (1000/1000 debug shard, not the
full 100k campaign).

## 11. Extended fault court lab contract (`./lab/run faults-extended`)

- Entry point: `./lab/run faults-extended [--suite headless|wm|integrated|all]
  [--shard S] [--shards N] [--max-seconds SEC] [--timeout SEC] [--debug]`.
  `--suite` defaults to `headless` (legacy compatibility) or
  `PIKES_COURT_SUITE` (default `headless` in `lab/manifest.env`); `wm` selects
  the 100,000-recovery WM-enabled suite, `integrated` selects the separate
  100,000-recovery integrated extended suite covering the new lock/fallback/
  layer/input-source/Omarchy paths (D57, §31), and `all` runs the legacy
  headless and WM 100,000-recovery suites for the same shard partition
  (200,000 expected; integrated is not part of `all`). Release build is the
  default; `--debug` selects the debug profile; `--timeout` bounds the container
  invocation (default `PIKES_EXTENDED_TIMEOUT=7200` from `lab/manifest.env`).
  The target test is `#[ignore]` so `./lab/run test` reports it as ignored and
  does not run it.
- Sharding: court totals are static 20,000, continuous 20,000, multi-client
  20,000, retired/arena 10,000, backpressure 10,000, output 10,000, mixed
  10,000 (100,000 total). Shard `S` of `N` owns the deterministic contiguous
  global index range `[total*S/N, total*(S+1)/N)` (u128 arithmetic); each
  recovery seeds `SplitMix64` from `BASE_SEED 0x50696b65735f6578`, a court id
  and its global index. Shards are idempotent and independently runnable; their
  union is the complete court.
- Duration cap and receipts: `--max-seconds > 0` is a wall-clock cap checked
  before each recovery; the shard stops after the current recovery, writes a
  JSON receipt with `status: "INCOMPLETE"` and completed/remaining counts, and
  exits non-zero. Receipts live at
  `PIKES_ARTIFACT_DIR/faults-extended-shard-<S>-of-<N>.json` (headless legacy
  name), `faults-extended-wm-shard-<S>-of-<N>.json` (`wm`),
  `faults-extended-integrated-shard-<S>-of-<N>.json` (`integrated`) or
  `faults-extended-all-shard-<S>-of-<N>.json` (`all`) and include `suite`,
  profile, seed base, shard/shards, max_seconds, wall_ms, per-court status,
  counts/observed deltas, latency percentiles (p50/p95/p99/max), FD/RSS trend
  maxima, snapshots/reader-epoch/outbound/arena-retiring/arena-free/arena
  reuse/reclaim counters, WM coverage/observed counters, integrated new-path
  hit counters, and session counts.
- Sessions and hooks: each court uses one long-lived authority session per
  shard (mixed uses two per shard: copy for even global indices, arena for
  odd); sessions are counted in the receipt. The output court arms deterministic
  rotation failures through the test-only `arm-output-fault STAGE` control
  command; production rotation/backoff is unchanged. The worker one-shot fault
  name is consumed once.
- Verified execution (headless) at `667438e`: shards 0–3 of 4 with
  `--shards 4 --timeout 900` each PASS 25,000/25,000 (total 100,000/100,000;
  test wall 483.6 s / 8m03.6s; container wall 121–122 s/shard; artifacts
  `faults-extended-1798183895`, `-1798184020`, `-1798184146`, `-1798184271`).
  A 1 s cap run produced `INCOMPLETE` with completed=638 expected=1000
  remaining=362 and exit 101. The default headless bounded smoke remains
  compatible (`--shard 0 --shards 100 --debug`: 1000/1000, artifact
  `faults-extended-1798240727`) and the headless full records remain
  `667438e`/`d56f290`/`cfac67b`.
- **WM-enabled suite contract (`--suite wm`, D44):** same deterministic
  `SplitMix64` seed scheme (court ids 11–17), long-lived `--wm` sessions,
  exact solid-color `expected_solid_scene` oracles and per-recovery count as
  the headless suite. Seven courts:
  1. `wm_static_tiled` (20,000, arena): two tiled windows, exact tiled scene,
     idle worker replacement, unchanged layout/focus/configures/input/
     generation, overwritten released backing, persistent arena snapshots.
  2. `wm_continuous_switch` (20,000, copy): continuous visible solid updates,
     `restore_pause` restoration with one workspace switch accepted into the
     single coalesced pending scene, final one-frame switch (`seq+1`),
     generation accounting, input routing.
  3. `wm_multi_tiled` (20,000, copy): four clients on two workspaces, visible
     updates, hidden C/D commits (no generation/IPC/present/output change),
     seeded focus/swap shortcuts, exact tiled oracle, layout/configures/
     keyboard-focus and input-routing assertions across recovery.
  4. `wm_retired_arena_hidden` (10,000, arena budget 6×77,824 B): hidden C
     snapshot retention through `before_completion_stale_exit` retire/resume,
     quarantined reader slots, pressure commits/reuse, stale completion
     rejection, hidden retained snapshot shown on workspace switch-back after
     overwritten released backing, exact arena free/slot bounds.
  5. `wm_transaction_backpressure` (10,000, arena): `recv_pause` stalled
     worker filled to 64 in-flight/pending callbacks with 66 pipelined visible
     commits (2 atomically rejected per iteration), 2 swaps/workspace switch/
     focus coalesced into one pending WM target (`deferred+3`, `coalesced+2`),
     no accepted-state/configure/generation change while rejected, then kill
     during pending windows (`pending_window_kills`) and convergence to the
     intended workspace with 65 accepted transactions, 66 callbacks/releases
     once, and exact final/second workspace scene.
  6. `wm_output_fault_switch` (10,000, copy): workspace switch WM transaction
     then deterministic create/invalidate/publish output-fault refusal/retry,
     unchanged WM layout/focus/scene generation during refusal, exact restored
     scene and post-recovery update over the same connection.
  7. `wm_mixed_adversarial` (10,000, copy even/arena odd): nine seeded
     scenarios — hidden animation + idle kill + switch-back; single switch
     during paused restore; five repeated switches during restore coalescing
     to one frame (`scene_coalesced+4`); live focus+swap+idle kill; visible
     third-window destroy during restore (coalesced removal/re-tile); visible
     third-window disconnect during restore; raw xdg-shell invalid
     `unconfigured_buffer` (code 3); raw invalid `invalid_serial`
     zero/never-sent/duplicate (code 4); kill during restore while a pending
     switch scene exists. Each scenario performs one counted recovery plus
     configuration/extension checks.
  Per-recovery assertions include `intended==presented==input-routing` layout,
  focus/keyboard focus, visible configure size/activation and configure/ack
  counters, no mixed/unexpected presented frame (every new `(epoch, seq)`
  checked against the exact workspace oracle), no lost/replaced baseline
  client connections, legal callbacks/releases, no premature snapshot/arena
  reuse, stale/duplicate counters, hidden-commit isolation, bounded FD/RSS and
  clean teardown. Receipts add `wm` counters (`workspace_switches`,
  `focus_commands`, `swap_commands`, `pending_window_kills`, `hidden_commits`,
  `hidden_isolated_checks`, `configure_cases`, `configure_invalid_cases`,
  `mixed_frame_checks`, `layout_checks`, observed `wm_tx_*`/hidden/commands/
  `scene_coalesced`).
- Verified WM execution (release, current tree after `77c2b05`, D44): shards
  0–3 of 4 `--suite wm --shards 4 --timeout 2400` each PASS 25,000/25,000
  (total 100,000/100,000; 32 sessions; test wall 625,993 ms / 10m26.0s;
  container wall 166/157/156/157 s; artifacts `faults-extended-1798240057`,
  `-1798240230`, `-1798240390`, `-1798240549`; memory peak ≤ 84.7 MB after the
  compile shard, `oom_kill=0`, `timed_out=no`).

## 12. M2 Step 0 accelerated-seam compile-probe contract (`c8b68d2`)

- **Feature boundary:** `Cargo.toml` defines `default = []` and a non-default
  `accelerated-seam` feature enabling Smithay 0.7.1 features `backend_drm`,
  `backend_gbm`, `backend_egl`, `backend_session_libseat`, `backend_udev` and
  `renderer_gl`. The default authority/worker build remains offline and pulls
  only Smithay's `wayland_frontend`. No new direct dependencies were added;
  `Cargo.lock` was updated by `./lab/run fetch` (new resolved crates `drm
  0.14.1`, `drm-ffi 0.9.1`, `gbm 0.18.0`, `libseat 0.2.4`, `udev 0.9.3`,
  `input 0.9.1`, `gl_generator 0.14.0`, `libloading 0.8.9`). Compile-time
  assertions use local `assert_impl!`/`assert_not_impl!` macros, not
  `static_assertions`.
- **Probe module (`src/backend/accelerated_probe.rs`):** gated by
  `#[cfg(feature = "accelerated-seam")] pub mod accelerated_probe;` in
  `src/backend/mod.rs`; compile-only with `#![deny(unsafe_code)]`; no runtime
  caller, no GPU/EGL/DRM/seat initialization, no worker-spawn change and no
  authority-visible API. It defines:
  - `ProbeElementMetadata` (`SurfaceKey`, `SnapshotId`, generation,
    `WorkerEpoch`) and `ProbeElement: Element + RenderElement<GlesRenderer>`
    with `Id::new()`, `CommitCounter`, damage/opaque geometry, `GlesTexture`,
    draw via `Frame::render_texture_from_to`, and
    `UnderlyingStorage::None` (no `WlSurface`/`WlBuffer`);
  - `ProbeExporter: ExportFramebuffer<GbmBuffer>` with `Framebuffer =
    GbmFramebuffer`, `Error = ProbeExportError`;
  - aliases `WorkerAllocator = GbmAllocator<DrmDeviceFd>`, `WorkerExporter =
    GbmFramebufferExporter<DrmDeviceFd>` and `WorkerCompositor =
    DrmCompositor<WorkerAllocator, WorkerExporter, ProbeFrameToken,
    DrmDeviceFd>`;
  - typecheck functions covering `render_frame`, `queue_frame`,
    `frame_submitted`, `commit_frame`, `RenderFrameResult::needs_sync/is_empty`,
    `import_dmabuf`, `import_memory`, `DrmDevice::new`, `DrmDeviceFd`,
    `DrmSurface`, `DrmEvent::VBlank/Error`, `LibSeatSession::new`,
    `Session::is_active`, `UdevBackend::new/device_list` and `UdevEvent`.
- **Observed `Send`/`Sync` contract (asserted against pinned Smithay 0.7.1;
  paths relative to `smithay-0.7.1/src/`):** `GlesRenderer` is `!Send` and
  `!Sync` (`PhantomData<*mut ()>`, `backend/renderer/gles/mod.rs:313-314`);
  `LibSeatSession` is `!Send` and `!Sync` (`Weak<LibSeatSessionImpl>` with
  `RefCell<Seat>`/`RefCell<HashMap<...>>`, `backend/session/libseat.rs:30-58`);
  `DrmDeviceFd` is `Send + Sync` (`Arc<InternalDrmDeviceFd>`,
  `backend/drm/device/fd.rs:41-43`); **`DrmDevice` is `Send + Sync` only as an
  empirical compile-time observation in pinned 0.7.1, not a documented
  upstream guarantee** (no explicit `unsafe impl`/upstream send test in
  `backend/drm/device/mod.rs:112-120`); `ProbeElement` and `ProbeFrameToken`
  are `Send + Sync`; `WorkerAllocator`, `WorkerExporter` and
  `WorkerCompositor` are `Send`. A pinned dependency update that changes any
  assertion is a compile failure for re-audit, not a reason to weaken it.
- **Authority boundary test (`tests/authority_boundary.rs`, always-on):**
  scans every `.rs` under `src/core` and `src/session`, plus `src/ipc.rs`,
  `src/output.rs` and `src/ctl.rs`, rejecting forbidden tokens
  (`glesrenderer`, `glestexture`, `drmdevice`, `drmsurface`, `drmcompositor`,
  `exportframebuffer`, `render_frame`, `libseat`, `backend_drm`, `backend_gbm`,
  `backend_egl`, `renderer_gl`, `gbmdevice`, `gbmallocator`, `gbmbuffer`,
  `egl`, `gbm`, `drm::`, `gbm::`). It also asserts `src/backend/mod.rs`
  contains the exact cfg+module pair, `src/backend/accelerated_probe.rs`
  exists, and no other `src` file references `accelerated_probe`. This is a
  source-token boundary check; compile-time isolation comes from the
  non-default feature gate.
- **Lab invocation (`./lab/run seam`):** bounded offline (`--network=none`)
  lab container running, in order, `cargo clippy --locked --offline -j
  "$CARGO_BUILD_JOBS" --all-targets --features accelerated-seam -- -D
  warnings`, `cargo test --locked --offline --features accelerated-seam --lib
  accelerated_probe::tests`, and `cargo test --locked --offline --features
  accelerated-seam --test authority_boundary`. Verified PASS at `c8b68d2`:
  1 probe test + 2 boundary tests, 13 s container wall, peak 937,889,792
  bytes, `oom_kill=0` (`seam-1798190720`).
- **Image pin/packages/paths:** `lab/image.lock` pins
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m2` (id
  `sha256:20019923c17bb29e4c5e81312464ab11b9bdaff4c3659698e9ff1cff205dddf6`),
  base `archlinux@sha256:ff915a70e9b20e35d4bd0b596df4d5955ad252c3df03b9fcc8f71890ea5ae334`,
  snapshot `2026/12/20`, 190 packages, `packages_sha256`
  `a1b3ff37cfae18c812b1fea39a90e7a6562a476a8e293d1f2cfa46a635b959de`,
  no python/`llvm-lit`. `lab/manifest.env` adds `mesa libdrm seatd
  systemd-libs libglvnd libinput`; versions: Mesa `1:26.3.2-1` (`gbm.pc
  26.3.2-arch1.1`), libdrm `2.4.134-1` (`libdrm.pc 2.4.134`), Arch `seatd
  0.9.3-1` providing `libseat.pc 0.9.3`, libglvnd `1.7.1-1` (`egl.pc 1.5`,
  `glesv2.pc 3.2`), systemd-libs `262.2-1` (`libudev.pc 262`), libinput
  `1.33.1-1`. `lab/image-packages.lock` is the 190-package manifest.
  `./lab/run doctor` requires `pkg-config` and all seven modules and prints
  their versions (`doctor-1798190698`).
- **Default build and linkage:** `./lab/run build`, default `fmt` and `clippy`
  pass unchanged and offline. Feature test binaries resolve only `libc`,
  `libgcc_s` and `ld-linux` (`shell-1798190796`); EGL is `dlopen`ed at runtime
  by Smithay, and no host EGL/GBM/DRM/libseat/libudev/libinput library is
  linked.
- **Test-suite counts at `c8b68d2`:** `./lab/run test` PASS **76 passed + 1
  ignored** = 36 lib unit + 2 `authority_boundary` + 8 bench + 1 faults + 8
  hostile + 21 integration; `faults_extended` remains ignored and separately
  invoked. `./lab/run seam` additionally runs the 1 feature-gated probe unit
  test plus the 2 boundary tests. `./lab/run faults` PASS 101/101 on copy and
  arena (copy FD 12→12/RSS +0 KiB; arena FD 12→12/RSS +4 KiB); `./lab/run
  bench` PASS 8/8 with direct 19.63, monolithic 43.60, copy 63.85 (+46.5%),
  mapped 78.28 (+79.5%), arena 50.44 (+15.7%, p50 44.1 vs 42.4) and the
  existing budget **FAIL** label. These are software SHM headless numbers,
  not accelerated/GPU evidence.
- **What this contract proves / does not prove:** it proves the pinned image
  supplies the pkg-config/headers/libraries, the non-default feature and
  lockfile resolve, the concrete Smithay seam shapes and observed `Send`/`!Send`
  bounds typecheck, and the authority/pure-core source boundary stays free of
  renderer/DRM/EGL/GBM/seat tokens. It does **not** prove runtime EGL/GBM/DRM/
  libseat/udev initialization, a nested/software-GL or accelerated worker,
  DMA-BUF/scanout/fence behavior, GPU/DRM/VKMS output, seat/master
  reacquisition, performance, or R2/R3 recovery; no such claim is made.

## 13. M2 step (a) software-GL worker experiment contract (`333e6d4`)

- **Feature boundary:** `Cargo.toml` adds the non-default
  `accelerated-gl = ["accelerated-seam"]` feature. `default = []` and
  `Cargo.lock` are unchanged; no new direct dependency is added and the
  workspace stays one package. `src/backend/gles_worker.rs` is gated by
  `#[cfg(feature = "accelerated-gl")] pub mod gles_worker;` in
  `src/backend/mod.rs`; it compiles only with that feature and inherits the
  Smithay 0.7.1 features enabled by `accelerated-seam` (`backend_drm`,
  `backend_gbm`, `backend_egl`, `backend_session_libseat`, `backend_udev`,
  `renderer_gl`).
- **Presenter mode and status:** the authority uses the neutral enum
  `PresenterMode::{Software, Accelerated, Guest}` (pure definition in
  `src/core/presenter.rs`, re-exported from `src/session/mod.rs`), selected by
  `--presenter software|accelerated|auto|guest` on `pikes session` (default
  `software`; `auto` resolves to `accelerated` only when the feature is
  compiled, otherwise `software`) and `--presenter
  software|accelerated|guest` on `pikes worker`. Requesting `accelerated`
  without the compiled feature returns a clear error
  (`accelerated presenter requested but this binary was built without the accelerated-gl feature`),
  and `pikes ctl status` exposes `worker_presenter=software|accelerated|guest`
  plus `presenter_preferred=`. D51 adds the bounded one-way
  accelerated-to-software fallback (§27); the authority still owns protocol
  objects, scene state, snapshots and epochs; no GL/EGL/DRM/GBM type or token
  enters `src/core`, `src/session`, `src/ipc.rs`, `src/output.rs` or
  `src/ctl.rs`. `tests/authority_boundary.rs` adds a third test
  (`accelerated_gl_worker_is_cfg_gated_and_only_under_backend`) checking the
  cfg+module pair, the `src/backend/gles_worker.rs` location, and that no
  other source references `gles_worker`.
- **Worker composition path:** the worker process constructs a Smithay
  `EGLDisplay` from `EGLSurfacelessDisplay` and a `GlesRenderer` on Mesa
  llvmpipe, imports authority sealed-SHM snapshot bytes with
  `ImportMem::import_memory`, composes background plus layers into an offscreen
  XRGB8888 target via `Offscreen::create_buffer`/`Frame::render_texture_from_to`
  (nearest filters), reads back with `ExportMem::copy_framebuffer(...,
  Fourcc::Xrgb8888)`/`map_texture`, and writes the existing output file. Public
  `GlesCompositor`/`GlesLayer` are reused by the monolithic control test.
  `src/backend/worker.rs` shares `worker_send`, `send_completion_message`,
  `report_presentation_with_fault`, `load_pixels`, `FaultState` and `FaultPoint`
  with `gles_worker`, so the software and GL workers have identical fault
  semantics. D51 adds `Scene`/`SceneArena` handling (ordered whole-scene
  transactions used by lock/WM/layer paths; unchanged imports are reused and
  the frame is fully recomposed) and passes the authority-provided configured
  background to `GlesCompositor::new_with_background`, so lock/theme/WM scenes
  render with the same XRGB8888 bytes as the software composer.
- **EGL environment/format/alpha assumptions (empirical, pinned Mesa
  `1:26.3.2-1` and Smithay 0.7.1):** before EGL init the worker sets
  `EGL_PLATFORM=surfaceless`, `LIBGL_ALWAYS_SOFTWARE=1`,
  `GALLIUM_DRIVER=llvmpipe`, `LP_NUM_THREADS=2` and
  `MESA_SHADER_CACHE_DISABLE=true`. Surfaceless EGL works with no `/dev/dri`, no
  display socket and no network (`EGLSurfacelessDisplay` /
  `EGL_MESA_platform_surfaceless`); configless `EGLContext::new` succeeds;
  `GlesRenderer::new` uses nearest down/upscale filters. `Fourcc::Xrgb8888` and
  `Argb8888` map to Smithay's `BGRA_EXT` texture path; authority bytes are
  little-endian `[B,G,R,A]`, matching output order. Background is a 1x1 exact
  XRGB texture scaled to 320x240 (not a clear color) for exact bytes; `copy_framebuffer`
  readback rows already match output top-to-bottom order (no flip); output
  alpha is forced to `0xFF`. Only documented Smithay EGL display/renderer
  construction and inherited fd ownership use `unsafe`; there is no fork or
  custom GL binding. `Argb8888` blending is not byte-exact tested.
- **Fault parity and one-shot semantics:** the GL worker shares the software
  worker's `FaultPoint`/`FaultState` and completion injection path. Tests cover
  duplicate completion, wrong-epoch completion, unknown-sequence completion and
  superseded-worker (`stale_exit`) completion; each injected fault fires once
  and is not replayed on later frames from the same worker. In the recovery
  court, stale and duplicate counters must remain zero; in the dedicated fault
  test the injected duplicate/stale events are observed and rejected without
  extra callbacks, releases or snapshots.
- **No-new-authority-copy assertion:** the real-client and recovery courts
  assert `snapshot_bytes_copied == committed_frames * 76,800` (160x120 XRGB8888)
  after every commit and unchanged across worker restores, plus
  `snapshots_created == committed_frames` and `snapshots <= 1` during recovery.
  A replacement worker restores from the existing authority snapshot; no extra
  authority full-frame copy is made. The client callback/release contract and
  output publisher PID equal to the current worker PID (and not the authority
  PID) are also asserted.
- **Lab invocation (`./lab/run gl-seam`):** bounded offline
  (`--network=none`) container running, in order, `cargo clippy --locked
  --offline --all-targets --features accelerated-gl -- -D warnings`, the
  feature lib oracle test (`--lib gles_worker::tests`), the feature
  `authority_boundary` test, and `cargo test --release --features accelerated-gl
  --test accelerated_gl` with `--test-threads=1`; bounded by
  `PIKES_GL_SEAM_TIMEOUT=1200`. Verified PASS at `333e6d4`: 1 GL lib oracle,
  3 boundary tests and 5 release `accelerated_gl` tests; 37 s, peak
  1,398,407,168 B, `oom_kill=0`, `gl-seam-1798192145`.
- **Test-suite counts at `333e6d4`:** default `./lab/run test` PASS **77 passed
  + 1 ignored** = 36 lib unit + 3 `authority_boundary` + 8 bench + 1 faults + 8
  hostile + 21 integration; the ignored `faults_extended` target remains
  separately invoked. `./lab/run gl-seam` additionally runs the 1 feature-gated
  GL lib oracle test plus the 5 release `accelerated_gl` tests (and the 3
  boundary tests). `./lab/run faults` PASS 101/101 on copy and arena; `./lab/run
  bench` PASS 8/8 (direct 19.66, monolithic 44.00, copy 64.35, mapped 76.88,
  arena 49.98 µs/frame) with the existing informational 5% budget **FAIL**
  label. These remain software headless/SHM measurements plus the nested
  software-GL experiment; there is no hardware acceleration evidence.
- **Honest limitations:** the GL path is Mesa llvmpipe on surfaceless EGL, not
  hardware acceleration; the authority's bounded accelerated-to-software
  fallback (§27) is also llvmpipe-to-software-worker only (no hardware/DRM
  path); there is no DRM/KMS, physical presentation, device
  loss, fence, scanout or seat/input evidence; `Argb8888` blending is not
  covered by the byte-exact oracle (fixture XRGB8888); the GL worker
  recomposes the full output on published updates (occlusion skip preserved),
  not incremental damage; replacement is ~61 ms p50 `kill→verified` with
  85,540–86,980 KiB worker RSS; the software-llvmpipe split is slower per frame
  and higher latency than the monolithic GL control. This is **not R2/R3** and
  no acceleration or scanout claim is made.

## 14. QEMU TCG guest lab contract (`c18a0aa`)

- **Feature boundary:** `Cargo.toml` adds non-default `drm-court =
  ["dep:libc"]`, pinned to `libc = "=0.2.192"` already present in
  `Cargo.lock` (no new crate fetch); `default = []` is unchanged and the
  default authority/worker build links no DRM/EGL/GBM/seat code.
  `src/backend/drm_probe.rs` is gated by
  `#[cfg(feature = "drm-court")] pub mod drm_probe;` in `src/backend/mod.rs`;
  `pikes drm-probe` (after `846f1fe` also reads `/mnt/runtime/court-config` to
  select probe/court) returns a clear error without the feature.
  `tests/authority_boundary.rs` adds
  `drm_probe_is_cfg_gated_and_only_under_backend` (5 boundary tests; 6 after
  `846f1fe`), which also checks the `drm-court` feature string, the
  `src/backend/drm_probe.rs` location and that no other source (except
  `src/backend/mod.rs`/`drm_probe.rs`/`drm_court*.rs`/`src/main.rs`) references
  the module.
- **Image pin/packages:** `lab/image.lock` pins
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m2-drm`, id
  `sha256:2091d47ba2ff8a729145baad422e417593a34fa7729381a7ebf5710f883d6441`,
  base `archlinux@sha256:ff915a70e9b20e35d4bd0b596df4d5955ad252c3df03b9fcc8f71890ea5ae334`,
  snapshot `2026/12/20`, Rust `1.100.1`, Omarchy `v4.6.3`
  `470ba00c2fc246eaa5903863d9a81c48225687e1`, 223 packages,
  `packages_sha256
  b56d0248c590beffeab73aa1f5ea4b40143e46d5c7c17b1fc4ff1fc85d16d38c`.
  `lab/manifest.env` appends `qemu-system-x86 qemu-img
  qemu-hw-display-virtio-gpu qemu-hw-display-virtio-gpu-pci cpio` (QEMU/qemu-img
  `11.1.4-1`); the previous `-m2` image is historical. `doctor` requires
  `qemu-system-x86_64`, `qemu-img` and `cpio`, logs their versions and fails
  if `/dev/kvm` is present in the bounded container.
- **Guest pins and immutable cache (`lab/guest.lock`):** `guest_format=1`,
  `arch_snapshot=2026/12/20`, `kernel_package=linux`
  `7.3.9.arch1-1` (`kernel_release=7.3.9-arch1-1`), `busybox 1.36.1-4`;
  `kernel_image_sha256
  39a4c5b07638dd350a45afdf6745d7fda740d0f9b5ef0e264f116152de82698c`,
  `initramfs_sha256
  db854a56ee1906fcfdc804b460f8d4c3de6b247dc0300d12f94b16c0b44d209c`
  (`initramfs_size_bytes=1061725`), `kernel_config_sha256
  7d891bc5b91b213759354f3feaec39d3c0229a730eca6d64f8ece1d448a45d25`,
  `packages_sha256
  e4ed04728b3fea0869d2c8b3bfc28147d928ff4f29118d4e89e5f7ef453d4816`,
  `builder_script_sha256
  d164a6005c644e6cc30e1ac5c0410e6c9d0aba9063cc6b7327b7b029196a3433`,
  `guest_modules` = 9 `.ko` (`vkms`, `virtio_dma_buf`, `virtio-gpu`, `netfs`,
  `9pnet`, `9p`, `9pnet_virtio`, `ttm`, `drm_ttm_helper`). Cached artifacts live
  under `lab/.state/guest/` (`vmlinuz`, `initramfs.cpio.zst`,
  `kernel-config.txt`, `packages.txt`, `guest-meta.txt`). The launcher
  re-verifies `guest_format`, snapshot, builder script hash, artifact hashes and
  required config symbols (`CONFIG_DRM_VKMS=m`, `CONFIG_UDMABUF=y`,
  `CONFIG_DMABUF_HEAPS=y`, `CONFIG_NET_9P_VIRTIO=m`); the execution container and
  guest init re-verify kernel image/initramfs/config hashes. Missing lock →
  `SKIP` with the `drm-image` instruction; missing cache → `SKIP`; pin/hash or
  config mismatch → `FAIL` with `--force` guidance.
- **`./lab/run drm-image [--force]` (explicit bounded network phase):** root
  builder container (`--network=host`, 4 GiB/2 CPUs/256 PIDs, `--cap-drop=ALL`,
  `no-new-privileges`, repo/guest mounts, timeout `PIKES_DRM_IMAGE_TIMEOUT=1200`)
  downloads `PIKES_GUEST_PACKAGES="linux busybox"` from the pinned Arch snapshot,
  extracts `vmlinuz`, decompresses the embedded kernel config, verifies required
  config symbols, builds a static-busybox initramfs with the minimal decompressed
  module closure (`PIKES_GUEST_KERNEL_MODULES="vkms virtio-gpu 9p 9pnet_virtio"`
  plus `drm_ttm_helper`) as a deterministic sorted newc archive (`--owner=0:0`,
  zero mtimes, single-thread zstd), and writes `lab/guest.lock` plus
  `drm-image-*` artifacts. A valid cached lock refuses rebuild unless `--force`.
- **`./lab/run drm-court` (offline execution):** container `--network=none`,
  repo read-only, guest artifacts read-only, no device mounts, no privileged
  mode, user 1000:1000, 4 GiB/2 CPUs/256 PIDs, timeout
  `PIKES_DRM_COURT_TIMEOUT=360`. `lab/drm_court.sh` builds the current binary
  offline (`cargo build --locked --offline --features drm-court --bin pikes`),
  stages the binary and its `ldd` closure (observed `ld-linux-x86-64.so.2`,
  `libc.so.6`, `libgcc_s.so.1`) plus `court-config` (mode/seed/count/max_seconds)
  on a read-only virtio-9p share, boots QEMU with `-accel tcg -machine pc -cpu
  qemu64 -smp 2 -m 512M -nodefaults -no-user-config -display none -monitor none
  -serial file:... -no-reboot -kernel ... -initrd ... -device
  virtio-gpu-pci,xres=320,yres=240 -virtfs local,...,readonly=on -net none`
  (`-net none`, networking disabled), waits for `/dev/dri/card*`, loads the
  module list, mounts 9p read-only, copies the loader to `/lib64`, runs
  `/mnt/runtime/pikes drm-probe` (or the configured court) with
  `LD_LIBRARY_PATH=/mnt/runtime/lib`, then powers off. Bounds: guest timeout
  `PIKES_GUEST_TIMEOUT=300` s, guest RAM `512M`, 2 vCPU; serial file cap
  4 MiB (`guest_oversize=yes` fails the verdict); QEMU timeout `124`/killed
  `137` at the wall cap is a `FAIL`; the serial receipt is extracted as
  `PIKES-DRM*` lines and written to `receipt.txt`/`serial-receipt.txt`.
  Guest devices observed: `/dev/dri/card0` (vkms), `/dev/dri/card1` +
  `/dev/dri/renderD128` (virtio_gpu), `/dev/udmabuf`, `/dev/dma_heap/system`.
- **TCG timings are separate from native performance:** guest and container wall
  times, QEMU `qemu_exit`, serial bytes, `guest-metrics.txt`, `runtime-manifest`
  (binary sha256/bytes, staged libs) and container cgroup metrics (peak RSS,
  OOM counters, pids peak) are recorded per artifact. Observed runs are TCG
  emulsion timings of a disposable virtual machine and are never compared to
  native GPU or host performance.
- **What this contract proves / does not prove:** it proves that the pinned
  guest kernel and minimal initramfs boot inside the bounded docker lab without
  KVM, host devices or network; that the guest exposes VKMS, virtio-gpu,
  udmabuf and `dma_heap/system`; and that the feature-gated native Rust probe
  can execute real kernel DRM ioctls and report exact capabilities/errnos under
  synthetic labels. It does **not** prove physical GPU behavior, physical
  scanout, seat/logind/libseat, lock, a production DRM worker, performance, or
  R2/R3; no such claim is made.

## 15. Guest DRM recovery court contract (`846f1fe`)

- **Feature boundary and binaries:** `src/backend/drm_court.rs` and
  `src/backend/drm_court_worker.rs` are gated under the non-default `drm-court`
  feature in `src/backend/mod.rs`; `pikes drm-court-run [--seed N --count N
  --max-seconds N]` and `pikes drm-court-worker --sock-fd FD --epoch N
  [--task present|atomic|syncobj|fence|stale]` are guest-internal modes. No
  authority/worker default path, IPC message, snapshot or output format
  changes; `tests/authority_boundary.rs` adds
  `drm_court_modules_are_cfg_gated_and_only_under_backend` (6 boundary tests,
  still excluding DRM/EGL/GBM/renderer tokens from production core).
- **Lab flags/defaults:** `./lab/run drm-court` accepts `--probe`, `--court`,
  `--mode both|probe|court` (default `both`), `--seed N` (default
  `PIKES_GUEST_COURT_SEED=20261225`), `--count N` (default `32`),
  `--max-seconds N` (default `60`); unknown flags, invalid modes or non-numeric
  values fail; staged config enforces count `1..=4096` and max_seconds
  `1..=300`. `lab/drm_court.sh` passes flags into the guest via
  `/mnt/runtime/court-config` and records `court_mode`, `court_seed`,
  `court_count`, `court_max_seconds` in `guest-metrics.txt`. Bounds remain
  `PIKES_GUEST_TIMEOUT=300` s and `PIKES_DRM_COURT_TIMEOUT=360` s (default
  32-recovery runs finish far below them). Verdict logic requires the selected
  probe and/or court result to be `PASS` and `probe_exit=0`; timeout, harness
  failure, non-zero container/QEMU exit, oversize serial or missing/FAIL result
  is `FAIL`.
- **Process and IPC model:** the coordinator process (`drm-court-run`) never
  opens a DRM node or holds DRM master (asserted `coordinator_drm_fds=OK none`).
  DRM fd/master are owned by replaceable child worker processes (`pikes
  drm-court-worker`, tasks `present`, `atomic`, `syncobj`, `fence`, `stale`)
  spawned by the coordinator and killed at seeded boundaries. IPC is bounded
  `SOCK_SEQPACKET` + `SCM_RIGHTS`: `MSG_MAX=4096` bytes and `MAX_FDS=8` per
  message; empty messages, newlines, oversized messages or excess descriptors
  are rejected. Coordinator-owned `udmabuf`/`dma_heap/system` fixtures cross to
  the worker via `SCM_RIGHTS`; worker-owned fds close on kill while the
  coordinator's dma-buf survives; worker tasks report `HELLO` with pid/epoch/
  driver/fd count/geometry and bounded `REPORT`/completion messages. For
  kill-during-B stages the present worker forwards its CRTC out-fence and
  writeback out-fence descriptors to the coordinator with the `AT` message
  (`fence_fds=out,wb`, `SCM_RIGHTS`) so the coordinator can poll them after the
  owner dies.
- **Evidence-gated retirement and quarantine:** a worker framebuffer is retired
  only after flip event + vblank + out-fence evidence; `RMFB` is allowed while a
  commit is pending, but reusing a retired FB is rejected (`MODE_ATOMIC
  flags=0x500 errno=22(EINVAL)`, `GETFB2` ENOENT). The coordinator ledger
  releases a use only on evidence (`release_by_evidence=96` in the default
  32-recovery run; `1500` in the 500-recovery campaign), never on a fence
  timeout (`release_stale=0`). In-flight uses at a kill boundary are
  quarantined into a bounded `QUARANTINE_CAP_BUFFERS=32` cap (39,321,600 B for
  640×480 XRGB8888); quarantined buffers are never reused
  (`reused_quarantined=0`) and are never returned to service.
- **Dead-epoch reclamation rule:** buffers from a dead epoch become
  reclaimable when (a) the worker was conclusively reaped by `waitpid`
  (`SIGKILL`) and (b) a replacement worker acquired DRM master (`SET_MASTER`
  success proves the dead worker's DRM fd/master references are closed). The
  coordinator then polls the dead use's forwarded out-fence and writeback
  out-fence with a bounded 500 ms wait. If both fences are present and
  signaled, the entry is reclaimed by `ReclaimByFenceEvidence`; otherwise owner
  death makes further proof-of-use impossible and the entry is reclaimed by
  `ReclaimByOwnerDeathNoReuse`. Both decisions drop the coordinator's mapping
  and fd only: the kernel's own dma-buf reference keeps any pending use alive,
  and reclaimed storage is never overwritten or reused. Reclamation happens
  only after reap + master reacquisition; otherwise the entry stays pending and
  the old cap-deferral fallback applies (never forced). Each entry is removed
  and dropped once; the receipt asserts
  `quarantine_reclaimed_by_fence + quarantine_reclaimed_by_owner_death +
  quarantine_pending_buffers == quarantine_ops`, `quarantine_refused=0` in the
  main loop and `deferred_quarantine_boundaries=0` (a non-zero count fails
  `item9_quarantine_deferral`). A separate deterministic saturation fixture
  fills the 32-buffer/39,321,600 B cap, verifies a 33rd entry is refused
  (`refused_count=1`, `over_cap=0`), verifies all 32 pixel patterns, exercises
  rejected reuse and reclaims all 32.
- **Protocol and fault validation:** stale epochs (e.g. old epoch 7000 vs
  current, dead-epoch completion after reclamation, and old epochs on handoff
  cycles) and old-worker stale completions are classified stale without
  changing ledger/resource state; duplicate completions are rejected each
  cycle (and explicitly after quarantine reclamation); malformed messages and
  unexpected descriptors are rejected (`descriptor_rejected_and_closed=yes`).
  The `fence` task exercises bounded unsignaled `SYNCOBJ_WAIT` timeout
  (20 ms), unsignaled syncobj export expected `EINVAL` with state intact until
  explicit signal, and signal recovery; the coordinator rejects a completion
  whose fences are `not_signaled` (`expected_error=fence_not_signaled`,
  ledger unchanged) and tests a bounded 20 ms fence-wait timeout path.
  Resource-exhaustion fixtures cover coordinator dma-buf pool cap 16 (all 16
  outstanding, 17th refused without allocation, saturated oracle intact,
  release/reacquire exact), worker FB pool cap 16 (`refused=1
  reason=pool_exhausted`, existing FBs intact, retired to baseline) and
  syncobj pool cap 16 (refused beyond cap, all destroyed). The court reports
  any `FAIL` key or invariant breach (stale release, quarantined reuse,
  quarantine over cap/refusal, deferral, accounting mismatch, frame
  accounting mismatch) as a non-zero verdict.
- **Nine items (synthetic virtual-kernel evidence):**
  1. VKMS atomic modesetting: driver discovery (`card0=vkms`, master) and
     modeset plan `connector=53 crtc=45 plane=35 mode=640x480`; `TEST_ONLY`
     invalid→EINVAL, valid→commit.
  2. Framebuffer lifecycle: dumb + ADDFB2/GETFB2, PRIME framebuffer export/
     import; retirement only after flip+vblank+out-fence; premature `RMFB`
     while pending allowed; retired reuse rejected; 2 live FBs.
  3. Pending flip/out-fence/master close: out-fence signaled and ordered after
     event; second nonblock commit `EBUSY` (flags=0x601); stale token rejected
     and duplicate event absent; legacy page-flip OK; master-close pending-flip
     close 23 ms in `drm-court-1798207958` (19–35 ms across dev receipts),
     old pending event unobservable after close, reopen master and commit OK.
  4. Worker ownership: coordinator master=no/no DRM fds; default 33 worker
     spawns/32 replacements and 6 live-old-worker handoff cycles reaped;
     sustained 501 spawns/500 replacements and 100 handoffs reaped; all masters
     reacquired.
  5. DMA-BUF lifetime with independent oracle: coordinator-created
     `udmabuf` + `dma_heap_system` sources and writeback target passed via
     `SCM_RIGHTS`; PRIME import to VKMS framebuffer and scanout; writeback
     full-frame XRGB8888 oracle exactly matches source; 32 reimports in the
     default run (500 in the campaign); overwrite after proven release verified
     exact (frame 14700); quarantine never reused; worker fds closed on kill;
     coordinator dma-buf survives; `virtio_gpu_prime_import=ENODEV` reported as
     a qualification gap.
  6. Syncobj and explicit sync: virtio-gpu binary + timeline syncobj
     (create/signal/query/wait/export/import/transfer with 16-entry pool cap
     refusal, all listed above) and cross-device out-fence→syncobj handoff;
     VKMS `IN_FENCE` acquire-before-sample against an unsignaled pending
     out-fence (`pre_signal_flip_event=none`, fence signals after acquire,
     post-signal `FLIP_COMPLETE`); exact capability gaps (VKMS syncobj
     `EOPNOTSUPP`, future timeline-point export `EINVAL`, vgem absent) are
     reported `UNSUPPORTED`, not hidden.
  7. Validation and faults: stale epoch, bounded/oversized message (4096 B),
     unexpected descriptor, duplicate and malformed completions rejected with
     unchanged state; post-reclamation stale-epoch and duplicate completions
     rejected; unsignaled-fence wait timeout/export error/signal recovery,
     coordinator unsignaled-fence rejection, bounded fence-wait timeout,
     pool exhaustion (dmabuf/FB/syncobj) and quarantine saturation (32-buffer
     cap, 33rd refused, reuse rejected, reclaimed) all verified; default
     `release_by_evidence=96 release_stale=0 reused_quarantined=0`; campaign
     `release_by_evidence=1500 release_stale=0 reused_quarantined=0`.
  8. Recovery and sustained campaign: seeded cycles across boundaries
     idle/submit/after_flip/retiring/handoff; restored frame A verified exact
     by writeback oracle plus flip/vblank/sequence/out-fence evidence, then
     distinct frame B verified exact over the same coordinator/worker epoch.
     Default `drm-court-1798207958`: 32 recoveries / 96 verified frames
     (boundaries idle=7, submit=7, after_flip=6, retiring=6, handoff=6) wall
     16,991 ms. Sustained `drm-court-1798207983` (`--court --count 500
     --max-seconds 280`, one long-lived coordinator): 500 recoveries / 1500
     verified frames (A=500, restored A=500, B=500; boundaries 100 each),
     oracle `exact_RGB_XRGB8888`, `client_connections=not_applicable_fixture`,
     `unexpected_reconnections=0`, `duplicate_rejected=500`,
     `stale_rejected=102`, wall 194,356 ms;
     `separate_metrics=guest_synthetic_fixture_not_authority` (coordinator
     fixture, not a Wayland client or authority; `not-R3`).
  9. Stress/resource bounds: seed `20261225`; default 32 requested/completed,
     court wall 16,991 ms (guest 21 s, container 23 s, serial 50,185 B, peak
     428,367,872 B, `oom_kill=0`, pids peak 29); 16-entry pools each for
     dmabuf/FB/syncobj saturated/refused-beyond-cap/reclaimed; quarantine
     `quarantine_ops=38`, peak 2 buffers/2,457,600 B, `reclaimed_by_fence=38`,
     pending 0, deferred 0; coordinator post-warmup FD growth 0 (bound 48),
     RSS growth 136 KiB (bound 131,072 KiB); worker FD max 8, RSS max 3,132
     KiB. Sustained: 500/500, court wall 194,356 ms (guest 197 s, container
     198 s, serial 442,131 B, peak 374,378,496 B, `oom_kill=0`, pids peak 9);
     `quarantine_ops=600`, peak 2 buffers/2,457,600 B,
     `reclaimed_by_fence=600`, pending 0, deferred 0; post-warmup FD growth 0,
     RSS growth 188 KiB; worker FD max 8, RSS max 3,044 KiB; latency
     distributions (TCG) in `item8_latency_stats`. Bounds: count 1..=4096,
     max_seconds 1..=300, guest timeout 300 s, container timeout 360 s.
- **Capability split (synthetic):** VKMS card0: atomic, page-flip, vblank,
  sequence, in/out fence, writeback exact (AR24,XR24,AB24,XR48,AR48,RG16),
  PRIME import/export of udmabuf and `dma_heap/system`; gaps: syncobj
  unsupported (`EOPNOTSUPP`), no CRC. virtio-gpu card1/renderD128: atomic,
  page-flip, vblank, out-fence/in-fence, binary+timeline syncobj incl. importing
  DRM out-fence; gaps: PRIME import of udmabuf/dma_heap `ENODEV`, no writeback,
  no CRC. Cross-driver `virtio_gpu→vkms` PRIME OK, `vkms→virtio_gpu` `ENODEV`;
  `dma_heap` only `system`; vgem absent; future timeline-point `HANDLE_TO_FD`
  `EINVAL` (alternative pending-out-fence path verified).
- **Test counts (final verification for this drm-court increment):** default
  `./lab/run test` PASS **80 passed + 1 ignored** = 36 lib + 6
  `authority_boundary` + 8 bench + 1 faults + 8 hostile + 21 integration
  (`test-1798208193`); `faults_extended` stays ignored and separately invoked.
  Feature lib tests `./lab/run shell -- cargo test --locked --offline
  --features drm-court --lib` PASS **39 passed** (36 + 3 new reclamation/ledger
  tests, `shell-1798207954`). `./lab/run faults` PASS 101/101 copy+arena
  (`faults-1798208224`); `./lab/run seam` PASS 1 probe + 6 boundary
  (`seam-1798208231`); `./lab/run gl-seam` PASS 5/5 (`gl-seam-1798208231`);
  focused `cargo test --test authority_boundary` PASS 6/6
  (`shell-1798208191`); `./lab/run drm-court` PASS default
  (`drm-court-1798207958`) and sustained 500 (`drm-court-1798207983`).
  `./lab/run bench` and the 100k extended court were `NOT RUN` in this batch
  (feature-gated court only; prior bench/`d56f290` unchanged).
- **Honest limits:** all court results are **SYNTHETIC VIRTUAL-KERNEL** evidence
  from VKMS and virtio-gpu in QEMU TCG. There is no physical GPU, real scanout,
  seat/logind/libseat, lock, production DRM worker, Wayland client in the guest,
  or R2/R3 claim. VKMS lacks syncobj and CRC; virtio-gpu cannot PRIME-import
  udmabuf/dma_heap; no vgem; future timeline-point export returns EINVAL. Dead-
  epoch reclamation uses fence evidence when both forwarded fences signal; the
  owner-death-no-reuse fallback (drop-only, never reuse) was not exercised in
  these runs (`reclaimed_by_owner_death=0`); the old cap-deferral path remains
  only as a fallback if reap/master reacquisition fails and is asserted zero.
  The sustained campaign is one seed/count (`500`, single coordinator) under
  TCG; the count bound 4096 is not exercised, and the 4 MiB serial cap bounds
  per-cycle receipt volume. TCG timings are not native performance. The guest
  lab exists only to qualify kernel-facing DRM semantics inside the bounded
  Docker lab and never touches the host.

## 16. M2(c) guest Smithay DRM stack seam contract (`drm-smithay-seam`)

- **Feature boundary:** `Cargo.toml` adds non-default
  `drm-smithay-seam = ["accelerated-seam", "drm-court", "dep:libc"]`; no new
  crates are fetched and `Cargo.lock` is unchanged. `src/backend/mod.rs` gates
  `drm_smithay_seam` behind `#[cfg(feature = "drm-smithay-seam")] pub mod
  drm_smithay_seam;`; `default = []` and the production authority/worker build
  remain free of renderer/DRM/EGL/GBM/seat code. `tests/authority_boundary.rs`
  adds `drm_smithay_seam_is_cfg_gated_and_only_under_backend` (now **7**
  boundary tests) checking the feature string, file location, exact cfg gate,
  and that no other `src` file references the module; the new module is excluded
  from the `drm_probe`/`drm_court` reference loops because it imports their
  guest helpers. The seam module is **guest-only experimental code**, never
  linked into the default build or promoted to a production backend.
- **Commands and wiring:** `pikes drm-smithay-seam` runs the coordinator and
  rejects positional arguments; `pikes drm-smithay-seam-worker --sock-fd FD
  --epoch N --frame N` is the guest-internal replaceable worker (missing/unknown
  arguments rejected). Because the immutable guest initramfs always invokes
  `pikes drm-probe`, the staged `/mnt/runtime/court-config` with
  `mode=smith-seam` selects the seam coordinator; absent that mode the existing
  `drm-court` probe/court behavior is unchanged. `./lab/run
  drm-smithay-seam` (no flags; unknown flags fail) is a separate bounded offline
  entry point reusing the `drm-court` guest pins/boot/timeout/receipt patterns.
  It builds `--locked --offline --features drm-smithay-seam --bin pikes`, stages
  the binary + its `ldd` closure and Mesa runtime roots (`libEGL.so.1`,
  `libEGL_mesa.so.0`, `gbm/dri_gbm.so`, `dri/libdril_dri.so`, glvnd
  `50_mesa.json`, driver symlinks) read-only on the 9p share, writes
  `mode=smith-seam`, boots the same pinned QEMU TCG guest and extracts
  `PIKES-DRM*` receipts. The immutable guest image and `lab/guest.lock` are
  **unchanged**; guest-ramfs symlinks `/usr/lib/dri`, `/usr/lib/gbm`,
  `/usr/share/glvnd/egl_vendor.d`, `/etc/glvnd/egl_vendor.d` are created inside
  the disposable guest VM. Verdict is `PASS` only for `seam_result=PASS` (or
  explicit `NEGATIVE` with `probe_exit=0`), requiring container/QEMU/probe exit
  0 and a non-oversize serial log; timeout, harness failure, nonzero exit,
  oversize serial or missing/other result is `FAIL`.
- **Bounds:** QEMU `-accel tcg`, `-m 512M`, `-smp 2`, `-net none`, no KVM, no
  host devices/privileged container; guest timeout 300 s and container timeout
  360 s (`PIKES_GUEST_TIMEOUT`/`PIKES_DRM_COURT_TIMEOUT`); serial cap 4 MiB;
  bounded `SOCK_SEQPACKET` messages (`MSG_MAX=4096` bytes, at most 8 fds) and
  bounded waits (60 s message, 5 s vblank/fence). The fixture is bounded to
  **two simple commits (frames A `0x51a7` and B `0x51a8`, 640×480 XRGB8888) and
  one worker kill/reacquire cycle**; it is not a general compositor or a
  sustained campaign.
- **Coordinator/worker ownership and guest-only session:** the coordinator holds
  **no DRM file descriptors or master** (asserted
  `coordinator_drm_fds=OK none`). It owns the independent writeback oracle
  target and a foreign dma-buf fixture (both `dma_heap/system`) and passes them
  to each worker via `SCM_RIGHTS`; it survives worker epochs and verifies pixels.
  Each replaceable worker process owns the DRM fd/master, `GbmDevice`,
  `EGLDisplay`/`GlesRenderer` and `DrmCompositor`. `GuestSession` implements
  Smithay's `Session` for the disposable uid-0 guest by opening the DRM node
  directly, reporting active, and returning unsupported for `change_vt`; DRM
  master is still acquired via Smithay's `Device::acquire_master_lock` ioctl.
  This is deliberately **not** the production seat path: `LibSeatSession` (or
  logind) would grant device open + master through seatd/logind, deliver
  `PauseSession`/`ActivateSession` events for VT switches and device reset, and
  manage session activation. That path, VT switching, lock/input and a real
  session bus are not present or verified here. Compile assertions record
  `GlesRenderer: !Send + !Sync`, `DrmDeviceFd: Send + Sync`, `DrmDevice:
  Send + Sync` (empirical for pinned 0.7.1) and existing `LibSeatSession: !Send`,
  so renderer construction/use stays inside the worker process.
- **Seam behavior and oracle:** workers open VKMS `card0`, construct
  `DrmDeviceFd`/`DrmDevice` (`atomic=true`, connector 53, crtc 45, 640×480) and
  build the renderer over candidate nodes in order `renderD128 → card1 → card0`.
  On `renderD128` GBM/EGL constructs but GBM buffer allocation fails `EACCES`
  (`errno=13`) and is recorded as `UNSUPPORTED`; `card1` (virtio-gpu primary)
  succeeds. `DrmCompositor` uses `GbmAllocator<DrmDeviceFd>`, `cursor_gbm=None`,
  color formats `[Xrgb8888]`, `renderer_formats` from
  `Bind<Dmabuf>::supported_formats`, and a custom `SeamExporter`
  (`ExportFramebuffer<GbmBuffer>`) that imports each exported GBM dma-buf into
  the VKMS `DrmDeviceFd` via `PRIME_FD_TO_HANDLE` + `ADDFB2` (stock
  `GbmFramebufferExporter` assumes same-node GBM/KMS; the cross-driver
  virtio-gpu→VKMS PRIME path is what the guest supports). Smithay's
  `render_frame`/`queue_frame`/`frame_submitted` perform the presentation commit;
  vblank comes from `DrmDeviceNotifier` (`DrmEvent::VBlank`). The VKMS writeback
  connector (47) captures the CRTC framebuffer that Smithay committed (read via
  `GETCRTC` only as an oracle helper) into the coordinator's dma-buf; the
  coordinator requires a full-frame exact XRGB8888 match (307,200 pixels). Raw
  ioctls are used only for the oracle/verification helper and PRIME import of
  the writeback target, never to bypass Smithay's presentation path.
- **Observed seam facts (latest `drm-smithay-seam-1798209206`, synthetic):**
  `ok=48 unsupported=2 failed=0`, court wall 5,581 ms; guest 9 s, container
  12 s, serial 11,596 B, container peak 1,063,137,280 B, `oom_kill=0`, pids
  peak 29. Steps (a) DRM device/master, (b) renderer on `card1` (with
  `renderD128` allocation `EACCES` recorded), (c) atomic `DrmCompositor` commit
  + exact writeback oracle for A/B, and (d) kill/reacquire + DMA-BUF/process
  probes pass. Explicit gaps: Smithay 0.7.1 `DrmEvent` exposes vblank/error only
  and has no out-fence reporting API (VKMS `syncobj_cap=0`, `needs_sync=true`;
  the writeback out-fence is a raw oracle-helper property); foreign
  `dma_heap/system` dma-buf import through `GlesRenderer` fails (`Failed to
  convert between dmabuf and EGLImage`); same-device GBM dma-buf import works;
  coordinator dma-buf storage survives worker death; no production seat/logind,
  no protocol integration, no physical scanout.
- **Validation and honest limits:** latest lab verification: default
  `./lab/run test` PASS **81 passed + 1 ignored** (`test-1798209227`); focused
  `authority_boundary` PASS **7/7** (`shell-1798209258`); feature
  `drm-smithay-seam` clippy PASS (`shell-1798209225`) and combined
  `drm-court accelerated-seam` clippy PASS (`shell-1798209226`); `seam` PASS 1
  probe + 7 boundary (`seam-1798209258`); `gl-seam` PASS 5/5 + lib/boundary
  (`gl-seam-1798209258`); default `drm-court` PASS both
  (`drm-court-1798209268`); `drm-smithay-seam` PASS
  (`drm-smithay-seam-1798209206`). All guest evidence is **SYNTHETIC
  VIRTUAL-KERNEL** (VKMS + virtio-gpu in QEMU TCG) and **guest-only**; TCG
  timings are not native performance. It does **not** prove physical GPU/scanout,
  R2/R3, `LibSeatSession`/logind/seatd/VT/lock/input, Smithay out-fence capture,
  `linux-dmabuf`/`linux-drm-syncobj-v1` protocol integration, or a production DRM
  worker; no such claim is made and the production path remains distinct.

## 17. M1 headless synthetic seat/input contract

- **Globals/versions:** one `wl_seat` global, version **5**. Advertises only
  `capability` bits `pointer` (1) and `keyboard` (2); `touch` (4) is
  deliberately omitted. Clients binding v2+ receive seat `name`
  `pikes-seat0` before `capabilities`; v1 clients do not receive `name`;
  v4+ keyboards receive `repeat_info` (rate 25, delay 600 ms); v5 pointers
  receive `frame`. Events are emitted only when the bound resource version
  permits them. `wl_keyboard`/`wl_pointer` objects inherit the bound seat
  version (≤ 5).
- **Implemented requests/events:**
  - `wl_seat`: `get_pointer`, `get_keyboard`, `release` (v5); events `name`
    (v2), `capabilities`. `get_touch` is rejected with
    `wl_seat.missing_capability` and terminates the offending connection.
  - `wl_keyboard` v5: `release` (v3); events `keymap` (`XKB_V1`), `enter`,
    `leave`, `key` (pressed/released only; no v10 repeated state), `modifiers`,
    `repeat_info` (v4).
  - `wl_pointer` v5: `release` (v3), `set_cursor` (role check and latest
    enter-serial gate; cursor image not rendered in headless output); events
    `enter`, `leave`, `motion`, `button`, `axis`, `frame` (v5). `axis_source`,
    `axis_stop`, `axis_discrete` and `warp` are not emitted; touch, grabs,
    data-device, relative-pointer and lock protocols are absent.
- **Keymap (D175 keymap descriptor):** the authority owns a retained
  validated XKB keymap descriptor (`src/session/keymap.rs`) written
  NUL-terminated into a sealed memfd and sent with `wl_keyboard.keymap`
  (`XKB_V1`, size includes the NUL). Each send opens an independent file
  description of the sealed memfd so clients do not share file offsets. The
  lazy fallback is a self-contained expanded US keymap (letters/digits/basic
  punctuation, navigation/editing, F1..F12, Print/Pause/Menu, keypad,
  Shift/Control/Alt/Mod4 including Super, and common media/brightness/touchpad
  keys; `ONE_LEVEL`/`TWO_LEVEL` and `modifier_map` for Shift/Lock/Control/
  Mod1/Mod2/Mod4), validated with `xkbcli compile-keymap` (rc=0). A trusted
  admitted input source with the keyboard capability and current epoch may
  stage a keymap through bounded `keymap <total> <offset> <hex>` chunks
  (≤256 KiB, ≤900 decoded bytes per chunk; offset 0 starts a transfer and
  later chunks must match the exact next offset and total, per §88/D187);
  only a complete valid text is atomically installed, invalid/oversized/
  interrupted input retains the last-known-good descriptor, and the
  descriptor/modifier map survive keyboards and worker replacement. Modifier role masks are resolved from the installed keymap's
  `modifier_map` declarations (`Shift`=1, `Control`=4, `Mod1`=8, `Mod4`=64;
  absent declarations yield no mask) and canonicalized for authority binding
  dispatch, so SUPER bindings continue to work with installed US/de keymaps.
  Pikes links no XKB library and ships no full system XKB layout database,
  compose rules, dead keys, multi-layout groups or LED state; keycodes are
  forwarded unchanged as synthetic evdev codes. This remains a deliberately
  bounded keymap descriptor, not a general layout engine.
- **Focus policy (authority-owned, deterministic):**
  - Keyboard focus is the most recently **mapped** xdg_toplevel, where mapped
    means a successful buffer commit while the surface holds `xdg_toplevel`.
    Repeated commits to an already-mapped toplevel do not steal focus. When a
    toplevel is unmapped/destroyed/role-destroyed/disconnected, focus falls
    back to the next most recent still-mapped toplevel, else none. Focus
    transitions emit `wl_keyboard.leave` (old surface, when still alive)
    before `enter` (new surface) and a `modifiers` event after `enter`. (This
    is the default unmanaged mode. With `--wm` enabled, keyboard/pointer
    focus and interactive geometry are owned by the minimal WM in §21; the
    same leave-before-enter/modifiers/serial rules apply.)
  - Pointer focus is output-space hit-testing over mapped xdg_toplevel
    geometry in the same stacking order as the software compositor (higher
    `SurfaceKey` = top). Output bounds are `[0,320) × [0,240)`; the pointer
    starts at `(-1,-1)` so no surface has pointer focus until a synthetic
    motion enters a mapped toplevel. Focus changes emit `leave` before `enter`;
    same-surface motion emits `motion`. Pointer `enter`/`motion` coordinates
    are surface-local fixed-point pixels relative to layer `(x,y)` (currently
    `0,0`).
  - All seat/keyboard/pointer serials are allocated by the authority
    (`InputState::next_serial`), nonzero and monotonically increasing (wrapping
    with 0 skipped). `keys` in `wl_keyboard.enter` is the current authority
    physical keys-down set encoded as native-endian `u32` bytes.
  - **Physical held state vs protocol delivery:** keys, pointer buttons and
    modifiers are physical, seat-wide authority state and every
    press/release/modifier transition updates it even while no surface/client
    has focus; focus only gates protocol event delivery. Releases injected
    while unfocused therefore clear `keys_down`/`pointer_buttons` (duplicate
    presses remain `duplicate`, releases with no prior press remain `ignored`,
    bounds ≤ 32 keys / ≤ 16 buttons unchanged). `wl_keyboard.leave` carries
    only serial+surface; `wl_keyboard.enter` reports the current physically
    held keys (accurate: empty after an unfocused release, or the actually held
    keys when focus moves during a physical hold) followed by current
    modifiers. No per-client held state exists to leak. Pointer buttons follow
    the same rule (`wl_pointer.enter` has no button array; unfocused releases
    leave the physical set clear so the next focused client starts clear).
    Touch is not advertised; axis/wheel events are stateless (no held axis
    state) and delivered only to pointer focus. Focus policy is unchanged.
- **Synthetic injection (test-only control hook, no host devices):** commands
  `synthetic-key`, `synthetic-modifiers`, `synthetic-pointer-move`,
  `synthetic-pointer-button`, `synthetic-pointer-axis` on the private
  `ctl.sock` (same gating convention as `arm-output-fault`: compiled into the
  lab session binary, reachable only through the private runtime control
  socket, not a public protocol/CLI API). No `/dev/input`, evdev, libinput,
  udev or seat manager is read or linked by the authority. Every command is
  synthetic and bounded: keys `≤ 0x3ff`, buttons `≤ 0xffff`, pointer
  coordinates `[-4096,4096]`, axis value finite with `|v| ≤ 4096`, at most 32
  keys and 16 buttons down, at most 16 keyboard and 16 pointer objects per
  connection, and mapped input toplevels capped at 32. Commands are applied
  synchronously in the authority loop; responses report `applied` (physical
  state changed and the focused client receives the protocol event),
  `no-focus` (physical state changed, but no matching focus so no protocol
  event may be sent), `duplicate`, `limit`, `ignored`, or `err`, counted in
  `synthetic_input_events` / `synthetic_input_ignored` /
  `synthetic_input_rejected`. Physical press/release/modifier updates apply
  even when unfocused (an unfocused release clears the held key/button), so a
  later focused client cannot inherit phantom held state; key/button protocol
  events are emitted only with the matching focus and duplicate/limit/ignored
  transitions change nothing and emit nothing. `synthetic_input_events` counts
  applied commands; `no-focus` state changes increment the authority state
  generation and count in the ignored/no-focus counter.
- **Worker independence:** focus, keys/modifiers/buttons, pointer position,
  serials and seat protocol objects are authority state and are not reset or
  forwarded to the presentation worker. Worker failure/replacement does not
  disconnect the seat or lose focus; synthetic injection is handled on the
  control path without waiting for worker IPC, including while a worker is
  stalled at a fault barrier or killed. Client disconnect removes that
  connection's seat objects and focusables and reconciles focus to remaining
  clients in the same loop iteration (`drain_disconnects`).
- **Explicit non-claims:** no physical input devices/hotplug, no evdev/libinput/
  logind/seatd, no touch, no full XKB layout database/key repeat timers, no
  grabs/window-manager focus policy, no cursor image rendering, no nested/
  physical presentation. While M1.4 lock mode is active, the same pure input
  routing is restricted to lock surfaces and ordinary focus is cleared (§25);
  lock protocol/state is not part of the §17 seat contract. Only
  `tests/input.rs`, `tests/session_lock.rs` input coverage plus the core input
  unit tests establish these contracts.

## 18. Bounded structured diagnostic journal contract

- **Module/purity:** `src/core/journal.rs` lives inside the pure core and
  inherits `#![deny(unsafe_code)]`. It has no I/O, clocks, protocol handles,
  renderer handles, file descriptors, locks or allocation on the record path.
  The journal is observational metadata only; recording at an event point does
  not change session state, effect order, recovery, callbacks, snapshots or
  protocol behavior.
- **Closed record schema:** every record is fixed size
  `JournalRecord { seq: u64, epoch: u64, state_generation: u64,
  kind: JournalKind, a: u64, b: u64, c: u64, d: u64 }`. `seq` starts at 1 and
  increases per attempted record; `epoch` is the worker generation; `state_generation`
  is the authority's non-decreasing state generation (incremented on accepted
  core transitions and input state changes). `JournalKind` is the closed enum
  below; `a..d` are kind-specific bounded scalars (unused fields are zero).
  There is no string, byte blob, path, FD, pixel, keycode, keysym, button,
  coordinate, clipboard, credential or environment field; opaque identifiers
  are the authority's numeric connection/epoch/sequence ids. Fault names,
  failure reasons, output stages, snapshot rejection reasons, input command
  kinds/outcomes, seat event kinds, IPC rejection categories and spawn refusal
  reasons are mapped to closed code enums before recording.
- **Event kinds and field layout (`a`, `b`, `c`, `d`):**
  - `client_connected`: connection; `client_disconnected`: connection.
  - `worker_spawn_scheduled`: attempt, backoff_ms;
    `worker_spawned`: attempt, fault code;
    `worker_spawn_failed`: failure code;
    `worker_spawn_refused`: refusal code, output_epoch;
    `worker_ready`: epoch; `worker_failed`: failure code, detect_us;
    `worker_retired`: failure code, killed flag (0/1).
  - `epoch_advanced`: from epoch, to epoch.
  - `restoration_started`: seq, watermark, layer count;
    `restoration_completed`: seq, detect_us, recover_us.
  - `output_establish_failed`: stage code, epoch;
    `output_invalidated`: epoch.
  - `stale_rejected`: seq, epoch; `duplicate_ignored`: seq.
  - `snapshot_rejected`: rejection reason code;
    `snapshot_budget_refused`: live bytes, budget bytes;
    `commit_rejected`: `StateError` code.
  - `ipc_rejected`: rejection reason code.
  - `outbound_queue_full`: queued count;
    `outbound_queue_dropped`: dropped count.
  - `worker_fault_injected`: fault code; `fault_released`: 0/1.
  - `input_focus_changed`: mask (1 keyboard, 2 pointer), keyboard focused
    opaque connection id (0 none), pointer focused opaque connection id;
    `input_injection`: input command kind code, outcome code;
    `input_rejected`: input command kind code;
    `seat_lifecycle`: seat event code, count;
    `wm_scene_transaction`: outcome code (1 accepted, 2 deferred, 3 coalesced),
    accepted scene generation. Keycodes, buttons, modifiers, coordinates and
    keysyms are never recorded.
  - `kind` labels in the control response are static `&'static str` values from
    the closed enum, not stored data.
- **Ring bounds and overflow:** the in-memory ring is a fixed preallocated
  `[Option<JournalRecord>; JOURNAL_CAPACITY]` with `JOURNAL_CAPACITY = 128`.
  Recording writes one slot in place (allocation-free) with overwrite-oldest
  policy when full. `journal_total` counts all attempted records,
  `journal_dropped` counts records evicted by overwrite, and
  `journal_stored = journal_total - journal_dropped <= 128`. The fixed record
  and fixed ring bound memory; no unbounded growth exists. The read path
  (`Journal::snapshot(limit)`) returns at most `min(limit, 64)` most recent
  retained records in chronological order (`MAX_SNAPSHOT_RECORDS = 64`) and
  reports `omitted`/`truncated` plus the oldest/newest stored sequence; only
  the bounded read path allocates.
- **Private control hook (`journal`):** the test/control hook is the private
  `ctl.sock` command `journal` (no arguments; extra arguments return `err
  usage: journal`, unknown commands return `err unknown command`). It is not a
  public protocol/CLI API. The response is ASCII and bounded: `ok`, header keys
  `journal_capacity`, `journal_total`, `journal_dropped`, `journal_stored`,
  `journal_omitted`, `journal_truncated`, `journal_oldest_seq`,
  `journal_newest_seq`, `journal_returned`, at most 64 `record seq=... gen=...
  epoch=... kind=... a=... b=... c=... d=...` lines, and `end`; responses over
  `MAX_CONTROL_RESPONSE_BYTES = 32 KiB` are replaced with `err response too
  large`. Status also exposes `journal_capacity`, `journal_total`,
  `journal_stored`, `journal_dropped`.
- **Nonblocking guarantee:** control connections are nonblocking, incrementally
  read/written from the event loop and bounded to 8 pending connections;
  per-iteration accept/service/write budgets, round-robin slot service and
  monotonic idle/lifetime deadlines with bounded deadline reaping (contract §6)
  keep sustained connection churn from monopolizing an event-loop iteration, so
  a partial command line, stalled reader, idle connection or oversized line
  cannot stall Wayland dispatch, input injection or presentation. Tested by
  `tests/journal.rs` and `tests/input.rs`.
- **In-memory only decision:** this increment implements no disk sink. The
  journal is intentionally the smallest correct step: an in-memory bounded ring
  with no file paths, no blocking writes, no writer thread and no on-disk
  sensitive-data path. Any future sink must be background/bounded, drop rather
  than block and be proven off the input/presentation/protocol paths. There is
  no diagnostic process, diagnostic IPC, model proposal/action enum validation,
  LLM, HTTP, network or arbitrary-command interface in this increment.
- **Explicit non-claims:** the journal is observational metadata, not proof of
  physical presentation or recovery (verified pixel/epoch/PID oracles remain
  the evidence); it does not implement adaptive/model repair, persistence,
  disk logging, credential/clipboard handling or a diagnostic sandbox.

## 19. Integrated guest session court contract (`drm-session-court`)

- **Scope and non-claims:** a feature-gated, **guest-only** synthetic
  integration court (`drm-session-court = ["drm-court", "dep:libc",
  "dep:wayland-client"]`, no new crates, `Cargo.lock` unchanged) inside the
  existing bounded QEMU TCG guest (VKMS `card0`, virtio-gpu `card1`/
  `renderD128`, 512 MiB/2 vCPU, `-accel tcg`, no KVM, no host devices, no
  network, read-only 9p staging, serial cap 4 MiB, guest timeout 300 s). The
  joined path is: **real Wayland client process → persistent production Pikes
  authority → authority-spawned replaceable guest DRM worker (production
  worker IPC/supervision) → VKMS atomic KMS + writeback → independent writeback
  oracle process**. All results are **synthetic virtual-kernel** evidence; no
  physical GPU/R2/R3, no production DRM backend promotion, no seat/logind/VT/
  lock integration, no protocol-level `linux-dmabuf`/`linux-drm-syncobj-v1`,
  and no zero-copy claim. The worker composes committed snapshots by copying
  them into a fresh VKMS dumb buffer (honest CPU compose; no client SHM or
  dma-buf import on the scanout path).
- **Processes and roles (all separate OS processes in the guest):**
  - *Coordinator* (`pikes drm-session-court`, selected by staged
    `mode=session-court`): holds **no DRM descriptor/master** (asserted before
    the campaign), spawns the oracle, the production authority and the real
    client, drives seeded cycles, verifies authority/oracle/evidence invariants,
    and kills only the named worker epochs.
  - *Persistent authority*: the unmodified production `pikes session` with
    `--presenter guest --snapshot-transport copy --worker-stall-ms 30000
    --worker-retire-grace-ms 3000`. It owns accepted client connections,
    protocol objects, committed scene/snapshots, focus, epochs, recovery,
    journal and the production worker spawn/supervision path. The only
    production change is a neutral `PresenterMode::Guest` selector string
    (`--presenter guest` in spawn and status); no DRM/EGL/GBM/seat token
    enters production modules (`tests/authority_boundary.rs`).
  - *Replaceable guest worker*: spawned by the authority's existing
    `spawn_worker` as `pikes worker --ipc-fd .. --epoch .. --output-fd ..
    --import-transport copy --presenter guest` with the `PIKES_DRM_SESSION_*
    environment inherited from the authority. It uses the production
    authority↔worker `SOCK_SEQPACKET` IPC (`Hello`/`Present`/`Remove` →
    `Ready`/`Presented`, epoch/sequence validation, sealed snapshot memfds on
    `copy`, bounded outbound queue, restoration watermark). It owns its DRM
    fd, DRM master, framebuffers and VKMS commits; it does not touch authority
    state or client sockets.
  - *Real Wayland client* (`pikes drm-session-client --socket PATH`): uses
    `wayland-client 0.31.14` (same pinned version as the dev-dependency) over
    the guest Wayland socket; binds compositor/`xdg_wm_base`/`shm`/`seat`, creates
    an `xdg_toplevel`, allocates a 160×120 XRGB8888 memfd pool, waits for
    configure/keymap/keyboard capability, commits deterministic frames, waits
    for frame callback and `wl_buffer.release`, records focus enter/leave and
    key events, and **after release overwrites its SHM backing without
    committing** to exercise the overwrite contract. It never reconnects; its
    connection identity is verified through authority status/journal
    (`accepted_connections`, `active_connection_ids`) plus its own PID/surface
    stability, not by a client-side belief.
  - *Independent oracle* (`pikes drm-session-oracle --socket PATH --width
    640 --height 480`): separate process that allocates/maps its own
    `dma_heap/system` buffer, computes expected pixels from the documented
    client formula and production background constant, clears the buffer to
    zero on every worker handshake (`worker_bind ... cleared=yes`, epoch
    recorded), hands only a duplicated dma-buf fd to the worker over a private
    `SOCK_SEQPACKET` endpoint for VKMS writeback output, and maps/reads the
    kernel-written pages itself with `DMA_BUF_SYNC_READ` after verifying a
    full 640×480 frame (`VERIFY_OK ... checked=307200`).
- **Fixture formulas (shared contract, independently implemented):** client
  pattern for frame `f` over its 160×120 surface at origin: `b = x + 7f`,
  `g = y + 13f`, `r = 29f + 17`, `X = 0xff`; remaining output pixels are the
  production background `[0x20, 0x18, 0x10, 0xff]`. Expected frames are
  computed in the oracle, never read from the worker or authority.
- **Worker DRM ownership, commit path and retirement evidence:** the worker
  opens VKMS `card0`, calls `SET_MASTER`, enables atomic/universal-planes/
  writeback client caps, resolves the modeset plan, requires `OUT_FENCE_PTR`
  and `WRITEBACK_OUT_FENCE_PTR`, PRIME-imports the oracle's writeback dma-buf
  into a persistent writeback framebuffer (`GETFB2` metadata checked), and
  composes each committed scene into a fresh dumb source framebuffer followed
  by `ADDFB`/`GETFB2` validation. Each frame uses **two real atomic commits**:
  1. *scanout phase* — primary plane/CRTC/mode commit with `PAGE_FLIP_EVENT` +
     `NONBLOCK` + `ALLOW_MODESET` and `OUT_FENCE_PTR` (no writeback connector);
     waits `FLIP_COMPLETE`, `VBLANK` and signaled CRTC out-fence. The `submit`
     kill boundary is placed immediately after this commit submission and
     before completion.
  2. *capture phase* — re-commits the same scanned-out framebuffer with the
     writeback connector (`CRTC_ID`, `WRITEBACK_FB_ID`,
     `WRITEBACK_OUT_FENCE_PTR`) and CRTC out-fence; waits `FLIP_COMPLETE`,
     `VBLANK`, signaled CRTC out-fence and signaled writeback out-fence.
  **Attempt classification (D38):** a failed attempt is strictly classified
  by ownership state. An error before or from the atomic commit ioctl (commit
  rejected; nothing accepted) is `BeforeCommit`: it may retry within the
  bounded budget (`MAX_PRESENT_ATTEMPTS=3`, 50 ms delay) and records
  `kind=retry epoch=.. seq=.. frame_seq=.. attempt=N phase=scanout|capture
  class=before_commit before_commit_retries=N reused_pending=0 hit=..`; when
  all bounded attempts fail it records `kind=retry_exhausted ... attempts=3
  before_commit_retries=3 reused_pending=0 retire_evidence=none
  fatal_epoch=yes` and exits with no prep/retire/ack evidence. Every error
  after a successful atomic ioctl (missing returned CRTC/writeback fence
  descriptor, flip/vblank wait timeout or error, fence poll error or
  unsignaled fence, `WAIT_VBLANK` error, `CRTC_GET_SEQUENCE` error or inactive
  CRTC) is `AfterCommit`: submission may have been accepted and completion is
  uncertain. It is fatal for the epoch and MUST NOT retry, MUST NOT reuse or
  explicitly release the pending/quarantined framebuffer or the previous
  framebuffer, and records `kind=uncertain ... class=after_commit
  quarantined_fb=FB reused_pending=0 retire_evidence=none fatal_epoch=yes
  after_commit_uncertain=1 hit=..` with no prep/retire/ack evidence for the
  failed frame; the worker exits, `Drop` skips explicit RMFB/GEM_CLOSE, and
  the kernel owns cleanup when the DRM fd closes (owner-death-no-reuse). The
  authority supervisor replaces the epoch and restores the committed scene.
  Only after both phases succeed does the worker write `kind=prep` evidence
  (`flip_event=FLIP_COMPLETE vblank=VBLANK out_fence=signaled
  wb_fence=signaled gate=flip+vblank+out_fence attempts=1..=3`) and retire
  the previous source framebuffer: `RMFB`, then a `GETFB2` probe that must
  return the **exact `ENOENT` errno** as proof of absence (a successful
  `GETFB2` means still present; any other errno is a failed check and MUST NOT
  be treated as retirement), then `DESTROY_DUMB`. A failed check writes
  `kind=retire_rejected ... verdict=rejected getfb2_result=present|err(errno=N)
  evidence=rejected fatal_epoch=yes` and fails the epoch with no retire/ack
  evidence. Only after all three retirement steps succeed does the worker
  write `kind=retire ... retired_fb=.. getfb2_after_rmfb=ENOENT
  gate=flip+vblank+out_fence gate_ok=yes live_fbs<=2 reused_pending=0`. No
  framebuffer is released while a flip/out-fence may be pending; stale or
  duplicate completion evidence never retires or reuses resources. On worker
  kill the process owns its DRM fd; SIGKILL closes it and the kernel owns
  dead-epoch cleanup; every replacement worker allocates fresh framebuffers
  and never reuses previous-epoch storage. On a deadline the authority marks
  the old epoch retired and a new epoch re-acquires master and restores the
  authority's committed scene.
- **Fence-retirement closure and bounded retries (D31/D38):** Smithay 0.7.1
  `DrmEvent` exposes no out-fence API (`docs/decisions.md` D31); the guest
  worker uses the direct DRM ioctl path to capture atomic `OUT_FENCE_PTR` and
  `WRITEBACK_OUT_FENCE_PTR` descriptors and gates retirement/reporting on both
  fences being signaled. Bounded retry (max 3 attempts, 50 ms delay,
  flip/vblank wait 2000 ms, fence wait 1200 ms, vblank `EINVAL` retry ≤500 ms)
  applies **only to `BeforeCommit`** errors and never releases any framebuffer
  (`attempts` recorded in prep evidence; `present_attempts_gt1` in the
  summary). `AfterCommit` uncertainty is never retried and never produces
  retirement/ack receipts (see above).
- **Deterministic guest fault matrix and tests-only scalar oracle (D38):**
  `./lab/run drm-session-court --fault-matrix` (staged `fault_matrix=1`; the
  default run leaves the spec file empty and keeps default receipts
  unchanged) reads a bounded guest-only spec once per worker epoch from the
  file named by `PIKES_DRM_SESSION_FAULT` (`epoch`, `frame_seq`, `phase`,
  `attempts`, `kind`; feature-gated under `drm-session-court`, no production
  effect, no host access). It deterministically exercises: before-commit
  retry (scanout and capture), bounded before-commit exhaustion, missing CRTC
  and writeback out-fence descriptors, delayed `FLIP_COMPLETE` and `VBLANK`
  bounded-wait timeouts, unsignaled CRTC out-fence bounded timeout, fence poll
  error, `WAIT_VBLANK` ioctl error, `CRTC_GET_SEQUENCE` error, unexpected
  `GETFB2` `EIO` that must reject retirement, and simulated still-present
  `GETFB2`. Each case records non-zero hit counts and asserts BeforeCommit
  retries are safe/bounded, AfterCommit never retries/reuses/claims retirement
  and records no fake prep/retire/ack, rejected retirement records no
  retirement evidence, device/fence errors do not panic or corrupt authority
  state, failed epochs are replaced by the real authority supervisor with
  exact-oracle restored and follow-up frames, stale/duplicate counters are
  unchanged, and FD/RSS stay bounded. The injected missing-writeback-fence
  case performs a bounded drain of the accepted capture commit before epoch
  exit so the separate documented VKMS composer limitation is not triggered;
  it still classifies the missing descriptor as AfterCommit uncertainty and
  does not claim that the VKMS kernel limitation is solved. In
  `src/backend/software.rs`, `#[cfg(test)]` tests only add a simple per-pixel
  scalar reference renderer (explicit channel/alpha handling and clipping; no
  shared helpers with the optimized compositor, not compiled into production
  binaries) and cross-check optimized full/damage compose, covered-skip,
  XRGB alpha forcing, empty-damage skip-publish and geometry checks across
  varied widths/strides/offsets/damage rects/layer orders/pixel patterns,
  including chunk/offset/alpha cases that would catch a masked row-copy bug.
- **Observed VKMS kernel limitation and mitigation:** killing a client while a
  VKMS writeback composer job is still pending can trigger a kernel fault in
  `vkms_composer_worker` and permanently wedge writeback out-fences for that
  boot (observed in diagnostic artifact `drm-session-court-1798215852`; see
  D36). Splitting the scanout commit (where `submit` kills land) from the
  later capture commit means a killed epoch never has an in-flight writeback
  job, while every displayed frame still carries real kernel writeback and
  writeback out-fence evidence. This is a synthetic VKMS constraint, not a
  production DRM behavior claim. **Writeback-health limitation (D39):** the
  scheduled `submit` kill boundary avoids the faulty writeback-pending window;
  it is **not** recovery from an arbitrary worker SIGKILL/close inside that
  window. The deterministic guest reproduction
  (`./lab/run drm-wb-crash`, staged `mode=wb-crash`, 13 fixed fresh-guest
  cases) observed: a client SIGKILL/close while a VKMS writeback capture job
  is pending (immediate or after flip) leaves scanout healthy but permanently
  wedges writeback out-fences for that boot (`capture1/2 wb_fence=no` after
  1500 ms, `writeback_recovered_later=no`), with no kernel oops/WARN/taint in
  those single-shot runs; killing after a vblank (`at_vblank`), draining the
  writeback fence before close, or keeping the source framebuffer owned by a
  separate keeper process avoids the wedge; master drop, target dma-buf fd
  lifetime, dumb vs dma_heap target, keeper owning only the writeback fb, and
  a blocking writeback-connector-disable commit do not. The older recorded
  `vkms_composer_worker` oops is not reproduced by these single-shot points and
  remains an unverified stress/secondary fault; a kernel fix was NOT RUN
  (immutable guest pins, no kernel source/build tree in the 4 GiB/2 CPU lab).
  Therefore the court's writeback-oracle verification depends on VKMS
  writeback health for that boot: if writeback wedges, scanout-only evidence
  may remain possible but writeback-oracle verification cannot be claimed.
  The court does not hide or retry around a wedged kernel; it changes no
  production state machine and makes no arbitrary-crash-recovery or kernel-fix
  claim. **Keeper workaround validation (D43/§22):** the guest-only
  source-framebuffer keeper workaround is validated only in the synthetic
  guest fixture (`drm-session-court --keeper-pending` and the 5 added
  `drm-wb-crash` keeper cases); the default court still avoids the pending
  window by design and does not claim arbitrary-crash recovery. The keeper is a
  guest test workaround, not production architecture; an explicit
  writeback-connector-disable commit while pending still wedges even with a
  keeper source fb, and the kernel limitation remains unfixed upstream.
- **Oracle independence boundary:** the oracle's verification logic and
  expected pixels are independent of the worker/authority; it owns the writeback
  buffer pages/mapping and clears them on every worker handshake, so restored
  frame verification cannot pass on stale pixels and repeated verification
  without a new write is rejected (`VERIFY_FAIL reason=duplicate_verify...`).
  The worker supplies the writeback framebuffer target fd (PRIME import) and
  commits; a malicious worker still holds a writable dma-buf fd (Linux dma-buf
  has no read-only fd variant) and could in principle write the shared pages
  itself. This court therefore proves the real client→authority→worker→VKMS→
  writeback→oracle data path and the oracle's independent pixel computation/
  page ownership, **not** an adversarial security boundary against a
  compromised worker.
- **Kill boundaries and fault schedule:** deterministic seeded cycle stage
  rotation `idle`, `submit`, `after_flip`, `retiring`, `handoff` (default
  campaign); the separate `--fault-matrix` mode executes the deterministic
  worker fault cases above without changing default campaign behaviour:
  - `idle`: after verified frame A is observed in the oracle, kill the idle
    worker.
  - `submit`: arm boundary, client commits A, worker reaches the scanout-phase
    commit submission, kill before flip/vblank/fence completion.
  - `after_flip`: kill after flip+vblank+out-fence/writeback evidence and
    `prep` evidence, before retirement.
  - `retiring`: kill after previous framebuffer retirement and `retire`
    evidence, before `Presented` acknowledgement.
  - `handoff`: arm `before_ready_pause` on the replacement, kill the old idle
    worker, then kill the paused replacement before it reports `Ready`; the
    authority advances two epochs.
  - One-shot completion faults `before_completion_duplicate`,
    `before_completion_stale_epoch`, `before_completion_stale_seq` are injected
    on the first cycles and released via ctl; expected counters are
    `stale_rejected=1` and `duplicates_ignored=2` after the three faults.
  - Extra phase: a second real client connects, commits C (focus moves to
    `2:2`), then with a replacement paused at `before_ready_pause` it
    disconnects; the authority must keep the first connection, remove the
    second surface, restore focus to client 1 and restore client 1's committed
    frame, after which client 1 commits D and receives input.
- **Assertions recorded per recovery/cycle:** unchanged connection identity
  and `accepted_connections` (no replacement connection for the main client),
  active ids, surface identity, keyboard focus/seat state, keymap and
  enter/leave observation; restored A verified exact by the oracle after the
  replacement worker's buffer clear; distinct B verified exact over the
  original connection; frame callbacks and buffer releases recorded only after
  authority completion and distinct from presentation; stale/duplicate
  counters exact; worker evidence ordering/gates/retirement chain
  (`start`→`prep`→`retire`→`ack`, boundary stage/epoch/pid alignment,
  `baseline_fbs<=8` (observed 0), `live_fbs<=2`, `reused_pending=0`,
  `attempts` in `1..=3`); in fault-matrix mode, every case hit counter >0,
  BeforeCommit retries bounded, AfterCommit `reused_pending=0`/
  `retire_evidence=none`/`fatal_epoch=yes`, rejected retirement has no
  retirement evidence, replacement/restored and follow-up frames exact at the
  oracle, stale/duplicate counters unchanged, bounded FD/RSS; bounded journal
  shape (≤32 KiB response,
  `worker_failed` + `restoration_completed` present); authority post-warmup
  FD growth ≤48 and RSS growth ≤131072 KiB; worker/client/oracle peak FD and
  RSS reported; serial ≤4 MiB; guest/container timeouts and teardown.
- **Commands, flags, defaults and bounds:** `./lab/run drm-session-court
  [--seed N] [--count N] [--max-seconds N] [--fault-matrix] [--keeper-pending]`; defaults from
  `lab/manifest.env`:
  seed `20261225`, count `16`, max-seconds `180`; bounds count `1..=256`,
  max-seconds `1..=300`; guest/timeout/container `300 s`/`360 s` (QEMU TCG
  wrapper `PIKES_DRM_COURT_TIMEOUT`), image/pins unchanged. Internal guest
  commands are `pikes drm-session-court`, `pikes drm-session-client --socket
  PATH`, `pikes drm-session-oracle --socket PATH --width W --height H`,
  `pikes drm-session-keeper --socket PATH --ready PATH --release PATH --status
  PATH --width W --height H --slots N` (keeper mode only); staged
  `mode=session-court` selects the court via the immutable initramfs's
  `pikes drm-probe` entry. `--fault-matrix` and `--keeper-pending` are mutually
  exclusive; default receipts are unchanged. Failure-only diagnostics dump bounded `ctl journal`
  records, a per-worker buffered trace file, and the last 120 kernel-log lines
  (32 KiB read) to the serial receipt.
- **Boundedness/isolation:** reuse the existing §14 QEMU TCG guest lab
  (Docker container 4 GiB/2 CPU/256 PIDs, unprivileged 1000:1000, no host
  display/DRM/bus/home, no network, no `/dev/kvm`); no new persistent service,
  no host touch; coordinator holds no DRM fd; oracle is a guest test process
  only. Guest TCG timings are labelled `guest_qemu_tcg_not_native` and are not
  native performance.

## 20. M1.1 real terminal application court contract (`app-court`)

- **Scope and non-claims:** one real, unmodified Wayland terminal application
  (`foot` 1.29.0-2 from the pinned lab image; pixman/SHM renderer, no GPU)
  connects to the production Pikes authority over a real Wayland socket and
  runs its shell in a PTY. Evidence is headless software 320×240 only, with
  synthetic keyboard input injected only through existing private `ctl.sock`
  hooks. There is no physical input/devices, no login/seat/lock integration, no
  Omarchy shell/Quickshell compatibility, no broad application compatibility
  claim, and the M1.1 court fixture itself does not exercise clipboard/primary
  selection transfer (authority-wide lean mediation is §40) or
  popups/subsurfaces/decoration (foot runs with `csd.preferred=none`;
  authority-wide minimal popup/subsurface/decoration support is §39/§41), no
  tiling/workspaces/layer-shell, and the terminal is the
  only real app tested. (M1.2 later adds an opt-in `--wm` minimal tiling/focus/workspace
  mode in §21; the M1.1 court itself runs the default unmanaged mode.) Timings
  are bounded debug-lab observations, not performance claims.
- **Image and pins (explicit network phase `./lab/run image`):** image
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m3-app`, id
  `sha256:05d39d50f63fc21fb35ba9cf4e63b6f3259ec482776db999ad61e8ebf743e254`,
  base Arch image/snapshot `2026/12/20`, Rust `1.100.1`, Omarchy fixture
  `v4.6.3` commit `470ba00c2fc246eaa5903863d9a81c48225687e1` unchanged; 231
  packages, `packages_sha256`
  `d40badec86a55ca65b7aefe5f2a575ad8154bc5e617a4364ac69842fe4ebc333`.
  Additions: `foot 1.29.0-2`, `ttf-dejavu 2.37+18+g9b5d1b2f-8` and their
  transitive packages (`fcft 3.3.3-1`, `fontconfig 2:2.18.4-1`, `freetype2
  2.15.0-1`, `graphite 1:1.3.15-1`, `harfbuzz 15.2.0-1`, `libutf8proc
  2.12.0-1`). `doctor` checks the foot banner and that monospace resolves to
  DejaVu Sans Mono; `lab/image.lock` records `foot_version`, `foot_banner`,
  `ttf_dejavu_version`, `fcft_version`, `fontconfig_version`. No new Cargo
  crates; `Cargo.lock` unchanged.
- **Processes and roles (all separate OS processes in the bounded offline
  container, uid 1000:1000, no network, repo read-only, private 0700 runtime
  and home dirs, no host display/bus/devices):**
  - *Production authority*: unmodified `pikes session` on a private Wayland
    socket and headless output (no new session flags/modes).
  - *Replaceable software worker*: spawned and supervised by the authority's
    existing production `spawn_worker`/IPC/recovery path.
  - *Unmodified `foot`*: launched with private `HOME`/`XDG_*` and
    `WAYLAND_DISPLAY`, `foot -o font=DejaVu Sans Mono:size=8 -o pad=0x0
    -o csd.preferred=none -w 320x240 -D <runtime> /bin/sh <fixture.sh>`; no
    patches, forks or terminal-specific test hooks. The normal foot option
    `csd.preferred=none` disables foot CSD subsurfaces; foot's unused overlay
    subsurface is not committed. Foot spawns `/bin/sh` in its real PTY; the
    fixture script prints `PIKES-TERMINAL-READY`, then for each input line
    appends it to a private proof file and prints `MARKER:<line>`.
  - *Harness/test process*: launches authority/foot, injects synthetic input
    through `ctl.sock`, samples status/`/proc` metrics, writes artifacts, and
    asserts teardown.
- **Protocol surface and minimal gaps fixed:** the court exercises the real
  globals `wl_compositor` v5 (foot requires ≥4), `wl_shm`, `wl_output` v4,
  `wl_seat` v5 + `wl_keyboard` v5 + `wl_pointer` v5, `wl_subcompositor` v1
  (present; minimal implementation per §39, foot CSD disabled in this court),
  `xdg_wm_base` (now v3; xdg_surface/xdg_toplevel initial configure on first
  commit, ack, title/app_id accepted/ignored; this fixture does not exercise
  popups), `wl_data_device_manager` v3 (§40; this court exercises no selection
  transfer and only the initialization path), and the expanded
  basic-US static keymap. Minimal production fixes: (1) `wl_data_device_manager`
  v3 with `wl_data_source`/`wl_data_device` object lifecycle so foot initializes
  (selection mediation is §40; drag-and-drop is not implemented); (2) expanded
  static keymap (letters/digits/basic punctuation/Escape/Tab/Return/BackSpace/
  Space/Caps/Shift/Control/Alt + modifier map; no system XKB database/compose/
  dead keys/multi-layout); (3) mapped hierarchy roles (`xdg_toplevel`,
  `xdg_popup`, `wl_subsurface`) enter the committed scene per §39; roleless/
  cursor buffer commits release the buffer and complete callbacks immediately
  without presenting top-level layers. Frame callbacks and buffer release remain authority/worker completion
  driven; no new ctl commands.
- **Synthetic input (existing hooks only):** `synthetic-key KEYCODE pressed|
  released` and `synthetic-modifiers DEPRESSED LATCHED LOCKED GROUP` only. The
  real path is authority `wl_keyboard` events → foot's XKB/keysym handling →
  PTY → `/bin/sh`; evdev codes used are `A=30`, `B=48`, `C=46`, `D=32`,
  `E=18`, `Backspace=14`, `Return=28`, and Shift is `synthetic-modifiers 1 0 0
  0`. No `/dev/input`, evdev/libinput/udev/seat-manager or host input is read.
- **Court scenarios and assertions:**
  1. *Idle worker kill*: wait for a startup terminal frame differing from the
     independently predicted empty background (non-background pixel count and
     stable hash recorded; observed 74,412 non-background pixels of a 318×234
     terminal layer inside 320×240); type `a b c Return` and verify the proof
     file contains exactly `abc` and the output pixels/hash changed; capture
     pre-kill pixels; `SIGKILL` the idle worker; wait for epoch+1 `running`;
     assert restored output header epoch == new epoch, writer pid == new
     worker pid, and pixels byte-equal to the pre-kill reference; assert the
     terminal PID is unchanged/alive, `accepted_connections == 1`, active
     connection id and `keyboard_focus` unchanged, no reconnect, and
     stale/duplicates/rejected/in_flight/pending_callbacks/restoring all zero.
     Then type `d e Backspace Return` → proof second line `d` (Backspace
     verified) and `Shift + a Return` → proof third line `A` (modifier path
     verified); display changes over the same connection; clean teardown
     (terminal, its shell child, worker and authority PIDs gone).
  2. *Active recovery kill before restore acknowledgement*: arm the existing
     one-shot `restore_pause` on the next worker, kill the current worker, and
     wait for the replacement to pause after writing its restored frame but
     before sending restore `Presented` (phase `recovering`); verify the paused
     epoch frame is valid/pid-matched and pixel-equal to the startup frame;
     `SIGKILL` the paused replacement while restoration is in flight; wait for
     the next epoch `running`; verify restored pixels are byte-equal to the
     reference again with unchanged connection/focus/terminal PID; type
     `a b c Return` over the same connection → proof `abc` and display update;
     status invariants and clean teardown.
  - Both tests assert bounded journal response (`worker_failed` and
    `restoration_completed` observed in the idle test), zero
    stale/duplicate/rejected commits, no panics, authority FD growth
    ≤ baseline+16 and RSS growth ≤ 32 MiB observed during each test, per-step
    ≤ 10 s bounds and total test < 60 s; observed debug-lab recovery
    detect/recover times are reported separately from kill-to-verified timing.
  - **Pixel verification documented:** (a) startup output differs from the
    independent `expected_empty_output()` background with a non-background
    pixel count threshold; (b) FNV-1a 64 hashes over the fixed 320×240 pixel
    region change after input and stabilize after status is quiet; (c)
    restored frames are compared byte-for-byte with the pre-kill reference; (d)
    output header epoch/pid are checked. This is pixel-change plus exact
    authority-snapshot restoration verification, not OCR or an independent
    terminal-glyph oracle.
- **Commands, flags, bounds and artifacts:** `./lab/run app-court` runs offline
  in the bounded container (image above, network `none`, repo read-only) with
  `cargo test --locked --offline --test app_terminal -- --ignored
  --test-threads=1 --nocapture`, timer `PIKES_APP_COURT_TIMEOUT=300` from
  `lab/manifest.env`, artifacts under `lab/artifacts/app-court-*` (per-test
  `app-court-*.txt` summaries, console and cgroup metrics). The two foot tests
  are `#[ignore]` in the default suite; `./lab/run test` runs focused
  `tests/app_protocol.rs` (10 tests) without foot, covering the
  `wl_data_device_manager` v3 object graph/compositor/seat minimum versions,
  expanded keymap text + `xkbcli compile-keymap` validation, the non-toplevel
  surface commit guard, the raw xdg-shell configure/ack matrix, and D45
  unmap/remap keeping the same protocol objects with fresh configure/ack and
  consumed-serial-watermark enforcement.

## 21. M1.2 minimal keyboard-driven tiling, focus and workspace management (`--wm` / `wm-court`)

- **Scope and non-claims:** M1.2 adds an authority-owned, deterministic,
  minimal window-management mode selected by `--wm` on `pikes session` (default
  off: the M0/M1 unmanaged stacked-toplevel contract above remains the default
  and is what all existing M0–M1.1 courts exercise). With `--wm`, the authority
  owns ten workspaces, a deterministic dwindle tiling policy, focus,
  window order, tile/floating/fullscreen geometry, configures and
  hidden-workspace snapshot retention. Minimal WM style configuration
  (`general.layout = dwindle`, `gaps_in`, `gaps_out`, `border_size`,
  `col.active_border`, `col.inactive_border`) can be installed atomically
  only through the external Lua adapter's closed config-key set (D104). D88 adds a closed shared typed native
  command vocabulary (`Focus`, `Move`/`Swap`, `Close`, `Float`, `Fullscreen`,
  `Workspace`) with one authority reducer shared by physical bindings, the
  external Lua adapter and the control plane. D90 adds atomic
  `MoveToWorkspace { window, target, follow }` follow semantics and makes a
  validated configured binding table REPLACE the default shortcut table
  entirely; D91 adds a deterministic focus-visibility invariant (a focused
  regular window is never completely obscured by a higher-stacked visible
  regular window, e.g. fullscreen); D94 unifies map/focus/scene/input/configure
  geometry on the output+usable-area source; D96 implements the pinned-Omarchy
  fullscreen focus-takeover semantics (explicit focus transfers fullscreen
  atomically to the target) and D102 extends the same atomic takeover to
  mapping a new presentable regular window while fullscreen (clear existing
  fullscreen window(s), make the new window fullscreen+focused in one
  layout-intent transition; zero/exhausted usable area never takes over).
  Evidence is headless software
  320×240 with synthetic keyboard/pointer input through the existing private
  `ctl.sock` hooks; the only real app is unmodified `foot 1.29.0-2` plus
  deterministic SHM test clients. There is **no arbitrary gaps/workspace/user
  config protocol, no full WM/compositor config protocol, no
  layer-shell/panel management, no seat/login integration (and no session lock
  beyond §25), no physical GPU/input, and the WM court fixture itself does not
  exercise popups/subsurfaces/CSD (authority-wide minimal hierarchy is §39);
  no broad Hyprland/Quickshell compatibility claim**. Floating, fullscreen, directional
  focus and ten-workspace support are minimal deterministic semantics, not a
  production window manager or full Hyprland emulation.
- **Pure WM state (`src/core/wm.rs`, `#![deny(unsafe_code)]`, renderer-free):**
  - `WORKSPACE_COUNT = 10` (`workspace` status is 1-based), total tracked
    windows bounded by `MAX_LAYERS = 32` across all workspaces. Each workspace
    has a stable bottom-to-top window order, remembered focused window and
    per-window `floating`/`fullscreen` flags; hidden windows remain tracked
    with their order/focus/layout membership. All mutations flow through the
    single pure `WmCommand` reducer (`FocusPrev/Next/Direction/Window`,
    `SwapPrev/Next/Direction`, `SwitchWorkspace`,
    `SwitchWorkspaceRelative(i32)`, `SwitchWorkspacePrevious`,
    `MoveToWorkspace { window, target, follow }`, `Close`, `ToggleFloat`,
    `ToggleFullscreen`, `ToggleSplit`) returning
    `Changed`/`Unchanged` or
    `Close(surface)`; control-plane explicit targets resolve to `Some(surface)`
    while physical/Lua shortcuts resolve the focused/current target at dispatch
    time.
  - **Dwindle tiling policy (D103):** non-floating windows of a workspace
    form a deterministic binary dwindle tree over a work area = usable area
    inset by `gaps_out` on all four sides. A single tiled window fills the
    work area. Mapping a new tiled window splits the focused (else
    last-presentable in stable order) tiled leaf: the anchor leaf box is
    split side-by-side when `w > h`, otherwise top-over-bottom; the anchor
    stays the first child and the new window becomes the second child. Each
    split allocates `h/2` then `h - h/2` (or `w/2` then `w - w/2`) and leaf
    edges are rounded once, so integer remainders are deterministic. Focus
    and swap operate on leaf identities/stable order (swap exchanges leaves);
    removal collapses the parent into the surviving sibling promoted to the
    parent's full box (so a vertical/horizontal orientation can persist after
    a swap and removal, as in the reference); workspace moves re-insert the
    window into the target workspace tree; float/fullscreen toggles leave the
    tree intact so toggling back restores prior tiling. This matched the
    pinned Hyprland 0.57.2 + unmodified Omarchy config reference for N=1..5
    at 320×240 and computed 1280×720 (D103/evidence); documented deviations:
    no `force_split=0/1`, `smart_split`, `split_bias`, `preserve_split=false`,
    `use_active_for_splits`, manual resize/layout messages, `master`/
    `scrolling`/`pseudotile`; directional focus uses the deterministic
    rect-center heuristic rather than focal-window history.
  - **Minimal gaps, borders and WM config (D104):** the closed config surface
    is `WmConfig { gaps_in ≤100, gaps_out ≤100, border_size ≤20,
    active_border, inactive_border }` with defaults zero gaps/border. Tiled
    layout boxes are computed on the work area; each tiled node's visual box
    is inset by `gaps_in` on internal edges (edges on the work-area boundary
    get none, matching the reference pixel geometry: at 320×240 with pinned
    Omarchy gaps/border a two-window layout yields content `12,12 141×216`
    and `167,12 141×216`). A window's content rect is its visual box inset by
    `border_size`; the solid border ring of `border_size` is drawn outside
    the content rect (within the visual box) in the authoritative focus color
    (`active_border` for the focused window, `inactive_border` otherwise)
    with full alpha and no gradient/shadow/rounding/animation. Fullscreen
    windows, floating windows' gaps (floating rect stays the bounded 2/3
    centered cascade, border ring inset) and layer/lock surfaces use zero
    border; layers/locks never draw WM borders. Software and GL workers draw
    the same border ring over background/under-content and include it in
    damage/opaque bounds; the nested presenter composes the same layers.
    Config is accepted only inside an adapter install transaction as `cfg
    key value` lines (closed keys, printable ASCII, ≤16 entries) and is
    validated atomically with the binding table: any bad key/value rejects
    the whole transaction and retains the last-known-good bindings/config.
    The authority stages the parsed binding+config transaction and admits a
    changed config through the same WM/scene transaction admission before
    committing the binding table and acknowledging `ok install` (D107):
    locked/override admission rejects the whole install with
    `reason=locked`; a full in-flight/pending or pre-existing pending WM
    target rejects the whole install with `reason=deferred` and rolls back the
    admission attempt; only an accepted scene transaction commits bindings
    and style together (new layout generation, scene/configure/pixels). A
    binding-only install (unchanged config) touches no scene. Status and
    `inspect policies` report `wm_layout_policy=dwindle`, `wm_gaps_in`,
    `wm_gaps_out`, `wm_border_size`, `wm_col_active_border`,
    `wm_col_inactive_border`. Worker kill/replacement restores identical
    layout/gaps/border pixels. Floating windows are excluded
    from tiling and use a deterministic bounded rect of `2/3` of the
    usable area width/height centered in the usable area and cascaded by
    `16 px * floating_index` (clamped inside the usable area). Fullscreen
    windows use the full output rect (ignoring exclusive zones) and are
    excluded from tiling/stacking layout. Regular-layer stacking order is
    tiled (stable order) < floating (stable order) < fullscreen (stable
    order); layer-shell top/overlay still stack above regular windows.
    Pointer hit-testing uses the same visible stacking order.
  - **Usable-area geometry source (D94):** the authority derives one
    `(output, usable_area)` pair from the configured output geometry and the
    layer-shell exclusive zones, and every WM/focus/scene/input/configure/
    floating/fullscreen/status/control/lock-restore consumer uses that pair.
    `Wm::map_window_in` (first buffer map), cached layout (keyed by
    `(layout_version, output, area)` plus `WmConfig` through layout intent),
    `rect_for`, scene layer construction,
    configure sync, input hit-testing, focus validation and geometry checks all
    consume the same cached result; lock-path layer changes also re-run focus
    enforcement against the same geometry. A valid window rect is presentable
    only when non-empty, non-negative and contained in the output. When a
    panel reserves all (or most) usable area, a newly mapped window is still
    tracked deterministically but has a zero/empty tile: it is not presented,
    not configured, receives no input and is not focused (`wm_focus=-`); there
    is no panic, underflow or off-output focus. Releasing the panel recomputes
    usable area and makes the window visible/focused with an active configure.
    Fullscreen still covers the full output even when usable area is zero and
    remains focusable; toggling it off returns to the zero-area hidden state.
    Very small usable areas clamp tiles deterministically (leaves can be
    zero-width/height; only non-empty in-output rects are focusable).
  - **Map/focus/remove:** a newly mapped xdg_toplevel is appended to the
    current workspace, becomes its remembered focus when it is focusable, and
    is visible; repeated commits do not change focus. Removing/destroying/
    disconnecting removes the window and focus falls back deterministically to
    the window now at `min(old_index, new_len-1)`, else none.
    `focus_next`/`focus_prev` cycle with wrap through every presentable window
    (including ones obscured by fullscreen; selecting one performs takeover,
    below); `swap_next`/`swap_prev` swap the focused window with its neighbor in
    stable order (focus follows the surface); `switch_workspace(i)` selects
    workspace `i` and restores its remembered focus; `MoveToWorkspace { window,
    target, follow }` is one atomic reducer transition: it removes the target from its
    source workspace (deterministic source focus fallback), appends it to
    target workspace as remembered focus subject to the focus visibility
    invariant, and with `follow=true` also switches the active workspace to
    target in the same transition so the moved window is visible and focused
    there; with `follow=false` the active workspace stays unchanged (the moved
    window is hidden when target != current) and source focus falls back.
    Physical defaults `Alt+Shift+1..9/0` use `follow=true` (matching
    Hyprland/Omarchy `movetoworkspace`); the Lua shim classifies
    `o.workspaces.move_window(slot)`/`hl.dsp.window.move({ follow = ... })` with
    default `follow=true` and explicit `follow=false` as no-follow
    `move_workspace_follow:<slot>` / `move_workspace:<slot>` wire tokens);
    `SUPER + J` / `hl.dsp.layout("togglesplit")` maps to native
    `toggle_split`, flipping only the focused tiled window's immediate parent
    dwindle split and rejecting lone/floating/fullscreen focused windows
    (D169/§75); `m+1`/`m-1`/`previous_per_monitor` map to relative/previous
    workspace navigation over the one history slot (D171/§76);
    control-plane/CLI `move` defaults to `follow=false` and accepts explicit
    JSON `follow` or `--follow`/`--no-follow`. There is no two-command
    composition: one reducer transition, one layout-generation advance and one
    atomic scene/configure transaction. `focus_direction` picks the nearest
    other presentable window on the current workspace whose doubled rect-center
    lies strictly in the requested direction (primary axis gap, orthogonal gap,
    stable order tie-break; no wrap and no-op without a candidate); selecting a
    target obscured by fullscreen performs the same takeover as explicit focus.
    `swap_direction` swaps an explicit or focused presentable window with that
    directional neighbor in stable order (it never moves focus onto an obscured
    window). `toggle_floating`/`toggle_fullscreen`
    toggle per-window flags preserving stable order so toggling back restores
    the prior tiled/floating geometry. `Close` resolves a target and returns
    `Close(surface)` without mutating WM state: the authority sends
    `xdg_toplevel.close`; a client may ignore it, and the layout/focus updates
    only when actual unmap/destroy is observed.
  - **Fullscreen/focus visibility invariant and takeover (D91/D96):** a regular
    window is obscured when its applied rect is empty/off-output or any
    higher-stacked visible regular window's applied rect covers its full
    applied rect (a fullscreen window covers all other windows on the workspace;
    tiled window boxes do not cover each other). The focused regular window must
    never be obscured and must always have a presentable in-output rect.
    Explicit focus commands (`FocusWindow`, `FocusPrev/Next`, `FocusDirection`)
    take over fullscreen: when the target has a presentable rect and every
    higher-stacked covering window is fullscreen, one reducer transition clears
    those fullscreen flags, sets the target fullscreen and focuses it (the
    target takes over fullscreen; a target that was already fullscreen keeps
    it). This is the pinned-Omarchy behavior: the reference guest run
    (`compat-court-1798353205`, QEMU TCG) ran pinned Hyprland 0.57.2 over the
    unmodified pinned Omarchy config (`omarchy_config_ready=1`/empty
    configerrors; `misc.on_focus_under_fullscreen` = int 1 set true) and observed explicit
    focus of A under fullscreen B making A `fullscreen=2` active at 0,0 and B
    `fullscreen=0` tiled. With default Hyprland (option default int 2
    unset/`:2`) the same explicit focus unfullscreen B without transferring
    fullscreen; that distinction is documented, and Pikes implements the
    Omarchy-configured option-1 takeover. Takeover is one atomic layout
    generation/scene/configure transaction with exact rollback and
    worker-recovery preservation. D102 also matches pinned Omarchy option-1
    map takeover: a newly mapped presentable regular window while fullscreen
    is atomically fullscreen+focused, the previous fullscreen window(s) become
    tiled, and the map is one layout-intent transaction (a zero/exhausted
    usable-area or non-presentable new window never steals fullscreen/focus; a
    floating/panel window is not mapped as a regular fullscreen taker).
    Enabling
    fullscreen on a background target re-counts focus to the covering
    fullscreen window; swap preserves focus on a focusable window and never
    moves focus onto an obscured one; removal/workspace-switch/move/lock/unlock/
    restore paths call `Wm::enforce_focus_visibility` against the same usable-
    area geometry. Zero-size/off-output/negative rects are never focusable (even
    if a fullscreen window would cover the output). Keyboard and pointer input
    are never routed to a completely hidden window; toggling fullscreen off
    restores the target's prior tiled/floating geometry and toggling it on again
    restores fullscreen pixels/focus. API `focus.window` targeting an obscured
    window validates as a takeover (`predicted_layout_generation = current+1`)
    and applies it; `focus.direction` with no geometry candidate still returns
    `no_target`. This supersedes D91's conservative skip/reject/no-op policy.
  - **Visibility:** only the current workspace's windows are in the authority's
    presented/visible scene and interactive input set. Other workspaces' windows
    stay connected with retained authority snapshots/layers, are absent from
    the worker scene (and its `Hello` restoration set), receive `leave` events
    when hidden, and receive no keyboard/pointer input; switching back presents
    their last committed retained contents even if the client overwrote
    released SHM. Commits while hidden update the retained authority layer and
    complete frame callbacks immediately without a worker Present, so hidden
    clients are never blocked. All state is bounded; hostile duplicate/unknown
    surfaces, out-of-range workspace indices and full-window-limit maps are
    ignored/rejected without panics.
- **Keyboard shortcuts (authority before client dispatch; D90 table
  replacement):** matched from authority-owned physical evdev keycode and
  `wl_keyboard.modifiers` depressed mask (`Shift=1`, `Control=4`, `Mod1/Alt=8`;
  other latched/locked bits ignored; Control suppresses Alt shortcuts), with
  modifier masks canonicalized through the installed keymap's resolved
  `modifier_map` roles (`Shift=1`, `Control=4`, `Mod1=8`, `Mod4=64`). Binding
  keycodes are validated against the connection's input range
  `1..=MAX_KEYCODE` (`0x3ff`). When no configured
  table has ever been installed the fixed default table is active: `Alt+h`/
  `Alt+l` focus previous/next tile; `Alt+Shift+h`/`Alt+Shift+l` swap with
  previous/next; `Alt+Left/Right/Up/Down` focus directionally and with Shift
  swap directionally; `Alt+1..9/0` switch workspace 1..9/10 and
  `Alt+Shift+1..9/0` move the focused window there with `follow=true`;
  `Alt+q` closes, `Alt+f` toggles floating and `Alt+Return` toggles fullscreen.
  Installing a validated configured table from the external adapter atomically
  REPLACES the default table entirely (defaults are disabled): only configured
  chords are matched/consumed and an unbound chord — including any former
  default Alt chord — passes through to the focused client. A failed/rejected
  install or reload, malformed/looping/oversized config, or adapter loss keeps
  the last-known-good configured table (defaults are not re-enabled); there is
  no clear/removal protocol in this slice, so defaults apply only before the
  first successful configured install in an authority session. Configured Lua
  adapter native tokens (`focus_left|right|up|down`, `swap_*`, `close`,
  `float`, `fullscreen`, `workspace:0..9`, `move_workspace:0..9` no-follow,
  `move_workspace_follow:0..9` follow) map to the same shared commands and
  execute directly in Rust without an adapter round trip. Bound presses
  execute the WM action and are consumed (`synthetic-key` returns
  `ok synthetic-key consumed`; journal outcome code `Consumed=7`, a closed
  schema extension); the matching release is also consumed and neither key
  event nor held-key entry leaks to clients. Unbound keys (including
  configured-table pass-through chords, when no client is focused, and
  shortcuts when no window is focused) preserve the existing physical
  press/release/modifier semantics, serials and focused-client delivery.
  Missing/unknown/out-of-range keys are ignored/rejected safely. Shortcuts work
  with no client focused and while a worker is stalled/killed because they are
  handled on the authority input path.
- **Protocol geometry, configures and normative configure/ack state machine:**
  the initial `xdg_toplevel.configure(0, 0, [])` /
  `xdg_surface.configure(serial)` path above is unchanged. In `--wm` mode,
  after a window maps (first buffer commit) and whenever its tile size,
  tiled-edge set or activation changes (map/destroy/re-tile/swap/move/
  workspace switch/focus change), the authority sends, per visible window
  whose last configured state differs,
  `xdg_toplevel.configure(tile_w, tile_h, states)` where `states` is a
  native-endian `u32` array on the wire: state `5 6 7 8` (tiled
  left/right/top/bottom) for tiled non-fullscreen windows when the client
  bound `xdg_wm_base` version ≥2 (v1 clients omit them), `2` (`fullscreen`)
  while the window is fullscreen, `1` (`maximized`) while the window is in
  the D172 maximized mode, and `4` (`activated`) for the focused
  window, followed by
  `xdg_surface.configure(serial)` using a monotonically increasing nonzero
  serial. Client-requested `xdg_toplevel.set_fullscreen`/
  `unset_fullscreen` and `set_maximized`/`unset_maximized` map onto the same
  explicit-mode reducer when state differs (single fixed output; requested
  output arguments are ignored): maximize is ignored while fullscreen,
  unmaximize clears only maximized, and unset_fullscreen clears only
  fullscreen (D173). Focus/map fullscreen takeover transfers the covering
  window's maximized/fullscreen mode rather than forcing fullscreen. Configures and input routing advance only after the corresponding
  scene transaction is accepted by the core; an admission-rejected transition
  sends no configure and changes no focus. The minimal xdg-shell subset
  implements the pinned wayland-protocols 0.32.8 normative configure/ack
  rules: (1) the initial commit must attach no buffer; a buffer attached
  before the initial configure or committed before its valid ack raises
  `xdg_surface.unconfigured_buffer` (code 3, object `xdg_surface`); (2) an
  `ack_configure(serial)` is valid iff `serial != 0`, `serial <= last_sent`
  and strictly greater than the last acknowledged serial (serials are
  per-surface nonzero increasing and an ack consumes the referenced serial and
  all earlier configure serials); acking a never-sent, zero, duplicate or
  stale/consumed serial raises `xdg_surface.invalid_serial` (code 4); (3) the
  first valid ack marks the surface configured and is required before any
  buffer commit maps it; multiple pending configures are allowed, acking an
  older still-pending serial is valid and leaves newer ones pending, and acking
  the latest consumes all prior; (4) a later configure pending unacknowledged
  does not invalidate an unrelated buffer commit from an already-configured
  surface (a real client may have an in-flight frame; the pending configure
  state stays acknowledged-able and is applied/consumed on its ack), while
  `xdg_surface`/`xdg_toplevel` destruction before ack cleans the record
  without error or panic; (5) `ack_configure`/`set_window_geometry` without a
  role raise `xdg_surface.not_constructed` (code 1), and non-positive
  geometry raises `xdg_surface.invalid_size` (code 5). Popups, subsurfaces,
  window geometry and minimal server-side decoration negotiation are specified
  in §39/§41 (valid requests never terminate clients; see §39/§41 limits/deviations).
  Clients that commit a buffer of a different size are
  composited deterministically at the tile origin clipped to `min(source,
  tile)` (source larger than tile is top-left cropped; smaller leaves the rest
  of the tile background/transparent per format), and output bounds clip as
  before. D45 unmap/remap on the same protocol objects follows the normative
  xdg-shell lifecycle in §2: a null-buffer unmap removes the window from its
  workspace/visible layout (remaining windows re-tile and focus falls back),
  resets per-mapping configure state and serial-watershed tracking, and keeps
  `wl_surface`/`xdg_surface`/`xdg_toplevel`/connection identity; the remap
  bufferless initial commit/configure/ack is required before a new buffer. A
  deferred unmap under D42 saturation remains one bounded pending target and
  converges to intended==presented==input-routing; a hard-workspace window can
  be unmapped without generation/output change and remapped after switching or
  worker replacement over the same connection.
- **Scene/composer, atomic transactions, backpressure and IPC metadata:** every
  `Layer`/`LayerMeta` carries source `width`/`height` (snapshot pixel
  dimensions) and destination `tile_width`/`tile_height` at `(x,y)` (unmanaged
  mode sets tile=source). IPC version is 5 (D103–D105): `LAYER_RECORD_LEN=72`
  (adds `snapshot` id, explicit `stack` index and border width/RGB),
  `ARENA_LAYER_RECORD_LEN=88`,
  `PRESENT_PAYLOAD_LEN=48`, `PRESENT_ARENA_PAYLOAD_LEN=64`, `PRESENTED_PAYLOAD_LEN=16`
  (bounded presentation stats); atomic `Scene`/`SceneArena` messages in §5 reuse
  the same ordered layer records (vector order = authority bottom→top stacking
  order, `stack` == index), and old version-4 frames are rejected. Worker
  layers are stored in that explicit order (not keyed by `SurfaceKey`);
  unchanged `(surface, snapshot, generation, geometry/tile/format/border)` layers
  reuse their import, and content-only `Scene`/`Present` updates damage
  only the clipped old/new rect union (full recompose on order/membership
  change or `Hello`; identical/covered updates skip publication while still
  acking). Status exposes the `Presented.stats` counters; see §5/§7.
  Tile dimensions are validated nonzero and ≤4096 on encode/decode. `layer_rect` is the effective drawn rect
  `(x,y,min(width,tile_width),min(height,tile_height))`; software full/damage
  composition and the GL worker clip to it, preserving opaque XRGB and ARGB
  semantics, damage unions and the full-frame oracle. The core tracks a
  `visible` set, accepted WM visible order, `scene_generation` and
  `scene_acked_generation` plus retained hidden scene layers. Every WM
  layout/visibility/workspace/focus/commit/remove change computes the complete
  target change (`commit` optional, bounded `remove` set, ordered complete
  `visible` layer set with geometry) and admits it as one
  `Event::WmTransaction`: all validation and admission happen before any state
  mutation; an accepted visible change advances `scene_generation` once and
  emits exactly one `SendScene` (one `Scene`/`SceneArena` IPC message, one worker
  composition/publish/frame, one `Presented` ack) or one coalesced deferred
  scene while a restoration `Hello` is in flight. The worker applies the final
  visible map atomically and composes once; no intermediate presented frame can
  contain a mix of old/new workspaces or stale removal ordering. Admission and
  bounded backpressure policy: in Running a required scene transaction needs
  one in-flight slot (`in_flight` is the existing `MAX_IN_FLIGHT = 64` budget,
  counting layer and scene uses) and, when a client frame callback is pending,
  one pending-callback slot (`MAX_PENDING_CALLBACKS = 128`). If the reducer
  rejects an admission (`InFlightFull` / `PendingCallbacksFull`), the session
  does not mutate accepted WM state, input focus/pointer hit space, configures,
  scene or worker obligations; it keeps exactly one bounded pending desired WM
  target (`pending_wm`, at most one cloned bounded `Wm` state) plus a bounded
  pending-removal set (at most `MAX_LAYERS` scene keys), coalescing newer
  commands/removals over the superseded target (no queue), and retries the
  whole transaction when the budget frees (worker sweep/ack, failure or Hello
  completion). During an in-flight restoration `Hello` the core stores at most
  one coalesced `PendingScene` (final layers + generation + callback seq list
  bounded by `MAX_PENDING_CALLBACKS`) and sends it once after the restored
  frame; a fresh `Hello` supersedes it and the restored frame covers its
  callbacks by watermark. Client commits in WM mode that cannot be admitted are
  rejected atomically (buffer released, callback completed, snapshot released; no
  WM/input/configure partial advance) rather than queued. Hidden-only commits
  or removals update retained scene state without a generation bump, worker
  effect, IPC message, configure, input event or callback sequence; `Hello`/
  restoration include only visible layers and release reference-counted
  snapshots under the existing sealed-fd/arena ownership rules. Status records
  transaction acceptance/deferral/coalescing and scene generation; journal
  records `wm_scene_transaction` for accepted scene-generation changes and
  deferred/coalesced outcomes.
- **Recovery preservation:** layout, workspace membership, per-workspace and
  global focus, stable order, tile geometry and retained hidden contents are
  authority state. Worker kill/replacement (idle and active `restore_pause`
  before restore ack) restores the exact visible workspace pixels/layout with
  unchanged accepted connection identities, client PIDs, workspace/focus/
  order; hidden workspaces stay hidden; post-recovery typing reaches the same
  focused client over the same connection; workspace switching after recovery
  shows exact retained contents. No reconnect or stale/duplicate completion is
  accepted.
- **Status/control additions:** status exposes `wm_enabled`, `workspace`,
  `workspace_count`, `wm_windows`, `wm_visible`, `wm_focus`, `wm_commands`,
  `wm_tx_accepted`, `wm_tx_deferred`, `wm_tx_coalesced`, `wm_tx_pending`,
  `hidden_commits`, `scene_generation`, `scene_acked_generation`,
  `scene_pending`, `scene_coalesced`, `pending_scene_callbacks`, worker
  composition-path counters `worker_full_recomposes`,
  `worker_damage_recomposes`, `worker_skipped_composes`,
  `worker_reused_layers`, `worker_composed_pixels`,
  `worker_last_reused_layers`, `worker_last_composed_pixels` (from
  `Presented.stats`; stale/duplicate completions ignored), `wm_layout_policy`
  (`dwindle`), `wm_gaps_in`, `wm_gaps_out`, `wm_border_size`,
  `wm_col_active_border`, `wm_col_inactive_border`, and `wm_layout`
  (one line of `;`-separated entries ordered by workspace then window order;
  each entry is
  `conn:surface:ws:x:y:tile_w:tile_h:src_w:src_h:cfg_w:cfg_h:cfg_active:focus:visible`,
  `-` when empty, bounded ≤4096 bytes). `focus` is the actual ordinary
  keyboard recipient (at most one entry, zero while locked or when a
  layer/panel/popup/focus-grab owns input); `visible` is composed-scene
  membership (hidden workspace/special and locked ordinary windows are
  false). `wm_focus` remains the WM remembered focus of the effective
  workspace; `keyboard_focus` is the actual seat recipient (including layer or
  lock surfaces). The explicit scene stacking order is
  WM window order (bottom→top) and the worker preserves it end-to-end; unchanged
  layers are reused without reimport and single-window content updates damage
  only the affected tile union (full recompose on ordering/membership change or
  `Hello`; identical/covered updates skip publication). `synthetic-key` may
  return `ok synthetic-key consumed`. No new ctl commands or crates.
- **Courts, bounds and artifacts:** default `./lab/run test` runs pure reducer
  unit tests (`src/core/wm.rs` layout/remainder/focus/swap/workspace/move/
  bounds/keybindings including D90
  `move_to_workspace_follow_is_one_atomic_visible_transition` follow/no-follow
  atomic transition, D91/D96
  `fullscreen_focus_takeover_transfers_fullscreen_atomically_and_preserves_invariant`,
  and D94 `usable_area_geometry_controls_map_and_focus_presentability`;
  `src/core/input.rs` WM input sync; `src/core/mod.rs`
  hidden-retention/visible-only Hello; `src/backend/software.rs` tile clipping),
  plus `tests/wm.rs` 21 real-Wayland-SHM integration tests (the original
  tiling/swap/move/destroy/recovery tests plus D88 physical
  float/fullscreen/directional/close/recovery coverage, D90
  `wm_follow_move_under_saturation_is_atomic_and_converges` proving one
  deferred/coalesced follow move under a 64-entry saturated worker publishes
  exactly one composed frame with no intermediate mixed frame, D91/D96
  `wm_fullscreen_focus_takeover_transfers_fullscreen_and_survives_recovery`
  adversarial fullscreen focus takeover (cycle/directional transfer, D102
  map takeover with one layout intent/gen and fullscreen transfer, swap
  invariant, toggle-off/on, typing, workspace switch and worker-kill/restore
  proof), and D94
  `wm_panel_exhausted_usable_area_blocks_map_focus_and_recovers` (real
  layer-shell panels reserving all usable height and width: new window tracked
  hidden/zero-size with no focus/configure/input, fullscreen still covers the
  output and remains focusable, panel unmap restores visible/focused/configured/
  input/pixels, worker recovery preserves),
  D103–D105 `wm_three_windows_dwindle_swap_move_and_focus_fallback`,
  `wm_xdg_tiled_states_follow_tiling_float_fullscreen_and_client_version`
  (v1 client gets no tiled states; v2 client gets `5 6 7 8` and clears on
  float/fullscreen/unmap/remap) and tiled-state/recovery assertions:
  workspace
  switch/swap/repeated
  switches under a saturated 64-entry in-flight budget on a `recv_pause`-stalled
  worker with coalesced pending target, untouched accepted WM/input/configure
  state, exact final output and observed pure-workspace frames; repeated
  switching during `restore_pause` coalescing to one final scene frame; client
  disconnects during restoration/transition with legal retirement and hidden
  commit callback completion; sustained hidden animation measuring zero
  presents/IPC/scene-generation changes and bounded CPU/FD/RSS plus retained
  latest hidden snapshot and visible animation still presenting; the D44
  regression asserting a coalesced pending candidate preserves live consumed
  shortcut-key releases with no client key leak after a net-no-op pending
  acceptance under saturation; and D45 unmap/remap regressions on the same
  protocol objects for visible focus/tile reconfiguration, hidden-workspace
  unmap/remap across switch and worker replacement, deferred unmap under 64
  in-flight saturation converging to intended==presented==input-routing, and
  single-window update reuse/damage counters with a reorder full-recompose
  negative case for copy and arena transports).
  `tests/app_protocol.rs` adds raw non-auto-acking xdg-shell tests for
  unconfigured buffer commit (`unconfigured_buffer`), ack-then-commit
  acceptance, never-sent/zero/duplicate/stale ack serials (`invalid_serial`),
  multiple-configures older/latest ack consumption, destroy-before-ack
  cleanup, and D45 unmap/remap identity plus remap configure/ack and consumed
  watermark enforcement; `src/core/mod.rs` unit tests cover all-or-nothing
  transaction admission/generation, restoration coalescing, hidden retention
  and explicit WM stacking order across scene updates/`Hello`;
  `src/ipc.rs` covers `Scene`/`SceneArena` round-trips, v6 record/payload
  sizes, `stack`/border validation and `Presented` stats.
  `./lab/run wm-court` runs `tests/wm_court.rs` (2 ignored tests, bounded
  `PIKES_WM_COURT_TIMEOUT=300`, artifacts under `lab/artifacts/wm-court-*`):
  two real unmodified `foot` terminals (`csd.preferred=none`, DejaVu Sans Mono
  size 8, 320×240 initial) dwindle-tiled at 160×240 each with authority configure
  sizes verified in status and foot source buffers resizing (observed
  156×234 after tile configure; foot rounds to its cell grid), exact output
  pixels for deterministic solid clients, focus shortcut typing to each
  terminal's real PTY proof file (`ab`/`cd`), empty workspace + deterministic
  solid full-output oracle, D90 move-to-workspace with follow switching the
  active workspace, re-tile and exact solid+foot-content tile (and return with
  follow), pointer hit-testing over tile rects, destroy re-tile with
  deterministic focus fallback and real foot close/disconnect re-tile; and a
  second recovery court with two real foot windows tiled on workspace 1 plus a
  deterministic solid client on workspace 2: idle and active (`restore_pause`
  before restore ack) worker kills restore byte-exact pre-kill pixels with new
  epoch/worker PID, unchanged accepted connection IDs/client PIDs/focus/
  workspace/order, no reconnect/stale/duplicate/rejected completions, hidden
  solid client stays hidden and its overwritten released backing still restores
  its retained snapshot color, typed input after idle and active recovery
  reaches the focused foot's real PTY proof file (`ef`, `g`) over the same
  connection, workspace switching after recovery works, and FD/RSS stay bounded
  (observed FD 15→18, RSS +328 KiB in the recorded run); teardown verifies
  terminal/shell/worker/authority PIDs gone. Exact pixel verification uses
  independent expected background/solid-scene oracles byte-compared against the
  output plus foot tile non-background counts and FNV-1a hashes; it is not OCR
  or a glyph oracle. Warm debug-lab timings are reported separately and are not
  performance claims. The default suite remains bounded and green; the
  wm-court is ignored by default and invoked only via `./lab/run
  wm-court`. D88 adds ignored `tests/native_commands_court.rs`
  (`./lab/run native-commands-court`): real foot + deterministic SHM oracle
  across ten workspaces, physical implicit-target bindings, float/fullscreen/
  directional focus exact geometry/pixels/stacking, client set/unset
  fullscreen, validate/apply/rollback preconditions (stale layout/session,
  locked rejects), close honored/ignored irreversible, worker kill/recovery
  preserving state/pixels/connections, and bounded FD/RSS.
- **D92 cached authoritative layout and clone-free content commits:** `Wm`
  keeps generation-stamped authoritative per-output/usable-area layouts for all
  ten workspaces in one cache keyed by `(layout_version, output, area)`; intent
  changes (map/remove/swap/move/follow/float/fullscreen) advance
  `layout_version`, while focus/workspace-only transitions reuse it. All
  presentation, input-routing, configure and status queries read the same
  cached layout; the uncached scalar computation remains in the module as the
  oracle exercised by unit tests and deterministic mixed-transition sequences.
  Cache state is part of the pure `Wm` value (cloned coherently, invalidated
  independently in candidates). Status exposes `wm_layout_recomputes` and
  `wm_layout_cache_reuses` as bounded observability counters, not hot-path
  teardown. Existing-window content commits (visible, hidden-workspace and
  locked-retained) take a clone-free path: no WM clone, no layout recomputation
  (the cache is reused), no input sync and no configure generation because
  membership/order/geometry/focus are unchanged; new-window maps still use one
  atomic candidate transaction plus input/configures. Callback/release,
  snapshot retention, hidden isolation, layout-generation and recovery
  semantics are unchanged. Tests compare cached layouts against the scalar
  oracle across ops, geometries and clones, assert content commits do not
  change `layout_generation`, `wm_layout_recomputes` or client configure
  counts, and verify hidden retention and recovery; measurements are recorded
  in D92/evidence.
- **D93 validated startup output geometry and resize status:** `pikes session`
  and `pikes worker` accept `--output-size WxH` (default 320×240); the
  authority propagates the validated size to spawned workers and
  restarts/output epochs. `OutputGeometry::new/parse` rejects zero dimensions,
  dimensions above `MAX_SURFACE_DIM` (4096) and `width*height*4` above
  `MAX_SNAPSHOT_BYTES` (8 MiB) explicitly before creating a runtime dir or
  output file. The size drives output file header/slot geometry, software/GL/
  in-process compositors, scene/snapshot validation, lock surfaces, layer
  geometry/exclusive zones/usable area, WM tiling/float/fullscreen and input
  hit-test bounds; status reports `output_size`. Integration tests exercise
  default, 640×480 and non-16:9 500×300 startup geometry through tiling, float,
  fullscreen, configures, input and worker recovery, plus CLI rejection of
  invalid/oversize geometry and pure layer/usable-area scaling. `OutputResizePlan`
  is a pure planning value (`from`, `to`, `changed`, `frame_bytes`,
  `output_file_bytes`) covered by tests. **Runtime transactional resize
  (`output.resize`) is NOT implemented and is not advertised by control plane
  v3**; generation-bound live output-file/worker geometry cutover, secure-lock
  resize forcing, configure/layer recomputation and rollback semantics remain
  OPEN (D93).

## 22. Guest-only source-framebuffer keeper validation (`drm-session-court --keeper-pending`, `drm-wb-crash` keeper cases)

- **Scope and non-claims:** a **guest-test-only** workaround for the synthetic
  VKMS writeback pending-job limitation (D39/D43). It does **not** fix the
  kernel, does not promote a production DRM backend, does not move DRM
  ownership into the production authority/core, and is not an adversarial
  security isolation boundary. It is compiled only with the non-default
  `drm-session-court` feature; default builds, production authority/core/IPC,
  `drm-court`, `drm-smithay-seam`, app-court and wm-court paths are unchanged.
  All evidence is synthetic virtual-kernel (QEMU TCG VKMS), not physical GPU/
  R2/R3. The default court still places scheduled `submit` kills on the
  scanout-only commit and avoids the writeback-pending window by design; the
  keeper validation mode is a separate deterministic scenario.
- **Keeper role, ownership and independence (`src/backend/drm_session_keeper.rs`, `pikes drm-session-keeper`):**
  one bounded keeper process is spawned by the guest coordinator for a
  keeper-mode run (`--keeper-pending`); the coordinator still holds **no** DRM
  descriptor/master. The keeper opens VKMS `card0`, drops any implicit master
  (`master=no`, never calls `SET_MASTER`), allocates `KEEPER_SLOTS = 4`
  source framebuffers (`dma_heap/system` buffers PRIME-imported to GEM handles
  and `ADDFB2` framebuffers on its own DRM fd), publishes `ready`/`status`
  files, and holds them alive across all worker epochs. It owns no client
  connection, protocol object, authority scene/epoch/state, input/focus, IPC,
  presentation decision or pixel content; it only owns source framebuffer
  lifetime and serves duplicated dma-buf descriptors over a private guest
  `SOCK_SEQPACKET` socket (`PIKES_DRM_SESSION_KEEPER_SOCK`, inherited by the
  authority and its spawned workers). Bounded handshakes (≤256), one keeper
  per run, deterministic release via `--release`, and clean exit `code:0` are
  required; the coordinator asserts keeper liveness and that keeper handshakes
  equal started worker epochs, and removes no state from the keeper before
  validating the replacement.
- **Worker mechanism and lifetime:** when the keeper env is set, the worker
  connects with `WORKER epoch=.. pid=..`, validates geometry/`GETFB2` metadata
  for every keeper framebuffer, maps each duplicated dma-buf fd itself (no
  read-only dma-buf fd exists in Linux), composes committed snapshot pixels
  directly into a keeper slot's pages, `DMA_BUF_SYNC_WRITE`s them, and submits
  the keeper framebuffer id in its atomic commits. Slot pairs rotate by worker
  epoch parity (2 slots per epoch from the 4-slot pool) so a replacement epoch
  never immediately reuses the killed epoch's pair. The worker never RMFBs,
  `GETFB2`-proves or destroys keeper source framebuffers; in keeper mode
  retirement receipts record `retired_fb=0 getfb2_after_rmfb=na
  source_fb_owner=keeper keeper_fb_retained=yes live_fbs=5 reused_pending=0`
  and the validator requires `source_fb_owner=keeper`, a stable bounded
  keeper pool across epochs, and `live_fbs <= keeper_pool_slots + 1`. Worker
  start receipts include `source_fb_owner=keeper keeper_pool_slots=4
  keeper_fb_pool=..`; prep receipts include `source_fb_owner=keeper`. The
  worker still owns its DRM master and its own writeback target framebuffer
  imported from the oracle. Default mode receipts/validation are unchanged.
- **Integrated pending-writeback boundaries (`--keeper-pending`):** staged
  `keeper_pending=1`/CLI `--keeper-pending` (mutually exclusive with
  `--fault-matrix`) rotates deterministic seeded cycles over three capture
  boundaries: `capture_submit` (immediately after the capture atomic commit
  with the writeback job queued), `capture_after_flip` (after `FLIP_COMPLETE`,
  before `VBLANK`) and `capture_at_vblank` (after `VBLANK`, before CRTC/
  writeback fence waits). Boundary evidence/hit files include `wb_fence=pending|
  signaled` (0 ms poll at the boundary). The coordinator kills the real
  presentation worker at the boundary, requires every stage hit count > 0,
  non-zero confirmed-pending hits for `capture_submit` and
  `capture_after_flip`, replacement-worker master acquisition and exact
  restored-A then distinct-B oracle verification over the unchanged original
  connection (no reconnect, accepted identity unchanged), legal
  callbacks/releases, exact stale/duplicate counters (the first-three-cycle
  completion faults `before_completion_duplicate`,
  `before_completion_stale_epoch`, `before_completion_stale_seq` are armed and
  released via ctl on replacement restores, yielding `stale_rejected=1
  duplicates_ignored=2` with `fault_released=3`),
  `keeper_liveness`/`keeper_pending_kill`/`keeper_kernel_health` receipts,
  bounded FD/RSS, and clean keeper teardown. The coordinator reads kernel
  taint and bounded syslog (`fault_markers_delta`, `warnings_delta`, panic,
  `vkms_composer_worker`) and fails the run on any new oops/WARN/panic/DIED
  taint. The second-client disconnect-during-paused-recovery phase also runs
  in keeper mode with keeper framing. Default court receipts/timing fields are
  not changed.
- **Guest writeback-crash fixture extension (`./lab/run drm-wb-crash`):**
  original 13 case ids/columns remain; an optional `expect_healthy` case flag
  (default 0), `pending_job` point (waits for `FLIP_COMPLETE`, confirms the
  writeback out-fence is unsignaled before kill), probe exact writeback-target
  pixel verification (`writeback_exact`, `writeback_checked=307200`, compared
  against source frame pattern on a fresh replacement-probe master), and 5
  keeper-source cases: `keeper_source_after_flip_sigkill`,
  `keeper_source_at_vblank_sigkill`, `keeper_source_pending_job_sigkill`,
  `keeper_source_close_fd` (asserted healthy: scanout ok, writeback healthy and
  exact, pending/signal state recorded, no oops/panic/WARN/taint; pure
  termination points require confirmed pending at kill where applicable), and
  `keeper_source_disable_wb_sigkill` (observation only; an explicit
  writeback-connector-disable commit while pending still wedges writeback even
  with keeper source fb and is recorded honestly, not asserted healthy).
  Observed fresh matrix: 18/18 cases, 0 oops/panic/WARN/taint, 18 scanout ok,
  9 writeback ok/exact, `keeper_expected_healthy_cases=4 keeper_healthy_cases=4`.
- **What is proven vs not:** proven in the synthetic guest only: pure worker
  SIGKILL/close while a VKMS writeback capture job is pending at
  immediate/after-flip/pending-job/vblank points no longer wedges writeback
  when the keeper owns the source framebuffer; replacement workers reacquire
  master, present restored A and B exactly through the real client/authority/
  oracle path and writeback remains healthy with no guest kernel fault/taint.
  Not proven: a kernel/VKMS fix (candidate lifecycle fix remains NOT RUN/
  unimplemented upstream), production architecture or DRM ownership, physical
  GPU/R2/R3, adversarial isolation against a compromised worker (writable
  dma-buf mapping), recovery for an explicit writeback-connector-disable
  commit or other composer-state replacement while a writeback job is pending,
  or any seat/logind/VT/lock/device-loss behavior. Keep the explicit
  distinction between scheduled-kill avoidance, guest-only keeper validation of
  pure pending-writeback termination, the still-wedging writeback-disable
  edge, and the upstream-open kernel limitation.

## 23. M1.3 layer-shell panel subset, exclusive zones, stacking, Omarchy theme integration and renderer-crash survival (`layer-court`)

- **Scope and non-claims:** Pikes implements a deliberately small
  `zwlr_layer_shell_v1` / `zwlr_layer_surface_v1` subset so one real,
  unmodified panel (`waybar 0.16.0-3` on the pinned `-m3-layer` image) can map
  on the headless software output. This M1.3 slice did not include popups
  (later added as the `get_popup` layer-rooted popup subset in §48); it also
  excludes popup grabs for the original panel slice, IME/
  input-method, exclusive-edge v5, output-specific layer surfaces, layer
  output removal/hotplug, subsurface composition or panel-side configuration
  protocol. Layer surfaces are compositor-owned scene layers only; the
  authority remains renderer-free and the worker stays replaceable. Omarchy
  integration is limited to reading three exact `#RRGGBB` colors from a pinned
  `themes/<name>/colors.toml` for the panel adapter and authority root
  background; there is no general TOML parser, shell evaluation, theme
  database, shell IPC, GTK shell or Quickshell/Hyprland compatibility claim.
  All tests are headless software SHM with synthetic `ctl.sock` input; no
  physical GPU/seat/logind or multi-output/hotplug is claimed (the bounded
  session-lock subset is §25).
- **Advertised protocol version and global:** the authority advertises
  `zwlr_layer_shell_v1` version **4** (not 5), which covers the four layers,
  `set_layer` (since 2), `destroy` (since 3) and `keyboard_interactivity`
  `on_demand` (since 4). `set_exclusive_edge` (since 5) is not advertised and
  is rejected as an unknown request by wayland-server. The global is created
  only in the production session authority (`src/session/wayland.rs`); the
  pure state is `src/core/layer.rs` (`#![deny(unsafe_code)]`). The pinned
  protocol XML is `wayland-protocols-wlr 0.3.8`
  `wlr-protocols/unstable/wlr-layer-shell-unstable-v1.xml` (highest version
  in that XML is 5; Pikes intentionally advertises 4). Production server
  types come via Smithay's reexport; `wayland-protocols-wlr = 0.3.8` is only
  a client-enabled dev-dependency (already in `Cargo.lock`, cached offline).
  The fixed single output `HEADLESS-1` is advertised with
  `zxdg_output_manager_v1` v3 in addition to `wl_output` v4 (required by the
  real waybar output detector); `get_layer_surface` accepts the output
  argument (including NULL) but there is only one output, so no output
  removal or `closed` event path exists in this milestone.
- **Requests honoured and error mapping:**
  - `zwlr_layer_shell_v1.get_layer_surface(id, surface, output, layer,
    namespace)`: validates `layer` (`invalid_layer` 1 for unknown), rejects a
    surface that already has a role (`role` 0), rejects a surface with a
    non-null buffer pending/current or any prior wl_surface commit
    (`already_constructed` 2; attaching a null buffer is treated as
    bufferless, matching GTK/gtk-layer-shell), rejects namespaces longer than
    `MAX_NAMESPACE_LEN=64` bytes and a 17th simultaneous layer surface
    (`invalid_surface_state` 0 on the layer surface), then gives the
    `zwlr_layer_surface_v1` role and records stable authority insertion order
    (`LayerRegistry::insert`) and default state (background layer, no anchors,
    size 0×0, zone 0, zero margins, keyboard `none`). `destroy` (v3) is a
    clean no-op; client disconnect and wl_surface destruction retire the role
    through Smithay destructor ordering regardless of destroy order.
  - `zwlr_layer_surface_v1`: `set_size` (width/height each ≤
    `MAX_SURFACE_DIM=4096`, else `invalid_size` 1); `set_anchor` (bitfield only
    bits 0..3, else `invalid_anchor` 2); `set_exclusive_zone` (-1..=4096, else
    `invalid_size` 1; -1 = do not reserve and do not move, 0 = neutral,
    positive = reserve); `set_margin` (each component -4096..=4096, else
    `invalid_size` 1); `set_keyboard_interactivity` (`none` 0, `exclusive` 1,
    `on_demand` 2 since v4, else `invalid_keyboard_interactivity` 3);
    `set_layer` (v2; invalid value raises shell `invalid_layer`);
    `ack_configure`; `destroy`; `get_popup` is rejected with layer-surface
    `invalid_surface_state` and no popup object is created. All requests are
    applied to double-buffered `LayerState` on the owning `wl_surface.commit`;
    invalid request values post a protocol error to the offending object only
    and do not panic or touch accepted scene state. Per-session protocol
    objects are bounded (≤ `MAX_LAYERS=16` layer surfaces; existing seat/
    surface bounds unchanged).
- **Configure/ack state machine:** after `get_layer_surface` the first
  `wl_surface.commit` must be bufferless. A null-buffer attach (`attach(nil)`)
  counts as bufferless for the initial handshake (real GTK panels do this).
  The authority computes geometry/assigned size from the pending state and
  sends `configure(serial, width, height)` with a non-zero monotonic serial
  (incremented/wrapped skipping 0). The client must call `ack_configure` with
  a serial that was sent, is > the last acknowledged serial and ≤ the latest
  sent serial; zero/unknown/duplicate/stale acks post `invalid_surface_state`.
  A buffer commit is accepted only after the initial configure and an ack of
  the **latest** sent serial (`old_acked == Some(old_serial)`); a non-null
  buffer before the initial configure/ack posts `invalid_surface_state`.
  Subsequent state-only commits that change applied layer state or assigned
  geometry send a new configure with a new serial; unchanged commits do not.
  Geometry assignment follows the layer-shell rules in `core/layer.rs`:
  zero size requires both opposite anchors (`invalid_size` otherwise),
  margins apply only on anchored edges, two opposite anchors center an
  explicit size or span available space for zero size, one anchor aligns to
  that edge (+margin), no anchors center; coordinates are output-clamped and
  checked. A null-buffer commit on a **mapped** surface unmaps it and resets
  its configure state/geometry to post-role defaults while preserving
  protocol identity, registry insertion order and monotonic serial/acked
  watermark; null attach before mapping is only a state commit. Remap
  requires a fresh bufferless commit → configure(serial) → ack → buffer
  commit. Unmapped/covered layer commits follow existing release/callback
  rules; fully covered updates still release the buffer and complete
  callbacks without publishing a worker frame (existing D45 skip).
- **Layers, explicit stacking and input focus:** scene stacking order is
  background < bottom < regular toplevels/WM windows < top < overlay. Within a
  layer, mapped surfaces keep stable **authority insertion order** assigned
  at `get_layer_surface` (never surface protocol ids; opposite-id insertion
  is verified against the independent scalar oracle). The ordered layer
  the ordered layer vector is integrated into the existing explicit authority order / IPC v6
  `LayerMeta.stack` bottom→top order and worker/GL/guest composition, so the
  existing full/damage recomposition and unchanged-layer reuse rules apply.
  Layer surfaces are not WM windows: they are excluded from `wm_layout`,
  tiling, workspace membership, focus-cycle shortcuts and `wm_focus`; they
  persist across WM workspace switches with their exclusive zones. Pointer
  hit-testing is top-to-bottom overlay > top > regular toplevels > bottom >
  background with stable in-layer order; `pointer_focus` follows the topmost
  mapped surface under the pointer. Keyboard focus follows layer
  interactivity: a mapped top/overlay surface with `exclusive` takes keyboard
  focus away from regular toplevels; `on_demand` becomes focused on pointer
  click; `none` never takes keyboard focus. While a layer owns keyboard
  focus, key/modifier delivery goes to that layer and WM bound shortcuts are
  not consumed; removing/unmapping the layer restores regular WM focus and
  sends enter/leave. Physical held-key/modifier state remains authority-level
  (D34) and input routing/status remains responsive while the worker stalls.
- **Exclusive zones and usable area / atomic layout:** a positive
  `exclusive_zone` reserves space only when its anchors deduce exactly one
  edge by the normative rule: exactly one of top/bottom with 0 or 2
  horizontal anchors, or exactly one of left/right with 0 or 2 vertical
  anchors (i.e. an edge panel or an edge panel spanning both perpendicular
  edges). It reserves `zone + margin_on_that_edge` (clamped ≥0 and to the
  output axis); per edge, multiple mapped surfaces combine by **max**, not
  sum; opposite edges clamp deterministically so usable area never leaves
  the output (`usable_area = x,y,w,h` status; a fully reserved axis yields
  zero extent). Zero and -1 zones reserve nothing; this minimal subset does
  **not** reposition non-reserving (`0`/`-1`) layer surfaces around other
  zones. WM tiling uses the usable area as the dwindle root work area: a single
  window fills the usable rect (e.g. 320×216 below a 24 px top panel); multiple
  windows recursively split boxes inside it. Mapping, state/zone/size change, unmap or
  destroy of a reserving panel recomputes struts/usable area and re-tiles
  affected regular windows atomically in the same D42 WM/scene transaction
  (one scene generation/message/frame); under backpressure the whole target
  is deferred/coalesced in the single bounded pending target without partial
  zone/layout/output/configures, and converges when budget frees. Workspace
  switches keep layer registry, mapped surfaces and zones; hidden-workspace
  regular windows remain hidden/retained under the zone. If no regular window
  is affected, the output stays unchanged.
- **Omarchy theme contract (minimal):** authority option `pikes session
  --theme PATH` (and `pikes worker --background RRGGBB|#RRGGBB`) reads at most
  `MAX_THEME_BYTES=64 KiB`/1024 lines of a pinned `colors.toml` directly (no
  shell, no arbitrary command, no general TOML parser): simple `key =
  "value"` lines; `#` full-line comments, `[section]` headers and unknown
  keys ignored; `background`, `foreground` and `accent` must each be exact
  `#RRGGBB`; malformed/oversized/missing input falls back to the existing
  default background and status reports `theme_source=default` /
  `theme_background=default`. On success status reports `theme_source=file`
  and six-digit `theme_background`, and the authority passes the derived
  XRGB background to the replaceable worker so root/empty-workspace and panel
  pixels share the theme. `lab/theme_panel_config.sh COLORS_TOML OUTDIR
  [HEIGHT]` is a POSIX `sh`+`awk` fixture adapter (no Python, no evaluation)
  reading the same three keys, validating hex and emitting a deterministic
  waybar `config.json` + `style.css`: one top bar (default height 24), static
  left/right custom modules (no clock/scripts/interval updates so pixels do
  not race recovery), window background = theme background, left module
  background = theme accent with background-colored text, right module
  background = theme foreground with background-colored text. The court reads
  the actual pinned `/usr/share/omarchy/themes/tokyo-night/colors.toml`
  (`#1a1b26`, `#a9b1d6`, `#7aa2f7`) and checks generated CSS contains those
  exact hex values. Pixel checks compare exact XRGB bytes: top-band center
  background region `x=100..220,y=0..24` all `#1a1b26`, ≥200 exact accent
  pixels in `x=0..80,y=0..24`, ≥200 exact foreground pixels in
  `x=250..320,y=0..24`; workspace-2 empty area `y=24..240` all exact theme
  background (authority `--theme` root); no OCR or glyph oracle is used.
- **Layer court (`tests/layer_court.rs`, `./lab/run layer-court`):** ignored
  in the default suite; timeout `PIKES_LAYER_COURT_TIMEOUT=360`, offline,
  private runtime/home, artifacts under `lab/artifacts/layer-court-*` with
  summaries `layer-court-panel-terminal-recovery.txt` and
  `layer-court-panel-stacking-input.txt` (plus console/cgroup metrics).
  Scenario 1 (`real_panel_terminal_theme_recovery_and_panel_liveness`): real
  unmodified waybar panel (actual theme adapter config) maps with
  configure/ack (`layer=top`, anchors top|left|right, size 0×24, exclusive
  zone 24, namespace `waybar`, configured/acked), reserves `usable_area=0,24,
  320,216`; real unmodified foot terminal tiles at `(0,24,320,216)` with
  configure 320×216; exact theme panel/root pixels as above; workspace switch
  to 2 keeps panel/zone/mapped state and exact theme root; switch back
  re-tiles; idle SIGKILL and active `restore_pause` SIGKILL of the
  presentation worker restore byte-exact pre-kill pixels (panel+theme+tiled
  terminal, FNV-1a hashes recorded), same epoch progression/new worker PID,
  accepted/active connections and connection ids unchanged (2 connections,
  panel+terminal, no reconnect), panel/terminal PIDs unchanged, panel layer
  serial/acked/mapped/geometry unchanged, no stale/duplicate/rejected
  completions; post-recovery synthetic typing reaches the focused foot PTY
  (proof `ef`, then `gh` after active recovery) and the panel band remains
  byte-identical; synthetic pointer over the panel selects the panel layer
  with keyboard focus still on the terminal, synthetic click leaves it
  mapped/rendered/alive; bound FD growth ≤+16 and authority RSS growth
  ≤+32 MiB; clean teardown verifies panel/terminal/children/authority/worker
  PIDs gone and each scenario <90 s. Scenario 2
  (`real_panel_stacking_oracle_workspaces_and_input_routing`): real waybar
  panel plus deterministic layer-shell SHM clients for background, two bottom
  surfaces and two top surfaces created in opposite-id deferred order, a
  regular `xdg_toplevel`, overlay, an exclusive-keyboard top client and an
  on-demand top client; independent scalar oracle composes the authority
  order background < bottom(early above late) < regular < panel(top, inserted
  first) < top(late then early) < overlay and byte-compares full output,
  including a content-only top update verified with `worker_damage_recomposes`
  and workspace-2 hiding regular windows while layers/panel persist; pointer
  routing to panel/on-demand/regular and keyboard routing (exclusive takes
  focus, receives key/modifiers, WM shortcut not consumed; unmap restores
  window focus; on-demand click takes focus; window click restores) are
  exercised against the real panel. Bounds: ignored by default; invoked only
  through `./lab/run layer-court`; no artificial sleep loop; no host devices.
- **Default-suite coverage:** `tests/layer_shell.rs` (5 deterministic SHM
  tests, no panel binary) covers handshake/configure/ack/error matrix and
  lifecycle/destroy ordering/disconnect cleanup, stacking pixel oracle with
  opposite-id order/damage/covered commit, exclusive-zone retiling/clamping/
  workspace retention, keyboard interactivity/pointer/focus restoration, and
  panel change under in-flight backpressure (atomic defer/coalesce/retry);
  `src/core/layer.rs` and `src/core/theme.rs` carry pure geometry/strut/order/
  bounds and bounded theme parser unit tests; `src/core/input.rs` adds layer
  hit-testing/focus tests. Existing app-court, wm-court and D45 paths remain
  green.

## 24. Multi-window WM/transaction benchmark court contract (`tests/bench.rs` `workload9`–`workload15`, `./lab/run bench`)

- **Scope and non-claims:** this is a controlled software headless SHM
  benchmark court (fixed 320×240 XRGB8888 output, release profile, bounded
  lab), not GPU/DRM/KMS/physical presentation, seat/input/lock, multi-output,
  real-desktop frame-rate or production-SLO evidence. Monolithic control is
  the benchmark-only in-process presenter (`--wm
  --bench-in-process-presenter`, §8.1) and has no worker recovery. All
  workloads use deterministic solid XRGB client frames and exact
  `expected_solid_scene` pixel oracles, not text/glyph rendering.
- **Controls and equivalence:** each workload runs three paired modes
  back-to-back in the same bench container: `monolithic_control` (real Wayland
  clients + same authority protocol/WM reducer/transactions/snapshot copies/
  composition/output, memory snapshots, no worker process/IPC/memfd/fd), and
  split `arena`/`copy` (`--wm --snapshot-transport arena|copy`, persistent
  authority + separate software worker over SOCK_SEQPACKET). The in-process
  control executes the worker's ordered-layer reuse/damage/occlusion/skip
  decisions and records the same `PresentedStats` counters, so parity is
  checked rather than assumed. Clients: `WmPipelinedClient` (real
  non-reconnecting SHM xdg-toplevel, configurable source size, 4 buffers,
  solid color by `(client, frame)`, callback/release/latency tracking).
  Assertions: exact final output oracle; callbacks/releases exactly once; no
  rejected/stale/duplicate completions; accepted/active connection IDs
  preserved; worker PID/workers_spawned unchanged; arena `retiring_slots=0`
  and bounded/free arena; monolithic 0 IPC/fds; split arena 0 IPC fds; split
  copy one fd per visible layer per scene message; exact cross-mode parity of
  output frame count, snapshot count/bytes, worker reuse/composed-pixel/full/
  damage/skipped counters, hidden commits and WM command/accepted counters.
- **Scenarios (release frame counts):** `workload9` two tiled `160×240`
  windows, one updating (`600` frames, 8 warmup; 1 reused layer, 38,400-px
  damage/commit); `workload10` three tiled `106/106/108×240` windows all
  independently updating (`250` frames/client = 750, 6 warmup; 2 reused, one
  tile 25,440/25,440/25,920 px per commit); `workload11` four clients on two
  workspaces (`160×240` tiles), `600` commits + `30` interleaved WM shortcut
  transactions every 20 commits (`Alt+h/l`, `Alt+Shift+h/l`, `Alt+2/1` via the
  same private `ctl.sock` synthetic input path in all modes), strict
  deterministic round-robin commit order; exercises atomic scenes, swap/
  workspace full recomposes, hidden commits, focus configures; `workload12`
  sparse `40×30` small updater beside static `160×240` (`800` frames, 8
  warmup; 1,200-px damage/commit); `workload13` hidden-workspace animation
  (`2` hidden windows × `400` frames on workspace 1 while workspace 2 shows a
  static full window; asserts zero output frames, zero scene-generation delta,
  zero IPC, retained snapshots, and after uncommitted backing overwrite the
  switch back shows the retained updated colors); `workload14` static
  three-window idle (`400 ms`, settles 50 ms) asserting zero server/worker
  CPU, zero context switches, unchanged RSS/FDs/output; `workload15`
  (D92) ten clients / ten mapped windows / ten workspaces with eight visible
  tiles (`8×40×240` + `2×320×240` sources), an attached external real-Lua
  adapter process with seven configured native bindings, and two phases:
  `content` (320 content-only visible commits; asserts 0 configures, 0 layout
  recomputations, cache reuses > 0, parity of output/snapshots/worker stats)
  and `layout` (320 commits + 20 interleaved shortcut transactions exercising
  swap/workspace/focus/configures; asserts configures > 0 and cache
  recomputes/invalidation); release runs three trials per phase/mode and prints
  mean/sd/min/max for total client+authority+worker+adapter CPU, authority+
  worker CPU, p50/p99 latency, aggregate layout recomputations/reuses and
  configure deltas. Adapter CPU is sampled per-task schedstat alongside
  authority/worker/client; in the recorded runs the attached adapter was idle
  during frame phases (0 ns delta), so no active-adapter overhead is claimed.
  Debug runs use reduced bounded frame counts for default-suite function/parity
  checks; release `./lab/run bench` is the measurement profile, repeated for
  ≥3 fresh paired samples in `docs/evidence.md`.
- **Coalesced/deferred backpressure (not paired):** the synchronous in-process
  monolithic presenter cannot enter D42 deferred/coalesced pending-target
  state, so this court does not time that path (all final workload11 samples
  record `wm_tx_deferred=0`, `wm_tx_coalesced=0`). It is covered by
  `tests/wm.rs` saturation/restoration tests and `tests/faults_extended.rs
  --suite wm`.
- **Artifacts:** `./lab/run bench` writes release console/metrics under
  `lab/artifacts/bench-*`; the D47 evidence record cites five fresh paired
  samples. No production optimization is claimed; split CPU overhead remains
  an observed software-headless property.

## 25. M1.4 fail-closed secure session locking (`ext-session-lock-v1`, `./lab/run lock-court`)

- **Scope and non-claims:** Pikes implements a deliberately small,
  authority-owned `ext-session-lock-v1` **version 1** subset on the fixed
  headless software output. The pinned `wayland-protocols 0.32.8` staging
  protocol XML/API is used (the `staging` cargo feature was already cached in
  `Cargo.lock`; no new crates or network). This is **session-lock state,
  trusted-locker authorization, delegated-authenticated takeover and secure
  scene/input isolation only**: the authority has **no PAM UI, password or
  credential handling** (real authentication lives in the trusted locker
  process; the lab fixture uses a documented test-only local credential
  file), no physical input (evdev/libinput/udev), no seatd/logind/libseat/VT
  switching, no production seat manager (the separate §26 guest-local
  seat/virtual-device input is a **guest-only uinput/evdev seat fixture**,
  not a production seat manager or host/physical device), no GPU/DRM/
  physical scanout, no multi-output/hotplug and no Omarchy lock-plugin/
  Quickshell compatibility claim. Only the bounded headless lab software SHM
  worker is used.
- **Advertised protocol/globals and bounds:** the authority creates only
  `ext_session_lock_manager_v1` v1 (`lock`, `destroy`). Clients bind
  `ext_session_lock_v1` v1 (`get_lock_surface`, `unlock_and_destroy`,
  `destroy`) and `ext_session_lock_surface_v1` v1 (`ack_configure`,
  `destroy`); no higher versions exist. Per-lock resources are bounded:
  `LOCK_OUTPUT_COUNT=1` (output slot 0), `MAX_LOCK_SURFACES=4`,
  `MAX_LOCK_SCENE_LAYERS=5` (secure blank + up to four lock layers). Pure
  state (`src/core/lock.rs`, `#![deny(unsafe_code)]`) owns the configure/ack/
  commit handshake and constants; protocol objects/configuration live only in
  the authority (`src/session/wayland.rs`, `src/session/mod.rs`).
  A lock surface receives an immediate `configure(serial, 320, 240)` with a
  nonzero serial; `ack_configure` accepts only nonzero serials not newer than
  the latest sent and strictly greater than the consumed watermark
  (`invalid_serial` otherwise). A commit before the first ack is
  `commit_before_first_ack`; a null/absent buffer at any time is `null_buffer`;
  a buffer not exactly matching the acked width/height is
  `dimensions_mismatch`; a wl_surface already having a role is `role`; a second
  lock surface for the same output is `duplicate_output`; a wl_surface with a
  buffer attached/committed before `get_lock_surface` is
  `already_constructed`. Protocol errors are posted on the appropriate lock or
  lock-surface object and terminate the offending connection while leaving the
  session fail-closed (never auto-unlocked).
- **Authority-owned lock state machine (survives worker replacement):**
  `SessionLockPhase` is `Unlocked -> Engaging -> Locked -> Unlocked` with a
  fail-closed `Lost` phase that can leave only through the authenticated
  trusted-locker takeover handshake (never auto-unlock). All lock state
  (`lock_phase`, owning connection/object, lock surfaces, per-output committed
  evidence, lock content order, retained secret blank layer, pre-lock WM
  focus, trusted-locker/owner history) is authority state and is never held by
  the worker.
  - **Unlocked:** no lock; second-lock requests are accepted (first lock grant
    moves to `Engaging`).
  - **Engaging:** granted lock request. **Immediately** on grant the authority
    suppresses ordinary input routing (keyboard/pointer leave), cancels any
    deferred WM target, creates/caches an opaque authority-owned solid secure
    blank snapshot (`SECURE_BLANK_COLOR = [0x00,0x00,0x00,0xFF]`, 320×240) and
    presents a lock-only scene (secure blank at the bottom, committed lock
    surfaces above). If the current worker has any restoration in progress,
    coalesced/pending scene, in-flight presentation or queued outbound message,
    the authority **fences** it (`Event::WorkerFence`: non-blocking SIGKILL and
    quarantine the current worker, clear queues/in-flight, advance epoch, spawn
    a replacement without waiting) before sending
    any locked scene, so queued unlocked content cannot publish after the lock
    request. `locked` is sent only when: (a) the current worker epoch is
    `Running`; (b) the current worker has acknowledged/presented a lock scene
    at least at `lock_required_generation`
    (`scene_acked_generation >= lock_required_generation`); and (c) every
    relevant output slot 0..`LOCK_OUTPUT_COUNT` has a live lock surface whose
    matching buffer was committed and whose secure presentation is verified
    for the current epoch (`lock_outputs_committed == 1` and
    `lock_outputs_secure_verified == 1`; D62 defines the shared per-output
    evidence predicate in `src/session/mod.rs`). Thus a `locked` event always
    follows a presented secure frame for every output; before that the output
    shows only the opaque secure blank or committed lock content, never
    ordinary scene pixels. A `get_lock_surface` for the
    already-used output/lock object after loss is rejected; a second
    `ext_session_lock_manager.lock` while Engaging/Locked/Lost immediately
    receives `finished` once, leaves the original lock untouched, and
    increments `lock_rejected_requests` (status `lock_rejected_requests`).
  - **Locked:** only lock surfaces may be visible; ordinary WM/layer/panel
    content stays retained in `core.scene` but is hidden from the visible set,
    worker scenes and `Hello`. Lock-surface commits update the lock frame and
    present through the current worker epoch (callbacks complete after worker
    acknowledgement); `locked` is sent exactly once per lock object. Layout,
    workspace, focus, layer/panel stacking and exclusive zones/usable area
    remain retained for unlock. A second `lock` request on the same or another
    connection receives `finished` and cannot steal/replace the lock.
  - **Lock-state admission of ordinary scene/config changes (D106):** the
    deterministic reducer (`src/core/mod.rs`) rejects ordinary
    `WmTransaction` and `Commit` events with `StateError::Locked` whenever
    `lock_active` is true (Engaging/Locked/Lost) or a coalesced lock/unlock
    override scene is pending. This is the root admission check, independent
    of callers. An adapter install that changes WM gaps/borders/config is
    therefore rejected whole with `err install token=<t> reason=locked`
    during Engaging, Locked, Lost and lock-state worker recovery, and retains
    the last-known-good binding table and style; no ordinary scene,
    presentation effect or configure update is emitted while the secure
    blank/lock scene is active. Worker recovery restores only the lock scene;
    after an authenticated `unlock_and_destroy` the same install is accepted
    atomically and the ordinary scene/config behavior resumes. Regressions:
    `tests/session_lock.rs` config reload during Engaging, Locked, Lost and
    recovering (`restore_pause`) with exact blank/lock/bordered pixels and
    no added ordinary layer.
  - **Unlocked (valid unlock):** only the owning `ext_session_lock_v1`
    object/connection's `unlock_and_destroy` while `Locked` is valid. It
    atomically applies `UnlockScene` (removes every lock key from the retained
    scene, including the secure blank, and presents the complete ordered
    ordinary scene — WM tiled windows + background/bottom/top/overlay layers —
    again), clears lock objects/evidence/secure blank, restores prior WM/
    toplevel focus and emits focus/pointer enter with a clean held-key array,
    and increments `lock_unlocks`. `unlock_and_destroy` while `Engaging` or
    without an active lock is a protocol error (`invalid_unlock`, connection
    terminated) and fails closed; `destroy` after `locked` is
    `invalid_destroy` and fails closed with retained lock content.
  - **Lost (fail-closed lock):** lock client disconnect/crash,
    protocol-error termination, or `destroy` before/after locked without a
    valid `unlock_and_destroy` moves the session to `Lost`. It **never
    unlocks** and **never restores ordinary content** without the
    authenticated trusted takeover below: last committed lock surface content
    is retained (`lock_retain_on_loss=1` where present) or the opaque secure
    blank remains if no lock surface was committed; ordinary input has no
    focus (`keyboard_focus=-`, `pointer_focus=-`); ordinary clients stay
    connected/protocol-valid with hidden retained commits; second/untrusted
    lock requests receive `finished`; worker recovery restores the retained
    lock scene. `destroy` before `locked` is accepted as a valid cancel
    request but leaves the session fail-closed (`Lost` with blank or retained
    content as applicable); its connection is recorded and barred from
    takeover. Destroying the active lock surface while `Locked` (lock object
    still owned) falls back to the opaque secure blank per protocol while the
    session remains `Locked` and the owner may still call
    `unlock_and_destroy`.
  - **Trusted-locker policy (default fail-closed):** every
    `ext_session_lock_manager_v1.lock` request is authorized by peer identity
    and channel, not merely by `Unlocked`: (a) the client must be accepted on
    the authority's private trusted-locker socket (`<socket>-lock`, mode 0600
    in the 0700 runtime dir) and not the ordinary Wayland socket; (b) the
    peer credentials (`SO_PEERCRED` pid/uid via the pinned
    `wayland-server`/`wayland-backend` API) must match the authority euid; and
    (c) `/proc/<pid>/exe` must resolve to one of the startup
    `--trusted-locker PATH` executable allowlist entries (canonicalized once,
    bounded to `MAX_TRUSTED_LOCKERS=8`). The allowlist defaults empty: with
    no configured trusted locker policy, **all lock requests are rejected with
    `finished` without entering `Engaging` and without any display, blank,
    input, scene or client-state change** (`lock_rejected_requests`,
    `lock_rejected_unauthorized`, status `trusted_locker_policy=none`).
    Untrusted clients (ordinary socket, wrong exe, wrong uid, unresolvable
    `/proc/<pid>/exe`) are bounded rejected with the same counters/journal
    (`session_lock` `rejected_unauthorized` / `rejected_second`). This is a
    minimal trusted-executable policy, not a sandbox against a compromised
    same-uid trusted process or its passed descriptors; production trust is
    the configured locker executable and the authority still owns all lock
    state, handshake and fail-closed transitions. Lock engagement is also
    refused fail-closed while the retired-worker quarantine is full
    (`lock_rejected_quarantine`).
  - **Authenticated takeover of `Lost` (delegated authentication):** a new
    trusted locker connection may take over a `Lost` lock only after an
    explicit one-shot handshake on the private `ctl.sock`: (1)
    `lock-takeover-challenge` from a trusted-locker peer (SO_PEERCRED + same
    executable allowlist/uid check) returns `ok nonce=N` (monotonic one-shot
    nonce, TTL 5 s, bounded to `MAX_TAKEOVER_CHALLENGES=4`, one outstanding
    per pid); (2) the trusted locker performs the actual user authentication
    out of band (in production PAM/etc. inside the trusted locker; the
    authority never sees credentials) and sends `lock-takeover-authorize
    NONCE` on the same peer identity; any authorize attempt consumes that
    peer's outstanding challenge, so wrong/expired/duplicate/replayed nonces
    are rejected and counted (`lock_takeover_rejected_auth`, journal
    `takeover_rejected`), with bounded authorizations
    (`MAX_TAKEOVER_AUTHORIZATIONS=4`, TTL 5 s, one per pid); (3) a `lock`
    request on the trusted-locker socket from the authorized peer pid/uid
    consumes the one-shot authorization and enters a fresh `Engaging`
    takeover: old lost lock records/content are retired (old lock keys
    removed from the core lock scene through a secure-blank-only `LockScene`,
    snapshots released, old owner connection/object and any barred prior
    owner connection cannot authorize), the session stays locked with input
    isolated and the secure blank maintained, and a fresh lock surface
    configure/ack/commit plus presented secure frame is still required before
    `locked`; only then can the new owner's `unlock_and_destroy` restore the
    retained ordinary scene/input. A worker fence during takeover is
    non-blocking and keeps the blank/lock-only scene; worker kill during
    takeover/auth failure keeps fail-closed lock state. Untrusted or
    unauthenticated takeover attempts receive `finished` with no state/display/
    input change; repeated hostile attempts are bounded and journaled
    (`takeover_started`/`takeover_rejected`).
  - **Non-blocking worker retirement and bounded quarantine:** the authority
    event loop performs **zero blocking worker operations** (static guard in
    `tests/authority_boundary.rs` forbids `.wait()`, `waitpid`, thread
    sleeps, `.output()`, `.status()` in production `src/core`, `src/session`,
    `src/ipc.rs`, `src/output.rs`, `src/ctl.rs`). Worker failure, stall and
    lock fencing signal `SIGKILL` without waiting and move the child/ipc pair
    into a bounded retired-worker quarantine list (`MAX_RETIRED_WORKERS=8`),
    keeping its epoch in `live_reader_epochs` so arena slots, snapshot/epoch
    mappings and IPC resources are never reused until a non-blocking
    `try_wait` proves the child reaped (`retired_workers=0`); retired sockets
    are drained/rejected through existing stale-completion rules. Epoch
    isolation is preserved: fencing advances the core epoch, clears outbound
    queues/shadow/in-flight, rotates to a per-epoch output file and rejects
    old-epoch completions, so a still-alive old worker can never publish an
    unlocked frame after lock engagement. The quarantine list is polled by
    event-loop timers (`RETIRED_POLL_INTERVAL=10 ms` bounded wakeups only
    while unreaped entries exist) and non-blocking dispatch; at the bound new
    worker spawns are refused fail-closed (`worker_spawn_refused` reason
    `quarantine_full`, `quarantine_full_refusals`,
    `quarantine_spawn_waiting`) and lock engagement/takeover is refused
    (`lock_rejected_quarantine`), with no unbounded growth. When a quarantined
    child later reaps (or exits), resources are reclaimed and the refused
    spawn is retried automatically; a permanently unreapable child stays
    bounded/quarantined and rejected rather than reused or waited on. The
    lab-only `--test-quarantine-hold PATH` hook defers `try_wait` while a
    marker file exists to deterministically simulate an unreapable D-state
    child; it is a test simulation, never set in production.
  - **Incomplete lock / no evidence:** while a lock is granted but no lock
    surface has committed for every output, the authority keeps the lock in
    `Engaging`, shows only the opaque secure blank (or nothing but the worker
    background if the bounded snapshot budget refuses the blank allocation —
    ordinary pixels are never shown), suppresses ordinary input, rejects
    second locks with `finished`, and never sends `locked`. If the lock
    client/object is lost in this state, the session enters `Lost` with the
    secure blank (or retained content) and stays permanently fail-closed.
- **Input isolation:** while `InputState.lock_active()` is true (any phase
  other than `Unlocked`), effective keyboard focus is the first live lock
  surface (or none in `Lost`), pointer hit-testing considers only lock
  surfaces, and ordinary toplevel/layer focus is cleared with leave events on
  activation. Synthetic `ctl.sock` key/modifier/pointer-move/button/axis input
  and any other authority input path route **only** to the lock surface; WM
  shortcuts are not consumed while locked; ordinary clients receive no
  key/modifier/motion/button/axis events and no new focus. Physical held state
  (D34) remains authority-owned: a held key's release while locked is routed
  to the lock surface (or `no-focus` if lost) and is removed from `keys_down`,
  so unlock's keyboard enter carries a clean key array and no phantom held state
  leaks to the restored ordinary client. Unlock restores the prior toplevel/
  WM focus (and layer focus rules if no toplevel was focused) and pointer
  focus; layer/panel and widget state are unchanged.
- **Layer/panel precedence and hidden ordinary state:** the lock scene is
  authored as secure blank (bottom) + committed lock surface layers (per-output
  order) and presented by the worker as the complete visible scene, above all
  ordinary WM, background/bottom/top/overlay layers and panels; no ordinary
  pixels can appear above or between lock layers. Ordinary window/layer commits
  while locked are accepted into retained state with callbacks completed
  immediately (`complete_callbacks_now`) and snapshots bounded; they do not
  bump the scene generation, generate presenter work, or wake the worker
  (`hidden_commits`), and are presented exactly once on valid unlock if still
  current. WM/layer layout, workspace, exclusive zones and focus are retained.
- **Stale worker/epoch and recovery rules:** lock state is in the authority,
  so any worker SIGKILL (during acquisition, steady locked, client loss, or an
  authorized unlock transition) causes a replacement epoch whose `Hello` is
  built from the authority's current visible order: the secure blank/lock
  content while locked or lost, or the retained ordinary scene after a valid
  unlock. Old worker epochs write only their own epoch output file, which is
  never linked as the current output; the authority rejects stale-epoch and
  unknown/duplicate completions (`stale_rejected`, `duplicates_ignored`) and
  keeps the locked scene unchanged. A lock request fences any non-clean worker
  so queued ordinary frames cannot publish. Under in-flight saturation
  (`MAX_IN_FLIGHT=64`), a lock/unlock scene that cannot be sent immediately in
  `Running` is coalesced into one bounded `pending_override_scene` and flushed
  when budget frees (worker messages remain bounded); saturation tests prove
  no saturated ordinary frame publishes while locking and the latest retained
  ordinary frame converges after unlock. No replacement client connections are
  created on recovery; accepted connection ids and active client connections
  are preserved.
- **Executable court (`tests/lock_court.rs`, `./lab/run lock-court`):**
  ignored in the default suite; builds with non-default feature
  `lock-fixture` (optional already-pinned `wayland-client`, no new crate);
  timeout `PIKES_LOCK_COURT_TIMEOUT=480`; offline, bounded, private runtime/
  home; artifacts `lab/artifacts/lock-court-*` with inner summaries
  `lock-court-real-panel-terminal.txt`, `lock-court-process-client-loss.txt`,
  `lock-court-worker-recovery-matrix.txt`,
  `lock-court-takeover-auth.txt` plus console/cgroup metrics.
  Scenarios: (1) real unmodified `foot` terminal + real unmodified `waybar`
  Omarchy theme panel behind a deterministic trusted lock client with
  `wl_seat`: exact lock-frame pixels (320×240 solid lock color, zero panel/
  terminal pixels), PTY proof file remains unchanged while locked, lock
  client receives typed keys/pointer/button/axis proof, focus is on the lock
  surface (ordinary focus cleared), worker SIGKILL while locked restores
  exact lock pixels on a new epoch with same connections/PIDs/focus, valid
  unlock restores panel+tiled terminal pixels byte-exactly (FNV hash equal)
  and the same PTY connection accepts post-unlock input (`ab` → `ab,gh`),
  panel/foot PIDs/connections unchanged, FD/RSS bounded (`fd_max <=
  baseline+16`, RSS delta `<=32 MiB`), clean teardown PIDs gone. (2) real
  `pikes lock-client` fixture process (feature `lock-fixture`) on the trusted
  socket requests/acks/commits/locks, receives input proof from `ctl.sock`
  synthetic input, is `SIGKILL`ed: authority enters `Lost`, retains exact
  lock pixels, second lock gets `finished`, ordinary input is `no-focus`/no
  events, worker `SIGKILL` during `Lost` replaces the worker and restores the
  retained lock scene with no replacement connections, and a concurrent
  output monitor observes only the locked frame (forbidden unlocked-frame
  samples `0`). (3) deterministic matrix: paused unlocked epoch fenced by
  lock acquisition (forbidden ordinary frame never published), stale-epoch
  and duplicate-epoch completion injection while locked
  (`stale_rejected/duplicates_ignored >=1`, callbacks once, lock pixels
  intact), worker `SIGKILL` during an authorized unlock transition (paused
  after import then killed → replacement restores exact retained ordinary
  frame, no partial/lock leak), and `recv_pause` saturation (80 attempts →
  64 accepted in-flight/16 rejected, lock request fences paused epoch, no
  saturated ordinary frame published, unlock converges to latest retained
  ordinary frame). (4) trusted-locker/takeover/quarantine court: real
  `pikes lock-client` process lock → `SIGKILL` → `Lost` (worker kill during
  lost/auth failure keeps fail-closed), untrusted/unauthenticated takeover
  rejected (`finished`, still `Lost`, retained pixels), missing/wrong test
  auth file rejected (`auth-denied`), valid test auth (`auth-ok`) completes
  challenge+authorize+fresh lock surface/commit/lock then unlock restoring
  exact ordinary scene/input on the same connection with output monitor
  `forbidden=0`; plus real-process lock acquisition fencing a paused worker
  while a test quarantine hold keeps one retired child unreaped (authority
  status latency bounded, arena slot pinned/quarantined, no unlocked frame
  leak, reaping after hold release reclaims slot, unlock restores frame).
  All monitors assert forbidden-frame count 0 and court runs are bounded in
  one container with clean teardown.
- **Default-suite coverage (no real apps):** `tests/session_lock.rs` (13
  tests) covers normative lock flow/configure/ack/commit/config serial errors
  and the full lock/lock-surface error matrix (commit before first ack, null
  buffer, dimension mismatch, invalid serial, duplicate output, surface role,
  already constructed) failing closed to the secure blank with no `locked`
  event; second-lock `finished` rejection; `invalid_unlock`/
  `invalid_destroy`; lock-surface update and destroy-to-blank fallback;
  input isolation (ordinary leave/no events, lock-only key/modifier/pointer/
  button/axis events, WM shortcut not consumed, D34 held release, unlock focus
  and clean enter); WM+layer/panel precedence and retained tiled/layer scene
  restoration; lock client disconnect/acquisition loss policy and worker
  recovery of lost lock; worker fence, stale completion rejection and exact
  unlock restore; trusted-locker policy fail-closed matrix (no policy default,
  allowlist mismatch, untrusted ordinary socket channel) with no state/
  display/input change; authenticated takeover matrix (untrusted, trusted
  without auth, wrong/replayed one-shot nonce, worker kill during takeover,
  fresh lock surface/commit/lock, second lock rejection, unlock restoration
  and input restart); non-blocking fence quarantine with arena slot pinning,
  responsiveness/latency bounds and release/reclaim; quarantine-bound
  spawn/lock refusal, bounded hostile attempts and recovery after reaping.
  Pure unit tests in `src/core/lock.rs` (2) cover the bounded
  constants/secure blank key/handshake state machine. Existing app-court,
  wm-court, layer-court, faults, boundary, and default suites remain green.
- **Budgets and guards (documented and checked):** zero blocking worker
  operations in production authority paths (static source guard in
  `tests/authority_boundary.rs`, 9 boundary tests total; separate worker
  process EGL waits and non-default guest/DRM court harness orchestration are
  outside the authority event-loop scope and documented in evidence); zero renderer/GPU/
  DRM/EGL/GBM/libseat tokens in production core/session/ipc/output/ctl
  (existing boundary guard); zero LLM/model runtime dependency (the optional
  diagnostic model remains proposal-only/future and absent from this binary);
  bounded queues/allocations (existing `MAX_IN_FLIGHT=64`,
  `MAX_LAYERS`, `MAX_LOCK_SURFACES=4`, `MAX_OUTBOUND_WORKER_MESSAGES=256`,
  journal/snapshot/control/arena bounds, plus new `MAX_RETIRED_WORKERS=8`,
  `MAX_TRUSTED_LOCKERS=8`, `MAX_TAKEOVER_CHALLENGES=4`,
  `MAX_TAKEOVER_AUTHORIZATIONS=4`, TTL 5 s); zero idle-wakeup regression
  (idle benchmark unchanged; RETIRED_POLL_INTERVAL wakeups occur only while
  a quarantined worker is unreaped). Footprint measured fresh in the bounded
  lab (pre-RC regeneration in `docs/architecture-budget.md` / `docs/evidence.md`):
  release binary with `debug = 1` **26,236,808 bytes** unstripped and
  **2,395,000 bytes** as a stripped deployment copy (`strip`), `ldd` only
  `libgcc_s.so.1`/`libc.so.6`/`ld-linux`, 64 unique normal Rust dependency
  crates (70 including build edges), ready/no-client authority RSS baseline
  ~4124 KiB (courts with clients ~6.4–8 MiB); the historical 25,866,096-byte
  figure was the unstripped debug-info release binary, not the deployment
  artifact; no heavyweight verification tooling added.

**Honest remaining M1.4 gaps:** no PAM implementation, password or credential
handling in the authority—real authentication is delegated to the trusted
locker process (the lab fixture's runtime credential file is a test-only
mechanism, not production authentication); no physical keyboard/pointer/seat
device ownership; no seatd/logind/libseat/VT switching or login session; the
§26 guest-local seat broker and virtual-device input are a **guest-only seat
fixture**, not a production seat manager, and no host/physical device is used;
no session-termination command beyond external authority process termination;
no multi-output lock evidence (one fixed output); no GPU/DRM/physical scanout;
no nested/physical session evidence.

## 26. Guest-local seat broker and virtual-device kernel input court (`seat-court`)

- **Scope and non-claims:** a non-default, **guest-only** feature
  (`seat-court = ["drm-session-court", "lock-fixture"]`, no new crates,
  `Cargo.lock` unchanged) with modules `src/backend/seat_broker.rs`,
  `seat_client.rs` and `seat_court.rs` gated behind that feature. It runs
  only inside the existing disposable QEMU TCG guest (512 MiB/2 vCPU,
  `-accel tcg`, `/dev/kvm` absent, `-net none`, read-only 9p staging, serial
  cap 4 MiB, guest timeout 300 s, container timeout 480 s). It is a
  **guest-local seat fixture** owning virtual input devices and delivering
  normalized events to the authority; it is explicitly **not** `seatd`,
  `logind`, `libseat`, VT switching, DRM-master/device mediation or a
  production seat manager. DRM ownership in the guest remains with the
  existing replaceable DRM worker/keeper (§19/§22); no DRM ownership moves
  into the authority. All results are guest-local virtual-device evidence;
  no physical input/device, host device, network or GPU/R2/R3 claim is made.
- **Virtual device method (uinput):** the pinned guest kernel has
  `CONFIG_INPUT=y`, `CONFIG_INPUT_EVDEV=y` and `CONFIG_INPUT_UINPUT=m`
  (kernel `7.3.9-arch1-1`); the guest module closure now includes
  `drivers/input/misc/uinput.ko` from the pinned `linux` package
  (`guest.lock` rebuilt; no package/snapshot change). Init creates
  `/dev/input` after mounting devtmpfs and reports
  `node_uinput=present`. The guest broker opens `/dev/uinput`, configures a
  virtual keyboard (`pikes-vkbd`, EV_KEY subset including modifiers) and a
  virtual pointer (`pikes-vmouse`, EV_REL X/Y/WHEEL/HWHEEL + BTN_* buttons),
  creates both devices, finds the kernel-created `/dev/input/event*` nodes by
  `EVIOCGNAME`, and reads real kernel evdev events. Stimulus commands on the
  broker stdin (`key CODE pressed|released`, `btn CODE ...`, `rel DX DY`,
  `wheel N`, `hwheel N`, `stats`, `quit`) only write real `input_event`
  records to the uinput device; the authority sees only events read back
  from kernel evdev through the broker. Normalization: keyboard `EV_KEY`
  codes are forwarded as Linux input keycodes; broker tracks
  Shift/Control/Alt/Caps from modifier keycodes and emits `modifiers` masks
  (Shift=1, Lock=2, Control=4, Mod1=8); `EV_REL` is accumulated and clamped
  to the guest headless output `[0,319]×[0,239]` and emitted as absolute
  `pointer-move`; `REL_WHEEL`/`REL_HWHEEL` map to vertical/horizontal axis
  `value = raw * 15.0`; mouse `EV_KEY` buttons forward raw Linux button
  codes. `virtio-input`/QMP was not needed and is not used.
- **Broker/seat semantics:** the broker process is the guest-local seat
  owner/broker: it alone opens `/dev/uinput` and `/dev/input/event*`, bounds
  device/event records and prints/writes bounded counters
  (`uinput_commands`, `uinput_events`, `evdev_events`, `forwarded`, per-kind
  counts, `errors`). It is replaceable: SIGKILL closes its uinput fds and the
  kernel destroys those virtual devices; a restarted broker creates fresh
  devices/event nodes, connects a new same-uid input source and input resumes
  without a client reconnect or lock change. Authority-side broker loss
  clears held physical keys/buttons/modifiers and emits legal releases/
  modifiers-0 to current focus (D34) without touching lock state; locked
  sessions stay locked and input continues to lock-only focus after restart.
  Device open/close/restart/reconnect is bounded; no privileged host/DRM
  device access is mediated because none exists in the guest fixture.
- **Authority input-source IPC (`input.sock`, `--input-source`,
  `--trusted-input-source PATH`):** neutral trusted-broker Unix stream in the
  0700 runtime dir (mode 0600). Trust policy is **default fail-closed:** with
  no configured `--trusted-input-source PATH` (bounded ≤8 canonical
  executables) every connection is rejected. A connection is trusted only if
  `SO_PEERCRED` has the authority euid and `/proc/<pid>/exe` resolves to a
  configured executable; identity is checked at accept and re-checked when
  the pending `hello` handshake completes (documented TOCTOU limit: a
  compromised same-uid allowed executable is inside the trust boundary).
  New connections occupy bounded pending-handshake slots
  (`MAX_INPUT_PENDING = 2`) and **never** replace/displace the active source at
  accept time. Only after identity + a valid bounded `hello` handshake does
  the authority atomically swap: release the old source's held physical state
  through the normal focused routing path (D34), detach the old source, then
  attach the new one. Malformed, oversized, incomplete, stalled (2 s handshake
  timeout) or untrusted pending connections are rejected without touching the
  active source or its held state; a hostile client cannot displace or DoS the
  active broker. Lines are ASCII, ≤ `MAX_INPUT_LINE_BYTES = 2048` bytes, ≤6
  whitespace tokens; first line must be
  `hello caps=<keyboard,pointer subset> name=<1..=31 [A-Za-z0-9_.-]>`
  (capabilities required, duplicate/unknown caps rejected). Subsequent typed
  events: `key <u32> pressed|released`, `modifiers <u32> <u32> <u32> <u32>`,
  `keymap <total> <offset> <hex>` (≤256 KiB decoded total, ≤900 decoded bytes
  per chunk, even hex digits, `0 <= offset < total`), `pointer-move <i32>
  <i32>`, `pointer-button <u32> pressed|released`, `pointer-axis <axis_u32>
  <f64>`. Offset 0 explicitly starts a new transfer and discards any prior
  partial; nonzero chunks must match the staged total and exact next expected
  offset. Out-of-order, duplicate, overlapping, wrong-total, out-of-range,
  oversized, malformed and post-completion chunks are rejected with bounded
  `keymap_chunk`/`keymap_offset`/`keymap_interrupted`/`keymap_overflow`/
  `keymap_hex` diagnostics and abandon staging without altering the active
  descriptor. Incomplete staged bytes are also discarded on input-source
  retirement/replacement/disconnect/rejection, worker-epoch fence and session
  reset while the last-known-good descriptor is retained (D187/§88).
  Events require the matching announced capability and current source epoch;
  `keymap` requires the keyboard capability, validates/stages outside any
  client-visible state, installs atomically only on a complete valid NUL-free
  text, retains the last-known-good descriptor on rejection and increments
  `keymap_generation`/`keymap_installs`/`keymap_rejected`/
  `keymap_last_error` without exposing keymap text. All values reuse the
  bounded `InputState` limits (keycode ≤ `0x3ff`, button ≤ `0xffff`, coords in
  `[-4096,4096]`, finite axis `|v| ≤ 4096`, ≤32 keys/≤16 buttons). Malformed,
  unknown, out-of-range, oversized
  or capability-unauthorized active lines close the active source fail-closed,
  increment `input_source_rejected`, clear held physical state and never
  deliver a partial event. Nonblocking service: max 2 accepts/4 read calls/
  2048 bytes/32 lines per event-loop iteration; incomplete lines are buffered
  within the 256-byte bound. Disconnect/EOF/replacement never blocks
  presentation/protocol/input dispatch; journal records closed `input_source`
  events (`Attached`/`Detached`/`Rejected`/`Delivered` + outcome, no
  `keycodes/buttons/coordinates/names) and status exposes the `input_source_*`
  keys (§6) including `input_source_policy`, `input_source_trusted_sources`
  and `input_source_pending`, plus bounded `keymap_*` diagnostics.
  Normalized events travel through the same
  authority focus/serial/WM/lock routing as other seat input; the lab-only
  `ctl.sock` synthetic hooks remain separate (compiled only with `lab-hooks`)
  and are not used as the guest production input path.
- **Guest court scenarios (`./lab/run seat-court`, `mode=seat-court`):**
  three phases in one disposable guest with deterministic SHM client
  fixtures (`pikes seat-client`, which continuously pumps Wayland and writes
  per-event keyboard/modifier/pointer proof files with serials; real
  unmodified `foot` is not staged in the guest and this is an explicit
  honest limit—`foot`/`waybar` remain covered by the host app/WM/layer/lock
  courts). (1) **Unmanaged overlapping stacking + real input + recovery:**
  authority `--presenter software --input-source`, two 160×120 clients at
  origin (B topmost), broker virtual keyboard/pointer stimulus produces
  Shift/modifiers, key press/release, pointer enter/motion/button/axis,
  leave/re-enter; proof files show focus only on topmost B, nonzero
  increasing serials, exact keymap events; headless output matches an
  independent exact 320×240 pixel oracle for topmost B; `count` seeded worker
  SIGKILL cycles with a held key verify exact restored pixels, unchanged
  client connection identities, released/continued input on the same
  connections and exact post-recovery frames; broker SIGKILL with a held key
  clears held state (release emitted/keys_down=0), restarted broker creates
  fresh uinput devices and forwards real evdev again with connections
  unchanged. (2) **WM tiling pointer/stacking:** authority `--wm` with two
  clients tiled by `wm_layout`; broker pointer hits the correct tile
  (surface-local coords/leave-enter), button reaches only the hit tile and
  keyboard reaches only WM focus; serials increasing. (3) **Lock isolation,
  recovery, broker restart and loss:** trusted `pikes lock-client` on the
  private `<socket>-lock` channel engages the fail-closed lock; virtual
  keyboard/modifiers/pointer/button/axis reach only the lock client/proof,
  ordinary client proof is unchanged, output matches exact lock pixels;
  broker kill/restart and worker SIGKILL while locked keep `lock_phase=locked`,
  `locked=1`, exact lock pixels, unchanged connections and lock-only input;
  unlock restores ordinary content/focus/input; a second lock then lock-client
  SIGKILL enters `Lost`, retains exact lock content across virtual input and a
  further worker kill, and ordinary client proofs never receive input. Bounds
  checked: authority FD growth ≤48, RSS growth ≤128 MiB, broker/client FDs
  ≤64; clean teardown.
- **Default-suite tests (no guest, `lab-hooks` enabled by `./lab/run test`):**
  `tests/input_source.rs` (10 tests) uses a fake broker over the real socket:
  capability announcement/translation (key/modifiers/pointer/button/axis,
  serials), same-uid/0600/0700 checks, replacement, malformed/oversized/
  unauthorized rejection, partial-line/stall responsiveness, keymap atomic
  staged install/last-known-good/high-keycode delivery/fresh-fd reuse and
  keyboard-capability/epoch fencing, broker disconnect
  releasing held state and preventing phantom keys on a later focus, lock
  isolation + broker loss/restart + worker kill staying locked,
  worker-stalled/replacement input delivery, default fail-closed policy and
  untrusted same-uid executable rejection without displacing the active
  broker, and bounded pending-handshake slots/timeouts that keep the old source
  working until identity + hello swap; `tests/authority_boundary.rs` now has
  **13** tests including seat-court/hook feature/module gating guards, the
  `src/session/mod.rs <= 7000` line budget and the no-blocking/no-renderer
  guards in production core/session/ipc/output/ctl.
  Remaining honest gaps: deterministic guest client (not real foot inside
  the guest); single headless output; no physical devices/hotplug, no
  production seat manager/seatd/logind/libseat/VT/DRM-master mediation, no
  key-repeat timers/full XKB layout, no GPU/physical scanout or nested
  session.

## 27. Bounded accelerated-to-software presenter fallback (`./lab/run fallback-court`, D51)

- **Scope and honest non-claims:** this implements a bounded, one-way
  **accelerated-to-software presenter fallback** in the production session
  authority so that a failing accelerated presentation worker does not
  disconnect applications. In this lab "accelerated" is still Mesa
  llvmpipe/surfaceless EGL (the `accelerated-gl` software-GL worker), **not
  hardware acceleration**; there is no physical GPU, DRM/KMS scanout,
  physical input/seat manager, production PAM/lock authentication, Hyprland
  fallback or automatic re-promotion to accelerated. The authority stays
  renderer-neutral (no renderer/DRM/EGL/GBM/seat tokens; no new crates). The
  production authority, pure core and worker IPC are unchanged in ownership:
  the authority owns accepted clients, protocol objects, committed scene,
  snapshots, input, lock state and epochs; the worker only composes.
- **Presenter preference and plumbing:** `SessionConfig.presenter_mode` is the
  initial preference. `--presenter software|accelerated|auto|guest` selects
  it (`auto` = `accelerated` when compiled with `accelerated-gl`, else
  `software`; default `software`). The pure enum
  `core::presenter::PresenterMode` is re-exported as `session::PresenterMode`;
  the authority passes only its label to the worker command line and status.
  Fallback applies only to an `accelerated` preference (target `software`);
  `software` and `guest` preferences have no fallback target and preserve
  their existing bounded restart/`Degraded` behavior. `--presenter
  accelerated` without the feature still fails at startup as before. The
  benchmark-only in-process presenter is unchanged and has no fallback.
- **Pure deterministic fallback policy (`src/core/presenter.rs`):**
  `PresenterFallback` is clock-free, IO-free, unsafe-free state with
  `FALLBACK_MAX_CONSECUTIVE_FAILURES = 3`, `FALLBACK_FAILURE_WINDOW_MS =
  60_000`, `FALLBACK_MAX_FAILURES_IN_WINDOW = 5` and a fixed
  `FALLBACK_FAILURE_RING_CAPACITY = 8` timestamp ring. The authority supplies a
  monotonic millisecond event timestamp only on failure transitions
  (`started.elapsed()`); there is zero presenter work per frame. It is notified
  of worker failures in `SessionState::handle_worker_failure` (only for the
  current epoch after the existing stale-epoch filter) and of verified
  restoration completion (`old_phase != Running -> Running`, the same point
  that records `restoration_completed`). Failure criteria: **all**
  `FailureReason` values count (`Exit`, `Stall`, `Protocol`, `SpawnFailed`,
  `WorkerError`).
  1. **Startup failure:** if the preferred accelerated presenter has never
     reached a verified `Running` restoration since session start, the first
     failure (spawn refusal, startup/readiness exit before `Ready`, stall, or
     protocol error) immediately falls back. This is bounded at one failure
     and avoids wasting retries on a presenter that cannot initialize.
  2. **Runtime failures:** after a verified `Running` restoration has been
     observed, a single crash followed by successful recovery resets the
     consecutive streak and stays accelerated. Fallback occurs on the third
     **consecutive** failure without an intervening verified `Running`
     restoration (`ConsecutiveFailures`). A crash boundary that kills a
     replacement during recovery/startup counts toward the streak. Normal
     isolated crashes (including the 101-recovery accelerated court) never
     trigger fallback.
  3. **Bounded failure-rate budget (anti-flapping):** independently of the
     consecutive streak, recent preferred-presenter failure timestamps are
     retained in a fixed 8-entry ring; the fifth failure within the 60 s
     window triggers `FailureRate` even when every crash is followed by a
     verified restoration. Isolated failures separated by more than the window
     never trigger (single-kill recovery stays accelerated), memory is fixed
     and there is no allocation. Once fallen back the policy is one-way; the
     failure ring is never consulted for software failures.
  4. **One-way, no flapping:** the first fallback switches the current
     presenter from `accelerated` to `software` once. There is no automatic
     re-promotion to accelerated. Subsequent software failures are governed
     by the existing core bound `MAX_RESTART_ATTEMPTS = 4` (five consecutive
     failures -> `Degraded`, `worker_pid=0`, no further spawns); clients stay
     connected/retained. At the runtime threshold (3) the core replacement
     attempt uses the existing bounded backoff; at the startup threshold (1)
     backoff is 0. No unbounded restart/fallback loop exists.
- **Supervisor integration and bounds:** on a fallback decision, the
  authority records the closed journal event `presenter_fallback` (kind
  `presenter_fallback`, fields from/to presenter codes, fallback reason code,
  consecutive failure count; record epoch = replacement epoch) and lets the
  normal `Event::WorkerFailed` transition advance the epoch, invalidate and
  rotate the per-epoch published output, clear in-flight/queued state and
  schedule the next spawn. `spawn_worker` reads the current presenter for
  `--presenter`; the same `Hello`/restoration-watermark path restores the
  authority-owned scene into the software worker. D49 non-blocking
  retirement/quarantine (`MAX_RETIRED_WORKERS=8`) is reused unchanged: if the
  retired quarantine is full, spawn is refused fail-closed and retried
  non-blockingly after reap, with no resource reuse before proven retirement.
  Status exposes: `worker_presenter` (current), `presenter_preferred`,
  `presenter_transitions` (0 or 1), `presenter_failures` (total failures while
  the preferred presenter was current, including an isolated earlier crash),
  `fallback_threshold=3`, `presenter_failures_in_window` (bounded current
  window count), `presenter_failure_window_ms=60000`,
  `presenter_failure_budget=5`, `fallback_used`, `fallback_reason`
  (`startup_failure|consecutive_failures|failure_rate|-`), `fallback_epoch`,
  `fallback_spawns` (successful software spawns after fallback), lab-only
  `test_presenter_fail` (with `lab-hooks`) and the existing `workers_spawned`,
  `restarts`, `consecutive_failures`, `epoch`, `retired_workers` and
  quarantine counters.
- **Test-only failure injection (compiled only with `lab-hooks`):**
  `--test-presenter-fail MODE[:KIND][:COUNT]` (session startup) and private ctl
  `test-presenter-fail SPEC|none` arm a bounded, strictly parsed counter scoped
  to one presenter mode and kind: `spawn` (spawn refusal before any process) or
  `exit_start` (the spawned worker exits before `Ready` via the existing
  one-shot/single-process fault argument). It performs no shell evaluation,
  path lookup or arbitrary command execution, is empty/off by default, and is
  not compiled into the production binary; see §29.
- **Preservation invariants across fallback:** because fallback is a normal
  authority-side worker failure/epoch transition, all existing invariants
  hold: accepted/active client connections and `ConnectionId`s are unchanged
  (no disconnect/reconnect; client PIDs unchanged); surface/xdg identity, size
  and configure state are unchanged; WM layout/workspace/focus, layer-shell
  panel/exclusive zone/theme/usable area, hidden retained snapshots and
  per-epoch output ownership are unchanged; callbacks/releases remain legal
  and watermarked; stale/old-epoch completions are rejected by the existing
  epoch rules and retired sockets never apply effects; lock state stays
  authority-owned/fail-closed (`Engaging`/`Locked`/`Lost`), lock scenes are
  restored with the secure blank or committed lock content and never show
  ordinary content, input remains lock-only, and a valid unlock after fallback
  restores the retained ordinary scene/focus; software failure after fallback
  with lock active remains fail-closed in `Locked` (bounded `Degraded`, no
  ordinary frame). **Pixel oracle:** both presenters emit XRGB8888 with output
  alpha forced `0xFF`; `fallback-court` verifies byte-exact equality between
  the accelerated frame before failure and the software-restored frame after
  fallback for deterministic solid lock/theme/terminal scenes (including real
  `waybar` + `foot` under WM/theme), and the existing `gl-seam` oracle verifies
  the software-GL composer matches the software reference bytes. No
  normalization/alpha difference was observed; exact byte equality is
  asserted.
- **Court scenarios (`tests/fallback_court.rs`, feature `accelerated-gl`,
  `#[ignore]`, run by `./lab/run fallback-court --release
  --features accelerated-gl --test fallback_court -- --ignored
  --test-threads=1 --nocapture`, offline bounded container, artifacts
  `lab/artifacts/fallback-court-*`):**
  1. **Baseline + single-kill non-fallback + stale accelerated completion:**
     real `foot` renders under accelerated; one SIGKILL recovers on accelerated
     (epoch 1->2, same connection/PID/focus, byte-exact pixels), an armed
     stale-epoch completion from the replacement is rejected
     (`stale_rejected=1`, `duplicates_ignored=0`), fallback stays unused, and
     typing continues (`abc` -> `d`).
  2. **Initial startup/readiness failure:** first accelerated spawn exits before
     `Ready` (`accelerated:exit_start:1`) -> immediate software fallback at
     epoch 2 (`startup_failure`, 1 failure, 1 transition), real `waybar` panel
     with exact Omarchy theme regions/exclusive zone + real `foot` tiled below,
     typed proof, unchanged panel/terminal PIDs/connections, no further
     retries; one journal `presenter_fallback` record.
  3. **Replacement startup/readiness failures with connected apps:** real
     `waybar` + `foot` running under the accelerated presenter; kill + two
     `exit_start` replacement failures reach the consecutive threshold ->
     fallback at epoch 4, exact accelerated->software byte equality for the
     panel+terminal frame, panel/usable-area/theme/layout/connection IDs/PIDs
     retained, terminal typing continues, `workers_spawned=4`,
     `fallback_spawns=1`, `restarts=3`, no further transitions.
  4. **Repeated runtime failures and software-failure bound:** real `foot`
     active; kill healthy accelerated worker, kill its `before_ready_pause`
     replacement during recovery, refuse the next accelerated spawn ->
     fallback at epoch 4 (`consecutive_failures`, streak 3, transitions 1),
     exact restored pixels (same hash as accelerated), same connection/PID,
     typing continues under software, then software failure with bounded test
     hook degrades (`restarts 3->7`, `consecutive_failures=5`,
     `worker_pid=0`, clients retained, no re-promotion/flap).
  5. **Fallback while locked + unlock + locked software degradation:** real
     `foot` hidden under a trusted `ext-session-lock-v1` fixture; kill + two
     refused accelerated spawns -> fallback at epoch 4 while `lock_phase=locked`,
     exact solid lock pixels restored, output monitor forbids ordinary/unrelated
     frames, input stays lock-only, terminal proof unchanged; unlock restores
     exact ordinary scene/focus and typing; a second lock + software failure
     degrades boundedly while staying `Locked` with lock-only input and no
     ordinary frame leak.
  6. **Accelerated failure during lock engagement:** paused unlocked frame in
     the old accelerated epoch is fenced by lock request; three failed
     accelerated spawns (bounded hook) trigger fallback at epoch 6 while the
     lock is `engaging` with `lock_surfaces=0`; secure blank is restored by the
     software worker, output monitor allows only secure blank/lock (pre-lock
     ordinary allowed only at epoch <= paused epoch) and reports no leak; the
     lock handshake then locks/unlocks normally, paused input (`x`) is preserved
     and `e+Return` proof is `xe`, focus/connections unchanged.
  7. **Failure-rate budget across successful restorations:** one fixture client
     commits a frame, then five worker SIGKILLs each followed by a verified
     accelerated restoration and another client commit (consecutive streak
     stays 1). Failure 5 triggers fallback with `fallback_reason=failure_rate`,
     `presenter_failures_in_window=5`, `presenter_failure_budget=5`,
     `presenter_failure_window_ms=60000`, unchanged connection identity and
     byte/output continuity; a subsequent software kill stays on software with
     one transition (no flap).
- **Default-suite coverage (with `lab-hooks` for hook tests):** `src/core/presenter.rs`
  unit tests (9: startup immediate, single-crash non-fallback,
  threshold/non-flapping, inclusive/never-zero threshold, software/guest never
  fall back, all failure reasons count, repeated restore-crash cycles trigger
  failure rate, slow separated failures stay accelerated, inclusive window
  boundary and bounded ring); `tests/fallback.rs` (4: software status/single-
  kill no fallback, bounded test-hook degradation with `workers_spawned=0`,
  strict bounded spec parser, `--presenter auto` resolves software without the
  feature). `tests/authority_boundary.rs` is 13/13 (including hook compile-out,
  module budget and footprint guards).
- **Honest gaps:** accelerated in this lab is llvmpipe software-GL only; no
  hardware/DRM/physical evidence. No automatic re-promotion/retry policy is
  implemented (one-way by design). Guest presenter has no fallback target.
  Quarantine-full fallback failure is covered by the existing D49 quarantine
  tests/contract, not a dedicated fallback-court scenario. The full
  100,000-recovery campaign is NOT RUN after this supervisor state-machine
  change; bounded 1000/1000 headless and WM debug shards plus 101x2 faults ran
  instead. No full physical/lock-auth/session login claim is made.

## 28. M1.5 native Omarchy adapter, real Quickshell slice and end-to-end desktop recovery court (`./lab/run omarchy-court`, D52)

- **Scope and honest non-claims:** this is the smallest native adapter and real
  Quickshell shell slice that demonstrates an Omarchy-style desktop continuing
  after the Pikes presentation worker is killed. It is **not** a complete
  Omarchy or Hyprland emulator, not the fixture `shell/shell.qml`/plugin host,
  not Hyprland `.socket.sock`/`.socket2.sock` or `Quickshell.Hyprland`
  compatibility, and not the Omarchy shell IPC target set (`omarchy-shell`
  `shell`/plugin targets/`applyTheme` remain unimplemented). Real Quickshell
  0.3.2 runs a Pikes-authored minimal QML bar slice against the production
  authority; `waybar` remains covered by the separate M1.3 layer court. There
  is no production PAM/auth UI, no physical GPU/DRM/KMS/scanout, no physical
  input/seat/logind/VT, no multi-output/hotplug, no XWayland, no idle/
  notifications/tray/portals or clipboard history/sync (lean selection
  mediation is §40 and not exercised by this court), and the lab is the fixed
  320x240 headless software output only. Every claim below is software-headless
  lab evidence.
- **Authority additions (bounded, deterministic, renderer-neutral):**
  - `--theme PATH` now retains all three keys already parsed by the bounded
    `core::theme` parser: `background`, `foreground`, `accent`. Status exposes
    `theme_background`, `theme_foreground`, `theme_accent` and `theme_source`
    (`file|default`); missing/malformed/oversized input keeps the existing
    default background and reports `-` for unavailable colors. No new parser,
    theme engine, asset/font/icon database or shell evaluation is added.
  - `xdg_toplevel.set_title`/`set_app_id` are stored as bounded display labels
    (max 128/64 UTF-8 bytes, truncated on a char boundary, control characters
    stripped) in the authority's `XdgSurfaceRecord`; they survive unmap/remap
    and are cleared on toplevel destroy/connection removal. They are display
    metadata only: never executed, never used for policy/routing and never
    emitted raw in status/logs (the adapter state hex-encodes them).
  - Closed private `ctl.sock` commands (existing nonblocking queue bounds,
    deadlines and 32 KiB response cap still apply):
    `omarchy-state` (read-only bounded snapshot), `omarchy-workspace N`
    (`1..=WORKSPACE_COUNT`, requires `--wm` and unlocked; submits the existing
    authority-owned `WmCommand::SwitchWorkspace`) and `omarchy-focus next|prev`
    (requires `--wm` and unlocked; submits the existing `FocusNext`/`FocusPrev`).
    Commands fail closed with explicit `err` for invalid/extra arguments,
    out-of-range workspace, `--wm` disabled, `core.lock_active()` or any
    non-`Unlocked` lock phase. No arbitrary command execution or shell/path
    lookup exists in the authority; the authority still owns all state,
    scene, focus, lock, epochs and security decisions.
  - `omarchy-state` is a deterministic `key=value` snapshot capped at
    `MAX_OMARCHY_STATE_BYTES=16 KiB`: protocol version 1, `wm`, active workspace
    and count, one `workspace_entry=id,active,windows` per workspace, focused
    surface key plus hex `focus_app_hex`/`focus_title_hex`, truthful `locked`
    and `lock_phase`, theme source/three hex colors, usable area, mapped layer
    count, per-window bounded records
    `window=key,workspace,x,y,width,height,focused,visible,app_hex,title_hex`
    (at most `MAX_LAYERS`), and `windows_total`/`windows_emitted`/`truncated`.
    `focus_key`/`focus_app_hex`/`focus_title_hex` name the actual ordinary
    keyboard recipient (zero/none while locked or when a layer/panel owns
    input); `focused` is actual ordinary focus (at most one window) and
    `visible` is composed-scene membership (D188/§89). All untrusted strings
    are hex-encoded; all numbers/keys are validated.
- **Native adapter process (`src/omarchy.rs`, `pikes omarchy-adapter`):**
  separate production-neutral process (`authority_boundary` 11/11 asserts no
  renderer/DRM/EGL/GBM/seat tokens, no `Command`/process spawn, no `unsafe` in
  this module). CLI: `--runtime-dir DIR (--once | --watch [--interval-ms N]
  [--log PATH] | --workspace N | --focus next|prev)`. `--once` prints one
  state line; `--watch` polls the authority at `20..=1000 ms` (default 100),
  emits the initial state then on changes ordered diff events and the new
  state; `--workspace`/`--focus` construct only the closed typed authority
  commands (`omarchy-workspace N`, `omarchy-focus next|prev`) and return the
  authority `ok`/`err`. It owns no scene/security/epoch state and opens no
  network/session bus. Validation bounds: response <=64 KiB, <=512 lines,
  <=4096 bytes/line, <=32 workspaces, <=32 displayed windows, bounded surface
  keys/numbers, hex text decoded strictly as UTF-8 with no control characters,
  contiguous workspace ids with exactly one active id matching the active
  workspace, `locked` consistent with `lock_phase`, required fields present,
  focus key present in a focused visible window unless truncated, and window
  totals consistent with `truncated`. Malformed/unknown responses are rejected;
  unknown bounded keys are ignored for forward compatibility. The shell-facing
  protocol is newline-delimited JSON: `{"type":"state",...}` (version,
  wm, workspace, workspaceCount, workspaces, focus, windows, locked,
  lockPhase, theme{source,background,foreground,accent}, usableArea,
  layersMapped, windowsTotal, truncated), `{"type":"event","name":...}`
  (closed names `wm_changed`, `workspace_changed`, `focus_changed`,
  `windows_changed`, `lock_changed`, `theme_changed`, `panel_changed`) and
  `{"type":"error","message":...}`. Strings are JSON-escaped; title/app_id
  are bounded and never raw. `--log PATH` is an optional bounded
  (truncate-on-start, 256 KiB cap) court/receipt log; it is off by default and
  is not on the presentation/input path. `--watch` exits cleanly on broken
  stdout; polling is bounded and single-process per shell.
- **Real Quickshell slice (`lab/omarchy-slice/shell.qml`):** a real Quickshell
  0.3.2 process (Qt6 Wayland client, software Qt Quick backend
  `QT_QPA_PLATFORM=wayland`, `QT_QUICK_BACKEND=software`, private HOME/XDG
  dirs, network none) loads a minimal `ShellRoot` with one `PanelWindow` per
  `Quickshell.screens` entry: namespace `pikes-omarchy-slice`, layer `Top`,
  keyboard focus `None`, top/left/right anchors, 24 px height, exclusive zone
  24 (usable area `(0,24,320,216)`). Layout is deterministic for pixel checks:
  three 28x24 workspace blocks (active = exact theme accent fill with
  background-colored number; inactive = exact background with a 2 px
  foreground underline and foreground number), a left-aligned focus label
  (`appId:title`, `LOCKED:<phase>` while locked, `no-focus` otherwise) in exact
  theme foreground, and a 24x24 solid theme foreground status chip (`O`/`L` in
  background). Colors come only from adapter state (the same three Omarchy
  `colors.toml` keys). The QML `Process` runs `pikes omarchy-adapter --watch`
  and parses stdout with `SplitParser`; each workspace block has a `MouseArea`
  that invokes `Quickshell.execDetached` with the adapter binary and
  `--workspace N` through the same typed command path. On unexpected adapter
  exit it retries once after a fixed 200 ms timer (bounded; no loop storm). No
  plugin framework, services, Hyprland import, D-Bus/PAM, notifications, tray,
  wallpaper or fixture `shell.qml` is included. Observed non-fatal package
  warning: Quickshell 0.3.2 was built against Qt 6.12.0 while the pinned
  snapshot ships Qt 6.12.1; the slice ran and rendered in the court and the
  warning is recorded honestly, not hidden.
- **End-to-end court (`tests/omarchy_court.rs`, `#[ignore]`, run by
  `./lab/run omarchy-court` with the non-default `lock-fixture` feature,
  offline bounded container, timeout `PIKES_OMARCHY_COURT_TIMEOUT=720`, inner
  elapsed bound 180 s, artifacts `lab/artifacts/omarchy-court-*` plus inner
  `omarchy-court-*.txt`/adapter JSONL/quickshell logs):** one scenario launches
  the production authority with `--wm --theme /usr/share/omarchy/themes/tokyo-night/colors.toml`,
  the real Quickshell slice, its spawned real adapter process, two real
  unmodified `foot 1.29.0-2` terminals (`-T pikes-t1`/`-T pikes-t2`, `-a
  pikes.foot`) with PTY fixture scripts, and a real `ext-session-lock-v1`
  fixture client. Checks: panel layer/namespace/exclusive-zone/usable-area/
  theme pixel structure; adapter initial state and diff events; foot tiles
  `160x216` at `y=24`; panel pixel changes per focus/workspace and byte-exact
  equality when focus returns; adapter `--focus`/`--workspace` commands; a real
  synthetic pointer click on the Quickshell workspace block driving
  QML `MouseArea` -> `execDetached` adapter -> authority workspace switch;
  PTY proofs; then idle worker SIGKILL, active `restore_pause` + replacement
  SIGKILL, lock + worker SIGKILL while locked, and unlock: restored desktop/
  lock frames byte-exact, shell/adapter/foot PIDs, adapter process PID and all
  Wayland connection ids unchanged, adapter state consistent and lock
  truthful with commands rejected while locked, terminal typing continues, and
  bounded FD/RSS with clean teardown of every process. Default-suite coverage
  without Quickshell: `src/omarchy.rs` 5 unit tests, `tests/omarchy_adapter.rs`
  3 tests (state/commands, bounded watch/event log, fail-closed without
  `--wm`), `tests/authority_boundary.rs` 11/11.
- **Honest limits:** only the closed adapter subset and this Pikes-authored
  minimal QML slice are supported; no general Hyprland IPC/Quickshell.Hyprland
  emulation, no Omarchy shell plugin/IPC/`applyTheme`/lock-plugin/PAM flows, no
  theme assets/fonts/icons or live theme switching, no Wayland SSD titlebar/
  widget/toolkit or layer-shell subsurfaces/IME (minimal xdg popup/subsurface,
  layer-shell `get_popup` popups §48 and border-ring server-side-decoration
  support is §39/§41), no multi-output or
  fractional scaling, no
  physical GPU/input/seatd/logind/VT, no production lock authentication UI; the
  Qt package version warning above is a pinned-image observation, not resolved
  by rebuilding.
- **D143 update (current, test-only, software-headless):** a second ignored
  test `tests/omarchy_court.rs::unmodified_omarchy_shell_layer_ipc_menu_worker_recovery`
  (run by the same `./lab/run omarchy-court`) launches the actual unmodified
  pinned `/usr/share/omarchy/shell` tree via `quickshell -n -p
  /usr/share/omarchy/shell` against Pikes `--wm --theme` at fixed 320x240,
  with isolated HOME/XDG/runtime, `OMARCHY_PATH=/usr/share/omarchy` and direct
  `qs ipc -n -p /usr/share/omarchy/shell call --` (not the `omarchy-shell`
  CLI, because the pinned image lacks `socat`). It observes four startup
  layers/usable area `0,26,320,214`, `shell ping` and 44 plugins
  (`omarchy.bar` enabled/active, `omarchy.menu` enabled/known kind `menu`),
  the real `omarchy.menu` overlay layer on `toggle` (layer 3, full-output
  anchors, keyboard interactive, scene kind overlay at highest stack index 4,
  changed/nontrivial output), hide/reopen returning to the base layers/scene/
  baseline hash, and worker SIGKILL while the menu is open (epoch 1→2, worker
  PID changes, shell PID and accepted/active/connection ids unchanged, layout/
  scene restored, output epoch 2 byte-exact with `diff_pixels=0` and unchanged
  commit/scene-generation counters, post-recovery ping and hide/reopen/hide).
  The shell log is clean of fatal errors with counted expected warnings
  (Hyprland signature unset, IPC errors, `hyprctl` missing, DBus/PipeWire/
  network/`python3`/`inotifywait`/theme state/Qt ABI mismatch); `socat` is
  absent and shell descendants are reaped. Fresh artifact
  `omarchy-court-1798483632` PASS 2/2 (`elapsed_ms=2479`, container duration
  4 s, peak 259,010,560 B, oom 0); default suite `test-1798483713` 422
  passed/0 failed/41 ignored. Explicit gaps/non-claims: not a full Omarchy
  desktop; `HYPRLAND_INSTANCE_SIGNATURE` unset and `hyprctl` absent so
  `Quickshell.Hyprland` monitors/workspaces/toplevels/active-window, dock,
  global shortcuts, dispatch and `hyprctl` commands are NOT RUN;
  `omarchy-shell` CLI not used (no `socat`); no DBus/PipeWire/NetworkManager/
  UPower/PAM/polkit/network/audio/tray, no `python3`/agent collectors; menu
  overlay layer/scene/output verified but full menu item functionality is NOT
  verified; synthetic keyboard Escape is NOT RUN; no physical GPU/DRM/input/
  seat/login. See §53 and D143.
- **D144 clarification:** `pikes omarchy-adapter` (above) remains the closed
  native shell-slice adapter with its newline-JSON state/event protocol and
  typed `omarchy-state`/`omarchy-workspace`/`omarchy-focus` commands. It is
  **not** a Hyprland IPC implementation. The separate external
  `pikes-compat-hypr` process (§54) serves a closed Hyprland
  `.socket.sock`/`.socket2.sock` subset over the same authority state/commands
  for the observed pinned shell's `Quickshell.Hyprland`; this is not general
  Hyprland IPC/`hyprctl` emulation and does not replace the native adapter.

## 29. Pre-RC hardening contracts: trusted input-source replacement, lab-hooks compile-out, failure-rate budget, module/architectural budgets and footprint (`docs/architecture-budget.md`, D53–D55)

- **Input-source trust boundary and replacement ordering (D53):** the private
  `input.sock` remains mode 0600 in the 0700 runtime dir, but trust is
  default-fail-closed. Startup accepts bounded
  `--trusted-input-source PATH` entries (≤ `MAX_TRUSTED_INPUT_SOURCES = 8`,
  canonicalized once). A new connection is accepted only if its `SO_PEERCRED`
  pid/uid has the authority euid and `/proc/<pid>/exe` resolves to a configured
  executable; the same identity is re-checked when the pending `hello`
  completes, immediately before swap. Trust is not inferred from a mere existing
  session or same-uid match. `/proc/<pid>/exe` resolution has normal PID/exec
  TOCTOU limits; this is a minimal executable/channel policy, not a sandbox
  against a compromised allowed same-uid broker or passed descriptors.
- **Pending handshake slots and atomic swap:** new connections enter at most
  `MAX_INPUT_PENDING = 2` pending slots and never replace the active source at
  accept time. Pending handling reads at most bounded lines and requires the
  full valid `hello caps=... name=...` within `INPUT_HANDSHAKE_TIMEOUT = 2 s`.
  Malformed, oversized, incomplete, stalled or untrusted pending connections are
  rejected (`input_source_rejected`, journal `input_source` rejected) without
  touching the active source, its connection or held physical input state. Only
  after identity + handshake validation does the authority atomically release
  the old source's held key/button/modifier state through the normal focused
  routing path (D34), detach the old source, increment accepted/disconnects as
  applicable, and attach the new source. A hostile client cannot displace or
  DoS the active broker. Lock routing/isolation is unchanged: while locked, all
  source events route only to lock surfaces and broker loss/replacement never
  unlocks. Status exposes `input_source_policy` (`none|configured`),
  `input_source_trusted_sources`, `input_source_pending`, and the existing
  `input_source_*` counters.
- **Lab hooks compile-out (`lab-hooks` non-default feature):** synthetic input
  commands (`synthetic-key`, `synthetic-modifiers`, `synthetic-pointer-move/
  button/axis`), fault commands (`arm-fault`, `arm-output-fault`,
  `release-fault`), test presenter failure (`test-presenter-fail` /
  `--test-presenter-fail`), quarantine-hold (`--test-quarantine-hold`),
  worker faults (`--worker-fault`, worker `--fault`/`--fault-marker` and fault
  boundary constants/state), output fault rotation (`--fault-output-rotate`)
  and the lab input-source probe live only behind the non-default `lab-hooks`
  Cargo feature (`src/session/hooks.rs`, cfg-gated worker fault state/CLI
  branches, cfg-gated session/main branches). Production/default builds compile
  none of this code in: `default = []`; the default release binary contains no
  distinctive hook command/fault strings and rejects the hook CLI flags as
  unknown arguments; ctl returns `err unknown command` for hook commands.
  Static guards in `tests/authority_boundary.rs` assert the cfg/feature gating
  and absence of hook literals from production dispatch modules. Read-only
  `status`, `journal`, `omarchy-*`, lock-takeover and `quit` remain production
  control-plane commands.
- **Lab invocation and production build:** `./lab/run test`, `faults`,
  `faults-extended`, `bench`, `app-court`, `wm-court`, `layer-court`,
  `lock-court` (`lock-fixture,lab-hooks`), `fallback-court`
  (`accelerated-gl,lab-hooks`), `omarchy-court` (`lock-fixture,lab-hooks`) and
  the guest court scripts enable the features they need (including
  `lab-hooks`); `./lab/run build` and default `./lab/run clippy` compile without
  any lab feature. Direct `cargo test` without `--features lab-hooks` compiles
  the production boundary/lib tests but hook-dependent integration/court
  tests are expected to be run through the lab or with the feature; this is
  documented in README. Feature clippy is run for `lab-hooks` and existing
  non-default features.
- **Presenter failure-rate budget (D54, §27):** pure `core::presenter` retains
  startup-immediate and 3-consecutive rules and adds a fixed-capacity
  (8-entry) ring of failure timestamps with `FALLBACK_MAX_FAILURES_IN_WINDOW =
  5` within `FALLBACK_FAILURE_WINDOW_MS = 60_000`; the fifth failure in-window
  triggers one-way fallback with reason `failure_rate` even across successful
  restorations. Isolated failures separated by > window stay accelerated,
  memory is fixed with no per-frame calls/allocations; authority passes a
  monotonic millisecond timestamp only on failure transitions. Status exposes
  `presenter_failures_in_window`, `presenter_failure_window_ms=60000`,
  `presenter_failure_budget=5`, `fallback_reason` including `failure_rate`, and
  journal records the closed reason code. `fallback-court` scenario 7 exercises
  five crash→restore→client-activity cycles and confirms no flap. Production
  thresholds stay fixed; the lab-only `lab-hooks` flag
  `--test-presenter-failure-budget MAX[:WINDOW_MS]` lets the existing
  101-recovery accelerated court run its rapid-kill recovery invariants without
  triggering the default rate rule, and is compiled out of production.
- **Module extraction and architectural budgets (D55):** orchestration stays in
  `src/session/mod.rs` (budget ≤ 7000 lines; currently 6719, was 9065) with
  extracted modules `control.rs`, `status.rs`, `input_source.rs`, `trust.rs`,
  `lock_auth.rs`, `hooks.rs` (cfg), `in_process.rs`, `snapshot.rs`. Budgets and
  empirical measurements live in `docs/architecture-budget.md`: zero blocking
  worker ops, zero renderer/GPU deps in deterministic core/session, zero
  unbounded queues/allocations, zero LLM/model dependency, no unnecessary idle
  wakeups, production hook compile-out, compartmentalized protocol adapters/
  shell/test fixtures. Static guards enforce the line budget and module
  presence.
- **Footprint measurement contract:** `./lab/run footprint` builds the default
  release binary without features in the bounded offline container, measures
  the unstripped release artifact (debug = 1 retained), measures a stripped
  copy (`strip`), records `ldd`, unique Rust dependency counts (`cargo tree`,
  name-only normal/all edges), hook-string/CLI/ctl absence checks and a ready
  authority `VmRSS` baseline, writing `lab/artifacts/footprint-*/footprint.txt`.
  The deployment artifact must be reported separately from the debug-info
  release binary; the lab does not silently remove `debug = 1` from the release
  profile. Fresh measurements are in `docs/evidence.md` and
  `docs/architecture-budget.md`.
- **Honest non-claims:** software headless lab only; no production PAM/login,
  no physical input/seatd/logind/libseat/VT/production seat manager, no
  GPU/DRM/KMS/physical scanout, no Omarchy/Hyprland shell fallback, no runtime
  LLM/model integration; synthetic QEMU TCG guest courts are labelled
  separately.

## 30. Simplified P0 session-supervisor: deterministic startup admission boundary, reauth after admission, non-destructive health, fail-closed proven retirement, unique per-launch runtime ownership, preserved user session environment and safe startup-fallback taxonomy (`./lab/run session-fallback-court`, D60/D64/D65/D70/D74/D75)

- **Scope and non-claims:** Pikes provides a separate, bounded
  session-supervisor process and pure policy for authority lifecycle
  reporting, verified fallback, safe resource retirement and startup failure
  reporting. It is NOT part of the authority, frame path, input dispatch or
  worker IPC path; it owns no Wayland protocol objects/sockets/client
  connections/snapshots, adds no crate, runs no model, modifies no login/PAM/
  seat/DRM configuration and raises no privilege. Pikes does NOT implement a
  login manager, authentication system or general session orchestration: login
  lifecycle, authentication, seat acquisition and session termination remain
  delegated to existing Linux/session-manager facilities. In this lab the
  supervisor is exercised with the pinned image, bounded timeouts and a POSIX
  sh fixture command. The supervisor/fallback command in the default contract
  court is still a POSIX sh fixture; the separate bounded differential
  compatibility court now additionally runs the real pinned Hyprland 0.57.2
  **as the fallback compositor role** under the real in-guest supervisor
  fallback path inside the synthetic QEMU TCG guest (D79; see §35/D68 and the
  explicit definition below). Real desktop/login/PAM/seat/DRM supervisor
  fallback outside that synthetic guest remains **NOT RUN**. The supervisor
  preserves the user's existing `XDG_RUNTIME_DIR`/HOME/config/D-Bus/PipeWire
  for applications and keeps Pikes-owned sockets, state, logs and receipts in
  a unique atomically created private per-launch namespace (D74).
  `--freshly-authenticated-startup` is a trusted-context assertion supplied by
  a production login/session manager, **not** an authentication mechanism
  implemented by Pikes; passing the argv flag alone is not production
  authentication, and Pikes implements no PAM/login/VT/seat lifecycle.
- **Process modes and separation:** `pikes session-supervisor --runtime-root DIR`
  (also argv0 alias `pikes-session`) runs the IO glue in a separate process;
  pure policy lives in `src/core/session_supervisor.rs` (`#![deny(unsafe_code)]`,
  no clocks, IO, process handles, allocations, renderer/DRM/seat tokens or
  unsafe; fixed 64-entry receipt ring). `tests/authority_boundary.rs::
  session_supervisor_policy_is_pure_and_process_separate` guards purity and
  process separation (no `crate::session`, `wayland_server`, `smithay`, `sh -c`
  or `unsafe` in the glue). `src/main.rs` routes both names; production/default
  builds compile the supervisor without lab hooks.
- **Simplified responsibilities (D75):** the supervisor has four
  responsibilities only: (1) establish a unique authenticated session
  namespace and child environment; (2) enforce the deterministic startup
  admission boundary; (3) observe process health and prove retirement; and
  (4) terminate safely or permit an eligible fallback. Environment/runtime
  policy is one small helper and duplicated branches/tests were consolidated.
  Current lines: `src/core/session_supervisor.rs` 1,146 raw (production SLOC
  585 + 14 inline policy tests), `src/supervisor.rs` 1,738 raw (production SLOC
  1,400 + 6 fake-`/proc` unit tests), total 2,884 raw / 1,985 production SLOC;
  `src/session/mod.rs` remains 6,971 raw.
- **Deterministic startup admission boundary (D64/D74):** the supervisor creates
  a unique private per-launch namespace (D74: atomically created `l-<12hex>`
  0700 directory under `--runtime-root`) and a private gate directory
  (`<launch-dir>/authority-1/gate`, mode 0700) before
  spawning an authority and passes its path via the cleared child environment
  `PIKES_ADMISSION_GATE_DIR` (never argv, so arbitrary `--authority` commands
  are unaffected). Marker files are small regular files (mode 0600) with exact
  contents: the authority (a) validates the gate dir, (b) performs only
  private pre-admission setup (creates the 0700 runtime dir, output state,
  display globals and the private `ctl.sock`), (c) atomically publishes
  `pre_admission` **without creating any client-facing listener** (no Wayland
  socket, no `wayland-0-lock` trusted-locker socket, no `input.sock`), and
  (d) enters its event loop polling only the private control channel and a
  bounded 10 ms admission timer. It never uses blocking sleeps. Status exposes
  truthful `admission=pre_admission|admitted`. Only after the supervisor
  observes `pre_admission` and atomically publishes `admit` does the
  authority bind the client-facing listeners, spawn its initial worker, write
  `ready`, and atomically publish `admitted`; the supervisor releases only
  after that confirmation path and never writes `admit` after observing child
  exit. In addition `release_authority_gate` writes `admit` only when the
  authority's private `<runtime-dir>/ctl.sock` exists as a live socket (the
  pre-admission contract requires the private ctl socket before publishing
  `pre_admission`); if it is absent the supervisor returns without admitting and
  re-classifies the death, so a dying fixture/authority that leaves a
  `pre_admission` marker but no control endpoint cannot race into an
  ambiguous release (D120; delayed pre-admission fixture regression). Pre-admission connection attempts to Wayland/trusted-locker/input
  sockets fail (the sockets do not exist/are not listening); no other
  client-accepting path exists. The gate prevents accidental/racy admission
  and is not a same-uid security sandbox (the runtime/gate dirs are owned by
  the same user). A malformed/unreadable/missing gate marker fails closed: the
  authority exits without binding client listeners and the supervisor records
  admission as ambiguous. **Standalone/direct compatibility:** launching
  `pikes session` without `PIKES_ADMISSION_GATE_DIR` is immediately admitted
  (`admission=admitted`) and uses the identical listener/worker/ready order as
  before, so all existing courts/tools and guest/DRM launches keep working;
  production supervisor launches always supply the gate. The admission state
  machine is pure/deterministic in `core::session_supervisor`
  (`Unknown`/`PreAdmission`/`Releasing`/`Admitted`/`Ambiguous`/`SpawnFailed`):
  `session_begun` now latches at deterministic admission release/admission
  evidence, never from a status poll.
- **Removed/consolidated complexity (D60/D74/D75):** the previous failure
  ring/window, `UNLOCKED_FRESHNESS_MS` cached-unlocked eligibility,
  confirmed-unlocked restarts, 3-failure threshold, locked/engaging/lost/
  unknown status gates, authority roles, rollback command/attempts and
  `--rollback*` flags are gone. Lock state is diagnostic only; no restart/
  fallback decision uses cached lock state or observation freshness. The two
  supervisor files dropped from 2,225 to 1,752 lines in D60; D64/D65/D70 added
  admission, retirement and environment policy, and D74/D75 add the unique
  per-launch namespace and `SpawnFailed` while consolidating shared helpers
  and removing duplicate tests/branches (current raw/SLOC above; production
  SLOC grew +28 total over D73 while adding both required behaviors).
- **CLI and bounded configuration:** required `--runtime-root DIR` (absolute,
  Pikes-owned base; supervisor creates a unique atomically created 0700
  per-launch directory `l-<12hex>` under it holding logs, pid files, receipt,
  errors, gate and per-generation runtime subdirs; repeated/concurrent
  launches and stale entries never collide; active/unproven/sibling/unrelated
  dirs are never reused or deleted and bounded retention (below) prunes only
  directories with a proven-retirement marker),
  optional `--receipt PATH` (explicit path is caller-owned; default
  `<launch-dir>/supervisor-receipt.txt`), explicit
  `--freshly-authenticated-startup` trusted-context assertion flag (never read
  from environment; production login/session manager must authenticate the
  session — argv alone is not authentication), `--authority PATH` + bounded
  `--authority-arg ARG` (`MAX_CMD_ARGS = 16`, each ≤512 bytes,
  `{runtime-dir}`/`{home-dir}` placeholders, absolute executables only, no
  shell evaluation), optional `--fallback PATH` + `--fallback-arg`,
  `--fallback-ready-file NAME` (simple relative filename), explicit
  `--isolated-test-env` (lab fixture mode only; cleared environment/private
  home/runtime under the per-launch directory), and bounded range-checked
  overrides `--probe-interval-ms`, `--probe-timeout-ms`,
  `--fallback-start-timeout-ms`, `--authorized-terminate-unresponsive-ms`.
  Defaults: authority start timeout 10 s, probe interval 200 ms, probe timeout
  1 s, fallback start timeout 10 s, fallback health grace 500 ms, retirement
  proof timeout 500 ms. The default authority is the current binary's
  `session` mode with a fresh private runtime directory.
- **Health state semantics (pure deterministic state):** states `Starting`,
  `Healthy`, `TemporarilyUnresponsive` (missed/error probe), `Degraded`
  (≥ `DEGRADED_AFTER_MISSES = 3` consecutive misses), `ConfirmedTerminated`
  (process exit/wait status proven) and `PendingRetirement`. A missed/error
  probe or readiness timeout NEVER kills, signals, restarts or launches a
  fallback; it only records/updates health and keeps the existing session
  alive. A valid status observation resets health to `Healthy` (transition
  `health_recovered`). Missing/unknown `lock_phase` or malformed status is
  treated as a probe error (session preserved), not an immediate kill. There
  is no automatic kill on timeout. A genuinely unrecoverable hang has a
  separately authorized, fail-closed termination path: only when launched with
  `--authorized-terminate-unresponsive-ms N` may the supervisor terminate the
  authority process group after N ms continuously unresponsive, then report
  `auth_required` / `authorized_termination` (exit 3). Without that explicit
  flag the session is preserved indefinitely and only reported.
- **Session-start latch, reauthentication and lock regression:** the
  deterministic admission boundary, not a status poll, latches
  `session_begun=1`: release to the authority (`admission=releasing`) and
  confirmed admission (`admission=admitted`) set the latch, single authority
  attempt, no restarts. Status observations update health/readiness and
  diagnostic lock state only. A clean exit after a confirmed admitted session
  completes with `outcome=authority_exited_clean` (exit 0). Any other authority
  termination after admission is `ConfirmedTerminated` → trusted
  reauthentication required: `outcome=auth_required`,
  `auth_reason=reauthentication_required`, `reauthentication_required=1`,
  exit 3, no restart and no fallback. This holds even if the last observed
  state was `unlocked`, if no status poll ever occurred (client connection or
  trusted-locker acquisition after admission then death before any status
  poll), if the supervisor holds the freshly-authenticated startup flag, or if
  lock acquisition occurred between supervisor polls; cached unlocked state is
  never proof of an unlocked session. Death after release but before the
  `admitted` acknowledgement, or with unknown/malformed/contradictory
  admission evidence, is ambiguous and fails closed to
  `auth_required`/`auth_reason=admission_ambiguous` with no fallback.
- **Startup fallback taxonomy (D75; explicit `SpawnFailed` vs `Unknown`):**
  a single fallback attempt is allowed ONLY with the explicit
  `--freshly-authenticated-startup` trusted-context assertion (env spoofing
  ignored), a configured fallback, attempts remaining, and one of exactly two
  pre-session outcomes: **(a) `SpawnFailed`** — the authority executable could
  not be spawned (no process created; distinct from `Unknown`; retirement is
  trivially proven because no child exists), or **(b) confirmed pre-admission
  death** — `admission=pre_admission`, `session_begun=0`, no release ever sent,
  explicit gate/status confirmation without contradiction, and previous
  process-group retirement proven. `Unknown` is **not** broadened. The complete
  case matrix:

  | Outcome | Fallback | Result / reason |
  |---|---|---|
  | `SpawnFailed` (no process started) | permitted | fresh-auth + configured + attempts remain + trivial retirement proof (no child exists) → fallback; missing proof → `startup_unproven`; not configured → `fallback_not_configured`; pre-existing admission evidence → `auth_required`/`admission_ambiguous` |
  | Confirmed pre-admission unreleased exit | permitted | **positive proof required** (D79): exact gate `pre_admission` marker present, no `admit`/`admitted` marker, no release token ever sent (`gate_admit_sent=0`, `session_begun=0`), and no client-facing listener artifact (`wayland-0`, `wayland-0-lock`, `input.sock`) in the authority runtime dir; plus proven process-group retirement; missing/contradictory/unreadable proof → `auth_required`/`admission_ambiguous`; missing fresh proof/fallback as above |
  | Admission released (`Releasing`) or `Admitted` (incl. death before any status poll) | never | `auth_required` (`admission_ambiguous` while releasing, `reauthentication_required` once admitted), exit 3 |
  | `Unknown`/uncertain/malformed/unreadable/contradictory admission evidence | never | `auth_required`/`admission_ambiguous`, exit 3; ambiguity is sticky |
  | Running authority crash after session begun | never | `auth_required`/`reauthentication_required`, exit 3 |
  | Renderer/worker crash | n/a | recovered inside the existing authority session by worker-epoch recovery; not a supervisor fallback |

  The pure policy records the positive basis (`startup_fallback_proof` =
  `none|spawn_failed|pre_admission_unreleased`) and refuses `on_retirement_proven`
  unless the proof matches the current admission state with `session_begun=0`.
  An authority that exits after the supervisor already observed `pre_admission`
  and released the gate (or with contradiction/unreadable evidence) is
  ambiguous and never falls back: the supervisor reaps/re-checks the child
  immediately before writing the `admit` token and requires the authority's
  live private `ctl.sock` socket, so a dying authority/fixture without a control
  endpoint is never released post hoc (D120; delayed pre-admission exit
  regression `delayed_pre_admission_exit_without_control_endpoint_never_
  releases_gate`, bounded timeout remains fail-closed).

  One fallback attempt only (`FALLBACK_MAX_ATTEMPTS = 1`); fallback failure,
  early exit or health timeout fails closed with
  `auth_required`/`fallback_failed`, exit 3, no rollback and no loop. The
  trusted launcher must still establish fresh authentication: a
  caller-provided `--freshly-authenticated-startup` flag alone is not a
  production authentication mechanism; production login/session managers own
  authentication and only assert this verified context.
- **Safe retirement before replacement (fail-closed `/proc`, D65):** every
  authority and fallback child is spawned in its own process group
  (`process_group(0)`); authority worker children inherit it. The direct child
  is reaped with `try_wait` (`waitpid`). Before any replacement/fallback launch
  the supervisor runs a bounded (500 ms) retirement proof using `/proc/<pid>/stat`
  process-group inspection excluding zombies: it requires the direct child
  reaped AND zero live processes in that process group (children/grandchildren
  included). The scan is fail-closed: an unreadable/missing proc root
  (`read_dir` failure), a directory-entry read error, or any unreadable or
  unparseable member `stat` (including permission/I/O errors) yields
  `Unknown`/unproven rather than zero; only definitively vanished entries
  (`NotFound` on the stat read) are tolerated, and a reaping error fails closed.
  The proc root is injectable for unit tests (production `/proc`); fake-root
  unit tests cover nonexistent/unreadable roots, unreadable/unparseable stat,
  unrelated-PGID/zombie exclusion, vanished entries, live members blocking
  proof, and zero-live-members + reaped proving. If survivors remain or `/proc`
  is uncertain, retirement is unproven:
  `health=pending_retirement`, `retirement_check=unproven`,
  `retirement_proc_unknown=1` for an uncertain scan,
  `auth_reason=retirement_unproven`, exit 3, and no replacement/fallback is
  launched (never competing for seat/DRM). Process-group termination happens
  only through explicitly authorized paths: terminal supervisor teardown
  (bounded SIGTERM then SIGKILL of the dedicated group, then bounded retirement
  proof; recorded in `cleanup_retirement`) and the optional
  `--authorized-terminate-unresponsive-ms` path. No new resource manager is
  implemented.
- **Runtime ownership and environment policy (production default, D70/D74):**

  | Resource | Owner / contract |
  |---|---|
  | `XDG_RUNTIME_DIR` | existing authenticated Linux user session; preserved unchanged in the inherited environment for applications, D-Bus and PipeWire |
  | Pikes sockets/state | unique, atomically created 0700 per-launch directory `l-<12hex>` under the Pikes-owned `--runtime-root` (bounded `/dev/urandom` nonce + atomic create retry; time/pid/counter fallback); per-generation subdirs `<launch>/authority-1`, `<launch>/fallback-1`; passed explicitly via `{runtime-dir}` |
  | Logs, pid files, gate, receipt, errors | inside the same unique per-launch namespace (unique on repeated/concurrent launches; stale entries are inert and never reused) |
  | PipeWire/D-Bus | existing user services (`DBUS_SESSION_BUS_ADDRESS`, `PIPEWIRE_*`, user `XDG_RUNTIME_DIR` preserved) |
  | Wayland socket | **role-specific**: Pikes authority/session-children get the generation's private `<runtime-dir>/wayland-0` as an **absolute** `WAYLAND_DISPLAY`; the fallback compositor role is a native session and receives **no** `WAYLAND_DISPLAY`, `WAYLAND_SOCKET` or `HYPRLAND_*` (no nonexistent parent compositor) while `XDG_RUNTIME_DIR` remains the user's and `{runtime-dir}` is its own fresh private dir |
  | Recovery journal/logs | bounded Pikes-owned storage in the per-launch directory; launch directories get bounded retention: keep at most the 8 newest proven-retired `l-<12hex>` dirs (exact `supervisor-retired.txt` marker `retirement=proven`, owned by current euid, mode 0700, regular non-symlink); never prune the current launch, active/unproven/pending-retirement dirs, wrong-owner/mode dirs, symlinks, non-`l-<12hex>` or unrelated entries; bounded scan (512)/deletion (32/run, 2,048 entries)/depth, symlink-safe (never follows symlinks), fail-closed on any read/stat/remove error, tolerant of vanished raced candidates and concurrent/repeated launches |

  Both the managed authority and the production fallback inherit the real
  desktop session environment: `HOME`, `XDG_CONFIG_HOME`/`XDG_DATA_HOME`/
  `XDG_CACHE_HOME`/`XDG_STATE_HOME`, `DBUS_SESSION_BUS_ADDRESS`,
  `PIPEWIRE_REMOTE`/related user PipeWire vars, locale (`LANG`/`LC_*`), `PATH`,
  the user's real `XDG_RUNTIME_DIR` and other user variables. The supervisor
  validates that `XDG_RUNTIME_DIR` and `HOME` exist as absolute directories,
  creates one unique private 0700 per-launch directory per invocation, and
  gives each generation a distinct 0700 runtime subdir passed via
  `{runtime-dir}` (never as `XDG_RUNTIME_DIR`); logs, pid files, gate, receipt,
  errors and child runtime subdirs all live inside that per-launch namespace.
  Stale compositor/session variables are stripped for both: `WAYLAND_DISPLAY`,
  `WAYLAND_SOCKET`, `WAYLAND_*`, `HYPRLAND_*`, `PIKES_*`, `DISPLAY`,
  `XAUTHORITY`, `XDG_CURRENT_DESKTOP`, `XDG_SESSION_DESKTOP`, `SWAYSOCK`,
  `I3SOCK`, `DESKTOP_STARTUP_ID`, `XDG_ACTIVATION_TOKEN` (`XDG_RUNTIME_DIR` is
  NOT stripped). **Role-specific `WAYLAND_DISPLAY` (D79):** only the authority /
  session-children role receives an absolute
  `WAYLAND_DISPLAY=<authority runtime dir>/wayland-0`; the fallback compositor
  role receives no `WAYLAND_DISPLAY`/`WAYLAND_SOCKET`/`HYPRLAND_*` and starts
  as a native session with the user's `XDG_RUNTIME_DIR` preserved and its own
  fresh private `{runtime-dir}`. Stale sockets from the old runtime dir are
  absent, there is no deterministic
  `$XDG_RUNTIME_DIR/pikes/<authority-1|fallback-1>` subdir, and the admission
  gate lives at `<launch>/authority-1/gate`. No authority runtime/socket/fd/
  state is passed to the fallback. The receipt records
  `env_policy=production|isolated_test_fixture`, `launch_dir`,
  `last_authority_runtime_dir` and `fallback_runtime_dir`.
- **Isolated test-fixture environment:** `--isolated-test-env` is an explicit
  non-default lab mode used by Docker courts/tests: the supervisor passes
  `env_clear()` plus private paths under the unique per-launch directory
  (`<launch>/<label>`, `<launch>/home-<label>` with `config`/`cache`/`data`/
  `tmp`, mode 0700), `XDG_RUNTIME_DIR=<launch>/<label>`,
  `PATH=/usr/bin:/bin`, `LANG`/`LC_ALL=C`, private cwd and log. Default
  production policy does not require this flag and is tested separately.
- **Bounded structured receipt/journal:** every transition/decision is kept in
  a fixed-capacity ring (`RECEIPT_CAPACITY = 64`, oldest overwritten) in pure
  policy and written atomically (mode 0600) on transitions/exit. Fields:
  `receipt_version=1`, `outcome` (`running|auth_required|authority_exited_clean|
  fallback_exited_clean`), `exit_code` (`pending|0|3`), `phase`,
  `admission` (`unknown|pre_admission|releasing|admitted|ambiguous|spawn_failed`),
  `health`,
  `session_begun`, `freshly_authenticated_startup`, `fallback_configured`,
  `fallback_attempts`, `fallback_used`, `fallback_healthy`,
  `startup_fallback_proof` (`none|spawn_failed|pre_admission_unreleased`),
  `last_lock_state`,
  `last_auth_reason`, `reauthentication_required`, `probe_interval_ms`,
  `retirement_check`, `retirement_survivors`, `retirement_proc_unknown`,
  `cleanup_retirement`, `cleanup_survivors`, `cleanup_proc_unknown`,
  `env_policy` (`production|isolated_test_fixture`), `launch_dir`,
  `last_authority_runtime_dir`, `fallback_runtime_dir`, `transitions`,
  `receipt_entries`, `now_ms` and `transition_<i>=kind=... attempt=...
  health=... lock_state=... auth_reason=... completion=... now_ms=...`. Child
  PID files, logs and spawn-error log stay inside the unique per-launch
  namespace. The receipt is outside the authority hot path.
- **Executable contract court (`./lab/run session-fallback-court`, artifacts
  `lab/artifacts/session-fallback-court-*`):** `tests/session_fallback_court.rs`
  (features `lock-fixture,lab-hooks`, `#[ignore]` default) runs 13 deterministic
  labeled contract scenarios with a POSIX sh fixture:
  1. healthy authority → gate pre-admission/release/admitted evidence,
     monitor, healthy/unlocked status, no fallback, clean `ctl quit` shutdown
     (`authority_exited_clean`);
  2. freshly-authenticated pre-admission death fallback with production env
     preservation/cleanup proof (HOME/config/theme retained; user
     `XDG_RUNTIME_DIR` preserved unchanged; private 0700 per-launch dir under
     `--runtime-root` with 0700 `authority-1`/`fallback-1` subdirs and unique
     logs; **role-specific env:** authority role has absolute
     `WAYLAND_DISPLAY=<authority-dir>/wayland-0`, fallback role has NO
     `WAYLAND_DISPLAY`/`WAYLAND_SOCKET`/`HYPRLAND_*`/`PIKES_*`/`DISPLAY`/
     `XAUTHORITY` and no fallback `wayland-0`; user `XDG_RUNTIME_DIR` preserved;
     no stale socket; no `$XDG_RUNTIME_DIR/pikes`), refusal without the explicit
     startup proof (env spoof ignored), and refusal of an
     unconfirmed/ambiguous death (`admission_ambiguous`, no fallback);
  3. authority locks and dies between supervisor polls (5 s probe interval) →
     `auth_required`/`reauthentication_required`, no restart, no fallback;
  4. a real Wayland client connection after admission then authority death
     before any status poll → `auth_required`/`reauthentication_required`,
     `admission=admitted`, `last_lock_state=unknown`, no fallback;
  5. trusted-locker connection/acquisition after admission then authority death
     before any status poll → `auth_required`/`reauthentication_required`, no
     fallback;
  6. missed probes preserve the session (`health_unresponsive` →
     `health_degraded`), authority process alive, clean `ctl quit` still
     completes cleanly; no fallback;
  7. confirmed pre-admission authority exits leaving a stubborn grandchild in
     its process group → retirement unproven blocks fallback
     (`retirement_unproven`, `pending_retirement`, exit 3), authorized terminal
     cleanup bounded-retires the group (`cleanup_retirement=proven`) and no
     survivor remains;
  8. fallback start failure and health timeout fail closed bounded
     (`fallback_failed`, one attempt, no rollback/loop);
  9. explicitly authorized termination of a stalled authority fails closed
     (`authorized_termination`, `confirmed_terminated`, cleanup proven, no
     replacement);
  10. spawn-failed startup taxonomy (`authority` executable missing, no
      process created): configured fallback permitted only with explicit
      fresh-auth proof (trivial retirement proof, `admission=spawn_failed`),
      refused without proof (`startup_unproven`) or fallback
      (`fallback_not_configured`), no rollback;
  11. repeated/concurrent production launches with the same `--runtime-root`
      and user `XDG_RUNTIME_DIR` create distinct private 0700 per-launch
      namespaces/logs/receipts, preserve the user runtime dir and its existing
      services unchanged, and ignore stale sibling entries;
  12. early-exit positive proof matrix: contradictory pre-admission evidence
      (client listener artifact, external `admit` marker, external `admitted`
      marker, malformed/unreadable gate marker) with fresh-auth proof →
      `auth_required`/`admission_ambiguous`, `startup_fallback_proof=none`, no
      fallback; missing pre-admission evidence and spawn-failed cases remain in
      the default/other court scenarios;
  13. bounded retired-launch retention: 12 synthetic old proven-retired dirs +
      active (no marker), unproven (wrong marker), wrong-mode, unrelated and
      symlink candidates plus a real launch → only the 7 newest retired dirs
      remain plus the current retired launch (8 total), active/unproven/wrong-
      mode/unrelated/symlink target preserved and symlink not followed;
      concurrent/repeated launches stay ≤8 retired and preserve unproven/active.
  Lab-only authority hooks `--test-session-exit-after-status` and
  `--test-session-stall-status-after` are non-default `lab-hooks`, compiled
  out of production and verified absent by footprint/boundary checks. The
  pre-admission fixture mode `authority-pre-admission-exit` writes only the
  deterministic gate confirmation and exits; `authority-pre-admission-exit-
  delayed` writes the marker, delays 0.3 s without opening `ctl.sock` or any
  client socket, and exits; neither opens client sockets. Default-suite tests:
  14 pure policy unit tests (incl. the positive-basis
  proof test and five-case startup taxonomy: spawn-failed permitted, confirmed
  pre-admission permitted after retirement proof, releasing/admitted fail
  closed, unknown/ambiguous fail closed, running crash requires reauth) + 6
  fail-closed `/proc` unit tests (fake proc roots) + 16
  `tests/session_supervisor.rs` process regressions (unconfirmed death
  ambiguous, spawn-failed fallback/refusal, confirmed pre-admission no-proof
  refusal, fresh-auth pre-admission fallback + role-specific env preservation,
  production env preservation/stripping + unique per-launch namespace,
  repeated/concurrent production launch uniqueness, isolated-test-env fixture
  mode, production authority absolute `WAYLAND_DISPLAY` resolution with
  preserved user `XDG_RUNTIME_DIR`, authority death after session start/
  admission needs reauth, client connection after admission before status poll
  needs reauth, surviving child retirement fail-closed + cleanup, fallback
  failure bounded no rollback, argv0 alias, pre-admission authority refuses
  Wayland/trusted-locker/input listeners until admitted, early-exit positive
  proof contradiction matrix, delayed pre-admission exit without control
  endpoint never releases the gate, and bounded retired-launch retention with
  active/unproven/unrelated preservation) plus one static boundary guard.
- **Exact definition: contract test vs real Hyprland:** the default court is a
  **labeled contract test** using `lab/session-supervisor-fixture.sh` (POSIX sh,
  no Python, sockets, devices or host effect). It proves supervisor policy,
  role-specific production fallback environment preservation/cleanup,
  non-destructive health, reauthentication-required, positive early-exit
  proof, bounded retention and retirement-proof semantics only. It does
  **not** execute a real desktop session, DRM/KMS/seatd/logind/VT,
  PAM/login authentication, a Hyprland IPC compatibility layer, or any host
  login change. **Real Hyprland fallback-role verification (guest only, D79):**
  the primary unprivileged container still lacks `hyprland` and devices; the
  separate pinned compat layer only exists in the bounded QEMU TCG guest
  (§35). `run_guest` now builds/stages the current Pikes binary, the POSIX sh
  `authority-pre-admission-exit` fixture and a guest fallback-role wrapper,
  invokes the **real** `pikes session-supervisor --freshly-authenticated-startup`
  inside the guest with stale parent-compositor variables set
  (`WAYLAND_DISPLAY=wayland-nonexistent-parent`, `WAYLAND_SOCKET`, `DISPLAY`,
  `XAUTHORITY`, `HYPRLAND_INSTANCE_SIGNATURE`, `PIKES_STALE_TOKEN`), and lets
  the real fallback path launch **real pinned Hyprland 0.57.2** via that
  wrapper. The wrapper captures the inherited fallback env, asserts no
  `WAYLAND_`/`HYPRLAND_`/`PIKES_`/`DISPLAY`/`XAUTHORITY` var, then adds only
  guest-determinism `HYPRLAND_NO_*` vars plus the guest synthetic DRM/Mesa
  entries before launching Hyprland. Observed fresh:
  `fallback_supervisor_exit=0`, `outcome=fallback_exited_clean`,
  `admission=pre_admission`, `session_begun=0`, `fallback_used=1`,
  `startup_fallback_proof=pre_admission_unreleased`, `env_policy=production`,
  `retirement_check=proven`, `cleanup_retirement=proven`; fallback env
  `WAYLAND_DISPLAY/WAYLAND_SOCKET/HYPRLAND_*/PIKES_*/DISPLAY/XAUTHORITY` count
  `0`, `XDG_RUNTIME_DIR=/tmp/run`, `HOME=/tmp/home`; Hyprland ready,
  Wayland socket `wayland-1`, `hyprctl` ok, real `foot` mapped, `grim` PNG
  320×240 captured. This is synthetic guest DRM (`virtio-gpu`/VKMS) +
  `llvmpipe`, QEMU TCG, not physical GPU/scanout, a real login session,
  PAM/seatd/logind/VT or host desktop; the wrapper is a guest harness and not
  part of production code. No supervisor/Hyprland execution occurred on the
  host or in the unprivileged primary container.
- **Reverse if:** real login/PAM/session-manager integration is introduced
  (must preserve the reauthentication latch and document the trusted startup
  proof boundary); real Hyprland fallback execution is claimed outside the
  labeled synthetic QEMU TCG guest wrapper result (never inferred from the
  fixture court); the supervisor gains state carryover or authority IPC (must
  re-prove fresh-session isolation and that recovery stays outside the frame/
  input path); the admission gate markers/order or fallback eligibility/
  ambiguity rules change (must keep pre-admission client listeners absent and
  re-run default tests plus all 13 court scenarios); `/proc` retirement scan
  semantics change (must keep unknown/unreadable fail-closed with fake-root
  unit coverage); the per-launch runtime namespace, preserved user
  `XDG_RUNTIME_DIR`, role-specific `WAYLAND_DISPLAY` or bound-retention policy
  changes; or health/retirement thresholds change.

## 31. Integrated 100,000-recovery extended suite contract (`--suite integrated`, D57)

- **Purpose and boundary:** `./lab/run faults-extended --suite integrated`
  exercises the new-path authorities introduced after the earlier headless/WM
  100,000 campaigns: fail-closed locking and takeover, presenter fallback policy
  and real bounded accelerated-`llvmpipe` supervision, layer-shell panel/zone/
  stacking/reuse-damage, trusted input-source replacement/handshake/isolation,
  the native Omarchy adapter, and seeded mixed adversarial WM/lock/layer/input/
  saturation/output-fault/recovery combinations. It is a separate suite (not
  part of `--suite all`) and preserves the legacy `headless` default, `wm` and
  `all` behavior. The target is `tests/faults_extended.rs` `extended_court_shards`
  (`#[ignore]`). The `integrated` suite compiles the non-default
  `lab-hooks,accelerated-gl` features so bounded real accelerated-to-software
  supervision scenarios run alongside pure policy and software supervision; no
  production hooks are enabled in default builds.
- **Deterministic courts (100,000 total, release default):**
  1. `integrated_lock_cycles` (15,000): lock engage -> lock-surface configure/
     ack/commit -> secure blank/locked output -> worker kill (seeded idle and
     active/recovering with `restore_pause`) -> fail-closed restore of exact lock
     content -> trusted unlock -> exact ordinary scene restore; asserts no
     unlocked/forbidden frame leak (exact pixel monitor at lock, paused, restored
     and unlocked boundaries), locked input isolation, stale/duplicate
     completion injection rejected/ignored, connection identity and accepted
     connection counts preserved, no extra connections.
  2. `integrated_lock_loss_takeover` (10,000): trusted lock-client loss ->
     permanent lost/secure state; untrusted/unauthenticated/second-lock requests
     rejected; authenticated trusted-locker takeover with fresh lock surface and
     `locked` event succeeds; worker kills during Lost and takeover boundaries;
     no unlock without auth; exact ordinary restore after authorized unlock;
     bounded request/surface/connection accounting.
  3. `integrated_fallback_policy` (15,000): pure deterministic presenter policy
     cases (failure-rate 5/60 s window, 3 consecutive, startup-immediate, slow
     separated failures, no-flap) plus real authority supervision recoveries
     (software worker kill/restore preserving connections, scene and lock
     state); with `accelerated-gl`, bounded real accelerated (`llvmpipe`)
     startup/consecutive/locked/failure-rate scenarios assert transition count,
     fallback reason, one-way software no-flap, preserved connections/scene/lock
     and exact output. Hit counters distinguish pure policy, authority
     supervision and real accelerated scenarios.
  4. `integrated_layer_panel` (15,000): layer-shell panel and overlay fixtures
     with exclusive-zone retiling, deterministic Omarchy theme colors,
     stacking oracle checks, hidden-workspace updates, workspace switch-back,
     overlay unmap/remap with fresh configure/ack, worker kill in each mode,
     and an extra bounded saturation/unmap/remap session; asserts exact layered
     scene, panel retained across recovery/switches, legal callbacks/releases,
     no forbidden mixed frame, and unchanged connection identities.
  5. `integrated_input_source` (15,000): trusted input-source fixture broker
     attach/replace/detach/held-key release/malformed/stalled-pending attempts,
     handshake-before-replace invariants, worker kills while unlocked and
     locked, held-key release consistency, ordinary/lock input isolation, broker
     identity changes and bounded pending slots; asserts authority status
     accepted/rejected/disconnect/event counters equal test expectations each
     iteration and connection/scene isolation.
  6. `integrated_omarchy_adapter` (10,000): native Omarchy adapter state and
     commands (`--once`, workspace/focus commands) across worker kills, lock
     states (commands rejected while locked), workspace/focus/theme/window
     updates; asserts adapter state matches authority layout/focus/theme/lock/
     window invariants, no reconnect/ownership errors, exact output per update.
  7. `integrated_mixed_adversarial` (20,000): seeded combinations of workspace
     switches, focus/swap, hidden updates, configure/ack invalid and valid cases,
     lock/unlock cycles (including input isolation and hidden commits), layer/
     panel transitions, client destroy/disconnect/remap, saturation deferral/
     coalescing, worker kills at idle/restore boundaries, output faults and
     input-source events; asserts intended == presented == input routing, no
     mixed-workspace/unlocked frame (strict `(epoch, seq)` per-frame oracle),
     no stale/duplicate acceptance, legal callbacks/releases, and bounded
     resources/queues/epoch metadata.
- **Assertions and evidence:** every recovery asserts exact scene pixels (or
  exact allowed lock/secure-blank frames with zero forbidden-frame counter),
  connection identity/counts, callback/release once validity, stale/duplicate
  rejection, layout/focus/configure/ack or adapter/lock/input-source invariants
  as applicable; zero forbidden-frame counters are checked across all courts.
  Each court records new-path hit counters (`integrated` object) in the receipt
  and validates status deltas against hit counters at session finish. Receipts
  include per-court `expected/completed/remaining/status/sessions/wall_ms`,
  commits/callbacks/releases/overwrites, observed status deltas, latency
  percentiles, FD/RSS trends and per-court hit counters.
- **Flag and sharding contract:**
  `./lab/run faults-extended --suite integrated [--shard S] [--shards N]
  [--max-seconds SEC] [--timeout SEC] [--debug]`; deterministic contiguous
  global-index ranges as in §11 (courts have static totals; shard `S` of `N`
  owns `[total*S/N, total*(S+1)/N)` per court using the same `SplitMix64`
  seeding scheme); fresh receipt path
  `PIKES_ARTIFACT_DIR/faults-extended-integrated-shard-<S>-of-<N>.json`.
  `--max-seconds` yields an honest `INCOMPLETE` receipt with remaining counts
  and non-zero exit; release is the default profile. Legacy headless/wm/all
  flags, receipt names and defaults are unchanged.
- **Verified execution (fresh bounded lab, current tree on `bbe39d2` + working
  tree changes, D57):** shards 0–3 of 4 `--suite integrated --shards 4
  --timeout 3600` (release) each PASS 25,000/25,000 (total 100,000/100,000,
  0 failed, 0 remaining, 0 forbidden frames, 52 long-lived sessions; test wall
  389,579 ms / 6m29.6 s; container wall 104/99/97/97 s; artifacts
  `faults-extended-1798293764`, `-1798293873`, `-1798293972`, `-1798294069`).
  Bounded integrated smoke `--shard 0 --shards 100 --debug --max-seconds 180`
  PASS 1000/1000 (`faults-extended-1798294390`). Gate results on the same tree:
  `test` 236 passed + 19 ignored (`test-1798294314`), `faults` 101/101 copy +
  101/101 arena (`faults-1798294355`), app/wm/layer courts 2/2 each, lock 4/4,
  fallback 7/7, omarchy 1/1, session-fallback 7/7. No production authority/
  worker code changed for this campaign; test-only fixture pacing/oracle fixes
  are recorded in D57 and `docs/evidence.md`.
- **Honest non-claims:** the 100,000 recoveries use deterministic software
  headless SHM fixture clients and synthetic input-source brokers, not real
  `foot`/`waybar`/`Quickshell` at 100k scale; those real applications are
  covered separately by app/layer/lock/fallback/omarchy courts. Accelerated
  fallback scenarios use the pinned software-GL (`llvmpipe`) feature path only,
  not hardware GPU/DRM/KMS/scanout; no physical seat/input/logind/VT/PAM,
  no real Hyprland execution, and no model/LLM integration. Guest DRM/seat
  courts and the previous headless/WM 100k reruns were NOT RUN on this tree
  because production authority/worker code is unchanged (stated reasons in
  `docs/evidence.md`).
- **Reverse if:** production lock/fallback/layer/input-source/Omarchy authority
  code changes after this record (re-run the integrated campaign on the new
  tree and refresh court counts/evidence); fixture-only code changes invalidate
  the receipt or court coverage; sharding/seed/total math changes (re-run
  deterministic shard union proof and update §31/§11); or accelerated `llvmpipe`
  scenarios are replaced by hardware presentation (label separately and keep
  software path evidence distinct).

## 32. Read-only structured diagnostic control plane (`diagnose`) and external journal export adapter (D59)

- **Scope and non-claims:** adds only a production read-only structured
  diagnostic record and an external POSIX sh+awk export helper. There is no
  diagnostic/model process, no LLM/inference, no Propose/Validate/Apply
  transaction, no daemon and no systemd dependency in the authority/core/lab.
  The record is observational metadata only; it is not a security boundary,
  not a production journal pipeline and not a compatibility/Hyprland
  surface. Production/default builds include `diagnose`; `lab-hooks` remains
  non-default and absent from production.
- **Authority command (`ctl.sock` and CLI):** production control commands
  include `diagnose` (extra arguments return `err usage: diagnose`);
  `pikes diagnose --runtime-dir DIR` is a read-only bounded client wrapper
  using `ctl::diagnose` (client hard cap 8 KiB; unknown CLI arguments fail).
  It is not required for desktop operation and uses the existing nonblocking,
  budgeted control path (8 pending connections, 4 accepts/service per
  iteration, 4 reads/connection, 16 KiB/iteration write budget, idle 1 s /
  lifetime 5 s deadlines, 32 KiB response cap, 512-byte command line); no
  waits, sleeps or blocking IO are added to the authority.
- **Closed schema (version 1, `diagnose_version=1`), all `key=value` ASCII
  lines bounded by `MAX_DIAGNOSE_BYTES = 4096` including framing; fixed 76
  fields from the single canonical typed table in `src/core/diagnose.rs`
  (rendered through a validating builder; emitted machine-readably by
  `pikes diagnose --schema`, D62):** identity/redaction (`diagnose_version`,
  `scope=session-authority`, `redaction=closed-numeric-labels`,
  `component_authority=pikes-session`, opaque per-session
  `authority_session_id`, monotonic `authority_state_generation`);
  worker/presenter (`presentation_mode`, `worker_presenter`, `worker_phase`,
  `worker_epoch`, `worker_output_epoch`, `worker_retired`, `worker_retired_cap`,
  `worker_restarts`, `worker_consecutive_failures`, `worker_spawns`,
  `worker_spawn_refusals`); fault/recovery (`fault_last_class` closed
  `none|exit|stall|protocol|spawn_failed|worker_error`, `recovery_in_progress`,
  `recovery_last_event` closed journal recovery-kind label or `none`,
  `recovery_last_event_seq/gen/epoch`, `recovery_last_detect_us`,
  `recovery_last_recover_us`, `recovery_restore_watermark`,
  `recovery_presenter_transitions/failures`, `recovery_fallback_used/reason/epoch`);
  presentation/scene (`presented_seq`, `scene_generation`,
  `scene_acked_generation`, `scene_pending`, `restoring`); outstanding
  resources (`outstanding_in_flight/pending_callbacks/pending_removes/pending_scene_callbacks`,
  `outstanding_snapshots`, `live_snapshot_bytes`, `retiring_arena_slots`,
  `arena_bytes/free_bytes/allocations/reuses`, `reader_epoch_entries`);
  connections/scene counters (`accepted_connections`, `active_connections`,
  `commits`, `rejected_commits`, `stale_rejected`, `duplicates_ignored`); lock
  (`lock_phase`, `locked`, `lock_owner_present`, `lock_surfaces`, `lock_outputs`,
  `lock_outputs_committed`, `lock_outputs_secure_verified`,
  `lock_rejected_requests`); configured identifiers
  (`config_wm`, `config_snapshot_transport`, `config_snapshot_budget_bytes`,
  `config_input_source_enabled/policy/trusted_sources`,
  `config_trusted_locker_policy/lockers`, `config_theme_source`); bounded
  journal summary (`journal_capacity/total/stored/dropped/last_seq`). All
  values are numeric or closed static labels; there are no free-form strings.
- **Redaction contract:** the record is deterministic for a quiet authority
  state and contains **no** client titles/app_id/content/focus labels, no
  input keycodes/command patterns/clipboard, no pixels/screenshots, no
  credentials, no environment, no runtime/output/file paths, no raw PIDs and
  no `last_worker_error` text. Worker identity is reported as a stable opaque
  epoch/component/presenter label plus bounded numeric counters, not a PID.
  `authority_session_id` is a 16-hex FNV-1a digest of private runtime path,
  authority PID and start time (stable per session, diagnostic correlation
  only, never an authentication token/credential). Locked sessions report
  `lock_phase`/`locked` and separate committed vs verified-secure lock
  evidence truthfully without lock-surface or ordinary client content. Client
  metadata is treated as untrusted; it is omitted entirely rather than
  conditionally logged.
- **External journal export fixture (`lab/journal_export.sh`, POSIX sh +
  awk; lab fixture, not a production protocol, D62):** reads bounded
  `diagnose` output from stdin or `--input PATH` and writes one compact JSON
  line (`{"type":"pikes.diagnose",...}`; fixed allowlisted subset derived
  from the canonical schema, numeric fields unquoted, string labels quoted) to
  stdout or atomically via a temporary file to `--output PATH`. It requires
  `--schema PATH` (the output of `pikes diagnose --schema`); its allowlist,
  numeric set, required set, version check and JSON projection all derive
  from that schema — there is no independent hardcoded field list. Options
  `--max-input-bytes` (default 8192) and `--max-output-bytes` (default 4096)
  bound input/output. Every input line must be `ok`, `end`, or an allowlisted
  schema field with `[A-Za-z0-9_.-]+` value; numeric fields must be unsigned
  decimals; malformed/oversized schema, missing `ok`/`end` framing or required
  fields, unknown/duplicate/malformed fields, invalid characters, unsupported
  version or oversize input/output fail with nonzero exit and no record.
  Values are data only (never evaluated by the shell); hostile values/unknown
  fields cannot create files or inject shell commands. The adapter runs
  entirely outside the authority/presentation path, is not a daemon, needs no
  systemd, and is offline-tested only (a production Omarchy/system-journal
  integration could pipe its stdout to a log shipper/`systemd-cat` wrapper; not
  implemented).
- **Tests (default suite, `tests/diagnose.rs`):** canonical machine-readable
  schema/bounds/version/standalone `--schema` rejection; runtime field
  names/order/kinds exact alignment with the canonical schema; determinism;
  redaction with hostile client title/app_id and synthetic input; session
  identity and authority state-generation agreement/progression; CLI `pikes
  diagnose` read-only behavior and unknown-arg rejection; locked session truth
  without content; distinct committed-vs-verified-secure lock evidence in
  engaging/locked/recovery/lost states and the `locked` event gate;
  recovery/epoch/generation/counter agreement with `status`; serving and
  client presentation progress under six stalled partial-line control readers
  (near the 8-connection bound); export fixture schema-required,
  stdin/file modes, output bound, input bound, schema-derived missing/
  non-numeric/malformed-schema rejection, hostile-value and unknown-field
  rejection without shell execution. `tests/authority_boundary.rs`
  additionally asserts unconditional production dispatch for `diagnose` and
  absence of lab hook literals; `./lab/run footprint` checks the production
  default release binary serves `diagnose`, emits `--schema`, exports it
  through the fixture, and still contains no hook strings.
- **Honest non-claims:** no model/LLM or inference; no Propose/Validate/Apply
  transaction; no real system journal integration; no actual Omarchy shell,
  Xwayland, real Hyprland execution, production PAM/seat/logind, GPU/physical
  presentation; read-only diagnose/export does not change recovery state
  machines or steady-state hot-path behavior.
- **Reverse if:** the diagnose schema or bounds change (update §32, D58/D59,
  tests and `docs/evidence.md`); any untrusted/client-derived string or path is
  added (must have explicit redaction tests and profile/decision review); the
  adapter gains a persistent/daemon mode or writes outside explicit bounded
  output (must move outside authority/core and re-prove nonblocking/redaction);
  or Propose/Validate/Apply transactions are introduced (must record a new
  decision and focused missing/stalled/malformed-evidence courts).

## 33. Compatibility contracts (laboratory vs target) and diagnose refinements (D61/D62)

- **Two compatibility contracts (D61):** `docs/compatibility-profile.md` now
  separates `pikes-omarchy-lab-profile/1` (Part A: what this checkout actually
  implements/tests/excludes today, retaining the Stage 1 `profile/1` facts and
  evidence mapping) from `pikes-omarchy-target-profile/1` (Part B: release
  requirement for Omarchy Quattro `v4.6.3` commit
  `470ba00c2fc246eaa5903863d9a81c48225687e1`, stock Omarchy acceptance tests,
  supported Hyprland workflows, required window-rule/monitor subset, Hyprland
  IPC/`hyprctl`/event translation only for supported workflows, Quickshell/
  Omarchy shell integration, themes/dotfiles preservation, existing user
  config via validated translation, and visual effects against compatibility+
  performance budgets). The target acceptance matrix is explicitly **OPEN /
  NOT MET**; **drop-in compatibility is a target until achieved** (also
  prominent in README and profile).
- **Architecture ownership boundary (D61):** external compatibility adapter
  (separate process, off hot path) owns Hyprland config translation including
  only the validated Lua subset actually required by the pinned Omarchy
  release (never unrestricted Lua in core), `hyprctl`/IPC/event sockets and
  Quickshell/`omarchy-shell` integration, themes/dotfiles translation and
  explicit bounded errors for unsupported operations, without scene/epoch/
  security ownership. Pikes core/session authority stays Hyprland/QML/Lua-aware-
  free (typed scene state, protocol semantics, security, ownership, recovery).
  Replaceable renderer/presenter owns composition, presentation and essential
  visual effects (animations/rounding/blur evaluated against compatibility and
  performance budgets; not persistent authority state, not blanket-excluded
  from Pikes). **Hyprland C++ plugin ABI remains permanently excluded** from
  both profiles. Excluding a feature from core does not exclude it from Pikes.
- **Canonical diagnose schema (D62):** the single source of truth is
  `src/core/diagnose.rs` (`DIAGNOSE_FIELDS`, version 1, 76 ordered field
  descriptors: name, kind `numeric|label`, `required`, `exported`; bounds
  `MAX_DIAGNOSE_BYTES = 4096` including 8-byte framing). The authority
  formatter renders through `DiagnoseBuilder`, which validates exact field
  order/name/kind/value charset and complete coverage (internal mismatch fails
  closed to a fixed bounded fallback rather than panicking). `pikes diagnose
  --schema` emits the bounded machine-readable schema
  (`ok`/`schema_version`/`diagnose_version`/`max_diagnose_bytes`/
  `version_field`/`field_count`/`field=name:kind:required:exported`/`end`);
  it is standalone and rejects combination with runtime arguments. The lab
  `lab/journal_export.sh` fixture requires `--schema PATH` and derives its
  allowlist/numeric/required/version/JSON projection from it; it has no
  independent field list and is documented as an offline lab fixture, not a
  production protocol. `tests/diagnose.rs` asserts runtime record names/order/
  kinds equal the canonical schema exactly and schema-derived adapter
  behavior.
- **Authority session identity (D62):** `authority_session_id` is a stable
  per-session opaque 16-lowercase-hex digest (FNV-1a over private runtime path,
  authority PID and start time), computed once at authority construction and
  reported identically by `status` and `diagnose`. Raw path/PID/time are never
  emitted; the id is a diagnostic correlation label only and is **not** an
  authentication token, capability or credential.
- **Authority state generation (D62):** `authority_state_generation` is a
  single monotonic saturating counter exposed in `status` and `diagnose`
  (journal `state_generation` uses the same counter). It starts at `0` for the
  initial authority state after startup configuration (including configured
  theme/background) and increments on each accepted authoritative transition
  at the apply points: core reducer events (connections, worker lifecycle/
  presentation acknowledgements, outstanding ownership/retirement), accepted
  WM/layer/scene targets (including WM focus/workspace or layer-metadata-only
  accepted transactions where derived `scene_generation` may not change),
  retained/hidden commits and unmanaged removals, lock protocol/state
  transitions (request/engage, lock surface registration/ack/commit/destroy,
  `locked` confirmation, loss, unlock, takeover/challenge/authorization, lock
  scene generation changes), layer registry insertion/removal and accepted
  state updates, input focus/routing/held key/button/modifier/pointer changes,
  and presenter fallback transitions through the worker-failure event. Client
  side pending protocol staging that has not been applied/committed is not
  separately counted; there is no live theme-mutation API (initial theme is
  part of generation 0). The bump is one O(1) integer increment off the
  frame-rendering path; it is not a performance claim and bench is NOT RUN.
- **Lock evidence split (D62):** `lock_outputs_committed` counts outputs with
  a committed matching lock surface (protocol evidence only).
  `lock_outputs_secure_verified` counts outputs where authoritative evidence
  confirms secure presentation for the current worker epoch: lock phase is
  `Engaging` or `Locked`, worker phase is `Running`, a lock scene at or beyond
  `lock_required_generation` (> 0) has been acknowledged/presented by the
  current epoch (`scene_acked_generation >= lock_required_generation`), and the
  output has a committed lock surface with a live protocol lock-surface
  record. The same per-output predicate is used by `maybe_confirm_lock`, so
  the `locked` event/phase is sent only when every output is verified. Truthful
  cases tested: engaging with committed surface but no presentation ack
  (committed 1, verified 0, no `locked` event); locked (both 1, matching the
  `locked` gate); worker recovery while restoring (phase locked, committed 1,
  verified 0 until replacement epoch presents restored lock scene); lost after
  client disconnect (fail-closed `locked=1`/phase lost, committed 0, verified
  0). The old ambiguous committed-only `lock_outputs_secure` status/diagnose
  name is removed. `locked=1` in status/diagnose continues to mean the lock is
  active/retained (`lock_phase != unlocked`), while `lock_phase=locked` and the
  `locked` protocol event require verified evidence.
- **Tests and honest non-claims:** `tests/diagnose.rs` grows to 7 default
  tests (canonical `--schema`, schema/redaction/determinism/session-id/
  state-generation, locked truth, committed-vs-verified including engaging/
  recovery/lost, recovery counters, stalled-ctl responsiveness, schema-driven
  adapter bounds/injection); `src/core/diagnose.rs` adds pure unit tests. No
  new crate/dependency, no model/LLM, no Propose/Validate/Apply transaction,
  no actual Omarchy shell/fixture plugin, Hyprland config/Lua translation,
  `hyprctl`/IPC/event emulation, Xwayland, visual effects, PAM/seat/logind/
  physical input, GPU/DRM/physical scanout or real Hyprland execution is
  implemented or claimed; full 100k and bench are separate gates.
- **Reverse if:** compatibility target/lab surfaces or exclusions change
  (requires new decision/courts and acceptance-matrix update); diagnose schema
  version/fields/order/bounds change (update canonical table, `--schema`,
  adapter fixture, tests, §32/§33, decisions/evidence); any raw PID/path/
  credential or non-schema field is admitted; `lock_outputs_secure_verified`
  diverges from the `locked` event gate or overstates in recovery/lost; the
  exporter gains an independent field list, persistence or production protocol
  status; or authority state generation stops covering an authoritative apply
  point.

## 34. P1 canonical native control-plane protocol, layout generation, explicit window targets and busy-desktop regression court (D63/D66/D69/D90/D91/D94/D96)

- **Scope and non-claims:** implements the reviewer-agreed six operations
  (`capabilities`, `inspect`, `events`, `validate`, `apply`, `rollback`)
  plus the explicitly versioned seventh **`capture`** agent primitive (D129,
  §42) through ONE canonical, versioned, typed production protocol shared by
  the authority, the `pikes` CLI and local external adapters. The six layout/
  observation operations remain frozen; `capture` is the documented exception
  for an explicit authorized agent primitive, not a general expansion. There
  is no delegated/per-agent identity or general scoped permission model;
  capabilities advertises only a closed capture-only controller capability
  grant backed by an explicit executable allowlist plus unlocked session (and
  is not hostile same-UID isolation). It is local Unix-socket only, model-free (no
  LLM/inference/network), read-only observation is separated from authorized
  mutation, and no arbitrary command execution or parallel agent/IPC
  framework exists. Mutations (`apply`, `rollback`) are bound to BOTH the
  authority session id and the **layout generation** (D69); confirmation levels
  are explicitly `accepted`, `worker_confirmed`, `parent_acknowledged`
  (parent frame callback or buffer release; nested-presenter builds only;
  parent-side progress, not display proof), `parent_presentation_confirmed`
  (actual parent presentation feedback protocol; unavailable/never emitted
  because none is bound in this checkout) and `physical_presentation_confirmed`
  (unavailable on software headless, nested and synthetic guest paths). D88
  implements eight closed actions over the shared typed native command reducer:
  reversible `layout.move_window`, `layout.swap_window`, `focus.window`,
  `focus.direction`, `workspace.switch`, `window.toggle_float`,
  `window.toggle_fullscreen`, plus irreversible `window.close` (validated/
  applied with explicit targets and a bounded rollback history for reversible
  transactions). D90 adds an optional boolean `follow` to `layout.move_window`
  (absent=false for backward compatibility) with one atomic move/follow
  transaction and layout-generation advance, plus binding-table policy state;
  there is no general config transaction system, proposal engine, model
  integration, durable event store or daemon.
- **Three generation concepts (D69):** (1) **authority state generation**
  (`authority_state_generation`) advances on any observable authoritative state
  change; (2) **layout generation** (`layout_generation`) advances ONLY on
  layout-intent-relevant changes — window identity map/unmap/destroy/remap, WM
  tiling/workspace membership/order/active workspace/focus/window set, output
  geometry, layer-shell stack/layer/exclusive-zone/margin/geometry maps, and
  security/lock transitions (entering/locked/lost/unlock); it MUST NOT advance
  on snapshot/content commits (visible or hidden), frame/presentation sequence,
  worker/presenter restart/recovery/epoch/fallback, pointer motion, key/modifier
  state, journal writes or control-plane reads; (3) **presentation sequence**
  (`presentation_seq`) advances when new frames are presented by the worker.
  Increment sites are centralized in `SessionState::bump_layout_generation`
  (`src/session/window_identity.rs`) and structural WM/layer comparison in
  `SessionState::apply_scene_target` (`wm_layout_equal` + `layer::layout_intent_changed`);
  lock/security transitions bump explicitly. Mutations precondition on
  `expected_session_id` + `expected_layout_generation`; inspect/events expose
  all three stamps separately. Coarse semantics are intentional: there is no
  dependency tracking (any layout-intent change invalidates a stale
  transaction). Presentation confirmation is bound to the exact committed
  `layout_generation` and authority session id recorded at transaction commit:
  promotion requires the ack watermark to cover the transaction scene
  generation, the committed layout generation and session still exact, the
  transaction still committed/unlocked, and WM/layer layout intent equal to
  the committed after-state. Any intervening layout/focus/workspace/window/
  layer/output/lock/security transition (including structural restoration such
  as A→B→A, which still advances the monotonic generation twice) or session
  mismatch expires the pending record boundedly with an explicit
  `presentation_superseded` outcome; renderer restart/recovery does not advance
  layout generation and therefore preserves pending eligibility.
- **Stable window identity:** the authority assigns each regular xdg_toplevel
  window a monotonic opaque u64 `window_id` at first map; it is stable across
  unmap/remap while the protocol object lives and is NEVER reused within an
  authority session (monotonic counter + retired-id tracking, protecting
  against Wayland object-id reuse). Inspect `workspace`/`scene`/`surface`
  (optional for non-window layers) expose the decimal `window_id`; unknown,
  retired, destroyed, reused or other-session targets fail explicitly
  (`unknown_window`/`window_gone`). A `window_id` is a target identifier only,
  never a permission token: capture/input require explicit controller
  authorization/capability gating in addition to the target.
- **Canonical protocol module (`src/core/control.rs`, pure, no unsafe, no
  deps):** single source of truth for `pikes-control` protocol version `5`
  (D131 added explicit target-bound `input`; D129 added explicit `capture`;
  D88 added the closed action set/shared WM vocabulary fields; version `2`
  was the single-action slice), the eight `OperationDef`s
  (name, permission, read-only, requires `expected_layout_generation`,
  response bound, transport), the closed `ActionDef` table (eight actions;
  `layout.move_window`/`workspace.switch` target workspace `1..=10`,
  `layout.move_window` optional boolean `follow` (absent=false), explicit
  `window_id`/`direction` where applicable, `window.close`
  `reversible:false`/`reverse_action=none_irreversible`; all require `--wm`,
  session/layout generation and unlocked session), explicit `UNSUPPORTED_ACTIONS`
  (`config.set`, `presenter.set_preference`, `lock.takeover`, `input.inject`,
  `layout.swap_focused`, `arbitrary_command`), permissions/constraints/
  unsupported lists, closed `ControlErrorCode`s, generation semantics and every
  response `SchemaDef` (ordered fields with kinds
  `bool|u64|i64|label|text|null_label|object|array`, required flags and bounds). Prose descriptions, capability documentation tables and the capabilities renderer are extracted to presentation-only `src/core/control_presentation.rs`; human formatting remains CLI-only (`src/control_cli.rs`); typed validation/semantics/canonical JSON stay in the authority. Requests are parsed with
  a bounded JSON parser (`MAX_CONTROL_REQUEST_BYTES = 400`, duplicate keys/
  unknown fields/wrong types/non-integer numbers/depth+item+string bounds
  rejected); responses are rendered through `SchemaBuilder` which enforces
  canonical field order/kind/required coverage and fails closed instead of
  panicking. `render_capabilities()` is generated from the tables and
  presentation descriptions. Bounds: response 32 KiB global
  `MAX_CONTROL_RESPONSE_BYTES`), capabilities 30 KiB, inspect 32 KiB, events
  32 KiB, validate/apply/rollback 16 KiB, capture metadata 4 KiB
  (`MAX_CAPTURE_RESPONSE_BYTES`; image pixels travel only out-of-band via
  `SCM_RIGHTS`), input metadata 4 KiB (`MAX_INPUT_RESPONSE_BYTES`),
  `MAX_EVENT_RECORDS = 64`,
  `MAX_TRANSACTION_HISTORY = 16`, `MAX_SCENE_LAYERS_REPORTED = 32`,
  `MAX_WINDOWS_REPORTED = 16`. Closed error codes include `stale_session`,
  `stale_layout_generation`, `unknown_window`, `window_gone`, `not_focused`,
  `no_target`, `no_change`, `irreversible_transaction`, `state_rejected`,
  `capture_too_large` and `capture_unavailable` (the latter with optional
  `freshness=unavailable`).
- **Transport and authorization:** existing nonblocking budgeted private
  `ctl.sock` gains a `control <json>` command (same 512-byte line cap, 8
  pending connections, 4 accepts/service per iteration, 4 reads/connection,
  16 KiB/iteration write budget, 1 s idle / 5 s lifetime deadlines). The
  authority checks the same-uid peer credential on every canonical control
  request (`unauthorized` otherwise) and never blocks input/presentation.
  Authorization is explicitly **local same-UID private-socket CLI trust only**
  (capabilities `authorization` object + `permissions`/`unsupported`); no
  delegated, per-agent or role-based permission model is implemented or
  advertised. Capture and target-bound input are the narrow scoped
  capabilities
  (`explicit_trusted_controller_exe_capabilities_capture_and_input`): each
  additionally requires the same-UID peer executable to match
  `--trusted-agent-capture PATH` (capture bit only) or `--trusted-controller
  PATH,caps` with the closed `capture`=1/`input`=2 bits (at most 8
  canonicalized paths), an unlocked session and explicit target/preconditions;
  an executable allowlist is not an isolation boundary against hostile
  same-UID processes and is not reused unmodified as an agent permission
  system. Reads require only the same-uid
  private socket; mutations require `--wm` where applicable, an unlocked session, exact
  `expected_session_id` matching `authority_session_id` (`stale_session`
  otherwise) AND exact `expected_layout_generation`
  (`stale_layout_generation`) and no pending WM transaction. No network
  transport, shell evaluation or arbitrary commands exist; `lab-hooks` remains
  non-default and absent from production.
- **`capabilities`:** self-describing canonical JSON generated from the
  definitions and presentation-only documentation: protocol/version (5);
  eight operations (six frozen + explicit `capture` and `input`)+permissions+read_only+
  requires_expected_layout_generation+requires_expected_session+bounds; actions+fields+window_id+
  reversibility+requires_expected_session+constraints+reverse_action;
  unsupported_actions;
  permissions; explicit `authorization` object
  (`model=local_same_uid_private_socket_cli_trust_only`,
  `delegated_agent_permissions=none_not_implemented`,
  `scoped_agent_permissions=explicit_trusted_controller_exe_capabilities_capture_and_input`,
  `agent_identity=not_supported_local_same_uid_only`); constraints; limits
  (including `max_capture_response_bytes`/`max_input_response_bytes`);
  generation/session semantics (including `presentation_binding` and closed
  `presentation_outcomes=presented_or_presentation_superseded`);
  `confirmation_levels` (`accepted`/`worker_confirmed` available;
  `worker_confirmed` evidence is worker scene-ack at or beyond the
  committed scene generation with unchanged committed layout generation,
  session id and layout intent; `parent_acknowledged` available only with
  `nested-presenter` from a parent frame callback/buffer release;
  `parent_presentation_confirmed` unavailable (`evidence=
  not_available_parent_presentation_feedback_protocol_not_bound`);
  `physical_presentation_confirmed` unavailable with
  `evidence=not_available_software_nested_guest_paths`); machine-readable schema
  descriptors for every canonical response record; and explicit unsupported
  capabilities (incl. `delegated_agent_permissions`, general
  `scoped_agent_permissions`, `continuous_screenshot_service`,
  `gpu_backed_capture`, `clipboard_history_or_sync`,
  `physical_presentation_confirmed_unavailable_software_nested_guest`).
- **`inspect <target>`:** one atomic authority dispatch snapshot stamped with
  the same `authority_session_id`, `authority_state_generation`,
  `layout_generation` and `presentation_seq` for every target. Targets:
  `workspace`/`workspaces` (10 workspaces, active, top-level `focus` = actual
  ordinary keyboard recipient or null, per-workspace `remembered_focus`,
  usable area, ordered windows with opaque `connection:surface` keys, stable
  `window_id`, tile/floating/fullscreen rect, source/configure geometry,
  configured-active/focused/remembered_focus/floating/fullscreen/visible,
  scene presence/generation, bounded JSON-escaped untrusted app_id/title
  metadata; D188/§89: `focused` is actual ordinary focus at most one, `visible`
  is composed-scene membership, `remembered_focus` is distinct workspace
  focus memory);
  `scene` (visible layers bottom→top with stack index, optional `window_id` for
  window layers, kind, rects, content generation, opaque snapshot id,
  scene/acked generations, `confirmation_level` (`accepted`,
  `worker_confirmed`, `parent_acknowledged` or `unavailable`),
  `parent_acknowledged`, `parent_presentation_confirmed` (false/never emitted),
  `physical_presentation_confirmed` (false on software headless),
  visible/retained/hidden counts, locked, truncation); `renderer`
  (presentation mode, worker presenter/phase/epoch/output epoch, spawns/
  refusals/restarts/consecutive failures/retired/cap, presenter transitions/
  failures, fallback state/threshold/window/budget/in-window; WM enabled; scene
  generations); `resources` (snapshots/live bytes/budget/transport, in-flight,
  pending callbacks/removes/scene-callbacks, scene-pending/restoring, arena
  bytes/free/allocations/reuses/retiring/quarantine+direct reclaims,
  reader-epoch entries, accepted/active connections, retired workers/
  quarantine requests/hold); `policies` (WM/snapshot/fallback/lock/trusted-
  locker/input-source/theme/binding-table policy state without secrets/env/paths;
  `policies` includes `bindings_mode` (`default`|`configured`),
  `bindings_generation`, `bindings_records`, `bindings_defaults_active`,
  `wm_layout_policy`, `wm_gaps_in`, `wm_gaps_out`, `wm_border_size`,
  `wm_col_active_border`, `wm_col_inactive_border`);
  `recovery`
  (epochs, fault class, in-progress, last recovery journal event/seq/gen/
  epoch, last detect/recover durations, restore watermark, presenter
  transitions/failures/fallback, journal summary); `metrics` (bounded counters
  and durations incl. control applied/rejected/rolled_back/rollback_rejected/
  presented/presentation_superseded/pending_presentations/history counters);
  `surface KEY [--explain]` (tracked, WM
  geometry/index/focus/visibility, scene presence/generation/stack index,
  configure state, bounded metadata, and with `--explain` typed
  `decision_codes` + evidence `*_verified` flags for `hidden_workspace`,
  `locked_override`, `not_mapped`, `tile_rect`, `stacking_order`,
  `focus_reason`, `configure_state`, `buffer_transport`, `present_verified`,
  `hidden_reason`, `worker_confirmed`, `parent_acknowledged`,
  `parent_presentation_confirmed=false`, `physical_presentation_confirmed=false`,
  `confirmation_level`) plus explicit `unavailable` evidence names (incl.
  `parent_presentation_confirmed`/`physical_presentation_confirmed`) — reasons are never fabricated). Redaction:
  metadata is bounded/control-stripped/
  JSON-escaped and never journaled; no pixels, clipboard, keys/keycodes,
  credentials, env, paths or raw worker error text; raw PIDs are not exposed.
- **`events [since N]`:** bounded monotonic poll-only history backed by the
  existing journal ring (128 capacity, ≤64 records/read, no per-watcher
  stream, no TSDB). Response carries `since`, `capacity`, `oldest_sequence`,
  `newest_sequence`, `dropped_total`, `missed`, `resync_required`, `has_more`,
  `resync_required`, `has_more`,
  `returned`, `events`; each event has `seq`, `epoch`, `generation`,
  `layout_generation`, `presentation_seq`, `session_id`, closed `kind`,
  scalar `a..d`, typed detail fields and `confirmation_level` where a
  milestone proves one. New journal kinds: `binding_table` (outcome
  `installed|replaced|rejected`, generation, records, defaults_active),
  `control_transaction`
  (`applied|rejected`, closed action code, txn, generation, layout_generation;
  applied events carry `confirmation_level=accepted`), `control_rollback`
  (`rolled_back|rejected`, target_txn, new_txn, generation, layout_generation;
  rolled_back events carry `accepted`), `control_transaction_presented` (txn,
  scene_generation, action, `outcome=presented`, actual
  `acked_scene_generation`, `confirmation_level=worker_confirmed`;
  emitted only on worker scene-ack evidence
  `scene_acked_generation >= transaction scene_generation` while the
  transaction's committed `layout_generation`/session id are exact, the
  transaction remains committed/unlocked, and layout intent is still current)
  and `control_transaction_presentation_superseded` (`outcome=presentation_superseded`,
  distinct from `accepted`/`worker_confirmed`, no confirmation level;
  txn, action, scene_generation, `committed_layout_generation` and
  `current_layout_generation` plus the event layout_generation stamp; emitted
  when any layout/security transition or session mismatch expires a pending
  transaction, including lock-before-presentation and structural A→B→A
  restoration, and its pending record is removed). A transaction is
  never called presented-verified from the `applied` response/event alone;
  content-only commits and renderer restart with unchanged layout generation do
  not invalidate it, layout/security-intent changes do, and no
  event ever emits `physical_presentation_confirmed` on the software headless path.
  Existing lock/fault/recovery/presenter-fallback/WM events remain visible with
  typed closed detail where available. Gap/omitted accounting sets
  `resync_required`/`missed`/`has_more` explicitly; deterministic redaction is
  structural (fixed scalar records).
- **Action schema and `validate`:** closed action objects for the eight
  actions above: `layout.move_window` (`window_id` nonzero stable id +
  `target_workspace` `1..=10` + optional boolean `follow`, absent=false for
  backward compatibility), `layout.swap_window` (`window_id` + `direction`),
  `focus.window` (`window_id`), `focus.direction` (`window_id` + `direction`),
  `workspace.switch` (`target_workspace` `1..=10`),
  `window.toggle_float`/`window.toggle_fullscreen`/`window.close`
  (`window_id`). The implicit focus-target action is REMOVED; control-plane
  actions require explicit targets. Physical/Lua shortcuts may resolve the
  focused/current target at dispatch time through the same reducer. Unsupported/
  malformed actions fail explicitly (`unsupported_action` with
  `supported_actions`, `invalid_action`, `invalid_target`). `validate`
  performs pure simulation on a cloned `Wm` via the shared command reducer (no
  side effects): checks `--wm` enabled, unlocked session, no pending WM
  target, optional expected-session match (`stale_session` validation error
  when supplied and mismatched), optional `expected_layout_generation` match
  (`stale_layout_generation`), explicit target window exists and is mapped
  (`unknown_window`/`window_gone`), action-specific preconditions
  (`same_workspace`, `not_focused`, `no_target`, `no_change`), and current
  admission availability; returns
  `valid`, `would_apply`, `current_generation`, `current_layout_generation`,
  echoed optional `expected_layout_generation` and optional expected session
  id, `predicted_layout_generation` (current+1 only when WM layout intent
  changes; unchanged for `window.close`), `predicted_generation` (exact
  state-generation bumps from the accepted WM target plus predicted
  input-routing change via side-effect-free `InputState::wm_sync_would_change`),
  predicted scene generation, `presentation_independent:true`, echoed action,
  closed `validation_errors`, and when valid a `delta` containing focus
  before/after, visible windows after, per-workspace before/after order+focus
  with `floating`/`fullscreen` flags and resulting layout/configure rectangles
  (for moves also moved window/id, source/target workspace+indices and
  `current_workspace_before`/`current_workspace_after` showing atomic follow).
  Rejected validation has no delta/predicted generation and state/generations
  are unchanged.
- **`apply`:** requires explicit `expected_session_id` matching
  `authority_session_id` and explicit `expected_layout_generation`; ordered
  preconditions (`wm_disabled`, `locked`, `busy` pending target,
  `stale_session` with no state change/generation advance,
  `stale_layout_generation` with no layout/state change,
  `unknown_window`/`window_gone`, `same_workspace`/`invalid_target`/
  `not_focused`/`no_target`/`no_change`, `deferred` under in-flight
  backpressure — rejected without partial state; no accepted-pending limbo).
  Reversible actions apply the deterministic WM command result for the
  explicit target through the existing D42 atomic WM scene transaction path
  (single scene target, configure/input advance) returning `txn`,
  `status:"committed"`, action, `committed_authority_state_generation`,
  `committed_layout_generation`, `scene_generation`, `confirmation_level`
  (`accepted`, or `worker_confirmed` only if worker ack evidence is
  already present), `physical_presentation_confirmed:false`, `presented_verified`
  (false until separate worker evidence), `reversible:true`, bounded history
  counts. `window.close` sends only `xdg_toplevel.close` and returns
  `status:"close_requested"`, `reversible:false`, unchanged layout/scene
  generations; the window remains tracked and layout updates on actual
  unmap/destroy. Journal/events record `applied` (`accepted`) then later
  `control_transaction_presented` (`outcome=presented`,
  `worker_confirmed`) only on worker ack at or beyond the transaction
  scene generation with the exact committed layout generation and session
  unchanged, unlocked, committed and layout intent unchanged; an intervening
  layout/security transition or session mismatch emits bounded
  `control_transaction_presentation_superseded`
  (`outcome=presentation_superseded`) and expires the pending record so it can
  never confirm later. Rejections record bounded rejected events and never
  partially change state or advance generation. D90 atomic follow semantics for
  explicit `layout.move_window`: with `follow:true` the same accepted
  transition switches the active workspace to `target_workspace` and focuses
  the moved window there (subject to the focus visibility invariant), with one
  layout-generation advance and one scene/configure transaction; with
  `follow:false` (also the default when the JSON field is absent) the active
  workspace is unchanged and source focus falls back deterministically to the
  window now at the same index, last remaining, or none; target remembers the
  moved window only when it had no focus or when the source was the active
  workspace and the moved window was focused. Explicit `focus.window` (and
  directional/cycle focus) targeting a window obscured by a fullscreen window
  performs D96 takeover: the action validates as one atomic layout change
  (`predicted_layout_generation = current+1`), clears the covering fullscreen
  window(s), transfers fullscreen to the target and focuses it; `no_change` is
  returned only when focus/layout is genuinely unchanged (e.g. already focused
  or non-presentable target). `focus.direction` with no geometric candidate
  returns `no_target`; `swap_window` never changes focus onto an obscured
  window. Fullscreen on a background target re-counts focus to the visible
  covering window; rollback restores the exact pre-takeover fullscreen/focus
  state and pixels.
- **`rollback`:** addressed by `txn` + required `expected_session_id` and
  `expected_layout_generation`. Bounded history (16 records; oldest pruned with
  `history_dropped`) stores pure before/after WM snapshots, layer intent,
  explicit `window_id` and workspace/index metadata; history is memory-only and
  NOT portable across authority sessions (fresh restart changes the session id;
  old preconditions fail `stale_session` and old transaction ids are not
  found). Ordered preconditions: `wm_disabled`, `locked`, `busy`,
  `stale_session`, `stale_layout_generation`, `transaction_not_found`,
  `already_rolled_back`, `irreversible_transaction` (`window.close`
  transactions and rollback records themselves are irreversible/no fake
  undo), `window_gone` (the explicit target window id no longer resolves/ is
  not alive — reuse-protected), and `transaction_superseded` (current layout
  intent — WM structural layout + layer layout intent, NOT
  content/presentation — differs from the transaction's after-state;
  lock/unlock advances layout generation and also supersedes pre-lock
  transactions). Success applies the inverse atomically through the shared
  WM command/transaction path, restoring workspace/order/focus/floating/
  fullscreen state, layout/visibility/configures and output pixels; marks the original
  rolled back with `rolled_back_by`, records a new rollback transaction (new
  id, `confirmation_level` accepted unless worker ack evidence is already
  present; never `physical_presentation_confirmed`) plus `control_rollback` and later
  `control_transaction_presented` events. Rejections are explicit, recorded,
  and never partial. Repeating rollback, superseding transactions, destroyed/
  reused windows, locked/no-WM states, stale sessions and stale layout
  generations are all explicit errors.
- **CLI (`src/main.rs`, `src/control_cli.rs`, `src/ctl.rs`):** `pikes
  capabilities`, `inspect`, `events`, `validate`, `apply`, `rollback` emit
  canonical JSON with `--json` (no independent reshaping) and concise human
  summaries otherwise; `validate`/`apply` accept `move WINDOW_ID --workspace N
  [--follow|--no-follow]` (default no-follow; follow flags rejected on non-move),
  `swap WINDOW_ID --direction D`, `focus WINDOW_ID`, `focus-direction WINDOW_ID
  --direction D`, `workspace N`, `float WINDOW_ID`, `fullscreen WINDOW_ID`,
  `close WINDOW_ID` (and dotted canonical names), a single action JSON
  argument, or `--action-json JSON`; `apply`/`rollback` require
  `--if-layout-gen G` and `--session ID` (aliases `--expected-layout-generation`,
  `--expected-session`); `validate` accepts both optionally. Example:
  `pikes apply move 5 --workspace 10 --if-layout-gen 4812 --session <ID>
  --runtime-dir ~/.local/share/pikes/run --json`. Existing `diagnose`/`ctl`/
  session commands are unchanged. CLI validates the canonical response
  envelope and rejects corrupt/hostile responses; exit 0 for `ok:true` and 1
  for `ok:false`; `validate` invalid returns `ok:true valid:false`.
- **Tests/courts:** default `tests/control_plane.rs` (11 integration tests,
  including D88 `control_plane_shared_commands_ten_workspaces_float_fullscreen_focus_close`
  covering validate/apply/rollback for all eight actions and D90/D96
  `control_plane_follow_move_and_fullscreen_focus_invariant` covering atomic
  follow/no-follow moves with generation predictions and rollback, fullscreen
  focus recount, API obscured-focus takeover validation/apply/pixels/input/
  worker-recovery/rollback, directional no-target and unfullscreen refocus,
  ten-workspace
  move/switch, float/fullscreen geometry+configure+pixels+rollback,
  directional focus/swap/focus-window, `not_focused`/stale-source rejects,
  close `close_requested`/irreversible rollback/honored-destroy layout
  update/unknown target, and locked validate/apply/rollback rejections:
  capabilities/CLI parity including authorization/confirmation/frozen-six
  assertions, all inspect targets + surface explain vocabulary, stalled
  readers fairness, validate purity/prediction + optional session/layout
  checks, stale-session/wrong-session rejection with no state/generation
  change, fresh-authority session change + non-portable rollback, atomic apply
  with required session+layout generation across worker recovery, applied
  (`accepted`) vs presented (`worker_confirmed`) events including a
  paused worker, no `physical_presentation_confirmed` claim, byte-exact rollback,
  repeat/irreversible/superseded/window-gone errors, hostile/malformed/
  oversized/unknown-field requests, real locked rejection, no-WM rejection,
  events session_id/confirmation_level/bounds/resync; new busy-desktop matrix
  proving high-rate visible content updates, video-like visible animation and
  hidden-window animation do not advance layout generation and conditional
  layout apply succeeds, destroyed/reused target rejection, stale layout
  rejection, nested rollback after hidden animation, monotonic window ids; new
  renderer-restart test preserving layout generation, conditional apply,
  rollback and pixels; pre-lock transaction stale after lock/unlock; new
  deterministic `control_plane_presentation_confirmation_a_b_a_supersession`
  (A→B→A with paused worker: explicit superseded outcomes with committed vs
  current layout generations, pending cleared, only A2 confirms, stale apply/
  validate/rollback rejections, truthful scene/metrics), new
  `control_plane_presentation_confirmation_lock_before_presentation`
  (lock before ack supersedes pending, no confirmation during lock or after
  unlock, stale pre-lock preconditions rejected, fresh post-unlock transaction
  confirms), and new
  `control_plane_pending_presentation_survives_renderer_restart` (worker kill/
  restart with unchanged layout generation promotes the same pending
  transaction on the covering restoration ack);
  `src/core/control.rs` unit tests (capabilities closure, request/action/
  session parser strictness, envelope rejection, simulation purity,
  schema-builder fail-closed); `tests/architecture_budget.rs` (2 default budget
  tests); `tests/authority_boundary.rs` asserts the canonical protocol and CLI
  are unconditional production dispatch without hook literals. Court `tests/control_plane_court.rs` (`./lab/run
  control-plane-court`, 4 tests, features `lock-fixture,lab-hooks`): real
  unmodified foot reversible slice with stalled partial control readers/input
  delivery, apply/presented events, worker kill/recovery, byte-exact foot
  rollback pixels, bounded hostile requests; deterministic SHM fixtures full
  matrix with recovery, supersession, inspect bounds and raw oversized-line
  rejection; ignored busy-desktop conditional layout + explicit presentation
  evidence test (high-rate visible commits + conditional apply + hidden
  animation + rollback); deterministic A→B→A supersession and lock-before-
  presentation scenario asserting explicit `presentation_superseded` outcomes,
  committed/current layout-generation evidence, cleared pending state, no false
  confirmation, and stale pre-lock preconditions. Explicit presentation-evidence waits replace timing
  sleeps (root cause: the old promotion required exact scene-generation
  equality and marked content-interleaved acks skipped; now promotion accepts
  `acked_scene_generation >= transaction scene_generation` only with exact
  committed layout generation, session id, unlocked committed state and layout
  intent unchanged, records the actual ack watermark, and explicitly records
  `presentation_superseded` otherwise). Artifacts under
  `lab/artifacts/control-plane-court-*`.
- **Honest non-claims:** eight closed actions over the minimal shared WM
  semantics (ten workspaces, deterministic dwindle tiling, minimal
  gaps/focus borders, deterministic float/fullscreen,
  directional focus, close request) with explicit targets; the D91/D96
  fullscreen/focus visibility invariant uses pinned-Omarchy takeover semantics
  for explicit focus (the reference `compat-court-1798353205` ran pinned
  Hyprland 0.57.2 over the unmodified pinned Omarchy config with no
  configerrors and option `misc.on_focus_under_fullscreen=1`: explicit focus
  transferred fullscreen to A while B tiled; default Hyprland option 2 only
  unfullscreened; D102 mapping a new regular window while fullscreen also
  matches option-1 takeover atomically); minimal closed gaps/border config
  only via the adapter (no per-side CSS gaps, gradients, rounding, shadows or
  animations, no general layout/rules/monitors/visual effects), no full
  Hyprland config/Lua/IPC or Omarchy
  shell, no general config/presenter/policy transactions, no delegated/scoped
  agent permission model, no agent proposal engine, no LLM/model/inference/
  provider, no network, no durable journal, no real Omarchy shell/Hyprland
  execution/Xwayland/PAM/seat/logind/VT or physical GPU/DRM/KMS scanout. Authorization is local same-UID private-socket CLI trust
  only. `physical_presentation_confirmed` is unavailable and never emitted on the
  software headless, nested and synthetic guest paths; a future
  hardware-backed worker would need real kernel scanout/fence evidence and
  the synthetic guest DRM/nested courts are not physical presentation
  confirmation sources. Layout generation is intentionally coarse
  (any layout-intent change invalidates; no dependency tracking). Design intent
  and rejected alternatives are recorded in D63/D66/D67/D69 and
  `control-plane.md`/`docs/architecture-budget.md`.
- **D93 open resize piece:** control plane v4 still advertises only the eight
  closed actions above; no `output.resize` action/transaction exists. Startup
  `--output-size WxH` is validated and covered by tests, and pure
  `OutputResizePlan` planning is tested, but live generation-bound output
  geometry cutover is **NOT implemented** (no fake action, no silent acceptance
  of resize requests; unknown actions remain rejected).
- **Reverse if:** protocol version/schema/fields/bounds change (update
  `src/core/control.rs`, `control_presentation.rs`, capabilities, tests/courts,
  `docs/control-plane.md`, §34/D63/D66/D67/D69/evidence); layout generation
  advances on content/presentation/worker-recovery/input-held-state or stops
  advancing on layout/lock transitions; window ids are reused within a session;
  any untrusted metadata enters journal/diagnose or is emitted unescaped/
  unbounded; read-only observation gains mutation side effects; actions become
  arbitrary commands/shell/network; rollback correctness stops being
  byte-exact or supersession/window/lock checks are bypassed; a mutation
  succeeds without exact session + layout generation binding; delegated/scoped
  agent permissions are advertised without enforcement;
  `presented_verified`/`worker_confirmed` is claimed without worker
  ack evidence or after a layout/security/session transition (missing explicit
  `presentation_superseded`), or a pending superseded transaction can later
  confirm; `physical_presentation_confirmed` is emitted on the software headless
  or the control plane becomes required on the frame/input hot path or
  requires lab hooks in production. Tighter repeated statistical performance
  targets and fairness evidence are specified in §36/D73; the D35 per-iteration
  budgets (8 slots, 4 accepts/service per iteration, 4 reads/connection, 16 KiB
  writes/iteration, 2 reaps/iteration, 1 s idle / 5 s lifetime) remain
  unchanged.

## 35. Differential compatibility court foundation (`compat-court`, D68), classified fail-closed release compatibility gate (`compat-gate`, D72) and semantic/behavioral acceptance predicates (D77/D78)

- **Purpose:** establish a version-pinned differential contract that runs the
  same workflow fixtures against the **real pinned unmodified Hyprland
  0.57.2-5 reference** and the current Pikes lab implementation, normalizes
  typed observations and compares them honestly. It does not rebuild Pikes
  into Hyprland, does not emulate Hyprland IPC, and does not claim equivalence.
  Compatibility means required **behavior** and client-required interoperability
  versions, not byte-identical implementation mechanisms: the active manifest is
  `compat-requirements/3` with closed predicates `exact`, `version_ge:<min>` and
  `behavioral:<success_outcome>[,<success_outcome>...]`, and the comparator/
  gate emit `compat-compare/4` with fresh paired-court provenance enforcement
  (`compat-behavioral-evidence/1`, D80, §35.1). The pinned sparse-fixture
  Omarchy source audit is `docs/compatibility-audit.md`.
- **Pinned reference image/artifacts:** optional layer
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell-compat-hyprland0.57.2`
  (`sha256:a7c5b81120956684eebed5148195482ef3af6e75f6dc095ded0acb1130a86341`),
  built by `lab/hyprland_image.sh` in the explicit bounded network phase
  (`./lab/run compat-image [--force]`) from the pinned primary image and
  snapshot `2026/12/20`; pins in `lab/hyprland.lock` and
  `lab/hyprland-packages.lock` (Hyprland `0.57.2-5`, Aquamarine `0.16.0-1`,
  Hyprutils `0.14.5-1`, hyprlang `0.6.8-5`, hyprwire `0.3.1-3`, hyprcursor
  `0.1.14-1`, hyprgraphics `0.8.0-1`, hyprland-guiutils `0.2.2-8`,
  wayland-utils `1.3.0-1`, grim `1.5.0-2`, seatd `0.9.3-1`, Mesa
  `1:26.3.2-1`, libdrm `2.4.134-1`, libinput `1.33.1-1`, libglvnd
  `1.7.1-1`, systemd-libs `262.2-1`, foot `1.29.0-2`; Hyprland binary
  `sha256:ea127b5f57f4adc41b9a4151033042107300e9292cd21f95d05b007ef33af4a4`,
  hyprctl `sha256:8c3910b23834c2092294657b2250262b36333a1b2ea85e2e427167f9a82240c9`).
  Primary `PIKES_IMAGE_TAG`/`lab/image.lock` and guest artifacts/`lab/guest.lock`
  are unchanged; cached guest artifacts are hash-verified before boot.
- **Observation schema (`compat-observation/2`):** one ASCII `key=value` per
  line. Metadata keys `schema`, `role` (`reference`|`pikes`),
  `observation`, `reference` and optional `behavioral_court_run=<run-id>` are
  not compared. Normalized rows:
  `protocol.<wayland_global>=<version>`, `workspace.count`, `workspace.active`,
  `client.count`, `client.foot.mapped`, `layer.waybar.mapped`,
  `behavior.clipboard.transfer`, `behavior.subsurface.composition`,
  `behavior.global_shortcuts.workflow`, `behavior.focus_grab.interaction`,
  `behavior.night_light.color_adjust`, `behavior.layer_shell.stock_shell`,
  `config.accepted`, `ipc.surface`, `ipc.hyprctl`,
  `recovery.worker_restart`. Behavioral rows and config/IPC semantic rows use
  `verified:<outcome>[:<mechanism>]`, `unknown` or explicit unverified/presence
  tokens; raw evidence stays in separate artifact files.
- **Comparator (`compat-compare/4`, D77/D80):** deterministic sorted TSV rows +
  per-category summaries + provenance metadata
  (`behavioral_court_run_reference=`, `behavioral_court_run_pikes=`) +
  incompleteness lines, classified from the tracked semantic manifest
  (`lab/compat-requirements/requirements-v3.tsv`, `compat-requirements/3`). A
  key whose value is the literal token `unknown` on either side is `UNKNOWN`; a
  key present on only one side is a compatibility gap (`DIFF`, missing shown as
  `missing`); a `pikes_advantage` row whose reference value is
  `not_applicable_no_worker_architecture` and Pikes value is `supported*` is
  `ARCHITECTURAL_DIFFERENCE`, not equivalence. Otherwise the row's closed
  predicate decides: `exact` (identity equality), `version_ge:<min>` (both
  sides numeric and >= floor; reference version need not be reproduced), or
  `behavioral:<allowed>` (both values are `verified:<outcome>` with an outcome
  explicitly in the row's allowed **success vocabulary** and equal outcomes;
  mechanism is ignored so different implementations can match; any failure,
  timeout, error, blocked, partial, unknown or presence-only/object-graph
  outcome — including two sides matching on a failure — never matches; missing
  evidence fails). Every observed row absent from the manifest is reported
  `UNCLASSIFIED`; missing required manifest rows/sides are reported in
  `incompleteness`; duplicate keys, malformed/truncated/empty observations,
  missing metadata, role/schema mismatch, unknown/unsupported predicate and
  manifest violations fail closed (exit 2, `validation=FAIL`/
  `incomplete=yes`). `compare` and `all` remain diagnostic: they do not fail on
  required-row DIFF/UNKNOWN/missing, they report them with classification.
  Fixture self-test asserts semantic `version_ge` match, behavioral
  mechanism-different success match, matching timeout/error/fail non-success
  `DIFF`, presence-only behavioral `DIFF`, missing-key `DIFF`, unknown
  semantics, `compat-compare/4` category/provenance/incompleteness lines,
  unknown-predicate rejection and rejection of schema/role/malformed/duplicate/
  empty inputs; it proves only the harness contract and is labeled **NOT
  execution evidence**.
- **Modes (`./lab/run compat-court --mode ...`):** `self-test` (fixture-only),
  `reference` (real Hyprland in unprivileged container, expected blocked),
  `guest` (real Hyprland in bounded QEMU TCG guest), `pikes` (real current
  Pikes authority observation), `compare` (two files) and `all` (all of the
  above, writes `summary.txt`/`compare.txt`/`reference-observation.txt`/
  `pikes-observation.txt`). `all` returns PASS (0) only when the harness
  self-test passes, the guest real-Hyprland run reports `RAN`, the Pikes
  observation passes and the differential comparison succeeds; a blocked
  guest returns BLOCKED (launcher exit 3) with `real_hyprland_executed=no`.
  `all` is diagnostic: its summary records `comparison_schema=compat-compare/4`,
  `comparison_classification`, `comparison_incompleteness` and
  `release_gate=separate_command_compat-gate_not_run_by_diagnostic_all`; it
  does not fail on required-row DIFF/UNKNOWN/missing. `./lab/run compat-gate`
  is the separate fail-closed release gate (subsection 35.1).
- **Real execution environment and verified evidence (fresh bounded lab,
  `compat-court-1798311480`, 17 s, container peak 1,218,691,072 B, no OOM, no
  timeout):**
  - **Container attempt (blocked, `compat-court-1798311447`):** unprivileged
    uid 1000, no `/dev/dri`, no seatd socket, no logind, no parent Wayland/
    X11, no KVM; `Hyprland --verify-config` exits 0; execution exits **134**
    with `terminate called after throwing an instance of 'std::runtime_error';
    what(): CBackend::create() failed!`; no Wayland socket. Aquamarine strings
    record `libseat: failed to open a seat`, `Cannot open backend: no
    allocator available`, `DRM Backend failed`, `No backend could be opened`.
  - **Guest attempt (RAN, `compat-court-1798311416` / final `1798311480`):**
    fresh QEMU TCG guest, 2 vCPU, 1024 MiB guest memory, no KVM/devices/network,
    pinned kernel `7.3.9-arch1-1` and initramfs hashes verified against
    `lab/guest.lock`; guest-local root-run `seatd` socket; virtio-gpu
    `card1`/`Virtual-2` selected with `AQ_DRM_DEVICES=/dev/dri/card1`, VKMS
    `card0` enumerated; Mesa `llvmpipe (LLVM 23.1.5, 128 bits)` / OpenGL ES
    3.2 Mesa 26.3.2 via `kms_swrast` + `AQ_NO_MODIFIERS=1`; real unmodified
    `Hyprland 0.57.2` (v0.57.2 commit `11cbc6c5…`) ready in 3 s, Wayland
    socket `wayland-1`, `.socket.sock` + `.socket2.sock` present, `hyprctl -j
    version|monitors|workspaces` and `configerrors` succeed; 320×240 monitor;
    1 workspace; real unmodified `wayland-info` enumerates **73** Wayland
    globals; real unmodified `foot 1.29.0-2` (`--app-id=compat-foot`) maps
    (`hyprctl clients`: mapped 1, at 21,21, size 278,198; `hyprctl_clients=1`);
    real `grim 1.5.0-2` succeeds (`grim_exit=0`, PNG 5585 bytes, magic
    `89504e470d0a1a0a`, IHDR `00000140000000f0` = 320×240);
    `hyprctl_configerrors` empty for the minimal Lua config. This is real
    unmodified Hyprland under synthetic guest DRM + software llvmpipe, **not**
    physical GPU/scanout or Omarchy shell execution.
  - **Pikes observation (`compat-court-1798311450` / final `1798311480`):**
    real current authority `pikes session --presenter software --wm`, private
    runtime/home, real `wayland-info` (10 global interfaces, 32 lines), real
    `foot` mapped, `omarchy-adapter --once` JSON: workspace active 1,
    workspaceCount 3, windowsTotal 1 (`appId: compat-foot`), layersMapped 0,
    theme source default. `layer.waybar.mapped=unknown` because waybar was not
    launched in this foundation slice.
  - **Historical D68 differential comparison (`compare.txt`, exact-equality
    era):** 82 rows — 9 MATCH, 71 DIFF, 1 UNKNOWN, 1
    ARCHITECTURAL_DIFFERENCE. Those counts are superseded by the semantic/
    behavioral manifest and fresh D77/D78 observations in §35.1/§35.2 (88 rows,
    13 MATCH, 67 DIFF, 7 UNKNOWN, 1 ARCHITECTURAL_DIFFERENCE). No performance
    claim is made for the reference in this slice.
- **Files:** `lab/compat_court.sh`, `lab/compat_behavior_court.sh`,
  `lab/compat-fixtures/{reference,pikes}-contract-fixture.txt`,
  `lab/compat-requirements/requirements-v3.tsv` (v1/v2 retained as history),
  `lab/hyprland_image.sh`, `lab/hyprland.lock`, `lab/hyprland-packages.lock`,
  `lab/run` (`compat-image`, `compat-court`, `compat-gate`, `compat-behavior`),
  `lab/manifest.env` compat pins (timeouts, guest compat memory 1024M). No
  production Rust source changed; no external Cargo dependency; no Python.
- **Validation:** `doctor-1798311412` PASS; `compat-image` cached/verified;
  self-test PASS; container reference BLOCKED (exit 10/launcher 3); guest RAN
  PASS; pikes PASS; `all` PASS (`compat-court-1798311480`). Rust
  fmt/fmt-fix/clippy/test NOT RUN and justified: no Rust source or test
  changed in this slice; existing authority/courts unchanged. Existing guest
  artifacts unchanged (guest hashes re-verified by this court itself); existing
  guest courts not rerun. Full 100k/bench NOT RUN (hot path unchanged).
- **Honest non-claims / remaining gates:** real pinned Hyprland reference
  executed only in the bounded synthetic QEMU TCG guest (virtio-gpu + llvmpipe
  software rendering, guest-local synthetic seatd, no physical GPU/DRM/KMS/
  scanout, no KVM, no network); container execution remains blocked; actual
  Omarchy shell/plugins/`omarchy-shell` IPC/`Quickshell.Hyprland`/config/
  keybinding/layer fixtures, Xwayland, real supervisor fallback/PAM/seat/
  logind/VT and performance comparison remain **NOT RUN / OPEN**. The
  comparator is a foundation with one reference fixture shape; adding
  workflow fixtures (keybindings/workspaces/layers/config acceptance) must
  extend both observations and the court without faking unsupported rows.
- **Reverse if:** real reference execution is claimed without an executed RAN
  artifact and rendered client evidence; fixture self-test is presented as
  Hyprland evidence; comparison hides DIFF/UNKNOWN rows, treats
  architectural differences as compatibility equality, or compares different
  workloads/backends as equivalent; guest artifacts/binary hashes are not
  verified before boot; or the compat image/layer replaces or mutates the
  primary pinned image/guest locks without a new decision.

### 35.1 Semantic acceptance manifest, report v4, fresh paired-court provenance and fail-closed release gate (D72/D77/D80)

- **Semantic manifest (`compat-requirements/3`):** active tracked TSV at
  `lab/compat-requirements/requirements-v3.tsv` (v1/v2 retained as history
  only), header line `schema=compat-requirements/3`, one explicit line per row:
  `row_id<TAB>category<TAB>required_for_gate<TAB>predicate<TAB>rationale`
  (comments `#` allowed, no header row; rationale non-empty). Closed categories
  are exactly `required_omarchy`, `required_app_interop`, `optional`,
  `intentional_exclusion`, `pikes_advantage`; `required_for_gate=yes` is valid
  only for the two required categories. Predicates are the closed set:
  `exact` (identity required), `version_ge:<min>` (numeric version floor for
  client interoperability; the reference version is not reproduced), and
  `behavioral:<success_outcome>[,<success_outcome>...]` (each behavioral row
  names its explicit allowed **success vocabulary**; observation value is
  `verified:<outcome>[:<mechanism>]`; mechanism is ignored for equivalence, but
  BOTH sides must have outcomes explicitly in that row's success vocabulary AND
  equal outcomes; any failure/timeout/error/blocked/partial/unknown outcome —
  including two sides matching on a failure — never matches; presence-only/
  object-graph/unverified tokens never match; literal `unknown` is UNKNOWN;
  missing evidence fails). Unknown/unsupported predicates in the manifest fail
  validation/gate. Every observed row must be listed explicitly; absent rows
  are `UNCLASSIFIED` and fail the gate; manifest sha256 is recorded in
  `compat-compare/4`. Rows and rationales are grounded in the pinned Omarchy
  Quattro `v4.6.3` target profile and the read-only source audit
  `docs/compatibility-audit.md`; requirement minima are provisional pending
  live client/shell probes. The v3 manifest currently has 88 rows (21
  `required_omarchy`, 32 `required_app_interop`, 28 `optional`, 6
  `intentional_exclusion`, 1 `pikes_advantage`; 53 required_for_gate = 39
  `version_ge`, 9 `behavioral:<allowed>`, 5 `exact`). The nine behavioral rows
  use explicit vocabularies: `behavior.clipboard.transfer:transfer_works`,
  `behavior.focus_grab.interaction:focus_preserved`,
  `behavior.global_shortcuts.workflow:shortcut_executes`,
  `behavior.layer_shell.stock_shell:displayed`,
  `behavior.night_light.color_adjust:color_applied`,
  `behavior.subsurface.composition:commit_sync_works`,
  `config.accepted:accepted`, `ipc.surface:available`,
  `ipc.hyprctl:query_works`. The three Hyprland-specific
  protocols genuinely used by pinned stock Omarchy are `required_omarchy`
  (`hyprland_global_shortcuts_manager_v1`, `hyprland_focus_grab_manager_v1`,
  and provisionally `hyprland_ctm_control_manager_v1` pending live
  `hyprsunset`/shell confirmation); other Hyprland-private protocols remain
  non-gating exclusions with explicit live-audit notes. `recovery.worker_restart`
  remains `pikes_advantage`/ARCHITECTURAL_DIFFERENCE, not equivalence.
- **Report v4 (`compat-compare/4`):** metadata (`reference_role`, `pikes_role`,
  `classification_manifest`, `classification_schema=compat-requirements/3`,
  `manifest_sha256`, `behavioral_court_run_reference=`, `behavioral_court_run_pikes=`),
  one
  `row<TAB>key<TAB>category<TAB>required_for_gate<TAB>predicate<TAB>
  reference_value<TAB>pikes_value<TAB>status` line per union row (sorted by
  key; unclassified rows use predicate `unclassified`), one
  `category<TAB>name<TAB>rows=N<TAB>match=N<TAB>diff=N<TAB>unknown=N<TAB>
  architectural_difference=N<TAB>required_for_gate=N` line for each of the
  five closed categories, an `incompleteness` line with
  `unclassified`, `unclassified_rows`, `missing_required`,
  `missing_required_rows` and structural validity flags, and the raw
  `summary<TAB>rows=...<TAB>match=...<TAB>diff=...<TAB>unknown=...<TAB>
  architectural_difference=...`. Allowed row statuses are `MATCH`, `DIFF`,
  `UNKNOWN`, `ARCHITECTURAL_DIFFERENCE`; status is recomputed from values and
  the manifest predicate. Missing required rows/sides, unclassified rows,
  duplicate ids, empty/malformed/truncated observations, missing metadata/
  role/schema and schema/version/classification-schema/manifest-sha mismatch
  are reported and/or rejected fail-closed; diagnostic `compare`/`all` do not
  fail on required-row DIFF/UNKNOWN/missing.
- **Release compatibility gate (`./lab/run compat-gate`):**
  `compat-gate [--self-test | --reference PATH --pikes PATH
  [--behavioral-evidence PATH]]` runs offline in the bounded primary-image
  container via `lab/compat_court.sh --mode gate` (input copies, optional
  `behavioral-evidence.txt`, and `gate.txt`/`compare.txt` saved under
  `lab/artifacts/compat-gate-*`). Semantics are fail-closed:
  1. Validate observations thoroughly: exact `schema=compat-observation/2`,
     role, non-empty metadata (`observation`/`reference`), at least one row,
     bounded ASCII key/value tokens, no blank/duplicate/malformed/truncated
     lines or duplicate keys; reject empty observations, role/schema mismatch,
     missing sections/keys and unsupported versions.
  2. Validate the manifest and the generated `compat-compare/4` report:
     schema/roles/provenance metadata/classification schema/manifest sha, closed predicate
     validation, allowed categories/statuses, manifest-to-row predicate/
     category/gate-flag consistency, no duplicate rows/category/summary lines,
     consistent raw summary counts, per-category counts and incompleteness
     counts, and status recomputation from values+predicates; reject missing/
     truncated/inconsistent reports and unknown predicates (`validation=FAIL`,
     `reason=validation_failed`/`observation_validation_failed`).
  3. Fail (`status=FAIL`, exit nonzero from launcher) if any manifest
     `required_for_gate=yes` row (`required_omarchy` or
     `required_app_interop`) is `DIFF`, `UNKNOWN`, `missing`, `UNCLASSIFIED`,
     absent, or otherwise non-`MATCH`; behavioral rows additionally require
     explicit per-row allowed success outcomes on both sides (presence-only/
     global/object-graph evidence, unverified mechanism strings or any
     failure/timeout/error outcome fail as `required_behavior_not_proven`/
     `required_behavior_diff`) AND **fresh paired-court provenance** (D80): a
     `compat-behavioral-evidence/1` artifact with matching schema, tracked
     `lab/compat_behavior_court.sh` sha256, manifest sha256, `court_run_id`
     matching both observations' `behavioral_court_run` metadata, bounded fresh
     `court_completed_at` within `PIKES_COMPAT_BEHAVIOR_MAX_AGE_S` (900 s), and a
     PASS row whose outcome and both values exactly match the observations. A
     static structural comparison report alone, missing evidence, stale
     timestamps, script/manifest/run-id mismatch or forged/mismatched row fails
     `required_behavior_provenance_missing`,
     `required_behavior_provenance_stale` or
     `required_behavior_provenance_mismatch`; provenance failure counts as
     behavioral not proven; version rows below floor fail as
     `required_version_below_requirement`; `unknown` is never pass.
  4. `optional`, `intentional_exclusion` and `pikes_advantage` non-matches are
     reported (`non_gating`) but never gate compatibility.
  `gate.txt` (`compat-gate/2`) records validation, manifest/compare schema and
  manifest sha256, `required_total`/`required_match`/`required_failed`/
  `required_missing_value`/`required_exact`/`required_version_ge`/
  `required_behavioral`/`behavioral_proven`/`behavioral_not_proven`/
  `behavioral_provenance_failed`/`behavioral_provenance_evidence`
  (`valid|missing|invalid|forged|stale`)/`behavioral_evidence_run_id`/
  `missing_required_rows`/`unclassified_rows`, per-category non-match counts,
  raw summary, per-category counts, each `failed` required row with predicate,
  status, values and reason (`missing_required_value`, `required_diff`,
  `required_unknown`, `required_version_below_requirement`,
  `required_behavior_not_proven`, `required_behavior_diff`,
  `required_behavior_provenance_missing`, `required_behavior_provenance_stale`,
  `required_behavior_provenance_mismatch`), missing/
  unclassified rows, `status` and `reason`. A missing manifest or zero
  `required_for_gate` rows also fails (no vacuous pass).
- **Gate self-test (`./lab/run compat-gate --self-test`, D72/D77/D80):** fixture-only
  matrix built from the tracked manifest, explicitly labeled
  `scope=harness-contract-only real_hyprland_execution=no` (**not** Hyprland
  or Pikes execution evidence): pass fixture (all predicates satisfied,
  version floor at/above min, behavioral mechanism-different allowed success
  match, fresh matching paired-court evidence) -> PASS; `req_version_match`
  (reference higher, Pikes at floor) -> PASS vs `req_version_incompatible`
  (Pikes below floor) -> FAIL; `req_behavior_match` and `req_config_equiv`
  (mechanism-different allowed success) -> PASS vs
  `req_behavior_presence_only`, `req_behavior_diff`, `req_config_diff`,
  `req_behavior_both_timeout`, `req_behavior_both_error`,
  `req_behavior_both_fail` -> FAIL (matching non-success outcomes never pass);
  required DIFF/UNKNOWN/missing one/both sides -> FAIL;
  empty/malformed/schema-mismatch/duplicate-key/missing-role/truncated
  observations -> FAIL; optional/intentional_exclusion/pikes_advantage
  non-matches -> PASS; unclassified observed row -> FAIL; unknown predicate in
  manifest -> FAIL (`manifest_invalid_predicate`); inconsistent/truncated
  compare reports rejected by `gate_evaluate`; provenance matrix:
  `provenance_missing` (no evidence), `provenance_stale` (old timestamps),
  `provenance_forged_script`, `provenance_forged_row`,
  `provenance_runid_mismatch`, `provenance_static_observation` (no run-id
  metadata) and `provenance_static_report` (structural pass report alone) all
  FAIL; fresh matching paired-court evidence PASS. Results are written to
  `gate-self-test/results.txt` with per-case expect/result/status/reason.
- **Fresh D80 evidence:** `doctor-1798324467` PASS; `sh -n` inside lab PASS;
  `compat-court --mode self-test` PASS (`compat-court-1798324426`,
  harness-contract only); `compat-gate --self-test` PASS
  (`compat-gate-1798324426`, 33 cases incl. explicit success vocabularies,
  matching timeout/error/fail FAIL, mechanism-different success PASS,
  provenance missing/stale/forged/static FAIL and fresh evidence PASS;
  harness-contract only); `compat-court --mode all` PASS
  (`compat-court-1798324429`, container peak 1,461,104,640 B, `oom_kill=0`):
  self-test PASS, container BLOCKED (exit 134), guest real pinned Hyprland
  0.57.2 RAN (73 globals, foot mapped, grim 5585 B PNG 320×240) **and** real
  in-guest supervisor fallback-role Hyprland verification
  `fallback_hyprland_env_verified=yes` (fallback supervisor exit 0,
  `admission=pre_admission`, `session_begun=0`, `fallback_used=1`,
  `startup_fallback_proof=pre_admission_unreleased`, `env_policy=production`,
  `retirement_check=proven`, `cleanup_retirement=proven`; forbidden fallback
  env count 0 for `WAYLAND_`/`HYPRLAND_`/`PIKES_`/`DISPLAY`/`XAUTHORITY`;
  `XDG_RUNTIME_DIR=/tmp/run`; Hyprland ready, socket `wayland-1`, `hyprctl`
  ok, real `foot` mapped, `grim` PNG 5408 B), Pikes observation PASS,
  comparison 88 rows = 13 MATCH / 67 DIFF / 7 UNKNOWN / 1
  ARCHITECTURAL_DIFFERENCE; per-category unchanged: `required_omarchy` 21
  rows (3 match, 13 diff, 5 unknown, gate 21), `required_app_interop` 32 rows
  (10 match, 20 diff, 2 unknown, gate 32), `optional` 28 diff,
  `intentional_exclusion` 6 diff, `pikes_advantage` 1 architectural
  difference; `compat-behavior` OPEN (`compat-behavior-1798324427`, 9 open,
  0 pass, source audit lines + honest OPEN `behavioral-evidence.txt` recorded).
  Fresh real gate (`compat-gate-1798324464`) **FAIL** honestly:
  `required_total=53`, `required_match=13`, `required_failed=40`
  (`29 missing_required_value`, `3 required_behavior_not_proven`,
  `7 required_unknown`, `1 required_diff`), required predicate totals exact 5 /
  version_ge 39 / behavioral 9, `behavioral_proven=0`/
  `behavioral_not_proven=9`/`behavioral_provenance_failed=0`,
  `behavioral_provenance_evidence=missing`, `missing_required_rows=0`,
  `unclassified_rows=0`, non-gating `optional_nonmatch=28`/
  `intentional_exclusion_nonmatch=6`/`pikes_advantage_nonmatch=1`. No
  requirement was weakened to force a pass.
- **Files (D72/D77/D78/D80):**
  `lab/compat-requirements/requirements-v3.tsv` (v2 retained as history),
  `lab/compat_court.sh` (manifest v3 predicates, observation v2, report v4,
  evidence provenance, gate v2, self-tests), `lab/compat_behavior_court.sh`
  (honest `compat-behavioral-evidence/1`), `lab/run`
  (`compat-gate`/`--behavioral-evidence`), `lab/manifest.env`
  (`PIKES_COMPAT_GATE_TIMEOUT=300`,
  `PIKES_COMPAT_BEHAVIOR_MAX_AGE_S=900`), docs. **Reverse if:**
  required rows are downgraded to optional/intentional_exclusion merely to
  pass; unclassified rows are ignored/defaulted; presence-only/object-graph
  evidence or matching failure/timeout outcomes are accepted for a required
  behavioral row; behavioral success is accepted without fresh matching paired
  court provenance; version floors are silently replaced by exact reference
  equality or downgraded to force a pass; the gate accepts
  empty/incomplete/truncated/schema-mismatch observations, unknown predicates or
  `UNKNOWN`/missing values as pass; diagnostic `compare/all` is confused with
  the release gate; or harness-contract self-test fixtures are presented as
  real Hyprland/Omarchy evidence.

### 35.2 Executable behavioral court contracts (`compat-behavior`, D78)

- **Contracts (closed behavioral evidence keys):** required behavioral rows in
  `compat-requirements/3` are `behavior.clipboard.transfer`,
  `behavior.subsurface.composition`, `behavior.global_shortcuts.workflow`,
  `behavior.focus_grab.interaction`, `behavior.night_light.color_adjust`,
  `behavior.layer_shell.stock_shell`, plus the semantic behavior rows
  `config.accepted`, `ipc.surface` and `ipc.hyprctl`. Acceptance evidence is
  `verified:<outcome>[:<mechanism>]` in the differential observation with the
  row's explicit success vocabulary; different implementation mechanisms are
  allowed (e.g. config acceptance via Hyprland Lua vs Pikes translation with
  the same `accepted` outcome matches), while presence-only/global/object-graph
  tokens or failure/timeout/error outcomes never match. Release evidence must
  also be a fresh `compat-behavioral-evidence/1` paired-court artifact matching
  the manifest/script hashes, run id and both observation values. The contract
  definitions and audit evidence live in `lab/compat_behavior_court.sh` and
  `docs/compatibility-audit.md`.
- **Executable court (`./lab/run compat-behavior`):** runs offline in the
  bounded primary-image container, reads the pinned sparse Omarchy fixture
  read-only, records observed source lines/tool availability and emits one
  `court<TAB>row<TAB>status=...` line per required behavioral row. It returns
  PASS only when every required behavioral row has an executed end-to-end
  proof; currently all 9 courts are honestly **OPEN** (`compat-behavior-1798420084`,
  exit 3, emits honest OPEN `behavioral-evidence.txt`): the pinned image now
  ships `wl-clipboard 1:2.3.0-1` (`wl-paste=yes`, `wl-copy=yes`) and Pikes' §40
  selection mediation is exercised with those real utilities in isolated
  sessions (container + guest court), but the stock Omarchy clipboard
  plugin/watcher/Quickshell shell is not executed end to end and `hyprsunset`
  remains absent; Pikes does not
  implement global shortcuts/focus-grab/night-light behavior, the stock
  Omarchy shell layer path, validated config translation or Hyprland IPC
  semantics, and other required behavior rows remain unproven end to end.
  Real `waybar` Pikes layer-shell evidence is separate subset evidence
  (`./lab/run layer-court` 2/2) and is **not** stock Omarchy shell behavior.
  No installs, no authority/Hyprland core expansion and no fake PASS.
- **Honest non-claims:** the behavioral court script defines and audits
  contracts; it does not prove end-to-end behavior for most capabilities yet.
  Presence of a protocol global, object graph or installed helper is never a
  PASS. Live unmodified Omarchy shell/plugin/config/IPC execution, real
  `hyprsunset`/CTM behavior, clipboard utilities and per-client protocol
  version probes remain **NOT RUN / OPEN**.

## 36. Bounded statistical control-plane performance court (`./lab/run perf-court`, D73)

- **Purpose and scope:** retain the outer catastrophic interference ceilings
  (`tests/bench.rs::control_plane_interference_bound`, §34) and add repeated,
  statistically meaningful paired measurements with tighter regression targets
  for sustained control-plane activity against the same session that presents
  frames and dispatches input. The court is offline, release-profile, bounded
  (`PIKES_PERF_COURT_TIMEOUT=600`), runs inside the existing bounded Docker
  lab via `./lab/run perf-court`, writes artifacts under
  `lab/artifacts/perf-court-*`, adds no dependency and uses no Python. It is a
  lab release regression gate for the software-headless SHM/arena path in the
  bounded container — **not** a real-time, hardware, physical-GPU or production
  SLO guarantee. `./lab/run budget` invokes the same court so the permanent
  budget gate fails on target breach.
- **Workload and patterns:** one `--wm` authority + software presentation
  worker on the arena transport with a real Wayland SHM client committing
  deterministic unique 320×240 solid frames and synthetic-key press/release
  dispatch via the lab-hooks ctl path. Five control-load patterns run five
  interleaved paired trials each (trial order alternates baseline-first /
  concurrent-first per pattern+trial; 100 frames and 100 input samples per
  phase): `single_reader` (1 mixed reader), `multi_reader` (4 mixed readers),
  `large_response` (3 readers cycling `capabilities`, inspect
  scene/resources/recovery, events; measured max response 29,647 B ≈ 96% of
  the 30 KiB capabilities bound and 90% of the 32 KiB global cap),
  `many_connections` (6 large-response readers near the 8-slot cap) and
  `connection_churn` (one legitimate mixed reader plus noise holding
  partial/idle connections and issuing garbage/oversized/truncated commands).
  Reader/noise threads are separate driver threads using the public bounded
  `pikes::ctl` client (one bounded request per connection); a legitimate
  request error is a transport failure or non-canonical envelope. Bounded
  `validate` dry-run requests are included; mutation writes remain covered by
  §34/courts and are not mixed into the frame oracle so layout state stays
  deterministic.
- **Metrics:** frame latency is commit start → independent observer reads a
  checksummed published output header whose pixels equal the independently
  predicted solid frame (includes Wayland commit, snapshot/IPC, worker
  composition/output, callback/release waits and pixel verification); input
  dispatch latency is synthetic-key ctl round-trip → real client key event;
  control latency/throughput/errors/response bytes are measured per reader;
  authority+worker CPU (per-task `schedstat` ns with `/proc` ticks fallback),
  context switches and driver CPU are recorded. Reports include per-trial and
  aggregated pooled p50/p95/p99/max plus per-trial mean/sd/min/max spreads,
  response bytes, noise attempts and invariant lines.
- **Tighter regression targets (`PERF_COURT_*` in `lab/budgets.env`):**
  pooled and worst-trial concurrent frame p50 delta ≤ 1 ms; frame p99 delta
  ≤ 2 ms; concurrent frame p99 absolute ≤ 5 ms; concurrent input p99 ≤ 2 ms;
  control p99 ≤ 2 ms and zero legitimate reader errors; minimum concurrent
  throughput ≥ 1,000 frames/s and ≥ 5,000 control requests/s. Outer ceilings
  remain `5×baseline + 50 ms` (frame) and `250 ms` (input). Targets were
  derived from repeated runs, not one sample: fresh five-run validation
  `perf-court-1798317565/1798317568/1798317569/1798317571/1798317572` passed
  with worst observed frame p50 delta 227.5 µs (4.4× margin), frame p99 delta
  595.8 µs (3.4×), pooled/worst-trial frame p99 621.7/727.9 µs (8.0×/6.9×),
  input p99 607.0/694.7 µs (3.3×/2.9×), control p99 679.7/740.5 µs
  (2.9×/2.7×), zero errors, min 2,792.7 frames/s (2.8×) and 24,826.2 control
  requests/s (5.0×). Invariants asserted after every run: worker PID
  unchanged, one accepted/active client connection, zero rejected/stale/
  duplicate commits, `control_pending=0` (slots drained), FD growth ≤ 8.
- **Fairness investigation (D35 unchanged, no production fix):** sustained
  control reads up to six concurrent large-response readers (near slot
  capacity) and partial/idle connection noise did not starve frame
  presentation or input dispatch; the tail remained sub-millisecond and zero
  legitimate requests failed. D35 per-iteration budgets (`MAX_CONTROL_CONNECTIONS=8`,
  4 accepts/4 serviced connections per iteration round-robin, 4 read calls/
  connection, 16 KiB writes/iteration, 2 reaps/iteration, 1 s idle / 5 s
  lifetime) and event-loop ordering were therefore left unchanged rather than
  applying a speculative service-cap/write-budget reduction. Idle deadline
  reaping and post-reap service remain covered by
  `tests/input.rs::control_plane_churn_is_bounded_and_idle_slots_are_reaped`;
  responses are bounded ≤ 32 KiB so they fit the socket buffer and slow-reader
  write blocking remains bounded by the per-iteration write budget; partial
  lines can hold slots only until the D35 idle/lifetime deadlines (documented
  D35 risk). Fairness results under pathological/asymmetric load are lab
  software-headless evidence, not a real-time or hostile-input security claim.
- **Fresh evidence and references:** full commands, per-trial/aggregate tables,
  5-run spreads and fairness data are in `docs/evidence.md` (D73 record) and
  `docs/architecture-budget.md`; decisions/rationale/reverse conditions in
  `docs/decisions.md` D73. **Reverse if:** any tighter target is relaxed
  without repeated measurement evidence; interference exceeds the tighter
  targets or external ceilings; legitimate control errors occur under the
  defined patterns; worker/connection/slot/FD invariants break; the court
  becomes flaky or hides errors/noise; the outer safety ceilings are removed;
  or a production fairness change alters D35 budgets/semantics without updated
  contract, ablation and court evidence.

## 37. External real-Lua compatibility adapter vertical slice (`./lab/run lua-adapter-court`, D82/D83/D84/D90/D95)

- **Scope and ownership boundary:** the compatibility adapter is a **separate
  process and binary** (`pikes-compat-lua`, source under
  `src/bin/pikes-compat-lua.rs` + `src/compat_adapter/{protocol.rs,hl_shim.lua}`)
  outside the trusted authority budget. It runs the pinned system **Lua 5.5.1**
  interpreter (package `lua 5.5.1-1`, also Hyprland 0.57.2's dependency; no Lua
  5.4 compatibility claim) over unmodified pinned Omarchy Hyprland Lua config
  through a bounded recording shim. The authority binary links no Lua runtime
  and `Cargo.lock` contains no Lua interpreter crate; the authority never
  evaluates Lua or stores command strings. It owns only validated binding
  records, last-known-good config binding state, native shortcut execution and
  bounded async dispatch events. External commands are executed only by the
  adapter process. Pikes does not reimplement a subset of Lua; it implements
  only the measured required subset of Hyprland's `hl.*` API (D82).
- **Measured required Lua API inventory (`lab/lua_audit.sh`, fresh artifact
  `shell-1798353369`, D90/D95):** unmodified `config/hypr/hyprland.lua` copied
  byte-identically to a private `HOME` (9 files, 9,383 bytes, identical content
  hash) evaluates under real Lua 5.5.1 in both modes: discovery/audit
  `load_status=ok`, `records=618`, 252 `hl.bind` calls, 2 load-time `io.popen`
  hardware probes denied without execution; trusted `trusted_load_status=ok`,
  `trusted_records=624`, 252 bind calls, 4 bounded `io.popen` probes executed
  (`omarchy-hw-aarch64-apple`, `omarchy-hw-nvidia`, `omarchy-hw-nvidia-display`,
  `omarchy-hw-nvidia-gsp`). Static source surface: 30 distinct
  `hl.*` function/table names and 39 `hl.*` tokens (including `hl.dsp.*`
  namespaces). 15 top-level `hl.*` names are triggered at load (`bind` 252,
  `window_rule` 76, `on` 23, `animation` 18, `env` 15, `layer_rule` 7,
  `gesture` 7, `config` 5, `curve` 5, `get_config` 3, `get_windows` 2,
  `monitor`/`workspace_rule`/`get_workspace`/`get_active_monitor` 1 each) plus
  `hl.dsp.*` descriptors (`exec_cmd` 95, `global` 51, `focus` 11, `group.*`
  12, `window.*` 34, `workspace.toggle_special` 2, `layout` 1). 15 static
  names are callback/conditional-only and not executed at load (`dispatch`,
  `exec_cmd`, `timer`, `unbind`, `device`, `plugin.*`, `get_active_window`,
  `get_active_workspace`, `get_monitors`, `get_monitor`,
  `get_workspace_windows`, `get_workspaces`,
  `exec_scheduled_prop_refresh_immediately`). 23 `hl.on` calls register 16
  distinct events; they are recorded and never executed (autostart is never
  replayed). Static source counts: `os.execute` 3, `io.popen` 3, `os.remove`
  2, `io.open` 23 occurrences (3 `os.execute` calls are callback-only and not
  run at load). Shim side-effect policy: in discovery/audit mode `io.popen`
  returns nil without executing (2 load-time probes denied); in trusted live
  config mode read-mode `io.popen` executes within bounded timeout/output-cap/
  process-group controls; both modes deny `os.execute`, write-mode `io.open`,
  write-mode `io.popen` and `os.remove`; 36 read `io.open` calls, 0 write
  attempts. Baseline binds
  classify as **44 native** (D88 adds directional focus/swap, close, float,
  fullscreen and workspace slots 1..10), **96 exec** and **112 unsupported**;
  after adapter key/option validation the installed set is **102 records = 44
  native + 58 aliases** and **150 binds explicitly skipped** (`option_unsupported:27`,
  `keys_unsupported:11`, `global:51`, `dispatch:31`, `callback_expression:8`,
  `callback_lua:7`, `focus_workspace:5`, `window_move:5`, `focus_monitor:2`,
  `window_move_workspace:2`, `window_fullscreen:1`; counts in artifact).
  Unsupported kinds are counted/reported, never silently coerced. This is an
  honest bounded config load + keybinding subset, not full Omarchy config
  semantics.
- **Shim/recording contract:** `hl_shim.lua` supplies the measured `hl.*` API
  subset, records declarative registrations/callbacks as a bounded line
  protocol (≤512 KiB, ≤3072 lines, ≤1024 raw binds, bounded field lengths),
  returns permissive dispatch/keybind objects for unmodified config, and
  converts an oversized/errored run into explicit `status=error`/`overflow`.
  `PIKES_LUA_CONFIG_MODE=trusted|discovery` (default `discovery`) separates
  audit from trusted live config: trusted read-mode `io.popen(cmd[, "r"])`
  requires a non-empty command ≤4096 bytes and runs a bounded completion-status
  wrapper (D95): the command runs under
  `timeout --foreground -s TERM -k 0.2 <PIKES_LUA_POPEN_TIMEOUT_MS> sh -c <quoted
  cmd>` inside the adapter pipeline; its exact shell exit status is written to
  a private per-call status file under `PIKES_LUA_WORK_DIR` (private
  `mktemp -d`, trap cleanup) rather than relying on a pipe-tail helper. Output
  is bounded to `<PIKES_LUA_POPEN_MAX_BYTES>` bytes (`head -c`) while the
  remainder is drained to `/dev/null`, so exceeding the cap truncates output
  without changing completion status. `handle:close()` returns the real
  completion result: `true,"exit",0` for success, `nil,"exit",N` for a nonzero
  command status (including timeout exit 124 or 137), and `nil,"signal",N`
  when the shell reports a signal completion (`128 < code < 193` is re-raised
  as signal `code-128`). Timeout is adapter-supplied `min(lua_timeout,1000)` ms
  (env clamp 100–30000), output cap default 65,536 bytes (clamp 64–524288),
  write modes/invalid commands denied and counted; discovery mode denies
  without spawning. The adapter spawns Lua in its own process group and kills
  the whole group on Lua exit/timeout/failure so bounded popen descendants
  cannot outlive evaluation (process-group cleanup, bounded temp/status
  files); the authority is never involved and a hung subprocess affects only
  its own bounded adapter load.
  Adapter protocol pin rejects any script output not from `Lua 5.5`.
  **Installed-binding ceiling:** `MAX_BINDINGS = 1024` in both the adapter
  protocol and authority table. The 512-byte adapter IPC line cap still holds
  every valid line: the largest valid record line is an alias record with a
  64-byte alias (`rec <mods> <keycode> alias <64B>`), bounded by 84 bytes
  including newline; a full 1024-alias transaction is bounded (≲86 KiB wire,
  measured generated 1024-record fixture 28,204 B). Header/end lines are
  smaller. Oversized raw lines (>512 B without newline) close the connection
  and never commit a partial table.
- **External adapter architecture:**
  - CLI: `pikes-compat-lua --runtime-dir DIR --config PATH [--home DIR]
    [--omarchy-path PATH] [--lua PATH] [--log PATH] [--work-dir DIR]
    [--lua-timeout-ms N] [--config-mode trusted|discovery] [--version]
    (config mode default `trusted`; discovery is the audit mode). It preserves
    user config/home/env (`HOME`, `XDG_CONFIG_HOME`, `XDG_STATE_HOME`,
    `XDG_RUNTIME_DIR`, `XDG_CURRENT_DESKTOP`, `OMARCHY_PATH`, `PATH`, `SHELL`)
    and runs no network operations. Its private work directory holds the
    generated shim and bounded Lua result file; config file size is capped at
    512 KiB before spawning Lua; Lua evaluation is bounded by timeout (default
    3 s, 200 ms–30 s clamp), spawned in its own process group, and the whole
    group is killed on expiry/failure/exit; stdout/stderr are discarded. Logs
    include `lua_loaded ... mode= io_popen= io_popen_denied=` and `install_ok
    ... defaults=`.
  - Validation/translation: chord parser requires at least one known modifier
    (`SHIFT`/`CTRL`/`ALT`/`SUPER`) and a key token in the authority's input
    keycode range (`code:N` maps XKB keycode N to evdev N−8; accepted evdev
    keycodes are `1..=0x3ff`, matching `MAX_KEYCODE` and making a 1024-chord
    table representable; letters/digits/basic punctuation/Return/Escape/Tab/
    BackSpace/Space/arrows plus Delete/Insert/Home/End/PgUp/PgDn/Print/Pause/
    Menu/NumLock/ScrollLock/F1..F12, keypad and common media/brightness/touchpad/
    XF86 tokens). Actions are the closed enum `focus_prev`, `focus_next`,
    `focus_left|right|up|down`, `swap_prev`, `swap_next`,
    `swap_left|right|up|down`, `close`, `float`, `fullscreen`, `toggle_split`,
    `previous_workspace`, `workspace_rel:-9..-1|1..9`,
    `workspace:0..9`, `move_workspace:0..9` (no-follow),
    `move_workspace_follow:0..9` (follow) or an opaque adapter alias token
    `[A-Za-z0-9_.-]{1,64}`; these wire tokens map onto the shared authority
    `WmCommand` reducer. Alias tokens are
    generation-bound and never reused: the adapter creates one process nonce
    (bounded `/dev/urandom` bytes, time+pid fallback), reserves a never-reused
    monotonic transaction token per install attempt, and emits aliases as
    `c<nonce>-<token>-<index>`. External commands are bounded (≤1024 bytes, no
    control chars) and stay only in the adapter's alias map. Records are capped
    at 1024 (hard ceiling); duplicate chords within one Lua load resolve
    last-wins in the adapter and are counted (duplicate chords in one authority
    transaction are rejected, see below); structural errors
    (oversized/error/overflow/>1024 bindings/invalid shim line) fail the whole
    config and retain the last-known-good adapter alias map + authority table.
  - Control/reload: stdin lines `reload` (re-evaluate config, validate,
    atomically install; on any Lua/adapter/authority error log explicit
    `reload_error` and keep old aliases/bindings), `status`, `quit`. Each
    transaction is acknowledged with an echoed token: protocol v2 authority
    replies `ok install token=<t> gen=<g> records=<r> native=<n> aliases=<a>
    defaults=<0|1>` or `err install token=<t> reason=<label>`; the adapter
    swaps its alias map only after a matching token/generation/count
    acknowledgement and rejects an inconsistent acknowledgement while a
    configured table is active (`defaults=1`). A validated installation
    atomically REPLACES the authority default shortcut table (only configured
    chords consumed; unbound chords pass through); a rejected/malformed/
    looping/oversized reload or adapter loss keeps the last-known-good
    configured table and never re-enables defaults. In trusted live config
    mode bounded read `io.popen` hardware probes may execute during config
    evaluation; declarative binds still install, while `os.execute`, write
    popen/io.open and `os.remove` remain denied. In discovery/audit mode
    `io.popen` never executes. Renderer/worker replacement never re-evaluates
    config, restarts the adapter, or replays load-time side effects/autostart.
  - **Alias/transaction uncertainty policy (fail closed):** the adapter marks
    installation uncertain as soon as a transaction is sent and keeps it
    uncertain across lost acknowledgements, timeouts, mismatched/stale tokens,
    malformed/inconsistent acknowledgements and a prior ambiguous transaction.
    While uncertain every external alias dispatch is dropped with explicit
    `event dispatch_dropped reason=uncertain_generation alias=...`; it is never
    mapped to an old or new command. Native authority bindings are unaffected
    (they execute in Rust). A matching rejection response clears uncertainty
    and keeps the previously acknowledged alias map only when no earlier
    transaction was ambiguous (the authority kept its previous table); an
    error for a later transaction after an ambiguous prior transaction stays
    uncertain. A matching success commits the new generation/map; late,
    mismatched or duplicate acknowledgements are ignored and counted
    (`install_response_stale`, `install_response_duplicate`, bounded counters).
    One pending alias view is retained (bounded ≤1024 aliases) so a delayed
    matching acknowledgement can resolve safely; old aliases can never resolve
    to a reloaded command because nonce+token+index aliases are never reused.
  - External dispatch: authority sends `dispatch <alias>` asynchronously on
    the same bounded socket; adapter looks up the alias only when installation
    status is certain (unknown/uncertain aliases are dropped with explicit
    `event dispatch_dropped reason=...`), reaps finished children, enforces ≤16
    live children, and spawns `sh -c <command>` with stdin/stdout/stderr null
    and `process_group(0)`. A dead/absent adapter or full bounded write buffer
    causes the authority to drop and count the event (no blocking, no retry
    storm); existing windows and native bindings continue. Renderer/worker
    replacement never restarts the adapter and never replays autostart or
    external commands.
- **Authority native binding table (`src/core/bindings.rs`, D83/D85):** pure,
  no-unsafe, `#![deny(unsafe_code)]` table with ≤1024 `BindingRecord { keycode,
  modifiers, action }`; modifiers restricted to `SHIFT|CONTROL|ALT|SUPER`
  (nonzero), keycodes validated against the `1..=MAX_KEYCODE` (0x3ff)
  input keycode range; workspace native actions <10 (slots 0..9); alias
  tokens validated. Installed records are sorted at install by a precomputed
  packed chord key `((modifiers & mask) << 10) | keycode` (10 low bits keep
  higher keycodes from colliding with modifiers); lookup is a binary search over the
  sorted array (no linear scan, no allocation per lookup beyond the bounded
  ≤64-byte alias clone for alias actions). Table replacement is binary and
  atomic: before the first successful configured install the hardcoded
  defaults (`Alt+h/l/1..9/0`, `Alt+arrows`, `Alt+q/f/Return`) are active; once
  any validated configured table is installed it REPLACES defaults entirely
  (only configured chords are consumed, unbound chords pass through to the
  focused client); failed/rejected installs and adapter loss retain the
  last-known-good configured table (no defaults re-enabled and no clear/removal
  protocol exists in this slice). Duplicate chords inside one installation
  are rejected; invalid installs increment rejection counters and leave the
  previous records/generation intact. `match_action` rejects unsupported
  keycodes, ignores unsupported modifier bits (e.g. CapsLock/NumLock), masks
  to the allowed mask. Native configured actions run directly in
  `SessionState::adapter_match_and_dispatch` before any default matching (no
  Lua/IPC round trip, no adapter dependency) and preserve D34 physical input/
  consumed-key state, D42 WM transaction/layout generation semantics and the
  existing fixed shortcuts when no configured table is active. Lock
  isolation: configured bindings and alias dispatch are only matched on the
  `--wm` unlocked input path and additionally guard `core.lock_active()`;
  while locked keys route to the lock surface unchanged and no binding is
  consumed/dispatched.
- **Authority private adapter IPC (`src/session/adapter_ipc.rs`, D85/D86):**
  binds `<runtime>/adapter.sock` mode 0600 inside the 0700 runtime dir, checks
  peer `uid == getuid`, accepts one active nonblocking connection (replacing a
  stale one is bounded/reported), 512-byte line cap, 8 KiB bounded write
  buffer, at most 16 complete lines serviced per event-loop iteration. Each
  loop iteration performs one bounded nonblocking service pass; if complete
  lines remain buffered after the 16-line batch (e.g. after the kernel socket
  was already drained), `has_pending_lines()` makes `next_timeout` return zero
  so the next poll iteration services the next bounded batch without waiting
  for new socket readiness; incomplete lines wait normally for more data. No
  busy spin (zero-timeout only while a complete buffered line exists), no
  blocking, and other events are dispatched between batches. Protocol:
  `hello 5` → `ok hello` (v3/v4 rejected; protocol v5 adds D206 staged
  reload/activate/active handshake and includes D195 bounded
  closed `action universal_paste <alias>` install record and optional
  `action=0|1` ack field, §96, and D196 optional staged `cfg window.rules <n>`
  (0..512, parsed outside the ≤16 WmConfig `cfg` entries and never mutating
  `WmConfig`) plus closed bounded `policy?`/`policy` pre-map lines, §97; an
  adapter that omits `cfg window.rules` keeps v4 compatibility and maps
  default without policy queries); `install <token> <count>` then `<count>`
  `rec <mods> <keycode> native <token>|alias <alias>` lines plus optional
  `cfg <key> <value>` lines (≤16; closed keys `general.layout` only
  `dwindle`, `general.gaps_in`/`general.gaps_out` ≤100,
  `general.border_size` ≤20, `general.col.active_border` /
  `general.col.active_border.colors.1` and `general.col.inactive_border`
  `rgb(...)`/`rgba(...)` 6 hex digits, printable ASCII values ≤256 bytes),
  then `end <token>`; a full install binding table and config is parsed and
  validated atomically at `end` (`BindingTable::check` plus closed config
  parse), then staged as the one pending ready install. The authority admits
  a changed WM config through the same WM/scene transaction admission before
  committing the binding table and responding (D107): exactly one
  token-echoing `ok install token=.. gen=.. records=.. native=.. aliases=..
  defaults=0` (or status `defaults=1` only before/without an installed table)
  only when scene and bindings commit together, otherwise `err install
  token=.. reason=..` (`locked`, `deferred`, `state_rejected`, or a closed
  validation reason) with neither bindings nor config changed. A binding-only
  install (unchanged config) touches no scene. Pending installs are bounded
  to one; a change is rejected `deferred` while another WM target is pending
  or the scene admission is in-flight full, and `locked` while lock state or
  an override scene is active; the admission attempt's pending target is
  rolled back so no config-only target survives. A successful configured
  install records journal `binding_table` (`installed|replaced`, generation,
  records, defaults_active) and a rejected one records `rejected` while
  retaining the previous table. Status reports `bindings_mode=default|
  configured`, `bindings_defaults_active=0|1`, `bindings_generation`,
  `bindings_records`, `wm_layout_policy`, `wm_gaps_in`, `wm_gaps_out`,
  `wm_border_size`, `wm_col_active_border`, `wm_col_inactive_border` and
  existing counters. Malformed,
  incomplete or inconsistent transactions reject the ENTIRE transaction and
  retain the last-known-good table and WM config: bad header/unknown token, nested install
  (truncated previous), unexpected line in the middle, missing end/disconnect
  or extra out-of-transaction end, token mismatch, short/over record count,
  invalid record/action/modifier/keycode/alias/workspace, duplicate chord,
  invalid/unknown/out-of-range config key/value (`invalid_config`,
  `unsupported_layout`), oversize count (>1024) and oversized raw line/connection drop. Individual
  unsupported Lua declarations are skipped/reported by the adapter before
  installation; they are never malformed authority transactions. `dispatch
  <alias>` events queue into the bounded buffer; missing connection/full
  buffer increments `adapter_dispatch_dropped`; no input path ever reads from
  or waits on the adapter. Status reports `adapter_*` and `bindings_*`
  counters/generation/last error for courts without changing the frozen
  six-operation control plane or diagnose schema.
- **Trust boundary vs native typed Pikes AI API:** user Omarchy/Hyprland Lua is
  a separate trusted-config path owned by the external adapter and may dispatch
  configured external commands when a binding fires; its arbitrary external
  side effects are not transactional. In trusted live-config mode the external
  adapter may also run bounded read-mode `io.popen` probes during config
  evaluation (timeout, output cap, process-group cleanup); discovery/audit
  mode never executes them, and `os.execute`/write popen/write io.open/
  `os.remove` remain denied in both modes. A hung subprocess cannot affect the
  authority (adapter-only bounded evaluation and existing config timeout/atomic
  last-known-good), and renderer recovery never replays config side effects or
  autostart. Agents/automation use the native typed Pikes control API (frozen
  six operations), never generated Lua. The authority
  exposes no Lua evaluation, shell/command strings, arbitrary dispatch,
  pixels/keystrokes/clipboard/credentials, and no new AI operation is added;
  Lua runtime is never linked into the authority and is not required for frame
  processing/recovery.
- **Court and default tests:** `./lab/run lua-adapter-court`
  (`tests/lua_adapter_court.rs`, feature `lock-fixture,lab-hooks`, ignored in
  default suite, timeout 600 s, artifacts
  `lab/artifacts/lua-adapter-court-*`; fresh `lua-adapter-court-1798385730`
  PASS 1/1, 102 records = 44 native/58 aliases/150 skips, pinned config
  style installed `gaps_in=5 gaps_out=10 border_size=2 active=33ccff
  inactive=595959`)
  covers: byte-identical unmodified pinned config copy + real Lua 5.5.1
  execution/record counts + atomic install; `SUPER+RETURN` → adapter alias →
  real unmodified foot window dwindle-tiled + typing; configured native
  workspace/focus/swap/move/float/fullscreen/close shortcuts executed directly
  in Rust with zero adapter dispatches; configured binding table replaces
  defaults (defaults disabled, unbound default chord passes through to focused
  real foot); trusted live-config `io.popen` completion matrix (D95): exact
  output, 65,536-byte output cap with remainder drained and status preserved,
  exit 0 `true,"exit",0`, nonzero exit 7 `nil,"exit",7`, signal 15 via
  `kill -TERM $$` `nil,"signal",15`, hung `sleep` subprocess killed bounded by
  timeout with explicit status and no authority impact, no replay after worker
  restart; discovery/audit-mode `io.popen` denied without execution and
  write-mode popen denied; explicit follow and no-follow move
  behavior; worker SIGKILL idle + active restore-pause preservation with no
  autostart/terminal replay; lock isolation + lock-surface key routing; adapter
  SIGKILL keeps existing window typing/native bindings and alias drop bounded
  (adapter drop 4,190 µs, native focus control 101 µs) with explicit counters;
  adapter restart gen 2 reinstall restores external dispatch; valid reload gen
  3 replaces records atomically; malformed Lua/infinite loop timeout/oversized
  config all log explicit errors and retain last-known-good; pinned config
  restored gen 5; authority FD/RSS and adapter RSS/FD bounded checks. Default-
  suite `tests/compat_lua_adapter.rs` (16 tests) covers
  protocol parsing/translation/bounds/response strictness (including
  `cfgval` parsing/rejection and `cfg` transaction emission), authority socket
  validation/last-known-good/conflict/bounds/action dispatch/drop/restart,
  D103–D105 atomic WM config install/reject/style pixel oracle (active/inactive
  border + gap background, fullscreen border/gap suppression, worker recovery)
  and xdg-shell tiled configure-state assertions, plus
  lock/input binding isolation without real Lua; it also covers **fragmented
  installs at 127/128/129/251/1024 bindings** split across reads/service calls
  with all lines processed and no timeout, the 1024-binding input dispatch
  latency sample, a **malformed/truncated/mismatched/duplicate/nested/unknown/
  invalid-record transaction matrix** retaining last-known-good, a pure
  generation-bound alias/ack state-machine matrix (lost/delayed/mismatched/
  duplicate/inconsistent/prior-ambiguous) and a deterministic real-adapter
  process regression with a fake authority socket and shim-output fixture
  (lost ack, mismatched/delayed old ack, fail-closed dispatch drop, recovered
  matching ack, old-alias unknown after reload, duplicate ack ignored,
  rejected reload retaining the previous map), plus D90
  `configured_binding_table_replaces_defaults_atomically_and_unbound_chords_pass_through`
  and `native_move_follow_payloads_map_to_distinct_wire_tokens` (`hello 4`,
  required `defaults=` ack field, defaults disabled when configured active,
  config `cfg` round-trip).
  `core::bindings` unit tests
  cover chord/action/install/conflict/bounds and a full 1024-entry sorted
  lookup; `tests/bench.rs` measures 1024-binding lookup latency (100,000
  samples). Budgets are split (D84/D85/D90/D94–D105): authority 29,166/29,250
  SLOC (`session/mod.rs` raw 6,473/6,600; deliberate measured ceiling +250
  from 29,000 for dwindle/gaps/border/config semantics, 84 headroom) and
  adapter Rust 1,599/1,600 SLOC (`bin 790 + protocol 809`), shim 753/800
  lines, renderer 1,787/1,800, nested presenter 1,133/1,200, deployment
  33,685/34,000 SLOC; fresh `budget-1798385776` / `footprint-1798385813` PASS:
  adapter stripped 615,176 B; deployment stripped 3,640,720/4,194,304 B;
  authority stripped 3,025,544 B; ready RSS 4,592 KiB).
- **Honest open gaps / non-claims:** no full Omarchy config compatibility;
  only the closed minimal WM config keys above are parsed (solid first active
  border color only, alpha/gradient/angle/rounding/shadow/blur unsupported,
  no per-side gaps, no `dwindle:force_split`/`smart_split`/`split_bias`/
  `preserve_split`/`use_active_for_splits`, no manual resize/layoutmsg);
  §39; clipboard history/sync/AI, window rules/monitors/layers/animations/curves/gestures/env effects,
  timers/events, arbitrary Lua callbacks, `hyprctl`/`.socket*`/
  `omarchy-shell` IPC, Quickshell, PAM/lock UI, Xwayland, portals/clipboard/
  IME, physical GPU/DRM/input/seat/login are not provided by this slice; the
  lab runs software headless only and the external adapter uses a lab-side
  `uwsm-app`/xdg-terminals list environment substitution plus a fixture shell
  to observe typing. Trusted config `io.popen` is read-only, bounded and
  preserves real exit/signal/timeout completion status on `handle:close()`
  (output beyond the cap truncated, remainder drained, process group/temp
  status file cleaned up); `os.execute`, write-mode popen/io.open and
  `os.remove` remain denied in trusted and discovery modes; there is no
  clear/remove binding-table operation (last-known-good is retained on
  failure/adapter loss). Full Target compatibility profile gates remain OPEN.

## 38. Replaceable nested 1280×720 presenter backend (`./lab/run nested-court`, D97/D98/D99–D102)

**Scope and neutrality.** The authority stays presentation-backend neutral:
`session --presenter nested` only carries a new neutral `PresenterMode::Nested`
label/code (`worker_presenter=nested`, journal code 4, no fallback target) and
passes the existing `worker --presenter nested [--input-socket PATH]` plumbing.
No parent Wayland client, compositor, xdg-shell, SHM or input-device logic lives
in `src/core`, `src/session`, `src/ipc.rs`, `src/output.rs` or `src/ctl.rs`;
`tests/authority_boundary.rs` and `tests/architecture_budget.rs` enforce that
the authority/core files contain no `wayland_client`/`WAYLAND_DISPLAY`/
`wl_display`/`nested_worker` parent-client tokens. The nested path is
feature-gated (`nested-presenter = ["dep:wayland-client"]`, using the already
pinned `wayland-client` dependency; no graphics framework and no new crate);
the guest court/input fixtures are a further non-default feature
(`nested-court = ["nested-presenter", "seat-court"]`). The default build and
default presentation paths are unchanged.

**Fixed geometry, parent Wayland client and frame path.**
- `session --presenter nested` requires the fixed, validated
  `--output-size 1280x720` (no runtime resize; other geometry and a build
  without the feature fail explicitly before creating an output frame).
- The replaceable worker process (`pikes worker --presenter nested`) connects
  as a regular Wayland client to the parent compositor using `WAYLAND_DISPLAY`
  from its inherited session environment. It binds `wl_compositor`, `wl_shm`,
  `xdg_wm_base` and `wl_seat`, creates a fixed 1280×720 `xdg_toplevel` titled
  `pikes` with a **stable per-session app_id** (D117: `pikes-<sid>` where
  `<sid>` is the first ≤16 ASCII hex digits of the authority session identity,
  e.g. `pikes-dff00bdcbc945f77`; bounded to 22 bytes, fallback `pikes` when no
  valid session id is passed; min=max 1280×720) and presents already-composed
  XRGB8888 frames through two double-buffered memfd `wl_shm` buffers
  (2×1280×720×4 bytes), attaching/damaging/committing the surface and tracking
  `wl_buffer.release`. The authority supplies one neutral opaque
  `PIKES_SESSION_ID` environment value per authority session at worker spawn;
  it is stable across every worker epoch/replacement, independent of worker
  PID/epoch, and the authority contains no parent-compositor placement logic.
  The replacement outer window therefore carries the same app_id, allowing the
  parent compositor to enforce workspace placement through its existing rules.
  The guest court configures the pinned parent Hyprland 0.57.2 rule
  `hl.window_rule({ match = { class = "pikes-<sid>" }, workspace = "1 silent" })`
  through `hyprctl eval` before hiding the window, so a replacement window is
  automatically placed on the hidden workspace without focus theft or a court
  `hyprctl` move (D117). Frame presentation to the parent is **asynchronous and
  nonblocking**: `present_frame` never waits for a parent frame callback,
  buffer release or flush; `WouldBlock` and a full buffer queue are retained as
  pending state and pumped from the worker's idle parent-event loop. Only a
  genuine protocol/parent error, closed writer, epoch loss or intentional close
  is terminal. Parent `xdg_toplevel.close` (or the local
  Ctrl+Alt+Escape escape inside the focused nested window) is an **intentional
  presenter termination** (`presenter_close` / `escape`), reported as
  `Message::Error` code `ERROR_CODE_PRESENTER_CLOSED`; the authority fences
  input, retires the worker and enters `Degraded` with `presenter_closed=1`
  without failure accounting, auto-respawn or outer-window recreation, keeping
  inner connections/PIDs/committed scene alive. Only explicit private ctl
  `restart-presenter` (or a later real session restart) starts a new worker
  epoch. Genuine parent loss/protocol errors still use the normal failure
  recovery path.
- The shared software worker still owns snapshot import, damage/scene
  composition, headless output publication, `Presented` evidence, frame
  sequence and epoch accounting. A bounded `FramePresenter` sink receives each
already-published frame (the presenter never owns protocol/scene state and
  performs no extra recovery-only full-frame copy in the authority) and is
  pumped from the worker's idle IPC wait. Composition/alpha/XRGB8888,
  double-buffer and byte-exact restoration invariants are therefore the same
  as the software headless worker.

**Real parent input bridge.** A dedicated parent Wayland queue thread receives
`wl_seat` keyboard/pointer events and writes normalized bounded lines to the
authority's private `input.sock` (`hello caps=keyboard,pointer name=pikes-nested`,
`key <evdev> pressed|released`, `modifiers ...`, `keymap <total> <offset> <hex>`,
`pointer-move x y`, `pointer-button <button> pressed|released`,
`pointer-axis <0|1> value`). Parent `wl_keyboard.keymap` (`XKB_V1`) text is
read bounded (≤256 KiB from a regular file descriptor), stripped of trailing
NULs and forwarded as sequential 900-byte hex chunks to the authority's
stage/validate/install path; count `keymap_events` is logged. Parent Hyprland
0.57.2 delivers Linux evdev keycodes in `wl_keyboard.key` (observed pinned
guest probe; offset 0); pointer coordinates are finite and clamped to
0..1279/0..719 with deduplication, and held keys/buttons are releases on
parent leave. Capability loss (`wl_seat.capabilities` keyboard or pointer
removal) destroys the affected object and emits releases for all held
keys/buttons/modifiers through the authority/D34 path; re-advertisement
creates fresh objects; seat name/version lifecycle is bounded. The forwarder
uses a bounded 600 KiB non-blocking buffer (sized for a maximum keymap hex
upload); overflow, write failure or malformed lines fail closed rather than
bypassing policy. Input-source
authentication remains identity+handshake fail-closed: the authority accepts
only a same-uid peer whose `/proc/<pid>/exe` matches an existing
`--trusted-input-source` allowlist entry and then requires the bounded
`hello` handshake. **D99 epoch fencing:** while a nested presenter worker
owns input, the authority generates a fresh 128-bit random single-use token
for each worker epoch, passes it only to that worker at spawn
(`--input-token`, alongside `--epoch`), never logs or exposes it in status,
and requires `hello ... epoch=N token=...` to match the current epoch and
unused token before attaching (pending-handshake/replacement ordering and
capabilities unchanged). The token is consumed once; replay/retired-epoch
tokens are rejected (`input_source_token_rejected`). On worker retirement,
failure, presenter close or any epoch advance the authority immediately
fences ownership (`input_source_epoch_fenced`): pending handshakes are
dropped, the active connection is closed and its buffered bytes discarded,
and all held keys/buttons/modifiers are released through normal focused
D34 routing (lock state untouched). Every active input line also verifies
the connection epoch equals the current unused/used token epoch, so late or
retained retired-worker sockets and SIGSTOP-resumed stale writers cannot
deliver events. A replacement worker gets a new epoch/token and new
connection; the trust boundary is documented as same-executable identity +
current-epoch token (not a same-uid sandbox; a compromised allowed
executable or same-uid `/proc/<pid>/cmdline` observer is inside the boundary).
**D100 log redaction:** nested worker and nested-input production logs emit
only aggregate counts/outcomes (`input_summary key_events=...`, dropped/
released/forwarded/rejected totals, `presented count=... parent_acknowledged=`,
inhibitor state); no keycodes, keysyms, modifier masks, pointer coordinates,
raw key sequences or input content are logged; status likewise exposes only
aggregate counts/booleans. No synthetic `ctl` key/pointer hooks are used on
the main input path. The inner authority still owns focus, serials, consumed
chords, lock routing and client delivery; lock input isolation/auth
semantics are enforced inner-side.

**Scoped shortcut inhibition (D100).** When the parent advertises
`zwp_keyboard_shortcuts_inhibit_manager_v1`, the nested worker requests one
inhibitor for its own nested `wl_surface`/`wl_seat` **only while that surface
has keyboard focus and the seat advertises a keyboard**. It honors parent
`active`/`inactive` policy events (if the parent denies or never activates the
inhibitor, nested input continues without global inhibition), releases the
inhibitor on focus loss, keyboard capability loss, intentional close and worker
shutdown, and a replacement worker/new outer window requests a fresh inhibitor
when focused again. No global/unconditional inhibition is ever requested.
Escape remains available through the parent policy (focus loss/parent close)
and the local focused Ctrl+Alt+Escape chord, which closes only the nested
presenter (never traps the user; parent shortcuts work again when unfocused or
closed). When the parent lacks the protocol the worker logs
`shortcut_inhibit available=no` and operates without it; protocol lifecycle is
still covered by unit tests and the guest receipt records presence/absence
honestly.

**Hidden-presenter liveness vs presentation progress (D116).** Worker health
and parent presentation progress are separate. The worker always completes IPC
composition/headless output/publication promptly even when the parent withholds
callbacks/buffer releases; authority stall detection remains based on worker
IPC completion/progress (`--worker-stall-ms`, default 500 ms), never on parent
acknowledgement. Parent presentation progress is tracked independently by the
nested presenter: at most two parent frame callbacks are outstanding and every
submitted frame requests one; a submission requires a free parent SHM buffer,
callback capacity and a non-WouldBlock flush, otherwise the composed frame
becomes the single latest pending frame (fixed one-frame buffer, newer frames
coalesced/replaced, bounded) and is pumped from the worker idle loop. Lack of a
parent `wl_surface.frame` callback for the latest submitted frame for 2000 ms
is logged as an informational `parent_visibility state=hidden` transition
(and a later parent callback as `state=visible`); this is never a failure,
restart, epoch advance, authority stall or outer-window recreation trigger.
Buffer release alone is **not** treated as presentation progress: the guest
Hyprland parent releases a hidden surface's buffer while withholding its frame
callback, so callback progress is the visibility signal. While hidden the
nested presenter retains the latest composed frame pending (coalescing newer
inner updates), retains the authoritative inner scene/headless output, and
submits the latest pending frame after showing causes the withheld callback to
arrive. A real worker SIGKILL while hidden uses the normal immediate failure
path (new epoch/worker and new outer window; latest inner content restored
byte-exact on the same accepted connections). `parent_acknowledged` evidence
(D108) is an informational current-epoch observation: once a parent
callback/release is observed for the presenter epoch it remains reported for
that epoch (reset on worker replacement); it never claims the latest frame was
displayed and never promotes to parent/physical presentation confirmation.
**Genuine stall detection (D118):** a truly stalled worker (SIGSTOP) while
hidden or visible is detected by the same authority IPC-completion/progress
watchdog at its normal timeout (production default 500 ms, verified by the
hostless `tests/integration.rs::worker_sigstop_stall_is_detected_at_default_
timeout_and_recovers` test within 300 ms..3 s; the guest nested court uses a
bounded `--worker-stall-ms 2000` because QEMU TCG startup cannot reliably
meet 500 ms, and `--worker-retire-grace-ms 15000`). Detection replaces the
worker with a new epoch/token/PID, the stable app_id keeps parent-enforced
hidden placement, inner connections/PIDs/content are preserved, and a later
`SIGCONT` of the old stopped worker cannot publish or attach: its input token
is fenced and stale completions are rejected (or the authority has already
retired it). Parent callback inactivity alone never triggers this watchdog.
Deterministic unit tests cover the pure hidden/visible transition and the
WouldBlock flush/socketpair recovery; the guest court hides the outer window
(parent workspace switch) beyond the 2 s court stall interval with two
repeated hide/show cycles, nine animated deterministic inner update frames per
cycle, byte-exact latest content on show, bounded pending/coalesced counters,
1.2 s idle authority/worker CPU tick and RSS sampling, unchanged
epoch/PID/window identity, a SIGKILL-while-hidden recovery case, repeated
hidden worker kills under the parent placement rule (no court move), and
genuine hidden+visible SIGSTOP stall detection with old-worker SIGCONT
fencing.

**Presentation evidence levels (D108).** Evidence uses five distinct,
precisely scoped levels: `accepted` (authority scene transaction committed),
`worker_confirmed` (worker local composition + submission completed and
acknowledged via scene-ack), `parent_acknowledged` (parent-side progress:
a parent `wl_surface.frame` callback or `wl_buffer.release` for the submitted
frame, reported via `PresentedStats.parent_acknowledged`; never inferred from
a commit/flush and not proof of display), `parent_presentation_confirmed`
(actual parent presentation feedback such as wp_presentation/presentation-time;
this checkout binds no such protocol, so it is unavailable and never emitted),
and `physical_presentation_confirmed` (hardware-backed presentation/scanout;
unavailable and always false on software headless, nested and synthetic guest
paths). Status reports `presentation_accepted`, `presentation_worker_confirmed`,
`presentation_parent_acknowledged`,
`presentation_parent_presentation_confirmed=0`,
`presentation_physical_presentation_confirmed=0` and
`presentation_confirmation_level` (`unavailable|accepted|worker_confirmed|
parent_acknowledged`). Control inspect/explain expose `parent_acknowledged`,
`parent_presentation_confirmed=false`, `physical_presentation_confirmed=false`
and the same levels; a missing parent acknowledgement remains
`worker_confirmed` (or `accepted` before worker ack), never promoted.
Byte-exact nested-court screenshots are integration evidence, not physical or
parent presentation confirmation; surface `--explain` evidence remains
distinct from these levels.

**Worker replacement: inner session vs outer presentation window.** The
authority preserves the inner session across worker failure/replacement:
accepted client connections and connection identities, client processes/PIDs,
protocol objects, committed scene contents, workspace/focus/float/fullscreen
state, lock state and authority epochs. The outer parent xdg_toplevel is
**not** preserved: the replacement worker connects as a new parent Wayland
client and creates a new outer window (new parent client PID; the parent
compositor may reuse the same client address string). The nested contract is
thus inner-session preservation with outer-window recreation, verified by
pixel comparison between the restored inner headless output and the new outer
window via the parent compositor's screenshot (`grim`). Inner lock is
preserved fail-closed across worker replacement; the outer window becomes a
new client surface showing the restored locked frame.

**Inner lock is not parent-desktop security.** Lock state protects the inner
Pikes session: ordinary inner clients are isolated from input, lock content is
presented in the nested window, and lock-client loss/worker kill/restoration
keep the inner locked frame fail-closed. It does **not** secure the parent
compositor's desktop or grab the parent seat: the parent compositor still
owns parent-level focus, clicking, shortcuts and other parent windows, and
parent input/cursor activity continues while the inner session is locked. The
guest court explicitly demonstrates parent cursor motion during inner lock.

**Guest court matrix (`./lab/run nested-court`, feature `nested-court`).**
Runs only in the offline bounded QEMU TCG guest from the pinned compat image
(rootfs/boot/staging reused; no KVM, no network, no host display/input/device
sockets): virtio-gpu 1280×720, guest seatd, pinned unmodified Hyprland 0.57.2
parent compositor with llvmpipe, real guest `/dev/uinput` virtual keyboard and
pointer (real evdev nodes, libinput/libudev tags written for the disposable
initramfs), and the current Pikes binary built with `nested-court,lab-hooks`
plus the real external Lua adapter. Parent window geometry/identity is read
from `hyprctl clients`; outer screenshots use `grim` (PNG artifacts and PPM
pixel comparison against the inner headless output). The scenario sequence:
1. Start `pikes session --runtime-dir ... --presenter nested --output-size
   1280x720 --wm --input-source --trusted-input-source <pikes> --trusted-locker
   <pikes>`; verify `worker_presenter=nested`, `pikes-nested` input-source
   connected, outer 1280×720 window at `(0,0)` and a 1280×720 `grim` PNG.
2. Map real unmodified `foot` terminal A, type `abc` through parent
   uinput→Hyprland→nested worker→authority→foot, verify the fixture proof and
   byte-exact outer-vs-inner pixels (`mismatches=0`), and verify presentation
   evidence: status reports `presentation_accepted=1`,
   `presentation_worker_confirmed=1`, `presentation_parent_acknowledged=1`,
   `presentation_parent_presentation_confirmed=0`,
   `presentation_physical_presentation_confirmed=0` and level
   `parent_acknowledged` from an actual parent frame callback/buffer release
   (parent presentation feedback protocol unavailable). Map real unmodified
   `foot` terminal B (second client, typed `abc`) and the deterministic
   `pikes seat-client` fixture (pointer/keyboard oracle); move the real parent
   pointer into its tile and click, verify pointer enter and button
   press/release routing; switch workspace `Alt+2`/`Alt+1`, focus `Alt+L`,
   float `Alt+F` (exact `213,120,853,480` 2/3 centered rect), fullscreen
   `Alt+Return` (`0,0,1280,720`) and outer-vs-inner compare.
   Hidden liveness follows: hide the nested window by switching the parent
   workspace for two repeated hide/show cycles; while hidden drive nine
   deterministic inner frames per cycle, verify the worker logs the hidden
   transition, pending stays one coalesced frame, epoch/PID/restart counters and
   outer window identity are unchanged, wait past the 2 s authority stall
   interval, sample idle CPU ticks/RSS, then show again and assert the outer
   window shows the latest inner frame byte-exact. Before the hidden recovery
   matrix the court reads the authority session identity, derives the expected
   `pikes-<sid>`, verifies the outer `class`, and installs the parent Hyprland
   rule `hl.window_rule({ match = { class = "pikes-<sid>" }, workspace = "1
   silent" })`; the court performs no window move afterward. Repeated hidden
   SIGKILLs then verify the replacement outer window is automatically placed on
   hidden workspace 1 by that parent rule while the active parent workspace
   remains 2, with no focus theft, no entry on the visible workspace, unchanged
   stable app_id and inner connections/PIDs, byte-exact latest inner content
   after reveal and continued typing. A genuine **SIGSTOP** stall of the current
   worker is then induced both while hidden and while visible: the authority
   watchdog detects the real stall at the bounded court timeout (2,000 ms,
   measured ~2.002 s), replaces the worker (new epoch/PID, same stable app_id,
   hidden placement preserved when hidden), preserves inner connections/PIDs,
   restores latest content byte-exact on reveal, continues input, and after
   `SIGCONT` of the old worker asserts it cannot publish or attach (stale
   rejection or prior termination) and the current worker/epoch/output remain
   unchanged.
3. Kill the worker while idle, while active after a typing/commit trigger,
   and while recovering/paused (`restore_pause` with marker); each time wait
   for a new worker PID/epoch with `restoring=0`, input source reattached with
   the new epoch's token (`input_source_token_epoch == input_source_epoch ==
   epoch`) and a new outer 1280×720 parent window; assert accepted-connection count,
   active connection IDs, foot PIDs and fixture proof contents unchanged (no
   reconnect/replay), byte-exact restored inner scene, outer-vs-inner pixels,
   and continued typing into the same terminals (`d`/`f`/`g`).
4. Inner lock: launch the deterministic lock client, verify locked state and
   lock pixels inside the nested outer window, type on the parent keyboard and
   assert ordinary inner clients' proofs unchanged while lock-surface key
   events arrive; move the parent cursor and verify the parent desktop input
   is still active (inner lock does not secure the parent); kill the worker
   while locked and verify lock stays locked, the lock client PID survives,
   restored lock frame is byte-exact and ordinary input remains isolated; then
   unlock and verify restored ordinary scene and outer match.
5. Intentional presenter close lifecycle: parent-side close
   (`hyprctl dispatch "hl.dsp.window.close()"`) and local focused
   `Ctrl+Alt+Escape` each make the authority report `presenter_closed=1`,
   `phase=degraded`, `worker_pid=0`, retain epoch/restart counters (no
   auto-respawn/replacement outer window for 500 ms), release held input),
   fence the token, keep inner connection IDs/PIDs/proofs and the retained
   inner frame, then explicit private ctl `restart-presenter` starts a new
   epoch/token, creates a new outer window, restores the byte-exact inner
   scene, and typing continues (`j`/`k`). Parent `SUPER+G` works again once
   the nested surface is closed (inhibitor released) and is delivered to
   focused nested Pikes without executing the parent binding while open.
6. External Lua adapter configured bindings: install the eight-record
   configured table from the bounded Lua config (including `SUPER+G` marker
   binding and `SUPER+RETURN` launch); with the parent binding the same
   `SUPER+G` chord, verify scoped shortcut inhibition delivers it to focused
   nested Pikes (inner marker) and does not execute the parent binding; press
   `SUPER+RETURN` through parent input to launch a real `foot` via the
   configured binding; kill the worker while that terminal is open and verify
   adapter connection, binding mode/records, Lua terminal PID, original foot
   proofs/connections and restored pixels; focus back to an original foot
   through the configured `Alt+H/L` native chords and continue typing (`h`).
   The receipt records parent `wayland-info` protocol presence and worker
   availability honestly.
7. Log/evidence hygiene and resource bounds: scan authority/worker logs for
   raw input-content markers (none allowed; aggregate `input_summary` only);
   authority FD/RSS sampled; built-in `max_seconds` timeout bounds the run;
   guest artifacts are copied to `lab/artifacts/nested-court-*`
   (`receipt.txt`, `summary.txt`, `guest-out/nested-session-transcript.txt`,
   `authority.err`, PNG screenshots including hidden/visible cycles).

**Honest non-claims.** The parent is a synthetic guest-local Hyprland 0.57.2
with llvmpipe and virtio-gpu (QEMU TCG), not a physical GPU/KMS/scanout or a
host desktop; input is synthetic guest uinput/evdev, not a physical keyboard /
pointer/seat/logind session; the inner lock covers only the inner Pikes
content and does not secure the parent desktop; no runtime resize, SSD
titlebar/toolkit, scaling, clipboard history/sync/IME or Xwayland/full
Omarchy shell/Quickshell/IPC (authority-side lean selection mediation §40 is
exercised here with real pinned `wl-copy`/`wl-paste`/`--watch` in the isolated
nested session, but not the stock Omarchy clipboard plugin/Quickshell shell),
no model/LLM inference, and no claim that the outer parent window survives
worker failure or preserves its parent client identity; intentional close
stops the presenter without auto-recovery until explicit restart, and
physical presentation/scanout confirmation is never claimed. The pinned
Hyprland 0.57.2 guest parent in the fresh court does advertise
`zwp_keyboard_shortcuts_inhibit_manager_v1`, so focused shortcut inhibition
and release-on-close are real guest evidence there; parents lacking the
protocol take the honest no-global-inhibition path (protocol lifecycle still
unit-tested), and real seat-capability hotplug removal and real parent
backpressure induction are not induced in guest (covered by pure/unit/
socketpair and deterministic stale-connection regression tests instead).
Genuine hidden and visible SIGSTOP stall detection is induced in guest at the
court's bounded 2 s watchdog (production default 500 ms is verified by the
hostless integration test); old-worker SIGCONT resumption is covered both in
guest and deterministically. The stable app_id and parent rule are synthetic
guest Hyprland 0.57.2 evidence, not a general window-manager placement contract:
Pikes contains no parent-specific placement logic and does not implement
window rules; the hidden-parent case is induced through a real
parent workspace switch (not every occlusion/minimize/unmap policy) and CPU
bounds are guest TCG regression observations, not hardware real-time claims.
Full 100k-recovery suites are not claimed to cover
the nested feature; bounded default/Fault courts, repeated SIGKILLs across all
scenario boundaries, two genuine SIGSTOP stall recoveries (hidden and
visible), and two intentional closes/explicit restarts per guest run are the
nested evidence.

## 39. Minimal authority surface hierarchy: popups, subsurfaces, window geometry and decoration negotiation (D109–D112, D121–D122)

- **Single authority-owned hierarchy (D109):** `src/session/surface.rs` owns one
  parent-child tree over regular xdg toplevels, xdg popups and wl_subsurfaces.
  Each node has a role, optional parent, ordered subsurface children, effective
  `WindowGeometry`, mapped flag, buffer size and creation order. Pure
  geometry/constraint math lives in `src/core/surface.rs`
  (`#![deny(unsafe_code)]`). Bounds: `MAX_HIERARCHY_NODES=64`,
  `MAX_HIERARCHY_DEPTH=4`, `MAX_HIERARCHY_CHILDREN=8`. Valid role objects are
  bounded; exceeding limits posts the normative `bad_surface`/`invalid_surface_state`
  error only to the offending client. A subsurface created before its parent
  wl_surface has a hierarchy role is held as a bounded pending edge, adopted
  when the parent acquires a role, and dropped on surface destruction. The
  renderer has no hierarchy: the authority emits one ordered flattened `Layer`
  list, and software/GL/nested workers compose identical pixels from IPC v6
  metadata (`src_x/src_y`, `clip`, border, tile); hidden/lock/recovering
  scenes retain the complete hierarchy so worker replacement restores exact
  pixels, stacking, clipping and geometry without client reconnection.
- **Flattening and stacking order:** background < bottom layer surfaces <
  regular toplevel roots in unmanaged ascending-`SurfaceKey` or WM visible
  order, each immediately followed by its parent-relative subsurface tree
  (below-parent children, parent, above-parent children; recursive) < all
  mapped xdg popups associated with placed roots in creation order
  (parent before nested child, later sibling above earlier; a popup and its
  subsurface tree follow its own node) < top < overlay layer surfaces. Popups
  are never WM windows; `lock_active`/lock scenes override all ordinary
  toplevels, subsurfaces and popups. Rebuilding the visible scene uses the
  existing atomic `WmTransaction`/layout-generation/epoch machinery, never a
  second state engine.
- **xdg popups (wm_base v3):** `xdg_positioner` accepts `set_size` (positive;
  else `invalid_input`), `set_anchor_rect` (non-negative), `set_anchor`/
  `set_gravity` (closed enums), `set_constraint_adjustment` (known 6-bit mask),
  `set_offset`, `set_reactive`, `set_parent_size`/
  `set_parent_configure` (stored; no dynamic parent-size reflow). `get_popup`
  requires a live xdg parent with toplevel/popup role and a complete positioner
  (positive size and anchor rect) else `invalid_positioner`/
  `invalid_popup_parent`; null parent is rejected. Anchor rect coordinates are
  clamped inside the parent window geometry so the derived anchor point lies on
  the parent. Placement is relative to the parent window geometry inside the
  usable area (output minus layer exclusive zones): anchor point → gravity
  (Wayland semantics: left gravity places the popup left of the anchor point)
  + offset, then deterministic constraint precedence flip X/Y → slide X/Y →
  resize X/Y; resize clips from the constrained side. The initial popup commit
  must be bufferless; the authority sends `xdg_popup.configure(x,y,w,h)` then
  `xdg_surface.configure(serial)` (serial-per-surface). A buffer commit before
  initial configure/ack or before the popup's configure ack raises
  `xdg_surface.unconfigured_buffer` (code 3); a popup created before its parent
  maps defers its initial configure (no protocol error) until the parent
  maps. Popups live only after a buffer commit and are stacked by creation
  order; `destroy` on a non-topmost popup raises
  `xdg_wm_base.not_the_topmost_popup` (code 2). `popup_done` is sent for
  compositor dismissal (outside click, Escape, workspace/focus loss, parent
  unmap/destroy, lock), descendants before ancestors; client destroy/unmap
  removes the subtree without `popup_done`. `reposition` (v3) validates the
  positioner, emits `repositioned(token)` then a new popup+surface configure;
  the new position applies only after ack. Reactive popups are reconstrained
  after accepted WM/layout scene changes (new configure; applied on ack).
  `grab` authorizes a non-zero serial through a bounded, reusable **serial
  provenance/authorization registry** in `src/core/input.rs` (D119/D135:
  `MAX_SERIAL_GRANTS=32`, `SerialGrant` entries binding serial, destination
  surface, connection and live bound `wl_seat` token). Popup grabs consume a
  grant strictly once; legacy clipboard/primary selection may consume a
  genuine user-action serial at most `MAX_SELECTION_SERIAL_USES=4` times for
  the same connection/seat/focused surface (real Chromium sets primary and
  clipboard with one Ctrl+C serial; §40). Each grant
  records provenance: only genuine user actions (`PointerButtonPress`,
  `KeyboardKeyPress`) are user-action serials; key releases are recorded as
  `KeyboardKeyRelease` (the completion half of an already-pressed user key,
  accepted only by legacy clipboard/primary selection per §40, never by popup
  grabs); `FocusEnter` (keyboard/pointer enter and focus enter) and
  `Notification` (configures/other notifications) are recorded for diagnostics
  but can never authorize a grab.
  `authorize_serial` checks connection ownership, live seat token, user-action
  provenance, and a target predicate, consuming the grant once on success
  (reused, stale/unknown, focus-enter/notification, cross-client, wrong-seat
  and unauthorized-target serials raise `invalid_grab`/bad_grab code 0 on the
  offending popup only without consuming another client's record). The popup
  grab target predicate requires the serial's surface to be in the **same
  hierarchy root tree** as the requesting popup (parent/ancestor/descendant or
  related node in that tree; an unrelated same-client toplevel's serial is
  rejected even when connection and seat match; a subsurface descendant of the
  popup parent is accepted as related). Lock transitions invalidate obsolete
  authorization: lock engage, confirmed `Locked`, lock-owner loss and unlock
  all clear pending grants (`clear_serial_grants`), so only fresh post-unlock
  user-action serials authorize; seat destroy and client disconnect also clear
  the relevant grants. This registry is the intended reusable authorization
  mechanism for future target-bound clipboard and agent-input operations (no
  new subsystem or protocol is added here). The popup must be unmapped/not dismissed, parent
  mapped and, for nested popups, parent popup grabbing; otherwise
  `invalid_grab` (code 0). An active grab captures pointer enter/motion/button/
  axis through the topmost mapped grabbing popup (local coordinates may fall
  outside the popup rect) and gives that topmost mapped grabbing popup wl_keyboard
  focus (`enter`/`leave`/`key`/`modifiers` focus, including nested popup chain
  topmost); the parent toplevel receives `leave` and regains focus with an
  accurate held-keys `enter` when the grab ends. Outside pointer press dismisses
  grabbing popups from the top while the pointer is outside each popup rect
  (the dismissing press is consumed), Escape dismisses all grabbing popups
  (consumed), and input is restored to the underlying surface; lock clears
  grabs/focus to lock-only input. **Deviations/limits:** `set_parent_size`/
  `set_parent_configure` are validated but not used for future-state constraints;
  reactive reconstrain is triggered by accepted layout/scene changes (not a
  continuous monitor scan); outside-click dismissal consumes the click; no
  pointer warp/barrier; layer-shell `get_popup` layer-rooted popups are
  supported per §48 (with the same grab/focus/dismissal mechanics). Positioner/geometry
  choices are minimal deterministic semantics, not a full desktop menu framework.
- **wl_subcompositor / wl_subsurface:** `wl_subcompositor.get_subsurface`
  accepts only a wl_surface without another role (Smithay role guard; xdg
  surfaces cannot have the subsurface role and a subsurface cannot receive an
  xdg role), rejects child==parent/ancestor cycles with `bad_parent` (code 1)
  and hierarchy limits with `bad_surface` (code 0). Subsurfaces start
  synchronized; a sync child commit is cached by the Smithay transaction and
  applied atomically with its parent commit (including parent bufferless
  commits); `set_desync` commits apply immediately. `set_position` is
  double-buffered via Smithay cached state (parent-commit timing while sync;
  next child commit when desync). Subsurfaces always compose above their
  parent in child order; new children stack top-most; `place_above`/
  `place_above`/
  `place_below` validate sibling/parent references (`bad_surface`) and update
  the parent-relative order on the next hierarchy scene commit (parent
  bufferless commit included): each node keeps an ordered child list plus a
  parent marker, so children before the marker compose below the parent surface
  and children from the marker compose above it; `place_above`/`place_below`
  with reference==parent place the child immediately above/below the parent,
  and sibling references reorder within the below or above group (moving above
  an above-parent sibling crosses to above parent; moving below a below-parent
  sibling stays below). New children start above the parent in child order.
  Nested subsurface trees are supported up to depth 4. Positioning is
  relative to the parent surface's buffer origin (window geometry offsets move
  the parent window origin; child coordinates stay in parent buffer space).
  Children are clipped to the parent's window rectangle intersected with the
  output (deliberate deterministic contract; core Wayland permits unclipped
  subsurfaces) and pointer hit-testing follows the flattened topmost order;
  subsurfaces never receive keyboard focus. Null-buffer commit hides the child
  while preserving its node; destroying wl_subsurface/wl_surface immediately
  removes it and its descendants; parent unmap/destroy retires the subtree.
  Subsurfaces under layer-shell/lock/roleless parents are outside the
  composited hierarchy: synchronized child commits are released/completed
  deterministically without presentation. **Deviation:** no layer-shell
  subsurface composition.
- **xdg window geometry (D110):** `xdg_surface.set_window_geometry(x,y,w,h)`
  requires a role (`not_constructed`), positive width/height (`invalid_size`
  code 5), and is double-buffered: it takes effect on the next root commit
  (buffer or geometry-only). The effective rectangle is independently stored
  from buffer size and clamped to the combined bounding rectangle of the
  surface and its subsurface tree (subsurface bounds include applied child
  positions); an empty clamped effective rectangle raises
  `xdg_surface.invalid_size` on commit. Unset geometry means the base surface
  buffer bounds (deliberate simpler contract than dynamic subsurface union).
  For unmanaged toplevels the logical window rectangle is the geometry size at
  the origin with `src_x/src_y = geometry.x/y`, cropping client shadows outside
  the window; in `--wm` the tile position is unchanged and explicit geometry
  bounds the visible window inside the tile (`min(geometry, tile)` at the tile
  origin, border around the visible window), so client-side shadows/overhang
  are excluded from content and pointer hit-testing. Popup configure rects use
  window-geometry coordinates and popup content maps `(src_x,src_y)` to the
  configured window origin; subsurface parent buffer origin is derived from the
  parent window origin minus `src_x/src_y`. Pointer hit regions use the window
  rectangle (not the shadow buffer), and geometry changes update scene layers,
  WM/input placement and hit-testing atomically. Geometry-only bufferless
  commits are supported; invalid geometry rejection never panics or kills other
  clients.
- **Minimal xdg-decoration (D111, updated D122):** `zxdg_decoration_manager_v1`
  v1 + `zxdg_toplevel_decoration_v1` v1 are advertised. The negotiated and
  effective mode is always `server_side` (matching the pinned Hyprland 0.57.2
  policy); the compositor-owned treatment is only the existing border ring
  around window geometry/tile (configurable width/colors from `WmConfig` in
  `--wm`; none in unmanaged), with no titlebar, widget toolkit or decoration
  framework. Full negotiation/configuration/error semantics are in §41. The
  superseded D111 client-side-only response (client_side for every request) is
  not retained.
- **Lock, hidden workspaces and recovery:** beginning a session lock dismisses
  all popups with `popup_done`, suppresses ordinary toplevels/subsurfaces via
  the lock scene override, clears popup grab pointer focus and isolates input;
  popup commits attempted during lock are dismissed without presentation.
  Unlock restores the surviving hierarchy (popups were dismissed; subsurfaces
  reappear, geometry and stacking preserved). Hidden workspaces retain all
  hierarchy nodes/snapshots/scene layers without presentation; hidden popup
  commits complete callbacks and update retained state; returning restores
  exact pixels. Grabbing popups are dismissed on workspace switch/focus loss.
  Worker failure/replacement restores the complete flattened hierarchy from
  the authority scene with unchanged accepted connection identity and exact
  oracle pixels. **Atomic hierarchy commits (D115) and atomic removal (D119):**
  a root commit and its synchronized subsurface batch are validated/installed
  as one all-or-nothing unit in both unlocked and locked
  (`Engaging`/`Locked`/`Lost`/recovering) states: snapshot acquisition,
  candidate hierarchy, mapped-node flags and geometry are staged, and
  `RetainCommits { layers, remove }` validates every layer, every removal key,
  duplicate/overlapping keys, lock-scene keys and the aggregate `MAX_LAYERS`
  budget (with removals accounted) before mutating the retained ordinary scene.
  It removes retained entries/visible/restore-synthetic tracking and inserts
  layers atomically, releasing old/removed snapshots only when unreferenced.
  The locked hierarchy branch passes synchronized child unmap `remove_keys` in
  the same `RetainCommits` transaction as parent content layers (and counts
  removals in `hidden_commits`/state generation), so a synchronized child unmap
  during a parent content commit while locked releases the obsolete child
  snapshot, completes callbacks and cannot reappear after unlock unless
  recommitted; the secure lock scene/output and commit counters stay intact and
  worker recovery retains the consistent hierarchy. Resource exhaustion (layer
  limit or snapshot budget) rejects the whole synchronized parent+child commit:
  zero individual layers are retained, no half hierarchy is installed, the
  secure lock scene/output and commit counters are unchanged, new snapshots are
  released and callbacks complete immediately; after unlock (or with room) a
  fresh commit succeeds. Content-only commits of an already-mapped toplevel
  take a clone-free fast path (no hierarchy/WM clone) while structural/geometry
  commits still use the validated candidate. All rejection paths release
  snapshots/buffers and complete or retain frame callbacks according to
  visible/hidden commit rules; bound queues/nodes/pre-role pending edges
  prevent leaks.
- **Tests and budget:** default `tests/surface_hierarchy.rs` (20 tests: popup
  anchor/gravity/offset/flip/slide/resize matrix, configure/ack errors,
  recreate/reposition/ack, nested chain/stacking/parent-destroy popup_done,
  pointer grab/outside click/Escape/parent unmap, independent clipped/scrolled
  oracle pixel checks, subsurface sync/desync/position/stacking/clipping/destroy,
  window geometry offsets/hit-testing/clamping/invalid errors, decoration
  server-side negotiation/errors (D122) and border-ring pixel oracle
  tiled/floating/fullscreen, worker-kill recovery, WM hidden-workspace retention
  + grab dismissal, lock dismissal/suppression/restore, protocol/limit errors,
  locked/Engaging/Lost/recovering synchronized child-unmap removal atomicity
  and serial provenance/relation/lock/recovery matrix); ignored bounded court
  `tests/surface_hierarchy_court.rs` via `./lab/run surface-hierarchy-court`
  (repeated worker SIGKILL recovery cycles, exact oracle pixels, unchanged
  connections/PIDs, FD/RSS bounds, artifact). D112 is the single deliberate
  measured authority/deployment budget revision for this essential
  interoperability work; D113–D116 added popup grab serial ownership/keyboard
  focus, parent-relative subsurface stacking, atomic locked/unlocked
  synchronized hierarchy admission (with a clone-free content-only fast path),
  and asynchronous hidden-presenter liveness; D117–D120 added stable session
  app_id/parent hidden placement, hidden+visible SIGSTOP stall detection,
  atomic locked removal, serial provenance/lock invalidation and the
  pre-admission gate socket check, with authority/deployment ceilings unchanged
  (the sole measured revision is nested presenter 1,200→1,225 SLOC for bounded
  app_id derivation, measured 1,214; rationale in `docs/decisions.md`).
  D121–D122 add lean clipboard/primary selection mediation (§40) and the
  server-side decoration policy/reference verification (§41) with the narrowly
  scoped D123 budget revision. D124–D127 add real pinned wl-clipboard
  compatibility, privileged data-control protocols with fail-closed trusted
  executable allowlist, scoped keyboard focus-enter clipboard grants, explicit
  empty-selection delivery state, bounded offer lifetime and documented
  in-flight fd lock boundary (§40), plus the measured image/budget revision.
  Clipboard history/sync/AI, drag-and-drop and SSD titlebar/widget toolkits
  remain outside the core and unimplemented.

## 40. Lean clipboard and primary selection mediation (D121/D124–D127)

- **Scope and non-claims:** Pikes mediates selection ownership and transfer;
  it is not a clipboard manager. There is no clipboard history, persistence,
  synchronisation, image decoding or AI interpretation in the authority. No
  payload bytes are read, copied, buffered, logged or persisted by the
  authority: receivers receive an `fd` over the Wayland request, the authority
  verifies the offer/source/mime and forwards that descriptor to the source in
  the `wl_data_source.send`/`zwp_primary_selection_source_v1.send` event; the
  source writes payload directly to the receiver's pipe. Selection state is
  authority-owned, per-seat/per-connection, and survives renderer/worker
  replacement; it is never persisted across authority sessions/restarts.
  Drag-and-drop is not implemented or advertised beyond object versions
  (`start_drag` is a clean no-op; no DnD actions are performed). There is one
  clipboard/primary state machine (`src/session/selection.rs`); legacy
  `wl_data_device`/primary, wlr-data-control and ext-data-control share the
  same ownership/offers/sources and desktop policy is not inherited from
  Hyprland.
- **Protocol subset and advertised versions:**
  - `wl_data_device_manager` **version 3** global (`DATA_DEVICE_MANAGER_VERSION=3`):
    `create_data_source`, `get_data_device`; `wl_data_source` (v3)
    `offer`/`destroy`/`set_actions` (valid action mask bits 0..2, invalid mask
    posts `wl_data_source.invalid_action_mask` code 0; no DnD action is
    offered/emitted); `wl_data_device` `set_selection`/`start_drag`/`release`;
    `wl_data_offer` `accept`/`receive`/`destroy` plus `offer(mime_type)` and
    `selection(offer|NULL)` events. Offer `source_actions`/`action` and source
    `dnd_drop_performed`/`dnd_finished`/`action` events are never emitted
    because no DnD is performed. `start_drag` returns without error or
    termination.
  - `zwp_primary_selection_device_manager_v1` **version 1** global
    (`PRIMARY_SELECTION_VERSION=1`): `create_source`, `get_device`, `destroy`;
    `zwp_primary_selection_source_v1` `offer`/`destroy`;
    `zwp_primary_selection_device_v1` `set_selection`/`destroy`;
    `zwp_primary_selection_offer_v1` `receive`/`destroy` plus `offer(mime_type)`
    and `selection(offer|NULL)` events. Primary offers have no `accept`.
  - **Privileged data-control globals are omitted by default and visible only
    per authorized client:** globals are created only when
    `--trusted-data-control PATH` is given at least once (at most
    `MAX_TRUSTED_DATA_CONTROL=8` entries, canonicalized at startup). With a
    non-empty allowlist the authority advertises
    `zwlr_data_control_manager_v1` **version 2** (`WLR_DATA_CONTROL_VERSION=2`;
    clipboard + primary) and `ext_data_control_manager_v1` **version 1**
    (`EXT_DATA_CONTROL_VERSION=1`; clipboard + primary) **only to clients whose
    accept-time `SO_PEERCRED` uid and canonical `/proc/<pid>/exe` match the
    allowlist**, using wayland-server per-client global visibility
    (`GlobalDispatch::can_view` for both manager globals keyed from the
    accept-time decision). Ordinary clients do not see data-control globals in
    their `wl_registry` list; standard `wl_data_device_manager`/primary
    selection remain visible to all. Implemented subset:
    `get_data_device`/`destroy`; `create_data_source`/`destroy`;
    `device.set_selection(source|NULL)`, `device.set_primary_selection` (wlr
    v2); `offer(mime_type)` on data-control offers and source `send`/
    `cancelled`; offer/source `destroy`. Data-control offers never get
    `accept` (clipboard accept/target stays legacy-only), never read payload,
    never store history and use the same generation/ownership state.
    `set_selection`/`set_primary_selection` on a data-control device
    **clear** selection when passed NULL; an offer is emitted with the current
    selection on device creation and whenever selection changes. Unsupported
    interface versions are not advertised.
  - **Fail-closed trusted-client authorization (defense in depth):** every
    data-control manager bind/request is additionally gated by `SO_PEERCRED`
    (peer uid must equal the authority's effective uid) plus `/proc/<pid>/exe`
    canonicalized against the allowlisted executable paths (`src/session/trust.rs`).
    An unauthorized client sees no global; a direct bind request against a
    hidden data-control global name fails cleanly with a Wayland protocol error
    on that adversarial connection only (no inert manager object, no
    termination or impact on ordinary clients). If a bind nevertheless reaches
    the handler, the bind-time `authorized` flag keeps its device/source/
    selection requests inert. Authorized `wl-copy`/`wl-paste` (including
    `wl-paste --watch`) share exact selection with legacy clients in both
    directions. The pinned Omarchy clipboard plugin uses `wl-paste --watch
    capture.sh` / `wl-paste --list-types` / `wl-copy` (`capture.sh`,
    `persist.sh`, `Clipboard.qml:453,465`); wl-clipboard requires data-control
    for watch and the allowlist is configured explicitly in the court, not
    inherited from the parent desktop. **Trust boundary:** executable-based
    allowlisting among same-UID processes is a local policy convenience, **not
    an isolation boundary against hostile same-UID processes**; it must not be
    reused unmodified as a future agent permission system (capture uses an
    explicit capability grant, D129/§42).
- **Legacy clipboard serial grant provenance matrix (D126):** legacy
  `wl_data_device.set_selection` / `zwp_primary_selection_device_v1.set_selection`
  accepts a serial only when delivered to that connection on the exact bound
  `wl_seat` token and the requesting connection holds keyboard focus. Accepted
  for selection are user-action (`KeyboardKeyPress`/`PointerButtonPress`),
  `KeyboardKeyRelease` (the completion half of an already-pressed user key —
  real GTK3/Qt6 toolkits use the latest keyboard serial, which for an atomic
  key tap is the release; never accepted by popup grabs or focus-enter paths),
  and the narrowly scoped `FocusEnterClipboard` created only from a keyboard
  `enter` event and only usable for legacy clipboard/primary `set_selection`
  while that same surface remains the current keyboard focus on that
  seat/connection. `FocusEnterClipboard` remains strictly single-use. A
  genuine user-action/`KeyboardKeyRelease` serial may authorize a bounded
  same-action selection burst of at most `MAX_SELECTION_SERIAL_USES=4`
  updates for the same connection/seat/focused surface (D135: real Chromium
  updates the primary selection and clipboard selection with the same Ctrl+C
  serial); after that bound the grant is removed, and a popup grab can never
  use a serial that has authorized any selection use. All grants are
  invalidated on focus loss/change, disconnect, seat destruction, lock
  engage/locked/lost/unlock (`clear_serial_grants` plus focus-enter grant
  clear), and **never** accepted by popup grabs or any other operation (popup
  grab remains strict user-action-only and strictly single-use). Pointer
  enter (`FocusEnter`), notification, unknown/over-bound reused serials,
  wrong connection/seat/device, unfocused or locked requests are rejected
  silently (selection unchanged, no error event, no client termination, no
  other client's grant consumed).
  Replacing selection cancels the previous owner's source (`cancelled`) and
  installs the new owner; setting NULL clears ownership (previous source
  cancelled). This lets legacy `wl-copy` work without data-control while
  preserving strict popup/focus security; the default legacy path is tested
  both with and without the data-control allowlist.
- **Empty-selection focus notification state machine (D125):** per tracked
  device and selection kind the authority tracks explicit delivery state:
  `Pending` (not yet notified for this focus epoch), `Empty` (explicit
  `selection(NULL)` delivered) or `Active { source, generation }` (offer
  delivered). On keyboard focus enter the state resets to `Pending` and the
  focused device always receives either `data_offer`+`offer(mime)`+
  `selection(offer)` (active selection) or an explicit `selection(NULL)`
  (none/cleared), so an empty clipboard never waits for an offer that will
  not come (`wl-paste` exits instead of hanging). Focus loss sends
  `selection(NULL)` for an active offer and returns to `Pending`; clear/source
  destroy/replacement sends `selection(NULL)` once; steady `Active` with the
  same source/generation and steady `Empty` with no selection emit no
  duplicate events; previously notifying transitions emit exactly one NULL.
  Data-control devices are focus-independent and receive current selection or
  NULL on creation/change. Primary selection uses the same state machine.
- **Offer lifetime, deterministic exhaustion and bounds (D125/D128):** each
  `wl_data_offer`, `zwp_primary_selection_offer_v1`,
  `zwlr_data_control_offer_v1` and `ext_data_control_offer_v1` is tracked per
  device/kind with source and generation; obsolete offers are removed from the
  usable tracking map on focus change, selection replacement/clear, source
  destroy, device destroy, lock and disconnect, so `accept`/`receive` on a
  stale offer closes the passed fd with no payload and no panic. Live protocol
  offer resources (active plus obsolete/inert awaiting client destruction) are
  bounded at **128 per connection / 512 globally**. When a new offer cannot be
  created within either bound the device enters explicit `Delivery::Deferred
  { source, generation }` instead of silent `Pending`: on the transitioning
  notification or focus enter the authority sends an explicit `selection(NULL)`
  (so compliant legacy/data-control clients neither hang nor keep a stale
  offer), and while capacity remains exhausted the same deferred source/
  generation emits no duplicate NULL and selection state stays consistent.
  Deferred devices are retried on every refresh (client offer destroy/
  disconnect, focus/selection changes); destroying an old offer frees capacity
  and resumes a deterministic offer for the focused eligible client, which
  receives the current source payload; still-capped connections remain
  explicitly empty. Wayland defines no server-side destructor event for
  server-created `wl_data_offer` objects, so the server cannot unilaterally
  free a live server-side offer while the client still holds the proxy without
  making a later client `destroy` request a protocol error; the backend
  destroys each offer resource via the client destructor path or client
  disconnect, and the hard caps bound inert resources in the meantime
  (`selection_offer_destroyed` decrements accounting on both paths). A client
  double-destroying at the proxy API is safe (second request is rejected
  locally / server receives at most one destructor). Disconnect and lock
  cancel/clear ownership and offers; per-connection accounting is released on
  disconnect without double-subtract when backend destructors run.
- **Locked-session isolation and in-flight fd boundary (D126):** while lock
  is `Engaging`/`Locked`/`Lost` or recovering, `selection_unlocked()` is
  false: `set_selection`/data-control set/clear are rejected, all tracked
  owners are cancelled and removed, offers are cleared/inert, every device
  receives `selection(NULL)`, and no new offer/transfer/receive/send is
  authorized (stale receive closes its fd). Already-forwarded file descriptors
  are outside compositor control: once a receiver's `receive` fd has been
  forwarded to the source and the source writes, data flow on that pipe
  continues even if lock engages afterwards; lock prevents only every new
  transfer/offer/receive/set_selection. This boundary is documented and
  demonstrated (`in_flight_transfer_survives_lock_but_new_offers_do_not`);
  the authority keeps no payload bytes and logs none. Unlock is deterministic:
  pre-lock ownership is **not** restored; a fresh post-unlock user action and
  source are required.
- **Session/worker isolation:** selection state lives only in the authority's
  `SelectionState`; it is not persisted to disk, not restored on authority
  restart, and has no cross-session or cross-seat sharing. A renderer/worker
  SIGKILL and replacement does not touch ownership, devices or offers;
  transfers continue over the same accepted client connections with unchanged
  authority identity (authoritative state is worker-independent).
- **Bounds and hostile input:** at most 64 live sources globally and 16 per
  connection; at most 64 primary+data/control devices globally and 8 per
  connection (objects beyond the limit are constructed but untracked, not a
  client-kill path); at most 64 mime types per source, each ≤256 bytes, total
  ≤4096 bytes, non-empty printable ASCII (`0x20..=0x7e`), duplicates ignored;
  invalid or over-limit mime/offers are ignored and invalid `receive` mime
  types close the descriptor; data-control allowlist at most 8 paths. Queues/
  paths are non-blocking on the authority; the authority never reads source
  payload, and all descriptors are owned (`OwnedFd`) and closed on drop.
- **Tests and court:** default `tests/clipboard_selection.rs` (13 tests:
  deterministic real-wayland-client text/binary fd transfer, pointer user
  action, scoped keyboard focus-enter serial matrix, wrong seat, primary
  selection, lock fail-closed and no disclosure, worker SIGKILL preservation,
  hostile mime/source/device bounds, empty-selection state machine, data-
  control authorized/unauthorized/default-omitted with per-client registry
  visibility and clean direct-bind protocol-error rejection, offer lifetime/
  quota/late destroy/disconnect cleanup, global exhaustion notification/
  suppression/recovery across focus switches, in-flight fd lock boundary) and
  `tests/clipboard_tools.rs` (2 tests running real pinned `wl-copy`/`wl-paste`
  /`--watch` with `timeout 5s` against isolated Pikes sessions: data-control
  allowlist round-trip/replace/clear-no-hang/worker recovery/watch nil+data+
  nil, and legacy focus path without data-control including explicit watch
  failure). Ignored court `tests/clipboard_court.rs` via `./lab/run
  clipboard-court` combines deterministic cycles, real pinned `wl-clipboard`,
  worker kills, lock/in-flight boundary, data-control per-client visibility/
  authorization and hostile offer bound/exhaustion (fresh
  `clipboard-court-1798456906` PASS,
  `data_control_per_client_visibility=yes`, `data_control_unauthorized_rejected=yes`,
  `offer_over_cap_cleared=1 offer_over_cap_suppressed=11 offer_late_destroy_safe=yes offer_resumed=yes`,
  `real_app_clipboard=wl-copy+wl-paste+watch_court`). The pinned image now
  ships `wl-clipboard 1:2.3.0-1` (`wl-clipboard 2.3.0`, 359-package lock);
  guest QEMU TCG `nested-court-1798457087` also runs the real
  `wl-copy`/`wl-paste`/`--watch` allowlist phase inside the synthetic parent
  Hyprland session. D184 adds test-only real-shell consumer evidence
  (`unmodified_omarchy_shell_stock_clipboard_plugin_end_to_end` in
  `omarchy-court-1798546757` PASS 9/0): the unmodified pinned shell loads its
  first-party keepLoaded `omarchy.clipboard` overlay plugin; the authority's
  explicit `--trusted-data-control /usr/bin/wl-copy,/usr/bin/wl-paste`
  allowlist lets the plugin's `wl-paste --watch capture.sh` watcher capture a
  real `wl-copy` text entry into `clipboard-history.json` (1 entry), pinned
  `omarchy-clipboard-paste-text --copy-only --history-index 0` re-copies it
  and independent `wl-paste --no-newline` observes the exact text, and pinned
  `SUPER+CTRL+V` opens the stock overlay layer (layer 3, namespace len 17,
  geometry `0,0,320,240`, 76,800 changed pixels) with synthetic Escape closing
  it byte-exact. Remaining limits: image entries, `sweep.sh` python3 path,
  owner-exit `persist.sh`, DBus/notifications/tray and a differential
  `behavior.clipboard.transfer` PASS are unverified; that differential gate
  row remains **OPEN** (not re-run as a pass; the compat-behavior script
  reason now records the bounded real-shell text proof).

## 41. Minimal server-side xdg-decoration negotiation (D122)

- **Policy and reference verification:** `zxdg_decoration_manager_v1` v1 +
  `zxdg_toplevel_decoration_v1` v1 are advertised. For every regular xdg
  toplevel Pikes answers the effective mode **`server_side`** (mode value 2),
  matching the pinned Hyprland 0.57.2 policy (`src/protocols/XDGDecoration.cpp`
  `xdgDefaultModeCSD()`/`xdgModeOnRequestCSD()`/`xdgModeOnReleaseCSD()` return
  `SERVER_SIDE`). Verified against the pinned Hyprland 0.57.2 guest parent
  with both minimal and pinned Omarchy configuration through the deterministic
  `examples/wmprobe.rs` client (`lab/compat_court.sh` decoration probes): the
  initial negotiation is `decoration 2` for observe/client/server/unset
  requests; Hyprland emits a fresh `decoration 2` when the client requests
  `client_side` (request differs from effective mode) but not for same-mode
  `server_side` or `unset_mode`; Hyprland does not emit an `xdg_surface`
  configure solely for `set_mode`/`unset_mode` in these probes. Pikes follows
  the protocol's response rule instead: a decoration `configure(server_side)`
  is emitted at creation and only when the effective mode changes (never
  duplicated for unchanged mode), and an `xdg_surface.configure` with a new
  monotonic serial is emitted after the initial configure when `set_mode`/
  `unset_mode` is processed for an already-configured toplevel. This ordering
  and the absence of duplicate decoration configures are documented deliberate
  differences; Pikes never terminates valid clients on mode requests.
- **Compositor-owned treatment (no titlebar/toolkit):** server-side decoration
  means only the existing compositor-drawn **border ring** around window
  geometry/content: in `--wm`, width/colors come from the existing `WmConfig`
  `gaps`/`border` settings (`border_in`/`border_out`, active/inactive solid
  colors) through the existing scene/border machinery, with no new widget
  toolkit, decoration framework or rendering system. Tiled and floating windows
  draw the ring; fullscreen windows suppress the border as before and occupy
  full output geometry. In unmanaged (non-`--wm`) mode no border ring is drawn;
  the negotiated mode is still `server_side` with no titlebar. No titlebar,
  content inset, client content resize or shadow is added beyond the existing
  border/geometry model; the compositor never claims SSD titlebar widgets.
- **Requests/errors:** `get_toplevel_decoration` requires a toplevel without a
  committed buffer/mapped scene entry (else `unconfigured_buffer` code 0),
  rejects a duplicate decoration for the same toplevel with
  `already_constructed` code 1, and emits `configure(server_side)` immediately
  on success. `set_mode(client_side|server_side)` and `unset_mode` always
  resolve to `server_side`; invalid/unknown mode raises `invalid_mode` code 2;
  duplicate/unknown decoration requests are handled safely. Destroying the
  xdg_toplevel before its decoration raises `orphaned` code 3 (tested);
  destroying the decoration removes its record while content remains;
  pre-commit buffer errors and valid client survival are covered by tests.
- **Geometry/pixel oracle and tests:** default
  `tests/surface_hierarchy.rs` now includes
  `xdg_decoration_server_side_negotiation`,
  `xdg_decoration_errors_duplicate_buffer_and_orphan` (invalid mode,
  duplicate, unconfigured buffer, orphaned) and
  `xdg_decoration_border_pixel_oracle_tiled_floating_fullscreen` (single tiled,
  two tiled active/inactive, floating over tiled, fullscreen full-output with
  no border, configured gaps/border/colors installed through the adapter
  socket). `./lab/run surface-hierarchy-court` asserts `decoration_mode=server_side`;
  `lab/compat_court.sh` runs `wmprobe` in all four modes under pinned Hyprland
  and Pikes and records the receipts in its artifacts.
- **Honest non-claims:** no SSD titlebar/toolkit/widgets, no GTK/Qt/Quickshell
  decoration toolkit behavior suite, no floating-window decoration framework
  beyond the border ring, no Xwayland; verification is synthetic guest QEMU
  TCG (pinned Hyprland 0.57.2 + pinned Omarchy config) and software-headless
  oracle pixels, not physical GPU/desktop evidence.

## 42. Authorized per-window capture agent primitive (D129)

- **Scope and non-claims:** explicit, on-demand, authorized capture of one
  regular toplevel window's own committed surface hierarchy through the
  canonical control protocol (`pikes-control` v6, operation `capture`). This
  is a bounded agent primitive, **not a continuous screenshot service**, not a
  graphics engine, not screen recording/streaming, not image encoding/cropping
  in the authority, and not a clipboard/history feature. The authority selects
  the target hierarchy and metadata, validates bounds and completion, and
  forwards an out-of-band descriptor; composition/pixel materialization runs
  in the replaceable presentation worker using existing snapshot/IPC
  machinery. No captured pixel or image hash enters status, diagnose, journal,
  events or logs, and no authority memory/log path stores image pixels beyond
  streaming header/size/hash validation of the worker-written file. GPU-backed
  capture is **not implemented** (honest `capture_unavailable`), no full
  Omarchy shell/Hyprland IPC/Xwayland, and guest evidence is synthetic QEMU
  TCG only.
- **Authorization and capabilities (default deny):** capture requires all of:
  (1) the same-UID private `ctl.sock` peer credential, (2) the peer's
  canonical `/proc/<pid>/exe` matching an explicit controller allowlist with
  the `capture` capability bit, (3) `--wm`/running software or nested
  presenter worker, (4) an unlocked, non-recovering session (`lock_phase ==
  Unlocked` and no lock-active input), and (5) a valid regular mapped toplevel
  target and layout/session preconditions when supplied. Configuration:
  `--trusted-agent-capture PATH` adds `PATH` with the capture capability;
  `--trusted-controller PATH,caps` accepts a closed comma-separated capability
  set (`capture` = bit 1, `input` = bit 2; any other/empty mask or >8 entries
  is rejected at startup; paths are canonicalized). Default is deny with no
  controllers. A `window_id` is a **target identifier, not a permission
  token**; authorization is the explicit controller capability, not the
  ability to name a window. There is no delegated agent identity, per-agent
  identity, token exchange or role model; `authorization.agent_identity =
  not_supported_local_same_uid_only`. **Trust boundary:** executable/UID
  allowlisting among local same-UID processes is not isolation from hostile
  same-UID processes and is not a general agent permission system; capture
  adds an explicit capability and remains session/lock gated. Capability bits
  adds an explicit capability and remains session/lock gated. Capability bits
  and policy are validated before any capture dispatch. The `input` bit is
  implemented by the explicit target-bound input primitive (§43), not by a
  general input-injection op.
- **Protocol, CLI and bounds:** `pikes-control` protocol version **6**
  advertises the eight operations (six frozen plus explicit `capture` and
  `input`; the `capture` `OperationDef` is `read_only:true`, permission
  `authorize_capture`, optional `expected_layout_generation`/
  `expected_hierarchy_generation`/`expected_session_id`; `input` is
  `read_only:false`, permission `authorize_input`, required
  `expected_session_id`, optional `expected_layout_generation`/
  `expected_hierarchy_generation`). Request: `{"protocol_version":6,"op":"capture",
  "window_id":N,"expected_layout_generation":G?,"expected_hierarchy_generation":H?,"expected_session_id":S?}`
  (`window_id` > 0; unknown/duplicate/wrong-type fields and over-400-byte
  requests rejected `invalid_request`). CLI: `pikes capture --window
  WINDOW_ID [--output PATH] [--session ID] [--if-layout-gen G]
  [--if-hierarchy-gen G] [--json] --runtime-dir DIR`. Success response is bounded ≤4 KiB
  (`MAX_CAPTURE_RESPONSE_BYTES`) canonical metadata: `ok=true`, protocol/
  version, `op=capture`, `authority_session_id`, `authority_state_generation`,
  `layout_generation`, `presentation_seq`, `window_id`, `width`, `height`,
  `origin_x` (signed i64), `origin_y` (signed i64), `hierarchy_generation` (u64),
  `format=ppm_p6`, `hash_algorithm=fnv1a64`, `image_hash` (16 lowercase hex
  FNV-1a64 of the complete PPM file), `image_bytes`, `capture_seq` (monotonic
  authority counter), `content_generation`, `geometry_generation`,
  `worker_epoch`, `freshness`, `materializer=presentation_worker`, `layers`,
  `fd_mode=scm_rights`. Errors are canonical `ok=false` responses with
  `error` in `unauthorized`, `locked`, `busy`, `stale_session`,
  `stale_layout_generation`, `stale_hierarchy_generation`, `unknown_window`,
  `invalid_target`, `window_gone`,
  `capture_too_large`, `capture_unavailable`, `invalid_request`; stale
  hierarchy errors carry optional `expected_hierarchy_generation`/
  `current_hierarchy_generation`; failed
  captures carry no image/fd/hash (`capture_unavailable` includes optional
  `freshness=unavailable`). Bounds (D140/§50): output window dimensions
  ≤4096 per axis and ≤8,388,608 pixels (`capture_too_large`), PPM file
  ≤25,165,888 bytes (3·pixels+64; ~24 MiB), worker transient working memory
  ≤~56 MiB (xRGB compose + PPM), max 4 pending captures and 64 MiB aggregate
  pending payload metadata (additional/over-budget → `busy`), 2 s pending
  timeout → `capture_unavailable`, and max 8 configured controllers. `busy`
  also rejects concurrent capture while a WM transaction target is pending. The
  authority allocates a private memfd (`pikes-capture`, CLOEXEC+ALLOW_SEALING)
  and sends the image descriptor once with the response via `SCM_RIGHTS`; the
  CLI with `--output PATH` verifies byte length/hash and writes a mode-0600
  file, failing without a file on mismatch. No continuous capture loop,
  watcher or screenshot service exists.
- **Target and hierarchy semantics:** only a regular mapped xdg_toplevel is a
  valid target (`invalid_target` for non-toplevel/popup/subsurface targets,
  `unknown_window` for unknown/retired/destroyed/reused ids, `window_gone` for
  unmapped/destroyed or missing placed geometry). The captured hierarchy is
  the target toplevel's own committed scene: ordered wl_subsurfaces below the
  root, the root toplevel, subsurfaces above it, and the attached xdg popup
  tree (each mapped popup and its own subsurfaces in parent-relative
  stacking). Every layer is shifted into **window-local content coordinates**
  by subtracting the placed root origin and clipped to the placed window
  geometry region. D159/§68 supersedes that clipping: bounds cover the union
  of visible rects of the root toplevel and every mapped popup/subsurface in
  the hierarchy (placed tile intersected with existing layer clip when
  non-NONE; subsurfaces remain parent-clipped; popups may extend outside the
  parent window). `origin_x/origin_y` are signed window-relative offsets from
  the root placed content origin (negative when popups extend left/up), image
  pixel `(u,v)` maps to window-relative `(origin_x+u, origin_y+v)`, layers are
  shifted by the union minimum for worker materialization, and the full mapped
  hierarchy flattens once through the shared hierarchy helpers. Unrelated
  windows (including overlapping/floating ones), layer-shell panels, other
  surfaces, lock surfaces and compositor-drawn borders/gaps are **excluded**
  (content-only capture; border style cleared). Hidden workspaces are
  supported: placement uses each workspace's authoritative layout and
  retained snapshots. `geometry_generation` equals `layout_generation` at
  request time; fullscreen/move/resize advances geometry generation without
  changing content generation; content-only commits change
  `content_generation` while layout-only changes preserve it.
  `hierarchy_generation` (D159/§68; D168/§74) is a deterministic nonzero
  FNV-1a64 fingerprint over signed bounds origin/size, ordered layer
  identities/geometry (image-local x/y, tile dimensions, src offsets/clip,
  source dimensions) and each layer's committed input-region
  presence/overflow/ordered rectangles; it
  changes on popup map/unmap/reposition, subsurface move/size, root
  geometry/resize/layout geometry, surface replacement or ordered input-region
  presence/overflow/rectangle change and stays stable across
  content-only commits, snapshot/generation changes, worker recovery and
  whole-window desktop placement. Existing lock
  semantics dismiss attached popups on lock engagement, so post-unlock
  captures reflect the remaining toplevel/subsurface hierarchy.
- **Materialization and delivery:** the authority selects the ordered layers
  and their existing retained snapshot storage (copy transport passes snapshot
  descriptor(s)+output fd; arena transport passes arena offsets+output fd) and
  sends existing worker IPC `Capture`/`CaptureArena` with bounded dimensions. A
  software or nested-presenter worker builds views from the existing snapshot/
  arena machinery, composes over opaque black with the existing composition
  helper, writes a raw PPM P6 (`P6\nW H\n255\n` + RGB) image into the
  authority memfd, hashes the complete file with FNV-1a64, and replies
  `Captured { epoch, capture_id, width, height, byte_len, hash }` or
  `CaptureFailed`; `gles`/guest workers reply explicit `CaptureFailed`
  unavailable for their epoch instead of fabricating pixels, and the
  authority rejects in-process/non-software-non-nested presenters as
  `capture_unavailable`. On completion the authority requires matching epoch,
  pending dimensions, file size/header and streamed FNV-1a64 match before
  delivering success and the fd; mismatch becomes `capture_unavailable` with
  no fd. The authority never composes, encodes, decodes pixels for content,
  logs pixels or exposes them in status/journal/diagnose/events; capture
  writes only a bounded journal/event outcome (`requested`/`fresh_worker`/
  `unavailable`/`rejected`, `window_id`, `width`, `height`).
- **Generations and honest freshness:** `content_generation` is a
  deterministic opaque FNV-1a64 fingerprint over the captured hierarchy's
  ordered layer `(connection, surface, generation, snapshot)` identities; it
  changes on content/hierarchy-membership changes and is stable across
  layout/geometry-only placement changes. `geometry_generation` is the
  authority `layout_generation` at request time. `worker_epoch` is the worker
  epoch that materialized the image; `capture_seq` is a monotonic authority
  capture id. `freshness` is `fresh_worker` only when the running worker of
  that exact epoch returned success and the authority validated the complete
  PPM bytes/hash; it is `unavailable` for worker failure/replacement during a
  pending capture, timeout, unsupported GPU/guest/in-process presenter, or
  lock engagement while pending. Freshness is limited to what is proven — the
  captured generation/worker/materializer metadata — and is **not** proof
  the user saw a frame or application presentation success. No capture result
  is fabricated or downgraded silently.
- **Worker failure, recovery and lock:** a request while the worker is
  recovering/unavailable returns `capture_unavailable` + `freshness=unavailable`
  without pixels; a pending capture when the worker is killed/replaced fails
  explicitly the same way and never delivers an fd; the replacement worker's
  epoch restores the accepted scene and a fresh authorized capture succeeds
  with a new `worker_epoch`. Lock `Engaging`/`Locked`/`Lost` (and recovering)
  rejects capture requests with `locked`; lock engagement/takeover/loss fails
  any pending capture closed (`capture_unavailable`, no pixels), and a late
  worker success observed while locked also becomes unavailable. Unlock
  restores authorized capture; no continuous service or pre-lock pending
  delivery survives lock.
- **Tests and courts:** default `tests/capture_window.rs` originally had 8
  tests at D129 (hierarchy-local oracle with inner/overflow subsurfaces+popup
  and exclusion of floating unrelated window/top panel; geometry offsets/gaps/
  borders and fullscreen content-vs-geometry generation; hidden workspace +
  stale layout/session rejection; default-deny/input-only/capture capability,
  CLI mode-0600 PPM hash and capabilities fields; unknown/destroyed/unmapped/
  oversized target rejection; lock engaging/locked/unlocked/lost + recovering
  worker and post-unlock recovery; pending worker failure unavailable then
  recovery; pending lock engagement fail-closed without pixels). D139 adds
  `capture_content_pixel_and_pointer_local_coordinates_correspond`; D140
  raises it to 10 default tests, replacing the oversized case with a
  `4096×2049` edge-subsurface pixel-overage rejection (`capture_too_large`, no
  fd/pixels/healthy connection) and adding the 1920×1080 full PPM oracle with
  bounded idle RSS; plus
  `#[cfg(feature="accelerated-gl")] capture_accelerated_gpu_worker_reports_unavailable_honestly`.
  D159/§68 adds `capture_popup_outside_parent_signed_bounds_generation_lock_and_recovery`
  (left/up and right/down popups, signed bounds/origin, exact PPM oracle,
  unrelated window/panel exclusion, content-only vs hierarchy generation,
  popup reposition/map-unmap, stale hierarchy rejection, overflow
  `capture_too_large`, lock rejection, worker SIGKILL recovery).
  Ignored `tests/capture_court.rs` via `./lab/run capture-court` runs the
  deterministic matrix (fresh `capture-court-1798456908` PASS:
  `backend=software-headless protocol_version=4 format=ppm_p6 hash=fnv1a64
  layers=4 hierarchy_oracle=exact unrelated_floating_window=excluded
  top_panel=excluded hidden_workspace=yes content_generation=changed_on_commit
  stable_on_layout geometry_generation=layout_generation
  freshness=fresh_worker/unavailable materializer=presentation_worker
  fd_mode=scm_rights authorization=default_deny+capability_scoped
  cli_output=mode0600+hash_verified worker_failure=unavailable_then_recovery
  lock=engaging/locked/unlocked/lost_rejected
  no_pixel_log=status+diagnose+journal+events`). D140 fresh
  `capture-court-1798477755` PASS with the same matrix at `protocol_version=5`;
  fresh default suite `test-1798477758` is **422 passed / 0 failed / 39
  ignored**. No pixel leak in status/journal/diagnose/events;
  guest/GPU honest unavailability is covered by the feature-gated accelerated
  test and worker arms.
- **Reverse if:** capture is possible for an unauthorized client, while
  locked, across a session/layout mismatch, or without explicit capability;
  capture exposes unrelated windows, panels, borders/lock content, or pixels
  in authority JSON/logs/status/journal/diagnose/events; freshness claims more
  than worker/epoch/hash validation proves; GPU/guest capture invents pixels
  instead of `unavailable`; a pending capture survives lock or worker failure;
  or capture becomes a continuous screenshot/encoding service on the authority
  hot path.

## 43. Authorized target-bound input agent primitive (D131)

- **Scope and non-claims:** the second explicit agent primitive: one bounded,
  atomic, authorized pointer or keyboard action bound to an explicit stable
  `window_id`, exact authority session and optional layout/geometry
  generation through the canonical control protocol (`pikes-control` v6,
  operation `input`) and CLI (`pikes input`). It is **not** a general input
  stream, workflow engine, text/IME engine, drag/gesture system, global focus
  controller or remote-execution channel; there is no new IPC stack, socket,
  daemon or crate. Input dispatch is owned by the session authority and never
  depends on the replaceable presentation worker. Responses never claim
  content commit, application success, capture freshness or presentation.
- **Authorization and capability (default deny):** `input` requires all of:
  (1) the same-UID private `ctl.sock` peer credential, (2) the peer canonical
  `/proc/<pid>/exe` matching an explicit controller allowlist entry with the
  `input` capability bit (`--trusted-controller PATH,input` or
  `PATH,capture,input`; `--trusted-agent-capture PATH` remains capture-only;
  closed bits `capture`=1, `input`=2; max 8 canonicalized paths; empty/unknown
  masks rejected at startup), (3) exact `expected_session_id` matching
  `authority_session_id` (`stale_session` otherwise; missing/malformed is
  `invalid_request`), (4) an unlocked session where `lock_phase == Unlocked`
  and no lock-active input (engaging/locked/lost/recovering all reject
  `locked` at the authority dispatch root), and (5) optionally exact
  `expected_layout_generation` (`stale_layout_generation` with expected/
  current stamps) and/or exact `expected_hierarchy_generation`
  (`stale_hierarchy_generation` with expected/current hierarchy stamps).
  `ControlPeer.input` is derived at accept time and
  `peer_is_input_controller` uses the same trust helper as capture. Executable
  allowlisting among same-UID processes is not hostile same-UID isolation and
  is not a delegated/per-agent/role permission model; it is not reused
  unmodified as a general permission system. Capability bits and policy are
  validated before dispatch; the authority input path (not the CLI) enforces
  target/session/lock/generation checks.
- **Protocol, CLI and bounds:** `pikes-control` protocol version **6**
  advertises eight operations (six frozen plus `capture` and `input`). The
  `input` `OperationDef` is `read_only:false`, permission `authorize_input`,
  `requires_expected_layout_generation:false`, `requires_expected_session:true`,
  response bound `MAX_INPUT_RESPONSE_BYTES=4096`. Request: `{"protocol_version":
  6,"op":"input","window_id":N,"expected_session_id":S,
  "expected_layout_generation":G?,"expected_hierarchy_generation":H?,"action":{...}}` where `window_id > 0`,
  `expected_session_id` is required 1..=64 alphanumeric bytes, and `action` is
  a closed object with no unknown/duplicate keys or wrong types:
  - `{"action":"pointer_move","x":i32,"y":i32}` — signed window-relative
    coordinates (`|coord| <= MAX_SURFACE_DIM` parse bound; must be inside the
    target hierarchy's signed bounds `[origin_x, origin_x+width)` /
    `[origin_y, origin_y+height)` at dispatch)
  - `{"action":"pointer_click","x":i32,"y":i32,"button":u32}` — signed
    window-relative coordinates; atomic press+release; explicit valid evdev button code
    `<= MAX_BUTTON_CODE` (CLI default left=272; aliases left/right/middle/side/extra/forward/back/task)
  - `{"action":"pointer_axis","x":i32,"y":i32,"axis":"vertical"|"horizontal",
    "value":i32}` — signed window-relative coordinates, nonzero bounded integer value (`|value| <= MAX_AXIS_VALUE`)
    converted to `f64` and validated by `InputState::validate_axis`
  - `{"action":"key","keycode":u32,"modifiers":u32}` — keycode
    `1..=MAX_KEYCODE`, optional depressed modifier mask `0..=0xff` (default 0);
    atomic key tap only (press+release), never raw text in a `key` action.
  - `{"action":"text","keys":"...","sequence":"..."}` — D189/§90 bounded
    layout-independent text resolved outside the authority: `keys` is the
    distinct allowed character table in first-occurrence order and `sequence`
    is the ordered alphabet-index sequence (`A-Za-z0-9-_`) into that table;
    total reconstructed UTF-8 bytes ≤64, unsupported controls rejected.
  CLI: `pikes input --window WINDOW_ID --session ID [--if-geometry-gen G |
  --if-layout-gen G] [--if-hierarchy-gen G] [--runtime-dir DIR] [--json]
  (move X Y | click X Y
  [--button left|right|middle|side|extra|forward|back|task|CODE] | axis X Y vertical|horizontal VALUE |
  key KEYCODE [tap] [--modifiers MASK] | text STRING)`. `text STRING` is a
  CLI-side resolver (1..=64 UTF-8 bytes; newline/tab map to Return/Tab;
  unsupported control characters, empty/oversized payloads and `--modifiers`
  are rejected before the socket), sends one atomic `text` request independent
  of the human keyboard layout and stops on first error; invalid CLI arguments
  fail before the socket, and exit 0 only when all responses are `ok:true`. A
  success response is bounded ≤4 KiB canonical metadata:
  `ok`, protocol/version 7, `op=input`, `authority_session_id`,
  `authority_state_generation`, `layout_generation`, `presentation_seq`,
  `window_id`, `input_action` (closed kind label), `status`, `dispatched`,
  `dispatched_events`, `input_seq` (monotonic bounded authority counter),
  `content_generation` (pre-dispatch target hierarchy content fingerprint using
  the shared capture helper), `geometry_generation` (authoritative
  `layout_generation` at acceptance), `hierarchy_generation` (pre-dispatch
  window-relative hierarchy geometry and committed input-routing fingerprint
  from the same `capture_hierarchy_layers` result as capture; D168/§74),
  `delivery` (`dispatched` when events were enqueued, else `none`), `acceptance`
  (`unconfirmed`; application acceptance is never claimed) and, for `text`,
  `text_chars` (bounded character count). Errors use the canonical error envelope
  with `op=input` and existing closed codes: `unauthorized`, `stale_session`,
  `locked`, `stale_layout_generation`, `stale_hierarchy_generation`,
  `unknown_window`, `invalid_target`,
  `window_gone`, `not_focused`, `no_target`, `invalid_action`,
  `invalid_request`, `unsupported_version`, `state_rejected`; stale hierarchy
  errors include optional `expected_hierarchy_generation`/
  `current_hierarchy_generation`.
- **Target identity and pointer semantics:** `window_id` resolves only through
  the authority's stable monotonic never-reused identity table; unknown/
  retired/destroyed targets reject `unknown_window`, unmapped targets or
  missing placed geometry `window_gone`, non-toplevel ids `invalid_target`
  (popups/subsurfaces are members of the owning toplevel hierarchy, not
  separately addressable ids). The target must be a mapped regular toplevel
  present in the committed scene with a live hierarchy. Signed window-relative
  `(x,y)` is validated inside the target hierarchy's signed capture bounds
  (`origin_x <= x < origin_x+width`, `origin_y <= y < origin_y+height`) and
  mapped to output `(placed.x + x, placed.y + y)` with checked arithmetic and
  `MAX_POINTER_COORD` bounds from the **current authoritative placement**
  (recomputed from `placed_node` every request, so a window that moved on the desktop —
  swap/workspace/layout — still receives a window-local click at its new
  position while a request pinned to the old layout generation rejects
  `stale_layout_generation`; negative coordinates route to popups extending
  left/up with popup-local coordinates while points outside hierarchy bounds
  reject `invalid_target`). Before any pointer state mutation a read-only
  authority hit test at the mapped desktop point must resolve to a surface in
  the same target hierarchy root (and same target client connection); a
  higher window, fullscreen window, layer-shell panel/overlay, hidden workspace
  or another window's popup grab rejects `no_target` instead of redirecting or
  moving the pointer. The target client must have live pointer resources,
  otherwise `no_target` is returned before state mutation. Pointer actions
  reuse the existing authority move/click/axis path (focus/delta computation,
  enter/leave/motion/button/axis events, serial provenance); a click is atomic
  move + press + release, and if the press is consumed by existing popup-grab
  dismissal it reports `status=consumed`, does not send a release and does not
  claim button dispatch. On an early failure after a pointer move the previous
  pointer position is restored best-effort; the pointer is never left on a
  wrong window without a click. Moving the pointer away from a previously
  hovered other window necessarily emits the normal pointer-leave notification
  to that window; no button/key input is ever redirected to it. Content-only
  redraws/animation (including through a recoverable worker cycle) do not
  bump layout/geometry generation and keep `hierarchy_generation`, so they do
  not invalidate a generation-pinned window-local click; target placement
  changes do, while popup map/unmap/reposition and subsurface move/size change
  `hierarchy_generation` and invalidate an old `expected_hierarchy_generation`
  (`stale_hierarchy_generation`).
- **Keyboard semantics:** a key tap verifies the target client has live
  keyboard resources and that the authority's effective keyboard focus
  belongs to the target window hierarchy root (including a grabbing popup of
  that target); focus owned by another window, a popup grab of another window,
  or an exclusive top/overlay layer rejects `not_focused` with no key event to
  either client (no focus change or redirection). A grabbing popup of the
  target receives keyboard focus under the existing hierarchy topmost grabbing
  popup rule; exclusive layer focus is never bypassed. Each tap is atomic:
  requested depressed modifiers are temporarily sent in `wl_keyboard.modifiers`
  to the target client's keyboards, key press (user-action serial provenance)
  and release (`KeyboardKeyRelease` provenance, accepted only by clipboard/
  primary selection and never by popup grabs) are enqueued directly with
  authority serials, and the authority's current physical modifier state is restored and
  sent even on a partial error, so no client or physical modifier state is
  left changed. Agent key taps are deliberately **not** interpreted as WM
  keybindings/shortcuts: the default/configured binding table never consumes
  or triggers an action for an authorized agent tap (e.g. Alt+q is delivered
  as key input and does not close the window; layout generation is unchanged).
  Popup Escape dismissal is likewise not applied to agent taps; pointer click
  dismissal semantics remain unchanged. Duplicate/limit key state rejects
  `state_rejected`; no key remains held after a tap.
- **Lock, worker recovery and stable identity:** lock rejection is enforced at
  the authority dispatch root for every input action across engaging, locked,
  lost and any non-unlocked phase (`locked`). Lock transitions bump layout
  generation, so generation-pinned requests from before lock become stale
  after unlock; no held agent key/button/modifier/queue state survives lock
  or unlock, and no input is delivered while locked. Input works while the
  presentation worker is recovering/degraded or replaced because dispatch,
  focus, serials, placement and hierarchy are authority-owned; `window_id` and
  target hierarchy remain stable across worker epochs and input neither waits
  for nor triggers presentation. `input` does not bump layout generation
  (normal pointer/click focus updates bump authority state generation only)
  and never queues or blindly replays uncertain delivery: exactly one bounded
  atomic action is attempted per request synchronously.
- **Truthful feedback vocabulary:** responses separate (a) authority
  acceptance (`ok:true`), (b) input protocol events actually enqueued to the
  intended target client's resources (`dispatched` bool, `dispatched_events`
  count of input protocol event calls — enter/leave/motion/button/axis/key/
  modifiers, excluding pointer frame batching — and `status=dispatched` when
  count>0, `accepted` for authority acceptance with zero client events e.g. a
  no-op move already at the point, `consumed` for popup-dismiss consumption
  with no button event), from (c) target content commit/capture/presentation
  (`content_generation` is pre-dispatch and advances only when the client later
  commits new content; `geometry_generation` is acceptance layout generation;
  callers check later via `capture`/`inspect`/`events`). Missing seat resources
  return an explicit error (`no_target`) and never claim dispatch; no
  application-level success or presentation is claimed.
- **Audit/redaction:** the bounded journal adds closed
  `JournalKind::AgentInput` with `AgentInputOutcome` (`dispatched`/`accepted`/
  `consumed`/`rejected`) and closed `InputActionKind` plus `window_id` only.
  Events expose `kind=agent_input`, `outcome`, `input_action`, `window_id`;
  no raw keycodes, coordinates, button codes, modifier masks, text, clipboard,
  pixels or credentials enter journal, events, status, diagnose or logs.
  `input_seq` is monotonic bounded u64; journal ring bounds apply.
- **Tests and courts:** default `tests/agent_input.rs` has 8 tests covering
  default-deny/capability/capabilities honesty; pointer window-local mapping,
  focus isolation, occlusion rejection, layout swap moved-window mapping,
  stale generation, content redraw non-invalidation and accepted-zero-event
  move; popup grab serial provenance/pointer routing/keyboard focus/
  dismissal consumption; WM shortcut bypass, modifier restore and exclusive
  layer focus rejection; all invalid bounds/session/version/destroyed/
  unmapped/no-seat rejections; lock engaging/locked/unlocked/lost with stale
  generation after unlock; worker recovery identity/content/geometry and
  redacted journal/events; CLI JSON/human/text convenience and argument
  bounds. D159/§68 adds
  `agent_input_popup_outside_parent_signed_target_and_hierarchy_generation`
  (negative signed popup click with popup-local coordinates, content-only
  animation preserving hierarchy_generation, popup reposition stale/current
  hierarchy precondition, out-of-bounds `invalid_target`, unrelated layer
  occlusion `no_target`, lock capture/injection rejection and worker recovery
  preservation) plus CLI `--if-hierarchy-gen`, signed coordinate, default
  left=272 and symbolic button alias coverage. Ignored `tests/agent_input_court.rs` runs via
  `./lab/run agent-input-court`. These are software-headless lab contracts,
  not physical input-device or production-session evidence.
- **Reverse if:** unauthorized/cross-session/stale/unknown/destroyed/locked/
  occluded/exclusive-layer input is delivered; another window ever receives
  agent input or focus is changed to it; a window-local action is pinned to old
  desktop coordinates or content redraw/animation invalidates a valid click;
  worker replacement loses identity or blocks input; popup grab serials or
  popup/exclusive focus semantics are weakened; temporary modifiers remain
  changed or keys stay held; agent taps trigger WM shortcuts; raw keycodes/
  coordinates/buttons/text appear in journal/status/diagnose/events/logs; or
  the response claims commit/application/presentation success instead of
  dispatched events and pre-dispatch generations.

## 44. Real GTK3/Qt6 application workload court (D133)

- **Scope:** bounded, deterministic, ignored court
  `tests/real_apps_court.rs` (single `#[ignore]` test
  `real_apps_court_matrix_summary`, run only via
  `./lab/run real-apps-court`, timeout
  `PIKES_REAL_APPS_COURT_TIMEOUT=420`) exercising **real unmodified toolkit
  processes** over real Wayland connections under the Pikes production
  authority (`--wm` + `--trusted-controller PATH,capture,input`) on
  software-headless. Fixtures `tests/fixtures/gtk_app.c` (GTK3 3.24.52, C) and
  `tests/fixtures/qt_app.cpp` (Qt6Widgets 6.12.1, C++) are embedded with
  `include_str!`, written into `sess.runtime_dir/fixtures/` (executable
  runtime filesystem under `/lab/run`, never `/tmp` noexec or the read-only
  repository) and compiled offline inside the bounded container with the
  pinned `/usr/sbin/gcc` + `pkg-config gtk+-3.0` and `/usr/sbin/g++`
  (`-fPIC -pie`) + `pkg-config Qt6Widgets`. No network, no Python, no new
  Cargo crate, no image/package change. The court asserts compiler/
  pkg-config/compile success and prints the exact toolkit versions. This is
  real GTK3 + real Qt6 client evidence only: **NOT Chromium, Firefox,
  Electron, nested/parent-hidden or physical GPU/presentation** (no browser is
  pinned in the image; those gates remain NOT RUN).
- **Fixtures and deterministic geometry:** both fixtures are fixed-size
  frameless `300x220` windows on separate workspaces (each owns a
  deterministic 320×240 output tile), use clean `env_clear()` environments
  with `WAYLAND_DISPLAY`/`XDG_RUNTIME_DIR` pointing at the session runtime,
  `XDG_SESSION_TYPE=wayland`, `LANG/LC_ALL=C.UTF-8` and toolkit backends
  (`GDK_BACKEND=wayland GDK_GL=disable GDK_SCALE=1 NO_AT_BRIDGE=1`;
  `QT_QPA_PLATFORM=wayland QT_WAYLAND_DISABLE_WINDOWDECORATION=1
  QT_QUICK_BACKEND=software QT_OPENGL=software QT_SCALE_FACTOR=1`). GTK:
  `GtkFixed` entry (20,20,220,32), Submit (20,64,120,32), Open Menu
  (160,64,120,32), Animate (20,120,120,32), drawing area (160,120,120,60);
  app_id `pikes-gtk-fixture` (`g_set_prgname`). A real `GtkMenu` popup is
  opened with `gtk_menu_popup_at_widget` using the saved button-press event
  serial and deterministic CSS (`menu` padding/margin/border/shadow zero,
  `min-width:140px`; `menuitem` min-height 30px/padding zero); inspected
  scene layer for the popup gives window-local rect x=160,y=98,w=141,h=60
  (captured surface `153x72`; items at y offsets 0 and 30, 141×30 each); on
  map it calls `gtk_menu_shell_select_first(menu, TRUE)`; a delivered Down
  deterministically moves selection from Option Alpha to Option Beta and
  Return activates Option Beta (D178 corrected the D133/D177 assertion that
  expected Option Alpha after Down; that only passed accidentally under the
  old minimal keymap, whose highest keycode 116 made GTK's keybinding
  reverse lookup skip Down). Qt: `QWidget` with
  `Qt::FramelessWindowHint`, Fusion style, `QLineEdit` (20,20,220,32), Submit
  (20,64,120,32), Animate (20,120,120,32), color swatch (160,120,120,60)
  with a 50 ms `QTimer` toggle; `setDesktopFileName("pikes-qt-fixture")`
  gives app_id `pikes-qt-fixture`. Both write bounded state logs (flushed)
  to a `--log PATH` under the test runtime directory (`ready`, `entry=...`,
  `submit=...`, `menu-mapped`, `menu-geometry`, `menu-activated=...`,
  `animation=...`; `qt-ready`, `qt-entry=...`, `qt-submit=...`,
  `qt-animation=...`). Application logs are the independent behavior oracle;
  Pikes status/diagnose/journal/events/control responses never contain typed
  sentinel text or keycodes/coordinates/buttons.
- **Scenarios (all PASS, 10/10):** (1) real GTK3 window discovery via
  `inspect workspace`, capture metadata/PPM hash sanity, authorized
  target-bound agent click/type/click form fill with exact app log and
  pre-dispatch `content_generation`/stable `geometry_generation`; (2) real
  GTK `GtkMenu` popup capture layers 1→2, deterministic pointer click on
  Option Alpha, second popup grabbing keyboard focus (verified
  `keyboard_focus == pointer_focus ==` popup surface key) with targeted
  Down moving the select-first item Alpha to Beta and Return activating
  Option Beta, and outside-click dismissal reporting
  `status=consumed` with zero dispatched events; (3) real Qt6 form fill/
  click plus real toolkit clipboard interoperability GTK→Qt and Qt→GTK via
  targeted Ctrl+A/C/V key taps and real `wl_data_device` selection; (4)
  continuous ~50 ms GTK and Qt animation does not invalidate agent input or
  layout generation (stable `geometry_generation`, changing
  `content_generation`, capture works, clean stop); (5) worker SIGKILL
  mid-task preserves both real application PIDs/connections/`window_id`s and
  partially typed state, continued input and Submit work without app
  reconnect/relaunch; (6) closing/relaunching the GTK app rejects the old
  target (`unknown_window`/`window_gone`) without crash, new `window_id`
  differs, old target remains rejected, new target works; (7) trusted lock
  engage/locked rejects agent input (`locked`) and capture with app logs
  unchanged, apps stay connected/alive, authenticated unlock preserves app
  state and allows fresh input/capture while old generation-pinned requests
  reject `stale_layout_generation`; (8) redaction/no-raw-leak scans of
  status/diagnose/journal/events/inspect/control responses with the `agent_input`
  journal events containing only outcome/action kind/window_id; (9)
  Chromium/Firefox/Electron/nested/physical gates explicitly NOT RUN and
  labeled software-headless in the printed summary/artifact.
- **Toolkit compatibility clarification (D133):** real GTK3/Qt6 clipboard
  `set_selection` uses the most recent keyboard serial, which for an atomic
  agent key tap is the **release** serial. Pikes now tags key releases with
  `SerialProvenance::KeyboardKeyRelease` accepted only by clipboard/primary
  selection (`is_clipboard_action`), never by popup grabs/focus-enter
  (`is_user_action` unchanged); D135 allows a bounded same-action selection
  burst (max 4) while popup grabs remain strictly single-use. See D133 and
  `docs/evidence.md`.
- **D141 update (current, test-only, software-headless):** the court now has
  a second ignored test
  `real_gtk_layer_shell_bar_menu_submenu_recovery` using a new real GTK3 +
  `gtk-layer-shell 0.10.1` fixture `tests/fixtures/gtk_layer_bar.c` compiled
  offline with gcc/pkg-config (`gtk-layer-shell-0 gtk+-3.0`). The fixture
  creates a Top layer namespace `pikes-gtk-layer-bar` (len 19), anchors
  top+sides (13), requested 0x24, exclusive zone 24, keyboard OnDemand (2),
  configured 320x24, with a real `GtkMenu` (`One`, `More` with a real submenu
  `Sub A`/`Sub B`) via `gtk_menu_popup_at_widget` and bounded app-log oracle.
  The test verifies layer configure/layout/usable area `0,24,320,216`, exact
  bar pixels `#203040`/button `#2e7d32`, menu scene `surface 1:5 x=16 y=24
  140x60 stack=1`, submenu scene `1:6 x=140 y=54 180x60 stack=2
  constrained=yes`, item geometry from the app log and scene placement,
  pointer/keyboard grab focus, activation `menu-activated=one` and
  `submenu-activated=sub-b`, item/Escape/outside-click dismissals, 5 menu
  opens/closes and 2 submenu maps/closes, popup removal, byte-exact bar-only
  pixels, no resurrection, focus return, and hidden-scene worker SIGKILL
  recovery (`epoch 1->2`, worker 98->134, accepted/active/connection ids 1,
  byte-exact restored pixels/scene, post-recovery `Sub B` activation). Fresh
  artifact `real-apps-court-1798481392` PASS includes the existing matrix
  summary 10/10 (`elapsed_ms=3379`) plus `real-apps-court-layer-bar.txt`:
  `layer-bar PASS backend=software-headless
  toolkits=gtk3-3.24.52+gtk-layer-shell-0.10.1 bar=320x24 zone=24 menus=5
  popup_layers=2 recovery_epoch=1->2 elapsed_ms=1743`. No production change;
  `gtk-layer-shell` requests width 0 for left+right anchors and Pikes
  configures 320x24. Non-claims: synthetic software-headless, real toolkit
  fixture only (not waybar/Quickshell/Mousepad/Chromium), no physical GPU;
  no full layer-shell/toolkit coverage. See §51 and D141.
- **Reverse if:** the court drops real processes/connections, fakes application
  oracle logs, weakens popup-grab/focus/serial/lock invariants, claims
  Chromium/Firefox/Electron/nested/physical evidence, leaks raw input text or
  pixels into Pikes logs/responses, or requires new crates/packages/network.

## 45. Optional pinned Chromium browser layer and real Chromium workload court (D134–D135)

- **Layer contract:** `./lab/run browser-image [--force]` is the only network
  phase for the optional browser workload layer. It verifies the pinned
  primary image against `lab/image.lock`, builds `chromium 159.0.8154.112-1`
  from the pinned Arch snapshot `2026/12/20` in a bounded root container
  (4 GiB/2 CPU/256 PIDs, 1200 s timeout, private home/runtime/out), removes and
  checks absence of Python, verifies `/usr/bin/chromium --version`, and writes
  receipts (`packages.txt`, `browser-packages.txt`, `chromium-version.txt`,
  `binary-sha256.txt`, `sizes.txt`, `build-info.txt`) plus `lab/browser.lock`
  and `lab/browser-packages.lock` (369 locked packages; 10 added over the
  359-package primary image). The tag is
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell-wlclipboard-browser-chromium159.0.8154.112`
  (id `sha256:b5ca6518757d4a1892ca777984dbe000cfed02ab8350d16dfed7396c53617fb8`,
  base `sha256:bb5a270e…`). Primary `PIKES_IMAGE_TAG`/`lab/image.lock`/
  `lab/image-packages.lock` and compat Hyprland pins are unchanged.
  `./lab/run browser-court` runs offline (`--network=none`) in a bounded
  `1000:1000` container using the browser image as the test image with the
  repository read-only and 600 s timeout; missing/mismatched lock/image is
  SKIP/FAIL before test execution.
- **Court contract:** ignored single test
  `tests/browser_court.rs::browser_court_matrix_summary` (`./lab/run
  browser-court`) launches the real unmodified `/usr/bin/chromium` process
  (no fixtures replacing Chromium) with a clean env, unique runtime/profile
  dirs and the deterministic local page `tests/fixtures/chromium_page.html`
  (`file:///pikes/tests/fixtures/chromium_page.html`, inline CSS/JS, no
  external resources/fonts/network), `--ozone-platform=wayland`, fixed
  `320x240` window/output, `--disable-gpu --disable-gpu-compositing` and
  `--no-sandbox --test-type` (test-only: bounded cap-drop/no-new-privileges
  container needs `--no-sandbox`; `--test-type` suppresses the unsupported-
  flag infobar that otherwise shifts the viewport and is never a production
  Pikes setting). The page owns deterministic controls and updates
  `document.title` plus a Chromium stderr console sentinel as the
  application-state oracle; Pikes exposes the bounded untrusted title
  metadata via `inspect workspace` (not journaled) and otherwise reports
  only captures/control responses. The court prints the exact Chromium
  version and launch arguments in summary/artifacts.
- **Scenarios (all PASS 9/9, `browser-court-1798462657`, elapsed 5,875 ms,
  peak 158,650,368 B, oom_kill=0):** (1) startup/window map/geometry/capture:
  one 320x240 toplevel with deterministic path-derived app_id, page-ready
  title, nonzero PPM P6 capture/hash, no extra windows; (2) target-bound
  agent form fill/submit: window-local click/type/click updates the page
  state exactly, `dispatched`/event counts truthful, unrelated fixture gets
  nothing, content generation changes while geometry generation is stable;
  (3) native `<select>` popup: click opens a separate Chromium popup layer
  (capture layers 1→2, scene popup layer rect 16,126,160x50), targeted
  keyboard Down+Return selects `Beta` and hash changes, windows unchanged;
  an in-page custom menu pointer selection is also verified; (4) clipboard
  interoperability: Chromium Ctrl+A/Copy text is read by real `wl-paste
  --no-newline`, real `wl-copy` text pasted via Ctrl+V updates Chromium,
  with no raw clipboard text in Pikes status/diagnose/journal/events; (5)
  continuous animation keeps input accepted, layout generation stable and
  captures working; (6) presentation-worker SIGKILL mid-task: partial input
  preserved across the new worker epoch, Chromium PID/connection/`window_id`
  unchanged, typing completes, Submit and capture work without relaunch and
  pre-kill clipboard selection still pastes; (7) stale target lifecycle:
  terminated Chromium window id rejects input/capture with
  `unknown_window`/`window_gone`, relaunch gets a distinct id, old remains
  rejected, new target works; (8) lock mid-task: engaging/locked rejects
  input (`locked`) and capture, Chromium stays alive/connected with state
  preserved, unlock allows fresh generation input and rejects pre-lock
  pinned requests `stale_layout_generation`; (9) redaction/no-pixel logging
  and explicit non-claim labels.
- **Production compatibility fix (D135):** real Chromium sets both primary
  and clipboard selections with the same Ctrl+C user-action serial. Pikes'
  `SerialGrant` remains bounded (`MAX_SERIAL_GRANTS=32`), popup grabs remain
  strict user-action-only strictly single-use, `FocusEnterClipboard` remains
  single-use, wrong-connection/seat/target/lock/focus checks are unchanged;
  genuine user-action serials may authorize at most
  `MAX_SELECTION_SERIAL_USES=4` selection updates for the same
  connection/seat/focused surface, then are removed. Unit/integration tests
  cover bounded reuse, over-bound rejection and popup-grab rejection after
  selection use. Measured fresh: authority 37,947/38,600 SLOC, stripped
  3,677,928/3,680,000 B, deployment 4,293,104/4,300,000 B; no ceiling revision.
- **D141 update (current, test-only, software-headless):** an additional
  capture-driven form + menu scenario (after Scenario 3, total 10/10) captures
  a fresh 320x240 Chromium frame and discovers controls from pixels instead of
  scripted coordinates. Pure observation helpers (`CapturedPixels`,
  `PixelRect`, 4-connected `find_solid_color` with ±8 per-channel tolerance,
  `detect_dark_border`, `assert_detected_dims`, `assert_solid_density`,
  `rect_pixel_diff`) detect the dark input border, blue submit button,
  green custom toggle and beta row `#cccccc` in the right-half region with
  defensive size/density checks. The scenario types `CaptureDriven7`, waits
  for title `name=CaptureDriven7` plus localized input-rect pixel diff, clicks
  the detected submit center and waits for `submit=CaptureDriven7` plus
  capture hash/content change, opens the custom menu via the detected toggle,
  clicks the detected beta center and waits for `custom=Two` and beta pixels
  gone; it also verifies unrelated window keys/buttons/enters unchanged,
  `keys_down`/modifiers 0 and no raw-text leak. Final detected coordinates:
  `input=(125,30) submit=(65,70) toggle=(234,110) beta=(234,171)`. No
  production change and no new dependency. Fresh artifact
  `browser-court-1798478670` PASS, `scenarios=10/10`, `elapsed_ms=6367`,
  `chromium_version=Chromium 159.0.8154.112 Arch Linux`, native select PASS,
  `agent_input_events=10`, `typed_key_events=48`, `chromium_rss_kib=212488`,
  `container_memory_peak=235200512`, oom 0; earlier
  `browser-court-1798478610` PASS (before moving Scenario 2b after Scenario
  3). Recorded `fmt-1798478602`, `fmt-1798478666` and `clippy-1798478606`
  PASS. Non-claims: fixed local fixture page, software-headless 320x240, one
  Chromium; detection depends on the fixture's documented CSS colors within
  ±8 plus size/density checks; not Firefox/Electron/general browser/GPU/
  nested/physical and no full menu item automation beyond the fixture. See
  §51 and D141.
- **Non-claims:** software-headless, one fixed local file page, one Chromium
  version, fixed 320x240 geometry, no general browser/desktop/video/media/
  Web-Store/drop-in compatibility, no Firefox or Electron, no nested/
  parent-hidden, no physical GPU/DRM/KMS/scanout or physical input/seat/login
  evidence. Chromium's own process stderr/console artifact is app-side
  oracle metadata and may contain the page's test sentinel; Pikes
  status/diagnose/journal/events/control responses contain no raw typed text,
  clipboard payload, keycodes, coordinates or pixels.
- **Reverse if:** the optional layer changes primary/compat pins, adds
  Python/new crates/network during court execution, weakens sandbox/cap-drop/
  lock/serial invariants beyond the bounded `--no-sandbox --test-type`
  test-only rationale, fakes Chromium success from Pikes responses, claims
  Chromium coverage beyond the executed local file-page scenarios, or leaks
  raw input/clipboard/pixels into Pikes logs/responses.

## 46. Dedicated extended primitives campaign (`./lab/run primitives-campaign`, D136)

> **Schedule superseded by D152 (§62):** this §46 D136 four-court schedule
> (input 30k/capture 25k/clipboard 25k/lock_hidden 20k) remains the historical
> contract record. D152 keeps the 100,000-recovery union and rebalances it to
> five 20,000-recovery sub-courts by adding `boundary_shell_protocols` for the
> D146–D151 boundaries; the full revised 100,000 run **PASSED** under D152
> (`primitives-campaign-1798499885`, `-1798500243`, `-1798500593`,
> `-1798500944`). See §62 for the revised schedule/receipt/invariants.

The dedicated primitives campaign is a separately invoked, `#[ignore]`
integration target (`tests/primitives_campaign.rs`, `./lab/run
primitives-campaign`) that runs **100,000** deterministic seeded recoveries
across four sub-courts exercising the security/resource-ownership boundaries
added by the control-plane v5 agent primitives and clipboard/lock paths. It is
not part of `./lab/run test`; the existing `tests/faults_extended.rs` suites
(including the integrated 100,000-recovery suite) are unchanged and remain
separately runnable. Each scheduled recovery performs exactly one
presentation-worker `SIGKILL` and verifies the new epoch/running state, keeping
a long-lived session per sub-court (not one fresh session per iteration).

### Schedule and sharding

| Sub-court | Recoveries | Focus |
|---|---:|---|
| `primitive_input` | 30,000 | two real tiled Wayland clients; authorized target-bound pointer/key actions with truthful `status`/`dispatched`/`dispatched_events`/generation metadata; seeded rejections (`stale_session`, `stale_layout_generation`, `unknown_window`, `invalid_target`, `not_focused`, `unsupported_version`, `invalid_action`, `invalid_request`, hidden-workspace); no wrong-window delivery; worker-independent delivery during paused recovery; stable window/connection ids and accepted connections; post-recovery targeted delivery; post-recovery layout bump proving pre-kill generation-pinned requests reject; journal redaction. |
| `primitive_capture` | 25,000 | authorized per-window hierarchy capture via out-of-band memfd/`SCM_RIGHTS`; exact PPM oracle, `fresh_worker`/`worker_epoch`, stale session/layout, unknown/destroyed/unmapped/invalid/invalid-request/unsupported-version/locked rejections; hidden-workspace capture with retained hierarchy and hidden input rejection; recovering-worker `capture_unavailable` without fabricated pixels/fd; post-recovery capture with new epoch; no pixel/hash logs; FD/RSS bounds. |
| `primitive_clipboard` | 25,000 | real clients' `wl_data_device` + primary selection driven by authorized control-plane input serials; focus-change offer refresh; exact fd payload transfers (periodic); bounded same-action serial reuse (`MAX_SELECTION_SERIAL_USES=4`, over-bound silent rejection); wrong-connection/wrong-seat rejections; single-use focus-enter grants; owner disconnect clearing; lock clearing/rejection and post-unlock fresh serial/old-serial stale; selection preservation across worker recovery; no raw payload in Pikes status/diagnose/journal/events. |
| `primitive_lock_hidden` | 20,000 | trusted lock transitions combined with target-bound input/capture/clipboard rejection in engaging/locked phases; worker kill while engaging/locked (idle or paused restore); lock phase/scene/connection preservation; secure-blank/lock-color recovered-frame checks (forbidden-frame counting); unlock ordinary-frame restore and fresh generation input/capture/selection; stale pre-lock generation/serial rejection; hidden-workspace capture/input separation on an ordinary scene. |

The union totals exactly 100,000 expected recoveries. Sharding is deterministic
over global schedule indices via `PIKES_PRIMITIVES_SHARD` /
`PIKES_PRIMITIVES_SHARDS` (default `0`/`1`): each sub-court schedule is
partitioned by `global_index % shards == shard`, so shard receipts must sum to
the full schedule. Every recovery is keyed by its global index and a seeded
`SplitMix64` stream derived from a fixed base seed printed in the receipt.
`PIKES_PRIMITIVES_MAX_SECONDS` (default `0` = unlimited) stops after the
current recovery with an `INCOMPLETE` non-zero receipt; `PIKES_PRIMITIVES_CAMPAIGN_TIMEOUT`
(default 3600) bounds each lab command.

### Receipt

The test writes `primitives-campaign-shard-<S>-of-<N>.json` to
`PIKES_ARTIFACT_DIR` (the lab command copies it to the run artifact
directory). Receipt fields: `suite=primitives`, `status` (`PASS`/`FAIL`/
`INCOMPLETE`), `profile`, `seed_base`, `shard`, `shards`, `max_seconds`,
`wall_ms`, `campaign_total_recoveries=100000`, `expected_recoveries`,
`completed_recoveries`, `remaining_recoveries`, zero-invariant totals
(`forbidden_frames_total`, `reconnect_events_total`, `raw_leak_events_total`,
`wrong_target_events_total`, `stale_completion_accepts_total`), `non_claims`,
and per-court blocks with `status`, `expected`, `completed`, `remaining`,
`sessions`, `wall_ms`, separate latency histograms (`detect_us`,
`recover_us`, `verify_after_detect_us`; detection time is measured separately
from time to the first verified post-recovery operation/frame), `trend`
(post-warmup FD/RSS min/max/span/growth and sample count), and named
`counters` for every exercised branch. Bounded console summaries use
`PIKES-PRIMITIVES ...` lines and a final
`primitives-campaign: suite=primitives shard=S/N status=...` line. Receipts do
not include raw input payloads, clipboard bytes, keycodes, coordinates or
pixels.

### Invariants

- Every iteration performs one worker `SIGKILL` (varied idle kill, kill while
  a commit/capture/input/selection is active, and paused restore where the
  lab-hooks faults allow) and verifies a new epoch reaching `running`.
- Authority-owned state is preserved across worker recovery: window ids,
  client connection ids/`accepted_connections`, focus/layout/workspace state,
  lock phase, selection ownership/offers. No client reconnects are accepted;
  `reconnect_events_total` must be 0.
- Rejections never deliver to the wrong window/client and never fabricate
  success; authorized responses report truthful status/dispatched/event
  counts/generations and never claim commit or presentation.
- Stale pre-kill generation-pinned requests and stale selection serials reject
  after recovery and after unlock; no stale worker completion is accepted.
- Lock phases reject target-bound input, capture and selection updates and
  clear serial grants; unlock restores ordinary input/capture/selection and
  requires fresh generations/serials. Hidden-workspace capture retains the
  hierarchy while input to a hidden target rejects without redirection.
- No raw keycodes/coordinates/clipboard payloads/PPM pixels leak into Pikes
  status/diagnose/journal/events; `raw_leak_events_total` must be 0.
- Recovered frames never show forbidden pre-lock or wrong-window content;
  `forbidden_frames_total` must be 0.
- Post-warmup FD counts stay bounded (constant per long-lived session) and RSS
  span/growth stay within recorded per-court bounds; peak FD/RSS and sample
  counts are recorded.
- A `PASS` receipt requires `completed_recoveries == expected_recoveries`,
  `remaining_recoveries == 0`, every court `PASS`, and all zero-invariant
  counters 0. A `FAIL` fixture assertion or cap-induced `INCOMPLETE` exits
  non-zero.

### Scope and non-claims

Headless software presentation worker and synthetic Wayland clients against
the real authority path only. No physical GPU/DRM/KMS/scanout/presentation, no
real toolkit or browser processes in this campaign (see §44/§45), and no
parent-hidden placement: the nested Hyprland parent-hidden `app_id` placement
remains covered separately by `./lab/run nested-court` (not run for this
campaign unless explicitly recorded); here hidden-workspace/target isolation is
covered. Paused-restore timings include the harness's deliberate hold. This
campaign is not evidence about all crash realisations or production
accelerated paths.

## 47. Bounded nested agent-desktop comparison court (`./lab/run nested-bench`, D137)

- **Purpose / scope:** guest-only, non-default feature harness comparing an
  equivalent nested Pikes desktop against nested unmodified pinned Hyprland
  0.57.2 (Omarchy agent-desktop PR-style second Hyprland inside the parent)
  in the same bounded QEMU TCG guest, same parent Hyprland 0.57.2, same
  guest seatd/uinput and same llvmpipe/virtio-gpu software environment. No
  host devices, network, Python, new Cargo dependency, image/lock pin change
  or production authority behavior change (the gated `nested-bench` CLI arm/
  stub in `main.rs` is counted production text: measured +15 authority SLOC
  and +368 B stripped within existing ceilings, `budget-1798472545` PASS /
  `footprint-1798472591` `budget_verdict=yes`). Bench code lives in
  `src/backend/nested_bench.rs` behind `nested-court` (excluded from the
  production architecture budget); `lab/nested_court.sh --mode bench` shares
  staging/guest init with `./lab/run nested-court` (court mode unchanged).
- **Command / bounds:** `./lab/run nested-bench [--seed N] [--max-seconds N]
  [--trials N]` mirrors `nested-court` image/guest lock verification, bounded
  container (read-only repo, network none, uid/gid 1000, 4 GiB/0 swap/2 CPU/
  256 PID ceilings), serial bound and timeout handling. `--trials` defaults
  to 10 and accepts 1..=64. `lab/manifest.env` now sets
  `PIKES_NESTED_BENCH_TIMEOUT=1500`, `PIKES_GUEST_NESTED_BENCH_SEED=20261225`,
  `PIKES_GUEST_NESTED_BENCH_TRIALS=10`,
  `PIKES_GUEST_NESTED_BENCH_MAX_SECONDS=900` and
  `PIKES_GUEST_NESTED_BENCH_TIMEOUT=1020`; existing nested-court vars are
  unchanged. Bench mode now uses the bench guest timeout instead of the
  nested-court `PIKES_GUEST_NESTED_TIMEOUT`. Artifacts are written under
  `lab/artifacts/nested-bench-*/` with `summary.txt`, `receipt.txt`,
  `bench-receipt.txt` and `guest-out/nested-bench-receipt.json`,
  `guest-out/nested-bench-trials.tsv` plus bounded per-trial
  `trial-NN-hypr-nested-attempt-M.log`/parent logs.
- **Candidate setup (both sequential in one guest):** minimal raw setups,
  Omarchy shell/Quickshell/adapter excluded in both; same unmodified staged
  `foot` marker workload at 1280×720; same parent hidden-workspace rule
  `workspace = "1 silent"`; Pikes uses authority + replaceable nested
  presenter worker + trusted-controller `capture,input` allowlist and one
  inner foot; Hyprland reference uses private-bus minimal Lua config
  (`scale=1`, `bitdepth=8`, animations/logo/splash/borders/gaps off,
  Wayland backend) and `hyprctl -i <sig> dispatch exec_cmd` foot. Nested
  Hyprland runs in a private mount namespace (`unshare(CLONE_NEWNS)`,
  `MS_REC|MS_PRIVATE`; parent namespace and parent DRM master untouched)
  with bounded device-node variants (`swap_nodes`, `bind_owner`, `bind_free`,
  `hide_cards`, `hide_all_dri`); the selected `swap_nodes` mounts a private
  tmpfs over `/dev/dri` and `mknod`s device-number-swapped nodes so libdrm's
  dmabuf-feedback `dev_t` lookup resolves while Aquamarine's opened node
  accepts software GBM dumb allocation. The parent client baseline is
  captured before each attempt so the newly mapped outer window is
  detected. Parent workspace 2/focus checks run for hidden placement;
  candidate cleanup precedes the next candidate.
- **Reference feasibility/launch rule (honest PASS/SKIP/FAIL):** before
  measurement the court probes parent Wayland globals, bounded EGL/Wayland
  initialization, guest DRM layout via `/sys/class/drm`,
  `DRM_IOCTL_MODE_CREATE_DUMB` per card/render node, and bounded
  EGL/GBM/dmabuf/PRIME import; it then attempts nested Hyprland with bounded
  timeouts and private runtime. The receipt records
  `hyprland_mount_primary/secondary`, `hyprland_mount_variant`,
  `hyprland_env_variant`, `hyprland_dbus_mode`, `hyprland_drm_layout`,
  `hyprland_drm_dumb_probe` and `hyprland_egl_dmabuf_probe`. If nested
  Hyprland maps its outer window, the reference measurement runs and
  `reference_status=PASS`; if it cannot map, the court records
  `reference_status=SKIP` (or `FAIL` on fixture error) with exact bounded
  reason/backend summary/attempt logs. Diagnostic preload/logging is enabled
  only on failed/non-measured attempts; measurement attempts use no
  diagnostic shim. A SKIP/FAIL reference must never produce fabricated
  metrics, ratios, wins or losses: the receipt emits
  `comparison=status=NOT_RUN_REFERENCE_SKIP|FAIL`,
  `comparison_ratios=none_reference_not_available`, and still completes the
  Pikes baseline when feasible.
- **Comparison rule:** when both candidates complete, emit
  `comparison_status=COMPARED_QEMU_TCG_SYNTHETIC` with ratio = Pikes /
  Hyprland for startup total/outer, visible total/compositor RSS, visible
  compositor PSS, visible idle CPU ms, visible uinput task ms, hidden total
  RSS, hidden compositor PSS, hidden idle CPU ms and hidden total PSS; label
  all ratios synthetic-guest observations, not native performance. A zero
  Hyprland denominator is recorded as `NOT_RUN_denominator_zero` and, when
  the Pikes value is nonzero, reported as a numeric loss (never silently
  dropped or divided). Hyprland hidden target-bound task remains `NOT_RUN`
  and Hyprland recovery `not_applicable` (capability differences, not
  numeric races); record Hyprland private dbus/compositor-stack and foot
  dispatch overhead asymmetries in the capability-loss notes.
- **Pikes baseline scenario obligations:** record cold startup guest ms
  separately (authority ready, outer window ready, inner foot proof ready,
  total) and startup peak RSS/PSS; sum `/proc` process-tree RSS and PSS via
  ppid descendants excluding parent/uinput/seatd for compositor-only and
  total-including-foot rows visible and hidden; record PID lists/counts;
  2,000 ms guest idle CPU tick deltas visible and hidden; deterministic
  typing tasks (visible parent-uinput path, visible authority
  control-protocol v5 target-bound input path, hidden workspace target-bound
  task) verifying exact inner foot proof lines and parent workspace/focus;
  hidden mode must keep parent active workspace 2, no focus theft, no worker
  restart/epoch advance while hidden past the court dwell; wrong-target
  focused-other-window target-bound input must reject (`not_focused`) with no
  wrong proof change/wrong-window delivery; hidden nested presenter SIGKILL
  recovery must report detection separately from outer recreation, restored
  byte-exact frame, resumed task and preserve inner foot PIDs/connection,
  hidden placement and no client reconnect. Hyprland lacks an equivalent
  replaceable presenter worker (`recovery_not_applicable`) and target-bound
  control input in this pinned build (hidden task/wrong-window numeric
  comparison NOT RUN), labeled as capability differences, not numeric races.
- **Receipt / human lines:** JSON schema `nested-bench/1` includes seed,
  wall ms, status/reason, non-claims, and metrics for probes/parent protocol,
  reference mount/env/dbus/DRM-layout/dumb/EGL-dmabuf fields, startup, memory,
  idle CPU, task, hidden placement, wrong target, recovery, reference
  status/reason/backend summary and comparison status/ratios/wins/losses.
  Human lines use `PIKES-NESTED-BENCH:` for start, probes, reference
  mount-plan/attempts/result/log, startup, memory, idle CPU, tasks, hidden,
  wrong-target, recovery, comparison, summary and result. `PASS` means the
  bounded bench harness and Pikes baseline completed with no fixture error
  (and, if reference ran, comparison completed); a reference SKIP alone does
  not turn a valid Pikes baseline into FAIL, but is visibly labeled in
  summary/receipt.
- **D142 repeated paired trials (current):** the court now runs `--trials N`
  (default 10, 1..=64) isolated alternating paired trials under
  `<base>/trial-NN` with fresh runtime/fixtures/logs/markers (even
  reference-first, odd Pikes-first), bounded cleanup/workspace restore and
  per-trial metric snapshots. Reference SKIP/FAIL is recorded honestly; a
  Pikes failure stops the run; incomplete pairs yield
  `comparison_status=NOT_RUN_INCOMPLETE_PAIRS` with no fabricated ratios/wins/
  losses; timeouts fail with trial index/completed count. Statistics over
  complete pairs: median average of the middle two for even n, p95
  nearest-rank `ceil(0.95n)` (n=10 equals max), population SD divisor n,
  paired delta Pikes−Hyprland, ratio-of-medians primary, and per-trial paired
  ratio when Hyprland>0 (median/min/max plus zero-denominator count); zero
  denominator is `NOT_RUN_denominator_zero` and a numeric loss if Pikes
  median>0. Fourteen metrics cover startup total/outer, visible startup peak
  PSS, visible total RSS/PSS, visible compositor RSS/PSS, visible idle CPU,
  visible uinput task, hidden total RSS/PSS, hidden compositor RSS/PSS and
  hidden idle CPU. Process trees: Pikes compositor = authority + replaceable
  nested presenter worker; Hyprland compositor = Hyprland + private dbus
  daemon stack; totals include inner foot + child; no Omarchy shell/adapter
  in either and no browser. Receipt schema `nested-bench/1` adds trial
  counts, aggregate metrics and compact `trial_records`; bounded
  `nested-bench-trials.tsv` has 49 columns; per-trial attempt logs are copied
  as `trial-NN-hypr-nested-attempt-M.log`; `NON_CLAIMS` now includes
  `repeated_paired_trials_same_single_guest_not_hardware` (replaces
  `small_sample_single_guest_run`). Fresh `nested-bench-1798482560` PASS
  10/10 complete pairs (guest wall 426 s, container 438 s, build 8 s, serial
  150,362 B, memory.peak 2,194,862,080 B, qemu_exit 0, timed_out no, OOM 0):
  13 metrics favor Pikes (startup_total ratio 0.341, startup_outer 0.338,
  visible_startup_peak_pss 0.171, visible_total_rss 0.223,
  visible_total_pss 0.166, visible_compositor_rss 0.168,
  visible_compositor_pss 0.122, visible_idle_cpu_ms 0.063,
  visible_uinput_task_ms 0.083, hidden_total_rss 0.261, hidden_total_pss
  0.213, hidden_compositor_rss 0.209, hidden_compositor_pss 0.172) and one
  honest numeric loss for hidden_idle_cpu_ms (Pikes median 20 ms > Hyprland
  median 0 ms; ratio `NOT_RUN_denominator_zero`, 8 zero-denominator trials).
  See §52 and D142 for the full table and non-claims.
- **Non-claims (explicit):** QEMU TCG + llvmpipe guest synthetic only, not
  physical GPU/DRM/scanout/presentation/input/seat/login and not
  native-hardware performance; one unmodified inner `foot` terminal workload
  (no Chromium/Firefox nested comparison; browser layer not staged -> nested
  browser NOT RUN); no Omarchy shell/adapter/Quickshell in either candidate;
  no model-token/screenshot/metrics for Hyprland internal API unless actually
  measured; repeated paired trials in the same single guest, not hardware
  (`NON_CLAIMS` updated; previous `small_sample_single_guest_run` replaced);
  parent pinned Hyprland 0.57.2;
  a SKIP/FAIL reference reports only Pikes baseline with exact reason and no
  numeric comparison; comparison ratios/wins/losses are bounded synthetic
  guest observations with documented asymmetries (Hyprland full desktop
  compositor stack + private dbus included in its memory/startup; Pikes
  minimal core; foot dispatch overhead), not native performance; Pikes
  recovery/target-bound input are capability differences with architectural
  caveats, not a fair timing race.

## 48. Layer-shell popups via `zwlr_layer_surface_v1.get_popup` (D138)

- **Purpose / scope:** implement the layer-shell popup path required before an
  unmodified Omarchy shell can open menus from layer surfaces, reusing the
  existing authority surface hierarchy, scene/WM transaction, socket input,
  lock and worker-replacement machinery. No new crate, session field or
  separate popup subsystem was introduced; `src/session/mod.rs` grew by only
  a few raw lines (`6,770/6,800`).
- **Protocol contract:**
  - `xdg_surface.get_popup` accepts `parent = NULL` and creates an unparented
    popup hierarchy node with its validated positioner. Committing that popup
    before a layer parent is assigned posts `xdg_surface.not_constructed`
    ("xdg_popup has no parent"), releases buffers/callbacks and removes the
    node without publishing scene state (matching wlroots behavior).
  - `zwlr_layer_surface_v1.get_popup(popup)` resolves the live `xdg_popup`
    resource/surface, requires the same connection, a live layer surface, a
    Popup role, no existing parent, no prior configure/commit/dismissal, then
    lazily creates a `NodeRole::Layer` hierarchy root (mapped synced from the
    authority `LayerRegistry`) and attaches the popup parent. Invalid requests
    post `zwlr_layer_surface_v1.invalid_surface_state`; already-parented
    popups are rejected. Multiple popups and popup->popup nested chains are
    supported. `LAYER_SHELL_VERSION` stays 4 (no v5 exclusive-edge).
  - Layer keyboard-interactivity semantics govern the layer root; existing
    popup-grab rules give the topmost mapped grabbing popup keyboard focus
    (inherited layer-child focus semantics), restore focus on dismissal and
    restrict grab serials to genuine user actions delivered to the same
    client/seat/layer-root tree. `keyboard_focus_is_layer` treats a grabbing
    layer popup as layer-focused so WM bindings do not steal its keys.
- **Geometry / stacking contract:**
  - Layer roots are not scene layers of the hierarchy; layer scene layers stay
    in `LayerRegistry` order. Each layer surface's popup tree is emitted
    immediately above that layer surface within its layer band
    (background < bottom < regular windows < top < overlay; later same-layer
    surfaces remain above earlier surfaces' popups).
  - Popup configure geometry uses the layer surface's authoritative placed
    rectangle as the parent window geometry (anchor callback clamped inside
    the layer rectangle) and constrains to the full output rectangle relative
    to the parent (so panel menus may overlay outside the usable area);
    toplevel-parent popup comments remain on the usable-area path. Popup
    `x/y` configure coordinates, `applied` geometry, configure/ack history,
    reposition and reactive reconstrain reuse the existing path.
  - Layer unmapping (null buffer) dismisses and retires its attached popup
    tree with `popup_done` in reverse creation order while retaining the layer
    root for remap; layer protocol-object destroy, wl_surface destroy,
    parent-layer client disconnect and layer slot removal retire the root and
    popup descendants with `popup_done`, scene removal and no stale input
    entries. Lock engaging/Locked/Lost dismisses all popups (including
    layer-rooted), rejects/dismisses layer-popup commits and does not
    resurrect them on unlock. Worker SIGKILL recovery restores the
    authority-owned layer popup scene and preserves client connections.
- **Input contract:** layer popups participate in layer-band hit-testing
  immediately above their parent layer surface and below later surfaces in
  the same layer; Top/Overlay layer popups sit above regular windows and
  Bottom/Background popups below them. Pointer focus/active popup-local
  coordinates, click-to-focus into an `on_demand` parent layer, grabbing popup
  pointer capture, outside-click dismissal, Escape dismissal and keyboard
  focus restore reuse the existing `InputState` hierarchy/grab paths. Layer
  roots and layer-rooted popups are excluded from regular hierarchy pointer
  regions so ordering is deterministic. Existing layer-only hit-testing and
  keyboard interactivity are unchanged.
- **Bounds / errors:** layer popup nodes count against the existing bounded
  hierarchy node limit (64 total, including the lazy layer root; `get_popup`
  errors beyond it), depth limit and child caps; popup buffers/snapshots use
  the existing bounded snapshot/page accounting. No new protocol success is
  fabricated for unsupported capabilities.
- **Validation (bounded software-headless default suite):**
  - `tests/layer_popups.rs` (10 new tests: deferred initial configure,
    lifecycle/configure constraint/stacking/unmap+remap, pointer routing/grab
    capture/dismissal, keyboard focus/WM shortcut/on-demand, serial
    authorization/single-use/wrong-client/seat/focus-enter/key-release, nested
    popup tree and layer destroy/wl_surface destroy/disconnect cleanup, lock
    dismissal/rejection/unlock isolation, protocol error cases, hierarchy
    node bound, worker SIGKILL recovery with preserved connection).
  - `./lab/run test` artifact `test-1798473837`: **404 passed / 0 failed /
    39 ignored**; `./lab/run layer-court` `layer-court-1798473722` PASS (real
    waybar + foot regressions); `./lab/run surface-hierarchy-court`
    `surface-hierarchy-court-1798473728` PASS; `./lab/run fmt-fix`/`fmt`
    `fmt-1798473832` PASS; `./lab/run clippy` `clippy-1798473820` PASS.
  - Measured gates: `budget-1798474048` PASS / `footprint-1798474060`
    `budget_verdict=yes`: authority **38,413/38,600 SLOC** in 42 files
    (wayland.rs 2,893, surface.rs 2,771, session/mod.rs raw 6,770/6,800),
    deployment **43,169/43,400 SLOC**, stripped authority
    **3,710,400/3,780,000 B** (deliberate D138 revision 3,680,000→3,780,000
    B), combined deployment stripped **4,325,576/4,400,000 B** (revision
    4,300,000→4,400,000 B), unstripped authority 33,254,592/33,500,000 B,
    ready RSS 5,024/6,144 KiB (budget) / baseline 5,052 KiB (footprint),
    idle 0 ns/0 switches, deps 64/70/125, hook strings absent.
- **Explicit non-claims:** real Omarchy/Quickshell shell popup behavior and
  stock shell acceptance remain **NOT RUN/OPEN**; no full layer-shell/IME/
  input-method/SSD toolkit; layer popup reactive reconstrain and explicit
  `xdg_popup.reposition` share the existing geometry path but do not yet have
  a dedicated layer-popup integration test; depth-limit enforcement is not
  directly exercised (node-count bound is); evidence is bounded
  software-headless SHM/worker synthetic, not physical GPU/DRM/scanout or
  physical input.

## 49. Shared surface-local coordinates and popup/grab correctness (D139)

- **Scope / commits:** the combined correctness bundle for `3432a92`
  ("input: shared surface-local coordinate mapping across placement,
  hit-testing, capture and agent input") and `f9a73a4` ("popups: fix
  null-buffer lifecycle, mixed subtree retirement, nested layer constraints,
  depth bounds and paired release serial denial semantics"). `lab/budgets.env`
  D139 records the deliberate measured ceiling revision for this combined
  bundle. No new crate, protocol version bump, separate coordinate module or
  popup subsystem was introduced.
- **Single coordinate mapping:** `src/core/surface.rs` owns one pure,
  allocation-free `SurfaceMapping { x, y, width, height, origin_x, origin_y }`
  (`#![deny(unsafe_code)]`): the half-open visible output rectangle plus the
  surface-local origin corresponding to its top-left pixel (committed xdg
  window geometry origin or placed buffer `src_x`/`src_y`). It provides
  `new` (zero-origin legacy), `from_rect_and_origin`, `with_origin`,
  `is_empty`, `contains` (checked i64 half-open bounds), saturating
  `to_surface_local` (`(output - visible_origin) + surface_origin`, clamped to
  `i32`) and `clip(cx, cy, cw, ch)` which intersects the visible rectangle and
  shifts the origin by the clipped top-left offset. `src/core/input.rs`
  re-exports it as `InputRect`, so input state, pointer-local coordinates and
  lock hit-testing use the same mapping.
- **Shared placement helpers:** `PlacedNode::input_mapping()`,
  `layer_input_mapping(&Layer)` and `SessionState::wm_toplevel_input_mapping`
  derive the mapping from authoritative placement rather than duplicating
  arithmetic. WM toplevel mapping clamps the visible geometry dimensions to
  the tile while preserving the committed geometry origin (legacy/unset
  geometry keeps the full tile with zero origin). Hierarchy/unmanaged
  toplevel mapping uses the placed layer `src_x`/`src_y` and visible tile.
  Placement, pointer hit-testing, pointer-local delivery, capture content
  coordinates, control-plane placement prediction and authorized agent input
  therefore describe the same point.
- **Regression coverage:** `tests/surface_hierarchy.rs::window_geometry_offsets_hit_testing_and_clamping`
  now checks geometry origin/clamping on pointer enter/leave edges and the
  double-buffered geometry-only update; `wm_window_geometry_clamps_visible_input_region_and_preserves_origin`
  covers tile-clamped visible input with preserved geometry origin;
  `tests/capture_window.rs::capture_content_pixel_and_pointer_local_coordinates_correspond`
  verifies that a captured content pixel maps to the same output pixel and
  surface-local coordinate for both physical/synthetic pointer input and the
  authorized `input` controller (no double-add of the window geometry origin).
- **Popup null-buffer lifecycle:** `apply_hierarchy_commit` distinguishes
  popup states on null-buffer (`attach(NULL)`) commits: awaiting initial
  configure, configured-but-unmapped, previously mapped, and
  dismissed/retired. Initial/pre-map `attach(NULL)` preserves the node,
  configured/applied state and lifecycle, completes callbacks without
  `popup_done`, removal or scene change; a mapped popup unmaps, dismisses and
  removes exactly once with `popup_done`, scene/input retirement; dismissed
  nodes never resurrect from later buffers and emit no second `popup_done`.
- **Mixed subtree retirement and layer input:** `SurfaceHierarchy` exposes
  shared `subtree_keys()` (whole tracked subtree including the root) and
  `subtree_height()` (leaf = 0, bounded by the hierarchy node limit), reused by
  `remove_popup_nodes`, `retire_hierarchy_nodes` and
  `destroy_popup_cleanup`. `dismiss_layer_popups()` retires the complete mixed
  popup + subsurface subtree rooted at a layer surface, sends `popup_done`
  only to `Popup` nodes in reverse creation order, removes every subtree node
  from scene/input, and retains the layer root for remap. Layer-rooted popup
  subsurfaces participate in layer input ordering via
  `layer_popup_input_surfaces_for` (visible scene stack index, clipped
  `SurfaceMapping`).
- **Nested layer constraints:** `popup_configure_geometry` checks the
  hierarchy root role; when the root is `Layer`, every nested layer-popup
  descendant inherits the output-rectangle constraint, while toplevel-rooted
  nested popups keep the usable-area behavior.
- **Depth bounds:** popup attach validates
  `depth(parent) + 1 + subtree_height(child) <= MAX_HIERARCHY_DEPTH`, and
  pending subsurface adoption enforces the depth bound per edge, dropping
  over-deep pending edges while keeping the valid adopted prefix.
- **Paired serial authorization:** bounded keyboard action tracking
  (`grant_key_serial`, keyed by surface/seat/keycode) pairs a press with its
  release. The paired press/release serials share one strict single-use
  popup-grab authorization; consuming either member invalidates both.
  Unpaired releases remain clipboard/primary-selection-only and never
  authorize a popup grab. Grants are cleared on lock, connection loss and seat
  removal, and bounded serial-ring eviction clears pair/link references.
- **Grab denial semantics:** `handle_popup_grab` keeps `invalid_grab`
  protocol errors for structural violations (mapped/dismissed popup, non-live
  or non-popup node, missing/unmapped parent, inactive parent popup grab).
  Serial 0, unknown/reused/unpaired/focus-enter grants, wrong connection, wrong
  seat, target not authorized, unbound/wrong-owner seat and lock denial now
  gracefully dismiss the popup subtree (`popup_done`, scene/input retirement)
  without a protocol error or client disconnect.
- **Validation (bounded software-headless synthetic):**
  - Coordinate commit: `budget-1798476327` PASS, `test-1798476205` PASS
    (410 passed / 0 failed / 39 ignored), `capture-court-1798476278` PASS,
    `agent-input-court-1798476281` PASS, `real-apps-court-1798476284`
    10/10 PASS, `browser-court-1798476290` 9/9 PASS.
  - Popup bundle: `budget-1798477304` PASS,
    `footprint-1798477337` `budget_verdict=yes`, `test-1798477340`
    **417 passed / 0 failed / 39 ignored**, `layer-court-1798477207` PASS,
    `surface-hierarchy-court-1798477204` PASS,
    `real-apps-court-1798477211` 10/10 PASS, `browser-court-1798477217`
    9/9 PASS.
  - Deliberate measured budget revision recorded in `lab/budgets.env`: authority
    SLOC budget 38,600→**39,400**, deployment 43,400→**44,200**, unstripped
    authority 33,500,000→**34,000,000 B**. Measured after both commits:
    authority **38,744 SLOC in 42 files**, deployment **43,500 SLOC**,
    unstripped authority **33,566,088 B**, stripped authority
    **3,739,936/3,780,000 B**, deployment stripped **4,355,112/4,400,000 B**,
    ready RSS **5,196/6,144 KiB** baseline (recorded in the D139 budget
    comment; final artifacts `budget-1798477304` ready 5,264 KiB and
    `footprint-1798477337` baseline 5,284 KiB remained under the unchanged
    ceiling).
- **Explicit non-claims:** evidence is bounded software-headless SHM/worker
  synthetic only. No real unmodified Omarchy/Quickshell shell execution, no
  physical GPU/DRM/KMS scanout, no physical input/seat/logind/VT/PAM and no
  real 4K/1080p application court are claimed or run.

## 50. Independent 1080p+ capture bounds (D140)

- **Purpose / scope:** raise authorized window capture beyond the previous
  1024×1024/1,048,576-pixel ceiling with independent dimension, pixel, PPM
  file, worker working-memory and aggregate pending-request bounds, so a
  1920×1080 window can be captured without letting one dimension or pending
  queue multiply memory. No authority pixel storage or permanent worker
  framebuffer is introduced; capture remains on-demand and worker-materialized.
- **Limits and checked helpers (`src/core/mod.rs`):**
  - `MAX_CAPTURE_DIM = 4096` (per axis), `MAX_CAPTURE_PIXELS = 8_388_608`,
    `MAX_CAPTURE_BYTES = MAX_CAPTURE_PIXELS * 3 = 25_165_824`,
    `MAX_CAPTURE_FILE_BYTES = MAX_CAPTURE_BYTES + 64 = 25_165_888`
    (~24 MiB PPM), `MAX_CAPTURE_WORKING_BYTES = MAX_CAPTURE_PIXELS * 4 +
    MAX_CAPTURE_FILE_BYTES = 58_720_320` (~56 MiB transient xRGB compose +
    PPM), `MAX_PENDING_CAPTURES = 4`, and `MAX_PENDING_CAPTURE_BYTES =
    67_108_864` (64 MiB aggregate pending payload metadata).
  - Checked helpers `capture_payload_bytes`, `capture_file_bytes`,
    `capture_working_bytes`, `capture_geometry_fits` and
    `capture_pending_budget_allows` perform overflow-checked arithmetic and
    are shared by the authority, presentation worker and IPC codec so every
    layer enforces identical bounds.
- **Protocol / worker behavior:**
  - The authority validates geometry against `capture_geometry_fits`
    (`capture_too_large` on overage), accounts pending requests by count and
    saturating aggregate payload bytes (`busy` on count cap or aggregate
    budget denial), and never allocates or stores pixels or a permanent
    framebuffer.
  - The software/nested presentation worker rejects over-bound geometry
    through `capture_geometry_fits` before allocating/composing the transient
    xRGB view or writing output bytes; rejected output fds remain empty. IPC
    encode/decode validates the same shared geometry bounds and rejects
    over-bound `Capture`/`Captured` messages.
  - `capabilities.limits` schema and rendered output add six machine-readable
    fields: `max_capture_dim`, `max_capture_pixels`,
    `max_capture_file_bytes`, `max_capture_working_bytes`,
    `max_pending_captures`, `max_pending_capture_bytes`.
- **Tests:** `tests/capture_window.rs` adds an end-to-end pixel overage case
  (`4096×2049` geometry built from 1×1 edge subsurfaces → `capture_too_large`,
  no fd/pixels, connection remains healthy) and a full 1920×1080 oracle
  verifying PPM header/pixels/length/hash, `fresh_worker`, unchanged worker
  PID and bounded idle authority/worker RSS (printed measurements
  `image_bytes=6220817 authority_rss_before_kib=16744 after=16752
  worker_rss_before=23036 after=23100`). Unit tests cover the shared validators
  in core, worker, IPC, session capture and control-plane capabilities
  (`capture_bounds_allow_1080p_and_4k_pixel_budget_but_reject_overages`,
  `finish_capture_rejects_over_bound_geometry_before_allocating_output`,
  `capture_messages_enforce_shared_geometry_bounds`,
  `pending_capture_payload_bytes_sums_and_saturates`).
- **Fresh validation (recorded on the committed tree):**
  `budget-1798477945` PASS: authority **38,822/39,400 SLOC** in 42 files,
  deployment **43,571/44,200 SLOC**, unstripped authority
  **33,571,856/34,000,000 B**, stripped authority **3,739,608/3,780,000 B**,
  deployment stripped **4,354,784/4,400,000 B**, ready RSS **5,048/6,144
  KiB**, deps 64 normal/70 all/125 lock, renderer **1,936/1,980**, adapter
  **1,599/1,600**, nested presenter **1,214/1,225**; `footprint-1798477952`
  `budget_verdict=yes`, baseline RSS **5,184/6,144 KiB**.
  `test-1798477758`: **422 passed / 0 failed / 39 ignored**;
  `capture-court-1798477755` PASS; `agent-input-court-1798477823` PASS;
  `real-apps-court-1798477879` 10/10 PASS. Recorded `fmt-1798477739` and
  `clippy-1798477725` PASS (cited as recorded; not rerun by the documentation
  change).
- **Explicit non-claims:** a direct >4096 dimension integration case is
  unreachable because `MAX_SURFACE_DIM` is also 4096 and layer validation
  rejects larger placed tiles, so dimension overage is covered by shared
  validator/worker/IPC unit tests while pixel overage is covered end-to-end.
  Evidence is software-headless synthetic only; no physical GPU/capture/DRM
  evidence and no real 4K application court are claimed.

## 51. Real-application oracles: capture-driven Chromium and real GTK3 + gtk-layer-shell bar (D141)

- **Scope / code state:** test-only additions in two already-pushed commits;
  no production authority/worker/control-plane code, image/package pin,
  dependency or `lab/budgets.env` change. `6c0a7a9` extends
  `tests/browser_court.rs` (604 insertions) with capture-driven pixel
  observation and a new scenario; `cc4b6ef` adds the real GTK3 +
  `gtk-layer-shell 0.10.1` fixture `tests/fixtures/gtk_layer_bar.c` and the
  ignored test `real_gtk_layer_shell_bar_menu_submenu_recovery` in
  `tests/real_apps_court.rs`.
- **Capture-driven Chromium (`tests/browser_court.rs`, test-only):** pure
  pixel-observation helpers (`CapturedPixels`, `PixelRect`, 4-connected
  `find_solid_color` with ±8 per-channel tolerance, `detect_dark_border`,
  `assert_detected_dims`, `assert_solid_density`, `rect_pixel_diff`) discover
  controls from a fresh 320x240 Chromium capture instead of scripted
  coordinates. The added scenario after Scenario 3 ("capture-driven form +
  menu task") detects the input border, blue submit button and green custom
  toggle from pixels; types `CaptureDriven7`; waits for title
  `name=CaptureDriven7` and a localized input-rect pixel diff; clicks the
  detected submit center and waits for `submit=CaptureDriven7` plus capture
  hash/content change; opens the custom menu via the detected toggle, detects
  the beta row `#cccccc` in the right-half region, clicks its detected center
  and waits for `custom=Two` with beta pixels gone. It verifies unrelated
  window keys/buttons/enters unchanged, `keys_down`/modifiers `0`, and the
  raw-leak list. Final detected coordinates were `input=(125,30)`
  `submit=(65,70)` `toggle=(234,110)` `beta=(234,171)`. Fresh validation:
  `browser-court-1798478670` PASS, `scenarios=10/10`, `elapsed_ms=6367`,
  Chromium 159.0.8154.112, native select PASS, `agent_input_events=10`,
  `typed_key_events=48`, `chromium_rss_kib=212488`,
  `container_memory_peak=235200512`, oom 0; earlier
  `browser-court-1798478610` PASS (before moving Scenario 2b after Scenario
  3); `fmt-1798478602`, `fmt-1798478666`, `clippy-1798478606` PASS. Non-claims:
  fixed local fixture page, software-headless 320x240, one Chromium; not
  Firefox/Electron/general browser/GPU/nested/physical; detection depends on
  the fixture's documented CSS colors within ±8 plus defensive size/density
  checks; no full menu item automation beyond the fixture.
- **Real GTK3 + gtk-layer-shell bar (`tests/fixtures/gtk_layer_bar.c` new,
  `tests/real_apps_court.rs`, test-only):** a real GTK3 + gtk-layer-shell
  0.10.1 layer bar is compiled offline with gcc + pkg-config
  (`gtk-layer-shell-0 gtk+-3.0`): Top layer namespace `pikes-gtk-layer-bar`
  (len 19), anchors top+sides (13), requested 0x24, exclusive zone 24,
  keyboard OnDemand (2), configured 320x24; a real `GtkMenu` (`One`, `More`
  with a real submenu `Sub A`/`Sub B`) is opened via
  `gtk_menu_popup_at_widget` with a bounded app log oracle. The separate
  ignored test verifies configure/layout/usable area `0,24,320,216`, exact
  bar pixels `#203040`/button `#2e7d32`, menu scene `surface 1:5 x=16 y=24
  140x60 stack=1`, submenu scene `1:6 x=140 y=54 180x60 stack=2
  constrained=yes`, item geometry from the app log and scene placement,
  pointer/keyboard grab focus, activation `menu-activated=one` and
  `submenu-activated=sub-b`, item/Escape/outside-click dismissals, 5 menu
  opens/closes, 2 submenu maps/closes, popup removal, byte-exact bar-only
  pixels, no resurrection, focus return, and hidden-scene worker SIGKILL
  recovery (`epoch 1->2`, worker 98->134, accepted/active/connection ids 1,
  restored byte-exact pixels, scene restored, post-recovery `Sub B`
  activation). Fresh artifact `real-apps-court-1798481392` PASS: existing
  matrix summary `scenarios=10/10 elapsed_ms=3379` plus
  `real-apps-court-layer-bar.txt`
  `layer-bar PASS backend=software-headless
  toolkits=gtk3-3.24.52+gtk-layer-shell-0.10.1 bar=320x24 zone=24 menus=5
  popup_layers=2 recovery_epoch=1->2 elapsed_ms=1743`. Recorded
  `fmt-1798481366`, `fmt-1798481384`, `clippy-1798481389` PASS (initial
  `clippy-1798481371` failed on test-only `let_unit_value` lints and was
  fixed). No production change. Non-claims: synthetic software-headless real
  toolkit fixture (not waybar/Quickshell/Mousepad/Chromium); no physical GPU;
  `gtk-layer-shell` requests width 0 for left+right anchors and Pikes
  configures 320x24 (documented); no full layer-shell/toolkit coverage.
- **Reverse if:** the courts stop discovering controls from captured pixels,
  faking detection with hardcoded coordinates, drop real toolkit processes or
  their independent logs, weaken null-buffer/popup-focus/worker-recovery
  invariants, claim non-GTK/Chromium/browser/GPU/nested/physical coverage, or
  require new crates/packages/network.

## 52. Repeated alternating paired nested trials (D142)

- **Scope / code state:** guest-only non-default harness update in `5582694`
  (`src/backend/nested_bench.rs`, `lab/nested_court.sh`, `lab/run`,
  `lab/manifest.env`). No production authority behavior, image/lock pin,
  Cargo dependency, `src/main.rs` or `lab/budgets.env` change; bench code
  remains excluded non-default guest harness. `./lab/run nested-bench
  [--seed N] [--max-seconds N] [--trials N]` flows through
  `lab/nested_court.sh --mode bench` -> guest court-config -> `pikes-bin
  nested-bench --trials N`. `--trials` defaults to 10 and accepts 1..=64.
  `lab/manifest.env` now sets `PIKES_NESTED_BENCH_TIMEOUT=1500`,
  `PIKES_GUEST_NESTED_BENCH_TRIALS=10`,
  `PIKES_GUEST_NESTED_BENCH_MAX_SECONDS=900` and
  `PIKES_GUEST_NESTED_BENCH_TIMEOUT=1020`; a latent bug where bench mode used
  `PIKES_GUEST_NESTED_TIMEOUT` instead of the bench timeout is fixed.
- **Trial isolation / failure honesty:** each trial runs under an isolated
  base `<base>/trial-NN` with fresh runtime/fixtures/logs/markers and bounded
  cleanup/workspace restore; order alternates (even reference-first, odd
  Pikes-first). Per-trial metric snapshots are recorded. Reference SKIP/FAIL
  is recorded honestly; a Pikes failure stops the run; incomplete pairs yield
  `comparison_status=NOT_RUN_INCOMPLETE_PAIRS` with no fabricated ratios/wins/
  losses; a timeout fails with trial index and completed count.
- **Statistics (`STATS_METHOD`):** over complete pairs only: median is the
  average of the middle two for even n; p95 is nearest-rank `ceil(0.95n)`
  (for n=10 equals max); SD uses population divisor n; paired delta is
  Pikes−Hyprland; ratio-of-medians is primary; per-trial paired ratio is
  reported when Hyprland>0 as median/min/max plus a zero-denominator count.
  A zero denominator is `NOT_RUN_denominator_zero` and, when Pikes median>0,
  a numeric loss (never dropped or divided). Metrics (14): `startup_total`,
  `startup_outer`, `visible_startup_peak_pss`, `visible_total_rss`,
  `visible_total_pss`, `visible_compositor_rss`, `visible_compositor_pss`,
  `visible_idle_cpu_ms`, `visible_uinput_task_ms`, `hidden_total_rss`,
  `hidden_total_pss`, `hidden_compositor_rss`, `hidden_compositor_pss`,
  `hidden_idle_cpu_ms`. Process-tree accounting: Pikes compositor = authority
  + replaceable nested presenter worker; Hyprland compositor = Hyprland +
  private dbus daemon stack; totals include inner foot + child; neither side
  includes Omarchy shell/adapter and neither runs a browser.
- **Receipt / artifacts:** schema `nested-bench/1` is extended with trial
  counts, aggregate metrics and a compact `trial_records` array; a bounded
  `nested-bench-trials.tsv` (49 columns) and per-trial attempt logs copied as
  `trial-NN-hypr-nested-attempt-M.log` are emitted. `NON_CLAIMS` now uses
  `repeated_paired_trials_same_single_guest_not_hardware` (removing
  `small_sample_single_guest_run`).
- **Validation:** `fmt-1798482551`, `clippy-1798482553`, feature clippy
  `shell-1798482553` PASS; smoke `nested-bench-1798481944` PASS 2/2 pairs
  (`guest_wall_s=93`, container 106 s, serial 42,441 B); initial full
  `nested-bench-1798482067` PASS 10/10 (`guest_wall_s=403`, container 407 s,
  serial 150,339 B, `memory.peak=2134663168`); final post-label-fix default
  `nested-bench-1798482560` PASS 10/10 complete pairs (`guest_wall_s=426`,
  container 438 s, build 8 s, `serial_bytes=150362`,
  `memory.peak=2194862080`, `qemu_exit=0`, `timed_out=no`, OOM kills 0).
  Final aggregate (`n=10`, Pikes/Hyprland medians, ratio): startup_total
  2031.500/5964 ms (0.341; paired 0.353 [0.174..0.646]); startup_outer
  1485.500/4393.500 ms (0.338; paired 0.337 [0.164..0.476]);
  visible_startup_peak_pss 22603.500/132043 KiB (0.171); visible_total_rss
  38650/173344 KiB (0.223); visible_total_pss 22756/136704 KiB (0.166;
  paired 0.167 [0.160..0.173]); visible_compositor_rss 27052/161488 KiB
  (0.168); visible_compositor_pss 15897/130231 KiB (0.122);
  visible_idle_cpu_ms 20/315 ms (0.063); visible_uinput_task_ms 10/120 ms
  (0.083); hidden_total_rss 46344/177780 KiB (0.261); hidden_total_pss
  30065/141174 KiB (0.213); hidden_compositor_rss 34702/165890 KiB (0.209);
  hidden_compositor_pss 23166.500/134657 KiB (0.172); hidden_idle_cpu_ms
  Pikes 20 ms vs Hyprland 0 ms, ratio-of-medians
  `NOT_RUN_denominator_zero`, paired ratio n=2 median 3.000 [3.000..3.000],
  zero-denominator trials 8 → numeric LOSS. Functional capability counts were
  10/10 for Pikes visible_uinput_task_ok, visible_control_task_ok,
  hidden_task_ok, hidden_stable, hidden_task_parent_focus_unchanged,
  wrong_target_rejected, wrong_target_wrong_window_delivery=no,
  wrong_target_proof_unchanged, recovery_status=PASS,
  recovery_latest_inner_restored_byte_exact,
  recovery_inner_connection_preserved, recovery_no_client_reconnect,
  recovery_hidden_placement_preserved; and 10/10 for Hyprland
  visible_uinput_task_ok, hidden_focus_unchanged, hidden_focus_stolen=no,
  hidden_task_parent_focus_unchanged, hidden_alive, hidden_foot_alive,
  hidden_rule_installed, recovery_outer_window_gone,
  recovery_inner_session_lost. Hyprland hidden target-bound task remained
  NOT_RUN all trials and Hyprland recovery `not_applicable`.
- **Non-claims:** one synthetic QEMU TCG llvmpipe guest, same parent Hyprland
  0.57.2, one foot workload, no browser/Omarchy shell/adapter, not hardware/
  native; Hyprland reference includes full compositor stack/private dbus/
  `hyprctl` dispatch foot launch; Pikes is minimal core; p95 nearest-rank
  n=10 equals max; no production authority/default-suite change
  (`src/main.rs` unchanged); budget was not rerun for harness-only changes
  because production sources are unchanged.
- **Reverse if:** trials are not isolated/alternating, failed Pikes runs or
  incomplete pairs produce fabricated aggregates/ratios/wins/losses, zero
  denominators are divided or hidden, per-trial artifacts exceed bounds, the
  harness changes production behavior, or results are described as native/
  hardware performance.

## 53. Unmodified Omarchy shell layer/IPC/menu/worker-recovery court (D143)

- **Scope / code state:** test-only addition in `2859d84` to
  `tests/omarchy_court.rs` (unmodified pinned Omarchy shell tree). No
  production authority/adapter/worker code, image pin, dependency or budget
  change. The new ignored test
  `unmodified_omarchy_shell_layer_ipc_menu_worker_recovery` (run by
  `./lab/run omarchy-court`) launches the actual unmodified pinned
  `/usr/share/omarchy/shell` via `quickshell -n -p /usr/share/omarchy/shell`
  against Pikes `--wm --theme` on software-headless 320x240 with isolated
  HOME/XDG/runtime, `OMARCHY_PATH=/usr/share/omarchy`, and direct
  `qs ipc -n -p /usr/share/omarchy/shell call -- ...` (not the
  `omarchy-shell` CLI because the pinned image lacks `socat`).
- **Observed / verified:** four startup layers mapped/configured with usable
  area `0,26,320,214`: bar `1:2` Layer=Top(2) anchors=13 req 0x26 zone=26 geom
  0,0,320,26 keyboard=0 namespace_len=11 (`omarchy-bar`); bottom `1:4`
  Layer=Bottom(1) anchors=13 req 0x39 zone=-1 geom 320x39 namespace_len=16;
  background `1:6` Layer=Background(0) anchors=15 geom 320x240
  namespace_len=18; second top panel `1:8` Layer=Top(2) anchors=11 req
  399x0 zone=-1 geom -79,0,399x240 namespace_len=21. Shell `ping` returns
  `ok`; 44 plugins; `omarchy.bar` enabled+active; `omarchy.menu` enabled and
  known kinds include `menu`. Toggling the menu opens a real Overlay layer
  `1:10` (layer=3, anchors=15, req 0x0, zone=-1, keyboard=1, geom
  0,0,320,240, namespace_len=12 = `omarchy-menu`) at highest scene stack index
  4 kind `overlay`; output hash changes (final `0x1907840007c5b6ab` →
  `0xa68f06dce29e521b`, bar non-bg pixels 5656, full non-bg 29964, distinct
  colors 538) and overlay render checks pass. Hiding returns to 4
  layers/base scene/baseline hash; reopening works. With the menu open, a
  worker SIGKILL recovers: epoch 1→2, worker PID changes (124→1871 final),
  shell PID 125 unchanged, accepted/active/connection ids unchanged (6/1/1),
  layout/scene match pre-kill, recovered output is epoch 2 with
  `diff_pixels=0` byte-exact pixels when no client commit occurs, `commits`
  44→44 and `scene_generation` 46→46 unchanged, `recovery_recover_us=6412`
  final (earlier artifact `omarchy-court-1798483578` recorded 5522),
  post-recovery ping/hide/reopen/hide all ok. Shell log is clean of fatal
  protocol errors with counted expected warnings: Hyprland signature unset=1,
  Hyprland IPC errors=6, `hyprctl` missing=4, DBus unavailable=8, PipeWire=1,
  network=1, `python3` missing=25, `inotifywait` missing=1, theme state=1, Qt
  ABI mismatch=1; `socat_present=false`; shell descendants reaped, session
  quit. `elapsed_ms=2479`.
- **Validation:** final `omarchy-court-1798483632` PASS 2/2 (`test result: ok.
  2 passed; 0 failed`), container duration 4 s, memory.peak 259,010,560 B,
  oom 0; earlier `omarchy-court-1798483578` PASS 2/2;
  `doctor-1798483466`, `fmt-1798483575`, `clippy-1798483577` PASS (also
  `fmt-1798483503`, `fmt-1798483513`, `clippy-1798483515`,
  `fmt-1798483620`, `fmt-1798483629` PASS; initial `clippy-1798483506`
  failed on a test-only type mismatch and was fixed). Default suite
  `test-1798483713` **422 passed / 0 failed / 41 ignored** (ignored 39→41 for
  the new ignored tests in `real_apps_court` and `omarchy_court`).
- **Explicit non-claims / gaps:** not a full Omarchy desktop;
  `HYPRLAND_INSTANCE_SIGNATURE` is unset and `hyprctl` is absent, so
  `Quickshell.Hyprland` IPC (monitors/workspaces/toplevels/active-window),
  dock, global shortcuts, dispatch and `hyprctl` commands are NOT RUN;
  `omarchy-shell` CLI is not used because the pinned primary image lacks
  `socat` (direct `qs ipc` used); no DBus/PipeWire/NetworkManager/UPower/PAM/
  polkit/network/audio/tray functionality in the minimal lab container; no
  `python3`/agent collectors; no physical GPU/DRM/input/seat/login; menu
  overlay layer/scene/output is observed but full menu item functionality is
  NOT verified because Hyprland IPC is absent; synthetic keyboard Escape input
  is NOT RUN (menu key handling not deterministic in the minimal image);
  evidence is a pinned unmodified Omarchy shell 4.6.3 tree at 320x240
  software-headless only.
- **Reverse if:** the court replaces the real unmodified shell with a
  fixture/slice, fakes layer/IPC/menu/recovery observations, removes explicit
  Hyprland IPC/`hyprctl`/`socat`/services/menu-input gaps, or claims full
  Omarchy desktop, menu item, physical or login compatibility.

## 54. External Hyprland IPC compatibility adapter, authority state/commands and real-shell IPC court (D144)

- **Scope / code state:** three commits (`3d77332`, `67da531`, `abae9d3`).
  `src/session/control.rs` + `src/session/status.rs` add additive state fields
  and typed window commands; `src/bin/pikes-compat-hypr.rs` (std-only thin
  CLI/socket loop) + `src/compat_adapter/hypr_ipc.rs` (pure std-only
  protocol/state/JSON/event/dispatch parser, no `pikes::`, no I/O/process,
  unit tests at end) implement the standalone external adapter;
  `tests/omarchy_commands.rs` and `tests/hypr_ipc_adapter.rs` are default-suite
  tests; `tests/omarchy_court.rs` gains the ignored test
  `unmodified_omarchy_shell_consumes_external_hyprland_ipc_adapter` (existing
  slice and D143 tests unchanged). The authority links no Hyprland IPC/JSON/
  Lua/shell engine and executes no Lua or shell.
- **Authority contract:** `omarchy-state` remains v=1 and additively exposes
  `session_id`, `output_name=HEADLESS-1`, `output_width`, `output_height`,
  `output_scale=1`, D191 bounded signed `pointer_x`/`pointer_y` from the
  existing authority pointer position, and
  `window_meta=<conn:surf>,<window_id>,<floating>,<fullscreen>` immediately
  after each `window=` line. Truncation accounting includes both
  lines atomically so a window line without meta is never emitted; the old
  `pikes omarchy-adapter` parser ignores additive keys. Closed typed ctl
  commands `omarchy-focus-window ID`,
  `omarchy-focus-direction left|right|up|down`,
  `omarchy-move-window ID WORKSPACE [follow|nofollow]`,
  `omarchy-close-window ID`, `omarchy-toggle-float ID` and
  `omarchy-toggle-fullscreen ID` reuse the existing `WmCommand`/`Direction`
  reducer, shared WM/lock guard, strict parsing and id validation/rejection;
  failures return `err wm disabled`, `err locked`, `err unknown window` (or the
  existing usage/invalid/range errors). No arbitrary command execution, Lua
  evaluation, shell/path lookup or Hyprland keyword application exists in the
  authority.
- **External adapter CLI / bounds:** `pikes-compat-hypr --runtime-dir DIR
  --signature SIG [--interval-ms N] [--log PATH]`; signature 1..=64 bytes of
  `[A-Za-z0-9._-]`; interval 20..=1000 ms (values outside are strictly
  rejected). Sockets live only at `<XDG_RUNTIME_DIR>/hypr/<SIG>/.socket.sock`
  and `.socket2.sock` (absolute `XDG_RUNTIME_DIR` required, no `/tmp`
  fallback); directories 0700/sockets 0600; symlink/dir collisions refused;
  stale sockets unlinked/rebound. Initial bounded `omarchy-state` fetch retries;
  2 s control timeouts and 64 KiB control response cap. Single-threaded
  nonblocking request/event loop; request max 4096 bytes, one request per
  connection, Quickshell-like no-EOF-required response in one write with no
  trailing newline; balanced-parenthesis completion so chunked dispatch
  requests cannot end early. Event clients max 8, nonblocking with 64 KiB
  per-client queue; slow/overflow clients dropped. Log capped 64 KiB of closed
  event/count/error tokens only (no titles, app_ids or raw expressions).
- **Closed queries:** `j/status` -> `{"configProvider":"lua"}`;
  `j/monitors` -> one synthetic `HEADLESS-1` monitor (id 0, output
  width/height/scale from state, synthetic 96-DPI physical dimensions,
  refreshRate 60.0, focused true, activeWorkspace numeric id/name without a
  hex address, reserved clamped from usable area, availableModes);
  `j/workspaces` -> active+occupied sorted numeric workspaces with monitor
  `HEADLESS-1`, monitorID 0, window count, `hasfullscreen`, `tiledLayout:dwindle`;
  `j/clients` -> deterministic order with synthetic stable
  `address:"0x<window_id>"`, class/initialClass app_id, title/initialTitle,
  pid 0, workspace id/name (D183 named special windows use sequential
  synthetic negative ids `-1`, `-2`, ... and `special:<name>`), monitor 0, at/size, floating,
  fullscreen/fullscreenClient 2 if fullscreen else 0, pinned false, tags [],
  hidden false, mapped true, focusHistoryID 0 for focused else deterministic,
  stableId. D191 adds `j/activewindow` (focused client object or `{}`),
  `j/activeworkspace` (active workspace entry in the `j/workspaces` shape),
  `j/cursorpos` (`{"x":<i32>,"y":<i32>}`) and plain `cursorpos`
  (`"<x>, <y>"`); see §92. Unknown -> `unknown request`; malformed/oversized -> `invalid
  request`; dispatch returns exact `ok` only when the authority response
  starts with `ok`, otherwise bounded safe `err ...`, `unsupported request` or
  `authority unavailable`.
- **Closed dispatch subset (no Lua/shell execution or command strings from
  clients):** `o.workspaces.focus(<slot>, "<output_name>")` ->
  `omarchy-workspace N`; `hl.dsp.focus({workspace="N"})`;
  `hl.dsp.focus({monitor="HEADLESS-1"})` no-op;
  `hl.dsp.focus({window="address:<hex>"})` and `hl.get_window(...)` form ->
  `omarchy-focus-window`; `hl.dsp.focus({direction="l"|"r"|"u"|"d"})` ->
  `omarchy-focus-direction`; `hl.dsp.window.set_prop(no_anim "1"|"unset")`
  no-op; `hl.dsp.window.move({workspace="N"|"special:<name>", follow=true|false
  optional default true, window=...})`; D183
  `hl.dsp.workspace.toggle_special("<name>")`; `hl.dsp.window.close`;
  `hl.dsp.window.float({action="toggle"|"on"|"off"})`;
  `hl.dsp.window.fullscreen({mode="fullscreen"})`. Addresses accept optional
  `0x` and 1..=16 hex digits and resolve to a snapshot `window_id`. Special
  names are 1..=32 ASCII alphanumeric/`_`/`-`; `special:<name>` is accepted
  only by `toggle_special` and `window.move` (not `hl.dsp.focus`). Relative/
  named workspaces, `maximized`, unknown/extra/duplicate fields,
  escapes, control characters, multiline Lua functions,
  `hl.dsp.layout/global/exec_cmd`, `alter_zorder`/`pin`/`tag`/`resize`/
  `center`, `hl.config`/`hl.window_rule`/`eval`, raw shell/`hyprctl` strings,
  arbitrary text and unknown addresses are explicitly rejected. A lock check
  runs before dispatch in addition to the authority lock guard.
- **Closed events:** `event>>data\n` on `.socket2.sock`, no initial replay
  (initial state via `j/*`). Fields/order match Quickshell 0.3.2:
  `createworkspacev2>>id,id` before window/workspace events for a new
  workspace; `focusedmon>>HEADLESS-1,ws`; `workspacev2>>ws,ws`;
  `closewindow>>0x..`; `movewindowv2>>0x..,ws,ws`;
  `changefloatingmode>>0x..,0|1`; `windowtitlev2>>0x..,title`;
  `openwindow>>0x..,ws,class,title`; `activewindowv2>>0x..` and empty
  `activewindowv2>>` on focus-clear (raw listeners only; Quickshell 0.3.2
  ignores empty data for its active model — known limitation, no ghost
  address); D183 `activespecial>>name,monitor` then
  `activespecialv2>>name,id,monitor` (empty name and id `0` when no special
  is shown; synthetic negative id when active); focused-workspace aggregate
  `fullscreen>>1`/`0`; `configreloaded>>` on output/usable change;
  `destroyworkspacev2>>id,id` after closes/moves/switch; `session_id` change
  emits previous-window close events and `configreloaded>>`. Titles/classes
  sanitized (control chars and class commas to space; bounded 256 bytes).
  Deterministic diff ordering. `j/monitors` reports the active special in
  `specialWorkspace` (`{"id":0,"name":""}` when none) and `j/workspaces`
  includes occupied/active special workspaces.
- **Budget/lab contract:** `tests/architecture_budget.rs` sums production SLOC
  across all `src/compat_adapter/**` + `src/bin/**` and adds
  `external_hyprland_adapter_is_separate_and_bounded` hygiene test;
  `lab/budget.sh`/`lab/run footprint` measure `pikes-compat-hypr` and include
  it in complete deployment stripped bytes
  (`authority + pikes-compat-lua + pikes-compat-hypr`). `lab/budgets.env` D144
  deliberate measured revisions: `ADAPTER_RUST_SLOC_BUDGET` 1,600 -> 3,550,
  `DEPLOYMENT_SLOC_BUDGET` 44,200 -> 46,400,
  `DEPLOYMENT_STRIPPED_BYTES_BUDGET` 4,400,000 -> 4,950,000, new
  `HYPR_ADAPTER_BINARY_UNSTRIPPED_BYTES_BUDGET=1,760,000` and
  `HYPR_ADAPTER_BINARY_STRIPPED_BYTES_BUDGET=512,000`. Rationale: standalone
  external adapter for the observed pinned shell `Quickshell.Hyprland`;
  authority/SLOC ceilings unchanged; no code moved/excluded to game counters;
  no new crate/dependency.
- **Validation / evidence:** `fmt-1798485355` PASS, `clippy-1798485360` PASS,
  `shell-1798485376` PASS (4 tests), `shell-1798485386` PASS (3 tests old
  adapter), `test-1798485389` 426 passed/0 failed/41 ignored;
  `fmt-1798486460` PASS, `clippy-1798486462` PASS, `shell-1798486463` PASS
  (2 integration + 10 unit), `test-1798486467` 439 passed/0 failed/41 ignored
  (pre-court; final `test-1798487408` 439 passed/0 failed/42 ignored),
  `budget-1798486526` PASS, `footprint-1798486537` `budget_verdict=yes`;
  `fmt-1798487375` PASS, `clippy-1798487377` PASS,
  `omarchy-court-1798487378` PASS 3 passed/0 failed/25.74 s (container 27 s,
  `memory.peak=290,684,928 B`, `oom_kill=0`), artifact
  `lab/artifacts/omarchy-court-1798487378/omarchy-court-real-omarchy-shell-hyprland-ipc.txt`.
  Observed real-shell court facts and non-claims are in `docs/evidence.md`
  D144 and `docs/decisions.md` D144: signature `pikes-hypr-court`, 5 settled
  base layers/usable `0,26,320,214` including dock `omarchy-dock` (Top(2) order
  3/4 anchors 14 req 0x207 zone 0 geom 0,33 320x207 ns_len 12), notifications
  panel Overlay(3), `warn_hyprland_instance_signature_unset=0`,
  `warn_hyprland_ipc_errors=0`, missing-hyprland-socket warning 0, workspace
  dispatch/events/byte-exact return, real window focus/move/float/fullscreen/
  close/refusal path with exact 68,480 px diff, lock refusal, menu overlay,
  worker SIGKILL epoch 1->2 with byte-exact output `diff_pixels=0` and
  unchanged shell/adapter PIDs/active connection ids (commits 86->101 and
  scene_generation 95->110 advanced; accepted connections 45->47 due transient
  shell connections — do not claim no client commit or exact accepted count),
  post-recovery requests/ping/menu/workspace reaction.
- **Explicit non-claims:** `bar_pointer_click=NOT_RUN` (no deterministic
  synthetic pointer-coordinate proof; proof is real adapter dispatch plus
  shell event/pixel rendering); no `hyprctl` binary/commands (`hyprctl` absent
  in pinned primary image); no `hyprland_toplevel_mapping_v1`/
  `hyprland_focus_grab_v1`/`hyprland_global_shortcuts_v1` protocols (at D144;
  D146 later adds bounded authority `zwlr_foreign_toplevel_manager_v1` v3
  with real-shell `ActiveWindow`/`ToplevelManager` court
  `omarchy-court-1798492589` PASS 4/0, bar middle-click `NOT_RUN`); no
  `startup-cover.sock` adapter;
  no DBus/PipeWire/NetworkManager/UPower/PAM/polkit/network/audio/tray or
  `python3`/agent collectors; no physical GPU/DRM/input/seat/login;
  software-headless 320x240 only; menu overlay layer/scene/output observed but
  full menu item functionality not exercised; no full desktop/drop-in
  certification. `tests/hypr_ipc_adapter.rs` covers raw Quickshell-style
  sockets against the real authority/WM/lock fixture including stale-socket
  restart and lock refusal, but not real Quickshell (separate court). D143
  scope remains distinct (4 layers, signature unset, `hyprctl` absent).
- **Reverse if:** the adapter accepts arbitrary Lua/shell/command strings,
  evaluates client expressions, provides a `hyprctl` binary or general
  Hyprland query/event compatibility, bypasses the authority lock/WM guards,
  or the court substitutes a slice/fixture for the real unmodified shell or
  claims `bar_pointer_click`, full menu item functionality, foreign-toplevel/
  focus-grab/global-shortcut protocols or drop-in desktop support.

## 55. Client-only CLI presentation contract (D145; `status`, `wait`, `events --follow/--jsonl`, `watch`)

- **Boundary.** `src/cli/**` is binary-only client presentation included by
  `src/main.rs` (`mod cli;`), never by `src/lib.rs`, excluded from trusted
  authority SLOC, measured separately by `CLIENT_PRESENTATION_SLOC_BUDGET`,
  and included in complete deployment SLOC/footprint. It polls existing
  read-only authority endpoints (`ctl status`, control `events`, `inspect
  renderer`/`workspace`) and adds no authority protocol operation, watcher,
  thread, queue or steady-state work. Existing `pikes capabilities`,
  `inspect`, `events` (without `--follow/--jsonl`), `validate`, `apply`,
  `rollback`, `capture` and `input` behavior and canonical `--json` responses
  are unchanged; the only intercept is `events` with `--follow` or `--jsonl`.
  These commands are not canonical authority control protocol operations;
  their JSON envelopes (`pikes-status/1`, `pikes-wait/1`, `pikes-watch/1`)
  are bounded client-derived convenience schemas.
- **Terminal/UX policy.** TTY detection uses `std::io::IsTerminal`;
  `--color auto|always|never` (default auto). Precedence: `--color never`
  disables ANSI always; explicit `--color always` forces ANSI/Unicode pretty
  output even when piped/`NO_COLOR`/`TERM=dumb`; otherwise non-empty
  `NO_COLOR` disables colour, `TERM=dumb` selects ASCII/plain and no
  animation, and non-TTY auto emits plain stable output. `--no-animation`
  disables animation/spinner. No cursor hide/show, alternate screen or raw
  mode; ANSI is limited to SGR styling plus carriage-return/space spinner
  clearing; `--json`/`--jsonl` emit no ANSI/spinner/decoration; stdout data,
  stderr diagnostics; untrusted/descriptive text passes `display_text`
  (C0/C1/ESC/DEL/CR/LF/TAB -> spaces, UTF-8 bounded); strict durations are
  unsigned decimal + `ms|s|m` in 1ms..=1h; spinner is TTY-only, delayed
  ~120ms, ASCII ~8Hz, stops immediately and never displays fake percentages
  or delays fast completion. `--help` exits 0 for the new commands; errors
  exit 1 with no partial stdout/JSON.
- **`pikes status`.** Runtime directory via explicit `--runtime-dir DIR`,
  `PIKES_RUNTIME_DIR`, or D162 bounded unambiguous discovery (§69); selects
  only existing `ctl status` fields and applies fail-closed health precedence: locked
  (`locked=1` or missing/non-unlocked `lock_phase`) -> degraded
  (`phase=degraded`/`presenter_closed=1`) -> starting -> recovering
  (`phase=recovering`/`restoring=1`) -> operational (`phase=running`) ->
  unknown. Missing numerics render `-` plain / `null` JSON; no RSS/field not
  present in `status` is fabricated. Plain non-TTY is one fixed-order line
  `status ok=true health=...` (no ANSI); TTY uses a bounded styled block;
  `--json` is one compact line
  `{"ok":true,"op":"status","schema":"pikes-status/1",...}`.
- **`pikes wait`.** `[--runtime-dir DIR] --for CONDITION [flags] [--timeout
  DURATION] [--json] [--color ...] [--no-animation]`. Conditions:
  `worker-confirmed --transaction TXN` (scans retained journal from
  `oldest_sequence-1`, bounded 16 pages/2048 events, matches
  `control_transaction_presented` with matching txn/outcome/confirmation, emits
  superseded` on `control_transaction_presentation_superseded`, exit 1 on
  rejected transaction or in-wait `resync_required`; retained/future journal
  only);
  `renderer-running [--epoch N]` (`worker_phase=running`, optional
  `worker_epoch >= N`); `locked`/`unlocked` (from `ctl status`);
  `content-changed --window ID --after GEN` (target window entry only,
  `scene_generation > GEN`; absence not success). Poll ~50ms against a
  monotonic deadline; timeout strict `ms|s|m` default 5s max 300s. Exit codes:
  0 satisfied; 1 error/rejected/unsupported/resync_required; 2 superseded; 124
  timeout. Structured stdout is always
  `wait ok=true|false outcome=... key=value... elapsed_ms=N` or compact
  `pikes-wait/1` JSON; timeout is `outcome=timeout reason=deadline` and never
  represents rejection/failure; transport/parse errors fail explicitly on
  stderr/exit 1.
- **`pikes events --follow/--jsonl`.** Existing `events` without these flags
  is unchanged. One-shot `--jsonl` emits one canonical event record per
  compact JSON line from one `events` request (no wrapper/ANSI; event records
  have no `type`); incomplete history (`resync_required` or `missed>0`) emits
  explicit control line `{"type":"resync","required":true,
  "reason":"history_gap","oldest_sequence":N,"newest_sequence":N,
  "missed":N,"dropped_total":N}`. `--follow` starts at `--since N` or the
  current newest sequence (tail semantics), pages `has_more` bounded 16
  pages/cycle, emits each `seq>cursor` once ascending, sleeps
  `--interval-ms` 20..=1000 (default 100) only when caught up, and reports
  history gaps explicitly (JSONL resync line on stdout or
  `resync_required ...` on stderr for human output) before continuing from
  `oldest_sequence.saturating_sub(1)`. `--follow --json` and `--jsonl --json`
  are rejected. JSONL never contains ANSI/spinner; errors stderr/exit 1.
- **`pikes watch`.** `[--runtime-dir DIR] [--interval-ms N] [--once] [--json]
  [--color ...] [--no-animation]`; polls `ctl status` only. `--once` matches
  `status` plain/pretty or emits compact `pikes-watch/1` JSON; continuous
  prints the first frame immediately then only changed selected reports
  (deduplicated), interval 50..=5000 (default 500). Non-TTY plain is stable
  `watch ok=true ...`; TTY/`--color always` uses styled status block;
  `--json` emits one compact `pikes-watch/1` line per changed frame. No
  spinner, screen clear or alternate screen; errors stderr/exit 1.
- **Non-claims / bounds.** No PTY-based interactive TTY test (policy/spinner
  unit-tested, `--color always`/non-TTY integration tested); no full-screen
  TTY dashboard; D145 shipped no session discovery (D162 later adds bounded
  unambiguous client discovery, §69); pre-existing
  control commands keep original plain/TTY output; no shell completions or
  per-command help for pre-existing commands; Ctrl+C uses default signal
  termination (no explicit handler, no raw mode/cursor hide/alternate
  screen); `pikes-status/1`/`pikes-wait/1`/`pikes-watch/1` are client-derived
  schemas; no authority hot-path/protocol/policy/steady-state change; client
  presentation SLOC/binary growth is accounted separately and by deliberate
  measured revisions; `lab/run budget` and `tests/architecture_budget.rs`
  enforce the budgets. Evidence: `test-1798489419` 483 passed/0 failed/42
  ignored, `budget-1798489466` PASS, `footprint-1798489489`
  `budget_verdict=yes`; see D145 and `docs/evidence.md`.

## 56. Bounded `zwlr_foreign_toplevel_manager_v1` (v3) authority support (D146)

- **Scope / boundary.** The authority advertises
  `zwlr_foreign_toplevel_manager_v1` at version 3 and serves handles at the
  bound manager version. Implementation is one focused module,
  `src/session/foreign_toplevel.rs`, plus one `SessionState` field and sync
  call; no new crate/package and no `Cargo.lock` change. No authority thread,
  timer or queue is added. `sync_foreign_toplevels()` runs once per event-loop
  iteration immediately before `flush_clients()`, returns immediately when no
  manager is bound (apart from draining a bounded overflow-finish queue), and
  emits nothing when WM/property state is unchanged.
- **State / events.** In `--wm` mode there is one handle per authoritative WM
  window across all workspaces in stable workspace/window order; without WM
  no handles are created. Titles/app_ids come from bounded xdg records;
  `state` arrays encode activated (2; focused and unlocked) and, for handle
  version >= 2, fullscreen (3); maximized/minimized are never claimed. The
  initial batch sends `title`, `app_id`, `state`, `output_enter` for the first
  live same-client authority `wl_output`, then `done`; later changes send only
  changed properties then `done`. Output bind after handle creation emits
  enter later; output change emits leave/enter and never enters dead
  resources. Hidden-workspace windows remain listed with activated false.
  The v3 `parent` event is never emitted. Unmap/destroy/disconnect emits
  `closed` and removes the handle; closed handles are inert and never
  resurrected (remap creates a fresh handle; explicit handle destroy
  suppresses recreation while the same window is live).
- **Bounds / ownership.** At most 16 managers globally and 4 per connection;
  an over-limit bind still creates the resource and emits `finished` on the
  next sync (bounded pending-finish queue; flood beyond fails closed with a
  protocol error). Per-manager live handles are bounded by `MAX_LAYERS` (32)
  and tracked per manager/window key. Cleanup occurs on handle destroy,
  manager stop/destroy, window removal and client disconnect. Manager `stop`
  emits `finished` and removes tracking. Unknown/stale/dead handles and
  requests are ignored without panicking.
- **Controls / validation.** Every mutating request revalidates live resource
  and active manager/handle tracking, current WM window membership, WM enable
  and unlocked session state (`core.lock_active()` or non-unlocked phase).
  `activate` requires a live same-client `wl_seat` with an authority seat
  binding and dispatches `WmCommand::FocusWindow(key)` through the shared
  `wm_handle_command`; `close` dispatches `WmCommand::Close(Some(key))`;
  `set_fullscreen` (null or live authority-owned same-client output hint)/
  `unset_fullscreen` use `wm_client_set_fullscreen`; maximize/minimize
  requests are no-ops. `set_rectangle` validates a live same-client
  authority-managed `wl_surface` and bounded non-negative width/height (both
  zero removes) and posts `invalid_rectangle` only for genuinely invalid
  rectangles. Mutating requests are ignored while locked; lock clears
  activated on handles and unlock restores authority state and controls.
  Worker epoch replacement preserves handles without churn when WM state is
  unchanged.
- **Verification / non-claims.** Default `tests/foreign_toplevel.rs` (5 tests)
  uses real `wayland-client` and `wayland-protocols-wlr` client bindings with
  `WmFixtureClient`/lock fixtures to cover global v3, initial/changed events,
  focus/workspace/activate/close/fullscreen/max-min/rectangle, unmap/destroy/
  remap/closed semantics, stale/closed requests, stop/limit/hostile disconnect
  bounds, lock refusal/restore, v1 fullscreen omission and worker epoch handle
  Real unmodified pinned Omarchy shell 4.6.3 + `pikes-compat-hypr` court
  `unmodified_omarchy_shell_toplevel_manager_tracks_active_window`
  (`omarchy-court-1798492589` PASS 4/0, software-headless 320x240) enables the
  built-in `omarchy.active-window` bar widget through `qs ipc` and observes
  `Quickshell.Wayland.ToplevelManager` tracking: hidden zero-width baseline
  (`itemVisible=false`, `itemWidth=0`, bar hash unchanged), window A title
  (`pikesA` width 64 → `pikes-alpha-long` width 136, Δ72, bar hashes
  `0xd8bddb66bd8f5755` → `0xdb2f467bcda421af`), empty-title app_id fallback
  (`pikes.alpha` width 99) and app_id change (`pikes.alpha.app` width 128,
  Δ29), second window B focus (`beta-window-B` width 114, bar hash
  `0xc94772209747a3c3`), authority `omarchy-close-window` xdg close with
  return to window A (width 136, bar hash `0xdb2f467bcda421af`), worker
  SIGKILL epoch 1→2 preserving widget width/bar hash/window and no stale
  close (`recover_us=5551`, `diff_pixels=0`), and final hide returning
  byte-exact baseline (`0xf0938addaa3cccbe`); expected warnings remain, no
  fatal log, shell/adapter PIDs unchanged. The ActiveWindow middle-click path
  is `NOT_RUN` in that court because the real shell's full-screen
  notifications overlay (layer 3, namespace len 21, geometry `-79,0,399,240`)
  owns pointer focus over the bar (`pointer_focus=1:8`, bar `1:2`) in the
  current geometry-only layer hit test without `wl_surface` input-region
  support; close is verified through authority `omarchy-close-window` and the
  default-suite `tests/foreign_toplevel.rs` fixture. No `parent`, maximize/
  minimize/geometry/icon claims; no physical GPU/DRM/input/seat/login claims.
  Evidence: default `test-1798492540` 488 passed/0 failed/43 ignored (new
  ignored court test; prior 42 +1), focused `shell-1798492456` 1 passed/0
  failed, full `omarchy-court-1798492589` 4 passed/0 failed, no production
  source change so `budget`/`footprint` NOT RUN (unchanged D146 measurements
  `test-1798491837` 488/0/42, `budget-1798491965` PASS,
  `footprint-1798491975` `budget_verdict=yes`).

## 57. Bounded layer, layer-popup, toplevel and hierarchy `wl_surface.set_input_region` pointer hit testing (D147, D153)

- **Scope / boundary.** D147 implements mapped layer surfaces and layer
  popups (`LayerInputSurface`/`LayerPopupInputSurface`). D153 extends the
  same bounded pure `SurfaceInputRegion` to mapped xdg toplevels, their xdg
  popups and wl_subsurfaces through `HierarchyInputSurface { surface, rect,
  input_region }` stored in `InputState` `toplevels`, `hierarchy_surfaces`
  and `grab_focus`. Both read Smithay's committed
  `SurfaceAttributes.input_region`; no new protocol/global, crate or
  `Cargo.lock` change. Keyboard focus rules and stacking are unchanged (the
  input region is pointer input only); lock surfaces and popup-grab pointer
  capture run before ordinary hit testing and are unchanged; pointer
  constraints, cursor shape and touch remain unchanged/unsupported.
- **Pure region semantics / bounds.** `SurfaceInputRegion` holds at most
  `MAX_INPUT_REGION_RECTS=64` ordered `InputRegionRect` values with
  `InputRegionOp::Add`/`Subtract` in surface-local coordinates. Only positive
  width/height rectangles are retained; non-positive rectangles are skipped.
  D147/D153 historically retained the first 64 rectangles and ignored later
  ones deterministically; D158 supersedes that truncation (see §67):
  encountering a 65th positive rectangle yields an explicit overflow region
  (`is_overflow() == true`) with no retained rectangles (`rects()` empty,
  `is_empty()` true) and `contains_local`/`region_hit` false everywhere
  (fail-closed click-through), so a dropped subtract can never widen the
  region. `None` means the protocol default whole surface; `Some(empty)`
  excludes every point (fully click-through), and overflow is also
  click-through. Points are tested by mapping the output-space point through
  `InputRect::to_surface_local`, honoring clipped/mapping origins for layer
  popups; hit testing first requires the mapping rectangle to contain the point
  and then requires the effective surface-local region to include it.
- **Commit behavior.** `committed_input_region` converts Smithay
  `RegionAttributes` preserving add/subtract order. Layer buffer/state commits
  and hierarchy commits call `sync_layer_input()`; the state-only hierarchy
  commit early return also calls `sync_hierarchy_pointer_input()` so mapped
  layer-popup, popup, subsurface and toplevel region updates take effect
  without a new buffer/geometry change. Simple-toplevel `on_commit` state-only
  commits call `refresh_toplevel_input_region` and map/content commits pass
  the committed region. In `--wm` existing-window content-only commits keep
  the clone-free layout/content fast path; when the committed region changes
  only the targeted toplevel region/pointer focus is refreshed
  (`set_toplevel_input_region`), and unchanged-region content commits do no
  full scene/layout sync. `wm_sync_input` and control-plane `validate`
  prediction carry the same region-bearing toplevel records.
- **Verification.** Pure unit tests in `src/core/input.rs` cover ordered
  add/subtract, non-positive skipping, the 64-rectangle cap, empty/whole
  behavior, mapping origins, layer/popup hit testing and (D153)
  toplevel/hierarchy origin/commit updates. Default `tests/input_region.rs`
  now has 7 real Wayland SHM client tests through
  `common::surface::SurfaceClient`: D147 layer/layer-popup tests plus D153
  toplevel click-through/add/subtract/clear/per-client input events,
  window-geometry origin/shadow/commit updates, subsurface and popup local
  origins with synchronized state-only commits, WM content-only/state-only
  refresh and worker SIGKILL recovery preserving region routing on the
  original connection. Real unmodified Omarchy shell court
  `unmodified_omarchy_shell_toplevel_manager_tracks_active_window` requires
  bar pointer focus and shell `ToplevelManager` middle-click close
  (`omarchy-court-1798493272` PASS 4/0, `pointer_focus=1:2`/`bar_key=1:2`
  over empty-region panel `1:8`, `close_click=PASS`, epoch 1->2). D153
  validation: `test-1798502023` **514 passed / 0 failed / 45 ignored** (6 new
  default tests), `budget-1798502099` PASS and `footprint-1798502153`
  `budget_verdict=yes` (authority 41,192/41,200 SLOC, `src/session/mod.rs`
  raw 6,806/6,830, deployment 50,109/50,200 SLOC, stripped authority
  4,046,400/4,100,000 B, deployment stripped 5,156,024/5,185,000 B; no
  ceiling revisions). Post-commit real-application validation addendum on
  `f1049d4` (assertions unchanged, docs-only, software-headless synthetic):
  `doctor-1798502287` PASS; `real-apps-court-1798502290` PASS 2/0 (GTK3/Qt6
  matrix 10/10 + GTK3 layer-bar menus/submenu/recovery);
  `omarchy-court-1798502297` PASS 6/0 (unmodified shell ToplevelManager
  pointer focus/close/recovery, dock focus grab, global shortcut, IPC
  adapter, slice/layer recovery); `browser-court-1798502374` PASS 1/0 (real
  Chromium 159.0.8154.112 matrix 10/10 on the cached pinned browser layer).
- **Non-claims.** No pointer-constraint, cursor-shape or touch support; lock
  surfaces, popup-grab pointer capture, keyboard focus and layer/toplevel
  stacking unchanged; D147 layer routing unchanged; no physical GPU/DRM/
  input/seat/login; no full shell certification; D146 non-claims (`parent`,
  maximize/minimize/geometry/icon/pinned properties, `hyprctl`) remain
  unchanged. D153 implementation validation used deterministic fixtures
  only; the post-commit addendum reruns existing real-app/shell/browser
  courts unchanged (software-headless synthetic regression evidence, not new
  D153-specific toolkit region assertions).

## 58. Bounded `hyprland_toplevel_mapping_v1` (v1) authority support (D148)

- **Scope / protocol.** The authority advertises
  `hyprland_toplevel_mapping_manager_v1` version 1 from the exact official
  `protocols/hyprland/hyprland-toplevel-mapping-v1.xml` (BSD-licensed copy),
  generated at build time with pinned `wayland-scanner = "=0.31.11"`
  (`generate_interfaces!`/`generate_server_code!` mirroring the
  wayland-protocols macro). Interfaces/messages/args keep official names:
  manager requests `get_window_for_toplevel` (new
  `hyprland_toplevel_window_mapping_handle_v1`, object
  `ext_foreign_toplevel_handle_v1`), `get_window_for_toplevel_wlr` (new
  handle, object `zwlr_foreign_toplevel_handle_v1`), `destroy`; handle events
  `window_address(uint address_hi, uint address)`, `failed()`, request
  `destroy`. No other crate, lock package or Hyprland IPC behavior is added;
  external `pikes-compat-hypr` remains required/unchanged.
- **Bounds / failure policy.** At most 16 managers globally and 4 per
  connection; each manager tracks at most 64 mapping handles (`MAX_LAYERS *
  2`). Manager `destroy` drops tracking while created handle objects remain
  valid until their own `destroy` (their one-shot result was already emitted;
  no further events are sent); disconnect removes all tracked managers and
  handles for that connection. Over-capacity manager bind and handle creation
  fail closed with a protocol error on the manager (`post_error(0, ...)`) and
  do not accumulate state; the adversarial/overflow connection is isolated
  from healthy clients.
- **Mapping semantics.** `get_window_for_toplevel_wlr` validates the target
  belongs to the same client/connection, is alive/non-closed and is an active
  handle tracked by `ForeignToplevelState` for an authoritative WM window
  (`foreign_toplevel_handle_key`). If `SessionState::window_id_for(key)`
  yields a nonzero authority window id, the handle emits
  `window_address((id >> 32) as u32, id as u32)` (small ids have `hi=0`,
  `lo=window_id`; synthetic `0x<window_id>` matches `pikes-compat-hypr`
  `j/clients`); otherwise it emits `failed`. Closed, stale, unknown,
  unmapped and wrong-connection targets emit `failed`; handles are one-shot
  and later/unknown requests are ignored without panicking. Lock state is
  metadata-only and does not alter mapping; closed targets still fail.
  Addresses derive from authority window identity, so they are stable across
  worker epochs/replacement. Pikes does not advertise
  `ext_foreign_toplevel_list_v1`; `get_window_for_toplevel` still initializes
  the new handle object and immediately emits `failed`.
- **Tests / real-shell evidence.** `tests/hyprland_mapping.rs` (real
  `wayland-client`, `wayland-protocols-wlr` and generated client code from the
  same XML; 3 tests) covers global v1, exact address/hi-lo, one-shot repeat,
  lock neutrality, worker SIGKILL stability, closed/stopped `failed`, two
  client isolation, manager/handle bounds and overflow/disconnect cleanup.
  `tests/omarchy_court.rs` tracks `warn_hyprland_toplevel_mapping` and asserts
  0 in both unmodified-shell courts; `omarchy-court-1798493913` PASS 4/0 with
  `warn_hyprland_toplevel_mapping=0` in both (ToplevelManager court also
  `warn_foreign_toplevel_toplevelmanager=0`) and prior warning counts kept.
  Default `test-1798494045` 495 passed/0 failed/43 ignored;
  `budget-1798494087` PASS / `footprint-1798494136` `budget_verdict=yes`
  (deliberate measured SLOC ceiling revisions 40,000→40,500 and
  49,000→49,500; authority 40,017/40,500, deployment 48,894/49,500; no
  binary/deps/lock ceiling revisions).
- **Non-claims.** No `ext_foreign_toplevel_list_v1`; no real-shell internal
  handle-request/Dock-mapping proof beyond warning absence and default tests;
  no `hyprland_focus_grab_v1` at D148 time (§59/D149 later adds the bounded
  focus-grab subset; D150 later adds bounded `hyprland_global_shortcuts_v1` registration/typed bindings), no `hyprctl`, general
  Hyprland dispatch/Lua or other Hyprland-private protocols; no physical
  GPU/DRM/input/seat/login; no full shell certification; locking does not
  gate metadata mapping.

## 59. Bounded `hyprland_focus_grab_v1` (v1) authority support (D149)

- **Scope / protocol.** The authority advertises
  `hyprland_focus_grab_manager_v1` version 1 from the exact official
  `protocols/hyprland/hyprland-focus-grab-v1.xml` (BSD-licensed copy),
  generated at build time with pinned `wayland-scanner = "=0.31.11"`
  (`generate_interfaces!`/`generate_server_code!` matching the existing
  mapping pattern). Interfaces/messages/args keep official names: manager
  requests `create_grab(new_id hyprland_focus_grab_v1)`, `destroy`; grab
  requests `add_surface(wl_surface)`, `remove_surface(wl_surface)`, `commit`,
  `destroy`; event `cleared()`. No new crate or Cargo.lock package is added;
  status adds `focus_grab_active` and `focus_grab_grabs`. Management is
  authority-owned and has no extra thread/timer; one cheap per-event-loop
  sync/prune runs before flush and returns immediately when no grabs exist.
- **Bounds / failure policy.** At most 16 managers globally and 4 per
  connection; at most 32 grabs globally, 8 per connection and 4 per manager;
  at most 32 whitelisted surfaces per grab (`MAX_LAYERS`) across bounded
  pending+committed lists. Over-capacity manager bind, grab creation and
  surface add fail closed with a protocol error and no accumulated state.
  Manager `destroy` drops only the manager tracking: existing grab objects
  remain valid until their own destroy/clear/disconnect. Disconnect removes
  all managers and grabs for that connection. Only live `wl_surface` objects
  owned by the same connection and tracked in `SessionState::surface_keys`
  enter the whitelist; wrong-client, dead or untracked surfaces are
  ignored/rejected.
- **Whitelist semantics.** Pending starts as a copy of committed;
  `add_surface` ignores duplicates, `remove_surface` edits pending only, and
  `commit` applies pending to committed with no churn for duplicate/stable
  commits. An unlocked commit from empty to non-empty activates the grab and
  clears any previously active grab first (whitelist cleared, `cleared`
  emitted), enforcing one active focus grab globally. Non-empty to empty
  while active deactivates and emits `cleared`. Surface destruction/unmap
  removes the surface from pending+committed; an active grab whose committed
  list becomes empty deactivates and emits `cleared`, otherwise keyboard
  focus switches to the remaining mapped whitelisted surface. Grab object
  `destroy` deactivates without emitting `cleared` to the destroyed object.
  Lock clears active grabs with `cleared` and suppresses activation while
  locked (including add/remove commits); after unlock a client may
  create/commit anew. Active state survives presentation-worker replacement.
- **Keyboard / pointer semantics.** `InputState` is pure (no unsafe, no
  Smithay) and holds the active committed whitelist. Effective keyboard focus
  precedence is lock surfaces > active focus-grab target > existing keyboard
  grab / exclusive layer / on-demand layer / toplevel. Target selection keeps
  existing keyboard focus when still whitelisted and mapped, else chooses the
  highest-stacking mapped whitelisted surface (layer band/popup rank with
  committed-order ties); all-unmapped yields no focus so keys do not leak.
  While a grab is active WM authority shortcuts are not consumed. On pointer
  button press, if the current pointer target is not whitelisted, the grab is
  cleared (`cleared` emitted), the focus delta applied, state bumped and the
  press consumed (no button delivered to any underlying surface). This runs
  before xdg layer-popup dismissal and click-to-focus; clicks inside the
  whitelist follow normal delivery. Pointer motion never clears the grab.
  Agent target-bound pointer input uses the same path and consumes outside
  clicks.
- **Tests / real-shell evidence.** `tests/hyprland_focus_grab.rs` (real
  `wayland-client` + generated client code from the same XML; 8 tests) covers
  global v1, activation/input routing, inside/outside click and motion,
  pending/commit/duplicate/destroy/unmap semantics, keyboard shortcut gating,
  lock clearing/no activation/post-unlock fresh commit, two-client isolation,
  worker SIGKILL preservation, manager destroy keeps grab, manager/grab/
  surface bounds, wrong-client/foreign id rejection, and agent target-bound
  consumption. `tests/omarchy_court.rs` adds `warn_hyprland_focus_grab` zeros
  in existing courts plus ignored
  `unmodified_omarchy_shell_focus_grab_dock_menu_outside_click`; full
  `omarchy-court-1798495397` PASS 5/0 records dock `1:8`/`0,33,320,207`,
  right-click open `(160,213)`, active/grabs 1/1, baseline/open/closed hashes
  `0xaddb42e1e641ed7b`/`0x4d9b02bcb083480a`/`0xaddb42e1e641ed7b`
  (`open_diff_pixels=18269`, `closed_diff_pixels=0`), outside background
  click `(160,29)` consumed and closed via `cleared` without hide IPC, reopen
  match, worker epoch 1→2 preservation, post-recovery outside close, and
  `warn_hyprland_focus_grab=0` in all three real-shell leaf summaries.
  `test-1798495356` 503 passed/0 failed/44 ignored (new ignored court raises
  ignored 43→44); `budget-1798495076` PASS / `footprint-1798495126`
  `budget_verdict=yes` with deliberate SLOC revisions 40,500→41,200 and
  49,500→50,200 (authority 40,677/41,200 in 45 files, deployment 49,554/
  50,200, mod raw 6,798/6,800; binaries/deps/lock ceilings unchanged).
- **Non-claims.** Bounded authority subset only; same-surface whitelist
  membership (no ancestor/descendant matching); no new status detail beyond
  active/grab counts; D150 later adds bounded `hyprland_global_shortcuts_v1` registration/typed bindings; no `ext-idle-notify-v1`,
  `hyprctl` binary/commands, general Hyprland dispatch/Lua or other
  Hyprland-private protocols; real-shell evidence covers the dock settings
  menu outside-click path and worker recovery, not every PopupCard/menu/dock
  popup; no physical GPU/DRM/input/seat/login; no full shell certification;
  software-headless 320x240 only.

## 60. Bounded `hyprland_global_shortcuts_v1` (v1) authority support and typed global bindings (D150)

- **Protocol / dependency.** Add exact official BSD-licensed
  `protocols/hyprland/hyprland-global-shortcuts-v1.xml` and generate server
  code at build time with pinned `wayland-scanner = "=0.31.11"` (existing
  crate/lock, no new dependency). Advertise
  `hyprland_global_shortcuts_manager_v1` v1 from authority setup.
  Interfaces/messages keep official names: manager requests
  `register_shortcut(new_id hyprland_global_shortcut_v1, id, app_id,
  description, trigger_description)` and destructor `destroy`, error enum
  `already_taken=0`; shortcut events `pressed(tv_sec_hi, tv_sec_lo, tv_nsec)`
  and `released(...)`, destructor request `destroy`.
- **Bounds / failure policy.** At most 16 managers global / 4 per connection;
  at most 256 live shortcuts global / 128 per connection / 64 per manager.
  Shortcut metadata is bounded printable ASCII: non-empty `id` and `app_id`
  <=128 bytes, optional `description`/`trigger_description` <=256 bytes;
  control/non-ASCII/overlong metadata fails closed with protocol error 1;
  capacity fails closed with protocol error 2. Duplicate `app_id` + `id`
  across live shortcuts raises protocol-defined `already_taken` (error 0) on
  the manager and leaves the existing shortcut registered; the offending
  connection is terminated by the protocol error. Each live shortcut stores
  its connection, manager id and exact `app_id`/`id`. Manager `destroy`
  removes only manager tracking: existing shortcut objects remain valid
  until their own `destroy`/disconnect (protocol). Shortcut destroy, resource
  destruction and disconnect remove tracking; stale/dead resources never
  panic or receive events; disconnect cleanup clears all managers/shortcuts
  for that connection. Status adds `global_shortcut_managers` and
  `global_shortcuts`.
- **Trigger API / timestamps / release pairing.**
  `trigger_global_shortcut("app_id:name", pressed)` splits on the first
  colon so the name may itself contain colons (`omarchy:panelAt.right:1`),
  requires non-empty bounded parts over `A-Za-z0-9_.:-`, rejects invalid
  targets, emits `pressed`/`released` with current realtime
  `SystemTime::now()` split into `tv_sec_hi`/`tv_sec_lo` and `tv_nsec` to
  every matching live shortcut resource and returns whether a live shortcut
  matched. It is suppressed while locked and uses no authority thread/timer
  or blocking work. Registration is authority-owned state preserved across
  lock cycles, focus grabs and worker replacement. Adapter global-binding
  key presses remember at most 32 `keycode -> target` pairs; the release
  path emits `released` for the remembered target alongside existing
  `release_consumed` semantics and clears pairings on release/lock/disconnect
  or shortcut destruction without duplicate pressed/released events.
- **Typed binding table / adapter wire / Lua shim.** `BindingAction` is a
  closed enum now including `GlobalShortcut(String)` with bounded target
  validation (no arbitrary command/Lua). Adapter wire adds
  `rec <mod> <keycode> global <target>`; authority parser validates the
  target and returns `invalid_global` on malformed input. `hl_shim.lua`
  `classify_dispatch` returns class `global` with the target payload only
  when `kind == "global"` and the argument is a string matching bounded
  `app_id:name` over `A-Za-z0-9_.:-` (first-colon split); invalid arguments
  remain explicit `unsupported global:...`, and blocked options on a global
  binding become unsupported like native/exec. `protocol.rs` parses shim
  class `global`, translates `CandidateAction::Global` to `WireAction::Global`
  and encodes `rec ... global ...`, preserving duplicate-chord shadowing,
  key/option filtering, skipped reasons and last-known-good behavior.
  `BindingTable`/`InstallSummary` keep `records` including all records,
  `native` only native, and `aliases` only `DispatchAlias` (so adapter
  AliasBook counts match), with globals counted separately; status adds
  `bindings_globals` and adapter logs add `globals=` after
  `duplicate_shadows=`. Existing wire `ok install token= gen= records=
  native= aliases= defaults=` is unchanged. Global binding dispatch follows
  existing input gating: not dispatched while locked or while
  layer/focus-grab keyboard focus is active; existing focus-grab/lock
  invariants are not weakened.
- **Tests / evidence.** Default `tests/hyprland_global_shortcuts.rs` (2 tests,
  real `wayland-client` + generated client from XML) covers v1 global,
  exact app_id/id, duplicate `already_taken` (error 0), metadata and
  manager/shortcut bounds fail closed, manager destroy keeps shortcuts,
  shortcut destroy stops events, disconnect cleanup, colon names, adapter
  handshake/invalid target, consumed synthetic key press/release with exact
  one pressed+one released and valid split realtime timestamps, unrelated/
  unknown targets no event, lock suppression/release cleanup, worker SIGKILL
  preservation and post-recovery trigger. `src/core/bindings.rs` adds the
  bounded target/mixed-count unit test; `tests/compat_lua_adapter.rs` adds
  shim global classification/translation/encode and authority global record
  install/validation/dispatch tests. `lua-adapter-court-1798496600` PASS 1/0:
  pinned unmodified Omarchy config `lua_bind_calls=252` moves from
  `records=102 native=44 aliases=58 skipped=150` with `global:51`,
  `keys_unsupported:11`, `option_unsupported:27` to
  `records=140 native=44 aliases=58 globals=38 skipped=112
  duplicate_shadows=0`, `global:51` gone with `keys_unsupported:13` and
  `option_unsupported:38`; explicit skipped list is
  `callback_expression:8,callback_lua:7,dispatch:31,focus_monitor:2,
  focus_workspace:5,keys_unsupported:13,option_unsupported:38,
  window_fullscreen:1,window_move:5,window_move_workspace:2`.
  `omarchy-court-1798496608` PASS 5/0: all four real-shell leaves record
  `warn_global_shortcut_protocol=0` and shell startup waits for exactly 46
  registered shortcuts; no shell errors. Default `test-1798496559`
  508 passed/0 failed/44 ignored; `budget-1798496664` PASS (authority
  41,137/41,200 in 46 files, `session/mod.rs` raw 6,805/6,830 deliberate
  revision, deployment 50,054/50,200, adapter Rust 3,506/3,550, shim
  777/800, deps 64/70/125; footprint-1798496677 `budget_verdict=yes` with
  ready RSS 4,780/6,144 KiB, baseline 4,732/6,144 KiB and unchanged binary
  ceilings). Lua court verifies translation/install, not live global trigger
  delivery to a real shell; real-shell courts run with the Hypr IPC adapter
  only, so combined real-shell+Lua live trigger is not exercised in D150
  (D151 later records the combined live-trigger court in §61).
- **Non-claims.** Bounded authority subset only; no general Hyprland
  dispatch/Lua, arbitrary commands, `hyprctl`, `ext-idle-notify-v1`; at D150
  no combined real-shell+Lua live global-shortcut trigger evidence was
  recorded (D151 closes this in §61; second-press toggle under exclusive
  layer keyboard focus remains not claimed); no physical GPU/DRM/input/
  seat/login; software-headless 320x240 only; no full Omarchy shell
  certification or general compatibility certification.

## 61. Combined real-shell + pinned Omarchy Lua live global-shortcut trigger court (D151)

- **Scope / dependency boundary.** Test-and-docs-only change: ignored court
  `unmodified_omarchy_shell_global_shortcut_opens_menu` in
  `tests/omarchy_court.rs` (isolated Lua fixture helpers copied from the Lua
  adapter court) and D151 documentation. No production `src/` change, no new
  crate/protocol/dependency and no `Cargo.lock` change; test-only code has no
  production SLOC budget impact. The court runs under
  `./lab/run omarchy-court` with the pinned lab image and the existing
  `lock-fixture,lab-hooks` build, using real pinned Lua 5.5.1, the external
  `pikes-compat-lua` and `pikes-compat-hypr` adapters, and the unmodified
  pinned `/usr/share/omarchy/shell` at software-headless 320x240.
- **Combined fixture / proof contract.** Copy the pinned unmodified
  `/usr/share/omarchy/config/hypr` tree into an isolated fixture home and
  verify byte-identity (files, bytes, FNV-1a64: 9 files, 9,383 bytes,
  `882acb64fc679115`); run `pikes-compat-lua` in trusted mode on the copied
  `hyprland.lua` and `pikes-compat-hypr` with signature `pikes-hypr-court`.
  Wait for authority `bindings_mode=configured` with `records=140 native=44
  aliases=58 globals=38 skipped=112 duplicate_shadows=0`, adapter log
  `event lua_loaded lua_version=Lua 5.5`, `event install_ok reload=0 gen=1
  records=140 native=44 aliases=58 skipped=112 duplicate_shadows=0
  globals=38`, and `event ready`; wait for the real shell base of 5 layers,
  usable `0,26,320,214`, 46 registered global shortcuts and
  `warn_global_shortcut_protocol=0`. Baseline must have no menu overlay. Use
  the verified existing mapping (`parse_key_token("SPACE") -> 57`,
  `MOD_SUPER = 1 << 6 = 64`): synthetic modifiers 64, keycode 57 press and
  release consumed, modifiers reset. The configured global binding
  (`SUPER + SPACE` -> `omarchy:menu.root`) must trigger the real shell's
  `GlobalShortcut.pressed`, opening its menu overlay without `qs ipc`
  summon/hide for opening; overlay must be layer 3 namespace length 12
  keyboard 1 geometry `0,0,320,240` above all base layers with changed
  output hash/pixels. Close through the focused exclusive menu layer with
  synthetic Escape keycode 1 when it works (record the observed path
  honestly, with `qs ipc shell hide` only as an explicitly labelled
  fallback), and require the exact 5-layer baseline and byte-exact output
  baseline hash. Then SIGKILL the presentation worker while bindings and
  global shortcuts are active: shell/Lua/Hypr adapter PIDs and accepted
  active connection identity stay stable, `bindings_mode=configured` and
  `global_shortcuts=46` persist across epoch recovery, the same chord opens
  the menu again after recovery, and closing returns the byte-exact baseline;
  shell log summary must keep `warn_global_shortcut_protocol=0` and no shell/
  Lua adapter errors. Reap all children (shell descendants, Lua adapter,
  Hypr adapter, session, workers).
- **Evidence.** `omarchy-court-1798497197` PASS **6 passed / 0 failed / 0
  ignored** (62.34 s, container peak 358,559,744 B, oom 0; new leaf
  `elapsed_ms=17965`): baseline 5 layers
  `2:1:2:order=0|1:1:4:order=1|0:1:6:order=2|3:1:8:order=3|2:1:9:order=4`,
  hash `0xa00175f971e8d64b`; open overlay `1:11` order 5 hash
  `0xda11c57e5b5866d2` (diff 76,749 px, `menu_open_ms=10`); close
  `synthetic_escape` baseline diff 0; worker epoch 1 pid 3043 -> epoch 2 pid
  4623 with shell 3098 / Hypr adapter 3044 / Lua adapter 3045 unchanged,
  accepted 38 / active id 1, bindings `140/44/58/38`, `global_shortcuts=46`,
  recovery hash baseline diff 0 (`recover_us=4426`, `recovery_wall_ms=11`);
  post-recovery overlay `1:12` order 6 hash `0xda11c57e5b5866d2` (diff 76,749
  px), close `synthetic_escape`, final hash `0xa00175f971e8d64b`. Focused
  `shell-1798497171` PASS 1/0 (10.94 s, peak 357,249,024 B, oom 0);
  `test-1798497270` 508 passed / 0 failed / 45 ignored (44 prior + new
  ignored court); `doctor-1798496977` PASS; `fmt-1798497194` PASS; final
  `fmt-1798497469` PASS after docs; `clippy-1798497486` PASS; budget/
  footprint NOT RUN (production `src/` and binaries unchanged; test/docs
  only).
- **Non-claims.** No second-press toggle while the exclusive menu layer holds
  keyboard focus (authority suppresses adapter bindings under layer keyboard
  focus; court closes via synthetic Escape and records the path); no general
  Hyprland dispatch/Lua, arbitrary commands, `hyprctl` or `ext-idle-notify-v1`;
  no physical GPU/DRM/input/seat/login; software-headless 320x240 only; no
  full Omarchy shell/desktop certification; full
  `behavior.global_shortcuts.workflow` certification remains OPEN.

## 62. Extended primitives campaign schedule with `boundary_shell_protocols` (D152; full 100,000 PASS)

> **D156 extension (§65):** the same five 20,000-recovery union remains
> exactly 100,000; `boundary_shell_protocols` now also exercises the D153
> toplevel `wl_surface.set_input_region` pointer-routing boundary and the D154
> bounded `ext-idle-notify-v1` v2 idle-notification boundary. D152 artifacts
> and historical non-claims below remain unchanged.
>
> **D163 rerun note:** the unchanged five-sub-court 100,000 schedule was
> re-run on current protocol v6 HEAD `ed15f7b` after D158/D159/D161/D162
> (four serial release shards `primitives-campaign-1798512787`,
> `-1798513146`, `-1798513507`, `-1798513865`, **100,000/100,000 PASS**);
> D156 artifacts remain historical. Details are in the D163 block in §65 and
> `docs/decisions.md` D163.

- **Scope / dependency boundary.** Test/docs-only revision of
  `tests/primitives_campaign.rs`, `tests/common/surface.rs` (reset stale
  focus-grab cleared count when a protocol id is reused for a new grab
  object) and `lab/run` help text; D152 docs. Test-only follow-up commit
  `8adee12` pumps the long-lived boundary xdg clients (`win_a`/`win_b`,
  1 ms/iteration) after the initial pre-fix shard 0 failure at boundary
  iteration 336 proved the fixture never drained configures (bounded 4 KiB
  wayland-backend outbound buffer kills a non-reading client); this changes
  no production behavior or assertion. No production `src/`, dependency or
  `Cargo.lock` change; test-only code has no production budget impact. The
  campaign remains `#[ignore]`, invoked only through
  `./lab/run primitives-campaign` with the existing `lab-hooks` release
  build and bounded-container rules (§46); the command/options do not change.
- **Revised schedule (union exactly 100,000; one worker SIGKILL/recovery per
  iteration):**

  | Sub-court | Recoveries | Focus |
  |---|---:|---|
  | `primitive_input` | 20,000 | Existing D136 input invariants/logic unchanged (target-bound pointer/key actions, rejects, paused-recovery delivery, layout bump, redaction). |
  | `primitive_capture` | 20,000 | Existing D136 capture invariants/logic unchanged (hierarchy memfd oracle, rejects/lock/hidden, recovering unavailable, leaks/FD/RSS). |
  | `primitive_clipboard` | 20,000 | Existing D136 clipboard invariants/logic unchanged (serial bounds, wrong conn/seat, focus grants, lock, recovery, redaction). |
  | `primitive_lock_hidden` | 20,000 | Existing D136 lock/hidden invariants/logic unchanged (engaging/locked cycles, kills, frames, unlock restore, stale rejects). |
  | `boundary_shell_protocols` | 20,000 | D146–D151 boundaries: foreign toplevel v3 handles/events/controls/closed; Hyprland mapping exact address/one-shot/closed/stale failed/wrong-client fail-closed; focus grab whitelist active/clear/inside/outside/motion/keyboard/destroy/replace/lock; global shortcuts registration+adapter global binding paired triggers/unknown/unrelated/duplicate/bounds/cleanup/recovery; layer input regions empty/add/subtract/clear/committed updates; occasional lock transition with grab clear, shortcut suppression, foreign refusal, kill while locked and connection-preserving restore. |

  Court ids remain 31–34; new court id is 35. Existing sub-court code and
  assertions are unchanged except counts, seed partition/header/receipt
  expectations. Seed is `SplitMix64(mix64(BASE_SEED ^ (court_id * const +
  global_index * const)))`. Sharding uses the implementation's contiguous
  range `[total*shard/shards, total*(shard+1)/shards)` over each court's
  ordered schedule (`PIKES_PRIMITIVES_SHARD`/`SHARDS` default 0/1).
  `PIKES_PRIMITIVES_MAX_SECONDS` still stops cleanly with an `INCOMPLETE`
  non-zero receipt; receipt filename remains
  `primitives-campaign-shard-<S>-of-<N>.json` with
  `campaign_total_recoveries=100000` and per-court latency/trend/counters.
  Receipt additionally includes `boundary_counters_total` summing every new
  `boundary_*` counter across courts; console lines remain bounded
  `PIKES-PRIMITIVES ...` plus the final campaign summary. Receipts do not
  include raw payloads/keycodes/coordinates/pixels.
- **New-court branch contract.** Deterministic periodic/global-index branches
  ensure every shard length ≥256 and the full union hit all branches: every
  16th index runs a temp WM window close-request/unmap-or-destroy `closed`
  plus stale closed-handle ignore and a lock transition; every 32nd runs a
  stopped-wlr-manager stale mapping `failed`, a cross-connection/foreign
  mapping injection rejected fail-closed, and a temporary `omarchy:absent`
  shortcut trigger with alternating destroy/disconnect cleanup; every 64th
  tries duplicate `omarchy:menu.root` (`already_taken` 0); every 256th
  registers 64 shortcuts then expects 65th capacity error 2; every 4th
  exercises cleared-default input region; every seeded iteration exercises
  focus-grab inside/outside/motion/keyboard and lock-free grab recovery plus
  seeded foreign title/app_id/focus/workspace/fullscreen/activate actions.
  All temporary clients are dropped and active connections/base ids/
  `accepted_connections` return to the long-lived set before each worker
  kill; long-lived client events are drained to avoid disconnects. Mapping
  closed/stale handles return `failed`; cross-client/foreign handle injection
  is rejected fail-closed with no address (Wayland object ids are
  connection-scoped; authority `same_client` rejection remains defensive).
- **Invariants / acceptance.** Every iteration performs exactly one real
  presentation-worker SIGKILL/recovery (non-lock: idle or paused restore;
  lock transition: idle kill while locked), verifies new epoch/running and
  unchanged base connection ids + expected accepted count, preserves
  authority window ids, foreign handle identity/counts/no churn, mapping
  addresses, layer keys/committed input region, grab active state (non-lock),
  shortcut registration, and lock phase. All existing zero-invariant totals
  (`forbidden_frames`, `reconnect_events`, `raw_leak_events`,
  `wrong_target_events`, `stale_completion_accepts`) remain 0; new positive
  check counters cover stale/duplicate/wrong-target/reconnect/leak/cleanup
  checks. FD bounds remain constant within ±4 and RSS span/growth within
  recorded per-court bounds after warmup. A shard `PASS` requires
  completed==expected and all zero invariants 0; the union of four shards
  over the five 20,000 sub-courts must be exactly 100,000 (20,000 per
  sub-court, 25,000 per shard).
- **Evidence / status.** Pre-fix failure (test fixture only, preserved):
  `primitives-campaign-1798498639` shard 0 failed at boundary iteration 336
  because long-lived xdg clients were never drained; fixed test-only in
  `8adee12` and re-verified `shell-1798499850` boundary 400/400 PASS,
  `shell-1798499871` focused compile PASS, `clippy-1798499875` PASS. Full
  run on `8adee12`, `./lab/run doctor` `doctor-1798499881` PASS, four serial
  release shards `./lab/run primitives-campaign --shards 4 --shard S
  --timeout 3600` all **PASS**: S0 `primitives-campaign-1798499885` (wall
  348,739 ms, container 356 s, peak 550,940,672 B, pids 29, oom_kill 0,
  timed_out=no, 6,532 frame checks), S1
  `primitives-campaign-1798500243` (347,466 ms, 348 s, 66,306,048 B, pids
  10, oom 0, 6,514 frames), S2 `primitives-campaign-1798500593` (348,892
  ms, 349 s, 66,875,392 B, pids 10, oom 0, 6,476 frames), S3
  `primitives-campaign-1798500944` (349,597 ms, 350 s, 65,921,024 B, pids
  10, oom 0, 6,563 frames). Each 25,000/25,000 (5,000/sub-court); union
  **100,000/100,000**, all receipts `status=PASS`, all zero invariants 0
  (forbidden frames/reconnect/raw leak/wrong target/stale completion); FD
  constant per court: input 18–18, capture 15–15, clipboard 18–18,
  lock_hidden 18–18, boundary 27–27; post-warmup RSS span/growth maxima
  (KiB) input 1,884/1,392, capture 1,136/792, clipboard 1,932/1,264,
  lock_hidden 1,128/736, boundary 952/664 over 128 samples/court/shard;
  every aggregate branch counter nonzero (see `docs/evidence.md` D152).
  Bounded smoke `primitives-campaign-1798498439` 1,000/1,000 PASS and
  part-1 `fmt-1798498419`/`clippy-1798498422`/
  `shell-1798498474`/`test-1798498478` remain historical; final
  `test-1798501326` **PASS 508 passed / 0 failed / 45 ignored**; final
  `./lab/run fmt` `fmt-1798501444` PASS after docs. Budget/footprint NOT
  RUN (test/docs only, production `src/` unchanged). See `docs/evidence.md`
  D152 and
  `docs/decisions.md` D152.
- **Non-claims.** Same headless software-worker/synthetic Wayland client/
  real authority path scope as §46; no physical GPU/DRM/KMS/scanout/input/
  seat/login, no real toolkit/browser, no nested parent-hidden placement, no
  accelerated/device-loss/authority-crash claim; paused-restore timings
  include harness hold. No new protocol version, general Hyprland dispatch/
  Lua, arbitrary commands, `hyprctl` or `ext-idle-notify-v1`; foreign
  toplevel v3 only; focus-grab/global-shortcut/lock branches are bounded
  authority subsets.

## 63. Bounded `ext-idle-notify-v1` (v2) authority support (D154)

- **Global and versions.** The authority advertises `ext_idle_notifier_v1`
  at version 2 using the pinned `wayland-protocols 0.32.8` staging server
  types (no new crate, XML copy or `Cargo.lock` package). Implemented
  requests are `destroy`, `get_idle_notification(timeout, seat)` and the v2
  `get_input_idle_notification(timeout, seat)`; `ext_idle_notification_v1`
  implements `destroy` and emits `idled`/`resumed`. Pikes does **not**
  advertise `zwp_idle_inhibit_manager_v1`, so no idle inhibitor can exist;
  both construction requests therefore have identical no-inhibitor semantics
  honestly (documented rather than pretending an inhibitor implementation).
- **Pure state machine.** `src/core/idle.rs` is pure deterministic state
  (`#![deny(unsafe_code)]`, no protocol handles, clocks, threads, descriptors
  or renderer access). A notification starts not idle with monotonic
  millisecond deadline `creation_ms + timeout_ms`; a zero timeout is valid
  and becomes idle on the next sync at the same timestamp. Genuine activity
  emits exactly one `resumed` for each idle record and restarts every
  active record's timeout from the activity timestamp. `sync(now_ms)` emits
  exactly one `idled` for each active record whose deadline elapsed, ordered
  by `(deadline_ms, id)`, and never emits a duplicate `idled` without an
  intervening `resumed` or `resumed` before `idled`. Removing a notification
  or a connection drops records without events.
- **Bounds.** At most 16 managers globally / 4 per connection and at most 64
  live notification records globally / 16 per connection (shared pure
  constants). Over-limit manager bind or notification creation fails closed
  with a protocol error on the manager (`0`, descriptive message) and adds
  no state. A manager `destroy` removes only the manager record:
  notification objects remain valid and continue emitting events. A
  notification `destroy` removes its record; client disconnect drops the
  connection's managers/notifications. All requests initialize their new
  object before posting an error so the connection fails cleanly.
- **Seat validation.** The request's `wl_seat` must be alive and bound to
  the requesting accepted connection (`seat_bindings`). Invalid or foreign
  seats fail closed with a manager protocol error and add no notification
  state; wire object scoping additionally rejects unknown/foreign/non-seat
  object ids before authority dispatch. Existing notifications belong to
  the single authority seat and stay valid while the client lives.
- **Activity definition.** Only genuine seat user input updates idle
  activity: the lab synthetic keyboard/pointer/modifier/button/axis hooks
  and valid normalized events from the trusted physical input source
  (`input.sock`). The authorized agent target-bound `input` control
  primitive, layout/WM/control operations, lock engagement/unlock
  transitions and input-source held-state release cleanup do not count as
  activity. Pointer motion counts; key/button press and release count. If
  pointer motion has no focused client surface it is still seat activity.
- **Event loop and timing.** `sync_idle()` runs once per event-loop iteration
  immediately before `flush_clients()`; it returns immediately when no
  notification objects exist, flushes at most the notification record bound
  (64) events per call and adds no threads, timer sources or busy polling.
  The earliest active deadline is folded into the existing `next_timeout()`
  poll budget so `idled` wakes the loop at the deadline; activity and
  creation are bounded work on existing input/control/display paths and do
  not block frame or input dispatch. Lock state neither clears nor pauses
  notifications: Omarchy's idle service drives its screensaver/lock cycle
  from `idled`, and lock-screen seat input is activity. Worker SIGKILL and
  replacement preserve notifications on the original client connection
  because the state is authority-owned.
- **Tests and real-shell evidence.** Default regression
  `tests/ext_idle_notify.rs` (9 real `wayland-client` tests: v2 discovery,
  `get_idle_notification` and `get_input_idle_notification`, zero timeout,
  timeout restart before deadline, resumed/re-arm, multiple timeouts order,
  manager destroy preserving notifications and notification destroy freeing
  slots, per-connection 16/global 64 bounds and disconnect cleanup,
  foreign-seat fail-closed isolation, lock timer preservation and lock-screen
  activity, worker SIGKILL recovery preserving state/connection, and agent
  target-bound input not resetting the seat idle timer) plus 7 pure
  `core::idle` unit tests. The real unmodified Omarchy shell court
  `unmodified_omarchy_shell_idle_monitor_tracks_idle_and_seat_activity`
  (`omarchy-court-1798503624`) copies the pinned default `shell.json` into
  the court private home with `idle.screensaver=1, idle.lock=0`, observes
  Quickshell `IdleMonitor` idle (`inIdleCycle=true`) through `qs ipc
  call -- idle status`, sends synthetic seat input and observes
  `idle:false`, then observes re-armed `idle:true`; all real-shell leaves
  count `warn_idle_notify=0`.
- **Non-claims.** Bounded notification semantics only; no
  `zwp_idle_inhibit_manager_v1` inhibitors, no presence sensor, no
  GPU/DRM/physical input or seat manager, no PAM/screensaver/lock process
  implementation in the authority, no claim that `omarchy-launch-screensaver`,
  `omarchy-system-lock` or `screensaver.py` work in the minimal image (these
  remain absent/not executed), no GUI screensaver or lock integration claim,
  no claim that shell `console.log` idle lines are visible under the court's
  `QT_LOGGING_RULES=*.debug=false` (structured `qs ipc idle status` is the
  observable truth), and no general Omarchy shell/desktop certification.
- **Reverse if:** an idle notification emits duplicate `idled`/`resumed` or
  `resumed` before `idled`; timeout 0 fails to idle promptly; activity before
  the deadline fails to restart; agent target-bound input or layout/control/
  lock transitions reset the timer; over-bound creation panics or grows
  state; manager destroy invalidates notifications; disconnect leaks records;
  lock state pauses/clears notifications; worker replacement resets state/
  connection; or the real unmodified shell logs the idle-notify unsupported
  warning.

## 64. Bounded external `hyprctl` CLI multi-call shim in `pikes-compat-hypr` (D155)

- **Multi-call mode.** `pikes-compat-hypr` remains the standalone std-only
  external adapter process (no authority linkage, no new crate/binary). When
  argv[0] basename is `hyprctl`, it runs bounded shim mode; otherwise the
  existing `.socket.sock`/`.socket2.sock` adapter server mode is unchanged.
  An installation would create a `hyprctl` symlink/alias to the same binary;
  the real-shell court creates a private temp bin symlink prepended to the
  shell's `PATH` and reaped with the test runtime directory. Pure parsing,
  formatting and sanitization live in `src/compat_adapter/hyprctl.rs`
  (std-only, no I/O/process/Lua/shell/unsafe, included via `#[path]`).
- **Supported closed subset.**

  | Invocation | Behavior |
  |---|---|
  | `hyprctl -j status\|monitors\|workspaces\|clients` (`-j` before or after, no extra args) | Forward the existing closed `.socket.sock` request (`j/status`, `j/monitors`, `j/workspaces`, `j/clients`) with the adapter's 2 s read/write timeout and 64 KiB response cap; write the adapter response bytes plus one CLI newline, exit 0. Non-JSON/error responses, socket/unavailable/timeout and env failures exit nonzero with sanitized bounded stderr and empty stdout. D191 adds the closed `-j activewindow\|activeworkspace` queries (§92). |
  | `hyprctl cursorpos` (`-j` optional before/after, exactly one command word) | D191 forwards plain `cursorpos`/`j/cursorpos`, validates strict signed `"{x}, {y}"` plain or JSON object response (no control chars, 64 KiB cap), writes response plus CLI newline, exit 0; malformed/rejected responses exit nonzero with bounded stderr and empty stdout (§92). |
  | `hyprctl dispatch <expr>` (exactly one arg, no `-j`) | Forward `dispatch <expr>` to the existing closed dispatch mapping and authority lock/validation semantics (`§54`). Exit 0 and print `ok` only when the adapter returns exact `ok`; adapter errors (`err locked`, `unsupported request`, `authority unavailable`, etc.) exit nonzero with bounded stderr and empty stdout. |
  | `hyprctl -j getoption NAME` (`-j` before/after) | Closed local policy options: `decoration:rounding` -> `{"option":"decoration:rounding","int":0}`; `general:gaps_out` -> `{"option":"general:gaps_out","int":0,"css":"0 0 0 0"}`; `animations:enabled` -> `{"option":"animations:enabled","int":0,"bool":false}`; `input:kb_layout` -> `{"option":"input:kb_layout","int":0,"str":"us"}`; `input:kb_variant` -> `{"option":"input:kb_variant","int":0,"str":""}`; `general:layout` -> `{"option":"general:layout","int":0,"str":"dwindle"}`. |
  | `hyprctl -j --batch "getoption A ; getoption B ; ..."` | Semicolon-separated `getoption NAME` commands only (max 8, closed option names). Output is exact JSON chunks separated by blank lines (`\n\n`) as Quickshell `Style.qml` splits on `trim().split(/\n\s*\n/)`. |
  | `hyprctl -j devices` | Deterministic stub-backed synthetic JSON: `{"pikesSynthetic":true,"mice":[],"keyboards":[{"address":"0x0000000000000001","name":"pikes-seat0","rules":"","model":"","layout":"us","variant":"","options":"","active_keymap":"English (US)","active_layout_index":0,"active_layout_name":"us","caps_lock":false,"num_lock":false,"main":true}],"tablets":[],"touch":[],"switches":[]}`. Reflects Pikes' single fixed static US keymap seat; no physical devices/layout switching. |

- **Explicit rejection / failure matrix.** `hyprctl hyprsunset temperature`,
  `hyprsunset temperature N`, `hyprsunset identity` and all `hyprsunset`
  forms exit nonzero with no stdout (bounded stderr) so the shell nightlight
  service sets its temperature to null honestly. `keyword`, `reload`,
  `setcursor`, `eval`, `binds`, `instances`, `layers`, plain `activeworkspace`/
  `activewindow`, `monitors all`, `switchxkblayout`, unknown
  option names, batch `j/getoption`/`devices`/`binds`, non-`-j`/plain-text
  queries, `-j dispatch`, missing/extra args, duplicate/unknown flags,
  control characters, non-ASCII args and oversize args all fail closed
  (D191 closes only `-j activewindow`/`-j activeworkspace` and `cursorpos`;
  see §92): nonzero exit, bounded sanitized stderr, empty stdout, no state
  change and no fabricated success.
- **Bounds and security.** Local commands need no environment. Socket-
  forwarded commands require non-empty absolute `XDG_RUNTIME_DIR` and
  `HYPRLAND_INSTANCE_SIGNATURE` matching the adapter's 1..=64
  `[A-Za-z0-9._-]`/not-`.`/`..` rules; `hypr`/signature directories and the
  socket path reject symlink/directory collisions; there is no `/tmp`
  fallback and no host Hyprland connection. Arguments are bounded to 16
  args, 2048 bytes each and 4096 bytes total, printable ASCII only; reads
  are capped at 64 KiB with the existing 2 s timeout; stderr is sanitized
  and bounded to 240 bytes; failures never write stdout. The shim spawns no
  processes, evaluates no Lua/shell, logs no raw titles/args and connects
  only to the validated runtime socket path.
- **Lock semantics.** Reads continue to answer while locked via the
  adapter; forwarded `dispatch` returns nonzero with adapter `err locked` and
  leaves authority state unchanged. The adapter remains the owner of
  envelope/epoch/signature/snapshot state and the authority remains the owner
  of lock/validation/commit state.
- **Tests and real-shell evidence.** `src/compat_adapter/hyprctl.rs` 7 pure
  unit tests; `tests/hypr_ipc_adapter.rs` new shim test plus lock-court
  extension (3 tests in file) cover batch/single getoption, devices shape,
  hyprsunset nonzero/no stdout, forwarded closed requests matching socket
  bytes, dispatch mapping/refusal/lock/authority-unavailable, env/socket/
  argument failures and argv[0] adapter mode. `tests/omarchy_court.rs`
  installs the private symlink for all real-shell leaves, strengthens the
  old `warn_hyprctl_missing > 0` check to `== 0` in all six leaves
  (`omarchy-court-1798504301` PASS 7/0; before `omarchy-court-1798503624` had
  4–7) and observes the shim's zero `general:gaps_out` changing the shell
  notification panel from `-79,0,399,240` to `-74,0,394,240` while all
  render/recovery/lock assertions pass. Default suite `test-1798504376`
  538 passed/0 failed/46 ignored; budget/footprint `budget-1798504428` PASS
  and `footprint-1798504459` `budget_verdict=yes`.
- **Non-claims.** No general `hyprctl`/Hyprland emulation, no drop-in shell/
  desktop certification; no mutating `keyword`/`reload`/`eval`/`output`/
  `switchxkblayout`/`hyprsunset` commands or layout switching; no physical
  input devices (synthetic `pikes-seat0` stub only); no host Hyprland or
  `/tmp` fallback; no Lua/shell/process spawn; no logging of raw titles/args;
  unsupported pinned script uses still fail closed. `devices` and `getoption`
  values are stub-backed representations of Pikes' fixed zero-gaps/
  zero-rounding/no-animations/fixed-static-US policy, not hardware probes.
- **Reverse if:** any supported shim command fabricates success or reports
  nonzero as exit 0, forwards arbitrary actions, mutates state while locked,
  accepts control/oversize args, falls back to `/tmp`/host Hyprland, hangs
  unbounded, logs raw args/titles, changes adapter server mode when argv0 is
  not `hyprctl`, or any real-shell leaf logs missing-`hyprctl` warnings again.

## 65. Extended boundary court for D153 toplevel input regions and D154 idle notifications (D156, schedule unchanged 100,000)

- **Scope / dependency boundary.** Test/docs-only extension of
  `tests/primitives_campaign.rs` plus test-only helpers on
  `tests/common/mod.rs::WmFixtureClient` (`set_input_region`,
  `clear_input_region`, `commit_surface_state` reusing the existing
  `wl_region`/compositor fixture pattern) and D156 docs. The five-sub-court
  union stays exactly **100,000** recoveries (20,000 per sub-court); only
  `boundary_shell_protocols` (court id 35) gains the D153 toplevel input-region
  and D154 `ext-idle-notify-v1` v2 boundaries. No production `src/`,
  dependency, `Cargo.lock`, lab image/manifest/lock or existing sub-court
  assertion change; historical D152 artifacts remain unchanged. The campaign
  remains `#[ignore]`, invoked through `./lab/run primitives-campaign`
  (release+`lab-hooks`, bounded container, one worker SIGKILL/recovery per
  iteration).
- **D153 toplevel `wl_surface.set_input_region` branch.** Every 8th global
  schedule index resolves the tiled toplevel under the existing exposed point
  `(250,100)` from the workspace key (`win_a` or `win_b`), sets that client's
  input region empty with a state-only `wl_surface.commit` (no new buffer),
  moves the synthetic pointer there and asserts `pointer_focus` leaves the
  target (`!= target_key`; no other surface/layer is assumed at the point) and
  `keyboard_focus` is unchanged. It then clears the region (whole-surface
  protocol default via state-only commit) and asserts focus returns to the
  target, moving the pointer back to the existing overlay point. Every 32nd
  index at offset 8 (`global_index % 32 == 8`, non-lock phase) holds the empty
  region across that iteration's presentation-worker SIGKILL/recovery, asserts
  the target is still click-through after recovery, then restores and asserts
  focus returns. Existing layer/focus-grab pointer assertions remain unchanged.
- **D154 `ext-idle-notify-v1` v2 branch.** One long-lived real
  `wayland-client` idle connection (seat + `ext_idle_notifier_v1` version 2)
  joins the court before the base connection-id snapshot and is counted in
  `expected_accepted`/base active ids. Every 32nd index at offset 24
  (`global_index % 32 == 24`, non-lock phase) creates one
  `ext_idle_notification_v1` with timeout 0 on that connection's seat,
  alternating `get_idle_notification` and v2 `get_input_idle_notification`,
  waits boundedly for exactly one `idled` and zero `resumed`. The worker is
  then SIGKILLed/recovered; before any seat input the branch asserts the
  notification object still exists with exactly `[Idled]` (no duplicate
  `idled`, no recovery-induced `resumed`). Genuine synthetic seat activity
  (existing `synthetic-pointer-move` path) then yields exactly one `resumed`,
  zero-timeout re-arms exactly one more `idled` with exact event sequence
  `[Idled, Resumed, Idled]` (no duplicate/spec-invalid events), then the
  notification is destroyed with a clean roundtrip. Idle client events are
  drained on every exercise to avoid outbound-buffer disconnects; all waits
  use the existing bounded `T`/poll helpers.
- **Counters / invariants.** `PrimitiveCounts` / `PrimitiveCourtStats`
  accumulation/merge and JSON/summary output add
  `boundary_toplevel_region_empty`, `boundary_toplevel_region_restored`,
  `boundary_toplevel_region_recovery`, `boundary_idle_created`,
  `boundary_idle_idled`, `boundary_idle_recovery`, `boundary_idle_resumed`,
  `boundary_idle_destroyed` and `boundary_idle_input_variant` (all included in
  the existing `boundary_counters_total` receipt aggregate via the counter
  macro). When a completed shard range includes a scheduled branch index, the
  court asserts the corresponding new counters are nonzero (skip only when the
  range has no such index or the shard stopped incomplete on `max_seconds`).
  Existing zero-invariant totals (`forbidden_frames`, `reconnect_events`,
  `raw_leak_events`, `wrong_target_events`, `stale_completion_accepts`) remain
  strictly 0 and unchanged.
- **Smoke evidence (fresh, bounded, serial).**
  `./lab/run primitives-campaign --shards 100 --shard 0 --timeout 300` ->
  `primitives-campaign-1798504959` **PASS 1,000/1,000** (200 per sub-court,
  remaining 0, `oom_kill=0`; total wall 13,803 ms, container peak
  617,381,888 B; boundary court wall 1,307 ms, detect µs
  414/1,032/1,121/1,164, recover µs 1,321/2,468/2,596/2,649,
  verify-after-detect µs 921/1,629/1,768/1,846, FD 28–28, RSS
  6,208–6,292 KiB span/growth 84/84 over 180 samples; new counters: toplevel
  region empty 25/restored 25/recovery 6, idle created 6/idled 6/recovery
  6/resumed 6/destroyed 6/input-variant 3; all zero invariants 0).
  `./lab/run test` -> `test-1798504988` **PASS 538 passed / 0 failed /
  46 ignored** (duration 72 s, peak 2,442,440,704 B, `oom_kill=0`);
  `./lab/run fmt` -> `fmt-1798504931` PASS (final `fmt-1798505086` PASS after
  the commit-prep check, post-docs `fmt-1798506620` PASS); `./lab/run clippy`
  -> `clippy-1798504949` PASS;
  `./lab/run doctor` -> `doctor-1798504926` PASS. Budget/footprint NOT RUN
  (test/docs-only; production `src/` unchanged and tests excluded from
  budgets).
- **Full 100,000-recovery run (fresh, bounded, serial, code tree `c49b808`).**
  Four serial release shards `./lab/run primitives-campaign --shards 4 --shard
  S --timeout 1200` (`S=0..3`) all **PASS**, each 25,000/25,000 (5,000 per
  sub-court, remaining 0, `oom_kill=0`, `timed_out=no`): S0
  `primitives-campaign-1798505102` (receipt wall 348,657 ms, container 349 s,
  peak 66,912,256 B, pids 10, frame checks 6,532), S1
  `primitives-campaign-1798505454` (348,391 ms, 349 s, 66,564,096 B, pids 10,
  6,514), S2 `primitives-campaign-1798505805` (353,644 ms, 354 s,
  65,736,704 B, pids 10, 6,476), S3 `primitives-campaign-1798506162`
  (351,441 ms, 351 s, 66,609,152 B, pids 10, 6,563); union
  **100,000/100,000** across five 20,000 sub-courts, all receipts `status=PASS`,
  total receipt wall 1,402,133 ms, 26,085 frame checks. Every shard has
  `forbidden_frames_total=0`, `reconnect_events_total=0`,
  `raw_leak_events_total=0`, `wrong_target_events_total=0`,
  `stale_completion_accepts_total=0`. Aggregate per-court counters remain
  nonzero for every branch (all existing D146–D152 aggregates unchanged plus
  new D156 aggregates): toplevel region empty 2,500 / restored 2,500 /
  recovery 625; idle created 625 / idled 625 / recovery 625 / resumed 625 /
  destroyed 625 / input-variant 313. Boundary court FD 28–28 and RSS
  span/growth ≤952/≤652 KiB per shard (the one extra constant FD over D152's
  27 is the long-lived idle client connection); other courts keep constant
  input 18–18, capture 15–15, clipboard 18–18, lock_hidden 18–18. Aggregate
  court walls: input 368,743 ms, capture 50,556 ms, clipboard 141,374 ms,
  lock_hidden 711,592 ms, boundary 129,858 ms. No failed shard and no
  reproducer required.
- **Non-claims.** Same headless software-worker/synthetic-Wayland-client/real
  authority path scope as §46/§62; no physical GPU/DRM/KMS/scanout/physical
  input/seat/login, no real toolkit/browser, no nested parent-hidden
  placement, no accelerated/device-loss/authority-crash claim; idle branch
  tests the bounded no-inhibitor v2 notification subset only (no
  `zwp_idle_inhibit_manager_v1`); paused-restore latencies include harness
  hold.
- **Reverse if:** the five-sub-court union diverges from 100,000, the D153
  toplevel region or D154 idle branches are skipped on a completed range that
  schedules them, toplevel empty region alters keyboard focus or fails to
  persist across worker replacement, idle notifications duplicate/misorder
  events across recovery or activity, idle connection identity changes, any
  zero-invariant counter becomes nonzero, or post-warmup FD/RSS growth becomes
  unbounded.
- **D163 full campaign rerun on protocol v6 tree (current full-pass
  artifacts).** Test/docs-only rerun of the unchanged five 20,000 sub-court
  union on current HEAD `ed15f7b` after D158 fail-closed input-region
  overflow, D159 protocol v6 signed hierarchy capture/input fields, D161
  authority helper consolidation and D162 CLI session discovery. No
  production/test source, dependency, `Cargo.lock`, lab image/manifest/lock or
  schedule change; D156 artifacts remain historical. Current campaign requests
  use protocol version 6 including optional `expected_hierarchy_generation`
  and signed i32 pointer coordinates; D158/D159 new boundaries remain covered
  by default `tests/input_region.rs` (10), `tests/capture_window.rs` (11) and
  `tests/agent_input.rs` (10). Fresh bounded lab: `doctor-1798512722` PASS;
  smoke `./lab/run primitives-campaign --shards 100 --shard 0 --timeout 300`
  -> `primitives-campaign-1798512732` **PASS 1,000/1,000** (wall 13,941 ms,
  container 23 s, peak 600,965,120 B, pids peak 29, oom_kill 0,
  timed_out=no, 266 frame checks). Four serial release shards
  `./lab/run primitives-campaign --shards 4 --shard S --timeout 1200`
  (`S=0..3`) all **PASS**, each 25,000/25,000 (5,000 per sub-court, remaining
  0, `oom_kill=0`, `timed_out=no`): S0 `primitives-campaign-1798512787`
  (receipt wall 355,541 ms, container 356 s, peak 66,682,880 B, pids peak
  10, 6,532 frame checks), S1 `primitives-campaign-1798513146` (357,804 ms,
  358 s, 66,985,984 B, pids 10, 6,514), S2 `primitives-campaign-1798513507`
  (354,544 ms, 355 s, 66,052,096 B, pids 10, 6,476), S3
  `primitives-campaign-1798513865` (355,929 ms, 356 s, 66,514,944 B, pids 10,
  6,563). Union **100,000/100,000**, total receipt wall 1,423,818 ms, 26,085
  frame checks; all zero invariants 0 (`forbidden_frames`, `reconnect_events`,
  `raw_leak_events`, `wrong_target_events`, `stale_completion_accepts`).
  Aggregate counters nonzero for every branch: toplevel region empty 2,500 /
  restored 2,500 / recovery 625; idle created 625 / idled 625 / recovery 625
  / resumed 625 / destroyed 625 / input-variant 313 (per-shard toplevel
  625/625/156–157, idle 156–157 each, input variant 78–79). FD constant per
  court: input 18–18, capture 15–15, clipboard 18–18, lock_hidden 18–18,
  boundary 28–28; post-warmup RSS span/growth maxima (KiB): input
  1,880/1,396, capture 1,144/800, clipboard 1,940/1,244, lock_hidden
  1,124/756, boundary 952/660 over 128 samples/court/shard. Aggregate court
  walls: input 373,249 ms, capture 51,794 ms, clipboard 145,212 ms,
  lock_hidden 720,579 ms, boundary 132,976 ms; boundary latency S0 detect
  417/1,066/1,147/1,425, recover 1,403/2,481/2,658/2,963, verify
  983/1,428/1,615/2,203; S3 detect 418/1,065/1,149/1,598, recover
  1,407/2,475/2,676/3,681, verify 986/1,425/1,656/3,280. No shard failed and
  no minimal reproducer was needed. Budget/footprint **NOT RUN** (test/docs
  only; production `src/`/binaries unchanged and tests excluded from budgets;
  D159/D161/D162 production ceilings remain current baseline). The launcher's
  `primitives-campaign` has no `--release` option (release default; `--release`
  rejected before launch), so release runs used the documented `--shards`
  form. Non-claims: same headless software-worker/synthetic-Wayland-client/
  real authority path as §46/§62; no physical GPU/DRM/KMS/scanout/input/seat/
  login, real toolkit/browser, nested parent-hidden placement, accelerated/
  device-loss/authority-crash or diagnostic/model claim; D158/D159 new
  boundaries remain default-test evidence, not new campaign schedule branches.
  See `docs/decisions.md` D163 and `docs/evidence.md` D163.

## 66. Client-side CLI help registry and static shell completions (D157)

- **Scope / boundary.** Binary-only `src/cli/help.rs` and
  `src/cli/completions.rs` are included by `src/main.rs` through `mod cli;`,
  never by `src/lib.rs`; they are excluded from trusted authority SLOC,
  measured by `CLIENT_PRESENTATION_SLOC_BUDGET`, and included in complete
  deployment SLOC/footprint. No authority library, hot path, worker, protocol,
  control-plane, canonical JSON or plain runtime output changes; no new
  crate/dependency/`Cargo.lock` package/lab image change. `src/control_cli.rs`
  is unchanged (1,243/1,260 SLOC). One early-intercept hook in `src/main.rs`
  (`cli::run_early(&command, &rest)`) runs before normal command dispatch and
  replaces the old `-h|--help|help` arm; non-help argument parsing and all
  existing `status`/`wait`/`watch`/`events`/control behaviors are unchanged.
- **Help contract.** `pikes --help`, `pikes -h` and `pikes help` print concise
  top-level help to stdout and exit 0 with empty stderr; `pikes help COMMAND`
  prints focused help for that registered command to stdout and exits 0;
  unknown `COMMAND` or extra arguments exit 1 with bounded, control-sanitized
  stderr and empty stdout; `pikes COMMAND --help` and `pikes COMMAND -h` print
  focused help to stdout and exit 0 for every registered command:
  `status`, `wait`, `watch`, `events`, `capabilities`, `inspect`, `validate`,
  `apply`, `rollback`, `capture`, `input`, `diagnose`, `ctl`, `session`,
  `session-supervisor`, `worker`, `omarchy-adapter`, `help`, `completions`.
  Help wins when mixed with other flags (`events --follow --help`,
  `status --help --json` yields plain help, not JSON). The focused text
  contains `usage: pikes <command>` plus that command's summary, options,
  subcommands and `-h, --help`; it is plain ASCII/UTF-8, bounded, has no ANSI
  and performs no environment/filesystem lookup. Commands with `--runtime-dir`
  include accurate notes: explicit/env/one-unambiguous-live-discovery for
  discovery commands (D162/§69), explicit-only for `session`/`omarchy-adapter`,
  and explicit-query-only for `capabilities`.
- **Completion contract.** `pikes completions <bash|zsh|fish>` writes a
  deterministic static script to stdout and exits 0 (empty stderr); missing,
  unknown or extra arguments exit 1 with clear bounded stderr and empty stdout.
  Bash defines `_pikes` and `complete -F _pikes pikes`; zsh starts with
  `#compdef pikes` using static `_arguments`/`compadd`; fish emits static
  `complete -c pikes ...` lines. Scripts complete the 19 top-level commands,
  per-command flags, closed values (inspect targets, wait conditions, input
  actions/buttons, color values, events flags, validate/apply action forms,
  ctl/session/worker values) and are rendered only from the shared registry
  with POSIX/Fish single-quote escaping helpers. They contain no environment or
  user data, timestamp, ANSI, external command calls, file writes or config
  autodetection, never execute completion logic, and are bounded below 64 KiB.
- **Tests and evidence.** `tests/cli_presentation.rs` five new tests cover
  top-level help (`--help`/`-h`/`help` and `--help --json`), every registered
  command via `help COMMAND`/`COMMAND --help`/`COMMAND -h`, unknown/extra help
  errors, deterministic shell-specific completion scripts with markers/content
  and no ANSI, and missing/unknown/extra completion argument errors. Pure unit
  tests (4 in `src/cli/help.rs`, 4 in `src/cli/completions.rs`) cover registry
  uniqueness/plainness, runtime-directory note, bounded/sanitized errors,
  deterministic bounded scripts, quote escaping and argument validation.
  `tests/architecture_budget.rs` requires both new client files. Fresh bounded
  lab validation: `doctor-1798507034` PASS; `fmt-1798507037` and
  `fmt-1798507121` PASS; `clippy-1798507049` PASS; feature clippy
  `shell-1798507127` PASS; focused integration `shell-1798507053` 20 passed/0
  failed; focused unit `shell-1798507059` 36 passed/0 failed; pre-revision
  architecture measurement `shell-1798507064` FAIL (client 3,116 > 2,360;
  deployment 51,829 > 51,600); pre-revision `footprint-1798507072`
  `budget_verdict=yes`; revised `budget-1798507096` PASS; full
  `test-1798507144` **551 passed / 0 failed / 46 ignored**; final
  `footprint-1798507195` `budget_verdict=yes`.
- **Budget / footprint (deliberate measured revisions).** Client presentation
  **3,116/3,250 SLOC** (help.rs 644 + completions.rs 208 + wait 856 + status 430
  + events 381 + mod 252 + style 206 + watch 139; ceiling 2,360 -> 3,250, 134
  headroom ~4.3%); authority **41,628/42,500 SLOC** in 48 files (unchanged
  ceiling; no authority hot-path change; main wiring net -1), `control_cli.rs`
  1,243/1,260 unchanged; deployment **51,829/52,900 SLOC** (authority 41,628 +
  renderer 1,936 + nested 1,214 + adapter 3,935 + client 3,116; ceiling 51,600
  -> 52,900, 1,071 headroom ~2.1%); authority binary unstripped
  **36,049,208/37,300,000 B**, stripped **4,192,168/4,220,000 B** (ceilings
  unchanged; 27,832 B ~0.66% headroom); deployment stripped **5,324,264/
  5,430,000 B** (ceiling 5,340,000 -> 5,430,000, 105,736 B ~2.0% headroom);
  Lua adapter 2,074,896/2,500,000 and 616,920/1,048,576 B, Hyprland adapter
  1,848,240/1,925,000 and 515,176/536,000 B unchanged; deps 64 normal/70 all/
  125 lock; ready RSS 4,720/6,144 KiB budget and baseline 4,624/6,144 KiB;
  idle CPU 0 ns/ctx 0; hook strings absent.
- **Non-claims.** D157 shipped no session discovery (D162 later adds bounded
  unambiguous client discovery, §69); no completion execution in an
  interactive shell, no dynamic completion functions/calls, no command
  execution, file writes, config autodetection, environment/user data or ANSI
  in scripts; static token hints only (not a full option parser); no canonical
  protocol/authority/worker/policy/control-plane/plain/JSON runtime behavior
  change; no new crates or dependencies; internal lab-only commands are not in
  the user-facing registry; no-argument/unknown-command `pikes` still prints
  usage on stderr and exits 2.
- **Reverse if:** any registered help invocation exits nonzero, writes stderr,
  emits ANSI or returns JSON; unknown help exits 0; help/completion metadata
  drifts from actual syntax or omits the runtime-directory discovery note;
  completion scripts become non-deterministic, write files, call external
  commands, embed environment/time data or ANSI, or mishandle shell arguments;
  `control_cli` exceeds budget or non-help CLI behavior/error tests change.

## 67. Fail-closed bounded `wl_surface` input-region overflow (D158)

- **Scope / boundary.** Extends the D147/D153 bounded input-region subset;
  no new protocol, global, crate, dependency, `Cargo.lock` package or lab
  image/manifest change. Pure `src/core/input.rs` gains explicit overflow
  state on `SurfaceInputRegion`; `src/session/wayland.rs` replaces the
  `delegate_dispatch!` wl_region delegation with a custom
  `Dispatch<wl_region::WlRegion, RegionUserData, SessionState>`; `committed_input_region`
  in `src/session/surface.rs` converts the committed attributes through
  `SurfaceInputRegion::from_rects`. Keyboard focus, stacking, lock surfaces,
  popup-grab capture and interface support stay unchanged.
- **Pure overflow semantics.** Non-positive width/height rectangles are
  protocol no-ops and are skipped without counting toward
  `MAX_INPUT_REGION_RECTS=64`. Up to 64 positive ordered Add/Subtract rectangles
  evaluate exactly as before. If construction encounters a 65th positive
  rectangle, it returns an overflowed region with no retained rectangles
  (`is_overflow() == true`, `rects()` empty, `is_empty()` true) whose
  `contains_local`/`region_hit` is false everywhere (fail-closed click-through);
  `SurfaceInputRegion::overflow()` constructs the same state explicitly. This
  supersedes the D147/D153 behavior of ignoring rectangles beyond the cap,
  specifically so a 65th subtract can never be dropped into an over-inclusive
  clickable region. `None` remains the whole surface; `Some(empty)` and overflow
  are click-through.
- **Early per-region cap and error surfacing.** The custom dispatch skips
  non-positive Add/Subtract requests locally so they never accumulate in
  Smithay. For positive ops it inspects
  `get_region_attributes(region).rects.len()` (bounded <=65): at 64 stored
  rectangles it sets the static sanitized status error
  `input region overflow: fail-closed` via `set_last_error` (visible as
  `last_worker_error`) and forwards that one op so Smithay stores 65; above 65
  stored rectangles it ignores the new op, bounding each region at 65
  rectangles with at most 65-rect scans. All other requests (including
  Destroy) and all forwarded ops delegate to
  `<CompositorState as Dispatch<wl_region::WlRegion, RegionUserData,
  SessionState>>::request`, preserving Smithay behavior including
  `client_scale` conversion. No protocol error or disconnect is sent and no
  journal entries are added; repeated ops on an overflowed region stay bounded
  and do not spam the error. `committed_input_region` then yields the overflow
  fail-closed region for the committed surface.
- **Tests and evidence.** Pure `src/core/input.rs` tests cover exact behavior
  through 64, 65 adds overflow, 64 adds + subtract-as-65th overflow (no
  truncated accept), exact subtracts within the bound, non-positive ops beyond
  the cap not overflowing, and overflow rejecting all points. Default
  `tests/input_region.rs` has 10 real Wayland SHM client tests (2 D147 + 5 D153
  + 3 D158): 64 adds + 65th subtract fails closed click-through with
  `last_worker_error` containing `input region overflow`, no client click
  delivery, no disconnect, and recovery via a valid region or clear; 64 adds +
  150 non-positive ops stay exact without overflow; 65 adds and 140 positive
  ops stay bounded fail-closed without panic/disconnect. `tests/agent_input.rs`
  adds 1 target-bound regression where an authorized `pointer_click` on an
  overflowed window returns `no_target` with no client button event and a valid
  region restores delivery. Fresh bounded-lab validation:
  `doctor-1798509009` PASS; `fmt-1798509013` PASS; `clippy-1798509019` PASS;
  feature clippy `shell-1798509059` PASS; focused pure
  `shell-1798509039` 13 passed/0 failed; focused integration
  `shell-1798509046` 10 passed/0 failed; focused agent regression
  `shell-1798509054` 1 passed/0 failed; full `test-1798509079` **556 passed /
  0 failed / 46 ignored**; `budget-1798509162` PASS; `footprint-1798509221`
  `budget_verdict=yes`; `real-apps-court-1798509224` PASS 2/0;
  `omarchy-court-1798509232` FAIL 5/2 on existing strict
  `accepted_connections` equality after recovery (layer-IPC 6 expected/got 8;
  ToplevelManager 52 expected/got 54), isolated rerun `shell-1798509353` PASS
  1/0 and full rerun `omarchy-court-1798509371` PASS 7/0. Browser court NOT
  RUN.
- **Budget / footprint.** Authority **41,676/42,500 SLOC** (+48; 48 files),
  `src/session/mod.rs` raw **6,816/6,830** unchanged; deployment
  **51,877/52,900 SLOC**; authority unstripped **36,109,552/37,300,000 B** and
  stripped **4,199,848/4,220,000 B**; combined deployment stripped
  **5,331,944/5,430,000 B**; all ceilings unchanged with no measured revision.
- **Non-claims.** No arbitrary-size input regions; more than 64 valid ordered
  ops fail closed click-through rather than approximating; no new protocol/
  crate/lab change; no change to keyboard focus, stacking, lock, popup-grab
  capture, pointer constraints, cursor shape or touch; no client disconnect or
  protocol error; overflow applies per `wl_region` object (including opaque
  region objects) with the static status message; no physical GPU/DRM/input/
  seat/login, real toolkit/browser or full-shell dependency change claim. The
  two initial omarchy-court failures are pre-existing transient shell
  connection-count assertions in tests untouched by D158; both passing reruns
  are recorded and no connection-acceptance code changed.
- **Reverse if:** >64 positive ops ever produces a hit (truncated or empty
  region reports `is_overflow() == false`, non-empty `rects()`, or
  `contains_local` true); a 65th subtract leaves an over-inclusive region;
  overflow status is missing or a client is disconnected/protocol-errored for
  bounded ops; non-positive ops count/overflow; a `wl_region` accumulates more
  than 65 rectangles; real clients/shell regress; or budgets are exceeded.

## 68. Signed hierarchy-aware capture bounds, hierarchy generation and signed target-bound input (D159)

- **Scope / boundary.** Reviewer P0 correction to the explicit `capture`
  (§42) and target-bound `input` (§43) agent primitives: capture bounds now
  encompass the complete mapped authorized hierarchy instead of the parent
  window geometry, capture/input expose a deterministic
  `hierarchy_generation` precondition/error (geometry-only as of D159;
  **superseded in part by §74/D168**, which also fingerprints committed input
  routing), and input accepts signed
  window-relative coordinates validated against the same hierarchy bounds.
  `CONTROL_PROTOCOL_VERSION` moves 5 -> 6. No new crate, dependency,
  `Cargo.lock` package, UI protocol/global or lab image/manifest/lock change.
  `src/core/**` stays pure/unsafe-free; `src/main.rs` control dispatch is
  unchanged except the synced usage text; client presentation (`src/cli/**`)
  remains free of `unsafe` and authority hot-path logic.
- **Capture bounds contract.** One `CaptureHierarchy { layers, origin_x,
  origin_y, width, height, hierarchy_generation }` is produced by the shared
  `capture_hierarchy_layers`/`placed_node`/`placed_layer`/`push_*` machinery
  (no second scene graph). Every raw hierarchy layer's visible rect is its
  placed `(x, y, tile_width, tile_height)` intersected with its existing
  `clip` when non-NONE; subsurfaces stay parent-clipped, popups inherit parent
  clip but are not clipped to parent window geometry, and empty intersections
  are skipped. Bounds are the union in checked i64 arithmetic:
  `origin_x = min_x - placed.x`, `origin_y = min_y - placed.y` (signed i32,
  <= 0 when popups extend left/up), `width = max_x - min_x`,
  `height = max_y - min_y`. Image pixel `(u,v)` corresponds to window-relative
  `(origin_x + u, origin_y + v)`; root content origin maps to pixel
  `(-origin_x, -origin_y)`. Layers are shifted by `min_x/min_y` for worker
  materialization (root-only hierarchies keep origin `0,0` and identical
  bounds/pixels). Oversize/unrepresentable spans saturate to a >
  `capture_geometry_fits` value and reject `capture_too_large` (never panic or
  `window_gone` for merely-large); worker capture request/layers remain
  geometry-only with shifted coordinates and no worker code change. Unrelated
  toplevels, layer-shell panels and lock surfaces remain excluded.
- **Capture response/error fields.** `CAPTURE_SCHEMA` adds after
  `width`/`height`: `origin_x` (i64), `origin_y` (i64), `hierarchy_generation`
  (u64); `capture_success_json` and human CLI output emit them.
  `ERROR_SCHEMA` adds optional `expected_hierarchy_generation` and
  `current_hierarchy_generation`; `capture` and `input` accept optional
  `expected_hierarchy_generation`, and mismatch returns closed
  `stale_hierarchy_generation` with expected/current stamps where applicable,
  without changing state. Existing `expected_layout_generation` and
  `geometry_generation == layout_generation` semantics are preserved
  (`geometry_generation` is not redefined).
- **Hierarchy generation.** Deterministic nonzero FNV-1a64 over signed bounds
  origin/size and ordered layer membership/geometry: surface connection+surface
  identity, image-local x/y, tile width/height, source `src_x`/`src_y`, source
  dimensions and clip (with explicit NONE marker). D168/§74 extends each layer
  with its committed input-region presence/overflow/ordered rectangles. It excludes content
  generations, snapshots, worker epoch/recovery and whole-window desktop
  placement; it changes on popup map/unmap/reposition, subsurface move/size,
  root content-geometry/resize/layout geometry changes or surface identity
  replacement. `capture` and `input` responses expose the same value at
  request/dispatch for the same committed hierarchy.
- **Signed input contract.** `InputAction` pointer `x`/`y` are signed `i32`
  (JSON signed integer, `|coord| <= MAX_SURFACE_DIM`; CLI `parse_coord` accepts
  signed integers with the same bound). Dispatch validates
  `x in [origin_x, origin_x+width)` and `y in [origin_y, origin_y+height)`
  against the same `capture_hierarchy_layers` signed bounds, maps to output
  `(placed.x + x, placed.y + y)` with checked arithmetic and `MAX_POINTER_COORD`
  bounds, then keeps existing read-only hit-test/root/layer/occlusion/popup-grab
  semantics. A click at negative window-relative coordinates on a popup
  extending left/up routes to the popup with popup-local coordinates; points
  outside hierarchy bounds reject `invalid_target`; unrelated windows/layers
  still reject `no_target`. Keyboard behavior is unchanged. `INPUT_SCHEMA` and
  `input_success` add `hierarchy_generation`; `content_generation` and
  `geometry_generation` remain. Lock rejection (`locked`) for capture and
  injection is unchanged.
- **CLI corrections.** Input help and usage now state the accurate default
  `left=272` (not middle), document signed window-relative coordinates and
  `--if-hierarchy-gen G`; `--button` keeps left=272/right=273/middle=274 and
  adds closed evdev aliases side=275, extra=276, forward=277, back=278,
  task=279 with matching help/completions/tests. Capture/input help,
  completions and JSON request rendering include `--if-hierarchy-gen`.
- **Tests.** Default `tests/capture_window.rs` adds
  `capture_popup_outside_parent_signed_bounds_generation_lock_and_recovery`
  (left/up + right/down popups, exact 160x115 and repositioned 170x125 PPM
  oracles with popup pixels outside old parent bounds and root shifted by
  `-origin`, unrelated floating window/panel exclusion, content-only commit
  keeps hierarchy generation, popup reposition/destroy changes it and bounds,
  stale hierarchy error/current success, overflow popup `capture_too_large`,
  lock rejection, worker SIGKILL recovery preserves signed geometry/capture)
  and updates existing tests for new response fields while keeping exact pixel
  oracles (11 default tests). Default `tests/agent_input.rs` adds
  `agent_input_popup_outside_parent_signed_target_and_hierarchy_generation`
  (negative signed popup click gives popup-local `(5,3)`/`(6,3)`/`(10,10)`,
  content-only animation preserves generation and expected input, popup
  reposition rejects old/accepts new expected hierarchy, outside-hierarchy
  `invalid_target`, top-layer occlusion `no_target` then restore, lock rejects
  both injection and capture, worker recovery preserves generation/delivery)
  plus CLI `--if-hierarchy-gen`, signed coordinate, fixed default-left and
  symbolic button alias checks (10 default tests). Courts
  `capture-court`/`agent-input-court` print `protocol_version=6`; campaign
  request versions/fields are current 6 (schedule unchanged 100,000, not run).
- **Validation (fresh bounded lab, serial).** `doctor-1798510069` PASS;
  `fmt-1798510911` PASS; `clippy-1798510627` PASS; feature clippy
  `shell-1798510843` PASS; focused pure `core::control::tests`
  `shell-1798510919` 6/0; focused `capture_window` `shell-1798510927` 11/0;
  focused `agent_input` `shell-1798510932` 10/0; full `test-1798510727`
  **558 passed / 0 failed / 46 ignored** (41 s, peak 433,238,016 B, oom 0);
  `capture-court-1798510939` PASS 1/0; `agent-input-court-1798510943` PASS
  1/0; `real-apps-court-1798510866` PASS 2/0; `browser-court-1798510875` PASS
  1/0 (Chromium 10/10); `budget-1798510772` PASS; `footprint-1798510837`
  `budget_verdict=yes`.
- **Budget / footprint.** Authority **42,020/42,500 SLOC** in 48 files (+344),
  `src/session/mod.rs` raw **6,816/6,830** unchanged, focused measured
  revisions: `control.rs` 3,063/3,120 (was 3,060), `control_presentation.rs`
  479/500 (was 475), `control_cli.rs` 1,273/1,300 (was 1,260),
  `control_plane.rs` 2,037/2,050; renderer 1,936/1,980, nested presenter
  1,214/1,225, adapter Rust 3,935/4,030, Lua shim 777/800, client presentation
  3,126/3,250; deployment **52,231/52,900 SLOC**. Authority unstripped
  **36,160,080/37,300,000 B**, stripped **4,215,368/4,220,000 B** (4,632 B
  ~0.11% headroom); Lua adapter 2,074,896/2,500,000 and 616,920/1,048,576 B,
  Hyprland adapter 1,848,240/1,925,000 and 515,176/536,000 B unchanged;
  deployment stripped **5,347,464/5,430,000 B** (82,536 B ~1.5% headroom);
  deps 64 normal / 70 all / 125 lock; ready RSS 4,664/6,144 KiB, baseline
  4,912/6,144 KiB, idle CPU 0 ns/ctx 0. Focused ceiling revisions are
  deliberate measured revisions documented with rationale in
  `lab/budgets.env`, `docs/decisions.md` D159 and
  `docs/architecture-budget.md` D159; no code moved or excluded.
- **Non-claims.** No arbitrary/multi-output capture, GPU/DRM physical
  presentation, full Omarchy/Hyprland shell compatibility, new protocol/global,
  new dependency, synthetic general input stream/text/IME/drag, popup-relative
  capture coordinate re-origin beyond signed window-relative bounds, or
  real-hardware/physical-input claim; campaign schedule unchanged and not run.
- **Reverse if:** capture clips a mapped popup/subsurface outside parent
  geometry, includes unrelated windows/panels/lock surfaces, or returns signed
  origin/bounds that do not match the exact PPM oracle; hierarchy generation
  changes on content-only commits/snapshot/worker recovery/desktop placement or
  stays unchanged across popup/subsurface/root geometry changes or surface
  replacement; stale expected hierarchy is accepted or current rejected;
  signed negative popup coordinates reject/redirect instead of delivering
  popup-local input; out-of-hierarchy coordinates are accepted; lock allows
  capture/injection; or any budget/footprint ceiling is exceeded.

## 69. Bounded unambiguous client session discovery (D162)

- **Scope / boundary.** Binary-only `src/cli/session.rs` plus client CLI
  wiring/help/usage; it is included by `src/main.rs` via `mod cli;`, never by
  `src/lib.rs`, and contains neither the designated unsafe token nor more than
  one trailing inline test block. No authority library, hot path, control
  protocol, canonical JSON/plain runtime output, session producer or worker
  behavior changes; no new crate/dependency/`Cargo.lock` package or lab
  image/manifest/lock change. `src/control_cli.rs` changes only two resolver
  call sites; `src/main.rs` changes diagnose/ctl runtime resolution and usage
  text. `capabilities` without `--runtime-dir` keeps its local canonical-
  definitions output; `diagnose --schema` stays valid without runtime; the
  `session`, `session-supervisor`, `worker` and `omarchy-adapter` commands keep
  their existing explicit runtime behavior. A launcher or user places sessions
  under `$XDG_RUNTIME_DIR/pikes/<id>` or passes an explicit path/environment
  variable; discovery never creates/registers sessions.
- **Resolution order.** (1) Explicit `--runtime-dir DIR` always wins with
  existing duplicate/invalid semantics and without discovery privacy checks.
  (2) Else `PIKES_RUNTIME_DIR` must be a non-empty absolute path; invalid
  (empty/relative) values are rejected clearly without silent fallback, and
  valid values are used directly (no discovery-root privacy/liveness checks).
  (3) Else `XDG_RUNTIME_DIR` must be set to a non-empty absolute path; invalid/
  unset values return an explicit error instructing to pass `--runtime-dir DIR`
  or set `PIKES_RUNTIME_DIR`. Discovery scans only immediate children of
  `$XDG_RUNTIME_DIR/pikes/`, bounded to at most 64 entries with no recursion;
  a missing, inaccessible, symlink or non-directory root is treated as zero
  candidates with a clear error (no fallback guessing), and entry overflow
  fails closed. Each candidate must be a real non-symlink directory owned by
  the current effective UID with private mode (`mode & 0o077 == 0`) containing
  `ctl.sock` as a real non-symlink Unix socket. Liveness uses a bounded
  non-blocking Unix-socket connect with bounded `poll` under a 250 ms total
  discovery deadline; only live sockets count and no response/title data is
  parsed or printed. Exactly one live candidate is returned. Zero live
  candidates return `no live Pikes session found under
  $XDG_RUNTIME_DIR/pikes; --runtime-dir DIR required: pass --runtime-dir DIR or
  set PIKES_RUNTIME_DIR` (exit 1, no stdout). More than one returns a clear
  error containing the live count and requiring explicit `--runtime-dir DIR`
  or `PIKES_RUNTIME_DIR` (never guesses).
- **Applied commands.** `status`, `wait`, `watch`, `events` (both client
  presentation and control fallback), `inspect`, `validate`, `apply`,
  `rollback`, `capture`, `input`, `diagnose` and `ctl` use the resolver when
  `--runtime-dir` is omitted; explicit paths are unchanged. Help/completions
  accurately document discovery for those commands, explicit-only selection
  for `session`/`omarchy-adapter`, and explicit-only behavior for
  `capabilities` authority queries; completions remain static/deterministic.
- **Tests and evidence.** `src/cli/session.rs` has seven unit tests with real
  temp directories and `UnixListener` sockets covering explicit/env
  precedence/validation, missing/empty/zero roots, single live private
  candidate selection, multiple live ambiguity/no selection,
  stale/regular-file/wrong-mode/non-socket/symlink/wrong-owner/nested candidates
  ignored, >64-entry bound and invalid XDG/env errors. `tests/cli_presentation.rs`
  adds three default integration tests covering live session discovery via
  `PIKES_RUNTIME_DIR` (plain/JSON parity, invalid env), live mock discovery
  under `$XDG_RUNTIME_DIR/pikes` (single live private candidate with decoys,
  zero candidates, unset XDG, two live ambiguity with no stdout), explicit
  override over invalid env/ambiguous discovery, and `ctl`/`diagnose`/`watch`
  env discovery with `diagnose --schema` unaffected. Fresh bounded lab:
  `test-1798512459` 568 passed/0 failed/46 ignored; `budget-1798512507` PASS;
  `footprint-1798512522` `budget_verdict=yes`; see D162 and `docs/evidence.md`.
- **Budget / footprint.** Client presentation **3,248/3,250 SLOC** (2 SLOC
  headroom; no client revision), authority **41,874/42,500 SLOC** in 48 files,
  `control_cli.rs` 1,267/1,300, deployment **52,207/52,900 SLOC**; authority
  unstripped 36,209,976/37,300,000 B; stripped 4,223,080 B with deliberate
  measured ceiling revision `BINARY_STRIPPED_BYTES_BUDGET` 4,220,000 ->
  4,300,000 B (76,920 B ~1.8% headroom); deployment stripped 5,355,176/
  5,430,000 B; adapter binaries unchanged; deps 64/70/125; ready RSS 4,788/
  6,144 KiB, baseline 4,920/6,144 KiB, idle CPU 0 ns/ctx 0.
- **Non-claims / reverse-if.** No discovery/registration in session
  producers, no recursive/network/process/PID/title discovery, no heuristic
  selection or guessing, no canonical protocol/JSON/authority/worker/
  presentation/lock/input/recovery change, no physical/GPU/seat/login/full-
  shell claim. Reverse if discovery selects an invalid/stale/non-private/
  non-symlink-safe/wrong-owner candidate, exceeds the bounded immediate-child
  scan, guesses among multiple live sessions, silently falls back on invalid
  env/XDG values, loses explicit/env precedence, applies discovery checks to
  explicit paths, breaks `capabilities` local mode or `diagnose --schema`, or
  exceeds any budget/footprint ceiling.

## 70. Capture results withdrawn at lock engagement (D164)

- **Invariant.** Once lock engagement takes effect (`Engaging`, takeover
  engagement or `Lost`), no capture result admitted before it may be released:
  a completed worker result already queued in `capture_done` or already
  prepared on a waiting control connection must be withdrawn, including when
  its descriptor was not yet sent. Withdrawn results become explicit
  `capture_unavailable` with freshness `unavailable` and never deliver pixels,
  a descriptor, `fresh_worker` or `image_hash`, including after unlock.
- **Implementation.** `capture_fail_on_lock` runs at `begin_session_lock`,
  `begin_takeover_lock` and `handle_lock_owner_lost`. It fails pending captures,
  scrubs completed successes in `capture_done` (drops fd, replaces response),
  scrubs prepared unsent capture responses on control connections
  (`responded && response_fd.is_some() && !fd_sent`), and journals exactly one
  `unavailable` outcome with the window dimensions. Success journaling is
  withheld until actual release (`CaptureDone.pending_journal` ->
  `ControlConnection.capture_pending_journal`); only a delivered response with
  `fd_sent` records `fresh_worker`, otherwise `unavailable`.
  `deliver_capture_result` re-checks `core.lock_active()` and `lock_phase` as
  defense in depth. Existing capture success/error wire schema and protocol
  version 6 are unchanged.
- **Deterministic tests.** `src/session/capture.rs`:
  `lock_transition_withdraws_completed_capture_before_delivery`,
  `lock_transition_scrubs_prepared_capture_response_before_fd_send`,
  `locked_service_control_refuses_capture_done_without_prior_scrub`. Each
  receives on a real socketpair and asserts zero SCM_RIGHTS descriptors, error
  `capture_unavailable`, freshness `unavailable`, no `fresh_worker`/`image_hash`,
  and journal outcome `unavailable`. Existing
  `capture_pending_lock_engagement_fails_closed_without_pixels` remains green.
- **Evidence (fresh):** `test-1798517747` 571 passed/0 failed/46 ignored;
  `capture-court-1798517663` PASS; `lock-court-1798517872` 4/0 PASS;
  `budget-1798517790` PASS; `footprint-1798517845` `budget_verdict=yes`;
  authority production 41,942/42,500 SLOC; `src/session/mod.rs` raw
  6,811/6,830; stripped 4,227,920/4,300,000 B; deployment 5,360,016/
  5,430,000 B. See `docs/decisions.md` D164 and `docs/evidence.md` D164.

## 71. Lossless 64-bit JSON encoding in the native protocol (D165, v7)

- **Invariant.** No native protocol JSON field can lose 64-bit precision for an
  IEEE-754 double consumer or arbitrary-precision consumer. Token fields
  (`window_id`, `moved_window_id`, `snapshot_id`, `generation`,
  `*_generation` including authority/layout/scene/acked/content/geometry/layer/
  hierarchy/bindings/lock-required, `epoch`/`worker_epoch`/`output_epoch`/
  `fallback_epoch`/`recovery_last_event_epoch`, `txn`/`new_txn`/`target_txn`/
  `rolled_back_txn`, `seq`/`capture_seq`/`input_seq`/`since`/`oldest_sequence`/
  `newest_sequence`/`presentation_seq`/`journal_last_seq`/
  `recovery_last_event_seq`, timestamps and event `a`/`b`/`c`/`d`) are always
  canonical decimal strings. All other `u64`/`i64` fields remain JSON numbers
  within `[-(2^53-1), 2^53-1]` and become canonical decimal strings outside it.
- **Parsing/rendering.** `JsonValue::as_u64`/`as_i64` and request parsing accept
  JSON numbers and canonical decimal strings, rejecting leading zeros, `+`,
  `-0` and overflow; `render_request_json` emits the lossless form;
  `pikes status --json`/`pikes wait --json` use the same helper. Bounded
  dimensions, limits, counts and coordinates remain safe numbers. Protocol
  version is 7; schema kinds remain `u64`/`i64` documented as lossless under
  this rule (renaming kinds exceeded the 30 KiB capabilities bound).
- **Tests/evidence (fresh):** `test-1798518917` 574 passed/0 failed/46 ignored;
  `capture-court-1798519054` PASS (`protocol_version=7`);
  `agent-input-court-1798519057` PASS; `control-plane-court-1798519058` 4/0;
  `budget-1798518995` PASS; `footprint-1798519050` `budget_verdict=yes`.
  Includes max-value Rust round-trips, hostile decimal rejection, JS double
  boundary simulation, live protocol v7 string verification and status JSON
  max-value coverage. Node.js/Python runtime consumers are SKIP (absent in the
  pinned image; Python prohibited). See `docs/decisions.md` D165,
  `docs/evidence.md` D165 and `docs/control-plane.md`.

## 72. Automatic secure `pikes session` namespace creation (D166)

- **Contract.** `pikes session` with no explicit `--runtime-dir` resolves:
  explicit `--runtime-dir DIR` (unchanged) > `PIKES_RUNTIME_DIR` (non-empty
  absolute, used directly/user-managed) > a new unique private 0700 namespace
  `$XDG_RUNTIME_DIR/pikes/l-<12hex>` created via `supervisor::create_auto_session_runtime_dir`
  using the supervisor's atomic per-launch namespace helper. Both
  `XDG_RUNTIME_DIR` and the `pikes` root must be real non-symlink 0700
  directories owned by the current euid (root created 0700 if absent);
  namespace creation occurs only after option validation; the auto path is
  reported once on stderr and removed on `run_session` return; explicit/env
  paths are never removed. `pikes status`/`inspect`/`watch` discover the single
  auto-created session unambiguously; concurrent sessions remain unique and
  discovery rejects ambiguity.
- **Evidence:** `tests/session_auto.rs` 4/0; `test-1798519659` 580/0/46;
  `session-fallback-court-1798519721` 13/0; `budget-1798519703` PASS;
  `footprint-1798519712` `budget_verdict=yes`. Authority 42,081/42,500 SLOC;
  client presentation 3,271/3,300 (deliberate revision 3,250 -> 3,300);
  stripped 4,239,896/4,300,000 B; deployment 5,371,992/5,430,000 B. See
  `docs/decisions.md` D166 and `docs/evidence.md` D166/D167.

## 73. Discovery uncertainty is fail-closed (D167)

- **Contract.** Discovery treats only clear `ECONNREFUSED`/`ENOENT` connect
  results as absence. Poll timeout, interrupted poll, socket-creation failure,
  any other connect error (`EACCES`/transient/unknown) and non-refusal
  `socket_error` results are uncertainty and return a clear error requiring
  explicit `--runtime-dir`/`PIKES_RUNTIME_DIR`; uncertainty never allows another
  live candidate to be selected as unique. Explicit/env precedence unchanged.
- **Tests/evidence:** `uncertain_candidate_blocks_unique_selection` (injected
  timeout/transient + expired deadline), and
  `unconnectable_session_is_uncertain_and_never_makes_another_session_look_unique`
  (real live candidate plus real unconnectable `ctl.sock` mode 000); both green
  in `test-1798519659`. See `docs/decisions.md` D167.

## 74. Hierarchy generation includes committed input routing (D168)

- **Invariant.** `hierarchy_generation` (capture/input precondition and
  response field) covers interaction routing within the authorized window
  hierarchy, not only geometry and surface identity. A committed input-region
  change that transfers or disables hit-testing on a toplevel, popup or
  subsurface without moving geometry advances `hierarchy_generation` and
  invalidates an old `expected_hierarchy_generation` (`stale_hierarchy_generation`
  with expected/current stamps, no dispatch or state change). Content-only
  redraws, snapshots, worker recovery and whole-window desktop placement remain
  excluded; input-region state never advances `layout_generation`.
- **Implementation.** `capture_hierarchy_layers` collects the existing
  bounded `committed_input_region` for each visible layer in order and
  `capture_hierarchy_generation` appends per layer: presence (`0` = no region /
  whole surface, `1` = explicit region), overflow flag, rectangle count, then
  each ordered rectangle operation (`Add`/`Subtract`) and signed `x`/`y`/
  `width`/`height`. The existing `SurfaceInputRegion` fail-closed overflow and
  ordered add/subtract representation is reused unchanged. Protocol version
  stays 7; capability `CONSTRAINTS`/`GENERATION_SEMANTICS` strings were updated
  net-shorter (`hierarchy_generation_includes_input_routing`,
  `popup_subsurface_root_geometry_or_input_region_change`,
  `geometry_and_input_routing_fingerprint`).
- **Deterministic tests.** `tests/agent_input.rs`
  `agent_input_hierarchy_generation_tracks_input_region_changes` covers
  state-only region changes with unchanged geometry, stale input rejection and
  current delivery, content-only preservation, ordered add/subtract and
  reorder fingerprints, deterministic clear round-trip, explicit-empty versus
  whole-surface distinction, overflow fail-closed `no_target`, and unchanged
  layout generation. `tests/capture_window.rs` popup capture test adds a
  popup input-region-only commit with identical pixels/bounds, advanced
  generation, stale capture rejection and current capture success.
- **Validation (fresh bounded lab, serial):** `doctor-1798520022` PASS;
  `shell-1798520040` 1/0; `shell-1798520047` 1/0; `shell-1798520051` clippy +
  capabilities unit 1/0; `test-1798520075` **581 passed / 0 failed / 46
  ignored**; `capture-court-1798520225` PASS; `agent-input-court-1798520229`
  PASS; `budget-1798520155` PASS; `footprint-1798520213`
  `budget_verdict=yes`.
- **Budget / footprint.** Authority 42,112/42,500 SLOC in 48 files
  (`src/session/surface.rs` 3,065/3,346 raw; `src/core/control_presentation.rs`
  482/500; `src/core/control.rs` 3,135/3,180; `src/session/mod.rs` raw
  6,811/6,830); client presentation 3,271/3,300; deployment 52,468/52,900
  SLOC; stripped authority 4,243,512/4,300,000 B; deployment stripped
  5,375,608/5,430,000 B; deps 64/70/125; ready RSS 4,792/6,144 KiB (budget),
  baseline 4,816/6,144 KiB (footprint); idle CPU 0 ns / 0 ctx.
- **Reverse if:** an input-region-only change leaves the generation unchanged,
  an explicit empty region equals the whole-surface default, operation order or
  overflow is ignored, a stale precondition passes after routing changes, or
  content/snapshot/worker-recovery/desktop placement changes the generation or
  layout generation advances.

## 75. Dwindle split-orientation toggle for Omarchy `SUPER+J` (D169)

- **Consumer contract.** Pinned Omarchy `default/hypr/bindings/tiling.lua`
  binds `SUPER + J` to `hl.dsp.layout("togglesplit")`. With two tiled windows
  the reference dwindle layout flips the focused leaf's immediate parent split
  from side-by-side to top/bottom (and back), preserving siblings, ancestors
  and focus; a lone tiled window, floating window or focused fullscreen window
  is unchanged.
- **Authority reducer.** `WmCommand::ToggleSplit` mutates only the existing
  dwindle tree's `split_top` bit at the focused leaf's immediate parent
  (`DwindleNode::toggle_split_for`), advances layout intent and invalidates
  the layout cache. No new state, tree, scene graph, crate or protocol version
  is introduced. Control-plane apply actions remain the existing eight; this
  command is exposed through physical/Lua native bindings.
- **Adapter classification.** `hl_shim.lua` maps only
  `hl.dsp.layout("togglesplit")` to native payload `toggle_split`; other
  `hl.dsp.layout` strings remain explicitly unsupported. The authority
  action-token parser accepts `toggle_split`, and the external adapter protocol
  encodes/decodes `NativeAction::ToggleSplit` as the same wire token. The
  Hyprland `hyprctl` shim's `hl.dsp.layout` dispatch path remains explicitly
  unsupported.
- **Tests/evidence (fresh):** `core::wm::tests::toggle_split_toggles_focused_parent_split_and_rejects_non_tiled`;
  bindings token test; `compat_lua_adapter` shim/wire and configured authority
  dispatch tests; `shell-1798521263` fmt/clippy/focused tests;
  `shell-1798521318` configured native token test 1/0;
  `lua-adapter-court-1798521323` PASS (unmodified pinned Omarchy Lua config:
  `records=141 native=45 aliases=58 globals=38 skipped=111`, `dispatch:30`,
  real foot `SUPER+J` geometry 296x101 at y=12/127 then 141x216 restored, zero
  adapter dispatches); `omarchy-court-1798521337` 7/0 PASS;
  `test-1798521418` **582 passed / 0 failed / 46 ignored**;
  `budget-1798521498` PASS; `footprint-1798521560` `budget_verdict=yes`.
- **Budget / footprint.** Authority 42,193/42,500 SLOC in 48 files
  (`src/core/wm.rs` 1,701/3,121 raw); adapter Rust 3,937/4,030; Lua shim
  780/800; client presentation 3,271/3,300; deployment 52,551/52,900 SLOC;
  stripped authority 4,243,744/4,300,000 B; deployment stripped
  5,376,064/5,430,000 B; deps 64/70/125; ready RSS 4,952/6,144 KiB (budget),
  baseline 4,668/6,144 KiB (footprint); idle CPU 0 ns / 0 ctx.
- **Reverse if:** toggling changes a lone/floating/fullscreen window or an
  ancestor/other split/child order, fails pinned-style geometry, the unmodified
  pinned Lua config omits the binding, or the binding is satisfied through an
  adapter dispatch instead of the shared native reducer.

## 76. Relative and previous workspace navigation (D171)

- **Consumer contract.** Pinned Omarchy `default/hypr/bindings/tiling.lua`
  binds `SUPER + TAB` -> `hl.dsp.focus({ workspace = "m+1" })`, `SUPER +
  SHIFT + TAB` -> `"m-1"`, and `SUPER + CTRL + TAB` ->
  `"previous_per_monitor"`. In the pinned single-monitor profile these are
  relative workspace focus commands with wrapping and a last-focused workspace
  history.
- **Authority reducer.** `Wm` adds one `last_workspace: Option<usize>` updated
  on every active-workspace change (`switch_workspace_in`, hidden-window focus,
  follow move) and included in `layout_equal`. `WmCommand::SwitchWorkspaceRelative(i32)`
  uses modular arithmetic over the ten existing workspaces (`rem_euclid`;
  `0`/±10 are no-ops) and `SwitchWorkspacePrevious` switches to the remembered
  workspace or is `Unchanged`. Fixed ten-workspace modular wrapping is a
  documented Pikes deviation from Hyprland's existing-workspace walk; `r±N`,
  `e±N`, multi-monitor and general special workspaces remain unsupported;
  D183 adds only a bounded named special-workspace toggle/move overlay
  subset (`docs/contracts.md` §86).
- **Adapter vocabulary.** Closed tokens `workspace_rel:-9..-1|1..9` and
  `previous_workspace` map to the same reducer; external adapter
  `NativeAction` encodes/decodes them; the Lua shim maps only exact `m+1`,
  `m-1`, `previous_per_monitor` and leaves other workspace selectors explicitly
  unsupported. Mouse-wheel binds that use `m±1` still have unsupported chord
  keys (`keys_unsupported`), not native records.
- **Tests/evidence (fresh):** `relative_and_previous_workspace_commands_wrap_and_track_history`,
  bindings/protocol token tests, configured authority vocabulary test;
  `shell-1798522284` fmt/clippy/focused tests; `shell-1798522318` 1/0;
  `lua-adapter-court-1798522322` PASS (real pinned config
  `records=144 native=48 aliases=58 globals=38 skipped=108`, real
  `SUPER+TAB`/`SUPER+SHIFT+TAB`/`SUPER+CTRL+TAB`, zero adapter dispatches);
  `omarchy-court-1798522422` 7/0 PASS; `test-1798522337` **583 passed / 0
  failed / 46 ignored**; `budget-1798522488` PASS; `footprint-1798522545`
  `budget_verdict=yes`.
- **Budget / footprint.** Authority 42,247/42,500 SLOC in 48 files
  (`src/core/wm.rs` 1,734/3,235 raw); adapter Rust 3,958/4,030; Lua shim
  786/800; client presentation 3,271/3,300; deployment 52,626/52,900 SLOC;
  stripped authority 4,245,488/4,300,000 B; deployment stripped
  5,378,832/5,430,000 B; deps 64/70/125; ready RSS 4,748/6,144 KiB (budget),
  baseline 4,900/6,144 KiB (footprint); idle CPU 0 ns / 0 ctx.
- **Reverse if:** relative switching does not wrap, previous history is missed
  or stale after any workspace transition, malformed relative tokens are
  accepted, the real pinned Lua court drops the bindings or emits adapter
  dispatches, or budgets fail.

## 77. Maximized fullscreen mode for Omarchy `SUPER+ALT+F` (D172)

- **Consumer contract.** Pinned Omarchy `default/hypr/bindings/tiling.lua`
  binds `SUPER + ALT + F` -> `hl.dsp.window.fullscreen({ mode = "maximized" })`
  ("Full width"). Pinned Hyprland 0.57.2 defines `FSMODE_NONE=0`,
  `FSMODE_MAXIMIZED=1`, `FSMODE_FULLSCREEN=2`; the default handler positions
  fullscreen on the monitor logical box and maximized on the workspace work
  area (`Space.cpp` subtracts reserved area and `gaps_out`), and both modes
  participate in fullscreen stacking/focus takeover.
- **Authority reducer.** `core::wm::FullscreenMode` (`None`/`Maximized`/
  `Fullscreen`) replaces the boolean in `WindowMeta`. `is_fullscreen()` remains
  true for any non-`None` mode; `fullscreen_mode()` exposes the state.
  `WmCommand::ToggleMaximized` / `Wm::toggle_maximized` reuses the existing
  stacking/focus/occlusion reducer: fullscreen uses the full output rect,
  maximized uses `work_area(area, gaps_out)`, both take the covering
  fullscreen stack rank, focus takeover and border suppression, and toggling
  restores prior tiled/floating geometry. No new state machine, tree, scene
  graph, crate or protocol version; no new control-plane action.
- **Configure/vocabulary.** `session/wm.rs` derives xdg configure state `1`
  (`maximized`) versus `2` (`fullscreen`) from the same mode, storing the mode
  in the existing `configured_fullscreen` byte field; initial configure remains
  `0 0 []`. `core::bindings` accepts closed native token `maximized`; external
  adapter `NativeAction::ToggleMaximized` and `hl_shim.lua` map only
  `mode = "maximized"` (optional `action = "toggle"`); the Hyprland
  `hyprctl` dispatch shim continues to reject maximized dispatch and the
  boolean `fullscreen` field in `omarchy-state` remains unchanged.
- **Tests/evidence (fresh):**
  `core::wm::tests::toggle_maximized_fills_work_area_and_restores_tiled_state`;
  bindings and adapter protocol token tests; `compat_lua_adapter` pinned-style
  test asserts exact output pixels and xdg configure `[1, 4]`;
  `shell-1798523125` fmt/clippy/focused tests; `shell-1798523163` configured
  pinned-style test; `lua-adapter-court-1798523168` PASS (real unmodified pinned
  Omarchy config `records=145 native=49 aliases=58 globals=38 skipped=107`,
  `window_fullscreen` removed, real `SUPER+ALT+F` work-area 300x220 at `(10,10)`
  and restore 141x216, zero adapter dispatches); `omarchy-court-1798523184` 7/0
  PASS; `test-1798523251` **584 passed / 0 failed / 46 ignored**;
  `budget-1798523404` PASS; `footprint-1798523418` `budget_verdict=yes`.
- **Budget / footprint.** Authority 42,296/42,500 SLOC in 48 files
  (`src/core/wm.rs` 1,779/3,355 raw; `src/session/mod.rs` raw 6,814/6,830);
  adapter Rust 3,960/4,030; Lua shim 790/800; client presentation 3,271/3,300;
  deployment 52,677/52,900 SLOC; stripped authority 4,243,912/4,300,000 B;
  deployment stripped 5,377,480/5,430,000 B; deps 64/70/125; ready RSS
  4,948/6,144 KiB (budget), baseline 4,756/6,144 KiB (footprint); idle CPU
  0 ns / 0 ctx.
- **Reverse if:** maximized does not use the work area or fails toggle
  restore, is confused with full output fullscreen, omits xdg state `1`, the
  real pinned Lua court drops `SUPER+ALT+F` or emits adapter dispatches, or
  budget gates fail.

## 78. Maximized takeover preservation, client maximized requests and consolidation (D173)

- **Consumer/reference contract.** Pinned Hyprland 0.57.2
  `src/desktop/state/FocusState.cpp` (`onFullscreenWorkspaceFocusWindow` case 1,
  under Omarchy `misc:on_focus_under_fullscreen = 1`) transfers the existing
  workspace fullscreen window's internal mode (`FSMODE_MAXIMIZED` or
  `FSMODE_FULLSCREEN`) to the newly focused window;
  `src/desktop/view/window/Window.cpp` (`mapWindow`) does the same for a new
  tiled window. `CWindow::requestClientFullscreen` handles xdg maximize
  separately: maximize is ignored while client fullscreen, unmaximize clears
  only maximized, set_fullscreen sets fullscreen, and unset_fullscreen clears
  only fullscreen.
- **Authority reducer.** `Wm::set_fullscreen_mode` is the single explicit-mode
  transition used by `WmCommand::SetFullscreenMode`; `toggle_fullscreen` and
  `toggle_maximized` share `toggle_fullscreen_mode`. Fullscreen focus/map
  takeover transfers the last covering window's mode and clears covering
  windows in one transaction. `DwindleNode::toggle_split_for(&mut self)`
  mutates the immediate parent split in place with a short-circuit traversal
  (no tree reconstruction/box allocation). `session/wayland.rs` maps
  `SetMaximized`/`UnsetMaximized` and `SetFullscreen`/`UnsetFullscreen` onto
  this reducer through `wm_client_mode`/`wm_client_set_mode`; no new crate,
  dependency, protocol version or control-plane action.
- **Response consolidation.** `render_capabilities` is derived only from
  compile-time protocol descriptors and is built once via `OnceLock`; the
  authority still enforces `MAX_CAPABILITIES_BYTES`/`MAX_CONTROL_RESPONSE_BYTES`
  and validates the same canonical bytes. `control_bound_response` appends its
  newline in place with unchanged bounds/error behavior.
- **Bounded deviations.** Pikes has a single fullscreen mode (no separate
  internal/client restore stack): a client fullscreen request on a maximized
  window promotes to fullscreen, unset_fullscreen returns to none;
  foreign-toplevel maximize remains an accepted no-op; `hyprctl` dispatch still
  rejects maximized; `omarchy-state` retains its boolean fullscreen field.
- **Tests/evidence (fresh):**
  `core::wm::tests::fullscreen_takeover_preserves_maximized_mode_for_focus_and_map`;
  `compat_lua_adapter` pinned-style client maximize/unmaximize xdg `[1,4]` and
  exact pixels; `toggle_split_*` in-place equivalence; `shell-1798523967`,
  `shell-1798524298` fmt/clippy/architecture/authority/capability;
  `shell-1798524689` final fmt/clippy; `test-1798524395` **585 passed / 0
  failed / 46 ignored**;
  `lua-adapter-court-1798524480` PASS; `omarchy-court-1798524494` 7/0 PASS;
  `native-commands-court-1798524554` PASS; `doctor-1798524640` PASS;
  `budget-1798524559` PASS; `footprint-1798524615` `budget_verdict=yes`.
  Release `perf-court`: six pre-optimization runs
  (`1798524214/4256/4262/4267/4273/4279`) PASS with
  `large_response/frames_per_s_min` 2085.92–2188.36; five post-optimization
  runs (`1798524330/4355/4361/4366/4372`) PASS with 2854.02–3163.56 (~+42%),
  control throughput ~25.6–29.1k req/s vs ~15.7–16.8k, concurrent authority
  CPU ~0.37–0.47 vs ~0.61–0.67 ms/frame. Thresholds were not changed. The
  earlier `budget-1798523339` transient failure (638.60) remains recorded; raw
  D171-vs-D172 interleaved runs were not performed (no control-response delta).
- **Budget / footprint.** Authority 42,318/42,500 SLOC in 48 files
  (`src/core/wm.rs` 1,758/3,387 raw; `src/session/control_plane.rs`
  1,944/2,024 raw; `src/core/control_presentation.rs` 487/500;
  `src/session/mod.rs` raw 6,814/6,830); adapter Rust 3,960/4,030; Lua shim
  790/800; client presentation 3,271/3,300; deployment 52,699/52,900 SLOC;
  stripped authority 4,247,272/4,300,000 B; deployment stripped
  5,380,840/5,430,000 B; deps 64/70/125; ready RSS 4,844/6,144 KiB (budget),
  baseline 4,760/6,144 KiB (footprint); idle CPU 0 ns / 0 ctx.
- **Reverse if:** takeover loses the covering mode, client maximize/unmaximize
  bypasses the shared reducer or emits wrong xdg state, in-place split toggling
  changes geometry/focus, cached capabilities differ/bounds regress, or budget
  gates fail.

## 79. xdg-shell configure responses for state requests and pre-map modes (D174)

- **Consumer/reference contract.** xdg-shell `xdg_toplevel.set_maximized` /
  `unset_maximized` require a configure response even when the client is
  already maximized/not maximized; `set_fullscreen` / `unset_fullscreen` also
  respond with a configure. Maximize while fullscreen has no direct effect.
  The pinned Hyprland 0.57.2 `src/protocols/XDGShell.cpp`
  (`shouldIgnoreInitialMaximizeds`, `setMaximized`/`setFullscreen`,
  `scheduleConfigure`) ignores pre-map maximize and deduplicates same-state
  state application. Pikes follows the xdg-shell configure obligation and
  retains one bounded pre-map requested mode per xdg surface, applied on first
  map.
- **Authority state.** `XdgSurfaceRecord` gains a bounded `pending_mode`
  (0 none, 1 maximized, 2 fullscreen) and a single `reset_configure()` helper
  replacing three repeated reset blocks (implemented in `session/surface.rs` to
  preserve `session/mod.rs` raw-line headroom). `session/wm.rs` factors
  `wm_send_configure` (shared by layout sync and protocol acknowledgements) and
  `wm_configure_for_key`; `wm_client_set_mode` applies `WmCommand::
  SetFullscreenMode` only when the authoritative mode differs, then emits a
  configure if no layout transaction already sent one. Unset-fullscreen
  preserves an active maximized mode; maximize is ignored while fullscreen;
  unset-maximize clears only maximized. Locked state requests never mutate WM
  state or pending mode and still receive a configure reflecting current
  configured state. Pre-map pending mode is consumed atomically on map in
  `wm_commit_toplevel`, `wm_commit_locked_toplevel` and both
  `apply_hierarchy_commit` map paths, and reset on unmap/remap. No new crate,
  dependency, protocol version, action or module.
- **Bounded deviations.** Initial configure remains `0 0 []`; Pikes retains a
  bounded pre-map maximize/fullscreen request and applies it on first map
  (documented difference from pinned Hyprland's ignore-initial-maximize);
  no separate internal/client fullscreen restore stack; `xdg_wm_base` remains
  v3 (no v5 `wm_capabilities`); hidden-workspace configure responses use that
  workspace's authoritative tile/state.
- **Tests/evidence (fresh):**
  `wm_xdg_state_requests_always_configure_and_pre_map_modes_apply` covers
  pre-map maximize/fullscreen configure and first-map geometry plus twelve
  repeated/same-state/policy-rejected fullscreen/maximized cases;
  `session_lock_rejects_client_state_requests_and_keeps_configure_ack` covers
  locked acknowledgement without state mutation and unlock restoration;
  `test-1798527326` **587 passed / 0 failed / 46 ignored**;
  `budget-1798527446` PASS; `footprint-1798527505` `budget_verdict=yes`;
  `lua-adapter-court-1798527521` PASS (`records=145 native=49 aliases=58
  globals=38 skipped=107`); `omarchy-court-1798527531` 7/0 PASS;
  `native-commands-court-1798527511` PASS.
- **Budget / footprint.** Authority 42,428/42,500 SLOC in 48 files
  (`src/session/mod.rs` 5,489 SLOC / 6,812 raw lines; `src/session/wm.rs`
  850 SLOC / 958 raw; `src/core/wm.rs` 1,758/3,387 raw); adapter Rust
  3,960/4,030; Lua shim 790/800; client presentation 3,271/3,300; deployment
  52,809/52,900 SLOC; stripped authority 4,253,440/4,300,000 B; deployment
  stripped 5,387,008/5,430,000 B; deps 64/70/125; ready RSS 4,644/6,144 KiB
  (budget), baseline 4,700/6,144 KiB (footprint); idle CPU 0 ns / 0 ctx.
- **Reverse if:** a repeated, policy-rejected, pre-map or locked state request
  omits a configure response, pre-map mode fails to apply on first map or leaks
  across unmap/remap, locked requests mutate retained WM state, unfullscreen
  clears maximized or maximize overrides fullscreen, or budget gates fail.

## 80. XKB keymap descriptor interoperability and binding keycode range (D175)

- **Consumer/reference contract.** `wl_keyboard.keymap` (`XKB_V1`) carries
  NUL-terminated XKB text in a descriptor; xkbcommon keeps `Shift`/`Control`/
  `Mod1`/`Mod4` at real modifier bits 1/4/8/64. The pinned `xkbcli` 1.13.3
  compiles US and de keymaps with those `modifier_map` declarations; the
  parent Hyprland 0.57.2 nested court publishes a `us` keymap. Pikes remains a
  descriptor owner, not a layout engine.
- **Authority descriptor/state.** `src/session/keymap.rs` owns `KeymapState`,
  `KeymapDescriptor` and `ModifierMap`. Before any external keymap the lazy
  fallback is an expanded self-contained US keymap (letters/digits/basic
  punctuation, editing/navigation, F1..F12, Print/Pause/Menu, keypad,
  Shift/Control/Alt/Mod1/Mod2/Mod4 including Super, media/brightness/touchpad
  keys), sealed NUL-terminated in a memfd. Each keyboard send opens a fresh
  independent file description of the retained memfd so SCM_RIGHTS clients do
  not share offsets. `ModifierMap` resolves role masks from the installed
  `ModifierMap` resolves role masks from the installed
  keymap's `modifier_map` declarations; absent roles yield zero masks instead
  of guessed bits. `KeymapState` stages offset-tagged `keymap <total> <offset>
  <hex>` chunks (extended by D187 from the D175 `keymap <total> <hex>`
  format; ≤256 KiB total, ≤900 decoded bytes/chunk, even hex, offset 0 starts
  and resets a transfer, exact next offset required, NUL-free valid UTF-8
  structure with `xkb_keymap`/`xkb_symbols` and at least one resolved role),
  installs only a complete valid text atomically, retains the
  last-known-good descriptor on invalid/oversized/interrupted/overflow input,
  discards incomplete staged bytes on input-source retirement/replacement/
  disconnect/worker-epoch fence/reset (§88), and survives keyboards and worker
  replacement. Replacement resends the descriptor and current modifiers to all
  live keyboards and bumps state generation.
- **Input-source security/bounds.** `keymap <total> <offset> <hex>` is accepted
  only from the active trusted admitted source (same-uid + allowlisted
  executable handshake) with announced keyboard capability and current worker
  epoch; pointer-only sources, stale/retired epochs, malformed/odd/non-hex
  chunks, wrong/duplicate offsets and oversized totals fail closed without
  installing or touching lock state (see §26/§88). `MAX_INPUT_LINE_BYTES` is
  2048 bytes for 900-byte keymap chunks. Status exposes bounded
  `keymap_generation`, `keymap_installs`, `keymap_rejected`,
  `keymap_last_error` (static label or `-`) and never keymap text.
- **Bindings/adapter.** `core/bindings.rs` validates keycodes in
  `1..=MAX_KEYCODE` (0x3ff) and packs chords as `((modifiers & mask) << 10) |
  keycode` so high keycodes cannot collide with modifiers; wayland binding
  dispatch canonicalizes depressed modifiers through the installed keymap's
  `ModifierMap` so SUPER bindings work with installed US/de keymaps. The
  external adapter validates the same `0x3ff` bound (symbolic Delete/Insert/
  Home/End/PgUp/PgDn/Print/Pause/Menu/NumLock/ScrollLock/F1..F12 and media/
  brightness/touchpad/XF86 tokens; `code:N` remains XKB N to evdev N−8).
- **Nested/native paths.** The nested presenter forwards parent
  `wl_keyboard.keymap` text as bounded hex chunks into a 600 KiB non-blocking
  input buffer and counts `keymap_events`. The guest-only native seat broker
  has no layout source and continues using the default US fallback; it can
  later publish the same `keymap` line without authority changes.
- **Tests/evidence (fresh):** `session::keymap::tests` (real xkbcli US/de
  modifier resolution, default fallback, atomic retention/fresh fds);
  `input_source` keymap install/reuse/high-keycode/rejection and epoch-fencing
  tests; `app_protocol` xkbcli validation; `core::bindings` high-keycode
  packing; adapter chord tests; `test-1798535258` 592/0/46;
  `budget-1798535306` PASS; `footprint-1798535367` `budget_verdict=yes`;
  `lua-adapter-court-1798535367` PASS (154/49/66/39, skipped 98);
  `omarchy-court-1798535367` 7/0 PASS; `nested-court-1798535473` PASS
  (`keymap_events=1`). Budget: authority 42,577/43,100 SLOC in 49 files,
  nested 1,266/1,300, deployment 53,055/53,800, authority stripped
  4,269,024/4,300,000 B, deployment stripped 5,405,200/5,430,000 B.
- **Reverse if:** retained descriptors share file offsets, non-keyboard/
  untrusted/stale keymap chunks install, invalid input replaces last-known-
  good, SUPER modifiers stop resolving with installed US/de maps, high
  keycodes collide/reject inconsistently, or keymap state is lost across
  keyboards/worker replacement.

## 81. Derived bounded capture/lock diagnostics and unprivileged socket guard (D176)

- **Plain status additions (derived, read-only).** `status` emits bounded
  authority-derived `capture_pending`, `capture_done`, `capture_next_seq`,
  `capture_pending_ids` and `capture_done_ids` (first ≤8 sorted opaque capture
  ids joined by `,`, or `-` when empty) alongside existing `control_pending`.
  Values are counters and opaque ids only; no new state is stored and
  `diagnose`/`DIAGNOSE_FIELDS` remains `field_count=76`. Never emitted:
  pixels, image hashes/metadata, app ids/titles, focus labels, keycodes or raw
  input.
- **Failure evidence contract (tests).** `diagnostic_status` is a bounded
  allowlist of non-sensitive status fields (phase/epoch/restarts/restoring/
  in-flight callbacks/WM pending/generations/lock state and counters/capture
  counters and ids/control pending/keymap and input counters) with
  `input_source_name` excluded as client-supplied. `diagnostic_events` reads
  existing control `events` and emits a bounded tail of capture/session_lock
  records with seq, epoch, kind, outcome/event, window_id, width, height and
  a..d only. Capture failure paths add bounded journal capture/session_lock
  lines; no protocol change or pixel/raw-input log.
- **Root-dependent test.** The `0o000` socket DAC discovery test prints an
  explicit `SKIP:` reason and returns early when `geteuid() == 0`; it executes
  normally at unprivileged uid (lab uid 1000).
- **Tests/evidence (fresh):** `shell-1798537535` focused PASS;
  `shell-1798537543` 25/25 repeat PASS; `shell-1798537263` socket test 1/0
  PASS; `test-1798537547` 592/0/46; `capture-court-1798537544` PASS;
  `budget-1798537455` PASS; `footprint-1798537510` `budget_verdict=yes`.
  Budget: authority 42,609/43,100 SLOC in 49 files, nested 1,266/1,300,
  deployment 53,087/53,800, authority stripped 4,273,104/4,300,000 B,
  deployment stripped 5,409,280/5,430,000 B.
- **Reverse if:** capture ids are unbounded/alter existing status semantics,
  failure diagnostics leak pixels/hashes/titles/app ids/focus labels/
  keycodes/raw input, diagnose field count changes, the socket test fails
  misleadingly as root instead of skipping, or budget gates fail.

## 82. Everyday real-application usability court (D177)

- **Entry point and scope.** `./lab/run usability-court` runs one ignored
  summary test, `everyday_real_application_usability_court_summary` in
  `tests/usability_court.rs`, using `--features lock-fixture,lab-hooks` inside
  the bounded primary lab container. It compiles real GTK3 3.24.52 and Qt6
  6.12.1 fixtures and `tests/fixtures/terminal_keys.c` offline with pinned
  `gcc`/`g++`/`pkg-config`, launches unmodified foot 1.29.0 and real
  `pikes-compat-lua`/Lua 5.5.1, and drives the production software-headless
  `--wm` authority through the trusted input source (`input.sock`) with real
  applications. Independent oracles are app state logs, PTY byte stream,
  proof files and `SurfaceClient` keymap descriptor bytes; no authority
  self-report establishes a scenario. Scope is software-headless 320x240,
  synthetic trusted input source; physical GPU/seat/login/audio/DBus are not
  covered.
- **Text editing / terminal / keypad contracts.** GTK3 and Qt6 text editing
  asserts exact `entry=` / `qt-entry=` lines for typing, Delete (evdev 111),
  Backspace, Home/End, arrows, Shift+arrow selection and Ctrl+A replacement.
  Real foot + `terminal_keys.c` raw termios PTY proof asserts exact bytes:
  F1/F5/F12/Up/Down/Left/Right/Escape/Ctrl+C/Ctrl+D =
  `1b 4f 50 1b 5b 31 35 7e 1b 5b 32 34 7e 1b 5b 41 1b 5b 42 1b 5b 44 1b 5b 43
  1b 03 04`. With compiled `us` XKB layout, NumLock-on KP7..KP0/add/subtract/
  multiply/divide/decimal produce `7894561230+-*/.`; NumLock-off keypad
  navigation produces `1b 5b 48 1b 5b 41 1b 5b 44 1b 5b 43 1b 5b 46 1b 5b 42
  1b 5b 32 7e`.
- **International layout and live switch contract.** Real `xkbcli
  compile-keymap --no-pretty --layout {us,de,fr}` text is installed in bounded
  chunks through trusted input-source `keymap <total> <offset> <hex>` lines;
  `keymap_generation` 1→5, `keymap_installs` 0→4 and the retained raw
  SurfaceClient descriptor bytes are asserted at each install. German typing
  asserts `über`, `äöüß`, AltGr Mod5 (ISO_Level3_Shift) `@€`, and dead-key
  `dead_acute+e+w` composing to `éw` in real GTK3; French asserts `éà`; the
  restored original default US descriptor asserts `y`. Live us→de switch with
  a held key preserves `keys_down` (1→0), focus and active connections,
  retains generation/focus through switch back, and subsequent typing follows
  the active layout.
- **Recovery and lock contracts.** Worker SIGKILL in the middle of GTK text
  entry advances the epoch and changes `worker_pid` while retaining
  `keymap_generation`, accepted/active client connections, keyboard focus and
  prior app log lines; continued typing reaches the exact combined entry.
  With a real GTK app focused, a trusted lock client locks the session; keys
  sent through the input source reach only the lock client (8 exact events)
  and the GTK log stays byte-identical; unlock restores focus and typing
  reaches `entry=ok`.
- **Omarchy media/PRINT and system-effect contract.** Real unmodified pinned
  Omarchy config installed via `pikes-compat-lua` asserts counts
  `records=158 native=49 aliases=69 globals=40 skipped=94 rejected=0` (D179
  installs the bare `PRINT`/`XF86Calculator`/`XF86Display`/`XF86PowerOff`
  tokens; `keys_unsupported:2` are the mouse scroll binds and
  `option_unsupported:38` include pinned `locked`/`repeating` binds). A
  minimal config binds the bare pinned tokens `XF86AudioRaiseVolume`,
  `XF86MonBrightnessUp` and `PRINT` to proof commands (plus one locked-option
  bind that is skipped and one valid native bind) and asserts real dispatch
  queued 0→3 and exact proof lines `USABILITY_VOLUME_UP`,
  `USABILITY_BRIGHTNESS_UP`, `USABILITY_SCREENSHOT` with no locked-option
  dispatch. (D180 later accepts `locked`/`repeating` for exec/global
  records: pinned install becomes `188/49/88/51 skipped=64` with
  `keys_unsupported:10`, and the locked/repeating SKIP is replaced by a PASS
  proof in §84; actual system effects remain SKIP.) Actual
  audio/brightness/screenshot system effects are
  explicitly SKIPped with reasons (no audio/DBus server, no
  backlight/UPower/hyprsunset, no omasnap/slurp; grim only in the optional
  compat layer) and observed tool probe evidence is recorded in the artifact.
- **Artifact/limits.** The test writes a bounded `usability-court-matrix.txt`
  artifact (PASS/SKIP/NOT RUN lines with exact observed evidence, no pixels or
  sensitive content) to `PIKES_ARTIFACT_DIR` and prints its path. It adds no
  production code, crate, dependency, Cargo change or protocol change; test
  and fixture files are outside production SLOC budgets.
- **Evidence (fresh):** `usability-court-1798538197`/`-1798538210`/
  `-1798538227` PASS 3/3 deterministic (D179 reruns `-1798540021`/
  `-1798540023` PASS deterministic with bare-token proof);
  `test-1798538357` 592/0/47 (D179 `test-1798539940` 595/0/47);
  `budget-1798538403` PASS (D179 `budget-1798539816` PASS);
  `footprint-1798538410` `budget_verdict=yes` (D179 `footprint-1798540016`
  `budget_verdict=yes`); `lock-court-1798538281` PASS 4/0;
  `lua-adapter-court-1798538285` PASS (D179 `-1798539714` PASS);
  `omarchy-court-1798538414` PASS 7/0 (earlier `-1798538293` 6/1 unrelated
  connection-count flake; D179 `-1798539877` 7/0 PASS); `real-apps-court`
  FAIL 1/1 at its existing keyboard-popup assertion (`-1798538232`,
  `-1798538254`, no production code changed); D178 fixed that test oracle
  (see §44 and `docs/decisions.md` D178), and
  `real-apps-court-1798539294` now passes 2/2.
- **Reverse if:** the court loses independent real-app/PTY/keymap-byte
  oracles, claims actual audio/brightness/screenshot effects or
  locked/repeating option support without evidence, or budget/footprint gates
  fail.

## 83. Modifier-less non-typing key bindings (D179)

- **Bare-key policy.** `src/compat_adapter/protocol.rs` `parse_chord` accepts
  a single bare token (no modifier) only for dedicated non-typing keys:
  recognized `XF86*` keys (media, brightness, touchpad, calculator, display,
  eject, power) and `PRINT`/`PRINTSCREEN`/`SYSRQ`, `PAUSE`/`MENU`/`COMPOSE`.
  Bare letters, digits, `RETURN`/`TAB`/`SPACE`/`ESCAPE`, arrows/navigation,
  `F1`–`F12`, `code:N` and unknown tokens still return
  `chord needs a modifier and a key`. Modified chords keep the existing
  at-least-one-known-modifier rule. The Lua shim and adapter binary pass
  bind tokens through unchanged; no shim change was needed.
- **Authority validation and dispatch.** `src/core/bindings.rs` adds
  `supported_bare_keycode` for the matching keycode set (99 Print, 119 Pause,
  127 Menu, XF86 keycodes 113/114/115/116/140/161/163/164/165/166/201/
  224/225/227/228/229/230/248/530/531/532). `validate_chord` rejects
  out-of-mask modifiers and unsupported keycodes as before, rejects
  `modifiers == 0` unless the keycode is a supported bare key
  (`invalid_modifiers`), and accepts bare records for the rest. `packed_key`
  shift-10 packing already keeps `modifiers == 0` distinct from shifted
  chords, and exact lookup dispatches bare records with `depressed == 0`.
  Existing lock suppression (`adapter_match_and_dispatch` returns false
  while locked), keyboard-focus/layer gating, consumed press/release pairing
  and configured-table-replaces-defaults behavior are unchanged. No protocol
  version, wire field, crate or dependency change.
- **Pinned install and tests.** Unmodified pinned Omarchy config installs
  `records=158 native=49 aliases=69 globals=40 skipped=94` (`keys_unsupported`
  drops 6→2 for the unsupported `SUPER+mouse_down/up` scroll binds; the 4
  new records are bare `PRINT`/`XF86Calculator`/`XF86Display`/`XF86PowerOff`;
  pinned media binds with `locked`/`repeating` remain `option_unsupported`).
  `tests/compat_lua_adapter.rs` covers bare media/PRINT parsing, rejection of
  bare typing/F-keys/`code:N`, translation/encoding with `modifiers=0`, and
  authority install/dispatch plus rejection of bare typing keycodes.
  `tests/usability_court.rs` replaces the D177 plain-single-token SKIP with a
  PASS proof: bare `XF86AudioRaiseVolume`/`XF86MonBrightnessUp`/`PRINT` bind
  to proof commands, dispatch without modifiers queues 0→3 and writes exact
  proof lines, while a `{ locked = true }` bind stays skipped (D180 §84 later
  accepts that bind and replaces the SKIP with a PASS proof); system effects
  remain SKIP. `tests/lua_adapter_court.rs`, `tests/omarchy_court.rs`,
  `tests/usability_court.rs` assert the 158/49/69/40 skipped=94 D179 baseline
  counts (D180 updates pinned assertions to 188/49/88/51 skipped=64).
- **Evidence (fresh):** `doctor-1798539524` PASS; `fmt-1798539795` PASS;
  `clippy-1798539798` PASS; `shell-1798539697` compat_lua_adapter 21/0 PASS;
  `lua-adapter-court-1798539714` PASS (158/49/69/40 skipped=94,
  `keys_unsupported:2`); `omarchy-court-1798539877` 7/0 PASS;
  `usability-court-1798539723`/`-1798540021`/`-1798540023` PASS 3/3
  deterministic; `shell-1798539935` input_source 10/0 PASS;
  `test-1798539940` 595/0/47; `budget-1798539816` PASS;
  `footprint-1798540016` `budget_verdict=yes`.
- **Budget / footprint (fresh).** Authority production **42,640 / 43,100
  SLOC** in 49 files (`src/session/mod.rs` raw 6,817/6,830 unchanged);
  adapter Rust 4,019/4,030; Lua shim 790/800; client presentation
  3,271/3,300; renderer 1,936/1,980; nested presenter 1,266/1,300;
  deployment **53,132 / 53,800 SLOC**; authority unstripped
  36,562,984/37,300,000 B; stripped 4,273,832/4,300,000 B; deployment
  stripped 5,410,176/5,430,000 B; adapter 2,094,448/2,500,000 B and
  621,168/1,048,576 B; Hyprland adapter 1,848,240/1,925,000 B and
  515,176/536,000 B; deps 64/70/125; ready RSS 5,492/6,144 KiB (budget),
  baseline 5,420/6,144 KiB (footprint); idle CPU 0 ns / 0 ctx. No ceiling
  revision.
- **Non-claims.** `locked`/`repeating` bind options are specified by D180
  §84; mouse/switch binds remain unsupported; actual audio/brightness/
  screenshot system effects are not verified in the bounded lab; bare typing
  keys intentionally remain rejected; no protocol, crate or shim change in
  D179 itself.
- **Reverse if:** bare typing keys install or dispatch, a bare non-typing
  record collides with a modified chord, lock/focus gating weakens, pinned
  install counts change without updated evidence, or budget/footprint gates
  fail.

## 84. Configured `locked` and `repeating` binding options (D180)

- **Accepted option policy.** `src/compat_adapter/hl_shim.lua` emits
  `locked=1`/`locked=0` and `repeating=1`/`repeating=0` for option values so
  only truthy Lua values enable a flag; the option list remains sorted and
  bounded (shim 794/800 lines).
  `src/compat_adapter/protocol.rs` accepts only `description`, `locked` and
  `repeating` (bare, `=1` or `=0`); any other option still skips the bind with
  `option_unsupported`. `WireBinding.options` carries bounded
  `OPTION_LOCKED`/`OPTION_REPEATING` bits; `translate` skips `locked`/
  `repeating` on native/wm records with `option_unsupported`; `encode_install`
  emits an optional sixth `rec` field only when flags are non-zero
  (`locked`, `repeating`, `locked,repeating`) and keeps the existing five-field
  `rec` accepted. No protocol version bump.
- **Authority validation.** `src/core/bindings.rs` adds
  `BindingRecord.options` with `BINDING_OPTION_LOCKED`/`BINDING_OPTION_REPEATING`
  and a closed mask. Unknown bits and any option on `BindingAction::Native`
  are rejected atomically with `invalid_options` (last-known-good preserved).
  Shift-10 packed chord keys are unchanged; `match_action` keeps its existing
  behavior and new `match_record` returns the option bits for dispatch.
  `src/session/adapter_ipc.rs` decodes the optional bounded sixth field,
  rejecting invalid tokens with `invalid_options` and 7+ fields with
  `invalid_record`.
- **Locked dispatch.** While unlocked, configured records dispatch exactly as
  before (flags are additive). While the session is locked and WM mode is
  enabled, only records with `BINDING_OPTION_LOCKED` are eligible: press is
  consumed by the authority, aliases are queued through the existing bounded
  adapter dispatch, globals emit through the explicit locked-authorised
  `trigger_global_shortcut_locked` path (registered shortcut resources only),
  and the matching release is consumed through the existing `consumed_keys`
  pairing. No `wl_keyboard` key event is sent to ordinary clients or the lock
  client for those key codes; lock scene/phase/connections/focus/workspace/WM
  state are untouched. Non-locked, `locked=false` and unbound keys keep going
  to the lock client only. A locked native record is rejected at both adapter
  translation and authority install.
- **Repeat timer.** `AdapterBridge` keeps a bounded per-key repeat table
  (`MAX_KEYS_DOWN`) of `(keycode, depressed, next_deadline)`, reusing
  `SEAT_REPEAT_DELAY` (600 ms) and `SEAT_REPEAT_RATE` (25 Hz) and the existing
  `next_timeout`/`process_timers` hooks. Each tick re-resolves the current
  installed record (no command-string copies) and dispatches only if the
  record still exists, still carries `repeating`, and is allowed in the current
  lock state. Repeat stops on release and clears on binding generation change,
  lock state change and input-source reset; lock deactivation retains consumed
  press markers so a later release is still consumed rather than leaking a
  stray key release. Global shortcut release pairing is bounded to 32 entries
  and records whether the remembered press was locked-authorised, so a
  locked-flagged global emits `pressed`/`released` while locked and unflagged/
  direct triggers stay suppressed.
- **Pinned install and tests.** Unmodified pinned Omarchy config installs
  `records=188 native=49 aliases=88 globals=51 skipped=64` with
  `keys_unsupported:10` (2 mouse scroll + 8 `switch:*` lid binds) and no
  `option_unsupported`. `tests/compat_lua_adapter.rs` covers option
  translation/encoding (truthy/false), unknown-option skip, native rejection,
  5-field compatibility, authority install/dispatch while locked, and repeat
  start/stop across release, lock/unlock and generation change.
  `tests/hyprland_global_shortcuts.rs` covers locked-flagged configured global
  shortcut emission while locked with unflagged suppression and no stray
  post-unlock release. `tests/usability_court.rs` replaces the D177/D179 SKIP
  with PASS: minimal config `records=5 native=1 aliases=4 skipped=1` proves
  unlocked hold repeats then stops on release (`repeating_count` bounded), a
  locked+repeating key repeats while locked with GTK log and lock-client key
  events for that key unchanged, non-locked/`locked=false`/unbound keys go
  only to the lock client, lock state/focus/connections/bindings stay
  unchanged, and unlock restores typing (`entry=ok`) with `keys_down=0`.
  `tests/lua_adapter_court.rs`, `tests/omarchy_court.rs` and
  `tests/usability_court.rs` assert the 188/49/88/51 skipped=64 counts.
- **Evidence (fresh):** `doctor-1798540494` PASS; `fmt-1798541144` PASS;
  `clippy-1798541147` PASS; `shell-1798540897` compat_lua_adapter 24/0 PASS;
  `shell-1798541165` hyprland_global_shortcuts 2/0 PASS;
  `lua-adapter-court-1798540908` PASS; `usability-court-1798540919`/
  `-1798541053` PASS 1/1 each; `lock-court-1798540989` PASS 4/0;
  `omarchy-court-1798540929` PASS 7/0; `test-1798541061` 599/0/47;
  `budget-1798541003` PASS; `footprint-1798541140` `budget_verdict=yes`.
- **Budget / footprint (fresh).** Authority production **42,821/43,100 SLOC**
  in 49 files (`src/session/mod.rs` raw 6,822/6,830); adapter Rust
  **4,050/4,090** (deliberate measured revision 4,030→4,090, 40 headroom);
  Lua shim 794/800; client presentation 3,271/3,300; renderer 1,936/1,980;
  nested presenter 1,266/1,300; deployment **53,344/53,800 SLOC**; authority
  unstripped 36,562,800/37,300,000 B; stripped 4,279,952/4,300,000 B;
  deployment stripped 5,417,096/5,430,000 B; adapter 2,095,728/2,500,000 B
  and 621,968/1,048,576 B; Hyprland adapter 1,848,240/1,925,000 B and
  515,176/536,000 B; deps 64/70/125; ready RSS 5,564/6,144 KiB (budget),
  baseline 5,376/6,144 KiB (footprint); idle CPU 0 ns / 0 ctx.
- **Non-claims / SKIPs.** Actual audio/brightness/media/screenshot effects are
  not verified in the bounded lab; the 8 `switch:*` lid binds remain
  unsupported (`keys_unsupported`, no switch input source); mouse/device/
  release/long_press/drag/click/non_consuming options remain unsupported;
  multi-monitor, physical GPU/seat/login and live real-shell global-shortcut
  triggering remain unverified.
- **Reverse if:** options load on native records, locked-flagged dispatch
  leaks key events to ordinary or lock clients, non-locked bindings fire while
  locked, repeat continues after release/lock/generation reset, unlocked
  behavior changes, or pinned counts/budgets drift without evidence.

## 85. Pointer-wheel workspace bindings (`SUPER+mouse_down/up`, D181)

- **Closed tokens and reserved pseudo-keycodes.** The external adapter
  accepts case-insensitive `mouse_down`/`mouse_up` chord key tokens (bare or
  with known modifiers). They map to two reserved pseudo-keycodes above Linux
  input `KEY_MAX` (0x2ff) inside the validated 10-bit range:
  `KEYCODE_MOUSE_DOWN=0x3fd` (1021) and `KEYCODE_MOUSE_UP=0x3fe` (1022), shared
  numerically by `compat_adapter/protocol.rs` and `core/bindings.rs`.
  `code:N` syntax mapping into this reserved range is rejected (only the
  closed tokens produce them). The authority's `BindingTable::match_record`
  rejects pseudo-keycodes so physical `/input key` events cannot trigger
  them; `match_axis_record` accepts only pseudo-keycodes. Pseudo-keycodes are
  allowed bare and reject `locked`/`repeating` options (`invalid_options`).
  No Lua shim, protocol version, diagnose field, crate or dependency change.
- **Authority axis dispatch.** On a non-target-bound vertical pointer axis
  (`value > 0` -> `mouse_down`, `value < 0` -> `mouse_up`), when `--wm` is
  enabled, the adapter table is installed and the session is unlocked,
  `SessionState` canonicalizes the depressed modifier mask and matches the
  configured pseudo-key record. A match consumes the axis (`Consumed`, no
  `wl_pointer.axis` to the focused client) and dispatches the existing
  native/alias/global action; the pinned config's `workspace_rel:1`/`-1`
  reuses D171. Unmatched axis, horizontal axis, wrong modifiers/button,
  absent bindings/table or non-WM mode falls through to existing pointer
  delivery unchanged. While locked the axis reaches only the lock client
  (no workspace change, no ordinary-client axis, no adapter dispatch).
  Target-bound authorized agent axes remain targeted and are not
  intercepted. Configured bindings are retained across worker recovery;
  generation replacement re-resolves them atomically.
- **Pinned install and tests.** Unmodified pinned Omarchy config installs
  `records=190 native=51 aliases=88 globals=51 skipped=62` with
  `keys_unsupported:8` (8 `switch:*` lid binds remain) and no
  `option_unsupported`. `tests/compat_lua_adapter.rs` covers bare/`SUPER+`
  parse, native encode and rejection of bad variants/`code:1029`/
  `code:1030`; `src/core/bindings.rs` covers axis-only matching and option
  rejection; `tests/input_source.rs` covers alias dispatch, workspace
  forward/back, physical pseudo-key pass-through, wrong-modifier/horizontal/
  wrong-button pass-through, lock-client-only routing, worker recovery and
  generation replacement. `tests/lua_adapter_court.rs`,
  `tests/omarchy_court.rs` and `tests/usability_court.rs` assert the
  190/51/88/51 skipped=62 counts.
- **Evidence (fresh):** `doctor-1798541238` PASS; `fmt-1798541872` PASS;
  `clippy-1798541875` PASS; `shell-1798541552` input_source 11/0 +
  bindings unit 10/0 PASS; `shell-1798541898` compat_lua_adapter 25/0 PASS;
  `shell-1798541711` authority_boundary 15/0 PASS;
  `lua-adapter-court-1798541563` PASS; `usability-court-1798541579`/
  `-1798541585` PASS 1/1 each; `lock-court-1798541592` PASS 4/0;
  `wm-court-1798541594` PASS 2/0; `omarchy-court-1798541596` PASS 7/0;
  `test-1798541786` 602/0/47; `budget-1798541718` PASS;
  `footprint-1798541779` `budget_verdict=yes`.
- **Budget / footprint (fresh).** Authority production **42,874/43,100 SLOC**
  in 49 files (`src/session/mod.rs` raw 6,822/6,830); adapter Rust
  **4,068/4,090**; Lua shim 794/800; client presentation 3,271/3,300;
  renderer 1,936/1,980; nested presenter 1,266/1,300; deployment
  **53,415/53,800 SLOC**; authority unstripped 36,570,168/37,300,000 B;
  stripped 4,281,216/4,300,000 B; deployment stripped 5,418,488/5,430,000 B;
  adapter 2,096,352/2,500,000 B and 622,096/1,048,576 B; Hyprland adapter
  1,848,240/1,925,000 B and 515,176/536,000 B; deps 64/70/125; ready RSS
  5,524/6,144 KiB (budget), baseline 5,648/6,144 KiB (footprint); idle CPU
  0 ns / 0 ctx.
- **Non-claims / SKIPs.** Actual audio/brightness/media/screenshot effects are
  not verified; the 8 `switch:*` lid binds remain unsupported; other mouse
  buttons, horizontal wheel binds, mouse options/gestures, multi-monitor,
  physical GPU/seat/login and live real-shell wheel injection remain
  unverified.
- **Reverse if:** a physical key triggers a wheel binding, a matched axis
  leaks to the client, a locked axis leaks to ordinary clients or changes
  workspace, unmatched/horizontal/wrong-modifier/wrong-button axes stop
  passing through, or worker recovery/generation replacement loses wheel
  bindings.

## 86. Bounded named special workspaces / scratchpad toggles (D183)

- **Consumer contract.** Pinned unmodified Omarchy
  `default/hypr/bindings/tiling.lua:32-36` binds `SUPER + S` ->
  `hl.dsp.workspace.toggle_special("scratchpad")`, `SUPER + ALT + S` ->
  `hl.dsp.window.move({ workspace = "special:scratchpad", follow = false })`,
  `SUPER + code:49` -> `hl.dsp.workspace.toggle_special("qconsole")` and
  `SUPER + SHIFT + code:49` -> `hl.dsp.window.move({ workspace =
  "special:qconsole", follow = false })`. The pinned Quickshell shell consumes
  `activespecial`/`activespecialv2` (`notifications/Service.qml:143`,
  `bar/Bar.qml:1842`), `monitors[].specialWorkspace` (`notifications/Service.qml:110-116`,
  `bar/BarModel.js:658-665`) and per-client workspace id/name
  (`dock/DockModel.js:59-70`; negative ids keep special windows out of the
  dock).
- **Pure WM model (`src/core/wm.rs`).** Ten normal workspace slots `0..9` are
  unchanged; up to `MAX_SPECIAL_WORKSPACES=8` named special workspaces are
  created lazily in creation order as slots `10..17`. Names are 1..=32 ASCII
  alphanumeric/`_`/`-` (`SpecialWorkspaceName`); invalid names are rejected by
  bindings/control/adapters and a ninth distinct name is a bounded no-op
  (control returns `err special workspace limit`). At most one named special
  overlays the current normal workspace (`active_special: Option<usize>`);
  `effective_workspace()` is the active special slot or `current`.
  `WmCommand::ToggleSpecial(name)` creates and shows/hides/switches the
  overlay; `WmCommand::MoveToSpecial { window, target, follow }` moves a
  window into its per-special order/tree (implicit target resolves focused),
  with `follow=false` keeping the normal/focused workspace and `follow=true`
  showing the target special. Each special has independent order, dwindle tree,
  layout/focus memory; hidden specials are not visible, do not present pixels
  or receive focus; `focused`/`map_window` and
  focus-step/swap/directional/focus-surface paths operate on the effective
  workspace. D190 supersedes composition/visibility while a special is shown:
  `visible_windows`/`visible_with_dim` include the underlying normal
  workspace's windows dimmed below the undimmed active special windows and
  `is_visible`/`workspace_is_visible` report both current normal and active
  special workspace visible; `displayed_windows` remains the effective
  special-only set used for input routing and validate previews.
  Normal workspace switch (including relative/previous) clears the
  special overlay and is otherwise unaffected; hiding a special restores the
  normal workspace and its remembered focus. Removing/moving the last window
  out of the active special auto-hides it (no blank overlay). `layout_equal`
  includes special names/active overlay/slots/trees/focus; layout cache and
  effective scene use the effective workspace.
- **Authority status/control (`src/session/*`, `src/core/bindings.rs`).**
  `status` adds `wm_special_active` (`-` or name) and `wm_special_count`;
  `omarchy-state` adds ordered `special_entry=<slot+1>,<name>,<active>,<windows>`
  lines and emits window workspaces as slot+1 (`11..` for specials). Closed
  control commands `omarchy-toggle-special NAME` and
  `omarchy-move-window ID special:NAME [follow|nofollow]` validate name/count,
  share the WM-enabled/unlocked guard (`err locked`/`err wm disabled`) and
  window-id resolution, and dispatch the shared reducer. `inspect workspace`
  reports the displayed workspace id (`11..` when an overlay is shown), marks
  that workspace active, includes special workspace entries (`id 11..`,
  counts/order) and all special windows with `visible`/`workspace` reflecting
  the effective scene; `workspace_count` remains the normal ten. Control delta
  workspace simulation covers allocated special slots. The native binding
  vocabulary adds `toggle_special:<name>`, `move_special:<name>` (no-follow)
  and `move_special_follow:<name>`; unknown/invalid names are rejected.
- **Adapters.** Lua shim classifies the four pinned records (with identical
  `window.move` follow validation/ordering after consolidating target
  classification; 798/800 lines). Protocol `NativeAction` adds bounded
  `SpecialName` tokens `toggle_special:<name>`, `move_special:<name>`,
  `move_special_follow:<name>`. External `pikes-compat-hypr` accepts
  `hl.dsp.workspace.toggle_special("<name>")` and
  `hl.dsp.window.move({workspace="special:<name>", follow, window})` (while
  `hl.dsp.focus` special remains rejected), reports special workspaces with
  sequential synthetic negative ids (`-1`, `-2`, ...) and `special:<name>`
  names in `j/workspaces`, `j/clients`, `monitors[].specialWorkspace`, and
  emits deterministic `activespecial>>name,monitor` +
  `activespecialv2>>name,id,monitor` (`name=""`, id `0` when none), with
  `movewindowv2`/`openwindow`/client workspace identities updated for specials.
- **Recovery/lock.** All special state is authority-owned `Wm` state; worker
  SIGKILL/replacement restores the active special scene/geometry/focus and
  client connection unchanged; lock renders only the lock frame, rejects
  special control/dispatch (`err locked`) and restores the special overlay on
  unlock.
- **Tests/evidence (fresh).** Pure WM unit tests
  `special_workspace_toggle_visibility_move_and_layout_equality` and
  `special_workspace_names_bounds_cleanup_and_empty_auto_hide`;
  `tests/wm.rs::wm_special_workspace_scratchpad_toggle_move_visibility_recovery_and_lock`
  (real SHM fixtures, exact output pixels/geometry, hidden/shown, focus,
  two specials, status/inspect fields, worker recovery, lock rejection and
  restore); `tests/compat_lua_adapter.rs` 4-pinned-record translation/encode
  and invalid-name tests; `tests/hypr_ipc_adapter.rs` 4 tests incl special
  state/JSON/events/dispatch and lock refusal; real-foot
  `lua-adapter-court-1798544929` (`194 records = 55 native + 88 aliases + 51
  globals`, skipped 58 reasons
  `callback_expression:8,callback_lua:7,dispatch:28,focus_monitor:2,keys_unsupported:8,window_move:5`;
  `SUPER+ALT+S` hidden move, `SUPER+S` show/hide/restore, special worker-kill
  recovery with `LINE:abg`, `SUPER+SHIFT+1` return, `code:49` qconsole).
  `usability-court-1798545107`/`-1798545114` PASS 1/1; `wm-court-1798545014`
  2/0; `omarchy-court-1798545017` 7/0; `lock-court-1798545121` 4/0;
  `capture-court-1798545125` 1/0; `budget-1798544947`/`footprint-1798545010`
  measured revision and PASS (see `docs/decisions.md` D183,
  `docs/evidence.md` D183). D184 adds test-only real-shell consumer evidence
  (`unmodified_omarchy_shell_consumes_special_workspace_events`, recorded in
  `omarchy-court-1798546480` and `-1798546757` PASS 9/0): pinned
  `SUPER+code:49` and `SUPER+S` through the real Lua adapter produced exact
  `activespecial>>`/`activespecialv2>>` payloads and monitor JSON; unmodified
  `Bar.qml` `noteSpecial`/`consoleMonitor` consumed `activespecial` for
  `special:qconsole` and repainted only the bar band (`bar_diff=8293`,
  `outside_bar_diff=0`) before returning byte-exact baseline.
- **Real-shell consumer evidence (D184, test-only).** The pinned unmodified
  shell's `Bar.qml:92-101,1835-1848` handles `activespecial` and blends the
  clear bar to the theme background while `special:qconsole` is open;
  `notifications/Service.qml:134-158` handles both `activespecial` and
  `activespecialv2` for state refresh. `Workspaces.qml:196-213` handles
  `configreloaded`/`workspacev2`/`moveworkspacev2`/`changeworkspaceid` and
  filters non-positive ids, so it does not render special overlays or react
  visibly to scratchpad show/hide. The court observes exact show/hide events,
  adapter `j/monitors`/`j/workspaces` special identities, bar-only repaint on
  qconsole and unchanged baseline on empty scratchpad, with shell log warnings
  all 0; no production change was required.
- **Non-claims / SKIPs.** No multi-monitor special workspaces, no
  `hl.dsp.focus` to a special workspace, no arbitrary named/relative
  workspace selectors, no Hyprland special workspace rules/animations,
  gestures or `qconsole.lua` callbacks/scripts (`workspace.special_active`
  callbacks, shell slide animations; pinned Workspaces.qml does not render
  special overlays and notification Service refresh on these events is not
  UI-asserted), no physical GPU/input/seat/login. The
  native `pikes omarchy-adapter` slice reports window visibility changes but
  does not model named special workspace entries.
- **Reverse if:** a hidden special presents pixels or focus, `follow=false`
  changes normal focus, normal workspace navigation breaks or loses special
  membership, a hidden/active special leaks across lock or worker recovery,
  more than 8 specials/33-byte names are accepted, or adapter event/JSON
  identities disagree with the authority state.

## 87. Keyboard window resizing with bounded dwindle split weights (D185)

- **Consumer contract.** Pinned unmodified Omarchy
  `default/hypr/bindings/tiling.lua:67-80` declares 12 relative keyboard
  resize binds: horizontal `SUPER+code:20`/`code:21` `{x=-100,y=0}` /
  `{x=100,y=0}`, `SUPER+ALT+...` `±25` and `SUPER+CTRL+...` `±300`; vertical
  `SUPER+SHIFT+code:20`/`code:21` `{x=0,y=-100}` / `{x=0,y=100}`,
  `SUPER+SHIFT+ALT+...` `±25` and `SUPER+CTRL+SHIFT+...` `±300`; all with
  `relative=true`, no `window`, and no `locked`/`repeating` option. Pinned
  `tiling.lua:86` mouse resize (`hl.dsp.window.resize()`, `{mouse=true}`)
  remains unsupported (`window_resize`). Pinned Hyprland 0.57.2
  `Actions::resize` -> `LayoutManager::resizeTarget` ->
  `DwindleAlgorithm::resizeTarget(delta, target, CORNER_NONE)` adjusts the
  deepest ancestor split on each non-zero axis by
  `splitRatio += delta * 2 / parentExtent` clamped to `0.1..=1.9`; a child
  receives `ratio/2` of its parent extent (default ratio `1.0`).
- **Pure WM model (`src/core/wm.rs`).** `DwindleNode::Split` stores a bounded
  fixed-point `ratio` (`SPLIT_RATIO_SCALE=10_000`, default `10_000`, clamp
  `1_000..=19_000`, i.e. 5%..95% of the parent extent for the first child).
  `WmCommand::Resize { x, y }` accepts each signed axis delta in
  `-1024..=1024` with not both zero (`MAX_RESIZE_PIXELS=1024`). Focused tiled
  windows adjust only the deepest split whose orientation matches each
  non-zero axis, in place, with no new split creation, no node allocation on
  the path, and no layout cache recomputation beyond the intent bump. Lone,
  floating, fullscreen and maximized windows and axes without a matching
  split are unchanged. Changed resizes advance `layout_version`, invalidate
  the layout cache and preserve focus; invalid/over-bound/no-change commands
  return `Unchanged`. Fixed-point ratios are deterministic across equal state
  and clones; child boxes share one floating split edge and round once, so
  tiles have no gaps/overlaps and cover the work area exactly. The latent
  move-to-workspace layout-cache ordering bug (focus resolved before the
  layout version advanced) is fixed by bumping `note_layout_intent` before
  focus enforcement.
- **Bindings/adapters.** `parse_action_token` accepts canonical
  `resize:<x>:<y>` signed decimal tokens (no leading zero, no `+`, no `-0`,
  max ±1024, not both zero) and rejects malformed/over-bound values. The
  bounded Lua shim classifies `hl.dsp.window.resize` only when its first
  argument is a table with `relative == true`, `window == nil`, finite
  integer `x`/`y` within ±1024 and not both zero, emitting native
  `resize:<x>:<y>`; otherwise it records explicit `window_resize` skip
  (mouse drag/resize line 86 and non-relative/window-targeted forms). The
  adapter protocol `NativeAction::Resize` parses/encodes the same canonical
  token for all 12 pinned records. Consistent with D180, native actions never
  carry `locked`/`repeating` options: the adapter skips such records as
  `option_unsupported` and the authority rejects them as `invalid_options`;
  a pinned resize with explicit repeating/locked options is therefore
  explicitly skipped, never silently dropped or accepted unbounded.
- **Authority/recovery/lock.** Resize dispatches through the shared
  authority `WmCommand` reducer from configured native bindings and the
  configured table replaces defaults; accepted key presses are consumed,
  layout/scene status and generation advance, and clients receive new
  configure/tile geometry. Worker SIGKILL/replacement restores committed
  resized geometry, focus, pixels, connection identity and binding generation
  from authority state. Lock never dispatches or mutates resize state: keys
  route to the lock surface, WM command/layout generation/queued adapter
  counts stay unchanged, and unlocked resize resumes. Adapter restart/reload
  preserves the installed 12 native resize records.
- **Tests/evidence (fresh; `lua-adapter-court-1798548719`,
  `usability-court-1798548826`/`-1798548841`,
  `input_source` in `test-1798549003`):** pure WM unit tests
  `resize_split_ratio_geometry_clamps_and_preserves_coverage`,
  `resize_pinned_style_nested_special_and_ineligible_windows`, and
  `resize_repeated_bounded_deltas_preserve_full_coverage_and_determinism`;
  `tests/compat_lua_adapter.rs` 12-record translate/encode + bound/option
  tests; `tests/input_source.rs`
  `configured_resize_bindings_adjust_geometry_pixels_recovery_and_lock`
  (real SHM clients, exact 0/320 geometry and exact solid output pixels,
  negative/positive/±25/vertical/clamp, worker SIGKILL recovery, lock
  suppression, unlock resume); real unmodified pinned Lua court
  `lua-adapter-court-1798548719` installs `records=206 native=67 aliases=88
  globals=51 skipped=46` (`dispatch:15`, `keys_unsupported:8`,
  `window_resize:1`; no `option_unsupported`) and proves real foot
  `SUPER+code:20`/`code:21` geometry `12+141,167+141 -> 12+41,67+241 ->
  12+141,167+141`, boundary pixel oracle, worker kill preservation and
  zero adapter dispatches; `usability-court-1798548826`/`-1798548841` PASS
  1/1 each with real foot geometry/pixel oracle; `wm-court-1798548716` 2/0,
  `lock-court-1798548848` 4/0, `capture-court-1798548852` 1/0,
  `omarchy-court-1798548731` 9/0, full `test-1798549003` 613/0/49,
  `budget-1798549154` PASS, `footprint-1798549209` `budget_verdict=yes`.
- **Non-claims / SKIPs.** No floating-window keyboard resize, no
  fullscreen/maximized resize, no mouse drag/resize or pointer-grab resize, no
  window grouping, no `layoutmsg` `splitratio`/manual resize/`force_split`/
  `smart_split`/`split_bias`/`preserve_split=false`, no multi-monitor or
  mixed-DPI resize, no physical GPU/DRM/input/seat/login. Pinned resize binds
  have no `repeating` option; native+repeating repeated resize is explicitly
  rejected by D180 policy rather than implemented. No live Hyprland resize
  differential reference was run for this milestone (semantics were audited
  from pinned Hyprland 0.57.2 `DwindleAlgorithm.cpp` and the real pinned Omarchy
  Lua bindings).
- **Reverse if:** a matched resize no longer covers the work area without
  gaps/overlaps, clamps leave a zero-size tile, a floating/fullscreen window
  mutates, a locked key mutates layout/WM state or leaks to ordinary clients,
  worker recovery loses resized geometry, adapter translate skips a pinned
  resize (or accepts an over-bound/optioned one), or pinned counts/budgets
  regress.

## 88. Fenced and offset-tagged keymap transfer staging (D187)

- **Problem/root cause.** Staged keymap bytes were held separately from the
  active `KeymapDescriptor`. Input-source retirement/replacement/disconnect and
  worker-epoch fences released held input and binding state but did not reset a
  partially staged keymap transfer. A replacement source starting another
  transfer with the same total length could therefore splice old partial bytes.
  The completed sealed last-known-good descriptor was already retained
  correctly and must remain retained.
- **Trusted internal line protocol (no Wayland/public protocol change).**
  `keymap <total> <offset> <hex>` replaces `keymap <total> <hex>`. `total` is
  the decoded keymap byte count (`1..=MAX_KEYMAP_BYTES`, 256 KiB), `offset` is
  the decoded byte offset of this chunk (`0 <= offset < total`), and `hex` is
  even ASCII hex of at most 900 decoded bytes (line ≤2048 bytes). Offset `0`
  always starts a new transfer and discards any previous partial. Every
  nonzero chunk must match the staged total and the exact next expected offset
  (`offset == staged_len`). Out-of-order, duplicate, overlapping, wrong-total,
  out-of-range, oversized, odd/non-hex and post-completion chunks are rejected
  with bounded `keymap_chunk`/`keymap_offset`/`keymap_interrupted`/
  `keymap_overflow`/`keymap_hex` diagnostics, abandon that staged transfer and
  never alter the active descriptor. Only a complete transfer is structurally
  validated (UTF-8, NUL/control-free except whitespace, `xkb_keymap`/
  `xkb_symbols`, at least one recognized `modifier_map` role) and installed
  atomically, bumping `keymap_generation`/`keymap_installs` and clearing
  `keymap_last_error`. Semantic XKB compilation/validation stays with the
  external trusted producer; the authority contains no XKB engine/database.
- **Lifecycle reset.** `KeymapState::discard_pending()` clears an incomplete
  staged transfer and records one bounded `keymap_interrupted` only when a
  transfer was in progress, always retaining the active sealed descriptor.
  It is invoked on input-source retirement/replacement/disconnect/rejection
  (`release_input_source_state`/`drop_input_source`), worker-epoch fence
  (`fence_worker_input`) and session cleanup reset.
- **Senders/tests.** `src/backend/nested_worker.rs` forwards the parent
  keymap as 900-byte chunks with explicit offsets starting at 0; the usability
  court broker and input-source helpers use the same format. `session::keymap`
  unit tests cover offset start/reset, duplicate/out-of-order abandon,
  overflow, post-completion rejection and lifecycle discard retaining the
  descriptor. `tests/input_source.rs::interrupted_keymap_transfer_is_discarded_and_replacement_installs_exactly`
  kills the worker mid-transfer (partial chunks staged), asserts discard with
  bounded `keymap_rejected=1`/`keymap_last_error=keymap_interrupted`, rejects a
  same-total stale continuation, verifies the replacement installs exactly its
  own bytes via the real `SurfaceClient` keymap descriptor oracle, and covers
  post-completion, wrong-offset, duplicate-offset, offset-0 reset and exact
  completion; existing install/atomic/retention/recovery/fencing tests remain.
- **Reverse if:** an incomplete staged keymap survives source retirement/
  replacement/disconnect/worker-epoch reset, stale or out-of-order chunks can
  splice into or append to a transfer, a rejected chunk alters the active
  descriptor, or semantic XKB compilation is moved into the authority.

## 89. Derived authoritative focused, remembered-focus and visible state (D188)

- **Problem/root cause.** `inspect workspace` (and status layout/omarchy-state)
  reported `focused` from `Wm::focused_in(workspace)`, which is per-workspace
  *remembered* focus. Two workspaces could therefore each report a
  `focused: true` ordinary window (hidden workspaces included), and a locked
  session or exclusive/on-demand layer panel could still report a focused
  window even though seat keyboard input belonged to the lock/layer surface.
  Visibility was derived from `workspace == effective_workspace && !tile.empty`
  rather than accepted composed-scene membership, so lock-hidden ordinary
  windows still reported `visible: true` in control/status/omarchy state.
- **Single derived truth (no independent mutable flags).**
  `SessionState::focused_window()` derives the actual ordinary keyboard
  recipient from existing authority state: session unlocked (`control_locked`
  false and `input.lock_active` false), displayed effective-workspace WM
  focused window (`Wm::focused()`), effective seat keyboard focus equal to
  that window (`InputState::keyboard_focus()`), and effective workspace
  visible. It is `Option<SurfaceKey>`, hence at most one ordinary window is
  focused and zero is valid (locked, exclusive/on-demand layer or panel
  keyboard focus, Hyprland focus-grab/layer-popup/popup keyboard grab, empty
  workspace, hidden/unmapped window). `InputState::focused_window_for(window)`
  mirrors lock/focus-grab/popup/layer precedence for the pure validate delta
  preview. Visibility is `SessionCore::visible` membership (accepted composed
  scene: hidden workspace/special windows false, shown windows true, ordinary
  windows false under lock) and `visible_count` counts that membership.
- **Control JSON schema (`pikes-control` v7 unchanged; bounded additive
  fields).** `inspect workspace`: top-level `focus` is the actual focused window
  key or null; workspace entry field `focus` is renamed `remembered_focus`
  (per-workspace remembered focus or null); window entry `focused` is actual
  ordinary keyboard focus (at most one, zero allowed) and gains bounded
  boolean `remembered_focus` (at most one per workspace); window `visible` is
  composed-scene visibility; `visible_count` counts composed-visible windows.
  `inspect surface` `focused` is actual ordinary focus (visible already used
  `core.visible`). Validate delta: window `focused` is predicted actual focus,
  top-level `focus_before`/`focus_after` are current/predicted actual focus,
  and workspace `focus_before`/`focus_after` are renamed
  `remembered_focus_before`/`remembered_focus_after`. `status` `wm_layout`
  `focus`/`visible` bits use actual focus/composed visibility; `wm_focus`
  remains WM remembered effective-workspace focus and `keyboard_focus` remains
  actual seat focus. `omarchy-state` `focus_key`/`focus_app_hex`/
  `focus_title_hex` and window `focused` bits use actual focus; window `visible`
  uses composed visibility. `pikes inspect workspace` human output prints
  `remembered_focus=`. No protocol version, diagnose schema, new command or
  crate change.
- **Lock, layer/panel, specials and recovery.** Lock keeps its input isolation
  and now reports zero ordinary focused windows and false ordinary visibility
  while retaining remembered focus; unlock restores actual focus/visibility.
  Exclusive/on-demand layer/panel keyboard focus yields zero focused windows
  with remembered focus preserved; removing the layer restores actual focus.
  Showing a named special reports actual focus only for the shown special's
  focused window; D190 composes the current normal workspace underneath dimmed
  so its windows are `visible: true` while the special overlays it, and
  non-current normal workspaces stay hidden. Hiding restores normal
  visible/focused state while special remembered focus stays coherent. Worker SIGKILL/replacement preserves focus/visible/remembered
  reporting because all are derived from authority-owned WM, input and
  accepted scene state.
- **Compatibility.** The external Hyprland IPC adapter continues to use
  `omarchy-state` `focus_key` for `activewindowv2`/`j/clients`
  `focusHistoryID` (now actual single-window truth; focus clear emits empty
  `activewindowv2>>` as documented). `pikes omarchy-adapter` parser
  requirements (focus key names a focused visible window unless truncated)
  remain satisfied by the same derived truth.
- **Tests/evidence.** Unit `core::input::tests::focused_window_for_derives_actual_ordinary_recipient`
  (window, exclusive layer, lock/unlock, popup grab); new default integration
  `tests/focus_reporting.rs` (2 tests) covering empty/zero focus, two
  workspaces with remembered focus (at most one `focused: true` across all
  windows), hidden/special visibility and focus, exclusive layer zero focus,
  lock zero focus/false visibility, unlock restore, worker SIGKILL exact
  reporting signature, close/fallback/empty, with cross-surface invariants
  asserting `inspect workspace`, `wm_layout` and `omarchy-state` agree and no
  scenario emits two focused windows; updated
  `tests/control_plane.rs` (actual vs remembered, workspace
  `remembered_focus`, delta focused/remembered), `tests/session_lock.rs`
  (locked ordinary layout retained but `visible=false`). Fresh results in
  `docs/evidence.md` D188.
- **Non-claims / reverse if.** No physical GPU/DRM/input/seat/login.
  `wm_focus` and `keyboard_focus` status fields retain their existing distinct
  meanings; no new independent focus/visibility flag was added. Reverse if
  any surface emits two ordinary `focused: true` windows, reports a hidden/
  locked/layer-overridden window as focused, conflates remembered focus with
  actual focus, loses focus/visibility across worker recovery/lock restore,
  or breaks the pinned Hyprland IPC active-window/client semantics.

## 90. Layout-independent bounded agent text input (D189)

- **Problem/root cause.** `src/control_cli.rs::us_key_for_char` translated
  characters into fixed US keyboard positions and `input text` expanded each
  character into a separate `key` action with US keycodes/shift. On a German or
  French layout those positions produce different characters, typing was not
  atomic, only printable ASCII plus newline/tab was accepted, and unsupported
  characters were silently substituted by the US layout.
- **Resolution outside the authority and bounded wire shape.** `pikes input
  ... text STRING` resolves the payload before any socket request: it accepts
  1..=64 UTF-8 bytes, rejects empty/oversized payloads, rejects unsupported
  control characters explicitly (all controls except `\n` and `\t`; `\r` is
  rejected), rejects `--modifiers`, builds a distinct allowed character table
  in first-occurrence order plus an ordered sequence of indices encoded with
  the closed 64-symbol alphabet `A-Za-z0-9-_`, and sends **one** atomic
  `input` action `{"action":"text","keys":"...","sequence":"..."}`.
  `\n` maps to XKB `Return`, `\t` to `Tab`, and every other scalar to its XKB
  Unicode keysym name `UXXXX` (no US layout mapping and no layout engine in
  the authority). `TextInput::parse` independently validates the supplied
  wire shape: non-empty bounded table/sequence, unique characters, no
  unsupported controls, valid alphabet indices, and reconstructed UTF-8 text
  bytes ≤64; malformed/oversized/out-of-range requests reject `invalid_action`
  before dispatch/no partial delivery. The CLI also rejects empty/oversized,
  unsupported control characters and `--modifiers` locally with stderr and no
  socket request. Protocol version stays **v7** (additive closed action, new
  optional input response fields `delivery`/`acceptance`/`text_chars`, new
  `capabilities.limits.max_input_text_bytes=64`) and requests stay ≤400 bytes;
  `MAX_CAPABILITIES_BYTES` was deliberately revised 30 → 32 KiB (measured
  31,182 B, under the 32 KiB response cap) for the required schema/contract
  metadata.
- **Atomic authority transaction and safety.** The authority accepts `text`
  only with the explicit `input` capability, exact session, unlocked lock
  phase (engaging/locked/lost reject `locked` at the dispatch root), and the
  D188-derived actual ordinary focused window (`SessionState::focused_window()`
  must equal the resolved target root; exclusive/on-demand layer or panel
  focus, popup grabs, hidden/locked/remembered focus reject `not_focused`),
  plus a live keyboard object on that connection (`no_target` otherwise). In
  one synchronous event-loop dispatch it synthesizes a deterministic compact
  ONE_LEVEL XKB keymap for the resolved character table on reserved input
  keycodes `0x300..=0x33f` (XKB keycodes `0x308..`, below the reserved
  pseudo-keycodes `0x3fd/0x3fe`), with `type="ONE_LEVEL"` (`modifiers=None`)
  and a dedicated never-pressed modifier key for the structural `modifier_map`
  check; it validates/seals the descriptor with existing
  `KeymapDescriptor::new` structural bounds (no XKB compiler/layout engine and
  no change to the active `KeymapState` generations/descriptor). It sends the
  temporary keymap descriptor and deterministic modifiers `(0,0,0,0)` only to
  the focused client connection's `wl_keyboard` objects (never global keymap
  replacement; other clients are untouched), delivers every sequence keycode
  as press+release with increasing nonzero serials, then restores the active
  human keymap descriptor and the real current authority modifier state to
  those same keyboards before returning. Authority `InputState`
  modifiers/keys_down/buttons are never mutated: held physical keys and
  modifiers survive, physical typing after injection uses the human layout,
  and lock cannot interleave mid-payload because the transaction is one
  synchronous authority dispatch. A partial protocol-send failure triggers
  best-effort keymap/modifier restoration to all target keyboards and returns
  `state_rejected`; no success is reported without completed dispatch.
- **Delivery vs acceptance and redaction.** Responses keep `input_action=text`,
  `status=dispatched`, `dispatched=true`, counted `dispatched_events` and the
  pre-dispatch content/geometry/hierarchy generations, and explicitly add
  `delivery=dispatched|none`, `acceptance=unconfirmed` (all input responses) and
  `text_chars=N`. The journal records only action kind `text`, outcome and
  `window_id`; status/diagnose/journal/events never contain raw text,
  keymap bytes or keycodes. Human CLI output prints `delivery=`,
  `acceptance=` and `text_chars=`.
- **Tests/evidence.** Default `tests/text_input.rs` drives the real CLI/control
  path under compiled `xkbcli` `us`/`de`/`fr` keymaps with a real SHM client
  keymap/modifier/key oracle for `yz r@example.com {a}/b-c`, `ß ü @ €` and
  mixed punctuation/Unicode `a"b\\c{}/[]<>@€😀` (plus reserved keycodes
  `0x300+index`, ONE_LEVEL temporary keymap contents, restored human descriptor
  bytes, held-shift preservation, physical typing, malformed/oversized/control
  rejection with zero delivery, lock engaging/locked `locked` refusal,
  exclusive-layer `not_focused`, worker SIGKILL recovery and headless
  `no_target`); `session::keymap` unit compiles the generated payload keymap
  with real `xkbcli compile-keymap`; `core::control` unit covers Unicode
  encode/roundtrip and malformed actions; `tests/agent_input.rs` covers the
  updated atomic CLI text response; `usability_court` proves exact real GTK3
  3.24.52, Qt6 6.12.1 and foot 1.29.0 observed logs/PTY bytes under all three
  layouts plus physical-layout probes, lock refusal unchanged app log and
  scoped oracle keymaps. Chromium is explicitly **SKIP**: the pinned primary
  image has no chromium binary/package and the optional browser layer was not
  built (no package additions). GtkEntry/QLineEdit are single-line (newline
  mapping is exercised at keymap/Return level; terminals receive raw UTF-8 and
  Return/Tab as terminal keys). No physical GPU/DRM/input/seat/login claim.
- **Reverse if:** any human layout changes delivered text, text is expanded
  into per-character requests, temporary keymap/modifiers leak to other
  clients or are not restored (including on failure/lock), held physical
  state is mutated, unsupported/oversized payloads are substituted or
  partially delivered, lock engaging/locked or non-focused/exclusive-layer
  targets receive delivery, or application acceptance is claimed.

## 91. Dimmed underlying workspace beneath active special workspace (D190)

- **Consumer contract / pinned evidence.** Pinned Omarchy
  `default/hypr/qconsole.lua` (v4.6.3, commit
  `470ba00c2fc246eaa5903863d9a81c48225687e1`) describes qconsole as a "dimmed
  overlay that drops down over whatever workspace you are on" (L1-4), sets
  `decoration.dim_special = 0.6` (L35-39), workspace rule
  `special:qconsole` with `gaps_in = 0`, `gaps_out = { top = 0, right = side,
  bottom = below, left = side }`, `no_border = true` (L56-65), single-window
  box rule `share = 0.5`, `box = 2`, `alone() = tiled <= 1` (L7,13,74-82),
  `tall = floor(height * share)`, `wide = min(width, tall * box)` if alone
  else `width`, `side = floor((width - wide) / 2)`, `bottom = floor(height -
  tall)` (L112-118) and fallback `cover(0, 0)` (L147). Pinned
  `default/hypr/looknfeel.lua:160` sets
  `hide_special_on_workspace_change = true` with general gaps 5/10, border 2,
  active `33ccff`, inactive `595959`. Pinned Hyprland
  `src/render/Renderer.cpp` (commit `11cbc6c5...`) renders normal-workspace
  windows, then a full-screen black rect with alpha `decoration:dim_special`,
  then special-workspace windows, then Top/Overlay layers (layer 0/1
  Background/Bottom dimmed, Top/Overlay not dimmed); `Monitor.cpp` sets
  dim to `dim_special` while active and `0` otherwise, keeps both special and
  normal workspace visible, and focuses the last focused special window on
  show / last focused normal window on hide. `bindings/tiling.lua:32-36`
  binds `SUPER+S`/`SUPER+ALT+S` (scratchpad) and `SUPER+code:49`/
  `SUPER+SHIFT+code:49` (qconsole) unchanged.
- **Pure WM model (`src/core/wm.rs`).** `SPECIAL_DIM_ALPHA: u8 = 153`
  (`round(0.6 * 255)`) is the bounded dim alpha for a displayed special.
  `visible_with_dim()` returns normal-workspace windows (current workspace,
  tiled then floating, dim `153`) followed by active-special windows (tiled
  then floating, dim `0`) — regular-layer overlay z-order; `visible_windows()`
  is the composed regular-layer scene membership and `window_dim()` returns
  `153` only for current-normal-workspace windows while a special is active
  (else `0`). `special_dim()` returns `153` while any special is active for
  Background/Bottom scene layers (Top/Overlay stay `0`). `displayed_windows()`
  is the effective-workspace-only set used for input routing/hit-testing and
  validate previews; `focused()`, `is_obscured_in`, `is_focusable_in`,
  `fallback_focus_in`, layout/tree/focus-step/swap/directional paths remain on
  the effective workspace, so focus stays on the special's actual window and
  hidden normal windows never receive focus/input. `workspace_is_visible(ws)`
  is true for the effective workspace and, while a special is active, also for
  `current`; `is_visible` follows workspace visibility. Hidden specials stay
  not visible/presented/unfocused; empty-active-special auto-hide, hide focus
  restoration, normal workspace navigation and layout/equality/cache inclusion
  are unchanged.
- **qconsole geometry/border (`src/core/wm.rs`).** For the
  `special:qconsole` workspace, `workspace_work_area` returns the pinned
  panel: `tall = area.height / 2`, `tiled <= 1 ? wide = min(area.width,
  tall * 2) : wide = area.width`, `side = (area.width - wide) / 2`, rect
  `(area.x + side, area.y, wide, tall)` (top-anchored, `gaps_in = 0`);
  `workspace_border_size` is `0` (no border). Scratchpad and normal workspaces
  keep global `gaps_in`/`gaps_out`/border. Floating qconsole windows use the
  existing bounded floating rect with 0 border; floating scratchpad windows
  keep their floating geometry across show/hide. Multi-monitor scale/transform,
  reserved strips beyond the single usable area, slide animations
  (`qconsole.lua:200-201`), `workspace.created` agent seeding (L26-30) and a
  general window-rule engine are NOT implemented.
- **Scene/renderer contract.** `LayerMeta`/`Layer` gain bounded `dim: u8`
  (0..=255) computed by the authority from `Wm::window_dim` for placed WM
  layers and `Wm::special_dim` for Background/Bottom layers (`0` for special
  windows, Top/Overlay layers, lock/unmanaged/capture paths). The software
  renderer darkens each layer pixel by `round(c * (255 - dim) / 255)` per RGB
  channel with output alpha forced `FF` for XRGB, dims premultiplied ARGB
  pixels before blending, dims border colors and dims the empty background by
  the maximum layer dim; the GL worker dims imported pixels when
  `LayerMeta.dim != 0`, and layer-content equality includes `dim` so a dim
  change recomposes. This per-layer dim matches the pinned full-screen black
  overlay for opaque normal/special windows, backgrounds and Top/Overlay
  layers; semi-transparent ARGB compositing order is a bounded deviation from
  a single post-composite black rect (unverified for Omarchy clients). No new
  diagnose schema field (76 unchanged); internal worker IPC version v7 -> v8
  (`LAYER_RECORD_LEN` 96->100, `ARENA_LAYER_RECORD_LEN` 112->116,
  `PRESENT_PAYLOAD_LEN` 72->76, `PRESENT_ARENA_PAYLOAD_LEN` 88->92; `dim`
  encoded as u32 and decoded with `u8::try_from`, rejecting >255 as
  `invalid dim`).
- **Visibility/focus/lock/recovery truth.** While a special is shown,
  `visible`/`visible_count` include the dimmed underlying normal workspace
  windows and the special windows; `focused` remains at most one window (the
  special's actual focused window), normal windows keep remembered focus and
  become actually focused again on hide. Lock replaces the composed scene with
  the lock frame (`dim = 0`), so no ordinary/special pixels leak; unlock
  restores the dimmed composition. Worker SIGKILL/replacement restores the
  exact dimmed composition (pixel-exact dimmed underlying + undimmed special)
  and the original client connection can commit subsequent frames; Quickshell
  `activespecial`/`activespecialv2` events and adapter state are unchanged.
- **Tests/evidence.** Unit `special_workspace_toggle_visibility_move_and_layout_equality`,
  `special_workspace_qconsole_geometry_matches_pinned_rule` and
  `special_workspace_names_bounds_cleanup_and_empty_auto_hide`; real-SHM
  `tests/wm.rs::wm_qconsole_dimmed_underlying_composition_geometry_recovery_and_lock`
  and updated `wm_special_workspace_scratchpad_toggle_move_visibility_recovery_and_lock`;
  `tests/focus_reporting.rs` updated for composed visibility; real-foot
  `tests/lua_adapter_court.rs` (dimmed pixel oracle, qconsole geometry,
  hide-restore byte-exact, move back); real-shell `tests/omarchy_court.rs`
  (qconsole dimmed underlay/outside-bar diff); fresh results in
  `docs/evidence.md` D190.
- **Reverse if:** the underlying normal workspace is absent or undimmed while a
  special is shown, dim differs from `153` (`0.6`) or leaks onto special/Top/
  Overlay/lock layers, qconsole geometry/border diverges from the pinned rule,
  underlying normal windows receive focus/input or a second `focused: true`
  window appears, lock leaks ordinary/special pixels, worker recovery loses
  the dimmed composition or original connection, or empty toggle/hide focus
  restoration/navigation/Quickshell events regress.

## 92. Closed `activewindow`, `activeworkspace` and `cursorpos` queries (D191)

- **Consumer contract / pinned evidence.** Pinned Omarchy v4.6.3
  (`/usr/share/omarchy`, commit `470ba00c2fc246eaa5903863d9a81c48225687e1`)
  scripts query: `bin/omarchy-hyprland-window-transparency-toggle:7`
  `activewindow -j` `.address`; `window-minimize:12` `.address`/`.workspace.id`;
  `window-width:17,21,25,81,115` `.class`/`.initialClass`/`.title`/
  `.workspace.id`/`.size[0]`/`.address`; `window-pop:11` `.pinned`/`.address`;
  `window-tiled-fullscreen-toggle:7-8` `.fullscreenClient`;
  `workspace-layout-toggle:23` `activeworkspace -j` `.id`;
  `workspace-layout-current:10` `.id`/`.tiledLayout`;
  `omarchy-capture-region:128,162` plain `hyprctl cursorpos` parsed as
  `${pos%,*}` and `${pos#*, }` (Hyprland `"x, y"`); and
  `omarchy-tray-context-menu:77` `cursorpos -j` `.x`/`.y`. Unmodeled forms
  remain rejected.
- **Authority additive state.** `src/session/status.rs::omarchy_state_text`
  emits authority-owned `InputState::pointer_position()` as bounded signed
  `pointer_x`/`pointer_y` after `focus_title_hex` (`v=1` additive; no new
  state/command/status/diagnose field; diagnose field_count remains 76). The
  external adapter requires both keys, accepts only optional `-` plus digits,
  range-checks `MAX_POINTER=4096`, and rejects malformed/missing values.
- **Adapter request socket (`j/activewindow`, `j/activeworkspace`,
  `j/cursorpos`, `cursorpos`).** `j/activewindow` returns the focused client
  object using the shared `push_window_json` shape (`address:"0x<window_id>"`,
  `title`, `class`, `initialClass`, `initialTitle`, `pid:0`, `workspace:{id,name}`,
  `monitor:0`, `at`, `size`, `floating`, `fullscreen`, `fullscreenClient`,
  `pinned:false`, `tags:[]`, `hidden:false`, `mapped:true`,
  `focusHistoryID:0`, `stableId`), or `{}` when no window is focused.
  `j/activeworkspace` returns the active normal workspace using the shared
  `push_workspace_entry`/`workspace_stats` shape identical to the matching
  `j/workspaces` entry (`id`, `name`, `monitor:"HEADLESS-1"`, `monitorID:0`,
  `windows`, `hasfullscreen`, `tiledLayout:"dwindle"`). `j/cursorpos` returns
  `{"x":<i32>,"y":<i32>}`; plain `cursorpos` returns `"<x>, <y>"` with
  exactly one comma and space. Unknown/malformed/control/oversized requests
  retain `unknown request`/`invalid request`.
- **`hyprctl` shim (`src/compat_adapter/hyprctl.rs`,
  `src/bin/pikes-compat-hypr.rs`).** `-j activewindow`/
  `-j activeworkspace` require `-j` (before or after, single command word)
  and forward the closed socket requests. `cursorpos` accepts optional `-j`
  before or after exactly one word and forwards `cursorpos`/`j/cursorpos`.
  Responses are bounded by `shim_request` (64 KiB, control chars rejected) and
  validated again: JSON object shape for `-j`, strict signed `"{x}, {y}"`
  numeric plain form; invalid responses/extra args/duplicate flags/unknown
  forms exit nonzero with bounded stderr and empty stdout. Plain
  `activewindow`/`activeworkspace` remain rejected; `binds`, `layers`,
  `getprop`, `instances`, `switchxkblayout`, `reload`, `eval`, `configerrors`,
  `plugin`, `--instance`, `monitors all`, and other unmodeled forms remain
  rejected. `request_complete` recognizes all four new exact request strings.
- **Tests/evidence.** Unit `pikes-compat-hypr` 19/0 (exact activewindow
  object/`{}`, activeworkspace shape, cursorpos JSON/plain, malformed pointer
  state/requests, response validation); `tests/hypr_ipc_adapter.rs` 4/0
  (real authority pointer `synthetic-pointer-move 42 84` -> plain `42, 84` and
  JSON `{"x":42,"y":84}`, initial `-1, -1`, activewindow alpha/beta and
  empty, activeworkspace after switch, shim forwarding/refusals/cached reads,
  lock reads); `tests/omarchy_commands.rs` 4/0; `tests/focus_reporting.rs`
  2/0; real-shell `omarchy-court` 9/0; full `test` 622/0/49; `budget` PASS;
  `footprint` PASS; `compat-behavior` OPEN 9/0 exit 3 intentional. Fresh IDs
  in `docs/evidence.md` D191.
- **Non-claims / reverse if.** Closed query serialization only: no general
  `hyprctl`, no plain activewindow/activeworkspace, no `getprop`/`eval`/
  `plugin`/`layers` or end-to-end stock script action claim, no physical
  pointer/seat/login, no full shell/drop-in certification. Reverse if
  activewindow diverges from the focused client entry or emits an object when
  unfocused, activeworkspace diverges from `j/workspaces`, cursorpos forms
  disagree with authority pointer state or fail the pinned plain parser, the
  shim accepts malformed/control/oversize responses or unmodeled plain forms,
  lock reads mutate state, or existing queries/events/lock/recovery regress.

## 93. Scripted Omarchy working-day acceptance court and renderer dim-background damage (D192)

- **Court contract (`tests/working_day_court.rs`).** One bounded `#[ignore]`
  summary test `omarchy_working_day_court_summary`, invoked only via
  `./lab/run working-day-court` (offline pinned image,
  `--test-threads=1`, timeout 1200 s). It exercises real unmodified
  consumers against the production software-headless authority and writes and
  prints a bounded `working-day-court-summary.txt` containing header fields
  (`version=1`, `backend=software-headless`, `output=320x240`,
  `scope=software-headless-only`, `lab_memory_ceiling=16g`, version and claim
  labels), totals (`scenarios_total/pass/skip/blocked/fail`, `elapsed_ms`) and
  one line per scenario with `scenario=... result=PASS|SKIP|BLOCKED
  claim=pikes_only|differential_reference`, independent oracle names, and no
  raw pixels or secrets. The test asserts zero FAIL and the expected PASS /
  SKIP / BLOCKED counts; absent capabilities must emit SKIP/BLOCKED with an
  observed reason, never PASS.
- **Scenario oracles.** Real consumer proof: foot PTY exact byte streams
  (function keys/control sequences/numeric keypad), GTK3/Qt6 fixture logs
  (typing/Delete/Home/End/selection/arrows), DE/FR keymap exact Unicode/AltGr
  bytes and restoration, `pikes control input text` under US/DE/FR with
  physical layout probes, two real foot terminals with D185 geometry and
  boundary pixel oracle plus D188 focus/remembered/visible truth;
  pinned `SUPER+S` scratchpad and `special:qconsole` D190 dimmed underlay
  (exact `dim_color(153)`), panel geometry `40,0,240x120` and byte-exact hide
  restore; worker SIGKILL during active foot preserving connections, window
  state, keymap generation and exact frame with detection/recovery timings;
  lock input isolation/text refusal/unlock resume; unmodified pinned
  Quickshell 0.3.2 shell with `pikes-compat-hypr` + `pikes-compat-lua`
  (5 layers, usable `0,26,320,214`, workspace/special events, `SUPER+SPACE`
  overlay geometry and pixel diff, stock clipboard history text plus
  `wl-paste` roundtrip), private `hyprctl` shim read queries
  (`activewindow`/`activeworkspace`/`cursorpos` plain+JSON), and real Lua
  adapter reload (valid generation/alias execution, malformed keeps
  last-known-good, restore).
- **Renderer dim-background damage contract.** When a scene transition changes
  the maximum `LayerMeta.dim` across layers (e.g. showing or hiding an empty
  special workspace) even if layer order/per-layer damage rects are otherwise
  unchanged, the presentation worker must treat the full output as damaged and
  recompose background pixels outside layer rects with the new dim state
  (`src/backend/worker.rs::finish_scene`; background dim stays the maximum
  layer dim as consolidated in `src/backend/software.rs`). Showing an empty
  special must dim the background to `dim_color(BACKGROUND, 153)`; hiding must
  restore the exact undimmed frame. Regression:
  `tests/renderer_dim_recompose.rs::special_dim_background_damage_recomposes_full_frame`.
- **Evidence / non-claims.** Fresh D192 artifacts, 18/3/5/0 scenario counts,
  two deterministic runs, budget/footprint and affected courts are in
  `docs/evidence.md` D192. All PASS lines are `claim=pikes_only`
  software-headless 320x240 slice evidence. Browser, file manager,
  notifications/portal, screenshot tools, logind/idle inhibitors, theme live
  apply, physical GPU/DRM/seat/login and a live paired Hyprland reference are
  SKIP/BLOCKED with exact reasons; `differential_vs_hyprland` is BLOCKED and no
  Hyprland parity is claimed.
- **Reverse if:** the court artifact omits or mislabels any scenario, an
  oracle stops being independent, max-dim changes stop damaging/recomposing
  background pixels, special hide leaves stale dimmed pixels, or any listed
  real-consumer, recovery, lock, shell, clipboard, hyprctl or Lua-reload
  contract regresses.

## 94. Persistent external Lua callbacks/timers/queries/actions and universal clipboard (D193)

- **Ownership and boundary.** No Lua engine, interpreter, clipboard payload or
  arbitrary command execution is added to the authority. All config
  evaluation, callback invocation, timers, window-query projections and
  tag-rule matching remain in the separate external `pikes-compat-lua`
  process (with the single pinned `src/compat_adapter/hl_shim.lua` and a
  std-only bounded rule matcher in `src/compat_adapter/rule_match.rs`). The
  authority accepts only bounded typed `key <token> <mods> <keycode>
  <down|up>` lines over the trusted adapter socket outside an install
  transaction; it never interprets Lua, rules, titles, classes or clipboard
  contents.
- **Persistent runtime protocol (`--serve`).** The adapter starts the shim
  with `--serve` after the existing one-shot config evaluation and keeps the
  child alive behind a bounded stdin/stdout line channel (max runtime line
  4096 B, bounded channel depth 64, bounded stdout sink; overflow/EOF kills
  and drops the runtime). The shim emits `serve_ready` when loaded, accepts
  `state <v2 bounded snapshot>` and `call <event> <callback-id> <payload>` /
  `call <callback-id>` / `fire <callback-id>` lines, and executes callbacks
  under `pcall`. D200 replaces the historical v1 state line with the bounded
  v2 monitor/workspace/window payload described in §101; `hl.on` records
  only the closed event allowlist (`on\t<event>\t<id>`, max 128) and executes
  registered events with marshalled objects, while unallowlisted names are
  deferred/counted. Callback capacity is 128; timer capacity is 32 with
  integer timeout 1..=60000 ms, `oneshot` and `repeat`, and a 64-action
  per-invocation cap; malformed runtime lines are rejected/counted
  (`action_rejected`, `timer_rejected`, `protocol_error`), duplicate active
  key tokens and unknown keys/mods are rejected, and errors are logged as
  bounded `event callback_error id=N` (with optional allowlisted `event=...`)
  without raw Lua messages, titles, classes or text.
- **Reload semantics and last-known-good.** A reload builds and validates a
  candidate runtime/translation and installs it atomically only after the
  authority acknowledges the binding table. On malformed/hostile config the
  old persistent runtime and its bindings remain live (last-known-good,
  including callbacks/timers), and an explicit `event reload_error reason=...`
  is logged. On an accepted swap the old runtime process group is killed and
  its pending timers are dropped (`event runtime_swap old_timers=N`); quit or
  adapter drop kills the child process group. Runtime `hl.config` remains
  no-authority-effect and bumps/emits `runtime_config_ignored` (zoom
  callbacks therefore cannot claim configuration success).
- **Live window query and rule-derived tags.** On callback/timer/event
  dispatch the adapter takes one bounded `omarchy-state` snapshot and sends
  one bounded v2 state line (max 48 KiB; monitor/workspace/special arrays and
  15 comma-separated window fields with hex-encoded strings; §101) with the
  active window id (`-` when unfocused/locked/layer focus) and records
  containing address/id, class, title, workspace id/name, geometry, floating/
  fullscreen/pinned flags, visibility and derived tags. D200 exposes live
  `get_active_window`, `get_window`, `get_windows({tag|class|title})`,
  `get_workspace`, `get_workspace_windows`, `get_workspaces`,
  `get_active_workspace`, `get_active_monitor`, `get_monitors` and
  `get_monitor` (truthful empty/nil when locked/no-WM/absent; single
  `HEADLESS-1` only). `hl.get_active_window()` returns nil when no ordinary
  focused toplevel exists; `hl.get_window(id)` matches a numeric id or
  `0x<address>`. `hl.window_rule` emits bounded `rule` records (match
  `class`/`title`/`initial_title`/`tag` and action `tag`
  `+name`/`-name`; other match keys count `window_rule_unsupported` and emit
  no rule). The adapter compiles rules with a closed full-match PCRE subset
  (literals, `.`, `*`, `+`, `?`, `|`, `(...)`, `(?:...)`, `[...]` ranges/
  negation, `^`, `$`, `\d`/escaped literals; reject `{m,n}`, lookaround and
  unsupported escapes; pattern <=1024 B, <=512 nodes, 8192-step budget,
  bounded match output) and derives tags for the active window (e.g.
  `terminal*` from pinned `apps/terminals.lua`). Authority-owned tags/pin/
  rule effects are used through D196/D199; dynamic workspace-mode rules
  remain deferred/ignored.
- **Closed key-state and window dispatch.** `hl.dispatch(hl.dsp.send_key_state(
  {mods, key, state}))` remains the key-state runtime dispatch kind: shape
  must have exactly `mods`, `key`, `state`; `mods` is a nonempty space-separated
  subset of `SHIFT` (1), `CTRL` (4), `ALT` (8), `SUPER` (64), `key` is one of
  `A`(30)/`C`(46)/`V`(47)/`X`(45), and `state` is `down` or `up`. The shim
  emits `action key_state <token> <mods-mask> <keycode> <down|up>`; the
  adapter maps the local token to a monotonic authority token and writes the
  bounded line; unmatched/stale ups are dropped/rejected without affecting
  current held keys. D200 additionally accepts only the closed callback
  window/focus dispatch kinds in §101 (`focus`, `window.tag/center/move/
  resize/float/fullscreen`), mapped to existing closed authority ctl commands
  with bounded results. Other dispatch kinds are rejected with bounded
  `action_rejected reason=dispatch_kind` records.
- **Authority key-state contract.** The adapter socket parses `key` only
  outside an open install transaction (a concurrent key line is rejected and
  counted without poisoning the pending install), validates a nonzero decimal
  token (<=20 digits), allowed nonzero modifier mask, supported non-axis
  evdev keycode 1..=1023, and `down|up`; syntax-valid requests enter a
  bounded queue (max 16, excess counted `dropped`), with counters
  `adapter_key_queued`, `adapter_key_dropped`, `adapter_key_rejected` and
  status `adapter_key_pending` (held entries, max 8). A `down` is rejected on
  duplicate token, already-held keycode or full held table. Delivery requires
  `--wm` enabled, lock inactive/unlocked/input unlocked, and a live ordinary
  mapped toplevel **or** mapped layer surface with keyboard targets. The
  authority sends explicit temporary modifiers computed from the requested
  mask to that connection's keyboards (it never merges physical held
  modifiers such as the physically held SUPER), sends the key press/release
  with direct keyboard protocol serials, and never mutates `InputState`
  `keys_down`/modifiers or `wm` key state. Serial grants use clipboard-only
  provenance (`KeyboardKeyRelease`) for selection authorization and **do not**
  authorize popup grabs. Held entries carry a 1000 ms deadline and are
  auto-released (key release + restore current physical modifiers) on `up`,
  deadline timeout, lock engagement, focus change/loss, target surface/client
  loss, or adapter disconnect; an `up` must match the held token, keycode and
  modifiers else it is rejected. No clipboard data flows through the
  authority.
- **Universal clipboard proof.** Pinned `default/hypr/bindings/clipboard.lua`
  (`SUPER+A/C/V/X`, `o.universal_paste`, 50 ms one-shot up timer,
  terminal-tag detection) and `default/hypr/apps/terminals.lua` (`+terminal`)
  are executed by the real adapter against the production authority:
  `usability-court` proves real GTK3 copy observed by real `wl-paste`
  (`hello`), real `wl-copy` sentinel pasted into the GTK entry
  (`paste-sentinel`) through pinned `SUPER+V`, exact foot terminal paste bytes
  (`terminal-paste`) via synthetic `CTRL+SHIFT+V` with terminal rule tag, no
  stuck synthetic modifiers (`keys_down=0`, `modifiers_active=0`,
  `adapter_key_pending=0`), and ordinary physical typing after; it also proves
  lock refusal (`send_key_state` rejected while locked with no leak to lock
  client/GTK), adapter kill between down/up auto-release, reload cancelling a
  pending old timer, malformed reload retaining the live runtime, hostile
  `error(...)` bounded/redacted with subsequent callback success, and an
  infinite-loop callback timing out while authority input stays responsive.
  `working-day-court` includes the same universal clipboard scenario.
- **Explicit deferred non-claims.** D200 closes allowlisted single-output
  event callbacks and `get_windows({tag|class|title})` (§101); still
  deferred/counted are multi-output/layer/startup events (`monitor.*`,
  `layer.*`, `workspace.move_to_monitor`, `hyprland.start`), workspace-mode
  callbacks requiring runtime `workspace_rule`/dynamic config, runtime
  `hl.config`/`hl.exec_cmd`/`hl.animation` effects, arbitrary Lua/eval in
  the authority, `hyprctl dispatch o.universal_paste` routing (closed by
  D195, §96), `jis.lua` `KP_Add`/`asciicircum`, real IME/Fcitx, Hyprland
  C++ plugin ABI, XWayland, and physical GPU/DRM/seat/login. Bounded
  callback-table/timer/event/action limits and the closed event/key/mod/
  action sets are cooperative external-adapter limits, not a general Lua
  permission sandbox for hostile arbitrary config.
- **Evidence / reverse if.** Fresh D193 counts, real-app/foot/GTK clipboard,
  timer, lock, adapter-loss, looping-callback and budget/footprint evidence are
  in `docs/evidence.md` D193 and `docs/decisions.md` D193. Reverse if the
  pinned callback binds stop installing/executing, `send_key_state` accepts
  keys/mods outside the closed set or mutates physical state/popup grabs,
  synthetic keys outlive lock/focus/adapter-loss/deadline, universal
  clipboard stops working with real `wl-clipboard`/GTK3/foot, malformed
  reload drops the last-known-good runtime, or any deferred item is claimed
  without tests.

## 95. Pinned Omarchy window-script dispatch closure (D194)

- **Closed Hyprland dispatch forms.** The external `pikes-compat-hypr`
  adapter keeps the typed, bounded surface and adds: checked signed integer
  fields (`FieldValue::Int(i32)`, optional `-` plus ASCII digits, overflow/
  malformed rejected); focused-window omission for `hl.dsp.window.float`,
  `hl.dsp.window.fullscreen`, `hl.dsp.window.fullscreen_state` and
  `hl.dsp.window.resize` (resolved from the authority snapshot `focus_key`
  join; rejected when no focused window exists); closed
  `hl.dsp.window.fullscreen_state({ internal = 0, client = 0|1|2[, window] })`
  and legacy closed expression `fullscreenstate 0 0|1|2` mapping client
  2/1/0 to `FullscreenMode::Fullscreen`/`Maximized`/`None` and emitting
  `omarchy-set-fullscreen <window_id> none|maximized|fullscreen`; closed
  `hl.dsp.window.resize({ x = <int>, y = <int>, relative = true[, window] })`
  requiring `relative = true`, non-zero `|dx|,|dy| <= 1024`, a valid tracked
  target equal to the snapshot focused window id, and emitting
  `omarchy-resize-window <window_id> <dx> <dy>`. `fullscreen` still toggles
  only `mode = "fullscreen"`; `float on/off` remain idempotent no-ops based on
  snapshot floating state; `set_prop no_anim`, `move`, `close`, focus,
  workspace, special and existing refusals are unchanged. Absolute/float/
  relative=false/zero/overflow/missing/extra fields, non-focused resize
  targets, unknown addresses and legacy `resizeactive` are rejected with
  bounded errors. `hyprctl.rs` remains a one-expression argv forwarder:
  pinned quoted expressions (`hl.dsp.window.float({ action = "off" })`,
  `hl.dsp.window.fullscreen_state({...})`,
  `hl.dsp.window.resize({...})`, `hl.dsp.focus({...})`) work end-to-end;
  `-i`/`--instance`, `-j dispatch`, extra args and unquoted multiword legacy
  dispatch argv fail closed without spawning/evaluating anything.
- **Authority command contract.** `omarchy-set-fullscreen WINDOW_ID
  none|maximized|fullscreen` and `omarchy-resize-window WINDOW_ID DX DY`
  reject malformed usage/id/mode/delta, `--wm` disabled, locked
  (`wm_control_ready`), unknown window, and (resize) any target not equal to
  the authoritative `wm.focused()` (`err window not focused`), mutating no
  state on any error. Success replies `ok wm-set-fullscreen <id> <mode>` and
  `ok wm-resize-window <id> <dx> <dy>`. `omarchy-set-fullscreen` targets an
  explicit tracked window like existing `omarchy-toggle-fullscreen`; resize
  is focused-only for this slice. The pure reducer adds
  `WmCommand::ResizeWindow { window, x, y }` delegating to the D185
  `resize_target_in` split-ratio path (focused-only wrapper, ±1024 bounds,
  deterministic layout/cache invalidation, floating/fullscreen/maximized/
  lone/inactive-axis unchanged); fullscreen mode reuses existing
  `Wm::set_fullscreen_mode`. Existing lock isolation, special-workspace
  handling, focus/visibility takeover, expected ledger/layout determinism and
  worker-epoch SIGKILL recovery semantics are preserved; `src/session/mod.rs`
  raw lines are unchanged.
- **Pinned consumer evidence.** Verified lines in the pinned Omarchy fixture
  (`470ba00c2fc246eaa5903863d9a81c48225687e1`):
  `bin/omarchy-hyprland-focus-app:21-34` (clients `class`/`initialClass`/
  `initialTitle`/`focusHistoryID` + `hl.dsp.focus({window=...})`),
  `bin/omarchy-hyprland-window-tile:8-12` (float off explicit/omitted window;
  hint notification at :16-20), `bin/omarchy-hyprland-window-tiled-fullscreen-toggle:7-15`
  (`activewindow -j` `.fullscreenClient` + fullscreen_state 0/2 + legacy
  fullscreenstate fallback), `bin/omarchy-hyprland-window-width:16-18,53-70`
  (`activewindow`/`clients` `.size[0]` + relative resize + restore loop;
  unguarded notification at line 88 and 43/50). Real unmodified scripts run
  in `working-day-court` (`pinned_window_scripts result=PASS claim=pikes_only`)
  with real foot 1.29.0 windows and the private `hyprctl` shim: focus moves
  to `foot-two` with `focusHistoryID=0`; tile (no-address and explicit)
  restores exact tiled geometry with exit 0; fullscreen toggle enters
  `0,0,320x240`/`fullscreenClient=2`, survives presentation-worker SIGKILL
  recovery with layout/state/adapter reads preserved, then restores exact
  tiled geometry/`fullscreenClient=0` and gap pixels; `fullscreen_state`
  client 1 yields maximized `10,36,300x194` and client 0 restores; width save
  writes the `141` state file then fails only at notification, while restore
  exits 0 through real resize dispatches and restores width/geometry `141`.
  Notification effects are an explicit BLOCKED line
  (`window_width_notification`); full script success is not claimed for save.
- **Evidence / non-claims.** Fresh D194 artifacts, default tests (629/0/50),
  focused adapter/authority/core tests, real-script court (working-day
  20/3/6/0 across 29 scenarios, two runs), usability/omarchy/Lua/lock/wm/
  capture courts, budget (authority 43,848/44,200 SLOC; adapter Rust
  5,733/5,750; deployment 55,992/56,300; Hyprland stripped 539,856/550,000 B
  with documented measured revision) and footprint are in `docs/evidence.md`
  D194 and `docs/decisions.md` D194. Explicit non-claims: no window-rule/tag/
  pin state; no legacy `resizeactive` or unquoted multiword hyprctl dispatch;
  no absolute/floating/fullscreen/maximized or non-focused resize; no
  notification/user-bus effect; `fullscreenClient` JSON remains boolean-
  derived (`2` for any non-None mode) while maximized mode is verified by
  authority geometry; no diagnose schema change (`field_count=76`); no
  differential Hyprland parity, physical GPU/DRM/seat/login or full stock
  certification.
- **Reverse if:** pinned scripts stop executing through the shim; omitted
  window picks a non-focused/missing window or accepts non-focused resize;
  fullscreen_state accepts `internal != 0`/mis-maps 0/1/2; resize accepts
  zero/over-±1024/absolute/unknown/non-focused targets; new commands mutate
  state while no-WM or locked; worker SIGKILL loses fullscreen/geometry;
  notification failure is reported as success; or any deferred item is
  claimed without tests.

## 96. Closed `o.universal_paste` dispatch through installed callback action (D195)

- **Closed shim symbol and protocol v4 (bumped to v5 by D206).** The single external Lua shim
  (`src/compat_adapter/hl_shim.lua`) inspects the global `o` table only after
  successful pinned config load; when `o.universal_paste` is a function it
  interns it with the existing `alloc_callback` and emits exactly one closed
  record `symbol\tuniversal_paste\t<id>`. No other symbol name is emitted;
  missing/non-function means the action is unavailable; candidate reload
  replaces the shim report so old mappings clear; malformed/duplicate/zero/
  out-of-range ids fail closed in the parser. D195 introduced private adapter
  protocol **4**: `hello 4`; D206 bumps it to **5**: `hello 5` (v3/v4 ->
  `err unsupported_protocol`) with staged reload/activate/active activation
  (§107);
  `ShimReport.universal_paste: Option<u32>` is parsed strictly (exact three
  tab fields, only `universal_paste`, nonzero u32 <= `MAX_CALLBACKS`,
  duplicate/unknown/malformed rejected). Translation emits closed
  `ActionAlias { alias: "<prefix>-u", command: encode_callback_target(id) }`
  and `encode_install` writes `action universal_paste <alias>` before `end`;
  the installed ack carries optional `action=0|1` (absent = false; mismatch
  with the pending action is `Inconsistent`). `AliasBook` keeps the action
  alias separate: matching success swaps it, rejected ack retains
  last-known-good, accepted install without a symbol clears it, and
  uncertainty blocks dispatch lookup. Adapter logs add
  `action_symbol=universal_paste|-`, `install_ok ... action=0|1` and
  `status ... action=0|1`.
- **Authority storage, last-known-good and bounded dispatch.** The authority
  adapter bridge stores at most one bounded installed alias
  (`Option<String>`; no command strings) and only the closed enum
  `AdapterAction::UniversalPaste` (`label()` = `universal_paste`). During a
  staged install only, `action universal_paste <alias>` is accepted
  (`no_install`, `duplicate_action`, `invalid_action`, `invalid_alias` for
  length >64 or `validate_alias` failure); accepted install swaps the alias
  and appends ` action=1` only when present; rejected installs keep the
  previous mapping; disconnect and connection replacement clear it; `status`
  exposes `adapter_action_installed=0|1`. `dispatch_action` returns
  `adapter_disconnected` (counted in `adapter_dispatch_dropped`),
  `action_unavailable` or `adapter_busy`, otherwise queues through the
  existing bounded `dispatch_alias` (`dispatch <alias>\n`) path and updates
  `adapter_dispatch_queued`/`dropped`; authority input never blocks.
- **Closed control and Hyprland IPC mapping.** Authority control adds only
  `omarchy-adapter-action universal_paste`: malformed usage -> `err usage:
  omarchy-adapter-action universal_paste`; any other action -> `err invalid
  adapter action`; then `wm_control_ready()` (`err wm disabled` / `err
  locked`); success `ok adapter-action universal_paste\n`; bounded failures
  `err adapter action unavailable`, `err adapter disconnected`, `err adapter
  busy`. The Hyprland IPC adapter accepts only the exact trimmed expression
  `o.universal_paste` -> authority line `omarchy-adapter-action
  universal_paste`; `o.universal_paste()`, `o.universal_paste extra`,
  `o.universal_paste2` and `hl.dsp.send_key_state(...)` remain rejected;
  `hyprctl.rs` stays an unchanged single-expression forwarder so
  `hyprctl dispatch 'o.universal_paste'` works through the private shim. No
  arbitrary action, alias or name is accepted from control or IPC.
- **Real pinned consumer evidence.** `working-day-court` scenario
  `universal_paste_script` runs real unmodified
  `/usr/share/omarchy/bin/omarchy-clipboard-paste-text --universal` against
  production Pikes + `pikes-compat-lua` + `pikes-compat-hypr`:
  `working-day-court-1798571887`/`-1798571907` PASS **21 PASS / 3 SKIP /
  6 BLOCKED / 0 FAIL across 30 scenarios**. Real GTK3 entry receives exact
  `script-gtk-text` (`event callback_dispatch`, `mods=4 keycode=47
  state=up`, `adapter_key_pending=0`, `keys_down=0`, `modifiers_active=0`,
  bindings 213/95); invoking the script locked exits 0 (swallowed hyprctl
  refusal) with unchanged GTK log, no callback, no queued dispatch and no
  lock-client keys, and unlock restores focus; presentation-worker SIGKILL
  preserves `adapter_connected=1`, `adapter_action_installed=1`,
  `bindings_generation=1`, records 213 and connections; real foot receives
  exact `script-foot-text` via terminal-tag `mods=5 keycode=47 state=up`;
  direct real Hyprland IPC request `dispatch o.universal_paste` returns `ok`
  and delivers exact `ipc-foot-text`; physical `z` appends afterwards;
  measured `key_state_ops=6`, no stuck modifiers. Default tests
  `test-1798571930` 633/0/50; `lua-adapter-court-1798571435` PASS
  (213/67/95/51 skipped 39); `usability-court-1798571476`/`-1798571696`
  PASS; `omarchy-court-1798571595` 9/0; `lock-court-1798571689` 4/0;
  `wm-court-1798571691` 2/0; `capture-court-1798571692` 1/0;
  `budget-1798571535` PASS (authority 43,951/44,200; adapter Rust
  5,834/5,950 with deliberate measured revision 5,750 -> 5,950; Lua shim
  1,144/1,160; deployment 56,196/56,300) and `footprint-1798571811`
  `budget_verdict=yes`, all oom_kill=0.
- **Non-claims / reverse if.** Plain/`--shift-insert`
  `omarchy-clipboard-paste-text` depend on absent `wtype` and remain
  BLOCKED/SKIP; no other script symbol/action, no arbitrary alias/name, no
  clipboard image/sweep/persist, no `jis.lua`/IME, no `hl.on` execution,
  no workspace modes/runtime `hl.config`/authority rule-tag-pin effects, no
  diagnose schema change (`field_count=76`) and no differential Hyprland/
  physical/full-certification claim. Reverse if the shim emits any
  arbitrary/duplicate symbol, protocol accepts malformed/unknown symbols or
  failing to reject old hello 3, alias book fails to swap/clear/invalidate
  correctly, authority
  accepts action outside install or arbitrary alias/command or dispatches
  locked/no-WM/uninstalled/disconnected or blocks input, IPC/control accepts
  any other action name, pinned script `--universal` stops delivering exact
  GTK/foot/IPC bytes or leaks locked keys, worker SIGKILL loses the mapping,
  or any deferred item is claimed without tests.

## 97. Authority-owned window tags and bounded pre-map placement policy (D196)

- **Closed shim rule allowlist.** `src/compat_adapter/hl_shim.lua` emits one
  16-field tab record per `hl.window_rule`/`o.window` rule:
  `rule\tclass\ttitle\tinitial_title\ttag\t<tagprop>\tfloat\tcenter\tsize\tmove\tfullscreen\tmaximize\tborder\tno_initial_focus\ttile\tunsupported`.
  Match keys are closed to `class`, `title`, `initial_title`, `tag`; any other
  match key increments `window_rule_unsupported` +
  `window_rule_unsupported_match_<key>` and drops the rule. Properties are
  closed to `tag` (single `+name` or `-name`), `float`, `center`, literal
  `size={w,h}`, literal `move={x,y}`, `fullscreen`, `maximize`,
  `border_size=0..20`, `no_initial_focus` and `tile=true`. String expressions
  in size/move are counted `size_expression`/`move_expression`; every other
  property is counted by closed reason (`pin`, `idle_inhibit`, `opacity`,
  `rounding`, `no_shadow`, `no_anim`, `keep_aspect_ratio`, `no_screen_share`,
  `no_focus`, ...) and never approximated. Limits: `MAX_WINDOW_RULES=512`,
  `MAX_RULE_FIELD_BYTES=1024`, tags <=8/32/120 bytes, size 1..4096, move
  +-16384, border 0..20, unsupported <=4096; malformed/control/out-of-range
  fields fail closed. Load log lines: `event lua_loaded ... rules=N
  rules_rejected=N` and `event rule_unsupported total=N reasons=...`.
- **Ordered adapter evaluation.** `src/compat_adapter/policy.rs` compiles
  rules through the existing closed whole-string `rule_match.rs` matcher and
  evaluates synchronously against the first-commit class/title (no generic
  regex engine or expression evaluation in the authority). Rules apply in load
  order: tags accumulate (`+name` adds/dedups, `-name` removes; stored with
  trailing `*`), `match.tag` matches tags accumulated by earlier matching
  rules, `tile=true` forces tiled, and each other property (float, center,
  size, move, fullscreen/maximize mode, border_size, no_initial_focus) is
  last-matching-rule-wins; unsupported counts from matching rules sum. Invalid
  tag specs/matcher failures reject the rule and count `rules_rejected`.
- **Private adapter policy wire (v4 extension).** The existing bounded
  adapter socket uses handshake v5 (`hello 5`; v4 at D196, bumped by D206);
  an adapter without the new
  optional `cfg window.rules <n>` capability never receives policy queries and
  maps default immediately. D196 adds closed bounded lines:
  `policy? <token> <generation> <workspace> <class-hex> <title-hex>`
  (authority -> adapter) and `policy <token> <generation> <tags-hex> <float>
  <center> <size> <move> <mode> <border> <focus> <unsupported>` (adapter ->
  authority, exactly 12 whitespace fields). Tokens/generations are nonzero
  u64 decimal <=20 digits; workspace 1..32; class/title are UTF-8 hex without
  control chars and <=64/<=128 bytes (`-` empty); tags are comma-joined hex
  with <=8 valid tags and <=120 bytes; size `WxH` 1..4096, move `XxY`
  +-16384, mode 0/1/2, border 0..20 or `-`, focus 0/1, unsupported <=4096.
  `cfg window.rules <n>` (0..512) is accepted only inside a staged install,
  rejected as `invalid_config` otherwise, and never mutates `WmConfig`.
  Adapter logs `event policy token=... gen=... tags=... unsupported=...` and
  `event policy_request_rejected`/`policy_result_rejected`/
  `policy_result_write_failed`; authority counts `adapter_rules`,
  `adapter_policy_requests/ok/coalesced/malformed/stale/unsupported/
  replies_dropped`, `adapter_policy_pending` and
  `adapter_policy_fallback_<timeout|disconnected|malformed|stale|reload|full|
  locked|client|queue_full>`.
- **Pending-map contract and fallback.** A new toplevel's first commit is
  staged as one bounded `PendingMap` (surface key, connection, layer/snapshot,
  frame callbacks, token, bindings generation, 200 ms deadline, hierarchy
  flag) only when WM is enabled, unlocked, no lock active and the adapter has
  active rules (`connection && rule_count > 0`); it is not mapped, presented or
  configured until a validated reply or cancellation. Max 4 pending maps; a
  same-key commit coalesces (completes old callbacks/releases old snapshot,
  counts `coalesced`); capacity/queue/encode failure maps default immediately
  (`Full`/`QueueFull`). No adapter/rules/locked maps default tiled+focused
  immediately. A reply applies only if token matches a pending map, generation
  matches both pending and live adapter generation, the session is unlocked
  with no lock active and the adapter connection is active; otherwise
  `Stale` fallback maps default. Malformed lines (`Malformed`), 200 ms deadline
  expiry (`Timeout`, integrated in `next_timeout`/`process_timers`), lock
  engagement (`Locked`, cancels without mapping, completes callbacks/releases
  snapshots, exact lock frame preserved), client unmap/destroy/remove (`Client`,
  snapshot released), accepted adapter install/reload (`Reload`) and adapter
  disconnect (`Disconnected`) cancel/fall back deterministically. The event
  loop never blocks on adapter delays; input/lock/responses/frame callbacks
  remain responsive.
- **Atomic policy application and authority state.** On accepted reply the
  authority maps inside a WM candidate transaction via
  `Wm::map_window_with_policy_in`: authority-owned tags,
  floating/tiled placement, explicit floating rect (`size` clamped to usable
  area; `move` relative to area origin then clamped inside; `center` centered
  in area), border override (per-window inset and border ring; fullscreen
  suppresses ring), `no_initial_focus` only when another focused window
  exists, and initial `FullscreenMode` via the existing
  `WmCommand::SetFullscreenMode` reducer (explicit fullscreen clears other
  fullscreen windows on the workspace). `WindowMeta` stores tags/size/move/
  center/border/mode so layout determinism, split weights, D188 focus/visible/
  remembered truth, D190 special overlay, capture policy, foreign-toplevel/dock
  identity, lock isolation and worker-SIGKILL recovery are preserved. Layout
  equality compares the full metadata; float toggle invalidates layout cache.
- **State/status/JSON contract.** `omarchy-state` emits optional
  `window_tags=<conn>:<surf>,tag...` immediately after `window_meta` only when
  tags are non-empty; the strict 4-field `window_meta` parser is unchanged.
  Adapter state parses optional `window_tags` strictly (must follow matching
  `window_meta`, <=8 tags/<=120 bytes, valid charset, dedup) and uses authority
  tags (no adapter-side duplicate derivation). Hyprland `j/clients` and
  `j/activewindow` JSON include a truthful `tags` array from authority state
  and `pinned:false` (pin unsupported). `status` exposes `adapter_rules`,
  `adapter_policy_pending` and the policy counters/fallbacks above.
- **Evidence / non-claims.** `test-1798573611` 639/0/50;
  `working-day-court-1798573302`/`-1798573711` PASS **22/4/6/0 across 32
  scenarios** with real GTK3/foot geometry+tag+border pixel oracles, real
  pinned config + closed test rules (`rules=81`, `rule_unsupported total=56`),
  worker-SIGKILL preservation and honest SKIP for expressions/pin/idle/opacity/
  titlebar fields; `lua-adapter-court-1798573481` PASS (`adapter_rules=74`,
  pinned 213/67/95/51 skipped 39); `usability-court-1798573598`/
  `-1798573701`, `omarchy-court-1798573494` 9/0, `lock-court-1798573583` 4/0,
  `wm-court-1798573587` 2/0, `capture-court-1798573596` 1/0; budget/footprint
  PASS with documented measured revisions. Explicit SKIPs: monitor-relative
  expressions, pin, idle_inhibit, no_screen_share/no_focus, opacity/rounding/
  no_shadow/no_anim/keep_aspect_ratio, xwayland/content/float/fullscreen/pin
  match keys, dynamic workspace modes, `get_windows({tag})`, plugin/titlebar
  fields, distinct initial-title tracking; no diagnose schema change
  (`field_count=76`). Reverse if any unsupported rule is approximated, any
  bound/token/generation/session/lock validation is bypassed, the event loop
  blocks on the adapter, pending maps map before validation/lock cancellation,
  callbacks/snapshots leak on cancel, authority tags/geometry do not survive
  worker SIGKILL, or JSON/state reporting is not truthful.

## 98. Stock minimize-to-dock and dock restore (D197)

- **Closed `window.tag` dispatch.** `src/compat_adapter/hypr_ipc.rs` accepts
  only `hl.dsp.window.tag({ tag = "+name"|"-name", window = <window ref> })`
  with required `+`/`-`, a bounded valid tag name 1..=32 ASCII
  alphanumeric/`_`/`-`/`.`/`*`, and optional `window` ref resolving to the
  focused snapshot window; malformed/missing sign/empty/oversized/bad-char/
  duplicate/extra fields/unknown window are rejected. It emits exactly
  `omarchy-tag-window <window_id> +|-name`.
- **Authority tag command/reducer.** `src/session/control.rs` adds closed
  `omarchy-tag-window WINDOW_ID +/-NAME` (usage/`err invalid window id`/
  `err invalid window tag`/`err unknown window`/`err wm disabled`/`err
  locked`/`err window tag limit`; success `ok wm-tag-window <id> +|-name`).
  `src/core/wm.rs` adds `WmCommand::TagWindow` (owned `String`, `WmCommand`
  is `Clone`, not `Copy`) and `tag_window_in`/`validate_window_tag` using D196
  bounds (`MAX_WINDOW_TAGS=8`, `MAX_TAG_BYTES=32`, `MAX_TOTAL_TAG_BYTES=120`):
  add dedups, absent remove is a successful no-op, overflow is explicit and
  non-mutating, tags change no geometry/focus and appear in authority
  `omarchy-state`/Hypr JSON `tags`/activewindow. Explicit-address normal and
  `special:<name>` `window.move` with `follow` remain the D183/D196 closed
  reducer reused for `special:minimized` hide/restore.
- **Bounded `hyprctl eval` template.** `src/compat_adapter/hyprctl.rs`
  accepts only `eval <template>` where the normalized template is exactly the
  pinned `omarchy-hyprland-window-minimize` focus-without-warp Lua text
  (<=512 bytes, exact lines/indentation, one digits-only non-zero workspace
  id <=4 digits) and translates it to the existing closed dispatch
  `hl.dsp.focus({ workspace = "N" })` -> authority `omarchy-workspace N`.
  Pikes never warps the pointer so `cursor.no_warps` semantics hold
  inherently; no Lua is evaluated in shim/adapter/authority. All other eval
  strings, wrong arg counts, `-j` eval, CR/control/newline outside the exact
  template, injected trailing code and oversized text are rejected with
  bounded stderr; direct IPC `eval ...` remains invalid/unknown.
- **Special-workspace event ordering.** A named special workspace newly
  present with `windows > 0` in the next snapshot emits
  `createworkspacev2>>-<id>,special:<name>` before move/active events; newly
  appearing empty specials keep the activespecial-only contract. This keeps
  real Quickshell workspace tracking clean for `special:minimized`.
- **Evidence / non-claims.** `working-day-court-1798575045`/
  `-1798575219` PASS **23/5/6/0 across 34** with new
  `minimize_dock_restore` (real pinned minimize/dock scripts, authority and
  JSON tags, hidden `special:minimized`, exact `12,38,296x190` geometry and
  restored interior pixels, eval focus return, worker-SIGKILL preservation,
  multi-window exact restore, old-tag replacement from workspace 2, lock/
  malformed bounded refusal, `dock_glass_sync` honest SKIP);
  `test-1798575248` 643/0/50; `budget-1798575297` PASS with measured Hyprland
  adapter and deployment stripped binary ceiling revisions documented in
  `lab/budgets.env`; `footprint-1798575358` `budget_verdict=yes`; courts
  `lua-adapter-court-1798575068`, `omarchy-court-1798575076` 9/0,
  `lock-court-1798575167` 4/0, `wm-court-1798575172` 2/0,
  `capture-court-1798575175` 1/0, `usability-court-1798574981`/
  `-1798574997`. Explicit SKIP/not-claimed: general eval/Lua/expressions,
  pointer warp, external dock glass/restart-hyprctl, shell-config refresh
  side effect, window-pop/transparency/group/titlebar, monitor-relative
  rules, differential/physical/full certification; no diagnose schema change
  (`field_count=76`). Reverse if any non-closed tag/eval is accepted, tag
  bounds/idempotence/truth fail, geometry/focus/tags do not survive worker
  SIGKILL, or real minimize/dock restore/tag/workspace oracles diverge.

## 99. Stock Hyprland window groups (D198)

- **Pinned consumer and closed vocabulary.** `/usr/share/omarchy/default/hypr/bindings/tiling.lua:88-106`
  binds `hl.dsp.group.toggle()` (1), `hl.dsp.window.move({ out_of_group =
  true })` (1), `hl.dsp.window.move({ into_group = "l"|"r"|"u"|"d" })`
  (4), `hl.dsp.group.next()` (3), `hl.dsp.group.prev()` (3) and
  `hl.dsp.group.active({ index = 1..5 })` (5), all with no options. The shim
  accepts only those shapes and classifies them as closed native payloads
  `group_toggle`, `group_next`, `group_prev`, `group_move_out`,
  `group_active:<1..8>` (1-based, single digit) and
  `move_into_group:<left|right|up|down>`; extra/unknown fields, missing/non-
  boolean `out_of_group`, non-direction `into_group`, non-integer/
  out-of-range/leading-zero/empty active index and options fail closed as
  explicit skips. `protocol.rs` parses/wire-encodes only this set (range
  checked before subtract) and `core/bindings.rs` maps it into `WmCommand`
  (`GroupToggle`, `GroupNext`, `GroupPrev`, `GroupActive(0-based)`,
  `GroupMoveOut`, `MoveIntoGroup(Direction)`) with closed validation; there
  is no Lua/eval/arbitrary dispatch in the authority and no runtime
  `hyprctl`/Lua group dispatch addition (not used by pinned consumers).
  Pinned real config installs **230 records = 84 native + 95 aliases + 51
  globals, 22 skipped** (`callback_expression:8,dispatch:3,focus_monitor:2,
  keys_unsupported:8,window_resize:1`; no `option_unsupported`).
- **Authority WM model (`src/core/wm.rs`).** Each workspace owns bounded
  ordered groups (`MAX_GROUPS_PER_WORKSPACE=8`, `MAX_GROUP_MEMBERS=8`) with
  ordered members and one active member; membership is tiled-only. One
  dwindle tree leaf represents a group cell and always names the active
  member (`replace_leaf` on active change preserves exact geometry). Inactive
  members retain stable order/window metadata (tags/flags/workspace/focus
  memory) but have zero layout rect, are filtered from `visible_windows`,
  `displayed_windows`, `is_visible`, configure and input focus, and never
  become focused by fallback; D188 at-most-one actual focus/visibility and
  D190 special dim/overlay semantics are unchanged. `GroupToggle` creates a
  group on an ungrouped tiled focused window (single-member groups are
  permitted for active-group map joining) and disassembles all members into
  deterministic tiled cells on a grouped window; new tiled maps join an
  active focused group up to the member bound (overflow stays independent);
  `GroupNext/Prev` cycle with wrap; `GroupActive` selects a bounded member;
  `MoveIntoGroup(direction)` finds the directional neighbor, creates a group
  with an ungrouped neighbor or joins an existing target group (bounds
  enforced) and makes the moved window active; `GroupMoveOut` detaches the
  active member and re-tiles it anchored to the remaining group/cell. Float,
  workspace move and close detach membership; any group reduced to at most
  one member collapses. Explicit `FocusWindow` on a hidden member activates
  it first. Groups are pure authority state, so they survive presentation-
  worker replacement/SIGKILL exactly; session lock rejects native group
  bindings and leaves group state untouched.
- **Session/real-client evidence.** `tests/wm.rs` real SHM clients +
  configured adapter bindings + trusted input source prove exact
  `320x240` group cell vs `160+160` split solid-color pixels, hidden/config/
  focus truth, cycle/active/move-in/out, worker SIGKILL recovery of group
  membership/active member/original-connection frames and lock frame/key-
  route isolation. `tests/usability_court.rs` and
  `tests/working_day_court.rs` real unmodified foot + real pinned Lua adapter
  + trusted input prove exact `12,12,296x216` grouped geometry vs
  `12+141,167+141` split, background-gap pixel oracle, typed PTY active-
  member (`foot_a`/`foot_b`) focus oracle, worker-SIGKILL pid/frame/logic
  preservation and restore, with explicit `window_grouping_visual` SKIP for
  unrendered group chrome/animations/plugins.
- **Evidence / non-claims.** `lua-adapter-court-1798576860` PASS;
  `usability-court-1798576301`/`-1798576682` PASS;
  `working-day-court-1798576313`/`-1798576691` PASS **24/6/6/0 across 36**;
  `omarchy-court-1798576969` 9/0; `lock-court-1798577062` 4/0;
  `wm-court-1798577063` 2/0; `capture-court-1798577064` 1/0;
  `test-1798576715` 647/0/50; `budget-1798576775` PASS and
  `footprint-1798576786` `budget_verdict=yes`, all `oom_kill=0`,
  `memory.max=17179869184`. Explicit SKIP/not-claimed: group titlebar/
  groupbar visual decoration/animations/plugins, runtime `hyprctl`/Lua group
  dispatch, arbitrary dispatch/eval, drag/mouse group visuals, multi-monitor/
  workspace-mode grouping, differential/physical/accelerated certification;
  no diagnose schema change (`field_count=76`). Reverse if any malformed/
  extra group payload is accepted, bounds/collapse/focus/visibility invariants
  fail, inactive members compose or receive input, group state does not
  survive worker SIGKILL/lock, or pinned real-client geometry/pixel/focus
  oracles diverge.

## 100. Stock pop-out window workflow: pin, absolute floating geometry and bounded dispatch batch (D199)

- **Consumer contract (`bin/omarchy-hyprland-window-pop`).** The pinned
  script reads `hyprctl activewindow -j` `.pinned`/`.address`; its primary
  path sends one `hyprctl --batch` request containing closed
  `hl.dsp.window.float({ action = "toggle" })`,
  `hl.dsp.window.resize({ x = width, y = height })` (absolute size),
  `hl.dsp.window.center({ window = ... })` or `hl.dsp.window.move({ x, y })`
  (absolute position), `hl.dsp.window.pin({ window = ... })`,
  `hl.dsp.window.alter_zorder({ mode = "top" })` and
  `hl.dsp.window.tag({ tag = "+pop" })`. Success is one `ok` output line per
  command (total==count and ok==count); partial/zero ok is failure. The
  pinned path un-pins via `pin`, float toggle and `tag = "-pop"`.
- **Authority pin/geometry/z-order model (`src/core/wm.rs`).** `WindowMeta`
  owns a bounded `pinned` flag requiring a floating non-fullscreen window;
  pinning tiled/fullscreen is rejected with no mutation and toggling float
  off clears pin. Pinned windows remain visible on every workspace on the
  single output and compose above regular layers
  (tiled < floating < fullscreen < pinned), are undimmed by an active special
  overlay, remain in their home workspace order/focus membership and survive
  clone/worker recovery, `layout_equal` and lock isolation. Absolute floating
  geometry reuses the D196 `float_size`/`float_move`/`float_center` override:
  resize takes checked width/height 1..=16384 clamped to the usable area;
  move takes checked |x|,|y|<=16384 as absolute output coordinates clamped
  inside the usable area; center clears move and centers within the usable
  area; only floating non-fullscreen targets are accepted. `alter_zorder
  top|bottom` reorders a floating non-fullscreen window deterministically in
  its workspace stacking order (pinned stays in the pinned tier). Existing
  border inset/layout geometry is unchanged.
- **Closed control commands.** No-WM/locked state returns `err wm disabled`/
  `err locked`; unknown/malformed targets, invalid bounds, invalid pin action
  or z-order mode and tiled/fullscreen targets return bounded `err ...` lines
  with no mutation. Accepted commands are exactly
  `omarchy-pin-window WINDOW_ID [toggle|on|off]`,
  `omarchy-float-resize WINDOW_ID WIDTH HEIGHT`,
  `omarchy-float-move WINDOW_ID X Y`,
  `omarchy-float-center WINDOW_ID` and
  `omarchy-alter-zorder WINDOW_ID top|bottom`, routed through the shared
  `WmCommand` reducer. `omarchy-state` adds forward-compatible
  `window_pin=KEY,0|1` after the unchanged 4-field `window_meta`/optional
  `window_tags`; Hyprland `clients`/`activewindow` JSON reports truthful
  `pinned:true|false`.
- **Adapter/batch closure.** `hypr_ipc.rs` accepts only closed
  `hl.dsp.window.pin({ window?, action="toggle"|"on"|"off" })`,
  absolute `resize({ window?, x, y })`, absolute `move({ window?, x, y })`,
  `center({ window? })` and `alter_zorder({ window?, mode="top"|"bottom" })`
  (window optional -> focused snapshot window; malformed/extra fields,
  non-positive/oversized sizes, out-of-range coordinates and unknown
  windows rejected). `hyprctl` multi-call shim adds non-JSON
  `--batch "dispatch EXPR ; ..."` for at most 16 bounded chunks (each
  expression parsed by the same closed dispatch parser), emitting one
  `ok`/bounded error line per command, while preserving `-j --batch
  getoption` blank-line JSON output; structural/mixed/oversized/too-many
  chunks fail nonzero with empty stdout. Stock legacy fallback dispatch
  forms are not accepted by the closed shim (SKIP); rule `pin = true`
  remains counted unsupported in the D196 policy slice; the Lua shim line
  count is unchanged.
- **Evidence.** `working-day-court` real pinned script scenario `window_pop`
  (`working-day-court-1798577966`/`-1798578295`, 25/7/6/0 across 38) proves
  batch `6/6 ok`, default `2,28,316x210`, explicit `42,62,196x116`, pin/tag/
  floating/JSON truth, visible exact pixels on workspace 2, worker-SIGKILL
  frame/state preservation, unpin exact tiled/pixel restore, lock refusal
  and bounded malformed batch; `tests/hypr_ipc_adapter.rs` adds real SHM +
  shim coverage; pure WM/adapter unit tests cover bounds, visibility,
  stacking, z-order and batch parsing. `test-1798578080` 651/0/50;
  `budget-1798578355` PASS and `footprint-1798578353`
  `budget_verdict=yes`, all oom_kill=0, `memory.max=17179869184`. Explicit
  non-claims: legacy fallback forms, rule pin effects, visual animations/
  borders/shadows, pointer drag/resize, multi-monitor pinned coordinates,
  arbitrary eval/dispatch, diagnose schema change (`field_count=76`),
  differential/physical/full certification.

## 101. Persistent Lua event callbacks, live queries and closed runtime dispatch (D200)

- **Event allowlist and registration contract (`hl.on`).** The external
  single-file shim `src/compat_adapter/hl_shim.lua` accepts `hl.on(event,
  callback)` only for the closed allowlist `window.open`, `window.destroy`,
  `window.move_to_workspace`, `window.update_rules`, `window.active`,
  `window.fullscreen`, `workspace.special_active`, `workspace.created` and
  `config.reloaded`, with a function callback and at most 128 total event
  registrations. Matching registrations emit bounded `on\t<event>\t<id>`
  records and receive event payloads; duplicate/out-of-range ids are
  rejected. Non-allowlisted event names (monitor/layer/startup/multi-output
  events actually present in the pinned config) are counted as deferred
  (`event_deferred`, `event_deferred_<name>`) and never executed; malformed
  registrations and runtime `hl.on` are rejected/counted. Each callback runs
  under `pcall`; the shim reports only `done <id> ok|error|missing`, and the
  adapter records bounded `event callback_done id=N status=ok event=<name>
  ok=N error=N`, `callback_error id=N event=<name> error=N`,
  `callback_missing` and `callback_queued` lines without raw Lua messages,
  titles, classes, payloads or text. The authority-facing adapter control
  protocol remained v4 at D200 (`hello 4`; D206 later bumps to v5); the v2
  state line is the
  private paired adapter-to-shim format and its shim output/record assertions
  were updated together in tests.
- **Bounded event generation and ordering (`state.rs` + adapter).** Snapshot
  diff logic is shared between the Lua and Hyprland adapters. Only while event
  callbacks are registered does `pikes-compat-lua` poll `omarchy-state` at a
  fixed 100 ms interval; the first snapshot is a baseline (no startup opens).
  Ordered diff events are `config.reloaded` (session restart also emits
  destroys first; output geometry/workspace/scale change emits reload),
  `workspace.created` (named/occupied normal then special workspaces),
  `window.destroy`, `window.move_to_workspace`, `window.update_rules`
  (floating/pinned/tags changes), `window.open`, `window.active` (window or
  `-`), `window.fullscreen`, and `workspace.special_active` (`ws=-` when
  inactive / active special id + monitor flag). At most 64 diff events per
  poll and 64 pending event callbacks are queued (`events_dropped count=N
  reason=limit|locked`); locked/no-WM snapshots drop event callbacks and
  suppress effects (`callback_dropped reason=locked`). An accepted reload
  swaps the runtime, clears/cancels old callbacks/timers/queues, resets the
  baseline and enqueues one `config.reloaded`; a worker SIGKILL preserves the
  adapter baseline/state. Callbacks arriving while another callback is in
  flight wait in a bounded 16-entry FIFO arrival queue, preserving ordered
  action pairs such as clipboard key down/up.
- **Bounded v2 state and live query contract.** The adapter sends
  `state 2\t<active-id|->\t<locked>\t<wm>\t<monitor 9 fields packed>
  \t<workspaces>\t<specials>\t<windows>` (max 48 KiB; window records 15
  comma-separated fields with hex-encoded strings). The shim projects:
  - monitor: `id=0`, `name` (`HEADLESS-1`), `description`, `x/y/width/
    height`, `scale`, `transform`, `refreshRate`, `focused`, `active_workspace`,
    `special_workspace`, `reserved{top,left,right,bottom}`, `is_mirror`;
  - workspace: `id`, `name`, `empty`, `visible`, `monitor{id,name}`;
  - window: `address`, `id`, `class`, `title`, `workspace{id,name}`, `at{x,y}`,
    `size{width,height}`, `floating`, `fullscreen`, `pinned`, `tags`,
    `visible`.
  Queries `get_active_window()`, `get_window(id|0xaddress)`,
  `get_windows(filter)` (only `tag` exact or `name*`, `class`, `title`;
  unsupported filter keys count `query_filter_unsupported` and return `{}`),
  `get_workspace(id_or_name)`, `get_workspace_windows(id_or_name)`,
  `get_workspaces()`, `get_active_workspace()`, `get_active_monitor()`,
  `get_monitors()` and `get_monitor(name)` return truthful nil/empty objects
  when locked/no-WM/absent; no second monitor or fabricated field is
  returned, and event argument objects use the same projections.
- **Closed callback dispatch and authority mapping.** Within callbacks
  `hl.dispatch` accepts only `send_key_state` (D193 contract) plus:
  `focus({window})`/`focus({workspace})`; `window.tag({window, tag=
  "+/-name"})`; `window.center({window})`; `window.move({window, workspace=
  "<slot>"|"special:<name>", follow?})` or `window.move({window, x, y})`;
  `window.resize({window, x, y, relative?})`; `window.float({window,
  action="toggle"|"on"|"off"})`; `window.fullscreen({window, mode=
  "fullscreen"|"maximized", action="toggle"|"set"|"unset"})`. Target
  windows come from the bounded snapshot address lookup; every shape rejects
  extra/missing/malformed fields, out-of-slot workspaces, invalid special
  names and bounds (`tag` length/characters, `|xy|<=16384`, relative resize
  nonzero `|v|<=1024`, absolute `1..=16384`). The shim emits only bounded
  `action window <op> ...`/`action focus_window|focus_workspace ...` lines
  with at most 64 actions per callback (`action_rejected reason=limit`). The
  adapter maps them to existing closed authority ctl commands
  (`omarchy-tag-window`, `omarchy-move-window`, `omarchy-float-move`,
  `omarchy-float-center`, `omarchy-resize-window`, `omarchy-float-resize`,
  `omarchy-toggle-float`, `omarchy-toggle-fullscreen`, `omarchy-set-fullscreen`,
  `omarchy-focus-window`, `omarchy-workspace`) and sends each through the
  bounded trusted ctl socket with a deadline, logging only `event
  window_action op=<op> result=ok|rejected|noop|error` and refreshing the
  snapshot after accepted effects. Locked/no-WM/unknown-window/unsupported
  targets are refused with bounded results and no mutation. Runtime
  `hl.config` stays `runtime_config_ignored`; `hl.exec_cmd`,
  `hl.workspace_rule` and `hl.animation` emit counted `runtime_ignored
  kind=...` and have no authority effect; unknown dispatch kinds remain
  `action_rejected reason=dispatch_kind`.
- **Evidence and non-claims.** Real pinned-config and custom real-Lua proof
  in `lua-adapter-court-1798579868` (pinned `records=230 native=84 aliases=95
  globals=51 skipped=22`; events `unique_events=8 registrations=12 deferred=11`;
  pinned qconsole/pop callbacks ok; live queries; closed dispatch exact GTK3/
  Qt6/foot geometry/tags/pixels; lock; worker SIGKILL; hostile redacted
  callback) and `working-day-court-1798579825`/`-1798580033` (`lua_event_
  callbacks` PASS, **26/8/6/0 across 40**, `workspace_modes_callbacks` SKIP).
  Full validation `test-1798579976` 657/0/51, `budget-1798580079` PASS,
  `footprint-1798580099` `budget_verdict=yes`, all oom_kill=0,
  `memory.max=17179869184`. Non-claims: monitor/layer/startup/multi-output
  events, workspace-mode callbacks requiring runtime `workspace_rule`/
  config, runtime `hl.config`/`hl.exec_cmd`/`hl.animation` effects, arbitrary
  Lua/commands/eval in the authority, diagnose schema change
  (`field_count=76`), differential/physical/full certification.

## 102. Per-window opacity rules, opaque override and stock transparency toggle (D201)

- **Pinned opacity rule contract.** `o.transparent_window(match, opacity)`
  (`default/hypr/helpers.lua:412-414`) and pinned `windows.lua` rules pass an
  opacity string; accepted forms are exactly two `0..=1` numbers with an
  optional `override` marker after each (`"0.985 0.96"`, `"1 1"`,
  `"0.75 0.75"`, `"1.0 override 1.0 override"`), 2-4 whitespace tokens, <=64
  bytes, exact thousandths with up to 3 fractional digits (`0` <=> 0,
  `1`/`1.0` <=> 1000, `0.985` <=> 985, `0.96` <=> 960, `0.75` <=> 750).
  Malformed/expression/out-of-range/oversized values are counted by the
  adapter/shim as explicit `opacity` unsupported properties (never
  approximated or truncated, and never rejected as arbitrary expressions).
  The shim emits a 17th rule field (empty when absent); parser accepts old
  16-field records and rejects extra/early extra fields. Precedence:
  non-override opacity applies in rule order (last wins), `override` opacity
  wins over every non-override rule, and later `override` rules win among
  overrides; `1 1` forces effective opacity 1000/1000 (also used by pinned
  `toggles/window-opaque.lua` for `match.tag = "transparent-window"`).
  Pinned base config yields 74 rule records and `rule_unsupported=47`
  (opacity supported; no opacity reason); loading `window-opaque.lua` yields
  75 rules and the same 47 unsupported. Only the closed `rule_match.rs`
  matcher and bounded tag/opacity allowlist are evaluated; runtime
  `hl.window_rule` remains ignored/counted.
- **Authority per-window opacity and opaque state.** `src/core/wm.rs` stores
  rule-derived `(active, inactive)` in thousandths (`0..=1000`, default
  1000/1000) and an independent `opaque` bool; `opaque=true` forces effective
  `1000/1000` without discarding rule opacity, and toggling it back restores
  the rule values. `WmCommand::SetWindowOpaque` accepts explicit `true`/
  `false` or `None` (toggle of the current opaque flag) over the resolved
  target/focused window. `WindowPolicy.opacity` is applied atomically on
  pre-map policy acceptance (values >1000 rejected, default 1000/1000).
  Active vs inactive is chosen from D188 actual ordinary focus at scene build:
  the WM-focused window of a visible workspace when it also owns effective
  seat keyboard focus; control-locked or lock-engaged windows are inactive;
  the unlock transition builds the restored `UnlockScene` with a post-unlock
  focus preview because lock input is released in the same transaction. The
  per-window opacity is not a focus change and never overrides border/geometry
  state; pinned/special/group interactions use the existing visibility/focus
  rules (only active member/visible workspaces compose at their effective
  opacity; special dim and opacity compose independently).
- **Bounded tag-triggered policy re-evaluation.** A successful
  `TagWindow` change may queue one post-map policy re-evaluation for the
  affected window (`policy? <token> <generation> <workspace> <class-hex>
  <title-hex> <tags-hex>`, 7th optional bounded comma-separated dynamic-tag
  field, <=8 tags/120 bytes, existing 6-field form still accepted). At most
  4 pending evaluations exist (queue-full counted fallback), requests are
  not issued while a WM target transaction is pending or when WM is disabled/
  locked/no rules/disconnected, each has a bounded deadline and is validated
  on reply for token, generation, unlocked state, active adapter connection
  and existing window; stale/malformed/timeout/lock/client-cancel/disconnect/
  reload replies mutate nothing and increment existing fallback counters
  (`adapter_policy_fallback_*`), with
  `adapter_policy_eval_requests/ok` and status
  `adapter_policy_eval_pending`. Re-evaluation preserves existing tag order
  and dynamic tags, keeps rule-applied `*` tags only while still produced,
  appends new rule tags, replaces rule opacity (`None` resets to 1000/1000)
  and rejects overflow (tags >8/32-byte tag/>120 total, opacity >1000)
  without truncating. `policy` results accept old 12-field (no opacity) and
  14-field (`<opacity-active> <opacity-inactive>` or `- -`) forms, values
  0..=1000; a tag-triggered reply cannot itself request another tag change,
  preventing feedback loops.
- **Renderer, worker and IPC contract.** IPC is **version 9** (`LAYER_RECORD_
  LEN=104`, `ARENA_LAYER_RECORD_LEN=120`, `PRESENT_PAYLOAD_LEN=80`,
  `PRESENT_ARENA_PAYLOAD_LEN=96`; layer meta adds `opacity: u16` in
  thousandths, validated `0..=1000` on encode/decode/receive). Software
  composition applies: XRGB layer dim then opacity blend
  `round((dim(src)*m + dst*(1000-m))/1000)` per BGR channel (alpha `0xFF`),
  opacity-blended borders, premultiplied ARGB opacity blend with
  combined denominator 255,000, and only `XRGB8888` with `opacity==1000` may
  be treated as an opaque occluder; damage recomposition must equal the full
  frame. Worker/in-process/GL reuse equality includes `dim` and `opacity`;
  GL uses opacity as draw alpha and drops the opaque occlusion hint when
  opacity != 1000. Presentation-worker SIGKILL restores the exact committed
  opacity/tags/state/frame from authority-owned state on the same client
  connection. Lock composes only lock surface/secure blank (ordinary windows
  hidden regardless of opacity), refuses opacity mutation, and unlock
  restores the exact pre-lock opacity frame/state.
- **External adapter and control surface.** `src/session/status.rs` emits
  forward-compatible `window_opacity=<conn>:<surface>,<active>,<inactive>,
  <opaque>` (4-field `window_meta` unchanged; values bounded 0..=1000 and
  bool); adapter state parser rejects malformed/short/extra/out-of-range/
  unknown-window lines, defaults 1000/1000/false, and emits shared
  `window.update_rules` events on opacity/opaque/tag/pin/floating changes.
  `src/session/control.rs` accepts only
  `omarchy-set-window-opaque WINDOW_ID true|false|toggle` (usage/invalid id/
  invalid action/unknown window/WM not ready/locked errors, bounded response
  `ok wm-set-window-opaque <id> <true|false>` truthfully reporting the
  desired opaque flag). Hyprland adapter exposes closed
  `getprop <address:0xhex> opacity|opacity_inactive` (address-only bounded
  hex window ref; unknown window/class ref/other prop/malformed/extra/json
  rejected) formatted exactly `1` (1000), `0` (0), or trimmed three-decimal
  `0.xxx` (e.g. `0.985`, `0.96`, `0.75`; no trailing zeros, no newline inside
  the value) and `hl.dsp.window.set_prop({ window=<address>, prop="opaque",
  value="true"|"false"|"toggle" })` -> `omarchy-set-window-opaque <id>
  true|false|toggle` (other props/values/extra/missing target rejected);
  `hyprctl` shim validates bounded getprop args (`-j` rejected, exactly
  window+prop, address hex <=16 digits) and response text. Adapter authority
  line limit is bounded at 1024 bytes for the optional tag field. No
  diagnose schema change (`field_count=76`).
- **Evidence and non-claims.** `working-day-court-1798582997`/
  `-1798583024` PASS 27/10/6/0 across 43 (`window_transparency_toggle` PASS
  with real pinned config/script/GTK3/foot, `getprop_initial=0.985,0.96`,
  `getprop_opaque=1,1`, `getprop_restored=0.985,0.96`, exact active 985 /
  inactive 960 / opaque-source pixels, tag re-eval `1000/1000 -> 985/960`,
  pinned special dim+opacity, group/pin, worker SIGKILL, lock/unlock exact
  frames; `window_blur`/`window_glassy_toggle` SKIP);
  `compat_lua_adapter` real-SHM active/inactive/tag-eval/opaque/recovery/
  lock test; `hypr_ipc_adapter` getprop/set_prop real-shim test;
  `omarchy_commands` bounded control tests; full `test-1798582877`
  665/0/51; `budget-1798582927` PASS (46,129/47,050 total, renderer
  2,032/2,075, adapter Rust 8,181/8,350, Lua shim 1,797/1,835, deployment
  60,775/62,000, documented measured revisions) and `footprint-1798582963`
  `budget_verdict=yes`, all `oom_kill=0`, `memory.max=17179869184`.
  Non-claims: window/layer blur, backdrop-filter, frosted glass and
  `window-glassy.lua` visual effects are not rendered; monitor-relative/pin/
  idle/rounding/no_shadow/no_anim/titlebar rules, arbitrary Lua/commands/eval
  in the authority, multi-output, physical GPU/DRM/seat/login,
  differential/physical/full certification remain unverified; no diagnose
  schema change (`field_count=76`).

## 103. Closed `hyprctl` layers, instances, plugin list and extended options (D202)

- **Pinned consumer closure.** The locked Omarchy fixture's observed uses
  are served through the existing external `pikes-compat-hypr` / `hyprctl`
  shim without a new crate, daemon, protocol version or diagnose schema
  field (`field_count=76`):
  `omarchy-hyprland-workspace-layout-toggle:102-103` (`plugin list -j` +
  pinned `jq -e 'any(.[]?; .name == "hyprbars")'`),
  `omarchy-debug-idle:42-50` (`layers -j` recursive
  `.. | objects | select(.namespace? == "org.omarchy.screensaver")` and
  `[.pid,.namespace,.x,.y,.w,.h]`),
  `omarchy-restart-hyprctl:30-31,45` (`-j instances` `.pid`/`.instance`,
  `--instance <sig>` and `--instance 0`),
  `omarchy-restart-shell:36-37` (`instances -j` `.instance`/`.wl_socket`),
  `omarchy-theme-set-herdr-machines:62` (`max_by(.time)` +
  `.instance`/`.wl_socket`), and
  `omarchy-hyprland-reload-guard:22-37,85-86` (`--instance <sig> -j
  getoption` with exact dotted `misc.disable_autoreload`/
  `debug.suppress_errors`, plus `-j instances` `.instance`/`.pid`);
  `omarchy-hyprland-software-rendering:50` reads boolean
  `animations:enabled`/`decoration:blur:enabled`/`decoration:shadow:enabled`.
- **Authority state (additive, v=1, 16 KiB cap unchanged).**
  `src/session/mod.rs`/`status.rs` emit `pid=<authority pid>`,
  `wl_socket=<socket name>`, `session_time=<unix epoch seconds at session
  start>` and bounded `layer=<conn>:<surface>,<namespace_hex>,<layer>,<x>,
  <y>,<w>,<h>,<mapped>,<onscreen>,<order>` lines sorted by registry
  insertion order (at most 32 tracked layer surfaces; namespace <=64 bytes
  hex; geometry from `compute_geometry`; `onscreen = mapped &&
  core.visible.contains(key)`, so lock-hidden layers remain mapped with
  onscreen `0`). The shared `src/compat_adapter/state.rs` parser requires
  the new scalars, parses layer lines with strict field count/range/order,
  rejects duplicate keys/onscreen-without-mapped/too many entries/malformed
  or oversized values, and preserves existing window/opacity/special
  parsing/diff behavior; native `src/omarchy.rs` remains forward-compatible
  by ignoring bounded unknown keys.
- **Closed adapter/shim responses.** `.socket.sock` `j/layers` returns
  `{"HEADLESS-1":{"levels":{"0":[...],"1":[...],"2":[...],"3":[...]}}}`
  listing only mapped surfaces in authority order with
  `address` (deterministic synthetic `0x` id from connection/surface key),
  `namespace`, `pid:0` (authority does not track client pids; explicit
  honest unknown), `x`, `y`, `w`, `h`, `monitor:0`,
  `monitorName:"HEADLESS-1"`, `mapped:true`, `onscreen` and `order`.
  `j/instances` returns the single truthful entry
  `[{"instance":"<adapter --signature>","pid":<authority pid>,
  "wl_socket":"<authority socket>","time":<session time>}]`; no second
  process/session is fabricated. `hyprctl plugin list -j` is a closed local
  `[]` (no Hyprland C++ plugin ABI); plain `plugin list` and other plugin
  actions are rejected. Closed getoption additions
  `misc:disable_autoreload`, `debug:suppress_errors`,
  `decoration:blur:enabled`, `decoration:shadow:enabled` (plus pinned dot
  aliases for the first two) truthfully return
  `{"option":"<canonical>","int":0,"bool":false}`; existing six options
  and rejection of all other names remain unchanged.
- **`--instance` and discovery bounds.** The shim accepts at most one
  `--instance NAME` (1..=64 `[A-Za-z0-9._-]`, not `.`/`..`; missing/
  duplicate/malformed/oversized rejected bounded, nonzero, empty stdout).
  It resolves against the current live instance: env
  `HYPRLAND_INSTANCE_SIGNATURE` when present (validated), otherwise a
  bounded read of `$XDG_RUNTIME_DIR/hypr` (<=64 entries) requiring exactly
  one regular directory with a non-symlink `.socket.sock`; `0` selects that
  current single instance (pinned outside-session convention). Mismatch,
  ambiguity, unavailable instance or socket fail closed (`instance_mismatch`
  / `instance_unavailable` / `instance_ambiguous` / `socket_unavailable`).
  No-flag behavior is unchanged except `-j instances` may use the same
  single-instance discovery for outside-session pinned callers. All data
  remain bounded ASCII/JSON-escaped; input dispatch/authority/lock paths are
  untouched.
- **Tests and evidence.** `src/compat_adapter/{hyprctl,hypr_ipc,state}.rs`
  unit tests cover exact JSON shapes, empty/malformed/duplicate/overflow
  state rejection, plugin/option parse/reject and `--instance`
  accept/reject; `tests/hypr_ipc_adapter.rs` adds real SHM layer-client,
  real authority pid/socket/time, lock onscreen false/unlock true, unmap
  filtering, env-less discovery, `--instance 0`/matching/wrong cases, plugin
  `[]` and extended options; `tests/omarchy_commands.rs` checks new state
  fields; real pinned shell `working-day-court-1798583736`/`-1798584015`
  PASS 27/12/6/0 across 45 (`hyprctl_read_queries` proves real 5-layer JSON
  with pinned `jq` screensaver query, `omarchy-bar`/`omarchy-dock`, instances
  fields/env-less/`--instance 0`, plugin `[]` with pinned `jq` `hyprbars`
  expression false, extended options, matching `--instance` getoption;
  `reload_guard_script_side_effects` and `restart_theme_script_side_effects`
  are honest SKIPs). Full `test-1798584044` 667/0/51; `budget-1798583859`
  PASS; `footprint-1798583874` `budget_verdict=yes`; all `oom_kill=0`,
  `memory.max=17179869184`. No destructive reload/restart/theme side
  effects are claimed; no Hyprland plugin ABI, client layer pid tracking,
  multi-instance scope, physical GPU/DRM/seat/login or differential/full
  certification is claimed.

## 104. Bounded `hyprctl reload` transaction and truthful `configerrors` (D203)

- **Pinned consumers and scope.** Pinned `bin/omarchy-restart-hyprctl:20-28,
  45` runs `hyprctl "${instance[@]}" reload >/dev/null 2>&1 || true`
  (`--instance 0` only outside a session); `bin/omarchy-bar:286-299` and
  `bin/omarchy-dock:131-148,164,171` (`OMARCHY_RELOAD_SKIP_REPLACED=1`) call
  it from `sync_glass`, invoked at startup by
  `shell/plugins/bar/Bar.qml:857-867` and
  `shell/plugins/dock/Dock.qml:32,404`. `bin/omarchy-hyprland-reload-guard`
  keeps using `eval` for pause/resume (outside the closed subset; side
  effects remain SKIP); `default/input-methods/typing_setup.py:198,202`
  (Python, never run) and `default/agents/skills/omarchy/hyprland.md:24-25` /
  `SKILL.md:213` expect plain `hyprctl reload` followed by `hyprctl
  configerrors`; no pinned `-j configerrors` consumer exists. No new crate,
  daemon or diagnose schema field (`field_count=76`); D206 later bumps the
  private adapter protocol to v5 with explicit staged/commit/activation
  boundaries (§107).
- **Shim and adapter surface.** The external `pikes-compat-hypr` adapter
  accepts only exact socket requests `reload` and `configerrors`; the
  `hyprctl` shim accepts exact `reload` and `configerrors` commands (no
  extra args, no `-j`, `reload` may carry one D202 `--instance` resolved and
  matched against the live instance; mismatch/malformed/extra rejected
  bounded nonzero with empty stdout). It forwards through existing ctl:
  `omarchy-reload` with 5 s ctl / 6 s shim timeout and
  `omarchy-configerrors` with 2 s timeout. `reload` prints `ok\n` on an
  accepted atomic install or bounded `pikes-compat-hypr: reload rejected:
  <reason>\n` on rejects/timeouts/unavailable/disconnected/busy/locked;
  `configerrors` prints empty stdout exit 0 when clean or one bounded
  `config error: <code>\n` line when the last reload/install failed, with
  no raw config contents, paths or secrets.
- **Authority reload transaction (D206 boundary semantics).**
  `session/control.rs` `omarchy-reload` rejects extra args (`err usage`)
  and locked/non-Unlocked lock phase without changing lock isolation
  (`err reload locked`, `config_error=locked`); `adapter.begin_reload(now)`
  requires a connected adapter with installed bindings
  (`adapter_disconnected`/`adapter_unavailable`/`adapter_busy`), allows one
  in flight (duplicates `err reload busy`), sends exactly one bounded
  `reload <token>` line and records the 4000 ms `RELOAD_DEADLINE_MS` bound;
  the waiting control connection is bounded at 5000 ms and the async bridge
  never blocks input, presentation, lock or other control handling. The
  reload candidate is validated and **staged** without mutating active
  bindings/config/WM state; only an explicit adapter `activate` request
  commits the authority atomically (re-checking lock/override/deferred/WM
  acceptance). Authoritative status distinguishes `requested`, `validated`,
  `staged`, `committed`, `activated`, explicit `partial` and counters
  `adapter_reloads_staged/committed/activated/partial/rolled_back`; returned
  ctl success is explicit `ok reload activated gen=<G>`. Pre-commit failures
  (malformed/hostile candidate, lock, worker recovery, staged disconnect or
  deadline, adapter error) roll back with last-known-good active
  bindings/config and `config_error=<bounded reason>`. After the authority
  commits, a missing adapter activation acknowledgement
  (timeout/disconnect/rejected outcome) is never reported as a plain
  rejection: it resolves as explicit `err reload committed_activation_failed`
  with `config_error=committed_activation_failed`, `adapter_reload_partial=1`
  and bounded `adapter_reload_partial_cause`; a worker SIGKILL during the
  committed window does not cancel the transaction and late `active` can
  complete it. `omarchy-configerrors` returns
  `ok\nconfig_error=<closed code|->\nend\n` from the last outcome/install
  commit.
- **External Lua adapter transaction (protocol v5).** `pikes-compat-lua`
  handshakes `hello 5`; an authority-initiated `reload <token>` or local
  stdin `reload` prepares a candidate runtime without discarding the old
  one and sends `install <I> <N> reload <R|0>` (R=0 local). The authority
  validates/stages and replies `ok stage token=I ...`; the adapter sends
  `activate I`; the authority commits and replies `ok install token=I gen=G
  ...`; the adapter atomically swaps runtime/config, cancels old timers/
  callbacks, increments its generation and fires `config.reloaded` exactly
  once for reload candidates, then sends `active I R`. Rejections use
  `err install token=I reason=...` plus bounded `reload_error <R|0> <reason>`;
  closed reasons cover `config_too_large`, `lua_timeout`, `lua_error`,
  `config_unavailable`, `shim_overflow`, `shim_error`, `adapter_error`,
  `inconsistent_ack`, `install_timeout`, `reload_failed`. Rejected/rollback
  candidates keep the old runtime and last-known-good bindings; existing
  stdin `status`/`quit` control is preserved. `pikes-compat-hypr`/`hyprctl`
  render the explicit partial as `reload committed_activation_failed`.
- **Lock, recovery and non-claims.** Reload preserves lock state, lock
  surface/key routing and input isolation; lock reject isolates the lock
  frame and input. Worker SIGKILL cancels pre-commit (`worker_recovering`)
  and leaves committed transactions to finish or report explicit partial;
  adapter disconnect/replacement cancels pre-commit safely and reports
  explicit partial after commit; stale/malformed/late lines never retire
  current state. Reload does not execute arbitrary Lua/commands/eval in the
  authority, does not run destructive reload-guard eval/state side effects or
  the Python helper, and claims no general
  `hyprctl`/multi-instance/physical/differential/full compatibility. Fresh
  D206 evidence is in §107 and docs/evidence.md.

## 105. Ordinary-keycode-pool multi-phase agent text input (D204)

- **Supersedes the D189 keycode/phase/byte-limit parts of §90.** `pikes input
  ... text STRING` still resolves text outside the authority into a distinct
  first-occurrence character table plus an ordered index sequence and sends
  one atomic `{"action":"text","keys":"...","sequence":"..."}` request, with
  controls rejected except `\n`/`\t`, `--modifiers` rejected and malformed
  actions rejected `invalid_action` before dispatch. Bounds are now 1..=1024
  UTF-8 bytes (was 64), ≤432 distinct characters, sequence ≤`1024*3` bytes
  encoded with the 64-symbol `A-Za-z0-9-_` alphabet where indices 0..63 remain
  one character and indices ≥64 use `~` plus two alphabet characters.
  `MAX_CONTROL_REQUEST_BYTES` is 4096 (control line 4112), capabilities
  advertises `max_request_bytes=4096` and `max_input_text_bytes=1024`; protocol
  stays v7 and diagnose schema stays 76 fields. Overflow/invalid/unsupported
  controls reject explicitly with no partial delivery.
- **Ordinary keycode pool and reserved Return/Tab.** Temporary phase keymaps
  allocate from 48 ordinary typing-block Linux input keycodes (`2..=13`,
  `16..=27`, `30..=41`, `43`, `44..=53`, `57`; XKB `10..=65`, far below the
  conventional ≤255 accepted by constrained clients like Chromium), excluding
  structural/modifier/navigation/editing/function/keypad/media codes. `\n`
  maps to reserved input 28 (XKB 36 `<RTRN>` with `Return`) and `\t` to input
  15 (XKB 23 `<TAB>` with `Tab`); every phase keymap has
  `minimum=8;maximum=127;`, `<RTRN>=36;<TAB>=23;<M>=8;`, a never-pressed
  Shift_L `<M>` and `modifier_map Shift`, ONE_LEVEL with `modifiers=None`, and
  is validated/sealed by `KeymapDescriptor::new`.
- **Bounded multi-phase transaction.** Up to 9 phases of 48 characters = 432
  distinct; `text_keymap_plan(keys, sequence)` validates bounds, uniqueness,
  allowed controls and sequence indices before building any descriptor or
  sending any event (overflow `text_keymap_phases`). The authority requires the
  explicit `input` capability, exact session, unlocked lock phase, D188 actual
  ordinary focused target and a live keyboard object (`not_focused`/`no_target`
  /`locked` otherwise). Per phase it sends that keymap descriptor plus zero
  modifiers only to the target connection's keyboards, delivers ordered
  press/release pairs directly through `keyboard.key` (never through configured
  binding/global-shortcut/adapter/WM dispatch), and always attempts to restore
  the active human keymap descriptor and real current modifiers on success or
  failure. Authority `InputState` keys_down/modifiers/buttons are not mutated;
  held physical keys, other clients and physical typing layout survive; the
  transaction is one synchronous dispatch so lock cannot interleave; worker
  SIGKILL recovery is unaffected. Responses keep `delivery=dispatched|none`,
  `acceptance=unconfirmed` and `text_chars`; no application acceptance is
  claimed and journal/status/diagnose/events remain redacted.
- **Evidence/non-claims.** Default `tests/text_input.rs` 2/2 (US/DE/FR
  wire-order oracle, multiline/multi-phase/emoji/punctuation, shortcut bypass
  with held Shift, lock/focus/no-target, worker SIGKILL, redaction),
  `tests/agent_input.rs` 11/11, `session::keymap` xkbcommon compile unit,
  `core::control` unit; real apps `usability-court-1798590010` PASS
  (`layouts=us,de,fr multiline=true multi_phase=130` keymap restored,
  physical layout probes, GTK3/GTK3-multiline/Qt6/foot),
  `working-day-court-1798589973` 28/12/6/0 across 46, real Chromium
  `browser-court-1798589917` 11/11 (`agent_text=PASS layouts=us,de,fr`,
  `multi_phase=130`); Chromium non-BMP emoji is explicit SKIP due to an
  observed Chromium 159 host converter limitation and is not claimed. No new
  crate/dependency/protocol bump/budget revision; `test-1798590055` 670/0/52,
  `budget-1798590143` PASS, `footprint-1798590205` `budget_verdict=yes`.

## 106. Truthful external hyprctl lock, pid, config, devices and fullscreen state (D205)

- **Supersedes D144 `pid:0`, D194 bool-derived fullscreen 0/2, D202 static
  getoption/devices and any cached lock-sensitive monitor answer.** Authority
  `omarchy-state` remains v1/additive within 16 KiB and adds
  `keymap_layout`/`keymap_variant` (bounded tokens from the installed XKB
  keymap marker, `-`/`-` unknown), effective `wm_layout`/`wm_gaps_in`/
  `wm_gaps_out`/`wm_border_size`, closed policy facts
  (`decoration_rounding=0`, `animations_enabled=0`, `decoration_blur=0`,
  `decoration_shadow=0`, `misc_disable_autoreload=1`,
  `debug_suppress_errors=0`), live `lock_phase`, per-surface
  `layer_pid=<conn:surf>,<pid>`/`window_pid=<conn:surf>,<pid>`, and
  `window_meta` fullscreen mode `0|1|2` (None/Maximized/Fullscreen).
  Connection pids are captured at Wayland accept from `SO_PEERCRED` (non-zero
  bounded decimal; mock/synthetic/unverifiable peers stay honest 0); no
  process name, command line or secrets are stored/emitted. Diagnose schema
  and field count are unchanged (`field_count=76`); no new protocol version,
  crate, dependency or Lua file.
- **Monitors and lock freshness.** `j/monitors` performs one bounded live
  `omarchy-state` read per request (never the adapter cached poll snapshot)
  and emits additive `"locked":<bool>,"lockPhase":"<phase>"` after
  `mirrorOf` before `activeWorkspace`. Authority unreachable/invalid state
  returns bounded `err monitors unavailable` (shim nonzero, no stdout), never
  cached lock values. `j/getoption <closed option>` and `j/devices` are also
  live reads: through the adapter when a Hyprland signature/`--instance` is
  set, otherwise through the bounded private `ctl.sock` `omarchy-state` read
  at `XDG_RUNTIME_DIR` (no `/tmp`/host fallback); unreachable authority or
  unknown values fail closed nonzero (`err option unavailable`/`err devices
  unavailable`/`getoption rejected`/`devices rejected`). Other queries
  (`clients`/`layers`/`workspaces`) remain documentedly cached poll snapshots
  and carry no lock claim.
- **Closed getoption/devices truth.** `getoption` answers only the existing
  closed names and preserves script shapes: `decoration:rounding` int,
  `general:gaps_out` int + `css:"n n n n"`, `animations:enabled` bool,
  `general:layout` string (requires non-empty effective layout),
  `input:kb_layout` string (requires recognized installed layout),
  `input:kb_variant` string (requires recognized layout+variant),
  `misc:disable_autoreload` bool true, `debug:suppress_errors` bool false,
  `decoration:blur:enabled` and `decoration:shadow:enabled` bool false;
  dotted `misc.`/`debug.` aliases canonicalize to the same names. Unknown
  option, unknown keymap layout or unresolved variant returns `unsupported`
  (nonzero through the shim), never a fabricated value. `devices -j` keeps
  the closed single-seat shape and explicit `pikesSynthetic:true` /
  `pikes-seat0` markers, filling `layout`/`variant`/`active_layout_name`/
  `active_keymap` from authority keymap metadata with bounded
  English/German/French/UK labels plus verbatim variant suffix; unknown
  keymaps emit empty strings (never `English (US)`). Authored config changes
  (`general.gaps_out=10`) are reflected by state/getoption/`devices` and by
  the real unmodified shell Style batch refresh (notification panel 399 px,
  x=-79; zero gaps 394/-74).
- **Pid and fullscreen JSON.** `clients -j`, `activewindow -j` and `layers -j`
  emit verified connection pids (`0` only when honestly unavailable); real
  GTK3/Qt6/foot/Quickshell processes assert equality. Both `fullscreen` and
  `fullscreenClient` in `clients`/`activewindow` carry the exact authority
  mode 0=None, 1=Maximized, 2=Fullscreen; `window_meta`/Lua shim/state payloads
  carry the same numeric mode (no bool flattening).
- **Tests/evidence.** Unit/default tests cover state parse/format/new fields,
  keymap layout marker/default/unknown/de(nodeadkeys)/fr, lock mismatch,
  fullscreen 0/1/2, getoption closed truth/refusal, devices default/de/
  unknown, and live monitor unavailable behavior; default
  `tests/hypr_ipc_adapter.rs` 12/12 including
  `hyprctl_reports_authority_pids_config_keymap_devices_and_fullscreen_modes`
  (real WmFixture/input-source compiled keymaps, real pids/fullscreen/gaps,
  cached-after-quit bounded errors), `tests/input_source.rs` 13/13,
  `tests/omarchy_court.rs` 9/0 (real shell layer pid, monitor lock/unlock,
  live gaps panel geometry), `tests/usability_court.rs` PASS ×3 (real
  GTK3/Qt6/foot pids, de/fr devices/getoption, maximize/fullscreen 1/2/0),
  `tests/working_day_court.rs` PASS ×2 (28/12/6/0 across 46), `lock-court`
  4/0, `wm-court` 2/0, `capture-court` 1/0, `lua-adapter-court` 3/0,
  full `test-1798592628` **672 passed / 0 failed / 52 ignored**,
  `budget-1798592486` PASS and `footprint-1798592522` `budget_verdict=yes`.
  Sequential 16 GiB lab `doctor-1798591200` PASS (`memory.max=17179869184`),
  all artifacts `oom_kill=0`. Deliberate measured budget revisions with ~2%
  headroom: adapter Rust SLOC 8,890->9,190 (9,003), deployment SLOC
  62,000->63,400 (62,150), adapter unstripped bytes 4,610,000->4,750,000 B
  (4,655,344), Hyprland unstripped 2,330,000->2,575,000 B (2,523,896),
  Hyprland stripped 600,000->647,000 B (633,520), deployment stripped
  6,010,000->6,140,000 B (6,017,664). Lock court passed 4/0 with no lock
  failure reproduced; an unrelated cumulative-accepted race in omarchy court
  was corrected to non-regression with unchanged active connection ids.
- **Non-claims.** No actual physical device enumeration/backcompatible
  multi-layout UI switching, IME, per-device hotplug or `switchxkblayout`;
  `pikesSynthetic:true`/`pikes-seat0` remain explicit stub markers; keymap
  parser recognizes bounded compiled XKB markers only (custom keymaps
  honestly unknown); device `active_keymap` labels are bounded English/
  German/French/UK descriptions, not full xkbcli localized output; no xkb
  engine or arbitrary eval/Lua in authority; pid 0 remains honest unknown for
  mock/unverifiable peers; cached `clients`/`layers`/`workspaces` are not lock
  evidence; no physical GPU/DRM/seat/login, full Omarchy shell or drop-in
  Hyprland certification. §64/§92/§103/§104/§105/D155/D191/D202/D204.
- **Reverse if:** monitors ever answers cached lock state after authority
  loss; clients/activewindow/layers invent pids or lose maximized=1; getoption
  returns constants for changed config or lies for unknown values; devices
  fabricates US for de/fr/unknown keymaps; lock court or full/budget/footprint
  evidence fails; or any field is reported from a stale snapshot as lock
  truth.

## 107. Explicit reload commit and adapter activation boundaries (D206)

- **Supersedes the D203 commit-before-activation boundary and protocol v4.**
  Reload/install transactions distinguish four explicit boundaries:
  `validated/staged` (authority parsed and validated the candidate without
  changing active bindings/config/WM state), `authority committed` (bindings,
  config, action, rule count and WM config adopted atomically), `adapter
  runtime activated` (old runtime discarded, timers/callbacks cancelled,
  generation/aliases swapped, `config.reloaded` queued once), and `settled`.
  Status exposes `adapter_reload_phase=<idle|requested|validated|staged|
  committed>`, `adapter_reload_partial=0|1`,
  `adapter_reload_partial_cause=<closed cause|->`, and counters
  `adapter_reloads_{staged,committed,activated,partial,rolled_back,ok,
  rejected,stale,malformed}`; `configerrors` reports the bounded
  `committed_activation_failed` code for the post-commit window.
- **Protocol v5 (authority/adapter).** Handshake is `hello 5`
  (v3/v4 -> `err unsupported_protocol`). Reload candidates send
  `install <I> <N> reload <R>` (`R=0` adapter-local, positive authority
  reload token); non-reload startup installs keep `install <I> <N>` and the
  legacy one-step immediate commit. Authority replies `ok stage token=I
  records=... native=... aliases=... defaults=... action=...`; adapter sends
  `activate I`; authority rechecks lock/override/deferred/WM admission and
  commits atomically, replying `ok install token=I gen=G ...`; adapter sends
  `active I R` after activation. Success resolves ctl as
  `ok reload activated gen=G`; pre-commit rejection resolves `err reload
  <reason>`; post-commit failure resolves `err reload
  committed_activation_failed`. All tokens/lengths/field sets are strict and
  bounded; duplicate/replayed/stale `active`/`activate` lines are counted and
  ignored without retiring current resources.
- **Boundary invariants and fault behavior.** (1) A rejected reload before
  authority commit leaves both sides last-known-good: active bindings
  generation/records, WM gaps and adapter runtime/aliases are unchanged. (2)
  No outcome reports a plain rejection while new configuration is committed;
  after authority commit, a missing activation ack (deadline, adapter
  disconnect, adapter error) is explicit `committed_activation_failed` with
  bounded cause and committed generation. (3) At every settled success
  authority `bindings_generation` equals the adapter's committed generation
  and `active` matched the staged install/reload tokens. (4) An explicit
  partial status is truthful/bounded and never claims generic rejection; a
  reconnect install clears the partial flag and converges. (5) Worker
  SIGKILL cancels only pre-commit transactions; committed transactions remain
  pending and may complete on late `active` or reach explicit partial at the
  4000 ms deadline. Adapter disconnect/timeout at requested/staged rolls back
  pre-commit; at committed reports explicit partial. Malformed/hostile
  candidates and malformed control lines never mutate active state; local
  reload candidates share the same 4000 ms deadline. Lock engages reject at
  stage/activate precheck; lock frame/input isolation stay intact.
- **Configurations/errors truth.** Accepted activation clears `config_error`;
  pre-commit rejection records the closed reason (e.g. `lua_error`,
  `lua_timeout`, `duplicate_chord`, `locked`, `worker_recovering`,
  `adapter_disconnected`, `reload_timeout`); post-commit partial records
  `committed_activation_failed` with cause in status. `hyprctl
  configerrors` prints clean empty stdout or bounded
  `config error: committed_activation_failed`; `hyprctl reload` prints the
  explicit `pikes-compat-hypr: reload committed_activation_failed` rather
  than a generic rejection. No config contents/paths/secrets are emitted.
- **Fault-injection matrix (deterministic, no timing luck).** Controlled fake
  adapter tests in `tests/compat_lua_adapter.rs` cover: fail before staging
  (duplicate chord), staged then worker SIGKILL rollback + late
  activate/error fence, staged then lock reject, staged then adapter
  disconnect rollback, staged then reload deadline rollback + late activate
  fence, local reload success and local staged abort, committed
  then deadline (`committed_activation_failed`, `reload_timeout` cause),
  committed then adapter disconnect, committed then adapter
  `reload_error`, and worker SIGKILL during committed completing on `active`;
  malformed outcomes/stale active/reconnect convergence are asserted. Real
  Lua adapter lab-hook tests (`external_real_lua_reload_fault_boundaries`)
  cover `prepare_error`, `staged_error`, `staged_exit` (pre-commit rollback,
  no `config.reloaded`), and `committed_exit` (authority explicit partial,
  `hyprctl reload`/`configerrors` explicit code, reconnect convergence and
  new alias execution). Hostile/malformed candidate and lock/worker recovery
  paths remain covered by D203 courts.
- **Evidence (fresh 16 GiB bounded lab, all oom_kill=0, memory.max=
  17179869184).** `doctor-1798592886` PASS; `lua-adapter-court-1798594033`
  PASS 4/0 (including D206 fault boundaries); `usability-court` ×2 PASS;
  `working-day-court-1798594123`/`-1798594358` PASS 28/12/6/0 across 46 (with
  the documented intermittent D199 pinned-window exact-pixel wait flake on
  three retries before the two passes); `omarchy-court-1798594242` PASS 9/0;
  `lock-court-1798594345` PASS 4/0; `wm-court-1798594351` PASS 2/0;
  `capture-court-1798594355` PASS 1/0; full `test-1798593965` PASS
  **673 passed / 0 failed / 53 ignored**; `budget-1798594389` PASS
  (`memory.peak=1,212,354,560 B`, oom 0); `footprint-1798594457`
  `budget_verdict=yes` (`memory.peak=89,051,136 B`, oom 0). Measured SLOC:
  authority 47,164/47,600; `session/mod.rs` raw 6,827/6,920; adapter Rust
  9,206/9,300; Lua shim 1,797/1,835; renderer 2,032/2,075; nested
  1,268/1,300; client presentation 3,166/3,300; deployment 62,836/63,400.
  Binary/stripped sizes remain within unchanged ceilings: authority
  37,688,952/38,100,000 B and 4,433,552/4,470,000 B; deployment stripped
  6,056,600/6,140,000 B; Lua adapter 4,672,384/4,750,000 B and
  989,096/1,048,576 B; Hyprland adapter 2,525,184/2,575,000 B and
  633,952/647,000 B; deps 64/70/125; diagnose schema unchanged
  (`field_count=76`, `prod_diagnose_bytes=1815`).

## 108. Nonblocking pending reload transaction in the Hyprland IPC adapter (D207)

- **Scope and blocking cause.** `pikes-compat-hypr` previously executed the
  `reload` request by synchronously opening the authority `ctl.sock` and
  reading `omarchy-reload` with a 5 s timeout inside `accept_requests`. A slow
  or hostile reload therefore blocked every Quickshell request-socket query,
  dispatch, event-socket client acceptance and state-event poll for the
  reload's duration.
- **Bounded pending transaction.** The adapter owns at most one
  `PendingReload` (requesting client stream, nonblocking authority ctl stream,
  bounded response buffer ≤ 64 KiB, absolute 5 s deadline). A reload request
  sends `omarchy-reload\n`, shuts down its write side, keeps the client
  connection open until the response, and returns immediately to the main
  loop, which continues accepting/serving request sockets, event clients,
  ordered event broadcasts, dispatch, live queries and snapshot polling while
  polling the pending socket and the client's full-close state (`poll`
  `HUP|ERR|NVAL`; the shim's normal write half-close is not a disconnect).
- **Preserved request semantics.** Success resolves `ok`; authority errors
  keep the D206 bounded mapping (`safe_authority_error`, including
  `committed_activation_failed` and its log event), connect/read/oversize/
  non-UTF8/timeout resolve bounded `authority unavailable` with
  `authority_error`, and authority timeout resolves the authority's
  `err reload reload_timeout`. A duplicate `reload` while pending returns
  bounded `err reload busy` (shim `reload rejected: busy`) without contacting
  the authority. A client disconnect clears the pending slot and closes its
  authority stream; the late outcome is ignored without touching current
  bindings/config/status. Events remain ordered and unchanged; no protocol
  version, message format or diagnose schema field changes
  (`field_count=76`).
- **Preserved authority ownership and evidence.** Authority D206 single-flight
  reload transaction, deadline, staging/commit/activation, `config_error` and
  `adapter_reloads_*` counters are unchanged. Tests:
  `tests/hypr_ipc_adapter.rs::hyprctl_reload_pending_serves_queries_events_and_rejects_duplicates`
  (concurrent real `hyprctl` status/workspaces/clients/monitors, busy, dispatch
  and ordered events during pending, settlement/reuse; query_max_ms=5,
  event_ms=6, total_pending_ms=17 in `test-1798596260`) and
  `hyprctl_reload_pending_disconnect_timeout_and_late_response` (disconnect
  cleanup, late outcome ignored, 4006 ms authority timeout bounded, query 3 ms,
  reusable slot). Real Pikes + Lua 5.5.1 + Hyprland adapter
  `lua-adapter-court-1798595762` PASS 4/0 measures hostile-reload pending
  queries ≤ 3 ms, dispatch 3 ms, ordered events 5 ms, restore 3 ms while the
  reload is still pending. Full 16 GiB lab `test-1798596260` PASS 675/0/53;
  `budget-1798596317` PASS (adapter Rust 9,299/9,300; Hyprland adapter
  2,543,608/2,575,000 B unstripped and 636,744/647,000 B stripped; deployment
  62,929/63,400 SLOC and 6,059,392/6,140,000 B stripped); `footprint-1798596331`
  `budget_verdict=yes`; deps 64/70/125. See `docs/decisions.md` D207 and
  `docs/evidence.md` D207.

## 109. Bounded generation-stamped watch feed for external adapters (D208)

- **Authority protocol.** Private `ctl.sock` adds
  `omarchy-watch <known_generation> <timeout_ms>`: generation is a strict
  decimal u64 (≤20 ASCII digits), timeout is bounded to `50..=2000` ms;
  wrong arity returns `err usage: omarchy-watch GENERATION TIMEOUT_MS\n`,
  malformed generation `err invalid generation\n`, bad/out-of-range timeout
  `err invalid timeout\n`. Each accepted control connection holds at most one
  pending watch (bounded globally by `MAX_CONTROL_CONNECTIONS=8`); the
  authority answers immediately when `state_generation != known_generation`
  or at the monotonic deadline via the existing event-loop timer hooks. The
  response is `ok\nstate_generation=<N>\n<omarchy-state v=1 body>end\n`,
  bounded by the existing 32 KiB control response cap; `omarchy-state` itself
  remains byte-compatible (`v=1`, additive schema unchanged) and diagnose
  schema stays at `field_count=76`. A full client close
  (`POLLHUP|ERR|NVAL`, not the normal write half-close) or connection cleanup
  retires the pending watch without a response; pending watches never block
  input, presentation and lock paths, and a generation change makes the
  event loop service the watch next iteration without waiting for the timeout.
- **Generation coverage.** The existing `state_generation` counter remains
  the authority's observable-state generation and additionally advances on
  xdg-toplevel title/app_id changes and on actual pointer-coordinate changes;
  window open/close/move/title/focus/float/fullscreen/tags/opacity/pin/
  workspace/special/layer/keymap/lock transitions already advance it. Watch
  tests prove title, tag, workspace, pointer and lock changes are observed
  with strictly advancing generations.
- **Adapter state machine.** Shared `compat_adapter/ctl.rs` owns bounded
  nonblocking `WatchStream` (one request, ≤64 KiB response, 2000 ms timeout +
  500 ms reply grace, `Pending/Ready` polling, drop-to-cancel). The Hyprland
  IPC adapter runs an event-driven `poll(2)` loop over request/event listeners,
  pending watch and pending-reload streams/client hangup, replacing the 100 ms
  poll/3 ms idle loop. On a watch response it applies the existing shared
  ordered diff/broadcast, updates the cached snapshot and re-arms from the
  returned generation; local dispatch/reload keeps the synchronous cached-state
  refresh by cancelling and re-arming from the new generation; authority
  failures use bounded exponential backoff from `--interval-ms` (20..=1000 ms
  base, capped 1000 ms) with no busy loop. The Lua adapter arms a watch only
  while its runtime is alive and has registered callbacks (no callbacks ⇒ no
  watch/polling); it preserves the first-snapshot baseline, ordered bounded
  diff/queues, lock suppression, reload swap/reset, timer/callback deadlines
  and worker-recovery behavior, with 100..=1000 ms reconnect backoff and
  50 ms idle / 2 ms callback wait caps. Both adapters reuse the pinned normal
  `rustix` crate for `poll(2)`; no new crate, dependency, thread or diagnose
  field is added.
- **Measured semantics (same tests pre/post at D207 HEAD `67a88b8`).**
  Hyprland adapter open/title event latency 95/101 ms → 2/5 ms and idle
  adapter CPU/context switches 1,570,773 ns / 348 → 0 / 0 per 1000 ms
  (authority 1,238,768 ns / 10 → 0 / 0); Lua adapter+child callback latency
  101 ms → 2 ms, idle CPU 1,897,977 ns → 149,582 ns and context switches
  47 → 20 per 1000 ms; no-callback control `control_accepted_delta=1` over
  2300 ms. Tests: authority watch immediate/timeout/bounds/cancel/generation
  coverage, adapter event-driven latency/timeout re-arm/ordering/concurrent
  request tests, real Lua court watch/no-watch tests; full 16 GiB lab
  `test-1798598032` PASS 679/0/55, `lua-adapter-court-1798597598` PASS 6/0,
  usability ×2/working-day ×2 (28/12/6/0)/omarchy 9/0/lock 4/0/wm 2/0/
  capture 1/0 PASS, `budget-1798598129` PASS and `footprint-1798598196`
  `budget_verdict=yes`, all oom_kill=0. Budget ceiling revisions (measured ~2%
  headroom, no code moved/excluded): adapter Rust 9,300 → 9,900, deployment
  SLOC 63,400 → 64,700, Lua adapter unstripped bytes 4,750,000 → 5,800,000 B,
  Hyprland adapter unstripped/stripped 2,575,000/647,000 → 2,650,000 /
  660,000 B, deployment stripped bytes 6,140,000 → 6,210,000 B. See
  `docs/decisions.md` D208 and `docs/evidence.md` D208.

## 110. Bounded window-rule size/move expressions and pin (D209)

- **Scope.** The external Lua adapter's closed window-rule slice now accepts
  bounded monitor/window-relative `size`/`move` expressions and boolean
  `pin`; no Lua evaluation, arbitrary identifier/function, script or authority
  expression parsing is added. Unsupported match keys/properties from D196 /
  D201 remain counted by closed reason and never approximated.
- **Shim rule line.** `hl.window_rule` emits 20 tab-separated fields:
  `rule class title initial_title tag tagprop float center size move fullscreen
  maximize border no_initial_focus tile unsupported opacity size_expr move_expr
  pin` (all new fields escaped). Both size/move components integers keep the
  literal `WxH`/`XxY` fields unchanged. Otherwise each component is either an
  in-range integer (rendered decimal) or a string of length 1..=64 whose bytes
  are only `[0-9A-Za-z_ . + - * / ( ) ,]` (no control/tab), emitted as
  `exprA|exprB`; malformed shape/characters/length count
  `window_rule_unsupported` with the existing `size_expression` /
  `move_expression` or `_invalid` detail reasons. `pin` accepts only boolean
  (`1`/`0`; non-boolean counts `pin` unsupported). `parse_rule_fields` accepts
  6/16/17/19/20 fields (legacy records remain valid, 19 carries the two
  expression fields without pin, 20 adds pin); the parser enforces field
  counts, length/character bounds and no control characters.
- **Expression evaluator.** Pure adapter module
  `src/compat_adapter/rule_expr.rs` implements a strict recursive-descent
  evaluator over `f64`: `expr := term (('+'|'-') term)*`; `term := factor
  (('*'|'/') factor)*`; `factor := unary`; `unary := ('+'|'-') unary |
  primary`; `primary := number | monitor_w | monitor_h | window_w | window_h |
  min '(' expr ',' expr ')' | max '(' expr ',' expr ')' | '(' expr ')'`;
  `number := digits ['.' digits]` (1..=9 digits each part, no exponent/sign
  literal). Input length ≤64 bytes, ≤64 tokens, nesting depth ≤16; unknown
  identifiers/functions/characters, division by zero, non-finite/overflow
  results and malformed grammar fail closed. Results are rounded
  deterministically half away from zero (`if v >= 0.0 { (v + 0.5).floor() }
  else { (v - 0.5).ceil() }`) — a documented approximation pending a live
  differential reference; size results must round to 1..=4096 and move
  results to ±16384. An invalid/out-of-range winning expression adds one
  unsupported count and ignores only that property; rule installation and
  other properties are unaffected.
- **Policy evaluation semantics.** Ordered rules keep tags/accumulation and
  last-matching-rule-wins per property. Size resolves before move; move
  expressions see `window_w`/`window_h` from the resolved size property of
  the same evaluation (literal or expression; `0`/`0` when no size property
  exists). Size expressions themselves evaluate with window dimensions `0`/`0`.
  `pin` follows last matching rule order; a matching rule with `tile=true`
  still forces tiled. Integer literal behavior is unchanged.
- **Policy request dimensions.** Authority→adapter requests are 8 fields
  without tags or 9 with tags:
  `policy? token generation workspace class_hex title_hex [tags_hex] monitor_w
  monitor_h`. Monitor dimensions are strict decimal 1..=16384 (no leading
  zero); authority always emits 8/9 with the current output logical
  width/height (scale 1 in the bounded lab). Legacy 6/7-field requests parse
  with `monitor=None`, but the adapter fails closed (bounded
  `event policy_request_rejected token=... gen=... reason=missing_monitor`, no
  policy reply) instead of evaluating expressions with invented dimensions.
- **Policy result pin.** Adapter→authority results always emit 15 fields:
  existing 12 + `opacity_active opacity_inactive` + `pinned` (`0`/`1`);
  parsers accept 12/14/15 and default `pinned=false` for legacy 12/14. The
  authority `WindowPolicy` gains `pinned`; `map_window_with_policy_in` applies
  `pinned && floating` (D199 floating-only pin semantics: pinned floats are
  visible across workspaces above regular layers; tiled or pin-without-float
  stays unpinned).
- **Real pinned proof.** `tests/fixtures/gtk_app.c` accepts optional
  `--app-id NAME` / `--title TEXT` preserving existing defaults/argv. The
  working-day scenario `window_rule_expressions` uses the real unmodified
  pinned Omarchy config, real Lua 5.5.1 adapter, external Hyprland adapter,
  and real GTK3/foot fixtures: a focused foot maps first, then real
  `WebcamOverlay-small`/`WebcamOverlay`; the pinned webcam rule yields outer
  rule geometry `242,157,38x43` (pinned border 2 inner layout
  `244,159,34x39`), `pinned=true`/`floating=true` via `hyprctl clients -j`,
  `no_initial_focus=true` keeping foot focus, pinned visibility and exact
  pixels over workspace 2 with foot hidden, and worker-SIGKILL layout/pin/
  focus/frame preservation. Fresh pinned `rule_unsupported` total is **36**
  (`decorate:1,focus_on_activate:1,idle_inhibit:6,keep_aspect_ratio:2,
  match_content:1,match_float:1,match_fullscreen:1,match_pin:1,
  match_xwayland:1,no_anim:1,no_blur:1,no_dim:1,no_follow_mouse:2,
  no_screen_share:3,no_shadow:1,rounding:1,scroll_touchpad:6,
  stay_focused:2,suppress_event:2,workspace:1`), down from 47; the real
  pinned config plus 7 closed test rules reports `rule_unsupported total=38`
  with no `pin`/`size_expression`/`move_expression` reason. The honest
  `window_rule_unsupported` SKIP now lists the remaining unsupported match/
  property fields only. Evidence: `working-day-court-1798600137` /
  `-1798600167` PASS 29/12/6/0 across 47, `test-1798600265` 684/0/55,
  `lua-adapter-court-1798600022` 6/0, `omarchy-court-1798600043` 9/0,
  `budget-1798599934` PASS, `footprint-1798600197` `budget_verdict=yes`, all
  oom_kill=0, `field_count=76`. Non-claims: no live Hyprland differential
  reference for rounding/window-size semantics, no multi-output/scaling,
  no workspace modes, no browser/other monitor-relative keys, no
  idle/no-dim/no-anim/keep-aspect/no-share/rounding/no-shadow/no-focus
  metadata, no xwayland/content/modal/plugin/titlebar fields, no physical
  GPU/DRM/seat/login; `claim=pikes_only` software-headless 320x240 only.

## 111. Persistent-Lua floating workspace layout mode and closed eval socket (D210)

- **Scope.** The unmodified pinned `o.workspace_mode(spec)` path from
  `default/hypr/workspace-modes.lua` now executes in the external Lua
  adapter's persistent real Lua 5.5.1 runtime. The authority still owns all
  window state and remains renderer/Lua-free; the shim never evaluates Lua in
  the authority and the `hyprctl` shim never evaluates Lua/shell or spawns a
  process. Supported modes are `dwindle` and `floating` (floating is claimed
  through authority window operations/tags); `scrolling` and every other
  layout request are refused with a bounded error and no layout is faked.
- **Private eval socket.** `pikes-compat-lua` binds
  `<runtime_dir>/lua-eval.sock` after validating `runtime_dir` is absolute, a
  real directory (not symlink), owned by the adapter euid and owner-only
  (`mode & 0o077 == 0`). A stale existing path is unlinked only when it is a
  non-symlink, non-directory socket owned by the same uid; symlinks,
  directories, non-sockets and other owners fail closed. The socket is
  `0600`, removed on clean exit and in `Drop`, and can accept at most one
  connection at a time; accept/read are nonblocking and polled alongside the
  adapter/authority and watch descriptors in `wait_io`, with the same-uid
  peer checked via `SO_PEERCRED`. One bounded newline-terminated request line
  of ≤128 printable ASCII bytes is read; control bytes, CR, extra fields,
  trailing bytes and overlong lines fail with bounded `err malformed`.
- **Eval request grammar and replies.** The only request is
  `workspace_mode <workspace> <mode>` with `<workspace>` strict decimal
  1..=10 without leading zero and `<mode>` in `dwindle|floating|scrolling`.
  Replies are one bounded control-free line: `ok` or
  `err malformed|runtime_unavailable|locked|unsupported_layout|busy|rejected|
  unavailable|timeout|runtime_ended|reload`. Locked or no-WM snapshots,
  including an unavailable authority snapshot, fail closed as `err locked`;
  `scrolling` is rejected as `err unsupported_layout` before any Lua invoke;
  a pending callback/invoke rejects with `err busy`; no live runtime rejects
  `err runtime_unavailable`.
- **Bounded invoke.** An accepted request refreshes the authority snapshot,
  sends `state <state_line>` then `invoke <seq> workspace_mode <workspace>
  <mode>` to the shim stdin and records one pending invoke with a 1000 ms
  deadline. While pending, no queued callback/event/timer is started, while
  runtime `action` lines are still forwarded normally so the pinned
  arrangement's closed ctl commands execute. The shim captures
  `rawget(_G, "o").workspace_mode` after config dofile and handles the strict
  closed invoke line by running the function under `in_callback=true`,
  `runtime_action_count=0`, `pcall`, then emitting `invoked <seq>
  ok|error|unavailable` (error text redacted; malformed invokes emit
  `protocol_error`). The adapter answers `ok` on ok, `err rejected` on error,
  `err unavailable` when absent, logs a bounded event and ignores stale
  sequence completions. Timeout logs, replies `err timeout` and kills the
  runtime like callback timeout; runtime close/death/write failure replies
  `err runtime_ended`; a reload cancels a pending invoke with `err reload` and
  closes the client. Pending state and client buffers stay bounded.
- **Runtime shim primitives required by the pinned module.** `hl.on` is
  allowed after load only inside a Lua callback/invoke for the existing
  allowlisted events, bounded by `MAX_EVENT_REGISTRATIONS`/`MAX_CALLBACKS`,
  emits `on <event> <id>`; the adapter validates event allowlist/id/duplicates,
  adds them to `runtime.events` and logs `event event_registered runtime=1
  event=... id=...` (the D208 watch feed starts from non-empty `runtime.events`
  and delivers events/args normally). `hl.workspace_rule` accepts at runtime
  only the closed pinned `{ workspace = "<1..10>", layout = "dwindle" }`
  object as a truthful validated no-op emitting `workspace_rule_dwindle <ws>`
  and adapter log `event workspace_rule layout=dwindle workspace=<ws>`; all
  other workspace specs keep the bounded ignored counter. `hl.dispatch`
  window forms `tag`, `float` (`on|off|toggle`), `center`, absolute
  `resize({..., relative=false})`, relative resize, absolute
  `move({..., relative=false})`, relative `move({x,y,relative=true})`
  (dx/dy ±1024; `(0,0)` skipped), and `fullscreen({mode="maximized",
  action="unset"})` remain closed. A new runtime action
  `action window move_rel <window> <dx> <dy>` carries relative moves
  (`RuntimeAction::WindowMoveRelative`, parser bound ±1024, `(0,0)` valid);
  the adapter maps it to `omarchy-float-move-rel WINDOW_ID DX DY`.
- **Authority relative floating move.** New closed control command
  `omarchy-float-move-rel WINDOW_ID DX DY` validates WM/unlocked, window id,
  floating and non-fullscreen, strict `DX`/`DY` (±1024; `(0,0)` returns `ok
  wm-float-move-rel ID 0 0` without state change), reconstructs the current
  effective outer floating rect from `Wm::floating_outer_rect_for` (built on
  `Wm::rect_for` plus the per-window border), adds the delta with checked
  ±16384 bounds and reuses `WmCommand::SetFloatPosition` (existing usable-area
  clamping applies). Rejections: `err usage: omarchy-float-move-rel WINDOW_ID
  DX DY`, `err invalid window id`, `err invalid move delta`, `err unknown
  window`, `err window not floating`, `err window fullscreen`, `err invalid
  move position`, `err locked`/`err wm disabled`; success replies `ok
  wm-float-move-rel ID DX DY`. `tiledLayout` in Hypr JSON remains truthfully
  `dwindle` because floating is a window-level mode in pinned Lua.
- **Hyprctl eval template.** The `hyprctl` shim accepts, alongside the
  unchanged exact D197 focus template (checked first), the exact pinned
  single-line saved-layout template `o.workspace_mode({ workspace = "N",
  mode = "M" })` after trimming spaces only (no control/newline), with N
  strict digits 1..=10 no leading zero and M `dwindle|floating|scrolling`.
  It validates the absolute `XDG_RUNTIME_DIR` directory/socket (symlink/dir/
  non-socket collisions refused), connects to `lua-eval.sock` with 1500 ms
  connect/write/read timeout, sends `workspace_mode N M\n`, reads at most 128
  printable response bytes, returns exit 0 with empty stdout on `ok`, and
  otherwise exits nonzero with a bounded sanitized `eval rejected: ...`
  stderr (including `err locked`/`err unsupported_layout`). The stock toggle
  only writes its saved mode file when `hyprctl eval` succeeds; malformed or
  locked evaluations therefore do not create or change mode files. No
  `.socket.sock` adapter protocol, Lua-in-authority or shell spawn is added.
- **Real pinned proof.** Working-day scenario `workspace_modes_runtime` runs
  the real unmodified pinned config through real Lua 5.5.1, the real private
  `hyprctl` shim and real foot fixtures: initial `dwindle` current/default
  queries; the focus eval template remains accepted; real
  `omarchy-hyprland-workspace-layout-toggle floating` exits 0, writes the
  exact stock `1.lua` APPLY line, performs `omarchy-restart-hyprctl` reload
  (generation 6->7, `reload_ok`, no install rejection) and floats/tags the
  existing foot (`omarchy-mode-floated` + `omarchy-floating-workspace`) at
  the pinned comfortable formula outer `58,38,204x163` (inner
  `60,40,200x159` with pinned border 2; usable area 320x240 ->
  `floor(320*0.64)=204`, `floor(240*0.68)=163`, centered); `current` prints
  `floating`; a second real foot opened after the reload is floated, tagged
  and arranged by the runtime `window.open` callback with the same
  comfortable geometry (cascade local resets on reload); worker SIGKILL
  preserves floating/tags/geometry/focus/frame and changes worker pid; lock
  refuses direct eval with bounded `err locked` and the stock toggle leaves
  the mode file/state unchanged, resuming after unlock; toggling back to
  `dwindle` removes the mode file, clears both mode tags and returns both
  windows to exact tiled split geometry `12,12,141x216` and
  `167,12,141x216`; `scrolling` and malformed eval forms fail bounded
  (`err unsupported_layout`/unsupported) with no mode file/state change.
  Evidence: `working-day-court-1798602249` / `-1798602725` PASS
  **30/12/6/0 across 48**, `test-1798602798` **690/0/55**,
  `lua-adapter-court-1798602859` 6/0, `omarchy-court-1798602878` 9/0,
  `budget-1798602668` PASS, `footprint-1798602720` `budget_verdict=yes`, all
  oom_kill=0, `field_count=76`. Honest SKIP: `workspace_modes_scrolling`
  states scrolling/other non-dwindle tiled layouts are not implemented and
  no layout is faked; dynamic runtime window rules (`sync_open_rules` /
  runtime `hl.window_rule`), first-frame open rules and cascade start offset,
  runtime `hl.config`/shadow/opacity visual effects, titlebars and
  multi-output remain deferred/ignored/counted rather than approximated.
  `claim=pikes_only` software-headless 320x240 only; no differential/physical
  parity.

## 112. Stock input interaction defaults: lock reporting, pointer focus, key repeat and Num Lock (D212)

- **Truthful lock reporting for the unmodified pinned consumer.**
  `pikes-compat-hypr` `monitors_json` now emits Hyprland-compatible
  `solitaryBlockedBy` alongside the additive private
  `locked`/`lockPhase` fields: `["LOCK"]` whenever the live authority snapshot
  reports `locked` or any non-`unlocked` lock phase (`engaging`, `locked`,
  `lost`), and `[]` when unlocked (`state.rs` already parses `locked` and
  `lock_phase` with the invariant `locked == (lock_phase != "unlocked")`, and
  accepts `lost`; no `omarchy-state` or diagnose schema change). The adapter
  answers every `j/monitors` request from a fresh live authority snapshot
  (`Request::Monitors => fetch_snapshot`), so lock, lost-locker and unlock
  states are never served from a stale cached adapter snapshot. Real
  unmodified pinned proof (`working-day-court` scenario `lock_reporting`)
  runs `/usr/share/omarchy/bin/omarchy-hyprland-session-locked` through the
  real private-path `hyprctl` shim and real `pikes-compat-hypr` adapter:
  unlocked exits **1** (readable `[]` with no `WORKSPACE`), active lock exits
  **0** (`["LOCK"]`), unlock exits **1** (`[]` live again), a real
  `pikes lock-client` process SIGKILL leaves authority phase `lost` with
  `["LOCK"]` and exits **0**, and worker SIGKILL during `lost` preserves
  phase/blocker and still exits **0** (artifact
  `working-day-court-1798614019`: `unlocked_exit=1 locked_exit=0
  unlock_exit=1 lost_exit=0 worker_recovery_lost_exit=0
  solitary_unlocked=[] solitary_locked=[LOCK] solitary_lost=[LOCK]
  live_after_unlock=true`). Unit tests cover unlocked, locked, lost and
  post-unlock `monitors_json` as well as parsing `locked=1, lock_phase=lost`.
- **Tiled/floating pointer focus and stock `input:follow_mouse=1`.**
  Pointer routing in `src/session/wayland.rs` keeps one focus mechanism: a
  button press on an ordinary (tiled or floating) WM window moves
  authoritative WM focus to the window root under the pointer through the
  existing atomic `wm_handle_command(WmCommand::FocusWindow(root))`
  transition before the existing layer `click_focus`/restore path runs;
  pointer motion into a different ordinary window performs the same hover
  transition (stock `follow_mouse=1`). Both paths require WM enabled, an
  unlocked session, no held pointer buttons/drag, no focus grab, no keyboard
  layer focus (exclusive/on-demand layer), no topmost grabbing popup and a
  visible WM root under the pointer; layers, layer popups, hidden-workspace
  windows and non-WM surfaces never receive pointer focus. Layer click-focus
  and restore, popup/grab semantics and authenticated target-bound agent
  input are unchanged. No pointer warp, mouse drag/resize or border-grab
  behaviour is added; `input:follow_mouse=1` is implemented as the stock
  default directly (non-stock `follow_mouse`/`mouse_refocus` values are not
  runtime-configurable and no speculative closed `getoption` was added).
  Real proof: `working-day-court` scenario `pointer_focus` hovers the left
  and right tiled foot windows and types real `a`/`b` bytes into the newly
  focused app, clicks a window without pointer motion and types `c`, floats
  the right foot and proves hover/click across the tiled strip and floating
  window with `d`, proves a held button/drag suppresses hover focus, proves a
  lock fixture refuses motion/click focus with no app bytes, and proves
  worker SIGKILL preserves hover-established focus and typing (`f`)
  (`typed_bytes=abcdf`, artifacts `working-day-court-1798613780` /
  `-1798614019`). `tests/layer_court.rs` keeps
  `on_demand_click_focus`/`window_click_focus_restored` passing and now
  asserts hover into a regular window does not steal keyboard focus from an
  active on-demand layer; `tests/wm.rs` verifies hover focus and refocus.
- **Stock application key repeat vs repeating compositor bindings.**
  `SEAT_REPEAT_RATE = 40` and `SEAT_REPEAT_DELAY = 250` (pinned Omarchy
  `default/hypr/input.lua` `repeat_rate = 40`, `repeat_delay = 250`) drive
  both `wl_keyboard.repeat_info(40, 250)` and the authority repeating-binding
  scheduler (`BINDING_REPEAT_DELAY_MS = 250`, `BINDING_REPEAT_INTERVAL_MS =
  25`). Application key repeat is owned by the client from `repeat_info`: the
  authority delivers exactly one press and one release for an unbound held
  key and never duplicates it. Repeating compositor bindings are consumed by
  the authority after the 250 ms delay at 40 Hz (`~25 ms` intervals), emit no
  key events to the client, and stop on release, lock, unlock or config
  generation change. Proof: focused `WmFixtureClient` in
  `tests/compat_lua_adapter.rs` (held unbound key delivered once over 330 ms;
  bound repeating key consumed with no app leak; no repeat before 250 ms;
  first repeat 220..<500 ms; 8 intervals 100..=300 ms); real foot
  `usability-court` scenario `key_repeat`
  (`repeat_info=40/250 first_repeat_ms=251 repeated_bytes=6
  stopped_on_release=true`); `omarchy_plain_singlekey_chords` updated to the
  stock 250 ms delay without weakening assertions.
- **Stock Num Lock default derived from the installed keymap.**
  `ModifierMap::from_keymap` extends the existing XKB `modifier_map` parsing
  with the real-modifier mask mapped to the key declaring `Num_Lock`
  (standard Mod2 = 16; derived from the installed keymap's `key <...>` and
  `modifier_map`, including non-Mod2 mappings, and `0` when absent; no
  keyboard-layout database in the authority). `KeymapState::num_lock_mask()`
  lazily yields the active descriptor mask, and
  `SessionState::apply_default_numlock()` sets that bit in the locked
  modifier state at session startup, before re-sending keymaps/modifiers to
  every live keyboard after an atomic keymap replacement, and new keyboards
  receive the current modifiers. Explicit input-source/broker `synthetic
  modifiers` updates remain the full-state owner and can toggle Num Lock
  off/on; a later keymap install re-applies the stock default. The status
  `modifiers_active` flag counts held/latched/group state only (locked Num
  Lock is state, not an active modifier). No `input:numlock_by_default`
  closed `getoption` was added because no pinned script queries it; the
  pinned Lua `hl.config` values remain recorded by the external shim.
  Real proof: `usability-court` and `working-day-court` `numeric_keypad`
  scenarios start with keymap-derived Num Lock on and no broker modifier
  event, producing exact digits `7894561230+-*/.` (`numlock_on_hex=[37 38 39
  34 35 36 31 32 33 30 2b 2d 2a 2f 2e]`), then toggle off with
  `KEY_NUMLOCK` + broker modifiers and produce exact navigation bytes
  (`numlock_off_nav_hex=[1b 5b 48 1b 5b 41 1b 5b 44 1b 5b 43 1b 5b 46 1b 5b
  42 1b 5b 32 7e]`), then toggle back on and produce `7894`
  (`numlock_reon_hex=[37 38 39 34]`); initial modifier state is asserted
  `(0,0,16,0)` with `modifiers_active=0` and typing tests are unchanged.
- **Evidence and honest limits.** Fresh bounded lab (all `oom_kill=0`, swap 0,
  2 CPUs, 256 PIDs, `memory.max=17179869184`): `test-1798614358` **690
  passed / 0 failed / 55 ignored** (`memory.peak=436998144 B`, 55 s);
  `working-day-court-1798614019` **32 PASS / 12 SKIP / 6 BLOCKED / 0 FAIL
  across 50** (`pointer_focus`, `lock_reporting`, `numeric_keypad`); usability
  court `1798613767`; layer court `1798613812` 2/0; lock court `1798613815`
  4/0; lua-adapter court `1798613819` 6/0; omarchy court `1798613839` 9/0;
  budget `1798613928` PASS (all ceilings unchanged); footprint `1798614016`
  `budget_verdict=yes`; deps 64 normal / 70 all / 125 lock; diagnose
  `field_count=76`, `prod_diagnose_bytes=1815`. `claim=pikes_only`
  software-headless 320x240 with synthetic input source; no differential
  Hyprland reference, physical GPU/DRM/seat/login, mouse drag/border, cursor
  policy, layout metadata/`switchxkblayout`, scrolling layout, runtime
  `follow_mouse`/`mouse_refocus`/`numlock_by_default` configuration or
  multi-output claim is made.

## 113. Truthful Lua invocation results, eval receive deadline and unknown window-rule dimensions (D213)

- **Per-invocation action accounting.** `pikes-compat-lua` tracks a closed
  `ActionCounts` (`accepted`, `rejected`, `uncertain`) on the single pending
  `PendingCall` while a Lua callback or `workspace_mode` invoke runs. Every
  action emitted in that window is classified once: `accepted` for authority
  `window_action_command` `Ok(Some)` with a ctl response starting `ok`, or an
  `Ok(None)` deliberate no-op; `rejected` for bounded non-`ok` authority ctl
  responses, local validation (locked/no-state/unknown or invalid window,
  invalid workspace/action, shim `action_rejected reason=...` or malformed
  runtime action line); `uncertain` for ctl transport errors/timeouts and
  runtime loss mid-invoke. Ordinary event/timer callbacks keep their existing
  `done <id> ok|error|missing` protocol and log a bounded
  `event callback_actions id=... accepted=... rejected=... uncertain=...
  status=...` summary only when operations were emitted; missing callbacks stay
  distinct from error/timeout.
- **Closed truthful eval response tokens.** For `invoked <seq> ok|error|
  unavailable` the adapter returns exactly one closed token over
  `lua-eval.sock` (forwarded by the `hyprctl` eval shim only on exact `ok`):
  - `ok`: Lua completed and every emitted operation was accepted/no-op;
  - `err rejected`: no accepted operation and at least one rejected;
  - `err partial`: at least one accepted and at least one rejected or Lua
    error;
  - `err lua_error`: pcall error with no accepted operation;
  - `err uncertain`: no accepted operation and at least one transport/runtime
    uncertainty;
  - `err partial_uncertain`: at least one accepted and at least one transport/
    runtime uncertainty;
  - `err timeout_uncertain`: the 1000 ms invoke deadline expired and the
    runtime was killed (any earlier operations may have applied);
  - `err cancelled`: a pending invoke was cancelled by reload;
  - existing bounded setup/refusal tokens: `err busy`, `err locked`,
    `err unsupported_layout`, `err runtime_unavailable`, `err runtime_ended`
    (pre-invoke write failure), `err unavailable` (absent
    `o.workspace_mode`), `err malformed` (malformed/oversize/trailing eval
    request) and `err timeout` (eval receive deadline).
  The adapter logs bounded `workspace_mode result=<label> ... accepted=
  <n> rejected=<n> uncertain=<n>` summaries. No atomic rollback of already
  applied authority operations or of external Lua filesystem effects is
  promised or faked: partial application can persist and is reported as
  partial/uncertain; the stock `omarchy-hyprland-workspace-layout-toggle` only
  writes its saved mode file when `hyprctl eval` exits 0 on exact `ok`.
- **Bounded eval request-receive deadline.** Accepting an eval client sets one
  `EVAL_RECEIVE_TIMEOUT = 300 ms` accept-to-complete-measure deadline tracked on
  `EvalClient`, checked in `service_eval` and included in `next_poll_timeout`
  (no busy-spin; listener/client still polled). If the deadline expires before
  a complete valid newline request (including a connected client that sent
  nothing or only a partial prefix), the adapter logs
  `event eval_request_rejected reason=receive_timeout`, best-effort responds
  `err timeout` and closes/clears the client so a subsequent legitimate request
  is accepted. EOF/disconnect before completion logs
  `event eval_request_rejected reason=disconnect` and clears cleanly without
  responding; malformed, oversize, non-printable and trailing-byte requests
  remain `err malformed`; buffer/one-client bounds are unchanged. With no eval
  client the adapter adds no wakeup.
- **Typed unknown window dimensions in rule expressions.**
  `rule_expr::ExprVars` stores optional real window dimensions
  (`ExprVars::new` known, `ExprVars::unknown_window` and
  `with_window(..., None)` unknown). Reading `window_w`/`window_h` while
  unknown returns the distinguishable `WINDOW_SIZE_UNKNOWN` error instead of
  substituting zero; monitor-only expressions still evaluate. `policy.rs`
  resolves size first, then move using the resolved size (literal or evaluated
  expression, including a deferred resolution) with actual window dimensions
  as fallback. An unknown-window read leaves that property unset and sets the
  closed `deferred` marker; other syntax/range/division errors still count
  `unsupported`. `PolicyResult` keeps legacy 12/14/15-field encodings and adds
  an optional 16th `deferred` flag only when true (parser accepts 12/14/15/16).
  Legacy 8/9-field policy requests remain accepted as unknown window
  dimensions; new authority requests are 10/11 fields with an explicit strict
  `<window_w> <window_h>` pair (`- -` = unknown) and bounded 1..=16384 dims.
- **Authoritative window dimensions and bounded deferral.** Actual dimensions
  are the window's inner logical content dimensions from `Wm::rect_for` on the
  current output/usable area (the committed/configured client rect excluding
  the compositor border ring; `size` from a matching rule still takes
  precedence for move expressions, matching pinned `pip` border 0 and Meet
  intent). Post-map tag/deferred eval requests carry those dimensions when
  known; pre-map requests explicitly send `- -` (unknown). When a pre-map
  reply carries `deferred=true`, the authority maps with the resolved
  properties and schedules at most one bounded post-map eval request (reusing
  `pending_evals`, token/generation/lock/window bounds) carrying the real
  dimensions. When it resolves, the authority applies only resolved floating
  `size`/`move`/`center` via `Wm::apply_window_rule_placement` and only if the
  window still exists, is unlocked, same generation/connection and same
  workspace as the deferred request; otherwise it counts an explicit
  `adapter_policy_unsupported` increment. No recursive deferral loop exists:
  a still-deferred or lost deferred eval (queue full, unknown dimensions,
  timeout, lock, destroy, move-away) is counted as explicit unsupported and
  never guesses a coordinate/size. Worker SIGKILL preserves the authoritative
  deferred placement. Differential rounding against a live pinned Hyprland
  geometry reference remains explicitly unverified; no live reference exists
  in this lab (`round-half-away-from-zero` remains documented).
- **Evidence.** Fresh bounded lab (2 CPUs, 256 PIDs, swap 0, `oom_kill=0`):
  `doctor-1798615394` PASS `memory.max=17179869184`; `fmt-fix-1798615756` /
  `fmt-1798615760` / `clippy-1798615763` PASS; `test-1798615918` **694 passed
  / 0 failed / 55 ignored** (peak 417,837,056 B, 57 s);
  `lua-adapter-court-1798615470` 6/0; `usability-court-1798615485` PASS;
  `omarchy-court-1798615615` 9/0; `lock-court-1798615702` 4/0;
  `working-day-court-1798615765` / `-1798615805` PASS **34 PASS / 12 SKIP /
  6 BLOCKED / 0 FAIL across 52** (`window_rule_deferred`: pre-map unknown,
  deferred request `213x160`, final geometry `67,10,213x160`, configured
  `213x160`, no zero-window coordinate, worker SIGKILL preserved;
  `workspace_mode_ack_truthful`: invalid action `err rejected`, bounded eval
  failure, stock toggle writes no mode file); `budget-1798615837` PASS
  (authority **47,621/48,500** SLOC, `session/mod.rs` raw 6,911/6,920, adapter
  Rust **11,154/11,400**, Lua shim 1,896/1,935 unchanged,
  deployment **65,241/66,000**, ready RSS 4,900/6,144 KiB, peak
  1,205,284,864 B); `footprint-1798615906` `budget_verdict=yes` (baseline RSS
  4,952/6,144 KiB, deps 64/70/125, `prod_diagnose_bytes=1815`,
  `field_count=76`). No new crate/dependency/package, no image build, no
  network, no Lua file split. Deliberate measured SLOC ceiling revisions
  (`~1.8–2.2%` headroom): `SOURCE_TOTAL_SLOC_BUDGET` 47,600 -> 48,500 and
  `ADAPTER_RUST_SLOC_BUDGET` 11,050 -> 11,400; deployment/binary/RSS/dependency
  ceilings unchanged and passing. `claim=pikes_only` software-headless 320x240
  only; residual: differential rounding/live Hyprland reference, runtime named
  rules and non-supported rule fields, scrolling layout, and physical/
  multi-output scope remain open.

## 114. Runtime named window rules, negative/workspace/modal match and stock open-rule fidelity (D214)

- **Match keys and negative patterns.** The closed adapter rule matcher
  (`src/compat_adapter/rule_match.rs`) adds `RuleMatcher`, a bounded
  `negative:` wrapper over the existing whole-string matcher: the prefix
  inverts the remaining pattern's full-match result; empty (`negative:`),
  nested (`negative:negative:...`) and invalid patterns are rejected with
  bounded reasons. Rule patterns use the existing bounded `(?:...)`
  non-capturing group support; rule matching uses a bounded 2,048-node
  compile limit inside the unchanged 1,024-byte pattern / 8,192-step budget
  so pinned combined `negative:(?:...)|(?:...)` forms compile (direct
  `Matcher::compile` keeps the 512-node limit and existing rejection tests).
  The Lua shim accepts `match.workspace` (exact workspace slot `1..=10` or
  `r<a-b>` with `1..=10` endpoints and `a <= b`; numeric ids are converted;
  special/named workspaces and out-of-range/huge ranges such as
  `r[1-2147483647]` are rejected and counted as `match_workspace`) and
  `match.modal` (boolean; encoded as `0`/`1`; invalid counted as
  `match_modal`). Pikes has no modal toplevel state: `modal=false` matches
  ordinary toplevels truthfully, `modal=true` matches nothing; the condition
  is documented, not faked. `match.tag` remains exact-tag presence and does
  not accept `negative:` in pinned config (pinned open rules use negative
  class/title only); unsupported shapes are rejected before a rule line is
  emitted.
- **Named rules and `enabled`.** `WindowRule` carries `name` (1..=64 ASCII
  `[A-Za-z0-9_.-]` token; empty means unnamed) and `enabled` (missing defaults
  true). A named rule replaces an earlier rule with the same name at load and
  runtime (same-position replacement); `enabled=false` disables/removes a
  named rule; unnamed rules keep the existing ordered behavior (enabled or
  disabled unnamed rules are rejected/counted rather than approximated).
  Named rules retain order relative to other rules; property precedence
  remains ordered last-match-wins.
- **Closed 26-field shim rule line.** `hl.window_rule` now emits fields at
  the END, preserving legacy lengths `6/16/17/19/20` (parser also accepts
  exactly `26`; lengths 18/21..25/27+ are malformed):
  `0 rule`, `1 match_class`, `2 match_title`, `3 match_initial_title`,
  `4 match_tag`, `5 tag`, `6 float`, `7 center`, `8 size`, `9 move`,
  `10 fullscreen`, `11 maximize`, `12 border_size`, `13 no_initial_focus`,
  `14 tile`, `15 unsupported`, `16 opacity`, `17 size_expr`,
  `18 move_expr`, `19 pin`, `20 name`, `21 enabled` (`""|"0"|"1"`),
  `22 match_workspace`, `23 match_modal` (`""|"0"|"1"`),
  `24 size_expr_raw`, `25 move_expr_raw`. Rule fields are bounded at 1,024
  bytes after unescape (Lua rule-field cap 1,024 before escaping; legacy 512
  cap remains for non-rule shim fields). `name`/`enabled`/`workspace`/`modal`
  bounds are validated by the parser; disabled rules require a name.
- **String-pair size/move.** The shim accepts `size`/`move` as either a
  two-element table (existing literal/expression pair) or a single string of
  exactly two whitespace-separated expressions (bounded 128 bytes total,
  <=64 bytes per expression, strict closed character envelope, no control
  characters, saved in `*_expr_raw` canonical single-space form). The pure
  `rule_expr::parse_expression_pair` tokenizes once, parses and consumes the
  first expression, then the second, and requires end-of-input and the
  64-byte per-component bound; grammar/range evaluation remains the existing
  deterministic round-half-away-from-zero evaluator (size before move; open
  rules read monitor dimensions only, so D213 unknown-window deferral does not
  misfire). Malformed string shapes count `size_expression`/`move_expression`
  unsupported in the shim; malformed raw fields are rejected by the parser.
  Legacy literal/table behavior and D209/D213 tests are unchanged.
- **Runtime named rule updates.** During `serve_mode` with
  `in_callback or loaded`, `hl.window_rule` accepts only named operations:
  valid name => emit the same closed tab-separated 26-field `rule<TAB>...`
  line as a bounded runtime line (<=4096 bytes; additions/replacements or
  `enabled=false`); anonymous runtime rules (e.g. `set_up_floating`'s
  `o.window` no_shadow/opacity calls) emit `runtime_ignored kind=window_rule`
  and never add/change rules; invalid name/enabled/match/property shape logs
  `rule_rejected reason=name|enabled|match|shape|large` and changes nothing.
  `pikes-compat-lua.rs` parses runtime lines with
  `protocol::parse_runtime_rule` (26 fields, non-empty name), updates its
  in-memory `self.rules` with `policy::update_named_rule`: replace by name,
  append within `MAX_WINDOW_RULES=512`, disable/remove by name (`missing` is a
  bounded no-op), reject invalid names/compile failures/overflow. Logs are
  bounded: `event window_rule runtime=1 result=ok
  op=added|replaced|disabled|missing name=<name> rules=<count>` or
  `event window_rule runtime=1 result=rejected reason=<reason> name=<name>`
  (no name if unparseable); shim rejects map to `event window_rule_rejected
  reason=<reason>`. No authority message is needed because policy evaluation
  is adapter-side; updated rules are visible to subsequent pre-map policy
  requests and later post-map/tag evaluations until the next accepted reload
  replaces the rule set from the new load report. Runtime updates are not
  transactional and no rollback is claimed on Lua error.
- **Pinned stock open-rule proof.** With a saved floating layout,
  `default/hypr/workspace-modes.lua::sync_open_rules()` creates named
  `omarchy-floating-open-N` rules with `match.workspace="r[1-1]"`,
  `match.modal=false`, negative class/title exclusions and the string
  `size`/`move` formulas; `window.open`/`claim_opened` adds
  `omarchy-mode-floated`, advances `cascade` and replaces the rule; toggling
  back to dwindle emits `enabled=false` for old rule(s) and a newly opened
  window tiles normally. Real pinned proof in
  `working-day-court-1798632147`/`-1798632175` **34/12/6/0 across 52**:
  saved `1.lua` load report contains 78 rules (baseline 74 + 3
  `set_up_floating` rules + 1 named open rule) and 38 unsupported properties
  (baseline 36 + `no_shadow:2`), existing foot remains `60,40,200x159` inner /
  `58,38,204x163` outer; first newly opened foot maps directly floating at
  rule geometry outer `58,38,205x163` / inner+configured `60,40,201x159` with
  tags `omarchy-mode-opened*`, `omarchy-mode-floated`,
  `omarchy-floating-workspace` (runtime callback only claims/tags, no
  callback resize), second newly opened window observes cascade-1 rule outer
  `94,74,205x163` / inner `96,76,201x159` before advancing; reload resets the
  stock Lua cascade to 0 (documented), so the first new window after reload
  uses cascade 0 and is not identical to the pre-reload arranged foot;
  dwindle disable removes the open rule (`rules=78 -> 77`), a newly opened
  window tiles, and lock/worker-SIGKILL/malformed paths remain intact.
- **Evidence.** Fresh bounded lab sequential (`memory.max=17179869184`,
  swap 0, 2 CPUs, 256 PIDs, all `oom_kill=0`): `doctor-1798632063` PASS;
  `fmt-fix-1798632063` / `fmt-1798632067` / `clippy-1798632070` PASS;
  `test-1798632073` **700 passed / 0 failed / 55 ignored** (peak
  140,308,480 B, 54 s); `lua-adapter-court-1798632129` 6/0;
  `working-day-court-1798632147` / `-1798632175` **34/12/6/0 across 52**
  (`workspace_modes_runtime` PASS as above; `window_rule_expressions` 74
  rules/36 unsupported; `window_rule_deferred` and
  `workspace_mode_ack_truthful` retained); `usability-court-1798632203` PASS;
  `omarchy-court-1798632215` 9/0; `lock-court-1798632309` 4/0;
  `budget-1798632314` PASS; `footprint-1798632322` `budget_verdict=yes`.
  Authority unchanged 47,621/48,500 SLOC; adapter Rust **11,497/11,800**
  (`pikes-compat-lua.rs` 2,955, `protocol.rs` 2,744, `rule_expr.rs` 366,
  `policy.rs` 424, `rule_match.rs` 393, others unchanged), Lua shim
  **2,022/2,100**, deployment **65,584/66,000** SLOC; binaries 37,712,792/
  4,446,904, deployment 6,187,664, Lua adapter 6,052,760/1,091,736, Hypr
  2,627,184/649,024 B; ready RSS 5,032 KiB / baseline 4,908 KiB (ceiling
  6,144); deps 64/70/125; `prod_diagnose_bytes=1815`, `field_count=76`.
  Deliberate measured SLOC ceiling revisions after consolidation:
  `ADAPTER_RUST_SLOC_BUDGET` 11,400 -> 11,800 and
  `ADAPTER_LUA_SHIM_LINES_BUDGET` 1,935 -> 2,100; all other ceilings pass
  unchanged. `claim=pikes_only` software-headless 320x240 only; special
  workspaces/large ranges, other rule properties/match keys, runtime
  `hl.config`/shadow/opacity/titlebars, scrolling/non-dwindle layouts,
  differential Hyprland rounding reference, multi-output and physical/
  drop-in scope remain open.

## 115. Startup hooks, bounded monitor/layer events, applied `hl.env` and runtime `exec_cmd` (D215)

- **Event allowlist and truthful event arguments.** The external Lua shim
  allowlist now includes `hyprland.start`, `layer.opened`, `layer.closed`,
  `monitor.added`, `monitor.removed`, `monitor.layout_changed`,
  `monitor.focused` and `workspace.move_to_monitor`; load-time and runtime
  `hl.on` registrations use the same closed `EVENT_ALLOW` set and the D210
  runtime rule (`serve_mode`/callback/invoke only, emitted as
  `on <event> <id>`). Shim argument construction is bounded and truthful:
  `hyprland.start` and `monitor.layout_changed` receive no arguments
  (`nil`); `layer.opened`/`layer.closed` receive `{ namespace, key }` parsed
  from bounded hex fields in the authority diff (no fabricated pointer
  address); `monitor.added`/`monitor.focused` receive the live snapshot
  monitor object (`name`, `description`, `x`/`y`, `width`/`height`, `scale`,
  `transform`, `refreshRate` and `refresh_rate`, `reserved` edges,
  `active_workspace`, `special_workspace`, `focused`, `is_mirror`);
  `monitor.removed` receives `{ name, description }` from the payload (or the
  live monitor when absent); `workspace.move_to_monitor` receives the
  existing workspace object and monitor. `protocol::EVENT_NAMES` and
  `parse_runtime_on` accept the same closed names. Lock/no-WM suppression and
  the bounded 64-entry ordered event queue with drop accounting are unchanged.
- **Diff-based layer/monitor events.** Pure `state::diff_state_events` emits
  `layer.opened` for newly mapped `(key, namespace)` layers and
  `layer.closed` for unmapped/removed or namespace-changed mapped layers,
  with bounded hex payload `ns=<hex> key=<hex>`; `monitor.layout_changed` when
  output geometry/scale, usable area or the mapped layer signature changes;
  `monitor.removed` + `monitor.added` when `output_name` changes; and
  `layer.closed` for mapped layers on authority-session change before
  `config.reloaded`. Existing `config.reloaded` conditions are preserved for
  backward compatibility. In the single-output lab `monitor.focused` has no
  real focus transition and `workspace.move_to_monitor` has no real workspace
  transition, so neither is synthesized; both are supported in protocol/shim
  for future/multi-output use. `monitor.removed` is not faked on authority
  end (the adapter socket closes and the adapter exits).
- **Initial startup ordering and reload semantics.** On the first successful
  adapter install only (never on reload), once the generation-stamped watch
  returns a valid snapshot, the adapter enqueues `monitor.added` callbacks
  first and then `hyprland.start` callbacks, preserving each event's
  registration order and the bounded queue semantics. `hyprland.start` fires
  exactly once per initial successful install; accepted/rejected reloads fire
  only `config.reloaded` and never replay startup hooks. A reconnecting
  adapter process is a fresh config load and therefore fires its own initial
  `monitor.added`/`hyprland.start` once, documented semantics; existing
  authority session state is read from the snapshot, and adapter-only env
  state/bindings exist only while that adapter process is connected.
- **Bounded `hl.env` reporting and application.** `hl.env(name, value)` is
  reported at load and from runtime callbacks through bounded `env` records
  (`env\t<name>\t<hex-value>`; protocol also accepts runtime lines). Names
  must match `[A-Za-z_][A-Za-z0-9_]*` and be <=64 bytes; values are <=512
  bytes with no control/DEL characters; at most 64 distinct entries and
  4,096 total name+value bytes; duplicates replace the previous value.
  Invalid/oversize/limit calls bump bounded `env_rejected`/reason counters
  without failing config install. The adapter stores the last accepted env
  map with the installed runtime/config: initial and reload commits swap it
  atomically; rejected/failed installs or reloads keep the last-known-good
  map; runtime `env` lines update it for subsequent children; process exit
  clears it. Every adapter-spawned process (dispatch alias shell children and
  runtime `exec_cmd` children) receives the map through explicit
  `Command::envs(...)`; the adapter's own environment, authority and worker
  environment are never mutated. Only env names (never values) are logged.
- **Runtime `hl.exec_cmd` and `hl.dispatch(hl.dsp.exec_cmd(...))`.** At config
  load `hl.exec_cmd` retains its recorded-only behaviour and never spawns. In
  `serve_mode` callbacks/invokes it accepts a closed printable non-control
  command string of 1..=1,024 bytes (pinned `;`, `&&`, spaces allowed) and
  emits the bounded runtime action `action exec_cmd <hex-command>` (counted
  under the existing 64-action/callback bound); `hl.dispatch(hl.dsp.exec_cmd(cmd))`
  maps to the same action. Non-empty options tables (for example qconsole's
  `workspace =` placement option) and invalid/oversize/control commands are
  rejected and counted (`action_rejected reason=exec_cmd_options|exec_cmd_invalid`),
  never approximated. The adapter validates the decoded command behind the
  existing closed protocol bound, refuses/counts while authority state is
  unavailable or locked, enforces `MAX_CHILDREN=16` (17th logs
  `event exec_cmd result=full`), spawns via `/bin/sh -c` with stdin/stdout/stderr
  null, process group 0 and the installed env map, logs bounded outcomes
  (`event exec_cmd result=spawned pid=... bytes=... source=runtime`, or
  `rejected`/`full`/`spawn_failed`) without logging command contents, and
  records accepted/rejected action classes for D213 truthful invoke results.
  Failed/rejected actions are rejected; spawn failures are rejected. All
  adapter children (alias and runtime exec) are reaped in the loop and their
  process groups are killed on graceful adapter exit and `Drop`, preventing
  background/sleep commands from accumulating or lingering.
- **Lab isolation and proof.** Real pinned-config court fixtures use a private
  Omarchy root mirror with symlinks for all stock entries and recording stubs
  (exit 0) only for the pinned autostart command names (`dbus-update-activation-environment`,
  `omarchy-launch-shell`, `omarchy-provision-first-run`,
  `omarchy-provision-next-boot`, `systemctl`, `omarchy-powerprofiles-init`,
  `omarchy-hyprland-software-rendering`, `omarchy-hyprland-monitor-watch`,
  `omarchy-drive-automount`, `omarchy-hook`, and `sleep` only for the exact
  `sleep 2` autostart argument; other `sleep` calls execute the real binary).
  Stock Omarchy files are never modified. Composite working-day scenarios
  assert the stub set ran once and no duplicate real shell/layer/geometry/
  pixel oracle changed; a dedicated pinned-config court asserts the exact
  nine-command autostart emission order (byte lengths), the 14 stub
  invocations as a multiset, 19 applied pinned envs with zero rejections,
  no values logged, and no startup replay after an accepted reload. Separate
  custom-config tests prove real command execution and env propagation to
  alias and startup-hook commands, dispatch `exec_cmd`, invalid/control/
  options/lock/child-limit refusals, reload env swap and last-known-good
  retention after a rejected reload, real initial `monitor.added` and
  `layer.opened`/`layer.closed`/`monitor.layout_changed` through a real
  layer-shell client, and process-group cleanup of 16 live children on
  graceful quit. Remaining: multi-output monitor focus/removed transitions,
  runtime workspace-rule/config/animation effects, placements for
  `exec_cmd` options, and physical/drop-in scope stay open/not claimed.

## 116. Executable Performance Atlas baseline: whole-deployment measurement court (D217)

- **Command and artifact contract.** `./lab/run perf-baseline` runs
  `tests/perf_baseline.rs::whole_deployment_performance_baseline_court`
  (`#[ignore]`, release profile, `--features lab-hooks`, offline, bounded
  `PIKES_PERF_BASELINE_TIMEOUT=600`) in the pinned laboratory image. It writes
  ordered `key=value` lines to `perf-baseline-summary.txt` and a human summary
  to `perf-baseline-human.txt` under the lab artifact directory, prints the
  human summary and both artifact paths, and exits non-zero if any correctness
  oracle or bounded idle/cgroup/cleanup assertion fails. The court is
  lab/test-only and adds no production compositor source, hooks, dependency or
  budget revision.
- **Real deployment under test.** The court starts a real bounded
  software-headless 320x240 authority + separate software presentation worker
  with the M1.2 WM, private input-source IPC, trusted controller (`input`
  capability), trusted capture controller and empty data-control allowlist. It
  spawns the real external Lua adapter (`pikes-compat-lua`, trusted load of a
  byte-identical private copy of the pinned `/usr/share/omarchy/config/hypr`
  config with the shared Omarchy autostart-stub mirror), the real external
  Hyprland IPC adapter (`pikes-compat-hypr`, default interval, private runtime
  signature), a compiled real GTK3 3.24.52 fixture client and a real unmodified
  foot 1.29.0 terminal with its PTY fixture child. Nothing on the host is used
  and no unrelated process is sampled.
- **Correctness oracles first (no measurement-only run).** Before any metric
  is accepted the court asserts: adapter/config install `records=230 native=84
  aliases=95 globals=51 skipped=22`, `bindings_rejected=0`, the pinned startup
  stub set ran once (14 stub commands, `omarchy-launch-shell` count 1), Hyprland
  `j/status` reports `{"configProvider":"lua"}` and `j/monitors` reports
  320x240; real GTK/foot windows map with positive, in-bounds, pairwise
  disjoint 320x240 tile geometry matching Hyprland `j/clients` pid/address/
  class/size; the worker-published output header reports epoch, 320x240 and the
  current worker pid; a deterministic 40x30 client frame matches exact
  inner-rectangle pixels; real GTK pointer-click + key input yields the app-log
  oracle `entry=a`; broker key events, `synthetic-key` ctl events and
  `ControlCommand::Input` agent key taps all reach the targeted client with
  modifier/held-state cleanup; five real-worker captures return bounded
  `ppm_p6` images with matching dimensions/hash and `fresh_worker`/
  `presentation_worker` metadata; three Lua adapter reloads advance
  `bindings_generation` 1->4 while retaining the 230/84/95/51 record counts,
  clear config error, keep both adapters alive and do **not** replay startup
  stubs. A bounded quiescence settle prevents pending Lua rule/callback work
  from polluting measured status deltas.
- **Verified process-tree measurement.** Roles are admitted only after
  identity checks: authority (`pikes session` cmdline + runtime dir, parent
  test process), worker (`status.worker_pid`, authority parent, `worker` and
  `320x240` argv, exact `--epoch` match), Lua adapter (binary/runtime/config/
  home cmdline), Hypr adapter (binary/runtime/signature cmdline), GTK client
  (fixture binary + runtime log cmdline), foot client (`foot`, runtime, fixture
  cmdline) and foot PTY child (foot parent + fixture proof cmdline). The
  artifact records the exact PID set and role labels. Per-process and total
  PSS/RSS/USS/shared/private are parsed from `/proc/<pid>/smaps_rollup` as the
  per-field maximum over 3 bounded samples 10 ms apart; missing/malformed
  required fields are hard errors (never zero-filled).
- **Idle verification.** Over a 1000 ms window with no authority polling the
  court samples per-role `/proc/<pid>/task/*/schedstat` runtime nanoseconds
  (with `/proc/<pid>/stat` ticks fallback) and per-task context switches
  before/after, plus the combined authority+worker+adapter total. It asserts
  regression bounds for authority (<=10 ms / <=20 ctx), worker (<=10 ms /
  <=20 ctx), Lua adapter (<=3 ms / <=35 ctx), Hypr adapter (<=5 ms / <=20 ctx)
  and the combined group (<=10 ms / <=75 ctx); no new polling is introduced.
- **Timing distribution contract.** Small bounded samples (counts: startup 1
  each, window map/first frame 2, deterministic frame present 20, broker input
  12, ctl input 12, agent input 6, capture 5, reload 3) are reported with
  sample count, median, p95, p99 and worst in microseconds using nearest-rank
  percentiles. Window-map/first-frame timing includes harness control IPC and
  5 ms poll granularity; all values are bounded-VM software-headless baseline
  timings, not physical or real-time guarantees. Startup covers authority
  launch/ready, Lua adapter configured, Hypr adapter ready and combined
  deployment readiness; frame timing verifies exact inner-rectangle pixels for
  each measured update; input timing covers trusted input-source broker, lab
  synthetic-key ctl and agent `ControlCommand::Input`; reload timing is the
  real bounded Lua adapter reload transaction; capture timing is the real
  per-window capture round-trip with descriptor verification.
- **Pixel-traffic baseline.** For the deterministic partial-damage update the
  court records observed `worker_composed_pixels`/`snapshot_bytes_copied`
  deltas and the fixed software output publication geometry. Measured result:
  4,800 B changed/snapshot payload, 15,225 px (60,900 B) worker damage
  rectangle (145x105 tile+border under pinned border 2), 76,800 px (307,200 B)
  full-frame pixel payload written per present (+64 B header = 307,264 B),
  ratio 5.044x, output file 614,464 B. Nested-presenter full-frame bytes are
  explicitly `NOT_MEASURED` (`nested presenter is not active in the
  software-headless deployment baseline`); no production instrument/counter
  was added and no number is fabricated.
- **Scope and honesty labels.** Artifacts carry `claim=pikes_only`,
  `backend=software-headless`, 320x240, release profile, `presenter=worker`,
  `worker_presenter=software`, `snapshot_transport=copy`,
  `hyprland_reference=BLOCKED`, `paired_comparison=BLOCKED` (reason: no
  authorized pinned reference image), `physical_display_claim=NO`,
  `input_to_photon_claim=NO` and bound-scope text. Cgroup `memory.max`,
  `memory.peak`/`current` before/after, `memory.events` `oom_kill`/`oom` deltas
  and cleanup-all-reaped are recorded and asserted (delta `oom_kill=0`).
  Paired Hyprland comparison, supervisor-inclusive/whole-session identical-
  services measurement, full benchmark matrix, multi-output/GPU/physical
  claims and performance improvements remain open/blocked. Pure `/proc`,
  timing, pixel-traffic and summary-format helpers live in
  `tests/common/perf.rs` and are covered by five default-suite tests in
  `tests/perf_baseline.rs` (no runtime/syscall dependency).
