//! Feature-gated guest DRM/VKMS capability probe for the disposable QEMU TCG
//! court (`./lab/run drm-court`).
//!
//! This module is compiled only with the non-default `drm-court` feature and
//! runs inside the synthetic guest kernel. It never runs in the bounded host
//! lab container (no `/dev/dri` there) and never touches production authority
//! or worker state. All evidence is **synthetic/virtual-kernel** evidence from
//! VKMS and virtio-gpu; no physical GPU or real scanout is claimed.
//!
//! It emits bounded one-line receipts `PIKES-DRM-PROBE: key=value` consumed
//! by the lab guest court script. Capabilities that a virtual
//! driver does not expose are reported as `UNSUPPORTED` with the exact errno
//! or missing property; unexpected failures of required VKMS capabilities are
//! reported as `FAIL` and make the overall result `FAIL`.

use std::ffi::CString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

const PREFIX: &str = "PIKES-DRM-PROBE";

// ---------------------------------------------------------------------------
// Bounded receipt output
// ---------------------------------------------------------------------------

fn sanitize(value: &str, max: usize) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        let ch = if ch.is_control() { ' ' } else { ch };
        if out.chars().count() >= max {
            out.push_str("...");
            break;
        }
        out.push(ch);
    }
    out
}

fn emit(key: &str, value: &str) {
    let clean = sanitize(value, 600);
    println!("{PREFIX}: {key}={clean}");
    let _ = io::stdout().flush();
}

struct Receipt {
    ok: usize,
    unsupported: usize,
    failed: Vec<String>,
}

impl Receipt {
    fn new() -> Self {
        Self {
            ok: 0,
            unsupported: 0,
            failed: Vec::new(),
        }
    }

    fn ok(&mut self, key: &str, detail: &str) {
        self.ok += 1;
        emit(key, &format!("OK {detail}"));
    }

    fn unsupported(&mut self, key: &str, detail: &str) {
        self.unsupported += 1;
        emit(key, &format!("UNSUPPORTED {detail}"));
    }

    fn fail(&mut self, key: &str, detail: &str) {
        self.failed.push(format!("{key}: {detail}"));
        emit(key, &format!("FAIL {detail}"));
    }
}

pub(crate) fn errno_name(n: i32) -> &'static str {
    match n {
        libc::ENOENT => "ENOENT",
        libc::EINVAL => "EINVAL",
        libc::ENOTTY => "ENOTTY",
        libc::EOPNOTSUPP => "EOPNOTSUPP",
        libc::ENOSYS => "ENOSYS",
        libc::EBUSY => "EBUSY",
        libc::EACCES => "EACCES",
        libc::EPERM => "EPERM",
        libc::ENODEV => "ENODEV",
        libc::EBADF => "EBADF",
        libc::EFAULT => "EFAULT",
        libc::ENOMEM => "ENOMEM",
        libc::EMFILE => "EMFILE",
        libc::EIO => "EIO",
        libc::ETIMEDOUT => "ETIMEDOUT",
        libc::ETIME => "ETIME",
        libc::EAGAIN => "EAGAIN",
        _ => "errno",
    }
}

pub(crate) fn io_err(e: &io::Error) -> String {
    match e.raw_os_error() {
        Some(n) => format!("errno={n}({})", errno_name(n)),
        None => format!("error={e}"),
    }
}

pub(crate) fn is_unsupported_err(e: &io::Error) -> bool {
    matches!(
        e.raw_os_error(),
        Some(libc::EOPNOTSUPP)
            | Some(libc::ENOSYS)
            | Some(libc::EINVAL)
            | Some(libc::ENOTTY)
            | Some(libc::ENODEV)
            | Some(libc::EBADF)
    )
}

/// Report an error either as a gap (unsupported) or a hard failure.
fn report_err(receipt: &mut Receipt, key: &str, err: &io::Error, required: bool, context: &str) {
    if !required && is_unsupported_err(err) {
        receipt.unsupported(key, &format!("{context} {}", io_err(err)));
    } else {
        receipt.fail(key, &format!("{context} {}", io_err(err)));
    }
}

// ---------------------------------------------------------------------------
// UAPI structs and ioctl encoding (x86_64 little-endian guest)
// ---------------------------------------------------------------------------

const IOC_WRITE: u32 = 1;
const IOC_READ: u32 = 2;

const fn ioc(dir: u32, ty: u8, nr: u8, size: usize) -> u64 {
    ((dir as u64) << 30) | ((size as u64) << 16) | ((ty as u64) << 8) | (nr as u64)
}

const fn drm_iowr<T>(nr: u8) -> u64 {
    ioc(IOC_READ | IOC_WRITE, b'd', nr, std::mem::size_of::<T>())
}

const fn drm_iow<T>(nr: u8) -> u64 {
    ioc(IOC_WRITE, b'd', nr, std::mem::size_of::<T>())
}

const fn drm_ior<T>(nr: u8) -> u64 {
    ioc(IOC_READ, b'd', nr, std::mem::size_of::<T>())
}

const fn drm_io(nr: u8) -> u64 {
    ioc(0, b'd', nr, 0)
}

pub(crate) const DRM_IOCTL_VERSION: u64 = drm_iowr::<DrmVersion>(0x00);
pub(crate) const DRM_IOCTL_SET_MASTER: u64 = drm_io(0x1e);
pub(crate) const DRM_IOCTL_DROP_MASTER: u64 = drm_io(0x1f);
pub(crate) const DRM_IOCTL_GET_MAGIC: u64 = drm_ior::<DrmAuth>(0x02);
pub(crate) const DRM_IOCTL_GEM_CLOSE: u64 = drm_iow::<DrmGemClose>(0x09);
pub(crate) const DRM_IOCTL_GET_CAP: u64 = drm_iowr::<DrmGetCap>(0x0c);
pub(crate) const DRM_IOCTL_SET_CLIENT_CAP: u64 = drm_iow::<DrmSetClientCap>(0x0d);
pub(crate) const DRM_IOCTL_PRIME_HANDLE_TO_FD: u64 = drm_iowr::<DrmPrimeHandle>(0x2d);
pub(crate) const DRM_IOCTL_PRIME_FD_TO_HANDLE: u64 = drm_iowr::<DrmPrimeHandle>(0x2e);
pub(crate) const DRM_IOCTL_WAIT_VBLANK: u64 = drm_iowr::<DrmWaitVblank>(0x3a);
pub(crate) const DRM_IOCTL_CRTC_GET_SEQUENCE: u64 = drm_iowr::<DrmCrtcGetSequence>(0x3b);
pub(crate) const DRM_IOCTL_MODE_GETRESOURCES: u64 = drm_iowr::<DrmModeCardRes>(0xa0);
pub(crate) const DRM_IOCTL_MODE_GETCRTC: u64 = drm_iowr::<DrmModeCrtc>(0xa1);
pub(crate) const DRM_IOCTL_MODE_GETENCODER: u64 = drm_iowr::<DrmModeGetEncoder>(0xa6);
pub(crate) const DRM_IOCTL_MODE_GETCONNECTOR: u64 = drm_iowr::<DrmModeGetConnector>(0xa7);
pub(crate) const DRM_IOCTL_MODE_GETPROPERTY: u64 = drm_iowr::<DrmModeGetProperty>(0xaa);
pub(crate) const DRM_IOCTL_MODE_GETPROPBLOB: u64 = drm_iowr::<DrmModeGetBlob>(0xac);
pub(crate) const DRM_IOCTL_MODE_ADDFB: u64 = drm_iowr::<DrmModeFbCmd>(0xae);
pub(crate) const DRM_IOCTL_MODE_RMFB: u64 = drm_iowr::<u32>(0xaf);
pub(crate) const DRM_IOCTL_MODE_PAGE_FLIP: u64 = drm_iowr::<DrmModeCrtcPageFlip>(0xb0);
pub(crate) const DRM_IOCTL_MODE_CREATE_DUMB: u64 = drm_iowr::<DrmModeCreateDumb>(0xb2);
pub(crate) const DRM_IOCTL_MODE_MAP_DUMB: u64 = drm_iowr::<DrmModeMapDumb>(0xb3);
pub(crate) const DRM_IOCTL_MODE_DESTROY_DUMB: u64 = drm_iowr::<DrmModeDestroyDumb>(0xb4);
pub(crate) const DRM_IOCTL_MODE_GETPLANERESOURCES: u64 = drm_iowr::<DrmModeGetPlaneRes>(0xb5);
pub(crate) const DRM_IOCTL_MODE_GETPLANE: u64 = drm_iowr::<DrmModeGetPlane>(0xb6);
pub(crate) const DRM_IOCTL_MODE_ADDFB2: u64 = drm_iowr::<DrmModeFbCmd2>(0xb8);
pub(crate) const DRM_IOCTL_MODE_OBJ_GETPROPERTIES: u64 = drm_iowr::<DrmModeObjGetProperties>(0xb9);
pub(crate) const DRM_IOCTL_MODE_ATOMIC: u64 = drm_iowr::<DrmModeAtomic>(0xbc);
pub(crate) const DRM_IOCTL_MODE_CREATEPROPBLOB: u64 = drm_iowr::<DrmModeCreateBlob>(0xbd);
pub(crate) const DRM_IOCTL_MODE_DESTROYPROPBLOB: u64 = drm_iowr::<DrmModeDestroyBlob>(0xbe);
pub(crate) const DRM_IOCTL_SYNCOBJ_CREATE: u64 = drm_iowr::<DrmSyncobjCreate>(0xbf);
pub(crate) const DRM_IOCTL_SYNCOBJ_DESTROY: u64 = drm_iowr::<DrmSyncobjDestroy>(0xc0);
pub(crate) const DRM_IOCTL_SYNCOBJ_HANDLE_TO_FD: u64 = drm_iowr::<DrmSyncobjHandle>(0xc1);
pub(crate) const DRM_IOCTL_SYNCOBJ_FD_TO_HANDLE: u64 = drm_iowr::<DrmSyncobjHandle>(0xc2);
pub(crate) const DRM_IOCTL_SYNCOBJ_WAIT: u64 = drm_iowr::<DrmSyncobjWait>(0xc3);
pub(crate) const DRM_IOCTL_SYNCOBJ_SIGNAL: u64 = drm_iowr::<DrmSyncobjArray>(0xc5);
pub(crate) const DRM_IOCTL_SYNCOBJ_TRANSFER: u64 = drm_iowr::<DrmSyncobjTransfer>(0xcc);
pub(crate) const DRM_IOCTL_SYNCOBJ_TIMELINE_WAIT: u64 = drm_iowr::<DrmSyncobjTimelineWait>(0xca);
pub(crate) const DRM_IOCTL_SYNCOBJ_QUERY: u64 = drm_iowr::<DrmSyncobjTimelineArray>(0xcb);
pub(crate) const DRM_IOCTL_SYNCOBJ_TIMELINE_SIGNAL: u64 = drm_iowr::<DrmSyncobjTimelineArray>(0xcd);
pub(crate) const DRM_IOCTL_MODE_GETFB2: u64 = drm_iowr::<DrmModeFbCmd2>(0xce);

pub(crate) const UDMABUF_CREATE: u64 =
    ioc(IOC_WRITE, b'u', 0x42, std::mem::size_of::<UdmabufCreate>());
pub(crate) const DMA_HEAP_IOCTL_ALLOC: u64 = ioc(
    IOC_READ | IOC_WRITE,
    b'H',
    0x0,
    std::mem::size_of::<DmaHeapAllocationData>(),
);
pub(crate) const DMA_BUF_IOCTL_SYNC: u64 =
    ioc(IOC_WRITE, b'b', 0, std::mem::size_of::<DmaBufSync>());
pub(crate) const DMA_BUF_IOCTL_EXPORT_SYNC_FILE: u64 = ioc(
    IOC_READ | IOC_WRITE,
    b'b',
    2,
    std::mem::size_of::<DmaBufExportSyncFile>(),
);
pub(crate) const DMA_BUF_IOCTL_IMPORT_SYNC_FILE: u64 = ioc(
    IOC_WRITE,
    b'b',
    3,
    std::mem::size_of::<DmaBufImportSyncFile>(),
);

pub(crate) const DRM_CAP_DUMB_BUFFER: u64 = 0x1;
pub(crate) const DRM_CAP_PRIME: u64 = 0x5;
pub(crate) const DRM_CAP_TIMESTAMP_MONOTONIC: u64 = 0x6;
pub(crate) const DRM_CAP_ASYNC_PAGE_FLIP: u64 = 0x7;
pub(crate) const DRM_CAP_ADDFB2_MODIFIERS: u64 = 0x10;
pub(crate) const DRM_CAP_PAGE_FLIP_TARGET: u64 = 0x11;
pub(crate) const DRM_CAP_CRTC_IN_VBLANK_EVENT: u64 = 0x12;
pub(crate) const DRM_CAP_SYNCOBJ: u64 = 0x13;
pub(crate) const DRM_CAP_SYNCOBJ_TIMELINE: u64 = 0x14;
pub(crate) const DRM_CAP_ATOMIC_ASYNC_PAGE_FLIP: u64 = 0x15;

pub(crate) const DRM_CLIENT_CAP_UNIVERSAL_PLANES: u64 = 2;
pub(crate) const DRM_CLIENT_CAP_ATOMIC: u64 = 3;
pub(crate) const DRM_CLIENT_CAP_WRITEBACK_CONNECTORS: u64 = 5;

pub(crate) const DRM_MODE_OBJECT_CRTC: u32 = 0xcccc_cccc;
pub(crate) const DRM_MODE_OBJECT_PLANE: u32 = 0xeeee_eeee;

pub(crate) const DRM_MODE_ATOMIC_TEST_ONLY: u32 = 0x0100;
pub(crate) const DRM_MODE_ATOMIC_NONBLOCK: u32 = 0x0200;
pub(crate) const DRM_MODE_ATOMIC_ALLOW_MODESET: u32 = 0x0400;
pub(crate) const DRM_MODE_PAGE_FLIP_EVENT: u32 = 0x01;

pub(crate) const DRM_EVENT_VBLANK: u32 = 0x01;
pub(crate) const DRM_EVENT_FLIP_COMPLETE: u32 = 0x02;

pub(crate) const DRM_MODE_CONNECTOR_WRITEBACK: u32 = 18;
pub(crate) const DRM_MODE_ENCODER_VIRTUAL: u32 = 5;

pub(crate) const DRM_PLANE_TYPE_OVERLAY: u64 = 0;
pub(crate) const DRM_PLANE_TYPE_PRIMARY: u64 = 1;
pub(crate) const DRM_PLANE_TYPE_CURSOR: u64 = 2;

pub(crate) const DRM_FORMAT_XRGB8888: u32 = u32::from_le_bytes(*b"XR24");

pub(crate) const DRM_SYNCOBJ_FD_TO_HANDLE_FLAGS_IMPORT_SYNC_FILE: u32 = 1;
pub(crate) const DRM_SYNCOBJ_FD_TO_HANDLE_FLAGS_TIMELINE: u32 = 2;
pub(crate) const DRM_SYNCOBJ_HANDLE_TO_FD_FLAGS_EXPORT_SYNC_FILE: u32 = 1;
pub(crate) const DRM_SYNCOBJ_HANDLE_TO_FD_FLAGS_TIMELINE: u32 = 2;
pub(crate) const DRM_SYNCOBJ_QUERY_FLAGS_LAST_SUBMITTED: u32 = 1;
pub(crate) const DRM_SYNCOBJ_WAIT_FLAGS_WAIT_FOR_SUBMIT: u32 = 2;

pub(crate) const DMA_BUF_SYNC_READ: u64 = 1;
pub(crate) const DMA_BUF_SYNC_WRITE: u64 = 2;

pub(crate) const VBLANK_RELATIVE: u32 = 0x1;
pub(crate) const VBLANK_EVENT: u32 = 0x0400_0000;

#[repr(C)]
struct DrmVersion {
    version_major: i32,
    version_minor: i32,
    version_patchlevel: i32,
    name_len: usize,
    name: *mut u8,
    date_len: usize,
    date: *mut u8,
    desc_len: usize,
    desc: *mut u8,
}

#[repr(C)]
struct DrmAuth {
    magic: u32,
}

#[repr(C)]
pub(crate) struct DrmGemClose {
    pub(crate) handle: u32,
    pub(crate) pad: u32,
}

#[repr(C)]
struct DrmGetCap {
    capability: u64,
    value: u64,
}

#[repr(C)]
struct DrmSetClientCap {
    capability: u64,
    value: u64,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct DrmPrimeHandle {
    pub(crate) handle: u32,
    pub(crate) flags: u32,
    pub(crate) fd: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct DrmWaitVblankRequest {
    type_: u32,
    sequence: u32,
    signal: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct DrmWaitVblankReply {
    type_: u32,
    sequence: u32,
    tval_sec: i64,
    tval_usec: i64,
}

#[repr(C)]
union DrmWaitVblank {
    request: DrmWaitVblankRequest,
    reply: DrmWaitVblankReply,
}

#[repr(C)]
struct DrmCrtcGetSequence {
    crtc_id: u32,
    active: u32,
    sequence: u64,
    sequence_ns: i64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct DrmModeModeinfo {
    clock: u32,
    hdisplay: u16,
    hsync_start: u16,
    hsync_end: u16,
    htotal: u16,
    hskew: u16,
    vdisplay: u16,
    vsync_start: u16,
    vsync_end: u16,
    vtotal: u16,
    vscan: u16,
    vrefresh: u32,
    flags: u32,
    type_: u32,
    name: [u8; 32],
}

#[repr(C)]
#[derive(Default)]
struct DrmModeCardRes {
    fb_id_ptr: u64,
    crtc_id_ptr: u64,
    connector_id_ptr: u64,
    encoder_id_ptr: u64,
    count_fbs: u32,
    count_crtcs: u32,
    count_connectors: u32,
    count_encoders: u32,
    min_width: u32,
    max_width: u32,
    min_height: u32,
    max_height: u32,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct DrmModeCrtc {
    pub(crate) set_connectors_ptr: u64,
    pub(crate) count_connectors: u32,
    pub(crate) crtc_id: u32,
    pub(crate) fb_id: u32,
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) gamma_size: u32,
    pub(crate) mode_valid: u32,
    pub(crate) mode: DrmModeModeinfo,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct DrmModeGetEncoder {
    pub(crate) encoder_id: u32,
    pub(crate) encoder_type: u32,
    pub(crate) crtc_id: u32,
    pub(crate) possible_crtcs: u32,
    pub(crate) possible_clones: u32,
}

#[repr(C)]
#[derive(Default)]
struct DrmModeGetConnector {
    encoders_ptr: u64,
    modes_ptr: u64,
    props_ptr: u64,
    prop_values_ptr: u64,
    count_modes: u32,
    count_props: u32,
    count_encoders: u32,
    encoder_id: u32,
    connector_id: u32,
    connector_type: u32,
    connector_type_id: u32,
    connection: u32,
    mm_width: u32,
    mm_height: u32,
    subpixel: u32,
    pad: u32,
}

#[repr(C)]
#[derive(Default)]
struct DrmModeGetPlaneRes {
    plane_id_ptr: u64,
    count_planes: u32,
}

#[repr(C)]
#[derive(Default)]
struct DrmModeGetPlane {
    plane_id: u32,
    crtc_id: u32,
    fb_id: u32,
    possible_crtcs: u32,
    gamma_size: u32,
    count_format_types: u32,
    format_type_ptr: u64,
}

#[repr(C)]
#[derive(Default)]
struct DrmModeGetProperty {
    values_ptr: u64,
    enum_blob_ptr: u64,
    prop_id: u32,
    flags: u32,
    name: [u8; 32],
    count_values: u32,
    count_enum_blobs: u32,
}

#[repr(C)]
#[derive(Default)]
struct DrmModeObjGetProperties {
    props_ptr: u64,
    prop_values_ptr: u64,
    count_props: u32,
    obj_id: u32,
    obj_type: u32,
}

#[repr(C)]
#[derive(Default)]
struct DrmModeGetBlob {
    blob_id: u32,
    length: u32,
    data: u64,
}

#[repr(C)]
#[derive(Default)]
struct DrmModeCreateBlob {
    data: u64,
    length: u32,
    blob_id: u32,
}

#[repr(C)]
#[derive(Default)]
struct DrmModeDestroyBlob {
    blob_id: u32,
}

#[repr(C)]
#[derive(Default)]
struct DrmModeFbCmd {
    fb_id: u32,
    width: u32,
    height: u32,
    pitch: u32,
    bpp: u32,
    depth: u32,
    handle: u32,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct DrmModeFbCmd2 {
    pub(crate) fb_id: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixel_format: u32,
    pub(crate) flags: u32,
    pub(crate) handles: [u32; 4],
    pub(crate) pitches: [u32; 4],
    pub(crate) offsets: [u32; 4],
    pub(crate) modifier: [u64; 4],
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct DrmModeCrtcPageFlip {
    pub(crate) crtc_id: u32,
    pub(crate) fb_id: u32,
    pub(crate) flags: u32,
    pub(crate) reserved: u32,
    pub(crate) user_data: u64,
}

#[repr(C)]
#[derive(Default)]
struct DrmModeCreateDumb {
    height: u32,
    width: u32,
    bpp: u32,
    flags: u32,
    handle: u32,
    pitch: u32,
    size: u64,
}

#[repr(C)]
#[derive(Default)]
struct DrmModeMapDumb {
    handle: u32,
    pad: u32,
    offset: u64,
}

#[repr(C)]
#[derive(Default)]
struct DrmModeDestroyDumb {
    handle: u32,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct DrmModeAtomic {
    pub(crate) flags: u32,
    pub(crate) count_objs: u32,
    pub(crate) objs_ptr: u64,
    pub(crate) count_props_ptr: u64,
    pub(crate) props_ptr: u64,
    pub(crate) prop_values_ptr: u64,
    pub(crate) reserved: u64,
    pub(crate) user_data: u64,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct DrmSyncobjCreate {
    pub(crate) handle: u32,
    pub(crate) flags: u32,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct DrmSyncobjDestroy {
    pub(crate) handle: u32,
    pub(crate) pad: u32,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct DrmSyncobjHandle {
    pub(crate) handle: u32,
    pub(crate) flags: u32,
    pub(crate) fd: i32,
    pub(crate) pad: u32,
    pub(crate) point: u64,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct DrmSyncobjArray {
    pub(crate) handles: u64,
    pub(crate) count_handles: u32,
    pub(crate) pad: u32,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct DrmSyncobjTimelineArray {
    pub(crate) handles: u64,
    pub(crate) points: u64,
    pub(crate) count_handles: u32,
    pub(crate) flags: u32,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct DrmSyncobjWait {
    pub(crate) handles: u64,
    pub(crate) timeout_nsec: i64,
    pub(crate) count_handles: u32,
    pub(crate) flags: u32,
    pub(crate) first_signaled: u32,
    pub(crate) pad: u32,
    pub(crate) deadline_nsec: u64,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct DrmSyncobjTimelineWait {
    pub(crate) handles: u64,
    pub(crate) points: u64,
    pub(crate) timeout_nsec: i64,
    pub(crate) count_handles: u32,
    pub(crate) flags: u32,
    pub(crate) first_signaled: u32,
    pub(crate) pad: u32,
    pub(crate) deadline_nsec: u64,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct DrmSyncobjTransfer {
    pub(crate) src_handle: u32,
    pub(crate) dst_handle: u32,
    pub(crate) src_point: u64,
    pub(crate) dst_point: u64,
    pub(crate) flags: u32,
    pub(crate) pad: u32,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct UdmabufCreate {
    pub(crate) memfd: u32,
    pub(crate) flags: u32,
    pub(crate) offset: u64,
    pub(crate) size: u64,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct DmaHeapAllocationData {
    pub(crate) len: u64,
    pub(crate) fd: u32,
    pub(crate) fd_flags: u32,
    pub(crate) heap_flags: u64,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct DmaBufSync {
    pub(crate) flags: u64,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct DmaBufExportSyncFile {
    pub(crate) flags: u32,
    pub(crate) fd: i32,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct DmaBufImportSyncFile {
    pub(crate) flags: u32,
    pub(crate) fd: i32,
}

// ---------------------------------------------------------------------------
// Safe-ish syscall helpers with documented unsafe boundaries
// ---------------------------------------------------------------------------

pub(crate) fn ioctl_ret<T>(fd: RawFd, request: u64, arg: &mut T) -> io::Result<i64> {
    // SAFETY: `arg` is a live, aligned, writable pointer to the struct whose
    // size was used to encode `request`; the ioctl only accesses it during the
    // call. Pointers embedded in the struct point to buffers that outlive it.
    let rc = unsafe { libc::ioctl(fd, request as libc::c_ulong, arg as *mut T) };
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(rc as i64)
    }
}

pub(crate) fn ioctl<T>(fd: RawFd, request: u64, arg: &mut T) -> io::Result<()> {
    ioctl_ret(fd, request, arg).map(|_| ())
}

pub(crate) fn open_path(path: &Path, flags: i32) -> io::Result<OwnedFd> {
    let c = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL"))?;
    // SAFETY: `c` is a valid NUL-terminated path for the duration of the call.
    let fd = unsafe { libc::open(c.as_ptr(), flags | libc::O_CLOEXEC) };
    if fd < 0 {
        Err(io::Error::last_os_error())
    } else {
        // SAFETY: open returned a new owned descriptor.
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }
}

pub(crate) fn poll_fd(fd: RawFd, events: i16, timeout_ms: i32) -> io::Result<i16> {
    let mut pfd = libc::pollfd {
        fd,
        events,
        revents: 0,
    };
    loop {
        // SAFETY: `pfd` is a valid pollfd array of length 1.
        let rc = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
        if rc < 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            return Err(err);
        }
        if rc == 0 {
            return Ok(0);
        }
        return Ok(pfd.revents);
    }
}

pub(crate) fn sync_file_signaled(fd: RawFd) -> Result<bool, String> {
    match poll_fd(fd, libc::POLLIN, 0) {
        Ok(revents) => Ok(revents & libc::POLLIN != 0),
        Err(e) => Err(io_err(&e)),
    }
}

pub(crate) fn wait_event(fd: RawFd, timeout_ms: i32) -> Result<Option<EventPayload>, String> {
    let revents = match poll_fd(fd, libc::POLLIN, timeout_ms) {
        Ok(r) => r,
        Err(e) => return Err(io_err(&e)),
    };
    if revents == 0 {
        return Ok(None);
    }
    let mut buf = [0u8; 256];
    // SAFETY: buffer is valid and `fd` is an open DRM descriptor.
    let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
    if n < 0 {
        return Err(io_err(&io::Error::last_os_error()));
    }
    let n = n as usize;
    if n < 8 {
        return Err(format!("short event read={n}"));
    }
    let ty = u32::from_ne_bytes(buf[0..4].try_into().unwrap());
    let len = u32::from_ne_bytes(buf[4..8].try_into().unwrap());
    if len as usize > n {
        return Err(format!("event length={len} read={n}"));
    }
    if (ty == DRM_EVENT_VBLANK || ty == DRM_EVENT_FLIP_COMPLETE) && n >= 32 {
        let user_data = u64::from_ne_bytes(buf[8..16].try_into().unwrap());
        let tv_sec = u32::from_ne_bytes(buf[16..20].try_into().unwrap());
        let tv_usec = u32::from_ne_bytes(buf[20..24].try_into().unwrap());
        let sequence = u32::from_ne_bytes(buf[24..28].try_into().unwrap());
        let crtc_id = u32::from_ne_bytes(buf[28..32].try_into().unwrap());
        return Ok(Some(EventPayload {
            ty,
            length: len,
            user_data,
            tv_sec,
            tv_usec,
            sequence,
            crtc_id,
        }));
    }
    Ok(Some(EventPayload {
        ty,
        length: len,
        user_data: 0,
        tv_sec: 0,
        tv_usec: 0,
        sequence: 0,
        crtc_id: 0,
    }))
}

pub(crate) struct EventPayload {
    pub(crate) ty: u32,
    pub(crate) length: u32,
    pub(crate) user_data: u64,
    pub(crate) tv_sec: u32,
    pub(crate) tv_usec: u32,
    pub(crate) sequence: u32,
    pub(crate) crtc_id: u32,
}

pub(crate) fn event_name(ty: u32) -> &'static str {
    match ty {
        DRM_EVENT_VBLANK => "VBLANK",
        DRM_EVENT_FLIP_COMPLETE => "FLIP_COMPLETE",
        0x03 => "CRTC_SEQUENCE",
        _ => "OTHER",
    }
}

pub(crate) fn cstr_bytes(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

pub(crate) fn fourcc(code: u32) -> String {
    let bytes = code.to_le_bytes();
    if bytes.iter().all(|b| b.is_ascii_graphic()) {
        String::from_utf8_lossy(&bytes).into_owned()
    } else {
        format!("0x{code:08x}")
    }
}

pub(crate) fn connector_type_name(t: u32) -> &'static str {
    match t {
        0 => "UNKNOWN",
        1 => "VGA",
        2 => "DVI-I",
        3 => "DVI-D",
        4 => "DVI-A",
        5 => "Composite",
        6 => "SVIDEO",
        7 => "LVDS",
        8 => "Component",
        9 => "9PinDIN",
        10 => "DisplayPort",
        11 => "HDMI-A",
        12 => "HDMI-B",
        13 => "TV",
        14 => "eDP",
        15 => "VIRTUAL",
        16 => "DSI",
        17 => "DPI",
        18 => "WRITEBACK",
        19 => "SPI",
        20 => "USB",
        _ => "OTHER",
    }
}

pub(crate) fn connection_name(c: u32) -> &'static str {
    match c {
        0 => "unknown",
        1 => "connected",
        2 => "disconnected",
        3 => "not_connected",
        _ => "other",
    }
}

pub(crate) fn plane_type_name(t: u64) -> &'static str {
    match t {
        DRM_PLANE_TYPE_OVERLAY => "OVERLAY",
        DRM_PLANE_TYPE_PRIMARY => "PRIMARY",
        DRM_PLANE_TYPE_CURSOR => "CURSOR",
        _ => "UNKNOWN",
    }
}

fn encoder_type_name(t: u32) -> &'static str {
    match t {
        DRM_MODE_ENCODER_VIRTUAL => "VIRTUAL",
        0 => "NONE",
        1 => "DAC",
        2 => "TMDS",
        6 => "DSI",
        _ => "OTHER",
    }
}

// ---------------------------------------------------------------------------
// DRM object helpers
// ---------------------------------------------------------------------------

pub(crate) fn get_version(fd: RawFd) -> io::Result<(String, String, String)> {
    let mut name = [0u8; 64];
    let mut date = [0u8; 32];
    let mut desc = [0u8; 128];
    let mut v = DrmVersion {
        name_len: name.len(),
        name: name.as_mut_ptr(),
        date_len: date.len(),
        date: date.as_mut_ptr(),
        desc_len: desc.len(),
        desc: desc.as_mut_ptr(),
        ..Default::default()
    };
    ioctl(fd, DRM_IOCTL_VERSION, &mut v)?;
    Ok((cstr_bytes(&name), cstr_bytes(&date), cstr_bytes(&desc)))
}

pub(crate) fn get_cap(fd: RawFd, cap: u64) -> io::Result<u64> {
    let mut g = DrmGetCap {
        capability: cap,
        value: 0,
    };
    ioctl(fd, DRM_IOCTL_GET_CAP, &mut g)?;
    Ok(g.value)
}

pub(crate) fn set_client_cap(fd: RawFd, cap: u64, value: u64) -> io::Result<()> {
    let mut g = DrmSetClientCap {
        capability: cap,
        value,
    };
    ioctl(fd, DRM_IOCTL_SET_CLIENT_CAP, &mut g)
}

fn get_prop_name(fd: RawFd, prop_id: u32) -> io::Result<String> {
    let mut p = DrmModeGetProperty {
        prop_id,
        ..Default::default()
    };
    ioctl(fd, DRM_IOCTL_MODE_GETPROPERTY, &mut p)?;
    Ok(cstr_bytes(&p.name))
}

impl Default for DrmVersion {
    fn default() -> Self {
        Self {
            version_major: 0,
            version_minor: 0,
            version_patchlevel: 0,
            name_len: 0,
            name: std::ptr::null_mut(),
            date_len: 0,
            date: std::ptr::null_mut(),
            desc_len: 0,
            desc: std::ptr::null_mut(),
        }
    }
}

#[derive(Clone)]
pub(crate) struct PropVal {
    pub(crate) id: u32,
    pub(crate) value: u64,
    pub(crate) name: String,
}

#[derive(Clone)]
pub(crate) struct PropList {
    pub(crate) vals: Vec<PropVal>,
}

impl PropList {
    pub(crate) fn find(&self, name: &str) -> Option<&PropVal> {
        self.vals.iter().find(|p| p.name == name)
    }

    pub(crate) fn names(&self) -> String {
        let mut names: Vec<&str> = self.vals.iter().map(|p| p.name.as_str()).collect();
        names.sort_unstable();
        names.join(",")
    }
}

pub(crate) fn obj_props(fd: RawFd, obj_id: u32, obj_type: u32) -> io::Result<PropList> {
    let mut first = DrmModeObjGetProperties {
        obj_id,
        obj_type,
        ..Default::default()
    };
    ioctl(fd, DRM_IOCTL_MODE_OBJ_GETPROPERTIES, &mut first)?;
    let count = first.count_props as usize;
    let mut ids = vec![0u32; count];
    let mut values = vec![0u64; count];
    if count > 0 {
        let mut second = DrmModeObjGetProperties {
            props_ptr: ids.as_mut_ptr() as u64,
            prop_values_ptr: values.as_mut_ptr() as u64,
            count_props: count as u32,
            obj_id,
            obj_type,
        };
        ioctl(fd, DRM_IOCTL_MODE_OBJ_GETPROPERTIES, &mut second)?;
    }
    let mut vals = Vec::with_capacity(count);
    for (id, value) in ids.iter().zip(values.iter()) {
        let name = get_prop_name(fd, *id).unwrap_or_else(|_| format!("prop{id}"));
        vals.push(PropVal {
            id: *id,
            value: *value,
            name,
        });
    }
    Ok(PropList { vals })
}

fn get_blob(fd: RawFd, blob_id: u32) -> io::Result<Vec<u8>> {
    let mut b = DrmModeGetBlob {
        blob_id,
        length: 0,
        data: 0,
    };
    ioctl(fd, DRM_IOCTL_MODE_GETPROPBLOB, &mut b)?;
    let len = b.length as usize;
    if len == 0 {
        return Ok(Vec::new());
    }
    if len > 65536 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "blob exceeds 64 KiB bound",
        ));
    }
    let mut data = vec![0u8; len];
    let mut b2 = DrmModeGetBlob {
        blob_id,
        length: len as u32,
        data: data.as_mut_ptr() as u64,
    };
    ioctl(fd, DRM_IOCTL_MODE_GETPROPBLOB, &mut b2)?;
    Ok(data)
}

pub(crate) struct Resources {
    pub(crate) fbs: Vec<u32>,
    pub(crate) crtcs: Vec<u32>,
    pub(crate) connectors: Vec<u32>,
    pub(crate) encoders: Vec<u32>,
    pub(crate) min_width: u32,
    pub(crate) max_width: u32,
    pub(crate) min_height: u32,
    pub(crate) max_height: u32,
}

pub(crate) fn resources(fd: RawFd) -> io::Result<Resources> {
    let mut res = Resources {
        fbs: Vec::new(),
        crtcs: Vec::new(),
        connectors: Vec::new(),
        encoders: Vec::new(),
        min_width: 0,
        max_width: 0,
        min_height: 0,
        max_height: 0,
    };
    let mut info = DrmModeCardRes::default();
    ioctl(fd, DRM_IOCTL_MODE_GETRESOURCES, &mut info)?;
    let mut fbs = vec![0u32; info.count_fbs as usize];
    let mut crtcs = vec![0u32; info.count_crtcs as usize];
    let mut connectors = vec![0u32; info.count_connectors as usize];
    let mut encoders = vec![0u32; info.count_encoders as usize];
    let mut second = DrmModeCardRes {
        fb_id_ptr: fbs.as_mut_ptr() as u64,
        crtc_id_ptr: crtcs.as_mut_ptr() as u64,
        connector_id_ptr: connectors.as_mut_ptr() as u64,
        encoder_id_ptr: encoders.as_mut_ptr() as u64,
        count_fbs: info.count_fbs,
        count_crtcs: info.count_crtcs,
        count_connectors: info.count_connectors,
        count_encoders: info.count_encoders,
        ..Default::default()
    };
    ioctl(fd, DRM_IOCTL_MODE_GETRESOURCES, &mut second)?;
    fbs.truncate(second.count_fbs as usize);
    crtcs.truncate(second.count_crtcs as usize);
    connectors.truncate(second.count_connectors as usize);
    encoders.truncate(second.count_encoders as usize);
    res.fbs = fbs;
    res.crtcs = crtcs;
    res.connectors = connectors;
    res.encoders = encoders;
    res.min_width = second.min_width;
    res.max_width = second.max_width;
    res.min_height = second.min_height;
    res.max_height = second.max_height;
    Ok(res)
}

#[derive(Clone)]
pub(crate) struct ConnectorInfo {
    pub(crate) id: u32,
    pub(crate) connector_type: u32,
    pub(crate) connector_type_id: u32,
    pub(crate) connection: u32,
    pub(crate) encoder_id: u32,
    pub(crate) modes: Vec<DrmModeModeinfo>,
    pub(crate) props: PropList,
}

pub(crate) fn get_connector(fd: RawFd, connector_id: u32) -> io::Result<ConnectorInfo> {
    let mut first = DrmModeGetConnector {
        connector_id,
        ..Default::default()
    };
    ioctl(fd, DRM_IOCTL_MODE_GETCONNECTOR, &mut first)?;
    let mut encoders = vec![0u32; first.count_encoders as usize];
    let mut modes = vec![DrmModeModeinfo::default(); first.count_modes as usize];
    let mut props = vec![0u32; first.count_props as usize];
    let mut values = vec![0u64; first.count_props as usize];
    let mut second = DrmModeGetConnector {
        encoders_ptr: encoders.as_mut_ptr() as u64,
        modes_ptr: modes.as_mut_ptr() as u64,
        props_ptr: props.as_mut_ptr() as u64,
        prop_values_ptr: values.as_mut_ptr() as u64,
        count_modes: modes.len() as u32,
        count_props: props.len() as u32,
        count_encoders: encoders.len() as u32,
        connector_id,
        ..Default::default()
    };
    ioctl(fd, DRM_IOCTL_MODE_GETCONNECTOR, &mut second)?;
    modes.truncate(second.count_modes as usize);
    props.truncate(second.count_props as usize);
    values.truncate(second.count_props as usize);
    let mut vals = Vec::with_capacity(props.len());
    for (id, value) in props.iter().zip(values.iter()) {
        let name = get_prop_name(fd, *id).unwrap_or_else(|_| format!("prop{id}"));
        vals.push(PropVal {
            id: *id,
            value: *value,
            name,
        });
    }
    Ok(ConnectorInfo {
        id: second.connector_id,
        connector_type: second.connector_type,
        connector_type_id: second.connector_type_id,
        connection: second.connection,
        encoder_id: second.encoder_id,
        modes,
        props: PropList { vals },
    })
}

struct PlaneInfo {
    id: u32,
    crtc_id: u32,
    fb_id: u32,
    possible_crtcs: u32,
    formats: Vec<u32>,
    props: PropList,
}

fn get_plane(fd: RawFd, plane_id: u32) -> io::Result<PlaneInfo> {
    let mut first = DrmModeGetPlane {
        plane_id,
        ..Default::default()
    };
    ioctl(fd, DRM_IOCTL_MODE_GETPLANE, &mut first)?;
    let mut formats = vec![0u32; first.count_format_types as usize];
    let mut second = DrmModeGetPlane {
        plane_id,
        count_format_types: formats.len() as u32,
        format_type_ptr: formats.as_mut_ptr() as u64,
        ..Default::default()
    };
    ioctl(fd, DRM_IOCTL_MODE_GETPLANE, &mut second)?;
    formats.truncate(second.count_format_types as usize);
    let props =
        obj_props(fd, plane_id, DRM_MODE_OBJECT_PLANE).unwrap_or(PropList { vals: Vec::new() });
    Ok(PlaneInfo {
        id: plane_id,
        crtc_id: second.crtc_id,
        fb_id: second.fb_id,
        possible_crtcs: second.possible_crtcs,
        formats,
        props,
    })
}

pub(crate) fn plane_resources(fd: RawFd) -> io::Result<Vec<u32>> {
    let mut first = DrmModeGetPlaneRes::default();
    ioctl(fd, DRM_IOCTL_MODE_GETPLANERESOURCES, &mut first)?;
    let mut ids = vec![0u32; first.count_planes as usize];
    let mut second = DrmModeGetPlaneRes {
        plane_id_ptr: ids.as_mut_ptr() as u64,
        count_planes: ids.len() as u32,
    };
    ioctl(fd, DRM_IOCTL_MODE_GETPLANERESOURCES, &mut second)?;
    ids.truncate(second.count_planes as usize);
    Ok(ids)
}

pub(crate) fn get_encoder(fd: RawFd, encoder_id: u32) -> io::Result<DrmModeGetEncoder> {
    let mut e = DrmModeGetEncoder {
        encoder_id,
        ..Default::default()
    };
    ioctl(fd, DRM_IOCTL_MODE_GETENCODER, &mut e)?;
    Ok(e)
}

pub(crate) fn get_crtc(fd: RawFd, crtc_id: u32) -> io::Result<DrmModeCrtc> {
    let mut c = DrmModeCrtc {
        crtc_id,
        ..Default::default()
    };
    ioctl(fd, DRM_IOCTL_MODE_GETCRTC, &mut c)?;
    Ok(c)
}

fn parse_modifier_blob(blob: &[u8]) -> (u32, u32) {
    if blob.len() < 24 {
        return (0, 0);
    }
    let count_formats = u32::from_ne_bytes(blob[8..12].try_into().unwrap());
    let count_modifiers = u32::from_ne_bytes(blob[16..20].try_into().unwrap());
    (count_formats, count_modifiers)
}

// ---------------------------------------------------------------------------
// Dumb buffers and framebuffers
// ---------------------------------------------------------------------------

pub(crate) struct Dumb {
    pub(crate) handle: u32,
    pub(crate) pitch: u32,
    pub(crate) size: u64,
    pub(crate) map_offset: u64,
}

pub(crate) fn create_dumb(fd: RawFd, width: u32, height: u32) -> io::Result<Dumb> {
    let mut c = DrmModeCreateDumb {
        height,
        width,
        bpp: 32,
        ..Default::default()
    };
    ioctl(fd, DRM_IOCTL_MODE_CREATE_DUMB, &mut c)?;
    let mut m = DrmModeMapDumb {
        handle: c.handle,
        pad: 0,
        offset: 0,
    };
    ioctl(fd, DRM_IOCTL_MODE_MAP_DUMB, &mut m)?;
    Ok(Dumb {
        handle: c.handle,
        pitch: c.pitch,
        size: c.size,
        map_offset: m.offset,
    })
}

pub(crate) fn destroy_dumb(fd: RawFd, handle: u32) -> io::Result<()> {
    let mut d = DrmModeDestroyDumb { handle };
    ioctl(fd, DRM_IOCTL_MODE_DESTROY_DUMB, &mut d)
}

pub(crate) fn add_fb(
    fd: RawFd,
    dumb: &Dumb,
    width: u32,
    height: u32,
) -> io::Result<(u32, &'static str)> {
    let mut f = DrmModeFbCmd2 {
        width,
        height,
        pixel_format: DRM_FORMAT_XRGB8888,
        flags: 0,
        handles: [dumb.handle, 0, 0, 0],
        pitches: [dumb.pitch, 0, 0, 0],
        offsets: [0; 4],
        modifier: [0; 4],
        ..Default::default()
    };
    match ioctl(fd, DRM_IOCTL_MODE_ADDFB2, &mut f) {
        Ok(()) => Ok((f.fb_id, "ADDFB2")),
        Err(e2) => {
            let mut legacy = DrmModeFbCmd {
                width,
                height,
                pitch: dumb.pitch,
                bpp: 32,
                depth: 24,
                handle: dumb.handle,
                ..Default::default()
            };
            match ioctl(fd, DRM_IOCTL_MODE_ADDFB, &mut legacy) {
                Ok(()) => Ok((legacy.fb_id, "ADDFB")),
                Err(_) => Err(e2),
            }
        }
    }
}

pub(crate) fn rmfb(fd: RawFd, fb_id: u32) -> io::Result<()> {
    let mut id = fb_id;
    ioctl(fd, DRM_IOCTL_MODE_RMFB, &mut id)
}

pub(crate) struct Mapping {
    ptr: *mut u8,
    len: usize,
}

impl Mapping {
    pub(crate) fn new(fd: RawFd, offset: u64, len: u64) -> io::Result<Self> {
        let len = len as usize;
        if len == 0 || len > 64 * 1024 * 1024 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "dumb buffer size out of bound",
            ));
        }
        // SAFETY: mapping an anonymous-requested, fd-backed private shared
        // region of `len` bytes at the MAP_DUMB offset; the kernel validates
        // offset/length. The region is unmapped in Drop.
        let ptr = unsafe {
            libc::mmap(
                ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd,
                offset as libc::off_t,
            )
        };
        if ptr == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            ptr: ptr.cast(),
            len,
        })
    }

    fn fill(&mut self, width: u32, height: u32, pitch: u32, frame: u32) -> Option<u8> {
        if width == 0 || height == 0 || pitch < width.saturating_mul(4) {
            return None;
        }
        let span = (pitch as usize).checked_mul(height as usize)?;
        if span > self.len {
            return None;
        }
        // SAFETY: `span <= self.len` and the mapping is owned and writable for
        // its full length.
        let slice = unsafe { std::slice::from_raw_parts_mut(self.ptr, span) };
        for y in 0..height {
            let row = (y as usize) * (pitch as usize);
            for x in 0..width {
                let b = x.wrapping_add(frame.wrapping_mul(7)) as u8;
                let g = y.wrapping_add(frame.wrapping_mul(13)) as u8;
                let r = frame.wrapping_mul(29).wrapping_add(17) as u8;
                let i = row + (x as usize) * 4;
                slice[i] = b;
                slice[i + 1] = g;
                slice[i + 2] = r;
                slice[i + 3] = 0xff;
            }
        }
        Some(slice[0])
    }

    fn first_pixel(&self) -> Option<u8> {
        if self.len == 0 {
            return None;
        }
        // SAFETY: self.len > 0 and the mapping is valid.
        Some(unsafe { *self.ptr })
    }

    fn fill_const(&mut self, value: u8) {
        // SAFETY: the mapping is owned and writable for its full length.
        let slice = unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) };
        slice.fill(value);
    }

    pub(crate) fn first_bytes(&self) -> Option<[u8; 4]> {
        if self.len < 4 {
            return None;
        }
        let mut out = [0u8; 4];
        // SAFETY: self.len >= 4 and the mapping is valid for reads.
        let slice = unsafe { std::slice::from_raw_parts(self.ptr, 4) };
        out.copy_from_slice(slice);
        Some(out)
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        // SAFETY: the mapping is owned and valid for `self.len` bytes.
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }

    pub(crate) fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: the mapping is owned and writable for `self.len` bytes.
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            // SAFETY: pointer/len came from a successful mmap in `new`.
            unsafe {
                libc::munmap(self.ptr.cast(), self.len);
            }
        }
    }
}

/// Deterministic XRGB8888 cloud pattern used by the court's independent pixel
/// oracle (kept in sync with the court's expected RGB function).
pub(crate) fn fill_pattern(buf: &mut [u8], width: u32, height: u32, frame: u32) -> bool {
    let Some(pitch) = (width as usize).checked_mul(4) else {
        return false;
    };
    let Some(span) = pitch.checked_mul(height as usize) else {
        return false;
    };
    if buf.len() < span {
        return false;
    }
    for y in 0..height {
        let row = (y as usize) * pitch;
        for x in 0..width {
            let b = frame
                .wrapping_mul(17)
                .wrapping_add(x.wrapping_mul(3))
                .wrapping_add(y.wrapping_mul(5)) as u8;
            let g = frame
                .wrapping_mul(29)
                .wrapping_add(x.wrapping_mul(7))
                .wrapping_add(y.wrapping_mul(11)) as u8;
            let r = frame
                .wrapping_mul(43)
                .wrapping_add(x.wrapping_mul(13))
                .wrapping_add(y.wrapping_mul(2)) as u8;
            let i = row + (x as usize) * 4;
            buf[i] = b;
            buf[i + 1] = g;
            buf[i + 2] = r;
            buf[i + 3] = 0xff;
        }
    }
    true
}

// ---------------------------------------------------------------------------
// Kernel config and module/device discovery
// ---------------------------------------------------------------------------

fn probe_kernel(receipt: &mut Receipt) {
    let mut uts: libc::utsname = unsafe { std::mem::zeroed() };
    // SAFETY: `uts` is a valid writable utsname buffer.
    let rc = unsafe { libc::uname(&mut uts) };
    let release = if rc == 0 {
        cstr_bytes(
            uts.release
                .iter()
                .map(|&c| c as u8)
                .collect::<Vec<u8>>()
                .as_slice(),
        )
    } else {
        "unknown".to_string()
    };
    receipt.ok("kernel_release", &release);

    let config_path = "/tmp/kernel-config";
    let symbols = [
        ("DRM", None),
        ("DRM_KMS_HELPER", None),
        ("DRM_GEM_SHMEM_HELPER", None),
        ("DRM_VKMS", None),
        ("DRM_VIRTIO_GPU", None),
        ("UDMABUF", None),
        ("DMABUF_HEAPS", None),
        ("DMABUF_HEAPS_SYSTEM", None),
        ("DMABUF_HEAPS_CMA", None),
        ("DRM_SYNCOBJ", Some("not_a_kernel_config_symbol")),
        ("VIRTIO", None),
        ("VIRTIO_PCI", None),
        ("VIRTIO_BLK", None),
        ("EXT4_FS", None),
        ("NET_9P", None),
        ("NET_9P_VIRTIO", None),
        ("9P_FS", None),
        ("DEVTMPFS", None),
        ("IKCONFIG_PROC", None),
        ("MODULE_COMPRESS", None),
        ("MODULE_SIG_FORCE", None),
    ];
    match fs::read_to_string(config_path) {
        Ok(text) => {
            receipt.ok("kernel_config_source", config_path);
            for (sym, note) in symbols {
                let key = format!("kconfig_{sym}");
                if let Some(n) = note {
                    receipt.ok(&key, &format!("absent note={n}"));
                    continue;
                }
                let val = text
                    .lines()
                    .find_map(|line| {
                        if let Some(rest) = line.strip_prefix(&format!("CONFIG_{sym}=")) {
                            Some(rest.to_string())
                        } else if line == format!("# CONFIG_{sym} is not set") {
                            Some("not_set".to_string())
                        } else {
                            None
                        }
                    })
                    .unwrap_or_else(|| "absent".to_string());
                receipt.ok(&key, &val);
            }
        }
        Err(e) => receipt.unsupported(
            "kernel_config_source",
            &format!("{config_path} {}", io_err(&e)),
        ),
    }

    for m in ["vkms", "virtio_gpu", "drm", "9p", "9pnet_virtio"] {
        let loaded = Path::new(&format!("/sys/module/{m}")).exists();
        emit(
            &format!("module_{m}"),
            if loaded { "loaded" } else { "absent" },
        );
    }
}

fn dri_nodes() -> Vec<String> {
    let mut names = Vec::new();
    if let Ok(entries) = fs::read_dir("/dev/dri") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("card") || name.starts_with("renderD") {
                names.push(name);
            }
        }
    }
    names.sort();
    names
}

// ---------------------------------------------------------------------------
// syncobj qualification
// ---------------------------------------------------------------------------

fn syncobj_binary(fd: RawFd) -> Result<String, String> {
    let mut create = DrmSyncobjCreate {
        handle: 0,
        flags: 0,
    };
    ioctl(fd, DRM_IOCTL_SYNCOBJ_CREATE, &mut create)
        .map_err(|e| format!("create {}", io_err(&e)))?;
    let handle = create.handle;
    let mut handle_arr = [handle];
    let mut signal = DrmSyncobjArray {
        handles: handle_arr.as_mut_ptr() as u64,
        count_handles: 1,
        pad: 0,
    };
    ioctl(fd, DRM_IOCTL_SYNCOBJ_SIGNAL, &mut signal)
        .map_err(|e| format!("signal {}", io_err(&e)))?;
    let mut wait = DrmSyncobjWait {
        handles: handle_arr.as_mut_ptr() as u64,
        timeout_nsec: 1_000_000_000,
        count_handles: 1,
        flags: 0,
        ..Default::default()
    };
    ioctl(fd, DRM_IOCTL_SYNCOBJ_WAIT, &mut wait).map_err(|e| format!("wait {}", io_err(&e)))?;

    let mut export = DrmSyncobjHandle {
        handle,
        flags: DRM_SYNCOBJ_HANDLE_TO_FD_FLAGS_EXPORT_SYNC_FILE,
        fd: -1,
        pad: 0,
        point: 0,
    };
    ioctl(fd, DRM_IOCTL_SYNCOBJ_HANDLE_TO_FD, &mut export)
        .map_err(|e| format!("export {}", io_err(&e)))?;
    if export.fd < 0 {
        return Err("export returned no fd".to_string());
    }
    // SAFETY: kernel returned a new owned sync_file fd.
    let exported = unsafe { OwnedFd::from_raw_fd(export.fd) };
    let signaled = sync_file_signaled(exported.as_raw_fd())?;

    // Import into a pre-created syncobj handle (handle=0 is not a valid
    // target for IMPORT_SYNC_FILE; the kernel returns ENOENT).
    let mut import_target = DrmSyncobjCreate {
        handle: 0,
        flags: 0,
    };
    ioctl(fd, DRM_IOCTL_SYNCOBJ_CREATE, &mut import_target)
        .map_err(|e| format!("import_target_create {}", io_err(&e)))?;
    let imported = import_target.handle;
    let mut import = DrmSyncobjHandle {
        handle: imported,
        flags: DRM_SYNCOBJ_FD_TO_HANDLE_FLAGS_IMPORT_SYNC_FILE,
        fd: exported.as_raw_fd(),
        pad: 0,
        point: 0,
    };
    ioctl(fd, DRM_IOCTL_SYNCOBJ_FD_TO_HANDLE, &mut import)
        .map_err(|e| format!("import {}", io_err(&e)))?;
    let mut imported_arr = [imported];
    let mut wait2 = DrmSyncobjWait {
        handles: imported_arr.as_mut_ptr() as u64,
        timeout_nsec: 1_000_000_000,
        count_handles: 1,
        flags: 0,
        ..Default::default()
    };
    ioctl(fd, DRM_IOCTL_SYNCOBJ_WAIT, &mut wait2)
        .map_err(|e| format!("import_wait {}", io_err(&e)))?;

    let mut destroy = DrmSyncobjDestroy {
        handle: imported,
        pad: 0,
    };
    let _ = ioctl(fd, DRM_IOCTL_SYNCOBJ_DESTROY, &mut destroy);
    let mut destroy = DrmSyncobjDestroy { handle, pad: 0 };
    let _ = ioctl(fd, DRM_IOCTL_SYNCOBJ_DESTROY, &mut destroy);
    drop(exported);
    Ok(format!(
        "signal=OK wait=OK export=OK export_signaled={} import=OK",
        if signaled { "yes" } else { "no" }
    ))
}

fn syncobj_timeline(fd: RawFd) -> Result<String, String> {
    let mut create = DrmSyncobjCreate {
        handle: 0,
        flags: 0,
    };
    ioctl(fd, DRM_IOCTL_SYNCOBJ_CREATE, &mut create)
        .map_err(|e| format!("create {}", io_err(&e)))?;
    let handle = create.handle;
    let mut handle_arr = [handle];
    let mut point = 7u64;
    let mut signal = DrmSyncobjTimelineArray {
        handles: handle_arr.as_mut_ptr() as u64,
        points: (&mut point as *mut u64) as u64,
        count_handles: 1,
        flags: 0,
    };
    ioctl(fd, DRM_IOCTL_SYNCOBJ_TIMELINE_SIGNAL, &mut signal)
        .map_err(|e| format!("timeline_signal {}", io_err(&e)))?;

    let mut queried = [0u64; 1];
    let mut query = DrmSyncobjTimelineArray {
        handles: handle_arr.as_mut_ptr() as u64,
        points: queried.as_mut_ptr() as u64,
        count_handles: 1,
        flags: DRM_SYNCOBJ_QUERY_FLAGS_LAST_SUBMITTED,
    };
    ioctl(fd, DRM_IOCTL_SYNCOBJ_QUERY, &mut query)
        .map_err(|e| format!("timeline_query {}", io_err(&e)))?;

    let mut wait = DrmSyncobjTimelineWait {
        handles: handle_arr.as_mut_ptr() as u64,
        points: (&mut point as *mut u64) as u64,
        timeout_nsec: 1_000_000_000,
        count_handles: 1,
        flags: 0,
        ..Default::default()
    };
    ioctl(fd, DRM_IOCTL_SYNCOBJ_TIMELINE_WAIT, &mut wait)
        .map_err(|e| format!("timeline_wait {}", io_err(&e)))?;

    let mut export = DrmSyncobjHandle {
        handle,
        flags: DRM_SYNCOBJ_HANDLE_TO_FD_FLAGS_EXPORT_SYNC_FILE
            | DRM_SYNCOBJ_HANDLE_TO_FD_FLAGS_TIMELINE,
        fd: -1,
        pad: 0,
        point: 7,
    };
    ioctl(fd, DRM_IOCTL_SYNCOBJ_HANDLE_TO_FD, &mut export)
        .map_err(|e| format!("timeline_export {}", io_err(&e)))?;
    if export.fd < 0 {
        return Err("timeline_export returned no fd".to_string());
    }
    // SAFETY: kernel returned a new owned sync_file fd.
    let exported = unsafe { OwnedFd::from_raw_fd(export.fd) };
    let signaled = sync_file_signaled(exported.as_raw_fd())?;

    // Timeline syncobjs must also exist before IMPORT_SYNC_FILE imports a
    // point into them.
    let mut import_target = DrmSyncobjCreate {
        handle: 0,
        flags: 0,
    };
    ioctl(fd, DRM_IOCTL_SYNCOBJ_CREATE, &mut import_target)
        .map_err(|e| format!("timeline_import_target_create {}", io_err(&e)))?;
    let imported = import_target.handle;
    let mut import = DrmSyncobjHandle {
        handle: imported,
        flags: DRM_SYNCOBJ_FD_TO_HANDLE_FLAGS_IMPORT_SYNC_FILE
            | DRM_SYNCOBJ_FD_TO_HANDLE_FLAGS_TIMELINE,
        fd: exported.as_raw_fd(),
        pad: 0,
        point: 7,
    };
    ioctl(fd, DRM_IOCTL_SYNCOBJ_FD_TO_HANDLE, &mut import)
        .map_err(|e| format!("timeline_import {}", io_err(&e)))?;
    let mut imported_arr = [imported];
    let mut wait2 = DrmSyncobjTimelineWait {
        handles: imported_arr.as_mut_ptr() as u64,
        points: (&mut point as *mut u64) as u64,
        timeout_nsec: 1_000_000_000,
        count_handles: 1,
        flags: 0,
        ..Default::default()
    };
    ioctl(fd, DRM_IOCTL_SYNCOBJ_TIMELINE_WAIT, &mut wait2)
        .map_err(|e| format!("timeline_import_wait {}", io_err(&e)))?;

    let mut destroy = DrmSyncobjDestroy {
        handle: imported,
        pad: 0,
    };
    let _ = ioctl(fd, DRM_IOCTL_SYNCOBJ_DESTROY, &mut destroy);
    let mut destroy = DrmSyncobjDestroy { handle, pad: 0 };
    let _ = ioctl(fd, DRM_IOCTL_SYNCOBJ_DESTROY, &mut destroy);
    drop(exported);
    Ok(format!(
        "signal=OK query={} wait=OK export=OK export_signaled={} import=OK",
        queried[0],
        if signaled { "yes" } else { "no" }
    ))
}

pub(crate) fn syncobj_import_sync_file(fd: RawFd, sync_fd: RawFd) -> Result<(), String> {
    let mut target = DrmSyncobjCreate {
        handle: 0,
        flags: 0,
    };
    ioctl(fd, DRM_IOCTL_SYNCOBJ_CREATE, &mut target)
        .map_err(|e| format!("create {}", io_err(&e)))?;
    let handle = target.handle;
    let mut import = DrmSyncobjHandle {
        handle,
        flags: DRM_SYNCOBJ_FD_TO_HANDLE_FLAGS_IMPORT_SYNC_FILE,
        fd: sync_fd,
        pad: 0,
        point: 0,
    };
    if let Err(e) = ioctl(fd, DRM_IOCTL_SYNCOBJ_FD_TO_HANDLE, &mut import) {
        let mut destroy = DrmSyncobjDestroy { handle, pad: 0 };
        let _ = ioctl(fd, DRM_IOCTL_SYNCOBJ_DESTROY, &mut destroy);
        return Err(format!("import {}", io_err(&e)));
    }
    let mut handles = [handle];
    let mut wait = DrmSyncobjWait {
        handles: handles.as_mut_ptr() as u64,
        timeout_nsec: 1_000_000_000,
        count_handles: 1,
        flags: 0,
        ..Default::default()
    };
    let wait_res = ioctl(fd, DRM_IOCTL_SYNCOBJ_WAIT, &mut wait);
    let mut destroy = DrmSyncobjDestroy { handle, pad: 0 };
    let _ = ioctl(fd, DRM_IOCTL_SYNCOBJ_DESTROY, &mut destroy);
    wait_res.map_err(|e| format!("wait {}", io_err(&e)))
}

// ---------------------------------------------------------------------------
// DMA-BUF exporters and PRIME
// ---------------------------------------------------------------------------

struct HeapBuf {
    name: String,
    fd: OwnedFd,
}

struct Providers {
    udmabuf: Option<OwnedFd>,
    udmabuf_detail: String,
    heaps: Vec<HeapBuf>,
    heap_detail: String,
}

const DMABUF_SIZE: u64 = 16384;

pub(crate) fn make_memfd(name: &str, size: u64) -> io::Result<OwnedFd> {
    let c = CString::new(name).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "name"))?;
    // SAFETY: valid NUL-terminated name; flags are standard memfd flags.
    let fd = unsafe { libc::memfd_create(c.as_ptr(), libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: new owned fd.
    let owned = unsafe { OwnedFd::from_raw_fd(fd) };
    let file = File::from(owned);
    file.set_len(size)?;
    Ok(OwnedFd::from(file))
}

fn test_dmabuf_sync(fd: RawFd, direction: u64) -> Result<String, String> {
    let mut start = DmaBufSync { flags: direction };
    ioctl(fd, DMA_BUF_IOCTL_SYNC, &mut start).map_err(|e| format!("sync_start {}", io_err(&e)))?;
    let mut end = DmaBufSync {
        flags: direction | 4,
    };
    ioctl(fd, DMA_BUF_IOCTL_SYNC, &mut end).map_err(|e| format!("sync_end {}", io_err(&e)))?;
    let mut exp = DmaBufExportSyncFile {
        flags: DMA_BUF_SYNC_WRITE as u32,
        fd: -1,
    };
    let export = ioctl(fd, DMA_BUF_IOCTL_EXPORT_SYNC_FILE, &mut exp);
    match export {
        Ok(()) if exp.fd >= 0 => {
            // SAFETY: kernel returned a new owned sync_file fd.
            let syncfd = unsafe { OwnedFd::from_raw_fd(exp.fd) };
            let signaled = sync_file_signaled(syncfd.as_raw_fd())?;
            let mut imp = DmaBufImportSyncFile {
                flags: DMA_BUF_SYNC_READ as u32,
                fd: syncfd.as_raw_fd(),
            };
            let import = match ioctl(fd, DMA_BUF_IOCTL_IMPORT_SYNC_FILE, &mut imp) {
                Ok(()) => "import_sync_file=OK".to_string(),
                Err(e) => format!("import_sync_file=UNSUPPORTED {}", io_err(&e)),
            };
            drop(syncfd);
            Ok(format!(
                "sync=OK export_sync_file=OK signaled={} {import}",
                if signaled { "yes" } else { "no" }
            ))
        }
        Ok(()) => Ok("sync=OK export_sync_file=FAIL no_fd".to_string()),
        Err(e) => Ok(format!(
            "sync=OK export_sync_file=UNSUPPORTED {}",
            io_err(&e)
        )),
    }
}

fn probe_providers(receipt: &mut Receipt) -> Providers {
    let mut providers = Providers {
        udmabuf: None,
        udmabuf_detail: "absent".to_string(),
        heaps: Vec::new(),
        heap_detail: "none".to_string(),
    };

    match open_path(Path::new("/dev/udmabuf"), libc::O_RDWR) {
        Ok(udmabuf_dev) => {
            let result = (|| -> Result<(OwnedFd, String), String> {
                let memfd = make_memfd("pikes-udmabuf", DMABUF_SIZE)
                    .map_err(|e| format!("memfd {}", io_err(&e)))?;
                let pattern: Vec<u8> = (0..DMABUF_SIZE as usize)
                    .map(|i| (i as u8).wrapping_mul(31))
                    .collect();
                let written = unsafe {
                    libc::pwrite(memfd.as_raw_fd(), pattern.as_ptr().cast(), pattern.len(), 0)
                };
                if written != pattern.len() as isize {
                    return Err(format!("memfd write short={written}"));
                }
                // SAFETY: fcntl on a valid memfd; seals are advisory to the kernel.
                let seal_rc = unsafe {
                    libc::fcntl(
                        memfd.as_raw_fd(),
                        libc::F_ADD_SEALS,
                        libc::F_SEAL_SHRINK | libc::F_SEAL_GROW,
                    )
                };
                let seals = if seal_rc == 0 { "OK" } else { "FAIL" };
                let mut req = UdmabufCreate {
                    memfd: memfd.as_raw_fd() as u32,
                    flags: 0,
                    offset: 0,
                    size: DMABUF_SIZE,
                };
                let buf_fd = ioctl_ret(udmabuf_dev.as_raw_fd(), UDMABUF_CREATE, &mut req)
                    .map_err(|e| format!("UDMABUF_CREATE {}", io_err(&e)))?;
                if buf_fd < 0 {
                    return Err("UDMABUF_CREATE returned no fd".to_string());
                }
                // SAFETY: kernel returned a new owned dma-buf fd.
                let owned = unsafe { OwnedFd::from_raw_fd(buf_fd as i32) };
                let sync = test_dmabuf_sync(owned.as_raw_fd(), DMA_BUF_SYNC_WRITE)?;
                Ok((owned, format!("size={DMABUF_SIZE} seals={seals} {sync}")))
            })();
            match result {
                Ok((fd, detail)) => {
                    receipt.ok("cap_dmabuf_udmabuf", &detail);
                    providers.udmabuf = Some(fd);
                    providers.udmabuf_detail = detail;
                }
                Err(e) => {
                    receipt.fail("cap_dmabuf_udmabuf", &e);
                    providers.udmabuf_detail = format!("FAIL {e}");
                }
            }
        }
        Err(e) => {
            receipt.fail(
                "cap_dmabuf_udmabuf",
                &format!("/dev/udmabuf {}", io_err(&e)),
            );
            providers.udmabuf_detail = format!("FAIL open {}", io_err(&e));
        }
    }

    let mut heap_paths = Vec::new();
    if let Ok(entries) = fs::read_dir("/dev/dma_heap") {
        for entry in entries.flatten() {
            heap_paths.push(entry.path());
        }
    }
    heap_paths.sort();
    if heap_paths.is_empty() {
        receipt.fail("cap_dmabuf_dma_heap", "no /dev/dma_heap nodes");
        providers.heap_detail = "FAIL no_nodes".to_string();
    }
    let mut heap_parts = Vec::new();
    for path in heap_paths {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "?".to_string());
        let key = format!("cap_dmabuf_dma_heap[{name}]");
        match open_path(&path, libc::O_RDWR) {
            Ok(dev) => {
                let mut req = DmaHeapAllocationData {
                    len: DMABUF_SIZE,
                    fd: 0,
                    fd_flags: (libc::O_RDWR | libc::O_CLOEXEC) as u32,
                    heap_flags: 0,
                };
                match ioctl(dev.as_raw_fd(), DMA_HEAP_IOCTL_ALLOC, &mut req) {
                    Ok(()) if req.fd > 0 => {
                        // SAFETY: kernel returned a new owned dma-buf fd.
                        let owned = unsafe { OwnedFd::from_raw_fd(req.fd as i32) };
                        match test_dmabuf_sync(owned.as_raw_fd(), DMA_BUF_SYNC_WRITE) {
                            Ok(sync) => {
                                let detail = format!("size={DMABUF_SIZE} {sync}");
                                receipt.ok(&key, &detail);
                                heap_parts.push(format!("{name}=OK"));
                                providers.heaps.push(HeapBuf {
                                    name: name.clone(),
                                    fd: owned,
                                });
                            }
                            Err(e) => {
                                receipt.fail(&key, &e);
                                heap_parts.push(format!("{name}=FAIL"));
                            }
                        }
                    }
                    Ok(()) => {
                        receipt.fail(&key, "ALLOC returned no fd");
                        heap_parts.push(format!("{name}=FAIL"));
                    }
                    Err(e) => {
                        receipt.fail(&key, &format!("ALLOC {}", io_err(&e)));
                        heap_parts.push(format!("{name}=FAIL"));
                    }
                }
            }
            Err(e) => {
                receipt.fail(&key, &format!("open {}", io_err(&e)));
                heap_parts.push(format!("{name}=FAIL"));
            }
        }
    }
    providers.heap_detail = heap_parts.join(",");
    receipt.ok(
        "cap_dmabuf_summary",
        &format!(
            "udmabuf={} heaps={}",
            providers.udmabuf_detail, providers.heap_detail
        ),
    );
    providers
}

fn prime_import_export(fd: RawFd, dmabuf_fd: RawFd, label: &str) -> (bool, String) {
    let mut import = DrmPrimeHandle {
        handle: 0,
        flags: 0,
        fd: dmabuf_fd,
    };
    if let Err(e) = ioctl(fd, DRM_IOCTL_PRIME_FD_TO_HANDLE, &mut import) {
        return (false, format!("import_{label}=UNSUPPORTED {}", io_err(&e)));
    }
    let handle = import.handle;
    let mut export = DrmPrimeHandle {
        handle,
        flags: 0,
        fd: -1,
    };
    let export_res = ioctl(fd, DRM_IOCTL_PRIME_HANDLE_TO_FD, &mut export);
    let detail = match export_res {
        Ok(()) if export.fd >= 0 => {
            // SAFETY: kernel returned a new owned dma-buf fd.
            let owned = unsafe { OwnedFd::from_raw_fd(export.fd) };
            drop(owned);
            format!("import_{label}=OK export_{label}=OK")
        }
        Ok(()) => format!("import_{label}=OK export_{label}=FAIL no_fd"),
        Err(e) => format!(
            "import_{label}=OK export_{label}=UNSUPPORTED {}",
            io_err(&e)
        ),
    };
    let mut close = DrmGemClose { handle, pad: 0 };
    let _ = ioctl(fd, DRM_IOCTL_GEM_CLOSE, &mut close);
    (true, detail)
}

// ---------------------------------------------------------------------------
// Atomic properties and commits
// ---------------------------------------------------------------------------

pub(crate) struct AtomicProp {
    pub(crate) obj_id: u32,
    pub(crate) props: Vec<(u32, u64)>,
}

pub(crate) struct AtomicRequest {
    pub(crate) objects: Vec<AtomicProp>,
    pub(crate) user_data: u64,
}

impl AtomicRequest {
    pub(crate) fn new() -> Self {
        Self {
            objects: Vec::new(),
            user_data: 0,
        }
    }

    pub(crate) fn add(&mut self, obj_id: u32, props: Vec<(u32, u64)>) {
        self.objects.push(AtomicProp { obj_id, props });
    }

    pub(crate) fn commit(&self, fd: RawFd, flags: u32) -> io::Result<()> {
        let mut objs = Vec::with_capacity(self.objects.len());
        let mut counts = Vec::with_capacity(self.objects.len());
        let mut props = Vec::new();
        let mut values = Vec::new();
        for object in &self.objects {
            objs.push(object.obj_id);
            counts.push(object.props.len() as u32);
            for (id, value) in &object.props {
                props.push(*id);
                values.push(*value);
            }
        }
        let mut atomic = DrmModeAtomic {
            flags,
            count_objs: objs.len() as u32,
            objs_ptr: objs.as_mut_ptr() as u64,
            count_props_ptr: counts.as_mut_ptr() as u64,
            props_ptr: props.as_mut_ptr() as u64,
            prop_values_ptr: values.as_mut_ptr() as u64,
            reserved: 0,
            user_data: self.user_data,
        };
        ioctl(fd, DRM_IOCTL_MODE_ATOMIC, &mut atomic)
    }
}

pub(crate) fn create_blob(fd: RawFd, data: &[u8]) -> io::Result<u32> {
    let mut blob = DrmModeCreateBlob {
        data: data.as_ptr() as u64,
        length: data.len() as u32,
        blob_id: 0,
    };
    ioctl(fd, DRM_IOCTL_MODE_CREATEPROPBLOB, &mut blob)?;
    Ok(blob.blob_id)
}

pub(crate) fn destroy_blob(fd: RawFd, blob_id: u32) -> io::Result<()> {
    let mut b = DrmModeDestroyBlob { blob_id };
    ioctl(fd, DRM_IOCTL_MODE_DESTROYPROPBLOB, &mut b)
}

pub(crate) struct WritebackPlan {
    pub(crate) connector_id: u32,
    pub(crate) crtc_id_prop: u32,
    pub(crate) fb_prop: u32,
    pub(crate) fence_prop: Option<u32>,
    pub(crate) formats: String,
}

pub(crate) struct ModesetPlan {
    pub(crate) connector_id: u32,
    pub(crate) crtc_id: u32,
    pub(crate) plane_id: u32,
    pub(crate) mode: DrmModeModeinfo,
    pub(crate) crtc_props: PropList,
    pub(crate) plane_props: PropList,
    pub(crate) writeback: Option<WritebackPlan>,
    pub(crate) connector_crtc_prop: u32,
    pub(crate) crtc_active_prop: u32,
    pub(crate) crtc_mode_prop: u32,
    pub(crate) plane_fb_prop: u32,
    pub(crate) plane_crtc_prop: u32,
    pub(crate) plane_src_x: u32,
    pub(crate) plane_src_y: u32,
    pub(crate) plane_src_w: u32,
    pub(crate) plane_src_h: u32,
    pub(crate) plane_crtc_x: u32,
    pub(crate) plane_crtc_y: u32,
    pub(crate) plane_crtc_w: u32,
    pub(crate) plane_crtc_h: u32,
}

impl ModesetPlan {
    pub(crate) fn width(&self) -> u32 {
        u32::from(self.mode.hdisplay)
    }

    pub(crate) fn height(&self) -> u32 {
        u32::from(self.mode.vdisplay)
    }

    pub(crate) fn mode_name(&self) -> String {
        cstr_bytes(&self.mode.name)
    }

    pub(crate) fn mode_blob(&self, fd: RawFd) -> io::Result<u32> {
        // SAFETY: `self.mode` is a plain C struct; the slice covers exactly its
        // bytes and is only read during CREATEPROPBLOB.
        let bytes = unsafe {
            std::slice::from_raw_parts(
                (&self.mode as *const DrmModeModeinfo).cast::<u8>(),
                std::mem::size_of::<DrmModeModeinfo>(),
            )
        };
        create_blob(fd, bytes)
    }
}

pub(crate) fn find_plan(fd: RawFd, res: &Resources) -> Result<ModesetPlan, String> {
    let mut chosen: Option<ConnectorInfo> = None;
    let mut writeback_conn: Option<ConnectorInfo> = None;
    for &cid in &res.connectors {
        match get_connector(fd, cid) {
            Ok(c) => {
                if c.connector_type == DRM_MODE_CONNECTOR_WRITEBACK {
                    if writeback_conn.is_none() {
                        writeback_conn = Some(c);
                    }
                } else if c.connection == 1 && !c.modes.is_empty() && chosen.is_none() {
                    chosen = Some(c);
                }
            }
            Err(_) => continue,
        }
    }
    let connector = chosen
        .or_else(|| writeback_conn.clone())
        .ok_or_else(|| "no connected connector with modes".to_string())?;
    let mode = connector
        .modes
        .iter()
        .filter(|m| m.hdisplay > 0 && m.vdisplay > 0 && m.hdisplay <= 1024 && m.vdisplay <= 768)
        .min_by_key(|m| u32::from(m.hdisplay) * u32::from(m.vdisplay))
        .or_else(|| {
            connector
                .modes
                .iter()
                .filter(|m| m.hdisplay > 0 && m.vdisplay > 0)
                .min_by_key(|m| u32::from(m.hdisplay) * u32::from(m.vdisplay))
        })
        .copied()
        .ok_or_else(|| "connector has no positive mode".to_string())?;

    let mut crtc_id = 0u32;
    if connector.encoder_id != 0 {
        if let Ok(enc) = get_encoder(fd, connector.encoder_id) {
            crtc_id = enc.crtc_id;
        }
    }
    if crtc_id == 0 {
        crtc_id = *res.crtcs.first().ok_or_else(|| "no CRTC".to_string())?;
    }
    let crtc_idx = res
        .crtcs
        .iter()
        .position(|&c| c == crtc_id)
        .ok_or_else(|| format!("CRTC {crtc_id} not in resources"))?;
    let crtc_props = obj_props(fd, crtc_id, DRM_MODE_OBJECT_CRTC)
        .map_err(|e| format!("crtc props {}", io_err(&e)))?;

    let plane_ids = plane_resources(fd).map_err(|e| format!("plane resources {}", io_err(&e)))?;
    let mut planes = Vec::new();
    for id in plane_ids {
        if let Ok(p) = get_plane(fd, id) {
            planes.push(p);
        }
    }
    let primary = planes
        .iter()
        .find(|p| {
            p.possible_crtcs & (1u32 << crtc_idx) != 0
                && p.formats.contains(&DRM_FORMAT_XRGB8888)
                && p.props
                    .find("type")
                    .is_some_and(|t| t.value == DRM_PLANE_TYPE_PRIMARY)
        })
        .or_else(|| {
            planes.iter().find(|p| {
                p.possible_crtcs & (1u32 << crtc_idx) != 0
                    && p.formats.contains(&DRM_FORMAT_XRGB8888)
            })
        })
        .ok_or_else(|| "no primary plane supporting XRGB8888".to_string())?;

    let need_conn = ["CRTC_ID"];
    let need_crtc = ["ACTIVE", "MODE_ID"];
    let need_plane = [
        "FB_ID", "CRTC_ID", "SRC_X", "SRC_Y", "SRC_W", "SRC_H", "CRTC_X", "CRTC_Y", "CRTC_W",
        "CRTC_H",
    ];
    let mut missing = Vec::new();
    for n in need_conn {
        if connector.props.find(n).is_none() {
            missing.push(format!("connector:{n}"));
        }
    }
    for n in need_crtc {
        if crtc_props.find(n).is_none() {
            missing.push(format!("crtc:{n}"));
        }
    }
    for n in need_plane {
        if primary.props.find(n).is_none() {
            missing.push(format!("plane:{n}"));
        }
    }
    if !missing.is_empty() {
        return Err(format!("missing_atomic_props={}", missing.join(",")));
    }
    let prop_id = |list: &PropList, name: &str| -> Result<u32, String> {
        list.find(name)
            .map(|p| p.id)
            .ok_or_else(|| format!("missing prop {name}"))
    };
    let writeback = match writeback_conn.as_ref() {
        Some(wb) => {
            let crtc_id_prop = prop_id(&wb.props, "CRTC_ID")?;
            let fb_prop = prop_id(&wb.props, "WRITEBACK_FB_ID")?;
            let fence_prop = wb.props.find("WRITEBACK_OUT_FENCE_PTR").map(|p| p.id);
            let formats = match wb.props.find("WRITEBACK_PIXEL_FORMATS") {
                Some(p) => match get_blob(fd, p.value as u32) {
                    Ok(blob) => {
                        let mut parts = Vec::new();
                        for arr in blob.as_chunks::<4>().0 {
                            parts.push(fourcc(u32::from_ne_bytes(*arr)));
                        }
                        parts.join(",")
                    }
                    Err(e) => format!("blob_error={}", io_err(&e)),
                },
                None => "absent".to_string(),
            };
            Some(WritebackPlan {
                connector_id: wb.id,
                crtc_id_prop,
                fb_prop,
                fence_prop,
                formats,
            })
        }
        None => None,
    };
    Ok(ModesetPlan {
        connector_id: connector.id,
        crtc_id,
        plane_id: primary.id,
        mode,
        connector_crtc_prop: prop_id(&connector.props, "CRTC_ID")?,
        crtc_active_prop: prop_id(&crtc_props, "ACTIVE")?,
        crtc_mode_prop: prop_id(&crtc_props, "MODE_ID")?,
        plane_fb_prop: prop_id(&primary.props, "FB_ID")?,
        plane_crtc_prop: prop_id(&primary.props, "CRTC_ID")?,
        plane_src_x: prop_id(&primary.props, "SRC_X")?,
        plane_src_y: prop_id(&primary.props, "SRC_Y")?,
        plane_src_w: prop_id(&primary.props, "SRC_W")?,
        plane_src_h: prop_id(&primary.props, "SRC_H")?,
        plane_crtc_x: prop_id(&primary.props, "CRTC_X")?,
        plane_crtc_y: prop_id(&primary.props, "CRTC_Y")?,
        plane_crtc_w: prop_id(&primary.props, "CRTC_W")?,
        plane_crtc_h: prop_id(&primary.props, "CRTC_H")?,
        crtc_props,
        plane_props: primary.props.clone(),
        writeback,
    })
}

pub(crate) fn build_modeset_request(
    plan: &ModesetPlan,
    fb_id: u32,
    mode_blob: u32,
    extra_crtc: &[(u32, u64)],
    extra_plane: &[(u32, u64)],
) -> AtomicRequest {
    let w = u32::from(plan.mode.hdisplay);
    let h = u32::from(plan.mode.vdisplay);
    let mut crtc_props = vec![
        (plan.crtc_active_prop, 1),
        (plan.crtc_mode_prop, mode_blob as u64),
    ];
    crtc_props.extend_from_slice(extra_crtc);
    let mut plane_props = vec![
        (plan.plane_fb_prop, fb_id as u64),
        (plan.plane_crtc_prop, plan.crtc_id as u64),
        (plan.plane_src_x, 0),
        (plan.plane_src_y, 0),
        (plan.plane_src_w, u64::from(w) << 16),
        (plan.plane_src_h, u64::from(h) << 16),
        (plan.plane_crtc_x, 0),
        (plan.plane_crtc_y, 0),
        (plan.plane_crtc_w, u64::from(w)),
        (plan.plane_crtc_h, u64::from(h)),
    ];
    plane_props.extend_from_slice(extra_plane);
    let mut req = AtomicRequest::new();
    req.add(
        plan.connector_id,
        vec![(plan.connector_crtc_prop, plan.crtc_id as u64)],
    );
    req.add(plan.crtc_id, crtc_props);
    req.add(plan.plane_id, plane_props);
    req
}

pub(crate) fn parse_event(
    ret: Option<EventPayload>,
    expected_type: u32,
    expected_user: u64,
) -> Result<String, String> {
    let Some(ev) = ret else {
        return Err("timeout waiting for DRM event".to_string());
    };
    if ev.ty != expected_type {
        return Err(format!(
            "unexpected event type={} length={}",
            event_name(ev.ty),
            ev.length
        ));
    }
    if ev.user_data != expected_user {
        return Err(format!(
            "user_data mismatch got={:#x} want={expected_user:#x}",
            ev.user_data
        ));
    }
    Ok(format!(
        "event={} user_data={:#x} sequence={} tv_sec={} tv_usec={} crtc_id={}",
        event_name(ev.ty),
        ev.user_data,
        ev.sequence,
        ev.tv_sec,
        ev.tv_usec,
        ev.crtc_id
    ))
}

pub(crate) fn set_master(fd: RawFd) -> io::Result<()> {
    let mut dummy = 0u32;
    ioctl(fd, DRM_IOCTL_SET_MASTER, &mut dummy)
}

pub(crate) fn drop_master(fd: RawFd) -> io::Result<()> {
    let mut dummy = 0u32;
    ioctl(fd, DRM_IOCTL_DROP_MASTER, &mut dummy)
}

pub(crate) fn request_vblank_event(fd: RawFd, user_data: u64) -> io::Result<()> {
    // SAFETY: DrmWaitVblank is a plain C union of integer fields; zero is valid.
    let mut wv: DrmWaitVblank = unsafe { std::mem::zeroed() };
    wv.request = DrmWaitVblankRequest {
        type_: VBLANK_RELATIVE | VBLANK_EVENT,
        sequence: 1,
        signal: user_data,
    };
    ioctl(fd, DRM_IOCTL_WAIT_VBLANK, &mut wv)
}

pub(crate) fn crtc_get_sequence(fd: RawFd, crtc_id: u32) -> io::Result<(u32, u64, i64)> {
    let mut seq = DrmCrtcGetSequence {
        crtc_id,
        active: 0,
        sequence: 0,
        sequence_ns: 0,
    };
    ioctl(fd, DRM_IOCTL_CRTC_GET_SEQUENCE, &mut seq)?;
    Ok((seq.active, seq.sequence, seq.sequence_ns))
}

pub(crate) fn prime_fd_to_handle(fd: RawFd, dmabuf_fd: RawFd) -> io::Result<u32> {
    let mut req = DrmPrimeHandle {
        handle: 0,
        flags: 0,
        fd: dmabuf_fd,
    };
    ioctl(fd, DRM_IOCTL_PRIME_FD_TO_HANDLE, &mut req)?;
    Ok(req.handle)
}

pub(crate) fn prime_handle_to_fd(fd: RawFd, handle: u32) -> io::Result<OwnedFd> {
    let mut req = DrmPrimeHandle {
        handle,
        flags: 0,
        fd: -1,
    };
    ioctl(fd, DRM_IOCTL_PRIME_HANDLE_TO_FD, &mut req)?;
    if req.fd < 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "PRIME_HANDLE_TO_FD returned no fd",
        ));
    }
    // SAFETY: kernel returned a new owned dma-buf fd.
    Ok(unsafe { OwnedFd::from_raw_fd(req.fd) })
}

pub(crate) fn gem_close(fd: RawFd, handle: u32) -> io::Result<()> {
    let mut req = DrmGemClose { handle, pad: 0 };
    ioctl(fd, DRM_IOCTL_GEM_CLOSE, &mut req)
}

pub(crate) fn add_fb2_handle(
    fd: RawFd,
    handle: u32,
    width: u32,
    height: u32,
    pitch: u32,
    format: u32,
) -> io::Result<u32> {
    let mut req = DrmModeFbCmd2 {
        width,
        height,
        pixel_format: format,
        flags: 0,
        handles: [handle, 0, 0, 0],
        pitches: [pitch, 0, 0, 0],
        offsets: [0; 4],
        modifier: [0; 4],
        ..Default::default()
    };
    ioctl(fd, DRM_IOCTL_MODE_ADDFB2, &mut req)?;
    Ok(req.fb_id)
}

pub(crate) fn get_fb2(fd: RawFd, fb_id: u32) -> io::Result<DrmModeFbCmd2> {
    let mut req = DrmModeFbCmd2 {
        fb_id,
        ..Default::default()
    };
    ioctl(fd, DRM_IOCTL_MODE_GETFB2, &mut req)?;
    Ok(req)
}

#[allow(clippy::too_many_arguments)]
fn probe_atomic_plane(
    fd: RawFd,
    node: &str,
    driver: &str,
    plan: &ModesetPlan,
    receipt: &mut Receipt,
) {
    let required = driver == "vkms";
    let width = u32::from(plan.mode.hdisplay);
    let height = u32::from(plan.mode.vdisplay);
    let key = |suffix: &str| format!("test_{suffix}[{node}]");

    // SAFETY: `plan` outlives the ioctl and DrmModeModeinfo is a plain C struct
    // whose bytes are copied by the kernel during CREATEPROPBLOB.
    let mode_bytes = unsafe {
        std::slice::from_raw_parts(
            (&plan.mode as *const DrmModeModeinfo).cast::<u8>(),
            std::mem::size_of::<DrmModeModeinfo>(),
        )
    };
    let mode_blob = match create_blob(fd, mode_bytes) {
        Ok(id) => id,
        Err(e) => {
            receipt.fail(&key("mode_blob"), &io_err(&e));
            return;
        }
    };

    let dumb_a = match create_dumb(fd, width, height) {
        Ok(d) => d,
        Err(e) => {
            report_err(receipt, &key("dumb"), &e, required, "CREATE_DUMB");
            let _ = destroy_blob(fd, mode_blob);
            return;
        }
    };
    let mut map_a = match Mapping::new(fd, dumb_a.map_offset, dumb_a.size) {
        Ok(m) => m,
        Err(e) => {
            report_err(receipt, &key("map"), &e, required, "mmap dumb");
            let _ = destroy_dumb(fd, dumb_a.handle);
            let _ = destroy_blob(fd, mode_blob);
            return;
        }
    };
    let pixel = map_a.fill(width, height, dumb_a.pitch, 1);
    let readback = map_a.first_pixel();
    if pixel.is_some() && pixel == readback {
        receipt.ok(
            &key("dumb"),
            &format!(
                "handle={} pitch={} size={} map=OK fill_readback=OK",
                dumb_a.handle, dumb_a.pitch, dumb_a.size
            ),
        );
    } else {
        report_err(
            receipt,
            &key("dumb"),
            &io::Error::new(io::ErrorKind::InvalidData, "dumb fill readback mismatch"),
            required,
            "fill",
        );
    }

    let (fb_a, method_a) = match add_fb(fd, &dumb_a, width, height) {
        Ok(v) => v,
        Err(e) => {
            report_err(receipt, &key("addfb"), &e, required, "ADDFB");
            drop(map_a);
            let _ = destroy_dumb(fd, dumb_a.handle);
            let _ = destroy_blob(fd, mode_blob);
            return;
        }
    };
    receipt.ok(
        &key("addfb"),
        &format!("fb_id={fb_a} method={method_a} size={width}x{height}"),
    );

    let dumb_b = match create_dumb(fd, width, height) {
        Ok(d) => d,
        Err(e) => {
            report_err(receipt, &key("dumb_b"), &e, required, "CREATE_DUMB");
            let _ = rmfb(fd, fb_a);
            drop(map_a);
            let _ = destroy_dumb(fd, dumb_a.handle);
            let _ = destroy_blob(fd, mode_blob);
            return;
        }
    };
    let mut map_b = Mapping::new(fd, dumb_b.map_offset, dumb_b.size).ok();
    if let Some(m) = map_b.as_mut() {
        let _ = m.fill(width, height, dumb_b.pitch, 2);
    }
    let (fb_b, method_b) = match add_fb(fd, &dumb_b, width, height) {
        Ok(v) => v,
        Err(e) => {
            report_err(receipt, &key("addfb_b"), &e, required, "ADDFB");
            let _ = rmfb(fd, fb_a);
            drop(map_a);
            drop(map_b);
            let _ = destroy_dumb(fd, dumb_b.handle);
            let _ = destroy_dumb(fd, dumb_a.handle);
            let _ = destroy_blob(fd, mode_blob);
            return;
        }
    };
    receipt.ok(&key("addfb_b"), &format!("fb_id={fb_b} method={method_b}"));

    let mut fb2 = DrmModeFbCmd2 {
        fb_id: fb_a,
        ..Default::default()
    };
    match ioctl(fd, DRM_IOCTL_MODE_GETFB2, &mut fb2) {
        Ok(()) => receipt.ok(
            &key("getfb2"),
            &format!(
                "fb_id={} size={}x{} format={} flags={:#x} pitch0={}",
                fb2.fb_id,
                fb2.width,
                fb2.height,
                fourcc(fb2.pixel_format),
                fb2.flags,
                fb2.pitches[0]
            ),
        ),
        Err(e) => report_err(receipt, &key("getfb2"), &e, required, "GETFB2"),
    }

    // Negative TEST_ONLY: a nonexistent CRTC id must be rejected without
    // changing state.
    let mut invalid = build_modeset_request(plan, fb_a, mode_blob, &[], &[]);
    if let Some(obj) = invalid.objects.first_mut() {
        obj.props = vec![(plan.connector_crtc_prop, 0xffff_ffff)];
    }
    match invalid.commit(
        fd,
        DRM_MODE_ATOMIC_TEST_ONLY | DRM_MODE_ATOMIC_ALLOW_MODESET,
    ) {
        Ok(()) => receipt.fail(
            &key("atomic_test_only_invalid"),
            "TEST_ONLY accepted nonexistent CRTC id",
        ),
        Err(e) => receipt.ok(
            &key("atomic_test_only_invalid"),
            &format!("rejected {}", io_err(&e)),
        ),
    }

    let req_a = build_modeset_request(plan, fb_a, mode_blob, &[], &[]);
    match req_a.commit(
        fd,
        DRM_MODE_ATOMIC_TEST_ONLY | DRM_MODE_ATOMIC_ALLOW_MODESET,
    ) {
        Ok(()) => receipt.ok(
            &key("atomic_test_only"),
            &format!(
                "connector={} crtc={} plane={} mode={}x{}",
                plan.connector_id, plan.crtc_id, plan.plane_id, width, height
            ),
        ),
        Err(e) => {
            report_err(receipt, &key("atomic_test_only"), &e, required, "TEST_ONLY");
            let cleanup_ok = rmfb(fd, fb_a).is_ok()
                && rmfb(fd, fb_b).is_ok()
                && destroy_dumb(fd, dumb_a.handle).is_ok()
                && destroy_dumb(fd, dumb_b.handle).is_ok()
                && destroy_blob(fd, mode_blob).is_ok();
            if !cleanup_ok {
                receipt.fail(&key("cleanup"), "cleanup after TEST_ONLY failure failed");
            }
            return;
        }
    }

    match req_a.commit(fd, DRM_MODE_ATOMIC_ALLOW_MODESET) {
        Ok(()) => receipt.ok(
            &key("atomic_commit"),
            &format!(
                "connector={} crtc={} plane={} fb={} mode={}x{}",
                plan.connector_id, plan.crtc_id, plan.plane_id, fb_a, width, height
            ),
        ),
        Err(e) => {
            report_err(
                receipt,
                &key("atomic_commit"),
                &e,
                required,
                "ALLOW_MODESET",
            );
            let _ = rmfb(fd, fb_a);
            let _ = rmfb(fd, fb_b);
            let _ = destroy_dumb(fd, dumb_a.handle);
            let _ = destroy_dumb(fd, dumb_b.handle);
            let _ = destroy_blob(fd, mode_blob);
            return;
        }
    }
    match get_crtc(fd, plan.crtc_id) {
        Ok(c) => receipt.ok(
            &key("crtc_after_modeset"),
            &format!(
                "crtc_id={} fb_id={} mode_valid={} mode={}x{}",
                c.crtc_id, c.fb_id, c.mode_valid, c.mode.hdisplay, c.mode.vdisplay
            ),
        ),
        Err(e) => report_err(receipt, &key("crtc_after_modeset"), &e, required, "GETCRTC"),
    }

    let out_fence_prop = plan.crtc_props.find("OUT_FENCE_PTR").map(|p| p.id);
    let in_fence_prop = plan.plane_props.find("IN_FENCE_FD").map(|p| p.id);
    let mut out_fence_fd: Option<OwnedFd> = None;

    // Atomic page flip with completion event.
    let mut flip_req = build_modeset_request(plan, fb_b, mode_blob, &[], &[]);
    flip_req.user_data = 0xAAAA_0002;
    let flip_flags =
        DRM_MODE_PAGE_FLIP_EVENT | DRM_MODE_ATOMIC_NONBLOCK | DRM_MODE_ATOMIC_ALLOW_MODESET;
    match flip_req.commit(fd, flip_flags) {
        Ok(()) => match wait_event(fd, 2000)
            .and_then(|e| parse_event(e, DRM_EVENT_FLIP_COMPLETE, 0xAAAA_0002))
        {
            Ok(detail) => receipt.ok(&key("pageflip_atomic"), &detail),
            Err(e) => report_err(
                receipt,
                &key("pageflip_atomic"),
                &io::Error::new(io::ErrorKind::TimedOut, e),
                required,
                "atomic nonblock flip",
            ),
        },
        Err(e) => report_err(
            receipt,
            &key("pageflip_atomic"),
            &e,
            required,
            "atomic flip",
        ),
    }

    // Explicit sync: out-fence on an atomic commit, then consume it as IN_FENCE.
    if let Some(prop) = out_fence_prop {
        let mut fence_slot: i32 = -1;
        let mut of_req = build_modeset_request(
            plan,
            fb_a,
            mode_blob,
            &[(prop, (&mut fence_slot as *mut i32) as u64)],
            &[],
        );
        of_req.user_data = 0xAAAA_000F;
        let of_flags =
            DRM_MODE_PAGE_FLIP_EVENT | DRM_MODE_ATOMIC_NONBLOCK | DRM_MODE_ATOMIC_ALLOW_MODESET;
        match of_req.commit(fd, of_flags) {
            Ok(()) => {
                let ev = wait_event(fd, 2000);
                let mut detail =
                    match ev.and_then(|e| parse_event(e, DRM_EVENT_FLIP_COMPLETE, 0xAAAA_000F)) {
                        Ok(d) => d,
                        Err(e) => {
                            report_err(
                                receipt,
                                &key("out_fence_commit"),
                                &io::Error::new(io::ErrorKind::TimedOut, e),
                                required,
                                "out-fence commit event",
                            );
                            String::new()
                        }
                    };
                if fence_slot >= 0 {
                    // SAFETY: kernel wrote a new owned out-fence fd into fence_slot.
                    let ofd = unsafe { OwnedFd::from_raw_fd(fence_slot) };
                    let signaled = sync_file_signaled(ofd.as_raw_fd()).unwrap_or(false);
                    detail.push_str(&format!(
                        " fd={} signaled={}",
                        fence_slot,
                        if signaled { "yes" } else { "no" }
                    ));
                    receipt.ok(&key("out_fence"), &detail);
                    if let Some(in_prop) = in_fence_prop {
                        let mut in_req = build_modeset_request(
                            plan,
                            fb_b,
                            mode_blob,
                            &[],
                            &[(in_prop, ofd.as_raw_fd() as u64)],
                        );
                        in_req.user_data = 0xAAAA_001E;
                        let in_flags = DRM_MODE_PAGE_FLIP_EVENT
                            | DRM_MODE_ATOMIC_NONBLOCK
                            | DRM_MODE_ATOMIC_ALLOW_MODESET;
                        match in_req.commit(fd, in_flags) {
                            Ok(()) => match wait_event(fd, 2000)
                                .and_then(|e| parse_event(e, DRM_EVENT_FLIP_COMPLETE, 0xAAAA_001E))
                            {
                                Ok(d) => receipt
                                    .ok(&key("in_fence"), &format!("consumed_out_fence_fd=OK {d}")),
                                Err(e) => report_err(
                                    receipt,
                                    &key("in_fence"),
                                    &io::Error::new(io::ErrorKind::TimedOut, e),
                                    required,
                                    "in-fence flip event",
                                ),
                            },
                            Err(e) => report_err(
                                receipt,
                                &key("in_fence"),
                                &e,
                                required,
                                "IN_FENCE_FD commit",
                            ),
                        }
                    } else {
                        receipt.unsupported(&key("in_fence"), "reason=no_IN_FENCE_FD_property");
                    }
                    let sync_key = key("syncobj_import_out_fence");
                    match syncobj_import_sync_file(fd, ofd.as_raw_fd()) {
                        Ok(()) => receipt.ok(&sync_key, "import_sync_file=OK wait=OK"),
                        Err(e) => {
                            if is_unsupported_err(&io::Error::other(e.clone()))
                                || e.contains("EOPNOTSUPP")
                                || e.contains("ENOSYS")
                            {
                                receipt.unsupported(&sync_key, &e);
                            } else {
                                receipt.fail(&sync_key, &e);
                            }
                        }
                    }
                    out_fence_fd = Some(ofd);
                } else {
                    report_err(
                        receipt,
                        &key("out_fence"),
                        &io::Error::new(
                            io::ErrorKind::NotFound,
                            "OUT_FENCE_PTR did not receive an fd",
                        ),
                        required,
                        "out-fence",
                    );
                }
            }
            Err(e) => report_err(
                receipt,
                &key("out_fence"),
                &e,
                required,
                "OUT_FENCE_PTR commit",
            ),
        }
    } else {
        receipt.unsupported(&key("out_fence"), "reason=no_OUT_FENCE_PTR_property");
        receipt.unsupported(&key("in_fence"), "reason=no_OUT_FENCE_PTR_property");
    }
    drop(out_fence_fd);

    // Legacy page flip with completion event.
    let mut legacy = DrmModeCrtcPageFlip {
        crtc_id: plan.crtc_id,
        fb_id: fb_a,
        flags: DRM_MODE_PAGE_FLIP_EVENT,
        reserved: 0,
        user_data: 0xAAAA_0003,
    };
    match ioctl(fd, DRM_IOCTL_MODE_PAGE_FLIP, &mut legacy) {
        Ok(()) => match wait_event(fd, 2000)
            .and_then(|e| parse_event(e, DRM_EVENT_FLIP_COMPLETE, 0xAAAA_0003))
        {
            Ok(detail) => receipt.ok(&key("pageflip_legacy"), &detail),
            Err(e) => report_err(
                receipt,
                &key("pageflip_legacy"),
                &io::Error::new(io::ErrorKind::TimedOut, e),
                required,
                "legacy flip event",
            ),
        },
        Err(e) => report_err(
            receipt,
            &key("pageflip_legacy"),
            &e,
            required,
            "MODE_PAGE_FLIP",
        ),
    }

    // Vblank event receipt.
    // SAFETY: DrmWaitVblank is a plain C union of integer fields; zero is valid.
    let mut wv: DrmWaitVblank = unsafe { std::mem::zeroed() };
    wv.request = DrmWaitVblankRequest {
        type_: VBLANK_RELATIVE | VBLANK_EVENT,
        sequence: 1,
        signal: 0xAAAA_0004,
    };
    match ioctl(fd, DRM_IOCTL_WAIT_VBLANK, &mut wv) {
        Ok(()) => {
            match wait_event(fd, 2000).and_then(|e| parse_event(e, DRM_EVENT_VBLANK, 0xAAAA_0004)) {
                Ok(detail) => receipt.ok(&key("vblank_event"), &detail),
                Err(e) => report_err(
                    receipt,
                    &key("vblank_event"),
                    &io::Error::new(io::ErrorKind::TimedOut, e),
                    required,
                    "WAIT_VBLANK event",
                ),
            }
        }
        Err(e) => report_err(receipt, &key("vblank_event"), &e, required, "WAIT_VBLANK"),
    }

    let mut seq = DrmCrtcGetSequence {
        crtc_id: plan.crtc_id,
        active: 0,
        sequence: 0,
        sequence_ns: 0,
    };
    match ioctl(fd, DRM_IOCTL_CRTC_GET_SEQUENCE, &mut seq) {
        Ok(()) => receipt.ok(
            &key("crtc_sequence"),
            &format!(
                "active={} sequence={} sequence_ns={}",
                seq.active, seq.sequence, seq.sequence_ns
            ),
        ),
        Err(e) => report_err(
            receipt,
            &key("crtc_sequence"),
            &e,
            required,
            "CRTC_GET_SEQUENCE",
        ),
    }

    if let Some(wb) = plan.writeback.as_ref() {
        probe_writeback(fd, node, plan, wb, fb_a, mode_blob, receipt);
    }

    // Teardown of framebuffers and dumb buffers.
    let clean = rmfb(fd, fb_a).is_ok()
        && rmfb(fd, fb_b).is_ok()
        && destroy_dumb(fd, dumb_a.handle).is_ok()
        && destroy_dumb(fd, dumb_b.handle).is_ok()
        && destroy_blob(fd, mode_blob).is_ok();
    if clean {
        receipt.ok(&key("cleanup"), "rmfb=OK destroy_dumb=OK destroy_blob=OK");
    } else {
        report_err(
            receipt,
            &key("cleanup"),
            &io::Error::other("cleanup failed"),
            required,
            "cleanup",
        );
    }
}

// ---------------------------------------------------------------------------
// Per-node probe
// ---------------------------------------------------------------------------

struct NodeSummary {
    name: String,
    driver: String,
    is_render: bool,
    fd: OwnedFd,
}

fn probe_node(
    name: &str,
    path: &Path,
    is_render: bool,
    providers: &Providers,
    receipt: &mut Receipt,
) -> Option<NodeSummary> {
    let fd = match open_path(path, libc::O_RDWR) {
        Ok(fd) => fd,
        Err(e) => {
            receipt.fail(
                &format!("cap_node[{name}]"),
                &format!("open {} {}", path.display(), io_err(&e)),
            );
            return None;
        }
    };
    let raw = fd.as_raw_fd();
    let (driver, date, desc) = match get_version(raw) {
        Ok(v) => v,
        Err(e) => {
            receipt.fail(
                &format!("cap_node[{name}]"),
                &format!("VERSION {}", io_err(&e)),
            );
            return None;
        }
    };
    let required = driver == "vkms";

    let mut magic = DrmAuth { magic: 0 };
    let master = ioctl(raw, DRM_IOCTL_GET_MAGIC, &mut magic).is_ok();
    let cap = |c: u64| get_cap(raw, c).unwrap_or(u64::MAX);
    let dumb_cap = cap(DRM_CAP_DUMB_BUFFER);
    let prime_cap = cap(DRM_CAP_PRIME);
    let addfb2_mod = cap(DRM_CAP_ADDFB2_MODIFIERS);
    let syncobj_cap = cap(DRM_CAP_SYNCOBJ);
    let syncobj_tl_cap = cap(DRM_CAP_SYNCOBJ_TIMELINE);
    let page_flip_target = cap(DRM_CAP_PAGE_FLIP_TARGET);
    let crtc_vblank_event = cap(DRM_CAP_CRTC_IN_VBLANK_EVENT);
    let async_flip = cap(DRM_CAP_ASYNC_PAGE_FLIP);
    let atomic_async_flip = cap(DRM_CAP_ATOMIC_ASYNC_PAGE_FLIP);
    let monotonic = cap(DRM_CAP_TIMESTAMP_MONOTONIC);
    receipt.ok(
        &format!("cap_node[{name}]"),
        &format!(
            "driver={} date={} desc={} render={} master={}",
            driver,
            date,
            desc,
            if is_render { "yes" } else { "no" },
            if master { "yes" } else { "no" }
        ),
    );
    receipt.ok(
        &format!("cap_caps[{name}]"),
        &format!(
            "dumb={} prime={} addfb2_modifiers={} syncobj={} syncobj_timeline={} page_flip_target={} crtc_in_vblank_event={} async_page_flip={} atomic_async_page_flip={} timestamp_monotonic={}",
            if dumb_cap == u64::MAX { "err".to_string() } else { dumb_cap.to_string() },
            if prime_cap == u64::MAX { "err".to_string() } else { format!("{}(import={},export={})", prime_cap, prime_cap & 1, (prime_cap >> 1) & 1) },
            if addfb2_mod == u64::MAX { "err".to_string() } else { addfb2_mod.to_string() },
            if syncobj_cap == u64::MAX { "err".to_string() } else { syncobj_cap.to_string() },
            if syncobj_tl_cap == u64::MAX { "err".to_string() } else { syncobj_tl_cap.to_string() },
            if page_flip_target == u64::MAX { "err".to_string() } else { page_flip_target.to_string() },
            if crtc_vblank_event == u64::MAX { "err".to_string() } else { crtc_vblank_event.to_string() },
            if async_flip == u64::MAX { "err".to_string() } else { async_flip.to_string() },
            if atomic_async_flip == u64::MAX { "err".to_string() } else { atomic_async_flip.to_string() },
            if monotonic == u64::MAX { "err".to_string() } else { monotonic.to_string() },
        ),
    );

    let mut client_parts = Vec::new();
    for (label, c) in [
        ("universal_planes", DRM_CLIENT_CAP_UNIVERSAL_PLANES),
        ("atomic", DRM_CLIENT_CAP_ATOMIC),
        ("writeback_connectors", DRM_CLIENT_CAP_WRITEBACK_CONNECTORS),
    ] {
        match set_client_cap(raw, c, 1) {
            Ok(()) => client_parts.push(format!("{label}=OK")),
            Err(e) => client_parts.push(format!("{label}=UNSUPPORTED {}", io_err(&e))),
        }
    }
    receipt.ok(&format!("cap_client[{name}]"), &client_parts.join(" "));

    // Syncobj qualification: always exercise the ioctls so the receipt records
    // actual behavior even when the driver does not advertise the cap.
    let key = format!("cap_syncobj_binary[{name}]");
    match syncobj_binary(raw) {
        Ok(detail) => {
            if syncobj_cap == 1 {
                receipt.ok(&key, &detail);
            } else {
                receipt.ok(&key, &format!("cap_advertised={syncobj_cap} {detail}"));
            }
        }
        Err(e) => {
            if syncobj_cap == 1 {
                receipt.fail(&key, &format!("cap_advertised=1 {e}"));
            } else {
                receipt.unsupported(&key, &format!("cap_advertised={syncobj_cap} {e}"));
            }
        }
    }
    let key = format!("cap_syncobj_timeline[{name}]");
    match syncobj_timeline(raw) {
        Ok(detail) => {
            if syncobj_tl_cap == 1 {
                receipt.ok(&key, &detail);
            } else {
                receipt.ok(&key, &format!("cap_advertised={syncobj_tl_cap} {detail}"));
            }
        }
        Err(e) => {
            if syncobj_tl_cap == 1 {
                receipt.fail(&key, &format!("cap_advertised=1 {e}"));
            } else {
                receipt.unsupported(&key, &format!("cap_advertised={syncobj_tl_cap} {e}"));
            }
        }
    }

    // PRIME import/export of guest-kernel exporters.
    let mut prime_parts = Vec::new();
    if let Some(ud) = providers.udmabuf.as_ref() {
        let (_, detail) = prime_import_export(raw, ud.as_raw_fd(), "udmabuf");
        prime_parts.push(detail);
    } else {
        prime_parts.push("import_udmabuf=SKIP no_provider".to_string());
    }
    for heap in &providers.heaps {
        let (_, detail) =
            prime_import_export(raw, heap.fd.as_raw_fd(), &format!("heap_{}", heap.name));
        prime_parts.push(detail);
    }
    receipt.ok(&format!("cap_prime[{name}]"), &prime_parts.join(" "));

    // Resources / atomic KMS qualification only on primary nodes.
    if !is_render {
        let res = match resources(raw) {
            Ok(r) => r,
            Err(e) => {
                report_err(
                    receipt,
                    &format!("cap_resources[{name}]"),
                    &e,
                    required,
                    "GETRESOURCES",
                );
                return Some(NodeSummary {
                    name: name.to_string(),
                    driver,
                    is_render,
                    fd,
                });
            }
        };
        receipt.ok(
            &format!("cap_resources[{name}]"),
            &format!(
                "fb={} crtc={} connector={} encoder={} min={}x{} max={}x{}",
                res.fbs.len(),
                res.crtcs.len(),
                res.connectors.len(),
                res.encoders.len(),
                res.min_width,
                res.min_height,
                res.max_width,
                res.max_height
            ),
        );
        let mut encoder_lines = Vec::new();
        for &eid in &res.encoders {
            match get_encoder(raw, eid) {
                Ok(enc) => encoder_lines.push(format!(
                    "id={} type={} crtc={} possible_crtcs={:#x}",
                    enc.encoder_id,
                    encoder_type_name(enc.encoder_type),
                    enc.crtc_id,
                    enc.possible_crtcs
                )),
                Err(e) => encoder_lines.push(format!("id={eid} error={}", io_err(&e))),
            }
        }
        receipt.ok(
            &format!("cap_encoders[{name}]"),
            &if encoder_lines.is_empty() {
                "none".to_string()
            } else {
                encoder_lines.join("; ")
            },
        );

        let mut connector_lines = Vec::new();
        let mut writeback_connectors = 0usize;
        for &cid in &res.connectors {
            match get_connector(raw, cid) {
                Ok(c) => {
                    if c.connector_type == DRM_MODE_CONNECTOR_WRITEBACK {
                        writeback_connectors += 1;
                    }
                    let mode0 = c.modes.first().copied().unwrap_or_default();
                    connector_lines.push(format!(
                        "id={} name={}-{} type={} status={} encoder={} modes={} mode0={}x{}@{} mode0_flags={:#x} props=[{}]",
                        c.id,
                        connector_type_name(c.connector_type),
                        c.connector_type_id,
                        c.connector_type,
                        connection_name(c.connection),
                        c.encoder_id,
                        c.modes.len(),
                        mode0.hdisplay,
                        mode0.vdisplay,
                        mode0.vrefresh,
                        mode0.type_,
                        c.props.names()
                    ));
                }
                Err(e) => connector_lines.push(format!("id={cid} error={}", io_err(&e))),
            }
        }
        receipt.ok(
            &format!("cap_connectors[{name}]"),
            &format!(
                "count={} writeback={} {}",
                res.connectors.len(),
                writeback_connectors,
                connector_lines.join("; ")
            ),
        );
        if writeback_connectors > 0 {
            receipt.ok(
                &format!("cap_writeback[{name}]"),
                &format!("connector_present={writeback_connectors}"),
            );
        } else {
            receipt.unsupported(
                &format!("cap_writeback[{name}]"),
                "reason=no_writeback_connector",
            );
            receipt.unsupported(
                &format!("test_writeback[{name}]"),
                "reason=no_writeback_connector",
            );
        }

        let mut crtc_lines = Vec::new();
        let mut crc_source_present = false;
        for &crtcid in &res.crtcs {
            match obj_props(raw, crtcid, DRM_MODE_OBJECT_CRTC) {
                Ok(props) => {
                    let has_crc = props.find("CRC_SOURCE").is_some();
                    crc_source_present |= has_crc;
                    crtc_lines.push(format!(
                        "id={} props=[{}] crc_source={}",
                        crtcid,
                        props.names(),
                        if has_crc { "present" } else { "absent" }
                    ));
                }
                Err(e) => crtc_lines.push(format!("id={crtcid} error={}", io_err(&e))),
            }
        }
        receipt.ok(&format!("cap_crtcs[{name}]"), &crtc_lines.join("; "));
        if crc_source_present {
            receipt.unsupported(
                &format!("test_crc[{name}]"),
                "reason=CRC_SOURCE_property_present_debugfs_not_probed",
            );
        } else {
            receipt.unsupported(
                &format!("test_crc[{name}]"),
                "reason=no_CRC_SOURCE_property",
            );
        }

        match plane_resources(raw) {
            Ok(ids) => {
                let mut plane_lines = Vec::new();
                for id in ids {
                    match get_plane(raw, id) {
                        Ok(p) => {
                            let ptype = p
                                .props
                                .find("type")
                                .map(|v| plane_type_name(v.value))
                                .unwrap_or("UNKNOWN");
                            let formats = p
                                .formats
                                .iter()
                                .take(8)
                                .map(|f| fourcc(*f))
                                .collect::<Vec<_>>()
                                .join(",");
                            let modifiers = match p.props.find("IN_FORMATS") {
                                Some(v) => match get_blob(raw, v.value as u32) {
                                    Ok(blob) => {
                                        let (count_formats, count_mods) =
                                            parse_modifier_blob(&blob);
                                        format!(
                                            "IN_FORMATS(formats={count_formats},modifiers={count_mods})"
                                        )
                                    }
                                    Err(e) => {
                                        format!("IN_FORMATS(error={})", io_err(&e))
                                    }
                                },
                                None => "IN_FORMATS(absent)".to_string(),
                            };
                            plane_lines.push(format!(
                                "id={} type={} type_id={} crtc={} fb={} possible_crtcs={:#x} formats=[{}] {} props=[{}]",
                                p.id,
                                ptype,
                                p.props.find("type").map(|v| v.value).unwrap_or(u64::MAX),
                                p.crtc_id,
                                p.fb_id,
                                p.possible_crtcs,
                                formats,
                                modifiers,
                                p.props.names()
                            ));
                        }
                        Err(e) => plane_lines.push(format!("id={id} error={}", io_err(&e))),
                    }
                }
                receipt.ok(&format!("cap_planes[{name}]"), &plane_lines.join("; "));
            }
            Err(e) => report_err(
                receipt,
                &format!("cap_planes[{name}]"),
                &e,
                required,
                "GETPLANERESOURCES",
            ),
        }

        // Simple dumb/fb probe on render-disabled paths happens inside the
        // atomic plan (primary). If no plan exists, still report why.
        if dumb_cap == 1 {
            match find_plan(raw, &res) {
                Ok(plan) => {
                    receipt.ok(
                        &format!("cap_atomic_plan[{name}]"),
                        &format!(
                            "connector={} crtc={} plane={} mode={}x{}@{} name={}",
                            plan.connector_id,
                            plan.crtc_id,
                            plan.plane_id,
                            plan.mode.hdisplay,
                            plan.mode.vdisplay,
                            plan.mode.vrefresh,
                            cstr_bytes(&plan.mode.name)
                        ),
                    );
                    probe_atomic_plane(raw, name, &driver, &plan, receipt);
                }
                Err(e) => {
                    if required {
                        receipt.fail(&format!("cap_atomic_plan[{name}]"), &e);
                    } else {
                        receipt.unsupported(&format!("cap_atomic_plan[{name}]"), &e);
                    }
                    probe_dumb_only(raw, name, receipt, required);
                }
            }
        } else {
            receipt.unsupported(
                &format!("test_dumb[{name}]"),
                &format!("reason=dumb_cap={dumb_cap}"),
            );
        }
    } else {
        // Render node: query resources are not meaningful; still record PRIME
        // and syncobj above and report modeset operations as out of scope.
        receipt.unsupported(&format!("cap_modeset[{name}]"), "reason=render_node");
    }

    Some(NodeSummary {
        name: name.to_string(),
        driver,
        is_render,
        fd,
    })
}

fn probe_writeback(
    fd: RawFd,
    node: &str,
    plan: &ModesetPlan,
    wb: &WritebackPlan,
    fb_source: u32,
    mode_blob: u32,
    receipt: &mut Receipt,
) {
    let key = format!("test_writeback[{node}]");
    let width = u32::from(plan.mode.hdisplay);
    let height = u32::from(plan.mode.vdisplay);
    let dumb = match create_dumb(fd, width, height) {
        Ok(d) => d,
        Err(e) => {
            if is_unsupported_err(&e) {
                receipt.unsupported(&key, &format!("writeback_dumb {}", io_err(&e)));
            } else {
                receipt.fail(&key, &format!("writeback_dumb {}", io_err(&e)));
            }
            return;
        }
    };
    let mut map = match Mapping::new(fd, dumb.map_offset, dumb.size) {
        Ok(m) => m,
        Err(e) => {
            receipt.fail(&key, &format!("writeback_map {}", io_err(&e)));
            let _ = destroy_dumb(fd, dumb.handle);
            return;
        }
    };
    map.fill_const(0x5a);
    let (fb_out, method) = match add_fb(fd, &dumb, width, height) {
        Ok(v) => v,
        Err(e) => {
            receipt.unsupported(&key, &format!("writeback_addfb {}", io_err(&e)));
            drop(map);
            let _ = destroy_dumb(fd, dumb.handle);
            return;
        }
    };
    let mut wb_fence: i32 = -1;
    let mut req = build_modeset_request(plan, fb_source, mode_blob, &[], &[]);
    let mut wb_props = vec![
        (wb.crtc_id_prop, plan.crtc_id as u64),
        (wb.fb_prop, fb_out as u64),
    ];
    if let Some(fp) = wb.fence_prop {
        wb_props.push((fp, (&mut wb_fence as *mut i32) as u64));
    }
    req.add(wb.connector_id, wb_props);
    req.user_data = 0xAAAA_000B;
    let flags = DRM_MODE_PAGE_FLIP_EVENT | DRM_MODE_ATOMIC_NONBLOCK | DRM_MODE_ATOMIC_ALLOW_MODESET;
    let committed = match req.commit(fd, flags) {
        Ok(()) => true,
        Err(e) => {
            let detail = format!("commit {} formats={}", io_err(&e), wb.formats);
            if is_unsupported_err(&e) {
                receipt.unsupported(&key, &detail);
            } else {
                receipt.fail(&key, &detail);
            }
            false
        }
    };
    if committed {
        let (ev_ok, ev_detail) = match wait_event(fd, 2000)
            .and_then(|e| parse_event(e, DRM_EVENT_FLIP_COMPLETE, 0xAAAA_000B))
        {
            Ok(d) => (true, d),
            Err(e) => (false, format!("event_error={e}")),
        };
        let mut fence_ok = true;
        let mut fence_detail = "fence=none".to_string();
        if wb_fence >= 0 {
            // SAFETY: kernel wrote a new owned writeback out-fence fd.
            let ofd = unsafe { OwnedFd::from_raw_fd(wb_fence) };
            match poll_fd(ofd.as_raw_fd(), libc::POLLIN, 2000) {
                Ok(revents) => {
                    fence_ok = revents & libc::POLLIN != 0;
                    fence_detail = format!(
                        "fence_fd={} fence_signaled={}",
                        wb_fence,
                        if fence_ok { "yes" } else { "no" }
                    );
                }
                Err(e) => {
                    fence_ok = false;
                    fence_detail = format!("fence_poll_error={}", io_err(&e));
                }
            }
            drop(ofd);
        }
        let pixel = map.first_bytes().unwrap_or([0; 4]);
        // Source frames are filled with b=x+frame*7, g=y+frame*13,
        // r=frame*29+17; frame 1 at (0,0) is (7,13,46).
        let matches = pixel[0] == 7 && pixel[1] == 13 && pixel[2] == 46;
        let detail = format!(
            "commit=OK method={method} fb_out={fb_out} {ev_detail} {fence_detail} target_pixel_bgr=({},{},{}) matches_source={} formats={}",
            pixel[0],
            pixel[1],
            pixel[2],
            if matches { "yes" } else { "no" },
            wb.formats
        );
        if ev_ok && fence_ok && matches {
            receipt.ok(&key, &detail);
        } else {
            receipt.fail(&key, &detail);
        }
        // Detach the writeback connector and release its target buffer.
        let mut disable = build_modeset_request(plan, fb_source, mode_blob, &[], &[]);
        disable.add(wb.connector_id, vec![(wb.crtc_id_prop, 0), (wb.fb_prop, 0)]);
        let detach_ok = disable.commit(fd, DRM_MODE_ATOMIC_ALLOW_MODESET).is_ok();
        let rm_ok = rmfb(fd, fb_out).is_ok();
        let dd_ok = destroy_dumb(fd, dumb.handle).is_ok();
        drop(map);
        if detach_ok && rm_ok && dd_ok {
            receipt.ok(
                &format!("test_writeback_cleanup[{node}]"),
                "detach=OK rmfb=OK destroy_dumb=OK",
            );
        } else {
            receipt.unsupported(
                &format!("test_writeback_cleanup[{node}]"),
                &format!(
                    "detach_ok={} rmfb_ok={} destroy_dumb_ok={}",
                    detach_ok, rm_ok, dd_ok
                ),
            );
        }
        return;
    }
    drop(map);
    let _ = rmfb(fd, fb_out);
    let _ = destroy_dumb(fd, dumb.handle);
}

fn probe_dumb_only(fd: RawFd, node: &str, receipt: &mut Receipt, required: bool) {
    let key = |suffix: &str| format!("test_{suffix}[{node}]");
    let dumb = match create_dumb(fd, 64, 64) {
        Ok(d) => d,
        Err(e) => {
            report_err(receipt, &key("dumb"), &e, required, "CREATE_DUMB");
            return;
        }
    };
    let map = Mapping::new(fd, dumb.map_offset, dumb.size);
    let mapped_ok = map.is_ok();
    let fb = match add_fb(fd, &dumb, 64, 64) {
        Ok((id, method)) => {
            receipt.ok(
                &key("dumb"),
                &format!(
                    "handle={} pitch={} size={} map={} fb_id={id} method={method}",
                    dumb.handle,
                    dumb.pitch,
                    dumb.size,
                    if mapped_ok { "OK" } else { "FAIL" }
                ),
            );
            Some(id)
        }
        Err(e) => {
            report_err(receipt, &key("addfb"), &e, required, "ADDFB");
            None
        }
    };
    drop(map);
    if let Some(id) = fb {
        let rm = rmfb(fd, id);
        match rm {
            Ok(()) => receipt.ok(&key("rmfb"), "OK"),
            Err(e) => report_err(receipt, &key("rmfb"), &e, required, "RMFB"),
        }
    }
    match destroy_dumb(fd, dumb.handle) {
        Ok(()) => receipt.ok(&key("destroy_dumb"), "OK"),
        Err(e) => report_err(receipt, &key("destroy_dumb"), &e, required, "DESTROY_DUMB"),
    }
}

// ---------------------------------------------------------------------------
// Cross-driver PRIME
// ---------------------------------------------------------------------------

fn cross_prime(nodes: &[NodeSummary], receipt: &mut Receipt) {
    let primary: Vec<&NodeSummary> = nodes.iter().filter(|n| !n.is_render).collect();
    for a in &primary {
        for b in &primary {
            if a.name == b.name || a.driver == b.driver {
                continue;
            }
            let key = format!("cap_cross_prime[{}->{}]", a.driver, b.driver);
            let dumb = match create_dumb(a.fd.as_raw_fd(), 64, 64) {
                Ok(d) => d,
                Err(e) => {
                    receipt.unsupported(&key, &format!("source_create_dumb {}", io_err(&e)));
                    continue;
                }
            };
            let mut export = DrmPrimeHandle {
                handle: dumb.handle,
                flags: 0,
                fd: -1,
            };
            let res = ioctl(a.fd.as_raw_fd(), DRM_IOCTL_PRIME_HANDLE_TO_FD, &mut export);
            match res {
                Ok(()) if export.fd >= 0 => {
                    // SAFETY: kernel returned a new owned dma-buf fd.
                    let dmabuf = unsafe { OwnedFd::from_raw_fd(export.fd) };
                    let mut import = DrmPrimeHandle {
                        handle: 0,
                        flags: 0,
                        fd: dmabuf.as_raw_fd(),
                    };
                    match ioctl(b.fd.as_raw_fd(), DRM_IOCTL_PRIME_FD_TO_HANDLE, &mut import) {
                        Ok(()) => {
                            let mut close = DrmGemClose {
                                handle: import.handle,
                                pad: 0,
                            };
                            let _ = ioctl(b.fd.as_raw_fd(), DRM_IOCTL_GEM_CLOSE, &mut close);
                            receipt.ok(&key, "export=OK import=OK");
                        }
                        Err(e) => receipt.unsupported(&key, &format!("import {}", io_err(&e))),
                    }
                    drop(dmabuf);
                }
                Ok(()) => receipt.unsupported(&key, "export=FAIL no_fd"),
                Err(e) => receipt.unsupported(&key, &format!("export {}", io_err(&e))),
            }
            let _ = destroy_dumb(a.fd.as_raw_fd(), dumb.handle);
        }
    }
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

pub fn run_drm_probe() -> Result<(), String> {
    let mut receipt = Receipt::new();
    // SAFETY: getuid has no preconditions.
    let uid = unsafe { libc::getuid() };
    // SAFETY: getpid has no preconditions.
    let pid = unsafe { libc::getpid() };
    receipt.ok(
        "probe_start",
        &format!("uid={uid} pid={pid} mode=guest-synthetic"),
    );

    probe_kernel(&mut receipt);

    let nodes = dri_nodes();
    receipt.ok(
        "dri_nodes",
        &if nodes.is_empty() {
            "none".to_string()
        } else {
            nodes.join(",")
        },
    );
    if nodes.is_empty() {
        receipt.fail("dri_nodes", "no /dev/dri/card* or renderD* nodes");
    }
    for p in ["/dev/udmabuf", "/dev/dma_heap"] {
        let exists = Path::new(p).exists();
        receipt.ok(
            &format!("node[{}]", p.trim_start_matches("/dev/")),
            if exists { "present" } else { "absent" },
        );
    }

    let providers = probe_providers(&mut receipt);

    let mut summaries = Vec::new();
    for name in &nodes {
        let path = Path::new("/dev/dri").join(name);
        let is_render = name.starts_with("renderD");
        if let Some(summary) = probe_node(name, &path, is_render, &providers, &mut receipt) {
            summaries.push(summary);
        }
    }
    cross_prime(&summaries, &mut receipt);

    let drivers: Vec<String> = summaries
        .iter()
        .map(|n| format!("{}={}", n.name, n.driver))
        .collect();
    receipt.ok("cap_drivers", &drivers.join(","));
    let has_vkms = summaries.iter().any(|n| n.driver == "vkms");
    let has_virtio = summaries.iter().any(|n| n.driver == "virtio_gpu");
    if has_vkms {
        receipt.ok("cap_vkms", "present");
    } else {
        receipt.fail("cap_vkms", "vkms DRM node not present in guest");
    }
    if has_virtio {
        receipt.ok("cap_virtio_gpu", "present");
    } else {
        receipt.fail(
            "cap_virtio_gpu",
            "virtio_gpu DRM node not present (QEMU virtio-gpu-pci configured)",
        );
    }

    let verdict = if receipt.failed.is_empty() {
        "PASS"
    } else {
        "FAIL"
    };
    emit("summary", &format!(
        "ok={} unsupported={} failed={} scope=synthetic-virtual-kernel-vkms+virtio-gpu no-physical-gpu",
        receipt.ok,
        receipt.unsupported,
        receipt.failed.len()
    ));
    if !receipt.failed.is_empty() {
        emit("failures", &receipt.failed.join("; "));
    }
    emit("result", verdict);
    if verdict == "PASS" {
        Ok(())
    } else {
        Err(format!(
            "{} required capability checks failed",
            receipt.failed.len()
        ))
    }
}
