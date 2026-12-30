//! External Hyprland IPC compatibility adapter (`pikes-compat-hypr`).
//!
//! Thin external process around `src/compat_adapter/hypr_ipc.rs` (std plus
//! the existing `rustix::event::poll` syscall wrapper for peer-hangup checks; no
//! Lua linkage). It binds
//! `$XDG_RUNTIME_DIR/hypr/<signature>/.socket.sock` (request) and
//! `.socket2.sock` (persistent events), polls the authority's bounded
//! `omarchy-state` control response, answers the closed `j/*` queries
//! (`status`, `monitors`, `workspaces`, `clients`, `activewindow`,
//! `activeworkspace`, `cursorpos`) plus plain `cursorpos`, and maps the closed
//! dispatch subset onto typed authority control commands. `reload` is one
//! bounded pending transaction per adapter: the main loop keeps serving
//! request/event sockets and polling while the authority reload settles, and
//! answers a concurrent reload as busy. It never
//! links the authority or Lua adapter, never evaluates Lua or shell, never
//! spawns processes, and never logs raw titles, app ids or dispatch
//! expressions. Socket directory paths follow Quickshell 0.3.2:
//! `runtimeDir + "/hypr/" + HYPRLAND_INSTANCE_SIGNATURE`, where Quickshell's
//! runtimeDir is `$XDG_RUNTIME_DIR`. We require `XDG_RUNTIME_DIR` to be set,
//! non-empty and absolute (no `/tmp` fallback) and refuse symlink/directory
//! collisions; stale non-directory/non-symlink socket files are unlinked.

#[path = "../compat_adapter/ctl.rs"]
mod ctl;
#[path = "../compat_adapter/hypr_ipc.rs"]
mod hypr;
#[path = "../compat_adapter/hyprctl.rs"]
mod hyprctl;

use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use hypr::{classify_request, Request, Snapshot};
use rustix::event::{poll, PollFd, PollFlags, Timespec};

const DEFAULT_INTERVAL_MS: u64 = 100;
const MIN_INTERVAL_MS: u64 = 20;
const MAX_INTERVAL_MS: u64 = 1000;
const REQUEST_DEFER_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_PENDING_REQUESTS: usize = 16;
const RESPONSE_DRAIN_TIMEOUT: Duration = Duration::from_millis(250);
const REQUEST_WRITE_TIMEOUT: Duration = Duration::from_millis(500);
const CTL_TIMEOUT: Duration = Duration::from_secs(2);
const RELOAD_CTL_TIMEOUT: Duration = Duration::from_secs(5);
const RELOAD_SHIM_TIMEOUT: Duration = Duration::from_secs(6);
const EVAL_SHIM_TIMEOUT: Duration = Duration::from_millis(1500);
const EVAL_SOCKET_NAME: &str = "lua-eval.sock";
const MAX_EVAL_RESPONSE_BYTES: usize = 128;

const INITIAL_ATTEMPTS: u32 = 100;
const INITIAL_RETRY: Duration = Duration::from_millis(20);
const MAX_EVENT_CLIENTS: usize = 8;
const MAX_EVENT_QUEUE_BYTES: usize = 64 * 1024;
const MAX_ACCEPTS_PER_ITERATION: usize = 8;
const MAX_LOG_BYTES: usize = 64 * 1024;
const MAX_WATCH_BACKOFF_MS: u64 = 1000;

struct Options {
    runtime_dir: PathBuf,
    signature: String,
    interval_ms: u64,
    log: Option<PathBuf>,
}

fn usage() -> ! {
    eprintln!(
        "usage: pikes-compat-hypr --runtime-dir DIR --signature SIG [--interval-ms N] [--log PATH]"
    );
    std::process::exit(2);
}

fn next_value(args: &[String], i: &mut usize, flag: &str) -> Result<String, String> {
    *i += 1;
    args.get(*i)
        .cloned()
        .ok_or_else(|| format!("missing value for {flag}"))
}

fn validate_signature(signature: &str) -> Result<(), String> {
    if signature.is_empty()
        || signature.len() > 64
        || signature == "."
        || signature == ".."
        || !signature
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return Err("invalid --signature".to_string());
    }
    Ok(())
}

fn parse_options(args: &[String]) -> Result<Options, String> {
    let mut runtime_dir = None;
    let mut signature = None;
    let mut interval_ms = DEFAULT_INTERVAL_MS;
    let mut log = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--runtime-dir" => {
                runtime_dir = Some(PathBuf::from(next_value(args, &mut i, "--runtime-dir")?))
            }
            "--signature" => signature = Some(next_value(args, &mut i, "--signature")?),
            "--interval-ms" => {
                let raw = next_value(args, &mut i, "--interval-ms")?;
                let parsed: u64 = raw
                    .parse()
                    .map_err(|_| format!("invalid --interval-ms value: {raw}"))?;
                if !(MIN_INTERVAL_MS..=MAX_INTERVAL_MS).contains(&parsed) {
                    return Err(format!(
                        "--interval-ms must be in {MIN_INTERVAL_MS}..={MAX_INTERVAL_MS}"
                    ));
                }
                interval_ms = parsed;
            }
            "--log" => log = Some(PathBuf::from(next_value(args, &mut i, "--log")?)),
            "-h" | "--help" => usage(),
            other => return Err(format!("unknown compat-hypr argument: {other}")),
        }
        i += 1;
    }
    let runtime_dir = runtime_dir.ok_or_else(|| "missing --runtime-dir".to_string())?;
    let signature = signature.ok_or_else(|| "missing --signature".to_string())?;
    validate_signature(&signature)?;
    Ok(Options {
        runtime_dir,
        signature,
        interval_ms,
        log,
    })
}

struct Logger {
    file: Option<File>,
    written: usize,
}

impl Logger {
    fn new(path: Option<&Path>) -> Self {
        let file = path.and_then(|path| {
            OpenOptions::new()
                .create(true)
                .append(true)
                .mode(0o600)
                .open(path)
                .ok()
        });
        let written = file
            .as_ref()
            .and_then(|file| file.metadata().ok())
            .map(|meta| meta.len() as usize)
            .unwrap_or(0)
            .min(MAX_LOG_BYTES);
        Self { file, written }
    }

    fn log(&mut self, line: &str) {
        if self.written >= MAX_LOG_BYTES {
            return;
        }
        let clean: String = line
            .chars()
            .filter(|ch| !ch.is_control())
            .take(240)
            .collect();
        let mut text = clean;
        text.push('\n');
        let allowed = (MAX_LOG_BYTES - self.written).min(text.len());
        let mut cut = allowed;
        while cut > 0 && !text.is_char_boundary(cut) {
            cut -= 1;
        }
        if cut == 0 {
            return;
        }
        if let Some(file) = self.file.as_mut() {
            if file.write_all(&text.as_bytes()[..cut]).is_ok() {
                let _ = file.flush();
                self.written += cut;
            }
        } else {
            let _ = std::io::stderr().write_all(&text.as_bytes()[..cut]);
        }
    }
}

fn fetch_snapshot(runtime_dir: &Path) -> Result<Snapshot, &'static str> {
    let response = ctl::ctl_request_bounded(runtime_dir, "omarchy-state", CTL_TIMEOUT)?;
    hypr::parse_state_response(&response).map_err(|_| "parse_failed")
}

fn initial_snapshot(runtime_dir: &Path) -> Result<Snapshot, &'static str> {
    let mut last = "connect_failed";
    for attempt in 0..INITIAL_ATTEMPTS {
        match fetch_snapshot(runtime_dir) {
            Ok(snapshot) => return Ok(snapshot),
            Err(code) => last = code,
        }
        if attempt + 1 < INITIAL_ATTEMPTS {
            std::thread::sleep(INITIAL_RETRY);
        }
    }
    Err(last)
}

fn ensure_private_dir(path: &Path) -> Result<(), &'static str> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err("socket_dir_collision");
            }
            Ok(())
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {
            match fs::DirBuilder::new().mode(0o700).create(path) {
                Ok(()) => fs::set_permissions(path, fs::Permissions::from_mode(0o700))
                    .map_err(|_| "socket_dir_permissions_failed"),
                Err(err) if err.kind() == ErrorKind::AlreadyExists => {
                    let meta =
                        fs::symlink_metadata(path).map_err(|_| "socket_dir_inspect_failed")?;
                    if meta.file_type().is_symlink() || !meta.is_dir() {
                        Err("socket_dir_collision")
                    } else {
                        Ok(())
                    }
                }
                Err(_) => Err("socket_dir_create_failed"),
            }
        }
        Err(_) => Err("socket_dir_inspect_failed"),
    }
}

fn setup_socket_dir(signature: &str) -> Result<PathBuf, &'static str> {
    let xdg = env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .ok_or("missing_xdg_runtime_dir")?;
    if xdg.as_os_str().is_empty() || !xdg.is_absolute() {
        return Err("invalid_xdg_runtime_dir");
    }
    let hypr_dir = xdg.join("hypr");
    ensure_private_dir(&hypr_dir)?;
    let signature_dir = hypr_dir.join(signature);
    ensure_private_dir(&signature_dir)?;
    Ok(signature_dir)
}

fn bind_listener(path: &Path) -> Result<UnixListener, &'static str> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || meta.is_dir() {
                return Err("socket_path_collision");
            }
            fs::remove_file(path).map_err(|_| "stale_socket_unlink_failed")?;
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(_) => return Err("socket_path_inspect_failed"),
    }
    let listener = UnixListener::bind(path).map_err(|_| "socket_bind_failed")?;
    let setup = fs::set_permissions(path, fs::Permissions::from_mode(0o600)).and_then(|()| {
        listener
            .set_nonblocking(true)
            .map_err(std::io::Error::other)
    });
    if setup.is_err() {
        let _ = fs::remove_file(path);
        return Err("socket_setup_failed");
    }
    Ok(listener)
}

/// Accepted request-socket connection whose bytes have not yet formed a
/// complete request. Quickshell-style clients connect and write in separate
/// steps; an accepted socket is polled nonblocking instead of being dropped
/// when the first byte arrives later than one loop iteration.
struct PendingRequest {
    stream: UnixStream,
    buf: Vec<u8>,
    deadline: Instant,
    awaiting_drain: bool,
}

enum RequestRead {
    Complete,
    Pending,
    Oversized,
    Empty,
}

fn request_complete(buf: &[u8]) -> bool {
    if buf.iter().any(|byte| *byte < 0x20 || *byte == 0x7f) {
        return true;
    }
    if matches!(
        buf,
        b"j/status"
            | b"j/monitors"
            | b"j/workspaces"
            | b"j/clients"
            | b"j/activewindow"
            | b"j/activeworkspace"
            | b"j/layers"
            | b"j/instances"
            | b"j/cursorpos"
            | b"cursorpos"
            | b"j/devices"
            | b"reload"
            | b"configerrors"
    ) {
        return true;
    }
    if buf.starts_with(b"j/getoption ") {
        return true;
    }
    if buf.starts_with(b"getprop ") {
        return std::str::from_utf8(buf).is_ok_and(|text| text.split_whitespace().count() >= 3);
    }
    let Some(expression) = buf.strip_prefix(b"dispatch ") else {
        return false;
    };
    // A dispatch payload is complete only when its outer parentheses balance
    // at the end. This avoids ending early after an inner closing parenthesis
    // such as `hl.get_window("address:...")` if the request arrives split.
    let mut depth = 0i32;
    let mut in_string = false;
    for &byte in expression {
        if in_string {
            if byte == b'\\' {
                return true;
            }
            if byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth < 0 {
                    return true;
                }
            }
            _ => {}
        }
    }
    !in_string && depth == 0
}

fn pump_request(stream: &mut UnixStream, buf: &mut Vec<u8>) -> RequestRead {
    let mut chunk = [0u8; 512];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                if buf.len().saturating_add(n) > hypr::MAX_REQUEST_BYTES {
                    return RequestRead::Oversized;
                }
                buf.extend_from_slice(&chunk[..n]);
                if request_complete(buf) {
                    return RequestRead::Complete;
                }
            }
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) if err.kind() == ErrorKind::WouldBlock => return RequestRead::Pending,
            Err(_) => break,
        }
    }
    if buf.is_empty() {
        RequestRead::Empty
    } else {
        RequestRead::Complete
    }
}

fn safe_authority_error(response: &str) -> String {
    let line = response.lines().next().unwrap_or("").trim_end();
    if line.starts_with("err")
        && !line.is_empty()
        && line.len() <= 160
        && line.bytes().all(|byte| (0x20..=0x7e).contains(&byte))
    {
        line.to_string()
    } else {
        hypr::ERR_UNSUPPORTED.to_string()
    }
}

fn handle_request(
    request: Request,
    snapshot: &Snapshot,
    opts: &Options,
    logger: &mut Logger,
    immediate_poll: &mut bool,
) -> Option<String> {
    Some(match request {
        Request::Reload => return None,
        Request::Status => hypr::status_json(),
        Request::Monitors => match fetch_snapshot(&opts.runtime_dir) {
            Ok(live) => hypr::monitors_json(&live),
            Err(_) => {
                logger.log("event monitors_unavailable");
                "err monitors unavailable".to_string()
            }
        },
        Request::Workspaces => hypr::workspaces_json(snapshot),
        Request::Clients => hypr::clients_json(snapshot),
        Request::ActiveWindow => hypr::active_window_json(snapshot),
        Request::ActiveWorkspace => hypr::active_workspace_json(snapshot),
        Request::Layers => hypr::layers_json(snapshot),
        Request::Instances => hypr::instances_json(snapshot, &opts.signature),
        Request::CursorPosJson => hypr::cursorpos_json(snapshot),
        Request::CursorPosPlain => hypr::cursorpos_plain(snapshot),
        Request::GetOption(name) => match fetch_snapshot(&opts.runtime_dir) {
            Ok(live) => hypr::getoption_json(&live, &name).unwrap_or_else(|code| code.to_string()),
            Err(_) => {
                logger.log("event option_unavailable");
                "err option unavailable".to_string()
            }
        },
        Request::Devices => match fetch_snapshot(&opts.runtime_dir) {
            Ok(live) => hyprctl::devices_json(
                live.keymap_layout.as_deref(),
                live.keymap_variant.as_deref(),
            ),
            Err(_) => {
                logger.log("event devices_unavailable");
                "err devices unavailable".to_string()
            }
        },
        Request::GetProp { window, prop } => {
            hypr::getprop_response(snapshot, &window, prop).unwrap_or_else(|code| code.to_string())
        }
        Request::Dispatch(expression) => {
            if snapshot.locked {
                logger.log("event dispatch_locked");
                return Some("err locked".to_string());
            }
            let action = match hypr::parse_dispatch(&expression, snapshot) {
                Ok(action) => action,
                Err(code) => {
                    logger.log("event dispatch_invalid");
                    return Some(code.to_string());
                }
            };
            match action.authority_line() {
                None => {
                    logger.log("event dispatch_noop");
                    "ok".to_string()
                }
                Some(line) => match ctl::ctl_request_bounded(&opts.runtime_dir, &line, CTL_TIMEOUT)
                {
                    Ok(response) if response.starts_with("ok") => {
                        *immediate_poll = true;
                        logger.log("event dispatch_ok");
                        "ok".to_string()
                    }
                    Ok(response) => {
                        logger.log("event dispatch_rejected");
                        safe_authority_error(&response)
                    }
                    Err(_) => {
                        logger.log("event authority_error");
                        "authority unavailable".to_string()
                    }
                },
            }
        }
        Request::ConfigErrors => {
            match ctl::ctl_request_bounded(&opts.runtime_dir, "omarchy-configerrors", CTL_TIMEOUT) {
                Ok(response) => match hypr::parse_config_errors_response(&response) {
                    Ok(Some(text)) => {
                        logger.log("event configerrors_reported");
                        text
                    }
                    Ok(None) => String::new(),
                    Err(_) => {
                        logger.log("event configerrors_invalid");
                        "err configerrors invalid".to_string()
                    }
                },
                Err(_) => {
                    logger.log("event authority_error");
                    "err configerrors unavailable".to_string()
                }
            }
        }
        Request::Unknown => {
            logger.log("event request_unknown");
            "unknown request".to_string()
        }
        Request::Invalid => {
            logger.log("event request_invalid");
            hypr::ERR_INVALID.to_string()
        }
    })
}

fn write_response(stream: &mut UnixStream, response: &str) -> bool {
    let _ = stream.set_write_timeout(Some(REQUEST_WRITE_TIMEOUT));
    if stream.write_all(response.as_bytes()).is_err() {
        return false;
    }
    let _ = stream.flush();
    let _ = stream.shutdown(Shutdown::Write);
    true
}

struct PendingReload {
    client: UnixStream,
    authority: UnixStream,
    response: Vec<u8>,
    deadline: Instant,
}

fn start_reload(dir: &Path, mut client: UnixStream, log: &mut Logger) -> Option<PendingReload> {
    let connect = || -> Option<UnixStream> {
        let mut stream = UnixStream::connect(dir.join("ctl.sock")).ok()?;
        stream.set_write_timeout(Some(CTL_TIMEOUT)).ok()?;
        stream.write_all(b"omarchy-reload\n").ok()?;
        stream.shutdown(Shutdown::Write).ok()?;
        stream.set_nonblocking(true).ok()?;
        Some(stream)
    };
    let Some(authority) = connect() else {
        log.log("event authority_error");
        let _ = write_response(&mut client, "authority unavailable");
        return None;
    };
    Some(PendingReload {
        client,
        authority,
        response: Vec::new(),
        deadline: Instant::now() + RELOAD_CTL_TIMEOUT,
    })
}

fn pending_client_gone(client: &UnixStream) -> bool {
    let mut fds = [PollFd::new(client, PollFlags::empty())];
    let flags = PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL;
    match poll(&mut fds, Some(&Timespec::default())) {
        Ok(n) => n > 0 && fds[0].revents().intersects(flags),
        Err(_) => true,
    }
}

fn finish_reload(response: &str, logger: &mut Logger, immediate_poll: &mut bool) -> String {
    if !response.starts_with("ok") {
        let failed = response.starts_with("err reload committed_activation_failed");
        let events = [
            "event reload_rejected",
            "event reload_committed_activation_failed",
        ];
        logger.log(events[usize::from(failed)]);
        return safe_authority_error(response);
    }
    *immediate_poll = true;
    logger.log("event reload_ok");
    "ok".to_string()
}

fn service_pending_reload(
    pending: &mut Option<PendingReload>,
    logger: &mut Logger,
    immediate_poll: &mut bool,
) {
    let Some(state) = pending.as_mut() else {
        return;
    };
    if pending_client_gone(&state.client) {
        logger.log("event reload_client_disconnected");
        *pending = None;
        return;
    }
    let result = if Instant::now() >= state.deadline {
        Some(true)
    } else {
        let mut chunk = [0u8; 1024];
        loop {
            match state.authority.read(&mut chunk) {
                Ok(0) => break Some(false),
                Ok(n) => {
                    state.response.extend_from_slice(&chunk[..n]);
                    if state.response.len() > ctl::MAX_RESPONSE_BYTES {
                        break Some(true);
                    }
                }
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == ErrorKind::WouldBlock => break None,
                Err(_) => break Some(true),
            }
        }
    };
    let Some(failed) = result else {
        return;
    };
    let Some(mut state) = pending.take() else {
        return;
    };
    let text = (!failed)
        .then(|| std::str::from_utf8(&state.response).ok())
        .flatten();
    let response = match text {
        Some(text) => finish_reload(text, logger, immediate_poll),
        None => {
            logger.log("event authority_error");
            "authority unavailable".to_string()
        }
    };
    let _ = write_response(&mut state.client, &response);
}

fn process_request(
    mut stream: UnixStream,
    bytes: &[u8],
    snapshot: &Snapshot,
    opts: &Options,
    logger: &mut Logger,
    immediate_poll: &mut bool,
    pending: &mut Option<PendingReload>,
) -> Option<UnixStream> {
    let _ = stream.set_nonblocking(false);
    let request = classify_request(bytes);
    let Some(response) = handle_request(request, snapshot, opts, logger, immediate_poll) else {
        if pending.is_some() {
            logger.log("event reload_busy");
            let _ = write_response(&mut stream, "err reload busy");
        } else {
            *pending = start_reload(&opts.runtime_dir, stream, logger);
        }
        return None;
    };
    if write_response(&mut stream, &response) && stream.set_nonblocking(true).is_ok() {
        Some(stream)
    } else {
        None
    }
}

fn accept_request_clients(listener: &UnixListener, pending_requests: &mut Vec<PendingRequest>) {
    while pending_requests.len() < MAX_PENDING_REQUESTS {
        match listener.accept() {
            Ok((stream, _)) => {
                if stream.set_nonblocking(true).is_err() {
                    continue;
                }
                pending_requests.push(PendingRequest {
                    stream,
                    buf: Vec::new(),
                    deadline: Instant::now() + REQUEST_DEFER_TIMEOUT,
                    awaiting_drain: false,
                });
            }
            Err(err) if err.kind() == ErrorKind::WouldBlock => break,
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}

fn service_pending_requests(
    pending_requests: &mut Vec<PendingRequest>,
    snapshot: &Snapshot,
    opts: &Options,
    logger: &mut Logger,
    immediate_poll: &mut bool,
    pending: &mut Option<PendingReload>,
) {
    let now = Instant::now();
    let mut index = 0usize;
    while index < pending_requests.len() {
        if pending_requests[index].awaiting_drain {
            let mut probe = [0u8; 64];
            let closed = match pending_requests[index].stream.read(&mut probe) {
                Ok(0) => true,
                Ok(_) => false,
                Err(err) if err.kind() == ErrorKind::WouldBlock => {
                    now >= pending_requests[index].deadline
                }
                Err(err) if err.kind() == ErrorKind::Interrupted => false,
                Err(_) => true,
            };
            if closed {
                pending_requests.swap_remove(index);
            } else {
                index += 1;
            }
            continue;
        }
        let (progress, expired, empty) = {
            let entry = &mut pending_requests[index];
            let progress = pump_request(&mut entry.stream, &mut entry.buf);
            (progress, now >= entry.deadline, entry.buf.is_empty())
        };
        match progress {
            RequestRead::Pending if !expired => {
                index += 1;
                continue;
            }
            RequestRead::Pending | RequestRead::Empty if empty => {
                logger.log("event request_empty");
                pending_requests.swap_remove(index);
                continue;
            }
            RequestRead::Oversized => {
                let mut entry = pending_requests.swap_remove(index);
                logger.log("event request_invalid");
                let _ = entry.stream.set_nonblocking(false);
                let _ = write_response(&mut entry.stream, hypr::ERR_INVALID);
                continue;
            }
            _ => {}
        }
        let entry = pending_requests.swap_remove(index);
        if let Some(stream) = process_request(
            entry.stream,
            &entry.buf,
            snapshot,
            opts,
            logger,
            immediate_poll,
            pending,
        ) {
            pending_requests.push(PendingRequest {
                stream,
                buf: Vec::new(),
                deadline: now + RESPONSE_DRAIN_TIMEOUT,
                awaiting_drain: true,
            });
        }
        if *immediate_poll {
            break;
        }
    }
}

struct EventClient {
    stream: UnixStream,
    queue: Vec<u8>,
    offset: usize,
}

impl EventClient {
    fn new(stream: UnixStream) -> Option<Self> {
        stream.set_nonblocking(true).ok()?;
        Some(Self {
            stream,
            queue: Vec::new(),
            offset: 0,
        })
    }

    fn enqueue_line(&mut self, line: &str) -> bool {
        let pending = self.queue.len().saturating_sub(self.offset);
        let needed = line.len().saturating_add(1);
        if pending.saturating_add(needed) > MAX_EVENT_QUEUE_BYTES {
            return false;
        }
        self.queue.extend_from_slice(line.as_bytes());
        self.queue.push(b'\n');
        true
    }

    fn flush(&mut self) -> bool {
        loop {
            if self.offset >= self.queue.len() {
                self.queue.clear();
                self.offset = 0;
                break;
            }
            match self.stream.write(&self.queue[self.offset..]) {
                Ok(0) => return false,
                Ok(n) => {
                    self.offset += n;
                    if self.offset >= self.queue.len() {
                        self.queue.clear();
                        self.offset = 0;
                        break;
                    }
                }
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(_) => return false,
            }
        }
        if self.offset > 0 && self.offset * 2 >= self.queue.len() {
            self.queue.drain(..self.offset);
            self.offset = 0;
        }
        let mut probe = [0u8; 64];
        match self.stream.read(&mut probe) {
            Ok(0) => return false,
            Ok(_) => {}
            Err(err) if err.kind() == ErrorKind::WouldBlock => {}
            Err(err) if err.kind() == ErrorKind::Interrupted => {}
            Err(_) => return false,
        }
        true
    }
}

fn accept_event_clients(
    listener: &UnixListener,
    clients: &mut Vec<EventClient>,
    logger: &mut Logger,
) {
    for _ in 0..MAX_ACCEPTS_PER_ITERATION {
        match listener.accept() {
            Ok((stream, _)) => {
                if clients.len() < MAX_EVENT_CLIENTS {
                    if let Some(client) = EventClient::new(stream) {
                        clients.push(client);
                        logger.log(&format!("event event_client count={}", clients.len()));
                    }
                } else {
                    logger.log("event event_client_rejected");
                }
            }
            Err(err) if err.kind() == ErrorKind::WouldBlock => break,
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}

fn flush_event_clients(clients: &mut Vec<EventClient>, logger: &mut Logger) {
    let mut dropped = 0usize;
    let mut index = 0usize;
    while index < clients.len() {
        if clients[index].flush() {
            index += 1;
        } else {
            clients.swap_remove(index);
            dropped += 1;
        }
    }
    if dropped > 0 {
        logger.log(&format!("event event_clients_dropped count={dropped}"));
    }
}

fn broadcast_events(
    clients: &mut Vec<EventClient>,
    events: &[String],
    logger: &mut Logger,
    flush: bool,
) {
    let mut dropped = 0usize;
    let mut index = 0usize;
    while index < clients.len() {
        let mut ok = true;
        for event in events {
            if !clients[index].enqueue_line(event) {
                ok = false;
                break;
            }
        }
        if ok && (!flush || clients[index].flush()) {
            index += 1;
        } else {
            clients.swap_remove(index);
            dropped += 1;
        }
    }
    if dropped > 0 {
        logger.log(&format!("event event_clients_dropped count={dropped}"));
    }
}

fn apply_snapshot(
    next: Snapshot,
    snapshot: &mut Snapshot,
    clients: &mut Vec<EventClient>,
    flush_events: bool,
    logger: &mut Logger,
) {
    let events = if clients.is_empty() {
        Vec::new()
    } else {
        hypr::diff_events(snapshot, &next)
    };
    *snapshot = next;
    if !events.is_empty() {
        logger.log(&format!("event events count={}", events.len()));
        broadcast_events(clients, &events, logger, flush_events);
    }
}

fn poll_authority(
    runtime_dir: &Path,
    snapshot: &mut Snapshot,
    clients: &mut Vec<EventClient>,
    flush_events: bool,
    logger: &mut Logger,
    authority_down: &mut bool,
) {
    match fetch_snapshot(runtime_dir) {
        Ok(next) => {
            if *authority_down {
                logger.log("event authority_recovered");
                *authority_down = false;
            }
            apply_snapshot(next, snapshot, clients, flush_events, logger);
        }
        Err(_) => {
            if !*authority_down {
                logger.log("event authority_error");
                *authority_down = true;
            }
        }
    }
}

/// Poll one pending watch transaction. Returns `None` while pending, or
/// `Some(updated)` once it settles (updated=false on timeout/error).
fn service_watch(
    watch: &mut Option<ctl::WatchStream>,
    snapshot: &mut Snapshot,
    clients: &mut Vec<EventClient>,
    flush_events: bool,
    logger: &mut Logger,
    authority_down: &mut bool,
    now: Instant,
) -> Option<bool> {
    let state = watch.as_mut()?;
    let event = state.poll(now);
    match event {
        ctl::WatchEvent::Pending => None,
        ctl::WatchEvent::Ready(Ok(response)) => {
            *watch = None;
            match hypr::parse_state_response(&response) {
                Ok(next) => {
                    if *authority_down {
                        logger.log("event authority_recovered");
                        *authority_down = false;
                    }
                    apply_snapshot(next, snapshot, clients, flush_events, logger);
                    Some(true)
                }
                Err(_) => {
                    if !*authority_down {
                        logger.log("event authority_error");
                        *authority_down = true;
                    }
                    Some(false)
                }
            }
        }
        ctl::WatchEvent::Ready(Err(_)) => {
            *watch = None;
            if !*authority_down {
                logger.log("event authority_error");
                *authority_down = true;
            }
            Some(false)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn arm_watch(
    runtime_dir: &Path,
    watch: &mut Option<ctl::WatchStream>,
    snapshot: &Snapshot,
    logger: &mut Logger,
    authority_down: &mut bool,
    retry_at: &mut Instant,
    backoff: &mut Duration,
    base: Duration,
    now: Instant,
) {
    if watch.is_some() || now < *retry_at {
        return;
    }
    match ctl::WatchStream::start(runtime_dir, snapshot.generation, ctl::WATCH_TIMEOUT_MS, now) {
        Ok(stream) => {
            *watch = Some(stream);
            *backoff = base;
        }
        Err(_) => {
            if !*authority_down {
                logger.log("event authority_error");
                *authority_down = true;
            }
            *retry_at = now + *backoff;
            *backoff = (*backoff * 2).min(Duration::from_millis(MAX_WATCH_BACKOFF_MS));
        }
    }
}

fn schedule_watch_retry(retry_at: &mut Instant, backoff: &mut Duration, now: Instant) {
    *retry_at = now + *backoff;
    *backoff = (*backoff * 2).min(Duration::from_millis(MAX_WATCH_BACKOFF_MS));
}

fn poll_timeout(deadline: Option<Instant>, now: Instant) -> Duration {
    match deadline {
        Some(deadline) => deadline.saturating_duration_since(now),
        None => Duration::from_millis(1000),
    }
}

fn invoked_as_hyprctl() -> bool {
    env::args_os().next().is_some_and(|arg| {
        Path::new(&arg).file_name().and_then(|name| name.to_str()) == Some("hyprctl")
    })
}

fn shim_error(message: &str, code: i32) -> i32 {
    let mut text = hyprctl::bounded_text(
        &format!("pikes-compat-hypr: {message}"),
        hyprctl::MAX_ERROR_BYTES,
    );
    text.push('\n');
    let _ = std::io::stderr().write_all(text.as_bytes());
    code
}

fn shim_write_stdout(text: &str) -> Result<(), &'static str> {
    let mut out = std::io::stdout();
    out.write_all(text.as_bytes())
        .map_err(|_| "stdout_write_failed")?;
    if !text.ends_with('\n') {
        out.write_all(b"\n").map_err(|_| "stdout_write_failed")?;
    }
    out.flush().map_err(|_| "stdout_write_failed")
}

fn shim_dir(path: &Path) -> Result<(), &'static str> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => Err("socket_dir_collision"),
        Ok(_) => Ok(()),
        Err(err) if err.kind() == ErrorKind::NotFound => Err("socket_unavailable"),
        Err(_) => Err("socket_dir_inspect_failed"),
    }
}

fn shim_discover_instance(xdg: &Path) -> Result<String, &'static str> {
    let hypr_dir = xdg.join("hypr");
    shim_dir(&hypr_dir)?;
    let entries = fs::read_dir(&hypr_dir).map_err(|_| "instance_discovery_failed")?;
    let mut found: Option<String> = None;
    for (index, entry) in entries.enumerate() {
        if index >= 64 {
            return Err("instance_discovery_bounded");
        }
        let entry = entry.map_err(|_| "instance_discovery_failed")?;
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if validate_signature(&name).is_err() {
            continue;
        }
        let socket = entry.path().join(".socket.sock");
        let Ok(meta) = fs::symlink_metadata(&socket) else {
            continue;
        };
        if meta.file_type().is_symlink() || meta.is_dir() {
            continue;
        }
        if found.is_some() {
            return Err("instance_ambiguous");
        }
        found = Some(name);
    }
    found.ok_or("instance_unavailable")
}

fn shim_socket_path(instance: Option<&str>, discover: bool) -> Result<PathBuf, &'static str> {
    let xdg = env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .ok_or("missing_xdg_runtime_dir")?;
    if xdg.as_os_str().is_empty() || !xdg.is_absolute() {
        return Err("invalid_xdg_runtime_dir");
    }
    let env_signature = env::var("HYPRLAND_INSTANCE_SIGNATURE").ok();
    if let Some(signature) = env_signature.as_deref() {
        validate_signature(signature).map_err(|_| "invalid_hyprland_signature")?;
    }
    let signature = match instance {
        Some("0") => match env_signature.as_deref() {
            Some(signature) => signature.to_string(),
            None => shim_discover_instance(&xdg)?,
        },
        Some(name) => {
            validate_signature(name).map_err(|_| "invalid_instance")?;
            let current = match env_signature.as_deref() {
                Some(signature) => signature.to_string(),
                None => shim_discover_instance(&xdg)?,
            };
            if current != name {
                return Err("instance_mismatch");
            }
            name.to_string()
        }
        None => match env_signature.as_deref() {
            Some(signature) => signature.to_string(),
            None if discover => shim_discover_instance(&xdg)?,
            None => return Err("missing_hyprland_signature"),
        },
    };
    validate_signature(&signature).map_err(|_| "invalid_hyprland_signature")?;
    let hypr_dir = xdg.join("hypr");
    shim_dir(&hypr_dir)?;
    let signature_dir = hypr_dir.join(&signature);
    shim_dir(&signature_dir)?;
    let socket = signature_dir.join(".socket.sock");
    match fs::symlink_metadata(&socket) {
        Ok(meta) if meta.file_type().is_symlink() || meta.is_dir() => {
            return Err("socket_path_collision")
        }
        Ok(_) => {}
        Err(err) if err.kind() == ErrorKind::NotFound => return Err("socket_unavailable"),
        Err(_) => return Err("socket_path_inspect_failed"),
    }
    Ok(socket)
}

fn shim_request_bounded(
    path: &Path,
    request: &str,
    timeout: Duration,
    text: bool,
) -> Result<String, &'static str> {
    let mut stream = UnixStream::connect(path).map_err(|_| "socket_unavailable")?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|_| "socket_timeout_setup_failed")?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(|_| "socket_timeout_setup_failed")?;
    stream
        .write_all(request.as_bytes())
        .map_err(|_| "socket_write_failed")?;
    stream
        .shutdown(Shutdown::Write)
        .map_err(|_| "socket_shutdown_failed")?;
    let mut out = Vec::new();
    let mut limited = Read::take(
        &mut stream,
        (hyprctl::MAX_RESPONSE_BYTES as u64).saturating_add(1),
    );
    limited
        .read_to_end(&mut out)
        .map_err(|_| "socket_read_failed")?;
    if out.len() > hyprctl::MAX_RESPONSE_BYTES {
        return Err("response_too_large");
    }
    if !text {
        if out.is_empty() {
            return Err("response_empty");
        }
        if out.iter().any(|byte| *byte < 0x20 || *byte == 0x7f) {
            return Err("response_invalid");
        }
    } else if out
        .iter()
        .any(|byte| *byte != b'\n' && (*byte < 0x20 || *byte == 0x7f))
    {
        return Err("response_invalid");
    }
    String::from_utf8(out).map_err(|_| "response_invalid")
}

fn shim_eval_socket_path() -> Result<PathBuf, &'static str> {
    let xdg = env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .ok_or("missing_xdg_runtime_dir")?;
    if xdg.as_os_str().is_empty() || !xdg.is_absolute() {
        return Err("invalid_xdg_runtime_dir");
    }
    shim_dir(&xdg)?;
    let socket = xdg.join(EVAL_SOCKET_NAME);
    match fs::symlink_metadata(&socket) {
        Ok(meta)
            if meta.file_type().is_symlink() || meta.is_dir() || !meta.file_type().is_socket() =>
        {
            return Err("socket_path_collision");
        }
        Ok(_) => {}
        Err(err) if err.kind() == ErrorKind::NotFound => return Err("socket_unavailable"),
        Err(_) => return Err("socket_path_inspect_failed"),
    }
    Ok(socket)
}

fn shim_eval_request(path: &Path, request: &str) -> Result<String, &'static str> {
    let mut stream = UnixStream::connect(path).map_err(|_| "socket_unavailable")?;
    stream
        .set_read_timeout(Some(EVAL_SHIM_TIMEOUT))
        .map_err(|_| "socket_timeout_setup_failed")?;
    stream
        .set_write_timeout(Some(EVAL_SHIM_TIMEOUT))
        .map_err(|_| "socket_timeout_setup_failed")?;
    stream
        .write_all(request.as_bytes())
        .map_err(|_| "socket_write_failed")?;
    stream
        .shutdown(Shutdown::Write)
        .map_err(|_| "socket_shutdown_failed")?;
    let mut out = Vec::new();
    let mut limited = Read::take(
        &mut stream,
        (MAX_EVAL_RESPONSE_BYTES as u64).saturating_add(1),
    );
    limited
        .read_to_end(&mut out)
        .map_err(|_| "socket_read_failed")?;
    if out.len() > MAX_EVAL_RESPONSE_BYTES {
        return Err("response_too_large");
    }
    let text = String::from_utf8(out).map_err(|_| "response_invalid")?;
    let trimmed = text.trim_end_matches('\n');
    if trimmed.is_empty() || trimmed.bytes().any(|byte| !(0x20..=0x7e).contains(&byte)) {
        return Err("response_invalid");
    }
    Ok(trimmed.to_string())
}

fn shim_request(path: &Path, request: &str) -> Result<String, &'static str> {
    shim_request_bounded(path, request, CTL_TIMEOUT, false)
}

fn shim_request_text(path: &Path, request: &str) -> Result<String, &'static str> {
    shim_request_bounded(path, request, CTL_TIMEOUT, true)
}

fn shim_uses_adapter(instance: Option<&str>) -> bool {
    instance.is_some() || env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
}

fn shim_authority_snapshot() -> Result<Snapshot, String> {
    let xdg = env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .ok_or_else(|| "missing_xdg_runtime_dir".to_string())?;
    if xdg.as_os_str().is_empty() || !xdg.is_absolute() {
        return Err("invalid_xdg_runtime_dir".to_string());
    }
    fetch_snapshot(&xdg).map_err(|_| "authority unavailable".to_string())
}

fn shim_getoption(path: Option<&Path>, option: hyprctl::OptionName) -> Result<String, String> {
    let Some(path) = path else {
        let snapshot = shim_authority_snapshot()?;
        return hypr::getoption_json(&snapshot, option.canonical())
            .map_err(|code| code.to_string());
    };
    let request = format!("j/getoption {}", option.canonical());
    let response = shim_request(path, &request).map_err(|code| code.to_string())?;
    if response.starts_with('{') && response.ends_with('}') {
        Ok(response)
    } else {
        Err(format!(
            "getoption rejected: {}",
            hyprctl::bounded_text(&response, 160)
        ))
    }
}

fn execute_shim(command: hyprctl::Command, instance: Option<&str>) -> Result<String, String> {
    let resolve =
        |discover: bool| shim_socket_path(instance, discover).map_err(|code| code.to_string());
    let validate_instance = || -> Result<(), String> {
        if instance.is_some() {
            resolve(true)?;
        }
        Ok(())
    };
    match command {
        hyprctl::Command::GetOption(option) => {
            let path = if shim_uses_adapter(instance) {
                Some(resolve(false)?)
            } else {
                None
            };
            shim_getoption(path.as_deref(), option)
        }
        hyprctl::Command::Batch(options) => {
            let path = if shim_uses_adapter(instance) {
                Some(resolve(false)?)
            } else {
                None
            };
            let snapshot = if path.is_none() {
                Some(shim_authority_snapshot()?)
            } else {
                None
            };
            let mut chunks = Vec::with_capacity(options.len());
            for option in options {
                if let Some(snapshot) = snapshot.as_ref() {
                    chunks.push(
                        hypr::getoption_json(snapshot, option.canonical())
                            .map_err(|code| code.to_string())?,
                    );
                } else {
                    chunks.push(shim_getoption(path.as_deref(), option)?);
                }
            }
            Ok(hyprctl::batch_json(&chunks))
        }
        hyprctl::Command::PluginList => {
            validate_instance()?;
            Ok("[]".to_string())
        }
        hyprctl::Command::BatchDispatch(expressions) => {
            let path = resolve(false)?;
            let mut lines = Vec::with_capacity(expressions.len());
            for expression in expressions {
                let request = format!("dispatch {expression}");
                match shim_request(&path, &request) {
                    Ok(response) if response == "ok" => lines.push("ok".to_string()),
                    Ok(response) => {
                        let bounded = hyprctl::bounded_text(&response, 160);
                        lines.push(if bounded.is_empty() {
                            "error".to_string()
                        } else {
                            bounded
                        });
                    }
                    Err(code) => lines.push(format!(
                        "authority error: {}",
                        hyprctl::bounded_text(code, 80)
                    )),
                }
            }
            Ok(lines.join("\n"))
        }
        hyprctl::Command::GetProp { window, prop } => {
            let path = resolve(false)?;
            let request = format!("getprop {window} {}", prop.token());
            let response = shim_request(&path, &request).map_err(|code| code.to_string())?;
            if hyprctl::opacity_prop_response_ok(&response) {
                Ok(response)
            } else {
                Err(format!(
                    "getprop rejected: {}",
                    hyprctl::bounded_text(&response, 160)
                ))
            }
        }
        hyprctl::Command::Devices => {
            if shim_uses_adapter(instance) {
                let path = resolve(false)?;
                let response = shim_request(&path, "j/devices").map_err(|code| code.to_string())?;
                if response.starts_with('{') && response.ends_with('}') {
                    Ok(response)
                } else {
                    Err(format!(
                        "devices rejected: {}",
                        hyprctl::bounded_text(&response, 160)
                    ))
                }
            } else {
                let snapshot = shim_authority_snapshot()?;
                Ok(hyprctl::devices_json(
                    snapshot.keymap_layout.as_deref(),
                    snapshot.keymap_variant.as_deref(),
                ))
            }
        }
        hyprctl::Command::Query(query) => {
            let path = resolve(matches!(query, hyprctl::Query::Instances))?;
            let response =
                shim_request(&path, query.socket_request()).map_err(|code| code.to_string())?;
            if response.starts_with('{') || response.starts_with('[') {
                Ok(response)
            } else {
                Err(format!(
                    "query rejected: {}",
                    hyprctl::bounded_text(&response, 160)
                ))
            }
        }
        hyprctl::Command::CursorPos { json } => {
            let path = resolve(false)?;
            let request = if json { "j/cursorpos" } else { "cursorpos" };
            let response = shim_request(&path, request).map_err(|code| code.to_string())?;
            if hyprctl::cursorpos_response_ok(&response, json) {
                Ok(response)
            } else {
                Err(format!(
                    "cursorpos rejected: {}",
                    hyprctl::bounded_text(&response, 160)
                ))
            }
        }
        hyprctl::Command::Dispatch(expression) => {
            let path = resolve(false)?;
            let request = format!("dispatch {expression}");
            let response = shim_request(&path, &request).map_err(|code| code.to_string())?;
            if response == "ok" {
                Ok(response)
            } else {
                Err(format!(
                    "dispatch rejected: {}",
                    hyprctl::bounded_text(&response, 160)
                ))
            }
        }
        hyprctl::Command::WorkspaceMode { workspace, mode } => {
            let path = shim_eval_socket_path().map_err(|code| code.to_string())?;
            let request = format!("workspace_mode {workspace} {}\n", mode.as_str());
            let response = shim_eval_request(&path, &request).map_err(|code| code.to_string())?;
            if response == "ok" {
                Ok(String::new())
            } else {
                Err(format!(
                    "eval rejected: {}",
                    hyprctl::bounded_text(&response, 160)
                ))
            }
        }
        hyprctl::Command::Reload => {
            let path = resolve(false)?;
            let response = shim_request_bounded(&path, "reload", RELOAD_SHIM_TIMEOUT, false)
                .map_err(|code| code.to_string())?;
            if response == "ok" {
                Ok(response)
            } else {
                let reason = response
                    .strip_prefix("err reload ")
                    .or_else(|| response.strip_prefix("err "))
                    .unwrap_or(&response);
                if reason == "committed_activation_failed" {
                    Err("reload committed_activation_failed".to_string())
                } else {
                    Err(format!(
                        "reload rejected: {}",
                        hyprctl::bounded_text(reason, 160)
                    ))
                }
            }
        }
        hyprctl::Command::ConfigErrors => {
            let path = resolve(false)?;
            let response =
                shim_request_text(&path, "configerrors").map_err(|code| code.to_string())?;
            if let Some(rest) = response.strip_prefix("err ") {
                Err(format!(
                    "configerrors rejected: {}",
                    hyprctl::bounded_text(rest, 160)
                ))
            } else {
                Ok(response)
            }
        }
    }
}

fn run_hyprctl_shim() -> i32 {
    let args = match env::args_os()
        .skip(1)
        .map(|arg| arg.into_string().map_err(|_| ()))
        .collect::<Result<Vec<_>, _>>()
    {
        Ok(args) => args,
        Err(_) => return shim_error("invalid argument encoding", 2),
    };
    let (instance, command) = match hyprctl::parse_invocation(&args) {
        Ok(parsed) => parsed,
        Err(err) => return shim_error(err.message(), 2),
    };
    match execute_shim(command, instance.as_deref()) {
        Ok(output) if output.is_empty() => 0,
        Ok(output) => match shim_write_stdout(&output) {
            Ok(()) => 0,
            Err(err) => shim_error(err, 1),
        },
        Err(message) => shim_error(&message, 1),
    }
}

fn main() {
    let code = if invoked_as_hyprctl() {
        run_hyprctl_shim()
    } else {
        run_main()
    };
    std::process::exit(code);
}

fn run_main() -> i32 {
    let args: Vec<String> = env::args().skip(1).collect();
    let opts = match parse_options(&args) {
        Ok(opts) => opts,
        Err(err) => {
            eprintln!("compat-hypr: {err}");
            usage();
        }
    };
    let mut logger = Logger::new(opts.log.as_deref());
    let mut snapshot = match initial_snapshot(&opts.runtime_dir) {
        Ok(snapshot) => snapshot,
        Err(code) => {
            logger.log(&format!("event initial_state_error code={code}"));
            return 1;
        }
    };
    let socket_dir = match setup_socket_dir(&opts.signature) {
        Ok(dir) => dir,
        Err(code) => {
            logger.log(&format!("event socket_dir_error code={code}"));
            return 1;
        }
    };
    let request_listener = match bind_listener(&socket_dir.join(".socket.sock")) {
        Ok(listener) => listener,
        Err(code) => {
            logger.log(&format!("event request_socket_error code={code}"));
            return 1;
        }
    };
    let event_listener = match bind_listener(&socket_dir.join(".socket2.sock")) {
        Ok(listener) => listener,
        Err(code) => {
            logger.log(&format!("event event_socket_error code={code}"));
            return 1;
        }
    };
    let mut clients: Vec<EventClient> = Vec::new();
    let mut pending_requests: Vec<PendingRequest> = Vec::new();
    let mut authority_down = false;
    let mut immediate_poll = false;
    let mut pending: Option<PendingReload> = None;
    let base_interval = Duration::from_millis(opts.interval_ms);
    let mut backoff = base_interval;
    let mut retry_at = Instant::now();
    let mut watch: Option<ctl::WatchStream> = None;
    logger.log("event ready");
    loop {
        arm_watch(
            &opts.runtime_dir,
            &mut watch,
            &snapshot,
            &mut logger,
            &mut authority_down,
            &mut retry_at,
            &mut backoff,
            base_interval,
            Instant::now(),
        );
        let now = Instant::now();
        let mut deadline: Option<Instant> = None;
        let mut consider = |candidate: Instant| {
            deadline = Some(deadline.map_or(candidate, |current| current.min(candidate)));
        };
        if let Some(state) = watch.as_ref() {
            consider(state.deadline());
        } else {
            consider(retry_at);
        }
        if let Some(state) = pending.as_ref() {
            consider(state.deadline);
        }
        for request in &pending_requests {
            consider(request.deadline);
        }
        let timeout = poll_timeout(deadline, now);
        let timespec = Timespec::try_from(timeout).unwrap_or_default();
        let mut pfds: Vec<PollFd<'_>> = Vec::new();
        pfds.push(PollFd::new(&request_listener, PollFlags::IN));
        pfds.push(PollFd::new(&event_listener, PollFlags::IN));
        if let Some(state) = watch.as_ref() {
            pfds.push(PollFd::new(state.stream(), PollFlags::IN));
        }
        if let Some(state) = pending.as_ref() {
            pfds.push(PollFd::new(&state.authority, PollFlags::IN));
            pfds.push(PollFd::new(&state.client, PollFlags::empty()));
        }
        for request in &pending_requests {
            pfds.push(PollFd::new(&request.stream, PollFlags::IN));
        }
        match poll(&mut pfds, Some(&timespec)) {
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => continue,
            Err(_) => {}
        }
        drop(pfds);
        if !immediate_poll {
            accept_event_clients(&event_listener, &mut clients, &mut logger);
        }
        let now = Instant::now();
        // Apply authority state changes and queue their events before serving
        // requests. A response can then never describe a window or workspace
        // that a later event in this same iteration removes.
        let flush_events = !pending_requests
            .iter()
            .any(|request| request.awaiting_drain);
        if !immediate_poll {
            if let Some(updated) = service_watch(
                &mut watch,
                &mut snapshot,
                &mut clients,
                flush_events,
                &mut logger,
                &mut authority_down,
                now,
            ) {
                retry_at = now;
                if updated {
                    backoff = base_interval;
                } else {
                    schedule_watch_retry(&mut retry_at, &mut backoff, now);
                }
            }
        }
        accept_request_clients(&request_listener, &mut pending_requests);
        service_pending_requests(
            &mut pending_requests,
            &snapshot,
            &opts,
            &mut logger,
            &mut immediate_poll,
            &mut pending,
        );
        service_pending_reload(&mut pending, &mut logger, &mut immediate_poll);
        if immediate_poll {
            // Preserve synchronous cached-state refresh after a local command;
            // cancel the pending watch and re-arm from the new generation.
            watch = None;
            let flush_events = !pending_requests
                .iter()
                .any(|request| request.awaiting_drain);
            poll_authority(
                &opts.runtime_dir,
                &mut snapshot,
                &mut clients,
                flush_events,
                &mut logger,
                &mut authority_down,
            );
            immediate_poll = false;
            retry_at = now;
            backoff = base_interval;
        }
        if !pending_requests
            .iter()
            .any(|request| request.awaiting_drain)
        {
            flush_event_clients(&mut clients, &mut logger);
        }
    }
}
