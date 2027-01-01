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

use std::collections::BTreeMap;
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
use rustix::net::listen;
use rustix::net::sockopt::{set_socket_send_buffer_size, socket_peercred};

const DEFAULT_INTERVAL_MS: u64 = 100;
const MIN_INTERVAL_MS: u64 = 20;
const MAX_INTERVAL_MS: u64 = 1000;
// Bounded admission/receive/settle deadlines for request clients. These are
// deliberately short: a stalled client cannot occupy a slot or delay a
// healthy client indefinitely. Request framing matches Hyprland's
// `CUnixPeer::readRequest()`: readable bytes are drained to EAGAIN/EOF and
// the accumulated bytes are the request, with no command-boundary guessing.
const REQUEST_RECEIVE_TIMEOUT: Duration = Duration::from_millis(500);
const RESPONSE_WRITE_TIMEOUT: Duration = Duration::from_millis(1000);
const RESPONSE_DRAIN_TIMEOUT: Duration = Duration::from_millis(250);
// Narrow, per-peer-pid bounded consistency hold for the Quickshell phantom
// toplevel ordering race. It is never extended by overlapping requests and
// never delays an event subscriber belonging to a different process.
const CONSISTENCY_HOLD_TIMEOUT: Duration = Duration::from_millis(250);
// Active request/event connection ceilings, backed by an explicit kernel
// listen backlog so a legitimate connect burst waits in the kernel instead
// of being rejected by a tiny fixed accept ceiling.
const REQUEST_LISTEN_BACKLOG: i32 = 256;
const EVENT_LISTEN_BACKLOG: i32 = 32;
const MAX_REQUEST_CLIENTS: usize = 128;
const MAX_REQUEST_READ_BYTES_PER_ITERATION: usize = 1024;
const MAX_REQUEST_WRITE_BYTES_PER_ITERATION: usize = 16 * 1024;
const MAX_REQUEST_HANDLERS_PER_ITERATION: usize = 4;
const MAX_RESPONSE_BYTES: usize = 256 * 1024;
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
const MAX_EVENT_WRITE_BYTES_PER_ITERATION: usize = 16 * 1024;
const EVENT_WRITE_STALL_TIMEOUT: Duration = Duration::from_millis(2000);
// Keep kernel send buffering bounded per accepted compatibility socket so a
// slow reader's backpressure reaches the explicit bounded queues promptly.
const SOCKET_SEND_BUFFER_BYTES: usize = 4096;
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

fn write_instance_lock(dir: &Path, pid: u32) -> Result<(), &'static str> {
    if pid == 0 {
        return Err("invalid_authority_pid");
    }
    let path = dir.join("hyprland.lock");
    fs::write(&path, format!("{pid}\n")).map_err(|_| "instance_lock_write_failed")?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|_| "instance_lock_permissions_failed")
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

fn bind_listener(path: &Path, backlog: i32) -> Result<UnixListener, &'static str> {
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
    let setup = listen(&listener, backlog)
        .map_err(std::io::Error::other)
        .and_then(|()| fs::set_permissions(path, fs::Permissions::from_mode(0o600)))
        .and_then(|()| {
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

fn stream_peer_pid(stream: &UnixStream) -> Option<u32> {
    socket_peercred(stream)
        .ok()
        .and_then(|cred| u32::try_from(cred.pid.as_raw_pid()).ok())
        .filter(|pid| *pid != 0)
}

fn bound_socket_send_buffer(stream: &UnixStream) {
    let _ = set_socket_send_buffer_size(stream, SOCKET_SEND_BUFFER_BYTES);
}

/// Check whether a nonblocking request socket still has readable bytes. This
/// distinguishes a request that exhausted the per-iteration read budget from
/// a socket drained to EAGAIN (the Hyprland request boundary).
fn socket_has_pending_bytes(stream: &UnixStream) -> bool {
    let mut fds = [PollFd::new(stream, PollFlags::IN)];
    loop {
        match poll(&mut fds, Some(&Timespec::default())) {
            Ok(n) if n > 0 => {
                return fds[0]
                    .revents()
                    .intersects(PollFlags::IN | PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL)
            }
            Ok(_) => return false,
            Err(rustix::io::Errno::INTR) => continue,
            Err(_) => return false,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct ConsistencyHold {
    deadline: Instant,
    outstanding: usize,
}

fn register_consistency_hold(holds: &mut BTreeMap<u32, ConsistencyHold>, pid: u32, now: Instant) {
    let entry = holds.entry(pid).or_insert(ConsistencyHold {
        deadline: now + CONSISTENCY_HOLD_TIMEOUT,
        outstanding: 0,
    });
    // Overlapping requests from the same peer never extend the bounded hold.
    entry.outstanding = entry.outstanding.saturating_add(1);
}

fn release_consistency_hold(holds: &mut BTreeMap<u32, ConsistencyHold>, pid: Option<u32>) {
    let Some(pid) = pid else {
        return;
    };
    let remove = match holds.get_mut(&pid) {
        Some(entry) => {
            entry.outstanding = entry.outstanding.saturating_sub(1);
            entry.outstanding == 0
        }
        None => false,
    };
    if remove {
        holds.remove(&pid);
    }
}

fn active_consistency_hold(
    holds: &BTreeMap<u32, ConsistencyHold>,
    pid: Option<u32>,
    now: Instant,
) -> bool {
    let Some(pid) = pid else {
        return false;
    };
    holds.get(&pid).is_some_and(|hold| now < hold.deadline)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RequestPhase {
    Reading,
    Ready,
    Writing,
    Draining,
}

/// One nonblocking request-socket state machine. A connection receives at most
/// one bounded request, queues one bounded response, writes it under POLLOUT
/// readiness and then drains briefly until the peer closes or a fixed deadline
/// expires. Incomplete requests and pending responses are separate states so a
/// slow reader never blocks reads, handlers or event subscribers.
struct RequestClient {
    id: u64,
    stream: UnixStream,
    peer_pid: Option<u32>,
    phase: RequestPhase,
    buf: Vec<u8>,
    accepted_at: Instant,
    read_closed: bool,
    response: Vec<u8>,
    write_offset: usize,
    response_deadline: Instant,
    drain_deadline: Instant,
    hold_registered: bool,
}

impl RequestClient {
    fn new(id: u64, stream: UnixStream, peer_pid: Option<u32>, now: Instant) -> Self {
        Self {
            id,
            stream,
            peer_pid,
            phase: RequestPhase::Reading,
            buf: Vec::new(),
            accepted_at: now,
            read_closed: false,
            response: Vec::new(),
            write_offset: 0,
            response_deadline: now + REQUEST_RECEIVE_TIMEOUT,
            drain_deadline: now + RESPONSE_DRAIN_TIMEOUT,
            hold_registered: false,
        }
    }

    fn next_deadline(&self, now: Instant) -> Instant {
        match self.phase {
            RequestPhase::Reading => self.accepted_at + REQUEST_RECEIVE_TIMEOUT,
            RequestPhase::Ready => now,
            RequestPhase::Writing => self.response_deadline,
            RequestPhase::Draining => self.drain_deadline,
        }
    }

    fn queue_response(
        &mut self,
        response: &str,
        now: Instant,
        holds: &mut BTreeMap<u32, ConsistencyHold>,
        register_hold: bool,
    ) {
        let bounded = if response.len() > MAX_RESPONSE_BYTES {
            "err response too large"
        } else {
            response
        };
        self.response.clear();
        self.response.extend_from_slice(bounded.as_bytes());
        self.write_offset = 0;
        self.response_deadline = now + RESPONSE_WRITE_TIMEOUT;
        if register_hold {
            if let Some(pid) = self.peer_pid {
                register_consistency_hold(holds, pid, now);
                self.hold_registered = true;
            }
        }
        if self.response.is_empty() {
            let _ = self.stream.shutdown(Shutdown::Write);
            self.phase = RequestPhase::Draining;
            self.drain_deadline = now + RESPONSE_DRAIN_TIMEOUT;
        } else {
            self.phase = RequestPhase::Writing;
        }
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

fn monitor_response(runtime_dir: &Path, logger: &mut Logger, plain: Option<bool>) -> String {
    match fetch_snapshot(runtime_dir) {
        Ok(live) => match plain {
            Some(all) => hypr::monitors_plain(&live, all),
            None => hypr::monitors_json(&live),
        },
        Err(_) => {
            logger.log("event monitors_unavailable");
            "err monitors unavailable".to_string()
        }
    }
}

fn devices_response(runtime_dir: &Path, logger: &mut Logger, plain: bool) -> String {
    match fetch_snapshot(runtime_dir) {
        Ok(live) => {
            let (layout, variant) = (
                live.keymap_layout.as_deref(),
                live.keymap_variant.as_deref(),
            );
            if plain {
                hyprctl::devices_plain(layout, variant)
            } else {
                hyprctl::devices_json(layout, variant)
            }
        }
        Err(_) => {
            logger.log("event devices_unavailable");
            "err devices unavailable".to_string()
        }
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
        Request::Monitors => monitor_response(&opts.runtime_dir, logger, None),
        Request::MonitorsPlain { all } => monitor_response(&opts.runtime_dir, logger, Some(all)),
        Request::Workspaces => hypr::workspaces_json(snapshot),
        Request::Clients => hypr::clients_json(snapshot),
        Request::ActiveWindow => hypr::active_window_json(snapshot),
        Request::ActiveWindowPlain => hypr::active_window_plain(snapshot),
        Request::ActiveWorkspace => hypr::active_workspace_json(snapshot),
        Request::Layers => hypr::layers_json(snapshot),
        Request::Instances => hypr::instances_json(snapshot, &opts.signature),
        Request::CursorPosJson => hypr::cursorpos_json(snapshot),
        Request::CursorPosPlain => hypr::cursorpos_plain(snapshot),
        Request::GetOption(name) => match fetch_snapshot(&opts.runtime_dir) {
            Ok(live) => hypr::getoption_json(&live, &name).unwrap_or_else(|code| code.to_string()),
            Err(code) => {
                logger.log(&format!("event option_unavailable reason={code}"));
                "err option unavailable".to_string()
            }
        },
        Request::Devices => devices_response(&opts.runtime_dir, logger, false),
        Request::DevicesPlain => devices_response(&opts.runtime_dir, logger, true),
        Request::PluginList { json } => {
            if json {
                "[]".to_string()
            } else {
                "no plugins loaded".to_string()
            }
        }
        Request::Locked { json } => {
            if json {
                format!("{{\"locked\":{}}}", snapshot.locked)
            } else if snapshot.locked {
                "true".to_string()
            } else {
                "false".to_string()
            }
        }
        Request::GetProp { window, prop } => {
            hypr::getprop_response(snapshot, &window, prop).unwrap_or_else(|code| code.to_string())
        }
        Request::Dispatch(expression) => {
            let action = match hypr::parse_dispatch(&expression, snapshot) {
                Ok(action) => action,
                Err(_) if snapshot.locked => {
                    logger.log("event dispatch_locked");
                    return Some("err locked".to_string());
                }
                Err(code) => {
                    logger.log("event dispatch_invalid");
                    return Some(code.to_string());
                }
            };
            // Only the exact stock shell-launcher dispatch may reach the
            // authority while locked; the authority permits it solely for
            // Lost-lock recovery and still requires authenticated takeover.
            if snapshot.locked && action != hypr::DispatchAction::LaunchShellLauncher {
                logger.log("event dispatch_locked");
                return Some("err locked".to_string());
            }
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

struct PendingReload {
    client: RequestClient,
    authority: UnixStream,
    response: Vec<u8>,
    deadline: Instant,
}

fn start_reload(
    dir: &Path,
    client: RequestClient,
    log: &mut Logger,
) -> Result<PendingReload, Box<RequestClient>> {
    let connect = || -> Option<UnixStream> {
        let mut stream = UnixStream::connect(dir.join("ctl.sock")).ok()?;
        stream.set_write_timeout(Some(CTL_TIMEOUT)).ok()?;
        stream.write_all(b"omarchy-reload\n").ok()?;
        stream.shutdown(Shutdown::Write).ok()?;
        stream.set_nonblocking(true).ok()?;
        Some(stream)
    };
    match connect() {
        Some(authority) => Ok(PendingReload {
            client,
            authority,
            response: Vec::new(),
            deadline: Instant::now() + RELOAD_CTL_TIMEOUT,
        }),
        None => {
            log.log("event authority_error");
            Err(Box::new(client))
        }
    }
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
    pending_requests: &mut Vec<RequestClient>,
    holds: &mut BTreeMap<u32, ConsistencyHold>,
    logger: &mut Logger,
    immediate_poll: &mut bool,
    now: Instant,
) {
    let Some(state) = pending.as_mut() else {
        return;
    };
    if pending_client_gone(&state.client.stream) {
        logger.log("event reload_client_disconnected");
        *pending = None;
        return;
    }
    let result = if now >= state.deadline {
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
    state.client.queue_response(&response, now, holds, false);
    pending_requests.push(state.client);
}

fn reject_request_overload(mut stream: UnixStream, logger: &mut Logger) {
    let _ = stream.set_nonblocking(true);
    let _ = stream.write_all(b"err overloaded");
    let _ = stream.shutdown(Shutdown::Write);
    logger.log("event request_overload_rejected");
}

fn evict_victim_index(clients: &[RequestClient]) -> Option<usize> {
    let mut victim: Option<(usize, Instant)> = None;
    for (index, client) in clients.iter().enumerate() {
        let silent = client.buf.is_empty() && !socket_has_pending_bytes(&client.stream);
        if client.phase == RequestPhase::Reading
            && silent
            && victim.is_none_or(|(_, at)| client.accepted_at < at)
        {
            victim = Some((index, client.accepted_at));
        }
    }
    if let Some((index, _)) = victim {
        return Some(index);
    }
    for (index, client) in clients.iter().enumerate() {
        if client.phase == RequestPhase::Draining
            && victim.is_none_or(|(_, at)| client.accepted_at < at)
        {
            victim = Some((index, client.accepted_at));
        }
    }
    victim.map(|(index, _)| index)
}

fn accept_request_clients(
    listener: &UnixListener,
    clients: &mut Vec<RequestClient>,
    next_id: &mut u64,
    holds: &mut BTreeMap<u32, ConsistencyHold>,
    logger: &mut Logger,
    now: Instant,
) {
    for _ in 0..MAX_ACCEPTS_PER_ITERATION {
        match listener.accept() {
            Ok((stream, _)) => {
                if stream.set_nonblocking(true).is_err() {
                    continue;
                }
                bound_socket_send_buffer(&stream);
                let peer_pid = stream_peer_pid(&stream);
                if clients.len() >= MAX_REQUEST_CLIENTS {
                    if let Some(index) = evict_victim_index(clients) {
                        let old = clients.swap_remove(index);
                        if old.hold_registered {
                            release_consistency_hold(holds, old.peer_pid);
                        }
                        logger.log("event request_evicted reason=connection_ceiling");
                    } else {
                        reject_request_overload(stream, logger);
                        continue;
                    }
                }
                let id = *next_id;
                *next_id = next_id.saturating_add(1);
                clients.push(RequestClient::new(id, stream, peer_pid, now));
            }
            Err(err) if err.kind() == ErrorKind::WouldBlock => break,
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}

fn service_request_drains(
    clients: &mut Vec<RequestClient>,
    flags: &BTreeMap<u64, PollFlags>,
    holds: &mut BTreeMap<u32, ConsistencyHold>,
    now: Instant,
    logger: &mut Logger,
) {
    let mut index = 0usize;
    while index < clients.len() {
        if clients[index].phase != RequestPhase::Draining {
            index += 1;
            continue;
        }
        let id = clients[index].id;
        let revents = flags.get(&id).copied().unwrap_or(PollFlags::empty());
        let mut remove = false;
        let mut timed_out = false;
        if revents.intersects(PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL) {
            remove = true;
        } else if revents.contains(PollFlags::IN) {
            let mut probe = [0u8; 64];
            match clients[index].stream.read(&mut probe) {
                Ok(0) => remove = true,
                Ok(_) => {}
                Err(err) if err.kind() == ErrorKind::WouldBlock => {}
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Err(_) => remove = true,
            }
        }
        if !remove && now >= clients[index].drain_deadline {
            remove = true;
            timed_out = true;
        }
        if remove {
            let client = clients.swap_remove(index);
            if client.hold_registered {
                release_consistency_hold(holds, client.peer_pid);
            }
            if timed_out {
                let pid = client
                    .peer_pid
                    .map_or_else(|| "-".to_string(), |p| p.to_string());
                logger.log(&format!(
                    "event request_stalled_disconnected reason=drain_timeout pid={pid}"
                ));
            }
            continue;
        }
        index += 1;
    }
}

fn service_request_reads(
    clients: &mut Vec<RequestClient>,
    flags: &BTreeMap<u64, PollFlags>,
    holds: &mut BTreeMap<u32, ConsistencyHold>,
    now: Instant,
    logger: &mut Logger,
) {
    let mut index = 0usize;
    while index < clients.len() {
        if clients[index].phase != RequestPhase::Reading {
            index += 1;
            continue;
        }
        let id = clients[index].id;
        let revents = flags.get(&id).copied().unwrap_or(PollFlags::empty());
        let readable =
            revents.intersects(PollFlags::IN | PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL);
        let due = now >= clients[index].next_deadline(now);
        if !readable && !due {
            index += 1;
            continue;
        }
        let mut oversized = false;
        let mut read_error = false;
        let mut drained = false;
        if readable {
            let mut read_total = 0usize;
            let mut chunk = [0u8; 512];
            loop {
                if read_total >= MAX_REQUEST_READ_BYTES_PER_ITERATION {
                    // Fairness budget spent: if the socket is already empty the
                    // request is complete (EAGAIN); otherwise finish on the next
                    // iteration without guessing any command boundary.
                    if socket_has_pending_bytes(&clients[index].stream) {
                        break;
                    }
                    drained = true;
                    break;
                }
                let max_read = (MAX_REQUEST_READ_BYTES_PER_ITERATION - read_total).min(chunk.len());
                match clients[index].stream.read(&mut chunk[..max_read]) {
                    Ok(0) => {
                        clients[index].read_closed = true;
                        drained = true;
                        break;
                    }
                    Ok(n) => {
                        read_total += n;
                        if clients[index].buf.len().saturating_add(n) > hypr::MAX_REQUEST_BYTES {
                            oversized = true;
                            break;
                        }
                        clients[index].buf.extend_from_slice(&chunk[..n]);
                    }
                    Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                    Err(err) if err.kind() == ErrorKind::WouldBlock => {
                        drained = true;
                        break;
                    }
                    Err(_) => {
                        read_error = true;
                        break;
                    }
                }
            }
        }
        if read_error {
            let client = clients.swap_remove(index);
            if client.hold_registered {
                release_consistency_hold(holds, client.peer_pid);
            }
            logger.log("event request_disconnected");
            continue;
        }
        if oversized {
            logger.log("event request_invalid");
            clients[index].queue_response(hypr::ERR_INVALID, now, holds, false);
            index += 1;
            continue;
        }
        if drained {
            if clients[index].buf.is_empty() {
                if clients[index].read_closed {
                    let client = clients.swap_remove(index);
                    if client.hold_registered {
                        release_consistency_hold(holds, client.peer_pid);
                    }
                    logger.log("event request_empty");
                    continue;
                }
            } else {
                clients[index].phase = RequestPhase::Ready;
                index += 1;
                continue;
            }
        }
        if now >= clients[index].accepted_at + REQUEST_RECEIVE_TIMEOUT {
            let empty = clients[index].buf.is_empty();
            let client = clients.swap_remove(index);
            if client.hold_registered {
                release_consistency_hold(holds, client.peer_pid);
            }
            if empty {
                logger.log("event request_stalled_disconnected reason=admission_timeout");
            } else {
                logger.log("event request_stalled_disconnected reason=receive_timeout");
            }
            continue;
        }
        index += 1;
    }
}

fn service_request_writes(
    clients: &mut Vec<RequestClient>,
    flags: &BTreeMap<u64, PollFlags>,
    holds: &mut BTreeMap<u32, ConsistencyHold>,
    now: Instant,
    logger: &mut Logger,
) {
    let mut index = 0usize;
    while index < clients.len() {
        if clients[index].phase != RequestPhase::Writing {
            index += 1;
            continue;
        }
        let id = clients[index].id;
        let revents = flags.get(&id).copied().unwrap_or(PollFlags::empty());
        if revents.intersects(PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL) {
            let client = clients.swap_remove(index);
            if client.hold_registered {
                release_consistency_hold(holds, client.peer_pid);
            }
            logger.log("event request_disconnected");
            continue;
        }
        let mut dead = false;
        if revents.contains(PollFlags::OUT) {
            let mut written = 0usize;
            let RequestClient {
                stream,
                response,
                write_offset,
                ..
            } = &mut clients[index];
            loop {
                if written >= MAX_REQUEST_WRITE_BYTES_PER_ITERATION {
                    break;
                }
                if *write_offset >= response.len() {
                    break;
                }
                let remaining = response.len() - *write_offset;
                let budget = (MAX_REQUEST_WRITE_BYTES_PER_ITERATION - written).min(remaining);
                let end = *write_offset + budget;
                match stream.write(&response[*write_offset..end]) {
                    Ok(0) => {
                        dead = true;
                        break;
                    }
                    Ok(n) => {
                        *write_offset += n;
                        written += n;
                    }
                    Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                    Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                    Err(_) => {
                        dead = true;
                        break;
                    }
                }
            }
        }
        if dead {
            let client = clients.swap_remove(index);
            if client.hold_registered {
                release_consistency_hold(holds, client.peer_pid);
            }
            logger.log("event request_disconnected");
            continue;
        }
        if clients[index].write_offset >= clients[index].response.len() {
            let _ = clients[index].stream.shutdown(Shutdown::Write);
            clients[index].phase = RequestPhase::Draining;
            clients[index].drain_deadline = now + RESPONSE_DRAIN_TIMEOUT;
            index += 1;
            continue;
        }
        if now >= clients[index].response_deadline {
            let client = clients.swap_remove(index);
            if client.hold_registered {
                release_consistency_hold(holds, client.peer_pid);
            }
            logger.log("event request_stalled_disconnected reason=response_write_timeout");
            continue;
        }
        index += 1;
    }
}

#[allow(clippy::too_many_arguments)]
fn service_request_handlers(
    clients: &mut Vec<RequestClient>,
    snapshot: &Snapshot,
    opts: &Options,
    logger: &mut Logger,
    immediate_poll: &mut bool,
    pending: &mut Option<PendingReload>,
    holds: &mut BTreeMap<u32, ConsistencyHold>,
    now: Instant,
) {
    let ready_ids: Vec<u64> = clients
        .iter()
        .filter(|client| client.phase == RequestPhase::Ready)
        .map(|client| client.id)
        .take(MAX_REQUEST_HANDLERS_PER_ITERATION)
        .collect();
    for id in ready_ids {
        let Some(index) = clients.iter().position(|client| client.id == id) else {
            continue;
        };
        if clients[index].phase != RequestPhase::Ready {
            continue;
        }
        let bytes = std::mem::take(&mut clients[index].buf);
        let request = classify_request(&bytes);
        match handle_request(request, snapshot, opts, logger, immediate_poll) {
            Some(response) => {
                if response.len() > MAX_RESPONSE_BYTES {
                    logger.log("event request_response_oversized");
                    clients[index].queue_response("err response too large", now, holds, true);
                } else {
                    clients[index].queue_response(&response, now, holds, true);
                }
            }
            None => {
                let mut client = clients.swap_remove(index);
                if pending.is_some() {
                    logger.log("event reload_busy");
                    client.queue_response("err reload busy", now, holds, true);
                    clients.push(client);
                } else {
                    match start_reload(&opts.runtime_dir, client, logger) {
                        Ok(state) => {
                            *pending = Some(state);
                        }
                        Err(client) => {
                            let mut client = *client;
                            client.queue_response("authority unavailable", now, holds, false);
                            clients.push(client);
                        }
                    }
                }
            }
        }
        if *immediate_poll {
            break;
        }
    }
}

struct EventClient {
    id: u64,
    stream: UnixStream,
    peer_pid: Option<u32>,
    queue: Vec<u8>,
    offset: usize,
    held: bool,
    last_progress: Instant,
}

impl EventClient {
    fn new(id: u64, stream: UnixStream, now: Instant) -> Option<Self> {
        let peer_pid = stream_peer_pid(&stream);
        bound_socket_send_buffer(&stream);
        stream.set_nonblocking(true).ok()?;
        Some(Self {
            id,
            stream,
            peer_pid,
            queue: Vec::new(),
            offset: 0,
            held: false,
            last_progress: now,
        })
    }

    fn pending(&self) -> usize {
        self.queue.len().saturating_sub(self.offset)
    }

    fn enqueue_line(&mut self, line: &str, now: Instant) -> bool {
        let pending = self.pending();
        let needed = line.len().saturating_add(1);
        if pending.saturating_add(needed) > MAX_EVENT_QUEUE_BYTES {
            return false;
        }
        if pending == 0 {
            self.last_progress = now;
        }
        self.queue.extend_from_slice(line.as_bytes());
        self.queue.push(b'\n');
        true
    }

    fn flush(&mut self, budget: usize, now: Instant) -> bool {
        let mut written = 0usize;
        while self.offset < self.queue.len() && written < budget {
            let remaining = self.queue.len() - self.offset;
            let take = (budget - written).min(remaining);
            let end = self.offset + take;
            match self.stream.write(&self.queue[self.offset..end]) {
                Ok(0) => return false,
                Ok(n) => {
                    self.offset += n;
                    written += n;
                    self.last_progress = now;
                }
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(_) => return false,
            }
        }
        if self.offset >= self.queue.len() {
            self.queue.clear();
            self.offset = 0;
        } else if self.offset > 0 && self.offset * 2 >= self.queue.len() {
            self.queue.drain(..self.offset);
            self.offset = 0;
        }
        true
    }

    fn probe_read(&mut self, budget: usize) -> bool {
        let mut remaining = budget;
        let mut buf = [0u8; 64];
        while remaining > 0 {
            let take = remaining.min(buf.len());
            match self.stream.read(&mut buf[..take]) {
                Ok(0) => return false,
                Ok(n) => remaining = remaining.saturating_sub(n),
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(_) => return false,
            }
        }
        true
    }
}

fn accept_event_clients(
    listener: &UnixListener,
    clients: &mut Vec<EventClient>,
    next_id: &mut u64,
    logger: &mut Logger,
    now: Instant,
) {
    for _ in 0..MAX_ACCEPTS_PER_ITERATION {
        match listener.accept() {
            Ok((stream, _)) => {
                if clients.len() < MAX_EVENT_CLIENTS {
                    let id = *next_id;
                    *next_id = next_id.saturating_add(1);
                    if let Some(client) = EventClient::new(id, stream, now) {
                        clients.push(client);
                        logger.log(&format!("event event_client count={}", clients.len()));
                    }
                } else {
                    logger.log("event event_client_rejected reason=ceiling");
                }
            }
            Err(err) if err.kind() == ErrorKind::WouldBlock => break,
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}

fn flush_event_clients(
    clients: &mut Vec<EventClient>,
    flags: &BTreeMap<u64, PollFlags>,
    holds: &BTreeMap<u32, ConsistencyHold>,
    now: Instant,
    logger: &mut Logger,
) {
    let mut index = 0usize;
    while index < clients.len() {
        let id = clients[index].id;
        let revents = flags.get(&id).copied().unwrap_or(PollFlags::empty());
        let peer_closed = revents.intersects(PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL)
            || (revents.contains(PollFlags::IN) && !clients[index].probe_read(128));
        if peer_closed {
            clients.swap_remove(index);
            logger.log("event event_client_dropped reason=peer_closed");
            continue;
        }
        let active = active_consistency_hold(holds, clients[index].peer_pid, now);
        if active {
            clients[index].held = true;
            clients[index].last_progress = now;
        } else if clients[index].held && clients[index].pending() == 0 {
            clients[index].held = false;
        }
        if !active && clients[index].pending() > 0 {
            if !clients[index].flush(MAX_EVENT_WRITE_BYTES_PER_ITERATION, now) {
                clients.swap_remove(index);
                logger.log("event event_client_dropped reason=write_failed");
                continue;
            }
            if clients[index].held && clients[index].pending() == 0 {
                clients[index].held = false;
            }
        }
        if !active
            && clients[index].pending() > 0
            && now.duration_since(clients[index].last_progress) >= EVENT_WRITE_STALL_TIMEOUT
        {
            let pending = clients[index].pending();
            clients.swap_remove(index);
            logger.log(&format!(
                "event event_client_dropped reason=write_stalled pending_bytes={pending}"
            ));
            continue;
        }
        index += 1;
    }
}

fn broadcast_events(
    clients: &mut Vec<EventClient>,
    events: &[String],
    holds: &BTreeMap<u32, ConsistencyHold>,
    now: Instant,
    logger: &mut Logger,
) {
    let mut index = 0usize;
    while index < clients.len() {
        if active_consistency_hold(holds, clients[index].peer_pid, now) {
            clients[index].held = true;
        }
        let mut ok = true;
        for event in events {
            if !clients[index].enqueue_line(event, now) {
                ok = false;
                break;
            }
        }
        if ok {
            index += 1;
        } else {
            let pending = clients[index].pending();
            clients.swap_remove(index);
            logger.log(&format!(
                "event event_client_dropped reason=queue_full pending_bytes={pending}"
            ));
        }
    }
}

fn apply_snapshot(
    next: Snapshot,
    snapshot: &mut Snapshot,
    clients: &mut Vec<EventClient>,
    holds: &BTreeMap<u32, ConsistencyHold>,
    now: Instant,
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
        broadcast_events(clients, &events, holds, now, logger);
    }
}

fn poll_authority(
    runtime_dir: &Path,
    snapshot: &mut Snapshot,
    clients: &mut Vec<EventClient>,
    holds: &BTreeMap<u32, ConsistencyHold>,
    logger: &mut Logger,
    authority_down: &mut bool,
    now: Instant,
) {
    match fetch_snapshot(runtime_dir) {
        Ok(next) => {
            if *authority_down {
                logger.log("event authority_recovered");
                *authority_down = false;
            }
            apply_snapshot(next, snapshot, clients, holds, now, logger);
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
    holds: &BTreeMap<u32, ConsistencyHold>,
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
                    apply_snapshot(next, snapshot, clients, holds, now, logger);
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
        .any(|byte| *byte != b'\n' && *byte != b'\t' && (*byte < 0x20 || *byte == 0x7f))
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

fn shim_devices(instance: Option<&str>, plain: bool) -> Result<String, String> {
    if shim_uses_adapter(instance) {
        let path = shim_socket_path(instance, false).map_err(|code| code.to_string())?;
        if plain {
            shim_request_text(&path, "devices").map_err(|code| code.to_string())
        } else {
            let response = shim_request(&path, "j/devices").map_err(|code| code.to_string())?;
            if response.starts_with('{') && response.ends_with('}') {
                Ok(response)
            } else {
                Err(format!(
                    "devices rejected: {}",
                    hyprctl::bounded_text(&response, 160)
                ))
            }
        }
    } else {
        let snapshot = shim_authority_snapshot()?;
        let (layout, variant) = (
            snapshot.keymap_layout.as_deref(),
            snapshot.keymap_variant.as_deref(),
        );
        Ok(if plain {
            hyprctl::devices_plain(layout, variant)
        } else {
            hyprctl::devices_json(layout, variant)
        })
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
        hyprctl::Command::Devices => shim_devices(instance, false),
        hyprctl::Command::DevicesPlain => shim_devices(instance, true),
        hyprctl::Command::QueryPlain(query) => {
            let path = resolve(false)?;
            let request = match query {
                hyprctl::Query::Monitors => "monitors",
                hyprctl::Query::ActiveWindow => "activewindow",
                _ => return Err("unsupported query".to_string()),
            };
            shim_request_text(&path, request).map_err(|code| code.to_string())
        }
        hyprctl::Command::MonitorsAll { json } => {
            let path = resolve(false)?;
            if json {
                let response =
                    shim_request(&path, "j/monitors all").map_err(|code| code.to_string())?;
                if response.starts_with('[') {
                    Ok(response)
                } else {
                    Err(format!(
                        "query rejected: {}",
                        hyprctl::bounded_text(&response, 160)
                    ))
                }
            } else {
                shim_request_text(&path, "monitors all").map_err(|code| code.to_string())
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
        hyprctl::Command::EvalEnv { name, value } => {
            let path = shim_eval_socket_path().map_err(|code| code.to_string())?;
            let request = format!("{}\n", hyprctl::env_eval_request(&name, &value));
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
    let identity_request = format!("session-identity signature {}", opts.signature);
    match ctl::ctl_request_bounded(&opts.runtime_dir, &identity_request, CTL_TIMEOUT) {
        Ok(reply) if reply.starts_with("ok") => {}
        Ok(reply) if reply.starts_with("err unknown command") => {
            logger.log("event identity_error code=unsupported");
        }
        Ok(_) => {
            logger.log("event identity_error code=rejected");
            return 1;
        }
        Err(_) => {
            logger.log("event identity_error code=ctl_error");
            return 1;
        }
    }
    let socket_dir = match setup_socket_dir(&opts.signature) {
        Ok(dir) => dir,
        Err(code) => {
            logger.log(&format!("event socket_dir_error code={code}"));
            return 1;
        }
    };
    if let Err(code) = write_instance_lock(&socket_dir, snapshot.pid) {
        logger.log(&format!("event instance_lock_error code={code}"));
        return 1;
    }
    let request_listener =
        match bind_listener(&socket_dir.join(".socket.sock"), REQUEST_LISTEN_BACKLOG) {
            Ok(listener) => listener,
            Err(code) => {
                logger.log(&format!("event request_socket_error code={code}"));
                return 1;
            }
        };
    let event_listener =
        match bind_listener(&socket_dir.join(".socket2.sock"), EVENT_LISTEN_BACKLOG) {
            Ok(listener) => listener,
            Err(code) => {
                logger.log(&format!("event event_socket_error code={code}"));
                return 1;
            }
        };
    let mut clients: Vec<EventClient> = Vec::new();
    let mut pending_requests: Vec<RequestClient> = Vec::new();
    let mut holds: BTreeMap<u32, ConsistencyHold> = BTreeMap::new();
    let mut next_request_id = 1u64;
    let mut next_event_id = 1u64;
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
            consider(request.next_deadline(now));
        }
        for client in &clients {
            let active = active_consistency_hold(&holds, client.peer_pid, now);
            if active {
                if let Some(pid) = client.peer_pid {
                    if let Some(hold) = holds.get(&pid) {
                        consider(hold.deadline);
                    }
                }
            } else if client.pending() > 0 {
                consider(client.last_progress + EVENT_WRITE_STALL_TIMEOUT);
            }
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
            pfds.push(PollFd::new(&state.client.stream, PollFlags::empty()));
        }
        let mut request_slots: Vec<(u64, usize)> = Vec::new();
        for request in &pending_requests {
            let flags = match request.phase {
                RequestPhase::Reading => PollFlags::IN,
                RequestPhase::Ready => PollFlags::empty(),
                RequestPhase::Writing => PollFlags::OUT,
                RequestPhase::Draining => PollFlags::IN,
            };
            let slot = pfds.len();
            pfds.push(PollFd::new(&request.stream, flags));
            request_slots.push((request.id, slot));
        }
        let mut event_slots: Vec<(u64, usize)> = Vec::new();
        for client in &clients {
            let active = active_consistency_hold(&holds, client.peer_pid, now);
            let mut flags = PollFlags::IN;
            if !active && client.pending() > 0 {
                flags |= PollFlags::OUT;
            }
            let slot = pfds.len();
            pfds.push(PollFd::new(&client.stream, flags));
            event_slots.push((client.id, slot));
        }
        match poll(&mut pfds, Some(&timespec)) {
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => continue,
            Err(_) => {}
        }
        let mut request_flags: BTreeMap<u64, PollFlags> = BTreeMap::new();
        for (id, slot) in request_slots {
            request_flags.insert(id, pfds[slot].revents());
        }
        let mut event_flags: BTreeMap<u64, PollFlags> = BTreeMap::new();
        for (id, slot) in event_slots {
            event_flags.insert(id, pfds[slot].revents());
        }
        drop(pfds);
        let now = Instant::now();
        if !immediate_poll {
            accept_event_clients(
                &event_listener,
                &mut clients,
                &mut next_event_id,
                &mut logger,
                now,
            );
        }
        accept_request_clients(
            &request_listener,
            &mut pending_requests,
            &mut next_request_id,
            &mut holds,
            &mut logger,
            now,
        );
        service_request_drains(
            &mut pending_requests,
            &request_flags,
            &mut holds,
            now,
            &mut logger,
        );
        service_request_reads(
            &mut pending_requests,
            &request_flags,
            &mut holds,
            now,
            &mut logger,
        );
        service_request_writes(
            &mut pending_requests,
            &request_flags,
            &mut holds,
            now,
            &mut logger,
        );
        // Apply authority state changes and queue their events before serving
        // requests. A response can then never describe a window or workspace
        // that a later event in this same iteration removes.
        if !immediate_poll {
            if let Some(updated) = service_watch(
                &mut watch,
                &mut snapshot,
                &mut clients,
                &holds,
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
        // Deliver queued events to unrelated healthy subscribers before any
        // request handler can run.
        flush_event_clients(&mut clients, &event_flags, &holds, now, &mut logger);
        service_request_handlers(
            &mut pending_requests,
            &snapshot,
            &opts,
            &mut logger,
            &mut immediate_poll,
            &mut pending,
            &mut holds,
            now,
        );
        service_pending_reload(
            &mut pending,
            &mut pending_requests,
            &mut holds,
            &mut logger,
            &mut immediate_poll,
            now,
        );
        if immediate_poll {
            // Preserve synchronous cached-state refresh after a local command;
            // cancel the pending watch and re-arm from the new generation.
            watch = None;
            let poll_now = Instant::now();
            poll_authority(
                &opts.runtime_dir,
                &mut snapshot,
                &mut clients,
                &holds,
                &mut logger,
                &mut authority_down,
                poll_now,
            );
            immediate_poll = false;
            retry_at = poll_now;
            backoff = base_interval;
        }
        flush_event_clients(
            &mut clients,
            &event_flags,
            &holds,
            Instant::now(),
            &mut logger,
        );
    }
}
