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

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::os::fd::OwnedFd;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use rustix::process::{kill_process_group, pidfd_open, Pid, PidfdFlags, Signal};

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

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn decode_hex(hex: &str, max_bytes: usize) -> Result<Vec<u8>, &'static str> {
    if hex.is_empty() || !hex.len().is_multiple_of(2) || hex.len() > max_bytes.saturating_mul(2) {
        return Err("invalid");
    }
    let raw = hex.as_bytes();
    let mut out = Vec::with_capacity(raw.len() / 2);
    let mut index = 0;
    while index < raw.len() {
        let hi = hex_digit(raw[index]).ok_or("invalid")?;
        let lo = hex_digit(raw[index + 1]).ok_or("invalid")?;
        out.push((hi << 4) | lo);
        index += 2;
    }
    Ok(out)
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

/// Parse `session-exec <hex-command> [startup <index>] [role locker-launcher]`.
/// The authority independently revalidates the printable, non-control 1..=1024
/// byte command envelope; the adapter is outside the trusted boundary.
pub(super) fn parse_exec_args(
    tokens: &[&str],
) -> Result<(String, Option<u32>, bool), &'static str> {
    let (hex, startup_raw, locker_launcher) = match tokens {
        [hex] => (*hex, None, false),
        [hex, "startup", raw] => (*hex, Some(*raw), false),
        [hex, "role", "locker-launcher"] => (*hex, None, true),
        [hex, "startup", raw, "role", "locker-launcher"] => (*hex, Some(*raw), true),
        _ => return Err("usage"),
    };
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
    let startup = match startup_raw {
        None => None,
        Some(raw) => {
            if raw.is_empty() || raw.len() > 10 || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err("invalid");
            }
            let index: u32 = raw.parse().map_err(|_| "invalid")?;
            if index == 0 || index > MAX_STARTUP_INDEX {
                return Err("invalid");
            }
            Some(index)
        }
    };
    Ok((command.to_string(), startup, locker_launcher))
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
    if !valid_env_name(name) {
        return Err("invalid");
    }
    let value = if hex == "-" {
        String::new()
    } else {
        if hex.is_empty() || hex.len() > MAX_ENV_VALUE_BYTES * 2 {
            return Err("invalid");
        }
        String::from_utf8(decode_hex(hex, MAX_ENV_VALUE_BYTES)?).map_err(|_| "invalid")?
    };
    if !valid_env_value(&value) {
        return Err("invalid");
    }
    Ok((name.to_string(), value, runtime))
}

pub(super) enum ExecStatus {
    Spawned(u32),
    Skipped(u32),
    Full,
    RoleBusy,
    SpawnFailed,
}

/// Process-group leader identity captured at spawn. A stale numeric PGID is
/// never signalled after reuse: `/proc/<pgid>/stat` must still report the same
/// process-group id and start time (field 22).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GroupRecord {
    pgid: u32,
    start_time: Option<u64>,
}

struct SessionChild {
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

fn read_start_time(pid: u32) -> Option<u64> {
    process_identity(pid).map(|(start_time, _)| start_time)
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
    children: Vec<SessionChild>,
    recent_groups: VecDeque<GroupRecord>,
    launch_runtime_dir: PathBuf,
    wayland_display: PathBuf,
    identity_signature: Option<String>,
    session_bus_address: Option<String>,
    /// Session base env (explicit session/control updates) plus the adapter's
    /// accepted config env overlay. The overlay always wins and its keys are
    /// replaced atomically only on accepted install/reload commit. Both maps
    /// together stay within the bounded protocol envelope.
    base_env: BTreeMap<String, String>,
    config_env: BTreeMap<String, String>,
    startup_done: BTreeSet<u32>,
    /// One-shot grants created only when the authority itself dispatches an
    /// alias whose binding allows locked operation. Consumed by exactly one
    /// `session-exec` while locked; cleared on unlock/disconnect.
    locked_grants: u32,
    spawned_total: u64,
    rejected_total: u64,
    failed_total: u64,
    reaped_total: u64,
    startup_skipped: u64,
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
            locked_grants: 0,
            spawned_total: 0,
            rejected_total: 0,
            failed_total: 0,
            reaped_total: 0,
            startup_skipped: 0,
        }
    }

    pub(super) fn live_count(&self) -> usize {
        self.children.len()
    }

    pub(super) fn has_live_children(&self) -> bool {
        !self.children.is_empty()
    }

    /// True only when at least one child lacks a pidfd and needs the bounded
    /// polling fallback; normal children wake the authority via their pidfd.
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

    pub(super) fn spawned_total(&self) -> u64 {
        self.spawned_total
    }

    pub(super) fn rejected_total(&self) -> u64 {
        self.rejected_total
    }

    pub(super) fn failed_total(&self) -> u64 {
        self.failed_total
    }

    pub(super) fn reaped_total(&self) -> u64 {
        self.reaped_total
    }

    pub(super) fn startup_count(&self) -> usize {
        self.startup_done.len()
    }

    pub(super) fn startup_skipped(&self) -> u64 {
        self.startup_skipped
    }

    pub(super) fn identity_signature(&self) -> Option<&str> {
        self.identity_signature.as_deref()
    }

    pub(super) fn bus_configured(&self) -> bool {
        self.session_bus_address.is_some()
    }

    /// Register the session's compatibility adapter identity once. Same
    /// signature is idempotent; a conflicting replacement is rejected for the
    /// session lifetime (adapter replacement keeps the session identity).
    pub(super) fn set_identity_signature(&mut self, signature: &str) -> Result<(), &'static str> {
        if !valid_signature(signature) {
            return Err("invalid");
        }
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
        let mut keys: BTreeSet<&String> = self.base_env.keys().collect();
        keys.extend(self.config_env.keys());
        keys.len()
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

    pub(super) fn clear_locked_grants(&mut self) {
        self.locked_grants = 0;
    }

    fn remember_group(&mut self, record: GroupRecord) {
        self.recent_groups.retain(|entry| entry.pgid != record.pgid);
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
    fn build_command(&self, command: &str) -> Command {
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
        cmd
    }

    pub(super) fn exec(
        &mut self,
        command: &str,
        startup: Option<u32>,
        locker_launcher: bool,
    ) -> ExecStatus {
        self.reap();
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
        let mut cmd = self.build_command(command);
        match cmd.spawn() {
            Ok(child) => {
                let pid = child.id();
                let start_time = read_start_time(pid);
                let pidfd = Pid::from_raw(pid as i32)
                    .and_then(|pid| pidfd_open(pid, PidfdFlags::empty()).ok());
                self.children.push(SessionChild {
                    child,
                    pgid: pid,
                    start_time,
                    locker_launcher,
                    pidfd,
                });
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
        if !valid_env_name(name) || !valid_env_value(value) {
            return Err("invalid");
        }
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
        if !fits {
            return Err("limit");
        }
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

    #[test]
    fn command_and_env_lines_validate_closed_and_bounded() {
        let cmd = hex("echo hi");
        assert_eq!(
            parse_exec_args(&[&cmd]),
            Ok(("echo hi".to_string(), None, false))
        );
        assert_eq!(
            parse_exec_args(&[&cmd, "startup", "3"]),
            Ok(("echo hi".to_string(), Some(3), false))
        );
        assert_eq!(
            parse_exec_args(&[&cmd, "role", "locker-launcher"]),
            Ok(("echo hi".to_string(), None, true))
        );
        assert_eq!(
            parse_exec_args(&[&cmd, "startup", "3", "role", "locker-launcher"]),
            Ok(("echo hi".to_string(), Some(3), true))
        );
        for bad in [
            vec![],
            vec![""],
            vec!["zz"],
            vec![&hex("bad\ncmd")],
            vec![&hex("cmd"), "startup"],
            vec![&hex("cmd"), "startup", "0"],
            vec![&hex("cmd"), "startup", "4097"],
            vec![&hex("cmd"), "extra"],
            vec![&hex("cmd"), "role", "other"],
            vec![&hex("cmd"), "role", "locker-launcher", "extra"],
        ] {
            assert!(parse_exec_args(&bad).is_err(), "{bad:?}");
        }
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
            exec.exec("true", None, false),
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
        assert_eq!(exec.live_count(), 0);
        assert_eq!(exec.reaped_total(), 1);
    }

    #[test]
    fn locker_launcher_role_is_bounded_and_clears_when_dead() {
        let mut exec = new_exec();
        let ExecStatus::Spawned(pgid) = exec.exec("sleep 5", None, true) else {
            panic!("marked child spawn");
        };
        assert_eq!(exec.locker_launcher_group(), Some(pgid));
        assert!(exec.has_live_locker_group(pgid));
        assert!(matches!(
            exec.exec("sleep 5", None, true),
            ExecStatus::RoleBusy
        ));
        exec.shutdown();
        assert_eq!(exec.locker_launcher_group(), None);
        assert!(!exec.has_live_locker_group(pgid));
        assert!(matches!(
            exec.exec("true", None, true),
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
        let cmd = exec.build_command("true");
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
        let cmd = exec.build_command("true");
        assert_eq!(
            env_override(&cmd, "HYPRLAND_INSTANCE_SIGNATURE"),
            Some(Some("pikes-test-sig".to_string()))
        );
        let mut no_bus = SessionExec::new(runtime, "wayland-0", None);
        no_bus
            .set_env_var("DBUS_SESSION_BUS_ADDRESS", "evil", false)
            .unwrap();
        let cmd = no_bus.build_command("true");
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
