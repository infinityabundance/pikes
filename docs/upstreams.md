# Upstream pins and source audit (M0–M2 step (a))

This file records the exact inputs inspected for the M0 vertical slice, the
M2 Step 0 accelerated-image/compile-probe work and the M2 step (a)
software-GL worker experiment, and separates **observed source facts** from
**hypotheses**: Nothing here is a claim that an upstream
feature works for Pikes until an executable test shows it.

All repository builds/tests and all source inspection of the pinned Omarchy
fixture happened inside the bounded Docker lab (`./lab/run ...`); nothing was
installed or executed on the host. Cargo registry sources were read from the
lab's pinned Cargo cache (`lab/.state/cargo/registry/src/...`).

## 1. Pinned inputs

| Input | Pin | Where recorded / verified |
|---|---|---|
| Base image | `archlinux@sha256:ff915a70e9b20e35d4bd0b596df4d5955ad252c3df03b9fcc8f71890ea5ae334` | `lab/manifest.env`, `lab/image.lock` |
| Arch package snapshot | `2026/12/20` | `lab/image.lock` |
| Lab image (current, D124 real clipboard utility inputs over M1.5) | `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell-wlclipboard`, id `sha256:bb5a270ec4286621e8ffee5c33c520d7f9fe4ceb0984e5cd10ca39e74ed4a139` | `lab/image.lock`; `./lab/run doctor` PASS (`doctor-1798420406`), built `image` network phase with pinned `wl-clipboard 1:2.3.0-1`; supersedes M1.5 `-m1.5-quickshell` (`sha256:6d8af236…`, 358 packages), M1.3 `-m3-layer` (`sha256:dced8cf0…`), M1.1 `-m3-app` (`sha256:05d39d50…`), historical `-m2-drm` (`sha256:2091d47b…`), M2 Step 0 `-m2` (`sha256:20019923…`) and base-snapshot image (`sha256:4326102d…`) |
| Optional compatibility reference layer (D68, rebuilt on D124 base) | `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell-wlclipboard-compat-hyprland0.57.2`, id `sha256:c0bba3291b3d15721bec598f72b3acb9a74143533d7db5ded2c75beaa414b3dd` | `lab/hyprland.lock`, `lab/hyprland-packages.lock`; built by `./lab/run compat-image --force` (`lab/hyprland_image.sh`, explicit bounded network phase, `compat-image-1798419323`) from the primary image; primary `lab/image.lock`/`PIKES_IMAGE_TAG` unchanged |
| Optional browser workload layer (D134, on D124 base) | `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell-wlclipboard-browser-chromium159.0.8154.112`, id `sha256:b5ca6518757d4a1892ca777984dbe000cfed02ab8350d16dfed7396c53617fb8` | `lab/browser.lock`, `lab/browser-packages.lock`; built by `./lab/run browser-image --force` (`lab/browser_image.sh`, explicit bounded network phase, `browser-image-1798461372`) from the primary image; unmodified `chromium 159.0.8154.112-1`; primary/compat pins unchanged |
| Package manifest (current, M1.5) | 358 packages, sha256 `6211d54da216e8d03b68b70bc39cf00be726f9770865f53c580e8f9b8c553c2e`; **no python**, no `llvm-lit`; includes QEMU `11.1.4-1`, M1.1 `foot 1.29.0-2`, `ttf-dejavu 2.37+18+g9b5d1b2f-8`/`fcft`/`fontconfig`, M1.3 `waybar 0.16.0-3` + `gtk-layer-shell 0.10.1-1` + GTK stack, and M1.5 `quickshell 0.3.2-1` + Qt `qt6-base 6.12.1-2`/`qt6-declarative 6.12.1-1`/`qt6-wayland 6.12.1-1`/`qt6-svg 6.12.1-1` + `pam 1.7.3-1`/`polkit 128-2` (+ Qt6/QML, cpptrace/jemalloc/libpipewire/xcb transitive closure) | `lab/image-packages.lock`; M1.3 334-package `-m3-layer` manifest sha256 `9ba7d0e9…`, M1.1 231-package `-m3-app` `d40badec…`, 223-package `-m2-drm` `b56d0248…`, M2 Step 0 190-package `a1b3ff37…` and 168-package `7bd97da8…` are superseded |
| Rust toolchain | `rustc 1.100.1 (20ddd0171 2026-11-25)`, `cargo 1.100.1 (3acc79c0c 2026-11-05)`, Arch `rust 1:1.100.1-2`; `cargo-clippy` and `rustfmt` present; **no python**, no node | `./lab/run doctor` PASS |
| Omarchy source | tag `v4.6.3`, commit `470ba00c2fc246eaa5903863d9a81c48225687e1`, `https://github.com/omacom/omarchy.git` | `lab/omarchy.lock`, `lab/manifest.env`, `./lab/run doctor` PASS |
| Omarchy fixture root | `/usr/share/omarchy`, sparse checkout of `/bin/ /default/ /config/ /shell/ /test/ /docs/ /agents/ /migrations/ /manual/ /themes/*/colors.toml` | `lab/manifest.env`; **not** a full shell install (see `docs/compatibility.md`) |
| Key image packages | `wayland 1.26.0-1`, `wayland-protocols 1.50-1`, `libxkbcommon 1.13.3-1`, `gcc 16.2.1+r23+gd564253eb6c8-1`, `glibc 2.44+r95+ga19add984c22-1`, `gawk 5.4.2-1`, `bash 5.3.20-1`; M2 additions `mesa 1:26.3.2-1`, `libdrm 2.4.134-1`, `seatd 0.9.3-1`, `systemd-libs 262.2-1`, `libglvnd 1.7.1-1`, `libinput 1.33.1-1`; M2-drm additions `qemu-system-x86 11.1.4-1`, `qemu-img 11.1.4-1`, `qemu-hw-display-virtio-gpu 11.1.4-1`, `qemu-hw-display-virtio-gpu-pci 11.1.4-1`, `cpio 2.15-3`; M1.1 additions `foot 1.29.0-2`, `fcft 3.3.3-1`, `fontconfig 2:2.18.4-1`, `freetype2 2.15.0-1`, `graphite 1:1.3.15-1`, `harfbuzz 15.2.0-1`, `libutf8proc 2.12.0-1`, `ttf-dejavu 2.37+18+g9b5d1b2f-8`; M1.3 additions `waybar 0.16.0-3`, `gtk-layer-shell 0.10.1-1`, `gtk3 1:3.24.52-2`, `gtkmm3 3.24.11-1`, `jsoncpp 1.9.8-1` (+ GTK/cairo/pango/dconf/dbusmenu etc. transitive); M1.5 additions `quickshell 0.3.2-1`, `qt6-base 6.12.1-2`, `qt6-declarative 6.12.1-1`, `qt6-wayland 6.12.1-1`, `qt6-svg 6.12.1-1`, `qt6-translations 6.12.1-1`, `pam 1.7.3-1`, `polkit 128-2`, `libpipewire 1:1.6.12-1`, `cpptrace 1.0.4-2`, `jemalloc 1:5.4.0-1`, `libxcb 1.17.0-1` (+ Qt6/xcb/jemalloc/polkit transitive) | `lab/image-packages.lock` |
| Docker | `Docker version 29.1.5, build 0e6fee6`; host cgroup v2 controllers `cpuset cpu io memory hugetlb pids rdma misc dmem` | `./lab/run doctor` |

**Superseded/historical image record:** the earlier `pikes-lab-omarchy:4.6.3-arch2026-12-20`
image (id `sha256:4326102d33bd93cff3452c8692d4c0e15bc91d7b9e279d308b6406fe220fbf9f`,
168 packages, manifest sha256
`7bd97da8792c34ad666a76e0097cbcc2e89fdf8a5d33a9efe6e94d2f12f68c4c`) is
historical and retained only as history for records through `667438e` and for
the source-only audit in `docs/smithay-seam.md`; it lacked Mesa/GBM, libdrm,
libseat, libudev and libinput. The M2 Step 0 image
`pikes-lab-omarchy:4.6.3-arch2026-12-20-m2` (id `sha256:20019923…`, 190
packages) is also historical (records `c8b68d2` through `d56f290`/`333e6d4`,
QEMU absent), and the M2-drm image `pikes-lab-omarchy:4.6.3-arch2026-12-20-m2-drm`
(id `sha256:2091d47b…`, 223 packages, QEMU guest toolchain) is historical for
the guest records; the M1.1 `-m3-app` image added the `foot` terminal and DejaVu
font packages, the M1.3 `-m3-layer` image added the real panel `waybar`/GTK3
stack, the `-m1.5-quickshell` image added `quickshell 0.3.2-1` and its
Qt6/QML/PAM/polkit runtime closure, and the current `-wlclipboard` image
(D124) adds pinned `wl-clipboard 1:2.3.0-1` (`wl-copy`/`wl-paste`) with no
extra crate/Python dependency; see the D124 section below.

### M2 Step 0 accelerated inputs and seam probe (`c8b68d2`)

- **Image pin:** `pikes-lab-omarchy:4.6.3-arch2026-12-20-m2`, id
  `sha256:20019923c17bb29e4c5e81312464ab11b9bdaff4c3659698e9ff1cff205dddf6`,
  base image unchanged
  `archlinux@sha256:ff915a70e9b20e35d4bd0b596df4d5955ad252c3df03b9fcc8f71890ea5ae334`,
  Arch snapshot `2026/12/20`, Omarchy `v4.6.3` commit
  `470ba00c2fc246eaa5903863d9a81c48225687e1`, Rust `1.100.1`
  (`rust 1:1.100.1-2`), `packages_sha256`
  `a1b3ff37cfae18c812b1fea39a90e7a6562a476a8e293d1f2cfa46a635b959de`, 190
  packages (was 168), no python and no `llvm-lit`. Build took 92 s
  (`image-1798190599`); the image transaction did not record a `memory.peak`
  value.
- **Package additions:** `PIKES_PACKAGES` now appends `mesa libdrm seatd
  systemd-libs libglvnd libinput`. Versions and pkg-config observations
  (`lab/image.lock`, `image-1798190599/pkgconfig-versions.txt`):

  | Package | Package version | pkg-config module / version | Purpose |
  |---|---|---|---|
  | `mesa` | `1:26.3.2-1` | `gbm=26.3.2-arch1.1` (plus EGL/GLES drivers, llvmpipe for nested/software GL) | GBM/EGL/GLES runtime and headers |
  | `libdrm` | `2.4.134-1` | `libdrm=2.4.134` | DRM development/runtime |
  | `seatd` | `0.9.3-1` | `libseat=0.9.3` | **`libseat` is provided by Arch's `seatd` package**; there is no separate `libseat` Arch package (`pacman -S libseat` failed with `target not found: libseat` in `image-1798190588`) |
  | `libglvnd` | `1.7.1-1` | `egl=1.5`, `glesv2=3.2` | EGL/GLES dispatch libraries |
  | `systemd-libs` | `262.2-1` | `libudev=262` | udev crate/libudev-sys |
  | `libinput` | `1.33.1-1` | `libinput=1.33.1` | `backend_udev`/`input-sys` link dependency |

- **Transient Python note:** the Arch package transaction for `rust`/`llvm`
  pulled `python-3.14.10-1` and `llvm-lit-23.1.7-3` as dependencies; the image
  builder removes both with `pacman -Rdd --noconfirm python llvm-lit` and fails
  if `python`/`python3` remains. The recorded manifest and package lock contain
  neither.
- **Doctor pkg-config checks:** `./lab/run doctor` now requires `pkg-config`
  and all seven modules (`gbm egl glesv2 libdrm libseat libudev libinput`) and
  records their versions. `doctor-1798190698` PASS (isolation probe in the
  top-level `console.log`; toolchain/pkg-config lines in
  `doctor-1798190698/rustc/console.log`): `pkgconf=/usr/sbin/pkg-config`,
  `pc_gbm=26.3.2-arch1.1`, `pc_egl=1.5`, `pc_glesv2=3.2`,
  `pc_libdrm=2.4.134`, `pc_libseat=0.9.3`, `pc_libudev=262`,
  `pc_libinput=1.33.1`. `lab/run image` writes the same values into
  `lab/image.lock` as `pkgconfig_*` entries.
- **Smithay feature enablement:** `Cargo.toml` adds a **non-default**
  `accelerated-seam` feature enabling Smithay 0.7.1 features `backend_drm`,
  `backend_gbm`, `backend_egl`, `backend_session_libseat`, `backend_udev` and
  `renderer_gl`. `default = []` is unchanged and still pulls only
  `wayland_frontend` for the authority/worker build. No new direct dependency
  was added; compile-time `Send`/`!Send` assertions use local macros
  (`assert_impl!`/`assert_not_impl!`) rather than `static_assertions`.
  `Cargo.lock` was updated via `./lab/run fetch` (network-host fetch phase,
  `fetch-1798190435`). New resolved crates:

  | Crate | Version | Checksum prefix |
  |---|---|---|
  | `drm` | `0.14.1` | `80bc8c5c6c29` |
  | `drm-ffi` | `0.9.1` | `51a91c9b32ac` |
  | `gbm` | `0.18.0` | `ce852e998d3c` |
  | `libseat` | `0.2.4` | `6656c69b6e03` |
  | `udev` | `0.9.3` | `af4e37e9ea44` |
  | `input` | `0.9.1` | `fbdc09524a91` |
  | `gl_generator` | `0.14.0` | `1a95dfc23a2b` |
  | `libloading` | `0.8.9` | `d7c4b02199fe` |

  The feature build log (`seam-1798190720`) also compiled the transitive
  sys crates `drm-sys 0.8.1`, `gbm-sys 0.4.0`, `libseat-sys 0.2.0`,
  `input-sys 1.19.0`, `libudev-sys 0.1.4`, `io-lifetimes 1.0.11`,
  `rustix 0.38.44` and `linux-raw-sys 0.4.15`/`0.9.4`.
- **Probe and compile-time observations:** `src/backend/accelerated_probe.rs`
  is gated by `#[cfg(feature = "accelerated-seam")]` from
  `src/backend/mod.rs` and has no runtime caller. It defines a custom
  `ProbeElement: Element + RenderElement<GlesRenderer>` (external `Id::new()`,
  `CommitCounter`, damage/opaque geometry, `GlesTexture`, `SurfaceKey`/
  `SnapshotId`/generation/`WorkerEpoch` metadata, `Frame::render_texture_from_to`
  draw, `UnderlyingStorage::None`), a custom `ProbeExporter:
  ExportFramebuffer<GbmBuffer>` (`Framebuffer = GbmFramebuffer`, `Error =
  ProbeExportError`), and the aliases `WorkerAllocator = GbmAllocator<DrmDeviceFd>`,
  `WorkerExporter = GbmFramebufferExporter<DrmDeviceFd>` and
  `WorkerCompositor = DrmCompositor<WorkerAllocator, WorkerExporter,
  ProbeFrameToken, DrmDeviceFd>`. Typechecks cover `render_frame`, `queue_frame`,
  `frame_submitted`, `commit_frame`, `RenderFrameResult::needs_sync/is_empty`,
  `import_dmabuf`, `import_memory`, `DrmDevice::new`, `DrmDeviceFd`,
  `DrmSurface`, `DrmEvent::VBlank/Error`, `LibSeatSession::new`,
  `Session::is_active`, `UdevBackend::new/device_list` and `UdevEvent`.
- **Observed `Send`/`Sync` facts** (compile-time assertions in the probe against
  pinned Smithay 0.7.1; source paths relative to
  `smithay-0.7.1/src/`):
  - `GlesRenderer` is `!Send` and `!Sync` — `_not_send: PhantomData<*mut ()>`
    (`backend/renderer/gles/mod.rs:313-314`).
  - `LibSeatSession` is `!Send` and `!Sync` — holds
    `Weak<LibSeatSessionImpl>` while the impl contains `RefCell<Seat>` and
    `RefCell<HashMap<...>>`; the notifier holds `Rc`
    (`backend/session/libseat.rs:30-58`).
  - `DrmDeviceFd` is `Send + Sync` — ref-counted `Arc<InternalDrmDeviceFd>`
    (`backend/drm/device/fd.rs:41-43`); asserted by the probe.
  - `DrmDevice` is `Send + Sync` — **empirical compile-time observation in
    pinned 0.7.1**, not a documented upstream guarantee. No explicit
    `unsafe impl`/upstream send test was found in
    `backend/drm/device/mod.rs:112-120`; treat as observed for this pinned
    version, not an API promise.
  - `ProbeElement` and `ProbeFrameToken` are `Send + Sync`; `WorkerAllocator`,
    `WorkerExporter` and `WorkerCompositor` are `Send`.
- **Linkage/scope:** feature test binaries resolve only `libc`,
  `libgcc_s` and `ld-linux` (`shell-1798190796`); Smithay loads EGL via
  `dlopen` at runtime, so no EGL/GBM/DRM/libseat/libudev/libinput `NEEDED`
  entries appear and no host libraries are linked. The probe is **compile-only**;
  no runtime GL/DRM/EGL/seat initialization, nested/software-GL worker or
  GPU/DRM evidence exists yet. See `docs/contracts.md` §12 and `docs/evidence.md`.

### M2 step (a) software-GL worker observations (`333e6d4`)

- **No image or lockfile change:** the image remains
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m2` (id `sha256:20019923…`, 190
  packages, Mesa `1:26.3.2-1`, no python/`llvm-lit`) and `Cargo.lock` is
  unchanged. The `accelerated-gl` feature only selects the feature-gated
  worker module and implies `accelerated-seam`.
- **Feature mapping:** `Cargo.toml` adds the non-default
  `accelerated-gl = ["accelerated-seam"]` feature, adding no direct dependency
  and leaving `default = []`/the authority build unchanged. Because
  `accelerated-seam` already enables Smithay 0.7.1 `backend_drm`, `backend_gbm`,
  `backend_egl`, `backend_session_libseat`, `backend_udev` and `renderer_gl`,
  the worker uses public Smithay paths without a fork:
  `smithay::backend::egl::display::EGLDisplay`,
  `smithay::backend::egl::native::EGLSurfacelessDisplay`,
  `smithay::backend::egl::context::{EGLContext, GlAttributes,
  PixelFormatRequirements}`, `smithay::backend::renderer::gles::{GlesRenderer,
  GlesTexture}`, `ImportMem::import_memory`, `Offscreen::create_buffer`,
  `Frame::render_texture_from_to`, `ExportMem::copy_framebuffer`/`map_texture`
  and `TextureFilter::Nearest`.
- **Observed EGL surfaceless/llvmpipe behavior (empirical, pinned Mesa
  `1:26.3.2-1`):** in the bounded container with no `/dev/dri`, no display
  socket and `--network=none`, setting `EGL_PLATFORM=surfaceless`,
  `LIBGL_ALWAYS_SOFTWARE=1`, `GALLIUM_DRIVER=llvmpipe`, `LP_NUM_THREADS=2` and
  `MESA_SHADER_CACHE_DISABLE=true` before EGL init lets
  `EGLDisplay::new(EGLSurfacelessDisplay)` (`EGL_MESA_platform_surfaceless`) and
  `GlesRenderer::new` initialize successfully. Configless `EGLContext::new`
  succeeded in this image; the `new_with_config` fallback
  (`hardware_accelerated: Some(false)`) was not needed. This validates the
  software EGL path only; no hardware EGL/GBM/DRM device was opened.
- **Observed Fourcc/format/readback behavior (empirical, Smithay 0.7.1):**
  `Fourcc::Xrgb8888`/`Argb8888` map to Smithay's `BGRA_EXT` texture path and
  little-endian `[B,G,R,A]` authority bytes match the output file byte order
  with no conversion. A 1x1 exact XRGB background texture scaled to 320x240
  reproduces the software oracle bytes (a clear color does not).
  `copy_framebuffer(..., Fourcc::Xrgb8888)` readback rows already match the
  output's top-to-bottom row order with no flip, and output alpha is forced to
  `0xFF`. `Argb8888` blending was not byte-exact tested. These are observations
  against the pinned versions and must be re-audited on a pinned update.
- **Scope/non-claims:** software llvmpipe surfaceless GL only; no hardware
  acceleration, DRM/KMS scanout, device-loss/fence evidence, seat/input or
  R2/R3 claim. See `docs/contracts.md` §13 and `docs/evidence.md`.

### M2-drm guest lab and VKMS/virtio-gpu qualification (`c18a0aa`, `846f1fe`)

- **Image pin:** `pikes-lab-omarchy:4.6.3-arch2026-12-20-m2-drm`, id
  `sha256:2091d47ba2ff8a729145baad422e417593a34fa7729381a7ebf5710f883d6441`,
  base `archlinux@sha256:ff915a70e9b20e35d4bd0b596df4d5955ad252c3df03b9fcc8f71890ea5ae334`,
  Arch snapshot `2026/12/20`, Rust `1.100.1`, Omarchy `v4.6.3` commit
  `470ba00c2fc246eaa5903863d9a81c48225687e1`, 223 packages, `packages_sha256
  b56d0248c590beffeab73aa1f5ea4b40143e46d5c7c17b1fc4ff1fc85d16d38c`
  (`image-1798204237`). `PIKES_PACKAGES` appends `qemu-system-x86 qemu-img
  qemu-hw-display-virtio-gpu qemu-hw-display-virtio-gpu-pci cpio`; observed
  `qemu-system-x86_64 --version` and `qemu-img --version` banner `11.1.4`
  (package `11.1.4-1`). `doctor` requires the QEMU binaries and `cpio` and
  asserts `/dev/kvm=absent` in the bounded container.
- **Guest artifacts and pins (`lab/guest.lock`, `guest_format=1`):** built by
  `./lab/run drm-image` from pinned Arch snapshot packages `linux
  7.3.9.arch1-1` (`kernel_release=7.3.9-arch1-1`) and static `busybox
  1.36.1-4`; cached under `lab/.state/guest/`:

| Artifact | Value / pin |
|---|---|
| `vmlinuz` | `kernel_image_sha256 39a4c5b07638dd350a45afdf6745d7fda740d0f9b5ef0e264f116152de82698c` |
| `initramfs.cpio.zst` | `initramfs_sha256 db854a56ee1906fcfdc804b460f8d4c3de6b247dc0300d12f94b16c0b44d209c`, 1,061,725 B, deterministic newc+zstd |
| `kernel-config.txt` | `kernel_config_sha256 7d891bc5b91b213759354f3feaec39d3c0229a730eca6d64f8ece1d448a45d25`; `CONFIG_DRM_VKMS=m`, `CONFIG_DRM_VIRTIO_GPU=m`, `CONFIG_UDMABUF=y`, `CONFIG_DMABUF_HEAPS(_SYSTEM)=y`, `CONFIG_NET_9P(_VIRTIO)=m` |
| `packages.txt` | `packages_sha256 e4ed04728b3fea0869d2c8b3bfc28147d928ff4f29118d4e89e5f7ef453d4816` |
| `builder_script_sha256` | `d164a6005c644e6cc30e1ac5c0410e6c9d0aba9063cc6b7327b7b029196a3433` |
| `guest_modules` | 10 `.ko` (updated 2026-12-26 for D50): `vkms`, `virtio_dma_buf`, `virtio-gpu`, `netfs`, `9pnet`, `9p`, `9pnet_virtio`, `uinput`, `ttm`, `drm_ttm_helper` |

  **Guest artifact refresh (2026-12-26, D50):** same pinned packages/snapshot
  (`linux 7.3.9.arch1-1`, `busybox 1.36.1-4`, `arch_snapshot 2026/12/20`),
  rebuilt by `./lab/run drm-image --force` (`drm-image-1798254398`) with the
  builder image `pikes-lab-omarchy:4.6.3-arch2026-12-20-m3-layer` (id
  `sha256:dced8cf0...`), builder script sha
  `c9fb068ec2ba7d0a5180ee649c9723aa98af3591239d5f7698bac6ac6fd9c3de`: module
  closure adds `drivers/input/misc/uinput.ko` (kernel config already had
  `CONFIG_INPUT=y CONFIG_INPUT_EVDEV=y CONFIG_INPUT_UINPUT=m`); new
  `initramfs_sha256`
  `4f880eb15e5808ac861f9f449f8c9a4c9297d687215162527ff7377ac0970e` (1,070,550
  B, replaces `db854a56...`/1,061,725 B); `vmlinuz` and `kernel-config.txt`
  pins unchanged; init creates `/dev/input` and reports
  `node_uinput=present`. `virtio-input` was not needed/added.

  `./lab/run drm-court` re-verifies authoring pins/hashes and config symbols,
  stages the current `--features drm-court` binary + `ldd` closure (`libc`,
  `libgcc_s`, `ld-linux`) on a read-only 9p share, and boots QEMU TCG
  (`-accel tcg`, `-smp 2 -m 512M`, `-device virtio-gpu-pci,xres=320,yres=240`,
  `-net none`, `/dev/kvm` absent from container). Guest devices observed:
  `/dev/dri/card0` (vkms), `/dev/dri/card1` + `/dev/dri/renderD128`
  (virtio_gpu), `/dev/udmabuf`, `/dev/dma_heap/system`.
- **Observed capability matrix (`drm-court-1798205229`, probe-only, synthetic
  virtual-kernel, guest 4 s, serial 12,599 B, `ok=96 unsupported=9 failed=0`):**

| Capability | VKMS `card0` | virtio-gpu `card1`/`renderD128` |
|---|---|---|
| Driver / master | `vkms` primary, master=yes, `WRITEBACK-1` + `VIRTUAL-1` | `virtio_gpu` primary + render node, master=yes on card1 |
| Atomic / planes | universal planes + atomic; `TEST_ONLY` invalid→EINVAL, valid→commit; plane 35 formats `AR24,AB24,BA24,RA24,XR24,XB24,RG24,BG24` (IN_FORMATS 33/1) | atomic; plane 35 only `XR24`; no `addfb2_modifiers` |
| Page-flip / vblank / sequence | atomic + legacy `FLIP_COMPLETE`, vblank, `CRTC_GET_SEQUENCE`, `OUT_FENCE_PTR`, `IN_FENCE_FD` | atomic + legacy `FLIP_COMPLETE`, vblank, `CRTC_GET_SEQUENCE`, `OUT_FENCE_PTR`, `IN_FENCE_FD` |
| Writeback / CRC | writeback connector present, exact pixel match (`AR24,XR24,AB24,XR48,AR48,RG16`); **no `CRC_SOURCE`** | no writeback connector (`UNSUPPORTED`); **no `CRC_SOURCE`** |
| Syncobj | binary/timeline advertised=0, create **`EOPNOTSUPP`** | binary + timeline supported (`syncobj=1 syncobj_timeline=1`; create/signal/query/wait/export/import; imports DRM out-fence) |
| PRIME / dma-buf | imports/exports udmabuf and `dma_heap/system`; imports virtio-gpu export; dma-buf sync_file export/import OK | exports/imports virtio-gpu; **PRIME import of udmabuf and `dma_heap/system` `ENODEV`**; render-node `UNIX_MASTER`/atomic caps `EACCES` |
| Cross-driver | `vkms→virtio_gpu` `ENODEV` | `virtio_gpu→vkms` OK |

  Additional gaps observed: vgem module absent (`module_absent_not_loaded`);
  `dma_heap` only `system`; future timeline-point
  `SYNCOBJ_HANDLE_TO_FD` returns `EINVAL` (alternative pending VKMS out-fence as
  `IN_FENCE` verified in the court); cross-device `vkms out-fence → virtio_gpu
  syncobj` import OK; VKMS writeback `target_pixel_bgr` matched source. These
  are pinned virtual-driver observations, not universal statements about
  hardware drivers. Court details are in `docs/evidence.md` and
  `docs/contracts.md` §14–§15; all evidence is synthetic, not physical GPU/R3.

### M1.1 real terminal application inputs (`foot`)

- **Image pin:** `pikes-lab-omarchy:4.6.3-arch2026-12-20-m3-app`, id
  `sha256:05d39d50f63fc21fb35ba9cf4e63b6f3259ec482776db999ad61e8ebf743e254`,
  base `archlinux@sha256:ff915a70e9b20e35d4bd0b596df4d5955ad252c3df03b9fcc8f71890ea5ae334`,
  Arch snapshot `2026/12/20`, Rust `1.100.1`, Omarchy `v4.6.3` commit
  `470ba00c2fc246eaa5903863d9a81c48225687e1` unchanged, 231 packages,
  `packages_sha256`
  `d40badec86a55ca65b7aefe5f2a575ad8154bc5e617a4364ac69842fe4ebc333`
  (`image-1798222968`, built via `./lab/run image`). `PIKES_PACKAGES` appends
  `foot ttf-dejavu`; observed versions: `foot 1.29.0-2` (banner `foot version:
  1.29.0 (Dec 19 2026, branch 'makepkg') +pgo +ime +graphemes
  +toplevel-tag +blur -assertions`), `fcft 3.3.3-1`, `fontconfig
  2:2.18.4-1`, `freetype2 2.15.0-1`, `graphite 1:1.3.15-1`, `harfbuzz
  15.2.0-1`, `libutf8proc 2.12.0-1`, `ttf-dejavu 2.37+18+g9b5d1b2f-8`; no
  python package, no new Cargo crates, `Cargo.lock` unchanged.
- **Observed foot startup requirements (lab + Arch PKGBUILD/foot 1.29.0 source
  inspection):** foot requires `wl_compositor >= 4`, `wl_subcompositor >= 1`,
  `wl_shm >= 1`, `xdg_wm_base >= 1`, `wl_seat >= 5`, `wl_output >= 2` and
  `wl_data_device_manager >= 3`; `wl_data_device_manager` absence is fatal
  (`no clipboard available`) even though the court performs no clipboard
  transfer. Optional globals foot does not find produce non-fatal warnings in
  the lab (`primary selection`, `XDG activation`, `fractional scaling`,
  `server-side cursors`, `xdg-toplevel-icon`, `text input/IME`). Foot creates an
  overlay subsurface and, absent `xdg-decoration`, client-side decorations; the
  court disables CSD with the normal foot option `csd.preferred=none`, so only
  the main `xdg_toplevel` commits buffers. Foot 1.29.0's `slave.c` executes the
  configured command/shell in a real PTY; no patch or fork is used.
- **Pikes minimal additions justified by that use:** `wl_data_device_manager`
  v3 object graph (`wl_data_source`/`wl_data_device` requests accepted and
  destroyed cleanly; no offers/selection/DnD transfer), expanded static basic-US
  XKB keymap text (`xkbcli compile-keymap` rc=0, 7,939 B; pinned libxkbcommon
  base/shift keysym probe in lab), and toplevel-only scene role handling
  (non-toplevel/cursor/subsurface buffer commits release buffer + complete
  callbacks without presenting top-level layers). Keymap and protocol subsets
  remain deliberately small; no full XKB database, compose/dead keys,
  multi-layout, clipboard transfer, popups or subsurface composition is
  claimed.

### M1.3 real layer-shell panel and Omarchy theme inputs (`waybar`)

- **Image pin:** `pikes-lab-omarchy:4.6.3-arch2026-12-20-m3-layer`, id
  `sha256:dced8cf0dcd063f1942be61738844e3da0339fbf002bcddc7e28955370289d9b`,
  base `archlinux@sha256:ff915a70e9b20e35d4bd0b596df4d5955ad252c3df03b9fcc8f71890ea5ae334`,
  Arch snapshot `2026/12/20`, Rust `1.100.1`, Omarchy `v4.6.3` commit
  `470ba00c2fc246eaa5903863d9a81c48225687e1` unchanged, 334 packages,
  `packages_sha256`
  `9ba7d0e91799abb7aa1d38d474563ddcbd999fac109cf5fbea11555d4f75b338`
  (built via `./lab/run image`, artifact `image-1798245575`; no python, no
  `llvm-lit`). `PIKES_PACKAGES` appends `waybar`; `yambar` was checked first
  and is **not present at the pinned Arch snapshot** (`error: target not found:
  yambar`), so the real unmodified panel fallback is `waybar 0.16.0-3`
  (banner `Waybar v0.16.0`; observed version and banner in `lab/image.lock`
  and verified by `./lab/run doctor`). Transitive panel stack observed in
  `lab/image-packages.lock`: `gtk-layer-shell 0.10.1-1`, `gtk3 1:3.24.52-2`,
  `gtkmm3 3.24.11-1`, `jsoncpp 1.9.8-1`, plus GTK/cairo/pango/gdk-pixbuf/
  dconf/dbusmenu/playerctl/libpulse etc.; existing `ttf-dejavu
  2.37+18+g9b5d1b2f-8`, `fontconfig 2:18.4-1`, `fcft 3.3.3-1` cover text
  rendering. Waybar's non-fatal private-lab warnings (no D-Bus portal/system
  bus machine-id) are expected; `waybar --version` emits a timestamped log
  line to stdout before `Waybar v0.16.0`, so lab capture extracts the stable
  `Waybar` line.
- **Observed waybar startup requirements (lab probe):** in addition to the
  existing `wl_compositor`, `wl_subcompositor` (Smithay), `wl_shm`,
  `xdg_wm_base`, `wl_seat`, `wl_data_device_manager`, `wl_output` and the new
  `zwlr_layer_shell_v1`, waybar's output detection requires
  `zxdg_output_manager_v1` (bound at v2/v3; Smithay
  `OutputManagerState::new_with_xdg_output::<SessionState>` advertises v3,
  logical position/size, name and description). It creates a top layer
  surface with namespace `waybar`, attaches NULL then commits bufferless for
  the initial configure handshake, sets keyboard interactivity `none`, some
  exclusive zone, anchor top|left|right, zero margins and size `0×24`. The
  authority accepts `attach(nil)` as bufferless and treats layer state as
  double-buffered on commit.
- **Protocol XML:** pinned in Cargo cache
  `wayland-protocols-wlr-0.3.8/wlr-protocols/unstable/wlr-layer-shell-unstable-v1.xml`
  (interface highest version 5). Pikes advertises `zwlr_layer_shell_v1` **v4**
  only and implements only the documented minimal subset (`get_layer_surface`,
  `set_size`, `set_anchor`, `set_margin`, `set_exclusive_zone`,
  `set_keyboard_interactivity`, `set_layer`, `ack_configure`, `destroy`;
  rejects `get_popup`; no `set_exclusive_edge`/v5, no popups, no IME).
  `src/session/wayland.rs` imports server types through
  `smithay::reexports::wayland_protocols_wlr`; `tests/common/mod.rs` and
  `tests/layer_shell.rs` use the same pinned 0.3.8 crate as a client dev-
  dependency (already in `Cargo.lock`, offline cached).
- **Pinned Omarchy theme input:** actual sparse fixture file
  `/usr/share/omarchy/themes/tokyo-night/colors.toml` (not synthesized):
  `background = "#1a1b26"`, `foreground = "#a9b1d6"`, `accent = "#7aa2f7"`.
  Authority `--theme PATH` uses the bounded three-key parser
  (`src/core/theme.rs`, ≤64 KiB/1024 lines, exact `#RRGGBB`; no shell/TOML
  engine; fallback default on missing/malformed) and passes the derived XRGB
  background to `pikes worker --background`; `lab/theme_panel_config.sh` is
  the POSIX `sh`+`awk` fixture adapter generating static waybar config/style
  from the identical three keys. No full theme database, asset, font/icon
  engine, shell theme IPC or Quickshell/Hyprland compatibility is claimed.
- **Observed layer/theme lab facts:** real waybar panel and real unmodified
  `foot 1.29.0-2` coexist on the single fixed 320×240 headless output: top
  panel maps at `(0,0,320,24)` with exclusive zone 24 and usable area
  `(0,24,320,216)`; `foot` tiles at `(0,24,320,216)`; exact theme pixel
  regions: center top band `x=100..220,y=0..24` = `#1a1b26`, ≥200 accent
  `#7aa2f7` pixels in `x=0..80,y=0..24`, ≥200 foreground `#a9b1d6` pixels in
  `x=250..320,y=0..24`; workspace-2 empty area all exact root `#1a1b26`.
  Idle and active (`restore_pause`) worker SIGKILL restore byte-exact panel +
  terminal frames with unchanged panel/foot PIDs and both accepted
  connections; post-recovery typed PTY proofs `ef`/`gh`; clean teardown. See
  `docs/evidence.md` and `docs/contracts.md` §23.
- **Non-claims:** waybar is the only real layer-shell panel tested at M1.3 and
  foot the only real terminal at that milestone; no GTK shell, Quickshell/
  Hyprland IPC, popups/IME/input-method, layer-shell v5/exclusive-edge, output
  selection/removal/`closed`, multi-output/hotplug, physical GPU/DRM/seat/
  logind/lock, broad app or theme compatibility. Guest DRM courts remain
  synthetic virtual-kernel evidence; the full 100k extended campaign was not
  rerun for this increment.

### M1.5 native Omarchy adapter and real Quickshell shell slice inputs (`quickshell 0.3.2-1`)

- **Image pin:** `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell`, id
  `sha256:6d8af2364b78cb2f99ea2b384d88fe053f212f5201ff28bfe2a16c8109ad9356`,
  base `archlinux@sha256:ff915a70e9b20e35d4bd0b596df4d5955ad252c3df03b9fcc8f71890ea5ae334`,
  Arch snapshot `2026/12/20`, Rust `1.100.1`, Omarchy `v4.6.3` commit
  `470ba00c2fc246eaa5903863d9a81c48225687e1` unchanged, 358 packages,
  `packages_sha256`
  `6211d54da216e8d03b68b70bc39cf00be726f9770865f53c580e8f9b8c553c2e`
  (built artifact `image-1798257119`; **no python**, no `llvm-lit`).
  `PIKES_PACKAGES` appends `quickshell`; pacman resolves the pinned Qt6/QML/
  PAM/polkit closure at the snapshot (no Qt or Quickshell source build, no new
  Cargo crate/`Cargo.lock` change).
- **Observed package/CLI facts:** `quickshell 0.3.2-1`,
  `quickshell --version` first line `Quickshell 0.3.2 (revision , distributed
  by Arch Linux)`; QML modules at `/usr/lib/qt6/qml/Quickshell` (including
  `Io` with `Process`/`SplitParser`/`FileView`, `Wayland` with
  `WlrLayershell`/`WlrLayer`/`WlrKeyboardFocus`, `ShellRoot`, `Variants`);
  `qt6-base 6.12.1-2`, `qt6-declarative 6.12.1-1`, `qt6-wayland 6.12.1-1`,
  `qt6-svg 6.12.1-1`, `qt6-translations 6.12.1-1`, `pam 1.7.3-1`,
  `polkit 128-2`, `libpipewire 1:1.6.12-1`, `cpptrace 1.0.4-2`, `jemalloc
  1:5.4.0-1`, `libxcb 1.17.0-1` (+ xcb/qml/transitive packages) observed in
  `lab/image-packages.lock`; version/banner/QML dir recorded in
  `lab/image.lock` and checked by `./lab/run doctor`. At runtime Quickshell
  prints one non-fatal warning: `Quickshell was built against Qt 6.12.0 but
  the system has updated to Qt 6.12.1 without rebuilding the package`; the
  process still ran and rendered the slice in the court. This is reported
  honestly as the pinned package state, not patched or hidden.
- **Observed lab minimum for real Quickshell slice:** running
  `quickshell -p lab/omarchy-slice` with `QT_QPA_PLATFORM=wayland`,
  `QT_QUICK_BACKEND=software`, private `HOME`/XDG dirs and no session bus maps
  a real layer-shell panel (`namespace=pikes-omarchy-slice`, top, anchors
  top|left|right, 320x24, exclusive zone 24, usable area `(0,24,320,216)`) on
  the existing Pikes globals (`wl_compositor`, `wl_shm`, `xdg_wm_base`,
  `wl_seat`, `wl_output`, `zwlr_layer_shell_v1` v4, `zxdg_output_manager_v1`,
  minimal data-device object graph); no new Wayland globals were required.
  The slice reads real authority state via `pikes omarchy-adapter --watch` and
  switches workspace via QML `MouseArea` -> `Quickshell.execDetached` adapter
  command; it is not the fixture `shell/shell.qml` or its plugin/IPC system.
  See `docs/contracts.md` §28, D52 and `docs/evidence.md`.
- **Non-claims:** one Pikes-authored minimal QML bar slice, one fixed headless
  software output, no full Omarchy shell/plugin/`omarchy-shell` IPC/Hyprland
  IPC/PAM UI/physical GPU/input/seat/portal/clipboard/idle/notifications/
  XWayland compatibility.
- **Pre-RC hardening upstream impact:** none. The non-default `lab-hooks = []`
  Cargo feature adds no crate and `Cargo.lock` is unchanged; trusted input
  source identity reuses existing `rustix` `SO_PEERCRED` + `/proc/<pid>/exe`
  (no new dependency); the presenter failure-rate budget is pure fixed-ring
  Rust; module extraction reuses existing crates. Footprint stripping in
  `./lab/run footprint` uses the image's existing `strip` (binutils, already
  present through the pinned `gcc` package), not a new pin. Image
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell` and pinned inputs
  are unchanged.

### D124 real clipboard utility inputs (`wl-clipboard 1:2.3.0-1`)

- **Image pin:** primary tag
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell-wlclipboard`, id
  `sha256:bb5a270ec4286621e8ffee5c33c520d7f9fe4ceb0984e5cd10ca39e74ed4a139`,
  base `archlinux@sha256:ff915a70e9b20e35d4bd0b596df4d5955ad252c3df03b9fcc8f71890ea5ae334`,
  Arch snapshot `2026/12/20`, Rust `1.100.1`, Omarchy `v4.6.3` commit
  `470ba00c2fc246eaa5903863d9a81c48225687e1` unchanged, 359 locked packages
  (`lab/image-packages.lock` sha256
  `cf8288e75b5f095abe34ffd7097899951b8efaa534c06416fb87edf28c314f2d`).
  `PIKES_PACKAGES` appends `wl-clipboard`; observed version `1:2.3.0-1`, banner
  `wl-clipboard 2.3.0` (the pinned snapshot ships 2.3.0 rather than 2.2.1),
  binaries `wl-copy`/`wl-paste` with no Python package; `lab/image.lock` and
  `./lab/run doctor` record/verify the version, banner and binaries. Built
  with `./lab/run image` in the explicit bounded network phase.
- **Compat layer:** rebuilt from the new base in the explicit bounded network
  phase by `./lab/run compat-image --force` (`compat-image-1798419323`): tag
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell-wlclipboard-compat-hyprland0.57.2`,
  id `sha256:c0bba3291b3d15721bec598f72b3acb9a74143533d7db5ded2c75beaa414b3dd`,
  `hyprland 0.57.2-5` (pinned packages/lock unchanged apart from base);
  `lab/hyprland.lock`/`lab/hyprland-packages.lock` updated.
- **Observed compatibility use:** pinned Omarchy clipboard plugin invokes
  `wl-paste --type text|image --watch capture.sh ...` (`Clipboard.qml:453,465`),
  `wl-paste --list-types`/`--type` (`capture.sh:32,137,143`) and `wl-copy`
  (`persist.sh:17,24`). `wl-paste --watch` requires a data-control manager;
  Pikes D124 advertises `zwlr_data_control_manager_v1` v2 +
  `ext_data_control_manager_v1` v1 only with an explicit fail-closed
  `--trusted-data-control` executable allowlist sharing the same
  `SelectionState`; WLR data-control client protocol subset is in-tree
  `wayland-protocols-wlr` and ext data-control in pinned
  `wayland-protocols` (`Cargo.lock` unchanged, no new crate). Real pinned
  `wl-copy`/`wl-paste`/`--watch` are staged into the guest runtime and
  exercised in `nested-court-1798419486` and the bounded container
  `clipboard-court-1798420019`; stock Omarchy plugin/Quickshell shell
  execution remains unverified.
- **Non-claims:** no clipboard history/sync/AI/manager, no DnD, no payload
  storage/logging; the allowlist is an executable/uid trust policy, not a
  sandbox against a compromised same-uid allowlisted binary.

### D134 optional pinned Chromium browser layer (`chromium 159.0.8154.112-1`)

- **Optional browser image layer:** built from the pinned primary
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell-wlclipboard`
  (`sha256:bb5a270ec4286621e8ffee5c33c520d7f9fe4ceb0984e5cd10ca39e74ed4a139`)
  at Arch snapshot `2026/12/20` in the explicit bounded network phase
  (`./lab/run browser-image --force`, `lab/browser_image.sh`,
  `browser-image-1798461372`, 11 s, peak 753,729,536 B, oom_kill=0): tag
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell-wlclipboard-browser-chromium159.0.8154.112`,
  id `sha256:b5ca6518757d4a1892ca777984dbe000cfed02ab8350d16dfed7396c53617fb8`.
  Pacman installs only the `chromium` closure: 10 packages added over the
  359-package primary image (369 total): `chromium 159.0.8154.112-1`,
  `libva 2.24.1-1`, `libxslt 1.1.45-5`, `libxss 1.2.5-1`, `minizip 1:1.4-1`,
  `nspr 4.41-1`, `nss 3.135-1`, `openh264 2.7.0-1`, `simdutf 9.3.3-1`,
  `ttf-liberation 2.1.5-2`. No source build, no Python (script removes/verifies
  absence), no new Cargo dependency. Primary `PIKES_IMAGE_TAG`/`lab/image.lock`,
  `lab/image-packages.lock`, and the compat Hyprland pins are unchanged.
- **Pinned inputs/receipts (`lab/browser.lock`, `lab/browser-packages.lock`):**
  `chromium_version=159.0.8154.112-1`, observed version line
  `Chromium 159.0.8154.112 Arch Linux`; `/usr/bin/chromium` wrapper sha256
  `eaed39c36bdf6ff6ff23f9f5215aaab017e59723b96f27f7fcd5e0be833a172b`
  (16 KiB), core `/usr/lib/chromium/chromium` sha256
  `60f2ca04931f7dd6dd7966d92c9ac54cd45f1aa1f1e348f0bd92337915c1807f`
  (328 MiB; `/usr/lib/chromium` total 423 MiB); `builder_script_sha256`
  `8f4dacb42bc203da9ddc63da6ed0da47e6c1e90d02279452d4d69808afcda4fa`;
  package receipt sha256 `c9cfe182…`, browser-package summary sha256
  `49932d53…`. Recents/fonts remain system-only; no live/latest fetch beyond
  the pinned snapshot.
- **Observed bounded result:** `./lab/run browser-court` runs the real
  unmodified Chromium process on Pikes software-headless in the offline
  bounded container (`browser-court-1798462657` PASS 9/9, 5,875 ms, peak
  158,650,368 B, oom_kill=0) with a deterministic local `file://` page
  (`tests/fixtures/chromium_page.html`), 320x240 output/window, targeted
  capture/input and worker SIGKILL recovery; see `docs/contracts.md` §45,
  D134/D135 and `docs/evidence.md`.
- **Non-claims:** one fixed local file page at 320x240 software-headless
  only; not Firefox/Electron, not a general browser/desktop/video/Web-Store/
  GPU/DRM/physical-presentation or physical-input claim. `--no-sandbox` and
  `--test-type` are test-only flags required by the bounded cap-drop/no-new-
  privileges container and a Chromium test-mode infobar; neither is a
  production Pikes configuration.

### D68 differential compatibility reference inputs (`hyprland 0.57.2-5`)

- **Optional reference image layer:** built from the pinned primary
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell`
  (`sha256:6d8af236…`) at snapshot `2026/12/20` in the explicit bounded
  network phase (`./lab/run compat-image`, `lab/hyprland_image.sh`): tag
  `pikes-lab-omarchy:4.6.3-arch2026-12-20-m1.5-quickshell-compat-hyprland0.57.2`,
  id `sha256:a7c5b81120956684eebed5148195482ef3af6e75f6dc095ded0acb1130a86341`.
  Pacman resolves a 34-package closure (~59.6 MiB download) at the snapshot
  (no source build, no new Cargo dependency, no Python). Primary
  `PIKES_IMAGE_TAG`/`lab/image.lock` and immutable guest artifacts/
  `lab/guest.lock` are unchanged.
- **Pinned packages (`lab/hyprland.lock`, `lab/hyprland-packages.lock`):**
  `hyprland 0.57.2-5`, `aquamarine 0.16.0-1`, `hyprutils 0.14.5-1`,
  `hyprlang 0.6.8-5`, `hyprwire 0.3.1-3`, `hyprcursor 0.1.14-1`,
  `hyprgraphics 0.8.0-1`, `hyprland-guiutils 0.2.2-8`, `wayland-utils
  1.3.0-1`, `grim 1.5.0-2`, `seatd 0.9.3-1`, `mesa 1:26.3.2-1`, `libdrm
  2.4.134-1`, `libinput 1.33.1-1`, `libglvnd 1.7.1-1`, `systemd-libs
  262.2-1`, `foot 1.29.0-2`; `hyprland_binary_sha256=ea127b5f57f4adc41b9a4151033042107300e9292cd21f95d05b007ef33af4a4`,
  `hyprctl_binary_sha256=8c3910b23834c2092294657b2250262b36333a1b2ea85e2e427167f9a82240c9`.
  Observed version line: `Hyprland 0.57.2 built from branch v0.57.2 at commit
  11cbc6c577b84ffb1edf4df3fc5b6128c3ae6947 clean (VERSION: bump to 0.57.2).`
- **Source/metadata audit (bounded lab, public upstream source):** Hyprland
  `src/main.cpp` has no `--headless` flag (options include `-c/--config`,
  `--socket`, `--wayland-fd`, `--safe-mode`, `--systeminfo`,
  `--i-am-really-stupid`, `--verify-config`, `--version`, `--version-json`,
  `--locked-cmd`); Omarchy `test/headless` starts a nested Hyprland inside an
  existing Wayland session via `hl.dsp.exec_cmd` and `hyprctl output create
  headless HEADLESS-1`. Aquamarine `v0.16.0` backends are `headless`
  (mandatory), `drm` (if available) and `wayland` (fallback); headless reports
  `drmFD()`/`drmRenderNodeFD()` as `-1` and has no allocator, while
  `CBackend::start()` needs a primary allocator created from a DRM fd
  (`CGBMAllocator`) unless the NULL backend is used. Observed strings in
  `libaquamarine.so.15`: `libseat: failed to open a seat`, `Cannot open
  backend: no allocator available`, `DRM Backend failed`, `No backend could
  be opened`.
- **Observed bounded result:** unprivileged container cannot start it (no
  `/dev/dri`, seatd socket, logind or parent Wayland; `CBackend::create()
  failed!`, exit **134**). The disposable QEMU TCG guest run (pinned kernel
  `7.3.9-arch1-1`, 1024 MiB, no KVM/network) starts real
  unmodified Hyprland on virtio-gpu `card1`/`Virtual-2` (320×240, VKMS
  `card0` enumerated) with Mesa `llvmpipe (LLVM 23.1.5, 128 bits)` via
  `kms_swrast` + `AQ_NO_MODIFIERS=1` and guest-local root-run `seatd`;
  enumerates 73 Wayland globals via real `wayland-info`, maps real `foot
  1.29.0-2`, and captures a real 320×240 PNG with `grim 1.5.0-2`. Contract and
  evidence are in `docs/contracts.md` §35, D68 and `docs/evidence.md` (fresh
  `compat-court-1798311480`). This is synthetic guest DRM/software GL, not
  physical GPU/seat or Omarchy shell execution.
- **Non-claims:** no Omarchy shell/plugins/config/IPC/Xwayland execution; no
  physical GPU/DRM/KMS/scanout; no `/dev/kvm`; no host seat/logind/PAM; no
  performance equivalence claim.

### Cargo dependencies (all locked in `Cargo.lock`)

| Crate | Version | Checksum (sha256 prefix) | Notes |
|---|---|---|---|
| `smithay` | 0.7.1 | `ceb642472a691bf1bd765ec0373f82bbaf45e0f9437be27bf3daa1e7d1ddd05d` | `default-features = false`, default build features `["wayland_frontend"]` only; non-default `accelerated-seam` enables `backend_drm`, `backend_gbm`, `backend_egl`, `backend_session_libseat`, `backend_udev`, `renderer_gl` |
| `wayland-server` | 0.31.14 | `0dde9c29be0f723a573977de51ee455bf3dfa03652730a74f9dd3b337e374d75` | server API |
| `wayland-protocols` | 0.32.8 | `779075454e1e9a521794fed15886323ea0feda3f8b0fc1390f5398141310422a` | server + client features (client only for tests) |
| `wayland-client` | 0.31.14 | `645c7c96bb74690c3189b5c9cb4ca1627062bb23693a4fad9d8c3de958260144` | dev-dependency |
| `wayland-protocols-wlr` | 0.3.8 | already in `Cargo.lock` (Smithay transitive) | M1.3 dev-dependency with `features = ["client"]` for real layer-shell test fixtures; production server types via `smithay::reexports::wayland_protocols_wlr`, cached offline; no new production crate |
| `wayland-backend` | 0.3.17 | `38a91b4eaddff87b1cd1074985e3713da4af2c49742d1b356b2c01670a67a078` | pure-Rust backend; `use_system_lib` is not enabled in `Cargo.toml` |
| `wayland-sys` | 0.31.11 | `d8eab23fefc9e41f8e841df4a9c707e8a8c4ed26e944ef69297184de2785e3be` | present through `wayland-protocols`/`smithay`; see hypothesis H2 |
| `rustix` | 1.1.7 | `78fc28619c8989d5a51b5e9d2aa50debdfbb0ede0659b117f31a1bf800072f51` | features: fs, mm, net, pipe, process, event, time, system |
| `calloop` | 0.14.5 | `43b32313e937c8721c9d17ee9bf60699a6402b4b7c2cb6ac1bee0ffcaa4b4e5e` | present transitively via Smithay; Pikes' authority loop uses `rustix::event::poll` directly |
| `memmap2` | 0.9.12 | `6b0ca1155a9ecc25aa12e8313a119f32edf0255fea2f44839c4ac0a12b2ac157` | used by Smithay SHM pool |
| `tracing` | 0.1.45 | `9261c4c33832b1ab2d4467efefbcb48b616461db0bc85dbbb398ef8058d71e77` | compiled as a Smithay dependency; Pikes does not yet emit structured tracing events |
| `xkbcommon` | 0.8.0 | `8d66ca9352cbd4eecbbc40871d8a11b4ac8107cfc528a6e14d7c19c69d0e1ac9` | compiled as a Smithay dependency; no input/seat code exists yet |
| `libc` | 0.2.192 | `8cccbe505377` | already in `Cargo.lock`; optional non-default `drm-court = ["dep:libc"]` (no new crate fetch); direct DRM ioctl/syscall FFI in the feature-gated guest probe/court only |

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
| `staging/ext-idle-notify/ext-idle-notify-v1.xml` | `ext_idle_notifier_v1` v2 | **SUPPORTED bounded authority subset (D154, D233)** (v2 global with `get_idle_notification` + `get_input_idle_notification`, 16/4 managers, 64/16 notifications) |
| `unstable/idle-inhibit/idle-inhibit-unstable-v1.xml` | `zwp_idle_inhibit_manager_v1` v1 | **SUPPORTED bounded authority surface-bound subset (D233)** (v1 global, 16/4 managers, 64/16 inhibitors, live same-connection visible-surface semantics, release re-arms fresh timeout) |
| `wayland-protocols-wlr-0.3.8/wlr-protocols/unstable/wlr-layer-shell-unstable-v1.xml` | `zwlr_layer_shell_v1` v5 in XML | M1.3 advertises only **v4** minimal panel subset; v5 `set_exclusive_edge`/popups/IME NOT IMPLEMENTED |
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
| DRM composer / exporter seam | `DrmCompositor<A: Allocator, F: ExportFramebuffer<A::Buffer>, U, G: AsFd + Clone>` (`backend/drm/compositor/mod.rs:1046-1095`); `render_frame` requires `R: Renderer + Bind<Dmabuf>` and `E: RenderElement<R>` (`:1684-1695`); `queue_frame`/`commit_frame`/`frame_submitted` (`:2433,2479,2604`); `GlesRenderer` is `!Send` (`backend/renderer/gles/mod.rs:313-314`); `LibSeatSession` is process-local (`backend/session/libseat.rs:30-58`). `UnderlyingStorage` and `ExportBuffer` accept only Wayland or allocator buffers, and `DrmCompositor` rejects memory-backed elements (`backend/renderer/element/mod.rs:101-109`; `backend/drm/exporter/mod.rs:23-40`; `backend/drm/compositor/mod.rs:334-347`). | **Full audit is in `docs/smithay-seam.md`.** Key observed constraints: the renderer/DRM/seat state is worker-owned (not `Send`/handoff-able), scanout evidence comes from vblank/page-flip events consumed by the worker, and authority-owned dmabufs have no public zero-copy direct-scanout path without a `WlBuffer` or allocator shim. M2 Step 0 (`c8b68d2`) adds a **compile-only** probe (`src/backend/accelerated_probe.rs`, non-default `accelerated-seam` feature) that typechecks this seam and asserts `GlesRenderer !Send/!Sync`, `LibSeatSession !Send/!Sync`, `DrmDeviceFd Send+Sync` and empirically `DrmDevice Send+Sync`; runtime behavior remains an open M2 experiment (decision D15/D25; hypothesis H3). |

### Not yet inspected deeply (explicit gaps)

- `DrmCompositor` plane allocation, exporter limitations, rendering/scanout
  completion evidence, leasing/retiring scanout on worker death, and whether a
  native resource-backed render element can be built with public APIs: source
  audit recorded in `docs/smithay-seam.md`; compile-only seam probe in
  `src/backend/accelerated_probe.rs` (`c8b68d2`); **no runtime/executable
  prototype** yet.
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

### 3.1 Prior art note: Arcan (2017) crash-resilient compositing

Arcan's 2017 "Crash-Resilient Wayland Compositing" work is recorded here as
honest prior art: Pikes does **not** claim to have invented compositor crash
recovery. Pikes's distinction is narrower and architectural — a persistent
deterministic session authority owning accepted connections, scene/focus/security;
replaceable presentation workers; epoch-fenced resources and bounded recovery;
fail-closed session locking; and reproducible bounded courts — and, for P0, a
separate session supervisor whose emergency fallback only runs from a
confirmed-unlocked unrecoverable authority while locked/uncertain sessions
return to trusted authentication. No Arcan code or runtime is used, and no
compatibility with Arcan/Arcan's shmif or Hyprland is claimed. The current
positioning statement, layer ownership and claim scope are recorded in
`docs/positioning.md`; the version-pinned Laboratory and Target compatibility
contracts are in `docs/compatibility-profile.md` (drop-in compatibility is a
target until achieved; D61).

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
  gate G4 remains open for the full fixture shell/plugin/Hyprland integration.
  At M1.5 `./lab/run omarchy` is now an alias for `./lab/run omarchy-court`,
  which runs a Pikes-authored minimal real-Quickshell 0.3.2 QML slice + native
  adapter + real foot terminals; this does not claim fixture `shell.qml`,
  plugin, `omarchy-shell` IPC or Hyprland compatibility.

## 5. Hypotheses (not yet proven)

- **H1 (pure-Rust backend):** `wayland-backend`'s Rust implementation is the
  active client/server backend with `smithay`'s `wayland_frontend` feature and
  no `use_system_lib`. `Cargo.toml` does not enable `use_system_lib`, and the
  server/client paths used compile; however, transitive feature resolution has
  not been exhaustively audited (`cargo tree -e features` was not run).
- **H2 (wayland-sys presence):** `wayland-sys 0.31.11` appears in the lockfile
  through protocol crates. `ldd` on the M2 feature test binary and authority
  feature binary (`shell-1798190796`) shows only `libc`, `libgcc_s` and
  `ld-linux`; EGL/GBM/DRM/libseat/libudev/libinput are not `NEEDED` (EGL is
  `dlopen`ed at runtime). `nm`/full transitive symbol audit was not run. The
  lab image contains `wayland 1.26.0-1` as a system package regardless.
- **H3 (worker seam):** A replaceable worker can keep using public Smithay
  primitives for DRM/nested presentation without a fork, while the authority
  retains protocol objects and scene state. `docs/smithay-seam.md` observes
  that `GlesRenderer`, `LibSeatSession` and DRM master state are process-local
  and that `UnderlyingStorage`/`ExportBuffer` lack an authority-dmabuf direct
  scanout variant. M2 Step 0 (`c8b68d2`) adds the pinned accelerated image and
  a compile-only probe typechecking custom element/exporter/compositor/DRM/
  seat/udev seam shapes plus the observed `Send`/`!Send` bounds (D25). A worker
  can plausibly own DRM/renderer/seat and compose imported dmabufs into its own
  swapchain, but no runtime accelerated code exists and live seat / DRM-master
  reacquisition after worker death is unproven. Treat as an open M2 experiment
  (D15/D25). M2 step (a) (`333e6d4`) now provides a runtime software-GL
  (surfaceless llvmpipe) worker that imports sealed-SHM snapshots, composes and
  reads back through `GlesRenderer`, and passes the seeded recovery court, but
  it still does not exercise DMA-BUF/DRM/hardware scanout, seat acquisition or
  R2/R3 recovery (D26).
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
- Hyprland reference: `https://github.com/hyprwm/Hyprland` (tag `v0.57.2`,
  commit `11cbc6c577b84ffb1edf4df3fc5b6128c3ae6947`; audited `src/main.cpp`),
  package `extra/hyprland 0.57.2-5` from the pinned Arch snapshot
  `2026/12/20`.
- Aquamarine: `https://github.com/hyprwm/aquamarine` (tag `v0.16.0`; audited
  `src/backend/Headless.cpp`, `Backend.cpp`, `drm/Renderer.cpp`, `docs/env.md`
  and library strings from pinned `aquamarine 0.16.0-1`).
