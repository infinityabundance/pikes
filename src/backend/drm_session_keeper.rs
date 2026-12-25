//! Guest-only source-framebuffer keeper for the synthetic VKMS courts.
//!
//! Compiled only with the non-default `drm-session-court` feature. This is a
//! **guest test workaround** for the observed VKMS writeback pending-job
//! limitation (D39): a DRM client that owns a source framebuffer and dies while
//! a VKMS writeback composer job is pending leaves writeback out-fences one job
//! behind for that boot. Keeping the source framebuffers owned by a separate
//! process that outlives every presentation worker avoids the kernel removing
//! those framebuffers from KMS state on worker death.
//!
//! Ownership and trust boundary (honest scope):
//! - The keeper owns one bounded pool of VKMS source framebuffers (a
//!   `dma_heap/system` buffer per slot, PRIME-imported to a GEM handle and an
//!   `ADDFB2` framebuffer on its own non-master DRM descriptor) for the whole
//!   court run. It never takes DRM master, never opens the authority state or
//!   client sockets, never decides presentation or pixel contents, and never
//!   reads the authority's IPC.
//! - A replaceable presentation worker receives duplicated dma-buf descriptors
//!   for those slots over a private `SOCK_SEQPACKET` endpoint, maps them
//!   itself, composes committed snapshot pixels directly into the keeper-owned
//!   source framebuffer pages and submits the keeper's framebuffer id in its
//!   atomic commit. The worker does not own, remove or destroy the source
//!   framebuffer; it only owns its own writeback target framebuffer and DRM
//!   master.
//! - This is **not** a production architecture. Production would still need
//!   an upstream kernel fix or a driver-compatible design that does not make
//!   presentation correctness depend on a surviving sidecar process. The
//!   keeper does not move DRM ownership into the production authority/core.
//! - As with the writeback oracle target, Linux dma-buf has no read-only fd
//!   variant, so a compromised worker could write the shared source pages.
//!   This proves the real client -> authority -> replaceable worker -> keeper
//!   framebuffer -> VKMS -> writeback -> oracle path under arbitrary worker
//!   termination, not an adversarial isolation boundary.
//!
//! All evidence is synthetic/virtual-kernel (VKMS in QEMU TCG); no physical
//! GPU, seat/logind, lock or R2/R3 claim is made.

use std::fs;
use std::io::{self, Write};
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::drm_court::{recv_msg, sanitize, send_msg, BufProvider, TestBuf};
use super::drm_probe::{
    add_fb2_handle, fourcc, get_fb2, get_version, io_err, open_path, prime_fd_to_handle,
    DRM_FORMAT_XRGB8888,
};
use super::drm_session_court::{accept_fd, seqpacket_bind, PREFIX};

pub(crate) const KEEPER_ENV: &str = "PIKES_DRM_SESSION_KEEPER_SOCK";
pub(crate) const KEEPER_SLOTS: usize = 4;
const MAX_HANDSHAKES: u64 = 256;
const WAIT_RELEASE: Duration = Duration::from_secs(240);
const WAIT_ACCEPT_MS: i32 = 50;

fn keeper_emit(line: &str) {
    println!("{PREFIX}-KEEPER: {}", sanitize(line, 900));
    let _ = io::stdout().flush();
}

fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    fs::write(&tmp, text).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| format!("rename {}: {e}", path.display()))?;
    Ok(())
}

fn open_vkms() -> Result<(String, OwnedFd), String> {
    let mut names: Vec<String> = Vec::new();
    if let Ok(entries) = fs::read_dir("/dev/dri") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("card") {
                names.push(name);
            }
        }
    }
    names.sort();
    let mut listing = Vec::new();
    for name in &names {
        let path = Path::new("/dev/dri").join(name);
        let Ok(fd) = open_path(&path, libc::O_RDWR) else {
            listing.push(format!("{name}=open_err"));
            continue;
        };
        match get_version(fd.as_raw_fd()) {
            Ok((driver, _date, _desc)) => {
                listing.push(format!("{name}={driver}"));
                if driver == "vkms" {
                    return Ok((name.clone(), fd));
                }
            }
            Err(e) => listing.push(format!("{name}=version_err({})", io_err(&e))),
        }
    }
    Err(format!(
        "no vkms card node in /dev/dri (scan=[{}])",
        listing.join(",")
    ))
}

/// One keeper-owned source framebuffer slot. The keeper keeps the dma-buf
/// allocation, imported GEM handle and DRM framebuffer alive for the run.
pub(crate) struct KeeperSlot {
    buf: TestBuf,
    _handle: u32,
    pub(crate) fb: u32,
}

pub(crate) struct KeeperPool {
    pub(crate) slots: Vec<KeeperSlot>,
    pub(crate) fb_ids: Vec<u32>,
}

impl KeeperPool {
    pub(crate) fn connect(
        socket: &Path,
        epoch: u64,
        drm_fd: RawFd,
        width: u32,
        height: u32,
        pitch: u32,
    ) -> Result<Self, String> {
        let conn = super::drm_session_court::seqpacket_connect(socket)?;
        send_msg(
            conn.as_raw_fd(),
            &format!("WORKER epoch={epoch} pid={}", std::process::id()),
            &[],
        )
        .map_err(|e| format!("keeper worker hello: {}", io_err(&e)))?;
        let (msg, mut fds) = recv_msg(conn.as_raw_fd(), 5000)?;
        if !msg.starts_with("KEEPER_OK ") {
            return Err(format!("keeper handshake failed: {}", sanitize(&msg, 160)));
        }
        let kw = super::drm_court::kv_get(&msg, "width")
            .and_then(|v| v.parse::<u32>().ok())
            .ok_or_else(|| "keeper KEEPER_OK missing width".to_string())?;
        let kh = super::drm_court::kv_get(&msg, "height")
            .and_then(|v| v.parse::<u32>().ok())
            .ok_or_else(|| "keeper KEEPER_OK missing height".to_string())?;
        let kp = super::drm_court::kv_get(&msg, "pitch")
            .and_then(|v| v.parse::<u32>().ok())
            .ok_or_else(|| "keeper KEEPER_OK missing pitch".to_string())?;
        let slots_n = super::drm_court::kv_get(&msg, "slots")
            .and_then(|v| v.parse::<usize>().ok())
            .ok_or_else(|| "keeper KEEPER_OK missing slots".to_string())?;
        if kw != width || kh != height || kp != pitch {
            return Err(format!(
                "keeper geometry {kw}x{kh} pitch={kp} != worker {width}x{height} pitch={pitch}"
            ));
        }
        if slots_n != KEEPER_SLOTS || fds.len() != slots_n {
            return Err(format!(
                "keeper pool slots={slots_n} fds={} want={KEEPER_SLOTS}",
                fds.len()
            ));
        }
        let ids_csv = super::drm_court::kv_get(&msg, "fb_ids")
            .ok_or_else(|| "keeper KEEPER_OK missing fb_ids".to_string())?;
        let mut fb_ids = Vec::with_capacity(slots_n);
        for tok in ids_csv.split(',') {
            let id = tok
                .parse::<u32>()
                .map_err(|_| format!("keeper bad fb_id token: {tok}"))?;
            if id == 0 {
                return Err("keeper returned zero fb_id".to_string());
            }
            fb_ids.push(id);
        }
        if fb_ids.len() != slots_n {
            return Err(format!("keeper fb_ids={} != slots={slots_n}", fb_ids.len()));
        }
        let len = (width as u64)
            .checked_mul(height as u64)
            .and_then(|v| v.checked_mul(4))
            .ok_or_else(|| "keeper frame size overflow".to_string())?;
        let mut slots = Vec::with_capacity(slots_n);
        for (idx, (fd, fb)) in fds.drain(..).zip(fb_ids.iter().copied()).enumerate() {
            let fb2 = get_fb2(drm_fd, fb)
                .map_err(|e| format!("worker GETFB2 keeper fb {fb}: {}", io_err(&e)))?;
            if fb2.width != width || fb2.height != height || fb2.pixel_format != DRM_FORMAT_XRGB8888
            {
                return Err(format!(
                    "keeper slot {idx} fb {fb} metadata mismatch {}x{} {}",
                    fb2.width,
                    fb2.height,
                    fourcc(fb2.pixel_format)
                ));
            }
            let map = super::drm_probe::Mapping::new(fd.as_raw_fd(), 0, len)
                .map_err(|e| format!("worker map keeper slot {idx}: {}", io_err(&e)))?;
            slots.push(KeeperSlot {
                buf: TestBuf {
                    id: idx as u64,
                    provider: BufProvider::DmaHeapSystem,
                    width,
                    height,
                    len: len as usize,
                    dmabuf: fd,
                    _backing: None,
                    map,
                },
                _handle: 0,
                fb,
            });
        }
        Ok(Self { slots, fb_ids })
    }

    pub(crate) fn slot_count(&self) -> usize {
        self.slots.len()
    }

    pub(crate) fn fb_csv(&self) -> String {
        self.fb_ids
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>()
            .join(",")
    }

    pub(crate) fn map_for_slot(&mut self, slot: usize) -> (&mut super::drm_probe::Mapping, u32) {
        let s = &mut self.slots[slot];
        (&mut s.buf.map, s.fb)
    }
}

/// Worker-facing helper methods on a mapped keeper-owned source slot.
impl KeeperSlot {
    pub(crate) fn fd(&self) -> RawFd {
        self.buf.dmabuf.as_raw_fd()
    }
}

pub fn run_keeper_cli(args: &[String]) -> Result<(), String> {
    let mut socket: Option<PathBuf> = None;
    let mut ready: Option<PathBuf> = None;
    let mut release: Option<PathBuf> = None;
    let mut status: Option<PathBuf> = None;
    let mut width: Option<u32> = None;
    let mut height: Option<u32> = None;
    let mut slots: Option<usize> = None;
    let mut i = 0;
    while i < args.len() {
        let take = |i: &mut usize, what: &str| -> Result<&String, String> {
            *i += 1;
            args.get(*i)
                .ok_or_else(|| format!("drm-session-keeper: {what} requires a value"))
        };
        match args[i].as_str() {
            "--socket" => socket = Some(PathBuf::from(take(&mut i, "--socket")?)),
            "--ready" => ready = Some(PathBuf::from(take(&mut i, "--ready")?)),
            "--release" => release = Some(PathBuf::from(take(&mut i, "--release")?)),
            "--status" => status = Some(PathBuf::from(take(&mut i, "--status")?)),
            "--width" => {
                width = Some(
                    take(&mut i, "--width")?
                        .parse()
                        .map_err(|_| "invalid --width".to_string())?,
                )
            }
            "--height" => {
                height = Some(
                    take(&mut i, "--height")?
                        .parse()
                        .map_err(|_| "invalid --height".to_string())?,
                )
            }
            "--slots" => {
                slots = Some(
                    take(&mut i, "--slots")?
                        .parse()
                        .map_err(|_| "invalid --slots".to_string())?,
                )
            }
            other => return Err(format!("unknown drm-session-keeper argument: {other}")),
        }
        i += 1;
    }
    let socket = socket.ok_or_else(|| "--socket required".to_string())?;
    let ready = ready.ok_or_else(|| "--ready required".to_string())?;
    let release = release.ok_or_else(|| "--release required".to_string())?;
    let status = status.ok_or_else(|| "--status required".to_string())?;
    let width = width.ok_or_else(|| "--width required".to_string())?;
    let height = height.ok_or_else(|| "--height required".to_string())?;
    let slots = slots.ok_or_else(|| "--slots required".to_string())?;
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return Err(format!("invalid keeper geometry {width}x{height}"));
    }
    if !(2..=8).contains(&slots) {
        return Err(format!("keeper slots out of bounds (2..=8): {slots}"));
    }
    let result = run_keeper(&socket, &ready, &release, &status, width, height, slots);
    if let Err(e) = &result {
        let _ = write_atomic(
            &ready,
            &format!("ok=0 error={}\n", sanitize(e, 200).replace(' ', "_")),
        );
    }
    result
}

fn run_keeper(
    socket: &Path,
    ready: &Path,
    release: &Path,
    status: &Path,
    width: u32,
    height: u32,
    slots_n: usize,
) -> Result<(), String> {
    let (node, drm_fd) = open_vkms()?;
    let fd = drm_fd.as_raw_fd();
    // The first opener of the primary DRM node can become implicit master.
    // The keeper never needs master; release it so the replaceable worker can
    // SET_MASTER while the keeper retains only framebuffer ownership.
    let dm = super::drm_probe::drop_master(fd);
    let master_release = match dm {
        Ok(()) => "dropped".to_string(),
        Err(e) => format!("no_master({})", io_err(&e).replace(' ', "_")),
    };
    let pitch = width
        .checked_mul(4)
        .ok_or_else(|| "keeper pitch overflow".to_string())?;
    let mut pool = Vec::with_capacity(slots_n);
    for idx in 0..slots_n {
        let buf = TestBuf::new(idx as u64 + 1, BufProvider::DmaHeapSystem, width, height, 0)
            .map_err(|e| format!("keeper slot {idx} dma_heap: {e}"))?;
        let handle = prime_fd_to_handle(fd, buf.dmabuf.as_raw_fd())
            .map_err(|e| format!("keeper slot {idx} PRIME_FD_TO_HANDLE: {}", io_err(&e)))?;
        let fb = match add_fb2_handle(fd, handle, width, height, pitch, DRM_FORMAT_XRGB8888) {
            Ok(fb) => fb,
            Err(e) => {
                let _ = super::drm_probe::gem_close(fd, handle);
                return Err(format!("keeper slot {idx} ADDFB2: {}", io_err(&e)));
            }
        };
        let fb2 = match get_fb2(fd, fb) {
            Ok(v) => v,
            Err(e) => {
                let _ = super::drm_probe::rmfb(fd, fb);
                let _ = super::drm_probe::gem_close(fd, handle);
                return Err(format!("keeper slot {idx} GETFB2: {}", io_err(&e)));
            }
        };
        if fb2.width != width || fb2.height != height || fb2.pixel_format != DRM_FORMAT_XRGB8888 {
            return Err(format!(
                "keeper slot {idx} fb metadata mismatch {}x{} {}",
                fb2.width,
                fb2.height,
                fourcc(fb2.pixel_format)
            ));
        }
        pool.push(KeeperSlot {
            buf,
            _handle: handle,
            fb,
        });
    }
    let fb_ids = pool.iter().map(|s| s.fb).collect::<Vec<_>>();
    let fb_csv = fb_ids
        .iter()
        .map(|v| v.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let listener = seqpacket_bind(socket)?;
    let mut handshakes = 0u64;
    let mut last_epoch = 0u64;
    let mut last_worker_pid = 0u64;
    let status_text = |handshakes: u64, last_epoch: u64, last_worker_pid: u64| {
        format!(
            "ok=1 pid={} node={node} width={width} height={height} pitch={pitch} slots={slots_n} fb_ids={fb_csv} handshakes={handshakes} last_epoch={last_epoch} last_worker_pid={last_worker_pid} drm_fd_open=yes master=no master_release={master_release}\n",
            std::process::id()
        )
    };
    write_atomic(
        status,
        &status_text(handshakes, last_epoch, last_worker_pid),
    )?;
    write_atomic(
        ready,
        &format!(
            "ok=1 pid={} node={node} width={width} height={height} pitch={pitch} slots={slots_n} fb_ids={fb_csv} drm_fd_open=yes master=no master_release={master_release}\n",
            std::process::id()
        ),
    )?;
    keeper_emit(&format!(
        "ready=OK pid={} node={node} width={width} height={height} pitch={pitch} slots={slots_n} fb_ids={fb_csv} master=no scope=guest-only-source-fb-keeper",
        std::process::id()
    ));

    let deadline = Instant::now() + WAIT_RELEASE;
    loop {
        if release.exists() {
            break;
        }
        if Instant::now() >= deadline {
            return Err("keeper release timeout".to_string());
        }
        if handshakes >= MAX_HANDSHAKES {
            return Err(format!("keeper handshake bound {MAX_HANDSHAKES} exceeded"));
        }
        let Some(conn) = accept_fd(listener.as_raw_fd(), WAIT_ACCEPT_MS)? else {
            continue;
        };
        let (msg, fds) = match recv_msg(conn.as_raw_fd(), 3000) {
            Ok(v) => v,
            Err(e) => {
                return Err(format!("keeper worker request: {e}"));
            }
        };
        if !fds.is_empty() {
            return Err(format!(
                "keeper worker request carried {} descriptors",
                fds.len()
            ));
        }
        let Some(rest) = msg.strip_prefix("WORKER ") else {
            return Err(format!("keeper unexpected request: {}", sanitize(&msg, 80)));
        };
        let epoch = super::drm_court::kv_get(rest, "epoch")
            .and_then(|v| v.parse::<u64>().ok())
            .ok_or_else(|| "keeper WORKER missing epoch".to_string())?;
        let worker_pid = super::drm_court::kv_get(rest, "pid")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        handshakes += 1;
        last_epoch = epoch;
        last_worker_pid = worker_pid;
        let reply = format!(
            "KEEPER_OK width={width} height={height} pitch={pitch} slots={slots_n} fb_ids={fb_csv} keeper_pid={}",
            std::process::id()
        );
        let raw_fds: Vec<RawFd> = pool.iter().map(|s| s.fd()).collect();
        send_msg(conn.as_raw_fd(), &reply, &raw_fds)
            .map_err(|e| format!("keeper KEEPER_OK reply: {}", io_err(&e)))?;
        write_atomic(
            status,
            &status_text(handshakes, last_epoch, last_worker_pid),
        )?;
        keeper_emit(&format!(
            "worker_bind seq={handshakes} epoch={epoch} worker_pid={worker_pid} keeper_pid={} slots={slots_n} fb_ids={fb_csv} master=no",
            std::process::id()
        ));
    }
    let _ = fs::remove_file(socket);
    keeper_emit(&format!(
        "shutdown handshakes={handshakes} last_epoch={last_epoch} last_worker_pid={last_worker_pid} keeper_pid={} fb_ids={fb_csv} fds_released=yes",
        std::process::id()
    ));
    drop(listener);
    drop(pool);
    drop(drm_fd);
    Ok(())
}
