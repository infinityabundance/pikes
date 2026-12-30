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
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use rustix::process::{kill_process_group, Pid, Signal};

pub(super) const MAX_SESSION_CHILDREN: usize = 128;
pub(super) const MAX_COMMAND_BYTES: usize = 1024;
pub(super) const MAX_ENV_ENTRIES: usize = 64;
pub(super) const MAX_ENV_NAME_BYTES: usize = 64;
pub(super) const MAX_ENV_VALUE_BYTES: usize = 512;
pub(super) const MAX_ENV_TOTAL_BYTES: usize = 4096;
const MAX_STARTUP_INDEX: u32 = 4096;
const MAX_RECENT_GROUPS: usize = 128;
pub(super) const REAP_POLL_INTERVAL: Duration = Duration::from_millis(50);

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

struct SessionChild {
    child: Child,
    pgid: u32,
    locker_launcher: bool,
}

fn signal_group(pgid: u32, signal: Signal) {
    if let Some(pid) = Pid::from_raw(pgid as i32) {
        let _ = kill_process_group(pid, signal);
    }
}

pub(super) struct SessionExec {
    children: Vec<SessionChild>,
    recent_groups: VecDeque<u32>,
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
    pub(super) fn new() -> Self {
        Self {
            children: Vec::new(),
            recent_groups: VecDeque::new(),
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

    fn remember_group(&mut self, pgid: u32) {
        if !self.recent_groups.contains(&pgid) {
            self.recent_groups.push_back(pgid);
            while self.recent_groups.len() > MAX_RECENT_GROUPS {
                self.recent_groups.pop_front();
            }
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
                self.remember_group(child.pgid);
            } else {
                index += 1;
            }
        }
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
        let mut cmd = Command::new("sh");
        cmd.arg("-c")
            .arg(command)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .envs(self.base_env.iter())
            .envs(self.config_env.iter());
        match cmd.spawn() {
            Ok(child) => {
                let pid = child.id();
                self.children.push(SessionChild {
                    child,
                    pgid: pid,
                    locker_launcher,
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
    /// within the 64-entry/4096-byte adapter protocol bounds.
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
        let mut groups: Vec<u32> = self.children.iter().map(|child| child.pgid).collect();
        for pgid in self.recent_groups.drain(..) {
            if !groups.contains(&pgid) {
                groups.push(pgid);
            }
        }
        for &pgid in &groups {
            signal_group(pgid, Signal::TERM);
        }
        self.reap();
        for &pgid in &groups {
            signal_group(pgid, Signal::KILL);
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
        let mut exec = SessionExec::new();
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
    fn locker_launcher_role_is_bounded_and_clears_when_dead() {
        let mut exec = SessionExec::new();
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
}
