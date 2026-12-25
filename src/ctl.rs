//! Small client helper for the authority's private control socket.

use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

pub fn ctl_request(runtime_dir: &Path, command: &str) -> io::Result<String> {
    let path = runtime_dir.join("ctl.sock");
    let mut stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    stream.write_all(command.as_bytes())?;
    stream.write_all(b"\n")?;
    stream.shutdown(Shutdown::Write)?;
    let mut out = String::new();
    stream.read_to_string(&mut out)?;
    Ok(out)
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
        return Err(io::Error::new(
            io::ErrorKind::Other,
            format!("ctl status failed: {response}"),
        ));
    }
    Ok(parse_status(&response))
}
