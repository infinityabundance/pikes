# Upstream pins and source audit (M0)

This file records the exact inputs inspected for the M0 vertical slice and
separates **observed source facts** from **hypotheses**. Nothing here is a
claim that an upstream feature works for Pikes until an executable test shows
it.

All repository builds/tests and all source inspection of the pinned Omarchy
fixture happened inside the bounded Docker lab (`./lab/run ...`); nothing was
installed or executed on the host. Cargo registry sources were read from the
lab's pinned Cargo cache (`lab/.state/cargo/registry/src/...`).

## 1. Pinned inputs

| Input | Pin | Where recorded / verified |
|---|---|---|
| Base image | `archlinux@sha256:ff915a70e9b20e35d4bd0b596df4d5955ad252c3df03b9fcc8f71890ea5ae334` | `lab/manifest.env`, `lab/image.lock` |
| Arch package snapshot | `2026/12/20` | `lab/image.lock` |
| Lab image | `pikes-lab-omarchy:4.6.3-arch2026-12-20`, id `sha256:4326102d33bd93cff3452c8692d4c0e15bc91d7b9e279d308b6406fe220fbf9f` | `lab/image.lock`; `./lab/run doctor` PASS |
| Package manifest | 168 packages, sha256 `7bd97da8792c34ad666a76e0097cbcc2e89fdf8a5d33a9efe6e94d2f12f68c4c` | `lab/image-packages.lock` |
| Rust toolchain | `rustc 1.100.1 (20ddd0171 2026-11-25)`, `cargo 1.100.1 (3acc79c0c 2026-11-05)`, Arch `rust 1:1.100.1-2`; `cargo-clippy` and `rustfmt` present; **no python**, no node | `./lab/run doctor` PASS |
| Omarchy source | tag `v4.6.3`, commit `470ba00c2fc246eaa5903863d9a81c48225687e1`, `https://github.com/omacom/omarchy.git` | `lab/omarchy.lock`, `lab/manifest.env`, `./lab/run doctor` PASS |
| Omarchy fixture root | `/usr/share/omarchy`, sparse checkout of `/bin/ /default/ /config/ /shell/ /test/ /docs/ /agents/ /migrations/ /manual/ /themes/*/colors.toml` | `lab/manifest.env`; **not** a full shell install (see `docs/compatibility.md`) |
| Key image packages | `wayland 1.26.0-1`, `wayland-protocols 1.50-1`, `libxkbcommon 1.13.3-1`, `gcc 16.2.1+r23+gd564253eb6c8-1`, `glibc 2.44+r95+ga19add984c22-1`, `gawk 5.4.2-1`, `bash 5.3.20-1` | `lab/image-packages.lock` |
| Docker | `Docker version 29.1.5, build 0e6fee6`; host cgroup v2 controllers `cpuset cpu io memory hugetlb pids rdma misc dmem` | `./lab/run doctor` |

### Cargo dependencies (all locked in `Cargo.lock`)

| Crate | Version | Checksum (sha256 prefix) | Notes |
|---|---|---|---|
| `smithay` | 0.7.1 | `ceb642472a691bf1bd765ec0373f82bbaf45e0f9437be27bf3daa1e7d1ddd05d` | `default-features = false`, features `["wayland_frontend"]` only |
| `wayland-server` | 0.31.14 | `0dde9c29be0f723a573977de51ee455bf3dfa03652730a74f9dd3b337e374d75` | server API |
| `wayland-protocols` | 0.32.8 | `779075454e1e9a521794fed15886323ea0feda3f8b0fc1390f5398141310422a` | server + client features (client only for tests) |
| `wayland-client` | 0.31.14 | `645c7c96bb74690c3189b5c9cb4ca1627062bb23693a4fad9d8c3de958260144` | dev-dependency |
| `wayland-backend` | 0.3.17 | `38a91b4eaddff87b1cd1074985e3713da4af2c49742d1b356b2c01670a67a078` | pure-Rust backend; `use_system_lib` is not enabled in `Cargo.toml` |
| `wayland-sys` | 0.31.11 | `d8eab23fefc9e41f8e841df4a9c707e8a8c4ed26e944ef69297184de2785e3be` | present through `wayland-protocols`/`smithay`; see hypothesis H2 |
| `rustix` | 1.1.7 | `78fc28619c8989d5a51b5e9d2aa50debdfbb0ede0659b117f31a1bf800072f51` | features: fs, mm, net, pipe, process, event, time, system |
| `calloop` | 0.14.5 | `43b32313e937c8721c9d17ee9bf60699a6402b4b7c2cb6ac1bee0ffcaa4b4e5e` | present transitively via Smithay; Pikes' authority loop uses `rustix::event::poll` directly |
| `memmap2` | 0.9.12 | `6b0ca1155a9ecc25aa12e8313a119f32edf0255fea2f44839c4ac0a12b2ac157` | used by Smithay SHM pool |
| `tracing` | 0.1.45 | `9261c4c33832b1ab2d4467efefbcb48b616461db0bc85dbbb398ef8058d71e77` | compiled as a Smithay dependency; Pikes does not yet emit structured tracing events |
| `xkbcommon` | 0.8.0 | `8d66ca9352cbd4eecbbc40871d8a11b4ac8107cfc528a6e14d7c19c69d0e1ac9` | compiled as a Smithay dependency; no input/seat code exists yet |

Protocol XML revisions vendored in `wayland-protocols-0.32.8/protocols/`
(read from the pinned crate source):

| XML | Interface / highest version in that XML | Pikes M0 |
|---|---|---|
| `stable/xdg-shell/xdg-shell.xml` | `xdg_wm_base` v7 | only a direct v1 toplevel subset; advertised global version is 1 |
| `staging/ext-session-lock/ext-session-lock-v1.xml` | `ext_session_lock_manager_v1` v1 | NOT IMPLEMENTED |
| `staging/fractional-scale/fractional-scale-v1.xml` | `wp_fractional_scale_manager_v1` v1 | NOT IMPLEMENTED |
| `stable/linux-dmabuf/linux-dmabuf-v1.xml` | `zwp_linux_dmabuf_v1` v5 | NOT IMPLEMENTED |
| `staging/linux-drm-syncobj/linux-drm-syncobj-v1.xml` | `wp_linux_drm_syncobj_manager_v1` v1 | NOT IMPLEMENTED |
| `stable/presentation-time/presentation-time.xml` | `wp_presentation` v2 | NOT IMPLEMENTED |
| `stable/viewporter/viewporter.xml` | `wp_viewporter` v1 | NOT IMPLEMENTED |
| `staging/ext-idle-notify/ext-idle-notify-v1.xml` | `ext_idle_notifier_v1` v2 | NOT IMPLEMENTED |
| `staging/ext-foreign-toplevel-list/ext-foreign-toplevel-list-v1.xml` | `ext_foreign_toplevel_list_v1` v1 | NOT IMPLEMENTED |

Wayland core protocol sources are generated by `wayland-client`/`wayland-server`
from their own build scripts against the crate's protocol data; Pikes does not
vendor or hand-parse protocol XML.

## 2. Smithay 0.7.1 source observations (directly inspected)

Paths are relative to `smithay-0.7.1/src/` in the locked crate source.

| Area | Observed fact (path:line) | Implication for Pikes |
|---|---|---|
| Commit callback ordering | Transactions call `states.cached_state.apply_state(id, dh)`, post-commit hooks, then `state.commit(&surface)` (`wayland/compositor/transaction.rs:261-276`). | A `CompositorHandler::commit` sees the surface's *current* committed state after Smithay applied pending state. Pikes copies the committed buffer there. |
| Buffer assignment type | `BufferAssignment` (`wayland/compositor/mod.rs:178`) distinguishes `NewBuffer`/`Removed`; `SurfaceAttributes` (`:191`) holds current buffer/damage/frame callbacks. | Pikes takes `SurfaceAttributes::current()` buffer and frame callbacks at commit. |
| Buffer release | Smithay releases a replaced buffer on surface state commit (`wayland/compositor/handlers.rs:136`) and pending/current buffers on cleanup (`wayland/compositor/tree.rs:150-154`). | Pikes' own release is per-commit after copying; release does not mean the image is durable. |
| SHM callback contract | `with_buffer_contents` (`wayland/shm/mod.rs:241`) passes `(*const u8, usize, BufferData)` into a closure; the docs state the memory may be mutated by the client at any time and slicing it is UB. | Pikes uses volatile byte reads into compositor-owned memory, never slices or references client memory. |
| SHM error handling / SIGBUS | `BufferAccessError::BadMap` (`wayland/shm/mod.rs:191`, `:255-262`); the pool installs a process-wide SIGBUS guard, maps with `memmap2`, and catches access faults (`wayland/shm/pool.rs:130,166`). | A truncated backing memfd yields an error, not an authority crash; verified by `tests/hostile.rs::truncated_shm_pool_does_not_kill_authority_or_other_client`. |
| SHM pool/buffer validation | `ShmPool::create_buffer` validates offset, positive width/height, stride/bpp, `i32` height bound and pool bounds; unsupported or unknown formats post `wl_shm` protocol errors (`wayland/shm/handlers.rs:119-194`). | Malformed stride/unknown format kills only the offending connection (verified by `tests/hostile.rs`). Formats are limited to the mandatory `ARGB8888`/`XRGB8888` because Pikes calls `ShmState::new(&dh, [])` (`wayland/shm/mod.rs:142-160`). |
| SHM pool size/resize | `create_pool` rejects `size <= 0` and mmap failure; `resize` rejects shrinking and mremap failure (`wayland/shm/handlers.rs:68-89,190-207`). `Pool` defers unmapping/fd close to a dedicated drop thread (`wayland/shm/pool.rs`). | A dropped pool may close later on Smithay's drop thread; Pikes owns snapshots separately in sealed memfds. |
| XDG shell needs a seat **only for popups** | `XdgShellState::new` requires only `D: GlobalDispatch<XdgWmBase, ()> + 'static` (`wayland/shell/xdg/mod.rs:1229-1232`). `Dispatch<XdgPopup>` requires `XdgShellHandler + SeatHandler` (`wayland/shell/xdg/handlers/surface/popup.rs:18-24`), while `Dispatch<XdgToplevel>` does not (`handlers/surface/toplevel.rs:22-27`). | Correction to an earlier assumption: Pikes' direct xdg-shell v1 subset at M0 is a scope choice (popups/seat behavior are not implemented and are explicitly rejected with `xdg_wm_base` error `InvalidSurfaceState`; `xdg_surface.destroy` before its role posts `xdg_surface.defunct_role_object`), not because `XdgShellState` itself is impossible without a seat. Revisit once input exists. |
| DRM composer / exporter seam | `DrmCompositor<A: Allocator, F: ExportFramebuffer<A::Buffer>, U, G: AsFd + Clone>` (`backend/drm/compositor/mod.rs:1046-1095`); `render_frame` requires `R: Renderer + Bind<Dmabuf>` and `E: RenderElement<R>` (`:1684-1695`); `queue_frame`/`commit_frame`/`frame_submitted` (`:2433,2479,2604`); `GlesRenderer` is `!Send` (`backend/renderer/gles/mod.rs:313-314`); `LibSeatSession` is process-local (`backend/session/libseat.rs:30-58`). `UnderlyingStorage` and `ExportBuffer` accept only Wayland or allocator buffers, and `DrmCompositor` rejects memory-backed elements (`backend/renderer/element/mod.rs:101-109`; `backend/drm/exporter/mod.rs:23-40`; `backend/drm/compositor/mod.rs:334-347`). | **Full audit is in `docs/smithay-seam.md`.** Key observed constraints: the renderer/DRM/seat state is worker-owned (not `Send`/handoff-able), scanout evidence comes from vblank/page-flip events consumed by the worker, and authority-owned dmabufs have no public zero-copy direct-scanout path without a `WlBuffer` or allocator shim. This is an open M2 experiment (decision D15; hypothesis H3); nothing is prototyped. |

### Not yet inspected deeply (explicit gaps)

- `DrmCompositor` plane allocation, exporter limitations, rendering/scanout
  completion evidence, leasing/retiring scanout on worker death, and whether a
  native resource-backed render element can be built with public APIs: source
  audit recorded in `docs/smithay-seam.md`; **no executable prototype** yet.
- `wl-restart` source details beyond the README/socket handover model (see
  §3); Qt6 reconnect internals were not inspected from source.
- Smithay input/seats, xdg activation/decorations, layer-shell, session-lock,
  data-device/dnd, primary selection, viewporter/fractional scale, presentation
  feedback, explicit sync, DMA-BUF feedback, portal/RemoteDesktop,
  Xwayland/XWM, libinput/libseat/logind, DRM/KMS/VKMS.
- Omarchy shell internals beyond the fixture audit in `docs/compatibility.md`
  (for example exact Quickshell plugin IPC dispatch code paths and upstream
  test harness execution).

## 3. Prior art: wl-restart (README + local checkout)

Checked out at commit `b10ade7f83d54a805b2790fb48c9b98f5d904799` (2026-07-09)
in the research cache.

Observed in its README and `src/wl-socket.c` paths:

- `wl-restart` restarts the **compositor process** and hands the listening
  Wayland socket to the replacement (`--wayland-fd`, `--socket`, or systemd
  socket activation). It is inspired by KDE's `kwin_wayland_wrapper` and reuses
  `wl-socket.c`.
- The README states that surviving a compositor restart requires explicit
  client/toolkit support; it names **Qt6** (`QT_WAYLAND_RECONNECT=1`) and lists
  Sway/labwc handover branches. Reconnection is client-initiated.
- Pikes M0 instead keeps the accepting socket, accepted connections and
  protocol object graph alive in the session authority and replaces only the
  presentation worker. No client reconnect, message replay or socket handover
  is used. This is a different mechanism and must not be described as
  compatible with wl-restart.

## 4. Omarchy Quattro v4.6.3

The pinned fixture integration matrix (observed source paths, line numbers,
`hyprctl`/IPC/Quickshell usage, required Wayland protocols, portal/lock/capture
points and upstream test notes) is in `docs/compatibility.md`. Summary of
observed facts that constrain later gates:

- Omarchy Quattro drives a Quickshell-based shell with custom Unix-socket IPC
  targets (`shell`, `image-selector`, plugins) and pervasive `hyprctl`
  queries/mutations plus Hyprland `.socket2.sock` event consumption.
- Required surfaces observed in the fixture include layer-shell, session-lock,
  idle-notify, foreign-toplevel listing/dock integration, and screencopy/
  capture paths; portals are configured through `xdg-desktop-portal`.
- Upstream tests (`test/all`, `test/cli`, `test/shell`, `test/headless`) use a
  nested headless Hyprland and disposable VM acceptance; they rely on Python
  and Node. Pikes does not execute those tests in its Python-free image at M0;
  `./lab/run omarchy` reports SKIP and gate G4 remains open.

## 5. Hypotheses (not yet proven)

- **H1 (pure-Rust backend):** `wayland-backend`'s Rust implementation is the
  active client/server backend with `smithay`'s `wayland_frontend` feature and
  no `use_system_lib`. `Cargo.toml` does not enable `use_system_lib`, and the
  server/client paths used compile; however, transitive feature resolution has
  not been exhaustively audited (`cargo tree -e features` was not run).
- **H2 (wayland-sys presence):** `wayland-sys 0.31.11` appears in the lockfile
  through protocol crates; whether any C library symbol is linked into the
  Pikes binaries has not been checked (`ldd`/`nm` not run). The lab image
  contains `wayland 1.26.0-1` as a system package regardless.
- **H3 (worker seam):** A replaceable worker can keep using public Smithay
  primitives for DRM/nested presentation without a fork, while the authority
  retains protocol objects and scene state. `docs/smithay-seam.md` observes
  that `GlesRenderer`, `LibSeatSession` and DRM master state are process-local
  and that `UnderlyingStorage`/`ExportBuffer` lack an authority-dmabuf direct
  scanout variant. A worker can plausibly own DRM/renderer/seat and compose
  imported dmabufs into its own swapchain, but no code exists and live seat /
  DRM-master reacquisition after worker death is unproven. Treat as an open
  M2 experiment (D15).
- **H4 (Omarchy adapter):** A small stable Pikes control API can satisfy the
  audited Quickshell/Hyprland integration points without impersonating
  unsupported Hyprland operations. Not designed or tested yet.
- **H5 (host-reserve policy):** The budget arithmetic is extracted to
  `lab/budget.awk` and exercised with mocked small-host readings by
  `./lab/run reserve-selftest` (22 assertions covering headroom floor, parent
  cgroup limits, ignored `max`, exact 1 GiB floor and explicit lower
  request). This verifies the formula inside the bounded container; Docker's
  actual cgroup enforcement is verified separately by `./lab/run doctor` on
  each host. Behaviour on an untested host class remains unverified.

## 6. Source URLs

- Omarchy: `https://github.com/omacom/omarchy` (tag `v4.6.3`, commit above);
  release/news references in the implementation mandate are background only.
- Smithay: `https://github.com/Smithay/smithay` (crate `0.7.1`, checksum
  above; docs `https://smithay.github.io/smithay/`).
- wayland-rs: `https://github.com/Smithay/wayland-rs` (crates `0.31.14` /
  `0.32.8` / `0.3.17`, checksums above).
- `wl-restart`: `https://github.com/Ferdi265/wl-restart` (commit above).
- Wayland protocol XMLs: `wayland-protocols 0.32.8` crate sources vendored in
  the pinned Cargo cache; system package `wayland-protocols 1.50-1` in the lab
  image.
