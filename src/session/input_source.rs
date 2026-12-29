//! Private input-source IPC protocol, trusted broker identity and bounded
//! pending-handshake/replacement ordering.
//!
//! Policy (D53, default fail-closed):
//! - The authority accepts a new input-source connection only when the private
//!   `input.sock` (mode 0600 in the 0700 runtime dir) peer has the authority's
//!   effective uid and `/proc/<pid>/exe` resolves to a configured startup
//!   `--trusted-input-source PATH` allowlist entry (empty allowlist rejects
//!   every connection). Identity is checked at accept and re-checked when the
//!   pending `hello` handshake completes, immediately before any swap.
//! - New connections are pending handshake slots (`MAX_INPUT_PENDING`,
//!   `INPUT_HANDSHAKE_TIMEOUT`), never active replacements. A pending source
//!   must complete the bounded `hello caps=... name=...` handshake before it
//!   can replace the active source. Malformed, oversized, stalled or
//!   untrusted pending connections are rejected without touching the active
//!   source or its held physical input state (D34).
//! - Only after identity + handshake succeed does the authority atomically
//!   swap: release the old source's held key/button/modifier state through the
//!   normal focused routing path, detach the old source, then attach the new
//!   one. `/proc/<pid>/exe` is subject to normal PID/exec TOCTOU; a compromised
//!   same-uid allowed executable is inside the trust boundary, not outside it.
//! - The authority never opens device nodes; broker-owned device access stays
//!   in the replaceable broker process.

use super::trust::peer_matches_trusted_executable;
use super::*;

pub(super) const MAX_INPUT_LINE_BYTES: usize = 2048;
pub(super) const MAX_INPUT_READ_CALLS_PER_ITERATION: usize = 4;
pub(super) const MAX_INPUT_EVENTS_PER_ITERATION: usize = 32;
pub(super) const MAX_INPUT_BYTES_PER_ITERATION: usize = 2048;
pub(super) const MAX_INPUT_NAME_LEN: usize = 31;
pub(super) const INPUT_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(2);
pub(super) const MAX_INPUT_ACCEPTS_PER_ITERATION: usize = 2;
/// Maximum configured trusted input-source executable allowlist entries.
pub(super) const MAX_TRUSTED_INPUT_SOURCES: usize = 8;
/// Maximum concurrent incomplete handshake slots. Excess connections are
/// rejected without touching the active source.
pub(super) const MAX_INPUT_PENDING: usize = 2;

/// One private input-source connection (active or pending handshake). Neutral
/// normalized events and bounded keymap descriptor chunks only; no device
/// paths or driver state live here.
/// Per-epoch worker input ownership token. Only issued while a replaceable
/// presentation worker owns the nested input bridge; single-use and never
/// reused across epochs. The token is a secret capability for the current
/// worker process (same-executable + token trust boundary, not a same-uid
/// sandbox); it is never logged or exposed through status.
pub(super) struct InputEpochToken {
    pub(super) epoch: u64,
    token: String,
    pub(super) used: bool,
}

type PendingHello = (bool, bool, String, Option<u64>, Option<String>);

impl InputEpochToken {
    fn matches(&self, epoch: u64, token: &str, current_epoch: u64) -> bool {
        !self.used && self.epoch == epoch && self.epoch == current_epoch && self.token == token
    }
}

/// Bounded 128-bit random hex token from the OS entropy source.
pub(super) fn generate_input_token() -> Result<String, String> {
    use std::io::Read;
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(|e| format!("input epoch token entropy: {e}"))?;
    let mut out = String::with_capacity(32);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    Ok(out)
}

pub(super) struct InputSourceConnection {
    pub(super) stream: UnixStream,
    read_buf: [u8; MAX_INPUT_LINE_BYTES],
    read_len: usize,
    pub(super) hello_done: bool,
    pub(super) epoch: Option<u64>,
    caps_keyboard: bool,
    caps_pointer: bool,
    name: String,
    accepted_at: Instant,
    peer_pid: i32,
    peer_uid: u32,
}

impl InputSourceConnection {
    pub(super) fn new(stream: UnixStream, peer_pid: i32, peer_uid: u32, now: Instant) -> Self {
        Self {
            stream,
            read_buf: [0u8; MAX_INPUT_LINE_BYTES],
            read_len: 0,
            hello_done: false,
            epoch: None,
            caps_keyboard: false,
            caps_pointer: false,
            name: String::new(),
            accepted_at: now,
            peer_pid,
            peer_uid,
        }
    }

    fn caps_label(&self) -> &'static str {
        match (self.caps_keyboard, self.caps_pointer) {
            (true, true) => "keyboard,pointer",
            (true, false) => "keyboard",
            (false, true) => "pointer",
            _ => "-",
        }
    }

    fn complete_hello(
        &mut self,
        caps_keyboard: bool,
        caps_pointer: bool,
        name: &str,
        epoch: Option<u64>,
    ) {
        self.hello_done = true;
        self.caps_keyboard = caps_keyboard;
        self.caps_pointer = caps_pointer;
        self.name = name.to_string();
        self.epoch = epoch;
    }

    fn drain_line(&mut self) -> Option<([u8; MAX_INPUT_LINE_BYTES], usize)> {
        let newline = self.read_buf[..self.read_len]
            .iter()
            .position(|byte| *byte == b'\n')?;
        let mut line = [0u8; MAX_INPUT_LINE_BYTES];
        line[..newline].copy_from_slice(&self.read_buf[..newline]);
        let remaining = self.read_len - newline - 1;
        self.read_buf.copy_within(newline + 1..self.read_len, 0);
        self.read_len = remaining;
        Some((line, newline))
    }
}

/// Parsed bounded input-source line. Pure protocol parser (`#![deny(unsafe)]`
/// inherit; no IO, no state mutation).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum InputSourceLine<'a> {
    Hello {
        caps_keyboard: bool,
        caps_pointer: bool,
        name: &'a str,
        epoch: Option<u64>,
        token: Option<&'a str>,
    },
    Key {
        code: u32,
        pressed: bool,
    },
    Modifiers([u32; 4]),
    KeymapChunk {
        total: usize,
        offset: usize,
        hex: &'a [u8],
    },
    PointerMove {
        x: i32,
        y: i32,
    },
    PointerButton {
        button: u32,
        pressed: bool,
    },
    PointerAxis {
        axis: u32,
        value: f64,
    },
}

/// Validate bytes, split bounded whitespace tokens and parse one normalized
/// input-source line. Empty/whitespace lines return `Ok(None)`.
pub(super) fn parse_input_line(line: &[u8]) -> Result<Option<InputSourceLine<'_>>, &'static str> {
    if line.len() > MAX_INPUT_LINE_BYTES {
        return Err("input line too long");
    }
    if line.iter().any(|b| {
        !(b.is_ascii_alphanumeric()
            || matches!(
                b,
                b' ' | b'\t' | b'\r' | b'=' | b',' | b'_' | b'-' | b'.' | b'+'
            ))
    }) {
        return Err("invalid input line bytes");
    }
    let text = std::str::from_utf8(line).map_err(|_| "invalid input line encoding")?;
    let trimmed = text.trim_end_matches('\r').trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    if tokens.is_empty() || tokens.len() > 6 {
        return Err("invalid input token count");
    }
    let direction = |value: &str| match value {
        "pressed" => Ok(true),
        "released" => Ok(false),
        _ => Err("malformed input direction"),
    };
    let parsed = match tokens.as_slice() {
        ["hello", ..] => {
            if tokens.len() < 3 || tokens.len() > 5 {
                return Err("input source hello required");
            }
            let mut caps_keyboard = false;
            let mut caps_pointer = false;
            let mut name: Option<&str> = None;
            let mut epoch: Option<u64> = None;
            let mut token: Option<&str> = None;
            for field in &tokens[1..] {
                if let Some(caps) = field.strip_prefix("caps=") {
                    if caps.is_empty() {
                        return Err("empty input caps");
                    }
                    for cap in caps.split(',') {
                        match cap {
                            "keyboard" if !caps_keyboard => caps_keyboard = true,
                            "pointer" if !caps_pointer => caps_pointer = true,
                            _ => return Err("invalid input caps"),
                        }
                    }
                } else if let Some(value) = field.strip_prefix("name=") {
                    if value.is_empty()
                        || value.len() > MAX_INPUT_NAME_LEN
                        || name.is_some()
                        || !value
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
                    {
                        return Err("invalid input source name");
                    }
                    name = Some(value);
                } else if let Some(value) = field.strip_prefix("epoch=") {
                    if epoch.is_some() || !value.bytes().all(|b| b.is_ascii_digit()) {
                        return Err("invalid input epoch");
                    }
                    epoch = Some(value.parse::<u64>().map_err(|_| "invalid input epoch")?);
                } else if let Some(value) = field.strip_prefix("token=") {
                    if token.is_some()
                        || value.len() < 16
                        || value.len() > 64
                        || !value.bytes().all(|b| b.is_ascii_hexdigit())
                    {
                        return Err("invalid input token");
                    }
                    token = Some(value);
                } else {
                    return Err("unknown input hello field");
                }
            }
            if (!caps_keyboard && !caps_pointer)
                || name.is_none()
                || epoch.is_some() != token.is_some()
            {
                return Err("incomplete input hello");
            }
            InputSourceLine::Hello {
                caps_keyboard,
                caps_pointer,
                name: name.unwrap_or("-"),
                epoch,
                token,
            }
        }
        ["key", code, dir] => {
            let code = code.parse::<u32>().map_err(|_| "malformed key event")?;
            let pressed = direction(dir).map_err(|_| "malformed key event")?;
            InputSourceLine::Key { code, pressed }
        }
        ["modifiers", depressed, latched, locked, group] => {
            let parse = |value: &str| {
                value
                    .parse::<u32>()
                    .map_err(|_| "malformed modifiers event")
            };
            InputSourceLine::Modifiers([
                parse(depressed)?,
                parse(latched)?,
                parse(locked)?,
                parse(group)?,
            ])
        }
        ["keymap", total, offset, hex] => {
            let total = total
                .parse::<usize>()
                .map_err(|_| "malformed keymap chunk")?;
            let offset = offset
                .parse::<usize>()
                .map_err(|_| "malformed keymap chunk")?;
            if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("malformed keymap chunk");
            }
            InputSourceLine::KeymapChunk {
                total,
                offset,
                hex: hex.as_bytes(),
            }
        }
        ["pointer-move", x, y] => InputSourceLine::PointerMove {
            x: x.parse::<i32>().map_err(|_| "malformed pointer move")?,
            y: y.parse::<i32>().map_err(|_| "malformed pointer move")?,
        },
        ["pointer-button", button, dir] => InputSourceLine::PointerButton {
            button: button
                .parse::<u32>()
                .map_err(|_| "malformed pointer button")?,
            pressed: direction(dir).map_err(|_| "malformed pointer button")?,
        },
        ["pointer-axis", axis, value] => InputSourceLine::PointerAxis {
            axis: axis.parse::<u32>().map_err(|_| "malformed pointer axis")?,
            value: value.parse::<f64>().map_err(|_| "malformed pointer axis")?,
        },
        _ => return Err("unknown or malformed input event"),
    };
    Ok(Some(parsed))
}

impl SessionState {
    fn input_source_peer_is_trusted(&self, pid_raw: i32, uid: u32) -> bool {
        peer_matches_trusted_executable(&self.config.trusted_input_sources, pid_raw, uid)
    }

    /// True when the current presentation worker owns a nested input bridge.
    pub(super) fn worker_owns_input(&self) -> bool {
        if !self.config.input_source_enabled {
            return false;
        }
        if self.presenter.current() == PresenterMode::Nested {
            return true;
        }
        #[cfg(feature = "lab-hooks")]
        {
            self.config.test_input_epoch_fence
        }
        #[cfg(not(feature = "lab-hooks"))]
        {
            false
        }
    }

    /// Generate and install the single-use input token for one worker epoch
    /// immediately before spawn. Returns the token passed only to that worker.
    pub(super) fn prepare_worker_input_token(
        &mut self,
        epoch: u64,
    ) -> Result<Option<String>, String> {
        if !self.worker_owns_input() {
            return Ok(None);
        }
        let token = generate_input_token()?;
        self.input_epoch_token = Some(InputEpochToken {
            epoch,
            token: token.clone(),
            used: false,
        });
        Ok(Some(token))
    }

    pub(super) fn clear_worker_input_token(&mut self) {
        self.input_epoch_token = None;
    }

    /// Immediately revoke worker-owned nested input on retirement/fence/epoch
    /// advance: invalidate the token, reject pending handshakes, drop the
    /// active connection (discarding buffered bytes) and release held physical
    /// keys/buttons/modifiers through the normal D34 path without touching
    /// lock state. Generic non-worker input sources are unaffected.
    pub(super) fn fence_worker_input(&mut self) {
        if !self.worker_owns_input() {
            return;
        }
        self.keymap.discard_pending();
        let had_token = self.input_epoch_token.take().is_some();
        let had_pending = !self.input_source_pending.is_empty();
        self.input_source_pending.clear();
        let mut dropped = false;
        if self.input_source.is_some() {
            self.drop_input_source("worker epoch fence");
            dropped = true;
        }
        if had_token || had_pending || dropped {
            self.input_source_epoch_fenced = self.input_source_epoch_fenced.saturating_add(1);
        }
    }

    fn input_source_epoch_current(&self, epoch: Option<u64>) -> bool {
        if self.worker_owns_input() {
            match (epoch, self.input_epoch_token.as_ref()) {
                (Some(epoch), Some(active)) => {
                    epoch == self.core.epoch.0 && active.epoch == epoch && active.used
                }
                _ => false,
            }
        } else {
            epoch.is_none()
        }
    }

    fn note_input_source_rejected(&mut self, reason: &str) {
        self.input_source_rejected = self.input_source_rejected.saturating_add(1);
        self.record_journal(JournalEvent::InputSource {
            event: InputSourceEventKind::Rejected,
            outcome: InputOutcome::Rejected,
        });
        let _ = reason;
    }

    /// Drop pending connections that did not complete the bounded `hello`
    /// handshake in time without touching the active source.
    pub(super) fn expire_input_source_handshake(&mut self, now: Instant) {
        let mut kept = Vec::with_capacity(self.input_source_pending.len());
        let mut expired = 0u64;
        for source in self.input_source_pending.drain(..) {
            if !source.hello_done
                && now.duration_since(source.accepted_at) >= INPUT_HANDSHAKE_TIMEOUT
            {
                expired += 1;
            } else {
                kept.push(source);
            }
        }
        self.input_source_pending = kept;
        if expired > 0 {
            self.input_source_rejected = self.input_source_rejected.saturating_add(expired);
            self.record_journal(JournalEvent::InputSource {
                event: InputSourceEventKind::Rejected,
                outcome: InputOutcome::Rejected,
            });
        }
    }

    pub(super) fn input_source_next_deadline(&self) -> Option<Instant> {
        self.input_source_pending
            .iter()
            .filter(|source| !source.hello_done)
            .map(|source| source.accepted_at + INPUT_HANDSHAKE_TIMEOUT)
            .min()
    }

    /// Release every physically held key/button/modifier through the normal
    /// focused protocol path and clear the physical sets. Used when an input
    /// source disconnects/replaces/is rejected so no phantom held input leaks
    /// (D34); lock state is never changed by this transition.
    fn release_input_source_state(&mut self) {
        let held_keys: Vec<u32> = self.input.keys_down().iter().copied().collect();
        for key in held_keys {
            let _ = self.synthetic_key(key, false);
        }
        let held_buttons: Vec<u32> = self.input.buttons_down().iter().copied().collect();
        for button in held_buttons {
            let _ = self.synthetic_pointer_button(button, false);
        }
        let modifiers = self.input.modifiers();
        if modifiers.depressed != 0
            || modifiers.latched != 0
            || modifiers.locked != 0
            || modifiers.group != 0
        {
            let _ = self.synthetic_modifiers(0, 0, 0, 0);
        }
        self.clear_binding_input_state();
        self.keymap.discard_pending();
    }

    fn drop_input_source(&mut self, reason: &str) {
        if self.input_source.take().is_some() {
            self.input_source_disconnects = self.input_source_disconnects.saturating_add(1);
            self.release_input_source_state();
            self.record_journal(JournalEvent::InputSource {
                event: InputSourceEventKind::Detached,
                outcome: InputOutcome::Applied,
            });
            let _ = reason;
        }
    }

    fn reject_input_source(&mut self, _reason: &str) {
        self.note_input_source_rejected(_reason);
        self.drop_input_source(_reason);
    }

    /// Accept at most `MAX_INPUT_ACCEPTS_PER_ITERATION` trusted input-source
    /// connections without blocking. Connections become bounded pending
    /// handshake slots; the active source is never displaced at accept time.
    pub(super) fn handle_input_source_accept(&mut self, now: Instant) {
        let Some(listener) = self.input_source_listener.take() else {
            return;
        };
        for _ in 0..MAX_INPUT_ACCEPTS_PER_ITERATION {
            match listener.accept() {
                Ok((stream, _addr)) => {
                    let peer = socket_peercred(&stream)
                        .ok()
                        .map(|cred| (cred.pid.as_raw_pid(), cred.uid.as_raw()));
                    let trusted =
                        peer.is_some_and(|(pid, uid)| self.input_source_peer_is_trusted(pid, uid));
                    if !trusted {
                        self.note_input_source_rejected("untrusted input source peer");
                        drop(stream);
                        continue;
                    }
                    let Some((pid, uid)) = peer else {
                        self.note_input_source_rejected(
                            "input source peer credentials unavailable",
                        );
                        drop(stream);
                        continue;
                    };
                    if let Err(_e) = stream.set_nonblocking(true) {
                        self.note_input_source_rejected("input source nonblocking failed");
                        drop(stream);
                        continue;
                    }
                    if self.input_source_pending.len() >= MAX_INPUT_PENDING {
                        self.note_input_source_rejected(
                            "input source pending handshake slots full",
                        );
                        drop(stream);
                        continue;
                    }
                    self.input_source_pending
                        .push(InputSourceConnection::new(stream, pid, uid, now));
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
        self.input_source_listener = Some(listener);
    }

    /// Service pending handshake slots: read bounded lines, require a valid
    /// `hello`, re-verify peer identity, then atomically swap the active source
    /// (releasing old held physical state per D34). Any error rejects only
    /// that pending connection.
    fn service_pending_input_sources(&mut self, now: Instant) {
        self.expire_input_source_handshake(now);
        let mut index = 0;
        while index < self.input_source_pending.len() {
            let outcome: Result<Option<PendingHello>, ()> = {
                let source = &mut self.input_source_pending[index];
                let mut reject = false;
                let mut saw_line = false;
                for _ in 0..MAX_INPUT_READ_CALLS_PER_ITERATION {
                    if source.read_len == source.read_buf.len() {
                        reject = true;
                        break;
                    }
                    match source.stream.read(&mut source.read_buf[source.read_len..]) {
                        Ok(0) => {
                            reject = true;
                            break;
                        }
                        Ok(n) => {
                            source.read_len += n;
                            if source.read_buf[..source.read_len].contains(&b'\n') {
                                saw_line = true;
                                break;
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(_) => {
                            reject = true;
                            break;
                        }
                    }
                }
                if reject {
                    Err(())
                } else if saw_line {
                    match source.drain_line() {
                        Some((line, len)) => match parse_input_line(&line[..len]) {
                            Ok(Some(InputSourceLine::Hello {
                                caps_keyboard,
                                caps_pointer,
                                name,
                                epoch,
                                token,
                            })) => Ok(Some((
                                caps_keyboard,
                                caps_pointer,
                                name.to_string(),
                                epoch,
                                token.map(str::to_string),
                            ))),
                            Ok(Some(_)) | Err(_) => Err(()),
                            Ok(None) => Ok(None),
                        },
                        None => Err(()),
                    }
                } else if source.read_len == source.read_buf.len() {
                    Err(())
                } else {
                    Ok(None)
                }
            };
            match outcome {
                Err(()) => {
                    self.input_source_pending.swap_remove(index);
                    self.note_input_source_rejected("pending input source handshake rejected");
                    continue;
                }
                Ok(Some((caps_keyboard, caps_pointer, name, epoch, token))) => {
                    let trusted = {
                        let source = &self.input_source_pending[index];
                        self.input_source_peer_is_trusted(source.peer_pid, source.peer_uid)
                    };
                    if !trusted {
                        self.input_source_pending.swap_remove(index);
                        self.note_input_source_rejected("pending input source identity changed");
                        continue;
                    }
                    let token_ok = if self.worker_owns_input() {
                        match (epoch, token.as_deref(), self.input_epoch_token.as_ref()) {
                            (Some(epoch), Some(token), Some(active)) => {
                                active.matches(epoch, token, self.core.epoch.0)
                            }
                            _ => false,
                        }
                    } else {
                        epoch.is_none() && token.is_none()
                    };
                    if !token_ok {
                        self.input_source_pending.swap_remove(index);
                        if self.worker_owns_input() {
                            self.input_source_token_rejected =
                                self.input_source_token_rejected.saturating_add(1);
                        }
                        self.note_input_source_rejected("input source epoch token rejected");
                        continue;
                    }
                    if let Some(active) = self.input_epoch_token.as_mut() {
                        active.used = true;
                    }
                    let mut promoted = self.input_source_pending.swap_remove(index);
                    promoted.complete_hello(
                        caps_keyboard,
                        caps_pointer,
                        &name,
                        self.worker_owns_input().then_some(self.core.epoch.0),
                    );
                    // Swap ordering (D34/D53): release old held physical state
                    // through normal focused routing, detach old source, then
                    // attach the validated new source.
                    self.drop_input_source("replaced by new input source");
                    self.input_source_accepted = self.input_source_accepted.saturating_add(1);
                    self.input_source = Some(promoted);
                    self.record_journal(JournalEvent::InputSource {
                        event: InputSourceEventKind::Attached,
                        outcome: InputOutcome::Applied,
                    });
                    continue;
                }
                Ok(None) => index += 1,
            }
        }
    }

    /// Apply one bounded normalized line from the active input source. Protocol
    /// errors reject and drop the active source fail-closed; capability
    /// violations reject too. Pending connections never reach this path.
    fn handle_input_source_line(&mut self, line: &[u8]) {
        let current_epoch = self
            .input_source
            .as_ref()
            .is_some_and(|source| self.input_source_epoch_current(source.epoch));
        if !current_epoch {
            self.reject_input_source("input source epoch stale");
            return;
        }
        let line = match parse_input_line(line) {
            Ok(Some(line)) => line,
            Ok(None) => return,
            Err(reason) => {
                self.reject_input_source(reason);
                return;
            }
        };
        let (caps_keyboard, caps_pointer) = match self.input_source.as_ref() {
            Some(source) if source.hello_done => (source.caps_keyboard, source.caps_pointer),
            _ => return,
        };
        let outcome: InputResult = match line {
            InputSourceLine::Hello { .. } => {
                self.reject_input_source("unknown or malformed input event");
                return;
            }
            InputSourceLine::Key { code, pressed } => {
                if !caps_keyboard {
                    self.reject_input_source("keyboard capability not announced");
                    return;
                }
                self.note_idle_activity();
                match self.synthetic_key(code, pressed) {
                    Ok(result) => result,
                    Err(_) => {
                        self.reject_input_source("key event rejected");
                        return;
                    }
                }
            }
            InputSourceLine::Modifiers(values) => {
                if !caps_keyboard {
                    self.reject_input_source("keyboard capability not announced");
                    return;
                }
                self.note_idle_activity();
                self.synthetic_modifiers(values[0], values[1], values[2], values[3])
            }
            InputSourceLine::KeymapChunk { total, offset, hex } => {
                if !caps_keyboard {
                    self.reject_input_source("keyboard capability not announced");
                    return;
                }
                if self.keymap.accept_chunk(total, offset, hex) {
                    self.sync_keymap_all();
                }
                InputResult::Applied
            }
            InputSourceLine::PointerMove { x, y } => {
                if !caps_pointer {
                    self.reject_input_source("pointer capability not announced");
                    return;
                }
                self.note_idle_activity();
                match self.synthetic_pointer_move(x, y) {
                    Ok(()) => InputResult::Applied,
                    Err(_) => {
                        self.reject_input_source("pointer move rejected");
                        return;
                    }
                }
            }
            InputSourceLine::PointerButton { button, pressed } => {
                if !caps_pointer {
                    self.reject_input_source("pointer capability not announced");
                    return;
                }
                self.note_idle_activity();
                match self.synthetic_pointer_button(button, pressed) {
                    Ok(result) => result,
                    Err(_) => {
                        self.reject_input_source("pointer button rejected");
                        return;
                    }
                }
            }
            InputSourceLine::PointerAxis { axis, value } => {
                if !caps_pointer {
                    self.reject_input_source("pointer capability not announced");
                    return;
                }
                self.note_idle_activity();
                match self.synthetic_pointer_axis(axis, value) {
                    Ok(result) => result,
                    Err(_) => {
                        self.reject_input_source("pointer axis rejected");
                        return;
                    }
                }
            }
        };
        self.input_source_events = self.input_source_events.saturating_add(1);
        self.record_journal(JournalEvent::InputSource {
            event: InputSourceEventKind::Delivered,
            outcome: input_outcome(outcome),
        });
    }

    /// Incrementally service pending handshake slots and the active source:
    /// read at most the bounded per-iteration byte/read/event budget, process
    /// complete bounded lines and drop the active source on EOF/protocol
    /// violation without touching lock state.
    pub(super) fn service_input_source(&mut self, now: Instant) {
        self.service_pending_input_sources(now);
        let stale_epoch = self
            .input_source
            .as_ref()
            .is_some_and(|source| !self.input_source_epoch_current(source.epoch));
        if stale_epoch {
            self.reject_input_source("input source epoch stale");
        }
        let mut events_left = MAX_INPUT_EVENTS_PER_ITERATION;
        let mut read_calls = 0usize;
        let mut bytes_left = MAX_INPUT_BYTES_PER_ITERATION;
        loop {
            if events_left == 0
                || read_calls >= MAX_INPUT_READ_CALLS_PER_ITERATION
                || bytes_left == 0
            {
                break;
            }
            let line_pos = match self.input_source.as_ref() {
                Some(source) if source.read_len > 0 => source.read_buf[..source.read_len]
                    .iter()
                    .position(|byte| *byte == b'\n'),
                Some(_) => None,
                None => break,
            };
            if let Some(pos) = line_pos {
                let (copy, line_len) = {
                    let source = match self.input_source.as_mut() {
                        Some(source) => source,
                        None => break,
                    };
                    let mut copy = [0u8; MAX_INPUT_LINE_BYTES];
                    copy[..pos].copy_from_slice(&source.read_buf[..pos]);
                    let remaining = source.read_len - pos - 1;
                    source.read_buf.copy_within(pos + 1..source.read_len, 0);
                    source.read_len = remaining;
                    (copy, pos)
                };
                self.handle_input_source_line(&copy[..line_len]);
                events_left = events_left.saturating_sub(1);
                continue;
            }
            let (read_len, space_bound) = match self.input_source.as_ref() {
                Some(source) => (source.read_len, source.read_len < source.read_buf.len()),
                None => break,
            };
            if !space_bound {
                let _ = read_len;
                self.reject_input_source("input line too long");
                break;
            }
            let read_limit = {
                let source = match self.input_source.as_mut() {
                    Some(source) => source,
                    None => break,
                };
                let remaining_space = source.read_buf.len() - source.read_len;
                remaining_space.min(bytes_left)
            };
            if read_limit == 0 {
                break;
            }
            let read_result = {
                let source = match self.input_source.as_mut() {
                    Some(source) => source,
                    None => break,
                };
                source
                    .stream
                    .read(&mut source.read_buf[source.read_len..source.read_len + read_limit])
            };
            match read_result {
                Ok(0) => {
                    self.drop_input_source("input source EOF");
                    break;
                }
                Ok(n) => {
                    if let Some(source) = self.input_source.as_mut() {
                        source.read_len += n;
                    }
                    read_calls += 1;
                    bytes_left = bytes_left.saturating_sub(n);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => {
                    self.drop_input_source("input source read error");
                    break;
                }
            }
        }
    }

    pub(super) fn input_source_status_name(&self) -> &str {
        match self.input_source.as_ref() {
            Some(source) if source.hello_done => &source.name,
            _ => "-",
        }
    }

    pub(super) fn input_source_status_caps(&self) -> &'static str {
        match self.input_source.as_ref() {
            Some(source) if source.hello_done => source.caps_label(),
            _ => "-",
        }
    }

    pub(super) fn input_source_policy_label(&self) -> &'static str {
        if self.config.trusted_input_sources.is_empty() {
            "none"
        } else {
            "configured"
        }
    }

    pub(super) fn input_source_token_epoch(&self) -> u64 {
        self.input_epoch_token
            .as_ref()
            .map(|token| token.epoch)
            .unwrap_or(0)
    }

    pub(super) fn input_source_epoch(&self) -> u64 {
        self.input_source
            .as_ref()
            .and_then(|source| source.epoch)
            .unwrap_or(0)
    }
}
