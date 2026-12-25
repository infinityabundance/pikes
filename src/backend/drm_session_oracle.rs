//! Independent guest writeback oracle process for the integrated session court.
//!
//! Compiled only with the non-default `drm-session-court` feature. This is a
//! separate OS process from the authority, the real Wayland client and every
//! presentation worker epoch. It allocates and maps its own `dma_heap/system`
//! target, hands only a duplicate dma-buf descriptor to the worker for PRIME
//! import into the VKMS writeback framebuffer, and reads the kernel-written
//! pages from its own mapping. Expected pixels are derived here from the
//! documented fixture formula and the production background constant; the
//! worker never supplies pixels, expected values or readiness.
//!
//! Independence boundary: the oracle owns the buffer pages and the
//! verification logic. On every new worker handshake it clears its target to
//! zero and records the epoch, so restored-frame verification cannot pass on
//! stale pixels from an earlier epoch; a frame is verified only once per
//! cleared epoch and repeated verification without a new write is rejected.
//! A malicious worker still holds a dma-buf fd for PRIME import (Linux dma-buf
//! has no read-only fd variant) and could in principle write the shared pages
//! itself; this court proves the real client->authority->worker->VKMS path, not
//! an adversarial security boundary. All evidence is synthetic/virtual-kernel.

use std::fs;
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::drm_court::{dmabuf_sync, kv_get, recv_msg, sanitize, send_msg, BufProvider, TestBuf};
use super::drm_probe::{DMA_BUF_SYNC_READ, DMA_BUF_SYNC_WRITE};
use super::drm_session_court::{accept_fd, seqpacket_bind, PREFIX};

const ORACLE_BG: [u8; 4] = [0x20, 0x18, 0x10, 0xff];
const ORACLE_CLIENT_WIDTH: u32 = 160;
const ORACLE_CLIENT_HEIGHT: u32 = 120;
const DEFAULT_VERIFY_TIMEOUT_MS: u32 = 20_000;

fn emit(line: &str) {
    println!("{PREFIX}-ORACLE: {}", sanitize(line, 700));
    let _ = io::stdout().flush();
}

/// Independent copy of the client fixture pixel formula (kept in sync with the
/// client fixture contract, not read from the worker or authority).
fn oracle_pixel(frame: u32, x: u32, y: u32, width: u32, height: u32) -> [u8; 4] {
    if x < ORACLE_CLIENT_WIDTH && y < ORACLE_CLIENT_HEIGHT {
        let b = x.wrapping_add(frame.wrapping_mul(7)) as u8;
        let g = y.wrapping_add(frame.wrapping_mul(13)) as u8;
        let r = frame.wrapping_mul(29).wrapping_add(17) as u8;
        [b, g, r, 0xff]
    } else {
        let _ = (width, height);
        ORACLE_BG
    }
}

fn expected_frame(frame: u32, width: u32, height: u32) -> Vec<u8> {
    let len = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    let mut out = vec![0u8; len];
    for y in 0..height {
        let row = (y as usize) * (width as usize) * 4;
        for x in 0..width {
            let i = row + (x as usize) * 4;
            let p = oracle_pixel(frame, x, y, width, height);
            out[i..i + 4].copy_from_slice(&p);
        }
    }
    out
}

struct Mismatch {
    x: u32,
    y: u32,
    want: [u8; 4],
    got: [u8; 4],
}

/// Compare B,G,R bytes (XRGB8888 ignores the X byte on writeback). Returns the
/// number of checked pixels when the whole frame matches.
fn compare_frame(got: &[u8], expected: &[u8], width: u32, height: u32) -> Result<usize, Mismatch> {
    let mut checked = 0usize;
    for y in 0..height {
        let row = (y as usize) * (width as usize) * 4;
        for x in 0..width {
            let i = row + (x as usize) * 4;
            let g = [got[i], got[i + 1], got[i + 2], got[i + 3]];
            let w = [
                expected[i],
                expected[i + 1],
                expected[i + 2],
                expected[i + 3],
            ];
            if g[0] != w[0] || g[1] != w[1] || g[2] != w[2] {
                return Err(Mismatch {
                    x,
                    y,
                    want: w,
                    got: g,
                });
            }
            checked += 1;
        }
    }
    Ok(checked)
}

struct Oracle {
    buf: TestBuf,
    width: u32,
    height: u32,
    bound_epochs: u64,
    last_bound_epoch: u64,
    last_verified_frame: Option<u32>,
    verifies_ok: u64,
    verifies_failed: u64,
}

impl Oracle {
    fn reset_to_sentinel(&mut self, epoch: u64) -> Result<(), String> {
        self.buf.map.bytes_mut().fill(0);
        dmabuf_sync(self.buf.dmabuf.as_raw_fd(), DMA_BUF_SYNC_WRITE)
            .map_err(|e| format!("oracle clear sync: {e}"))?;
        self.bound_epochs = self.bound_epochs.saturating_add(1);
        self.last_bound_epoch = epoch;
        self.last_verified_frame = None;
        Ok(())
    }

    fn handle_worker(&mut self, epoch: u64, pid: u64) -> Result<(), String> {
        self.reset_to_sentinel(epoch)?;
        emit(&format!(
            "worker_bind seq={} epoch={epoch} pid={pid} cleared=yes buffer=dma_heap_system width={} height={} last_verified=none",
            self.bound_epochs, self.width, self.height
        ));
        Ok(())
    }

    fn handle_verify(&mut self, frame: u32, timeout_ms: u32) -> Result<String, String> {
        if self.last_verified_frame == Some(frame) {
            self.verifies_failed = self.verifies_failed.saturating_add(1);
            let reply = format!(
                "VERIFY_FAIL frame={frame} reason=duplicate_verify_without_new_write epoch={}",
                self.last_bound_epoch
            );
            emit(&reply);
            return Ok(reply);
        }
        let expected = expected_frame(frame, self.width, self.height);
        let deadline = Instant::now() + Duration::from_millis(timeout_ms as u64);
        loop {
            dmabuf_sync(self.buf.dmabuf.as_raw_fd(), DMA_BUF_SYNC_READ)
                .map_err(|e| format!("oracle read sync: {e}"))?;
            let got = self.buf.map.bytes();
            match compare_frame(got, &expected, self.width, self.height) {
                Ok(checked) => {
                    self.verifies_ok = self.verifies_ok.saturating_add(1);
                    self.last_verified_frame = Some(frame);
                    let reply = format!(
                        "VERIFY_OK frame={frame} checked={checked} width={} height={} epoch={} fresh_after_bind=yes",
                        self.width, self.height, self.last_bound_epoch
                    );
                    emit(&reply);
                    return Ok(reply);
                }
                Err(m) => {
                    if Instant::now() >= deadline {
                        self.verifies_failed = self.verifies_failed.saturating_add(1);
                        let reason = format!(
                            "mismatch x={} y={} want_bgr={},{},{} got_bgr={},{},{}",
                            m.x, m.y, m.want[0], m.want[1], m.want[2], m.got[0], m.got[1], m.got[2]
                        );
                        let reply = format!(
                            "VERIFY_FAIL frame={frame} reason=timeout checked=0 timeout_ms={timeout_ms} {reason} epoch={}",
                            self.last_bound_epoch
                        );
                        emit(&reply);
                        return Ok(reply);
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn ready_path(socket: &Path) -> PathBuf {
    let mut s = socket.as_os_str().to_os_string();
    s.push(".ready");
    PathBuf::from(s)
}

pub fn run_oracle_cli(args: &[String]) -> Result<(), String> {
    let mut socket: Option<PathBuf> = None;
    let mut width: Option<u32> = None;
    let mut height: Option<u32> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--socket" => {
                i += 1;
                socket = Some(PathBuf::from(
                    args.get(i)
                        .ok_or_else(|| "--socket requires a value".to_string())?,
                ));
            }
            "--width" => {
                i += 1;
                width = Some(
                    args.get(i)
                        .ok_or_else(|| "--width requires a value".to_string())?
                        .parse()
                        .map_err(|_| "invalid --width".to_string())?,
                );
            }
            "--height" => {
                i += 1;
                height = Some(
                    args.get(i)
                        .ok_or_else(|| "--height requires a value".to_string())?
                        .parse()
                        .map_err(|_| "invalid --height".to_string())?,
                );
            }
            other => return Err(format!("unknown drm-session-oracle argument: {other}")),
        }
        i += 1;
    }
    let socket = socket.ok_or_else(|| "--socket required".to_string())?;
    let width = width.ok_or_else(|| "--width required".to_string())?;
    let height = height.ok_or_else(|| "--height required".to_string())?;
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return Err(format!("invalid oracle geometry {width}x{height}"));
    }
    if fs::metadata(&socket).is_ok() {
        let _ = fs::remove_file(&socket);
    }
    let buf = TestBuf::new(1, BufProvider::DmaHeapSystem, width, height, 0)
        .map_err(|e| format!("oracle dma_heap allocation: {e}"))?;
    let listener = seqpacket_bind(&socket)?;
    let mut oracle = Oracle {
        buf,
        width,
        height,
        bound_epochs: 0,
        last_bound_epoch: 0,
        last_verified_frame: None,
        verifies_ok: 0,
        verifies_failed: 0,
    };
    oracle.reset_to_sentinel(0)?;
    let ready = ready_path(&socket);
    fs::write(
        &ready,
        format!(
            "pid={} width={width} height={height} buffer=dma_heap_system len={} socket={}\n",
            std::process::id(),
            oracle.buf.len,
            socket.display()
        ),
    )
    .map_err(|e| format!("write oracle ready: {e}"))?;
    emit(&format!(
        "ready=OK pid={} width={width} height={height} buffer=dma_heap_system len={} socket={}",
        std::process::id(),
        oracle.buf.len,
        socket.display()
    ));
    let mut quit = false;
    while !quit {
        let Some(conn) = accept_fd(listener.as_raw_fd(), 1000)? else {
            continue;
        };
        let recv = recv_msg(conn.as_raw_fd(), 10_000);
        let reply: Result<Option<String>, String> = match recv {
            Ok((msg, fds)) => {
                if !fds.is_empty() {
                    Err(format!("oracle request carried {} descriptors", fds.len()))
                } else if let Some(rest) = msg.strip_prefix("WORKER ") {
                    let epoch = kv_get(rest, "epoch")
                        .and_then(|v| v.parse::<u64>().ok())
                        .ok_or_else(|| "WORKER missing epoch".to_string())?;
                    let pid = kv_get(rest, "pid")
                        .and_then(|v| v.parse::<u64>().ok())
                        .unwrap_or(0);
                    oracle.handle_worker(epoch, pid)?;
                    Ok(Some(format!(
                        "WB_OK epoch={epoch} width={} height={} buffer=dma_heap_system pid={}",
                        oracle.width,
                        oracle.height,
                        std::process::id()
                    )))
                } else if let Some(rest) = msg.strip_prefix("VERIFY ") {
                    let frame = kv_get(rest, "frame")
                        .and_then(|v| v.parse::<u32>().ok())
                        .ok_or_else(|| "VERIFY missing frame".to_string())?;
                    let timeout_ms = kv_get(rest, "timeout_ms")
                        .and_then(|v| v.parse::<u32>().ok())
                        .unwrap_or(DEFAULT_VERIFY_TIMEOUT_MS)
                        .min(60_000);
                    let reply = oracle.handle_verify(frame, timeout_ms)?;
                    Ok(Some(reply))
                } else if msg == "QUIT" {
                    quit = true;
                    Ok(Some("BYE".to_string()))
                } else {
                    Err(format!("unknown oracle request: {}", sanitize(&msg, 80)))
                }
            }
            Err(e) => Err(format!("oracle recv: {e}")),
        };
        match reply {
            Ok(Some(r)) => {
                let fds: Vec<i32> = if r.starts_with("WB_OK ") {
                    vec![oracle.buf.dmabuf.as_raw_fd()]
                } else {
                    Vec::new()
                };
                send_msg(conn.as_raw_fd(), &r, &fds).map_err(|e| format!("oracle reply: {e}"))?;
            }
            Ok(None) => {}
            Err(e) => {
                let clean = sanitize(&e, 200).replace('\n', " ");
                let _ = send_msg(conn.as_raw_fd(), &format!("ERROR {clean}"), &[]);
            }
        }
    }
    let _ = fs::remove_file(&ready);
    emit(&format!(
        "shutdown=OK bound_epochs={} verifies_ok={} verifies_failed={}",
        oracle.bound_epochs, oracle.verifies_ok, oracle.verifies_failed
    ));
    Ok(())
}
