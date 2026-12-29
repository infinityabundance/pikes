//! Shared bounded private `ctl.sock` request helper for external adapters.
//!
//! Compiled directly into the standalone adapter binaries by path; it never
//! links the authority and never touches host resources beyond the private
//! runtime directory socket. Requests and responses are bounded.

use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

pub const MAX_RESPONSE_BYTES: usize = 64 * 1024;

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
