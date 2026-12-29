//! Private authority IPC for the external real-Lua compatibility adapter.
//!
//! The authority binds `<runtime>/adapter.sock` (0700 runtime dir, peer UID
//! checked) and accepts at most one active adapter connection with bounded
//! nonblocking reads/writes. The adapter installs validated binding records
//! atomically; responses and asynchronous `dispatch <alias>` events share the
//! same line protocol. Input dispatch never waits on the adapter: if no
//! adapter is connected or its bounded write buffer is full, an alias dispatch
//! is dropped and counted while native bindings and the last-known-good
//! binding table remain active.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rustix::net::sockopt::socket_peercred;

use super::wayland::{SEAT_REPEAT_DELAY, SEAT_REPEAT_RATE};
use super::{SessionLockPhase, SessionState, StateError};
use crate::core::bindings::{
    is_axis_keycode, parse_action_token, supported_keycode, validate_alias, validate_global_target,
    BindingAction, BindingRecord, BindingTable, BINDING_OPTION_LOCKED,
    BINDING_OPTION_NON_CONSUMING, BINDING_OPTION_REPEATING, MAX_ALIAS_BYTES, MAX_BINDINGS,
    MOD_ALLOWED_MASK,
};
use crate::core::input::MAX_KEYS_DOWN;
use crate::core::journal::{BindingTableOutcome, JournalEvent};
use crate::core::wm::WmConfig;
use crate::core::SurfaceKey;

const SOCKET_NAME: &str = "adapter.sock";
const MAX_ADAPTER_LINE_BYTES: usize = 512;
const MAX_ADAPTER_WRITE_BUF: usize = 8192;
const MAX_ADAPTER_LINES_PER_SERVICE: usize = 16;
const BINDING_REPEAT_DELAY_MS: u64 = SEAT_REPEAT_DELAY as u64;
const BINDING_REPEAT_INTERVAL_MS: u64 = (1000 / SEAT_REPEAT_RATE) as u64;
pub(super) const MAX_ADAPTER_KEYS_HELD: usize = 8;
pub(super) const ADAPTER_KEY_DEADLINE_MS: u64 = 1000;
const MAX_ADAPTER_KEY_QUEUE: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct AdapterKeyRequest {
    pub token: u64,
    pub mods: u32,
    pub keycode: u32,
    pub down: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct HeldAdapterKey {
    pub token: u64,
    pub mods: u32,
    pub keycode: u32,
    pub target: SurfaceKey,
    pub deadline: Instant,
}

/// Closed adapter-exposed script actions dispatchable from typed control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AdapterAction {
    UniversalPaste,
}

impl AdapterAction {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::UniversalPaste => "universal_paste",
        }
    }

    fn from_symbol(name: &str) -> Option<Self> {
        match name {
            "universal_paste" => Some(Self::UniversalPaste),
            _ => None,
        }
    }
}

fn parse_rec_options(raw: Option<&str>) -> Result<u8, &'static str> {
    let Some(raw) = raw else {
        return Ok(0);
    };
    let mut options = 0u8;
    for opt in raw.split(',') {
        match opt {
            "locked" => options |= BINDING_OPTION_LOCKED,
            "repeating" => options |= BINDING_OPTION_REPEATING,
            "non_consuming" => options |= BINDING_OPTION_NON_CONSUMING,
            _ => return Err("invalid_options"),
        }
    }
    Ok(options)
}

fn parse_key_request(parts: &[&str]) -> Result<AdapterKeyRequest, &'static str> {
    if parts.len() != 5 || parts[0] != "key" {
        return Err("invalid_key_request");
    }
    if parts[1].is_empty() || parts[1].len() > 20 || !parts[1].bytes().all(|b| b.is_ascii_digit()) {
        return Err("invalid_key_token");
    }
    let token: u64 = parts[1].parse().map_err(|_| "invalid_key_token")?;
    if token == 0 {
        return Err("invalid_key_token");
    }
    let mods: u32 = parts[2].parse().map_err(|_| "invalid_key_mods")?;
    if mods == 0 || mods & !MOD_ALLOWED_MASK != 0 {
        return Err("invalid_key_mods");
    }
    let keycode: u32 = parts[3].parse().map_err(|_| "invalid_key_keycode")?;
    if !supported_keycode(keycode) || is_axis_keycode(keycode) {
        return Err("invalid_key_keycode");
    }
    let down = match parts[4] {
        "down" => true,
        "up" => false,
        _ => return Err("invalid_key_state"),
    };
    Ok(AdapterKeyRequest {
        token,
        mods,
        keycode,
        down,
    })
}

struct PendingInstall {
    token: u64,
    expected: usize,
    records: Vec<BindingRecord>,
    config: Vec<(String, String)>,
    action: Option<String>,
    error: Option<&'static str>,
}

struct ReadyInstall {
    token: u64,
    records: Vec<BindingRecord>,
    config: WmConfig,
    action: Option<String>,
}

fn parse_color(value: &str) -> Result<u32, &'static str> {
    let candidate = [("rgba(", 8), ("rgb(", 6)]
        .into_iter()
        .find_map(|(prefix, digits)| {
            value
                .strip_prefix(prefix)
                .and_then(|v| v.strip_suffix(')'))
                .filter(|v| v.len() == digits && v.bytes().all(|b| b.is_ascii_hexdigit()))
        })
        .ok_or("invalid_config")?;
    u32::from_str_radix(&candidate[..6], 16).map_err(|_| "invalid_config")
}

fn parse_bound(value: &str, limit: u32) -> Result<u32, &'static str> {
    let n: u32 = value.parse().map_err(|_| "invalid_config")?;
    (n <= limit).then_some(n).ok_or("invalid_config")
}

fn parse_adapter_config(entries: &[(String, String)]) -> Result<WmConfig, &'static str> {
    let mut cfg = WmConfig::default();
    for (key, value) in entries {
        match key.as_str() {
            "general.layout" if value == "dwindle" => {}
            "general.layout" => return Err("unsupported_layout"),
            "general.gaps_in" => cfg.gaps_in = parse_bound(value, 100)?,
            "general.gaps_out" => cfg.gaps_out = parse_bound(value, 100)?,
            "general.border_size" => cfg.border_size = parse_bound(value, 20)?,
            "general.col.active_border" | "general.col.active_border.colors.1" => {
                cfg.active_border = parse_color(value)?
            }
            "general.col.inactive_border" => cfg.inactive_border = parse_color(value)?,
            _ => return Err("invalid_config"),
        }
    }
    Ok(cfg)
}

struct AdapterConnection {
    stream: UnixStream,
    read_buf: [u8; MAX_ADAPTER_LINE_BYTES],
    read_len: usize,
    write_buf: Vec<u8>,
    write_offset: usize,
    pending: Option<PendingInstall>,
}

impl AdapterConnection {
    fn new(stream: UnixStream) -> Self {
        Self {
            stream,
            read_buf: [0; MAX_ADAPTER_LINE_BYTES],
            read_len: 0,
            write_buf: Vec::new(),
            write_offset: 0,
            pending: None,
        }
    }

    fn queue(&mut self, bytes: &[u8]) -> bool {
        if self.write_buf.len().saturating_add(bytes.len()) > MAX_ADAPTER_WRITE_BUF {
            return false;
        }
        self.write_buf.extend_from_slice(bytes);
        true
    }
}

/// Authority-owned adapter socket, connection state and active binding table.
pub(super) struct AdapterBridge {
    socket_path: PathBuf,
    listener: Option<UnixListener>,
    connection: Option<AdapterConnection>,
    bindings: BindingTable,
    config: WmConfig,
    action: Option<String>,
    ready: Option<ReadyInstall>,
    accepted: u64,
    disconnects: u64,
    installs_ok: u64,
    installs_rejected: u64,
    dispatch_queued: u64,
    dispatch_dropped: u64,
    repeat: Vec<(u32, u32, Instant)>,
    key_queue: VecDeque<AdapterKeyRequest>,
    key_queued: u64,
    key_dropped: u64,
    key_rejected: u64,
}

impl AdapterBridge {
    pub(super) fn new(runtime_dir: &Path) -> Self {
        let socket_path = runtime_dir.join(SOCKET_NAME);
        let _ = std::fs::remove_file(&socket_path);
        let listener = UnixListener::bind(&socket_path).ok().and_then(|listener| {
            let _ = std::fs::set_permissions(&socket_path, std::fs::Permissions::from_mode(0o600));
            listener.set_nonblocking(true).ok().map(|_| listener)
        });
        Self {
            socket_path,
            listener,
            connection: None,
            bindings: BindingTable::new(),
            config: WmConfig::default(),
            action: None,
            ready: None,
            accepted: 0,
            disconnects: 0,
            installs_ok: 0,
            installs_rejected: 0,
            dispatch_queued: 0,
            dispatch_dropped: 0,
            repeat: Vec::new(),
            key_queue: VecDeque::new(),
            key_queued: 0,
            key_dropped: 0,
            key_rejected: 0,
        }
    }

    pub(super) fn connection_active(&self) -> bool {
        self.connection.is_some()
    }

    pub(super) fn disconnect_count(&self) -> u64 {
        self.disconnects
    }

    fn clear_key_queue(&mut self) {
        let dropped = self.key_queue.len() as u64;
        self.key_queue.clear();
        self.key_dropped = self.key_dropped.saturating_add(dropped);
    }

    pub(super) fn take_key_requests(&mut self) -> Vec<AdapterKeyRequest> {
        self.key_queue.drain(..).collect()
    }

    pub(super) fn note_key_rejected(&mut self) {
        self.key_rejected = self.key_rejected.saturating_add(1);
    }

    fn handle_key_line(&mut self, parts: &[&str]) {
        match parse_key_request(parts) {
            Ok(request) => {
                if self.key_queue.len() >= MAX_ADAPTER_KEY_QUEUE {
                    self.key_dropped = self.key_dropped.saturating_add(1);
                    return;
                }
                self.key_queue.push_back(request);
                self.key_queued = self.key_queued.saturating_add(1);
            }
            Err(_) => self.note_key_rejected(),
        }
    }

    pub(super) fn listener_ref(&self) -> Option<&UnixListener> {
        self.listener.as_ref()
    }

    pub(super) fn connection_ref(&self) -> Option<&UnixStream> {
        self.connection.as_ref().map(|conn| &conn.stream)
    }

    pub(super) fn wants_write(&self) -> bool {
        self.connection
            .as_ref()
            .is_some_and(|conn| conn.write_offset < conn.write_buf.len())
    }

    /// Whether a complete line remains buffered after the per-iteration batch.
    pub(super) fn has_pending_lines(&self) -> bool {
        self.connection
            .as_ref()
            .is_some_and(|conn| conn.read_buf[..conn.read_len].contains(&b'\n'))
    }

    fn match_binding(&self, keycode: u32, depressed: u32) -> Option<(BindingAction, u8)> {
        self.bindings
            .match_record(keycode, depressed)
            .map(|record| (record.action.clone(), record.options))
    }

    fn match_axis_binding(&self, keycode: u32, depressed: u32) -> Option<(BindingAction, u8)> {
        self.bindings
            .match_axis_record(keycode, depressed)
            .map(|record| (record.action.clone(), record.options))
    }

    pub(super) fn stop_repeat(&mut self, keycode: u32) {
        self.repeat.retain(|entry| entry.0 != keycode);
    }

    pub(super) fn clear_repeat(&mut self) {
        self.repeat.clear();
    }

    fn repeat_deadline(&self) -> Option<Instant> {
        self.repeat.iter().map(|entry| entry.2).min()
    }

    fn start_repeat(&mut self, keycode: u32, depressed: u32, now: Instant) {
        if self
            .repeat
            .iter()
            .any(|entry| entry.0 == keycode && entry.1 == depressed)
        {
            return;
        }
        if self.repeat.len() >= MAX_KEYS_DOWN {
            self.repeat.remove(0);
        }
        self.repeat.push((
            keycode,
            depressed,
            now + Duration::from_millis(BINDING_REPEAT_DELAY_MS),
        ));
    }

    pub(super) fn bindings_active(&self) -> bool {
        self.bindings.is_installed()
    }

    pub(super) fn bindings_mode_label(&self) -> &'static str {
        if self.bindings.is_installed() {
            "configured"
        } else {
            "default"
        }
    }

    pub(super) fn bindings_generation(&self) -> u64 {
        self.bindings.generation()
    }

    pub(super) fn bindings_records(&self) -> usize {
        self.bindings.record_count()
    }

    pub(super) fn bindings_defaults_active(&self) -> bool {
        !self.bindings.is_installed()
    }

    fn take_ready(&mut self) -> Option<ReadyInstall> {
        self.ready.take()
    }

    fn reject_ready(&mut self, token: u64, reason: &str) {
        self.finish_rejected(token, reason);
    }

    fn commit_ready(&mut self, ready: ReadyInstall) {
        let token = ready.token;
        let action = ready.action.clone();
        match self.bindings.install(ready.records) {
            Ok(summary) => {
                self.config = ready.config;
                self.action = action;
                self.installs_ok = self.installs_ok.saturating_add(1);
                let response =
                    format!(
                    "ok install token={} gen={} records={} native={} aliases={} defaults={}{}\n",
                    token,
                    summary.generation,
                    summary.records,
                    summary.native,
                    summary.aliases,
                    u8::from(self.bindings_defaults_active()),
                    if self.action.is_some() { " action=1" } else { "" }
                );
                self.respond(&response);
            }
            Err(err) => self.finish_rejected(token, err.label()),
        }
    }

    fn installs_ok(&self) -> u64 {
        self.installs_ok
    }

    fn installs_rejected(&self) -> u64 {
        self.installs_rejected
    }

    pub(super) fn dispatch_alias(&mut self, alias: &str) -> bool {
        if validate_alias(alias).is_err() {
            self.dispatch_dropped = self.dispatch_dropped.saturating_add(1);
            return false;
        }
        let line = format!("dispatch {alias}\n");
        let queued = self
            .connection
            .as_mut()
            .is_some_and(|conn| conn.queue(line.as_bytes()));
        if queued {
            self.dispatch_queued = self.dispatch_queued.saturating_add(1);
        } else {
            self.dispatch_dropped = self.dispatch_dropped.saturating_add(1);
        }
        queued
    }

    pub(super) fn dispatch_action(&mut self, action: AdapterAction) -> Result<(), &'static str> {
        if self.connection.is_none() {
            self.dispatch_dropped = self.dispatch_dropped.saturating_add(1);
            return Err("adapter_disconnected");
        }
        let alias = match action {
            AdapterAction::UniversalPaste => {
                self.action.as_ref().ok_or("action_unavailable")?.clone()
            }
        };
        if self.dispatch_alias(&alias) {
            Ok(())
        } else {
            Err("adapter_busy")
        }
    }

    pub(super) fn accept(&mut self) {
        let Some(listener) = self.listener.as_ref() else {
            return;
        };
        let stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(_) => return,
        };
        let same_uid = socket_peercred(&stream)
            .ok()
            .is_some_and(|cred| cred.uid.as_raw() == rustix::process::getuid().as_raw());
        if !same_uid || stream.set_nonblocking(true).is_err() {
            return;
        }
        if self.connection.take().is_some() {
            self.disconnects = self.disconnects.saturating_add(1);
            self.clear_key_queue();
            self.action = None;
        }
        self.accepted = self.accepted.saturating_add(1);
        self.connection = Some(AdapterConnection::new(stream));
    }

    pub(super) fn service(&mut self) {
        if self.connection.is_none() {
            return;
        }
        if !self.flush_writes() {
            self.drop_connection();
            return;
        }
        let mut lines: Vec<String> = Vec::new();
        let mut close = false;
        if let Some(conn) = self.connection.as_mut() {
            if conn.read_len < conn.read_buf.len() {
                match conn.stream.read(&mut conn.read_buf[conn.read_len..]) {
                    Ok(0) => close = true,
                    Ok(n) => conn.read_len += n,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(_) => close = true,
                }
            }
            while let Some(pos) = conn.read_buf[..conn.read_len]
                .iter()
                .position(|&b| b == b'\n')
            {
                let Ok(text) = std::str::from_utf8(&conn.read_buf[..pos]) else {
                    close = true;
                    break;
                };
                lines.push(text.trim().to_string());
                conn.read_buf.copy_within(pos + 1..conn.read_len, 0);
                conn.read_len -= pos + 1;
                if lines.len() >= MAX_ADAPTER_LINES_PER_SERVICE {
                    break;
                }
            }
            if conn.read_len == conn.read_buf.len() {
                close = true;
            }
        }
        if close {
            self.drop_connection();
        }
        for line in lines {
            if self.connection.is_none() {
                break;
            }
            self.handle_line(&line);
        }
        if !self.flush_writes() {
            self.drop_connection();
        }
    }

    fn flush_writes(&mut self) -> bool {
        let Some(conn) = self.connection.as_mut() else {
            return true;
        };
        while conn.write_offset < conn.write_buf.len() {
            match conn.stream.write(&conn.write_buf[conn.write_offset..]) {
                Ok(0) => return false,
                Ok(n) => conn.write_offset += n,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return true,
                Err(_) => return false,
            }
        }
        conn.write_buf.clear();
        conn.write_offset = 0;
        true
    }

    fn drop_connection(&mut self) {
        if let Some(conn) = self.connection.take() {
            let _ = conn.stream.shutdown(Shutdown::Both);
            self.disconnects = self.disconnects.saturating_add(1);
            self.clear_key_queue();
            self.action = None;
        }
    }

    fn respond(&mut self, line: &str) {
        if let Some(conn) = self.connection.as_mut() {
            if !conn.queue(line.as_bytes()) {
                self.drop_connection();
            }
        }
    }

    fn finish_rejected(&mut self, token: u64, reason: &str) {
        self.installs_rejected = self.installs_rejected.saturating_add(1);
        let response = format!("err install token={token} reason={reason}\n");
        self.respond(&response);
    }

    fn handle_line(&mut self, line: &str) {
        if line.is_empty() {
            return;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        let pending_open = self
            .connection
            .as_ref()
            .is_some_and(|conn| conn.pending.is_some());
        let command = parts.first().copied();
        if pending_open && command == Some("key") {
            self.note_key_rejected();
            return;
        }
        if pending_open && !matches!(command, Some("rec" | "cfg" | "action" | "end" | "install")) {
            if let Some(pending) = self
                .connection
                .as_mut()
                .and_then(|conn| conn.pending.as_mut())
            {
                pending.error = Some("unexpected_line");
            }
            return;
        }
        match command {
            Some("hello") => {
                if parts.len() == 2 && parts[1] == "4" {
                    self.respond("ok hello\n");
                } else {
                    self.respond("err unsupported_protocol\n");
                }
            }
            Some("install") => {
                let token = parts.get(1).and_then(|t| t.parse::<u64>().ok());
                let count = parts.get(2).and_then(|c| c.parse::<usize>().ok());
                let (token, expected, error) = match (parts.len(), token, count) {
                    (3, Some(token), Some(count)) if count <= MAX_BINDINGS => (token, count, None),
                    (3, Some(token), Some(_)) => (token, 0, Some("too_many_bindings")),
                    (3, Some(token), None) => (token, 0, Some("invalid_install_header")),
                    _ => (0, 0, Some("invalid_install_header")),
                };
                let nested = self
                    .connection
                    .as_mut()
                    .and_then(|conn| conn.pending.take())
                    .is_some();
                let busy = self.ready.is_some();
                if let Some(conn) = self.connection.as_mut() {
                    conn.pending = Some(PendingInstall {
                        token,
                        expected,
                        records: Vec::with_capacity(expected.min(MAX_BINDINGS)),
                        config: Vec::new(),
                        action: None,
                        error: if nested {
                            Some("nested_install")
                        } else if busy {
                            Some("busy")
                        } else {
                            error
                        },
                    });
                }
            }
            Some("rec") => {
                let Some(pending) = self
                    .connection
                    .as_mut()
                    .and_then(|conn| conn.pending.as_mut())
                else {
                    self.finish_rejected(0, "no_install");
                    return;
                };
                if pending.error.is_some() {
                    return;
                }
                let parsed = match parts.len() {
                    5 | 6 => match (
                        parts[1].parse::<u32>(),
                        parts[2].parse::<u32>(),
                        parse_rec_options(parts.get(5).copied()),
                    ) {
                        (Ok(modifiers), Ok(keycode), Ok(options)) => {
                            let action = match parts[3] {
                                "native" => match parse_action_token(parts[4]) {
                                    Ok(action) => Ok(action),
                                    Err(err) => Err(err.label()),
                                },
                                "alias" => {
                                    if parts[4].len() > MAX_ALIAS_BYTES
                                        || validate_alias(parts[4]).is_err()
                                    {
                                        Err("invalid_alias")
                                    } else {
                                        Ok(BindingAction::DispatchAlias(parts[4].to_string()))
                                    }
                                }
                                "global" => match validate_global_target(parts[4]) {
                                    Ok(()) => {
                                        Ok(BindingAction::GlobalShortcut(parts[4].to_string()))
                                    }
                                    Err(err) => Err(err.label()),
                                },
                                _ => Err("invalid_action"),
                            };
                            action.map(|action| BindingRecord {
                                keycode,
                                modifiers,
                                action,
                                options,
                            })
                        }
                        (_, _, Err(reason)) => Err(reason),
                        _ => Err("invalid_record"),
                    },
                    _ => Err("invalid_record"),
                };
                match parsed {
                    Ok(record) if pending.records.len() < pending.expected => {
                        pending.records.push(record);
                    }
                    Ok(_) => pending.error = Some("record_count_mismatch"),
                    Err(reason) => pending.error = Some(reason),
                }
            }
            Some("cfg") => {
                let Some(pending) = self
                    .connection
                    .as_mut()
                    .and_then(|conn| conn.pending.as_mut())
                else {
                    self.finish_rejected(0, "no_install");
                    return;
                };
                if pending.error.is_some() {
                    return;
                }
                if parts.len() != 3
                    || pending.config.len() >= 16
                    || parts[1].len() > 128
                    || parts[2].len() > 256
                {
                    pending.error = Some("invalid_config");
                    return;
                }
                pending
                    .config
                    .push((parts[1].to_string(), parts[2].to_string()));
            }
            Some("action") => {
                let Some(pending) = self
                    .connection
                    .as_mut()
                    .and_then(|conn| conn.pending.as_mut())
                else {
                    self.finish_rejected(0, "no_install");
                    return;
                };
                if pending.error.is_some() {
                    return;
                }
                if pending.action.is_some() {
                    pending.error = Some("duplicate_action");
                    return;
                }
                if parts.len() != 3 || AdapterAction::from_symbol(parts[1]).is_none() {
                    pending.error = Some("invalid_action");
                    return;
                }
                if parts[2].len() > MAX_ALIAS_BYTES || validate_alias(parts[2]).is_err() {
                    pending.error = Some("invalid_alias");
                    return;
                }
                pending.action = Some(parts[2].to_string());
            }
            Some("key") => self.handle_key_line(&parts),
            Some("end") => {
                let token = match parts.len() {
                    2 => parts[1].parse::<u64>().ok(),
                    _ => None,
                };
                let pending = self
                    .connection
                    .as_mut()
                    .and_then(|conn| conn.pending.take());
                let Some(pending) = pending else {
                    self.finish_rejected(token.unwrap_or(0), "no_install");
                    return;
                };
                if let Some(reason) = pending.error {
                    self.finish_rejected(pending.token, reason);
                    return;
                }
                let Some(end_token) = token else {
                    self.finish_rejected(pending.token, "invalid_install_end");
                    return;
                };
                if pending.token != end_token {
                    self.finish_rejected(pending.token, "install_token_mismatch");
                    return;
                }
                if pending.records.len() != pending.expected {
                    self.finish_rejected(pending.token, "record_count_mismatch");
                    return;
                }
                if self.ready.is_some() {
                    self.finish_rejected(pending.token, "busy");
                    return;
                }
                let config = match parse_adapter_config(&pending.config) {
                    Ok(config) => config,
                    Err(reason) => {
                        self.finish_rejected(pending.token, reason);
                        return;
                    }
                };
                if let Err(err) = self.bindings.check(&pending.records) {
                    self.finish_rejected(pending.token, err.label());
                    return;
                }
                self.ready = Some(ReadyInstall {
                    token: pending.token,
                    records: pending.records,
                    config,
                    action: pending.action,
                });
            }
            _ => self.respond("err unknown_command\n"),
        }
    }

    pub(super) fn status_text(&self) -> String {
        let mut out = String::new();
        let socket = if self.listener.is_some() {
            "present"
        } else {
            "missing"
        };
        let _ = writeln!(out, "adapter_socket={socket}");
        let _ = writeln!(
            out,
            "adapter_connected={}",
            u8::from(self.connection.is_some())
        );
        let _ = writeln!(out, "adapter_accepted={}", self.accepted);
        let _ = writeln!(out, "adapter_disconnects={}", self.disconnects);
        let _ = writeln!(out, "adapter_installs_ok={}", self.installs_ok);
        let _ = writeln!(out, "adapter_installs_rejected={}", self.installs_rejected);
        let _ = writeln!(
            out,
            "adapter_action_installed={}",
            u8::from(self.action.is_some())
        );
        let _ = writeln!(out, "adapter_dispatch_queued={}", self.dispatch_queued);
        let _ = writeln!(out, "adapter_dispatch_dropped={}", self.dispatch_dropped);
        let _ = writeln!(out, "adapter_key_queued={}", self.key_queued);
        let _ = writeln!(out, "adapter_key_dropped={}", self.key_dropped);
        let _ = writeln!(out, "adapter_key_rejected={}", self.key_rejected);
        let _ = writeln!(
            out,
            "bindings_installed={}",
            u8::from(self.bindings.is_installed())
        );
        let _ = writeln!(out, "bindings_mode={}", self.bindings_mode_label());
        let _ = writeln!(
            out,
            "bindings_defaults_active={}",
            u8::from(self.bindings_defaults_active())
        );
        let _ = writeln!(out, "bindings_records={}", self.bindings.record_count());
        let _ = writeln!(out, "bindings_native={}", self.bindings.native_count());
        let _ = writeln!(out, "bindings_aliases={}", self.bindings.alias_count());
        let _ = writeln!(out, "bindings_globals={}", self.bindings.global_count());
        let _ = writeln!(out, "bindings_generation={}", self.bindings.generation());
        let _ = writeln!(out, "bindings_rejected={}", self.bindings.rejected_count());
        let _ = writeln!(
            out,
            "bindings_last_error={}",
            self.bindings.last_error().unwrap_or("-")
        );
        out
    }

    pub(super) fn cleanup(&mut self) {
        self.drop_connection();
        self.listener = None;
        let _ = std::fs::remove_file(&self.socket_path);
    }
}

impl SessionState {
    fn dispatch_adapter_action(&mut self, keycode: u32, action: BindingAction, allow_locked: bool) {
        match action {
            BindingAction::Native(command) => self.wm_handle_command(command),
            BindingAction::DispatchAlias(alias) => {
                let _ = self.adapter.dispatch_alias(&alias);
            }
            BindingAction::GlobalShortcut(target) => {
                let fired = if allow_locked {
                    self.trigger_global_shortcut_locked(&target, true)
                } else {
                    self.trigger_global_shortcut(&target, true)
                };
                if fired {
                    self.remember_global_shortcut_release(keycode, &target, allow_locked);
                }
            }
        }
    }

    pub(super) fn adapter_match_and_dispatch(&mut self, keycode: u32, depressed: u32) -> bool {
        if !self.config.wm_enabled || self.core.lock_active() {
            return false;
        }
        let Some((action, options)) = self.adapter.match_binding(keycode, depressed) else {
            return false;
        };
        let consume = options & BINDING_OPTION_NON_CONSUMING == 0;
        if consume {
            self.wm.consume_key(keycode);
        }
        if options & BINDING_OPTION_REPEATING != 0 {
            self.adapter
                .start_repeat(keycode, depressed, Instant::now());
        }
        self.dispatch_adapter_action(keycode, action, false);
        consume
    }

    /// Match a vertical pointer-wheel pseudo-key chord against the configured
    /// table using canonical depressed modifiers and dispatch it once. Axis
    /// impulses have no release, and locked sessions never match.
    pub(super) fn adapter_match_axis_and_dispatch(&mut self, keycode: u32) -> bool {
        if !self.config.wm_enabled
            || self.core.lock_active()
            || self.input.lock_active()
            || !self.adapter.bindings_active()
        {
            return false;
        }
        let depressed = self
            .keymap
            .canonical_modifiers(self.input.modifiers().depressed);
        let Some((action, _options)) = self.adapter.match_axis_binding(keycode, depressed) else {
            return false;
        };
        self.dispatch_adapter_action(keycode, action, false);
        true
    }

    pub(super) fn adapter_match_and_dispatch_locked(
        &mut self,
        keycode: u32,
        depressed: u32,
    ) -> bool {
        if !self.config.wm_enabled || !self.input.lock_active() {
            return false;
        }
        let Some((action, options)) = self.adapter.match_binding(keycode, depressed) else {
            return false;
        };
        if options & BINDING_OPTION_LOCKED == 0 || matches!(action, BindingAction::Native(_)) {
            return false;
        }
        let consume = options & BINDING_OPTION_NON_CONSUMING == 0;
        if consume {
            self.wm.consume_key(keycode);
        }
        if options & BINDING_OPTION_REPEATING != 0 {
            self.adapter
                .start_repeat(keycode, depressed, Instant::now());
        }
        self.dispatch_adapter_action(keycode, action, true);
        consume
    }

    pub(super) fn binding_repeat_next_deadline(&self) -> Option<Instant> {
        self.adapter.repeat_deadline()
    }

    pub(super) fn process_binding_repeat(&mut self, now: Instant) {
        if !self.config.wm_enabled || self.adapter.repeat.is_empty() {
            return;
        }
        let interval = Duration::from_millis(BINDING_REPEAT_INTERVAL_MS);
        let locked = self.input.lock_active();
        let mut due: Vec<(u32, u32)> = Vec::new();
        for entry in &mut self.adapter.repeat {
            if now >= entry.2 {
                due.push((entry.0, entry.1));
                entry.2 = now + interval;
            }
        }
        for (keycode, depressed) in due {
            if !self.input.keys_down().contains(&keycode) {
                self.adapter.stop_repeat(keycode);
                continue;
            }
            let Some((action, options)) = self.adapter.match_binding(keycode, depressed) else {
                self.adapter.stop_repeat(keycode);
                continue;
            };
            if options & BINDING_OPTION_REPEATING == 0
                || (locked && options & BINDING_OPTION_LOCKED == 0)
                || matches!(action, BindingAction::Native(_))
            {
                self.adapter.stop_repeat(keycode);
                continue;
            }
            self.dispatch_adapter_action(keycode, action, locked);
        }
    }

    pub(super) fn clear_binding_input_state(&mut self) {
        self.adapter.clear_repeat();
        self.wm.clear_consumed();
        self.clear_global_shortcut_releases();
    }

    pub(super) fn adapter_accept(&mut self) {
        self.adapter.accept();
    }

    /// Admit one parsed adapter install atomically: a changed WM config is
    /// accepted through the same WM/scene transaction admission before the
    /// binding table commits and is acknowledged. Locked/backpressured config
    /// changes are rejected together with their bindings (last-known-good
    /// table and style remain); bindings-only installs touch no scene.
    fn admit_adapter_install(&mut self, ready: ReadyInstall) {
        let config = ready.config;
        if self.wm.config() != config {
            if self.core.lock_active()
                || self.lock_phase != SessionLockPhase::Unlocked
                || self.core.override_scene_pending()
            {
                self.adapter.reject_ready(ready.token, "locked");
                return;
            }
            if self.pending_target.is_some() {
                self.adapter.reject_ready(ready.token, "deferred");
                return;
            }
            let mut candidate = self.wm.clone();
            candidate.set_config(config);
            match self.wm_try_apply(candidate, false) {
                Ok(()) => {}
                Err(StateError::Locked) => {
                    self.adapter.reject_ready(ready.token, "locked");
                    return;
                }
                Err(err) if Self::wm_error_deferrable(&err) => {
                    // wm_try_apply created this pending target from a fresh WM
                    // clone (no commit/removal resources): drop it so no
                    // config-only target survives without its bindings.
                    self.pending_target = None;
                    self.adapter.reject_ready(ready.token, "deferred");
                    return;
                }
                Err(_) => {
                    self.adapter.reject_ready(ready.token, "state_rejected");
                    return;
                }
            }
        }
        self.adapter.commit_ready(ready);
    }

    pub(super) fn adapter_service(&mut self) {
        let before_ok = self.adapter.installs_ok();
        let before_rejected = self.adapter.installs_rejected();
        let before_generation = self.adapter.bindings_generation();
        let before_disconnects = self.adapter.disconnect_count();
        let was_connected = self.adapter.connection_active();
        self.adapter.service();
        if self.adapter.disconnect_count() > before_disconnects && was_connected {
            self.release_all_adapter_keys();
        }
        let now = Instant::now();
        let requests = self.adapter.take_key_requests();
        for request in requests {
            self.handle_adapter_key_request(request, now);
        }
        self.process_adapter_keys(now);
        if let Some(ready) = self.adapter.take_ready() {
            self.admit_adapter_install(ready);
        }
        let ok_delta = self.adapter.installs_ok().saturating_sub(before_ok);
        if ok_delta > 0 {
            self.clear_binding_input_state();
        }
        let rejected_delta = self
            .adapter
            .installs_rejected()
            .saturating_sub(before_rejected);
        if ok_delta > 0 {
            self.record_journal(JournalEvent::BindingTable {
                outcome: if before_generation == 0 {
                    BindingTableOutcome::Installed
                } else {
                    BindingTableOutcome::Replaced
                },
                generation: self.adapter.bindings_generation(),
                records: self.adapter.bindings_records() as u64,
                defaults_active: self.adapter.bindings_defaults_active(),
            });
        }
        if rejected_delta > 0 {
            self.record_journal(JournalEvent::BindingTable {
                outcome: BindingTableOutcome::Rejected,
                generation: self.adapter.bindings_generation(),
                records: self.adapter.bindings_records() as u64,
                defaults_active: self.adapter.bindings_defaults_active(),
            });
        }
    }
}
