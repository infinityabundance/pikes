# Smithay 0.7.1 seam audit for a replaceable accelerated presentation worker

Status: **source audit only**. No compilation, test, DRM commit, VKMS/VM run or
GPU probe was performed. Nothing here is a claim that an accelerated path
already works for Pikes.

Conventions used below:

- Smithay citations are relative to
  `/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1/src/`
  unless a full path is shown.
- Pikes citations are relative to the repository root.
- **Observed** means directly read from the pinned source with the commands in
  §7. **Hypothesis** means a proposed M2 experiment, not an upstream API claim.

## 1. Pinned source inspected

### 1.1 Paths and crate versions

Smithay source root inside the bounded lab container:

`/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1`

The Cargo registry cache contained these matching Wayland/Smithay crates
(verified by the path listing command in §7):

| Crate | Cached version | Source inspected |
|---|---|---|
| `smithay` | `0.7.1` | Yes, full source tree via `find`/`grep`/`nl` |
| `wayland-server` | `0.31.14` | Cached; Smithay API used through re-exports |
| `wayland-client` | `0.31.14` | Cached (dev-dependency in Pikes) |
| `wayland-backend` | `0.3.17` | Cached |
| `wayland-protocols` | `0.32.8` | Cached |
| `wayland-protocols-misc` | `0.3.8` | Cached |
| `wayland-protocols-wlr` | `0.3.8` | Cached |
| `wayland-sys` | `0.31.11` | Cached |
| `wayland-scanner` | `0.31.11` | Cached |
| `drm-fourcc` | `2.2.0` | Cached; used by Smithay allocator/renderer types |

Pikes pins `smithay = { version = "=0.7.1", default-features = false, features =
["wayland_frontend"] }` (`Cargo.toml:10`). `wayland-server = "=0.31.14"` and
`wayland-protocols = "=0.32.8"` are also pinned (`Cargo.toml:11-12`).

### 1.2 Feature state observed

Smithay 0.7.1 declares these relevant features in its crate manifest
(`Cargo.toml` in the pinned Smithay crate root, lines 50-164):

| Feature | Definition observed | Enabled by Pikes? |
|---|---|---|
| `wayland_frontend` | `wayland-server`, `wayland-protocols`, `wayland-protocols-wlr`, `wayland-protocols-misc`, `tempfile` (`Cargo.toml:148-154`) | **Yes** |
| `backend_drm` | `drm`, `drm-ffi` (`Cargo.toml:51-54`) | No |
| `backend_gbm` | `gbm`, `cc`, `pkg-config`, `backend_drm` (`Cargo.toml:59-64`) | No |
| `backend_egl` | `gl_generator`, `libloading` (`Cargo.toml:55-58`) | No |
| `backend_session` | marker (`Cargo.toml:68`) | No |
| `backend_session_libseat` | `backend_session`, `libseat` (`Cargo.toml:69-72`) | No |
| `backend_udev` | `udev`, `input/udev` (`Cargo.toml:73-76`) | No |
| `renderer_gl` | `gl_generator`, `backend_egl` (`Cargo.toml:117-120`) | No |
| `renderer_pixman` | `pixman` (`Cargo.toml:129`) | No |
| `use_system_lib` | `wayland_frontend`, `wayland-backend/server_system`, `wayland-sys`, `gbm?/import-wayland` (`Cargo.toml:142-147`) | No |

Observed module gating in Smithay:

- `wayland` is emitted only with `wayland_frontend` (`src/lib.rs:72-73`).
- `backend::allocator` and `backend::renderer` are unconditional
  (`src/backend/mod.rs:82-84`) but their optional submodules are gated
  (`src/backend/allocator/mod.rs:18-25`: `dumb` needs `backend_drm`, `gbm` needs
  `backend_gbm`, `vulkan` needs `backend_vulkan`); `src/backend/renderer/mod.rs:27-34`
  gates `gles` on `renderer_gl` and `pixman` on `renderer_pixman`.
- `backend::drm` requires `backend_drm` (`src/backend/mod.rs:86-87`);
  `backend::egl` requires `backend_egl` (`src/backend/mod.rs:88-89`);
  `backend::session` requires `backend_session` (`src/backend/mod.rs:92-93`);
  `backend::udev` requires `backend_udev` (`src/backend/mod.rs:94-95`).
- `backend::drm::compositor` and `backend::drm::output` require **both**
  `wayland_frontend` and `backend_gbm` (`src/backend/drm/mod.rs:73-74, 82-83`).

The lab Cargo cache did **not** contain sources for the optional packages
`drm`, `drm-ffi`, `gbm`, `libseat`, `pixman` or `glow` (the cache had 83 crate
directories; only `drm-fourcc-2.2.0` matched the DRM/GBM/libseat search).
`Cargo.lock` had 84 package entries and no exact package entries named `drm`,
`gbm` or `libseat` (only `drm-fourcc` and unrelated crates).

`lab/image-packages.lock` likewise contains no entries matching
`mesa`, `egl`, `gbm`, `libdrm`, `libseat`, `seatd`, `pixman`, `vulkan`,
`libinput` or `udev`; it does contain `wayland 1.26.0-1`,
`wayland-protocols 1.50-1`, `systemd 262.2-1` and `llvm` packages
(`lab/image-packages.lock:154-163` and adjacent). Therefore the current lab image
cannot establish an EGL/GBM/DRM/libseat build or runtime path by the declared
package manifest alone. No package or build attempt was made here.

Consequence for this audit: all DRM/GBM/EGL/libseat findings below are
**source-level only**. In particular `DrmDeviceNotifier` calls
`self.internal.receive_events()` (`src/backend/drm/device/mod.rs:544`), but the
implementation of `receive_events` is supplied through the `drm`-crate device
traits, whose source is not in the pinned Cargo cache with `backend_drm`
disabled; that implementation was not inspected.

## 2. Protocol/core seam (observed)

### 2.1 `wl_surface.commit` and `CompositorHandler::commit` ordering

Observed request path:

1. `wl_surface::Request::Commit` calls `PrivateSurfaceData::invoke_pre_commit_hooks`
   then `PrivateSurfaceData::commit` (`src/wayland/compositor/handlers.rs:267-280`).
2. `PrivateSurfaceData::commit` calls
   `my_data.public_data.cached_state.commit(Some(current_txid), dh)`
   (`src/wayland/compositor/tree.rs:281-287`). This invokes
   `SurfaceAttributes::commit`, which moves the pending buffer assignment,
   damage and frame callbacks into a cached state (`src/wayland/compositor/handlers.rs:111-124`;
   `src/wayland/compositor/cache.rs:102-118`).
3. For a non-synchronized surface, the resulting transaction is appended to the
   per-client `TransactionQueue`, ready transactions are taken, and each calls
   `transaction.apply(dh, state)` (`src/wayland/compositor/tree.rs:314-333`).
4. `Transaction::apply` does, for each surface:
   - `states.cached_state.apply_state(id, dh)` (merges the cached state into
     `current`; `src/wayland/compositor/transaction.rs:267-269`),
   - `PrivateSurfaceData::invoke_post_commit_hooks` (`:271`),
   - `state.commit(&surface)` (`:273-275`).

Therefore, when `CompositorHandler::commit(&surface)` runs, the surface's
`current()` state has already received the committed pending state. Pikes relies
on this: its `CompositorHandler::commit` calls `on_commit` (`src/session/wayland.rs:57-59`),
and `on_commit` reads `attrs.current().buffer` and `current.frame_callbacks`
(`src/session/mod.rs:775-783`).

Synchronized subsurface caveat: `PrivateSurfaceData::commit` takes a different
path when `is_effectively_sync(surface)` is true (`src/wayland/compositor/tree.rs:282-309`):
the transaction stays pending and is merged into a parent transaction; user
`commit` callbacks run later when the transaction is applied. `Cache::apply_state`
also applies all older cached states up to the requested transaction id to
preserve ordering (`src/wayland/compositor/cache.rs:120-129`).

### 2.2 `SurfaceAttributes`, `BufferAssignment`, release and cleanup

Observed types:

- `SurfaceData` holds role, non-buffered `UserDataMap`, and double-buffered
  `MultiCache` (`src/wayland/compositor/mod.rs:164-174`).
- `BufferAssignment` is exactly `Removed | NewBuffer(wl_buffer::WlBuffer)`
  (`src/wayland/compositor/mod.rs:176-183`).
- `SurfaceAttributes` fields include `buffer: Option<BufferAssignment>`,
  `buffer_delta`, `buffer_scale`, `buffer_transform`, opaque/input regions,
  `damage: Vec<Damage>`, and `frame_callbacks: Vec<wl_callback::WlCallback>`
  (`src/wayland/compositor/mod.rs:185-251`). The struct docs explicitly say
  `buffer`, `damage` and `frame_callbacks` should be reset by the consumer after
  processing because contents are aggregated (`:186-189`).

Observed release behavior:

- `SurfaceAttributes::merge_into` replaces `into.buffer` with the incoming
  buffer; if the previous value was a `NewBuffer` different from the incoming
  buffer, it calls `buffer.release()` (`src/wayland/compositor/handlers.rs:125-138`).
  This merge runs when cached state is applied to `current`
  (`src/wayland/compositor/cache.rs:127`) or merged into an existing cached
  transaction state (`:107-111`).
- Surface destruction releases both the current and pending `NewBuffer`
  (`src/wayland/compositor/tree.rs:149-155`).
- Smithay's renderer buffer helper wraps a `WlBuffer` in `InnerBuffer`; dropping
  the last clone calls `buffer.release()` and signals an explicit release
  syncobj if present (`src/backend/renderer/utils/wayland.rs:59-79`).

Correction/refinement to `docs/upstreams.md`: the `handlers.rs:136` release is a
`merge_into` release when a buffer assignment is replaced/applied, not a release
inside every `CompositorHandler::commit` invocation. Smithay otherwise leaves
buffer use/release decisions to the compositor's own state; `DrmCompositor`
keeps buffer references and only drops/releases them when frame state is dropped
or replaced (see §3.3/§3.7).

Pikes current behavior is independent of Smithay's automatic release: at commit
it copies the committed SHM contents, then explicitly calls `buffer.release()`
(`src/session/mod.rs:796-801`), matching D4 (`docs/decisions.md:77-107`).

### 2.3 SHM callback, `BufferData`, validation and SIGBUS

Observed public API and contract:

- `ShmState::new<D>(display, formats)` always adds mandatory `Argb8888` and
  `Xrgb8888` and creates the `wl_shm` global at version 2
  (`src/wayland/shm/mod.rs:142-160`). Pikes passes an empty format iterator:
  `ShmState::new::<SessionState>(&dh, [])` (`src/session/mod.rs:1255`).
- `BufferAccessError` is `NotManaged | BadMap | NotReadable | NotWritable`
  (`src/wayland/shm/mod.rs:189-212`). `BadMap` is documented as "invalid client
  buffer" and "the client has been killed as a result" (`:196-203`).
- `with_buffer_contents<F,T>(buffer, f) -> Result<T, BufferAccessError>` where
  `F: FnOnce(*const u8, usize, BufferData) -> T` is a **safe** public function
  (`src/wayland/shm/mod.rs:241-243`). Its docs state the pointer is valid only
  during the callback and the shared memory may be mutated by the client at any
  time; creating a reference or slice into it is undefined behavior if mutated
  (`:237-240`). On pool access failure it posts `wl_shm::Error::InvalidFd` and
  returns `BadMap` (`:249-255`). `with_buffer_contents_mut` has the same shape
  with `*mut u8` (`:279-295`).
- `BufferData` carries `offset`, `width`, `height`, `stride`, `format`
  (`src/wayland/shm/mod.rs:452-465`). The stored buffer metadata is in
  `ShmBufferUserData` (`:475-481`).
- `wl_shm_pool.create_buffer` validates nonnegative offset, positive dimensions,
  stride sufficient for width, `height <= i32::MAX / stride`, offset plus
  stride*height inside the pool, and format membership; failures post protocol
  errors (`src/wayland/shm/handlers.rs:119-188`). `create_pool` rejects
  `size <= 0` and mmap failure (`:68-89`); `resize` rejects shrink/mremap failure
  (`:190-206`).
- SHM pool uses a process-wide `SIGBUS` handler (`OnceLock<libc::sigaction>`) and
  a thread-local guard pointer around `with_data`/`with_data_mut`
  (`src/wayland/shm/pool.rs:44-46, 104-172, 296-342`). `InnerPool` is declared
  `Send` and `Sync` with safety comments (`:59-62`). `Pool::drop` sends the
  mapping to a dedicated "Shm dropping thread" (`:19-42, 197-200`).

Pikes' `create_snapshot` calls `with_buffer_contents` and performs checked bounds
plus volatile byte reads before copying into a sealed memfd; it never creates a
slice/reference into client memory (`src/session/mod.rs:872-958`, especially
`873-951`). This is consistent with the observed callback safety comment.

### 2.4 XDG shell `SeatHandler` requirement

Observed bounds:

- `XdgShellState::new<D>` itself only requires
  `D: GlobalDispatch<XdgWmBase, ()> + 'static` (`src/wayland/shell/xdg/mod.rs:1229-1232`);
  it creates the `xdg_wm_base` global at version 6 (`:1252`).
- The popup `Dispatch<XdgPopup, ...>` implementation requires
  `D: XdgShellHandler + SeatHandler` (`src/wayland/shell/xdg/handlers/surface/popup.rs:18-24`).
- The toplevel `Dispatch<XdgToplevel, ...>` implementation requires only
  `D: Dispatch<XdgToplevel,...> + Dispatch<XdgSurface,...> + XdgShellHandler`
  (no `SeatHandler` bound) (`src/wayland/shell/xdg/handlers/surface/toplevel.rs:22-27`).
- The `Dispatch<XdgSurface, ...>` implementation requires dispatch for both
  `XdgToplevel` and `XdgPopup` plus `XdgShellHandler` (`src/wayland/shell/xdg/handlers/surface.rs:48-55`).
- `XdgShellHandler` requires `new_toplevel`, `new_popup`, and `grab`, among its
  methods (`src/wayland/shell/xdg/mod.rs:1091-1141`).
- The doc example implements `SeatHandler` with keyboard/pointer/touch focus
  types and calls `delegate_xdg_shell!(State)`
  (`src/wayland/shell/xdg/mod.rs:78-97`). The delegate macro delegates
  `XdgPopup` dispatch to `XdgShellState` (`:2161-2182`), which is the point where
  the `SeatHandler` bound becomes unavoidable for full popup support.

Correction to `docs/upstreams.md`: constructing `XdgShellState` does **not**
itself require `SeatHandler`; however wiring the full Smithay xdg-shell global
(toplevel plus popup dispatch, which the documented setup and delegate macro do)
requires a state implementing `SeatHandler` (and the client compositor state plus
the other dispatch bounds). Pikes' minimal direct `xdg_wm_base` v1 subset avoids
this dependency, as stated in `docs/decisions.md` D2 (`docs/decisions.md:31-51)
and `src/session/wayland.rs:1-27`.

### 2.5 Summary against `docs/upstreams.md` §2

| Upstream note | Result of direct inspection |
|---|---|
| Commit callback ordering | **Confirmed**, with the nuance that synchronized subsurface transactions apply later (`transaction.rs:261-276`, `tree.rs:281-334`). |
| `BufferAssignment` / `SurfaceAttributes` locations and semantics | **Confirmed** (`compositor/mod.rs:176-251`). |
| "Smithay releases a replaced buffer on surface state commit (handlers.rs:136)" | **Confirmed line exists, wording refined**: it is `merge_into` replacement of a stored buffer, plus destroy cleanup (`handlers.rs:125-138`, `tree.rs:149-155`) and renderer `Buffer` drop (`renderer/utils/wayland.rs:68-78`). |
| SHM callback contract and SIGBUS handling | **Confirmed** (`shm/mod.rs:188-256`, `shm/pool.rs:44-46, 104-172, 296-342`). Also observed the pool drop thread (`shm/pool.rs:19-42`). |
| SHM pool/buffer validation and format advertisement | **Confirmed** (`shm/handlers.rs:68-206`, `shm/mod.rs:142-160`). |
| XDG shell needs a seat | **Partially confirmed / corrected**: `XdgShellState::new` does not, but full popup dispatch (`Dispatch<XdgPopup>`) requires `D: SeatHandler` (`xdg/handlers/surface/popup.rs:18-24`), and therefore the documented full setup does. |
| DRM composer seam is generic over `Allocator`/`ExportFramebuffer` and untested across processes | **Confirmed for API shape**; deeper constraints are documented in §3-§5. |

## 3. DRM composer seam (observed)

### 3.1 Module availability and intended stack

The DRM compositor is only compiled and exported when `backend_drm` and
`backend_gbm` are enabled, and the compositor module additionally requires
`wayland_frontend` (`src/backend/drm/mod.rs:73-84`). `DrmOutputManager` and
`DrmOutput` live in `backend/drm/output.rs`, also gated by
`all(feature = "wayland_frontend", feature = "backend_gbm")`
(`src/backend/drm/mod.rs:82-83`).

`DrmCompositor::new` takes a `DrmSurface`, a GBM-backed allocator/exporter
stack, and an optional `GbmDevice<G>` for the cursor plane
(`src/backend/drm/compositor/mod.rs:1097-1127`). The module documentation says
the compositor walks elements front-to-back, tries to assign elements to DRM
overlay/primary/cursor planes, and uses the provided `Renderer` for the
primary-plane fallback (`:1-15`). It explicitly states that direct scan-out
requires an element `UnderlyingStorage` that can be exported as a DRM framebuffer
and that "Currently this is limited to wayland buffers" (`:17-24`).

### 3.2 `DrmCompositor` generic parameters, bounds and key public methods

The public struct is:

```rust
pub struct DrmCompositor<A, F, U, G>
where
    A: Allocator,
    F: ExportFramebuffer<A::Buffer>,
    <F as ExportFramebuffer<A::Buffer>>::Framebuffer: Debug + 'static,
    G: AsFd + 'static,
```

Observed at `src/backend/drm/compositor/mod.rs:1046-1051`.

`DrmCompositor` fields include:

- `surface: Arc<DrmSurface>` (`:1054`), planes, damage tracker, primary-plane
  element id/damage bag, `supports_fencing`, `reset_pending`, optional
  `signaled_fence: Option<Arc<OwnedFd>>` (`:1053-1064`);
- `framebuffer_exporter: F` (`:1065`);
- `current_frame: CompositorFrameState<A,F>`, `pending_frame:
  Option<PendingFrame<A,F,U>>`, `queued_frame: Option<QueuedFrame<A,F,U>>`,
  `next_frame: Option<PreparedFrame<A,F>>` (`:1067-1070`);
- `swapchain: Swapchain<A>` (`:1072`);
- cursor allocator/exporter state, optional pixman renderer under
  `renderer_pixman` (`:1074-1075, 843-851`);
- element-state caches keyed by `Id` and opaque-region scratch buffers
  (`:1077-1080`).

The main impl block adds these bounds (`:1086-1095`):

```rust
A: Allocator,
A::Error: Error + Send + Sync,
A::Buffer: AsDmabuf,
<A::Buffer as AsDmabuf>::Error: Error + Send + Sync + Debug,
F: ExportFramebuffer<A::Buffer>,
F::Framebuffer: Debug + 'static,
F::Error: Error + Send + Sync,
G: AsFd + Clone,
```

`FrameError` (`src/backend/drm/compositor/mod.rs:4328-4366`) and aliases
(`:828-841`) are:

```rust
pub enum FrameError<A, B, F> { ... }
type FrameErrorType<A, F> = FrameError<A::Error, <A::Buffer as AsDmabuf>::Error, F::Error>;
pub(crate) type FrameResult<T, A, F> = Result<T, FrameErrorType<A, F>>;
pub(crate) type RenderFrameErrorType<A, F, R> = RenderFrameError<...>;
```

`RenderFrameError` is public (`:4370-4382`). `RenderFrameResult` is public in
`backend/drm/compositor/frame_result.rs:40-56` and includes `is_empty`, `states`,
`primary_element`, `overlay_elements`, `cursor_element`; `needs_sync()` is at
`:58-67`.

Key public methods observed:

| Method | Signature / behavior location |
|---|---|
| `new` | `pub fn new(output_mode_source, surface, planes, allocator, framebuffer_exporter, color_formats, renderer_formats, cursor_size, gbm) -> FrameResult<Self, A, F>` (`compositor/mod.rs:1117-1127`) |
| `with_format` | Same inputs with fixed `code`/`modifiers` (`:1302-1312`) |
| `render_frame` | `pub fn render_frame<'a, R, E>(&mut self, renderer: &mut R, elements: &'a [E], clear_color, frame_flags) -> Result<RenderFrameResult<'a, A::Buffer, F::Framebuffer, E>, RenderFrameErrorType<A,F,R>>` with `E: RenderElement<R>`, `R: Renderer + Bind<Dmabuf>`, `R::TextureId: Texture + 'static` (`:1684-1695`) |
| `queue_frame` | `pub fn queue_frame(&mut self, user_data: U) -> FrameResult<(), A, F>`; docs say must be followed by `frame_submitted` on vblank (`:2416-2433`) |
| `commit_frame` | `pub fn commit_frame(&mut self) -> FrameResult<(), A, F>`; docs say does **not** generate vblank and must not be followed by `frame_submitted` (`:2466-2479`) |
| `reset_state` | `pub fn reset_state(&mut self) -> Result<(), DrmError>`; resets surface state and forces full redraw (`:2514-2527`) |
| `frame_submitted` | `pub fn frame_submitted(&mut self) -> FrameResult<Option<U>, A, F>`; call after matching vblank (`:2598-2614`) |
| `reset_buffers` / `reset_buffer_ages` | `:2617-2627` |
| `crtc`, `plane`, connectors, modes, VRR, debug flags, `surface`, `format`, `modifiers`, `set_format`, `set_output_mode_source` | `:2630-2798` |
| `clear` | Disables planes/pending frames, sets DPMS off (`:4062-4078`) |

Note: `FrameResult`/`RenderFrameErrorType` aliases are crate-private, but expand
to public error enums; callers see the `Result<..., FrameError<...>>` form. No
alias-based API break is implied.

`DrmCompositor` construction probes the color format by creating a swapchain,
acquiring a buffer, exporting it as a dmabuf, exporting a DRM framebuffer, and
running `test_state` (`:1457-1584`). It also creates a signaled syncobj/fence when
possible (`:1128-1144`) and determines `supports_fencing` from
`surface.is_legacy()`, `DriverCapability::SyncObj`, primary-plane `IN_FENCE_FD`,
and an NVIDIA driver version workaround (`:1192-1204`).

### 3.3 Frame/plane lifecycle and completion evidence

Observed state machine:

- `render_frame`:
  - rejects inactive surface with `DrmError::DeviceInactive` (`:1696-1702`);
  - drops any previous `next_frame` (`:1704-1706`);
  - computes whether partial update is allowed (`:1708-1712`);
  - **always** acquires a slot from the primary swapchain, even if direct
    scan-out may be selected later (`:1728-1736`), exports the slot dmabuf
    (`:1739`), and exports/caches a DRM framebuffer through
    `framebuffer_exporter.add_framebuffer(..., ExportBuffer::Allocator(&primary_plane_buffer), ...)`
    (`:1741-1766`);
  - builds an empty `FrameState` with skip flags based on previous planes
    (`:1776-1805`), claims the primary plane (`:1807-1841`), walks elements,
    clamps visibility/opaque regions, tries `try_assign_element` for direct
    scan-out (`:1846-2060`), and on failure puts the element in
    `primary_plane_elements` for renderer compositing (`:2047-2058`);
  - runs a complete atomic test for the assembled state; if it fails, it
    begins clearing failed plane assignments (`:2077-2110`);
  - returns `RenderFrameResult` and stores `PreparedFrame` in `self.next_frame`
    only when non-empty (`:2388-2413`).

- `queue_frame(user_data)`:
  - rejects inactive surface and empty frame (`:2433-2441`);
  - marks the primary swapchain slot submitted if not skipped (`:2443-2453`);
  - stores `QueuedFrame { prepared_frame, user_data }` (`:2456-2459`);
  - if no pending frame exists, calls `submit()` immediately (`:2460-2462`).
  - `submit()` chooses `commit(...)` if `surface.commit_pending()` else
    `page_flip(...)` with `event=true`; those call `FrameState::commit` /
    `FrameState::page_flip` (`:2529-2548`, `:730-757`), which call the
    `DrmSurface` atomic APIs with `PAGE_FLIP_EVENT` (`src/backend/drm/surface/atomic.rs:737-852, 856-913`).
  - `handle_flip` stores `pending_frame` only after a successful flip result
    (`compositor/mod.rs:2550-2566`). A failed flip can mark the primary-plane
    element as failed for the next render (`:2567-2591`).

- `commit_frame`:
  - calls `prepared_frame.frame.commit(&surface, ..., event=false)` and
    `handle_flip(..., None, flip)` (`:2479-2512`); because user data is `None`,
    it does not produce a matching `pending_frame` for vblank completion
    (`:2562-2565`) and its docs say not to call `frame_submitted` (`:2477-2478`).

- `frame_submitted`:
  - takes `pending_frame`, swaps it with `current_frame`, submits any queued
    frame, and returns `Some(user_data)` (`:2598-2614`). Its docs require it
    after the vblank event for the matching surface; otherwise the swapchain
    eventually runs out of buffers (`:2598-2602`).

- Vblank event source:
  - `DrmDevice::new` returns `(DrmDevice, DrmDeviceNotifier)` (`src/backend/drm/device/mod.rs:185-237`).
  - `DrmDeviceNotifier` implements `calloop::EventSource`; `process_events`
    calls `internal.receive_events()` and for each `drm::Event::PageFlip`
    invokes the callback with `DrmEvent::VBlank(event.crtc)` and
    `EventMetadata { time, sequence }` (`:528-578`). `DrmEvent` and
    `EventMetadata` are public (`:493-518`).
  - The notifier registers the DRM device fd with calloop and comments that the
    fd cannot be closed without removing the notifier from the event loop
    (`:580-591`).

- Sync/fence handling:
  - `PlaneConfig` has `fb: framebuffer::Handle` and `fence: Option<BorrowedFd>`
    (`src/backend/drm/surface/mod.rs:130-158`).
  - `FrameState::build_planes` attempts to export a native fence from the
    plane's `SyncPoint` when `supports_fencing` and no fence is already present
    (`src/backend/drm/compositor/mod.rs:760-822`, especially `:768-775`).
  - `ScanoutBuffer::acquire_point` only returns a sync point for
    `ScanoutBuffer::Wayland` when an explicit acquire point exists; otherwise it
    returns `None` (`:224-237`).
  - `FrameState::test_state` / `test_state_complete` use atomic `TEST_ONLY`
    commits (`src/backend/drm/surface/atomic.rs:793-799`; `compositor/mod.rs:661-727`).
  - `RenderFrameResult::needs_sync()` is true when the primary element is a
    swapchain element and fencing is unsupported or its `SyncPoint` is not
    exportable (`frame_result.rs:58-67`). The caller is responsible for waiting
    on that sync point before reusing/continuing (`compositor/mod.rs:2424-2425`).

- Error classification:
  - `FrameError` distinguishes `PrimaryPlaneClaimFailed`, `NoSupportedPlaneFormat`,
    `NoSupportedRendererFormat`, `NoFreeSlotsError` ("swapchain exhausted, need
    `frame_submitted`"), `DrmError`, `Allocator`, `AsDmabufError`,
    `FramebufferExport`, `NoFramebuffer`, and `EmptyFrame`
    (`compositor/mod.rs:4326-4366`).
  - `From<FrameError> for SwapBuffersError` maps temporary failures
    (`NoFreeSlotsError`, `EmptyFrame`) vs context-lost errors
    (`:4399-4420`).

### 3.4 What per-frame data is needed; Wayland coupling vs custom elements

`DrmCompositor::render_frame` needs:

- a `&mut R` renderer with `Renderer + Bind<Dmabuf>` and `TextureId: Texture +
  'static` (`compositor/mod.rs:1684-1695`);
- a slice of `E: RenderElement<R>` in front-to-back order (`:1680, 1993-2060`);
- clear color and `FrameFlags` (`:1688-1689`);
- internally, a worker-owned `Allocator` buffer from `Swapchain<A>` (primary
  plane) and a `F: ExportFramebuffer<A::Buffer>` able to turn allocator buffers
  into DRM framebuffers (`:1732-1766`, `:1498-1531`);
- output mode/scale/transform from `OutputModeSource` (`:1713-1726`).

Are render elements tied to Wayland types? **No at the trait level.** Observed:

- `Element` requires only `id() -> &Id`, `current_commit() -> CommitCounter`,
  `src()`, `geometry(scale)`, plus default `location`, `transform`,
  `damage_since`, `opaque_regions`, `alpha`, `kind` (`src/backend/renderer/element/mod.rs:342-381`).
- `RenderElement<R: Renderer>: Element` requires `draw(&self, frame:
  &mut R::Frame<'_, '_>, src, dst, damage, opaque_regions)` and optional
  `underlying_storage(&self, renderer: &mut R) -> Option<UnderlyingStorage<'_>>`
  (`:383-401`).
- `Id` has `pub fn from_wayland_resource<R: Resource>(&R)` and a public
  `pub fn new()` for external identities (`:74-90`). `Id::new()` is deliberately
  not tied to a Wayland `WlSurface`.
- `UnderlyingStorage` is only:
  `Wayland(&renderer::utils::Buffer)` or `Memory(&MemoryBuffer)`
  (`:101-109`). `renderer::utils::Buffer` wraps a `WlBuffer` and releases it on
  Drop (`src/backend/renderer/utils/wayland.rs:59-85`).
- `RenderElementStates` maps `Id` to `RenderElementState` with
  `Rendering { reason }`, `ZeroCopy`, or `Skipped` and visible area
  (`element/mod.rs:121-147, 301-323`). This is a render-time assignment state,
  not a vblank/scanout completion proof.

So a downstream worker can define a custom element carrying authority-owned
`SurfaceKey`/`SnapshotId`/generation/epoch identifiers and a renderer texture,
with a stable `Id::new()`, and implement `Element + RenderElement<GlesRenderer>`.
It does not need a `WlSurface` to be composited by `DrmCompositor`.

**Direct scan-out is where the public API is Wayland-coupled.** Observed paths:

- `Element::underlying_storage` can only return `Wayland(&Buffer)` or
  `Memory(&MemoryBuffer)` (`element/mod.rs:103-109`).
- `DrmCompositor::element_config` calls
  `element.underlying_storage(renderer)`, then
  `ExportBuffer::from_underlying_storage(&underlying_storage)`
  (`compositor/mod.rs:3464-3473`).
- `ExportBuffer::from_underlying_storage` returns `Some(Wayland(buffer))` only
  for `UnderlyingStorage::Wayland`, and `None` for `Memory`
  (`src/backend/drm/exporter/mod.rs:31-40`).
- `ElementFramebufferCacheBuffer::from_underlying_storage` likewise accepts only
  `UnderlyingStorage::Wayland` and returns `None` for `Memory`
  (`compositor/mod.rs:334-347`).
- `ScanoutBuffer::from_underlying_storage` accepts only `Wayland` and returns
  `None` for `Memory` (`:240-248`).
- `ScanoutBuffer` itself has variants `Wayland(utils::Buffer)`,
  `Swapchain(Arc<Slot<B>>)`, `Cursor(Arc<GbmBuffer>)` (`:208-212`).
- `ExportBuffer<'a, B: Buffer>` has only `Wayland(&WlBuffer)` (under
  `wayland_frontend`) and `Allocator(&B)` (`src/backend/drm/exporter/mod.rs:21-29`).

Therefore an authority-owned dmabuf/memfd carried by a custom element **cannot be
selected for DRM direct scan-out** through the 0.7.1 public `Element` /
`UnderlyingStorage` / `ExportBuffer` seam. It can still be imported by the
renderer and composited onto the worker-owned primary-plane swapchain, which is a
GPU draw but not zero-copy scan-out. The only public direct-scan-out routes are
(a) an element that exposes a `WlBuffer` via `UnderlyingStorage::Wayland`, or
(b) the worker's own allocator swapchain buffer (`ExportBuffer::Allocator`).

Built-in surface elements are indeed Wayland-coupled:
`WaylandSurfaceRenderElement::from_surface` takes a `&WlSurface` and `SurfaceData`,
derives its `Id` from the Wayland resource, imports the surface buffer, and holds
the `WlBuffer` (`src/backend/renderer/element/surface.rs:191-260`). Its
`underlying_storage` returns `Wayland(&self.buffer)` (`:371-378`). That is
optional, not mandatory, for a custom element.

### 3.5 `Send`/thread/process constraints (only explicit evidence)

Explicit source evidence found:

| Type | Evidence | Interpretation |
|---|---|---|
| `DrmCompositor<GbmAllocator<DrmDeviceFd>, GbmFramebufferExporter<DrmDeviceFd>, (), DrmDeviceFd>` | Upstream unit test `drm_compositor_is_send` asserts `is_send::<DrmCompositor<...>>()` (`src/backend/drm/compositor/mod.rs:4432-4444`). No generic `unsafe impl Send` for `DrmCompositor` was found in the source grep. | That concrete instantiation is `Send`; generic/custom allocator/exporter send-ness was not compiled here. |
| `AtomicDrmSurface`, `LegacyDrmSurface` | Unit tests assert `Send` (`src/backend/drm/surface/atomic.rs:1089-1094`; `legacy.rs:509-514`). | Surface types are sendable in the tested concrete forms. |
| `GlesRenderer` | Contains `_not_send: PhantomData<*mut ()>` (`src/backend/renderer/gles/mod.rs:313-314`). | Explicitly `!Send` and `!Sync`; it must remain on/owned by the thread/render worker context that owns its EGL/GL state. |
| `GlesFrame` | Borrows `&'frame mut GlesRenderer` and `&'frame mut GlesTarget` (`gles/mod.rs:328-338`). | Not independent of the renderer; inherently frame/thread-local. |
| `EGLContext` | `unsafe impl Send for EGLContext {}` with comment that it can be sent only when not current; making it current must uphold thread safety and it must be unbound before sending (`src/backend/egl/context.rs:79-84`). | Conditionally sendable context handle, not `Sync`. `GlesRenderer` still opts out of `Send`. |
| `EGLSurface` | `unsafe impl Send for EGLSurface {}` with comment EGLConfig/other fields are thread-safe (`src/backend/egl/surface.rs:42-44`). | Sendable surface handle; no `Sync` impl observed. |
| `EGLDisplayHandle` / weak | `unsafe impl Send` and `Sync` for both (`src/backend/egl/display.rs:56-66`). | Arc-backed display handle is explicitly Send+Sync. |
| `EGLBufferReader` | `unsafe impl Send` under `wayland_frontend` + `use_system_lib` (`display.rs:1029-1030`). | Not compiled in Pikes' current feature set. |
| `GlesTexture` / `GlesTextureInternal` | `unsafe impl Send`/`Sync` for internal (`src/backend/renderer/gles/texture.rs:135-136`); texture is `Arc`-backed (`:10-11`). | Texture handles can be shared; renderer itself cannot be moved. |
| `GlesRenderbuffer` | Wraps `Rc<GlesRenderbufferInternal>` (`gles/mod.rs:98`). | Obviously `!Send`/`!Sync` by contained `Rc`. |
| `DrmDevice` | Contains `Arc<DrmDeviceInternal>`, plane claims, weak surfaces (`src/backend/drm/device/mod.rs:112-120`); no explicit `unsafe impl Send/Sync` or send test found in the DRM device source. | Not proven sendable by this audit; compile-time assertion needed before cross-thread use assumptions. |
| `DrmDeviceFd` | `Arc<InternalDrmDeviceFd>`, `DeviceFd` is `Arc<OwnedFd>` (`src/backend/drm/device/fd.rs:41-43`; `src/utils/fd.rs:9-11`). `DrmDeviceFd::new` comment warns never to create multiple `DrmDeviceFd`s from the same `DeviceFd`; clone instead, or master lock may fail/release early (`fd.rs:58-67`). | Ref-counted descriptor handle; cloning is the intended sharing mechanism. Moving raw fds across processes creates a separate wrapper and is governed by this warning, not a handoff protocol. |
| `LibSeatSession` / `LibSeatSessionNotifier` | `LibSeatSession` contains `Weak<LibSeatSessionImpl>`; notifier contains `Rc<LibSeatSessionImpl>`; impl contains `RefCell<Seat>` and `RefCell<HashMap<RawFd, libseat::Device>>` (`src/backend/session/libseat.rs:30-58`). No `unsafe impl Send/Sync` found in that file. | `Rc`/`Weak`/`RefCell` make these event-loop/process-local; not cross-thread safe. `libseat::Seat` source is not in the pinned cache. |
| `Renderer`/`Frame`/`Bind` traits | Traits have no `Send`/`Sync` supertraits (`src/backend/renderer/mod.rs:215-229, 269-359, 371-435`). `DrmOutputManager` methods add `R::Error: Send + Sync + 'static` (`src/backend/drm/output.rs:602-618` etc.) but do not require the renderer itself to be `Send`. | Thread/process ownership is left to the caller; `GlesRenderer` explicitly forbids movement. |

`DrmOutputManager` stores compositors behind
`Arc<RwLock<HashMap<crtc::Handle, Mutex<DrmCompositor<A,F,U,G>>>>>`
(`src/backend/drm/output.rs:35`) and holds `DrmDevice` (`:53`). It is designed
for synchronized multi-output access within one process; no cross-process
coordination is present.

### 3.6 Exporter and allocator ownership

Exporter trait and built-ins:

```rust
pub trait ExportFramebuffer<B: Buffer>
where B: Buffer
{
    type Framebuffer: Framebuffer;
    type Error: std::error::Error;
    fn add_framebuffer(
        &self,
        drm: &DrmDeviceFd,
        buffer: ExportBuffer<'_, B>,
        use_opaque: bool,
    ) -> Result<Option<Self::Framebuffer>, Self::Error>;
    fn can_add_framebuffer(&self, buffer: &ExportBuffer<'_, B>) -> bool;
}
```

Observed at `src/backend/drm/exporter/mod.rs:43-64`; blanket impls for
`Arc<Mutex<F>>` and `Rc<RefCell<F>>` at `:66-114`. `Framebuffer` itself is
`AsRef<framebuffer::Handle> + fn format()` (`src/backend/drm/mod.rs:120-124`).

`GbmFramebufferExporter<A: AsFd + 'static>` holds a `gbm::Device<A>`, an
optional `drm_node`, and an optional `import_node` (`src/backend/drm/exporter/gbm.rs:32-55`).
Its `add_framebuffer`:

- for `ExportBuffer::Wayland(wl_buffer)`, calls
  `framebuffer_from_wayland_buffer(drm, &self.gbm, wl_buffer, use_opaque)`
  (`:68-72`);
- for `ExportBuffer::Allocator(buffer)`, either imports as a foreign dmabuf if
  nodes differ/missing or converts the BO directly to a framebuffer
  (`:73-86`).

`can_add_framebuffer` for a Wayland buffer checks
`wayland::dmabuf::get_dmabuf(buffer)` and node equality (or, under
`backend_egl + use_system_lib`, accepts `BufferType::Dma`/`Egl` paths)
(`src/backend/drm/exporter/gbm.rs:91-125`); allocator buffers are always
accepted (`:115`).

`DrmDeviceFd` also implements `ExportFramebuffer<DumbBuffer>` in
`src/backend/drm/exporter/dumb.rs:26-53`: Wayland buffers are
`Error::Unsupported`, allocator `DumbBuffer`s go through
`framebuffer_from_dumb_buffer`. `GbmFramebuffer` and `DumbFramebuffer` destroy
their DRM framebuffer handle on Drop (`src/backend/drm/gbm.rs:39-46`;
`src/backend/drm/dumb.rs:34-40`).

What is exported vs client import:

- `ExportFramebuffer` exports a buffer as a **DRM scanout framebuffer**
  (`framebuffer::Handle` associated with a `DrmDeviceFd` and plane). It is not
  the client DMA-BUF import protocol.
- Client DMA-BUF import/renderer import is separate:
  `ImportDma::import_dmabuf(&mut self, dmabuf: &Dmabuf, damage:
  Option<&[Rectangle<i32, BufferCoord>]>)` (`src/backend/renderer/mod.rs:615-643`);
  `ImportMem::import_memory` (`:484-532`);
  `ImportDmaWl::import_dma_buffer` (`:589-613`); `ImportMemWl::import_shm_buffer`
  (`:450-481`). `Dmabuf::builder(...) -> DmabufBuilder`,
  `add_plane(fd, idx, offset, stride)`, `set_node`, `build()` are public
  (`src/backend/allocator/dmabuf.rs:152-227`), and `Dmabuf` implements `Buffer`
  and `AsDmabuf` (`:137-150, 466-481`).

Can a small custom exporter wrap an authority-owned buffer? Observed API shape:

- A custom `ExportFramebuffer<B>` can be implemented for any worker-defined
  `B: Buffer`, and receives `&DrmDeviceFd` plus `ExportBuffer::Allocator(&B)`.
  So if the worker's `Allocator::Buffer` type itself wraps/imports an
  authority-owned dmabuf (implementing `Buffer + AsDmabuf`), a custom exporter
  could create a DRM framebuffer for it.
- However `DrmCompositor` uses `A` in its own `Swapchain<A>` and calls
  `allocator.create_buffer(width, height, fourcc, modifiers)` during
  construction/format testing (`compositor/mod.rs:1498-1509`) and on every
  `render_frame` acquire (`:1732-1736`). An `Allocator` trait:
  `type Buffer: Buffer; type Error: Error; fn create_buffer(&mut self, width,
  height, fourcc, modifiers) -> Result<Self::Buffer, Self::Error>`
  (`src/backend/allocator/mod.rs:43-73`). `Swapchain` owns `allocator: A` and
  four `Arc<InternalSlot<A::Buffer>>` slots (`src/backend/allocator/swapchain.rs:46-56, 69-82`),
  acquires slots with `acquired` atomics (`:160-187`), and releases the
  acquired flag on `Slot::drop` (`:128-132`). `Swapchain::submitted` updates
  buffer age (`:189-222`).
- Therefore a worker custom `Allocator` would have to vend authority-owned
  buffers from `create_buffer` and likely cannot render into them (if they are
  immutable snapshots); it also has no standard API to receive a fresh
  per-frame descriptor. This is not a workable public contract without a custom
  shim, and it is untested. **This is the main public API gap for direct scan-out
  of an authority-owned resource.**
- Alternatively `Frame` rendering via `GlesRenderer` can import authority
  dmabuf/memory and composite into a normal worker-owned `GbmAllocator` /
  `DumbAllocator` swapchain buffer. `GbmAllocator` holds `GbmDevice<A>` and
  creates `GbmBuffer` (`src/backend/allocator/gbm.rs:145-150, 236-251`;
  `GbmBuffer` implements `AsDmabuf` at `:275`). `DumbAllocator` holds
  `DrmDeviceFd` and creates `DumbBuffer` (`src/backend/allocator/dumb.rs:32-72`;
  `DumbBuffer` implements `AsDmabuf` at `:104`). In this path the swapchain
  allocation is unequivocally worker-owned; the authority owns only the imported
  source resource.

### 3.7 Proving scanout and tracking outstanding buffer use

Observed evidence chain available in public APIs:

1. `queue_frame(U)` or `commit_frame()` submits a prepared frame to the DRM
   surface; `queue_frame` passes `event=true`, causing the atomic surface to set
   `AtomicCommitFlags::PAGE_FLIP_EVENT` (`compositor/mod.rs:2529-2548`;
   `surface/atomic.rs:813-829, 884-892`).
2. The DRM device fd is registered by `DrmDeviceNotifier` with calloop; its
   event source decodes `drm::Event::PageFlip` into `DrmEvent::VBlank(crtc)`
   with event metadata (`device/mod.rs:493-578`). `DrmEvent::Error` is also
   surfaced (`:566-574`).
3. The caller must match the vblank crtc to the correct `DrmCompositor` /
   `DrmOutput` and call `frame_submitted()`. That returns the `U` attached to
   `queue_frame` only after a matching pending frame exists
   (`compositor/mod.rs:2598-2614`), and advances `current_frame` to the pending
   frame. Until then the pending frame and its `ScanoutBuffer`/`DrmScanoutBuffer`
   references remain retained; the module explicitly notes the swapchain will
   eventually exhaust without `frame_submitted` (`:2427-2429`, `:4342-4344`).
4. `RenderFrameResult::states` is **only** the render-time element assignment
   state (`ZeroCopy`, `Rendering`, `Skipped`, visible area), not proof of actual
   physical scanout (`element/mod.rs:121-147, 301-323`). Similarly
   `RenderElementState::ZeroCopy` means selected for a plane at render/test time
   (`compositor/mod.rs:2028-2046`), before the flip completes.
5. Explicit sync: `PlaneConfig::fence` and `SyncPoint::export()` allow an
   acquire fence fd to be supplied to the atomic request (`surface/mod.rs:157`;
   `compositor/mod.rs:768-775`). The compositor's own `needs_sync()` tells the
   caller whether KMS submission could not be synchronized via available APIs
   (`frame_result.rs:58-67`). `DrmEvent` has no fence-fd field; completion is
   delivered as vblank event/metadata.

How outstanding use can be tracked: the generic `U` parameter is the only
compositor-provided per-frame user token returned by `frame_submitted`
(`compositor/mod.rs:2431, 2604-2614`). A worker can put epoch/sequence/resource
identifiers and a fence/sync token in `U`, and only report completion to the
authority after receiving `DrmEvent::VBlank` for the matching crtc and calling
`frame_submitted()`. `DrmCompositor` itself also retains the buffer/framebuffer
references in `current_frame`/`pending_frame`/`next_frame` and element caches
(`:1067-1070, 334-347, 942-1001`), and `render_frame` comments that storing an
empty frame could keep a reference to Wayland buffers that otherwise would be
released on `frame_submitted` (`:2406-2408`). Smithay does not define a
cross-process reference/resource lifecycle; that remains Pikes' authority/core
responsibility. In particular, Smithay cannot by itself tell the authority that
a buffer is safe to reclaim or client-overwrite across a worker replacement.

### 3.8 Public API gaps found in the DRM seam

Observed gaps relevant to an authority-owned accelerated resource:

1. `UnderlyingStorage` has no allocator/dmabuf/authority-resource variant; only
   `Wayland(&Buffer)` and `Memory(&MemoryBuffer)` (`element/mod.rs:101-109`).
2. `DrmCompositor` rejects `Memory` for direct scan-out in three separate
   helpers (`compositor/mod.rs:334-347, 240-248`; `exporter/mod.rs:31-40`).
3. `ExportBuffer` only accepts `Wayland(&WlBuffer)` or `Allocator(&B)`
   (`exporter/mod.rs:21-29`), and `ExportFramebuffer` is only invoked by the
   compositor for allocator swapchain buffers or Wayland-backed elements.
4. `DrmCompositor` always takes a primary swapchain slot per `render_frame`
   (`compositor/mod.rs:1728-1736`), coupling the primary plane to an allocator
   the worker supplies.
5. There is no completion event/fence-fd return in `DrmEvent`; vblank is
   exposed as `VBlank(crtc)` plus metadata (`device/mod.rs:495-518, 544-557`),
   and the caller must call `frame_submitted` itself.
6. `DrmCompositor` and `DrmSurface` have no process handoff/restore protocol;
   `DrmOutputManager` is in-process shared state (`output.rs:35, 46-60`).

## 4. Device/seat ownership seam (observed)

### 4.1 DRM device, master lock and surface ownership

- `DrmDevice` holds `internal: Arc<DrmDeviceInternal>` plus plane/resource state
  and weak surface handles (`src/backend/drm/device/mod.rs:110-120`).
  `DrmDeviceInternal` is either `Atomic(AtomicDrmDevice)` or
  `Legacy(LegacyDrmDevice)` (`:134-139`), chosen by atomic client capability
  unless `SMITHAY_USE_LEGACY` is set (`:240-263`).
- `DrmDevice::new(fd: DrmDeviceFd, disable_connectors: bool) ->
  Result<(Self, DrmDeviceNotifier), Error>` consumes the fd wrapper and returns
  the notifier sharing the same `Arc<DrmDeviceInternal>` (`:185-237, 522-526`).
- `DrmDeviceFd` is a ref-counted wrapper around `InternalDrmDeviceFd`, which
  holds `DeviceFd` and `privileged: bool` (`src/backend/drm/device/fd.rs:10-14,
  41-43`). `DrmDeviceFd::new(fd: DeviceFd)` tries `acquire_master_lock`; on
  success sets `privileged = true`, otherwise warns "Unable to become drm master,
  assuming unprivileged mode" (`:58-84`). Its `Drop` (inside
  `InternalDrmDeviceFd`) calls `release_master_lock` when privileged and logs
  "Dropping device" (`:22-31`).
- `DrmSurface` stores `internal: Arc<DrmSurfaceInternal>` (`src/backend/drm/surface/mod.rs:24-35`);
  `AtomicDrmSurface` and `LegacyDrmSurface` each store
  `fd: Arc<DrmDeviceInternal>` (`surface/atomic.rs:165-171`; `legacy.rs:83-96`).
  `DrmCompositor` stores `surface: Arc<DrmSurface>` (`compositor/mod.rs:1054`).
  Thus the last drop among device/surface/compositor clones drops the internal
  `DrmDeviceFd` and its master-lock/DeviceFd references.
- `DrmDevice::pause()` sets active false, prunes dead surfaces, and if
  privileged calls `release_master_lock()` with an error log on failure
  (`device/mod.rs:413-426`). `activate()` tries `acquire_master_lock()` if
  privileged, sets active, and optionally resets state (`:428-446`).
  `is_active` queries the shared atomic (`:448-454`). `reset_state` resets
  device/surfaces (`:456-483`).
- `DrmOutputManager` owns `device: DrmDevice` (`output.rs:46-60`), forwards
  `pause` (`:114-118`), and `activate` calls `device.activate` then
  `reset_state` on every compositor (`:509-521`). Each `DrmOutput` holds an
  `Arc` to the compositor map and a crtc; its `Drop` removes that crtc's
  compositor (`:712-723`). There is no `Drop` impl on `DrmDevice` itself in the
  observed source; field drop releases internal references.

Consequence observed: DRM master and DRM fd ownership are held by whatever
process/thread owns the `DrmDevice`/`DrmDeviceFd`/`DrmSurface`/`DrmCompositor`
reference graph. Smithay provides `pause`/`activate` to release/reacquire master
within that owner, but no cross-process transfer API.

### 4.2 Session / libseat ownership

- `Session` trait provides `open(&mut self, path, flags) -> Result<OwnedFd,
  Self::Error>`, `close(OwnedFd)`, `change_vt(i32)`, `is_active()`, and
  `seat() -> String` (`src/backend/session/mod.rs:38-59`). It has no handoff,
  duplicate or process-transfer method.
- The only shipped implementation is libseat, gated by
  `backend_session_libseat` (`src/backend/session/mod.rs:22-27, 154-155`).
- `LibSeatSessionImpl` holds `seat: RefCell<Seat>`, `active:
  Arc<AtomicBool>`, and `devices: RefCell<HashMap<RawFd, libseat::Device>>`
  (`src/backend/session/libseat.rs:30-35`). Its `Drop` only logs "Closing seat"
  (`:37-41`); actual `libseat::Seat` teardown is delegated to the external
  libseat crate (not present in the pinned Cargo cache). `LibSeatSession::new`
  calls `Seat::open` with enable/disable callbacks and creates the
  notifier/state (`:60-111`).
- `LibSeatSession::open` calls `seat.open_device(&path)`, stores the
  `libseat::Device` in the map, and returns an `OwnedFd` constructed from the
  raw fd with the comment `// SAFETY: libseat::Device does not close fd on drop`
  (`:114-138`, especially `:131-132`). `close` removes the device and calls
  `seat.close_device` (`:140-161`).
- `LibSeatSessionNotifier` stores `internal: Rc<LibSeatSessionImpl>` and a
  calloop channel; `LibSeatSession` stores a `Weak` to the same impl
  (`:43-58`). The notifier registers `seat.get_fd()` with calloop and comments
  the seat fd cannot be closed without removing the notifier from the event
  loop (`:242-255`). Enable/disable callbacks update `active` and call
  `seat.disable()` on disable (`:221-240`).
- `backend::udev` only provides device discovery/hotplug monitoring:
  `UdevBackend` stores discovered device paths and a udev `MonitorSocket`
  (`src/backend/udev.rs:60-65`), enumerates `all_gpus(seat)` and listens for
  DRM events (`:84-124, 126-160`). It does not own DRM master or a session.

### 4.3 What happens on drop and whether a replacement can reacquire a live seat

Observed:

- Dropping the last `DrmDeviceFd` reference runs `InternalDrmDeviceFd::drop`,
  which attempts `release_master_lock` if privileged and then drops the
  `DeviceFd`/`OwnedFd`, closing the node (`src/backend/drm/device/fd.rs:22-31`;
  `src/utils/fd.rs:9-11, 44-48`). Kernel/process teardown behavior on SIGKILL is
  outside Smithay source and was not tested.
- `DrmDeviceFd::new` retries master acquisition and degrades to unprivileged
  with a warning if acquisition fails (`fd.rs:58-84`). `DrmDevice::activate`
  similarly logs an error and continues if `acquire_master_lock` fails
  (`device/mod.rs:428-446`).
- `DrmDeviceFd` docs explicitly warn against constructing multiple
  `DrmDeviceFd`s from the same underlying `DeviceFd`, because one may release
  master early (`fd.rs:58-67`). Passing the DRM fd to another process and
  calling `DrmDeviceFd::new` there is exactly a second wrapper, so it is not a
  safe live handoff by this API.
- `LibSeatSession` is tied to one `LibSeatSessionImpl`/`Seat` and an event loop;
  no Smithay API transfers a live seat/session or a DRM master to another
  process. Reopening a session in a replacement process depends on
  libseat/logind/seatd and the external `libseat::Seat` implementation, whose
  source is not in the pinned cache. `UdevBackend` will discover the DRM node
  again if the replacement process runs it, but opening/becoming master is a
  separate libseat/session operation.

Therefore, on observed source evidence, the only in-Smithay way to hand over
DRM master to a replacement is for the old owner to release/drop it and for the
replacement to open/acquire it afresh; whether the seat manager grants it while
the old process is still alive or after a crash is **unverified** and must be
tested in the approved VM/DRM court.

## 5. Hypothesis: minimal seam to test in M2 (not an existing API)

**HYPOTHESIS H3/M2 — split so the authority keeps protocol/resources and the
worker owns DRM/EGL/GBM/libseat.**

### 5.1 Ownership split

- **Authority (persistent, pure core unchanged):** keeps Wayland display,
  connections, protocol objects, committed scene/resource table, worker epochs,
  completion validation, and resource release policy. It must not instantiate
  `DrmDevice`, `DrmCompositor`, `GlesRenderer`/`EGLContext`, `GbmDevice` or a
  `LibSeatSession`. Authoritative resource identities stay in the pure core
  (`SurfaceKey`, `SnapshotId`, `WorkerEpoch` in `src/core/mod.rs:29-45`; current
  scene/layer/snapshot types in `src/session/mod.rs:50-200`).
- **Worker (replaceable):** owns the DRM node fd and session (via libseat),
  `DrmDevice` + `DrmSurface` + `DrmCompositor` (or `DrmOutputManager`),
  `GbmDevice`/`GbmAllocator`/`GbmFramebufferExporter` or dumb equivalents,
  `GlesRenderer`/`EGLContext` and its GL state, the `DrmDeviceNotifier`/calloop
  loop, and the scanout swapchain. `GlesRenderer` is `!Send`
  (`renderer/gles/mod.rs:314`) so it lives in the worker's rendering
  thread/event loop.

### 5.2 Typed descriptors and completion

Proposed minimal extension of the existing bounded IPC
(`src/ipc.rs:1-120`, `src/session/mod.rs`):

- Authority -> worker resource descriptor keyed by
  `(epoch, seq, SurfaceKey, SnapshotId/generation)`:
  - SHM/sealed memfd: existing sealed snapshot fd plus geometry/format.
  - Accelerated: DMA-BUF plane fds with `offset`/`stride`/`idx`, fourcc,
    modifier, `Size<i32, Buffer>`, plus optional explicit acquire fence fd.
  - The worker constructs `Dmabuf` with public
    `Dmabuf::builder(size, fourcc, modifier, flags)` and `add_plane`
    (`src/backend/allocator/dmabuf.rs:152-227`), or reads the sealed memfd and
    calls `GlesRenderer::import_memory` (`renderer/gles/mod.rs:933`). With a
    DMA-BUF it calls `GlesRenderer::import_dmabuf` (`:1166-1205`), which needs
    `GL_OES_EGL_image` (`:1175-1177`) and returns a `GlesTexture` usable by
    `Frame::render_texture_from_to` (`renderer/mod.rs:331-340`).
- Worker custom element: a small type implementing
  - `Element` (`element/mod.rs:342-381`) with `Id::new()` (or an
    authority-provided external id), stable `CommitCounter`, geometry/src/
    transform/damage/opaque-regions/alpha/kind;
  - `RenderElement<GlesRenderer>` (`element/mod.rs:383-401`) storing a
    `GlesTexture` and drawing with `Frame::render_texture_from_to`.
  This element can carry `(epoch, seq, SurfaceKey/SnapshotId, generation)`
  without any `WlSurface` dependency. Because `underlying_storage` defaults to
  `None`, `DrmCompositor` will composite it on its worker-owned primary
  swapchain; no direct scan-out is assumed unless the gaps in §3.8 are addressed.
- Worker frame submission: `DrmCompositor::render_frame::<GlesRenderer, _>`
  (`compositor/mod.rs:1684-1695`; `GlesRenderer` implements
  `Renderer`, `Bind<Dmabuf>`, `ImportDma`, `ImportMem` at
  `renderer/gles/mod.rs:1425-1431, 1166, 933, 2017`), then
  `queue_frame(U)` with `U` containing epoch/seq/generation/resource token
  (`:2433-2464`).
- Worker -> authority completion: only after the `DrmDeviceNotifier` delivers
  `DrmEvent::VBlank(crtc)` for the matching surface and `frame_submitted()`
  returns the pending `U` (`compositor/mod.rs:2604-2614`), send a bounded
  `Presented`-like message carrying `(epoch, seq, frame_seq, crtc/output id,
  vblank time/sequence, resource token, fence/sync evidence if any)`. The
  authority validates epoch/sequence/generation and keeps the committed
  resource/unreturned use outstanding until completion or legal epoch
  retirement. A render-time `RenderElementStates` value or a worker log is not
  accepted as scanout evidence.

### 5.3 Exact public types/traits the worker must implement/use

| Surface | Required public types/traits | Source |
|---|---|---|
| DRM device | `DrmDeviceFd::new(DeviceFd)`, `DrmDevice::new`, `DrmDeviceNotifier`, `DrmSurface`, `DrmEvent::VBlank`/`EventMetadata` | `drm/device/fd.rs:58-84`, `drm/device/mod.rs:185-237, 493-578`, `drm/surface/mod.rs:24-35` |
| Seat/session | `LibSeatSession::new() -> (LibSeatSession, LibSeatSessionNotifier)`, `Session::open/close/is_active`, `EventSource` enable/disable | `session/libseat.rs:60-111, 114-188, 201-278`; `session/mod.rs:41-59` |
| Allocation | `Allocator` (`Buffer + AsDmabuf` for swapchain), `GbmAllocator<G: AsFd>` or `DumbAllocator`, `Swapchain` (internal to `DrmCompositor`) | `allocator/mod.rs:43-73`, `allocator/gbm.rs:145-251`, `allocator/dumb.rs:32-104`, `allocator/swapchain.rs:46-222` |
| Framebuffer export | `ExportFramebuffer<A::Buffer>` (`Framebuffer` + `Error`); `GbmFramebufferExporter`/`DrmDeviceFd` or a small custom exporter for a custom allocator buffer | `drm/exporter/mod.rs:43-64`, `drm/exporter/gbm.rs:32-125`, `drm/exporter/dumb.rs:26-53` |
| Render element | `Element` + `RenderElement<GlesRenderer>` (custom), `Id::new()`, `CommitCounter`, `UnderlyingStorage` optional | `renderer/element/mod.rs:48-120, 342-401` |
| Renderer | `GlesRenderer` (`Renderer`, `Bind<Dmabuf>`, `ImportDma`, `ImportMem`, `GlesTexture`), `EGLContext`/`EGLDisplay` | `renderer/mod.rs:215-229, 269-359, 371-435, 484-643`; `renderer/gles/mod.rs:280-319, 933, 1166, 1431, 2017`; `egl/context.rs:79-84` |
| Compositor/output | `DrmCompositor<A,F,U,G>` (`new`/`with_format`, `render_frame`, `queue_frame`, `frame_submitted`, `reset_state`), `DrmOutputManager`/`DrmOutput` if multi-crtc | `drm/compositor/mod.rs:1046-1095, 1117-1127, 1684-1695, 2433, 2604, 2523`; `drm/output.rs:46-198, 525-723` |
| Sync (optional) | `SyncPoint`/`Fence`, `PlaneConfig::fence`, `RenderFrameResult::needs_sync()` | `renderer/sync/mod.rs:23-116`; `drm/surface/mod.rs:141-158`; `drm/compositor/frame_result.rs:58-67` |

### 5.4 Likely blockers and unknowns before this can be claimed

1. **Feature/dependency availability:** all of `backend_drm`, `backend_gbm`,
   `backend_egl`, `renderer_gl`, `backend_session_libseat` (and likely
   `backend_udev`/`renderer_pixman` depending on cursor/hotplug policy) are off
   in Pikes, and the lab image manifest has no Mesa/EGL/GBM/libdrm/libseat/udev
   packages (§1.2). The `drm`/`gbm`/`libseat` crate sources are not cached.
2. **Direct scan-out gap:** an authority-owned dmabuf cannot be an
   `Element::underlying_storage` in 0.7.1; only Wayland buffers or the worker's
   allocator swapchain can reach `ExportFramebuffer` (§3.4, §3.8). A worker can
   composite the authority buffer via GLES into its own swapchain, but that is
   not zero-copy scan-out and needs a measured comparison against the baseline
   in M2. Whether a synthetic `WlBuffer`/dmabuf global or a custom allocator is
   an acceptable workaround is unverified and would be a larger seam.
3. **Cross-process buffer durability:** passing a read-only sealed memfd works
   for SHM, but a client GPU dmabuf may be overwritten after release; the
   authority would need an authority-owned durable representation (or a
   transfer/import mechanism) before it can guarantee restore without a
   full-frame copy. Pikes' current sealed-memfd snapshot lifetime
   (`docs/contracts.md` §3; `src/session/mod.rs:872-958`) has no GPU analogue
   yet.
4. **Completion/fence lifecycle:** `DrmEvent` only gives vblank crtc + metadata;
   `frame_submitted` must be driven by the worker event loop, and worker death
   discards Smithay's in-process pending frame. The authority must bound
   outstanding uses and epoch retirement without pretending a stale worker
   completion or `RenderElementStates` is physical proof. Explicit out-fence
   export/use across process boundaries is not exposed by the inspected
   `DrmCompositor` API.
5. **Device/seat handoff:** live DRM master and libseat session transfer are not
   Smithay APIs; replacement acquisition after crash or while old process is
   alive must be tested (see §4.3). `DrmDeviceFd` warns against two wrappers of
   one `DeviceFd` (`fd.rs:58-67`).
6. **Send/thread bounds:** `GlesRenderer` is `!Send`; `DrmCompositor` is only
   asserted `Send` for one concrete instantiation; custom allocator/exporter/
   element types need their own compile-time assertions. `DrmDeviceFd` and
   `DrmDevice` send-ness is not explicitly asserted in observed source.
7. **Smaller smallest experiment for M2 (hypothesis):** first add a
   feature-gated compile-only probe (not in the M0 image) that type-checks a
   custom `Element + RenderElement<GlesRenderer>` and a custom
   `ExportFramebuffer<A::Buffer>` with the exact bounds in §3.2/§5.3. Then, in a
   disposable approved VM/test host with a DRM node or VKMS, build a two-process
   trial where worker owns `DrmDevice`/`DrmCompositor`/`GlesRenderer` and
   authority supplies only typed descriptors; kill the worker between
   `queue_frame` and vblank and verify (a) whether a replacement can reacquire
   the DRM node/master via a fresh session, (b) whether the authority can still
   show the previous committed scene, and (c) whether the new worker's first
   verified vblank/`Presented` is distinguishable from a stale completion. Do
   not claim direct scan-out or GPU recovery until that court passes.

## 6. Open questions / what remains unverified

- **Features and system packages:** exact feature combination required for a
  minimal DRM+GLES worker (`backend_drm`, `backend_gbm`, `backend_egl`,
  `renderer_gl`, `backend_session_libseat`, possibly `backend_udev` and
  `renderer_pixman` for cursor fallback) was not compiled; the pinned image
  manifest has no Mesa/EGL/GBM/libdrm/libseat/udev/libinput packages and the
  `drm`/`gbm`/`libseat` crate sources are not in the cache. Build portability
  and dynamic library resolution are unverified.
- **Uninspected dependencies:** `drm`/`drm-ffi` `receive_events` implementation,
  `libseat::Seat` drop/revocation behavior, GBM buffer allocation/import
  internals, and Mesa/EGL behavior were not read. `DrmDeviceNotifier` behavior
  across process kill, fd close and master loss is source-only.
- **Atomic commits / real scanout:** no DRM ioctl, atomic `TEST_ONLY`/commit,
  page-flip event, vblank timestamp, VKMS or hardware scanout was run. There is
  no measured evidence for zero-copy scanout, GPU recovery, frame latency or
  fence completion.
- **Direct scan-out of authority-owned resources:** no public 0.7.1 path was
  found from a custom element's dmabuf to `ExportFramebuffer`; whether to add a
  Wayland/dmabuf wrapper in the worker, rely on worker allocator swapchains, or
  change the seam is an open design decision. No Smithay fork is required for
  the composited path, but the direct-scanout limitation is real.
- **Multi-output/hotplug/modeset:** `DrmOutputManager`/`DrmOutput` multi-crtc
  coordination, `UdevBackend` hotplug, connector/mode changes, VRR and
  multi-GPU/foreign dmabuf import were not exercised.
- **VT/session switching and device loss:** `DrmDevice::pause`/`activate`,
  `LibSeatSessionNotifier` enable/disable, VT switch, idle/suspend, DRM device
  hot-unplug or GPU reset/context loss (`SwapBuffersError::ContextLost`) were
  not tested.
- **Lock/input/seat and shell integration:** none exists in M0; full xdg-shell
  popup seating, input routing, session lock secure-output evidence, portals,
  Xwayland, capture and Omarchy-specific integration remain out of scope here.
- **Presentation timing/sync:** presentation-time feedback, explicit syncobj
  acquire/release across processes, out-fence reporting and whether a worker's
  `frame_submitted` + vblank metadata is sufficient authority evidence for all
  accelerated paths were not verified.
- **Process and resource safety:** ordering of `GbmFramebuffer`/`DumbFramebuffer`
  Drop (destroy framebuffer ioctl) versus kernel in-flight scanout on worker
  death, and whether authority-side buffer retention survives worker SIGKILL
  without an extra full-frame copy, need a fault court in M2.

## 7. Commands used verbatim

All Smithay/wayland-rs source inspection was done inside the bounded lab with
`./lab/run shell -- sh -c '...'` (network disabled, host untouched). Repository
docs/sources were read on the host with read-only `sed`, `grep`, `find`, `wc`
only; no cargo, rustc, test, compiler, package install or host probe was run.
The following are the exact lab-shell inspection commands used (some commands
were repeated for overlapping ranges; listed as run):

```sh
./lab/run shell -- sh -c 'ls -d /lab/cargo/registry/src/*/smithay-0.7.1 /lab/cargo/registry/src/*/wayland-* 2>/dev/null; echo ---; find /lab/cargo/registry/src -maxdepth 2 -type d \( -name "smithay-0.7.1" -o -name "wayland-server-*" -o -name "wayland-protocols-*" -o -name "wayland-backend-*" -o -name "wayland-client-*" \) -print'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===TREE===; find $S/src/backend -maxdepth 4 -type f | sort; echo ===WAYLAND===; find $S/src/wayland -maxdepth 3 -type f | sort; echo ===CARGO===; grep -n "^\[features\]" -A120 $S/Cargo.toml'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; nl -ba $S/Cargo.toml | sed -n "1,220p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===TRANSACTION===; grep -n "apply_state\|commit(" $S/src/wayland/compositor/transaction.rs | head -40; echo ===COMPOSITOR_MOD===; grep -n "enum BufferAssignment\|struct SurfaceAttributes\|pub fn current\|pub fn pending\|pub buffer\|pub damage\|pub frame_callbacks\|SurfaceData" $S/src/wayland/compositor/mod.rs | head -60; echo ===HANDLERS===; grep -n "release\|commit\|fn commit\|fn destroy\|BufferAssignment" $S/src/wayland/compositor/handlers.rs | head -80; echo ===TREE===; nl -ba $S/src/wayland/compositor/tree.rs | sed -n "130,170p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===SHM===; grep -n "pub fn with_buffer_contents\|pub struct BufferData\|enum BufferAccessError\|BadMap\|unsafe fn\|# Safety\|may be mutated\|pub fn new" $S/src/wayland/shm/mod.rs | head -80; echo ===SHM_POOL===; grep -n "SIGBUS\|sigbus\|memmap2\|Mmap\|drop\|spawn\|thread" $S/src/wayland/shm/pool.rs | head -80; echo ===SHM_HANDLERS===; grep -n "create_pool\|create_buffer\|resize\|protocol_error\|ARGB8888\|XRGB8888\|post_error" $S/src/wayland/shm/handlers.rs | head -80'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===XDG_POPUP===; nl -ba $S/src/wayland/shell/xdg/handlers/surface/popup.rs | sed -n "1,60p"; echo ===XDG_MOD_DOC===; nl -ba $S/src/wayland/shell/xdg/mod.rs | sed -n "1,110p"; echo ===XDG_STATE_BOUNDS===; grep -n "SeatHandler\|KeyboardHandler\|PointerHandler\|TouchHandler\|XdgShellState\|impl.*Delegate" $S/src/wayland/shell/xdg/mod.rs $S/src/wayland/shell/xdg/handlers/*.rs | head -60'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===TX_240_290===; nl -ba $S/src/wayland/compositor/transaction.rs | sed -n "240,290p"; echo ===COMP_150_260===; nl -ba $S/src/wayland/compositor/mod.rs | sed -n "150,260p"; echo ===HANDLERS_100_230===; nl -ba $S/src/wayland/compositor/handlers.rs | sed -n "100,230p"; echo ===HANDLERS_250_330===; nl -ba $S/src/wayland/compositor/handlers.rs | sed -n "250,330p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===SHM_130_310===; nl -ba $S/src/wayland/shm/mod.rs | sed -n "130,310p"; echo ===SHM_440_490===; nl -ba $S/src/wayland/shm/mod.rs | sed -n "440,490p"; echo ===SHM_HANDLERS_50_215===; nl -ba $S/src/wayland/shm/handlers.rs | sed -n "50,215p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===COMPOSITOR_HANDLER_TRAIT===; grep -n "pub trait CompositorHandler\|fn commit\|fn destroyed\|pub trait CompositorState\|fn new" $S/src/wayland/compositor/mod.rs | head -60; echo ===XDG_TRAITS===; grep -n "pub trait XdgShellHandler\|impl<D> Dispatch<XdgPopup\|impl<D> Dispatch<XdgTop\|impl<D> Dispatch<XdgSurface\|impl<D> GlobalDispatch<XdgWmBase" $S/src/wayland/shell/xdg/*.rs $S/src/wayland/shell/xdg/handlers/*.rs $S/src/wayland/shell/xdg/handlers/surface/*.rs; echo ===POPUP_BOUNDS_18_24===; nl -ba $S/src/wayland/shell/xdg/handlers/surface/popup.rs | sed -n "18,24p"; echo ===TOPLEVEL_BOUNDS===; nl -ba $S/src/wayland/shell/xdg/handlers/surface/toplevel.rs | sed -n "1,80p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; F=$S/src/backend/drm/compositor/mod.rs; wc -l $F; echo ===ITEMS===; grep -n "^pub \|^    pub fn\|^    pub(crate) fn\|^impl\|^pub trait\|^trait\|^struct\|^enum\|cfg(feature" $F | head -240'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===EXPORTER_MOD===; nl -ba $S/src/backend/drm/exporter/mod.rs | sed -n "1,260p"; echo ===EXPORTER_DUMB===; nl -ba $S/src/backend/drm/exporter/dumb.rs | sed -n "1,240p"; echo ===EXPORTER_GBM===; nl -ba $S/src/backend/drm/exporter/gbm.rs | sed -n "1,260p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===ALLOC_MOD===; nl -ba $S/src/backend/allocator/mod.rs | sed -n "1,280p"; echo ===ALLOC_SWAPCHAIN===; nl -ba $S/src/backend/allocator/swapchain.rs | sed -n "1,300p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===ELEMENT_MOD===; wc -l $S/src/backend/renderer/element/mod.rs; grep -n "^pub trait\|^pub struct\|^pub enum\|^impl\|^    fn \|^    type \|^    pub fn\|cfg(feature" $S/src/backend/renderer/element/mod.rs | head -220'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===FRAME_RESULT===; nl -ba $S/src/backend/drm/compositor/frame_result.rs | sed -n "1,300p"; echo ===ELEMENTS===; wc -l $S/src/backend/drm/compositor/elements.rs; grep -n "^pub \|^impl\|^    pub fn\|^    fn \|Surface\|Wayland\|UnderlyingStorage" $S/src/backend/drm/compositor/elements.rs | head -140'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; F=$S/src/backend/drm/compositor/mod.rs; echo ===4320_4444===; nl -ba $F | sed -n "4320,4444p"; echo ===940_1005===; nl -ba $F | sed -n "940,1005p"; echo ===SETFORMAT_2760_2820===; nl -ba $F | sed -n "2760,2820p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; F=$S/src/backend/drm/compositor/mod.rs; echo ===1030_1140===; nl -ba $F | sed -n "1030,1140p"; echo ===1105_1320===; nl -ba $F | sed -n "1105,1320p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; F=$S/src/backend/drm/compositor/mod.rs; echo ===1670_1760===; nl -ba $F | sed -n "1670,1760p"; echo ===1760_1900===; nl -ba $F | sed -n "1760,1900p"; echo ===2420_2650===; nl -ba $F | sed -n "2420,2650p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; F=$S/src/backend/drm/compositor/mod.rs; nl -ba $F | sed -n "2496,2645p"; echo ===ALIASES===; grep -n "type FrameErrorType\|type RenderFrameErrorType\|pub type\|FrameResult" $F | head -40'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; F=$S/src/backend/drm/compositor/mod.rs; echo ===SUBMIT_REF===; grep -n "fn submit\|frame_submitted\|Vblank\|vblank\|PageFlip\|page_flip\|syncobj\|IN_FENCE\|OUT_FENCE\|event\|user_data\|queued_frame\|pending_frame" $F | head -160'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===DRM_MOD===; nl -ba $S/src/backend/drm/mod.rs | sed -n "1,260p"; echo ===OUTPUT_ITEMS===; grep -n "^pub \|^impl\|^    pub fn\|enum DrmEvent\|Vblank\|PageFlip\|session" $S/src/backend/drm/output.rs | head -200'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===ELEMENT_MOD_1_420===; nl -ba $S/src/backend/renderer/element/mod.rs | sed -n "1,420p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===ELEMENT_384_500===; nl -ba $S/src/backend/renderer/element/mod.rs | sed -n "384,500p"; echo ===ELEMENT_SURFACE===; wc -l $S/src/backend/renderer/element/surface.rs; grep -n "^pub \|^impl\|pub fn\|Resource\|WlSurface\|wl_buffer\|UnderlyingStorage\|Wayland" $S/src/backend/renderer/element/surface.rs | head -160'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===WAYLAND_ELEM_UTILS===; wc -l $S/src/backend/renderer/element/utils/wayland.rs; grep -n "^pub \|^impl\|pub fn\|WlSurface\|wl_buffer\|Surface\|CommitCounter\|Id" $S/src/backend/renderer/element/utils/wayland.rs | head -200; echo ===MEMORY_ELEM===; wc -l $S/src/backend/renderer/element/memory.rs; grep -n "^pub \|^impl\|pub fn\|MemoryBuffer\|UnderlyingStorage" $S/src/backend/renderer/element/memory.rs | head -120; echo ===UTILS_MOD===; nl -ba $S/src/backend/renderer/element/utils/mod.rs | sed -n "1,200p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===RENDERER_MOD_ITEMS===; wc -l $S/src/backend/renderer/mod.rs; grep -n "^pub trait\|^pub enum\|^pub struct\|^pub fn\|^pub use\|^    type \|^    fn \|^impl" $S/src/backend/renderer/mod.rs | head -240'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; F=$S/src/backend/drm/compositor/mod.rs; echo ===FRAME_STATE_620_860===; nl -ba $F | sed -n "620,860p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; F=$S/src/backend/drm/compositor/mod.rs; echo ===COMPOSITOR_DOCS_1_188===; nl -ba $F | sed -n "1,188p"; echo ===DIRECT_SCANOUT_REFS===; grep -n "from_underlying_storage\|underlying_storage\|ExportBuffer::Wayland\|ExportBuffer::Allocator\|ExportBufferError\|sync:\|SyncPoint\|export()\|supports_fencing" $F | head -140'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===GLES_SEND===; grep -n "unsafe impl Send\|unsafe impl Sync\|impl Send\|impl Sync\|pub struct GlesRenderer\|pub struct GlesFrame\|pub struct GlesTexture\|context:\|Arc<\|Rc<\|RefCell\|std::sync\|EGLDisplay\|EGLContext\|EGLSurface" $S/src/backend/renderer/gles/mod.rs | head -160; echo ===EGL_CONTEXT===; grep -n "pub struct EGLContext\|unsafe impl\|impl Send\|impl Sync\|struct EGLContext\|Rc<\|Arc<\|inner" $S/src/backend/egl/context.rs | head -100; echo ===EGL_DISPLAY===; grep -n "pub struct EGLDisplay\|unsafe impl\|impl Send\|impl Sync\|Rc<\|Arc<\|libloading\|wayland" $S/src/backend/egl/display.rs | head -100'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===DRM_DEVICE_ITEMS===; wc -l $S/src/backend/drm/device/mod.rs; grep -n "^pub struct\|^pub enum\|^pub trait\|^pub fn\|^impl\|^    pub fn\|unsafe impl\|Session\|DrmDeviceFd\|Drop for\|master\|Master\|send_event\|DrmEvent\|Vblank" $S/src/backend/drm/device/mod.rs | head -240'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===SESSION_MOD===; nl -ba $S/src/backend/session/mod.rs | sed -n "1,320p"; echo ===LIBSEAT===; wc -l $S/src/backend/session/libseat.rs; grep -n "^pub \|^impl\|^    pub fn\|Drop for\|close\|pause\|activate\|session\|master\|Drop\|libseat" $S/src/backend/session/libseat.rs | head -180'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; F=$S/src/backend/drm/compositor/mod.rs; echo ===330_445===; nl -ba $F | sed -n "330,445p"; echo ===1890_2110===; nl -ba $F | sed -n "1890,2110p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; F=$S/src/backend/drm/compositor/mod.rs; echo ===3430_3610===; nl -ba $F | sed -n "3430,3610p"; echo ===3940_4060===; nl -ba $F | sed -n "3940,4060p"; echo ===2360_2420===; nl -ba $F | sed -n "2360,2420p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===SEND_SYNC_ALL===; grep -rn "unsafe impl Send\|unsafe impl Sync\|impl Send\|impl Sync\|fn .*is_send\|fn .*is_sync\|T: Send\|T: Sync" $S/src/backend $S/src/wayland | head -200; echo ===EGL_CONTEXT_1_100===; nl -ba $S/src/backend/egl/context.rs | sed -n "1,110p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===DRM_DEVICE_100_210===; nl -ba $S/src/backend/drm/device/mod.rs | sed -n "100,210p"; echo ===DRM_DEVICE_400_607===; nl -ba $S/src/backend/drm/device/mod.rs | sed -n "400,607p"; echo ===DRM_FD===; nl -ba $S/src/backend/drm/device/fd.rs | sed -n "1,220p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; F=$S/src/backend/drm/compositor/mod.rs; echo ===208_330===; nl -ba $F | sed -n "208,330p"; echo ===SYNC_MOD===; nl -ba $S/src/backend/renderer/sync/mod.rs | sed -n "1,300p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===DMABUF_ITEMS===; wc -l $S/src/backend/allocator/dmabuf.rs; grep -n "^pub \|^impl\|^    pub fn\|pub struct Dmabuf\|pub trait AsDmabuf\|from_raw\|from_fd\|new(\|Export\|import\|Plane" $S/src/backend/allocator/dmabuf.rs | head -220'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===RENDERER_IMP_DMA===; nl -ba $S/src/backend/renderer/mod.rs | sed -n "440,720p"; echo ===RENDERER_BUFFERTYPE===; nl -ba $S/src/backend/renderer/mod.rs | sed -n "850,930p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===OUTPUT_MANAGER_1_260===; nl -ba $S/src/backend/drm/output.rs | sed -n "1,260p"; echo ===OUTPUT_260_760===; nl -ba $S/src/backend/drm/output.rs | sed -n "260,760p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===OUTPUT_500_760===; nl -ba $S/src/backend/drm/output.rs | sed -n "500,760p"; echo ===OUTPUT_820_1010===; nl -ba $S/src/backend/drm/output.rs | sed -n "820,1010p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===GLES_RENDERER_STRUCT===; nl -ba $S/src/backend/renderer/gles/mod.rs | sed -n "270,360p"; echo ===GLES_NEW_450_560===; nl -ba $S/src/backend/renderer/gles/mod.rs | sed -n "450,560p"; echo ===GLES_RC_REFS===; grep -n "Rc<\|RefCell\|Cell<\|Arc<\|thread_local\|!Send\|Send\|Sync\|EGLContext" $S/src/backend/renderer/gles/mod.rs | head -100'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===LIBSEAT_1_120===; nl -ba $S/src/backend/session/libseat.rs | sed -n "1,120p"; echo ===LIBSEAT_120_280===; nl -ba $S/src/backend/session/libseat.rs | sed -n "120,280p"; echo ===UDEV_ITEMS===; wc -l $S/src/backend/udev.rs; grep -n "^pub \|^impl\|^    pub fn\|struct \|session:\|LibSeat\|device:\|DrmDevice\|Drop for\|pause\|activate" $S/src/backend/udev.rs | head -180'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===SURFACE_SEND_TESTS===; nl -ba $S/src/backend/drm/surface/atomic.rs | sed -n "1080,1105p"; nl -ba $S/src/backend/drm/surface/legacy.rs | sed -n "500,525p"; echo ===DRM_DEVICE_STRUCTS===; grep -n "pub struct AtomicDrmDevice\|pub struct LegacyDrmDevice\|struct AtomicDrmSurface\|struct LegacyDrmSurface\|Rc<\|RefCell\|Arc<\|DrmDeviceFd\|active:" $S/src/backend/drm/device/atomic.rs $S/src/backend/drm/device/legacy.rs $S/src/backend/drm/surface/atomic.rs $S/src/backend/drm/surface/legacy.rs $S/src/backend/drm/surface/mod.rs | head -160'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===TREE_COMMIT===; grep -n "fn commit\|Transaction\|pending\|apply_state\|invoke_post_commit_hooks" $S/src/wayland/compositor/tree.rs | head -100; nl -ba $S/src/wayland/compositor/tree.rs | sed -n "230,340p"; echo ===CACHE_APPLY===; grep -n "fn apply_state\|fn commit\|merge_into\|current" $S/src/wayland/compositor/cache.rs | head -80; nl -ba $S/src/wayland/compositor/cache.rs | sed -n "120,240p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===GLES_IMPL_TRAITS===; grep -n "^impl .*GlesRenderer\|^impl .* for GlesRenderer\|^impl Bind<\|^impl ImportDma\|^impl ImportMem\|^impl Renderer\|pub fn import_dmabuf\|pub fn import_memory\|pub struct GlesTexture\|pub struct GlesTarget" $S/src/backend/renderer/gles/mod.rs $S/src/backend/renderer/gles/element.rs $S/src/backend/renderer/gles/texture.rs | head -160; echo ===GLES_DMABUF_IMPL===; grep -n "impl ImportDma for GlesRenderer\|impl ImportMem for GlesRenderer\|impl Bind<Dmabuf> for GlesRenderer\|impl Bind<EGLSurface> for GlesRenderer" $S/src/backend/renderer/gles/mod.rs'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===XDG_NEW===; nl -ba $S/src/wayland/shell/xdg/mod.rs | sed -n "1210,1270p"; echo ===WM_BASE===; nl -ba $S/src/wayland/shell/xdg/handlers/wm_base.rs | sed -n "1,70p"; echo ===XDG_SURFACE===; nl -ba $S/src/wayland/shell/xdg/handlers/surface.rs | sed -n "1,90p"; echo ===XDG_HANDLER_TRAIT===; nl -ba $S/src/wayland/shell/xdg/mod.rs | sed -n "1085,1145p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===SURFACE_MOD===; nl -ba $S/src/backend/drm/surface/mod.rs | sed -n "1,300p"; echo ===ATOMIC_730_920===; nl -ba $S/src/backend/drm/surface/atomic.rs | sed -n "730,920p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===RECEIVE_EVENTS===; grep -rn "fn receive_events" $S/src/backend/drm; echo ===ATOMIC_EVENT_IMPL===; grep -n "receive_events\|handle_event\|DRM_EVENT\|PageFlip\|page_flip\|event" $S/src/backend/drm/device/atomic.rs | tail -120; echo ===DEVICE_ATOMIC_1_140===; nl -ba $S/src/backend/drm/device/atomic.rs | sed -n "1,140p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===GBM_ALLOC===; grep -n "^pub struct\|^pub enum\|^impl\|^    pub fn\|fn create_buffer\|type Buffer\|type Error\|GbmBuffer\|GbmDevice\|pub fn new" $S/src/backend/allocator/gbm.rs | head -200; echo ===DUMB_ALLOC===; grep -n "^pub struct\|^impl\|^    pub fn\|fn create_buffer\|type Buffer\|type Error\|DumbBuffer\|DrmDeviceFd" $S/src/backend/allocator/dumb.rs | head -140; echo ===DMABUF_130_235===; nl -ba $S/src/backend/allocator/dmabuf.rs | sed -n "130,235p"; echo ===DMABUF_460_485===; nl -ba $S/src/backend/allocator/dmabuf.rs | sed -n "460,485p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===DEVICE_MOD_210_400===; nl -ba $S/src/backend/drm/device/mod.rs | sed -n "210,400p"; echo ===ATOMIC_810_935===; nl -ba $S/src/backend/drm/surface/atomic.rs | sed -n "810,935p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===EGL_SURFACE_1_70===; nl -ba $S/src/backend/egl/surface.rs | sed -n "1,70p"; echo ===LIBSEAT_GREP===; grep -n "Rc<\|Weak<\|RefCell\|unsafe impl\|impl Send\|impl Sync\|Drop for\|Seat" $S/src/backend/session/libseat.rs; echo ===LOCKFILE===; grep -n "name = \"libseat\"\|name = \"drm\"\|name = \"gbm\"\|name = \"libc\"\|name = \"wayland-sys\"" /pikes/Cargo.lock'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===RENDERER_TRAIT_360_440===; nl -ba $S/src/backend/renderer/mod.rs | sed -n "360,440p"; echo ===RENDERER_FRAME_265_365===; nl -ba $S/src/backend/renderer/mod.rs | sed -n "265,365p"; echo ===RENDERER_BIND_210_235===; nl -ba $S/src/backend/renderer/mod.rs | sed -n "210,235p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===CACHE_30_130===; nl -ba $S/src/wayland/compositor/cache.rs | sed -n "30,130p"; echo ===XDG_MACRO===; nl -ba $S/src/wayland/shell/xdg/mod.rs | sed -n "2140,2230p"; echo ===RECEIVE_EVENTS_ALL===; grep -rn "receive_events" $S/src/backend/drm $S/src/backend | head -60'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===RENDERER_UTILS_WAYLAND===; wc -l $S/src/backend/renderer/utils/wayland.rs; grep -n "^pub \|^impl\|pub fn\|release\|buffer\|acquire_point\|WlBuffer\|destroy\|Drop" $S/src/backend/renderer/utils/wayland.rs | head -240'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===DRM_GBM_FB===; grep -n "pub struct GbmFramebuffer\|impl Drop for GbmFramebuffer\|destroy_framebuffer\|framebuffer_from\|pub fn framebuffer_from" $S/src/backend/drm/gbm.rs; echo ===DRM_DUMB_FB===; grep -n "pub struct DumbFramebuffer\|impl Drop for DumbFramebuffer\|destroy_framebuffer\|framebuffer_from" $S/src/backend/drm/dumb.rs; echo ===COMPOSITOR_WITH_FORMAT===; nl -ba $S/src/backend/drm/compositor/mod.rs | sed -n "1298,1345p"; echo ===COMPOSITOR_CLEAR===; nl -ba $S/src/backend/drm/compositor/mod.rs | sed -n "4055,4095p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===DEVICE_FD_UTIL===; nl -ba $S/src/utils/fd.rs | sed -n "1,100p"; echo ===OUTPUT_PAUSE_ACTIVATE===; nl -ba $S/src/backend/drm/output.rs | sed -n "380,525p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===RENDERER_WAYLAND_50_130===; nl -ba $S/src/backend/renderer/utils/wayland.rs | sed -n "50,130p"; echo ===RENDERER_WAYLAND_350_410===; nl -ba $S/src/backend/renderer/utils/wayland.rs | sed -n "350,410p"; echo ===SURFACE_ELEM_85_275===; nl -ba $S/src/backend/renderer/element/surface.rs | sed -n "85,275p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===PIXMAN_CURSOR_REFS===; grep -n "pixman_renderer\|PixmanRenderer\|render_cursor" $S/src/backend/drm/compositor/mod.rs | head -80; echo ===GBM_FRAMEBUFFER_DROP===; nl -ba $S/src/backend/drm/gbm.rs | sed -n "25,80p"; echo ===DUMB_FRAMEBUFFER_DROP===; nl -ba $S/src/backend/drm/dumb.rs | sed -n "20,55p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===GLES_IMPORT_DMA===; nl -ba $S/src/backend/renderer/gles/mod.rs | sed -n "1160,1225p"; echo ===GLES_IMPORT_MEM===; nl -ba $S/src/backend/renderer/gles/mod.rs | sed -n "925,980p"; echo ===GLES_TEXTURE_SEND===; nl -ba $S/src/backend/renderer/gles/texture.rs | sed -n "1,150p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===FIND_SUPPORTED_FORMAT===; nl -ba $S/src/backend/drm/compositor/mod.rs | sed -n "1455,1585p"; echo ===UDEV_55_160===; nl -ba $S/src/backend/udev.rs | sed -n "55,160p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===SHM_POOL_1_120===; nl -ba $S/src/wayland/shm/pool.rs | sed -n "1,120p"; echo ===SHM_POOL_120_210===; nl -ba $S/src/wayland/shm/pool.rs | sed -n "120,210p"'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; echo ===COMPOSITOR_NEW_1400_1460===; nl -ba $S/src/backend/drm/compositor/mod.rs | sed -n "1400,1460p"; echo ===OUTPUT_MANAGER_NEW_150_175===; nl -ba $S/src/backend/drm/output.rs | sed -n "150,175p"'
./lab/run shell -- sh -c 'find /lab/cargo/registry/src -maxdepth 2 -type d \( -name "drm-*" -o -name "drm-ffi-*" -o -name "gbm-*" -o -name "libseat-*" -o -name "glow-*" \) -print; echo ---; ls /lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f | wc -l; echo ---; ls /lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f | grep -E "^(drm|gbm|libseat|khronos|gl|egl|pixman)" || true'
./lab/run shell -- sh -c 'S=/lab/cargo/registry/src/index.crates.io-1949cf8c6b5b557f/smithay-0.7.1; grep -n "pub mod gles\|pub mod pixman\|mod gles\|mod pixman\|cfg(feature = \"renderer_gl\")\|cfg(feature = \"renderer_pixman\")" $S/src/backend/renderer/mod.rs'
```

No commit, build, test, compiler invocation or host probe was performed.
