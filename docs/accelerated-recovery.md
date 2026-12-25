# Accelerated recovery research note (M2 pre-work)

Status: **research note only**. No code, no hardware/VM/VKMS run, no R2/R3
claim. This note is aligned with `docs/contracts.md`, `docs/decisions.md`
(especially D15), `docs/upstreams.md`, and `docs/smithay-seam.md`.

**Citation rule for this file:** every external URL shown below is a primary
source fetched on **2026-12-25**; that access date applies to every external
link in this document. Repository paths (for example `docs/smithay-seam.md`)
are local source facts, not external URLs. Where an external source could not
be fetched or its content did not cover a claim, that is stated explicitly.
Labels used throughout: **[Fact]** = observed in a cited source or the local
pinned source audit; **[Inference]** = reasoning from cited facts, not yet
tested; **[Hypothesis]** = proposed M2 experiment, not an existing API.

---

## 1. Scope and non-claims

- **[Fact]** This note does not execute anything. There are no hardware tests,
  no VKMS tests, no DRM ioctl runs, no GPU client runs, no benchmark numbers,
  and no R2/R3/R4 claims. The only R1 evidence remains `docs/evidence.md`.
- **[Fact]** No Smithay, kernel, Mesa, libseat/seatd, KWin, Qt, wlroots, Sway
  or labwc source was modified or prototype-built for this note. Smithay
  observations are quoted from the locked 0.7.1 source audit in
  `docs/smithay-seam.md`; upstream protocol/kernel behavior is quoted from the
  live primary docs/XML listed in §9.
- **[Fact]** The lab image recorded in `docs/upstreams.md` has no Mesa/EGL/
  GBM/libdrm/libseat/udev packages and the `drm`/`gbm`/`libseat` crate sources
  are not cached; those are M2 blockers, not measured facts about those
  libraries. (Local: `docs/upstreams.md` §1.1, §5.4; `docs/smithay-seam.md`
  §5.4.)
- **[Fact]** The upstream `linux-dmabuf-v1.xml` on the main branch advertises
  v6 (`set_sampling_device`, v6 feedback rules), while the repository's pinned
  `wayland-protocols 0.32.8` XML records `zwp_linux_dmabuf_v1` v5
  (`docs/upstreams.md` §1.1). Pikes must advertise only versions it actually
  implements; this note describes both where relevant and does not assume v6
  is available. [linux-dmabuf-v1.xml](https://gitlab.freedesktop.org/wayland/wayland-protocols/-/raw/main/stable/linux-dmabuf/linux-dmabuf-v1.xml)
  (accessed 2026-12-25).
- **[Fact]** Unverified in this note: kernel behavior on DRM master close/process
  kill (KMS state, pending flip event, out-fence delivery); libseat/seatd
  internals (sourcehut returned a bot challenge; only the README mirror was
  read); KWin/Qt6 reconnect internals (the KDE wiki page returned no textual
  content; the Qt "Wayland and Qt" page does not mention reconnect); Sway/labwc
  handover branches were not inspected; amdgpu/i915 reset source was not read
  beyond the cited kernel documentation.
- **Non-claims:** no transparent recovery promise after GPU reset/device loss
  (R4), no physical-scanout proof on real hardware, no claim that VKMS is
  equivalent to hardware, and no claim that Pikes is compatible with
  `wl-restart` or client-reconnect schemes.

---

## 2. Wayland/DMA-BUF buffer lifetime and synchronization

### 2.1 Normative wl_buffer / wl_surface semantics

**[Fact]** The Wayland core protocol states:

- `wl_surface.attach`: "Committing a pending wl_buffer allows the compositor to
  read the pixels in the wl_buffer. The compositor may access the pixels at any
  time after the wl_surface.commit request. When the compositor will not access
  the pixels anymore, it will send the wl_buffer.release event. Only after
  receiving wl_buffer.release, the client may reuse the wl_buffer." It also
  states that destroying a buffer before release is allowed if storage is not
  re-used, and "if the client destroys the wl_buffer before receiving the
  wl_buffer.release event and mutates the underlying buffer storage, the
  surface contents become undefined immediately." Destroying after release
  does not change surface contents. If a pending buffer was committed to more
  than one surface, `wl_buffer.release` delivery becomes undefined.
  [wayland.xml](https://gitlab.freedesktop.org/wayland/wayland/-/raw/main/protocol/wayland.xml)
  (accessed 2026-12-25).
- `wl_buffer.release` is "Sent when this wl_buffer is no longer used by the
  compositor." The event description notes it may arrive before the frame
  callback because the compositor keeps a copy (for example as a GL texture),
  immediately freeing the client to reuse storage. [wayland.xml](https://gitlab.freedesktop.org/wayland/wayland/-/raw/main/protocol/wayland.xml)
  (accessed 2026-12-25).
- `wl_surface.get_release` (v7) creates a per-commit release callback: "The
  compositor will release the buffer when it has finished its usage of the
  underlying storage for the relevant commit. Once the client receives this
  event, and assuming the associated buffer is not pending release from other
  wl_surface.commit requests, the client can safely re-use the buffer."
  [wayland.xml](https://gitlab.freedesktop.org/wayland/wayland/-/raw/main/protocol/wayland.xml)
  (accessed 2026-12-25).
- `wl_surface.commit` atomically applies a Content Update from double-buffered
  pending state; the buffer is applied before all other state; content updates
  may carry constraints from other interfaces. [wayland.xml](https://gitlab.freedesktop.org/wayland/wayland/-/raw/main/protocol/wayland.xml)
  (accessed 2026-12-25).
- `wl_surface.frame` is a frame-throttling request: "Request a notification
  when it is a good time to start drawing a new frame" and a server "should
  avoid signaling the frame callbacks if the surface is not visible". It is not
  proof of physical presentation. [wayland.xml](https://gitlab.freedesktop.org/wayland/wayland/-/raw/main/protocol/wayland.xml)
  (accessed 2026-12-25).
- If a pending buffer has been destroyed before commit, the result is
  "not specified"; some compositors remove content, others do not. [wayland.xml](https://gitlab.freedesktop.org/wayland/wayland/-/raw/main/protocol/wayland.xml)
  (accessed 2026-12-25).

**[Inference]** Pikes may rely on "client must not overwrite before release"
only for protocol-compliant clients and only while the release obligation is
unfulfilled. After release, the client is explicitly permitted to overwrite;
the authority's retained fd would keep the allocation alive but not preserve
the old pixels. A client that destroys/mutates before release can make contents
undefined immediately, so any recovery design must not treat an unreleased
buffer as immutable against a hostile/buggy client without a copy.

### 2.2 linux-dmabuf import/export and feedback

**[Fact]** `zwp_linux_dmabuf_v1` / `zwp_linux_buffer_params_v1` state:

- "The dmabuf file descriptors relayed to the server will stay valid for the
  whole lifetime of the wl_buffer. This means the server may at any time use
  those fds to import the dmabuf into any kernel sub-system that might accept
  it."
- Clients must not make more attachments after sending a buffer.
- If the underlying stack later fails (for example device hot-unplug), after
  the `wl_buffer` was created the compositor "must not raise protocol errors to
  the client when dmabuf import later fails."
- Unless another extension says otherwise, "implicit synchronization is used.
  In other words, compositors and clients must wait and signal fences
  implicitly passed via the DMA-BUF's reservation mechanism."
  [linux-dmabuf-v1.xml](https://gitlab.freedesktop.org/wayland/wayland-protocols/-/raw/main/stable/linux-dmabuf/linux-dmabuf-v1.xml)
  (accessed 2026-12-25).
- v4+ replaced `format`/`modifier` events with `zwp_linux_dmabuf_feedback_v1`:
  a read-only, immutable-format-table fd, preference tranches with
  `tranche_target_device`, `tranche_formats`, `tranche_done`, and `done`; v6
  adds the `sampling` tranche flag requirement and removes `main_device`; the
  legacy `scanout` tranche flag is a hint that direct scan-out may be
  attempted. [linux-dmabuf-v1.xml](https://gitlab.freedesktop.org/wayland/wayland-protocols/-/raw/main/stable/linux-dmabuf/linux-dmabuf-v1.xml)
  (accessed 2026-12-25).

**[Fact]** Kernel DMA-BUF documentation states that a DMA-BUF fd is a
ref-counted handle to an exporter-owned allocation; the exporter "decides about
the actual backing storage where this allocation happens" and may migrate
scatterlists; `dma_buf_put()` releases the final reference and calls the
exporter's `release`. CPU `mmap` requires `DMA_BUF_IOCTL_SYNC` bracketing for
coherency, and that ioctl "only provides cache coherency. It does not prevent
other processes or devices from accessing the memory at the same time"; the
client must wait for readiness and must not submit follow-up work until after
`SYNC_END`. Exported sync files are snapshots of the current fences; the
export/submit/import sequence is "not a single atomic operation" and ordering
requires userspace locking. Pinning is for limited uses like scanout and "It is
not permitted to allow userspace to pin arbitrary amounts of buffers through
this interface." [dma-buf docs](https://docs.kernel.org/driver-api/dma-buf.html)
(accessed 2026-12-25).
**[Fact]** Userspace buffer exchange docs require format, modifier,
dimensions, per-plane offset/stride, and note there is no universal allocation
interface; subsystems import dma-bufs into their own native handles and buffer
metadata is negotiated by intersecting format/modifier lists. [Exchanging
pixel buffers](https://docs.kernel.org/userspace-api/dma-buf-alloc-exchange.html)
(accessed 2026-12-25).

**[Inference]** A client DMA-BUF fd is a lifetime handle, not a committed-image
snapshot. After release the client can legally overwrite or re-render the
allocation, an exporter may move backing storage when unpinned, the contents
may be compressed/tiled in a driver-specific modifier, and CPU readback is
neither free nor atomic without synchronization. Holding a dup fd prevents the
allocation from being freed, but does not make the earlier pixel state
recoverable. Therefore D15's statement that "a client dmabuf fd is not a
recoverable committed image after release" follows directly from protocol and
kernel lifetime rules, not merely from implementation caution. (Local:
`docs/decisions.md` D15.)

**[Inference]** For a Pikes worker epoch, dmabuf feedback must be derived from
the current worker's actual import/scanout capabilities. On worker replacement,
capabilities may change; already-created client buffers may fail re-import for
reasons the client could not predict, and the protocol explicitly requires not
raising a protocol error for later import failure. Authority-owned feedback
state must therefore be epoch-scoped and clients must be handled via
failed/quarantine paths, not connection kills.

### 2.3 Explicit sync (`linux-drm-syncobj-v1`) acquire/release points and timelines

**[Fact]** `wp_linux_drm_syncobj_manager_v1` imports a DRM syncobj timeline
fd; `wp_linux_drm_syncobj_surface_v1` attaches per-surface explicit
synchronization. Its specification states:

- `set_acquire_point`: "Set the timeline point that must be signalled before
  the compositor may sample from the buffer attached with wl_surface.attach."
- `set_release_point`: "Set the timeline point that must be signalled by the
  compositor when it has finished its usage of the buffer attached with
  wl_surface.attach for the relevant commit." Once signaled (and assuming no
  other pending release), "no additional explicit or implicit synchronization
  with the compositor is required to safely re-use the buffer."
- "As long as the wp_linux_drm_syncobj_surface_v1 object is alive, the
  compositor may ignore implicit synchronization for buffers attached and
  committed to the wl_surface. The delivery of wl_buffer.release events for
  buffers attached to the surface becomes undefined."
- Clients must set both acquire and release points iff a non-null buffer is
  attached; both are double-buffered per commit; same-timeline acquire must be
  strictly less than release or `conflicting_points` is raised.
- Clients cannot rely on release being signaled after acquire: "compositors may
  release buffers without ever reading from them", presentation paths may
  differ, and release points may be signaled out of order. "Because signaling a
  timeline point also signals every previous point, it is generally not safe to
  use the same timeline object for the release points of multiple buffers"; the
  spec strongly recommends a separate timeline per buffer for release points.
  [linux-drm-syncobj-v1.xml](https://gitlab.freedesktop.org/wayland/wayland-protocols/-/raw/main/staging/linux-drm-syncobj/linux-drm-syncobj-v1.xml)
  (accessed 2026-12-25).

**[Fact]** DRM sync objects are kernel containers around a `dma_fence`
(binary) or a `dma_fence_chain` timeline point. A syncobj can be imported and
exported as a persistent fd shared between processes; exported fds and imported
handles own a reference to the same underlying syncobj, which is freed only
when the last reference drops. Timeline points can be waited on host-side, via
eventfd, or transferred; sync-file import/export is an immutable snapshot of
the fence at export/import time; signaling a timeline point propagates to
previous points. [DRM Memory Management §DRM Sync
Objects](https://docs.kernel.org/gpu/drm-mm.html) (accessed 2026-12-25).

**[Inference]** For Pikes, explicit sync splits the "safe to reuse" permission
away from `wl_buffer.release` (which becomes undefined) into the release
timeline point. The authority must own the commit's acquire/release point
metadata and the existence/lifetime of the imported timeline fds, because a
replacement worker needs them to continue the protocol correctly. A worker must
not signal a release point until the authority has proof that the matching use
(and all outputs) is retired; otherwise it permits the client to overwrite
stored pixels while scanout/read may still use them. Conversely, a release
point must not be signaled just because an acquire point completed or because a
render call returned. The protocol's own warning about out-of-order signaling
means the authority cannot collapse multiple buffers onto one release timeline.

**[Inference]** If the worker dies before signaling a release point, the
client's timeline point remains unsignaled; well-behaved clients must not reuse
that buffer. That can preserve contents for recovery, but it also stalls the
client. A replacement worker needs the old commit's pending release point(s)
from the authority to signal them later when retirement is proven. If the GPU
was reset, kernel fences may complete with error and buffer contents may be
gone; signaling the release point as if successful would be fabricated
completion (see §5/§7).

### 2.4 Implicit sync/fences

**[Fact]** With implicit sync (the linux-dmabuf default), synchronization
travels in the dma-buf's reservation object (`dma_resv`) as `dma_fence`s.
`dma_buf` docs define fence usage classes `KERNEL < WRITE < READ < BOOKKEEP`,
require importers to wait on the exclusive fence before mapping, and define
`DMA_BUF_IOCTL_EXPORT_SYNC_FILE`/`IMPORT_SYNC_FILE` and `poll()` on the fd as
userspace-visible fence mechanisms. [dma-buf docs](https://docs.kernel.org/driver-api/dma-buf.html)
(accessed 2026-12-25).

**[Fact]** DRM atomic commit documentation requires the driver to "wait for
any pending rendering to the new framebuffers to complete before executing the
flip. It should also wait for any pending rendering from other drivers if the
underlying buffer is a shared dma-buf", while "Nonblocking commits must not
wait for rendering in the context of this callback." Plane state exposes
`IN_FENCE_FD`; CRTC exposes `OUT_FENCE_PTR`. [drm-kms docs](https://docs.kernel.org/gpu/drm-kms.html)
(accessed 2026-12-25).

**[Inference]** In the implicit path the kernel reservation object can outlive
the submitting client or worker as long as some kernel/user reference keeps the
dma-buf alive, so a replacement worker re-importing the same dma-buf may
inherit the same pending fences. That does not replace the compositor's
obligation to know when it is safe to release the client's buffer or release
timeline point, and it does not tell the authority whether a dead worker's KMS
commit ever completed.

### 2.5 Outstanding GPU work, client/worker death, dma-fence behavior

**[Fact]** The DMA-BUF/DMA-fence cross-driver contract says:

- "Fences must complete in a reasonable time. Fences which represent kernels
  and shaders submitted by userspace, which could run forever, must be backed
  up by timeout and gpu hang recovery code. Minimally that code must prevent
  further command submission and force complete all in-flight fences, e.g. when
  the driver or hardware do not support gpu reset, or if the gpu reset failed
  for some reason."
- A fence can transition only unsignaled→signaled; signaling again is
  ineffective. Drivers may set an error code before signaling; documented
  examples include `-ENODATA`, `-ECANCELED` (cancelled context), `-ETIME`
  (timeout/possible reset). Callbacks may run in atomic/IRQ context.
- Indefinite, future, proxy or userspace-owned fences must not be mixed into
  kernel DMA fences; the document explains they create unavoidable dependency
  cycles and deadlocks. [dma-buf docs](https://docs.kernel.org/driver-api/dma-buf.html)
  (accessed 2026-12-25).

**[Fact]** DRM device-loss documentation requires that on device hot-unplug,
"All GPU jobs that can no longer run must have their fences force-signalled to
avoid inflicting hangs on userspace. The associated error code is ENODEV." On
device reset, the kernel mode driver checks for a needed reset, performs it, and
propagates errors through `dma_fence_set_error()`; the DRM scheduler can set
error codes on all pending fences when hardware submissions are restarted after
a reset, and "After a reset, KMD should reject new command submissions for
affected contexts." [drm-uapi docs](https://docs.kernel.org/gpu/drm-uapi.html)
(accessed 2026-12-25).

**[Fact]** The DRM GPU scheduler's `timedout_job` documentation describes reset
recovery: stop impacted schedulers (`drm_sched_stop`), kill the faulty entity
(or remove the ring for firmware schedulers), issue a driver-specific GPU reset,
resubmit/restart where applicable, and restart schedulers; drivers with global
reset needs use an ordered workqueue to serialize timeout handlers. [DRM Memory
Management §GPU Scheduler](https://docs.kernel.org/gpu/drm-mm.html) (accessed
2026-12-25).

**[Fact]** i915 documentation states that GT workarounds are re-applied "on
GPU reset, suspend/resume", engine workarounds are applied whenever an engine is
reset, GuC firmware is reloaded after a GPU reset, and GuC reset races can lose
G2H responses so reset code must disable submission before scrubbing missing
responses. It also documents that a submitted request holds a reference to its
`i915_gem_context` "to ensure the hardware has access to the state until it has
finished all pending writes." [i915 docs](https://docs.kernel.org/gpu/i915.html)
(accessed 2026-12-25). The amdgpu documentation index lists a debugfs
`amdgpu_gpu_recover` control and RAS reboot behavior for unrecoverable errors;
the specific reset state machine was not read here. [amdgpu docs](https://docs.kernel.org/gpu/amdgpu/index.html)
(accessed 2026-12-25).

**[Inference]** For a client process death: it is not safe to assume its
submitted GPU work is cancelled immediately. At minimum, driver docs show
requests can hold context references until completion, and dma-fence rules
require every fence to complete, including force-completion with error during
hang/device failure. Whether a particular driver cancels, preempts or lets a
context's work finish after fd close is driver-specific and was not tested.

**[Inference]** For a worker process death: there are two distinct workloads.
(1) Worker GPU rendering jobs: kernel/driver fence rules apply; in-flight work
may finish or be cancelled with error, but the authority must observe kernel
fences/out-fences rather than assume. (2) Worker KMS commits: the fetched kernel
docs describe DRM master switching on close/open and required DRM_MASTER
privileges, but they do **not** specify what happens to a pending atomic
commit, a pending page-flip event, an already-submitted out-fence fd, or the
CRTC's current scanout buffer when the master drm_file closes. Those are
explicit unknowns/blockers requiring the M2 (d) court. [drm-uapi docs](https://docs.kernel.org/gpu/drm-uapi.html)
(accessed 2026-12-25).

**[Inference]** Implications for outstanding-use tracking:

- Each committed resource use needs an authority record keyed by resource
  identity/generation, commit sequence, worker epoch, affected outputs,
  acquire/release points (if explicit), and proof state. "Proof pending" must
  behave as an outstanding use, never as retired.
- An unknown outcome after worker death must not be converted to "retired" or
  "safe to release". The only safe outcomes are (a) independent proof of
  retirement, (b) a device-loss/epoch event that classifies the use as
  unrecoverable (R4 non-claim), or (c) bounded quarantine (never reuse/release).
- No stale worker completion may retire a use from a newer epoch; the current
  epoch's resources remain outstanding until proved.

---

## 3. DRM/KMS presentation and completion evidence

### 3.1 Atomic modesetting, page-flip, out-fence, vblank

**[Fact]** From the KMS/uAPI documentation:

- `DRM_MODE_ATOMIC_TEST_ONLY`: "Do not apply the atomic commit, instead check
  whether the hardware supports this configuration." The atomic design notes
  that no hardware changes are allowed when a commit would fail, which is what
  makes TEST_ONLY possible. [drm-kms docs](https://docs.kernel.org/gpu/drm-kms.html)
  (accessed 2026-12-25).
- `DRM_MODE_ATOMIC_NONBLOCK` returns immediately after validation; atomic
  commit returns `-EBUSY` when a nonblocking update is requested and an earlier
  update is pending. The docs state drivers "are allowed to support a queue of
  outstanding updates, but currently no driver supports that"; a synchronous
  update must wait for preceding updates. [drm-kms docs](https://docs.kernel.org/gpu/drm-kms.html)
  (accessed 2026-12-25).
- `DRM_MODE_ATOMIC_ALLOW_MODESET` is required when a commit might cause
  temporary/transient visible artifacts. [drm-uapi docs](https://docs.kernel.org/gpu/drm-uapi.html)
  (accessed 2026-12-25).
- `DRM_MODE_PAGE_FLIP_EVENT` requests a `DRM_EVENT_FLIP_COMPLETE` vblank event
  per CRTC included in an atomic commit; a CRTC is included if one of its
  properties is set or a linked connector/plane property is set. [drm-uapi docs](https://docs.kernel.org/gpu/drm-uapi.html)
  (accessed 2026-12-25).
- `drm_crtc_state.event` semantics: for an enabled CRTC at commit end, "the
  vblank timestamp and counter must be for the vblank right before the first
  frame that scans out the new set of buffers" and the event can only be sent
  out after hardware stopped scanning out the old buffers. For a disabled CRTC,
  the event can be sent after hardware stopped scanning current buffers, with
  the last vblank timestamp/counter before shutoff. Drivers without vblank
  support can set `no_vblank`, causing DRM atomic helpers to send a **fake**
  vblank event (`drm_atomic_helper_fake_vblank()`). [drm-kms docs](https://docs.kernel.org/gpu/drm-kms.html)
  (accessed 2026-12-25).
- `OUT_FENCE_PTR`: "This Sync File contains the CRTC fence that will be
  signaled when all framebuffers present on the Atomic Commit request for that
  given CRTC are scanned out on the screen." On TEST_ONLY the out fence is -1;
  on other failure the returned out-fence fd is -1. `IN_FENCE_FD` is a Sync
  File the kernel must wait on before showing the plane's framebuffer.
  [drm-kms docs](https://docs.kernel.org/gpu/drm-kms.html) (accessed
  2026-12-25).
- `drm_crtc_commit` tracks per-commit `hw_done` (hardware register changes
  written), `flip_done` ("signaled when the hardware has flipped to the new set
  of buffers. Signals at the same time as when the drm event for this commit is
  sent to userspace, or when an out-fence is signalled"), and `cleanup_done`
  (after old buffers are cleaned up; "can only happen after a vblank wait
  completed"). Ordering between `flip_done` and `hw_done` is
  driver/state-dependent; `cleanup_done` is the terminal event. [drm-kms docs](https://docs.kernel.org/gpu/drm-kms.html)
  (accessed 2026-12-25).
- Drivers "are not allowed to shut down any display pipe successfully enabled
  through an atomic commit on their own. Doing so can result in compositors
  crashing if a page flip is suddenly rejected because the pipe is off."
  Page flips on a disabled CRTC should return `-EINVAL`. CRTC `ACTIVE`,
  `MODE_ID`, and connector DPMS remapping are defined in standard properties.
  [drm-kms docs](https://docs.kernel.org/gpu/drm-kms.html) (accessed
  2026-12-25).
- Vblank tracking has `drm_crtc_vblank_off/on` which save/restore the vblank
  count because hardware counters may reset during modeset; drivers must call
  them. [drm-kms docs](https://docs.kernel.org/gpu/drm-kms.html) (accessed
  2026-12-25).
- Dumb buffers are linear KMS buffers, "not suitable for hardware-accelerated
  rendering", and "not suitable to be displayed on any other device than the
  KMS device where they were allocated from." `DRM_IOCTL_MODE_RMFB` warns that
  removing a framebuffer currently in use on an enabled plane will disable that
  plane and may also disable the linked CRTC. [drm-kms docs](https://docs.kernel.org/gpu/drm-kms.html)
  and [drm-uapi docs](https://docs.kernel.org/gpu/drm-uapi.html) (accessed
  2026-12-25).
- PRIME/dmabuf import permanently pins backing storage in the generic helper
  path, which the docs describe as acceptable for scanout but not for sharing
  rendering buffers; AddFB2 accepts per-plane handles/offsets/pitches and
  modifiers. [DRM Memory Management §PRIME](https://docs.kernel.org/gpu/drm-mm.html)
  and [drm-uapi docs](https://docs.kernel.org/gpu/drm-uapi.html) (accessed
  2026-12-25).

### 3.2 DRM master, leases, render nodes, and ownership

**[Fact]** Kernel docs state there is exactly one current `drm_master` per DRM
device; it can be switched through `DROP_MASTER`/`SET_MASTER`, or implicitly by
closing/opening the primary device node. Modern modesetting ioctls require
`DRM_MASTER`, and the current master is assumed to own non-shareable display
hardware. `DRM_ROOT_ONLY` protects `SETMASTER`/`DROPMASTER`, "which e.g. logind
can call to force a non-behaving master (display compositor) into compliance."
Render nodes drop all modeset/global ioctls and the DRM-master concept. DRM
display resource leases let a master create a lessee master for a subset of
CRTC/connector/plane objects; the lessee keeps control "until the owner revokes
the lease, or the new DRM master is closed"; all leases are activated
simultaneously when the top-level owner changes via SETMASTER/DROPMASTER.
[drm-uapi docs](https://docs.kernel.org/gpu/drm-uapi.html) (accessed
2026-12-25).

**[Fact]** `DrmDeviceFd` in Smithay 0.7.1 tries `acquire_master_lock()` on
construction, sets `privileged` on success, logs a warning and assumes
unprivileged mode on failure, and releases master on the last reference drop;
its docs warn against constructing multiple `DrmDeviceFd`s from the same
underlying `DeviceFd` because one may release master early. `DrmDevice::pause`
releases master and `activate` tries to acquire it again; there is no
cross-process transfer API. (Local: `docs/smithay-seam.md` §4.1–4.3.)

### 3.3 What counts as trustworthy "scanout superseded/retired" evidence

**[Fact]** The strongest userspace-visible kernel evidence described by primary
docs is a **successful atomic commit that completed its flip**, evidenced by a
matching `DRM_EVENT_FLIP_COMPLETE`/vblank event or an out-fence signal. The
event's timestamp/counter must correspond to the vblank immediately before the
first frame scanning out the new buffers, and the out-fence is documented as
signaling when all framebuffers in that CRTC's commit have been scanned out.
`flip_done` signals at the same time as event/out-fence; `cleanup_done` occurs
later after old-buffer cleanup following a vblank wait. [drm-kms docs](https://docs.kernel.org/gpu/drm-kms.html)
(accessed 2026-12-25).

**[Fact]** Smithay's `RenderFrameResult::states`/`RenderElementState::ZeroCopy`
are **render-time assignment states** ("ZeroCopy means selected for a plane at
render/test time"), not physical scanout completion. `DrmEvent` exposes
`VBlank(crtc)` plus time/sequence metadata; `frame_submitted` is a worker
event-loop action; `DrmCompositor` keeps pending frame/buffer references until
the caller reports the matching vblank and calls `frame_submitted`. (Local:
`docs/smithay-seam.md` §3.3, §3.7.)

**[Inference]** A worker-sent "Presented" message, a successful `queue_frame`
return, or `RenderElementStates` cannot be scanout evidence by themselves. A
worker could report them before or without a real flip, and a dead worker's
message is not proof that the hardware retired old scanout.

Suggested evidence tiers for Pikes M2 (design hypothesis, not API):

| Tier | Evidence | What it proves | Limits |
|---|---|---|---|
| T0 | Worker IPC `Presented`/log/`frame_submitted` call | Worker's event loop observed something | Not proof; can be stale/fabricated; never acceptable alone |
| T1 | Worker-forwarded DRM vblank/page-flip event metadata (CRTC, counter, timestamp) | A real event reached the worker's DRM fd | Worker-attested; dies with worker; need epoch/seq/CRTC checks |
| T2 | Out-fence `sync_file` fd created by the DRM commit, held/observed by the authority (e.g. via `poll`/sync-file query) | Kernel CRTC fence signaled (all framebuffers in that CRTC commit scanned out, per kernel contract) | Worker selected the fd; authority must validate fd type/status/timestamps and pair it with CRTC/commit; still depends on kernel/driver trust; worker could fabricate a pre-signaled sync_file if Byzantine |
| T3 | Test-harness external capture / hardware probe / driver CRC used only in a court | Independent observation of output/composition | CRC computation/transform unspecified; not a general production API; requires test hardware/VM |

**[Fact]** DRM CRC docs warn that CRC computation may be unspecified and on
already-processed frames; userspace cannot rely on generating matching CRC
values, and in general can only compare CRCs of frames that should have the
same contents. [drm-uapi docs](https://docs.kernel.org/gpu/drm-uapi.html)
(accessed 2026-12-25). Writeback connectors write a CRTC's composition to a
memory framebuffer; they are not physical scanout evidence. [drm-kms docs](https://docs.kernel.org/gpu/drm-kms.html)
(accessed 2026-12-25).

**[Fact]** VKMS is "a software-only model of a KMS driver that is useful for
testing and for running X (or similar) on headless machines"; it can be
configured via configfs with multiple CRTCs/connectors/planes; its docs state
vblanks are simulated via hrtimers and mention a vblank-less virtual-hardware
mode that completes page flips immediately; it lists writeback/CRC support and
caveats as test features. [VKMS docs](https://docs.kernel.org/gpu/vkms.html)
(accessed 2026-12-25). Combined with `no_vblank` fake vblank in [drm-kms docs](https://docs.kernel.org/gpu/drm-kms.html),
VKMS/timer completion must be labeled **synthetic/contract** evidence, never
hardware scanout evidence.

**[Inference]** No tier proves physical photons without external hardware
observation. On real hardware, kernel out-fence/flip-complete is driver-attested
kernel evidence; it is much stronger than a worker report and survives worker
death if the authority holds the fence fd, but it is not a formal hardware
proof. A Pikes recovery claim must name the backend, evidence tier and the exact
invariants asserted.

### 3.4 What cannot be guaranteed after worker crash or GPU reset

**[Inference / unknown]** From the cited docs, the following are **not**
guaranteed and must be treated as unproven until the M2 courts test them:

- Fate of a pending nonblocking atomic commit, pending flip event, and
  already-created out-fence when the committing process dies/master closes.
  Kernel docs describe master switching and DRM_ROOT_ONLY drops, but not the
  KMS state transition on master close. [drm-uapi docs](https://docs.kernel.org/gpu/drm-uapi.html)
  (accessed 2026-12-25).
- Whether the display continues scanning the last framebuffer, blanks, or is
  restored to fbdev when the master exits. This is especially important for
  lock/blanking: it cannot be assumed that worker death blanks a locked screen.
- Whether a kernel out-fence created in the dead worker's process can still
  signal. **[Hypothesis]** Kernel `dma_fence`/sync_file lifetime should allow a
  fence to complete after the committing process dies if the authority holds a
  dup'd sync_file fd, but this must be tested; the docs do not state it for
  KMS out-fences.
- Delivery of events to a closed DRM fd; stale worker completions in IPC
  cannot be interpreted as current-epoch proof.
- GPU reset can destroy contexts and buffer contents; fences may complete with
  error; see §5. An old "restored frame" cannot be assumed intact in GPU
  memory after reset or device loss.
- No two workers can be simultaneous current DRM masters; a stalled old worker
  may still hold a seat/master/fd, so replacement acquisition may fail until it
  is killed or forcibly dropped.

---

## 4. Seat, logind, libseat/seatd ownership

### 4.1 logind control and device semantics

**[Fact]** `org.freedesktop.login1` documents:

- `TakeControl(force)` "allows a process to take exclusive managed device
  access-control for that session. Only one D-Bus connection can be a
  controller for a given session at any time. If the force argument is set
  (root only), an existing controller is kicked out and replaced. Otherwise,
  this method fails if there is already a controller." It is limited to
  D-Bus users with effective UID equal to the session user or root.
- `ReleaseControl()` drops control and "also releases all devices for which the
  controller requested ownership via TakeDevice(). Closing the D-Bus connection
  implicitly releases control as well."
- `SetType`/`SetDisplay`/`SetTTY` only work for the current controller and the
  session type/display/TTY is reset to its original value once control is
  released, "to help prevent a session from entering an inconsistent state, for
  example if the controller crashes."
- `TakeDevice(major, minor)` returns an fd and an `inactive` boolean; it is
  async-revoked/muted when the session is inactive and resumed when active;
  only the active controller can request; "any device can only be requested once.
  As long as you do not release it, further TakeDevice() calls will fail."
  `ReleaseControl()` or closing the D-Bus connection implicitly releases
  devices.
- `PauseDevice` types: `force` (already paused by logind, async notification),
  `pause` (controller gets limited time and must call `PauseDeviceComplete`,
  else logind may force/complete it), `gone` (device unplugged; no need to
  release; may request again for same major/minor if a new device appears).
  `PauseDevice` signals are sent before `PropertyChanged` for `Active`;
  inverse for `ResumeDevice`. A device may remain paused for unknown reasons
  even if the session is active.
- `ResumeDevice` carries a new fd: "You should switch to the new descriptor and
  close the old one. They are not guaranteed to have the same underlying open
  file descriptor in the kernel (except for a limited set of device types)."
  A device is never resumed while its session is inactive.
- `LockSession`/`UnlockSession` send `Lock`/`Unlock` signals to the session;
  `LockedHint` is set by the desktop to tell logind the lock state.
- `SecureAttentionKey` is emitted when the user presses Ctrl+Alt+Shift+Esc "to
  request the login manager to display the greeter, for instance in the case of
  a deadlocked compositor." [org.freedesktop.login1](https://www.freedesktop.org/software/systemd/man/latest/org.freedesktop.login1.html)
  (accessed 2026-12-25).

**[Fact]** The login1 docs also state that `TakeDevice()` requires being the
active session controller and that this revoke/resume mechanism "is
asynchronous and may happen at any given time." The same page describes
permission/polkit requirements and that sessions are exclusively created/closed
by PAM/systemd, not applications. [org.freedesktop.login1](https://www.freedesktop.org/software/systemd/man/latest/org.freedesktop.login1.html)
(accessed 2026-12-25).

### 4.2 libseat/seatd and Smithay's observed seam

**[Fact]** `seatd`/`libseat` README: seatd is a minimal seat-management daemon;
libseat is a universal library supporting seatd, (e)logind, and an embedded
seatd backend, runtime auto-detected or selected with `LIBSEAT_BACKEND`; it
mediates access to shared graphics/input devices without requiring root.
[seatd README mirror](https://raw.githubusercontent.com/kennylevinsen/seatd/master/README.md)
(accessed 2026-12-25). **[Unverified]** The sourcehut repository page returned a
bot challenge, so libseat/seatd source internals (device revocation, DRM master
handling, controller conflict semantics) were not inspected.

**[Fact]** In Smithay 0.7.1:

- `Session` trait exposes `open`, `close`, `change_vt`, `is_active`, `seat` — no
  handoff, duplicate or process-transfer method.
- `LibSeatSession`/`LibSeatSessionNotifier` contain `Rc`/`Weak`/`RefCell` and a
  `HashMap<RawFd, libseat::Device>`, so they are event-loop/process-local and
  not `Send`/`Sync`.
- `LibSeatSession::open` calls `seat.open_device(&path)` and wraps the raw fd in
  `OwnedFd` with the comment that `libseat::Device` does not close the fd on
  drop; `close` removes the device and calls `seat.close_device`.
- `DrmDeviceFd::new` calls `acquire_master_lock()` (on the DRM fd) and
  `DrmDeviceFd` drop calls `release_master_lock()` if privileged; docs warn
  against making two wrappers for one underlying `DeviceFd`.
- There is no Smithay API to transfer a live DRM master/libseat session between
  processes. Reopening in a replacement process is a fresh libseat/logind/seatd
  operation. (Local: `docs/smithay-seam.md` §4.1–4.3, §5.4.)

### 4.3 Can a replacement reacquire a live master/seat?

**[Inference from facts]** A replacement process can attempt a fresh
seat/device open, and if the previous worker's process has exited (all its fds
closed and its logind D-Bus connection gone), logind releases its control and
devices implicitly, and a new controller can take control and open devices. The
DRM kernel side allows a new opener of the primary node to become master if no
current master exists, or root/logind can force SETMASTER/DROPMASTER. This is
the normal "restart whole compositor" path used by prior art (§6), but for a
Pikes worker it is **unverified** because:
- If the old worker is still alive/stalled, it may remain the only logind
  controller; `TakeControl(force=false)` fails, and force requires root (the
  authority is unprivileged by design). Whether logind/seatd will forcefully
  drop a non-responsive controller or whether the authority can request that is
  not established by the fetched docs.
- VT switch pauses the device: the controller receives `PauseDevice`, then
  `ResumeDevice` with a **new fd** that may not be the same kernel open file
  description. A replacement must treat the resumed fd as fresh and re-acquire
  master; it cannot assume a live handoff.
- `DrmDeviceFd`'s warning means passing a `DeviceFd`/DRM fd to another process
  and constructing a second Smithay wrapper is not a safe "live handoff" by
  construction.
- Kernel behavior for KMS state when a master fd closes is not documented in
  the fetched sources; the replacement may find CRTCs enabled, disabled, or
  restored to fbdev, and must test all cases.

**[Inference]** What can the authority do **without holding DRM/seat itself**?

- It can retain all Wayland protocol objects/connections/committed scene state,
  worker epochs, resource metadata, dup'd dmabuf fds, received `sync_file`
  out-fence fds (if the worker forwards them promptly), and explicit-sync
  timeline fds; it can validate epochs and reject stale completions; it can
  supervise restart attempts and degrade safely. It cannot by itself:
  - observe logind `PauseDevice`/`ResumeDevice` (they go to the session's
    controller, i.e. the worker's libseat connection);
  - force DPMS/blank or drop a stalled master;
  - know whether a pending KMS commit/out-fence completed on the old DRM fd;
  - secure outputs for session lock during a worker gap.
- Possible architectures, all unproven and some in tension with D15:
  1. **Pure supervision (D15 default):** worker owns libseat/DRM; replacement
     opens fresh after old death; authority has a blank/unprovable gap and no
     seat-event visibility.
  2. **Separate seat/device broker process:** a small privileged/session-owner
     process holds logind control/device fds and forwards fds/events to workers;
     the authority remains pure but the broker is a second failure/trust domain
     and its takeover semantics must be tested. (Hypothesis; not designed;
     does not fit "worker owns seat" directly.)
  3. **Authority holds a DRM primary fd without modesetting ioctls:** might keep
     the DRM master struct/file alive across worker death and receive logind
     ResumeDevice fds, but D15 explicitly rejected keeping DRM/seat in the
     authority for the first experiment, Smithay warns about shared
     `DeviceFd` wrappers, and GEM handles are per `drm_file` shared if the same
     open file description is passed. This requires a decision revisit, not an
     assumed solution.
  4. **DRM leases:** a persistent master owner could lease CRTC/connector/plane
     resources to an ephemeral lessee master, but this still needs a persistent
     master owner (likely authority or broker) and lease behavior under
     owner/lessee death is unverified. [drm-uapi docs](https://docs.kernel.org/gpu/drm-uapi.html)
     (accessed 2026-12-25).

**Update (working tree, D36, synthetic guest only):** the bounded QEMU TCG
integrated session court (`./lab/run drm-session-court`) now exercises a
real Wayland client → persistent production authority → replaceable guest DRM
worker → VKMS → independent writeback oracle. In that synthetic environment a
replacement worker **does** reacquire DRM master after the old worker's SIGKILL
and restores the authority's committed scene A then B, and the direct-ioctl
worker captures CRTC and writeback out-fence fds that Smithay 0.7.1 `DrmEvent`
does not expose, gating framebuffer retirement on flip+vblank+both out-fences
(closing the D31 gap only for the guest raw-ioctl path). Two caveats are
recorded honestly: (a) DRM file cleanup (`fb`/connector removal) is deferred by
the kernel and can race the replacement's commits, so the worker splits scanout
(kill point) from writeback capture and keeps a bounded retry; and (b) killing
a client with a pending VKMS writeback composer job can fault
`vkms_composer_worker` and wedge writeback out-fences for that boot (kernel log
captured in artifact `drm-session-court-1798215852`). D39 adds a deterministic
guest-only reproduction (`./lab/run drm-wb-crash`, `drm-wb-crash-1798222698`,
13 fresh TCG guests): killing/closing a client while a VKMS writeback capture
job is pending leaves scanout healthy but permanently wedges writeback
out-fences for that boot (no oops in these single-shot runs); a separate keeper
owning the source framebuffer or draining the writeback fence before close
avoids it, while target-fd lifetime, master drop, dumb vs dma_heap and a
writeback-connector-disable commit do not. Splitting scanout from writeback
capture therefore only places scheduled kills outside the faulty window; it
is **not** arbitrary-crash recovery inside that window, and the writeback
oracle depends on VKMS writeback health for that boot. No kernel fix was built
or verified (candidate lifecycle fix documented in D39). D43 validates the
**guest-test-only source-framebuffer keeper** workaround under arbitrary worker
termination without moving DRM ownership into the production authority/core:
the deterministic `./lab/run drm-wb-crash` matrix now has 18 fixed cases
(`drm-wb-crash-1798238642`: 0 oops/WARN/taint, 18 scanout ok, 9 writeback
healthy/exact; 4/4 asserted-healthy keeper-source cases healthy at after-flip,
`pending_job`, at-vblank and close-fd), and
`./lab/run drm-session-court --keeper-pending` kills the real presentation
worker while the writeback capture job is pending across
`capture_submit`/`capture_after_flip`/`capture_at_vblank` with the real client,
persistent authority, replacement worker and independent writeback oracle
(seeds 20261225/20261226: 16/16 recoveries each, 32 exact frames, keeper
alive/clean release, kernel clean, FD growth 0). The explicit
writeback-connector-disable commit while pending still wedges writeback even
with keeper source fb and is recorded as an honest boundary; the keeper owns
only source-fb lifetime (not authority state/presentation decisions) and has
no read-only dma-buf mapping, so this is not an adversarial isolation boundary.
The default court's scheduled kills still avoid the window and do not claim
arbitrary-crash recovery; the VKMS kernel limitation itself remains unfixed
and no kernel fix was built or verified. These remain synthetic
VKMS/kernel observations: no libseat/logind/VT, no physical master-close/blank
behavior, no device loss and no R2/R3 are proven.

**[Inference for lock/blanking]** logind's `LockSession` is a request signal and
`LockedHint` is a hint set by the desktop, not proof that outputs stopped
scanning unlocked content. [org.freedesktop.login1](https://www.freedesktop.org/software/systemd/man/latest/org.freedesktop.login1.html)
(accessed 2026-12-25). Pikes must require independent per-output "secure"
evidence (blanked/disabled or lock-only content with prior content retired)
before acknowledging a lock. With a worker that owns the only DRM/seat path, a
worker death during lock creates an unprovable state unless the kernel blank-on-
master-close behavior is proven or a broker/authority capability is added.

---

## 5. GPU reset and device loss (R4 non-promises)

**[Fact]** Kernel DRM documentation on device reset states that resets cannot be
disabled without tainting the kernel; the KMD detects/executes resets; errors are
propagated via `dma_fence_set_error()`; the DRM scheduler can set error codes on
all pending fences when submissions are restarted after reset; errors can be
queried through `SYNC_IOC_FILE_INFO` or driver-specific interfaces; after a
reset the KMD should reject new submissions for affected contexts; OpenGL
robustness (`GL_ARB_robustness`/`GL_EXT_robustness`) treats context state as lost,
and Vulkan reports `VK_ERROR_DEVICE_LOST`; "There's no consensus on what to do
if robustness is not in use." [drm-uapi docs](https://docs.kernel.org/gpu/drm-uapi.html)
(accessed 2026-12-25).

**[Fact]** Device wedging docs define a uevent-driven recovery path when the
driver has exhausted in-driver recovery: the driver must first disable DMA to
system memory/other devices, "ensure that all dma_fences are signalled and any
device state that the core kernel might depend on is cleaned up", invalidate
mmaps and redirect page faults to a dummy page, keep the device wedged and
reject new IOCTLs until recovery. Recovery methods are `none`, `rebind`,
`bus-reset`, `vendor-specific`, `cold-reset`, `unknown`; consumers must ensure
the device/resources are no longer used (unmap memory, close fds) before
attempting recovery. [drm-uapi docs](https://docs.kernel.org/gpu/drm-uapi.html)
(accessed 2026-12-25).

**[Fact]** Device hot-unplug docs require: disconnected connectors; KMS ioctls
fail `ENODEV` or fake success; pending nonblocking KMS operations deliver the DRM
events userspace expects (including for faked-success ioctls); open becomes
`ENXIO`; "All GPU jobs that can no longer run must have their fences
force-signalled ... error code ENODEV"; dmabuf whose memory disappeared either
fails import with `ENODEV` or continues to import if it would have succeeded;
existing DRM leases remain; mmaps remain readable/writable with **undefined
results** and raising `SIGBUS` is explicitly not an option. New devices get new
minor numbers after the old device is gone. [drm-uapi docs](https://docs.kernel.org/gpu/drm-uapi.html)
(accessed 2026-12-25).

**[Fact]** The GPU scheduler docs describe reset recovery for firmware vs
hardware schedulers, including stopping schedulers, killing the faulty entity,
driver-specific reset, resubmission/restart, and serializing global resets.
[DRM Memory Management §GPU Scheduler](https://docs.kernel.org/gpu/drm-mm.html)
(accessed 2026-12-25). i915 docs mention reset-time workaround reapplication and
GuC firmware reload. [i915 docs](https://docs.kernel.org/gpu/i915.html) (accessed
2026-12-25). amdgpu docs index lists `amdgpu_gpu_recover` debugfs and RAS reboot
behavior; details were not read. [amdgpu docs](https://docs.kernel.org/gpu/amdgpu/index.html)
(accessed 2026-12-25).

**What Pikes must not promise (R4):**

- No transparent survival of client GPU contexts or GPU-resident buffer
  contents after reset/device loss. Clients may receive `DEVICE_LOST`-class
  errors and need to recreate contexts; non-robust contexts may not recover.
- No guarantee that compositor/worker GPU contexts survive; a replacement
  worker is a new context/device client even if the Wayland session and
  authority survive.
- No guarantee that fences signal success; they may signal with error, and
  device loss can force-signal fences. Pikes must not turn an error/forced
  completion into "frame A restored" or "buffer free to reuse" evidence.
- No guarantee that held dmabufs contain earlier pixels or remain importable
  after device loss; memory-map semantics are undefined reads/writes, not a
  signal. The M0 SHM SIGBUS guard does not generalize to GPU/DMA-BUF memory.
- No guarantee that the same DRM device instance, minor number, connector or
  output state returns; a reappearing device is a new DRM device.
- No guarantee of lock/blanking preservation through device loss; session
  recovery may require logout/reconnect/restart. This matches the implementation
  mandate's R4 wording (local: `Adaptive-Display-System-Implementation-Prompt.md`
  §2.3) and D15's risk statement.

---

## 6. Prior art and comparison

### 6.1 wl-restart and toolkit reconnect

**[Fact]** The `wl-restart` README (checkout recorded in `docs/upstreams.md` §3)
states that it "restarts your compositor when it crashes", creates/destroys the
Wayland socket and hands it to a replacement via `--socket NAME --wayland-fd
FD`, or via `--env` (`WAYLAND_SOCKET_NAME`/`WAYLAND_SOCKET_FD`) or `--systemd`
(socket activation). It is "inspired by KDE's `kwin_wayland_wrapper` and reuses
`wl-socket.c`." It supports KWin (noting `kwin_wayland_wrapper` is default in Plasma 6),
Hyprland (`--kde` mechanism), and Sway/labwc via handover feature branches. Client survival "needs explicit support in the
client or toolkit"; "Currently, only **Qt6** supports surviving a compositor
restart" and requires `QT_WAYLAND_RECONNECT=1`. [wl-restart README](https://raw.githubusercontent.com/Ferdi265/wl-restart/main/README.md)
(accessed 2026-12-25).

**[Fact/Unverified]** The README links a KDE wiki "Restarting" page; that page
returned no textual content when fetched. [KDE wiki Restarting](https://invent.kde.org/plasma/kwin/-/wikis/Restarting)
(accessed 2026-12-25; no content retrieved). The Qt "Wayland and Qt" page
fetched here describes Wayland/Qt architecture and multi-process compositor
design but does not mention reconnect or `QT_WAYLAND_RECONNECT`. [Qt Wayland and
Qt](https://doc.qt.io/qt-6/wayland-and-qt.html) (accessed 2026-12-25). Therefore
the Qt6 reconnect claim is sourced from wl-restart's README, not independently
verified in Qt source; KWin/Qt6 internals remain unverified.

### 6.2 Comparison with Pikes' authority/worker split

| Aspect | wl-restart / toolkit reconnect | Pikes M0/M2 split |
|---|---|---|
| What survives | Listening socket + supporting clients that reconnect | Authority process, listening/accepted connections, protocol objects, committed scene state, resource metadata, worker epochs |
| What is replaced | Whole compositor process | Presentation worker process only |
| Client burden | Client/toolkit must reconnect and recreate protocol state; only some toolkits | No client reconnect; same connection/serial/object graph remains (R1 proven) |
| Buffers/resources | Lost or client-recreated | Authority-owned sealed snapshots (SHM); dmabuf durability is open M2 work |
| Seat/DRM ownership | New compositor process reinitializes seat/DRM after old death | Worker owns seat/DRM; authority does not; reacquisition/live handoff unproven |
| Completion evidence | New compositor's own rendering (no cross-epoch proof) | Must be epoch-tagged and independently validated; stale completions rejected |
| Lock/input | Recreated/lost with compositor unless toolkit/display manager restores | Must be preserved; no lock/input at M0; secure-output evidence required before claims |

**[Inference]** Pikes' mechanism is materially different: it must not be
described as compatible with wl-restart, socket handover, or client reconnect.
(local: `docs/upstreams.md` §3.)

**What Pikes can learn (not copy):**

- Separating connection lifetime from presentation-process lifetime is a
  recognized problem with partial prior art, and client-initiated reconnect
  works only where toolkits opt in; Pikes' decision to keep protocol state in
  the authority removes that client dependency. [wl-restart README](https://raw.githubusercontent.com/Ferdi265/wl-restart/main/README.md)
  (accessed 2026-12-25).
- wl-restart-compatible compositors restart the entire compositor, which
  implies a replacement process can re-open/acquire seat and DRM after the old
  process is gone in those setups; this is contextual evidence (not verified
  here) that post-death reacquisition is plausible, but it does not provide
  live master handoff, protocol-object preservation, buffer-durability proof, or
  explicit-sync handling.
- Prior art does not solve Pikes' hardest invariants: no early buffer reuse,
  scanout retirement proof across worker epochs, explicit-sync timeline
  handoff, lock/secure-output preservation, and multi-output outstanding use.

**Other ownership pattern considered:** DRM display resource leasing offers
multiple masters for leased subsets, with leases revoked when the lessee closes
or the owner revokes, and leases activated together on top-owner change.
[drm-uapi docs](https://docs.kernel.org/gpu/drm-uapi.html) (accessed
2026-12-25). It is a kernel-level ownership mechanism that could in principle
separate a persistent owner from an ephemeral lessee, but it still requires a
persistent process holding the DRM owner/master (tension with D15) and its
recovery semantics under owner/lessee death are unverified.

---

## 7. Recovery classes R2/R3: requirements and executable test matrix

### 7.1 Class definitions (from the implementation mandate)

**[Fact]** Local implementation mandate §2.3 defines:

- **R1:** SHM software worker failure; existing supported clients retain
  connections and continue rendering (proven in M0).
- **R2:** nested accelerated worker failure; prove resource import,
  synchronization and post-recovery frames with real accelerated clients.
- **R3:** direct DRM presentation worker failure; demonstrate safe output
  ownership/seat reacquisition, scanout retirement and reconstruction on tested
  hardware.
- **R4:** GPU reset/device loss or authority failure; characterize actual
  survival; not promised transparently; logout/reconnect/restart may be
  required.

### 7.2 R2 executable matrix (nested accelerated worker)

**Preconditions for any R2 advertisement:** a real accelerated client/backend
(not only software GL), a test-owned independent pixel oracle, a nested
presentation harness whose output/retirement is observable without trusting
the Pikes worker's self-report, and a same-backend monolithic control.
VKMS/llvmpipe results alone are not R2 evidence for accelerated hardware.

| Scenario / kill point | Required invariant | Evidence / oracle |
|---|---|---|
| Healthy explicit-sync client, frame sequence A→B | No extra full-frame copy solely for recovery; acquire waited before sample; release point signaled only after retirement; client receives correct release order | Test-owned readback/compare of nested output; GPU/API copy counters; timeline point order observed at client; same-backend control |
| Healthy implicit-sync client | Kernel reservation fences respected; no early sample; release/release-callback only when safe | Delayed GPU write in client; pixel oracle verifies write precedes output; release observed |
| Kill before import / after import before submit / during acquire wait | Connection survives (`accepted_connections=1`, no reconnect); new worker does not sample before acquire fence signals; stale epoch rejected | Client connection id; pixel oracle; authority status/epoch counters; old worker PID dead |
| Kill after render before queue/commit / while pending / after flip before completion report | No stale completion retires uses; A restored from authority-retained resource; callbacks legal; in-flight uses stay outstanding until proof | Epoch/seq validation; oracle confirms A then B; use/outstanding counters; duplicate/stale completion injection rejected |
| Kill at retirement / before release point or `wl_buffer.release` | No early release; client permitted to overwrite only after legal release; old buffer not reused while any output/use outstanding | Client attempts overwrite before release (must be illegal per protocol; test verifies compositor didn't send release and output remains A); release observed after proof |
| Explicit sync edge cases: never-signaled acquire, stalled GPU fence, same-timeline points, conflicting points, out-of-order release, per-buffer separate release timelines, fake/malformed fds | Protocol errors handled without crashing authority/other clients; no early signal; separate buffers not collapsed onto one release timeline; timeouts bounded | Hostile client tests (M0 pattern extended); kernel/client fence status; malformed IPC/fd rejection; no leak |
| Implicit pending write across worker death | New worker waits same reservation fences; no sample of unwritten pixels | Delayed write + pixel oracle; `sync_file`/poll status |
| Multi-output shared dmabuf: one output retired, other not | Resource use remains outstanding until all outputs that scanned it retire; no early release | Per-output oracle/out-fence; outstanding-use table audit; remove/replace one output |
| Client disconnect/destroy during recovery; second client keeps committing | Destroyed surface/buffer resources retired legally; second client progress unaffected; no resurrected object | Connection/client lifecycle oracles; second-client frame timing; resource counts |
| Worker stall while alive, crash loop > 4 attempts | Bounded detect/retire/restart; degraded state; no runaway processes/fds; no second concurrent worker presentation | Supervisor counters; process/fd/PID tables; `Degraded` state |
| Lock/blank design invariants (design-level) | Lock ack only after every output has fresh secure evidence; new output covered; recovery during lock never unlocks; no capture of prior content | Instrumented test lock surface/blank state; deliberately kill worker during transition; no ack on missing proof |
| Missing completion proof (lost fence, worker death, unknown scanout) | Quarantine: never release/reuse uncertain resource; bounded quarantine count/bytes; report degraded; no fabricated completion | Inject proof loss; assert zero release/release-point signals; quarantine counters; no overwrite/readback of quarantined storage |
| Stress: ≥100 seeded recoveries per backend | No FD/RSS monotonic growth post-warmup; bounded detect and recovery; failures recorded | Seeded kill schedule; post-warmup FD/RSS samples; separate detection time vs first verified recovered frame; minimized reproducer for any failure |

**R2 evidence distinction:** worker IPC `Presented`, `frame_submitted`,
`RenderElementStates`/`ZeroCopy`, and worker logs are not accepted scanout
evidence. Nested output from a test-owned presenter/capture is stronger
functional evidence but is still **not** physical scanout; label R2 claims with
backend and evidence tier. Kernel out-fence/DRM evidence is only available on
the direct DRM path.

### 7.3 R3 executable matrix (direct DRM worker)

**Preconditions for any R3 advertisement:** disposable VM or separately
authorized test machine with a real DRM node and private seat manager
(logind/seatd path); no live desktop fallback; no host display sockets; bounded
lab limits; VKMS-only runs are labeled contract/synthetic and cannot advertise
R3 hardware claims. A tested hardware backend must be named.

| Scenario / kill point | Required invariant | Evidence / oracle |
|---|---|---|
| Atomic TEST_ONLY for format/plane/mode; then real commit | Unsupported configs rejected before any hardware change; real commit completes flip; out-fence and per-CRTC event agree | TEST_ONLY result; `DRM_EVENT_FLIP_COMPLETE`/vblank counter/timestamp; out-fence signaled; no untrusted worker-only claim |
| Direct vs composited plane assignment | Do not claim zero-copy direct scanout for authority dmabufs unless a real public-API path is used and plane assignment is verified; composited path counts one composite draw, no authority full-frame copy | Instrumented copy/draw counters; same-backend control; note `RenderElementStates::ZeroCopy` is render-time assignment only |
| Kill during import/acquire wait/before queue/before commit | No partial commit left unaccounted; uses outstanding; replacement does not sample before acquire; stale epoch rejected | Kernel fence/status; authority epoch/use tables; oracle |
| Kill after commit submitted / pending flip / after flip before report | Old commit's fate is recorded as unknown; no fabricated retirement; replacement reacquires DRM and re-presents retained A; verified new flip; then B over same connection | Out-fence fd held by authority if worker forwarded it; new worker's kernel flip event/out-fence; independent output check where possible; no client reconnect |
| Kill during active scanout with no pending flip | Scanout state after master close observed and classified (continues/blanks/restores); no assumption; new worker presents A and verifies flip; transient blank allowed only if recorded | Direct observation of CRTC/DPMS/connector state + kernel events/out-fence; report first verified recovered frame separately from detection |
| VT switch / session inactive during worker kill or recovery | Controller handles `PauseDevice`/`ResumeDevice`; new fd treated as fresh; no output claim while inactive; reacquisition/master on resume; no two current masters | logind test harness/private seat manager event log; `PauseDeviceComplete` ordering; out-fence/flip only after resume; DRM master checks |
| Stalled old worker still alive | Replacement does not become a second current master; controller conflict/force path bounded; old worker retired/reaped; no unsafe reuse | DRM master uniqueness/ownership; process/fd tables; retry bounds; min reproducer if force path unavailable |
| Multi-output outstanding use (two CRTCs/connectors; hotplug new output) | All outputs that scanned a resource must retire it before release; new output secured before lock ack; removal waits its flip | Per-CRTC out-fence/events; use table audit; hotplug during recovery test |
| Lock/blanking design invariants (design-level) | Every relevant output secure before lock ack; worker death during lock yields no ack and no unlock; newly attached output secure; input/capture later | Blank/DPMS/connector state and output evidence; fault injection at lock transition; no reliance on `LockedHint` alone |
| Explicit sync acquire/release on DRM path | Acquire enforced before sampling/scanout (`IN_FENCE_FD`/worker wait); release point signaled only after proof; per-buffer timelines; out-of-order release not promoted to early reuse | Kernel syncobj/fence status; client timeline observations; pixel oracle with delayed writes |
| Device loss/reset during recovery | Classified as R4/non-recovered; no "frame restored" claim; no fabricated release; may require reconnect/logout/restart | Device reset/unplug events; fences with error; explicit expected-failure oracle, not a passing recovery |
| Stress: ≥100 seeded recoveries on tested backend | FD/RSS and GPU memory trends bounded; quarantine bounded; no leaks after quarantine resolution; detection vs first verified recovered frame reported | Seeded kill schedules at all boundaries; counters; artifacts |
| Healthy-path copy invariant | No extra full-frame copy solely for recovery; compare split vs same-backend control with same workload/profile, sample count, absolute timings, backend named | Copy/readback counters, GPU draw/copy counts, CPU/GPU timings, RSS/FDs; no invented numbers |

### 7.4 Safety/quarantine policy when completion cannot be proven

**[Hypothesis / design requirement]** The authority's use tracker should treat
each resource use as one of: `Committed/PendingAcquire`, `InFlight`,
`RetiredProven`, `Quarantined`, or `UnrecoverableDeviceLoss`. Rules:

- Only independent proof (T2/T1+validated pair as appropriate, all outputs)
  moves a use to `RetiredProven`.
- Any worker death, fence timeout, missing out-fence, ambiguous master close,
  GPU reset, or mismatched event moves affected uses to `Quarantined` (or
  `UnrecoverableDeviceLoss` for R4) — never directly to `RetiredProven`.
- A quarantined resource must not be released to the client (no
  `wl_buffer.release`, no release timeline signal), not overwritten/rendered
  into, and not reused for new presentation unless read-only reuse is proven
  safe. Quarantine holds the dup fd/metadata under a bounded count/bytes budget;
  if the budget is exhausted, the authority degrades rather than reusing
  unproven storage.
- Stale-epoch/duplicate completions are discarded; they may never retire
  current uses.
- If the current scene's image is quarantined and cannot be proven intact, the
  authority must not claim restoration; it may fall back to a last proven scene
  or explicit degraded/blank state.
- On GPU reset/device loss, release points and callbacks are not fabricated;
  the failure is reported/classified (R4), leaving clients to reconnect or
  restart as their APIs require.

### 7.5 Distinguishing actual scanout evidence from synthetic completion

- **Worker self-report** (`Presented`, logs, `frame_submitted`) is T0 and never
  evidence. **Render-time element assignment** (`ZeroCopy`) is not evidence.
  **[Fact]** (Local: `docs/smithay-seam.md` §3.3, §3.7.)
- **Kernel DRM event/out-fence** is stronger kernel evidence (T1/T2), but:
  - VKMS vblanks are simulated by hrtimers and its docs mention immediate
    page-flip completion in a virtual-hardware mode; `no_vblank` can produce
    fake vblank events in the DRM core. These are **synthetic/contract**
    evidence. [VKMS docs](https://docs.kernel.org/gpu/vkms.html) and [drm-kms docs](https://docs.kernel.org/gpu/drm-kms.html)
    (accessed 2026-12-25).
  - DRM CRC is driver-computed, unspecified transform and cannot be relied on
    to match generated content; writeback captures composition, not scanout.
    [drm-uapi docs](https://docs.kernel.org/gpu/drm-uapi.html) and [drm-kms docs](https://docs.kernel.org/gpu/drm-kms.html)
    (accessed 2026-12-25).
  - A worker-created out-fence fd is only as trustworthy as its origin check;
    if the worker is Byzantine, it could hand over a pre-signaled sync_file.
    T2 is a strong *non-fabricated-by-accident* evidence path and survives
    worker death, but a fully adversarial worker requires authority-side kernel
    observation/trusted broker beyond M2 scope.
- **Physical scanout** requires hardware/external observation (test fixture,
  capture, or an explicitly labeled driver-attested claim); no available
  primary API here provides an adversarial hardware proof. R3 advertising must
  therefore state backend, evidence tier and the limits.

---

## 8. Proposed smallest M2 experiment sequence (hypotheses, not APIs)

No new API is proposed here. All steps remain inside the bounded lab/approved
VM; no host runs, no Python, no live desktop fallback. Each step produces a
minimal vertical slice, executable courts, and measured data before the next.

### Step 0 (prerequisite): pinned accelerated lab image + compile-only seam probe

- **[Hypothesis]** Create a new pinned lab image snapshot containing Mesa/EGL/
  GBM, libdrm, libseat/udev, and whatever DRM/kernel test support is needed,
  updating `lab/manifest.env`, `lab/image.lock`, `lab/image-packages.lock`,
  `Cargo.lock` and cached crate sources (`drm`/`gbm`/`libseat` are not cached
  today; local `docs/upstreams.md` §1.1/§5.4). Keep package download/compile
  serialized under the bounded container limits and record peak memory.
- **[Hypothesis]** Feature-gate (not default) a compile-only probe in the Pikes
  workspace that type-checks the worker-side seam: custom
  `Element + RenderElement<GlesRenderer>`, custom `ExportFramebuffer` shape with
  the bounds observed in `docs/smithay-seam.md` §3.2/§5.3, and compile-time
  `Send` assertions for the concrete worker composition/output types. No
  renderer/DRM types in the authority crate/module.
- **Acceptance:** offline build and `clippy` pass in the bounded lab; image
  digest/snapshot recorded; no host libraries linked; compile assertions cover
  `GlesRenderer !Send`, custom types, and `DrmDevice`/`DrmDeviceFd` send-ness
  claims; authority pure-core dependency test proves no renderer/DRM symbols.
- **Blockers:** current image lacks packages; `drm`/`gbm`/`libseat` crates not
  cached; build portability/dynamic library resolution unverified; heavy
  package install must be bounded and pinned.

### (a) Feature-gated nested/software-GL worker experiment

- **Hypothesis H-A1:** A worker can own `GlesRenderer`/EGL (start with llvmpipe
  or nested software GL), import the authority's existing sealed-SHM snapshot
  as a texture, compose into a worker-owned target, and report epoch-tagged
  completion while the authority stays free of GL. This validates process
  split/restoration plumbing, not R2 acceleration.
- **Hypothesis H-A2:** Kill the worker at startup/running/recv/after-import/
  before-completion/after-completion/retirement boundaries; a replacement
  worker restores A from the authority's snapshot and then presents B over the
  same client connection; stale completions are rejected.
- **Acceptance:** two processes proven; authority contains no EGL/GL/DRM types;
  ≥100 seeded recoveries; exact pixel oracle from a test-owned readback path
  (not worker logs); callbacks/releases legal; no stale/duplicate effects;
  bounded detect vs first verified frame reported separately; post-warmup
  FD/RSS flat; no new authority full-frame copy beyond the M0 snapshot contract;
  same-backend monolithic control timing recorded. **Do not advertise R2**:
  software GL/nested is a contract experiment, not real accelerated-client
  evidence.
- **Measurements:** CPU/RSS/FD, frame latency, detect time, recovery time,
  snapshot bytes/copy count; record that no hardware scanout occurred.
- **Blockers:** GL/EGL dependencies in image; `GlesRenderer !Send` forces
  renderer ownership to the worker's loop; nested output oracle design; no
  acceleration claim.

**Execution result (M2 step (a), `333e6d4`):** Executed in the bounded lab with
pinned image `pikes-lab-omarchy:4.6.3-arch2026-12-20-m2` (Mesa `1:26.3.2-1`).
The non-default `accelerated-gl` feature adds a worker-owned
`GlesRenderer`/surfaceless EGL (llvmpipe) path that imports authority sealed-SHM
snapshots, composes an offscreen XRGB8888 target and reads back into the
existing output file; the authority stays neutral (`--presenter accelerated`,
`worker_presenter=`), and shared worker fault helpers preserve one-shot
duplicate/stale semantics. `./lab/run gl-seam` PASS: feature clippy, 1 GL lib
oracle, 3 boundary tests, 5 release `accelerated_gl` tests; 37 s, peak
1,398,407,168 B, `oom_kill=0` (`gl-seam-1798192145`). The real-client oracle
matches the background and fixture frames 1–3 plus the software
`compose_views_into`; the seeded court ran 101 recoveries (seed
`0x474c7365616d0001`, 65 iterations) across startup/running/recv/import/
completion/retirement/restore boundaries with `accepted_connections=1`, legal
callbacks/releases, zero stale/duplicate effects, 76,800 B/frame snapshot
unchanged across restore, and flat post-warmup FDs/RSS (authority 12/12,
3,356–3,360 KiB; worker 6/6, 85,540–86,980 KiB). Latency (all 101): `detect_us`
p50 0/p95 34,357/max 68,902; `detect_to_running_us` p50 59,397/p95 85,164/max
87,616; `kill_to_verified_ms` p50 61/p95 88/max 90. Release monolithic-vs-split
GL control (200 frames, 20 warmup): monolithic 263.79 µs/frame (latency p50
146.16); split 303.34 µs/frame (p50 190.56), 76,800 B/frame. **Explicit
non-claim:** this is software llvmpipe on surfaceless EGL — not hardware
acceleration, not DRM/KMS scanout or physical presentation, not device-loss/
fence evidence, and **not R2/R3**; ARGB8888 blending is not byte-exact tested
and GL composition is full-frame (occlusion skip only). See
`docs/decisions.md` D26, `docs/contracts.md` §13 and `docs/evidence.md`.

### (b) DMA-BUF import/export and explicit sync in a nested compositor

- **Hypothesis H-B1 (protocol/descriptor split):** Authority owns
  `linux-dmabuf` (advertise only implemented version; local pin is v5) and
  `linux-drm-syncobj-v1` protocol objects, validates plane/fd/modifier/point
  metadata, retains dup'd dmabuf fds and timeline fds, and forwards typed
  descriptors/acquire/release metadata to the worker over bounded IPC. Worker
  imports dmabuf into GL (`ImportDma`/`GlesRenderer` path in
  `docs/smithay-seam.md` §5.2–5.3) and samples only after acquire ordering is
  satisfied.
- **Hypothesis H-B2 (retention without copy):** To keep "no extra full-frame
  copy on healthy path" without treating a released client dmabuf as durable,
  the authority withholds `wl_buffer.release`/explicit release point for the
  current committed buffer until a *replacement* commit's presentation is
  proven retired on all relevant outputs. The client is then protocol-required
  not to overwrite until released. **Liveness warning (review refinement):** a
  single-buffered client waiting for `wl_buffer.release` before it can produce
  its next frame will deadlock if release is withheld until a replacement frame
  arrives; withholding is therefore not universally viable and must be
  evaluated against single-buffered clients, buffer pools, multiple surfaces
  sharing a buffer, explicit per-buffer release timelines, and a
  protocol-violating client that mutates before release (must not be trusted).
  If liveness/robustness is unacceptable, the alternative is authority-owned
  GPU copy/storage, which must be counted against the no-extra-copy invariant
  and measured against the same-backend control.
- **Presentation vs retirement (review refinement):** a frame being
  successfully scanned out does not mean its own backing buffer is available
  for reuse. Track the successor commit, outstanding readers/uses and kernel
  completion evidence separately: page-flip/out-fence proves completion of a
  particular commit's framebuffers, not that no later read (for example an
  off-screen capture, another output, or the client's own reads) still uses the
  buffer.
- **Hypothesis H-B3 (explicit sync correctness):** Use a real native client
  (Rust) that renders with a delayed GPU write and sets acquire/release points;
  kill the worker before/after acquire wait, before/after release, during
  pending presentation. Replacement must still wait the same acquire point and
  must not signal release before proof. Reject worker self-report as evidence;
  use a test-owned nested output capture plus client-observed timeline order.
- **Acceptance:** sampling/scanout never occurs before the acquire point is
  satisfied (equivalently, acquire must be satisfied before sample); release
  point / `wl_buffer.release` is never signaled before retirement proof; no
  buffer reuse before legal release/release-point; out-of-order and per-buffer
  timelines handled; malformed/duplicate/fake prototype fds rejected without
  harming authority; implicit-sync delayed write respected;
  multi-output shared dmabuf use tracked; ≥100 seeded recoveries; no authority
  CPU copy/readback of client pixels on healthy path; copy/draw counts measured
  (composited GPU draw is expected; authority copy must be zero unless the
  copy-fallback hypothesis is selected and reported); FD/RSS/quarantine bounds;
  explicit note that nested output is not physical scanout. Still do not
  advertise R2 until a real accelerated client/backend and independent oracle
  pass the R2 matrix.
- **Blockers:** Smithay public `UnderlyingStorage`/`ExportBuffer` gap prevents
  authority dmabuf direct scan-out; explicit sync integration in
  Smithay/Gles and syncobj ioctls unverified/absent; `drm`/`gbm` crates not
  cached; client/EGL/Vulkan test client must be native Rust; nested output
  oracle; no physical evidence; client protocol-compliance assumptions.

### (c) DRM atomic TEST_ONLY then real commit in disposable VM/VKMS or approved host

- **Hypothesis H-C1 (ownership):** Worker owns `DrmDevice`/`DrmSurface`/
  `DrmCompositor`/`GbmAllocator`/exporter/`GlesRenderer`/`LibSeatSession` as
  sketched in D15/`docs/smithay-seam.md` §5; authority owns only protocol
  objects/resources/metadata and typed IPC (no DRM/seat/GL types). Use a
  disposable VM with VKMS first; approve hardware later.
- **Hypothesis H-C2 (composited path first):** Authority-committed images are
  imported by the worker and rendered into the worker-owned swapchain
  (composited path), because the 0.7.1 public API has no direct
  authority-dmabuf scanout variant. Run TEST_ONLY for format/plane/mode, then
  a real atomic commit. Do not claim direct scanout/zero-copy until the seam
  gap is addressed and verified.
- **Hypothesis H-C3 (evidence):** Worker requests `OUT_FENCE_PTR` and
  `DRM_MODE_PAGE_FLIP_EVENT`, and forwards the out-fence fd + CRTC + commit
  metadata to the authority immediately; authority observes/validates the
  fence and event metadata independent of the worker's `Presented` message;
  stale/duplicate/out-of-order evidence rejected; one pending commit per CRTC
  (kernel currently does not queue updates).
- **Hypothesis H-C4 (VKMS label):** VKMS results are contract/synthetic
  (hrtimer vblank / possible immediate flip/fake vblank); use configfs for
  multi-output where supported; never label VKMS as R3 hardware. Hardware court
  uses an approved VM/host with a real DRM node and private seat manager.
- **Hypothesis H-C5 (kill during scanout):** Kill worker before/after commit,
  while flip pending, after flip before report, and during active scanout; new
  worker reacquires seat/DRM and re-presents retained A, verifies new flip/out-
  fence, then B over same connection; quarantine unknown old uses; record what
  happened to old scanout/master on close.
- **Acceptance:** TEST_ONLY rejects unsupported configs with no hardware
  change; real commit yields valid out-fence + vblank counter/timestamp;
  composited path copy/draw accounting matches same-backend control; multi-CRTC
  tracking; kill tests produce verified recovered frames without reconnects;
  no early release; no fabricated retirement; detection vs first verified
  recovered frame separate; no FD/RSS/GPU-memory leak; ambiguous cases remain
  quarantined; R3 only if hardware/seat/lock courts pass.
- **Blockers:** public Smithay `UnderlyingStorage`/`ExportBuffer` gap and
  memory-backed rejection; `DrmCompositor`/`DrmEvent` lacks out-fence fd
  reporting (worker must capture property/fence itself or upstream seam);
  `GlesRenderer !Send`; `DrmDevice` send-ness unproven; VKMS capabilities;
  no approved hardware environment; no live DRM-master handoff; seat manager
  permissions/private bus in VM; kernel behavior on master close unknown.
- **Execution note (2026-12-25, `c18a0aa`/`846f1fe`, synthetic guest only):**
  `./lab/run drm-image` builds pinned guest artifacts (linux `7.3.9-arch1-1`,
  busybox `1.36.1-4`), and `./lab/run drm-court` boots a QEMU TCG guest
  (`-accel tcg`, no `/dev/kvm`, no host devices, no network, 512 MiB/2 vCPU)
  to qualify VKMS `card0` and virtio-gpu `card1`/`renderD128`. Observed
  (`drm-court-1798205229`, probe-only): VKMS supports atomic `TEST_ONLY`/
  commit, atomic+legacy page-flip, vblank, sequence, `OUT_FENCE_PTR`,
  `IN_FENCE_FD`, writeback with exact pixel, and PRIME import/export of
  udmabuf/`dma_heap/system`; gaps are syncobj `EOPNOTSUPP` and no CRC.
  virtio-gpu supports atomic, page-flip, vblank, out/in fence, binary+timeline
  syncobj (incl. importing a DRM out-fence); gaps are PRIME import of
  udmabuf/`dma_heap` `ENODEV`, no writeback, no CRC. Cross-driver
  `virtio_gpu→vkms` PRIME OK, `vkms→virtio_gpu` `ENODEV`; vgem absent; future
  timeline-point export `EINVAL` (alternative pending out-fence as `IN_FENCE`
  verified). The 9-item court (`drm-court-1798206652`, seed `20261225`,
  count 32) passes synthetic raw-DRM fixtures: VKMS atomic conn53/crtc45/
  plane35 at 640×480; FB retirement only after flip+vblank+out-fence (pending
  `RMFB` allowed, retired reuse `EINVAL`, 2 live FBs); out-fence signaled,
  second nonblock commit `EBUSY`, stale token rejected, master-close pending
  flip closed in 32 ms (19–35 ms across dev receipts), reopen OK; coordinator
  holds no DRM fds, 33 spawns/32 replacements, 8 live-old-worker handoffs
  reaped; udmabuf+dma_heap via `SCM_RIGHTS` → PRIME VKMS FB → scanout with
  exact full-frame writeback oracle, 32 reimports, overwrite-after-proven-
  release exact, quarantine never reused; syncobj waits/signals/transfer,
  out-fence→syncobj, `IN_FENCE` acquire-before-sample against an unsignaled
  pending VKMS out-fence (`pre_signal_flip_event=none`, fence signaled after
  acquire); stale/oversized/extra-fd/duplicate/malformed rejects with
  `release_by_evidence=96 release_stale=0 reused_quarantined=0`; 32 recoveries
  / 96 verified frames across idle/submit/after_flip/retiring/handoff,
  restored A exact + flip/vblank/sequence/out-fence then B exact; wall
  13,914 ms court / 18 s guest, quarantine cap 32 buffers (39,321,600 B, 3
  kill-during-B boundaries deferred), pools 16, coordinator post-warmup FD
  growth 30 (bound 48) and RSS growth 92 KiB (bound 128 MiB). **Non-claims:**
  this is SYNTHETIC VIRTUAL-KERNEL evidence with coordinator-owned synthetic
  fixtures and a writeback oracle (`guest_synthetic_fixture_not_authority`),
  not a Wayland client or authority; it does not use Smithay
  `DrmCompositor`/`LibSeatSession`/logind or a seat, has no physical GPU,
  physical scanout, lock or production DRM worker, is not R2/R3, and TCG
  timings are not native performance. H-C1's Smithay/seat split and H-C3's
  authority-owned evidence wiring remain unexecuted.

### (d) Worker kill/reacquire experiments

- **Hypothesis H-D1 (post-death reacquisition):** After SIGKILL/graceful exit
  of a worker that owned libseat/DRM, measure: time until its D-Bus/seat
  connection closes and logind releases control/devices; whether replacement
  `open_device`/DRM primary open succeeds and becomes master; behavior when old
  worker is alive/stalled (controller conflict; force path root-only);
  `PauseDevice`/`ResumeDevice` during VT switch and new-fd behavior; whether
  the CRTC keeps scanning/blanking/restores fbdev after master close. Record
  failures with minimal reproducers; do not assume continuation or blanking.
- **Hypothesis H-D2 (authority-without-DRM/seat options):** Directly compare
  (i) pure supervision where replacement opens its own libseat/DRM, (ii) a
  separate seat/device broker process (second trust/failure domain), and
  (iii) revisiting D15 to let authority hold a DRM fd/master (explicitly not
  the first experiment). Measure feasibility, complexity, security and master
  uniqueness; document which is acceptable rather than silently changing
  ownership.
- **Hypothesis H-D3 (lock/blank reality):** Test whether worker death leaves
  unlocked content on an output (via master-close behavior) and whether the
  authority can force blank without DRM/seat. Until proven, do not acknowledge
  lock recovery across worker death and do not claim R3 lock invariants.
- **Acceptance:** reacquisition latency/failure distribution; one-current-master
  invariant verified; no leaked fds/zombies; bounded retries; session/client
  survival; VT switch during gap handled; explicit record of what the authority
  can and cannot observe/force. A failed reacquisition or unprovable scanout
  retirement blocks R3 and triggers D15's reverse path.
- **Blockers:** no Smithay live DRM-master/libseat handoff; `DrmDeviceFd`
  one-wrapper warning; unverified libseat/seatd internals; logind force/DROP_MASTER
  permissions; VT pause/resume new fd identity; kernel KMS behavior on master
  close undocumented.

### Cross-cutting measurements and acceptance definitions

For every step, record the backend (software GL/nested, VKMS, tested hardware),
build profile, workload, sample count, and absolute timings; do not report
ratios without the baseline and do not invent numbers.

- **No extra full-frame copy on the healthy path:** count authority-side CPU
  copy/readback operations and bytes (target zero for dmabuf/SHM durability
  beyond the M0 contract), count GPU copy/blit/draw operations per frame, and
  compare the split authority+worker path against an equivalent same-backend
  monolithic control with the same workload. A composited GL draw is expected
  work, not a recovery copy; any authority-owned snapshot/copy must be reported
  explicitly and tested against this invariant. Direct scan-out zero-copy must
  be verified as an actual plane assignment (not merely `ZeroCopy` render-time
  state) before claiming zero copies.
- **Outstanding-use tracking:** audit the authority use table after every case:
  max simultaneous outstanding uses, commit→proof retirement latency per
  output, zero uses retired without proof, zero early release/release-point
  signals, quarantine count/bytes bounded, no stale-epoch effect.
- **Session survival:** `accepted_connections` remains 1 for the fixture
  connection, the accepted connection identity is unchanged, no client
  reconnect/replay occurs, frame callbacks/releases are protocol-legal, and a
  second client keeps progressing during recovery.
- **Device/seat recovery:** report separately (i) failure detection time and
  (ii) time from kill to first independently verified recovered frame; record
  master/seat reacquisition time and failures, VT-switch handling, one-current-
  master invariant, and whether any transient blank occurred. Identify the
  backend and evidence tier for every verified frame.

### Blocker summary (all must be tracked to close M2 gates)

1. **Smithay public seam gap (observed local):** `UnderlyingStorage` has only
   `Wayland`/`Memory`, `ExportBuffer` only `Wayland`/`Allocator`, and
   `DrmCompositor` rejects memory-backed elements for direct scan-out; an
   authority dmabuf has no public zero-copy scan-out path without a
   `WlBuffer`/allocator shim or upstream seam. (Local: `docs/smithay-seam.md`
   §3.4, §3.8; D15.)
2. **No live DRM-master/seat handoff:** Smithay has no cross-process handoff;
   `DrmDeviceFd` warns against two wrappers; replacement reacquisition after
   death, while old worker is alive/stalled, and across VT switch is unverified.
   (Local: `docs/smithay-seam.md` §4; §4 above.)
3. **Completion evidence gap:** `DrmEvent` exposes vblank crtc/metadata, not
   out-fence results; `DrmCompositor` has no out-fence fd return; worker must
   capture/report it or upstream a seam. (Local: `docs/smithay-seam.md` §3.7–3.8,
   D15.)
4. **Build/runtime environment:** pinned lab image lacks Mesa/EGL/GBM/libdrm/
   libseat/udev and `drm`/`gbm`/`libseat` crate sources are not cached; a new
   pinned image/cache and bounded build are prerequisites. (Local:
   `docs/upstreams.md` §1.1, §5.4; `docs/smithay-seam.md` §5.4.)
5. **Explicit sync implementation:** linux-drm-syncobj v1 is staging and not
   implemented in Pikes; Smithay/GL explicit-sync integration and syncobj
   ioctl crates are unverified/absent; only v5 dmabuf XML is pinned locally.
6. **Durability/zero-copy tension:** no authority-owned GPU durable-image
   analogue; a released client dmabuf is not recoverable; retention until
   superseded is a protocol-legal hypothesis needing liveness/robustness tests;
   otherwise a copy is required and must be measured against the no-extra-copy
   invariant. (Local: `docs/contracts.md` §3; D15.)
7. **Authority seat-visibility gap:** without holding DRM/seat, authority cannot
   observe Pause/Resume, force blank, or secure lock outputs during worker gap;
   any broker/authority-fd design needs a D15 decision and tests.
8. **Synthetic vs physical evidence:** VKMS/hrtimer/fake vblank/no_vblank are
   contract-only; physical hardware court and independent oracle still
   required; no approved hardware environment identified.
9. **Thread/process type bounds:** `GlesRenderer` is `!Send`; `DrmCompositor`
   `Send` is asserted only for one concrete instantiation; `DrmDevice` send-ness
   unproven; custom allocator/exporter/element types need compile-time
   assertions. (Local: `docs/smithay-seam.md` §3.5, §5.4.)
10. **Scope creep:** multi-output/hotplug/modeset/VRR/suspend/lock/input remain
    unexercised; narrow the first vertical slice and report gaps explicitly.

---

## 9. Open questions / unknowns

**Kernel/process teardown**
- What happens to CRTC scanout, pending atomic commits, pending page-flip
  events, and out-fence fds when the DRM master drm_file closes on worker death?
  (Not documented in fetched kernel docs; must be tested on VKMS and hardware.)
- Does a `sync_file` out-fence created by a dead process still signal if the
  authority holds a dup fd? (Hypothesis; unverified.)
- What does logind/seatd do when the controller is killed while mid-pause or
  mid-VT-switch? Does a replacement get a fresh fd and become DRM master?
- Are libseat/seatd revocation/controller-conflict semantics compatible with
  the unprivileged authority supervising a replacement? (libseat/seatd source
  not inspected.)

**Explicit sync**
- How should the worker wait on a syncobj timeline acquire point and signal a
  release point using the pinned Smithay/DRM stack? Does the authority need a
  DRM fd to observe/validate timeline state, or only hold/pass the fd?
- How to preserve per-commit acquire/release points across worker epochs without
  fabricating release on unknown retirement or GPU reset.
- Interaction of explicit acquire/release with `IN_FENCE_FD`, implicit fences,
  and clients that use one release timeline across multiple buffers (protocol
  warns against it; authority must still not collapse timelines).

**Durability and no-copy**
- Is withholding release until superseded acceptable for real clients
  (single-buffered clients, explicit-sync clients, memory pressure, long-lived
  surfaces)? What is the bounded retention/quarantine budget?
- What happens to unreleased-but-destroyed buffers, multi-surface shared
  buffers, and protocol-violating clients? Can a hostile client force
  unrecoverable scene contents?
- If authority-owned GPU copy/storage is required, what is its measured cost
  and can it satisfy the "no extra full-frame copies on healthy path" rule?
- Does the authority need to pin imported dmabufs, and what are the
  memory/VRAM accounting and DoS limits (kernel docs warn pinning arbitrary
  userspace buffers is not permitted)? [dma-buf docs](https://docs.kernel.org/driver-api/dma-buf.html)
  (accessed 2026-12-25).

**Direct scan-out seam**
- Should Pikes upstream/narrow Smithay `UnderlyingStorage`/`ExportBuffer` to
  accept an authority/dmabuf resource, use a synthetic `WlBuffer` wrapper, or
  keep the composited path and document the loss? Any workaround must be a
  measured M2 experiment, not assumed safe. (Local: `docs/smithay-seam.md` §3.8,
  §5.4; D15.)
- How does multi-output direct scanout track every outstanding use across CRTCs
  and worker epochs?

**Seat/master/lock**
- Which authority/seat architecture is acceptable under D15: pure supervision,
  separate broker, or authority DRM fd? What evidence proves lock security
  across worker death and newly attached outputs?
- What is the exact kernel behavior of `DROP_MASTER`/`SET_MASTER` and
  `DrmDevice::pause/activate` across VT switch, and how does a replacement
  avoid two current masters?

**Device loss/reset (R4)**
- How will Pikes classify reset vs device loss vs worker failure? Which fences
  error vs signal, and what can the authority truthfully tell clients? No R4
  promise may be inferred from R2/R3 work.

**Evidence and prior art**
- How to verify physical scanout without relying on a worker or a driver's
  compositor-internal CRC? (External capture/approved hardware fixture needed
  for a strong claim.)
- KWin/Qt6 reconnect internals, KDE wiki content, Sway/labwc handover branch
  internals, and Hyprland `--kde` handover were not inspected; the wl-restart
  README is the limit of what was verified.
- amdgpu/i915 reset source details and any LWN discussions were not consulted
  beyond the cited kernel documentation; driver-specific behavior may differ.

**Other scope**
- Multi-output/hotplug/modeset/VRR/suspend/DPMS/resume, presentation-time,
  locking/input/capture, and compositor shell integration remain out of scope
  until the base R2/R3 courts exist.

### Bibliography (primary URLs, all accessed 2026-12-25)

- Wayland core protocol XML:
  https://gitlab.freedesktop.org/wayland/wayland/-/raw/main/protocol/wayland.xml
- linux-dmabuf v1 XML (main branch, v6; local pin is v5):
  https://gitlab.freedesktop.org/wayland/wayland-protocols/-/raw/main/stable/linux-dmabuf/linux-dmabuf-v1.xml
- linux-drm-syncobj v1 XML:
  https://gitlab.freedesktop.org/wayland/wayland-protocols/-/raw/main/staging/linux-drm-syncobj/linux-drm-syncobj-v1.xml
- Kernel DMA-BUF docs:
  https://docs.kernel.org/driver-api/dma-buf.html
- Kernel DMA-BUF userspace exchange docs:
  https://docs.kernel.org/userspace-api/dma-buf-alloc-exchange.html
- Kernel DRM KMS docs:
  https://docs.kernel.org/gpu/drm-kms.html
- Kernel DRM uAPI docs (master, leases, atomic, reset, wedging, hot-unplug,
  explicit fencing, CRC, vblank events):
  https://docs.kernel.org/gpu/drm-uapi.html
- Kernel DRM memory management docs (GEM, PRIME, sync objects, GPU scheduler,
  GPUVM):
  https://docs.kernel.org/gpu/drm-mm.html
- Kernel VKMS docs:
  https://docs.kernel.org/gpu/vkms.html
- Kernel i915 docs:
  https://docs.kernel.org/gpu/i915.html
- Kernel amdgpu docs index:
  https://docs.kernel.org/gpu/amdgpu/index.html
- Kernel amdgpu debugging docs:
  https://docs.kernel.org/gpu/amdgpu/debugging.html
- systemd-logind D-Bus API:
  https://www.freedesktop.org/software/systemd/man/latest/org.freedesktop.login1.html
- seatd/libseat README mirror:
  https://raw.githubusercontent.com/kennylevinsen/seatd/master/README.md
- wl-restart README:
  https://raw.githubusercontent.com/Ferdi265/wl-restart/main/README.md
- KDE wiki Restarting (fetched, returned no textual content):
  https://invent.kde.org/plasma/kwin/-/wikis/Restarting
- Qt "Wayland and Qt" (does not document reconnect):
  https://doc.qt.io/qt-6/wayland-and-qt.html
- Local primary records: `docs/upstreams.md`, `docs/smithay-seam.md`,
  `docs/contracts.md`, `docs/decisions.md` (D15), `docs/evidence.md`,
  `Adaptive-Display-System-Implementation-Prompt.md` (§2.3, §7.2, §8).

---

## 10. Commands used

None of the bounded-lab commands (`./lab/run ...`) were run. No `cargo`,
`rustc`, test, package install, Docker invocation, or host system probe/audit
was run. Repository files were read with read-only read tools plus one read-only
in-repo heading `grep`; external primary sources were fetched over HTTP on
2026-12-25.
