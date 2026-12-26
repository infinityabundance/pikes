# M2(b)/(c) and Hardware court plan (bounded stages, evidence and authorization)

Status: **PLAN ONLY — BLOCKED.** No M2(b) DMA-BUF/explicit-sync path, no
M2(c) atomic DRM/KMS path and no Hardware court path is implemented. Nothing in
this document is a claim that hardware acceleration, physical scanout,
device-loss recovery, seat/master reacquisition or R2/R3 recovery works.

This document turns the research note (`docs/accelerated-recovery.md` §7–§8)
and the seam audit (`docs/smithay-seam.md`) into concrete, tightly bounded
stages with exact environment requirements, acceptance evidence, and a manual
authorization procedure. It is operational, not a design novel. It cites
primary sources; all web sources were accessed **2026-12-25**.

Conventions:

- **[OBS-LAB]** observed inside the bounded Docker lab by the feature-gated
  `./lab/run egl-caps` probe (`src/backend/egl_probe.rs`), artifact
  `egl-caps-1798202052`.
- **[OBS-LOCAL]** observed in the pinned local source/tree (`docs/smithay-seam.md`,
  `docs/upstreams.md`, this repository).
- **[DOC]** stated in a cited primary source (Wayland protocol XML, kernel
  documentation or kernel source) with access date 2026-12-25.
- **[ENV]** environment/device requirement (what must exist outside the default
  lab).
- **[H]** hypothesis / proposed experiment, not an implemented behavior or an
  upstream API guarantee.
- **[OBS-GUEST]** observed inside the bounded Docker lab's disposable QEMU TCG
  guest (VKMS + virtio-gpu, synthetic/virtual-kernel only), artifacts
  `drm-court-1798205229` (probe-only) and `drm-court-1798206652` (9-item court);
  never physical GPU, seat/logind or R3 evidence.

**Execution update (2026-12-25, `c18a0aa`/`846f1fe` + working tree):** the bounded lab now
builds and boots a pinned QEMU TCG guest without KVM, host devices or network
(`./lab/run drm-image`, `./lab/run drm-court`; see `docs/contracts.md`
§14–§15 and `docs/decisions.md` D28/D29). Executed **synthetic guest** evidence
(**[OBS-GUEST]**) covers: C0-style capability audit of VKMS `card0` and
virtio-gpu `card1`/`renderD128` (atomic, page-flip, vblank, sequence, in/out
fence, writeback exact pixel on VKMS, PRIME udmabuf/dma_heap, binary/timeline
syncobj on virtio-gpu; gaps: VKMS syncobj `EOPNOTSUPP`/no CRC, virtio-gpu
`udmabuf/dma_heap` PRIME `ENODEV`/no writeback/no CRC, vgem absent); raw-ioctl
atomic `TEST_ONLY`/commit and evidence-gated FB
retirement; out-fence/in-fence ordering and syncobj semantics incl.
cross-device out-fence→syncobj; kill/master-close classification and replacement
worker re-presenting A then B over coordinator-owned fixtures with an exact
writeback oracle; 32 seeded recoveries, quarantine cap 32, bounded FD/RSS; and
the integrated guest session court (`drm-session-court`, D36): real guest
Wayland client → persistent production Pikes authority → authority-spawned
replaceable guest DRM worker over the production worker IPC (copy sealed
snapshots) → VKMS atomic scanout + writeback capture with captured CRTC and
writeback out-fences → independent writeback oracle, across idle/submit/
after_flip/retiring/handoff kills and a second-client disconnect during paused
recovery (16-cycle default/seeded runs plus 4×256-cycle stress, bounded
journal/FD/RSS, fresh oracle A/restored-A/B). The guest worker is a raw DRM
ioctl fixture with CPU composition into a dumb framebuffer; this does **not**
use Smithay `DrmDevice`/`DrmCompositor`/`LibSeatSession`, a seat manager/logind,
a production protocol client, or physical scanout. A synthetic VKMS limitation
was found: killing a client with a pending VKMS writeback composer job can
fault `vkms_composer_worker` and wedge writeback out-fences; the worker splits
scanout (kill point) from writeback capture and keeps a bounded retry
(`docs/decisions.md` D36). D39's deterministic guest-only boundary fixture
(`./lab/run drm-wb-crash`, `drm-wb-crash-1798222698`) shows the scheduled kill
boundary is avoidance, not arbitrary-crash recovery: killing/closing a client
with a pending VKMS writeback capture job wedges writeback out-fences for that
boot while scanout stays healthy (no oops in the 13 single-shot cases); a
keeper owning the source fb or draining completion avoids it, and no kernel
fix was built/verified (candidate lifecycle fix documented; D39). D43 validates
that **guest-test-only keeper workaround** under arbitrary worker termination
(`drm-wb-crash` 18/18 cases, `drm-wb-crash-1798238642`: 0 oops/WARN/taint,
18 scanout ok, 9 writeback ok/exact; 4/4 asserted-healthy keeper-source cases
healthy at after-flip/at-vblank/pending-job/close-fd; the explicit
writeback-connector-disable case still wedges and is recorded honestly;
`drm-session-court --keeper-pending` seeds 20261225/20261226:
`drm-session-court-1798238537`/`-1798238554`, 16/16 recoveries each, 32
exact-oracle frames, all 16 kills confirmed with pending writeback fence,
keeper alive/clean release, kernel clean, completion faults 3/3,
`stale_rejected=1 duplicates_ignored=2`, FD growth 0). The keeper is a guest
workaround only: it does not move DRM ownership into the production authority/
core and is not production architecture; production still needs the upstream
kernel lifecycle fix or a driver-compatible design, and the limitation remains
unfixed upstream. Stages below are updated with **[OBS-GUEST]**
markers; M2(b)/C-work that requires EGL export, `linux-dmabuf`/
`linux-drm-syncobj-v1` protocols, Smithay production integration, seat/logind,
physical hardware, or production out-fence support remains **BLOCKED**.

## 1. Current capability facts (why M2(b)/(c) are blocked)

### 1.1 Software EGL/llvmpipe inside the default no-device lab [OBS-LAB]

The read-only probe (`./lab/run egl-caps`, feature `accelerated-gl`, network
disabled, no device mounts) initializes the existing Smithay surfaceless
EGL/GlesRenderer path with `EGL_PLATFORM=surfaceless`,
`LIBGL_ALWAYS_SOFTWARE=1`, `GALLIUM_DRIVER=llvmpipe`, `LP_NUM_THREADS=2`,
`MESA_SHADER_CACHE_DISABLE=true` and reports:

| Item | Observed value |
|---|---|
| EGL client version | `1.5 libglvnd` (client vendor/APIs return null under `EGL_NO_DISPLAY`) |
| EGL display vendor/version | `Mesa Project`, `1.5` (runtime `1.5`) |
| Display client APIs | `OpenGL OpenGL_ES` |
| `EGL_MESA_platform_surfaceless` | client extension: **yes**; not listed as a display extension (it is a platform/client extension) |
| `EGL_EXT_image_dma_buf_import` | display extension: **yes** |
| `EGL_EXT_image_dma_buf_import_modifiers` | display extension: **yes** |
| `EGL_MESA_image_dma_buf_export` | **absent** (client and display) |
| `EGL_ANDROID_native_fence_sync` | **absent** (so no native fence fd from EGL sync) |
| `EGL_KHR_fence_sync` | display extension: **yes**; sync object creation **ok**, `native=no` |
| `EGL_KHR_image_base`, `EGL_KHR_gl_texture_2D_image` | display extensions: **yes** |
| DMA-BUF format tables | 114 texture formats / 80 render formats; `ARGB8888/Linear` and `XRGB8888/Linear` present |
| GLES vendor / renderer / version | `Mesa` / `llvmpipe (LLVM 23.1.5, 256 bits)` / `OpenGL ES 3.2 Mesa 26.3.2-arch1.1`; GLSL ES 3.20 |
| GL interop extensions | `GL_OES_EGL_image`, `GL_OES_EGL_sync`, `GL_EXT_memory_object(_fd)` present |
| EGL devices | one device `0:software=true`; no `EGL_EXT_device_drm`; render-node property query fails |
| Device nodes | `/dev/dri` **absent**, `/dev/udmabuf` **absent**, `/dev/dma_heap` **absent**; no DRM/syncobj nodes |
| `/sys/class/drm` | lists `card1`, connectors and `renderD128` (read-only sysfs visibility only; not mounted/accessible in the container) |
| Open attempts | `/dev/dri/renderD128` and `/dev/dri/card0`: **ENOENT**; `GbmDevice::new` not attempted because open failed |

**Exact fact:** in the default container, **llvmpipe surfaceless EGL cannot
export a real dma-buf fd** because `EGL_MESA_image_dma_buf_export` is absent;
the DMA-BUF export attempt is therefore not performed. Import extensions and
formats are advertised, but there is no exporter device, render node or
udmabuf/dma-heap node to produce a test dma-buf and no path to verify a real
import. This is not a lab configuration mistake; it is a driver/extension and
device-node limit of the pinned Mesa image with no DRM node.

### 1.2 Pinned Smithay 0.7.1 seam facts [OBS-LOCAL]

From `docs/smithay-seam.md` (pinned source root
`/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1/src/`):

- `GlesRenderer` implements `ImportDma::import_dmabuf` requiring
  `GL_OES_EGL_image` and EGL `EGL_KHR_image_base`/`EGL_EXT_image_dma_buf_import`;
  modifiers require `EGL_EXT_image_dma_buf_import_modifiers`. The texture is
  cached by `WeakDmabuf`; validity is tied to the buffer lifetime.
- `EGLDisplay::create_dmabuf_from_image` needs `EGL_KHR_image_base` /
  `EGL_MESA_image_dma_buf_export`; without an exporter extension it cannot
  produce dma-buf fds.
- `GbmAllocator::new(device, flags)` + `Allocator::create_buffer` allocate
  GBM buffers; `GbmDevice::new` needs an open DRM/GBM device.
- `DrmDevice::new(DrmDeviceFd, bool) -> (DrmDevice, DrmDeviceNotifier)`;
  `DrmSurface` exposes `crtc`, `commit_pending`, `test_state`, `commit`,
  `page_flip`, `is_active`; atomic path uses
  `ALLOW_MODESET | TEST_ONLY` for tests and `PAGE_FLIP_EVENT | NONBLOCK` for
  page flips. `DrmEvent::VBlank(crtc)` carries `EventMetadata { time, sequence }`.
- `LibSeatSession::new() -> (LibSeatSession, LibSeatSessionNotifier)`;
  `Session::{open, close, change_vt, is_active, seat}`; `!Send`/`!Sync`
  (`Rc`/`RefCell`), no handoff/transfer API.
- `GlesRenderer` and `LibSeatSession` are `!Send`/`!Sync`; `DrmDeviceFd` is
  `Send+Sync` with a documented warning against creating two wrappers for the
  same fd; `DrmDevice` is empirically `Send+Sync` in 0.7.1 only.
- Public gaps: `UnderlyingStorage` has only `Wayland`/`Memory`; `ExportBuffer`
  only `Wayland`/`Allocator`; `DrmCompositor` rejects `Memory` for direct
  scan-out and always acquires an allocator swapchain slot; `DrmEvent` has no
  out-fence fd return; no cross-process DRM master/seat handoff.
- **Guest seam observations (working tree, synthetic [OBS-GUEST], see D31):**
  in QEMU TCG, Smithay 0.7.1's `DrmDeviceFd`/`DrmDevice`, atomic `DrmSurface`,
  `GbmDevice` + `EGLDisplay` + `GlesRenderer`, and `DrmCompositor` instantiate and
  drive a VKMS atomic commit from a replaceable guest worker on virtio-gpu
  primary `card1` + VKMS `card0`, with exact VKMS writeback pixels. The
  render node `renderD128` constructs GBM/EGL but GBM buffer allocation returns
  `EACCES` (`errno=13`); stock `GbmFramebufferExporter` assumes same-node GBM/KMS,
  so the guest cross-driver path used a custom `ExportFramebuffer<GbmBuffer>`
  (`PRIME_FD_TO_HANDLE` + `ADDFB2` on VKMS). `DrmEvent` exposes vblank only (no
  out-fence API); VKMS lacks syncobj (`syncobj_cap=0`); foreign
  `dma_heap/system` import through `GlesRenderer` fails (`Failed to convert
  between dmabuf and EGLImage`); a direct-open `GuestSession` was used instead of
  `LibSeatSession`/logind.

### 1.3 Kernel/protocol facts relevant to the design [DOC]

- **linux-dmabuf v5 (local pin) / v6 (main)** [Wayland protocol XML]:
  `zwp_linux_buffer_params_v1.add` carries `fd`, `plane_idx`, `offset`,
  `stride`, `modifier_hi/lo`, and v5 requires all planes of a buffer to use the
  same modifier; v4+ adds `invalid_format`; plane flags include `y_invert`,
  `interlaced`, `bottom_first`; `create`/`create_immed` yield `created`/`failed`.
  Errors include `already_used`, `plane_idx`, `plane_set`, `incomplete`,
  `invalid_format`, `invalid_dimensions`, `out_of_bounds`, `invalid_wl_buffer`.
  `zwp_linux_dmabuf_feedback_v1` communicates `format_table` (fd),
  `main_device`, tranches (`target_device`, `flags` scanout/sampling,
  `tranche_formats`); v6 requires at least one sampling tranche and adds
  `set_sampling_device`; legacy `format`/`modifier` events are deprecated since
  v4. Implicit sync via `dma_resv` is the default when no explicit sync is used.
- **linux-drm-syncobj-v1** [Wayland protocol XML]: manager `get_surface`,
  `import_timeline`; `timeline`; `surface` errors `no_surface`,
  `unsupported_buffer`, `no_buffer`, `no_acquire_point`, `no_release_point`,
  `conflicting_points`. The acquire point must be signaled before the
  compositor may sample the buffer; the release point is signaled when the
  compositor has finished using the buffer for that commit. Explicit sync is
  supported for all `linux-dmabuf` buffers; acquire/release points are required
  iff a non-null buffer is attached; when acquire and release share a timeline,
  acquire must be earlier than release; release timelines may signal out of
  order; per-buffer separate release timelines are recommended. Protocol is in
  staging/testing phase.
- **Linux DMA-BUF** [kernel `driver-api/dma-buf`]: `dma-fence` completion or
  error (`dma_fence_set_error`); force-completion on timeout/reset; `sync_file`
  export/import; `dma_resv` ordering (KERNEL < WRITE < READ < BOOKKEEP), dynamic
  importer rules, pin restrictions and locking conventions;
  `DMA_BUF_IOCTL_EXPORT_SYNC_FILE` / `IMPORT_SYNC_FILE`.
- **DRM KMS/UAPI** [kernel `gpu/drm-kms`, `gpu/drm-uapi`]: atomic `TEST_ONLY`
  validates without changing hardware; `NONBLOCK` commit returns `-EBUSY` when
  a commit is already pending (one pending commit per CRTC); flip/vblank events
  are per-CRTC; `drm_crtc_commit` has `flip_done`/`hw_done`/`cleanup_done`
  phases; `IN_FENCE_FD`/`OUT_FENCE_PTR` carry explicit fences; `no_vblank`
  generates fake vblank events; CRC has unspecified transform; writeback
  captures composition, not scanout. Render nodes are unprivileged; master/lease
  semantics govern primary nodes; hot-unplug/reset force-signals fences with
  error (e.g. `-ENODEV`) and can wedge the device (R4).
- **DRM sync objects** [kernel `gpu/drm-mm`, `include/uapi/drm/drm.h`]:
  binary and timeline sync objects, signal/wait/transfer; capabilities
  `DRM_CAP_SYNCOBJ` (`0x13`) and `DRM_CAP_SYNCOBJ_TIMELINE` (`0x14`);
  `DRM_SYNCOBJ_CREATE_SIGNALED`; wait flags `WAIT_ALL`, `WAIT_FOR_SUBMIT`,
  `WAIT_AVAILABLE`, `WAIT_DEADLINE`; ioctls across `0xBF`–`0xCF` alongside
  `DRM_IOCTL_MODE_ATOMIC` (`0xBC`), `MODE_GETFB2` (`0xCE`), `MODE_CLOSEFB`
  (`0xD0`), `GET_CAP`.
- **VKMS** [kernel `gpu/vkms` and `drivers/gpu/drm/vkms/vkms_drv.c`,
  `vkms_plane.c`, `vkms_output.c`]: software-only KMS driver with
  `DRIVER_MODESET | DRIVER_ATOMIC | DRIVER_GEM`, `DRM_GEM_SHMEM_DRIVER_OPS`,
  hrtimer vblanks, `drm_atomic_helper_fake_vblank`, configfs instances
  (including writeback/connectors/crtcs/planes). Source shows plane formats
  including ARGB/XRGB8888, 16-bit RGB, YUV and R8; `DRM_PLANE_NO_SCALING`;
  rotation/color properties; shadow-plane prepare/vmap. The inspected plane
  initialization does not advertise explicit format modifiers (NULL modifier
  list) and the driver is synthetic (no real GPU, no hardware modifiers, no
  physical scanout). Its immediate/software page-flip and fake-vblank behavior
  makes vblank/CRC/flip evidence **synthetic/contract only**.
- **DMA-BUF allocation/exchange** [kernel `driver-api/dma-buf-alloc-exchange`]:
  format/modifier negotiation, implicit vs explicit modifier rules, and
  allocation/import metadata expectations.

## 2. Scope and explicit non-claims

- This plan does **not** claim any M2(b), M2(c) or Hardware court behavior is
  implemented, tested or working.
- Software llvmpipe/EGL results (M2 step (a), `333e6d4`) remain a nested
  **contract experiment**, not real accelerated-client or physical evidence.
- D51's bounded accelerated-to-software presenter fallback falls back from
  the llvmpipe software-GL worker to the software SHM worker only; it is a
  recovery/availability policy in the bounded lab, **not** hardware
  acceleration, device-loss, DRM/KMS scanout, R2/R3 or hardware-court
  evidence, and does not unblock any M2(b)/(c) stage.
- VKMS results, if produced later, are **synthetic/contract evidence only**;
  they cannot advertise R3 hardware recovery, physical scanout, real modifier
  support or seat/device-loss behavior.
- No routine GPU-to-CPU readback is allowed on the production/healthy path;
  readback is permitted only in a test-owned oracle path, and composited GPU
  draws are counted/expected work, not "recovery copies".
- No host display fallback: a failed nested/VM/device experiment is reported as
  a failure, never retried against the live desktop.

## 3. Environment and device requirements

### 3.1 What the default no-device Docker lab can and cannot do

| Capability | Default bounded lab | Requirement to proceed |
|---|---|---|
| Software EGL/llvmpipe surfaceless import/compose/readback | **Available** (M2(a) proven; `egl-caps` probe) | — |
| Real DMA-BUF export fd | **Unavailable** (`EGL_MESA_image_dma_buf_export` absent; no `/dev/dri`, `/dev/udmabuf`, `/dev/dma_heap`) | **[ENV-E1]** authorized real render node with Mesa driver supporting export, or an approved test node exposing udmabuf/dma-heap; extension probe must report the exporter |
| Real DMA-BUF import + explicit sync test | **Unavailable** (no producer fd, no DRM/syncobj node, no `EGL_ANDROID_native_fence_sync`) | **[ENV-E2]** render node + DRM syncobj capability (`DRM_CAP_SYNCOBJ_TIMELINE`) and/or worker-side wait via DRM/syncobj or sync_file; a native Rust test client that can create/signal timelines and a delayed GPU write |
| Atomic DRM/KMS TEST_ONLY/commit | **Unavailable** (no `/dev/dri`; no master/seat) | **[ENV-E3]** disposable VM with a DRM/KMS device (VKMS first, real GPU later), private seat manager (seatd/logind) and private session bus; unprivileged user |
| VKMS | Kernel config shows `CONFIG_DRM_VKMS=m` on the host, but the module is not available/loaded in the container and module loading/privileged host changes are forbidden | **[ENV-E4]** disposable VM where `vkms` is built-in or loadable and configured via configfs; never on the live host |
| Seat acquisition/reacquisition | **Unavailable** (no seatd/logind, no input/system bus per isolation) | **[ENV-E5]** disposable VM with a private seat manager and no host input/system bus; separate authorization for any real seat/DRM master |
| Physical scanout evidence | **Unavailable** | **[ENV-E6]** separately authorized hardware test machine/VM with real GPU + verified independent observation (capture/fixture or explicitly labeled driver-attested evidence); never the live desktop |

The lab device audit recorded: no `/dev/dri`, `/dev/udmabuf`, `/dev/dma_heap`;
`/sys/class/drm` visibility only; kernel config `CONFIG_DRM_VKMS=m`,
`CONFIG_UDMABUF=y`, `CONFIG_DMABUF_HEAPS=y`; image has `libEGL`, `libGLESv2`,
`libgbm`, `libdrm`, `libseat`, `libudev`. The library presence does not grant
device access.

### 3.2 What cannot be done in the default lab (explicit)

- Creating a real DMA-BUF (export) or a real kernel syncobj/timeline fd.
- Testing `linux-dmabuf` import with a non-synthetic producer or modifiers
  against a real driver.
- Any DRM ioctl (`TEST_ONLY`, atomic commit, page flip, out-fence, vblank,
  CRC/writeback), GBM allocation, or master/seat acquisition.
- Any claim about hardware acceleration, physical scanout, device reset, or
  seat/DRM master reacquisition.
- Loading `vkms` or changing host kernel/modules is **out of scope and
  forbidden**; VKMS requires a disposable VM.

## 4. M2(b) — real GPU rendering + DMA-BUF lifetime + explicit sync

Entry gate (**all required before any M2(b) code claim**; **[OBS-GUEST]**
provides only synthetic semantics for dma-buf/udmabuf/dma_heap PRIME + syncobj/
sync_file in the guest court, not a production protocol/EGL path):

1. **[ENV-E1/E2]** An authorized environment with a real render node (see §7)
   where the EGL probe reports `EGL_MESA_image_dma_buf_export` (or a documented
   alternative exporter), `EGL_EXT_image_dma_buf_import(_modifiers)`,
   `EGL_KHR_fence_sync`/native fence support as needed, and a working
   `EGL_EXT_device_drm`/GBM device. An `egl-caps` run inside that environment
   must be captured as the first artifact.
2. A native Rust test client (no Python) capable of creating dma-buf-backed
   buffers with a real GPU/driver write and explicit sync (timeline points or
   sync_file fences) plus a test-owned output oracle; and a same-backend
   monolithic control.
3. A decision record update (D27 addendum or new D-number) for the chosen
   ownership split and any dependency additions; `Cargo.lock` pinned.

Bounded stages:

- **B0 — capability and format gate (read-only):** Run `egl-caps` in the
  authorized environment; record exporter/import/modifier/fence extensions,
  DRM render node identity, DRM capabilities (`DRM_CAP_SYNCOBJ`,
  `DRM_CAP_SYNCOBJ_TIMELINE`), available DMA-BUF heaps/udmabuf (only if
  authorized), and GBM device creation. **Acceptance:** artifact shows a real
  exporter; no code path enabled otherwise. If export is absent, stop and record
  BLOCKED (do not emulate success).
- **B1 — DMA-BUF import into the worker (no protocol change yet):** Worker
  imports a test-owned dma-buf fd via Smithay `ImportDma::import_dmabuf` into
  `GlesRenderer` (modifiers only when the display extension and driver both
  advertise them), samples into the offscreen target, and publishes via the
  existing output file. The test oracle owns the dma-buf producer and verifies
  bytes independently (readback on the **test oracle** path only). **Acceptance:**
  exact pixel oracle for XRGB/ARGB (or explicitly recorded format/color-space
  limits); no authority CPU copy/readback; import fd lifetime/ownership audit;
  no extension/format advertised beyond what B0 observed.
- **B2 — lifetime and retirement (authority-owned descriptors, no early
  reuse):** Authority accepts fd/metadata from the client over `linux-dmabuf`
  only if/when the protocol global is implemented with the exact advertised
  version (local pin is v5; do not advertise unimplemented v6 features);
  retains dup'd descriptors and outstanding-use metadata; validates plane
  count/index/offset/stride/modifier/dimensions per the protocol XML errors;
  tracks uses per output. **Acceptance:** malformed/duplicate/oversized/unknown
  descriptors rejected without harming the authority; retirement only on
  independent proof, otherwise quarantine bounded by count/bytes; no release
  before proof; worker kill at import/acquire/submit/commit/retire boundaries
  leaves resources outstanding/quarantined; stale/duplicate completions never
  retire current uses; a second client progresses; disconnect during recovery
  is clean. Healthy-path copy accounting compared to the same-backend control
  (zero authority copy/readback; GPU composited draw counted).
- **B3 — explicit sync:** Implement `linux-drm-syncobj-v1` only when the
  authority can own the protocol objects and validate point semantics
  (`no_acquire_point`, `no_release_point`, `conflicting_points`,
  `unsupported_buffer`, timeline import errors) and the worker can wait on the
  acquire point before sampling and signal the release point only after
  retirement proof. **Acceptance:** acquire point is always signaled before
  sample/scanout; release point never signaled before proof; same-timeline
  acquire < release; out-of-order releases never promoted to early reuse;
  per-buffer release timelines kept distinct; never-signaled/stalled/malformed
  timelines handled with bounded timeouts without authority crash; implicit-sync
  delayed client write respected; multi-output shared dma-buf use tracked until
  every scanning output retires; explicit non-claim that nested output is not
  physical scanout and R2 is not advertised until the R2 matrix passes with a
  real accelerated client/backend.

M2(b) blockers (observed): no exporter extension on llvmpipe; no render
node/udmabuf/dma-heap in lab; no syncobj device or native fence fd; Smithay
0.7.1 explicit-sync integration unverified/absent; `UnderlyingStorage`/
`ExportBuffer` gap prevents authority dma-buf direct scan-out; durability vs
zero-copy liveness tension (withholding release can deadlock a single-buffered
client — must be evaluated against buffer pools/multiple surfaces/protocol
violators, or an authority-owned GPU copy must be counted and measured).

## 5. M2(c) — atomic DRM/KMS in a disposable VKMS-enabled VM

Entry gate: **[ENV-E3/E4]** disposable VM, no host devices or live desktop, with
`vkms` available (built-in or loadable inside the VM), a private seat manager
and private session bus, unprivileged user, bounded cgroups and `--network=none`
for execution. All VKMS artifacts must be labelled **synthetic/contract**.

**Executed guest evidence (`c18a0aa`/`846f1fe` + working tree, [OBS-GUEST]):**
C0 capability audit is executed for VKMS and virtio-gpu in the QEMU TCG guest;
the raw DRM semantics of C1/C2/C3 (atomic TEST_ONLY/commit,
FLIP_COMPLETE/vblank/sequence, out-fence/IN_FENCE ordering, pending-flip
`EBUSY`, master-close and replacement worker re-presenting A then B, 32 seeded
recoveries, quarantine cap and FD/RSS bounds) are executed with custom
native-Rust DRM ioctl fixtures and coordinator-owned `udmabuf`/`dma_heap`
fixtures. The working tree additionally executes the bounded M2(c) Smithay DRM
stack seam experiment (`drm-smithay-seam`): a guest-only `GuestSession`,
`DrmDeviceFd`/`DrmDevice`, atomic `DrmSurface`, `GbmDevice`/`EGLDisplay`/
`GlesRenderer` on virtio-gpu `card1`, `DrmCompositor` with a custom cross-driver
`ExportFramebuffer<GbmBuffer>` (`PRIME_FD_TO_HANDLE` + `ADDFB2` onto VKMS), two
atomic commits with exact 307,200-pixel VKMS writeback verification (A/B), and
one worker SIGKILL + replacement DRM-master reacquire cycle. The working tree
additionally joins the real system components in the guest
(`drm-session-court`, D36): a real `wayland-client` process → persistent
production authority → authority-spawned replaceable guest DRM worker over the
production worker IPC → VKMS atomic scanout plus writeback capture (captured
CRTC and writeback out-fences, evidence-gated FB retirement) → separate
independent writeback oracle, with kill boundaries idle/submit/after_flip/
retiring/handoff and a second client disconnect during paused recovery; default
`drm-session-court-1798216851`, seeded `drm-session-court-1798216866`, and four
256-cycle stress runs (`1798216274`/`1798216419`/`1798216559`/`1798216703`)
passed with exact frames. D38 adds strict BeforeCommit/AfterCommit ownership
classification (AfterCommit uncertainty fails/quarantines the epoch with no
retry/reuse/fake retirement), exact `ENOENT` `GETFB2` retirement proof, a
13-case deterministic `--fault-matrix` (default/seeded PASS, artifacts
`drm-session-court-1798221318`/`-1798221337`), and tests-only scalar
compositor-oracle cross-checks. **These results are still
synthetic virtual-kernel only**: no `LibSeatSession`/logind seat, no VT switch,
no physical scanout and no R2/R3; the guest worker is a raw-ioctl fixture with
CPU dumb-buffer composition and a synthetic VKMS composer-fault limitation
(mitigated by splitting scanout from writeback capture, D36; the D38 fault
matrix does not solve that kernel limitation and only drains its injected
writeback-fence case; D39 deterministically reproduces the pending-job
writeback wedge in 13 fresh guests (`drm-wb-crash-1798222698`, 0 oops, 5
writeback-healthy/8 wedged, all scanout-healthy); D43 validates a guest-only
source-fb keeper workaround under arbitrary worker termination in 18 fresh
guests (`drm-wb-crash-1798238642`, 0 oops, 9 writeback-healthy/exact, 9
wedged, all scanout-healthy; 4/4 asserted-healthy keeper cases pass) and in
the integrated real-client/authority/oracle court (`--keeper-pending` seeds
20261225/20261226, 16/16 each, exact restored A/B, kernel clean), while
recording that an explicit writeback-connector-disable commit while pending
still wedges and that the default court's scheduled kills still avoid the
window; arbitrary SIGKILL recovery in the default court is not claimed;
kernel limitation remains unfixed upstream; oracle verification depends on
VKMS writeback health for that boot). Remaining
C1/C2/C3 blockers are the production seat path
(`LibSeatSession`/logind with pause/activate and VT), a Smithay-independent
out-fence capture/report/validation wiring (Smithay 0.7.1 `DrmEvent` returns no
out-fence; the guest direct worker captures CRTC/writeback out-fences itself,
closing the retirement gap only in the synthetic raw-ioctl path; production
wiring and `linux-dmabuf`/`linux-drm-syncobj-v1` protocol integration remain
absent), foreign/kernel
DMA-BUF import through `GlesRenderer` (guest fails `Failed to convert between
dmabuf and EGLImage` for `dma_heap/system`), render-node GBM allocation
(`EACCES` in guest), production exporter choice (custom cross-driver exporter is
experimental), and physical/VT behavior.

Bounded stages:

- **C0 — DRM/VKMS capability audit in the VM:** enumerate `/dev/dri/card*` (VKMS
  primary) and render nodes if any; record `DRM_CAP_SYNCOBJ`,
  `DRM_CAP_SYNCOBJ_TIMELINE`, atomic support, plane formats and modifiers
  (VKMS source suggests NULL modifiers — verify empirically, do not assume),
  configfs instance controls, vblank behavior. **Acceptance:** audit artifact
  states synthetic driver identity and capabilities; no hardware claim.
- **C1 — composited atomic commit via Smithay:** Worker owns
  `DrmDevice`/`DrmSurface`/`DrmCompositor`/`GbmAllocator`/exporter/
  `GlesRenderer`/`LibSeatSession` (D15 split); authority remains free of
  DRM/seat/GL types. Start with the composited path (authority-committed images
  imported and rendered into the worker swapchain) because 0.7.1 has no public
  authority-dmabuf direct-scan-out variant; do not claim zero-copy/direct
  scan-out. Run `TEST_ONLY` for format/plane/mode, then a real nonblocking
  atomic commit. **Acceptance:** unsupported configs rejected by `TEST_ONLY`
  with no hardware change; real commit completes; a per-CRTC flip event and
  vblank metadata are observed via `DrmEvent`/`DrmDeviceNotifier`; only one
  pending commit per CRTC (handling `-EBUSY`); worker `Presented` is never
  treated as scanout evidence.
- **C2 — completion evidence and out-fence handling:** Because `DrmEvent` in
  0.7.1 exposes vblank crtc/metadata but no out-fence fd, the worker must
  capture/report the out-fence itself (property/fence path) or the seam must be
  addressed; the authority validates kernel event/fence metadata independently
  of the worker's `Presented` message, rejects stale/duplicate/out-of-order
  evidence, and tracks per-CRTC outstanding uses. **Acceptance:** flip/vblank
  evidence captured with counter/timestamp; out-fence fd ownership (dup/close)
  audited; commit failure paths (`-EBUSY`, error fences force-signaled) do not
  corrupt state; synthetic-label attached to all VKMS evidence.
- **C3 — kill boundaries and reacquisition (synthetic):** Kill the worker at
  import/acquire/before queue/pending flip/after flip before report/active
  scanout; classification of master close (continues/blanks/restores) recorded
  for VKMS; replacement opens DRM/seat afresh and re-presents retained frame A
  then B over the same client connection; detection time reported separately
  from time to first verified recovered frame; unknown uses quarantined; no
  early release. **Acceptance:** all kill boundaries exercised; one-current-
  master invariant checked; no FD/RSS/GPU-memory leak; VKMS results labelled
  contract-only; R3 not advertised.

M2(c) blockers (observed): no `/dev/dri` or DRM master/seat in default lab;
`CONFIG_DRM_VKMS=m` availability needs a disposable VM; no out-fence fd in
Smithay `DrmEvent`/`DrmCompositor` (guest seam confirms vblank-only events and
VKMS `syncobj_cap=0`); `DrmCompositor` rejects memory-backed elements and
always takes an allocator slot; no live DRM master/seat handoff; `GlesRenderer`/
`LibSeatSession` are `!Send`; foreign `dma_heap/system` import through
`GlesRenderer` fails on the guest virtio-gpu/Mesa path; render-node GBM
allocation `EACCES` in guest; stock `GbmFramebufferExporter` is same-node and
insufficient for the cross-driver guest path; `VKMS` synthetic-only.

## 6. Hardware court — scanout, device reacquisition, recovery

Requires **[ENV-E6]**: a separately authorized physical test machine or
disposable VM with a real GPU DRM node, named backend/driver, private seat
manager, independent observation of the output (capture/fixture or explicitly
labeled driver-attested evidence), and no live desktop fallback. VKMS and
nested/software runs never satisfy this court.

**Status: NOT RUN / BLOCKED.** The executed guest court (`drm-court-1798206652`)
is synthetic VKMS/virtio-gpu evidence only; it is explicitly labelled
`no-physical-gpu`/`not-R3` and does not advance H0–H3.

Bounded stages:

- **H0 — authorization and device inventory:** Record the single selected
  primary/render node, its driver/PCI identity, approved seat manager and test
  display, owner authorization, and isolation checklist (§7). Probe
  (`egl-caps`, DRM capability audit) must pass; no host display socket, input
  device, system bus or home directory mounted.
- **H1 — physical scanout evidence:** Real atomic modeset + composited scanout
  from the worker; verify the independent output oracle observes frames A and B.
  Distinguish kernel event/out-fence evidence (T1/T2) from worker self-report
  (T0, rejected) and from physical observation; CRC is not a content oracle
  (unspecified transform) and writeback captures composition, not scanout.
  **Acceptance:** independent oracle confirms the displayed frame sequence;
  no routine GPU-to-CPU readback on the production path; same-backend monolithic
  control timing/copy accounting; backend/profile/workload/sample count recorded.
- **H2 — worker kill/reacquisition on hardware:** Kill at import/acquire/pending
  flip/after flip/active scanout; classify actual CRTC/connector/DPMS state and
  master-close behavior; replacement reacquires seat/DRM, re-presents retained
  A (verified flip/out-fence + independent oracle), then B over the same
  connection without client reconnect; stale epoch completion rejected;
  retained resources not released early; transient blank allowed only if
  recorded; detection time separate from first verified recovered frame; VT
  switch/pause/resume handling with a private seat manager; one-current-master
  invariant; old worker alive/stalled conflict path bounded.
- **H3 — repeated stress and R3 decision:** ≥100 seeded recoveries at all
  submission/retirement boundaries on the named hardware backend; post-warmup
  FD/RSS/GPU-memory and quarantine trends; any failure keeps a minimal
  reproducer and blocks R3; device-loss/reset is classified R4 (non-recovered;
  no fabricated release or "frame restored" claim; clients may need reconnect/
  logout/restart). R3 is advertised only if the R2/R3 matrix in
  `docs/accelerated-recovery.md` §7 passes on this named hardware with
  independent evidence; otherwise status stays NOT ADVERTISED.

Hardware-court blockers (observed): no authorized hardware environment
identified; no `/dev/dri` or seat in default lab; no approved device-loss/reset
harness; physical scanout observation requires external/user-provided fixture;
Smithay gaps from §1.2 remain.

## 7. Manual authorization profile and procedure

No stage above runs on the developer's CachyOS/Omarchy session. Approval is
explicit, named and recorded before execution; absent approval the status stays
**BLOCKED**.

### 7.1 What the owner/environment must provide

For **M2(b)** (chosen render/device access):

- A named, single selected DRM render node (for example
  `/dev/dri/renderD<NN>` on a specific PCI GPU) OR an approved disposable VM
  exposing it; never full `/dev/dri`, never input devices, never a host display
  socket (`WAYLAND_DISPLAY`/`DISPLAY`), never the host system bus or home
  directory.
- Permission for the unprivileged test user (uid 1000) to open that node
  read/write inside the isolated container/VM, plus driver/firmware present in
  the image; confirmation that opening it cannot affect the live session
  (render node only; no DRM master needed for M2(b)).
- Confirmation that `EGL_MESA_image_dma_buf_export` and whichever explicit-sync
  path is chosen are supported by that driver in the VM/image.
- If udmabuf/dma-heap is proposed instead of a render node: explicit approval
  and a documented reason; note that llvmpipe still lacks the export extension,
  so this alone may not unblock M2(b).

For **M2(c)** and **Hardware court**:

- A disposable VM (preferred) with `vkms` built-in or loadable and a private
  seat manager/private session bus, no host device passthrough unless
  specifically authorized; or a separately authorized test machine/VM with a
  named real GPU and private seat manager for the Hardware court.
- Independent output observation (capture/fixture) for Hardware court, and
  owner approval for physical controls/reset testing; no live desktop fallback.

### 7.2 Launch and isolation rules (unchanged from AGENTS.md)

- All builds/tests inside the bounded lab or authorized disposable VM; no
  Cargo/tests on the host; no Python; native Rust only.
- `./lab/run doctor` first; verify cgroup v2 memory (start 4 GiB ceiling, zero
  swap, 2 CPUs, 256 PIDs, 2 Cargo jobs, 2 test threads; lower to preserve ≥4 GiB
  or 30% host headroom), user 1000:1000, `no-new-privileges`, seccomp, caps 0,
  `--network=none` for execution, private `XDG_RUNTIME_DIR`, no host display/
  session env.
- Network fetch/allocation steps are separate, bounded, pinned and serialized;
  tests run offline.
- Device grant, if approved, is **one specific node** bind-mounted read/write
  into an otherwise isolated container/VM; no privileged Docker, no kernel/
  module changes, no host kernel modification, no loading modules on the host.
- Never mount `/dev/dri` wholesale, `/dev/input`, `/dev/uinput`,
  `/run/systemd/seats`, host D-Bus/system bus, host home or Docker socket into
  an execution container.
- A failed experiment is reported FAIL/BLOCKED with the artifact; do not retry
  on the live desktop.

### 7.3 Authorization record (to be filled when granted)

- Scope: `M2(b)` / `M2(c)` / `Hardware court` (one only).
- Approved environment (VM/container/test machine), image digest, kernel
  version/config, driver and firmware versions, selected device node(s), seat
  manager, display/output observation method.
- Owner name/decision, date, expiry/revocation, and confirmation of isolation
  checklist (no input/system bus/home/host display/Docker socket).
- Artifact IDs for `doctor`, `egl-caps`, DRM capability audit and the stage
  runs.

## 8. Acceptance test matrix (summary)

| Stage | Scenario / kill point | Required acceptance evidence |
|---|---|---|
| M2(b) B0 | Capability audit | Real exporter extension, render node identity, DRM syncobj caps, GBM device creation; captured artifact; otherwise stop BLOCKED |
| M2(b) B1 | DMA-BUF import + pixel oracle | Test-owned producer + independent test readback oracle byte-matches frames; import fd lifetime/ownership audit; no production readback/copy |
| M2(b) B2 | Lifetime/retirement/quarantine | No release before proof; outstanding uses tracked per output; quarantined uses bounded and never reused; malformed fds/planes rejected; stale/duplicate completions ignored; worker kill at import/acquire/submit/commit/retire boundaries leaves uses outstanding; second client progress and disconnect handled |
| M2(b) B3 | Explicit sync | Acquire point signaled before sample/scanout; release point signaled only after retirement proof; acquire < release on shared timeline; out-of-order release not early reuse; per-buffer timelines distinct; never-signaled/stalled/malformed timelines handled with bounded timeout; implicit-sync delayed write respected; multi-output shared dma-buf tracked |
| M2(c) C0 | VM audit | VKMS/configfs capability artifact with synthetic label; modifiers verified (not assumed from source) |
| M2(c) C1 | Atomic TEST_ONLY + real commit | Unsupported config rejected with no change; real commit completes; one pending per CRTC (-EBUSY handled); per-CRTC flip/vblank event; worker self-report not evidence; composited path only (no zero-copy claim) |
| M2(c) C2 | Completion evidence/out-fence | Out-fence fd captured/reported and validated; stale/duplicate/out-of-order evidence rejected; fd ownership audit; VKMS evidence labelled synthetic |
| M2(c) C3 | Kill boundaries/reacquisition (synthetic) | Kill before/during/after commit and scanout; master-close classification recorded; replacement reacquires DRM/seat and re-presents A then B over same connection; detection vs first verified frame separate; no leak |
| Hardware H1 | Physical scanout | Independent output oracle observes A→B; no production readback; same-backend control accounted; kernel fence/event tier separated; CRC/writeback limits stated |
| Hardware H2 | Kill/reacquisition on hardware | Seat/DRM reacquisition measured; one-current-master invariant; output/master-close behavior classified; retained A verified by independent observation; B over same connection; VT pause/resume; transient blank recorded |
| Hardware H3 | Stress/R3 | ≥100 seeded recoveries on named backend; bounded FD/RSS/GPU-memory/quarantine; R4 device-loss classified as non-recovered; R3 advertised only on full R2/R3 pass with named backend/evidence tier |
| Cross-cutting | Lock/blank design invariants | Lock ack only after fresh secure evidence for every output; new output covered; no capture of prior content; recovery during lock never unlocks (not implemented; design-level until seat/DRM exists) |

**Oracle/readback policy:** the production/healthy path never reads GPU frames
back to CPU for recovery; an independent test-owned oracle may read back the
nested/test output or observe physical output. Any test readback is labelled as
test-only. GPU composited draws are expected work; authority CPU copies/
readbacks are counted and compared with a same-backend monolithic control.

**No host display fallback:** every stage runs only in the approved isolated
environment; a failed nesting/authorization/device setup is reported, not
worked around on the live session.

## 9. Explicit non-claims and current status

- **M2(b) status:** **BLOCKED** for a production/protocol/EGL path —
  `EGL_MESA_image_dma_buf_export` absent on llvmpipe in the pinned host lab; no
  `/dev/dri`, `/dev/udmabuf`, `/dev/dma_heap` in the host lab; no render node,
  no syncobj/timeline device, no native fence fd there; explicit sync
  unverified/absent in Smithay/Gles; no `linux-dmabuf`/`linux-drm-syncobj-v1`
  protocol implementation. **[OBS-GUEST]** adds synthetic guest evidence for
  udmabuf/`dma_heap/system` PRIME import/export and sync_file/syncobj semantics
  on VKMS/virtio-gpu, with virtio-gpu PRIME import of those providers `ENODEV`.
  Procedure to unblock: §7 authorization of a single real render node (or
  disposable VM with it) plus B0 probe.
- **M2(c) status:** **partially executed as synthetic guest evidence; BLOCKED
  for production/physical** — `[OBS-GUEST]` executes VKMS/virtio-gpu capability
  qualification, the 9-item raw-ioctl recovery court (atomic TEST_ONLY/commit,
  evidence-gated retirement, page-flip/vblank/out-fence, master-close,
  replacement worker, 32 seeded recoveries; quarantine cap 32; FD/RSS bounds),
  the bounded Smithay DRM stack seam experiment (`drm-smithay-seam`, D31:
  `DrmDeviceFd`/`DrmDevice`/`DrmSurface`/`GbmDevice`/`EGLDisplay`/`GlesRenderer`/
  `DrmCompositor` with custom cross-driver exporter, exact VKMS writeback
  A/B frames, one worker SIGKILL + master reacquire), and the integrated guest
  session court (`drm-session-court`, D36: real Wayland client → persistent
  authority → authority-spawned replaceable DRM worker over production worker
  IPC → VKMS atomic scanout/writeback with captured CRTC+writeback out-fences
  → independent oracle, kill boundaries idle/submit/after_flip/retiring/handoff
  plus second-client disconnect, 16-cycle default/seeded and 4×256-cycle stress
  runs, bounded journal/FD/RSS, and D38 strict Before/After-commit ownership,
  exact `ENOENT` retirement proof plus 13-case deterministic fault matrix and
  tests-only scalar compositor oracle) inside QEMU TCG. Still absent:
  `LibSeatSession`/logind private seat manager and VT pause/resume, production
  out-fence capture/report (Smithay `DrmEvent` has none; guest raw ioctls only),
  foreign/kernel DMA-BUF import through `GlesRenderer`, real
  `linux-dmabuf`/`linux-drm-syncobj-v1` protocol integration, physical VT/device
  behavior, and a production-compositor worker (neither seam nor guest
  session worker is promoted). VKMS lacks syncobj and CRC; virtio-gpu cannot
  PRIME-import udmabuf/dma_heap; render-node GBM allocation `EACCES`; vgem
  absent; future timeline-point export `EINVAL`; the synthetic VKMS composer
  fault under a pending writeback job at client kill is documented and
  mitigated only in the guest fixture (D38 does not solve it; D39
  deterministically reproduces the pending-job writeback wedge and explicitly
  separates scheduled-kill avoidance from arbitrary-crash recovery; D43
  validates the guest-only source-fb keeper workaround in the deterministic
  fixture and `--keeper-pending` integrated mode, records the explicit
  writeback-disable limitation, moves no DRM ownership into production and
  claims no kernel fix); production DRM worker is not promoted. Procedure to unblock: §7 authorization
  of a disposable VKMS-enabled VM and a production path that uses Smithay/seat.
- **Hardware court status:** **BLOCKED / NOT RUN** — no authorized hardware
  environment, no physical output observation fixture, no approved reset/
  device-loss harness. Guest VKMS/virtio-gpu results never satisfy this court.
  Procedure to unblock: §7 authorization of a named test machine/VM and
  independent observation.
- **Seat/VT/logind status:** the new §26 `seat-court` (D50) adds only a
  **guest-local seat fixture** inside the disposable QEMU TCG guest (virtual
  uinput keyboard/mouse devices → real kernel evdev → replaceable guest seat
  broker → neutral authority `input.sock`), with lock/recovery isolation.
  It is not `seatd`/`logind`/`libseat`, not VT switching, not DRM-master
  mediation and not a production seat manager; no host/physical input/device
  is used. Production seat management (seatd/logind/libseat acquisition, VT
  pause/resume, physical device ownership and login session activation)
  remains **outstanding/BLOCKED** and requires the separately authorized
  disposable VM/seat path above.
- No production DRM worker, physical scanout, seat/logind, lock, hardware
  capability, R2 or R3 is claimed for any of the above. Executed in this batch:
  the integrated guest session court (`drm-session-court`, D36), the bounded
  guest-only Smithay DRM stack seam experiment (`drm-smithay-seam`, D31), the
  read-only EGL capability probe (`src/backend/egl_probe.rs`, `./lab/run
  egl-caps`, `pikes egl-caps`), the QEMU TCG guest harness and VKMS/virtio-gpu
  qualification (`c18a0aa`), and the 9-item guest DRM court (`846f1fe`), all
  labelled synthetic/virtual-kernel, plus documentation/evidence updates.

## 10. Sources (accessed 2026-12-25)

Web primary sources:

- Wayland `linux-dmabuf-v1.xml` (v5/v6):
  <https://gitlab.freedesktop.org/wayland/wayland-protocols/-/raw/main/stable/linux-dmabuf/linux-dmabuf-v1.xml>
- Wayland `linux-drm-syncobj-v1.xml`:
  <https://gitlab.freedesktop.org/wayland/wayland-protocols/-/raw/main/staging/linux-drm-syncobj/linux-drm-syncobj-v1.xml>
- Linux DMA-BUF:
  <https://docs.kernel.org/driver-api/dma-buf.html>
- Linux DMA-BUF allocation/exchange:
  <https://docs.kernel.org/driver-api/dma-buf-alloc-exchange.html>
- DRM KMS:
  <https://docs.kernel.org/gpu/drm-kms.html>
- DRM UAPI:
  <https://docs.kernel.org/gpu/drm-uapi.html>
- DRM memory management / sync objects:
  <https://docs.kernel.org/gpu/drm-mm.html>
- VKMS:
  <https://docs.kernel.org/gpu/vkms.html>
- Linux source (master, accessed 2026-12-25):
  `include/uapi/drm/drm.h`,
  `drivers/gpu/drm/vkms/vkms_drv.c`, `vkms_plane.c`, `vkms_output.c` under
  <https://git.kernel.org/pub/scm/linux/kernel/git/torvalds/linux.git/tree/>

Local pinned sources and records:

- `docs/smithay-seam.md` (Smithay 0.7.1 audit; §1.1 paths, §3.2/§3.3/§3.5/
  §3.6/§3.7/§3.8, §4.1–§4.3, §5).
- `docs/accelerated-recovery.md` §2–§8 (buffer lifetime, sync, DRM, seat,
  reset, R2/R3 matrices and blocker summary).
- `docs/upstreams.md`, `docs/contracts.md` (incl. §27 fallback),
  `docs/decisions.md` D15/D25/D26/D27/D51, `docs/evidence.md` (EGL probe,
  fallback court and extended court records).
- `src/backend/egl_probe.rs`, `src/backend/gles_worker.rs`,
  `src/backend/accelerated_probe.rs`, `tests/authority_boundary.rs`,
  `lab/run`.
