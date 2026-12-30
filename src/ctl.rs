//! Small client helper for the authority's private control socket.

use std::collections::BTreeMap;
use std::io::{self, IoSliceMut, Read, Write};
use std::mem::MaybeUninit;
use std::net::Shutdown;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use rustix::net::{recvmsg, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags};

/// Client-side hard cap for private control responses (authority cap is 32 KiB).
pub const MAX_CTL_RESPONSE_BYTES: usize = 64 * 1024;
/// Client-side hard cap specifically for the bounded `diagnose` response.
pub const MAX_DIAGNOSE_RESPONSE_BYTES: usize = 8 * 1024;

fn io_error(kind: io::ErrorKind, message: &'static str) -> io::Error {
    io::Error::new(kind, message)
}

pub fn ctl_request(runtime_dir: &Path, command: &str) -> io::Result<String> {
    ctl_request_bounded(runtime_dir, command, MAX_CTL_RESPONSE_BYTES)
}

/// Send one command and read at most `max_bytes` of response. Oversized
/// responses are an explicit error (never unbounded allocation on the client).
pub fn ctl_request_bounded(
    runtime_dir: &Path,
    command: &str,
    max_bytes: usize,
) -> io::Result<String> {
    let path = runtime_dir.join("ctl.sock");
    let mut stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    stream.write_all(command.as_bytes())?;
    stream.write_all(b"\n")?;
    stream.shutdown(Shutdown::Write)?;
    let mut out = String::new();
    let mut limited = stream.take((max_bytes as u64).saturating_add(1));
    limited.read_to_string(&mut out)?;
    if out.len() > max_bytes {
        return Err(io_error(
            io::ErrorKind::InvalidData,
            "ctl response exceeds bound",
        ));
    }
    Ok(out)
}

/// Read-only bounded structured diagnostic record (production control plane).
pub fn diagnose(runtime_dir: &Path) -> io::Result<String> {
    ctl_request_bounded(runtime_dir, "diagnose", MAX_DIAGNOSE_RESPONSE_BYTES)
}

/// Parse the `ok` response body of `status` into key=value pairs.
pub fn parse_status(response: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for line in response.lines() {
        if line == "ok" || line == "end" || line.is_empty() {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            map.insert(k.to_string(), v.to_string());
        }
    }
    map
}

pub fn status(runtime_dir: &Path) -> io::Result<BTreeMap<String, String>> {
    let response = ctl_request(runtime_dir, "status")?;
    if !response.starts_with("ok\n") {
        return Err(io::Error::other(format!("ctl status failed: {response}")));
    }
    Ok(parse_status(&response))
}

/// Send one canonical control request and receive the response line plus an
/// optional out-of-band descriptor (capture image `SCM_RIGHTS`). Client-side
/// bounds match `control_request`; at most one descriptor is retained and
/// unexpected extras are closed.
fn validate_control_request(request_json: &str) -> io::Result<()> {
    if request_json
        .bytes()
        .any(|b| b == b'\n' || b == b'\r' || b == 0)
        || request_json.len() > crate::core::control::MAX_CONTROL_REQUEST_BYTES
    {
        return Err(io_error(
            io::ErrorKind::InvalidInput,
            "control request exceeds bound or contains a newline",
        ));
    }
    Ok(())
}

pub fn control_request_with_fd(
    runtime_dir: &Path,
    request_json: &str,
) -> io::Result<(String, Option<OwnedFd>)> {
    validate_control_request(request_json)?;
    let line = format!("control {request_json}\n");
    let mut stream = UnixStream::connect(runtime_dir.join("ctl.sock"))?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    stream.write_all(line.as_bytes())?;
    stream.shutdown(Shutdown::Write)?;
    let mut out = Vec::new();
    let mut received_fd: Option<OwnedFd> = None;
    let mut buf = [0u8; 8192];
    loop {
        let mut cmsg_space = [MaybeUninit::<u8>::uninit(); rustix::cmsg_space!(ScmRights(4))];
        let mut ctrl = RecvAncillaryBuffer::new(&mut cmsg_space);
        let mut iov = [IoSliceMut::new(&mut buf)];
        let result = match recvmsg(stream.as_fd(), &mut iov, &mut ctrl, RecvFlags::CMSG_CLOEXEC) {
            Ok(result) => result,
            Err(rustix::io::Errno::INTR) => continue,
            Err(e) => return Err(io::Error::other(format!("ctl recvmsg: {e}"))),
        };
        for ancillary in ctrl.drain() {
            if let RecvAncillaryMessage::ScmRights(iter) = ancillary {
                for fd in iter {
                    if received_fd.is_none() {
                        received_fd = Some(fd);
                    }
                }
            }
        }
        if result.bytes > 0 {
            if out.len() + result.bytes > MAX_CTL_RESPONSE_BYTES {
                return Err(io_error(
                    io::ErrorKind::InvalidData,
                    "ctl response exceeds bound",
                ));
            }
            out.extend_from_slice(&buf[..result.bytes]);
        }
        if result.bytes == 0 {
            break;
        }
    }
    let text = String::from_utf8(out)
        .map_err(|_| io_error(io::ErrorKind::InvalidData, "ctl response not utf8"))?;
    Ok((text, received_fd))
}

/// Send one canonical bounded control-plane request JSON over the private
/// control socket (`control <json>`) and return the raw canonical response.
/// The client hard cap (64 KiB) and server response bound (32 KiB) both apply.
pub fn control_request(runtime_dir: &Path, request_json: &str) -> io::Result<String> {
    validate_control_request(request_json)?;
    let line = format!("control {request_json}");
    ctl_request_bounded(runtime_dir, &line, MAX_CTL_RESPONSE_BYTES)
}
