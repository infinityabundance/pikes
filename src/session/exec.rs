//! Authority-owned session processes: bounded application launch, per-session
//! environment overlay, startup deduplication and process-group lifetime.
//!
//! The external compatibility adapter translates Hyprland/Lua semantics into
//! generic typed control requests (`session-exec`/`session-env`). This module
//! owns the actual OS children for the lifetime of the authority session and
//! never interprets command syntax. Launched children use a new process group
//! (`sh -c`, null stdio, bounded env overlay) and are reaped nonblockingly.
//! Clean session shutdown terminates all tracked process groups (TERM then
//! KILL after a bounded grace). Adapter exit/replacement never affects them.

use crate::RetainCompact;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::Read;
use std::os::fd::OwnedFd;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use rustix::process::{kill_process_group, pidfd_open, Pid, PidfdFlags, Signal};

use crate::core::reject_if;
use crate::core::wm::{
    LaunchPlacement, SpecialWorkspaceName, WorkspacePlacement, MAX_SPECIAL_NAME_BYTES,
    WORKSPACE_COUNT,
};

pub(super) const MAX_SESSION_CHILDREN: usize = 128;
pub(super) const MAX_COMMAND_BYTES: usize = 1024;
pub(super) const MAX_ENV_ENTRIES: usize = 192;
pub(super) const MAX_ENV_NAME_BYTES: usize = 64;
pub(super) const MAX_ENV_VALUE_BYTES: usize = 512;
pub(super) const MAX_ENV_TOTAL_BYTES: usize = 16384;
const MAX_STARTUP_INDEX: u32 = 4096;
const MAX_RECENT_GROUPS: usize = 128;
pub(super) const REAP_POLL_INTERVAL: Duration = Duration::from_millis(50);
pub(super) const MAX_SIGNATURE_BYTES: usize = 64;
const MAX_PLACEMENT_SPEC_BYTES: usize = 192;
const MAX_PLACEMENT_SIZE: u32 = 16384;
const MAX_PENDING_LAUNCHES: usize = 16;
const LAUNCH_PLACEMENT_TTL: Duration = Duration::from_secs(60);
const MAX_PROC_ENVIRON_BYTES: usize = 64 * 1024;
const LAUNCH_TOKEN_ENV: &str = "PIKES_LAUNCH_TOKEN";

fn decode_hex(hex: &str, max_bytes: usize) -> Result<Vec<u8>, &'static str> {
    crate::hex::decode_bounded(hex, max_bytes).ok_or("invalid")
}

pub(super) fn valid_env_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_ENV_NAME_BYTES
        && name
            .as_bytes()
            .first()
            .is_some_and(|byte| *byte == b'_' || byte.is_ascii_alphabetic())
        && name
            .bytes()
            .all(|byte| byte == b'_' || byte.is_ascii_alphanumeric())
}

pub(super) fn valid_env_value(value: &str) -> bool {
    value.len() <= MAX_ENV_VALUE_BYTES
        && value.bytes().all(|byte| {
            (!byte.is_ascii_control() && byte != 0x7f) && byte != b'\n' && byte != b'\r'
        })
}

/// Same bounded signature grammar as the external compatibility adapter.
pub(super) fn valid_signature(signature: &str) -> bool {
    !signature.is_empty()
        && signature.len() <= MAX_SIGNATURE_BYTES
        && signature != "."
        && signature != ".."
        && signature
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

/// Explicit session bus addresses stay within the bounded env value envelope.
pub(super) fn valid_bus_address(address: &str) -> bool {
    !address.is_empty() && valid_env_value(address)
}

/// Parsed generic `session-exec` request. The authority independently validates
/// the printable 1..=1024 byte command envelope and the closed placement spec;
/// the adapter is outside the trusted boundary.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct ExecArgs {
    pub command: String,
    pub startup: Option<u32>,
    pub locker_launcher: bool,
    pub placement: Option<LaunchPlacement>,
}

fn parse_placement_number(raw: &str, max: u32) -> Result<u32, &'static str> {
    if raw.is_empty()
        || (raw.len() > 1 && raw.starts_with('0'))
        || !raw.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err("invalid");
    }
    let value: u32 = raw.parse().map_err(|_| "invalid")?;
    (1..=max).contains(&value).then_some(value).ok_or("invalid")
}

fn parse_placement_flag(raw: &str) -> Result<bool, &'static str> {
    match raw {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => Err("invalid"),
    }
}

fn parse_placement_workspace(value: &str) -> Result<WorkspacePlacement, &'static str> {
    let mut parts = value.split(':');
    let (Some(kind), Some(raw), Some(flag), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err("invalid");
    };
    let silent = parse_placement_flag(flag)?;
    match kind {
        "slot" => {
            let slot = parse_placement_number(raw, WORKSPACE_COUNT as u32)?;
            Ok(WorkspacePlacement::Slot {
                index: slot as usize - 1,
                silent,
            })
        }
        "special" => {
            if raw.is_empty()
                || !raw.len().is_multiple_of(2)
                || raw.len() > MAX_SPECIAL_NAME_BYTES * 2
                || !raw
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
            {
                return Err("invalid");
            }
            let bytes = crate::hex::decode_bounded(raw, MAX_SPECIAL_NAME_BYTES).ok_or("invalid")?;
            let name = String::from_utf8(bytes).map_err(|_| "invalid")?;
            let name = SpecialWorkspaceName::parse(&name).ok_or("invalid")?;
            Ok(WorkspacePlacement::Special { name, silent })
        }
        _ => Err("invalid"),
    }
}

fn parse_placement_spec(spec: &str) -> Result<LaunchPlacement, &'static str> {
    if spec.is_empty() || spec.len() > MAX_PLACEMENT_SPEC_BYTES {
        return Err("invalid");
    }
    let mut placement = LaunchPlacement::default();
    let mut seen = [false; 4];
    for item in spec.split(',') {
        let (key, value) = item.split_once('=').ok_or("invalid")?;
        let slot = match key {
            "float" => 0,
            "nofocus" => 1,
            "size" => 2,
            "ws" => 3,
            _ => return Err("invalid"),
        };
        if seen[slot] {
            return Err("invalid");
        }
        seen[slot] = true;
        match key {
            "float" => placement.floating = Some(parse_placement_flag(value)?),
            "nofocus" => placement.no_initial_focus = Some(parse_placement_flag(value)?),
            "size" => {
                let (width, height) = value.split_once('x').ok_or("invalid")?;
                placement.size = Some((
                    parse_placement_number(width, MAX_PLACEMENT_SIZE)?,
                    parse_placement_number(height, MAX_PLACEMENT_SIZE)?,
                ));
            }
            _ => placement.workspace = Some(parse_placement_workspace(value)?),
        }
    }
    Ok(placement)
}

/// Parse `session-exec <hex-command> [startup <index>] [role locker-launcher]
/// [placement <spec>]` with each modifier at most once in any order. Remaining
/// or malformed tokens are usage errors; invalid values are `invalid`.
pub(super) fn parse_exec_args(tokens: &[&str]) -> Result<ExecArgs, &'static str> {
    let (hex, rest) = tokens.split_first().ok_or("usage")?;
    if hex.is_empty() || hex.len() > MAX_COMMAND_BYTES * 2 {
        return Err("invalid");
    }
    let raw = String::from_utf8(decode_hex(hex, MAX_COMMAND_BYTES)?).map_err(|_| "invalid")?;
    let command = raw.trim();
    if command.is_empty()
        || command.len() > MAX_COMMAND_BYTES
        || command.chars().any(|ch| ch.is_control() || ch == '\u{7f}')
    {
        return Err("invalid");
    }
    let (mut startup, mut locker_launcher, mut placement) = (None, false, None);
    let mut index = 0;
    while index < rest.len() {
        match rest[index] {
            "startup" => {
                let raw = *rest.get(index + 1).ok_or("usage")?;
                if startup.is_some() {
                    return Err("usage");
                }
                if raw.is_empty()
                    || raw.len() > 10
                    || !raw.bytes().all(|byte| byte.is_ascii_digit())
                {
                    return Err("invalid");
                }
                let value: u32 = raw.parse().map_err(|_| "invalid")?;
                reject_if(value == 0 || value > MAX_STARTUP_INDEX, "invalid")?;
                startup = Some(value);
                index += 2;
            }
            "role" => {
                let role = *rest.get(index + 1).ok_or("usage")?;
                if role != "locker-launcher" || locker_launcher {
                    return Err("usage");
                }
                locker_launcher = true;
                index += 2;
            }
            "placement" => {
                let raw = *rest.get(index + 1).ok_or("usage")?;
                if placement.is_some() {
                    return Err("usage");
                }
                placement = Some(parse_placement_spec(raw)?);
                index += 2;
            }
            _ => return Err("usage"),
        }
    }
    Ok(ExecArgs {
        command: command.to_string(),
        startup,
        locker_launcher,
        placement,
    })
}

/// Parse `session-identity signature <sig>`.
pub(super) fn parse_identity_args<'a>(tokens: &[&'a str]) -> Result<&'a str, &'static str> {
    match tokens {
        ["signature", signature] if valid_signature(signature) => Ok(*signature),
        ["signature", _] => Err("invalid"),
        _ => Err("usage"),
    }
}

/// Parse `session-env <name> <hex-value> [runtime]` (`-` is the empty value).
/// Without `runtime` this sets the session base env; `runtime` updates the
/// adapter-owned config overlay atomically with accepted config reloads.
pub(super) fn parse_env_args(tokens: &[&str]) -> Result<(String, String, bool), &'static str> {
    let (name, hex, runtime) = match tokens {
        [name, hex] => (*name, *hex, false),
        [name, hex, "runtime"] => (*name, *hex, true),
        _ => return Err("invalid"),
    };
    reject_if(!valid_env_name(name), "invalid")?;
    let value = if hex == "-" {
        String::new()
    } else {
        if hex.is_empty() || hex.len() > MAX_ENV_VALUE_BYTES * 2 {
            return Err("invalid");
        }
        String::from_utf8(decode_hex(hex, MAX_ENV_VALUE_BYTES)?).map_err(|_| "invalid")?
    };
    reject_if(!valid_env_value(&value), "invalid")?;
    Ok((name.to_string(), value, runtime))
}

pub(super) enum ExecStatus {
    Spawned(u32),
    Skipped(u32),
    Full,
    PlacementFull,
    RoleBusy,
    SpawnFailed,
}

/// One bounded pending launch placement. `token` is an unpredictable 16-byte
/// nonce exported as `PIKES_LAUNCH_TOKEN` on the spawned child; it is consumed
/// once by the first mapped toplevel of that process (or a descendant carrying
/// the token in its environment), matching the pinned exec-rule lifetime.
struct PendingLaunch {
    token: u128,
    pid: u32,
    placement: LaunchPlacement,
    expires: Instant,
}

/// Result of reading `/proc/<pid>/environ` for the launch token. `Present(None)`
/// means the environment carries a token that is not a valid 32-hex value, so
/// no pid fallback is allowed (pinned token-first rule).
enum ProcLaunchToken {
    Unavailable,
    Absent,
    Present(Option<u128>),
}

fn parse_launch_token_hex(raw: &str) -> Option<u128> {
    if raw.len() != 32
        || !raw
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return None;
    }
    u128::from_str_radix(raw, 16).ok()
}

/// Generate one unpredictable launch token from `/dev/urandom`; any open or
/// read failure returns `None` so the caller fails closed without spawning.
fn generate_launch_token() -> Option<u128> {
    let mut bytes = [0u8; 16];
    let mut file = std::fs::File::open("/dev/urandom").ok()?;
    file.read_exact(&mut bytes).ok()?;
    Some(u128::from_be_bytes(bytes))
}

/// Bounded read of `/proc/<pid>/environ` (<=64 KiB) for the launch token.
/// The file is opened read-only and never retained; an over-cap or unreadable
/// file is treated as unavailable, never as an unbounded allocation.
fn read_proc_launch_token(pid: u32) -> ProcLaunchToken {
    let Ok(file) = std::fs::File::open(format!("/proc/{pid}/environ")) else {
        return ProcLaunchToken::Unavailable;
    };
    let mut data = Vec::with_capacity(MAX_PROC_ENVIRON_BYTES + 1);
    if file
        .take(MAX_PROC_ENVIRON_BYTES as u64 + 1)
        .read_to_end(&mut data)
        .is_err()
        || data.len() > MAX_PROC_ENVIRON_BYTES
    {
        return ProcLaunchToken::Unavailable;
    }
    let mut found = None;
    for entry in data.split(|byte| *byte == 0) {
        let Some(rest) = entry.strip_prefix(b"PIKES_LAUNCH_TOKEN=") else {
            continue;
        };
        let value = std::str::from_utf8(rest)
            .ok()
            .and_then(parse_launch_token_hex);
        found = Some(value);
    }
    match found {
        Some(value) => ProcLaunchToken::Present(value),
        None => ProcLaunchToken::Absent,
    }
}

/// Process-group leader identity captured at spawn. A stale numeric PGID is
/// never signalled after reuse: `/proc/<pgid>/stat` must still report the same
/// process-group id and start time (field 22).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GroupRecord {
    pgid: u32,
    start_time: Option<u64>,
}

pub(super) struct SessionChild {
    child: Child,
    pgid: u32,
    start_time: Option<u64>,
    locker_launcher: bool,
    pidfd: Option<OwnedFd>,
}

impl SessionChild {
    fn record(&self) -> GroupRecord {
        GroupRecord {
            pgid: self.pgid,
            start_time: self.start_time,
        }
    }
}

fn parse_proc_stat(text: &str) -> Option<(u64, u32)> {
    let end = text.rfind(')')?;
    let mut fields = text[end + 1..].split_whitespace();
    let _state = fields.next()?;
    let _ppid = fields.next()?;
    let pgrp = fields.next()?.parse().ok()?;
    for _ in 0..16 {
        fields.next()?;
    }
    let start_time = fields.next()?.parse().ok()?;
    Some((start_time, pgrp))
}

fn process_identity(pid: u32) -> Option<(u64, u32)> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    parse_proc_stat(&text)
}

fn identity_matches(record: GroupRecord, actual: Option<(u64, u32)>) -> bool {
    let Some(start_time) = record.start_time else {
        return false;
    };
    matches!(actual, Some((actual_start, pgrp)) if actual_start == start_time && pgrp == record.pgid)
}

fn signal_group(record: GroupRecord, signal: Signal) {
    if !identity_matches(record, process_identity(record.pgid)) {
        return;
    }
    if let Some(pid) = Pid::from_raw(record.pgid as i32) {
        let _ = kill_process_group(pid, signal);
    }
}

pub(super) struct SessionExec {
    pub(super) children: Vec<SessionChild>,
    recent_groups: VecDeque<GroupRecord>,
    launch_runtime_dir: PathBuf,
    wayland_display: PathBuf,
    identity_signature: Option<String>,
    pub(super) session_bus_address: Option<String>,
    /// Session base env (explicit session/control updates) plus the adapter's
    /// accepted config env overlay. The overlay always wins and its keys are
    /// replaced atomically only on accepted install/reload commit. Both maps
    /// together stay within the bounded protocol envelope.
    base_env: BTreeMap<String, String>,
    config_env: BTreeMap<String, String>,
    pub(super) startup_done: BTreeSet<u32>,
    /// Bounded generic launch placements awaiting the first toplevel map of
    /// their spawned process (60 s expiry, one-shot consumption).
    pending_launches: Vec<PendingLaunch>,
    /// One-shot grants created only when the authority itself dispatches an
    /// alias whose binding allows locked operation. Consumed by exactly one
    /// `session-exec` while locked; cleared on unlock/disconnect.
    pub(super) locked_grants: u32,
    pub(super) spawned_total: u64,
    pub(super) rejected_total: u64,
    pub(super) failed_total: u64,
    pub(super) reaped_total: u64,
    pub(super) startup_skipped: u64,
}

impl SessionExec {
    pub(super) fn for_session(config: &super::SessionConfig) -> Result<Self, String> {
        if let Some(address) = config.session_bus_address.as_deref() {
            if !valid_bus_address(address) {
                return Err(
                    "invalid --session-bus-address: expected 1..=512 printable non-control bytes"
                        .to_string(),
                );
            }
        }
        let runtime_dir = std::fs::canonicalize(&config.runtime_dir)
            .map_err(|e| format!("canonicalize runtime dir: {e}"))?;
        let bus = config.session_bus_address.clone().or_else(|| {
            std::env::var("DBUS_SESSION_BUS_ADDRESS")
                .ok()
                .filter(|address| valid_bus_address(address))
        });
        let launch_runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute() && dir.is_dir())
            .and_then(|dir| std::fs::canonicalize(dir).ok())
            .unwrap_or_else(|| runtime_dir.clone());
        let mut exec = Self::new(runtime_dir, &config.socket_name, bus);
        exec.launch_runtime_dir = launch_runtime_dir;
        Ok(exec)
    }

    pub(super) fn new(
        runtime_dir: PathBuf,
        socket_name: &str,
        bus_address: Option<String>,
    ) -> Self {
        let wayland_display = runtime_dir.join(socket_name);
        let launch_runtime_dir = runtime_dir.clone();
        Self {
            children: Vec::new(),
            recent_groups: VecDeque::new(),
            launch_runtime_dir,
            wayland_display,
            identity_signature: None,
            session_bus_address: bus_address,
            base_env: BTreeMap::new(),
            config_env: BTreeMap::new(),
            startup_done: BTreeSet::new(),
            pending_launches: Vec::new(),
            locked_grants: 0,
            spawned_total: 0,
            rejected_total: 0,
            failed_total: 0,
            reaped_total: 0,
            startup_skipped: 0,
        }
    }

    pub(super) fn needs_reap_poll(&self) -> bool {
        self.children.iter().any(|child| child.pidfd.is_none())
    }

    pub(super) fn child_pidfds(&self) -> impl Iterator<Item = &OwnedFd> {
        self.children
            .iter()
            .filter_map(|child| child.pidfd.as_ref())
    }

    /// Process group of the single live marked locker-launcher session child,
    /// if any. Cleared as soon as the child exits and is reaped.
    pub(super) fn locker_launcher_group(&self) -> Option<u32> {
        self.children
            .iter()
            .find(|child| child.locker_launcher)
            .map(|child| child.pgid)
    }

    /// True only while a live session child explicitly marked as the
    /// locker-launcher role owns `pgid`. Rejected/dead/stale groups never
    /// match.
    pub(super) fn has_live_locker_group(&self, pgid: u32) -> bool {
        self.locker_launcher_group() == Some(pgid)
    }

    /// Register the session's compatibility adapter identity once. Same
    /// signature is idempotent; a conflicting replacement is rejected for the
    /// session lifetime (adapter replacement keeps the session identity).
    pub(super) fn identity_signature(&self) -> Option<&str> {
        self.identity_signature.as_deref()
    }

    pub(super) fn set_identity_signature(&mut self, signature: &str) -> Result<(), &'static str> {
        reject_if(!valid_signature(signature), "invalid")?;
        match self.identity_signature.as_deref() {
            None => {
                self.identity_signature = Some(signature.to_string());
                Ok(())
            }
            Some(current) if current == signature => Ok(()),
            Some(_) => Err("conflict"),
        }
    }

    pub(super) fn env_count(&self) -> usize {
        let mut count = self.base_env.len();
        for key in self.config_env.keys() {
            count += usize::from(!self.base_env.contains_key(key));
        }
        count
    }

    pub(super) fn grant_locked_dispatch(&mut self) {
        self.locked_grants = self.locked_grants.saturating_add(1);
    }

    pub(super) fn take_locked_grant(&mut self) -> bool {
        if self.locked_grants == 0 {
            return false;
        }
        self.locked_grants -= 1;
        true
    }

    fn remember_group(&mut self, record: GroupRecord) {
        self.recent_groups
            .retain_compact(|entry| entry.pgid != record.pgid);
        self.recent_groups.push_back(record);
        while self.recent_groups.len() > MAX_RECENT_GROUPS {
            self.recent_groups.pop_front();
        }
    }

    /// Nonblocking reap of exited direct children; process groups are retained
    /// (bounded) so session shutdown can still terminate detached descendants.
    pub(super) fn reap(&mut self) {
        let mut index = 0;
        while index < self.children.len() {
            let exited = match self.children[index].child.try_wait() {
                Ok(None) => false,
                Ok(Some(_)) | Err(_) => true,
            };
            if exited {
                let child = self.children.remove(index);
                self.reaped_total = self.reaped_total.saturating_add(1);
                self.remember_group(child.record());
            } else {
                index += 1;
            }
        }
    }

    /// Build a session child command with overlays first and protected session
    /// identity applied last, so neither base nor config env can override it.
    fn build_command(&self, command: &str, launch_token: Option<u128>) -> Command {
        let mut cmd = Command::new("sh");
        cmd.arg("-c")
            .arg(command)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .envs(self.base_env.iter())
            .envs(self.config_env.iter());
        cmd.env("WAYLAND_DISPLAY", &self.wayland_display);
        cmd.env("XDG_RUNTIME_DIR", &self.launch_runtime_dir);
        cmd.env_remove("WAYLAND_SOCKET");
        cmd.env_remove("DISPLAY");
        match &self.identity_signature {
            Some(signature) => {
                cmd.env("HYPRLAND_INSTANCE_SIGNATURE", signature);
            }
            None => {
                cmd.env_remove("HYPRLAND_INSTANCE_SIGNATURE");
            }
        }
        match &self.session_bus_address {
            Some(address) => {
                cmd.env("DBUS_SESSION_BUS_ADDRESS", address);
            }
            None => {
                cmd.env_remove("DBUS_SESSION_BUS_ADDRESS");
            }
        }
        match launch_token {
            Some(token) => {
                cmd.env(LAUNCH_TOKEN_ENV, format!("{token:032x}"));
            }
            None => {
                cmd.env_remove(LAUNCH_TOKEN_ENV);
            }
        }
        cmd
    }

    fn prune_pending_launches(&mut self, now: Instant) {
        self.pending_launches
            .retain_compact(|entry| entry.expires > now);
    }

    /// Consume the one-shot launch placement for one newly mapped toplevel
    /// process. Token match via `/proc/<pid>/environ` takes precedence over the
    /// spawned-pid fallback (pinned Hyprland exec rule match order); expired,
    /// unknown or already consumed placements return `None`.
    pub(super) fn take_launch_placement(&mut self, client_pid: u32) -> Option<LaunchPlacement> {
        self.prune_pending_launches(Instant::now());
        if self.pending_launches.is_empty() {
            return None;
        }
        let index = if client_pid > 1 {
            match read_proc_launch_token(client_pid) {
                ProcLaunchToken::Present(Some(token)) => self
                    .pending_launches
                    .iter()
                    .position(|entry| entry.token == token),
                ProcLaunchToken::Present(None) => return None,
                ProcLaunchToken::Unavailable | ProcLaunchToken::Absent => self
                    .pending_launches
                    .iter()
                    .position(|entry| entry.pid == client_pid),
            }
        } else {
            None
        };
        index.map(|index| self.pending_launches.remove(index).placement)
    }

    pub(super) fn exec(
        &mut self,
        command: &str,
        startup: Option<u32>,
        locker_launcher: bool,
        placement: Option<&LaunchPlacement>,
    ) -> ExecStatus {
        self.reap();
        self.prune_pending_launches(Instant::now());
        if let Some(index) = startup {
            if self.startup_done.contains(&index) {
                self.startup_skipped = self.startup_skipped.saturating_add(1);
                return ExecStatus::Skipped(index);
            }
        }
        if self.children.len() >= MAX_SESSION_CHILDREN {
            self.rejected_total = self.rejected_total.saturating_add(1);
            return ExecStatus::Full;
        }
        if locker_launcher && self.locker_launcher_group().is_some() {
            self.rejected_total = self.rejected_total.saturating_add(1);
            return ExecStatus::RoleBusy;
        }
        let launch_token = if placement.is_some() {
            if self.pending_launches.len() >= MAX_PENDING_LAUNCHES {
                self.rejected_total = self.rejected_total.saturating_add(1);
                return ExecStatus::PlacementFull;
            }
            let Some(token) = generate_launch_token() else {
                self.failed_total = self.failed_total.saturating_add(1);
                return ExecStatus::SpawnFailed;
            };
            Some(token)
        } else {
            None
        };
        let mut cmd = self.build_command(command, launch_token);
        match cmd.spawn() {
            Ok(child) => {
                let pid = child.id();
                let start_time = process_identity(pid).map(|(start_time, _)| start_time);
                let pidfd = Pid::from_raw(pid as i32)
                    .and_then(|pid| pidfd_open(pid, PidfdFlags::empty()).ok());
                self.children.push(SessionChild {
                    child,
                    pgid: pid,
                    start_time,
                    locker_launcher,
                    pidfd,
                });
                if let (Some(token), Some(placement)) = (launch_token, placement) {
                    self.pending_launches.push(PendingLaunch {
                        token,
                        pid,
                        placement: placement.clone(),
                        expires: Instant::now() + LAUNCH_PLACEMENT_TTL,
                    });
                }
                if let Some(index) = startup {
                    self.startup_done.insert(index);
                }
                self.spawned_total = self.spawned_total.saturating_add(1);
                ExecStatus::Spawned(pid)
            }
            Err(_) => {
                self.failed_total = self.failed_total.saturating_add(1);
                ExecStatus::SpawnFailed
            }
        }
    }

    fn combined_fits(base: &BTreeMap<String, String>, config: &BTreeMap<String, String>) -> bool {
        let mut count = 0usize;
        let mut total = 0usize;
        for (key, value) in base {
            if !config.contains_key(key) {
                count += 1;
                total += key.len() + value.len();
            }
        }
        for (key, value) in config {
            count += 1;
            total += key.len() + value.len();
        }
        count <= MAX_ENV_ENTRIES && total <= MAX_ENV_TOTAL_BYTES
    }

    /// Insert/replace one env entry without mutating the authority's own
    /// process environment. `runtime` updates the adapter overlay; otherwise
    /// the session base map is updated. The effective combined map stays
    /// within the 128-entry/4096-byte adapter protocol bounds.
    pub(super) fn set_env_var(
        &mut self,
        name: &str,
        value: &str,
        runtime: bool,
    ) -> Result<(), &'static str> {
        reject_if(!valid_env_name(name) || !valid_env_value(value), "invalid")?;
        let mut candidate = if runtime {
            self.config_env.clone()
        } else {
            self.base_env.clone()
        };
        candidate.insert(name.to_string(), value.to_string());
        let fits = if runtime {
            Self::combined_fits(&self.base_env, &candidate)
        } else {
            Self::combined_fits(&candidate, &self.config_env)
        };
        reject_if(!fits, "limit")?;
        if runtime {
            self.config_env = candidate;
        } else {
            self.base_env = candidate;
        }
        Ok(())
    }

    pub(super) fn can_apply_config_env(&self, config: &BTreeMap<String, String>) -> bool {
        Self::combined_fits(&self.base_env, config)
    }

    /// Apply the adapter's accepted config env overlay. Called only after an
    /// install/reload commit (never for staged or rejected candidates).
    pub(super) fn apply_config_env(&mut self, config: &BTreeMap<String, String>) -> bool {
        if !Self::combined_fits(&self.base_env, config) {
            return false;
        }
        self.config_env = config.clone();
        true
    }

    /// Signal every tracked session process group on clean shutdown. The
    /// authority event loop never blocks on process completion: send TERM,
    /// reap whatever has already exited nonblockingly, then KILL any remaining
    /// group and drop the child handles (the exiting authority's init reaps the
    /// direct children).
    pub(super) fn shutdown(&mut self) {
        if self.children.is_empty() && self.recent_groups.is_empty() {
            return;
        }
        self.reap();
        let mut groups: Vec<GroupRecord> = Vec::new();
        for child in &self.children {
            let record = child.record();
            if !groups.iter().any(|entry| entry.pgid == record.pgid) {
                groups.push(record);
            }
        }
        for record in self.recent_groups.drain(..) {
            if !groups.iter().any(|entry| entry.pgid == record.pgid) {
                groups.push(record);
            }
        }
        for &record in &groups {
            signal_group(record, Signal::TERM);
        }
        self.reap();
        for &record in &groups {
            signal_group(record, Signal::KILL);
        }
        self.children.clear();
        self.recent_groups.clear();
    }
}

impl Drop for SessionExec {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(text: &str) -> String {
        text.bytes().map(|b| format!("{b:02x}")).collect()
    }

    fn new_exec() -> SessionExec {
        SessionExec::new(
            PathBuf::from("/tmp/pikes-unit-session"),
            "wayland-0",
            Some("unix:path=/tmp/pikes-unit-bus".to_string()),
        )
    }

    fn env_override(cmd: &Command, key: &str) -> Option<Option<String>> {
        cmd.get_envs()
            .find(|(name, _)| *name == std::ffi::OsStr::new(key))
            .map(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
    }

    fn args(command: &str, startup: Option<u32>, locker_launcher: bool) -> ExecArgs {
        ExecArgs {
            command: command.to_string(),
            startup,
            locker_launcher,
            placement: None,
        }
    }

    #[test]
    fn command_and_env_lines_validate_closed_and_bounded() {
        let cmd = hex("echo hi");
        assert_eq!(parse_exec_args(&[&cmd]), Ok(args("echo hi", None, false)));
        assert_eq!(
            parse_exec_args(&[&cmd, "startup", "3"]),
            Ok(args("echo hi", Some(3), false))
        );
        assert_eq!(
            parse_exec_args(&[&cmd, "role", "locker-launcher"]),
            Ok(args("echo hi", None, true))
        );
        assert_eq!(
            parse_exec_args(&[&cmd, "startup", "3", "role", "locker-launcher"]),
            Ok(args("echo hi", Some(3), true))
        );
        // Modifiers are order-independent and a placement spec is parsed
        // into the closed generic launch placement.
        let placement_spec = "float=1,nofocus=1,size=1280x800,ws=special:71636f6e736f6c6531:0";
        let parsed = parse_exec_args(&[
            &cmd,
            "placement",
            placement_spec,
            "role",
            "locker-launcher",
            "startup",
            "9",
        ])
        .expect("ordered exec args");
        assert_eq!(parsed.command, "echo hi");
        assert_eq!(parsed.startup, Some(9));
        assert!(parsed.locker_launcher);
        let placement = parsed.placement.expect("placement parsed");
        assert_eq!(placement.floating, Some(true));
        assert_eq!(placement.no_initial_focus, Some(true));
        assert_eq!(placement.size, Some((1280, 800)));
        let special = SpecialWorkspaceName::parse("qconsole1").unwrap();
        assert_eq!(
            placement.workspace,
            Some(WorkspacePlacement::Special {
                name: special,
                silent: false
            })
        );
        for bad in [
            vec![],
            vec![""],
            vec!["zz"],
            vec![&hex("bad\ncmd")],
            vec![&hex("cmd"), "startup"],
            vec![&hex("cmd"), "startup", "0"],
            vec![&hex("cmd"), "startup", "4097"],
            vec![&hex("cmd"), "startup", "1", "startup", "2"],
            vec![&hex("cmd"), "extra"],
            vec![&hex("cmd"), "role", "other"],
            vec![&hex("cmd"), "role", "locker-launcher", "extra"],
            vec![
                &hex("cmd"),
                "role",
                "locker-launcher",
                "role",
                "locker-launcher",
            ],
            vec![&hex("cmd"), "placement"],
            vec![&hex("cmd"), "placement", ""],
            vec![
                &hex("cmd"),
                "placement",
                "float=1",
                "placement",
                "nofocus=1",
            ],
            vec![&hex("cmd"), "placement", "opacity=1"],
            vec![&hex("cmd"), "placement", "float=1,float=0"],
            vec![&hex("cmd"), "placement", "size=0x10"],
            vec![&hex("cmd"), "placement", "size=16385x10"],
            vec![&hex("cmd"), "placement", "ws=slot:0:0"],
            vec![&hex("cmd"), "placement", "ws=slot:11:0"],
            vec![&hex("cmd"), "placement", "ws=slot:01:0"],
            vec![&hex("cmd"), "placement", "ws=slot:1:2"],
            vec![&hex("cmd"), "placement", "ws=special:zz:0"],
            vec![&hex("cmd"), "placement", "ws=special:61ff:0"],
            vec![&hex("cmd"), "placement", "ws=special:2f:0"],
            vec![&hex("cmd"), "placement", "ws=special::0"],
        ] {
            assert!(parse_exec_args(&bad).is_err(), "{bad:?}");
        }
        let long_spec = format!("float=1,{}", "x".repeat(193));
        assert!(parse_exec_args(&[&hex("cmd"), "placement", &long_spec]).is_err());
        assert_eq!(
            parse_exec_args(&[
                &hex("cmd"),
                "placement",
                "float=0,nofocus=1,size=1x16384,ws=slot:10:1"
            ])
            .expect("valid placement")
            .placement,
            Some(LaunchPlacement {
                floating: Some(false),
                no_initial_focus: Some(true),
                size: Some((1, 16384)),
                workspace: Some(WorkspacePlacement::Slot {
                    index: 9,
                    silent: true
                }),
            })
        );
        assert_eq!(
            parse_env_args(&["GOOD_NAME", &hex("value")]),
            Ok(("GOOD_NAME".to_string(), "value".to_string(), false))
        );
        assert_eq!(
            parse_env_args(&["GOOD_NAME", &hex("value"), "runtime"]),
            Ok(("GOOD_NAME".to_string(), "value".to_string(), true))
        );
        assert_eq!(
            parse_env_args(&["EMPTY", "-"]),
            Ok(("EMPTY".to_string(), String::new(), false))
        );
        for bad in [
            vec!["bad-name", "61"],
            vec!["1BAD", "61"],
            vec!["GOOD", ""],
            vec!["GOOD", "zz"],
            vec!["GOOD", &hex("bad\nvalue")],
            vec!["GOOD"],
            vec!["GOOD", "61", "other"],
        ] {
            assert!(parse_env_args(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn config_env_commit_replaces_overlay_and_preserves_base() {
        let mut exec = new_exec();
        exec.set_env_var("BASE", "keep", false).expect("base env");
        let mut config = BTreeMap::new();
        config.insert("CONFIG_A".to_string(), "one".to_string());
        config.insert("BASE".to_string(), "overlay".to_string());
        assert!(exec.can_apply_config_env(&config));
        assert!(exec.apply_config_env(&config));
        assert_eq!(exec.env_count(), 2);
        let mut replacement = BTreeMap::new();
        replacement.insert("CONFIG_B".to_string(), "two".to_string());
        assert!(exec.apply_config_env(&replacement));
        assert!(!exec.config_env.contains_key("CONFIG_A"));
        assert_eq!(
            exec.config_env.get("CONFIG_B").map(String::as_str),
            Some("two")
        );
        assert_eq!(exec.base_env.get("BASE").map(String::as_str), Some("keep"));
        let too_many: BTreeMap<String, String> = (0..MAX_ENV_ENTRIES + 1)
            .map(|index| (format!("V{index}"), "x".to_string()))
            .collect();
        assert!(!exec.can_apply_config_env(&too_many));
        exec.set_env_var("RUNTIME", "v", true).expect("runtime env");
        assert_eq!(
            exec.config_env.get("RUNTIME").map(String::as_str),
            Some("v")
        );
        assert!(exec.set_env_var("BAD-NAME", "v", false).is_err());
        assert!(exec
            .set_env_var("BIG", &"x".repeat(MAX_ENV_VALUE_BYTES + 1), false)
            .is_err());
    }

    #[test]
    fn child_exit_wakes_pidfd_without_reap_poll_timer() {
        use rustix::event::{poll, PollFd, PollFlags, Timespec};
        use std::time::Instant;

        let mut exec = new_exec();
        assert!(matches!(
            exec.exec("true", None, false, None),
            ExecStatus::Spawned(_)
        ));
        assert!(
            !exec.needs_reap_poll(),
            "pidfd path must not need the timer"
        );
        let pidfd = exec.child_pidfds().next().expect("child pidfd");
        let mut fds = [PollFd::new(pidfd, PollFlags::IN)];
        let timeout = Timespec::try_from(Duration::from_millis(100)).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut readable = false;
        while Instant::now() < deadline {
            poll(&mut fds, Some(&timeout)).expect("poll child pidfd");
            if fds[0]
                .revents()
                .intersects(PollFlags::IN | PollFlags::HUP | PollFlags::ERR)
            {
                readable = true;
                break;
            }
        }
        assert!(readable, "pidfd must become readable when the child exits");
        exec.reap();
        assert_eq!(exec.children.len(), 0);
        assert_eq!(exec.reaped_total, 1);
    }

    #[test]
    fn locker_launcher_role_is_bounded_and_clears_when_dead() {
        let mut exec = new_exec();
        let ExecStatus::Spawned(pgid) = exec.exec("sleep 5", None, true, None) else {
            panic!("marked child spawn");
        };
        assert_eq!(exec.locker_launcher_group(), Some(pgid));
        assert!(exec.has_live_locker_group(pgid));
        assert!(matches!(
            exec.exec("sleep 5", None, true, None),
            ExecStatus::RoleBusy
        ));
        exec.shutdown();
        assert_eq!(exec.locker_launcher_group(), None);
        assert!(!exec.has_live_locker_group(pgid));
        assert!(matches!(
            exec.exec("true", None, true, None),
            ExecStatus::Spawned(_)
        ));
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            exec.reap();
            if exec.locker_launcher_group().is_none() {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "dead marked child must clear"
            );
            std::thread::yield_now();
        }
        let stale = pgid;
        assert!(!exec.has_live_locker_group(stale));
    }

    #[test]
    fn protected_session_identity_wins_after_base_and_config_overlays() {
        let runtime = PathBuf::from("/tmp/pikes-protected-runtime");
        let mut exec = SessionExec::new(
            runtime.clone(),
            "wayland-0",
            Some("unix:path=/tmp/pikes-session-bus".to_string()),
        );
        for (name, value) in [
            ("PATH", "/usr/bin:/bin"),
            ("HOME", "/home/session-user"),
            ("WAYLAND_DISPLAY", "evil-overlay"),
            ("WAYLAND_SOCKET", "9"),
            ("XDG_RUNTIME_DIR", "/evil/runtime"),
            ("HYPRLAND_INSTANCE_SIGNATURE", "evil-signature"),
            ("DISPLAY", ":99"),
            ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/evil/bus"),
        ] {
            exec.set_env_var(name, value, false).expect("base env");
        }
        let mut config = BTreeMap::new();
        for (name, value) in [
            ("WAYLAND_DISPLAY", "evil-config-display"),
            ("WAYLAND_SOCKET", "7"),
            ("XDG_RUNTIME_DIR", "/evil/config/runtime"),
            ("HYPRLAND_INSTANCE_SIGNATURE", "evil-config-signature"),
            ("DISPLAY", ":98"),
            ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/evil/config-bus"),
            ("XCURSOR_THEME", "Adwaita"),
        ] {
            config.insert(name.to_string(), value.to_string());
        }
        assert!(exec.apply_config_env(&config));
        let cmd = exec.build_command("true", None);
        let expected_display = runtime.join("wayland-0");
        assert!(expected_display.is_absolute());
        assert_eq!(
            env_override(&cmd, "WAYLAND_DISPLAY"),
            Some(Some(expected_display.to_string_lossy().into_owned()))
        );
        assert_eq!(
            env_override(&cmd, "XDG_RUNTIME_DIR"),
            Some(Some(runtime.to_string_lossy().into_owned()))
        );
        assert_eq!(env_override(&cmd, "WAYLAND_SOCKET"), Some(None));
        assert_eq!(env_override(&cmd, "DISPLAY"), Some(None));
        assert_eq!(
            env_override(&cmd, "HYPRLAND_INSTANCE_SIGNATURE"),
            Some(None)
        );
        assert_eq!(
            env_override(&cmd, "DBUS_SESSION_BUS_ADDRESS"),
            Some(Some("unix:path=/tmp/pikes-session-bus".to_string()))
        );
        assert_eq!(
            env_override(&cmd, "PATH"),
            Some(Some("/usr/bin:/bin".to_string()))
        );
        assert_eq!(
            env_override(&cmd, "HOME"),
            Some(Some("/home/session-user".to_string()))
        );
        assert_eq!(
            env_override(&cmd, "XCURSOR_THEME"),
            Some(Some("Adwaita".to_string()))
        );
        exec.set_identity_signature("pikes-test-sig").expect("sig");
        let cmd = exec.build_command("true", None);
        assert_eq!(
            env_override(&cmd, "HYPRLAND_INSTANCE_SIGNATURE"),
            Some(Some("pikes-test-sig".to_string()))
        );
        assert_eq!(env_override(&cmd, LAUNCH_TOKEN_ENV), Some(None));
        let cmd = exec.build_command("true", Some(0x1234));
        assert_eq!(
            env_override(&cmd, LAUNCH_TOKEN_ENV),
            Some(Some(format!("{:032x}", 0x1234u128)))
        );
        let mut no_bus = SessionExec::new(runtime, "wayland-0", None);
        no_bus
            .set_env_var("DBUS_SESSION_BUS_ADDRESS", "evil", false)
            .unwrap();
        let cmd = no_bus.build_command("true", None);
        assert_eq!(env_override(&cmd, "DBUS_SESSION_BUS_ADDRESS"), Some(None));
    }

    #[test]
    fn identity_signature_validation_conflict_and_idempotence() {
        assert_eq!(
            parse_identity_args(&["signature", "pikes-a.1_b-2"]),
            Ok("pikes-a.1_b-2")
        );
        for bad in [
            vec![],
            vec!["signature"],
            vec!["signature", ""],
            vec!["signature", "."],
            vec!["signature", ".."],
            vec!["signature", "bad/sig"],
            vec!["signature", "bad sig"],
            vec!["other", "sig"],
        ] {
            assert!(parse_identity_args(&bad).is_err(), "{bad:?}");
        }
        assert!(parse_identity_args(&["signature", &"a".repeat(65)]).is_err());
        assert_eq!(
            parse_identity_args(&["signature", "sig", "extra"]),
            Err("usage")
        );
        let mut exec = new_exec();
        assert_eq!(exec.identity_signature(), None);
        assert_eq!(exec.set_identity_signature("sig-a"), Ok(()));
        assert_eq!(exec.set_identity_signature("sig-a"), Ok(()));
        assert_eq!(exec.set_identity_signature("sig-b"), Err("conflict"));
        assert_eq!(exec.identity_signature(), Some("sig-a"));
        assert_eq!(exec.set_identity_signature(""), Err("invalid"));
        assert_eq!(exec.identity_signature(), Some("sig-a"));
    }

    #[test]
    fn bus_address_validation_is_bounded_and_printable() {
        assert!(valid_bus_address("unix:path=/run/user/1000/pikes-bus"));
        assert!(valid_bus_address("unix:abstract=pikes-bus"));
        assert!(!valid_bus_address(""));
        assert!(!valid_bus_address("unix:path=/tmp/bus\n"));
        assert!(!valid_bus_address("unix:path=/tmp/bus\r"));
        assert!(!valid_bus_address("unix:path=/tmp/bus\u{7f}"));
        assert!(!valid_bus_address(&"a".repeat(MAX_ENV_VALUE_BYTES + 1)));
        assert!(valid_bus_address(&"a".repeat(MAX_ENV_VALUE_BYTES)));
    }

    fn sample_placement() -> LaunchPlacement {
        LaunchPlacement {
            floating: Some(true),
            no_initial_focus: Some(true),
            size: Some((1280, 800)),
            workspace: Some(WorkspacePlacement::Special {
                name: SpecialWorkspaceName::parse("qconsole").unwrap(),
                silent: true,
            }),
        }
    }

    #[test]
    fn launch_placement_token_env_pid_fallback_and_one_shot() {
        let mut exec = new_exec();
        let placement = sample_placement();
        let ExecStatus::Spawned(pid) =
            exec.exec("exec env -u PIKES_LAUNCH_TOKEN sleep 5", None, false, None)
        else {
            panic!("spawn pid fallback child");
        };
        exec.pending_launches.push(PendingLaunch {
            token: 0x1234_5678,
            pid,
            placement: placement.clone(),
            expires: Instant::now() + LAUNCH_PLACEMENT_TTL,
        });
        assert_eq!(exec.take_launch_placement(pid), Some(placement));
        assert_eq!(exec.take_launch_placement(pid), None);
        assert!(exec.pending_launches.is_empty());
        exec.shutdown();
    }

    #[test]
    fn launch_placement_descendant_environ_token_matches_and_is_consumed() {
        let mut exec = new_exec();
        let placement = sample_placement();
        let marker = std::env::temp_dir().join(format!(
            "pikes-launch-descendant-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let command = format!("sleep 20 & echo $! > {}; wait", marker.to_string_lossy());
        let ExecStatus::Spawned(child_pid) = exec.exec(&command, None, false, Some(&placement))
        else {
            panic!("spawn descendant child");
        };
        let deadline = Instant::now() + Duration::from_secs(3);
        let descendant = loop {
            if let Some(pid) = std::fs::read_to_string(&marker)
                .ok()
                .and_then(|text| text.trim().parse::<u32>().ok())
            {
                break pid;
            }
            assert!(
                Instant::now() < deadline,
                "descendant pid marker not written"
            );
            std::thread::yield_now();
        };
        assert_ne!(descendant, child_pid);
        let token = exec.pending_launches[0].token;
        assert_eq!(
            env_override(&exec.build_command("true", Some(token)), LAUNCH_TOKEN_ENV),
            Some(Some(format!("{token:032x}")))
        );
        assert_eq!(exec.take_launch_placement(descendant), Some(placement));
        assert_eq!(exec.take_launch_placement(child_pid), None);
        assert!(exec.pending_launches.is_empty());
        exec.shutdown();
        let _ = std::fs::remove_file(marker);
    }

    #[test]
    fn launch_placement_expiry_and_capacity_are_bounded() {
        let mut exec = new_exec();
        let placement = sample_placement();
        exec.pending_launches.push(PendingLaunch {
            token: 0xabc,
            pid: 4242,
            placement: placement.clone(),
            expires: Instant::now() - Duration::from_secs(1),
        });
        assert_eq!(exec.take_launch_placement(999999), None);
        assert!(exec.pending_launches.is_empty());
        for index in 0..MAX_PENDING_LAUNCHES {
            exec.pending_launches.push(PendingLaunch {
                token: u128::from(index as u64 + 1),
                pid: 5000 + index as u32,
                placement: placement.clone(),
                expires: Instant::now() + LAUNCH_PLACEMENT_TTL,
            });
        }
        assert!(matches!(
            exec.exec("sleep 5", None, false, Some(&placement)),
            ExecStatus::PlacementFull
        ));
        assert_eq!(exec.children.len(), 0);
        assert!(matches!(
            exec.exec("true", None, false, None),
            ExecStatus::Spawned(_)
        ));
        exec.shutdown();
    }

    #[test]
    fn pgid_identity_rejects_reused_or_mismatched_groups() {
        let text = "123 (comm ) weird) R 1 123 123 0 -1 0 0 0 0 0 0 0 0 0 0 0 1 0 98765 0";
        assert_eq!(parse_proc_stat(text), Some((98765, 123)));
        assert_eq!(parse_proc_stat("malformed"), None);
        let record = GroupRecord {
            pgid: 123,
            start_time: Some(98765),
        };
        assert!(identity_matches(record, Some((98765, 123))));
        assert!(!identity_matches(record, Some((98766, 123))));
        assert!(!identity_matches(record, Some((98765, 124))));
        assert!(!identity_matches(record, None));
        assert!(!identity_matches(
            GroupRecord {
                pgid: 123,
                start_time: None,
            },
            Some((98765, 123))
        ));
        let self_pid = std::process::id();
        let (start_time, pgrp) = process_identity(self_pid).expect("self proc stat");
        assert!(identity_matches(
            GroupRecord {
                pgid: pgrp,
                start_time: Some(start_time),
            },
            Some((start_time, pgrp))
        ));
        assert!(!identity_matches(
            GroupRecord {
                pgid: pgrp,
                start_time: Some(start_time.wrapping_add(1)),
            },
            Some((start_time, pgrp))
        ));
    }
}
