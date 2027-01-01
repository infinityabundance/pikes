//! Shared bounded private `ctl.sock` request helper for external adapters.
//!
//! Compiled directly into the standalone adapter binaries by path; it never
//! links the authority and never touches host resources beyond the private
//! runtime directory socket. Requests and responses are bounded.

use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

pub const MAX_RESPONSE_BYTES: usize = 64 * 1024;
/// Fixed bounded long-poll timeout for `omarchy-watch` (authority accepts
/// 50..=2000 ms); the local read deadline allows a small reply grace.
pub const WATCH_TIMEOUT_MS: u64 = 2000;
const WATCH_REPLY_GRACE_MS: u64 = 500;

pub enum WatchEvent {
    Pending,
    Ready(Result<String, &'static str>),
}

/// One bounded nonblocking `omarchy-watch` transaction. The caller owns the
/// stream in its event loop, polls it for readability, and drops it to cancel
/// (the authority observes the full close and retires the pending slot).
pub struct WatchStream {
    stream: UnixStream,
    response: Vec<u8>,
    deadline: Instant,
}

impl WatchStream {
    pub fn start(
        runtime_dir: &Path,
        known_generation: u64,
        timeout_ms: u64,
        now: Instant,
    ) -> Result<Self, &'static str> {
        let mut stream =
            UnixStream::connect(runtime_dir.join("ctl.sock")).map_err(|_| "connect_failed")?;
        stream
            .set_nonblocking(true)
            .map_err(|_| "nonblocking_failed")?;
        let command = format!("omarchy-watch {known_generation} {timeout_ms}\n");
        stream
            .write_all(command.as_bytes())
            .map_err(|_| "write_failed")?;
        stream
            .shutdown(Shutdown::Write)
            .map_err(|_| "shutdown_failed")?;
        Ok(Self {
            stream,
            response: Vec::new(),
            deadline: now + Duration::from_millis(timeout_ms + WATCH_REPLY_GRACE_MS),
        })
    }

    pub fn stream(&self) -> &UnixStream {
        &self.stream
    }

    pub fn deadline(&self) -> Instant {
        self.deadline
    }

    pub fn poll(&mut self, now: Instant) -> WatchEvent {
        if now >= self.deadline {
            return WatchEvent::Ready(Err("watch_timeout"));
        }
        let mut complete = false;
        loop {
            let mut chunk = [0u8; 4096];
            match self.stream.read(&mut chunk) {
                Ok(0) => {
                    complete = true;
                    break;
                }
                Ok(n) => {
                    if self.response.len().saturating_add(n) > MAX_RESPONSE_BYTES {
                        return WatchEvent::Ready(Err("response_too_large"));
                    }
                    self.response.extend_from_slice(&chunk[..n]);
                    if self.response.ends_with(b"end\n") {
                        complete = true;
                        break;
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return WatchEvent::Ready(Err("read_failed")),
            }
        }
        if !complete {
            return WatchEvent::Pending;
        }
        let text = match String::from_utf8(std::mem::take(&mut self.response)) {
            Ok(text) => text,
            Err(_) => return WatchEvent::Ready(Err("response_not_utf8")),
        };
        if !text.starts_with("ok\n") {
            return WatchEvent::Ready(Err("watch_rejected"));
        }
        WatchEvent::Ready(Ok(text))
    }
}

pub fn next_value(args: &[String], i: &mut usize, flag: &str) -> Result<String, String> {
    *i += 1;
    args.get(*i)
        .cloned()
        .ok_or_else(|| format!("missing value for {flag}"))
}

pub fn ctl_request_bounded(
    runtime_dir: &Path,
    command: &str,
    timeout: Duration,
) -> Result<String, &'static str> {
    let path = runtime_dir.join("ctl.sock");
    let mut stream = UnixStream::connect(path).map_err(|_| "connect_failed")?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|_| "timeout_failed")?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(|_| "timeout_failed")?;
    stream
        .write_all(command.as_bytes())
        .map_err(|_| "write_failed")?;
    stream.write_all(b"\n").map_err(|_| "write_failed")?;
    stream
        .shutdown(Shutdown::Write)
        .map_err(|_| "shutdown_failed")?;
    let mut out = Vec::new();
    let mut limited = Read::take(&mut stream, (MAX_RESPONSE_BYTES as u64).saturating_add(1));
    limited.read_to_end(&mut out).map_err(|_| "read_failed")?;
    if out.len() > MAX_RESPONSE_BYTES {
        return Err("response_too_large");
    }
    String::from_utf8(out).map_err(|_| "response_not_utf8")
}
