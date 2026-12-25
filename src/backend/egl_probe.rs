//! Feature-gated EGL/software-GL capability probe for M2 pre-work.
//!
//! This module is compiled only with the non-default `accelerated-gl` feature.
//! It initializes the same surfaceless EGL/`GlesRenderer` software path the GL
//! worker uses and reports, as bounded `key=value` lines:
//!
//! - EGL client/display vendor, version, client APIs and extensions;
//! - GLES vendor/renderer/version/extensions and llvmpipe detection;
//! - presence of the EGL platform/fence/DMA-BUF import/export extensions;
//! - EGLImage-from-texture + DMA-BUF export/import attempts (including the
//!   resulting fd metadata where an export succeeds);
//! - EGLDevice enumeration, DRM/udmabuf/dma-heap node presence, render-node
//!   open attempts and GBM device creation attempts.
//!
//! It is read-only with respect to the repository, performs no network access
//! and mounts no devices. It only opens `/dev/dri/*` if such nodes already
//! exist in the container (to record the expected failure in the bounded lab).
//! This is capability reporting, not an M2(b) DMA-BUF protocol implementation
//! and not hardware/DRM/R2/R3 evidence.

use std::ffi::{c_char, c_int, c_void, CStr};
use std::fs::{self, OpenOptions};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use smithay::backend::allocator::dmabuf::{Dmabuf, DmabufFlags};
use smithay::backend::allocator::gbm::GbmDevice;
use smithay::backend::allocator::{Buffer as AllocBuffer, Fourcc, Modifier};
use smithay::backend::egl::context::EGLContext;
use smithay::backend::egl::display::EGLDisplay;
use smithay::backend::egl::ffi::egl;
use smithay::backend::egl::native::EGLSurfacelessDisplay;
use smithay::backend::egl::EGLDevice;
use smithay::backend::renderer::gles::{ffi as gl_ffi, GlesRenderer, GlesTexture};
use smithay::backend::renderer::{ImportDma, Offscreen};
use smithay::utils::{Buffer as BufferCoords, Size};

type ProbeResult<T> = Result<T, String>;

const FLAG_EGL_PLATFORM_SURFACELESS: &str = "EGL_MESA_platform_surfaceless";
const FLAG_EGL_EXT_IMAGE_DMA_BUF_IMPORT: &str = "EGL_EXT_image_dma_buf_import";
const FLAG_EGL_EXT_IMAGE_DMA_BUF_IMPORT_MODIFIERS: &str = "EGL_EXT_image_dma_buf_import_modifiers";
const FLAG_EGL_MESA_IMAGE_DMA_BUF_EXPORT: &str = "EGL_MESA_image_dma_buf_export";
const FLAG_EGL_ANDROID_NATIVE_FENCE_SYNC: &str = "EGL_ANDROID_native_fence_sync";
const FLAG_EGL_KHR_FENCE_SYNC: &str = "EGL_KHR_fence_sync";
const FLAG_EGL_KHR_IMAGE_BASE: &str = "EGL_KHR_image_base";
const FLAG_EGL_KHR_GL_TEXTURE_2D_IMAGE: &str = "EGL_KHR_gl_texture_2D_image";

fn configure_software_gl_env() {
    std::env::set_var("EGL_PLATFORM", "surfaceless");
    std::env::set_var("LIBGL_ALWAYS_SOFTWARE", "1");
    std::env::set_var("GALLIUM_DRIVER", "llvmpipe");
    std::env::set_var("LP_NUM_THREADS", "2");
    std::env::set_var("MESA_SHADER_CACHE_DISABLE", "true");
}

fn push(out: &mut Vec<(String, String)>, key: impl Into<String>, value: impl Into<String>) {
    out.push((key.into(), value.into()));
}

fn yesno(value: bool) -> &'static str {
    if value {
        "yes"
    } else {
        "no"
    }
}

fn cstr_to_string(ptr: *const c_char) -> String {
    if ptr.is_null() {
        "null".to_string()
    } else {
        // SAFETY: EGL/GL strings returned by the driver are NUL-terminated and
        // remain valid at least until the next query; we copy them immediately.
        unsafe { CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned()
    }
}

fn egl_query_string(display: egl::types::EGLDisplay, name: egl::types::EGLint) -> String {
    // SAFETY: `QueryString` is loaded by Smithay's EGL init and the display
    // argument is either EGL_NO_DISPLAY or a live display handle.
    let ptr = unsafe { egl::QueryString(display, name) };
    cstr_to_string(ptr)
}

fn egl_error_string() -> String {
    // SAFETY: `GetError` is a plain EGL entry point loaded by Smithay.
    let code = unsafe { egl::GetError() };
    format!("0x{code:x}")
}

fn describe_path(path: &str) -> String {
    let p = Path::new(path);
    if !p.exists() {
        return "absent".to_string();
    }
    match fs::read_dir(p) {
        Ok(entries) => {
            let mut names: Vec<String> = entries
                .filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            if names.is_empty() {
                "present(empty)".to_string()
            } else {
                format!("present[{}]", names.join(","))
            }
        }
        Err(e) => match fs::symlink_metadata(p) {
            Ok(meta) => format!("present({:?},read_dir_error={e})", meta.file_type()),
            Err(meta_err) => format!("metadata_error({meta_err})"),
        },
    }
}

fn sanitize_bounded(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (i, line) in text.lines().take(12).enumerate() {
        if i > 0 {
            out.push(';');
        }
        out.push_str(line.trim());
    }
    if out.chars().count() > max_chars {
        out = out.chars().take(max_chars).collect();
    }
    out
}

fn summarize_formats(formats: &smithay::backend::allocator::format::FormatSet) -> String {
    let all: Vec<String> = formats
        .iter()
        .map(|f| format!("{:?}/{:?}", f.code, f.modifier))
        .collect();
    let total = all.len();
    if total <= 16 {
        if all.is_empty() {
            "none".to_string()
        } else {
            all.join(",")
        }
    } else {
        format!("{},...(+{} more)", all[..16].join(","), total - 16)
    }
}

fn describe_fd(fd: BorrowedFd<'_>) -> (String, String) {
    let raw = fd.as_raw_fd();
    let link = fs::read_link(format!("/proc/self/fd/{raw}"))
        .map(|p| p.display().to_string())
        .unwrap_or_else(|e| format!("readlink_error({e})"));
    let meta = match fs::metadata(format!("/proc/self/fd/{raw}")) {
        Ok(m) => format!(
            "size={} dev={} ino={} rdev={} mode=0{:o}",
            m.len(),
            m.dev(),
            m.ino(),
            m.rdev(),
            m.mode()
        ),
        Err(e) => format!("metadata_error({e})"),
    };
    let fdinfo = fs::read_to_string(format!("/proc/self/fdinfo/{raw}"))
        .map(|s| sanitize_bounded(&s, 400))
        .unwrap_or_else(|e| format!("fdinfo_error({e})"));
    (
        format!("raw_fd={raw} link={link} {meta}"),
        format!("fdinfo[{fdinfo}]"),
    )
}

fn probe_egl_devices(out: &mut Vec<(String, String)>) {
    match EGLDevice::enumerate() {
        Ok(devices) => {
            let mut items = Vec::new();
            for (index, device) in devices.enumerate() {
                let drm = match device.drm_device_path() {
                    Ok(path) => path.display().to_string(),
                    Err(e) => format!("err:{e}"),
                };
                let render = match device.render_device_path() {
                    Ok(path) => path.display().to_string(),
                    Err(e) => format!("err:{e}"),
                };
                items.push(format!(
                    "{index}:software={},drm={drm},render={render}",
                    device.is_software()
                ));
            }
            push(
                out,
                "egl_devices",
                if items.is_empty() {
                    "none".to_string()
                } else {
                    items.join("; ")
                },
            );
        }
        Err(e) => push(out, "egl_devices", format!("unavailable: {e}")),
    }
}

fn probe_egl_fences(display: &EGLDisplay, out: &mut Vec<(String, String)>) {
    use smithay::backend::egl::fence::EGLFence;

    match EGLFence::create(display) {
        Ok(fence) => {
            let native = fence.is_native();
            push(
                out,
                "egl_fence_sync_create",
                format!("ok(native={})", yesno(native)),
            );
            if native {
                match fence.export() {
                    Ok(fd) => {
                        let (desc, info) = describe_fd(fd.as_fd());
                        push(out, "egl_native_fence_fd", desc);
                        push(out, "egl_native_fence_fdinfo", info);
                    }
                    Err(e) => push(out, "egl_native_fence_fd", format!("export_failed: {e}")),
                }
            } else {
                match fence.export() {
                    Ok(_) => push(out, "egl_native_fence_fd", "unexpected_export_ok"),
                    Err(e) => push(out, "egl_native_fence_fd", format!("unavailable: {e}")),
                }
            }
        }
        Err(e) => push(out, "egl_fence_sync_create", format!("failed: {e}")),
    }
}

fn probe_open_and_gbm(path: &str, label: &str, out: &mut Vec<(String, String)>) {
    match OpenOptions::new().read(true).write(true).open(path) {
        Err(e) => {
            push(out, format!("{label}_open"), format!("{path}: failed: {e}"));
            push(
                out,
                format!("{label}_gbm_device"),
                "not_attempted: open failed",
            );
        }
        Ok(file) => {
            let meta = file
                .metadata()
                .map(|m| format!("size={} mode=0{:o} rdev={}", m.len(), m.mode(), m.rdev()))
                .unwrap_or_else(|e| format!("metadata_error({e})"));
            push(out, format!("{label}_open"), format!("{path}: ok({meta})"));
            match GbmDevice::new(file) {
                Ok(device) => push(
                    out,
                    format!("{label}_gbm_device"),
                    format!("ok(backend_name={})", device.backend_name()),
                ),
                Err(e) => push(out, format!("{label}_gbm_device"), format!("failed: {e}")),
            }
        }
    }
}

fn probe_device_nodes(out: &mut Vec<(String, String)>) {
    push(out, "dev_dri", describe_path("/dev/dri"));
    push(out, "dev_udmabuf", describe_path("/dev/udmabuf"));
    push(out, "dev_dma_heap", describe_path("/dev/dma_heap"));
    push(out, "sys_class_drm", describe_path("/sys/class/drm"));

    let mut drm_related = Vec::new();
    let mut syncobj_related = Vec::new();
    if let Ok(entries) = fs::read_dir("/dev") {
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_card_node = name
                .strip_prefix("card")
                .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()));
            let is_drm_related = name.starts_with("dri")
                || name.starts_with("renderD")
                || name.starts_with("udmabuf")
                || name.starts_with("dma_heap")
                || name.contains("dma-buf")
                || name.contains("dmabuf")
                || is_card_node;
            if is_drm_related {
                drm_related.push(name.clone());
            }
            if name.to_ascii_lowercase().contains("syncobj") {
                syncobj_related.push(name);
            }
        }
    }
    drm_related.sort();
    syncobj_related.sort();
    push(
        out,
        "dev_drm_related_nodes",
        if drm_related.is_empty() {
            "none".to_string()
        } else {
            drm_related.join(",")
        },
    );
    push(
        out,
        "dev_syncobj_nodes",
        if syncobj_related.is_empty() {
            "none".to_string()
        } else {
            syncobj_related.join(",")
        },
    );

    probe_open_and_gbm("/dev/dri/renderD128", "render_node", out);
    probe_open_and_gbm("/dev/dri/card0", "card_node", out);
}

fn probe_export_with_image(
    display: &EGLDisplay,
    renderer: &mut GlesRenderer,
    image: egl::types::EGLImageKHR,
    out: &mut Vec<(String, String)>,
) {
    let display_handle = display.get_display_handle();
    let mut fourcc: c_int = 0;
    let mut num_planes: c_int = 0;
    let mut modifier: egl::types::EGLuint64KHR = 0;
    // SAFETY: `image` is a live EGLImage created from a texture owned by
    // `renderer`; the query function is loaded when the export extension is
    // advertised and writes into valid stack slots.
    let query_ok = unsafe {
        egl::ExportDMABUFImageQueryMESA(
            **display_handle,
            image,
            &mut fourcc,
            &mut num_planes,
            &mut modifier,
        )
    };
    if query_ok != egl::TRUE {
        push(
            out,
            "dmabuf_export_query",
            format!("failed: egl_error={}", egl_error_string()),
        );
        return;
    }
    push(
        out,
        "dmabuf_export_query",
        format!(
            "ok(fourcc=0x{:x},num_planes={num_planes},modifier=0x{:x})",
            fourcc as u32, modifier
        ),
    );
    if !(1..=4).contains(&num_planes) {
        push(
            out,
            "dmabuf_export_result",
            format!("failed: invalid num_planes={num_planes}"),
        );
        return;
    }
    let n = num_planes as usize;
    let mut fds: Vec<c_int> = vec![0; n];
    let mut strides: Vec<egl::types::EGLint> = vec![0; n];
    let mut offsets: Vec<egl::types::EGLint> = vec![0; n];
    // SAFETY: the vectors have `num_planes` elements as reported by the query;
    // on success the driver returns owned fds that we wrap immediately below.
    let export_ok = unsafe {
        egl::ExportDMABUFImageMESA(
            **display_handle,
            image,
            fds.as_mut_ptr(),
            strides.as_mut_ptr(),
            offsets.as_mut_ptr(),
        )
    };
    if export_ok != egl::TRUE {
        push(
            out,
            "dmabuf_export_result",
            format!("failed: egl_error={}", egl_error_string()),
        );
        return;
    }
    let mut owned = Vec::with_capacity(n);
    for &raw in &fds {
        if raw < 0 {
            push(
                out,
                "dmabuf_export_result",
                format!("failed: invalid returned fd={raw}"),
            );
            return;
        }
        // SAFETY: `ExportDMABUFImageMESA` transfers ownership of each returned
        // fd to the caller; we wrap each non-negative fd exactly once.
        owned.push(unsafe { OwnedFd::from_raw_fd(raw) });
    }
    push(
        out,
        "dmabuf_export_result",
        format!(
            "ok(planes={n},format={:?},modifier=0x{:x})",
            Fourcc::try_from(fourcc as u32),
            modifier
        ),
    );
    for (index, fd) in owned.iter().enumerate() {
        let (desc, info) = describe_fd(fd.as_fd());
        push(
            out,
            format!("dmabuf_export_plane_{index}"),
            format!("offset={} stride={} {desc}", offsets[index], strides[index]),
        );
        push(out, format!("dmabuf_export_fdinfo_{index}"), info);
    }
    let Ok(code) = Fourcc::try_from(fourcc as u32) else {
        push(
            out,
            "dmabuf_export_build",
            format!("failed: unrecognized fourcc=0x{:x}", fourcc as u32),
        );
        return;
    };
    let size: Size<i32, BufferCoords> = Size::from((16, 16));
    let mut builder = Dmabuf::builder(size, code, Modifier::from(modifier), DmabufFlags::empty());
    let mut all_added = true;
    for (index, fd) in owned.into_iter().enumerate() {
        let offset = offsets[index].max(0) as u32;
        let stride = strides[index].max(0) as u32;
        if !builder.add_plane(fd, index as u32, offset, stride) {
            all_added = false;
            break;
        }
    }
    if !all_added {
        push(out, "dmabuf_export_build", "failed: add_plane rejected");
        return;
    }
    let Some(dmabuf) = builder.build() else {
        push(out, "dmabuf_export_build", "failed: Dmabuf::build rejected");
        return;
    };
    push(
        out,
        "dmabuf_export_build",
        format!(
            "ok(size={}x{},format={:?})",
            dmabuf.width(),
            dmabuf.height(),
            dmabuf.format()
        ),
    );
    match renderer.import_dmabuf(&dmabuf, None) {
        Ok(texture) => push(
            out,
            "dmabuf_import_result",
            format!("ok(texture_id={})", texture.tex_id()),
        ),
        Err(e) => push(out, "dmabuf_import_result", format!("failed: {e}")),
    }
}

fn probe_dmabuf_export(
    display: &EGLDisplay,
    renderer: &mut GlesRenderer,
    display_extensions: &[String],
    out: &mut Vec<(String, String)>,
) {
    let required = [
        FLAG_EGL_MESA_IMAGE_DMA_BUF_EXPORT,
        FLAG_EGL_KHR_IMAGE_BASE,
        FLAG_EGL_KHR_GL_TEXTURE_2D_IMAGE,
    ];
    let missing: Vec<&str> = required
        .into_iter()
        .filter(|ext| !display_extensions.iter().any(|have| have == ext))
        .collect();
    if !missing.is_empty() {
        push(out, "dmabuf_export_attempted", "no");
        push(
            out,
            "dmabuf_export_missing_prerequisites",
            missing.join(","),
        );
        return;
    }
    push(out, "dmabuf_export_attempted", "yes");
    let size: Size<i32, BufferCoords> = Size::from((16, 16));
    let texture = match Offscreen::<GlesTexture>::create_buffer(renderer, Fourcc::Argb8888, size) {
        Ok(texture) => texture,
        Err(e) => {
            push(
                out,
                "dmabuf_export_result",
                format!("failed: texture create: {e}"),
            );
            return;
        }
    };
    if let Err(e) = renderer.with_context(|gl| {
        // SAFETY: the renderer's context is current inside `with_context`; a
        // plain Finish is safe and flushes any queued software raster work.
        unsafe { gl.Finish() }
    }) {
        push(
            out,
            "dmabuf_export_result",
            format!("failed: GL finish before export: {e}"),
        );
        return;
    }
    let display_handle = display.get_display_handle();
    let context_handle = renderer.egl_context().get_context_handle();
    let attribs = [
        egl::IMAGE_PRESERVED_KHR as egl::types::EGLint,
        egl::TRUE as egl::types::EGLint,
        egl::NONE as egl::types::EGLint,
    ];
    let tex_id = texture.tex_id();
    // SAFETY: EGL_KHR_image_base and EGL_KHR_gl_texture_2D_image are present
    // and the context is current inside `with_context`; `tex_id` belongs to a
    // live `GlesTexture` that outlives the image and export below.
    let image = match renderer.with_context(|_| unsafe {
        egl::CreateImageKHR(
            **display_handle,
            context_handle,
            egl::GL_TEXTURE_2D,
            tex_id as usize as *const c_void,
            attribs.as_ptr(),
        )
    }) {
        Ok(image) => image,
        Err(e) => {
            push(
                out,
                "dmabuf_export_image_create",
                format!("failed: GL context: {e}"),
            );
            return;
        }
    };
    if image.is_null() {
        push(
            out,
            "dmabuf_export_image_create",
            format!("failed: egl_error={}", egl_error_string()),
        );
        return;
    }
    push(out, "dmabuf_export_image_create", "ok");
    probe_export_with_image(display, renderer, image, out);
    // SAFETY: `image` was created above and the display handle is still live.
    let _ = unsafe { egl::DestroyImageKHR(**display_handle, image) };
    drop(texture);
}

/// Run the EGL/software-GL capability probe and return ordered `key=value`
/// entries. Returns `Err` only when the basic software EGL display/context
/// cannot be initialized; missing extensions, failed export/import and absent
/// device nodes are reported as entries rather than errors.
pub fn collect_egl_capabilities() -> ProbeResult<Vec<(String, String)>> {
    configure_software_gl_env();
    let mut out = Vec::new();
    push(&mut out, "probe", "egl-software-capability-probe");
    push(
        &mut out,
        "probe_scope",
        "read-only; no network; no device mounts; not M2(b) protocol",
    );
    push(&mut out, "env_EGL_PLATFORM", "surfaceless");
    push(&mut out, "env_LIBGL_ALWAYS_SOFTWARE", "1");
    push(&mut out, "env_GALLIUM_DRIVER", "llvmpipe");
    push(&mut out, "env_LP_NUM_THREADS", "2");
    push(&mut out, "env_MESA_SHADER_CACHE_DISABLE", "true");

    let client_extensions = smithay::backend::egl::ffi::make_sure_egl_is_loaded()
        .map_err(|e| format!("load libEGL: {e}"))?;
    push(
        &mut out,
        "egl_client_vendor",
        egl_query_string(egl::NO_DISPLAY, egl::VENDOR as egl::types::EGLint),
    );
    push(
        &mut out,
        "egl_client_version",
        egl_query_string(egl::NO_DISPLAY, egl::VERSION as egl::types::EGLint),
    );
    push(
        &mut out,
        "egl_client_apis",
        egl_query_string(egl::NO_DISPLAY, egl::CLIENT_APIS as egl::types::EGLint),
    );
    push(
        &mut out,
        "egl_client_extensions",
        client_extensions.join(" "),
    );

    // SAFETY: `EGLSurfacelessDisplay` is Smithay's documented surfaceless
    // platform; this probe process is the sole EGL user and keeps the display
    // alive through the context/renderer.
    let display = unsafe { EGLDisplay::new(EGLSurfacelessDisplay) }
        .map_err(|e| format!("surfaceless EGL display: {e}"))?;
    let display_handle = display.get_display_handle();
    push(
        &mut out,
        "egl_display_vendor",
        egl_query_string(**display_handle, egl::VENDOR as egl::types::EGLint),
    );
    push(
        &mut out,
        "egl_display_version",
        egl_query_string(**display_handle, egl::VERSION as egl::types::EGLint),
    );
    let (major, minor) = display.get_egl_version();
    push(
        &mut out,
        "egl_display_version_runtime",
        format!("{major}.{minor}"),
    );
    push(
        &mut out,
        "egl_display_client_apis",
        egl_query_string(**display_handle, egl::CLIENT_APIS as egl::types::EGLint),
    );
    let display_extensions = display.extensions().to_vec();
    push(
        &mut out,
        "egl_display_extensions",
        display_extensions.join(" "),
    );
    for ext in [
        FLAG_EGL_PLATFORM_SURFACELESS,
        FLAG_EGL_EXT_IMAGE_DMA_BUF_IMPORT,
        FLAG_EGL_EXT_IMAGE_DMA_BUF_IMPORT_MODIFIERS,
        FLAG_EGL_MESA_IMAGE_DMA_BUF_EXPORT,
        FLAG_EGL_ANDROID_NATIVE_FENCE_SYNC,
        FLAG_EGL_KHR_FENCE_SYNC,
        FLAG_EGL_KHR_IMAGE_BASE,
        FLAG_EGL_KHR_GL_TEXTURE_2D_IMAGE,
    ] {
        let in_client = client_extensions.iter().any(|have| have == ext);
        let in_display = display_extensions.iter().any(|have| have == ext);
        push(
            &mut out,
            format!("egl_ext_{ext}"),
            format!("client={} display={}", yesno(in_client), yesno(in_display)),
        );
    }
    let has_argb_linear = display
        .dmabuf_texture_formats()
        .iter()
        .any(|f| f.code == Fourcc::Argb8888 && f.modifier == Modifier::Linear);
    let has_xrgb_linear = display
        .dmabuf_texture_formats()
        .iter()
        .any(|f| f.code == Fourcc::Xrgb8888 && f.modifier == Modifier::Linear);
    push(
        &mut out,
        "egl_dmabuf_texture_format_count",
        display.dmabuf_texture_formats().iter().count().to_string(),
    );
    push(
        &mut out,
        "egl_dmabuf_render_format_count",
        display.dmabuf_render_formats().iter().count().to_string(),
    );
    push(
        &mut out,
        "egl_dmabuf_texture_has_argb8888_linear",
        yesno(has_argb_linear),
    );
    push(
        &mut out,
        "egl_dmabuf_texture_has_xrgb8888_linear",
        yesno(has_xrgb_linear),
    );
    push(
        &mut out,
        "egl_dmabuf_texture_formats_sample",
        summarize_formats(display.dmabuf_texture_formats()),
    );
    push(
        &mut out,
        "egl_dmabuf_render_formats_sample",
        summarize_formats(display.dmabuf_render_formats()),
    );

    let context = match EGLContext::new(&display) {
        Ok(context) => context,
        Err(e) => return Err(format!("surfaceless EGL context: {e}")),
    };
    // SAFETY: the context is fresh and not current on another thread; this
    // probe process owns it exclusively and `GlesRenderer` manages currency.
    let mut renderer =
        unsafe { GlesRenderer::new(context) }.map_err(|e| format!("GlesRenderer init: {e}"))?;
    let gl_strings = renderer
        .with_context(|gl| {
            // SAFETY: the context is current inside `with_context`; GetString
            // returns static NUL-terminated strings we copy immediately.
            unsafe {
                (
                    cstr_to_string(gl.GetString(gl_ffi::VENDOR) as *const c_char),
                    cstr_to_string(gl.GetString(gl_ffi::RENDERER) as *const c_char),
                    cstr_to_string(gl.GetString(gl_ffi::VERSION) as *const c_char),
                    cstr_to_string(gl.GetString(gl_ffi::SHADING_LANGUAGE_VERSION) as *const c_char),
                    cstr_to_string(gl.GetString(gl_ffi::EXTENSIONS) as *const c_char),
                )
            }
        })
        .map_err(|e| format!("GL string query: {e}"))?;
    push(&mut out, "gles_vendor", gl_strings.0.clone());
    push(&mut out, "gles_renderer", gl_strings.1.clone());
    push(&mut out, "gles_version", gl_strings.2.clone());
    push(
        &mut out,
        "gles_shading_language_version",
        gl_strings.3.clone(),
    );
    push(&mut out, "gles_extensions", gl_strings.4.clone());
    push(
        &mut out,
        "gles_renderer_is_llvmpipe",
        yesno(gl_strings.1.to_ascii_lowercase().contains("llvmpipe")),
    );

    probe_egl_fences(&display, &mut out);
    probe_dmabuf_export(&display, &mut renderer, &display_extensions, &mut out);
    probe_egl_devices(&mut out);
    probe_device_nodes(&mut out);
    Ok(out)
}

/// Print the EGL capability probe report to stdout.
pub fn run_egl_caps_probe() -> Result<(), String> {
    let entries = collect_egl_capabilities()?;
    for (key, value) in entries {
        println!("{key}={value}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn probe_reports_software_egl_and_environment() {
        let entries = collect_egl_capabilities().expect("EGL capability probe initializes");
        let map: BTreeMap<String, String> = entries.into_iter().collect();
        assert!(
            map.get("egl_ext_EGL_MESA_platform_surfaceless")
                .is_some_and(|value| value.contains("client=yes")),
            "EGL_MESA_platform_surfaceless must be a client extension"
        );
        assert!(
            map.get("gles_renderer")
                .is_some_and(|value| !value.is_empty() && value != "null"),
            "GL renderer string must be reported"
        );
        assert!(
            map.contains_key("egl_display_version_runtime"),
            "runtime EGL version must be reported"
        );
        assert!(
            map.contains_key("dev_dri") && map.contains_key("dev_drm_related_nodes"),
            "device node facts must be reported"
        );
    }
}
