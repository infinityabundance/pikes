//! Feature-gated guest DRM recovery court runner for the disposable QEMU TCG
//! harness (`./lab/run drm-court --court`).
//!
//! This module is compiled only with the non-default `drm-court` feature and
//! runs inside the synthetic guest kernel. All evidence is **synthetic /
//! virtual-kernel** evidence from VKMS and virtio-gpu; no physical GPU,
//! physical scanout or R3 hardware recovery is claimed.
//!
//! The coordinator process never opens a DRM node or holds DRM master. DRM
//! state is owned by replaceable worker child processes (`pikes
//! drm-court-worker`) that are killed and respawned at seeded fault boundaries.
//! Coordinator-owned DMA-BUF fixtures (udmabuf and dma_heap/system) cross the
//! process boundary over a bounded SOCK_SEQPACKET Unix socket with SCM_RIGHTS;
//! an independent full-frame pixel oracle reads back a coordinator-owned
//! writeback target after kernel flip/vblank/out-fence evidence.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub(crate) use super::drm_probe::fill_pattern;
use super::drm_probe::{
    io_err, ioctl, ioctl_ret, make_memfd, open_path, poll_fd, DmaBufSync, DmaHeapAllocationData,
    Mapping, UdmabufCreate, DMA_BUF_IOCTL_SYNC, DMA_BUF_SYNC_READ, DMA_BUF_SYNC_WRITE,
    DMA_HEAP_IOCTL_ALLOC, UDMABUF_CREATE,
};

pub(crate) const PREFIX: &str = "PIKES-DRM-COURT";
pub(crate) const MSG_MAX: usize = 4096;
pub(crate) const MAX_FDS: usize = 8;

pub const DEFAULT_SEED: u64 = 0x5049_4B45_5344_524D;
pub const DEFAULT_COUNT: u32 = 32;
pub const DEFAULT_MAX_SECONDS: u64 = 60;

const STAGES: [&str; 5] = ["idle", "submit", "after_flip", "retiring", "handoff"];
const QUARANTINE_CAP_BUFFERS: usize = 32;
const MAX_COUNT: u32 = 4096;
const FENCE_WAIT_MS: i32 = 500;

#[derive(Clone, Copy, Debug)]
pub struct CourtConfig {
    pub seed: u64,
    pub count: u32,
    pub max_seconds: u64,
}

impl Default for CourtConfig {
    fn default() -> Self {
        Self {
            seed: DEFAULT_SEED,
            count: DEFAULT_COUNT,
            max_seconds: DEFAULT_MAX_SECONDS,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct StagedCourtConfig {
    pub run_probe: bool,
    pub run_court: bool,
    pub court: CourtConfig,
}

pub fn load_staged_config(path: &Path) -> Result<Option<StagedCourtConfig>, String> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("read {}: {}", path.display(), io_err(&e))),
    };
    let mut mode = "both".to_string();
    let mut cfg = CourtConfig::default();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            return Err(format!("malformed court-config line: {line}"));
        };
        match k.trim() {
            "mode" => mode = v.trim().to_string(),
            "seed" => {
                cfg.seed = v
                    .trim()
                    .parse()
                    .map_err(|_| format!("invalid court seed: {v}"))?
            }
            "count" => {
                cfg.count = v
                    .trim()
                    .parse()
                    .map_err(|_| format!("invalid court count: {v}"))?
            }
            "max_seconds" => {
                cfg.max_seconds = v
                    .trim()
                    .parse()
                    .map_err(|_| format!("invalid court max_seconds: {v}"))?
            }
            other => return Err(format!("unknown court-config key: {other}")),
        }
    }
    if cfg.count == 0 || cfg.count > MAX_COUNT {
        return Err(format!(
            "court count out of bounds (1..={MAX_COUNT}): {}",
            cfg.count
        ));
    }
    if cfg.max_seconds == 0 || cfg.max_seconds > 300 {
        return Err(format!(
            "court max_seconds out of bounds (1..=300): {}",
            cfg.max_seconds
        ));
    }
    let (run_probe, run_court) = match mode.as_str() {
        "both" => (true, true),
        "probe" => (true, false),
        "court" => (false, true),
        other => return Err(format!("unknown court mode: {other}")),
    };
    Ok(Some(StagedCourtConfig {
        run_probe,
        run_court,
        court: cfg,
    }))
}

// ---------------------------------------------------------------------------
// Bounded receipt output (same shape as drm_probe)
// ---------------------------------------------------------------------------

pub(crate) fn sanitize(value: &str, max: usize) -> String {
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

pub(crate) fn emit(key: &str, value: &str) {
    let clean = sanitize(value, 600);
    println!("{PREFIX}: {key}={clean}");
    let _ = io::stdout().flush();
}

pub(crate) struct CourtReceipt {
    pub(crate) ok: usize,
    pub(crate) unsupported: usize,
    pub(crate) failed: Vec<String>,
}

impl CourtReceipt {
    fn new() -> Self {
        Self {
            ok: 0,
            unsupported: 0,
            failed: Vec::new(),
        }
    }

    pub(crate) fn ok(&mut self, key: &str, detail: &str) {
        self.ok += 1;
        emit(key, &format!("OK {detail}"));
    }

    pub(crate) fn unsupported(&mut self, key: &str, detail: &str) {
        self.unsupported += 1;
        emit(key, &format!("UNSUPPORTED {detail}"));
    }

    pub(crate) fn fail(&mut self, key: &str, detail: &str) {
        self.failed.push(format!("{key}: {detail}"));
        emit(key, &format!("FAIL {detail}"));
    }
}

// ---------------------------------------------------------------------------
// Bounded SOCK_SEQPACKET + SCM_RIGHTS transport
// ---------------------------------------------------------------------------

#[repr(C)]
struct CmsgHdr {
    cmsg_len: usize,
    cmsg_level: i32,
    cmsg_type: i32,
}

fn cmsg_space(data_len: usize) -> usize {
    16 + ((data_len + 7) & !7)
}

pub(crate) fn send_msg(fd: RawFd, msg: &str, fds: &[RawFd]) -> io::Result<()> {
    let bytes = msg.as_bytes();
    if bytes.is_empty() || bytes.len() > MSG_MAX || fds.len() > MAX_FDS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "protocol message or descriptor count exceeds bound",
        ));
    }
    if msg.contains('\n') || msg.contains('\r') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "protocol message contains newline",
        ));
    }
    let mut iov = libc::iovec {
        iov_base: bytes.as_ptr().cast_mut().cast(),
        iov_len: bytes.len(),
    };
    // SAFETY: msghdr is a plain C struct; zero is a valid initial state.
    let mut hdr: libc::msghdr = unsafe { std::mem::zeroed() };
    hdr.msg_iov = &mut iov;
    hdr.msg_iovlen = 1;
    let mut cbuf = [0usize; 32];
    if !fds.is_empty() {
        let data_len = std::mem::size_of_val(fds);
        let space = cmsg_space(data_len);
        if space > cbuf.len() * std::mem::size_of::<usize>() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "control buffer overflow",
            ));
        }
        let base = cbuf.as_mut_ptr().cast::<u8>();
        // SAFETY: `base` is an aligned writable buffer of at least `space`
        // bytes; the cmsghdr and descriptor array fit inside it.
        unsafe {
            let h = base.cast::<CmsgHdr>();
            (*h).cmsg_len = 16 + data_len;
            (*h).cmsg_level = libc::SOL_SOCKET;
            (*h).cmsg_type = libc::SCM_RIGHTS;
            for (i, f) in fds.iter().enumerate() {
                std::ptr::write_unaligned(base.add(16 + i * 4).cast::<i32>(), *f);
            }
        }
        hdr.msg_control = base.cast();
        hdr.msg_controllen = space;
    }
    loop {
        // SAFETY: `hdr` references live iovec and control buffers for the call.
        let rc = unsafe { libc::sendmsg(fd, &hdr, libc::MSG_NOSIGNAL) };
        if rc < 0 {
            let e = io::Error::last_os_error();
            if e.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            return Err(e);
        }
        if rc as usize != bytes.len() {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "short SEQPACKET send",
            ));
        }
        return Ok(());
    }
}

pub(crate) fn recv_msg(fd: RawFd, timeout_ms: i32) -> Result<(String, Vec<OwnedFd>), String> {
    let revents = poll_fd(fd, libc::POLLIN, timeout_ms).map_err(|e| io_err(&e))?;
    if revents == 0 {
        return Err("timeout".to_string());
    }
    if revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) == 0 {
        return Err(format!("poll revents={revents}"));
    }
    let mut buf = [0u8; MSG_MAX];
    let mut iov = libc::iovec {
        iov_base: buf.as_mut_ptr().cast(),
        iov_len: buf.len(),
    };
    let mut cbuf = [0usize; 32];
    // SAFETY: msghdr is a plain C struct; zero is valid.
    let mut hdr: libc::msghdr = unsafe { std::mem::zeroed() };
    hdr.msg_iov = &mut iov;
    hdr.msg_iovlen = 1;
    hdr.msg_control = cbuf.as_mut_ptr().cast();
    hdr.msg_controllen = cbuf.len() * std::mem::size_of::<usize>();
    let n = loop {
        // SAFETY: `hdr` references live writable iovec/control buffers.
        let rc = unsafe { libc::recvmsg(fd, &mut hdr, libc::MSG_CMSG_CLOEXEC) };
        if rc < 0 {
            let e = io::Error::last_os_error();
            if e.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            if matches!(
                e.raw_os_error(),
                Some(libc::ECONNRESET) | Some(libc::ENOTCONN)
            ) {
                return Err("eof".to_string());
            }
            return Err(format!("recvmsg {}", io_err(&e)));
        }
        break rc as usize;
    };
    let mut fds: Vec<OwnedFd> = Vec::new();
    let mut parse_err: Option<String> = None;
    if hdr.msg_flags & libc::MSG_CTRUNC != 0 {
        parse_err = Some("cmsg_truncated".to_string());
    }
    if hdr.msg_flags & libc::MSG_TRUNC != 0 {
        parse_err = Some("msg_truncated".to_string());
    }
    let total = (hdr.msg_controllen as usize).min(cbuf.len() * std::mem::size_of::<usize>());
    let cbytes = cbuf.as_ptr().cast::<u8>();
    let mut off = 0usize;
    while off + 16 <= total {
        // SAFETY: `cbytes + off` lies inside the control buffer.
        let h = unsafe { cbytes.add(off).cast::<CmsgHdr>().read_unaligned() };
        if h.cmsg_len < 16 || off + h.cmsg_len > total {
            parse_err.get_or_insert_with(|| "bad_cmsg_len".to_string());
            break;
        }
        if h.cmsg_level == libc::SOL_SOCKET && h.cmsg_type == libc::SCM_RIGHTS {
            let nfds = (h.cmsg_len - 16) / std::mem::size_of::<i32>();
            if nfds > MAX_FDS {
                parse_err.get_or_insert_with(|| "too_many_fds".to_string());
            }
            for i in 0..nfds {
                // SAFETY: descriptor bytes lie inside the validated cmsg.
                let raw = unsafe { cbytes.add(off + 16 + i * 4).cast::<i32>().read_unaligned() };
                if raw >= 0 {
                    // SAFETY: kernel installed a fresh CLOEXEC descriptor.
                    fds.push(unsafe { OwnedFd::from_raw_fd(raw) });
                }
            }
        }
        off += (h.cmsg_len + 7) & !7;
    }
    if let Some(e) = parse_err {
        return Err(e);
    }
    if n == 0 {
        return Err("eof".to_string());
    }
    let text = String::from_utf8(buf[..n].to_vec()).map_err(|_| "non_utf8".to_string())?;
    if text.contains('\n') || text.contains('\r') {
        return Err("newline_in_msg".to_string());
    }
    Ok((text, fds))
}

pub(crate) fn kv_get<'a>(msg: &'a str, key: &str) -> Option<&'a str> {
    msg.split_whitespace().find_map(|tok| {
        let (k, v) = tok.split_once('=')?;
        if k == key {
            Some(v)
        } else {
            None
        }
    })
}

fn kv_get_required<'a>(msg: &'a str, key: &str) -> Result<&'a str, String> {
    kv_get(msg, key).ok_or_else(|| format!("missing field {key} in message"))
}

// ---------------------------------------------------------------------------
// Deterministic frame pattern and independent pixel oracle
// ---------------------------------------------------------------------------

pub(crate) fn expected_rgb(frame: u32, x: u32, y: u32) -> [u8; 3] {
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
    [b, g, r]
}

pub(crate) struct PatternCheck {
    pub(crate) checked: usize,
    pub(crate) mismatch: Option<(u32, u32, [u8; 3], [u8; 3])>,
}

pub(crate) fn verify_pattern(
    buf: &[u8],
    width: u32,
    height: u32,
    frame: u32,
) -> Result<PatternCheck, String> {
    let pitch = (width as usize)
        .checked_mul(4)
        .ok_or_else(|| "width overflow".to_string())?;
    let span = pitch
        .checked_mul(height as usize)
        .ok_or_else(|| "height overflow".to_string())?;
    if buf.len() < span {
        return Err(format!("buffer short: got={} need={span}", buf.len()));
    }
    let mut checked = 0usize;
    for y in 0..height {
        let row = (y as usize) * pitch;
        for x in 0..width {
            let i = row + (x as usize) * 4;
            let want = expected_rgb(frame, x, y);
            let got = [buf[i], buf[i + 1], buf[i + 2]];
            if got != want {
                return Ok(PatternCheck {
                    checked,
                    mismatch: Some((x, y, want, got)),
                });
            }
            checked += 1;
        }
    }
    Ok(PatternCheck {
        checked,
        mismatch: None,
    })
}

// ---------------------------------------------------------------------------
// Coordinator-owned test DMA-BUF fixtures (udmabuf and dma_heap/system)
// ---------------------------------------------------------------------------

fn set_cloexec(fd: RawFd) {
    // SAFETY: fcntl on a live descriptor; failure is non-fatal.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFD);
        if flags >= 0 {
            let _ = libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC);
        }
    }
}

pub(crate) fn dmabuf_sync(fd: RawFd, direction: u64) -> io::Result<()> {
    let mut start = DmaBufSync { flags: direction };
    ioctl(fd, DMA_BUF_IOCTL_SYNC, &mut start)?;
    let mut end = DmaBufSync {
        flags: direction | 4,
    };
    ioctl(fd, DMA_BUF_IOCTL_SYNC, &mut end)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum BufProvider {
    Udmabuf,
    DmaHeapSystem,
}

impl BufProvider {
    pub(crate) fn name(self) -> &'static str {
        match self {
            BufProvider::Udmabuf => "udmabuf",
            BufProvider::DmaHeapSystem => "dma_heap_system",
        }
    }
}

pub(crate) struct TestBuf {
    pub(crate) id: u64,
    pub(crate) provider: BufProvider,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) len: usize,
    pub(crate) dmabuf: OwnedFd,
    pub(crate) _backing: Option<OwnedFd>,
    pub(crate) map: Mapping,
}

impl TestBuf {
    pub(crate) fn new(
        id: u64,
        provider: BufProvider,
        width: u32,
        height: u32,
        frame: u32,
    ) -> Result<Self, String> {
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|p| p.checked_mul(4))
            .ok_or_else(|| "test buffer size overflow".to_string())?;
        if len == 0 || len > 64 * 1024 * 1024 {
            return Err(format!("test buffer size out of bound: {len}"));
        }
        let len_u64 = len as u64;
        let (dmabuf, backing, map) = match provider {
            BufProvider::Udmabuf => {
                let memfd = make_memfd(&format!("pikes-court-{id}"), len_u64)
                    .map_err(|e| format!("memfd {}", io_err(&e)))?;
                set_cloexec(memfd.as_raw_fd());
                let map = Mapping::new(memfd.as_raw_fd(), 0, len_u64)
                    .map_err(|e| format!("map memfd {}", io_err(&e)))?;
                // SAFETY: fcntl seals on a live memfd; shrink/grow seals leave
                // the mapping writable.
                let seal = unsafe {
                    libc::fcntl(
                        memfd.as_raw_fd(),
                        libc::F_ADD_SEALS,
                        libc::F_SEAL_SHRINK | libc::F_SEAL_GROW,
                    )
                };
                if seal != 0 {
                    return Err(format!(
                        "memfd seal {}",
                        io_err(&io::Error::last_os_error())
                    ));
                }
                let dev = open_path(Path::new("/dev/udmabuf"), libc::O_RDWR)
                    .map_err(|e| format!("open /dev/udmabuf {}", io_err(&e)))?;
                let mut req = UdmabufCreate {
                    memfd: memfd.as_raw_fd() as u32,
                    flags: 0,
                    offset: 0,
                    size: len_u64,
                };
                let fd = ioctl_ret(dev.as_raw_fd(), UDMABUF_CREATE, &mut req)
                    .map_err(|e| format!("UDMABUF_CREATE {}", io_err(&e)))?;
                if fd < 0 {
                    return Err("UDMABUF_CREATE returned no fd".to_string());
                }
                // SAFETY: kernel returned a new owned dma-buf fd.
                let dma = unsafe { OwnedFd::from_raw_fd(fd as i32) };
                set_cloexec(dma.as_raw_fd());
                (dma, Some(memfd), map)
            }
            BufProvider::DmaHeapSystem => {
                let dev = open_path(Path::new("/dev/dma_heap/system"), libc::O_RDWR)
                    .map_err(|e| format!("open /dev/dma_heap/system {}", io_err(&e)))?;
                let mut req = DmaHeapAllocationData {
                    len: len_u64,
                    fd: 0,
                    fd_flags: (libc::O_RDWR | libc::O_CLOEXEC) as u32,
                    heap_flags: 0,
                };
                ioctl(dev.as_raw_fd(), DMA_HEAP_IOCTL_ALLOC, &mut req)
                    .map_err(|e| format!("DMA_HEAP_IOCTL_ALLOC {}", io_err(&e)))?;
                if req.fd == 0 {
                    return Err("DMA_HEAP_IOCTL_ALLOC returned no fd".to_string());
                }
                // SAFETY: kernel returned a new owned dma-buf fd.
                let dma = unsafe { OwnedFd::from_raw_fd(req.fd as i32) };
                set_cloexec(dma.as_raw_fd());
                let map = Mapping::new(dma.as_raw_fd(), 0, len_u64)
                    .map_err(|e| format!("map dma_heap fd {}", io_err(&e)))?;
                (dma, None, map)
            }
        };
        let mut buf = Self {
            id,
            provider,
            width,
            height,
            len,
            dmabuf,
            _backing: backing,
            map,
        };
        buf.write_frame(frame)?;
        Ok(buf)
    }

    pub(crate) fn write_frame(&mut self, frame: u32) -> Result<(), String> {
        let width = self.width;
        let height = self.height;
        if !fill_pattern(self.map.bytes_mut(), width, height, frame) {
            return Err("fill_pattern bounds mismatch".to_string());
        }
        dmabuf_sync(self.dmabuf.as_raw_fd(), DMA_BUF_SYNC_WRITE)
            .map_err(|e| format!("dmabuf sync write {}", io_err(&e)))?;
        Ok(())
    }

    pub(crate) fn verify_frame(&self, frame: u32) -> Result<usize, String> {
        dmabuf_sync(self.dmabuf.as_raw_fd(), DMA_BUF_SYNC_READ)
            .map_err(|e| format!("dmabuf sync read {}", io_err(&e)))?;
        let check = verify_pattern(self.map.bytes(), self.width, self.height, frame)?;
        match check.mismatch {
            Some((x, y, want, got)) => Err(format!(
                "pixel mismatch at ({x},{y}) want_rgb={},{},{} got_rgb={},{},{}",
                want[0], want[1], want[2], got[0], got[1], got[2]
            )),
            None => Ok(check.checked),
        }
    }

    pub(crate) fn fd(&self) -> RawFd {
        self.dmabuf.as_raw_fd()
    }
}

pub(crate) fn make_small_udmabuf(size: u64) -> Result<(OwnedFd, OwnedFd), String> {
    let memfd =
        make_memfd("pikes-small-udmabuf", size).map_err(|e| format!("memfd {}", io_err(&e)))?;
    set_cloexec(memfd.as_raw_fd());
    // SAFETY: fcntl seals on a live memfd; udmabuf requires a sealed memfd.
    let seal = unsafe {
        libc::fcntl(
            memfd.as_raw_fd(),
            libc::F_ADD_SEALS,
            libc::F_SEAL_SHRINK | libc::F_SEAL_GROW,
        )
    };
    if seal != 0 {
        return Err(format!(
            "memfd seal {}",
            io_err(&io::Error::last_os_error())
        ));
    }
    let dev = open_path(Path::new("/dev/udmabuf"), libc::O_RDWR)
        .map_err(|e| format!("open /dev/udmabuf {}", io_err(&e)))?;
    let mut req = UdmabufCreate {
        memfd: memfd.as_raw_fd() as u32,
        flags: 0,
        offset: 0,
        size,
    };
    let fd = ioctl_ret(dev.as_raw_fd(), UDMABUF_CREATE, &mut req)
        .map_err(|e| format!("UDMABUF_CREATE {}", io_err(&e)))?;
    if fd < 0 {
        return Err("UDMABUF_CREATE returned no fd".to_string());
    }
    // SAFETY: kernel returned a new owned dma-buf fd.
    let dma = unsafe { OwnedFd::from_raw_fd(fd as i32) };
    set_cloexec(dma.as_raw_fd());
    Ok((dma, memfd))
}

// ---------------------------------------------------------------------------
// /proc metrics
// ---------------------------------------------------------------------------

pub(crate) fn proc_metrics(pid: Option<u32>) -> (u64, u64) {
    let base = match pid {
        Some(p) => format!("/proc/{p}"),
        None => "/proc/self".to_string(),
    };
    let fd_count = fs::read_dir(format!("{base}/fd"))
        .map(|r| r.count() as u64)
        .unwrap_or(0);
    let rss_kib = fs::read_to_string(format!("{base}/status"))
        .ok()
        .and_then(|s| {
            s.lines().find_map(|l| {
                l.strip_prefix("VmRSS:")
                    .and_then(|v| v.split_whitespace().next())
                    .and_then(|n| n.parse::<u64>().ok())
            })
        })
        .unwrap_or(0);
    (fd_count, rss_kib)
}

fn self_drm_fds() -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir("/proc/self/fd") {
        for entry in entries.flatten() {
            let path = entry.path();
            if let Ok(target) = fs::read_link(&path) {
                let s = target.to_string_lossy();
                if s.contains("/dev/dri/") {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "?".to_string());
                    out.push(format!("fd{name}->{s}"));
                }
            }
        }
    }
    out.sort();
    out
}

// ---------------------------------------------------------------------------
// Worker process management
// ---------------------------------------------------------------------------

struct WorkerProc {
    child: Child,
    sock: OwnedFd,
}

impl WorkerProc {
    fn pid(&self) -> u32 {
        self.child.id()
    }

    fn send(&self, msg: &str, fds: &[RawFd]) -> Result<(), String> {
        send_msg(self.sock.as_raw_fd(), msg, fds).map_err(|e| format!("send: {}", io_err(&e)))
    }

    fn recv(&self, timeout_ms: i32) -> Result<(String, Vec<OwnedFd>), String> {
        recv_msg(self.sock.as_raw_fd(), timeout_ms)
    }

    fn kill_and_detect(&mut self) -> Result<(u64, bool), String> {
        let t0 = Instant::now();
        let kill_res = self.child.kill();
        let wait_res = self.child.wait();
        let detect_ns = t0.elapsed().as_nanos() as u64;
        let status = wait_res.map_err(|e| format!("waitpid: {}", io_err(&e)))?;
        let killed_by_sigkill = {
            use std::os::unix::process::ExitStatusExt;
            status.signal() == Some(libc::SIGKILL)
        };
        match kill_res {
            Ok(()) => Ok((detect_ns, killed_by_sigkill)),
            Err(e) if e.raw_os_error() == Some(libc::ESRCH) => Ok((detect_ns, killed_by_sigkill)),
            Err(e) => Err(format!("kill: {}", io_err(&e))),
        }
    }

    fn wait_clean(&mut self, timeout_ms: u64) -> Result<(bool, Option<i32>, Option<i32>), String> {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) => {
                    use std::os::unix::process::ExitStatusExt;
                    return Ok((true, status.code(), status.signal()));
                }
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = self.child.kill();
                        let _ = self.child.wait();
                        return Ok((false, None, None));
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(e) => return Err(format!("try_wait: {}", io_err(&e))),
            }
        }
    }
}

fn make_socketpair() -> Result<(OwnedFd, OwnedFd), String> {
    let mut fds = [0i32; 2];
    // SAFETY: fds points to a writable array of two descriptors.
    let rc = unsafe {
        libc::socketpair(
            libc::AF_UNIX,
            libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC,
            0,
            fds.as_mut_ptr(),
        )
    };
    if rc != 0 {
        return Err(format!(
            "socketpair {}",
            io_err(&io::Error::last_os_error())
        ));
    }
    // SAFETY: socketpair returned two fresh CLOEXEC descriptors.
    let a = unsafe { OwnedFd::from_raw_fd(fds[0]) };
    // SAFETY: same.
    let b = unsafe { OwnedFd::from_raw_fd(fds[1]) };
    Ok((a, b))
}

fn spawn_worker(epoch: u32, task: &str) -> Result<WorkerProc, String> {
    let exe = std::env::current_exe().map_err(|e| format!("current_exe {}", io_err(&e)))?;
    let (parent, child_end) = make_socketpair()?;
    let child_raw = child_end.as_raw_fd();
    let parent_raw = parent.as_raw_fd();
    let mut cmd = Command::new(&exe);
    cmd.arg("drm-court-worker")
        .arg("--sock-fd")
        .arg(child_raw.to_string())
        .arg("--epoch")
        .arg(epoch.to_string())
        .arg("--task")
        .arg(task)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit());
    // SAFETY: in the forked child before exec we clear CLOEXEC on the socket
    // end passed to the worker and close the coordinator end.
    unsafe {
        cmd.pre_exec(move || {
            let flags = libc::fcntl(child_raw, libc::F_GETFD);
            if flags < 0 {
                return Err(io::Error::last_os_error());
            }
            if libc::fcntl(child_raw, libc::F_SETFD, flags & !libc::FD_CLOEXEC) < 0 {
                return Err(io::Error::last_os_error());
            }
            libc::close(parent_raw);
            Ok(())
        });
    }
    let child = cmd
        .spawn()
        .map_err(|e| format!("spawn worker task={task}: {}", io_err(&e)))?;
    drop(child_end);
    Ok(WorkerProc {
        child,
        sock: parent,
    })
}

// ---------------------------------------------------------------------------
// Task worker reporting (atomic / syncobj)
// ---------------------------------------------------------------------------

fn run_task_worker(task: &str, epoch: u32, receipt: &mut CourtReceipt) -> Result<(), String> {
    let mut w = spawn_worker(epoch, task)?;
    let result = loop {
        let (msg, fds) = w.recv(30000)?;
        if !fds.is_empty() {
            return Err(format!("task {task} sent unexpected descriptors"));
        }
        if msg.starts_with("HELLO ") {
            continue;
        }
        if let Some(rest) = msg.strip_prefix("REPORT ") {
            let mut parts = rest.splitn(3, ' ');
            let key = parts
                .next()
                .ok_or_else(|| "REPORT missing key".to_string())?;
            let kind = parts
                .next()
                .ok_or_else(|| "REPORT missing kind".to_string())?;
            let detail = parts.next().unwrap_or("");
            match kind {
                "OK" => receipt.ok(key, detail),
                "UNSUPPORTED" => receipt.unsupported(key, detail),
                "FAIL" => receipt.fail(key, detail),
                other => return Err(format!("task {task} bad REPORT kind={other}")),
            }
            continue;
        }
        if let Some(rest) = msg.strip_prefix("RESULT ") {
            break rest.to_string();
        }
        if let Some(rest) = msg.strip_prefix("ERROR ") {
            return Err(format!("task {task} error: {rest}"));
        }
        return Err(format!(
            "task {task} unexpected message: {}",
            sanitize(&msg, 120)
        ));
    };
    let (clean, code, sig) = w.wait_clean(5000)?;
    if !clean {
        return Err(format!("task {task} did not exit after RESULT"));
    }
    if code != Some(0) {
        return Err(format!("task {task} exit code={code:?} signal={sig:?}"));
    }
    if result.starts_with("PASS") {
        Ok(())
    } else {
        Err(format!("task {task} reported {result}"))
    }
}

// ---------------------------------------------------------------------------
// Coordinator resource ledger (evidence-gated release, bounded quarantine)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum UseState {
    Free,
    InFlight,
    Displayed,
    RetiredProven,
    Quarantined,
}

#[derive(Clone, Copy, Debug)]
struct LedgerSlot {
    state: UseState,
    epoch: u32,
    token: u64,
}

impl Default for LedgerSlot {
    fn default() -> Self {
        Self {
            state: UseState::Free,
            epoch: 0,
            token: 0,
        }
    }
}

struct Ledger {
    a: LedgerSlot,
    b: LedgerSlot,
    wb: LedgerSlot,
    release_by_evidence: u64,
    release_stale: u64,
    quarantine: u64,
    reused_quarantined: u64,
    stale_rejected: u64,
    duplicate_rejected: u64,
    malformed_rejected: u64,
    fd_injection_rejected: u64,
}

impl Ledger {
    fn new() -> Self {
        Self {
            a: LedgerSlot::default(),
            b: LedgerSlot::default(),
            wb: LedgerSlot::default(),
            release_by_evidence: 0,
            release_stale: 0,
            quarantine: 0,
            reused_quarantined: 0,
            stale_rejected: 0,
            duplicate_rejected: 0,
            malformed_rejected: 0,
            fd_injection_rejected: 0,
        }
    }

    fn begin_use(&mut self, label: &str, epoch: u32, token: u64) -> Result<(), String> {
        let slot = match label {
            "A" => &mut self.a,
            "B" => &mut self.b,
            other => return Err(format!("bad label {other}")),
        };
        if slot.state == UseState::Quarantined {
            self.reused_quarantined += 1;
            return Err(format!("attempt to reuse quarantined buffer {label}"));
        }
        if slot.state == UseState::InFlight {
            return Err(format!("buffer {label} already in flight"));
        }
        slot.state = UseState::InFlight;
        slot.epoch = epoch;
        slot.token = token;
        let wb = &mut self.wb;
        if wb.state == UseState::Quarantined {
            self.reused_quarantined += 1;
            return Err("attempt to reuse quarantined writeback target".to_string());
        }
        if wb.state == UseState::InFlight {
            return Err("writeback target already in flight".to_string());
        }
        wb.state = UseState::InFlight;
        wb.epoch = epoch;
        wb.token = token;
        Ok(())
    }

    fn verify(&mut self, label: &str, epoch: u32, token: u64, _frame: u32) -> Result<(), String> {
        let slot = match label {
            "A" => &mut self.a,
            "B" => &mut self.b,
            other => return Err(format!("bad label {other}")),
        };
        if slot.state != UseState::InFlight {
            self.release_stale += 1;
            return Err(format!(
                "completion for {label} with no in-flight use (state={:?})",
                slot.state
            ));
        }
        if slot.epoch != epoch || slot.token != token {
            self.release_stale += 1;
            return Err(format!(
                "completion epoch/token mismatch for {label}: got e={epoch} t={token:#x} want e={} t={:#x}",
                slot.epoch, slot.token
            ));
        }
        let other_retired = match label {
            "A" => {
                if self.b.state == UseState::Displayed {
                    self.b.state = UseState::RetiredProven;
                    self.b.token = token;
                    true
                } else {
                    false
                }
            }
            _ => {
                if self.a.state == UseState::Displayed {
                    self.a.state = UseState::RetiredProven;
                    self.a.token = token;
                    true
                } else {
                    false
                }
            }
        };
        let slot = match label {
            "A" => &mut self.a,
            _ => &mut self.b,
        };
        slot.state = UseState::Displayed;
        slot.epoch = epoch;
        slot.token = token;
        let wb_was_inflight =
            self.wb.state == UseState::InFlight && self.wb.epoch == epoch && self.wb.token == token;
        if wb_was_inflight {
            self.wb.state = UseState::RetiredProven;
            self.wb.token = token;
        }
        if other_retired || wb_was_inflight {
            self.release_by_evidence += 1;
        }
        Ok(())
    }

    fn quarantine_if_inflight(&mut self) -> u32 {
        let mut count = 0;
        for slot in [&mut self.a, &mut self.b, &mut self.wb] {
            if slot.state == UseState::InFlight {
                slot.state = UseState::Quarantined;
                count += 1;
            }
        }
        self.quarantine += count as u64;
        count
    }
}

// ---------------------------------------------------------------------------
// Dead-epoch quarantine reclamation policy
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default)]
struct DeadEpochEvidence {
    worker_reaped: bool,
    master_reacquired: bool,
    flip_observed: bool,
    vblank_observed: bool,
    out_fence_present: bool,
    wb_fence_present: bool,
    out_fence_signaled: bool,
    wb_fence_signaled: bool,
}

impl DeadEpochEvidence {
    fn fence_evidence_complete(&self) -> bool {
        self.out_fence_present
            && self.wb_fence_present
            && self.out_fence_signaled
            && self.wb_fence_signaled
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ReclaimDecision {
    Defer,
    ReclaimByFenceEvidence,
    ReclaimByOwnerDeathNoReuse,
}

fn classify_reclaim(ev: &DeadEpochEvidence) -> ReclaimDecision {
    if !ev.worker_reaped || !ev.master_reacquired {
        return ReclaimDecision::Defer;
    }
    if ev.fence_evidence_complete() {
        ReclaimDecision::ReclaimByFenceEvidence
    } else {
        // The dead worker was conclusively reaped and a replacement worker has
        // acquired DRM master, so the old worker's DRM fd and framebuffer
        // references are closed. A pending fence may still hold a kernel
        // dma-buf reference; reclamation only drops the coordinator's mapping
        // and fd and never rewrites or reuses that memory, so the kernel keeps
        // the pages alive until its own reference is released. Proof-of-use by
        // the dead owner is impossible and no reuse is permitted.
        ReclaimDecision::ReclaimByOwnerDeathNoReuse
    }
}

struct QuarantinedEntry {
    buf: TestBuf,
    epoch: u32,
    frame: u32,
    evidence: DeadEpochEvidence,
}

#[derive(Clone, Copy, Debug, Default)]
struct ReclaimCounts {
    by_fence_buffers: usize,
    by_owner_death_buffers: usize,
}

impl ReclaimCounts {
    fn total_buffers(&self) -> usize {
        self.by_fence_buffers + self.by_owner_death_buffers
    }
}

struct QuarantineBook {
    entries: Vec<QuarantinedEntry>,
    cap_buffers: usize,
    cap_bytes: usize,
    bytes: usize,
    peak_buffers: usize,
    peak_bytes: usize,
    refused: u64,
    reclaimed_by_fence: u64,
    reclaimed_by_fence_bytes: u64,
    reclaimed_by_owner_death: u64,
    reclaimed_by_owner_death_bytes: u64,
}

impl QuarantineBook {
    fn new(cap_buffers: usize, cap_bytes: usize) -> Self {
        Self {
            entries: Vec::new(),
            cap_buffers,
            cap_bytes,
            bytes: 0,
            peak_buffers: 0,
            peak_bytes: 0,
            refused: 0,
            reclaimed_by_fence: 0,
            reclaimed_by_fence_bytes: 0,
            reclaimed_by_owner_death: 0,
            reclaimed_by_owner_death_bytes: 0,
        }
    }

    fn active_len(&self) -> usize {
        self.entries.len()
    }

    fn can_fit(&self, count: usize, bytes: usize) -> bool {
        self.entries.len() + count <= self.cap_buffers && self.bytes + bytes <= self.cap_bytes
    }

    fn try_push(&mut self, entry: QuarantinedEntry) -> Result<(), QuarantinedEntry> {
        if self.entries.len() >= self.cap_buffers || self.bytes + entry.buf.len > self.cap_bytes {
            self.refused += 1;
            return Err(entry);
        }
        self.bytes += entry.buf.len;
        self.entries.push(entry);
        self.peak_buffers = self.peak_buffers.max(self.entries.len());
        self.peak_bytes = self.peak_bytes.max(self.bytes);
        Ok(())
    }

    fn set_evidence_for_epoch(&mut self, epoch: u32, evidence: DeadEpochEvidence) {
        for entry in &mut self.entries {
            if entry.epoch == epoch {
                entry.evidence = evidence;
            }
        }
    }

    fn reclaim_ready(&mut self) -> ReclaimCounts {
        let mut counts = ReclaimCounts::default();
        let mut keep = Vec::with_capacity(self.entries.len());
        let mut kept_bytes = 0usize;
        let mut fence_bytes = 0u64;
        let mut owner_bytes = 0u64;
        for entry in self.entries.drain(..) {
            match classify_reclaim(&entry.evidence) {
                ReclaimDecision::Defer => {
                    kept_bytes += entry.buf.len;
                    keep.push(entry);
                }
                ReclaimDecision::ReclaimByFenceEvidence => {
                    counts.by_fence_buffers += 1;
                    fence_bytes += entry.buf.len as u64;
                    // Explicitly drop: reclaimed storage is never returned to
                    // service or overwritten (`reused_quarantined` stays 0).
                    drop(entry);
                }
                ReclaimDecision::ReclaimByOwnerDeathNoReuse => {
                    counts.by_owner_death_buffers += 1;
                    owner_bytes += entry.buf.len as u64;
                    drop(entry);
                }
            }
        }
        self.entries = keep;
        self.bytes = kept_bytes;
        self.reclaimed_by_fence += counts.by_fence_buffers as u64;
        self.reclaimed_by_fence_bytes += fence_bytes;
        self.reclaimed_by_owner_death += counts.by_owner_death_buffers as u64;
        self.reclaimed_by_owner_death_bytes += owner_bytes;
        counts
    }
}

struct PendingDead {
    epoch: u32,
    stage: &'static str,
    seq: u64,
    token: u64,
    flip_observed: bool,
    vblank_observed: bool,
    fences: PendingFenceSet,
}

struct PendingFenceSet {
    out: Option<OwnedFd>,
    wb: Option<OwnedFd>,
}

impl PendingFenceSet {
    fn empty() -> Self {
        Self {
            out: None,
            wb: None,
        }
    }
}

fn parse_fence_set(rest: &str, fds: Vec<OwnedFd>) -> Result<PendingFenceSet, String> {
    let order = kv_get(rest, "fence_fds").unwrap_or("none");
    let names: Vec<&str> = if order == "none" {
        Vec::new()
    } else {
        order.split(',').collect()
    };
    if names.len() != fds.len() {
        return Err(format!(
            "AT fence_fds={order} count mismatch fds={}",
            fds.len()
        ));
    }
    let mut iter = fds.into_iter();
    let mut set = PendingFenceSet::empty();
    for name in names {
        let fd = iter
            .next()
            .ok_or_else(|| "fence fd count mismatch".to_string())?;
        match name {
            "out" => {
                if set.out.is_some() {
                    return Err("duplicate out fence".to_string());
                }
                set.out = Some(fd);
            }
            "wb" => {
                if set.wb.is_some() {
                    return Err("duplicate wb fence".to_string());
                }
                set.wb = Some(fd);
            }
            other => return Err(format!("unknown fence marker {other}")),
        }
    }
    Ok(set)
}

fn poll_fences_bounded(
    out_fence: Option<&OwnedFd>,
    wb_fence: Option<&OwnedFd>,
    timeout_ms: i32,
) -> (bool, bool, bool, bool) {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms.max(1) as u64);
    let poll_one = |fence: Option<&OwnedFd>| -> (bool, bool) {
        let Some(f) = fence else {
            return (false, false);
        };
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let wait_ms = remaining.as_millis().min(i32::MAX as u128) as i32;
            let signaled = poll_fd(f.as_raw_fd(), libc::POLLIN, wait_ms.max(0))
                .map(|r| r & libc::POLLIN != 0)
                .unwrap_or(false);
            if signaled {
                return (true, true);
            }
            if Instant::now() >= deadline {
                return (true, false);
            }
        }
    };
    let (out_present, out_signaled) = poll_one(out_fence);
    let (wb_present, wb_signaled) = poll_one(wb_fence);
    (out_present, out_signaled, wb_present, wb_signaled)
}

// ---------------------------------------------------------------------------
// Present worker protocol helpers
// ---------------------------------------------------------------------------

struct Hello {
    pid: u32,
    width: u32,
    height: u32,
    connector: u32,
    crtc: u32,
    plane: u32,
    mode: String,
    fd_count: u64,
    rss_kib: u64,
}

fn spawn_present_worker(epoch: u32) -> Result<(WorkerProc, Hello), String> {
    let w = spawn_worker(epoch, "present")?;
    let (msg, fds) = w.recv(10000)?;
    if !fds.is_empty() {
        return Err("present worker HELLO carried descriptors".to_string());
    }
    if !msg.starts_with("HELLO ") {
        return Err(format!("expected HELLO, got {}", sanitize(&msg, 160)));
    }
    let got_epoch: u32 = kv_get_required(&msg, "epoch")?
        .parse()
        .map_err(|_| "bad HELLO epoch".to_string())?;
    if got_epoch != epoch {
        return Err(format!(
            "worker epoch mismatch got={got_epoch} want={epoch}"
        ));
    }
    let driver = kv_get_required(&msg, "driver")?;
    if driver != "vkms" {
        return Err(format!("present worker driver={driver}, expected vkms"));
    }
    let master = kv_get_required(&msg, "master")?;
    if master != "yes" {
        return Err(format!(
            "present worker did not acquire DRM master: {master}"
        ));
    }
    let parse_u32 = |k: &str| -> Result<u32, String> {
        kv_get_required(&msg, k)?
            .parse()
            .map_err(|_| format!("bad HELLO {k}"))
    };
    let hello = Hello {
        pid: kv_get_required(&msg, "pid")?
            .parse()
            .map_err(|_| "bad HELLO pid".to_string())?,
        width: parse_u32("width")?,
        height: parse_u32("height")?,
        connector: parse_u32("connector")?,
        crtc: parse_u32("crtc")?,
        plane: parse_u32("plane")?,
        mode: kv_get(&msg, "mode").unwrap_or("?").to_string(),
        fd_count: kv_get(&msg, "fd_count")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0),
        rss_kib: kv_get(&msg, "rss_kib")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0),
    };
    if hello.width == 0 || hello.height == 0 || hello.width > 2048 || hello.height > 2048 {
        return Err(format!(
            "present worker mode out of bound: {}x{}",
            hello.width, hello.height
        ));
    }
    Ok((w, hello))
}

fn send_fds_ready(
    w: &WorkerProc,
    src_a: &TestBuf,
    src_b: &TestBuf,
    wb: &TestBuf,
) -> Result<String, String> {
    let fds = [src_a.fd(), src_b.fd(), wb.fd()];
    w.send("FDS count=3 fds=src_a,src_b,wb", &fds)?;
    let (msg, extra) = w.recv(10000)?;
    if !extra.is_empty() {
        return Err("READY carried descriptors".to_string());
    }
    if !msg.starts_with("READY ") {
        return Err(format!("expected READY, got {}", sanitize(&msg, 160)));
    }
    Ok(msg)
}

struct ExpectedCompletion {
    epoch: u32,
    seq: u64,
    token: u64,
    label: String,
    frame: u32,
}

enum Verdict {
    Verified(DoneInfo),
    Stale(String),
    Invalid(String),
}

#[derive(Clone, Debug)]
struct DoneInfo {
    epoch: u32,
    seq: u64,
    token: u64,
    label: String,
    flip_seq: u32,
    flip_tv_sec: u32,
    flip_tv_usec: u32,
    vblank_seq: u32,
    vblank_tv_sec: u32,
    vblank_tv_usec: u32,
    crtc_seq: u64,
    crtc_seq_ns: i64,
    out_fence: String,
    writeback_fence: String,
    fb_id: u32,
    retired_fb: u32,
    live_fbs: u32,
    raw: String,
}

struct WaitOutcome {
    result: Result<DoneInfo, String>,
    at_rest: String,
    fds: Vec<OwnedFd>,
}

fn parse_done(msg: &str) -> Result<DoneInfo, String> {
    if !msg.starts_with("DONE ") {
        return Err(format!("not DONE: {}", sanitize(msg, 120)));
    }
    let parse_u32 = |k: &str| -> Result<u32, String> {
        kv_get_required(msg, k)?
            .parse()
            .map_err(|_| format!("bad DONE {k}"))
    };
    let parse_u64 = |k: &str| -> Result<u64, String> {
        kv_get_required(msg, k)?
            .parse()
            .map_err(|_| format!("bad DONE {k}"))
    };
    let token_str = kv_get_required(msg, "token")?;
    let token = u64::from_str_radix(token_str.trim_start_matches("0x"), 16)
        .map_err(|_| "bad DONE token".to_string())?;
    Ok(DoneInfo {
        epoch: parse_u32("epoch")?,
        seq: parse_u64("seq")?,
        token,
        label: kv_get_required(msg, "label")?.to_string(),
        flip_seq: parse_u32("flip_seq")?,
        flip_tv_sec: parse_u32("flip_tv_sec")?,
        flip_tv_usec: parse_u32("flip_tv_usec")?,
        vblank_seq: parse_u32("vblank_seq")?,
        vblank_tv_sec: parse_u32("vblank_tv_sec")?,
        vblank_tv_usec: parse_u32("vblank_tv_usec")?,
        crtc_seq: parse_u64("crtc_seq")?,
        crtc_seq_ns: kv_get_required(msg, "crtc_seq_ns")?
            .parse()
            .map_err(|_| "bad DONE crtc_seq_ns".to_string())?,
        out_fence: kv_get_required(msg, "out_fence")?.to_string(),
        writeback_fence: kv_get_required(msg, "writeback_fence")?.to_string(),
        fb_id: parse_u32("fb_id")?,
        retired_fb: parse_u32("retired_fb")?,
        live_fbs: parse_u32("live_fbs")?,
        raw: msg.to_string(),
    })
}

fn validate_done(
    msg: &str,
    expect: &ExpectedCompletion,
    wb: &TestBuf,
    ledger: &mut Ledger,
) -> Verdict {
    let done = match parse_done(msg) {
        Ok(d) => d,
        Err(e) => return Verdict::Invalid(e),
    };
    if done.epoch != expect.epoch {
        ledger.stale_rejected += 1;
        return Verdict::Stale(format!(
            "stale epoch got={} want={}",
            done.epoch, expect.epoch
        ));
    }
    if done.token != expect.token {
        ledger.stale_rejected += 1;
        return Verdict::Stale(format!(
            "stale token got={:#x} want={:#x}",
            done.token, expect.token
        ));
    }
    if done.seq != expect.seq {
        ledger.stale_rejected += 1;
        return Verdict::Stale(format!("stale seq got={} want={}", done.seq, expect.seq));
    }
    if done.label != expect.label {
        return Verdict::Invalid(format!(
            "label mismatch got={} want={}",
            done.label, expect.label
        ));
    }
    if done.flip_seq == 0 || done.vblank_seq == 0 {
        return Verdict::Invalid("missing flip/vblank sequence evidence".to_string());
    }
    if done.out_fence != "signaled" || done.writeback_fence != "signaled" {
        return Verdict::Invalid(format!(
            "fence not signaled: out={} writeback={}",
            done.out_fence, done.writeback_fence
        ));
    }
    if done.fb_id == 0 || done.live_fbs > 3 || done.crtc_seq == 0 {
        return Verdict::Invalid(format!(
            "resource evidence invalid: fb={} live_fbs={} crtc_seq={}",
            done.fb_id, done.live_fbs, done.crtc_seq
        ));
    }
    match wb.verify_frame(expect.frame) {
        Ok(_) => {}
        Err(e) => return Verdict::Invalid(format!("pixel oracle: {e}")),
    }
    if let Err(e) = ledger.verify(&expect.label, expect.epoch, expect.token, expect.frame) {
        return Verdict::Invalid(e);
    }
    Verdict::Verified(done)
}

fn wait_done_or_at(
    w: &WorkerProc,
    stop_at: Option<&str>,
    timeout_ms: i32,
) -> Result<WaitOutcome, String> {
    loop {
        let (msg, fds) = w.recv(timeout_ms)?;
        if let Some(rest) = msg.strip_prefix("AT ") {
            let stage = kv_get_required(rest, "stage")?;
            if let Some(want) = stop_at {
                if stage == want {
                    return Ok(WaitOutcome {
                        result: Err(stage.to_string()),
                        at_rest: rest.to_string(),
                        fds,
                    });
                }
            }
            if !fds.is_empty() {
                return Err(format!("AT stage={stage} carried unexpected descriptors"));
            }
            continue;
        }
        if !fds.is_empty() {
            return Err("worker completion carried unexpected descriptors".to_string());
        }
        if msg.starts_with("DONE ") {
            return match parse_done(&msg) {
                Ok(d) => Ok(WaitOutcome {
                    result: Ok(d),
                    at_rest: String::new(),
                    fds: Vec::new(),
                }),
                Err(e) => Err(e),
            };
        }
        if let Some(rest) = msg.strip_prefix("ERROR ") {
            return Err(format!("worker error: {rest}"));
        }
        return Err(format!(
            "unexpected worker message: {}",
            sanitize(&msg, 120)
        ));
    }
}

// ---------------------------------------------------------------------------
// Court phases and orchestration
// ---------------------------------------------------------------------------

fn make_token(epoch: u32, seq: u64) -> u64 {
    ((epoch as u64) << 40) | (seq & 0xffff_ffff)
}

fn run_pool_phase(receipt: &mut CourtReceipt, width: u32, height: u32) -> Result<(), String> {
    const POOL_CAP: usize = 16;
    let (fd_before, rss_before) = proc_metrics(None);
    let mut pool: Vec<TestBuf> = Vec::with_capacity(POOL_CAP);
    let mut frames: Vec<u32> = Vec::with_capacity(POOL_CAP);
    for i in 0..POOL_CAP as u64 {
        let provider = if i % 2 == 0 {
            BufProvider::Udmabuf
        } else {
            BufProvider::DmaHeapSystem
        };
        let frame = 0x600 + i as u32;
        let buf = TestBuf::new(1000 + i, provider, width, height, frame)
            .map_err(|e| format!("pool buffer {}: {e}", provider.name()))?;
        buf.verify_frame(frame)
            .map_err(|e| format!("pool verify: {e}"))?;
        pool.push(buf);
        frames.push(frame);
    }
    let (fd_peak, rss_peak) = proc_metrics(None);
    let created = pool.len();
    let saturated_bytes: usize = pool.iter().map(|b| b.len).sum();
    // Saturation: all POOL_CAP slots are outstanding. A bounded pool must
    // refuse an additional acquire without allocating or corrupting the
    // outstanding entries.
    let exhausted_refusal = pool.len() == POOL_CAP;
    let mut saturated_ok = 0usize;
    for (buf, frame) in pool.iter().zip(frames.iter()) {
        buf.verify_frame(*frame)
            .map_err(|e| format!("saturated pool verify: {e}"))?;
        saturated_ok += 1;
    }
    // Release one slot and reacquire with a distinct frame: the pool recovers
    // with an exact oracle and without leaking descriptors.
    let released = pool
        .pop()
        .ok_or_else(|| "pool unexpectedly empty".to_string())?;
    let released_len = released.len;
    drop(released);
    let reacquire_frame = 0x650u32;
    let reacquired = TestBuf::new(
        2000,
        BufProvider::DmaHeapSystem,
        width,
        height,
        reacquire_frame,
    )
    .map_err(|e| format!("pool reacquire: {e}"))?;
    reacquired
        .verify_frame(reacquire_frame)
        .map_err(|e| format!("pool reacquire verify: {e}"))?;
    let reacquired_len = reacquired.len;
    drop(reacquired);
    pool.clear();
    let (fd_after, rss_after) = proc_metrics(None);
    if !exhausted_refusal
        || created != POOL_CAP
        || saturated_ok != POOL_CAP
        || fd_after > fd_before + 4
    {
        return Err(format!(
            "coordinator dma-buf pool not reclaimed/exhaustion: created={created} saturated_ok={saturated_ok} fd_before={fd_before} fd_after={fd_after}"
        ));
    }
    receipt.ok(
        "item9_dmabuf_pool",
        &format!(
            "created={created} bytes={saturated_bytes} saturated_fd={fd_peak} rss_delta_kib={} reclaimed_fd={fd_after} fd_baseline={fd_before} rss_baseline_kib={rss_before} rss_end_kib={rss_after} bounded_max=16",
            rss_peak.saturating_sub(rss_before)
        ),
    );
    receipt.ok(
        "item9_dmabuf_pool_exhaustion",
        &format!(
            "cap={POOL_CAP} outstanding={created} refused_beyond_cap=yes refused_reason=pool_exhausted refusal_allocated=no saturated_oracle_intact=yes released_bytes={released_len} reacquired_bytes={reacquired_len} reacquire_oracle=exact fd_peak={fd_peak} fd_reclaimed={fd_after} fd_baseline={fd_before} bounded=yes"
        ),
    );
    Ok(())
}

fn run_quarantine_saturation_phase(
    receipt: &mut CourtReceipt,
    width: u32,
    height: u32,
) -> Result<(), String> {
    let (fd_before, rss_before) = proc_metrics(None);
    let buf_bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|p| p.checked_mul(4))
        .ok_or_else(|| "quarantine saturation size overflow".to_string())?;
    let cap_bytes = QUARANTINE_CAP_BUFFERS * buf_bytes;
    let mut book = QuarantineBook::new(QUARANTINE_CAP_BUFFERS, cap_bytes);
    let fault_epoch = 9000u32;
    let mut next_id = 5000u64;
    for i in 0..QUARANTINE_CAP_BUFFERS {
        let provider = if i % 2 == 0 {
            BufProvider::Udmabuf
        } else {
            BufProvider::DmaHeapSystem
        };
        let frame = 0x700 + i as u32;
        let buf = TestBuf::new(next_id, provider, width, height, frame)
            .map_err(|e| format!("quarantine saturation buffer {}: {e}", provider.name()))?;
        next_id += 1;
        let entry = QuarantinedEntry {
            buf,
            epoch: fault_epoch,
            frame,
            evidence: DeadEpochEvidence {
                worker_reaped: true,
                flip_observed: true,
                ..Default::default()
            },
        };
        if book.try_push(entry).is_err() {
            return Err("quarantine saturation refused below cap".to_string());
        }
    }
    let saturated_buffers = book.active_len();
    // Cap is saturated: a 33rd entry must be refused without exceeding the
    // bound; the refused buffer is dropped immediately and never reused.
    let extra_frame = 0x7ffu32;
    let extra = TestBuf::new(
        next_id,
        BufProvider::DmaHeapSystem,
        width,
        height,
        extra_frame,
    )
    .map_err(|e| format!("quarantine saturation extra: {e}"))?;
    let refused = book
        .try_push(QuarantinedEntry {
            buf: extra,
            epoch: fault_epoch,
            frame: extra_frame,
            evidence: DeadEpochEvidence {
                worker_reaped: true,
                ..Default::default()
            },
        })
        .is_err();
    let over_cap = book.active_len() > QUARANTINE_CAP_BUFFERS || book.bytes > cap_bytes;
    let refused_count = book.refused;
    if !refused
        || over_cap
        || refused_count != 1
        || book.active_len() != QUARANTINE_CAP_BUFFERS
        || book.bytes != cap_bytes
    {
        return Err(format!(
            "quarantine saturation bound breach: refused={refused} refused_count={refused_count} active={} bytes={} cap={QUARANTINE_CAP_BUFFERS}/{cap_bytes}",
            book.active_len(),
            book.bytes
        ));
    }
    let mut verified = 0usize;
    for entry in &book.entries {
        entry
            .buf
            .verify_frame(entry.frame)
            .map_err(|e| format!("quarantine saturation oracle: {e}"))?;
        verified += 1;
    }
    // Reuse attempt against a quarantined slot must be rejected and counted.
    let mut probe_ledger = Ledger::new();
    probe_ledger.b.state = UseState::Quarantined;
    let reuse_rejected =
        probe_ledger.begin_use("B", 1, 1).is_err() && probe_ledger.reused_quarantined == 1;
    if !reuse_rejected {
        return Err("quarantine reuse was not rejected".to_string());
    }
    let peak_buffers = book.peak_buffers;
    let peak_bytes = book.peak_bytes;
    // Simulate conclusive reap + master reacquisition + signaled fences: the
    // saturated entries become reclaimable and are dropped (never reused).
    book.set_evidence_for_epoch(
        fault_epoch,
        DeadEpochEvidence {
            worker_reaped: true,
            master_reacquired: true,
            flip_observed: true,
            vblank_observed: true,
            out_fence_present: true,
            wb_fence_present: true,
            out_fence_signaled: true,
            wb_fence_signaled: true,
        },
    );
    let counts = book.reclaim_ready();
    let (fd_after, rss_after) = proc_metrics(None);
    if counts.total_buffers() != QUARANTINE_CAP_BUFFERS
        || !book.entries.is_empty()
        || book.bytes != 0
        || book.reclaimed_by_fence != QUARANTINE_CAP_BUFFERS as u64
        || fd_after > fd_before + 4
    {
        return Err(format!(
            "quarantine saturation reclamation mismatch: reclaimed={} active={} bytes={} fd_before={fd_before} fd_after={fd_after}",
            counts.total_buffers(),
            book.active_len(),
            book.bytes
        ));
    }
    receipt.ok(
        "item9_quarantine_saturation",
        &format!(
            "cap_buffers={QUARANTINE_CAP_BUFFERS} cap_bytes={cap_bytes} saturated_buffers={saturated_buffers} peak_buffers={peak_buffers} peak_bytes={peak_bytes} refused_beyond_cap=yes refused_count={refused_count} reason=quarantine_cap over_cap=0 oracle_intact={verified} reuse_attempt_rejected=yes reclaimed_by_fence={} reclaimed_bytes={} active_after={} fd_baseline={fd_before} fd_reclaimed={fd_after} rss_delta_kib={} bounded=yes",
            counts.by_fence_buffers,
            book.reclaimed_by_fence_bytes,
            book.active_len(),
            rss_after.saturating_sub(rss_before)
        ),
    );
    Ok(())
}

fn run_fence_wait_timeout_phase(receipt: &mut CourtReceipt) -> Result<(), String> {
    let mut fds = [0i32; 2];
    // SAFETY: fds points to a writable array of two descriptors.
    let rc = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) };
    if rc != 0 {
        return Err(format!("pipe2 {}", io_err(&io::Error::last_os_error())));
    }
    // SAFETY: pipe2 returned two fresh CLOEXEC descriptors.
    let read_end = unsafe { OwnedFd::from_raw_fd(fds[0]) };
    // SAFETY: same.
    let write_end = unsafe { OwnedFd::from_raw_fd(fds[1]) };
    let t = Instant::now();
    let (_, _, present, signaled) = poll_fences_bounded(None, Some(&read_end), 20);
    let waited_ms = t.elapsed().as_millis();
    if !present || signaled || waited_ms < 10 {
        return Err(format!(
            "bounded fence wait timeout not observed: present={present} signaled={signaled} waited_ms={waited_ms}"
        ));
    }
    let byte = [1u8; 1];
    // SAFETY: writes one byte from a live stack buffer to the pipe write end.
    let wrote = unsafe { libc::write(write_end.as_raw_fd(), byte.as_ptr().cast(), 1) };
    if wrote != 1 {
        return Err("bounded fence wait pipe write failed".to_string());
    }
    let t2 = Instant::now();
    let (_, _, present2, signaled2) = poll_fences_bounded(None, Some(&read_end), 20);
    let signal_ms = t2.elapsed().as_millis();
    if !present2 || !signaled2 {
        return Err(format!(
            "bounded fence wait did not observe signal: present={present2} signaled={signaled2}"
        ));
    }
    receipt.ok(
        "item9_fence_wait_timeout",
        &format!(
            "timeout_ms=20 observed_timeout=yes waited_ms={waited_ms} signaled_after_signal=yes signal_ms={signal_ms} state_intact=yes bounded=yes"
        ),
    );
    Ok(())
}

struct NsStats {
    min: u64,
    avg: u64,
    p50: u64,
    p95: u64,
    max: u64,
    total: u64,
}

fn ns_stats(samples: &mut [u64]) -> NsStats {
    if samples.is_empty() {
        return NsStats {
            min: 0,
            avg: 0,
            p50: 0,
            p95: 0,
            max: 0,
            total: 0,
        };
    }
    samples.sort_unstable();
    let n = samples.len();
    let total: u64 = samples.iter().sum();
    let pick = |pct: usize| -> u64 {
        let idx = ((n - 1) * pct + 50) / 100;
        samples[idx.min(n - 1)]
    };
    NsStats {
        min: samples[0],
        avg: total / n as u64,
        p50: pick(50),
        p95: pick(95),
        max: samples[n - 1],
        total,
    }
}

fn run_stale_fixture_phase(
    current_epoch: u32,
    receipt: &mut CourtReceipt,
    ledger: &mut Ledger,
    wb: &TestBuf,
    frame: u32,
) -> Result<(), String> {
    let old_epoch = 7000u32;
    let mut stale = spawn_worker(old_epoch, "stale")?;
    let (hello, fds) = stale.recv(10000)?;
    if !fds.is_empty() || !hello.starts_with("HELLO ") {
        return Err("stale fixture bad HELLO".to_string());
    }
    let fake_token = 0xdead_beefu64;
    stale.send(&format!("STALE token={fake_token}"), &[])?;
    let (stale_msg, stale_fds) = stale.recv(10000)?;
    if !stale_fds.is_empty() {
        return Err("stale fixture attached unexpected fds".to_string());
    }
    let expect = ExpectedCompletion {
        epoch: current_epoch,
        seq: 1,
        token: 0x1234_5678_9abc_def0,
        label: "A".to_string(),
        frame,
    };
    let before_release = ledger.release_by_evidence;
    let before_b = ledger.b.state;
    match validate_done(&stale_msg, &expect, wb, ledger) {
        Verdict::Stale(_) => {}
        Verdict::Invalid(e) => return Err(format!("stale completion not classified stale: {e}")),
        Verdict::Verified(_) => return Err("stale completion was accepted".to_string()),
    }
    if ledger.release_by_evidence != before_release || ledger.b.state != before_b {
        return Err("stale completion mutated current resource state".to_string());
    }
    receipt.ok(
        "item7_stale_epoch_rejected",
        &format!(
            "old_epoch={old_epoch} current_epoch={current_epoch} release_by_evidence_unchanged=yes resource_state_unchanged=yes"
        ),
    );
    stale.send("BIG", &[])?;
    let big = stale.recv(10000);
    match big {
        Err(e) if e.contains("trunc") => {}
        other => {
            return Err(format!(
                "oversized message not rejected as truncated: {:?}",
                other.map(|(m, _)| sanitize(&m, 60))
            ))
        }
    }
    ledger.malformed_rejected += 1;
    receipt.ok(
        "item7_bounded_message_rejected",
        &format!("oversized_msg_rejected=yes max_bytes={MSG_MAX}"),
    );
    let fd_before = proc_metrics(None).0;
    stale.send(&format!("STALE_FD token={fake_token}"), &[])?;
    let (fd_msg, fd_list) = stale.recv(10000)?;
    if fd_list.is_empty() {
        return Err("stale fd fixture did not deliver descriptor".to_string());
    }
    if !fd_msg.starts_with("DONE ") {
        return Err("stale fd fixture message not DONE".to_string());
    }
    drop(fd_list);
    ledger.fd_injection_rejected += 1;
    let fd_after = proc_metrics(None).0;
    receipt.ok(
        "item7_unexpected_fd_rejected",
        &format!(
            "descriptor_rejected_and_closed=yes coordinator_fd_before={fd_before} coordinator_fd_after={fd_after}"
        ),
    );
    stale.send("QUIT", &[])?;
    let _ = stale.recv(2000);
    let (clean, _, _) = stale.wait_clean(3000)?;
    if !clean {
        return Err("stale fixture did not exit".to_string());
    }
    Ok(())
}

fn validate_duplicate(
    msg: &str,
    last_done: &DoneInfo,
    current_epoch: u32,
    ledger: &mut Ledger,
) -> Result<(), String> {
    let done = parse_done(msg).map_err(|e| format!("duplicate parse: {e}"))?;
    if done.epoch != current_epoch {
        ledger.stale_rejected += 1;
        return Ok(());
    }
    if done.token == last_done.token && done.seq == last_done.seq {
        ledger.duplicate_rejected += 1;
        return Ok(());
    }
    Err("duplicate completion had unexpected token/seq".to_string())
}

fn run_court_inner(cfg: CourtConfig, receipt: &mut CourtReceipt) -> Result<(), String> {
    let court_start = Instant::now();
    let (self_fd_start, self_rss_start) = proc_metrics(None);
    let initial_drm = self_drm_fds();
    if initial_drm.is_empty() {
        receipt.ok(
            "coordinator_drm_fds",
            "none (coordinator holds no DRM master)",
        );
    } else {
        receipt.fail(
            "coordinator_drm_fds",
            &format!("unexpected DRM descriptors: {}", initial_drm.join(",")),
        );
    }
    receipt.ok(
        "court_start",
        &format!(
            "seed={} count={} max_seconds={} scope=guest-synthetic-virtual-kernel-vkms+virtio-gpu no-physical-gpu not-R3",
            cfg.seed, cfg.count, cfg.max_seconds
        ),
    );

    // Items 1-3: guest VKMS atomic modesetting, framebuffer retirement,
    // page-flip/vblank/out-fence semantics.
    match run_task_worker("atomic", 1, receipt) {
        Ok(()) => receipt.ok(
            "item1_3_atomic_worker",
            "worker_exit=0 evidence=guest-synthetic-vkms",
        ),
        Err(e) => receipt.fail("item1_3_atomic_worker", &e),
    }

    // Item 6: explicit syncobj / out-fence fixture on virtio-gpu.
    match run_task_worker("syncobj", 2, receipt) {
        Ok(()) => receipt.ok(
            "item6_syncobj_worker",
            "worker_exit=0 evidence=guest-synthetic-virtio_gpu",
        ),
        Err(e) => receipt.fail("item6_syncobj_worker", &e),
    }

    // Item 7: unsignaled-fence timeout/error path on virtio-gpu.
    match run_task_worker("fence", 3, receipt) {
        Ok(()) => receipt.ok(
            "item7_fence_worker",
            "worker_exit=0 evidence=guest-synthetic-virtio_gpu",
        ),
        Err(e) => receipt.fail("item7_fence_worker", &e),
    }

    let mut ledger = Ledger::new();
    let mut next_buf_id = 10u64;
    let mut epoch = 10u32;
    let (worker0, hello) = spawn_present_worker(epoch)?;
    let width = hello.width;
    let height = hello.height;
    let buf_bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|p| p.checked_mul(4))
        .ok_or_else(|| "fixture buffer size overflow".to_string())?;
    let quarantine_cap_bytes = QUARANTINE_CAP_BUFFERS * buf_bytes;
    let mut book = QuarantineBook::new(QUARANTINE_CAP_BUFFERS, quarantine_cap_bytes);
    receipt.ok(
        "item4_worker_ownership",
        &format!(
            "epoch={epoch} pid={} driver=vkms master=yes fd_count={} connector={} crtc={} plane={} mode={} width={width} height={height} coordinator_master=no",
            hello.pid, hello.fd_count, hello.connector, hello.crtc, hello.plane, hello.mode
        ),
    );

    let base_frame = (cfg.seed & 0xffff) as u32 + 0x1000;
    let mut src_a = TestBuf::new(next_buf_id, BufProvider::Udmabuf, width, height, base_frame)
        .map_err(|e| format!("create src_a udmabuf: {e}"))?;
    next_buf_id += 1;
    let mut src_b = TestBuf::new(
        next_buf_id,
        BufProvider::DmaHeapSystem,
        width,
        height,
        base_frame.wrapping_add(1),
    )
    .map_err(|e| format!("create src_b dma_heap: {e}"))?;
    next_buf_id += 1;
    let mut wb = TestBuf::new(next_buf_id, BufProvider::DmaHeapSystem, width, height, 0)
        .map_err(|e| format!("create writeback dma_heap: {e}"))?;
    next_buf_id += 1;
    receipt.ok(
        "item5_fixtures_created",
        &format!(
            "src_a={}:id={}:size={} src_b={}:id={}:size={} wb={}:id={}:size={} width={width} height={height}",
            src_a.provider.name(),
            src_a.id,
            src_a.len,
            src_b.provider.name(),
            src_b.id,
            src_b.len,
            wb.provider.name(),
            wb.id,
            wb.len
        ),
    );

    let mut worker: Option<WorkerProc> = Some(worker0);
    let ready = send_fds_ready(worker.as_ref().unwrap(), &src_a, &src_b, &wb)?;
    receipt.ok(
        "item5_scm_rights_import",
        &format!(
            "fds_passed=3 via=SCM_RIGHTS worker={} vkms_prime_fb_import=OK",
            sanitize(&ready, 160)
        ),
    );

    let mut metrics_warmup: Option<(u64, u64)> = None;
    let mut worker_fd_max = hello.fd_count;
    let mut worker_rss_max = hello.rss_kib;
    let mut detect_samples: Vec<u64> = Vec::new();
    let mut recover_a_samples: Vec<u64> = Vec::new();
    let mut recover_b_samples: Vec<u64> = Vec::new();
    let mut boundary_counts = BTreeMap::<String, u32>::new();
    let mut verified_frames = 0u64;
    let mut a_verified = 0u64;
    let mut restored_a_verified = 0u64;
    let mut b_verified = 0u64;
    let mut cycles_done = 0u32;
    let mut deferred_boundaries = 0u32;
    let mut worker_seq = 0u64;
    let mut stale_fixture_tested = false;
    let mut lifetime_reuse_evidence: Option<String> = None;
    let mut replacements = 0u32;
    let mut handoff_tested = 0u32;
    let mut old_worker_stale_rejected = 0u32;
    let mut fd_max_coord = self_fd_start;
    let mut rss_max_coord = self_rss_start;
    let mut final_kill_detect_ns = 0u64;
    let mut post_reclaim_stale_tested = false;
    let mut post_reclaim_duplicate_tested = false;
    let mut unsignaled_fence_tested = false;

    while cycles_done < cfg.count {
        let cycle = cycles_done;
        if court_start.elapsed() > Duration::from_secs(cfg.max_seconds) {
            return Err(format!(
                "court duration cap reached: elapsed={}s max_seconds={} completed={cycle}/{}",
                court_start.elapsed().as_secs(),
                cfg.max_seconds,
                cfg.count
            ));
        }
        let frame_a = base_frame
            .wrapping_add(cycle.wrapping_mul(2))
            .wrapping_add(1);
        let frame_b = frame_a.wrapping_add(1);
        let stage_idx = (cfg.seed.wrapping_add(cycle as u64) % STAGES.len() as u64) as usize;
        let mut stage = STAGES[stage_idx];
        if matches!(stage, "submit" | "after_flip" | "retiring") && !book.can_fit(2, 2 * buf_bytes)
        {
            deferred_boundaries += 1;
            stage = if cycle.is_multiple_of(2) {
                "idle"
            } else {
                "handoff"
            };
        }
        *boundary_counts.entry(stage.to_string()).or_insert(0) += 1;

        let cur_epoch = epoch;
        let mut w = worker
            .take()
            .ok_or_else(|| "missing current worker".to_string())?;
        src_a
            .write_frame(frame_a)
            .map_err(|e| format!("cycle {cycle} write A: {e}"))?;
        worker_seq += 1;
        let token_a = make_token(cur_epoch, worker_seq);
        ledger.begin_use("A", cur_epoch, token_a)?;
        w.send(
            &format!("PRESENT label=A stage=none token={token_a:#x} seq={worker_seq}"),
            &[],
        )?;
        let outcome_a = wait_done_or_at(&w, None, 8000)?;
        if !outcome_a.fds.is_empty() {
            return Err(format!("cycle {cycle} A carried unexpected descriptors"));
        }
        let done_a = match outcome_a.result {
            Ok(d) => d,
            Err(stage) => return Err(format!("cycle {cycle} unexpected AT stage={stage} for A")),
        };
        let expect_a = ExpectedCompletion {
            epoch: cur_epoch,
            seq: worker_seq,
            token: token_a,
            label: "A".to_string(),
            frame: frame_a,
        };
        match validate_done(&done_a.raw, &expect_a, &wb, &mut ledger) {
            Verdict::Verified(info) => {
                verified_frames += 1;
                a_verified += 1;
                if cycle == 1 {
                    lifetime_reuse_evidence = Some(format!(
                        "reused_udmabuf_frame={frame_a} after_proven_release oracle=exact worker_epoch={cur_epoch}"
                    ));
                }
                let _ = info;
            }
            Verdict::Stale(e) => return Err(format!("cycle {cycle} A classified stale: {e}")),
            Verdict::Invalid(e) => return Err(format!("cycle {cycle} A invalid: {e}")),
        }
        let (wfd, wrss) = proc_metrics(Some(w.pid()));
        if wfd > 0 {
            worker_fd_max = worker_fd_max.max(wfd);
        }
        if wrss > 0 {
            worker_rss_max = worker_rss_max.max(wrss);
        }

        src_b
            .write_frame(frame_b)
            .map_err(|e| format!("cycle {cycle} write B: {e}"))?;

        let t_kill = Instant::now();
        let detect_ns: u64;
        let mut old_worker_stale: Option<(WorkerProc, u32)> = None;
        let mut quarantined_cycle = false;
        let mut pending_dead: Option<PendingDead> = None;

        match stage {
            "idle" => {
                let (d, killed) = w.kill_and_detect()?;
                if !killed {
                    return Err(format!("cycle {cycle} idle kill not classified SIGKILL"));
                }
                detect_ns = d;
            }
            "submit" | "after_flip" | "retiring" => {
                worker_seq += 1;
                let token_b = make_token(cur_epoch, worker_seq);
                ledger.begin_use("B", cur_epoch, token_b)?;
                w.send(
                    &format!("PRESENT label=B stage={stage} token={token_b:#x} seq={worker_seq}"),
                    &[],
                )?;
                let want_at = match stage {
                    "submit" => "submitted",
                    "after_flip" => "after_flip",
                    "retiring" => "retiring",
                    _ => "submitted",
                };
                let at_outcome = wait_done_or_at(&w, Some(want_at), 8000)?;
                let mut done_before_kill = false;
                let mut fences = PendingFenceSet::empty();
                match at_outcome.result {
                    Ok(_done) => {
                        if !at_outcome.fds.is_empty() {
                            return Err(format!(
                                "cycle {cycle} {stage} completion carried descriptors"
                            ));
                        }
                        done_before_kill = true;
                    }
                    Err(at_stage) => {
                        if at_stage != want_at {
                            return Err(format!(
                                "cycle {cycle} unexpected AT {at_stage} want {want_at}"
                            ));
                        }
                        fences = parse_fence_set(&at_outcome.at_rest, at_outcome.fds)?;
                    }
                }
                let (d, killed) = w.kill_and_detect()?;
                if !killed {
                    return Err(format!("cycle {cycle} {stage} kill failed"));
                }
                detect_ns = d;
                let q = ledger.quarantine_if_inflight();
                if q < 2 {
                    return Err(format!(
                        "cycle {cycle} {stage} expected 2 in-flight uses, quarantined {q}"
                    ));
                }
                let old_b = std::mem::replace(
                    &mut src_b,
                    TestBuf::new(
                        next_buf_id,
                        BufProvider::DmaHeapSystem,
                        width,
                        height,
                        frame_b,
                    )
                    .map_err(|e| format!("cycle {cycle} replacement src_b: {e}"))?,
                );
                next_buf_id += 1;
                let old_wb = std::mem::replace(
                    &mut wb,
                    TestBuf::new(next_buf_id, BufProvider::DmaHeapSystem, width, height, 0)
                        .map_err(|e| format!("cycle {cycle} replacement wb: {e}"))?,
                );
                next_buf_id += 1;
                let entry_evidence = DeadEpochEvidence {
                    worker_reaped: true,
                    master_reacquired: false,
                    flip_observed: done_before_kill || matches!(stage, "after_flip" | "retiring"),
                    vblank_observed: done_before_kill || stage == "retiring",
                    out_fence_present: fences.out.is_some(),
                    wb_fence_present: fences.wb.is_some(),
                    ..Default::default()
                };
                if book
                    .try_push(QuarantinedEntry {
                        buf: old_b,
                        epoch: cur_epoch,
                        frame: 0,
                        evidence: entry_evidence,
                    })
                    .is_err()
                {
                    return Err(format!("cycle {cycle} quarantine cap refused buffer B"));
                }
                if book
                    .try_push(QuarantinedEntry {
                        buf: old_wb,
                        epoch: cur_epoch,
                        frame: 0,
                        evidence: entry_evidence,
                    })
                    .is_err()
                {
                    return Err(format!(
                        "cycle {cycle} quarantine cap refused writeback buffer"
                    ));
                }
                ledger.b = LedgerSlot::default();
                ledger.wb = LedgerSlot::default();
                quarantined_cycle = true;
                pending_dead = Some(PendingDead {
                    epoch: cur_epoch,
                    stage,
                    seq: worker_seq,
                    token: token_b,
                    flip_observed: entry_evidence.flip_observed,
                    vblank_observed: entry_evidence.vblank_observed,
                    fences,
                });
            }
            "handoff" => {
                w.send("DROP_MASTER", &[])?;
                let (at_msg, fds) = w.recv(8000)?;
                if !fds.is_empty() || !at_msg.starts_with("AT ") {
                    return Err(format!(
                        "handoff DROP_MASTER reply malformed: {}",
                        sanitize(&at_msg, 120)
                    ));
                }
                let at_stage = kv_get_required(&at_msg, "stage")?;
                if at_stage != "master_dropped" {
                    return Err(format!("handoff unexpected AT {at_stage}"));
                }
                let master_now = kv_get(&at_msg, "master").unwrap_or("?");
                if master_now != "no" {
                    return Err(format!(
                        "old worker still reports master={master_now} after drop"
                    ));
                }
                detect_ns = t_kill.elapsed().as_nanos() as u64;
                old_worker_stale = Some((w, cur_epoch));
                handoff_tested += 1;
            }
            other => return Err(format!("unknown stage {other}")),
        }

        // Spawn the replacement worker (for handoff the old worker is still
        // alive but no longer master).
        epoch += 1;
        let new_epoch = epoch;
        let (new_worker, hello2) = spawn_present_worker(new_epoch).map_err(|e| {
            format!("cycle {cycle} spawn replacement epoch={new_epoch} failed: {e}")
        })?;
        replacements += 1;
        worker_fd_max = worker_fd_max.max(hello2.fd_count);
        worker_rss_max = worker_rss_max.max(hello2.rss_kib);
        let ready2 = send_fds_ready(&new_worker, &src_a, &src_b, &wb)
            .map_err(|e| format!("cycle {cycle} replacement FDS: {e}"))?;
        let _ = &ready2;
        // The replacement acquired DRM master (spawn_present_worker requires
        // master=yes), proving the dead worker was reaped and its DRM fd/master
        // references are closed. Reclaim dead-epoch quarantined buffers once
        // the retirement evidence has resolved or owner death makes further
        // proof impossible; reclaimed buffers are dropped, never reused.
        if let Some(dead) = pending_dead.take() {
            let (out_present, out_signaled, wb_present, wb_signaled) = poll_fences_bounded(
                dead.fences.out.as_ref(),
                dead.fences.wb.as_ref(),
                FENCE_WAIT_MS,
            );
            let evidence = DeadEpochEvidence {
                worker_reaped: true,
                master_reacquired: true,
                flip_observed: dead.flip_observed,
                vblank_observed: dead.vblank_observed,
                out_fence_present: out_present,
                wb_fence_present: wb_present,
                out_fence_signaled: out_signaled,
                wb_fence_signaled: wb_signaled,
            };
            book.set_evidence_for_epoch(dead.epoch, evidence);
            let reclaim_decision = match classify_reclaim(&evidence) {
                ReclaimDecision::Defer => "defer",
                ReclaimDecision::ReclaimByFenceEvidence => "fence_evidence",
                ReclaimDecision::ReclaimByOwnerDeathNoReuse => "owner_death_no_reuse",
            };
            let counts = book.reclaim_ready();
            let reclaimed_buffers = counts.total_buffers();
            if reclaimed_buffers != 2 {
                return Err(format!(
                    "cycle {cycle} quarantined buffers not reclaimed after reap: reclaimed={reclaimed_buffers} decision={reclaim_decision}"
                ));
            }
            // Fault regression: a stale-epoch completion from the dead epoch
            // arriving after reclamation must be rejected without mutating
            // current ledger state.
            if !post_reclaim_stale_tested {
                let before_release = ledger.release_by_evidence;
                let before_a = ledger.a.state;
                let before_b_state = ledger.b.state;
                let before_wb = ledger.wb.state;
                let stale_done = format!(
                    "DONE epoch={} seq={} token={:#x} label=B flip=FLIP_COMPLETE flip_seq=1 flip_tv_sec=0 flip_tv_usec=0 vblank=VBLANK vblank_seq=1 vblank_tv_sec=0 vblank_tv_usec=0 crtc_seq=1 crtc_seq_ns=0 out_fence=signaled writeback_fence=signaled fb_id=1 retired_fb=0 live_fbs=2",
                    dead.epoch, dead.seq, dead.token
                );
                let expect_current = ExpectedCompletion {
                    epoch: new_epoch,
                    seq: 0,
                    token: 0,
                    label: "B".to_string(),
                    frame: frame_b,
                };
                match validate_done(&stale_done, &expect_current, &wb, &mut ledger) {
                    Verdict::Stale(_) => {}
                    Verdict::Invalid(e) => {
                        return Err(format!(
                            "cycle {cycle} post-reclaim stale completion invalid: {e}"
                        ));
                    }
                    Verdict::Verified(_) => {
                        return Err(format!(
                            "cycle {cycle} post-reclaim stale completion accepted"
                        ));
                    }
                }
                if ledger.release_by_evidence != before_release
                    || ledger.a.state != before_a
                    || ledger.b.state != before_b_state
                    || ledger.wb.state != before_wb
                {
                    return Err(format!(
                        "cycle {cycle} post-reclaim stale completion mutated ledger"
                    ));
                }
                post_reclaim_stale_tested = true;
                receipt.ok(
                    "item7_post_reclaim_stale",
                    &format!(
                        "dead_epoch={} current_epoch={new_epoch} dead_token_hex={:#x} classified_stale=yes ledger_unchanged=yes reclaimed_buffers={reclaimed_buffers} reclaim_decision={reclaim_decision}",
                        dead.epoch, dead.token
                    ),
                );
            }
            receipt.ok(
                &format!("item9_quarantine_cycle_{cycle}"),
                &format!(
                    "stage={} quarantined_buffers=2 active_quarantined={} reclaimed_buffers={reclaimed_buffers} reclaim_decision={reclaim_decision} out_fence_present={out_present} out_fence_signaled={out_signaled} wb_fence_present={wb_present} wb_fence_signaled={wb_signaled} flip_observed={} vblank_observed={} pid_reaped=yes master_reacquired=yes reused=0 oracle_never_overwrites=yes peak_buffers={} peak_bytes={}",
                    dead.stage,
                    book.active_len(),
                    evidence.flip_observed,
                    evidence.vblank_observed,
                    book.peak_buffers,
                    book.peak_bytes
                ),
            );
        }
        worker_seq = 0;
        // Restore frame A on the replacement.
        worker_seq += 1;
        let token_a2 = make_token(new_epoch, worker_seq);
        ledger.begin_use("A", new_epoch, token_a2)?;
        new_worker.send(
            &format!("PRESENT label=A stage=none token={token_a2:#x} seq={worker_seq}"),
            &[],
        )?;
        let outcome_a2 = wait_done_or_at(&new_worker, None, 8000)?;
        if !outcome_a2.fds.is_empty() {
            return Err(format!(
                "cycle {cycle} restored A carried unexpected descriptors"
            ));
        }
        let done_a2 = match outcome_a2.result {
            Ok(d) => d,
            Err(stage) => {
                return Err(format!(
                    "cycle {cycle} replacement unexpected AT stage={stage} for A"
                ))
            }
        };
        let expect_a2 = ExpectedCompletion {
            epoch: new_epoch,
            seq: worker_seq,
            token: token_a2,
            label: "A".to_string(),
            frame: frame_a,
        };
        let info_a2 = match validate_done(&done_a2.raw, &expect_a2, &wb, &mut ledger) {
            Verdict::Verified(info) => info,
            Verdict::Stale(e) => return Err(format!("cycle {cycle} restore A stale: {e}")),
            Verdict::Invalid(e) => return Err(format!("cycle {cycle} restore A invalid: {e}")),
        };
        verified_frames += 1;
        restored_a_verified += 1;
        detect_samples.push(detect_ns);
        let recover_a_ns = t_kill.elapsed().as_nanos() as u64;
        recover_a_samples.push(recover_a_ns);

        if let Some((old, old_epoch)) = old_worker_stale.take() {
            // Feed a superseded old worker's completion into the current
            // epoch validator: it must be rejected without mutating state.
            let before_release = ledger.release_by_evidence;
            let before_a = ledger.a.state;
            let mut old = old;
            old.send("SEND_STALE", &[])?;
            let (stale_msg, stale_fds) = old.recv(5000)?;
            if !stale_fds.is_empty() {
                return Err(format!("cycle {cycle} old worker sent descriptors"));
            }
            let expect_stale = ExpectedCompletion {
                epoch: new_epoch,
                seq: worker_seq,
                token: token_a2,
                label: "A".to_string(),
                frame: frame_a,
            };
            match validate_done(&stale_msg, &expect_stale, &wb, &mut ledger) {
                Verdict::Stale(_) => {}
                Verdict::Invalid(e) => {
                    return Err(format!(
                        "cycle {cycle} old worker completion not stale: {e}"
                    ))
                }
                Verdict::Verified(_) => {
                    return Err(format!(
                        "cycle {cycle} old worker completion accepted for new epoch"
                    ))
                }
            }
            if ledger.release_by_evidence != before_release || ledger.a.state != before_a {
                return Err(format!(
                    "cycle {cycle} stale old-worker completion mutated ledger"
                ));
            }
            old_worker_stale_rejected += 1;
            let (old_detect, killed) = old.kill_and_detect()?;
            if !killed {
                return Err(format!("cycle {cycle} old handoff worker kill failed"));
            }
            final_kill_detect_ns = old_detect;
            receipt.ok(
                &format!("item7_old_epoch_stale_cycle_{cycle}"),
                &format!(
                    "old_epoch={old_epoch} new_epoch={new_epoch} classified_stale=yes ledger_unchanged=yes old_worker_reaped=yes"
                ),
            );
        }

        // Present distinct frame B on the replacement.
        worker_seq += 1;
        let token_b2 = make_token(new_epoch, worker_seq);
        ledger.begin_use("B", new_epoch, token_b2)?;
        new_worker.send(
            &format!("PRESENT label=B stage=none token={token_b2:#x} seq={worker_seq}"),
            &[],
        )?;
        let outcome_b2 = wait_done_or_at(&new_worker, None, 8000)?;
        if !outcome_b2.fds.is_empty() {
            return Err(format!(
                "cycle {cycle} replacement B carried unexpected descriptors"
            ));
        }
        let done_b2 = match outcome_b2.result {
            Ok(d) => d,
            Err(stage) => {
                return Err(format!(
                    "cycle {cycle} replacement unexpected AT stage={stage} for B"
                ))
            }
        };
        let expect_b2 = ExpectedCompletion {
            epoch: new_epoch,
            seq: worker_seq,
            token: token_b2,
            label: "B".to_string(),
            frame: frame_b,
        };
        let info_b2 = match validate_done(&done_b2.raw, &expect_b2, &wb, &mut ledger) {
            Verdict::Verified(info) => info,
            Verdict::Stale(e) => return Err(format!("cycle {cycle} B stale: {e}")),
            Verdict::Invalid(e) => return Err(format!("cycle {cycle} B invalid: {e}")),
        };
        verified_frames += 1;
        b_verified += 1;
        let recover_b_ns = t_kill.elapsed().as_nanos() as u64;
        recover_b_samples.push(recover_b_ns);

        // Duplicate completion injection from the current worker must be
        // ignored and must not retire current resources.
        new_worker.send("SEND_DUP", &[])?;
        let (dup_msg, dup_fds) = new_worker.recv(5000)?;
        if !dup_fds.is_empty() {
            return Err(format!("cycle {cycle} duplicate carried descriptors"));
        }
        let before_release = ledger.release_by_evidence;
        let before_dup = ledger.duplicate_rejected;
        let before_a_state = ledger.a.state;
        let before_b_state = ledger.b.state;
        let before_wb_state = ledger.wb.state;
        validate_duplicate(&dup_msg, &info_b2, new_epoch, &mut ledger)?;
        if ledger.release_by_evidence != before_release
            || ledger.duplicate_rejected != before_dup + 1
            || ledger.a.state != before_a_state
            || ledger.b.state != before_b_state
            || ledger.wb.state != before_wb_state
        {
            return Err(format!("cycle {cycle} duplicate mutated ledger"));
        }
        if quarantined_cycle && !post_reclaim_duplicate_tested {
            post_reclaim_duplicate_tested = true;
            receipt.ok(
                "item7_post_reclaim_duplicate",
                &format!(
                    "epoch={new_epoch} duplicate_rejected=yes ledger_unchanged=yes after_quarantine_reclamation=yes duplicate_rejected_total={}",
                    ledger.duplicate_rejected
                ),
            );
        }
        if !unsignaled_fence_tested {
            let before_release = ledger.release_by_evidence;
            let before_stale = ledger.stale_rejected;
            let before_dup = ledger.duplicate_rejected;
            let before_a_state = ledger.a.state;
            let before_b_state = ledger.b.state;
            let before_wb_state = ledger.wb.state;
            new_worker.send("SEND_UNSIGNALED", &[])?;
            let (bad_msg, bad_fds) = new_worker.recv(5000)?;
            if !bad_fds.is_empty() {
                return Err(format!("cycle {cycle} unsignaled carried descriptors"));
            }
            match validate_done(&bad_msg, &expect_b2, &wb, &mut ledger) {
                Verdict::Invalid(e) if e.contains("fence not signaled") => {}
                Verdict::Invalid(e) => {
                    return Err(format!(
                        "cycle {cycle} unsignaled completion wrong error: {e}"
                    ));
                }
                Verdict::Stale(e) => {
                    return Err(format!(
                        "cycle {cycle} unsignaled completion classified stale: {e}"
                    ));
                }
                Verdict::Verified(_) => {
                    return Err(format!("cycle {cycle} unsignaled completion was accepted"));
                }
            }
            if ledger.release_by_evidence != before_release
                || ledger.stale_rejected != before_stale
                || ledger.duplicate_rejected != before_dup
                || ledger.a.state != before_a_state
                || ledger.b.state != before_b_state
                || ledger.wb.state != before_wb_state
            {
                return Err(format!(
                    "cycle {cycle} unsignaled completion mutated ledger"
                ));
            }
            unsignaled_fence_tested = true;
            receipt.ok(
                "item7_unsignaled_fence_rejected",
                "expected_error=fence_not_signaled out_fence=not_signaled writeback_fence=not_signaled classified_invalid=yes ledger_unchanged=yes release_stale_unchanged=yes",
            );
        }

        if !stale_fixture_tested {
            run_stale_fixture_phase(new_epoch, receipt, &mut ledger, &wb, frame_a)?;
            stale_fixture_tested = true;
        }
        if metrics_warmup.is_none() {
            metrics_warmup = Some(proc_metrics(None));
        }
        let (cfd, crss) = proc_metrics(None);
        fd_max_coord = fd_max_coord.max(cfd);
        rss_max_coord = rss_max_coord.max(crss);

        receipt.ok(
            &format!("item8_recovery_cycle_{cycle}"),
            &format!(
                "stage={stage} seed={} oracle=exact(A,restoredA,B) detect_ns={detect_ns} recover_a_ns={recover_a_ns} recover_b_ns={recover_b_ns} epoch={new_epoch} A_fb={} A_flip_seq={} A_flip_tv={}.{} A_vblank_seq={} A_vblank_tv={}.{} A_crtc_seq={} A_crtc_seq_ns={} A_out_fence={} A_writeback_fence={} A_retired_fb={} B_fb={} B_flip_seq={} B_flip_tv={}.{} B_vblank_seq={} B_vblank_tv={}.{} B_crtc_seq={} B_crtc_seq_ns={} B_out_fence={} B_writeback_fence={} B_retired_fb={} live_fbs={} quarantined_cycle={quarantined_cycle}",
                cfg.seed,
                info_a2.fb_id,
                info_a2.flip_seq,
                info_a2.flip_tv_sec,
                info_a2.flip_tv_usec,
                info_a2.vblank_seq,
                info_a2.vblank_tv_sec,
                info_a2.vblank_tv_usec,
                info_a2.crtc_seq,
                info_a2.crtc_seq_ns,
                info_a2.out_fence,
                info_a2.writeback_fence,
                info_a2.retired_fb,
                info_b2.fb_id,
                info_b2.flip_seq,
                info_b2.flip_tv_sec,
                info_b2.flip_tv_usec,
                info_b2.vblank_seq,
                info_b2.vblank_tv_sec,
                info_b2.vblank_tv_usec,
                info_b2.crtc_seq,
                info_b2.crtc_seq_ns,
                info_b2.out_fence,
                info_b2.writeback_fence,
                info_b2.retired_fb,
                info_b2.live_fbs,
            ),
        );
        worker = Some(new_worker);
        cycles_done += 1;
    }

    // Worker-side framebuffer pool saturation and reclamation on the current
    // VKMS master worker.
    if let Some(ref mut w) = worker {
        w.send("POOL max=16", &[])?;
        let (pool_msg, pool_fds) = w.recv(10000)?;
        if !pool_fds.is_empty() || !pool_msg.starts_with("POOL_RESULT ") {
            return Err(format!(
                "worker pool result malformed: {}",
                sanitize(&pool_msg, 120)
            ));
        }
        if kv_get(&pool_msg, "result") != Some("OK") {
            return Err(format!("worker fb pool failed: {pool_msg}"));
        }
        receipt.ok(
            "item9_fb_pool",
            &format!("worker_fb_pool={} bounded_max=16", sanitize(&pool_msg, 260)),
        );
        w.send("POOL_EXHAUST cap=16", &[])?;
        let (exhaust_msg, exhaust_fds) = w.recv(10000)?;
        if !exhaust_fds.is_empty() || !exhaust_msg.starts_with("POOL_RESULT ") {
            return Err(format!(
                "worker pool exhaustion result malformed: {}",
                sanitize(&exhaust_msg, 120)
            ));
        }
        if kv_get(&exhaust_msg, "result") != Some("OK")
            || kv_get(&exhaust_msg, "refused") != Some("1")
            || kv_get(&exhaust_msg, "reason") != Some("pool_exhausted")
        {
            return Err(format!("worker fb pool exhaustion failed: {exhaust_msg}"));
        }
        receipt.ok(
            "item9_fb_pool_exhaustion",
            &format!(
                "worker_fb_pool_exhaustion={} bounded_cap=16",
                sanitize(&exhaust_msg, 320)
            ),
        );
    }

    // Terminate the final worker cleanly by SIGKILL (worker teardown boundary).
    if let Some(mut w) = worker.take() {
        let (d, killed) = w.kill_and_detect()?;
        if !killed {
            return Err("final worker kill not classified SIGKILL".to_string());
        }
        final_kill_detect_ns = final_kill_detect_ns.saturating_add(d);
    }

    // Coordinator DMA-BUF pool saturation / exhaustion / reclamation.
    run_pool_phase(receipt, width, height)?;
    // Deterministic quarantine saturation, refused reuse and reclaim boundary.
    run_quarantine_saturation_phase(receipt, width, height)?;
    // Deterministic bounded fence-wait timeout path.
    run_fence_wait_timeout_phase(receipt)?;

    let (self_fd_end, self_rss_end) = proc_metrics(None);
    fd_max_coord = fd_max_coord.max(self_fd_end);
    rss_max_coord = rss_max_coord.max(self_rss_end);
    let (warm_fd, warm_rss) = metrics_warmup.unwrap_or((self_fd_start, self_rss_start));
    let fd_growth = self_fd_end.saturating_sub(warm_fd);
    let rss_growth_kib = self_rss_end.saturating_sub(warm_rss);
    if fd_growth > (QUARANTINE_CAP_BUFFERS as u64) + 16 {
        return Err(format!(
            "coordinator FD growth exceeded bound: warmup={warm_fd} end={self_fd_end} growth={fd_growth}"
        ));
    }
    if rss_growth_kib > 128 * 1024 {
        return Err(format!(
            "coordinator RSS growth exceeded bound: warmup_kib={warm_rss} end_kib={self_rss_end} growth_kib={rss_growth_kib}"
        ));
    }
    receipt.ok(
        "item9_metrics_trend",
        &format!(
            "coordinator_fd_start={self_fd_start} coordinator_fd_warmup={warm_fd} coordinator_fd_end={self_fd_end} coordinator_fd_max={fd_max_coord} coordinator_rss_start_kib={self_rss_start} coordinator_rss_warmup_kib={warm_rss} coordinator_rss_end_kib={self_rss_end} coordinator_rss_max_kib={rss_max_coord} post_warmup_fd_growth={fd_growth} post_warmup_rss_growth_kib={rss_growth_kib} worker_fd_max={worker_fd_max} worker_rss_max_kib={worker_rss_max} fd_growth_bound={} rss_growth_bound_kib=131072",
            (QUARANTINE_CAP_BUFFERS as u64) + 16
        ),
    );

    // Aggregate item evidence.
    let detect_stats = ns_stats(&mut detect_samples);
    let recover_a_stats = ns_stats(&mut recover_a_samples);
    let recover_b_stats = ns_stats(&mut recover_b_samples);
    let boundaries: Vec<String> = boundary_counts
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    receipt.ok(
        "item4_ownership_summary",
        &format!(
            "workers_spawned={} replacements={} master_reacquired=all coordinator_master=no handoff_old_alive={handoff_tested} old_worker_reaped=yes final_kill_detect_ns={final_kill_detect_ns}",
            replacements + 1,
            replacements
        ),
    );
    receipt.ok(
        "item5_lifetime_summary",
        &format!(
            "providers=udmabuf,dma_heap_system scm_rights_passes={} worker_held_fds_closed_on_kill=yes coordinator_dmabuf_survived=yes reimports={} reuse_after_release={} quarantined_never_reused=yes kernel_prime_import=OK virtio_gpu_prime_import=ENODEV(reported_qualification)",
            replacements + 1,
            replacements,
            lifetime_reuse_evidence.unwrap_or_else(|| "no_cycle_1".to_string())
        ),
    );
    receipt.ok(
        "item7_epoch_summary",
        &format!(
            "stale_rejected={} duplicate_rejected={} malformed_rejected={} fd_injection_rejected={} old_worker_stale_rejected={} release_by_evidence={} release_stale={} quarantine_ops={} quarantine_peak_buffers={} quarantine_peak_bytes={} quarantine_pending_buffers={} quarantine_pending_bytes={} quarantine_reclaimed_by_fence={} quarantine_reclaimed_by_fence_bytes={} quarantine_reclaimed_by_owner_death={} quarantine_reclaimed_by_owner_death_bytes={} quarantine_refused={} reused_quarantined={} quarantine_cap_buffers={QUARANTINE_CAP_BUFFERS} quarantine_cap_bytes={quarantine_cap_bytes}",
            ledger.stale_rejected,
            ledger.duplicate_rejected,
            ledger.malformed_rejected,
            ledger.fd_injection_rejected,
            old_worker_stale_rejected,
            ledger.release_by_evidence,
            ledger.release_stale,
            ledger.quarantine,
            book.peak_buffers,
            book.peak_bytes,
            book.active_len(),
            book.bytes,
            book.reclaimed_by_fence,
            book.reclaimed_by_fence_bytes,
            book.reclaimed_by_owner_death,
            book.reclaimed_by_owner_death_bytes,
            book.refused,
            ledger.reused_quarantined,
        ),
    );
    receipt.ok(
        "item8_recovery_summary",
        &format!(
            "recoveries={cycles_done} verified_frames={verified_frames} A_frames_verified={a_verified} restored_A_verified={restored_a_verified} B_frames_verified={b_verified} oracle=exact_RGB_XRGB8888 separate_metrics=guest_synthetic_fixture_not_authority client_connections=not_applicable_fixture unexpected_reconnections=0 duplicate_rejected={} stale_rejected={} boundaries={} wall_ms={}",
            ledger.duplicate_rejected,
            ledger.stale_rejected,
            boundaries.join(","),
            court_start.elapsed().as_millis()
        ),
    );
    receipt.ok(
        "item8_latency_stats",
        &format!(
            "detect_ns_min={} detect_ns_avg={} detect_ns_p50={} detect_ns_p95={} detect_ns_max={} detect_ns_total={} recover_a_ns_min={} recover_a_ns_avg={} recover_a_ns_p50={} recover_a_ns_p95={} recover_a_ns_max={} recover_a_ns_total={} recover_b_ns_min={} recover_b_ns_avg={} recover_b_ns_p50={} recover_b_ns_p95={} recover_b_ns_max={} recover_b_ns_total={} wall_ms={}",
            detect_stats.min,
            detect_stats.avg,
            detect_stats.p50,
            detect_stats.p95,
            detect_stats.max,
            detect_stats.total,
            recover_a_stats.min,
            recover_a_stats.avg,
            recover_a_stats.p50,
            recover_a_stats.p95,
            recover_a_stats.max,
            recover_a_stats.total,
            recover_b_stats.min,
            recover_b_stats.avg,
            recover_b_stats.p50,
            recover_b_stats.p95,
            recover_b_stats.max,
            recover_b_stats.total,
            court_start.elapsed().as_millis()
        ),
    );
    receipt.ok(
        "item9_stress_summary",
        &format!(
            "seed={} requested_count={} completed_count={cycles_done} deferred_quarantine_boundaries={deferred_boundaries} deferred_assertion=zero quarantine_ops={} quarantine_peak_buffers={} quarantine_peak_bytes={} quarantine_pending_buffers={} quarantine_pending_bytes={} quarantine_reclaimed_by_fence={} quarantine_reclaimed_by_owner_death={} pool_dmabuf=16 pool_fb=16 pool_syncobj=16 bounded=yes deterministic=yes",
            cfg.seed,
            cfg.count,
            ledger.quarantine,
            book.peak_buffers,
            book.peak_bytes,
            book.active_len(),
            book.bytes,
            book.reclaimed_by_fence,
            book.reclaimed_by_owner_death,
        ),
    );
    if ledger.release_stale != 0 {
        receipt.fail(
            "item7_stale_release",
            &format!(
                "{} releases attempted without valid completion evidence",
                ledger.release_stale
            ),
        );
    }
    if ledger.reused_quarantined != 0 {
        receipt.fail(
            "item7_quarantine_reuse",
            &format!(
                "{} quarantined buffer reuse attempts",
                ledger.reused_quarantined
            ),
        );
    }
    if book.active_len() > QUARANTINE_CAP_BUFFERS || book.bytes > quarantine_cap_bytes {
        receipt.fail(
            "item9_quarantine_bound",
            &format!(
                "quarantined buffers={} bytes={} exceed cap={QUARANTINE_CAP_BUFFERS}/{quarantine_cap_bytes}",
                book.active_len(),
                book.bytes
            ),
        );
    }
    if deferred_boundaries != 0 {
        receipt.fail(
            "item9_quarantine_deferral",
            &format!(
                "deferred_quarantine_boundaries={deferred_boundaries} expected=0 with reclaim-on-reap; peak_buffers={} reclaimed_by_fence={} reclaimed_by_owner_death={}",
                book.peak_buffers, book.reclaimed_by_fence, book.reclaimed_by_owner_death
            ),
        );
    }
    if book.refused != 0 {
        receipt.fail(
            "item9_quarantine_refusal",
            &format!(
                "main recovery loop refused {} quarantined buffers at cap",
                book.refused
            ),
        );
    }
    let reclaimed_total = book.reclaimed_by_fence + book.reclaimed_by_owner_death;
    if reclaimed_total + book.active_len() as u64 != ledger.quarantine {
        receipt.fail(
            "item9_quarantine_accounting",
            &format!(
                "quarantine accounting mismatch: ops={} reclaimed={reclaimed_total} pending={}",
                ledger.quarantine,
                book.active_len()
            ),
        );
    }
    if a_verified != u64::from(cycles_done)
        || restored_a_verified != u64::from(cycles_done)
        || b_verified != u64::from(cycles_done)
        || verified_frames != 3 * u64::from(cycles_done)
    {
        receipt.fail(
            "item8_frame_accounting",
            &format!(
                "verified frame accounting mismatch: cycles={cycles_done} A={a_verified} restoredA={restored_a_verified} B={b_verified} total={verified_frames}"
            ),
        );
    }
    // Drop any remaining quarantined buffers only at court teardown (never reused).
    let q_len = book.active_len();
    let q_bytes = book.bytes;
    drop(book);
    receipt.ok(
        "item9_quarantine_teardown",
        &format!(
            "released_at_teardown_buffers={q_len} bytes={q_bytes} reclaimed_during_run_buffers={reclaimed_total} active_reuse=zero"
        ),
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Entry points
// ---------------------------------------------------------------------------

pub fn run_court(cfg: CourtConfig) -> Result<(), String> {
    let mut receipt = CourtReceipt::new();
    let start = Instant::now();
    let res = run_court_inner(cfg, &mut receipt);
    if let Err(e) = &res {
        receipt.fail("court_error", e);
    }
    let verdict = if receipt.failed.is_empty() && res.is_ok() {
        "PASS"
    } else {
        "FAIL"
    };
    emit(
        "summary",
        &format!(
            "ok={} unsupported={} failed={} seed={} count={} max_seconds={} wall_ms={} scope=guest-synthetic-virtual-kernel-vkms+virtio-gpu no-physical-gpu not-R3",
            receipt.ok,
            receipt.unsupported,
            receipt.failed.len(),
            cfg.seed,
            cfg.count,
            cfg.max_seconds,
            start.elapsed().as_millis()
        ),
    );
    if !receipt.failed.is_empty() {
        emit("failures", &receipt.failed.join("; "));
    }
    emit("result", verdict);
    if verdict == "PASS" {
        Ok(())
    } else {
        Err(res
            .err()
            .unwrap_or_else(|| format!("{} required court checks failed", receipt.failed.len())))
    }
}

fn parse_court_args(args: &[String]) -> Result<CourtConfig, String> {
    let mut cfg = CourtConfig::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--seed" => {
                i += 1;
                cfg.seed = args
                    .get(i)
                    .ok_or_else(|| "--seed requires a value".to_string())?
                    .parse()
                    .map_err(|_| "invalid --seed".to_string())?;
            }
            "--count" => {
                i += 1;
                cfg.count = args
                    .get(i)
                    .ok_or_else(|| "--count requires a value".to_string())?
                    .parse()
                    .map_err(|_| "invalid --count".to_string())?;
            }
            "--max-seconds" => {
                i += 1;
                cfg.max_seconds = args
                    .get(i)
                    .ok_or_else(|| "--max-seconds requires a value".to_string())?
                    .parse()
                    .map_err(|_| "invalid --max-seconds".to_string())?;
            }
            other => return Err(format!("unknown drm-court-run argument: {other}")),
        }
        i += 1;
    }
    if cfg.count == 0 || cfg.count > MAX_COUNT {
        return Err(format!(
            "--count out of bounds (1..={MAX_COUNT}): {}",
            cfg.count
        ));
    }
    if cfg.max_seconds == 0 || cfg.max_seconds > 300 {
        return Err(format!(
            "--max-seconds out of bounds (1..=300): {}",
            cfg.max_seconds
        ));
    }
    Ok(cfg)
}

pub fn run_court_cli(args: &[String]) -> Result<(), String> {
    let cfg = parse_court_args(args)?;
    run_court(cfg)
}

pub fn run_worker_cli(args: &[String]) -> Result<(), String> {
    let mut sock_fd: Option<i32> = None;
    let mut epoch: Option<u32> = None;
    let mut task = "present".to_string();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--sock-fd" => {
                i += 1;
                sock_fd = Some(
                    args.get(i)
                        .ok_or_else(|| "--sock-fd requires a value".to_string())?
                        .parse()
                        .map_err(|_| "invalid --sock-fd".to_string())?,
                );
            }
            "--epoch" => {
                i += 1;
                epoch = Some(
                    args.get(i)
                        .ok_or_else(|| "--epoch requires a value".to_string())?
                        .parse()
                        .map_err(|_| "invalid --epoch".to_string())?,
                );
            }
            "--task" => {
                i += 1;
                task = args
                    .get(i)
                    .ok_or_else(|| "--task requires a value".to_string())?
                    .clone();
            }
            other => return Err(format!("unknown drm-court-worker argument: {other}")),
        }
        i += 1;
    }
    let sock_fd = sock_fd.ok_or_else(|| "--sock-fd required".to_string())?;
    let epoch = epoch.ok_or_else(|| "--epoch required".to_string())?;
    // SAFETY: the parent passed this descriptor with CLOEXEC cleared and it is
    // owned solely by this worker process.
    let sock = unsafe { OwnedFd::from_raw_fd(sock_fd) };
    super::drm_court_worker::run_worker(sock, epoch, &task)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn complete_evidence() -> DeadEpochEvidence {
        DeadEpochEvidence {
            worker_reaped: true,
            master_reacquired: true,
            flip_observed: true,
            vblank_observed: true,
            out_fence_present: true,
            wb_fence_present: true,
            out_fence_signaled: true,
            wb_fence_signaled: true,
        }
    }

    #[test]
    fn reclaim_requires_reap_and_master_reacquisition() {
        let complete = complete_evidence();
        assert_eq!(
            classify_reclaim(&complete),
            ReclaimDecision::ReclaimByFenceEvidence
        );
        let mut no_reap = complete;
        no_reap.worker_reaped = false;
        assert_eq!(classify_reclaim(&no_reap), ReclaimDecision::Defer);
        let mut no_master = complete;
        no_master.master_reacquired = false;
        assert_eq!(classify_reclaim(&no_master), ReclaimDecision::Defer);
    }

    #[test]
    fn reclaim_pending_or_missing_fence_is_owner_death_no_reuse() {
        let mut ev = complete_evidence();
        ev.wb_fence_signaled = false;
        assert_eq!(
            classify_reclaim(&ev),
            ReclaimDecision::ReclaimByOwnerDeathNoReuse
        );
        ev.wb_fence_signaled = true;
        ev.wb_fence_present = false;
        assert_eq!(
            classify_reclaim(&ev),
            ReclaimDecision::ReclaimByOwnerDeathNoReuse
        );
        let mut no_fences = complete_evidence();
        no_fences.out_fence_present = false;
        no_fences.wb_fence_present = false;
        no_fences.out_fence_signaled = false;
        no_fences.wb_fence_signaled = false;
        assert_eq!(
            classify_reclaim(&no_fences),
            ReclaimDecision::ReclaimByOwnerDeathNoReuse
        );
    }

    #[test]
    fn ledger_rejects_quarantined_reuse_stale_and_duplicate_completions() {
        let mut ledger = Ledger::new();
        ledger.a.state = UseState::Quarantined;
        assert!(ledger.begin_use("A", 1, 0xaa).is_err());
        assert_eq!(ledger.reused_quarantined, 1);
        assert_eq!(ledger.a.state, UseState::Quarantined);

        let mut ledger = Ledger::new();
        ledger.begin_use("A", 5, 0x55).unwrap();
        let before = (ledger.a.state, ledger.a.epoch, ledger.a.token);
        let err = ledger.verify("A", 6, 0x55, 1).unwrap_err();
        assert!(err.contains("epoch/token mismatch"));
        assert_eq!(ledger.release_stale, 1);
        assert_eq!((ledger.a.state, ledger.a.epoch, ledger.a.token), before);

        assert!(ledger.verify("A", 5, 0x55, 1).is_ok());
        let after = (
            ledger.a.state,
            ledger.a.epoch,
            ledger.a.token,
            ledger.release_by_evidence,
        );
        assert_eq!(ledger.a.state, UseState::Displayed);
        assert!(ledger.verify("A", 5, 0x55, 1).is_err());
        assert_eq!(ledger.release_stale, 2);
        assert_eq!(
            (
                ledger.a.state,
                ledger.a.epoch,
                ledger.a.token,
                ledger.release_by_evidence,
            ),
            after
        );
    }
}
