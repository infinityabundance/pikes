//! External real-Lua compatibility adapter process (`pikes-compat-lua`).
//!
//! This is a separate binary target outside the trusted authority. It runs the
//! pinned system Lua 5.5.1 interpreter (never linked into `pikes` or the
//! authority) with the bounded recording shim (`compat_adapter/hl_shim.lua`)
//! over unmodified Omarchy Hyprland Lua config. The shim records declarative
//! registrations and denies host side effects; this process validates the
//! translated records and installs them atomically over the authority's private
//! `adapter.sock` line protocol.
//!
//! External commands are held only by this adapter as alias -> command
//! mappings. The authority stores only bounded opaque alias tokens and sends
//! asynchronous `dispatch <alias>` events; if this process is absent the
//! authority drops the event and counts it, while native bindings continue.
//! Renderer/worker replacement never restarts this process and never replays
//! autostart callbacks.

#[path = "../compat_adapter/ctl.rs"]
mod ctl;
#[path = "../compat_adapter/policy.rs"]
mod policy;
#[path = "../compat_adapter/protocol.rs"]
mod protocol;
#[path = "../compat_adapter/rule_expr.rs"]
mod rule_expr;
#[path = "../compat_adapter/rule_match.rs"]
mod rule_match;
#[path = "../compat_adapter/state.rs"]
mod state;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::net::sockopt::socket_peercred;
use rustix::process::geteuid;

use protocol::{
    decode_callback_target, encode_install_with_env_reload, encode_policy_result,
    parse_eval_request, parse_hello_response, parse_install_error, parse_install_response,
    parse_policy_request, parse_reload_request, parse_runtime_action, parse_runtime_config_layout,
    parse_runtime_env, parse_runtime_invoked, parse_runtime_on, parse_runtime_rule,
    parse_runtime_timer, parse_runtime_workspace_rule_layout, parse_shim_output,
    parse_stage_response, translate, AckOutcome, AliasBook, DispatchLookup, EvalRequest,
    InstallResponse, InvokedStatus, RuntimeAction, ShimTimer, Translation, HELLO_LINE,
    MAX_ACTION_TOKEN, MAX_CONFIG_BYTES, MAX_SHIM_OUTPUT_BYTES, MAX_TIMERS,
};

const HL_SHIM: &str = include_str!("../compat_adapter/hl_shim.lua");
const SOCKET_NAME: &str = "adapter.sock";
const MAX_SOCKET_LINE: usize = 4096;
const DEFAULT_LUA_TIMEOUT_MS: u64 = 3000;
const MIN_LUA_TIMEOUT_MS: u64 = 200;
const MAX_LUA_TIMEOUT_MS: u64 = 30_000;
const INSTALL_RESPONSE_TIMEOUT: Duration = Duration::from_millis(3000);
const CONNECT_ATTEMPTS: u32 = 200;
const CONNECT_RETRY: Duration = Duration::from_millis(10);
const MAX_RUNTIME_LINE_BYTES: usize = 4096;
const DEFAULT_CALLBACK_TIMEOUT_MS: u64 = 250;
const STATE_CTL_TIMEOUT: Duration = Duration::from_millis(250);
const WATCH_BACKOFF_BASE: Duration = Duration::from_millis(100);
const WATCH_BACKOFF_MAX: Duration = Duration::from_millis(1000);
const IDLE_POLL_CAP: Duration = Duration::from_secs(60);
const BUSY_POLL_CAP: Duration = Duration::from_millis(2);
const MAX_STATE_LINE_BYTES: usize = 48 * 1024;
const RUNTIME_CHANNEL_DEPTH: usize = 64;
const EVENT_QUEUE_DEPTH: usize = 64;
const MAX_EVENTS_PER_POLL: usize = 64;
const MAX_CALLBACK_QUEUE: usize = 16;
const ACTION_CTL_TIMEOUT: Duration = Duration::from_millis(250);
const EVAL_SOCKET_NAME: &str = "lua-eval.sock";
const MAX_EVAL_REQUEST_BYTES: usize = 128;
const INVOKE_TIMEOUT: Duration = Duration::from_millis(1000);
/// Bounded accept-to-complete-request deadline for one eval-socket client.
const EVAL_RECEIVE_TIMEOUT: Duration = Duration::from_millis(300);

struct Options {
    runtime_dir: PathBuf,
    config: PathBuf,
    home: PathBuf,
    omarchy_path: PathBuf,
    lua: String,
    log: Option<PathBuf>,
    work_dir: Option<PathBuf>,
    lua_timeout_ms: u64,
    callback_timeout: Duration,
    trusted_config: bool,
}

fn usage() -> ! {
    eprintln!(
        "usage: pikes-compat-lua --runtime-dir DIR --config PATH [--home DIR] [--omarchy-path PATH] [--lua PATH] [--log PATH] [--work-dir DIR] [--lua-timeout-ms N] [--callback-timeout-ms N] [--config-mode trusted|discovery] [--version]"
    );
    std::process::exit(2);
}

fn next_value(args: &[String], i: &mut usize, flag: &str) -> Result<String, String> {
    *i += 1;
    args.get(*i)
        .cloned()
        .ok_or_else(|| format!("missing value for {flag}"))
}

fn next_path(args: &[String], i: &mut usize, flag: &str) -> Result<PathBuf, String> {
    Ok(PathBuf::from(next_value(args, i, flag)?))
}

fn parse_ms(args: &[String], i: &mut usize, flag: &str) -> Result<u64, String> {
    let raw = next_value(args, i, flag)?;
    let parsed = raw
        .parse::<u64>()
        .map_err(|_| format!("invalid {flag}: {raw}"))?;
    Ok(parsed.clamp(MIN_LUA_TIMEOUT_MS, MAX_LUA_TIMEOUT_MS))
}

fn parse_options(args: &[String]) -> Result<Options, String> {
    let mut runtime_dir = None;
    let mut config = None;
    let mut home = None;
    let mut omarchy_path = None;
    let mut lua = None;
    let mut log = None;
    let mut work_dir = None;
    let mut lua_timeout_ms = DEFAULT_LUA_TIMEOUT_MS;
    let mut callback_timeout = Duration::from_millis(DEFAULT_CALLBACK_TIMEOUT_MS);
    let mut trusted_config = true;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--runtime-dir" => runtime_dir = Some(next_path(args, &mut i, "--runtime-dir")?),
            "--config" => config = Some(next_path(args, &mut i, "--config")?),
            "--home" => home = Some(next_path(args, &mut i, "--home")?),
            "--omarchy-path" => omarchy_path = Some(next_path(args, &mut i, "--omarchy-path")?),
            "--lua" => lua = Some(next_value(args, &mut i, "--lua")?),
            "--log" => log = Some(next_path(args, &mut i, "--log")?),
            "--work-dir" => work_dir = Some(next_path(args, &mut i, "--work-dir")?),
            "--lua-timeout-ms" => lua_timeout_ms = parse_ms(args, &mut i, "--lua-timeout-ms")?,
            "--callback-timeout-ms" => {
                callback_timeout =
                    Duration::from_millis(parse_ms(args, &mut i, "--callback-timeout-ms")?);
            }
            "--config-mode" => {
                trusted_config = match next_value(args, &mut i, "--config-mode")?.as_str() {
                    "trusted" => true,
                    "discovery" => false,
                    other => return Err(format!("invalid --config-mode: {other}")),
                };
            }
            "--version" => {
                let version = lua.as_deref().unwrap_or("lua");
                println!(
                    "pikes-compat-lua protocol={} lua={version}",
                    protocol::ADAPTER_PROTOCOL_VERSION
                );
                std::process::exit(0);
            }
            "-h" | "--help" => usage(),
            other => return Err(format!("unknown compat-lua argument: {other}")),
        }
        i += 1;
    }
    let runtime_dir = runtime_dir.ok_or_else(|| "missing --runtime-dir".to_string())?;
    let config = config.ok_or_else(|| "missing --config".to_string())?;
    let home = home.or_else(|| env::var_os("HOME").map(PathBuf::from));
    let home = home.ok_or_else(|| "missing --home and HOME".to_string())?;
    let omarchy_path = omarchy_path
        .or_else(|| env::var_os("OMARCHY_PATH").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("/usr/share/omarchy"));
    let lua = lua.unwrap_or_else(|| "lua".to_string());
    Ok(Options {
        runtime_dir,
        config,
        home,
        omarchy_path,
        lua,
        log,
        work_dir,
        lua_timeout_ms,
        callback_timeout,
        trusted_config,
    })
}

fn kill_process_group(pid: u32) {
    let _ = Command::new("sh")
        .arg("-c")
        .arg(format!("kill -KILL -- -{pid} 2>/dev/null || true"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn log_escape(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        match ch {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push('?'),
            c => out.push(c),
        }
        if out.len() >= 640 {
            out.push('…');
            break;
        }
    }
    out
}

fn runtime_reason(raw: &str) -> String {
    let value = raw.trim().strip_prefix("reason=").unwrap_or(raw.trim());
    let label: String = value
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '_' || *ch == '-')
        .take(32)
        .collect();
    if label.is_empty() {
        "invalid".to_string()
    } else {
        label
    }
}

/// Map an internal reload failure string to a closed, bounded wire token. No
/// raw config content, path or Lua error text crosses the authority boundary.
fn wire_reload_reason(error: &str) -> String {
    for (needle, code) in [
        ("config file too large", "config_too_large"),
        ("timed out", "lua_timeout"),
        ("lua error", "lua_error"),
        ("config metadata", "config_unavailable"),
        ("not a regular file", "config_unavailable"),
        ("shim output overflow", "shim_overflow"),
        ("read shim result", "shim_error"),
        ("shim", "shim_error"),
        ("adapter socket", "adapter_error"),
        ("inconsistent install", "inconsistent_ack"),
        ("install response timeout", "install_timeout"),
    ] {
        if error.contains(needle) {
            return code.to_string();
        }
    }
    if !error.is_empty()
        && error.len() <= 32
        && error
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        return error.to_string();
    }
    "reload_failed".to_string()
}

struct Logger {
    file: Option<File>,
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
        Self { file }
    }

    fn log(&mut self, line: &str) {
        let text = format!("{}\n", log_escape(line));
        if let Some(file) = self.file.as_mut() {
            let _ = file.write_all(text.as_bytes());
            let _ = file.flush();
        } else {
            let _ = io::stderr().write_all(text.as_bytes());
        }
    }
}

enum ReplyDisposition {
    Committed(InstallResponse),
    Rejected(String),
    Ignored,
    Inconsistent,
}

struct SocketLines {
    stream: UnixStream,
    buf: Vec<u8>,
}

impl SocketLines {
    fn connect(path: &Path) -> Result<Self, String> {
        let mut last = String::new();
        for _ in 0..CONNECT_ATTEMPTS {
            match UnixStream::connect(path) {
                Ok(stream) => {
                    stream
                        .set_read_timeout(Some(Duration::from_millis(30)))
                        .map_err(|e| format!("socket read timeout: {e}"))?;
                    stream
                        .set_write_timeout(Some(Duration::from_millis(1000)))
                        .map_err(|e| format!("socket write timeout: {e}"))?;
                    return Ok(Self {
                        stream,
                        buf: Vec::new(),
                    });
                }
                Err(e) => {
                    last = e.to_string();
                    thread::sleep(CONNECT_RETRY);
                }
            }
        }
        Err(format!("adapter socket connect failed: {last}"))
    }

    fn write_all(&mut self, data: &[u8]) -> Result<(), String> {
        self.stream
            .write_all(data)
            .map_err(|e| format!("adapter socket write: {e}"))
    }

    fn try_read_line(&mut self) -> Result<Option<String>, String> {
        loop {
            if let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = self.buf.drain(..=pos).collect();
                let text = std::str::from_utf8(&line[..line.len() - 1])
                    .map_err(|_| "adapter socket non-utf8 line".to_string())?;
                return Ok(Some(text.trim_end_matches('\r').to_string()));
            }
            if self.buf.len() > MAX_SOCKET_LINE {
                return Err("adapter socket line too long".to_string());
            }
            self.stream
                .set_nonblocking(true)
                .map_err(|e| format!("adapter socket nonblocking: {e}"))?;
            let mut chunk = [0u8; 512];
            let result = self.stream.read(&mut chunk);
            let _ = self.stream.set_nonblocking(false);
            match result {
                Ok(0) => return Err("adapter socket closed".to_string()),
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(format!("adapter socket read: {e}")),
            }
        }
    }

    fn fd(&self) -> &UnixStream {
        &self.stream
    }

    fn has_line(&self) -> bool {
        self.buf.contains(&b'\n')
    }

    /// Read one newline-delimited line within `timeout`; `None` on timeout.
    fn read_line(&mut self, timeout: Duration) -> Result<Option<String>, String> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = self.buf.drain(..=pos).collect();
                let text = std::str::from_utf8(&line[..line.len() - 1])
                    .map_err(|_| "adapter socket non-utf8 line".to_string())?;
                return Ok(Some(text.trim_end_matches('\r').to_string()));
            }
            if self.buf.len() > MAX_SOCKET_LINE {
                return Err("adapter socket line too long".to_string());
            }
            let mut chunk = [0u8; 512];
            match self.stream.read(&mut chunk) {
                Ok(0) => return Err("adapter socket closed".to_string()),
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e)
                    if e.kind() == io::ErrorKind::WouldBlock
                        || e.kind() == io::ErrorKind::TimedOut =>
                {
                    if Instant::now() >= deadline {
                        return Ok(None);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(format!("adapter socket read: {e}")),
            }
        }
    }

    fn close(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

fn process_nonce() -> u64 {
    let mut bytes = [0u8; 8];
    if let Ok(mut file) = File::open("/dev/urandom") {
        if file.read_exact(&mut bytes).is_ok() {
            let nonce = u64::from_le_bytes(bytes);
            if nonce != 0 {
                return nonce;
            }
        }
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    (nanos ^ ((std::process::id() as u64) << 32) ^ 0x9e37_79b9_7f4a_7c15).max(1)
}

fn bounded_utf8(value: &str, max_bytes: usize) -> &str {
    if value.len() <= max_bytes {
        return value;
    }
    let mut end = max_bytes;
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    &value[..end]
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn hex_text(value: &str, max_bytes: usize) -> String {
    hex_encode(bounded_utf8(value, max_bytes).as_bytes())
}

fn event_map(report: &protocol::ShimReport) -> BTreeMap<String, Vec<u32>> {
    let mut map: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    for event in &report.events {
        map.entry(event.event.clone())
            .or_default()
            .push(event.callback_id);
    }
    map
}

fn state_payload(snapshot: &state::Snapshot) -> String {
    let active_id = if snapshot.wm && !snapshot.locked {
        snapshot
            .windows
            .iter()
            .find(|window| window.focused && snapshot.focus.as_deref() == Some(window.key.as_str()))
            .map(|window| window.id)
    } else {
        None
    };
    let active = active_id
        .map(|id| id.to_string())
        .unwrap_or_else(|| "-".to_string());
    let (ux, uy, uw, uh) = snapshot.usable_area;
    let monitor = format!(
        "{},{},{},{},{},{},{},{},{}",
        hex_text(&snapshot.output_name, 64),
        snapshot.output_width,
        snapshot.output_height,
        snapshot.output_scale,
        ux,
        uy,
        uw,
        uh,
        snapshot.workspace
    );
    let workspaces: Vec<String> = snapshot
        .workspaces
        .iter()
        .map(|entry| {
            let active = u8::from(entry.active);
            format!("{},{},{active},{active}", entry.id, entry.windows)
        })
        .collect();
    let specials: Vec<String> = snapshot
        .specials
        .iter()
        .map(|special| {
            let active = u8::from(special.active);
            format!(
                "{},{},{},{},{active},{active}",
                special.workspace,
                special.id,
                hex_text(&special.name, 64),
                special.windows
            )
        })
        .collect();
    let base = format!(
        "2\t{active}\t{}\t{}\t{monitor}\t{}\t{}\t",
        u8::from(snapshot.locked),
        u8::from(snapshot.wm),
        workspaces.join(";"),
        specials.join(";")
    );
    let mut records = Vec::new();
    let mut total = base.len();
    for window in &snapshot.windows {
        let (wsid, wsname) = snapshot
            .specials
            .iter()
            .find(|special| special.workspace == window.workspace)
            .map(|special| (special.id, special.name.clone()))
            .unwrap_or_else(|| (window.workspace as i32, window.workspace.to_string()));
        let address = format!("0x{:x}", window.id);
        let record = format!(
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
            window.id,
            address,
            hex_text(&window.app_id, 96),
            hex_text(&window.title, 96),
            wsid,
            hex_text(&wsname, 64),
            window.x,
            window.y,
            window.width,
            window.height,
            u8::from(window.floating),
            window.fullscreen,
            u8::from(window.pinned),
            hex_text(&window.tags.join(","), 256),
            u8::from(window.visible)
        );
        if total.saturating_add(record.len()).saturating_add(1) > MAX_STATE_LINE_BYTES {
            break;
        }
        total += record.len() + 1;
        records.push(record);
    }
    format!("{base}{}", records.join(";"))
}

fn action_window_id(
    window: &Option<String>,
    snapshot: &state::Snapshot,
) -> Result<u64, &'static str> {
    let Some(raw) = window else {
        return state::focus_window_id(snapshot).ok_or("no_focus");
    };
    let hex = raw.strip_prefix("address:0x").ok_or("invalid_window")?;
    let id = u64::from_str_radix(hex, 16).map_err(|_| "invalid_window")?;
    if id == 0 || !snapshot.windows.iter().any(|entry| entry.id == id) {
        return Err("unknown_window");
    }
    Ok(id)
}

fn window_action_command(
    action: &RuntimeAction,
    snapshot: &state::Snapshot,
) -> Result<(Option<String>, &'static str), &'static str> {
    match action {
        RuntimeAction::KeyState { .. } => Err("not_window"),
        RuntimeAction::WindowTag { window, add, tag } => {
            let id = action_window_id(window, snapshot)?;
            let sign = if *add { '+' } else { '-' };
            Ok((Some(format!("omarchy-tag-window {id} {sign}{tag}")), "tag"))
        }
        RuntimeAction::WindowMoveWorkspace {
            window,
            workspace,
            follow,
        } => {
            let id = action_window_id(window, snapshot)?;
            let target = match workspace.strip_prefix("special:") {
                Some(name) => {
                    if !state::valid_special_name(name) {
                        return Err("invalid_workspace");
                    }
                    format!("special:{name}")
                }
                None => {
                    let slot: u32 = workspace.parse().map_err(|_| "invalid_workspace")?;
                    if slot == 0 || slot > snapshot.workspace_count {
                        return Err("invalid_workspace");
                    }
                    slot.to_string()
                }
            };
            Ok((
                Some(format!(
                    "omarchy-move-window {id} {target} {}",
                    if *follow { "follow" } else { "nofollow" }
                )),
                "move_workspace",
            ))
        }
        RuntimeAction::WindowMoveFloat { window, x, y } => {
            let id = action_window_id(window, snapshot)?;
            Ok((Some(format!("omarchy-float-move {id} {x} {y}")), "move_xy"))
        }
        RuntimeAction::WindowMoveRelative { window, x, y } => {
            let id = action_window_id(window, snapshot)?;
            Ok((
                Some(format!("omarchy-float-move-rel {id} {x} {y}")),
                "move_rel",
            ))
        }
        RuntimeAction::WindowCenter { window } => {
            let id = action_window_id(window, snapshot)?;
            Ok((Some(format!("omarchy-float-center {id}")), "center"))
        }
        RuntimeAction::WindowResizeRelative { window, x, y } => {
            let id = action_window_id(window, snapshot)?;
            if state::focus_window_id(snapshot) != Some(id) {
                return Err("not_focused");
            }
            Ok((
                Some(format!("omarchy-resize-window {id} {x} {y}")),
                "resize_rel",
            ))
        }
        RuntimeAction::WindowResizeFloat {
            window,
            width,
            height,
        } => {
            let id = action_window_id(window, snapshot)?;
            Ok((
                Some(format!("omarchy-float-resize {id} {width} {height}")),
                "resize_abs",
            ))
        }
        RuntimeAction::WindowFloat { window, action } => {
            let id = action_window_id(window, snapshot)?;
            let floating = snapshot
                .windows
                .iter()
                .find(|entry| entry.id == id)
                .map(|entry| entry.floating)
                .ok_or("unknown_window")?;
            let command = match *action {
                "toggle" => Some(format!("omarchy-toggle-float {id}")),
                "on" if floating => None,
                "off" if !floating => None,
                "on" | "off" => Some(format!("omarchy-toggle-float {id}")),
                _ => return Err("invalid_action"),
            };
            Ok((command, "float"))
        }
        RuntimeAction::WindowFullscreen {
            window,
            mode,
            action,
        } => {
            let id = action_window_id(window, snapshot)?;
            let command = match (*mode, *action) {
                ("fullscreen", "toggle") => format!("omarchy-toggle-fullscreen {id}"),
                ("fullscreen", "set") => format!("omarchy-set-fullscreen {id} fullscreen"),
                ("fullscreen", "unset") => format!("omarchy-set-fullscreen {id} none"),
                ("maximized", "set") => format!("omarchy-set-fullscreen {id} maximized"),
                ("maximized", "unset") => format!("omarchy-set-fullscreen {id} none"),
                _ => return Err("invalid_action"),
            };
            Ok((Some(command), "fullscreen"))
        }
        RuntimeAction::FocusWindow { window } => {
            let id = action_window_id(&Some(window.clone()), snapshot)?;
            Ok((Some(format!("omarchy-focus-window {id}")), "focus_window"))
        }
        RuntimeAction::FocusWorkspace { workspace } => {
            if *workspace == 0 || *workspace > snapshot.workspace_count {
                return Err("invalid_workspace");
            }
            Ok((
                Some(format!("omarchy-workspace {workspace}")),
                "focus_workspace",
            ))
        }
        RuntimeAction::ExecCmd { .. } => Err("not_window"),
    }
}

struct ActiveTimer {
    timeout_ms: u32,
    repeat: bool,
    deadline: Instant,
}

#[derive(Clone, Copy)]
struct PendingInvoke {
    seq: u32,
    workspace: u32,
    mode: &'static str,
}

/// Closed per-operation classification while a Lua callback/invoke runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActionClass {
    Accepted,
    Rejected,
    Uncertain,
}

#[derive(Clone, Copy, Debug, Default)]
struct ActionCounts {
    accepted: u32,
    rejected: u32,
    uncertain: u32,
}

impl ActionCounts {
    fn record(&mut self, class: ActionClass) {
        match class {
            ActionClass::Accepted => self.accepted = self.accepted.saturating_add(1),
            ActionClass::Rejected => self.rejected = self.rejected.saturating_add(1),
            ActionClass::Uncertain => self.uncertain = self.uncertain.saturating_add(1),
        }
    }

    fn runtime_uncertain(mut self) -> (&'static str, &'static str) {
        self.uncertain = self.uncertain.saturating_add(1);
        if self.accepted > 0 {
            ("err partial_uncertain", "partial_uncertain")
        } else {
            ("err uncertain", "uncertain")
        }
    }

    /// Closed truthful eval response for a Lua invoke completion.
    fn invoke_response(self, status: InvokedStatus) -> (&'static str, &'static str) {
        let accepted = self.accepted > 0;
        let rejected = self.rejected > 0;
        let uncertain = self.uncertain > 0;
        match status {
            InvokedStatus::Unavailable => ("err unavailable", "unavailable"),
            InvokedStatus::Error => {
                if uncertain && accepted {
                    ("err partial_uncertain", "partial_uncertain")
                } else if uncertain {
                    ("err uncertain", "uncertain")
                } else if accepted {
                    ("err partial", "partial")
                } else {
                    ("err lua_error", "lua_error")
                }
            }
            InvokedStatus::Ok => {
                if uncertain && accepted {
                    ("err partial_uncertain", "partial_uncertain")
                } else if uncertain {
                    ("err uncertain", "uncertain")
                } else if rejected && accepted {
                    ("err partial", "partial")
                } else if rejected {
                    ("err rejected", "rejected")
                } else {
                    ("ok", "ok")
                }
            }
        }
    }
}

struct PendingCall {
    callback_id: u32,
    deadline: Instant,
    event: Option<String>,
    invoke: Option<PendingInvoke>,
    counts: ActionCounts,
}

impl PendingCall {
    fn new(callback_id: u32, event: Option<String>, deadline: Instant) -> Self {
        Self {
            callback_id,
            deadline,
            event,
            invoke: None,
            counts: ActionCounts::default(),
        }
    }
}

struct EvalClient {
    stream: UnixStream,
    buf: Vec<u8>,
    awaiting: bool,
    deadline: Instant,
}

struct PendingEvent {
    event: String,
    callback_id: u32,
    payload: String,
}

enum RuntimeEvent {
    Line(String),
    Overflow,
    Closed,
}

struct LuaRuntime {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<RuntimeEvent>,
    timers: BTreeMap<u32, ActiveTimer>,
    pending_call: Option<PendingCall>,
    events: BTreeMap<String, Vec<u32>>,
    alive: bool,
}

impl LuaRuntime {
    fn write_line(&mut self, line: &str) -> Result<(), String> {
        self.stdin
            .write_all(line.as_bytes())
            .and_then(|_| self.stdin.write_all(b"\n"))
            .and_then(|_| self.stdin.flush())
            .map_err(|e| format!("runtime write: {e}"))
    }

    fn add_timer(&mut self, timer: ShimTimer, now: Instant) -> bool {
        if self.timers.len() >= MAX_TIMERS || self.timers.contains_key(&timer.callback_id) {
            return false;
        }
        self.timers.insert(
            timer.callback_id,
            ActiveTimer {
                timeout_ms: timer.timeout_ms,
                repeat: timer.repeat,
                deadline: now + Duration::from_millis(u64::from(timer.timeout_ms)),
            },
        );
        true
    }

    fn kill(&mut self) {
        if !self.alive {
            return;
        }
        self.alive = false;
        kill_process_group(self.child.id());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for LuaRuntime {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Write one coalescing wake byte to the nonblocking notify pipe. Returns
/// false only when the pipe is unusable; WouldBlock is a successful coalesce.
fn notify_wake(writer: &UnixStream) -> bool {
    loop {
        match (&mut &*writer).write(&[1]) {
            Ok(_) => return true,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return true,
            Err(_) => return false,
        }
    }
}

/// Bounded env overlay capacity check shared by runtime and eval updates.
fn env_overlay_fits(env: &BTreeMap<String, String>, name: &str, value: &str) -> bool {
    let previous = env.get(name).map_or(0, |old| name.len() + old.len());
    let total = env.iter().map(|(k, v)| k.len() + v.len()).sum::<usize>() - previous
        + name.len()
        + value.len();
    (env.contains_key(name) || env.len() < protocol::MAX_ENV_ENTRIES)
        && total <= protocol::MAX_ENV_TOTAL_BYTES
}

/// Merge a candidate config's reported `hl.env` map over the last accepted
/// overlay. Config env is additive across accepted reloads: previously
/// configured/runtime values persist unless the candidate overrides the same
/// name. Overflow rejects the candidate atomically (last-known-good remains).
fn merge_env_overlay(
    previous: &BTreeMap<String, String>,
    candidate: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    let mut merged = previous.clone();
    merged.extend(candidate.clone());
    let total: usize = merged.iter().map(|(k, v)| k.len() + v.len()).sum();
    (merged.len() <= protocol::MAX_ENV_ENTRIES && total <= protocol::MAX_ENV_TOTAL_BYTES)
        .then_some(merged)
        .ok_or_else(|| "env_limit".to_string())
}

fn spawn_runtime_reader(
    stdout: std::process::ChildStdout,
    tx: SyncSender<RuntimeEvent>,
    notify: UnixStream,
) {
    thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut line = Vec::new();
        loop {
            let (chunk, consume, newline) = match reader.fill_buf() {
                Ok([]) => {
                    if !line.is_empty() {
                        let text = String::from_utf8_lossy(&line)
                            .trim_end_matches('\r')
                            .to_string();
                        let _ = tx.send(RuntimeEvent::Line(text));
                    }
                    let _ = tx.send(RuntimeEvent::Closed);
                    notify_wake(&notify);
                    return;
                }
                Ok(buf) => {
                    if let Some(pos) = buf.iter().position(|&b| b == b'\n') {
                        (buf[..pos].to_vec(), pos + 1, true)
                    } else {
                        (buf.to_vec(), buf.len(), false)
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    let _ = tx.send(RuntimeEvent::Closed);
                    notify_wake(&notify);
                    return;
                }
            };
            if line.len() + chunk.len() > MAX_RUNTIME_LINE_BYTES {
                let _ = tx.send(RuntimeEvent::Overflow);
                notify_wake(&notify);
                return;
            }
            line.extend_from_slice(&chunk);
            reader.consume(consume);
            if newline {
                let text = String::from_utf8_lossy(&line)
                    .trim_end_matches('\r')
                    .to_string();
                line.clear();
                if tx.send(RuntimeEvent::Line(text)).is_err() {
                    return;
                }
                if !notify_wake(&notify) {
                    return;
                }
            }
        }
    });
}

fn bind_eval_listener(runtime_dir: &Path) -> Result<(UnixListener, PathBuf), String> {
    if !runtime_dir.is_absolute() {
        return Err("eval runtime dir must be absolute".to_string());
    }
    let meta = fs::symlink_metadata(runtime_dir).map_err(|e| format!("eval runtime dir: {e}"))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err("eval runtime dir invalid".to_string());
    }
    if meta.permissions().mode() & 0o077 != 0 {
        return Err("eval runtime dir not private".to_string());
    }
    if meta.uid() != geteuid().as_raw() {
        return Err("eval runtime dir owner mismatch".to_string());
    }
    let path = runtime_dir.join(EVAL_SOCKET_NAME);
    match fs::symlink_metadata(&path) {
        Ok(existing) => {
            if existing.file_type().is_symlink()
                || existing.is_dir()
                || !existing.file_type().is_socket()
            {
                return Err("eval socket collision".to_string());
            }
            if existing.uid() != geteuid().as_raw() {
                return Err("eval socket owner mismatch".to_string());
            }
            fs::remove_file(&path).map_err(|e| format!("eval socket unlink: {e}"))?;
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("eval socket inspect: {e}")),
    }
    let listener = UnixListener::bind(&path).map_err(|e| format!("eval socket bind: {e}"))?;
    if fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).is_err()
        || listener.set_nonblocking(true).is_err()
    {
        let _ = fs::remove_file(&path);
        return Err("eval socket setup failed".to_string());
    }
    Ok((listener, path))
}

struct PreparedInstall {
    translation: Translation,
    runtime: LuaRuntime,
    rules: Vec<policy::CompiledRule>,
    rules_signature: u64,
    env: BTreeMap<String, String>,
}

fn rule_report_signature(rules: &[protocol::WindowRule]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for rule in rules {
        for byte in format!("{rule:?}").bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x100000001b3);
        }
    }
    hash
}

struct Adapter {
    opts: Options,
    logger: Logger,
    work_dir: PathBuf,
    shim_path: PathBuf,
    result_path: PathBuf,
    sock: SocketLines,
    book: AliasBook,
    lua_path: String,
    runtime: Option<LuaRuntime>,
    rules: Vec<policy::CompiledRule>,
    rules_signature: u64,
    env: BTreeMap<String, String>,
    startup_pending: bool,
    startup_barrier: Option<(u64, u64)>,
    next_startup_index: u32,
    next_key_token: u64,
    key_token_map: HashMap<u32, u64>,
    last_snapshot: Option<state::Snapshot>,
    previous_snapshot: Option<state::Snapshot>,
    event_queue: VecDeque<PendingEvent>,
    callback_queue: VecDeque<u32>,
    watch: Option<ctl::WatchStream>,
    watch_retry_at: Instant,
    watch_backoff: Duration,
    callback_stats: BTreeMap<String, (u64, u64)>,
    eval_listener: Option<UnixListener>,
    eval_socket_path: PathBuf,
    eval_client: Option<EvalClient>,
    next_invoke_seq: u32,
    notify_read: UnixStream,
    notify_write: UnixStream,
}

impl Adapter {
    fn new(opts: Options, logger: Logger, sock: SocketLines) -> Result<Self, String> {
        let runtime_dir = opts.runtime_dir.clone();
        let work_dir = opts
            .work_dir
            .clone()
            .unwrap_or_else(|| runtime_dir.join(format!("compat-lua-{}", std::process::id())));
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&work_dir)
            .map_err(|e| format!("create adapter work dir: {e}"))?;
        let shim_path = work_dir.join("hl_shim.lua");
        fs::write(&shim_path, HL_SHIM).map_err(|e| format!("write lua shim: {e}"))?;
        let result_path = work_dir.join("config-result.txt");
        let lua_path = opts.lua.clone();
        let (eval_listener, eval_socket_path) = bind_eval_listener(&runtime_dir)?;
        let (notify_read, notify_write) =
            UnixStream::pair().map_err(|e| format!("create adapter notify pair: {e}"))?;
        notify_read
            .set_nonblocking(true)
            .map_err(|e| format!("set notify reader nonblocking: {e}"))?;
        notify_write
            .set_nonblocking(true)
            .map_err(|e| format!("set notify writer nonblocking: {e}"))?;
        Ok(Self {
            opts,
            logger,
            work_dir,
            shim_path,
            result_path,
            sock,
            book: AliasBook::new(process_nonce()),
            lua_path,
            runtime: None,
            rules: Vec::new(),
            rules_signature: 0,
            env: BTreeMap::new(),
            startup_pending: false,
            startup_barrier: None,
            next_startup_index: 0,
            next_key_token: 0,
            key_token_map: HashMap::new(),
            last_snapshot: None,
            previous_snapshot: None,
            event_queue: VecDeque::new(),
            callback_queue: VecDeque::new(),
            watch: None,
            watch_retry_at: Instant::now(),
            watch_backoff: WATCH_BACKOFF_BASE,
            callback_stats: BTreeMap::new(),
            eval_listener: Some(eval_listener),
            eval_socket_path,
            eval_client: None,
            next_invoke_seq: 1,
            notify_read,
            notify_write,
        })
    }

    fn read_shim_report(&self) -> Result<protocol::ShimReport, String> {
        let file = File::open(&self.result_path).map_err(|e| format!("read shim result: {e}"))?;
        let mut bytes = Vec::new();
        file.take((MAX_SHIM_OUTPUT_BYTES as u64) + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("read shim result: {e}"))?;
        if bytes.len() > MAX_SHIM_OUTPUT_BYTES {
            return Err("shim output too large".to_string());
        }
        let text = std::str::from_utf8(&bytes).map_err(|_| "shim output non-utf8".to_string())?;
        parse_shim_output(text)
    }

    fn prepare_install(&mut self) -> Result<(u64, PreparedInstall), String> {
        let token = self.book.begin_attempt();
        let prefix = self.book.alias_prefix(token);
        let prepared = self.spawn_runtime(&prefix)?;
        Ok((token, prepared))
    }

    fn spawn_runtime(&mut self, alias_prefix: &str) -> Result<PreparedInstall, String> {
        let metadata =
            fs::metadata(&self.opts.config).map_err(|e| format!("config metadata: {e}"))?;
        if !metadata.is_file() {
            return Err("config is not a regular file".to_string());
        }
        if metadata.len() > MAX_CONFIG_BYTES as u64 {
            return Err("config file too large".to_string());
        }
        let _ = fs::remove_file(&self.result_path);
        let mode = if self.opts.trusted_config {
            "trusted"
        } else {
            "discovery"
        };
        let mut cmd = Command::new(&self.lua_path);
        cmd.arg(&self.shim_path)
            .arg(&self.opts.config)
            .arg(&self.result_path)
            .arg("--serve")
            .env("HOME", &self.opts.home)
            .env("OMARCHY_PATH", &self.opts.omarchy_path)
            .env("PIKES_LUA_CONFIG_MODE", mode)
            .env("PIKES_LUA_WORK_DIR", &self.work_dir)
            .env(
                "PIKES_LUA_POPEN_TIMEOUT_MS",
                self.opts.lua_timeout_ms.min(1000).to_string(),
            )
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if env::var_os("XDG_RUNTIME_DIR").is_none() {
            cmd.env("XDG_RUNTIME_DIR", &self.opts.runtime_dir);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("spawn lua {:?}: {e}", self.lua_path))?;
        let pid = child.id();
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "lua stdin unavailable".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "lua stdout unavailable".to_string())?;
        let (tx, rx) = mpsc::sync_channel::<RuntimeEvent>(RUNTIME_CHANNEL_DEPTH);
        let notify = self
            .notify_write
            .try_clone()
            .map_err(|e| format!("clone adapter notify writer: {e}"))?;
        spawn_runtime_reader(stdout, tx, notify);
        let deadline = Instant::now() + Duration::from_millis(self.opts.lua_timeout_ms);
        let mut ready = false;
        let mut closed = false;
        let mut exited = false;
        loop {
            loop {
                match rx.try_recv() {
                    Ok(RuntimeEvent::Line(line)) if line == "serve_ready" => {
                        ready = true;
                        break;
                    }
                    Ok(RuntimeEvent::Line(_)) => {}
                    Ok(RuntimeEvent::Overflow) => {
                        kill_process_group(pid);
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err("lua shim output overflow".to_string());
                    }
                    Ok(RuntimeEvent::Closed) => {
                        closed = true;
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        closed = true;
                        break;
                    }
                }
            }
            if ready || closed {
                break;
            }
            match child.try_wait() {
                Ok(Some(_)) => {
                    exited = true;
                    break;
                }
                Ok(None) => {}
                Err(e) => {
                    kill_process_group(pid);
                    return Err(format!("lua wait: {e}"));
                }
            }
            if Instant::now() >= deadline {
                kill_process_group(pid);
                let _ = child.kill();
                let _ = child.wait();
                return Err("lua config evaluation timed out".to_string());
            }
            thread::sleep(Duration::from_millis(2));
        }
        if !ready {
            if !exited {
                kill_process_group(pid);
                let _ = child.kill();
                let _ = child.wait();
            }
            kill_process_group(pid);
            let report = self.read_shim_report()?;
            let translation = translate(&report, alias_prefix)?;
            let env = merge_env_overlay(&self.env, &report.envs)?;
            let (rules, rejected) = policy::compile_rules(&report.window_rules);
            let rules_signature = rule_report_signature(&report.window_rules);
            self.log_lua_loaded(&report, mode, rules.len(), rejected);
            self.logger.log("event lua_runtime_unavailable");
            return Ok(PreparedInstall {
                translation,
                runtime: LuaRuntime {
                    child,
                    stdin,
                    rx,
                    timers: BTreeMap::new(),
                    pending_call: None,
                    events: event_map(&report),
                    alive: false,
                },
                rules,
                rules_signature,
                env,
            });
        }
        let report = self.read_shim_report()?;
        let translation = translate(&report, alias_prefix)?;
        let env = merge_env_overlay(&self.env, &report.envs)?;
        let (rules, rejected) = policy::compile_rules(&report.window_rules);
        let rules_signature = rule_report_signature(&report.window_rules);
        self.log_lua_loaded(&report, mode, rules.len(), rejected);
        let events = event_map(&report);
        let mut runtime = LuaRuntime {
            child,
            stdin,
            rx,
            timers: BTreeMap::new(),
            pending_call: None,
            events,
            alive: true,
        };
        for timer in &report.timers {
            if !runtime.add_timer(*timer, Instant::now()) {
                self.logger
                    .log(&format!("event timer_dropped id={}", timer.callback_id));
            }
        }
        Ok(PreparedInstall {
            translation,
            runtime,
            rules,
            rules_signature,
            env,
        })
    }

    fn log_lua_loaded(
        &mut self,
        report: &protocol::ShimReport,
        mode: &str,
        rules: usize,
        rejected: usize,
    ) {
        let deferred = report.counts.get("event_deferred").copied().unwrap_or(0);
        self.logger.log(&format!(
            "event lua_loaded lua_version={} raw_binds={} bind_calls={} records={} mode={} io_popen={} io_popen_denied={} rules={} rules_rejected={} timers={} action_symbol={} events={} event_registrations={} events_deferred={} envs={} env_rejected={}",
            log_escape(&report.lua_version),
            report.raw_binds.len(),
            report.bind_calls,
            report.records,
            mode,
            report.counts.get("io.popen").copied().unwrap_or(0),
            report.counts.get("io.popen_denied").copied().unwrap_or(0),
            rules,
            rejected,
            report.timers.len(),
            if report.universal_paste.is_some() {
                "universal_paste"
            } else {
                "-"
            },
            report.events.iter().map(|event| event.event.as_str()).collect::<std::collections::BTreeSet<_>>().len(),
            report.events.len(),
            deferred,
            report.envs.len(),
            report.counts.get("env_rejected").copied().unwrap_or(0)
        ));
        if deferred > 0 {
            let reasons = report
                .counts
                .iter()
                .filter(|(key, _)| key.starts_with("event_deferred_"))
                .map(|(key, count)| format!("{}:{count}", &key["event_deferred_".len()..]))
                .collect::<Vec<_>>()
                .join(",");
            self.logger.log(&format!(
                "event event_deferred total={deferred} reasons={}",
                bounded_utf8(&reasons, 320)
            ));
        }
        let unsupported = report
            .counts
            .get("window_rule_unsupported")
            .copied()
            .unwrap_or(0);
        if unsupported > 0 {
            let reasons = report
                .counts
                .iter()
                .filter(|(key, _)| key.starts_with("window_rule_unsupported_"))
                .map(|(key, count)| format!("{}:{count}", &key["window_rule_unsupported_".len()..]))
                .collect::<Vec<_>>()
                .join(",");
            let bounded = bounded_utf8(&reasons, 640);
            self.logger.log(&format!(
                "event rule_unsupported total={unsupported} reasons={bounded}"
            ));
        }
    }

    fn fetch_snapshot(&self) -> Option<state::Snapshot> {
        ctl::ctl_request_bounded(&self.opts.runtime_dir, "omarchy-state", STATE_CTL_TIMEOUT)
            .ok()
            .and_then(|response| state::parse_state_response(&response).ok())
    }

    fn refresh_state(&mut self) -> String {
        match self.fetch_snapshot() {
            Some(snapshot) => {
                let line = state_payload(&snapshot);
                self.last_snapshot = Some(snapshot);
                line
            }
            None => {
                self.last_snapshot = None;
                "-".to_string()
            }
        }
    }

    fn locked_now(&self) -> bool {
        self.last_snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.locked || !snapshot.wm)
    }

    fn enqueue_named_event(&mut self, event: &str, payload: &str) {
        let callbacks = self
            .runtime
            .as_ref()
            .filter(|runtime| runtime.alive)
            .and_then(|runtime| runtime.events.get(event))
            .cloned()
            .unwrap_or_default();
        for callback_id in callbacks {
            if self.event_queue.len() >= EVENT_QUEUE_DEPTH {
                self.logger.log(&format!(
                    "event event_dropped reason=queue_full event={event}"
                ));
                return;
            }
            self.event_queue.push_back(PendingEvent {
                event: event.to_string(),
                callback_id,
                payload: payload.to_string(),
            });
        }
    }

    fn forward_key_state(
        &mut self,
        local_token: u32,
        mods: u32,
        keycode: u32,
        down: bool,
    ) -> ActionClass {
        let token = if down {
            self.next_key_token = self.next_key_token.saturating_add(1).max(1);
            let token = self.next_key_token;
            self.key_token_map.insert(local_token, token);
            token
        } else {
            match self.key_token_map.remove(&local_token) {
                Some(token) => token,
                None => {
                    self.logger.log(&format!(
                        "event key_state_dropped reason=unmatched local={local_token}"
                    ));
                    return ActionClass::Rejected;
                }
            }
        };
        let line = format!(
            "key {token} {mods} {keycode} {}\n",
            if down { "down" } else { "up" }
        );
        if let Err(e) = self.sock.write_all(line.as_bytes()) {
            self.logger.log(&format!(
                "event key_state_write_failed reason={}",
                log_escape(&e)
            ));
            return ActionClass::Uncertain;
        }
        self.logger.log(&format!(
            "event key_state token={token} mods={mods} keycode={keycode} state={}",
            if down { "down" } else { "up" }
        ));
        ActionClass::Accepted
    }

    fn forward_workspace_layout(&mut self, workspace: u32, layout: &'static str) -> ActionClass {
        if self.locked_now() {
            self.logger.log(&format!(
                "event workspace_rule result=rejected reason=locked layout={layout} workspace={workspace}"
            ));
            return ActionClass::Rejected;
        }
        let command = format!("omarchy-workspace-layout {workspace} {layout}");
        match ctl::ctl_request_bounded(&self.opts.runtime_dir, &command, ACTION_CTL_TIMEOUT) {
            Ok(response) if response.starts_with("ok") => {
                self.logger.log(&format!(
                    "event workspace_rule layout={layout} workspace={workspace}"
                ));
                if let Some(updated) = self.fetch_snapshot() {
                    self.last_snapshot = Some(updated);
                }
                ActionClass::Accepted
            }
            Ok(_) => {
                self.logger.log(&format!(
                    "event workspace_rule result=rejected layout={layout} workspace={workspace}"
                ));
                ActionClass::Rejected
            }
            Err(reason) => {
                self.logger.log(&format!(
                    "event workspace_rule result=error reason={} layout={layout} workspace={workspace}",
                    runtime_reason(reason)
                ));
                ActionClass::Uncertain
            }
        }
    }

    fn forward_default_layout(&mut self, layout: &'static str) -> ActionClass {
        if self.locked_now() {
            self.logger.log(&format!(
                "event config_layout result=rejected reason=locked layout={layout}"
            ));
            return ActionClass::Rejected;
        }
        let command = format!("omarchy-default-layout {layout}");
        match ctl::ctl_request_bounded(&self.opts.runtime_dir, &command, ACTION_CTL_TIMEOUT) {
            Ok(response) if response.starts_with("ok") => {
                self.logger
                    .log(&format!("event config_layout result=ok layout={layout}"));
                if let Some(updated) = self.fetch_snapshot() {
                    self.last_snapshot = Some(updated);
                }
                ActionClass::Accepted
            }
            Ok(_) => {
                self.logger.log(&format!(
                    "event config_layout result=rejected layout={layout}"
                ));
                ActionClass::Rejected
            }
            Err(reason) => {
                self.logger.log(&format!(
                    "event config_layout result=error reason={} layout={layout}",
                    runtime_reason(reason)
                ));
                ActionClass::Uncertain
            }
        }
    }

    fn forward_window_action(&mut self, action: RuntimeAction) -> ActionClass {
        if self.locked_now() {
            self.logger
                .log("event window_action result=rejected reason=locked");
            return ActionClass::Rejected;
        }
        let Some(snapshot) = self.last_snapshot.clone() else {
            self.logger
                .log("event window_action result=rejected reason=no_state");
            return ActionClass::Rejected;
        };
        let (command, op) = match window_action_command(&action, &snapshot) {
            Ok(prepared) => prepared,
            Err(reason) => {
                self.logger.log(&format!(
                    "event window_action result=rejected reason={reason}"
                ));
                return ActionClass::Rejected;
            }
        };
        let Some(command) = command else {
            self.logger
                .log(&format!("event window_action op={op} result=noop"));
            return ActionClass::Accepted;
        };
        match ctl::ctl_request_bounded(&self.opts.runtime_dir, &command, ACTION_CTL_TIMEOUT) {
            Ok(response) if response.starts_with("ok") => {
                self.logger
                    .log(&format!("event window_action op={op} result=ok"));
                if let Some(updated) = self.fetch_snapshot() {
                    self.last_snapshot = Some(updated);
                }
                ActionClass::Accepted
            }
            Ok(_) => {
                self.logger
                    .log(&format!("event window_action op={op} result=rejected"));
                ActionClass::Rejected
            }
            Err(reason) => {
                self.logger.log(&format!(
                    "event window_action op={op} result=error reason={}",
                    runtime_reason(reason)
                ));
                ActionClass::Uncertain
            }
        }
    }

    fn eval_respond(&mut self, response: &str) {
        let Some(client) = self.eval_client.take() else {
            return;
        };
        let mut stream = client.stream;
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_write_timeout(Some(Duration::from_millis(100)));
        let _ = stream
            .write_all(response.as_bytes())
            .and_then(|_| stream.write_all(b"\n"));
        let _ = stream.shutdown(Shutdown::Both);
    }

    fn cancel_pending_invoke(&mut self, reason: &'static str) {
        let cancelled = self.runtime.as_mut().and_then(|runtime| {
            let invoke = runtime.pending_call.as_ref().and_then(|call| call.invoke)?;
            runtime.pending_call = None;
            Some(invoke)
        });
        if let Some(invoke) = cancelled {
            self.logger.log(&format!(
                "event workspace_mode result=cancelled reason={reason} workspace={} mode={}",
                invoke.workspace, invoke.mode
            ));
            self.eval_respond(if reason == "reload" {
                "err cancelled"
            } else {
                "err busy"
            });
        }
    }

    fn handle_eval_env(&mut self, name: &str, value: &str) {
        let snapshot = self.fetch_snapshot();
        if !snapshot
            .as_ref()
            .is_some_and(|entry| entry.wm && !entry.locked)
        {
            self.last_snapshot = snapshot;
            self.logger
                .log("event env result=rejected reason=locked source=eval");
            self.eval_respond("err locked");
            return;
        }
        if !self.env_fits(name, value) {
            self.logger.log(&format!(
                "event env result=rejected reason=limit name={} source=eval",
                log_escape(name)
            ));
            self.eval_respond("err rejected");
            return;
        }
        match self.session_env_request(name, value) {
            Ok(()) => {
                self.env.insert(name.to_string(), value.to_string());
                self.logger.log(&format!(
                    "event env result=updated name={} entries={} source=eval",
                    log_escape(name),
                    self.env.len()
                ));
                self.eval_respond("ok");
            }
            Err(error) => {
                self.logger.log(&format!(
                    "event env result=rejected reason={} name={} source=eval",
                    runtime_reason(error),
                    log_escape(name)
                ));
                self.eval_respond(&format!("err {error}"));
            }
        }
    }

    fn handle_eval_request(&mut self, line: &str, now: Instant) {
        let request = match parse_eval_request(line) {
            Ok(request) => request,
            Err(reason) => {
                self.logger
                    .log(&format!("event eval_request_rejected reason={reason}"));
                self.eval_respond(&format!("err {reason}"));
                return;
            }
        };
        let (workspace, mode) = match request {
            EvalRequest::WorkspaceMode { workspace, mode } => (workspace, mode),
            EvalRequest::Env { name, value } => {
                self.handle_eval_env(&name, &value);
                return;
            }
        };
        let mode_token = mode.as_str();
        if !self.runtime.as_ref().is_some_and(|runtime| runtime.alive) {
            self.logger.log(&format!(
                "event workspace_mode result=rejected reason=runtime_unavailable workspace={workspace} mode={mode_token}"
            ));
            self.eval_respond("err runtime_unavailable");
            return;
        }
        if self
            .runtime
            .as_ref()
            .is_some_and(|runtime| runtime.pending_call.is_some())
            || !self.callback_queue.is_empty()
        {
            self.logger.log(&format!(
                "event workspace_mode result=rejected reason=busy workspace={workspace} mode={mode_token}"
            ));
            self.eval_respond("err busy");
            return;
        }
        let snapshot = self.fetch_snapshot();
        if !snapshot
            .as_ref()
            .is_some_and(|entry| entry.wm && !entry.locked)
        {
            self.last_snapshot = snapshot;
            self.logger.log(&format!(
                "event workspace_mode result=rejected reason=locked workspace={workspace} mode={mode_token}"
            ));
            self.eval_respond("err locked");
            return;
        }
        let Some(snapshot) = snapshot else {
            return;
        };
        let state_line = state_payload(&snapshot);
        self.last_snapshot = Some(snapshot);
        let seq = self.next_invoke_seq;
        self.next_invoke_seq = if seq >= MAX_ACTION_TOKEN { 1 } else { seq + 1 };
        let Some(runtime) = self.runtime.as_mut() else {
            self.eval_respond("err runtime_unavailable");
            return;
        };
        let result = runtime
            .write_line(&format!("state {state_line}"))
            .and_then(|_| {
                runtime.write_line(&format!(
                    "invoke {seq} workspace_mode {workspace} {mode_token}"
                ))
            });
        if let Err(error) = result {
            self.logger.log(&format!(
                "event workspace_mode result=rejected reason=runtime_ended detail={}",
                runtime_reason(&error)
            ));
            runtime.kill();
            self.eval_respond("err runtime_ended");
            return;
        }
        runtime.pending_call = Some(PendingCall {
            callback_id: 0,
            deadline: now + INVOKE_TIMEOUT,
            event: None,
            invoke: Some(PendingInvoke {
                seq,
                workspace,
                mode: mode_token,
            }),
            counts: ActionCounts::default(),
        });
        if let Some(client) = self.eval_client.as_mut() {
            client.awaiting = true;
            client.buf.clear();
        }
        self.logger.log(&format!(
            "event workspace_mode result=started workspace={workspace} mode={mode_token} seq={seq}"
        ));
    }

    fn service_eval(&mut self, now: Instant) {
        if self.eval_client.is_none() {
            let accepted = self
                .eval_listener
                .as_ref()
                .and_then(|listener| listener.accept().ok().map(|(stream, _)| stream));
            if let Some(stream) = accepted {
                let peer_ok = socket_peercred(&stream)
                    .ok()
                    .is_some_and(|cred| cred.uid.as_raw() == geteuid().as_raw());
                if !peer_ok {
                    self.logger.log("event eval_peer_rejected");
                } else if stream.set_nonblocking(true).is_ok() {
                    self.eval_client = Some(EvalClient {
                        stream,
                        buf: Vec::new(),
                        awaiting: false,
                        deadline: now + EVAL_RECEIVE_TIMEOUT,
                    });
                }
            }
        }
        let Some(mut client) = self.eval_client.take() else {
            return;
        };
        if client.awaiting {
            self.eval_client = Some(client);
            return;
        }
        let mut complete: Option<String> = None;
        let mut malformed = false;
        let mut disconnected = false;
        let mut chunk = [0u8; 64];
        loop {
            match client.stream.read(&mut chunk) {
                Ok(0) => {
                    disconnected = true;
                    break;
                }
                Ok(read) => {
                    client.buf.extend_from_slice(&chunk[..read]);
                    if client.buf.len() > MAX_EVAL_REQUEST_BYTES + 2 {
                        malformed = true;
                        break;
                    }
                    if let Some(pos) = client.buf.iter().position(|&byte| byte == b'\n') {
                        let trailing = client.buf[pos + 1..]
                            .iter()
                            .any(|&byte| byte != b'\r' && byte != b'\n');
                        if pos > MAX_EVAL_REQUEST_BYTES
                            || trailing
                            || client.buf[..pos]
                                .iter()
                                .any(|&byte| !(0x20..=0x7e).contains(&byte))
                        {
                            malformed = true;
                        } else if let Ok(text) = std::str::from_utf8(&client.buf[..pos]) {
                            complete = Some(text.to_string());
                        } else {
                            malformed = true;
                        }
                        break;
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    disconnected = true;
                    break;
                }
            }
        }
        if malformed {
            self.eval_client = Some(client);
            self.logger
                .log("event eval_request_rejected reason=malformed");
            self.eval_respond("err malformed");
            return;
        }
        if let Some(line) = complete {
            self.eval_client = Some(client);
            self.handle_eval_request(&line, now);
            return;
        }
        if disconnected {
            self.logger
                .log("event eval_request_rejected reason=disconnect");
            return;
        }
        if now >= client.deadline {
            self.eval_client = Some(client);
            self.logger
                .log("event eval_request_rejected reason=receive_timeout");
            self.eval_respond("err timeout");
            return;
        }
        self.eval_client = Some(client);
    }

    fn invoke_callback(&mut self, callback_id: u32, now: Instant) {
        match self.runtime.as_ref() {
            None => {
                self.logger.log(&format!(
                    "event callback_dropped reason=unavailable id={callback_id}"
                ));
                return;
            }
            Some(runtime) if !runtime.alive => {
                self.logger.log(&format!(
                    "event callback_dropped reason=unavailable id={callback_id}"
                ));
                return;
            }
            Some(runtime) if runtime.pending_call.is_some() || !self.callback_queue.is_empty() => {
                if self.callback_queue.len() >= MAX_CALLBACK_QUEUE {
                    self.logger.log(&format!(
                        "event callback_dropped reason=busy id={callback_id}"
                    ));
                } else {
                    self.callback_queue.push_back(callback_id);
                    self.logger
                        .log(&format!("event callback_queued id={callback_id}"));
                }
                return;
            }
            _ => {}
        }
        let state_line = self.refresh_state();
        let timeout = self.opts.callback_timeout;
        let Some(runtime) = self.runtime.as_mut() else {
            return;
        };
        let result = runtime
            .write_line(&format!("state {state_line}"))
            .and_then(|_| runtime.write_line(&format!("call {callback_id}")));
        if result.is_err() {
            self.logger.log(&format!(
                "event callback_dropped reason=write id={callback_id}"
            ));
            runtime.kill();
            return;
        }
        runtime.pending_call = Some(PendingCall::new(callback_id, None, now + timeout));
    }

    fn deliver_queued_action(&mut self, runtime: &mut LuaRuntime, now: Instant) -> bool {
        let Some(callback_id) = self.callback_queue.pop_front() else {
            return false;
        };
        if !runtime.alive {
            self.logger.log(&format!(
                "event callback_dropped reason=unavailable id={callback_id}"
            ));
            return false;
        }
        let state_line = self.refresh_state();
        let timeout = self.opts.callback_timeout;
        let result = runtime
            .write_line(&format!("state {state_line}"))
            .and_then(|_| runtime.write_line(&format!("call {callback_id}")));
        if result.is_err() {
            self.logger.log(&format!(
                "event callback_dropped reason=write id={callback_id}"
            ));
            runtime.kill();
            return true;
        }
        runtime.pending_call = Some(PendingCall::new(callback_id, None, now + timeout));
        true
    }

    fn deliver_pending_event(&mut self, runtime: &mut LuaRuntime, now: Instant) -> bool {
        let Some(pending) = self.event_queue.pop_front() else {
            return false;
        };
        if self.locked_now() {
            let dropped = 1 + self.event_queue.len();
            self.event_queue.clear();
            self.logger.log(&format!(
                "event callback_dropped reason=locked id={}",
                pending.callback_id
            ));
            self.logger.log(&format!(
                "event events_dropped count={dropped} reason=locked"
            ));
            return true;
        }
        if !runtime.alive {
            self.logger.log(&format!(
                "event callback_dropped reason=unavailable id={}",
                pending.callback_id
            ));
            return false;
        }
        let state_line = self.refresh_state();
        let timeout = self.opts.callback_timeout;
        if self.locked_now() {
            let dropped = 1 + self.event_queue.len();
            self.event_queue.clear();
            self.logger.log(&format!(
                "event callback_dropped reason=locked id={}",
                pending.callback_id
            ));
            self.logger.log(&format!(
                "event events_dropped count={dropped} reason=locked"
            ));
            return true;
        }
        let result = runtime
            .write_line(&format!("state {state_line}"))
            .and_then(|_| {
                runtime.write_line(&format!(
                    "call {} {} {}",
                    pending.event, pending.callback_id, pending.payload
                ))
            });
        if result.is_err() {
            self.logger.log(&format!(
                "event callback_dropped reason=write id={}",
                pending.callback_id
            ));
            runtime.kill();
            return false;
        }
        runtime.pending_call = Some(PendingCall::new(
            pending.callback_id,
            Some(pending.event),
            now + timeout,
        ));
        true
    }

    fn callbacks_registered(&self) -> bool {
        self.runtime
            .as_ref()
            .is_some_and(|runtime| runtime.alive && !runtime.events.is_empty())
    }

    fn schedule_watch_retry(&mut self, now: Instant) {
        self.watch_retry_at = now + self.watch_backoff;
        self.watch_backoff = (self.watch_backoff * 2).min(WATCH_BACKOFF_MAX);
    }

    fn reset_watch(&mut self, now: Instant) {
        self.watch = None;
        self.watch_retry_at = now;
        self.watch_backoff = WATCH_BACKOFF_BASE;
    }

    fn apply_watch_snapshot(&mut self, snapshot: state::Snapshot) {
        let events_map = match self.runtime.as_ref() {
            Some(runtime) if runtime.alive => runtime.events.clone(),
            _ => return,
        };
        if self.previous_snapshot.is_none() {
            self.last_snapshot = Some(snapshot.clone());
            self.previous_snapshot = Some(snapshot);
            return;
        }
        if snapshot.locked || !snapshot.wm {
            let dropped = self.event_queue.len();
            if dropped > 0 {
                self.event_queue.clear();
                self.logger.log(&format!(
                    "event events_dropped count={dropped} reason=locked"
                ));
            }
            self.last_snapshot = Some(snapshot.clone());
            self.previous_snapshot = Some(snapshot);
            return;
        }
        let previous = self
            .previous_snapshot
            .take()
            .unwrap_or_else(|| snapshot.clone());
        let events = state::diff_state_events(&previous, &snapshot);
        self.previous_snapshot = Some(snapshot.clone());
        self.last_snapshot = Some(snapshot);
        let mut dropped = 0usize;
        for event in events.iter().take(MAX_EVENTS_PER_POLL) {
            let name = event.kind.name();
            let Some(callbacks) = events_map.get(name) else {
                continue;
            };
            let payload = event.payload();
            for &callback_id in callbacks {
                if self.event_queue.len() >= EVENT_QUEUE_DEPTH {
                    dropped += 1;
                    continue;
                }
                self.event_queue.push_back(PendingEvent {
                    event: name.to_string(),
                    callback_id,
                    payload: payload.clone(),
                });
            }
        }
        if events.len() > MAX_EVENTS_PER_POLL {
            dropped += events.len() - MAX_EVENTS_PER_POLL;
        }
        if dropped > 0 {
            self.logger.log(&format!(
                "event events_dropped count={dropped} reason=limit"
            ));
        }
    }

    /// Log the one-shot startup completion marker once the initial startup
    /// events have drained (including the zero-callback case).
    fn finish_startup_if_idle(&mut self, alive: bool, pending: bool) {
        let Some((ok, error)) = self.startup_barrier else {
            return;
        };
        if alive && !pending && self.event_queue.is_empty() && self.callback_queue.is_empty() {
            self.startup_barrier = None;
            self.logger
                .log(&format!("event startup_complete ok={ok} error={error}"));
        }
    }

    fn service_watch(&mut self, now: Instant) {
        if !self.callbacks_registered() {
            self.watch = None;
            self.watch_retry_at = now;
            if self.startup_pending {
                self.startup_pending = false;
                self.startup_barrier = Some((0, 0));
            }
            let alive = self.runtime.as_ref().is_some_and(|r| r.alive);
            let pending = self
                .runtime
                .as_ref()
                .is_some_and(|r| r.pending_call.is_some());
            self.finish_startup_if_idle(alive, pending);
            return;
        }
        if self.previous_snapshot.is_none() {
            if now < self.watch_retry_at {
                return;
            }
            match self.fetch_snapshot() {
                Some(snapshot) => {
                    self.last_snapshot = Some(snapshot.clone());
                    self.previous_snapshot = Some(snapshot);
                    self.watch_backoff = WATCH_BACKOFF_BASE;
                    self.watch_retry_at = now;
                    if self.startup_pending {
                        self.startup_pending = false;
                        self.startup_barrier = Some((0, 0));
                        self.next_startup_index = 0;
                        self.enqueue_named_event("monitor.added", "mon=1");
                        self.enqueue_named_event("hyprland.start", "-");
                    }
                }
                None => {
                    self.schedule_watch_retry(now);
                    return;
                }
            }
        }
        if self.watch.is_none() {
            if now < self.watch_retry_at {
                return;
            }
            let known = self
                .previous_snapshot
                .as_ref()
                .map(|snapshot| snapshot.generation)
                .unwrap_or(0);
            match ctl::WatchStream::start(&self.opts.runtime_dir, known, ctl::WATCH_TIMEOUT_MS, now)
            {
                Ok(stream) => {
                    self.watch = Some(stream);
                    self.watch_backoff = WATCH_BACKOFF_BASE;
                }
                Err(_) => self.schedule_watch_retry(now),
            }
            return;
        }
        let event = match self.watch.as_mut() {
            Some(stream) => stream.poll(now),
            None => return,
        };
        match event {
            ctl::WatchEvent::Pending => {}
            ctl::WatchEvent::Ready(Ok(response)) => {
                self.watch = None;
                match state::parse_state_response(&response) {
                    Ok(snapshot) => {
                        self.watch_backoff = WATCH_BACKOFF_BASE;
                        self.watch_retry_at = now;
                        self.apply_watch_snapshot(snapshot);
                    }
                    Err(_) => self.schedule_watch_retry(now),
                }
            }
            ctl::WatchEvent::Ready(Err(_)) => {
                self.watch = None;
                self.schedule_watch_retry(now);
            }
        }
    }

    fn drain_notify(&self) {
        let mut bytes = [0u8; 64];
        loop {
            match (&self.notify_read).read(&mut bytes) {
                Ok(0) => break,
                Ok(_) => continue,
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) =>
                {
                    break
                }
                Err(_) => break,
            }
        }
    }

    fn wait_io(&self, timeout: Duration) -> Result<(), String> {
        let timespec = Timespec::try_from(timeout).unwrap_or_default();
        let mut pfds: Vec<PollFd<'_>> = Vec::new();
        pfds.push(PollFd::new(self.sock.fd(), PollFlags::IN));
        pfds.push(PollFd::new(&self.notify_read, PollFlags::IN));
        if let Some(stream) = self.watch.as_ref() {
            pfds.push(PollFd::new(stream.stream(), PollFlags::IN));
        }
        match self.eval_client.as_ref() {
            Some(client) if !client.awaiting => {
                pfds.push(PollFd::new(&client.stream, PollFlags::IN));
            }
            Some(_) => {}
            None => {
                if let Some(listener) = self.eval_listener.as_ref() {
                    pfds.push(PollFd::new(listener, PollFlags::IN));
                }
            }
        }
        loop {
            match poll(&mut pfds, Some(&timespec)) {
                Ok(_) => {
                    self.drain_notify();
                    return Ok(());
                }
                Err(rustix::io::Errno::INTR) => continue,
                Err(e) => return Err(format!("poll: {e}")),
            }
        }
    }

    fn next_poll_timeout(&self, now: Instant) -> Duration {
        if self.sock.has_line() {
            return Duration::ZERO;
        }
        let busy = self
            .runtime
            .as_ref()
            .is_some_and(|runtime| runtime.pending_call.is_some())
            || !self.event_queue.is_empty()
            || !self.callback_queue.is_empty();
        let mut timeout = if busy { BUSY_POLL_CAP } else { IDLE_POLL_CAP };
        let mut consider = |deadline: Instant| {
            timeout = timeout.min(deadline.saturating_duration_since(now));
        };
        if let Some(client) = self.eval_client.as_ref() {
            if !client.awaiting {
                consider(client.deadline);
            }
        }
        if let Some(runtime) = self.runtime.as_ref() {
            if let Some(call) = runtime.pending_call.as_ref() {
                consider(call.deadline);
            }
            for timer in runtime.timers.values() {
                consider(timer.deadline);
            }
        }
        if self.callbacks_registered() {
            if let Some(stream) = self.watch.as_ref() {
                consider(stream.deadline());
            } else {
                consider(self.watch_retry_at);
            }
        }
        timeout
    }

    fn env_fits(&self, name: &str, value: &str) -> bool {
        env_overlay_fits(&self.env, name, value)
    }

    fn handle_runtime_line(&mut self, runtime: &mut LuaRuntime, line: &str, now: Instant) {
        if line.starts_with("env\t") {
            match parse_runtime_env(line) {
                Ok((name, value)) => {
                    if !self.env_fits(&name, &value) {
                        self.logger.log(&format!(
                            "event env result=rejected reason=limit name={} source=runtime",
                            log_escape(&name)
                        ));
                    } else {
                        let sync = self.session_env_request(&name, &value);
                        self.env.insert(name.clone(), value);
                        self.logger.log(&format!(
                            "event env result=updated name={} entries={} source=runtime",
                            log_escape(&name),
                            self.env.len()
                        ));
                        if let Err(error) = sync {
                            self.logger.log(&format!(
                                "event env result=authority_failed name={} reason={} source=runtime",
                                log_escape(&name),
                                runtime_reason(error)
                            ));
                        }
                    }
                }
                Err(_) => self
                    .logger
                    .log("event env_rejected reason=malformed source=runtime"),
            }
            return;
        }
        if line.starts_with("action ") {
            let class = match parse_runtime_action(line) {
                Ok(RuntimeAction::KeyState {
                    token,
                    mods,
                    keycode,
                    down,
                }) => self.forward_key_state(token, mods, keycode, down),
                Ok(RuntimeAction::ExecCmd { command }) => {
                    let startup = if runtime
                        .pending_call
                        .as_ref()
                        .and_then(|call| call.event.as_deref())
                        == Some("hyprland.start")
                    {
                        self.next_startup_index = self.next_startup_index.saturating_add(1).max(1);
                        Some(self.next_startup_index)
                    } else {
                        None
                    };
                    self.forward_exec_cmd(command, startup)
                }
                Ok(action) => self.forward_window_action(action),
                Err(_) => {
                    self.logger.log("event runtime_action_rejected");
                    ActionClass::Rejected
                }
            };
            if let Some(call) = runtime.pending_call.as_mut() {
                call.counts.record(class);
            }
            return;
        }
        if line.starts_with("on ") {
            match parse_runtime_on(line) {
                Ok((event, id)) => {
                    let duplicate = runtime
                        .events
                        .get(&event)
                        .is_some_and(|list| list.contains(&id));
                    let total: usize = runtime.events.values().map(Vec::len).sum();
                    if duplicate || total >= protocol::MAX_EVENT_REGISTRATIONS {
                        let reason = if duplicate { "duplicate" } else { "limit" };
                        self.logger.log(&format!(
                            "event event_registered result=rejected reason={reason} event={event} id={id}"
                        ));
                    } else {
                        runtime.events.entry(event.clone()).or_default().push(id);
                        self.logger.log(&format!(
                            "event event_registered runtime=1 event={event} id={id}"
                        ));
                    }
                }
                Err(_) => self.logger.log("event runtime_protocol_error"),
            }
            return;
        }
        if line.starts_with("invoked ") {
            match parse_runtime_invoked(line) {
                Ok((seq, status)) => {
                    let pending = runtime
                        .pending_call
                        .as_ref()
                        .and_then(|call| call.invoke.map(|invoke| (invoke, call.counts)));
                    match pending {
                        Some((invoke, counts)) if invoke.seq == seq => {
                            runtime.pending_call.take();
                            let (response, label) = counts.invoke_response(status);
                            self.logger.log(&format!(
                                "event workspace_mode result={label} workspace={} mode={} accepted={} rejected={} uncertain={}",
                                invoke.workspace,
                                invoke.mode,
                                counts.accepted,
                                counts.rejected,
                                counts.uncertain
                            ));
                            self.eval_respond(response);
                        }
                        Some(_) => self
                            .logger
                            .log(&format!("event workspace_mode result=stale seq={seq}")),
                        None => {
                            self.logger
                                .log(&format!("event invoked_unexpected seq={seq}"));
                        }
                    }
                }
                Err(_) => self.logger.log("event runtime_protocol_error"),
            }
            return;
        }
        if line.starts_with("rule\t") {
            match parse_runtime_rule(line) {
                Ok(rule) => match policy::update_named_rule(
                    &mut self.rules,
                    &rule,
                    protocol::MAX_WINDOW_RULES,
                ) {
                    Ok(outcome) => {
                        self.logger.log(&format!(
                            "event window_rule runtime=1 result=ok op={} name={} rules={}",
                            outcome.as_str(),
                            rule.name,
                            self.rules.len()
                        ));
                        if !matches!(outcome, policy::RuleUpdate::Missing) {
                            self.rules_signature ^= 1;
                            if self.sock.write_all(b"rules_changed\n").is_err() {
                                self.logger.log("event rules_changed_write_failed");
                            }
                        }
                    }
                    Err(reason) => self.logger.log(&format!(
                        "event window_rule runtime=1 result=rejected reason={reason} name={}",
                        rule.name
                    )),
                },
                Err(_) => self
                    .logger
                    .log("event window_rule runtime=1 result=rejected reason=malformed"),
            }
            return;
        }
        if let Some(rest) = line.strip_prefix("rule_rejected ") {
            let reason = runtime_reason(rest);
            self.logger
                .log(&format!("event window_rule_rejected reason={reason}"));
            return;
        }
        if line.starts_with("workspace_rule_dwindle ")
            || line.starts_with("workspace_rule_scrolling ")
        {
            match parse_runtime_workspace_rule_layout(line) {
                Ok((workspace, layout)) => {
                    let class = self.forward_workspace_layout(workspace, layout);
                    if let Some(call) = runtime.pending_call.as_mut() {
                        call.counts.record(class);
                    }
                }
                Err(_) => self.logger.log("event runtime_protocol_error"),
            }
            return;
        }
        if line.starts_with("config_layout ") {
            match parse_runtime_config_layout(line) {
                Ok(layout) => {
                    let class = self.forward_default_layout(layout);
                    if let Some(call) = runtime.pending_call.as_mut() {
                        call.counts.record(class);
                    }
                }
                Err(_) => self.logger.log("event runtime_protocol_error"),
            }
            return;
        }
        if line.starts_with("timer ") {
            match parse_runtime_timer(line) {
                Ok(timer) => {
                    if !runtime.add_timer(timer, now) {
                        self.logger
                            .log(&format!("event timer_dropped id={}", timer.callback_id));
                    }
                }
                Err(_) => self.logger.log("event timer_rejected"),
            }
            return;
        }
        if let Some(rest) = line.strip_prefix("done ") {
            let fields: Vec<&str> = rest.split_whitespace().collect();
            let id = fields.first().and_then(|value| value.parse::<u32>().ok());
            let status = fields.get(1).copied().unwrap_or("missing");
            if let Some(id) = id {
                if runtime
                    .pending_call
                    .as_ref()
                    .is_some_and(|call| call.callback_id == id && call.invoke.is_none())
                {
                    let call = runtime.pending_call.take();
                    let (event, counts) = call
                        .map(|call| (call.event, call.counts))
                        .unwrap_or((None, ActionCounts::default()));
                    if let Some(event) = event {
                        if let Some((ok, error)) = self.startup_barrier.as_mut() {
                            let slot = if status == "ok" { ok } else { error };
                            *slot = slot.saturating_add(1);
                        }
                        let entry = self.callback_stats.entry(event.clone()).or_insert((0, 0));
                        match status {
                            "ok" => entry.0 = entry.0.saturating_add(1),
                            "missing" => {}
                            _ => entry.1 = entry.1.saturating_add(1),
                        }
                        match status {
                            "ok" => self.logger.log(&format!(
                                "event callback_done id={id} status=ok event={event} ok={} error={}",
                                entry.0, entry.1
                            )),
                            "missing" => self.logger.log(&format!(
                                "event callback_missing id={id} event={event}"
                            )),
                            _ => self.logger.log(&format!(
                                "event callback_error id={id} event={event} error={}",
                                entry.1
                            )),
                        }
                    } else {
                        match status {
                            "ok" => self
                                .logger
                                .log(&format!("event callback_done id={id} status=ok")),
                            "missing" => {
                                self.logger.log(&format!("event callback_missing id={id}"))
                            }
                            _ => self.logger.log(&format!("event callback_error id={id}")),
                        }
                    }
                    if counts.accepted + counts.rejected + counts.uncertain > 0 {
                        self.logger.log(&format!(
                            "event callback_actions id={id} accepted={} rejected={} uncertain={} status={status}",
                            counts.accepted, counts.rejected, counts.uncertain
                        ));
                    }
                }
            }
            return;
        }
        if line == "runtime_config_ignored" {
            self.logger.log("event runtime_config_ignored");
            return;
        }
        if let Some(rest) = line.strip_prefix("runtime_ignored ") {
            let kind = runtime_reason(rest.strip_prefix("kind=").unwrap_or(rest));
            self.logger
                .log(&format!("event runtime_ignored kind={kind}"));
            return;
        }
        if let Some(rest) = line.strip_prefix("action_rejected ") {
            let reason = runtime_reason(rest);
            if let Some(call) = runtime.pending_call.as_mut() {
                call.counts.record(ActionClass::Rejected);
            }
            self.logger
                .log(&format!("event action_rejected reason={reason}"));
            return;
        }
        if let Some(rest) = line.strip_prefix("timer_rejected ") {
            let reason = runtime_reason(rest);
            self.logger
                .log(&format!("event timer_rejected reason={reason}"));
            return;
        }
        if line == "protocol_error" {
            self.logger.log("event runtime_protocol_error");
            return;
        }
        if !line.is_empty() {
            self.logger.log("event runtime_unexpected");
        }
    }

    fn service_runtime(&mut self, now: Instant) {
        let Some(mut runtime) = self.runtime.take() else {
            return;
        };
        if !runtime.alive {
            if let Some((invoke, counts)) = runtime
                .pending_call
                .take()
                .and_then(|call| call.invoke.map(|invoke| (invoke, call.counts)))
            {
                let (response, label) = counts.runtime_uncertain();
                self.logger.log(&format!(
                    "event workspace_mode result={label} reason=runtime_ended workspace={} mode={} accepted={} rejected={} uncertain={}",
                    invoke.workspace,
                    invoke.mode,
                    counts.accepted,
                    counts.rejected,
                    counts.uncertain.saturating_add(1)
                ));
                self.eval_respond(response);
            }
            self.key_token_map.clear();
            self.event_queue.clear();
            self.callback_queue.clear();
            return;
        }
        let mut kill_reason: Option<&'static str> = None;
        loop {
            match runtime.rx.try_recv() {
                Ok(RuntimeEvent::Line(line)) => self.handle_runtime_line(&mut runtime, &line, now),
                Ok(RuntimeEvent::Overflow) => {
                    self.logger.log("event runtime_overflow");
                    kill_reason = Some("overflow");
                    break;
                }
                Ok(RuntimeEvent::Closed) => {
                    self.logger.log("event runtime_closed");
                    kill_reason = Some("closed");
                    break;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    kill_reason = Some("closed");
                    break;
                }
            }
            if !runtime.alive {
                break;
            }
        }
        self.finish_startup_if_idle(runtime.alive, runtime.pending_call.is_some());
        if runtime.alive && kill_reason.is_none() {
            let timed_out = runtime
                .pending_call
                .as_ref()
                .filter(|call| now >= call.deadline)
                .map(|call| (call.callback_id, call.invoke, call.counts));
            if let Some((callback_id, invoke, counts)) = timed_out {
                if let Some(invoke) = invoke {
                    runtime.pending_call = None;
                    self.logger.log(&format!(
                        "event workspace_mode result=timeout_uncertain workspace={} mode={} accepted={} rejected={} uncertain={}",
                        invoke.workspace,
                        invoke.mode,
                        counts.accepted,
                        counts.rejected,
                        counts.uncertain.saturating_add(1)
                    ));
                    self.eval_respond("err timeout_uncertain");
                    kill_reason = Some("invoke_timeout");
                } else {
                    self.logger
                        .log(&format!("event callback_timeout id={callback_id}"));
                    kill_reason = Some("callback_timeout");
                }
            }
        }
        if runtime.alive && kill_reason.is_none() && runtime.pending_call.is_none() {
            let started_action = self.deliver_queued_action(&mut runtime, now);
            if !runtime.alive {
                kill_reason = Some("write");
            }
            if runtime.alive
                && kill_reason.is_none()
                && runtime.pending_call.is_none()
                && !started_action
                && self.deliver_pending_event(&mut runtime, now)
            {
                // event started or locked-dropped
            } else if runtime.alive
                && kill_reason.is_none()
                && runtime.pending_call.is_none()
                && !started_action
            {
                let due = runtime
                    .timers
                    .iter()
                    .min_by_key(|(_, timer)| timer.deadline)
                    .map(|(&id, timer)| (id, timer.deadline, timer.timeout_ms, timer.repeat));
                let mut started_timer = false;
                if let Some((id, deadline, timeout_ms, repeat)) = due {
                    if deadline <= now {
                        started_timer = true;
                        if repeat {
                            if let Some(timer) = runtime.timers.get_mut(&id) {
                                timer.deadline = now + Duration::from_millis(u64::from(timeout_ms));
                            }
                        } else {
                            runtime.timers.remove(&id);
                        }
                        let state_line = self.refresh_state();
                        let result = runtime
                            .write_line(&format!("state {state_line}"))
                            .and_then(|_| runtime.write_line(&format!("call {id}")));
                        if result.is_err() {
                            self.logger
                                .log(&format!("event callback_dropped reason=write id={id}"));
                            kill_reason = Some("write");
                        } else {
                            runtime.pending_call =
                                Some(PendingCall::new(id, None, now + self.opts.callback_timeout));
                        }
                    }
                }
                if runtime.alive
                    && kill_reason.is_none()
                    && runtime.pending_call.is_none()
                    && !started_timer
                    && !self.event_queue.is_empty()
                {
                    self.deliver_pending_event(&mut runtime, now);
                }
            }
        }
        self.finish_startup_if_idle(runtime.alive, runtime.pending_call.is_some());
        if runtime.alive && kill_reason.is_some() {
            runtime.kill();
        }
        if runtime.alive {
            self.runtime = Some(runtime);
        } else {
            if let Some((invoke, counts)) = runtime
                .pending_call
                .take()
                .and_then(|call| call.invoke.map(|invoke| (invoke, call.counts)))
            {
                let (response, label) = counts.runtime_uncertain();
                self.logger.log(&format!(
                    "event workspace_mode result={label} reason=runtime_ended workspace={} mode={} accepted={} rejected={} uncertain={}",
                    invoke.workspace,
                    invoke.mode,
                    counts.accepted,
                    counts.rejected,
                    counts.uncertain.saturating_add(1)
                ));
                self.eval_respond(response);
            }
            self.key_token_map.clear();
            let dropped = self.event_queue.len();
            self.event_queue.clear();
            self.callback_queue.clear();
            self.previous_snapshot = None;
            self.last_snapshot = None;
            self.watch = None;
            self.watch_retry_at = now;
            self.watch_backoff = WATCH_BACKOFF_BASE;
            if dropped > 0 {
                self.logger.log(&format!(
                    "event events_dropped count={dropped} reason=runtime_ended"
                ));
            }
            if let Some(reason) = kill_reason {
                self.logger
                    .log(&format!("event runtime_ended reason={reason}"));
            }
            drop(runtime);
        }
    }

    fn handle_policy_line(&mut self, line: &str) {
        let request = match parse_policy_request(line) {
            Ok(request) => request,
            Err(_) => {
                self.logger.log("event policy_request_rejected");
                return;
            }
        };
        let result = match policy::evaluate_request(&self.rules, &request) {
            Ok(result) => result,
            Err(reason) => {
                self.logger.log(&format!(
                    "event policy_request_rejected token={} gen={} reason={reason}",
                    request.token, request.generation
                ));
                return;
            }
        };
        let response = match encode_policy_result(request.token, request.generation, &result) {
            Ok(response) => response,
            Err(_) => {
                self.logger.log("event policy_result_rejected");
                return;
            }
        };
        if let Err(e) = self.sock.write_all(format!("{response}\n").as_bytes()) {
            self.logger.log(&format!(
                "event policy_result_write_failed reason={}",
                log_escape(&e)
            ));
            return;
        }
        self.logger.log(&format!(
            "event policy token={} gen={} tags={} unsupported={} deferred={} window={}",
            request.token,
            request.generation,
            result.tags.len(),
            result.unsupported,
            u8::from(result.deferred),
            match request.window {
                Some((w, h)) => format!("{w}x{h}"),
                None => "-".to_string(),
            }
        ));
    }

    fn session_exec_request(
        &self,
        command: &str,
        startup: Option<u32>,
    ) -> Result<String, &'static str> {
        let mut request = format!("session-exec {}", hex_encode(command.as_bytes()));
        if let Some(index) = startup {
            request.push_str(&format!(" startup {index}"));
        }
        // The exact stock Omarchy shell launcher is the only command tagged
        // with the authority's bounded locker-launcher provenance role.
        if command.trim() == "omarchy-launch-shell" {
            request.push_str(" role locker-launcher");
        }
        ctl::ctl_request_bounded(&self.opts.runtime_dir, &request, ACTION_CTL_TIMEOUT)
            .map(|response| response.trim().to_string())
    }

    fn session_env_request(&self, name: &str, value: &str) -> Result<(), &'static str> {
        let hex = if value.is_empty() {
            "-".to_string()
        } else {
            hex_encode(value.as_bytes())
        };
        let request = format!("session-env {name} {hex} runtime");
        match ctl::ctl_request_bounded(&self.opts.runtime_dir, &request, ACTION_CTL_TIMEOUT) {
            Ok(response) if response.starts_with("ok env") => Ok(()),
            Ok(_) => Err("rejected"),
            Err(error) => Err(error),
        }
    }

    fn forward_exec_cmd(&mut self, command: String, startup: Option<u32>) -> ActionClass {
        if self.last_snapshot.is_none() {
            self.logger
                .log("event exec_cmd result=rejected reason=no_state");
            return ActionClass::Rejected;
        }
        if self.locked_now() {
            self.logger
                .log("event exec_cmd result=rejected reason=locked");
            return ActionClass::Rejected;
        }
        let bytes = command.len();
        let source = if startup.is_some() {
            "startup"
        } else {
            "runtime"
        };
        match self.session_exec_request(&command, startup) {
            Ok(response) if response.starts_with("ok exec skipped") => {
                self.logger.log(&format!(
                    "event exec_cmd result=skipped reason=startup bytes={bytes} source={source}"
                ));
                ActionClass::Accepted
            }
            Ok(response) if response.starts_with("ok exec pid=") => {
                let pid = response
                    .strip_prefix("ok exec pid=")
                    .and_then(|rest| rest.split_whitespace().next())
                    .and_then(|raw| raw.parse::<u32>().ok())
                    .unwrap_or(0);
                self.logger.log(&format!(
                    "event exec_cmd result=spawned pid={pid} bytes={bytes} source={source}"
                ));
                ActionClass::Accepted
            }
            Ok(response) => {
                let reason = response
                    .strip_prefix("err exec ")
                    .unwrap_or("rejected")
                    .trim();
                let class = match reason {
                    "full" => {
                        self.logger.log(&format!(
                            "event exec_cmd result=full bytes={bytes} source={source}"
                        ));
                        ActionClass::Rejected
                    }
                    "spawn_failed" => {
                        self.logger.log(&format!(
                            "event exec_cmd result=spawn_failed bytes={bytes} error=spawn_failed source={source}"
                        ));
                        ActionClass::Rejected
                    }
                    other => {
                        self.logger.log(&format!(
                            "event exec_cmd result=rejected reason={} bytes={bytes} source={source}",
                            runtime_reason(other)
                        ));
                        ActionClass::Rejected
                    }
                };
                class
            }
            Err(error) => {
                self.logger.log(&format!(
                    "event exec_cmd result=error reason={} bytes={bytes} source={source}",
                    runtime_reason(error)
                ));
                ActionClass::Uncertain
            }
        }
    }

    fn handle_dispatch_line(&mut self, line: &str) {
        let mut parts = line.split_whitespace();
        let Some(command) = parts.next() else {
            return;
        };
        if command != "dispatch" {
            self.logger
                .log(&format!("event unexpected_event {}", log_escape(line)));
            return;
        }
        let Some(alias) = parts.next() else {
            self.logger.log("event dispatch_missing_alias");
            return;
        };
        if parts.next().is_some() {
            self.logger.log("event dispatch_extra_fields");
            return;
        }
        let exec = match self.book.lookup(alias) {
            DispatchLookup::Ready(exec) => exec,
            DispatchLookup::Dropped(reason) => {
                self.logger.log(&format!(
                    "event dispatch_dropped reason={} alias={}",
                    reason,
                    log_escape(alias)
                ));
                return;
            }
        };
        if let Some(callback_id) = decode_callback_target(&exec) {
            self.logger.log(&format!(
                "event callback_dispatch alias={} id={callback_id}",
                log_escape(alias)
            ));
            self.invoke_callback(callback_id, Instant::now());
            return;
        }
        let bytes = exec.len();
        match self.session_exec_request(&exec, None) {
            Ok(response) if response.starts_with("ok exec pid=") => {
                let pid = response
                    .strip_prefix("ok exec pid=")
                    .and_then(|rest| rest.split_whitespace().next())
                    .and_then(|raw| raw.parse::<u32>().ok())
                    .unwrap_or(0);
                self.logger.log(&format!(
                    "event dispatch alias={} result=spawned pid={pid} bytes={bytes} source=alias",
                    log_escape(alias)
                ));
            }
            Ok(response) => {
                let reason = response
                    .strip_prefix("err exec ")
                    .unwrap_or("rejected")
                    .trim();
                match reason {
                    "full" => self.logger.log(&format!(
                        "event dispatch alias={} result=full bytes={bytes} source=alias",
                        log_escape(alias)
                    )),
                    "spawn_failed" => self.logger.log(&format!(
                        "event dispatch alias={} result=spawn_failed bytes={bytes} source=alias",
                        log_escape(alias)
                    )),
                    other => self.logger.log(&format!(
                        "event dispatch alias={} result=rejected reason={} bytes={bytes} source=alias",
                        log_escape(alias),
                        runtime_reason(other)
                    )),
                }
            }
            Err(error) => self.logger.log(&format!(
                "event dispatch alias={} result=error reason={} bytes={bytes} source=alias",
                log_escape(alias),
                runtime_reason(error)
            )),
        }
    }

    fn hello(&mut self) -> Result<(), String> {
        self.sock.write_all(HELLO_LINE.as_bytes())?;
        match self.sock.read_line(Duration::from_secs(2))? {
            Some(line) => parse_hello_response(&line),
            None => Err("hello response timeout".to_string()),
        }
    }

    fn apply_install_reply(
        &mut self,
        line: &str,
        expected_token: u64,
        late: bool,
    ) -> ReplyDisposition {
        let trimmed = line.trim();
        if trimmed.starts_with("err install ") {
            return match parse_install_error(trimmed) {
                Ok((token, reason)) => match self.book.resolve_err(token) {
                    AckOutcome::Rejected | AckOutcome::RejectedUncertain => {
                        let uncertain = u8::from(self.book.is_uncertain());
                        self.logger.log(&format!(
                            "event install_rejected token={token} reason={} uncertain={uncertain}",
                            log_escape(&reason)
                        ));
                        ReplyDisposition::Rejected(reason)
                    }
                    AckOutcome::Duplicate => {
                        self.logger
                            .log(&format!("event install_response_duplicate token={token}"));
                        ReplyDisposition::Ignored
                    }
                    AckOutcome::Stale => {
                        self.logger.log(&format!(
                            "event install_response_stale token={token} expected={expected_token}"
                        ));
                        ReplyDisposition::Ignored
                    }
                    _ => ReplyDisposition::Ignored,
                },
                Err(e) => {
                    self.logger.log(&format!(
                        "event install_response_malformed reason={}",
                        log_escape(&e)
                    ));
                    ReplyDisposition::Inconsistent
                }
            };
        }
        if !trimmed.starts_with("ok install ") {
            return ReplyDisposition::Ignored;
        }
        match parse_install_response(trimmed) {
            Ok(response) if response.defaults_active => {
                self.logger.log(&format!(
                    "event install_response_inconsistent token={} expected={expected_token}",
                    response.token
                ));
                ReplyDisposition::Inconsistent
            }
            Ok(response) => match self.book.resolve_ok_with_action(
                response.token,
                response.generation,
                response.records,
                response.native,
                response.aliases,
                response.action,
            ) {
                AckOutcome::Committed { generation } => {
                    if late {
                        self.logger.log(&format!(
                            "event install_ack_delayed token={} gen={generation} records={} native={} aliases={}",
                            response.token, response.records, response.native, response.aliases
                        ));
                    }
                    ReplyDisposition::Committed(response)
                }
                AckOutcome::Duplicate => {
                    self.logger.log(&format!(
                        "event install_response_duplicate token={}",
                        response.token
                    ));
                    ReplyDisposition::Ignored
                }
                AckOutcome::Stale => {
                    self.logger.log(&format!(
                        "event install_response_stale token={} expected={expected_token}",
                        response.token
                    ));
                    ReplyDisposition::Ignored
                }
                AckOutcome::Inconsistent => {
                    self.logger.log(&format!(
                        "event install_response_inconsistent token={} expected={expected_token}",
                        response.token
                    ));
                    ReplyDisposition::Inconsistent
                }
                _ => ReplyDisposition::Ignored,
            },
            Err(e) => {
                self.logger.log(&format!(
                    "event install_response_malformed reason={}",
                    log_escape(&e)
                ));
                ReplyDisposition::Inconsistent
            }
        }
    }

    #[cfg(feature = "lab-hooks")]
    fn lab_reload_event(&self, point: &str) -> Option<String> {
        let path = self.opts.runtime_dir.join("lab-reload-fault");
        let mode = fs::read_to_string(&path).ok()?;
        let mode = mode.trim();
        let rest = mode.strip_prefix(point)?;
        if !(rest.is_empty() || rest.starts_with('_')) {
            return None;
        }
        let _ = fs::remove_file(&path);
        if rest == "_exit" {
            std::process::exit(9);
        }
        Some(format!("lua error: lab fault {point}"))
    }

    #[cfg(not(feature = "lab-hooks"))]
    fn lab_reload_event(&self, _point: &str) -> Option<String> {
        None
    }

    fn log_install_ok(&mut self, reload: bool, response: &InstallResponse, t: &Translation) {
        self.logger.log(&format!(
            "event install_ok reload={} gen={} records={} native={} aliases={} skipped={} duplicate_shadows={} globals={} token={} defaults={} action={}",
            u8::from(reload), response.generation, response.records, response.native,
            response.aliases, t.skipped_total, t.duplicate_shadows, t.global_count,
            response.token, u8::from(response.defaults_active), u8::from(response.action)
        ));
        if !t.skipped_reasons.is_empty() {
            let reasons = t
                .skipped_reasons
                .iter()
                .map(|(reason, count)| format!("{reason}:{count}"))
                .collect::<Vec<_>>()
                .join(",");
            self.logger.log(&format!(
                "event install_skipped total={} reasons={}",
                t.skipped_total,
                log_escape(&reasons)
            ));
        }
    }

    fn install_and_swap(
        &mut self,
        token: u64,
        prepared: PreparedInstall,
        reload: Option<u64>,
    ) -> Result<(), String> {
        let PreparedInstall {
            translation,
            runtime,
            rules,
            rules_signature,
            env,
        } = prepared;
        self.book.mark_sent_with_action(
            token,
            translation.bindings.len(),
            translation.native_count,
            &translation.aliases,
            translation.action.clone(),
        );
        if let Some(reason) = reload.and_then(|_| self.lab_reload_event("prepared")) {
            let _ = self.book.resolve_err(token);
            drop(runtime);
            return Err(reason);
        }
        let request =
            encode_install_with_env_reload(token, &translation, rules.len(), reload, &env);
        if let Err(e) = self.sock.write_all(request.as_bytes()) {
            self.book.timeout(token);
            drop(runtime);
            return Err(e);
        }
        let deadline = Instant::now() + INSTALL_RESPONSE_TIMEOUT;
        let mut staged = false;
        loop {
            if Instant::now() >= deadline {
                self.book.timeout(token);
                self.logger
                    .log(&format!("event install_timeout token={token}"));
                drop(runtime);
                return Err("install response timeout".to_string());
            }
            match self.sock.read_line(Duration::from_millis(100))? {
                Some(line) => {
                    if line.starts_with("dispatch ") {
                        self.handle_dispatch_line(&line);
                        continue;
                    }
                    if line.starts_with("policy?") {
                        self.handle_policy_line(&line);
                        continue;
                    }
                    if let Some(rel) = parse_reload_request(&line) {
                        self.logger.log(&format!("event reload_busy token={rel}"));
                        let _ = self
                            .sock
                            .write_all(format!("reload_error {rel} busy\n").as_bytes());
                        continue;
                    }
                    if line == "reload" || line.starts_with("reload ") {
                        self.logger.log("event reload_request_invalid");
                        continue;
                    }
                    if let Some(reload_token) = reload {
                        if line.starts_with("ok stage ") {
                            let valid = parse_stage_response(&line).is_ok_and(|stage| {
                                stage.token == token
                                    && stage.records == translation.bindings.len()
                                    && stage.native == translation.native_count
                                    && stage.aliases == translation.aliases.len()
                                    && stage.action == translation.action.is_some()
                                    && !stage.defaults_active
                            });
                            if !valid {
                                self.logger
                                    .log(&format!("event reload_stage_inconsistent token={token}"));
                                self.book.timeout(token);
                                drop(runtime);
                                return Err("inconsistent install response".to_string());
                            }
                            if staged {
                                self.logger
                                    .log(&format!("event reload_stage_duplicate token={token}"));
                                continue;
                            }
                            staged = true;
                            self.logger.log(&format!(
                                "event reload_staged token={token} reload={reload_token} records={} native={} aliases={}",
                                translation.bindings.len(),
                                translation.native_count,
                                translation.aliases.len()
                            ));
                            if let Some(reason) = self.lab_reload_event("staged") {
                                let _ = self.book.resolve_err(token);
                                drop(runtime);
                                return Err(reason);
                            }
                            if let Err(e) = self
                                .sock
                                .write_all(format!("activate {token}\n").as_bytes())
                            {
                                self.book.timeout(token);
                                drop(runtime);
                                return Err(e);
                            }
                            continue;
                        }
                        if line.starts_with("ok install ") || line.starts_with("err install ") {
                            match self.apply_install_reply(&line, token, false) {
                                ReplyDisposition::Committed(response) => {
                                    if !staged {
                                        self.logger.log(&format!(
                                            "event reload_commit_without_stage token={token}"
                                        ));
                                        self.book.timeout(token);
                                        drop(runtime);
                                        return Err("inconsistent install response".to_string());
                                    }
                                    let old_timers = self
                                        .runtime
                                        .as_ref()
                                        .map(|old| old.timers.len())
                                        .unwrap_or(0);
                                    self.runtime.take();
                                    self.key_token_map.clear();
                                    self.logger.log(&format!(
                                        "event runtime_swap old_timers={old_timers}"
                                    ));
                                    self.rules = rules;
                                    let rules_changed = rules_signature != self.rules_signature;
                                    self.rules_signature = rules_signature;
                                    self.env = env;
                                    self.startup_pending = false;
                                    self.startup_barrier = None;
                                    self.runtime = Some(runtime);
                                    self.event_queue.clear();
                                    self.callback_queue.clear();
                                    self.previous_snapshot = None;
                                    self.last_snapshot = None;
                                    self.callback_stats.clear();
                                    self.reset_watch(Instant::now());
                                    self.enqueue_named_event("config.reloaded", "-");
                                    self.log_install_ok(true, &response, &translation);
                                    self.logger.log(&format!(
                                        "event reload_activated token={token} reload={reload_token}"
                                    ));
                                    if let Some(reason) = self.lab_reload_event("committed") {
                                        let _ = reason;
                                    }
                                    let active = format!("active {token} {reload_token}\n");
                                    if let Err(e) = self.sock.write_all(active.as_bytes()) {
                                        self.logger.log(&format!(
                                            "event reload_report_failed reason={}",
                                            log_escape(&e)
                                        ));
                                        return Err(e);
                                    }
                                    if rules_changed
                                        && self.sock.write_all(b"rules_changed reload\n").is_err()
                                    {
                                        self.logger.log("event rules_changed_write_failed");
                                    }
                                    return Ok(());
                                }
                                ReplyDisposition::Rejected(reason) => {
                                    drop(runtime);
                                    return Err(reason);
                                }
                                ReplyDisposition::Ignored => continue,
                                ReplyDisposition::Inconsistent => {
                                    self.book.timeout(token);
                                    drop(runtime);
                                    return Err("inconsistent install response".to_string());
                                }
                            }
                        }
                        if !line.is_empty() {
                            self.logger.log(&format!(
                                "event unexpected_during_install {}",
                                log_escape(&line)
                            ));
                        }
                        continue;
                    }
                    if line.starts_with("ok install ") || line.starts_with("err install ") {
                        match self.apply_install_reply(&line, token, false) {
                            ReplyDisposition::Committed(response) => {
                                let old_timers = self
                                    .runtime
                                    .as_ref()
                                    .map(|old| old.timers.len())
                                    .unwrap_or(0);
                                self.runtime.take();
                                self.key_token_map.clear();
                                self.logger
                                    .log(&format!("event runtime_swap old_timers={old_timers}"));
                                self.rules = rules;
                                self.rules_signature = rules_signature;
                                self.env = env;
                                self.startup_pending = true;
                                self.runtime = Some(runtime);
                                self.event_queue.clear();
                                self.callback_queue.clear();
                                self.previous_snapshot = None;
                                self.last_snapshot = None;
                                self.callback_stats.clear();
                                self.reset_watch(Instant::now());
                                self.log_install_ok(false, &response, &translation);
                                return Ok(());
                            }
                            ReplyDisposition::Rejected(reason) => {
                                drop(runtime);
                                return Err(reason);
                            }
                            ReplyDisposition::Ignored => continue,
                            ReplyDisposition::Inconsistent => {
                                self.book.timeout(token);
                                drop(runtime);
                                return Err("inconsistent install response".to_string());
                            }
                        }
                    }
                    if !line.is_empty() {
                        self.logger.log(&format!(
                            "event unexpected_during_install {}",
                            log_escape(&line)
                        ));
                    }
                }
                None => continue,
            }
        }
    }

    fn reload(&mut self) {
        self.reload_tx(None);
    }

    /// Run one atomic reload candidate; the adapter always reports exactly one
    /// bounded outcome line (`reload_error` or authority-initiated activation
    /// via `active`) so the authority can resolve its transaction without
    /// blocking. The old runtime remains active until the authority commits.
    fn reload_tx(&mut self, authority: Option<u64>) {
        self.cancel_pending_invoke("reload");
        if let Some(token) = authority {
            self.logger
                .log(&format!("event reload_request token={token}"));
        }
        if let Some(reason) = self.lab_reload_event("prepare") {
            self.logger.log(&format!(
                "event reload_error reason={}",
                log_escape(&reason)
            ));
            self.report_reload_error(authority.unwrap_or(0), &reason);
            return;
        }
        let reload_token = authority.unwrap_or(0);
        let result = self.prepare_install().and_then(|(token, prepared)| {
            self.install_and_swap(token, prepared, Some(reload_token))
        });
        match result {
            Ok(()) => {
                if let Some(token) = authority {
                    self.logger.log(&format!("event reload_ok token={token}"));
                }
            }
            Err(e) => {
                self.logger
                    .log(&format!("event reload_error reason={}", log_escape(&e)));
                self.report_reload_error(reload_token, &e);
            }
        }
    }

    fn report_reload_error(&mut self, token: u64, error: &str) {
        let reason = wire_reload_reason(error);
        let line = format!("reload_error {token} {reason}\n");
        if let Err(e) = self.sock.write_all(line.as_bytes()) {
            self.logger.log(&format!(
                "event reload_report_failed reason={}",
                log_escape(&e)
            ));
        }
    }

    /// Drain available authority lines without blocking. Returns true when
    /// the authority socket closed (adapter should exit).
    fn service_authority_socket(&mut self, exit_code: &mut i32) -> bool {
        loop {
            match self.sock.try_read_line() {
                Ok(Some(line)) => {
                    if line.starts_with("dispatch ") {
                        self.handle_dispatch_line(&line);
                    } else if line.starts_with("policy?") {
                        self.handle_policy_line(&line);
                    } else if let Some(token) = parse_reload_request(&line) {
                        self.reload_tx(Some(token));
                    } else if line == "reload" || line.starts_with("reload ") {
                        self.logger.log("event reload_request_invalid");
                    } else if line.starts_with("ok install ") || line.starts_with("err install ") {
                        let _ = self.apply_install_reply(&line, 0, true);
                    } else if !line.is_empty() {
                        self.logger
                            .log(&format!("event unexpected_event {}", log_escape(&line)));
                    }
                }
                Ok(None) => return false,
                Err(e) => {
                    if e == "adapter socket closed" {
                        self.logger.log("event authority_disconnected");
                    } else {
                        self.logger
                            .log(&format!("event socket_error reason={}", log_escape(&e)));
                        *exit_code = 1;
                    }
                    return true;
                }
            }
        }
    }

    fn run(&mut self) -> i32 {
        let (token, prepared) = match self.prepare_install() {
            Ok(prepared) => prepared,
            Err(e) => {
                self.logger
                    .log(&format!("event config_error reason={}", log_escape(&e)));
                return 1;
            }
        };
        if let Err(e) = self.install_and_swap(token, prepared, None) {
            self.logger
                .log(&format!("event install_error reason={}", log_escape(&e)));
            return 1;
        }
        self.logger.log("event ready");

        let (tx, rx) = mpsc::channel::<String>();
        let stdin_notify = match self.notify_write.try_clone() {
            Ok(stream) => stream,
            Err(e) => {
                self.logger.log(&format!(
                    "event notify_error reason={}",
                    log_escape(&e.to_string())
                ));
                return 1;
            }
        };
        thread::spawn(move || {
            let stdin = io::stdin();
            for line in stdin.lock().lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
                if !notify_wake(&stdin_notify) {
                    break;
                }
            }
            let _ = notify_wake(&stdin_notify);
        });

        let mut exit_code = 0;
        loop {
            self.service_watch(Instant::now());
            self.service_runtime(Instant::now());
            self.service_eval(Instant::now());
            let mut quit = false;
            loop {
                match rx.try_recv() {
                    Ok(line) => match line.trim() {
                        "reload" => self.reload(),
                        "status" => {
                            self.logger.log(&format!(
                                "event status aliases={} action={} generation={} uncertain={} next_token={} dropped_uncertain={} dropped_unknown={} stale_acks={} duplicate_acks={}",
                                self.book.alias_count(),
                                u8::from(self.book.action_present()),
                                self.book.generation(),
                                u8::from(self.book.is_uncertain()),
                                self.book.next_token(),
                                self.book.dropped_uncertain(),
                                self.book.dropped_unknown(),
                                self.book.stale_acks(),
                                self.book.duplicate_acks()
                            ));
                        }
                        "quit" => {
                            quit = true;
                            break;
                        }
                        "" => {}
                        other => self.logger.log(&format!(
                            "event control_error command={}",
                            log_escape(other)
                        )),
                    },
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => break,
                }
            }
            if quit {
                break;
            }
            if self.service_authority_socket(&mut exit_code) {
                break;
            }
            let timeout = self.next_poll_timeout(Instant::now());
            if let Err(e) = self.wait_io(timeout) {
                self.logger
                    .log(&format!("event socket_error reason={}", log_escape(&e)));
                exit_code = 1;
                break;
            }
        }
        self.runtime.take();
        self.eval_client.take();
        self.eval_listener.take();
        self.key_token_map.clear();
        self.sock.close();
        let _ = fs::remove_file(&self.eval_socket_path);
        let _ = fs::remove_file(&self.shim_path);
        let _ = fs::remove_file(&self.result_path);
        let _ = fs::remove_dir(&self.work_dir);
        exit_code
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.eval_socket_path);
    }
}

fn main() {
    std::process::exit(run_main());
}

fn run_main() -> i32 {
    let args: Vec<String> = env::args().skip(1).collect();
    let opts = match parse_options(&args) {
        Ok(opts) => opts,
        Err(e) => {
            eprintln!("compat-lua: {e}");
            usage();
        }
    };
    let mut logger = Logger::new(opts.log.as_deref());
    let socket_path = opts.runtime_dir.join(SOCKET_NAME);
    let sock = match SocketLines::connect(&socket_path) {
        Ok(sock) => sock,
        Err(e) => {
            logger.log(&format!("event connect_error reason={}", log_escape(&e)));
            return 1;
        }
    };
    let mut adapter = match Adapter::new(opts, logger, sock) {
        Ok(adapter) => adapter,
        Err(e) => {
            eprintln!("compat-lua: {e}");
            return 1;
        }
    };
    if let Err(e) = adapter.hello() {
        adapter
            .logger
            .log(&format!("event hello_error reason={}", log_escape(&e)));
        return 1;
    }
    adapter.run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn callback_timeout_option_defaults_to_250ms_and_clamps() {
        let parse = |extra: &[&str]| {
            let args: Vec<String> = [
                "--runtime-dir",
                "/run/user/1000",
                "--config",
                "/tmp/hyprland.lua",
                "--home",
                "/tmp",
                "--lua-timeout-ms",
                "4000",
            ]
            .iter()
            .chain(extra.iter())
            .map(|s| s.to_string())
            .collect();
            parse_options(&args)
        };
        let defaults = parse(&[]).expect("default options");
        assert_eq!(defaults.lua_timeout_ms, 4000);
        assert_eq!(
            defaults.callback_timeout,
            Duration::from_millis(DEFAULT_CALLBACK_TIMEOUT_MS)
        );
        assert_eq!(
            parse(&["--callback-timeout-ms", "8000"])
                .expect("configured")
                .callback_timeout,
            Duration::from_millis(8000)
        );
        assert_eq!(
            parse(&["--callback-timeout-ms", "1"])
                .expect("low clamp")
                .callback_timeout,
            Duration::from_millis(MIN_LUA_TIMEOUT_MS)
        );
        assert_eq!(
            parse(&["--callback-timeout-ms", "999999"])
                .expect("high clamp")
                .callback_timeout,
            Duration::from_millis(MAX_LUA_TIMEOUT_MS)
        );
        assert!(parse(&["--callback-timeout-ms", "abc"]).is_err());
    }

    #[test]
    fn notify_wake_coalesces_would_block_and_reports_closed_pipe() {
        let (reader, mut writer) = UnixStream::pair().expect("notify pair");
        reader.set_nonblocking(true).expect("nonblocking reader");
        writer.set_nonblocking(true).expect("nonblocking writer");
        let chunk = [1u8; 4096];
        while writer.write(&chunk).is_ok() {}
        assert!(notify_wake(&writer));
        drop(reader);
        assert!(!notify_wake(&writer));
    }

    #[test]
    fn env_overlay_replacement_subtracts_previous_name_and_value() {
        let mut env = BTreeMap::new();
        for index in 0..32 {
            env.insert(format!("VAR{index:03}"), "x".repeat(506));
        }
        assert_eq!(
            env.iter().map(|(k, v)| k.len() + v.len()).sum::<usize>(),
            protocol::MAX_ENV_TOTAL_BYTES
        );
        assert!(env_overlay_fits(&env, "VAR000", &"y".repeat(506)));
        assert!(!env_overlay_fits(&env, "VAR032", "x"));
        assert!(!env_overlay_fits(&env, "VAR000", &"y".repeat(507)));
    }

    #[test]
    fn env_overlay_merge_preserves_previous_and_rejects_overflow() {
        let mut previous = BTreeMap::new();
        previous.insert("KEEP".to_string(), "one".to_string());
        previous.insert("OVERRIDE".to_string(), "old".to_string());
        let mut candidate = BTreeMap::new();
        candidate.insert("OVERRIDE".to_string(), "new".to_string());
        candidate.insert("ADDED".to_string(), "two".to_string());
        let merged = merge_env_overlay(&previous, &candidate).expect("merge fits");
        assert_eq!(merged.get("KEEP").map(String::as_str), Some("one"));
        assert_eq!(merged.get("OVERRIDE").map(String::as_str), Some("new"));
        assert_eq!(merged.get("ADDED").map(String::as_str), Some("two"));

        let mut full = BTreeMap::new();
        for index in 0..32 {
            full.insert(format!("VAR{index:03}"), "x".repeat(506));
        }
        let mut overflow = BTreeMap::new();
        overflow.insert("EXTRA".to_string(), "1".to_string());
        assert_eq!(
            merge_env_overlay(&full, &overflow),
            Err("env_limit".to_string())
        );
    }
}
